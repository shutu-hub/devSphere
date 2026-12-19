//! Task 8.10 real 80k-corpus search performance and rebuild budget coverage.
//!
//! This test deliberately uses the final search GIN index, the real durable
//! search-task worker and the real HTTP/Identity/PostgreSQL services. It is
//! split into one corpus/rebuild test and one query-budget test:
//!
//! 1. `message_search_performance_corpus_rebuild` seeds the frozen
//!    9,007-room / 80,128-message corpus, rebuilds the projection with one
//!    worker, then rebuilds and measures the GIN index.
//! 2. `message_search_performance_query_budget` registers a real Identity
//!    user, starts the real Collaboration server and measures 1/5/10
//!    concurrent search calls plus EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON).
//!
//! The corpus and budgets are documented in
//! `docs/engineering/openim-messages-acceptance-plan.md` (MSG-PERF-01).

use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, TimeZone, Utc};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    env, fs,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use syncwave_collaboration::message_search_query::MESSAGE_SEARCH_SQL;
use syncwave_platform::id::{random_correlation_id, SnowflakeId};

const PASSWORD: &str = "correct horse battery";
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const PROJECTION_TIMEOUT: Duration = Duration::from_secs(900);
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

const BENCH_ROOM_BASE: i64 = 100_000_000_000_000;
const BENCH_MESSAGE_BASE: i64 = 200_000_000_000_000;
const BENCH_OWNER_ID: i64 = 300_000_000_000_000;
const BENCH_SYNTHETIC_USER_BASE: i64 = 300_000_000_000_001;
const BENCH_SYNTHETIC_MEMBERS_PER_ROOM: i64 = 7;
const BENCH_ROOMS: i64 = 9_007;
const BENCH_MESSAGES: i64 = 80_128;
const BENCH_MEMBERS: i64 = BENCH_ROOMS * (BENCH_SYNTHETIC_MEMBERS_PER_ROOM + 1);
const BENCH_MESSAGE_MAX: i64 = BENCH_MESSAGE_BASE + BENCH_MESSAGES;
const BENCH_ROOM_MAX: i64 = BENCH_ROOM_BASE + BENCH_ROOMS;

const PERF_SAMPLES_PER_OP: usize = 200;
const PERF_LEVELS: [usize; 3] = [1, 5, 10];

// Frozen in the acceptance plan by task 8.10. Do not lower silently.
const MAX_REBUILD_MS: u128 = 600_000;
const MAX_REINDEX_MS: u128 = 60_000;
const MAX_GRAMS_INDEX_BYTES: i64 = 67_108_864;
const MAX_SEARCH_P95_MS: f64 = 80.0;
const MAX_SEARCH_P99_MS: f64 = 100.0;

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
        .timeout(Duration::from_secs(30))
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

    fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    fn assert_running(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                self.child = None;
                panic!(
                    "{} exited before the search performance test completed: {status}",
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

async fn start_server() -> (ChildGuard, String) {
    let port = free_port();
    let base = format!("http://127.0.0.1:{port}");
    let shards = required("SYNCWAVE_MESSAGE_SHARDS");
    let mut server = ChildGuard::spawn(
        "collaboration-server",
        env!("CARGO_BIN_EXE_collaboration-server"),
        &[
            ("SYNCWAVE_BIND", format!("127.0.0.1:{port}")),
            ("SYNCWAVE_MESSAGE_SHARDS", shards),
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "6527".to_string()),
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
            "device": {"name": "message-search-performance-e2e", "platform": "test"}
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

async fn cleanup_benchmark_corpus(pool: &PgPool) {
    let mut tx = pool.begin().await.expect("begin benchmark cleanup");
    for sql in [
        "DELETE FROM message_search_tasks WHERE message_id BETWEEN $1 AND $2",
        "DELETE FROM message_search_documents WHERE message_id BETWEEN $1 AND $2",
        "DELETE FROM messages WHERE id BETWEEN $1 AND $2",
    ] {
        sqlx::query(sql)
            .bind(BENCH_MESSAGE_BASE + 1)
            .bind(BENCH_MESSAGE_MAX)
            .execute(&mut *tx)
            .await
            .expect("delete previous benchmark messages and search rows");
    }
    sqlx::query("DELETE FROM room_members WHERE room_id BETWEEN $1 AND $2")
        .bind(BENCH_ROOM_BASE + 1)
        .bind(BENCH_ROOM_MAX)
        .execute(&mut *tx)
        .await
        .expect("delete previous benchmark memberships");
    sqlx::query("DELETE FROM rooms WHERE id BETWEEN $1 AND $2")
        .bind(BENCH_ROOM_BASE + 1)
        .bind(BENCH_ROOM_MAX)
        .execute(&mut *tx)
        .await
        .expect("delete previous benchmark rooms");
    tx.commit().await.expect("commit benchmark cleanup");
}

async fn seed_benchmark_corpus(pool: &PgPool) {
    let rooms_with_nine = BENCH_MESSAGES - BENCH_ROOMS * 8;
    sqlx::query(
        r#"INSERT INTO rooms (id, type, name, created_by, last_seq, status)
           SELECT $1 + g, 'group', 'Search perf ' || g, $2,
                  CASE WHEN g <= $4 THEN 9 ELSE 8 END, 'active'
           FROM generate_series(1, $3) AS g"#,
    )
    .bind(BENCH_ROOM_BASE)
    .bind(BENCH_OWNER_ID)
    .bind(BENCH_ROOMS)
    .bind(rooms_with_nine)
    .execute(pool)
    .await
    .expect("seed benchmark rooms");

    sqlx::query(
        r#"INSERT INTO room_members
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, min_seq, joined_at)
           SELECT $1 + g, $2, 1, 'owner', 0, 0, 0, now() - interval '2 hours'
           FROM generate_series(1, $3) AS g"#,
    )
    .bind(BENCH_ROOM_BASE)
    .bind(BENCH_OWNER_ID)
    .bind(BENCH_ROOMS)
    .execute(pool)
    .await
    .expect("seed benchmark owner memberships");

    sqlx::query(
        r#"INSERT INTO room_members
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, min_seq, joined_at)
           SELECT $1 + g, $2 + u, 1, 'member', 0, 0, 0, now() - interval '2 hours'
           FROM generate_series(1, $3) AS g
           CROSS JOIN generate_series(1, $4) AS u"#,
    )
    .bind(BENCH_ROOM_BASE)
    .bind(BENCH_SYNTHETIC_USER_BASE)
    .bind(BENCH_ROOMS)
    .bind(BENCH_SYNTHETIC_MEMBERS_PER_ROOM)
    .execute(pool)
    .await
    .expect("seed benchmark synthetic memberships");

    let inserted = sqlx::query(
        r#"WITH nums AS (
               SELECT g AS n FROM generate_series(1, $1) AS g
           ),
           bodies AS (
               SELECT n,
                   'x' || n::text
                   || ' t' || lpad((n % 2000)::text, 4, '0')
                   || ' t' || lpad(((n * 7) % 2000)::text, 4, '0')
                   || ' t' || lpad(((n * 31) % 2000)::text, 4, '0')
                   || ' t' || lpad(((n * 101) % 2000)::text, 4, '0')
                   || ' t' || lpad(((n * 503) % 2000)::text, 4, '0')
                   || ' t' || lpad(((n * 997) % 2000)::text, 4, '0')
                   || CASE WHEN n % 6007 = 0 THEN ' rareterm' ELSE '' END
                   || CASE WHEN n % 1001 = 0 THEN ' commonterm' ELSE '' END
                   || CASE WHEN n % 499 = 0 THEN ' 同频' ELSE '' END
                   || CASE WHEN n % 701 = 0 THEN ' Straße' ELSE '' END
                   || CASE WHEN n % 6997 = 0 THEN ' qz' ELSE '' END
                   || CASE WHEN n % 8009 = 0 THEN ' Ω' ELSE '' END
                   || CASE WHEN n % 21 = 0 THEN ' commonword' ELSE '' END AS body_text
               FROM nums
           ),
           shaped AS (
               SELECT n,
                   CASE WHEN n % 10 = 0 THEN 'custom' ELSE 'text/plain' END AS content_type,
                   CASE WHEN n % 10 = 0
                        THEN json_build_object('body', body_text)::text
                        ELSE body_text
                   END AS content
               FROM bodies
           )
           INSERT INTO messages
             (id, room_id, room_seq, sender_id, client_msg_id, request_hash,
              content_type, content, version, created_at, updated_at)
           SELECT $2 + n,
                  $3 + (((n - 1) % $4) + 1),
                  ((n - 1) / $4) + 1,
                  $5,
                  'perf-' || n,
                  decode(repeat('ab', 32), 'hex'),
                  content_type,
                  content,
                  1,
                  TIMESTAMPTZ '2026-12-01 00:00:00+00' + ((n - 1) * interval '1 second'),
                  TIMESTAMPTZ '2026-12-01 00:00:00+00' + ((n - 1) * interval '1 second')
           FROM shaped"#,
    )
    .bind(BENCH_MESSAGES)
    .bind(BENCH_MESSAGE_BASE)
    .bind(BENCH_ROOM_BASE)
    .bind(BENCH_ROOMS)
    .bind(BENCH_OWNER_ID)
    .execute(pool)
    .await
    .expect("seed benchmark messages");
    assert_eq!(
        inserted.rows_affected(),
        BENCH_MESSAGES as u64,
        "all benchmark messages inserted"
    );
}

async fn benchmark_counts(pool: &PgPool) -> (i64, i64, i64, i64) {
    let rooms: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms WHERE id BETWEEN $1 AND $2")
        .bind(BENCH_ROOM_BASE + 1)
        .bind(BENCH_ROOM_MAX)
        .fetch_one(pool)
        .await
        .expect("count benchmark rooms");
    let messages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE id BETWEEN $1 AND $2")
            .bind(BENCH_MESSAGE_BASE + 1)
            .bind(BENCH_MESSAGE_MAX)
            .fetch_one(pool)
            .await
            .expect("count benchmark messages");
    let members: i64 =
        sqlx::query_scalar("SELECT count(*) FROM room_members WHERE room_id BETWEEN $1 AND $2")
            .bind(BENCH_ROOM_BASE + 1)
            .bind(BENCH_ROOM_MAX)
            .fetch_one(pool)
            .await
            .expect("count benchmark memberships");
    let docs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_search_documents WHERE message_id BETWEEN $1 AND $2",
    )
    .bind(BENCH_MESSAGE_BASE + 1)
    .bind(BENCH_MESSAGE_MAX)
    .fetch_one(pool)
    .await
    .expect("count benchmark search documents");
    (rooms, messages, members, docs)
}

async fn rebuild_tool() -> (i64, u128) {
    let started = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_collaboration-search-rebuild"))
        .output()
        .expect("run real collaboration-search-rebuild");
    let elapsed_ms = started.elapsed().as_millis();
    assert!(
        output.status.success(),
        "collaboration-search-rebuild failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let enqueued = stdout
        .lines()
        .find_map(|line| line.strip_prefix("search_rebuild_enqueued="))
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or_else(|| panic!("missing search_rebuild_enqueued marker: {stdout}"));
    (enqueued, elapsed_ms)
}

async fn wait_for_projection(pool: &PgPool, worker: &mut ChildGuard) -> (i64, i64) {
    let deadline = Instant::now() + PROJECTION_TIMEOUT;
    loop {
        worker.assert_running();
        let (_rooms, messages, _members, docs) = benchmark_counts(pool).await;
        let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM message_search_tasks")
            .fetch_one(pool)
            .await
            .expect("count pending search tasks");
        if docs == BENCH_MESSAGES && pending == 0 {
            return (messages, pending);
        }
        if Instant::now() >= deadline {
            panic!(
                "projection rebuild timed out: docs={docs} expected={BENCH_MESSAGES} pending_tasks={pending}"
            );
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn analyze_corpus(pool: &PgPool) {
    for table in [
        "message_search_documents",
        "messages",
        "rooms",
        "room_members",
        "user_blocks",
    ] {
        sqlx::query(&format!("ANALYZE {table}"))
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("ANALYZE {table} failed: {error}"));
    }
}

#[derive(Debug)]
struct IndexSizes {
    grams_index_bytes: i64,
    documents_indexes_bytes: i64,
    documents_table_bytes: i64,
    database_bytes: i64,
}

async fn index_sizes(pool: &PgPool) -> IndexSizes {
    let (grams_index_bytes, documents_indexes_bytes, documents_table_bytes, database_bytes) =
        sqlx::query_as::<_, (i64, i64, i64, i64)>(
            "SELECT pg_relation_size('message_search_documents_grams_idx')::bigint, \
                    pg_indexes_size('message_search_documents')::bigint, \
                    pg_total_relation_size('message_search_documents')::bigint, \
                    pg_database_size(current_database())::bigint",
        )
        .fetch_one(pool)
        .await
        .expect("measure search index and database sizes");
    IndexSizes {
        grams_index_bytes,
        documents_indexes_bytes,
        documents_table_bytes,
        database_bytes,
    }
}

fn process_cpu_ticks(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, tail) = stat.rsplit_once(')')?;
    let fields: Vec<&str> = tail.split_whitespace().collect();
    let utime = fields.get(11)?.parse::<u64>().ok()?;
    let stime = fields.get(12)?.parse::<u64>().ok()?;
    Some(utime + stime)
}

fn process_rss_kb(pid: u32) -> Option<i64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status.lines().find_map(|line| {
        line.strip_prefix("VmRSS:")?
            .split_whitespace()
            .next()?
            .parse::<i64>()
            .ok()
    })
}

struct SamplerMetrics {
    max_connections: AtomicI64,
    max_active: AtomicI64,
    max_lock_waiters: AtomicI64,
    max_rss_kb: AtomicI64,
}

impl SamplerMetrics {
    fn new() -> Self {
        Self {
            max_connections: AtomicI64::new(0),
            max_active: AtomicI64::new(0),
            max_lock_waiters: AtomicI64::new(0),
            max_rss_kb: AtomicI64::new(0),
        }
    }
}

struct SamplerHandle {
    stop: Arc<AtomicBool>,
    handle: tokio::task::JoinHandle<()>,
    metrics: Arc<SamplerMetrics>,
}

fn spawn_sampler(pool: PgPool, server_pid: u32) -> SamplerHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let metrics = Arc::new(SamplerMetrics::new());
    let stop_task = stop.clone();
    let metrics_task = metrics.clone();
    let handle = tokio::spawn(async move {
        loop {
            if stop_task.load(Ordering::Relaxed) {
                break;
            }
            if let Ok(Some((connections, active, lock_waiters))) =
                sqlx::query_as::<_, (i64, i64, i64)>(
                    "SELECT \
                       (SELECT count(*) FROM pg_stat_activity WHERE datname = current_database())::bigint, \
                       (SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND state = 'active')::bigint, \
                       (SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock')::bigint",
                )
                .fetch_optional(&pool)
                .await
            {
                metrics_task
                    .max_connections
                    .fetch_max(connections, Ordering::Relaxed);
                metrics_task.max_active.fetch_max(active, Ordering::Relaxed);
                metrics_task
                    .max_lock_waiters
                    .fetch_max(lock_waiters, Ordering::Relaxed);
            }
            if let Some(rss) = process_rss_kb(server_pid) {
                metrics_task.max_rss_kb.fetch_max(rss, Ordering::Relaxed);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });
    SamplerHandle {
        stop,
        handle,
        metrics,
    }
}

async fn stop_sampler(sampler: SamplerHandle) -> Arc<SamplerMetrics> {
    sampler.stop.store(true, Ordering::Relaxed);
    let _ = sampler.handle.await;
    sampler.metrics
}

struct MarkerGuard {
    path: Option<PathBuf>,
}

impl Drop for MarkerGuard {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
    }
}

fn create_benchmark_marker() -> MarkerGuard {
    let Ok(dir) = env::var("SYNCWAVE_PERF_OUTPUT_DIR") else {
        return MarkerGuard { path: None };
    };
    let dir = PathBuf::from(dir);
    fs::create_dir_all(&dir).expect("create performance output directory");
    let path = dir.join("perf-benchmark.active");
    fs::write(&path, b"active\n").expect("create benchmark active marker");
    MarkerGuard { path: Some(path) }
}

fn output_dir() -> Option<PathBuf> {
    env::var("SYNCWAVE_PERF_OUTPUT_DIR").ok().map(PathBuf::from)
}

#[derive(Clone)]
struct QueryCase {
    name: &'static str,
    body: Value,
    query: String,
    room_ids: Option<Vec<i64>>,
    content_types: Option<Vec<String>>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    cursor: Option<(DateTime<Utc>, i64)>,
    limit: i64,
    expected_len: Option<usize>,
    expect_next_cursor: Option<bool>,
}

#[allow(clippy::too_many_arguments)]
fn query_case(
    name: &'static str,
    query: &'static str,
    room_ids: Option<Vec<i64>>,
    content_types: Option<Vec<String>>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    cursor_token: Option<String>,
    cursor: Option<(DateTime<Utc>, i64)>,
    limit: i64,
    expected_len: Option<usize>,
    expect_next_cursor: Option<bool>,
) -> QueryCase {
    let mut body = serde_json::Map::new();
    body.insert("query".to_string(), json!(query));
    if let Some(room_ids) = &room_ids {
        body.insert(
            "room_ids".to_string(),
            Value::Array(room_ids.iter().map(|id| json!(id.to_string())).collect()),
        );
    }
    if let Some(content_types) = &content_types {
        body.insert("content_types".to_string(), json!(content_types));
    }
    if let Some(from) = from {
        body.insert(
            "from".to_string(),
            json!(from.to_rfc3339_opts(SecondsFormat::Secs, true)),
        );
    }
    if let Some(to) = to {
        body.insert(
            "to".to_string(),
            json!(to.to_rfc3339_opts(SecondsFormat::Secs, true)),
        );
    }
    if let Some(cursor_token) = &cursor_token {
        body.insert("cursor".to_string(), json!(cursor_token));
    }
    body.insert("limit".to_string(), json!(limit));
    QueryCase {
        name,
        body: Value::Object(body),
        query: query.to_string(),
        room_ids,
        content_types,
        from,
        to,
        cursor,
        limit,
        expected_len,
        expect_next_cursor,
    }
}

fn benchmark_base_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0)
        .single()
        .expect("valid benchmark base time")
}

async fn search_ok(client: &Client, base: &str, token: &str, body: &Value) -> Value {
    let response = client
        .post(format!("{base}/v1/messages/search"))
        .bearer_auth(token)
        .json(body)
        .send()
        .await
        .expect("real message search request");
    let status = response.status();
    let body: Value = response.json().await.expect("message search JSON response");
    assert_eq!(status, StatusCode::OK, "message search failed: {body}");
    body
}

async fn validate_case(client: &Client, base: &str, token: &str, case: &QueryCase) {
    let body = search_ok(client, base, token, &case.body).await;
    let messages = body["messages"]
        .as_array()
        .unwrap_or_else(|| panic!("messages array missing for {}: {body}", case.name));
    assert!(
        messages.len() <= case.limit as usize,
        "{} returned more than requested limit",
        case.name
    );
    if let Some(expected) = case.expected_len {
        assert_eq!(
            messages.len(),
            expected,
            "unexpected result count for operation {}",
            case.name
        );
    } else {
        assert!(
            !messages.is_empty(),
            "operation {} must return at least one result",
            case.name
        );
    }
    if let Some(expected) = case.expect_next_cursor {
        assert_eq!(
            body.get("next_cursor").is_some(),
            expected,
            "unexpected next_cursor presence for operation {}",
            case.name
        );
    }
}

struct PlanNode {
    node_type: String,
    relation: Option<String>,
    index: Option<String>,
}

fn collect_plan_nodes(node: &Value, nodes: &mut Vec<PlanNode>) {
    let node_type = node["Node Type"].as_str().unwrap_or_default();
    nodes.push(PlanNode {
        node_type: node_type.to_string(),
        relation: node["Relation Name"].as_str().map(str::to_string),
        index: node["Index Name"].as_str().map(str::to_string),
    });
    if let Some(children) = node["Plans"].as_array() {
        for child in children {
            collect_plan_nodes(child, nodes);
        }
    }
}

async fn explain_case(
    pool: &PgPool,
    user_id: SnowflakeId,
    case: &QueryCase,
) -> (f64, bool, Vec<String>, Vec<String>) {
    let sql = format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {MESSAGE_SEARCH_SQL}");
    let content_types: Vec<String> = case
        .content_types
        .clone()
        .unwrap_or_else(|| SEARCHABLE_TYPES.iter().map(|s| s.to_string()).collect());
    let (cursor_at, cursor_id) = match case.cursor {
        Some((at, id)) => (Some(at), Some(id)),
        None => (None, None),
    };
    let plan: Value = sqlx::query_scalar(&sql)
        .bind(user_id)
        .bind(case.room_ids.clone())
        .bind(&content_types)
        .bind(case.from)
        .bind(case.to)
        .bind(cursor_at)
        .bind(cursor_id)
        .bind(&case.query)
        .bind(case.limit + 1)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|error| panic!("EXPLAIN failed for {}: {error}", case.name));

    if let Some(dir) = output_dir() {
        fs::create_dir_all(&dir).expect("create EXPLAIN output directory");
        fs::write(
            dir.join(format!("perf-explain-{}.json", case.name)),
            serde_json::to_string_pretty(&plan).expect("serialize EXPLAIN JSON"),
        )
        .expect("write EXPLAIN JSON");
    }

    let document = plan.get(0).unwrap_or(&plan);
    let mut nodes = Vec::new();
    collect_plan_nodes(&document["Plan"], &mut nodes);
    let index_names = nodes
        .iter()
        .filter_map(|node| node.index.clone())
        .collect::<Vec<_>>();
    let seq_scan_relations = nodes
        .iter()
        .filter(|node| node.node_type == "Seq Scan")
        .filter_map(|node| node.relation.clone())
        .collect::<Vec<_>>();
    assert!(
        index_names
            .iter()
            .any(|name| name.starts_with("message_search_documents_")),
        "{} must use a message_search_documents index; indexes={index_names:?}",
        case.name
    );
    if case.room_ids.is_none() {
        assert!(
            index_names
                .iter()
                .any(|name| name == "message_search_documents_grams_idx"),
            "{} must use the folded-gram GIN index; indexes={index_names:?}",
            case.name
        );
    }
    let seq_scan_documents = nodes.iter().any(|node| {
        node.node_type == "Seq Scan" && node.relation.as_deref() == Some("message_search_documents")
    });
    assert!(
        !seq_scan_documents,
        "{} must not sequentially scan message_search_documents",
        case.name
    );
    for table in ["messages", "rooms", "room_members"] {
        assert!(
            !nodes
                .iter()
                .any(|node| node.node_type == "Seq Scan"
                    && node.relation.as_deref() == Some(table)),
            "{} must not sequentially scan {table}",
            case.name
        );
    }
    let execution_ms = document["Execution Time"].as_f64().unwrap_or_default();
    println!(
        "PERF_EXPLAIN op={} execution_ms={execution_ms:.3} indexes={:?} seq_scan_relations={:?}",
        case.name, index_names, seq_scan_relations
    );
    (
        execution_ms,
        seq_scan_documents,
        index_names,
        seq_scan_relations,
    )
}

async fn postgres_stats(pool: &PgPool) -> (i64, i64, i64) {
    sqlx::query_as::<_, (i64, i64, i64)>(
        "SELECT \
           COALESCE((SELECT seq_scan FROM pg_stat_user_tables \
                     WHERE schemaname = 'public' AND relname = 'message_search_documents'), 0)::bigint, \
           COALESCE((SELECT idx_scan FROM pg_stat_user_tables \
                     WHERE schemaname = 'public' AND relname = 'message_search_documents'), 0)::bigint, \
           COALESCE((SELECT idx_scan FROM pg_stat_user_indexes \
                     WHERE schemaname = 'public' \
                       AND indexrelname = 'message_search_documents_grams_idx'), 0)::bigint",
    )
    .fetch_one(pool)
    .await
    .expect("read PostgreSQL search statistics")
}

fn percentile(sorted: &[Duration], percentile: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() as f64 * percentile).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[index].as_secs_f64() * 1000.0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "explicit real-dependency performance run required"]
async fn message_search_performance_corpus_rebuild() {
    let runtime = runtime_pool().await;
    let migrator = migrator_pool().await;

    cleanup_benchmark_corpus(&runtime).await;
    let seed_started = Instant::now();
    seed_benchmark_corpus(&runtime).await;
    let seed_ms = seed_started.elapsed().as_millis();
    let (rooms, messages, members, docs) = benchmark_counts(&runtime).await;
    assert_eq!(rooms, BENCH_ROOMS, "benchmark room count");
    assert_eq!(messages, BENCH_MESSAGES, "benchmark message count");
    assert_eq!(members, BENCH_MEMBERS, "benchmark membership count");
    assert_eq!(
        docs, 0,
        "projection must start empty after benchmark cleanup"
    );
    println!(
        "PERF_CORPUS rooms={rooms} messages={messages} members={members} custom_messages={} seed_ms={seed_ms}",
        BENCH_MESSAGES / 10
    );

    let rebuild_started = Instant::now();
    let (enqueued, enqueue_ms) = rebuild_tool().await;
    let worker_started = Instant::now();
    let mut worker = start_search_worker();
    let (messages, pending) = wait_for_projection(&runtime, &mut worker).await;
    let worker_ms = worker_started.elapsed().as_millis();
    let total_rebuild_ms = rebuild_started.elapsed().as_millis();
    worker.stop();
    let (_rooms, _messages, _members, docs) = benchmark_counts(&runtime).await;
    assert_eq!(messages, BENCH_MESSAGES);
    assert_eq!(pending, 0);
    assert_eq!(docs, BENCH_MESSAGES, "projection document count");
    println!(
        "PERF_REBUILD enqueued={enqueued} enqueue_ms={enqueue_ms} worker_ms={worker_ms} total_ms={total_rebuild_ms} docs={docs} pending_tasks={pending}"
    );

    analyze_corpus(&migrator).await;
    let before = index_sizes(&migrator).await;
    let reindex_started = Instant::now();
    sqlx::query("REINDEX INDEX CONCURRENTLY message_search_documents_grams_idx")
        .execute(&migrator)
        .await
        .expect("rebuild real search GIN index concurrently");
    let reindex_ms = reindex_started.elapsed().as_millis();
    analyze_corpus(&migrator).await;
    let after = index_sizes(&migrator).await;
    println!(
        "PERF_INDEX before_grams_bytes={} after_grams_bytes={} documents_indexes_bytes={} documents_table_bytes={} database_bytes={} rows={}",
        before.grams_index_bytes,
        after.grams_index_bytes,
        after.documents_indexes_bytes,
        after.documents_table_bytes,
        after.database_bytes,
        docs
    );
    println!("PERF_REINDEX index_ms={reindex_ms}");

    assert!(
        total_rebuild_ms <= MAX_REBUILD_MS,
        "full projection rebuild budget exceeded: {total_rebuild_ms}ms > {MAX_REBUILD_MS}ms"
    );
    assert!(
        reindex_ms <= MAX_REINDEX_MS,
        "GIN index rebuild budget exceeded: {reindex_ms}ms > {MAX_REINDEX_MS}ms"
    );
    assert!(
        after.grams_index_bytes <= MAX_GRAMS_INDEX_BYTES,
        "GIN index size budget exceeded: {} > {MAX_GRAMS_INDEX_BYTES} bytes",
        after.grams_index_bytes
    );
    println!(
        "PERF_SETUP ok=true rebuild_budget_ms={MAX_REBUILD_MS} reindex_budget_ms={MAX_REINDEX_MS} index_budget_bytes={MAX_GRAMS_INDEX_BYTES}"
    );
    runtime.close().await;
    migrator.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "explicit real-dependency performance run required"]
async fn message_search_performance_query_budget() {
    let runtime = runtime_pool().await;
    let migrator = migrator_pool().await;
    let (_rooms, messages, _members, docs) = benchmark_counts(&runtime).await;
    assert_eq!(messages, BENCH_MESSAGES, "corpus setup must run first");
    assert_eq!(docs, BENCH_MESSAGES, "projected corpus must be complete");

    let client = http_client();
    let identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let (user_id, token) = register_account(&client, &identity_base, "searchperf").await;
    let inserted = sqlx::query(
        r#"INSERT INTO room_members
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, min_seq, joined_at)
           SELECT $1 + g, $2, 1, 'member', 0, 0, 0, now() - interval '1 hour'
           FROM generate_series(1, $3) AS g
           ON CONFLICT DO NOTHING"#,
    )
    .bind(BENCH_ROOM_BASE)
    .bind(user_id)
    .bind(BENCH_ROOMS)
    .execute(&runtime)
    .await
    .expect("register benchmark query user in every room");
    assert_eq!(
        inserted.rows_affected(),
        BENCH_ROOMS as u64,
        "benchmark query user membership count"
    );
    // The benchmark caller is intentionally a member of every room. Refresh
    // room_members statistics after the large synthetic membership insert so
    // PostgreSQL estimates that fan-out instead of treating the new user as
    // an unseen equality value.
    sqlx::query("ANALYZE room_members")
        .execute(&migrator)
        .await
        .expect("analyze benchmark room memberships");
    let base_time = benchmark_base_time();
    let (mut server, base) = start_server().await;

    let first_page = search_ok(
        &client,
        &base,
        &token,
        &json!({"query": "commonterm", "limit": 10}),
    )
    .await;
    let first_messages = first_page["messages"]
        .as_array()
        .expect("commonterm first page messages");
    assert_eq!(first_messages.len(), 10, "commonterm first page size");
    let cursor_token = first_page["next_cursor"]
        .as_str()
        .expect("commonterm first page cursor")
        .to_string();
    let last = first_messages
        .last()
        .expect("commonterm first page last message");
    let cursor_at = DateTime::parse_from_rfc3339(
        last["created_at"]
            .as_str()
            .expect("cursor message created_at"),
    )
    .expect("cursor message timestamp")
    .with_timezone(&Utc);
    let cursor_id = snowflake(&last["id"]).get();

    let cases = vec![
        query_case(
            "rare",
            "rareterm",
            None,
            None,
            None,
            None,
            None,
            None,
            50,
            Some(13),
            Some(false),
        ),
        query_case(
            "common",
            "commonterm",
            None,
            None,
            None,
            None,
            None,
            None,
            50,
            Some(50),
            Some(true),
        ),
        query_case(
            "unicode",
            "同频",
            None,
            None,
            None,
            None,
            None,
            None,
            50,
            Some(50),
            Some(true),
        ),
        query_case(
            "casefold",
            "strasse",
            None,
            None,
            None,
            None,
            None,
            None,
            50,
            Some(50),
            Some(true),
        ),
        query_case(
            "broad",
            "commonword",
            None,
            None,
            None,
            None,
            None,
            None,
            50,
            Some(50),
            Some(true),
        ),
        query_case(
            "token",
            "t0042",
            None,
            None,
            None,
            None,
            None,
            None,
            50,
            Some(50),
            Some(true),
        ),
        query_case(
            "short-two",
            "qz",
            None,
            None,
            None,
            None,
            None,
            None,
            50,
            Some(11),
            Some(false),
        ),
        query_case(
            "short-one",
            "Ω",
            None,
            None,
            None,
            None,
            None,
            None,
            50,
            Some(10),
            Some(false),
        ),
        query_case(
            "type-filter",
            "commonterm",
            None,
            Some(vec!["custom".to_string()]),
            None,
            None,
            None,
            None,
            50,
            Some(8),
            Some(false),
        ),
        query_case(
            "room-filter",
            "commonterm",
            Some(vec![BENCH_ROOM_BASE + 1001]),
            None,
            None,
            None,
            None,
            None,
            50,
            Some(1),
            Some(false),
        ),
        query_case(
            "time-filter",
            "commonterm",
            None,
            None,
            Some(base_time + ChronoDuration::seconds(40_000)),
            Some(base_time + ChronoDuration::seconds(80_500)),
            None,
            None,
            50,
            Some(41),
            Some(false),
        ),
        query_case(
            "cursor",
            "commonterm",
            None,
            None,
            None,
            None,
            Some(cursor_token),
            Some((cursor_at, cursor_id)),
            10,
            Some(10),
            Some(true),
        ),
    ];

    for case in &cases {
        validate_case(&client, &base, &token, case).await;
    }
    for _ in 0..2 {
        for case in &cases {
            let body = search_ok(&client, &base, &token, &case.body).await;
            assert!(
                body["messages"].is_array(),
                "warmup response for {} lacks messages",
                case.name
            );
        }
    }

    for case in &cases {
        explain_case(&runtime, user_id, case).await;
        server.assert_running();
    }

    let stats_before = postgres_stats(&runtime).await;
    let server_pid = server
        .pid()
        .expect("collaboration server pid for resource sampling");
    let _marker = create_benchmark_marker();
    let mut worst_p95 = 0.0_f64;
    let mut worst_p99 = 0.0_f64;
    let mut total_samples = 0usize;
    let mut total_failures = 0usize;

    for concurrency in PERF_LEVELS {
        let total = cases.len() * PERF_SAMPLES_PER_OP;
        let results = Arc::new(Mutex::new(Vec::with_capacity(total)));
        let errors = Arc::new(Mutex::new(Vec::<String>::new()));
        let next = Arc::new(AtomicUsize::new(0));
        let cases = Arc::new(cases.clone());
        let client = Arc::new(client.clone());
        let token = Arc::new(token.clone());
        let base = Arc::new(base.clone());
        let sampler = spawn_sampler(runtime.clone(), server_pid);
        let cpu_before = process_cpu_ticks(server_pid).unwrap_or_default();
        let tier_started = Instant::now();

        let mut handles = Vec::new();
        for _ in 0..concurrency {
            let results = results.clone();
            let errors = errors.clone();
            let next = next.clone();
            let cases = cases.clone();
            let client = client.clone();
            let token = token.clone();
            let base = base.clone();
            handles.push(tokio::spawn(async move {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= total {
                        break;
                    }
                    let case_index = index % cases.len();
                    let case = &cases[case_index];
                    let started = Instant::now();
                    let result = client
                        .post(format!("{}/v1/messages/search", base.as_str()))
                        .bearer_auth(token.as_str())
                        .json(&case.body)
                        .send()
                        .await;
                    let (ok, error) = match result {
                        Ok(response) => {
                            let status = response.status();
                            let body = response.json::<Value>().await.ok();
                            let ok = status == StatusCode::OK
                                && body
                                    .as_ref()
                                    .and_then(|body| body.get("messages"))
                                    .is_some_and(Value::is_array);
                            let error = if ok {
                                None
                            } else {
                                Some(format!("op={} status={status} body={body:?}", case.name))
                            };
                            (ok, error)
                        }
                        Err(error) => (
                            false,
                            Some(format!("op={} request_error={error}", case.name)),
                        ),
                    };
                    if let Some(error) = error {
                        errors.lock().unwrap().push(error);
                    }
                    results
                        .lock()
                        .unwrap()
                        .push((case_index, started.elapsed(), ok));
                }
            }));
        }
        for handle in handles {
            handle.await.expect("search performance worker");
        }
        let wall = tier_started.elapsed();
        let metrics = stop_sampler(sampler).await;
        let cpu_after = process_cpu_ticks(server_pid).unwrap_or(cpu_before);
        server.assert_running();

        let records = results.lock().unwrap().clone();
        let errors = errors.lock().unwrap().clone();
        assert!(
            records.len() == total,
            "expected {total} search samples, got {}",
            records.len()
        );
        let failures = records.iter().filter(|(_, _, ok)| !ok).count();
        assert!(
            failures == 0,
            "search performance failures={failures}: {:?}",
            errors.iter().take(5).collect::<Vec<_>>()
        );
        let mut all = Vec::with_capacity(records.len());
        let mut by_op: Vec<Vec<Duration>> = vec![Vec::new(); cases.len()];
        let mut failures_by_op = vec![0usize; cases.len()];
        for (case_index, duration, ok) in &records {
            if *ok {
                all.push(*duration);
                by_op[*case_index].push(*duration);
            } else {
                failures_by_op[*case_index] += 1;
            }
        }
        all.sort();
        let p50 = percentile(&all, 0.50);
        let p95 = percentile(&all, 0.95);
        let p99 = percentile(&all, 0.99);
        worst_p95 = worst_p95.max(p95);
        worst_p99 = worst_p99.max(p99);
        total_samples += all.len();
        total_failures += failures;
        let cpu_ms = cpu_after.saturating_sub(cpu_before) as f64 * 10.0;
        let cpu_pct = if wall.as_secs_f64() > 0.0 {
            cpu_ms / (wall.as_secs_f64() * 1000.0) * 100.0
        } else {
            0.0
        };
        println!(
            "PERF_LEVEL concurrency={concurrency} samples={} ok={} failed={failures} wall_ms={:.1} throughput_rps={:.1} p50_ms={p50:.3} p95_ms={p95:.3} p99_ms={p99:.3}",
            total,
            all.len(),
            wall.as_millis() as f64,
            total as f64 / wall.as_secs_f64().max(f64::EPSILON),
        );
        for (case_index, case) in cases.iter().enumerate() {
            let mut durations = by_op[case_index].clone();
            durations.sort();
            assert_eq!(
                durations.len() + failures_by_op[case_index],
                PERF_SAMPLES_PER_OP,
                "operation {} sample count at concurrency {concurrency}",
                case.name
            );
            println!(
                "PERF_OP concurrency={concurrency} op={} samples={} failed={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3}",
                case.name,
                durations.len(),
                failures_by_op[case_index],
                percentile(&durations, 0.50),
                percentile(&durations, 0.95),
                percentile(&durations, 0.99),
            );
        }
        println!(
            "PERF_RESOURCE concurrency={concurrency} server_cpu_pct={cpu_pct:.2} server_rss_max_kb={} pg_connections_max={} pg_active_max={} lock_waiters_max={}",
            metrics.max_rss_kb.load(Ordering::Relaxed),
            metrics.max_connections.load(Ordering::Relaxed),
            metrics.max_active.load(Ordering::Relaxed),
            metrics.max_lock_waiters.load(Ordering::Relaxed),
        );
        assert!(
            p95 <= MAX_SEARCH_P95_MS,
            "search P95 budget exceeded at concurrency {concurrency}: {p95:.3}ms > {MAX_SEARCH_P95_MS}ms"
        );
        assert!(
            p99 <= MAX_SEARCH_P99_MS,
            "search P99 budget exceeded at concurrency {concurrency}: {p99:.3}ms > {MAX_SEARCH_P99_MS}ms"
        );
    }

    let stats_after = postgres_stats(&runtime).await;
    let worst_all = records_max(&stats_before, &stats_after);
    println!(
        "PERF_PG_STATS docs_seq_scan_delta={} docs_idx_scan_delta={} grams_idx_scan_delta={} total_samples={total_samples} total_failures={total_failures}",
        worst_all.0, worst_all.1, worst_all.2
    );
    println!(
        "PERF_QUERY ok=true total_samples={total_samples} total_failures={total_failures} worst_p95_ms={worst_p95:.3} worst_p99_ms={worst_p99:.3} p95_budget_ms={MAX_SEARCH_P95_MS} p99_budget_ms={MAX_SEARCH_P99_MS} sample_per_op={PERF_SAMPLES_PER_OP} levels=1,5,10"
    );

    drop(_marker);
    server.stop();
    runtime.close().await;
    migrator.close().await;
}

fn records_max(before: &(i64, i64, i64), after: &(i64, i64, i64)) -> (i64, i64, i64) {
    (
        after.0.saturating_sub(before.0),
        after.1.saturating_sub(before.1),
        after.2.saturating_sub(before.2),
    )
}
