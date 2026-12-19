//! Stream terminal-task scheduler and PostgreSQL finalizer.
//!
//! The scheduler polls the Redis active-state index maintained by
//! `message_stream`; terminal tasks themselves live in PostgreSQL. The
//! finalizer updates the message/version/change log/search task in one local
//! transaction and deletes the task only after commit. A task that fails is
//! retried with bounded exponential backoff. No Redis or NATS call is made
//! while the PostgreSQL finalization transaction is open.
//!
//! After commit, a finalized stream publishes the authoritative
//! `stream.completed` push event using the committed message version, change
//! cursor, final content and server metadata. The online publication is
//! best-effort: a NATS failure is logged but never rolls back or retries the
//! durable finalization because clients recover the same snapshot through the
//! HTTP stream read and sync/history paths.

use crate::{
    content::parse_stream_final_content,
    message_config::{load_shards_from_env, MessageStoreConfig},
    message_metadata::{MessageMetadata, OfflinePushInfo},
    message_options::MessageOptions,
    message_pipeline::{
        MessageEnvelope, MessageStreamCompletedData, EVENT_STREAM_COMPLETED, MESSAGE_SCHEMA_VERSION,
    },
    message_publisher::MessagePublisher,
    message_store::MessageStore,
    message_stream::schedule_due_terminal_tasks,
    message_worker::connect_runtime_postgres,
};
use chrono::{Duration as ChronoDuration, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use std::{env, sync::Arc, time::Duration};
use syncwave_platform::{
    id::{parse_instance_id, random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const DEFAULT_POLL_MS: u64 = 500;
const DEFAULT_RETRY_BASE_MS: u64 = 1_000;
const MAX_TASKS_PER_TICK: usize = 32;

#[derive(Debug, sqlx::FromRow)]
struct TerminalTaskRow {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: String,
    final_content: String,
    base_message_version: i32,
    stream_completed_at: chrono::DateTime<Utc>,
    attempts: i32,
}

#[derive(Debug, sqlx::FromRow)]
struct TerminalMessageRow {
    id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    content_type: String,
    content: String,
    version: i32,
    created_at: chrono::DateTime<Utc>,
    sender_platform: String,
    options: String,
    at_user_id_list: Vec<i64>,
    at_all: bool,
    attached_info: String,
    ex: String,
    offline_push_info: Option<String>,
    client_format_version: i32,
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

#[derive(Debug, Clone)]
enum TerminalOutcome {
    Finalized {
        version: i32,
        completion: Option<Box<MessageStreamCompletedData>>,
    },
    AlreadyFinal,
}

fn env_ms(name: &str, default: u64, min: u64, max: u64) -> Result<u64, SafeError> {
    let Some(raw) = env::var(name).ok().filter(|value| !value.is_empty()) else {
        return Ok(default);
    };
    let value = raw
        .parse::<u64>()
        .map_err(|_| SafeError("config_invalid_stream_terminal_interval"))?;
    if !(min..=max).contains(&value) {
        return Err(SafeError("config_invalid_stream_terminal_interval"));
    }
    Ok(value)
}

fn task_failure(_error: sqlx::Error) -> TaskFailure {
    TaskFailure::new("message_stream_terminal_store_error")
}

fn retry_delay_ms(attempts: i32, retry_base_ms: u64) -> u64 {
    let exponent = u32::try_from(attempts.saturating_add(1).min(6)).unwrap_or(6);
    retry_base_ms.saturating_mul(1u64 << exponent).min(60_000)
}

fn completion_metadata(message: &TerminalMessageRow) -> Option<MessageMetadata> {
    let options: MessageOptions = serde_json::from_str(&message.options).ok()?;
    let offline_push_info: Option<OfflinePushInfo> = message
        .offline_push_info
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .ok()?;
    let at_user_id_list = message
        .at_user_id_list
        .iter()
        .map(|raw| SnowflakeId::from_raw(*raw).ok())
        .collect::<Option<Vec<_>>>()?;
    let metadata = MessageMetadata {
        sender_platform: message.sender_platform.clone(),
        options,
        at_user_id_list,
        at_all: message.at_all,
        attached_info: message.attached_info.clone(),
        ex: message.ex.clone(),
        offline_push_info,
        client_format_version: message.client_format_version,
    };
    metadata.validate().ok()?;
    (metadata.options.is_history && metadata.options.is_persistent).then_some(metadata)
}

fn create_id_generator() -> Result<IdGenerator, SafeError> {
    let raw = env::var("SYNCWAVE_SNOWFLAKE_INSTANCE_ID")
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("config_missing_snowflake_instance_id"))?;
    let instance =
        parse_instance_id(&raw).map_err(|_| SafeError("config_invalid_snowflake_instance_id"))?;
    IdGenerator::new(IdNamespace::Collaboration, instance)
        .map_err(|_| SafeError("message_stream_terminal_id_generator_init_failed"))
}

async fn finalize_task(
    tx: &mut Transaction<'_, Postgres>,
    task: &TerminalTaskRow,
) -> Result<TerminalOutcome, TaskFailure> {
    if parse_stream_final_content(&task.final_content).is_err() {
        return Err(TaskFailure::new("invalid_stream_final_content"));
    }
    let message: Option<TerminalMessageRow> = sqlx::query_as(
        "SELECT id, room_id, room_seq, sender_id, client_msg_id, content_type, content, version, \
                created_at, sender_platform, options::text AS options, at_user_id_list, at_all, \
                attached_info, ex, offline_push_info::text AS offline_push_info, \
                client_format_version, recalled_at \
         FROM messages WHERE id = $1 FOR UPDATE",
    )
    .bind(task.message_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(task_failure)?;
    let Some(message) = message else {
        return Err(TaskFailure::new("message_not_found"));
    };
    if message.id != task.message_id
        || message.room_id != task.room_id
        || message.sender_id != task.sender_id
        || message.client_msg_id != task.client_msg_id
    {
        return Err(TaskFailure::new("message_identity_mismatch"));
    }
    if message.content_type != "stream" {
        return Err(TaskFailure::new("message_not_stream"));
    }
    if message.recalled_at.is_some() {
        return Err(TaskFailure::new("message_recalled"));
    }
    if message.version == task.base_message_version.saturating_add(1)
        && message.content == task.final_content
    {
        sqlx::query("DELETE FROM message_stream_terminal_tasks WHERE message_id = $1")
            .bind(task.message_id)
            .execute(&mut **tx)
            .await
            .map_err(task_failure)?;
        return Ok(TerminalOutcome::AlreadyFinal);
    }
    if message.version != task.base_message_version {
        return Err(TaskFailure::new("message_version_conflict"));
    }
    let new_version: i32 = sqlx::query_scalar(
        "UPDATE messages \
         SET content = $2, version = version + 1, updated_at = now() \
         WHERE id = $1 AND version = $3 AND recalled_at IS NULL \
         RETURNING version",
    )
    .bind(task.message_id)
    .bind(&task.final_content)
    .bind(task.base_message_version)
    .fetch_optional(&mut **tx)
    .await
    .map_err(task_failure)?
    .ok_or(TaskFailure::new("message_version_conflict"))?;

    let (change_seq, room_acl_version): (i64, i64) = sqlx::query_as(
        "UPDATE rooms \
         SET last_change_seq = last_change_seq + 1, \
             last_activity_at = GREATEST(last_activity_at, $2) \
         WHERE id = $1 RETURNING last_change_seq, acl_version",
    )
    .bind(task.room_id)
    .bind(task.stream_completed_at)
    .fetch_optional(&mut **tx)
    .await
    .map_err(task_failure)?
    .ok_or(TaskFailure::new("room_not_found"))?;

    sqlx::query(
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES ($1, $2, 'stream.completed', $3, $4)",
    )
    .bind(task.room_id)
    .bind(change_seq)
    .bind(task.message_id)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(task_failure)?;

    sqlx::query(
        "DELETE FROM message_search_tasks \
         WHERE message_id = $1 AND message_version < $2",
    )
    .bind(task.message_id)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(task_failure)?;
    sqlx::query(
        "INSERT INTO message_search_tasks \
         (message_id, message_version, operation) \
         VALUES ($1, $2, 'upsert') \
         ON CONFLICT (message_id, message_version, operation) DO NOTHING",
    )
    .bind(task.message_id)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(task_failure)?;

    sqlx::query("DELETE FROM message_stream_terminal_tasks WHERE message_id = $1")
        .bind(task.message_id)
        .execute(&mut **tx)
        .await
        .map_err(task_failure)?;
    let completion = completion_metadata(&message).map(|metadata| {
        Box::new(MessageStreamCompletedData {
            message_id: message.id,
            room_id: message.room_id,
            room_seq: message.room_seq,
            sender_id: message.sender_id,
            client_msg_id: message.client_msg_id.clone(),
            message_version: new_version,
            change_cursor: change_seq,
            room_acl_version,
            content_type: message.content_type.clone(),
            content: task.final_content.clone(),
            created_at: message.created_at,
            metadata,
            completed_at: task.stream_completed_at,
        })
    });
    if completion.is_none() {
        tracing::warn!(
            code = "message_stream_terminal_completion_metadata_invalid",
            message_id = %task.message_id
        );
    }
    Ok(TerminalOutcome::Finalized {
        version: new_version,
        completion,
    })
}

async fn record_failure(
    pool: &PgPool,
    task: &TerminalTaskRow,
    code: &'static str,
    retry_base_ms: u64,
) -> Result<(), SafeError> {
    let delay_ms = retry_delay_ms(task.attempts, retry_base_ms);
    let available_at = Utc::now() + ChronoDuration::milliseconds(delay_ms as i64);
    sqlx::query(
        "UPDATE message_stream_terminal_tasks \
         SET attempts = attempts + 1, available_at = $2, \
             last_error_code = $3, updated_at = now() \
         WHERE message_id = $1",
    )
    .bind(task.message_id)
    .bind(available_at)
    .bind(code)
    .execute(pool)
    .await
    .map_err(|_| SafeError("message_stream_terminal_store_error"))?;
    Ok(())
}

async fn publish_stream_completed(
    publisher: &MessagePublisher,
    generator: &IdGenerator,
    completion: MessageStreamCompletedData,
) {
    let event_id = match generator.next() {
        Ok(event_id) => event_id,
        Err(_) => {
            tracing::warn!(code = "message_stream_terminal_completed_event_id_failed");
            return;
        }
    };
    let room_id = completion.room_id;
    let message_id = completion.message_id;
    let envelope = MessageEnvelope {
        schema_version: MESSAGE_SCHEMA_VERSION,
        event_id,
        event_type: EVENT_STREAM_COMPLETED.to_string(),
        occurred_at: Utc::now(),
        trace_id: random_correlation_id(),
        data: completion,
    };
    if let Err(error) = publisher.publish_push(room_id, &envelope).await {
        tracing::warn!(
            code = "message_stream_terminal_completed_publish_failed",
            message_id = %message_id,
            reason = ?error
        );
    }
}

async fn process_one_terminal_task(
    pool: &PgPool,
    publisher: &MessagePublisher,
    generator: &IdGenerator,
    retry_base_ms: u64,
) -> Result<bool, SafeError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| SafeError("message_stream_terminal_store_error"))?;
    let task: Option<TerminalTaskRow> = sqlx::query_as(
        "SELECT message_id, room_id, sender_id, client_msg_id, final_content, \
                base_message_version, stream_completed_at, attempts \
         FROM message_stream_terminal_tasks \
         WHERE available_at <= now() \
         ORDER BY available_at ASC, created_at ASC \
         FOR UPDATE SKIP LOCKED LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| SafeError("message_stream_terminal_store_error"))?;
    let Some(task) = task else {
        tx.commit()
            .await
            .map_err(|_| SafeError("message_stream_terminal_store_error"))?;
        return Ok(false);
    };
    match finalize_task(&mut tx, &task).await {
        Ok(outcome) => {
            tx.commit()
                .await
                .map_err(|_| SafeError("message_stream_terminal_store_error"))?;
            match outcome {
                TerminalOutcome::Finalized {
                    version,
                    completion,
                } => {
                    tracing::info!(
                        code = "message_stream_terminal_finalized",
                        message_id = %task.message_id,
                        message_version = version
                    );
                    if let Some(completion) = completion {
                        publish_stream_completed(publisher, generator, *completion).await;
                    }
                }
                TerminalOutcome::AlreadyFinal => {
                    tracing::info!(
                        code = "message_stream_terminal_already_final",
                        message_id = %task.message_id
                    );
                }
            }
            Ok(true)
        }
        Err(failure) => {
            let _ = tx.rollback().await;
            record_failure(pool, &task, failure.code, retry_base_ms).await?;
            tracing::warn!(
                code = "message_stream_terminal_task_failed",
                message_id = %task.message_id,
                error_code = failure.code,
                attempts = task.attempts
            );
            Ok(true)
        }
    }
}

async fn scheduler_loop(
    pool: PgPool,
    store: MessageStore,
    stop: CancellationToken,
    poll_ms: u64,
) -> Result<(), SafeError> {
    while !stop.is_cancelled() {
        if let Err(error) = schedule_due_terminal_tasks(&pool, &store).await {
            tracing::warn!(
                code = "message_stream_terminal_schedule_failed",
                reason = ?error
            );
        }
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = tokio::time::sleep(Duration::from_millis(poll_ms)) => {}
        }
    }
    Ok(())
}

async fn processor_loop(
    pool: PgPool,
    publisher: Arc<MessagePublisher>,
    generator: Arc<IdGenerator>,
    stop: CancellationToken,
    poll_ms: u64,
    retry_base_ms: u64,
) -> Result<(), SafeError> {
    while !stop.is_cancelled() {
        for _ in 0..MAX_TASKS_PER_TICK {
            match process_one_terminal_task(
                &pool,
                publisher.as_ref(),
                generator.as_ref(),
                retry_base_ms,
            )
            .await
            {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => {
                    tracing::warn!(
                        code = "message_stream_terminal_process_failed",
                        reason = %error
                    );
                    break;
                }
            }
        }
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = tokio::time::sleep(Duration::from_millis(poll_ms)) => {}
        }
    }
    Ok(())
}

pub async fn run() -> Result<(), SafeError> {
    let poll_ms = env_ms(
        "SYNCWAVE_STREAM_TERMINAL_POLL_MS",
        DEFAULT_POLL_MS,
        20,
        60_000,
    )?;
    let retry_base_ms = env_ms(
        "SYNCWAVE_STREAM_TERMINAL_RETRY_BASE_MS",
        DEFAULT_RETRY_BASE_MS,
        100,
        60_000,
    )?;
    let pool = connect_runtime_postgres().await?;
    let store = MessageStore::from_env("collaboration", MessageStoreConfig::from_env()?)?;
    store
        .ping()
        .await
        .map_err(|_| SafeError("message_stream_terminal_redis_unavailable"))?;
    let shards = load_shards_from_env()?;
    let publisher = Arc::new(MessagePublisher::from_env(shards)?);
    let generator = Arc::new(create_id_generator()?);

    let stop = CancellationToken::new();
    let signal_stop = stop.clone();
    let signal = tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal_stop.cancel();
    });
    tracing::info!(
        code = "message_stream_terminal_worker_started",
        poll_ms,
        retry_base_ms,
        shards
    );
    let mut tasks = JoinSet::new();
    tasks.spawn(scheduler_loop(
        pool.clone(),
        store.clone(),
        stop.clone(),
        poll_ms,
    ));
    tasks.spawn(processor_loop(
        pool.clone(),
        publisher.clone(),
        generator.clone(),
        stop.clone(),
        poll_ms,
        retry_base_ms,
    ));
    let outcome = tokio::select! {
        _ = stop.cancelled() => Ok::<(), SafeError>(()),
        joined = tasks.join_next() => {
            match joined {
                None => Ok(()),
                Some(Ok(Ok(()))) => {
                    if stop.is_cancelled() {
                        Ok(())
                    } else {
                        stop.cancel();
                        Err(SafeError("message_stream_terminal_worker_stopped_unexpectedly"))
                    }
                }
                Some(Ok(Err(error))) => {
                    stop.cancel();
                    Err(error)
                }
                Some(Err(_)) => {
                    stop.cancel();
                    Err(SafeError("message_stream_terminal_worker_task_failed"))
                }
            }
        }
    };
    stop.cancel();
    while tasks.join_next().await.is_some() {}
    signal.abort();
    pool.close().await;
    tracing::info!(
        code = "message_stream_terminal_worker_stopped",
        error = match &outcome {
            Ok(()) => "none",
            Err(error) => error.0,
        }
    );
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_delay_is_bounded() {
        assert_eq!(retry_delay_ms(0, 1_000), 2_000);
        assert_eq!(retry_delay_ms(10, 1_000), 60_000);
    }
}
