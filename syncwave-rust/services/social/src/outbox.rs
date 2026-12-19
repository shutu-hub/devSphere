use crate::error::ServiceError;
use async_nats::HeaderMap;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool, Postgres, Transaction};
use std::{collections::VecDeque, env, time::Duration};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, SnowflakeId},
    SafeError,
};
use tokio_util::sync::CancellationToken;
use url::Url;

const FILES_REF_EVENTS_STREAM: &str = "SYNCWAVE_FILES_REF_EVENTS";
const EVENT_SCHEMA_VERSION: i32 = 2;
const MAX_FILE_IDS_PER_EVENT: usize = 8;
const DEFAULT_LEASE_MS: u64 = 30_000;
const DEFAULT_POLL_MS: u64 = 500;
const DEFAULT_BATCH: i64 = 50;
const DEFAULT_PUBLISH_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_MAX_ATTEMPTS: i32 = 5;
const DEFAULT_BACKOFF_BASE_MS: u64 = 1_000;
const DEFAULT_BACKOFF_MAX_MS: u64 = 30_000;

#[derive(Clone, Debug)]
pub struct OutboxConfig {
    pub postgres_url: String,
    pub nats_url: String,
    pub nats_user: String,
    pub nats_password: String,
    pub worker_id: String,
    pub lease_ms: i64,
    pub poll_interval: Duration,
    pub batch_size: i64,
    pub publish_timeout: Duration,
    pub max_attempts: i32,
    pub backoff_base_ms: i64,
    pub backoff_max_ms: i64,
}

fn bounded_ms(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<Duration, SafeError> {
    let value = match get(key) {
        Some(raw) => raw
            .parse::<u64>()
            .map_err(|_| SafeError("social_outbox_invalid_timing_config"))?,
        None => default,
    };
    if !(min..=max).contains(&value) {
        return Err(SafeError("social_outbox_invalid_timing_config"));
    }
    Ok(Duration::from_millis(value))
}

fn safe_worker_id(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn validate_postgres_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "postgres" | "postgresql")
        && url.host_str().is_some()
        && url.username() == "syncwave_social_runtime"
        && url.password().is_some()
        && url.path() == "/syncwave_social"
        && url.query().is_none()
        && url.fragment().is_none()
}

fn validate_nats_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.scheme() == "nats"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

impl OutboxConfig {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|key| env::var(key).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let postgres_url = get("SYNCWAVE_POSTGRES_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("social_outbox_missing_postgres"))?;
        if !validate_postgres_url(&postgres_url) {
            return Err(SafeError("social_outbox_invalid_postgres_url"));
        }
        let nats_url = get("SYNCWAVE_NATS_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("social_outbox_missing_nats"))?;
        if !validate_nats_url(&nats_url) {
            return Err(SafeError("social_outbox_invalid_nats_url"));
        }
        let nats_user = get("SYNCWAVE_SOCIAL_NATS_USER")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("social_outbox_missing_nats_credentials"))?;
        if nats_user != "social" {
            return Err(SafeError("social_outbox_nats_user_mismatch"));
        }
        let nats_password = get("SYNCWAVE_SOCIAL_NATS_PASSWORD")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("social_outbox_missing_nats_credentials"))?;
        let lease = bounded_ms(
            &get,
            "SYNCWAVE_SOCIAL_OUTBOX_LEASE_MS",
            DEFAULT_LEASE_MS,
            100,
            60_000,
        )?;
        let poll = bounded_ms(
            &get,
            "SYNCWAVE_SOCIAL_OUTBOX_POLL_MS",
            DEFAULT_POLL_MS,
            10,
            10_000,
        )?;
        let publish_timeout = bounded_ms(
            &get,
            "SYNCWAVE_SOCIAL_OUTBOX_PUBLISH_TIMEOUT_MS",
            DEFAULT_PUBLISH_TIMEOUT_MS,
            100,
            30_000,
        )?;
        let backoff_base = bounded_ms(
            &get,
            "SYNCWAVE_SOCIAL_OUTBOX_BACKOFF_BASE_MS",
            DEFAULT_BACKOFF_BASE_MS,
            10,
            10_000,
        )?;
        let backoff_max = bounded_ms(
            &get,
            "SYNCWAVE_SOCIAL_OUTBOX_BACKOFF_MAX_MS",
            DEFAULT_BACKOFF_MAX_MS,
            100,
            60_000,
        )?;
        let batch_size = get("SYNCWAVE_SOCIAL_OUTBOX_BATCH_SIZE")
            .map(|raw| {
                raw.parse::<i64>()
                    .map_err(|_| SafeError("social_outbox_invalid_batch_size"))
            })
            .transpose()?
            .unwrap_or(DEFAULT_BATCH);
        if !(1..=100).contains(&batch_size) {
            return Err(SafeError("social_outbox_invalid_batch_size"));
        }
        let max_attempts = get("SYNCWAVE_SOCIAL_OUTBOX_MAX_ATTEMPTS")
            .map(|raw| {
                raw.parse::<i32>()
                    .map_err(|_| SafeError("social_outbox_invalid_max_attempts"))
            })
            .transpose()?
            .unwrap_or(DEFAULT_MAX_ATTEMPTS);
        if !(1..=10).contains(&max_attempts) {
            return Err(SafeError("social_outbox_invalid_max_attempts"));
        }
        let worker_id = match get("SYNCWAVE_SOCIAL_OUTBOX_WORKER_ID") {
            Some(value) if safe_worker_id(&value) => value,
            Some(_) => return Err(SafeError("social_outbox_invalid_worker_id")),
            None => format!("social-outbox-{}", random_correlation_id()),
        };
        Ok(Self {
            postgres_url,
            nats_url,
            nats_user,
            nats_password,
            worker_id,
            lease_ms: lease.as_millis() as i64,
            poll_interval: poll,
            batch_size,
            publish_timeout,
            max_attempts,
            backoff_base_ms: backoff_base.as_millis() as i64,
            backoff_max_ms: backoff_max.as_millis() as i64,
        })
    }
}

/// Writes file-reference events into the Social Outbox inside the caller's
/// local transaction. File ids are chunked to the existing Files event limit.
/// No network or object-store call happens here.
#[allow(clippy::too_many_arguments)]
pub async fn enqueue_file_reference_event(
    tx: &mut Transaction<'_, Postgres>,
    generator: &IdGenerator,
    event_type: &str,
    aggregate_type: &str,
    aggregate_id: SnowflakeId,
    aggregate_version: i64,
    ref_type: &str,
    ref_id: SnowflakeId,
    ref_version: i64,
    file_ids: &[SnowflakeId],
) -> Result<(), ServiceError> {
    if !matches!(
        event_type,
        "file.reference.confirmed" | "file.reference.released"
    ) || !matches!(aggregate_type, "moment" | "user")
        || aggregate_version <= 0
        || ref_version <= 0
        || aggregate_id != ref_id
    {
        return Err(ServiceError::Internal);
    }
    for chunk in file_ids.chunks(MAX_FILE_IDS_PER_EVENT) {
        let event_id = generator.next().map_err(|_| ServiceError::Internal)?;
        let payload = json!({
            "ref_type": ref_type,
            "ref_id": ref_id,
            "ref_version": ref_version,
            "file_ids": chunk,
        });
        sqlx::query(
            "INSERT INTO outbox_events \
             (id, event_type, schema_version, aggregate_type, aggregate_id, \
              aggregate_version, trace_id, payload) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(event_id)
        .bind(event_type)
        .bind(EVENT_SCHEMA_VERSION)
        .bind(aggregate_type)
        .bind(aggregate_id)
        .bind(aggregate_version)
        .bind(random_correlation_id())
        .bind(payload)
        .execute(&mut **tx)
        .await
        .map_err(crate::error::db_error)?;
    }
    Ok(())
}

#[derive(Debug, sqlx::FromRow)]
struct OutboxRow {
    id: SnowflakeId,
    event_type: String,
    schema_version: i32,
    aggregate_id: SnowflakeId,
    aggregate_version: i64,
    trace_id: String,
    payload: Value,
    created_at: DateTime<Utc>,
    claim_generation: i64,
    attempts: i32,
}

fn subject_for(event_type: &str) -> Option<&'static str> {
    match event_type {
        "file.reference.confirmed" => Some("events.files.file_reference.confirmed"),
        "file.reference.released" => Some("events.files.file_reference.released"),
        _ => None,
    }
}

fn encode_envelope(row: &OutboxRow) -> Result<Vec<u8>, ()> {
    let envelope = json!({
        "event_id": row.id,
        "event_type": row.event_type,
        "schema_version": row.schema_version,
        "aggregate_id": row.aggregate_id,
        "aggregate_version": row.aggregate_version,
        "occurred_at": row.created_at,
        "trace_id": row.trace_id,
        "data": row.payload,
    });
    serde_json::to_vec(&envelope).map_err(|_| ())
}

struct OutboxWorker {
    config: OutboxConfig,
    pool: PgPool,
    js: async_nats::jetstream::Context,
}

impl OutboxWorker {
    async fn claim_batch(&self) -> Result<VecDeque<OutboxRow>, SafeError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| SafeError("social_outbox_database_unavailable"))?;
        sqlx::query(
            "UPDATE outbox_events SET status = 'failed', failed_at = now(), \
             last_error = 'social_outbox_max_attempts', claim_expires_at = NULL \
             WHERE status = 'pending' AND attempts >= $1 \
             AND claim_expires_at IS NOT NULL AND claim_expires_at <= now()",
        )
        .bind(self.config.max_attempts)
        .execute(&mut *tx)
        .await
        .map_err(|_| SafeError("social_outbox_store_error"))?;
        let rows = sqlx::query_as::<_, OutboxRow>(
            "WITH candidates AS ( \
               SELECT id FROM outbox_events \
               WHERE status = 'pending' AND available_at <= now() AND attempts < $2 \
                 AND (claim_expires_at IS NULL OR claim_expires_at <= now()) \
               ORDER BY available_at, id LIMIT $3 FOR UPDATE SKIP LOCKED \
             ) \
             UPDATE outbox_events e \
             SET claimed_by = $1, claim_generation = e.claim_generation + 1, \
                 claim_expires_at = now() + ($4 * interval '1 millisecond'), \
                 attempts = e.attempts + 1 \
             FROM candidates c WHERE e.id = c.id \
             RETURNING e.id, e.event_type, e.schema_version, e.aggregate_id, \
                       e.aggregate_version, e.trace_id, e.payload, e.created_at, \
                       e.claim_generation, e.attempts",
        )
        .bind(&self.config.worker_id)
        .bind(self.config.max_attempts)
        .bind(self.config.batch_size)
        .bind(self.config.lease_ms)
        .fetch_all(&mut *tx)
        .await
        .map_err(|_| SafeError("social_outbox_store_error"))?;
        tx.commit()
            .await
            .map_err(|_| SafeError("social_outbox_store_error"))?;
        Ok(rows.into())
    }

    async fn mark_published(&self, row: &OutboxRow) -> Result<(), SafeError> {
        let result = sqlx::query(
            "UPDATE outbox_events SET status = 'published', published_at = now(), \
             last_error = NULL, claim_expires_at = NULL \
             WHERE id = $1 AND claimed_by = $2 AND claim_generation = $3 AND status = 'pending'",
        )
        .bind(row.id)
        .bind(&self.config.worker_id)
        .bind(row.claim_generation)
        .execute(&self.pool)
        .await
        .map_err(|_| SafeError("social_outbox_store_error"))?;
        if result.rows_affected() != 1 {
            tracing::warn!(
                code = "social_outbox_fenced",
                event_id = %row.id,
                claim_generation = row.claim_generation
            );
        }
        Ok(())
    }

    async fn mark_retry_or_failed(
        &self,
        row: &OutboxRow,
        code: &'static str,
    ) -> Result<(), SafeError> {
        if row.attempts >= self.config.max_attempts {
            return self.mark_failed(row, code).await;
        }
        let exponent = (row.attempts - 1).clamp(0, 10) as u32;
        let backoff_ms =
            (self.config.backoff_base_ms * (1i64 << exponent)).min(self.config.backoff_max_ms);
        let result = sqlx::query(
            "UPDATE outbox_events SET status = 'pending', \
             available_at = now() + ($4 * interval '1 millisecond'), \
             claimed_by = NULL, claim_expires_at = NULL, last_error = $5 \
             WHERE id = $1 AND claimed_by = $2 AND claim_generation = $3 \
               AND status = 'pending'",
        )
        .bind(row.id)
        .bind(&self.config.worker_id)
        .bind(row.claim_generation)
        .bind(backoff_ms)
        .bind(code)
        .execute(&self.pool)
        .await
        .map_err(|_| SafeError("social_outbox_store_error"))?;
        if result.rows_affected() != 1 {
            tracing::warn!(
                code = "social_outbox_fenced",
                event_id = %row.id,
                claim_generation = row.claim_generation
            );
        }
        Ok(())
    }

    async fn mark_failed(&self, row: &OutboxRow, code: &'static str) -> Result<(), SafeError> {
        let result = sqlx::query(
            "UPDATE outbox_events SET status = 'failed', failed_at = now(), \
             last_error = $4, claim_expires_at = NULL \
             WHERE id = $1 AND claimed_by = $2 AND claim_generation = $3 \
               AND status = 'pending'",
        )
        .bind(row.id)
        .bind(&self.config.worker_id)
        .bind(row.claim_generation)
        .bind(code)
        .execute(&self.pool)
        .await
        .map_err(|_| SafeError("social_outbox_store_error"))?;
        if result.rows_affected() != 1 {
            tracing::warn!(
                code = "social_outbox_fenced",
                event_id = %row.id,
                claim_generation = row.claim_generation
            );
        }
        Ok(())
    }

    async fn release_claim(&self, row: &OutboxRow) -> Result<(), SafeError> {
        sqlx::query(
            "UPDATE outbox_events SET attempts = GREATEST(attempts - 1, 0), \
             claimed_by = NULL, claim_expires_at = NULL \
             WHERE id = $1 AND claimed_by = $2 AND claim_generation = $3 AND status = 'pending'",
        )
        .bind(row.id)
        .bind(&self.config.worker_id)
        .bind(row.claim_generation)
        .execute(&self.pool)
        .await
        .map_err(|_| SafeError("social_outbox_store_error"))?;
        Ok(())
    }

    async fn run_once(&self, stop: &CancellationToken) -> Result<usize, SafeError> {
        let mut rows = self.claim_batch().await.inspect_err(|_| {
            tracing::error!(code = "social_outbox_claim_failed");
        })?;
        let mut processed = 0usize;
        while let Some(row) = rows.pop_front() {
            if stop.is_cancelled() {
                for remaining in std::iter::once(row).chain(rows) {
                    self.release_claim(&remaining).await?;
                }
                break;
            }
            if row.schema_version != EVENT_SCHEMA_VERSION {
                self.mark_failed(&row, "social_outbox_unsupported_schema_version")
                    .await?;
                processed += 1;
                continue;
            }
            let Some(subject) = subject_for(&row.event_type) else {
                self.mark_failed(&row, "social_outbox_unknown_event_type")
                    .await?;
                processed += 1;
                continue;
            };
            let Ok(payload) = encode_envelope(&row) else {
                self.mark_failed(&row, "social_outbox_payload_encoding_failed")
                    .await?;
                processed += 1;
                continue;
            };
            let mut headers = HeaderMap::new();
            headers.insert("Nats-Msg-Id", row.id.to_string());
            let publish = tokio::time::timeout(self.config.publish_timeout, async {
                let ack = self
                    .js
                    .publish_with_headers(subject, headers, payload.into())
                    .await
                    .map_err(|_| ())?;
                ack.await.map_err(|_| ())?;
                Ok::<(), ()>(())
            })
            .await;
            if matches!(publish, Ok(Ok(()))) {
                self.mark_published(&row).await?;
            } else {
                tracing::warn!(
                    code = "social_outbox_publish_failed",
                    event_id = %row.id,
                    attempts = row.attempts
                );
                self.mark_retry_or_failed(&row, "social_outbox_publish_failed")
                    .await?;
            }
            processed += 1;
        }
        Ok(processed)
    }
}

pub async fn run() -> Result<(), SafeError> {
    let config = OutboxConfig::from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(2))
        .test_before_acquire(true)
        .connect(&config.postgres_url)
        .await
        .map_err(|_| SafeError("social_outbox_database_unavailable"))?;
    let metadata: Option<(String, String, bool, bool, bool)> = sqlx::query_as(
        "SELECT current_database(), current_user, rolsuper, rolcreatedb, rolcreaterole \
         FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_optional(&pool)
    .await
    .map_err(|_| SafeError("social_outbox_database_unavailable"))?;
    let valid_metadata = matches!(
        metadata,
        Some((database, role, false, false, false))
            if database == "syncwave_social" && role == "syncwave_social_runtime"
    );
    if !valid_metadata {
        pool.close().await;
        return Err(SafeError("social_outbox_runtime_role_mismatch"));
    }
    let client = async_nats::ConnectOptions::new()
        .user_and_password(config.nats_user.clone(), config.nats_password.clone())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&config.nats_url)
        .await
        .map_err(|_| SafeError("social_outbox_nats_unavailable"))?;
    let js = async_nats::jetstream::new(client);
    js.get_stream(FILES_REF_EVENTS_STREAM)
        .await
        .map_err(|_| SafeError("social_outbox_files_stream_unavailable"))?;
    let worker = OutboxWorker { config, pool, js };
    let stop = CancellationToken::new();
    let signal_stop = stop.clone();
    tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal_stop.cancel();
    });
    tracing::info!(worker = %worker.config.worker_id, code = "social_outbox_started");
    loop {
        if stop.is_cancelled() {
            break;
        }
        match worker.run_once(&stop).await {
            Ok(0) => {}
            Ok(count) => {
                tracing::info!(
                    worker = %worker.config.worker_id,
                    processed = count,
                    code = "social_outbox_batch"
                );
            }
            Err(error) => tracing::error!(code = error.0),
        }
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = tokio::time::sleep(worker.config.poll_interval) => {}
        }
    }
    tracing::info!(worker = %worker.config.worker_id, code = "social_outbox_stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn values() -> BTreeMap<&'static str, String> {
        BTreeMap::from([
            (
                "SYNCWAVE_POSTGRES_URL",
                "postgres://syncwave_social_runtime:secret@localhost:15432/syncwave_social"
                    .to_string(),
            ),
            ("SYNCWAVE_NATS_URL", "nats://localhost:4222".to_string()),
            ("SYNCWAVE_SOCIAL_NATS_USER", "social".to_string()),
            ("SYNCWAVE_SOCIAL_NATS_PASSWORD", "secret".to_string()),
        ])
    }

    #[test]
    fn outbox_config_defaults_and_validation_are_safe() {
        let config = OutboxConfig::load(|key| values().get(key).cloned())
            .expect("valid social outbox config");
        assert_eq!(config.lease_ms, 30_000);
        assert_eq!(config.batch_size, 50);
        assert!(config.worker_id.starts_with("social-outbox-"));
        assert_eq!(
            OutboxConfig::load(|key| {
                let mut map = values();
                map.insert("SYNCWAVE_SOCIAL_NATS_USER", "outbox".to_string());
                map.get(key).cloned()
            })
            .unwrap_err()
            .0,
            "social_outbox_nats_user_mismatch"
        );
        assert_eq!(
            OutboxConfig::load(|key| {
                let mut map = values();
                map.insert(
                    "SYNCWAVE_POSTGRES_URL",
                    "postgres://syncwave_collaboration_runtime:secret@localhost:15432/syncwave_social"
                        .to_string(),
                );
                map.get(key).cloned()
            })
            .unwrap_err()
            .0,
            "social_outbox_invalid_postgres_url"
        );
    }
}
