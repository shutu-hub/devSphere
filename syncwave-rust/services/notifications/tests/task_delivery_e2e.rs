#![cfg(feature = "integration")]

use async_nats::{jetstream, HeaderMap as NatsHeaderMap};
use axum::{
    body::Body,
    extract::State,
    http::{
        header::{AUTHORIZATION, CONTENT_TYPE},
        HeaderMap, HeaderValue, StatusCode as AxumStatusCode,
    },
    response::Response,
    routing::post,
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{DateTime, SecondsFormat, Utc};
use redis::aio::MultiplexedConnection;
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    env,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tokio::task::JoinHandle;
use tokio::time::sleep;

const PASSWORD: &str = "correct horse battery";
const WAIT_TIMEOUT: Duration = Duration::from_secs(40);
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const JPUSH_APP_KEY: &str = "task98-jpush-app";
const JPUSH_MASTER_SECRET: &str = "task98-jpush-secret";
const JPUSH_PUSH_INTENT: &str = "intent:#Intent;end";
const STREAM_INTENTS: &str = "SYNCWAVE_NOTIFICATION_INTENTS";
const STREAM_DLQ: &str = "SYNCWAVE_NOTIFICATION_DLQ";
const MESSAGE_SENTINEL: &str = "TASK98-FULL-BODY-SENTINEL";
const TASK_SHARDS: u32 = 1;
const TARGET_ID_INSTANCE: u16 = 6502;
const WORKER_INSTANCE_A: u16 = 6450;
const WORKER_INSTANCE_B: u16 = 6451;
const OWNER_TTL_MS: u64 = 9_000;
const OWNER_HEARTBEAT_MS: u64 = 3_000;
const HTTP_TIMEOUT_MS: u64 = 1_500;
const TASK_LEASE_MS: u64 = 3_000;
const TASK_DISPATCH_INTERVAL_MS: u64 = 100;
const TASK_MAX_ATTEMPTS: i32 = 3;
const TASK_INITIAL_BACKOFF_MS: u64 = 1_000;
const TASK_MAX_BACKOFF_MS: u64 = 2_000;
const PRECHECK_WINDOW_MS: u64 = 120_000;
const SWEEP_INTERVAL_MS: u64 = 250;
const PERMISSION_CODE: &str = "permission_recheck_failed";
const TOKEN_INVALID_CODE: &str = "push_token_invalid";
const PROVIDER_UNAVAILABLE_CODE: &str = "provider_unavailable";
const PROVIDER_REJECTED_CODE: &str = "provider_rejected";
const PROVIDER_UNKNOWN_CODE: &str = "provider_unknown_outcome";
const PROVIDER_DISABLED_CODE: &str = "provider_not_configured";

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required task-9.8 env {name}"))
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

async fn connect_nats(user: &str, password: &str) -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password(user.to_string(), password.to_string())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&required("SYNCWAVE_TEST_NATS_URL"))
        .await
        .unwrap_or_else(|_| panic!("real NATS user {user} did not connect"))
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
    let username = unique("nt98_");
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
                    "name": format!("task98-{platform}-{index}-{}", &random_correlation_id()[..8]),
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
        let session_platform = entry["platform"].as_str().expect("session platform");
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

async fn set_global_recv_opt(
    client: &Client,
    identity_base: &str,
    user: &TestUser,
    platform: &str,
    value: i64,
) {
    http_json(
        client,
        Method::PUT,
        format!(
            "{}/v1/users/{}/global-recv-opt",
            identity_base.trim_end_matches('/'),
            user.id
        ),
        Some(user.token(platform)),
        Some(json!({"global_recv_msg_opt": value})),
        "set real user global receive option",
        StatusCode::OK,
    )
    .await;
}

struct TokenFixture {
    token_id: SnowflakeId,
    token: String,
}

async fn insert_push_token(
    db: &PgPool,
    ids: &IdGenerator,
    user: &TestUser,
    platform: &str,
    provider: &str,
    badge: Option<i32>,
) -> TokenFixture {
    let session = user.session(platform);
    let token_id = ids.next().expect("test push token id");
    let token = format!("task98-{provider}-{}-{platform}", token_id.get());
    let mut token_hash = [0x98u8; 32];
    token_hash[..8].copy_from_slice(&token_id.get().to_be_bytes());
    sqlx::query(
        "INSERT INTO push_tokens \
             (token_id, user_id, device_id, session_id, platform, provider, token, token_hash, state) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'active')",
    )
    .bind(token_id)
    .bind(user.id)
    .bind(session.device_id)
    .bind(session.session_id)
    .bind(platform)
    .bind(provider)
    .bind(&token)
    .bind(&token_hash[..])
    .execute(db)
    .await
    .expect("insert real push token fixture");
    if let Some(badge_count) = badge {
        sqlx::query(
            "INSERT INTO push_device_states \
                 (user_id, device_id, session_id, platform, badge_count) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (user_id, device_id, session_id) DO UPDATE \
             SET badge_count = EXCLUDED.badge_count, platform = EXCLUDED.platform, updated_at = now()",
        )
        .bind(user.id)
        .bind(session.device_id)
        .bind(session.session_id)
        .bind(platform)
        .bind(badge_count)
        .execute(db)
        .await
        .expect("insert real push badge fixture");
    }
    TokenFixture { token_id, token }
}

async fn seed_group_room(
    db: &PgPool,
    ids: &IdGenerator,
    sender_id: SnowflakeId,
    member_ids: &[SnowflakeId],
    message_count: usize,
) -> (SnowflakeId, Vec<(SnowflakeId, i64)>) {
    let room_id = ids.next().expect("test room id");
    sqlx::query(
        "INSERT INTO rooms \
             (id, type, name, created_by, last_seq, last_change_seq, acl_version) \
         VALUES ($1, 'group', $2, $3, $4, 0, 1)",
    )
    .bind(room_id)
    .bind("Task 9.8 delivery fixture")
    .bind(sender_id)
    .bind(i64::try_from(message_count).expect("message count"))
    .execute(db)
    .await
    .expect("insert real room fixture");
    sqlx::query(
        "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, join_source) \
         VALUES ($1, $2, 1, 'owner', 0, 0, 'create')",
    )
    .bind(room_id)
    .bind(sender_id)
    .execute(db)
    .await
    .expect("insert real owner fixture");
    for member_id in member_ids {
        sqlx::query(
            "INSERT INTO room_members \
                 (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, join_source) \
             VALUES ($1, $2, 1, 'member', 0, 0, 'legacy')",
        )
        .bind(room_id)
        .bind(member_id)
        .execute(db)
        .await
        .expect("insert real member fixture");
    }
    let mut messages = Vec::with_capacity(message_count);
    for index in 0..message_count {
        let room_seq = i64::try_from(index + 1).expect("room sequence");
        let message_id = ids.next().expect("test message id");
        sqlx::query(
            "INSERT INTO messages \
                 (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
                  content_type, content) \
             VALUES ($1, $2, $3, $4, $5, $6, 'text', $7)",
        )
        .bind(message_id)
        .bind(room_id)
        .bind(room_seq)
        .bind(sender_id)
        .bind(format!("task98-client-{index}"))
        .bind(vec![0x5au8; 32])
        .bind(format!("{MESSAGE_SENTINEL} message {index}"))
        .execute(db)
        .await
        .expect("insert real message fixture");
        messages.push((message_id, room_seq));
    }
    (room_id, messages)
}

#[allow(clippy::too_many_arguments)]
fn intent_payload(
    intent_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    target_user_id: SnowflakeId,
    target_platforms: &[&str],
    title: &str,
    desc: &str,
    ex: &str,
    ios_push_sound: &str,
) -> Value {
    let mut target_platforms = target_platforms.to_vec();
    target_platforms.sort_unstable();
    json!({
        "version": 1,
        "event_type": "notification.offline_push",
        "intent_id": intent_id.to_string(),
        "created_at": Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        "data": {
            "message_id": message_id.to_string(),
            "room_id": room_id.to_string(),
            "room_seq": room_seq,
            "sender_id": sender_id.to_string(),
            "target_user_id": target_user_id.to_string(),
            "target_platforms": target_platforms,
            "room_acl_version": 1,
            "offline_push": {
                "title": title,
                "desc": desc,
                "ex": ex,
                "ios_push_sound": ios_push_sound
            }
        }
    })
}

async fn publish_intent(
    js: &jetstream::Context,
    room_id: SnowflakeId,
    payload: &Value,
    header: &str,
) {
    let shard = shard_for_room(room_id, TASK_SHARDS);
    let mut headers = NatsHeaderMap::new();
    headers.insert("Nats-Msg-Id", header.to_string());
    let bytes = serde_json::to_vec(payload).expect("serialize intent");
    let ack = js
        .publish_with_headers(intent_subject(shard), headers, bytes.into())
        .await
        .expect("publish real intent");
    ack.await.expect("real intent pub ack");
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

async fn wait_task_dlq_message(
    js: &jetstream::Context,
    task_id: SnowflakeId,
    worker: &mut ManagedChild,
) -> Value {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    let source_id = task_id.to_string();
    loop {
        worker.assert_running();
        if let Some(message) = read_dlq_messages(js).await.into_iter().find(|message| {
            message.get("source_type").and_then(Value::as_str) == Some("task")
                && message.get("source_id").and_then(Value::as_str) == Some(&source_id)
        }) {
            return message;
        }
        if Instant::now() >= deadline {
            panic!("task {task_id} DLQ message was not published");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

#[derive(Clone)]
struct StubReply {
    status: u16,
    body: String,
    delay: Duration,
}

impl StubReply {
    fn success() -> Self {
        Self {
            status: 200,
            body: r#"{"sendno":0,"msg_id":1}"#.to_string(),
            delay: Duration::ZERO,
        }
    }

    fn http(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.to_string(),
            delay: Duration::ZERO,
        }
    }

    fn delayed(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

struct CapturedJpush {
    authorization: String,
    registration_id: String,
    body: Value,
}

struct JpushState {
    plans: HashMap<String, VecDeque<StubReply>>,
    requests: Vec<CapturedJpush>,
}

#[derive(Clone)]
struct JpushStub {
    state: Arc<Mutex<JpushState>>,
    base_url: String,
}

impl JpushStub {
    async fn start() -> (Self, JoinHandle<()>) {
        let mut stub = Self {
            state: Arc::new(Mutex::new(JpushState {
                plans: HashMap::new(),
                requests: Vec::new(),
            })),
            base_url: String::new(),
        };
        let app = Router::new()
            .route("/v3/push", post(jpush_push))
            .with_state(stub.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local JPush protocol stub");
        let address = listener.local_addr().expect("local JPush stub address");
        stub.base_url = format!("http://{address}/v3/push");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (stub, handle)
    }

    fn plan(&self, registration_id: &str, replies: Vec<StubReply>) {
        self.state
            .lock()
            .expect("JPush stub state")
            .plans
            .insert(registration_id.to_string(), replies.into());
    }

    fn request_count(&self, registration_id: &str) -> usize {
        self.state
            .lock()
            .expect("JPush stub state")
            .requests
            .iter()
            .filter(|request| request.registration_id == registration_id)
            .count()
    }

    fn requests_for(&self, registration_id: &str) -> Vec<CapturedJpush> {
        self.state
            .lock()
            .expect("JPush stub state")
            .requests
            .iter()
            .filter(|request| request.registration_id == registration_id)
            .map(|request| CapturedJpush {
                authorization: request.authorization.clone(),
                registration_id: request.registration_id.clone(),
                body: request.body.clone(),
            })
            .collect()
    }
}

async fn jpush_push(
    State(stub): State<JpushStub>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let registration_id = body
        .pointer("/audience/registration_id/0")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let authorization = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let reply = {
        let mut state = stub.state.lock().expect("JPush stub state");
        state.requests.push(CapturedJpush {
            authorization,
            registration_id: registration_id.clone(),
            body,
        });
        state
            .plans
            .get_mut(&registration_id)
            .and_then(VecDeque::pop_front)
            .unwrap_or_else(StubReply::success)
    };
    if !reply.delay.is_zero() {
        sleep(reply.delay).await;
    }
    let mut response = Response::new(Body::from(reply.body));
    *response.status_mut() =
        AxumStatusCode::from_u16(reply.status).unwrap_or(AxumStatusCode::INTERNAL_SERVER_ERROR);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

struct ManagedChild {
    label: &'static str,
    child: Child,
}

impl ManagedChild {
    fn spawn(label: &'static str, binary: &str, env_map: BTreeMap<String, String>) -> Self {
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
            .unwrap_or_else(|error| panic!("spawn {label}: {error}"));
        Self { label, child }
    }

    fn assert_running(&mut self) {
        if let Some(status) = self.child.try_wait().expect("poll child") {
            panic!("{} exited early: {status}", self.label);
        }
    }

    fn signal(&self, signal: i32) {
        let result = unsafe { libc::kill(self.child.id() as i32, signal) };
        assert_eq!(result, 0, "send signal to {}", self.label);
    }

    fn kill_and_wait(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    async fn wait_for_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("poll child") {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                panic!("{} did not exit in time", self.label);
            }
            sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn worker_env(instance: u16, jpush_url: &str) -> BTreeMap<String, String> {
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
    env_map.insert("SYNCWAVE_MESSAGE_SHARDS".into(), TASK_SHARDS.to_string());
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
        TASK_MAX_ATTEMPTS.to_string(),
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

async fn wait_worker_owned(
    worker: &mut ManagedChild,
    redis: &mut MultiplexedConnection,
    shards: u32,
) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let mut owned = true;
        for shard in 0..shards {
            let value: Option<String> = redis::cmd("GET")
                .arg(owner_key(shard))
                .query_async(redis)
                .await
                .expect("read real notification owner key");
            if value.is_none() {
                owned = false;
                break;
            }
        }
        if owned {
            return;
        }
        if Instant::now() >= deadline {
            panic!("notifications-worker did not acquire all real shard owners");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_owner_released(redis: &mut MultiplexedConnection, shards: u32) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let mut released = true;
        for shard in 0..shards {
            let value: Option<String> = redis::cmd("GET")
                .arg(owner_key(shard))
                .query_async(redis)
                .await
                .expect("read real notification owner key");
            if value.is_some() {
                released = false;
                break;
            }
        }
        if released {
            return;
        }
        if Instant::now() >= deadline {
            panic!("notifications-worker did not release real shard owners");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn stop_worker(worker: &mut ManagedChild, redis: &mut MultiplexedConnection, shards: u32) {
    worker.signal(libc::SIGTERM);
    let status = worker.wait_for_exit(Duration::from_secs(20)).await;
    assert!(status.success(), "graceful notifications-worker shutdown");
    wait_owner_released(redis, shards).await;
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    task_id: SnowflakeId,
    token_id: SnowflakeId,
    state: String,
    attempts: i32,
    last_error_code: Option<String>,
    provider: String,
    platform: String,
}

#[derive(sqlx::FromRow)]
struct AttemptRow {
    attempt_number: i32,
    result_class: Option<String>,
    error_code: Option<String>,
    provider_code: Option<String>,
    provider_message_id: Option<String>,
    started_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct DeadLetterRow {
    dlq_id: SnowflakeId,
    state: String,
    reason_code: String,
    replay_count: i32,
    payload: String,
}

async fn intent_tasks(db: &PgPool, intent_id: SnowflakeId) -> Vec<TaskRow> {
    sqlx::query_as(
        "SELECT task_id, token_id, state, attempts, last_error_code, provider, platform \
         FROM notification_tasks WHERE intent_id = $1 ORDER BY task_id",
    )
    .bind(intent_id)
    .fetch_all(db)
    .await
    .expect("read real notification tasks")
}

async fn wait_tasks<F>(
    db: &PgPool,
    intent_id: SnowflakeId,
    worker: &mut ManagedChild,
    mut condition: F,
) -> Vec<TaskRow>
where
    F: FnMut(&[TaskRow]) -> bool,
{
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let rows = intent_tasks(db, intent_id).await;
        if condition(&rows) {
            return rows;
        }
        if Instant::now() >= deadline {
            let summary = rows
                .iter()
                .map(|row| {
                    format!(
                        "{}:{}:{}",
                        row.task_id,
                        row.state,
                        row.last_error_code.as_deref().unwrap_or("none")
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            panic!("task condition not met for intent {intent_id}; tasks=[{summary}]");
        }
        sleep(Duration::from_millis(25)).await;
    }
}

async fn wait_task_state(
    db: &PgPool,
    intent_id: SnowflakeId,
    expected: &str,
    worker: &mut ManagedChild,
) -> TaskRow {
    let expected = expected.to_string();
    let mut rows = wait_tasks(db, intent_id, worker, |rows| {
        rows.len() == 1 && rows[0].state == expected
    })
    .await;
    rows.remove(0)
}

async fn wait_intent_state(
    db: &PgPool,
    intent_id: SnowflakeId,
    expected: &str,
    worker: &mut ManagedChild,
) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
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
            panic!("intent {intent_id} did not reach {expected}: {:?}", state);
        }
        sleep(Duration::from_millis(25)).await;
    }
}

async fn attempts_for_task(db: &PgPool, task_id: SnowflakeId) -> Vec<AttemptRow> {
    sqlx::query_as(
        "SELECT attempt_number, result_class, error_code, provider_code, \
                provider_message_id, started_at, finished_at \
         FROM notification_attempts WHERE task_id = $1 ORDER BY attempt_number",
    )
    .bind(task_id)
    .fetch_all(db)
    .await
    .expect("read real notification attempts")
}

async fn task_dead_letters(db: &PgPool, task_id: SnowflakeId) -> Vec<DeadLetterRow> {
    sqlx::query_as(
        "SELECT dlq_id, state, reason_code, replay_count, payload_snapshot::text AS payload \
         FROM notification_dead_letters \
         WHERE source_type = 'task' AND source_id = $1 ORDER BY dlq_id",
    )
    .bind(task_id)
    .fetch_all(db)
    .await
    .expect("read real task dead letters")
}

async fn wait_task_dead_letter(
    db: &PgPool,
    task_id: SnowflakeId,
    worker: &mut ManagedChild,
) -> DeadLetterRow {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        let rows = task_dead_letters(db, task_id).await;
        if let Some(row) = rows.into_iter().last() {
            return row;
        }
        if Instant::now() >= deadline {
            panic!("task {task_id} dead letter was not created");
        }
        sleep(Duration::from_millis(25)).await;
    }
}

async fn token_state(db: &PgPool, token_id: SnowflakeId) -> String {
    sqlx::query_scalar("SELECT state FROM push_tokens WHERE token_id = $1")
        .bind(token_id)
        .fetch_one(db)
        .await
        .expect("read real push token state")
}

async fn wait_lease_expired(db: &PgPool, intent_id: SnowflakeId) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM notification_tasks \
             WHERE intent_id = $1 AND state = 'leased' AND lease_until > now())",
        )
        .bind(intent_id)
        .fetch_one(db)
        .await
        .expect("read real task lease");
        if !active {
            return;
        }
        if Instant::now() >= deadline {
            panic!("task lease did not expire after worker kill");
        }
        sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_jpush_request(
    stub: &JpushStub,
    registration_id: &str,
    count: usize,
    worker: &mut ManagedChild,
) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.assert_running();
        if stub.request_count(registration_id) >= count {
            return;
        }
        if Instant::now() >= deadline {
            panic!("JPush stub did not receive request {count} in time");
        }
        sleep(Duration::from_millis(10)).await;
    }
}

fn ops(args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_notifications-ops"))
        .args(args)
        .env(
            "SYNCWAVE_POSTGRES_URL",
            required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL"),
        )
        .output()
        .expect("run notifications-ops");
    assert!(
        output.status.success(),
        "notifications-ops failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("notifications-ops JSON output")
}

fn assert_safe_task_snapshot(snapshot: &Value) {
    let object = snapshot.as_object().expect("dead letter snapshot object");
    for forbidden in [
        "token",
        "title",
        "desc",
        "body",
        "ex",
        "ios_push_sound",
        "message",
        "payload",
    ] {
        assert!(
            !object.contains_key(forbidden),
            "task dead letter snapshot leaked {forbidden}"
        );
    }
    assert!(
        !snapshot.to_string().contains(MESSAGE_SENTINEL),
        "task dead letter snapshot leaked the full message body"
    );
}

#[allow(clippy::too_many_arguments)]
async fn insert_disabled_provider_task(
    db: &PgPool,
    ids: &IdGenerator,
    sender_id: SnowflakeId,
    target: &TestUser,
    token: &TokenFixture,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
) -> (SnowflakeId, SnowflakeId) {
    let intent_id = ids.next().expect("disabled-provider intent id");
    let task_id = ids.next().expect("disabled-provider task id");
    let session = target.session("android");
    let offline_push = json!({
        "title": "Task 9.8 disabled provider",
        "desc": "disabled provider desc",
        "ex": "{}",
        "ios_push_sound": "default"
    });
    sqlx::query(
        "INSERT INTO notification_intents \
             (intent_id, message_id, room_id, room_seq, sender_id, target_user_id, \
              target_platforms, payload_version, received_at, created_at, state, shard, offline_push) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, 1, now(), now(), 'processed', 0, $8)",
    )
    .bind(intent_id)
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender_id)
    .bind(target.id)
    .bind(vec!["android".to_string()])
    .bind(&offline_push)
    .execute(db)
    .await
    .expect("insert processed intent fixture");
    sqlx::query(
        "INSERT INTO notification_tasks \
             (task_id, intent_id, token_id, provider, target_user_id, session_id, \
              platform, message_id, room_id, room_seq, state) \
         VALUES ($1, $2, $3, 'getui', $4, $5, 'android', $6, $7, $8, 'pending')",
    )
    .bind(task_id)
    .bind(intent_id)
    .bind(token.token_id)
    .bind(target.id)
    .bind(session.session_id)
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .execute(db)
    .await
    .expect("insert queued disabled-provider task fixture");
    (intent_id, task_id)
}

#[allow(clippy::too_many_arguments)]
async fn insert_failed_intent_fixture(
    db: &PgPool,
    ids: &IdGenerator,
    sender_id: SnowflakeId,
    target: &TestUser,
    token: &TokenFixture,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
) -> (SnowflakeId, SnowflakeId, SnowflakeId) {
    let intent_id = ids.next().expect("replay intent id");
    let task_id = ids.next().expect("replay task id");
    let dlq_id = ids.next().expect("replay DLQ id");
    let session = target.session("ios");
    let offline_push = json!({
        "title": "Task 9.8 intent replay",
        "desc": "intent replay desc",
        "ex": "{}",
        "ios_push_sound": "default"
    });
    sqlx::query(
        "INSERT INTO notification_intents \
             (intent_id, message_id, room_id, room_seq, sender_id, target_user_id, \
              target_platforms, payload_version, received_at, created_at, state, shard, offline_push) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, 1, now(), now(), 'failed', 0, $8)",
    )
    .bind(intent_id)
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender_id)
    .bind(target.id)
    .bind(vec!["ios".to_string()])
    .bind(&offline_push)
    .execute(db)
    .await
    .expect("insert failed intent replay fixture");
    sqlx::query(
        "INSERT INTO notification_tasks \
             (task_id, intent_id, token_id, provider, target_user_id, session_id, \
              platform, message_id, room_id, room_seq, state, last_error_code, finished_at) \
         VALUES ($1, $2, $3, 'jpush', $4, $5, 'ios', $6, $7, $8, 'skipped', \
                 'provider_precheck_timeout', now())",
    )
    .bind(task_id)
    .bind(intent_id)
    .bind(token.token_id)
    .bind(target.id)
    .bind(session.session_id)
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .execute(db)
    .await
    .expect("insert skipped replay task fixture");
    let snapshot = json!({
        "dlq_version": 1,
        "source_type": "intent",
        "source_id": intent_id.to_string(),
        "reason": "provider_precheck_timeout",
        "stream_sequence": 0,
        "original_subject": "task98-fixture",
        "intent_id": intent_id.to_string(),
        "message_id": message_id.to_string(),
        "room_id": room_id.to_string(),
        "target_user_id": target.id.to_string()
    });
    sqlx::query(
        "INSERT INTO notification_dead_letters \
             (dlq_id, source_type, source_id, reason_code, payload_snapshot) \
         VALUES ($1, 'intent', $2, 'provider_precheck_timeout', $3)",
    )
    .bind(dlq_id)
    .bind(intent_id)
    .bind(&snapshot)
    .execute(db)
    .await
    .expect("insert intent replay dead letter fixture");
    (intent_id, task_id, dlq_id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_task_retry_lease_recovery_dlq_replay_and_stats() {
    let identity_base = required("SYNCWAVE_TEST_IDENTITY_URL");
    let collab_base = required("SYNCWAVE_TEST_COLLABORATION_URL");
    let realtime_base = required("SYNCWAVE_TEST_REALTIME_URL");
    let notifications_db =
        connect_postgres(&required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL")).await;
    let collab_db = connect_postgres(&required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL")).await;
    let mut notifications_redis =
        connect_redis(&required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL")).await;
    let publisher = connect_nats(
        "realtime-push",
        &required("SYNCWAVE_TEST_NATS_REALTIME_PUSH_PASSWORD"),
    )
    .await;
    let js = jetstream::new(publisher);
    let setup = connect_nats("setup", &required("SYNCWAVE_TEST_NATS_SETUP_PASSWORD")).await;
    let setup_js = jetstream::new(setup);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("HTTP client");
    wait_health_ready(&client, &identity_base).await;
    wait_health_ready(&client, &collab_base).await;
    wait_health_ready(&client, &realtime_base).await;

    let (jpush, jpush_server) = JpushStub::start().await;
    let sender = create_user(&client, &identity_base, &["web"]).await;
    let target_success = create_user(&client, &identity_base, &["ios"]).await;
    let target_retry = create_user(&client, &identity_base, &["ios"]).await;
    let target_permanent = create_user(&client, &identity_base, &["ios"]).await;
    let target_invalid = create_user(&client, &identity_base, &["android", "ios"]).await;
    let target_exhaust = create_user(&client, &identity_base, &["ios"]).await;
    let target_crash = create_user(&client, &identity_base, &["ios"]).await;
    let target_disabled = create_user(&client, &identity_base, &["android"]).await;

    let ids =
        IdGenerator::new(IdNamespace::Test, TARGET_ID_INSTANCE).expect("real test ID generator");
    let success_token = insert_push_token(
        &notifications_db,
        &ids,
        &target_success,
        "ios",
        "jpush",
        Some(7),
    )
    .await;
    let retry_token =
        insert_push_token(&notifications_db, &ids, &target_retry, "ios", "jpush", None).await;
    let permanent_token = insert_push_token(
        &notifications_db,
        &ids,
        &target_permanent,
        "ios",
        "jpush",
        None,
    )
    .await;
    let invalid_ios_token = insert_push_token(
        &notifications_db,
        &ids,
        &target_invalid,
        "ios",
        "jpush",
        None,
    )
    .await;
    let invalid_android_token = insert_push_token(
        &notifications_db,
        &ids,
        &target_invalid,
        "android",
        "jpush",
        None,
    )
    .await;
    let exhaust_token = insert_push_token(
        &notifications_db,
        &ids,
        &target_exhaust,
        "ios",
        "jpush",
        None,
    )
    .await;
    let crash_token =
        insert_push_token(&notifications_db, &ids, &target_crash, "ios", "jpush", None).await;
    let disabled_token = insert_push_token(
        &notifications_db,
        &ids,
        &target_disabled,
        "android",
        "getui",
        None,
    )
    .await;

    let (room_id, messages) = seed_group_room(
        &collab_db,
        &ids,
        sender.id,
        &[
            target_success.id,
            target_retry.id,
            target_permanent.id,
            target_invalid.id,
            target_exhaust.id,
            target_crash.id,
            target_disabled.id,
        ],
        8,
    )
    .await;
    let (disabled_intent_id, disabled_task_id) = insert_disabled_provider_task(
        &notifications_db,
        &ids,
        sender.id,
        &target_disabled,
        &disabled_token,
        messages[0].0,
        room_id,
        messages[0].1,
    )
    .await;

    let mut worker = ManagedChild::spawn(
        "notifications-worker-task-9-8",
        env!("CARGO_BIN_EXE_notifications-worker"),
        worker_env(WORKER_INSTANCE_A, &jpush.base_url),
    );
    wait_worker_owned(&mut worker, &mut notifications_redis, TASK_SHARDS).await;
    eprintln!("task-9.8 step: worker owns shard 0");

    let disabled_task = wait_task_state(
        &notifications_db,
        disabled_intent_id,
        "skipped",
        &mut worker,
    )
    .await;
    assert_eq!(
        disabled_task.last_error_code.as_deref(),
        Some(PROVIDER_DISABLED_CODE)
    );
    assert_eq!(disabled_task.provider, "getui");
    assert_eq!(disabled_task.platform, "android");
    assert!(attempts_for_task(&notifications_db, disabled_task_id)
        .await
        .is_empty());
    eprintln!("task-9.8 step: disabled-provider task skipped without an attempt");

    // 1. Successful delivery: bounded payload, badge and real JPush request.
    let success_intent = ids.next().expect("success intent id");
    let success_payload = intent_payload(
        success_intent,
        messages[0].0,
        room_id,
        messages[0].1,
        sender.id,
        target_success.id,
        &["ios"],
        "Task 9.8 success",
        "success desc",
        r#"{"case":"success"}"#,
        "alarm",
    );
    jpush.plan(&success_token.token, vec![StubReply::success()]);
    eprintln!("task-9.8 step: publishing success intent");
    publish_intent(
        &js,
        room_id,
        &success_payload,
        &format!("task98-intent-{success_intent}"),
    )
    .await;
    eprintln!("task-9.8 step: success intent published");
    let success_task =
        wait_task_state(&notifications_db, success_intent, "succeeded", &mut worker).await;
    assert_eq!(success_task.provider, "jpush");
    assert_eq!(success_task.platform, "ios");
    let success_attempts = attempts_for_task(&notifications_db, success_task.task_id).await;
    assert_eq!(success_attempts.len(), 1);
    assert_eq!(success_attempts[0].result_class.as_deref(), Some("success"));
    assert!(success_attempts[0].finished_at.is_some());
    assert!(success_attempts[0]
        .finished_at
        .is_some_and(|finished| finished >= success_attempts[0].started_at));
    assert_eq!(
        success_attempts[0].provider_message_id.as_deref(),
        Some("1")
    );
    let success_requests = jpush.requests_for(&success_token.token);
    assert_eq!(success_requests.len(), 1);
    let success_request = &success_requests[0];
    let expected_auth = format!(
        "Basic {}",
        STANDARD.encode(format!("{JPUSH_APP_KEY}:{JPUSH_MASTER_SECRET}"))
    );
    assert_eq!(success_request.authorization, expected_auth);
    assert_eq!(success_request.body["platform"], json!(["ios"]));
    assert_eq!(
        success_request.body["notification"]["ios"]["alert"]["title"],
        json!("Task 9.8 success")
    );
    assert_eq!(
        success_request.body["notification"]["ios"]["alert"]["body"],
        json!("success desc")
    );
    assert_eq!(
        success_request.body["notification"]["ios"]["badge"],
        json!("7")
    );
    assert_eq!(
        success_request.body["notification"]["ios"]["sound"],
        json!("alarm")
    );
    assert_eq!(
        success_request.body["notification"]["ios"]["extras"]["ex"],
        json!(r#"{"case":"success"}"#)
    );
    assert_eq!(
        success_request.body["message"]["msg_content"],
        json!("success desc")
    );
    assert!(!success_request.body.to_string().contains(MESSAGE_SENTINEL));
    eprintln!("task-9.8 step: success delivery payload verified");

    // Duplicate intake is idempotent and never creates a second task/attempt.
    publish_intent(
        &js,
        room_id,
        &success_payload,
        &format!("task98-duplicate-{success_intent}"),
    )
    .await;
    wait_intent_stream_empty(&setup_js, &mut worker).await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(
        intent_tasks(&notifications_db, success_intent).await.len(),
        1
    );
    assert_eq!(
        attempts_for_task(&notifications_db, success_task.task_id)
            .await
            .len(),
        1
    );
    assert_eq!(jpush.request_count(&success_token.token), 1);
    eprintln!("task-9.8 step: duplicate intent stayed idempotent");

    // 2. Retryable failure is retried with backoff and then succeeds.
    let retry_success_intent = ids.next().expect("retry-success intent id");
    let retry_success_payload = intent_payload(
        retry_success_intent,
        messages[1].0,
        room_id,
        messages[1].1,
        sender.id,
        target_retry.id,
        &["ios"],
        "Task 9.8 retry success",
        "retry success desc",
        "{}",
        "default",
    );
    let retry_failure = StubReply::http(500, r#"{"errcode":1000,"errmsg":"retry"}"#);
    jpush.plan(
        &retry_token.token,
        vec![retry_failure, StubReply::success()],
    );
    publish_intent(
        &js,
        room_id,
        &retry_success_payload,
        &format!("task98-intent-{retry_success_intent}"),
    )
    .await;
    let retry_task = wait_task_state(
        &notifications_db,
        retry_success_intent,
        "retry_wait",
        &mut worker,
    )
    .await;
    assert_eq!(retry_task.attempts, 1);
    assert_eq!(
        retry_task.last_error_code.as_deref(),
        Some(PROVIDER_UNAVAILABLE_CODE)
    );
    let retry_task = wait_task_state(
        &notifications_db,
        retry_success_intent,
        "succeeded",
        &mut worker,
    )
    .await;
    let retry_attempts = attempts_for_task(&notifications_db, retry_task.task_id).await;
    assert_eq!(retry_attempts.len(), 2);
    assert_eq!(retry_attempts[0].result_class.as_deref(), Some("retryable"));
    assert_eq!(
        retry_attempts[0].error_code.as_deref(),
        Some(PROVIDER_UNAVAILABLE_CODE)
    );
    assert_eq!(retry_attempts[0].provider_code.as_deref(), Some("1000"));
    assert_eq!(retry_attempts[1].result_class.as_deref(), Some("success"));
    assert_eq!(jpush.request_count(&retry_token.token), 2);
    eprintln!("task-9.8 step: retryable attempt retried and succeeded");

    // 3. Permission is rechecked before each provider attempt.
    let permission_intent = ids.next().expect("permission intent id");
    let permission_payload = intent_payload(
        permission_intent,
        messages[2].0,
        room_id,
        messages[2].1,
        sender.id,
        target_retry.id,
        &["ios"],
        "Task 9.8 permission change",
        "permission desc",
        "{}",
        "default",
    );
    jpush.plan(
        &retry_token.token,
        vec![
            StubReply::http(500, r#"{"errcode":1000,"errmsg":"retry"}"#),
            StubReply::success(),
        ],
    );
    publish_intent(
        &js,
        room_id,
        &permission_payload,
        &format!("task98-intent-{permission_intent}"),
    )
    .await;
    wait_task_state(
        &notifications_db,
        permission_intent,
        "retry_wait",
        &mut worker,
    )
    .await;
    set_global_recv_opt(&client, &identity_base, &target_retry, "ios", 1).await;
    let permission_task =
        wait_task_state(&notifications_db, permission_intent, "skipped", &mut worker).await;
    assert_eq!(permission_task.attempts, 1);
    assert_eq!(
        permission_task.last_error_code.as_deref(),
        Some(PERMISSION_CODE)
    );
    assert_eq!(
        attempts_for_task(&notifications_db, permission_task.task_id)
            .await
            .len(),
        1
    );
    assert_eq!(jpush.request_count(&retry_token.token), 3);
    eprintln!("task-9.8 step: retry permission recheck prevented a provider call");

    // 4. Permanent provider error becomes terminal and writes a task DLQ.
    let permanent_intent = ids.next().expect("permanent intent id");
    let permanent_payload = intent_payload(
        permanent_intent,
        messages[3].0,
        room_id,
        messages[3].1,
        sender.id,
        target_permanent.id,
        &["ios"],
        "Task 9.8 permanent",
        "permanent desc",
        "{}",
        "default",
    );
    jpush.plan(
        &permanent_token.token,
        vec![StubReply::http(
            400,
            r#"{"errcode":1004,"errmsg":"rejected"}"#,
        )],
    );
    publish_intent(
        &js,
        room_id,
        &permanent_payload,
        &format!("task98-intent-{permanent_intent}"),
    )
    .await;
    let permanent_task = wait_task_state(
        &notifications_db,
        permanent_intent,
        "failed_terminal",
        &mut worker,
    )
    .await;
    assert_eq!(permanent_task.attempts, 1);
    assert_eq!(
        permanent_task.last_error_code.as_deref(),
        Some(PROVIDER_REJECTED_CODE)
    );
    let permanent_attempts = attempts_for_task(&notifications_db, permanent_task.task_id).await;
    assert_eq!(permanent_attempts.len(), 1);
    assert_eq!(
        permanent_attempts[0].result_class.as_deref(),
        Some("permanent")
    );
    assert_eq!(permanent_attempts[0].provider_code.as_deref(), Some("1004"));
    let permanent_dlq =
        wait_task_dead_letter(&notifications_db, permanent_task.task_id, &mut worker).await;
    assert_eq!(permanent_dlq.state, "open");
    assert_eq!(permanent_dlq.reason_code, PROVIDER_REJECTED_CODE);
    assert_eq!(permanent_dlq.replay_count, 0);
    let permanent_snapshot: Value =
        serde_json::from_str(&permanent_dlq.payload).expect("task DLQ snapshot JSON");
    assert_safe_task_snapshot(&permanent_snapshot);
    assert_eq!(permanent_snapshot["source_type"], json!("task"));
    assert_eq!(
        permanent_snapshot["source_id"],
        json!(permanent_task.task_id.to_string())
    );
    assert_eq!(permanent_snapshot["result_class"], json!("permanent"));
    assert_eq!(permanent_snapshot["retry_exhausted"], json!(false));
    let permanent_nats =
        wait_task_dlq_message(&setup_js, permanent_task.task_id, &mut worker).await;
    assert_eq!(permanent_nats["reason"], json!(PROVIDER_REJECTED_CODE));
    assert_safe_task_snapshot(&permanent_nats);

    set_global_recv_opt(&client, &identity_base, &target_permanent, "ios", 1).await;
    let permanent_dlq_id = permanent_dlq.dlq_id.to_string();
    let permanent_replay = ops(&["replay", "--dead-letter-id", &permanent_dlq_id]);
    assert_eq!(permanent_replay["replayed"], json!(true));
    let permanent_replayed =
        wait_task_state(&notifications_db, permanent_intent, "skipped", &mut worker).await;
    assert_eq!(
        permanent_replayed.last_error_code.as_deref(),
        Some(PERMISSION_CODE)
    );
    assert_eq!(
        attempts_for_task(&notifications_db, permanent_task.task_id)
            .await
            .len(),
        1
    );
    assert_eq!(jpush.request_count(&permanent_token.token), 1);
    let permanent_dlq_after = task_dead_letters(&notifications_db, permanent_task.task_id).await;
    assert_eq!(permanent_dlq_after[0].state, "replayed");
    assert_eq!(permanent_dlq_after[0].replay_count, 1);
    eprintln!("task-9.8 step: permanent failure DLQ replayed but blocked by current permission");

    // 5. Invalid token fails only its token; another device still succeeds.
    let invalid_intent = ids.next().expect("invalid-token intent id");
    let invalid_payload = intent_payload(
        invalid_intent,
        messages[4].0,
        room_id,
        messages[4].1,
        sender.id,
        target_invalid.id,
        &["android", "ios"],
        "Task 9.8 invalid token",
        "invalid desc",
        "{}",
        "default",
    );
    jpush.plan(
        &invalid_ios_token.token,
        vec![StubReply::http(
            400,
            r#"{"errcode":1011,"errmsg":"invalid target"}"#,
        )],
    );
    publish_intent(
        &js,
        room_id,
        &invalid_payload,
        &format!("task98-intent-{invalid_intent}"),
    )
    .await;
    let invalid_tasks = wait_tasks(&notifications_db, invalid_intent, &mut worker, |rows| {
        rows.len() == 2
            && rows.iter().all(|row| {
                matches!(
                    row.state.as_str(),
                    "succeeded" | "failed_terminal" | "skipped"
                )
            })
    })
    .await;
    let invalid_ios_task = invalid_tasks
        .iter()
        .find(|row| row.token_id == invalid_ios_token.token_id)
        .expect("invalid ios task");
    let invalid_android_task = invalid_tasks
        .iter()
        .find(|row| row.token_id == invalid_android_token.token_id)
        .expect("invalid android task");
    assert_eq!(invalid_ios_task.state, "failed_terminal");
    assert_eq!(invalid_ios_task.provider, "jpush");
    assert_eq!(invalid_ios_task.platform, "ios");
    assert_eq!(
        invalid_ios_task.last_error_code.as_deref(),
        Some(TOKEN_INVALID_CODE)
    );
    assert_eq!(invalid_android_task.state, "succeeded");
    assert_eq!(invalid_android_task.platform, "android");
    assert_eq!(
        token_state(&notifications_db, invalid_ios_token.token_id).await,
        "invalid"
    );
    assert_eq!(
        token_state(&notifications_db, invalid_android_token.token_id).await,
        "active"
    );
    let invalid_dlq =
        wait_task_dead_letter(&notifications_db, invalid_ios_task.task_id, &mut worker).await;
    assert_eq!(invalid_dlq.state, "open");
    assert_eq!(invalid_dlq.reason_code, TOKEN_INVALID_CODE);
    let invalid_snapshot: Value =
        serde_json::from_str(&invalid_dlq.payload).expect("invalid token DLQ snapshot");
    assert_safe_task_snapshot(&invalid_snapshot);
    wait_task_dlq_message(&setup_js, invalid_ios_task.task_id, &mut worker).await;
    let no_target_intent = ids.next().expect("no-target intent id");
    let no_target_payload = intent_payload(
        no_target_intent,
        messages[7].0,
        room_id,
        messages[7].1,
        sender.id,
        target_invalid.id,
        &["ios"],
        "Task 9.8 no target",
        "no target desc",
        "{}",
        "default",
    );
    publish_intent(
        &js,
        room_id,
        &no_target_payload,
        &format!("task98-intent-{no_target_intent}"),
    )
    .await;
    wait_intent_state(
        &notifications_db,
        no_target_intent,
        "no_target",
        &mut worker,
    )
    .await;
    assert!(intent_tasks(&notifications_db, no_target_intent)
        .await
        .is_empty());
    assert_eq!(jpush.request_count(&invalid_ios_token.token), 1);
    assert_eq!(jpush.request_count(&invalid_android_token.token), 1);
    eprintln!("task-9.8 step: invalid token invalidated only its own task and token");

    // 6. Unknown and retryable failures exhaust the attempt budget, then replay.
    let exhaust_intent = ids.next().expect("exhaust intent id");
    let exhaust_payload = intent_payload(
        exhaust_intent,
        messages[5].0,
        room_id,
        messages[5].1,
        sender.id,
        target_exhaust.id,
        &["ios"],
        "Task 9.8 exhaust",
        "exhaust desc",
        "{}",
        "default",
    );
    jpush.plan(
        &exhaust_token.token,
        vec![
            StubReply::http(200, "not-json"),
            StubReply::http(500, r#"{"errcode":1000,"errmsg":"retry"}"#),
            StubReply::http(500, r#"{"errcode":1000,"errmsg":"retry"}"#),
        ],
    );
    publish_intent(
        &js,
        room_id,
        &exhaust_payload,
        &format!("task98-intent-{exhaust_intent}"),
    )
    .await;
    let exhaust_task = wait_task_state(
        &notifications_db,
        exhaust_intent,
        "failed_terminal",
        &mut worker,
    )
    .await;
    assert_eq!(exhaust_task.attempts, 3);
    assert_eq!(
        exhaust_task.last_error_code.as_deref(),
        Some(PROVIDER_UNAVAILABLE_CODE)
    );
    let exhaust_attempts = attempts_for_task(&notifications_db, exhaust_task.task_id).await;
    assert_eq!(exhaust_attempts.len(), 3);
    assert_eq!(exhaust_attempts[0].result_class.as_deref(), Some("unknown"));
    assert_eq!(
        exhaust_attempts[0].error_code.as_deref(),
        Some(PROVIDER_UNKNOWN_CODE)
    );
    assert_eq!(
        exhaust_attempts[1].result_class.as_deref(),
        Some("retryable")
    );
    assert_eq!(
        exhaust_attempts[2].result_class.as_deref(),
        Some("retryable")
    );
    let exhaust_dlq =
        wait_task_dead_letter(&notifications_db, exhaust_task.task_id, &mut worker).await;
    assert_eq!(exhaust_dlq.state, "open");
    assert_eq!(exhaust_dlq.reason_code, PROVIDER_UNAVAILABLE_CODE);
    let exhaust_snapshot: Value =
        serde_json::from_str(&exhaust_dlq.payload).expect("exhaust DLQ snapshot");
    assert_safe_task_snapshot(&exhaust_snapshot);
    assert_eq!(exhaust_snapshot["retry_exhausted"], json!(true));
    assert_eq!(exhaust_snapshot["attempts"], json!(3));
    assert_eq!(exhaust_snapshot["max_attempts"], json!(TASK_MAX_ATTEMPTS));
    wait_task_dlq_message(&setup_js, exhaust_task.task_id, &mut worker).await;
    let exhaust_dlq_id = exhaust_dlq.dlq_id.to_string();
    let exhaust_replay = ops(&["replay", "--dead-letter-id", &exhaust_dlq_id]);
    assert_eq!(exhaust_replay["replayed"], json!(true));
    let exhaust_replayed =
        wait_task_state(&notifications_db, exhaust_intent, "succeeded", &mut worker).await;
    assert_eq!(exhaust_replayed.attempts, 1);
    let exhaust_attempts_after = attempts_for_task(&notifications_db, exhaust_task.task_id).await;
    assert_eq!(exhaust_attempts_after.len(), 4);
    assert_eq!(exhaust_attempts_after[3].attempt_number, 4);
    assert_eq!(
        exhaust_attempts_after[3].result_class.as_deref(),
        Some("success")
    );
    assert_eq!(jpush.request_count(&exhaust_token.token), 4);
    let exhaust_dlq_after = task_dead_letters(&notifications_db, exhaust_task.task_id).await;
    assert_eq!(exhaust_dlq_after[0].state, "replayed");
    assert_eq!(exhaust_dlq_after[0].replay_count, 1);
    let exhaust_replay_again = ops(&["replay", "--dead-letter-id", &exhaust_dlq_id]);
    assert_eq!(exhaust_replay_again["replayed"], json!(false));
    assert_eq!(exhaust_replay_again["already_replayed"], json!(true));
    assert_eq!(
        attempts_for_task(&notifications_db, exhaust_task.task_id)
            .await
            .len(),
        4
    );
    assert_eq!(jpush.request_count(&exhaust_token.token), 4);
    eprintln!("task-9.8 step: exhausted task DLQ replayed once and replay repeated idempotently");

    // 7. A killed worker leaves a leased attempt; recovery records it as unknown
    // and a restarted worker completes the task without duplicating attempts.
    let crash_intent = ids.next().expect("crash intent id");
    let crash_payload = intent_payload(
        crash_intent,
        messages[6].0,
        room_id,
        messages[6].1,
        sender.id,
        target_crash.id,
        &["ios"],
        "Task 9.8 crash recovery",
        "crash desc",
        "{}",
        "default",
    );
    jpush.plan(
        &crash_token.token,
        vec![StubReply::success().delayed(Duration::from_secs(10))],
    );
    publish_intent(
        &js,
        room_id,
        &crash_payload,
        &format!("task98-intent-{crash_intent}"),
    )
    .await;
    wait_jpush_request(&jpush, &crash_token.token, 1, &mut worker).await;
    worker.kill_and_wait();
    wait_owner_released(&mut notifications_redis, TASK_SHARDS).await;
    wait_lease_expired(&notifications_db, crash_intent).await;
    worker = ManagedChild::spawn(
        "notifications-worker-task-9-8-restart",
        env!("CARGO_BIN_EXE_notifications-worker"),
        worker_env(WORKER_INSTANCE_B, &jpush.base_url),
    );
    wait_worker_owned(&mut worker, &mut notifications_redis, TASK_SHARDS).await;
    let crash_task =
        wait_task_state(&notifications_db, crash_intent, "succeeded", &mut worker).await;
    assert_eq!(crash_task.attempts, 2);
    let crash_attempts = attempts_for_task(&notifications_db, crash_task.task_id).await;
    assert_eq!(crash_attempts.len(), 2);
    assert_eq!(crash_attempts[0].result_class.as_deref(), Some("unknown"));
    assert_eq!(
        crash_attempts[0].error_code.as_deref(),
        Some(PROVIDER_UNKNOWN_CODE)
    );
    assert!(crash_attempts[0].finished_at.is_some());
    assert_eq!(crash_attempts[1].result_class.as_deref(), Some("success"));
    assert_eq!(jpush.request_count(&crash_token.token), 2);
    assert!(task_dead_letters(&notifications_db, crash_task.task_id)
        .await
        .is_empty());
    eprintln!("task-9.8 step: killed worker lease recovered and task completed after restart");

    // 8. Intent-level replay resets its skipped task and the worker delivers it.
    let (intent_replay_intent, intent_replay_task, intent_replay_dlq) =
        insert_failed_intent_fixture(
            &notifications_db,
            &ids,
            sender.id,
            &target_success,
            &success_token,
            messages[1].0,
            room_id,
            messages[1].1,
        )
        .await;
    let intent_replay_dlq_id = intent_replay_dlq.to_string();
    let intent_replay = ops(&["replay", "--dead-letter-id", &intent_replay_dlq_id]);
    assert_eq!(intent_replay["source_type"], json!("intent"));
    assert_eq!(intent_replay["replayed"], json!(true));
    assert_eq!(intent_replay["reset_tasks"], json!(1));
    wait_intent_state(
        &notifications_db,
        intent_replay_intent,
        "processed",
        &mut worker,
    )
    .await;
    let intent_replay_done = wait_task_state(
        &notifications_db,
        intent_replay_intent,
        "succeeded",
        &mut worker,
    )
    .await;
    assert_eq!(intent_replay_done.attempts, 1);
    let intent_replay_attempts = attempts_for_task(&notifications_db, intent_replay_task).await;
    assert_eq!(intent_replay_attempts.len(), 1);
    assert_eq!(
        intent_replay_attempts[0].result_class.as_deref(),
        Some("success")
    );
    assert_eq!(jpush.request_count(&success_token.token), 2);
    let intent_replay_dlq_state: (String, i32) = sqlx::query_as(
        "SELECT state, replay_count FROM notification_dead_letters WHERE dlq_id = $1",
    )
    .bind(intent_replay_dlq)
    .fetch_one(&notifications_db)
    .await
    .expect("read replayed intent DLQ state");
    assert_eq!(intent_replay_dlq_state.0, "replayed");
    assert_eq!(intent_replay_dlq_state.1, 1);
    let intent_replay_again = ops(&["replay", "--dead-letter-id", &intent_replay_dlq_id]);
    assert_eq!(intent_replay_again["replayed"], json!(false));
    assert_eq!(intent_replay_again["already_replayed"], json!(true));
    assert_eq!(
        attempts_for_task(&notifications_db, intent_replay_task)
            .await
            .len(),
        1
    );
    assert_eq!(jpush.request_count(&success_token.token), 2);
    eprintln!("task-9.8 step: intent DLQ replay reset its task and replay was idempotent");

    // 9. Operator stats expose queue, attempt, retry/terminal, DLQ and replay.
    eprintln!("task-9.8 step: reading operator stats");
    let stats = ops(&["stats"]);
    assert_eq!(stats["purpose"], json!("offline_push"));
    assert_eq!(
        stats["tasks"]["by_provider_state"]["jpush"]["succeeded"],
        json!(6)
    );
    assert_eq!(
        stats["tasks"]["by_provider_state"]["jpush"]["skipped"],
        json!(2)
    );
    assert_eq!(
        stats["tasks"]["by_provider_state"]["jpush"]["failed_terminal"],
        json!(1)
    );
    assert!(
        stats["tasks"]["by_provider_state"]["getui"]["skipped"]
            .as_i64()
            .unwrap_or(0)
            >= 1
    );
    assert_eq!(
        stats["attempts"]["by_provider_result"]["jpush"]["success"],
        json!(6)
    );
    assert_eq!(
        stats["attempts"]["by_provider_result"]["jpush"]["retryable"],
        json!(4)
    );
    assert_eq!(
        stats["attempts"]["by_provider_result"]["jpush"]["unknown"],
        json!(2)
    );
    assert_eq!(
        stats["attempts"]["by_provider_result"]["jpush"]["permanent"],
        json!(1)
    );
    assert_eq!(
        stats["attempts"]["by_provider_result"]["jpush"]["invalid_token"],
        json!(1)
    );
    assert_eq!(
        stats["attempts"]["by_provider_platform_result"]["jpush"]["android"]["success"],
        json!(1)
    );
    assert_eq!(
        stats["attempts"]["by_provider_platform_result"]["jpush"]["ios"]["success"],
        json!(5)
    );
    assert_eq!(stats["attempts"]["total"], json!(14));
    assert!(stats["attempts"]["provider_latency_ms"]
        .get("jpush")
        .is_some());
    assert!(stats["attempts"]["provider_task_age_ms"]
        .get("jpush")
        .is_some());
    assert_eq!(
        stats["dead_letters"]["by_source_reason_state"]["task"]["provider_rejected"]["replayed"],
        json!(1)
    );
    assert_eq!(
        stats["dead_letters"]["by_source_reason_state"]["task"]["provider_unavailable"]["replayed"],
        json!(1)
    );
    assert_eq!(
        stats["dead_letters"]["by_source_reason_state"]["task"]["push_token_invalid"]["open"],
        json!(1)
    );
    assert_eq!(stats["replay"]["total_replays"], json!(3));
    assert_eq!(stats["backlog"]["leased_tasks"], json!(0));
    eprintln!("task-9.8 step: operator stats verified");

    // 10. A trusted discard only changes the open DLQ row, idempotently.
    let invalid_dlq_id = invalid_dlq.dlq_id.to_string();
    let discarded = ops(&["discard", "--dead-letter-id", &invalid_dlq_id]);
    assert_eq!(discarded["discarded"], json!(true));
    assert_eq!(discarded["already_discarded"], json!(false));
    let discarded_again = ops(&["discard", "--dead-letter-id", &invalid_dlq_id]);
    assert_eq!(discarded_again["discarded"], json!(true));
    assert_eq!(discarded_again["already_discarded"], json!(true));
    let invalid_dlq_state: String =
        sqlx::query_scalar("SELECT state FROM notification_dead_letters WHERE dlq_id = $1")
            .bind(invalid_dlq.dlq_id)
            .fetch_one(&notifications_db)
            .await
            .expect("read discarded task DLQ state");
    assert_eq!(invalid_dlq_state, "discarded");
    let invalid_ios_after_discard = intent_tasks(&notifications_db, invalid_intent)
        .await
        .into_iter()
        .find(|row| row.token_id == invalid_ios_token.token_id)
        .expect("invalid ios task after discard");
    assert_eq!(invalid_ios_after_discard.state, "failed_terminal");
    assert_eq!(
        token_state(&notifications_db, invalid_ios_token.token_id).await,
        "invalid"
    );
    eprintln!("task-9.8 step: discard was idempotent and task/token state was untouched");

    stop_worker(&mut worker, &mut notifications_redis, TASK_SHARDS).await;
    jpush_server.abort();
}
