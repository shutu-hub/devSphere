//! Real process-level coverage for task 8.4 send status:
//! accepted -> persisted -> terminal failure, with the actual Collaboration
//! HTTP server and current message worker binaries against real PostgreSQL,
//! Redis, NATS JetStream and Identity.
//!
//! Run only in an isolated stack with no other message workers. The test
//! starts the server and workers itself and stops them before teardown.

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
const OWNER_TTL_MS: u64 = 2_000;
const OWNER_HEARTBEAT_MS: u64 = 500;
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const STATE_TIMEOUT: Duration = Duration::from_secs(45);
const STOP_LEASE_WAIT: Duration = Duration::from_millis(OWNER_TTL_MS + 1_000);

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

fn next_test_id(instance_id: u16) -> SnowflakeId {
    IdGenerator::new(IdNamespace::Test, instance_id)
        .expect("explicit test id generator")
        .next()
        .expect("test snowflake id")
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
                    "{} exited before the status test completed: {status}",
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
    let seq_id = unique("status-seq-");
    let persist_id = unique("status-persist-");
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
            &common(seq_id, 6503),
        ),
        ChildGuard::spawn(
            format!("collaboration-msgpersist-{tag}"),
            env!("CARGO_BIN_EXE_collaboration-msgpersist"),
            &common(persist_id, 6504),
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
            "device": {"name": "status-e2e", "platform": "test"}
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

async fn send_message(
    client: &Client,
    base: &str,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
    content: &str,
) -> SnowflakeId {
    let response = client
        .post(format!("{base}/v1/rooms/{room_id}/messages"))
        .bearer_auth(token)
        .json(&json!({
            "client_msg_id": client_msg_id,
            "content_type": "text/plain",
            "content": content
        }))
        .send()
        .await
        .expect("real message send");
    let status = response.status();
    let body: Value = response.json().await.expect("send JSON");
    assert_eq!(status, StatusCode::OK, "send failed: {body}");
    assert!(
        body.get("room_seq").is_none(),
        "accepted must not include room_seq"
    );
    snowflake(&body["message_id"])
}

async fn query_status(
    client: &Client,
    base: &str,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
) -> Value {
    let response = client
        .get(format!(
            "{base}/v1/messages/send-status?room_id={room_id}&client_msg_id={client_msg_id}"
        ))
        .bearer_auth(token)
        .send()
        .await
        .expect("real send-status request");
    let status = response.status();
    let body: Value = response.json().await.expect("send-status JSON");
    assert_eq!(status, StatusCode::OK, "send-status failed: {body}");
    body
}

async fn wait_for_state(
    client: &Client,
    base: &str,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
    expected: &str,
    workers: &mut [ChildGuard],
) -> Value {
    let deadline = Instant::now() + STATE_TIMEOUT;
    loop {
        for worker in workers.iter_mut() {
            worker.assert_running();
        }
        let value = query_status(client, base, token, room_id, client_msg_id).await;
        if value["state"] == expected {
            return value;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for state {expected}, last status={value}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("connect to real Collaboration PostgreSQL")
}

async fn room_sequence(room_id: SnowflakeId) -> i64 {
    let client = redis::Client::open(required("SYNCWAVE_MESSAGE_REDIS_URL").as_str())
        .expect("real Redis client");
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .expect("real Redis connection");
    let key = syncwave_collaboration::message_store::MessageStore::sequence_key(room_id);
    let raw: Option<String> = redis::cmd("GET")
        .arg(key)
        .query_async(&mut connection)
        .await
        .expect("read room sequence");
    raw.expect("room sequence exists after persistence")
        .parse()
        .expect("numeric room sequence")
}

fn assert_status_contract(value: &Value) {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("status object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "client_msg_id",
            "failure_code",
            "message_id",
            "message_version",
            "room_id",
            "room_seq",
            "server_time",
            "state",
        ]
    );
    DateTime::parse_from_rfc3339(value["server_time"].as_str().expect("status server_time"))
        .expect("status server_time RFC3339");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated real PG/NATS/Redis/Identity and starts real server/worker processes"]
async fn send_status_tracks_accepted_persisted_and_failed_through_real_workers() {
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
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "6501".to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    wait_ready(&client, &base, &mut server).await;

    let (_a, a_token) = register_account(&client, &identity_base, "statusa").await;
    let (b, b_token) = register_account(&client, &identity_base, "statusb").await;
    make_friends(&client, &base, &a_token, &b_token, b).await;
    let room_id = create_direct_room(&client, &base, &a_token, b).await;

    let server_before = Utc::now();
    let server_time = client
        .get(format!("{base}/v1/messages/server-time"))
        .bearer_auth(&a_token)
        .send()
        .await
        .expect("server-time request");
    assert_eq!(server_time.status(), StatusCode::OK);
    let server_time: Value = server_time.json().await.expect("server-time JSON");
    let server_after = Utc::now();
    let parsed = DateTime::parse_from_rfc3339(
        server_time["server_time"]
            .as_str()
            .expect("server_time string"),
    )
    .expect("server_time RFC3339")
    .with_timezone(&Utc);
    assert!(parsed >= server_before - ChronoDuration::seconds(1));
    assert!(parsed <= server_after + ChronoDuration::seconds(1));
    assert_eq!(
        server_time["server_time_ms"].as_i64(),
        Some(parsed.timestamp_millis())
    );

    let missing_client = unique("status-missing-");
    let missing = query_status(&client, &base, &a_token, room_id, &missing_client).await;
    assert_status_contract(&missing);
    assert_eq!(missing["state"], "not_found");
    assert!(missing["message_id"].is_null());
    let response = client
        .get(format!(
            "{base}/v1/messages/send-status?room_id={room_id}&client_msg_id={missing_client}"
        ))
        .send()
        .await
        .expect("unauthenticated status request");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // Accepted state from a real send without message workers running.
    let accepted_client = unique("status-accepted-");
    let accepted_message = send_message(
        &client,
        &base,
        &a_token,
        room_id,
        &accepted_client,
        "status accepted message",
    )
    .await;
    let accepted = query_status(&client, &base, &a_token, room_id, &accepted_client).await;
    assert_status_contract(&accepted);
    assert_eq!(accepted["state"], "accepted");
    assert_eq!(accepted["message_id"], accepted_message.to_string());
    assert!(accepted["room_seq"].is_null());
    assert!(accepted["message_version"].is_null());
    assert!(accepted["failure_code"].is_null());
    let other = query_status(&client, &base, &b_token, room_id, &accepted_client).await;
    assert_eq!(other["state"], "not_found");
    assert!(other["message_id"].is_null());

    // Persisted state after the actual transfer + persist worker processes.
    let mut workers = spawn_workers(shards, "persist");
    let persisted = wait_for_state(
        &client,
        &base,
        &a_token,
        room_id,
        &accepted_client,
        "persisted",
        &mut workers,
    )
    .await;
    assert_status_contract(&persisted);
    assert_eq!(persisted["message_id"], accepted_message.to_string());
    assert_eq!(persisted["room_seq"], 1);
    assert_eq!(persisted["message_version"], 1);
    assert!(persisted["failure_code"].is_null());
    tokio::time::sleep(Duration::from_millis(500)).await;
    stop_workers(&mut workers).await;

    // Terminal failure: stop workers, accept one more message, then create a
    // real room_seq conflict that the persistence worker must dead-letter.
    let failure_client = unique("status-failed-");
    let failure_message = send_message(
        &client,
        &base,
        &a_token,
        room_id,
        &failure_client,
        "status terminal failure message",
    )
    .await;
    let before_failure = query_status(&client, &base, &a_token, room_id, &failure_client).await;
    assert_eq!(before_failure["state"], "accepted");
    let current_seq = room_sequence(room_id).await;
    let conflict_seq = current_seq + 1;
    let conflict_message = next_test_id(7501);
    let conflict_client = unique("status-conflict-");
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, options, at_all) \
         VALUES ($1, $2, $3, $4, $5, decode(repeat('cd', 32), 'hex'), \
                 'text/plain', 'status room_seq conflict fixture', \
                 '{\"is_unread_count\": true}'::jsonb, false)",
    )
    .bind(conflict_message)
    .bind(room_id)
    .bind(conflict_seq)
    .bind(b)
    .bind(&conflict_client)
    .execute(&pool)
    .await
    .expect("seed real room_seq conflict fixture");

    let mut workers = spawn_workers(shards, "failure");
    let failed = wait_for_state(
        &client,
        &base,
        &a_token,
        room_id,
        &failure_client,
        "failed",
        &mut workers,
    )
    .await;
    assert_status_contract(&failed);
    assert_eq!(failed["message_id"], failure_message.to_string());
    assert!(failed["room_seq"].is_null());
    assert!(failed["message_version"].is_null());
    assert_eq!(failed["failure_code"], "room_seq_conflict");
    let still_persisted = query_status(&client, &base, &a_token, room_id, &accepted_client).await;
    assert_eq!(still_persisted["state"], "persisted");
    assert_eq!(still_persisted["room_seq"], 1);

    stop_workers(&mut workers).await;
    println!(
        "send_status_e2e=ok accepted_message={accepted_message} persisted_seq=1 failed_message={failure_message} failure_code=room_seq_conflict"
    );
}
