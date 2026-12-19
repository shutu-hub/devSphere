#![cfg(feature = "integration")]

use redis::aio::MultiplexedConnection;
use std::{
    io::Read,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};
use tokio::time::sleep;

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing {name}"))
}

fn owner_key(shard: u32) -> String {
    format!("syncwave:notification:owner:{shard}")
}

async fn redis_connection(url: &str) -> MultiplexedConnection {
    redis::Client::open(url)
        .expect("valid notification Redis URL")
        .get_multiplexed_async_connection()
        .await
        .expect("real notification Redis connection")
}

async fn owner_values(connection: &mut MultiplexedConnection, shards: u32) -> Vec<Option<String>> {
    let mut values = Vec::with_capacity(shards as usize);
    for shard in 0..shards {
        values.push(
            redis::cmd("GET")
                .arg(owner_key(shard))
                .query_async::<Option<String>>(connection)
                .await
                .expect("read notification owner key"),
        );
    }
    values
}

async fn clear_owner_keys(connection: &mut MultiplexedConnection, shards: u32) {
    for shard in 0..shards {
        redis::cmd("DEL")
            .arg(owner_key(shard))
            .query_async::<i64>(connection)
            .await
            .expect("clear isolated test owner key");
    }
}

struct Worker {
    child: Child,
}

impl Worker {
    fn spawn() -> Self {
        let child = Command::new(env!("CARGO_BIN_EXE_notifications-worker"))
            .env(
                "SYNCWAVE_NATS_URL",
                required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL"),
            )
            .env(
                "SYNCWAVE_NOTIFICATIONS_NATS_USER",
                required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_USER"),
            )
            .env(
                "SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD",
                required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_PASSWORD"),
            )
            .env(
                "SYNCWAVE_NOTIFICATIONS_REDIS_URL",
                required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL"),
            )
            .env(
                "SYNCWAVE_POSTGRES_URL",
                required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL"),
            )
            .env("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "6498")
            .env(
                "SYNCWAVE_MESSAGE_SHARDS",
                required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS"),
            )
            .env(
                "SYNCWAVE_IDENTITY_INTERNAL_URL",
                required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_URL"),
            )
            .env(
                "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
                required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_TOKEN"),
            )
            .env(
                "SYNCWAVE_COLLABORATION_INTERNAL_URL",
                required("SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_URL"),
            )
            .env(
                "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
                required("SYNCWAVE_TEST_NOTIFICATIONS_COLLABORATION_TOKEN"),
            )
            .env(
                "SYNCWAVE_REALTIME_INTERNAL_URL",
                required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_URL"),
            )
            .env(
                "SYNCWAVE_REALTIME_SERVICE_TOKEN",
                required("SYNCWAVE_TEST_NOTIFICATIONS_REALTIME_TOKEN"),
            )
            .env("SYNCWAVE_NOTIFICATIONS_OWNER_TTL_MS", "3000")
            .env("SYNCWAVE_NOTIFICATIONS_OWNER_HEARTBEAT_MS", "1000")
            .env(
                "SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS",
                "3600000",
            )
            .env("RUST_LOG", "error")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn notifications-worker");
        Self { child }
    }

    fn send_signal(&self, signal: i32) {
        let result = unsafe { libc::kill(self.child.id() as i32, signal) };
        assert_eq!(result, 0, "send signal to notifications-worker");
    }

    async fn wait_for_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("poll notifications-worker") {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                let stderr = self.stderr();
                panic!("notifications-worker did not exit in time; stderr={stderr}");
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    fn stderr(&mut self) -> String {
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            pipe.read_to_string(&mut stderr)
                .expect("read notifications-worker stderr");
        }
        stderr
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn wait_until_owned(
    worker: &mut Worker,
    connection: &mut MultiplexedConnection,
    shards: u32,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = worker.child.try_wait().expect("poll notifications-worker") {
            let stderr = worker.stderr();
            panic!("notifications-worker exited before owning shards: {status}; stderr={stderr}");
        }
        let values = owner_values(connection, shards).await;
        if values.iter().all(Option::is_some) {
            let owner = values[0].clone().expect("shard 0 owner");
            for shard in 0..shards {
                let ttl: i64 = redis::cmd("PTTL")
                    .arg(owner_key(shard))
                    .query_async(connection)
                    .await
                    .expect("owner PTTL");
                assert!(ttl > 0 && ttl <= 3000, "owner TTL out of bounds: {ttl}");
            }
            assert!(
                values
                    .iter()
                    .all(|value| value.as_deref() == Some(owner.as_str())),
                "all shard owners must belong to one worker"
            );
            return owner;
        }
        if Instant::now() >= deadline {
            let _ = worker.child.kill();
            let _ = worker.child.wait();
            let stderr = worker.stderr();
            panic!("notifications-worker did not acquire all shards; stderr={stderr}");
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn wait_until_released(
    connection: &mut MultiplexedConnection,
    shards: u32,
    timeout: Duration,
) {
    let deadline = Instant::now() + timeout;
    loop {
        if owner_values(connection, shards)
            .await
            .iter()
            .all(Option::is_none)
        {
            return;
        }
        if Instant::now() >= deadline {
            panic!("notification owner keys were not released");
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn expect_worker_conflict(mut worker: Worker) {
    let status = worker.wait_for_exit(Duration::from_secs(20)).await;
    let stderr = worker.stderr();
    assert!(
        !status.success(),
        "a second notifications-worker must fail ownership acquisition: {stderr}"
    );
    assert!(
        stderr.contains("notifications_owner_conflict"),
        "unexpected conflict error: {stderr}"
    );
}

#[tokio::test]
async fn notifications_worker_reclaims_owners_after_conflict_restart_and_expiry() {
    let shards: u32 = required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS")
        .parse()
        .expect("numeric shard count");
    let redis_url = required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL");
    let mut redis = redis_connection(&redis_url).await;
    assert!(
        redis::cmd("GET")
            .arg("syncwave:message:owner:push:0")
            .query_async::<Option<String>>(&mut redis)
            .await
            .is_err(),
        "notifications Redis user must not read message-pipeline ownership keys"
    );
    assert!(
        redis::cmd("SET")
            .arg("syncwave:message:probe")
            .arg("forbidden")
            .query_async::<String>(&mut redis)
            .await
            .is_err(),
        "notifications Redis user must not write message-pipeline keys"
    );
    clear_owner_keys(&mut redis, shards).await;

    // One worker owns all shards; a concurrent worker fails closed.
    let mut first = Worker::spawn();
    let first_value = wait_until_owned(&mut first, &mut redis, shards).await;
    expect_worker_conflict(Worker::spawn()).await;
    assert_eq!(
        owner_values(&mut redis, shards).await,
        vec![Some(first_value); shards as usize],
        "conflicting worker must not alter the current owners"
    );

    // Graceful SIGTERM releases owner keys immediately.
    first.send_signal(libc::SIGTERM);
    let status = first.wait_for_exit(Duration::from_secs(20)).await;
    assert!(status.success(), "graceful notifications-worker shutdown");
    wait_until_released(&mut redis, shards, Duration::from_secs(5)).await;

    // A restarted worker reacquires ownership; SIGKILL leaves keys until TTL.
    let mut restarted = Worker::spawn();
    wait_until_owned(&mut restarted, &mut redis, shards).await;
    restarted.send_signal(libc::SIGKILL);
    let _ = restarted.wait_for_exit(Duration::from_secs(20)).await;
    assert!(
        owner_values(&mut redis, shards)
            .await
            .iter()
            .all(Option::is_some),
        "SIGKILL must leave the last ownership TTL in place"
    );
    expect_worker_conflict(Worker::spawn()).await;

    wait_until_released(&mut redis, shards, Duration::from_secs(10)).await;
    let mut recovered = Worker::spawn();
    wait_until_owned(&mut recovered, &mut redis, shards).await;
    recovered.send_signal(libc::SIGTERM);
    let status = recovered.wait_for_exit(Duration::from_secs(20)).await;
    assert!(
        status.success(),
        "final graceful notifications-worker shutdown"
    );
    wait_until_released(&mut redis, shards, Duration::from_secs(5)).await;
}
