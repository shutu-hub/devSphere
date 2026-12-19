//! Durable message-search projection worker and rebuild entry point.
//!
//! `message_persist`, Stream terminalization and recall/deletion flows write
//! durable `message_search_tasks` rows in the same PostgreSQL transaction as
//! their message mutation. This module consumes those tasks in bounded-order
//! batches and maintains `message_search_documents` as a derived projection
//! of authoritative `messages` rows. It never changes message state and never
//! performs a search query itself.
//!
//! The worker has no Redis or NATS dependency. A task failure is recorded on
//! the task row and retried with bounded exponential backoff; a worker restart
//! simply resumes from PostgreSQL. Projection writes are version-guarded so a
//! delayed older task cannot overwrite a newer message version.

use crate::{
    content::{parse_stream_final_content, MAX_MESSAGE_BYTES},
    message_worker::connect_runtime_postgres,
};
use chrono::{Duration as ChronoDuration, Utc};
use serde_json::Value;
use sqlx::{PgPool, Postgres, Transaction};
use std::{env, time::Duration};
use syncwave_platform::{id::SnowflakeId, SafeError};
use tokio_util::sync::CancellationToken;

const DEFAULT_POLL_MS: u64 = 500;
const DEFAULT_RETRY_BASE_MS: u64 = 1_000;
const MAX_TASKS_PER_TICK: usize = 32;
const MAX_RETRY_DELAY_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy)]
struct SearchWorkerSettings {
    poll_ms: u64,
    retry_base_ms: u64,
}

#[derive(Debug, sqlx::FromRow)]
struct SearchTaskRow {
    message_id: SnowflakeId,
    message_version: i32,
    operation: String,
    attempts: i32,
}

#[derive(Debug, sqlx::FromRow)]
struct SearchMessageRow {
    id: SnowflakeId,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    version: i32,
    content_type: String,
    content: String,
    created_at: chrono::DateTime<Utc>,
    recalled_at: Option<chrono::DateTime<Utc>>,
}

#[derive(Debug)]
struct TaskFailure {
    code: &'static str,
}

impl TaskFailure {
    fn new(code: &'static str) -> Self {
        Self { code }
    }
}

#[derive(Debug, Clone, Copy)]
enum TaskOutcome {
    Projected,
    Deleted,
    Recalled,
    StreamNotFinal,
    MissingMessageRemoved,
    StaleVersion,
}

impl TaskOutcome {
    fn code(self) -> &'static str {
        match self {
            Self::Projected => "message_search_projected",
            Self::Deleted => "message_search_deleted",
            Self::Recalled => "message_search_recalled_removed",
            Self::StreamNotFinal => "message_search_stream_not_final",
            Self::MissingMessageRemoved => "message_search_missing_message_removed",
            Self::StaleVersion => "message_search_stale_version_skipped",
        }
    }
}

fn failure() -> TaskFailure {
    TaskFailure::new("message_search_store_error")
}

fn env_ms(name: &str, default: u64, min: u64, max: u64) -> Result<u64, SafeError> {
    let Some(raw) = env::var(name).ok().filter(|value| !value.is_empty()) else {
        return Ok(default);
    };
    let value = raw
        .parse::<u64>()
        .map_err(|_| SafeError("config_invalid_message_search_interval"))?;
    if !(min..=max).contains(&value) {
        return Err(SafeError("config_invalid_message_search_interval"));
    }
    Ok(value)
}

fn settings_from_env() -> Result<SearchWorkerSettings, SafeError> {
    Ok(SearchWorkerSettings {
        poll_ms: env_ms("SYNCWAVE_SEARCH_POLL_MS", DEFAULT_POLL_MS, 20, 60_000)?,
        retry_base_ms: env_ms(
            "SYNCWAVE_SEARCH_RETRY_BASE_MS",
            DEFAULT_RETRY_BASE_MS,
            100,
            60_000,
        )?,
    })
}

fn retry_delay_ms(attempts: i32, retry_base_ms: u64) -> u64 {
    let exponent = u32::try_from(attempts.saturating_add(1).min(6)).unwrap_or(6);
    retry_base_ms
        .saturating_mul(1u64 << exponent)
        .min(MAX_RETRY_DELAY_MS)
}

fn collect_string_values(value: &Value, output: &mut Vec<String>) {
    match value {
        Value::String(value) => output.push(value.clone()),
        Value::Array(values) => {
            for value in values {
                collect_string_values(value, output);
            }
        }
        Value::Object(values) => {
            for value in values.values() {
                collect_string_values(value, output);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Extract the user-searchable text from a final persisted message content.
///
/// Plain text is indexed as-is. JSON content contributes recursively extracted
/// string values (keys and scalar numbers are not indexed). A stream message is
/// indexable only after its canonical terminal envelope is persisted; its
/// textual `content` and concatenated packet text are included so substring
/// matches can span packet boundaries without storing duplicate packet copies.
fn searchable_text(content_type: &str, content: &str) -> Option<String> {
    if content_type == "stream" {
        let envelope = parse_stream_final_content(content).ok()?;
        let parts = [envelope.kind, envelope.content, envelope.packets.concat()];
        return Some(parts.join("\n"));
    }
    match serde_json::from_str::<Value>(content) {
        Ok(value) => {
            let mut parts = Vec::new();
            collect_string_values(&value, &mut parts);
            Some(parts.join("\n"))
        }
        Err(_) => Some(content.to_owned()),
    }
}

async fn delete_document(
    tx: &mut Transaction<'_, Postgres>,
    message_id: SnowflakeId,
) -> Result<(), TaskFailure> {
    sqlx::query("DELETE FROM message_search_documents WHERE message_id = $1")
        .bind(message_id)
        .execute(&mut **tx)
        .await
        .map_err(|_| failure())?;
    Ok(())
}

async fn delete_task(
    tx: &mut Transaction<'_, Postgres>,
    task: &SearchTaskRow,
) -> Result<(), TaskFailure> {
    sqlx::query(
        "DELETE FROM message_search_tasks \
         WHERE message_id = $1 AND message_version = $2 AND operation = $3",
    )
    .bind(task.message_id)
    .bind(task.message_version)
    .bind(&task.operation)
    .execute(&mut **tx)
    .await
    .map_err(|_| failure())?;
    Ok(())
}

async fn apply_task(
    tx: &mut Transaction<'_, Postgres>,
    task: &SearchTaskRow,
) -> Result<TaskOutcome, TaskFailure> {
    let message: Option<SearchMessageRow> = sqlx::query_as(
        "SELECT id, room_id, sender_id, version, content_type, content, created_at, recalled_at \
         FROM messages WHERE id = $1",
    )
    .bind(task.message_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| failure())?;
    let Some(message) = message else {
        delete_document(tx, task.message_id).await?;
        delete_task(tx, task).await?;
        return Ok(TaskOutcome::MissingMessageRemoved);
    };
    if message.version > task.message_version {
        delete_task(tx, task).await?;
        return Ok(TaskOutcome::StaleVersion);
    }
    if message.version < task.message_version {
        return Err(TaskFailure::new("message_search_version_pending"));
    }
    if task.operation == "delete" {
        delete_document(tx, task.message_id).await?;
        delete_task(tx, task).await?;
        return Ok(TaskOutcome::Deleted);
    }
    if message.recalled_at.is_some() {
        delete_document(tx, task.message_id).await?;
        delete_task(tx, task).await?;
        return Ok(TaskOutcome::Recalled);
    }
    let Some(content) = searchable_text(&message.content_type, &message.content) else {
        delete_document(tx, task.message_id).await?;
        delete_task(tx, task).await?;
        return Ok(TaskOutcome::StreamNotFinal);
    };
    // Search text is derived from a message whose total content is already
    // within the final 64 KiB bound. Keep the projection bound explicit so a
    // future content-type extractor cannot bypass the document constraint.
    if content.len() > MAX_MESSAGE_BYTES {
        return Err(TaskFailure::new("message_search_text_too_large"));
    }
    sqlx::query(
        "INSERT INTO message_search_documents \
         (message_id, room_id, sender_id, message_version, content_type, content, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, now()) \
         ON CONFLICT (message_id) DO UPDATE SET \
             room_id = EXCLUDED.room_id, \
             sender_id = EXCLUDED.sender_id, \
             message_version = EXCLUDED.message_version, \
             content_type = EXCLUDED.content_type, \
             content = EXCLUDED.content, \
             created_at = EXCLUDED.created_at, \
             updated_at = now() \
         WHERE message_search_documents.message_version <= EXCLUDED.message_version",
    )
    .bind(message.id)
    .bind(message.room_id)
    .bind(message.sender_id)
    .bind(message.version)
    .bind(&message.content_type)
    .bind(content)
    .bind(message.created_at)
    .execute(&mut **tx)
    .await
    .map_err(|_| failure())?;
    delete_task(tx, task).await?;
    Ok(TaskOutcome::Projected)
}

async fn record_failure(
    pool: &PgPool,
    task: &SearchTaskRow,
    code: &'static str,
    retry_base_ms: u64,
) -> Result<(), SafeError> {
    let delay_ms = retry_delay_ms(task.attempts, retry_base_ms);
    let available_at = Utc::now() + ChronoDuration::milliseconds(delay_ms as i64);
    sqlx::query(
        "UPDATE message_search_tasks \
         SET attempts = attempts + 1, available_at = $4, \
             last_error_code = $5, updated_at = now() \
         WHERE message_id = $1 AND message_version = $2 AND operation = $3",
    )
    .bind(task.message_id)
    .bind(task.message_version)
    .bind(&task.operation)
    .bind(available_at)
    .bind(code)
    .execute(pool)
    .await
    .map_err(|_| SafeError("message_search_store_error"))?;
    Ok(())
}

async fn process_one_task(
    pool: &PgPool,
    settings: SearchWorkerSettings,
) -> Result<bool, SafeError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| SafeError("message_search_store_error"))?;
    let task: Option<SearchTaskRow> = sqlx::query_as(
        "SELECT message_id, message_version, operation, attempts \
         FROM message_search_tasks \
         WHERE available_at <= now() \
         ORDER BY available_at ASC, created_at ASC, message_id ASC, \
                  message_version ASC, operation ASC \
         FOR UPDATE SKIP LOCKED LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| SafeError("message_search_store_error"))?;
    let Some(task) = task else {
        tx.commit()
            .await
            .map_err(|_| SafeError("message_search_store_error"))?;
        return Ok(false);
    };
    match apply_task(&mut tx, &task).await {
        Ok(outcome) => {
            tx.commit()
                .await
                .map_err(|_| SafeError("message_search_store_error"))?;
            tracing::debug!(
                code = outcome.code(),
                message_id = %task.message_id,
                message_version = task.message_version,
                attempts = task.attempts
            );
            Ok(true)
        }
        Err(error) => {
            let _ = tx.rollback().await;
            record_failure(pool, &task, error.code, settings.retry_base_ms).await?;
            tracing::warn!(
                code = "message_search_task_retry",
                message_id = %task.message_id,
                message_version = task.message_version,
                error_code = error.code,
                attempts = task.attempts
            );
            Ok(true)
        }
    }
}

async fn processor_loop(
    pool: &PgPool,
    stop: CancellationToken,
    settings: SearchWorkerSettings,
) -> Result<(), SafeError> {
    while !stop.is_cancelled() {
        for _ in 0..MAX_TASKS_PER_TICK {
            match process_one_task(pool, settings).await {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => {
                    tracing::warn!(
                        code = "message_search_process_failed",
                        reason = %error
                    );
                    break;
                }
            }
        }
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = tokio::time::sleep(Duration::from_millis(settings.poll_ms)) => {}
        }
    }
    Ok(())
}

/// Run the long-lived search projection worker against the Collaboration
/// runtime PostgreSQL role. The worker is replay-safe and has no order
/// dependency on the message pipeline beyond durable task rows.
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
        code = "message_search_worker_started",
        poll_ms = settings.poll_ms,
        retry_base_ms = settings.retry_base_ms
    );
    let outcome = processor_loop(&pool, stop.clone(), settings).await;
    stop.cancel();
    signal.abort();
    pool.close().await;
    tracing::info!(
        code = "message_search_worker_stopped",
        error = match &outcome {
            Ok(()) => "none",
            Err(error) => error.0,
        }
    );
    outcome
}

/// Re-enqueue the current final version of every stored message for
/// projection. Existing matching tasks are reset to eligible immediately;
/// orphan tasks/documents without a current message are removed. This is an
/// ops/rebuild tool only and never mutates messages themselves.
pub async fn rebuild(pool: &PgPool) -> Result<u64, SafeError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| SafeError("message_search_store_error"))?;
    sqlx::query(
        "DELETE FROM message_search_tasks t \
         WHERE NOT EXISTS (SELECT 1 FROM messages m WHERE m.id = t.message_id)",
    )
    .execute(&mut *tx)
    .await
    .map_err(|_| SafeError("message_search_store_error"))?;
    sqlx::query(
        "DELETE FROM message_search_documents d \
         WHERE NOT EXISTS (SELECT 1 FROM messages m WHERE m.id = d.message_id)",
    )
    .execute(&mut *tx)
    .await
    .map_err(|_| SafeError("message_search_store_error"))?;
    let result = sqlx::query(
        "INSERT INTO message_search_tasks \
         (message_id, message_version, operation) \
         SELECT m.id, m.version, \
                CASE WHEN m.recalled_at IS NULL THEN 'upsert' ELSE 'delete' END \
         FROM messages m \
         ON CONFLICT (message_id, message_version, operation) DO UPDATE SET \
             attempts = 0, available_at = now(), \
             last_error_code = NULL, updated_at = now()",
    )
    .execute(&mut *tx)
    .await
    .map_err(|_| SafeError("message_search_store_error"))?;
    tx.commit()
        .await
        .map_err(|_| SafeError("message_search_store_error"))?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_and_json_string_values_are_indexed() {
        assert_eq!(
            searchable_text("text/plain", "Hello 世界"),
            Some("Hello 世界".to_owned())
        );
        assert_eq!(
            searchable_text("file", "{\"file_id\":\"9007199254740993\"}"),
            Some("9007199254740993".to_owned())
        );
        let custom = searchable_text(
            "custom",
            "{\"title\":\"hello\",\"nested\":[\"世界\",{\"text\":\"leaf\"}],\"count\":7}",
        )
        .expect("JSON string extraction");
        for value in ["hello", "世界", "leaf"] {
            assert!(custom.split('\n').any(|part| part == value));
        }
        assert!(!custom.contains("title"));
        assert!(!custom.contains("count"));
        assert!(!custom.split('\n').any(|part| part == "7"));
    }

    #[test]
    fn stream_is_indexable_only_after_canonical_terminal_persistence() {
        let open = "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}";
        assert_eq!(searchable_text("stream", open), None);
        let final_content =
            "{\"type\":\"markdown\",\"content\":\"final\",\"packets\":[\"Hel\",\"lo \"],\"end\":true}";
        assert_eq!(
            searchable_text("stream", final_content),
            Some("markdown\nfinal\nHello ".to_owned())
        );
    }

    #[test]
    fn retry_delay_is_bounded() {
        assert_eq!(retry_delay_ms(0, 1_000), 2_000);
        assert_eq!(retry_delay_ms(1, 1_000), 4_000);
        assert_eq!(retry_delay_ms(50, 1_000), 60_000);
    }
}
