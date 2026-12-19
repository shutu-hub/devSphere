//! Real PostgreSQL/Redis/Identity coverage for task 8.14 Stream terminal
//! tasks: terminal scheduling from an ended stream and from an expired stream,
//! PostgreSQL content/version/change-log/search-task finalization, a stopped
//! terminal worker, and a retry after a real PostgreSQL version conflict.
//!
//! The test uses seeded persisted Stream rows (the initial persistence path is
//! covered by task 8.11) and the production HTTP server plus the production
//! `collaboration-stream-terminal` binary. It does not fake terminal content,
//! use an in-memory store, or mark `completed` before PostgreSQL commits.

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    env,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};

const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const TERMINAL_TIMEOUT: Duration = Duration::from_secs(30);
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
                    "{} exited before the stream terminal test completed: {status}",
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
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "6522".to_string()),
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
            "device": {"name": "stream-terminal-e2e", "platform": "test"}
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
    created_at: DateTime<Utc>,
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
                 'stream', $6, 1, $7, $7)",
    )
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender_id)
    .bind(client_msg_id)
    .bind(STREAM_CONTENT)
    .bind(created_at)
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
             last_activity_at = GREATEST(last_activity_at, $3) \
         WHERE id = $1 RETURNING last_change_seq",
    )
    .bind(room_id)
    .bind(room_seq)
    .bind(created_at)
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

async fn wait_stream_completed(
    client: &Client,
    base: &str,
    token: &str,
    message_id: SnowflakeId,
    worker: &mut ChildGuard,
) -> Value {
    let deadline = Instant::now() + TERMINAL_TIMEOUT;
    loop {
        worker.assert_running();
        let (status, body) = read(client, base, token, message_id, "").await;
        if status == StatusCode::OK && body["completed"] == true {
            return body;
        }
        if status != StatusCode::OK && status != StatusCode::SERVICE_UNAVAILABLE {
            panic!("unexpected stream read while waiting for terminalization: {status} {body}");
        }
        if Instant::now() >= deadline {
            panic!("stream {message_id} was not terminalized in time: {status} {body}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn message_content(pool: &PgPool, message_id: SnowflakeId) -> (String, i32) {
    sqlx::query_as("SELECT content, version FROM messages WHERE id = $1")
        .bind(message_id)
        .fetch_one(pool)
        .await
        .expect("read real persisted message")
}

async fn message_search_tasks(pool: &PgPool, message_id: SnowflakeId) -> Vec<(i32, String)> {
    sqlx::query_as(
        "SELECT message_version, operation FROM message_search_tasks \
         WHERE message_id = $1 ORDER BY message_version, operation",
    )
    .bind(message_id)
    .fetch_all(pool)
    .await
    .expect("read real search tasks")
}

async fn terminal_task_count(pool: &PgPool, message_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM message_stream_terminal_tasks WHERE message_id = $1")
        .bind(message_id)
        .fetch_one(pool)
        .await
        .expect("read real terminal task count")
}

async fn history_item(
    client: &Client,
    base: &str,
    token: &str,
    room_id: SnowflakeId,
    message_id: SnowflakeId,
) -> Value {
    let response = client
        .get(format!("{base}/v1/rooms/{room_id}/messages?limit=10"))
        .bearer_auth(token)
        .send()
        .await
        .expect("real final history read");
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("history JSON");
    body["items"]
        .as_array()
        .expect("history items array")
        .iter()
        .find(|item| item["id"] == message_id.to_string())
        .cloned()
        .unwrap_or_else(|| panic!("completed stream {message_id} missing from history: {body}"))
}

async fn set_room_sequence(room_id: SnowflakeId, target: i64) {
    let url = required("SYNCWAVE_MESSAGE_REDIS_URL");
    let client = redis::Client::open(url).expect("open real Redis URL");
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .expect("connect real Redis");
    let key = format!("syncwave:message:room:{room_id}:seq");
    let _: () = redis::cmd("SET")
        .arg(key)
        .arg(target.to_string())
        .query_async(&mut connection)
        .await
        .expect("set real Redis room sequence fixture");
}

async fn delete_redis_key(key: &str) {
    let url = required("SYNCWAVE_MESSAGE_REDIS_URL");
    let client = redis::Client::open(url).expect("open real Redis URL");
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .expect("connect real Redis");
    let existed: i64 = redis::cmd("EXISTS")
        .arg(key)
        .query_async(&mut connection)
        .await
        .expect("check real Redis stream state");
    assert_eq!(
        existed, 1,
        "stream state key must exist before loss injection"
    );
    let _: i64 = redis::cmd("DEL")
        .arg(key)
        .query_async(&mut connection)
        .await
        .expect("delete real Redis stream state");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated real PG/NATS/Redis/Identity and starts real server/worker processes"]
async fn stream_terminal_tasks_finalize_and_retry() {
    let shards: u32 = required("SYNCWAVE_MESSAGE_SHARDS")
        .parse()
        .expect("numeric SYNCWAVE_MESSAGE_SHARDS");
    assert!((1..=1024).contains(&shards));
    let client = http_client();
    let pool = db().await;
    let identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL")
        .trim_end_matches('/')
        .to_string();
    let (mut server, base) = start_server(shards).await;

    let (a, a_token) = register_account(&client, &identity_base, "termba").await;
    let (b, b_token) = register_account(&client, &identity_base, "termbb").await;
    make_friends(&client, &base, &a_token, &b_token, b).await;
    let room_id = create_direct_room(&client, &base, &a_token, b).await;

    let generator = IdGenerator::new(IdNamespace::Test, 7502).expect("test id generator");
    let now = Utc::now();
    let ended_id = generator.next().expect("ended stream id");
    let timed_out_id = generator.next().expect("timed-out stream id");
    let restart_id = generator.next().expect("restart stream id");
    seed_persisted_stream(
        &pool,
        ended_id,
        room_id,
        1,
        a,
        &unique("term-end-"),
        now - ChronoDuration::seconds(5),
    )
    .await;
    seed_persisted_stream(
        &pool,
        timed_out_id,
        room_id,
        2,
        a,
        &unique("term-timeout-"),
        now - ChronoDuration::minutes(11),
    )
    .await;
    seed_persisted_stream(
        &pool,
        restart_id,
        room_id,
        3,
        a,
        &unique("term-restart-"),
        now,
    )
    .await;
    set_room_sequence(room_id, 3).await;
    let room_change_seq_before: i64 =
        sqlx::query_scalar("SELECT last_change_seq FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .expect("read room change sequence");

    // Seed the Redis state while the terminal worker is intentionally absent.
    let (status, ended_initial) = read(&client, &base, &a_token, ended_id, "").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "initial ended read: {ended_initial}"
    );
    assert_eq!(ended_initial["completed"], false);
    let (status, timed_out_initial) = read(&client, &base, &a_token, timed_out_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(timed_out_initial["completed"], false);
    assert_eq!(timed_out_initial["end_received"], true);
    let (status, restart_initial) = read(&client, &base, &a_token, restart_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restart_initial["completed"], false);

    append_ok(&client, &base, &a_token, ended_id, 0, &["Hel"], false).await;
    append_ok(&client, &base, &a_token, ended_id, 1, &["lo!"], true).await;
    append_ok(&client, &base, &a_token, restart_id, 0, &["r"], true).await;
    let (status, ended_pending) = read(&client, &base, &a_token, ended_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ended_pending["end_received"], true);
    assert_eq!(ended_pending["completed"], false);
    assert!(ended_pending.get("message_version").is_none());
    assert!(ended_pending.get("change_cursor").is_none());
    let (content, version) = message_content(&pool, ended_id).await;
    assert_eq!(version, 1);
    assert_eq!(content, STREAM_CONTENT);
    let (content, version) = message_content(&pool, restart_id).await;
    assert_eq!(version, 1);
    assert_eq!(content, STREAM_CONTENT);
    assert_eq!(
        terminal_task_count(&pool, ended_id).await,
        1,
        "end=true must durably write the terminal task even when the worker is stopped"
    );
    assert_eq!(terminal_task_count(&pool, restart_id).await, 1);

    let mut worker = start_terminal_worker();
    let ended_completed =
        wait_stream_completed(&client, &base, &a_token, ended_id, &mut worker).await;
    assert_eq!(ended_completed["completed"], true);
    assert_eq!(ended_completed["end_received"], true);
    assert_eq!(ended_completed["next_index"], 2);
    assert_eq!(ended_completed["packets"], json!(["Hel", "lo!"]));
    assert_eq!(ended_completed["message_version"], 2);
    assert!(
        ended_completed["change_cursor"].as_i64().unwrap_or(0) > room_change_seq_before,
        "completed stream must expose a real persisted change cursor"
    );
    let final_ended_content =
        "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"Hel\",\"lo!\"],\"end\":true}";
    let (content, version) = message_content(&pool, ended_id).await;
    assert_eq!(version, 2);
    assert_eq!(content, final_ended_content);
    assert_eq!(
        message_search_tasks(&pool, ended_id).await,
        vec![(2, "upsert".to_string())],
        "terminalization must replace the stale search intent with the final version"
    );
    assert_eq!(terminal_task_count(&pool, ended_id).await, 0);

    let timed_out_completed =
        wait_stream_completed(&client, &base, &a_token, timed_out_id, &mut worker).await;
    assert_eq!(timed_out_completed["completed"], true);
    assert_eq!(timed_out_completed["end_received"], true);
    assert_eq!(timed_out_completed["next_index"], 0);
    let (content, version) = message_content(&pool, timed_out_id).await;
    assert_eq!(version, 2);
    assert_eq!(
        content,
        "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":true}"
    );
    assert_eq!(terminal_task_count(&pool, timed_out_id).await, 0);

    let restart_completed =
        wait_stream_completed(&client, &base, &a_token, restart_id, &mut worker).await;
    assert_eq!(restart_completed["completed"], true);
    let (content, version) = message_content(&pool, restart_id).await;
    assert_eq!(version, 2);
    assert_eq!(
        content,
        "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"r\"],\"end\":true}"
    );

    let history = history_item(&client, &base, &b_token, room_id, ended_id).await;
    assert_eq!(history["version"], 2);
    assert_eq!(history["content"], final_ended_content);
    let history = history_item(&client, &base, &b_token, room_id, timed_out_id).await;
    assert_eq!(history["version"], 2);
    assert_eq!(
        history["content"],
        json!("{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":true}")
    );

    let completion_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_events \
         WHERE room_id = $1 AND event_type = 'stream.completed' AND message_version = 2",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .expect("read real completion events");
    assert_eq!(completion_events, 3);
    let room_change_seq_after: i64 =
        sqlx::query_scalar("SELECT last_change_seq FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .expect("read room change sequence after terminalization");
    assert_eq!(room_change_seq_after, room_change_seq_before + 3);

    // Worker stop/restart: an ended state committed only to Redis must not be
    // reported completed while the worker is absent, and must converge after a
    // real worker restart.
    worker.stop();
    let restart2_id = generator.next().expect("second restart stream id");
    seed_persisted_stream(
        &pool,
        restart2_id,
        room_id,
        4,
        a,
        &unique("term-worker-"),
        Utc::now(),
    )
    .await;
    let (status, _) = read(&client, &base, &a_token, restart2_id, "").await;
    assert_eq!(status, StatusCode::OK);
    append_ok(&client, &base, &a_token, restart2_id, 0, &["w"], true).await;
    let (status, restart2_pending) = read(&client, &base, &a_token, restart2_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restart2_pending["end_received"], true);
    assert_eq!(restart2_pending["completed"], false);
    assert_eq!(terminal_task_count(&pool, restart2_id).await, 1);
    worker = start_terminal_worker();
    let restart2_completed =
        wait_stream_completed(&client, &base, &a_token, restart2_id, &mut worker).await;
    assert_eq!(restart2_completed["completed"], true);
    assert_eq!(terminal_task_count(&pool, restart2_id).await, 0);

    // Real PostgreSQL conflict retry: make the message version disagree with
    // the task base version, let the production worker fail and persist its
    // attempt, then repair the row and verify the retry converges without any
    // "completed" state while the conflict existed.
    worker.stop();
    let retry_id = generator.next().expect("retry stream id");
    seed_persisted_stream(
        &pool,
        retry_id,
        room_id,
        5,
        a,
        &unique("term-retry-"),
        Utc::now(),
    )
    .await;
    let (status, _) = read(&client, &base, &a_token, retry_id, "").await;
    assert_eq!(status, StatusCode::OK);
    append_ok(&client, &base, &a_token, retry_id, 0, &["x"], true).await;
    assert_eq!(terminal_task_count(&pool, retry_id).await, 1);
    let rows = sqlx::query("UPDATE messages SET version = 2 WHERE id = $1 AND version = 1")
        .bind(retry_id)
        .execute(&pool)
        .await
        .expect("inject real version conflict");
    assert_eq!(rows.rows_affected(), 1);
    worker = start_terminal_worker();
    let attempts_deadline = Instant::now() + TERMINAL_TIMEOUT;
    let (conflict_attempts, conflict_code) = loop {
        worker.assert_running();
        let row: Option<(i32, Option<String>)> = sqlx::query_as(
            "SELECT attempts, last_error_code FROM message_stream_terminal_tasks \
             WHERE message_id = $1",
        )
        .bind(retry_id)
        .fetch_optional(&pool)
        .await
        .expect("read terminal retry attempt");
        if let Some((attempts, code)) = row {
            if attempts >= 1 && code.is_some() {
                break (attempts, code.unwrap_or_default());
            }
        }
        if Instant::now() >= attempts_deadline {
            panic!("terminal worker did not persist a retry attempt for the version conflict");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(conflict_code, "message_version_conflict");
    let (content, version) = message_content(&pool, retry_id).await;
    assert_eq!(version, 2, "conflicting version must not be rewritten");
    assert_eq!(content, STREAM_CONTENT, "retry must not fake final content");
    assert_eq!(
        terminal_task_count(&pool, retry_id).await,
        1,
        "failed terminal task must remain durable for retry"
    );
    sqlx::query("UPDATE messages SET version = 1 WHERE id = $1 AND version = 2")
        .bind(retry_id)
        .execute(&pool)
        .await
        .expect("repair real message version");
    let retry_completed =
        wait_stream_completed(&client, &base, &a_token, retry_id, &mut worker).await;
    assert_eq!(retry_completed["completed"], true);
    assert_eq!(terminal_task_count(&pool, retry_id).await, 0);
    assert_eq!(
        message_search_tasks(&pool, retry_id).await,
        vec![(2, "upsert".to_string())]
    );

    // Redis state loss after `end=true`: the terminal task is already durable
    // in PostgreSQL. A reader must recover the final packets from that task
    // without claiming completion, and a restarted worker must still finalize
    // once the Redis state is gone.
    worker.stop();
    let redis_lost_id = generator.next().expect("redis-lost stream id");
    seed_persisted_stream(
        &pool,
        redis_lost_id,
        room_id,
        6,
        a,
        &unique("term-redis-lost-"),
        Utc::now(),
    )
    .await;
    set_room_sequence(room_id, 6).await;
    let (status, _) = read(&client, &base, &a_token, redis_lost_id, "").await;
    assert_eq!(status, StatusCode::OK);
    append_ok(
        &client,
        &base,
        &a_token,
        redis_lost_id,
        0,
        &["recovered"],
        true,
    )
    .await;
    assert_eq!(terminal_task_count(&pool, redis_lost_id).await, 1);
    delete_redis_key(&format!("syncwave:message:stream:{redis_lost_id}")).await;
    let (status, recovered_pending) = read(&client, &base, &a_token, redis_lost_id, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(recovered_pending["completed"], false);
    assert_eq!(recovered_pending["end_received"], true);
    assert_eq!(recovered_pending["next_index"], 1);
    assert_eq!(recovered_pending["packets"], json!(["recovered"]));
    assert!(recovered_pending.get("message_version").is_none());
    worker = start_terminal_worker();
    let redis_lost_completed =
        wait_stream_completed(&client, &base, &a_token, redis_lost_id, &mut worker).await;
    assert_eq!(redis_lost_completed["completed"], true);
    assert_eq!(redis_lost_completed["packets"], json!(["recovered"]));
    assert_eq!(
        message_content(&pool, redis_lost_id).await,
        (
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"recovered\"],\"end\":true}"
                .to_string(),
            2
        )
    );

    let all_changes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_events WHERE room_id = $1 AND event_type = 'stream.completed'",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .expect("count all stream completion events");
    assert_eq!(all_changes, 6);

    worker.stop();
    server.stop();
    println!(
        "stream_terminal_e2e=ok ended_message_id={ended_id} timeout_message_id={timed_out_id} restart_message_id={restart_id} worker_restart_message_id={restart2_id} retry_message_id={retry_id} retry_attempts={conflict_attempts} retry_code={conflict_code} redis_lost_message_id={redis_lost_id} final_versions=2 completion_events=6"
    );
}
