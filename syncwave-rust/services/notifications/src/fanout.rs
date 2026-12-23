use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use syncwave_platform::id::{IdGenerator, SnowflakeId};

use crate::{
    intent::{FanoutSource, FANOUT_PAGE_SIZE},
    store::IntentStoreError,
};

#[derive(sqlx::FromRow)]
pub(crate) struct PendingFanout {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub room_acl_version: i64,
    pub created_at: DateTime<Utc>,
    pub started_at: DateTime<Utc>,
    pub after_user_id: Option<SnowflakeId>,
    generation: i64,
    failures: i32,
    offline_push: Value,
}

#[derive(sqlx::FromRow)]
struct ActiveToken {
    user_id: SnowflakeId,
    token_id: SnowflakeId,
    provider: String,
    session_id: SnowflakeId,
    platform: String,
}

pub(crate) struct FanoutStore {
    pool: PgPool,
    providers: Vec<String>,
}

pub(crate) enum FanoutReceipt {
    Inserted,
    Duplicate,
    Conflict,
}

impl FanoutStore {
    pub(crate) fn new(pool: PgPool, providers: Vec<String>) -> Self {
        Self { pool, providers }
    }

    pub(crate) async fn accept(
        &self,
        source: &FanoutSource,
        shard: u32,
    ) -> Result<FanoutReceipt, IntentStoreError> {
        let data = serde_json::to_value(&source.offline_push).map_err(|_| IntentStoreError)?;
        let fingerprint = Sha256::digest(
            serde_json::to_vec(&json!([
                source.room_id,
                source.room_seq,
                source.sender_id,
                source.room_acl_version,
                data
            ]))
            .map_err(|_| IntentStoreError)?,
        )
        .to_vec();
        let (state, offline_push) = if self.providers.is_empty() {
            ("no_target", None)
        } else {
            ("pending", Some(data))
        };
        let inserted = sqlx::query(
            "INSERT INTO notification_fanouts \
                (message_id, event_id, room_id, room_seq, sender_id, room_acl_version, shard, \
                 created_at, started_at, state, offline_push, source_fingerprint) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, $9, $10, $11) \
             ON CONFLICT DO NOTHING",
        )
        .bind(source.message_id)
        .bind(source.event_id)
        .bind(source.room_id)
        .bind(source.room_seq)
        .bind(source.sender_id)
        .bind(source.room_acl_version)
        .bind(shard as i32)
        .bind(source.created_at)
        .bind(state)
        .bind(offline_push)
        .bind(&fingerprint)
        .execute(&self.pool)
        .await?;
        if inserted.rows_affected() == 1 {
            return Ok(FanoutReceipt::Inserted);
        }
        let existing: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT source_fingerprint FROM notification_fanouts WHERE message_id = $1",
        )
        .bind(source.message_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(if existing.as_deref() == Some(fingerprint.as_slice()) {
            FanoutReceipt::Duplicate
        } else {
            FanoutReceipt::Conflict
        })
    }

    pub(crate) async fn due(&self, shard: u32) -> Result<Vec<PendingFanout>, IntentStoreError> {
        Ok(sqlx::query_as(
            "SELECT message_id, room_id, room_seq, sender_id, room_acl_version, created_at, \
                    started_at, after_user_id, generation, failures, offline_push \
             FROM notification_fanouts \
             WHERE shard = $1 AND state = 'pending' AND available_at <= now() \
             ORDER BY available_at, message_id LIMIT 32",
        )
        .bind(shard as i32)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn apply_page(
        &self,
        ids: &IdGenerator,
        source: &PendingFanout,
        shard: u32,
        users: &[SnowflakeId],
    ) -> Result<(), IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let current: Option<i32> = sqlx::query_scalar(
            "SELECT targets FROM notification_fanouts \
             WHERE message_id = $1 AND state = 'pending' AND generation = $2 FOR UPDATE",
        )
        .bind(source.message_id)
        .bind(source.generation)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(mut targets) = current else {
            return Ok(());
        };

        if !users.is_empty() && !self.providers.is_empty() {
            let tokens: Vec<ActiveToken> = sqlx::query_as(
                "SELECT user_id, token_id, provider, session_id, platform FROM push_tokens \
                 WHERE user_id = ANY($1) AND state = 'active' AND provider = ANY($2) \
                 ORDER BY user_id, token_id",
            )
            .bind(users.iter().map(|user| user.get()).collect::<Vec<_>>())
            .bind(&self.providers)
            .fetch_all(&mut *tx)
            .await?;
            for group in tokens.chunk_by(|left, right| left.user_id == right.user_id) {
                let user_id = group[0].user_id;
                let mut platforms: Vec<&str> =
                    group.iter().map(|token| token.platform.as_str()).collect();
                platforms.sort_unstable();
                platforms.dedup();
                let intent_id = ids.next().map_err(|_| IntentStoreError)?;
                let written = sqlx::query(
                    "INSERT INTO notification_intents \
                        (intent_id, message_id, room_id, room_seq, sender_id, target_user_id, \
                         target_platforms, payload_version, received_at, created_at, state, shard, offline_push) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, 1, now(), $8, 'received', $9, $10) \
                     ON CONFLICT (message_id, target_user_id) DO NOTHING",
                )
                .bind(intent_id)
                .bind(source.message_id)
                .bind(source.room_id)
                .bind(source.room_seq)
                .bind(source.sender_id)
                .bind(user_id)
                .bind(platforms)
                .bind(source.started_at)
                .bind(shard as i32)
                .bind(&source.offline_push)
                .execute(&mut *tx)
                .await?;
                if written.rows_affected() == 0 {
                    continue;
                }
                for token in group {
                    let task_id = ids.next().map_err(|_| IntentStoreError)?;
                    sqlx::query(
                        "INSERT INTO notification_tasks \
                            (task_id, intent_id, token_id, provider, target_user_id, session_id, \
                             platform, message_id, room_id, room_seq, state) \
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'pending')",
                    )
                    .bind(task_id)
                    .bind(intent_id)
                    .bind(token.token_id)
                    .bind(&token.provider)
                    .bind(user_id)
                    .bind(token.session_id)
                    .bind(&token.platform)
                    .bind(source.message_id)
                    .bind(source.room_id)
                    .bind(source.room_seq)
                    .execute(&mut *tx)
                    .await?;
                }
                targets += 1;
            }
        }

        let state = if users.len() == FANOUT_PAGE_SIZE {
            "pending"
        } else if targets == 0 {
            "no_target"
        } else {
            "expanded"
        };
        sqlx::query(
            "UPDATE notification_fanouts SET state = $2, available_at = now(), generation = generation + 1, \
                    after_user_id = $3, targets = $4, failures = 0, last_error_code = NULL, \
                    offline_push = CASE WHEN $2 = 'pending' THEN offline_push ELSE NULL END \
             WHERE message_id = $1",
        )
        .bind(source.message_id)
        .bind(state)
        .bind(users.last().copied().or(source.after_user_id))
        .bind(targets)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn defer(&self, source: &PendingFanout) -> Result<(), IntentStoreError> {
        let delay = 1i32 << (source.failures.clamp(0, 5) as u32);
        sqlx::query(
            "UPDATE notification_fanouts SET failures = failures + 1, generation = generation + 1, \
                    available_at = now() + $3 * interval '1 second', \
                    last_error_code = 'fanout_collaboration_unavailable' \
             WHERE message_id = $1 AND state = 'pending' AND generation = $2",
        )
        .bind(source.message_id)
        .bind(source.generation)
        .bind(delay)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn expire(
        &self,
        ids: &IdGenerator,
        source: &PendingFanout,
        shard: u32,
    ) -> Result<(), IntentStoreError> {
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "UPDATE notification_fanouts SET state = 'failed', generation = generation + 1, \
                    last_error_code = 'fanout_precheck_timeout' \
             WHERE message_id = $1 AND state = 'pending' AND generation = $2",
        )
        .bind(source.message_id)
        .bind(source.generation)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 0 {
            let dlq_id = ids.next().map_err(|_| IntentStoreError)?;
            let snapshot = json!({
                "message_id": source.message_id,
                "room_id": source.room_id,
                "created_at": source.created_at,
                "shard": shard,
            });
            sqlx::query(
                "INSERT INTO notification_dead_letters \
                    (dlq_id, source_type, source_id, reason_code, payload_snapshot) \
                 VALUES ($1, 'fanout', $2, 'fanout_precheck_timeout', $3)",
            )
            .bind(dlq_id)
            .bind(source.message_id)
            .bind(snapshot)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
