//! Shared runtime primitives for Collaboration's message workers: worker
//! identity/shard ranges, JetStream durable publishing, poison DLQ publishing,
//! and consumer lookup. Business processing remains in each worker binary.

use crate::message_config::{load_nats_credentials, load_nats_url, load_shard_range, load_shards};
use crate::message_pipeline::{
    consumer_for, dlq_subject_for, subject_for, MessageStage, STREAM_MESSAGE_DLQ,
};
use async_nats::{
    jetstream::{self, consumer::PullConsumer},
    HeaderMap,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::Utc;
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;
use syncwave_platform::{id::random_correlation_id, SafeError};

const NATS_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct MessageWorkerConfig {
    pub nats_url: String,
    pub nats_user: String,
    pub nats_password: String,
    pub shards: u32,
    pub shard_start: u32,
    pub shard_end: u32,
    pub worker_id: String,
}

impl MessageWorkerConfig {
    pub fn from_env(
        worker_kind: &str,
        user_key: &str,
        password_key: &str,
        expected_user: &str,
    ) -> Result<Self, SafeError> {
        let get = |name: &str| std::env::var(name).ok();
        let nats_url = load_nats_url(&get)?;
        let (nats_user, nats_password) =
            load_nats_credentials(&get, user_key, password_key, expected_user)?;
        let shards = load_shards(&get)?;
        let (shard_start, shard_end) = load_shard_range(&get, shards)?;
        let worker_id = match get("SYNCWAVE_MESSAGE_WORKER_ID").filter(|value| !value.is_empty()) {
            Some(value) => {
                if !(1..=128).contains(&value.len())
                    || !value
                        .bytes()
                        .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
                {
                    return Err(SafeError("config_invalid_message_worker_id"));
                }
                value
            }
            None => format!("{worker_kind}-{}", random_correlation_id()),
        };
        Ok(Self {
            nats_url,
            nats_user,
            nats_password,
            shards,
            shard_start,
            shard_end,
            worker_id,
        })
    }
}

pub async fn connect_nats(config: &MessageWorkerConfig) -> Result<async_nats::Client, SafeError> {
    async_nats::ConnectOptions::new()
        .user_and_password(config.nats_user.clone(), config.nats_password.clone())
        .connection_timeout(NATS_TIMEOUT)
        .request_timeout(Some(NATS_TIMEOUT))
        .connect(&config.nats_url)
        .await
        .map_err(|_| SafeError("message_nats_unavailable"))
}

pub async fn ensure_streams(
    client: &async_nats::Client,
    streams: &[&str],
) -> Result<(), SafeError> {
    let js = jetstream::new(client.clone());
    for stream in streams {
        js.get_stream(stream)
            .await
            .map_err(|_| SafeError("message_stream_unavailable"))?;
    }
    Ok(())
}

/// Connect with the Collaboration runtime role and verify the database/role
/// boundary before a worker starts processing message state. This is used by
/// the sequence worker only for rare redelivery reconciliation (already
/// persisted message lookup), never on the normal first-delivery hot path.
pub async fn connect_runtime_postgres() -> Result<sqlx::PgPool, SafeError> {
    let url = std::env::var("SYNCWAVE_POSTGRES_URL")
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("message_postgres_unavailable"))?;
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(2))
        .test_before_acquire(true)
        .connect(&url)
        .await
        .map_err(|_| SafeError("message_postgres_unavailable"))?;
    let metadata: Option<(String, String, bool, bool, bool)> = sqlx::query_as(
        "SELECT current_database(), current_user, rolsuper, rolcreatedb, rolcreaterole \
         FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_optional(&pool)
    .await
    .map_err(|_| SafeError("message_postgres_unavailable"))?;
    let valid = matches!(
        metadata,
        Some((database, role, false, false, false))
            if database == "syncwave_collaboration" && role == "syncwave_collaboration_runtime"
    );
    if !valid {
        pool.close().await;
        return Err(SafeError("message_postgres_role_mismatch"));
    }
    Ok(pool)
}

pub async fn get_consumer(
    client: &async_nats::Client,
    stage: MessageStage,
    shard: u32,
) -> Result<PullConsumer, SafeError> {
    let js = jetstream::new(client.clone());
    let consumer = consumer_for(stage, shard);
    js.get_stream(stage.stream())
        .await
        .map_err(|_| SafeError("message_stream_unavailable"))?
        .get_consumer(&consumer)
        .await
        .map_err(|_| SafeError("message_consumer_unavailable"))
}

pub fn worker_subject(stage: MessageStage, shard: u32) -> String {
    subject_for(stage, shard)
}

pub async fn publish_durable(
    js: &jetstream::Context,
    subject: &str,
    nats_msg_id: &str,
    payload: &[u8],
) -> Result<(), SafeError> {
    let mut headers = HeaderMap::new();
    headers.insert("Nats-Msg-Id", nats_msg_id.to_string());
    let subject = subject.to_string();
    let payload = payload.to_vec();
    let result = tokio::time::timeout(NATS_TIMEOUT, async move {
        let ack = js
            .publish_with_headers(subject, headers, payload.into())
            .await
            .map_err(|_| SafeError("message_publish_failed"))?;
        ack.await.map_err(|_| SafeError("message_publish_failed"))?;
        Ok::<(), SafeError>(())
    })
    .await;
    match result {
        Ok(Ok(())) => Ok(()),
        _ => Err(SafeError("message_publish_failed")),
    }
}

pub async fn publish_dlq(
    js: &jetstream::Context,
    stage: MessageStage,
    shard: u32,
    source_subject: &str,
    payload: &[u8],
    reason: &str,
    stream_sequence: u64,
    delivered: i64,
) -> Result<(), SafeError> {
    let subject = dlq_subject_for(stage, shard);
    let body = serde_json::to_vec(&json!({
        "schema_version": 1,
        "stage": stage.as_str(),
        "shard": shard,
        "subject": source_subject,
        "stream_sequence": stream_sequence,
        "delivered": delivered,
        "reason": reason,
        "payload_base64": BASE64.encode(payload),
        "dead_lettered_at": Utc::now(),
    }))
    .map_err(|_| SafeError("message_dlq_failed"))?;
    let mut headers = HeaderMap::new();
    headers.insert(
        "Nats-Msg-Id",
        format!(
            "dlq-{}-{shard}-{stream_sequence}-{delivered}",
            stage.as_str()
        ),
    );
    let result = tokio::time::timeout(NATS_TIMEOUT, async move {
        let ack = js
            .publish_with_headers(subject, headers, body.into())
            .await
            .map_err(|_| SafeError("message_dlq_failed"))?;
        ack.await.map_err(|_| SafeError("message_dlq_failed"))?;
        Ok::<(), SafeError>(())
    })
    .await;
    match result {
        Ok(Ok(())) => Ok(()),
        _ => Err(SafeError("message_dlq_failed")),
    }
}

pub fn required_streams(stage: MessageStage, extra: &[&'static str]) -> Vec<&'static str> {
    let mut streams = vec![stage.stream(), STREAM_MESSAGE_DLQ];
    streams.extend_from_slice(extra);
    streams
}
