use async_nats::jetstream::{
    consumer::{pull, AckPolicy, DeliverPolicy},
    stream::{Config as StreamConfig, DiscardPolicy, RetentionPolicy, StorageType},
};
use std::{env, time::Duration};

const MESSAGE_SHARDS_DEFAULT: u32 = 16;
const MESSAGE_SHARDS_MAX: u32 = 1024;
const MESSAGE_EVENT_MAX_BYTES: i32 = 512 * 1024;
const MESSAGE_DLQ_MAX_BYTES: i32 = 768 * 1024;

fn required(name: &str) -> Result<String, Box<dyn std::error::Error>> {
    env::var(name).map_err(|_| format!("missing {name}").into())
}

fn stream_config(name: &str, subjects: Vec<String>, max_bytes: i64) -> StreamConfig {
    StreamConfig {
        name: name.to_string(),
        subjects,
        storage: StorageType::File,
        max_bytes,
        max_age: Duration::from_secs(7 * 24 * 60 * 60),
        max_message_size: 256 * 1024,
        duplicate_window: Duration::from_secs(120),
        discard: DiscardPolicy::Old,
        ..Default::default()
    }
}

/// Message streams use WorkQueue retention. A stream removes an entry only after
/// an explicit consumer ack, and DiscardPolicy::New rejects new publishes when
/// the stream is full instead of silently evicting accepted work.
fn message_stream_config(
    name: &str,
    subjects: Vec<String>,
    max_bytes: i64,
    max_message_size: i32,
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
        max_message_size,
        duplicate_window: Duration::from_secs(120),
        ..Default::default()
    }
}

fn message_shards() -> Result<u32, Box<dyn std::error::Error>> {
    let raw =
        env::var("SYNCWAVE_MESSAGE_SHARDS").unwrap_or_else(|_| MESSAGE_SHARDS_DEFAULT.to_string());
    let shards: u32 = raw.parse().map_err(|_| "invalid SYNCWAVE_MESSAGE_SHARDS")?;
    if !(1..=MESSAGE_SHARDS_MAX).contains(&shards) {
        return Err(format!("SYNCWAVE_MESSAGE_SHARDS must be 1..={MESSAGE_SHARDS_MAX}").into());
    }
    Ok(shards)
}

fn message_consumer_config(
    durable_name: &str,
    filter_subject: String,
    max_deliver: i64,
    max_ack_pending: i64,
) -> pull::Config {
    pull::Config {
        durable_name: Some(durable_name.to_string()),
        ack_policy: AckPolicy::Explicit,
        ack_wait: Duration::from_secs(30),
        max_ack_pending,
        max_deliver,
        deliver_policy: DeliverPolicy::All,
        filter_subject,
        ..Default::default()
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = required("SYNCWAVE_NATS_URL")?;
    // Validate local configuration before connecting so bad values cannot leave
    // a half-applied stream/consumer set.
    let shards = message_shards()?;
    let setup_user = env::var("SYNCWAVE_NATS_SETUP_USER").unwrap_or_else(|_| "setup".into());
    let password = required("NATS_SETUP_PASSWORD")?;
    if setup_user.is_empty() || setup_user.len() > 64 {
        return Err("invalid setup user".into());
    }
    let client = async_nats::ConnectOptions::new()
        .user_and_password(setup_user, password)
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&url)
        .await
        .map_err(|_| "setup NATS connection failed")?;
    let js = async_nats::jetstream::new(client);

    let events = stream_config(
        "SYNCWAVE_COLLABORATION_EVENTS",
        vec!["events.collaboration.>".into()],
        64 * 1024 * 1024,
    );
    let dlq = stream_config(
        "SYNCWAVE_REALTIME_DLQ",
        vec!["events.realtime.dlq".into(), syncwave_platform::rtc_delivery::DLQ_SUBJECT.into()],
        32 * 1024 * 1024,
    );
    let files_events = stream_config(
        "SYNCWAVE_FILES_REF_EVENTS",
        vec!["events.files.file_reference.>".into()],
        32 * 1024 * 1024,
    );
    let files_dlq = stream_config(
        "SYNCWAVE_FILES_REF_DLQ",
        vec!["events.files.dlq".into()],
        16 * 1024 * 1024,
    );
    for config in [events, dlq, files_events, files_dlq] {
        let name = config.name.clone();
        match js.get_stream(&name).await {
            Ok(_) => {
                js.update_stream(config)
                    .await
                    .map_err(|_| "stream update failed")?;
                println!("updated stream {name}");
            }
            Err(_) => {
                js.create_stream(config)
                    .await
                    .map_err(|_| "stream creation failed")?;
                println!("created stream {name}");
            }
        }
    }

    let events = js
        .get_stream("SYNCWAVE_COLLABORATION_EVENTS")
        .await
        .map_err(|_| "collaboration events stream missing after setup")?;
    // The legacy single realtime-router consumed events.collaboration.> and
    // was the only message path. It is retired; the old room/member stream
    // remains for non-message events, but no old message consumer is created.
    let _ = events.delete_consumer("realtime-router").await;
    if events
        .get_consumer::<pull::Config>("realtime-router")
        .await
        .is_ok()
    {
        return Err("retired realtime-router consumer still present".into());
    }
    println!("ready: collaboration events (realtime-router retired), realtime DLQ");

    let rtc = pull::Config {
        durable_name: Some(syncwave_platform::rtc_delivery::CONSUMER.into()),
        filter_subject: syncwave_platform::rtc_delivery::SUBJECT.into(),
        ack_policy: AckPolicy::Explicit,
        ack_wait: Duration::from_secs(20),
        max_deliver: -1,
        max_ack_pending: 1,
        deliver_policy: DeliverPolicy::All,
        ..Default::default()
    };
    events.get_or_create_consumer(syncwave_platform::rtc_delivery::CONSUMER, rtc.clone()).await
        .map_err(|_| "RTC consumer creation failed")?;
    events.update_consumer(rtc).await.map_err(|_| "RTC consumer update failed")?;

    let files_events = js
        .get_stream("SYNCWAVE_FILES_REF_EVENTS")
        .await
        .map_err(|_| "files events stream missing after setup")?;
    let files_consumer = pull::Config {
        durable_name: Some("files-reference-reconciler".into()),
        ack_policy: AckPolicy::Explicit,
        ack_wait: Duration::from_secs(30),
        max_deliver: 10,
        deliver_policy: DeliverPolicy::All,
        filter_subject: "events.files.file_reference.>".into(),
        ..Default::default()
    };
    files_events
        .get_or_create_consumer("files-reference-reconciler", files_consumer.clone())
        .await
        .map_err(|_| "files reconciler consumer creation failed")?;
    files_events
        .update_consumer(files_consumer)
        .await
        .map_err(|_| "files reconciler consumer update failed")?;
    println!("ready: files reference events, files-reference-reconciler durable, files DLQ");

    // Message pipeline streams. DLQ uses WorkQueue retention with no business
    // consumer: entries stay until an operator explicitly acks them (reading
    // does not remove them), and DiscardPolicy::New rejects new DLQ writes
    // when full rather than evicting older failure records. Workers must treat
    // a rejected DLQ write as fail-closed and leave the input unacked.
    let message_streams = [
        message_stream_config(
            "SYNCWAVE_MESSAGE_TO_REDIS",
            vec!["events.message.to_redis.>".into()],
            256 * 1024 * 1024,
            MESSAGE_EVENT_MAX_BYTES,
            Duration::from_secs(7 * 24 * 60 * 60),
        ),
        message_stream_config(
            "SYNCWAVE_MESSAGE_TO_PUSH",
            vec!["events.message.to_push.>".into()],
            256 * 1024 * 1024,
            MESSAGE_EVENT_MAX_BYTES,
            Duration::from_secs(7 * 24 * 60 * 60),
        ),
        message_stream_config(
            "SYNCWAVE_MESSAGE_TO_PERSIST",
            vec!["events.message.to_persist.>".into()],
            256 * 1024 * 1024,
            MESSAGE_EVENT_MAX_BYTES,
            Duration::from_secs(7 * 24 * 60 * 60),
        ),
        message_stream_config(
            "SYNCWAVE_MESSAGE_DLQ",
            vec!["events.message.dlq.>".into()],
            128 * 1024 * 1024,
            // Seq and persist dead letters keep the original payload as base64.
            MESSAGE_DLQ_MAX_BYTES,
            Duration::from_secs(30 * 24 * 60 * 60),
        ),
    ];
    for config in message_streams {
        let name = config.name.clone();
        match js.get_stream(&name).await {
            Ok(_) => {
                js.update_stream(config)
                    .await
                    .map_err(|_| format!("message stream update failed: {name}"))?;
                println!("updated stream {name}");
            }
            Err(_) => {
                js.create_stream(config)
                    .await
                    .map_err(|_| format!("message stream creation failed: {name}"))?;
                println!("created stream {name}");
            }
        }
    }

    // One pull durable consumer per shard and stage, each filtering its exact
    // per-shard subject (WorkQueue consumer filters must not overlap).
    // No stage exhausts deliveries at the broker for valid messages
    // (max_deliver=-1). Push enforces its own bounded attempts and only acks
    // after the durable DLQ write succeeds; an exhausted broker delivery would
    // violate that fail-closed contract when the DLQ is temporarily unavailable.
    let message_stages = [
        (
            "SYNCWAVE_MESSAGE_TO_REDIS",
            "message-seq-",
            "events.message.to_redis.",
            -1i64,
            1,
        ),
        (
            "SYNCWAVE_MESSAGE_TO_PUSH",
            "message-push-",
            "events.message.to_push.",
            -1i64,
            1,
        ),
        (
            "SYNCWAVE_MESSAGE_TO_PERSIST",
            "message-persist-",
            "events.message.to_persist.",
            -1i64,
            8,
        ),
    ];
    let mut shard_consumers = 0usize;
    for (stream_name, consumer_prefix, subject_prefix, max_deliver, max_ack_pending) in message_stages {
        let stream = js
            .get_stream(stream_name)
            .await
            .map_err(|_| format!("message stream missing after setup: {stream_name}"))?;
        for shard in 0..shards {
            let consumer_name = format!("{consumer_prefix}{shard}");
            let config = message_consumer_config(
                &consumer_name,
                format!("{subject_prefix}{shard}"),
                max_deliver,
                max_ack_pending,
            );
            stream
                .get_or_create_consumer(&consumer_name, config.clone())
                .await
                .map_err(|_| format!("consumer creation failed: {stream_name}/{consumer_name}"))?;
            stream
                .update_consumer(config)
                .await
                .map_err(|_| format!("consumer update failed: {stream_name}/{consumer_name}"))?;
            shard_consumers += 1;
        }
    }
    println!(
        "ready: message streams (to_redis/to_push/to_persist 256MiB 7d, dlq 128MiB 30d; workqueue/new)"
    );
    println!(
        "ready: message shard consumers {shard_consumers} ({shards} shards x seq/push/persist), \
         explicit ack, ack_wait 30s, max_ack_pending 1/1/8, max_deliver=-1 (worker-owned push attempts)"
    );

    // Offline push fan-out stream and durable per-shard consumers. The worker
    // owns shards through Redis, but startup/readiness must fail when these
    // stream/consumer primitives are missing. The DLQ is a persistent
    // work-queue stream with no business consumer.
    let notification_streams = [
        message_stream_config(
            "SYNCWAVE_NOTIFICATION_FANOUT",
            vec!["events.notification.fanout.>".into()],
            128 * 1024 * 1024,
            64 * 1024,
            Duration::from_secs(7 * 24 * 60 * 60),
        ),
        message_stream_config(
            "SYNCWAVE_NOTIFICATION_DLQ",
            vec!["events.notification.dlq.>".into()],
            64 * 1024 * 1024,
            256 * 1024,
            Duration::from_secs(30 * 24 * 60 * 60),
        ),
    ];
    for config in notification_streams {
        let name = config.name.clone();
        match js.get_stream(&name).await {
            Ok(_) => {
                js.update_stream(config)
                    .await
                    .map_err(|_| format!("notification stream update failed: {name}"))?;
                println!("updated stream {name}");
            }
            Err(_) => {
                js.create_stream(config)
                    .await
                    .map_err(|_| format!("notification stream creation failed: {name}"))?;
                println!("created stream {name}");
            }
        }
    }
    let notification_stream = js
        .get_stream("SYNCWAVE_NOTIFICATION_FANOUT")
        .await
        .map_err(|_| "notification fanout stream missing after setup")?;
    let _ = js
        .get_stream("SYNCWAVE_NOTIFICATION_DLQ")
        .await
        .map_err(|_| "notification DLQ stream missing after setup")?;
    for shard in 0..shards {
        let consumer_name = format!("notification-fanout-{shard}");
        let config = message_consumer_config(
            &consumer_name,
            format!("events.notification.fanout.{shard}"),
            -1,
            1,
        );
        notification_stream
            .get_or_create_consumer(&consumer_name, config.clone())
            .await
            .map_err(|_| format!("notification consumer creation failed: {consumer_name}"))?;
        notification_stream
            .update_consumer(config)
            .await
            .map_err(|_| format!("notification consumer update failed: {consumer_name}"))?;
    }
    println!("ready: notification streams (fanout 128MiB 7d, dlq 64MiB 30d; workqueue/new)");
    println!(
        "ready: notification shard consumers {shards} (notification-fanout-<shard>), \
         explicit ack, ack_wait 30s, max_ack_pending=1, max_deliver=-1"
    );
    Ok(())
}
