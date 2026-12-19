//! Message acceptance path: validation, idempotency, read-only permission
//! snapshot, Files reservation, and JetStream acceptance. The hot path never
//! locks the room or writes messages/room_events/Outbox.

use crate::{
    contacts::friendship_exists,
    content::{message_kind, validate_message_content},
    files::FilesClient,
    message_config::{load_shards_from_env, MessageStoreConfig},
    message_metadata::{
        legacy_request_fingerprint_version, request_hash_v1, request_hash_v2, MessageMetadata,
        MessageSendMetadata, REQUEST_FINGERPRINT_VERSION_V2,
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
use chrono::Utc;
use sqlx::{PgPool, Postgres, Transaction};
use std::{sync::Arc, time::Duration};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, SnowflakeId},
    SafeError,
};

const MAX_ACCEPT_ATTEMPTS: usize = 8;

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
}

struct PermissionSnapshot {
    room_acl_version: i64,
    sender_membership_epoch: i64,
    favorite_basis: bool,
}

#[derive(Clone)]
struct ExistingPgMessage {
    id: SnowflakeId,
    created_at: chrono::DateTime<Utc>,
    request_hash: Vec<u8>,
    request_fingerprint_version: i32,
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
    request_hash_v1: [u8; 32],
    request_hash_v1_hex: String,
    request_hash_v2: [u8; 32],
    request_hash_v2_hex: String,
    legacy_compatible: bool,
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
    // Private conversation settings are introduced by task 7.4; until then
    // no v5 user message is classified as private-mode.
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
    let request_hash_v1 = request_hash_v1(&input.content_type, &input.content);
    let request_hash_v2 = request_hash_v2(&input.content_type, &input.content, &input.metadata);
    let request_hash_v1_hex = hex::encode(request_hash_v1);
    let request_hash_v2_hex = hex::encode(request_hash_v2);
    Ok(PreparedMessage {
        metadata,
        client_flags: input.metadata.flags(),
        referenced_file,
        request_hash_v1,
        request_hash_v1_hex,
        request_hash_v2,
        request_hash_v2_hex,
        legacy_compatible: input.metadata.is_legacy_compatible(),
    })
}

fn record_matches(record: &IdempotencyRecord, prepared: &PreparedMessage) -> bool {
    match record.request_fingerprint_version {
        version if version == legacy_request_fingerprint_version() => {
            prepared.legacy_compatible && record.request_hash == prepared.request_hash_v1_hex
        }
        version if version == REQUEST_FINGERPRINT_VERSION_V2 => {
            record.request_hash == prepared.request_hash_v2_hex
        }
        _ => false,
    }
}

fn pg_matches(existing: &ExistingPgMessage, prepared: &PreparedMessage) -> bool {
    match existing.request_fingerprint_version {
        1 => {
            prepared.legacy_compatible
                && existing.request_hash.as_slice() == prepared.request_hash_v1.as_slice()
        }
        2 => existing.request_hash.as_slice() == prepared.request_hash_v2.as_slice(),
        _ => false,
    }
}

fn ttl(store: &MessageStore) -> Duration {
    store.config().idempotency_ttl
}

fn serialize_record(record: &IdempotencyRecord) -> Result<String, ServiceError> {
    serde_json::to_string(record).map_err(|_| ServiceError::Internal)
}

async fn ensure_accepted_marker(
    runtime: &MessageRuntime,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    input: &SendMessageInput,
    record: &IdempotencyRecord,
) -> Result<(), ServiceError> {
    runtime
        .store
        .write_accepted_marker(
            record.message_id,
            &AcceptedMarker {
                room_id,
                sender_id,
                client_msg_id: input.client_msg_id.clone(),
                created_at: record.created_at,
            },
        )
        .await
        .map_err(store_error)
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
                (muted_until IS NOT NULL AND muted_until > now()) AS muted_now \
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
    })
}

async fn pg_existing(
    pool: &PgPool,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
) -> Result<Option<ExistingPgMessage>, ServiceError> {
    let row: Option<(SnowflakeId, chrono::DateTime<Utc>, Vec<u8>, i32)> = sqlx::query_as(
        "SELECT id, created_at, request_hash, request_fingerprint_version FROM messages \
         WHERE room_id = $1 AND sender_id = $2 AND client_msg_id = $3",
    )
    .bind(room_id)
    .bind(sender_id)
    .bind(client_msg_id)
    .fetch_optional(pool)
    .await
    .map_err(ServiceError::from)?;
    Ok(row.map(
        |(id, created_at, request_hash, request_fingerprint_version)| ExistingPgMessage {
            id,
            created_at,
            request_hash,
            request_fingerprint_version,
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
    runtime
        .publisher
        .publish_accepted(room_id, message_id, &envelope)
        .await
        .map_err(publish_error)?;

    // Persist the terminal idempotency state best-effort. If Redis is
    // unavailable here, the message is already in the durable JetStream
    // stream; retries are still deduplicated by prepare/PG. Never turn a
    // successful enqueue into a client-visible failure.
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
    prepared: &PreparedMessage,
) -> Result<AcceptedAck, ServiceError> {
    let snapshot = match permission_snapshot(
        pool,
        sender_id,
        room_id,
        &input.content_type,
        &input.metadata,
        prepared.referenced_file,
    )
    .await
    {
        Ok(snapshot) => snapshot,
        Err(error) => {
            let _ = runtime.store.release_idempotency(key, &raw).await;
            let _ = runtime
                .store
                .delete_accepted_marker(record.message_id)
                .await;
            return Err(error);
        }
    };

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
            let _ = runtime.store.release_idempotency(key, &raw).await;
            let _ = runtime
                .store
                .delete_accepted_marker(record.message_id)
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

    publish_ready(
        runtime, sender_id, room_id, input, prepared, &ready_raw, record,
    )
    .await
}

/// Accept one send request. This is the only path used by public HTTP and the
/// Gateway's internal send RPC. It performs no PostgreSQL message/room writes.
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
    let sender_id = sender.id;
    let prepared = prepare_message(input, sender.platform)?;
    let key = MessageStore::idempotency_key(room_id, sender_id, &input.client_msg_id);
    let lease_ms =
        i64::try_from(runtime.store.config().claim_lease.as_millis()).unwrap_or(i64::MAX);

    for _ in 0..MAX_ACCEPT_ATTEMPTS {
        let existing_idem = runtime
            .store
            .read_idempotency(&key)
            .await
            .map_err(store_error)?;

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

        if let Some(existing) = pg_existing(pool, room_id, sender_id, &input.client_msg_id).await? {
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
                let renewed_raw = serialize_record(&renewed)?;
                if !runtime
                    .store
                    .cas_replace(&key, &raw, &renewed_raw, ttl(&runtime.store))
                    .await
                    .map_err(store_error)?
                {
                    continue;
                }
                if let Err(error) =
                    ensure_accepted_marker(runtime, sender_id, room_id, input, &renewed).await
                {
                    return Err(error);
                }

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
                            &prepared,
                        )
                        .await;
                    }
                    IdempotencyState::Ready => {
                        return publish_ready(
                            runtime,
                            sender_id,
                            room_id,
                            input,
                            &prepared,
                            &renewed_raw,
                            renewed,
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
                let message_id = generator.next()?;
                let event_id = generator.next()?;
                let created_at = Utc::now();
                let now_ms = Utc::now().timestamp_millis();
                let record = IdempotencyRecord {
                    version: 1,
                    state: IdempotencyState::Claimed,
                    request_fingerprint_version: REQUEST_FINGERPRINT_VERSION_V2,
                    request_hash: prepared.request_hash_v2_hex.clone(),
                    message_id,
                    event_id,
                    created_at,
                    claim_token: random_correlation_id(),
                    claim_until_ms: now_ms.saturating_add(lease_ms),
                    room_acl_version: None,
                    sender_membership_epoch: None,
                    accepted_at: None,
                };
                let raw = serialize_record(&record)?;
                if !runtime
                    .store
                    .set_if_absent(&key, &raw, ttl(&runtime.store))
                    .await
                    .map_err(store_error)?
                {
                    continue;
                }
                if let Err(error) =
                    ensure_accepted_marker(runtime, sender_id, room_id, input, &record).await
                {
                    let _ = runtime.store.release_idempotency(&key, &raw).await;
                    return Err(error);
                }
                return complete_claim(
                    runtime, pool, files, &key, raw, record, sender_id, room_id, input, &prepared,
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
    use crate::message_metadata::{request_hash_v1, request_hash_v2, MessageSendMetadata};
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

    fn legacy_record(prepared: &PreparedMessage) -> IdempotencyRecord {
        IdempotencyRecord {
            version: 1,
            state: IdempotencyState::Claimed,
            request_fingerprint_version: 1,
            request_hash: prepared.request_hash_v1_hex.clone(),
            message_id: id(1),
            event_id: id(2),
            created_at: Utc::now(),
            claim_token: "claim".into(),
            claim_until_ms: 0,
            room_acl_version: None,
            sender_membership_epoch: None,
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
        assert!(prepared.legacy_compatible);
        assert!(prepared.referenced_file.is_none());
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
        assert!(!prepared.legacy_compatible);
    }

    #[test]
    fn custom_and_stream_initial_content_are_accepted_and_typing_stays_gated() {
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
        assert!(matches!(typing, Err(ServiceError::InvalidContentType)));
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
    fn versioned_records_compare_their_declared_fingerprint_formula() {
        let prepared = prepare_message(&input("text/plain", "hello", Default::default()), "test")
            .expect("default message");
        let legacy = legacy_record(&prepared);
        assert!(record_matches(&legacy, &prepared));
        let changed = MessageSendMetadata {
            not_offline_push: true,
            ..Default::default()
        };
        let changed_prepared =
            prepare_message(&input("text/plain", "hello", changed), "test").expect("changed");
        assert!(!record_matches(&legacy, &changed_prepared));

        let current = IdempotencyRecord {
            request_fingerprint_version: REQUEST_FINGERPRINT_VERSION_V2,
            request_hash: prepared.request_hash_v2_hex.clone(),
            ..legacy.clone()
        };
        assert!(record_matches(&current, &prepared));
        assert!(!record_matches(&current, &changed_prepared));
    }

    #[test]
    fn legacy_pg_rows_only_match_default_metadata_and_the_v1_hash() {
        let prepared = prepare_message(&input("text/plain", "hello", Default::default()), "test")
            .expect("default message");
        let existing = ExistingPgMessage {
            id: id(1),
            created_at: Utc::now(),
            request_hash: request_hash_v1("text/plain", "hello").to_vec(),
            request_fingerprint_version: 1,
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
        let v2_hash = request_hash_v2("text/plain", "hello", &Default::default());
        let current = ExistingPgMessage {
            request_fingerprint_version: 2,
            request_hash: v2_hash.to_vec(),
            ..existing.clone()
        };
        assert!(pg_matches(&current, &prepared));
        assert!(!pg_matches(
            &ExistingPgMessage {
                request_fingerprint_version: 99,
                ..current
            },
            &prepared
        ));
    }
}
