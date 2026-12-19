//! `realtime-push`: consumes the message pipeline `to_push` shard stream and
//! delivers v5 message frames to online Gateway nodes through Core NATS
//! `delivery.node.<node_id>`.
//!
//! The worker never touches a business database. Membership comes from the
//! Collaboration `membership-snapshot` internal API (bounded cache, ACL version
//! gate), online targets come from the existing Realtime Redis connection
//! leases, and shard ownership is a Redis string key with TTL + token-CAS
//! heartbeat.
//!
//! For eligible persistent `message.created` events it also publishes durable
//! `notification.offline_push` intents after online node delivery, using the
//! deterministic `offline_push:{message_id}:{target_user_id}` message ID.

use crate::{
    config::PushConfig,
    internal::{CollaborationClient, MembershipSnapshot},
    lease::{load_targets_with, ConnectionLease},
    message_metadata::MessageMetadata,
    offline_intent::{self, OfflineIntent, OfflineIntentContext},
    protocol::{
        self, MessageCreatedFrameData, MessageEphemeralFrameData, MessageUpdatedFrameData,
        StreamChunkFrameData, StreamCompletedFrameData,
    },
    push_redis::PushRedis,
    shard::{
        push_consumer, push_dlq_subject, push_owner_key, push_subject, shard_for_room,
        supported_message_schema_version, STREAM_MESSAGE_DLQ, STREAM_MESSAGE_TO_PUSH,
    },
};
use async_nats::{
    jetstream::{
        self,
        consumer::{pull, AckPolicy, PullConsumer},
        AckKind,
    },
    HeaderMap,
};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const FETCH_EXPIRES: Duration = Duration::from_secs(2);
const FETCH_ERROR_BACKOFF: Duration = Duration::from_millis(500);
const NAK_DELAY: Duration = Duration::from_secs(1);
const DLQ_PUBLISH_TIMEOUT: Duration = Duration::from_secs(5);
const NOTIFICATION_INTENT_PUBLISH_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_DRAIN: Duration = Duration::from_secs(10);
const METRICS_INTERVAL: Duration = Duration::from_secs(30);
const MEMBERSHIP_CACHE_ROOMS_PER_SHARD: usize = 64;

// ---------------------------------------------------------------------------
// Low-cardinality worker metrics (emitted as structured JSON log fields; no
// message content, tokens or passwords ever enter these fields).
// ---------------------------------------------------------------------------

#[derive(Default)]
struct PushMetrics {
    snapshot_cache_hits: AtomicU64,
    snapshot_fetches: AtomicU64,
    snapshot_failures: AtomicU64,
    snapshot_version_rejections: AtomicU64,
    snapshot_room_mismatches: AtomicU64,
    snapshot_max_age_ms: AtomicU64,
    snapshot_cache_evictions: AtomicU64,
    events_created: AtomicU64,
    events_ephemeral: AtomicU64,
    events_updated: AtomicU64,
    events_stream_chunk: AtomicU64,
    events_stream_completed: AtomicU64,
    events_processed: AtomicU64,
    events_no_targets: AtomicU64,
    target_connections: AtomicU64,
    node_publishes: AtomicU64,
    node_publish_failures: AtomicU64,
    core_flush_failures: AtomicU64,
    membership_failures: AtomicU64,
    lease_lookup_failures: AtomicU64,
    lease_lookup_us_total: AtomicU64,
    lease_lookup_samples: AtomicU64,
    node_encoding_us_total: AtomicU64,
    node_encoding_samples: AtomicU64,
    online_publish_us_total: AtomicU64,
    online_publish_samples: AtomicU64,
    poison_events: AtomicU64,
    retryable_events: AtomicU64,
    retry_exhausted_events: AtomicU64,
    dlq_published: AtomicU64,
    dlq_failures: AtomicU64,
    ack_failures: AtomicU64,
    nak_failures: AtomicU64,
    fetch_failures: AtomicU64,
    ownership_conflicts: AtomicU64,
    ownership_lost: AtomicU64,
    offline_intent_events: AtomicU64,
    offline_intent_targets: AtomicU64,
    offline_intents_published: AtomicU64,
    offline_intent_failures: AtomicU64,
}

impl PushMetrics {
    fn inc(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }

    fn record_elapsed(counter: &AtomicU64, started: Instant) {
        let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        counter.fetch_add(micros, Ordering::Relaxed);
    }

    fn record_snapshot_age(&self, age: Duration) {
        let millis = u64::try_from(age.as_millis()).unwrap_or(u64::MAX);
        self.snapshot_max_age_ms
            .fetch_max(millis, Ordering::Relaxed);
    }

    fn log(&self) {
        let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        tracing::info!(
            code = "message_push_metrics",
            snapshot_cache_hits = load(&self.snapshot_cache_hits),
            snapshot_fetches = load(&self.snapshot_fetches),
            snapshot_failures = load(&self.snapshot_failures),
            snapshot_version_rejections = load(&self.snapshot_version_rejections),
            snapshot_room_mismatches = load(&self.snapshot_room_mismatches),
            snapshot_max_age_ms = load(&self.snapshot_max_age_ms),
            snapshot_cache_evictions = load(&self.snapshot_cache_evictions),
            events_created = load(&self.events_created),
            events_ephemeral = load(&self.events_ephemeral),
            events_updated = load(&self.events_updated),
            events_stream_chunk = load(&self.events_stream_chunk),
            events_stream_completed = load(&self.events_stream_completed),
            events_processed = load(&self.events_processed),
            events_no_targets = load(&self.events_no_targets),
            target_connections = load(&self.target_connections),
            node_publishes = load(&self.node_publishes),
            node_publish_failures = load(&self.node_publish_failures),
            core_flush_failures = load(&self.core_flush_failures),
            membership_failures = load(&self.membership_failures),
            lease_lookup_failures = load(&self.lease_lookup_failures),
            lease_lookup_us_total = load(&self.lease_lookup_us_total),
            lease_lookup_samples = load(&self.lease_lookup_samples),
            node_encoding_us_total = load(&self.node_encoding_us_total),
            node_encoding_samples = load(&self.node_encoding_samples),
            online_publish_us_total = load(&self.online_publish_us_total),
            online_publish_samples = load(&self.online_publish_samples),
            poison_events = load(&self.poison_events),
            retryable_events = load(&self.retryable_events),
            retry_exhausted_events = load(&self.retry_exhausted_events),
            dlq_published = load(&self.dlq_published),
            dlq_failures = load(&self.dlq_failures),
            ack_failures = load(&self.ack_failures),
            nak_failures = load(&self.nak_failures),
            fetch_failures = load(&self.fetch_failures),
            ownership_conflicts = load(&self.ownership_conflicts),
            ownership_lost = load(&self.ownership_lost),
            offline_intent_events = load(&self.offline_intent_events),
            offline_intent_targets = load(&self.offline_intent_targets),
            offline_intents_published = load(&self.offline_intents_published),
            offline_intent_failures = load(&self.offline_intent_failures),
        );
    }
}

// ---------------------------------------------------------------------------
// Envelope and frame data parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PushEnvelope {
    schema_version: u32,
    event_id: SnowflakeId,
    event_type: String,
    #[serde(rename = "occurred_at")]
    _occurred_at: DateTime<Utc>,
    #[serde(rename = "trace_id")]
    _trace_id: String,
    data: Value,
}

/// `message.created` input. Extra accepted fields (`request_hash`,
/// `sender_membership_epoch`, ...) are intentionally ignored and never forwarded
/// to clients.
#[derive(Debug, Deserialize)]
struct CreatedEventData {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    message_version: i64,
    content_type: String,
    content: String,
    created_at: DateTime<Utc>,
    room_acl_version: i64,
    #[serde(default)]
    metadata: MessageMetadata,
}

/// `message.ephemeral` input for online-only, non-history and Typing messages.
/// Internal extras (`request_hash`, `sender_membership_epoch`,
/// `request_fingerprint_version`, `client_flags`) are intentionally ignored.
#[derive(Debug, Deserialize)]
struct EphemeralEventData {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: String,
    content_type: String,
    content: String,
    created_at: DateTime<Utc>,
    room_acl_version: i64,
    metadata: MessageMetadata,
}

/// `message.updated` input. This event must not carry message content.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdatedEventData {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    message_version: i64,
    change_cursor: i64,
    room_acl_version: i64,
    recalled_at: DateTime<Utc>,
    recalled_by: SnowflakeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamChunkEventData {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    start_index: u64,
    packets: Vec<String>,
    end: bool,
    room_acl_version: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamCompletedEventData {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    message_version: i32,
    change_cursor: i64,
    room_acl_version: i64,
    content_type: String,
    content: String,
    created_at: DateTime<Utc>,
    metadata: MessageMetadata,
    completed_at: DateTime<Utc>,
}

enum PushFrameData {
    Created(MessageCreatedFrameData),
    Updated(MessageUpdatedFrameData),
    Ephemeral(MessageEphemeralFrameData),
    StreamChunk(StreamChunkFrameData),
    StreamCompleted(StreamCompletedFrameData),
}

impl PushFrameData {
    fn event_type(&self) -> &'static str {
        match self {
            Self::Created(_) => "message.created",
            Self::Updated(_) => "message.updated",
            Self::Ephemeral(_) => "message.ephemeral",
            Self::StreamChunk(_) => "stream.chunk",
            Self::StreamCompleted(_) => "stream.completed",
        }
    }

    fn room_id(&self) -> SnowflakeId {
        match self {
            Self::Created(data) => data.room_id,
            Self::Updated(data) => data.room_id,
            Self::Ephemeral(data) => data.room_id,
            Self::StreamChunk(data) => data.room_id,
            Self::StreamCompleted(data) => data.room_id,
        }
    }

    #[cfg(test)]
    fn room_seq(&self) -> Option<i64> {
        match self {
            Self::Created(data) => Some(data.room_seq),
            Self::Updated(data) => Some(data.room_seq),
            Self::Ephemeral(_) => None,
            Self::StreamChunk(data) => Some(data.room_seq),
            Self::StreamCompleted(data) => Some(data.room_seq),
        }
    }

    fn room_acl_version(&self) -> i64 {
        match self {
            Self::Created(data) => data.room_acl_version,
            Self::Updated(data) => data.room_acl_version,
            Self::Ephemeral(data) => data.room_acl_version,
            Self::StreamChunk(data) => data.room_acl_version,
            Self::StreamCompleted(data) => data.room_acl_version,
        }
    }

    /// The sender filter comes only from server-computed metadata. Recall
    /// updates do not carry options and keep their existing all-members
    /// delivery semantics.
    fn sender_sync(&self) -> Option<(SnowflakeId, bool)> {
        match self {
            Self::Created(data) => Some((data.sender_id, data.metadata.options.is_sender_sync)),
            Self::Ephemeral(data) => Some((data.sender_id, data.metadata.options.is_sender_sync)),
            Self::Updated(_) => None,
            Self::StreamChunk(_) => None,
            Self::StreamCompleted(data) => {
                Some((data.sender_id, data.metadata.options.is_sender_sync))
            }
        }
    }

    fn frame(&self, event_id: SnowflakeId) -> Result<Value, &'static str> {
        match self {
            Self::Created(data) => protocol::message_created_frame(event_id, data),
            Self::Updated(data) => protocol::message_updated_frame(event_id, data),
            Self::Ephemeral(data) => protocol::message_ephemeral_frame(event_id, data),
            Self::StreamChunk(data) => protocol::stream_chunk_frame(event_id, data),
            Self::StreamCompleted(data) => protocol::stream_completed_frame(event_id, data),
        }
    }
}

struct PushEvent {
    event_id: SnowflakeId,
    data: PushFrameData,
}

fn parse_push_event(
    payload: &[u8],
    subject: &str,
    shard: u32,
    shards: u32,
) -> Result<PushEvent, &'static str> {
    let envelope: PushEnvelope = serde_json::from_slice(payload).map_err(|_| "invalid_envelope")?;
    if !supported_message_schema_version(envelope.schema_version) {
        return Err("unsupported_schema_version");
    }
    if subject != push_subject(shard) {
        return Err("event_subject_mismatch");
    }
    let data = match envelope.event_type.as_str() {
        "message.created" => {
            let parsed: CreatedEventData =
                serde_json::from_value(envelope.data).map_err(|_| "invalid_event_data")?;
            let data = MessageCreatedFrameData {
                message_id: parsed.message_id,
                room_id: parsed.room_id,
                room_seq: parsed.room_seq,
                sender_id: parsed.sender_id,
                client_msg_id: parsed.client_msg_id,
                message_version: parsed.message_version,
                content_type: parsed.content_type,
                content: parsed.content,
                created_at: parsed.created_at,
                room_acl_version: parsed.room_acl_version,
                metadata: parsed.metadata,
            };
            if !data.is_valid() {
                return Err("invalid_event_data");
            }
            if shard_for_room(data.room_id, shards) != shard {
                return Err("shard_mismatch");
            }
            PushFrameData::Created(data)
        }
        "message.ephemeral" => {
            let parsed: EphemeralEventData =
                serde_json::from_value(envelope.data).map_err(|_| "invalid_event_data")?;
            let data = MessageEphemeralFrameData {
                message_id: parsed.message_id,
                room_id: parsed.room_id,
                sender_id: parsed.sender_id,
                client_msg_id: parsed.client_msg_id,
                content_type: parsed.content_type,
                content: parsed.content,
                created_at: parsed.created_at,
                room_acl_version: parsed.room_acl_version,
                metadata: parsed.metadata,
            };
            if !data.is_valid() {
                return Err("invalid_event_data");
            }
            if shard_for_room(data.room_id, shards) != shard {
                return Err("shard_mismatch");
            }
            PushFrameData::Ephemeral(data)
        }
        "message.updated" => {
            let parsed: UpdatedEventData =
                serde_json::from_value(envelope.data).map_err(|_| "invalid_event_data")?;
            let data = MessageUpdatedFrameData {
                message_id: parsed.message_id,
                room_id: parsed.room_id,
                room_seq: parsed.room_seq,
                message_version: parsed.message_version,
                change_cursor: parsed.change_cursor,
                room_acl_version: parsed.room_acl_version,
                recalled_at: parsed.recalled_at,
                recalled_by: parsed.recalled_by,
            };
            if !data.is_valid() {
                return Err("invalid_event_data");
            }
            if shard_for_room(data.room_id, shards) != shard {
                return Err("shard_mismatch");
            }
            PushFrameData::Updated(data)
        }
        "stream.chunk" => {
            let parsed: StreamChunkEventData =
                serde_json::from_value(envelope.data).map_err(|_| "invalid_event_data")?;
            let data = StreamChunkFrameData {
                message_id: parsed.message_id,
                room_id: parsed.room_id,
                room_seq: parsed.room_seq,
                sender_id: parsed.sender_id,
                client_msg_id: parsed.client_msg_id,
                start_index: parsed.start_index,
                packets: parsed.packets,
                end: parsed.end,
                room_acl_version: parsed.room_acl_version,
            };
            if !data.is_valid() {
                return Err("invalid_event_data");
            }
            if shard_for_room(data.room_id, shards) != shard {
                return Err("shard_mismatch");
            }
            PushFrameData::StreamChunk(data)
        }
        "stream.completed" => {
            let parsed: StreamCompletedEventData =
                serde_json::from_value(envelope.data).map_err(|_| "invalid_event_data")?;
            let data = StreamCompletedFrameData {
                message_id: parsed.message_id,
                room_id: parsed.room_id,
                room_seq: parsed.room_seq,
                sender_id: parsed.sender_id,
                client_msg_id: parsed.client_msg_id,
                message_version: i64::from(parsed.message_version),
                change_cursor: parsed.change_cursor,
                room_acl_version: parsed.room_acl_version,
                content_type: parsed.content_type,
                content: parsed.content,
                created_at: parsed.created_at,
                metadata: parsed.metadata,
                completed_at: parsed.completed_at,
            };
            if !data.is_valid() {
                return Err("invalid_event_data");
            }
            if shard_for_room(data.room_id, shards) != shard {
                return Err("shard_mismatch");
            }
            PushFrameData::StreamCompleted(data)
        }
        _ => return Err("unsupported_event_type"),
    };
    Ok(PushEvent {
        event_id: envelope.event_id,
        data,
    })
}

// ---------------------------------------------------------------------------
// Membership snapshot cache with ACL version gate
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct CachedMembership {
    snapshot: Arc<MembershipSnapshot>,
    fetched_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MembershipError {
    Fetch,
    Version,
    RoomMismatch,
    Invalid,
}

impl MembershipError {
    fn reason(self) -> &'static str {
        match self {
            Self::Fetch => "membership_fetch_failed",
            Self::Version => "membership_version_insufficient",
            Self::RoomMismatch => "membership_room_mismatch",
            Self::Invalid => "membership_snapshot_invalid",
        }
    }
}

async fn resolve_membership<F, Fut>(
    cache: &mut HashMap<SnowflakeId, CachedMembership>,
    cache_ttl: Duration,
    room_id: SnowflakeId,
    required_acl: i64,
    metrics: &PushMetrics,
    fetch: F,
) -> Result<Arc<MembershipSnapshot>, MembershipError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<MembershipSnapshot, ()>>,
{
    if let Some(entry) = cache.get(&room_id) {
        let age = entry.fetched_at.elapsed();
        if age <= cache_ttl {
            // Only validated immutable snapshots enter this cache.
            if entry.snapshot.room_id == room_id && entry.snapshot.acl_version >= required_acl {
                PushMetrics::inc(&metrics.snapshot_cache_hits);
                metrics.record_snapshot_age(age);
                return Ok(entry.snapshot.clone());
            }
            // Stale version or a snapshot for another room: refresh exactly
            // once. A failed/insufficient refresh must not leave the old
            // snapshot behind.
            cache.remove(&room_id);
        } else {
            cache.remove(&room_id);
        }
    }
    PushMetrics::inc(&metrics.snapshot_fetches);
    let snapshot = match fetch().await {
        Ok(snapshot) => snapshot,
        Err(()) => {
            cache.remove(&room_id);
            PushMetrics::inc(&metrics.snapshot_failures);
            return Err(MembershipError::Fetch);
        }
    };
    if snapshot.room_id != room_id {
        cache.remove(&room_id);
        PushMetrics::inc(&metrics.snapshot_room_mismatches);
        return Err(MembershipError::RoomMismatch);
    }
    if snapshot.acl_version < required_acl {
        cache.remove(&room_id);
        PushMetrics::inc(&metrics.snapshot_version_rejections);
        return Err(MembershipError::Version);
    }
    if !snapshot.usable_for_delivery(room_id, required_acl) {
        cache.remove(&room_id);
        return Err(MembershipError::Invalid);
    }
    let fetched_at = Instant::now();
    if cache.len() >= MEMBERSHIP_CACHE_ROOMS_PER_SHARD {
        let cached = cache.len();
        cache.retain(|_, entry| fetched_at.duration_since(entry.fetched_at) <= cache_ttl);
        if cache.len() >= MEMBERSHIP_CACHE_ROOMS_PER_SHARD {
            let oldest = cache
                .iter()
                .min_by_key(|(_, entry)| entry.fetched_at)
                .map(|(id, _)| *id);
            if let Some(oldest) = oldest {
                cache.remove(&oldest);
            }
        }
        metrics
            .snapshot_cache_evictions
            .fetch_add((cached - cache.len()) as u64, Ordering::Relaxed);
    }
    let snapshot = Arc::new(snapshot);
    cache.insert(
        room_id,
        CachedMembership {
            snapshot: snapshot.clone(),
            fetched_at,
        },
    );
    metrics.record_snapshot_age(Duration::ZERO);
    Ok(snapshot)
}

/// Active members whose join boundary is below the event's room_seq.
fn visible_members(snapshot: &MembershipSnapshot, room_seq: i64) -> Vec<SnowflakeId> {
    snapshot
        .members
        .iter()
        .filter(|member| room_seq > member.join_seq)
        .map(|member| member.user_id)
        .collect()
}

/// Ephemeral events have no room_seq and therefore no join boundary. Delivery
/// is limited to active members of the current membership snapshot.
fn active_members(snapshot: &MembershipSnapshot) -> Vec<SnowflakeId> {
    snapshot
        .members
        .iter()
        .map(|member| member.user_id)
        .collect()
}

/// Applies the server-computed `is_sender_sync` choice on top of membership
/// visibility. Notifications can keep sender sync even when a message is
/// ephemeral, so this is an option filter and never inferred from event type.
fn target_members(snapshot: &MembershipSnapshot, data: &PushFrameData) -> Vec<SnowflakeId> {
    let mut members = match data {
        PushFrameData::Created(created) => visible_members(snapshot, created.room_seq),
        PushFrameData::Updated(updated) => visible_members(snapshot, updated.room_seq),
        PushFrameData::Ephemeral(_) => active_members(snapshot),
        PushFrameData::StreamChunk(chunk) => visible_members(snapshot, chunk.room_seq),
        PushFrameData::StreamCompleted(completed) => visible_members(snapshot, completed.room_seq),
    };
    if let Some((sender_id, false)) = data.sender_sync() {
        members.retain(|user_id| *user_id != sender_id);
    }
    members
}

// ---------------------------------------------------------------------------
// Node deliveries and DLQ records
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct NodeTarget {
    connection_id: SnowflakeId,
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    session_id: SnowflakeId,
}

#[derive(Serialize)]
struct OutgoingNodeDelivery<'a> {
    node_id: &'a str,
    event_id: SnowflakeId,
    event_type: &'a str,
    targets: Vec<NodeTarget>,
    frame: &'a Value,
}

fn build_node_deliveries(
    targets: &[ConnectionLease],
    event_id: SnowflakeId,
    event_type: &str,
    frame: &Value,
) -> Result<Vec<(String, Vec<u8>)>, ()> {
    let mut by_node: BTreeMap<&str, Vec<&ConnectionLease>> = BTreeMap::new();
    for lease in targets {
        by_node
            .entry(lease.node_id.as_str())
            .or_default()
            .push(lease);
    }
    let mut deliveries = Vec::with_capacity(by_node.len());
    for (node_id, leases) in by_node {
        let payload = OutgoingNodeDelivery {
            node_id,
            event_id,
            event_type,
            targets: leases
                .into_iter()
                .map(|lease| NodeTarget {
                    connection_id: lease.connection_id,
                    user_id: lease.user_id,
                    device_id: lease.device_id,
                    session_id: lease.session_id,
                })
                .collect(),
            frame,
        };
        let bytes = serde_json::to_vec(&payload).map_err(|_| ())?;
        deliveries.push((node_id.to_string(), bytes));
    }
    Ok(deliveries)
}

fn original_event_id(raw: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(raw).ok()?;
    let event_id = value.get("event_id")?.as_str()?;
    event_id
        .parse::<SnowflakeId>()
        .ok()
        .map(|value| value.to_string())
}

fn dlq_record(
    reason: &str,
    attempts: i64,
    subject: &str,
    raw: &[u8],
    retry_exhausted: bool,
) -> Value {
    let original: Value = serde_json::from_slice(raw)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(raw).into_owned()));
    json!({
        "dlq_version": 1,
        "failed_at": Utc::now(),
        "reason": reason,
        "attempts": attempts,
        "retry_exhausted": retry_exhausted,
        "original_subject": subject,
        "original": original,
    })
}

fn should_dead_letter(delivered: i64, max_attempts: usize) -> bool {
    delivered >= max_attempts as i64
}

// ---------------------------------------------------------------------------
// Worker state and routing
// ---------------------------------------------------------------------------

struct PushState {
    config: Arc<PushConfig>,
    collaboration: CollaborationClient,
    redis: Arc<PushRedis>,
    nats: async_nats::Client,
    js: jetstream::Context,
    metrics: Arc<PushMetrics>,
    worker_value: String,
    ids: IdGenerator,
}

impl PushState {
    async fn connect(config: PushConfig) -> Result<Self, SafeError> {
        let redis = PushRedis::new(&config.redis_url)?;
        redis
            .ping()
            .await
            .map_err(|_| SafeError("message_push_redis_unavailable"))?;
        let collaboration = CollaborationClient::new(
            &config.collaboration_internal_url,
            &config.collaboration_service_token,
        )?;
        // Read-only probe of the authorised membership endpoint: a non-existent
        // room must answer with the stable room_not_found contract.
        collaboration
            .probe_membership_endpoint()
            .await
            .map_err(|_| SafeError("message_push_collaboration_unavailable"))?;
        let nats = async_nats::ConnectOptions::new()
            .user_and_password(config.nats_user.clone(), config.nats_password.clone())
            .connection_timeout(Duration::from_secs(5))
            .request_timeout(Some(Duration::from_secs(5)))
            .connect(&config.nats_url)
            .await
            .map_err(|_| SafeError("message_push_nats_unavailable"))?;
        let js = jetstream::new(nats.clone());
        let ids = IdGenerator::new(IdNamespace::Realtime, config.snowflake_instance_id)
            .map_err(|_| SafeError("message_push_id_generator_failed"))?;
        let worker_value = format!(
            "realtime-push:{}:{}",
            std::process::id(),
            random_correlation_id()
        );
        Ok(Self {
            config: Arc::new(config),
            collaboration,
            redis: Arc::new(redis),
            nats,
            js,
            metrics: Arc::new(PushMetrics::default()),
            worker_value,
            ids,
        })
    }

    fn owner_ttl_ms(&self) -> u64 {
        self.config.owner_ttl.as_millis() as u64
    }
}

#[derive(Debug, Clone, Copy)]
enum EventFailure {
    Poison(&'static str),
    Retryable(&'static str),
}

async fn validate_consumers(state: &PushState) -> Result<Vec<(u32, PullConsumer)>, SafeError> {
    // Startup must prove both the work stream and the DLQ stream exist; the
    // worker never creates streams or consumers implicitly.
    let stream = state
        .js
        .get_stream(STREAM_MESSAGE_TO_PUSH)
        .await
        .map_err(|_| SafeError("message_push_stream_unavailable"))?;
    let _dlq = state
        .js
        .get_stream(STREAM_MESSAGE_DLQ)
        .await
        .map_err(|_| SafeError("message_push_dlq_stream_unavailable"))?;
    let mut consumers = Vec::new();
    for shard in state.config.shard_start..state.config.shard_end {
        let name = push_consumer(shard);
        let consumer = stream
            .get_consumer::<pull::Config>(&name)
            .await
            .map_err(|_| SafeError("message_push_consumer_unavailable"))?;
        let info = consumer.cached_info();
        let config = &info.config;
        let expected_subject = push_subject(shard);
        let deliver_limit_ok =
            config.max_deliver == -1 || config.max_deliver >= state.config.max_attempts as i64;
        if config.durable_name.as_deref() != Some(name.as_str())
            || config.ack_policy != AckPolicy::Explicit
            || config.max_ack_pending != 1
            || config.filter_subject != expected_subject
            || !config.filter_subjects.is_empty()
            || !deliver_limit_ok
        {
            return Err(SafeError("message_push_consumer_config_invalid"));
        }
        consumers.push((shard, consumer));
    }
    Ok(consumers)
}

async fn acquire_assignments(
    state: &PushState,
    consumers: Vec<(u32, PullConsumer)>,
) -> Result<Vec<(u32, PullConsumer)>, SafeError> {
    let ttl_ms = state.owner_ttl_ms();
    let mut assignments = Vec::new();
    let mut acquired: Vec<u32> = Vec::new();
    for (shard, consumer) in consumers {
        let key = push_owner_key(shard);
        match state
            .redis
            .acquire_owner(&key, &state.worker_value, ttl_ms)
            .await
        {
            Ok(true) => {
                // Prove the token-CAS renewal path (EVAL permission and key
                // value) works before this shard starts pulling.
                match state
                    .redis
                    .renew_owner(&key, &state.worker_value, ttl_ms)
                    .await
                {
                    Ok(true) => {}
                    Ok(false) => {
                        let _ = state.redis.release_owner(&key, &state.worker_value).await;
                        for owned in acquired {
                            let _ = state
                                .redis
                                .release_owner(&push_owner_key(owned), &state.worker_value)
                                .await;
                        }
                        return Err(SafeError("message_push_owner_renewal_failed"));
                    }
                    Err(_) => {
                        let _ = state.redis.release_owner(&key, &state.worker_value).await;
                        for owned in acquired {
                            let _ = state
                                .redis
                                .release_owner(&push_owner_key(owned), &state.worker_value)
                                .await;
                        }
                        return Err(SafeError("message_push_redis_unavailable"));
                    }
                }
                acquired.push(shard);
                assignments.push((shard, consumer));
                tracing::info!(code = "message_push_owner_acquired", shard);
            }
            Ok(false) => {
                PushMetrics::inc(&state.metrics.ownership_conflicts);
                tracing::error!(
                    code = "message_push_owner_conflict",
                    shard,
                    phase = "startup"
                );
            }
            Err(_) => {
                for owned in acquired {
                    let _ = state
                        .redis
                        .release_owner(&push_owner_key(owned), &state.worker_value)
                        .await;
                }
                return Err(SafeError("message_push_redis_unavailable"));
            }
        }
    }
    if assignments.is_empty() {
        return Err(SafeError("message_push_no_shards_owned"));
    }
    Ok(assignments)
}

#[derive(Default)]
struct RoutingCache {
    membership: HashMap<SnowflakeId, CachedMembership>,
}

fn offline_push_created(data: &PushFrameData) -> Option<&MessageCreatedFrameData> {
    match data {
        PushFrameData::Created(created)
            if created.metadata.options.is_offline_push
                && created.metadata.options.is_history
                && created.metadata.options.is_persistent =>
        {
            Some(created)
        }
        _ => None,
    }
}

async fn route_event(
    state: &PushState,
    shard: u32,
    cache: &mut RoutingCache,
    raw: &[u8],
    subject: &str,
    owned: &AtomicBool,
) -> Result<(), EventFailure> {
    let event =
        parse_push_event(raw, subject, shard, state.config.shards).map_err(EventFailure::Poison)?;
    match &event.data {
        PushFrameData::Created(_) => PushMetrics::inc(&state.metrics.events_created),
        PushFrameData::Ephemeral(_) => PushMetrics::inc(&state.metrics.events_ephemeral),
        PushFrameData::Updated(_) => PushMetrics::inc(&state.metrics.events_updated),
        PushFrameData::StreamChunk(_) => PushMetrics::inc(&state.metrics.events_stream_chunk),
        PushFrameData::StreamCompleted(_) => {
            PushMetrics::inc(&state.metrics.events_stream_completed)
        }
    }
    let room_id = event.data.room_id();
    let room_acl_version = event.data.room_acl_version();
    let event_type = event.data.event_type();
    let collaboration = &state.collaboration;
    let snapshot = resolve_membership(
        &mut cache.membership,
        state.config.membership_cache,
        room_id,
        room_acl_version,
        &state.metrics,
        || async move {
            collaboration
                .membership_snapshot(room_id)
                .await
                .map_err(|_| ())
        },
    )
    .await
    .map_err(|error| {
        PushMetrics::inc(&state.metrics.membership_failures);
        EventFailure::Retryable(error.reason())
    })?;
    let delivery_members = target_members(&snapshot, &event.data);
    let lease_started = Instant::now();
    let leases = load_targets_with(state.redis.as_ref(), &delivery_members)
        .await
        .map_err(|_| {
            PushMetrics::inc(&state.metrics.lease_lookup_failures);
            EventFailure::Retryable("lease_lookup_failed")
        })?;
    PushMetrics::record_elapsed(&state.metrics.lease_lookup_us_total, lease_started);
    PushMetrics::inc(&state.metrics.lease_lookup_samples);
    if !owned.load(Ordering::Relaxed) {
        return Err(EventFailure::Retryable("ownership_lost"));
    }
    let offline_created = offline_push_created(&event.data);
    let offline_targets = offline_created
        .map(|created| offline_intent::plan_targets(&delivery_members, created.sender_id, &leases))
        .unwrap_or_default();
    if offline_created.is_some() {
        PushMetrics::inc(&state.metrics.offline_intent_events);
    }
    if leases.is_empty() {
        PushMetrics::inc(&state.metrics.events_no_targets);
    } else {
        let encoding_started = Instant::now();
        let frame = event
            .data
            .frame(event.event_id)
            .map_err(EventFailure::Poison)?;
        let deliveries = build_node_deliveries(&leases, event.event_id, event_type, &frame)
            .map_err(|_| EventFailure::Retryable("node_payload_encoding_failed"))?;
        let publishing_started = Instant::now();
        PushMetrics::record_elapsed(&state.metrics.node_encoding_us_total, encoding_started);
        PushMetrics::inc(&state.metrics.node_encoding_samples);
        state
            .metrics
            .target_connections
            .fetch_add(leases.len() as u64, Ordering::Relaxed);
        for (node_id, bytes) in deliveries {
            if state
                .nats
                .publish(format!("delivery.node.{node_id}"), bytes.into())
                .await
                .is_err()
            {
                PushMetrics::inc(&state.metrics.node_publish_failures);
                tracing::warn!(
                    code = "message_push_node_publish_failed",
                    shard,
                    event_id = event.event_id.to_string(),
                    event_type
                );
                return Err(EventFailure::Retryable("core_publish_failed"));
            }
            PushMetrics::inc(&state.metrics.node_publishes);
        }
        if state.nats.flush().await.is_err() {
            PushMetrics::inc(&state.metrics.core_flush_failures);
            return Err(EventFailure::Retryable("core_flush_failed"));
        }
        PushMetrics::record_elapsed(&state.metrics.online_publish_us_total, publishing_started);
        PushMetrics::inc(&state.metrics.online_publish_samples);
    }

    if let Some(created) = offline_created {
        if !offline_targets.is_empty() {
            state
                .metrics
                .offline_intent_targets
                .fetch_add(offline_targets.len() as u64, Ordering::Relaxed);
            let context = OfflineIntentContext {
                shard,
                message_id: created.message_id,
                room_id: created.room_id,
                room_seq: created.room_seq,
                sender_id: created.sender_id,
                // The intent records the membership snapshot Push actually
                // used to select targets, which may be newer than the ACL
                // version carried by the message event.
                room_acl_version: snapshot.acl_version,
                metadata: &created.metadata,
            };
            let intents =
                offline_intent::build_intents(&context, &offline_targets, &state.ids, Utc::now())
                    .map_err(|_| {
                    PushMetrics::inc(&state.metrics.offline_intent_failures);
                    EventFailure::Retryable("notification_intent_build_failed")
                })?;
            publish_offline_intents(state, shard, event.event_id, intents).await?;
        }
    }
    Ok(())
}

async fn publish_offline_intents(
    state: &PushState,
    shard: u32,
    event_id: SnowflakeId,
    intents: Vec<OfflineIntent>,
) -> Result<(), EventFailure> {
    let target_count = intents.len();
    for intent in intents {
        let mut headers = HeaderMap::new();
        headers.insert("Nats-Msg-Id", intent.nats_msg_id);
        let publish = tokio::time::timeout(NOTIFICATION_INTENT_PUBLISH_TIMEOUT, async {
            let ack = state
                .js
                .publish_with_headers(intent.subject, headers, intent.payload.into())
                .await
                .map_err(|_| ())?;
            ack.await.map_err(|_| ())?;
            Ok::<(), ()>(())
        })
        .await;
        if !matches!(publish, Ok(Ok(()))) {
            PushMetrics::inc(&state.metrics.offline_intent_failures);
            tracing::warn!(
                code = "message_push_offline_intent_publish_failed",
                shard,
                event_id = event_id.to_string(),
                targets = target_count
            );
            return Err(EventFailure::Retryable(
                "notification_intent_publish_failed",
            ));
        }
        PushMetrics::inc(&state.metrics.offline_intents_published);
    }
    Ok(())
}

struct DlqInput<'a> {
    raw: &'a [u8],
    subject: &'a str,
    reason: &'a str,
    stream_sequence: u64,
    attempts: i64,
    retry_exhausted: bool,
}

async fn publish_dlq(state: &PushState, shard: u32, input: DlqInput<'_>) -> bool {
    let record = dlq_record(
        input.reason,
        input.attempts,
        input.subject,
        input.raw,
        input.retry_exhausted,
    );
    let Ok(payload) = serde_json::to_vec(&record) else {
        return false;
    };
    let mut headers = HeaderMap::new();
    let message_id = original_event_id(input.raw)
        .map(|event_id| format!("dlq:push:{event_id}"))
        .unwrap_or_else(|| format!("dlq:push:stream-{}", input.stream_sequence));
    headers.insert("Nats-Msg-Id", message_id);
    headers.insert("X-Syncwave-Dlq-Reason", input.reason.to_string());
    headers.insert("X-Syncwave-Source-Subject", input.subject.to_string());
    let publish = tokio::time::timeout(DLQ_PUBLISH_TIMEOUT, async {
        let ack = state
            .js
            .publish_with_headers(push_dlq_subject(shard), headers, payload.into())
            .await
            .map_err(|_| ())?;
        ack.await.map_err(|_| ())?;
        Ok::<(), ()>(())
    })
    .await;
    matches!(publish, Ok(Ok(())))
}

async fn ack_message(
    metrics: &PushMetrics,
    message: &jetstream::Message,
    shard: u32,
    stream_sequence: u64,
) {
    if message.ack().await.is_err() {
        PushMetrics::inc(&metrics.ack_failures);
        tracing::warn!(code = "message_push_ack_failed", shard, stream_sequence);
    }
}

async fn nak_message(
    metrics: &PushMetrics,
    message: &jetstream::Message,
    shard: u32,
    stream_sequence: u64,
) {
    if message
        .ack_with(AckKind::Nak(Some(NAK_DELAY)))
        .await
        .is_err()
    {
        PushMetrics::inc(&metrics.nak_failures);
        tracing::warn!(code = "message_push_nak_failed", shard, stream_sequence);
    }
}

async fn process_message(
    state: &PushState,
    shard: u32,
    message: jetstream::Message,
    cache: &mut RoutingCache,
    owned: &AtomicBool,
) {
    let (delivered, stream_sequence) = match message.info() {
        Ok(info) => (info.delivered, info.stream_sequence),
        Err(_) => (1, 0),
    };
    let raw = message.payload.clone();
    let subject = message.subject.to_string();
    match route_event(state, shard, cache, &raw, &subject, owned).await {
        Ok(()) => {
            PushMetrics::inc(&state.metrics.events_processed);
            if owned.load(Ordering::Relaxed) {
                ack_message(&state.metrics, &message, shard, stream_sequence).await;
            }
        }
        Err(EventFailure::Poison(reason)) => {
            let event_id = original_event_id(&raw);
            PushMetrics::inc(&state.metrics.poison_events);
            tracing::warn!(
                code = "message_push_poison",
                shard,
                reason,
                stream_sequence,
                event_id = event_id.as_deref().unwrap_or("-")
            );
            if !owned.load(Ordering::Relaxed) {
                return;
            }
            if publish_dlq(
                state,
                shard,
                DlqInput {
                    raw: &raw,
                    subject: &subject,
                    reason,
                    stream_sequence,
                    attempts: delivered,
                    retry_exhausted: false,
                },
            )
            .await
            {
                PushMetrics::inc(&state.metrics.dlq_published);
                tracing::warn!(
                    code = "message_push_dlq_published",
                    shard,
                    reason,
                    attempts = delivered,
                    stream_sequence,
                    event_id = event_id.as_deref().unwrap_or("-")
                );
                if owned.load(Ordering::Relaxed) {
                    ack_message(&state.metrics, &message, shard, stream_sequence).await;
                }
            } else {
                PushMetrics::inc(&state.metrics.dlq_failures);
                tracing::error!(
                    code = "message_push_dlq_publish_failed",
                    shard,
                    reason,
                    stream_sequence
                );
                if owned.load(Ordering::Relaxed) {
                    nak_message(&state.metrics, &message, shard, stream_sequence).await;
                }
            }
        }
        Err(EventFailure::Retryable(reason)) => {
            let event_id = original_event_id(&raw);
            PushMetrics::inc(&state.metrics.retryable_events);
            if should_dead_letter(delivered, state.config.max_attempts) {
                PushMetrics::inc(&state.metrics.retry_exhausted_events);
                tracing::warn!(
                    code = "message_push_retry_exhausted",
                    shard,
                    reason,
                    attempts = delivered,
                    max_attempts = state.config.max_attempts,
                    stream_sequence,
                    event_id = event_id.as_deref().unwrap_or("-")
                );
                if !owned.load(Ordering::Relaxed) {
                    return;
                }
                if publish_dlq(
                    state,
                    shard,
                    DlqInput {
                        raw: &raw,
                        subject: &subject,
                        reason,
                        stream_sequence,
                        attempts: delivered,
                        retry_exhausted: true,
                    },
                )
                .await
                {
                    PushMetrics::inc(&state.metrics.dlq_published);
                    tracing::warn!(
                        code = "message_push_dlq_published",
                        shard,
                        reason,
                        attempts = delivered,
                        retry_exhausted = true,
                        stream_sequence,
                        event_id = event_id.as_deref().unwrap_or("-")
                    );
                    if owned.load(Ordering::Relaxed) {
                        ack_message(&state.metrics, &message, shard, stream_sequence).await;
                    }
                } else {
                    PushMetrics::inc(&state.metrics.dlq_failures);
                    tracing::error!(
                        code = "message_push_dlq_publish_failed",
                        shard,
                        reason,
                        stream_sequence
                    );
                    if owned.load(Ordering::Relaxed) {
                        nak_message(&state.metrics, &message, shard, stream_sequence).await;
                    }
                }
            } else {
                tracing::warn!(
                    code = "message_push_retryable",
                    shard,
                    reason,
                    delivered,
                    max_attempts = state.config.max_attempts,
                    stream_sequence,
                    event_id = event_id.as_deref().unwrap_or("-")
                );
                if owned.load(Ordering::Relaxed) {
                    nak_message(&state.metrics, &message, shard, stream_sequence).await;
                }
            }
        }
    }
}

async fn heartbeat_loop(
    state: Arc<PushState>,
    shard: u32,
    owner_key: String,
    stop: CancellationToken,
    shard_cancel: CancellationToken,
    owned: Arc<AtomicBool>,
) {
    let ttl_ms = state.owner_ttl_ms();
    let mut ticker = tokio::time::interval_at(
        tokio::time::Instant::now() + state.config.owner_heartbeat,
        state.config.owner_heartbeat,
    );
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => return,
            _ = shard_cancel.cancelled() => return,
            _ = ticker.tick() => {}
        }
        match state
            .redis
            .renew_owner(&owner_key, &state.worker_value, ttl_ms)
            .await
        {
            Ok(true) => {}
            Ok(false) => {
                owned.store(false, Ordering::SeqCst);
                let conflict = state
                    .redis
                    .owner_value(&owner_key)
                    .await
                    .ok()
                    .flatten()
                    .is_some_and(|current| current.as_str() != state.worker_value.as_str());
                if conflict {
                    PushMetrics::inc(&state.metrics.ownership_conflicts);
                    tracing::error!(
                        code = "message_push_owner_conflict",
                        shard,
                        phase = "runtime"
                    );
                } else {
                    PushMetrics::inc(&state.metrics.ownership_lost);
                    tracing::error!(
                        code = "message_push_owner_lost",
                        shard,
                        reason = "ownership_expired"
                    );
                }
                shard_cancel.cancel();
                return;
            }
            Err(_) => {
                owned.store(false, Ordering::SeqCst);
                PushMetrics::inc(&state.metrics.ownership_lost);
                tracing::error!(
                    code = "message_push_owner_lost",
                    shard,
                    reason = "redis_unavailable"
                );
                shard_cancel.cancel();
                return;
            }
        }
    }
}

async fn run_shard(
    state: Arc<PushState>,
    shard: u32,
    consumer: PullConsumer,
    stop: CancellationToken,
) -> Result<(), SafeError> {
    let owner_key = push_owner_key(shard);
    let owned = Arc::new(AtomicBool::new(true));
    let shard_cancel = CancellationToken::new();
    let heartbeat = tokio::spawn(heartbeat_loop(
        state.clone(),
        shard,
        owner_key.clone(),
        stop.clone(),
        shard_cancel.clone(),
        owned.clone(),
    ));
    let mut cache = RoutingCache::default();
    loop {
        if stop.is_cancelled() || shard_cancel.is_cancelled() {
            break;
        }
        let mut messages = tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            _ = shard_cancel.cancelled() => break,
            result = consumer
                .fetch()
                .max_messages(1)
                .expires(FETCH_EXPIRES)
                .messages() => match result {
                    Ok(messages) => messages,
                    Err(_) => {
                        PushMetrics::inc(&state.metrics.fetch_failures);
                        tracing::warn!(code = "message_push_fetch_failed", shard);
                        tokio::select! {
                            _ = stop.cancelled() => break,
                            _ = shard_cancel.cancelled() => break,
                            _ = tokio::time::sleep(FETCH_ERROR_BACKOFF) => {}
                        }
                        continue;
                    }
                }
        };
        let mut received = false;
        while let Some(item) = tokio::select! {
            biased;
            _ = stop.cancelled() => None,
            _ = shard_cancel.cancelled() => None,
            item = messages.next() => item,
        } {
            received = true;
            match item {
                Ok(message) => {
                    if !owned.load(Ordering::Relaxed) {
                        break;
                    }
                    process_message(&state, shard, message, &mut cache, &owned).await;
                }
                Err(_) => {
                    PushMetrics::inc(&state.metrics.fetch_failures);
                    tracing::warn!(code = "message_push_message_receive_failed", shard);
                }
            }
        }
        if !received {
            // A pull request should block until its expiry. Guard against a
            // broker/client empty-batch fast path so idle shards cannot busy
            // spin and starve the worker host.
            tokio::select! {
                biased;
                _ = stop.cancelled() => {}
                _ = shard_cancel.cancelled() => {}
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
    }
    heartbeat.abort();
    let _ = heartbeat.await;
    // Token-CAS delete is a no-op after ownership was lost and is best-effort
    // during shutdown; TTL remains the final fallback.
    let _ = state
        .redis
        .release_owner(&owner_key, &state.worker_value)
        .await;
    if !stop.is_cancelled() && shard_cancel.is_cancelled() {
        return Err(SafeError("message_push_owner_lost"));
    }
    Ok(())
}

async fn metrics_loop(state: Arc<PushState>, stop: CancellationToken) {
    let mut ticker = tokio::time::interval(METRICS_INTERVAL);
    ticker.tick().await;
    loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => return,
            _ = ticker.tick() => {
                state.metrics.log();
                state.redis.log_lease_queries();
            }
        }
    }
}

pub async fn serve() -> Result<(), SafeError> {
    let config = PushConfig::from_env()?;
    let state = Arc::new(PushState::connect(config).await?);
    let consumers = validate_consumers(&state).await?;
    let assignments = acquire_assignments(&state, consumers).await?;
    let stop = CancellationToken::new();
    let signal_stop = stop.clone();
    let signal_task = tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal_stop.cancel();
    });
    let metrics_task = tokio::spawn(metrics_loop(state.clone(), stop.clone()));
    tracing::info!(
        code = "message_push_started",
        protocol_version = protocol::PROTOCOL_VERSION,
        shards = state.config.shards,
        shard_start = state.config.shard_start,
        shard_end = state.config.shard_end,
        owned_shards = assignments.len(),
        membership_cache_ms = state.config.membership_cache.as_millis() as u64,
        owner_ttl_ms = state.config.owner_ttl.as_millis() as u64,
        owner_heartbeat_ms = state.config.owner_heartbeat.as_millis() as u64,
        max_attempts = state.config.max_attempts
    );

    let owned_shards: Vec<u32> = assignments.iter().map(|(shard, _)| *shard).collect();
    let mut tasks = JoinSet::new();
    for (shard, consumer) in assignments {
        tasks.spawn(run_shard(state.clone(), shard, consumer, stop.clone()));
    }

    let mut fatal: Option<SafeError> = None;
    loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            joined = tasks.join_next() => {
                match joined {
                    Some(Ok(Ok(()))) => {
                        if !stop.is_cancelled() {
                            fatal = Some(SafeError("message_push_shard_stopped"));
                            stop.cancel();
                        }
                    }
                    Some(Ok(Err(error))) => {
                        fatal = Some(error);
                        stop.cancel();
                    }
                    Some(Err(_)) => {
                        fatal = Some(SafeError("message_push_task_failed"));
                        stop.cancel();
                    }
                    None => break,
                }
            }
        }
    }
    let drained = tokio::time::timeout(SHUTDOWN_DRAIN, async {
        while tasks.join_next().await.is_some() {}
    })
    .await;
    if drained.is_err() {
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
    for shard in owned_shards {
        let _ = state
            .redis
            .release_owner(&push_owner_key(shard), &state.worker_value)
            .await;
    }
    // Best-effort flush so ACK/DLQ publications buffered by the NATS client are
    // handed to the server before the process exits.
    let _ = state.nats.flush().await;
    state.metrics.log();
    state.redis.log_lease_queries();
    metrics_task.abort();
    let _ = metrics_task.await;
    signal_task.abort();
    let _ = signal_task.await;
    tracing::info!(code = "message_push_stopped");
    match fatal {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::internal::MembershipMember;
    use std::sync::atomic::AtomicUsize;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    fn envelope_with_schema(
        schema_version: u32,
        event_type: &str,
        event_id: SnowflakeId,
        data: Value,
    ) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "schema_version": schema_version,
            "event_id": event_id.to_string(),
            "event_type": event_type,
            "occurred_at": "2026-12-17T00:00:00Z",
            "trace_id": "trace-1",
            "data": data,
        }))
        .expect("envelope encoding")
    }

    fn envelope(event_type: &str, event_id: SnowflakeId, data: Value) -> Vec<u8> {
        envelope_with_schema(1, event_type, event_id, data)
    }

    fn created_data(room_id: SnowflakeId) -> Value {
        json!({
            "message_id": id(9_007_199_254_740_995).to_string(),
            "room_id": room_id.to_string(),
            "room_seq": 7,
            "sender_id": id(9_007_199_254_740_997).to_string(),
            "client_msg_id": "c1",
            "message_version": 1,
            "content_type": "text/plain",
            "content": "hello",
            "created_at": "2026-12-17T00:00:00Z",
            "room_acl_version": 2,
            "request_hash": "00",
            "sender_membership_epoch": 1,
            "metadata": history_metadata(),
        })
    }

    fn history_metadata() -> Value {
        serde_json::to_value(MessageMetadata::default()).expect("history metadata encoding")
    }

    fn ephemeral_metadata(sender_sync: bool) -> Value {
        let mut metadata = MessageMetadata::default();
        metadata.options.is_history = false;
        metadata.options.is_persistent = false;
        metadata.options.is_offline_push = false;
        metadata.options.is_unread_count = false;
        metadata.options.is_conversation_update = false;
        metadata.options.is_sender_sync = sender_sync;
        metadata.options.is_sender_conversation_update = false;
        serde_json::to_value(metadata).expect("ephemeral metadata encoding")
    }

    fn ephemeral_data(room_id: SnowflakeId, content_type: &str, sender_sync: bool) -> Value {
        json!({
            "message_id": id(9_007_199_254_740_995).to_string(),
            "room_id": room_id.to_string(),
            "sender_id": id(9_007_199_254_740_997).to_string(),
            "client_msg_id": "typing-1",
            "request_hash": "00",
            "sender_membership_epoch": 1,
            "request_fingerprint_version": 2,
            "client_flags": {
                "is_online_only": false,
                "not_offline_push": false,
            },
            "content_type": content_type,
            "content": "{}",
            "created_at": "2026-12-17T00:00:00Z",
            "room_acl_version": 2,
            "metadata": ephemeral_metadata(sender_sync),
        })
    }

    fn updated_data(room_id: SnowflakeId) -> Value {
        json!({
            "message_id": id(9_007_199_254_740_995).to_string(),
            "room_id": room_id.to_string(),
            "room_seq": 7,
            "message_version": 2,
            "change_cursor": 5,
            "room_acl_version": 2,
            "recalled_at": "2026-12-17T00:01:00Z",
            "recalled_by": id(9_007_199_254_740_997).to_string(),
        })
    }

    fn stream_chunk_data(
        room_id: SnowflakeId,
        start_index: u64,
        packets: &[&str],
        end: bool,
    ) -> Value {
        json!({
            "message_id": id(9_007_199_254_740_995).to_string(),
            "room_id": room_id.to_string(),
            "room_seq": 7,
            "sender_id": id(9_007_199_254_740_997).to_string(),
            "client_msg_id": "stream-1",
            "start_index": start_index,
            "packets": packets,
            "end": end,
            "room_acl_version": 2,
        })
    }

    fn stream_completed_data(room_id: SnowflakeId, sender_sync: bool) -> Value {
        let mut metadata = MessageMetadata::default();
        metadata.options.is_sender_sync = sender_sync;
        json!({
            "message_id": id(9_007_199_254_740_995).to_string(),
            "room_id": room_id.to_string(),
            "room_seq": 7,
            "sender_id": id(9_007_199_254_740_997).to_string(),
            "client_msg_id": "stream-1",
            "message_version": 2,
            "change_cursor": 5,
            "room_acl_version": 2,
            "content_type": "stream",
            "content": "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"a\",\"b\"],\"end\":true}",
            "created_at": "2026-12-17T00:00:00Z",
            "metadata": serde_json::to_value(metadata).expect("stream metadata"),
            "completed_at": "2026-12-17T00:00:01Z",
        })
    }

    fn membership(
        room_id: SnowflakeId,
        acl_version: i64,
        members: &[(SnowflakeId, i64, bool)],
    ) -> MembershipSnapshot {
        let members: Vec<MembershipMember> = members
            .iter()
            .filter(|(_user_id, _join_seq, active)| *active)
            .map(|(user_id, join_seq, _active)| MembershipMember {
                user_id: *user_id,
                membership_epoch: 1,
                join_seq: *join_seq,
            })
            .collect();
        MembershipSnapshot {
            room_id,
            status: if members.is_empty() {
                "disbanded".to_owned()
            } else {
                "active".to_owned()
            },
            acl_version,
            profile_version: 1,
            members,
        }
    }

    fn keys(value: &Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn created_event_frames_exactly_the_transport_fields_and_ignores_accepted_extras() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let event_id = id(9_223_372_036_854_775_001);
        let payload = envelope("message.created", event_id, created_data(room_id));
        let event = parse_push_event(&payload, &push_subject(shard), shard, 16)
            .expect("valid created event");
        assert_eq!(event.event_id, event_id);
        assert_eq!(event.data.event_type(), "message.created");
        assert_eq!(event.data.room_id(), room_id);
        assert_eq!(event.data.room_seq(), Some(7));
        assert_eq!(event.data.room_acl_version(), 2);
        let frame = event.data.frame(event.event_id).expect("frame");
        assert_eq!(frame["type"], "message.created");
        assert_eq!(frame["version"], 5);
        assert_eq!(frame["event_id"], json!(event_id.to_string()));
        assert_eq!(
            keys(&frame["data"]),
            vec![
                "client_msg_id",
                "content",
                "content_type",
                "created_at",
                "message_id",
                "message_version",
                "metadata",
                "room_acl_version",
                "room_id",
                "room_seq",
                "sender_id",
            ]
        );
        assert!(frame["data"].get("change_cursor").is_none());
        assert!(frame["data"].get("request_hash").is_none());
        assert!(frame["data"].get("sender_membership_epoch").is_none());
        assert_eq!(frame["data"]["content"], "hello");
    }

    #[test]
    fn ephemeral_event_frames_typing_and_online_only_without_sequence_or_version() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let event_id = id(9_223_372_036_854_775_005);
        for content_type in ["typing", "custom"] {
            let payload = envelope(
                "message.ephemeral",
                event_id,
                ephemeral_data(room_id, content_type, false),
            );
            let event = parse_push_event(&payload, &push_subject(shard), shard, 16)
                .expect("valid ephemeral event");
            assert_eq!(event.data.event_type(), "message.ephemeral");
            assert_eq!(event.data.room_id(), room_id);
            assert_eq!(event.data.room_seq(), None);
            assert_eq!(event.data.room_acl_version(), 2);
            let frame = event.data.frame(event.event_id).expect("frame");
            assert_eq!(frame["type"], "message.ephemeral");
            assert_eq!(frame["version"], 5);
            assert_eq!(frame["event_id"], json!(event_id.to_string()));
            assert_eq!(
                keys(&frame["data"]),
                vec![
                    "client_msg_id",
                    "content",
                    "content_type",
                    "created_at",
                    "message_id",
                    "metadata",
                    "room_acl_version",
                    "room_id",
                    "sender_id",
                ]
            );
            for forbidden in ["room_seq", "message_version", "change_cursor"] {
                assert!(
                    frame["data"].get(forbidden).is_none(),
                    "{content_type} ephemeral frames must not carry {forbidden}"
                );
            }
            for internal in ["request_hash", "sender_membership_epoch", "client_flags"] {
                assert!(frame["data"].get(internal).is_none());
            }
            assert_eq!(frame["data"]["content_type"], content_type);
            assert_eq!(frame["data"]["metadata"]["options"]["is_history"], false);
            assert_eq!(frame["data"]["metadata"]["options"]["is_persistent"], false);
        }
    }

    #[test]
    fn event_type_option_and_metadata_consistency_is_enforced() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let event_id = id(9_223_372_036_854_775_006);
        let subject = push_subject(shard);

        // Legacy created events (before metadata existed) are upgraded with the
        // normal history defaults instead of being dropped or sent bare.
        let mut legacy = created_data(room_id);
        legacy.as_object_mut().expect("object").remove("metadata");
        let event = parse_push_event(
            &envelope("message.created", event_id, legacy),
            &subject,
            shard,
            16,
        )
        .expect("legacy created event");
        let frame = event.data.frame(event_id).expect("legacy frame");
        assert_eq!(frame["data"]["metadata"], history_metadata());

        let mut created_online = created_data(room_id);
        created_online["metadata"]["options"]["is_history"] = json!(false);
        created_online["metadata"]["options"]["is_persistent"] = json!(false);
        assert!(matches!(
            parse_push_event(
                &envelope("message.created", event_id, created_online),
                &subject,
                shard,
                16
            ),
            Err("invalid_event_data")
        ));

        let mut created_typing = created_data(room_id);
        created_typing["content_type"] = json!("typing");
        assert!(matches!(
            parse_push_event(
                &envelope("message.created", event_id, created_typing),
                &subject,
                shard,
                16
            ),
            Err("invalid_event_data")
        ));

        let mut ephemeral_history = ephemeral_data(room_id, "typing", false);
        ephemeral_history["metadata"] = history_metadata();
        assert!(matches!(
            parse_push_event(
                &envelope("message.ephemeral", event_id, ephemeral_history),
                &subject,
                shard,
                16
            ),
            Err("invalid_event_data")
        ));

        let mut ephemeral_stream = ephemeral_data(room_id, "stream", false);
        ephemeral_stream["metadata"]["options"]["is_history"] = json!(false);
        assert!(matches!(
            parse_push_event(
                &envelope("message.ephemeral", event_id, ephemeral_stream),
                &subject,
                shard,
                16
            ),
            Err("invalid_event_data")
        ));

        let mut mismatched = ephemeral_data(room_id, "typing", false);
        mismatched["metadata"]["options"]["is_persistent"] = json!(true);
        assert!(matches!(
            parse_push_event(
                &envelope("message.ephemeral", event_id, mismatched),
                &subject,
                shard,
                16
            ),
            Err("invalid_event_data")
        ));

        let mut missing = ephemeral_data(room_id, "typing", false);
        missing.as_object_mut().expect("object").remove("metadata");
        assert!(matches!(
            parse_push_event(
                &envelope("message.ephemeral", event_id, missing),
                &subject,
                shard,
                16
            ),
            Err("invalid_event_data")
        ));
    }

    #[test]
    fn updated_event_keeps_change_cursor_and_rejects_content() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let event_id = id(9_223_372_036_854_775_002);
        let payload = envelope("message.updated", event_id, updated_data(room_id));
        let event = parse_push_event(&payload, &push_subject(shard), shard, 16)
            .expect("valid updated event");
        let frame = event.data.frame(event.event_id).expect("frame");
        assert_eq!(frame["type"], "message.updated");
        assert_eq!(frame["version"], 5);
        assert_eq!(
            keys(&frame["data"]),
            vec![
                "change_cursor",
                "message_id",
                "message_version",
                "recalled_at",
                "recalled_by",
                "room_acl_version",
                "room_id",
                "room_seq",
            ]
        );
        assert_eq!(frame["data"]["change_cursor"], 5);
        assert!(frame["data"].get("content").is_none());

        let mut with_content = updated_data(room_id);
        with_content["content"] = json!("must not be forwarded");
        let payload = envelope("message.updated", event_id, with_content);
        assert!(matches!(
            parse_push_event(&payload, &push_subject(shard), shard, 16),
            Err("invalid_event_data")
        ));
    }

    #[test]
    fn envelope_schema_subject_shard_and_field_validation_is_poison_classified() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let other_shard = if shard == 0 { 1 } else { 0 };
        let event_id = id(9_223_372_036_854_775_003);
        let subject = push_subject(shard);

        let schema_three = serde_json::to_vec(&json!({
            "schema_version": 3,
            "event_id": event_id.to_string(),
            "event_type": "message.created",
            "occurred_at": "2026-12-17T00:00:00Z",
            "trace_id": "trace",
            "data": created_data(room_id),
        }))
        .expect("encoding");
        assert!(matches!(
            parse_push_event(&schema_three, &subject, shard, 16),
            Err("unsupported_schema_version")
        ));

        let legacy_envelope = serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": event_id.to_string(),
            "event_type": "message.created",
            "occurred_at": "2026-12-17T00:00:00Z",
            "trace_id": "trace",
            "aggregate_id": room_id.to_string(),
            "aggregate_version": 1,
            "data": created_data(room_id),
        }))
        .expect("encoding");
        assert!(matches!(
            parse_push_event(&legacy_envelope, &subject, shard, 16),
            Err("invalid_envelope")
        ));

        let wrong_type = envelope("message.accepted", event_id, created_data(room_id));
        assert!(matches!(
            parse_push_event(&wrong_type, &subject, shard, 16),
            Err("unsupported_event_type")
        ));

        let payload = envelope("message.created", event_id, created_data(room_id));
        assert!(matches!(
            parse_push_event(&payload, &push_subject(other_shard), shard, 16),
            Err("event_subject_mismatch")
        ));
        assert!(matches!(
            parse_push_event(&payload, &push_subject(other_shard), other_shard, 16),
            Err("shard_mismatch")
        ));

        let mut missing = created_data(room_id);
        missing.as_object_mut().expect("object").remove("content");
        let payload = envelope("message.created", event_id, missing);
        assert!(matches!(
            parse_push_event(&payload, &subject, shard, 16),
            Err("invalid_event_data")
        ));

        let mut zero_seq = created_data(room_id);
        zero_seq["room_seq"] = json!(0);
        let payload = envelope("message.created", event_id, zero_seq);
        assert!(matches!(
            parse_push_event(&payload, &subject, shard, 16),
            Err("invalid_event_data")
        ));

        let legacy_uuid = serde_json::to_vec(&json!({
            "schema_version": 1,
            "event_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac11",
            "event_type": "message.created",
            "occurred_at": "2026-12-17T00:00:00Z",
            "trace_id": "trace",
            "data": created_data(room_id),
        }))
        .expect("encoding");
        assert!(matches!(
            parse_push_event(&legacy_uuid, &subject, shard, 16),
            Err("invalid_envelope")
        ));
    }

    #[test]
    fn schema_v2_created_updated_and_ephemeral_events_are_decoded() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let subject = push_subject(shard);
        let event_id = id(9_223_372_036_854_775_003);

        let created = envelope_with_schema(2, "message.created", event_id, created_data(room_id));
        let parsed =
            parse_push_event(&created, &subject, shard, 16).expect("v2 message.created decodes");
        assert_eq!(parsed.data.event_type(), "message.created");

        let ephemeral = envelope_with_schema(
            2,
            "message.ephemeral",
            event_id,
            ephemeral_data(room_id, "typing", true),
        );
        let parsed = parse_push_event(&ephemeral, &subject, shard, 16)
            .expect("v2 message.ephemeral decodes");
        assert_eq!(parsed.data.event_type(), "message.ephemeral");

        let updated = envelope_with_schema(2, "message.updated", event_id, updated_data(room_id));
        let parsed =
            parse_push_event(&updated, &subject, shard, 16).expect("v2 message.updated decodes");
        assert_eq!(parsed.data.event_type(), "message.updated");
    }

    #[test]
    fn visible_members_require_active_and_room_seq_greater_than_join_seq() {
        let room_id = id(1_000_000_000_000_000_001);
        let member = id(9_007_199_254_740_993);
        let left = id(9_007_199_254_740_995);
        let boundary = id(9_007_199_254_740_997);
        let snapshot = membership(
            room_id,
            3,
            &[(member, 2, true), (left, 0, false), (boundary, 7, true)],
        );
        assert_eq!(visible_members(&snapshot, 8), vec![member, boundary]);
        assert_eq!(visible_members(&snapshot, 7), vec![member]);
        assert!(visible_members(&snapshot, 1).is_empty());
    }

    #[test]
    fn active_members_and_sender_sync_filter_drive_ephemeral_targets() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let sender = id(9_007_199_254_740_997);
        let member = id(9_007_199_254_740_995);
        let left = id(9_007_199_254_740_991);
        let late = id(9_007_199_254_740_999);
        let snapshot = membership(
            room_id,
            2,
            &[
                (sender, 0, true),
                (member, 2, true),
                (left, 0, false),
                (late, 7, true),
            ],
        );
        assert_eq!(active_members(&snapshot), vec![sender, member, late]);

        // Persistent created frames keep the join_seq boundary and both
        // sender-sync choices; the sender's own devices follow the option.
        let created = parse_push_event(
            &envelope(
                "message.created",
                id(9_223_372_036_854_775_011),
                created_data(room_id),
            ),
            &push_subject(shard),
            shard,
            16,
        )
        .expect("created event");
        assert_eq!(
            target_members(&snapshot, &created.data),
            vec![sender, member]
        );

        let mut without_sender_sync = created_data(room_id);
        without_sender_sync["metadata"]["options"]["is_sender_sync"] = json!(false);
        let created = parse_push_event(
            &envelope(
                "message.created",
                id(9_223_372_036_854_775_012),
                without_sender_sync,
            ),
            &push_subject(shard),
            shard,
            16,
        )
        .expect("created event without sender sync");
        assert_eq!(target_members(&snapshot, &created.data), vec![member]);

        // Ephemeral frames use all active members (no join_seq boundary) and
        // obey is_sender_sync. Online-only notifications can keep sender sync,
        // so the behavior cannot be inferred from the event type.
        let ephemeral = parse_push_event(
            &envelope(
                "message.ephemeral",
                id(9_223_372_036_854_775_013),
                ephemeral_data(room_id, "typing", false),
            ),
            &push_subject(shard),
            shard,
            16,
        )
        .expect("ephemeral event");
        assert_eq!(
            target_members(&snapshot, &ephemeral.data),
            vec![member, late]
        );

        let ephemeral = parse_push_event(
            &envelope(
                "message.ephemeral",
                id(9_223_372_036_854_775_014),
                ephemeral_data(room_id, "typing", true),
            ),
            &push_subject(shard),
            shard,
            16,
        )
        .expect("ephemeral event with sender sync");
        assert_eq!(
            target_members(&snapshot, &ephemeral.data),
            vec![sender, member, late]
        );
    }

    #[test]
    fn stream_frames_keep_exact_shapes_room_visibility_and_sender_sync() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let sender = id(9_007_199_254_740_997);
        let member = id(9_007_199_254_740_995);
        let left = id(9_007_199_254_740_991);
        let late = id(9_007_199_254_740_999);
        let snapshot = membership(
            room_id,
            2,
            &[
                (sender, 0, true),
                (member, 2, true),
                (left, 0, false),
                (late, 7, true),
            ],
        );

        let chunk_event_id = id(9_223_372_036_854_775_015);
        let chunk = parse_push_event(
            &envelope_with_schema(
                2,
                "stream.chunk",
                chunk_event_id,
                stream_chunk_data(room_id, 0, &["a", "b"], false),
            ),
            &push_subject(shard),
            shard,
            16,
        )
        .expect("stream chunk event");
        let frame = chunk
            .data
            .frame(chunk_event_id)
            .expect("stream chunk frame");
        assert_eq!(frame["type"], "stream.chunk");
        assert_eq!(
            keys(&frame["data"]),
            vec![
                "client_msg_id",
                "end",
                "message_id",
                "packets",
                "room_acl_version",
                "room_id",
                "room_seq",
                "sender_id",
                "start_index",
            ]
        );
        assert_eq!(frame["data"]["start_index"], 0);
        assert_eq!(frame["data"]["packets"], json!(["a", "b"]));
        assert!(frame["data"].get("metadata").is_none());
        assert!(frame["data"].get("message_version").is_none());
        assert_eq!(target_members(&snapshot, &chunk.data), vec![sender, member]);

        let end_event_id = id(9_223_372_036_854_775_016);
        parse_push_event(
            &envelope_with_schema(
                2,
                "stream.chunk",
                end_event_id,
                stream_chunk_data(room_id, 2, &[], true),
            ),
            &push_subject(shard),
            shard,
            16,
        )
        .expect("empty end chunk is valid");

        assert!(matches!(
            parse_push_event(
                &envelope_with_schema(
                    2,
                    "stream.chunk",
                    id(9_223_372_036_854_775_017),
                    stream_chunk_data(room_id, 2, &[], false),
                ),
                &push_subject(shard),
                shard,
                16,
            ),
            Err("invalid_event_data")
        ));

        let completed_event_id = id(9_223_372_036_854_775_018);
        let completed = parse_push_event(
            &envelope_with_schema(
                2,
                "stream.completed",
                completed_event_id,
                stream_completed_data(room_id, false),
            ),
            &push_subject(shard),
            shard,
            16,
        )
        .expect("stream completed event");
        let frame = completed
            .data
            .frame(completed_event_id)
            .expect("stream completed frame");
        assert_eq!(frame["type"], "stream.completed");
        assert_eq!(
            keys(&frame["data"]),
            vec![
                "change_cursor",
                "client_msg_id",
                "completed_at",
                "content",
                "content_type",
                "created_at",
                "message_id",
                "message_version",
                "metadata",
                "room_acl_version",
                "room_id",
                "room_seq",
                "sender_id",
            ]
        );
        assert_eq!(frame["data"]["message_version"], 2);
        assert_eq!(frame["data"]["change_cursor"], 5);
        assert_eq!(target_members(&snapshot, &completed.data), vec![member]);

        let mut bad_metadata = stream_completed_data(room_id, true);
        bad_metadata["metadata"]["options"]["is_history"] = json!(false);
        bad_metadata["metadata"]["options"]["is_persistent"] = json!(false);
        assert!(matches!(
            parse_push_event(
                &envelope_with_schema(
                    2,
                    "stream.completed",
                    id(9_223_372_036_854_775_019),
                    bad_metadata,
                ),
                &push_subject(shard),
                shard,
                16,
            ),
            Err("invalid_event_data")
        ));

        let mut non_final = stream_completed_data(room_id, true);
        non_final["content"] =
            json!("{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}");
        assert!(matches!(
            parse_push_event(
                &envelope_with_schema(
                    2,
                    "stream.completed",
                    id(9_223_372_036_854_775_020),
                    non_final,
                ),
                &push_subject(shard),
                shard,
                16,
            ),
            Err("invalid_event_data")
        ));
    }

    #[tokio::test]
    async fn membership_cache_serves_fresh_snapshots_and_refreshes_insufficient_versions() {
        let room_id = id(1_000_000_000_000_001_001);
        let member = id(9_007_199_254_740_993);
        let mut cache = HashMap::new();
        let metrics = PushMetrics::default();
        let ttl = Duration::from_secs(5);
        let calls = AtomicUsize::new(0);

        let first = resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(membership(room_id, 1, &[(member, 0, true)])) }
        })
        .await
        .expect("initial snapshot");
        assert_eq!(first.acl_version, 1);
        let second = resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(membership(room_id, 1, &[(member, 0, true)])) }
        })
        .await
        .expect("cached snapshot");
        assert_eq!(second.acl_version, 1);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(metrics.snapshot_cache_hits.load(Ordering::Relaxed), 1);

        // The cached acl_version=1 is insufficient for required=2: refresh
        // exactly once and accept the newer authoritative snapshot.
        let refreshed = resolve_membership(&mut cache, ttl, room_id, 2, &metrics, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(membership(room_id, 2, &[(member, 0, true)])) }
        })
        .await
        .expect("refreshed snapshot");
        assert_eq!(refreshed.acl_version, 2);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // If the refresh is still below the required version, fail closed and
        // do not keep the old snapshot.
        let rejected = resolve_membership(&mut cache, ttl, room_id, 5, &metrics, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(membership(room_id, 2, &[(member, 0, true)])) }
        })
        .await;
        assert_eq!(rejected.unwrap_err(), MembershipError::Version);
        assert!(!cache.contains_key(&room_id));
        assert_eq!(
            metrics.snapshot_version_rejections.load(Ordering::Relaxed),
            1
        );
    }

    #[tokio::test]
    async fn membership_fetch_failure_and_room_mismatch_evict_cache_fail_closed() {
        let room_id = id(1_000_000_000_000_001_101);
        let other_room = id(1_000_000_000_000_001_201);
        let member = id(9_007_199_254_740_993);
        let mut cache = HashMap::new();
        let metrics = PushMetrics::default();
        let ttl = Duration::from_secs(5);

        resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || async {
            Ok(membership(room_id, 1, &[(member, 0, true)]))
        })
        .await
        .expect("seed");
        assert!(cache.contains_key(&room_id));

        let failed =
            resolve_membership(&mut cache, ttl, room_id, 2, &metrics, || async { Err(()) }).await;
        assert_eq!(failed.unwrap_err(), MembershipError::Fetch);
        assert!(!cache.contains_key(&room_id));

        let mismatched = resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || async {
            Ok(membership(other_room, 9, &[(member, 0, true)]))
        })
        .await;
        assert_eq!(mismatched.unwrap_err(), MembershipError::RoomMismatch);
        assert!(!cache.contains_key(&room_id));
        assert_eq!(metrics.snapshot_room_mismatches.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn profile_version_never_substitutes_for_acl_and_invalid_shape_fails_closed() {
        let room_id = id(1_000_000_000_000_001_151);
        let member = id(9_007_199_254_740_993);
        let mut cache = HashMap::new();
        let metrics = PushMetrics::default();
        let ttl = Duration::from_secs(5);
        let calls = AtomicUsize::new(0);

        let mut high_profile = membership(room_id, 1, &[(member, 0, true)]);
        high_profile.profile_version = 99;
        resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(high_profile.clone()) }
        })
        .await
        .expect("valid high-profile snapshot");

        // The cached snapshot still has acl_version=1; profile_version=99 must
        // not satisfy a required ACL of 2.
        let refreshed = resolve_membership(&mut cache, ttl, room_id, 2, &metrics, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(membership(room_id, 2, &[(member, 0, true)])) }
        })
        .await
        .expect("acl refresh");
        assert_eq!(refreshed.acl_version, 2);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        let mut invalid = membership(room_id, 3, &[(member, 0, true)]);
        invalid.status = "active".to_owned();
        invalid.members.clear();
        let error = resolve_membership(&mut cache, ttl, room_id, 3, &metrics, || async {
            Ok(invalid.clone())
        })
        .await
        .expect_err("empty active snapshot must fail closed");
        assert_eq!(error, MembershipError::Invalid);
        assert!(!cache.contains_key(&room_id));
    }

    #[tokio::test]
    async fn expired_membership_cache_never_serves_stale_members_on_failure() {
        let room_id = id(1_000_000_000_000_001_301);
        let member = id(9_007_199_254_740_993);
        let mut cache = HashMap::new();
        let metrics = PushMetrics::default();
        let ttl = Duration::from_millis(1);
        resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || async {
            Ok(membership(room_id, 1, &[(member, 0, true)]))
        })
        .await
        .expect("seed");
        tokio::time::sleep(Duration::from_millis(10)).await;
        let failed =
            resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || async { Err(()) }).await;
        assert_eq!(failed.unwrap_err(), MembershipError::Fetch);
        assert!(!cache.contains_key(&room_id));
    }

    #[tokio::test]
    async fn membership_cache_bounds_the_number_of_rooms_per_shard() {
        let first = 1_000_000_000_000_002_000;
        let member = id(9_007_199_254_740_993);
        let mut cache = HashMap::new();
        let metrics = PushMetrics::default();
        let ttl = Duration::from_secs(5);
        for offset in 0..MEMBERSHIP_CACHE_ROOMS_PER_SHARD {
            let room_id = id(first + offset as i64);
            resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || async {
                Ok(membership(room_id, 1, &[(member, 0, true)]))
            })
            .await
            .expect("load snapshot");
        }
        let oldest = cache.get_mut(&id(first)).expect("first snapshot");
        oldest.fetched_at -= Duration::from_secs(1);

        let room_id = id(first + MEMBERSHIP_CACHE_ROOMS_PER_SHARD as i64);
        resolve_membership(&mut cache, ttl, room_id, 1, &metrics, || async {
            Ok(membership(room_id, 1, &[(member, 0, true)]))
        })
        .await
        .expect("new snapshot");

        assert_eq!(cache.len(), MEMBERSHIP_CACHE_ROOMS_PER_SHARD);
        assert!(cache.contains_key(&room_id));
        assert!(!cache.contains_key(&id(first)));
    }

    #[test]
    fn node_deliveries_group_targets_by_gateway_node_with_existing_shape() {
        let event_id = id(9_223_372_036_854_775_001);
        let room_id = id(9_007_199_254_740_993);
        let frame = json!({
            "type": "message.created",
            "version": 5,
            "event_id": event_id.to_string(),
            "data": {
                "message_id": "9007199254740995",
                "room_id": room_id.to_string(),
                "room_seq": 7,
                "sender_id": "9007199254740997",
                "client_msg_id": "c1",
                "message_version": 1,
                "content_type": "text/plain",
                "content": "hello",
                "created_at": "2026-12-17T00:00:00Z",
                "room_acl_version": 2,
            },
        });
        let lease =
            |connection_id, user_id, device_id, session_id, node_id: &str| ConnectionLease {
                connection_id: id(connection_id),
                user_id: id(user_id),
                device_id: id(device_id),
                session_id: id(session_id),
                node_id: node_id.to_string(),
                node_generation: id(9_223_372_036_854_775_002),
                platform: "win32".into(),
                background: false,
            };
        let targets = vec![
            lease(
                9_223_372_036_854_775_011,
                9_007_199_254_740_993,
                9_007_199_254_740_995,
                9_007_199_254_740_997,
                "node-b",
            ),
            lease(
                9_223_372_036_854_775_010,
                9_007_199_254_740_993,
                9_007_199_254_740_995,
                9_007_199_254_740_997,
                "node-a",
            ),
            lease(
                9_223_372_036_854_775_012,
                9_007_199_254_740_999,
                9_007_199_254_740_995,
                9_007_199_254_740_997,
                "node-a",
            ),
        ];
        let deliveries = build_node_deliveries(&targets, event_id, "message.created", &frame)
            .expect("deliveries");
        assert_eq!(deliveries.len(), 2);
        assert_eq!(deliveries[0].0, "node-a");
        assert_eq!(deliveries[1].0, "node-b");

        let node_a: Value = serde_json::from_slice(&deliveries[0].1).expect("node-a payload");
        assert_eq!(
            keys(&node_a),
            vec!["event_id", "event_type", "frame", "node_id", "targets"]
        );
        assert_eq!(node_a["node_id"], "node-a");
        assert_eq!(node_a["event_id"], json!(event_id.to_string()));
        assert_eq!(node_a["event_type"], "message.created");
        assert_eq!(node_a["frame"], frame);
        assert_eq!(node_a["targets"].as_array().expect("targets").len(), 2);
        assert_eq!(
            keys(&node_a["targets"][0]),
            vec!["connection_id", "device_id", "session_id", "user_id"]
        );

        let node_b: Value = serde_json::from_slice(&deliveries[1].1).expect("node-b payload");
        assert_eq!(node_b["targets"].as_array().expect("targets").len(), 1);
        assert_eq!(
            node_b["targets"][0]["user_id"],
            json!(id(9_007_199_254_740_993).to_string())
        );
    }

    #[test]
    fn dlq_record_keeps_original_payload_reason_and_attempts() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let payload = envelope(
            "message.created",
            id(9_223_372_036_854_775_004),
            created_data(room_id),
        );
        let subject = push_subject(shard);
        let record = dlq_record("membership_fetch_failed", 3, &subject, &payload, true);
        assert_eq!(record["dlq_version"], 1);
        assert_eq!(record["reason"], "membership_fetch_failed");
        assert_eq!(record["attempts"], 3);
        assert_eq!(record["retry_exhausted"], true);
        assert_eq!(record["original_subject"], subject);
        assert_eq!(
            record["original"],
            serde_json::from_slice::<Value>(&payload).expect("payload json")
        );
        let expected_event_id = id(9_223_372_036_854_775_004).to_string();
        assert_eq!(
            original_event_id(&payload).as_deref(),
            Some(expected_event_id.as_str())
        );
        assert!(original_event_id(b"not-json").is_none());

        let invalid_json = dlq_record("invalid_envelope", 1, "$", b"not-json", false);
        assert_eq!(invalid_json["original"], "not-json");
        assert_eq!(invalid_json["retry_exhausted"], false);
    }

    #[test]
    fn retry_limit_and_consumer_naming_are_fixed() {
        assert!(!should_dead_letter(1, 10));
        assert!(!should_dead_letter(9, 10));
        assert!(should_dead_letter(10, 10));
        assert!(should_dead_letter(11, 10));
        assert!(should_dead_letter(1, 1));
        assert_eq!(push_owner_key(7), "syncwave:message:owner:push:7");
        assert_eq!(push_dlq_subject(7), "events.message.dlq.push.7");
        assert_eq!(STREAM_MESSAGE_TO_PUSH, "SYNCWAVE_MESSAGE_TO_PUSH");
        assert_eq!(STREAM_MESSAGE_DLQ, "SYNCWAVE_MESSAGE_DLQ");
    }

    #[test]
    fn offline_push_requires_a_created_history_message_with_the_offline_option() {
        let room_id = id(9_007_199_254_740_993);
        let shard = shard_for_room(room_id, 16);
        let subject = push_subject(shard);

        let created = envelope(
            "message.created",
            id(9_223_372_036_854_775_004),
            created_data(room_id),
        );
        let created = parse_push_event(&created, &subject, shard, 16).expect("created event");
        assert!(offline_push_created(&created.data).is_some());

        let mut disabled = created_data(room_id);
        disabled["metadata"]["options"]["is_offline_push"] = json!(false);
        let disabled = envelope("message.created", id(9_223_372_036_854_775_004), disabled);
        let disabled = parse_push_event(&disabled, &subject, shard, 16).expect("disabled event");
        assert!(offline_push_created(&disabled.data).is_none());

        let completed = envelope(
            "stream.completed",
            id(9_223_372_036_854_775_005),
            stream_completed_data(room_id, true),
        );
        let completed = parse_push_event(&completed, &subject, shard, 16).expect("completed event");
        assert!(offline_push_created(&completed.data).is_none());
    }
}
