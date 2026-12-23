//! Real PostgreSQL E2E coverage for task 7.7 conversation retention cleanup.
//!
//! The test seeds application rows directly into the isolated Collaboration
//! database and runs the real `collaboration-conversation-retention` binary.
//! It verifies the wall-clock retention window, per-user isolation, idempotency,
//! policy enablement and worker restart behavior.

use chrono::{DateTime, Utc};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    env, fs,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tokio::{
    io::copy_bidirectional,
    net::{lookup_host, TcpListener, TcpStream},
    sync::broadcast,
    task::JoinHandle,
    time::sleep,
};
use url::Url;

const WAIT_TIMEOUT: Duration = Duration::from_secs(15);

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing real test environment: {name}"))
}

async fn connect(url: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(5))
        .connect(url)
        .await
        .expect("connect real Collaboration PostgreSQL")
}

struct WorkerGuard {
    child: Option<Child>,
}

impl WorkerGuard {
    fn command(pg_url: &str, log_path: Option<&Path>) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_collaboration-conversation-retention"));
        command.env_clear();
        for key in ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"] {
            if let Ok(value) = env::var(key) {
                command.env(key, value);
            }
        }
        command
            .env("SYNCWAVE_POSTGRES_URL", pg_url)
            .env("SYNCWAVE_RETENTION_POLL_MS", "25")
            .env("SYNCWAVE_RETENTION_BATCH_SIZE", "100")
            .env("RUST_LOG", "info")
            .stdin(Stdio::null());
        if let Some(path) = log_path {
            let stdout = fs::File::create(path).expect("create retention worker log");
            let stderr = stdout.try_clone().expect("clone retention worker log");
            command
                .stdout(Stdio::from(stdout))
                .stderr(Stdio::from(stderr));
        } else {
            command.stdout(Stdio::inherit()).stderr(Stdio::inherit());
        }
        command
    }

    fn spawn(pg_url: &str) -> Self {
        let mut command = Self::command(pg_url, None);
        let child = command
            .spawn()
            .expect("spawn real conversation-retention worker");
        Self { child: Some(child) }
    }

    fn spawn_with_log(pg_url: &str, log_path: &Path) -> Self {
        let mut command = Self::command(pg_url, Some(log_path));
        let child = command
            .spawn()
            .expect("spawn real conversation-retention worker");
        Self { child: Some(child) }
    }

    fn ensure_running(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                self.child = None;
                panic!("conversation-retention worker exited early: {status}");
            }
            Ok(None) => {}
            Err(error) => panic!("waiting for conversation-retention worker failed: {error}"),
        }
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, sqlx::FromRow)]
struct MemberState {
    min_seq: i64,
    last_read_seq: i64,
    preferences_version: i64,
    latest_msg_destruct_time: Option<DateTime<Utc>>,
}

async fn member_state(pool: &PgPool, room_id: SnowflakeId, user_id: SnowflakeId) -> MemberState {
    sqlx::query_as::<_, MemberState>(
        "SELECT min_seq, last_read_seq, preferences_version, latest_msg_destruct_time \
         FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("read real member retention state")
}

async fn event_count(pool: &PgPool, room_id: SnowflakeId, user_id: SnowflakeId) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events \
         WHERE room_id = $1 AND user_id = $2 AND event_type = 'conversation.changed'",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("count conversation events")
}

async fn wait_min_seq(
    pool: &PgPool,
    worker: &mut WorkerGuard,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
    expected: i64,
) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        worker.ensure_running();
        if member_state(pool, room_id, user_id).await.min_seq >= expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "retention min_seq did not reach {expected} for user {user_id} in room {room_id}"
        );
        sleep(Duration::from_millis(20)).await;
    }
}

async fn seed_room(pool: &PgPool, room_id: SnowflakeId, owner_id: SnowflakeId) {
    sqlx::query(
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES ($1, 'group', $2, $3)",
    )
    .bind(room_id)
    .bind(format!("retention-e2e-{room_id}"))
    .bind(owner_id)
    .execute(pool)
    .await
    .expect("seed retention room");
}

#[allow(clippy::too_many_arguments)]
async fn seed_member(
    pool: &PgPool,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
    role: &str,
    is_msg_destruct: bool,
    msg_destruct_time: i32,
) {
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, \
          is_msg_destruct, msg_destruct_time) \
         VALUES ($1, $2, 1, $3, 0, 0, $4, $5)",
    )
    .bind(room_id)
    .bind(user_id)
    .bind(role)
    .bind(is_msg_destruct)
    .bind(msg_destruct_time)
    .execute(pool)
    .await
    .expect("seed retention membership");
}

async fn seed_message(
    pool: &PgPool,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    content: &str,
    age_seconds: i64,
) {
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, created_at) \
         VALUES ($1, $2, $3, $4, $5, decode(repeat('ab', 32), 'hex'), \
                 'text/plain', $6, now() - make_interval(secs => $7::double precision))",
    )
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender_id)
    .bind(format!("retention-e2e-{message_id}"))
    .bind(content)
    .bind(age_seconds)
    .execute(pool)
    .await
    .expect("seed retention message");
}

async fn set_room_last_seq(pool: &PgPool, room_id: SnowflakeId, last_seq: i64) {
    sqlx::query("UPDATE rooms SET last_seq = $2, last_activity_at = now() WHERE id = $1")
        .bind(room_id)
        .bind(last_seq)
        .execute(pool)
        .await
        .expect("set room sequence");
}

#[tokio::test]
async fn retention_worker_timed_window_isolation_idempotency_toggle_and_restart() {
    let pg_url = required("SYNCWAVE_POSTGRES_URL");
    let pool = connect(&pg_url).await;
    let generator = IdGenerator::new(IdNamespace::Test, 7460).expect("test id generator");
    let room1 = generator.next().expect("room1 id");
    let room2 = generator.next().expect("room2 id");
    let room3 = generator.next().expect("room3 id");
    let user_a = generator.next().expect("user a");
    let user_b = generator.next().expect("user b");
    let user_c = generator.next().expect("user c");
    let user_d = generator.next().expect("user d");
    let user_e = generator.next().expect("user e");
    let user_f = generator.next().expect("user f");
    let user_removed = generator.next().expect("removed user");

    seed_room(&pool, room1, user_a).await;
    seed_room(&pool, room2, user_c).await;
    seed_room(&pool, room3, user_e).await;
    seed_member(&pool, room1, user_a, "owner", true, 60).await;
    seed_member(&pool, room1, user_b, "member", false, 0).await;
    seed_member(&pool, room2, user_c, "owner", true, 1).await;
    seed_member(&pool, room2, user_d, "member", false, 0).await;
    seed_member(&pool, room3, user_e, "owner", false, 0).await;
    seed_member(&pool, room3, user_f, "member", false, 0).await;
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, \
          is_msg_destruct, msg_destruct_time, left_at) \
         VALUES ($1, $2, 1, 'member', 0, 0, true, 1, now())",
    )
    .bind(room1)
    .bind(user_removed)
    .execute(&pool)
    .await
    .expect("seed removed retention membership");

    // Room 1: two already-expired rows and one recent row. The 60s window keeps
    // the recent row visible while old rows are cleaned and rechecked for
    // idempotency.
    for (message_id, seq, age) in [
        (generator.next().expect("room1 msg1"), 1, 120),
        (generator.next().expect("room1 msg2"), 2, 120),
        (generator.next().expect("room1 msg3"), 3, 0),
    ] {
        seed_message(
            &pool,
            message_id,
            room1,
            seq,
            user_b,
            &format!("room1 retention message {seq}"),
            age,
        )
        .await;
    }
    set_room_last_seq(&pool, room1, 3).await;
    let room1_before = member_state(&pool, room1, user_a).await;
    let room1_b_events = event_count(&pool, room1, user_b).await;
    let room1_b_before = member_state(&pool, room1, user_b).await;

    // Room 3 starts with retention disabled and an already-old message.
    let room3_old = generator.next().expect("room3 msg1");
    seed_message(
        &pool,
        room3_old,
        room3,
        1,
        user_f,
        "room3 disabled-policy message",
        30,
    )
    .await;
    set_room_last_seq(&pool, room3, 1).await;

    let mut worker = WorkerGuard::spawn(&pg_url);
    sleep(Duration::from_millis(100)).await;
    worker.ensure_running();

    // Room 2 is inserted while the real worker is already running. It must
    // remain visible during its 1s window and only become hidden after it
    // genuinely crosses the wall-clock boundary.
    let room2_message = generator.next().expect("room2 msg1");
    let room2_started = Instant::now();
    seed_message(
        &pool,
        room2_message,
        room2,
        1,
        user_d,
        "room2 timed message",
        0,
    )
    .await;
    set_room_last_seq(&pool, room2, 1).await;
    sleep(Duration::from_millis(250)).await;
    worker.ensure_running();
    assert_eq!(
        member_state(&pool, room2, user_c).await.min_seq,
        0,
        "a 1s retention window must not hide a message before it expires"
    );
    wait_min_seq(&pool, &mut worker, room2, user_c, 1).await;
    assert!(
        room2_started.elapsed() >= Duration::from_millis(900),
        "retention cleanup must wait for the real elapsed window"
    );

    wait_min_seq(&pool, &mut worker, room1, user_a, 2).await;
    let room1_after = member_state(&pool, room1, user_a).await;
    assert_eq!(room1_after.min_seq, 2, "only expired room1 rows advance");
    assert!(room1_after.last_read_seq >= 2);
    assert!(room1_after.latest_msg_destruct_time.is_some());
    assert_eq!(
        room1_after.preferences_version,
        room1_before.preferences_version + 1
    );
    assert_eq!(event_count(&pool, room1, user_a).await, 1);
    let room1_b_after = member_state(&pool, room1, user_b).await;
    assert_eq!(room1_b_after.min_seq, room1_b_before.min_seq);
    assert_eq!(
        room1_b_after.latest_msg_destruct_time,
        room1_b_before.latest_msg_destruct_time
    );
    assert_eq!(event_count(&pool, room1, user_b).await, room1_b_events);
    let room1_visible: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages AS m \
         JOIN room_members AS rm ON rm.room_id = m.room_id AND rm.user_id = $2 \
         WHERE m.room_id = $1 AND m.room_seq > GREATEST(rm.join_seq, rm.min_seq)",
    )
    .bind(room1)
    .bind(user_a)
    .fetch_one(&pool)
    .await
    .expect("count room1 visible messages for A");
    assert_eq!(room1_visible, 1, "A keeps only the recent room1 message");
    let room1_visible_b: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages AS m \
         JOIN room_members AS rm ON rm.room_id = m.room_id AND rm.user_id = $2 \
         WHERE m.room_id = $1 AND m.room_seq > GREATEST(rm.join_seq, rm.min_seq)",
    )
    .bind(room1)
    .bind(user_b)
    .fetch_one(&pool)
    .await
    .expect("count room1 visible messages for B");
    assert_eq!(room1_visible_b, 3, "B is not affected by A's retention");

    // A second sweep without new due messages is a no-op: no version bump,
    // event, or latest timestamp change.
    let idempotent_before = member_state(&pool, room1, user_a).await;
    let idempotent_events = event_count(&pool, room1, user_a).await;
    sleep(Duration::from_millis(250)).await;
    worker.ensure_running();
    let idempotent_after = member_state(&pool, room1, user_a).await;
    assert_eq!(idempotent_after.min_seq, idempotent_before.min_seq);
    assert_eq!(
        idempotent_after.preferences_version,
        idempotent_before.preferences_version
    );
    assert_eq!(
        idempotent_after.latest_msg_destruct_time,
        idempotent_before.latest_msg_destruct_time
    );
    assert_eq!(event_count(&pool, room1, user_a).await, idempotent_events);

    // Room 3 had retention disabled while the worker was running. Enabling it
    // makes the already-old message eligible; the worker must not have acted
    // before enablement.
    sleep(Duration::from_millis(250)).await;
    worker.ensure_running();
    assert_eq!(
        member_state(&pool, room3, user_e).await.min_seq,
        0,
        "disabled retention must not advance"
    );
    assert_eq!(event_count(&pool, room3, user_e).await, 0);
    sqlx::query(
        "UPDATE room_members SET is_msg_destruct = true, msg_destruct_time = 1 \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room3)
    .bind(user_e)
    .execute(&pool)
    .await
    .expect("enable retention policy");
    wait_min_seq(&pool, &mut worker, room3, user_e, 1).await;
    assert_eq!(
        member_state(&pool, room3, user_e).await.preferences_version,
        2
    );
    assert_eq!(event_count(&pool, room3, user_e).await, 1);

    // Stop the real worker, let another room-3 message age past its window,
    // and restart the worker. It must resume from durable PostgreSQL state.
    worker.stop();
    let room3_restart_message = generator.next().expect("room3 msg2");
    seed_message(
        &pool,
        room3_restart_message,
        room3,
        2,
        user_f,
        "room3 restart message",
        0,
    )
    .await;
    set_room_last_seq(&pool, room3, 2).await;
    sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        member_state(&pool, room3, user_e).await.min_seq,
        1,
        "no cleanup should happen while the worker is stopped"
    );
    let mut restarted = WorkerGuard::spawn(&pg_url);
    sleep(Duration::from_millis(100)).await;
    restarted.ensure_running();
    wait_min_seq(&pool, &mut restarted, room3, user_e, 2).await;
    let room3_after = member_state(&pool, room3, user_e).await;
    assert_eq!(room3_after.min_seq, 2);
    assert_eq!(room3_after.preferences_version, 3);
    assert_eq!(event_count(&pool, room3, user_e).await, 2);

    // Turning retention off stops future advances. A later message with an old
    // timestamp is not retroactively hidden without a successful cleanup, and
    // the already-hidden boundary is not restored.
    sqlx::query(
        "UPDATE room_members SET is_msg_destruct = false \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room1)
    .bind(user_a)
    .execute(&pool)
    .await
    .expect("disable A retention policy");
    let room1_disabled_before = member_state(&pool, room1, user_a).await;
    let disabled_message = generator.next().expect("room1 disabled message");
    seed_message(
        &pool,
        disabled_message,
        room1,
        4,
        user_b,
        "room1 message after disable",
        120,
    )
    .await;
    set_room_last_seq(&pool, room1, 4).await;
    sleep(Duration::from_millis(250)).await;
    restarted.ensure_running();
    let room1_disabled_after = member_state(&pool, room1, user_a).await;
    assert_eq!(room1_disabled_after.min_seq, room1_disabled_before.min_seq);
    assert_eq!(
        room1_disabled_after.preferences_version,
        room1_disabled_before.preferences_version
    );
    assert_eq!(
        room1_disabled_after.latest_msg_destruct_time,
        room1_disabled_before.latest_msg_destruct_time
    );
    assert_eq!(event_count(&pool, room1, user_a).await, 1);

    for (room_id, user_id) in [(room1, user_b), (room2, user_d), (room3, user_f)] {
        let state = member_state(&pool, room_id, user_id).await;
        assert_eq!(
            state.min_seq, 0,
            "unrelated member {user_id} must not advance"
        );
        assert_eq!(state.latest_msg_destruct_time, None);
        assert_eq!(event_count(&pool, room_id, user_id).await, 0);
    }
    let removed_state: (i64, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT min_seq, latest_msg_destruct_time FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NOT NULL",
    )
    .bind(room1)
    .bind(user_removed)
    .fetch_one(&pool)
    .await
    .expect("read removed membership");
    assert_eq!(removed_state.0, 0);
    assert_eq!(removed_state.1, None);
    assert_eq!(event_count(&pool, room1, user_removed).await, 0);
    let room1_messages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
            .bind(room1)
            .fetch_one(&pool)
            .await
            .expect("count shared room1 messages");
    assert_eq!(
        room1_messages, 4,
        "retention never physically deletes shared rows"
    );
    restarted.stop();
    pool.close().await;
}

struct PgProxy {
    outage: Arc<AtomicBool>,
    close: broadcast::Sender<()>,
    task: JoinHandle<()>,
}

impl PgProxy {
    async fn start(pg_url: &str) -> (Self, String) {
        let mut url = Url::parse(pg_url).expect("parse real test PostgreSQL URL");
        let host = url.host_str().expect("PostgreSQL URL host").to_string();
        let port = url.port().unwrap_or(5432);
        let upstream = lookup_host((host.as_str(), port))
            .await
            .expect("resolve real upstream PostgreSQL host")
            .next()
            .expect("upstream PostgreSQL address");
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind PostgreSQL test proxy");
        let proxy_port = listener.local_addr().expect("proxy local address").port();
        let (close, _) = broadcast::channel(16);
        let outage = Arc::new(AtomicBool::new(false));
        let accept_outage = outage.clone();
        let accept_close = close.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut client, _)) = listener.accept().await else {
                    break;
                };
                if accept_outage.load(Ordering::SeqCst) {
                    continue;
                }
                let mut receiver = accept_close.subscribe();
                let connection_outage = accept_outage.clone();
                tokio::spawn(async move {
                    let Ok(mut server) = TcpStream::connect(upstream).await else {
                        return;
                    };
                    if connection_outage.load(Ordering::SeqCst) {
                        return;
                    }
                    tokio::select! {
                        _ = copy_bidirectional(&mut client, &mut server) => {}
                        _ = receiver.recv() => {}
                    }
                });
            }
        });
        url.set_host(Some("127.0.0.1"))
            .expect("rewrite PostgreSQL proxy host");
        url.set_port(Some(proxy_port))
            .expect("rewrite PostgreSQL proxy port");
        (
            Self {
                outage,
                close,
                task,
            },
            url.to_string(),
        )
    }

    fn fail(&self) {
        self.outage.store(true, Ordering::SeqCst);
        let _ = self.close.send(());
    }

    fn restore(&self) {
        self.outage.store(false, Ordering::SeqCst);
    }
}

impl Drop for PgProxy {
    fn drop(&mut self) {
        let _ = self.close.send(());
        self.task.abort();
    }
}

async fn wait_log_contains(path: &Path, needle: &str, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(contents) = fs::read_to_string(path) {
            if contents.contains(needle) {
                return contents;
            }
        }
        assert!(
            Instant::now() < deadline,
            "worker log did not contain {needle}"
        );
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn retention_worker_retries_after_real_database_connection_failure() {
    let pg_url = required("SYNCWAVE_POSTGRES_URL");
    let pool = connect(&pg_url).await;
    let generator = IdGenerator::new(IdNamespace::Test, 7461).expect("test id generator");
    let room_id = generator.next().expect("retry room id");
    let user_g = generator.next().expect("retry owner id");
    let user_h = generator.next().expect("retry member id");
    seed_room(&pool, room_id, user_g).await;
    seed_member(&pool, room_id, user_g, "owner", true, 1).await;
    seed_member(&pool, room_id, user_h, "member", false, 0).await;

    let (proxy, proxied_url) = PgProxy::start(&pg_url).await;
    let log_path = env::temp_dir().join(format!(
        "conversation-retention-{}-{}.log",
        std::process::id(),
        random_correlation_id()
    ));
    let mut worker = WorkerGuard::spawn_with_log(&proxied_url, &log_path);
    let _ = wait_log_contains(
        &log_path,
        "conversation_retention_worker_started",
        Duration::from_secs(8),
    )
    .await;
    sleep(Duration::from_millis(100)).await;
    worker.ensure_running();

    // Drop every worker DB connection through the proxy, then create the due
    // message while the database path is unavailable. The worker must remain
    // alive, log the failed sweep, and retry after connectivity returns.
    proxy.fail();
    let message_id = generator.next().expect("retry message id");
    seed_message(
        &pool,
        message_id,
        room_id,
        1,
        user_h,
        "retention retry message",
        30,
    )
    .await;
    set_room_last_seq(&pool, room_id, 1).await;
    let failed_log = wait_log_contains(
        &log_path,
        "conversation_retention_sweep_failed",
        Duration::from_secs(8),
    )
    .await;
    worker.ensure_running();
    let during_outage = member_state(&pool, room_id, user_g).await;
    assert_eq!(during_outage.min_seq, 0);
    assert!(during_outage.latest_msg_destruct_time.is_none());
    assert_eq!(event_count(&pool, room_id, user_g).await, 0);

    proxy.restore();
    wait_min_seq(&pool, &mut worker, room_id, user_g, 1).await;
    let after_retry = member_state(&pool, room_id, user_g).await;
    assert_eq!(after_retry.min_seq, 1);
    assert!(after_retry.latest_msg_destruct_time.is_some());
    assert_eq!(after_retry.preferences_version, 2);
    assert_eq!(event_count(&pool, room_id, user_g).await, 1);
    assert_eq!(member_state(&pool, room_id, user_h).await.min_seq, 0);

    let failure_context = failed_log
        .lines()
        .find(|line| line.contains("conversation_retention_sweep_failed"))
        .unwrap_or("conversation_retention_sweep_failed");
    println!("retention_failure_log={failure_context}");
    worker.stop();
    let _ = fs::remove_file(&log_path);
    pool.close().await;
}
