//! One-shot cutover command: seed Redis room sequence keys from PostgreSQL
//! `max(rooms.last_seq, max(messages.room_seq))`. Missing keys are created;
//! existing lower/invalid keys are reported and never overwritten. Repeated
//! runs are idempotent.

use crate::{
    message_config::MessageStoreConfig,
    message_store::{MessageStore, MessageStoreError, SequenceSeedOutcome},
    message_worker::connect_runtime_postgres,
};
use serde::Serialize;
use syncwave_platform::{id::SnowflakeId, SafeError};

const MAX_REPORTED_FAILURES: usize = 100;

#[derive(Debug, Clone, Serialize)]
pub struct SequenceInitFailure {
    pub room_id: SnowflakeId,
    pub kind: &'static str,
    pub current: Option<i64>,
    pub expected: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SequenceInitReport {
    pub schema_version: u32,
    pub rooms: usize,
    pub missing_before: usize,
    pub seeded: usize,
    pub already_at_least: usize,
    pub verified: usize,
    pub failed: bool,
    pub failures_truncated: bool,
    pub failures: Vec<SequenceInitFailure>,
}

impl SequenceInitReport {
    pub fn is_ok(&self) -> bool {
        !self.failed
    }

    fn push_failure(&mut self, failure: SequenceInitFailure) {
        self.failed = true;
        if self.failures.len() < MAX_REPORTED_FAILURES {
            self.failures.push(failure);
        } else {
            self.failures_truncated = true;
        }
    }
}

#[derive(sqlx::FromRow)]
struct RoomTarget {
    room_id: SnowflakeId,
    target: i64,
}

fn parse_current(raw: &str) -> Option<i64> {
    let value = raw.parse::<i64>().ok()?;
    (value >= 0).then_some(value)
}

pub async fn run() -> Result<SequenceInitReport, SafeError> {
    let pool = connect_runtime_postgres().await?;
    let store = MessageStore::from_env("collaboration", MessageStoreConfig::from_env()?)?;
    store
        .ping()
        .await
        .map_err(|_| SafeError("message_redis_unavailable"))?;

    let rows: Vec<RoomTarget> = sqlx::query_as(
        "SELECT r.id AS room_id, \
                GREATEST(r.last_seq, COALESCE(MAX(m.room_seq), 0)) AS target \
         FROM rooms r LEFT JOIN messages m ON m.room_id = r.id \
         GROUP BY r.id, r.last_seq ORDER BY r.id",
    )
    .fetch_all(&pool)
    .await
    .map_err(|_| SafeError("message_seq_init_store_unavailable"))?;
    let rooms = rows.len();
    let mut report = SequenceInitReport {
        schema_version: 1,
        rooms,
        missing_before: 0,
        seeded: 0,
        already_at_least: 0,
        verified: 0,
        failed: false,
        failures_truncated: false,
        failures: Vec::new(),
    };
    let mut missing = Vec::new();
    let targets: std::collections::HashMap<SnowflakeId, i64> =
        rows.iter().map(|row| (row.room_id, row.target)).collect();

    // Preflight all existing keys before writing anything, so a single
    // existing low key cannot leave a partially seeded deployment.
    for row in &rows {
        let key = MessageStore::sequence_key(row.room_id);
        let raw = store
            .get_raw(&key)
            .await
            .map_err(|_| SafeError("message_redis_unavailable"))?;
        match raw {
            None => {
                report.missing_before += 1;
                missing.push(row.room_id);
            }
            Some(raw) => match parse_current(&raw) {
                Some(current) if current < row.target => {
                    report.push_failure(SequenceInitFailure {
                        room_id: row.room_id,
                        kind: "low_key",
                        current: Some(current),
                        expected: row.target,
                    });
                }
                Some(_) => {
                    report.already_at_least += 1;
                }
                None => {
                    report.push_failure(SequenceInitFailure {
                        room_id: row.room_id,
                        kind: "invalid_key",
                        current: None,
                        expected: row.target,
                    });
                }
            },
        }
    }
    if !report.failed {
        for room_id in missing {
            let target = *targets
                .get(&room_id)
                .ok_or(SafeError("message_seq_init_target_missing"))?;
            let mut outcome = store
                .seed_sequence_at_least(room_id, target)
                .await
                .map_err(|_| SafeError("message_redis_unavailable"))?;
            for _ in 0..3 {
                if !matches!(outcome, SequenceSeedOutcome::NeedsRetry) {
                    break;
                }
                outcome = store
                    .seed_sequence_at_least(room_id, target)
                    .await
                    .map_err(|_| SafeError("message_redis_unavailable"))?;
            }
            match outcome {
                SequenceSeedOutcome::Seeded(_) => report.seeded += 1,
                SequenceSeedOutcome::AlreadyAtLeast(_) => report.already_at_least += 1,
                SequenceSeedOutcome::NeedsRetry => {
                    report.push_failure(SequenceInitFailure {
                        room_id,
                        kind: "seed_retry_exhausted",
                        current: None,
                        expected: target,
                    });
                }
                SequenceSeedOutcome::ExistingLower { current, expected } => {
                    report.push_failure(SequenceInitFailure {
                        room_id,
                        kind: "low_key",
                        current: Some(current),
                        expected,
                    });
                }
            }
        }
    }

    // Full verification pass, independent of the preflight results.
    for row in &rows {
        match store.current_sequence(row.room_id).await {
            Ok(current) if current >= row.target => report.verified += 1,
            Ok(current) => report.push_failure(SequenceInitFailure {
                room_id: row.room_id,
                kind: "postcheck_low",
                current: Some(current),
                expected: row.target,
            }),
            Err(MessageStoreError::MissingSequence) => {
                report.push_failure(SequenceInitFailure {
                    room_id: row.room_id,
                    kind: "postcheck_missing",
                    current: None,
                    expected: row.target,
                });
            }
            Err(_) => {
                return Err(SafeError("message_seq_init_verification_failed"));
            }
        }
    }

    pool.close().await;
    Ok(report)
}
