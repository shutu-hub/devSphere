use async_nats::HeaderMap;
use chrono::{DateTime, Utc};
use futures_util::future::join_all;
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{collections::VecDeque, env, time::Duration};
use syncwave_platform::{
    id::{random_correlation_id, SnowflakeId},
    SafeError,
};
use tokio_util::sync::CancellationToken;
use url::Url;

const EVENTS_STREAM: &str = "SYNCWAVE_COLLABORATION_EVENTS";
const FILES_REF_EVENTS_STREAM: &str = "SYNCWAVE_FILES_REF_EVENTS";
const NOTIFICATION_FANOUT_STREAM: &str = "SYNCWAVE_NOTIFICATION_FANOUT";
pub(crate) const NOTIFICATION_FANOUT_EVENT: &str = "notification.message_fanout";
const DEFAULT_LEASE_MS: u64 = 30_000;
const DEFAULT_POLL_MS: u64 = 500;
const DEFAULT_BATCH: i64 = 50;
const NOTIFICATION_BATCH_LIMIT: i64 = 16;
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
            .map_err(|_| SafeError("outbox_invalid_timing_config"))?,
        None => default,
    };
    if !(min..=max).contains(&value) {
        return Err(SafeError("outbox_invalid_timing_config"));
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
        && url.username() == "syncwave_collaboration_runtime"
        && url.password().is_some()
        && url.path() == "/syncwave_collaboration"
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
            .ok_or(SafeError("outbox_missing_postgres"))?;
        if !validate_postgres_url(&postgres_url) {
            return Err(SafeError("outbox_invalid_postgres_url"));
        }
        let nats_url = get("SYNCWAVE_NATS_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("outbox_missing_nats"))?;
        if !validate_nats_url(&nats_url) {
            return Err(SafeError("outbox_invalid_nats_url"));
        }
        let nats_user = get("SYNCWAVE_OUTBOX_NATS_USER")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("outbox_missing_nats_credentials"))?;
        if nats_user != "outbox" {
            return Err(SafeError("outbox_nats_user_mismatch"));
        }
        let nats_password = get("SYNCWAVE_OUTBOX_NATS_PASSWORD")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("outbox_missing_nats_credentials"))?;
        let lease = bounded_ms(
            &get,
            "SYNCWAVE_OUTBOX_LEASE_MS",
            DEFAULT_LEASE_MS,
            100,
            60_000,
        )?;
        let poll = bounded_ms(&get, "SYNCWAVE_OUTBOX_POLL_MS", DEFAULT_POLL_MS, 10, 10_000)?;
        let publish_timeout = bounded_ms(
            &get,
            "SYNCWAVE_OUTBOX_PUBLISH_TIMEOUT_MS",
            DEFAULT_PUBLISH_TIMEOUT_MS,
            100,
            30_000,
        )?;
        let backoff_base = bounded_ms(
            &get,
            "SYNCWAVE_OUTBOX_BACKOFF_BASE_MS",
            DEFAULT_BACKOFF_BASE_MS,
            10,
            10_000,
        )?;
        let backoff_max = bounded_ms(
            &get,
            "SYNCWAVE_OUTBOX_BACKOFF_MAX_MS",
            DEFAULT_BACKOFF_MAX_MS,
            100,
            60_000,
        )?;
        let batch_size = get("SYNCWAVE_OUTBOX_BATCH_SIZE")
            .map(|raw| {
                raw.parse::<i64>()
                    .map_err(|_| SafeError("outbox_invalid_batch_size"))
            })
            .transpose()?
            .unwrap_or(DEFAULT_BATCH);
        if !(1..=100).contains(&batch_size) {
            return Err(SafeError("outbox_invalid_batch_size"));
        }
        let max_attempts = get("SYNCWAVE_OUTBOX_MAX_ATTEMPTS")
            .map(|raw| {
                raw.parse::<i32>()
                    .map_err(|_| SafeError("outbox_invalid_max_attempts"))
            })
            .transpose()?
            .unwrap_or(DEFAULT_MAX_ATTEMPTS);
        if !(1..=10).contains(&max_attempts) {
            return Err(SafeError("outbox_invalid_max_attempts"));
        }
        let worker_id = match get("SYNCWAVE_OUTBOX_WORKER_ID") {
            Some(value) if safe_worker_id(&value) => value,
            Some(_) => return Err(SafeError("outbox_invalid_worker_id")),
            None => format!("outbox-{}", random_correlation_id()),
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
        "room.created" => Some("events.collaboration.room.created"),
        "room.member.changed" => Some("events.collaboration.room.member.changed"),
        crate::rtc_outbox::CALL_CHANGED => Some("events.collaboration.call.changed"),
        // File reference events go only to the independent Files reference
        // stream; they are never published to events.collaboration.>.
        "file.reference.confirmed" => Some("events.files.file_reference.confirmed"),
        "file.reference.released" => Some("events.files.file_reference.released"),
        "file.scope.released" => Some("events.files.file_reference.scope.released"),
        _ => None,
    }
}

fn supported_schema_version(version: i32) -> bool {
    version == crate::OUTBOX_EVENT_SCHEMA_VERSION
}

/// Exact envelope shared with the Files/Realtime consumers: eight fields only,
/// schema_version=2, decimal snowflake ids. File events carry their minimal
/// payload in `data`; no message content or file metadata is added here.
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
    notification_shards: u32,
}

enum PublishOutcome {
    Published,
    Retry,
    Invalid(&'static str),
}

impl OutboxWorker {
    async fn claim_batch(&self, notification: bool) -> Result<VecDeque<OutboxRow>, SafeError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| SafeError("outbox_database_unavailable"))?;
        if !notification {
            sqlx::query(
                "UPDATE outbox_events SET status = 'failed', failed_at = now(), \
             last_error = 'outbox_max_attempts', claim_expires_at = NULL \
             WHERE status = 'pending' AND attempts >= $1 \
             AND event_type <> 'notification.message_fanout' \
             AND claim_expires_at IS NOT NULL AND claim_expires_at <= now()",
            )
            .bind(self.config.max_attempts)
            .execute(&mut *tx)
            .await
            .map_err(|_| SafeError("outbox_store_error"))?;
        }
        // Each clause is constant so PostgreSQL can use the matching partial index.
        let lane = if notification {
            "event_type = 'notification.message_fanout'"
        } else {
            "event_type <> 'notification.message_fanout' AND attempts < $2"
        };
        let query = format!(
            "WITH candidates AS ( \
               SELECT id FROM outbox_events \
               WHERE status = 'pending' AND available_at <= now() AND {lane} \
                 AND (claim_expires_at IS NULL OR claim_expires_at <= now()) \
               ORDER BY available_at, id LIMIT $3 FOR UPDATE SKIP LOCKED \
             ) \
             UPDATE outbox_events e \
             SET claimed_by = $1, claim_generation = e.claim_generation + 1, \
                 claim_expires_at = now() + ($4 * interval '1 millisecond'), \
                 attempts = LEAST(e.attempts + 1, $2) \
             FROM candidates c WHERE e.id = c.id \
             RETURNING e.id, e.event_type, e.schema_version, e.aggregate_id, \
                       e.aggregate_version, e.trace_id, e.payload, e.created_at, \
                       e.claim_generation, e.attempts"
        );
        let rows = sqlx::query_as::<_, OutboxRow>(&query)
            .bind(&self.config.worker_id)
            .bind(self.config.max_attempts)
            .bind(if notification {
                self.config.batch_size.min(NOTIFICATION_BATCH_LIMIT)
            } else {
                self.config.batch_size
            })
            .bind(self.config.lease_ms)
            .fetch_all(&mut *tx)
            .await
            .map_err(|_| SafeError("outbox_store_error"))?;
        tx.commit()
            .await
            .map_err(|_| SafeError("outbox_store_error"))?;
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
        .map_err(|_| SafeError("outbox_store_error"))?;
        if result.rows_affected() != 1 {
            tracing::warn!(
                code = "outbox_fenced",
                event_id = %row.id,
                claim_generation = row.claim_generation
            );
        }
        Ok(())
    }

    async fn mark_notification_batch_published(
        &self,
        rows: &[&OutboxRow],
    ) -> Result<(), SafeError> {
        if rows.is_empty() {
            return Ok(());
        }
        let ids = rows.iter().map(|row| row.id.get()).collect::<Vec<_>>();
        let generations = rows
            .iter()
            .map(|row| row.claim_generation)
            .collect::<Vec<_>>();
        let result = sqlx::query(
            "UPDATE outbox_events AS event
             SET status = 'published', published_at = now(),
                 last_error = NULL, claim_expires_at = NULL
             FROM unnest($2::bigint[], $3::bigint[]) AS confirmed(id, generation)
             WHERE event.id = confirmed.id AND event.claim_generation = confirmed.generation
                 AND event.claimed_by = $1 AND event.status = 'pending'",
        )
        .bind(&self.config.worker_id)
        .bind(ids)
        .bind(generations)
        .execute(&self.pool)
        .await
        .map_err(|_| SafeError("outbox_store_error"))?;
        if result.rows_affected() != rows.len() as u64 {
            tracing::warn!(
                code = "outbox_notification_batch_fenced",
                expected = rows.len(),
                written = result.rows_affected(),
            );
        }
        Ok(())
    }

    async fn mark_retry_or_failed(
        &self,
        row: &OutboxRow,
        code: &'static str,
    ) -> Result<(), SafeError> {
        if row.event_type != NOTIFICATION_FANOUT_EVENT && row.attempts >= self.config.max_attempts {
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
        .map_err(|_| SafeError("outbox_store_error"))?;
        if result.rows_affected() != 1 {
            tracing::warn!(
                code = "outbox_fenced",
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
        .map_err(|_| SafeError("outbox_store_error"))?;
        if result.rows_affected() != 1 {
            tracing::warn!(
                code = "outbox_fenced",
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
        .map_err(|_| SafeError("outbox_store_error"))?;
        Ok(())
    }

    async fn publish_row(&self, row: &OutboxRow, notification: bool) -> PublishOutcome {
        if !supported_schema_version(row.schema_version) {
            return PublishOutcome::Invalid("outbox_unsupported_schema_version");
        }
        let subject = if notification {
            serde_json::from_value::<SnowflakeId>(row.payload["room_id"].clone())
                .ok()
                .map(|room_id| {
                    let shard =
                        crate::message_pipeline::shard_for_room(room_id, self.notification_shards);
                    format!("events.notification.fanout.{shard}")
                })
        } else {
            subject_for(&row.event_type).map(str::to_owned)
        };
        let Some(subject) = subject else {
            return PublishOutcome::Invalid("outbox_unknown_event_type");
        };
        let Ok(payload) = encode_envelope(row) else {
            return PublishOutcome::Invalid("outbox_payload_encoding_failed");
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
            PublishOutcome::Published
        } else {
            tracing::warn!(
                code = "outbox_publish_failed",
                event_id = %row.id,
                attempts = row.attempts
            );
            PublishOutcome::Retry
        }
    }

    async fn run_notification_batch(
        &self,
        stop: &CancellationToken,
        rows: VecDeque<OutboxRow>,
    ) -> Result<usize, SafeError> {
        if stop.is_cancelled() {
            for row in &rows {
                self.release_claim(row).await?;
            }
            return Ok(0);
        }
        // Independent sources share one bounded publication window. On
        // shutdown finish already-issued requests and only mark real PubAcks.
        let outcomes = join_all(rows.iter().map(|row| self.publish_row(row, true))).await;
        let successes = rows
            .iter()
            .zip(&outcomes)
            .filter_map(|(row, outcome)| {
                matches!(outcome, PublishOutcome::Published).then_some(row)
            })
            .collect::<Vec<_>>();
        self.mark_notification_batch_published(&successes).await?;
        for (row, outcome) in rows.iter().zip(outcomes) {
            match outcome {
                PublishOutcome::Published => {}
                PublishOutcome::Retry => {
                    self.mark_retry_or_failed(row, "outbox_publish_failed")
                        .await?
                }
                PublishOutcome::Invalid(code) => self.mark_failed(row, code).await?,
            }
        }
        Ok(rows.len())
    }

    async fn run_once(
        &self,
        stop: &CancellationToken,
        notification: bool,
    ) -> Result<usize, SafeError> {
        let mut rows = self.claim_batch(notification).await?;
        if notification {
            return self.run_notification_batch(stop, rows).await;
        }
        let mut processed = 0usize;
        while let Some(row) = rows.pop_front() {
            if stop.is_cancelled() {
                for remaining in std::iter::once(row).chain(rows) {
                    self.release_claim(&remaining).await?;
                }
                break;
            }
            match self.publish_row(&row, false).await {
                PublishOutcome::Published => self.mark_published(&row).await?,
                PublishOutcome::Retry => {
                    self.mark_retry_or_failed(&row, "outbox_publish_failed")
                        .await?
                }
                PublishOutcome::Invalid(code) => self.mark_failed(&row, code).await?,
            }
            processed += 1;
        }
        Ok(processed)
    }

    async fn run_lane(&self, stop: &CancellationToken, notification: bool) {
        while !stop.is_cancelled() {
            match self.run_once(stop, notification).await {
                Ok(0) => {}
                Ok(_) if notification => continue,
                Ok(count) => {
                    tracing::info!(worker = %self.config.worker_id, processed = count, code = "outbox_batch");
                }
                Err(error) => tracing::error!(code = error.0, notification),
            }
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = tokio::time::sleep(self.config.poll_interval) => {}
            }
        }
    }
}

pub async fn run() -> Result<(), SafeError> {
    let config = OutboxConfig::from_env()?;
    let notification_shards = crate::message_config::load_shards_from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(2))
        .test_before_acquire(true)
        .connect(&config.postgres_url)
        .await
        .map_err(|_| SafeError("outbox_database_unavailable"))?;
    let metadata: Option<(String, String, bool, bool, bool)> = sqlx::query_as(
        "SELECT current_database(), current_user, rolsuper, rolcreatedb, rolcreaterole \
         FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_optional(&pool)
    .await
    .map_err(|_| SafeError("outbox_database_unavailable"))?;
    let valid_metadata = matches!(
        metadata,
        Some((database, role, false, false, false))
            if database == "syncwave_collaboration" && role == "syncwave_collaboration_runtime"
    );
    if !valid_metadata {
        pool.close().await;
        return Err(SafeError("outbox_runtime_role_mismatch"));
    }
    let client = async_nats::ConnectOptions::new()
        .user_and_password(config.nats_user.clone(), config.nats_password.clone())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&config.nats_url)
        .await
        .map_err(|_| SafeError("outbox_nats_unavailable"))?;
    let js = async_nats::jetstream::new(client);
    js.get_stream(EVENTS_STREAM)
        .await
        .map_err(|_| SafeError("outbox_stream_unavailable"))?;
    // File reference events require the independently provisioned Files stream;
    // a missing stream/ACL fails startup visibly instead of silently degrading
    // or rerouting events to the Collaboration stream.
    js.get_stream(FILES_REF_EVENTS_STREAM)
        .await
        .map_err(|_| SafeError("outbox_files_stream_unavailable"))?;
    // The notification stream can be unavailable without blocking other Outbox work.
    if js.get_stream(NOTIFICATION_FANOUT_STREAM).await.is_err() {
        tracing::warn!(code = "outbox_notification_stream_unavailable");
    }
    let worker = OutboxWorker {
        config,
        pool,
        js,
        notification_shards,
    };
    let stop = CancellationToken::new();
    let signal_stop = stop.clone();
    tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal_stop.cancel();
    });
    tracing::info!(worker = %worker.config.worker_id, code = "outbox_started");
    tokio::join!(worker.run_lane(&stop, false), worker.run_lane(&stop, true));
    tracing::info!(worker = %worker.config.worker_id, code = "outbox_stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn base_values() -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "SYNCWAVE_POSTGRES_URL".into(),
                "postgres://syncwave_collaboration_runtime:secret@localhost:15432/syncwave_collaboration"
                    .into(),
            ),
            (
                "SYNCWAVE_NATS_URL".into(),
                "nats://localhost:4222".into(),
            ),
            ("SYNCWAVE_OUTBOX_NATS_USER".into(), "outbox".into()),
            ("SYNCWAVE_OUTBOX_NATS_PASSWORD".into(), "secret".into()),
        ])
    }

    #[test]
    fn outbox_defaults_are_frozen() {
        let config =
            OutboxConfig::load(|key| base_values().get(key).cloned()).expect("valid outbox config");
        assert_eq!(config.lease_ms, 30_000);
        assert_eq!(config.poll_interval, Duration::from_millis(500));
        assert_eq!(config.batch_size, 50);
        assert_eq!(config.publish_timeout, Duration::from_secs(5));
        assert_eq!(config.max_attempts, 5);
        assert_eq!(config.backoff_base_ms, 1_000);
        assert_eq!(config.backoff_max_ms, 30_000);
        assert!(config.worker_id.starts_with("outbox-"));
        assert_eq!(config.worker_id.len(), "outbox-".len() + 32);
        assert!(config.worker_id["outbox-".len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit()));
        assert!(safe_worker_id(&config.worker_id));
    }

    #[test]
    fn outbox_envelopes_only_accept_schema_version_two() {
        assert!(supported_schema_version(2));
        assert!(!supported_schema_version(1));
        assert!(!supported_schema_version(3));
    }

    #[test]
    fn outbox_invalid_config_fails_safely_and_does_not_echo_secrets() {
        let mut values = base_values();
        values.remove("SYNCWAVE_POSTGRES_URL");
        assert_eq!(
            OutboxConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "outbox_missing_postgres"
        );

        let mut values = base_values();
        values.insert(
            "SYNCWAVE_POSTGRES_URL".into(),
            "postgres://syncwave_identity_runtime:secret@localhost:15432/syncwave_collaboration"
                .into(),
        );
        assert_eq!(
            OutboxConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "outbox_invalid_postgres_url"
        );

        let mut values = base_values();
        values.insert("SYNCWAVE_OUTBOX_NATS_USER".into(), "health".into());
        assert_eq!(
            OutboxConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "outbox_nats_user_mismatch"
        );

        let mut values = base_values();
        values.insert("SYNCWAVE_OUTBOX_BATCH_SIZE".into(), "0".into());
        assert_eq!(
            OutboxConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "outbox_invalid_batch_size"
        );

        let mut values = base_values();
        values.insert("SYNCWAVE_OUTBOX_MAX_ATTEMPTS".into(), "11".into());
        assert_eq!(
            OutboxConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "outbox_invalid_max_attempts"
        );

        let mut values = base_values();
        values.insert("SYNCWAVE_OUTBOX_WORKER_ID".into(), "bad id".into());
        assert_eq!(
            OutboxConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "outbox_invalid_worker_id"
        );

        let mut values = base_values();
        values.insert("SYNCWAVE_OUTBOX_LEASE_MS".into(), "50".into());
        assert_eq!(
            OutboxConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "outbox_invalid_timing_config"
        );
    }

    #[test]
    fn file_reference_events_route_only_to_the_files_stream() {
        assert_eq!(
            subject_for("file.reference.confirmed"),
            Some("events.files.file_reference.confirmed")
        );
        assert_eq!(
            subject_for("file.reference.released"),
            Some("events.files.file_reference.released")
        );
        assert_eq!(
            subject_for("file.scope.released"),
            Some("events.files.file_reference.scope.released")
        );
        for event in [
            "file.reference.confirmed",
            "file.reference.released",
            "file.scope.released",
        ] {
            let subject = subject_for(event).expect("mapped");
            assert!(subject.starts_with("events.files.file_reference."));
            assert!(!subject.starts_with("events.collaboration."));
        }
        for event in ["room.created", "room.member.changed"] {
            assert!(subject_for(event)
                .expect("mapped")
                .starts_with("events.collaboration."));
        }
        assert_eq!(subject_for("message.created"), None);
        assert_eq!(subject_for("message.updated"), None);
        assert_eq!(subject_for("message.edited"), None);
        assert_eq!(subject_for("file.reference.unknown"), None);
        assert_eq!(
            FILES_REF_EVENTS_STREAM, "SYNCWAVE_FILES_REF_EVENTS",
            "outbox startup verifies this independent stream"
        );
    }

    #[test]
    fn outbox_envelopes_have_only_the_frozen_contract_fields() {
        let row = OutboxRow {
            id: SnowflakeId::from_raw(11).unwrap(),
            event_type: "file.reference.confirmed".into(),
            schema_version: 2,
            aggregate_id: SnowflakeId::from_raw(22).unwrap(),
            aggregate_version: 1,
            trace_id: "trace".into(),
            payload: json!({
                "ref_type": "message",
                "ref_id": "22",
                "scope_id": "33",
                "ref_version": 1,
                "file_ids": ["44"]
            }),
            created_at: DateTime::<Utc>::from_timestamp(1_770_000_000, 0).unwrap(),
            claim_generation: 1,
            attempts: 1,
        };
        let bytes = encode_envelope(&row).expect("encode");
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("envelope object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "aggregate_id",
                "aggregate_version",
                "data",
                "event_id",
                "event_type",
                "occurred_at",
                "schema_version",
                "trace_id"
            ]
        );
        assert_eq!(value["schema_version"], 2);
        assert_eq!(value["event_id"], "11");
        assert_eq!(value["aggregate_id"], "22");
        assert_eq!(value["aggregate_version"], 1);
        assert_eq!(value["event_type"], "file.reference.confirmed");
        assert_eq!(value["data"]["ref_type"], "message");
        assert_eq!(value["data"]["file_ids"][0], "44");
    }
}
