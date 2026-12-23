#![cfg(feature = "integration")]

//! Real WebSocket delivery with the Realtime Push credential unable to access
//! the independent Notifications fan-out stream.

use async_nats::{jetstream, HeaderMap};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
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
const STREAM_NOTIFICATION_FANOUT: &str = "SYNCWAVE_NOTIFICATION_FANOUT";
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_online_delivery_is_independent_of_notification_publishing() {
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
    fixture_js
        .get_stream(STREAM_NOTIFICATION_FANOUT)
        .await
        .expect("healthy notification stream exists on the same JetStream account");
    let push_client = connect_nats(
        &required("SYNCWAVE_MESSAGE_PUSH_NATS_USER"),
        &required("SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD"),
    )
    .await;
    let push_js = jetstream::new(push_client);
    assert!(
        !matches!(
            tokio::time::timeout(
                Duration::from_secs(3),
                push_js.get_stream(STREAM_NOTIFICATION_FANOUT),
            )
            .await,
            Ok(Ok(_))
        ),
        "Realtime Push must not inspect the notification stream"
    );
    let publish = tokio::time::timeout(Duration::from_secs(3), async {
        let ack = push_js
            .publish(
                format!("events.notification.fanout.{shard}"),
                b"synthetic ACL probe".to_vec().into(),
            )
            .await
            .map_err(|_| ())?;
        ack.await.map_err(|_| ())
    })
    .await;
    assert!(
        !matches!(publish, Ok(Ok(_))),
        "Realtime Push must not publish a notification fan-out source"
    );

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
    drop(ws);
    push_worker.abort();
    let _ = push_worker.await;
    drop(gateway);
}
