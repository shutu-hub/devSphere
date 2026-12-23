//! `collaboration-msgtransfer`: the Redis sequence/toPush/toPersist stage.
//!
//! It consumes `message.accepted` per shard. Options decide the destination:
//! historical/persistent messages allocate or reuse a Redis room sequence,
//! write the short-lived room cache, then publish `message.created` to toPush
//! first and toPersist second. Online-only/ephemeral messages do not allocate
//! a sequence, cache, or persist; they publish `message.ephemeral` to toPush
//! only and clean up their accepted read-through marker. The input is
//! acknowledged only after the required PubAck(s) and cleanup. Valid messages
//! are held and retried rather than NAKed while a later message from the same
//! shard could be consumed; this preserves strict per-room sequence order.

use crate::{
    content::validate_message_content,
    message_config::MessageStoreConfig,
    message_metadata::{request_hash_v2_from_server, valid_request_fingerprint_version},
    message_options::MessageDisposition,
    message_pipeline::{
        shard_for_room, subject_for, supported_message_schema_version, MessageAcceptedData,
        MessageCreatedData, MessageEnvelope, MessageEphemeralData, MessageStage,
        EVENT_MESSAGE_ACCEPTED, EVENT_MESSAGE_EPHEMERAL, MESSAGE_SCHEMA_VERSION,
        STREAM_MESSAGE_DLQ, STREAM_MESSAGE_TO_PERSIST, STREAM_MESSAGE_TO_PUSH,
        STREAM_MESSAGE_TO_REDIS,
    },
    message_store::{CachedMessage, MessageFailureContext, MessageStore, MessageStoreError},
    message_worker::{
        connect_nats, connect_runtime_postgres, ensure_streams, get_consumer, publish_dlq,
        publish_durable, required_streams, MessageWorkerConfig,
    },
    service::valid_client_msg_id,
};
use async_nats::jetstream::{
    self,
    consumer::{AckPolicy, PullConsumer},
    AckKind,
};
use chrono::Utc;
use futures_util::StreamExt;
use sqlx::PgPool;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_platform::{id::SnowflakeId, SafeError};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const STAGE: MessageStage = MessageStage::Seq;
const FETCH_WAIT: Duration = Duration::from_secs(1);
const PULL_BATCH: usize = 16;
const RETRY_WAIT: Duration = Duration::from_secs(1);
const TIMING_BATCH: usize = 128;

#[derive(Default)]
struct SeqState {
    samples: Vec<SeqSample>,
    last_position: Option<(SnowflakeId, i64)>,
}

struct SeqSample {
    queue: Duration,
    redis: Duration,
    push: Duration,
    persist: Duration,
    publish_owner_check: Duration,
    push_puback: Duration,
    persist_puback: Duration,
    ack: Duration,
    prepared_together: bool,
}

impl SeqState {
    fn push(&mut self, shard: u32, sample: SeqSample) {
        self.samples.push(sample);
        if self.samples.len() < TIMING_BATCH {
            return;
        }
        let percentile = |read: fn(&SeqSample) -> Duration| {
            let mut us: Vec<_> = self
                .samples
                .iter()
                .map(|sample| read(sample).as_micros())
                .collect();
            let index = (us.len() * 99).div_ceil(100) - 1;
            let (_, value, _) = us.select_nth_unstable(index);
            u64::try_from(*value).unwrap_or(u64::MAX)
        };
        tracing::info!(
            code = "message_seq_stage_timings",
            shard,
            samples = self.samples.len(),
            prepared_together = self
                .samples
                .iter()
                .filter(|sample| sample.prepared_together)
                .count(),
            queue_p99_us = percentile(|sample| sample.queue),
            prepare_and_cache_p99_us = percentile(|sample| sample.redis),
            to_push_p99_us = percentile(|sample| sample.push),
            to_persist_p99_us = percentile(|sample| sample.persist),
            publish_owner_check_p99_us = percentile(|sample| sample.publish_owner_check),
            push_puback_p99_us = percentile(|sample| sample.push_puback),
            persist_puback_p99_us = percentile(|sample| sample.persist_puback),
            ack_p99_us = percentile(|sample| sample.ack),
        );
        self.samples.clear();
    }
}

enum PersistedState {
    Absent,
    Persisted,
    Conflict,
}

#[derive(sqlx::FromRow)]
struct PersistedMessageRow {
    room_id: SnowflakeId,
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
        "collaboration-msgtransfer",
        "SYNCWAVE_MESSAGE_SEQ_NATS_USER",
        "SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD",
        "message-seq",
    )?;
    let store = Arc::new(MessageStore::from_env(
        "collaboration",
        MessageStoreConfig::from_env()?,
    )?);
    store
        .ping()
        .await
        .map_err(|_| SafeError("message_redis_unavailable"))?;
    // The sequence worker only reads PostgreSQL on an input redelivery whose
    // prepare state may already have been cleaned after persistence. Keeping
    // the first-delivery hot path Redis/NATS-only preserves the pipeline
    // latency and dependency shape.
    let pool = connect_runtime_postgres().await?;
    let client = connect_nats(&config).await?;
    ensure_streams(
        &client,
        &required_streams(
            STAGE,
            &[
                STREAM_MESSAGE_TO_PUSH,
                STREAM_MESSAGE_TO_PERSIST,
                STREAM_MESSAGE_TO_REDIS,
                STREAM_MESSAGE_DLQ,
            ],
        ),
    )
    .await?;

    let mut consumers: Vec<(u32, PullConsumer)> = Vec::new();
    for shard in config.shard_start..config.shard_end {
        let consumer = get_consumer(&client, STAGE, shard).await?;
        let settings = &consumer.cached_info().config;
        if settings.ack_policy != AckPolicy::Explicit || settings.max_ack_pending != 1 {
            return Err(SafeError("message_seq_consumer_order_invalid"));
        }
        consumers.push((shard, consumer));
        // Fail startup if a fanout target consumer is missing. Publishing
        // into a stream with no durable target would strand valid accepted
        // messages and hide deployment errors.
        let _ = get_consumer(&client, MessageStage::Push, shard).await?;
        let _ = get_consumer(&client, MessageStage::Persist, shard).await?;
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
        let client = client.clone();
        let worker_id = config.worker_id.clone();
        let shards = config.shards;
        let stop = stop.clone();
        tasks.spawn(async move {
            run_shard(
                store, pool, client, consumer, shard, shards, worker_id, stop,
            )
            .await
        });
    }
    tracing::info!(
        code = "message_seq_worker_started",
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
        code = "message_seq_worker_stopped",
        worker = %config.worker_id,
        error = match &outcome { Ok(()) => "none", Err(error) => error.0 }
    );
    outcome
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

fn decode_accepted(
    raw: &[u8],
    subject: &str,
    shard: u32,
    shards: u32,
) -> Result<MessageEnvelope<MessageAcceptedData>, &'static str> {
    let envelope: MessageEnvelope<MessageAcceptedData> =
        serde_json::from_slice(raw).map_err(|_| "invalid_envelope")?;
    if !supported_message_schema_version(envelope.schema_version) {
        return Err("unsupported_schema");
    }
    if envelope.event_type != EVENT_MESSAGE_ACCEPTED {
        return Err("unexpected_event_type");
    }
    if subject != subject_for(STAGE, shard) {
        return Err("subject_mismatch");
    }
    let data = &envelope.data;
    if shard_for_room(data.room_id, shards) != shard {
        return Err("shard_mismatch");
    }
    if !valid_client_msg_id(&data.client_msg_id) {
        return Err("invalid_client_msg_id");
    }
    if data.room_acl_version <= 0 {
        return Err("invalid_room_acl_version");
    }
    if data.sender_membership_epoch <= 0 {
        return Err("invalid_membership_epoch");
    }
    if !valid_request_fingerprint_version(data.request_fingerprint_version) {
        return Err("unsupported_request_fingerprint_version");
    }
    if data.metadata.validate().is_err() {
        return Err("invalid_metadata");
    }
    if !data.metadata.options.history_and_persistence_agree() {
        return Err("unsupported_options");
    }
    if validate_message_content(&data.content_type, &data.content).is_err() {
        return Err("invalid_content");
    }
    let actual_hash = hex::encode(request_hash_v2_from_server(
        &data.content_type,
        &data.content,
        &data.metadata,
        data.client_flags,
    ));
    if actual_hash != data.request_hash {
        return Err("request_hash_mismatch");
    }
    Ok(envelope)
}

async fn persisted_state(
    pool: &PgPool,
    data: &MessageAcceptedData,
) -> Result<PersistedState, SafeError> {
    let row: Option<PersistedMessageRow> = sqlx::query_as(
        "SELECT room_id, sender_id, client_msg_id, request_hash, content_type, content, version, \
                request_fingerprint_version \
         FROM messages WHERE id = $1",
    )
    .bind(data.message_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| SafeError("message_postgres_unavailable"))?;
    let Some(row) = row else {
        return Ok(PersistedState::Absent);
    };
    let same = row.room_id == data.room_id
        && row.sender_id == data.sender_id
        && row.client_msg_id == data.client_msg_id
        && hex::encode(row.request_hash) == data.request_hash
        && row.content_type == data.content_type
        && row.content == data.content
        && row.version == 1
        && row.request_fingerprint_version == i32::from(data.request_fingerprint_version);
    if same {
        Ok(PersistedState::Persisted)
    } else {
        Ok(PersistedState::Conflict)
    }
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
            tracing::warn!(code = "message_seq_poison", reason, shard, stream_sequence);
            double_ack(message, "message_seq_ack_failed").await;
            return Ok(());
        }
        tracing::warn!(
            code = "message_seq_dlq_failed",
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
    shard: u32,
    shards: u32,
    worker_id: &str,
    stop: &CancellationToken,
    message: async_nats::jetstream::Message,
    state: &mut SeqState,
) -> Result<(), SafeError> {
    let (delivered, stream_sequence) = message
        .info()
        .map(|info| (info.delivered, info.stream_sequence))
        .unwrap_or((1, 0));
    let raw = message.payload.clone();
    let subject = message.subject.to_string();
    let envelope = match decode_accepted(&raw, &subject, shard, shards) {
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

    // On any redelivery, first reconcile against PostgreSQL. If the previous
    // attempt already reached persistence, the room sequence has already been
    // consumed and the pipeline must not allocate another one. A missing
    // prepare record after persist cleanup therefore cannot recreate a
    // sequence here.
    if delivered > 1 {
        loop {
            if stop.is_cancelled() {
                nak_message(message).await;
                return Ok(());
            }
            ensure_owner(store, shard, worker_id).await?;
            match persisted_state(pool, &data).await {
                Ok(PersistedState::Persisted) => {
                    double_ack(message, "message_seq_ack_failed").await;
                    return Ok(());
                }
                Ok(PersistedState::Conflict) => {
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
                        "persisted_identity_conflict",
                        Some(&failure),
                    )
                    .await;
                }
                Ok(PersistedState::Absent) => break,
                Err(_) => {
                    tracing::warn!(
                        code = "message_seq_redelivery_lookup_failed",
                        shard,
                        stream_sequence
                    );
                    if wait_or_stop(stop, RETRY_WAIT).await {
                        nak_message(message).await;
                        return Ok(());
                    }
                }
            }
        }
    }

    if data.metadata.options.disposition() == MessageDisposition::Ephemeral {
        let message_id = data.message_id;
        let ephemeral_envelope = MessageEnvelope {
            schema_version: MESSAGE_SCHEMA_VERSION,
            event_id: envelope.event_id,
            event_type: EVENT_MESSAGE_EPHEMERAL.to_string(),
            occurred_at: envelope.occurred_at,
            trace_id: envelope.trace_id.clone(),
            data: MessageEphemeralData::from_accepted(data.clone()),
        };
        let payload = match serde_json::to_vec(&ephemeral_envelope) {
            Ok(payload) => payload,
            Err(_) => {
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
                    "ephemeral_event_encoding_failed",
                    Some(&failure),
                )
                .await;
            }
        };

        loop {
            if stop.is_cancelled() {
                nak_message(message).await;
                return Ok(());
            }
            ensure_owner(store, shard, worker_id).await?;
            if publish_durable(
                js,
                &subject_for(MessageStage::Push, shard),
                &message_id.to_string(),
                &payload,
            )
            .await
            .is_ok()
            {
                break;
            }
            tracing::warn!(
                code = "message_seq_ephemeral_push_retry",
                shard,
                stream_sequence
            );
            if wait_or_stop(stop, RETRY_WAIT).await {
                nak_message(message).await;
                return Ok(());
            }
        }

        loop {
            if stop.is_cancelled() {
                nak_message(message).await;
                return Ok(());
            }
            ensure_owner(store, shard, worker_id).await?;
            if store.delete_accepted_marker(message_id).await.is_ok() {
                break;
            }
            tracing::warn!(
                code = "message_seq_accepted_marker_cleanup_retry",
                shard,
                stream_sequence
            );
            if wait_or_stop(stop, RETRY_WAIT).await {
                nak_message(message).await;
                return Ok(());
            }
        }

        double_ack(message, "message_seq_ack_failed").await;
        return Ok(());
    }

    let queue = (Utc::now() - envelope.occurred_at)
        .to_std()
        .unwrap_or_default();
    let redis_started = Instant::now();
    let mut cache = CachedMessage {
        id: data.message_id,
        room_id: data.room_id,
        room_seq: 0,
        sender_id: data.sender_id,
        client_msg_id: data.client_msg_id.clone(),
        content_type: data.content_type.clone(),
        content: data.content.clone(),
        version: 1,
        recalled_at: None,
        recalled_by: None,
        created_at: data.created_at,
        updated_at: data.created_at,
    };

    let next_position = state
        .last_position
        .filter(|(room_id, _)| delivered == 1 && *room_id == data.room_id)
        .and_then(|(_, seq)| seq.checked_add(1));
    let prepared_together = if let Some(next_seq) = next_position {
        if stop.is_cancelled() {
            nak_message(message).await;
            return Ok(());
        }
        cache.room_seq = next_seq;
        match store
            .prepare_cached_next(&cache, envelope.event_id, shard, worker_id)
            .await
        {
            Ok(prepared) => prepared,
            Err(MessageStoreError::OwnerLost) => return Err(SafeError("message_owner_lost")),
            Err(error) => {
                tracing::warn!(code = "message_seq_prepare_cache_probe_failed", shard, reason = %error);
                false
            }
        }
    } else {
        false
    };

    if !prepared_together {
        let prepared = loop {
            if stop.is_cancelled() {
                nak_message(message).await;
                return Ok(());
            }
            match store
                .prepare_sequence(
                    data.room_id,
                    data.message_id,
                    envelope.event_id,
                    shard,
                    worker_id,
                )
                .await
            {
                Ok(prepared) => break prepared,
                Err(MessageStoreError::OwnerLost) => return Err(SafeError("message_owner_lost")),
                Err(MessageStoreError::CorruptState) => {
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
                        "prepare_conflict",
                        Some(&failure),
                    )
                    .await;
                }
                Err(error) => {
                    tracing::warn!(code = "message_seq_prepare_retry", reason = %error, shard, stream_sequence);
                    if wait_or_stop(stop, RETRY_WAIT).await {
                        nak_message(message).await;
                        return Ok(());
                    }
                }
            }
        };
        cache.room_seq = prepared.room_seq;
        loop {
            if stop.is_cancelled() {
                nak_message(message).await;
                return Ok(());
            }
            match store.cache_message(&cache, shard, worker_id).await {
                Ok(()) => break,
                Err(MessageStoreError::OwnerLost) => return Err(SafeError("message_owner_lost")),
                Err(_) => {}
            }
            tracing::warn!(code = "message_seq_cache_retry", shard, stream_sequence);
            if wait_or_stop(stop, RETRY_WAIT).await {
                nak_message(message).await;
                return Ok(());
            }
        }
    }
    let redis_elapsed = redis_started.elapsed();

    let created_envelope = MessageEnvelope {
        schema_version: MESSAGE_SCHEMA_VERSION,
        event_id: envelope.event_id,
        event_type: "message.created".to_string(),
        occurred_at: envelope.occurred_at,
        trace_id: envelope.trace_id.clone(),
        data: MessageCreatedData::from_accepted(data.message_id, cache.room_seq, data.clone()),
    };
    let payload = match serde_json::to_vec(&created_envelope) {
        Ok(payload) => payload,
        Err(_) => {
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
                "created_event_encoding_failed",
                Some(&failure),
            )
            .await;
        }
    };

    let push_started = Instant::now();
    let mut push_elapsed = None;
    let mut to_push_done = false;
    let mut publish_owner_check = Duration::ZERO;
    let mut push_puback = Duration::ZERO;
    let mut persist_puback = Duration::ZERO;
    let (push_elapsed, persist_elapsed) = loop {
        if stop.is_cancelled() {
            nak_message(message).await;
            return Ok(());
        }
        let owner_check_started = Instant::now();
        ensure_owner(store, shard, worker_id).await?;
        publish_owner_check += owner_check_started.elapsed();
        if !to_push_done {
            let puback_started = Instant::now();
            let published = publish_durable(
                js,
                &subject_for(MessageStage::Push, shard),
                &data.message_id.to_string(),
                &payload,
            )
            .await;
            push_puback += puback_started.elapsed();
            to_push_done = published.is_ok();
        }
        if !to_push_done {
            tracing::warn!(code = "message_seq_to_push_retry", shard, stream_sequence);
            if wait_or_stop(stop, RETRY_WAIT).await {
                nak_message(message).await;
                return Ok(());
            }
            continue;
        }
        let push_elapsed = *push_elapsed.get_or_insert_with(|| push_started.elapsed());
        let puback_started = Instant::now();
        let published = publish_durable(
            js,
            &subject_for(MessageStage::Persist, shard),
            &data.message_id.to_string(),
            &payload,
        )
        .await;
        persist_puback += puback_started.elapsed();
        if published.is_ok() {
            break (
                push_elapsed,
                push_started.elapsed().saturating_sub(push_elapsed),
            );
        }
        tracing::warn!(
            code = "message_seq_to_persist_retry",
            shard,
            stream_sequence
        );
        if wait_or_stop(stop, RETRY_WAIT).await {
            nak_message(message).await;
            return Ok(());
        }
    };

    let ack_started = Instant::now();
    // Both downstream PubAcks are durable now. The broker's one-message
    // pending limit holds the next input until it processes this ACK. If the
    // ACK is lost, JetStream redelivers through the existing PG/Redis checks.
    if message.ack().await.is_err() {
        tracing::warn!(code = "message_seq_ack_failed", shard, stream_sequence);
    }
    state.last_position = Some((cache.room_id, cache.room_seq));
    state.push(
        shard,
        SeqSample {
            queue,
            redis: redis_elapsed,
            push: push_elapsed,
            persist: persist_elapsed,
            publish_owner_check,
            push_puback,
            persist_puback,
            ack: ack_started.elapsed(),
            prepared_together,
        },
    );
    Ok(())
}

async fn run_shard(
    store: Arc<MessageStore>,
    pool: PgPool,
    client: async_nats::Client,
    consumer: PullConsumer,
    shard: u32,
    shards: u32,
    worker_id: String,
    stop: CancellationToken,
) -> Result<(), SafeError> {
    let js = jetstream::new(client);
    let mut state = SeqState::default();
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
                tracing::warn!(code = "message_seq_fetch_failed", shard);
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
                        &store, &js, &pool, shard, shards, &worker_id, &stop, message, &mut state,
                    )
                    .await?;
                }
                Err(_) => {
                    tracing::warn!(code = "message_seq_receive_failed", shard);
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
