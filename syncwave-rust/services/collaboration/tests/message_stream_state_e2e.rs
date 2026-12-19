//! Real HTTP/PostgreSQL/Redis/Identity coverage for task 8.12 Stream packet
//! state: lazy Redis state creation from a real persisted Stream message,
//! contiguous appends, idempotent retries, conflict/ended/expired errors,
//! concurrent CAS behavior, 64 KiB limits, and state survival across a real
//! Collaboration server restart.
//!
//! Task 8.11 covers real initial Stream send/accept/persist; this state-focused
//! test seeds real persisted Stream rows through the test database role and
//! exercises the production server HTTP routes without a fake worker.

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
                    "{} exited before the stream state test completed: {status}",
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
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "6521".to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    wait_ready(&http_client(), &base, &mut server).await;
    (server, base)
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
            "device": {"name": "stream-state-e2e", "platform": "test"}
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

#[allow(clippy::too_many_arguments)]
async fn seed_message(
    pool: &PgPool,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: &str,
    content_type: &str,
    content: &str,
    created_at: DateTime<Utc>,
) {
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, version, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, decode(repeat('ab', 32), 'hex'), \
                 $6, $7, 1, $8, $8)",
    )
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender_id)
    .bind(client_msg_id)
    .bind(content_type)
    .bind(content)
    .bind(created_at)
    .execute(pool)
    .await
    .expect("seed real persisted message fixture");
}

async fn send_stream_initial(
    client: &Client,
    base: &str,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
) -> SnowflakeId {
    let response = client
        .post(format!("{base}/v1/rooms/{room_id}/messages"))
        .bearer_auth(token)
        .json(&json!({
            "client_msg_id": client_msg_id,
            "content_type": "stream",
            "content": STREAM_CONTENT
        }))
        .send()
        .await
        .expect("real initial Stream send");
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("initial Stream send JSON");
    snowflake(&body["message_id"])
}

async fn append(
    client: &Client,
    base: &str,
    token: &str,
    message_id: SnowflakeId,
    body: &Value,
) -> (StatusCode, Value) {
    let response = client
        .post(format!("{base}/v1/messages/{message_id}/stream/append"))
        .bearer_auth(token)
        .json(body)
        .send()
        .await
        .expect("real stream append");
    let status = response.status();
    let value: Value = response.json().await.expect("stream append JSON");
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
    let (status, body) = append(
        client,
        base,
        token,
        message_id,
        &json!({"start_index": start_index, "packets": packets, "end": end}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "append failed: {body}");
    assert!(body.as_object().expect("append JSON object").is_empty());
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

fn deadline(value: &Value) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(value["deadline_at"].as_str().expect("deadline_at string"))
        .expect("deadline_at RFC3339")
        .with_timezone(&Utc)
}

#[allow(clippy::too_many_arguments)]
fn assert_stream_view(
    value: &Value,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
    room_seq: i64,
    start_index: u64,
    next_index: u64,
    packets: &[&str],
    end_received: bool,
) {
    assert_eq!(value["message_id"], message_id.to_string());
    assert_eq!(value["room_id"], room_id.to_string());
    assert_eq!(value["sender_id"], sender_id.to_string());
    assert_eq!(value["client_msg_id"], client_msg_id);
    assert_eq!(value["room_seq"], room_seq);
    assert_eq!(value["start_index"], start_index);
    assert_eq!(value["next_index"], next_index);
    assert_eq!(
        value["packets"],
        json!(packets),
        "packets must be the requested committed slice"
    );
    assert_eq!(value["end_received"], end_received);
    assert_eq!(value["completed"], false);
    assert!(
        value.get("message_version").is_none(),
        "uncompleted stream must not claim a terminal message version"
    );
    assert!(
        value.get("change_cursor").is_none(),
        "uncompleted stream must not claim a terminal change cursor"
    );
    assert!(value["room_acl_version"].as_i64().unwrap_or(0) > 0);
    assert!(value["deadline_at"].is_string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated real PG/NATS/Redis/Identity and starts a real server process"]
async fn stream_packets_are_contiguous_idempotent_concurrent_and_restart_safe() {
    let shards: u32 = required("SYNCWAVE_MESSAGE_SHARDS")
        .parse()
        .expect("numeric SYNCWAVE_MESSAGE_SHARDS");
    assert!((1..=1024).contains(&shards));
    let client = http_client();
    let pool = db().await;
    let identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let identity_base = identity_base.trim_end_matches('/').to_string();
    let (mut server, base) = start_server(shards).await;

    let (a, a_token) = register_account(&client, &identity_base, "statesa").await;
    let (b, b_token) = register_account(&client, &identity_base, "statesb").await;
    let (_c, c_token) = register_account(&client, &identity_base, "statesc").await;
    make_friends(&client, &base, &a_token, &b_token, b).await;
    let room_id = create_direct_room(&client, &base, &a_token, b).await;

    // A real HTTP-accepted initial Stream message stays pending until the
    // production message workers persist it; stream state must not invent a
    // room_seq or persist a fake in-flight state for that pending message.
    let pending_id =
        send_stream_initial(&client, &base, &a_token, room_id, &unique("state-pending-")).await;
    let (status, body) = read(&client, &base, &a_token, pending_id, "").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "message_pending_persistence");
    let (status, body) = append(
        &client,
        &base,
        &a_token,
        pending_id,
        &json!({"start_index": 0, "packets": ["x"], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "message_pending_persistence");

    let generator = IdGenerator::new(IdNamespace::Test, 7501).expect("test id generator");
    let stream_one = generator.next().expect("stream one id");
    let stream_expired = generator.next().expect("stream expired id");
    let text_message = generator.next().expect("text message id");
    let client_one = unique("state-one-");
    let client_expired = unique("state-expired-");
    let now = Utc::now();
    seed_message(
        &pool,
        stream_one,
        room_id,
        1,
        a,
        &client_one,
        "stream",
        STREAM_CONTENT,
        now - ChronoDuration::seconds(5),
    )
    .await;
    seed_message(
        &pool,
        stream_expired,
        room_id,
        2,
        a,
        &client_expired,
        "stream",
        STREAM_CONTENT,
        now - ChronoDuration::minutes(11),
    )
    .await;
    seed_message(
        &pool,
        text_message,
        room_id,
        3,
        a,
        &unique("state-text-"),
        "text/plain",
        "ordinary message",
        now,
    )
    .await;

    let (status, initial) = read(&client, &base, &a_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK, "initial stream read: {initial}");
    assert_stream_view(
        &initial,
        stream_one,
        room_id,
        a,
        &client_one,
        1,
        0,
        0,
        &[],
        false,
    );
    let initial_deadline = deadline(&initial);

    let (status, reader_view) = read(&client, &base, &b_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_stream_view(
        &reader_view,
        stream_one,
        room_id,
        a,
        &client_one,
        1,
        0,
        0,
        &[],
        false,
    );
    let (status, body) = read(&client, &base, &c_token, stream_one, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");
    let (status, body) = append(
        &client,
        &base,
        &b_token,
        stream_one,
        &json!({"start_index": 0, "packets": ["x"], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "stream_forbidden");
    let (status, body) = append(
        &client,
        &base,
        &c_token,
        stream_one,
        &json!({"start_index": 0, "packets": ["x"], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");
    let (status, body) = read(&client, &base, &a_token, stream_one, "?unexpected=1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let response = client
        .get(format!("{base}/v1/messages/{stream_one}/stream"))
        .send()
        .await
        .expect("unauthenticated stream read");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let (status, body) = read(&client, &base, &a_token, stream_one, "?limit=0").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = read(&client, &base, &a_token, stream_one, "?limit=257").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = read(&client, &base, &a_token, stream_one, "?start_index=1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = read(&client, &base, &a_token, stream_one, "?bogus=1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let (status, body) = append(
        &client,
        &base,
        &a_token,
        stream_one,
        &json!({"start_index": 0, "packets": ["x"]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = append(
        &client,
        &base,
        &a_token,
        stream_one,
        &json!({"start_index": 0, "packets": ["x"], "end": false, "bogus": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = append(
        &client,
        &base,
        &a_token,
        stream_one,
        &json!({"start_index": 0, "packets": [], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = append(
        &client,
        &base,
        &a_token,
        stream_one,
        &json!({"start_index": 1, "packets": ["x"], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "stream_position_conflict");

    append_ok(&client, &base, &a_token, stream_one, 0, &["Hel"], false).await;
    let (status, after_append) = read(&client, &base, &a_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_stream_view(
        &after_append,
        stream_one,
        room_id,
        a,
        &client_one,
        1,
        0,
        1,
        &["Hel"],
        false,
    );
    assert!(deadline(&after_append) > initial_deadline);
    append_ok(&client, &base, &a_token, stream_one, 0, &["Hel"], false).await;
    let (status, duplicate) = read(&client, &base, &a_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(duplicate["next_index"], 1);
    assert_eq!(duplicate["deadline_at"], after_append["deadline_at"]);
    let (status, body) = append(
        &client,
        &base,
        &a_token,
        stream_one,
        &json!({"start_index": 0, "packets": ["Other"], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "stream_position_conflict");

    let client_left = client.clone();
    let client_right = client.clone();
    let append_b1 = json!({"start_index": 1, "packets": ["B1"], "end": false});
    let append_b2 = json!({"start_index": 1, "packets": ["B2"], "end": false});
    let (left, right) = tokio::join!(
        append(&client_left, &base, &a_token, stream_one, &append_b1,),
        append(&client_right, &base, &a_token, stream_one, &append_b2,)
    );
    let mut statuses = [left.0, right.0];
    statuses.sort_by_key(|status| status.as_u16());
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    let concurrent_error = if left.0 == StatusCode::CONFLICT {
        &left.1
    } else {
        &right.1
    };
    assert_eq!(
        concurrent_error["error"]["code"],
        "stream_position_conflict"
    );
    let (status, after_concurrent) = read(&client, &base, &a_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after_concurrent["next_index"], 2);
    assert_eq!(after_concurrent["packets"][0], "Hel");
    assert!(after_concurrent["packets"][1] == "B1" || after_concurrent["packets"][1] == "B2");
    let winner = after_concurrent["packets"][1]
        .as_str()
        .expect("winner packet string")
        .to_string();

    let (status, body) = read(
        &client,
        &base,
        &a_token,
        stream_one,
        "?start_index=1&limit=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["packets"], json!([winner]));
    assert_eq!(body["next_index"], 2);
    let (status, body) = read(&client, &base, &a_token, stream_one, "?start_index=2").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["packets"], json!([]));

    let too_many = vec!["x"; 257];
    let (status, body) = append(
        &client,
        &base,
        &a_token,
        stream_one,
        &json!({"start_index": 2, "packets": too_many, "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["code"], "payload_too_large");
    let (status, body) = append(
        &client,
        &base,
        &a_token,
        stream_one,
        &json!({"start_index": 2, "packets": ["x".repeat(65_537)], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["code"], "payload_too_large");
    let (status, body) = append(
        &client,
        &base,
        &a_token,
        stream_one,
        &json!({"start_index": 2, "packets": ["x".repeat(65_500)], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["code"], "payload_too_large");
    let (status, unchanged) = read(&client, &base, &a_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unchanged["next_index"], 2);

    server.stop();
    let (restarted, base2) = start_server(shards).await;
    server = restarted;
    let (status, restored) = read(&client, &base2, &a_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_stream_view(
        &restored,
        stream_one,
        room_id,
        a,
        &client_one,
        1,
        0,
        2,
        &["Hel", &winner],
        false,
    );
    append_ok(&client, &base2, &a_token, stream_one, 2, &["!"], false).await;
    let client_left = client.clone();
    let client_right = client.clone();
    let append_same = json!({"start_index": 3, "packets": ["same"], "end": false});
    let (duplicate_left, duplicate_right) = tokio::join!(
        append(&client_left, &base2, &a_token, stream_one, &append_same,),
        append(&client_right, &base2, &a_token, stream_one, &append_same,)
    );
    assert_eq!(duplicate_left.0, StatusCode::OK);
    assert_eq!(duplicate_right.0, StatusCode::OK);
    let (status, after_duplicate) = read(&client, &base2, &a_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after_duplicate["next_index"], 4);
    assert_eq!(after_duplicate["packets"].as_array().unwrap().len(), 4);
    append_ok(&client, &base2, &a_token, stream_one, 4, &["tail"], true).await;
    let (status, ended) = read(&client, &base2, &a_token, stream_one, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ended["next_index"], 5);
    assert_eq!(ended["end_received"], true);
    assert_eq!(ended["completed"], false);
    let (status, body) = append(
        &client,
        &base2,
        &a_token,
        stream_one,
        &json!({"start_index": 5, "packets": ["after"], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "stream_ended");

    let (status, expired_view) = read(&client, &base2, &a_token, stream_expired, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(expired_view["end_received"], true);
    assert_eq!(expired_view["completed"], false);
    assert_eq!(expired_view["next_index"], 0);
    let (status, body) = append(
        &client,
        &base2,
        &a_token,
        stream_expired,
        &json!({"start_index": 0, "packets": ["late"], "end": false}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "stream_expired");

    let (status, body) = read(&client, &base2, &a_token, text_message, "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "message_not_found");
    let missing = generator.next().expect("missing stream id");
    let (status, body) = read(&client, &base2, &a_token, missing, "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "message_not_found");

    server.stop();
    println!(
        "stream_state_e2e=ok message_id={stream_one} fixture=seeded_real_pg next_index=5 end_received=true restarted=true concurrent=ok conflict_code=stream_position_conflict ended_code=stream_ended expired_code=stream_expired"
    );
}
