//! Message acceptance path: validation, idempotency, read-only permission
//! snapshot, Files reservation, and JetStream acceptance. The hot path never
//! locks the room or writes messages/room_events/Outbox.

use crate::{
    contacts::friendship_exists,
    content::{message_kind, validate_message_content, RTC_CALL_SUMMARY_TYPE},
    files::FilesClient,
    message_config::{load_shards_from_env, MessageStoreConfig},
    message_metadata::{
        request_hash_v2, MessageMetadata, MessageSendMetadata, REQUEST_FINGERPRINT_VERSION_V2,
    },
    message_options::{ClientMessageFlags, MessageOptions},
    message_pipeline::{
        MessageAcceptedData, MessageEnvelope, EVENT_MESSAGE_ACCEPTED, MESSAGE_SCHEMA_VERSION,
    },
    message_publisher::MessagePublisher,
    message_store::{
        AcceptedMarker, IdempotencyRecord, IdempotencyState, MessageStore, MessageStoreError,
    },
    service::{accepted_ack, valid_client_msg_id, AcceptedAck, SendMessageInput, ServiceError},
    sync::begin_read_snapshot,
};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, SnowflakeId},
    SafeError,
};

const MAX_ACCEPT_ATTEMPTS: usize = 8;

#[derive(Default)]
struct AcceptSample {
    redis_before_publish: Duration,
    pg_idempotency: Duration,
    pg_permission: Duration,
    jetstream: Duration,
    redis_after_publish: Duration,
}

impl AcceptSample {
    fn record(self) {
        const BATCH: usize = 128;
        static SAMPLES: Mutex<Vec<AcceptSample>> = Mutex::new(Vec::new());
        let Ok(mut samples) = SAMPLES.lock() else {
            return;
        };
        samples.push(self);
        if samples.len() < BATCH {
            return;
        }
        let batch = std::mem::take(&mut *samples);
        drop(samples);
        let p99 = |read: fn(&AcceptSample) -> Duration| {
            let mut values: Vec<_> = batch
                .iter()
                .map(|sample| read(sample).as_micros())
                .collect();
            let (_, value, _) = values.select_nth_unstable((BATCH * 99).div_ceil(100) - 1);
            u64::try_from(*value).unwrap_or(u64::MAX)
        };
        tracing::info!(
            code = "message_accept_stage_timings",
            samples = BATCH,
            redis_before_publish_p99_us = p99(|sample| sample.redis_before_publish),
            pg_idempotency_p99_us = p99(|sample| sample.pg_idempotency),
            pg_permission_p99_us = p99(|sample| sample.pg_permission),
            jetstream_puback_p99_us = p99(|sample| sample.jetstream),
            redis_after_publish_p99_us = p99(|sample| sample.redis_after_publish),
        );
    }
}

#[derive(Clone)]
pub struct MessageRuntime {
    pub store: Arc<MessageStore>,
    pub publisher: Arc<MessagePublisher>,
    pub shards: u32,
}

impl MessageRuntime {
    fn from_env() -> Result<Self, SafeError> {
        let shards = load_shards_from_env()?;
        let config = MessageStoreConfig::from_env()?;
        let store = Arc::new(MessageStore::from_env("collaboration", config)?);
        let publisher = Arc::new(MessagePublisher::from_env(shards)?);
        Ok(Self {
            store,
            publisher,
            shards,
        })
    }

    pub async fn ensure_ready(&self) -> Result<(), SafeError> {
        self.store
            .ping()
            .await
            .map_err(|_| SafeError("message_redis_unavailable"))?;
        self.publisher.ensure_ready().await
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct RoomPermissionRow {
    kind: String,
    status: String,
    acl_version: i64,
    mute_all: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct MemberPermissionRow {
    membership_epoch: i64,
    role: String,
    muted_now: bool,
    is_private_chat: bool,
}

struct PermissionSnapshot {
    room_acl_version: i64,
    sender_membership_epoch: i64,
    favorite_basis: bool,
    private_chat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AcceptAuthority {
    User,
    BusinessNotification,
    RtcSummary(RtcSummaryIdentity),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RtcSummaryIdentity {
    pub(crate) message_id: SnowflakeId,
    pub(crate) event_id: SnowflakeId,
    pub(crate) created_at: DateTime<Utc>,
}

#[derive(Clone)]
struct ExistingPgMessage {
    id: SnowflakeId,
    created_at: chrono::DateTime<Utc>,
    request_hash: Vec<u8>,
    request_fingerprint_version: i32,
    options: serde_json::Value,
}

#[derive(Clone, Copy)]
pub(crate) struct MessageSender<'a> {
    pub id: SnowflakeId,
    pub platform: &'a str,
}

struct PreparedMessage {
    metadata: MessageMetadata,
    client_flags: ClientMessageFlags,
    referenced_file: Option<SnowflakeId>,
    request_hash_v2: [u8; 32],
    request_hash_v2_hex: String,
    policy_hash: Option<String>,
}

fn store_error(_error: MessageStoreError) -> ServiceError {
    ServiceError::MessageStateUnavailable
}

fn publish_error(_error: crate::message_publisher::MessagePublishError) -> ServiceError {
    ServiceError::MessageQueueUnavailable
}

fn prepare_message(
    input: &SendMessageInput,
    sender_platform: &str,
) -> Result<PreparedMessage, ServiceError> {
    input
        .metadata
        .validate()
        .map_err(|_| ServiceError::InvalidRequest)?;
    if matches!(input.content_type.as_str(), "business_notification" | RTC_CALL_SUMMARY_TYPE) {
        // Server-authored messages use their own authorization and options.
        return Err(ServiceError::InvalidContentType);
    }
    // The conversation's per-user private-chat setting is server-derived
    // after the permission snapshot in complete_claim. Use the non-private
    // default here only for pre-validation; the client never supplies it.
    let options = MessageOptions::for_user_message(
        message_kind(&input.content_type),
        input.metadata.flags(),
        false,
    )
    .map_err(|_| ServiceError::InvalidOption)?;
    let referenced_file = validate_message_content(&input.content_type, &input.content)?;
    let metadata = MessageMetadata::from_send(&input.metadata, options, sender_platform);
    metadata
        .validate()
        .map_err(|_| ServiceError::InvalidRequest)?;
    let request_hash_v2 = request_hash_v2(&input.content_type, &input.content, &input.metadata);
    let request_hash_v2_hex = hex::encode(request_hash_v2);
    Ok(PreparedMessage {
        metadata,
        client_flags: input.metadata.flags(),
        referenced_file,
        request_hash_v2,
        request_hash_v2_hex,
        policy_hash: None,
    })
}

fn apply_private_chat(prepared: &mut PreparedMessage, private_chat: bool) {
    prepared.metadata.options.is_not_private = !private_chat;
}

fn notification_policy_hash(options: MessageOptions) -> String {
    let serialized =
        serde_json::to_string(&options).expect("serializing message options cannot fail");
    hex::encode(Sha256::digest(serialized.as_bytes()))
}

fn prepare_business_notification_message(
    input: &SendMessageInput,
    options: MessageOptions,
) -> Result<PreparedMessage, ServiceError> {
    if input.content_type != "business_notification" {
        return Err(ServiceError::InvalidContentType);
    }
    prepare_server_message(input, options)
}

fn prepare_server_message(
    input: &SendMessageInput,
    options: MessageOptions,
) -> Result<PreparedMessage, ServiceError> {
    input
        .metadata
        .validate()
        .map_err(|_| ServiceError::InvalidRequest)?;
    let referenced_file = validate_message_content(&input.content_type, &input.content)?;
    if referenced_file.is_some() {
        return Err(ServiceError::InvalidContent);
    }
    let metadata = MessageMetadata::from_send(&input.metadata, options, "system");
    metadata
        .validate()
        .map_err(|_| ServiceError::InvalidRequest)?;
    let request_hash_v2 = request_hash_v2(&input.content_type, &input.content, &input.metadata);
    let request_hash_v2_hex = hex::encode(request_hash_v2);
    Ok(PreparedMessage {
        metadata,
        client_flags: input.metadata.flags(),
        referenced_file,
        request_hash_v2,
        request_hash_v2_hex,
        policy_hash: Some(notification_policy_hash(options)),
    })
}

fn record_matches(record: &IdempotencyRecord, prepared: &PreparedMessage) -> bool {
    record.request_fingerprint_version == REQUEST_FINGERPRINT_VERSION_V2
        && record.request_hash == prepared.request_hash_v2_hex
        && record.notification_policy_hash == prepared.policy_hash
}

fn pg_matches(existing: &ExistingPgMessage, prepared: &PreparedMessage) -> bool {
    if existing.request_fingerprint_version != i32::from(REQUEST_FINGERPRINT_VERSION_V2)
        || existing.request_hash.as_slice() != prepared.request_hash_v2.as_slice()
    {
        return false;
    }
    if prepared.policy_hash.is_some() {
        return serde_json::from_value::<MessageOptions>(existing.options.clone())
            .is_ok_and(|stored| stored == prepared.metadata.options);
    }
    true
}

fn ttl(store: &MessageStore) -> Duration {
    store.config().idempotency_ttl
}

fn serialize_record(record: &IdempotencyRecord) -> Result<String, ServiceError> {
    serde_json::to_string(record).map_err(|_| ServiceError::Internal)
}

fn accepted_marker(
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    input: &SendMessageInput,
    record: &IdempotencyRecord,
) -> AcceptedMarker {
    AcceptedMarker {
        room_id,
        sender_id,
        client_msg_id: input.client_msg_id.clone(),
        created_at: record.created_at,
    }
}

async fn permission_snapshot(
    pool: &PgPool,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    content_type: &str,
    metadata: &MessageSendMetadata,
    referenced_file: Option<SnowflakeId>,
) -> Result<PermissionSnapshot, ServiceError> {
    let mut tx: Transaction<'_, Postgres> = begin_read_snapshot(pool)
        .await
        .map_err(ServiceError::from)?;

    let room: Option<RoomPermissionRow> = sqlx::query_as(
        "SELECT type AS kind, status, acl_version, mute_all \
         FROM rooms WHERE id = $1",
    )
    .bind(room_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(ServiceError::from)?;
    let room = room.ok_or(ServiceError::RoomNotFound)?;
    if room.status != "active" {
        return Err(ServiceError::NotRoomMember);
    }

    let member: Option<MemberPermissionRow> = sqlx::query_as(
        "SELECT membership_epoch, role, \
                (muted_until IS NOT NULL AND muted_until > now()) AS muted_now, is_private_chat \
         FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(sender_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(ServiceError::from)?;
    let member = member.ok_or(ServiceError::NotRoomMember)?;
    if member.muted_now {
        return Err(ServiceError::Muted);
    }

    if metadata.at_all && room.kind != "group" {
        return Err(ServiceError::InvalidMention);
    }
    if content_type == "at_text" && metadata.at_user_id_list.is_empty() && !metadata.at_all {
        return Err(ServiceError::InvalidMention);
    }
    if !metadata.at_user_id_list.is_empty() {
        let target_ids: Vec<i64> = metadata.at_user_id_list.iter().map(|id| id.get()).collect();
        let active_targets: Vec<i64> = sqlx::query_scalar(
            "SELECT user_id FROM room_members \
             WHERE room_id = $1 AND left_at IS NULL AND user_id = ANY($2)",
        )
        .bind(room_id)
        .bind(&target_ids)
        .fetch_all(&mut *tx)
        .await
        .map_err(ServiceError::from)?;
        if active_targets.len() != target_ids.len() {
            return Err(ServiceError::InvalidMention);
        }
    }

    if room.kind == "direct" {
        let pair: Option<(SnowflakeId, SnowflakeId)> =
            sqlx::query_as("SELECT user_low, user_high FROM room_pairs WHERE room_id = $1")
                .bind(room_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(ServiceError::from)?;
        let (low, high) = pair.ok_or(ServiceError::Internal)?;
        if !friendship_exists(&mut tx, low, high)
            .await
            .map_err(ServiceError::from)?
        {
            return Err(ServiceError::FriendshipRequired);
        }
    } else if room.mute_all && member.role == "member" {
        return Err(ServiceError::MuteAllActive);
    }

    let favorite_basis = if content_type == "sticker" {
        match referenced_file {
            Some(file_id) => crate::stickers::active_favorite_in_tx(&mut tx, sender_id, file_id)
                .await
                .map_err(ServiceError::from)?,
            None => false,
        }
    } else {
        false
    };

    tx.commit().await.map_err(ServiceError::from)?;
    Ok(PermissionSnapshot {
        room_acl_version: room.acl_version,
        sender_membership_epoch: member.membership_epoch,
        favorite_basis,
        private_chat: member.is_private_chat,
    })
}

async fn permission_snapshot_business_notification(
    pool: &PgPool,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<PermissionSnapshot, ServiceError> {
    let mut tx: Transaction<'_, Postgres> = begin_read_snapshot(pool)
        .await
        .map_err(ServiceError::from)?;
    let room: Option<(String, String, i64)> =
        sqlx::query_as("SELECT type, status, acl_version FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ServiceError::from)?;
    let Some((kind, status, acl_version)) = room else {
        return Err(ServiceError::RoomNotFound);
    };
    if status != "active" {
        return Err(ServiceError::RoomNotFound);
    }
    let membership_epoch: Option<i64> = sqlx::query_scalar(
        "SELECT membership_epoch FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(sender_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(ServiceError::from)?;
    if kind == "direct" && membership_epoch.is_none() {
        return Err(ServiceError::NotRoomMember);
    }
    tx.commit().await.map_err(ServiceError::from)?;
    Ok(PermissionSnapshot {
        room_acl_version: acl_version,
        sender_membership_epoch: membership_epoch.unwrap_or(1),
        favorite_basis: false,
        private_chat: false,
    })
}

async fn pg_existing(
    pool: &PgPool,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
) -> Result<Option<ExistingPgMessage>, ServiceError> {
    let row: Option<(
        SnowflakeId,
        chrono::DateTime<Utc>,
        Vec<u8>,
        i32,
        serde_json::Value,
    )> = sqlx::query_as(
        "SELECT id, created_at, request_hash, request_fingerprint_version, options FROM messages \
             WHERE room_id = $1 AND sender_id = $2 AND client_msg_id = $3",
    )
    .bind(room_id)
    .bind(sender_id)
    .bind(client_msg_id)
    .fetch_optional(pool)
    .await
    .map_err(ServiceError::from)?;
    Ok(row.map(
        |(id, created_at, request_hash, request_fingerprint_version, options)| ExistingPgMessage {
            id,
            created_at,
            request_hash,
            request_fingerprint_version,
            options,
        },
    ))
}

async fn publish_ready(
    runtime: &MessageRuntime,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    input: &SendMessageInput,
    prepared: &PreparedMessage,
    expected_raw: &str,
    record: IdempotencyRecord,
    mut timings: AcceptSample,
) -> Result<AcceptedAck, ServiceError> {
    let room_acl_version = record
        .room_acl_version
        .ok_or(ServiceError::MessageStateUnavailable)?;
    let sender_membership_epoch = record
        .sender_membership_epoch
        .ok_or(ServiceError::MessageStateUnavailable)?;
    let message_id = record.message_id;
    let created_at = record.created_at;
    let envelope = MessageEnvelope {
        schema_version: MESSAGE_SCHEMA_VERSION,
        event_id: record.event_id,
        event_type: EVENT_MESSAGE_ACCEPTED.to_string(),
        occurred_at: Utc::now(),
        trace_id: random_correlation_id(),
        data: MessageAcceptedData {
            message_id,
            room_id,
            sender_id,
            client_msg_id: input.client_msg_id.clone(),
            request_hash: record.request_hash.clone(),
            content_type: input.content_type.clone(),
            content: input.content.clone(),
            created_at: record.created_at,
            room_acl_version,
            sender_membership_epoch,
            request_fingerprint_version: record.request_fingerprint_version,
            client_flags: prepared.client_flags,
            metadata: prepared.metadata.clone(),
        },
    };
    let started = Instant::now();
    runtime
        .publisher
        .publish_accepted(room_id, message_id, &envelope)
        .await
        .map_err(publish_error)?;
    timings.jetstream = started.elapsed();

    // Persist the terminal idempotency state best-effort. If Redis is
    // unavailable here, the message is already in the durable JetStream
    // stream; retries are still deduplicated by prepare/PG. Never turn a
    // successful enqueue into a client-visible failure.
    let started = Instant::now();
    let mut accepted = record;
    accepted.state = IdempotencyState::Accepted;
    accepted.accepted_at = Some(Utc::now());
    if let Ok(raw) = serialize_record(&accepted) {
        match runtime
            .store
            .cas_replace(
                &MessageStore::idempotency_key(room_id, sender_id, &input.client_msg_id),
                expected_raw,
                &raw,
                ttl(&runtime.store),
            )
            .await
        {
            Ok(true) => {}
            Ok(false) => tracing::warn!(code = "message_accept_state_race"),
            Err(_) => tracing::warn!(code = "message_accept_state_unavailable"),
        }
    }
    timings.redis_after_publish = started.elapsed();
    timings.record();

    Ok(accepted_ack(
        room_id,
        input.client_msg_id.clone(),
        message_id,
        created_at,
    ))
}

async fn complete_claim(
    runtime: &MessageRuntime,
    pool: &PgPool,
    files: &FilesClient,
    key: &str,
    raw: String,
    mut record: IdempotencyRecord,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    input: &SendMessageInput,
    prepared: &mut PreparedMessage,
    authority: AcceptAuthority,
    mut timings: AcceptSample,
) -> Result<AcceptedAck, ServiceError> {
    let started = Instant::now();
    let snapshot = match authority {
        AcceptAuthority::User => {
            permission_snapshot(
                pool,
                sender_id,
                room_id,
                &input.content_type,
                &input.metadata,
                prepared.referenced_file,
            )
            .await
        }
        AcceptAuthority::BusinessNotification => {
            permission_snapshot_business_notification(pool, sender_id, room_id).await
        }
        AcceptAuthority::RtcSummary(_) => {
            sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1 AND status = 'active'")
                .bind(room_id)
                .fetch_optional(pool)
                .await
                .map_err(ServiceError::from)
                .and_then(|version| version.ok_or(ServiceError::RoomNotFound))
                .map(|room_acl_version| PermissionSnapshot {
                    room_acl_version,
                    sender_membership_epoch: 1,
                    favorite_basis: false,
                    private_chat: false,
                })
        }
    };
    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(error) => {
            let _ = runtime
                .store
                .release_send_claim(key, &raw, record.message_id)
                .await;
            return Err(error);
        }
    };
    timings.pg_permission = started.elapsed();

    if matches!(authority, AcceptAuthority::User) {
        apply_private_chat(prepared, snapshot.private_chat);
        record.private_chat = Some(snapshot.private_chat);
    }

    if let Some(file_id) = prepared.referenced_file {
        if let Err(error) = files
            .reserve_message(
                record.message_id,
                room_id,
                sender_id,
                &input.content_type,
                if snapshot.favorite_basis {
                    "favorite"
                } else {
                    "owner"
                },
                file_id,
            )
            .await
        {
            let _ = runtime
                .store
                .release_send_claim(key, &raw, record.message_id)
                .await;
            return Err(error.into());
        }
    }

    record.state = IdempotencyState::Ready;
    record.room_acl_version = Some(snapshot.room_acl_version);
    record.sender_membership_epoch = Some(snapshot.sender_membership_epoch);
    record.claim_until_ms = Utc::now().timestamp_millis().saturating_add(
        i64::try_from(runtime.store.config().claim_lease.as_millis()).unwrap_or(i64::MAX),
    );
    let ready_raw = serialize_record(&record)?;
    let started = Instant::now();
    if !runtime
        .store
        .cas_replace(key, &raw, &ready_raw, ttl(&runtime.store))
        .await
        .map_err(store_error)?
    {
        // Another owner took the claim while this request was validating.
        // It is responsible for the next state; this request must not
        // overwrite it or publish as a non-owner.
        return Err(ServiceError::MessageInProgress);
    }
    timings.redis_before_publish += started.elapsed();

    publish_ready(
        runtime, sender_id, room_id, input, prepared, &ready_raw, record, timings,
    )
    .await
}

/// Accept one user-originated send request. Public HTTP and the Gateway's
/// internal send RPC use this wrapper.
pub(crate) async fn accept_message(
    pool: &PgPool,
    generator: &IdGenerator,
    files: &FilesClient,
    runtime: &MessageRuntime,
    sender: MessageSender<'_>,
    room_id: SnowflakeId,
    input: &SendMessageInput,
) -> Result<AcceptedAck, ServiceError> {
    if !valid_client_msg_id(&input.client_msg_id) {
        return Err(ServiceError::InvalidRequest);
    }
    let prepared = prepare_message(input, sender.platform)?;
    accept_prepared_message(
        pool,
        generator,
        files,
        runtime,
        sender.id,
        room_id,
        input,
        prepared,
        AcceptAuthority::User,
    )
    .await
}

/// Accept a privileged business notification after the caller has verified
/// the platform admin, Identity notification-account eligibility and target.
/// Notification options are server-derived; the ordinary user message path
/// never reaches this acceptance mode.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn accept_business_notification(
    pool: &PgPool,
    generator: &IdGenerator,
    files: &FilesClient,
    runtime: &MessageRuntime,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    input: &SendMessageInput,
    options: MessageOptions,
) -> Result<AcceptedAck, ServiceError> {
    if !valid_client_msg_id(&input.client_msg_id) {
        return Err(ServiceError::InvalidRequest);
    }
    let prepared = prepare_business_notification_message(input, options)?;
    accept_prepared_message(
        pool,
        generator,
        files,
        runtime,
        sender_id,
        room_id,
        input,
        prepared,
        AcceptAuthority::BusinessNotification,
    )
    .await
}

pub(crate) async fn accept_rtc_summary(
    pool: &PgPool,
    generator: &IdGenerator,
    files: &FilesClient,
    runtime: &MessageRuntime,
    room_id: SnowflakeId,
    input: &SendMessageInput,
    identity: RtcSummaryIdentity,
) -> Result<AcceptedAck, ServiceError> {
    if input.content_type != RTC_CALL_SUMMARY_TYPE || !valid_client_msg_id(&input.client_msg_id) {
        return Err(ServiceError::InvalidRequest);
    }
    let options = MessageOptions {
        is_offline_push: false,
        is_sender_sync: false,
        is_sender_conversation_update: false,
        ..MessageOptions::user_message_defaults()
    };
    let prepared = prepare_server_message(input, options)?;
    accept_prepared_message(
        pool, generator, files, runtime, room_id, room_id, input, prepared,
        AcceptAuthority::RtcSummary(identity),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn accept_prepared_message(
    pool: &PgPool,
    generator: &IdGenerator,
    files: &FilesClient,
    runtime: &MessageRuntime,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    input: &SendMessageInput,
    mut prepared: PreparedMessage,
    authority: AcceptAuthority,
) -> Result<AcceptedAck, ServiceError> {
    let key = MessageStore::idempotency_key(room_id, sender_id, &input.client_msg_id);
    let lease_ms =
        i64::try_from(runtime.store.config().claim_lease.as_millis()).unwrap_or(i64::MAX);
    let mut timings = AcceptSample::default();

    for _ in 0..MAX_ACCEPT_ATTEMPTS {
        let started = Instant::now();
        let existing_idem = runtime
            .store
            .read_idempotency(&key)
            .await
            .map_err(store_error)?;
        timings.redis_before_publish += started.elapsed();

        if let Some((_, record)) = &existing_idem {
            if record.state == IdempotencyState::Accepted {
                if !record_matches(record, &prepared) {
                    return Err(ServiceError::MessageConflict);
                }
                return Ok(accepted_ack(
                    room_id,
                    input.client_msg_id.clone(),
                    record.message_id,
                    record.created_at,
                ));
            }
        }

        let started = Instant::now();
        let existing = pg_existing(pool, room_id, sender_id, &input.client_msg_id).await?;
        timings.pg_idempotency += started.elapsed();
        if let Some(existing) = existing {
            if !pg_matches(&existing, &prepared) {
                return Err(ServiceError::MessageConflict);
            }
            return Ok(accepted_ack(
                room_id,
                input.client_msg_id.clone(),
                existing.id,
                existing.created_at,
            ));
        }

        match existing_idem {
            Some((raw, record)) => {
                if !record_matches(&record, &prepared) {
                    return Err(ServiceError::MessageConflict);
                }
                let now_ms = Utc::now().timestamp_millis();
                if record.claim_until_ms > now_ms {
                    return Err(ServiceError::MessageInProgress);
                }

                let mut renewed = record;
                renewed.claim_token = random_correlation_id();
                renewed.claim_until_ms = now_ms.saturating_add(lease_ms);
                let started = Instant::now();
                let Some(renewed_raw) = runtime
                    .store
                    .claim_send(
                        &key,
                        Some(&raw),
                        &renewed,
                        &accepted_marker(sender_id, room_id, input, &renewed),
                    )
                    .await
                    .map_err(store_error)?
                else {
                    continue;
                };
                timings.redis_before_publish += started.elapsed();

                match renewed.state {
                    IdempotencyState::Claimed => {
                        return complete_claim(
                            runtime,
                            pool,
                            files,
                            &key,
                            renewed_raw,
                            renewed,
                            sender_id,
                            room_id,
                            input,
                            &mut prepared,
                            authority,
                            timings,
                        )
                        .await;
                    }
                    IdempotencyState::Ready => {
                        if matches!(authority, AcceptAuthority::User) {
                            apply_private_chat(
                                &mut prepared,
                                renewed.private_chat.unwrap_or(false),
                            );
                        }
                        return publish_ready(
                            runtime,
                            sender_id,
                            room_id,
                            input,
                            &prepared,
                            &renewed_raw,
                            renewed,
                            timings,
                        )
                        .await;
                    }
                    IdempotencyState::Accepted => {
                        return Ok(accepted_ack(
                            room_id,
                            input.client_msg_id.clone(),
                            renewed.message_id,
                            renewed.created_at,
                        ));
                    }
                }
            }
            None => {
                let (message_id, event_id, created_at) = match authority {
                    AcceptAuthority::RtcSummary(identity) => (identity.message_id, identity.event_id, identity.created_at),
                    _ => (generator.next()?, generator.next()?, Utc::now()),
                };
                let now_ms = Utc::now().timestamp_millis();
                let record = IdempotencyRecord {
                    version: 1,
                    state: IdempotencyState::Claimed,
                    request_fingerprint_version: REQUEST_FINGERPRINT_VERSION_V2,
                    request_hash: prepared.request_hash_v2_hex.clone(),
                    notification_policy_hash: prepared.policy_hash.clone(),
                    message_id,
                    event_id,
                    created_at,
                    claim_token: random_correlation_id(),
                    claim_until_ms: now_ms.saturating_add(lease_ms),
                    room_acl_version: None,
                    sender_membership_epoch: None,
                    private_chat: None,
                    accepted_at: None,
                };
                let started = Instant::now();
                let Some(raw) = runtime
                    .store
                    .claim_send(
                        &key,
                        None,
                        &record,
                        &accepted_marker(sender_id, room_id, input, &record),
                    )
                    .await
                    .map_err(store_error)?
                else {
                    continue;
                };
                timings.redis_before_publish += started.elapsed();
                return complete_claim(
                    runtime,
                    pool,
                    files,
                    &key,
                    raw,
                    record,
                    sender_id,
                    room_id,
                    input,
                    &mut prepared,
                    authority,
                    timings,
                )
                .await;
            }
        }
    }

    Err(ServiceError::MessageInProgress)
}

pub fn runtime_from_env() -> Result<MessageRuntime, SafeError> {
    MessageRuntime::from_env()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message_metadata::MessageSendMetadata;
    use chrono::Utc;
    use syncwave_platform::id::SnowflakeId;

    fn id(value: u64) -> SnowflakeId {
        SnowflakeId::from_raw(i64::try_from(value).expect("id")).expect("id")
    }

    fn input(content_type: &str, content: &str, metadata: MessageSendMetadata) -> SendMessageInput {
        SendMessageInput {
            client_msg_id: "client-1".into(),
            content_type: content_type.into(),
            content: content.into(),
            metadata,
        }
    }

    fn record_for(prepared: &PreparedMessage) -> IdempotencyRecord {
        IdempotencyRecord {
            version: 1,
            state: IdempotencyState::Claimed,
            request_fingerprint_version: REQUEST_FINGERPRINT_VERSION_V2,
            request_hash: prepared.request_hash_v2_hex.clone(),
            notification_policy_hash: None,
            message_id: id(1),
            event_id: id(2),
            created_at: Utc::now(),
            claim_token: "claim".into(),
            claim_until_ms: 0,
            room_acl_version: None,
            sender_membership_epoch: None,
            private_chat: None,
            accepted_at: None,
        }
    }

    #[test]
    fn normal_text_metadata_uses_server_defaults_and_device_platform() {
        let prepared = prepare_message(&input("text/plain", "hello", Default::default()), "win32")
            .expect("valid normal text");
        assert_eq!(prepared.metadata.sender_platform, "win32");
        assert_eq!(
            prepared.metadata.options,
            MessageOptions::user_message_defaults()
        );
        assert!(prepared.referenced_file.is_none());
    }

    #[test]
    fn server_private_chat_setting_only_changes_is_not_private() {
        let mut prepared =
            prepare_message(&input("text/plain", "hello", Default::default()), "test")
                .expect("valid normal text");
        let original = prepared.metadata.options;
        apply_private_chat(&mut prepared, true);
        assert!(!prepared.metadata.options.is_not_private);
        let mut expected = original;
        expected.is_not_private = false;
        assert_eq!(prepared.metadata.options, expected);
        apply_private_chat(&mut prepared, false);
        assert!(prepared.metadata.options.is_not_private);
        assert_eq!(prepared.metadata.options, original);
    }

    #[test]
    fn online_only_recomputes_history_and_delivery_flags() {
        let metadata = MessageSendMetadata {
            is_online_only: true,
            ..Default::default()
        };
        let prepared = prepare_message(&input("text/plain", "hello", metadata), "")
            .expect("valid online-only declaration");
        assert_eq!(prepared.metadata.sender_platform, "unknown");
        assert!(!prepared.metadata.options.is_history);
        assert!(!prepared.metadata.options.is_persistent);
        assert!(!prepared.metadata.options.is_offline_push);
        assert!(!prepared.metadata.options.is_unread_count);
        assert!(!prepared.metadata.options.is_conversation_update);
        assert!(!prepared.metadata.options.is_sender_sync);
        assert!(!prepared.metadata.options.is_sender_conversation_update);
        assert!(prepared.metadata.options.is_not_notification);
    }

    #[test]
    fn custom_stream_and_typing_are_accepted_with_their_contract_dispositions() {
        assert!(prepare_message(
            &input("custom", "{\"kind\":\"x\"}", Default::default()),
            "test"
        )
        .is_ok());
        let stream_content =
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}";
        let stream = prepare_message(&input("stream", stream_content, Default::default()), "test")
            .expect("canonical open stream envelope");
        assert!(stream.metadata.options.is_history);
        assert!(stream.metadata.options.is_persistent);
        let typing = prepare_message(&input("typing", "{}", Default::default()), "test");
        let typing = typing.expect("typing is a final registered ephemeral type");
        assert!(!typing.metadata.options.is_history);
        assert!(!typing.metadata.options.is_persistent);
        assert!(!typing.metadata.options.is_offline_push);
        assert!(!typing.metadata.options.is_unread_count);
        assert!(!typing.metadata.options.is_conversation_update);
        assert!(!typing.metadata.options.is_sender_sync);
        assert!(!typing.metadata.options.is_sender_conversation_update);
        let business_notification = prepare_message(
            &input(
                "business_notification",
                "{\"key\":\"order.changed\",\"data\":\"{}\"}",
                Default::default(),
            ),
            "test",
        );
        assert!(matches!(
            business_notification,
            Err(ServiceError::InvalidContentType)
        ));
        let invalid_stream = prepare_message(&input("stream", "{}", Default::default()), "test");
        assert!(matches!(invalid_stream, Err(ServiceError::InvalidContent)));
        let invalid_stream_option = prepare_message(
            &input(
                "stream",
                stream_content,
                MessageSendMetadata {
                    is_online_only: true,
                    ..Default::default()
                },
            ),
            "test",
        );
        assert!(matches!(
            invalid_stream_option,
            Err(ServiceError::InvalidOption)
        ));
    }

    #[test]
    fn metadata_shape_limits_are_rejected_before_any_acceptance_state() {
        let duplicate = MessageSendMetadata {
            at_user_id_list: vec![id(10), id(10)],
            ..Default::default()
        };
        assert!(matches!(
            prepare_message(&input("text/plain", "hello", duplicate), "test"),
            Err(ServiceError::InvalidRequest)
        ));
        let too_many = MessageSendMetadata {
            at_user_id_list: (1..=1001).map(id).collect(),
            ..Default::default()
        };
        assert!(matches!(
            prepare_message(&input("text/plain", "hello", too_many), "test"),
            Err(ServiceError::InvalidRequest)
        ));
    }

    #[test]
    fn final_records_compare_the_final_fingerprint() {
        let prepared = prepare_message(&input("text/plain", "hello", Default::default()), "test")
            .expect("default message");
        let record = record_for(&prepared);
        assert!(record_matches(&record, &prepared));
        let changed = MessageSendMetadata {
            not_offline_push: true,
            ..Default::default()
        };
        let changed_prepared =
            prepare_message(&input("text/plain", "hello", changed), "test").expect("changed");
        assert!(!record_matches(&record, &changed_prepared));
        assert!(!record_matches(
            &IdempotencyRecord {
                request_fingerprint_version: 99,
                ..record
            },
            &prepared
        ));
    }

    #[test]
    fn pg_rows_require_the_final_fingerprint() {
        let prepared = prepare_message(&input("text/plain", "hello", Default::default()), "test")
            .expect("default message");
        let existing = ExistingPgMessage {
            id: id(1),
            created_at: Utc::now(),
            request_hash: prepared.request_hash_v2.to_vec(),
            request_fingerprint_version: i32::from(REQUEST_FINGERPRINT_VERSION_V2),
            options: serde_json::json!({}),
        };
        assert!(pg_matches(&existing, &prepared));
        let changed = prepare_message(
            &input(
                "text/plain",
                "hello",
                MessageSendMetadata {
                    is_online_only: true,
                    ..Default::default()
                },
            ),
            "test",
        )
        .expect("valid changed request");
        assert!(!pg_matches(&existing, &changed));
        assert!(!pg_matches(
            &ExistingPgMessage {
                request_fingerprint_version: 99,
                ..existing
            },
            &prepared
        ));
    }
}
