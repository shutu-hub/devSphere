#![cfg(feature = "integration")]

//! Task 10.5 real file-attachment lifecycle coverage.
//!
//! This test uses the real Collaboration HTTP router, real Identity, real Files
//! service/MinIO, real PostgreSQL, Redis and NATS JetStream, plus the real
//! msgtransfer/msgpersist/outbox/Files-worker binaries. It deliberately stages
//! the message pipeline so the accepted-but-not-persisted read-through and the
//! persisted confirmation/release paths are observable:
//!   1. accept image/voice/video/file messages while message workers are stopped;
//!   2. run the Files worker with a short reconcile horizon and prove the real
//!      accepted markers make verification fail-closed (references are kept);
//!   3. start only msgtransfer and prove real Redis read-through grants while
//!      the messages are still absent from PostgreSQL;
//!   4. start msgpersist, outbox and the Files worker and prove outbox
//!      confirmation; recall messages and prove outbox release.
//!
//! Prerequisites: a freshly provisioned isolated NATS JetStream account (empty
//! message/files streams and `nats_p1_setup` consumers), current workspace
//! binaries (`cargo build --workspace --bins --locked`), and the isolated
//! Identity/Files/PostgreSQL/Redis containers referenced by the local env files.
//! It is ignored by default because reruns require fresh streams and workers.

use axum::Router;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use futures_util::future::join_all;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_collaboration::build_router_with_generator;
use syncwave_platform::{
    health::Dependencies,
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
};

type EnvMap = BTreeMap<String, String>;

const IDENTITY_PASSWORD: &str = "correct horse battery";
const PNG_1X1_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
const FILES_CALLER_TOKEN_ENV: &str = "SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN";

#[derive(Debug)]
struct MessageSpec {
    kind: &'static str,
    file_id: SnowflakeId,
    bytes: Vec<u8>,
    content: String,
    client_msg_id: String,
}

#[derive(Debug)]
struct SentMessage {
    kind: &'static str,
    file_id: SnowflakeId,
    message_id: SnowflakeId,
    bytes: Vec<u8>,
}

struct ChildProcess {
    label: String,
    child: Option<Child>,
    log_path: PathBuf,
}

impl ChildProcess {
    fn spawn(label: &str, binary: impl AsRef<Path>, env_map: &EnvMap, log_dir: &Path) -> Self {
        let binary = binary.as_ref();
        let log_path = log_dir.join(format!("{label}.log"));
        let stdout = File::create(&log_path)
            .unwrap_or_else(|error| panic!("create {} log: {error}", log_path.display()));
        let stderr = stdout.try_clone().expect("clone worker log handle");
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
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label} ({}) failed: {error}", binary.display()));
        Self {
            label: label.to_string(),
            child: Some(child),
            log_path,
        }
    }

    fn log(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn log_tail(&self) -> String {
        let log = self.log();
        let start = log.len().saturating_sub(12_000);
        log[start..].to_string()
    }

    fn assert_running(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                self.child = None;
                panic!(
                    "{} exited before the test completed ({status}); log:\n{}",
                    self.label,
                    self.log_tail()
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

impl Drop for ChildProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

fn rust_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_env(files: &[&str]) -> EnvMap {
    let root = rust_root();
    let mut values = BTreeMap::new();
    for file in files {
        let path = root.join(file);
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {} failed: {error}", path.display()));
        for raw_line in text.lines() {
            let line = raw_line.trim();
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

fn service_env(files: &[&str], overrides: &[(&str, String)]) -> EnvMap {
    let mut values = load_env(files);
    for (key, value) in overrides {
        values.insert((*key).to_owned(), value.clone());
    }
    values
}

fn required_env(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing test environment value {name}"))
}

fn test_generator(instance_id: u16) -> IdGenerator {
    IdGenerator::new(IdNamespace::Test, instance_id).expect("test snowflake generator")
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn snowflake(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake id as decimal string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake id")
}

fn target_binary(name: &str) -> PathBuf {
    let current = env::current_exe().expect("current integration test executable");
    let mut directory = current
        .parent()
        .expect("integration test executable parent")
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
        "missing built binary {}; run `cargo build --workspace --bins --locked`",
        binary.display()
    );
    binary
}

fn http_client() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .expect("test HTTP client")
}

async fn identity_user(
    client: &Client,
    identity_base: &str,
    prefix: &str,
) -> (SnowflakeId, String) {
    let username = unique(prefix);
    let register = client
        .post(format!("{identity_base}/v1/auth/register"))
        .json(&json!({"username": username, "password": IDENTITY_PASSWORD}))
        .send()
        .await
        .expect("real Identity register");
    let status = register.status();
    let text = register.text().await.unwrap_or_default();
    assert_eq!(status, StatusCode::CREATED, "register {username}: {text}");
    let login = client
        .post(format!("{identity_base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": IDENTITY_PASSWORD,
            "device": {"name": "file attachment integration", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
    let status = login.status();
    let text = login.text().await.unwrap_or_default();
    assert_eq!(status, StatusCode::OK, "login {username}: {text}");
    let body: Value = serde_json::from_str(&text).expect("login JSON");
    let user_id = snowflake(&body["user"]["id"]);
    let token = body["access_token"]
        .as_str()
        .expect("login access token")
        .to_string();
    (user_id, token)
}

async fn make_friends(
    client: &Client,
    base: &str,
    requester_token: &str,
    target_token: &str,
    target_id: SnowflakeId,
) {
    let response = client
        .post(format!("{base}/v1/contacts/requests"))
        .bearer_auth(requester_token)
        .json(&json!({"target_id": target_id}))
        .send()
        .await
        .expect("real friend request");
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    assert_eq!(status, StatusCode::CREATED, "friend request: {body}");
    let value: Value = serde_json::from_str(&body).expect("friend request JSON");
    let request_id = value["request"]["id"].as_str().expect("friend request id");
    let response = client
        .post(format!("{base}/v1/contacts/requests/{request_id}/accept"))
        .bearer_auth(target_token)
        .send()
        .await
        .expect("real friend accept");
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    assert_eq!(status, StatusCode::OK, "friend accept: {body}");
    let value: Value = serde_json::from_str(&body).expect("friend accept JSON");
    assert_eq!(value["friendship_created"], true);
}

async fn create_group(
    client: &Client,
    base: &str,
    owner_token: &str,
    name: &str,
    members: &[SnowflakeId],
) -> SnowflakeId {
    let response = client
        .post(format!("{base}/v1/rooms"))
        .bearer_auth(owner_token)
        .json(&json!({"type": "group", "name": name, "member_ids": members}))
        .send()
        .await
        .expect("real group create");
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    assert_eq!(status, StatusCode::CREATED, "create group: {body}");
    let value: Value = serde_json::from_str(&body).expect("group create JSON");
    snowflake(&value["id"])
}

async fn upload_file(
    client: &Client,
    files_base: &str,
    token: &str,
    name: &str,
    bytes: &[u8],
) -> SnowflakeId {
    let response = client
        .post(format!("{files_base}/v1/files"))
        .bearer_auth(token)
        .header("x-syncwave-purpose", "message")
        .header("x-syncwave-filename", name)
        .header("content-length", bytes.len().to_string())
        .header("content-type", "application/octet-stream")
        .body(bytes.to_vec())
        .send()
        .await
        .expect("real Files upload");
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    assert_eq!(status, StatusCode::CREATED, "upload {name}: {body}");
    let value: Value = serde_json::from_str(&body).expect("Files upload JSON");
    snowflake(&value["id"])
}

async fn send_message(
    client: &Client,
    base: &str,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
    content_type: &str,
    content: &str,
) -> SnowflakeId {
    let response = client
        .post(format!("{base}/v1/rooms/{room_id}/messages"))
        .bearer_auth(token)
        .json(&json!({
            "client_msg_id": client_msg_id,
            "content_type": content_type,
            "content": content
        }))
        .send()
        .await
        .expect("real Collaboration message send");
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    assert_eq!(
        status,
        StatusCode::OK,
        "send {content_type} {client_msg_id}: {body}"
    );
    let value: Value = serde_json::from_str(&body).expect("accepted JSON");
    assert!(
        value.get("room_seq").is_none(),
        "accepted ACK must not expose room_seq"
    );
    assert_eq!(value["room_id"], room_id.to_string());
    assert_eq!(value["client_msg_id"], client_msg_id);
    snowflake(&value["message_id"])
}

async fn recall_message(
    client: &Client,
    base: &str,
    token: &str,
    room_id: SnowflakeId,
    message_id: SnowflakeId,
) {
    let response = client
        .post(format!(
            "{base}/v1/rooms/{room_id}/messages/{message_id}/recall"
        ))
        .bearer_auth(token)
        .send()
        .await
        .expect("real recall request");
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    assert_eq!(status, StatusCode::OK, "recall {message_id}: {body}");
}

fn verify_item(message: &SentMessage, room_id: SnowflakeId) -> Value {
    json!({
        "file_id": message.file_id,
        "ref_type": "message",
        "ref_id": message.message_id,
        "scope_id": room_id,
        "ref_version": 1
    })
}

async fn verify_request(
    client: &Client,
    base: &str,
    files_caller: &str,
    items: &[Value],
) -> (StatusCode, Value) {
    let response = client
        .post(format!("{base}/internal/v1/file-references/verify"))
        .bearer_auth(files_caller)
        .json(&json!({"items": items}))
        .send()
        .await
        .expect("real Files verify request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let body = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, body)
}

async fn grant_request(
    client: &Client,
    base: &str,
    user_token: &str,
    file_id: SnowflakeId,
    message_id: SnowflakeId,
) -> (StatusCode, Value) {
    let response = client
        .post(format!("{base}/v1/file-grants"))
        .bearer_auth(user_token)
        .json(&json!({
            "items": [{
                "file_id": file_id,
                "context": {"kind": "message", "message_id": message_id}
            }]
        }))
        .send()
        .await
        .expect("real file grant request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let body = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, body)
}

async fn fetch_file_content(
    client: &Client,
    files_base: &str,
    user_token: &str,
    file_id: SnowflakeId,
    grant: &str,
) -> (StatusCode, Vec<u8>) {
    let response = client
        .get(format!("{files_base}/v1/files/{file_id}/content"))
        .bearer_auth(user_token)
        .header("x-syncwave-file-grant", grant)
        .send()
        .await
        .expect("real Files content request");
    let status = response.status();
    let bytes = response.bytes().await.unwrap_or_default().to_vec();
    (status, bytes)
}

fn message_data_env(worker_file: &str, extra: &[(&str, String)]) -> EnvMap {
    let mut overrides = vec![
        ("SYNCWAVE_MESSAGE_OWNER_TTL_MS", "3000".to_string()),
        ("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS", "500".to_string()),
    ];
    overrides.extend(extra.iter().cloned());
    service_env(&[".env", worker_file], &overrides)
}

fn files_worker_env(server_base: &str, identity_base: &str, reconcile_after_ms: &str) -> EnvMap {
    let mut social_token = random_correlation_id();
    social_token.push_str(&random_correlation_id());
    service_env(
        &[".env", "files.worker.local.env"],
        &[
            (
                "SYNCWAVE_COLLABORATION_INTERNAL_URL",
                server_base.to_string(),
            ),
            ("SYNCWAVE_SOCIAL_INTERNAL_URL", identity_base.to_string()),
            ("SYNCWAVE_SOCIAL_SERVICE_TOKEN", social_token),
            (
                "SYNCWAVE_FILES_RECONCILE_AFTER_MS",
                reconcile_after_ms.to_string(),
            ),
            ("SYNCWAVE_FILES_GC_INTERVAL_MS", "500".to_string()),
            ("SYNCWAVE_FILES_UPLOAD_GRACE_MS", "2592000000".to_string()),
            ("SYNCWAVE_FILES_UNBOUND_GRACE_MS", "2592000000".to_string()),
            ("SYNCWAVE_FILES_RELEASED_GRACE_MS", "2592000000".to_string()),
        ],
    )
}

async fn wait_for_log(worker: &mut ChildProcess, needle: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        if worker.log().contains(needle) {
            return;
        }
        worker.assert_running();
        if Instant::now() >= deadline {
            panic!(
                "timed out waiting for {needle} in {} log:\n{}",
                worker.label,
                worker.log_tail()
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn assert_workers_running(workers: &mut [&mut ChildProcess]) {
    for worker in workers.iter_mut() {
        worker.assert_running();
    }
}

async fn db_pool(env_name: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(3)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required_env(env_name))
        .await
        .unwrap_or_else(|error| panic!("connect {env_name}: {error}"))
}

fn raw_ids(ids: &[SnowflakeId]) -> Vec<i64> {
    ids.iter().map(|id| id.get()).collect()
}

async fn message_count(pool: &PgPool, ids: &[SnowflakeId]) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM messages WHERE id = ANY($1::bigint[])")
        .bind(raw_ids(ids))
        .fetch_one(pool)
        .await
        .expect("count messages")
}

async fn recalled_message_count(pool: &PgPool, ids: &[SnowflakeId]) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM messages \
         WHERE id = ANY($1::bigint[]) AND recalled_at IS NOT NULL AND content = ''",
    )
    .bind(raw_ids(ids))
    .fetch_one(pool)
    .await
    .expect("count recalled messages")
}

async fn ref_rows(pool: &PgPool, ids: &[SnowflakeId]) -> BTreeMap<i64, (i64, i64)> {
    let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT ref_id, count(*), count(*) FILTER (WHERE confirmed_at IS NOT NULL) \
         FROM file_references \
         WHERE ref_type = 'message' AND ref_id = ANY($1::bigint[]) \
         GROUP BY ref_id",
    )
    .bind(raw_ids(ids))
    .fetch_all(pool)
    .await
    .expect("read Files message references");
    rows.into_iter()
        .map(|(ref_id, total, confirmed)| (ref_id, (total, confirmed)))
        .collect()
}

async fn ref_summary(pool: &PgPool, ids: &[SnowflakeId]) -> (i64, i64) {
    ref_rows(pool, ids)
        .await
        .values()
        .fold((0, 0), |left, right| (left.0 + right.0, left.1 + right.1))
}

async fn outbox_published_count(pool: &PgPool, ids: &[SnowflakeId], event_type: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events \
         WHERE aggregate_type = 'message' AND aggregate_id = ANY($1::bigint[]) \
           AND event_type = $2 AND status = 'published'",
    )
    .bind(raw_ids(ids))
    .bind(event_type)
    .fetch_one(pool)
    .await
    .expect("count published outbox events")
}

async fn wait_for_message_count(
    pool: &PgPool,
    ids: &[SnowflakeId],
    expected: i64,
    timeout: Duration,
    workers: &mut [&mut ChildProcess],
) {
    let deadline = Instant::now() + timeout;
    loop {
        assert_workers_running(workers).await;
        let actual = message_count(pool, ids).await;
        if actual == expected {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for {expected} persisted messages, got {actual}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn wait_for_verify_active(
    client: &Client,
    base: &str,
    files_caller: &str,
    items: &[Value],
    timeout: Duration,
    workers: &mut [&mut ChildProcess],
) {
    let deadline = Instant::now() + timeout;
    loop {
        assert_workers_running(workers).await;
        let (status, body) = verify_request(client, base, files_caller, items).await;
        let active = status == StatusCode::OK
            && body["items"].as_array().is_some_and(|results| {
                results.len() == items.len() && results.iter().all(|item| item["active"] == true)
            });
        if active {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for active read-through verify: {status} {body}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn wait_for_grant(
    client: &Client,
    base: &str,
    user_token: &str,
    file_id: SnowflakeId,
    message_id: SnowflakeId,
    timeout: Duration,
    workers: &mut [&mut ChildProcess],
) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        assert_workers_running(workers).await;
        let (status, body) = grant_request(client, base, user_token, file_id, message_id).await;
        if status == StatusCode::OK {
            if let Some(grant) = body["grants"]
                .as_array()
                .and_then(|grants| grants.first())
                .and_then(|grant| grant["grant"].as_str())
            {
                return grant.to_string();
            }
        } else if status != StatusCode::SERVICE_UNAVAILABLE {
            panic!("file grant for {message_id} failed: {status} {body}");
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for file grant for {message_id}: {status} {body}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn wait_for_refs(
    pool: &PgPool,
    ids: &[SnowflakeId],
    expected_total: i64,
    expected_confirmed: i64,
    timeout: Duration,
    workers: &mut [&mut ChildProcess],
) {
    let deadline = Instant::now() + timeout;
    loop {
        assert_workers_running(workers).await;
        let actual = ref_summary(pool, ids).await;
        if actual == (expected_total, expected_confirmed) {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timed out waiting for Files refs total={expected_total} confirmed={expected_confirmed}, got {actual:?}"
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn wait_for_outbox_published(
    pool: &PgPool,
    ids: &[SnowflakeId],
    event_type: &str,
    expected: i64,
    timeout: Duration,
    workers: &mut [&mut ChildProcess],
) {
    let deadline = Instant::now() + timeout;
    loop {
        assert_workers_running(workers).await;
        let actual = outbox_published_count(pool, ids, event_type).await;
        if actual == expected {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for {expected} published {event_type} events, got {actual}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires freshly provisioned isolated NATS streams and current workspace binaries"]
async fn expanded_file_attachments_survive_pre_persistence_and_confirm_release() {
    for name in [
        "SYNCWAVE_POSTGRES_URL",
        "SYNCWAVE_TEST_FILES_POSTGRES_URL",
        "SYNCWAVE_IDENTITY_INTERNAL_URL",
        "SYNCWAVE_FILES_INTERNAL_URL",
        FILES_CALLER_TOKEN_ENV,
    ] {
        let _ = required_env(name);
    }
    let identity_base = required_env("SYNCWAVE_IDENTITY_INTERNAL_URL")
        .trim_end_matches('/')
        .to_string();
    let files_base = required_env("SYNCWAVE_FILES_INTERNAL_URL")
        .trim_end_matches('/')
        .to_string();
    let files_caller = required_env(FILES_CALLER_TOKEN_ENV);
    let client = http_client();
    let collab_pool = db_pool("SYNCWAVE_POSTGRES_URL").await;
    let files_pool = db_pool("SYNCWAVE_TEST_FILES_POSTGRES_URL").await;
    let log_dir =
        std::env::temp_dir().join(format!("syncwave-105-{}", &random_correlation_id()[..8]));
    fs::create_dir_all(&log_dir).expect("create test process log directory");
    println!("file_attachment_test_log_dir={}", log_dir.display());

    let (app, deps): (Router, Arc<Dependencies>) =
        build_router_with_generator(test_generator(6520))
            .await
            .expect("real Collaboration router assembly");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind in-process Collaboration HTTP");
    let address = listener.local_addr().expect("Collaboration HTTP address");
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .await
            .expect("in-process Collaboration HTTP server");
    });
    let server_base = format!("http://127.0.0.1:{}", address.port());

    let (_a, a_token) = identity_user(&client, &identity_base, "atta").await;
    let (b, b_token) = identity_user(&client, &identity_base, "attb").await;
    let (c, c_token) = identity_user(&client, &identity_base, "attc").await;
    make_friends(&client, &server_base, &a_token, &b_token, b).await;
    make_friends(&client, &server_base, &a_token, &c_token, c).await;
    let room = create_group(
        &client,
        &server_base,
        &a_token,
        &unique("attachments-"),
        &[b, c],
    )
    .await;

    let png = STANDARD
        .decode(PNG_1X1_BASE64)
        .expect("deterministic PNG fixture");
    let uploads = [
        ("image", "attachment.png", png, "image payload"),
        (
            "voice",
            "voice-note.wav",
            wav_voice_fixture(250),
            "voice payload",
        ),
        (
            "video",
            "clip.mp4",
            mp4_video_fixture(1_500),
            "video payload",
        ),
        (
            "file",
            "notes.txt",
            b"syncwave file attachment payload".to_vec(),
            "file payload",
        ),
    ];
    type UploadedAttachment = (&'static str, SnowflakeId, Vec<u8>);
    let mut uploaded: Vec<UploadedAttachment> = Vec::new();
    for (kind, name, bytes, _) in &uploads {
        let file_id = upload_file(&client, &files_base, &b_token, name, bytes).await;
        uploaded.push((*kind, file_id, bytes.to_vec()));
    }
    println!(
        "file_attachment_uploaded_kinds={}",
        uploaded
            .iter()
            .map(|(kind, _, _)| *kind)
            .collect::<Vec<_>>()
            .join(",")
    );

    let mut specs = Vec::new();
    for (kind, file_id, bytes) in &uploaded {
        for suffix in ["one", "two"] {
            let message_key = unique(&format!("att-{kind}-{suffix}-"));
            let content = format!("{{\"file_id\":\"{file_id}\"}}");
            specs.push(MessageSpec {
                kind,
                file_id: *file_id,
                bytes: bytes.to_vec(),
                content,
                client_msg_id: message_key,
            });
        }
    }

    // Concurrent acceptance of two messages for each of the four attachment
    // kinds. Files reserves the references before each accepted ACK returns.
    let send_client = client.clone();
    let send_token = b_token.clone();
    let send_base = server_base.clone();
    let send_futures = specs.into_iter().map(|spec| {
        let client = send_client.clone();
        let token = send_token.clone();
        let base = send_base.clone();
        async move {
            let message_id = send_message(
                &client,
                &base,
                &token,
                room,
                &spec.client_msg_id,
                spec.kind,
                &spec.content,
            )
            .await;
            SentMessage {
                kind: spec.kind,
                file_id: spec.file_id,
                message_id,
                bytes: spec.bytes,
            }
        }
    });
    let sent = join_all(send_futures).await;
    assert_eq!(sent.len(), 8, "two messages per attachment kind");
    let mut grouped: BTreeMap<&'static str, Vec<&SentMessage>> = BTreeMap::new();
    for message in &sent {
        grouped.entry(message.kind).or_default().push(message);
    }
    for (kind, messages) in &grouped {
        assert_eq!(messages.len(), 2, "messages for {kind}");
    }
    let all_ids: Vec<SnowflakeId> = sent.iter().map(|message| message.message_id).collect();
    let all_items: Vec<Value> = sent
        .iter()
        .map(|message| verify_item(message, room))
        .collect();

    let initial_refs = ref_rows(&files_pool, &all_ids).await;
    for message in &sent {
        assert_eq!(
            initial_refs.get(&message.message_id.get()),
            Some(&(1, 0)),
            "accepted message {} must have one unconfirmed Files reservation",
            message.message_id
        );
    }
    assert_eq!(message_count(&collab_pool, &all_ids).await, 0);
    let (pending_status, pending_body) =
        verify_request(&client, &server_base, &files_caller, &all_items).await;
    assert_eq!(
        pending_status,
        StatusCode::SERVICE_UNAVAILABLE,
        "accepted but unresolved messages must keep Files verify fail-closed: {pending_body}"
    );
    assert_eq!(
        pending_body["error"]["code"], "message_state_unavailable",
        "pre-persistence verify code"
    );
    let image_message = grouped
        .get("image")
        .and_then(|messages| messages.first())
        .expect("image attachment message");
    let (pending_grant_status, pending_grant_body) = grant_request(
        &client,
        &server_base,
        &c_token,
        image_message.file_id,
        image_message.message_id,
    )
    .await;
    assert_eq!(
        pending_grant_status,
        StatusCode::SERVICE_UNAVAILABLE,
        "unresolved accepted message must not issue a read-through grant: {pending_grant_body}"
    );

    // Proves that the real Files worker tries reconciliation, receives the
    // fail-closed verify error, and keeps the reservations.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let mut first_files_worker = ChildProcess::spawn(
        "files-worker-pre-persist",
        target_binary("files-worker"),
        &files_worker_env(&server_base, &identity_base, "1000"),
        &log_dir,
    );
    wait_for_log(
        &mut first_files_worker,
        "\"code\":\"files_worker_started\"",
        Duration::from_secs(20),
    )
    .await;
    wait_for_log(
        &mut first_files_worker,
        "files_verify_unavailable",
        Duration::from_secs(30),
    )
    .await;
    if let Some(line) = first_files_worker
        .log()
        .lines()
        .find(|line| line.contains("files_verify_unavailable"))
    {
        println!("files_worker_pre_persist_verify_log={line}");
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    let refs_after_worker_attempt = ref_rows(&files_pool, &all_ids).await;
    for message in &sent {
        assert_eq!(
            refs_after_worker_attempt.get(&message.message_id.get()),
            Some(&(1, 0)),
            "real Files worker must keep the unconfirmed reservation for accepted message {}",
            message.message_id
        );
    }
    assert_eq!(message_count(&collab_pool, &all_ids).await, 0);
    first_files_worker.stop();

    // Start only the sequence worker. Accepted markers are replaced by Redis
    // cached messages; PostgreSQL still has no message rows.
    let mut msg_transfer = ChildProcess::spawn(
        "collaboration-msgtransfer",
        target_binary("collaboration-msgtransfer"),
        &message_data_env("message-seq.local.env", &[]),
        &log_dir,
    );
    wait_for_log(
        &mut msg_transfer,
        "message_seq_worker_started",
        Duration::from_secs(30),
    )
    .await;
    wait_for_verify_active(
        &client,
        &server_base,
        &files_caller,
        &all_items,
        Duration::from_secs(30),
        &mut [&mut msg_transfer],
    )
    .await;
    assert_eq!(
        message_count(&collab_pool, &all_ids).await,
        0,
        "msgtransfer must not persist messages"
    );
    for message in &sent {
        assert_eq!(
            ref_rows(&files_pool, &[message.message_id])
                .await
                .get(&message.message_id.get()),
            Some(&(1, 0)),
            "read-through must not confirm or release Files reference {}",
            message.message_id
        );
    }
    let mut grants = BTreeMap::new();
    for message in &sent {
        let grant = wait_for_grant(
            &client,
            &server_base,
            &c_token,
            message.file_id,
            message.message_id,
            Duration::from_secs(30),
            &mut [&mut msg_transfer],
        )
        .await;
        grants.insert(message.message_id, grant);
    }
    for (kind, messages) in &grouped {
        let message = messages[0];
        let grant = grants
            .get(&message.message_id)
            .unwrap_or_else(|| panic!("read-through grant for {kind}"));
        let (status, content) =
            fetch_file_content(&client, &files_base, &c_token, message.file_id, grant).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "Files must authorize {kind} from the Redis pending message"
        );
        assert_eq!(content, message.bytes, "Files content for {kind}");
    }
    println!("read_through_grants_and_content=true");

    // Start persistence, outbox delivery and the real Files event consumer.
    // The second Files worker uses a long reconcile horizon so confirmation is
    // driven by the real outbox events, not by polling reconciliation.
    let mut msg_persist = ChildProcess::spawn(
        "collaboration-msgpersist",
        target_binary("collaboration-msgpersist"),
        &message_data_env("message-persist.local.env", &[]),
        &log_dir,
    );
    let mut outbox = ChildProcess::spawn(
        "collaboration-outbox",
        target_binary("collaboration-outbox"),
        &service_env(
            &[".env", "collaboration.local.env"],
            &[
                ("SYNCWAVE_OUTBOX_POLL_MS", "50".to_string()),
                ("SYNCWAVE_OUTBOX_BATCH_SIZE", "100".to_string()),
            ],
        ),
        &log_dir,
    );
    let mut second_files_worker = ChildProcess::spawn(
        "files-worker-persisted",
        target_binary("files-worker"),
        &files_worker_env(&server_base, &identity_base, "604800000"),
        &log_dir,
    );
    wait_for_log(
        &mut msg_persist,
        "message_persist_worker_started",
        Duration::from_secs(30),
    )
    .await;
    wait_for_log(&mut outbox, "outbox_started", Duration::from_secs(30)).await;
    wait_for_log(
        &mut second_files_worker,
        "\"code\":\"files_worker_started\"",
        Duration::from_secs(20),
    )
    .await;

    wait_for_message_count(
        &collab_pool,
        &all_ids,
        8,
        Duration::from_secs(30),
        &mut [
            &mut msg_transfer,
            &mut msg_persist,
            &mut outbox,
            &mut second_files_worker,
        ],
    )
    .await;
    let stored_types: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, content_type, content FROM messages WHERE id = ANY($1::bigint[])",
    )
    .bind(raw_ids(&all_ids))
    .fetch_all(&collab_pool)
    .await
    .expect("read persisted attachment messages");
    for message in &sent {
        let row = stored_types
            .iter()
            .find(|(id, _, _)| *id == message.message_id.get())
            .unwrap_or_else(|| panic!("persisted message {}", message.message_id));
        assert_eq!(row.1, message.kind);
        assert_eq!(
            row.2,
            format!("{{\"file_id\":\"{}\"}}", message.file_id),
            "persisted file attachment content"
        );
    }

    wait_for_refs(
        &files_pool,
        &all_ids,
        8,
        8,
        Duration::from_secs(120),
        &mut [
            &mut msg_transfer,
            &mut msg_persist,
            &mut outbox,
            &mut second_files_worker,
        ],
    )
    .await;
    wait_for_outbox_published(
        &collab_pool,
        &all_ids,
        "file.reference.confirmed",
        8,
        Duration::from_secs(120),
        &mut [
            &mut msg_transfer,
            &mut msg_persist,
            &mut outbox,
            &mut second_files_worker,
        ],
    )
    .await;
    println!("persisted_confirmations=true");

    // Recall one of the two messages per type first. The remaining message
    // must retain its confirmed Files reference, proving per-message release.
    let first_ids: Vec<SnowflakeId> = grouped
        .values()
        .map(|messages| messages[0].message_id)
        .collect();
    let second_ids: Vec<SnowflakeId> = grouped
        .values()
        .map(|messages| messages[1].message_id)
        .collect();
    assert_eq!(first_ids.len(), 4);
    assert_eq!(second_ids.len(), 4);
    let recall_futures = first_ids.iter().map(|message_id| {
        let client = client.clone();
        let base = server_base.clone();
        let token = b_token.clone();
        async move { recall_message(&client, &base, &token, room, *message_id).await }
    });
    join_all(recall_futures).await;
    wait_for_refs(
        &files_pool,
        &first_ids,
        0,
        0,
        Duration::from_secs(120),
        &mut [
            &mut msg_transfer,
            &mut msg_persist,
            &mut outbox,
            &mut second_files_worker,
        ],
    )
    .await;
    assert_eq!(
        ref_summary(&files_pool, &second_ids).await,
        (4, 4),
        "unrecalled messages must retain their confirmed Files references"
    );
    let recalled_message = grouped
        .values()
        .next()
        .and_then(|messages| messages.first())
        .expect("first recalled attachment message");
    let (recalled_grant_status, recalled_grant_body) = grant_request(
        &client,
        &server_base,
        &c_token,
        recalled_message.file_id,
        first_ids[0],
    )
    .await;
    assert_eq!(recalled_grant_status, StatusCode::OK);
    assert!(
        recalled_grant_body["grants"]
            .as_array()
            .is_some_and(|grants| grants.is_empty()),
        "recalled message must not yield a new file grant"
    );
    wait_for_outbox_published(
        &collab_pool,
        &first_ids,
        "file.reference.released",
        4,
        Duration::from_secs(120),
        &mut [
            &mut msg_transfer,
            &mut msg_persist,
            &mut outbox,
            &mut second_files_worker,
        ],
    )
    .await;

    let recall_futures = second_ids.iter().map(|message_id| {
        let client = client.clone();
        let base = server_base.clone();
        let token = b_token.clone();
        async move { recall_message(&client, &base, &token, room, *message_id).await }
    });
    join_all(recall_futures).await;
    wait_for_refs(
        &files_pool,
        &all_ids,
        0,
        0,
        Duration::from_secs(120),
        &mut [
            &mut msg_transfer,
            &mut msg_persist,
            &mut outbox,
            &mut second_files_worker,
        ],
    )
    .await;
    assert_eq!(
        recalled_message_count(&collab_pool, &all_ids).await,
        8,
        "all attachment messages must be recalled"
    );
    wait_for_outbox_published(
        &collab_pool,
        &all_ids,
        "file.reference.released",
        8,
        Duration::from_secs(120),
        &mut [
            &mut msg_transfer,
            &mut msg_persist,
            &mut outbox,
            &mut second_files_worker,
        ],
    )
    .await;
    println!("recall_releases_and_other_references=true");
    println!("message_attachment_pipeline_real=true");

    second_files_worker.stop();
    outbox.stop();
    msg_persist.stop();
    msg_transfer.stop();
    server.abort();
    let _ = server.await;
    deps.close().await;
    collab_pool.close().await;
    files_pool.close().await;
}

fn wav_voice_fixture(duration_ms: u32) -> Vec<u8> {
    let byte_rate = 16_000u32;
    let data_len = byte_rate * duration_ms / 1_000;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&16_000u32.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.extend(std::iter::repeat_n(0u8, data_len as usize));
    bytes
}

fn mp4_video_fixture(duration_ms: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&24u32.to_be_bytes());
    bytes.extend_from_slice(b"ftyp");
    bytes.extend_from_slice(b"isom");
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(b"isom");
    bytes.extend_from_slice(b"iso2");
    let mut mvhd = vec![0u8; 100];
    mvhd[12..16].copy_from_slice(&1_000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&duration_ms.to_be_bytes());
    let mut moov = Vec::new();
    moov.extend_from_slice(&(8u32 + 8 + mvhd.len() as u32).to_be_bytes());
    moov.extend_from_slice(b"moov");
    moov.extend_from_slice(&(8u32 + mvhd.len() as u32).to_be_bytes());
    moov.extend_from_slice(b"mvhd");
    moov.extend_from_slice(&mvhd);
    bytes.extend_from_slice(&moov);
    bytes
}
