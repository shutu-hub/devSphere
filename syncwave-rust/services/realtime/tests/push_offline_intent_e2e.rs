#![cfg(feature = "integration")]

//! Real task-9.4 coverage: realtime-push consumes real `to_push` events,
//! delivers online frames through a real Gateway, and publishes durable
//! `notification.offline_push` intents to the real Notifications JetStream
//! stream. The test starts real Identity/Collaboration-backed users and rooms,
//! a real Gateway process, and the production Push worker loop in-process.
//!
//! Online/foreground platform suppression, fully offline targets, sender
//! exclusion, `is_offline_push=false`, deterministic Nats-Msg-Id idempotency,
//! retry-exhaustion DLQ and raw-event replay are all asserted against real
//! Redis/NATS/HTTP/WebSocket dependencies.

use async_nats::{
    jetstream::{
        self,
        consumer::{pull, AckPolicy, DeliverPolicy, PullConsumer},
        Message,
    },
    HeaderMap,
};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    env,
    net::TcpListener,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::task::JoinHandle;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        client::IntoClientRequest, http::HeaderValue, Error as WsError, Message as WsMessage,
    },
};
use url::Url;

const SHARDS: u32 = 16;
const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const FRAME_TIMEOUT: Duration = Duration::from_secs(20);
const GATEWAY_BIN: &str = env!("CARGO_BIN_EXE_realtime-gateway");
const STREAM_MESSAGE_DLQ: &str = "SYNCWAVE_MESSAGE_DLQ";
const STREAM_NOTIFICATION_INTENTS: &str = "SYNCWAVE_NOTIFICATION_INTENTS";
const TEST_PUSH_INSTANCE: &str = "6300";
const TEST_GATEWAY_INSTANCE: &str = "6301";

const REQUIRED_ENV: &[&str] = &[
    "SYNCWAVE_NATS_URL",
    "SYNCWAVE_NATS_USER",
    "SYNCWAVE_NATS_PASSWORD",
    "SYNCWAVE_REALTIME_NATS_USER",
    "SYNCWAVE_REALTIME_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_PUSH_NATS_USER",
    "SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_NATS_USER",
    "SYNCWAVE_MESSAGE_NATS_PASSWORD",
    "NATS_FIXTURE_PASSWORD",
    "SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD",
    "SYNCWAVE_REDIS_URL",
    "SYNCWAVE_BUSINESS_REDIS_URL",
    "SYNCWAVE_MESSAGE_REDIS_URL",
    "SYNCWAVE_IDENTITY_INTERNAL_URL",
    "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
    "SYNCWAVE_COLLABORATION_INTERNAL_URL",
    "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
    "SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN",
];

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required real test env {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn push_subject(shard: u32) -> String {
    format!("events.message.to_push.{shard}")
}

fn shard_for_room(room_id: SnowflakeId, shards: u32) -> u32 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in room_id.to_string().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % u64::from(shards.max(1))) as u32
}

fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind an ephemeral test port");
    let port = listener.local_addr().expect("test port address").port();
    drop(listener);
    port
}

fn identity_url(base: &str, path: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), path)
}

async fn http_json(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: String,
    token: Option<&str>,
    body: Option<Value>,
    label: &str,
    expected: StatusCode,
) -> Value {
    let mut builder = client.request(method, &url);
    if let Some(token) = token {
        builder = builder.bearer_auth(token);
    }
    if let Some(body) = body {
        builder = builder.json(&body);
    }
    let response = builder
        .send()
        .await
        .unwrap_or_else(|error| panic!("{label} request failed: {error}"));
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status != expected {
        let code = body
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("-");
        panic!("{label} failed with status {status} (code {code})");
    }
    body
}

struct TestUser {
    id: SnowflakeId,
    tokens: HashMap<String, String>,
}

impl TestUser {
    fn token(&self, platform: &str) -> &str {
        self.tokens
            .get(platform)
            .unwrap_or_else(|| panic!("missing session token for platform {platform}"))
    }
}

async fn create_user_with_platforms(
    client: &reqwest::Client,
    identity_base: &str,
    prefix: &str,
    platforms: &[&str],
) -> TestUser {
    // Identity usernames are 3..=32 lowercase ASCII letters/digits/underscore.
    let username = format!("oid_{}", &random_correlation_id()[..20]);
    http_json(
        client,
        reqwest::Method::POST,
        identity_url(identity_base, "/v1/auth/register"),
        None,
        Some(json!({"username": username, "password": PASSWORD})),
        "register",
        StatusCode::CREATED,
    )
    .await;

    let mut tokens = HashMap::new();
    let mut user_id = None;
    for (index, platform) in platforms.iter().enumerate() {
        let login = http_json(
            client,
            reqwest::Method::POST,
            identity_url(identity_base, "/v1/auth/login"),
            None,
            Some(json!({
                "username": username,
                "password": PASSWORD,
                "device": {
                    "name": format!("offline-intent-{prefix}-{platform}-{index}"),
                    "platform": platform,
                }
            })),
            "login",
            StatusCode::OK,
        )
        .await;
        let id = login["user"]["id"]
            .as_str()
            .expect("login user id string")
            .parse::<SnowflakeId>()
            .expect("login user snowflake id");
        if let Some(existing) = user_id {
            assert_eq!(existing, id, "all platform logins must be the same user");
        } else {
            user_id = Some(id);
        }
        let token = login["access_token"]
            .as_str()
            .expect("login access token")
            .to_string();
        tokens.insert((*platform).to_string(), token);
    }
    TestUser {
        id: user_id.expect("at least one platform"),
        tokens,
    }
}

async fn make_friends(
    client: &reqwest::Client,
    collab_base: &str,
    requester_token: &str,
    target_token: &str,
    target_id: SnowflakeId,
) {
    let request = http_json(
        client,
        reqwest::Method::POST,
        identity_url(collab_base, "/v1/contacts/requests"),
        Some(requester_token),
        Some(json!({"target_id": target_id.to_string()})),
        "friend request",
        StatusCode::CREATED,
    )
    .await;
    let request_id = request["request"]["id"]
        .as_str()
        .expect("friend request id")
        .to_string();
    let accepted = http_json(
        client,
        reqwest::Method::POST,
        identity_url(
            collab_base,
            &format!("/v1/contacts/requests/{request_id}/accept"),
        ),
        Some(target_token),
        None,
        "accept friend request",
        StatusCode::OK,
    )
    .await;
    assert_eq!(accepted["friendship_created"].as_bool(), Some(true));
}

async fn create_group(
    client: &reqwest::Client,
    collab_base: &str,
    token: &str,
    name: &str,
    member_ids: &[SnowflakeId],
) -> SnowflakeId {
    let group = http_json(
        client,
        reqwest::Method::POST,
        identity_url(collab_base, "/v1/rooms"),
        Some(token),
        Some(json!({
            "type": "group",
            "name": name,
            "member_ids": member_ids
                .iter()
                .map(|member| member.to_string())
                .collect::<Vec<_>>(),
        })),
        "create group",
        StatusCode::CREATED,
    )
    .await;
    group["id"]
        .as_str()
        .expect("created room id")
        .parse::<SnowflakeId>()
        .expect("created room snowflake id")
}

async fn membership_values(
    client: &reqwest::Client,
    collab_base: &str,
    room_id: SnowflakeId,
) -> (i64, i64) {
    let token = required("SYNCWAVE_COLLABORATION_SERVICE_TOKEN");
    let snapshot = http_json(
        client,
        reqwest::Method::GET,
        identity_url(
            collab_base,
            &format!("/internal/v1/rooms/{room_id}/membership-snapshot"),
        ),
        Some(&token),
        None,
        "membership snapshot",
        StatusCode::OK,
    )
    .await;
    assert_eq!(snapshot["status"].as_str(), Some("active"));
    let acl_version = snapshot["acl_version"]
        .as_i64()
        .expect("snapshot acl_version");
    let max_join_seq = snapshot["members"]
        .as_array()
        .expect("snapshot members")
        .iter()
        .map(|member| member["join_seq"].as_i64().unwrap_or(0))
        .max()
        .unwrap_or(0);
    (acl_version, max_join_seq + 1)
}

async fn issue_ws_ticket(client: &reqwest::Client, identity_base: &str, token: &str) -> String {
    let issued = http_json(
        client,
        reqwest::Method::POST,
        identity_url(identity_base, "/v1/auth/ws-ticket"),
        Some(token),
        None,
        "ws ticket",
        StatusCode::OK,
    )
    .await;
    issued["ticket"]
        .as_str()
        .expect("ws ticket must be a string")
        .to_string()
}

struct GatewayProcess {
    child: Child,
    node_id: String,
    port: u16,
    stopped: bool,
}

impl GatewayProcess {
    fn spawn(node_id: &str, instance_id: &str, port: u16) -> Self {
        let child = Command::new(GATEWAY_BIN)
            .env_remove("SYNCWAVE_POSTGRES_URL")
            .env("SYNCWAVE_BIND", format!("127.0.0.1:{port}"))
            .env("SYNCWAVE_NODE_ID", node_id)
            .env("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", instance_id)
            .env("SYNCWAVE_WS_LEASE_MS", "20000")
            .env("SYNCWAVE_WS_HEARTBEAT_MS", "5000")
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|error| panic!("spawn realtime-gateway {node_id} failed: {error}"));
        Self {
            child,
            node_id: node_id.to_string(),
            port,
            stopped: false,
        }
    }

    async fn wait_ready(&mut self, health_client: &reqwest::Client) {
        let url = format!("http://127.0.0.1:{}/health/ready", self.port);
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap_or_else(|error| {
                panic!("wait realtime-gateway {} failed: {error}", self.node_id)
            }) {
                panic!(
                    "realtime-gateway {} exited before readiness with {status}",
                    self.node_id
                );
            }
            if let Ok(response) = health_client.get(&url).send().await {
                if response.status().is_success() {
                    return;
                }
            }
            if Instant::now() >= deadline {
                panic!(
                    "realtime-gateway {} did not become ready within {:?}",
                    self.node_id, READY_TIMEOUT
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for GatewayProcess {
    fn drop(&mut self) {
        if !self.stopped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.stopped = true;
        }
    }
}

struct WsClient {
    label: String,
    frames: Arc<Mutex<Vec<Value>>>,
    task: JoinHandle<()>,
}

impl Drop for WsClient {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn open_ws(label: &str, port: u16, ticket: &str, expected_user_id: SnowflakeId) -> WsClient {
    let mut url = Url::parse(&format!("ws://127.0.0.1:{port}/ws"))
        .unwrap_or_else(|_| panic!("build websocket url {label} failed"));
    url.query_pairs_mut().append_pair("ticket", ticket);
    let mut request = url
        .as_str()
        .into_client_request()
        .unwrap_or_else(|_| panic!("build websocket request {label} failed"));
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static("syncwave.ws.v5"),
    );
    let (ws, response) =
        match tokio::time::timeout(Duration::from_secs(10), connect_async(request)).await {
            Ok(Ok(pair)) => pair,
            Ok(Err(WsError::Http(response))) => {
                panic!(
                    "websocket handshake {label} failed with HTTP {}",
                    response.status()
                )
            }
            Ok(Err(_)) => panic!("websocket handshake {label} failed"),
            Err(_) => panic!("websocket handshake {label} timed out"),
        };
    assert_eq!(
        response
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|value| value.to_str().ok()),
        Some("syncwave.ws.v5")
    );
    let frames = Arc::new(Mutex::new(Vec::new()));
    let reader_frames = frames.clone();
    let task = tokio::spawn(async move {
        let mut ws = ws;
        while let Some(message) = ws.next().await {
            match message {
                Ok(WsMessage::Text(text)) => {
                    if let Ok(value) = serde_json::from_str::<Value>(text.as_str()) {
                        reader_frames
                            .lock()
                            .expect("websocket frame mutex")
                            .push(value);
                    }
                }
                Ok(WsMessage::Ping(payload)) => {
                    if ws.send(WsMessage::Pong(payload)).await.is_err() {
                        break;
                    }
                }
                Ok(WsMessage::Close(_)) => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    let client = WsClient {
        label: label.to_string(),
        frames,
        task,
    };
    let ready = wait_for_frame(&client, "connection.ready", |frame| {
        frame["type"].as_str() == Some("connection.ready")
    })
    .await;
    assert_eq!(ready["version"].as_u64(), Some(5));
    assert_eq!(
        ready["user_id"].as_str(),
        Some(expected_user_id.to_string().as_str())
    );
    client
}

async fn wait_for_frame(
    client: &WsClient,
    description: &str,
    predicate: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        let found = {
            let frames = client.frames.lock().expect("websocket frame mutex");
            frames.iter().find(|frame| predicate(frame)).cloned()
        };
        if let Some(frame) = found {
            return frame;
        }
        if Instant::now() >= deadline {
            panic!(
                "client {} did not receive {description} within {:?}",
                client.label, FRAME_TIMEOUT
            );
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn history_metadata(is_offline_push: bool) -> Value {
    history_metadata_for(Some((
        is_offline_push,
        "Intent title",
        "Intent desc",
        "intent-ex",
    )))
}

fn history_metadata_for(offline: Option<(bool, &str, &str, &str)>) -> Value {
    let is_offline_push = offline.map(|value| value.0).unwrap_or(true);
    let offline_push_info = offline.map(|(_, title, desc, ex)| {
        json!({
            "title": title,
            "desc": desc,
            "ex": ex,
            "ios_push_sound": "default",
            "ios_badge_count": 17,
        })
    });
    json!({
        "sender_platform": "win32",
        "options": {
            "is_not_notification": true,
            "is_send_msg": true,
            "is_history": true,
            "is_persistent": true,
            "is_offline_push": is_offline_push,
            "is_unread_count": true,
            "is_conversation_update": true,
            "is_sender_sync": true,
            "is_not_private": true,
            "is_sender_conversation_update": true,
            "is_reaction_from_cache": true,
        },
        "at_user_id_list": [],
        "at_all": false,
        "attached_info": "",
        "ex": "",
        "offline_push_info": offline_push_info,
        "client_format_version": 1,
    })
}

async fn connect_nats(user: &str, password: &str) -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password(user.to_string(), password.to_string())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&required("SYNCWAVE_NATS_URL"))
        .await
        .unwrap_or_else(|_| panic!("real NATS user {user} did not connect"))
}

async fn publish_push_event(
    api_js: &jetstream::Context,
    shard: u32,
    nats_msg_id: &str,
    envelope: &Value,
) {
    let payload = serde_json::to_vec(envelope).expect("serialize to_push event");
    let mut headers = HeaderMap::new();
    headers.insert("Nats-Msg-Id", nats_msg_id.to_string());
    let ack = api_js
        .publish_with_headers(push_subject(shard), headers, payload.into())
        .await
        .expect("publish real to_push event");
    ack.await.expect("real to_push PubAck");
}

fn event_created(
    event_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    room_seq: i64,
    acl_version: i64,
    metadata: Value,
) -> Value {
    let now = Utc::now();
    json!({
        "schema_version": 2,
        "event_id": event_id.to_string(),
        "event_type": "message.created",
        "occurred_at": now,
        "trace_id": random_correlation_id(),
        "data": {
            "message_id": message_id.to_string(),
            "room_id": room_id.to_string(),
            "room_seq": room_seq,
            "sender_id": sender_id.to_string(),
            "client_msg_id": unique("offline-intent-"),
            "message_version": 1,
            "content_type": "text/plain",
            "content": "SECRET-BODY-DO-NOT-LEAK",
            "created_at": now,
            "room_acl_version": acl_version,
            "metadata": metadata,
            "request_hash": "00",
            "sender_membership_epoch": 1,
            "request_fingerprint_version": 2,
            "client_flags": {"is_online_only": false, "not_offline_push": false},
        },
    })
}

struct CapturedIntent {
    subject: String,
    payload: Value,
}

#[derive(Clone)]
struct ObservedIntent {
    payload: Value,
}

async fn notification_consumer(fixture_js: &jetstream::Context, shard: u32) -> PullConsumer {
    let stream = fixture_js
        .get_stream(STREAM_NOTIFICATION_INTENTS)
        .await
        .expect("real notification intent stream missing");
    stream
        .get_consumer::<pull::Config>(&format!("notification-intent-{shard}"))
        .await
        .expect("real notification shard consumer missing")
}

async fn collect_notification_intents(
    consumer: &PullConsumer,
    expected_min: usize,
    overall_timeout: Duration,
) -> Vec<CapturedIntent> {
    let deadline = Instant::now() + overall_timeout;
    let quiet = Duration::from_millis(700);
    let mut last_new = Instant::now();
    let mut captured = Vec::new();
    loop {
        let mut batch = consumer
            .fetch()
            .max_messages(1)
            .expires(Duration::from_millis(250))
            .messages()
            .await
            .expect("real notification intent fetch");
        let mut received = false;
        while let Some(item) = batch.next().await {
            let message = item.expect("real notification intent delivery");
            let payload: Value =
                serde_json::from_slice(&message.message.payload).expect("notification intent JSON");
            message.ack().await.expect("notification intent ACK");
            captured.push(CapturedIntent {
                subject: message.message.subject.to_string(),
                payload,
            });
            received = true;
            last_new = Instant::now();
        }
        if captured.len() >= expected_min && last_new.elapsed() >= quiet {
            break;
        }
        if Instant::now() >= deadline {
            break;
        }
        if !received {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    captured
}

async fn disable_notification_subjects(fixture_js: &jetstream::Context) -> Vec<String> {
    let stream = fixture_js
        .get_stream(STREAM_NOTIFICATION_INTENTS)
        .await
        .expect("real notification intent stream missing");
    let original = stream.cached_info().config.clone();
    let mut disabled = original.clone();
    disabled.subjects = vec!["events.notification.intent.disabled".into()];
    fixture_js
        .update_stream(disabled)
        .await
        .expect("disable notification intent subjects for failure test");
    original.subjects
}

async fn restore_notification_subjects(fixture_js: &jetstream::Context, subjects: Vec<String>) {
    let stream = fixture_js
        .get_stream(STREAM_NOTIFICATION_INTENTS)
        .await
        .expect("real notification intent stream missing");
    let mut restored = stream.cached_info().config.clone();
    restored.subjects = subjects;
    fixture_js
        .update_stream(restored)
        .await
        .expect("restore notification intent subjects");
}

async fn wait_for_observed(
    observed: &Arc<Mutex<Vec<ObservedIntent>>>,
    description: &str,
    predicate: impl Fn(&[ObservedIntent]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        {
            let messages = observed.lock().expect("observed intent mutex");
            if predicate(&messages) {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("core-NATS observer did not see {description}");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn wait_for_message_dlq_record(
    fixture_js: &jetstream::Context,
    shard: u32,
    event_id: SnowflakeId,
    timeout: Duration,
) -> Value {
    let stream = fixture_js
        .get_stream(STREAM_MESSAGE_DLQ)
        .await
        .expect("real message DLQ stream missing");
    let name = format!("offline-intent-dlq-{}", &random_correlation_id()[..20]);
    let consumer = stream
        .get_or_create_consumer(
            &name,
            pull::Config {
                durable_name: Some(name.clone()),
                ack_policy: AckPolicy::Explicit,
                deliver_policy: DeliverPolicy::All,
                filter_subject: format!("events.message.dlq.push.{shard}"),
                max_ack_pending: 10,
                ..Default::default()
            },
        )
        .await
        .expect("create message DLQ test consumer");
    let deadline = Instant::now() + timeout;
    loop {
        let mut batch = consumer
            .fetch()
            .max_messages(1)
            .expires(Duration::from_millis(500))
            .messages()
            .await
            .expect("fetch message DLQ");
        while let Some(item) = batch.next().await {
            let message: Message = item.expect("real message DLQ delivery");
            let record: Value =
                serde_json::from_slice(&message.message.payload).expect("message DLQ JSON");
            message.ack().await.expect("message DLQ ACK");
            let record_event_id = record["original"]["event_id"]
                .as_str()
                .and_then(|value| value.parse::<SnowflakeId>().ok());
            if record_event_id == Some(event_id) {
                let _ = stream.delete_consumer(&name).await;
                return record;
            }
        }
        if Instant::now() >= deadline {
            let _ = stream.delete_consumer(&name).await;
            panic!("message DLQ record for event {event_id} did not appear");
        }
    }
}

async fn redis_get(
    connection: &mut redis::aio::MultiplexedConnection,
    key: &str,
) -> Option<String> {
    redis::cmd("GET")
        .arg(key)
        .query_async(connection)
        .await
        .unwrap_or_else(|_| panic!("real Redis GET failed for {key}"))
}

async fn redis_del(connection: &mut redis::aio::MultiplexedConnection, key: &str) {
    let _: i64 = redis::cmd("DEL")
        .arg(key)
        .query_async(connection)
        .await
        .unwrap_or_else(|_| panic!("real Redis DEL failed for {key}"));
}

async fn wait_for_owner(
    connection: &mut redis::aio::MultiplexedConnection,
    worker: &mut JoinHandle<Result<(), SafeError>>,
    key: &str,
) {
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        if redis_get(connection, key).await.is_some() {
            return;
        }
        if worker.is_finished() {
            panic!("realtime-push exited before acquiring the test shard owner key");
        }
        if Instant::now() >= deadline {
            panic!("realtime-push did not acquire the test shard owner key");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn expected_platforms(foreground: bool) -> Vec<&'static str> {
    if foreground {
        vec!["android", "web"]
    } else {
        vec!["android", "ios", "web"]
    }
}

struct IntentExpectation<'a> {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    target_id: SnowflakeId,
    acl_version: i64,
    platforms: &'a [&'a str],
}

fn assert_intent_payload(intent: &CapturedIntent, shard: u32, expected: &IntentExpectation<'_>) {
    assert_eq!(
        intent.subject,
        format!("events.notification.intent.{shard}")
    );
    let value = &intent.payload;
    assert_eq!(value["version"].as_u64(), Some(1));
    assert_eq!(value["event_type"], "notification.offline_push");
    let intent_id = value["intent_id"]
        .as_str()
        .expect("intent_id string")
        .parse::<SnowflakeId>()
        .expect("intent_id Snowflake");
    assert!(intent_id.get() > 0);
    assert!(value["created_at"]
        .as_str()
        .is_some_and(|created| { chrono::DateTime::parse_from_rfc3339(created).is_ok() }));
    assert_eq!(
        sorted_keys(value),
        vec!["created_at", "data", "event_type", "intent_id", "version"]
    );
    let data = &value["data"];
    assert_eq!(
        sorted_keys(data),
        vec![
            "message_id",
            "offline_push",
            "room_acl_version",
            "room_id",
            "room_seq",
            "sender_id",
            "target_platforms",
            "target_user_id",
        ]
    );
    assert_eq!(data["message_id"], expected.message_id.to_string());
    assert_eq!(data["room_id"], expected.room_id.to_string());
    assert_eq!(data["room_seq"].as_i64(), Some(expected.room_seq));
    assert_eq!(data["sender_id"], expected.sender_id.to_string());
    assert_eq!(data["target_user_id"], expected.target_id.to_string());
    assert_eq!(
        data["room_acl_version"].as_i64(),
        Some(expected.acl_version)
    );
    assert_eq!(
        data["target_platforms"],
        serde_json::json!(expected.platforms)
    );
    assert_eq!(
        sorted_keys(&data["offline_push"]),
        vec!["desc", "ex", "ios_push_sound", "title"]
    );
    assert_eq!(data["offline_push"]["title"], "Intent title");
    assert_eq!(data["offline_push"]["desc"], "Intent desc");
    assert_eq!(data["offline_push"]["ex"], "intent-ex");
    assert_eq!(data["offline_push"]["ios_push_sound"], "default");
    assert!(data.get("content").is_none());
    assert!(data.get("offline_push_info").is_none());
    assert!(data["offline_push"].get("ios_badge_count").is_none());
    assert!(!intent
        .payload
        .to_string()
        .contains("SECRET-BODY-DO-NOT-LEAK"));
}

fn sorted_keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("JSON object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_push_publishes_offline_intents_for_online_offline_and_failure_paths() {
    for name in REQUIRED_ENV {
        let _ = required(name);
    }
    let _ = syncwave_platform::telemetry::init();
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("real HTTP client");
    let health = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .expect("health HTTP client");
    let identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let collab_base = required("SYNCWAVE_COLLABORATION_INTERNAL_URL");

    let sender =
        create_user_with_platforms(&http, &identity_base, "offline-sender-", &["web"]).await;
    let online = create_user_with_platforms(
        &http,
        &identity_base,
        "offline-online-",
        &["ios", "android", "web"],
    )
    .await;
    let offline = create_user_with_platforms(
        &http,
        &identity_base,
        "offline-target-",
        &["android", "ios", "web"],
    )
    .await;

    for target in [&online, &offline] {
        make_friends(
            &http,
            &collab_base,
            sender.token("web"),
            target.token("ios"),
            target.id,
        )
        .await;
    }
    let room_id = create_group(
        &http,
        &collab_base,
        sender.token("web"),
        &unique("offline-intent-room-"),
        &[online.id, offline.id],
    )
    .await;
    let shard = shard_for_room(room_id, SHARDS);
    let (acl_version, room_seq) = membership_values(&http, &collab_base, room_id).await;
    let message_events = IdGenerator::new(IdNamespace::Test, 6101)
        .expect("test ID generator for fixed event/message IDs");
    let next_id = || message_events.next().expect("test Snowflake ID generation");

    let gateway_port = free_port();
    let mut gateway = GatewayProcess::spawn(
        "offline-intent-gateway",
        TEST_GATEWAY_INSTANCE,
        gateway_port,
    );
    gateway.wait_ready(&health).await;

    let push_owner_key = format!("syncwave:message:owner:push:{shard}");
    let redis_client = redis::Client::open(required("SYNCWAVE_MESSAGE_REDIS_URL"))
        .expect("real realtime-push Redis URL");
    let mut redis = redis_client
        .get_multiplexed_async_connection()
        .await
        .expect("real realtime-push Redis connection");
    redis_del(&mut redis, &push_owner_key).await;
    env::set_var("SYNCWAVE_MESSAGE_SHARDS", SHARDS.to_string());
    env::set_var("SYNCWAVE_MESSAGE_SHARD_START", shard.to_string());
    env::set_var("SYNCWAVE_MESSAGE_SHARD_END", (shard + 1).to_string());
    env::set_var("SYNCWAVE_MESSAGE_OWNER_TTL_MS", "5000");
    env::set_var("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS", "1000");
    env::set_var("SYNCWAVE_MEMBERSHIP_CACHE_MS", "100");
    env::set_var("SYNCWAVE_MESSAGE_PUSH_MAX_ATTEMPTS", "2");
    env::set_var("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", TEST_PUSH_INSTANCE);
    let mut push_worker = tokio::spawn(async move {
        let result = syncwave_realtime::serve_push().await;
        if let Err(error) = &result {
            eprintln!("realtime-push test worker failed: {error}");
        }
        result
    });
    wait_for_owner(&mut redis, &mut push_worker, &push_owner_key).await;

    let fixture = connect_nats("fixture", &required("NATS_FIXTURE_PASSWORD")).await;
    let fixture_js = jetstream::new(fixture);
    let api = connect_nats(
        &required("SYNCWAVE_MESSAGE_NATS_USER"),
        &required("SYNCWAVE_MESSAGE_NATS_PASSWORD"),
    )
    .await;
    let api_js = jetstream::new(api);
    let notifications = connect_nats(
        "notifications",
        &required("SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD"),
    )
    .await;
    let notifications_js = jetstream::new(notifications.clone());
    let mut observed_subscription = notifications
        .subscribe(format!("events.notification.intent.{shard}"))
        .await
        .expect("subscribe to real notification intent subject as notifications");
    notifications
        .flush()
        .await
        .expect("flush core-NATS intent observer subscription");
    let observed = Arc::new(Mutex::new(Vec::new()));
    let observer_state = observed.clone();
    let observer_task = tokio::spawn(async move {
        while let Some(message) = observed_subscription.next().await {
            if let Ok(payload) = serde_json::from_slice::<Value>(&message.payload) {
                observer_state
                    .lock()
                    .expect("observed intent mutex")
                    .push(ObservedIntent { payload });
            }
        }
    });
    let notification_consumer = notification_consumer(&notifications_js, shard).await;

    // Phase 0: no online connection at all; both targets are offline.
    let m0 = next_id();
    let e0 = next_id();
    publish_push_event(
        &api_js,
        shard,
        &e0.to_string(),
        &event_created(
            e0,
            m0,
            room_id,
            sender.id,
            room_seq,
            acl_version,
            history_metadata(true),
        ),
    )
    .await;
    let phase0 =
        collect_notification_intents(&notification_consumer, 2, Duration::from_secs(20)).await;
    assert_eq!(
        phase0.len(),
        2,
        "both offline targets must receive one intent"
    );
    let phase0_targets = phase0
        .iter()
        .map(|intent| {
            (
                intent.payload["data"]["target_user_id"].as_str().unwrap(),
                intent,
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(phase0_targets.len(), 2);
    for target in [&online, &offline] {
        let intent = phase0_targets
            .get(target.id.to_string().as_str())
            .expect("phase 0 target intent");
        let platforms = expected_platforms(false);
        assert_intent_payload(
            intent,
            shard,
            &IntentExpectation {
                message_id: m0,
                room_id,
                room_seq,
                sender_id: sender.id,
                target_id: target.id,
                acl_version,
                platforms: &platforms,
            },
        );
    }
    assert!(!phase0_targets.contains_key(sender.id.to_string().as_str()));
    wait_for_observed(&observed, "phase-0 intent publishes", |messages| {
        messages
            .iter()
            .filter(|message| message.payload["data"]["message_id"] == m0.to_string())
            .count()
            >= 2
    })
    .await;
    let observed_phase0: Vec<ObservedIntent> = observed
        .lock()
        .expect("observed intent mutex")
        .iter()
        .filter(|message| message.payload["data"]["message_id"] == m0.to_string())
        .cloned()
        .collect();
    assert_eq!(observed_phase0.len(), 2);
    assert!(observed_phase0.iter().all(|message| {
        message.payload["data"]["target_user_id"] == online.id.to_string()
            || message.payload["data"]["target_user_id"] == offline.id.to_string()
    }));

    // Phase 1: the receiver has a real iOS foreground WebSocket. Its iOS
    // platform is suppressed while other provider-supported platforms remain.
    let ws_ticket = issue_ws_ticket(&http, &identity_base, online.token("ios")).await;
    let ws = open_ws("offline-intent-online", gateway_port, &ws_ticket, online.id).await;

    let m1 = next_id();
    let e1 = next_id();
    let e2 = next_id();
    let m2 = next_id();
    let e3 = next_id();
    let m3 = next_id();
    let e4 = next_id();
    for (event_id, message_id, offline_push) in [
        (e1, m1, true),
        (e2, m1, true),
        (e3, m2, true),
        (e4, m3, false),
    ] {
        publish_push_event(
            &api_js,
            shard,
            &event_id.to_string(),
            &event_created(
                event_id,
                message_id,
                room_id,
                sender.id,
                room_seq,
                acl_version,
                history_metadata(offline_push),
            ),
        )
        .await;
    }
    for event_id in [e1, e2, e3, e4] {
        wait_for_frame(&ws, "message.created frame", |frame| {
            frame["type"].as_str() == Some("message.created")
                && frame["event_id"].as_str() == Some(event_id.to_string().as_str())
        })
        .await;
    }
    let phase1 =
        collect_notification_intents(&notification_consumer, 4, Duration::from_secs(20)).await;
    assert_eq!(
        phase1.len(),
        4,
        "M1 duplicate event must dedupe to one intent per target; M2 adds one per target; M3 has no intent"
    );
    let mut phase1_by_key: BTreeMap<(String, String), &CapturedIntent> = BTreeMap::new();
    for intent in &phase1 {
        let message_id = intent.payload["data"]["message_id"]
            .as_str()
            .expect("intent message id")
            .to_string();
        let target_id = intent.payload["data"]["target_user_id"]
            .as_str()
            .expect("intent target id")
            .to_string();
        assert!(
            phase1_by_key
                .insert((message_id, target_id), intent)
                .is_none(),
            "duplicate intent for message/target"
        );
    }
    assert!(phase1_by_key
        .keys()
        .all(|(message_id, _)| message_id != &m3.to_string()));
    for message_id in [m1, m2] {
        for (target, foreground) in [(&online, true), (&offline, false)] {
            let intent = phase1_by_key
                .get(&(message_id.to_string(), target.id.to_string()))
                .expect("phase 1 intent");
            let platforms = expected_platforms(foreground);
            assert_intent_payload(
                intent,
                shard,
                &IntentExpectation {
                    message_id,
                    room_id,
                    room_seq,
                    sender_id: sender.id,
                    target_id: target.id,
                    acl_version,
                    platforms: &platforms,
                },
            );
        }
    }
    assert!(!phase1
        .iter()
        .any(|intent| intent.payload["data"]["target_user_id"] == sender.id.to_string()));
    wait_for_observed(&observed, "phase-1 intent publishes", |messages| {
        let m1_count = messages
            .iter()
            .filter(|message| message.payload["data"]["message_id"] == m1.to_string())
            .count();
        let m2_count = messages
            .iter()
            .filter(|message| message.payload["data"]["message_id"] == m2.to_string())
            .count();
        m1_count >= 4 && m2_count >= 2
    })
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let observed_phase1: Vec<ObservedIntent> =
        observed.lock().expect("observed intent mutex").clone();
    let observed_m1: Vec<ObservedIntent> = observed_phase1
        .iter()
        .filter(|message| message.payload["data"]["message_id"] == m1.to_string())
        .cloned()
        .collect();
    let observed_m2: Vec<ObservedIntent> = observed_phase1
        .iter()
        .filter(|message| message.payload["data"]["message_id"] == m2.to_string())
        .cloned()
        .collect();
    assert_eq!(
        observed_m1.len(),
        4,
        "core NATS must observe both duplicate events with deterministic keys"
    );
    assert_eq!(observed_m2.len(), 2);
    assert!(observed_phase1
        .iter()
        .all(|message| message.payload["data"]["message_id"] != m3.to_string()));
    for target in [&online, &offline] {
        let matching_m1 = observed_m1
            .iter()
            .filter(|message| message.payload["data"]["target_user_id"] == target.id.to_string())
            .collect::<Vec<_>>();
        assert_eq!(matching_m1.len(), 2);
        assert_ne!(
            matching_m1[0].payload["intent_id"], matching_m1[1].payload["intent_id"],
            "duplicate pushes must be separate attempts with freshly generated intent IDs"
        );
        let matching_m2 = observed_m2
            .iter()
            .filter(|message| message.payload["data"]["target_user_id"] == target.id.to_string())
            .collect::<Vec<_>>();
        assert_eq!(matching_m2.len(), 1);
    }
    observer_task.abort();
    let _ = observer_task.await;

    // Phase 2: make the intent stream reject our shard's subject to force real
    // publish failures. The to_push event must exhaust retries into the message
    // DLQ, then a raw replay after restoring the stream must publish once.
    let original_subjects = disable_notification_subjects(&fixture_js).await;
    let m4 = next_id();
    let e5 = next_id();
    publish_push_event(
        &api_js,
        shard,
        &e5.to_string(),
        &event_created(
            e5,
            m4,
            room_id,
            sender.id,
            room_seq,
            acl_version,
            history_metadata(true),
        ),
    )
    .await;
    let dlq_record =
        wait_for_message_dlq_record(&fixture_js, shard, e5, Duration::from_secs(30)).await;
    assert_eq!(dlq_record["reason"], "notification_intent_publish_failed");
    assert_eq!(dlq_record["attempts"].as_i64(), Some(2));
    assert_eq!(dlq_record["retry_exhausted"].as_bool(), Some(true));
    assert_eq!(
        dlq_record["original"]["event_id"].as_str(),
        Some(e5.to_string().as_str())
    );
    restore_notification_subjects(&fixture_js, original_subjects).await;

    let original_payload = serde_json::to_vec(&dlq_record["original"]).expect("DLQ original JSON");
    let mut headers = HeaderMap::new();
    headers.insert("Nats-Msg-Id", format!("replay-{e5}"));
    let ack = api_js
        .publish_with_headers(push_subject(shard), headers, original_payload.into())
        .await
        .expect("publish raw DLQ replay");
    ack.await.expect("raw DLQ replay PubAck");
    let replay =
        collect_notification_intents(&notification_consumer, 2, Duration::from_secs(20)).await;
    assert_eq!(replay.len(), 2, "replay must publish one intent per target");
    for target in [&online, &offline] {
        let intent = replay
            .iter()
            .find(|intent| intent.payload["data"]["target_user_id"] == target.id.to_string())
            .expect("replay intent for target");
        let platforms = expected_platforms(target.id == online.id);
        assert_intent_payload(
            intent,
            shard,
            &IntentExpectation {
                message_id: m4,
                room_id,
                room_seq,
                sender_id: sender.id,
                target_id: target.id,
                acl_version,
                platforms: &platforms,
            },
        );
    }
    assert!(!replay
        .iter()
        .any(|intent| { intent.payload["data"]["target_user_id"] == sender.id.to_string() }));

    drop(ws);
    push_worker.abort();
    let _ = push_worker.await;
    drop(gateway);
}
