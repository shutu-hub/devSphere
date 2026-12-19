use crate::{
    config::{WorkerConfig, DLQ_STREAM},
    objects,
    s3::{S3Client, S3Error},
    store,
};
use async_nats::{
    jetstream::{self, consumer::PullConsumer, AckKind},
    HeaderMap,
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use futures_util::StreamExt;
use object_store::{path::Path as ObjectPath, ObjectStore};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{collections::HashSet, sync::Arc, time::Duration};
use syncwave_platform::{
    id::{random_correlation_id, SnowflakeId},
    SafeError,
};
use tokio_util::sync::CancellationToken;

const EVENT_SCHEMA_VERSION: u32 = 2;
const MAX_RETRY_DELIVERIES: i64 = 9;
const MAX_DLQ_RESPONSE_BYTES: usize = 256 * 1024;
const FETCH_BATCH: usize = 10;

#[derive(Debug, PartialEq, Eq)]
pub enum EventOutcome {
    Ack,
    Poison(&'static str),
    Retry,
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    event_id: SnowflakeId,
    event_type: String,
    schema_version: u32,
    aggregate_id: SnowflakeId,
    aggregate_version: i64,
    occurred_at: DateTime<Utc>,
    trace_id: String,
    data: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceData {
    ref_type: String,
    ref_id: SnowflakeId,
    #[serde(default)]
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
    file_ids: Vec<SnowflakeId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeData {
    scope_type: String,
    scope_id: SnowflakeId,
}

#[derive(Clone)]
pub struct VerifyClient {
    collaboration: VerifyEndpoint,
    social: VerifyEndpoint,
}

#[derive(Clone)]
struct VerifyEndpoint {
    client: reqwest::Client,
    url: String,
    token: String,
}

#[derive(Clone, Debug, Serialize)]
struct VerifyItem {
    file_id: SnowflakeId,
    ref_type: String,
    ref_id: SnowflakeId,
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
}

#[derive(Debug, Deserialize)]
struct VerifyResult {
    file_id: SnowflakeId,
    ref_type: String,
    ref_id: SnowflakeId,
    active: bool,
    current_version: i64,
}

#[derive(Debug, Deserialize)]
struct VerifyResponse {
    items: Vec<VerifyResult>,
}

impl VerifyClient {
    pub fn new(
        collaboration_base_url: &str,
        collaboration_token: &str,
        social_base_url: &str,
        social_token: &str,
    ) -> Result<Self, SafeError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| SafeError("files_verify_client_build_failed"))?;
        Ok(Self {
            collaboration: VerifyEndpoint {
                client: client.clone(),
                url: format!(
                    "{}/internal/v1/file-references/verify",
                    collaboration_base_url.trim_end_matches('/')
                ),
                token: collaboration_token.to_string(),
            },
            social: VerifyEndpoint {
                client,
                url: format!(
                    "{}/internal/v1/file-references/verify",
                    social_base_url.trim_end_matches('/')
                ),
                token: social_token.to_string(),
            },
        })
    }

    async fn verify_endpoint(
        endpoint: &VerifyEndpoint,
        items: &[VerifyItem],
    ) -> Result<Vec<VerifyResult>, &'static str> {
        let response = endpoint
            .client
            .post(&endpoint.url)
            .bearer_auth(&endpoint.token)
            .json(&json!({ "items": items }))
            .send()
            .await
            .map_err(|_| "files_verify_unavailable")?;
        if response.status() != reqwest::StatusCode::OK {
            return Err("files_verify_unavailable");
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_DLQ_RESPONSE_BYTES as u64)
        {
            return Err("files_verify_invalid_response");
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| "files_verify_unavailable")?;
        if bytes.len() > MAX_DLQ_RESPONSE_BYTES {
            return Err("files_verify_invalid_response");
        }
        let parsed: VerifyResponse =
            serde_json::from_slice(&bytes).map_err(|_| "files_verify_invalid_response")?;
        Ok(parsed.items)
    }

    async fn verify(&self, items: &[VerifyItem]) -> Result<Vec<VerifyResult>, &'static str> {
        let (social, collaboration): (Vec<VerifyItem>, Vec<VerifyItem>) = items
            .iter()
            .cloned()
            .partition(|item| matches!(item.ref_type.as_str(), "moment" | "moment_cover"));
        let mut results = Vec::with_capacity(items.len());
        if !collaboration.is_empty() {
            results.extend(Self::verify_endpoint(&self.collaboration, &collaboration).await?);
        }
        if !social.is_empty() {
            results.extend(Self::verify_endpoint(&self.social, &social).await?);
        }
        Ok(results)
    }
}

struct Worker {
    config: WorkerConfig,
    pool: PgPool,
    store: Arc<dyn ObjectStore>,
    verify: VerifyClient,
    js: jetstream::Context,
    consumer: PullConsumer,
}

pub async fn run() -> Result<(), SafeError> {
    let config = WorkerConfig::from_env()?;
    let stop = CancellationToken::new();
    let signal_stop = stop.clone();
    tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal_stop.cancel();
    });
    run_with_stop(config, stop).await
}

/// Full worker startup plus event consumer and maintenance loops. Returns only
/// after the stop token is cancelled; startup/dependency failures are safe
/// errors (no silent idle worker).
pub async fn run_with_stop(config: WorkerConfig, stop: CancellationToken) -> Result<(), SafeError> {
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(2))
        .test_before_acquire(true)
        .connect(&config.postgres_url)
        .await
        .map_err(|_| SafeError("files_worker_database_unavailable"))?;
    let metadata: Option<(String, String, bool, bool, bool)> = sqlx::query_as(
        "SELECT current_database(), current_user, rolsuper, rolcreatedb, rolcreaterole \
         FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_optional(&pool)
    .await
    .map_err(|_| SafeError("files_worker_database_unavailable"))?;
    let valid_metadata = matches!(
        metadata,
        Some((database, role, false, false, false))
            if database == "syncwave_files" && role == "syncwave_files_runtime"
    );
    if !valid_metadata {
        pool.close().await;
        return Err(SafeError("files_worker_runtime_role_mismatch"));
    }
    let store = objects::build_store(&config.s3)?;
    if objects::probe(store.as_ref()).await.is_err() {
        pool.close().await;
        return Err(SafeError("files_worker_object_storage_unavailable"));
    }
    let verify = VerifyClient::new(
        &config.collaboration_internal_url,
        &config.collaboration_service_token,
        &config.social_internal_url,
        &config.social_service_token,
    )?;
    let client = async_nats::ConnectOptions::new()
        .user_and_password(config.nats_user.clone(), config.nats_password.clone())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&config.nats_url)
        .await
        .map_err(|_| SafeError("files_worker_nats_unavailable"))?;
    let js = jetstream::new(client);
    let stream = js
        .get_stream(&config.ref_stream)
        .await
        .map_err(|_| SafeError("files_worker_stream_unavailable"))?;
    let consumer: PullConsumer = stream
        .get_consumer(&config.ref_consumer)
        .await
        .map_err(|_| SafeError("files_worker_consumer_unavailable"))?;
    js.get_stream(DLQ_STREAM)
        .await
        .map_err(|_| SafeError("files_worker_dlq_stream_unavailable"))?;
    let worker = Arc::new(Worker {
        config,
        pool,
        store,
        verify,
        js,
        consumer,
    });
    let maintenance = tokio::spawn(maintenance_loop(worker.clone(), stop.clone()));
    tracing::info!(worker = %random_correlation_id(), code = "files_worker_started");
    events_loop(&worker, &stop).await;
    stop.cancel();
    let _ = maintenance.await;
    tracing::info!(code = "files_worker_stopped");
    worker.pool.close().await;
    Ok(())
}

async fn events_loop(worker: &Worker, stop: &CancellationToken) {
    while !stop.is_cancelled() {
        let mut messages = match worker
            .consumer
            .fetch()
            .max_messages(FETCH_BATCH)
            .expires(Duration::from_secs(2))
            .messages()
            .await
        {
            Ok(messages) => messages,
            Err(_) => {
                tracing::warn!(code = "files_consumer_fetch_failed");
                tokio::select! {
                    _ = stop.cancelled() => {}
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
                continue;
            }
        };
        while let Some(item) = messages.next().await {
            if stop.is_cancelled() {
                break;
            }
            match item {
                Ok(message) => handle_message(worker, message).await,
                Err(_) => tracing::warn!(code = "files_consumer_message_failed"),
            }
        }
    }
}

async fn handle_message(worker: &Worker, message: async_nats::jetstream::Message) {
    let (delivered, stream_sequence) = match message.info() {
        Ok(info) => (info.delivered, info.stream_sequence),
        Err(_) => (1, 0),
    };
    let raw = message.payload.clone();
    let subject = message.subject.to_string();
    match apply_reference_event(&worker.pool, &raw, &subject).await {
        EventOutcome::Ack => {
            if message.ack().await.is_err() {
                tracing::warn!(
                    code = "files_consumer_ack_failed",
                    stream_sequence = stream_sequence
                );
            }
        }
        EventOutcome::Poison(reason) => {
            if worker
                .publish_dlq(&raw, &subject, reason, stream_sequence, delivered)
                .await
                .is_ok()
            {
                if message.ack().await.is_err() {
                    tracing::warn!(
                        code = "files_consumer_ack_failed",
                        stream_sequence = stream_sequence
                    );
                }
            } else {
                let _ = message
                    .ack_with(AckKind::Nak(Some(Duration::from_secs(1))))
                    .await;
            }
        }
        EventOutcome::Retry => {
            if delivered >= MAX_RETRY_DELIVERIES {
                tracing::warn!(
                    code = "files_consumer_retry_exhausted",
                    stream_sequence = stream_sequence
                );
                if worker
                    .publish_dlq(
                        &raw,
                        &subject,
                        "retry_exhausted",
                        stream_sequence,
                        delivered,
                    )
                    .await
                    .is_ok()
                {
                    if message.ack().await.is_err() {
                        tracing::warn!(
                            code = "files_consumer_ack_failed",
                            stream_sequence = stream_sequence
                        );
                    }
                } else {
                    let _ = message
                        .ack_with(AckKind::Nak(Some(Duration::from_secs(1))))
                        .await;
                }
            } else {
                tracing::warn!(
                    code = "files_consumer_retryable",
                    stream_sequence = stream_sequence,
                    delivered = delivered
                );
                let _ = message
                    .ack_with(AckKind::Nak(Some(Duration::from_secs(1))))
                    .await;
            }
        }
    }
}

impl Worker {
    async fn publish_dlq(
        &self,
        raw: &[u8],
        subject: &str,
        reason: &'static str,
        stream_sequence: u64,
        attempts: i64,
    ) -> Result<(), ()> {
        let original: serde_json::Value = serde_json::from_slice(raw).unwrap_or_else(|_| {
            serde_json::Value::String(String::from_utf8_lossy(raw).into_owned())
        });
        let event_id = original
            .get("event_id")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<SnowflakeId>().ok())
            .map(|value| value.to_string())
            .unwrap_or_else(|| format!("stream-{stream_sequence}"));
        let record = json!({
            "dlq_version": 1,
            "failed_at": Utc::now(),
            "reason": reason,
            "attempts": attempts,
            "original_subject": subject,
            "original": original,
        });
        let payload = serde_json::to_vec(&record).map_err(|_| ())?;
        let mut headers = HeaderMap::new();
        headers.insert("Nats-Msg-Id", format!("dlq:{event_id}:{stream_sequence}"));
        headers.insert("X-Syncwave-Dlq-Reason", reason);
        headers.insert("X-Syncwave-Source-Subject", subject);
        let publish = tokio::time::timeout(Duration::from_secs(5), async {
            let ack = self
                .js
                .publish_with_headers(self.config.dlq_subject.clone(), headers, payload.into())
                .await
                .map_err(|_| ())?;
            ack.await.map_err(|_| ())?;
            Ok::<(), ()>(())
        })
        .await;
        matches!(publish, Ok(Ok(()))).then_some(()).ok_or(())
    }
}

fn valid_reference_data(data: &ReferenceData) -> Result<(), &'static str> {
    if data.ref_version <= 0 {
        return Err("invalid_reference_version");
    }
    if data.file_ids.is_empty() || data.file_ids.len() > 8 {
        return Err("invalid_reference_file_ids");
    }
    let mut seen = HashSet::new();
    if data.file_ids.iter().any(|id| !seen.insert(*id)) {
        return Err("duplicate_reference_file_ids");
    }
    match data.ref_type.as_str() {
        "message" | "room_avatar" => {
            if data.scope_id.is_none() {
                return Err("missing_reference_scope");
            }
        }
        "sticker_favorite" => {
            if data.scope_id.is_some() {
                return Err("unexpected_reference_scope");
            }
        }
        "moment" | "moment_cover" => {
            if data.scope_id.is_some() {
                return Err("unexpected_reference_scope");
            }
            if data.ref_type == "moment_cover" && data.file_ids.len() != 1 {
                return Err("invalid_moment_cover_file_ids");
            }
        }
        _ => return Err("unsupported_reference_type"),
    }
    Ok(())
}

/// Applies one Files reference event. ACK must only follow a committed DB
/// transaction; unknown/malformed input is poison for durable DLQ handoff.
pub async fn apply_reference_event(pool: &PgPool, raw: &[u8], subject: &str) -> EventOutcome {
    let envelope: Envelope = match serde_json::from_slice(raw) {
        Ok(envelope) => envelope,
        Err(_) => return EventOutcome::Poison("invalid_event_envelope"),
    };
    if envelope.schema_version != EVENT_SCHEMA_VERSION {
        return EventOutcome::Poison("unsupported_schema_version");
    }
    if envelope.aggregate_version <= 0 {
        return EventOutcome::Poison("invalid_aggregate_version");
    }
    let expected_subject = match envelope.event_type.as_str() {
        "file.reference.confirmed" => "events.files.file_reference.confirmed",
        "file.reference.released" => "events.files.file_reference.released",
        "file.scope.released" => "events.files.file_reference.scope.released",
        _ => return EventOutcome::Poison("unsupported_event_type"),
    };
    if subject != expected_subject {
        return EventOutcome::Poison("subject_event_mismatch");
    }
    match envelope.event_type.as_str() {
        "file.reference.confirmed" | "file.reference.released" => {
            let data: ReferenceData = match serde_json::from_value(envelope.data) {
                Ok(data) => data,
                Err(_) => return EventOutcome::Poison("invalid_reference_event_data"),
            };
            if let Err(reason) = valid_reference_data(&data) {
                return EventOutcome::Poison(reason);
            }
            if envelope.aggregate_id != data.ref_id
                || envelope.aggregate_version != data.ref_version
            {
                return EventOutcome::Poison("reference_aggregate_mismatch");
            }
            let mut tx = match pool.begin().await {
                Ok(tx) => tx,
                Err(_) => {
                    tracing::warn!(code = "files_event_store_unavailable");
                    return EventOutcome::Retry;
                }
            };
            let confirmed = envelope.event_type == "file.reference.confirmed";
            // Confirmation/release lock file rows before references. The
            // reserve path uses the same file-then-reference order; locking a
            // reference first here creates a cross-transaction deadlock with
            // concurrent cover/moment reservations.
            let mut event_file_ids = data.file_ids.clone();
            event_file_ids.sort();
            if sqlx::query(
                "SELECT id FROM files WHERE id = ANY($1::bigint[]) ORDER BY id FOR UPDATE",
            )
            .bind(&event_file_ids)
            .fetch_all(&mut *tx)
            .await
            .is_err()
            {
                tracing::warn!(code = "files_event_store_error", event_id = %envelope.event_id);
                return EventOutcome::Retry;
            }
            let mut matched: u64 = 0;
            for file_id in &event_file_ids {
                let result = if confirmed {
                    store::confirm_reference(
                        &mut tx,
                        *file_id,
                        &data.ref_type,
                        data.ref_id,
                        data.ref_version,
                    )
                    .await
                } else {
                    let release = if matches!(data.ref_type.as_str(), "moment" | "moment_cover") {
                        store::release_social_reference(
                            &mut tx,
                            *file_id,
                            &data.ref_type,
                            data.ref_id,
                            data.ref_version,
                        )
                        .await
                    } else {
                        store::release_reference(
                            &mut tx,
                            *file_id,
                            &data.ref_type,
                            data.ref_id,
                            data.ref_version,
                        )
                        .await
                    };
                    release.map(|count| count > 0)
                };
                match result {
                    Ok(true) => matched += 1,
                    Ok(false) => {}
                    Err(_) => {
                        tracing::warn!(code = "files_event_store_error", event_id = %envelope.event_id);
                        return EventOutcome::Retry;
                    }
                }
            }
            if tx.commit().await.is_err() {
                return EventOutcome::Retry;
            }
            tracing::info!(
                code = "files_reference_event_applied",
                event_id = %envelope.event_id,
                event_type = %envelope.event_type,
                matched = matched
            );
            EventOutcome::Ack
        }
        "file.scope.released" => {
            let data: ScopeData = match serde_json::from_value(envelope.data) {
                Ok(data) => data,
                Err(_) => return EventOutcome::Poison("invalid_scope_event_data"),
            };
            if data.scope_type != "room" {
                return EventOutcome::Poison("unsupported_scope_type");
            }
            if envelope.aggregate_id != data.scope_id {
                return EventOutcome::Poison("scope_aggregate_mismatch");
            }
            let mut tx = match pool.begin().await {
                Ok(tx) => tx,
                Err(_) => {
                    tracing::warn!(code = "files_event_store_unavailable");
                    return EventOutcome::Retry;
                }
            };
            let removed = match store::release_scope(&mut tx, data.scope_id).await {
                Ok(removed) => removed,
                Err(_) => {
                    tracing::warn!(code = "files_event_store_error", event_id = %envelope.event_id);
                    return EventOutcome::Retry;
                }
            };
            if tx.commit().await.is_err() {
                return EventOutcome::Retry;
            }
            tracing::info!(
                code = "files_scope_event_applied",
                event_id = %envelope.event_id,
                removed = removed
            );
            EventOutcome::Ack
        }
        _ => EventOutcome::Poison("unsupported_event_type"),
    }
}

async fn maintenance_loop(worker: Arc<Worker>, stop: CancellationToken) {
    loop {
        if stop.is_cancelled() {
            break;
        }
        reconcile_once(&worker).await;
        let report = gc_cycle(&worker.pool, &worker.store, &worker.config).await;
        if report.deleted > 0
            || report.orphan_deleted > 0
            || report.marked > 0
            || report.sessions_expired > 0
            || report.sessions_deferred > 0
        {
            tracing::info!(
                code = "files_gc_cycle",
                examined = report.examined,
                marked = report.marked,
                deleted = report.deleted,
                orphan_deleted = report.orphan_deleted,
                sessions_expired = report.sessions_expired,
                sessions_deferred = report.sessions_deferred
            );
        }
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = tokio::time::sleep(worker.config.gc_interval) => {}
        }
    }
}

async fn reconcile_once(worker: &Worker) {
    reconcile_cycle(&worker.pool, &worker.config, &worker.verify).await;
}

pub async fn reconcile_cycle(pool: &PgPool, config: &WorkerConfig, verify: &VerifyClient) {
    let horizon_ms = config.reconcile_after.as_millis().min(i64::MAX as u128) as i64;
    let references =
        match store::select_unconfirmed_for_reconcile(pool, horizon_ms, config.reconcile_batch)
            .await
        {
            Ok(references) => references,
            Err(_) => {
                tracing::warn!(code = "files_reconcile_select_failed");
                return;
            }
        };
    if references.is_empty() {
        return;
    }
    // Keep the standard message/room_avatar family and the sticker_favorite
    // family in separate bounded verify calls. A Collaborations build that
    // only knows the standard ref types rejects a mixed batch as a whole; it
    // must not block reconciliation of previously supported reservations.
    let mut standard = Vec::new();
    let mut favorites = Vec::new();
    for reference in references {
        if reference.ref_type == "sticker_favorite" {
            favorites.push(reference);
        } else {
            standard.push(reference);
        }
    }
    let mut confirmed = 0usize;
    let mut released = 0usize;
    for (family, group) in [("standard", standard), ("sticker_favorite", favorites)] {
        if group.is_empty() {
            continue;
        }
        let items: Vec<VerifyItem> = group
            .iter()
            .map(|reference| VerifyItem {
                file_id: reference.file_id,
                ref_type: reference.ref_type.clone(),
                ref_id: reference.ref_id,
                scope_id: reference.scope_id,
                ref_version: reference.ref_version,
            })
            .collect();
        let results = match verify.verify(&items).await {
            Ok(results) => results,
            Err(code) => {
                tracing::warn!(code = code, family = family, pending = group.len());
                continue;
            }
        };
        for reference in &group {
            let Some(result) = results.iter().find(|result| {
                result.file_id == reference.file_id
                    && result.ref_type == reference.ref_type
                    && result.ref_id == reference.ref_id
            }) else {
                continue;
            };
            if result.active {
                match store::confirm_reconciled(pool, reference).await {
                    Ok(true) => confirmed += 1,
                    Ok(false) => {}
                    Err(_) => tracing::warn!(code = "files_reconcile_store_error"),
                }
            } else {
                match store::release_unconfirmed(pool, reference).await {
                    Ok(count) => released += count as usize,
                    Err(_) => tracing::warn!(code = "files_reconcile_store_error"),
                }
            }
            let _ = result.current_version;
        }
    }
    if confirmed > 0 || released > 0 {
        tracing::info!(
            code = "files_reconcile_cycle",
            confirmed = confirmed,
            released = released
        );
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct GcReport {
    pub examined: usize,
    pub marked: usize,
    pub deleted: usize,
    pub orphan_deleted: usize,
    pub sessions_expired: usize,
    pub sessions_deferred: usize,
}

pub async fn gc_cycle(
    pool: &PgPool,
    store: &Arc<dyn ObjectStore>,
    config: &WorkerConfig,
) -> GcReport {
    let mut report = GcReport::default();
    if let Ok(s3) = S3Client::new(&config.s3) {
        let (expired, deferred) =
            sweep_expired_upload_sessions(pool, store, config.gc_batch, &s3).await;
        report.sessions_expired = expired;
        report.sessions_deferred = deferred;
    } else {
        tracing::warn!(code = "files_gc_session_s3_client_failed");
    }
    let candidates = match store::gc_candidates(
        pool,
        config.upload_grace,
        config.unbound_grace,
        config.released_grace,
        config.gc_batch,
    )
    .await
    {
        Ok(candidates) => candidates,
        Err(_) => {
            tracing::warn!(code = "files_gc_select_failed");
            return report;
        }
    };
    for id in candidates {
        report.examined += 1;
        let marked = match store::mark_deleting_if_eligible(
            pool,
            id,
            config.upload_grace,
            config.unbound_grace,
            config.released_grace,
        )
        .await
        {
            Ok(marked) => marked,
            Err(_) => {
                tracing::warn!(code = "files_gc_lock_failed", file_id = %id);
                continue;
            }
        };
        if !marked {
            continue;
        }
        report.marked += 1;
        let mut object_failure = false;
        for path in [
            objects::original_path(id),
            objects::thumbnail_path(id),
            objects::staging_path(id),
        ] {
            if objects::delete_object(store.as_ref(), &path).await.is_err() {
                object_failure = true;
                tracing::warn!(code = "files_gc_object_delete_failed", file_id = %id);
                break;
            }
        }
        if object_failure {
            continue;
        }
        match store::delete_file_row(pool, id).await {
            Ok(true) => report.deleted += 1,
            Ok(false) => {}
            Err(_) => tracing::warn!(code = "files_gc_row_delete_failed", file_id = %id),
        }
    }
    report.orphan_deleted = orphan_sweep(pool, store, config).await;
    report
}

async fn sweep_expired_upload_sessions(
    pool: &PgPool,
    store: &Arc<dyn ObjectStore>,
    batch: i64,
    s3: &S3Client,
) -> (usize, usize) {
    let candidates = match store::expired_upload_sessions(pool, batch).await {
        Ok(candidates) => candidates,
        Err(_) => {
            tracing::warn!(code = "files_gc_expired_session_select_failed");
            return (0, 0);
        }
    };
    let mut expired = 0usize;
    let mut deferred = 0usize;
    for candidate in candidates {
        let mut tx = match pool.begin().await {
            Ok(tx) => tx,
            Err(_) => {
                deferred += 1;
                continue;
            }
        };
        // The row lock serializes this bounded maintenance cleanup with upload
        // complete/abort transitions. A concurrent session is skipped.
        let session = match store::lock_expired_upload_session(&mut tx, candidate.upload_id).await {
            Ok(Some(session)) => session,
            Ok(None) => {
                let _ = tx.rollback().await;
                continue;
            }
            Err(_) => {
                let _ = tx.rollback().await;
                deferred += 1;
                continue;
            }
        };
        let key = objects::staging_key(session.file_id);
        let mut cleanup_ok = true;
        if session.mode == "multipart" {
            match session.storage_upload_id.as_deref() {
                Some(storage_upload_id) => {
                    if !matches!(
                        s3.abort_multipart(&key, storage_upload_id).await,
                        Ok(()) | Err(S3Error::NoSuchUpload)
                    ) {
                        cleanup_ok = false;
                    }
                }
                None => cleanup_ok = false,
            }
        }
        if cleanup_ok
            && objects::delete_object(store.as_ref(), &objects::staging_path(session.file_id))
                .await
                .is_err()
        {
            cleanup_ok = false;
        }
        if !cleanup_ok {
            let _ = tx.rollback().await;
            deferred += 1;
            tracing::warn!(
                code = "files_gc_expired_session_deferred",
                upload_id = %session.upload_id
            );
            continue;
        }
        match store::mark_upload_session_expired(&mut tx, session.upload_id, session.file_id).await
        {
            Ok(true) => match tx.commit().await {
                Ok(()) => expired += 1,
                Err(_) => deferred += 1,
            },
            Ok(false) => {
                let _ = tx.rollback().await;
                deferred += 1;
            }
            Err(_) => {
                let _ = tx.rollback().await;
                deferred += 1;
            }
        }
    }
    if expired > 0 || deferred > 0 {
        tracing::info!(
            code = "files_gc_expired_sessions",
            expired = expired,
            deferred = deferred
        );
    }
    (expired, deferred)
}

async fn orphan_sweep(pool: &PgPool, store: &Arc<dyn ObjectStore>, config: &WorkerConfig) -> usize {
    let mut removed_total = 0usize;
    for (prefix, grace) in [
        ("staging", config.upload_grace),
        ("original", config.released_grace),
        ("thumbnail", config.released_grace),
    ] {
        let prefix_path = ObjectPath::from(prefix);
        let list = store.list(Some(&prefix_path));
        let mut list = Box::pin(list);
        let mut examined = 0i64;
        let mut removed = 0usize;
        while examined < config.gc_batch {
            let Some(item) = list.next().await else {
                break;
            };
            let meta = match item {
                Ok(meta) => meta,
                Err(_) => {
                    tracing::warn!(code = "files_gc_orphan_list_failed", prefix = prefix);
                    break;
                }
            };
            examined += 1;
            let Some(filename) = meta.location.filename() else {
                continue;
            };
            let Ok(raw_id) = filename.parse::<i64>() else {
                continue;
            };
            let Ok(id) = SnowflakeId::from_raw(raw_id) else {
                continue;
            };
            if meta.last_modified > Utc::now() - chrono_duration(grace) {
                continue;
            }
            let state = match store::file_state(pool, id).await {
                Ok(state) => state,
                Err(_) => continue,
            };
            let orphan = match prefix {
                "staging" => matches!(state.as_deref(), None | Some("ready")),
                _ => state.is_none(),
            };
            if !orphan {
                continue;
            }
            if objects::delete_object(store.as_ref(), &meta.location)
                .await
                .is_ok()
            {
                removed += 1;
            }
        }
        if removed > 0 {
            tracing::info!(
                code = "files_gc_orphans_removed",
                prefix = prefix,
                removed = removed
            );
        }
        removed_total += removed;
    }
    removed_total
}

fn chrono_duration(duration: Duration) -> ChronoDuration {
    ChronoDuration::milliseconds(duration.as_millis().min(i64::MAX as u128) as i64)
}
