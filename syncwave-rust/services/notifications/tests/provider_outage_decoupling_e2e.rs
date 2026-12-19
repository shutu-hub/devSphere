#![cfg(feature = "integration")]

//! Task 9.9: a real message send, sequence, persistence and online Push must
//! continue while the configured Notifications provider endpoint is
//! unavailable. The Notifications worker, message workers, realtime-push and
//! the stack Gateway all run as real processes against PostgreSQL, Redis, NATS
//! and Identity/Collaboration.

use futures_util::{SinkExt, StreamExt};
use redis::aio::MultiplexedConnection;
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, FromRow, PgPool};
use std::{
    collections::BTreeMap,
    env,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tokio::{task::JoinHandle, time::sleep};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        client::IntoClientRequest, http::HeaderValue, Error as WsError, Message as WsMessage,
    },
};
use url::Url;

const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const WAIT_TIMEOUT: Duration = Duration::from_secs(40);
const FRAME_TIMEOUT: Duration = Duration::from_secs(25);
const MESSAGE_COUNT: usize = 3;
const TEST_ID_INSTANCE: u16 = 6801;
const NOTIFICATIONS_INSTANCE: u16 = 6470;
const MSG_TRANSFER_INSTANCE: u16 = 6610;
const MSG_PERSIST_INSTANCE: u16 = 6611;
const PUSH_INSTANCE: u16 = 6320;
const JPUSH_APP_KEY: &str = "task99-jpush-app";
const JPUSH_MASTER_SECRET: &str = "task99-jpush-secret";
const JPUSH_PUSH_INTENT: &str = "intent:#Intent;end";
const OWNER_TTL_MS: u64 = 9_000;
const OWNER_HEARTBEAT_MS: u64 = 3_000;
const TASK_LEASE_MS: u64 = 3_000;
const HTTP_TIMEOUT_MS: u64 = 1_500;
const TASK_INITIAL_BACKOFF_MS: u64 = 30_000;
const TASK_MAX_BACKOFF_MS: u64 = 60_000;
const TASK_DISPATCH_INTERVAL_MS: u64 = 100;
const PRECHECK_WINDOW_MS: u64 = 120_000;
const SWEEP_INTERVAL_MS: u64 = 250;

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required task-9.9 env {name}"))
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
        "missing prebuilt binary {}; run the real service-bin build before this test",
        binary.display()
    );
    binary
}

fn free_unused_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .expect("bind an ephemeral outage port")
        .local_addr()
        .expect("outage port address")
        .port()
}

fn shard_for_room(room_id: SnowflakeId, shards: u32) -> u32 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in room_id.to_string().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % u64::from(shards.max(1))) as u32
}

fn message_owner_key(stage: &str, shard: u32) -> String {
    format!("syncwave:message:owner:{stage}:{shard}")
}

fn notification_owner_key(shard: u32) -> String {
    format!("syncwave:notification:owner:{shard}")
}

fn redis_url_for_user(template: &str, user: &str, password: &str) -> String {
    let url = Url::parse(template).expect("valid stack Redis URL");
    let host = url.host_str().expect("stack Redis host");
    let port = url.port().unwrap_or(6379);
    format!("redis://{user}:{password}@{host}:{port}/")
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
        .unwrap_or_else(|error| panic!("{label}: request {url} failed: {error}"));
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .unwrap_or_else(|error| panic!("{label}: read response from {url} failed: {error}"));
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    if status != expected {
        let code = value
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("-");
        panic!("{label} failed with status {status} (code {code})");
    }
    value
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

struct PlatformSession {
    access_token: String,
    session_id: SnowflakeId,
    device_id: SnowflakeId,
}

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
    let username = unique("nt99_");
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
                    "name": format!("task99-{platform}-{index}-{}", &random_correlation_id()[..8]),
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
        let entry = list["sessions"]
            .as_array()
            .expect("real session list array")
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

async fn insert_jpush_token(
    db: &PgPool,
    ids: &IdGenerator,
    user: &TestUser,
    platform: &str,
) -> SnowflakeId {
    let session = user.session(platform);
    let token_id = ids.next().expect("test push token id");
    let token = format!("task99-jpush-{}", token_id.get());
    let mut token_hash = [0x99u8; 32];
    token_hash[..8].copy_from_slice(&token_id.get().to_be_bytes());
    sqlx::query(
        "INSERT INTO push_tokens \
             (token_id, user_id, device_id, session_id, platform, provider, token, token_hash, state) \
         VALUES ($1, $2, $3, $4, $5, 'jpush', $6, $7, 'active')",
    )
    .bind(token_id)
    .bind(user.id)
    .bind(session.device_id)
    .bind(session.session_id)
    .bind(platform)
    .bind(token)
    .bind(&token_hash[..])
    .execute(db)
    .await
    .expect("insert real push token fixture");
    token_id
}

async fn send_accepted(
    client: &Client,
    collab_base: &str,
    token: &str,
    room_id: SnowflakeId,
    content: &str,
) -> (SnowflakeId, String) {
    let client_msg_id = unique("task99-");
    let response = http_json(
        client,
        Method::POST,
        format!(
            "{}/v1/rooms/{room_id}/messages",
            collab_base.trim_end_matches('/')
        ),
        Some(token),
        Some(json!({
            "client_msg_id": client_msg_id,
            "content_type": "text/plain",
            "content": content
        })),
        "send real message during provider outage",
        StatusCode::OK,
    )
    .await;
    assert!(
        response.get("room_seq").is_none(),
        "accepted ACK must not expose room_seq"
    );
    (snowflake(&response["message_id"]), client_msg_id)
}

#[derive(FromRow)]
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

struct ManagedChild {
    label: &'static str,
    child: Child,
}

impl ManagedChild {
    fn spawn(label: &'static str, binary: &Path, env_map: BTreeMap<String, String>) -> Self {
        let mut command = Command::new(binary);
        command.env_clear();
        for name in ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"] {
            if let Ok(value) = env::var(name) {
                command.env(name, value);
            }
        }
        command.envs(env_map);
        command.stdout(Stdio::inherit()).stderr(Stdio::inherit());
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label} ({}): {error}", binary.display()));
        Self { label, child }
    }

    fn assert_running(&mut self) {
        if let Some(status) = self.child.try_wait().expect("poll child") {
            panic!("{} exited early: {status}", self.label);
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn message_worker_env(
    worker_id: &str,
    instance: u16,
    shards: u32,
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
    env_map.insert("SYNCWAVE_MESSAGE_SHARDS".into(), shards.to_string());
    env_map.insert("SYNCWAVE_MESSAGE_SHARD_START".into(), "0".into());
    env_map.insert("SYNCWAVE_MESSAGE_SHARD_END".into(), shards.to_string());
    env_map.insert(
        "SYNCWAVE_MESSAGE_WORKER_ID".into(),
        format!("{worker_id}-{}", &random_correlation_id()[..12]),
    );
    env_map.insert("SYNCWAVE_MESSAGE_OWNER_TTL_MS".into(), "10000".into());
    env_map.insert("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS".into(), "2000".into());
    env_map.insert(
        "SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(),
        instance.to_string(),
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
    env_map.insert("RUST_LOG".into(), "info".into());
    env_map
}

fn push_worker_env(shards: u32) -> BTreeMap<String, String> {
    let redis_template = required("SYNCWAVE_TEST_COLLABORATION_REDIS_URL");
    let redis_password = required("REDIS_REALTIME_PUSH_PASSWORD");
    BTreeMap::from([
        (
            "SYNCWAVE_NATS_URL".into(),
            required("SYNCWAVE_TEST_NATS_URL"),
        ),
        (
            "SYNCWAVE_MESSAGE_PUSH_NATS_USER".into(),
            "realtime-push".into(),
        ),
        (
            "SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD".into(),
            required("SYNCWAVE_TEST_NATS_REALTIME_PUSH_PASSWORD"),
        ),
        (
            "SYNCWAVE_MESSAGE_REDIS_URL".into(),
            redis_url_for_user(&redis_template, "realtime-push", &redis_password),
        ),
        (
            "SYNCWAVE_COLLABORATION_INTERNAL_URL".into(),
            required("SYNCWAVE_TEST_COLLABORATION_URL"),
        ),
        (
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN".into(),
            required("SYNCWAVE_TEST_COLLABORATION_REALTIME_TOKEN"),
        ),
        ("SYNCWAVE_MESSAGE_SHARDS".into(), shards.to_string()),
        ("SYNCWAVE_MESSAGE_SHARD_START".into(), "0".into()),
        ("SYNCWAVE_MESSAGE_SHARD_END".into(), shards.to_string()),
        ("SYNCWAVE_MEMBERSHIP_CACHE_MS".into(), "100".into()),
        ("SYNCWAVE_MESSAGE_OWNER_TTL_MS".into(), "5000".into()),
        ("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS".into(), "1000".into()),
        ("SYNCWAVE_MESSAGE_PUSH_MAX_ATTEMPTS".into(), "3".into()),
        (
            "SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(),
            PUSH_INSTANCE.to_string(),
        ),
        ("RUST_LOG".into(), "info".into()),
    ])
}

fn notifications_worker_env(shards: u32, jpush_url: &str) -> BTreeMap<String, String> {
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
        NOTIFICATIONS_INSTANCE.to_string(),
    );
    env_map.insert("SYNCWAVE_MESSAGE_SHARDS".into(), shards.to_string());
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
        required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_TOKEN"),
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
        PRECHECK_WINDOW_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_SWEEP_INTERVAL_MS".into(),
        SWEEP_INTERVAL_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_HTTP_TIMEOUT_MS".into(),
        HTTP_TIMEOUT_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_TASK_MAX_ATTEMPTS".into(),
        "3".into(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_TASK_INITIAL_BACKOFF_MS".into(),
        TASK_INITIAL_BACKOFF_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_TASK_MAX_BACKOFF_MS".into(),
        TASK_MAX_BACKOFF_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_TASK_LEASE_MS".into(),
        TASK_LEASE_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS".into(),
        TASK_DISPATCH_INTERVAL_MS.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS".into(),
        "jpush".into(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_URL".into(),
        jpush_url.to_string(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_JPUSH_APP_KEY".into(),
        JPUSH_APP_KEY.into(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_JPUSH_MASTER_SECRET".into(),
        JPUSH_MASTER_SECRET.into(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_INTENT".into(),
        JPUSH_PUSH_INTENT.into(),
    );
    env_map.insert(
        "SYNCWAVE_NOTIFICATIONS_IOS_PUSH_PRODUCTION".into(),
        "false".into(),
    );
    env_map.insert("RUST_LOG".into(), "info".into());
    env_map
}

async fn wait_owner_key(
    redis: &mut MultiplexedConnection,
    key: &str,
    worker: &mut ManagedChild,
    description: &str,
) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let value: Option<String> = redis::cmd("GET")
            .arg(key)
            .query_async(redis)
            .await
            .unwrap_or_else(|_| panic!("read real Redis key for {description}"));
        if value.is_some() {
            return;
        }
        if Instant::now() >= deadline {
            panic!("{description} did not acquire real shard ownership: {key}");
        }
        sleep(Duration::from_millis(50)).await;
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
    let (mut ws, response) =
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
    let label = format!("task99-receiver-{}", user.id);
    let task = tokio::spawn(async move {
        loop {
            match ws.next().await {
                Some(Ok(WsMessage::Text(text))) => {
                    if let Ok(value) = serde_json::from_str::<Value>(&text) {
                        reader_frames.lock().expect("ws frames").push(value);
                    }
                }
                Some(Ok(WsMessage::Binary(bytes))) => {
                    if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                        reader_frames.lock().expect("ws frames").push(value);
                    }
                }
                Some(Ok(WsMessage::Ping(payload))) => {
                    if ws.send(WsMessage::Pong(payload)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(WsMessage::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            }
        }
    });
    let ws_client = WsClient {
        label,
        frames,
        task,
    };
    wait_for_frame(&ws_client, "connection.ready", |frame| {
        frame["type"].as_str() == Some("connection.ready")
    })
    .await;
    ws_client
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

async fn wait_receiver_foreground(client: &Client, realtime_base: &str, receiver: &TestUser) {
    let token = required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_TOKEN");
    let session = receiver.session("web");
    let body = json!({
        "targets": [{
            "user_id": receiver.id.to_string(),
            "device_id": session.device_id.to_string(),
            "session_id": session.session_id.to_string(),
            "platform": "web"
        }]
    });
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let response = http_json(
            client,
            Method::POST,
            format!(
                "{}/internal/v1/presence/notification-targets",
                realtime_base.trim_end_matches('/')
            ),
            Some(&token),
            Some(body.clone()),
            "read real receiver presence",
            StatusCode::OK,
        )
        .await;
        let target = &response["targets"][0];
        if target["online"].as_bool() == Some(true) && target["foreground"].as_bool() == Some(true)
        {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "online receiver was not foreground within {WAIT_TIMEOUT:?}: online={:?} foreground={:?}",
                target["online"], target["foreground"]
            );
        }
        sleep(Duration::from_millis(100)).await;
    }
}

#[derive(FromRow)]
struct NotificationFailureRow {
    attempt_number: i32,
    result_class: Option<String>,
    error_code: Option<String>,
    provider_code: Option<String>,
    intent_state: String,
    task_state: String,
    task_attempts: i32,
}

async fn wait_provider_failure(
    db: &PgPool,
    message_id: SnowflakeId,
    target_user_id: SnowflakeId,
    worker: &mut ManagedChild,
) -> NotificationFailureRow {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let row: Option<NotificationFailureRow> = sqlx::query_as(
            "SELECT a.attempt_number, a.result_class, a.error_code, a.provider_code, \
                    i.state AS intent_state, t.state AS task_state, t.attempts AS task_attempts \
             FROM notification_attempts a \
             JOIN notification_tasks t ON t.task_id = a.task_id \
             JOIN notification_intents i ON i.intent_id = t.intent_id \
             WHERE i.message_id = $1 AND i.target_user_id = $2 \
             ORDER BY a.attempt_number LIMIT 1",
        )
        .bind(message_id)
        .bind(target_user_id)
        .fetch_optional(db)
        .await
        .expect("read real notification attempt");
        if let Some(row) = row.filter(|row| row.result_class.is_some()) {
            return row;
        }
        if Instant::now() >= deadline {
            let intent_state: Option<String> = sqlx::query_scalar(
                "SELECT state FROM notification_intents \
                 WHERE message_id = $1 AND target_user_id = $2 \
                 ORDER BY received_at DESC LIMIT 1",
            )
            .bind(message_id)
            .bind(target_user_id)
            .fetch_optional(db)
            .await
            .expect("read real notification intent state");
            panic!(
                "provider failure for message {message_id} target {target_user_id} was not recorded; intent_state={intent_state:?}"
            );
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_provider_retry_tasks(
    db: &PgPool,
    target_user_id: SnowflakeId,
    expected: i64,
    worker: &mut ManagedChild,
) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM notification_tasks t \
             JOIN notification_intents i ON i.intent_id = t.intent_id \
             WHERE i.target_user_id = $1 AND t.provider = 'jpush' \
               AND t.state = 'retry_wait'",
        )
        .bind(target_user_id)
        .fetch_one(db)
        .await
        .expect("count real notification retry_wait tasks");
        if count >= expected {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "offline target {target_user_id} only reached {count}/{expected} retry_wait notification tasks"
            );
        }
        sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_outage_does_not_block_message_acceptance_persistence_or_online_push() {
    let identity_base = required("SYNCWAVE_TEST_IDENTITY_URL");
    let collab_base = required("SYNCWAVE_TEST_COLLABORATION_URL");
    let realtime_base = required("SYNCWAVE_TEST_REALTIME_URL");
    let notifications_db =
        connect_postgres(&required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL")).await;
    let collab_db = connect_postgres(&required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL")).await;
    let mut collab_redis = connect_redis(&required("SYNCWAVE_TEST_COLLABORATION_REDIS_URL")).await;
    let mut notifications_redis =
        connect_redis(&required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL")).await;
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client");
    wait_health_ready(&client, &identity_base).await;
    wait_health_ready(&client, &collab_base).await;
    wait_health_ready(&client, &realtime_base).await;

    let shards: u32 = required("SYNCWAVE_TEST_COLLABORATION_SHARDS")
        .parse()
        .expect("collaboration shard count");
    assert_eq!(
        shards, 16,
        "task-9.9 exercise expects the stack's 16 shards"
    );

    let ids =
        IdGenerator::new(IdNamespace::Test, TEST_ID_INSTANCE).expect("test Snowflake generator");
    let sender = create_user(&client, &identity_base, &["web"]).await;
    let receiver = create_user(&client, &identity_base, &["web"]).await;
    let target = create_user(&client, &identity_base, &["ios"]).await;
    make_friends(
        &client,
        &collab_base,
        sender.token("web"),
        receiver.token("web"),
        receiver.id,
    )
    .await;
    make_friends(
        &client,
        &collab_base,
        sender.token("web"),
        target.token("ios"),
        target.id,
    )
    .await;
    let room_id = create_group(
        &client,
        &collab_base,
        sender.token("web"),
        &unique("task99-decoupling-"),
        &[receiver.id, target.id],
    )
    .await;
    insert_jpush_token(&notifications_db, &ids, &target, "ios").await;
    let room_shard = shard_for_room(room_id, shards);

    let outage_port = free_unused_port();
    let jpush_url = format!("http://127.0.0.1:{outage_port}/v3/push");
    eprintln!("task-9.9 step: provider endpoint unavailable at a closed local port");

    let mut transfer = ManagedChild::spawn(
        "task99-collaboration-msgtransfer",
        &target_binary("collaboration-msgtransfer"),
        message_worker_env("task99-transfer", MSG_TRANSFER_INSTANCE, shards, true),
    );
    let mut persist = ManagedChild::spawn(
        "task99-collaboration-msgpersist",
        &target_binary("collaboration-msgpersist"),
        message_worker_env("task99-persist", MSG_PERSIST_INSTANCE, shards, false),
    );
    let mut push = ManagedChild::spawn(
        "task99-realtime-push",
        &target_binary("realtime-push"),
        push_worker_env(shards),
    );
    let mut notifications = ManagedChild::spawn(
        "task99-notifications-worker",
        &PathBuf::from(env!("CARGO_BIN_EXE_notifications-worker")),
        notifications_worker_env(shards, &jpush_url),
    );
    wait_owner_key(
        &mut collab_redis,
        &message_owner_key("seq", room_shard),
        &mut transfer,
        "message transfer worker",
    )
    .await;
    wait_owner_key(
        &mut collab_redis,
        &message_owner_key("push", room_shard),
        &mut push,
        "realtime push worker",
    )
    .await;
    wait_owner_key(
        &mut collab_redis,
        &message_owner_key("persist", room_shard),
        &mut persist,
        "message persist worker",
    )
    .await;
    wait_owner_key(
        &mut notifications_redis,
        &notification_owner_key(room_shard),
        &mut notifications,
        "notifications worker",
    )
    .await;
    eprintln!("task-9.9 step: all real message, online Push and notification workers own shard {room_shard}");

    let receiver_ws = open_ws(&client, &identity_base, &realtime_base, &receiver, "web").await;
    wait_receiver_foreground(&client, &realtime_base, &receiver).await;
    eprintln!("task-9.9 step: online receiver is foreground on the real Gateway");

    let mut messages = Vec::new();
    let (first_id, _) = send_accepted(
        &client,
        &collab_base,
        sender.token("web"),
        room_id,
        "task-9.9 first message",
    )
    .await;
    let first_row = wait_message_row(&collab_db, first_id, &mut persist).await;
    assert_eq!(first_row.room_id, room_id);
    assert_eq!(first_row.sender_id, sender.id);
    wait_for_frame(&receiver_ws, "message.created for first message", |frame| {
        frame["type"].as_str() == Some("message.created")
            && frame["data"]["message_id"].as_str() == Some(first_id.to_string().as_str())
    })
    .await;
    let first_failure =
        wait_provider_failure(&notifications_db, first_id, target.id, &mut notifications).await;
    assert_eq!(first_failure.attempt_number, 1);
    assert_eq!(first_failure.result_class.as_deref(), Some("retryable"));
    assert_eq!(
        first_failure.error_code.as_deref(),
        Some("provider_unavailable")
    );
    assert_eq!(first_failure.provider_code.as_deref(), Some("connect"));
    assert_eq!(first_failure.intent_state, "processed");
    assert_eq!(first_failure.task_state, "retry_wait");
    assert_eq!(first_failure.task_attempts, 1);
    messages.push((first_id, first_row.room_seq));
    eprintln!(
        "task-9.9 step: first message persisted with room_seq={} and notification provider failed (retry_wait)",
        first_row.room_seq
    );

    for index in 2..=MESSAGE_COUNT {
        let (message_id, _) = send_accepted(
            &client,
            &collab_base,
            sender.token("web"),
            room_id,
            &format!("task-9.9 message {index} while provider outage is active"),
        )
        .await;
        let row = wait_message_row(&collab_db, message_id, &mut persist).await;
        assert_eq!(row.room_id, room_id);
        assert_eq!(row.sender_id, sender.id);
        assert_eq!(row.room_seq, first_row.room_seq + (index as i64 - 1));
        wait_for_frame(
            &receiver_ws,
            "message.created during provider outage",
            |frame| {
                frame["type"].as_str() == Some("message.created")
                    && frame["data"]["message_id"].as_str() == Some(message_id.to_string().as_str())
            },
        )
        .await;
        messages.push((message_id, row.room_seq));
        eprintln!(
            "task-9.9 step: message {index} accepted, persisted with room_seq={}, and online-pushed during provider outage",
            row.room_seq
        );
    }

    assert_eq!(messages.len(), MESSAGE_COUNT);
    wait_provider_retry_tasks(
        &notifications_db,
        target.id,
        MESSAGE_COUNT as i64,
        &mut notifications,
    )
    .await;
    let successful_attempts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notification_attempts a \
         JOIN notification_tasks t ON t.task_id = a.task_id \
         JOIN notification_intents i ON i.intent_id = t.intent_id \
         WHERE i.target_user_id = $1 AND a.result_class = 'success'",
    )
    .bind(target.id)
    .fetch_one(&notifications_db)
    .await
    .expect("count successful provider attempts for the offline target");
    assert_eq!(
        successful_attempts, 0,
        "the unavailable provider must not record a successful target attempt"
    );
    let ready_attempts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notification_attempts a \
         JOIN notification_tasks t ON t.task_id = a.task_id \
         JOIN notification_intents i ON i.intent_id = t.intent_id \
         WHERE i.target_user_id = $1 AND a.result_class = 'retryable' \
           AND a.error_code = 'provider_unavailable'",
    )
    .bind(target.id)
    .fetch_one(&notifications_db)
    .await
    .expect("count provider-unavailable attempts for the offline target");
    assert!(
        ready_attempts >= MESSAGE_COUNT as i64,
        "the unavailable provider must have produced one retryable attempt per message"
    );

    drop(receiver_ws);
    eprintln!(
        "task-9.9 step: {MESSAGE_COUNT} messages accepted, persisted and online-pushed while provider outage and retry_wait backlog were active"
    );
    drop(notifications);
    drop(push);
    drop(persist);
    drop(transfer);
}
