#![cfg(feature = "integration")]

//! Real task-9.6 coverage for Notifications push tokens, badges and the
//! Identity session precheck.
//!
//! The test runs production `notifications-server` and `notifications-worker`
//! binaries against the real isolated Identity, PostgreSQL, NATS and Redis
//! services. Task 9.7 provider configuration is validated with a test-only
//! service-account fixture; provider delivery and attempts belong to 9.8 and
//! are not invoked by this test. The worker runs with a long provider-task
//! dispatch interval; task 9.8's task_delivery_e2e covers dispatch.

use async_nats::{jetstream, HeaderMap};
use chrono::{SecondsFormat, Utc};
use redis::aio::MultiplexedConnection;
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tokio::time::sleep;

const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const TEST_ID_INSTANCE: u16 = 7001;
const SERVER_ALL_INSTANCE: u16 = 6420;
const SERVER_DISABLED_INSTANCE: u16 = 6421;
const WORKER_SESSION_INSTANCE: u16 = 6430;
const WORKER_FAILURE_INSTANCE: u16 = 6431;
const OWNER_TTL_MS: u64 = 9_000;
const OWNER_HEARTBEAT_MS: u64 = 3_000;
const PRECHECK_WINDOW_MS: u64 = 120_000;
const SWEEP_INTERVAL_MS: u64 = 250;
const HTTP_TIMEOUT_MS: u64 = 5_000;

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required task-9.6 env {name}"))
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

fn free_bind() -> String {
    let listener =
        std::net::TcpListener::bind("127.0.0.1:0").expect("reserve a local notifications port");
    listener
        .local_addr()
        .expect("local notifications port")
        .to_string()
}

fn owner_key(shard: u32) -> String {
    format!("syncwave:notification:owner:{shard}")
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

async fn request_json(
    client: &Client,
    method: Method,
    url: &str,
    bearer: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = client.request(method, url);
    if let Some(token) = bearer {
        builder = builder.bearer_auth(token);
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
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

async fn api(
    client: &Client,
    base: &str,
    method: Method,
    path: &str,
    bearer: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    request_json(
        client,
        method,
        &format!("{}{}", base.trim_end_matches('/'), path),
        bearer,
        &[],
        body,
    )
    .await
}

async fn api_with_headers(
    client: &Client,
    base: &str,
    method: Method,
    path: &str,
    bearer: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, Value) {
    request_json(
        client,
        method,
        &format!("{}{}", base.trim_end_matches('/'), path),
        bearer,
        headers,
        body,
    )
    .await
}

fn assert_error_shape(value: &Value, code: &str) {
    assert_eq!(value["error"]["code"], code);
    assert!(value["error"]["message"].is_string());
    let request_id = value["error"]["request_id"]
        .as_str()
        .expect("error request_id");
    assert_eq!(request_id.len(), 32);
    assert!(request_id.bytes().all(|byte| byte.is_ascii_hexdigit()));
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

fn notifications_server_env(
    bind: &str,
    instance: u16,
    providers: &str,
) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("SYNCWAVE_BIND".into(), bind.into()),
        (
            "SYNCWAVE_POSTGRES_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL"),
        ),
        (
            "SYNCWAVE_NATS_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL"),
        ),
        ("SYNCWAVE_NATS_USER".into(), "health".into()),
        (
            "SYNCWAVE_NATS_PASSWORD".into(),
            required("NATS_HEALTH_PASSWORD"),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_NATS_USER".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_USER"),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_PASSWORD"),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_REDIS_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL"),
        ),
        (
            "SYNCWAVE_MESSAGE_SHARDS".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS"),
        ),
        (
            "SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(),
            instance.to_string(),
        ),
        (
            "SYNCWAVE_IDENTITY_INTERNAL_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_URL"),
        ),
        (
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_TOKEN"),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS".into(),
            providers.into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE".into(),
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/fcm-test-service-account.json")
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_GETUI_PUSH_URL".into(),
            "https://getui.example/v2/syncwave-test".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_GETUI_APP_KEY".into(),
            "test-getui-app".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_GETUI_MASTER_SECRET".into(),
            "test-getui-secret".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_GETUI_INTENT".into(),
            "intent:#Intent;end".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_GETUI_CHANNEL_ID".into(),
            "test-channel".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_GETUI_CHANNEL_NAME".into(),
            "Test Channel".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_URL".into(),
            "https://jpush.example/v3/push".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_JPUSH_APP_KEY".into(),
            "test-jpush-app".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_JPUSH_MASTER_SECRET".into(),
            "test-jpush-secret".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_INTENT".into(),
            "intent:#Intent;end".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_IOS_PUSH_PRODUCTION".into(),
            "false".into(),
        ),
        ("RUST_LOG".into(), "warn".into()),
    ])
}

async fn wait_server_ready(client: &Client, server: &mut ManagedChild, base: &str) {
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        server.assert_running();
        if let Ok(response) = client
            .get(format!("{}/health/ready", base.trim_end_matches('/')))
            .send()
            .await
        {
            if response.status().is_success() {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "{} did not become ready within {READY_TIMEOUT:?}",
                server.label
            );
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn start_notifications_server(
    label: &str,
    client: &Client,
    instance: u16,
    providers: &str,
) -> (ManagedChild, String) {
    let bind = free_bind();
    let base = format!("http://{bind}");
    let env_map = notifications_server_env(&bind, instance, providers);
    let mut child =
        ManagedChild::spawn(label, env!("CARGO_BIN_EXE_notifications-server"), &env_map);
    wait_server_ready(client, &mut child, &base).await;
    (child, base)
}

fn worker_env(
    instance: u16,
    identity_token: Option<&str>,
    realtime_token: Option<&str>,
) -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "SYNCWAVE_NATS_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL"),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_NATS_USER".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_USER"),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_PASSWORD"),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_REDIS_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL"),
        ),
        (
            "SYNCWAVE_POSTGRES_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL"),
        ),
        (
            "SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(),
            instance.to_string(),
        ),
        (
            "SYNCWAVE_MESSAGE_SHARDS".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS"),
        ),
        (
            "SYNCWAVE_IDENTITY_INTERNAL_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_URL"),
        ),
        (
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN".into(),
            identity_token
                .map(str::to_string)
                .unwrap_or_else(|| required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_TOKEN")),
        ),
        (
            "SYNCWAVE_COLLABORATION_INTERNAL_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_URL"),
        ),
        (
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_TOKEN"),
        ),
        (
            "SYNCWAVE_REALTIME_INTERNAL_URL".into(),
            required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_URL"),
        ),
        (
            "SYNCWAVE_REALTIME_SERVICE_TOKEN".into(),
            realtime_token
                .map(str::to_string)
                .unwrap_or_else(|| required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_TOKEN")),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_OWNER_TTL_MS".into(),
            OWNER_TTL_MS.to_string(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_OWNER_HEARTBEAT_MS".into(),
            OWNER_HEARTBEAT_MS.to_string(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_PRECHECK_WINDOW_MS".into(),
            PRECHECK_WINDOW_MS.to_string(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_SWEEP_INTERVAL_MS".into(),
            SWEEP_INTERVAL_MS.to_string(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_HTTP_TIMEOUT_MS".into(),
            HTTP_TIMEOUT_MS.to_string(),
        ),
        // This regression asserts provider attempts stay at zero while
        // verifying token/session prechecks. Task 9.8's task_delivery_e2e
        // owns dispatch assertions.
        (
            "SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS".into(),
            "3600000".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS".into(),
            "fcm".into(),
        ),
        (
            "SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE".into(),
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/fcm-test-service-account.json")
                .to_string_lossy()
                .into_owned(),
        ),
        ("RUST_LOG".into(), "warn".into()),
    ])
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

async fn stop_worker(worker: &mut ManagedChild, redis: &mut MultiplexedConnection, shards: u32) {
    worker.signal(libc::SIGTERM);
    let status = worker.wait_for_exit(Duration::from_secs(20)).await;
    assert!(status.success(), "graceful notifications-worker shutdown");
    wait_worker_released(redis, shards).await;
}

#[derive(Clone)]
struct PlatformSession {
    access_token: String,
    session_id: SnowflakeId,
    device_id: SnowflakeId,
}

#[derive(Clone)]
struct TestUser {
    id: SnowflakeId,
    sessions: BTreeMap<String, PlatformSession>,
}

impl TestUser {
    fn session(&self, platform: &str) -> &PlatformSession {
        self.sessions
            .get(platform)
            .unwrap_or_else(|| panic!("missing session for platform {platform}"))
    }
}

async fn create_user(client: &Client, identity_base: &str, platforms: &[&str]) -> TestUser {
    let username = unique("nt6_");
    let registered = http_json(
        client,
        Method::POST,
        format!("{}/v1/auth/register", identity_base.trim_end_matches('/')),
        None,
        &[],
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
            &[],
            Some(json!({
                "username": username,
                "password": PASSWORD,
                "device": {
                    "name": format!("task96-{platform}-{index}-{}", &random_correlation_id()[..8]),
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
            &[],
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
            },
        );
    }
    TestUser { id, sessions }
}

#[allow(clippy::too_many_arguments)]
async fn http_json(
    client: &Client,
    method: Method,
    url: String,
    bearer: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<Value>,
    label: &str,
    expected: StatusCode,
) -> Value {
    let (status, value) = request_json(client, method, &url, bearer, headers, body).await;
    if status != expected {
        panic!("{label} failed with status {status}: {value}");
    }
    value
}

async fn put_token(
    client: &Client,
    base: &str,
    provider: &str,
    access: &str,
    token: &str,
) -> (StatusCode, Value) {
    api(
        client,
        base,
        Method::PUT,
        &format!("/v1/push/tokens/{provider}"),
        Some(access),
        Some(json!({"token": token})),
    )
    .await
}

async fn get_tokens(client: &Client, base: &str, access: &str) -> (StatusCode, Value) {
    api(
        client,
        base,
        Method::GET,
        "/v1/push/tokens",
        Some(access),
        None,
    )
    .await
}

async fn delete_token(
    client: &Client,
    base: &str,
    provider: &str,
    access: &str,
) -> (StatusCode, Value) {
    api(
        client,
        base,
        Method::DELETE,
        &format!("/v1/push/tokens/{provider}"),
        Some(access),
        None,
    )
    .await
}

async fn put_badge(client: &Client, base: &str, access: &str, badge: Value) -> (StatusCode, Value) {
    api(
        client,
        base,
        Method::PUT,
        "/v1/push/badge",
        Some(access),
        Some(json!({"badge": badge})),
    )
    .await
}

async fn get_badge(client: &Client, base: &str, access: &str) -> (StatusCode, Value) {
    api(
        client,
        base,
        Method::GET,
        "/v1/push/badge",
        Some(access),
        None,
    )
    .await
}

fn assert_token_metadata(value: &Value, provider: &str, platform: &str) -> SnowflakeId {
    let object = value.as_object().expect("push token metadata object");
    let keys: BTreeSet<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "created_at",
            "platform",
            "provider",
            "state",
            "token_id",
            "updated_at"
        ])
    );
    assert_eq!(value["provider"], provider);
    assert_eq!(value["platform"], platform);
    assert_eq!(value["state"], "active");
    snowflake(&value["token_id"])
}

async fn token_state(db: &PgPool, token_id: SnowflakeId) -> String {
    sqlx::query_scalar("SELECT state FROM push_tokens WHERE token_id = $1")
        .bind(token_id)
        .fetch_one(db)
        .await
        .expect("read real push token state")
}

async fn token_session(db: &PgPool, token_id: SnowflakeId) -> (SnowflakeId, SnowflakeId) {
    let row: (SnowflakeId, SnowflakeId) =
        sqlx::query_as("SELECT user_id, session_id FROM push_tokens WHERE token_id = $1")
            .bind(token_id)
            .fetch_one(db)
            .await
            .expect("read real token binding");
    row
}

async fn active_tokens_for_session(db: &PgPool, session_id: SnowflakeId) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM push_tokens WHERE session_id = $1 AND state = 'active'",
    )
    .bind(session_id)
    .fetch_one(db)
    .await
    .expect("count active session push tokens")
}

async fn token_hash_len(db: &PgPool, token_id: SnowflakeId) -> i32 {
    sqlx::query_scalar("SELECT octet_length(token_hash) FROM push_tokens WHERE token_id = $1")
        .bind(token_id)
        .fetch_one(db)
        .await
        .expect("read push token hash length")
}

async fn badge_db(db: &PgPool, session: &PlatformSession, user_id: SnowflakeId) -> Option<i32> {
    sqlx::query_scalar(
        "SELECT badge_count FROM push_device_states \
         WHERE user_id = $1 AND device_id = $2 AND session_id = $3",
    )
    .bind(user_id)
    .bind(session.device_id)
    .bind(session.session_id)
    .fetch_optional(db)
    .await
    .expect("read real push badge state")
}

async fn connect_nats(user: &str, password: &str) -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password(user.to_string(), password.to_string())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL"))
        .await
        .unwrap_or_else(|_| panic!("real NATS user {user} did not connect"))
}

struct PublishedIntent {
    intent_id: SnowflakeId,
}

async fn publish_intent(
    js: &jetstream::Context,
    ids: &IdGenerator,
    shards: u32,
    target_user_id: SnowflakeId,
    sender_id: SnowflakeId,
    target_platform: &str,
) -> PublishedIntent {
    let intent_id = ids.next().expect("test intent id");
    let message_id = ids.next().expect("test message id");
    let room_id = ids.next().expect("test room id");
    assert_ne!(sender_id, target_user_id);
    let payload = json!({
        "version": 1,
        "event_type": "notification.offline_push",
        "intent_id": intent_id.to_string(),
        "created_at": Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        "data": {
            "message_id": message_id.to_string(),
            "room_id": room_id.to_string(),
            "room_seq": 1,
            "sender_id": sender_id.to_string(),
            "target_user_id": target_user_id.to_string(),
            "target_platforms": [target_platform],
            "room_acl_version": 1,
            "offline_push": {
                "title": "Task 9.6 title",
                "desc": "Task 9.6 desc",
                "ex": "{\"test\":true}",
                "ios_push_sound": "default"
            }
        }
    });
    let shard = shard_for_room(room_id, shards);
    let mut headers = HeaderMap::new();
    headers.insert("Nats-Msg-Id", format!("task96-intent-{intent_id}"));
    let publish = js
        .publish_with_headers(
            intent_subject(shard),
            headers,
            serde_json::to_vec(&payload)
                .expect("serialize intent")
                .into(),
        )
        .await
        .expect("publish test intent to real JetStream");
    publish.await.expect("test intent publish PubAck");
    PublishedIntent { intent_id }
}

async fn wait_intent_state(db: &PgPool, intent_id: SnowflakeId, expected: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let state: Option<String> =
            sqlx::query_scalar("SELECT state FROM notification_intents WHERE intent_id = $1")
                .bind(intent_id)
                .fetch_optional(db)
                .await
                .expect("read real notification intent state");
        if state.as_deref() == Some(expected) {
            return;
        }
        if Instant::now() >= deadline {
            panic!("notification intent {intent_id} did not reach {expected}: {state:?}");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

#[derive(Debug, sqlx::FromRow)]
struct TaskRow {
    token_id: SnowflakeId,
    state: String,
    last_error_code: Option<String>,
    attempts: i32,
}

async fn wait_task_rows(db: &PgPool, intent_id: SnowflakeId) -> Vec<TaskRow> {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let rows: Vec<TaskRow> = sqlx::query_as(
            "SELECT token_id, state, last_error_code, attempts \
             FROM notification_tasks WHERE intent_id = $1 ORDER BY task_id",
        )
        .bind(intent_id)
        .fetch_all(db)
        .await
        .expect("read real notification task rows");
        if !rows.is_empty() {
            return rows;
        }
        if Instant::now() >= deadline {
            panic!("notification intent {intent_id} did not create real task rows");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn task_count(db: &PgPool, intent_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM notification_tasks WHERE intent_id = $1")
        .bind(intent_id)
        .fetch_one(db)
        .await
        .expect("count real notification tasks")
}

async fn wait_token_state(db: &PgPool, token_id: SnowflakeId, expected: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let state: Option<String> =
            sqlx::query_scalar("SELECT state FROM push_tokens WHERE token_id = $1")
                .bind(token_id)
                .fetch_optional(db)
                .await
                .expect("read real push token state");
        if state.as_deref() == Some(expected) {
            return;
        }
        if Instant::now() >= deadline {
            panic!("push token {token_id} did not reach {expected}: {state:?}");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notifications_push_tokens_badges_and_session_precheck_are_real() {
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("real HTTP client");
    let identity_base = required("SYNCWAVE_TEST_IDENTITY_URL");
    let collaboration_base = required("SYNCWAVE_TEST_COLLABORATION_URL");
    let realtime_base = required("SYNCWAVE_TEST_REALTIME_URL");
    for base in [&identity_base, &collaboration_base, &realtime_base] {
        wait_health_ready(&client, base).await;
    }
    let db = connect_postgres(&required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL")).await;
    let mut redis = connect_redis(&required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL")).await;
    let shards: u32 = required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS")
        .parse()
        .expect("numeric notification shards");
    let ids = IdGenerator::new(IdNamespace::Test, TEST_ID_INSTANCE).expect("test id generator");
    let nats = connect_nats(
        "realtime-push",
        &required("SYNCWAVE_TEST_NATS_REALTIME_PUSH_PASSWORD"),
    )
    .await;
    let js = jetstream::new(nats);

    let (_server_all, server_all) = start_notifications_server(
        "task96-all-providers",
        &client,
        SERVER_ALL_INSTANCE,
        "fcm,getui,jpush",
    )
    .await;

    let owner = create_user(&client, &identity_base, &["ios", "android", "web"]).await;
    let other = create_user(&client, &identity_base, &["ios", "android", "web"]).await;
    let disabled_user = create_user(&client, &identity_base, &["ios", "android"]).await;
    let session_user = create_user(&client, &identity_base, &["ios", "android"]).await;
    let failure_user = create_user(&client, &identity_base, &["ios"]).await;

    // Unauthenticated, malformed, and service-token callers are rejected.
    let (status, body) = get_tokens(&client, &server_all, "not-a-real-access-token").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_error_shape(&body, "unauthorized");
    let no_auth = api(
        &client,
        &server_all,
        Method::GET,
        "/v1/push/tokens",
        None,
        None,
    )
    .await;
    assert_eq!(no_auth.0, StatusCode::UNAUTHORIZED);
    assert_error_shape(&no_auth.1, "unauthorized");
    let service_token = required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_TOKEN");
    let realtime_identity_token = required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_REALTIME_TOKEN");
    let (status, body) = get_tokens(&client, &server_all, &service_token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_error_shape(&body, "unauthorized");

    let owner_ios = owner.session("ios");
    let owner_android = owner.session("android");
    let owner_web = owner.session("web");
    let other_ios = other.session("ios");
    let other_android = other.session("android");
    let other_web = other.session("web");

    // Provider/platform matrix and idempotent/rotating registration.
    let ios_fcm_1 = format!("fcm-ios-{}", random_correlation_id());
    let (status, first) = put_token(
        &client,
        &server_all,
        "fcm",
        &owner_ios.access_token,
        &ios_fcm_1,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let first_id = assert_token_metadata(&first, "fcm", "ios");
    assert!(!first.to_string().contains(&ios_fcm_1));
    assert_eq!(token_hash_len(&db, first_id).await, 32);
    let (status, repeated) = put_token(
        &client,
        &server_all,
        "fcm",
        &owner_ios.access_token,
        &ios_fcm_1,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(repeated, first);
    assert_eq!(
        active_tokens_for_session(&db, owner_ios.session_id).await,
        1
    );

    let ios_fcm_2 = format!("fcm-ios-{}", random_correlation_id());
    let (status, rotated) = put_token(
        &client,
        &server_all,
        "fcm",
        &owner_ios.access_token,
        &ios_fcm_2,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rotated_id = assert_token_metadata(&rotated, "fcm", "ios");
    assert_ne!(rotated_id, first_id);
    assert_eq!(token_state(&db, first_id).await, "revoked");
    assert_eq!(token_state(&db, rotated_id).await, "active");
    let (status, listed) = get_tokens(&client, &server_all, &owner_ios.access_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["tokens"].as_array().expect("tokens array").len(), 1);
    assert_eq!(listed["tokens"][0]["token_id"], rotated["token_id"]);
    assert_eq!(
        assert_token_metadata(&listed["tokens"][0], "fcm", "ios"),
        rotated_id
    );
    assert!(!listed.to_string().contains(&ios_fcm_2));

    let ios_jpush = format!("jpush-ios-{}", random_correlation_id());
    let (status, ios_jpush_response) = put_token(
        &client,
        &server_all,
        "jpush",
        &owner_ios.access_token,
        &ios_jpush,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ios_jpush_id = assert_token_metadata(&ios_jpush_response, "jpush", "ios");
    assert_eq!(token_state(&db, rotated_id).await, "revoked");
    assert_eq!(
        active_tokens_for_session(&db, owner_ios.session_id).await,
        1
    );

    let android_fcm = format!("fcm-android-{}", random_correlation_id());
    let (status, android_fcm_response) = put_token(
        &client,
        &server_all,
        "fcm",
        &owner_android.access_token,
        &android_fcm,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let android_fcm_id = assert_token_metadata(&android_fcm_response, "fcm", "android");
    let android_jpush = format!("jpush-android-{}", random_correlation_id());
    let (status, android_jpush_response) = put_token(
        &client,
        &server_all,
        "jpush",
        &owner_android.access_token,
        &android_jpush,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let android_jpush_id = assert_token_metadata(&android_jpush_response, "jpush", "android");
    assert_eq!(token_state(&db, android_fcm_id).await, "revoked");
    let android_getui = format!("getui-android-{}", random_correlation_id());
    let (status, android_getui_response) = put_token(
        &client,
        &server_all,
        "getui",
        &owner_android.access_token,
        &android_getui,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let android_getui_id = assert_token_metadata(&android_getui_response, "getui", "android");
    assert_eq!(token_state(&db, android_jpush_id).await, "revoked");

    let web_fcm = format!("fcm-web-{}", random_correlation_id());
    let (status, web_fcm_response) = put_token(
        &client,
        &server_all,
        "fcm",
        &owner_web.access_token,
        &web_fcm,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let web_fcm_id = assert_token_metadata(&web_fcm_response, "fcm", "web");
    for (provider, access) in [
        ("jpush", &owner_web.access_token),
        ("getui", &owner_web.access_token),
    ] {
        let (status, body) = put_token(
            &client,
            &server_all,
            provider,
            access,
            &format!("unsupported-{}", random_correlation_id()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{provider}/web");
        assert_error_shape(&body, "push_provider_unsupported");
    }
    let (status, body) = put_token(
        &client,
        &server_all,
        "getui",
        &owner_ios.access_token,
        &android_getui,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "push_provider_unsupported");

    for (label, provider, access, body_value) in [
        (
            "unknown-provider",
            "apns",
            owner_ios.access_token.as_str(),
            json!({"token": "ignored"}),
        ),
        (
            "empty-token",
            "fcm",
            owner_web.access_token.as_str(),
            json!({"token": ""}),
        ),
        (
            "control-token",
            "fcm",
            owner_web.access_token.as_str(),
            json!({"token": "line\nbreak"}),
        ),
        (
            "space-token",
            "fcm",
            owner_web.access_token.as_str(),
            json!({"token": "space token"}),
        ),
        (
            "oversize-token",
            "fcm",
            owner_web.access_token.as_str(),
            json!({"token": "x".repeat(4097)}),
        ),
        (
            "unknown-body-field",
            "fcm",
            owner_web.access_token.as_str(),
            json!({"token": format!("valid-{}", random_correlation_id()), "user_id": owner.id.to_string()}),
        ),
        (
            "missing-token-field",
            "fcm",
            owner_web.access_token.as_str(),
            json!({}),
        ),
    ] {
        let (status, body) = api(
            &client,
            &server_all,
            Method::PUT,
            &format!("/v1/push/tokens/{provider}"),
            Some(access),
            Some(body_value),
        )
        .await;
        if label == "unknown-provider" {
            assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
            assert_error_shape(&body, "invalid_provider");
        } else if label == "unknown-body-field" || label == "missing-token-field" {
            assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
            assert_error_shape(&body, "invalid_request");
        } else {
            assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
            assert_error_shape(&body, "invalid_push_token");
        }
    }
    let (status, body) = api(
        &client,
        &server_all,
        Method::PUT,
        "/v1/push/tokens/fcm?user_id=1&session_id=2",
        Some(&owner_web.access_token),
        Some(json!({"token": format!("query-{}", random_correlation_id())})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "invalid_request");
    assert_eq!(
        active_tokens_for_session(&db, owner_web.session_id).await,
        1
    );

    // Cross-user and cross-session token conflicts are rejected without taking
    // over the first binding.
    for (label, access, provider, token_value) in [
        (
            "other-ios-jpush",
            &other_ios.access_token,
            "jpush",
            &ios_jpush,
        ),
        (
            "other-ios-web-fcm",
            &other_ios.access_token,
            "fcm",
            &web_fcm,
        ),
        (
            "owner-android-web-fcm",
            &owner_android.access_token,
            "fcm",
            &web_fcm,
        ),
    ] {
        let (status, body) = put_token(&client, &server_all, provider, access, token_value).await;
        assert_eq!(status, StatusCode::CONFLICT, "{label}");
        assert_error_shape(&body, "push_token_conflict");
    }
    let (status, empty) = get_tokens(&client, &server_all, &other_ios.access_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(empty["tokens"].as_array().expect("empty tokens").len(), 0);

    let other_ios_token = format!("fcm-other-ios-{}", random_correlation_id());
    let (status, other_ios_response) = put_token(
        &client,
        &server_all,
        "fcm",
        &other_ios.access_token,
        &other_ios_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let other_ios_id = assert_token_metadata(&other_ios_response, "fcm", "ios");
    let (status, body) = put_token(
        &client,
        &server_all,
        "fcm",
        &owner_ios.access_token,
        &other_ios_token,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_error_shape(&body, "push_token_conflict");

    let (status, _) = delete_token(&client, &server_all, "fcm", &owner_ios.access_token).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(token_state(&db, other_ios_id).await, "active");
    let (status, _) = delete_token(&client, &server_all, "fcm", &other_ios.access_token).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = delete_token(&client, &server_all, "fcm", &other_ios.access_token).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(token_state(&db, other_ios_id).await, "revoked");

    // Identity fields in headers or query parameters never override the
    // verified session.
    let spoof_token = format!("fcm-other-android-{}", random_correlation_id());
    let (status, spoofed) = api_with_headers(
        &client,
        &server_all,
        Method::PUT,
        "/v1/push/tokens/fcm",
        Some(&other_android.access_token),
        &[
            ("x-user-id", &owner.id.to_string()),
            ("x-syncwave-service", "realtime"),
        ],
        Some(json!({"token": spoof_token})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let spoofed_id = assert_token_metadata(&spoofed, "fcm", "android");
    let (spoofed_user, spoofed_session) = token_session(&db, spoofed_id).await;
    assert_eq!(spoofed_user, other.id);
    assert_eq!(spoofed_session, other_android.session_id);

    // Badge state is per verified user/device/session and never copied to
    // another device; no row is fabricated as zero.
    let (status, initial_badge) = get_badge(&client, &server_all, &owner_ios.access_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(initial_badge, json!({"badge": null, "updated_at": null}));
    for (access, badge) in [
        (&owner_ios.access_token, 5),
        (&owner_android.access_token, 8),
        (&owner_web.access_token, 9),
        (&other_ios.access_token, 2),
    ] {
        let (status, body) = put_badge(&client, &server_all, access, json!(badge)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["badge"], badge);
        assert!(body["updated_at"].is_string());
    }
    assert_eq!(badge_db(&db, owner_ios, owner.id).await, Some(5));
    assert_eq!(badge_db(&db, owner_android, owner.id).await, Some(8));
    assert_eq!(badge_db(&db, owner_web, owner.id).await, Some(9));
    assert_eq!(badge_db(&db, other_ios, other.id).await, Some(2));
    let (status, body) = get_badge(&client, &server_all, &owner_ios.access_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["badge"], 5);
    let (status, body) = get_badge(&client, &server_all, &owner_android.access_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["badge"], 8);
    let (status, body) = put_badge(&client, &server_all, &owner_ios.access_token, json!(0)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["badge"], 0);
    let (status, body) = put_badge(
        &client,
        &server_all,
        &owner_ios.access_token,
        json!(1_000_000),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["badge"], 1_000_000);
    for (label, body_value, expected_code) in [
        ("negative", json!({"badge": -1}), "badge_out_of_range"),
        (
            "too-large",
            json!({"badge": 1_000_001}),
            "badge_out_of_range",
        ),
        ("wrong-type", json!({"badge": "5"}), "invalid_request"),
        (
            "unknown-field",
            json!({"badge": 5, "user_id": owner.id.to_string()}),
            "invalid_request",
        ),
        ("missing-badge", json!({}), "invalid_request"),
    ] {
        let (status, body) = api(
            &client,
            &server_all,
            Method::PUT,
            "/v1/push/badge",
            Some(&owner_ios.access_token),
            Some(body_value),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_error_shape(&body, expected_code);
    }
    let (status, body) = api(
        &client,
        &server_all,
        Method::PUT,
        "/v1/push/badge?user_id=1",
        Some(&owner_ios.access_token),
        Some(json!({"badge": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error_shape(&body, "invalid_request");

    // A revoked old session must not block a new session from rebinding the
    // same provider token; the old binding is audited and invalidated.
    let (status, _) = api(
        &client,
        &identity_base,
        Method::POST,
        "/v1/auth/logout",
        Some(&owner_web.access_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = get_tokens(&client, &server_all, &owner_web.access_token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_error_shape(&body, "unauthorized");
    let (status, body) = get_badge(&client, &server_all, &owner_web.access_token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_error_shape(&body, "unauthorized");
    let (status, rebound) = put_token(
        &client,
        &server_all,
        "fcm",
        &other_web.access_token,
        &web_fcm,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rebound_id = assert_token_metadata(&rebound, "fcm", "web");
    assert_eq!(token_state(&db, web_fcm_id).await, "invalid");
    assert_eq!(token_state(&db, rebound_id).await, "active");
    assert_eq!(badge_db(&db, owner_web, owner.id).await, Some(9));
    assert_eq!(badge_db(&db, other_web, other.id).await, None);

    // A second server with only fcm enabled must reject the known-but-disabled
    // providers with a stable configuration error.
    let (_server_disabled, server_disabled) =
        start_notifications_server("task96-fcm-only", &client, SERVER_DISABLED_INSTANCE, "fcm")
            .await;
    for (provider, access, platform) in [
        ("jpush", &disabled_user.session("ios").access_token, "ios"),
        (
            "getui",
            &disabled_user.session("android").access_token,
            "android",
        ),
    ] {
        let (status, body) = put_token(
            &client,
            &server_disabled,
            provider,
            access,
            &format!("disabled-{}", random_correlation_id()),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{platform}/{provider}"
        );
        assert_error_shape(&body, "push_provider_not_configured");
    }
    let disabled_fcm = format!("fcm-disabled-{}", random_correlation_id());
    let (status, disabled_fcm_response) = put_token(
        &client,
        &server_disabled,
        "fcm",
        &disabled_user.session("ios").access_token,
        &disabled_fcm,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let disabled_fcm_id = assert_token_metadata(&disabled_fcm_response, "fcm", "ios");

    // Worker precheck: a revoked Identity session invalidates only the targeted
    // device token/tasks; another device token is untouched.
    let session_token = format!("fcm-session-{}", random_correlation_id());
    let (status, session_token_response) = put_token(
        &client,
        &server_all,
        "fcm",
        &session_user.session("ios").access_token,
        &session_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session_token_id = assert_token_metadata(&session_token_response, "fcm", "ios");
    let session_android_token = format!("fcm-session-android-{}", random_correlation_id());
    let (status, session_android_response) = put_token(
        &client,
        &server_all,
        "fcm",
        &session_user.session("android").access_token,
        &session_android_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session_android_token_id =
        assert_token_metadata(&session_android_response, "fcm", "android");
    let (status, _) = api(
        &client,
        &identity_base,
        Method::POST,
        "/v1/auth/logout",
        Some(&session_user.session("ios").access_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let inactive_intent = publish_intent(&js, &ids, shards, session_user.id, owner.id, "ios").await;
    // owner.android has an active GeTui token, but this worker is configured
    // with only FCM enabled. The disabled provider must not produce tasks.
    let disabled_provider_intent =
        publish_intent(&js, &ids, shards, owner.id, other.id, "android").await;

    let mut session_worker = ManagedChild::spawn(
        "task96-session-worker",
        env!("CARGO_BIN_EXE_notifications-worker"),
        &worker_env(WORKER_SESSION_INSTANCE, None, None),
    );
    wait_worker_owned(&mut session_worker, &mut redis, shards).await;
    wait_intent_state(&db, inactive_intent.intent_id, "processed").await;
    wait_intent_state(&db, disabled_provider_intent.intent_id, "no_target").await;
    assert_eq!(task_count(&db, disabled_provider_intent.intent_id).await, 0);
    wait_token_state(&db, session_token_id, "invalid").await;
    assert_eq!(token_state(&db, session_android_token_id).await, "active");
    let session_tasks = wait_task_rows(&db, inactive_intent.intent_id).await;
    assert_eq!(session_tasks.len(), 1);
    assert_eq!(session_tasks[0].token_id, session_token_id);
    assert_eq!(session_tasks[0].state, "skipped");
    assert_eq!(
        session_tasks[0].last_error_code.as_deref(),
        Some("push_token_invalid")
    );
    assert_eq!(session_tasks[0].attempts, 0);
    stop_worker(&mut session_worker, &mut redis, shards).await;

    // A dependency failure during the Identity status batch must not allow the
    // task to proceed or silently invalidate the active token.
    let failure_old = format!("fcm-failure-old-{}", random_correlation_id());
    let (status, failure_old_response) = put_token(
        &client,
        &server_all,
        "fcm",
        &failure_user.session("ios").access_token,
        &failure_old,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let failure_old_id = assert_token_metadata(&failure_old_response, "fcm", "ios");
    let failure_new = format!("fcm-failure-new-{}", random_correlation_id());
    let (status, failure_new_response) = put_token(
        &client,
        &server_all,
        "fcm",
        &failure_user.session("ios").access_token,
        &failure_new,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let failure_new_id = assert_token_metadata(&failure_new_response, "fcm", "ios");
    assert_eq!(token_state(&db, failure_old_id).await, "revoked");
    let failure_intent = publish_intent(&js, &ids, shards, failure_user.id, owner.id, "ios").await;
    let mut failure_worker = ManagedChild::spawn(
        "task96-identity-failure-worker",
        env!("CARGO_BIN_EXE_notifications-worker"),
        &worker_env(
            WORKER_FAILURE_INSTANCE,
            Some(&realtime_identity_token),
            Some(&format!(
                "task96-invalid-realtime-service-token-{}",
                random_correlation_id()
            )),
        ),
    );
    wait_worker_owned(&mut failure_worker, &mut redis, shards).await;
    let failure_tasks = wait_task_rows(&db, failure_intent.intent_id).await;
    assert_eq!(failure_tasks.len(), 1);
    assert_eq!(failure_tasks[0].token_id, failure_new_id);
    sleep(Duration::from_secs(2)).await;
    let intent_state: String =
        sqlx::query_scalar("SELECT state FROM notification_intents WHERE intent_id = $1")
            .bind(failure_intent.intent_id)
            .fetch_one(&db)
            .await
            .expect("read dependency-failure intent state");
    assert_eq!(intent_state, "received");
    let failure_task_now: TaskRow = sqlx::query_as(
        "SELECT token_id, state, last_error_code, attempts \
         FROM notification_tasks WHERE intent_id = $1",
    )
    .bind(failure_intent.intent_id)
    .fetch_one(&db)
    .await
    .expect("read dependency-failure task");
    assert_eq!(failure_task_now.token_id, failure_new_id);
    assert_eq!(failure_task_now.state, "pending");
    assert_eq!(failure_task_now.last_error_code, None);
    assert_eq!(failure_task_now.attempts, 0);
    assert_eq!(token_state(&db, failure_new_id).await, "active");
    let attempts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notification_attempts WHERE task_id IN \
         (SELECT task_id FROM notification_tasks WHERE intent_id = $1)",
    )
    .bind(failure_intent.intent_id)
    .fetch_one(&db)
    .await
    .expect("count provider attempts");
    assert_eq!(attempts, 0);
    stop_worker(&mut failure_worker, &mut redis, shards).await;

    // Tokens beyond the target device/user remain active.
    assert_eq!(token_state(&db, disabled_fcm_id).await, "active");
    assert_eq!(token_state(&db, android_getui_id).await, "active");
    assert_eq!(token_state(&db, ios_jpush_id).await, "active");
    assert_eq!(token_state(&db, web_fcm_id).await, "invalid");
    assert_eq!(token_state(&db, session_android_token_id).await, "active");
    assert_eq!(token_state(&db, spoofed_id).await, "active");
    assert_eq!(token_state(&db, rebound_id).await, "active");
    assert_eq!(token_state(&db, failure_new_id).await, "active");
    let attempts_total: i64 = sqlx::query_scalar("SELECT count(*) FROM notification_attempts")
        .fetch_one(&db)
        .await
        .expect("count all provider attempts");
    assert_eq!(attempts_total, 0);
}
