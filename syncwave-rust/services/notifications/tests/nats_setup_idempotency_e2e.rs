#![cfg(feature = "integration")]

//! Task 9.11: re-running the real NATS setup entry point must be idempotent
//! and must retain every Notification stream/consumer primitive used by the
//! server and worker.

use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy},
    stream::{DiscardPolicy, RetentionPolicy, StorageType},
};
use std::{
    env,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

const STREAM_INTENTS: &str = "SYNCWAVE_NOTIFICATION_INTENTS";
const STREAM_DLQ: &str = "SYNCWAVE_NOTIFICATION_DLQ";

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing task-9.11 env {name}"))
}

fn target_example(name: &str) -> PathBuf {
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
    let binary = directory
        .join("examples")
        .join(format!("{name}{}", env::consts::EXE_SUFFIX));
    assert!(
        binary.is_file(),
        "missing prebuilt example {}; build syncwave-platform examples before this test",
        binary.display()
    );
    binary
}

async fn connect(user: &str, password: &str, url: &str) -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password(user.to_string(), password.to_string())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(url)
        .await
        .expect("real NATS connection")
}

#[tokio::test]
async fn nats_setup_rerun_is_idempotent_and_retains_real_notification_consumers() {
    let nats_url = required("SYNCWAVE_TEST_NATS_URL");
    let setup_password = required("SYNCWAVE_TEST_NATS_SETUP_PASSWORD");
    let shards: u32 = required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS")
        .parse()
        .expect("numeric Notifications shard count");
    let setup = target_example("nats_p1_setup");

    for run in 1..=2 {
        let output = Command::new(&setup)
            .env("SYNCWAVE_NATS_URL", &nats_url)
            .env("SYNCWAVE_MESSAGE_SHARDS", shards.to_string())
            .env("SYNCWAVE_NATS_SETUP_USER", "setup")
            .env("NATS_SETUP_PASSWORD", &setup_password)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .unwrap_or_else(|error| panic!("run real nats_p1_setup attempt {run}: {error}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "nats_p1_setup attempt {run} failed: status={}; stdout={stdout}; stderr={stderr}",
            output.status
        );
        assert!(
            stdout.contains("ready: notification streams"),
            "setup attempt {run} did not confirm notification streams: {stdout}"
        );
        assert!(
            stdout.contains(&format!("ready: notification shard consumers {shards}")),
            "setup attempt {run} did not confirm all notification shard consumers: {stdout}"
        );
        assert!(
            stdout.contains("ack_wait 30s, max_ack_pending=1, max_deliver=10"),
            "setup attempt {run} did not confirm consumer policy: {stdout}"
        );
        println!("task-9.11 nats_p1_setup attempt {run} output:\n{stdout}");
        if run == 2 {
            assert!(
                stdout.contains("updated stream SYNCWAVE_NOTIFICATION_INTENTS"),
                "second setup attempt must update existing streams idempotently: {stdout}"
            );
        }
    }

    let url = required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL");
    let notifications = connect(
        &required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_USER"),
        &required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_PASSWORD"),
        &url,
    )
    .await;
    let js = jetstream::new(notifications);
    let intents = js
        .get_stream(STREAM_INTENTS)
        .await
        .expect("notification intent stream survives setup rerun");
    let intents_info = intents.cached_info();
    assert_eq!(
        intents_info.config.subjects,
        vec!["events.notification.intent.>".to_string()]
    );
    assert_eq!(intents_info.config.retention, RetentionPolicy::WorkQueue);
    assert_eq!(intents_info.config.discard, DiscardPolicy::New);
    assert_eq!(intents_info.config.storage, StorageType::File);
    let dlq = js
        .get_stream(STREAM_DLQ)
        .await
        .expect("notification DLQ stream survives setup rerun");
    let dlq_info = dlq.cached_info();
    assert_eq!(
        dlq_info.config.subjects,
        vec!["events.notification.dlq.>".to_string()]
    );
    assert_eq!(dlq_info.config.retention, RetentionPolicy::WorkQueue);
    assert_eq!(dlq_info.config.discard, DiscardPolicy::New);
    assert_eq!(dlq_info.config.storage, StorageType::File);

    for shard in 0..shards {
        let name = format!("notification-intent-{shard}");
        let consumer = intents
            .get_consumer::<pull::Config>(&name)
            .await
            .unwrap_or_else(|_| panic!("missing durable consumer {name} after setup rerun"));
        let config = &consumer.cached_info().config;
        assert_eq!(config.durable_name.as_deref(), Some(name.as_str()));
        assert_eq!(config.ack_policy, AckPolicy::Explicit);
        assert_eq!(config.ack_wait, Duration::from_secs(30));
        assert_eq!(config.max_deliver, 10);
        assert_eq!(config.max_ack_pending, 1);
        assert_eq!(config.deliver_policy, DeliverPolicy::All);
        assert_eq!(
            config.filter_subject,
            format!("events.notification.intent.{shard}")
        );
        assert!(config.filter_subjects.is_empty());
    }
    eprintln!(
        "task-9.11 step: repeated real nats_p1_setup kept {shards} notification consumers and stream policy"
    );
}
