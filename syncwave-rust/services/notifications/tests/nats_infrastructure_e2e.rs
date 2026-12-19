#![cfg(feature = "integration")]

use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy},
    stream::{Config as StreamConfig, DiscardPolicy, RetentionPolicy, StorageType},
};
use futures_util::StreamExt;
use std::time::Duration;

const STREAM_INTENTS: &str = "SYNCWAVE_NOTIFICATION_INTENTS";
const STREAM_DLQ: &str = "SYNCWAVE_NOTIFICATION_DLQ";
const NODE_STREAM: &str = "SYNCWAVE_MESSAGE_TO_PUSH";

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing {name}"))
}

async fn connect(user: &str, password: &str, url: &str) -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password(user.to_string(), password.to_string())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(url)
        .await
        .expect("real NATS user connection")
}

async fn get_stream_denied(js: &jetstream::Context, name: &str, reason: &str) -> bool {
    let result = tokio::time::timeout(Duration::from_secs(3), js.get_stream(name)).await;
    let denied = !matches!(result, Ok(Ok(_)));
    assert!(denied, "{reason}");
    denied
}

async fn publish_denied(js: &jetstream::Context, subject: &'static str, reason: &str) -> bool {
    let result = tokio::time::timeout(Duration::from_secs(3), async {
        match js.publish(subject, b"denied-probe".to_vec().into()).await {
            Ok(ack) => ack.await.map(|_| ()).map_err(|_| ()),
            Err(_) => Err(()),
        }
    })
    .await;
    let denied = !matches!(result, Ok(Ok(())));
    assert!(denied, "{reason}");
    denied
}

#[tokio::test]
async fn notification_streams_consumers_and_acl_are_real() {
    let url = required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL");
    let shards: u32 = required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS")
        .parse()
        .expect("numeric shard count");
    let notifications_user = required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_USER");
    let notifications_password = required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_PASSWORD");
    let push_user = "realtime-push";
    let push_password = required("NATS_MESSAGE_PUSH_PASSWORD");

    let notifications = connect(&notifications_user, &notifications_password, &url).await;
    let notifications_js = jetstream::new(notifications.clone());
    let push = connect(push_user, &push_password, &url).await;
    let push_js = jetstream::new(push.clone());

    let intents = notifications_js
        .get_stream(STREAM_INTENTS)
        .await
        .expect("notifications user can read its intent stream");
    let intents_info = intents.cached_info();
    assert_eq!(
        intents_info.config.subjects,
        vec!["events.notification.intent.>".to_string()]
    );
    assert_eq!(intents_info.config.retention, RetentionPolicy::WorkQueue);
    assert_eq!(intents_info.config.discard, DiscardPolicy::New);
    assert_eq!(intents_info.config.storage, StorageType::File);

    let dlq = notifications_js
        .get_stream(STREAM_DLQ)
        .await
        .expect("notifications user can read its DLQ stream");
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
            .unwrap_or_else(|_| panic!("missing durable consumer {name}"));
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

    // Cross-capability isolation: notifications cannot inspect or consume the
    // message pipeline stream; realtime-push cannot consume notifications
    // shards or publish notification DLQ messages.
    get_stream_denied(
        &notifications_js,
        NODE_STREAM,
        "notifications must not read the message stream",
    )
    .await;
    let push_intent_stream = push_js
        .get_stream(STREAM_INTENTS)
        .await
        .expect("realtime-push may read only the intent stream info it publishes to");
    assert!(
        push_intent_stream
            .get_consumer::<pull::Config>("notification-intent-0")
            .await
            .is_err(),
        "realtime-push must not consume notification shard consumers"
    );
    publish_denied(
        &push_js,
        "events.notification.dlq.0",
        "realtime-push must not publish notification DLQ messages",
    )
    .await;
    publish_denied(
        &notifications_js,
        "events.notification.intent.0",
        "notifications must not publish intent messages",
    )
    .await;
    publish_denied(
        &notifications_js,
        "events.message.to_push.0",
        "notifications must not publish message pipeline events",
    )
    .await;
    let create_stream_id = format!("SYNCWAVE_NOTIFICATION_FORBIDDEN_{}", std::process::id());
    let create_stream = tokio::time::timeout(Duration::from_secs(3), async {
        notifications_js
            .create_stream(StreamConfig {
                name: create_stream_id.clone(),
                subjects: vec![format!(
                    "events.notification.forbidden.{}",
                    std::process::id()
                )],
                ..Default::default()
            })
            .await
            .map(|_| ())
    })
    .await;
    assert!(
        !matches!(create_stream, Ok(Ok(()))),
        "notifications must not create NATS streams"
    );
    let create_consumer = tokio::time::timeout(Duration::from_secs(3), async {
        intents
            .create_consumer(pull::Config {
                durable_name: Some(format!("notifications-forbidden-{}", std::process::id())),
                filter_subject: "events.notification.intent.0".to_string(),
                ..Default::default()
            })
            .await
            .map(|_| ())
    })
    .await;
    assert!(
        !matches!(create_consumer, Ok(Ok(()))),
        "notifications must not create durable consumers"
    );

    // Real producer/consumer path: realtime-push publishes an intent with a
    // JetStream PubAck; notifications consumes it through the durable shard
    // consumer and acknowledges it.
    let payload = format!("notifications-acl-probe-{}", std::process::id()).into_bytes();
    let ack = push_js
        .publish("events.notification.intent.0", payload.clone().into())
        .await
        .expect("realtime-push may publish offline intents");
    ack.await.expect("intent publish PubAck");

    let consumer = intents
        .get_consumer::<pull::Config>("notification-intent-0")
        .await
        .expect("notifications consumer handle");
    let mut batch = consumer
        .fetch()
        .max_messages(1)
        .expires(Duration::from_secs(5))
        .messages()
        .await
        .expect("pull request on notification-intent-0");
    let message = batch
        .next()
        .await
        .expect("notification intent delivery")
        .expect("valid notification intent delivery");
    assert_eq!(message.payload.as_ref(), payload.as_slice());
    message
        .ack()
        .await
        .expect("explicit notification intent ACK");

    let dlq_ack = notifications_js
        .publish(
            "events.notification.dlq.0",
            b"notifications-dlq-probe".to_vec().into(),
        )
        .await
        .expect("notifications may publish notification DLQ");
    dlq_ack.await.expect("notification DLQ PubAck");
}
