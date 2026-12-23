//! Stream message append/read state machine. The initial message remains a
//! normal persistent PostgreSQL message; the in-flight packet state is a
//! restart-safe Redis state machine keyed by message_id. Every request first
//! revalidates current membership and message ownership from PostgreSQL.
//!
//! A successful authoritative append publishes `stream.chunk` to the online
//! push stage after the Redis CAS. `end=true` persists the terminal task before
//! returning; the terminal worker publishes `stream.completed` only after the
//! final PostgreSQL transaction commits.

use crate::{
    content::{
        parse_stream_final_content, parse_stream_initial_content, StreamEnvelope, MAX_MESSAGE_BYTES,
    },
    message_pipeline::{
        MessageEnvelope, MessageStreamChunkData, EVENT_STREAM_CHUNK, MESSAGE_SCHEMA_VERSION,
    },
    message_publisher::MessagePublisher,
    message_store::MessageStore,
    service::ServiceError,
};
use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use syncwave_platform::id::{random_correlation_id, IdGenerator, SnowflakeId};

const STREAM_ACTIVE_TIMEOUT_MS: i64 = 10 * 60 * 1_000;
const MAX_APPEND_PACKETS: usize = 256;
const MAX_APPEND_PACKET_BYTES: usize = 65_536;
const MAX_CAS_ATTEMPTS: usize = 32;
const MAX_STATE_INIT_ATTEMPTS: usize = 8;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StreamAppendInput {
    pub(crate) start_index: u64,
    pub(crate) packets: Vec<String>,
    pub(crate) end: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct StreamReadView {
    pub(crate) message_id: SnowflakeId,
    pub(crate) room_id: SnowflakeId,
    pub(crate) room_seq: i64,
    pub(crate) sender_id: SnowflakeId,
    pub(crate) client_msg_id: String,
    pub(crate) start_index: u64,
    pub(crate) next_index: u64,
    pub(crate) packets: Vec<String>,
    pub(crate) end_received: bool,
    pub(crate) completed: bool,
    pub(crate) deadline_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) message_version: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) change_cursor: Option<i64>,
    pub(crate) room_acl_version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StreamBatch {
    start_index: u64,
    len: u64,
    end: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StreamState {
    version: u8,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    kind: String,
    content: String,
    packets: Vec<String>,
    next_index: u64,
    batches: Vec<StreamBatch>,
    end_received: bool,
    deadline_at_ms: i64,
    base_message_version: i64,
    #[serde(default)]
    ended_at_ms: Option<i64>,
    #[serde(default)]
    terminal_scheduled: bool,
}

#[derive(Debug, sqlx::FromRow)]
struct StreamMessage {
    id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    content_type: String,
    content: String,
    version: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    recalled_at: Option<DateTime<Utc>>,
}

struct StreamAccess {
    message: StreamMessage,
    acl_version: i64,
}

#[derive(Debug, PartialEq, Eq)]
enum AppendOutcome {
    NoOp,
    Updated(StreamState),
}

fn state_key(message_id: SnowflakeId) -> String {
    format!("syncwave:message:stream:{message_id}")
}

fn schedule_value(state: &StreamState) -> String {
    if state.terminal_scheduled {
        return "end".to_string();
    }
    if state.end_received {
        return "end".to_string();
    }
    state.deadline_at_ms.to_string()
}

fn state_db_error(_error: sqlx::Error) -> ServiceError {
    tracing::error!(code = "message_stream_state_store_error");
    ServiceError::MessageStateUnavailable
}

fn check_state_shape(state: &StreamState) -> Result<(), ServiceError> {
    if state.version != 1 {
        return Err(ServiceError::MessageStateUnavailable);
    }
    if state.base_message_version <= 0 || state.deadline_at_ms <= 0 {
        return Err(ServiceError::MessageStateUnavailable);
    }
    let packet_count =
        u64::try_from(state.packets.len()).map_err(|_| ServiceError::MessageStateUnavailable)?;
    if state.next_index != packet_count {
        return Err(ServiceError::MessageStateUnavailable);
    }
    for batch in &state.batches {
        let end = batch
            .start_index
            .checked_add(batch.len)
            .ok_or(ServiceError::MessageStateUnavailable)?;
        if end > state.next_index {
            return Err(ServiceError::MessageStateUnavailable);
        }
    }
    if stream_envelope_size(&state.kind, &state.content, &state.packets)
        .map_err(|_| ServiceError::MessageStateUnavailable)?
        > MAX_MESSAGE_BYTES
    {
        return Err(ServiceError::MessageStateUnavailable);
    }
    Ok(())
}

fn check_state(state: &StreamState, message: &StreamMessage) -> Result<(), ServiceError> {
    check_state_shape(state)?;
    if state.message_id != message.id
        || state.room_id != message.room_id
        || state.room_seq != message.room_seq
        || state.sender_id != message.sender_id
        || state.client_msg_id != message.client_msg_id
        || i64::from(message.version) < state.base_message_version
    {
        return Err(ServiceError::MessageStateUnavailable);
    }
    Ok(())
}

fn parse_state(raw: &str, message: &StreamMessage) -> Result<StreamState, ServiceError> {
    let state: StreamState =
        serde_json::from_str(raw).map_err(|_| ServiceError::MessageStateUnavailable)?;
    check_state(&state, message)?;
    Ok(state)
}

fn initial_state(message: &StreamMessage) -> Result<StreamState, ServiceError> {
    if message.content_type != "stream" {
        return Err(ServiceError::InvalidRequest);
    }
    let envelope = parse_stream_initial_content(&message.content)
        .map_err(|_| ServiceError::MessageStateUnavailable)?;
    let deadline_at_ms = message
        .created_at
        .timestamp_millis()
        .checked_add(STREAM_ACTIVE_TIMEOUT_MS)
        .ok_or(ServiceError::MessageStateUnavailable)?;
    Ok(StreamState {
        version: 1,
        message_id: message.id,
        room_id: message.room_id,
        room_seq: message.room_seq,
        sender_id: message.sender_id,
        client_msg_id: message.client_msg_id.clone(),
        kind: envelope.kind,
        content: envelope.content,
        packets: Vec::new(),
        next_index: 0,
        batches: Vec::new(),
        end_received: false,
        deadline_at_ms,
        base_message_version: i64::from(message.version),
        ended_at_ms: None,
        terminal_scheduled: false,
    })
}

async fn initial_or_final_state(
    pool: &PgPool,
    message: &StreamMessage,
) -> Result<StreamState, ServiceError> {
    if message.content_type != "stream" {
        return Err(ServiceError::InvalidRequest);
    }
    if message.version > 1 {
        let envelope = parse_stream_final_content(&message.content)
            .map_err(|_| ServiceError::MessageStateUnavailable)?;
        let next_index = u64::try_from(envelope.packets.len())
            .map_err(|_| ServiceError::MessageStateUnavailable)?;
        let deadline_at_ms = message
            .created_at
            .timestamp_millis()
            .checked_add(STREAM_ACTIVE_TIMEOUT_MS)
            .ok_or(ServiceError::MessageStateUnavailable)?;
        return Ok(StreamState {
            version: 1,
            message_id: message.id,
            room_id: message.room_id,
            room_seq: message.room_seq,
            sender_id: message.sender_id,
            client_msg_id: message.client_msg_id.clone(),
            kind: envelope.kind,
            content: envelope.content,
            packets: envelope.packets,
            next_index,
            batches: Vec::new(),
            end_received: true,
            deadline_at_ms,
            base_message_version: i64::from(message.version) - 1,
            ended_at_ms: Some(message.updated_at.timestamp_millis()),
            terminal_scheduled: true,
        });
    }
    let completed_task: Option<(String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT final_content, stream_completed_at \
         FROM message_stream_terminal_tasks \
         WHERE message_id = $1 AND base_message_version = $2",
    )
    .bind(message.id)
    .bind(message.version)
    .fetch_optional(pool)
    .await
    .map_err(state_db_error)?;
    let Some((final_content, completed_at)) = completed_task else {
        return initial_state(message);
    };
    let envelope = parse_stream_final_content(&final_content)
        .map_err(|_| ServiceError::MessageStateUnavailable)?;
    let next_index =
        u64::try_from(envelope.packets.len()).map_err(|_| ServiceError::MessageStateUnavailable)?;
    let deadline_at_ms = message
        .created_at
        .timestamp_millis()
        .checked_add(STREAM_ACTIVE_TIMEOUT_MS)
        .ok_or(ServiceError::MessageStateUnavailable)?;
    Ok(StreamState {
        version: 1,
        message_id: message.id,
        room_id: message.room_id,
        room_seq: message.room_seq,
        sender_id: message.sender_id,
        client_msg_id: message.client_msg_id.clone(),
        kind: envelope.kind,
        content: envelope.content,
        packets: envelope.packets,
        next_index,
        batches: Vec::new(),
        end_received: true,
        deadline_at_ms,
        base_message_version: i64::from(message.version),
        ended_at_ms: Some(completed_at.timestamp_millis()),
        terminal_scheduled: true,
    })
}

async fn active_membership(
    pool: &PgPool,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<(i64, i64, i64), ServiceError> {
    let room: Option<(String, i64)> =
        sqlx::query_as("SELECT status, acl_version FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_optional(pool)
            .await
            .map_err(state_db_error)?;
    let Some((status, acl_version)) = room else {
        return Err(ServiceError::MessageNotFound);
    };
    if status != "active" {
        return Err(ServiceError::NotRoomMember);
    }
    let member: Option<(i64, i64)> = sqlx::query_as(
        "SELECT join_seq, min_seq FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(state_db_error)?;
    let Some((join_seq, min_seq)) = member else {
        return Err(ServiceError::NotRoomMember);
    };
    Ok((acl_version, join_seq, min_seq))
}

async fn pending_message_error(
    pool: &PgPool,
    store: &MessageStore,
    user_id: SnowflakeId,
    message_id: SnowflakeId,
    for_append: bool,
) -> Result<(), ServiceError> {
    let Some(marker) = store.accepted_marker(message_id).await? else {
        return Err(ServiceError::MessageNotFound);
    };
    active_membership(pool, marker.room_id, user_id).await?;
    if for_append && marker.sender_id != user_id {
        return Err(ServiceError::StreamForbidden);
    }
    Err(ServiceError::MessagePendingPersistence)
}

async fn load_access(
    pool: &PgPool,
    store: &MessageStore,
    user_id: SnowflakeId,
    message_id: SnowflakeId,
    for_append: bool,
) -> Result<StreamAccess, ServiceError> {
    let message: Option<StreamMessage> = sqlx::query_as(
        "SELECT id, room_id, room_seq, sender_id, client_msg_id, content_type, \
                content, version, created_at, updated_at, recalled_at \
         FROM messages WHERE id = $1",
    )
    .bind(message_id)
    .fetch_optional(pool)
    .await
    .map_err(state_db_error)?;
    let Some(message) = message else {
        pending_message_error(pool, store, user_id, message_id, for_append).await?;
        return Err(ServiceError::MessageNotFound);
    };
    let (acl_version, join_seq, min_seq) =
        active_membership(pool, message.room_id, user_id).await?;
    if for_append && message.sender_id != user_id {
        return Err(ServiceError::StreamForbidden);
    }
    let user_deleted: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM message_user_deletions \
         WHERE user_id = $1 AND message_id = $2)",
    )
    .bind(user_id)
    .bind(message_id)
    .fetch_one(pool)
    .await
    .map_err(state_db_error)?;
    if user_deleted {
        return Err(ServiceError::MessageNotFound);
    }
    let effective_min = join_seq.max(min_seq);
    if message.room_seq <= effective_min {
        return Err(ServiceError::MessageNotVisible);
    }
    if message.recalled_at.is_some() || message.content_type != "stream" {
        return Err(ServiceError::MessageNotFound);
    }
    Ok(StreamAccess {
        message,
        acl_version,
    })
}

async fn load_or_initialize_state(
    pool: &PgPool,
    store: &MessageStore,
    message: &StreamMessage,
) -> Result<(String, StreamState), ServiceError> {
    let key = state_key(message.id);
    let ttl = store.config().idempotency_ttl;
    for _ in 0..MAX_STATE_INIT_ATTEMPTS {
        if let Some(raw) = store.get_raw(&key).await? {
            let state = parse_state(&raw, message)?;
            return Ok((raw, state));
        }
        let initial = initial_or_final_state(pool, message).await?;
        let raw =
            serde_json::to_string(&initial).map_err(|_| ServiceError::MessageStateUnavailable)?;
        if store
            .set_if_absent_stream_state(
                &key,
                &raw,
                ttl,
                &message.id.to_string(),
                &schedule_value(&initial),
            )
            .await?
        {
            return Ok((raw, initial));
        }
    }
    Err(ServiceError::MessageStateUnavailable)
}

fn stream_envelope_size(
    kind: &str,
    content: &str,
    packets: &[String],
) -> Result<usize, ServiceError> {
    let envelope = StreamEnvelope {
        kind: kind.to_string(),
        content: content.to_string(),
        packets: packets.to_vec(),
        end: true,
    };
    serde_json::to_string(&envelope)
        .map(|raw| raw.len())
        .map_err(|_| ServiceError::Internal)
}

fn final_content(state: &StreamState) -> Result<String, ServiceError> {
    let envelope = StreamEnvelope {
        kind: state.kind.clone(),
        content: state.content.clone(),
        packets: state.packets.clone(),
        end: true,
    };
    let raw = serde_json::to_string(&envelope).map_err(|_| ServiceError::Internal)?;
    if raw.len() > MAX_MESSAGE_BYTES {
        return Err(ServiceError::PayloadTooLarge);
    }
    Ok(raw)
}

fn validate_append_input(input: &StreamAppendInput) -> Result<(), ServiceError> {
    if input.packets.len() > MAX_APPEND_PACKETS {
        return Err(ServiceError::PayloadTooLarge);
    }
    let packet_bytes = input
        .packets
        .iter()
        .try_fold(0usize, |total, packet| total.checked_add(packet.len()));
    match packet_bytes {
        Some(bytes) if bytes <= MAX_APPEND_PACKET_BYTES => {}
        Some(_) | None => return Err(ServiceError::PayloadTooLarge),
    }
    if !input.end && input.packets.is_empty() {
        return Err(ServiceError::InvalidRequest);
    }
    Ok(())
}

fn append_transition(
    mut state: StreamState,
    input: &StreamAppendInput,
    now_ms: i64,
) -> Result<AppendOutcome, ServiceError> {
    let packet_count =
        u64::try_from(input.packets.len()).map_err(|_| ServiceError::InvalidRequest)?;
    let start_index = input.start_index;
    if state.batches.iter().any(|batch| {
        batch.start_index == start_index && batch.len == packet_count && batch.end == input.end
    }) {
        let start =
            usize::try_from(start_index).map_err(|_| ServiceError::StreamPositionConflict)?;
        let end = start
            .checked_add(input.packets.len())
            .ok_or(ServiceError::StreamPositionConflict)?;
        if end <= state.packets.len() && state.packets[start..end] == input.packets[..] {
            return Ok(AppendOutcome::NoOp);
        }
        return Err(ServiceError::StreamPositionConflict);
    }
    if start_index != state.next_index {
        return Err(ServiceError::StreamPositionConflict);
    }
    if state.end_received {
        return Err(ServiceError::StreamEnded);
    }
    if now_ms >= state.deadline_at_ms {
        return Err(ServiceError::StreamExpired);
    }
    let start = usize::try_from(start_index).map_err(|_| ServiceError::StreamPositionConflict)?;
    if start != state.packets.len() {
        return Err(ServiceError::MessageStateUnavailable);
    }
    let mut combined = state.packets.clone();
    combined.extend(input.packets.iter().cloned());
    if stream_envelope_size(&state.kind, &state.content, &combined)? > MAX_MESSAGE_BYTES {
        return Err(ServiceError::PayloadTooLarge);
    }
    state.packets = combined;
    state.next_index = state
        .next_index
        .checked_add(packet_count)
        .ok_or(ServiceError::PayloadTooLarge)?;
    state.batches.push(StreamBatch {
        start_index,
        len: packet_count,
        end: input.end,
    });
    state.end_received = input.end;
    if input.end {
        state.ended_at_ms = Some(now_ms);
    }
    state.deadline_at_ms = now_ms
        .checked_add(STREAM_ACTIVE_TIMEOUT_MS)
        .ok_or(ServiceError::Internal)?;
    Ok(AppendOutcome::Updated(state))
}

pub(crate) async fn append_stream(
    pool: &PgPool,
    store: &MessageStore,
    publisher: &MessagePublisher,
    generator: &IdGenerator,
    user_id: SnowflakeId,
    message_id: SnowflakeId,
    input: &StreamAppendInput,
) -> Result<(), ServiceError> {
    validate_append_input(input)?;
    let access = load_access(pool, store, user_id, message_id, true).await?;
    let key = state_key(message_id);
    let ttl = store.config().idempotency_ttl;
    let schedule_field = message_id.to_string();
    for _ in 0..MAX_CAS_ATTEMPTS {
        let (raw, state) = load_or_initialize_state(pool, store, &access.message).await?;
        let ended_before = if state.end_received {
            Some(state.clone())
        } else {
            None
        };
        let now_ms = Utc::now().timestamp_millis();
        let next_state = match append_transition(state, input, now_ms)? {
            AppendOutcome::NoOp => {
                if let Some(ended) = ended_before {
                    ensure_terminal_task(
                        pool,
                        store,
                        &key,
                        &raw,
                        &ended,
                        &schedule_field,
                        &schedule_value(&ended),
                    )
                    .await?;
                }
                return Ok(());
            }
            AppendOutcome::Updated(state) => state,
        };
        let next_raw = serde_json::to_string(&next_state)
            .map_err(|_| ServiceError::MessageStateUnavailable)?;
        if store
            .cas_replace_stream_state(
                &key,
                &raw,
                &next_raw,
                ttl,
                &schedule_field,
                &schedule_value(&next_state),
            )
            .await?
        {
            publish_stream_chunk(publisher, generator, &access, input).await;
            if next_state.end_received {
                ensure_terminal_task(
                    pool,
                    store,
                    &key,
                    &next_raw,
                    &next_state,
                    &schedule_field,
                    &schedule_value(&next_state),
                )
                .await?;
            }
            return Ok(());
        }
    }
    Err(ServiceError::MessageInProgress)
}

async fn publish_stream_chunk(
    publisher: &MessagePublisher,
    generator: &IdGenerator,
    access: &StreamAccess,
    input: &StreamAppendInput,
) {
    let event_id = match generator.next() {
        Ok(event_id) => event_id,
        Err(_) => {
            tracing::warn!(code = "message_stream_chunk_event_id_failed");
            return;
        }
    };
    let envelope = MessageEnvelope {
        schema_version: MESSAGE_SCHEMA_VERSION,
        event_id,
        event_type: EVENT_STREAM_CHUNK.to_string(),
        occurred_at: Utc::now(),
        trace_id: random_correlation_id(),
        data: MessageStreamChunkData {
            message_id: access.message.id,
            room_id: access.message.room_id,
            room_seq: access.message.room_seq,
            sender_id: access.message.sender_id,
            client_msg_id: access.message.client_msg_id.clone(),
            start_index: input.start_index,
            packets: input.packets.clone(),
            end: input.end,
            room_acl_version: access.acl_version,
        },
    };
    if let Err(error) = publisher
        .publish_push(access.message.room_id, &envelope)
        .await
    {
        tracing::warn!(
            code = "message_stream_chunk_publish_failed",
            message_id = %access.message.id,
            reason = ?error
        );
    }
}

async fn ensure_terminal_task(
    pool: &PgPool,
    store: &MessageStore,
    key: &str,
    raw: &str,
    state: &StreamState,
    schedule_field: &str,
    observed_schedule: &str,
) -> Result<bool, ServiceError> {
    if state.terminal_scheduled {
        let _ = store
            .delete_stream_schedule_if_value(schedule_field, observed_schedule)
            .await;
        return Ok(true);
    }
    let now_ms = Utc::now().timestamp_millis();
    if !state.end_received && now_ms < state.deadline_at_ms {
        return Ok(false);
    }
    let final_content = final_content(state)?;
    let completed_at_ms = state.ended_at_ms.unwrap_or(if state.end_received {
        now_ms
    } else {
        state.deadline_at_ms
    });
    let completed_at = Utc
        .timestamp_millis_opt(completed_at_ms)
        .single()
        .ok_or(ServiceError::MessageStateUnavailable)?;
    let base_message_version = i32::try_from(state.base_message_version)
        .map_err(|_| ServiceError::MessageStateUnavailable)?;
    sqlx::query(
        "INSERT INTO message_stream_terminal_tasks \
         (message_id, room_id, sender_id, client_msg_id, final_content, \
          base_message_version, stream_completed_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         ON CONFLICT (message_id) DO NOTHING",
    )
    .bind(state.message_id)
    .bind(state.room_id)
    .bind(state.sender_id)
    .bind(&state.client_msg_id)
    .bind(&final_content)
    .bind(base_message_version)
    .bind(completed_at)
    .execute(pool)
    .await
    .map_err(state_db_error)?;
    let mut next_state = state.clone();
    next_state.terminal_scheduled = true;
    let next_raw =
        serde_json::to_string(&next_state).map_err(|_| ServiceError::MessageStateUnavailable)?;
    if store
        .cas_replace(key, raw, &next_raw, store.config().idempotency_ttl)
        .await?
    {
        let _ = store
            .delete_stream_schedule_if_value(schedule_field, observed_schedule)
            .await;
    }
    Ok(true)
}

pub(crate) async fn read_stream(
    pool: &PgPool,
    store: &MessageStore,
    user_id: SnowflakeId,
    message_id: SnowflakeId,
    start_index: Option<u64>,
    limit: Option<u64>,
) -> Result<StreamReadView, ServiceError> {
    let start_index = start_index.unwrap_or(0);
    let limit = limit.unwrap_or(MAX_APPEND_PACKETS as u64);
    if !(1..=MAX_APPEND_PACKETS as u64).contains(&limit) {
        return Err(ServiceError::InvalidRequest);
    }
    let access = load_access(pool, store, user_id, message_id, false).await?;
    let (_, state) = load_or_initialize_state(pool, store, &access.message).await?;
    if start_index > state.next_index {
        return Err(ServiceError::InvalidRequest);
    }
    let start = usize::try_from(start_index).map_err(|_| ServiceError::InvalidRequest)?;
    let count = usize::try_from(limit).map_err(|_| ServiceError::InvalidRequest)?;
    let end = start.saturating_add(count).min(state.packets.len());
    if start > state.packets.len() {
        return Err(ServiceError::InvalidRequest);
    }
    let packets = state.packets[start..end].to_vec();
    let now_ms = Utc::now().timestamp_millis();
    let deadline_at = Utc
        .timestamp_millis_opt(state.deadline_at_ms)
        .single()
        .ok_or(ServiceError::MessageStateUnavailable)?;
    let completed = i64::from(access.message.version) > state.base_message_version;
    let (message_version, change_cursor) = if completed {
        parse_stream_final_content(&access.message.content)
            .map_err(|_| ServiceError::MessageStateUnavailable)?;
        let cursor: Option<i64> = sqlx::query_scalar(
            "SELECT change_seq FROM room_events \
             WHERE room_id = $1 AND message_id = $2 AND message_version = $3 \
             ORDER BY change_seq DESC LIMIT 1",
        )
        .bind(state.room_id)
        .bind(state.message_id)
        .bind(access.message.version)
        .fetch_optional(pool)
        .await
        .map_err(state_db_error)?;
        (
            Some(i64::from(access.message.version)),
            Some(cursor.ok_or(ServiceError::MessageStateUnavailable)?),
        )
    } else {
        (None, None)
    };
    Ok(StreamReadView {
        message_id: state.message_id,
        room_id: state.room_id,
        room_seq: state.room_seq,
        sender_id: state.sender_id,
        client_msg_id: state.client_msg_id,
        start_index,
        next_index: state.next_index,
        packets,
        end_received: state.end_received || completed || now_ms >= state.deadline_at_ms,
        completed,
        deadline_at,
        message_version,
        change_cursor,
        room_acl_version: access.acl_version,
    })
}

pub(crate) async fn schedule_due_terminal_tasks(
    pool: &PgPool,
    store: &MessageStore,
) -> Result<usize, ServiceError> {
    let entries = store.stream_schedule_entries().await?;
    let now_ms = Utc::now().timestamp_millis();
    let mut scheduled = 0;
    for (field, observed) in entries {
        let due = observed == "end"
            || observed
                .parse::<i64>()
                .map(|deadline| deadline <= now_ms)
                .unwrap_or(false);
        if !due {
            continue;
        }
        let message_id = match field.parse::<SnowflakeId>() {
            Ok(message_id) => message_id,
            Err(_) => {
                tracing::warn!(code = "message_stream_terminal_schedule_invalid");
                continue;
            }
        };
        let key = state_key(message_id);
        let Some(raw) = store.get_raw(&key).await? else {
            store
                .delete_stream_schedule_if_value(&field, &observed)
                .await?;
            continue;
        };
        let state: StreamState = match serde_json::from_str(&raw) {
            Ok(state) => state,
            Err(_) => {
                tracing::warn!(
                    code = "message_stream_terminal_state_corrupt",
                    message_id = %message_id
                );
                continue;
            }
        };
        if check_state_shape(&state).is_err() || state.message_id != message_id {
            tracing::warn!(
                code = "message_stream_terminal_state_corrupt",
                message_id = %message_id
            );
            continue;
        }
        if state.terminal_scheduled {
            store
                .delete_stream_schedule_if_value(&field, &observed)
                .await?;
            continue;
        }
        if ensure_terminal_task(pool, store, &key, &raw, &state, &field, &observed).await? {
            scheduled += 1;
        }
    }
    Ok(scheduled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    fn state() -> StreamState {
        StreamState {
            version: 1,
            message_id: id(100),
            room_id: id(200),
            room_seq: 1,
            sender_id: id(300),
            client_msg_id: "stream-1".to_string(),
            kind: "markdown".to_string(),
            content: String::new(),
            packets: Vec::new(),
            next_index: 0,
            batches: Vec::new(),
            end_received: false,
            deadline_at_ms: 1_000_000,
            base_message_version: 1,
            ended_at_ms: None,
            terminal_scheduled: false,
        }
    }

    fn input(start_index: u64, packets: &[&str], end: bool) -> StreamAppendInput {
        StreamAppendInput {
            start_index,
            packets: packets.iter().map(|value| (*value).to_string()).collect(),
            end,
        }
    }

    #[test]
    fn append_is_contiguous_idempotent_and_rejects_replayed_conflicts() {
        let first = input(0, &["hello"], false);
        let AppendOutcome::Updated(state) =
            append_transition(state(), &first, 900).expect("first append")
        else {
            panic!("first append must update state");
        };
        assert_eq!(state.next_index, 1);
        assert_eq!(state.packets, vec!["hello"]);
        assert_eq!(state.batches.len(), 1);
        assert_eq!(state.deadline_at_ms, 900 + STREAM_ACTIVE_TIMEOUT_MS);

        assert_eq!(
            append_transition(state.clone(), &first, 999).expect("idempotent replay"),
            AppendOutcome::NoOp
        );
        assert!(matches!(
            append_transition(state.clone(), &input(0, &["other"], false), 999),
            Err(ServiceError::StreamPositionConflict)
        ));
        assert!(matches!(
            append_transition(state.clone(), &input(2, &["gap"], false), 999),
            Err(ServiceError::StreamPositionConflict)
        ));
        assert!(matches!(
            append_transition(state.clone(), &input(0, &["hello", "!"], false), 999),
            Err(ServiceError::StreamPositionConflict)
        ));
        let AppendOutcome::Updated(state) =
            append_transition(state, &input(1, &[" world"], true), 999).expect("end append")
        else {
            panic!("second append must update state");
        };
        assert!(state.end_received);
        assert_eq!(state.next_index, 2);
        assert!(matches!(
            append_transition(state.clone(), &input(2, &["late"], false), 1_000),
            Err(ServiceError::StreamEnded)
        ));
        assert_eq!(
            append_transition(state.clone(), &input(1, &[" world"], true), 1_000)
                .expect("end retry"),
            AppendOutcome::NoOp
        );
    }

    #[test]
    fn append_rejects_after_deadline_but_can_retry_before_and_after_end() {
        assert!(matches!(
            append_transition(state(), &input(0, &["late"], false), 1_000_000),
            Err(ServiceError::StreamExpired)
        ));
        let AppendOutcome::Updated(state) =
            append_transition(state(), &input(0, &["a"], false), 999).expect("append")
        else {
            panic!("append must update state");
        };
        let AppendOutcome::Updated(state) =
            append_transition(state, &input(1, &["b"], false), 1_000).expect("append")
        else {
            panic!("append must update state");
        };
        assert_eq!(
            append_transition(state, &input(1, &["b"], false), 2_000_000).expect("replay"),
            AppendOutcome::NoOp
        );
    }

    #[test]
    fn empty_end_is_allowed_and_idempotent() {
        let end = input(0, &[], true);
        let AppendOutcome::Updated(state) =
            append_transition(state(), &end, 999).expect("empty end")
        else {
            panic!("empty end must update state");
        };
        assert!(state.end_received);
        assert_eq!(state.next_index, 0);
        assert_eq!(
            append_transition(state.clone(), &end, 1_000).expect("empty end retry"),
            AppendOutcome::NoOp
        );
        assert!(matches!(
            append_transition(state, &input(0, &[], false), 1_000),
            Err(ServiceError::StreamEnded)
        ));
    }

    #[test]
    fn append_input_and_final_envelope_limits_are_enforced() {
        assert!(matches!(
            validate_append_input(&input(0, &[], false)),
            Err(ServiceError::InvalidRequest)
        ));
        assert!(validate_append_input(&input(0, &[""], true)).is_ok());
        let too_many = vec!["x".to_string(); MAX_APPEND_PACKETS + 1];
        assert!(matches!(
            validate_append_input(&StreamAppendInput {
                start_index: 0,
                packets: too_many,
                end: false,
            }),
            Err(ServiceError::PayloadTooLarge)
        ));
        let oversized = vec!["x".repeat(MAX_APPEND_PACKET_BYTES + 1)];
        assert!(matches!(
            validate_append_input(&StreamAppendInput {
                start_index: 0,
                packets: oversized,
                end: false,
            }),
            Err(ServiceError::PayloadTooLarge)
        ));

        let large_state = StreamState {
            content: "prefix".to_string(),
            ..state()
        };
        let near_limit = input(0, &[&"x".repeat(65_500)], false);
        assert!(matches!(
            append_transition(large_state, &near_limit, 999),
            Err(ServiceError::PayloadTooLarge)
        ));
    }

    #[test]
    fn malformed_or_mismatched_redis_state_fails_closed() {
        let message = StreamMessage {
            id: id(100),
            room_id: id(200),
            room_seq: 1,
            sender_id: id(300),
            client_msg_id: "stream-1".to_string(),
            content_type: "stream".to_string(),
            content: "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}"
                .to_string(),
            version: 1,
            created_at: Utc.timestamp_millis_opt(1).single().expect("timestamp"),
            updated_at: Utc.timestamp_millis_opt(1).single().expect("timestamp"),
            recalled_at: None,
        };
        assert!(parse_state("not json", &message).is_err());
        let wrong = StreamState {
            message_id: id(101),
            ..state()
        };
        assert!(check_state(&wrong, &message).is_err());
        let mut wrong_next = state();
        wrong_next.next_index = 4;
        assert!(check_state(&wrong_next, &message).is_err());
    }
}
