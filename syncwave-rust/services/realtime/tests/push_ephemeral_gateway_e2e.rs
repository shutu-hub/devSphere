//! Real Gateway dual-node coverage for task 3.5, extended for task 6.8
//! membership/profile-version and removal/rejoin/disband fail-closed checks.
//!
//! The test starts two real `realtime-gateway` processes from this workspace
//! and the production `realtime-push` worker loop in-process. It uses the live
//! Identity, Collaboration, Redis, NATS and PostgreSQL-backed stack: users and
//! a group room are created through the real public APIs, memberships come from
//! the real Collaboration snapshot endpoint, WebSocket connections create real
//! Redis leases, and message events are published to an unused `to_push` shard.
//!
//! Internal message events are injected directly on the test-only shard so the
//! test covers the Push/Gateway half of the pipeline in isolation. Since task
//! 3.7 the producers emit internal message events with schema version 2; the
//! test injects that current shape and the legacy v1 decoder is covered by the
//! push unit tests. The live `to_redis` path for online-only messages is
//! covered by task 3.4; Typing content acceptance is deliberately still task
//! 8.1/8.2, so this test injects the same `message.ephemeral` event shape that
//! the 3.4 worker emits.
//!
//! Required env files (order matters for the two conflicting keys):
//! `.env`, `nats-setup.local.env`, `collaboration.local.env`,
//! `message-push.local.env`, `realtime.local.env`.
//! `message-push.local.env` must win `SYNCWAVE_MESSAGE_REDIS_URL` (the
//! realtime-push Redis user) and `realtime.local.env` must win
//! `SYNCWAVE_IDENTITY_SERVICE_TOKEN` (the Gateway Identity caller).
//!
//! Run with:
//! `cargo test -p syncwave-realtime --features integration --test
//!  push_ephemeral_gateway_e2e --locked -- --test-threads=1 --nocapture`.

use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy},
};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::{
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

const TEST_SHARDS: u32 = 1_024;
const LIVE_SHARDS: u32 = 16;
const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const FRAME_TIMEOUT: Duration = Duration::from_secs(20);
const SETTLE_TIMEOUT: Duration = Duration::from_millis(750);
const CONSUMER_ACK_WAIT: Duration = Duration::from_secs(30);
const ID_NAMESPACE_INSTANCE: u16 = 6399;
const TEST_STREAM_TO_PUSH: &str = "SYNCWAVE_MESSAGE_TO_PUSH";
const TEST_MESSAGE_SCHEMA_VERSION: u32 = 2;

const GATEWAY_BIN: &str = env!("CARGO_BIN_EXE_realtime-gateway");

const REQUIRED_ENV: &[&str] = &[
    "SYNCWAVE_NATS_URL",
    "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
    "SYNCWAVE_NATS_SETUP_USER",
    "NATS_SETUP_PASSWORD",
    "SYNCWAVE_MESSAGE_NATS_USER",
    "SYNCWAVE_MESSAGE_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_PUSH_NATS_USER",
    "SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_REDIS_URL",
    "SYNCWAVE_COLLABORATION_INTERNAL_URL",
    "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
    "SYNCWAVE_IDENTITY_INTERNAL_URL",
    "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
    "SYNCWAVE_NATS_USER",
    "SYNCWAVE_NATS_PASSWORD",
    "SYNCWAVE_REDIS_URL",
    "SYNCWAVE_BUSINESS_REDIS_URL",
    "SYNCWAVE_REALTIME_NATS_USER",
    "SYNCWAVE_REALTIME_NATS_PASSWORD",
];

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required real test env {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn shard_for_room(room_id: SnowflakeId, shards: u32) -> u32 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in room_id.to_string().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % u64::from(shards.max(1))) as u32
}

fn push_owner_key(shard: u32) -> String {
    format!("syncwave:message:owner:push:{shard}")
}

fn push_consumer(shard: u32) -> String {
    format!("message-push-{shard}")
}

fn push_subject(shard: u32) -> String {
    format!("events.message.to_push.{shard}")
}

fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind an ephemeral test port");
    let port = listener.local_addr().expect("test port address").port();
    drop(listener);
    port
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

fn identity_url(base: &str, path: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), path)
}

struct TestUser {
    id: SnowflakeId,
    tokens: [String; 2],
}

async fn create_user(client: &reqwest::Client, identity_base: &str, prefix: &str) -> TestUser {
    let username = unique(prefix);
    let register = http_json(
        client,
        reqwest::Method::POST,
        identity_url(identity_base, "/v1/auth/register"),
        None,
        Some(json!({"username": username, "password": PASSWORD})),
        "register",
        StatusCode::CREATED,
    )
    .await;
    let _ = register;

    let mut tokens = Vec::new();
    let mut users = Vec::new();
    for session in 1..=2 {
        let login = http_json(
            client,
            reqwest::Method::POST,
            identity_url(identity_base, "/v1/auth/login"),
            None,
            Some(json!({
                "username": username,
                "password": PASSWORD,
                "device": {
                    "name": format!("push-e2e-{prefix}-{session}"),
                    "platform": "test",
                }
            })),
            "login",
            StatusCode::OK,
        )
        .await;
        let user_id = login["user"]["id"]
            .as_str()
            .expect("login user id string")
            .parse::<SnowflakeId>()
            .expect("login user snowflake id");
        let token = login["access_token"]
            .as_str()
            .expect("login access token")
            .to_string();
        users.push(user_id);
        tokens.push(token);
    }
    assert_eq!(users[0], users[1], "two sessions must be the same user");
    TestUser {
        id: users[0],
        tokens: [tokens.remove(0), tokens.remove(0)],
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
    member: SnowflakeId,
) -> SnowflakeId {
    let group = http_json(
        client,
        reqwest::Method::POST,
        identity_url(collab_base, "/v1/rooms"),
        Some(token),
        Some(json!({
            "type": "group",
            "name": name,
            "member_ids": [member.to_string()],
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

async fn create_user_and_room_for_test_shard(
    client: &reqwest::Client,
    identity_base: &str,
    collab_base: &str,
) -> (TestUser, TestUser, TestUser, SnowflakeId) {
    let sender = create_user(client, identity_base, "pusha").await;
    let receiver = create_user(client, identity_base, "pushb").await;
    let outsider = create_user(client, identity_base, "pushd").await;

    // Group creation requires the initial member to be a friend. The outsider
    // is deliberately not a member and is never made a friend of the group.
    make_friends(
        client,
        collab_base,
        &sender.tokens[0],
        &receiver.tokens[0],
        receiver.id,
    )
    .await;

    let mut room = None;
    for _ in 0..32 {
        let candidate = create_group(
            client,
            collab_base,
            &sender.tokens[0],
            &unique("push-e2e-"),
            receiver.id,
        )
        .await;
        if shard_for_room(candidate, TEST_SHARDS) >= LIVE_SHARDS {
            room = Some(candidate);
            break;
        }
    }
    let room = room.expect("could not create a room mapped to an unused test shard");
    (sender, receiver, outsider, room)
}

async fn fetch_membership_snapshot(
    client: &reqwest::Client,
    collab_base: &str,
    room_id: SnowflakeId,
) -> Value {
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
    assert_eq!(
        snapshot["room_id"].as_str(),
        Some(room_id.to_string().as_str())
    );
    let status = snapshot["status"].as_str().expect("snapshot status");
    assert!(
        status == "active" || status == "disbanded",
        "unexpected snapshot status {status}"
    );
    assert!(
        snapshot["profile_version"].as_i64().unwrap_or(0) > 0,
        "snapshot must carry a positive profile_version"
    );
    let members = snapshot["members"]
        .as_array()
        .expect("snapshot members array");
    for member in members {
        assert!(
            member["membership_epoch"].as_i64().unwrap_or(0) > 0,
            "snapshot member must carry a positive membership_epoch"
        );
    }
    snapshot
}

fn snapshot_member(snapshot: &Value, user_id: SnowflakeId) -> Option<&Value> {
    let expected = user_id.to_string();
    snapshot["members"]
        .as_array()?
        .iter()
        .find(|member| member["user_id"].as_str() == Some(expected.as_str()))
}

fn snapshot_next_seq(snapshot: &Value) -> i64 {
    snapshot["members"]
        .as_array()
        .expect("snapshot members array")
        .iter()
        .map(|member| member["join_seq"].as_i64().unwrap_or(0))
        .max()
        .unwrap_or(0)
        + 1
}

async fn membership_snapshot(
    client: &reqwest::Client,
    collab_base: &str,
    room_id: SnowflakeId,
    required_members: &[SnowflakeId],
    excluded_members: &[SnowflakeId],
) -> (i64, i64, i64) {
    let snapshot = fetch_membership_snapshot(client, collab_base, room_id).await;
    assert_eq!(
        snapshot["status"].as_str(),
        Some("active"),
        "initial test room must be active"
    );
    let acl_version = snapshot["acl_version"]
        .as_i64()
        .expect("snapshot acl_version");
    let profile_version = snapshot["profile_version"]
        .as_i64()
        .expect("snapshot profile_version");
    let members = snapshot["members"]
        .as_array()
        .expect("snapshot members array");
    assert!(!members.is_empty(), "the test room must have members");
    let member_ids: Vec<SnowflakeId> = members
        .iter()
        .map(|member| {
            member["user_id"]
                .as_str()
                .expect("snapshot member user id")
                .parse::<SnowflakeId>()
                .expect("snapshot member snowflake id")
        })
        .collect();
    for required_member in required_members {
        assert!(
            member_ids.contains(required_member),
            "membership snapshot must contain expected member {required_member}"
        );
    }
    for excluded_member in excluded_members {
        assert!(
            !member_ids.contains(excluded_member),
            "membership snapshot must exclude non-member {excluded_member}"
        );
    }
    let mut max_join_seq = 0;
    for member in members {
        max_join_seq = max_join_seq.max(member["join_seq"].as_i64().unwrap_or(0));
    }
    (acl_version, profile_version, max_join_seq + 1)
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
    let ticket = issued["ticket"]
        .as_str()
        .expect("ws ticket must be a string")
        .to_string();
    assert!(ticket.starts_with("wst2."), "ticket prefix must stay wst2");
    ticket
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
            // The shared env-file set also carries Collaboration's Postgres DSN;
            // Realtime is configured to reject a business database env.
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

    fn stop(&mut self) {
        if !self.stopped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.stopped = true;
        }
    }
}

impl Drop for GatewayProcess {
    fn drop(&mut self) {
        self.stop();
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
    let wrapped = resolve_ws_url(label, port, ticket);
    let mut request = wrapped
        .as_str()
        .into_client_request()
        .unwrap_or_else(|_| panic!("build websocket request {label} failed"));
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static("syncwave.ws.v5"),
    );
    let connect = tokio::time::timeout(Duration::from_secs(10), connect_async(request)).await;
    let (ws, response) = match connect {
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
        Some("syncwave.ws.v5"),
        "Gateway must negotiate syncwave.ws.v5 for {label}"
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

fn resolve_ws_url(label: &str, port: u16, ticket: &str) -> Url {
    let base = format!("ws://127.0.0.1:{port}/ws");
    let mut url =
        Url::parse(&base).unwrap_or_else(|_| panic!("build websocket url {label} failed"));
    url.query_pairs_mut().append_pair("ticket", ticket);
    url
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

fn has_frame(client: &WsClient, event_type: &str, message_id: &str) -> bool {
    let frames = client.frames.lock().expect("websocket frame mutex");
    frames.iter().any(|frame| {
        frame["type"].as_str() == Some(event_type)
            && frame["data"]["message_id"].as_str() == Some(message_id)
    })
}

fn sorted_keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("frame data object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

fn history_metadata() -> Value {
    json!({
        "sender_platform": "test",
        "options": {
            "is_not_notification": true,
            "is_send_msg": true,
            "is_history": true,
            "is_persistent": true,
            "is_offline_push": true,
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
        "offline_push_info": null,
        "client_format_version": 1,
    })
}

fn ephemeral_metadata() -> Value {
    json!({
        "sender_platform": "test",
        "options": {
            "is_not_notification": true,
            "is_send_msg": true,
            "is_history": false,
            "is_persistent": false,
            "is_offline_push": false,
            "is_unread_count": false,
            "is_conversation_update": false,
            "is_sender_sync": false,
            "is_not_private": true,
            "is_sender_conversation_update": false,
            "is_reaction_from_cache": true,
        },
        "at_user_id_list": [],
        "at_all": false,
        "attached_info": "",
        "ex": "",
        "offline_push_info": null,
        "client_format_version": 1,
    })
}

async fn connect_user(user_env: &str, password_env: &str) -> async_nats::Client {
    let user = required(user_env);
    let password = required(password_env);
    async_nats::ConnectOptions::new()
        .user_and_password(user, password)
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&required("SYNCWAVE_NATS_URL"))
        .await
        .unwrap_or_else(|_| panic!("real NATS user {user_env} did not connect"))
}

async fn create_push_consumer(setup_js: &jetstream::Context, shard: u32) {
    let stream = setup_js
        .get_stream(TEST_STREAM_TO_PUSH)
        .await
        .expect("SYNCWAVE_MESSAGE_TO_PUSH stream missing");
    let name = push_consumer(shard);
    let _ = stream.delete_consumer(&name).await;
    let config = pull::Config {
        durable_name: Some(name.clone()),
        ack_policy: AckPolicy::Explicit,
        ack_wait: CONSUMER_ACK_WAIT,
        max_ack_pending: 1,
        max_deliver: -1,
        deliver_policy: DeliverPolicy::All,
        filter_subject: push_subject(shard),
        ..Default::default()
    };
    stream
        .get_or_create_consumer(&name, config)
        .await
        .unwrap_or_else(|_| panic!("create test push consumer {name} failed"));
}

async fn delete_push_consumer(setup_js: &jetstream::Context, shard: u32) {
    let stream = setup_js
        .get_stream(TEST_STREAM_TO_PUSH)
        .await
        .expect("SYNCWAVE_MESSAGE_TO_PUSH stream missing");
    let name = push_consumer(shard);
    let _ = stream.delete_consumer(&name).await;
    assert!(
        stream.consumer_info(&name).await.is_err(),
        "test push consumer {name} was left behind"
    );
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
            panic!("push worker exited before acquiring test shard ownership");
        }
        if Instant::now() >= deadline {
            panic!("push worker did not acquire test shard ownership");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn publish_event(
    api_js: &jetstream::Context,
    shard: u32,
    message_id: SnowflakeId,
    envelope: &Value,
) {
    let subject = push_subject(shard);
    let payload = serde_json::to_vec(envelope).expect("serialize to_push event");
    let mut headers = async_nats::HeaderMap::new();
    headers.insert("Nats-Msg-Id", message_id.to_string());
    let ack = api_js
        .publish_with_headers(subject, headers, payload.into())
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
) -> Value {
    let now = Utc::now();
    json!({
        "schema_version": TEST_MESSAGE_SCHEMA_VERSION,
        "event_id": event_id.to_string(),
        "event_type": "message.created",
        "occurred_at": now,
        "trace_id": random_correlation_id(),
        "data": {
            "message_id": message_id.to_string(),
            "room_id": room_id.to_string(),
            "room_seq": room_seq,
            "sender_id": sender_id.to_string(),
            "client_msg_id": unique("e2e-p-"),
            "message_version": 1,
            "content_type": "text/plain",
            "content": "persistent push e2e",
            "created_at": now,
            "room_acl_version": acl_version,
            "metadata": history_metadata(),
            "request_hash": "00",
            "sender_membership_epoch": 1,
            "request_fingerprint_version": 2,
            "client_flags": {"is_online_only": false, "not_offline_push": false},
        },
    })
}

fn event_ephemeral(
    event_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    acl_version: i64,
    content_type: &str,
    content: &str,
) -> Value {
    let now = Utc::now();
    json!({
        "schema_version": TEST_MESSAGE_SCHEMA_VERSION,
        "event_id": event_id.to_string(),
        "event_type": "message.ephemeral",
        "occurred_at": now,
        "trace_id": random_correlation_id(),
        "data": {
            "message_id": message_id.to_string(),
            "room_id": room_id.to_string(),
            "sender_id": sender_id.to_string(),
            "client_msg_id": unique("e2e-e-"),
            "request_hash": "00",
            "sender_membership_epoch": 1,
            "request_fingerprint_version": 2,
            "client_flags": {"is_online_only": true, "not_offline_push": false},
            "content_type": content_type,
            "content": content,
            "created_at": now,
            "room_acl_version": acl_version,
            "metadata": ephemeral_metadata(),
        },
    })
}

fn assert_created_frame(
    frame: &Value,
    event_id: SnowflakeId,
    message_id: SnowflakeId,
    room_seq: i64,
    acl_version: i64,
) {
    assert_eq!(frame["type"].as_str(), Some("message.created"));
    assert_eq!(frame["version"].as_u64(), Some(5));
    assert_eq!(
        frame["event_id"].as_str(),
        Some(event_id.to_string().as_str())
    );
    assert_eq!(
        sorted_keys(&frame["data"]),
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
    assert_eq!(
        frame["data"]["message_id"].as_str(),
        Some(message_id.to_string().as_str())
    );
    assert_eq!(frame["data"]["room_seq"].as_i64(), Some(room_seq));
    assert_eq!(
        frame["data"]["room_acl_version"].as_i64(),
        Some(acl_version)
    );
    assert_eq!(frame["data"]["metadata"], history_metadata());
    assert!(frame["data"].get("change_cursor").is_none());
    assert!(frame["data"].get("request_hash").is_none());
    assert!(frame["data"].get("sender_membership_epoch").is_none());
}

fn assert_ephemeral_frame(
    frame: &Value,
    event_id: SnowflakeId,
    message_id: SnowflakeId,
    acl_version: i64,
    content_type: &str,
) {
    assert_eq!(frame["type"].as_str(), Some("message.ephemeral"));
    assert_eq!(frame["version"].as_u64(), Some(5));
    assert_eq!(
        frame["event_id"].as_str(),
        Some(event_id.to_string().as_str())
    );
    assert_eq!(
        sorted_keys(&frame["data"]),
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
            "ephemeral frame must not contain {forbidden}"
        );
    }
    assert_eq!(
        frame["data"]["message_id"].as_str(),
        Some(message_id.to_string().as_str())
    );
    assert_eq!(frame["data"]["content_type"].as_str(), Some(content_type));
    assert_eq!(
        frame["data"]["room_acl_version"].as_i64(),
        Some(acl_version)
    );
    assert_eq!(frame["data"]["metadata"], ephemeral_metadata());
    assert_eq!(
        frame["data"]["metadata"]["options"]["is_sender_sync"].as_bool(),
        Some(false)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_two_gateway_ephemeral_typing_online_only_and_membership_filter() {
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
    let setup_client = connect_user("SYNCWAVE_NATS_SETUP_USER", "NATS_SETUP_PASSWORD").await;
    let setup_js = jetstream::new(setup_client.clone());
    let api_client = connect_user(
        "SYNCWAVE_MESSAGE_NATS_USER",
        "SYNCWAVE_MESSAGE_NATS_PASSWORD",
    )
    .await;
    let api_js = jetstream::new(api_client);
    let redis_client = redis::Client::open(required("SYNCWAVE_MESSAGE_REDIS_URL"))
        .expect("real realtime-push Redis URL");
    let mut redis_conn = redis_client
        .get_multiplexed_async_connection()
        .await
        .expect("real realtime-push Redis connection");

    let (sender, receiver, outsider, room_id) =
        create_user_and_room_for_test_shard(&http, &identity_base, &collab_base).await;
    let shard = shard_for_room(room_id, TEST_SHARDS);
    assert!(
        shard >= LIVE_SHARDS,
        "test shard {shard} must not be consumed by the deployed {LIVE_SHARDS}-shard push workers"
    );
    let (acl_version, profile_version, room_seq) = membership_snapshot(
        &http,
        &collab_base,
        room_id,
        &[sender.id, receiver.id],
        &[outsider.id],
    )
    .await;
    assert!(acl_version > 0);
    assert!(profile_version > 0);
    assert!(room_seq > 0);
    let owner_key = push_owner_key(shard);
    let consumer_name = push_consumer(shard);
    create_push_consumer(&setup_js, shard).await;
    redis_del(&mut redis_conn, &owner_key).await;

    let gateway_port_a = free_port();
    let gateway_port_b = free_port();
    let node_a = "push-e2e-gateway-a";
    let node_b = "push-e2e-gateway-b";
    let mut gateway_a = GatewayProcess::spawn(node_a, "6101", gateway_port_a);
    let mut gateway_b = GatewayProcess::spawn(node_b, "6102", gateway_port_b);
    gateway_a.wait_ready(&health).await;
    gateway_b.wait_ready(&health).await;

    env::set_var("SYNCWAVE_MESSAGE_SHARDS", TEST_SHARDS.to_string());
    env::set_var("SYNCWAVE_MESSAGE_SHARD_START", shard.to_string());
    env::set_var("SYNCWAVE_MESSAGE_SHARD_END", (shard + 1).to_string());
    env::set_var("SYNCWAVE_MESSAGE_OWNER_TTL_MS", "5000");
    env::set_var("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS", "1000");
    env::set_var("SYNCWAVE_MEMBERSHIP_CACHE_MS", "100");
    let mut push_worker = tokio::spawn(async move {
        let result = syncwave_realtime::serve_push().await;
        if let Err(error) = &result {
            tracing::error!(code = "push_e2e_worker_failed", reason = error.0);
        }
        result
    });
    wait_for_owner(&mut redis_conn, &mut push_worker, &owner_key).await;

    let sender_a = open_ws(
        "sender@gw-a",
        gateway_port_a,
        &issue_ws_ticket(&http, &identity_base, &sender.tokens[0]).await,
        sender.id,
    )
    .await;
    let sender_b = open_ws(
        "sender@gw-b",
        gateway_port_b,
        &issue_ws_ticket(&http, &identity_base, &sender.tokens[1]).await,
        sender.id,
    )
    .await;
    let receiver_a = open_ws(
        "receiver@gw-a",
        gateway_port_a,
        &issue_ws_ticket(&http, &identity_base, &receiver.tokens[0]).await,
        receiver.id,
    )
    .await;
    let receiver_b = open_ws(
        "receiver@gw-b",
        gateway_port_b,
        &issue_ws_ticket(&http, &identity_base, &receiver.tokens[1]).await,
        receiver.id,
    )
    .await;
    let outsider_a = open_ws(
        "outsider@gw-a",
        gateway_port_a,
        &issue_ws_ticket(&http, &identity_base, &outsider.tokens[0]).await,
        outsider.id,
    )
    .await;
    let outsider_b = open_ws(
        "outsider@gw-b",
        gateway_port_b,
        &issue_ws_ticket(&http, &identity_base, &outsider.tokens[1]).await,
        outsider.id,
    )
    .await;

    let generator = IdGenerator::new(IdNamespace::Test, ID_NAMESPACE_INSTANCE)
        .expect("test snowflake generator");
    let created_event = generator.next().expect("created event id");
    let created_message = generator.next().expect("created message id");
    let online_event = generator.next().expect("online event id");
    let online_message = generator.next().expect("online message id");
    let typing_event = generator.next().expect("typing event id");
    let typing_message = generator.next().expect("typing message id");

    let created_envelope = event_created(
        created_event,
        created_message,
        room_id,
        sender.id,
        room_seq,
        acl_version,
    );
    let online_envelope = event_ephemeral(
        online_event,
        online_message,
        room_id,
        sender.id,
        acl_version,
        "custom",
        "{\"kind\":\"online\"}",
    );
    let typing_envelope = event_ephemeral(
        typing_event,
        typing_message,
        room_id,
        sender.id,
        acl_version,
        "typing",
        "{}",
    );

    publish_event(&api_js, shard, created_message, &created_envelope).await;
    publish_event(&api_js, shard, online_message, &online_envelope).await;
    publish_event(&api_js, shard, typing_message, &typing_envelope).await;

    let created_id = created_message.to_string();
    let online_id = online_message.to_string();
    let typing_id = typing_message.to_string();
    for client in [&sender_a, &sender_b, &receiver_a, &receiver_b] {
        let frame = wait_for_frame(client, "message.created", |frame| {
            frame["type"].as_str() == Some("message.created")
                && frame["data"]["message_id"].as_str() == Some(created_id.as_str())
        })
        .await;
        assert_created_frame(
            &frame,
            created_event,
            created_message,
            room_seq,
            acl_version,
        );
    }

    for client in [&receiver_a, &receiver_b] {
        let online = wait_for_frame(client, "message.ephemeral(custom)", |frame| {
            frame["type"].as_str() == Some("message.ephemeral")
                && frame["data"]["message_id"].as_str() == Some(online_id.as_str())
        })
        .await;
        assert_ephemeral_frame(&online, online_event, online_message, acl_version, "custom");
        let typing = wait_for_frame(client, "message.ephemeral(typing)", |frame| {
            frame["type"].as_str() == Some("message.ephemeral")
                && frame["data"]["message_id"].as_str() == Some(typing_id.as_str())
        })
        .await;
        assert_ephemeral_frame(&typing, typing_event, typing_message, acl_version, "typing");
    }

    tokio::time::sleep(SETTLE_TIMEOUT).await;
    for (client, label) in [(&sender_a, "sender@gw-a"), (&sender_b, "sender@gw-b")] {
        assert!(
            !has_frame(client, "message.ephemeral", &online_id),
            "sender_sync=false must not deliver online-only event to {label}"
        );
        assert!(
            !has_frame(client, "message.ephemeral", &typing_id),
            "sender_sync=false must not deliver typing event to {label}"
        );
    }
    for (client, label) in [
        (&outsider_a, "outsider@gw-a"),
        (&outsider_b, "outsider@gw-b"),
    ] {
        for (event_type, message_id) in [
            ("message.created", &created_id),
            ("message.ephemeral", &online_id),
            ("message.ephemeral", &typing_id),
        ] {
            assert!(
                !has_frame(client, event_type, message_id),
                "non-member {label} must not receive {event_type}"
            );
        }
    }

    // Task 6.8: profile_version is independent from acl_version, and Push must
    // fail closed across removal, rejoin and disband while two gateways and
    // old websocket connections remain live.
    let current_snapshot = fetch_membership_snapshot(&http, &collab_base, room_id).await;
    let profile_before = current_snapshot["profile_version"]
        .as_i64()
        .expect("profile version before update");
    let acl_before_profile = current_snapshot["acl_version"]
        .as_i64()
        .expect("acl version before profile update");
    assert_eq!(acl_before_profile, acl_version);

    let profile_updated = http_json(
        &http,
        reqwest::Method::PATCH,
        identity_url(&collab_base, &format!("/v1/rooms/{room_id}")),
        Some(&sender.tokens[0]),
        Some(json!({
            "expected_profile_version": profile_before,
            "name": unique("push-e2e-profile-"),
        })),
        "group profile update",
        StatusCode::OK,
    )
    .await;
    assert_eq!(profile_updated["profile_version"], profile_before + 1);
    assert_eq!(profile_updated["acl_version"], acl_version);
    let after_profile = fetch_membership_snapshot(&http, &collab_base, room_id).await;
    assert_eq!(after_profile["status"], "active");
    assert_eq!(after_profile["profile_version"], profile_before + 1);
    assert_eq!(after_profile["acl_version"], acl_version);

    // Remove the receiver; its old connections stay open and must no longer
    // receive a created message carrying the new ACL version.
    http_json(
        &http,
        reqwest::Method::DELETE,
        identity_url(
            &collab_base,
            &format!(
                "/v1/rooms/{room_id}/members/{}?expected_epoch=1",
                receiver.id
            ),
        ),
        Some(&sender.tokens[0]),
        None,
        "remove receiver",
        StatusCode::NO_CONTENT,
    )
    .await;
    let after_remove = fetch_membership_snapshot(&http, &collab_base, room_id).await;
    assert_eq!(after_remove["status"], "active");
    assert_eq!(after_remove["profile_version"], profile_before + 1);
    assert!(snapshot_member(&after_remove, sender.id).is_some());
    assert!(snapshot_member(&after_remove, receiver.id).is_none());
    let removed_acl = after_remove["acl_version"]
        .as_i64()
        .expect("acl version after removal");
    assert!(removed_acl > acl_version);
    let removed_seq = snapshot_next_seq(&after_remove);
    let removed_event = generator.next().expect("removed event id");
    let removed_message = generator.next().expect("removed message id");
    let removed_envelope = event_created(
        removed_event,
        removed_message,
        room_id,
        sender.id,
        removed_seq,
        removed_acl,
    );
    publish_event(&api_js, shard, removed_message, &removed_envelope).await;
    let removed_message_id = removed_message.to_string();
    for client in [&sender_a, &sender_b] {
        wait_for_frame(client, "message.created(after removal)", |frame| {
            frame["type"].as_str() == Some("message.created")
                && frame["data"]["message_id"].as_str() == Some(removed_message_id.as_str())
        })
        .await;
    }
    tokio::time::sleep(SETTLE_TIMEOUT).await;
    for (client, label) in [
        (&receiver_a, "receiver@gw-a"),
        (&receiver_b, "receiver@gw-b"),
    ] {
        assert!(
            !has_frame(client, "message.created", &removed_message_id),
            "removed member {label} received a message after removal"
        );
    }

    // Rejoining creates a new epoch and a new ACL; the old device connection
    // can receive only events after the current snapshot is refreshed.
    let readded = http_json(
        &http,
        reqwest::Method::POST,
        identity_url(&collab_base, &format!("/v1/rooms/{room_id}/members")),
        Some(&sender.tokens[0]),
        Some(json!({"user_id": receiver.id.to_string()})),
        "reinvite receiver",
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(readded["user_id"], receiver.id.to_string());
    let after_rejoin = fetch_membership_snapshot(&http, &collab_base, room_id).await;
    assert_eq!(after_rejoin["status"], "active");
    assert_eq!(after_rejoin["profile_version"], profile_before + 1);
    let rejoined_member = snapshot_member(&after_rejoin, receiver.id)
        .expect("rejoined member must be in the active snapshot");
    assert!(
        rejoined_member["membership_epoch"].as_i64().unwrap_or(0) > 1,
        "rejoin must create a new membership epoch"
    );
    let rejoined_acl = after_rejoin["acl_version"]
        .as_i64()
        .expect("acl version after rejoin");
    assert!(rejoined_acl > removed_acl);
    let rejoined_seq = snapshot_next_seq(&after_rejoin);
    let rejoined_event = generator.next().expect("rejoined event id");
    let rejoined_message = generator.next().expect("rejoined message id");
    let rejoined_envelope = event_created(
        rejoined_event,
        rejoined_message,
        room_id,
        sender.id,
        rejoined_seq,
        rejoined_acl,
    );
    publish_event(&api_js, shard, rejoined_message, &rejoined_envelope).await;
    let rejoined_message_id = rejoined_message.to_string();
    for client in [&receiver_a, &receiver_b] {
        wait_for_frame(client, "message.created(after rejoin)", |frame| {
            frame["type"].as_str() == Some("message.created")
                && frame["data"]["message_id"].as_str() == Some(rejoined_message_id.as_str())
        })
        .await;
    }

    // Disband is terminal: the current snapshot has no members and no frame is
    // delivered to any still-connected former member.
    http_json(
        &http,
        reqwest::Method::DELETE,
        identity_url(
            &collab_base,
            &format!("/v1/rooms/{room_id}?expected_acl_version={rejoined_acl}"),
        ),
        Some(&sender.tokens[0]),
        None,
        "disband group",
        StatusCode::NO_CONTENT,
    )
    .await;
    let after_disband = fetch_membership_snapshot(&http, &collab_base, room_id).await;
    assert_eq!(after_disband["status"], "disbanded");
    assert_eq!(after_disband["profile_version"], profile_before + 1);
    assert!(after_disband["members"].as_array().unwrap().is_empty());
    let disbanded_acl = after_disband["acl_version"]
        .as_i64()
        .expect("acl version after disband");
    assert!(disbanded_acl > rejoined_acl);
    let disbanded_event = generator.next().expect("disbanded event id");
    let disbanded_message = generator.next().expect("disbanded message id");
    let disbanded_envelope = event_created(
        disbanded_event,
        disbanded_message,
        room_id,
        sender.id,
        1,
        disbanded_acl,
    );
    publish_event(&api_js, shard, disbanded_message, &disbanded_envelope).await;
    let disbanded_message_id = disbanded_message.to_string();
    tokio::time::sleep(SETTLE_TIMEOUT).await;
    for (client, label) in [
        (&sender_a, "sender@gw-a"),
        (&sender_b, "sender@gw-b"),
        (&receiver_a, "receiver@gw-a"),
        (&receiver_b, "receiver@gw-b"),
    ] {
        assert!(
            !has_frame(client, "message.created", &disbanded_message_id),
            "disbanded room must not deliver to {label}"
        );
    }
    assert!(
        !push_worker.is_finished(),
        "push worker must remain alive after fail-closed disband handling"
    );

    println!(
        "task 3.5/6.8 real E2E passed: room={room_id} shard={shard} nodes={node_a}(:{gateway_port_a}),{node_b}(:{gateway_port_b}) consumer={consumer_name}"
    );

    drop(sender_a);
    drop(sender_b);
    drop(receiver_a);
    drop(receiver_b);
    drop(outsider_a);
    drop(outsider_b);
    tokio::time::sleep(Duration::from_millis(200)).await;
    push_worker.abort();
    let _ = push_worker.await;
    redis_del(&mut redis_conn, &owner_key).await;
    assert!(
        redis_get(&mut redis_conn, &owner_key).await.is_none(),
        "test push owner key was left behind"
    );
    delete_push_consumer(&setup_js, shard).await;
    gateway_a.stop();
    gateway_b.stop();
    setup_client.flush().await.expect("flush setup NATS client");
}
