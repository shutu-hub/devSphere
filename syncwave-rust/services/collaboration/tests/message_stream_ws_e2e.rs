//! Real WebSocket v5 stream-frame coverage for task 8.13.
//!
//! The test starts the current `collaboration-server`, msgtransfer,
//! msgpersist, `collaboration-stream-terminal`, `realtime-push`, and two
//! `realtime-gateway` processes against real isolated PostgreSQL, Redis, NATS
//! JetStream and Identity. It verifies real stream.chunk/stream.completed
//! delivery across both Gateways, a client reconnect with HTTP stream
//! recovery, and that stream.completed is sent only after the terminal worker
//! commits the final message to PostgreSQL.
//!
//! Task 8.15 extends the same scenario with real active-member history,
//! dual-gateway `/v1/sync` consistency, terminal-content search through the
//! production search worker and HTTP search API, and exact per-client
//! chunk/completion counts to catch duplicate or missing stream frames.
//!
//! Run only in an isolated stack with no other message workers. The test reads
//! the repository's local env files and requires the process environment
//! `SYNCWAVE_POSTGRES_URL` to point at the isolated Collaboration database.

use chrono::{DateTime, Utc};
use futures_util::{SinkExt, StreamExt};
use redis::aio::MultiplexedConnection;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, FromRow, PgPool};
use std::{
    collections::BTreeMap,
    env,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_collaboration::message_pipeline::{owner_key, MessageStage};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};
use tokio::{sync::oneshot, task::JoinHandle};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        client::IntoClientRequest, http::HeaderValue, Error as WsError, Message as WsMessage,
    },
};
use url::Url;

const TOTAL_SHARDS: u32 = 16;
const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const WORKER_READY_TIMEOUT: Duration = Duration::from_secs(60);
const TEST_TIMEOUT: Duration = Duration::from_secs(45);
const STREAM_INITIAL: &str =
    "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}";

const SERVER_SNOWFLAKE_INSTANCE: u16 = 6540;
const MSGTRANSFER_SNOWFLAKE_INSTANCE: u16 = 6541;
const MSGPERSIST_SNOWFLAKE_INSTANCE: u16 = 6542;
const TERMINAL_SNOWFLAKE_INSTANCE: u16 = 6543;
const GATEWAY_A_SNOWFLAKE_INSTANCE: u16 = 6544;
const GATEWAY_B_SNOWFLAKE_INSTANCE: u16 = 6545;

fn rust_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_env(files: &[&str]) -> BTreeMap<String, String> {
    let root = rust_root();
    let mut values = BTreeMap::new();
    for file in files {
        let path = root.join(file);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("read local env file {} failed: {error}", path.display())
        });
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .unwrap_or_else(|| panic!("malformed local env line in {}", path.display()));
            values.insert(key.trim().to_owned(), value.to_owned());
        }
    }
    values
}

fn required<'a>(env_map: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    env_map
        .get(key)
        .map(String::as_str)
        .unwrap_or_else(|| panic!("missing required local env key {key}"))
}

fn service_env(files: &[&str], overrides: &[(&str, String)]) -> BTreeMap<String, String> {
    let mut values = load_env(files);
    for (key, value) in overrides {
        values.insert((*key).to_owned(), value.clone());
    }
    values
}

fn apply_isolated_urls(env_map: &mut BTreeMap<String, String>) {
    env_map.insert("SYNCWAVE_NATS_URL".into(), "nats://nats:4222".into());
    env_map.insert(
        "SYNCWAVE_IDENTITY_INTERNAL_URL".into(),
        "http://identity:17001".into(),
    );
    env_map.insert(
        "SYNCWAVE_FILES_INTERNAL_URL".into(),
        "http://files-server:17005".into(),
    );
}

fn apply_pg_override(env_map: &mut BTreeMap<String, String>) {
    let url = env::var("SYNCWAVE_POSTGRES_URL")
        .expect("set SYNCWAVE_POSTGRES_URL to the isolated Collaboration runtime database");
    assert!(
        url.contains("syncwave_collaboration"),
        "isolated Collaboration PostgreSQL URL is required"
    );
    env_map.insert("SYNCWAVE_POSTGRES_URL".into(), url);
}

fn runtime_env() -> BTreeMap<String, String> {
    let mut env_map = service_env(&[".env", "collaboration.local.env"], &[]);
    apply_isolated_urls(&mut env_map);
    apply_pg_override(&mut env_map);
    env_map
}

fn server_env(port: u16) -> BTreeMap<String, String> {
    let mut env_map = service_env(
        &[".env", "collaboration.local.env"],
        &[
            ("SYNCWAVE_BIND", format!("127.0.0.1:{port}")),
            ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
            (
                "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
                SERVER_SNOWFLAKE_INSTANCE.to_string(),
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN",
                format!("stream-ws-social-{}{}", unique_suffix(), unique_suffix()),
            ),
            ("RUST_LOG", "info".to_owned()),
        ],
    );
    apply_isolated_urls(&mut env_map);
    apply_pg_override(&mut env_map);
    env_map
}

fn message_worker_env(
    file: &str,
    label: &str,
    snowflake_instance: u16,
) -> BTreeMap<String, String> {
    let mut env_map = service_env(
        &[".env", file],
        &[
            ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
            ("SYNCWAVE_MESSAGE_SHARD_START", "0".to_string()),
            ("SYNCWAVE_MESSAGE_SHARD_END", TOTAL_SHARDS.to_string()),
            (
                "SYNCWAVE_MESSAGE_WORKER_ID",
                format!("{label}-{}", unique_suffix()),
            ),
            ("SYNCWAVE_MESSAGE_OWNER_TTL_MS", "10000".to_string()),
            ("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS", "2000".to_string()),
            (
                "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
                snowflake_instance.to_string(),
            ),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    apply_pg_override(&mut env_map);
    env_map
}

fn terminal_worker_env() -> BTreeMap<String, String> {
    let mut env_map = service_env(
        &[".env", "collaboration.local.env"],
        &[
            ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
            (
                "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
                TERMINAL_SNOWFLAKE_INSTANCE.to_string(),
            ),
            ("SYNCWAVE_STREAM_TERMINAL_POLL_MS", "50".to_string()),
            ("SYNCWAVE_STREAM_TERMINAL_RETRY_BASE_MS", "1000".to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    apply_pg_override(&mut env_map);
    env_map
}

fn search_worker_env() -> BTreeMap<String, String> {
    let mut env_map = runtime_env();
    env_map.insert("SYNCWAVE_SEARCH_POLL_MS".into(), "25".into());
    env_map.insert("SYNCWAVE_SEARCH_RETRY_BASE_MS".into(), "100".into());
    env_map.insert("RUST_LOG".into(), "info".into());
    env_map
}

fn push_worker_env(server_url: &str) -> BTreeMap<String, String> {
    let mut env_map = service_env(
        &[".env", "message-push.local.env"],
        &[
            ("SYNCWAVE_COLLABORATION_INTERNAL_URL", server_url.to_owned()),
            ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
            ("SYNCWAVE_MESSAGE_SHARD_START", "0".to_string()),
            ("SYNCWAVE_MESSAGE_SHARD_END", TOTAL_SHARDS.to_string()),
            ("SYNCWAVE_MESSAGE_OWNER_TTL_MS", "10000".to_string()),
            ("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS", "2000".to_string()),
            ("SYNCWAVE_MEMBERSHIP_CACHE_MS", "100".to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    apply_isolated_urls(&mut env_map);
    env_map
}

fn gateway_env(
    port: u16,
    node_id: &str,
    snowflake_instance: u16,
    server_url: &str,
) -> BTreeMap<String, String> {
    let mut env_map = service_env(
        &[".env", "realtime.local.env"],
        &[
            ("SYNCWAVE_BIND", format!("127.0.0.1:{port}")),
            ("SYNCWAVE_NODE_ID", node_id.to_owned()),
            (
                "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
                snowflake_instance.to_string(),
            ),
            ("SYNCWAVE_COLLABORATION_INTERNAL_URL", server_url.to_owned()),
            ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    apply_isolated_urls(&mut env_map);
    env_map
}

fn unique_suffix() -> String {
    let suffix = random_correlation_id();
    suffix[..12].to_string()
}

fn unique(prefix: &str) -> String {
    format!("{prefix}{}", unique_suffix())
}

fn snowflake(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake id")
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .expect("bind free port")
        .local_addr()
        .expect("free port address")
        .port()
}

fn http_client() -> Client {
    Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("real HTTP client")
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
        "missing prebuilt binary {}; run `cargo build -p syncwave-realtime --bins --locked` before this test",
        binary.display()
    );
    binary
}

struct ChildGuard {
    label: String,
    child: Option<Child>,
}

impl ChildGuard {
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
            return;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                self.child = None;
                panic!(
                    "{} exited before the stream websocket test completed: {status}",
                    self.label
                );
            }
            Ok(None) => {}
            Err(error) => panic!("waiting for {} failed: {error}", self.label),
        }
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn wait_http_ready(client: &Client, port: u16, child: &mut ChildGuard) {
    let url = format!("http://127.0.0.1:{port}/health/ready");
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        child.assert_running();
        if let Ok(response) = client.get(&url).send().await {
            if response.status().is_success() {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("{} did not become ready in time", child.label);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn wait_for_workers(redis_url: &str, children: &mut [ChildGuard]) -> MultiplexedConnection {
    let client = redis::Client::open(redis_url).expect("open realtime-push Redis URL");
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .expect("connect realtime-push Redis");
    let deadline = Instant::now() + WORKER_READY_TIMEOUT;
    loop {
        for child in children.iter_mut() {
            child.assert_running();
        }
        let mut missing = Vec::new();
        for shard in 0..TOTAL_SHARDS {
            for stage in [MessageStage::Seq, MessageStage::Push, MessageStage::Persist] {
                let key = owner_key(stage, shard);
                let value: Option<String> = redis::cmd("GET")
                    .arg(&key)
                    .query_async(&mut connection)
                    .await
                    .expect("read real worker ownership key");
                if value.is_none() {
                    missing.push(key);
                }
            }
        }
        if missing.is_empty() {
            return connection;
        }
        if Instant::now() >= deadline {
            panic!(
                "message workers did not acquire all shard ownership keys; missing={}",
                missing.join(",")
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

struct TestUser {
    id: SnowflakeId,
    tokens: [String; 2],
}

async fn identity_user(client: &Client, identity_base: &str, prefix: &str) -> TestUser {
    let username = unique(prefix);
    let register = client
        .post(format!("{identity_base}/v1/auth/register"))
        .json(&json!({"username": username, "password": PASSWORD}))
        .send()
        .await
        .expect("real Identity register");
    assert_eq!(register.status(), StatusCode::CREATED);

    let mut tokens = Vec::new();
    let mut user_id = None;
    for session in 1..=2 {
        let login = client
            .post(format!("{identity_base}/v1/auth/login"))
            .json(&json!({
                "username": username,
                "password": PASSWORD,
                "device": {
                    "name": format!("{prefix}-session-{session}"),
                    "platform": "test"
                }
            }))
            .send()
            .await
            .expect("real Identity login");
        assert_eq!(login.status(), StatusCode::OK);
        let body: Value = login.json().await.expect("login JSON");
        let session_user = snowflake(&body["user"]["id"]);
        if let Some(existing) = user_id {
            assert_eq!(existing, session_user);
        } else {
            user_id = Some(session_user);
        }
        tokens.push(
            body["access_token"]
                .as_str()
                .expect("access token")
                .to_owned(),
        );
    }
    TestUser {
        id: user_id.expect("user id"),
        tokens: [tokens[0].clone(), tokens[1].clone()],
    }
}

async fn create_group(
    client: &Client,
    server_base: &str,
    token: &str,
    member: SnowflakeId,
) -> SnowflakeId {
    let response = client
        .post(format!("{server_base}/v1/rooms"))
        .bearer_auth(token)
        .json(&json!({
            "type": "group",
            "name": unique("stream-ws-group-"),
            "member_ids": [member.to_string()],
        }))
        .send()
        .await
        .expect("create real group room");
    let status = response.status();
    let body: Value = response.json().await.expect("room JSON");
    assert_eq!(status, StatusCode::CREATED, "create group failed: {body}");
    snowflake(&body["id"])
}

async fn make_friends(
    client: &Client,
    server_base: &str,
    requester_token: &str,
    target_token: &str,
    target: SnowflakeId,
) {
    let request = client
        .post(format!("{server_base}/v1/contacts/requests"))
        .bearer_auth(requester_token)
        .json(&json!({"target_id": target.to_string()}))
        .send()
        .await
        .expect("create real friend request");
    let status = request.status();
    let body: Value = request.json().await.expect("friend request JSON");
    assert_eq!(status, StatusCode::CREATED, "friend request failed: {body}");
    let request_id = body["request"]["id"]
        .as_str()
        .expect("friend request id")
        .to_owned();
    let accepted = client
        .post(format!(
            "{server_base}/v1/contacts/requests/{request_id}/accept"
        ))
        .bearer_auth(target_token)
        .send()
        .await
        .expect("accept real friend request");
    let status = accepted.status();
    let body: Value = accepted.json().await.expect("friend accept JSON");
    assert_eq!(status, StatusCode::OK, "friend accept failed: {body}");
    assert_eq!(body["friendship_created"], true);
}

async fn issue_ws_ticket(client: &Client, identity_base: &str, token: &str) -> String {
    let response = client
        .post(format!("{identity_base}/v1/auth/ws-ticket"))
        .bearer_auth(token)
        .send()
        .await
        .expect("issue ws ticket");
    let status = response.status();
    let body: Value = response.json().await.expect("ws ticket JSON");
    assert_eq!(status, StatusCode::OK, "issue ws ticket failed: {body}");
    let ticket = body["ticket"]
        .as_str()
        .expect("ws ticket string")
        .to_owned();
    assert!(ticket.starts_with("wst2."));
    ticket
}

async fn send_stream_initial(
    client: &Client,
    server_base: &str,
    token: &str,
    room_id: SnowflakeId,
) -> SnowflakeId {
    let client_msg_id = unique("stream-ws-msg-");
    let response = client
        .post(format!("{server_base}/v1/rooms/{room_id}/messages"))
        .bearer_auth(token)
        .json(&json!({
            "client_msg_id": client_msg_id,
            "content_type": "stream",
            "content": STREAM_INITIAL,
        }))
        .send()
        .await
        .expect("real stream initial send");
    let status = response.status();
    let body: Value = response.json().await.expect("send JSON");
    assert_eq!(status, StatusCode::OK, "stream initial send failed: {body}");
    snowflake(&body["message_id"])
}

async fn append_stream(
    client: &Client,
    server_base: &str,
    token: &str,
    message_id: SnowflakeId,
    start_index: u64,
    packets: &[&str],
    end: bool,
) {
    let response = client
        .post(format!(
            "{server_base}/v1/messages/{message_id}/stream/append"
        ))
        .bearer_auth(token)
        .json(&json!({"start_index": start_index, "packets": packets, "end": end}))
        .send()
        .await
        .expect("real stream append");
    let status = response.status();
    let body: Value = response.json().await.expect("append JSON");
    assert_eq!(status, StatusCode::OK, "stream append failed: {body}");
}

async fn read_stream(
    client: &Client,
    server_base: &str,
    token: &str,
    message_id: SnowflakeId,
) -> Value {
    let response = client
        .get(format!("{server_base}/v1/messages/{message_id}/stream"))
        .bearer_auth(token)
        .send()
        .await
        .expect("real stream read");
    let status = response.status();
    let body: Value = response.json().await.expect("stream read JSON");
    assert_eq!(status, StatusCode::OK, "stream read failed: {body}");
    body
}

async fn history_item(
    client: &Client,
    server_base: &str,
    token: &str,
    room_id: SnowflakeId,
    message_id: SnowflakeId,
) -> Value {
    let response = client
        .get(format!(
            "{server_base}/v1/rooms/{room_id}/messages?limit=10"
        ))
        .bearer_auth(token)
        .send()
        .await
        .expect("real history request");
    let status = response.status();
    let body: Value = response.json().await.expect("history JSON");
    assert_eq!(status, StatusCode::OK, "history read failed: {body}");
    body["items"]
        .as_array()
        .expect("history items array")
        .iter()
        .find(|item| item["id"] == message_id.to_string())
        .cloned()
        .unwrap_or_else(|| panic!("stream message {message_id} missing from history: {body}"))
}

async fn sync_room_summary(
    client: &Client,
    gateway_base: &str,
    token: &str,
    room_id: SnowflakeId,
) -> Value {
    let response = client
        .get(format!("{gateway_base}/v1/sync?limit=100"))
        .bearer_auth(token)
        .send()
        .await
        .expect("real gateway sync request");
    let status = response.status();
    let body: Value = response.json().await.expect("sync JSON");
    assert_eq!(status, StatusCode::OK, "gateway sync failed: {body}");
    body["rooms"]["items"]
        .as_array()
        .expect("sync rooms items array")
        .iter()
        .find(|item| item["id"] == room_id.to_string())
        .cloned()
        .unwrap_or_else(|| panic!("room {room_id} missing from gateway sync: {body}"))
}

async fn wait_for_search_message(
    client: &Client,
    server_base: &str,
    token: &str,
    room_id: SnowflakeId,
    message_id: SnowflakeId,
    query: &str,
    search_worker: &mut ChildGuard,
) -> Value {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        search_worker.assert_running();
        let response = client
            .post(format!("{server_base}/v1/messages/search"))
            .bearer_auth(token)
            .json(&json!({
                "query": query,
                "room_ids": [room_id],
                "limit": 10
            }))
            .send()
            .await
            .expect("real terminal stream search");
        let status = response.status();
        let body: Value = response.json().await.expect("search JSON");
        assert_eq!(status, StatusCode::OK, "search failed: {body}");
        if let Some(item) = body["messages"].as_array().and_then(|items| {
            items
                .iter()
                .find(|item| item["id"] == message_id.to_string())
        }) {
            return item.clone();
        }
        if Instant::now() >= deadline {
            panic!("terminal stream {message_id} was not searchable in time: {body}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[derive(Debug, FromRow)]
struct PersistedStream {
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    content_type: String,
    content: String,
    version: i32,
    created_at: DateTime<Utc>,
    sender_platform: String,
    options: Value,
    at_user_id_list: Vec<i64>,
    at_all: bool,
    attached_info: String,
    ex: String,
    offline_push_info: Option<Value>,
    client_format_version: i32,
}

async fn wait_for_persisted_stream(pool: &PgPool, message_id: SnowflakeId) -> PersistedStream {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        let row: Option<PersistedStream> = sqlx::query_as(
            "SELECT room_seq, sender_id, client_msg_id, content_type, content, version, \
                    created_at, sender_platform, options, at_user_id_list, at_all, \
                    attached_info, ex, offline_push_info, client_format_version \
             FROM messages WHERE id = $1",
        )
        .bind(message_id)
        .fetch_optional(pool)
        .await
        .expect("read real persisted stream");
        if let Some(row) = row {
            if row.content_type == "stream" && row.version == 1 && row.content == STREAM_INITIAL {
                return row;
            }
        }
        if Instant::now() >= deadline {
            panic!("stream message {message_id} was not persisted in time");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn expected_metadata(row: &PersistedStream) -> Value {
    json!({
        "sender_platform": row.sender_platform,
        "options": row.options,
        "at_user_id_list": row.at_user_id_list.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
        "at_all": row.at_all,
        "attached_info": row.attached_info,
        "ex": row.ex,
        "offline_push_info": row.offline_push_info,
        "client_format_version": row.client_format_version,
    })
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

struct StreamWsClient {
    label: String,
    frames: Arc<Mutex<Vec<Value>>>,
    task: JoinHandle<()>,
}

impl Drop for StreamWsClient {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl StreamWsClient {
    fn has_event(&self, event_type: &str, message_id: SnowflakeId) -> bool {
        let message_id = message_id.to_string();
        self.frames
            .lock()
            .expect("ws frame store lock")
            .iter()
            .any(|frame| {
                frame["type"].as_str() == Some(event_type)
                    && frame["data"]["message_id"].as_str() == Some(message_id.as_str())
            })
    }

    fn has_chunk(&self, message_id: SnowflakeId, start_index: u64) -> bool {
        let message_id = message_id.to_string();
        self.frames
            .lock()
            .expect("ws frame store lock")
            .iter()
            .any(|frame| {
                frame["type"].as_str() == Some("stream.chunk")
                    && frame["data"]["message_id"].as_str() == Some(message_id.as_str())
                    && frame["data"]["start_index"].as_u64() == Some(start_index)
            })
    }

    fn chunk_count(&self, message_id: SnowflakeId, start_index: u64) -> usize {
        let message_id = message_id.to_string();
        self.frames
            .lock()
            .expect("ws frame store lock")
            .iter()
            .filter(|frame| {
                frame["type"].as_str() == Some("stream.chunk")
                    && frame["data"]["message_id"].as_str() == Some(message_id.as_str())
                    && frame["data"]["start_index"].as_u64() == Some(start_index)
            })
            .count()
    }

    fn event_count(&self, event_type: &str, message_id: SnowflakeId) -> usize {
        let message_id = message_id.to_string();
        self.frames
            .lock()
            .expect("ws frame store lock")
            .iter()
            .filter(|frame| {
                frame["type"].as_str() == Some(event_type)
                    && frame["data"]["message_id"].as_str() == Some(message_id.as_str())
            })
            .count()
    }

    async fn wait_event<F>(&self, label: &str, predicate: F, timeout: Duration) -> Value
    where
        F: Fn(&Value) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(frame) = self
                .frames
                .lock()
                .expect("ws frame store lock")
                .iter()
                .find(|frame| predicate(frame))
                .cloned()
            {
                return frame;
            }
            if Instant::now() >= deadline {
                panic!("{} did not receive {label} in time", self.label);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn wait_created(&self, message_id: SnowflakeId) -> Value {
        let message_id = message_id.to_string();
        self.wait_event(
            "message.created",
            |frame| {
                frame["type"] == "message.created"
                    && frame["data"]["message_id"].as_str() == Some(message_id.as_str())
            },
            Duration::from_secs(30),
        )
        .await
    }

    async fn wait_chunk(&self, message_id: SnowflakeId, start_index: u64, end: bool) -> Value {
        let message_id = message_id.to_string();
        self.wait_event(
            &format!("stream.chunk start_index={start_index} end={end}"),
            |frame| {
                frame["type"] == "stream.chunk"
                    && frame["data"]["message_id"].as_str() == Some(message_id.as_str())
                    && frame["data"]["start_index"].as_u64() == Some(start_index)
                    && frame["data"]["end"].as_bool() == Some(end)
            },
            Duration::from_secs(30),
        )
        .await
    }

    async fn wait_completed(&self, message_id: SnowflakeId) -> Value {
        let message_id = message_id.to_string();
        self.wait_event(
            "stream.completed",
            |frame| {
                frame["type"] == "stream.completed"
                    && frame["data"]["message_id"].as_str() == Some(message_id.as_str())
            },
            Duration::from_secs(30),
        )
        .await
    }
}

async fn connect_ws(
    label: &str,
    port: u16,
    ticket: &str,
    expected_user_id: SnowflakeId,
) -> StreamWsClient {
    let mut url = Url::parse(&format!("ws://127.0.0.1:{port}/ws")).expect("websocket URL");
    url.query_pairs_mut().append_pair("ticket", ticket);
    let mut request = url
        .as_str()
        .into_client_request()
        .expect("websocket client request");
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static("syncwave.ws.v5"),
    );
    let connect = tokio::time::timeout(Duration::from_secs(10), connect_async(request)).await;
    let (mut socket, response) = match connect {
        Ok(Ok(pair)) => pair,
        Ok(Err(WsError::Http(response))) => panic!(
            "{label} websocket handshake failed with HTTP {}",
            response.status()
        ),
        Ok(Err(_)) => panic!("{label} websocket handshake failed"),
        Err(_) => panic!("{label} websocket handshake timed out"),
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
    let (ready_tx, ready_rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        let mut ready_tx = Some(ready_tx);
        while let Some(message) = socket.next().await {
            match message {
                Ok(WsMessage::Text(text)) => {
                    if let Ok(value) = serde_json::from_str::<Value>(text.as_str()) {
                        if value["type"] == "connection.ready" {
                            if let Some(sender) = ready_tx.take() {
                                let _ = sender.send(value);
                            }
                        } else {
                            reader_frames
                                .lock()
                                .expect("ws frame store lock")
                                .push(value);
                        }
                    }
                }
                Ok(WsMessage::Ping(payload)) => {
                    if socket.send(WsMessage::Pong(payload)).await.is_err() {
                        break;
                    }
                }
                Ok(WsMessage::Close(_)) => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    let ready = tokio::time::timeout(Duration::from_secs(10), ready_rx)
        .await
        .unwrap_or_else(|_| panic!("{label} did not receive connection.ready in time"))
        .unwrap_or_else(|_| panic!("{label} websocket closed before connection.ready"));
    assert_eq!(ready["version"].as_u64(), Some(5));
    assert_eq!(
        ready["user_id"].as_str(),
        Some(expected_user_id.to_string().as_str())
    );
    StreamWsClient {
        label: label.to_owned(),
        frames,
        task,
    }
}

#[allow(clippy::too_many_arguments)]
fn verify_chunk_frame(
    frame: &Value,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    start_index: u64,
    packets: &[&str],
    end: bool,
    room_acl_version: i64,
) {
    assert_eq!(
        sorted_keys(frame),
        vec!["data", "event_id", "type", "version"]
    );
    assert_eq!(frame["type"], "stream.chunk");
    assert_eq!(frame["version"], 5);
    assert_eq!(
        sorted_keys(&frame["data"]),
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
    assert_eq!(frame["data"]["message_id"], message_id.to_string());
    assert_eq!(frame["data"]["room_id"], room_id.to_string());
    assert_eq!(frame["data"]["room_seq"], room_seq);
    assert_eq!(frame["data"]["sender_id"], sender_id.to_string());
    assert_eq!(frame["data"]["start_index"], start_index);
    assert_eq!(frame["data"]["packets"], json!(packets));
    assert_eq!(frame["data"]["end"], end);
    assert_eq!(frame["data"]["room_acl_version"], room_acl_version);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated real PG/Redis/NATS/Identity and starts real server, workers, Push and two Gateways"]
async fn stream_chunk_and_completed_frames_cross_gateway_reconnect() {
    let client = http_client();
    let runtime = runtime_env();
    let identity_base = required(&runtime, "SYNCWAVE_IDENTITY_INTERNAL_URL").to_owned();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(5))
        .connect(required(&runtime, "SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("connect isolated Collaboration PostgreSQL");

    let server_port = free_port();
    let server_url = format!("http://127.0.0.1:{server_port}");
    let mut server = ChildGuard::spawn(
        "collaboration-server",
        env!("CARGO_BIN_EXE_collaboration-server"),
        &server_env(server_port),
    );
    wait_http_ready(&client, server_port, &mut server).await;

    let push_env = push_worker_env(&server_url);
    let push_redis_url = required(&push_env, "SYNCWAVE_MESSAGE_REDIS_URL").to_owned();
    let mut workers = vec![
        ChildGuard::spawn(
            "collaboration-msgtransfer",
            env!("CARGO_BIN_EXE_collaboration-msgtransfer"),
            &message_worker_env(
                "message-seq.local.env",
                "stream-ws-seq",
                MSGTRANSFER_SNOWFLAKE_INSTANCE,
            ),
        ),
        ChildGuard::spawn(
            "collaboration-msgpersist",
            env!("CARGO_BIN_EXE_collaboration-msgpersist"),
            &message_worker_env(
                "message-persist.local.env",
                "stream-ws-persist",
                MSGPERSIST_SNOWFLAKE_INSTANCE,
            ),
        ),
        ChildGuard::spawn("realtime-push", target_binary("realtime-push"), &push_env),
    ];

    let gateway_a_port = free_port();
    let gateway_b_port = free_port();
    let node_a = format!("stream-ws-a-{}", unique_suffix());
    let node_b = format!("stream-ws-b-{}", unique_suffix());
    let mut gateway_a = ChildGuard::spawn(
        "realtime-gateway-a",
        target_binary("realtime-gateway"),
        &gateway_env(
            gateway_a_port,
            &node_a,
            GATEWAY_A_SNOWFLAKE_INSTANCE,
            &server_url,
        ),
    );
    let mut gateway_b = ChildGuard::spawn(
        "realtime-gateway-b",
        target_binary("realtime-gateway"),
        &gateway_env(
            gateway_b_port,
            &node_b,
            GATEWAY_B_SNOWFLAKE_INSTANCE,
            &server_url,
        ),
    );
    wait_http_ready(&client, gateway_a_port, &mut gateway_a).await;
    wait_http_ready(&client, gateway_b_port, &mut gateway_b).await;
    let mut redis_connection = wait_for_workers(&push_redis_url, &mut workers).await;

    let a = identity_user(&client, &identity_base, "streamwsa").await;
    let b = identity_user(&client, &identity_base, "streamwsb").await;
    make_friends(&client, &server_url, &a.tokens[0], &b.tokens[0], b.id).await;
    let room_id = create_group(&client, &server_url, &a.tokens[0], b.id).await;
    let room_acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .expect("read room acl version");

    let ticket_a1 = issue_ws_ticket(&client, &identity_base, &a.tokens[0]).await;
    let ticket_a2 = issue_ws_ticket(&client, &identity_base, &a.tokens[1]).await;
    let ticket_b1 = issue_ws_ticket(&client, &identity_base, &b.tokens[0]).await;
    let ticket_b2 = issue_ws_ticket(&client, &identity_base, &b.tokens[1]).await;
    let client_a1 = connect_ws("A1@gateway-a", gateway_a_port, &ticket_a1, a.id).await;
    let client_a2 = connect_ws("A2@gateway-b", gateway_b_port, &ticket_a2, a.id).await;
    let client_b1 = connect_ws("B1@gateway-a", gateway_a_port, &ticket_b1, b.id).await;
    let client_b2 = connect_ws("B2@gateway-b", gateway_b_port, &ticket_b2, b.id).await;

    let message_id = send_stream_initial(&client, &server_url, &a.tokens[0], room_id).await;
    let persisted = wait_for_persisted_stream(&pool, message_id).await;
    let room_seq = persisted.room_seq;

    client_a1.wait_created(message_id).await;
    client_a2.wait_created(message_id).await;
    client_b1.wait_created(message_id).await;
    client_b2.wait_created(message_id).await;

    append_stream(
        &client,
        &server_url,
        &a.tokens[0],
        message_id,
        0,
        &["Hel"],
        false,
    )
    .await;
    let chunk0 = client_a1.wait_chunk(message_id, 0, false).await;
    verify_chunk_frame(
        &chunk0,
        message_id,
        room_id,
        room_seq,
        a.id,
        0,
        &["Hel"],
        false,
        room_acl_version,
    );
    for peer in [&client_a2, &client_b1, &client_b2] {
        let frame = peer.wait_chunk(message_id, 0, false).await;
        verify_chunk_frame(
            &frame,
            message_id,
            room_id,
            room_seq,
            a.id,
            0,
            &["Hel"],
            false,
            room_acl_version,
        );
    }

    // A2 disconnects from Gateway B. The next chunk is delivered only to the
    // still-connected clients; A2 must later catch up through the HTTP stream
    // state instead of receiving a replay on a new connection.
    drop(client_a2);
    tokio::time::sleep(Duration::from_millis(300)).await;
    append_stream(
        &client,
        &server_url,
        &a.tokens[0],
        message_id,
        1,
        &["lo "],
        false,
    )
    .await;
    for peer in [&client_a1, &client_b1, &client_b2] {
        let frame = peer.wait_chunk(message_id, 1, false).await;
        verify_chunk_frame(
            &frame,
            message_id,
            room_id,
            room_seq,
            a.id,
            1,
            &["lo "],
            false,
            room_acl_version,
        );
    }

    let reconnect_ticket = issue_ws_ticket(&client, &identity_base, &a.tokens[1]).await;
    let client_a2_reconnected = connect_ws(
        "A2-reconnected@gateway-a",
        gateway_a_port,
        &reconnect_ticket,
        a.id,
    )
    .await;
    assert!(
        !client_a2_reconnected.has_chunk(message_id, 1),
        "a new WebSocket connection must not receive a replay of an offline chunk"
    );
    let recovered = read_stream(&client, &server_url, &a.tokens[0], message_id).await;
    assert_eq!(recovered["completed"], false);
    assert_eq!(recovered["end_received"], false);
    assert_eq!(recovered["next_index"], 2);
    assert_eq!(recovered["packets"], json!(["Hel", "lo "]));

    append_stream(
        &client,
        &server_url,
        &a.tokens[0],
        message_id,
        2,
        &["world"],
        true,
    )
    .await;
    for peer in [&client_a1, &client_a2_reconnected, &client_b1, &client_b2] {
        let frame = peer.wait_chunk(message_id, 2, true).await;
        verify_chunk_frame(
            &frame,
            message_id,
            room_id,
            room_seq,
            a.id,
            2,
            &["world"],
            true,
            room_acl_version,
        );
    }

    tokio::time::sleep(Duration::from_millis(300)).await;
    for peer in [&client_a1, &client_a2_reconnected, &client_b1, &client_b2] {
        assert!(
            !peer.has_event("stream.completed", message_id),
            "{} received stream.completed before the terminal worker committed",
            peer.label
        );
    }
    let pending = read_stream(&client, &server_url, &a.tokens[0], message_id).await;
    assert_eq!(pending["completed"], false);
    assert_eq!(pending["end_received"], true);
    assert!(pending.get("message_version").is_none());
    let task_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_stream_terminal_tasks WHERE message_id = $1",
    )
    .bind(message_id)
    .fetch_one(&pool)
    .await
    .expect("read pending terminal task");
    assert_eq!(task_rows, 1);
    let persisted_version: i32 = sqlx::query_scalar("SELECT version FROM messages WHERE id = $1")
        .bind(message_id)
        .fetch_one(&pool)
        .await
        .expect("read pending message version");
    assert_eq!(persisted_version, 1);

    let mut terminal_worker = ChildGuard::spawn(
        "collaboration-stream-terminal",
        env!("CARGO_BIN_EXE_collaboration-stream-terminal"),
        &terminal_worker_env(),
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    terminal_worker.assert_running();

    let mut completion = None;
    for peer in [&client_a1, &client_a2_reconnected, &client_b1, &client_b2] {
        let frame = peer.wait_completed(message_id).await;
        completion = Some(frame);
    }
    terminal_worker.assert_running();
    let completion = completion.expect("completion frame");
    let final_content =
        "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"Hel\",\"lo \",\"world\"],\"end\":true}";
    assert_eq!(
        sorted_keys(&completion),
        vec!["data", "event_id", "type", "version"]
    );
    assert_eq!(completion["type"], "stream.completed");
    assert_eq!(completion["version"], 5);
    assert_eq!(
        sorted_keys(&completion["data"]),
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
    assert_eq!(completion["data"]["message_id"], message_id.to_string());
    assert_eq!(completion["data"]["room_id"], room_id.to_string());
    assert_eq!(completion["data"]["room_seq"], room_seq);
    assert_eq!(
        completion["data"]["sender_id"],
        persisted.sender_id.to_string()
    );
    assert_eq!(completion["data"]["client_msg_id"], persisted.client_msg_id);
    assert_eq!(completion["data"]["message_version"], 2);
    assert_eq!(completion["data"]["room_acl_version"], room_acl_version);
    assert_eq!(completion["data"]["content_type"], "stream");
    assert_eq!(completion["data"]["content"], final_content);
    assert_eq!(
        completion["data"]["metadata"],
        expected_metadata(&persisted)
    );
    let completed_at = completion["data"]["completed_at"]
        .as_str()
        .expect("completed_at timestamp")
        .parse::<DateTime<Utc>>()
        .expect("valid completed_at");
    let created_at = completion["data"]["created_at"]
        .as_str()
        .expect("created_at timestamp")
        .parse::<DateTime<Utc>>()
        .expect("valid created_at");
    assert_eq!(created_at, persisted.created_at);
    assert!(completed_at >= created_at);
    let change_cursor = completion["data"]["change_cursor"]
        .as_i64()
        .expect("change cursor");

    let final_row: (String, i32) =
        sqlx::query_as("SELECT content, version FROM messages WHERE id = $1")
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .expect("read final persisted stream");
    assert_eq!(final_row, (final_content.to_string(), 2));
    let event_cursor: i64 = sqlx::query_scalar(
        "SELECT change_seq FROM room_events \
         WHERE room_id = $1 AND message_id = $2 AND message_version = 2 \
           AND event_type = 'stream.completed'",
    )
    .bind(room_id)
    .bind(message_id)
    .fetch_one(&pool)
    .await
    .expect("read stream.completed room event");
    assert_eq!(change_cursor, event_cursor);
    let remaining_tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_stream_terminal_tasks WHERE message_id = $1",
    )
    .bind(message_id)
    .fetch_one(&pool)
    .await
    .expect("read terminal task after completion");
    assert_eq!(remaining_tasks, 0);

    let completed_stream = read_stream(&client, &server_url, &a.tokens[0], message_id).await;
    assert_eq!(completed_stream["completed"], true);
    assert_eq!(completed_stream["end_received"], true);
    assert_eq!(completed_stream["message_version"], 2);
    assert_eq!(completed_stream["change_cursor"], change_cursor);
    assert_eq!(completed_stream["packets"], json!(["Hel", "lo ", "world"]));

    // Both real Gateways were live for the final chunk and completion; the
    // reconnected client is on the other node and missed no later frames.
    for peer in [&client_a1, &client_a2_reconnected, &client_b1, &client_b2] {
        assert!(peer.has_chunk(message_id, 2));
        assert!(peer.has_event("stream.completed", message_id));
    }
    assert!(client_a1.has_chunk(message_id, 1));
    assert!(client_b1.has_chunk(message_id, 1));
    assert!(client_b2.has_chunk(message_id, 1));

    // Task 8.15: prove no duplicate or missing terminal delivery on every
    // connected client; the reconnected A2 only receives frames after it
    // joined and recovers the offline chunk through the HTTP stream read.
    for peer in [&client_a1, &client_b1, &client_b2] {
        for start_index in 0..=2 {
            assert_eq!(
                peer.chunk_count(message_id, start_index),
                1,
                "{} must receive stream.chunk start_index={start_index} exactly once",
                peer.label
            );
        }
        assert_eq!(
            peer.event_count("stream.completed", message_id),
            1,
            "{} must receive stream.completed exactly once",
            peer.label
        );
    }
    assert_eq!(client_a2_reconnected.chunk_count(message_id, 0), 0);
    assert_eq!(client_a2_reconnected.chunk_count(message_id, 1), 0);
    assert_eq!(client_a2_reconnected.chunk_count(message_id, 2), 1);
    assert_eq!(
        client_a2_reconnected.event_count("stream.completed", message_id),
        1
    );

    // Task 8.15: completed history and terminal-content search are visible
    // to both active users, not just to the sender.
    for (label, token) in [("A", &a.tokens[0]), ("B", &b.tokens[0])] {
        let item = history_item(&client, &server_url, token, room_id, message_id).await;
        assert_eq!(item["id"], message_id.to_string(), "{label} history id");
        assert_eq!(item["content_type"], "stream", "{label} history type");
        assert_eq!(item["content"], final_content, "{label} history content");
        assert_eq!(item["version"], 2, "{label} history version");
    }
    let gateway_a_base = format!("http://127.0.0.1:{gateway_a_port}");
    let gateway_b_base = format!("http://127.0.0.1:{gateway_b_port}");
    for (label, base, token) in [
        ("A@gateway-a", gateway_a_base.as_str(), &a.tokens[0]),
        ("A@gateway-b", gateway_b_base.as_str(), &a.tokens[0]),
        ("B@gateway-a", gateway_a_base.as_str(), &b.tokens[0]),
    ] {
        let summary = sync_room_summary(&client, base, token, room_id).await;
        assert_eq!(
            summary["last_change_seq"], change_cursor,
            "{label} sync room change cursor"
        );
        assert_eq!(
            summary["last_message"]["id"],
            message_id.to_string(),
            "{label} sync last message id"
        );
        assert_eq!(
            summary["last_message"]["content"], final_content,
            "{label} sync last message content"
        );
        assert_eq!(
            summary["last_message"]["version"], 2,
            "{label} sync last message version"
        );
    }
    let mut search_worker = ChildGuard::spawn(
        "collaboration-search-worker",
        env!("CARGO_BIN_EXE_collaboration-search-worker"),
        &search_worker_env(),
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let search_item = wait_for_search_message(
        &client,
        &server_url,
        &a.tokens[0],
        room_id,
        message_id,
        "world",
        &mut search_worker,
    )
    .await;
    assert_eq!(search_item["id"], message_id.to_string());
    assert_eq!(search_item["content_type"], "stream");
    assert_eq!(search_item["content"], final_content);
    assert_eq!(search_item["version"], 2);
    search_worker.assert_running();
    search_worker.stop();

    // The Redis owner keys are still present while the workers are running;
    // this read also makes the test fail if the real workers stopped.
    for child in workers.iter_mut() {
        child.assert_running();
    }
    let mut owners = 0usize;
    for shard in 0..TOTAL_SHARDS {
        for stage in [MessageStage::Seq, MessageStage::Push, MessageStage::Persist] {
            let key = owner_key(stage, shard);
            let value: Option<String> = redis::cmd("GET")
                .arg(&key)
                .query_async(&mut redis_connection)
                .await
                .expect("read worker owner key");
            assert!(value.is_some(), "missing worker owner key {key}");
            owners += 1;
        }
    }
    assert_eq!(owners, (TOTAL_SHARDS as usize) * 3);

    terminal_worker.stop();
    for child in workers.iter_mut() {
        child.stop();
    }
    gateway_b.stop();
    gateway_a.stop();
    server.stop();
    println!(
        "stream_ws_e2e=ok message_id={message_id} room_id={room_id} room_seq={room_seq} clients=4 gateways=2 reconnect=ok offline_chunk_not_replayed=true no_completed_before_worker=true completed_after_worker=true message_version=2 change_cursor={change_cursor} final_content_match=true metadata_match=true"
    );
    println!(
        "stream_full_matrix_e2e=ok message_id={message_id} room_id={room_id} clients=4 gateways=2 initial_create_push=true reconnect_http_recovery=true active_chunk_counts_exact=true offline_chunk_not_replayed=true completed_count_exact=true history_a=true history_b=true sync_gateway_a=true sync_gateway_b=true sync_b_user=true search_worker=true search_after_terminal=true final_version=2 final_content_match=true"
    );
}
