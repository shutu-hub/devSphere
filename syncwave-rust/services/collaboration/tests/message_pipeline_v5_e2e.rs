//! Task 3.9: real v5 message-pipeline end-to-end coverage and performance baseline.
//!
//! This test runs the real Collaboration HTTP server, `collaboration-msgtransfer`,
//! `collaboration-msgpersist`, `realtime-push` and two `realtime-gateway`
//! processes against the project's real PostgreSQL, Redis, NATS JetStream,
//! Identity, Files and live network. It starts at the public HTTP acceptance
//! endpoint, then verifies the Redis sequence / JetStream fan-out / PostgreSQL
//! persistence and the v5 WebSocket output for real users and rooms.
//!
//! Preconditions (local project environment, not mocks):
//! - the process runs inside the `syncwave-s1-*` Docker network with the
//!   workspace and `/workspace/target` mounted;
//! - `cargo build --workspace --bins --locked` was run first so the realtime
//!   binaries exist next to this integration-test executable;
//! - the local `syncwave-rust/*.local.env` files contain the current service
//!   configuration; the test reads those files directly and never prints values;
//! - live Identity/Files/NATS/Redis/PostgreSQL are running;
//! - `SYNCWAVE_MESSAGE_SHARDS` for this test is 32. The live applications use
//!   16 shards; test-only shards 16..32 are not consumed by the running 0..16
//!   workers. The test must never be pointed at a stack with overlapping live
//!   shards.
//!
//! Run:
//! `cargo test -p syncwave-collaboration --features integration --test
//! message_pipeline_v5_e2e --locked -- --ignored --test-threads=1 --nocapture`
//! Optional environment variables: `SYNCWAVE_E2E_SAMPLES` (default 1000 per
//! workload/tier) and `SYNCWAVE_E2E_REPORT_PATH`.

use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy},
};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use chrono::{DateTime, Utc};
use futures_util::{SinkExt, StreamExt};
use redis::aio::MultiplexedConnection;
use reqwest::StatusCode;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, FromRow, PgPool};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    env,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_collaboration::{
    message_metadata::{MessageMetadata, OfflinePushInfo},
    message_options::{ClientMessageFlags, MessageOptions},
    message_pipeline::{
        consumer_for, dlq_subject_for, owner_key, shard_for_room, subject_for, MessageAcceptedData,
        MessageEnvelope, MessageStage, STREAM_MESSAGE_DLQ,
    },
    message_store::MessageStore,
};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::{JoinHandle, JoinSet},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        client::IntoClientRequest, http::HeaderValue, Error as WsError, Message as WsMessage,
    },
};
use url::Url;

const TOTAL_SHARDS: u32 = 32;
const LIVE_WORKER_SHARDS: u32 = 16;
const TEST_SHARD_START: u32 = 16;
const TEST_SHARD_END: u32 = 32;
const TARGET_ROOMS: usize = 10;
const DEFAULT_SAMPLES: usize = 1000;
const CONCURRENCY_TIERS: [usize; 3] = [1, 5, 10];

const READY_TIMEOUT: Duration = Duration::from_secs(30);
const OWNER_TIMEOUT: Duration = Duration::from_secs(45);
const FRAME_TIMEOUT: Duration = Duration::from_secs(60);
const DB_TIMEOUT: Duration = Duration::from_secs(60);
const OBSERVER_TIMEOUT: Duration = Duration::from_secs(180);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const ACK_PROXY_TIMEOUT: Duration = Duration::from_secs(15);
const NATS_STREAM_MAX_MESSAGE_SIZE: usize = 512 * 1024;
const WS_FRAME_LIMIT_BYTES: usize = 512 * 1024;
const _: () = assert!(
    TEST_SHARD_START >= LIVE_WORKER_SHARDS && TEST_SHARD_END <= TOTAL_SHARDS,
    "test shards must not overlap the live worker shard range"
);

const IDENTITY_PASSWORD: &str = "correct horse battery";
const PNG_1X1_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
const FIXTURE_OPTIONS: &str = include_str!("../../../tests/fixture/message_options_matrix.json");

const SERVER_SNOWFLAKE_INSTANCE: u16 = 6411;
const PERSIST_SNOWFLAKE_INSTANCE: u16 = 6414;
const GATEWAY_A_SNOWFLAKE_INSTANCE: u16 = 6412;
const GATEWAY_B_SNOWFLAKE_INSTANCE: u16 = 6413;

const CREATED_DATA_KEYS: [&str; 11] = [
    "client_msg_id",
    "content",
    "content_type",
    "created_at",
    "message_id",
    "message_version",
    "metadata",
    "room_acl_version",
    "room_id",
    "room_seq",
    "sender_id",
];
const EPHEMERAL_DATA_KEYS: [&str; 9] = [
    "client_msg_id",
    "content",
    "content_type",
    "created_at",
    "message_id",
    "metadata",
    "room_acl_version",
    "room_id",
    "sender_id",
];
const SERVER_METADATA_KEYS: [&str; 8] = [
    "at_all",
    "at_user_id_list",
    "attached_info",
    "client_format_version",
    "ex",
    "offline_push_info",
    "options",
    "sender_platform",
];
const OPTION_KEYS: [&str; 11] = [
    "is_conversation_update",
    "is_history",
    "is_not_notification",
    "is_not_private",
    "is_offline_push",
    "is_persistent",
    "is_reaction_from_cache",
    "is_send_msg",
    "is_sender_conversation_update",
    "is_sender_sync",
    "is_unread_count",
];

#[derive(Clone, Debug)]
struct TestUser {
    id: SnowflakeId,
    tokens: [String; 2],
}

#[derive(Clone, Copy, Debug)]
struct TestRoom {
    id: SnowflakeId,
    shard: u32,
}

#[derive(Clone, Debug)]
struct ExpectedMetadata {
    options: Value,
    at_user_id_list: Vec<i64>,
    at_all: bool,
    attached_info: String,
    ex: String,
    offline_push_info: Value,
    client_format_version: i32,
}

impl ExpectedMetadata {
    fn defaults(options: Value) -> Self {
        Self {
            options,
            at_user_id_list: Vec::new(),
            at_all: false,
            attached_info: String::new(),
            ex: String::new(),
            offline_push_info: Value::Null,
            client_format_version: 1,
        }
    }
}

#[derive(Clone, Debug)]
struct AcceptedRecord {
    message_id: SnowflakeId,
    created_at: DateTime<Utc>,
    room_id: SnowflakeId,
    accepted_ms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Workload {
    Persistent,
    Ephemeral,
}

impl Workload {
    fn name(self) -> &'static str {
        match self {
            Self::Persistent => "persistent_text",
            Self::Ephemeral => "ephemeral_custom",
        }
    }

    fn event_type(self) -> &'static str {
        match self {
            Self::Persistent => "message.created",
            Self::Ephemeral => "message.ephemeral",
        }
    }

    fn short(self) -> &'static str {
        match self {
            Self::Persistent => "p",
            Self::Ephemeral => "e",
        }
    }
}

#[derive(Debug, FromRow)]
struct PersistedMessage {
    id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    client_msg_id: String,
    content_type: String,
    content: String,
    sender_platform: String,
    options: Value,
    at_user_id_list: Vec<i64>,
    at_all: bool,
    attached_info: String,
    ex: String,
    offline_push_info: Option<Value>,
    client_format_version: i32,
    request_fingerprint_version: i32,
    created_at: DateTime<Utc>,
}

#[derive(Clone, Debug)]
struct FrameRecord {
    count: usize,
    value: Value,
    first_seen: DateTime<Utc>,
    raw_bytes: usize,
}

#[derive(Clone, Default)]
struct FrameStore {
    inner: Arc<Mutex<HashMap<String, FrameRecord>>>,
}

impl FrameStore {
    fn record(
        &self,
        event_type: &str,
        message_id: &str,
        value: Value,
        at: DateTime<Utc>,
        raw_bytes: usize,
    ) {
        let key = format!("{event_type}:{message_id}");
        let mut inner = self.inner.lock().expect("frame store lock");
        match inner.get_mut(&key) {
            Some(record) => record.count += 1,
            None => {
                inner.insert(
                    key,
                    FrameRecord {
                        count: 1,
                        value,
                        first_seen: at,
                        raw_bytes,
                    },
                );
            }
        }
    }

    fn count(&self, event_type: &str, message_id: &str) -> usize {
        let key = format!("{event_type}:{message_id}");
        self.inner
            .lock()
            .expect("frame store lock")
            .get(&key)
            .map_or(0, |record| record.count)
    }

    fn get(&self, event_type: &str, message_id: &str) -> Option<FrameRecord> {
        let key = format!("{event_type}:{message_id}");
        self.inner
            .lock()
            .expect("frame store lock")
            .get(&key)
            .cloned()
    }

    fn count_many(&self, event_type: &str, message_ids: &[SnowflakeId]) -> usize {
        let inner = self.inner.lock().expect("frame store lock");
        message_ids
            .iter()
            .filter(|message_id| {
                inner
                    .get(&format!("{event_type}:{message_id}"))
                    .is_some_and(|record| record.count > 0)
            })
            .count()
    }

    fn total_count(&self, event_type: &str, message_ids: &[SnowflakeId]) -> usize {
        let inner = self.inner.lock().expect("frame store lock");
        message_ids
            .iter()
            .map(|message_id| {
                inner
                    .get(&format!("{event_type}:{message_id}"))
                    .map_or(0, |record| record.count)
            })
            .sum()
    }
}

struct WsClient {
    label: String,
    frames: FrameStore,
    task: JoinHandle<()>,
}

impl Drop for WsClient {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct ChildProcess {
    label: String,
    child: Option<Child>,
}

impl ChildProcess {
    fn spawn(
        label: impl Into<String>,
        binary: impl AsRef<Path>,
        env_map: &BTreeMap<String, String>,
    ) -> Self {
        let label = label.into();
        let binary = binary.as_ref();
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
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label} ({}) failed: {error}", binary.display()));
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
                    "{} exited before the pipeline test completed: {status}",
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

impl Drop for ChildProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Serialize)]
struct LatencyStats {
    samples: usize,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    min_ms: f64,
    max_ms: f64,
}

impl LatencyStats {
    fn from_millis(values: &[f64]) -> Self {
        assert!(
            !values.is_empty(),
            "latency stats require at least one sample"
        );
        let mut sorted: Vec<f64> = values.iter().copied().map(|value| value.max(0.0)).collect();
        sorted.sort_by(|left, right| left.total_cmp(right));
        Self {
            samples: sorted.len(),
            p50_ms: percentile(&sorted, 50.0),
            p95_ms: percentile(&sorted, 95.0),
            p99_ms: percentile(&sorted, 99.0),
            min_ms: round_ms(sorted[0]),
            max_ms: round_ms(*sorted.last().expect("non-empty sorted samples")),
        }
    }
}

#[derive(Serialize)]
struct PhaseReport {
    workload: &'static str,
    concurrency: usize,
    samples: usize,
    accepted: usize,
    failures: usize,
    accept_ms: LatencyStats,
    push_ms: LatencyStats,
    persist_ms: Option<LatencyStats>,
    accept_elapsed_ms: f64,
    phase_elapsed_ms: f64,
    accept_throughput_per_s: f64,
}

#[derive(Default, Serialize)]
struct FunctionalSummary {
    text_group_option_combinations: usize,
    persistent_messages: usize,
    ephemeral_messages: usize,
    message_types: Vec<String>,
    idempotent_persistent_retries: usize,
    idempotent_ephemeral_retries: usize,
    conflicts: usize,
    invalid_requests_rejected: usize,
    ack_loss_retries: usize,
}

#[derive(Serialize)]
struct RunReport {
    generated_at: DateTime<Utc>,
    topology: Value,
    functional: FunctionalSummary,
    phases: Vec<PhaseReport>,
    boundary: Value,
    notes: Value,
}

struct PersistPending {
    message_id: SnowflakeId,
    created_at: DateTime<Utc>,
}

struct PersistObservation {
    message_id: SnowflakeId,
    latency_ms: f64,
}

fn round_ms(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn percentile(sorted: &[f64], percentile: f64) -> f64 {
    let position = ((percentile / 100.0) * sorted.len() as f64).ceil() as usize;
    let index = position.saturating_sub(1).min(sorted.len() - 1);
    round_ms(sorted[index])
}

fn rust_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_env(files: &[&str]) -> BTreeMap<String, String> {
    let root = rust_root();
    let mut values = BTreeMap::new();
    for file in files {
        let path = root.join(file);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("read local env file {} failed: {error}", path.display())
        });
        for line in text.lines() {
            let line = line.trim();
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

fn required(env_map: &BTreeMap<String, String>, key: &str) -> String {
    env_map
        .get(key)
        .cloned()
        .unwrap_or_else(|| panic!("missing required local env key {key}"))
}

fn service_env(files: &[&str], overrides: &[(&str, String)]) -> BTreeMap<String, String> {
    let mut values = load_env(files);
    for (key, value) in overrides {
        values.insert((*key).to_owned(), value.clone());
    }
    values
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .expect("bind free loopback port")
        .local_addr()
        .expect("free loopback address")
        .port()
}

fn target_binary(name: &str) -> PathBuf {
    let current = env::current_exe().expect("current integration-test executable");
    let mut directory = current
        .parent()
        .expect("integration-test executable parent")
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
        "missing prebuilt binary {}; run `cargo build --workspace --bins --locked` before this test",
        binary.display()
    );
    binary
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .expect("build real HTTP client")
}

fn snowflake(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake ID must be a JSON string")
        .parse()
        .expect("valid snowflake ID")
}

fn timestamp(value: &Value) -> DateTime<Utc> {
    let text = value.as_str().expect("timestamp must be a JSON string");
    DateTime::parse_from_rfc3339(text)
        .unwrap_or_else(|error| panic!("invalid RFC3339 timestamp {text}: {error}"))
        .with_timezone(&Utc)
}

fn assert_same_created_at(actual: DateTime<Utc>, expected: DateTime<Utc>, label: &str) {
    let delta = actual
        .timestamp_micros()
        .abs_diff(expected.timestamp_micros());
    assert!(
        delta <= 1,
        "{label}: created_at differs by {delta} microseconds"
    );
}

fn sorted_object_keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value
        .as_object()
        .expect("JSON object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

fn assert_object_keys(value: &Value, expected: &[&str], label: &str) {
    let mut expected: Vec<&str> = expected.to_vec();
    expected.sort_unstable();
    let actual = sorted_object_keys(value);
    assert_eq!(actual, expected, "{label} keys");
}

fn expected_options(is_online_only: bool, not_offline_push: bool) -> Value {
    let fixture: Value =
        serde_json::from_str(FIXTURE_OPTIONS).expect("message option fixture JSON");
    let cases = fixture["client_cases"]
        .as_array()
        .expect("client_cases array");
    for case in cases {
        if case["kind"].as_str() == Some("normal")
            && case["private_chat"].as_bool() == Some(false)
            && case["client_flags"]["is_online_only"].as_bool() == Some(is_online_only)
            && case["client_flags"]["not_offline_push"].as_bool() == Some(not_offline_push)
        {
            return case["expected_options"].clone();
        }
    }
    panic!(
        "option fixture has no normal group case for online_only={is_online_only} not_offline_push={not_offline_push}"
    );
}

fn boundary_string(control: bool, len: usize) -> String {
    let unit = if control { '\u{0001}' } else { 'x' };
    unit.to_string().repeat(len)
}

fn boundary_max_metadata(receiver_id: SnowflakeId, control: bool) -> (Value, ExpectedMetadata) {
    let attached_info = boundary_string(control, 4096);
    let ex = boundary_string(control, 4096);
    let offline_push_info = json!({
        "title": boundary_string(control, 256),
        "desc": boundary_string(control, 2048),
        "ex": boundary_string(control, 4096),
        "ios_push_sound": boundary_string(control, 128),
        "ios_badge_count": 1_000_000
    });
    let metadata = json!({
        "at_user_id_list": [receiver_id.to_string()],
        "at_all": false,
        "attached_info": attached_info.clone(),
        "ex": ex.clone(),
        "offline_push_info": offline_push_info.clone(),
        "client_format_version": 2
    });
    let expected = ExpectedMetadata {
        options: expected_options(false, false),
        at_user_id_list: vec![receiver_id.get()],
        at_all: false,
        attached_info,
        ex,
        offline_push_info,
        client_format_version: 2,
    };
    (metadata, expected)
}

fn boundary_wire_metadata(control: bool) -> MessageMetadata {
    MessageMetadata {
        sender_platform: "test".to_owned(),
        options: MessageOptions::user_message_defaults(),
        at_user_id_list: (0..1000)
            .map(|offset| SnowflakeId::from_raw(i64::MAX - offset).expect("boundary snowflake id"))
            .collect(),
        at_all: false,
        attached_info: boundary_string(control, 4096),
        ex: boundary_string(control, 4096),
        offline_push_info: Some(OfflinePushInfo {
            title: boundary_string(control, 256),
            desc: boundary_string(control, 2048),
            ex: boundary_string(control, 4096),
            ios_push_sound: boundary_string(control, 128),
            ios_badge_count: 1_000_000,
        }),
        client_format_version: 2,
    }
}

fn boundary_serialization_sizes() -> Value {
    let fixed_time = DateTime::parse_from_rfc3339("2026-12-18T00:00:00.123456789Z")
        .expect("fixed boundary timestamp")
        .with_timezone(&Utc);
    let event_id = SnowflakeId::from_raw(9_000_000_000).expect("boundary event id");
    let message_id = SnowflakeId::from_raw(9_000_000_001).expect("boundary message id");
    let room_id = SnowflakeId::from_raw(9_000_000_002).expect("boundary room id");
    let sender_id = SnowflakeId::from_raw(9_000_000_003).expect("boundary sender id");
    let mut variants = serde_json::Map::new();
    for (control, name) in [
        (false, "printable_64k_content_plus_max_metadata"),
        (true, "escaped_64k_content_plus_max_metadata"),
    ] {
        let content = boundary_string(control, 65_536);
        let content_bytes = content.len();
        let metadata = boundary_wire_metadata(control);
        let envelope = MessageEnvelope {
            schema_version: 2,
            event_id,
            event_type: "message.accepted".to_owned(),
            occurred_at: fixed_time,
            trace_id: "0".repeat(32),
            data: MessageAcceptedData {
                message_id,
                room_id,
                sender_id,
                client_msg_id: "v5e2e-boundary-serialization".to_owned(),
                request_hash: "0".repeat(64),
                content_type: "text/plain".to_owned(),
                content: content.clone(),
                created_at: fixed_time,
                room_acl_version: 1,
                sender_membership_epoch: 1,
                request_fingerprint_version: 2,
                client_flags: ClientMessageFlags::default(),
                metadata: metadata.clone(),
            },
        };
        let internal_event_bytes =
            serde_json::to_vec(&envelope).expect("serialize boundary accepted event");
        let internal_event_bytes = internal_event_bytes.len();
        let frame = json!({
            "type": "message.created",
            "version": 5,
            "event_id": event_id.to_string(),
            "data": {
                "message_id": message_id.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 1,
                "sender_id": sender_id.to_string(),
                "client_msg_id": "v5e2e-boundary-serialization",
                "message_version": 1,
                "content_type": "text/plain",
                "content": content,
                "created_at": fixed_time,
                "room_acl_version": 1,
                "metadata": serde_json::to_value(&metadata).expect("serialize boundary metadata"),
            }
        });
        let client_frame_bytes =
            serde_json::to_vec(&frame).expect("serialize boundary client frame");
        let client_frame_bytes = client_frame_bytes.len();
        assert!(internal_event_bytes <= NATS_STREAM_MAX_MESSAGE_SIZE);
        assert!(client_frame_bytes <= WS_FRAME_LIMIT_BYTES);
        variants.insert(
            name.to_owned(),
            json!({
                "content_bytes": content_bytes,
                "metadata": {
                    "at_user_id_list_count": 1000,
                    "at_all": false,
                    "attached_info_bytes": 4096,
                    "ex_bytes": 4096,
                    "offline_push_info": {
                        "title_bytes": 256,
                        "desc_bytes": 2048,
                        "ex_bytes": 4096,
                        "ios_push_sound_bytes": 128,
                        "ios_badge_count": 1_000_000
                    },
                    "client_format_version": 2,
                    "metadata_strings_control_escaped": control
                },
                "internal_event_bytes": internal_event_bytes,
                "client_frame_bytes": client_frame_bytes,
                "fits_nats_stream_limit": internal_event_bytes <= NATS_STREAM_MAX_MESSAGE_SIZE,
                "fits_ws_frame_limit": client_frame_bytes <= WS_FRAME_LIMIT_BYTES
            }),
        );
    }
    json!({
        "reference": "computed by serializing the actual Rust message event and WS frame JSON structures; this is a size measurement, not a live-send result",
        "nats_stream_max_message_size_bytes": NATS_STREAM_MAX_MESSAGE_SIZE,
        "ws_frame_limit_bytes": WS_FRAME_LIMIT_BYTES,
        "variants": variants
    })
}

async fn postgres_pool(env_map: &BTreeMap<String, String>) -> PgPool {
    PgPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required(env_map, "SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("connect real collaboration PostgreSQL")
}

async fn http_json(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
    token: Option<&str>,
    body: Option<&Value>,
    label: &str,
    expected: StatusCode,
) -> Value {
    let mut request = client.request(method, url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(body);
    }
    let response = request
        .send()
        .await
        .unwrap_or_else(|error| panic!("{label} request failed: {error}"));
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let value: Value = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).unwrap_or(Value::Null)
    };
    if status != expected {
        let code = value
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("-");
        panic!("{label} failed with HTTP {status} (code {code})");
    }
    value
}

async fn identity_user(client: &reqwest::Client, identity_base: &str, prefix: &str) -> TestUser {
    let base = identity_base.trim_end_matches('/');
    let username = unique(prefix);
    http_json(
        client,
        reqwest::Method::POST,
        &format!("{base}/v1/auth/register"),
        None,
        Some(&json!({"username": username, "password": IDENTITY_PASSWORD})),
        "register identity user",
        StatusCode::CREATED,
    )
    .await;
    let mut tokens = Vec::new();
    let mut user_id = None;
    for session in 1..=2 {
        let login = http_json(
            client,
            reqwest::Method::POST,
            &format!("{base}/v1/auth/login"),
            None,
            Some(&json!({
                "username": username,
                "password": IDENTITY_PASSWORD,
                "device": {
                    "name": format!("{prefix}-session-{session}"),
                    "platform": "test",
                }
            })),
            "login identity user",
            StatusCode::OK,
        )
        .await;
        let session_user = snowflake(&login["user"]["id"]);
        if let Some(existing) = user_id {
            assert_eq!(existing, session_user, "two sessions must use one identity");
        } else {
            user_id = Some(session_user);
        }
        let token = login["access_token"]
            .as_str()
            .expect("login access token string")
            .to_owned();
        tokens.push(token);
    }
    TestUser {
        id: user_id.expect("user id set"),
        tokens: [tokens[0].clone(), tokens[1].clone()],
    }
}

async fn make_friends(
    client: &reqwest::Client,
    server_base: &str,
    requester_token: &str,
    target_token: &str,
    target_id: SnowflakeId,
) {
    let base = server_base.trim_end_matches('/');
    let request = http_json(
        client,
        reqwest::Method::POST,
        &format!("{base}/v1/contacts/requests"),
        Some(requester_token),
        Some(&json!({"target_id": target_id.to_string()})),
        "create friend request",
        StatusCode::CREATED,
    )
    .await;
    let request_id = request["request"]["id"]
        .as_str()
        .expect("friend request id string")
        .to_owned();
    let accepted = http_json(
        client,
        reqwest::Method::POST,
        &format!("{base}/v1/contacts/requests/{request_id}/accept"),
        Some(target_token),
        None,
        "accept friend request",
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        accepted["friendship_created"].as_bool(),
        Some(true),
        "friend request must create the friendship"
    );
}

async fn create_group(
    client: &reqwest::Client,
    server_base: &str,
    token: &str,
    name: &str,
    member: SnowflakeId,
) -> SnowflakeId {
    let base = server_base.trim_end_matches('/');
    let group = http_json(
        client,
        reqwest::Method::POST,
        &format!("{base}/v1/rooms"),
        Some(token),
        Some(&json!({
            "type": "group",
            "name": name,
            "member_ids": [member.to_string()],
        })),
        "create group room",
        StatusCode::CREATED,
    )
    .await;
    snowflake(&group["id"])
}

async fn create_sharded_rooms(
    client: &reqwest::Client,
    server_base: &str,
    token: &str,
    member: SnowflakeId,
) -> Vec<TestRoom> {
    assert!(
        TARGET_ROOMS <= (TEST_SHARD_END - TEST_SHARD_START) as usize,
        "test room target must fit in the test shard range"
    );
    let mut by_shard: BTreeMap<u32, SnowflakeId> = BTreeMap::new();
    let mut attempts = 0usize;
    while by_shard.len() < TARGET_ROOMS {
        attempts += 1;
        assert!(
            attempts <= 512,
            "could not create {TARGET_ROOMS} rooms on distinct test shards in 512 attempts"
        );
        let name = unique("v5e2e-group-");
        let room_id = create_group(client, server_base, token, &name, member).await;
        let shard = shard_for_room(room_id, TOTAL_SHARDS);
        if (TEST_SHARD_START..TEST_SHARD_END).contains(&shard) && !by_shard.contains_key(&shard) {
            by_shard.insert(shard, room_id);
        }
    }
    by_shard
        .into_iter()
        .map(|(shard, id)| TestRoom { id, shard })
        .collect()
}

async fn upload_file(
    client: &reqwest::Client,
    files_base: &str,
    token: &str,
    purpose: &str,
    filename: &str,
    bytes: &[u8],
) -> SnowflakeId {
    let response = client
        .post(format!("{}/v1/files", files_base.trim_end_matches('/')))
        .bearer_auth(token)
        .header("x-syncwave-purpose", purpose)
        .header("x-syncwave-filename", filename)
        .header("content-type", "application/octet-stream")
        .body(bytes.to_vec())
        .send()
        .await
        .unwrap_or_else(|error| panic!("upload real file {filename} failed: {error}"));
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    assert_eq!(
        status,
        StatusCode::CREATED,
        "upload real file {filename} returned HTTP {status}"
    );
    snowflake(&value["id"])
}

async fn add_sticker_favorite(
    client: &reqwest::Client,
    server_base: &str,
    token: &str,
    file_id: SnowflakeId,
) {
    let base = server_base.trim_end_matches('/');
    http_json(
        client,
        reqwest::Method::POST,
        &format!("{base}/v1/stickers/favorites"),
        Some(token),
        Some(&json!({"file_id": file_id.to_string()})),
        "add sticker favorite",
        StatusCode::OK,
    )
    .await;
}

async fn issue_ws_ticket(client: &reqwest::Client, identity_base: &str, token: &str) -> String {
    let base = identity_base.trim_end_matches('/');
    let value = http_json(
        client,
        reqwest::Method::POST,
        &format!("{base}/v1/auth/ws-ticket"),
        Some(token),
        None,
        "issue websocket ticket",
        StatusCode::OK,
    )
    .await;
    let ticket = value["ticket"]
        .as_str()
        .expect("websocket ticket string")
        .to_owned();
    assert!(
        ticket.starts_with("wst2."),
        "real identity ticket must keep the wst2 prefix"
    );
    ticket
}

async fn send_message_timed(
    client: &reqwest::Client,
    server_base: &str,
    token: &str,
    room_id: SnowflakeId,
    body: &Value,
) -> (StatusCode, Value, Duration) {
    let url = format!(
        "{}/v1/rooms/{room_id}/messages",
        server_base.trim_end_matches('/')
    );
    let payload = serde_json::to_vec(body).expect("serialize message body");
    let request = client
        .post(url)
        .bearer_auth(token)
        .header("content-type", "application/json")
        .body(payload);
    let started = Instant::now();
    let response = request.send().await.expect("send real HTTP message");
    let status = response.status();
    let text = response
        .text()
        .await
        .expect("read real HTTP message response");
    let elapsed = started.elapsed();
    let value: Value = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).unwrap_or(Value::Null)
    };
    (status, value, elapsed)
}

fn accepted_from_response(
    status: StatusCode,
    value: &Value,
    room_id: SnowflakeId,
    client_msg_id: &str,
    elapsed: Duration,
) -> AcceptedRecord {
    if status != StatusCode::OK {
        let code = value
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("-");
        panic!("message acceptance failed with HTTP {status} (code {code})");
    }
    assert!(
        value.get("room_seq").is_none(),
        "accepted ACK must not expose room_seq"
    );
    let message_id = snowflake(&value["message_id"]);
    let ack_room = snowflake(&value["room_id"]);
    assert_eq!(ack_room, room_id, "accepted ACK room_id");
    assert_eq!(
        value["client_msg_id"].as_str(),
        Some(client_msg_id),
        "accepted ACK client_msg_id"
    );
    let created_at = timestamp(&value["created_at"]);
    AcceptedRecord {
        message_id,
        created_at,
        room_id,
        accepted_ms: elapsed.as_secs_f64() * 1_000.0,
    }
}

async fn send_accepted(
    client: &reqwest::Client,
    server_base: &str,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
    body: &Value,
) -> AcceptedRecord {
    let (status, value, elapsed) =
        send_message_timed(client, server_base, token, room_id, body).await;
    accepted_from_response(status, &value, room_id, client_msg_id, elapsed)
}

fn message_body(
    client_msg_id: &str,
    content_type: &str,
    content: &str,
    metadata: Option<Value>,
) -> Value {
    let mut body = json!({
        "client_msg_id": client_msg_id,
        "content_type": content_type,
        "content": content,
    });
    if let Some(metadata) = metadata {
        body["metadata"] = metadata;
    }
    body
}

async fn connect_message_redis(env_map: &BTreeMap<String, String>) -> MultiplexedConnection {
    let url = required(env_map, "SYNCWAVE_MESSAGE_REDIS_URL");
    redis::Client::open(url.as_str())
        .expect("open real message Redis client")
        .get_multiplexed_async_connection()
        .await
        .expect("connect real message Redis")
}

async fn redis_exists(connection: &mut MultiplexedConnection, key: &str) -> bool {
    let value: i64 = redis::cmd("EXISTS")
        .arg(key)
        .query_async(connection)
        .await
        .unwrap_or_else(|error| panic!("Redis EXISTS {key} failed: {error}"));
    value == 1
}

async fn redis_delete(connection: &mut MultiplexedConnection, keys: &[String]) {
    for key in keys {
        let _: i64 = redis::cmd("DEL")
            .arg(key)
            .query_async(connection)
            .await
            .unwrap_or_else(|error| panic!("Redis DEL {key} failed: {error}"));
    }
}

async fn redis_sequence(connection: &mut MultiplexedConnection, room_id: SnowflakeId) -> i64 {
    let key = MessageStore::sequence_key(room_id);
    let value: Option<String> = redis::cmd("GET")
        .arg(&key)
        .query_async(connection)
        .await
        .unwrap_or_else(|error| panic!("Redis GET {key} failed: {error}"));
    value
        .unwrap_or_else(|| panic!("room {room_id} has no Redis sequence key"))
        .parse()
        .expect("Redis room sequence is an integer")
}

fn test_owner_keys() -> Vec<String> {
    let mut keys = Vec::new();
    for shard in TEST_SHARD_START..TEST_SHARD_END {
        for stage in [MessageStage::Seq, MessageStage::Push, MessageStage::Persist] {
            keys.push(owner_key(stage, shard));
        }
    }
    keys
}

async fn wait_for_owners(connection: &mut MultiplexedConnection, keys: &[String], label: &str) {
    let deadline = Instant::now() + OWNER_TIMEOUT;
    loop {
        let mut all_present = true;
        for key in keys {
            if !redis_exists(connection, key).await {
                all_present = false;
                break;
            }
        }
        if all_present {
            return;
        }
        if Instant::now() >= deadline {
            panic!("{label} did not acquire all test-shard ownership keys in time");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn connect_setup_nats(env_map: &BTreeMap<String, String>) -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password(
            required(env_map, "SYNCWAVE_NATS_SETUP_USER"),
            required(env_map, "NATS_SETUP_PASSWORD"),
        )
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(10)))
        .connect(&required(env_map, "SYNCWAVE_NATS_URL"))
        .await
        .expect("connect real NATS setup user")
}

fn test_stages() -> [MessageStage; 3] {
    [MessageStage::Seq, MessageStage::Push, MessageStage::Persist]
}

async fn reset_test_stream_state(js: &jetstream::Context) {
    for shard in TEST_SHARD_START..TEST_SHARD_END {
        for stage in test_stages() {
            let stream = js
                .get_stream(stage.stream())
                .await
                .unwrap_or_else(|error| panic!("get {} stream failed: {error}", stage.stream()));
            let name = consumer_for(stage, shard);
            let _ = stream.delete_consumer(&name).await;
        }
    }
    let dlq = js
        .get_stream(STREAM_MESSAGE_DLQ)
        .await
        .expect("get SYNCWAVE_MESSAGE_DLQ stream");
    for shard in TEST_SHARD_START..TEST_SHARD_END {
        for stage in test_stages() {
            let stream = js
                .get_stream(stage.stream())
                .await
                .unwrap_or_else(|error| panic!("get {} stream failed: {error}", stage.stream()));
            let subject = subject_for(stage, shard);
            stream
                .purge()
                .filter(subject.clone())
                .await
                .unwrap_or_else(|error| panic!("purge {subject} failed: {error}"));
            let dlq_subject = dlq_subject_for(stage, shard);
            dlq.purge()
                .filter(dlq_subject.clone())
                .await
                .unwrap_or_else(|error| panic!("purge {dlq_subject} failed: {error}"));
        }
    }
}

async fn create_test_consumers(js: &jetstream::Context) {
    for shard in TEST_SHARD_START..TEST_SHARD_END {
        for stage in test_stages() {
            let stream = js
                .get_stream(stage.stream())
                .await
                .unwrap_or_else(|error| panic!("get {} stream failed: {error}", stage.stream()));
            let name = consumer_for(stage, shard);
            let config = pull::Config {
                durable_name: Some(name.clone()),
                ack_policy: AckPolicy::Explicit,
                ack_wait: Duration::from_secs(30),
                max_ack_pending: 1,
                max_deliver: -1,
                deliver_policy: DeliverPolicy::All,
                filter_subject: subject_for(stage, shard),
                ..Default::default()
            };
            stream
                .get_or_create_consumer(&name, config)
                .await
                .unwrap_or_else(|error| panic!("create test consumer {name} failed: {error}"));
        }
    }
}

async fn assert_test_consumers_absent(js: &jetstream::Context) {
    for shard in TEST_SHARD_START..TEST_SHARD_END {
        for stage in test_stages() {
            let stream = js
                .get_stream(stage.stream())
                .await
                .unwrap_or_else(|error| panic!("get {} stream failed: {error}", stage.stream()));
            let name = consumer_for(stage, shard);
            assert!(
                stream.consumer_info(&name).await.is_err(),
                "test consumer {name} was left behind"
            );
        }
    }
}

async fn fetch_message_by_id(pool: &PgPool, id: SnowflakeId) -> Option<PersistedMessage> {
    sqlx::query_as::<_, PersistedMessage>(
        "SELECT id, room_id, room_seq, sender_id, client_msg_id, content_type, content, \
                sender_platform, options, at_user_id_list, at_all, attached_info, ex, \
                offline_push_info, client_format_version, request_fingerprint_version, created_at \
         FROM messages WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .expect("query persisted message by id")
}

async fn fetch_message_by_key(
    pool: &PgPool,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
) -> Option<PersistedMessage> {
    sqlx::query_as::<_, PersistedMessage>(
        "SELECT id, room_id, room_seq, sender_id, client_msg_id, content_type, content, \
                sender_platform, options, at_user_id_list, at_all, attached_info, ex, \
                offline_push_info, client_format_version, request_fingerprint_version, created_at \
         FROM messages WHERE room_id = $1 AND sender_id = $2 AND client_msg_id = $3",
    )
    .bind(room_id)
    .bind(sender_id)
    .bind(client_msg_id)
    .fetch_optional(pool)
    .await
    .expect("query persisted message by identity")
}

async fn wait_for_message_by_id(pool: &PgPool, message_id: SnowflakeId) -> PersistedMessage {
    let deadline = Instant::now() + DB_TIMEOUT;
    loop {
        if let Some(row) = fetch_message_by_id(pool, message_id).await {
            return row;
        }
        if Instant::now() >= deadline {
            panic!("message {message_id} was not persisted within {DB_TIMEOUT:?}");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn wait_for_message_by_key(
    pool: &PgPool,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
) -> PersistedMessage {
    let deadline = Instant::now() + DB_TIMEOUT;
    loop {
        if let Some(row) = fetch_message_by_key(pool, room_id, sender_id, client_msg_id).await {
            return row;
        }
        if Instant::now() >= deadline {
            panic!("message {client_msg_id} was not persisted within {DB_TIMEOUT:?}");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn message_count_by_ids(pool: &PgPool, ids: &[SnowflakeId]) -> i64 {
    if ids.is_empty() {
        return 0;
    }
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    sqlx::query_scalar("SELECT count(*) FROM messages WHERE id = ANY($1::bigint[])")
        .bind(&raw)
        .fetch_one(pool)
        .await
        .expect("count persisted messages by ids")
}

async fn search_task_count_by_ids(pool: &PgPool, ids: &[SnowflakeId]) -> i64 {
    if ids.is_empty() {
        return 0;
    }
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    sqlx::query_scalar(
        "SELECT count(*) FROM message_search_tasks WHERE message_id = ANY($1::bigint[])",
    )
    .bind(&raw)
    .fetch_one(pool)
    .await
    .expect("count search tasks by ids")
}

async fn message_count_by_room(pool: &PgPool, room_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
        .bind(room_id)
        .fetch_one(pool)
        .await
        .expect("count messages by room")
}

async fn message_count_by_key(
    pool: &PgPool,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM messages \
         WHERE room_id = $1 AND sender_id = $2 AND client_msg_id = $3",
    )
    .bind(room_id)
    .bind(sender_id)
    .bind(client_msg_id)
    .fetch_one(pool)
    .await
    .expect("count messages by key")
}

async fn room_event_count_by_message(pool: &PgPool, message_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM room_events WHERE message_id = $1")
        .bind(message_id)
        .fetch_one(pool)
        .await
        .expect("count room events by message")
}

async fn room_last_seq(pool: &PgPool, room_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(pool)
        .await
        .expect("read room last_seq")
}

async fn wait_for_all_frames(client: &WsClient, event_type: &str, message_ids: &[SnowflakeId]) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        if client.frames.count_many(event_type, message_ids) == message_ids.len() {
            return;
        }
        if Instant::now() >= deadline {
            let missing: Vec<String> = message_ids
                .iter()
                .filter(|message_id| client.frames.count(event_type, &message_id.to_string()) == 0)
                .take(5)
                .map(|message_id| message_id.to_string())
                .collect();
            panic!(
                "{} did not receive all {event_type} frames in time; sample missing={missing:?}",
                client.label
            );
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn wait_for_one_frame(
    client: &WsClient,
    event_type: &str,
    message_id: SnowflakeId,
) -> FrameRecord {
    wait_for_all_frames(client, event_type, &[message_id]).await;
    client
        .frames
        .get(event_type, &message_id.to_string())
        .unwrap_or_else(|| panic!("{} missing {event_type} frame", client.label))
}

fn assert_metadata(metadata: &Value, expected: &ExpectedMetadata) {
    assert_object_keys(metadata, &SERVER_METADATA_KEYS, "server metadata");
    let options = &metadata["options"];
    assert_object_keys(options, &OPTION_KEYS, "server options");
    assert_eq!(
        options, &expected.options,
        "server metadata/options must match the frozen option matrix"
    );
    assert_eq!(
        metadata["sender_platform"], "test",
        "server metadata sender platform"
    );
    let expected_at: Vec<String> = expected
        .at_user_id_list
        .iter()
        .map(|id| id.to_string())
        .collect();
    assert_eq!(
        metadata["at_user_id_list"],
        json!(expected_at),
        "server metadata at_user_id_list"
    );
    assert_eq!(
        metadata["at_all"],
        json!(expected.at_all),
        "server metadata at_all"
    );
    assert_eq!(
        metadata["attached_info"],
        json!(expected.attached_info),
        "server metadata attached_info"
    );
    assert_eq!(metadata["ex"], json!(expected.ex), "server metadata ex");
    assert_eq!(
        metadata["offline_push_info"], expected.offline_push_info,
        "server metadata offline_push_info"
    );
    assert_eq!(
        metadata["client_format_version"],
        json!(expected.client_format_version),
        "server metadata client_format_version"
    );
}

fn assert_persisted_metadata(row: &PersistedMessage, expected: &ExpectedMetadata) {
    assert_eq!(
        row.options, expected.options,
        "persisted message options mismatch"
    );
    assert_eq!(
        row.at_user_id_list, expected.at_user_id_list,
        "persisted at_user_id_list mismatch"
    );
    assert_eq!(row.at_all, expected.at_all, "persisted at_all mismatch");
    assert_eq!(
        row.attached_info, expected.attached_info,
        "persisted attached_info mismatch"
    );
    assert_eq!(row.ex, expected.ex, "persisted ex mismatch");
    let expected_offline = if expected.offline_push_info.is_null() {
        None
    } else {
        Some(expected.offline_push_info.clone())
    };
    assert_eq!(
        row.offline_push_info, expected_offline,
        "persisted offline_push_info mismatch"
    );
    assert_eq!(
        row.client_format_version, expected.client_format_version,
        "persisted client_format_version mismatch"
    );
    assert_eq!(
        row.sender_platform, "test",
        "persisted sender platform mismatch"
    );
    assert_eq!(
        row.request_fingerprint_version, 2,
        "new persisted messages must use fingerprint version 2"
    );
}

fn assert_created_frame_payload(
    frame: &Value,
    accepted: &AcceptedRecord,
    row: &PersistedMessage,
    expected_metadata: &ExpectedMetadata,
) {
    assert_eq!(frame["type"].as_str(), Some("message.created"));
    assert_eq!(frame["version"].as_u64(), Some(5));
    assert!(frame["event_id"].is_string(), "v5 event_id must be present");
    let data = &frame["data"];
    assert_object_keys(data, &CREATED_DATA_KEYS, "message.created data");
    assert_eq!(data["message_id"], accepted.message_id.to_string());
    assert_eq!(data["room_id"], accepted.room_id.to_string());
    assert_eq!(data["room_seq"], row.room_seq);
    assert_eq!(data["message_version"].as_i64(), Some(1));
    assert_eq!(data["sender_id"], row.sender_id.to_string());
    assert_eq!(
        data["client_msg_id"].as_str(),
        Some(row.client_msg_id.as_str())
    );
    assert_eq!(
        data["content_type"].as_str(),
        Some(row.content_type.as_str())
    );
    assert_eq!(data["content"].as_str(), Some(row.content.as_str()));
    assert_same_created_at(
        timestamp(&data["created_at"]),
        accepted.created_at,
        "message.created created_at",
    );
    assert!(
        data["room_acl_version"]
            .as_i64()
            .is_some_and(|value| value > 0),
        "message.created room_acl_version must be positive"
    );
    assert_metadata(&data["metadata"], expected_metadata);
}

fn assert_ephemeral_frame_payload(
    frame: &Value,
    accepted: &AcceptedRecord,
    expected_metadata: &ExpectedMetadata,
) {
    assert_eq!(frame["type"].as_str(), Some("message.ephemeral"));
    assert_eq!(frame["version"].as_u64(), Some(5));
    assert!(frame["event_id"].is_string(), "v5 event_id must be present");
    let data = &frame["data"];
    assert_object_keys(data, &EPHEMERAL_DATA_KEYS, "message.ephemeral data");
    assert_eq!(data["message_id"], accepted.message_id.to_string());
    assert_eq!(data["room_id"], accepted.room_id.to_string());
    assert!(data["sender_id"].as_str().is_some());
    assert!(data["client_msg_id"].is_string());
    assert!(data["content_type"].is_string());
    assert!(data["content"].is_string());
    assert_same_created_at(
        timestamp(&data["created_at"]),
        accepted.created_at,
        "message.ephemeral created_at",
    );
    assert!(
        data["room_acl_version"]
            .as_i64()
            .is_some_and(|value| value > 0),
        "message.ephemeral room_acl_version must be positive"
    );
    assert_metadata(&data["metadata"], expected_metadata);
}

async fn open_ws(label: &str, port: u16, ticket: &str, expected_user_id: SnowflakeId) -> WsClient {
    let mut url = Url::parse(&format!("ws://127.0.0.1:{port}/ws")).expect("websocket URL");
    url.query_pairs_mut().append_pair("ticket", ticket);
    let mut request = url
        .as_str()
        .into_client_request()
        .expect("websocket client request");
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static("syncwave.ws.v5"),
    );
    let connect = tokio::time::timeout(Duration::from_secs(10), connect_async(request)).await;
    let (mut socket, response) = match connect {
        Ok(Ok(pair)) => pair,
        Ok(Err(WsError::Http(response))) => panic!(
            "{label} websocket handshake failed with HTTP {}",
            response.status()
        ),
        Ok(Err(_)) => panic!("{label} websocket handshake failed"),
        Err(_) => panic!("{label} websocket handshake timed out"),
    };
    assert_eq!(
        response
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|value| value.to_str().ok()),
        Some("syncwave.ws.v5"),
        "{label} gateway must negotiate syncwave.ws.v5"
    );
    let frames = FrameStore::default();
    let reader_frames = frames.clone();
    let (ready_tx, ready_rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        let mut ready_tx = Some(ready_tx);
        while let Some(message) = socket.next().await {
            match message {
                Ok(WsMessage::Text(text)) => {
                    let at = Utc::now();
                    let raw_bytes = text.len();
                    if let Ok(value) = serde_json::from_str::<Value>(text.as_str()) {
                        let event_type = value["type"].as_str().map(str::to_owned);
                        let message_id = value["data"]["message_id"].as_str().map(str::to_owned);
                        match event_type.as_deref() {
                            Some("connection.ready") => {
                                if let Some(sender) = ready_tx.take() {
                                    let _ = sender.send(value);
                                }
                            }
                            Some("message.created")
                            | Some("message.ephemeral")
                            | Some("message.updated") => {
                                if let Some(message_id) = message_id {
                                    reader_frames.record(
                                        event_type.as_deref().expect("message event type"),
                                        &message_id,
                                        value,
                                        at,
                                        raw_bytes,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Ok(WsMessage::Ping(payload)) => {
                    if socket.send(WsMessage::Pong(payload)).await.is_err() {
                        break;
                    }
                }
                Ok(WsMessage::Close(_)) => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    let ready = tokio::time::timeout(Duration::from_secs(10), ready_rx)
        .await
        .unwrap_or_else(|_| panic!("{label} did not receive connection.ready in time"))
        .unwrap_or_else(|_| panic!("{label} websocket closed before connection.ready"));
    assert_eq!(ready["version"].as_u64(), Some(5));
    let expected_user_id = expected_user_id.to_string();
    assert_eq!(
        ready["user_id"].as_str(),
        Some(expected_user_id.as_str()),
        "{label} connection.ready user_id"
    );
    WsClient {
        label: label.to_owned(),
        frames,
        task,
    }
}

async fn wait_http_ready(client: &reqwest::Client, port: u16, child: &mut ChildProcess) {
    let url = format!("http://127.0.0.1:{port}/health/ready");
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        child.assert_running();
        if let Ok(response) = client.get(&url).send().await {
            if response.status().is_success() {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("{} did not become ready in time", child.label);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn test_server_env(port: u16) -> BTreeMap<String, String> {
    service_env(
        &[".env", "collaboration.local.env"],
        &[
            ("SYNCWAVE_BIND", format!("127.0.0.1:{port}")),
            ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
            (
                "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
                SERVER_SNOWFLAKE_INSTANCE.to_string(),
            ),
        ],
    )
}

fn message_worker_env(
    file: &str,
    worker_id: &str,
    snowflake_instance: Option<u16>,
) -> BTreeMap<String, String> {
    let mut overrides = vec![
        ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
        ("SYNCWAVE_MESSAGE_SHARD_START", TEST_SHARD_START.to_string()),
        ("SYNCWAVE_MESSAGE_SHARD_END", TEST_SHARD_END.to_string()),
        ("SYNCWAVE_MESSAGE_WORKER_ID", worker_id.to_owned()),
    ];
    if let Some(instance) = snowflake_instance {
        overrides.push(("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", instance.to_string()));
    }
    service_env(&[".env", file], &overrides)
}

fn push_worker_env(server_url: &str) -> BTreeMap<String, String> {
    service_env(
        &[".env", "message-push.local.env"],
        &[
            ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
            ("SYNCWAVE_MESSAGE_SHARD_START", TEST_SHARD_START.to_string()),
            ("SYNCWAVE_MESSAGE_SHARD_END", TEST_SHARD_END.to_string()),
            ("SYNCWAVE_COLLABORATION_INTERNAL_URL", server_url.to_owned()),
            ("SYNCWAVE_MESSAGE_OWNER_TTL_MS", "5000".to_owned()),
            ("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS", "1000".to_owned()),
            ("SYNCWAVE_MEMBERSHIP_CACHE_MS", "100".to_owned()),
        ],
    )
}

fn gateway_env(
    port: u16,
    node_id: &str,
    snowflake_instance: u16,
    server_url: &str,
) -> BTreeMap<String, String> {
    service_env(
        &[".env", "realtime.local.env"],
        &[
            ("SYNCWAVE_BIND", format!("127.0.0.1:{port}")),
            ("SYNCWAVE_NODE_ID", node_id.to_owned()),
            (
                "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
                snowflake_instance.to_string(),
            ),
            ("SYNCWAVE_COLLABORATION_INTERNAL_URL", server_url.to_owned()),
            ("SYNCWAVE_MESSAGE_SHARDS", TOTAL_SHARDS.to_string()),
        ],
    )
}

async fn observe_persistence(
    pool: PgPool,
    mut receiver: mpsc::UnboundedReceiver<PersistPending>,
) -> Vec<PersistObservation> {
    let mut pending: HashMap<i64, PersistPending> = HashMap::new();
    let mut observations = Vec::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(10));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut closed = false;
    let deadline = Instant::now() + OBSERVER_TIMEOUT;
    loop {
        if !closed {
            tokio::select! {
                message = receiver.recv() => {
                    match message {
                        Some(item) => {
                            pending.insert(item.message_id.get(), item);
                        }
                        None => {
                            closed = true;
                        }
                    }
                }
                _ = ticker.tick() => {}
            }
        } else {
            ticker.tick().await;
        }
        if !pending.is_empty() {
            let ids: Vec<i64> = pending.keys().copied().collect();
            let found: Vec<i64> =
                sqlx::query_scalar("SELECT id FROM messages WHERE id = ANY($1::bigint[])")
                    .bind(&ids)
                    .fetch_all(&pool)
                    .await
                    .expect("observer query persisted ids");
            let observed_at = Utc::now();
            for raw_id in found {
                if let Some(item) = pending.remove(&raw_id) {
                    let latency_ms = (observed_at - item.created_at)
                        .num_microseconds()
                        .unwrap_or(0) as f64
                        / 1_000.0;
                    observations.push(PersistObservation {
                        message_id: item.message_id,
                        latency_ms: latency_ms.max(0.0),
                    });
                }
            }
        }
        if closed && pending.is_empty() {
            break;
        }
        if Instant::now() >= deadline {
            panic!(
                "persistence observer timed out with {} pending messages",
                pending.len()
            );
        }
    }
    observations
}

#[allow(clippy::too_many_arguments)]
async fn run_performance_phase(
    client: &reqwest::Client,
    server_base: &str,
    sender_token: &str,
    rooms: &[TestRoom],
    sender_ws: &WsClient,
    receiver_ws: &WsClient,
    pool: &PgPool,
    redis: &mut MultiplexedConnection,
    workload: Workload,
    concurrency: usize,
    samples: usize,
    run_id: &str,
) -> PhaseReport {
    assert!(concurrency > 0, "concurrency must be positive");
    assert_eq!(
        samples % concurrency,
        0,
        "sample count must be divisible by the concurrency tier"
    );
    assert!(!rooms.is_empty(), "performance test needs test rooms");
    let per_worker = samples / concurrency;
    let phase_label = format!("{}-{concurrency}", workload.short());
    let run_prefix = &run_id[..run_id.len().min(12)];
    let phase_started = Instant::now();

    let mut before = Vec::new();
    for room in rooms {
        before.push((
            room.id,
            room_last_seq(pool, room.id).await,
            message_count_by_room(pool, room.id).await,
            redis_sequence(redis, room.id).await,
        ));
    }

    let (persist_tx, persist_observer) = if workload == Workload::Persistent {
        let (tx, rx) = mpsc::unbounded_channel();
        let pool_for_observer = pool.clone();
        let observer = tokio::spawn(observe_persistence(pool_for_observer, rx));
        (Some(tx), Some(observer))
    } else {
        (None, None)
    };

    let mut workers = JoinSet::new();
    for worker_index in 0..concurrency {
        let client = client.clone();
        let server_base = server_base.to_owned();
        let token = sender_token.to_owned();
        let rooms = rooms.to_vec();
        let tx = persist_tx.clone();
        let run_prefix = run_prefix.to_owned();
        let phase_label = phase_label.clone();
        workers.spawn(async move {
            let mut accepted = Vec::with_capacity(per_worker);
            for local_index in 0..per_worker {
                let global_index = worker_index * per_worker + local_index;
                let room = rooms[global_index % rooms.len()];
                let client_msg_id = format!("v5e2e-{run_prefix}-{phase_label}-{global_index}");
                let content = format!("v5e2e {} baseline #{}", workload.name(), global_index);
                let body = match workload {
                    Workload::Persistent => {
                        message_body(&client_msg_id, "text/plain", &content, None)
                    }
                    Workload::Ephemeral => message_body(
                        &client_msg_id,
                        "custom",
                        &content,
                        Some(json!({"is_online_only": true})),
                    ),
                };
                let (status, value, elapsed) =
                    send_message_timed(&client, &server_base, &token, room.id, &body).await;
                let record =
                    accepted_from_response(status, &value, room.id, &client_msg_id, elapsed);
                if let Some(tx) = &tx {
                    let _ = tx.send(PersistPending {
                        message_id: record.message_id,
                        created_at: record.created_at,
                    });
                }
                accepted.push(record);
            }
            accepted
        });
    }
    drop(persist_tx);

    let mut accepted = Vec::with_capacity(samples);
    while let Some(joined) = workers.join_next().await {
        accepted.extend(joined.expect("performance worker panicked"));
    }
    let accept_elapsed = phase_started.elapsed();
    assert_eq!(accepted.len(), samples, "accepted performance sample count");

    let persist_observations = if let Some(observer) = persist_observer {
        tokio::time::timeout(OBSERVER_TIMEOUT, observer)
            .await
            .unwrap_or_else(|_| panic!("persistence observer timed out"))
            .expect("persistence observer panicked")
    } else {
        Vec::new()
    };

    let message_ids: Vec<SnowflakeId> = accepted.iter().map(|record| record.message_id).collect();
    if workload == Workload::Persistent {
        wait_for_all_frames(sender_ws, "message.created", &message_ids).await;
    }
    wait_for_all_frames(receiver_ws, workload.event_type(), &message_ids).await;
    tokio::time::sleep(Duration::from_millis(250)).await;

    let expected_event = workload.event_type();
    assert_eq!(
        receiver_ws.frames.total_count(expected_event, &message_ids),
        samples,
        "receiver must have exactly one {} frame per message",
        expected_event
    );
    if workload == Workload::Persistent {
        assert_eq!(
            sender_ws
                .frames
                .total_count("message.created", &message_ids),
            samples,
            "sender must have exactly one message.created frame per message"
        );
        assert_eq!(
            receiver_ws
                .frames
                .total_count("message.ephemeral", &message_ids),
            0,
            "persistent messages must never be delivered as ephemeral"
        );
        assert_eq!(
            sender_ws
                .frames
                .total_count("message.ephemeral", &message_ids),
            0,
            "persistent messages must never be delivered as ephemeral"
        );
        assert_eq!(
            persist_observations.len(),
            samples,
            "all persistent messages must be observed in PostgreSQL"
        );
        let observed_ids: BTreeSet<i64> = persist_observations
            .iter()
            .map(|observation| observation.message_id.get())
            .collect();
        assert_eq!(
            observed_ids.len(),
            samples,
            "persistence observations must contain each message exactly once"
        );
        for record in &accepted {
            assert!(
                observed_ids.contains(&record.message_id.get()),
                "message {} was not observed in PostgreSQL",
                record.message_id
            );
        }
        assert_eq!(
            message_count_by_ids(pool, &message_ids).await,
            samples as i64,
            "persistent phase must create exactly one message row per sample"
        );
        assert_eq!(
            search_task_count_by_ids(pool, &message_ids).await,
            samples as i64,
            "persistent phase must create exactly one search task per sample"
        );
    } else {
        assert_eq!(
            sender_ws
                .frames
                .total_count("message.ephemeral", &message_ids),
            0,
            "is_sender_sync=false must exclude the sender from ephemeral frames"
        );
        assert_eq!(
            receiver_ws
                .frames
                .total_count("message.created", &message_ids),
            0,
            "ephemeral messages must not be delivered as message.created"
        );
        assert_eq!(
            sender_ws
                .frames
                .total_count("message.created", &message_ids),
            0,
            "ephemeral messages must not be delivered as message.created"
        );
        assert_eq!(
            message_count_by_ids(pool, &message_ids).await,
            0,
            "ephemeral messages must not be persisted"
        );
        assert_eq!(
            search_task_count_by_ids(pool, &message_ids).await,
            0,
            "ephemeral messages must not create search tasks"
        );
    }

    for (room_id, last_seq, message_count, redis_seq) in &before {
        let expected = accepted
            .iter()
            .filter(|record| record.room_id == *room_id)
            .count() as i64;
        let after_last_seq = room_last_seq(pool, *room_id).await;
        let after_message_count = message_count_by_room(pool, *room_id).await;
        let after_redis_seq = redis_sequence(redis, *room_id).await;
        if workload == Workload::Persistent {
            assert_eq!(
                after_last_seq,
                last_seq + expected,
                "room {room_id} persisted sequence delta"
            );
            assert_eq!(
                after_message_count,
                message_count + expected,
                "room {room_id} persisted message-count delta"
            );
            assert_eq!(
                after_redis_seq, after_last_seq,
                "room {room_id} Redis and PostgreSQL sequences diverge"
            );
        } else {
            assert_eq!(
                after_last_seq, *last_seq,
                "ephemeral messages must not advance room {room_id} last_seq"
            );
            assert_eq!(
                after_message_count, *message_count,
                "ephemeral messages must not add message rows for room {room_id}"
            );
            assert_eq!(
                after_redis_seq, *redis_seq,
                "ephemeral messages must not advance room {room_id} Redis sequence"
            );
        }
    }

    let push_latencies: Vec<f64> = accepted
        .iter()
        .map(|record| {
            let record_key = record.message_id.to_string();
            let frame = receiver_ws
                .frames
                .get(expected_event, &record_key)
                .unwrap_or_else(|| {
                    panic!(
                        "{} missing {expected_event} frame for {record_key}",
                        receiver_ws.label
                    )
                });
            let elapsed = (frame.first_seen - record.created_at)
                .num_microseconds()
                .unwrap_or(0) as f64
                / 1_000.0;
            elapsed.max(0.0)
        })
        .collect();
    let accept_latencies: Vec<f64> = accepted.iter().map(|record| record.accepted_ms).collect();
    let persist_latencies: Vec<f64> = persist_observations
        .iter()
        .map(|observation| observation.latency_ms)
        .collect();
    let accept_elapsed_ms = accept_elapsed.as_secs_f64() * 1_000.0;
    let phase_elapsed_ms = phase_started.elapsed().as_secs_f64() * 1_000.0;
    let accept_throughput_per_s = if accept_elapsed.as_secs_f64() > 0.0 {
        samples as f64 / accept_elapsed.as_secs_f64()
    } else {
        f64::INFINITY
    };
    PhaseReport {
        workload: workload.name(),
        concurrency,
        samples,
        accepted: samples,
        failures: 0,
        accept_ms: LatencyStats::from_millis(&accept_latencies),
        push_ms: LatencyStats::from_millis(&push_latencies),
        persist_ms: if workload == Workload::Persistent {
            Some(LatencyStats::from_millis(&persist_latencies))
        } else {
            None
        },
        accept_elapsed_ms: round_ms(accept_elapsed_ms),
        phase_elapsed_ms: round_ms(phase_elapsed_ms),
        accept_throughput_per_s: round_ms(accept_throughput_per_s),
    }
}

#[allow(clippy::too_many_arguments)]
async fn send_and_verify_persistent(
    client: &reqwest::Client,
    server_base: &str,
    token: &str,
    sender_id: SnowflakeId,
    room: TestRoom,
    client_msg_id: &str,
    body: &Value,
    expected_metadata: &ExpectedMetadata,
    sender_ws: &WsClient,
    receiver_ws: &WsClient,
    pool: &PgPool,
) -> (AcceptedRecord, PersistedMessage) {
    let accepted = send_accepted(client, server_base, token, room.id, client_msg_id, body).await;
    let row = wait_for_message_by_id(pool, accepted.message_id).await;
    let content_type = body["content_type"].as_str().expect("message content type");
    let content = body["content"].as_str().expect("message content");
    assert_eq!(row.id, accepted.message_id);
    assert_eq!(row.room_id, room.id);
    assert_eq!(row.sender_id, sender_id);
    assert_eq!(row.client_msg_id, client_msg_id);
    assert_eq!(row.content_type, content_type);
    assert_eq!(row.content, content);
    assert_same_created_at(row.created_at, accepted.created_at, "persisted created_at");
    assert!(row.room_seq > 0, "persistent message room_seq");
    assert_persisted_metadata(&row, expected_metadata);
    let ids = [accepted.message_id];
    assert_eq!(
        search_task_count_by_ids(pool, &ids).await,
        1,
        "persistent message must enqueue one search task"
    );
    assert_eq!(
        room_event_count_by_message(pool, accepted.message_id).await,
        1,
        "persistent message must create one room_events row"
    );
    let sender_frame = wait_for_one_frame(sender_ws, "message.created", accepted.message_id)
        .await
        .value;
    let receiver_frame = wait_for_one_frame(receiver_ws, "message.created", accepted.message_id)
        .await
        .value;
    assert_created_frame_payload(&sender_frame, &accepted, &row, expected_metadata);
    assert_created_frame_payload(&receiver_frame, &accepted, &row, expected_metadata);
    (accepted, row)
}

#[allow(clippy::too_many_arguments)]
async fn send_and_verify_ephemeral(
    client: &reqwest::Client,
    server_base: &str,
    token: &str,
    sender_id: SnowflakeId,
    room: TestRoom,
    client_msg_id: &str,
    body: &Value,
    expected_metadata: &ExpectedMetadata,
    sender_ws: &WsClient,
    receiver_ws: &WsClient,
    pool: &PgPool,
    redis: &mut MultiplexedConnection,
) -> AcceptedRecord {
    let content_type = body["content_type"]
        .as_str()
        .expect("ephemeral content type");
    let content = body["content"].as_str().expect("ephemeral content");
    let before_last_seq = room_last_seq(pool, room.id).await;
    let before_message_count = message_count_by_room(pool, room.id).await;
    let before_redis_sequence = redis_sequence(redis, room.id).await;
    let accepted = send_accepted(client, server_base, token, room.id, client_msg_id, body).await;
    let receiver_frame = wait_for_one_frame(receiver_ws, "message.ephemeral", accepted.message_id)
        .await
        .value;
    assert_ephemeral_frame_payload(&receiver_frame, &accepted, expected_metadata);
    let data = &receiver_frame["data"];
    assert_eq!(data["sender_id"], sender_id.to_string());
    assert_eq!(data["client_msg_id"].as_str(), Some(client_msg_id));
    assert_eq!(data["content_type"].as_str(), Some(content_type));
    assert_eq!(data["content"].as_str(), Some(content));
    tokio::time::sleep(Duration::from_millis(250)).await;
    let ids = [accepted.message_id];
    assert_eq!(
        receiver_ws.frames.total_count("message.ephemeral", &ids),
        1,
        "receiver must receive exactly one ephemeral frame"
    );
    assert_eq!(
        sender_ws.frames.total_count("message.ephemeral", &ids),
        0,
        "is_sender_sync=false must not deliver ephemeral to sender"
    );
    assert_eq!(
        receiver_ws.frames.total_count("message.created", &ids),
        0,
        "ephemeral message must not be delivered as message.created"
    );
    assert_eq!(
        sender_ws.frames.total_count("message.created", &ids),
        0,
        "ephemeral message must not be delivered as message.created"
    );
    assert_eq!(
        message_count_by_ids(pool, &ids).await,
        0,
        "ephemeral message must not be persisted"
    );
    assert_eq!(
        search_task_count_by_ids(pool, &ids).await,
        0,
        "ephemeral message must not enqueue a search task"
    );
    assert_eq!(
        room_event_count_by_message(pool, accepted.message_id).await,
        0,
        "ephemeral message must not create a room event"
    );
    assert!(
        !redis_exists(redis, &MessageStore::prepare_key(accepted.message_id)).await,
        "ephemeral message must not write a prepare record"
    );
    assert!(
        !redis_exists(redis, &MessageStore::message_id_key(accepted.message_id)).await,
        "ephemeral message must not write a message_id cache index"
    );
    assert_eq!(
        room_last_seq(pool, room.id).await,
        before_last_seq,
        "ephemeral message must not advance last_seq"
    );
    assert_eq!(
        message_count_by_room(pool, room.id).await,
        before_message_count,
        "ephemeral message must not add message rows"
    );
    assert_eq!(
        redis_sequence(redis, room.id).await,
        before_redis_sequence,
        "ephemeral message must not advance the Redis sequence"
    );
    accepted
}

async fn send_with_dropped_accept_response(
    server_port: u16,
    token: &str,
    room_id: SnowflakeId,
    body: &Value,
) -> Vec<u8> {
    let payload = serde_json::to_string(body).expect("serialize raw HTTP message body");
    let request = format!(
        "POST /v1/rooms/{room_id}/messages HTTP/1.1\r\n\
         Host: 127.0.0.1:{server_port}\r\n\
         Authorization: Bearer {token}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n\
         {payload}",
        payload.len()
    );
    let proxy = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind acknowledgement-drop proxy");
    let proxy_addr = proxy.local_addr().expect("proxy address");
    let upstream_addr: std::net::SocketAddr = format!("127.0.0.1:{server_port}")
        .parse()
        .expect("upstream address");
    let proxy_task: JoinHandle<Vec<u8>> = tokio::spawn(async move {
        let (mut downstream, _) = proxy.accept().await.expect("proxy accept");
        let mut forwarded_request = Vec::new();
        downstream
            .read_to_end(&mut forwarded_request)
            .await
            .expect("proxy read request");
        let mut upstream = TcpStream::connect(upstream_addr)
            .await
            .expect("proxy connect to collaboration server");
        upstream
            .write_all(&forwarded_request)
            .await
            .expect("proxy forward request");
        let mut discarded_response = Vec::new();
        upstream
            .read_to_end(&mut discarded_response)
            .await
            .expect("proxy read discarded response");
        // Deliberately write nothing back to the client: this is the lost ACK.
        discarded_response
    });
    let mut raw_client = TcpStream::connect(proxy_addr)
        .await
        .expect("connect raw client to proxy");
    raw_client
        .write_all(request.as_bytes())
        .await
        .expect("raw client write request");
    raw_client
        .shutdown()
        .await
        .expect("raw client shutdown write half");
    let mut received_by_client = Vec::new();
    raw_client
        .read_to_end(&mut received_by_client)
        .await
        .expect("raw client read EOF");
    let upstream_response = tokio::time::timeout(ACK_PROXY_TIMEOUT, proxy_task)
        .await
        .expect("acknowledgement-drop proxy timed out")
        .expect("acknowledgement-drop proxy panicked");
    assert!(
        received_by_client.is_empty(),
        "proxy must not forward the acceptance response"
    );
    upstream_response
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires local env files, real project dependencies and prebuilt service binaries"]
async fn v5_message_pipeline_e2e_and_performance_baseline_are_real() {
    let env_collab = load_env(&[".env", "collaboration.local.env"]);
    let env_setup = load_env(&[".env", "nats-setup.local.env"]);
    let identity_base = required(&env_collab, "SYNCWAVE_IDENTITY_INTERNAL_URL");
    let files_base = required(&env_collab, "SYNCWAVE_FILES_INTERNAL_URL");
    let http = http_client();
    let pool = postgres_pool(&env_collab).await;
    let mut redis = connect_message_redis(&env_collab).await;
    let setup_client = connect_setup_nats(&env_setup).await;
    let setup_js = jetstream::new(setup_client.clone());
    let owner_keys = test_owner_keys();
    let run_id = random_correlation_id();
    let run_short = &run_id[..8];

    let mut port_set = BTreeSet::new();
    while port_set.len() < 3 {
        port_set.insert(free_port());
    }
    let mut ports = port_set.into_iter();
    let server_port = ports.next().expect("server test port");
    let gateway_a_port = ports.next().expect("gateway A test port");
    let gateway_b_port = ports.next().expect("gateway B test port");
    let server_base = format!("http://127.0.0.1:{server_port}");

    let mut server = ChildProcess::spawn(
        "collaboration-server",
        env!("CARGO_BIN_EXE_collaboration-server"),
        &test_server_env(server_port),
    );
    wait_http_ready(&http, server_port, &mut server).await;
    reset_test_stream_state(&setup_js).await;
    create_test_consumers(&setup_js).await;
    redis_delete(&mut redis, &owner_keys).await;

    let sender = identity_user(&http, &identity_base, "v5s").await;
    let receiver = identity_user(&http, &identity_base, "v5r").await;
    make_friends(
        &http,
        &server_base,
        &sender.tokens[0],
        &receiver.tokens[0],
        receiver.id,
    )
    .await;
    let rooms = create_sharded_rooms(&http, &server_base, &sender.tokens[0], receiver.id).await;
    let room_shards: Vec<u32> = rooms.iter().map(|room| room.shard).collect();
    assert_eq!(rooms.len(), TARGET_ROOMS);
    assert_eq!(
        room_shards.iter().collect::<BTreeSet<&u32>>().len(),
        TARGET_ROOMS,
        "every test room must use a distinct shard"
    );
    println!(
        "v5e2e: real server is ready; created sender/receiver and {} rooms on shards {:?}",
        rooms.len(),
        room_shards
    );

    let mut msg_transfer = ChildProcess::spawn(
        "collaboration-msgtransfer",
        env!("CARGO_BIN_EXE_collaboration-msgtransfer"),
        &message_worker_env(
            "message-seq.local.env",
            &format!("v5e2e-seq-{run_short}"),
            None,
        ),
    );
    let mut msg_persist = ChildProcess::spawn(
        "collaboration-msgpersist",
        env!("CARGO_BIN_EXE_collaboration-msgpersist"),
        &message_worker_env(
            "message-persist.local.env",
            &format!("v5e2e-persist-{run_short}"),
            Some(PERSIST_SNOWFLAKE_INSTANCE),
        ),
    );
    let mut push = ChildProcess::spawn(
        "realtime-push",
        target_binary("realtime-push"),
        &push_worker_env(&server_base),
    );
    let node_a = format!("v5e2e-gw-a-{run_short}");
    let node_b = format!("v5e2e-gw-b-{run_short}");
    let mut gateway_a = ChildProcess::spawn(
        "realtime-gateway-a",
        target_binary("realtime-gateway"),
        &gateway_env(
            gateway_a_port,
            &node_a,
            GATEWAY_A_SNOWFLAKE_INSTANCE,
            &server_base,
        ),
    );
    let mut gateway_b = ChildProcess::spawn(
        "realtime-gateway-b",
        target_binary("realtime-gateway"),
        &gateway_env(
            gateway_b_port,
            &node_b,
            GATEWAY_B_SNOWFLAKE_INSTANCE,
            &server_base,
        ),
    );
    wait_for_owners(&mut redis, &owner_keys, "message workers").await;
    wait_http_ready(&http, gateway_a_port, &mut gateway_a).await;
    wait_http_ready(&http, gateway_b_port, &mut gateway_b).await;
    println!("v5e2e: worker ownership and both real v5 gateways are ready");

    let sender_ticket = issue_ws_ticket(&http, &identity_base, &sender.tokens[1]).await;
    let receiver_ticket = issue_ws_ticket(&http, &identity_base, &receiver.tokens[1]).await;
    let sender_ws = open_ws(
        "sender@gateway-a",
        gateway_a_port,
        &sender_ticket,
        sender.id,
    )
    .await;
    let receiver_ws = open_ws(
        "receiver@gateway-b",
        gateway_b_port,
        &receiver_ticket,
        receiver.id,
    )
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let mut summary = FunctionalSummary::default();
    let mut message_types = BTreeSet::new();
    let functional_room = rooms[0];
    let sender_token = sender.tokens[0].as_str();

    for (is_online_only, not_offline_push) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let client_msg_id = unique("v5e2e-opt-");
        let mut metadata = serde_json::Map::new();
        if is_online_only {
            metadata.insert("is_online_only".to_owned(), json!(true));
        }
        if not_offline_push {
            metadata.insert("not_offline_push".to_owned(), json!(true));
        }
        let metadata = if metadata.is_empty() {
            None
        } else {
            Some(Value::Object(metadata))
        };
        let content =
            format!("v5e2e text option online={is_online_only} offline={not_offline_push}");
        let body = message_body(&client_msg_id, "text/plain", &content, metadata);
        let expected =
            ExpectedMetadata::defaults(expected_options(is_online_only, not_offline_push));
        if is_online_only {
            send_and_verify_ephemeral(
                &http,
                &server_base,
                sender_token,
                sender.id,
                functional_room,
                &client_msg_id,
                &body,
                &expected,
                &sender_ws,
                &receiver_ws,
                &pool,
                &mut redis,
            )
            .await;
            summary.ephemeral_messages += 1;
        } else {
            send_and_verify_persistent(
                &http,
                &server_base,
                sender_token,
                sender.id,
                functional_room,
                &client_msg_id,
                &body,
                &expected,
                &sender_ws,
                &receiver_ws,
                &pool,
            )
            .await;
            summary.persistent_messages += 1;
        }
        summary.text_group_option_combinations += 1;
        message_types.insert("text/plain".to_owned());
    }

    let offline_push = json!({
        "title": "v5e2e-title",
        "desc": "v5e2e-desc",
        "ex": "v5e2e-push-ex",
        "ios_push_sound": "default",
        "ios_badge_count": 2
    });
    let custom_key = unique("v5e2e-metadata-");
    let custom_body = message_body(
        &custom_key,
        "custom",
        &format!("v5e2e custom metadata {run_short}"),
        Some(json!({
            "at_user_id_list": [receiver.id.to_string()],
            "at_all": false,
            "attached_info": "v5e2e-attached",
            "ex": "v5e2e-ex",
            "offline_push_info": offline_push.clone(),
            "client_format_version": 2
        })),
    );
    let custom_expected = ExpectedMetadata {
        options: expected_options(false, false),
        at_user_id_list: vec![receiver.id.get()],
        at_all: false,
        attached_info: "v5e2e-attached".to_owned(),
        ex: "v5e2e-ex".to_owned(),
        offline_push_info: offline_push,
        client_format_version: 2,
    };
    send_and_verify_persistent(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &custom_key,
        &custom_body,
        &custom_expected,
        &sender_ws,
        &receiver_ws,
        &pool,
    )
    .await;
    summary.persistent_messages += 1;
    message_types.insert("custom".to_owned());

    let custom_ephemeral_key = unique("v5e2e-custom-ephemeral-");
    let custom_ephemeral_body = message_body(
        &custom_ephemeral_key,
        "custom",
        &format!("v5e2e custom ephemeral {run_short}"),
        Some(json!({"is_online_only": true})),
    );
    send_and_verify_ephemeral(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &custom_ephemeral_key,
        &custom_ephemeral_body,
        &ExpectedMetadata::defaults(expected_options(true, false)),
        &sender_ws,
        &receiver_ws,
        &pool,
        &mut redis,
    )
    .await;
    summary.ephemeral_messages += 1;

    let png = BASE64_STANDARD
        .decode(PNG_1X1_BASE64)
        .expect("decode real PNG fixture");
    let image_file_id = upload_file(
        &http,
        &files_base,
        sender_token,
        "message",
        "v5e2e-image.png",
        &png,
    )
    .await;
    let image_key = unique("v5e2e-image-");
    let image_content = serde_json::to_string(&json!({
        "file_id": image_file_id.to_string()
    }))
    .expect("serialize image content");
    let image_body = message_body(&image_key, "image", &image_content, None);
    send_and_verify_persistent(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &image_key,
        &image_body,
        &ExpectedMetadata::defaults(expected_options(false, false)),
        &sender_ws,
        &receiver_ws,
        &pool,
    )
    .await;
    summary.persistent_messages += 1;
    message_types.insert("image".to_owned());

    let file_bytes = format!("v5e2e real file payload {run_short}\n").into_bytes();
    let file_id = upload_file(
        &http,
        &files_base,
        sender_token,
        "message",
        "v5e2e-file.txt",
        &file_bytes,
    )
    .await;
    let file_key = unique("v5e2e-file-");
    let file_content = serde_json::to_string(&json!({"file_id": file_id.to_string()}))
        .expect("serialize file content");
    let file_body = message_body(&file_key, "file", &file_content, None);
    send_and_verify_persistent(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &file_key,
        &file_body,
        &ExpectedMetadata::defaults(expected_options(false, false)),
        &sender_ws,
        &receiver_ws,
        &pool,
    )
    .await;
    summary.persistent_messages += 1;
    message_types.insert("file".to_owned());

    let sticker_file_id = upload_file(
        &http,
        &files_base,
        sender_token,
        "sticker",
        "v5e2e-sticker.png",
        &png,
    )
    .await;
    add_sticker_favorite(&http, &server_base, sender_token, sticker_file_id).await;
    let sticker_key = unique("v5e2e-sticker-");
    let sticker_content = serde_json::to_string(&json!({
        "file_id": sticker_file_id.to_string()
    }))
    .expect("serialize sticker content");
    let sticker_body = message_body(&sticker_key, "sticker", &sticker_content, None);
    send_and_verify_persistent(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &sticker_key,
        &sticker_body,
        &ExpectedMetadata::defaults(expected_options(false, false)),
        &sender_ws,
        &receiver_ws,
        &pool,
    )
    .await;
    summary.persistent_messages += 1;
    message_types.insert("sticker".to_owned());

    let invalid_before_seq = room_last_seq(&pool, functional_room.id).await;
    let invalid_before_count = message_count_by_room(&pool, functional_room.id).await;
    let invalid_option_body = json!({
        "client_msg_id": unique("v5e2e-invalid-option-"),
        "content_type": "stream",
        "content": "{}",
        "metadata": {"is_online_only": true}
    });
    let (status, value, _) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &invalid_option_body,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        value.pointer("/error/code").and_then(Value::as_str),
        Some("invalid_option")
    );
    let invalid_metadata_body = json!({
        "client_msg_id": unique("v5e2e-invalid-metadata-"),
        "content_type": "text/plain",
        "content": "v5e2e forged metadata",
        "metadata": {"options": {"is_history": false, "is_persistent": false}}
    });
    let (status, value, _) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &invalid_metadata_body,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        value.pointer("/error/code").and_then(Value::as_str),
        Some("invalid_request")
    );
    assert_eq!(
        room_last_seq(&pool, functional_room.id).await,
        invalid_before_seq,
        "rejected requests must not allocate room_seq"
    );
    assert_eq!(
        message_count_by_room(&pool, functional_room.id).await,
        invalid_before_count,
        "rejected requests must not create message rows"
    );
    summary.invalid_requests_rejected += 2;
    println!("v5e2e: option matrix cases, rich metadata and image/file/sticker passed");

    let idem_key = unique("v5e2e-idempotent-");
    let idem_body = message_body(
        &idem_key,
        "text/plain",
        &format!("v5e2e idempotent persistent {run_short}"),
        None,
    );
    let idem_expected = ExpectedMetadata::defaults(expected_options(false, false));
    let (idem_accepted, _idem_row) = send_and_verify_persistent(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &idem_key,
        &idem_body,
        &idem_expected,
        &sender_ws,
        &receiver_ws,
        &pool,
    )
    .await;
    summary.persistent_messages += 1;
    let idem_seq_after_first = room_last_seq(&pool, functional_room.id).await;
    let (retry_status, retry_value, retry_elapsed) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &idem_body,
    )
    .await;
    let idem_retry = accepted_from_response(
        retry_status,
        &retry_value,
        functional_room.id,
        &idem_key,
        retry_elapsed,
    );
    assert_eq!(idem_retry.message_id, idem_accepted.message_id);
    assert_same_created_at(
        idem_retry.created_at,
        idem_accepted.created_at,
        "idempotent persistent created_at",
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    let idem_ids = [idem_accepted.message_id];
    assert_eq!(
        message_count_by_key(&pool, functional_room.id, sender.id, &idem_key).await,
        1,
        "idempotent retry must keep one message row"
    );
    assert_eq!(
        room_event_count_by_message(&pool, idem_accepted.message_id).await,
        1,
        "idempotent retry must keep one room event"
    );
    assert_eq!(
        search_task_count_by_ids(&pool, &idem_ids).await,
        1,
        "idempotent retry must keep one search task"
    );
    assert_eq!(
        room_last_seq(&pool, functional_room.id).await,
        idem_seq_after_first,
        "idempotent retry must not allocate room_seq"
    );
    assert_eq!(
        sender_ws.frames.total_count("message.created", &idem_ids),
        1
    );
    assert_eq!(
        receiver_ws.frames.total_count("message.created", &idem_ids),
        1
    );
    assert_eq!(
        sender_ws.frames.total_count("message.ephemeral", &idem_ids),
        0
    );
    assert_eq!(
        receiver_ws
            .frames
            .total_count("message.ephemeral", &idem_ids),
        0
    );
    summary.idempotent_persistent_retries += 1;

    let idem_ephemeral_key = unique("v5e2e-idempotent-ephemeral-");
    let idem_ephemeral_body = message_body(
        &idem_ephemeral_key,
        "custom",
        &format!("v5e2e idempotent ephemeral {run_short}"),
        Some(json!({"is_online_only": true})),
    );
    let idem_ephemeral_expected = ExpectedMetadata::defaults(expected_options(true, false));
    let idem_ephemeral_accepted = send_and_verify_ephemeral(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &idem_ephemeral_key,
        &idem_ephemeral_body,
        &idem_ephemeral_expected,
        &sender_ws,
        &receiver_ws,
        &pool,
        &mut redis,
    )
    .await;
    summary.ephemeral_messages += 1;
    let idem_ephemeral_seq = room_last_seq(&pool, functional_room.id).await;
    let (retry_status, retry_value, retry_elapsed) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &idem_ephemeral_body,
    )
    .await;
    let idem_ephemeral_retry = accepted_from_response(
        retry_status,
        &retry_value,
        functional_room.id,
        &idem_ephemeral_key,
        retry_elapsed,
    );
    assert_eq!(
        idem_ephemeral_retry.message_id,
        idem_ephemeral_accepted.message_id
    );
    assert_same_created_at(
        idem_ephemeral_retry.created_at,
        idem_ephemeral_accepted.created_at,
        "idempotent ephemeral created_at",
    );
    tokio::time::sleep(Duration::from_millis(250)).await;
    let idem_ephemeral_ids = [idem_ephemeral_accepted.message_id];
    assert_eq!(
        message_count_by_ids(&pool, &idem_ephemeral_ids).await,
        0,
        "idempotent ephemeral retry must not persist"
    );
    assert_eq!(
        room_last_seq(&pool, functional_room.id).await,
        idem_ephemeral_seq,
        "idempotent ephemeral retry must not allocate room_seq"
    );
    assert_eq!(
        receiver_ws
            .frames
            .total_count("message.ephemeral", &idem_ephemeral_ids),
        1
    );
    assert_eq!(
        sender_ws
            .frames
            .total_count("message.ephemeral", &idem_ephemeral_ids),
        0
    );
    summary.idempotent_ephemeral_retries += 1;
    println!("v5e2e: persistent and ephemeral idempotent retries passed");

    let conflict_key = unique("v5e2e-conflict-");
    let conflict_content = format!("v5e2e conflict base {run_short}");
    let conflict_body = message_body(&conflict_key, "text/plain", &conflict_content, None);
    let conflict_expected = ExpectedMetadata::defaults(expected_options(false, false));
    let (conflict_accepted, _) = send_and_verify_persistent(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &conflict_key,
        &conflict_body,
        &conflict_expected,
        &sender_ws,
        &receiver_ws,
        &pool,
    )
    .await;
    summary.persistent_messages += 1;
    let conflict_seq = room_last_seq(&pool, functional_room.id).await;
    let conflict_content_body = message_body(
        &conflict_key,
        "text/plain",
        "v5e2e conflict changed content",
        None,
    );
    let (status, value, _) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &conflict_content_body,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        value.pointer("/error/code").and_then(Value::as_str),
        Some("message_conflict"),
        "same key with different content must conflict"
    );
    let conflict_metadata_body = message_body(
        &conflict_key,
        "text/plain",
        &conflict_content,
        Some(json!({"not_offline_push": true})),
    );
    let (status, value, _) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &conflict_metadata_body,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        value.pointer("/error/code").and_then(Value::as_str),
        Some("message_conflict"),
        "same key with a different semantic option must conflict"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    let conflict_ids = [conflict_accepted.message_id];
    assert_eq!(
        message_count_by_key(&pool, functional_room.id, sender.id, &conflict_key).await,
        1
    );
    assert_eq!(room_last_seq(&pool, functional_room.id).await, conflict_seq);
    assert_eq!(
        sender_ws
            .frames
            .total_count("message.created", &conflict_ids),
        1
    );
    assert_eq!(
        receiver_ws
            .frames
            .total_count("message.created", &conflict_ids),
        1
    );
    summary.conflicts += 2;
    println!("v5e2e: content and metadata fingerprint conflicts passed");

    let ack_key = unique("v5e2e-ack-loss-");
    let ack_body = message_body(
        &ack_key,
        "text/plain",
        &format!("v5e2e ack loss {run_short}"),
        None,
    );
    let ack_before_seq = room_last_seq(&pool, functional_room.id).await;
    let ack_before_count = message_count_by_room(&pool, functional_room.id).await;
    let discarded_response = tokio::time::timeout(
        ACK_PROXY_TIMEOUT,
        send_with_dropped_accept_response(server_port, sender_token, functional_room.id, &ack_body),
    )
    .await
    .expect("acknowledgement-drop raw request timed out");
    let first_line = discarded_response
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or(&[]);
    let first_line = String::from_utf8_lossy(first_line);
    assert!(
        first_line.starts_with("HTTP/1.1 200") || first_line.starts_with("HTTP/1.0 200"),
        "server did not answer the raw acceptance request with 200: {first_line}"
    );
    let ack_row = wait_for_message_by_key(&pool, functional_room.id, sender.id, &ack_key).await;
    let (retry_status, retry_value, retry_elapsed) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &ack_body,
    )
    .await;
    let ack_retry = accepted_from_response(
        retry_status,
        &retry_value,
        functional_room.id,
        &ack_key,
        retry_elapsed,
    );
    assert_eq!(ack_retry.message_id, ack_row.id);
    assert_same_created_at(
        ack_retry.created_at,
        ack_row.created_at,
        "ack loss created_at",
    );
    let ack_expected = ExpectedMetadata::defaults(expected_options(false, false));
    let ack_sender_frame = wait_for_one_frame(&sender_ws, "message.created", ack_row.id)
        .await
        .value;
    let ack_receiver_frame = wait_for_one_frame(&receiver_ws, "message.created", ack_row.id)
        .await
        .value;
    assert_created_frame_payload(&ack_sender_frame, &ack_retry, &ack_row, &ack_expected);
    assert_created_frame_payload(&ack_receiver_frame, &ack_retry, &ack_row, &ack_expected);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ack_ids = [ack_row.id];
    assert_eq!(
        message_count_by_key(&pool, functional_room.id, sender.id, &ack_key).await,
        1,
        "lost acceptance response plus retry must create one row"
    );
    assert_eq!(
        room_last_seq(&pool, functional_room.id).await,
        ack_before_seq + 1,
        "lost acceptance response plus retry must allocate one room_seq"
    );
    assert_eq!(
        message_count_by_room(&pool, functional_room.id).await,
        ack_before_count + 1
    );
    assert_eq!(search_task_count_by_ids(&pool, &ack_ids).await, 1);
    assert_eq!(room_event_count_by_message(&pool, ack_row.id).await, 1);
    assert_eq!(sender_ws.frames.total_count("message.created", &ack_ids), 1);
    assert_eq!(
        receiver_ws.frames.total_count("message.created", &ack_ids),
        1
    );
    summary.persistent_messages += 1;
    summary.ack_loss_retries += 1;
    println!("v5e2e: dropped acceptance response/retry and conflict checks passed");

    for room in &rooms {
        let warmup_persistent_key = unique("v5e2e-warmup-persistent-");
        let warmup_persistent_body = message_body(
            &warmup_persistent_key,
            "text/plain",
            &format!("v5e2e warmup persistent shard {}", room.shard),
            None,
        );
        send_and_verify_persistent(
            &http,
            &server_base,
            sender_token,
            sender.id,
            *room,
            &warmup_persistent_key,
            &warmup_persistent_body,
            &ExpectedMetadata::defaults(expected_options(false, false)),
            &sender_ws,
            &receiver_ws,
            &pool,
        )
        .await;
        let warmup_ephemeral_key = unique("v5e2e-warmup-ephemeral-");
        let warmup_ephemeral_body = message_body(
            &warmup_ephemeral_key,
            "custom",
            &format!("v5e2e warmup ephemeral shard {}", room.shard),
            Some(json!({"is_online_only": true})),
        );
        send_and_verify_ephemeral(
            &http,
            &server_base,
            sender_token,
            sender.id,
            *room,
            &warmup_ephemeral_key,
            &warmup_ephemeral_body,
            &ExpectedMetadata::defaults(expected_options(true, false)),
            &sender_ws,
            &receiver_ws,
            &pool,
            &mut redis,
        )
        .await;
    }
    println!(
        "v5e2e: functional suite complete; one persistent and one ephemeral warm-up message verified per test room"
    );

    let samples = env::var("SYNCWAVE_E2E_SAMPLES")
        .ok()
        .map(|value| {
            value
                .parse::<usize>()
                .unwrap_or_else(|_| panic!("SYNCWAVE_E2E_SAMPLES must be an integer"))
        })
        .unwrap_or(DEFAULT_SAMPLES);
    assert!(samples > 0, "SYNCWAVE_E2E_SAMPLES must be positive");
    assert_eq!(
        samples % 10,
        0,
        "SYNCWAVE_E2E_SAMPLES must be divisible by every 1/5/10 concurrency tier"
    );
    let mut phases = Vec::new();
    for workload in [Workload::Persistent, Workload::Ephemeral] {
        for concurrency in CONCURRENCY_TIERS {
            println!(
                "v5e2e: starting measured phase workload={} concurrency={} samples={}",
                workload.name(),
                concurrency,
                samples
            );
            let phase = run_performance_phase(
                &http,
                &server_base,
                sender_token,
                &rooms,
                &sender_ws,
                &receiver_ws,
                &pool,
                &mut redis,
                workload,
                concurrency,
                samples,
                &run_id,
            )
            .await;
            println!(
                "v5e2e: phase complete workload={} concurrency={} accept_p50={}ms accept_p95={}ms accept_p99={}ms push_p50={}ms push_p95={}ms push_p99={}ms persist_p50={:?}ms persist_p95={:?}ms persist_p99={:?}ms throughput={}/s",
                phase.workload,
                phase.concurrency,
                phase.accept_ms.p50_ms,
                phase.accept_ms.p95_ms,
                phase.accept_ms.p99_ms,
                phase.push_ms.p50_ms,
                phase.push_ms.p95_ms,
                phase.push_ms.p99_ms,
                phase.persist_ms.as_ref().map(|stats| stats.p50_ms),
                phase.persist_ms.as_ref().map(|stats| stats.p95_ms),
                phase.persist_ms.as_ref().map(|stats| stats.p99_ms),
                phase.accept_throughput_per_s,
            );
            phases.push(phase);
        }
    }

    let mut boundary = serde_json::Map::new();
    let (max_metadata_json, max_metadata_expected) = boundary_max_metadata(receiver.id, false);
    let max_content = "a".repeat(65_536);
    let max_content_key = unique("v5e2e-max-content-");
    let max_content_body = message_body(
        &max_content_key,
        "text/plain",
        &max_content,
        Some(max_metadata_json.clone()),
    );
    let max_content_request_bytes =
        serde_json::to_vec(&max_content_body).expect("serialize max printable body");
    let max_content_request_bytes = max_content_request_bytes.len();
    let (max_content_accepted, max_content_row) = send_and_verify_persistent(
        &http,
        &server_base,
        sender_token,
        sender.id,
        functional_room,
        &max_content_key,
        &max_content_body,
        &max_metadata_expected,
        &sender_ws,
        &receiver_ws,
        &pool,
    )
    .await;
    assert_eq!(
        max_content_row.content.len(),
        65_536,
        "the 64 KiB printable message must be stored without truncation"
    );
    let max_content_frame = receiver_ws
        .frames
        .get(
            "message.created",
            &max_content_accepted.message_id.to_string(),
        )
        .expect("max printable receiver frame");
    let max_content_ws_frame_bytes = max_content_frame.raw_bytes;
    boundary.insert(
        "max_printable_64k_content".to_owned(),
        json!({
            "content_bytes": max_content_row.content.len(),
            "metadata": {
                "at_user_id_list_count": 1,
                "at_all": false,
                "attached_info_bytes": 4096,
                "ex_bytes": 4096,
                "offline_push_info": {
                    "title_bytes": 256,
                    "desc_bytes": 2048,
                    "ex_bytes": 4096,
                    "ios_push_sound_bytes": 128,
                    "ios_badge_count": 1_000_000
                },
                "client_format_version": 2
            },
            "request_body_bytes": max_content_request_bytes,
            "ws_frame_bytes": max_content_ws_frame_bytes,
            "full_pipeline_verified_without_truncation": true
        }),
    );

    let (escaped_metadata_json, escaped_metadata_expected) = boundary_max_metadata(receiver.id, true);
    let escaped_content = "\u{0001}".repeat(65_536);
    let escaped_content_json_bytes =
        serde_json::to_vec(&escaped_content).expect("serialize escaped content");
    let escaped_key = unique("v5e2e-escaped-content-");
    let escaped_body = message_body(
        &escaped_key,
        "text/plain",
        &escaped_content,
        Some(escaped_metadata_json),
    );
    let escaped_request_bytes =
        serde_json::to_vec(&escaped_body).expect("serialize escaped content body");
    let escaped_request_bytes = escaped_request_bytes.len();
    let (escaped_status, escaped_value, escaped_elapsed) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &escaped_body,
    )
    .await;
    let accepted = accepted_from_response(
        escaped_status,
        &escaped_value,
        functional_room.id,
        &escaped_key,
        escaped_elapsed,
    );
    let row = wait_for_message_by_id(&pool, accepted.message_id).await;
    assert_eq!(row.content, escaped_content);
    assert_persisted_metadata(&row, &escaped_metadata_expected);
    let sender_frame = wait_for_one_frame(&sender_ws, "message.created", accepted.message_id)
        .await
        .value;
    let receiver_frame = wait_for_one_frame(&receiver_ws, "message.created", accepted.message_id)
        .await;
    assert_created_frame_payload(&sender_frame, &accepted, &row, &escaped_metadata_expected);
    assert_created_frame_payload(&receiver_frame.value, &accepted, &row, &escaped_metadata_expected);
    let escaped_probe = json!({
        "content_bytes": escaped_content.len(),
        "content_json_literal_bytes": escaped_content_json_bytes.len(),
        "metadata": "max escaped metadata fields, one real room-member mention",
        "request_body_bytes": escaped_request_bytes,
        "http_status": escaped_status.as_u16(),
        "full_pipeline_observed": true,
        "ws_frame_bytes": receiver_frame.raw_bytes
    });
    boundary.insert("escaped_64k_content_real_probe".to_owned(), escaped_probe);

    let oversize_key = unique("v5e2e-oversize-content-");
    let oversize_body = message_body(&oversize_key, "text/plain", &"\u{0001}".repeat(65_537), None);
    let before_seq = room_last_seq(&pool, functional_room.id).await;
    let before_count = message_count_by_room(&pool, functional_room.id).await;
    let (status, response, _) = send_message_timed(
        &http,
        &server_base,
        sender_token,
        functional_room.id,
        &oversize_body,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert_eq!(response.pointer("/error/code").and_then(Value::as_str), Some("invalid_request"));
    assert_eq!(room_last_seq(&pool, functional_room.id).await, before_seq);
    assert_eq!(message_count_by_room(&pool, functional_room.id).await, before_count);
    assert_eq!(
        message_count_by_key(&pool, functional_room.id, sender.id, &oversize_key).await,
        0
    );
    boundary.insert(
        "serialization_size_measurements".to_owned(),
        boundary_serialization_sizes(),
    );

    drop(sender_ws);
    drop(receiver_ws);
    tokio::time::sleep(Duration::from_millis(200)).await;
    push.stop();
    msg_transfer.stop();
    msg_persist.stop();
    gateway_a.stop();
    gateway_b.stop();
    server.stop();
    redis_delete(&mut redis, &owner_keys).await;
    for key in &owner_keys {
        assert!(
            !redis_exists(&mut redis, key).await,
            "test owner key was not removed: {key}"
        );
    }
    reset_test_stream_state(&setup_js).await;
    assert_test_consumers_absent(&setup_js).await;
    setup_client
        .flush()
        .await
        .expect("flush real NATS setup connection");
    println!("v5e2e: stopped child stack and removed test-only owners/consumers");

    summary.message_types = message_types.into_iter().collect();
    let topology = json!({
        "run_id": run_id,
        "shards": TOTAL_SHARDS,
        "live_worker_shards": LIVE_WORKER_SHARDS,
        "test_shard_start": TEST_SHARD_START,
        "test_shard_end": TEST_SHARD_END,
        "rooms": rooms.iter().map(|room| json!({
            "id": room.id.to_string(),
            "shard": room.shard
        })).collect::<Vec<_>>(),
        "gateway_nodes": [node_a, node_b],
        "gateways": 2,
        "accept_entry": "HTTP POST /v1/rooms/{room_id}/messages",
        "v5_ws": "Sec-WebSocket-Protocol: syncwave.ws.v5",
        "pipeline_workers": [
            "collaboration-msgtransfer",
            "collaboration-msgpersist",
            "realtime-push"
        ]
    });
    let notes = json!([
        "Task 3.9 baseline evidence; not a final independent acceptance and not a production capacity claim.",
        "Real collaboration-server, collaboration-msgtransfer, collaboration-msgpersist, realtime-push, two realtime-gateway processes, and live PostgreSQL/Redis/NATS/Identity/Files were used.",
        "The test used shards 16..32 with 32 total shards; the live application workers use 0..16. Live services and NATS were not restarted or switched by this test.",
        "Covered v5 path: HTTP acceptance through Redis sequencing, JetStream fan-out, PostgreSQL persistence and real v5 WebSocket message.created/message.ephemeral delivery.",
        "Full v5 client message.send metadata/options and v5 acknowledgement/sync semantics remain tasks 2.3-2.8; this test does not emulate a v5 client sender.",
        "Current accepted content types (text/plain, image, file, sticker, custom) and current normal-group behavior are covered; typing/stream content, private-chat classification, notification policy, the full 24-case matrix and remaining 8.x parity work are not active here.",
        "The ACK-loss case drops the HTTP acceptance response between the server and client and verifies retry idempotency; internal JetStream ack-loss/redelivery remains evidenced by the task 3.4/3.6 persistence tests.",
        "Latency definitions: accept is HTTP response completion; push is receiver WS first frame arrival minus server message created_at; persist is background observer detection minus server message created_at (10 ms poll).",
        "Before measured phases, one persistent and one ephemeral message per test room were verified as warm-up; those samples are not included in phase reports.",
        "After measured phases, a real 64 KiB printable-content message with maximal printable metadata fields and one real mention was verified through HTTP acceptance, PostgreSQL persistence and v5 WS message.created delivery without truncation.",
        "The serialized event/client-frame size measurement uses the actual Rust message structures with 64 KiB content, 1000 mention IDs and maximal metadata fields; the real escaped-content probe uses one mention and records its actual HTTP result. These are boundary measurements, not a claim of universal 64 KiB support.",
        "The real escaped-content probe result and any non-silent rejection are recorded in the boundary section; a manifest rejection requires a separate limit/spec decision and is not hidden by this baseline.",
        "Real Identity users, group rooms, files and functional message rows remain after the run; only test-only NATS consumers and owner keys are removed."
    ]);
    let report = RunReport {
        generated_at: Utc::now(),
        topology,
        functional: summary,
        phases,
        boundary: Value::Object(boundary),
        notes,
    };
    let report_json = serde_json::to_string_pretty(&report).expect("serialize v5 e2e report");
    println!("\nSYNCWAVE_V5_E2E_REPORT_BEGIN\n{report_json}\nSYNCWAVE_V5_E2E_REPORT_END");
    if let Ok(path) = env::var("SYNCWAVE_E2E_REPORT_PATH") {
        let path = path.trim();
        if !path.is_empty() {
            let path = Path::new(path);
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).expect("create v5 e2e report directory");
                }
            }
            std::fs::write(path, format!("{report_json}\n")).expect("write v5 e2e report");
            println!("v5e2e: wrote baseline report to {}", path.display());
        }
    }
}
