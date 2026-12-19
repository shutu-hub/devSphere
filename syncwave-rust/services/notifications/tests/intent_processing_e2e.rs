#![cfg(feature = "integration")]

//! Real task-9.5 coverage for Notifications offline-intent consumption.
//!
//! The test runs the production notifications-worker worker loop against real
//! PostgreSQL, Redis, NATS JetStream, Identity, Collaboration and a real
//! Realtime Gateway. It starts real collaboration-msgtransfer/msgpersist and
//! collaboration-msgtransfer processes for accepted-but-pending messages, and
//! exercises real permission revocation, token invalidation, pending windows,
//! duplicate intents, malformed intent DLQ and the three internal precheck
//! contracts.
//! This precheck-focused regression deliberately sets a long provider-task
//! dispatch interval so eligible tasks remain pending for state assertions;
//! task 9.8's task_delivery_e2e covers provider dispatch and retries.

use async_nats::{jetstream, HeaderMap};
use chrono::{DateTime, SecondsFormat, Utc};
use futures_util::{SinkExt, StreamExt};
use redis::aio::MultiplexedConnection;
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tokio::{sync::mpsc, task::JoinHandle, time::sleep};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        client::IntoClientRequest, http::HeaderValue, Error as WsError, Message as WsMessage,
    },
};
use url::Url;

const PASSWORD: &str = "correct horse battery";
const SECRET_BODY: &str = "task-9-5-secret-message-content-must-not-enter-dlq";
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const FRAME_TIMEOUT: Duration = Duration::from_secs(20);
const TEST_SHARDS: u32 = 16;
const TEST_ID_INSTANCE: u16 = 6501;
const LONG_WINDOW_MS: u64 = 120_000;
const SHORT_WINDOW_MS: u64 = 3_000;
const SWEEP_INTERVAL_MS: u64 = 250;
const HTTP_TIMEOUT_MS: u64 = 5_000;
const OWNER_TTL_MS: u64 = 9_000;
const OWNER_HEARTBEAT_MS: u64 = 3_000;
const LONG_INSTANCE: u16 = 6400;
const LONG_RESTART_INSTANCE: u16 = 6401;
const DEPENDENCY_INSTANCE: u16 = 6402;
const TIMEOUT_INSTANCE: u16 = 6403;
const STREAM_INTENTS: &str = "SYNCWAVE_NOTIFICATION_INTENTS";
const STREAM_DLQ: &str = "SYNCWAVE_NOTIFICATION_DLQ";
const INVALID_INTENT_CODE: &str = "notification_intent_invalid";
const PERMISSION_CODE: &str = "permission_recheck_failed";
const TOKEN_INVALID_CODE: &str = "push_token_invalid";
const FOREGROUND_SKIP_CODE: &str = "foreground_online";
const TIMEOUT_CODE: &str = "provider_precheck_timeout";

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required task-9.5 env {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn snowflake(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake id")
}

fn shard_for_room(room_id: SnowflakeId, shards: u32) -> u32 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in room_id.to_string().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % u64::from(shards.max(1))) as u32
}

fn intent_subject(shard: u32) -> String {
    format!("events.notification.intent.{shard}")
}

fn owner_key(shard: u32) -> String {
    format!("syncwave:notification:owner:{shard}")
}

async fn http_json(
    client: &Client,
    method: Method,
    url: String,
    token: Option<&str>,
    body: Option<Value>,
    label: &str,
    expected: StatusCode,
) -> Value {
    let (status, value) = request_json(client, method, url, token, body).await;
    if status != expected {
        let code = value
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("-");
        panic!("{label} failed with status {status} (code {code}): {value}");
    }
    value
}

async fn request_json(
    client: &Client,
    method: Method,
    url: String,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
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
        .unwrap_or_else(|error| panic!("request {url} failed: {error}"));
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .unwrap_or_else(|error| panic!("read response from {url} failed: {error}"));
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

async fn wait_health_ready(client: &Client, base: &str) {
    let url = format!("{}/health/ready", base.trim_end_matches('/'));
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        if let Ok(response) = client.get(&url).send().await {
            if response.status().is_success() {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("real service {base} did not become ready within {READY_TIMEOUT:?}");
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn connect_postgres(url: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(5))
        .connect(url)
        .await
        .expect("real PostgreSQL connection")
}

async fn connect_redis(url: &str) -> MultiplexedConnection {
    redis::Client::open(url)
        .expect("valid Redis URL")
        .get_multiplexed_async_connection()
        .await
        .expect("real Redis connection")
}

async fn connect_nats(user: &str, password: &str) -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password(user.to_string(), password.to_string())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&required("SYNCWAVE_TEST_NATS_URL"))
        .await
        .unwrap_or_else(|_| panic!("real NATS user {user} did not connect"))
}

#[derive(Clone)]
struct PlatformSession {
    access_token: String,
    session_id: SnowflakeId,
    device_id: SnowflakeId,
    platform: String,
}

#[derive(Clone)]
struct TestUser {
    id: SnowflakeId,
    sessions: BTreeMap<String, PlatformSession>,
}

impl TestUser {
    fn token(&self, platform: &str) -> &str {
        &self
            .sessions
            .get(platform)
            .unwrap_or_else(|| panic!("missing session for platform {platform}"))
            .access_token
    }

    fn session(&self, platform: &str) -> &PlatformSession {
        self.sessions
            .get(platform)
            .unwrap_or_else(|| panic!("missing session for platform {platform}"))
    }
}

async fn create_user(client: &Client, identity_base: &str, platforms: &[&str]) -> TestUser {
    let username = unique("nt_");
    let registered = http_json(
        client,
        Method::POST,
        format!("{}/v1/auth/register", identity_base.trim_end_matches('/')),
        None,
        Some(json!({"username": username, "password": PASSWORD})),
        "register real user",
        StatusCode::CREATED,
    )
    .await;
    let id = snowflake(&registered["user"]["id"]);
    let mut sessions = BTreeMap::new();
    for (index, platform) in platforms.iter().enumerate() {
        let login = http_json(
            client,
            Method::POST,
            format!("{}/v1/auth/login", identity_base.trim_end_matches('/')),
            None,
            Some(json!({
                "username": username,
                "password": PASSWORD,
                "device": {
                    "name": format!("task95-{platform}-{index}-{}", &random_correlation_id()[..8]),
                    "platform": platform
                }
            })),
            "login real user",
            StatusCode::OK,
        )
        .await;
        assert_eq!(snowflake(&login["user"]["id"]), id);
        let access_token = login["access_token"]
            .as_str()
            .expect("login access_token")
            .to_string();
        let list = http_json(
            client,
            Method::GET,
            format!("{}/v1/auth/sessions", identity_base.trim_end_matches('/')),
            Some(&access_token),
            None,
            "list real sessions",
            StatusCode::OK,
        )
        .await;
        let current_session_id = snowflake(&list["current_session_id"]);
        let entries = list["sessions"]
            .as_array()
            .expect("real session list array");
        let entry = entries
            .iter()
            .find(|entry| {
                entry["is_current"].as_bool() == Some(true)
                    || snowflake(&entry["session_id"]) == current_session_id
            })
            .expect("current real session entry");
        let session_platform = entry["platform"]
            .as_str()
            .expect("session platform")
            .to_string();
        assert_eq!(session_platform, *platform);
        sessions.insert(
            (*platform).to_string(),
            PlatformSession {
                access_token,
                session_id: current_session_id,
                device_id: snowflake(&entry["device_id"]),
                platform: session_platform,
            },
        );
    }
    TestUser { id, sessions }
}

async fn make_friends(
    client: &Client,
    collab_base: &str,
    requester_token: &str,
    target_token: &str,
    target_id: SnowflakeId,
) {
    let request = http_json(
        client,
        Method::POST,
        format!("{}/v1/contacts/requests", collab_base.trim_end_matches('/')),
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
        Method::POST,
        format!(
            "{}/v1/contacts/requests/{request_id}/accept",
            collab_base.trim_end_matches('/')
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
    client: &Client,
    collab_base: &str,
    token: &str,
    name: &str,
    member_ids: &[SnowflakeId],
) -> SnowflakeId {
    let response = http_json(
        client,
        Method::POST,
        format!("{}/v1/rooms", collab_base.trim_end_matches('/')),
        Some(token),
        Some(json!({
            "type": "group",
            "name": name,
            "member_ids": member_ids.iter().map(|id| id.to_string()).collect::<Vec<_>>()
        })),
        "create real group",
        StatusCode::CREATED,
    )
    .await;
    snowflake(&response["id"])
}

async fn create_direct(
    client: &Client,
    collab_base: &str,
    token: &str,
    peer_id: SnowflakeId,
) -> SnowflakeId {
    let response = http_json(
        client,
        Method::POST,
        format!("{}/v1/rooms", collab_base.trim_end_matches('/')),
        Some(token),
        Some(json!({
            "type": "direct",
            "member_ids": [peer_id.to_string()]
        })),
        "create real direct room",
        StatusCode::CREATED,
    )
    .await;
    snowflake(&response["id"])
}

async fn insert_push_token(
    db: &PgPool,
    ids: &IdGenerator,
    user: &TestUser,
    platform: &str,
) -> SnowflakeId {
    let session = user.session(platform);
    let token_id = ids.next().expect("test token id");
    let token = format!("task95-fcm-token-{}", token_id.get());
    let mut token_hash = [0x5au8; 32];
    token_hash[..8].copy_from_slice(&token_id.get().to_be_bytes());
    sqlx::query(
        "INSERT INTO push_tokens \
             (token_id, user_id, device_id, session_id, platform, provider, token, token_hash, state) \
         VALUES ($1, $2, $3, $4, $5, 'fcm', $6, $7, 'active')",
    )
    .bind(token_id)
    .bind(user.id)
    .bind(session.device_id)
    .bind(session.session_id)
    .bind(platform)
    .bind(token)
    .bind(token_hash.to_vec())
    .execute(db)
    .await
    .expect("insert real push token fixture");
    token_id
}

async fn wait_prepare_seq(
    redis: &mut MultiplexedConnection,
    message_id: SnowflakeId,
    transfer: &mut ManagedChild,
) -> i64 {
    let key = format!("syncwave:message:prepare:{message_id}");
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        transfer.assert_running();
        let raw: Option<String> = redis::cmd("GET")
            .arg(&key)
            .query_async(redis)
            .await
            .expect("read real message prepare key");
        if let Some(raw) = raw {
            let value: Value =
                serde_json::from_str(&raw).expect("message prepare key must be JSON");
            if let Some(room_seq) = value["room_seq"].as_i64() {
                return room_seq;
            }
        }
        if Instant::now() >= deadline {
            panic!("message {message_id} did not receive a real room_seq within {WAIT_TIMEOUT:?}");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

#[derive(sqlx::FromRow)]
struct MessageRow {
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
}

async fn wait_message_row(
    db: &PgPool,
    message_id: SnowflakeId,
    persist: &mut ManagedChild,
) -> MessageRow {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        persist.assert_running();
        let row: Option<MessageRow> =
            sqlx::query_as("SELECT room_id, room_seq, sender_id FROM messages WHERE id = $1")
                .bind(message_id)
                .fetch_optional(db)
                .await
                .expect("read real persisted message");
        if let Some(row) = row {
            return row;
        }
        if Instant::now() >= deadline {
            panic!("message {message_id} was not persisted within {WAIT_TIMEOUT:?}");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn send_accepted(
    client: &Client,
    collab_base: &str,
    token: &str,
    room_id: SnowflakeId,
) -> SnowflakeId {
    let response = http_json(
        client,
        Method::POST,
        format!(
            "{}/v1/rooms/{room_id}/messages",
            collab_base.trim_end_matches('/')
        ),
        Some(token),
        Some(json!({
            "client_msg_id": unique("cm-"),
            "content_type": "text/plain",
            "content": SECRET_BODY
        })),
        "send real message",
        StatusCode::OK,
    )
    .await;
    snowflake(&response["message_id"])
}

async fn send_persisted_message(
    client: &Client,
    collab_base: &str,
    token: &str,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    collab_db: &PgPool,
    persist: &mut ManagedChild,
) -> (SnowflakeId, i64) {
    let message_id = send_accepted(client, collab_base, token, room_id).await;
    let row = wait_message_row(collab_db, message_id, persist).await;
    assert_eq!(row.room_id, room_id);
    assert_eq!(row.sender_id, sender_id);
    (message_id, row.room_seq)
}

async fn room_acl_version(collab_db: &PgPool, room_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(collab_db)
        .await
        .expect("read current room acl_version")
}

struct IntentSpec<'a> {
    intent_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    target_user_id: SnowflakeId,
    target_platforms: &'a [&'a str],
    room_acl_version: i64,
}

async fn publish_intent(
    js: &jetstream::Context,
    spec: &IntentSpec<'_>,
    header_id: &str,
) -> SnowflakeId {
    let payload = json!({
        "version": 1,
        "event_type": "notification.offline_push",
        "intent_id": spec.intent_id.to_string(),
        "created_at": Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        "data": {
            "message_id": spec.message_id.to_string(),
            "room_id": spec.room_id.to_string(),
            "room_seq": spec.room_seq,
            "sender_id": spec.sender_id.to_string(),
            "target_user_id": spec.target_user_id.to_string(),
            "target_platforms": spec.target_platforms,
            "room_acl_version": spec.room_acl_version,
            "offline_push": {
                "title": "Task 9.5 title",
                "desc": "Task 9.5 desc",
                "ex": "{\"test\":true}",
                "ios_push_sound": "default"
            }
        }
    });
    let shard = shard_for_room(spec.room_id, TEST_SHARDS);
    publish_raw(js, &intent_subject(shard), payload, header_id).await;
    spec.intent_id
}

async fn publish_raw(js: &jetstream::Context, subject: &str, payload: Value, header_id: &str) {
    let bytes = serde_json::to_vec(&payload).expect("serialize test intent");
    let mut headers = HeaderMap::new();
    headers.insert("Nats-Msg-Id", header_id.to_string());
    let publish = js
        .publish_with_headers(subject.to_string(), headers, bytes.into())
        .await
        .unwrap_or_else(|error| panic!("publish test intent to {subject} failed: {error}"));
    publish
        .await
        .unwrap_or_else(|error| panic!("await test intent publish failed: {error}"));
}

fn target_ref(user: &TestUser, platform: &str) -> TargetRef {
    let session = user.session(platform);
    TargetRef {
        user_id: user.id,
        device_id: session.device_id,
        session_id: session.session_id,
        platform: session.platform.clone(),
    }
}

#[derive(Clone, Debug)]
struct TargetRef {
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    session_id: SnowflakeId,
    platform: String,
}

impl TargetRef {
    fn value(&self) -> Value {
        json!({
            "user_id": self.user_id.to_string(),
            "device_id": self.device_id.to_string(),
            "session_id": self.session_id.to_string(),
            "platform": self.platform
        })
    }
}

async fn request_notification_targets(
    client: &Client,
    realtime_base: &str,
    token: Option<&str>,
    targets: &[TargetRef],
) -> (StatusCode, Value) {
    request_json(
        client,
        Method::POST,
        format!(
            "{}/internal/v1/presence/notification-targets",
            realtime_base.trim_end_matches('/')
        ),
        token,
        Some(json!({
            "targets": targets.iter().map(TargetRef::value).collect::<Vec<_>>()
        })),
    )
    .await
}

async fn notification_target_state(
    client: &Client,
    realtime_base: &str,
    target: &TargetRef,
) -> (bool, bool) {
    let token = required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_TOKEN");
    let (status, body) = request_notification_targets(
        client,
        realtime_base,
        Some(&token),
        std::slice::from_ref(target),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["targets"].as_array().expect("target results");
    assert_eq!(items.len(), 1);
    let item = &items[0];
    let keys: BTreeSet<&str> = item
        .as_object()
        .expect("target result object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "device_id",
            "foreground",
            "online",
            "platform",
            "session_id",
            "user_id"
        ]),
        "target response must not expose connection ids or other devices"
    );
    assert_eq!(snowflake(&item["user_id"]), target.user_id);
    assert_eq!(snowflake(&item["device_id"]), target.device_id);
    assert_eq!(snowflake(&item["session_id"]), target.session_id);
    assert_eq!(item["platform"].as_str(), Some(target.platform.as_str()));
    assert!(
        item.get("connection_id").is_none(),
        "target response must not expose connection_id"
    );
    (
        item["online"].as_bool().expect("online bool"),
        item["foreground"].as_bool().expect("foreground bool"),
    )
}

async fn wait_target_state(
    client: &Client,
    realtime_base: &str,
    target: &TargetRef,
    expected_online: bool,
    expected_foreground: bool,
) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let (online, foreground) = notification_target_state(client, realtime_base, target).await;
        if online == expected_online && foreground == expected_foreground {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "target {target:?} did not reach online={expected_online} foreground={expected_foreground} (last {online}/{foreground})"
            );
        }
        sleep(Duration::from_millis(50)).await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn request_push_eligibility(
    client: &Client,
    collab_base: &str,
    token: Option<&str>,
    intent_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    target_user_id: SnowflakeId,
) -> (StatusCode, Value) {
    request_json(
        client,
        Method::POST,
        format!(
            "{}/internal/v1/notifications/push-eligibility",
            collab_base.trim_end_matches('/')
        ),
        token,
        Some(json!({
            "items": [{
                "intent_id": intent_id.to_string(),
                "message_id": message_id.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": room_seq,
                "target_user_id": target_user_id.to_string()
            }]
        })),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn assert_push_eligibility(
    client: &Client,
    collab_base: &str,
    intent_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    target_user_id: SnowflakeId,
    expected_status: &str,
    expected_reason: &str,
) {
    let token = required("SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_TOKEN");
    let (status, body) = request_push_eligibility(
        client,
        collab_base,
        Some(&token),
        intent_id,
        message_id,
        room_id,
        room_seq,
        target_user_id,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("eligibility items");
    assert_eq!(items.len(), 1);
    let item = &items[0];
    let keys: BTreeSet<&str> = item
        .as_object()
        .expect("eligibility item object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from(["intent_id", "reason", "status"]),
        "eligibility response must contain only the frozen stable fields"
    );
    assert_eq!(snowflake(&item["intent_id"]), intent_id);
    assert_eq!(item["status"].as_str(), Some(expected_status));
    assert_eq!(item["reason"].as_str(), Some(expected_reason));
}

#[derive(Debug, sqlx::FromRow)]
struct IntentRow {
    intent_id: SnowflakeId,
    state: String,
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    token_id: SnowflakeId,
    provider: String,
    platform: String,
    state: String,
    attempts: i32,
    last_error_code: Option<String>,
    finished_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct DeadLetterRow {
    source_id: SnowflakeId,
    source_type: String,
    reason_code: String,
    payload_snapshot: Value,
    state: String,
}

async fn find_intent(
    db: &PgPool,
    message_id: SnowflakeId,
    target_user_id: SnowflakeId,
) -> Option<IntentRow> {
    sqlx::query_as(
        "SELECT intent_id, state FROM notification_intents \
         WHERE message_id = $1 AND target_user_id = $2",
    )
    .bind(message_id)
    .bind(target_user_id)
    .fetch_optional(db)
    .await
    .expect("read real intent")
}

async fn wait_intent_state(
    db: &PgPool,
    message_id: SnowflakeId,
    target_user_id: SnowflakeId,
    expected_state: &str,
    worker: &mut ManagedChild,
) -> IntentRow {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        if let Some(intent) = find_intent(db, message_id, target_user_id).await {
            if intent.state == expected_state {
                return intent;
            }
        }
        if Instant::now() >= deadline {
            let current = find_intent(db, message_id, target_user_id).await;
            panic!(
                "intent for message {message_id} target {target_user_id} did not reach {expected_state} within {WAIT_TIMEOUT:?}; current={current:?}"
            );
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn task_rows(db: &PgPool, intent_id: SnowflakeId) -> Vec<TaskRow> {
    sqlx::query_as(
        "SELECT token_id, provider, platform, state, attempts, last_error_code, finished_at \
         FROM notification_tasks WHERE intent_id = $1 ORDER BY token_id",
    )
    .bind(intent_id)
    .fetch_all(db)
    .await
    .expect("read real notification tasks")
}

fn assert_pending_tasks(
    tasks: &[TaskRow],
    expected_count: usize,
    expected_tokens: &BTreeSet<SnowflakeId>,
) {
    assert_eq!(tasks.len(), expected_count);
    let actual_tokens: BTreeSet<SnowflakeId> = tasks.iter().map(|task| task.token_id).collect();
    assert_eq!(&actual_tokens, expected_tokens);
    for task in tasks {
        assert_eq!(task.state, "pending");
        assert_eq!(task.attempts, 0);
        assert!(task.last_error_code.is_none());
        assert!(task.finished_at.is_none());
        assert_eq!(task.provider, "fcm");
    }
}

fn assert_skipped_tasks(tasks: &[TaskRow], expected_count: usize, expected_code: &str) {
    assert_eq!(tasks.len(), expected_count);
    for task in tasks {
        assert_eq!(task.state, "skipped");
        assert_eq!(task.last_error_code.as_deref(), Some(expected_code));
        assert_eq!(task.attempts, 0);
        assert!(task.finished_at.is_some());
    }
}

async fn dead_letter_by_source(
    db: &PgPool,
    source_id: SnowflakeId,
    reason: &str,
) -> Option<DeadLetterRow> {
    sqlx::query_as(
        "SELECT source_id, source_type, reason_code, payload_snapshot, state \
         FROM notification_dead_letters \
         WHERE source_type = 'intent' AND source_id = $1 AND reason_code = $2 \
         LIMIT 1",
    )
    .bind(source_id)
    .bind(reason)
    .fetch_optional(db)
    .await
    .expect("read real dead letter")
}

async fn wait_dead_letter_by_source(
    db: &PgPool,
    source_id: SnowflakeId,
    reason: &str,
    worker: &mut ManagedChild,
) -> DeadLetterRow {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        if let Some(row) = dead_letter_by_source(db, source_id, reason).await {
            return row;
        }
        if Instant::now() >= deadline {
            panic!("dead letter for source {source_id} reason {reason} did not appear");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_dead_letter_by_reason(
    db: &PgPool,
    reason: &str,
    worker: &mut ManagedChild,
) -> DeadLetterRow {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let row: Option<DeadLetterRow> = sqlx::query_as(
            "SELECT source_id, source_type, reason_code, payload_snapshot, state \
             FROM notification_dead_letters \
             WHERE source_type = 'intent' AND reason_code = $1 \
             ORDER BY created_at DESC, dlq_id DESC LIMIT 1",
        )
        .bind(reason)
        .fetch_optional(db)
        .await
        .expect("read real dead letter");
        if let Some(row) = row {
            return row;
        }
        if Instant::now() >= deadline {
            panic!("dead letter with reason {reason} did not appear");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

fn assert_safe_snapshot(snapshot: &Value) {
    let object = snapshot.as_object().expect("dead letter snapshot object");
    for forbidden in [
        "content",
        "token",
        "title",
        "desc",
        "ex",
        "ios_push_sound",
        "payload",
    ] {
        assert!(
            !object.contains_key(forbidden),
            "dead letter snapshot must not contain {forbidden}"
        );
    }
    assert!(!snapshot.to_string().contains(SECRET_BODY));
}

struct ManagedChild {
    label: String,
    child: Option<Child>,
}

impl ManagedChild {
    fn spawn(
        label: impl Into<String>,
        binary: impl AsRef<Path>,
        env_map: &BTreeMap<String, String>,
    ) -> Self {
        let label = label.into();
        let binary = binary.as_ref();
        let mut command = Command::new(binary);
        command.env_clear();
        for key in ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"] {
            if let Ok(value) = env::var(key) {
                command.env(key, value);
            }
        }
        for (key, value) in env_map {
            command.env(key, value);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label} ({}) failed: {error}", binary.display()));
        Self {
            label,
            child: Some(child),
        }
    }

    fn assert_running(&mut self) {
        let Some(child) = self.child.as_mut() else {
            panic!("{} is no longer running", self.label);
        };
        match child.try_wait() {
            Ok(Some(status)) => panic!("{} exited early with {status}", self.label),
            Ok(None) => {}
            Err(error) => panic!("waiting for {} failed: {error}", self.label),
        }
    }

    fn signal(&self, signal: i32) {
        let child = self.child.as_ref().expect("child is running");
        let result = unsafe { libc::kill(child.id() as i32, signal) };
        assert_eq!(result, 0, "signal {signal} to {} failed", self.label);
    }

    async fn wait_for_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(child) = self.child.as_mut() {
                if let Some(status) = child.try_wait().expect("poll child") {
                    self.child = None;
                    return status;
                }
            } else {
                panic!("{} already exited", self.label);
            }
            if Instant::now() >= deadline {
                let label = self.label.clone();
                self.kill();
                panic!("{label} did not exit within {timeout:?}");
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.kill();
    }
}

fn notifications_worker_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_notifications-worker"))
}

fn target_binary(name: &str) -> PathBuf {
    let current = env::current_exe().expect("current integration-test executable");
    let mut directory = current
        .parent()
        .expect("integration-test executable parent")
        .to_path_buf();
    if directory.file_name().and_then(|value| value.to_str()) == Some("deps") {
        directory = directory
            .parent()
            .expect("target debug directory")
            .to_path_buf();
    }
    let binary = directory.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    assert!(
        binary.is_file(),
        "missing prebuilt binary {}; build the real collaboration workers before this test",
        binary.display()
    );
    binary
}

fn worker_env(
    window_ms: u64,
    instance: u16,
    realtime_token: Option<&str>,
) -> BTreeMap<String, String> {
    let mut env_map = BTreeMap::new();
    env_map.insert(
        "SYNCWAVE_NATS_URL".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL"),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_NATS_USER".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_USER"),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_PASSWORD"),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_REDIS_URL".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL"),
    );
    env_map.insert(
        "SYNCWAVE_POSTGRES_URL".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL"),
    );
    env_map.insert(
        "SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(),
        instance.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_MESSAGE_SHARDS".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS"),
    );
    env_map.insert(
        "SYNCWAVE_IDENTITY_INTERNAL_URL".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_URL"),
    );
    env_map.insert(
        "SYNCWAVE_IDENTITY_SERVICE_TOKEN".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_TOKEN"),
    );
    env_map.insert(
        "SYNCWAVE_COLLABORATION_INTERNAL_URL".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_URL"),
    );
    env_map.insert(
        "SYNCWAVE_COLLABORATION_SERVICE_TOKEN".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_TOKEN"),
    );
    env_map.insert(
        "SYNCWAVE_REALTIME_INTERNAL_URL".into(),
        required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_URL"),
    );
    env_map.insert(
        "SYNCWAVE_REALTIME_SERVICE_TOKEN".into(),
        realtime_token
            .map(str::to_string)
            .unwrap_or_else(|| required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_TOKEN")),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_OWNER_TTL_MS".into(),
        OWNER_TTL_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_OWNER_HEARTBEAT_MS".into(),
        OWNER_HEARTBEAT_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_PRECHECK_WINDOW_MS".into(),
        window_ms.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_SWEEP_INTERVAL_MS".into(),
        SWEEP_INTERVAL_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_HTTP_TIMEOUT_MS".into(),
        HTTP_TIMEOUT_MS.to_string(),
    );
    // Keep this precheck-focused regression from dispatching eligible tasks.
    // Task 9.8's task_delivery_e2e exercises provider dispatch with a short
    // interval.
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS".into(),
        "3600000".into(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS".into(),
        "fcm".into(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE".into(),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/fcm-test-service-account.json")
            .to_string_lossy()
            .into_owned(),
    );
    env_map.insert("RUST_LOG".into(), "info".into());
    env_map
}

fn message_pipeline_env(
    worker_id: &str,
    snowflake_instance: u16,
    transfer: bool,
) -> BTreeMap<String, String> {
    let mut env_map = BTreeMap::new();
    env_map.insert(
        "SYNCWAVE_POSTGRES_URL".into(),
        required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL"),
    );
    env_map.insert(
        "SYNCWAVE_NATS_URL".into(),
        required("SYNCWAVE_TEST_NATS_URL"),
    );
    env_map.insert(
        "SYNCWAVE_MESSAGE_REDIS_URL".into(),
        required("SYNCWAVE_TEST_COLLABORATION_REDIS_URL"),
    );
    env_map.insert(
        "SYNCWAVE_MESSAGE_SHARDS".into(),
        required("SYNCWAVE_TEST_COLLABORATION_SHARDS"),
    );
    env_map.insert("SYNCWAVE_MESSAGE_SHARD_START".into(), "0".into());
    env_map.insert(
        "SYNCWAVE_MESSAGE_SHARD_END".into(),
        required("SYNCWAVE_TEST_COLLABORATION_SHARDS"),
    );
    env_map.insert(
        "SYNCWAVE_MESSAGE_WORKER_ID".into(),
        format!("{worker_id}-{}", &random_correlation_id()[..12]),
    );
    env_map.insert("SYNCWAVE_MESSAGE_OWNER_TTL_MS".into(), "10000".into());
    env_map.insert("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS".into(), "2000".into());
    env_map.insert(
        "SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(),
        snowflake_instance.to_string(),
    );
    if transfer {
        env_map.insert(
            "SYNCWAVE_MESSAGE_SEQ_NATS_USER".into(),
            "message-seq".into(),
        );
        env_map.insert(
            "SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD".into(),
            required("SYNCWAVE_TEST_MESSAGE_SEQ_NATS_PASSWORD"),
        );
    } else {
        env_map.insert(
            "SYNCWAVE_MESSAGE_PERSIST_NATS_USER".into(),
            "message-persist".into(),
        );
        env_map.insert(
            "SYNCWAVE_MESSAGE_PERSIST_NATS_PASSWORD".into(),
            required("SYNCWAVE_TEST_MESSAGE_PERSIST_NATS_PASSWORD"),
        );
    }
    env_map.insert("RUST_LOG".into(), "warn".into());
    env_map
}

async fn wait_worker_owned(
    worker: &mut ManagedChild,
    redis: &mut MultiplexedConnection,
    shards: u32,
) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let mut all_owned = true;
        for shard in 0..shards {
            let value: Option<String> = redis::cmd("GET")
                .arg(owner_key(shard))
                .query_async(redis)
                .await
                .expect("read real notification owner key");
            if value.is_none() {
                all_owned = false;
                break;
            }
        }
        if all_owned {
            return;
        }
        if Instant::now() >= deadline {
            panic!("notifications-worker did not acquire all real shard owners");
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn wait_worker_released(redis: &mut MultiplexedConnection, shards: u32) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let mut all_released = true;
        for shard in 0..shards {
            let value: Option<String> = redis::cmd("GET")
                .arg(owner_key(shard))
                .query_async(redis)
                .await
                .expect("read real notification owner key");
            if value.is_some() {
                all_released = false;
                break;
            }
        }
        if all_released {
            return;
        }
        if Instant::now() >= deadline {
            panic!("notifications-worker did not release shard owners");
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn stop_worker(worker: &mut ManagedChild, redis: &mut MultiplexedConnection) {
    worker.signal(libc::SIGTERM);
    let status = worker.wait_for_exit(Duration::from_secs(20)).await;
    assert!(status.success(), "graceful notifications-worker shutdown");
    wait_worker_released(redis, TEST_SHARDS).await;
}

async fn wait_intent_stream_empty(js: &jetstream::Context, worker: &mut ManagedChild) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let mut stream = js
            .get_stream(STREAM_INTENTS)
            .await
            .expect("get real notification intent stream");
        let info = stream.info().await.expect("read real intent stream info");
        if info.state.messages == 0 {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "notification intent stream still has {} unacked messages",
                info.state.messages
            );
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn read_dlq_messages(js: &jetstream::Context) -> Vec<Value> {
    let mut stream = js
        .get_stream(STREAM_DLQ)
        .await
        .expect("get real notification DLQ stream");
    let info = stream.info().await.expect("read real DLQ stream info");
    if info.state.messages == 0 || info.state.last_sequence == 0 {
        return Vec::new();
    }
    let mut messages = Vec::new();
    for seq in info.state.first_sequence..=info.state.last_sequence {
        if let Ok(raw) = stream.get_raw_message(seq).await {
            if let Ok(value) = serde_json::from_slice::<Value>(&raw.payload) {
                messages.push(value);
            }
        }
    }
    messages
}

async fn issue_ws_ticket(client: &Client, identity_base: &str, token: &str) -> String {
    let issued = http_json(
        client,
        Method::POST,
        format!("{}/v1/auth/ws-ticket", identity_base.trim_end_matches('/')),
        Some(token),
        None,
        "issue real ws ticket",
        StatusCode::OK,
    )
    .await;
    issued["ticket"]
        .as_str()
        .expect("ws ticket string")
        .to_string()
}

enum WsCommand {
    Text(String),
    Close,
}

struct WsClient {
    label: String,
    frames: Arc<Mutex<Vec<Value>>>,
    commands: mpsc::UnboundedSender<WsCommand>,
    task: Option<JoinHandle<()>>,
}

impl WsClient {
    async fn send_background(&self, background: bool) {
        let request_id = unique("bg-");
        self.commands
            .send(WsCommand::Text(
                json!({
                    "type": "presence.background",
                    "version": 5,
                    "request_id": request_id,
                    "background": background
                })
                .to_string(),
            ))
            .expect("queue ws background frame");
        let frame = wait_for_frame(self, "presence.background.updated", |frame| {
            frame["type"].as_str() == Some("presence.background.updated")
                && frame["request_id"].as_str() == Some(request_id.as_str())
        })
        .await;
        assert_eq!(frame["background"].as_bool(), Some(background));
    }

    async fn close(&mut self) {
        let _ = self.commands.send(WsCommand::Close);
        if let Some(task) = self.task.take() {
            let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        }
    }
}

impl Drop for WsClient {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn wait_for_frame(
    client: &WsClient,
    description: &str,
    predicate: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        let found = {
            let frames = client.frames.lock().expect("ws frames mutex");
            frames.iter().find(|frame| predicate(frame)).cloned()
        };
        if let Some(frame) = found {
            return frame;
        }
        if Instant::now() >= deadline {
            panic!(
                "ws client {} did not receive {description} within {FRAME_TIMEOUT:?}",
                client.label
            );
        }
        sleep(Duration::from_millis(25)).await;
    }
}

async fn open_ws(
    client: &Client,
    identity_base: &str,
    realtime_base: &str,
    user: &TestUser,
    platform: &str,
) -> WsClient {
    let ticket = issue_ws_ticket(client, identity_base, user.token(platform)).await;
    let mut url = Url::parse(&format!("{}/ws", realtime_base.trim_end_matches('/')))
        .expect("valid realtime URL");
    url.set_scheme("ws").expect("ws scheme");
    url.query_pairs_mut().append_pair("ticket", &ticket);
    let mut request = url
        .as_str()
        .into_client_request()
        .expect("ws client request");
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static("syncwave.ws.v5"),
    );
    let (ws, response) =
        match tokio::time::timeout(Duration::from_secs(10), connect_async(request)).await {
            Ok(Ok(pair)) => pair,
            Ok(Err(WsError::Http(response))) => {
                panic!("ws handshake failed with HTTP {}", response.status())
            }
            Ok(Err(error)) => panic!("ws handshake failed: {error}"),
            Err(_) => panic!("ws handshake timed out"),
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
    let (commands, mut command_rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let (mut sink, mut stream) = ws.split();
        loop {
            tokio::select! {
                item = stream.next() => {
                    match item {
                        Some(Ok(WsMessage::Text(text))) => {
                            if let Ok(value) = serde_json::from_str::<Value>(text.as_str()) {
                                reader_frames.lock().expect("ws frames mutex").push(value);
                            }
                        }
                        Some(Ok(WsMessage::Ping(payload))) => {
                            if sink.send(WsMessage::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(WsMessage::Close(_))) | None => break,
                        Some(Err(_)) => break,
                        Some(Ok(_)) => {}
                    }
                }
                command = command_rx.recv() => {
                    match command {
                        Some(WsCommand::Text(text)) => {
                            if sink.send(WsMessage::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                        Some(WsCommand::Close) => {
                            let _ = sink.send(WsMessage::Close(None)).await;
                            break;
                        }
                        None => {
                            let _ = sink.send(WsMessage::Close(None)).await;
                            break;
                        }
                    }
                }
            }
        }
    });
    let ws_client = WsClient {
        label: format!("{platform}@{realtime_base}"),
        frames,
        commands,
        task: Some(task),
    };
    let ready = wait_for_frame(&ws_client, "connection.ready", |frame| {
        frame["type"].as_str() == Some("connection.ready")
    })
    .await;
    assert_eq!(ready["version"].as_u64(), Some(5));
    assert_eq!(
        ready["user_id"].as_str(),
        Some(user.id.to_string().as_str())
    );
    ws_client
}

#[allow(clippy::too_many_arguments)]
async fn exercise_internal_authorization(
    client: &Client,
    identity_base: &str,
    collab_base: &str,
    realtime_base: &str,
    target: &TestUser,
    pending_message_id: SnowflakeId,
    pending_room_id: SnowflakeId,
    pending_room_seq: i64,
    probe_intent_id: SnowflakeId,
) {
    let notifications_identity = required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_TOKEN");
    let notifications_realtime = required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_TOKEN");
    let other_identity = required("SYNCWAVE_TEST_IDENTITY_COLLABORATION_TOKEN");
    let other_collaboration = required("SYNCWAVE_TEST_COLLABORATION_REALTIME_TOKEN");
    let other_realtime = required("SYNCWAVE_TEST_REALTIME_IDENTITY_TOKEN");
    let identity_base = identity_base.trim_end_matches('/');
    let collab_base = collab_base.trim_end_matches('/');
    let realtime_base = realtime_base.trim_end_matches('/');

    let receive_settings = http_json(
        client,
        Method::POST,
        format!("{identity_base}/internal/v1/users/receive-settings"),
        Some(&notifications_identity),
        Some(json!({"user_ids": [target.id.to_string()]})),
        "Notifications caller receive-settings",
        StatusCode::OK,
    )
    .await;
    let users = receive_settings["users"]
        .as_array()
        .expect("receive-settings users");
    assert_eq!(users.len(), 1);
    assert_eq!(snowflake(&users[0]["user_id"]), target.id);
    assert_eq!(users[0]["global_recv_msg_opt"].as_i64(), Some(0));
    let keys: BTreeSet<&str> = users[0]
        .as_object()
        .expect("receive setting object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, BTreeSet::from(["global_recv_msg_opt", "user_id"]));

    let (status, body) = request_json(
        client,
        Method::POST,
        format!("{identity_base}/internal/v1/users/receive-settings"),
        Some(&other_identity),
        Some(json!({"user_ids": [target.id.to_string()]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "service_not_allowed");

    let (status, body) = request_json(
        client,
        Method::POST,
        format!("{identity_base}/internal/v1/users/receive-settings"),
        None,
        Some(json!({"user_ids": [target.id.to_string()]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let (status, body) = request_json(
        client,
        Method::POST,
        format!("{identity_base}/internal/v1/users/batch"),
        Some(&notifications_identity),
        Some(json!({"user_ids": [target.id.to_string()]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "service_not_allowed");

    assert_push_eligibility(
        client,
        collab_base,
        probe_intent_id,
        pending_message_id,
        pending_room_id,
        pending_room_seq,
        target.id,
        "pending",
        "message_pending",
    )
    .await;
    for (label, token) in [
        ("cross-service", Some(other_collaboration.as_str())),
        ("missing", None),
    ] {
        let (status, response) = request_push_eligibility(
            client,
            collab_base,
            token,
            probe_intent_id,
            pending_message_id,
            pending_room_id,
            pending_room_seq,
            target.id,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{label}");
        assert_eq!(response["error"]["code"], "unauthorized", "{label}");
    }

    let target = target_ref(target, "web");
    let (status, body) = request_notification_targets(
        client,
        realtime_base,
        Some(&notifications_realtime),
        std::slice::from_ref(&target),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let results = body["targets"].as_array().expect("target results");
    assert_eq!(results.len(), 1);
    let keys: BTreeSet<&str> = results[0]
        .as_object()
        .expect("target result object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "device_id",
            "foreground",
            "online",
            "platform",
            "session_id",
            "user_id"
        ])
    );
    assert_eq!(results[0]["online"].as_bool(), Some(false));
    assert_eq!(results[0]["foreground"].as_bool(), Some(false));
    for (label, token) in [
        ("cross-service", Some(other_realtime.as_str())),
        ("missing", None),
    ] {
        let (status, response) = request_notification_targets(
            client,
            realtime_base,
            token,
            std::slice::from_ref(&target),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{label}");
        assert_eq!(response["error"]["code"], "unauthorized", "{label}");
    }
    let (status, body) = request_json(
        client,
        Method::POST,
        format!("{realtime_base}/internal/v1/presence/query"),
        Some(&notifications_realtime),
        Some(json!({"user_ids": [target.user_id.to_string()]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = request_json(
        client,
        Method::POST,
        format!("{realtime_base}/internal/v1/presence/query"),
        Some(&other_realtime),
        Some(json!({"user_ids": [target.user_id.to_string()]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["statuses"].as_array().map(Vec::len), Some(1));
}

async fn send_persisted_for(
    client: &Client,
    collab_base: &str,
    sender: &TestUser,
    room_id: SnowflakeId,
    collab_db: &PgPool,
    persist: &mut ManagedChild,
) -> (SnowflakeId, i64) {
    send_persisted_message(
        client,
        collab_base,
        sender.token("web"),
        sender.id,
        room_id,
        collab_db,
        persist,
    )
    .await
}

async fn membership_epoch(collab_db: &PgPool, room_id: SnowflakeId, user_id: SnowflakeId) -> i64 {
    sqlx::query_scalar(
        "SELECT membership_epoch FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_one(collab_db)
    .await
    .expect("read active real membership epoch")
}

async fn update_push_token_state(notifications_db: &PgPool, token_id: SnowflakeId, state: &str) {
    sqlx::query("UPDATE push_tokens SET state = $2, updated_at = now() WHERE token_id = $1")
        .bind(token_id)
        .bind(state)
        .execute(notifications_db)
        .await
        .expect("update real push token fixture state");
}

#[allow(clippy::too_many_arguments)]
async fn channel_publish_intent(
    js: &jetstream::Context,
    ids: &IdGenerator,
    sender: &TestUser,
    target_id: SnowflakeId,
    room_id: SnowflakeId,
    message_id: SnowflakeId,
    room_seq: i64,
    platforms: &[&str],
    collab_db: &PgPool,
) -> SnowflakeId {
    let intent_id = ids.next().expect("test intent id");
    let acl_version = room_acl_version(collab_db, room_id).await;
    publish_intent(
        js,
        &IntentSpec {
            intent_id,
            message_id,
            room_id,
            room_seq,
            sender_id: sender.id,
            target_user_id: target_id,
            target_platforms: platforms,
            room_acl_version: acl_version,
        },
        &format!("task95-intent-{intent_id}"),
    )
    .await;
    intent_id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notifications_worker_consumes_intents_and_rechecks_real_state() {
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("real HTTP client");
    let identity_base = required("SYNCWAVE_TEST_IDENTITY_URL");
    let collab_base = required("SYNCWAVE_TEST_COLLABORATION_URL");
    let realtime_base = required("SYNCWAVE_TEST_REALTIME_URL");
    for base in [&identity_base, &collab_base, &realtime_base] {
        wait_health_ready(&client, base).await;
    }

    let notifications_db =
        connect_postgres(&required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL")).await;
    let collab_db = connect_postgres(&required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL")).await;
    let mut notifications_redis =
        connect_redis(&required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL")).await;
    let mut collab_redis = connect_redis(&required("SYNCWAVE_TEST_COLLABORATION_REDIS_URL")).await;
    let publisher = connect_nats(
        "realtime-push",
        &required("SYNCWAVE_TEST_NATS_REALTIME_PUSH_PASSWORD"),
    )
    .await;
    let js = jetstream::new(publisher);
    let setup = connect_nats("setup", &required("SYNCWAVE_TEST_NATS_SETUP_PASSWORD")).await;
    let setup_js = jetstream::new(setup);
    let ids = IdGenerator::new(IdNamespace::Test, TEST_ID_INSTANCE).expect("test id generator");

    let sender = create_user(&client, &identity_base, &["web"]).await;
    let target = create_user(&client, &identity_base, &["ios", "android", "web"]).await;
    let target_invalid_token = create_user(&client, &identity_base, &["web"]).await;
    let target_direct = create_user(&client, &identity_base, &["web"]).await;
    let target_global = create_user(&client, &identity_base, &["web"]).await;
    let target_room = create_user(&client, &identity_base, &["web"]).await;
    let target_disband = create_user(&client, &identity_base, &["web"]).await;
    let target_timeout = create_user(&client, &identity_base, &["web"]).await;
    let target_none = create_user(&client, &identity_base, &["web"]).await;

    let target_tokens: BTreeSet<SnowflakeId> = [
        insert_push_token(&notifications_db, &ids, &target, "ios").await,
        insert_push_token(&notifications_db, &ids, &target, "android").await,
        insert_push_token(&notifications_db, &ids, &target, "web").await,
    ]
    .into_iter()
    .collect();
    let _target_invalid_token_id =
        insert_push_token(&notifications_db, &ids, &target_invalid_token, "web").await;
    let _target_direct_token =
        insert_push_token(&notifications_db, &ids, &target_direct, "web").await;
    let _target_global_token =
        insert_push_token(&notifications_db, &ids, &target_global, "web").await;
    let _target_room_token = insert_push_token(&notifications_db, &ids, &target_room, "web").await;
    let _target_disband_token =
        insert_push_token(&notifications_db, &ids, &target_disband, "web").await;
    let _target_timeout_token =
        insert_push_token(&notifications_db, &ids, &target_timeout, "web").await;

    for friend in [
        &target,
        &target_invalid_token,
        &target_direct,
        &target_global,
        &target_room,
        &target_disband,
        &target_timeout,
        &target_none,
    ] {
        make_friends(
            &client,
            &collab_base,
            sender.token("web"),
            friend.token("web"),
            friend.id,
        )
        .await;
    }
    let direct_room =
        create_direct(&client, &collab_base, sender.token("web"), target_direct.id).await;
    let primary_room = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task95-primary-"),
        &[target.id],
    )
    .await;
    let late_room = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task95-late-"),
        &[target.id],
    )
    .await;
    let invalid_room = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task95-invalid-"),
        &[target_invalid_token.id],
    )
    .await;
    let none_room = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task95-none-"),
        &[target_none.id],
    )
    .await;
    let global_room = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task95-global-"),
        &[target_global.id],
    )
    .await;
    let room_opt_room = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task95-roomopt-"),
        &[target_room.id],
    )
    .await;
    let disband_room = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task95-disband-"),
        &[target_disband.id],
    )
    .await;
    let timeout_room = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task95-timeout-"),
        &[target_timeout.id],
    )
    .await;

    let mut transfer = ManagedChild::spawn(
        "collaboration-msgtransfer",
        target_binary("collaboration-msgtransfer"),
        &message_pipeline_env("task95-transfer", 6511, true),
    );

    // Accepted but not yet persisted messages P, L and T.
    let pending_p_message =
        send_accepted(&client, &collab_base, sender.token("web"), primary_room).await;
    let pending_p_seq = wait_prepare_seq(&mut collab_redis, pending_p_message, &mut transfer).await;
    let pending_l_message =
        send_accepted(&client, &collab_base, sender.token("web"), late_room).await;
    let pending_l_seq = wait_prepare_seq(&mut collab_redis, pending_l_message, &mut transfer).await;
    let pending_t_message =
        send_accepted(&client, &collab_base, sender.token("web"), invalid_room).await;
    let pending_t_seq = wait_prepare_seq(&mut collab_redis, pending_t_message, &mut transfer).await;
    let pending_p_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target.id,
        primary_room,
        pending_p_message,
        pending_p_seq,
        &["android", "ios", "web"],
        &collab_db,
    )
    .await;
    let _pending_l_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target.id,
        late_room,
        pending_l_message,
        pending_l_seq,
        &["android", "ios", "web"],
        &collab_db,
    )
    .await;
    let _pending_t_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_invalid_token.id,
        invalid_room,
        pending_t_message,
        pending_t_seq,
        &["web"],
        &collab_db,
    )
    .await;

    exercise_internal_authorization(
        &client,
        &identity_base,
        &collab_base,
        &realtime_base,
        &target,
        pending_p_message,
        primary_room,
        pending_p_seq,
        ids.next().expect("probe intent id"),
    )
    .await;

    // First worker start: consume real intents and persist intents/tasks.
    let mut worker = ManagedChild::spawn(
        "notifications-worker-long",
        notifications_worker_binary(),
        &worker_env(LONG_WINDOW_MS, LONG_INSTANCE, None),
    );
    wait_worker_owned(&mut worker, &mut notifications_redis, TEST_SHARDS).await;
    wait_intent_state(
        &notifications_db,
        pending_p_message,
        target.id,
        "received",
        &mut worker,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        pending_l_message,
        target.id,
        "received",
        &mut worker,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        pending_t_message,
        target_invalid_token.id,
        "received",
        &mut worker,
    )
    .await;
    let p_tasks = task_rows(
        &notifications_db,
        find_intent(&notifications_db, pending_p_message, target.id)
            .await
            .unwrap()
            .intent_id,
    )
    .await;
    assert_pending_tasks(&p_tasks, 3, &target_tokens);
    // Graceful shutdown releases ownership and preserves received intents.
    stop_worker(&mut worker, &mut notifications_redis).await;
    let l_intent = find_intent(&notifications_db, pending_l_message, target.id)
        .await
        .expect("pending L intent")
        .intent_id;
    let t_intent = find_intent(
        &notifications_db,
        pending_t_message,
        target_invalid_token.id,
    )
    .await
    .expect("pending T intent")
    .intent_id;
    update_push_token_state(&notifications_db, _target_invalid_token_id, "revoked").await;
    let epoch = membership_epoch(&collab_db, late_room, target.id).await;
    http_json(
        &client,
        Method::DELETE,
        format!(
            "{}/v1/rooms/{late_room}/members/{}?expected_epoch={epoch}",
            collab_base.trim_end_matches('/'),
            target.id
        ),
        Some(sender.token("web")),
        None,
        "remove target before late pending intent delivery",
        StatusCode::NO_CONTENT,
    )
    .await;

    worker = ManagedChild::spawn(
        "notifications-worker-long-restart",
        notifications_worker_binary(),
        &worker_env(LONG_WINDOW_MS, LONG_RESTART_INSTANCE, None),
    );
    wait_worker_owned(&mut worker, &mut notifications_redis, TEST_SHARDS).await;
    wait_intent_state(
        &notifications_db,
        pending_l_message,
        target.id,
        "processed",
        &mut worker,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        pending_t_message,
        target_invalid_token.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, l_intent).await,
        3,
        PERMISSION_CODE,
    );
    assert_skipped_tasks(
        &task_rows(&notifications_db, t_intent).await,
        1,
        TOKEN_INVALID_CODE,
    );
    assert_eq!(
        find_intent(&notifications_db, pending_p_message, target.id)
            .await
            .expect("still-pending P intent")
            .state,
        "received"
    );

    // Starting the real persist worker makes the visible message eligible.
    let mut persist = ManagedChild::spawn(
        "collaboration-msgpersist",
        target_binary("collaboration-msgpersist"),
        &message_pipeline_env("task95-persist", 6510, false),
    );
    persist.assert_running();
    wait_intent_state(
        &notifications_db,
        pending_p_message,
        target.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_pending_tasks(
        &task_rows(
            &notifications_db,
            find_intent(&notifications_db, pending_p_message, target.id)
                .await
                .unwrap()
                .intent_id,
        )
        .await,
        3,
        &target_tokens,
    );
    assert!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM messages WHERE id = ANY($1::bigint[])")
            .bind(vec![
                pending_p_message,
                pending_l_message,
                pending_t_message
            ])
            .fetch_one(&collab_db)
            .await
            .expect("persisted pending messages")
            == 3
    );
    assert_eq!(
        find_intent(&notifications_db, pending_p_message, target.id)
            .await
            .unwrap()
            .intent_id,
        pending_p_intent
    );
    wait_intent_stream_empty(&setup_js, &mut worker).await;

    // Eligible / multi-token task creation.
    let (eligible_message, eligible_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        primary_room,
        &collab_db,
        &mut persist,
    )
    .await;
    assert_push_eligibility(
        &client,
        &collab_base,
        ids.next().expect("probe intent id"),
        eligible_message,
        primary_room,
        eligible_seq,
        target.id,
        "eligible",
        "eligible",
    )
    .await;
    let eligible_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target.id,
        primary_room,
        eligible_message,
        eligible_seq,
        &["android", "ios", "web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        eligible_message,
        target.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_pending_tasks(
        &task_rows(&notifications_db, eligible_intent).await,
        3,
        &target_tokens,
    );

    // Duplicate publish with a new intent identity must not add tasks.
    let duplicate_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target.id,
        primary_room,
        eligible_message,
        eligible_seq,
        &["android", "ios", "web"],
        &collab_db,
    )
    .await;
    assert_ne!(duplicate_intent, eligible_intent);
    wait_intent_stream_empty(&setup_js, &mut worker).await;
    let duplicate_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notification_intents WHERE message_id = $1 AND target_user_id = $2",
    )
    .bind(eligible_message)
    .bind(target.id)
    .fetch_one(&notifications_db)
    .await
    .expect("duplicate intent count");
    assert_eq!(duplicate_count, 1);
    assert_pending_tasks(
        &task_rows(&notifications_db, eligible_intent).await,
        3,
        &target_tokens,
    );

    // Foreground online platform is skipped by the real lease query.
    let ios_ws = open_ws(&client, &identity_base, &realtime_base, &target, "ios").await;
    wait_target_state(
        &client,
        &realtime_base,
        &target_ref(&target, "ios"),
        true,
        true,
    )
    .await;
    let (foreground_message, foreground_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        primary_room,
        &collab_db,
        &mut persist,
    )
    .await;
    let foreground_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target.id,
        primary_room,
        foreground_message,
        foreground_seq,
        &["android", "ios", "web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        foreground_message,
        target.id,
        "processed",
        &mut worker,
    )
    .await;
    let foreground_tasks = task_rows(&notifications_db, foreground_intent).await;
    assert_eq!(foreground_tasks.len(), 3);
    for task in &foreground_tasks {
        if task.platform == "ios" {
            assert_eq!(task.state, "skipped");
            assert_eq!(task.last_error_code.as_deref(), Some(FOREGROUND_SKIP_CODE));
        } else {
            assert_eq!(task.state, "pending");
        }
        assert_eq!(task.attempts, 0);
    }
    let mut ios_ws = ios_ws;
    ios_ws.close().await;
    wait_target_state(
        &client,
        &realtime_base,
        &target_ref(&target, "ios"),
        false,
        false,
    )
    .await;

    // Background online task remains in the offline path.
    let android_ws = open_ws(&client, &identity_base, &realtime_base, &target, "android").await;
    android_ws.send_background(true).await;
    wait_target_state(
        &client,
        &realtime_base,
        &target_ref(&target, "android"),
        true,
        false,
    )
    .await;
    let (background_message, background_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        primary_room,
        &collab_db,
        &mut persist,
    )
    .await;
    let background_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target.id,
        primary_room,
        background_message,
        background_seq,
        &["android", "ios", "web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        background_message,
        target.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_pending_tasks(
        &task_rows(&notifications_db, background_intent).await,
        3,
        &target_tokens,
    );
    let mut android_ws = android_ws;
    android_ws.close().await;
    wait_target_state(
        &client,
        &realtime_base,
        &target_ref(&target, "android"),
        false,
        false,
    )
    .await;

    // Room-scoped recv_msg_opt=1 refuses the token's task.
    let (roomopt_message, roomopt_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        room_opt_room,
        &collab_db,
        &mut persist,
    )
    .await;
    http_json(
        &client,
        Method::PATCH,
        format!(
            "{}/v1/conversations/{room_opt_room}",
            collab_base.trim_end_matches('/')
        ),
        Some(target_room.token("web")),
        Some(json!({"recv_msg_opt": 1})),
        "set room recv_msg_opt",
        StatusCode::OK,
    )
    .await;
    assert_push_eligibility(
        &client,
        &collab_base,
        ids.next().expect("probe intent id"),
        roomopt_message,
        room_opt_room,
        roomopt_seq,
        target_room.id,
        "ineligible",
        "recv_opt_blocked",
    )
    .await;
    let roomopt_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_room.id,
        room_opt_room,
        roomopt_message,
        roomopt_seq,
        &["web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        roomopt_message,
        target_room.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, roomopt_intent).await,
        1,
        PERMISSION_CODE,
    );

    // Global receive setting blocks only notification delivery.
    let (global_message, global_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        global_room,
        &collab_db,
        &mut persist,
    )
    .await;
    http_json(
        &client,
        Method::PUT,
        format!(
            "{}/v1/users/{}/global-recv-opt",
            identity_base.trim_end_matches('/'),
            target_global.id
        ),
        Some(target_global.token("web")),
        Some(json!({"global_recv_msg_opt": 1})),
        "set global recv_msg_opt",
        StatusCode::OK,
    )
    .await;
    let global_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_global.id,
        global_room,
        global_message,
        global_seq,
        &["web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        global_message,
        target_global.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, global_intent).await,
        1,
        PERMISSION_CODE,
    );

    // Direct-room late permission facts: recall, clear, hide and block.
    let (recalled_message, recalled_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        direct_room,
        &collab_db,
        &mut persist,
    )
    .await;
    http_json(
        &client,
        Method::POST,
        format!(
            "{}/v1/rooms/{direct_room}/messages/{recalled_message}/recall",
            collab_base.trim_end_matches('/')
        ),
        Some(sender.token("web")),
        None,
        "recall real message",
        StatusCode::OK,
    )
    .await;
    assert_push_eligibility(
        &client,
        &collab_base,
        ids.next().expect("probe intent id"),
        recalled_message,
        direct_room,
        recalled_seq,
        target_direct.id,
        "ineligible",
        "message_recalled",
    )
    .await;
    let recalled_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_direct.id,
        direct_room,
        recalled_message,
        recalled_seq,
        &["web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        recalled_message,
        target_direct.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, recalled_intent).await,
        1,
        PERMISSION_CODE,
    );

    let (cleared_message, cleared_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        direct_room,
        &collab_db,
        &mut persist,
    )
    .await;
    http_json(
        &client,
        Method::POST,
        format!(
            "{}/v1/conversations/{direct_room}/clear",
            collab_base.trim_end_matches('/')
        ),
        Some(target_direct.token("web")),
        None,
        "clear real conversation",
        StatusCode::OK,
    )
    .await;
    assert_push_eligibility(
        &client,
        &collab_base,
        ids.next().expect("probe intent id"),
        cleared_message,
        direct_room,
        cleared_seq,
        target_direct.id,
        "ineligible",
        "conversation_cleared",
    )
    .await;
    let cleared_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_direct.id,
        direct_room,
        cleared_message,
        cleared_seq,
        &["web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        cleared_message,
        target_direct.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, cleared_intent).await,
        1,
        PERMISSION_CODE,
    );

    let (hidden_message, hidden_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        direct_room,
        &collab_db,
        &mut persist,
    )
    .await;
    http_json(
        &client,
        Method::DELETE,
        format!(
            "{}/v1/conversations/{direct_room}",
            collab_base.trim_end_matches('/')
        ),
        Some(target_direct.token("web")),
        None,
        "hide real conversation",
        StatusCode::OK,
    )
    .await;
    assert_push_eligibility(
        &client,
        &collab_base,
        ids.next().expect("probe intent id"),
        hidden_message,
        direct_room,
        hidden_seq,
        target_direct.id,
        "ineligible",
        "conversation_hidden",
    )
    .await;
    let hidden_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_direct.id,
        direct_room,
        hidden_message,
        hidden_seq,
        &["web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        hidden_message,
        target_direct.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, hidden_intent).await,
        1,
        PERMISSION_CODE,
    );

    let (blocked_message, blocked_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        direct_room,
        &collab_db,
        &mut persist,
    )
    .await;
    http_json(
        &client,
        Method::PUT,
        format!(
            "{}/v1/contacts/blocks/{}",
            collab_base.trim_end_matches('/'),
            sender.id
        ),
        Some(target_direct.token("web")),
        None,
        "block direct sender",
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_push_eligibility(
        &client,
        &collab_base,
        ids.next().expect("probe intent id"),
        blocked_message,
        direct_room,
        blocked_seq,
        target_direct.id,
        "ineligible",
        "blocked",
    )
    .await;
    let blocked_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_direct.id,
        direct_room,
        blocked_message,
        blocked_seq,
        &["web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        blocked_message,
        target_direct.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, blocked_intent).await,
        1,
        PERMISSION_CODE,
    );

    // Room disband is an explicit room-status invalidation.
    let (disbanded_message, disbanded_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        disband_room,
        &collab_db,
        &mut persist,
    )
    .await;
    let disband_acl = room_acl_version(&collab_db, disband_room).await;
    http_json(
        &client,
        Method::DELETE,
        format!(
            "{}/v1/rooms/{disband_room}?expected_acl_version={disband_acl}",
            collab_base.trim_end_matches('/')
        ),
        Some(sender.token("web")),
        None,
        "disband group",
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_push_eligibility(
        &client,
        &collab_base,
        ids.next().expect("probe intent id"),
        disbanded_message,
        disband_room,
        disbanded_seq,
        target_disband.id,
        "ineligible",
        "room_inactive",
    )
    .await;
    let disbanded_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_disband.id,
        disband_room,
        disbanded_message,
        disbanded_seq,
        &["web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        disbanded_message,
        target_disband.id,
        "processed",
        &mut worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, disbanded_intent).await,
        1,
        PERMISSION_CODE,
    );

    // No token for the target yields no_target without provider attempts.
    let (none_message, none_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        none_room,
        &collab_db,
        &mut persist,
    )
    .await;
    let none_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_none.id,
        none_room,
        none_message,
        none_seq,
        &["web"],
        &collab_db,
    )
    .await;
    wait_intent_state(
        &notifications_db,
        none_message,
        target_none.id,
        "no_target",
        &mut worker,
    )
    .await;
    assert!(task_rows(&notifications_db, none_intent).await.is_empty());

    // Malformed intent must be durably dead-lettered, published, then ACKed.
    let invalid_intent_id = ids.next().expect("invalid intent id");
    let invalid_envelope = json!({
        "version": 2,
        "event_type": "notification.offline_push",
        "intent_id": invalid_intent_id.to_string(),
        "created_at": Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        "data": {
            "message_id": eligible_message.to_string(),
            "room_id": primary_room.to_string(),
            "room_seq": eligible_seq,
            "sender_id": sender.id.to_string(),
            "target_user_id": target.id.to_string(),
            "target_platforms": ["android", "ios", "web"],
            "room_acl_version": room_acl_version(&collab_db, primary_room).await,
            "offline_push": {
                "title": "Task 9.5 title",
                "desc": "Task 9.5 desc",
                "ex": "{\"test\":true}",
                "ios_push_sound": "default"
            }
        }
    });
    publish_raw(
        &js,
        &intent_subject(shard_for_room(primary_room, TEST_SHARDS)),
        invalid_envelope,
        &format!("task95-malformed-{invalid_intent_id}"),
    )
    .await;
    let invalid_dead_letter =
        wait_dead_letter_by_reason(&notifications_db, INVALID_INTENT_CODE, &mut worker).await;
    assert!(invalid_dead_letter.source_id.get() > 0);
    assert_safe_snapshot(&invalid_dead_letter.payload_snapshot);
    assert_eq!(invalid_dead_letter.source_type, "intent");
    assert_eq!(invalid_dead_letter.reason_code, INVALID_INTENT_CODE);
    assert_eq!(invalid_dead_letter.state, "open");
    let invalid_intent_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notification_intents WHERE intent_id = $1")
            .bind(invalid_intent_id)
            .fetch_one(&notifications_db)
            .await
            .expect("invalid intent lookup");
    assert_eq!(invalid_intent_rows, 0);
    wait_intent_stream_empty(&setup_js, &mut worker).await;

    // Dependency failure is not treated as an allow: the tasks remain pending
    // until the bounded precheck window ends, then the intent fails/DLQs.
    let (dependency_message, dependency_seq) = send_persisted_for(
        &client,
        &collab_base,
        &sender,
        primary_room,
        &collab_db,
        &mut persist,
    )
    .await;
    stop_worker(&mut worker, &mut notifications_redis).await;
    let dependency_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target.id,
        primary_room,
        dependency_message,
        dependency_seq,
        &["android", "ios", "web"],
        &collab_db,
    )
    .await;
    let wrong_realtime = required("SYNCWAVE_TEST_REALTIME_IDENTITY_TOKEN");
    let mut dependency_worker = ManagedChild::spawn(
        "notifications-worker-dependency-failure",
        notifications_worker_binary(),
        &worker_env(SHORT_WINDOW_MS, DEPENDENCY_INSTANCE, Some(&wrong_realtime)),
    );
    wait_worker_owned(
        &mut dependency_worker,
        &mut notifications_redis,
        TEST_SHARDS,
    )
    .await;
    let dependency_row = wait_intent_state(
        &notifications_db,
        dependency_message,
        target.id,
        "received",
        &mut dependency_worker,
    )
    .await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(
        find_intent(&notifications_db, dependency_message, target.id)
            .await
            .expect("dependency intent during failure")
            .state,
        "received",
        "dependency failure must not be treated as a successful precheck"
    );
    wait_intent_state(
        &notifications_db,
        dependency_message,
        target.id,
        "failed",
        &mut dependency_worker,
    )
    .await;
    assert_eq!(dependency_row.intent_id, dependency_intent);
    assert_skipped_tasks(
        &task_rows(&notifications_db, dependency_intent).await,
        3,
        TIMEOUT_CODE,
    );
    let dependency_dlq = wait_dead_letter_by_source(
        &notifications_db,
        dependency_intent,
        TIMEOUT_CODE,
        &mut dependency_worker,
    )
    .await;
    assert_eq!(dependency_dlq.source_id, dependency_intent);
    assert_safe_snapshot(&dependency_dlq.payload_snapshot);
    stop_worker(&mut dependency_worker, &mut notifications_redis).await;

    // Pending message exceeding the bounded window fails and is published to
    // the real NATS DLQ stream; no provider attempt is made.
    persist.kill();
    let timeout_message =
        send_accepted(&client, &collab_base, sender.token("web"), timeout_room).await;
    let timeout_seq = wait_prepare_seq(&mut collab_redis, timeout_message, &mut transfer).await;
    let timeout_intent = channel_publish_intent(
        &js,
        &ids,
        &sender,
        target_timeout.id,
        timeout_room,
        timeout_message,
        timeout_seq,
        &["web"],
        &collab_db,
    )
    .await;
    let mut timeout_worker = ManagedChild::spawn(
        "notifications-worker-timeout",
        notifications_worker_binary(),
        &worker_env(SHORT_WINDOW_MS, TIMEOUT_INSTANCE, None),
    );
    wait_worker_owned(&mut timeout_worker, &mut notifications_redis, TEST_SHARDS).await;
    wait_intent_state(
        &notifications_db,
        timeout_message,
        target_timeout.id,
        "received",
        &mut timeout_worker,
    )
    .await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(
        find_intent(&notifications_db, timeout_message, target_timeout.id)
            .await
            .expect("timeout intent")
            .state,
        "received",
        "pending message must remain pending before its bounded window expires"
    );
    wait_intent_state(
        &notifications_db,
        timeout_message,
        target_timeout.id,
        "failed",
        &mut timeout_worker,
    )
    .await;
    assert_skipped_tasks(
        &task_rows(&notifications_db, timeout_intent).await,
        1,
        TIMEOUT_CODE,
    );
    let timeout_dlq = wait_dead_letter_by_source(
        &notifications_db,
        timeout_intent,
        TIMEOUT_CODE,
        &mut timeout_worker,
    )
    .await;
    assert_eq!(timeout_dlq.source_id, timeout_intent);
    assert_safe_snapshot(&timeout_dlq.payload_snapshot);
    wait_intent_stream_empty(&setup_js, &mut timeout_worker).await;
    let dlq_messages = read_dlq_messages(&setup_js).await;
    assert!(
        dlq_messages.iter().any(|message| {
            message["reason"].as_str() == Some(TIMEOUT_CODE)
                && message["source_id"].as_str() == Some(timeout_intent.to_string().as_str())
        }),
        "real NATS DLQ must contain the timed-out intent summary"
    );
    assert!(
        dlq_messages
            .iter()
            .any(|message| { message["reason"].as_str() == Some(INVALID_INTENT_CODE) }),
        "real NATS DLQ must contain the malformed intent summary"
    );
    for message in &dlq_messages {
        assert!(
            !message.to_string().contains(SECRET_BODY),
            "NATS DLQ payload must not contain message content"
        );
    }
    let attempts: i64 = sqlx::query_scalar("SELECT count(*) FROM notification_attempts")
        .fetch_one(&notifications_db)
        .await
        .expect("count real attempts");
    assert_eq!(
        attempts, 0,
        "precheck-focused regression keeps provider dispatch paused"
    );
    stop_worker(&mut timeout_worker, &mut notifications_redis).await;

    notifications_db.close().await;
    collab_db.close().await;
}
