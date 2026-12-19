//! PostgreSQL state machine for offline-intent consumption (task 9.5).

use crate::intent::NotificationIntent;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use syncwave_platform::id::{IdGenerator, SnowflakeId};

type ReceivedIntentRow = (
    SnowflakeId,
    SnowflakeId,
    SnowflakeId,
    i64,
    SnowflakeId,
    DateTime<Utc>,
    DateTime<Utc>,
);
type LoadedReceivedIntentRow = (
    SnowflakeId,
    SnowflakeId,
    i64,
    SnowflakeId,
    DateTime<Utc>,
    DateTime<Utc>,
);
type PendingTaskRow = (
    SnowflakeId,
    SnowflakeId,
    SnowflakeId,
    SnowflakeId,
    String,
    String,
    Option<SnowflakeId>,
    Option<String>,
    Option<SnowflakeId>,
    Option<String>,
    Option<SnowflakeId>,
    Option<String>,
);

#[derive(Debug)]
pub(crate) struct IntentStoreError;

impl From<sqlx::Error> for IntentStoreError {
    fn from(_: sqlx::Error) -> Self {
        Self
    }
}

pub(crate) struct IntentStore {
    pool: PgPool,
    enabled_providers: Vec<String>,
}

pub(crate) enum EnsureOutcome {
    Ready {
        intent_id: SnowflakeId,
        state: String,
        created: bool,
        tasks_created: usize,
    },
    IntentIdConflict,
}

#[derive(Debug, Clone)]
pub(crate) struct ReceivedIntent {
    pub intent_id: SnowflakeId,
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub target_user_id: SnowflakeId,
    pub received_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug)]
pub(crate) struct PendingTask {
    pub task_id: SnowflakeId,
    pub token_id: SnowflakeId,
    pub target_user_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
    pub provider: String,
    pub token_device_id: Option<SnowflakeId>,
    pub token_state: Option<String>,
    pub token_user_id: Option<SnowflakeId>,
    pub token_platform: Option<String>,
    pub token_session_id: Option<SnowflakeId>,
    pub token_provider: Option<String>,
}

pub(crate) struct DueTaskToken {
    pub token: String,
    pub device_id: SnowflakeId,
    pub state: String,
    pub user_id: SnowflakeId,
    pub platform: String,
    pub session_id: SnowflakeId,
    pub provider: String,
}

pub(crate) struct DueTask {
    pub task_id: SnowflakeId,
    pub intent_id: SnowflakeId,
    pub token_id: SnowflakeId,
    pub provider: String,
    pub target_user_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub intent_created_at: DateTime<Utc>,
    pub intent_received_at: DateTime<Utc>,
    pub state: String,
    pub attempts: i32,
    pub offline_push: Option<serde_json::Value>,
    pub token: Option<DueTaskToken>,
    pub badge_count: Option<i32>,
}

#[derive(sqlx::FromRow)]
struct DueTaskRow {
    task_id: SnowflakeId,
    intent_id: SnowflakeId,
    token_id: SnowflakeId,
    provider: String,
    target_user_id: SnowflakeId,
    session_id: SnowflakeId,
    platform: String,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    intent_created_at: DateTime<Utc>,
    intent_received_at: DateTime<Utc>,
    state: String,
    attempts: i32,
    offline_push: Option<serde_json::Value>,
    token_value: Option<String>,
    token_device_id: Option<SnowflakeId>,
    token_state: Option<String>,
    token_user_id: Option<SnowflakeId>,
    token_platform: Option<String>,
    token_session_id: Option<SnowflakeId>,
    token_provider: Option<String>,
    badge_count: Option<i32>,
}

pub(crate) enum LeaseRecovery {
    Requeued,
    Failed { dead_letter_inserted: bool },
    Gone,
}

#[derive(Clone, Copy)]
pub(crate) enum AttemptTransition {
    Succeeded,
    RetryWait { available_at: DateTime<Utc> },
    FailedTerminal { invalidate_token: bool },
}

pub(crate) struct DeadLetterInsert<'a> {
    pub dlq_id: SnowflakeId,
    pub reason_code: &'static str,
    pub snapshot: &'a serde_json::Value,
}

pub(crate) struct ClaimedAttempt {
    pub attempt_number: i32,
    pub attempts: i32,
}

pub(crate) struct AttemptFinalization<'a> {
    pub task_id: SnowflakeId,
    pub attempt_id: SnowflakeId,
    pub worker_value: &'a str,
    pub result_class: &'a str,
    pub error_code: Option<&'a str>,
    pub provider_code: Option<&'a str>,
    pub provider_message_id: Option<&'a str>,
    pub transition: AttemptTransition,
    pub dead_letter: Option<DeadLetterInsert<'a>>,
}

pub(crate) enum AttemptFinalizeOutcome {
    Finalized { dead_letter_inserted: bool },
    LeaseLost,
}

impl IntentStore {
    pub(crate) fn new(pool: PgPool, enabled_providers: Vec<String>) -> Self {
        Self {
            pool,
            enabled_providers,
        }
    }

    pub(crate) async fn ensure_intent(
        &self,
        ids: &IdGenerator,
        intent: &NotificationIntent,
        shard: u32,
    ) -> Result<EnsureOutcome, IntentStoreError> {
        let offline_push: serde_json::Value =
            serde_json::to_value(&intent.offline_push).map_err(|_| IntentStoreError)?;
        let created_at = intent.created_at.min(Utc::now());
        let mut tx = self.pool.begin().await?;
        let inserted: Option<SnowflakeId> = sqlx::query_scalar(
            "INSERT INTO notification_intents \
                 (intent_id, message_id, room_id, room_seq, sender_id, target_user_id, \
                  target_platforms, payload_version, received_at, created_at, state, shard, offline_push) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, 1, now(), $8, 'received', $9, $10) \
             ON CONFLICT DO NOTHING \
             RETURNING intent_id",
        )
        .bind(intent.intent_id)
        .bind(intent.message_id)
        .bind(intent.room_id)
        .bind(intent.room_seq)
        .bind(intent.sender_id)
        .bind(intent.target_user_id)
        .bind(&intent.target_platforms)
        .bind(created_at)
        .bind(i32::try_from(shard).map_err(|_| IntentStoreError)?)
        .bind(&offline_push)
        .fetch_optional(&mut *tx)
        .await?;

        if inserted.is_some() {
            let tokens: Vec<(SnowflakeId, String, SnowflakeId, String)> = sqlx::query_as(
                "SELECT token_id, provider, session_id, platform \
                 FROM push_tokens \
                 WHERE user_id = $1 AND state = 'active' AND platform = ANY($2) \
                   AND provider = ANY($3) \
                 ORDER BY token_id",
            )
            .bind(intent.target_user_id)
            .bind(&intent.target_platforms)
            .bind(&self.enabled_providers)
            .fetch_all(&mut *tx)
            .await?;
            if tokens.is_empty() {
                sqlx::query(
                    "UPDATE notification_intents SET state = 'no_target' \
                     WHERE intent_id = $1 AND state = 'received'",
                )
                .bind(intent.intent_id)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
                return Ok(EnsureOutcome::Ready {
                    intent_id: intent.intent_id,
                    state: "no_target".into(),
                    created: true,
                    tasks_created: 0,
                });
            }
            let mut tasks_created = 0;
            for (token_id, provider, session_id, platform) in tokens {
                let task_id = ids.next().map_err(|_| IntentStoreError)?;
                let result = sqlx::query(
                    "INSERT INTO notification_tasks \
                         (task_id, intent_id, token_id, provider, target_user_id, \
                          session_id, platform, message_id, room_id, room_seq, state) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'pending') \
                     ON CONFLICT (intent_id, token_id) DO NOTHING",
                )
                .bind(task_id)
                .bind(intent.intent_id)
                .bind(token_id)
                .bind(provider)
                .bind(intent.target_user_id)
                .bind(session_id)
                .bind(platform)
                .bind(intent.message_id)
                .bind(intent.room_id)
                .bind(intent.room_seq)
                .execute(&mut *tx)
                .await?;
                tasks_created += usize::try_from(result.rows_affected()).unwrap_or(0);
            }
            tx.commit().await?;
            return Ok(EnsureOutcome::Ready {
                intent_id: intent.intent_id,
                state: "received".into(),
                created: true,
                tasks_created,
            });
        }

        let existing: Option<(SnowflakeId, String)> = sqlx::query_as(
            "SELECT intent_id, state FROM notification_intents \
             WHERE message_id = $1 AND target_user_id = $2",
        )
        .bind(intent.message_id)
        .bind(intent.target_user_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((intent_id, state)) = existing {
            tx.commit().await?;
            return Ok(EnsureOutcome::Ready {
                intent_id,
                state,
                created: false,
                tasks_created: 0,
            });
        }
        let primary_conflict: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM notification_intents WHERE intent_id = $1")
                .bind(intent.intent_id)
                .fetch_optional(&mut *tx)
                .await?;
        if primary_conflict.is_some() {
            tx.rollback().await.ok();
            return Ok(EnsureOutcome::IntentIdConflict);
        }
        Err(IntentStoreError)
    }

    pub(crate) async fn load_received_for_shard(
        &self,
        shard: u32,
        limit: i64,
    ) -> Result<Vec<ReceivedIntent>, IntentStoreError> {
        let rows: Vec<ReceivedIntentRow> = sqlx::query_as(
                "SELECT intent_id, message_id, room_id, room_seq, target_user_id, received_at, created_at \
                 FROM notification_intents \
                 WHERE shard = $1 AND state = 'received' \
                 ORDER BY received_at, intent_id \
                 LIMIT $2",
            )
            .bind(i32::try_from(shard).map_err(|_| IntentStoreError)?)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    intent_id,
                    message_id,
                    room_id,
                    room_seq,
                    target_user_id,
                    received_at,
                    created_at,
                )| {
                    ReceivedIntent {
                        intent_id,
                        message_id,
                        room_id,
                        room_seq,
                        target_user_id,
                        received_at,
                        created_at,
                    }
                },
            )
            .collect())
    }

    pub(crate) async fn load_received_intent(
        &self,
        intent_id: SnowflakeId,
    ) -> Result<Option<ReceivedIntent>, IntentStoreError> {
        let row: Option<LoadedReceivedIntentRow> = sqlx::query_as(
            "SELECT message_id, room_id, room_seq, target_user_id, received_at, created_at \
             FROM notification_intents \
             WHERE intent_id = $1 AND state = 'received'",
        )
        .bind(intent_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(
            |(message_id, room_id, room_seq, target_user_id, received_at, created_at)| {
                ReceivedIntent {
                    intent_id,
                    message_id,
                    room_id,
                    room_seq,
                    target_user_id,
                    received_at,
                    created_at,
                }
            },
        ))
    }

    pub(crate) async fn pending_tasks(
        &self,
        intent_id: SnowflakeId,
    ) -> Result<Vec<PendingTask>, IntentStoreError> {
        let rows: Vec<PendingTaskRow> = sqlx::query_as(
            "SELECT t.task_id, t.token_id, t.target_user_id, t.session_id, t.platform, \
                    t.provider, p.device_id, p.state, p.user_id, p.platform, p.session_id, \
                    p.provider \
             FROM notification_tasks t \
             LEFT JOIN push_tokens p ON p.token_id = t.token_id \
             WHERE t.intent_id = $1 AND t.state = 'pending' \
             ORDER BY t.task_id",
        )
        .bind(intent_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    task_id,
                    token_id,
                    target_user_id,
                    session_id,
                    platform,
                    provider,
                    token_device_id,
                    token_state,
                    token_user_id,
                    token_platform,
                    token_session_id,
                    token_provider,
                )| PendingTask {
                    task_id,
                    token_id,
                    target_user_id,
                    session_id,
                    platform,
                    provider,
                    token_device_id,
                    token_state,
                    token_user_id,
                    token_platform,
                    token_session_id,
                    token_provider,
                },
            )
            .collect())
    }

    pub(crate) async fn pending_count(
        &self,
        intent_id: SnowflakeId,
    ) -> Result<i64, IntentStoreError> {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM notification_tasks \
             WHERE intent_id = $1 AND state = 'pending'",
        )
        .bind(intent_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(count)
    }

    pub(crate) async fn due_tasks(
        &self,
        shard: u32,
        limit: i64,
        max_attempts: i32,
    ) -> Result<Vec<DueTask>, IntentStoreError> {
        let rows: Vec<DueTaskRow> = sqlx::query_as(
            "SELECT t.task_id, t.intent_id, t.token_id, t.provider, t.target_user_id, \
                    t.session_id, t.platform, t.message_id, t.room_id, t.room_seq, \
                    i.created_at AS intent_created_at, i.received_at AS intent_received_at, \
                    t.state, t.attempts, i.offline_push, \
                    p.token AS token_value, p.device_id AS token_device_id, \
                    p.state AS token_state, p.user_id AS token_user_id, \
                    p.platform AS token_platform, p.session_id AS token_session_id, \
                    p.provider AS token_provider, b.badge_count AS badge_count \
             FROM notification_tasks t \
             JOIN notification_intents i ON i.intent_id = t.intent_id \
             LEFT JOIN push_tokens p ON p.token_id = t.token_id \
             LEFT JOIN push_device_states b \
               ON b.user_id = t.target_user_id \
              AND b.device_id = p.device_id \
              AND b.session_id = t.session_id \
             WHERE i.shard = $1 AND i.state = 'processed' \
               AND ( \
                   (t.state IN ('pending', 'retry_wait') AND t.available_at <= now() \
                    AND t.attempts < $3) \
                   OR (t.state = 'leased' AND t.lease_until <= now()) \
               ) \
             ORDER BY t.available_at, t.task_id \
             LIMIT $2",
        )
        .bind(i32::try_from(shard).map_err(|_| IntentStoreError)?)
        .bind(limit)
        .bind(max_attempts)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let token = match (
                    row.token_value,
                    row.token_device_id,
                    row.token_state,
                    row.token_user_id,
                    row.token_platform,
                    row.token_session_id,
                    row.token_provider,
                ) {
                    (
                        Some(token),
                        Some(device_id),
                        Some(state),
                        Some(user_id),
                        Some(platform),
                        Some(session_id),
                        Some(provider),
                    ) => Some(DueTaskToken {
                        token,
                        device_id,
                        state,
                        user_id,
                        platform,
                        session_id,
                        provider,
                    }),
                    _ => None,
                };
                DueTask {
                    task_id: row.task_id,
                    intent_id: row.intent_id,
                    token_id: row.token_id,
                    provider: row.provider,
                    target_user_id: row.target_user_id,
                    session_id: row.session_id,
                    platform: row.platform,
                    message_id: row.message_id,
                    room_id: row.room_id,
                    room_seq: row.room_seq,
                    intent_created_at: row.intent_created_at,
                    intent_received_at: row.intent_received_at,
                    state: row.state,
                    attempts: row.attempts,
                    offline_push: row.offline_push,
                    token,
                    badge_count: row.badge_count,
                }
            })
            .collect())
    }

    pub(crate) async fn recover_expired_lease(
        &self,
        task_id: SnowflakeId,
        max_attempts: i32,
        dead_letter: DeadLetterInsert<'_>,
    ) -> Result<LeaseRecovery, IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let row: Option<(i32,)> = sqlx::query_as(
            "SELECT attempts FROM notification_tasks \
             WHERE task_id = $1 AND state = 'leased' AND lease_until <= now() \
             FOR UPDATE",
        )
        .bind(task_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((attempts,)) = row else {
            tx.rollback().await.ok();
            return Ok(LeaseRecovery::Gone);
        };
        sqlx::query(
            "UPDATE notification_attempts \
             SET finished_at = now(), result_class = 'unknown', \
                 error_code = 'provider_unknown_outcome' \
             WHERE task_id = $1 AND result_class IS NULL",
        )
        .bind(task_id)
        .execute(&mut *tx)
        .await?;
        if attempts >= max_attempts {
            sqlx::query(
                "UPDATE notification_tasks \
                 SET state = 'failed_terminal', \
                     last_error_code = 'provider_unknown_outcome', \
                     lease_owner = NULL, lease_until = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE task_id = $1",
            )
            .bind(task_id)
            .execute(&mut *tx)
            .await?;
            let inserted = insert_task_dead_letter(&mut tx, task_id, &dead_letter).await?;
            tx.commit().await?;
            Ok(LeaseRecovery::Failed {
                dead_letter_inserted: inserted,
            })
        } else {
            sqlx::query(
                "UPDATE notification_tasks \
                 SET state = 'pending', available_at = now(), \
                     last_error_code = 'provider_unknown_outcome', \
                     lease_owner = NULL, lease_until = NULL, \
                     finished_at = NULL, updated_at = now() \
                 WHERE task_id = $1",
            )
            .bind(task_id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(LeaseRecovery::Requeued)
        }
    }

    pub(crate) async fn claim_provider_attempt(
        &self,
        task_id: SnowflakeId,
        attempt_id: SnowflakeId,
        worker_value: &str,
        lease_until: DateTime<Utc>,
        max_attempts: i32,
    ) -> Result<Option<ClaimedAttempt>, IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let attempts: Option<i32> = sqlx::query_scalar(
            "UPDATE notification_tasks t \
             SET state = 'leased', attempts = t.attempts + 1, \
                 lease_owner = $2, lease_until = $3, updated_at = now() \
             WHERE t.task_id = $1 \
               AND t.state IN ('pending', 'retry_wait') \
               AND t.available_at <= now() \
               AND t.attempts < $4 \
               AND EXISTS ( \
                   SELECT 1 FROM notification_intents i \
                   WHERE i.intent_id = t.intent_id AND i.state = 'processed') \
               AND EXISTS ( \
                   SELECT 1 FROM push_tokens p \
                   WHERE p.token_id = t.token_id AND p.state = 'active') \
             RETURNING t.attempts",
        )
        .bind(task_id)
        .bind(worker_value)
        .bind(lease_until)
        .bind(max_attempts)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(attempts) = attempts else {
            tx.rollback().await.ok();
            return Ok(None);
        };
        let attempt_number: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(attempt_number), 0) + 1 \
             FROM notification_attempts WHERE task_id = $1",
        )
        .bind(task_id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO notification_attempts \
                 (attempt_id, task_id, attempt_number, provider, started_at) \
             SELECT $1, t.task_id, $3, t.provider, now() \
             FROM notification_tasks t WHERE t.task_id = $2",
        )
        .bind(attempt_id)
        .bind(task_id)
        .bind(attempt_number)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(ClaimedAttempt {
            attempt_number,
            attempts,
        }))
    }

    pub(crate) async fn finalize_task_attempt(
        &self,
        finalization: AttemptFinalization<'_>,
    ) -> Result<AttemptFinalizeOutcome, IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let row: Option<(String, Option<String>, SnowflakeId)> = sqlx::query_as(
            "SELECT state, lease_owner, token_id \
             FROM notification_tasks WHERE task_id = $1 FOR UPDATE",
        )
        .bind(finalization.task_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((state, lease_owner, token_id)) = row else {
            tx.rollback().await.ok();
            return Ok(AttemptFinalizeOutcome::LeaseLost);
        };
        if state != "leased" || lease_owner.as_deref() != Some(finalization.worker_value) {
            tx.rollback().await.ok();
            return Ok(AttemptFinalizeOutcome::LeaseLost);
        }
        let updated = sqlx::query(
            "UPDATE notification_attempts \
             SET finished_at = now(), result_class = $2, provider_code = $3, \
                 error_code = $4, provider_message_id = $5 \
             WHERE attempt_id = $1 AND task_id = $6 AND result_class IS NULL",
        )
        .bind(finalization.attempt_id)
        .bind(finalization.result_class)
        .bind(finalization.provider_code)
        .bind(finalization.error_code)
        .bind(finalization.provider_message_id)
        .bind(finalization.task_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated == 0 {
            tx.rollback().await.ok();
            return Ok(AttemptFinalizeOutcome::LeaseLost);
        }

        let mut dead_letter_inserted = false;
        match finalization.transition {
            AttemptTransition::Succeeded => {
                sqlx::query(
                    "UPDATE notification_tasks \
                     SET state = 'succeeded', last_error_code = NULL, \
                         lease_owner = NULL, lease_until = NULL, \
                         finished_at = now(), updated_at = now() \
                     WHERE task_id = $1",
                )
                .bind(finalization.task_id)
                .execute(&mut *tx)
                .await?;
            }
            AttemptTransition::RetryWait { available_at } => {
                sqlx::query(
                    "UPDATE notification_tasks \
                     SET state = 'retry_wait', available_at = $2, \
                         last_error_code = $3, lease_owner = NULL, \
                         lease_until = NULL, finished_at = NULL, \
                         updated_at = now() \
                     WHERE task_id = $1",
                )
                .bind(finalization.task_id)
                .bind(available_at)
                .bind(
                    finalization
                        .error_code
                        .unwrap_or("provider_unknown_outcome"),
                )
                .execute(&mut *tx)
                .await?;
            }
            AttemptTransition::FailedTerminal { invalidate_token } => {
                sqlx::query(
                    "UPDATE notification_tasks \
                     SET state = 'failed_terminal', last_error_code = $2, \
                         lease_owner = NULL, lease_until = NULL, \
                         finished_at = now(), updated_at = now() \
                     WHERE task_id = $1",
                )
                .bind(finalization.task_id)
                .bind(
                    finalization
                        .error_code
                        .unwrap_or("provider_unknown_outcome"),
                )
                .execute(&mut *tx)
                .await?;
                if invalidate_token {
                    sqlx::query(
                        "UPDATE push_tokens SET state = 'invalid', updated_at = now() \
                         WHERE token_id = $1 AND state = 'active'",
                    )
                    .bind(token_id)
                    .execute(&mut *tx)
                    .await?;
                }
                if let Some(dead_letter) = finalization.dead_letter.as_ref() {
                    dead_letter_inserted =
                        insert_task_dead_letter(&mut tx, finalization.task_id, dead_letter).await?;
                }
            }
        }
        tx.commit().await?;
        Ok(AttemptFinalizeOutcome::Finalized {
            dead_letter_inserted,
        })
    }

    pub(crate) async fn skip_due_task(
        &self,
        task_id: SnowflakeId,
        reason: &'static str,
        invalidate_token_id: Option<SnowflakeId>,
    ) -> Result<bool, IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let row: Option<(SnowflakeId,)> = sqlx::query_as(
            "SELECT token_id FROM notification_tasks \
             WHERE task_id = $1 AND state IN ('pending', 'retry_wait') \
               AND available_at <= now() \
             FOR UPDATE",
        )
        .bind(task_id)
        .fetch_optional(&mut *tx)
        .await?;
        if row.is_none() {
            tx.rollback().await.ok();
            return Ok(false);
        }
        let affected = sqlx::query(
            "UPDATE notification_tasks \
             SET state = 'skipped', last_error_code = $2, \
                 lease_owner = NULL, lease_until = NULL, \
                 finished_at = now(), updated_at = now() \
             WHERE task_id = $1",
        )
        .bind(task_id)
        .bind(reason)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if let Some(token_id) = invalidate_token_id {
            sqlx::query(
                "UPDATE push_tokens SET state = 'invalid', updated_at = now() \
                 WHERE token_id = $1 AND state = 'active'",
            )
            .bind(token_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(affected > 0)
    }

    pub(crate) async fn defer_due_task(
        &self,
        task_id: SnowflakeId,
        available_at: DateTime<Utc>,
        reason: &'static str,
    ) -> Result<bool, IntentStoreError> {
        let affected = sqlx::query(
            "UPDATE notification_tasks \
             SET state = 'retry_wait', available_at = $2, \
                 last_error_code = $3, lease_owner = NULL, \
                 lease_until = NULL, finished_at = NULL, updated_at = now() \
             WHERE task_id = $1 AND state IN ('pending', 'retry_wait') \
               AND available_at <= now()",
        )
        .bind(task_id)
        .bind(available_at)
        .bind(reason)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(affected > 0)
    }

    pub(crate) async fn timeout_precheck_task(
        &self,
        task_id: SnowflakeId,
        reason: &'static str,
        dead_letter: DeadLetterInsert<'_>,
    ) -> Result<bool, IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let row: Option<(SnowflakeId,)> = sqlx::query_as(
            "SELECT task_id FROM notification_tasks \
             WHERE task_id = $1 AND state IN ('pending', 'retry_wait') \
               AND available_at <= now() \
             FOR UPDATE",
        )
        .bind(task_id)
        .fetch_optional(&mut *tx)
        .await?;
        if row.is_none() {
            tx.rollback().await.ok();
            return Ok(false);
        }
        sqlx::query(
            "UPDATE notification_tasks \
             SET state = 'skipped', last_error_code = $2, \
                 lease_owner = NULL, lease_until = NULL, \
                 finished_at = now(), updated_at = now() \
             WHERE task_id = $1",
        )
        .bind(task_id)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
        let inserted = insert_task_dead_letter(&mut tx, task_id, &dead_letter).await?;
        tx.commit().await?;
        Ok(inserted)
    }

    pub(crate) async fn skip_tasks(
        &self,
        intent_id: SnowflakeId,
        task_ids: &[SnowflakeId],
        reason: &str,
    ) -> Result<u64, IntentStoreError> {
        if task_ids.is_empty() {
            return Ok(0);
        }
        let affected = sqlx::query(
            "UPDATE notification_tasks \
             SET state = 'skipped', last_error_code = $3, \
                 finished_at = now(), updated_at = now() \
             WHERE intent_id = $1 AND task_id = ANY($2::bigint[]) AND state = 'pending'",
        )
        .bind(intent_id)
        .bind(task_ids)
        .bind(reason)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(affected)
    }

    pub(crate) async fn skip_all_pending_and_mark_processed(
        &self,
        intent_id: SnowflakeId,
        reason: &str,
    ) -> Result<u64, IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let affected = sqlx::query(
            "UPDATE notification_tasks \
             SET state = 'skipped', last_error_code = $2, \
                 finished_at = now(), updated_at = now() \
             WHERE intent_id = $1 AND state = 'pending'",
        )
        .bind(intent_id)
        .bind(reason)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        sqlx::query(
            "UPDATE notification_intents SET state = 'processed' \
             WHERE intent_id = $1 AND state = 'received'",
        )
        .bind(intent_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(affected)
    }

    pub(crate) async fn invalidate_tokens(
        &self,
        token_ids: &[SnowflakeId],
    ) -> Result<u64, IntentStoreError> {
        if token_ids.is_empty() {
            return Ok(0);
        }
        let affected = sqlx::query(
            "UPDATE push_tokens SET state = 'invalid', updated_at = now() \
             WHERE token_id = ANY($1::bigint[]) AND state = 'active'",
        )
        .bind(token_ids)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(affected)
    }

    pub(crate) async fn mark_processed_if_no_pending(
        &self,
        intent_id: SnowflakeId,
    ) -> Result<u64, IntentStoreError> {
        let affected = sqlx::query(
            "UPDATE notification_intents i \
             SET state = CASE \
                 WHEN EXISTS (SELECT 1 FROM notification_tasks t WHERE t.intent_id = i.intent_id) \
                 THEN 'processed' ELSE 'no_target' END \
             WHERE i.intent_id = $1 AND i.state = 'received' \
               AND NOT EXISTS (\
                   SELECT 1 FROM notification_tasks t \
                   WHERE t.intent_id = i.intent_id AND t.state = 'pending')",
        )
        .bind(intent_id)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(affected)
    }

    pub(crate) async fn mark_processed(
        &self,
        intent_id: SnowflakeId,
    ) -> Result<u64, IntentStoreError> {
        let affected = sqlx::query(
            "UPDATE notification_intents SET state = 'processed' \
             WHERE intent_id = $1 AND state = 'received'",
        )
        .bind(intent_id)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(affected)
    }

    pub(crate) async fn fail_timeout(
        &self,
        intent_id: SnowflakeId,
        reason: &str,
    ) -> Result<u64, IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let affected = sqlx::query(
            "UPDATE notification_tasks \
             SET state = 'skipped', last_error_code = $2, \
                 finished_at = now(), updated_at = now() \
             WHERE intent_id = $1 AND state = 'pending'",
        )
        .bind(intent_id)
        .bind(reason)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        sqlx::query(
            "UPDATE notification_intents SET state = 'failed' \
             WHERE intent_id = $1 AND state = 'received'",
        )
        .bind(intent_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(affected)
    }

    pub(crate) async fn ensure_dead_letter(
        &self,
        ids: &IdGenerator,
        source_id: SnowflakeId,
        reason: &str,
        snapshot: &serde_json::Value,
    ) -> Result<bool, IntentStoreError> {
        if !snapshot.is_object() {
            return Err(IntentStoreError);
        }
        let mut tx = self.pool.begin().await?;
        let existing: Option<SnowflakeId> = sqlx::query_scalar(
            "SELECT dlq_id FROM notification_dead_letters \
             WHERE source_type = 'intent' AND source_id = $1 AND reason_code = $2 \
               AND state = 'open' \
             LIMIT 1",
        )
        .bind(source_id)
        .bind(reason)
        .fetch_optional(&mut *tx)
        .await?;
        if existing.is_some() {
            tx.commit().await?;
            return Ok(false);
        }
        let dlq_id = ids.next().map_err(|_| IntentStoreError)?;
        sqlx::query(
            "INSERT INTO notification_dead_letters \
                 (dlq_id, source_type, source_id, reason_code, payload_snapshot) \
             VALUES ($1, 'intent', $2, $3, $4)",
        )
        .bind(dlq_id)
        .bind(source_id)
        .bind(reason)
        .bind(snapshot)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }
}

async fn insert_task_dead_letter(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    task_id: SnowflakeId,
    dead_letter: &DeadLetterInsert<'_>,
) -> Result<bool, IntentStoreError> {
    if !dead_letter.snapshot.is_object() {
        return Err(IntentStoreError);
    }
    let existing: Option<SnowflakeId> = sqlx::query_scalar(
        "SELECT dlq_id FROM notification_dead_letters \
         WHERE source_type = 'task' AND source_id = $1 AND reason_code = $2 \
           AND state = 'open' \
         LIMIT 1",
    )
    .bind(task_id)
    .bind(dead_letter.reason_code)
    .fetch_optional(&mut **tx)
    .await?;
    if existing.is_some() {
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO notification_dead_letters \
             (dlq_id, source_type, source_id, reason_code, payload_snapshot) \
         VALUES ($1, 'task', $2, $3, $4)",
    )
    .bind(dead_letter.dlq_id)
    .bind(task_id)
    .bind(dead_letter.reason_code)
    .bind(dead_letter.snapshot)
    .execute(&mut **tx)
    .await?;
    Ok(true)
}
