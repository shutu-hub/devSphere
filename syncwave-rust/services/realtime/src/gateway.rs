use crate::{
    config::GatewayConfig,
    error::ApiError,
    internal::{
        CollabCallError, CollaborationClient, IdentityCallError, IdentityClient, SendMessageInput,
    },
    lease::{ConnectionLease, LeaseStore},
    presence::{
        project_notification_targets, NotificationTargetsRequest, NotificationTargetsResponse,
        PresenceQueryRequest, PresenceQueryResponse, MAX_PRESENCE_TARGETS,
    },
    protocol::{self, ClientFrame, PresenceBackgroundFrame, PresenceSubscriptionsFrame},
};
use axum::{
    extract::{
        rejection::{JsonRejection, QueryRejection},
        ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade},
        Query, Request, State,
    },
    http::{header, HeaderMap},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
    Router,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use syncwave_platform::{
    health::Dependencies,
    id::{IdGenerator, IdNamespace, SnowflakeId},
    rtc_delivery::{self, RtcHint},
    server, SafeError,
};
use tokio::{
    sync::{mpsc, Mutex},
    time::MissedTickBehavior,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct GatewayState {
    config: Arc<GatewayConfig>,
    identity: IdentityClient,
    collaboration: CollaborationClient,
    leases: Arc<LeaseStore>,
    ids: IdGenerator,
    node_generation: SnowflakeId,
    nats: async_nats::Client,
    presence_hints_available: bool,
    connections: Arc<Mutex<HashMap<SnowflakeId, Arc<ConnectionHandle>>>>,
}

struct OutboundFrame {
    message: OutboundMessage,
    bytes: usize,
}

enum OutboundMessage {
    Text(Utf8Bytes),
    Ping(Vec<u8>),
}

enum EnqueueError {
    Full,
    Closed,
}

struct ConnectionHandle {
    lease: ConnectionLease,
    sender: mpsc::Sender<OutboundFrame>,
    pending_bytes: Arc<AtomicUsize>,
    queue_bytes: usize,
    token: CancellationToken,
    close_code: Arc<AtomicU16>,
    presence: Mutex<PresenceConnectionState>,
    background: AtomicBool,
}

#[derive(Default)]
struct PresenceConnectionState {
    subscriptions: BTreeMap<SnowflakeId, Vec<String>>,
}

impl ConnectionHandle {
    fn try_enqueue_text(&self, text: Utf8Bytes) -> Result<(), EnqueueError> {
        let bytes = text.len();
        self.enqueue(
            OutboundFrame {
                message: OutboundMessage::Text(text),
                bytes,
            },
            bytes,
        )
    }

    fn try_enqueue_value(&self, value: Value) -> Result<(), EnqueueError> {
        let text = serde_json::to_string(&value).map_err(|_| EnqueueError::Closed)?;
        self.try_enqueue_text(text.into())
    }

    fn try_enqueue_ping(&self) -> Result<(), EnqueueError> {
        self.enqueue(
            OutboundFrame {
                message: OutboundMessage::Ping(Vec::new()),
                bytes: 1,
            },
            1,
        )
    }

    fn enqueue(&self, frame: OutboundFrame, bytes: usize) -> Result<(), EnqueueError> {
        let previous = self.pending_bytes.fetch_add(bytes, Ordering::AcqRel);
        if previous + bytes > self.queue_bytes {
            self.pending_bytes.fetch_sub(bytes, Ordering::AcqRel);
            return Err(EnqueueError::Full);
        }
        match self.sender.try_send(frame) {
            Ok(()) => Ok(()),
            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                self.pending_bytes.fetch_sub(bytes, Ordering::AcqRel);
                Err(EnqueueError::Full)
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                self.pending_bytes.fetch_sub(bytes, Ordering::AcqRel);
                Err(EnqueueError::Closed)
            }
        }
    }

    fn close(&self, code: u16) {
        self.close_code.store(code, Ordering::Relaxed);
        self.token.cancel();
    }
}

impl GatewayState {
    pub async fn from_env(
        deps: Arc<Dependencies>,
        stop: CancellationToken,
    ) -> Result<Self, SafeError> {
        let config = GatewayConfig::from_env()?;
        let ids = IdGenerator::new(IdNamespace::Realtime, config.snowflake_instance_id)
            .map_err(|_| SafeError("gateway_id_generator_init_failed"))?;
        let node_generation = ids
            .next()
            .map_err(|_| SafeError("gateway_node_generation_failed"))?;
        let identity = IdentityClient::new(
            &config.identity_internal_url,
            &config.identity_service_token,
        )?;
        let collaboration = CollaborationClient::new(
            &config.collaboration_internal_url,
            &config.collaboration_service_token,
        )?;
        let leases = Arc::new(LeaseStore::new(deps));
        leases
            .cleanup_node(&config.node_id, node_generation)
            .await
            .map_err(|_| SafeError("gateway_business_redis_unavailable"))?;
        let nats = async_nats::ConnectOptions::new()
            .user_and_password(config.nats_user.clone(), config.nats_password.clone())
            .connection_timeout(Duration::from_secs(5))
            .connect(&config.nats_url)
            .await
            .map_err(|_| SafeError("gateway_nats_unavailable"))?;
        let node_subject = format!("delivery.node.{}", config.node_id);
        let subscriber = nats
            .subscribe(node_subject)
            .await
            .map_err(|_| SafeError("gateway_node_subscribe_failed"))?;
        let rtc_subscriber = nats.subscribe(rtc_delivery::node_subject(&config.node_id)).await
            .map_err(|_| SafeError("gateway_rtc_subscribe_failed"))?;
        let presence_subscriber = match nats.subscribe("presence.user.>").await {
            Ok(subscriber) => Some(subscriber),
            Err(_) => {
                tracing::warn!(code = "gateway_presence_hint_subscription_unavailable");
                None
            }
        };
        let presence_hints_available = presence_subscriber.is_some();
        let state = Self {
            config: Arc::new(config),
            identity,
            collaboration,
            leases,
            ids,
            node_generation,
            nats,
            presence_hints_available,
            connections: Arc::new(Mutex::new(HashMap::new())),
        };
        tracing::info!(
            code = "gateway_started",
            protocol_version = protocol::PROTOCOL_VERSION
        );
        let dispatch_state = state.clone();
        tokio::spawn(async move {
            dispatch_node_messages(dispatch_state, subscriber).await;
        });
        let rtc_state = state.clone();
        tokio::spawn(dispatch_rtc_messages(rtc_state, rtc_subscriber, stop.clone()));
        if let Some(subscriber) = presence_subscriber {
            let presence_state = state.clone();
            tokio::spawn(async move {
                dispatch_presence_hints(presence_state, subscriber).await;
            });
        } else {
            let presence_state = state.clone();
            tokio::spawn(async move {
                dispatch_presence_poll(presence_state).await;
            });
        }
        if syncwave_platform::telemetry::chat_capacity_trace_enabled() {
            tokio::spawn(observe_outbound_queues(state.clone(), stop.clone()));
        }
        let shutdown_state = state.clone();
        tokio::spawn(async move {
            stop.cancelled().await;
            shutdown_state.close_all(1001).await;
        });
        Ok(state)
    }

    async fn close_all(&self, code: u16) {
        let handles: Vec<Arc<ConnectionHandle>> = {
            let connections = self.connections.lock().await;
            connections.values().cloned().collect()
        };
        for handle in handles {
            handle.close(code);
        }
    }

    async fn publish_presence_hint(&self, user_id: SnowflakeId) {
        if !self.presence_hints_available {
            return;
        }
        let subject = format!("presence.user.{user_id}");
        if self
            .nats
            .publish(subject, Vec::<u8>::new().into())
            .await
            .is_err()
        {
            tracing::warn!(code = "gateway_presence_hint_publish_failed");
        }
    }
}

pub fn router(state: GatewayState) -> Router {
    let internal = Router::new()
        .route("/internal/v1/presence/query", post(internal_presence_query))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_identity_caller,
        ))
        .with_state(state.clone());
    let notifications_internal = Router::new()
        .route(
            "/internal/v1/presence/notification-targets",
            post(internal_notification_targets),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_notifications_caller,
        ))
        .with_state(state.clone());
    Router::new()
        .route("/ws", get(ws_upgrade))
        .route("/v1/sync", get(sync))
        .merge(internal)
        .merge(notifications_internal)
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .with_state(state)
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}

async fn method_not_allowed() -> ApiError {
    ApiError::method_not_allowed()
}

pub async fn serve() -> Result<(), SafeError> {
    server::run_with_async(
        syncwave_platform::config::Service::Realtime,
        |deps, stop| async move {
            let state = GatewayState::from_env(deps, stop).await?;
            Ok(router(state))
        },
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketQuery {
    #[serde(default)]
    ticket: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncQuery {
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer")
        || token.is_empty()
        || token.bytes().any(|byte| byte.is_ascii_whitespace())
    {
        return None;
    }
    Some(token)
}

fn map_collab_error(error: CollabCallError) -> ApiError {
    match error.code.as_str() {
        "invalid_cursor" => ApiError::invalid_cursor(),
        "invalid_request" => ApiError::invalid_request(),
        "reset_required" if error.reset_scope.as_deref() == Some("sync") => {
            ApiError::reset_required("sync")
        }
        "sync_response_too_large" => ApiError::sync_response_too_large(),
        _ => ApiError::dependency_unavailable(),
    }
}

async fn sync(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    query: Result<Query<SyncQuery>, QueryRejection>,
) -> Result<axum::Json<Value>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_request())?;
    let token = bearer_token(&headers).ok_or_else(ApiError::unauthorized)?;
    let session =
        state
            .identity
            .verify_access_session(token)
            .await
            .map_err(|error| match error {
                IdentityCallError::Unauthorized => ApiError::unauthorized(),
                IdentityCallError::Unavailable => ApiError::dependency_unavailable(),
            })?;
    let value = state
        .collaboration
        .sync(&session, query.since, query.limit)
        .await
        .map_err(map_collab_error)?;
    Ok(axum::Json(value))
}

fn valid_ticket_format(ticket: &str) -> bool {
    ticket.len() == 69
        && ticket.starts_with("wst2.")
        && ticket[5..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

async fn ws_upgrade(
    State(state): State<GatewayState>,
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    query: Result<Query<TicketQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    if let Some(origin) = headers.get(header::ORIGIN) {
        let Ok(origin) = origin.to_str() else {
            return Err(ApiError::forbidden());
        };
        if !state
            .config
            .allowed_origins
            .iter()
            .any(|allowed| allowed == origin)
        {
            return Err(ApiError::forbidden());
        }
    }
    // Protocol gate: must run before ticket parsing/consumption, Identity
    // ticket verification and any Redis lease write. Non-current subprotocols
    // are rejected here rather than connected and silently dropped.
    let Some(subprotocol) = protocol::negotiate_subprotocol(&headers) else {
        tracing::warn!(
            code = "gateway_ws_protocol_rejected",
            reason = "unsupported_subprotocol"
        );
        return Err(ApiError::unsupported_protocol());
    };
    let query = query
        .map(|Query(value)| value)
        .map_err(|_| ApiError::invalid_request())?;
    let Some(ticket) = query.ticket.as_deref() else {
        return Err(ApiError::unauthorized());
    };
    if !valid_ticket_format(ticket) {
        return Err(ApiError::unauthorized());
    }
    let ticket_context =
        state
            .identity
            .verify_ws_ticket(ticket)
            .await
            .map_err(|error| match error {
                IdentityCallError::Unauthorized => ApiError::unauthorized(),
                IdentityCallError::Unavailable => ApiError::dependency_unavailable(),
            })?;
    let connection_id = state
        .ids
        .next()
        .map_err(|_| ApiError::dependency_unavailable())?;
    let lease = ConnectionLease {
        connection_id,
        user_id: ticket_context.user_id,
        device_id: ticket_context.device_id,
        session_id: ticket_context.session_id,
        node_id: state.config.node_id.clone(),
        node_generation: state.node_generation,
        platform: crate::presence::normalize_platform(&ticket_context.platform),
        background: false,
    };
    state
        .leases
        .establish(&lease, state.config.lease)
        .await
        .map_err(|_| ApiError::dependency_unavailable())?;
    state.publish_presence_hint(lease.user_id).await;
    let input_frame_bytes = state.config.input_frame_bytes;
    Ok(ws
        .protocols([subprotocol])
        .max_message_size(input_frame_bytes)
        .max_frame_size(input_frame_bytes)
        .on_upgrade(move |socket| handle_socket(state, socket, lease)))
}

async fn observe_outbound_queues(state: GatewayState, stop: CancellationToken) {
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = interval.tick() => {}
        }
        let (active, pending) = {
            let connections = state.connections.lock().await;
            let pending: Vec<_> = connections
                .values()
                .filter_map(|handle| {
                    let queued_frames = handle.sender.max_capacity() - handle.sender.capacity();
                    let pending_bytes = handle.pending_bytes.load(Ordering::Relaxed);
                    (queued_frames > 0 || pending_bytes > 0)
                        .then_some((queued_frames, pending_bytes))
                })
                .collect();
            (connections.len(), pending)
        };
        tracing::info!(
            code = "gateway_outbound_queues",
            node = %state.config.node_id,
            active_connections = active,
            queue_frame_limit = state.config.queue_frames,
            queue_byte_limit = state.config.queue_bytes,
            nonempty_frames_and_bytes = ?pending,
        );
    }
}

async fn handle_socket(state: GatewayState, socket: WebSocket, lease: ConnectionLease) {
    let config = state.config.clone();
    let (mut sender, mut receiver) = socket.split();
    let (tx, mut rx) = mpsc::channel::<OutboundFrame>(config.queue_frames);
    let token = CancellationToken::new();
    let close_code = Arc::new(AtomicU16::new(1000));
    let pending_bytes = Arc::new(AtomicUsize::new(0));
    let handle = Arc::new(ConnectionHandle {
        lease: lease.clone(),
        sender: tx,
        pending_bytes: pending_bytes.clone(),
        queue_bytes: config.queue_bytes,
        token: token.clone(),
        close_code: close_code.clone(),
        presence: Mutex::new(PresenceConnectionState::default()),
        background: AtomicBool::new(false),
    });
    let writer_pending = pending_bytes.clone();
    let writer_token = token.clone();
    let writer_close = close_code.clone();
    let write_timeout = config.write_timeout;
    let writer = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = writer_token.cancelled() => {
                    let code = writer_close.load(Ordering::Relaxed);
                    let close = Message::Close(Some(CloseFrame { code, reason: "".into() }));
                    let _ = tokio::time::timeout(write_timeout, sender.send(close)).await;
                    let _ = tokio::time::timeout(write_timeout, sender.close()).await;
                    break;
                }
                frame = rx.recv() => {
                    let Some(frame) = frame else {
                        let _ = tokio::time::timeout(write_timeout, sender.close()).await;
                        break;
                    };
                    let message = match frame.message {
                        OutboundMessage::Text(text) => Message::Text(text),
                        OutboundMessage::Ping(payload) => Message::Ping(payload.into()),
                    };
                    let sent = tokio::time::timeout(write_timeout, sender.send(message)).await;
                    writer_pending.fetch_sub(frame.bytes, Ordering::AcqRel);
                    if !matches!(sent, Ok(Ok(()))) {
                        writer_close.store(1013, Ordering::Relaxed);
                        writer_token.cancel();
                        break;
                    }
                }
            }
        }
    });
    {
        let mut connections = state.connections.lock().await;
        connections.insert(lease.connection_id, handle.clone());
    }
    if handle
        .try_enqueue_value(protocol::connection_ready(&lease))
        .is_err()
    {
        handle.close(1013);
    }
    let mut heartbeat = tokio::time::interval(config.heartbeat);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    heartbeat.tick().await;
    let mut session_tick = tokio::time::interval(config.session_check);
    session_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    session_tick.tick().await;
    let mut last_activity = Instant::now();
    loop {
        tokio::select! {
            _ = token.cancelled() => break,
            incoming = receiver.next() => {
                let Some(incoming) = incoming else { break; };
                let Ok(message) = incoming else { break; };
                last_activity = Instant::now();
                match message {
                    Message::Text(text) => {
                        if text.len() > config.input_frame_bytes {
                            handle.close(1009);
                            break;
                        }
                        match protocol::parse_client_frame(text.as_str()) {
                            Ok(ClientFrame::MessageSend(frame)) => {
                                let input = SendMessageInput {
                                    user_id: lease.user_id,
                                    client_msg_id: frame.client_msg_id.clone(),
                                    content_type: frame.content_type.clone(),
                                    content: frame.content.clone(),
                                    metadata: frame.metadata.clone(),
                                    sender_platform: Some(lease.platform.clone()),
                                };
                                match state.collaboration.send_message(frame.room_id, input).await {
                                    Ok(ack) => {
                                        if handle
                                            .try_enqueue_value(protocol::message_accepted(&frame.request_id, &ack))
                                            .is_err()
                                        {
                                            handle.close(1013);
                                            break;
                                        }
                                    }
                                    Err(error) => {
                                        if handle
                                            .try_enqueue_value(protocol::error_frame(
                                                &error.code,
                                                &error.message,
                                                error.retryable,
                                                Some(&frame.request_id),
                                            ))
                                            .is_err()
                                        {
                                            handle.close(1013);
                                            break;
                                        }
                                    }
                                }
                            }
                            Ok(ClientFrame::MessageRead(frame)) => {
                                match state
                                    .collaboration
                                    .update_read(lease.user_id, frame.room_id, frame.last_read_seq)
                                    .await
                                {
                                    Ok(response) => {
                                        if handle
                                            .try_enqueue_value(protocol::read_updated(
                                                &frame.request_id,
                                                lease.user_id,
                                                &response,
                                            ))
                                            .is_err()
                                        {
                                            handle.close(1013);
                                            break;
                                        }
                                    }
                                    Err(error) => {
                                        if handle
                                            .try_enqueue_value(protocol::error_frame(
                                                &error.code,
                                                &error.message,
                                                error.retryable,
                                                Some(&frame.request_id),
                                            ))
                                            .is_err()
                                        {
                                            handle.close(1013);
                                            break;
                                        }
                                    }
                                }
                            }
                            Ok(ClientFrame::PresenceSubscriptions(frame)) => {
                                apply_presence_subscriptions(&state, &handle, frame).await;
                            }
                            Ok(ClientFrame::PresenceBackground(frame)) => {
                                apply_presence_background(
                                    &state,
                                    &handle,
                                    &lease,
                                    frame,
                                    config.lease,
                                )
                                .await;
                            }
                            Ok(ClientFrame::Ping(request_id)) => {
                                if handle
                                    .try_enqueue_value(protocol::pong(request_id.as_deref()))
                                    .is_err()
                                {
                                    handle.close(1013);
                                    break;
                                }
                            }
                            Err(error) => {
                                tracing::warn!(
                                    code = "gateway_ws_frame_rejected",
                                    reason = error.reason()
                                );
                                handle.close(1008);
                                break;
                            }
                        }
                    }
                    Message::Binary(_) => {
                        tracing::warn!(
                            code = "gateway_ws_frame_rejected",
                            reason = "binary_frame"
                        );
                        handle.close(1008);
                        break;
                    }
                    Message::Close(_) => {
                        close_code.store(1000, Ordering::Relaxed);
                        token.cancel();
                        break;
                    }
                    Message::Ping(_) | Message::Pong(_) => {}
                }
            }
            _ = heartbeat.tick() => {
                if last_activity.elapsed() > config.idle_timeout {
                    handle.close(4408);
                    break;
                }
                let mut renewed_lease = lease.clone();
                renewed_lease.background = handle.background.load(Ordering::Relaxed);
                if state.leases.renew(&renewed_lease, config.lease).await.is_err() {
                    handle.close(1013);
                    break;
                }
                if handle.try_enqueue_ping().is_err() {
                    handle.close(1013);
                    break;
                }
            }
            _ = session_tick.tick() => {
                match state.identity.session_active(lease.session_id).await {
                    Ok(true) => {}
                    Ok(false) => {
                        handle.close(4401);
                        break;
                    }
                    Err(_) => {
                        handle.close(1013);
                        break;
                    }
                }
            }
        }
    }
    {
        let mut connections = state.connections.lock().await;
        connections.remove(&lease.connection_id);
    }
    let _ = state.leases.remove(&lease).await;
    state.publish_presence_hint(lease.user_id).await;
    if !token.is_cancelled() {
        close_code.store(1000, Ordering::Relaxed);
        token.cancel();
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
}

fn has_duplicate_id(ids: &[SnowflakeId]) -> bool {
    let mut seen = HashSet::with_capacity(ids.len());
    ids.iter().any(|id| !seen.insert(*id))
}

fn enqueue_presence_error(
    handle: &ConnectionHandle,
    request_id: &str,
    code: &str,
    message: &str,
    retryable: bool,
) {
    if handle
        .try_enqueue_value(protocol::error_frame(
            code,
            message,
            retryable,
            Some(request_id),
        ))
        .is_err()
    {
        handle.close(1013);
    }
}

async fn apply_presence_subscriptions(
    state: &GatewayState,
    handle: &Arc<ConnectionHandle>,
    frame: PresenceSubscriptionsFrame,
) {
    let request_id = frame.request_id.as_str();
    if frame.subscribe_user_ids.len() > MAX_PRESENCE_TARGETS
        || frame.unsubscribe_user_ids.len() > MAX_PRESENCE_TARGETS
    {
        enqueue_presence_error(
            handle,
            request_id,
            "presence_limit_exceeded",
            "Presence target limit exceeded",
            false,
        );
        return;
    }
    if has_duplicate_id(&frame.subscribe_user_ids) || has_duplicate_id(&frame.unsubscribe_user_ids)
    {
        enqueue_presence_error(
            handle,
            request_id,
            "invalid_request",
            "Invalid presence request",
            false,
        );
        return;
    }
    let subscribe_ids: HashSet<SnowflakeId> = frame.subscribe_user_ids.iter().copied().collect();
    if frame
        .unsubscribe_user_ids
        .iter()
        .any(|id| subscribe_ids.contains(id))
    {
        enqueue_presence_error(
            handle,
            request_id,
            "invalid_request",
            "Presence subscribe and unsubscribe targets overlap",
            false,
        );
        return;
    }

    let mut presence = handle.presence.lock().await;
    let mut next: BTreeSet<SnowflakeId> = presence.subscriptions.keys().copied().collect();
    next.extend(frame.subscribe_user_ids.iter().copied());
    for user_id in &frame.unsubscribe_user_ids {
        next.remove(user_id);
    }
    if next.len() > MAX_PRESENCE_TARGETS {
        enqueue_presence_error(
            handle,
            request_id,
            "presence_limit_exceeded",
            "Presence subscription limit exceeded",
            false,
        );
        return;
    }

    let mut targets = frame.subscribe_user_ids;
    targets.extend(frame.unsubscribe_user_ids.iter().copied());
    if !targets.is_empty() {
        match state.identity.users_exist(&targets).await {
            Ok(true) => {}
            Ok(false) => {
                enqueue_presence_error(
                    handle,
                    request_id,
                    "presence_not_allowed",
                    "Presence target not allowed",
                    false,
                );
                return;
            }
            Err(_) => {
                enqueue_presence_error(
                    handle,
                    request_id,
                    "presence_state_unavailable",
                    "Presence state unavailable",
                    true,
                );
                return;
            }
        }
    }

    let user_ids: Vec<SnowflakeId> = next.iter().copied().collect();
    let statuses = if user_ids.is_empty() {
        Vec::new()
    } else {
        match state.leases.load_presence(&user_ids).await {
            Ok(statuses)
                if statuses.len() == user_ids.len()
                    && statuses
                        .iter()
                        .zip(user_ids.iter())
                        .all(|(status, user_id)| status.user_id == *user_id) =>
            {
                statuses
            }
            _ => {
                enqueue_presence_error(
                    handle,
                    request_id,
                    "presence_state_unavailable",
                    "Presence state unavailable",
                    true,
                );
                return;
            }
        }
    };
    presence.subscriptions = statuses
        .iter()
        .map(|status| (status.user_id, status.online_platforms.clone()))
        .collect();
    if handle
        .try_enqueue_value(protocol::presence_snapshot(request_id, &statuses))
        .is_err()
    {
        handle.close(1013);
    }
    drop(presence);
}

async fn apply_presence_background(
    state: &GatewayState,
    handle: &Arc<ConnectionHandle>,
    lease: &ConnectionLease,
    frame: PresenceBackgroundFrame,
    lease_ttl: Duration,
) {
    let previous = handle.background.swap(frame.background, Ordering::AcqRel);
    let mut updated_lease = lease.clone();
    updated_lease.background = frame.background;
    match state.leases.renew(&updated_lease, lease_ttl).await {
        Ok(()) => {
            if handle
                .try_enqueue_value(protocol::presence_background_updated(
                    &frame.request_id,
                    frame.background,
                ))
                .is_err()
            {
                handle.close(1013);
            }
        }
        Err(_) => {
            handle.background.store(previous, Ordering::Release);
            enqueue_presence_error(
                handle,
                &frame.request_id,
                "presence_state_unavailable",
                "Presence state unavailable",
                true,
            );
        }
    }
}

async fn refresh_presence_user(state: &GatewayState, user_id: SnowflakeId) {
    let handles: Vec<Arc<ConnectionHandle>> = {
        let connections = state.connections.lock().await;
        connections.values().cloned().collect()
    };
    let mut interested = Vec::new();
    for handle in handles {
        let presence = handle.presence.lock().await;
        if presence.subscriptions.contains_key(&user_id) {
            drop(presence);
            interested.push(handle);
        }
    }
    if interested.is_empty() {
        return;
    }
    let statuses = match state.leases.load_presence(&[user_id]).await {
        Ok(statuses) if statuses.len() == 1 && statuses[0].user_id == user_id => statuses,
        Ok(_) | Err(_) => {
            tracing::warn!(code = "gateway_presence_refresh_failed");
            return;
        }
    };
    let status = &statuses[0];
    let Ok(event_id) = state.ids.next() else {
        return;
    };
    for handle in interested {
        let mut presence = handle.presence.lock().await;
        let Some(cached) = presence.subscriptions.get(&user_id) else {
            continue;
        };
        if *cached == status.online_platforms {
            continue;
        }
        presence
            .subscriptions
            .insert(user_id, status.online_platforms.clone());
        drop(presence);
        if handle
            .try_enqueue_value(protocol::presence_updated(event_id, status))
            .is_err()
        {
            handle.close(1013);
        }
    }
}

async fn dispatch_presence_hints(state: GatewayState, mut subscriber: async_nats::Subscriber) {
    while let Some(message) = subscriber.next().await {
        let Some(raw_user_id) = message.subject.strip_prefix("presence.user.") else {
            tracing::warn!(code = "gateway_presence_hint_rejected", reason = "subject");
            continue;
        };
        let Ok(user_id) = raw_user_id.parse::<SnowflakeId>() else {
            tracing::warn!(code = "gateway_presence_hint_rejected", reason = "user_id");
            continue;
        };
        refresh_presence_user(&state, user_id).await;
    }
}

async fn refresh_all_local_presence(state: &GatewayState) {
    let handles: Vec<Arc<ConnectionHandle>> = {
        let connections = state.connections.lock().await;
        connections.values().cloned().collect()
    };
    let mut users: BTreeSet<SnowflakeId> = BTreeSet::new();
    for handle in &handles {
        let presence = handle.presence.lock().await;
        users.extend(presence.subscriptions.keys().copied());
    }
    if users.is_empty() {
        return;
    }
    let user_ids: Vec<SnowflakeId> = users.into_iter().collect();
    let Ok(statuses) = state.leases.load_presence(&user_ids).await else {
        return;
    };
    for status in statuses {
        let Ok(event_id) = state.ids.next() else {
            return;
        };
        for handle in &handles {
            let mut presence = handle.presence.lock().await;
            let Some(cached) = presence.subscriptions.get(&status.user_id) else {
                continue;
            };
            if *cached == status.online_platforms {
                continue;
            }
            presence
                .subscriptions
                .insert(status.user_id, status.online_platforms.clone());
            drop(presence);
            if handle
                .try_enqueue_value(protocol::presence_updated(event_id, &status))
                .is_err()
            {
                handle.close(1013);
            }
        }
    }
}

async fn dispatch_presence_poll(state: GatewayState) {
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        refresh_all_local_presence(&state).await;
    }
}

async fn require_identity_caller(
    State(state): State<GatewayState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let Some(token) = bearer_token(request.headers()) else {
        return Err(ApiError::unauthorized());
    };
    let matches = bool::from(
        token
            .as_bytes()
            .ct_eq(state.config.identity_query_token.as_bytes()),
    );
    if !matches {
        return Err(ApiError::unauthorized());
    }
    Ok(next.run(request).await)
}

async fn require_notifications_caller(
    State(state): State<GatewayState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let Some(token) = bearer_token(request.headers()) else {
        return Err(ApiError::unauthorized());
    };
    let matches = bool::from(
        token
            .as_bytes()
            .ct_eq(state.config.notifications_query_token.as_bytes()),
    );
    if !matches {
        return Err(ApiError::unauthorized());
    }
    Ok(next.run(request).await)
}

async fn internal_presence_query(
    State(state): State<GatewayState>,
    payload: Result<axum::Json<PresenceQueryRequest>, JsonRejection>,
) -> Result<axum::Json<PresenceQueryResponse>, ApiError> {
    let request = match payload {
        Ok(axum::Json(request)) => request,
        Err(_) => return Err(ApiError::invalid_request()),
    };
    if request.user_ids.is_empty() {
        return Err(ApiError::invalid_request());
    }
    if request.user_ids.len() > MAX_PRESENCE_TARGETS {
        return Err(ApiError::presence_limit_exceeded());
    }
    let mut seen = HashSet::with_capacity(request.user_ids.len());
    if request.user_ids.iter().any(|id| !seen.insert(*id)) {
        return Err(ApiError::invalid_request());
    }
    let statuses = state
        .leases
        .load_presence(&request.user_ids)
        .await
        .map_err(|_| ApiError::presence_state_unavailable())?;
    let requested: HashSet<SnowflakeId> = request.user_ids.iter().copied().collect();
    if statuses.len() != requested.len()
        || statuses
            .iter()
            .any(|status| !requested.contains(&status.user_id))
    {
        return Err(ApiError::presence_state_unavailable());
    }
    Ok(axum::Json(PresenceQueryResponse { statuses }))
}

async fn internal_notification_targets(
    State(state): State<GatewayState>,
    payload: Result<axum::Json<NotificationTargetsRequest>, JsonRejection>,
) -> Result<axum::Json<NotificationTargetsResponse>, ApiError> {
    let request = match payload {
        Ok(axum::Json(request)) => request,
        Err(_) => return Err(ApiError::invalid_request()),
    };
    if request.targets.is_empty() {
        return Err(ApiError::invalid_request());
    }
    if request.targets.len() > MAX_PRESENCE_TARGETS {
        return Err(ApiError::presence_limit_exceeded());
    }
    let mut seen = HashSet::with_capacity(request.targets.len());
    let mut user_ids = Vec::new();
    for target in &request.targets {
        if target.platform.is_empty()
            || target.platform.chars().count() > 32
            || target.platform.len() > 128
        {
            return Err(ApiError::invalid_request());
        }
        let key = (
            target.user_id,
            target.device_id,
            target.session_id,
            target.platform.clone(),
        );
        if !seen.insert(key) {
            return Err(ApiError::invalid_request());
        }
        if !user_ids.contains(&target.user_id) {
            user_ids.push(target.user_id);
        }
    }
    let leases = state
        .leases
        .load_targets(&user_ids)
        .await
        .map_err(|_| ApiError::presence_state_unavailable())?;
    let results = project_notification_targets(&request.targets, &leases);
    if results.len() != request.targets.len() {
        return Err(ApiError::presence_state_unavailable());
    }
    Ok(axum::Json(NotificationTargetsResponse { targets: results }))
}

#[derive(Deserialize)]
struct NodeDelivery {
    node_id: String,
    event_id: SnowflakeId,
    event_type: String,
    targets: Vec<NodeTarget>,
    frame: Value,
}

#[derive(Deserialize)]
struct NodeTarget {
    connection_id: SnowflakeId,
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    session_id: SnowflakeId,
}

/// Fail-closed node delivery validation shared by the Gateway dispatch loop and
/// unit tests. A producer publishing non-current frames to a v5 Gateway is
/// rejected with a fixed
/// low-cardinality reason and never forwarded to a client. The current frame
/// data shape of every accepted message frame is validated as well, so the
/// removed `change_cursor` on created frames, missing metadata, leaked content
/// on recall frames or a sequence on ephemeral frames cannot reach a client.
fn node_delivery_rejection(delivery: &NodeDelivery, node_id: &str) -> Option<&'static str> {
    if delivery.node_id != node_id {
        return Some("node_mismatch");
    }
    if !matches!(
        delivery.event_type.as_str(),
        "message.created"
            | "message.updated"
            | "message.ephemeral"
            | "stream.chunk"
            | "stream.completed"
    ) {
        return Some("unsupported_event_type");
    }
    if delivery.frame.get("type").and_then(Value::as_str) != Some(delivery.event_type.as_str()) {
        return Some("frame_type_mismatch");
    }
    match delivery.frame.get("version").and_then(Value::as_u64) {
        Some(version) if version == protocol::PROTOCOL_VERSION as u64 => {}
        Some(_) => return Some("protocol_version_mismatch"),
        None => return Some("protocol_version_missing"),
    }
    let event_id = delivery.event_id.to_string();
    if delivery.frame.get("event_id").and_then(Value::as_str) != Some(event_id.as_str()) {
        return Some("event_id_mismatch");
    }
    let Some(data) = delivery.frame.get("data").cloned() else {
        return Some("invalid_frame_data");
    };
    match delivery.event_type.as_str() {
        "message.created" => {
            match serde_json::from_value::<protocol::MessageCreatedFrameData>(data) {
                Ok(data) if data.is_valid() => {}
                _ => return Some("invalid_frame_data"),
            }
        }
        "message.updated" => {
            match serde_json::from_value::<protocol::MessageUpdatedFrameData>(data) {
                Ok(data) if data.is_valid() => {}
                _ => return Some("invalid_frame_data"),
            }
        }
        "message.ephemeral" => {
            match serde_json::from_value::<protocol::MessageEphemeralFrameData>(data) {
                Ok(data) if data.is_valid() => {}
                _ => return Some("invalid_frame_data"),
            }
        }
        "stream.chunk" => match serde_json::from_value::<protocol::StreamChunkFrameData>(data) {
            Ok(data) if data.is_valid() => {}
            _ => return Some("invalid_frame_data"),
        },
        "stream.completed" => {
            match serde_json::from_value::<protocol::StreamCompletedFrameData>(data) {
                Ok(data) if data.is_valid() => {}
                _ => return Some("invalid_frame_data"),
            }
        }
        _ => return Some("unsupported_event_type"),
    }
    None
}

async fn dispatch_node_messages(state: GatewayState, mut subscriber: async_nats::Subscriber) {
    while let Some(message) = subscriber.next().await {
        let Ok(delivery) = serde_json::from_slice::<NodeDelivery>(&message.payload) else {
            tracing::warn!(
                code = "gateway_node_delivery_rejected",
                reason = "invalid_payload"
            );
            continue;
        };
        if let Some(reason) = node_delivery_rejection(&delivery, &state.config.node_id) {
            tracing::warn!(code = "gateway_node_delivery_rejected", reason = reason);
            continue;
        }
        let Ok(frame_text) = serde_json::to_string(&delivery.frame) else {
            continue;
        };
        let frame_text = Utf8Bytes::from(frame_text);
        let handles: Vec<Arc<ConnectionHandle>> = {
            let connections = state.connections.lock().await;
            let mut seen = HashSet::new();
            delivery
                .targets
                .into_iter()
                .filter_map(|target| {
                    if !seen.insert(target.connection_id) {
                        return None;
                    }
                    let handle = connections.get(&target.connection_id)?.clone();
                    if handle.lease.user_id == target.user_id
                        && handle.lease.device_id == target.device_id
                        && handle.lease.session_id == target.session_id
                        && handle.lease.node_id == state.config.node_id
                    {
                        Some(handle)
                    } else {
                        None
                    }
                })
                .collect()
        };
        for handle in handles {
            if handle.try_enqueue_text(frame_text.clone()).is_err() {
                handle.close(1013);
            }
        }
    }
}

async fn dispatch_rtc_messages(state: GatewayState, mut subscriber: async_nats::Subscriber, stop: CancellationToken) {
    while let Some(message) = tokio::select! {
        _ = stop.cancelled() => None,
        message = subscriber.next() => message,
    } {
        if message.payload.len() > 64 * 1024 { continue; }
        let Ok(mut hint) = serde_json::from_slice::<RtcHint>(&message.payload) else { continue; };
        if hint.node_id != state.config.node_id || hint.request.scope.min_version <= 0
            || hint.request.targets.len() > rtc_delivery::MAX_TARGETS { continue; }
        let handles = {
            let connections = state.connections.lock().await;
            let mut handles = HashMap::new();
            hint.request.targets.retain(|target| {
                let Some(handle) = connections.get(&target.connection_id) else { return false; };
                let lease = &handle.lease;
                if handle.token.is_cancelled() || lease.user_id != target.user_id || lease.device_id != target.device_id
                    || lease.session_id != target.session_id || lease.node_generation != target.node_generation
                    || lease.platform != target.platform || handles.contains_key(&target.connection_id) { return false; }
                handles.insert(target.connection_id, handle.clone());
                true
            });
            handles
        };
        if handles.is_empty() { continue; }
        let projected = tokio::select! {
            _ = stop.cancelled() => return,
            result = state.collaboration.rtc_delivery(hint.call_id, &hint.request) => result,
        };
        let Ok(projected) = projected else {
            tracing::warn!(code = "gateway_rtc_projection_unavailable");
            continue;
        };
        let mut seen = HashSet::new();
        if projected.iter().any(|projection| {
            !handles.contains_key(&projection.connection_id) || !seen.insert(projection.connection_id)
                || projection.call.call_id != hint.call_id || projection.call.room_id != hint.request.scope.room_id
                || projection.call.version < hint.request.scope.min_version
        }) {
            tracing::warn!(code = "gateway_rtc_projection_invalid");
            continue;
        }
        let connections = state.connections.lock().await;
        for projection in projected {
            let Some(handle) = connections.get(&projection.connection_id) else { continue; };
            if !Arc::ptr_eq(handle, &handles[&projection.connection_id]) || handle.token.is_cancelled() { continue; }
            let frame = serde_json::json!({
                "type": "call.changed", "version": protocol::PROTOCOL_VERSION,
                "event_id": hint.event_id, "data": projection.call,
            });
            if handle.try_enqueue_value(frame).is_err() { handle.close(1013); }
        }
    }
}

#[allow(dead_code)]
fn frame_type(value: &Value) -> Option<&str> {
    value.get("type").and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message_metadata::MessageMetadata;
    use crate::protocol::ProtocolError;
    use serde_json::json;

    fn snowflake(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    fn ticket(prefix: &str) -> String {
        format!("{prefix}.{}", "a".repeat(64))
    }

    fn server_metadata(ephemeral: bool) -> Value {
        let mut metadata = MessageMetadata::default();
        if ephemeral {
            metadata.options.is_history = false;
            metadata.options.is_persistent = false;
            metadata.options.is_offline_push = false;
            metadata.options.is_unread_count = false;
            metadata.options.is_conversation_update = false;
            metadata.options.is_sender_sync = false;
            metadata.options.is_sender_conversation_update = false;
        }
        serde_json::to_value(metadata).expect("metadata encoding")
    }

    #[test]
    fn ws_ticket_prefix_stays_wst2_for_protocol_five() {
        assert!(valid_ticket_format(&ticket("wst2")));
        assert!(!valid_ticket_format(&ticket("wst1")));
        assert!(!valid_ticket_format(&ticket("wst3")));
        assert!(!valid_ticket_format("wst2.not-a-ticket"));
        assert!(!valid_ticket_format(&format!("wst2.{}", "g".repeat(64))));
    }

    #[test]
    fn node_delivery_requires_protocol_five_snowflake_event_ids_and_current_frame_data() {
        let event_id = snowflake(9_223_372_036_854_775_001);
        let connection_id = snowflake(9_223_372_036_854_775_002);
        let user_id = snowflake(9_007_199_254_740_993);
        let device_id = snowflake(9_007_199_254_740_995);
        let session_id = snowflake(9_007_199_254_740_997);
        let message_id = snowflake(9_007_199_254_740_999);
        let room_id = snowflake(9_007_199_254_740_993);
        let frame = json!({
            "type": "message.created",
            "version": 5,
            "event_id": event_id.to_string(),
            "data": {
                "message_id": message_id.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 7,
                "sender_id": user_id.to_string(),
                "client_msg_id": "c1",
                "message_version": 1,
                "content_type": "text/plain",
                "content": "hi",
                "created_at": "2026-12-17T00:00:00Z",
                "room_acl_version": 2,
                "metadata": server_metadata(false),
            },
        });
        let value = json!({
            "node_id": "node-a",
            "event_id": event_id.to_string(),
            "event_type": "message.created",
            "targets": [{
                "connection_id": connection_id.to_string(),
                "user_id": user_id.to_string(),
                "device_id": device_id.to_string(),
                "session_id": session_id.to_string(),
            }],
            "frame": frame.clone(),
        });
        let delivery: NodeDelivery =
            serde_json::from_value(value.clone()).expect("snowflake delivery");
        assert_eq!(node_delivery_rejection(&delivery, "node-a"), None);
        assert_eq!(
            node_delivery_rejection(&delivery, "node-b"),
            Some("node_mismatch")
        );
        assert_eq!(delivery.targets[0].connection_id, connection_id);

        // A producer publishing a non-current frame version to this v5 Gateway
        // must fail closed with a fixed low-cardinality reason and never reach
        // a client.
        let mut noncurrent_version = value.clone();
        noncurrent_version["frame"]["version"] = json!(6);
        let noncurrent_version: NodeDelivery =
            serde_json::from_value(noncurrent_version).expect("frame");
        assert_eq!(
            node_delivery_rejection(&noncurrent_version, "node-a"),
            Some("protocol_version_mismatch")
        );

        let mut missing_version = value.clone();
        missing_version["frame"]
            .as_object_mut()
            .expect("frame object")
            .remove("version");
        let missing_version: NodeDelivery = serde_json::from_value(missing_version).expect("frame");
        assert_eq!(
            node_delivery_rejection(&missing_version, "node-a"),
            Some("protocol_version_missing")
        );

        let mut mismatched_event = value.clone();
        mismatched_event["frame"]["event_id"] =
            json!(snowflake(9_223_372_036_854_775_003).to_string());
        let mismatched_event: NodeDelivery =
            serde_json::from_value(mismatched_event).expect("frame");
        assert_eq!(
            node_delivery_rejection(&mismatched_event, "node-a"),
            Some("event_id_mismatch")
        );

        let mut file_event = value.clone();
        file_event["event_type"] = json!("file.reference.confirmed");
        file_event["frame"]["type"] = json!("file.reference.confirmed");
        let file_event: NodeDelivery = serde_json::from_value(file_event).expect("frame");
        assert_eq!(
            node_delivery_rejection(&file_event, "node-a"),
            Some("unsupported_event_type")
        );

        let mut wrong_frame_type = value.clone();
        wrong_frame_type["frame"]["type"] = json!("message.updated");
        let wrong_frame_type: NodeDelivery =
            serde_json::from_value(wrong_frame_type).expect("frame");
        assert_eq!(
            node_delivery_rejection(&wrong_frame_type, "node-a"),
            Some("frame_type_mismatch")
        );

        // Created frames must never carry change_cursor and must keep the
        // exact current field set.
        let mut created_with_cursor = value.clone();
        created_with_cursor["frame"]["data"]["change_cursor"] = json!(5);
        let created_with_cursor: NodeDelivery =
            serde_json::from_value(created_with_cursor).expect("frame");
        assert_eq!(
            node_delivery_rejection(&created_with_cursor, "node-a"),
            Some("invalid_frame_data")
        );
        let mut created_missing_field = value.clone();
        created_missing_field["frame"]["data"]
            .as_object_mut()
            .expect("data object")
            .remove("room_acl_version");
        let created_missing_field: NodeDelivery =
            serde_json::from_value(created_missing_field).expect("frame");
        assert_eq!(
            node_delivery_rejection(&created_missing_field, "node-a"),
            Some("invalid_frame_data")
        );
        let mut created_missing_metadata = value.clone();
        created_missing_metadata["frame"]["data"]
            .as_object_mut()
            .expect("data object")
            .remove("metadata");
        let created_missing_metadata: NodeDelivery =
            serde_json::from_value(created_missing_metadata).expect("frame");
        assert_eq!(
            node_delivery_rejection(&created_missing_metadata, "node-a"),
            Some("invalid_frame_data")
        );
        let mut created_typing = value.clone();
        created_typing["frame"]["data"]["content_type"] = json!("typing");
        let created_typing: NodeDelivery = serde_json::from_value(created_typing).expect("frame");
        assert_eq!(
            node_delivery_rejection(&created_typing, "node-a"),
            Some("invalid_frame_data")
        );

        let mut ephemeral_value = value.clone();
        ephemeral_value["event_type"] = json!("message.ephemeral");
        ephemeral_value["frame"]["type"] = json!("message.ephemeral");
        ephemeral_value["frame"]["data"] = json!({
            "message_id": message_id.to_string(),
            "room_id": room_id.to_string(),
            "sender_id": user_id.to_string(),
            "client_msg_id": "c1",
            "content_type": "typing",
            "content": "{}",
            "created_at": "2026-12-17T00:00:00Z",
            "room_acl_version": 2,
            "metadata": server_metadata(true),
        });
        let ephemeral: NodeDelivery =
            serde_json::from_value(ephemeral_value.clone()).expect("ephemeral frame");
        assert_eq!(node_delivery_rejection(&ephemeral, "node-a"), None);
        assert_eq!(
            node_delivery_rejection(&ephemeral, "node-b"),
            Some("node_mismatch")
        );

        let mut ephemeral_with_seq = ephemeral_value.clone();
        ephemeral_with_seq["frame"]["data"]["room_seq"] = json!(1);
        let ephemeral_with_seq: NodeDelivery =
            serde_json::from_value(ephemeral_with_seq).expect("frame");
        assert_eq!(
            node_delivery_rejection(&ephemeral_with_seq, "node-a"),
            Some("invalid_frame_data")
        );

        let mut ephemeral_history_metadata = ephemeral_value.clone();
        ephemeral_history_metadata["frame"]["data"]["metadata"] = server_metadata(false);
        let ephemeral_history_metadata: NodeDelivery =
            serde_json::from_value(ephemeral_history_metadata).expect("frame");
        assert_eq!(
            node_delivery_rejection(&ephemeral_history_metadata, "node-a"),
            Some("invalid_frame_data")
        );

        let mut ephemeral_missing_metadata = ephemeral_value;
        ephemeral_missing_metadata["frame"]["data"]
            .as_object_mut()
            .expect("data object")
            .remove("metadata");
        let ephemeral_missing_metadata: NodeDelivery =
            serde_json::from_value(ephemeral_missing_metadata).expect("frame");
        assert_eq!(
            node_delivery_rejection(&ephemeral_missing_metadata, "node-a"),
            Some("invalid_frame_data")
        );

        let mut updated = value.clone();
        updated["event_type"] = json!("message.updated");
        updated["frame"]["type"] = json!("message.updated");
        updated["frame"]["data"] = json!({
            "message_id": message_id.to_string(),
            "room_id": room_id.to_string(),
            "room_seq": 7,
            "message_version": 2,
            "change_cursor": 5,
            "room_acl_version": 2,
            "recalled_at": "2026-12-17T00:01:00Z",
            "recalled_by": user_id.to_string(),
        });
        let updated: NodeDelivery = serde_json::from_value(updated).expect("updated frame");
        assert_eq!(node_delivery_rejection(&updated, "node-a"), None);
        let mut updated_with_content = value.clone();
        updated_with_content["event_type"] = json!("message.updated");
        updated_with_content["frame"]["type"] = json!("message.updated");
        updated_with_content["frame"]["data"] = json!({
            "message_id": message_id.to_string(),
            "room_id": room_id.to_string(),
            "room_seq": 7,
            "message_version": 2,
            "change_cursor": 5,
            "room_acl_version": 2,
            "recalled_at": "2026-12-17T00:01:00Z",
            "recalled_by": user_id.to_string(),
            "content": "leaked body",
        });
        let updated_with_content: NodeDelivery =
            serde_json::from_value(updated_with_content).expect("updated frame");
        assert_eq!(
            node_delivery_rejection(&updated_with_content, "node-a"),
            Some("invalid_frame_data")
        );

        let mut legacy = value;
        legacy["targets"][0]["connection_id"] = json!("01a27d62-7daf-7c73-ab5f-6c8e4709ac11");
        assert!(serde_json::from_value::<NodeDelivery>(legacy).is_err());
    }

    #[test]
    fn node_delivery_accepts_stream_frames_and_rejects_invalid_stream_data() {
        let connection_id = snowflake(9_223_372_036_854_775_002);
        let user_id = snowflake(9_007_199_254_740_993);
        let device_id = snowflake(9_007_199_254_740_995);
        let session_id = snowflake(9_007_199_254_740_997);
        let message_id = snowflake(9_007_199_254_740_999);
        let room_id = snowflake(9_007_199_254_740_993);
        let delivery = |event_type: &str, event_id: SnowflakeId, data: Value| -> NodeDelivery {
            serde_json::from_value(json!({
                "node_id": "node-a",
                "event_id": event_id.to_string(),
                "event_type": event_type,
                "targets": [{
                    "connection_id": connection_id.to_string(),
                    "user_id": user_id.to_string(),
                    "device_id": device_id.to_string(),
                    "session_id": session_id.to_string(),
                }],
                "frame": {
                    "type": event_type,
                    "version": 5,
                    "event_id": event_id.to_string(),
                    "data": data,
                },
            }))
            .expect("stream node delivery")
        };

        let chunk_event = snowflake(9_223_372_036_854_775_021);
        let chunk = delivery(
            "stream.chunk",
            chunk_event,
            json!({
                "message_id": message_id.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 7,
                "sender_id": user_id.to_string(),
                "client_msg_id": "stream-1",
                "start_index": 0,
                "packets": ["a"],
                "end": false,
                "room_acl_version": 2,
            }),
        );
        assert_eq!(node_delivery_rejection(&chunk, "node-a"), None);

        let end_event = snowflake(9_223_372_036_854_775_022);
        let end_chunk = delivery(
            "stream.chunk",
            end_event,
            json!({
                "message_id": message_id.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 7,
                "sender_id": user_id.to_string(),
                "client_msg_id": "stream-1",
                "start_index": 1,
                "packets": [],
                "end": true,
                "room_acl_version": 2,
            }),
        );
        assert_eq!(node_delivery_rejection(&end_chunk, "node-a"), None);

        let invalid_chunk = delivery(
            "stream.chunk",
            snowflake(9_223_372_036_854_775_023),
            json!({
                "message_id": message_id.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 7,
                "sender_id": user_id.to_string(),
                "client_msg_id": "stream-1",
                "start_index": 1,
                "packets": [],
                "end": false,
                "room_acl_version": 2,
            }),
        );
        assert_eq!(
            node_delivery_rejection(&invalid_chunk, "node-a"),
            Some("invalid_frame_data")
        );

        let completed_event = snowflake(9_223_372_036_854_775_024);
        let completed = delivery(
            "stream.completed",
            completed_event,
            json!({
                "message_id": message_id.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 7,
                "sender_id": user_id.to_string(),
                "client_msg_id": "stream-1",
                "message_version": 2,
                "change_cursor": 5,
                "room_acl_version": 2,
                "content_type": "stream",
                "content": "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"a\"],\"end\":true}",
                "created_at": "2026-12-17T00:00:00Z",
                "metadata": server_metadata(false),
                "completed_at": "2026-12-17T00:00:01Z",
            }),
        );
        assert_eq!(node_delivery_rejection(&completed, "node-a"), None);

        let invalid_completed = delivery(
            "stream.completed",
            snowflake(9_223_372_036_854_775_025),
            json!({
                "message_id": message_id.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 7,
                "sender_id": user_id.to_string(),
                "client_msg_id": "stream-1",
                "message_version": 2,
                "change_cursor": 5,
                "room_acl_version": 2,
                "content_type": "stream",
                "content": "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"a\"],\"end\":false}",
                "created_at": "2026-12-17T00:00:00Z",
                "metadata": server_metadata(false),
                "completed_at": "2026-12-17T00:00:01Z",
            }),
        );
        assert_eq!(
            node_delivery_rejection(&invalid_completed, "node-a"),
            Some("invalid_frame_data")
        );
    }

    #[test]
    fn sync_bff_error_mapping_preserves_reset_scope_and_size_error() {
        let reset_sync = map_collab_error(CollabCallError {
            code: "reset_required".into(),
            message: "Sync position must be reset".into(),
            retryable: false,
            reset_scope: Some("sync".into()),
        });
        assert_eq!(reset_sync.status, axum::http::StatusCode::CONFLICT);
        assert_eq!(reset_sync.code, "reset_required");
        assert_eq!(reset_sync.reset_scope, Some("sync"));

        let reset_room = map_collab_error(CollabCallError {
            code: "reset_required".into(),
            message: "Sync position must be reset".into(),
            retryable: false,
            reset_scope: Some("room".into()),
        });
        assert_eq!(
            reset_room.status,
            axum::http::StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(reset_room.code, "dependency_unavailable");
        assert_eq!(reset_room.reset_scope, None);

        let invalid_cursor = map_collab_error(CollabCallError {
            code: "invalid_cursor".into(),
            message: "Invalid cursor".into(),
            retryable: false,
            reset_scope: None,
        });
        assert_eq!(invalid_cursor.status, axum::http::StatusCode::BAD_REQUEST);
        assert_eq!(invalid_cursor.code, "invalid_cursor");

        let too_large = map_collab_error(CollabCallError {
            code: "sync_response_too_large".into(),
            message: "Sync response exceeded the size limit".into(),
            retryable: false,
            reset_scope: None,
        });
        assert_eq!(too_large.status, axum::http::StatusCode::BAD_GATEWAY);
        assert_eq!(too_large.code, "sync_response_too_large");
        assert_eq!(too_large.reset_scope, None);

        let unknown = map_collab_error(CollabCallError {
            code: "collaboration_boom".into(),
            message: "boom".into(),
            retryable: true,
            reset_scope: None,
        });
        assert_eq!(unknown.status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(unknown.code, "dependency_unavailable");
    }

    #[test]
    fn ws_protocol_is_version_five_and_rejects_noncurrent_and_unknown_frames() {
        assert_eq!(protocol::PROTOCOL_VERSION, 5);
        assert_eq!(crate::protocol_v5::WS_SUBPROTOCOL, "syncwave.ws.v5");
        let ready = protocol::connection_ready(&ConnectionLease {
            connection_id: snowflake(9_223_372_036_854_775_001),
            user_id: snowflake(9_007_199_254_740_993),
            device_id: snowflake(9_007_199_254_740_995),
            session_id: snowflake(9_007_199_254_740_997),
            node_id: "node-a".into(),
            node_generation: snowflake(9_223_372_036_854_775_002),
            platform: "win32".into(),
            background: false,
        });
        assert_eq!(ready["version"], 5);
        assert_eq!(
            protocol::error_frame(
                "friendship_required",
                "friendship required",
                false,
                Some("r1")
            )["version"],
            5
        );

        // Non-current frames (including a frame carrying a new content type) must
        // be rejected as unsupported protocol version, never silently processed.
        for frame in [
            r#"{"type":"ping","version":6}"#,
            r#"{"type":"message.send","version":6,"request_id":"r1","room_id":"9223372036854775807","client_msg_id":"c1","content_type":"image","content":"{\"file_id\":\"9007199254740993\"}"}"#,
            r#"{"type":"message.read","version":6,"request_id":"r1","room_id":"9223372036854775807","last_read_seq":1}"#,
        ] {
            assert!(
                matches!(
                    protocol::parse_client_frame(frame),
                    Err(ProtocolError::UnsupportedVersion)
                ),
                "non-current frame must be rejected: {frame}"
            );
        }
        assert!(matches!(
            protocol::parse_client_frame(r#"{"type":"ping","version":5}"#),
            Ok(ClientFrame::Ping(None))
        ));
        for server_frame in [
            r#"{"type":"message.updated","version":5,"request_id":"r1","room_id":"9223372036854775807"}"#,
            r#"{"type":"message.created","version":5,"event_id":"9007199254740993"}"#,
        ] {
            assert!(
                matches!(
                    protocol::parse_client_frame(server_frame),
                    Err(ProtocolError::UnsupportedType)
                ),
                "server frame type must be rejected as client input: {server_frame}"
            );
        }

        for frame_type in [
            "contact.updated",
            "friend_request.updated",
            "block.updated",
            "room.member.role.updated",
            "room.muted",
            "room.disbanded",
            "file.reference.confirmed",
            "file.reference.released",
            "file.scope.released",
        ] {
            assert!(
                matches!(
                    protocol::parse_client_frame(&format!(
                        r#"{{"type":"{frame_type}","version":5}}"#
                    )),
                    Err(ProtocolError::UnsupportedType)
                ),
                "no new WS frame type is allowed: {frame_type}"
            );
        }
    }

    #[test]
    fn subprotocol_gate_uses_the_stable_400_unsupported_protocol_error() {
        let error = ApiError::unsupported_protocol();
        assert_eq!(error.status, axum::http::StatusCode::BAD_REQUEST);
        assert_eq!(error.code, "unsupported_protocol");
        assert_eq!(error.message, "WebSocket subprotocol not supported");
        assert_eq!(error.reset_scope, None);

        for rejected in ["syncwave.ws.v6"] {
            let mut headers = axum::http::HeaderMap::new();
            headers.insert(
                axum::http::header::SEC_WEBSOCKET_PROTOCOL,
                axum::http::HeaderValue::from_static(rejected),
            );
            assert_eq!(protocol::negotiate_subprotocol(&headers), None);
        }
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::SEC_WEBSOCKET_PROTOCOL,
            axum::http::HeaderValue::from_static("syncwave.ws.v5"),
        );
        assert_eq!(
            protocol::negotiate_subprotocol(&headers),
            Some(crate::protocol_v5::WS_SUBPROTOCOL)
        );
        assert_eq!(
            protocol::negotiate_subprotocol(&axum::http::HeaderMap::new()),
            None
        );
    }
}
