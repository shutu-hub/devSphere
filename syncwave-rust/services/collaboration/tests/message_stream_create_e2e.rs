//! Real process-level coverage for task 8.11 Stream initial creation:
//! canonical initial envelope validation, idempotent acceptance, real
//! transfer/persist worker persistence, search-task intent and authoritative
//! history read, using the current Collaboration server and message worker
//! binaries against real PostgreSQL, Redis, NATS JetStream and Identity.
//!
//! Run only in an isolated stack with no other message workers.

use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    env,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};

const PASSWORD: &str = "correct horse battery";
const OWNER_TTL_MS: u64 = 2_000;
const OWNER_HEARTBEAT_MS: u64 = 500;
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const PERSIST_TIMEOUT: Duration = Duration::from_secs(45);
const STOP_LEASE_WAIT: Duration = Duration::from_millis(OWNER_TTL_MS + 1_000);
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
                    "{} exited before the stream test completed: {status}",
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

fn spawn_workers(shards: u32, tag: &str) -> Vec<ChildGuard> {
    let seq_id = unique("stream-seq-");
    let persist_id = unique("stream-persist-");
    let common = |worker_id: String, instance: u16| {
        vec![
            ("SYNCWAVE_MESSAGE_SHARDS", shards.to_string()),
            ("SYNCWAVE_MESSAGE_SHARD_START", "0".to_string()),
            ("SYNCWAVE_MESSAGE_SHARD_END", shards.to_string()),
            ("SYNCWAVE_MESSAGE_WORKER_ID", worker_id),
            ("SYNCWAVE_MESSAGE_OWNER_TTL_MS", OWNER_TTL_MS.to_string()),
            (
                "SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS",
                OWNER_HEARTBEAT_MS.to_string(),
            ),
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", instance.to_string()),
            ("RUST_LOG", "info".to_string()),
        ]
    };
    vec![
        ChildGuard::spawn(
            format!("collaboration-msgtransfer-{tag}"),
            env!("CARGO_BIN_EXE_collaboration-msgtransfer"),
            &common(seq_id, 6513),
        ),
        ChildGuard::spawn(
            format!("collaboration-msgpersist-{tag}"),
            env!("CARGO_BIN_EXE_collaboration-msgpersist"),
            &common(persist_id, 6514),
        ),
    ]
}

async fn stop_workers(workers: &mut Vec<ChildGuard>) {
    for worker in workers.drain(..) {
        let mut worker = worker;
        worker.stop();
    }
    tokio::time::sleep(STOP_LEASE_WAIT).await;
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
            "device": {"name": "stream-create-e2e", "platform": "test"}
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

async fn send_raw(
    client: &Client,
    base: &str,
    token: &str,
    room_id: SnowflakeId,
    body: &Value,
) -> (StatusCode, Value) {
    let response = client
        .post(format!("{base}/v1/rooms/{room_id}/messages"))
        .bearer_auth(token)
        .json(body)
        .send()
        .await
        .expect("real message send");
    let status = response.status();
    let value: Value = response.json().await.expect("message send JSON");
    (status, value)
}

async fn db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("connect to real Collaboration PostgreSQL")
}

async fn message_count(pool: &PgPool, room_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
        .bind(room_id)
        .fetch_one(pool)
        .await
        .expect("count real room messages")
}

struct PersistedStream {
    room_seq: i64,
    version: i32,
    content_type: String,
    content: String,
    options: String,
}

async fn wait_for_persisted_stream(
    pool: &PgPool,
    message_id: SnowflakeId,
    workers: &mut [ChildGuard],
) -> PersistedStream {
    let deadline = Instant::now() + PERSIST_TIMEOUT;
    loop {
        for worker in workers.iter_mut() {
            worker.assert_running();
        }
        let row: Option<(i64, i32, String, String, String)> = sqlx::query_as(
            "SELECT room_seq, version, content_type, content, options::text \
             FROM messages WHERE id = $1",
        )
        .bind(message_id)
        .fetch_optional(pool)
        .await
        .expect("read real persisted stream message");
        if let Some((room_seq, version, content_type, content, options)) = row {
            return PersistedStream {
                room_seq,
                version,
                content_type,
                content,
                options,
            };
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for stream message {message_id} persistence");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated real PG/NATS/Redis/Identity and starts real server/worker processes"]
async fn stream_initial_message_is_accepted_persisted_idempotent_and_visible() {
    let shards: u32 = required("SYNCWAVE_MESSAGE_SHARDS")
        .parse()
        .expect("numeric SYNCWAVE_MESSAGE_SHARDS");
    assert!((1..=1024).contains(&shards));
    let client = http_client();
    let pool = db().await;
    let identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let identity_base = identity_base.trim_end_matches('/').to_string();
    let port = free_port();
    let base = format!("http://127.0.0.1:{port}");
    let mut server = ChildGuard::spawn(
        "collaboration-server",
        env!("CARGO_BIN_EXE_collaboration-server"),
        &[
            ("SYNCWAVE_BIND", format!("127.0.0.1:{port}")),
            ("SYNCWAVE_MESSAGE_SHARDS", shards.to_string()),
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "6511".to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    wait_ready(&client, &base, &mut server).await;

    let (_a, a_token) = register_account(&client, &identity_base, "streama").await;
    let (b, b_token) = register_account(&client, &identity_base, "streamb").await;
    let (_c, c_token) = register_account(&client, &identity_base, "streamc").await;
    make_friends(&client, &base, &a_token, &b_token, b).await;
    let room_id = create_direct_room(&client, &base, &a_token, b).await;
    assert_eq!(message_count(&pool, room_id).await, 0);

    let invalid_content_id = unique("stream-invalid-content-");
    let (status, body) = send_raw(
        &client,
        &base,
        &a_token,
        room_id,
        &json!({
            "client_msg_id": invalid_content_id,
            "content_type": "stream",
            "content": "{}"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_content");
    assert_eq!(message_count(&pool, room_id).await, 0);

    let oversized_content = format!(
        "{{\"type\":\"text\",\"content\":\"{}\",\"packets\":[],\"end\":false}}",
        "x".repeat(65_536)
    );
    let (status, body) = send_raw(
        &client,
        &base,
        &a_token,
        room_id,
        &json!({
            "client_msg_id": unique("stream-oversized-"),
            "content_type": "stream",
            "content": oversized_content
        }),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["code"], "payload_too_large");
    assert_eq!(message_count(&pool, room_id).await, 0);

    let invalid_option_id = unique("stream-invalid-option-");
    let (status, body) = send_raw(
        &client,
        &base,
        &a_token,
        room_id,
        &json!({
            "client_msg_id": invalid_option_id,
            "content_type": "stream",
            "content": STREAM_CONTENT,
            "metadata": {"is_online_only": true}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_option");
    assert_eq!(message_count(&pool, room_id).await, 0);

    // A non-member sending a valid stream must fail with the same permission
    // result as an ordinary text message, and leave no message side effect.
    let nonmember_stream = send_raw(
        &client,
        &base,
        &c_token,
        room_id,
        &json!({
            "client_msg_id": unique("stream-nonmember-"),
            "content_type": "stream",
            "content": STREAM_CONTENT
        }),
    )
    .await;
    let nonmember_text = send_raw(
        &client,
        &base,
        &c_token,
        room_id,
        &json!({
            "client_msg_id": unique("stream-nonmember-text-"),
            "content_type": "text/plain",
            "content": "stream permission parity text"
        }),
    )
    .await;
    assert_eq!(nonmember_stream.0, StatusCode::FORBIDDEN);
    assert_eq!(nonmember_stream.1["error"]["code"], "not_room_member");
    assert_eq!(nonmember_text.0, nonmember_stream.0);
    assert_eq!(
        nonmember_text.1["error"]["code"],
        nonmember_stream.1["error"]["code"]
    );
    assert_eq!(message_count(&pool, room_id).await, 0);

    let stream_client = unique("stream-ok-");
    let request = json!({
        "client_msg_id": stream_client.clone(),
        "content_type": "stream",
        "content": STREAM_CONTENT
    });
    let (status, first) = send_raw(&client, &base, &a_token, room_id, &request).await;
    assert_eq!(status, StatusCode::OK, "stream send failed: {first}");
    assert!(
        first.get("room_seq").is_none(),
        "accepted stream message must not carry room_seq"
    );
    let message_id = snowflake(&first["message_id"]);
    let (status, duplicate_accept) = send_raw(&client, &base, &a_token, room_id, &request).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "duplicate stream send: {duplicate_accept}"
    );
    assert_eq!(duplicate_accept["message_id"], first["message_id"]);
    assert_eq!(
        message_count(&pool, room_id).await,
        0,
        "accepted stream must not be reported as persisted before workers run"
    );
    let (status, conflict) = send_raw(
        &client,
        &base,
        &a_token,
        room_id,
        &json!({
            "client_msg_id": stream_client,
            "content_type": "stream",
            "content": "{\"type\":\"text\",\"content\":\"\",\"packets\":[],\"end\":false}"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["error"]["code"], "message_conflict");
    assert_eq!(message_count(&pool, room_id).await, 0);

    let mut workers = spawn_workers(shards, "stream");
    let persisted = wait_for_persisted_stream(&pool, message_id, &mut workers).await;
    assert_eq!(persisted.room_seq, 1);
    assert_eq!(persisted.version, 1);
    assert_eq!(persisted.content_type, "stream");
    assert_eq!(persisted.content, STREAM_CONTENT);
    let options: Value = serde_json::from_str(&persisted.options).expect("persisted options JSON");
    assert_eq!(options["is_history"], true);
    assert_eq!(options["is_persistent"], true);
    assert_eq!(options["is_not_notification"], true);

    let search_tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_search_tasks \
         WHERE message_id = $1 AND message_version = 1 AND operation = 'upsert'",
    )
    .bind(message_id)
    .fetch_one(&pool)
    .await
    .expect("read real stream search task");
    assert_eq!(search_tasks, 1);

    let history = client
        .get(format!("{base}/v1/rooms/{room_id}/messages?limit=10"))
        .bearer_auth(&b_token)
        .send()
        .await
        .expect("real stream history read");
    assert_eq!(history.status(), StatusCode::OK);
    let history: Value = history.json().await.expect("stream history JSON");
    let items = history["items"].as_array().expect("history items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], first["message_id"]);
    assert_eq!(items[0]["room_seq"], 1);
    assert_eq!(items[0]["version"], 1);
    assert_eq!(items[0]["content_type"], "stream");
    assert_eq!(items[0]["content"], STREAM_CONTENT);
    assert!(items[0]["recalled_at"].is_null());

    let (status, duplicate_persisted) = send_raw(&client, &base, &a_token, room_id, &request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(duplicate_persisted["message_id"], first["message_id"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        message_count(&pool, room_id).await,
        1,
        "idempotent retries must not create a second stream message"
    );

    stop_workers(&mut workers).await;
    println!(
        "stream_create_e2e=ok message_id={message_id} room_seq=1 version=1 content_type=stream history_items=1 search_tasks=1 duplicate_accepts=2"
    );
}
