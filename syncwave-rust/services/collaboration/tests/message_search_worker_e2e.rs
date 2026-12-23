//! Real PostgreSQL E2E coverage for task 8.8: durable search-task projection,
//! stream final gating, recall/delete projection removal, stale-version guard,
//! bounded retry across worker restart, rebuild, and orphan cleanup.
//!
//! The test seeds authoritative messages and durable search tasks in the
//! isolated Collaboration database, then runs the real
//! `collaboration-search-worker` and `collaboration-search-rebuild` binaries.
//! It uses no Redis/NATS/Identity or in-memory substitute for the projection.

use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    env,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tokio::time::sleep;

const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_PROBE_VERSION: i32 = 2;

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing real test environment: {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn configure_isolated_process(command: &mut Command, pg_url: &str) {
    command.env_clear();
    for key in ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"] {
        if let Ok(value) = env::var(key) {
            command.env(key, value);
        }
    }
    command
        .env("SYNCWAVE_POSTGRES_URL", pg_url)
        .env("RUST_LOG", "info");
}

struct ChildGuard {
    label: String,
    child: Option<Child>,
}

impl ChildGuard {
    fn spawn_worker(pg_url: &str) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_collaboration-search-worker"));
        configure_isolated_process(&mut command, pg_url);
        command
            .env("SYNCWAVE_SEARCH_POLL_MS", "25")
            .env("SYNCWAVE_SEARCH_RETRY_BASE_MS", "100")
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let child = command.spawn().expect("spawn real search worker");
        Self {
            label: "collaboration-search-worker".to_owned(),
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
                    "{} exited before the search worker test completed: {status}",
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

async fn seed_room(pool: &PgPool, room_id: SnowflakeId, owner: SnowflakeId) {
    sqlx::query(
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES ($1, 'group', 'Search worker E2E', $2)",
    )
    .bind(room_id)
    .bind(owner)
    .execute(pool)
    .await
    .expect("seed real room");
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
    version: i32,
) {
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, version) \
         VALUES ($1, $2, $3, $4, $5, decode(repeat('ab', 32), 'hex'), $6, $7, $8)",
    )
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender_id)
    .bind(unique("search-e2e-"))
    .bind(content_type)
    .bind(content)
    .bind(version)
    .execute(pool)
    .await
    .expect("seed real message");
}

async fn insert_task(pool: &PgPool, message_id: SnowflakeId, version: i32, operation: &str) {
    sqlx::query(
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES ($1, $2, $3) ON CONFLICT (message_id, message_version, operation) DO NOTHING",
    )
    .bind(message_id)
    .bind(version)
    .bind(operation)
    .execute(pool)
    .await
    .expect("insert durable search task");
}

async fn task_count_for_ids(pool: &PgPool, ids: &[SnowflakeId]) -> i64 {
    let mut count = 0;
    for id in ids {
        let value: i64 =
            sqlx::query_scalar("SELECT count(*) FROM message_search_tasks WHERE message_id = $1")
                .bind(id)
                .fetch_one(pool)
                .await
                .expect("count real search tasks");
        count += value;
    }
    count
}

async fn document(pool: &PgPool, message_id: SnowflakeId) -> Option<(i32, String)> {
    sqlx::query_as(
        "SELECT message_version, content FROM message_search_documents WHERE message_id = $1",
    )
    .bind(message_id)
    .fetch_optional(pool)
    .await
    .expect("read real search document")
}

async fn wait_document(
    pool: &PgPool,
    child: &mut ChildGuard,
    message_id: SnowflakeId,
    expected_version: i32,
    expected_content: &str,
) {
    let deadline = Instant::now() + SEARCH_TIMEOUT;
    loop {
        child.assert_running();
        if let Some((version, content)) = document(pool, message_id).await {
            assert_eq!(version, expected_version, "search document version");
            assert_eq!(content, expected_content, "search document text");
            return;
        }
        if Instant::now() >= deadline {
            panic!("search document for message {message_id} was not projected");
        }
        sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_document_absent(pool: &PgPool, child: &mut ChildGuard, message_id: SnowflakeId) {
    let deadline = Instant::now() + SEARCH_TIMEOUT;
    loop {
        child.assert_running();
        if document(pool, message_id).await.is_none() {
            return;
        }
        if Instant::now() >= deadline {
            panic!("search document for message {message_id} was not removed");
        }
        sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_task_gone(
    pool: &PgPool,
    child: &mut ChildGuard,
    message_id: SnowflakeId,
    version: i32,
    operation: &str,
) {
    let deadline = Instant::now() + SEARCH_TIMEOUT;
    loop {
        child.assert_running();
        let remaining: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM message_search_tasks \
             WHERE message_id = $1 AND message_version = $2 AND operation = $3",
        )
        .bind(message_id)
        .bind(version)
        .bind(operation)
        .fetch_one(pool)
        .await
        .expect("count pending real search task");
        if remaining == 0 {
            return;
        }
        if Instant::now() >= deadline {
            panic!("search task {message_id}/{version}/{operation} was not consumed");
        }
        sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_retry_attempt(
    pool: &PgPool,
    child: &mut ChildGuard,
    message_id: SnowflakeId,
    version: i32,
) -> i32 {
    let deadline = Instant::now() + SEARCH_TIMEOUT;
    loop {
        child.assert_running();
        let row: Option<(i32, Option<String>)> = sqlx::query_as(
            "SELECT attempts, last_error_code FROM message_search_tasks \
             WHERE message_id = $1 AND message_version = $2 AND operation = 'upsert'",
        )
        .bind(message_id)
        .bind(version)
        .fetch_optional(pool)
        .await
        .expect("read retry state");
        if let Some((attempts, Some(code))) = row {
            if attempts >= 1 {
                assert_eq!(code, "message_search_version_pending");
                assert!(
                    document(pool, message_id).await.is_none(),
                    "a version-pending task must not project"
                );
                return attempts;
            }
        }
        if Instant::now() >= deadline {
            panic!("search task for message {message_id} did not record a retry");
        }
        sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_all_tasks_gone(pool: &PgPool, child: &mut ChildGuard, ids: &[SnowflakeId]) {
    let deadline = Instant::now() + SEARCH_TIMEOUT;
    loop {
        child.assert_running();
        if task_count_for_ids(pool, ids).await == 0 {
            return;
        }
        if Instant::now() >= deadline {
            panic!("search tasks were not fully consumed");
        }
        sleep(Duration::from_millis(20)).await;
    }
}

async fn run_rebuild(pg_url: &str) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_collaboration-search-rebuild"));
    configure_isolated_process(&mut command, pg_url);
    let output = command
        .stdin(Stdio::null())
        .output()
        .expect("run real search rebuild tool");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "search rebuild failed: stdout={stdout} stderr={stderr}"
    );
    stdout
}

fn enqueued_count(stdout: &str) -> u64 {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("search_rebuild_enqueued="))
        .unwrap_or_else(|| panic!("search rebuild marker missing: {stdout}"))
        .trim()
        .parse::<u64>()
        .expect("numeric search rebuild count")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated real PostgreSQL with all current final Collaboration migrations"]
async fn search_projection_is_durable_retryable_rebuildable_and_permission_safe() {
    let pg_url = required("SYNCWAVE_POSTGRES_URL");
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&pg_url)
        .await
        .expect("connect isolated Collaboration PostgreSQL");
    let generator = IdGenerator::new(IdNamespace::Test, 7504).expect("test id generator");
    let next_id = || generator.next().expect("generate fixture snowflake");

    let room_id = next_id();
    let sender_id = next_id();
    seed_room(&pool, room_id, sender_id).await;

    let file_ref_id = next_id();
    let file_content = format!("{{\"file_id\":\"{file_ref_id}\"}}");
    let open_stream = "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}";
    let final_stream = "{\"type\":\"markdown\",\"content\":\"stream note\",\"packets\":[\"Hel\",\"lo \",\"world\"],\"end\":true}";

    let text_id = next_id();
    let file_message_id = next_id();
    let stream_id = next_id();
    let recall_delete_id = next_id();
    let recall_upsert_id = next_id();
    let stale_id = next_id();
    let retry_id = next_id();
    let orphan_id = next_id();
    let orphan_room_id = next_id();
    let all_ids = [
        text_id,
        file_message_id,
        stream_id,
        recall_delete_id,
        recall_upsert_id,
        stale_id,
        retry_id,
    ];

    seed_message(
        &pool,
        text_id,
        room_id,
        1,
        sender_id,
        "text/plain",
        "Hello 世界",
        1,
    )
    .await;
    seed_message(
        &pool,
        file_message_id,
        room_id,
        2,
        sender_id,
        "file",
        &file_content,
        1,
    )
    .await;
    seed_message(
        &pool,
        stream_id,
        room_id,
        3,
        sender_id,
        "stream",
        open_stream,
        1,
    )
    .await;
    seed_message(
        &pool,
        recall_delete_id,
        room_id,
        4,
        sender_id,
        "text/plain",
        "recall delete",
        1,
    )
    .await;
    seed_message(
        &pool,
        recall_upsert_id,
        room_id,
        5,
        sender_id,
        "text/plain",
        "recall upsert",
        1,
    )
    .await;
    seed_message(
        &pool,
        stale_id,
        room_id,
        6,
        sender_id,
        "text/plain",
        "stale guard",
        RETRY_PROBE_VERSION,
    )
    .await;
    seed_message(
        &pool,
        retry_id,
        room_id,
        7,
        sender_id,
        "text/plain",
        "retry value",
        1,
    )
    .await;

    // Baseline projection tasks plus a stale (older-version) task and a
    // deliberately future-version task whose repair requires retry.
    for id in [
        text_id,
        file_message_id,
        stream_id,
        recall_delete_id,
        recall_upsert_id,
    ] {
        insert_task(&pool, id, 1, "upsert").await;
    }
    insert_task(&pool, stale_id, 1, "upsert").await;
    insert_task(&pool, retry_id, RETRY_PROBE_VERSION, "upsert").await;

    let mut worker = ChildGuard::spawn_worker(&pg_url);
    sleep(Duration::from_millis(150)).await;
    worker.assert_running();

    wait_document(&pool, &mut worker, text_id, 1, "Hello 世界").await;
    wait_document(
        &pool,
        &mut worker,
        file_message_id,
        1,
        &file_ref_id.to_string(),
    )
    .await;
    wait_document(&pool, &mut worker, recall_delete_id, 1, "recall delete").await;
    wait_document(&pool, &mut worker, recall_upsert_id, 1, "recall upsert").await;
    wait_task_gone(&pool, &mut worker, stream_id, 1, "upsert").await;
    wait_task_gone(&pool, &mut worker, stale_id, 1, "upsert").await;
    assert!(
        document(&pool, stream_id).await.is_none(),
        "an unfinished stream must not be projected"
    );
    assert!(
        document(&pool, stale_id).await.is_none(),
        "a stale task must not project an older version"
    );
    let first_attempts =
        wait_retry_attempt(&pool, &mut worker, retry_id, RETRY_PROBE_VERSION).await;

    // Stream terminal persistence releases the final content and packet text.
    sqlx::query("UPDATE messages SET content = $2, version = 2, updated_at = now() WHERE id = $1")
        .bind(stream_id)
        .bind(final_stream)
        .execute(&pool)
        .await
        .expect("advance stream fixture to final version");
    insert_task(&pool, stream_id, 2, "upsert").await;
    wait_document(
        &pool,
        &mut worker,
        stream_id,
        2,
        "markdown\nstream note\nHello world",
    )
    .await;
    wait_task_gone(&pool, &mut worker, stream_id, 2, "upsert").await;

    // Recall/delete removes the projection. Test both a delete task and an
    // upsert task on a recalled row so the worker's recalled guard is covered.
    for (message_id, operation) in [(recall_delete_id, "delete"), (recall_upsert_id, "upsert")] {
        sqlx::query(
            "UPDATE messages SET content = '', version = 2, \
             recalled_at = now(), recalled_by = $2, updated_at = now() WHERE id = $1",
        )
        .bind(message_id)
        .bind(sender_id)
        .execute(&pool)
        .await
        .expect("recall message fixture");
        insert_task(&pool, message_id, 2, operation).await;
        wait_document_absent(&pool, &mut worker, message_id).await;
        wait_task_gone(&pool, &mut worker, message_id, 2, operation).await;
    }

    // Kill the worker while the future-version task is still retrying. The
    // task must remain durable; repair the message version and restart.
    wait_retry_attempt(&pool, &mut worker, retry_id, RETRY_PROBE_VERSION).await;
    worker.stop();
    sqlx::query("UPDATE messages SET version = $2, updated_at = now() WHERE id = $1")
        .bind(retry_id)
        .bind(RETRY_PROBE_VERSION)
        .execute(&pool)
        .await
        .expect("repair pending message version");
    assert_eq!(
        task_count_for_ids(&pool, &[retry_id]).await,
        1,
        "durable task must survive worker restart"
    );

    let mut worker = ChildGuard::spawn_worker(&pg_url);
    sleep(Duration::from_millis(150)).await;
    worker.assert_running();
    wait_document(
        &pool,
        &mut worker,
        retry_id,
        RETRY_PROBE_VERSION,
        "retry value",
    )
    .await;
    wait_task_gone(&pool, &mut worker, retry_id, RETRY_PROBE_VERSION, "upsert").await;

    // Simulate loss of the derived index; rebuild must enqueue current tasks
    // and remove orphan projection/task rows.
    worker.stop();
    for id in all_ids {
        sqlx::query("DELETE FROM message_search_documents WHERE message_id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .expect("clear derived search document");
    }
    sqlx::query(
        "INSERT INTO message_search_documents \
         (message_id, room_id, sender_id, message_version, content_type, content, created_at) \
         VALUES ($1, $2, $3, 1, 'text/plain', 'orphan', now())",
    )
    .bind(orphan_id)
    .bind(orphan_room_id)
    .bind(sender_id)
    .execute(&pool)
    .await
    .expect("insert orphan search document");
    insert_task(&pool, orphan_id, 1, "upsert").await;
    assert_eq!(task_count_for_ids(&pool, &all_ids).await, 0);

    let rebuild_stdout = run_rebuild(&pg_url).await;
    let enqueued = enqueued_count(&rebuild_stdout);
    assert!(enqueued >= all_ids.len() as u64);
    assert_eq!(
        task_count_for_ids(&pool, &all_ids).await,
        all_ids.len() as i64,
        "rebuild must enqueue exactly one task per current final message"
    );
    assert_eq!(
        task_count_for_ids(&pool, &[orphan_id]).await,
        0,
        "rebuild must remove orphan task rows"
    );
    assert!(
        document(&pool, orphan_id).await.is_none(),
        "rebuild must remove orphan projection rows"
    );

    let mut worker = ChildGuard::spawn_worker(&pg_url);
    sleep(Duration::from_millis(150)).await;
    worker.assert_running();
    wait_document(&pool, &mut worker, text_id, 1, "Hello 世界").await;
    wait_document(
        &pool,
        &mut worker,
        file_message_id,
        1,
        &file_ref_id.to_string(),
    )
    .await;
    wait_document(
        &pool,
        &mut worker,
        stream_id,
        2,
        "markdown\nstream note\nHello world",
    )
    .await;
    wait_document(
        &pool,
        &mut worker,
        stale_id,
        RETRY_PROBE_VERSION,
        "stale guard",
    )
    .await;
    wait_document(
        &pool,
        &mut worker,
        retry_id,
        RETRY_PROBE_VERSION,
        "retry value",
    )
    .await;
    wait_document_absent(&pool, &mut worker, recall_delete_id).await;
    wait_document_absent(&pool, &mut worker, recall_upsert_id).await;
    wait_all_tasks_gone(&pool, &mut worker, &all_ids).await;
    assert!(
        document(&pool, orphan_id).await.is_none(),
        "rebuilt orphan document must stay removed"
    );

    let document_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM message_search_documents WHERE room_id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .expect("count real search documents");
    assert_eq!(
        document_count, 5,
        "active current messages must be projected"
    );
    let authoritative_message: (i32, String) =
        sqlx::query_as("SELECT version, content FROM messages WHERE id = $1")
            .bind(text_id)
            .fetch_one(&pool)
            .await
            .expect("read authoritative message after projection");
    assert_eq!(
        authoritative_message,
        (1, "Hello 世界".to_owned()),
        "the search worker must not mutate authoritative messages"
    );

    worker.stop();
    pool.close().await;
    println!(
        "search_worker_e2e=ok room_id={room_id} projected=5 stream_final=true recall_delete=true recall_upsert=true stale_skipped=true retry_attempts={first_attempts} retry_after_restart=true rebuild_enqueued={enqueued} tasks=0 orphan_removed=true document_count={document_count}"
    );
}
