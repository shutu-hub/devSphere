use crate::{
    identity::IdentityClient,
    rtc::{
        current_seats, draining_nodes, filter_active_seats, lock_media_placement, LeaseCheck,
        MediaNodeCredentials, MediaTokenIssuer,
    },
    rtc_media_events::{
        apply_disconnected, apply_joined, lock_room_and_call, EventError, MediaConnection,
        RECONNECT_SECONDS,
    },
    rtc_outbox::enqueue_change,
};
use chrono::Utc;
use futures_util::{stream, StreamExt};
use reqwest::{header::CONTENT_TYPE, Client, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, SnowflakeId},
    telemetry::Metrics,
    SafeError,
};
use tokio::time::{self, Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;
use url::{Host, Url};

const OBSERVATION_PATH: &str = "/internal/v1/rtc/room-observations";
const CLAIM_LIMIT: i64 = 32;
const MAX_PARTICIPANTS: usize = 16;
const RESPONSE_LIMIT: usize = 128 * 1024;
const NODE_REQUEST_TIMEOUT: Duration = Duration::from_millis(750);
const APPLY_WINDOW: Duration = Duration::from_secs(2);
const TAKEOVER_WINDOW: Duration = Duration::from_secs(4);
const OUTAGE_CONFIRMATION_DELAY: Duration = Duration::from_millis(250);
const TAKEOVERS_BLOCKED: &str = "syncwave_rtc_takeovers_blocked_total";
const TAKEOVERS_COMMITTED: &str = "syncwave_rtc_takeovers_committed_total";

#[derive(Clone)]
pub(crate) struct MediaReconciler {
    client: Client,
    nodes: Arc<HashMap<String, ObservationNode>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeConfig {
    node_id: String,
    url: String,
    token: String,
}

struct ObservationNode {
    url: Url,
    token: String,
}

#[derive(Clone, Copy)]
struct ReconcileRuntime<'a> {
    pool: &'a PgPool,
    ids: &'a IdGenerator,
    identity: &'a IdentityClient,
    issuer: Option<&'a MediaTokenIssuer>,
    metrics: &'a Metrics,
}

#[derive(Debug)]
enum ProbeError {
    Unreachable,
    Rejected,
}

#[derive(sqlx::FromRow)]
struct ProbeCall {
    call_id: SnowflakeId,
    room_generation: i64,
    version: i64,
    media_node_id: String,
}

impl ProbeCall {
    fn media_room(&self) -> String {
        format!("rtc_{}_{}", self.call_id, self.room_generation)
    }
}

#[derive(Serialize)]
struct ProbeRequest {
    nonce: String,
    rooms: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeResponse {
    nonce: String,
    rooms: Vec<ObservedRoom>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservedRoom {
    room: String,
    participants: Vec<ObservedParticipant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservedParticipant {
    identity: String,
    sid: String,
    joined_at_ms: i64,
}

#[derive(sqlx::FromRow)]
struct ConnectedSeat {
    participant_id: SnowflakeId,
    seat_generation: i64,
    provider_sid: String,
}

impl ConnectedSeat {
    fn is_observed(&self, connection: &MediaConnection) -> bool {
        self.participant_id == connection.scope.participant_id
            && self.seat_generation == connection.scope.seat_generation
            && self.provider_sid == connection.sid
    }
}

impl MediaReconciler {
    pub(crate) fn load(
        raw: Option<&str>,
        media_nodes: &MediaNodeCredentials,
        media_secret: Option<&str>,
        reserved_secrets: &[&str],
    ) -> Result<Option<Self>, SafeError> {
        let Some(raw) = raw else { return Ok(None) };
        let invalid = || SafeError("config_invalid_rtc_observation_nodes");
        if raw.len() > 64 * 1024 {
            return Err(invalid());
        }
        let config: Vec<NodeConfig> = serde_json::from_str(raw).map_err(|_| invalid())?;
        if config.is_empty() || config.len() > 128 {
            return Err(invalid());
        }
        let mut nodes = HashMap::with_capacity(config.len());
        let mut tokens = HashSet::new();
        for node in &config {
            if !media_nodes.contains(&node.node_id)
                || nodes.contains_key(&node.node_id)
                || !(32..=256).contains(&node.token.len())
                || !node.token.bytes().all(|byte| byte.is_ascii_graphic())
                || Some(node.token.as_str()) == media_secret
                || reserved_secrets.contains(&node.token.as_str())
                || media_nodes.authenticate(&node.token).is_some()
                || !tokens.insert(node.token.as_str())
            {
                return Err(invalid());
            }
            let url = Url::parse(&node.url).map_err(|_| invalid())?;
            if !valid_observation_url(&url) {
                return Err(invalid());
            }
            nodes.insert(
                node.node_id.clone(),
                ObservationNode {
                    url,
                    token: node.token.clone(),
                },
            );
        }
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(NODE_REQUEST_TIMEOUT)
            .build()
            .map_err(|_| invalid())?;
        Ok(Some(Self {
            client,
            nodes: Arc::new(nodes),
        }))
    }

    pub(crate) fn tokens(&self) -> impl Iterator<Item = &str> {
        self.nodes.values().map(|node| node.token.as_str())
    }

    pub(crate) async fn run(
        &self,
        pool: &PgPool,
        ids: &IdGenerator,
        identity: &IdentityClient,
        issuer: Option<&MediaTokenIssuer>,
        metrics: &Metrics,
        stop: CancellationToken,
    ) {
        metrics.counter_add(TAKEOVERS_BLOCKED, 0);
        metrics.counter_add(TAKEOVERS_COMMITTED, 0);
        let runtime = ReconcileRuntime {
            pool,
            ids,
            identity,
            issuer,
            metrics,
        };
        let mut node_ids: Vec<_> = self.nodes.keys().cloned().collect();
        node_ids.sort_unstable();
        let mut tick = time::interval(Duration::from_millis(250));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick.tick() => {}
            }
            let result = tokio::select! {
                _ = stop.cancelled() => return,
                result = self.poll(runtime, &node_ids) => result,
            };
            if let Err(error) = result {
                let sqlstate = error.as_database_error().and_then(|error| error.code());
                tracing::warn!(
                    code = "rtc_media_observation_claim_failed",
                    sqlstate = sqlstate.as_deref()
                );
            }
        }
    }

    async fn poll(
        &self,
        runtime: ReconcileRuntime<'_>,
        node_ids: &[String],
    ) -> Result<(), sqlx::Error> {
        let claimed: Vec<ProbeCall> = sqlx::query_as(
            "WITH due AS (SELECT id FROM rtc_calls WHERE state IN ('joining', 'active') \
               AND media_node_id = ANY($1) AND next_media_probe_at <= statement_timestamp() \
               ORDER BY next_media_probe_at, id LIMIT $2 FOR UPDATE SKIP LOCKED) \
             UPDATE rtc_calls c SET next_media_probe_at = statement_timestamp() + interval '2 seconds' \
             FROM due WHERE c.id = due.id RETURNING c.id AS call_id, c.room_generation, c.version, c.media_node_id",
        ).bind(node_ids).bind(CLAIM_LIMIT).fetch_all(runtime.pool).await?;
        let mut by_node: HashMap<String, Vec<ProbeCall>> = HashMap::new();
        for call in claimed {
            by_node
                .entry(call.media_node_id.clone())
                .or_default()
                .push(call);
        }
        let started = Instant::now();
        stream::iter(by_node)
            .for_each_concurrent(4, |(id, calls)| async move {
                match time::timeout_at(
                    started + TAKEOVER_WINDOW,
                    self.reconcile_node(runtime, node_ids, &id, calls, started + APPLY_WINDOW),
                )
                .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        tracing::debug!(code = "rtc_media_observation_rejected", ?error)
                    }
                    Err(_) => tracing::debug!(code = "rtc_media_observation_expired"),
                }
            })
            .await;
        Ok(())
    }

    async fn reconcile_node(
        &self,
        runtime: ReconcileRuntime<'_>,
        node_ids: &[String],
        id: &str,
        calls: Vec<ProbeCall>,
        snapshot_deadline: Instant,
    ) -> Result<(), EventError> {
        let observe = || self.observe_node(&self.nodes[id], &calls);
        let result = match observe().await {
            Err(ProbeError::Unreachable) if runtime.issuer.is_some() => {
                time::sleep(OUTAGE_CONFIRMATION_DELAY).await;
                observe().await
            }
            result => result,
        };
        match result {
            Ok(validated) => {
                time::timeout_at(snapshot_deadline, async {
                    for (call, connections) in calls.iter().zip(validated) {
                        apply_snapshot(
                            runtime.pool,
                            runtime.ids,
                            runtime.identity,
                            id,
                            call,
                            connections,
                        )
                        .await?;
                    }
                    Ok::<(), EventError>(())
                })
                .await
                .map_err(|_| EventError::Unavailable)??;
            }
            Err(ProbeError::Unreachable) => {
                let Some(issuer) = runtime.issuer else {
                    return Err(EventError::Unavailable);
                };
                let draining = draining_nodes(runtime.pool).await?;
                for standby in node_ids.iter().filter(|node| {
                    node.as_str() != id
                        && !draining.contains(*node)
                        && issuer.has_signaling_node(node)
                }) {
                    if self
                        .observe_node(&self.nodes[standby], &calls)
                        .await
                        .is_ok()
                    {
                        for call in &calls {
                            if apply_takeover(
                                runtime.pool,
                                runtime.ids,
                                runtime.identity,
                                id,
                                standby,
                                call,
                            )
                            .await?
                            {
                                runtime.metrics.counter_inc(TAKEOVERS_COMMITTED);
                            }
                        }
                        return Ok(());
                    }
                }
                runtime.metrics.counter_inc(TAKEOVERS_BLOCKED);
                return Err(EventError::Unavailable);
            }
            Err(ProbeError::Rejected) => return Err(EventError::Invalid),
        }
        Ok(())
    }

    async fn observe_node(
        &self,
        node: &ObservationNode,
        calls: &[ProbeCall],
    ) -> Result<Vec<Vec<MediaConnection>>, ProbeError> {
        let request = ProbeRequest {
            nonce: random_correlation_id(),
            rooms: calls.iter().map(ProbeCall::media_room).collect(),
        };
        let mut response = self
            .client
            .post(node.url.clone())
            .bearer_auth(&node.token)
            .json(&request)
            .send()
            .await
            .map_err(|error| {
                if error.is_connect() || error.is_timeout() {
                    ProbeError::Unreachable
                } else {
                    ProbeError::Rejected
                }
            })?;
        if matches!(
            response.status(),
            StatusCode::SERVICE_UNAVAILABLE | StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT
        ) {
            return Err(ProbeError::Unreachable);
        }
        if response.status() != StatusCode::OK
            || response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                != Some("application/json")
        {
            return Err(ProbeError::Rejected);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ProbeError::Rejected)? {
            if chunk.len() > RESPONSE_LIMIT - body.len() {
                return Err(ProbeError::Rejected);
            }
            body.extend_from_slice(&chunk);
        }
        let reply: ProbeResponse =
            serde_json::from_slice(&body).map_err(|_| ProbeError::Rejected)?;
        validate_batch(&request, calls, reply).map_err(|_| ProbeError::Rejected)
    }
}

async fn apply_takeover(
    pool: &PgPool,
    ids: &IdGenerator,
    identity: &IdentityClient,
    source: &str,
    standby: &str,
    call: &ProbeCall,
) -> Result<bool, EventError> {
    let seats: Vec<(SnowflakeId, i64)> = sqlx::query_as(
        "SELECT participant_id, seat_generation FROM rtc_call_members \
         WHERE call_id = $1 AND state IN ('joining', 'joined') AND participant_id IS NOT NULL",
    )
    .bind(call.call_id)
    .fetch_all(pool)
    .await?;
    let checks: Vec<_> = seats
        .into_iter()
        .map(|(participant_id, seat_generation)| LeaseCheck {
            call_id: call.call_id,
            room_generation: call.room_generation,
            participant_id,
            seat_generation,
        })
        .collect();
    if checks.is_empty() {
        return Ok(false);
    }
    let approved =
        filter_active_seats(identity, current_seats(pool, source, &checks).await?).await?;
    if approved.is_empty() {
        return Ok(false);
    }
    let mut tx = pool.begin().await?;
    let room = lock_room_and_call(
        &mut tx,
        source,
        call.call_id,
        call.room_generation,
        Some(call.version),
        true,
    )
    .await?;
    if let Some(room) = room {
        let current = current_seats(&mut *tx, source, &checks).await?;
        let participants: Vec<_> = current
            .into_iter()
            .filter(|seat| approved.iter().any(|prior| seat.same_binding(prior)))
            .map(|seat| seat.participant_id)
            .collect();
        if !participants.is_empty() {
            lock_media_placement(&mut tx).await?;
            if draining_nodes(&mut *tx).await?.contains(standby) {
                return Ok(false);
            }
            sqlx::query(
                "UPDATE rtc_call_members SET provider_sid = NULL, provider_joined_at_ms = NULL, \
                 media_deadline = LEAST(media_deadline, statement_timestamp() + $3::int * interval '1 second') \
                 WHERE call_id = $1 AND participant_id = ANY($2)",
            ).bind(call.call_id).bind(&participants).bind(RECONNECT_SECONDS).execute(&mut *tx).await?;
            let version: i64 = sqlx::query_scalar(
                "UPDATE rtc_calls SET media_node_id = $2, room_generation = room_generation + 1, \
                 version = version + 1, next_media_probe_at = statement_timestamp() WHERE id = $1 RETURNING version",
            ).bind(call.call_id).bind(standby).fetch_one(&mut *tx).await?;
            enqueue_change(&mut tx, ids, call.call_id, room.id, version).await?;
            tx.commit().await?;
            tracing::info!(code = "rtc_media_owner_reassigned");
            return Ok(true);
        }
    }
    tx.commit().await?;
    Ok(false)
}

fn valid_observation_url(url: &Url) -> bool {
    let trusted_scheme = match (url.scheme(), url.host()) {
        ("https", Some(_)) => true,
        ("http", Some(Host::Ipv4(ip))) => ip.is_loopback() || ip.is_private(),
        ("http", Some(Host::Ipv6(ip))) => ip.is_loopback() || ip.is_unique_local(),
        _ => false,
    };
    trusted_scheme
        && url.path() == OBSERVATION_PATH
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

fn validate_batch(
    request: &ProbeRequest,
    calls: &[ProbeCall],
    reply: ProbeResponse,
) -> Result<Vec<Vec<MediaConnection>>, EventError> {
    if reply.nonce != request.nonce || reply.rooms.len() != calls.len() {
        return Err(EventError::Invalid);
    }
    let bound = Utc::now().timestamp_millis() + 5000;
    calls
        .iter()
        .zip(&request.rooms)
        .zip(reply.rooms)
        .map(|((call, expected), row)| {
            if &row.room != expected || row.participants.len() > MAX_PARTICIPANTS {
                return Err(EventError::Invalid);
            }
            let mut seen = HashSet::new();
            let mut seen_sids = HashSet::new();
            let mut participants = Vec::with_capacity(row.participants.len());
            for remote in row.participants {
                if remote.joined_at_ms > bound || !seen_sids.insert(remote.sid.clone()) {
                    return Err(EventError::Invalid);
                }
                let connection = MediaConnection::from_participant(
                    call.call_id,
                    call.room_generation,
                    &remote.identity,
                    remote.sid,
                    remote.joined_at_ms,
                )?;
                if !seen.insert(connection.scope.participant_id) {
                    return Err(EventError::Invalid);
                }
                participants.push(connection);
            }
            Ok(participants)
        })
        .collect()
}

async fn apply_snapshot(
    pool: &PgPool,
    ids: &IdGenerator,
    identity: &IdentityClient,
    node: &str,
    call: &ProbeCall,
    observed: Vec<MediaConnection>,
) -> Result<(), EventError> {
    let known: Vec<ConnectedSeat> = sqlx::query_as(
        "SELECT participant_id, seat_generation, provider_sid FROM rtc_call_members WHERE call_id = $1 \
         AND state = 'joined' AND provider_sid IS NOT NULL AND media_deadline IS NULL",
    ).bind(call.call_id).fetch_all(pool).await?;
    let missing: Vec<_> = known
        .iter()
        .filter(|seat| {
            !observed
                .iter()
                .any(|connection| seat.is_observed(connection))
        })
        .collect();
    let joined: Vec<_> = observed
        .iter()
        .filter(|connection| !known.iter().any(|seat| seat.is_observed(connection)))
        .collect();
    if missing.is_empty() && joined.is_empty() {
        return Ok(());
    }
    let checks: Vec<_> = joined.iter().map(|connection| connection.scope).collect();
    let approved = if checks.is_empty() {
        Vec::new()
    } else {
        filter_active_seats(identity, current_seats(pool, node, &checks).await?).await?
    };
    if approved.is_empty() && missing.is_empty() {
        return Ok(());
    }

    let mut tx = pool.begin().await?;
    let room = lock_room_and_call(
        &mut tx,
        node,
        call.call_id,
        call.room_generation,
        Some(call.version),
        !approved.is_empty(),
    )
    .await?;
    if let Some(room) = room {
        let mut revised = None;
        if !approved.is_empty() {
            let current = current_seats(&mut *tx, node, &checks).await?;
            for connection in joined {
                let participant = connection.scope.participant_id;
                if current
                    .iter()
                    .filter(|seat| seat.participant_id == participant)
                    .any(|seat| {
                        approved.iter().any(|previous| {
                            previous.participant_id == participant && seat.same_binding(previous)
                        })
                    })
                {
                    revised = apply_joined(&mut tx, node, connection, &room.kind)
                        .await?
                        .or(revised);
                }
            }
        }
        for seat in missing {
            let scope = LeaseCheck {
                call_id: call.call_id,
                room_generation: call.room_generation,
                participant_id: seat.participant_id,
                seat_generation: seat.seat_generation,
            };
            revised = apply_disconnected(&mut tx, scope, &seat.provider_sid)
                .await?
                .or(revised);
        }
        if let Some(version) = revised {
            enqueue_change(&mut tx, ids, call.call_id, room.id, version).await?;
        }
    } else {
        tracing::debug!(code = "rtc_media_observation_scope_changed");
    }
    tx.commit().await?;
    Ok(())
}
