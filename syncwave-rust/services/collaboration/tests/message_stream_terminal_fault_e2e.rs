//! Real dependency-fault coverage for task 8.14 Stream terminalization.
//!
//! A host-side controller stops and restarts the real isolated PostgreSQL,
//! Redis and NATS containers on synchronized request/ack files. The test keeps
//! the production Collaboration server and terminal worker processes running
//! across the faults, then verifies PostgreSQL convergence and the absence of
//! a premature `completed` view.

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};

const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const TERMINAL_TIMEOUT: Duration = Duration::from_secs(45);
const CONTROL_TIMEOUT: Duration = Duration::from_secs(120);
const STREAM_CONTENT: &str =
    "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}";

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing real test environment: {name}"))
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

struct ChildGuard {
    label: String,
    child: Option<Child>,
}

impl ChildGuard {
    fn spawn(label: impl Into<String>, binary: &str, overrides: &[(&str, String)]) -> Self {
        let label = label.into();
        let mut command = Command::new(binary);
        for (key, value) in overrides {
            command.env(key, value);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label} ({binary}) failed: {error}"));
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
                    "{} exited before the stream terminal fault test completed: {status}",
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

fn control_dir() -> PathBuf {
    let raw = required("SYNCWAVE_STREAM_TERMINAL_FAULT_DIR");
    let path = PathBuf::from(raw);
    assert!(
        path.is_dir(),
        "fault coordination directory must be a mounted directory"
    );
    path
}

fn request_file(dir: &Path, action: &str) -> PathBuf {
    dir.join(format!("{action}.request"))
}

fn ack_file(dir: &Path, action: &str) -> PathBuf {
    dir.join(format!("{action}.ack"))
}

async fn fault_control(dir: &Path, action: &str) {
    let request = request_file(dir, action);
    let ack = ack_file(dir, action);
    let _ = fs::remove_file(&ack);
    fs::write(&request, b"request")
        .unwrap_or_else(|error| panic!("write fault request {action}: {error}"));
    let deadline = Instant::now() + CONTROL_TIMEOUT;
    loop {
        if ack.is_file() {
            let _ = fs::remove_file(&ack);
            return;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for host fault action {action}");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn wait_ready(client: &Client, base: &str, server: &mut ChildGuard) {
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        server.assert_running();
        if let Ok(response) = client.get(format!("{base}/health/ready")).send().await {
            if response.status().is_success() {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("collaboration server did not become ready");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn start_server(shards: u32) -> (ChildGuard, String) {
    let port = free_port();
    let base = format!("http://127.0.0.1:{port}");
    let mut server = ChildGuard::spawn(
        "collaboration-server",
        env!("CARGO_BIN_EXE_collaboration-server"),
        &[
            ("SYNCWAVE_BIND", format!("127.0.0.1:{port}")),
            ("SYNCWAVE_MESSAGE_SHARDS", shards.to_string()),
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "6523".to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    wait_ready(&http_client(), &base, &mut server).await;
    (server, base)
}

fn start_terminal_worker() -> ChildGuard {
    ChildGuard::spawn(
        "collaboration-stream-terminal",
        env!("CARGO_BIN_EXE_collaboration-stream-terminal"),
        &[
            ("SYNCWAVE_STREAM_TERMINAL_POLL_MS", "50".to_string()),
            ("SYNCWAVE_STREAM_TERMINAL_RETRY_BASE_MS", "1000".to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    )
}

async fn register_account(
    client: &Client,
    identity_base: &str,
    prefix: &str,
) -> (SnowflakeId, String) {
    let username = unique(prefix);
    let register = client
        .post(format!("{identity_base}/v1/auth/register"))
        .json(&json!({"username": username, "password": PASSWORD}))
        .send()
        .await
        .expect("real Identity register");
    assert_eq!(register.status(), StatusCode::CREATED);
    let login = client
        .post(format!("{identity_base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": PASSWORD,
            "device": {"name": "stream-terminal-fault-e2e", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
    assert_eq!(login.status(), StatusCode::OK);
    let body: Value = login.json().await.expect("login JSON");
    (
        snowflake(&body["user"]["id"]),
        body["access_token"]
            .as_str()
            .expect("access token")
            .to_string(),
    )
}

async fn make_friends(
    client: &Client,
    base: &str,
    requester_token: &str,
    target_token: &str,
    target: SnowflakeId,
) {
    let response = client
        .post(format!("{base}/v1/contacts/requests"))
        .bearer_auth(requester_token)
        .json(&json!({"target_id": target}))
        .send()
        .await
        .expect("friend request");
    assert_eq!(response.status(), StatusCode::CREATED);
    let body: Value = response.json().await.expect("friend request JSON");
    let request_id = body["request"]["id"]
        .as_str()
        .expect("friend request id")
        .to_string();
    let response = client
        .post(format!("{base}/v1/contacts/requests/{request_id}/accept"))
        .bearer_auth(target_token)
        .send()
        .await
        .expect("friend accept");
    assert_eq!(response.status(), StatusCode::OK);
}

async fn create_direct_room(
    client: &Client,
    base: &str,
    token: &str,
    peer: SnowflakeId,
) -> SnowflakeId {
    let response = client
        .post(format!("{base}/v1/rooms"))
        .bearer_auth(token)
        .json(&json!({"type": "direct", "member_ids": [peer]}))
        .send()
        .await
        .expect("create direct room");
    assert_eq!(response.status(), StatusCode::CREATED);
    let body: Value = response.json().await.expect("room JSON");
    snowflake(&body["id"])
}

async fn db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("connect to real Collaboration PostgreSQL")
}

async fn seed_persisted_stream(
    pool: &PgPool,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: &str,
) {
    let mut tx = pool
        .begin()
        .await
        .expect("begin real message fixture transaction");
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, version, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, decode(repeat('ab', 32), 'hex'), \
                 'stream', $6, 1, now(), now())",
    )
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender_id)
    .bind(client_msg_id)
    .bind(STREAM_CONTENT)
    .execute(&mut *tx)
    .await
    .expect("seed real persisted stream message");
    sqlx::query(
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES ($1, 1, 'upsert')",
    )
    .bind(message_id)
    .execute(&mut *tx)
    .await
    .expect("seed real initial search task");
    let change_seq: i64 = sqlx::query_scalar(
        "UPDATE rooms \
         SET last_seq = GREATEST(last_seq, $2), \
             last_change_seq = last_change_seq + 1, \
             last_activity_at = GREATEST(last_activity_at, now()) \
         WHERE id = $1 RETURNING last_change_seq",
    )
    .bind(room_id)
    .bind(room_seq)
    .fetch_one(&mut *tx)
    .await
    .expect("advance real room change sequence");
    sqlx::query(
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES ($1, $2, 'message.created', $3, 1)",
    )
    .bind(room_id)
    .bind(change_seq)
    .bind(message_id)
    .execute(&mut *tx)
    .await
    .expect("seed real message-created room event");
    tx.commit()
        .await
        .expect("commit real message fixture transaction");
}

async fn read(
    client: &Client,
    base: &str,
    token: &str,
    message_id: SnowflakeId,
    query: &str,
) -> (StatusCode, Value) {
    let response = client
        .get(format!("{base}/v1/messages/{message_id}/stream{query}"))
        .bearer_auth(token)
        .send()
        .await
        .expect("real stream read");
    let status = response.status();
    let value: Value = response.json().await.expect("stream read JSON");
    (status, value)
}

async fn append_ok(
    client: &Client,
    base: &str,
    token: &str,
    message_id: SnowflakeId,
    start_index: u64,
    packets: &[&str],
    end: bool,
) {
    let response = client
        .post(format!("{base}/v1/messages/{message_id}/stream/append"))
        .bearer_auth(token)
        .json(&json!({"start_index": start_index, "packets": packets, "end": end}))
        .send()
        .await
        .expect("real stream append");
    let status = response.status();
    let body: Value = response.json().await.expect("stream append JSON");
    assert_eq!(status, StatusCode::OK, "append failed: {body}");
}

async fn delay_task(pool: &PgPool, message_id: SnowflakeId) -> DateTime<Utc> {
    sqlx::query_scalar(
        "UPDATE message_stream_terminal_tasks \
         SET available_at = now() + interval '10 seconds' \
         WHERE message_id = $1 RETURNING available_at",
    )
    .bind(message_id)
    .fetch_one(pool)
    .await
    .expect("delay real terminal task")
}

async fn sleep_until(at: DateTime<Utc>) {
    let now = Utc::now();
    if at > now {
        let wait = (at - now).to_std().expect("future duration");
        tokio::time::sleep(wait).await;
    }
}

async fn wait_completed_http(
    client: &Client,
    base: &str,
    token: &str,
    message_id: SnowflakeId,
    worker: &mut ChildGuard,
) -> Value {
    let deadline = Instant::now() + TERMINAL_TIMEOUT;
    loop {
        worker.assert_running();
        match client
            .get(format!("{base}/v1/messages/{message_id}/stream"))
            .bearer_auth(token)
            .send()
            .await
        {
            Ok(response) if response.status() == StatusCode::OK => {
                let body: Value = response.json().await.expect("stream read JSON");
                if body["completed"] == true {
                    return body;
                }
            }
            _ => {}
        }
        if Instant::now() >= deadline {
            panic!("stream {message_id} did not become completed after fault recovery");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn message_content(pool: &PgPool, message_id: SnowflakeId) -> (String, i32) {
    sqlx::query_as("SELECT content, version FROM messages WHERE id = $1")
        .bind(message_id)
        .fetch_one(pool)
        .await
        .expect("read real persisted message")
}

async fn wait_db_finalized(pool: &PgPool, message_id: SnowflakeId, worker: &mut ChildGuard) {
    let deadline = Instant::now() + TERMINAL_TIMEOUT;
    loop {
        worker.assert_running();
        let row: Option<(i32, String)> =
            sqlx::query_as("SELECT version, content FROM messages WHERE id = $1")
                .bind(message_id)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten();
        if let Some((version, content)) = row {
            if version == 2 && content.ends_with("\"end\":true}") {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("stream {message_id} did not converge in PostgreSQL during the fault");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires host-coordinated real PostgreSQL/Redis/NATS outage control and real service processes"]
async fn stream_terminal_converges_across_real_dependency_outages() {
    let shards: u32 = required("SYNCWAVE_MESSAGE_SHARDS")
        .parse()
        .expect("numeric SYNCWAVE_MESSAGE_SHARDS");
    assert!((1..=1024).contains(&shards));
    let client = http_client();
    let pool = db().await;
    let identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL")
        .trim_end_matches('/')
        .to_string();
    let control = control_dir();
    let (mut server, base) = start_server(shards).await;

    let (a, a_token) = register_account(&client, &identity_base, "termfa").await;
    let (b, b_token) = register_account(&client, &identity_base, "termfb").await;
    make_friends(&client, &base, &a_token, &b_token, b).await;
    let room_id = create_direct_room(&client, &base, &a_token, b).await;
    let generator = IdGenerator::new(IdNamespace::Test, 7503).expect("test id generator");

    // PostgreSQL outage: the end task is durable before the worker starts, but
    // its availability is delayed so the outage covers the due instant. The
    // worker must survive and converge after PostgreSQL returns.
    let pg_id = generator.next().expect("postgres fault stream id");
    seed_persisted_stream(&pool, pg_id, room_id, 1, a, &unique("fault-pg-")).await;
    let (status, initial) = read(&client, &base, &a_token, pg_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(initial["completed"], false);
    append_ok(&client, &base, &a_token, pg_id, 0, &["pg"], true).await;
    let pg_due = delay_task(&pool, pg_id).await;
    let mut worker = start_terminal_worker();
    fault_control(&control, "pg-stop").await;
    sleep_until(pg_due + ChronoDuration::seconds(2)).await;
    worker.assert_running();
    fault_control(&control, "pg-start").await;
    let pg_completed = wait_completed_http(&client, &base, &a_token, pg_id, &mut worker).await;
    assert_eq!(pg_completed["completed"], true);
    assert_eq!(
        message_content(&pool, pg_id).await,
        (
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"pg\"],\"end\":true}"
                .to_string(),
            2
        )
    );

    // Redis outage: the task is due while Redis is down. PostgreSQL
    // finalization must still converge because it is a local transaction and
    // does not call Redis.
    worker.stop();
    let redis_id = generator.next().expect("redis fault stream id");
    seed_persisted_stream(&pool, redis_id, room_id, 2, a, &unique("fault-redis-")).await;
    let (status, initial) = read(&client, &base, &a_token, redis_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(initial["completed"], false);
    append_ok(&client, &base, &a_token, redis_id, 0, &["redis"], true).await;
    let redis_due = delay_task(&pool, redis_id).await;
    worker = start_terminal_worker();
    fault_control(&control, "redis-stop").await;
    sleep_until(redis_due + ChronoDuration::seconds(2)).await;
    wait_db_finalized(&pool, redis_id, &mut worker).await;
    assert_eq!(
        message_content(&pool, redis_id).await,
        (
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"redis\"],\"end\":true}"
                .to_string(),
            2
        )
    );
    fault_control(&control, "redis-start").await;
    let redis_completed =
        wait_completed_http(&client, &base, &a_token, redis_id, &mut worker).await;
    assert_eq!(redis_completed["completed"], true);
    assert_eq!(redis_completed["packets"], json!(["redis"]));

    // The scheduler itself must recover after Redis returns: an already
    // expired open stream initialized after the restart must be discovered and
    // finalized through the normal timeout path.
    let timeout_id = generator.next().expect("post-redis timeout stream id");
    seed_persisted_stream(&pool, timeout_id, room_id, 3, a, &unique("fault-timeout-")).await;
    sqlx::query(
        "UPDATE messages \
         SET created_at = now() - interval '11 minutes', updated_at = created_at \
         WHERE id = $1",
    )
    .bind(timeout_id)
    .execute(&pool)
    .await
    .expect("age real stream fixture for timeout scheduling");
    let (status, timeout_initial) = read(&client, &base, &a_token, timeout_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(timeout_initial["completed"], false);
    let timeout_completed =
        wait_completed_http(&client, &base, &a_token, timeout_id, &mut worker).await;
    assert_eq!(timeout_completed["completed"], true);
    assert_eq!(
        message_content(&pool, timeout_id).await,
        (
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":true}".to_string(),
            2
        )
    );

    // NATS outage: stream append/finalization does not depend on NATS. WS
    // stream.completed delivery is task 8.13; this task verifies only that the
    // durable terminal path still converges while NATS is unavailable.
    let nats_id = generator.next().expect("nats fault stream id");
    seed_persisted_stream(&pool, nats_id, room_id, 4, a, &unique("fault-nats-")).await;
    let (status, initial) = read(&client, &base, &a_token, nats_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(initial["completed"], false);
    fault_control(&control, "nats-stop").await;
    append_ok(&client, &base, &a_token, nats_id, 0, &["nats"], true).await;
    let nats_completed = wait_completed_http(&client, &base, &a_token, nats_id, &mut worker).await;
    assert_eq!(nats_completed["completed"], true);
    assert_eq!(nats_completed["packets"], json!(["nats"]));
    assert_eq!(
        message_content(&pool, nats_id).await,
        (
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"nats\"],\"end\":true}"
                .to_string(),
            2
        )
    );
    fault_control(&control, "nats-start").await;

    let terminal_tasks_left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_stream_terminal_tasks \
         WHERE message_id = ANY($1::bigint[])",
    )
    .bind(vec![pg_id, redis_id, timeout_id, nats_id])
    .fetch_one(&pool)
    .await
    .expect("read residual terminal tasks");
    assert_eq!(terminal_tasks_left, 0);
    let completion_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_events \
         WHERE room_id = $1 AND event_type = 'stream.completed'",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .expect("read completion events after faults");
    assert_eq!(completion_events, 4);

    worker.stop();
    server.stop();
    println!(
        "stream_terminal_fault_e2e=ok pg_message_id={pg_id} redis_message_id={redis_id} timeout_message_id={timeout_id} nats_message_id={nats_id} postgres_outage_converged=true redis_outage_converged=true postgres_redis_timeout_scheduler_converged=true nats_outage_converged=true completion_events=4"
    );
}
