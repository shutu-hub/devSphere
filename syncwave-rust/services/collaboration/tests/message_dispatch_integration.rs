//! Real JetStream dispatch coverage for task 3.4.
//!
//! This test starts the production `collaboration-msgtransfer` worker loop
//! in-process against real NATS JetStream, Redis and PostgreSQL. It uses
//! unused test-only shards 16 and 17 with 18 configured shards; the deployed
//! workers consume shards 0..15. The test creates/deletes durable consumers
//! only for those two unused shards.
//!
//! Run with the real worker env files enabled, e.g.:
//! `--env-file p1-tests.local.env --env-file nats-setup.local.env
//!  --env-file message-push.local.env --env-file message-persist.local.env
//!  --env-file message-seq.local.env --env-file collaboration.local.env`.
//! `collaboration.local.env` must be last among those that define
//! `SYNCWAVE_MESSAGE_REDIS_URL` so the test uses the collaboration message
//! Redis user.

use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy, PullConsumer},
    stream::Stream,
    Message as JsMessage,
};
use chrono::Utc;
use futures_util::StreamExt;
use sqlx::PgPool;
use std::{
    env,
    time::{Duration, Instant},
};
use syncwave_collaboration::{
    message_config::MessageStoreConfig,
    message_metadata::{request_hash_v2, MessageMetadata, MessageSendMetadata},
    message_options::{ClientMessageFlags, MessageOptions, UserMessageKind},
    message_pipeline::{
        consumer_for, owner_key, shard_for_room, subject_for, MessageAcceptedData,
        MessageCreatedData, MessageEnvelope, MessageEphemeralData, MessageStage,
        EVENT_MESSAGE_ACCEPTED, EVENT_MESSAGE_CREATED, EVENT_MESSAGE_EPHEMERAL,
        MESSAGE_SCHEMA_VERSION, STREAM_MESSAGE_DLQ,
    },
    message_store::{AcceptedMarker, CachedMessage, MessageStore, MessageStoreError},
    message_transfer,
    message_worker::{connect_runtime_postgres, get_consumer},
};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};

const TEST_SHARDS: u32 = 18;
const SHARD_HISTORY: u32 = 16;
const SHARD_REDELIVERY: u32 = 17;
const CONSUMER_ACK_WAIT: Duration = Duration::from_secs(2);
const WORKER_READY_TIMEOUT: Duration = Duration::from_secs(15);
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

const REQUIRED_ENV: &[&str] = &[
    "SYNCWAVE_NATS_URL",
    "SYNCWAVE_NATS_SETUP_USER",
    "NATS_SETUP_PASSWORD",
    "SYNCWAVE_MESSAGE_NATS_USER",
    "SYNCWAVE_MESSAGE_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_SEQ_NATS_USER",
    "SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_PUSH_NATS_USER",
    "SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_PERSIST_NATS_USER",
    "SYNCWAVE_MESSAGE_PERSIST_NATS_PASSWORD",
    "SYNCWAVE_MESSAGE_REDIS_URL",
    "SYNCWAVE_POSTGRES_URL",
];

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing required real test env {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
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

fn test_consumer_config(name: &str, subject: String) -> pull::Config {
    pull::Config {
        durable_name: Some(name.to_string()),
        ack_policy: AckPolicy::Explicit,
        ack_wait: CONSUMER_ACK_WAIT,
        max_ack_pending: 1,
        max_deliver: -1,
        deliver_policy: DeliverPolicy::All,
        filter_subject: subject,
        ..Default::default()
    }
}

async fn delete_test_consumers(setup_js: &jetstream::Context) {
    for stage in [MessageStage::Seq, MessageStage::Push, MessageStage::Persist] {
        let Ok(stream) = setup_js.get_stream(stage.stream()).await else {
            continue;
        };
        for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
            let _ = stream.delete_consumer(&consumer_for(stage, shard)).await;
        }
    }
    let Ok(dlq) = setup_js.get_stream(STREAM_MESSAGE_DLQ).await else {
        return;
    };
    for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
        let _ = dlq
            .delete_consumer(&format!("message-test-dlq-{shard}"))
            .await;
    }
}

async fn ensure_consumer(stream: &Stream, name: &str, subject: String) {
    let config = test_consumer_config(name, subject);
    stream
        .get_or_create_consumer(name, config.clone())
        .await
        .unwrap_or_else(|_| panic!("create test consumer {name} failed"));
    stream
        .update_consumer(config)
        .await
        .unwrap_or_else(|_| panic!("update test consumer {name} failed"));
}

async fn create_test_consumers(setup_js: &jetstream::Context) {
    for stage in [MessageStage::Seq, MessageStage::Push, MessageStage::Persist] {
        let stream = setup_js
            .get_stream(stage.stream())
            .await
            .unwrap_or_else(|_| panic!("test stream {} missing", stage.stream()));
        for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
            let name = consumer_for(stage, shard);
            let subject = subject_for(stage, shard);
            ensure_consumer(&stream, &name, subject).await;
        }
    }
    let dlq = setup_js
        .get_stream(STREAM_MESSAGE_DLQ)
        .await
        .expect("message DLQ stream missing");
    for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
        ensure_consumer(
            &dlq,
            &format!("message-test-dlq-{shard}"),
            format!("events.message.dlq.seq.{shard}"),
        )
        .await;
    }
}

async fn assert_test_consumers_absent(setup_js: &jetstream::Context) {
    for stage in [MessageStage::Seq, MessageStage::Push, MessageStage::Persist] {
        let stream = setup_js
            .get_stream(stage.stream())
            .await
            .expect("test stream missing during cleanup");
        for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
            let name = consumer_for(stage, shard);
            assert!(
                stream.consumer_info(&name).await.is_err(),
                "test consumer {name} was left behind"
            );
        }
    }
    let dlq = setup_js
        .get_stream(STREAM_MESSAGE_DLQ)
        .await
        .expect("message DLQ stream missing during cleanup");
    for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
        let name = format!("message-test-dlq-{shard}");
        assert!(
            dlq.consumer_info(&name).await.is_err(),
            "test DLQ consumer {name} was left behind"
        );
    }
}

async fn fetch_messages(consumer: &PullConsumer, max: usize, wait: Duration) -> Vec<JsMessage> {
    let mut collected = Vec::new();
    let deadline = Instant::now() + wait;
    while collected.len() < max {
        let remaining = deadline.saturating_duration_since(Instant::now());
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

fn delivered(message: &JsMessage) -> i64 {
    message.info().expect("JetStream message info").delivered
}

async fn publish_accepted(
    js: &jetstream::Context,
    shard: u32,
    envelope: &MessageEnvelope<MessageAcceptedData>,
) {
    let subject = subject_for(MessageStage::Seq, shard);
    let payload = serde_json::to_vec(envelope).expect("serialize accepted event");
    let mut headers = async_nats::HeaderMap::new();
    headers.insert("Nats-Msg-Id", envelope.data.message_id.to_string());
    js.publish_with_headers(subject, headers, payload.into())
        .await
        .expect("publish accepted event")
        .await
        .expect("accepted event PubAck");
}

fn accepted_envelope(
    generator: &IdGenerator,
    room_id: SnowflakeId,
    content: &str,
    online_only: bool,
) -> MessageEnvelope<MessageAcceptedData> {
    let message_id = generator.next().expect("test message id");
    let event_id = generator.next().expect("test event id");
    let sender_id = generator.next().expect("test sender id");
    let flags = ClientMessageFlags {
        is_online_only: online_only,
        not_offline_push: false,
    };
    let send = MessageSendMetadata {
        is_online_only: online_only,
        ..Default::default()
    };
    let options = MessageOptions::for_user_message(UserMessageKind::Normal, flags, false)
        .expect("valid test message options");
    let metadata = MessageMetadata::from_send(&send, options, "test");
    let request_hash = hex::encode(request_hash_v2("text/plain", content, &send));
    let created_at = Utc::now();
    MessageEnvelope {
        schema_version: MESSAGE_SCHEMA_VERSION,
        event_id,
        event_type: EVENT_MESSAGE_ACCEPTED.to_string(),
        occurred_at: created_at,
        trace_id: random_correlation_id(),
        data: MessageAcceptedData {
            message_id,
            room_id,
            sender_id,
            client_msg_id: unique("dispatch"),
            request_hash,
            content_type: "text/plain".to_string(),
            content: content.to_string(),
            created_at,
            room_acl_version: 1,
            sender_membership_epoch: 1,
            request_fingerprint_version: 2,
            client_flags: flags,
            metadata,
        },
    }
}

async fn room_for_shard(generator: &IdGenerator, store: &MessageStore, shard: u32) -> SnowflakeId {
    for _ in 0..4096 {
        let id = generator.next().expect("test room id");
        if shard_for_room(id, TEST_SHARDS) != shard {
            continue;
        }
        match store.initialize_sequence(id).await {
            Ok(()) => return id,
            Err(MessageStoreError::CorruptState) => continue,
            Err(_) => panic!("message Redis unavailable while preparing test room"),
        }
    }
    panic!("could not generate a test room for shard {shard}");
}

async fn insert_persisted_message(pool: &PgPool, data: &MessageAcceptedData) {
    let request_hash = hex::decode(&data.request_hash).expect("test request hash hex");
    let options = serde_json::to_value(data.metadata.options).expect("test options json");
    let at_user_id_list: Vec<i64> = data
        .metadata
        .at_user_id_list
        .iter()
        .map(|id| id.get())
        .collect();
    let offline_push_info = data
        .metadata
        .offline_push_info
        .as_ref()
        .map(|info| serde_json::to_value(info).expect("test offline push json"));
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content, \
          sender_platform, options, at_user_id_list, at_all, attached_info, ex, offline_push_info, \
          client_format_version, request_fingerprint_version) \
         VALUES ($1, $2, 1, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
    )
    .bind(data.message_id)
    .bind(data.room_id)
    .bind(data.sender_id)
    .bind(&data.client_msg_id)
    .bind(request_hash)
    .bind(&data.content_type)
    .bind(&data.content)
    .bind(&data.metadata.sender_platform)
    .bind(options)
    .bind(at_user_id_list)
    .bind(data.metadata.at_all)
    .bind(&data.metadata.attached_info)
    .bind(&data.metadata.ex)
    .bind(offline_push_info)
    .bind(data.metadata.client_format_version)
    .bind(i32::from(data.request_fingerprint_version))
    .execute(pool)
    .await
    .expect("insert persisted redelivery fixture");
}

async fn release_owner_if_present(store: &MessageStore, shard: u32) {
    let key = owner_key(MessageStage::Seq, shard);
    if let Ok(Some(owner)) = store.get_raw(&key).await {
        let _ = store
            .release_owner(MessageStage::Seq, shard, owner.trim())
            .await;
    }
}

async fn wait_for_owners(
    store: &MessageStore,
    worker: &mut tokio::task::JoinHandle<Result<(), SafeError>>,
    worker_id: &str,
) {
    let deadline = Instant::now() + WORKER_READY_TIMEOUT;
    loop {
        let mut ready = true;
        for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
            let owner = store
                .get_raw(&owner_key(MessageStage::Seq, shard))
                .await
                .expect("read message owner key");
            if owner.as_deref() != Some(worker_id) {
                ready = false;
            }
        }
        if ready {
            return;
        }
        if worker.is_finished() {
            panic!("message transfer worker exited before acquiring shard ownership");
        }
        if Instant::now() >= deadline {
            panic!("message transfer worker did not acquire test shards in time");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn wait_for_event(consumer: &PullConsumer, label: &str, wait: Duration) -> JsMessage {
    let mut batch = fetch_messages(consumer, 1, wait).await;
    batch
        .pop()
        .unwrap_or_else(|| panic!("timed out waiting for {label}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn history_and_ephemeral_dispatch_redelivery_and_prepared_recovery_are_real() {
    let _ = syncwave_platform::telemetry::init();
    for name in REQUIRED_ENV {
        let _ = required(name);
    }

    let setup_client = connect_user("SYNCWAVE_NATS_SETUP_USER", "NATS_SETUP_PASSWORD").await;
    let setup_js = jetstream::new(setup_client.clone());
    let api_client = connect_user(
        "SYNCWAVE_MESSAGE_NATS_USER",
        "SYNCWAVE_MESSAGE_NATS_PASSWORD",
    )
    .await;
    let api_js = jetstream::new(api_client);
    let push_client = connect_user(
        "SYNCWAVE_MESSAGE_PUSH_NATS_USER",
        "SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD",
    )
    .await;
    let persist_client = connect_user(
        "SYNCWAVE_MESSAGE_PERSIST_NATS_USER",
        "SYNCWAVE_MESSAGE_PERSIST_NATS_PASSWORD",
    )
    .await;

    delete_test_consumers(&setup_js).await;
    create_test_consumers(&setup_js).await;

    let store = MessageStore::from_env(
        "collaboration",
        MessageStoreConfig::from_env().expect("message store config"),
    )
    .expect("real message Redis store");
    store.ping().await.expect("real message Redis ping");
    let pool = connect_runtime_postgres()
        .await
        .expect("real collaboration runtime PostgreSQL");

    // Test-only shards 16/17 are not consumed by the deployed 16-shard
    // workers. The worker in this test is started explicitly with 18 shards
    // and the same production `run()` code.
    for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
        release_owner_if_present(&store, shard).await;
    }

    let generator = IdGenerator::new(IdNamespace::Test, 6399).expect("test id generator");
    let ephemeral_room = room_for_shard(&generator, &store, SHARD_HISTORY).await;
    let persistent_room = room_for_shard(&generator, &store, SHARD_HISTORY).await;
    let persisted_redelivery_room = room_for_shard(&generator, &store, SHARD_HISTORY).await;
    let prepared_recovery_room = room_for_shard(&generator, &store, SHARD_REDELIVERY).await;

    let ephemeral_event =
        accepted_envelope(&generator, ephemeral_room, "online-only dispatch", true);
    let persistent_event =
        accepted_envelope(&generator, persistent_room, "persistent dispatch", false);
    let persisted_redelivery_event = accepted_envelope(
        &generator,
        persisted_redelivery_room,
        "persisted redelivery",
        false,
    );
    let prepared_recovery_event = accepted_envelope(
        &generator,
        prepared_recovery_room,
        "prepared recovery",
        false,
    );

    insert_persisted_message(&pool, &persisted_redelivery_event.data).await;
    let seed_owner = "dispatch-prepare-fixture";
    assert!(store
        .acquire_owner(MessageStage::Seq, SHARD_REDELIVERY, seed_owner)
        .await
        .unwrap());
    let seed = &prepared_recovery_event.data;
    assert_eq!(
        store
            .prepare_sequence(
                prepared_recovery_room,
                seed.message_id,
                prepared_recovery_event.event_id,
                SHARD_REDELIVERY,
                "displaced-owner",
            )
            .await
            .unwrap_err(),
        MessageStoreError::OwnerLost,
    );
    let prepared = store
        .prepare_sequence(
            prepared_recovery_room,
            prepared_recovery_event.data.message_id,
            prepared_recovery_event.event_id,
            SHARD_REDELIVERY,
            seed_owner,
        )
        .await
        .expect("seed crashed sequence preparation");
    assert_eq!(prepared.room_seq, 1);
    let cache = CachedMessage {
        id: seed.message_id,
        room_id: seed.room_id,
        room_seq: prepared.room_seq,
        sender_id: seed.sender_id,
        client_msg_id: seed.client_msg_id.clone(),
        content_type: seed.content_type.clone(),
        content: seed.content.clone(),
        version: 1,
        recalled_at: None,
        recalled_by: None,
        created_at: seed.created_at,
        updated_at: seed.created_at,
    };
    assert_eq!(
        store
            .cache_message(&cache, SHARD_REDELIVERY, "displaced-owner")
            .await
            .unwrap_err(),
        MessageStoreError::OwnerLost,
    );
    assert!(store
        .cached_message(cache.room_id, cache.room_seq)
        .await
        .unwrap()
        .is_none());
    assert!(store
        .release_owner(MessageStage::Seq, SHARD_REDELIVERY, seed_owner)
        .await
        .unwrap());
    store
        .write_accepted_marker(
            ephemeral_event.data.message_id,
            &AcceptedMarker {
                room_id: ephemeral_room,
                sender_id: ephemeral_event.data.sender_id,
                client_msg_id: ephemeral_event.data.client_msg_id.clone(),
                created_at: ephemeral_event.data.created_at,
            },
        )
        .await
        .expect("seed accepted read-through marker");

    // Deliver each input without ACK on its own shard, then let the real
    // broker redeliver. The worker starts with the production pending limit.
    for (shard, accepted) in [
        (SHARD_HISTORY, &persisted_redelivery_event),
        (SHARD_REDELIVERY, &prepared_recovery_event),
    ] {
        publish_accepted(&api_js, shard, accepted).await;
        let consumer = get_consumer(&setup_client, MessageStage::Seq, shard)
            .await
            .expect("real seq consumer for test shard");
        let first = wait_for_event(&consumer, "first delivery", Duration::from_secs(10)).await;
        assert_eq!(delivered(&first), 1);
        drop(first);
        tokio::time::sleep(CONSUMER_ACK_WAIT + Duration::from_millis(500)).await;
        let replay = wait_for_event(&consumer, "broker redelivery", Duration::from_secs(10)).await;
        assert!(delivered(&replay) >= 2);
        let envelope: MessageEnvelope<MessageAcceptedData> =
            serde_json::from_slice(&replay.payload).expect("redelivered accepted envelope");
        assert_eq!(envelope.data.message_id, accepted.data.message_id);
    }

    env::set_var("SYNCWAVE_MESSAGE_SHARDS", TEST_SHARDS.to_string());
    env::set_var("SYNCWAVE_MESSAGE_SHARD_START", SHARD_HISTORY.to_string());
    env::set_var(
        "SYNCWAVE_MESSAGE_SHARD_END",
        (SHARD_REDELIVERY + 1).to_string(),
    );
    let worker_id = format!("dispatch-test-{}", random_correlation_id());
    env::set_var("SYNCWAVE_MESSAGE_WORKER_ID", &worker_id);

    let mut worker = tokio::spawn(async move {
        let result = message_transfer::run().await;
        if let Err(error) = &result {
            tracing::error!(
                code = "message_dispatch_test_worker_failed",
                reason = error.0
            );
        }
        result
    });
    wait_for_owners(&store, &mut worker, &worker_id).await;

    let push_history = get_consumer(&push_client, MessageStage::Push, SHARD_HISTORY)
        .await
        .expect("history push consumer");
    let persist_history = get_consumer(&persist_client, MessageStage::Persist, SHARD_HISTORY)
        .await
        .expect("history persist consumer");
    let push_redelivery = get_consumer(&push_client, MessageStage::Push, SHARD_REDELIVERY)
        .await
        .expect("redelivery push consumer");
    let persist_redelivery = get_consumer(&persist_client, MessageStage::Persist, SHARD_REDELIVERY)
        .await
        .expect("redelivery persist consumer");
    assert!(fetch_messages(&push_history, 1, Duration::from_secs(1))
        .await
        .is_empty());
    assert!(fetch_messages(&persist_history, 1, Duration::from_secs(1))
        .await
        .is_empty());

    // Prepared recovery: the worker must reuse the seeded sequence and publish
    // one created event to both branches. The persisted redelivery input must
    // be acknowledged without any downstream event.
    let recovered_create =
        wait_for_event(&push_redelivery, "prepared recovery push", FETCH_TIMEOUT).await;
    let recovered_envelope: MessageEnvelope<MessageCreatedData> =
        serde_json::from_slice(&recovered_create.payload).expect("recovered created push");
    assert_eq!(recovered_envelope.event_type, EVENT_MESSAGE_CREATED);
    assert_eq!(
        recovered_envelope.event_id,
        prepared_recovery_event.event_id
    );
    assert_eq!(
        recovered_envelope.data.message_id,
        prepared_recovery_event.data.message_id
    );
    assert_eq!(recovered_envelope.data.room_seq, prepared.room_seq);
    assert_eq!(recovered_envelope.data.room_id, prepared_recovery_room);
    assert_eq!(
        recovered_envelope.data.metadata.options,
        MessageOptions::user_message_defaults()
    );
    recovered_create.ack().await.expect("ack recovered push");
    let recovered_persist = wait_for_event(
        &persist_redelivery,
        "prepared recovery persist",
        FETCH_TIMEOUT,
    )
    .await;
    let recovered_persist_envelope: MessageEnvelope<MessageCreatedData> =
        serde_json::from_slice(&recovered_persist.payload).expect("recovered created persist");
    assert_eq!(recovered_persist_envelope.event_type, EVENT_MESSAGE_CREATED);
    assert_eq!(
        recovered_persist_envelope.data.message_id,
        prepared_recovery_event.data.message_id
    );
    assert_eq!(recovered_persist_envelope.data.room_seq, prepared.room_seq);
    recovered_persist
        .ack()
        .await
        .expect("ack recovered persist");
    assert!(fetch_messages(&push_redelivery, 1, Duration::from_secs(1))
        .await
        .is_empty());
    assert!(
        fetch_messages(&persist_redelivery, 1, Duration::from_secs(1))
            .await
            .is_empty()
    );
    assert_eq!(
        store
            .current_sequence(prepared_recovery_room)
            .await
            .expect("prepared room sequence"),
        prepared.room_seq
    );
    assert!(store
        .cached_message(prepared_recovery_room, prepared.room_seq)
        .await
        .expect("prepared cache read")
        .is_some());
    assert_eq!(
        store
            .current_sequence(persisted_redelivery_room)
            .await
            .expect("persisted redelivery room sequence"),
        0
    );
    assert!(!store
        .has_preparation(persisted_redelivery_event.data.message_id)
        .await
        .expect("persisted redelivery preparation"));
    assert!(store
        .has_preparation(prepared_recovery_event.data.message_id)
        .await
        .expect("prepared recovery preparation remains for persistence cleanup"));

    // Online-only classification: only to_push gets message.ephemeral. The
    // room sequence, prepare/cache and to_persist must remain untouched while
    // the accepted read-through marker is cleaned up.
    publish_accepted(&api_js, SHARD_HISTORY, &ephemeral_event).await;
    let ephemeral_push = wait_for_event(&push_history, "ephemeral push", FETCH_TIMEOUT).await;
    let ephemeral_raw: MessageEnvelope<serde_json::Value> =
        serde_json::from_slice(&ephemeral_push.payload).expect("ephemeral raw envelope");
    assert_eq!(ephemeral_raw.event_type, EVENT_MESSAGE_EPHEMERAL);
    assert_eq!(ephemeral_raw.event_id, ephemeral_event.event_id);
    assert_eq!(
        ephemeral_raw.data["message_id"],
        ephemeral_event.data.message_id.to_string()
    );
    assert_eq!(
        ephemeral_raw.data["room_id"],
        ephemeral_event.data.room_id.to_string()
    );
    assert_eq!(
        ephemeral_raw.data["metadata"]["options"]["is_history"].as_bool(),
        Some(false)
    );
    assert_eq!(
        ephemeral_raw.data["metadata"]["options"]["is_persistent"].as_bool(),
        Some(false)
    );
    assert!(ephemeral_raw.data.get("room_seq").is_none());
    assert!(ephemeral_raw.data.get("message_version").is_none());
    assert!(ephemeral_raw.data.get("change_cursor").is_none());
    let ephemeral_typed: MessageEphemeralData =
        serde_json::from_value(ephemeral_raw.data.clone()).expect("ephemeral typed data");
    assert_eq!(ephemeral_typed.message_id, ephemeral_event.data.message_id);
    assert_eq!(ephemeral_typed.content, ephemeral_event.data.content);
    assert_eq!(
        ephemeral_typed.client_msg_id,
        ephemeral_event.data.client_msg_id
    );
    ephemeral_push.ack().await.expect("ack ephemeral push");
    assert!(fetch_messages(&persist_history, 1, Duration::from_secs(1))
        .await
        .is_empty());
    assert_eq!(
        store
            .current_sequence(ephemeral_room)
            .await
            .expect("ephemeral room sequence"),
        0
    );
    assert!(!store
        .has_preparation(ephemeral_event.data.message_id)
        .await
        .expect("ephemeral preparation"));
    assert!(store
        .accepted_marker(ephemeral_event.data.message_id)
        .await
        .expect("ephemeral accepted marker")
        .is_none());
    assert!(store
        .cached_message_by_id(ephemeral_event.data.message_id)
        .await
        .expect("ephemeral cache")
        .is_none());

    // History/persistent classification keeps sequence, cache, push and
    // persist branches.
    publish_accepted(&api_js, SHARD_HISTORY, &persistent_event).await;
    let persistent_push = wait_for_event(&push_history, "persistent push", FETCH_TIMEOUT).await;
    let persistent_push_envelope: MessageEnvelope<MessageCreatedData> =
        serde_json::from_slice(&persistent_push.payload).expect("persistent created push");
    assert_eq!(persistent_push_envelope.event_type, EVENT_MESSAGE_CREATED);
    assert_eq!(
        persistent_push_envelope.data.message_id,
        persistent_event.data.message_id
    );
    assert_eq!(persistent_push_envelope.data.room_seq, 1);
    assert_eq!(persistent_push_envelope.data.room_id, persistent_room);
    assert_eq!(
        persistent_push_envelope.data.metadata.options,
        MessageOptions::user_message_defaults()
    );
    persistent_push.ack().await.expect("ack persistent push");
    let persistent_persist =
        wait_for_event(&persist_history, "persistent persist", FETCH_TIMEOUT).await;
    let persistent_persist_envelope: MessageEnvelope<MessageCreatedData> =
        serde_json::from_slice(&persistent_persist.payload).expect("persistent created persist");
    assert_eq!(
        persistent_persist_envelope.event_type,
        EVENT_MESSAGE_CREATED
    );
    assert_eq!(
        persistent_persist_envelope.data.message_id,
        persistent_event.data.message_id
    );
    assert_eq!(persistent_persist_envelope.data.room_seq, 1);
    persistent_persist
        .ack()
        .await
        .expect("ack persistent persist");
    assert_eq!(
        store
            .current_sequence(persistent_room)
            .await
            .expect("persistent room sequence"),
        1
    );
    let cached = store
        .cached_message(persistent_room, 1)
        .await
        .expect("persistent cache read")
        .expect("persistent cache exists");
    assert_eq!(cached.id, persistent_event.data.message_id);
    assert!(store
        .has_preparation(persistent_event.data.message_id)
        .await
        .expect("persistent preparation"));

    // No poison message should have been produced by any of these real runs.
    let dlq_stream = setup_js
        .get_stream(STREAM_MESSAGE_DLQ)
        .await
        .expect("DLQ stream");
    for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
        let dlq_consumer: PullConsumer = dlq_stream
            .get_consumer(&format!("message-test-dlq-{shard}"))
            .await
            .expect("test DLQ consumer");
        assert!(
            fetch_messages(&dlq_consumer, 1, Duration::from_secs(1))
                .await
                .is_empty(),
            "unexpected DLQ message for shard {shard}"
        );
    }

    worker.abort();
    let _ = worker.await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    for shard in [SHARD_HISTORY, SHARD_REDELIVERY] {
        let _ = store
            .release_owner(MessageStage::Seq, shard, &worker_id)
            .await;
        let owner = store
            .get_raw(&owner_key(MessageStage::Seq, shard))
            .await
            .expect("read message owner key during cleanup");
        assert!(owner.is_none(), "shard {shard} owner key was left behind");
    }
    delete_test_consumers(&setup_js).await;
    assert_test_consumers_absent(&setup_js).await;
    sqlx::query("DELETE FROM messages WHERE id = $1")
        .bind(persisted_redelivery_event.data.message_id)
        .execute(&pool)
        .await
        .expect("delete persisted redelivery fixture");

    println!(
        "message dispatch real test: redelivery>=2, prepared_room_seq={}, ephemeral_room_seq=0, history_room_seq=1, DLQ=empty",
        prepared.room_seq
    );
}
