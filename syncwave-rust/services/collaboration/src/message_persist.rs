//! `collaboration-msgpersist`: PostgreSQL persistence stage.
//!
//! It consumes `message.created` per room shard and commits the persistent
//! facts in one local transaction: message row, room sequence/activity,
//! room_events, sender read position, durable search-task intent, and
//! file-reference Outbox (confirmed only while the room is active, otherwise
//! released). It never writes the legacy `message.created`/`message.updated`
//! Outbox events and makes no external network calls inside the transaction.

use crate::{
    content::{stored_file_id, validate_message_content},
    message_config::MessageStoreConfig,
    message_metadata::{
        request_hash_v1, request_hash_v2_from_server, valid_request_fingerprint_version,
        MessageSendMetadata,
    },
    message_pipeline::{
        shard_for_room, subject_for, supported_message_schema_version, MessageCreatedData,
        MessageEnvelope, MessageStage, EVENT_MESSAGE_CREATED, STREAM_MESSAGE_DLQ,
        STREAM_MESSAGE_TO_PERSIST,
    },
    message_store::{MessageFailureContext, MessageStore},
    message_worker::{
        connect_nats, connect_runtime_postgres, ensure_streams, get_consumer, publish_dlq,
        required_streams, MessageWorkerConfig,
    },
    service::{add_outbox_event, file_reference_payload, valid_client_msg_id},
};
use async_nats::jetstream::{self, consumer::PullConsumer, AckKind};
use futures_util::StreamExt;
use sqlx::{PgPool, Postgres, Transaction};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_platform::{
    id::{parse_instance_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const STAGE: MessageStage = MessageStage::Persist;
const FETCH_WAIT: Duration = Duration::from_secs(1);
const PULL_BATCH: usize = 16;
const RETRY_WAIT: Duration = Duration::from_secs(1);

enum PersistOutcome {
    Persisted,
    Duplicate,
    Retry,
    Conflict(&'static str),
}

#[derive(sqlx::FromRow)]
struct RoomState {
    status: String,
    last_seq: i64,
}

#[derive(sqlx::FromRow)]
struct PersistedMessageRow {
    match_kind: i32,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    request_hash: Vec<u8>,
    content_type: String,
    content: String,
    version: i32,
    request_fingerprint_version: i32,
}

pub async fn run() -> Result<(), SafeError> {
    let config = MessageWorkerConfig::from_env(
        "collaboration-msgpersist",
        "SYNCWAVE_MESSAGE_PERSIST_NATS_USER",
        "SYNCWAVE_MESSAGE_PERSIST_NATS_PASSWORD",
        "message-persist",
    )?;
    let store = Arc::new(MessageStore::from_env(
        "collaboration",
        MessageStoreConfig::from_env()?,
    )?);
    store
        .ping()
        .await
        .map_err(|_| SafeError("message_redis_unavailable"))?;
    let pool = connect_runtime_postgres().await?;
    let generator = Arc::new(create_id_generator()?);
    let client = connect_nats(&config).await?;
    ensure_streams(
        &client,
        &required_streams(STAGE, &[STREAM_MESSAGE_TO_PERSIST, STREAM_MESSAGE_DLQ]),
    )
    .await?;

    let mut consumers: Vec<(u32, PullConsumer)> = Vec::new();
    for shard in config.shard_start..config.shard_end {
        consumers.push((shard, get_consumer(&client, STAGE, shard).await?));
    }

    let mut owned = Vec::new();
    for shard in config.shard_start..config.shard_end {
        match store.acquire_owner(STAGE, shard, &config.worker_id).await {
            Ok(true) => owned.push(shard),
            Ok(false) => {
                release_owners(&store, &owned, &config.worker_id).await;
                return Err(SafeError("message_owner_conflict"));
            }
            Err(_) => {
                release_owners(&store, &owned, &config.worker_id).await;
                return Err(SafeError("message_owner_conflict"));
            }
        }
    }

    let stop = CancellationToken::new();
    let signal_stop = stop.clone();
    let signal = tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal_stop.cancel();
    });
    let mut tasks = JoinSet::new();
    for (shard, consumer) in consumers {
        let store = store.clone();
        let pool = pool.clone();
        let generator = generator.clone();
        let client = client.clone();
        let worker_id = config.worker_id.clone();
        let shards = config.shards;
        let stop = stop.clone();
        tasks.spawn(async move {
            run_shard(
                store, pool, generator, client, consumer, shard, shards, worker_id, stop,
            )
            .await
        });
    }
    tracing::info!(
        code = "message_persist_worker_started",
        worker = %config.worker_id,
        shard_start = config.shard_start,
        shard_end = config.shard_end,
        shards = config.shards
    );

    let outcome = tokio::select! {
        _ = stop.cancelled() => Ok(()),
        joined = tasks.join_next() => {
            match joined {
                None => Ok(()),
                Some(Ok(Ok(()))) => {
                    if stop.is_cancelled() {
                        Ok(())
                    } else {
                        stop.cancel();
                        Err(SafeError("message_worker_stopped_unexpectedly"))
                    }
                }
                Some(Ok(Err(error))) => {
                    stop.cancel();
                    Err(error)
                }
                Some(Err(_)) => {
                    stop.cancel();
                    Err(SafeError("message_worker_task_failed"))
                }
            }
        }
    };
    stop.cancel();
    while tasks.join_next().await.is_some() {}
    release_owners(&store, &owned, &config.worker_id).await;
    signal.abort();
    pool.close().await;
    tracing::info!(
        code = "message_persist_worker_stopped",
        worker = %config.worker_id,
        error = match &outcome { Ok(()) => "none", Err(error) => error.0 }
    );
    outcome
}

fn create_id_generator() -> Result<IdGenerator, SafeError> {
    let raw = std::env::var("SYNCWAVE_SNOWFLAKE_INSTANCE_ID")
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("config_missing_snowflake_instance_id"))?;
    let instance =
        parse_instance_id(&raw).map_err(|_| SafeError("config_invalid_snowflake_instance_id"))?;
    IdGenerator::new(IdNamespace::Collaboration, instance)
        .map_err(|_| SafeError("message_persist_id_generator_init_failed"))
}

async fn release_owners(store: &MessageStore, shards: &[u32], worker_id: &str) {
    for shard in shards {
        if let Err(error) = store.release_owner(STAGE, *shard, worker_id).await {
            tracing::warn!(code = "message_owner_release_failed", shard, reason = %error);
        }
    }
}

async fn ensure_owner(store: &MessageStore, shard: u32, worker_id: &str) -> Result<(), SafeError> {
    match store.renew_owner(STAGE, shard, worker_id).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(SafeError("message_owner_lost")),
        Err(_) => Err(SafeError("message_owner_unavailable")),
    }
}

async fn wait_or_stop(stop: &CancellationToken, duration: Duration) -> bool {
    tokio::select! {
        _ = stop.cancelled() => true,
        _ = tokio::time::sleep(duration) => false,
    }
}

async fn nak_message(message: async_nats::jetstream::Message) {
    let _ = message
        .ack_with(AckKind::Nak(Some(Duration::from_secs(1))))
        .await;
}

async fn double_ack(message: async_nats::jetstream::Message, code: &'static str) {
    if message.double_ack().await.is_err() {
        tracing::warn!(code);
    }
}

fn decode_created(
    raw: &[u8],
    subject: &str,
    shard: u32,
    shards: u32,
) -> Result<MessageEnvelope<MessageCreatedData>, &'static str> {
    let envelope: MessageEnvelope<MessageCreatedData> =
        serde_json::from_slice(raw).map_err(|_| "invalid_envelope")?;
    if !supported_message_schema_version(envelope.schema_version) {
        return Err("unsupported_schema");
    }
    if envelope.event_type != EVENT_MESSAGE_CREATED {
        return Err("unexpected_event_type");
    }
    if subject != subject_for(STAGE, shard) {
        return Err("subject_mismatch");
    }
    let data = &envelope.data;
    if shard_for_room(data.room_id, shards) != shard {
        return Err("shard_mismatch");
    }
    if data.message_version != 1 || data.room_seq <= 0 {
        return Err("invalid_message_version");
    }
    if data.room_acl_version <= 0 || data.sender_membership_epoch <= 0 {
        return Err("invalid_acl_version");
    }
    if !valid_client_msg_id(&data.client_msg_id) {
        return Err("invalid_client_msg_id");
    }
    if !valid_request_fingerprint_version(data.request_fingerprint_version) {
        return Err("unsupported_request_fingerprint_version");
    }
    if data.metadata.validate().is_err() {
        return Err("invalid_metadata");
    }
    // Only history/persistent messages belong to the to_persist stage. Reject
    // an event whose Options matrix claims ephemeral delivery even if it was
    // published with the wrong event type.
    if !data.metadata.options.is_history || !data.metadata.options.is_persistent {
        return Err("invalid_metadata");
    }
    if validate_message_content(&data.content_type, &data.content).is_err() {
        return Err("invalid_content");
    }
    let expected = match data.request_fingerprint_version {
        1 => {
            let send = MessageSendMetadata::from_server(&data.metadata, data.client_flags);
            if !send.is_legacy_compatible() {
                return Err("invalid_request_hash");
            }
            request_hash_v1(&data.content_type, &data.content)
        }
        _ => request_hash_v2_from_server(
            &data.content_type,
            &data.content,
            &data.metadata,
            data.client_flags,
        ),
    };
    let provided = hex::decode(&data.request_hash).map_err(|_| "invalid_request_hash")?;
    if provided.as_slice() != expected.as_slice() {
        return Err("invalid_request_hash");
    }
    Ok(envelope)
}

fn same_message(row: &PersistedMessageRow, data: &MessageCreatedData, request_hash: &[u8]) -> bool {
    row.room_id == data.room_id
        && row.room_seq == data.room_seq
        && row.sender_id == data.sender_id
        && row.client_msg_id == data.client_msg_id
        && row.request_hash.as_slice() == request_hash
        && row.content_type == data.content_type
        && row.content == data.content
        && row.version == data.message_version
        && row.request_fingerprint_version == i32::from(data.request_fingerprint_version)
}

async fn classify_unwritten(
    mut tx: Transaction<'_, Postgres>,
    data: &MessageCreatedData,
    request_hash: &[u8],
    last_sequence: i64,
) -> Result<PersistOutcome, SafeError> {
    const MESSAGE_FINGERPRINT_COLUMNS: &str = "room_id, room_seq, sender_id, client_msg_id, request_hash, \
        content_type, content, version, request_fingerprint_version";
    // Check all three independent constraints against the snapshot after the
    // room lock. Each branch keeps its own index and the conflict priority.
    let existing: Option<PersistedMessageRow> = sqlx::query_as(&format!(
        "SELECT * FROM ( \
           SELECT 0 AS match_kind, {MESSAGE_FINGERPRINT_COLUMNS} FROM messages WHERE id = $1 \
           UNION ALL \
           SELECT 1 AS match_kind, {MESSAGE_FINGERPRINT_COLUMNS} FROM messages \
             WHERE room_id = $2 AND sender_id = $3 AND client_msg_id = $4 \
           UNION ALL \
           SELECT 2 AS match_kind, {MESSAGE_FINGERPRINT_COLUMNS} FROM messages \
             WHERE room_id = $2 AND room_seq = $5 \
         ) AS candidates ORDER BY match_kind LIMIT 1",
    ))
    .bind(data.message_id)
    .bind(data.room_id)
    .bind(data.sender_id)
    .bind(&data.client_msg_id)
    .bind(data.room_seq)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    if let Some(row) = existing {
        if row.match_kind == 0 && same_message(&row, data, request_hash) {
            tx.commit()
                .await
                .map_err(|_| SafeError("message_persist_store_unavailable"))?;
            return Ok(PersistOutcome::Duplicate);
        }
        return Ok(PersistOutcome::Conflict(match row.match_kind {
            1 => "client_msg_id_conflict",
            2 => "room_seq_conflict",
            _ => "message_identity_conflict",
        }));
    }

    if data.room_seq > last_sequence.saturating_add(1) {
        return Ok(PersistOutcome::Retry);
    }
    if data.room_seq <= last_sequence {
        return Ok(PersistOutcome::Conflict("room_seq_regression"));
    }
    Err(SafeError("message_persist_store_unavailable"))
}

async fn persist_once(
    pool: &PgPool,
    generator: &IdGenerator,
    data: &MessageCreatedData,
) -> Result<PersistOutcome, SafeError> {
    let request_hash = hex::decode(&data.request_hash)
        .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    let mut tx: Transaction<'_, Postgres> = pool
        .begin()
        .await
        .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    let room: Option<RoomState> =
        sqlx::query_as("SELECT status, last_seq FROM rooms WHERE id = $1 FOR UPDATE")
            .bind(data.room_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    let Some(room) = room else {
        return Ok(PersistOutcome::Conflict("room_missing"));
    };
    if room.last_seq.checked_add(1) != Some(data.room_seq) {
        return classify_unwritten(tx, data, &request_hash, room.last_seq).await;
    }

    let options_json = serde_json::to_value(data.metadata.options)
        .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    let offline_push_info_json = data
        .metadata
        .offline_push_info
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    let at_user_id_list: Vec<i64> = data
        .metadata
        .at_user_id_list
        .iter()
        .map(|id| id.get())
        .collect();

    // The room lock and unique indexes arbitrate normal inserts. Read the
    // existing rows only for replays, gaps and collisions.
    let inserted = sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, \
          content, version, created_at, updated_at, sender_platform, options, \
          at_user_id_list, at_all, attached_info, ex, offline_push_info, \
          client_format_version, request_fingerprint_version) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10, $11, $12, $13, \
                 $14, $15, $16, $17, $18, $19) ON CONFLICT DO NOTHING",
    )
    .bind(data.message_id)
    .bind(data.room_id)
    .bind(data.room_seq)
    .bind(data.sender_id)
    .bind(&data.client_msg_id)
    .bind(&request_hash)
    .bind(&data.content_type)
    .bind(&data.content)
    .bind(data.message_version)
    .bind(data.created_at)
    .bind(&data.metadata.sender_platform)
    .bind(options_json)
    .bind(&at_user_id_list)
    .bind(data.metadata.at_all)
    .bind(&data.metadata.attached_info)
    .bind(&data.metadata.ex)
    .bind(offline_push_info_json)
    .bind(data.metadata.client_format_version)
    .bind(i32::from(data.request_fingerprint_version))
    .execute(&mut *tx)
    .await
    .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    if inserted.rows_affected() == 0 {
        return classify_unwritten(tx, data, &request_hash, room.last_seq).await;
    }

    // The room is already locked. These writes touch separate rows or tables
    // and commit with the message. The change row uses the room update's cursor.
    let room_event = sqlx::query(
        "WITH changed AS ( \
             UPDATE rooms SET last_seq = $2, last_change_seq = last_change_seq + 1, \
               last_activity_at = GREATEST(last_activity_at, $3) \
             WHERE id = $1 RETURNING id, last_change_seq \
         ), search_task AS ( \
             INSERT INTO message_search_tasks (message_id, message_version, operation) \
             VALUES ($4, $5, 'upsert') ON CONFLICT (message_id, message_version, operation) DO NOTHING \
         ), author_read AS ( \
             UPDATE room_members SET last_read_seq = GREATEST(last_read_seq, $2) \
             WHERE room_id = $1 AND user_id = $6 AND membership_epoch = $7 AND left_at IS NULL \
         ) INSERT INTO room_events (room_id, change_seq, event_type, message_id, message_version) \
         SELECT id, last_change_seq, 'message.created', $4, $5 FROM changed",
    )
    .bind(data.room_id)
    .bind(data.room_seq)
    .bind(data.created_at)
    .bind(data.message_id)
    .bind(data.message_version)
    .bind(data.sender_id)
    .bind(data.sender_membership_epoch)
    .execute(&mut *tx)
    .await
    .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    if room_event.rows_affected() != 1 {
        return Err(SafeError("message_persist_store_unavailable"));
    }

    if let Some(file_id) = stored_file_id(&data.content_type, &data.content) {
        let event_type = if room.status == "active" {
            "file.reference.confirmed"
        } else {
            "file.reference.released"
        };
        add_outbox_event(
            &mut tx,
            generator,
            event_type,
            "message",
            data.message_id,
            1,
            file_reference_payload(
                "message",
                data.message_id,
                Some(data.room_id),
                1,
                &[file_id],
            ),
        )
        .await
        .map_err(|_| SafeError("message_persist_outbox_failed"))?;
    }

    tx.commit()
        .await
        .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    Ok(PersistOutcome::Persisted)
}

async fn dead_letter(
    store: &MessageStore,
    js: &jetstream::Context,
    shard: u32,
    worker_id: &str,
    stop: &CancellationToken,
    message: async_nats::jetstream::Message,
    payload: &[u8],
    subject: &str,
    stream_sequence: u64,
    delivered: i64,
    reason: &'static str,
    failure: Option<&MessageFailureContext>,
) -> Result<(), SafeError> {
    let mut failure_recorded = failure.is_none();
    loop {
        if stop.is_cancelled() {
            nak_message(message).await;
            return Ok(());
        }
        ensure_owner(store, shard, worker_id).await?;
        if !failure_recorded {
            if let Some(failure) = failure {
                match store.record_terminal_failure(failure, reason).await {
                    Ok(()) => failure_recorded = true,
                    Err(error) => {
                        tracing::warn!(
                            code = "message_terminal_failure_state_retry",
                            reason = %error,
                            shard,
                            stream_sequence
                        );
                        if wait_or_stop(stop, RETRY_WAIT).await {
                            nak_message(message).await;
                            return Ok(());
                        }
                        continue;
                    }
                }
            }
        }
        if publish_dlq(
            js,
            STAGE,
            shard,
            subject,
            payload,
            reason,
            stream_sequence,
            delivered,
        )
        .await
        .is_ok()
        {
            tracing::warn!(
                code = "message_persist_poison",
                reason,
                shard,
                stream_sequence
            );
            double_ack(message, "message_persist_ack_failed").await;
            return Ok(());
        }
        tracing::warn!(
            code = "message_persist_dlq_failed",
            reason,
            shard,
            stream_sequence
        );
        if wait_or_stop(stop, RETRY_WAIT).await {
            nak_message(message).await;
            return Ok(());
        }
    }
}

async fn handle_message(
    store: &MessageStore,
    js: &jetstream::Context,
    pool: &PgPool,
    generator: &IdGenerator,
    shard: u32,
    shards: u32,
    worker_id: &str,
    stop: &CancellationToken,
    message: async_nats::jetstream::Message,
) -> Result<(), SafeError> {
    let (delivered, stream_sequence) = message
        .info()
        .map(|info| (info.delivered, info.stream_sequence))
        .unwrap_or((1, 0));
    let raw = message.payload.clone();
    let subject = message.subject.to_string();
    let envelope = match decode_created(&raw, &subject, shard, shards) {
        Ok(envelope) => envelope,
        Err(reason) => {
            return dead_letter(
                store,
                js,
                shard,
                worker_id,
                stop,
                message,
                &raw,
                &subject,
                stream_sequence,
                delivered,
                reason,
                None,
            )
            .await;
        }
    };
    let data = envelope.data.clone();
    let failure = MessageFailureContext::new(
        data.message_id,
        data.room_id,
        data.sender_id,
        &data.client_msg_id,
    );
    let idempotency_key =
        MessageStore::idempotency_key(data.room_id, data.sender_id, &data.client_msg_id);

    loop {
        if stop.is_cancelled() {
            nak_message(message).await;
            return Ok(());
        }
        ensure_owner(store, shard, worker_id).await?;
        match persist_once(pool, generator, &data).await {
            Ok(PersistOutcome::Persisted | PersistOutcome::Duplicate) => {
                if let Err(error) = store
                    .cleanup_after_persisted(
                        data.room_id,
                        data.room_seq,
                        data.message_id,
                        &idempotency_key,
                    )
                    .await
                {
                    tracing::warn!(
                        code = "message_persist_cleanup_failed",
                        reason = %error
                    );
                }
                double_ack(message, "message_persist_ack_failed").await;
                return Ok(());
            }
            Ok(PersistOutcome::Retry) => {
                tracing::warn!(
                    code = "message_persist_room_seq_gap",
                    shard,
                    stream_sequence
                );
                if wait_or_stop(stop, RETRY_WAIT).await {
                    nak_message(message).await;
                    return Ok(());
                }
            }
            Ok(PersistOutcome::Conflict(reason)) => {
                return dead_letter(
                    store,
                    js,
                    shard,
                    worker_id,
                    stop,
                    message,
                    &raw,
                    &subject,
                    stream_sequence,
                    delivered,
                    reason,
                    Some(&failure),
                )
                .await;
            }
            Err(_) => {
                tracing::warn!(code = "message_persist_retry", shard, stream_sequence);
                if wait_or_stop(stop, RETRY_WAIT).await {
                    nak_message(message).await;
                    return Ok(());
                }
            }
        }
    }
}

async fn run_shard(
    store: Arc<MessageStore>,
    pool: PgPool,
    generator: Arc<IdGenerator>,
    client: async_nats::Client,
    consumer: PullConsumer,
    shard: u32,
    shards: u32,
    worker_id: String,
    stop: CancellationToken,
) -> Result<(), SafeError> {
    let js = jetstream::new(client);
    let heartbeat = store.config().owner_heartbeat;
    let mut last_renew = Instant::now();
    while !stop.is_cancelled() {
        if last_renew.elapsed() >= heartbeat {
            ensure_owner(&store, shard, &worker_id).await?;
            last_renew = Instant::now();
        }
        let batch = tokio::select! {
            _ = stop.cancelled() => break,
            // Reuse the pull request while keeping the consumer's one unacked message limit.
            result = consumer.batch().max_messages(PULL_BATCH).expires(FETCH_WAIT).messages() => result,
        };
        let mut messages = match batch {
            Ok(messages) => messages,
            Err(_) => {
                tracing::warn!(code = "message_persist_fetch_failed", shard);
                let _ = wait_or_stop(&stop, RETRY_WAIT).await;
                continue;
            }
        };
        let mut received = false;
        while let Some(item) = tokio::select! {
            biased;
            _ = stop.cancelled() => None,
            item = messages.next() => item,
        } {
            received = true;
            if stop.is_cancelled() {
                break;
            }
            match item {
                Ok(message) => {
                    handle_message(
                        &store, &js, &pool, &generator, shard, shards, &worker_id, &stop, message,
                    )
                    .await?;
                }
                Err(_) => {
                    tracing::warn!(code = "message_persist_receive_failed", shard);
                }
            }
        }
        if !received {
            // A pull request should block until its expiry. Guard against a
            // broker/client empty-batch fast path so idle shards cannot busy
            // spin and starve the worker host.
            let _ = wait_or_stop(&stop, Duration::from_millis(50)).await;
        }
    }
    Ok(())
}
