//! `collaboration-msgpersist`: PostgreSQL persistence stage.
//!
//! It consumes `message.created` per room shard and commits the persistent
//! facts in one local transaction: message row, room sequence/activity,
//! room_events, sender read position, durable search-task intent, and
//! notification fan-out and file-reference Outbox. It does not write message
//! delivery Outbox events or make external network calls inside the transaction.

use crate::{
    content::{stored_file_id, validate_message_content},
    message_config::MessageStoreConfig,
    message_metadata::{request_hash_v2_from_server, valid_request_fingerprint_version},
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
use async_nats::jetstream::{
    self,
    consumer::PullConsumer,
    stream::{RawMessageErrorKind, Stream},
    AckKind, Message,
};
use chrono::Utc;
use futures_util::StreamExt;
use serde_json::json;
use sqlx::{PgPool, Postgres, Transaction};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_platform::{
    id::{parse_instance_id, random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::{sync::Semaphore, task::JoinSet};
use tokio_util::sync::CancellationToken;

const STAGE: MessageStage = MessageStage::Persist;
const FETCH_WAIT: Duration = Duration::from_secs(1);
const MAX_PERSIST_BATCH_MESSAGES: usize = 8;
const PULL_MAX_BYTES: usize = 768 * 1024;
const PREFETCH_SLOTS: usize = 16;
const RETRY_WAIT: Duration = Duration::from_secs(1);
const IDLE_WAIT: Duration = Duration::from_millis(50);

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
    event_written: bool,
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
    let js = jetstream::new(client.clone());
    let stream = js
        .get_stream(STREAM_MESSAGE_TO_PERSIST)
        .await
        .map_err(|_| SafeError("message_stream_unavailable"))?;
    let first_subject = subject_for(STAGE, config.shard_start);
    match stream
        .get_first_raw_message_by_subject(&first_subject, 1)
        .await
    {
        Ok(head) if head.subject.as_str() == first_subject => {}
        Err(error) if error.kind() == RawMessageErrorKind::NoMessageFound => {}
        _ => return Err(SafeError("message_persist_head_unavailable")),
    }

    let mut consumers: Vec<(u32, PullConsumer)> = Vec::new();
    for shard in config.shard_start..config.shard_end {
        let consumer = get_consumer(&client, STAGE, shard).await?;
        let broker_config = &consumer.cached_info().config;
        if broker_config.filter_subject != subject_for(STAGE, shard)
            || !(1..=MAX_PERSIST_BATCH_MESSAGES as i64).contains(&broker_config.max_ack_pending)
        {
            return Err(SafeError("message_persist_consumer_invalid"));
        }
        consumers.push((shard, consumer));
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
    let budget = Arc::new(Semaphore::new(PREFETCH_SLOTS));
    let mut tasks = JoinSet::new();
    for (shard, consumer) in consumers {
        let store = store.clone();
        let pool = pool.clone();
        let generator = generator.clone();
        let js = js.clone();
        let stream = stream.clone();
        let budget = budget.clone();
        let worker_id = config.worker_id.clone();
        let shards = config.shards;
        let stop = stop.clone();
        tasks.spawn(async move {
            PersistShard {
                store: &store,
                pool: &pool,
                generator: &generator,
                js: &js,
                stream: &stream,
                shard,
                shards,
                worker_id: &worker_id,
            }
            .run(consumer, &budget, &stop)
            .await
        });
    }
    tracing::info!(
        code = "message_persist_worker_started",
        worker = %config.worker_id,
        shard_start = config.shard_start,
        shard_end = config.shard_end,
        shards = config.shards,
        max_batch_messages = MAX_PERSIST_BATCH_MESSAGES,
        pull_max_bytes = PULL_MAX_BYTES,
        prefetch_slots = PREFETCH_SLOTS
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

async fn nak_message(message: &Message) {
    let _ = message
        .ack_with(AckKind::Nak(Some(Duration::from_secs(1))))
        .await;
}

async fn double_ack(message: &Message) -> bool {
    if message.double_ack().await.is_err() {
        tracing::warn!(code = "message_persist_ack_failed");
        return false;
    }
    true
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
    let expected = request_hash_v2_from_server(
        &data.content_type,
        &data.content,
        &data.metadata,
        data.client_flags,
    );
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
    tx: &mut Transaction<'_, Postgres>,
    data: &MessageCreatedData,
    request_hash: &[u8],
    last_sequence: i64,
) -> Result<PersistOutcome, SafeError> {
    const MESSAGE_FINGERPRINT_COLUMNS: &str =
        "room_id, room_seq, sender_id, client_msg_id, request_hash, \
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
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    if let Some(row) = existing {
        if row.match_kind == 0 && same_message(&row, data, request_hash) {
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

async fn persist_prefix(
    pool: &PgPool,
    generator: &IdGenerator,
    messages: &[MessageCreatedData],
) -> Result<Vec<PersistOutcome>, SafeError> {
    let Some(first) = messages.first() else {
        return Err(SafeError("message_persist_empty_prefix"));
    };
    if messages.len() > MAX_PERSIST_BATCH_MESSAGES
        || messages.iter().any(|data| data.room_id != first.room_id)
    {
        return Err(SafeError("message_persist_invalid_prefix"));
    }
    let mut tx: Transaction<'_, Postgres> = pool
        .begin()
        .await
        .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    let mut outcomes = Vec::with_capacity(messages.len());
    let mut eligible_for_ack = 0;
    for data in messages {
        let outcome = persist_in_transaction(&mut tx, generator, data).await?;
        let processed = matches!(
            outcome,
            PersistOutcome::Persisted | PersistOutcome::Duplicate
        );
        outcomes.push(outcome);
        if !processed {
            break;
        }
        eligible_for_ack += 1;
    }
    if eligible_for_ack > 0 {
        tx.commit()
            .await
            .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    }
    Ok(outcomes)
}

async fn persist_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    generator: &IdGenerator,
    data: &MessageCreatedData,
) -> Result<PersistOutcome, SafeError> {
    let request_hash = hex::decode(&data.request_hash)
        .map_err(|_| SafeError("message_persist_store_unavailable"))?;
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

    let options = data.metadata.options;
    let notification = if options.is_offline_push && options.is_history && options.is_persistent {
        let offline_push = data.metadata.offline_push_info.clone().unwrap_or_default();
        Some((
            generator
                .next()
                .map_err(|_| SafeError("message_persist_outbox_failed"))?,
            random_correlation_id(),
            json!({
                "room_id": data.room_id,
                "room_seq": data.room_seq,
                "sender_id": data.sender_id,
                "room_acl_version": data.room_acl_version,
                "offline_push": {
                    "title": offline_push.title,
                    "desc": offline_push.desc,
                    "ex": offline_push.ex,
                    "ios_push_sound": offline_push.ios_push_sound,
                },
            }),
        ))
    } else {
        None
    };

    // Materialize the locked room before testing the sequence. All write effects
    // follow the returned insert row; a collision remains a read-only path.
    let room = sqlx::query_as::<_, RoomState>(
        r#"WITH locked_room AS MATERIALIZED (
            SELECT status, last_seq FROM rooms WHERE id = $2 FOR UPDATE
        ), inserted AS (
            INSERT INTO messages
                (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type,
                 content, version, created_at, updated_at, sender_platform, options,
                 at_user_id_list, at_all, attached_info, ex, offline_push_info,
                 client_format_version, request_fingerprint_version)
            SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10, $11, $12, $13,
                   $14, $15, $16, $17, $18, $19
            FROM locked_room WHERE last_seq = $3::bigint - 1
            ON CONFLICT DO NOTHING
            RETURNING id, room_id, room_seq, created_at, sender_id, version
        ), changed AS (
            UPDATE rooms AS room
            SET last_seq = msg.room_seq,
                last_change_seq = room.last_change_seq + 1,
                last_activity_at = GREATEST(room.last_activity_at, msg.created_at)
            FROM inserted AS msg WHERE room.id = msg.room_id
            RETURNING room.id, room.last_change_seq, msg.id AS message_id, msg.version
        ), search_task AS (
            INSERT INTO message_search_tasks (message_id, message_version, operation)
            SELECT id, version, 'upsert' FROM inserted
            ON CONFLICT (message_id, message_version, operation) DO NOTHING
        ), author_read AS (
            UPDATE room_members AS member
            SET last_read_seq = GREATEST(member.last_read_seq, msg.room_seq)
            FROM inserted AS msg
            WHERE member.room_id = msg.room_id AND member.user_id = msg.sender_id
                AND member.membership_epoch = $20 AND member.left_at IS NULL
        ), notification_source AS (
            INSERT INTO outbox_events
                (id, event_type, schema_version, aggregate_type, aggregate_id,
                 aggregate_version, trace_id, payload)
            SELECT $21::bigint, $22, $23, 'message', msg.id, 1, $24, $25
            FROM inserted AS msg CROSS JOIN locked_room
            WHERE $21 IS NOT NULL AND locked_room.status = 'active'
        ), room_event AS (
            INSERT INTO room_events (room_id, change_seq, event_type, message_id, message_version)
            SELECT id, last_change_seq, 'message.created', message_id, version FROM changed
            RETURNING message_id
        )
        SELECT status, last_seq, EXISTS (SELECT 1 FROM room_event) AS event_written
        FROM locked_room"#,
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
    .bind(data.sender_membership_epoch)
    .bind(notification.as_ref().map(|row| row.0))
    .bind(crate::outbox::NOTIFICATION_FANOUT_EVENT)
    .bind(crate::OUTBOX_EVENT_SCHEMA_VERSION)
    .bind(notification.as_ref().map(|row| row.1.as_str()))
    .bind(notification.as_ref().map(|row| &row.2))
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| SafeError("message_persist_store_unavailable"))?;
    let Some(room) = room else {
        return Ok(PersistOutcome::Conflict("room_missing"));
    };
    if !room.event_written {
        return classify_unwritten(tx, data, &request_hash, room.last_seq).await;
    }

    if let Some(file_id) = stored_file_id(&data.content_type, &data.content) {
        let event_type = if room.status == "active" {
            "file.reference.confirmed"
        } else {
            "file.reference.released"
        };
        add_outbox_event(
            tx,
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

    Ok(PersistOutcome::Persisted)
}

struct PersistDelivery {
    sequence: u64,
    delivered: i64,
    message: Message,
}

struct PersistShard<'a> {
    store: &'a MessageStore,
    pool: &'a PgPool,
    generator: &'a IdGenerator,
    js: &'a jetstream::Context,
    stream: &'a Stream,
    shard: u32,
    shards: u32,
    worker_id: &'a str,
}

impl PersistShard<'_> {
    async fn renew_owner(&self) -> Result<(), SafeError> {
        ensure_owner(self.store, self.shard, self.worker_id).await
    }

    fn decode(
        &self,
        delivery: &PersistDelivery,
    ) -> Result<MessageEnvelope<MessageCreatedData>, &'static str> {
        decode_created(
            &delivery.message.payload,
            delivery.message.subject.as_str(),
            self.shard,
            self.shards,
        )
    }

    async fn dead_letter(
        &self,
        delivery: &PersistDelivery,
        reason: &'static str,
        failure: Option<&MessageFailureContext>,
    ) -> Result<bool, SafeError> {
        self.renew_owner().await?;
        if let Some(failure) = failure {
            if let Err(error) = self.store.record_terminal_failure(failure, reason).await {
                tracing::warn!(
                    code = "message_terminal_failure_state_retry",
                    reason = %error,
                    shard = self.shard,
                    stream_sequence = delivery.sequence
                );
                nak_message(&delivery.message).await;
                return Ok(false);
            }
        }
        if publish_dlq(
            self.js,
            STAGE,
            self.shard,
            delivery.message.subject.as_str(),
            &delivery.message.payload,
            reason,
            delivery.sequence,
            delivery.delivered,
        )
        .await
        .is_err()
        {
            tracing::warn!(
                code = "message_persist_dlq_failed",
                shard = self.shard,
                reason,
                stream_sequence = delivery.sequence
            );
            self.renew_owner().await?;
            nak_message(&delivery.message).await;
            return Ok(false);
        }
        tracing::warn!(
            code = "message_persist_poison",
            shard = self.shard,
            reason,
            stream_sequence = delivery.sequence
        );
        self.renew_owner().await?;
        Ok(double_ack(&delivery.message).await)
    }

    async fn confirm_persisted(
        &self,
        delivery: &PersistDelivery,
        data: &MessageCreatedData,
    ) -> Result<bool, SafeError> {
        self.renew_owner().await?;
        let idempotency_key =
            MessageStore::idempotency_key(data.room_id, data.sender_id, &data.client_msg_id);
        if let Err(error) = self
            .store
            .cleanup_after_persisted(
                data.room_id,
                data.room_seq,
                data.message_id,
                &idempotency_key,
            )
            .await
        {
            tracing::warn!(code = "message_persist_cleanup_failed", reason = %error);
        }
        self.renew_owner().await?;
        Ok(double_ack(&delivery.message).await)
    }

    async fn handle_batch(
        &self,
        mut pending: VecDeque<PersistDelivery>,
        subject: &str,
        last_confirmed: &mut Option<u64>,
        stop: &CancellationToken,
        samples: &mut Vec<([Duration; 4], usize)>,
    ) -> Result<bool, SafeError> {
        while let Some(head) = pending.pop_front() {
            if stop.is_cancelled() {
                return Ok(false);
            }
            if last_confirmed.is_some_and(|last| head.sequence <= last) {
                continue;
            }
            let is_adjacent =
                last_confirmed.and_then(|sequence| sequence.checked_add(1)) == Some(head.sequence);
            if !is_adjacent {
                let first = self
                    .stream
                    .get_first_raw_message_by_subject(subject, 1)
                    .await;
                if !matches!(first, Ok(ref first) if first.sequence == head.sequence && first.subject.as_str() == subject)
                {
                    *last_confirmed = None;
                    tracing::warn!(
                        code = "message_persist_head_not_ready",
                        shard = self.shard,
                        stream_sequence = head.sequence
                    );
                    return Ok(false);
                }
            }

            let first = match self.decode(&head) {
                Ok(first) => first,
                Err(reason) => {
                    let acked = self.dead_letter(&head, reason, None).await?;
                    *last_confirmed = acked.then_some(head.sequence);
                    if !acked {
                        return Ok(false);
                    }
                    continue;
                }
            };
            let room_id = first.data.room_id;
            let mut next_room_seq = first.data.room_seq.checked_add(1);
            let mut next_stream_seq = head.sequence.checked_add(1);
            let mut deliveries = vec![head];
            let mut inputs = vec![first.data];
            let mut accepted_at = vec![first.occurred_at];
            while let Some(delivery) = pending.front() {
                if Some(delivery.sequence) != next_stream_seq {
                    break;
                }
                let Ok(envelope) = self.decode(delivery) else {
                    break;
                };
                if envelope.data.room_id != room_id || Some(envelope.data.room_seq) != next_room_seq
                {
                    break;
                }
                next_stream_seq = delivery.sequence.checked_add(1);
                next_room_seq = envelope.data.room_seq.checked_add(1);
                deliveries.push(pending.pop_front().expect("peeked delivery"));
                inputs.push(envelope.data);
                accepted_at.push(envelope.occurred_at);
            }

            let started = Instant::now();
            let received_at = Utc::now();
            self.renew_owner().await?;
            let owner_check = started.elapsed();
            let pg_started = Instant::now();
            let outcomes = match persist_prefix(self.pool, self.generator, &inputs).await {
                Ok(outcomes) => outcomes,
                Err(_) => {
                    *last_confirmed = None;
                    tracing::warn!(
                        code = "message_persist_retry",
                        shard = self.shard,
                        stream_sequence = deliveries[0].sequence
                    );
                    self.renew_owner().await?;
                    nak_message(&deliveries[0].message).await;
                    return Ok(false);
                }
            };
            let pg_commit = pg_started.elapsed();
            let batch_size = outcomes.len();
            let mut deliveries = deliveries.into_iter();
            for ((outcome, data), occurred_at) in outcomes.into_iter().zip(inputs).zip(accepted_at)
            {
                if stop.is_cancelled() {
                    return Ok(false);
                }
                let delivery = deliveries
                    .next()
                    .expect("outcomes are a prefix of deliveries");
                let completion_started = Instant::now();
                let acked = match outcome {
                    PersistOutcome::Persisted | PersistOutcome::Duplicate => {
                        self.confirm_persisted(&delivery, &data).await?
                    }
                    PersistOutcome::Retry => {
                        tracing::warn!(
                            code = "message_persist_room_seq_gap",
                            shard = self.shard,
                            stream_sequence = delivery.sequence
                        );
                        self.renew_owner().await?;
                        nak_message(&delivery.message).await;
                        false
                    }
                    PersistOutcome::Conflict(reason) => {
                        let failure = MessageFailureContext::new(
                            data.message_id,
                            data.room_id,
                            data.sender_id,
                            &data.client_msg_id,
                        );
                        self.dead_letter(&delivery, reason, Some(&failure)).await?
                    }
                };
                *last_confirmed = acked.then_some(delivery.sequence);
                if !acked {
                    return Ok(false);
                }
                record_persist_sample(
                    self.shard,
                    samples,
                    [
                        (received_at - occurred_at).to_std().unwrap_or_default(),
                        owner_check,
                        pg_commit,
                        completion_started.elapsed(),
                    ],
                    batch_size,
                );
            }
            for remaining in deliveries.rev() {
                pending.push_front(remaining);
            }
        }
        Ok(true)
    }

    async fn run(
        &self,
        consumer: PullConsumer,
        budget: &Semaphore,
        stop: &CancellationToken,
    ) -> Result<(), SafeError> {
        let subject = subject_for(STAGE, self.shard);
        let mut samples = Vec::new();
        let mut last_confirmed = None;
        let mut last_renew = Instant::now();
        let heartbeat = self.store.config().owner_heartbeat;
        let mut idle = true;
        while !stop.is_cancelled() {
            if last_renew.elapsed() >= heartbeat {
                self.renew_owner().await?;
                last_renew = Instant::now();
            }
            let Ok(permit) = budget.try_acquire() else {
                if wait_or_stop(stop, IDLE_WAIT).await {
                    break;
                }
                continue;
            };
            let batch = tokio::select! {
                _ = stop.cancelled() => break,
                result = async {
                    if idle {
                        consumer.batch().max_messages(1).max_bytes(PULL_MAX_BYTES).expires(FETCH_WAIT).messages().await
                    } else {
                        consumer.fetch().max_messages(MAX_PERSIST_BATCH_MESSAGES).max_bytes(PULL_MAX_BYTES).expires(FETCH_WAIT).messages().await
                    }
                } => result,
            };
            let mut messages = match batch {
                Ok(messages) => messages,
                Err(_) => {
                    tracing::warn!(code = "message_persist_fetch_failed", shard = self.shard);
                    last_confirmed = None;
                    drop(permit);
                    let _ = wait_or_stop(stop, RETRY_WAIT).await;
                    continue;
                }
            };

            let mut pending = Vec::with_capacity(MAX_PERSIST_BATCH_MESSAGES);
            let mut bytes = 0usize;
            let mut malformed = false;
            let mut interrupted = false;
            while let Some(item) = tokio::select! {
                biased;
                _ = stop.cancelled() => None,
                item = messages.next() => item,
            } {
                let Ok(message) = item else {
                    interrupted = true;
                    break;
                };
                let Ok(info) = message.info() else {
                    malformed = true;
                    break;
                };
                bytes = bytes.saturating_add(message.payload.len());
                if bytes > PULL_MAX_BYTES
                    || pending.len() == MAX_PERSIST_BATCH_MESSAGES
                    || info.stream_sequence == 0
                {
                    malformed = true;
                    break;
                }
                pending.push(PersistDelivery {
                    sequence: info.stream_sequence,
                    delivered: info.delivered,
                    message,
                });
            }
            drop(messages);
            if stop.is_cancelled() {
                break;
            }
            if malformed || interrupted {
                last_confirmed = None;
                if malformed || pending.is_empty() {
                    tracing::warn!(code = "message_persist_receive_failed", shard = self.shard);
                    drop(pending);
                    drop(permit);
                    let _ = wait_or_stop(stop, RETRY_WAIT).await;
                    continue;
                }
                // A pull can end after delivering a valid prefix when the
                // next event won't fit. Keep that prefix and recheck the
                // broker head before committing or acknowledging anything.
                tracing::debug!(code = "message_persist_pull_ended_after_deliveries", shard = self.shard, deliveries = pending.len());
            }
            if pending.is_empty() {
                drop(permit);
                if idle {
                    let _ = wait_or_stop(stop, IDLE_WAIT).await;
                }
                idle = true;
                continue;
            }
            idle = false;
            pending.sort_unstable_by_key(|delivery| delivery.sequence);
            pending.dedup_by_key(|delivery| delivery.sequence);
            let advanced = self
                .handle_batch(
                    pending.into(),
                    &subject,
                    &mut last_confirmed,
                    stop,
                    &mut samples,
                )
                .await?;
            drop(permit);
            if !advanced {
                let _ = wait_or_stop(stop, RETRY_WAIT).await;
            }
        }
        Ok(())
    }
}

fn record_persist_sample(
    shard: u32,
    samples: &mut Vec<([Duration; 4], usize)>,
    timing: [Duration; 4],
    batch_size: usize,
) {
    const BATCH: usize = 128;
    samples.push((timing, batch_size));
    if samples.len() < BATCH {
        return;
    }
    let p99 = |field: usize| {
        let mut values: Vec<_> = samples
            .iter()
            .map(|(sample, _)| sample[field].as_micros())
            .collect();
        let (_, result, _) = values.select_nth_unstable((BATCH * 99).div_ceil(100) - 1);
        u64::try_from(*result).unwrap_or(u64::MAX)
    };
    tracing::info!(
        code = "message_persist_stage_timings",
        shard,
        samples = BATCH,
        batched_messages = samples.iter().filter(|(_, size)| *size > 1).count(),
        max_batch_messages = samples
            .iter()
            .map(|(_, size)| *size)
            .max()
            .unwrap_or_default(),
        accepted_age_p99_us = p99(0),
        owner_check_p99_us = p99(1),
        pg_commit_p99_us = p99(2),
        cleanup_and_ack_p99_us = p99(3),
    );
    samples.clear();
}

#[cfg(all(test, feature = "integration"))]
mod prefix_tests {
    use super::*;
    use crate::message_metadata::MessageMetadata;
    use async_nats::jetstream::{
        consumer::{pull, AckPolicy},
        stream::{Config, DiscardPolicy, RetentionPolicy, StorageType},
    };
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

    async fn fixture_pool() -> PgPool {
        let postgres: PgConnectOptions = std::env::var("SYNCWAVE_TEST_ORDERED_PERSIST_PG_URL")
            .expect("configure the PostgreSQL fixture")
            .parse()
            .expect("valid PostgreSQL settings");
        assert_eq!(postgres.get_host(), "127.0.0.1");
        assert_eq!(postgres.get_port(), 38132);
        assert_eq!(postgres.get_database(), Some("syncwave_collaboration"));
        PgPoolOptions::new()
            .max_connections(2)
            .connect_with(postgres)
            .await
            .unwrap()
    }

    async fn seed_room(pool: &PgPool, room_id: SnowflakeId, sender_id: SnowflakeId) {
        sqlx::query("INSERT INTO rooms (id, type, name, created_by) VALUES ($1, 'group', 'Ordered prefix fixture', $2)")
            .bind(room_id)
            .bind(sender_id)
            .execute(pool)
            .await
            .unwrap();
    }

    fn fixture_message(
        generator: &IdGenerator,
        room_id: SnowflakeId,
        sender_id: SnowflakeId,
        room_seq: i64,
    ) -> MessageCreatedData {
        let metadata = MessageMetadata::default();
        let content = format!("ordered prefix fixture {room_seq}");
        MessageCreatedData {
            message_id: generator.next().unwrap(),
            room_id,
            room_seq,
            sender_id,
            client_msg_id: random_correlation_id(),
            request_hash: hex::encode(request_hash_v2_from_server(
                "text/plain",
                &content,
                &metadata,
                Default::default(),
            )),
            content_type: "text/plain".to_owned(),
            content,
            message_version: 1,
            created_at: Utc::now(),
            room_acl_version: 1,
            sender_membership_epoch: 1,
            request_fingerprint_version: 2,
            client_flags: Default::default(),
            metadata,
        }
    }

    #[tokio::test]
    #[ignore = "requires the isolated Windows PostgreSQL fixture"]
    async fn ordered_prefix_preserves_writes_and_rolls_back_sql_failure() {
        let pool = fixture_pool().await;
        let generator = IdGenerator::new(IdNamespace::Test, 6410).unwrap();
        let room_id = generator.next().unwrap();
        let sender_id = generator.next().unwrap();
        seed_room(&pool, room_id, sender_id).await;
        let new_message = |room_seq| fixture_message(&generator, room_id, sender_id, room_seq);

        let first = new_message(1);
        let second = new_message(2);
        let outcomes = persist_prefix(
            &pool,
            &generator,
            &[
                first.clone(),
                second.clone(),
                new_message(4),
                new_message(5),
            ],
        )
        .await
        .unwrap();
        assert!(matches!(
            outcomes.as_slice(),
            [
                PersistOutcome::Persisted,
                PersistOutcome::Persisted,
                PersistOutcome::Retry
            ]
        ));
        let duplicates = persist_prefix(&pool, &generator, &[first, second])
            .await
            .unwrap();
        assert!(matches!(
            duplicates.as_slice(),
            [PersistOutcome::Duplicate, PersistOutcome::Duplicate]
        ));
        let third = new_message(3);
        let mut rejected = new_message(4);
        rejected.metadata.client_format_version = -1;
        assert!(persist_prefix(&pool, &generator, &[third, rejected])
            .await
            .is_err());
        let observed: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT last_seq, last_change_seq,
                (SELECT count(*) FROM messages WHERE room_id = $1),
                (SELECT count(*) FROM room_events WHERE room_id = $1),
                (SELECT count(*) FROM outbox_events
                 WHERE event_type = $2 AND (payload->>'room_id')::bigint = $1)
             FROM rooms WHERE id = $1",
        )
        .bind(room_id)
        .bind(crate::outbox::NOTIFICATION_FANOUT_EVENT)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(observed, (2, 2, 2, 2, 2));
    }

    async fn fixture_consumer(
        shard: u32,
        ack_wait: Duration,
        dlq_max_bytes: i64,
    ) -> (jetstream::Context, jetstream::Context, String, PullConsumer) {
        let nats_url = std::env::var("SYNCWAVE_NATS_URL").unwrap();
        assert_eq!(nats_url, "nats://127.0.0.1:39229");
        let connect = |user: &str, password_env: &str| {
            let options = async_nats::ConnectOptions::new()
                .user_and_password(user.to_owned(), std::env::var(password_env).unwrap());
            options.connect(nats_url.clone())
        };
        let setup = jetstream::new(connect("setup", "NATS_SETUP_PASSWORD").await.unwrap());
        let observer = jetstream::new(connect("fixture", "NATS_FIXTURE_PASSWORD").await.unwrap());
        let source = jetstream::new(
            connect("message-seq", "SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD")
                .await
                .unwrap(),
        );
        let subject = subject_for(STAGE, shard);
        let stream = setup
            .create_stream(Config {
                name: STREAM_MESSAGE_TO_PERSIST.into(),
                subjects: vec![subject.clone()],
                storage: StorageType::File,
                retention: RetentionPolicy::WorkQueue,
                discard: DiscardPolicy::New,
                max_message_size: 512 * 1024,
                ..Default::default()
            })
            .await
            .unwrap();
        setup
            .create_stream(Config {
                name: STREAM_MESSAGE_DLQ.into(),
                subjects: vec![format!("events.message.dlq.persist.{shard}")],
                storage: StorageType::File,
                retention: RetentionPolicy::WorkQueue,
                discard: DiscardPolicy::New,
                max_bytes: dlq_max_bytes,
                max_message_size: 768 * 1024,
                ..Default::default()
            })
            .await
            .unwrap();
        let durable = crate::message_pipeline::consumer_for(STAGE, shard);
        stream
            .create_consumer(pull::Config {
                durable_name: Some(durable.clone()),
                filter_subject: subject.clone(),
                ack_policy: AckPolicy::Explicit,
                ack_wait,
                max_ack_pending: MAX_PERSIST_BATCH_MESSAGES as i64,
                ..Default::default()
            })
            .await
            .unwrap();
        let consumer = observer
            .get_stream(STREAM_MESSAGE_TO_PERSIST)
            .await
            .unwrap()
            .get_consumer::<pull::Config>(&durable)
            .await
            .unwrap();
        (observer, source, subject, consumer)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a new native broker on 39229 and the isolated Windows database and Redis"]
    async fn worker_rebuilds_shard_head_and_batches_consecutive_rows() {
        const SHARDS: u32 = 18;
        const SHARD: u32 = 16;
        const ACK_WAIT: Duration = Duration::from_secs(6);
        let (_, source, subject, mut consumer) = fixture_consumer(SHARD, ACK_WAIT, -1).await;

        let pool = fixture_pool().await;
        let generator = IdGenerator::new(IdNamespace::Test, 6411).unwrap();
        let sender = generator.next().unwrap();
        let next_room = || loop {
            let room = generator.next().unwrap();
            if shard_for_room(room, SHARDS) == SHARD {
                break room;
            }
        };
        let room_a = next_room();
        let room_b = next_room();
        for room in [room_a, room_b] {
            seed_room(&pool, room, sender).await;
        }
        let inputs = [(room_a, 1), (room_b, 1)]
            .into_iter()
            .chain((2..=10).map(|seq| (room_a, seq)));
        for (room, sequence) in inputs {
            let data = fixture_message(&generator, room, sender, sequence);
            let id = data.message_id.to_string();
            let envelope = MessageEnvelope {
                event_id: generator.next().unwrap(),
                event_type: EVENT_MESSAGE_CREATED.to_owned(),
                schema_version: crate::message_pipeline::MESSAGE_SCHEMA_VERSION,
                trace_id: random_correlation_id(),
                occurred_at: Utc::now(),
                data,
            };
            crate::message_worker::publish_durable(
                &source,
                &subject,
                &id,
                &serde_json::to_vec(&envelope).unwrap(),
            )
            .await
            .unwrap();
        }
        let mut old_pull = consumer.fetch().max_messages(1).messages().await.unwrap();
        let old = old_pull.next().await.unwrap().unwrap();
        assert_eq!(old.info().unwrap().stream_sequence, 1);
        drop(old_pull);
        let held_since = Instant::now();
        let worker = tokio::spawn(run());
        let store =
            MessageStore::from_env("collaboration", MessageStoreConfig::from_env().unwrap())
                .unwrap();
        let owner = std::env::var("SYNCWAVE_MESSAGE_WORKER_ID").unwrap();

        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                assert!(!worker.is_finished(), "worker exited before the takeover");
                let info = consumer.info().await.unwrap();
                if info.delivered.stream_sequence > 1 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .expect("worker to see later deliveries while the old head is held");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(held_since.elapsed() < ACK_WAIT);
        let premature: i64 = sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
            .bind(room_b)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(premature, 0);
        drop(old);

        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                assert!(!worker.is_finished(), "worker exited before draining");
                let info = consumer.info().await.unwrap();
                if info.ack_floor.stream_sequence == 11
                    && info.num_ack_pending == 0
                    && info.num_pending == 0
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("all real inputs confirmed in order");
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT room_seq, xmin::text FROM messages WHERE room_id = $1 ORDER BY room_seq",
        )
        .bind(room_a)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            rows.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(),
            (1..=10).collect::<Vec<_>>()
        );
        assert!(
            rows.windows(2).any(|pair| pair[0].1 == pair[1].1),
            "consecutive messages must share an actual PostgreSQL transaction"
        );
        let other: Vec<String> =
            sqlx::query_scalar("SELECT xmin::text FROM messages WHERE room_id = $1")
                .bind(room_b)
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(other.len(), 1);
        assert!(
            !rows.iter().any(|(_, tx)| tx == &other[0]),
            "transactions must stay within one room"
        );
        worker.abort();
        assert!(worker.await.unwrap_err().is_cancelled());
        assert!(store.release_owner(STAGE, SHARD, &owner).await.unwrap());
        println!("held_head_rebuilt=1 ordered_rows=11 observed_same_room_batch=true room_transactions_disjoint=true");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a new native broker on 39229 and the isolated Windows database and Redis"]
    async fn worker_persists_delivered_prefix_when_next_message_exceeds_pull_bytes() {
        const SHARDS: u32 = 18;
        const SHARD: u32 = 16;
        const MESSAGE_COUNT: i64 = 5;
        let (_, source, subject, mut consumer) =
            fixture_consumer(SHARD, Duration::from_secs(20), -1).await;

        let pool = fixture_pool().await;
        let generator = IdGenerator::new(IdNamespace::Test, 6414).unwrap();
        let sender = generator.next().unwrap();
        let room = loop {
            let room = generator.next().unwrap();
            if shard_for_room(room, SHARDS) == SHARD {
                break room;
            }
        };
        seed_room(&pool, room, sender).await;
        for sequence in 1..=MESSAGE_COUNT {
            let mut data = fixture_message(&generator, room, sender, sequence);
            data.content = "\u{1}".repeat(64 * 1024);
            data.request_hash = hex::encode(request_hash_v2_from_server(
                &data.content_type,
                &data.content,
                &data.metadata,
                data.client_flags,
            ));
            let id = data.message_id.to_string();
            let raw = serde_json::to_vec(&MessageEnvelope {
                event_id: generator.next().unwrap(),
                event_type: EVENT_MESSAGE_CREATED.to_owned(),
                schema_version: crate::message_pipeline::MESSAGE_SCHEMA_VERSION,
                trace_id: random_correlation_id(),
                occurred_at: Utc::now(),
                data,
            })
            .unwrap();
            assert!(raw.len() > PULL_MAX_BYTES / 2 && raw.len() <= 512 * 1024);
            crate::message_worker::publish_durable(&source, &subject, &id, &raw)
                .await
                .unwrap();
        }

        let worker = tokio::spawn(run());
        let drained = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                assert!(!worker.is_finished(), "worker exited before draining");
                let info = consumer.info().await.unwrap();
                if info.ack_floor.stream_sequence == MESSAGE_COUNT as u64
                    && info.num_ack_pending == 0
                    && info.num_pending == 0
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        worker.abort();
        assert!(worker.await.unwrap_err().is_cancelled());
        let store =
            MessageStore::from_env("collaboration", MessageStoreConfig::from_env().unwrap())
                .unwrap();
        let owner = std::env::var("SYNCWAVE_MESSAGE_WORKER_ID").unwrap();
        assert!(store.release_owner(STAGE, SHARD, &owner).await.unwrap());

        let rows: Vec<i64> =
            sqlx::query_scalar("SELECT room_seq FROM messages WHERE room_id = $1 ORDER BY room_seq")
                .bind(room)
                .fetch_all(&pool)
                .await
                .unwrap();
        let info = consumer.info().await.unwrap();
        println!(
            "persisted={rows:?} delivered={} ack_floor={} pending={} ack_pending={}",
            info.delivered.stream_sequence,
            info.ack_floor.stream_sequence,
            info.num_pending,
            info.num_ack_pending
        );
        drained.expect("legal pull prefixes must commit before the broker's ACK wait");
        assert_eq!(rows, (1..=MESSAGE_COUNT).collect::<Vec<_>>());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a new native broker on 39229 and the isolated Windows database and Redis"]
    async fn worker_retains_large_poison_input_while_dlq_is_full() {
        const SHARDS: u32 = 18;
        const SHARD: u32 = 16;
        let (observer, source, subject, mut consumer) =
            fixture_consumer(SHARD, Duration::from_secs(5), 768 * 1024).await;
        let pool = fixture_pool().await;
        let generator = IdGenerator::new(IdNamespace::Test, 6416).unwrap();
        let sender = generator.next().unwrap();
        let room = loop {
            let candidate = generator.next().unwrap();
            if shard_for_room(candidate, SHARDS) == SHARD {
                break candidate;
            }
        };
        seed_room(&pool, room, sender).await;

        let schema_version = crate::message_pipeline::MESSAGE_SCHEMA_VERSION;
        let mut poison_payloads = Vec::new();
        for version in [schema_version + 1, schema_version + 1, schema_version] {
            let mut data = fixture_message(&generator, room, sender, 1);
            if version != schema_version {
                data.content = "\u{1}".repeat(64 * 1024);
            }
            let envelope = MessageEnvelope {
                event_id: generator.next().unwrap(),
                event_type: EVENT_MESSAGE_CREATED.to_owned(),
                schema_version: version,
                trace_id: random_correlation_id(),
                occurred_at: Utc::now(),
                data,
            };
            let raw = serde_json::to_vec(&envelope).unwrap();
            crate::message_worker::publish_durable(
                &source,
                &subject,
                &envelope.event_id.to_string(),
                &raw,
            )
            .await
            .unwrap();
            if version != schema_version {
                poison_payloads.push(raw);
            }
        }

        let dlq = observer.get_stream(STREAM_MESSAGE_DLQ).await.unwrap();
        let worker = tokio::spawn(run());
        let outcome = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                assert!(!worker.is_finished());
                let info = consumer.info().await.unwrap();
                if info.ack_floor.stream_sequence == 1 && info.num_redelivered > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let before: i64 =
                sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
                    .bind(room)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(
                before, 0,
                "a later valid input must wait behind the undeliverable DLQ record"
            );

            let reader = dlq.create_consumer(pull::Config::default()).await.unwrap();
            let mut records = reader
                .batch()
                .max_messages(2)
                .expires(Duration::from_secs(10))
                .messages()
                .await
                .unwrap();
            for (index, expected) in poison_payloads.iter().enumerate() {
                let record = records.next().await.unwrap().unwrap();
                let body: serde_json::Value = serde_json::from_slice(&record.payload).unwrap();
                assert_eq!(body["stream_sequence"], (index + 1) as u64);
                assert_eq!(body["reason"], "unsupported_schema");
                assert_eq!(
                    STANDARD
                        .decode(body["payload_base64"].as_str().unwrap())
                        .unwrap(),
                    *expected
                );
                record.double_ack().await.unwrap();
            }
            loop {
                assert!(!worker.is_finished());
                let info = consumer.info().await.unwrap();
                if info.ack_floor.stream_sequence == 3
                    && info.num_ack_pending == 0
                    && info.num_pending == 0
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await;

        worker.abort();
        assert!(worker.await.unwrap_err().is_cancelled());
        let store =
            MessageStore::from_env("collaboration", MessageStoreConfig::from_env().unwrap())
                .unwrap();
        let owner = std::env::var("SYNCWAVE_MESSAGE_WORKER_ID").unwrap();
        assert!(store.release_owner(STAGE, SHARD, &owner).await.unwrap());
        outcome.expect("a real DLQ drain must unblock the retained prefix");
        let rows: Vec<i64> = sqlx::query_scalar("SELECT room_seq FROM messages WHERE room_id = $1")
            .bind(room)
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(rows, [1]);
        println!(
            "large_dlq_records=2 input_confirmed=3 no_early_commit=true room_sequences={rows:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a new native broker on 39229 and the isolated Windows database and Redis"]
    async fn worker_replays_a_repaired_dead_letter_without_duplicate_writes() {
        const SHARDS: u32 = 18;
        const SHARD: u32 = 16;
        let (observer, source, subject, mut consumer) =
            fixture_consumer(SHARD, Duration::from_secs(5), -1).await;
        let pool = fixture_pool().await;
        let generator = IdGenerator::new(IdNamespace::Test, 6417).unwrap();
        let sender = generator.next().unwrap();
        let room = loop {
            let candidate = generator.next().unwrap();
            if shard_for_room(candidate, SHARDS) == SHARD {
                break candidate;
            }
        };
        seed_room(&pool, room, sender).await;
        let original = fixture_message(&generator, room, sender, 1);
        let mut envelope = MessageEnvelope {
            event_id: generator.next().unwrap(),
            event_type: EVENT_MESSAGE_CREATED.to_owned(),
            schema_version: crate::message_pipeline::MESSAGE_SCHEMA_VERSION,
            trace_id: random_correlation_id(),
            occurred_at: Utc::now(),
            data: original.clone(),
        };
        let expected = serde_json::to_vec(&envelope).unwrap();
        envelope.schema_version += 1;
        let poison = serde_json::to_vec(&envelope).unwrap();
        crate::message_worker::publish_durable(
            &source,
            &subject,
            &envelope.event_id.to_string(),
            &poison,
        )
        .await
        .unwrap();

        let mut dlq = observer.get_stream(STREAM_MESSAGE_DLQ).await.unwrap();
        let mut input = observer
            .get_stream(STREAM_MESSAGE_TO_PERSIST)
            .await
            .unwrap();
        let worker = tokio::spawn(run());
        let outcome = tokio::time::timeout(Duration::from_secs(20), async {
            let reader = dlq.create_consumer(pull::Config::default()).await.unwrap();
            let mut records = reader
                .batch()
                .max_messages(1)
                .expires(Duration::from_secs(8))
                .messages()
                .await
                .unwrap();
            let record = records.next().await.unwrap().unwrap();
            let dead: serde_json::Value = serde_json::from_slice(&record.payload).unwrap();
            assert_eq!(dead["stage"], "persist");
            assert_eq!(dead["shard"], SHARD);
            assert_eq!(dead["subject"], subject);
            assert_eq!(dead["stream_sequence"], 1);
            assert_eq!(dead["reason"], "unsupported_schema");
            let retained = STANDARD
                .decode(dead["payload_base64"].as_str().unwrap())
                .unwrap();
            assert_eq!(retained, poison);
            let before: i64 = sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
                .bind(room)
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(before, 0);

            // The fixture proves the exact original bytes for this injected version fault.
            let mut repaired: MessageEnvelope<MessageCreatedData> =
                serde_json::from_slice(&retained).unwrap();
            repaired.schema_version = crate::message_pipeline::MESSAGE_SCHEMA_VERSION;
            let replay = serde_json::to_vec(&repaired).unwrap();
            assert_eq!(replay, expected);
            let replay_id = format!("replay-persist-{}", repaired.event_id);
            for _ in 0..2 {
                crate::message_worker::publish_durable(&source, &subject, &replay_id, &replay)
                    .await
                    .unwrap();
            }
            assert_eq!(input.info().await.unwrap().state.last_sequence, 2);

            // Force another delivery of the same logical event without broker deduplication.
            let beyond_dedup = format!("{replay_id}-duplicate-fixture");
            crate::message_worker::publish_durable(&source, &subject, &beyond_dedup, &replay)
                .await
                .unwrap();
            loop {
                assert!(!worker.is_finished());
                let info = consumer.info().await.unwrap();
                if info.ack_floor.stream_sequence == 3
                    && info.num_ack_pending == 0
                    && info.num_pending == 0
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let rows: Vec<(SnowflakeId, String, String, i64)> = sqlx::query_as(
                "SELECT id, client_msg_id, content, room_seq FROM messages WHERE room_id = $1",
            )
            .bind(room)
            .fetch_all(&pool)
            .await
            .unwrap();
            assert_eq!(
                rows,
                [(
                    original.message_id,
                    original.client_msg_id,
                    original.content,
                    1
                )]
            );
            let effects: (i64, i64, i64, i64, i64) = sqlx::query_as(
                "SELECT last_seq, last_change_seq,
                    (SELECT count(*) FROM room_events WHERE room_id = $1),
                    (SELECT count(*) FROM message_search_tasks WHERE message_id = $2),
                    (SELECT count(*) FROM outbox_events
                     WHERE event_type = $3 AND (payload->>'room_id')::bigint = $1)
                 FROM rooms WHERE id = $1",
            )
            .bind(room)
            .bind(original.message_id)
            .bind(crate::outbox::NOTIFICATION_FANOUT_EVENT)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(effects, (1, 1, 1, 1, 1));
            assert_eq!(dlq.info().await.unwrap().state.messages, 1);
            record.double_ack().await.unwrap();
            assert_eq!(dlq.info().await.unwrap().state.messages, 0);
        })
        .await;

        worker.abort();
        assert!(worker.await.unwrap_err().is_cancelled());
        let store =
            MessageStore::from_env("collaboration", MessageStoreConfig::from_env().unwrap())
                .unwrap();
        let owner = std::env::var("SYNCWAVE_MESSAGE_WORKER_ID").unwrap();
        assert!(store.release_owner(STAGE, SHARD, &owner).await.unwrap());
        outcome.expect("a retained and verified event must replay to exactly one durable message");
        println!(
            "replay_retained_source=1 broker_deduplicated=1 duplicate_delivered=1 durable_once=true input_confirmed=3"
        );
    }
}
