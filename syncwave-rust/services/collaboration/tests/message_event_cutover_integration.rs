#![cfg(unix)]

//! Production-style local internal-message-event cutover drill.
//!
//! This test starts its own real `nats-server` with the repository NATS account
//! configuration and a temporary JetStream store, so it never interrupts the
//! live NATS used by the deployed services. It stages:
//!
//! 1. a v1 `message.accepted` envelope (the pre-cutover producer shape) and a
//!    legacy v1 envelope without metadata, plus a v1 `message.created` left in
//!    `to_persist` by the old transfer stage;
//! 2. a real broker stop/restart while accepted events are unacknowledged;
//! 3. the new dual-version consumers draining the v1 backlog;
//! 4. a v2 `message.accepted` published after the new consumers are running;
//! 5. PostgreSQL/Redis/stream/consumer reconciliation.
//!
//! Run with a `nats-server` binary mounted into the test container, for example:
//!
//! ```text
//! docker cp syncwave-s1-20261215-nats-1:/usr/local/bin/nats-server /tmp/nats-server
//! docker run ... -v /tmp/nats-server:/nats-server:ro \
//!   -e SYNCWAVE_TEST_NATS_SERVER_BIN=/nats-server \
//!   ... cargo test -p syncwave-collaboration --features integration \
//!   --test message_event_cutover_integration --locked -- --ignored \
//!   --test-threads=1 --nocapture
//! ```
//!
//! Env files used for the drill: `.env`, `p1-tests.local.env`,
//! `nats-setup.local.env`, `message-seq.local.env`, `message-persist.local.env`
//! and `collaboration.local.env`. The live PostgreSQL/Redis are used; the test
//! creates and, after reconciling, removes only its own room/message fixtures.

use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy, PullConsumer},
    stream::{Config as StreamConfig, DiscardPolicy, RetentionPolicy, StorageType},
    Message as JsMessage,
};
use chrono::Utc;
use futures_util::StreamExt;
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    env,
    fs::{self, OpenOptions},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};
use syncwave_collaboration::{
    message_config::MessageStoreConfig,
    message_metadata::{request_hash_v1, request_hash_v2_from_server, MessageMetadata},
    message_options::ClientMessageFlags,
    message_persist,
    message_pipeline::{
        consumer_for, owner_key, shard_for_room, subject_for, MessageAcceptedData,
        MessageCreatedData, MessageEnvelope, MessageStage, EVENT_MESSAGE_ACCEPTED,
        EVENT_MESSAGE_CREATED, MESSAGE_SCHEMA_VERSION, MESSAGE_SCHEMA_VERSION_V1,
        STREAM_MESSAGE_DLQ, STREAM_MESSAGE_TO_PERSIST, STREAM_MESSAGE_TO_PUSH,
        STREAM_MESSAGE_TO_REDIS,
    },
    message_store::MessageStore,
    message_transfer,
};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::task::JoinHandle;

const TEST_SHARDS: u32 = 18;
const TEST_SHARD: u32 = 16;
const TEST_ID_INSTANCE: u16 = 6396;
const WORKER_ID_INSTANCE: u16 = 6398;
const CONSUMER_ACK_WAIT: Duration = Duration::from_secs(2);
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const WAIT_TIMEOUT: Duration = Duration::from_secs(45);

const REQUIRED_ENV: &[&str] = &[
    "SYNCWAVE_POSTGRES_URL",
    "SYNCWAVE_MESSAGE_REDIS_URL",
    "SYNCWAVE_NATS_SETUP_USER",
    "NATS_SETUP_PASSWORD",
    "SYNCWAVE_MESSAGE_NATS_USER",
    "SYNCWAVE_MESSAGE_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_SEQ_NATS_USER",
    "SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_PERSIST_NATS_USER",
    "SYNCWAVE_MESSAGE_PERSIST_NATS_PASSWORD",
    "NATS_FIXTURE_PASSWORD",
    "NATS_HEALTH_PASSWORD",
    "NATS_OUTBOX_PASSWORD",
    "NATS_REALTIME_PASSWORD",
    "NATS_FILES_PASSWORD",
    "NATS_MESSAGE_API_PASSWORD",
    "NATS_MESSAGE_PUSH_PASSWORD",
];

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required cutover test env {name}"))
}

fn unique(prefix: &str) -> String {
    format!("{prefix}{}", &random_correlation_id()[..18])
}

fn next_id(generator: &IdGenerator) -> SnowflakeId {
    generator.next().expect("test snowflake id")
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
        .unwrap_or_else(|_| panic!("local NATS user {user_env} did not connect"))
}

async fn connect_fixture() -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password("fixture".into(), required("NATS_FIXTURE_PASSWORD"))
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&required("SYNCWAVE_NATS_URL"))
        .await
        .expect("local NATS fixture user did not connect")
}

async fn db_pool() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("real PostgreSQL pool failed")
}

fn nats_server_bin() -> PathBuf {
    if let Ok(explicit) = env::var("SYNCWAVE_TEST_NATS_SERVER_BIN") {
        let path = PathBuf::from(explicit);
        assert!(
            path.is_file(),
            "SYNCWAVE_TEST_NATS_SERVER_BIN does not point to a file"
        );
        return path;
    }
    for candidate in ["/usr/local/bin/nats-server", "/nats-server"] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return path;
        }
    }
    panic!(
        "missing nats-server binary; mount one and set SYNCWAVE_TEST_NATS_SERVER_BIN \
         (for example docker cp syncwave-s1-20261215-nats-1:/usr/local/bin/nats-server /tmp/nats-server)"
    );
}

/// Real NATS server with the repository account config and an isolated file
/// store. The process is owned by this test; stopping it is a real broker
/// shutdown, unlike stopping a consumer or worker task.
struct LocalNats {
    binary: PathBuf,
    version: String,
    port: u16,
    root: PathBuf,
    config: PathBuf,
    log: PathBuf,
    child: Option<Child>,
}

impl LocalNats {
    fn new() -> Self {
        let binary = nats_server_bin();
        let version = Command::new(&binary)
            .arg("--version")
            .output()
            .expect("run nats-server --version");
        assert!(
            version.status.success(),
            "nats-server --version failed: {}",
            String::from_utf8_lossy(&version.stderr)
        );
        let version = String::from_utf8_lossy(&version.stdout).trim().to_string();
        let root = env::temp_dir().join(format!(
            "syncwave-message-cutover-{}",
            random_correlation_id()
        ));
        fs::create_dir_all(&root).expect("create local NATS temp directory");

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("reserve local NATS port");
        let port = listener.local_addr().expect("local port").port();
        drop(listener);

        let base_config =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/compose/nats.conf");
        let text = fs::read_to_string(&base_config).expect("read repository nats.conf");
        assert_eq!(
            text.matches("port: 4222").count(),
            1,
            "repository nats.conf must have exactly one port line"
        );
        assert_eq!(
            text.matches("/data/jetstream").count(),
            1,
            "repository nats.conf must have exactly one JetStream store_dir"
        );
        let store = root.join("jetstream");
        fs::create_dir_all(&store).expect("create local NATS JetStream directory");
        let config_text = text
            .replacen("port: 4222", &format!("port: {port}"), 1)
            .replace("/data/jetstream", &store.to_string_lossy());
        let config = root.join("nats.conf");
        fs::write(&config, config_text).expect("write local nats.conf");

        let log = root.join("nats.log");
        Self {
            binary,
            version,
            port,
            root,
            config,
            log,
            child: None,
        }
    }

    fn url(&self) -> String {
        format!("nats://127.0.0.1:{}", self.port)
    }

    fn start(&mut self) {
        let stdout = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)
            .expect("open local nats.log");
        let stderr = stdout.try_clone().expect("clone local nats.log");
        let child = Command::new(&self.binary)
            .arg("--config")
            .arg(&self.config)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr))
            .spawn()
            .expect("start local real nats-server");
        self.child = Some(child);
    }

    async fn wait_ready(&mut self) {
        let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
        loop {
            if let Some(child) = self.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    panic!(
                        "nats-server exited before readiness ({status}):\n{}",
                        self.tail_log()
                    );
                }
            }
            if tokio::net::TcpStream::connect(("127.0.0.1", self.port))
                .await
                .is_ok()
            {
                tokio::time::sleep(Duration::from_millis(200)).await;
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "nats-server did not become ready on port {}:\n{}",
                self.port,
                self.tail_log()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn stop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let pid = child.id();
        let _ = Command::new("bash")
            .arg("-c")
            .arg(format!("kill -TERM {pid}"))
            .status();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
            }
        }
    }

    async fn restart(&mut self) {
        self.stop();
        self.start();
        self.wait_ready().await;
    }

    fn tail_log(&self) -> String {
        let text = fs::read_to_string(&self.log).unwrap_or_default();
        text.lines()
            .rev()
            .take(30)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Drop for LocalNats {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
        }
    }
}

fn message_stream_config(
    name: &str,
    subjects: Vec<String>,
    max_bytes: i64,
    max_age: Duration,
) -> StreamConfig {
    StreamConfig {
        name: name.to_string(),
        subjects,
        retention: RetentionPolicy::WorkQueue,
        discard: DiscardPolicy::New,
        storage: StorageType::File,
        max_bytes,
        max_age,
        max_message_size: 256 * 1024,
        duplicate_window: Duration::from_secs(120),
        ..Default::default()
    }
}

async fn create_message_streams(js: &jetstream::Context) {
    let day = Duration::from_secs(24 * 60 * 60);
    for (name, subjects, max_bytes, max_age) in [
        (
            STREAM_MESSAGE_TO_REDIS,
            vec!["events.message.to_redis.>".to_string()],
            256 * 1024 * 1024,
            7 * day,
        ),
        (
            STREAM_MESSAGE_TO_PUSH,
            vec!["events.message.to_push.>".to_string()],
            256 * 1024 * 1024,
            7 * day,
        ),
        (
            STREAM_MESSAGE_TO_PERSIST,
            vec!["events.message.to_persist.>".to_string()],
            256 * 1024 * 1024,
            7 * day,
        ),
        (
            STREAM_MESSAGE_DLQ,
            vec!["events.message.dlq.>".to_string()],
            128 * 1024 * 1024,
            30 * day,
        ),
    ] {
        js.create_stream(message_stream_config(name, subjects, max_bytes, max_age))
            .await
            .unwrap_or_else(|error| panic!("create local stream {name} failed: {error}"));
    }
}

async fn create_test_consumers(js: &jetstream::Context) {
    for stage in [MessageStage::Seq, MessageStage::Push, MessageStage::Persist] {
        let stream = js
            .get_stream(stage.stream())
            .await
            .unwrap_or_else(|_| panic!("local stream {} missing", stage.stream()));
        let name = consumer_for(stage, TEST_SHARD);
        let config = pull::Config {
            durable_name: Some(name.clone()),
            ack_policy: AckPolicy::Explicit,
            ack_wait: CONSUMER_ACK_WAIT,
            max_ack_pending: if stage == MessageStage::Seq { 1 } else { 2 },
            max_deliver: -1,
            deliver_policy: DeliverPolicy::All,
            filter_subject: subject_for(stage, TEST_SHARD),
            ..Default::default()
        };
        stream
            .get_or_create_consumer(&name, config)
            .await
            .unwrap_or_else(|error| panic!("create local consumer {name} failed: {error}"));
    }
}

async fn publish_payload(
    js: &jetstream::Context,
    subject: &str,
    nats_msg_id: &str,
    payload: Vec<u8>,
) {
    let mut headers = async_nats::HeaderMap::new();
    headers.insert("Nats-Msg-Id", nats_msg_id.to_string());
    let ack = js
        .publish_with_headers(subject.to_string(), headers, payload.into())
        .await
        .unwrap_or_else(|_| panic!("publish local NATS subject {subject} failed"));
    ack.await
        .unwrap_or_else(|_| panic!("local NATS PubAck for {subject} failed"));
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
            .expect("local NATS fetch request");
        while let Some(item) = batch.next().await {
            collected.push(item.expect("local NATS delivery"));
        }
    }
    collected
}

fn test_metadata() -> MessageMetadata {
    MessageMetadata {
        sender_platform: "test".into(),
        client_format_version: 2,
        ..Default::default()
    }
}

fn accepted_envelope(
    schema_version: u32,
    event_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
    content: &str,
    request_fingerprint_version: u8,
    metadata: MessageMetadata,
    client_flags: ClientMessageFlags,
) -> MessageEnvelope<MessageAcceptedData> {
    let request_hash = if request_fingerprint_version == 1 {
        request_hash_v1("text/plain", content)
    } else {
        request_hash_v2_from_server("text/plain", content, &metadata, client_flags)
    };
    let now = Utc::now();
    MessageEnvelope {
        schema_version,
        event_id,
        event_type: EVENT_MESSAGE_ACCEPTED.to_string(),
        occurred_at: now,
        trace_id: random_correlation_id(),
        data: MessageAcceptedData {
            message_id,
            room_id,
            sender_id,
            client_msg_id: client_msg_id.to_string(),
            request_hash: hex::encode(request_hash),
            content_type: "text/plain".to_string(),
            content: content.to_string(),
            created_at: now,
            room_acl_version: 1,
            sender_membership_epoch: 1,
            request_fingerprint_version,
            client_flags,
            metadata,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn created_envelope(
    event_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: &str,
    content: &str,
    metadata: MessageMetadata,
    client_flags: ClientMessageFlags,
) -> MessageEnvelope<MessageCreatedData> {
    let request_hash = request_hash_v2_from_server("text/plain", content, &metadata, client_flags);
    let now = Utc::now();
    MessageEnvelope {
        schema_version: MESSAGE_SCHEMA_VERSION_V1,
        event_id,
        event_type: EVENT_MESSAGE_CREATED.to_string(),
        occurred_at: now,
        trace_id: random_correlation_id(),
        data: MessageCreatedData {
            message_id,
            room_id,
            room_seq,
            sender_id,
            client_msg_id: client_msg_id.to_string(),
            request_hash: hex::encode(request_hash),
            content_type: "text/plain".to_string(),
            content: content.to_string(),
            message_version: 1,
            created_at: now,
            room_acl_version: 1,
            sender_membership_epoch: 1,
            request_fingerprint_version: 2,
            client_flags,
            metadata,
        },
    }
}

fn room_for_shard(generator: &IdGenerator) -> SnowflakeId {
    for _ in 0..4096 {
        let id = next_id(generator);
        if shard_for_room(id, TEST_SHARDS) == TEST_SHARD {
            return id;
        }
    }
    panic!("could not generate room id for test shard {TEST_SHARD}");
}

async fn seed_room(pool: &PgPool, generator: &IdGenerator, sender_id: SnowflakeId) -> SnowflakeId {
    let room_id = room_for_shard(generator);
    sqlx::query(
        "INSERT INTO rooms (id, type, name, created_by, status, last_activity_at) \
         VALUES ($1, 'group', $2, $3, 'active', now())",
    )
    .bind(room_id)
    .bind(unique("cutover-room-"))
    .bind(sender_id)
    .execute(pool)
    .await
    .expect("insert cutover room fixture");
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES ($1, $2, 1, 'owner', 0, 0)",
    )
    .bind(room_id)
    .bind(sender_id)
    .execute(pool)
    .await
    .expect("insert cutover room member fixture");
    room_id
}

#[derive(sqlx::FromRow)]
struct PersistedMessage {
    room_seq: i64,
    version: i32,
    request_fingerprint_version: i32,
    sender_platform: String,
    content: String,
}

async fn wait_for_message(pool: &PgPool, message_id: SnowflakeId) -> PersistedMessage {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let row: Option<PersistedMessage> = sqlx::query_as(
            "SELECT room_seq, version, request_fingerprint_version, sender_platform, content \
             FROM messages WHERE id = $1",
        )
        .bind(message_id)
        .fetch_optional(pool)
        .await
        .expect("read persisted cutover message");
        if let Some(row) = row {
            return row;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for cutover message {message_id}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn wait_for_stream_empty(js: &jetstream::Context, stream_name: &str) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let messages = js
            .get_stream(stream_name)
            .await
            .unwrap_or_else(|_| panic!("local stream {stream_name} missing"))
            .info()
            .await
            .unwrap_or_else(|_| panic!("local stream {stream_name} info failed"))
            .state
            .messages;
        if messages == 0 {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "local stream {stream_name} still has {messages} messages"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn release_owner_if_present(store: &MessageStore, stage: MessageStage, shard: u32) {
    let key = owner_key(stage, shard);
    if let Ok(Some(owner)) = store.get_raw(&key).await {
        let _ = store.release_owner(stage, shard, owner.trim()).await;
    }
}

async fn wait_for_owner(
    store: &MessageStore,
    stage: MessageStage,
    shard: u32,
    worker_id: &str,
    worker: &mut JoinHandle<Result<(), SafeError>>,
) {
    let key = owner_key(stage, shard);
    let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
    loop {
        if store
            .get_raw(&key)
            .await
            .expect("read message owner key")
            .as_deref()
            == Some(worker_id)
        {
            return;
        }
        if worker.is_finished() {
            panic!("cutover worker {stage:?} exited before acquiring shard {shard}");
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "cutover worker {stage:?} did not acquire shard {shard}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a real nats-server binary mounted at SYNCWAVE_TEST_NATS_SERVER_BIN and live PostgreSQL/Redis"]
async fn v1_backlog_and_v2_switch_survive_real_nats_restart_without_loss() {
    for name in REQUIRED_ENV {
        let _ = required(name);
    }
    let _ = syncwave_platform::telemetry::init();

    let worker_id = unique("cutover-worker-");
    env::set_var("SYNCWAVE_MESSAGE_SHARDS", TEST_SHARDS.to_string());
    env::set_var("SYNCWAVE_MESSAGE_SHARD_START", TEST_SHARD.to_string());
    env::set_var("SYNCWAVE_MESSAGE_SHARD_END", (TEST_SHARD + 1).to_string());
    env::set_var("SYNCWAVE_MESSAGE_WORKER_ID", &worker_id);
    env::set_var(
        "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
        WORKER_ID_INSTANCE.to_string(),
    );

    let pool = db_pool().await;
    let store = MessageStore::from_env(
        "collaboration",
        MessageStoreConfig::from_env().expect("message store config"),
    )
    .expect("message store");
    store.ping().await.expect("real Redis ping");
    for stage in [MessageStage::Seq, MessageStage::Persist] {
        release_owner_if_present(&store, stage, TEST_SHARD).await;
    }

    let generator =
        IdGenerator::new(IdNamespace::Test, TEST_ID_INSTANCE).expect("test snowflake generator");
    let sender_id = next_id(&generator);
    let room_v1 = seed_room(&pool, &generator, sender_id).await;
    let room_v1_plain = seed_room(&pool, &generator, sender_id).await;
    let room_v2 = seed_room(&pool, &generator, sender_id).await;
    let room_backlog = seed_room(&pool, &generator, sender_id).await;
    for room_id in [room_v1, room_v1_plain, room_v2, room_backlog] {
        store
            .initialize_sequence(room_id)
            .await
            .expect("initialize test room sequence");
    }

    let message_v1 = next_id(&generator);
    let event_v1 = next_id(&generator);
    let message_v1_plain = next_id(&generator);
    let event_v1_plain = next_id(&generator);
    let message_v2 = next_id(&generator);
    let event_v2 = next_id(&generator);
    let message_backlog = next_id(&generator);
    let event_backlog = next_id(&generator);

    let seed_owner = "cutover-prepare-fixture";
    assert!(store
        .acquire_owner(MessageStage::Seq, TEST_SHARD, seed_owner)
        .await
        .unwrap());
    let prepared_backlog = store
        .prepare_sequence(
            room_backlog,
            message_backlog,
            event_backlog,
            TEST_SHARD,
            seed_owner,
        )
        .await
        .expect("seed pre-cutover prepared sequence");
    assert_eq!(prepared_backlog.room_seq, 1);
    assert!(store
        .release_owner(MessageStage::Seq, TEST_SHARD, seed_owner)
        .await
        .unwrap());

    let flags = ClientMessageFlags::default();
    let v1_event = accepted_envelope(
        MESSAGE_SCHEMA_VERSION_V1,
        event_v1,
        message_v1,
        room_v1,
        sender_id,
        &unique("cutover-v1-"),
        "v1 accepted before cutover",
        2,
        test_metadata(),
        flags,
    );
    let v1_plain_event = accepted_envelope(
        MESSAGE_SCHEMA_VERSION_V1,
        event_v1_plain,
        message_v1_plain,
        room_v1_plain,
        sender_id,
        &unique("cutover-v1-plain-"),
        "v1 legacy accepted before cutover",
        1,
        MessageMetadata::default(),
        flags,
    );
    let mut v1_plain_json =
        serde_json::to_value(&v1_plain_event).expect("serialize v1 plain accepted");
    let v1_plain_data = v1_plain_json["data"]
        .as_object_mut()
        .expect("v1 plain accepted data object");
    v1_plain_data.remove("metadata");
    v1_plain_data.remove("client_flags");
    v1_plain_data.remove("request_fingerprint_version");
    let v2_event = accepted_envelope(
        MESSAGE_SCHEMA_VERSION,
        event_v2,
        message_v2,
        room_v2,
        sender_id,
        &unique("cutover-v2-"),
        "v2 accepted after consumer switch",
        2,
        test_metadata(),
        flags,
    );
    let backlog_event = created_envelope(
        event_backlog,
        message_backlog,
        room_backlog,
        prepared_backlog.room_seq,
        sender_id,
        &unique("cutover-backlog-"),
        "v1 created backlog in to_persist",
        test_metadata(),
        flags,
    );

    // Start the isolated real broker and create the production message streams
    // and per-shard durable consumers.
    let mut nats = LocalNats::new();
    nats.start();
    nats.wait_ready().await;
    env::set_var("SYNCWAVE_NATS_URL", nats.url());
    println!("local_nats_version={}", nats.version);
    println!("local_nats_port={}", nats.port);

    let setup_client = connect_user("SYNCWAVE_NATS_SETUP_USER", "NATS_SETUP_PASSWORD").await;
    let setup_js = jetstream::new(setup_client);
    create_message_streams(&setup_js).await;
    create_test_consumers(&setup_js).await;

    // Phase 1: the old producers' queue contents exist before the switch.
    {
        let api_client = connect_user(
            "SYNCWAVE_MESSAGE_NATS_USER",
            "SYNCWAVE_MESSAGE_NATS_PASSWORD",
        )
        .await;
        let api_js = jetstream::new(api_client);
        publish_payload(
            &api_js,
            &subject_for(MessageStage::Seq, TEST_SHARD),
            &message_v1.to_string(),
            serde_json::to_vec(&v1_event).expect("serialize v1 accepted"),
        )
        .await;
        publish_payload(
            &api_js,
            &subject_for(MessageStage::Seq, TEST_SHARD),
            &message_v1_plain.to_string(),
            serde_json::to_vec(&v1_plain_json).expect("serialize v1 plain accepted"),
        )
        .await;
        let seq_client = connect_user(
            "SYNCWAVE_MESSAGE_SEQ_NATS_USER",
            "SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD",
        )
        .await;
        let seq_js = jetstream::new(seq_client);
        publish_payload(
            &seq_js,
            &subject_for(MessageStage::Persist, TEST_SHARD),
            &message_backlog.to_string(),
            serde_json::to_vec(&backlog_event).expect("serialize v1 created backlog"),
        )
        .await;
    }

    // Take the first delivery without ACKing. The pending item and the
    // following buffered inputs must survive the real restart.
    {
        let stream = setup_js
            .get_stream(STREAM_MESSAGE_TO_REDIS)
            .await
            .expect("to_redis stream");
        let consumer = stream
            .get_consumer::<pull::Config>(&consumer_for(MessageStage::Seq, TEST_SHARD))
            .await
            .expect("message-seq test consumer");
        let first = fetch_messages(&consumer, 1, Duration::from_secs(10)).await;
        assert_eq!(first.len(), 1, "first v1 accepted event delivered once");
        assert!(first
            .iter()
            .all(|message| message.info().expect("message info").delivered == 1));
        drop(first);
    }

    drop(setup_js);

    // Phase 2: real broker shutdown and restart with the same JetStream store.
    nats.restart().await;
    println!("nats_broker_restarts=1");

    // Fresh clients after the broker restart. The durable consumers and the
    // unacknowledged messages must still be present.
    let setup_client = connect_user("SYNCWAVE_NATS_SETUP_USER", "NATS_SETUP_PASSWORD").await;
    let setup_js = jetstream::new(setup_client);
    {
        let stream = setup_js
            .get_stream(STREAM_MESSAGE_TO_REDIS)
            .await
            .expect("recovered to_redis stream");
        let consumer = stream
            .get_consumer::<pull::Config>(&consumer_for(MessageStage::Seq, TEST_SHARD))
            .await
            .expect("recovered message-seq test consumer");
        let redelivered = fetch_messages(&consumer, 1, Duration::from_secs(15)).await;
        assert_eq!(redelivered.len(), 1, "redelivery after broker restart");
        assert!(redelivered
            .iter()
            .all(|message| message.info().expect("message info").delivered >= 2));
        drop(redelivered);
    }

    // Phase 3: start the new dual-version msgtransfer and msgpersist workers.
    let mut transfer = tokio::spawn(async move {
        let result = message_transfer::run().await;
        if let Err(error) = &result {
            tracing::error!(code = "cutover_transfer_failed", reason = error.0);
        }
        result
    });
    let mut persist = tokio::spawn(async move {
        let result = message_persist::run().await;
        if let Err(error) = &result {
            tracing::error!(code = "cutover_persist_failed", reason = error.0);
        }
        result
    });
    wait_for_owner(
        &store,
        MessageStage::Seq,
        TEST_SHARD,
        &worker_id,
        &mut transfer,
    )
    .await;
    wait_for_owner(
        &store,
        MessageStage::Persist,
        TEST_SHARD,
        &worker_id,
        &mut persist,
    )
    .await;

    let row_v1 = wait_for_message(&pool, message_v1).await;
    let row_v1_plain = wait_for_message(&pool, message_v1_plain).await;
    let row_backlog = wait_for_message(&pool, message_backlog).await;
    assert_eq!(row_v1.room_seq, 1);
    assert_eq!(row_v1.version, 1);
    assert_eq!(row_v1.request_fingerprint_version, 2);
    assert_eq!(row_v1.sender_platform, "test");
    assert_eq!(row_v1.content, "v1 accepted before cutover");
    assert_eq!(row_v1_plain.room_seq, 1);
    assert_eq!(row_v1_plain.request_fingerprint_version, 1);
    assert_eq!(row_v1_plain.sender_platform, "unknown");
    assert_eq!(row_v1_plain.content, "v1 legacy accepted before cutover");
    assert_eq!(row_backlog.room_seq, 1);
    assert_eq!(row_backlog.request_fingerprint_version, 2);
    assert_eq!(row_backlog.content, "v1 created backlog in to_persist");

    // Phase 4: new producer format published after the new consumers are up.
    {
        let api_client = connect_user(
            "SYNCWAVE_MESSAGE_NATS_USER",
            "SYNCWAVE_MESSAGE_NATS_PASSWORD",
        )
        .await;
        let api_js = jetstream::new(api_client);
        publish_payload(
            &api_js,
            &subject_for(MessageStage::Seq, TEST_SHARD),
            &message_v2.to_string(),
            serde_json::to_vec(&v2_event).expect("serialize v2 accepted"),
        )
        .await;
    }
    let row_v2 = wait_for_message(&pool, message_v2).await;
    assert_eq!(row_v2.room_seq, 1);
    assert_eq!(row_v2.version, 1);
    assert_eq!(row_v2.request_fingerprint_version, 2);
    assert_eq!(row_v2.sender_platform, "test");
    assert_eq!(row_v2.content, "v2 accepted after consumer switch");

    // Phase 5: inspect the produced v2 created events on to_push. There is no
    // push worker in this drill, so the new consumer is the only reader and we
    // can ACK these test events after checking their wire schema.
    let expected_push_ids = [message_v1, message_v1_plain, message_v2];
    {
        let fixture_client = connect_fixture().await;
        let fixture_js = jetstream::new(fixture_client);
        let push_stream = fixture_js
            .get_stream(STREAM_MESSAGE_TO_PUSH)
            .await
            .expect("to_push stream");
        let push_consumer = push_stream
            .get_consumer::<pull::Config>(&consumer_for(MessageStage::Push, TEST_SHARD))
            .await
            .expect("message-push test consumer");
        let mut pushed_ids = Vec::new();
        let mut v2_created = 0usize;
        // The production push consumer deliberately has max_ack_pending=2.
        // Fetch/ACK one event at a time so a deliberately unacknowledged batch
        // cannot be redelivered ahead of the third created event.
        for _ in 0..3 {
            let pushed = fetch_messages(&push_consumer, 1, WAIT_TIMEOUT).await;
            assert_eq!(pushed.len(), 1, "one created event per accepted message");
            let message = pushed.into_iter().next().expect("pushed event");
            let envelope: MessageEnvelope<MessageCreatedData> =
                serde_json::from_slice(&message.payload).expect("created output JSON");
            assert_eq!(envelope.event_type, EVENT_MESSAGE_CREATED);
            assert_eq!(envelope.schema_version, MESSAGE_SCHEMA_VERSION);
            assert!(envelope.schema_version != MESSAGE_SCHEMA_VERSION_V1);
            v2_created += 1;
            pushed_ids.push(envelope.data.message_id);
            message.ack().await.expect("ack cutover to_push event");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(v2_created, 3);
        pushed_ids.sort_unstable_by_key(|id| id.get());
        let mut expected = expected_push_ids.to_vec();
        expected.sort_unstable_by_key(|id| id.get());
        assert_eq!(pushed_ids, expected);
    }

    // Reconciliation: no extra messages, each room/event/search task exists,
    // and every routed stream is fully acknowledged.
    for (room_id, message_id) in [
        (room_v1, message_v1),
        (room_v1_plain, message_v1_plain),
        (room_v2, message_v2),
        (room_backlog, message_backlog),
    ] {
        let row_count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .expect("reconcile room message count");
        assert_eq!(row_count, 1, "room {room_id} has {row_count} messages");
        let tasks: Vec<(i32, String)> = sqlx::query_as(
            "SELECT message_version, operation FROM message_search_tasks \
             WHERE message_id = $1",
        )
        .bind(message_id)
        .fetch_all(&pool)
        .await
        .expect("reconcile search task");
        assert_eq!(tasks, vec![(1, "upsert".to_string())]);
        let event_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM room_events WHERE room_id = $1 AND message_id = $2 \
             AND event_type = 'message.created'",
        )
        .bind(room_id)
        .bind(message_id)
        .fetch_one(&pool)
        .await
        .expect("reconcile room event");
        assert_eq!(event_count, 1);
        let last_seq: i64 = sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .expect("reconcile room last_seq");
        assert_eq!(last_seq, 1);
        assert_eq!(
            store
                .current_sequence(room_id)
                .await
                .expect("reconcile Redis sequence"),
            1
        );
    }

    for stream_name in [
        STREAM_MESSAGE_TO_REDIS,
        STREAM_MESSAGE_TO_PUSH,
        STREAM_MESSAGE_TO_PERSIST,
        STREAM_MESSAGE_DLQ,
    ] {
        wait_for_stream_empty(&setup_js, stream_name).await;
    }

    // No old producer/consumer messages were lost: two v1 accepted events and
    // one v1 created backlog message survived, and the v2 event produced after
    // cutover reconciled to the same PostgreSQL facts.
    println!(
        "message event cutover real test: nats_broker_restarts=1, v1_accepted=2, v2_accepted=1, v1_created_backlog=1, persisted=4, to_push_v2=3, dlq=0, brokers={}",
        nats.version
    );

    transfer.abort();
    let _ = transfer.await;
    persist.abort();
    let _ = persist.await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    for (stage, shard) in [
        (MessageStage::Seq, TEST_SHARD),
        (MessageStage::Persist, TEST_SHARD),
    ] {
        let _ = store.release_owner(stage, shard, &worker_id).await;
        let owner = store
            .get_raw(&owner_key(stage, shard))
            .await
            .expect("read owner during cutover cleanup");
        assert!(
            owner.is_none(),
            "cutover owner key left for {stage:?} shard {shard}"
        );
    }

    // The drill has no Files references, so its PG/Redis fixtures can be
    // removed after reconciliation. Consumers and the broker belong to this
    // isolated test process and are stopped below.
    for message_id in [message_v1, message_v1_plain, message_v2, message_backlog] {
        sqlx::query("DELETE FROM message_search_tasks WHERE message_id = $1")
            .bind(message_id)
            .execute(&pool)
            .await
            .expect("delete cutover search task fixture");
    }
    for room_id in [room_v1, room_v1_plain, room_v2, room_backlog] {
        sqlx::query("DELETE FROM room_events WHERE room_id = $1")
            .bind(room_id)
            .execute(&pool)
            .await
            .expect("delete cutover room event fixture");
        sqlx::query("DELETE FROM messages WHERE room_id = $1")
            .bind(room_id)
            .execute(&pool)
            .await
            .expect("delete cutover message fixture");
        sqlx::query("DELETE FROM room_members WHERE room_id = $1")
            .bind(room_id)
            .execute(&pool)
            .await
            .expect("delete cutover room member fixture");
        sqlx::query("DELETE FROM rooms WHERE id = $1")
            .bind(room_id)
            .execute(&pool)
            .await
            .expect("delete cutover room fixture");
        let current = store
            .current_sequence(room_id)
            .await
            .expect("read cutover Redis sequence before cleanup");
        assert!(
            store
                .delete_exact(&MessageStore::sequence_key(room_id), &current.to_string())
                .await
                .expect("delete cutover Redis sequence"),
            "cutover Redis sequence could not be deleted"
        );
    }

    drop(setup_js);
    nats.stop();
    fs::remove_dir_all(&nats.root).expect("remove local NATS temporary store");
}
