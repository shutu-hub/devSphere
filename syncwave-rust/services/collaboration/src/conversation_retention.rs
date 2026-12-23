//! Per-user conversation message retention cleanup.
//!
//! The worker advances only the user's `room_members.min_seq` boundary for
//! messages whose `created_at` is outside `msg_destruct_time`. It never
//! deletes shared message rows and never changes another member's boundary.

use crate::message_worker::connect_runtime_postgres;
use crate::service::add_control_event;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use std::env;
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};
use tokio_util::sync::CancellationToken;

const DEFAULT_POLL_MS: u64 = 60_000;
const MIN_POLL_MS: u64 = 20;
const MAX_POLL_MS: u64 = 3_600_000;
const DEFAULT_BATCH_SIZE: u64 = 200;
const MIN_BATCH_SIZE: u64 = 1;
const MAX_BATCH_SIZE: u64 = 1_000;
const MAX_DESTRUCT_SECONDS: i32 = 2_592_000;

#[derive(Debug, Clone, Copy)]
struct RetentionSettings {
    poll_ms: u64,
    batch_size: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct RetentionCandidate {
    room_id: SnowflakeId,
    user_id: SnowflakeId,
}

#[derive(Debug, sqlx::FromRow)]
struct RetentionRow {
    room_id: SnowflakeId,
    user_id: SnowflakeId,
    membership_epoch: i64,
    join_seq: i64,
    min_seq: i64,
    last_read_seq: i64,
    is_msg_destruct: bool,
    msg_destruct_time: i32,
    last_seq: i64,
    acl_version: i64,
}

struct BatchOutcome {
    candidates: usize,
    cleaned: usize,
    failed: usize,
    last: Option<RetentionCandidate>,
}

fn env_u64(
    name: &str,
    default: u64,
    min: u64,
    max: u64,
    error_code: &'static str,
) -> Result<u64, SafeError> {
    let Some(raw) = env::var(name).ok().filter(|value| !value.is_empty()) else {
        return Ok(default);
    };
    let value = raw.parse::<u64>().map_err(|_| SafeError(error_code))?;
    if !(min..=max).contains(&value) {
        return Err(SafeError(error_code));
    }
    Ok(value)
}

fn settings_from_env() -> Result<RetentionSettings, SafeError> {
    let poll_ms = env_u64(
        "SYNCWAVE_RETENTION_POLL_MS",
        DEFAULT_POLL_MS,
        MIN_POLL_MS,
        MAX_POLL_MS,
        "config_invalid_conversation_retention_poll",
    )?;
    let batch_size = env_u64(
        "SYNCWAVE_RETENTION_BATCH_SIZE",
        DEFAULT_BATCH_SIZE,
        MIN_BATCH_SIZE,
        MAX_BATCH_SIZE,
        "config_invalid_conversation_retention_batch",
    )?;
    Ok(RetentionSettings {
        poll_ms,
        batch_size: batch_size as i64,
    })
}

async fn due_candidates(
    pool: &PgPool,
    after_room: i64,
    after_user: i64,
    batch_size: i64,
) -> Result<Vec<RetentionCandidate>, sqlx::Error> {
    // The candidate query is deliberately only a discovery query. Each row is
    // re-locked and its current policy/room/message facts are rechecked in
    // `process_candidate`; an outdated candidate must never write a boundary.
    sqlx::query_as::<_, RetentionCandidate>(
        "SELECT rm.room_id, rm.user_id \
         FROM room_members AS rm \
         JOIN rooms AS r ON r.id = rm.room_id \
         WHERE rm.left_at IS NULL \
           AND r.status = 'active' \
           AND rm.is_msg_destruct = true \
           AND rm.msg_destruct_time BETWEEN 1 AND 2592000 \
           AND (rm.room_id, rm.user_id) > ($1, $2) \
           AND EXISTS ( \
               SELECT 1 FROM messages AS m \
               WHERE m.room_id = rm.room_id \
                 AND m.room_seq > GREATEST(rm.join_seq, rm.min_seq) \
                 AND m.room_seq <= r.last_seq \
                 AND m.recalled_at IS NULL \
                 AND m.created_at <= now() - (rm.msg_destruct_time * interval '1 second') \
           ) \
         ORDER BY rm.room_id, rm.user_id \
         LIMIT $3",
    )
    .bind(after_room)
    .bind(after_user)
    .bind(batch_size)
    .fetch_all(pool)
    .await
}

async fn lock_retention_row(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<Option<RetentionRow>, sqlx::Error> {
    sqlx::query_as::<_, RetentionRow>(
        "SELECT rm.room_id, rm.user_id, rm.membership_epoch, rm.join_seq, rm.min_seq, \
                rm.last_read_seq, rm.is_msg_destruct, rm.msg_destruct_time, \
                r.last_seq, r.acl_version \
         FROM room_members AS rm \
         JOIN rooms AS r ON r.id = rm.room_id \
         WHERE rm.room_id = $1 AND rm.user_id = $2 \
           AND rm.left_at IS NULL AND r.status = 'active' \
         FOR UPDATE OF rm",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(&mut **tx)
    .await
}

async fn process_candidate(
    pool: &PgPool,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let Some(row) = lock_retention_row(&mut tx, room_id, user_id).await? else {
        tx.commit().await?;
        return Ok(false);
    };
    if !row.is_msg_destruct
        || row.msg_destruct_time <= 0
        || row.msg_destruct_time > MAX_DESTRUCT_SECONDS
    {
        tx.commit().await?;
        return Ok(false);
    }

    let now: DateTime<Utc> = sqlx::query_scalar("SELECT now()")
        .fetch_one(&mut *tx)
        .await?;
    let cutoff = now - ChronoDuration::seconds(i64::from(row.msg_destruct_time));
    let max_expired_seq: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(m.room_seq) FROM messages AS m \
         WHERE m.room_id = $1 \
           AND m.room_seq > GREATEST($2, $3) \
           AND m.room_seq <= $4 \
           AND m.recalled_at IS NULL \
           AND m.created_at <= $5",
    )
    .bind(room_id)
    .bind(row.join_seq)
    .bind(row.min_seq)
    .bind(row.last_seq)
    .bind(cutoff)
    .fetch_one(&mut *tx)
    .await?;

    let Some(max_expired_seq) = max_expired_seq else {
        tx.commit().await?;
        return Ok(false);
    };
    let new_min = row.min_seq.max(max_expired_seq);
    if new_min <= row.min_seq {
        tx.commit().await?;
        return Ok(false);
    }
    let effective_min = row.join_seq.max(new_min);
    let new_last_read = row.last_read_seq.max(effective_min);
    let updated = sqlx::query(
        "UPDATE room_members AS rm \
         SET min_seq = $1, last_read_seq = $2, latest_msg_destruct_time = $3, \
             preferences_version = preferences_version + 1 \
         FROM rooms AS r \
         WHERE r.id = rm.room_id AND r.status = 'active' \
           AND rm.room_id = $4 AND rm.user_id = $5 \
           AND rm.membership_epoch = $6 AND rm.left_at IS NULL \
           AND rm.is_msg_destruct = true AND rm.msg_destruct_time = $7",
    )
    .bind(new_min)
    .bind(new_last_read)
    .bind(now)
    .bind(row.room_id)
    .bind(row.user_id)
    .bind(row.membership_epoch)
    .bind(row.msg_destruct_time)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        tx.commit().await?;
        return Ok(false);
    }
    add_control_event(
        &mut tx,
        user_id,
        room_id,
        "conversation.changed",
        row.membership_epoch,
        row.acl_version,
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

async fn process_batch(
    pool: &PgPool,
    after_room: i64,
    after_user: i64,
    batch_size: i64,
) -> Result<BatchOutcome, sqlx::Error> {
    let candidates = due_candidates(pool, after_room, after_user, batch_size).await?;
    let mut outcome = BatchOutcome {
        candidates: candidates.len(),
        cleaned: 0,
        failed: 0,
        last: candidates.last().map(|candidate| RetentionCandidate {
            room_id: candidate.room_id,
            user_id: candidate.user_id,
        }),
    };
    for candidate in candidates {
        match process_candidate(pool, candidate.room_id, candidate.user_id).await {
            Ok(true) => outcome.cleaned += 1,
            Ok(false) => {}
            Err(_) => {
                outcome.failed += 1;
                tracing::warn!(
                    code = "conversation_retention_item_failed",
                    room_id = %candidate.room_id,
                    user_id = %candidate.user_id
                );
            }
        }
    }
    Ok(outcome)
}

async fn wait_for_poll_or_stop(stop: &CancellationToken, poll_ms: u64) {
    tokio::select! {
        _ = stop.cancelled() => {}
        _ = tokio::time::sleep(Duration::from_millis(poll_ms)) => {}
    }
}

async fn sweep_loop(pool: &PgPool, settings: RetentionSettings, stop: CancellationToken) {
    let mut after = (0_i64, 0_i64);
    while !stop.is_cancelled() {
        match process_batch(pool, after.0, after.1, settings.batch_size).await {
            Ok(outcome) => {
                if outcome.cleaned > 0 || outcome.failed > 0 {
                    tracing::info!(
                        code = "conversation_retention_sweep",
                        candidates = outcome.candidates,
                        cleaned = outcome.cleaned,
                        failed = outcome.failed
                    );
                }
                if outcome.candidates == settings.batch_size as usize {
                    if let Some(last) = outcome.last {
                        after = (last.room_id.get(), last.user_id.get());
                        continue;
                    }
                }
                after = (0_i64, 0_i64);
                wait_for_poll_or_stop(&stop, settings.poll_ms).await;
            }
            Err(_error) => {
                tracing::warn!(code = "conversation_retention_sweep_failed");
                after = (0_i64, 0_i64);
                wait_for_poll_or_stop(&stop, settings.poll_ms).await;
            }
        }
    }
}

/// Long-lived worker that applies each active member's retention policy.
pub async fn run_worker() -> Result<(), SafeError> {
    let settings = settings_from_env()?;
    let pool = connect_runtime_postgres().await?;
    let stop = CancellationToken::new();
    let signal_stop = stop.clone();
    let signal = tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal_stop.cancel();
    });
    tracing::info!(
        code = "conversation_retention_worker_started",
        poll_ms = settings.poll_ms,
        batch_size = settings.batch_size
    );
    sweep_loop(&pool, settings, stop.clone()).await;
    stop.cancel();
    signal.abort();
    pool.close().await;
    tracing::info!(code = "conversation_retention_worker_stopped");
    Ok(())
}
