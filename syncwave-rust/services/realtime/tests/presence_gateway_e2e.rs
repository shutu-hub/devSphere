#![cfg(unix)]

//! Real dual-Gateway presence E2E for task 4.7.
//!
//! The test starts a private real `nats-server` with the repository account
//! configuration, serves the real Identity router over a local TCP listener
//! with real PostgreSQL/Redis dependencies, and starts two real
//! `realtime-gateway` processes. It then drives real public Identity HTTP
//! calls, the frozen v5 presence frames over WebSockets, real Redis leases and
//! Core NATS presence hints. The live service binaries are not restarted or
//! switched.
//!
//! Requirements for the test environment:
//! - workspace `.env`, `identity.local.env`, and `realtime.local.env`;
//! - a real `nats-server` executable at `/nats-server`,
//!   `/usr/local/bin/nats-server`, or `SYNCWAVE_TEST_NATS_SERVER_BIN`.
//!
//! The test uses its own Identity router, Gateway instance IDs, node IDs,
//! ports, users and sessions. It removes its Identity users and waits for its
//! WebSocket leases to close; it never stops or reloads the live NATS/Redis or
//! live service containers.

use futures_util::{SinkExt, StreamExt};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, http::HeaderValue, Message as WsMessage},
    MaybeTlsStream, WebSocketStream,
};

const GATEWAY_BIN: &str = env!("CARGO_BIN_EXE_realtime-gateway");
const PASSWORD: &str = "presence e2e password 123";
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const UPDATE_TIMEOUT: Duration = Duration::from_secs(10);
const NO_UPDATE_WAIT: Duration = Duration::from_millis(900);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(6);
const GATEWAY_INSTANCE_A: &str = "6411";
const GATEWAY_INSTANCE_B: &str = "6412";
const IDENTITY_INSTANCE: &str = "6410";
const WS_SUBPROTOCOL: &str = "syncwave.ws.v5";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("syncwave-rust workspace root must resolve")
}

fn load_env_file(name: &str) -> BTreeMap<String, String> {
    let path = workspace_root().join(name);
    let text =
        fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing local env file {name}"));
    let mut values = BTreeMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let mut value = value.trim().to_string();
        if (value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\''))
        {
            value = value[1..value.len() - 1].to_string();
        }
        values.insert(key.to_string(), value);
    }
    values
}

fn required<'a>(values: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    values
        .get(key)
        .map(String::as_str)
        .unwrap_or_else(|| panic!("missing required test env key {key}"))
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("reserve local port");
    listener.local_addr().expect("local port").port()
}

fn unique(prefix: &str) -> String {
    format!("{prefix}{}", &random_correlation_id()[..18])
}

struct ChildGuard {
    name: String,
    child: Child,
    stopped: bool,
}

impl ChildGuard {
    fn spawn(name: &str, command: &mut Command) -> Self {
        let child = command
            .spawn()
            .unwrap_or_else(|_| panic!("spawn {name} failed"));
        Self {
            name: name.to_string(),
            child,
            stopped: false,
        }
    }

    fn stop(&mut self) {
        if !self.stopped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.stopped = true;
        }
    }

    fn exited(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .try_wait()
            .unwrap_or_else(|_| panic!("wait {} failed", self.name))
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

struct LocalNats {
    root: PathBuf,
    guard: ChildGuard,
    url: String,
}

fn nats_server_binary() -> PathBuf {
    if let Ok(explicit) = env::var("SYNCWAVE_TEST_NATS_SERVER_BIN") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return path;
        }
        panic!("SYNCWAVE_TEST_NATS_SERVER_BIN does not point to a file");
    }
    for candidate in ["/nats-server", "/usr/local/bin/nats-server"] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return path;
        }
    }
    panic!("missing real nats-server binary at /nats-server; mount one for the presence E2E");
}

impl LocalNats {
    async fn start(dotenv: &BTreeMap<String, String>) -> Self {
        let root = env::temp_dir().join(format!(
            "syncwave-presence-e2e-{}",
            &random_correlation_id()[..16]
        ));
        fs::create_dir_all(&root).expect("create NATS temp directory");
        let store = root.join("jetstream");
        fs::create_dir_all(&store).expect("create NATS JetStream directory");
        let port = free_port();
        let base = fs::read_to_string(workspace_root().join("deploy/compose/nats.conf"))
            .expect("read repository nats.conf");
        assert_eq!(
            base.matches("port: 4222").count(),
            1,
            "repository nats.conf must have one port line"
        );
        assert_eq!(
            base.matches("/data/jetstream").count(),
            1,
            "repository nats.conf must have one store_dir"
        );
        let config = base
            .replacen("port: 4222", &format!("port: {port}"), 1)
            .replace("/data/jetstream", &store.to_string_lossy());
        let config_path = root.join("nats.conf");
        fs::write(&config_path, config).expect("write temporary nats.conf");
        let mut command = Command::new(nats_server_binary());
        command
            .arg("--config")
            .arg(&config_path)
            .env_clear()
            .envs(dotenv)
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let guard = ChildGuard::spawn("local nats-server", &mut command);
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(150)).await;
                break;
            }
            if Instant::now() >= deadline {
                panic!("private nats-server did not become ready");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Self {
            root,
            guard,
            url: format!("nats://127.0.0.1:{port}"),
        }
    }
}

impl Drop for LocalNats {
    fn drop(&mut self) {
        self.guard.stop();
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct GatewayProcess {
    guard: ChildGuard,
    node_id: String,
    port: u16,
}

impl GatewayProcess {
    fn spawn(
        node_id: &str,
        instance_id: &str,
        port: u16,
        identity_base: &str,
        nats_url: &str,
        realtime_env: &BTreeMap<String, String>,
    ) -> Self {
        assert!(
            realtime_env.contains_key("SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN"),
            "realtime env must contain the Identity presence-query token"
        );
        let mut command = Command::new(GATEWAY_BIN);
        command
            .env_clear()
            .envs(realtime_env)
            .env_remove("SYNCWAVE_POSTGRES_URL")
            .env("SYNCWAVE_BIND", format!("127.0.0.1:{port}"))
            .env("SYNCWAVE_NODE_ID", node_id)
            .env("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", instance_id)
            .env("SYNCWAVE_NATS_URL", nats_url)
            .env("SYNCWAVE_IDENTITY_INTERNAL_URL", identity_base)
            .env("SYNCWAVE_WS_LEASE_MS", "15000")
            .env("SYNCWAVE_WS_HEARTBEAT_MS", "1000")
            .env("SYNCWAVE_WS_SESSION_CHECK_MS", "300")
            .env("SYNCWAVE_WS_IDLE_TIMEOUT_MS", "60000")
            .env("RUST_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        Self {
            guard: ChildGuard::spawn("realtime-gateway", &mut command),
            node_id: node_id.to_string(),
            port,
        }
    }

    fn stop(&mut self) {
        self.guard.stop();
    }

    async fn wait_ready(&mut self, client: &reqwest::Client) {
        let url = format!("http://127.0.0.1:{}/health/ready", self.port);
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            if let Some(status) = self.guard.exited() {
                panic!(
                    "gateway {} exited before readiness with {status}",
                    self.node_id
                );
            }
            if let Ok(response) = client.get(&url).send().await {
                if response.status().is_success() {
                    return;
                }
            }
            if Instant::now() >= deadline {
                panic!("gateway {} did not become ready", self.node_id);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(8))
        .build()
        .expect("presence test HTTP client")
}

async fn http_json(
    client: &reqwest::Client,
    method: Method,
    url: &str,
    bearer: Option<&str>,
    body: Option<Value>,
    label: &str,
    expected: StatusCode,
) -> Value {
    let mut request = client.request(method, url);
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request
        .send()
        .await
        .unwrap_or_else(|_| panic!("{label} HTTP request failed"));
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .unwrap_or_else(|_| panic!("{label} response body failed"));
    if status != expected {
        panic!(
            "{label} expected HTTP {} got {}: {}",
            expected.as_u16(),
            status.as_u16(),
            String::from_utf8_lossy(&bytes)
        );
    }
    if expected == StatusCode::NO_CONTENT {
        return Value::Null;
    }
    serde_json::from_slice(&bytes).unwrap_or_else(|_| panic!("{label} response is not JSON"))
}

struct TestUser {
    id: SnowflakeId,
    username: String,
    password: String,
}

struct LoginSession {
    access_token: String,
}

async fn register_test_user(
    client: &reqwest::Client,
    identity_base: &str,
    prefix: &str,
) -> TestUser {
    let username = unique(prefix);
    let password = PASSWORD.to_string();
    let response = http_json(
        client,
        Method::POST,
        &format!("{identity_base}/v1/auth/register"),
        None,
        Some(json!({"username": username, "password": password})),
        "register presence user",
        StatusCode::CREATED,
    )
    .await;
    let id = parse_id(&response["user"]["id"], "registered user id");
    TestUser {
        id,
        username,
        password,
    }
}

async fn login_test_user(
    client: &reqwest::Client,
    identity_base: &str,
    user: &TestUser,
    device_name: &str,
    platform: Option<&str>,
) -> LoginSession {
    let mut device = json!({"name": device_name});
    if let Some(platform) = platform {
        device["platform"] = json!(platform);
    }
    let response = http_json(
        client,
        Method::POST,
        &format!("{identity_base}/v1/auth/login"),
        None,
        Some(json!({
            "username": user.username,
            "password": user.password,
            "device": device,
        })),
        "presence login",
        StatusCode::OK,
    )
    .await;
    assert_eq!(parse_id(&response["user"]["id"], "login user id"), user.id);
    LoginSession {
        access_token: response["access_token"]
            .as_str()
            .expect("login access token")
            .to_string(),
    }
}

async fn issue_ws_ticket(
    client: &reqwest::Client,
    identity_base: &str,
    session: &LoginSession,
) -> String {
    let response = http_json(
        client,
        Method::POST,
        &format!("{identity_base}/v1/auth/ws-ticket"),
        Some(&session.access_token),
        None,
        "issue ws ticket",
        StatusCode::OK,
    )
    .await;
    response["ticket"].as_str().expect("ws ticket").to_string()
}

async fn logout_session(client: &reqwest::Client, identity_base: &str, session: &LoginSession) {
    let _ = http_json(
        client,
        Method::POST,
        &format!("{identity_base}/v1/auth/logout"),
        Some(&session.access_token),
        None,
        "logout presence session",
        StatusCode::NO_CONTENT,
    )
    .await;
}

fn parse_id(value: &Value, label: &str) -> SnowflakeId {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{label} must be a decimal string"))
        .parse::<SnowflakeId>()
        .unwrap_or_else(|_| panic!("{label} must be a SnowflakeId"))
}

fn assert_keys(value: &Value, expected: &[&str], label: &str) {
    let actual: BTreeSet<String> = value
        .as_object()
        .unwrap_or_else(|| panic!("{label} must be a JSON object"))
        .keys()
        .cloned()
        .collect();
    let expected: BTreeSet<String> = expected.iter().map(|key| (*key).to_string()).collect();
    assert_eq!(actual, expected, "{label} keys");
}

fn assert_rfc3339(value: &Value, label: &str) {
    let text = value
        .as_str()
        .unwrap_or_else(|| panic!("{label} must be a timestamp string"));
    chrono::DateTime::parse_from_rfc3339(text)
        .unwrap_or_else(|_| panic!("{label} must be RFC3339"));
}

fn platforms_from(value: &Value, label: &str) -> Vec<String> {
    let platforms: Vec<String> = value
        .as_array()
        .unwrap_or_else(|| panic!("{label} must be an array"))
        .iter()
        .map(|platform| {
            platform
                .as_str()
                .unwrap_or_else(|| panic!("{label} platform must be a string"))
                .to_string()
        })
        .collect();
    assert!(
        platforms.len() <= 64,
        "{label} must expose at most 64 platforms"
    );
    for platform in &platforms {
        assert!(
            !platform.is_empty() && platform.chars().count() <= 32 && platform.len() <= 128,
            "{label} platform violates the normalized platform rule"
        );
    }
    assert!(
        platforms.windows(2).all(|window| window[0] < window[1]),
        "{label} platforms must be deduplicated in UTF-8 code-point order"
    );
    platforms
}

fn expected_platforms(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn assert_online_statuses(body: &Value, expected: &[(SnowflakeId, Vec<String>)], label: &str) {
    assert_keys(body, &["statuses"], label);
    let statuses = body["statuses"]
        .as_array()
        .unwrap_or_else(|| panic!("{label} statuses must be an array"));
    let mut expected = expected.to_vec();
    expected.sort_by_key(|(user_id, _)| *user_id);
    assert_eq!(statuses.len(), expected.len(), "{label} status count");
    let mut last: Option<SnowflakeId> = None;
    for (status, (expected_user, expected_platforms)) in statuses.iter().zip(expected) {
        assert_keys(status, &["user_id", "online_platforms"], label);
        let user_id = parse_id(&status["user_id"], label);
        assert_eq!(user_id, expected_user, "{label} status user");
        if let Some(last) = last {
            assert!(user_id > last, "{label} statuses must be sorted by user_id");
        }
        last = Some(user_id);
        assert_eq!(
            platforms_from(&status["online_platforms"], label),
            expected_platforms,
            "{label} platforms for {user_id}"
        );
    }
}

fn assert_snapshot(frame: &Value, request_id: &str, expected: &[(SnowflakeId, Vec<String>)]) {
    assert_keys(
        frame,
        &[
            "request_id",
            "server_time",
            "subscriptions",
            "type",
            "version",
        ],
        "presence.snapshot",
    );
    assert_eq!(frame["type"], "presence.snapshot");
    assert_eq!(frame["version"], 5);
    assert_eq!(frame["request_id"], request_id);
    assert_rfc3339(&frame["server_time"], "presence.snapshot.server_time");
    let subscriptions = frame["subscriptions"]
        .as_array()
        .expect("presence.snapshot.subscriptions array");
    let mut expected = expected.to_vec();
    expected.sort_by_key(|(user_id, _)| *user_id);
    assert_eq!(subscriptions.len(), expected.len());
    let mut last: Option<SnowflakeId> = None;
    for (entry, (expected_user, expected_platforms)) in subscriptions.iter().zip(expected) {
        assert_keys(
            entry,
            &["user_id", "online_platforms"],
            "presence.subscription",
        );
        let user_id = parse_id(&entry["user_id"], "presence subscription user");
        assert_eq!(user_id, expected_user);
        if let Some(last) = last {
            assert!(user_id > last, "presence subscriptions must be sorted");
        }
        last = Some(user_id);
        assert_eq!(
            platforms_from(&entry["online_platforms"], "presence.snapshot platforms"),
            expected_platforms
        );
    }
}

fn assert_updated(frame: &Value, expected_user: SnowflakeId, expected_platforms: &[String]) {
    assert_keys(
        frame,
        &["data", "event_id", "type", "version"],
        "presence.updated",
    );
    assert_eq!(frame["type"], "presence.updated");
    assert_eq!(frame["version"], 5);
    let event_id = parse_id(&frame["event_id"], "presence.updated event_id");
    assert!(event_id.get() > 0);
    assert_keys(
        &frame["data"],
        &["online_platforms", "user_id"],
        "presence.updated.data",
    );
    assert_eq!(
        parse_id(&frame["data"]["user_id"], "presence.updated user_id"),
        expected_user
    );
    assert_eq!(
        platforms_from(
            &frame["data"]["online_platforms"],
            "presence.updated platforms"
        ),
        expected_platforms
    );
}

fn assert_background_updated(frame: &Value, request_id: &str, background: bool) {
    assert_keys(
        frame,
        &["background", "request_id", "server_time", "type", "version"],
        "presence.background.updated",
    );
    assert_eq!(frame["type"], "presence.background.updated");
    assert_eq!(frame["version"], 5);
    assert_eq!(frame["request_id"], request_id);
    assert_eq!(frame["background"], background);
    assert_rfc3339(
        &frame["server_time"],
        "presence.background.updated.server_time",
    );
}

fn assert_error_frame(frame: &Value, request_id: &str, code: &str, retryable: bool) {
    assert_keys(
        frame,
        &[
            "code",
            "message",
            "request_id",
            "retryable",
            "type",
            "version",
        ],
        "ws error",
    );
    assert_eq!(frame["type"], "error");
    assert_eq!(frame["version"], 5);
    assert_eq!(frame["request_id"], request_id);
    assert_eq!(frame["code"], code);
    assert_eq!(frame["retryable"], retryable);
    assert!(frame["message"]
        .as_str()
        .is_some_and(|message| !message.is_empty()));
}

enum WsEvent {
    Frame(Value),
    Closed(Option<u16>),
    Timeout,
}

struct PresenceWs {
    label: String,
    stream: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    ready: Value,
    pending_updates: Vec<Value>,
}

async fn next_ws_event(
    stream: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    timeout: Duration,
) -> WsEvent {
    loop {
        match tokio::time::timeout(timeout, stream.next()).await {
            Err(_) => return WsEvent::Timeout,
            Ok(None) => return WsEvent::Closed(None),
            Ok(Some(Err(_))) => return WsEvent::Closed(None),
            Ok(Some(Ok(WsMessage::Text(text)))) => {
                let value = serde_json::from_str(text.as_str())
                    .unwrap_or_else(|_| panic!("gateway sent non-JSON text frame"));
                return WsEvent::Frame(value);
            }
            Ok(Some(Ok(WsMessage::Ping(payload)))) => {
                let _ = stream.send(WsMessage::Pong(payload)).await;
            }
            Ok(Some(Ok(WsMessage::Pong(_)))) => {}
            Ok(Some(Ok(WsMessage::Close(frame)))) => {
                return WsEvent::Closed(frame.map(|frame| u16::from(frame.code)));
            }
            Ok(Some(Ok(WsMessage::Binary(_)))) => panic!("gateway sent a binary frame"),
            Ok(Some(Ok(_))) => {}
        }
    }
}

impl PresenceWs {
    async fn connect(label: &str, port: u16, ticket: &str, expected_user: SnowflakeId) -> Self {
        let url = format!("ws://127.0.0.1:{port}/ws?ticket={ticket}");
        let mut request = url
            .as_str()
            .into_client_request()
            .expect("build websocket request");
        let headers = request.headers_mut();
        headers.insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static(WS_SUBPROTOCOL),
        );
        let (mut stream, response) =
            match tokio::time::timeout(Duration::from_secs(10), connect_async(request)).await {
                Ok(Ok(pair)) => pair,
                Ok(Err(_)) => panic!("websocket handshake failed for {label}"),
                Err(_) => panic!("websocket handshake timed out for {label}"),
            };
        assert_eq!(
            response
                .headers()
                .get("sec-websocket-protocol")
                .and_then(|value| value.to_str().ok()),
            Some(WS_SUBPROTOCOL),
            "websocket subprotocol"
        );
        let ready = match next_ws_event(&mut stream, COMMAND_TIMEOUT).await {
            WsEvent::Frame(frame) if frame["type"] == "connection.ready" => frame,
            WsEvent::Frame(frame) => {
                panic!(
                    "unexpected frame before connection.ready: {}",
                    frame["type"]
                )
            }
            WsEvent::Timeout => panic!("connection.ready timed out for {label}"),
            WsEvent::Closed(_) => panic!("connection closed before ready for {label}"),
        };
        assert_eq!(ready["version"], 5);
        assert_eq!(parse_id(&ready["user_id"], "ready user_id"), expected_user);
        let _ = parse_id(&ready["connection_id"], "ready connection_id");
        Self {
            label: label.to_string(),
            stream,
            ready,
            pending_updates: Vec::new(),
        }
    }

    fn connection_id(&self) -> SnowflakeId {
        parse_id(&self.ready["connection_id"], "ready connection_id")
    }

    async fn send(&mut self, frame: Value) {
        self.stream
            .send(WsMessage::Text(frame.to_string().into()))
            .await
            .unwrap_or_else(|_| panic!("send presence frame failed for {}", self.label));
    }

    async fn wait_for_request(&mut self, request_id: &str) -> Value {
        let deadline = Instant::now() + COMMAND_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "presence response timed out for {} ({request_id})",
                self.label
            );
            match next_ws_event(&mut self.stream, remaining).await {
                WsEvent::Frame(frame) if frame["request_id"] == request_id => return frame,
                WsEvent::Frame(frame) if frame["type"] == "presence.updated" => {
                    self.pending_updates.push(frame);
                }
                WsEvent::Frame(frame) => panic!(
                    "unexpected frame while awaiting {request_id} for {}: {}",
                    self.label, frame["type"]
                ),
                WsEvent::Timeout => panic!("presence response timed out for {}", self.label),
                WsEvent::Closed(_) => panic!("presence connection closed for {}", self.label),
            }
        }
    }

    async fn subscribe(
        &mut self,
        request_id: &str,
        subscribe: &[SnowflakeId],
        unsubscribe: &[SnowflakeId],
    ) -> Value {
        let mut frame = json!({
            "type": "presence.subscriptions",
            "version": 5,
            "request_id": request_id,
        });
        if !subscribe.is_empty() {
            frame["subscribe_user_ids"] = json!(subscribe);
        }
        if !unsubscribe.is_empty() {
            frame["unsubscribe_user_ids"] = json!(unsubscribe);
        }
        self.send(frame).await;
        self.wait_for_request(request_id).await
    }

    async fn background(&mut self, request_id: &str, background: bool) -> Value {
        self.send(json!({
            "type": "presence.background",
            "version": 5,
            "request_id": request_id,
            "background": background,
        }))
        .await;
        self.wait_for_request(request_id).await
    }

    async fn expect_update(&mut self) -> Value {
        if !self.pending_updates.is_empty() {
            return self.pending_updates.remove(0);
        }
        match next_ws_event(&mut self.stream, UPDATE_TIMEOUT).await {
            WsEvent::Frame(frame) if frame["type"] == "presence.updated" => frame,
            WsEvent::Frame(frame) => panic!(
                "unexpected frame while waiting for presence.updated for {}: {}",
                self.label, frame["type"]
            ),
            WsEvent::Timeout => panic!("presence.updated timed out for {}", self.label),
            WsEvent::Closed(_) => panic!("presence connection closed for {}", self.label),
        }
    }

    async fn expect_no_update(&mut self) {
        assert!(
            self.pending_updates.is_empty(),
            "pending presence updates for {}",
            self.label
        );
        match next_ws_event(&mut self.stream, NO_UPDATE_WAIT).await {
            WsEvent::Timeout => {}
            WsEvent::Frame(frame) => panic!(
                "unexpected presence.updated/frame for {}: {}",
                self.label, frame["type"]
            ),
            WsEvent::Closed(_) => panic!("presence connection closed for {}", self.label),
        }
    }

    async fn wait_for_close(&mut self, timeout: Duration) -> Option<u16> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            match next_ws_event(&mut self.stream, remaining).await {
                WsEvent::Closed(code) => return code,
                WsEvent::Frame(_) => {}
                WsEvent::Timeout => return None,
            }
        }
    }

    async fn close(&mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(1), self.stream.close(None)).await;
    }
}

async fn online_status(
    client: &reqwest::Client,
    identity_base: &str,
    access_token: &str,
    user_ids: &[SnowflakeId],
    expected: StatusCode,
) -> Value {
    http_json(
        client,
        Method::POST,
        &format!("{identity_base}/v1/users/online-status"),
        Some(access_token),
        Some(json!({"user_ids": user_ids})),
        "online status",
        expected,
    )
    .await
}

struct HintObserver {
    _client: async_nats::Client,
    subscriber: async_nats::Subscriber,
}

impl HintObserver {
    async fn connect(nats_url: &str, user: &str, password: &str) -> Self {
        let client = async_nats::ConnectOptions::new()
            .user_and_password(user.to_string(), password.to_string())
            .connection_timeout(Duration::from_secs(5))
            .connect(nats_url)
            .await
            .expect("connect presence hint observer");
        let subscriber = client
            .subscribe("presence.user.>")
            .await
            .expect("subscribe presence hints");
        client
            .flush()
            .await
            .expect("flush presence hint subscription");
        Self {
            _client: client,
            subscriber,
        }
    }

    async fn wait_for_user_hint(&mut self, user_id: SnowflakeId) {
        let expected = format!("presence.user.{user_id}");
        let deadline = Instant::now() + UPDATE_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "presence NATS hint timed out");
            match tokio::time::timeout(remaining, self.subscriber.next()).await {
                Ok(Some(message)) if message.subject.as_str() == expected => return,
                Ok(Some(_)) => {}
                Ok(None) => panic!("presence NATS subscription ended"),
                Err(_) => panic!("presence NATS hint timed out"),
            }
        }
    }
}

async fn read_lease_value(
    connection: &mut redis::aio::MultiplexedConnection,
    connection_id: SnowflakeId,
) -> (SnowflakeId, String, bool) {
    let key = format!("syncwave:realtime:lease:{connection_id}");
    let raw: Option<Vec<u8>> = redis::cmd("GET")
        .arg(&key)
        .query_async(connection)
        .await
        .expect("read realtime Redis lease");
    let raw = raw.expect("realtime lease must exist");
    assert!(raw.len() >= 43, "realtime lease header");
    let stored_id = i64::from_be_bytes(raw[0..8].try_into().unwrap());
    assert_eq!(stored_id, connection_id.get());
    let user_id = SnowflakeId::from_raw(i64::from_be_bytes(raw[8..16].try_into().unwrap()))
        .expect("positive lease user ID");
    let platform_offset = 43 + usize::from(raw[41]);
    assert_eq!(raw.len(), platform_offset + usize::from(raw[42]));
    let platform = String::from_utf8(raw[platform_offset..].to_vec()).expect("lease platform");
    assert!(raw[40] <= 1, "realtime lease background flag");
    (user_id, platform, raw[40] == 1)
}

async fn wait_all_offline(
    client: &reqwest::Client,
    identity_base: &str,
    access_token: &str,
    user_ids: &[SnowflakeId],
) -> Value {
    let expected: Vec<(SnowflakeId, Vec<String>)> =
        user_ids.iter().map(|id| (*id, Vec::new())).collect();
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let body = online_status(
            client,
            identity_base,
            access_token,
            user_ids,
            StatusCode::OK,
        )
        .await;
        if body["statuses"].as_array().is_some_and(|statuses| {
            statuses
                .iter()
                .all(|status| status["online_platforms"] == json!([]))
        }) {
            assert_online_statuses(&body, &expected, "all offline");
            return body;
        }
        if Instant::now() >= deadline {
            panic!("presence did not converge to offline");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn cleanup_identity_users(postgres_url: &str, user_ids: &[SnowflakeId]) {
    let pool: PgPool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(postgres_url)
        .await
        .expect("connect Identity PostgreSQL for test cleanup");
    let ids = user_ids.to_vec();
    for statement in [
        "DELETE FROM sessions WHERE user_id = ANY($1)",
        "DELETE FROM devices WHERE user_id = ANY($1)",
        "DELETE FROM user_commands WHERE user_id = ANY($1)",
        "DELETE FROM user_client_configs WHERE user_id = ANY($1)",
        "DELETE FROM user_credentials WHERE user_id = ANY($1)",
        "DELETE FROM users WHERE id = ANY($1)",
    ] {
        sqlx::query(statement)
            .bind(ids.clone())
            .execute(&pool)
            .await
            .unwrap_or_else(|_| panic!("Identity cleanup failed: {statement}"));
    }
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE id = ANY($1)")
        .bind(ids)
        .fetch_one(&pool)
        .await
        .expect("verify Identity cleanup");
    assert_eq!(remaining, 0, "presence E2E users must be removed");
    pool.close().await;
}

#[tokio::test(flavor = "current_thread")]
async fn real_dual_gateway_presence_http_and_subscriptions_are_consistent() {
    let dotenv = load_env_file(".env");
    let identity_env = load_env_file("identity.local.env");
    let realtime_env = load_env_file("realtime.local.env");
    let identity_postgres = required(&identity_env, "SYNCWAVE_POSTGRES_URL").to_string();
    let realtime_presence_token =
        required(&realtime_env, "SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN").to_string();
    assert_eq!(
        required(&identity_env, "SYNCWAVE_REALTIME_SERVICE_TOKEN"),
        realtime_presence_token,
        "Identity outgoing presence token and Realtime incoming caller token must match"
    );
    assert_eq!(
        required(&realtime_env, "SYNCWAVE_IDENTITY_SERVICE_TOKEN"),
        required(&identity_env, "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN"),
        "Realtime Identity caller token must match Identity incoming scope"
    );
    assert_eq!(
        required(&dotenv, "NATS_REALTIME_PASSWORD"),
        required(&realtime_env, "SYNCWAVE_REALTIME_NATS_PASSWORD"),
        "temporary NATS realtime password and Gateway realtime credential must match"
    );
    let realtime_nats_user = required(&realtime_env, "SYNCWAVE_REALTIME_NATS_USER").to_string();
    let realtime_nats_password =
        required(&realtime_env, "SYNCWAVE_REALTIME_NATS_PASSWORD").to_string();
    assert_eq!(realtime_nats_user, "realtime");

    let nats = LocalNats::start(&dotenv).await;
    let gateway_a_port = free_port();
    let gateway_b_port = free_port();
    let identity_listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind Identity HTTP listener");
    let identity_port = identity_listener
        .local_addr()
        .expect("Identity listener address")
        .port();
    for (key, value) in &identity_env {
        std::env::set_var(key, value);
    }
    std::env::set_var(
        "SYNCWAVE_REALTIME_INTERNAL_URL",
        format!("http://127.0.0.1:{gateway_a_port}"),
    );
    std::env::set_var("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", IDENTITY_INSTANCE);
    std::env::set_var("SYNCWAVE_BIND", format!("127.0.0.1:{identity_port}"));
    std::env::set_var("SYNCWAVE_IDENTITY_ADMIN_USER_IDS", "");
    let (identity_router, identity_deps) = syncwave_identity::build_router_from_env()
        .await
        .expect("real Identity router assembly for presence E2E");
    let identity_task = tokio::spawn(async move {
        let _ = axum::serve(identity_listener, identity_router).await;
    });
    let identity_base = format!("http://127.0.0.1:{identity_port}");
    let gateway_a_base = format!("http://127.0.0.1:{gateway_a_port}");

    let client = http_client();
    let identity_ready_deadline = Instant::now() + READY_TIMEOUT;
    loop {
        if client
            .get(format!("{identity_base}/v1/auth/ws-ticket"))
            .send()
            .await
            .is_ok()
        {
            break;
        }
        assert!(
            Instant::now() < identity_ready_deadline,
            "Identity HTTP listener did not become ready"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let node_a = unique("presence-e2e-a-");
    let node_b = unique("presence-e2e-b-");
    let mut gateway_a = GatewayProcess::spawn(
        &node_a,
        GATEWAY_INSTANCE_A,
        gateway_a_port,
        &identity_base,
        &nats.url,
        &realtime_env,
    );
    let mut gateway_b = GatewayProcess::spawn(
        &node_b,
        GATEWAY_INSTANCE_B,
        gateway_b_port,
        &identity_base,
        &nats.url,
        &realtime_env,
    );
    gateway_a.wait_ready(&client).await;
    gateway_b.wait_ready(&client).await;
    let mut hint_observer =
        HintObserver::connect(&nats.url, &realtime_nats_user, &realtime_nats_password).await;

    let target = register_test_user(&client, &identity_base, "prt").await;
    let sub_a = register_test_user(&client, &identity_base, "pra").await;
    let sub_b = register_test_user(&client, &identity_base, "prb").await;
    let offline = register_test_user(&client, &identity_base, "pro").await;
    let all_users = [target.id, sub_a.id, sub_b.id, offline.id];

    let a_session = login_test_user(
        &client,
        &identity_base,
        &sub_a,
        "presence-subscriber-a",
        Some("web"),
    )
    .await;
    let b_session = login_test_user(
        &client,
        &identity_base,
        &sub_b,
        "presence-subscriber-b",
        Some("win32"),
    )
    .await;
    let mut a_ws = PresenceWs::connect(
        "subscriber-a",
        gateway_a_port,
        &issue_ws_ticket(&client, &identity_base, &a_session).await,
        sub_a.id,
    )
    .await;
    let mut b_ws = PresenceWs::connect(
        "subscriber-b",
        gateway_b_port,
        &issue_ws_ticket(&client, &identity_base, &b_session).await,
        sub_b.id,
    )
    .await;

    let (_t_win1_session, mut t_win1_ws) = open_new_session(
        &client,
        &identity_base,
        gateway_a_port,
        &target,
        "presence-target-win-1",
        Some("win32"),
        "target-win-1",
    )
    .await;
    let (_t_web_session, mut t_web_ws) = open_new_session(
        &client,
        &identity_base,
        gateway_b_port,
        &target,
        "presence-target-web",
        Some("web"),
        "target-web",
    )
    .await;
    let (_t_win2_session, mut t_win2_ws) = open_new_session(
        &client,
        &identity_base,
        gateway_a_port,
        &target,
        "presence-target-win-2",
        Some("win32"),
        "target-win-2",
    )
    .await;
    hint_observer.wait_for_user_hint(target.id).await;

    let expected_initial_t = expected_platforms(&["web", "win32"]);
    let expected_web = expected_platforms(&["web"]);
    let expected_win32 = expected_platforms(&["win32"]);
    let expected_none: Vec<String> = Vec::new();
    let expected_statuses = vec![
        (target.id, expected_initial_t.clone()),
        (offline.id, expected_none.clone()),
        (sub_a.id, expected_web.clone()),
    ];
    let initial_status = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[offline.id, target.id, sub_a.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(&initial_status, &expected_statuses, "initial online status");
    assert!(initial_status["statuses"]
        .as_array()
        .expect("status array")
        .iter()
        .all(|status| status.get("device_id").is_none()
            && status.get("session_id").is_none()
            && status.get("connection_id").is_none()
            && status.get("background").is_none()));

    let (status, body) =
        direct_internal_presence_query(&client, &gateway_a_base, None, &[target.id]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = direct_internal_presence_query(
        &client,
        &gateway_a_base,
        Some(&a_session.access_token),
        &[target.id],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = direct_internal_presence_query(
        &client,
        &gateway_a_base,
        Some(&realtime_presence_token),
        &[target.id],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_online_statuses(
        &body,
        &[(target.id, expected_initial_t.clone())],
        "internal Realtime presence query",
    );

    let snapshot = a_ws
        .subscribe("sub-a-1", &[target.id, offline.id], &[])
        .await;
    assert_snapshot(
        &snapshot,
        "sub-a-1",
        &[
            (target.id, expected_initial_t.clone()),
            (offline.id, expected_none.clone()),
        ],
    );
    let snapshot = b_ws.subscribe("sub-b-1", &[target.id], &[]).await;
    assert_snapshot(
        &snapshot,
        "sub-b-1",
        &[(target.id, expected_initial_t.clone())],
    );

    t_win2_ws.close().await;
    drop(t_win2_ws);
    tokio::time::sleep(Duration::from_millis(250)).await;
    a_ws.expect_no_update().await;
    b_ws.expect_no_update().await;
    let status = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[target.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(
        &status,
        &[(target.id, expected_initial_t.clone())],
        "duplicate platform connection close",
    );

    t_win1_ws.close().await;
    drop(t_win1_ws);
    let update = a_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_web);
    let update = b_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_web);
    let status = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[target.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(
        &status,
        &[(target.id, expected_web.clone())],
        "one platform left",
    );

    t_web_ws.close().await;
    drop(t_web_ws);
    let update = a_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_none);
    let update = b_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_none);
    let status = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[target.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(
        &status,
        &[(target.id, expected_none.clone())],
        "all offline",
    );

    let (t_reconnect_session, mut t_reconnect_ws) = open_new_session(
        &client,
        &identity_base,
        gateway_b_port,
        &target,
        "presence-target-reconnect",
        Some("win32"),
        "target-reconnect",
    )
    .await;
    let update = a_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_win32);
    let update = b_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_win32);
    let status = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[target.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(
        &status,
        &[(target.id, expected_win32.clone())],
        "reconnected",
    );

    let background_ack = t_reconnect_ws.background("background-true", true).await;
    assert_background_updated(&background_ack, "background-true", true);
    let redis_client = redis::Client::open(required(&realtime_env, "SYNCWAVE_BUSINESS_REDIS_URL"))
        .expect("open realtime business Redis");
    let mut redis_connection = redis_client
        .get_multiplexed_async_connection()
        .await
        .expect("connect realtime business Redis");
    let (user_id, platform, background) =
        read_lease_value(&mut redis_connection, t_reconnect_ws.connection_id()).await;
    assert_eq!(user_id, target.id);
    assert_eq!(platform, "win32");
    assert!(background);
    a_ws.expect_no_update().await;
    b_ws.expect_no_update().await;
    let status = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[target.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(
        &status,
        &[(target.id, expected_win32.clone())],
        "background update does not change online platforms",
    );

    logout_session(&client, &identity_base, &t_reconnect_session).await;
    let close_code = t_reconnect_ws.wait_for_close(CLOSE_TIMEOUT).await;
    assert_eq!(
        close_code,
        Some(4401),
        "session logout must close Gateway connection"
    );
    let update = a_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_none);
    let update = b_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_none);
    let status = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[target.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(
        &status,
        &[(target.id, expected_none.clone())],
        "revoked session lease",
    );
    let others = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[sub_a.id, sub_b.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(
        &others,
        &[
            (sub_a.id, expected_web.clone()),
            (sub_b.id, expected_win32.clone()),
        ],
        "other sessions remain online after target revocation",
    );

    let (_t_after_revoke_session, mut t_after_revoke_ws) = open_new_session(
        &client,
        &identity_base,
        gateway_a_port,
        &target,
        "presence-target-after-revoke",
        Some("web"),
        "target-after-revoke",
    )
    .await;
    let update = a_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_web);
    let update = b_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_web);
    let (_, platform, background) =
        read_lease_value(&mut redis_connection, t_after_revoke_ws.connection_id()).await;
    assert_eq!(platform, "web");
    assert!(!background);

    let snapshot = a_ws.subscribe("sub-a-unsub", &[], &[target.id]).await;
    assert_snapshot(
        &snapshot,
        "sub-a-unsub",
        &[(offline.id, expected_none.clone())],
    );
    let snapshot = a_ws.subscribe("sub-a-read", &[], &[]).await;
    assert_snapshot(
        &snapshot,
        "sub-a-read",
        &[(offline.id, expected_none.clone())],
    );
    let snapshot = b_ws.subscribe("sub-b-read", &[], &[]).await;
    assert_snapshot(
        &snapshot,
        "sub-b-read",
        &[(target.id, expected_web.clone())],
    );

    t_after_revoke_ws.close().await;
    drop(t_after_revoke_ws);
    let update = b_ws.expect_update().await;
    assert_updated(&update, target.id, &expected_none);
    a_ws.expect_no_update().await;

    a_ws.close().await;
    let mut a2_ws = PresenceWs::connect(
        "subscriber-a-reconnected",
        gateway_a_port,
        &issue_ws_ticket(&client, &identity_base, &a_session).await,
        sub_a.id,
    )
    .await;
    let snapshot = a2_ws.subscribe("sub-a2-read", &[], &[]).await;
    assert_snapshot(&snapshot, "sub-a2-read", &[]);

    let missing =
        SnowflakeId::from_raw(9_000_000_000_000_009_999).expect("valid missing snowflake user id");
    let error = b_ws
        .subscribe("sub-b-missing", &[offline.id, missing], &[])
        .await;
    assert_error_frame(&error, "sub-b-missing", "presence_not_allowed", false);
    let error = b_ws
        .subscribe("sub-b-overlap", &[offline.id], &[offline.id])
        .await;
    assert_error_frame(&error, "sub-b-overlap", "invalid_request", false);
    let error = b_ws
        .subscribe("sub-b-duplicate", &[offline.id, offline.id], &[])
        .await;
    assert_error_frame(&error, "sub-b-duplicate", "invalid_request", false);
    let too_many: Vec<SnowflakeId> = (1..=1001)
        .map(|offset| {
            SnowflakeId::from_raw(9_000_000_000_000_010_000 + offset)
                .expect("valid oversized snowflake id")
        })
        .collect();
    let error = b_ws.subscribe("sub-b-too-many", &too_many, &[]).await;
    assert_error_frame(&error, "sub-b-too-many", "presence_limit_exceeded", false);
    let snapshot = b_ws.subscribe("sub-b-after-errors", &[], &[]).await;
    assert_snapshot(
        &snapshot,
        "sub-b-after-errors",
        &[(target.id, expected_none.clone())],
    );
    let snapshot = b_ws.subscribe("sub-b-unsub-all", &[], &[target.id]).await;
    assert_snapshot(&snapshot, "sub-b-unsub-all", &[]);

    let status = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[target.id],
        StatusCode::OK,
    )
    .await;
    assert_online_statuses(
        &status,
        &[(target.id, expected_none.clone())],
        "target offline after close",
    );

    b_ws.close().await;
    a2_ws.close().await;
    tokio::time::sleep(Duration::from_millis(350)).await;
    let offline_status =
        wait_all_offline(&client, &identity_base, &a_session.access_token, &all_users).await;
    assert_online_statuses(
        &offline_status,
        &[
            (target.id, expected_none.clone()),
            (sub_a.id, expected_none.clone()),
            (sub_b.id, expected_none.clone()),
            (offline.id, expected_none.clone()),
        ],
        "all users offline before dependency failure",
    );
    for user_id in all_users {
        let index: Option<String> = redis::cmd("GET")
            .arg(format!("syncwave:realtime:user:{user_id}:leases"))
            .query_async(&mut redis_connection)
            .await
            .expect("read realtime user connection index");
        assert!(index.is_none(), "test user connection index must be empty");
    }
    for node in [&node_a, &node_b] {
        let members: Vec<String> = redis::cmd("SMEMBERS")
            .arg(format!("syncwave:realtime:node:{node}:connections"))
            .query_async(&mut redis_connection)
            .await
            .expect("read realtime node connection index");
        assert!(
            members.is_empty(),
            "test gateway node connection index must be empty"
        );
    }

    gateway_a.stop();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let unavailable = online_status(
        &client,
        &identity_base,
        &a_session.access_token,
        &[target.id],
        StatusCode::SERVICE_UNAVAILABLE,
    )
    .await;
    assert_eq!(unavailable["error"]["code"], "presence_state_unavailable");

    gateway_b.stop();
    drop(hint_observer);
    identity_task.abort();
    let _ = identity_task.await;
    identity_deps.close().await;
    for key in identity_env.keys() {
        std::env::remove_var(key);
    }
    cleanup_identity_users(&identity_postgres, &all_users).await;
    drop(nats);
}

async fn open_new_session(
    client: &reqwest::Client,
    identity_base: &str,
    gateway_port: u16,
    user: &TestUser,
    device_name: &str,
    platform: Option<&str>,
    label: &str,
) -> (LoginSession, PresenceWs) {
    let session = login_test_user(client, identity_base, user, device_name, platform).await;
    let ticket = issue_ws_ticket(client, identity_base, &session).await;
    let ws = PresenceWs::connect(label, gateway_port, &ticket, user.id).await;
    (session, ws)
}

async fn direct_internal_presence_query(
    client: &reqwest::Client,
    gateway_base: &str,
    bearer: Option<&str>,
    user_ids: &[SnowflakeId],
) -> (StatusCode, Value) {
    let mut request = client
        .post(format!("{gateway_base}/internal/v1/presence/query"))
        .json(&json!({"user_ids": user_ids}));
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .expect("internal presence query request");
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .expect("internal presence query body");
    let body = serde_json::from_slice(&bytes).expect("internal presence query JSON");
    (status, body)
}
