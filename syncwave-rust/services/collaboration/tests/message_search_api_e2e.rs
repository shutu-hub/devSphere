//! Task 8.9 real HTTP/PostgreSQL/Identity search API coverage.
//!
//! The test starts the production Collaboration server and search worker,
//! registers real Identity users, seeds persisted messages plus durable search
//! tasks through the runtime PostgreSQL role, and exercises the public
//! `POST /v1/messages/search` route. It does not mock PostgreSQL/Identity or
//! replace the search projection with an in-memory query.

use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, TimeZone, Utc};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    collections::HashSet,
    env,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};

const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const PROJECTION_TIMEOUT: Duration = Duration::from_secs(45);
const SEARCHABLE_TYPES: [&str; 8] = [
    "text/plain",
    "image",
    "voice",
    "video",
    "file",
    "sticker",
    "custom",
    "stream",
];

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
                    "{} exited before the search API test completed: {status}",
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
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "6526".to_string()),
            ("RUST_LOG", "info".to_string()),
        ],
    );
    wait_ready(&http_client(), &base, &mut server).await;
    (server, base)
}

fn start_search_worker() -> ChildGuard {
    ChildGuard::spawn(
        "collaboration-search-worker",
        env!("CARGO_BIN_EXE_collaboration-search-worker"),
        &[
            ("SYNCWAVE_SEARCH_POLL_MS", "25".to_string()),
            ("SYNCWAVE_SEARCH_RETRY_BASE_MS", "100".to_string()),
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
            "device": {"name": "message-search-api-e2e", "platform": "test"}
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

async fn runtime_pool() -> PgPool {
    PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("connect to real Collaboration runtime PostgreSQL")
}

async fn migrator_pool() -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required(
            "SYNCWAVE_TEST_COLLABORATION_MIGRATE_POSTGRES_URL",
        ))
        .await
        .expect("connect to real Collaboration migrator PostgreSQL")
}

async fn seed_room(
    pool: &PgPool,
    room_id: SnowflakeId,
    name: &str,
    created_by: SnowflakeId,
    last_seq: i64,
    status: &str,
) {
    sqlx::query(
        "INSERT INTO rooms (id, type, name, created_by, last_seq, status) \
         VALUES ($1, 'group', $2, $3, $4, $5)",
    )
    .bind(room_id)
    .bind(name)
    .bind(created_by)
    .bind(last_seq)
    .bind(status)
    .execute(pool)
    .await
    .expect("seed real room");
}

#[allow(clippy::too_many_arguments)]
async fn seed_member(
    pool: &PgPool,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
    role: &str,
    join_seq: i64,
    min_seq: i64,
    last_read_seq: i64,
    left: bool,
) {
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, min_seq, \
          joined_at, left_at) \
         VALUES ($1, $2, 1, $3, $4, $5, $6, now() - interval '2 hours', \
                 CASE WHEN $7 THEN now() - interval '1 hour' ELSE NULL END)",
    )
    .bind(room_id)
    .bind(user_id)
    .bind(role)
    .bind(join_seq)
    .bind(last_read_seq)
    .bind(min_seq)
    .bind(left)
    .execute(pool)
    .await
    .expect("seed real room membership");
}

#[allow(clippy::too_many_arguments)]
async fn seed_message(
    pool: &PgPool,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    content_type: &str,
    content: &str,
    created_at: DateTime<Utc>,
) {
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, version, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, decode(repeat('ab', 32), 'hex'), $6, $7, 1, $8, $8)",
    )
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender_id)
    .bind(unique("s9-"))
    .bind(content_type)
    .bind(content)
    .bind(created_at)
    .execute(pool)
    .await
    .expect("seed real persisted message");
}

async fn insert_search_task(pool: &PgPool, message_id: SnowflakeId) {
    sqlx::query(
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES ($1, 1, 'upsert')",
    )
    .bind(message_id)
    .execute(pool)
    .await
    .expect("insert durable search task");
}

async fn projection_counts(pool: &PgPool, room_ids: &[SnowflakeId]) -> (i64, i64) {
    let docs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_search_documents WHERE room_id = ANY($1::bigint[])",
    )
    .bind(room_ids)
    .fetch_one(pool)
    .await
    .expect("count real search documents");
    let tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_search_tasks t \
         JOIN messages m ON m.id = t.message_id WHERE m.room_id = ANY($1::bigint[])",
    )
    .bind(room_ids)
    .fetch_one(pool)
    .await
    .expect("count pending real search tasks");
    (docs, tasks)
}

async fn wait_projection(
    pool: &PgPool,
    worker: &mut ChildGuard,
    room_ids: &[SnowflakeId],
    expected_docs: i64,
) {
    let deadline = Instant::now() + PROJECTION_TIMEOUT;
    loop {
        worker.assert_running();
        let (docs, tasks) = projection_counts(pool, room_ids).await;
        if docs == expected_docs && tasks == 0 {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "search projection did not converge: docs={docs} expected_docs={expected_docs} pending_tasks={tasks}"
            );
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn search_request(
    client: &Client,
    base: &str,
    token: Option<&str>,
    body: &Value,
) -> (StatusCode, Value) {
    let mut request = client.post(format!("{base}/v1/messages/search")).json(body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.expect("real message search request");
    let status = response.status();
    let value = response.json::<Value>().await.unwrap_or(Value::Null);
    (status, value)
}

async fn search_ok(client: &Client, base: &str, token: &str, body: &Value) -> Value {
    let (status, value) = search_request(client, base, Some(token), body).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "search failed for body={body}: {value}"
    );
    value
}

fn message_ids(body: &Value) -> Vec<SnowflakeId> {
    body["messages"]
        .as_array()
        .unwrap_or_else(|| panic!("messages array missing: {body}"))
        .iter()
        .map(|message| snowflake(&message["id"]))
        .collect()
}

fn id_set(ids: &[SnowflakeId]) -> HashSet<SnowflakeId> {
    ids.iter().copied().collect()
}

async fn assert_bad_request(
    client: &Client,
    base: &str,
    token: &str,
    body: Value,
    expected_code: &str,
) {
    let (status, response) = search_request(client, base, Some(token), &body).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "expected 400 for body={body}: {response}"
    );
    assert_eq!(
        response["error"]["code"].as_str(),
        Some(expected_code),
        "unexpected error code for body={body}: {response}"
    );
}

fn expected_page_ids(
    entries: &[(SnowflakeId, DateTime<Utc>)],
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> Vec<SnowflakeId> {
    let mut filtered: Vec<(SnowflakeId, DateTime<Utc>)> = entries
        .iter()
        .filter(|(_, created_at)| {
            from.is_none_or(|from| *created_at >= from) && to.is_none_or(|to| *created_at < to)
        })
        .cloned()
        .collect();
    filtered.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| right.0.cmp(&left.0)));
    filtered.into_iter().map(|(id, _)| id).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated real PostgreSQL/Redis/NATS/Identity and starts real server/worker processes"]
async fn search_api_enforces_scope_types_pagination_and_index_delay() {
    let client = http_client();
    let runtime = runtime_pool().await;
    let migrator = migrator_pool().await;
    let identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL")
        .trim_end_matches('/')
        .to_string();
    let shards: u32 = required("SYNCWAVE_MESSAGE_SHARDS")
        .parse()
        .expect("numeric SYNCWAVE_MESSAGE_SHARDS");

    let (alice, alice_token) = register_account(&client, &identity_base, "searchap").await;
    let (bob, bob_token) = register_account(&client, &identity_base, "searchbp").await;
    let (carol, carol_token) = register_account(&client, &identity_base, "searchcp").await;
    let (dave, dave_token) = register_account(&client, &identity_base, "searchdp").await;

    let generator = IdGenerator::new(IdNamespace::Test, 7505).expect("test id generator");
    let next_id = || generator.next().expect("generate fixture snowflake");

    let room_main = next_id();
    let room_second = next_id();
    let room_carol = next_id();
    let room_disbanded = next_id();
    let main_ids: Vec<SnowflakeId> = (0..5).map(|_| next_id()).collect();
    let text_id = next_id();
    let file_types = ["image", "voice", "video", "file", "sticker"];
    let file_fixtures: Vec<(&str, SnowflakeId, SnowflakeId)> = file_types
        .iter()
        .map(|content_type| (*content_type, next_id(), next_id()))
        .collect();
    let custom_id = next_id();
    let stream_final_id = next_id();
    let open_stream_id = next_id();
    let ghost_id = next_id();
    let page_ids: Vec<SnowflakeId> = (0..5).map(|_| next_id()).collect();
    let carol_message_id = next_id();
    let disbanded_message_id = next_id();
    let late_message_id = next_id();
    let all_rooms = [room_main, room_second, room_carol, room_disbanded];

    let base = Utc
        .with_ymd_and_hms(2026, 12, 2, 0, 0, 0)
        .single()
        .expect("UTC timestamp");
    let early_base = base - ChronoDuration::days(1);

    seed_room(&runtime, room_main, "Search API main", alice, 5, "active").await;
    seed_room(
        &runtime,
        room_second,
        "Search API types",
        alice,
        15,
        "active",
    )
    .await;
    seed_room(&runtime, room_carol, "Search API Carol", carol, 1, "active").await;
    seed_room(
        &runtime,
        room_disbanded,
        "Search API disbanded",
        alice,
        1,
        "disbanded",
    )
    .await;

    seed_member(&runtime, room_main, alice, "owner", 0, 0, 5, false).await;
    seed_member(&runtime, room_main, bob, "member", 3, 0, 5, false).await;
    seed_member(&runtime, room_main, dave, "member", 0, 0, 0, true).await;
    seed_member(&runtime, room_second, alice, "owner", 0, 0, 16, false).await;
    seed_member(&runtime, room_carol, carol, "owner", 0, 0, 1, false).await;
    seed_member(&runtime, room_disbanded, alice, "owner", 0, 0, 1, false).await;

    for (index, message_id) in main_ids.iter().enumerate() {
        let room_seq = index as i64 + 1;
        let sender = if room_seq == 4 { bob } else { alice };
        let content = format!("roommain {:?}", room_seq);
        let created_at = early_base + ChronoDuration::seconds(room_seq);
        seed_message(
            &runtime,
            *message_id,
            room_main,
            room_seq,
            sender,
            "text/plain",
            &content,
            created_at,
        )
        .await;
        insert_search_task(&runtime, *message_id).await;
    }

    let text_content = "Casefold Straße ΣΟΦΙΑ roomsecond Alpha Hello 世界";
    seed_message(
        &runtime,
        text_id,
        room_second,
        1,
        alice,
        "text/plain",
        text_content,
        early_base + ChronoDuration::seconds(60),
    )
    .await;
    insert_search_task(&runtime, text_id).await;
    for (index, (content_type, file_id, message_id)) in file_fixtures.iter().enumerate() {
        let room_seq = index as i64 + 2;
        let content = format!("{{\"file_id\":\"{file_id}\"}}");
        seed_message(
            &runtime,
            *message_id,
            room_second,
            room_seq,
            alice,
            content_type,
            &content,
            early_base + ChronoDuration::seconds(room_seq * 60),
        )
        .await;
        insert_search_task(&runtime, *message_id).await;
    }
    let custom_content =
        r#"{"title":"roomsecond alpha custom","meta":{"label":"needle"},"count":7}"#;
    seed_message(
        &runtime,
        custom_id,
        room_second,
        7,
        alice,
        "custom",
        custom_content,
        early_base + ChronoDuration::seconds(7 * 60),
    )
    .await;
    insert_search_task(&runtime, custom_id).await;
    let stream_final_content = r#"{"type":"markdown","content":"roomsecond alpha stream","packets":["roomsecond ","alpha ","stream"],"end":true}"#;
    seed_message(
        &runtime,
        stream_final_id,
        room_second,
        8,
        alice,
        "stream",
        stream_final_content,
        early_base + ChronoDuration::seconds(8 * 60),
    )
    .await;
    insert_search_task(&runtime, stream_final_id).await;
    let open_stream_content = r#"{"type":"RoomSecondOpen","content":"","packets":[],"end":false}"#;
    seed_message(
        &runtime,
        open_stream_id,
        room_second,
        9,
        alice,
        "stream",
        open_stream_content,
        early_base + ChronoDuration::seconds(9 * 60),
    )
    .await;
    insert_search_task(&runtime, open_stream_id).await;
    seed_message(
        &runtime,
        ghost_id,
        room_second,
        10,
        alice,
        "text/plain",
        "ghost recall phrase",
        early_base + ChronoDuration::seconds(10 * 60),
    )
    .await;
    insert_search_task(&runtime, ghost_id).await;

    let page_times = [
        base,
        base + ChronoDuration::seconds(1),
        base + ChronoDuration::seconds(2),
        base + ChronoDuration::seconds(2),
        base + ChronoDuration::seconds(3),
    ];
    let page_entries: Vec<(SnowflakeId, DateTime<Utc>)> =
        page_ids.iter().copied().zip(page_times).collect();
    for (index, message_id) in page_ids.iter().enumerate() {
        let page_number = index + 1;
        let content = format!("page {page_number}");
        seed_message(
            &runtime,
            *message_id,
            room_second,
            (index as i64) + 11,
            alice,
            "text/plain",
            &content,
            page_times[index],
        )
        .await;
        insert_search_task(&runtime, *message_id).await;
    }

    seed_message(
        &runtime,
        carol_message_id,
        room_carol,
        1,
        carol,
        "text/plain",
        "roommain secret carol",
        early_base,
    )
    .await;
    insert_search_task(&runtime, carol_message_id).await;
    seed_message(
        &runtime,
        disbanded_message_id,
        room_disbanded,
        1,
        alice,
        "text/plain",
        "roommain disbanded",
        early_base,
    )
    .await;
    insert_search_task(&runtime, disbanded_message_id).await;

    let (mut server, base_url) = start_server(shards).await;
    let mut search_worker = start_search_worker();
    wait_projection(&runtime, &mut search_worker, &all_rooms, 21).await;

    let open_doc: i64 =
        sqlx::query_scalar("SELECT count(*) FROM message_search_documents WHERE message_id = $1")
            .bind(open_stream_id)
            .fetch_one(&runtime)
            .await
            .expect("check open stream projection absence");
    assert_eq!(open_doc, 0, "unfinished stream must not be projected");
    let ghost_doc: i64 =
        sqlx::query_scalar("SELECT count(*) FROM message_search_documents WHERE message_id = $1")
            .bind(ghost_id)
            .fetch_one(&runtime)
            .await
            .expect("check ghost projection presence");
    assert_eq!(ghost_doc, 1, "active ghost fixture must be projected");

    // Authentication and scope: room membership, join boundary, left and
    // disbanded memberships do not leak into results.
    let (status, unauthorized) =
        search_request(&client, &base_url, None, &json!({"query":"roommain"})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        unauthorized["error"]["code"].as_str(),
        Some("unauthorized"),
        "unexpected unauthenticated response: {unauthorized}"
    );
    let alice_main = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roommain"}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&alice_main)),
        id_set(&main_ids),
        "Alice must see all five current room_main messages"
    );
    let bob_main = search_ok(&client, &base_url, &bob_token, &json!({"query":"roommain"})).await;
    assert_eq!(
        id_set(&message_ids(&bob_main)),
        id_set(&main_ids[3..5]),
        "Bob joined at seq 3 and sees only seq 4/5"
    );
    let dave_main = search_ok(
        &client,
        &base_url,
        &dave_token,
        &json!({"query":"roommain"}),
    )
    .await;
    assert!(
        message_ids(&dave_main).is_empty(),
        "left member must see no results"
    );
    let carol_main = search_ok(
        &client,
        &base_url,
        &carol_token,
        &json!({"query":"roommain"}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&carol_main)),
        id_set(&[carol_message_id]),
        "Carol's private room result must not leak into Alice's scope"
    );

    let main_only = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roommain","room_ids":[room_main]}),
    )
    .await;
    assert_eq!(id_set(&message_ids(&main_only)), id_set(&main_ids));
    let main_and_private = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roommain","room_ids":[room_main, room_carol]}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&main_and_private)),
        id_set(&main_ids),
        "unreadable room IDs must not leak rows"
    );
    let private_only = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roommain","room_ids":[room_carol]}),
    )
    .await;
    assert!(
        message_ids(&private_only).is_empty(),
        "unauthorized room filter must return no rows"
    );
    let disbanded_only = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roommain","room_ids":[room_disbanded]}),
    )
    .await;
    assert!(
        message_ids(&disbanded_only).is_empty(),
        "disbanded room must not appear through a stale active membership"
    );

    // Mixed content types and case-fold search over the durable projection.
    let roomsecond = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roomsecond"}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&roomsecond)),
        id_set(&[text_id, custom_id, stream_final_id]),
        "text, custom JSON strings and terminal stream must be searchable"
    );
    let text_only = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roomsecond","content_types":["text/plain"]}),
    )
    .await;
    assert_eq!(id_set(&message_ids(&text_only)), id_set(&[text_id]));
    let custom_only = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roomsecond","content_types":["custom"]}),
    )
    .await;
    assert_eq!(id_set(&message_ids(&custom_only)), id_set(&[custom_id]));
    let stream_only = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roomsecond","content_types":["stream"]}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&stream_only)),
        id_set(&[stream_final_id])
    );
    let all_types: Vec<String> = SEARCHABLE_TYPES
        .iter()
        .map(|content_type| (*content_type).to_string())
        .collect();
    let all_types_result = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roomsecond","content_types":all_types}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&all_types_result)),
        id_set(&[text_id, custom_id, stream_final_id])
    );

    let casefold = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"STRASSE ΣΟΦΙΑ"}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&casefold)),
        id_set(&[text_id]),
        "Unicode lower/full-fold matching must match Sharp S and Greek case"
    );
    let chinese = search_ok(&client, &base_url, &alice_token, &json!({"query":"世界"})).await;
    assert_eq!(id_set(&message_ids(&chinese)), id_set(&[text_id]));
    let json_value = search_ok(&client, &base_url, &alice_token, &json!({"query":"needle"})).await;
    assert_eq!(id_set(&message_ids(&json_value)), id_set(&[custom_id]));
    let json_key = search_ok(&client, &base_url, &alice_token, &json!({"query":"title"})).await;
    assert!(
        message_ids(&json_key).is_empty(),
        "JSON keys must not be indexed"
    );
    let open_stream = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"RoomSecondOpen"}),
    )
    .await;
    assert!(
        message_ids(&open_stream).is_empty(),
        "open stream type text must not be searchable"
    );
    let stream_type = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"markdown"}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&stream_type)),
        id_set(&[stream_final_id])
    );

    for (content_type, file_id, message_id) in &file_fixtures {
        let file_search = search_ok(
            &client,
            &base_url,
            &alice_token,
            &json!({"query": file_id.to_string(), "content_types": [content_type]}),
        )
        .await;
        assert_eq!(
            message_ids(&file_search),
            vec![*message_id],
            "{content_type} file identity must project under its own content type"
        );
        let wrong_type = search_ok(
            &client,
            &base_url,
            &alice_token,
            &json!({"query": file_id.to_string(), "content_types": ["text/plain"]}),
        )
        .await;
        assert!(message_ids(&wrong_type).is_empty());
    }

    // Stable descending order and opaque cursor pagination.
    let page_body = json!({"query":"page","limit":2});
    let page_one = search_ok(&client, &base_url, &alice_token, &page_body).await;
    let expected_order = expected_page_ids(&page_entries, None, None);
    assert_eq!(message_ids(&page_one), expected_order[..2].to_vec());
    let cursor_one = page_one["next_cursor"]
        .as_str()
        .expect("first page cursor")
        .to_string();
    let page_two = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"page","limit":2,"cursor":cursor_one}),
    )
    .await;
    assert_eq!(message_ids(&page_two), expected_order[2..4].to_vec());
    let cursor_two = page_two["next_cursor"]
        .as_str()
        .expect("second page cursor")
        .to_string();
    let page_three = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"page","limit":2,"cursor":cursor_two}),
    )
    .await;
    assert_eq!(message_ids(&page_three), expected_order[4..].to_vec());
    assert!(
        page_three.get("next_cursor").is_none(),
        "final page must omit next_cursor"
    );

    let cross_user_cursor = search_request(
        &client,
        &base_url,
        Some(&bob_token),
        &json!({"query":"page","limit":2,"cursor":cursor_one}),
    )
    .await;
    assert_eq!(cross_user_cursor.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        cross_user_cursor.1["error"]["code"].as_str(),
        Some("invalid_cursor")
    );

    let from_inclusive = base + ChronoDuration::seconds(1);
    let to_exclusive = base + ChronoDuration::seconds(2);
    let window = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({
            "query":"page",
            "from": from_inclusive.to_rfc3339_opts(SecondsFormat::Secs, true),
            "to": to_exclusive.to_rfc3339_opts(SecondsFormat::Secs, true),
        }),
    )
    .await;
    assert_eq!(
        message_ids(&window),
        expected_page_ids(&page_entries, Some(from_inclusive), Some(to_exclusive)),
        "from is inclusive and to is exclusive"
    );
    let upper_bound = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"page","to": to_exclusive.to_rfc3339_opts(SecondsFormat::Secs, true)}),
    )
    .await;
    assert_eq!(
        message_ids(&upper_bound),
        expected_page_ids(&page_entries, None, Some(to_exclusive))
    );
    let lower_bound = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"page","from": from_inclusive.to_rfc3339_opts(SecondsFormat::Secs, true)}),
    )
    .await;
    assert_eq!(
        message_ids(&lower_bound),
        expected_page_ids(&page_entries, Some(from_inclusive), None)
    );

    // Validation failures are collectively 400 and never become empty success.
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","unknown_field":true}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":""}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"bad\u{0000}query"}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x".repeat(513)}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","limit":0}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","limit":101}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","room_ids":[room_main, room_main]}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","room_ids":[]}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","content_types":["image","image"]}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","content_types":["typing"]}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","content_types":[]}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","from":"not-rfc3339"}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","from":"2026-12-19T00:00:00Z","to":"2026-12-19T00:00:00Z"}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","from":"2026-12-20T00:00:00Z","to":"2026-12-19T00:00:00Z"}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","cursor":"not-hex"}),
        "invalid_cursor",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","room_ids":(1..=101).map(|value| value.to_string()).collect::<Vec<_>>()}),
        "invalid_request",
    )
    .await;
    assert_bad_request(
        &client,
        &base_url,
        &alice_token,
        json!({"query":"x","content_types":vec!["image"; 51]}),
        "invalid_request",
    )
    .await;

    // Recall removes the row from results immediately even when the worker
    // has not processed a delete task and the document version is still 1.
    sqlx::query(
        "UPDATE messages SET content = '', recalled_at = now(), recalled_by = $2, \
         updated_at = now() WHERE id = $1",
    )
    .bind(ghost_id)
    .bind(alice)
    .execute(&runtime)
    .await
    .expect("recall ghost fixture");
    let ghost_after_recall =
        search_ok(&client, &base_url, &alice_token, &json!({"query":"ghost"})).await;
    assert!(
        message_ids(&ghost_after_recall).is_empty(),
        "recalled message must not be returned through its stale projection"
    );
    let ghost_doc_after_recall: i64 =
        sqlx::query_scalar("SELECT count(*) FROM message_search_documents WHERE message_id = $1")
            .bind(ghost_id)
            .fetch_one(&runtime)
            .await
            .expect("check recalled stale projection presence");
    assert_eq!(
        ghost_doc_after_recall, 1,
        "the query-time recall filter must work before a delete task"
    );

    // The blocker's own search respects the current blacklist; the blocked
    // user is not told about the block and keeps the same history visibility.
    let block = client
        .put(format!("{base_url}/v1/contacts/blocks/{bob}"))
        .bearer_auth(&alice_token)
        .send()
        .await
        .expect("real block request");
    assert_eq!(block.status(), StatusCode::NO_CONTENT);
    let alice_blocked = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roommain"}),
    )
    .await;
    let expected_blocked: Vec<SnowflakeId> =
        [main_ids[0], main_ids[1], main_ids[2], main_ids[4]].to_vec();
    assert_eq!(
        id_set(&message_ids(&alice_blocked)),
        id_set(&expected_blocked)
    );
    let bob_still = search_ok(&client, &base_url, &bob_token, &json!({"query":"roommain"})).await;
    assert_eq!(
        id_set(&message_ids(&bob_still)),
        id_set(&main_ids[3..5]),
        "blocklist must not reverse-expose or erase the blocked user's history"
    );
    let unblock = client
        .delete(format!("{base_url}/v1/contacts/blocks/{bob}"))
        .bearer_auth(&alice_token)
        .send()
        .await
        .expect("real unblock request");
    assert_eq!(unblock.status(), StatusCode::NO_CONTENT);
    let alice_unblocked = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roommain"}),
    )
    .await;
    assert_eq!(id_set(&message_ids(&alice_unblocked)), id_set(&main_ids));

    // The persisted clear boundary (room_members.min_seq) filters old
    // messages immediately, without a projection rewrite.
    sqlx::query(
        "UPDATE room_members SET min_seq = 3, last_read_seq = 3 \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_main)
    .bind(alice)
    .execute(&runtime)
    .await
    .expect("apply persisted clear boundary");
    let cleared = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"roommain"}),
    )
    .await;
    assert_eq!(
        id_set(&message_ids(&cleared)),
        id_set(&main_ids[3..5]),
        "clear min_seq must exclude older messages"
    );

    // Index-delay proof: a persisted message with a pending task is absent
    // until the real worker consumes the task after restart.
    search_worker.stop();
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, version, created_at, updated_at) \
         VALUES ($1, $2, 16, $3, $4, decode(repeat('ab', 32), 'hex'), \
                 'text/plain', 'lateindex searchable', 1, now(), now())",
    )
    .bind(late_message_id)
    .bind(room_second)
    .bind(alice)
    .bind(unique("s9-"))
    .execute(&runtime)
    .await
    .expect("seed delayed persisted message");
    insert_search_task(&runtime, late_message_id).await;
    sqlx::query("UPDATE rooms SET last_seq = 16 WHERE id = $1")
        .bind(room_second)
        .execute(&runtime)
        .await
        .expect("advance fixture room sequence");
    let before_index = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"lateindex"}),
    )
    .await;
    assert!(
        message_ids(&before_index).is_empty(),
        "a persisted message with an unconsumed search task must not appear"
    );
    let mut search_worker = start_search_worker();
    wait_projection(&runtime, &mut search_worker, &all_rooms, 22).await;
    let after_index = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"lateindex"}),
    )
    .await;
    assert_eq!(message_ids(&after_index), vec![late_message_id]);

    // A real PostgreSQL permission error on the projection must map to
    // 503 search_unavailable, never to an empty successful page.
    search_worker.stop();
    sqlx::query("REVOKE SELECT ON message_search_documents FROM syncwave_collaboration_runtime")
        .execute(&migrator)
        .await
        .expect("revoke search projection runtime SELECT");
    let unavailable_probe = client
        .post(format!("{base_url}/v1/messages/search"))
        .bearer_auth(&alice_token)
        .json(&json!({"query":"lateindex"}))
        .send()
        .await;
    sqlx::query("GRANT SELECT ON message_search_documents TO syncwave_collaboration_runtime")
        .execute(&migrator)
        .await
        .expect("restore search projection runtime SELECT");
    let unavailable_response = unavailable_probe.expect("search unavailable probe response");
    let unavailable_status = unavailable_response.status();
    let unavailable_body: Value = unavailable_response.json().await.unwrap_or(Value::Null);
    assert_eq!(
        unavailable_status,
        StatusCode::SERVICE_UNAVAILABLE,
        "projection permission failure must be 503: {unavailable_body}"
    );
    assert_eq!(
        unavailable_body["error"]["code"].as_str(),
        Some("search_unavailable"),
        "unexpected search dependency error: {unavailable_body}"
    );
    let recovered = search_ok(
        &client,
        &base_url,
        &alice_token,
        &json!({"query":"lateindex"}),
    )
    .await;
    assert_eq!(
        message_ids(&recovered),
        vec![late_message_id],
        "search must recover after the runtime permission is restored"
    );

    // Keep the disjoint fixture IDs alive for compile-time ownership clarity.
    assert_ne!(alice, bob);
    assert_ne!(carol, dave);
    assert!(!carol_token.is_empty());
    assert!(!dave_token.is_empty());
    assert!(!alice_token.is_empty());
    assert!(!bob_token.is_empty());

    server.stop();
    runtime.close().await;
    migrator.close().await;
    println!(
        "message_search_api_e2e=ok initial_docs=21 final_docs=22 page_messages=5 content_types=8 file_types=5 room_scope=true blacklist=true blacklist_privacy=true join_boundary=true left_member=true disbanded_room=true clear=true recalled=true index_delay=true search_unavailable=true invalid_requests=true"
    );
}
