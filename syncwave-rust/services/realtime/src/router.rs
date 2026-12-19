use crate::{
    config::RouterConfig,
    internal::{CollaborationClient, MembershipSnapshot},
    lease::{ConnectionLease, LeaseStore},
    protocol,
};
use async_nats::{
    jetstream::{self, consumer::PullConsumer, AckKind},
    HeaderMap,
};
use chrono::Utc;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_platform::{
    config::{Config, Service},
    health::Dependencies,
    id::SnowflakeId,
    SafeError,
};
use tokio_util::sync::CancellationToken;

const EVENTS_STREAM: &str = "SYNCWAVE_COLLABORATION_EVENTS";
const ROUTER_CONSUMER: &str = "realtime-router";
const DLQ_SUBJECT: &str = "events.realtime.dlq";
const MAX_ROUTE_ATTEMPTS: i64 = 5;
const EVENT_SCHEMA_VERSION: u32 = 2;

#[derive(Deserialize)]
struct Envelope {
    event_id: SnowflakeId,
    event_type: String,
    schema_version: u32,
    aggregate_id: SnowflakeId,
    aggregate_version: i64,
    data: Value,
}

#[derive(Deserialize)]
struct MessageCreatedData {
    room_id: SnowflakeId,
    room_seq: i64,
    room_acl_version: i64,
}

#[derive(Deserialize)]
struct MessageUpdatedData {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    message_version: i64,
    room_acl_version: i64,
}

#[derive(Clone)]
struct CachedMembership {
    snapshot: MembershipSnapshot,
    fetched_at: Instant,
}

/// Resolves the membership snapshot used for routing. The cache is only a
/// short-lived read accelerator with an ACL version guard; it is never used to
/// override an authoritative snapshot.
///
/// G2 hardening (fail-closed):
/// - member-set events (`room.created`/`room.member.changed`) force a fresh
///   authoritative snapshot even when a cached entry is still fresh;
/// - expired entries are removed before fetching, and any fetch failure or
///   insufficient/mismatched snapshot evicts the entry so a later message
///   event cannot fall back to pre-change membership;
/// - a failed refresh never leaves the previous snapshot behind.
async fn resolve_membership<F, Fut>(
    cache: &mut HashMap<SnowflakeId, CachedMembership>,
    cache_ttl: Duration,
    room_id: SnowflakeId,
    required_acl: i64,
    force_refresh: bool,
    fetch: F,
) -> Result<MembershipSnapshot, String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<MembershipSnapshot, String>>,
{
    if force_refresh {
        cache.remove(&room_id);
    } else if let Some(entry) = cache.get(&room_id) {
        if entry.fetched_at.elapsed() <= cache_ttl
            && entry.snapshot.usable_for_delivery(room_id, required_acl)
        {
            return Ok(entry.snapshot.clone());
        }
        cache.remove(&room_id);
    }
    let snapshot = match fetch().await {
        Ok(snapshot) => snapshot,
        Err(reason) => {
            cache.remove(&room_id);
            return Err(reason);
        }
    };
    if snapshot.room_id != room_id || snapshot.acl_version < required_acl {
        cache.remove(&room_id);
        return Err(String::from("membership_snapshot_stale"));
    }
    if !snapshot.usable_for_delivery(room_id, required_acl) {
        cache.remove(&room_id);
        return Err(String::from("membership_snapshot_invalid"));
    }
    cache.insert(
        room_id,
        CachedMembership {
            snapshot: snapshot.clone(),
            fetched_at: Instant::now(),
        },
    );
    Ok(snapshot)
}

#[derive(Debug)]
enum RouteError {
    Poison(&'static str),
    Retryable(String),
}

struct RouterState {
    config: RouterConfig,
    collaboration: CollaborationClient,
    leases: LeaseStore,
    js: jetstream::Context,
    nats: async_nats::Client,
    consumer: PullConsumer,
}

fn expected_subject(event_type: &str) -> Option<&'static str> {
    match event_type {
        "room.created" => Some("events.collaboration.room.created"),
        "room.member.changed" => Some("events.collaboration.room.member.changed"),
        "message.created" => Some("events.collaboration.message.created"),
        "message.updated" => Some("events.collaboration.message.updated"),
        _ => None,
    }
}

fn data_room_id(data: &Value) -> Option<SnowflakeId> {
    data.get("room_id")
        .and_then(Value::as_str)
        .and_then(|value| value.parse().ok())
}

fn parse_envelope(payload: &[u8], subject: &str) -> Result<Envelope, RouteError> {
    let envelope: Envelope =
        serde_json::from_slice(payload).map_err(|_| RouteError::Poison("invalid_envelope"))?;
    if envelope.schema_version != EVENT_SCHEMA_VERSION {
        return Err(RouteError::Poison("invalid_envelope"));
    }
    let expected = expected_subject(&envelope.event_type)
        .ok_or(RouteError::Poison("unsupported_event_type"))?;
    if expected != subject {
        return Err(RouteError::Poison("event_subject_mismatch"));
    }
    Ok(envelope)
}

impl RouterState {
    async fn from_env(deps: Arc<Dependencies>) -> Result<Self, SafeError> {
        let config = RouterConfig::from_env()?;
        let collaboration = CollaborationClient::new(
            &config.collaboration_internal_url,
            &config.collaboration_service_token,
        )?;
        let leases = LeaseStore::new(deps);
        let nats = async_nats::ConnectOptions::new()
            .user_and_password(config.nats_user.clone(), config.nats_password.clone())
            .connection_timeout(Duration::from_secs(5))
            .request_timeout(Some(Duration::from_secs(5)))
            .connect(&config.nats_url)
            .await
            .map_err(|_| SafeError("router_nats_unavailable"))?;
        let js = jetstream::new(nats.clone());
        let consumer: PullConsumer = js
            .get_stream(EVENTS_STREAM)
            .await
            .map_err(|_| SafeError("router_events_stream_unavailable"))?
            .get_consumer(ROUTER_CONSUMER)
            .await
            .map_err(|_| SafeError("router_consumer_unavailable"))?;
        Ok(Self {
            config,
            collaboration,
            leases,
            js,
            nats,
            consumer,
        })
    }

    async fn membership(
        &self,
        cache: &mut HashMap<SnowflakeId, CachedMembership>,
        room_id: SnowflakeId,
        required_acl: i64,
        force_refresh: bool,
    ) -> Result<MembershipSnapshot, RouteError> {
        let collaboration = &self.collaboration;
        resolve_membership(
            cache,
            self.config.membership_cache,
            room_id,
            required_acl,
            force_refresh,
            || async move {
                collaboration
                    .membership_snapshot(room_id)
                    .await
                    .map_err(|error| error.code)
            },
        )
        .await
        .map_err(RouteError::Retryable)
    }

    async fn route(
        &self,
        cache: &mut HashMap<SnowflakeId, CachedMembership>,
        payload: &[u8],
        subject: &str,
    ) -> Result<(), RouteError> {
        let envelope = parse_envelope(payload, subject)?;
        match envelope.event_type.as_str() {
            "room.created" | "room.member.changed" => {
                if data_room_id(&envelope.data) != Some(envelope.aggregate_id) {
                    return Err(RouteError::Poison("aggregate_room_mismatch"));
                }
                // Member-set changes must never be served from the short-lived
                // cache: force one authoritative snapshot refresh (and evict on
                // failure) so a disband/removal cannot leave old membership
                // usable for later lower-ACL message events.
                self.membership(
                    cache,
                    envelope.aggregate_id,
                    envelope.aggregate_version.max(1),
                    true,
                )
                .await?;
                Ok(())
            }
            "message.created" => {
                let data: MessageCreatedData = serde_json::from_value(envelope.data.clone())
                    .map_err(|_| RouteError::Poison("invalid_message_data"))?;
                if data.room_id != envelope.aggregate_id
                    || data.room_seq <= 0
                    || data.room_acl_version <= 0
                {
                    return Err(RouteError::Poison("invalid_message_data"));
                }
                self.publish_message(
                    cache,
                    &envelope,
                    data.room_id,
                    data.room_seq,
                    data.room_acl_version,
                )
                .await
            }
            "message.updated" => {
                let data: MessageUpdatedData = serde_json::from_value(envelope.data.clone())
                    .map_err(|_| RouteError::Poison("invalid_message_data"))?;
                if data.message_id != envelope.aggregate_id
                    || data.message_version <= 0
                    || data.message_version != envelope.aggregate_version
                    || data.room_seq <= 0
                    || data.room_acl_version <= 0
                    || envelope.data.get("content").is_some()
                {
                    return Err(RouteError::Poison("invalid_message_updated"));
                }
                self.publish_message(
                    cache,
                    &envelope,
                    data.room_id,
                    data.room_seq,
                    data.room_acl_version,
                )
                .await
            }
            _ => Err(RouteError::Poison("unsupported_event_type")),
        }
    }

    async fn publish_message(
        &self,
        cache: &mut HashMap<SnowflakeId, CachedMembership>,
        envelope: &Envelope,
        room_id: SnowflakeId,
        room_seq: i64,
        room_acl_version: i64,
    ) -> Result<(), RouteError> {
        let snapshot = self
            .membership(cache, room_id, room_acl_version, false)
            .await?;
        let visible: Vec<SnowflakeId> = snapshot
            .members
            .iter()
            .filter(|member| member.join_seq < room_seq)
            .map(|member| member.user_id)
            .collect();
        let targets = self
            .leases
            .load_targets(&visible)
            .await
            .map_err(|_| RouteError::Retryable("lease_lookup_failed".into()))?;
        if targets.is_empty() {
            return Ok(());
        }
        let frame =
            protocol::message_event(envelope.event_id, &envelope.event_type, &envelope.data);
        let mut by_node: HashMap<String, Vec<ConnectionLease>> = HashMap::new();
        for lease in targets {
            by_node
                .entry(lease.node_id.clone())
                .or_default()
                .push(lease);
        }
        for (node_id, leases) in by_node {
            let node_targets: Vec<Value> = leases
                .iter()
                .map(|lease| {
                    json!({
                        "connection_id": lease.connection_id,
                        "user_id": lease.user_id,
                        "device_id": lease.device_id,
                        "session_id": lease.session_id,
                    })
                })
                .collect();
            let payload = json!({
                "node_id": node_id,
                "event_id": &envelope.event_id,
                "event_type": &envelope.event_type,
                "targets": node_targets,
                "frame": frame.clone(),
            });
            let bytes = serde_json::to_vec(&payload)
                .map_err(|_| RouteError::Retryable("node_payload_encoding_failed".into()))?;
            let subject = format!("delivery.node.{node_id}");
            if self.nats.publish(subject, bytes.into()).await.is_err() {
                tracing::warn!(code = "router_core_publish_failed");
            }
        }
        if self.nats.flush().await.is_err() {
            tracing::warn!(code = "router_core_flush_failed");
        }
        Ok(())
    }

    async fn publish_dlq(
        &self,
        raw: &[u8],
        subject: &str,
        reason: &'static str,
        stream_sequence: u64,
        attempts: i64,
    ) -> Result<(), ()> {
        let original: Value = serde_json::from_slice(raw)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(raw).into_owned()));
        let event_id = original
            .get("event_id")
            .and_then(Value::as_str)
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
        let payload = match serde_json::to_vec(&record) {
            Ok(payload) => payload,
            Err(_) => return Err(()),
        };
        let mut headers = HeaderMap::new();
        headers.insert("Nats-Msg-Id", format!("dlq:{event_id}"));
        headers.insert("X-Syncwave-Dlq-Reason", reason);
        headers.insert("X-Syncwave-Source-Subject", subject);
        let publish = tokio::time::timeout(Duration::from_secs(5), async {
            let ack = self
                .js
                .publish_with_headers(DLQ_SUBJECT, headers, payload.into())
                .await
                .map_err(|_| ())?;
            ack.await.map_err(|_| ())?;
            Ok::<(), ()>(())
        })
        .await;
        if matches!(publish, Ok(Ok(()))) {
            Ok(())
        } else {
            Err(())
        }
    }

    async fn dead_letter(
        &self,
        message: async_nats::jetstream::Message,
        raw: &[u8],
        subject: &str,
        reason: &'static str,
        stream_sequence: u64,
        attempts: i64,
    ) {
        if self
            .publish_dlq(raw, subject, reason, stream_sequence, attempts)
            .await
            .is_ok()
        {
            if message.ack().await.is_err() {
                tracing::warn!(
                    code = "router_ack_failed",
                    stream_sequence = stream_sequence
                );
            }
        } else {
            tracing::warn!(
                code = "router_dlq_publish_failed",
                stream_sequence = stream_sequence
            );
            let _ = message
                .ack_with(AckKind::Nak(Some(Duration::from_secs(1))))
                .await;
        }
    }

    async fn handle_message(
        &self,
        cache: &mut HashMap<SnowflakeId, CachedMembership>,
        message: async_nats::jetstream::Message,
    ) {
        let (delivered, stream_sequence) = match message.info() {
            Ok(info) => (info.delivered, info.stream_sequence),
            Err(_) => (1, 0),
        };
        let raw = message.payload.clone();
        let subject = message.subject.to_string();
        match self.route(cache, &raw, &subject).await {
            Ok(()) => {
                if message.ack().await.is_err() {
                    tracing::warn!(
                        code = "router_ack_failed",
                        stream_sequence = stream_sequence
                    );
                }
            }
            Err(RouteError::Poison(reason)) => {
                tracing::warn!(
                    code = "router_poison",
                    reason = reason,
                    stream_sequence = stream_sequence
                );
                self.dead_letter(message, &raw, &subject, reason, stream_sequence, delivered)
                    .await;
            }
            Err(RouteError::Retryable(reason)) => {
                if delivered >= MAX_ROUTE_ATTEMPTS {
                    tracing::warn!(
                        code = "router_retry_exhausted",
                        reason = %reason,
                        stream_sequence = stream_sequence
                    );
                    self.dead_letter(
                        message,
                        &raw,
                        &subject,
                        "route_retry_exhausted",
                        stream_sequence,
                        delivered,
                    )
                    .await;
                } else {
                    tracing::warn!(
                        code = "router_retryable",
                        reason = %reason,
                        stream_sequence = stream_sequence,
                        delivered = delivered
                    );
                    if message
                        .ack_with(AckKind::Nak(Some(Duration::from_secs(1))))
                        .await
                        .is_err()
                    {
                        tracing::warn!(
                            code = "router_nak_failed",
                            stream_sequence = stream_sequence
                        );
                    }
                }
            }
        }
    }

    async fn run(&self, stop: &CancellationToken) -> Result<(), SafeError> {
        let mut cache = HashMap::new();
        while !stop.is_cancelled() {
            let mut messages = match self
                .consumer
                .fetch()
                .max_messages(10)
                .expires(Duration::from_secs(2))
                .messages()
                .await
            {
                Ok(messages) => messages,
                Err(_) => {
                    tracing::warn!(code = "router_fetch_failed");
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
                    Ok(message) => self.handle_message(&mut cache, message).await,
                    Err(_) => tracing::warn!(code = "router_message_receive_failed"),
                }
            }
        }
        Ok(())
    }
}

pub async fn serve() -> Result<(), SafeError> {
    let platform_config = Config::from_env(Service::Realtime)?;
    let deps = Dependencies::start(&platform_config).await?;
    let state = match RouterState::from_env(deps.clone()).await {
        Ok(state) => state,
        Err(error) => {
            deps.close().await;
            return Err(error);
        }
    };
    let stop = CancellationToken::new();
    let signal_stop = stop.clone();
    tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal_stop.cancel();
    });
    tracing::info!(
        code = "router_started",
        protocol_version = protocol::PROTOCOL_VERSION
    );
    let result = state.run(&stop).await;
    tracing::info!(code = "router_stopped");
    deps.close().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::internal::MembershipMember;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    fn membership(
        room_id: SnowflakeId,
        acl_version: i64,
        members: &[SnowflakeId],
    ) -> MembershipSnapshot {
        let members: Vec<MembershipMember> = members
            .iter()
            .map(|user_id| MembershipMember {
                user_id: *user_id,
                membership_epoch: 1,
                join_seq: 0,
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

    async fn counted_snapshot(
        calls: &AtomicUsize,
        room_id: SnowflakeId,
        acl_version: i64,
        members: Vec<SnowflakeId>,
    ) -> Result<MembershipSnapshot, String> {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(membership(room_id, acl_version, &members))
    }

    #[tokio::test]
    async fn fresh_membership_cache_serves_within_ttl_without_refetch() {
        let mut cache = HashMap::new();
        let room_id = id(1_000_000_000_000_100);
        let member = id(1_000_000_000_000_200);
        let calls = AtomicUsize::new(0);
        let ttl = Duration::from_secs(60);
        let first = resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect("initial snapshot");
        let second = resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect("cached snapshot");
        assert_eq!(first.members.len(), 1);
        assert_eq!(second.members.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn member_set_event_force_refreshes_fresh_cache_and_replaces_it() {
        let mut cache = HashMap::new();
        let room_id = id(1_000_000_000_000_300);
        let member = id(1_000_000_000_000_400);
        let calls = AtomicUsize::new(0);
        let ttl = Duration::from_secs(60);
        let seeded = resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect("seed snapshot");
        assert_eq!(seeded.members.len(), 1);

        // A member-set event forces a refresh even though the cached entry is
        // still fresh; disband returns an empty member set at the same ACL.
        let refreshed = resolve_membership(&mut cache, ttl, room_id, 1, true, || {
            counted_snapshot(&calls, room_id, 1, vec![])
        })
        .await
        .expect("forced refresh");
        assert!(refreshed.members.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Later message events consume the refreshed empty snapshot and must
        // not fall back to the old member.
        let cached = resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect("cached disbanded snapshot");
        assert!(cached.members.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn failed_forced_refresh_evicts_cached_membership_fail_closed() {
        let mut cache = HashMap::new();
        let room_id = id(1_000_000_000_000_500);
        let member = id(1_000_000_000_000_600);
        let calls = AtomicUsize::new(0);
        let ttl = Duration::from_secs(60);
        resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect("seed snapshot");
        assert!(cache.contains_key(&room_id));

        let error = resolve_membership(&mut cache, ttl, room_id, 1, true, || async {
            Err(String::from("dependency_unavailable"))
        })
        .await
        .expect_err("failed refresh");
        assert_eq!(error, "dependency_unavailable");
        assert!(!cache.contains_key(&room_id));

        // The next message event cannot reuse the old member; it must fetch and
        // can only succeed with an authoritative answer.
        let next = resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![])
        })
        .await
        .expect("refetch");
        assert!(next.members.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn insufficient_snapshot_version_evicts_cache_instead_of_old_members() {
        let mut cache = HashMap::new();
        let room_id = id(1_000_000_000_000_700);
        let member = id(1_000_000_000_000_800);
        let calls = AtomicUsize::new(0);
        let ttl = Duration::from_secs(60);
        resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect("seed snapshot");

        let error = resolve_membership(&mut cache, ttl, room_id, 2, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect_err("stale snapshot");
        assert_eq!(error, "membership_snapshot_stale");
        assert!(!cache.contains_key(&room_id));

        let next = resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![])
        })
        .await
        .expect("refetch");
        assert!(next.members.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn mismatched_room_snapshot_is_rejected_and_cache_evicted() {
        let mut cache = HashMap::new();
        let room_id = id(1_000_000_000_000_900);
        let other_room = id(1_000_000_000_001_000);
        let member = id(1_000_000_000_001_100);
        let ttl = Duration::from_secs(60);
        let calls = AtomicUsize::new(0);
        resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect("seed snapshot");

        // The cached snapshot is acl_version=1; requiring acl_version=2 forces a
        // fetch, which returns a snapshot for another room and must be rejected.
        let error = resolve_membership(&mut cache, ttl, room_id, 2, false, || async {
            Ok(membership(other_room, 5, &[member]))
        })
        .await
        .expect_err("mismatched snapshot");
        assert_eq!(error, "membership_snapshot_stale");
        assert!(!cache.contains_key(&room_id));
    }

    #[tokio::test]
    async fn expired_cache_failure_does_not_leave_stale_membership() {
        let mut cache = HashMap::new();
        let room_id = id(1_000_000_000_001_200);
        let member = id(1_000_000_000_001_300);
        let calls = AtomicUsize::new(0);
        let ttl = Duration::from_millis(1);
        resolve_membership(&mut cache, ttl, room_id, 1, false, || {
            counted_snapshot(&calls, room_id, 1, vec![member])
        })
        .await
        .expect("seed snapshot");
        tokio::time::sleep(Duration::from_millis(10)).await;
        let error = resolve_membership(&mut cache, ttl, room_id, 1, false, || async {
            Err(String::from("dependency_unavailable"))
        })
        .await
        .expect_err("expired cache must refetch and fail");
        assert_eq!(error, "dependency_unavailable");
        assert!(!cache.contains_key(&room_id));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    fn envelope(
        event_type: &str,
        schema_version: u32,
        event_id: SnowflakeId,
        aggregate_id: SnowflakeId,
        data: Value,
    ) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "event_id": event_id.to_string(),
            "event_type": event_type,
            "schema_version": schema_version,
            "aggregate_id": aggregate_id.to_string(),
            "aggregate_version": 3,
            "occurred_at": "2026-12-16T00:00:00Z",
            "trace_id": "0123456789abcdef0123456789abcdef",
            "data": data,
        }))
        .expect("envelope encoding")
    }

    #[test]
    fn envelope_requires_schema_version_two() {
        let event_id = id(9_223_372_036_854_775_001);
        let room_id = id(9_007_199_254_740_993);
        let data = json!({ "room_id": room_id.to_string() });
        let current = envelope("room.created", 2, event_id, room_id, data.clone());
        let parsed =
            parse_envelope(&current, "events.collaboration.room.created").expect("v2 envelope");
        assert_eq!(parsed.event_id, event_id);
        assert_eq!(parsed.aggregate_id, room_id);
        assert_eq!(data_room_id(&parsed.data), Some(room_id));

        let legacy = envelope("room.created", 1, event_id, room_id, data);
        assert!(matches!(
            parse_envelope(&legacy, "events.collaboration.room.created"),
            Err(RouteError::Poison("invalid_envelope"))
        ));
    }

    #[test]
    fn envelope_rejects_legacy_uuid_payloads_and_subject_mismatch() {
        let event_id = id(9_223_372_036_854_775_001);
        let room_id = id(9_007_199_254_740_993);
        let valid = envelope(
            "room.member.changed",
            2,
            event_id,
            room_id,
            json!({ "room_id": room_id.to_string() }),
        );
        assert!(matches!(
            parse_envelope(&valid, "events.collaboration.message.created"),
            Err(RouteError::Poison("event_subject_mismatch"))
        ));
        assert!(parse_envelope(&valid, "events.collaboration.room.member.changed").is_ok());

        let unknown_type = envelope("message.edited", 2, event_id, room_id, json!({}));
        assert!(matches!(
            parse_envelope(&unknown_type, "events.collaboration.message.edited"),
            Err(RouteError::Poison("unsupported_event_type"))
        ));

        let legacy = serde_json::to_vec(&json!({
            "event_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac11",
            "event_type": "room.created",
            "schema_version": 2,
            "aggregate_id": room_id.to_string(),
            "aggregate_version": 1,
            "data": { "room_id": room_id.to_string() },
        }))
        .expect("legacy encoding");
        assert!(matches!(
            parse_envelope(&legacy, "events.collaboration.room.created"),
            Err(RouteError::Poison("invalid_envelope"))
        ));

        assert_eq!(
            data_room_id(&json!({ "room_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac11" })),
            None
        );
        assert_eq!(
            data_room_id(&json!({ "room_id": 9_007_199_254_740_993i64 })),
            None
        );
    }

    #[test]
    fn router_consumer_contract_stays_four_events_schema_two_and_rejects_files_events() {
        assert_eq!(EVENTS_STREAM, "SYNCWAVE_COLLABORATION_EVENTS");
        assert_eq!(ROUTER_CONSUMER, "realtime-router");
        assert_eq!(DLQ_SUBJECT, "events.realtime.dlq");
        assert_eq!(EVENT_SCHEMA_VERSION, 2);
        assert_eq!(protocol::PROTOCOL_VERSION, 5);
        let event_id = id(9_223_372_036_854_775_001);
        let room_id = id(9_007_199_254_740_993);
        for (event_type, subject) in [
            ("room.created", "events.collaboration.room.created"),
            (
                "room.member.changed",
                "events.collaboration.room.member.changed",
            ),
            ("message.created", "events.collaboration.message.created"),
            ("message.updated", "events.collaboration.message.updated"),
        ] {
            assert_eq!(expected_subject(event_type), Some(subject));
            let payload = envelope(
                event_type,
                2,
                event_id,
                room_id,
                json!({ "room_id": room_id.to_string() }),
            );
            assert!(parse_envelope(&payload, subject).is_ok());
        }

        for event_type in [
            "file.reference.confirmed",
            "file.reference.released",
            "file.scope.released",
        ] {
            assert_eq!(expected_subject(event_type), None);
            let payload = envelope(
                event_type,
                2,
                event_id,
                room_id,
                json!({ "room_id": room_id.to_string() }),
            );
            for subject in [
                "events.files.file_reference.confirmed",
                "events.collaboration.message.created",
                "events.collaboration.file.reference.confirmed",
            ] {
                assert!(matches!(
                    parse_envelope(&payload, subject),
                    Err(RouteError::Poison("unsupported_event_type"))
                ));
            }
        }

        let schema_three = envelope(
            "room.created",
            3,
            event_id,
            room_id,
            json!({ "room_id": room_id.to_string() }),
        );
        assert!(matches!(
            parse_envelope(&schema_three, "events.collaboration.room.created"),
            Err(RouteError::Poison("invalid_envelope"))
        ));
    }

    #[test]
    fn routed_frames_use_protocol_five_and_keep_file_content_opaque() {
        let event_id = id(9_223_372_036_854_775_001);
        let data = json!({
            "room_id": "9007199254740993",
            "message_id": "9007199254740995",
            "room_seq": 7,
            "room_acl_version": 2,
            "message_version": 1,
            "sender_id": "9007199254740997",
            "content_type": "file",
            "content": "{\"file_id\":\"9007199254740999\"}",
        });
        let frame = protocol::message_event(event_id, "message.created", &data);
        assert_eq!(frame["type"], "message.created");
        assert_eq!(frame["version"], 5);
        assert_eq!(frame["event_id"], json!(event_id.to_string()));
        assert_eq!(frame["data"], data);
        assert_eq!(frame["data"]["content_type"], "file");
        assert_eq!(
            frame["data"]["content"],
            "{\"file_id\":\"9007199254740999\"}"
        );
        assert!(frame["data"].get("url").is_none());
        assert!(frame["data"].get("storage_key").is_none());

        let updated = json!({
            "message_id": "9007199254740995",
            "room_id": "9007199254740993",
            "room_seq": 7,
            "message_version": 2,
            "room_acl_version": 2,
            "recalled_at": "2026-12-17T00:00:00Z",
        });
        let updated_frame = protocol::message_event(event_id, "message.updated", &updated);
        assert_eq!(updated_frame["version"], 5);
        assert_eq!(updated_frame["data"], updated);
        assert!(updated_frame["data"].get("content").is_none());
    }

    #[test]
    fn member_changed_payloads_with_role_or_disband_fields_remain_routable() {
        let event_id = id(9_223_372_036_854_775_001);
        let room_id = id(9_007_199_254_740_993);
        let admin_payload = envelope(
            "room.member.changed",
            2,
            event_id,
            room_id,
            json!({
                "room_id": room_id.to_string(),
                "user_id": "9007199254740993",
                "operation": "role_changed",
                "membership_epoch": 2,
                "acl_version": 3,
                "join_seq": 4,
                "role": "admin",
                "muted_until": null,
            }),
        );
        let parsed = parse_envelope(&admin_payload, "events.collaboration.room.member.changed")
            .expect("admin role payload envelope");
        assert_eq!(data_room_id(&parsed.data), Some(room_id));

        let disband_payload = envelope(
            "room.member.changed",
            2,
            event_id,
            room_id,
            json!({
                "room_id": room_id.to_string(),
                "operation": "disbanded",
                "acl_version": 4,
                "status": "disbanded",
            }),
        );
        let parsed = parse_envelope(&disband_payload, "events.collaboration.room.member.changed")
            .expect("disband payload envelope");
        assert_eq!(data_room_id(&parsed.data), Some(room_id));
    }

    #[test]
    fn message_payloads_require_snowflake_ids() {
        let created: MessageCreatedData = serde_json::from_value(json!({
            "room_id": "9223372036854775807",
            "room_seq": 5,
            "room_acl_version": 2,
        }))
        .expect("snowflake message.created");
        assert_eq!(created.room_id.get(), 9_223_372_036_854_775_807);

        assert!(serde_json::from_value::<MessageCreatedData>(json!({
            "room_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac11",
            "room_seq": 5,
            "room_acl_version": 2,
        }))
        .is_err());

        let updated: MessageUpdatedData = serde_json::from_value(json!({
            "message_id": "9007199254740993",
            "room_id": "9223372036854775807",
            "room_seq": 5,
            "message_version": 2,
            "room_acl_version": 3,
        }))
        .expect("snowflake message.updated");
        assert_eq!(updated.message_id.get(), 9_007_199_254_740_993);
    }
}
