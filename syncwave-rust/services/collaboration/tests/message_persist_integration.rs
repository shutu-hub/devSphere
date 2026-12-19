//! Real persistence-stage coverage for task 3.6.
//!
//! This test starts the production `collaboration-msgpersist` worker loop
//! in-process against real PostgreSQL, Redis, NATS JetStream and Files. It
//! uses test-only persist shards 16/17 with 18 configured shards; the deployed
//! workers consume 0..15. It creates real Identity users, uploads a real PNG
//! through Files, reserves real Files message references, and waits for the
//! live outbox/Files workers to confirm and release those references.
//! The inactive-room case is produced by calling the live Collaboration
//! disband endpoint after the reservation exists, so the room-scope release
//! emitted by the real disband transaction is what the Files worker applies.
//!
//! Required env files (order matters for the worker-specific keys):
//! `.env`, `p1-tests.local.env`, `nats-setup.local.env`, `message-seq.local.env`,
//! `files.tests.local.env`, `collaboration.local.env`, `message-persist.local.env`.
//! The last file must win `SYNCWAVE_POSTGRES_URL`, `SYNCWAVE_MESSAGE_REDIS_URL`,
//! and the persist NATS credentials; the test then overrides the worker
//! instance/shard range for its private shards. The collaboration file
//! supplies the Identity/Files endpoints and callers. The files test env
//! supplies the Files observation connection and the live Collaboration URL
//! used by the disband step. The fixture NATS credential from `.env`
//! fetches/acks the test-side consumers; the setup credential only provisions
//! purges and consumers because setup cannot publish `$JS.ACK.>`. Test
//! consumers use explicit ACK, `ack_wait=2s` and `max_ack_pending=2` to
//! observe real broker retries; production consumer configuration is not
//! changed by this test.
//!
//! Run with:
//! `cargo test -p syncwave-collaboration --features integration --test
//!  message_persist_integration --locked -- --test-threads=1 --nocapture`.

use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy, PullConsumer},
    Message as JsMessage,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use futures_util::StreamExt;
use reqwest::StatusCode;
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{env, time::Duration};
use syncwave_collaboration::{
    message_config::MessageStoreConfig,
    message_metadata::{request_hash_v2_from_server, MessageMetadata, OfflinePushInfo},
    message_options::ClientMessageFlags,
    message_persist,
    message_pipeline::{
        consumer_for, dlq_subject_for, owner_key, shard_for_room, subject_for, MessageCreatedData,
        MessageEnvelope, MessageStage, EVENT_MESSAGE_CREATED, MESSAGE_SCHEMA_VERSION,
        STREAM_MESSAGE_DLQ, STREAM_MESSAGE_TO_PERSIST,
    },
    message_store::MessageStore,
};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::task::JoinHandle;

const TEST_SHARDS: u32 = 18;
const SHARD_PRIMARY: u32 = 16;
const SHARD_REDELIVERY: u32 = 17;
const TEST_ID_INSTANCE: u16 = 6397;
const WORKER_ID_INSTANCE: u16 = 6398;
const CONSUMER_ACK_WAIT: Duration = Duration::from_secs(2);
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const DB_TIMEOUT: Duration = Duration::from_secs(30);
const FILES_TIMEOUT: Duration = Duration::from_secs(60);
const PASSWORD: &str = "correct horse battery";
const PNG_1X1_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";

const REQUIRED_ENV: &[&str] = &[
    "SYNCWAVE_NATS_URL",
    "SYNCWAVE_NATS_SETUP_USER",
    "NATS_SETUP_PASSWORD",
    "NATS_FIXTURE_PASSWORD",
    "SYNCWAVE_MESSAGE_SEQ_NATS_USER",
    "SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_PERSIST_NATS_USER",
    "SYNCWAVE_MESSAGE_PERSIST_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_REDIS_URL",
    "SYNCWAVE_POSTGRES_URL",
    "SYNCWAVE_IDENTITY_INTERNAL_URL",
    "SYNCWAVE_FILES_INTERNAL_URL",
    "SYNCWAVE_FILES_SERVICE_TOKEN",
    "SYNCWAVE_TEST_FILES_POSTGRES_URL",
    "SYNCWAVE_TEST_FILES_COLLABORATION_INTERNAL_URL",
];

macro_rules! wait_until {
    ($label:expr, $timeout:expr, async $body:block) => {{
        let deadline = tokio::time::Instant::now() + $timeout;
        loop {
            #[allow(clippy::redundant_closure_call)]
            let ready = (|| async $body)().await;
            if ready {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!("timed out waiting for {}", $label);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }};
}

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required real test env {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn snowflake_id(value: &Value, field: &str) -> SnowflakeId {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{field} must be a snowflake string"))
        .parse::<SnowflakeId>()
        .unwrap_or_else(|_| panic!("{field} must be a valid snowflake id"))
}

async fn http_json(
    client: &reqwest::Client,
    method: reqwest::Method,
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
        .unwrap_or_else(|error| panic!("{label} request failed: {error}"));
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status != expected {
        let code = body
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("-");
        panic!("{label} failed with status {status} (code {code})");
    }
    body
}

fn join_url(base: &str, path: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), path)
}

async fn identity_user(client: &reqwest::Client, identity_base: &str) -> (SnowflakeId, String) {
    let username = unique("persist");
    let register = http_json(
        client,
        reqwest::Method::POST,
        join_url(identity_base, "/v1/auth/register"),
        None,
        Some(json!({"username": username, "password": PASSWORD})),
        "register",
        StatusCode::CREATED,
    )
    .await;
    let _ = register;
    let login = http_json(
        client,
        reqwest::Method::POST,
        join_url(identity_base, "/v1/auth/login"),
        None,
        Some(json!({
            "username": username,
            "password": PASSWORD,
            "device": {"name": "message persist e2e", "platform": "test"}
        })),
        "login",
        StatusCode::OK,
    )
    .await;
    let user_id = login["user"]["id"]
        .as_str()
        .expect("login user id string")
        .parse::<SnowflakeId>()
        .expect("valid login user id");
    let token = login["access_token"]
        .as_str()
        .expect("login access token")
        .to_string();
    (user_id, token)
}

async fn upload_png(client: &reqwest::Client, files_base: &str, token: &str) -> SnowflakeId {
    let bytes = STANDARD.decode(PNG_1X1_BASE64).expect("PNG fixture");
    let response = client
        .post(join_url(files_base, "/v1/files"))
        .bearer_auth(token)
        .header("x-syncwave-purpose", "message")
        .header("x-syncwave-filename", "message-persist-e2e.png")
        .header("content-length", bytes.len().to_string())
        .header("content-type", "application/octet-stream")
        .body(bytes)
        .send()
        .await
        .expect("real Files upload");
    assert_eq!(response.status(), StatusCode::CREATED);
    let view: Value = response.json().await.expect("Files upload response JSON");
    snowflake_id(&view["id"], "uploaded file id")
}

async fn reserve_message_file(
    client: &reqwest::Client,
    files_base: &str,
    service_token: &str,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    actor_user_id: SnowflakeId,
    file_id: SnowflakeId,
) {
    let reference = http_json(
        client,
        reqwest::Method::POST,
        join_url(files_base, "/internal/v1/files/references/reserve"),
        Some(service_token),
        Some(json!({
            "ref_type": "message",
            "ref_id": message_id.to_string(),
            "scope_id": room_id.to_string(),
            "ref_version": 1,
            "actor_user_id": actor_user_id.to_string(),
            "items": [{
                "file_id": file_id.to_string(),
                "use": "image",
                "use_basis": "owner"
            }]
        })),
        "reserve Files message reference",
        StatusCode::OK,
    )
    .await;
    let references = reference["references"]
        .as_array()
        .expect("Files reserve references array");
    assert!(references.iter().any(|item| {
        item["file_id"].as_str() == Some(file_id.to_string().as_str())
            && item["ref_id"].as_str() == Some(message_id.to_string().as_str())
            && item["ref_type"].as_str() == Some("message")
    }));
}

async fn connect_user(user_env: &str, password_env: &str) -> async_nats::Client {
    let user = required(user_env);
    let password = required(password_env);
    async_nats::ConnectOptions::new()
        .user_and_password(user, password)
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&required("SYNCWAVE_NATS_URL"))
        .await
        .unwrap_or_else(|_| panic!("real NATS user {user_env} did not connect"))
}

async fn connect_fixture() -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password("fixture".into(), required("NATS_FIXTURE_PASSWORD"))
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&required("SYNCWAVE_NATS_URL"))
        .await
        .expect("real NATS fixture user did not connect")
}

async fn db_pool(env_name: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required(env_name))
        .await
        .unwrap_or_else(|_| panic!("real PostgreSQL pool {env_name} failed"))
}

fn next_id(generator: &IdGenerator) -> SnowflakeId {
    generator.next().expect("test snowflake id")
}

fn room_id_for_shard(generator: &IdGenerator, shard: u32) -> SnowflakeId {
    for _ in 0..4096 {
        let id = next_id(generator);
        if shard_for_room(id, TEST_SHARDS) == shard {
            return id;
        }
    }
    panic!("could not generate a room id for shard {shard}");
}

async fn seed_room(
    pool: &PgPool,
    generator: &IdGenerator,
    shard: u32,
    sender_id: SnowflakeId,
    status: &str,
    with_member: bool,
) -> (SnowflakeId, DateTime<Utc>) {
    let room_id = room_id_for_shard(generator, shard);
    let seed_time = Utc::now() - ChronoDuration::days(1);
    sqlx::query(
        "INSERT INTO rooms \
         (id, type, name, created_by, status, created_at, last_activity_at) \
         VALUES ($1, 'group', $2, $3, $4, $5, $5)",
    )
    .bind(room_id)
    .bind(unique("persist-room-"))
    .bind(sender_id)
    .bind(status)
    .bind(seed_time)
    .execute(pool)
    .await
    .expect("insert real room fixture");
    if with_member {
        sqlx::query(
            "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
             VALUES ($1, $2, 1, 'owner', 0, 0)",
        )
        .bind(room_id)
        .bind(sender_id)
        .execute(pool)
        .await
        .expect("insert real room_members fixture");
    }
    (room_id, seed_time)
}

fn rich_metadata(sender_id: SnowflakeId) -> MessageMetadata {
    MessageMetadata {
        sender_platform: "test".into(),
        at_user_id_list: vec![sender_id],
        at_all: true,
        attached_info: "persist-attached-info".into(),
        ex: "persist-ex".into(),
        offline_push_info: Some(OfflinePushInfo {
            title: "Persist title".into(),
            desc: "Persist desc".into(),
            ex: "persist-push-ex".into(),
            ios_push_sound: "default".into(),
            ios_badge_count: 7,
        }),
        client_format_version: 2,
        ..Default::default()
    }
}

fn basic_metadata() -> MessageMetadata {
    MessageMetadata {
        sender_platform: "test".into(),
        ..Default::default()
    }
}

fn invalid_options_metadata() -> MessageMetadata {
    let mut metadata = basic_metadata();
    metadata.options.is_history = false;
    metadata.options.is_persistent = false;
    metadata
}

#[allow(clippy::too_many_arguments)]
fn build_created_event(
    event_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: &str,
    content_type: &str,
    content: &str,
    metadata: MessageMetadata,
    client_flags: ClientMessageFlags,
) -> MessageEnvelope<MessageCreatedData> {
    let created_at = Utc::now();
    let request_hash = hex::encode(request_hash_v2_from_server(
        content_type,
        content,
        &metadata,
        client_flags,
    ));
    MessageEnvelope {
        schema_version: MESSAGE_SCHEMA_VERSION,
        event_id,
        event_type: EVENT_MESSAGE_CREATED.to_string(),
        occurred_at: created_at,
        trace_id: random_correlation_id(),
        data: MessageCreatedData {
            message_id,
            room_id,
            room_seq,
            sender_id,
            client_msg_id: client_msg_id.to_string(),
            request_hash,
            content_type: content_type.to_string(),
            content: content.to_string(),
            message_version: 1,
            created_at,
            room_acl_version: 1,
            sender_membership_epoch: 1,
            request_fingerprint_version: 2,
            client_flags,
            metadata,
        },
    }
}

fn event_json(event: &MessageEnvelope<MessageCreatedData>) -> Value {
    serde_json::to_value(event).expect("serialize message.created event")
}

async fn publish_event(
    js: &jetstream::Context,
    shard: u32,
    nats_msg_id: &str,
    payload: &Value,
) -> u64 {
    let subject = subject_for(MessageStage::Persist, shard);
    let payload = serde_json::to_vec(payload).expect("serialize to_persist payload");
    let mut headers = async_nats::HeaderMap::new();
    headers.insert("Nats-Msg-Id", nats_msg_id.to_string());
    let ack = js
        .publish_with_headers(subject, headers, payload.into())
        .await
        .expect("publish real to_persist event");
    ack.await.expect("real to_persist PubAck").sequence
}

async fn ensure_consumer(
    js: &jetstream::Context,
    stream_name: &str,
    name: &str,
    config: pull::Config,
) {
    let stream = js
        .get_stream(stream_name)
        .await
        .unwrap_or_else(|_| panic!("test stream {stream_name} missing"));
    let _ = stream.delete_consumer(name).await;
    let _ = stream
        .get_or_create_consumer(name, config)
        .await
        .unwrap_or_else(|error| panic!("create test consumer {name} failed: {error}"));
}

async fn get_test_consumer(js: &jetstream::Context, stream_name: &str, name: &str) -> PullConsumer {
    js.get_stream(stream_name)
        .await
        .unwrap_or_else(|_| panic!("test stream {stream_name} missing for consumer {name}"))
        .get_consumer::<pull::Config>(name)
        .await
        .unwrap_or_else(|_| panic!("test consumer {name} missing"))
}

async fn delete_consumer_and_assert_absent(js: &jetstream::Context, stream_name: &str, name: &str) {
    let stream = js
        .get_stream(stream_name)
        .await
        .unwrap_or_else(|_| panic!("test stream {stream_name} missing during cleanup"));
    let _ = stream.delete_consumer(name).await;
    assert!(
        stream.consumer_info(name).await.is_err(),
        "test consumer {name} was left behind"
    );
}

async fn fetch_messages(consumer: &PullConsumer, max: usize, wait: Duration) -> Vec<JsMessage> {
    let mut collected = Vec::new();
    let deadline = tokio::time::Instant::now() + wait;
    while collected.len() < max {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let mut batch = consumer
            .fetch()
            .max_messages(max - collected.len())
            .expires(remaining)
            .messages()
            .await
            .expect("JetStream fetch request");
        while let Some(item) = batch.next().await {
            collected.push(item.expect("JetStream delivery"));
        }
    }
    collected
}

async fn drain_test_consumer(consumer: &PullConsumer, label: &str) {
    let mut drained = 0usize;
    loop {
        let batch = fetch_messages(consumer, 1, Duration::from_millis(500)).await;
        if batch.is_empty() {
            break;
        }
        for message in batch {
            message
                .ack()
                .await
                .unwrap_or_else(|_| panic!("ack drained test message {label}"));
            drained += 1;
        }
        assert!(
            drained <= 4096,
            "test shard {label} has more than 4096 leftover messages"
        );
    }
    eprintln!("drained {drained} leftover test messages from {label}");
}

async fn purge_test_shard_subjects(js: &jetstream::Context) {
    let to_persist = js
        .get_stream(STREAM_MESSAGE_TO_PERSIST)
        .await
        .expect("to_persist stream missing for test cleanup");
    for shard in [SHARD_PRIMARY, SHARD_REDELIVERY] {
        let response = to_persist
            .purge()
            .filter(subject_for(MessageStage::Persist, shard))
            .await
            .unwrap_or_else(|error| panic!("purge test persist shard {shard} failed: {error}"));
        eprintln!(
            "purged {} leftover inputs from persist shard {shard}",
            response.purged
        );
    }
    let dlq = js
        .get_stream(STREAM_MESSAGE_DLQ)
        .await
        .expect("DLQ stream missing for test cleanup");
    for shard in [SHARD_PRIMARY, SHARD_REDELIVERY] {
        let response = dlq
            .purge()
            .filter(dlq_subject_for(MessageStage::Persist, shard))
            .await
            .unwrap_or_else(|error| panic!("purge test DLQ shard {shard} failed: {error}"));
        eprintln!(
            "purged {} leftover DLQ records from persist shard {shard}",
            response.purged
        );
    }
}

fn decode_dlq_original(payload: &[u8]) -> Value {
    let record: Value = serde_json::from_slice(payload).expect("DLQ record JSON");
    let encoded = record["payload_base64"]
        .as_str()
        .expect("DLQ payload_base64 string");
    let bytes = STANDARD.decode(encoded).expect("DLQ payload base64");
    serde_json::from_slice(&bytes).expect("DLQ original event JSON")
}

async fn expect_dlq(
    consumer: &PullConsumer,
    expected_reason: &str,
    expected_message_id: SnowflakeId,
) {
    let deadline = tokio::time::Instant::now() + DB_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for DLQ reason {expected_reason} message {expected_message_id}"
        );
        let mut batch = consumer
            .fetch()
            .max_messages(1)
            .expires(remaining.min(Duration::from_secs(2)))
            .messages()
            .await
            .expect("fetch real DLQ");
        let Some(item) = batch.next().await else {
            continue;
        };
        let message = item.expect("real DLQ delivery");
        let record: Value = serde_json::from_slice(&message.payload).expect("DLQ record JSON");
        let original = decode_dlq_original(&message.payload);
        let reason = record["reason"].as_str().expect("DLQ reason");
        let message_id = original["data"]["message_id"].as_str();
        message.ack().await.expect("ack real DLQ message");
        assert_eq!(
            reason, expected_reason,
            "unexpected DLQ reason for original message {message_id:?}"
        );
        assert_eq!(
            message_id,
            Some(expected_message_id.to_string().as_str()),
            "DLQ original message id mismatch"
        );
        return;
    }
}

async fn wait_for_ack(setup_js: &jetstream::Context, shard: u32, sequence: u64) {
    let stream = setup_js
        .get_stream(STREAM_MESSAGE_TO_PERSIST)
        .await
        .expect("to_persist stream missing");
    let name = consumer_for(MessageStage::Persist, shard);
    let deadline = tokio::time::Instant::now() + DB_TIMEOUT;
    loop {
        let info = stream
            .consumer_info(&name)
            .await
            .unwrap_or_else(|_| panic!("read test consumer info {name}"));
        if info.ack_floor.stream_sequence >= sequence && info.num_ack_pending == 0 {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for persist ack on shard {shard}: wanted {sequence}, ack_floor {}, pending {}",
            info.ack_floor.stream_sequence,
            info.num_ack_pending
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn wait_for_owner(
    store: &MessageStore,
    worker: &mut JoinHandle<Result<(), SafeError>>,
    shard: u32,
    worker_id: &str,
) {
    let key = owner_key(MessageStage::Persist, shard);
    let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
    loop {
        let owner = store.get_raw(&key).await.expect("read persist owner key");
        if owner.as_deref() == Some(worker_id) {
            return;
        }
        if worker.is_finished() {
            panic!("message persist worker exited before acquiring shard {shard}");
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "message persist worker did not acquire shard {shard}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn release_owner_if_present(store: &MessageStore, shard: u32) {
    let key = owner_key(MessageStage::Persist, shard);
    if let Ok(Some(owner)) = store.get_raw(&key).await {
        let _ = store
            .release_owner(MessageStage::Persist, shard, owner.trim())
            .await;
    }
}

#[derive(sqlx::FromRow)]
struct PersistedMessageRow {
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    content_type: String,
    content: String,
    version: i32,
    sender_platform: String,
    options: Value,
    at_user_id_list: Vec<i64>,
    at_all: bool,
    attached_info: String,
    ex: String,
    offline_push_info: Option<Value>,
    client_format_version: i32,
    request_fingerprint_version: i32,
}

#[derive(sqlx::FromRow)]
struct OutboxRow {
    event_type: String,
    aggregate_type: String,
    aggregate_version: i64,
    payload: Value,
}

#[derive(sqlx::FromRow)]
struct RoomStateRow {
    last_seq: i64,
    last_change_seq: i64,
    last_activity_at: DateTime<Utc>,
}

async fn wait_for_persisted(pool: &PgPool, message_id: SnowflakeId) -> PersistedMessageRow {
    let deadline = tokio::time::Instant::now() + DB_TIMEOUT;
    loop {
        let row: Option<PersistedMessageRow> = sqlx::query_as(
            "SELECT room_id, room_seq, sender_id, client_msg_id, content_type, content, version, \
                    sender_platform, options, at_user_id_list, at_all, attached_info, ex, \
                    offline_push_info, client_format_version, request_fingerprint_version \
             FROM messages WHERE id = $1",
        )
        .bind(message_id)
        .fetch_optional(pool)
        .await
        .expect("read persisted message");
        if let Some(row) = row {
            return row;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for persisted message {message_id}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn message_count(pool: &PgPool, message_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM messages WHERE id = $1")
        .bind(message_id)
        .fetch_one(pool)
        .await
        .expect("count persisted message")
}

async fn search_tasks(pool: &PgPool, message_id: SnowflakeId) -> Vec<(i32, String)> {
    sqlx::query_as(
        "SELECT message_version, operation FROM message_search_tasks \
         WHERE message_id = $1 ORDER BY message_version, operation",
    )
    .bind(message_id)
    .fetch_all(pool)
    .await
    .expect("read search tasks")
}

async fn room_events(pool: &PgPool, room_id: SnowflakeId) -> Vec<(i64, String, SnowflakeId, i32)> {
    sqlx::query_as(
        "SELECT change_seq, event_type, message_id, message_version \
         FROM room_events WHERE room_id = $1 ORDER BY change_seq",
    )
    .bind(room_id)
    .fetch_all(pool)
    .await
    .expect("read room events")
}

async fn room_state(pool: &PgPool, room_id: SnowflakeId) -> RoomStateRow {
    sqlx::query_as(
        "SELECT last_seq, last_change_seq, last_activity_at \
         FROM rooms WHERE id = $1",
    )
    .bind(room_id)
    .fetch_one(pool)
    .await
    .expect("read room summary state")
}

async fn sender_read_seq(pool: &PgPool, room_id: SnowflakeId, user_id: SnowflakeId) -> Option<i64> {
    sqlx::query_scalar(
        "SELECT last_read_seq FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .expect("read sender read state")
}

async fn message_outbox(pool: &PgPool, message_id: SnowflakeId) -> Vec<OutboxRow> {
    sqlx::query_as(
        "SELECT event_type, aggregate_type, aggregate_version, payload \
         FROM outbox_events WHERE aggregate_type = 'message' AND aggregate_id = $1 \
         ORDER BY id",
    )
    .bind(message_id)
    .fetch_all(pool)
    .await
    .expect("read message outbox rows")
}

async fn file_reference_count(pool: &PgPool, file_id: SnowflakeId, message_id: SnowflakeId) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM file_references \
         WHERE file_id = $1 AND ref_type = 'message' AND ref_id = $2",
    )
    .bind(file_id)
    .bind(message_id)
    .fetch_one(pool)
    .await
    .expect("read Files reference")
}

async fn file_reference_confirmed(
    pool: &PgPool,
    file_id: SnowflakeId,
    message_id: SnowflakeId,
) -> bool {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references \
         WHERE file_id = $1 AND ref_type = 'message' AND ref_id = $2 \
           AND confirmed_at IS NOT NULL",
    )
    .bind(file_id)
    .bind(message_id)
    .fetch_one(pool)
    .await
    .expect("read confirmed Files reference");
    count == 1
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persist_metadata_events_search_tasks_redelivery_conflicts_and_files_are_real() {
    for name in REQUIRED_ENV {
        let _ = required(name);
    }
    let _ = syncwave_platform::telemetry::init();
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("real HTTP client");
    let identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let files_base = required("SYNCWAVE_FILES_INTERNAL_URL");
    let files_service_token = required("SYNCWAVE_FILES_SERVICE_TOKEN");
    let collaboration_base = required("SYNCWAVE_TEST_FILES_COLLABORATION_INTERNAL_URL");

    let setup_client = connect_user("SYNCWAVE_NATS_SETUP_USER", "NATS_SETUP_PASSWORD").await;
    let setup_js = jetstream::new(setup_client);
    let fixture_client = connect_fixture().await;
    let fixture_js = jetstream::new(fixture_client);
    let seq_client = connect_user(
        "SYNCWAVE_MESSAGE_SEQ_NATS_USER",
        "SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD",
    )
    .await;
    let seq_js = jetstream::new(seq_client);
    let pool = db_pool("SYNCWAVE_POSTGRES_URL").await;
    let files_pool = db_pool("SYNCWAVE_TEST_FILES_POSTGRES_URL").await;
    let store = MessageStore::from_env(
        "collaboration",
        MessageStoreConfig::from_env().expect("real message Redis config"),
    )
    .expect("real message Redis store");
    store.ping().await.expect("real message Redis ping");

    let worker_id = unique("persist-e2e-");
    env::set_var("SYNCWAVE_MESSAGE_SHARDS", TEST_SHARDS.to_string());
    env::set_var("SYNCWAVE_MESSAGE_SHARD_START", SHARD_PRIMARY.to_string());
    env::set_var(
        "SYNCWAVE_MESSAGE_SHARD_END",
        (SHARD_REDELIVERY + 1).to_string(),
    );
    env::set_var("SYNCWAVE_MESSAGE_WORKER_ID", &worker_id);
    env::set_var(
        "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
        WORKER_ID_INSTANCE.to_string(),
    );

    // The message streams are WorkQueue streams. Remove unacknowledged inputs
    // and failure records left by an earlier failed run on this test's two
    // private shards (the deployed workers only consume shards 0..15) before
    // creating fresh durable consumers.
    purge_test_shard_subjects(&setup_js).await;

    // Recreate only this test's durable consumers so a previous failed run
    // cannot feed stale deliveries. The live workers do not own shards 16/17.
    ensure_consumer(
        &setup_js,
        STREAM_MESSAGE_TO_PERSIST,
        &consumer_for(MessageStage::Persist, SHARD_PRIMARY),
        pull::Config {
            durable_name: Some(consumer_for(MessageStage::Persist, SHARD_PRIMARY)),
            ack_policy: AckPolicy::Explicit,
            ack_wait: CONSUMER_ACK_WAIT,
            max_ack_pending: 2,
            max_deliver: -1,
            deliver_policy: DeliverPolicy::All,
            filter_subject: subject_for(MessageStage::Persist, SHARD_PRIMARY),
            ..Default::default()
        },
    )
    .await;
    ensure_consumer(
        &setup_js,
        STREAM_MESSAGE_TO_PERSIST,
        &consumer_for(MessageStage::Persist, SHARD_REDELIVERY),
        pull::Config {
            durable_name: Some(consumer_for(MessageStage::Persist, SHARD_REDELIVERY)),
            ack_policy: AckPolicy::Explicit,
            ack_wait: CONSUMER_ACK_WAIT,
            max_ack_pending: 2,
            max_deliver: -1,
            deliver_policy: DeliverPolicy::All,
            filter_subject: subject_for(MessageStage::Persist, SHARD_REDELIVERY),
            ..Default::default()
        },
    )
    .await;
    let dlq_name_16 = format!("message-test-dlq-persist-{SHARD_PRIMARY}");
    let dlq_name_17 = format!("message-test-dlq-persist-{SHARD_REDELIVERY}");
    ensure_consumer(
        &setup_js,
        STREAM_MESSAGE_DLQ,
        &dlq_name_16,
        pull::Config {
            durable_name: Some(dlq_name_16.clone()),
            ack_policy: AckPolicy::Explicit,
            ack_wait: CONSUMER_ACK_WAIT,
            max_ack_pending: 2,
            max_deliver: -1,
            deliver_policy: DeliverPolicy::All,
            filter_subject: format!("events.message.dlq.persist.{SHARD_PRIMARY}"),
            ..Default::default()
        },
    )
    .await;
    ensure_consumer(
        &setup_js,
        STREAM_MESSAGE_DLQ,
        &dlq_name_17,
        pull::Config {
            durable_name: Some(dlq_name_17.clone()),
            ack_policy: AckPolicy::Explicit,
            ack_wait: CONSUMER_ACK_WAIT,
            max_ack_pending: 2,
            max_deliver: -1,
            deliver_policy: DeliverPolicy::All,
            filter_subject: format!("events.message.dlq.persist.{SHARD_REDELIVERY}"),
            ..Default::default()
        },
    )
    .await;
    // The setup user provisions streams/consumers but cannot publish ACKs
    // (`$JS.ACK.>`) under the NATS account ACL. Use the account's fixture user
    // for test-side fetches and acknowledgements; the worker itself uses
    // message-persist credentials.
    let persist_16 = get_test_consumer(
        &fixture_js,
        STREAM_MESSAGE_TO_PERSIST,
        &consumer_for(MessageStage::Persist, SHARD_PRIMARY),
    )
    .await;
    let persist_17 = get_test_consumer(
        &fixture_js,
        STREAM_MESSAGE_TO_PERSIST,
        &consumer_for(MessageStage::Persist, SHARD_REDELIVERY),
    )
    .await;
    let dlq_16 = get_test_consumer(&fixture_js, STREAM_MESSAGE_DLQ, &dlq_name_16).await;
    let dlq_17 = get_test_consumer(&fixture_js, STREAM_MESSAGE_DLQ, &dlq_name_17).await;

    release_owner_if_present(&store, SHARD_PRIMARY).await;
    release_owner_if_present(&store, SHARD_REDELIVERY).await;
    // WorkQueue consumers must use DeliverAll. Drain once more to confirm the
    // freshly created consumers have no deliverable leftovers.
    drain_test_consumer(&persist_16, "to_persist shard 16").await;
    drain_test_consumer(&persist_17, "to_persist shard 17").await;
    drain_test_consumer(&dlq_16, "persist DLQ shard 16").await;
    drain_test_consumer(&dlq_17, "persist DLQ shard 17").await;

    let (sender_id, sender_token) = identity_user(&http, &identity_base).await;
    let file_id = upload_png(&http, &files_base, &sender_token).await;

    let generator =
        IdGenerator::new(IdNamespace::Test, TEST_ID_INSTANCE).expect("test snowflake generator");
    let (room_normal, normal_seed_time) =
        seed_room(&pool, &generator, SHARD_PRIMARY, sender_id, "active", true).await;
    let (room_conflict, _) =
        seed_room(&pool, &generator, SHARD_PRIMARY, sender_id, "active", true).await;
    let (room_files, _) =
        seed_room(&pool, &generator, SHARD_PRIMARY, sender_id, "active", true).await;
    let (room_release, _) =
        seed_room(&pool, &generator, SHARD_PRIMARY, sender_id, "active", true).await;
    let (room_redelivery, _) = seed_room(
        &pool,
        &generator,
        SHARD_REDELIVERY,
        sender_id,
        "active",
        true,
    )
    .await;
    let room_missing = room_id_for_shard(&generator, SHARD_PRIMARY);

    let normal_message = next_id(&generator);
    let legacy_message = next_id(&generator);
    let invalid_message = next_id(&generator);
    let conflict_base_message = next_id(&generator);
    let client_conflict_message = next_id(&generator);
    let seq_conflict_message = next_id(&generator);
    let missing_message = next_id(&generator);
    let file_active_message = next_id(&generator);
    let file_release_message = next_id(&generator);
    let redelivery_message = next_id(&generator);

    let normal_client_id = unique("persist-normal-");
    let legacy_client_id = unique("persist-legacy-");
    let invalid_client_id = unique("persist-invalid-");
    let conflict_client_id = unique("persist-conflict-");
    let seq_conflict_id = unique("persist-seq-conflict-");
    let missing_client_id = unique("persist-missing-");
    let file_active_client_id = unique("persist-file-active-");
    let file_release_client_id = unique("persist-file-release-");
    let redelivery_client_id = unique("persist-redelivery-");

    let normal_metadata = rich_metadata(sender_id);
    let normal_event = build_created_event(
        next_id(&generator),
        normal_message,
        room_normal,
        1,
        sender_id,
        &normal_client_id,
        "text/plain",
        "persist normal text",
        normal_metadata.clone(),
        ClientMessageFlags::default(),
    );
    let normal_event_json = event_json(&normal_event);

    let legacy_event = build_created_event(
        next_id(&generator),
        legacy_message,
        room_normal,
        2,
        sender_id,
        &legacy_client_id,
        "text/plain",
        "persist legacy text",
        MessageMetadata::default(),
        ClientMessageFlags::default(),
    );
    let mut legacy_event_json = event_json(&legacy_event);
    legacy_event_json["data"]
        .as_object_mut()
        .expect("legacy data object")
        .remove("metadata");

    let invalid_event = build_created_event(
        next_id(&generator),
        invalid_message,
        room_normal,
        3,
        sender_id,
        &invalid_client_id,
        "text/plain",
        "persist invalid options",
        invalid_options_metadata(),
        ClientMessageFlags::default(),
    );
    let invalid_event_json = event_json(&invalid_event);

    let conflict_event = build_created_event(
        next_id(&generator),
        conflict_base_message,
        room_conflict,
        1,
        sender_id,
        &conflict_client_id,
        "text/plain",
        "persist conflict base",
        basic_metadata(),
        ClientMessageFlags::default(),
    );
    let conflict_event_json = event_json(&conflict_event);

    let identity_conflict_event = build_created_event(
        next_id(&generator),
        conflict_base_message,
        room_conflict,
        2,
        sender_id,
        &conflict_client_id,
        "text/plain",
        "persist identity conflict",
        basic_metadata(),
        ClientMessageFlags::default(),
    );
    let identity_conflict_event_json = event_json(&identity_conflict_event);

    let client_conflict_event = build_created_event(
        next_id(&generator),
        client_conflict_message,
        room_conflict,
        2,
        sender_id,
        &conflict_client_id,
        "text/plain",
        "persist client conflict",
        basic_metadata(),
        ClientMessageFlags::default(),
    );
    let client_conflict_event_json = event_json(&client_conflict_event);

    let seq_conflict_event = build_created_event(
        next_id(&generator),
        seq_conflict_message,
        room_conflict,
        1,
        sender_id,
        &seq_conflict_id,
        "text/plain",
        "persist seq conflict",
        basic_metadata(),
        ClientMessageFlags::default(),
    );
    let seq_conflict_event_json = event_json(&seq_conflict_event);

    let missing_event = build_created_event(
        next_id(&generator),
        missing_message,
        room_missing,
        1,
        sender_id,
        &missing_client_id,
        "text/plain",
        "persist missing room",
        basic_metadata(),
        ClientMessageFlags::default(),
    );
    let missing_event_json = event_json(&missing_event);

    let file_content = format!("{{\"file_id\":\"{file_id}\"}}");
    let file_active_event = build_created_event(
        next_id(&generator),
        file_active_message,
        room_files,
        1,
        sender_id,
        &file_active_client_id,
        "image",
        &file_content,
        basic_metadata(),
        ClientMessageFlags::default(),
    );
    let file_active_event_json = event_json(&file_active_event);

    let file_release_event = build_created_event(
        next_id(&generator),
        file_release_message,
        room_release,
        1,
        sender_id,
        &file_release_client_id,
        "image",
        &file_content,
        basic_metadata(),
        ClientMessageFlags::default(),
    );
    let file_release_event_json = event_json(&file_release_event);

    let redelivery_event = build_created_event(
        next_id(&generator),
        redelivery_message,
        room_redelivery,
        1,
        sender_id,
        &redelivery_client_id,
        "text/plain",
        "persist redelivery",
        basic_metadata(),
        ClientMessageFlags::default(),
    );
    let redelivery_event_json = event_json(&redelivery_event);

    reserve_message_file(
        &http,
        &files_base,
        &files_service_token,
        file_active_message,
        room_files,
        sender_id,
        file_id,
    )
    .await;
    reserve_message_file(
        &http,
        &files_base,
        &files_service_token,
        file_release_message,
        room_release,
        sender_id,
        file_id,
    )
    .await;
    assert_eq!(
        file_reference_count(&files_pool, file_id, file_active_message).await,
        1,
        "real active Files reservation"
    );
    assert_eq!(
        file_reference_count(&files_pool, file_id, file_release_message).await,
        1,
        "real release Files reservation"
    );
    assert!(!file_reference_confirmed(&files_pool, file_id, file_active_message).await);
    assert!(!file_reference_confirmed(&files_pool, file_id, file_release_message).await);

    // A message accepted while the room was active can reach persistence after
    // the owner disbands the room. Drive the real disband API so the room's
    // existing file reservations get the authoritative room-scope release;
    // Files' version guard deliberately ignores the message-level release at
    // the same version. Then persist the already-accepted message into that
    // inactive room.
    http_json(
        &http,
        reqwest::Method::DELETE,
        format!(
            "{}?expected_acl_version=1",
            join_url(&collaboration_base, &format!("/v1/rooms/{room_release}"))
        ),
        Some(&sender_token),
        None,
        "real disband endpoint",
        StatusCode::NO_CONTENT,
    )
    .await;
    let released_room: (String, i64) =
        sqlx::query_as("SELECT status, acl_version FROM rooms WHERE id = $1")
            .bind(room_release)
            .fetch_one(&pool)
            .await
            .expect("read disbanded room fixture");
    assert_eq!(released_room.0, "disbanded");
    assert_eq!(released_room.1, 2);
    let scope_releases: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events \
         WHERE aggregate_type = 'room' AND aggregate_id = $1 \
           AND event_type = 'file.scope.released'",
    )
    .bind(room_release)
    .fetch_one(&pool)
    .await
    .expect("read disband scope release outbox");
    assert_eq!(scope_releases, 1);

    // Publish one event before the worker starts and observe two real
    // JetStream deliveries without acknowledging them. The worker then
    // receives the later retry; the delivered count asserted here is the
    // broker's own redelivery counter.
    let redelivery_sequence = publish_event(
        &seq_js,
        SHARD_REDELIVERY,
        &redelivery_message.to_string(),
        &redelivery_event_json,
    )
    .await;
    {
        let stream = fixture_js
            .get_stream(STREAM_MESSAGE_TO_PERSIST)
            .await
            .expect("to_persist stream missing for first delivery");
        let consumer_for_first_delivery = stream
            .get_consumer::<pull::Config>(&consumer_for(MessageStage::Persist, SHARD_REDELIVERY))
            .await
            .expect("test persist consumer 17 missing");
        let mut batch = consumer_for_first_delivery
            .fetch()
            .max_messages(1)
            .expires(Duration::from_secs(5))
            .messages()
            .await
            .expect("first delivery fetch");
        let first = batch
            .next()
            .await
            .expect("first delivery item")
            .expect("first delivery message");
        assert_eq!(
            first.info().expect("first delivery info").delivered,
            1,
            "test consumer must observe the first delivery"
        );
        drop(first);
    }
    tokio::time::sleep(CONSUMER_ACK_WAIT + Duration::from_millis(500)).await;
    {
        let stream = fixture_js
            .get_stream(STREAM_MESSAGE_TO_PERSIST)
            .await
            .expect("to_persist stream missing for redelivery");
        let consumer_for_redelivery = stream
            .get_consumer::<pull::Config>(&consumer_for(MessageStage::Persist, SHARD_REDELIVERY))
            .await
            .expect("test persist consumer 17 missing for redelivery");
        let mut batch = consumer_for_redelivery
            .fetch()
            .max_messages(1)
            .expires(Duration::from_secs(5))
            .messages()
            .await
            .expect("redelivery fetch");
        let redelivered = batch
            .next()
            .await
            .expect("redelivery item")
            .expect("redelivery message");
        assert!(
            redelivered.info().expect("redelivery info").delivered >= 2,
            "real JetStream redelivery count must advance"
        );
        drop(redelivered);
    }

    let mut worker = tokio::spawn(async move {
        let result = message_persist::run().await;
        if let Err(error) = &result {
            tracing::error!(
                code = "message_persist_test_worker_failed",
                reason = error.0
            );
        }
        result
    });
    wait_for_owner(&store, &mut worker, SHARD_PRIMARY, &worker_id).await;
    wait_for_owner(&store, &mut worker, SHARD_REDELIVERY, &worker_id).await;

    let redelivery_row = wait_for_persisted(&pool, redelivery_message).await;
    wait_for_ack(&setup_js, SHARD_REDELIVERY, redelivery_sequence).await;
    assert_eq!(redelivery_row.room_seq, 1);
    assert_eq!(
        redelivery_row.options,
        serde_json::to_value(MessageMetadata::default().options).expect("default options JSON")
    );
    assert_eq!(
        search_tasks(&pool, redelivery_message).await,
        vec![(1, "upsert".to_string())]
    );
    let redelivery_rooms = room_events(&pool, room_redelivery).await;
    assert_eq!(redelivery_rooms.len(), 1);
    assert_eq!(redelivery_rooms[0].1, "message.created");
    assert_eq!(redelivery_rooms[0].2, redelivery_message);

    // Normal text with every metadata field persisted in PostgreSQL.
    let normal_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &normal_message.to_string(),
        &normal_event_json,
    )
    .await;
    let normal_row = wait_for_persisted(&pool, normal_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, normal_sequence).await;
    assert_eq!(normal_row.room_id, room_normal);
    assert_eq!(normal_row.room_seq, 1);
    assert_eq!(normal_row.sender_id, sender_id);
    assert_eq!(normal_row.client_msg_id, normal_client_id);
    assert_eq!(normal_row.content_type, "text/plain");
    assert_eq!(normal_row.content, "persist normal text");
    assert_eq!(normal_row.version, 1);
    assert_eq!(normal_row.sender_platform, "test");
    assert_eq!(
        normal_row.options,
        serde_json::to_value(normal_metadata.options).expect("normal options JSON")
    );
    assert_eq!(normal_row.at_user_id_list, vec![sender_id.get()]);
    assert!(normal_row.at_all);
    assert_eq!(normal_row.attached_info, "persist-attached-info");
    assert_eq!(normal_row.ex, "persist-ex");
    assert_eq!(
        normal_row.offline_push_info,
        Some(
            serde_json::to_value(
                normal_metadata
                    .offline_push_info
                    .as_ref()
                    .expect("rich offline push info")
            )
            .expect("offline push JSON")
        )
    );
    assert_eq!(normal_row.client_format_version, 2);
    assert_eq!(normal_row.request_fingerprint_version, 2);
    assert_eq!(
        search_tasks(&pool, normal_message).await,
        vec![(1, "upsert".to_string())]
    );
    assert!(
        message_outbox(&pool, normal_message).await.is_empty(),
        "msgpersist must not write legacy message.created Outbox"
    );
    let normal_rooms = room_events(&pool, room_normal).await;
    assert_eq!(normal_rooms.len(), 1);
    assert_eq!(normal_rooms[0].1, "message.created");
    assert_eq!(normal_rooms[0].2, normal_message);

    // Replay the already committed normal message with a new stream message id.
    // The worker must take the Duplicate path with no new rows or side effects.
    let normal_replay_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &format!("{normal_message}-replay"),
        &normal_event_json,
    )
    .await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, normal_replay_sequence).await;
    assert_eq!(message_count(&pool, normal_message).await, 1);
    assert_eq!(
        search_tasks(&pool, normal_message).await,
        vec![(1, "upsert".to_string())]
    );
    assert_eq!(room_events(&pool, room_normal).await.len(), 1);
    assert!(message_outbox(&pool, normal_message).await.is_empty());

    // Legacy internal events predating metadata must still persist with the
    // normal history default metadata.
    let legacy_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &legacy_message.to_string(),
        &legacy_event_json,
    )
    .await;
    let legacy_row = wait_for_persisted(&pool, legacy_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, legacy_sequence).await;
    assert_eq!(legacy_row.room_seq, 2);
    assert_eq!(legacy_row.sender_platform, "unknown");
    assert_eq!(
        legacy_row.options,
        serde_json::to_value(MessageMetadata::default().options).expect("legacy options JSON")
    );
    assert!(legacy_row.at_user_id_list.is_empty());
    assert!(!legacy_row.at_all);
    assert_eq!(legacy_row.attached_info, "");
    assert_eq!(legacy_row.ex, "");
    assert_eq!(legacy_row.offline_push_info, None);
    assert_eq!(legacy_row.client_format_version, 1);
    assert_eq!(legacy_row.request_fingerprint_version, 2);
    assert_eq!(
        search_tasks(&pool, legacy_message).await,
        vec![(1, "upsert".to_string())]
    );

    let normal_after_two = room_state(&pool, room_normal).await;
    assert_eq!(normal_after_two.last_seq, 2);
    assert_eq!(normal_after_two.last_change_seq, 2);
    assert!(
        normal_after_two.last_activity_at > normal_seed_time,
        "room summary activity must advance"
    );
    assert_eq!(
        sender_read_seq(&pool, room_normal, sender_id).await,
        Some(2),
        "sender read position must advance with persisted messages"
    );

    // Non-history Options must never be persisted even if malformed input uses
    // a message.created envelope.
    let invalid_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &invalid_message.to_string(),
        &invalid_event_json,
    )
    .await;
    expect_dlq(&dlq_16, "invalid_metadata", invalid_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, invalid_sequence).await;
    assert_eq!(message_count(&pool, invalid_message).await, 0);
    assert!(search_tasks(&pool, invalid_message).await.is_empty());
    assert_eq!(room_events(&pool, room_normal).await.len(), 2);
    assert!(message_outbox(&pool, invalid_message).await.is_empty());

    // Real conflict paths: identity, client key, room sequence and missing room.
    let conflict_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &conflict_base_message.to_string(),
        &conflict_event_json,
    )
    .await;
    wait_for_persisted(&pool, conflict_base_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, conflict_sequence).await;
    assert_eq!(
        search_tasks(&pool, conflict_base_message).await,
        vec![(1, "upsert".to_string())]
    );

    let identity_conflict_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &format!("{conflict_base_message}-identity-conflict"),
        &identity_conflict_event_json,
    )
    .await;
    expect_dlq(&dlq_16, "message_identity_conflict", conflict_base_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, identity_conflict_sequence).await;
    assert_eq!(message_count(&pool, conflict_base_message).await, 1);
    assert_eq!(
        search_tasks(&pool, conflict_base_message).await,
        vec![(1, "upsert".to_string())]
    );

    let client_conflict_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &client_conflict_message.to_string(),
        &client_conflict_event_json,
    )
    .await;
    expect_dlq(&dlq_16, "client_msg_id_conflict", client_conflict_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, client_conflict_sequence).await;
    assert_eq!(message_count(&pool, client_conflict_message).await, 0);
    assert!(search_tasks(&pool, client_conflict_message)
        .await
        .is_empty());

    let seq_conflict_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &seq_conflict_message.to_string(),
        &seq_conflict_event_json,
    )
    .await;
    expect_dlq(&dlq_16, "room_seq_conflict", seq_conflict_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, seq_conflict_sequence).await;
    assert_eq!(message_count(&pool, seq_conflict_message).await, 0);
    assert!(search_tasks(&pool, seq_conflict_message).await.is_empty());

    let missing_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &missing_message.to_string(),
        &missing_event_json,
    )
    .await;
    expect_dlq(&dlq_16, "room_missing", missing_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, missing_sequence).await;
    assert_eq!(message_count(&pool, missing_message).await, 0);
    assert!(search_tasks(&pool, missing_message).await.is_empty());
    let conflict_state = room_state(&pool, room_conflict).await;
    assert_eq!(conflict_state.last_seq, 1);
    assert_eq!(conflict_state.last_change_seq, 1);
    assert_eq!(room_events(&pool, room_conflict).await.len(), 1);

    // Active image: persisted metadata, search task, file Outbox, and real
    // Files worker confirmation.
    let file_active_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &file_active_message.to_string(),
        &file_active_event_json,
    )
    .await;
    let file_active_row = wait_for_persisted(&pool, file_active_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, file_active_sequence).await;
    assert_eq!(file_active_row.content_type, "image");
    assert_eq!(file_active_row.content, file_content);
    assert_eq!(
        search_tasks(&pool, file_active_message).await,
        vec![(1, "upsert".to_string())]
    );
    let active_outbox = message_outbox(&pool, file_active_message).await;
    assert_eq!(active_outbox.len(), 1);
    assert_eq!(active_outbox[0].event_type, "file.reference.confirmed");
    assert_eq!(active_outbox[0].aggregate_type, "message");
    assert_eq!(active_outbox[0].aggregate_version, 1);
    assert_eq!(
        active_outbox[0].payload,
        json!({
            "ref_type": "message",
            "ref_id": file_active_message.to_string(),
            "scope_id": room_files.to_string(),
            "ref_version": 1,
            "file_ids": [file_id.to_string()]
        })
    );
    assert!(active_outbox
        .iter()
        .all(|row| row.event_type != "message.created"));
    let file_active_replay_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &format!("{file_active_message}-replay"),
        &file_active_event_json,
    )
    .await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, file_active_replay_sequence).await;
    assert_eq!(message_outbox(&pool, file_active_message).await.len(), 1);

    // Message accepted before the real disband now persists into the inactive
    // room: its search intent and the message-level release event are durable.
    // The room-scope release emitted by the disband transaction is what the
    // Files worker applies to remove the pre-existing reservation.
    let file_release_sequence = publish_event(
        &seq_js,
        SHARD_PRIMARY,
        &file_release_message.to_string(),
        &file_release_event_json,
    )
    .await;
    wait_for_persisted(&pool, file_release_message).await;
    wait_for_ack(&setup_js, SHARD_PRIMARY, file_release_sequence).await;
    assert_eq!(
        search_tasks(&pool, file_release_message).await,
        vec![(1, "upsert".to_string())]
    );
    let release_outbox = message_outbox(&pool, file_release_message).await;
    assert_eq!(release_outbox.len(), 1);
    assert_eq!(release_outbox[0].event_type, "file.reference.released");
    assert_eq!(release_outbox[0].aggregate_version, 1);
    assert_eq!(room_state(&pool, room_release).await.last_seq, 1);

    wait_until!(
        "real outbox worker published active and release file events",
        FILES_TIMEOUT,
        async {
            let active: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM outbox_events \
                 WHERE event_type = 'file.reference.confirmed' AND status = 'published' \
                   AND aggregate_type = 'message' AND aggregate_id = $1",
            )
            .bind(file_active_message)
            .fetch_one(&pool)
            .await
            .expect("active file outbox status");
            let released: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM outbox_events \
                 WHERE event_type = 'file.reference.released' AND status = 'published' \
                   AND aggregate_type = 'message' AND aggregate_id = $1",
            )
            .bind(file_release_message)
            .fetch_one(&pool)
            .await
            .expect("release file outbox status");
            active == 1 && released == 1
        }
    );

    wait_until!(
        "real Files worker confirmed active reference",
        FILES_TIMEOUT,
        async { file_reference_confirmed(&files_pool, file_id, file_active_message).await }
    );
    wait_until!(
        "real Files worker released disbanded-room reference",
        FILES_TIMEOUT,
        async { file_reference_count(&files_pool, file_id, file_release_message).await == 0 }
    );
    assert!(
        file_reference_confirmed(&files_pool, file_id, file_active_message).await,
        "room-scope release must not remove the active room's file reference"
    );

    // Final cross-table checks for the normal room summary and room events.
    let normal_final = room_state(&pool, room_normal).await;
    assert_eq!(normal_final.last_seq, 2);
    assert_eq!(normal_final.last_change_seq, 2);
    let normal_events = room_events(&pool, room_normal).await;
    assert_eq!(normal_events.len(), 2);
    assert_eq!(normal_events[0].2, normal_message);
    assert_eq!(normal_events[1].2, legacy_message);
    assert_eq!(
        room_state(&pool, room_redelivery).await.last_seq,
        1,
        "redelivered message must persist exactly once at seq 1"
    );
    assert_eq!(room_state(&pool, room_files).await.last_seq, 1);
    assert_eq!(room_state(&pool, room_release).await.last_seq, 1);

    assert!(
        fetch_messages(&dlq_16, 1, Duration::from_secs(1))
            .await
            .is_empty(),
        "unexpected DLQ message left on shard {SHARD_PRIMARY}"
    );
    assert!(
        fetch_messages(&dlq_17, 1, Duration::from_secs(1))
            .await
            .is_empty(),
        "unexpected DLQ message left on shard {SHARD_REDELIVERY}"
    );

    println!(
        "message persist real test: persisted=6 search_tasks=6 room_events=6 dlq=5 files=active_confirmed+disband_scope_cleanup shards=16/17"
    );

    worker.abort();
    let _ = worker.await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    for shard in [SHARD_PRIMARY, SHARD_REDELIVERY] {
        let _ = store
            .release_owner(MessageStage::Persist, shard, &worker_id)
            .await;
        let owner = store
            .get_raw(&owner_key(MessageStage::Persist, shard))
            .await
            .expect("read persist owner during cleanup");
        assert!(owner.is_none(), "persist owner key left for shard {shard}");
    }
    delete_consumer_and_assert_absent(
        &setup_js,
        STREAM_MESSAGE_TO_PERSIST,
        &consumer_for(MessageStage::Persist, SHARD_PRIMARY),
    )
    .await;
    delete_consumer_and_assert_absent(
        &setup_js,
        STREAM_MESSAGE_TO_PERSIST,
        &consumer_for(MessageStage::Persist, SHARD_REDELIVERY),
    )
    .await;
    delete_consumer_and_assert_absent(&setup_js, STREAM_MESSAGE_DLQ, &dlq_name_16).await;
    delete_consumer_and_assert_absent(&setup_js, STREAM_MESSAGE_DLQ, &dlq_name_17).await;
    drop(persist_16);
    drop(persist_17);
}
