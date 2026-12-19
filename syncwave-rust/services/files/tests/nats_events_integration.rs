#![cfg(feature = "integration")]

mod common;

use async_nats::jetstream;
use std::time::{Duration, Instant};
use syncwave_files::{
    service::{ReserveItem, ReserveRequest},
    worker,
};
use tokio_util::sync::CancellationToken;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing env {name}"))
}

async fn connect_user(user: &str, password: &str) -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password(user.to_string(), password.to_string())
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(3)))
        .connect(&env("SYNCWAVE_TEST_NATS_URL"))
        .await
        .expect("NATS user connects")
}

async fn wait_for<F, Fut>(label: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if check().await {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for {label}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test]
async fn nats_files_events_confirm_release_and_poison_dlq_are_real() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(12, 12);
    let file = common::upload_bytes(&service, &user, "message", "nats.png", &png)
        .await
        .unwrap()
        .id;
    let message_id = generator.next().unwrap();
    let room_id = generator.next().unwrap();
    service
        .reserve(
            &common::required_env("SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN"),
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: message_id,
                scope_id: Some(room_id),
                ref_version: 1,
                actor_user_id: user.user_id,
                items: vec![ReserveItem {
                    file_id: file,
                    use_kind: "image".into(),
                    use_basis: "owner".into(),
                }],
            },
        )
        .await
        .expect("reserve");

    // Start the real worker consumer on the durable stream consumer.
    let mut worker_config = common::test_worker_config();
    worker_config.gc_interval = Duration::from_millis(3_600_000);
    let stop = CancellationToken::new();
    let worker_handle = tokio::spawn(worker::run_with_stop(worker_config, stop.clone()));

    let outbox = connect_user("outbox", &env("NATS_OUTBOX_PASSWORD")).await;
    let confirm_payload = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        message_id,
        1,
        common::reference_data("message", message_id, Some(room_id), 1, &[file]),
    );
    outbox
        .publish(
            "events.files.file_reference.confirmed",
            confirm_payload.into(),
        )
        .await
        .expect("publish confirmed");
    outbox.flush().await.expect("flush confirmed");
    wait_for("confirmed reference", || {
        let pool = pool.clone();
        async move {
            let confirmed: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM file_references WHERE file_id = $1 \
                 AND ref_type = 'message' AND ref_id = $2 AND confirmed_at IS NOT NULL",
            )
            .bind(file)
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .unwrap_or(0);
            confirmed == 1
        }
    })
    .await;
    let bound: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT bound_at FROM files WHERE id = $1")
            .bind(file)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(bound.is_some(), "confirmed event sets bound_at");

    let release_payload = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        message_id,
        2,
        common::reference_data("message", message_id, Some(room_id), 2, &[file]),
    );
    outbox
        .publish(
            "events.files.file_reference.released",
            release_payload.into(),
        )
        .await
        .expect("publish released");
    outbox.flush().await.expect("flush released");
    wait_for("released reference", || {
        let pool = pool.clone();
        async move {
            let remaining: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM file_references WHERE file_id = $1 \
                 AND ref_type = 'message' AND ref_id = $2",
            )
            .bind(file)
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .unwrap_or(1);
            remaining == 0
        }
    })
    .await;

    // Poison event must reach the durable DLQ before ACK.
    let setup = connect_user("setup", &env("NATS_SETUP_PASSWORD")).await;
    let setup_js = jetstream::new(setup);
    let mut dlq = setup_js
        .get_stream("SYNCWAVE_FILES_REF_DLQ")
        .await
        .expect("files DLQ stream exists");
    let before = dlq.info().await.expect("dlq info").state.messages;
    outbox
        .publish(
            "events.files.file_reference.confirmed",
            b"not-json".to_vec().into(),
        )
        .await
        .expect("publish poison");
    outbox.flush().await.expect("flush poison");
    wait_for("poison DLQ record", || {
        let mut dlq = dlq.clone();
        async move {
            let info = match dlq.info().await {
                Ok(info) => info,
                Err(_) => return false,
            };
            info.state.messages > before
        }
    })
    .await;
    let last_sequence = dlq
        .info()
        .await
        .expect("dlq info after")
        .state
        .last_sequence;
    let raw = dlq
        .get_raw_message(last_sequence)
        .await
        .expect("dlq raw message");
    let record: serde_json::Value = serde_json::from_slice(&raw.payload).expect("dlq JSON");
    assert_eq!(record["reason"], "invalid_event_envelope");
    assert_eq!(
        record["original_subject"],
        "events.files.file_reference.confirmed"
    );
    assert!(record.get("original").is_some());

    // No Inbox table is created.
    let inbox_tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' AND lower(table_name) LIKE '%inbox%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(inbox_tables, 0);

    stop.cancel();
    let result = tokio::time::timeout(Duration::from_secs(15), worker_handle)
        .await
        .expect("worker stops in time")
        .expect("worker task");
    assert!(result.is_ok(), "worker stopped cleanly: {result:?}");
    common::cleanup_file(&pool, &store, file).await;
    pool.close().await;
}

#[tokio::test]
async fn nats_acl_isolates_files_collaboration_and_realtime_users() {
    let files_user = env("SYNCWAVE_TEST_FILES_NATS_USER");
    let files_password = env("SYNCWAVE_TEST_FILES_NATS_PASSWORD");
    let realtime = connect_user("realtime", &env("NATS_REALTIME_PASSWORD")).await;
    let outbox = connect_user("outbox", &env("NATS_OUTBOX_PASSWORD")).await;
    let files = connect_user(&files_user, &files_password).await;

    let files_js = jetstream::new(files.clone());
    let realtime_js = jetstream::new(realtime.clone());
    let outbox_js = jetstream::new(outbox.clone());

    let files_stream = files_js
        .get_stream("SYNCWAVE_FILES_REF_EVENTS")
        .await
        .expect("files user may read its event stream info");
    let files_dlq = files_js
        .get_stream("SYNCWAVE_FILES_REF_DLQ")
        .await
        .expect("files user may read its DLQ stream info");
    drop(files_stream);
    drop(files_dlq);
    assert!(
        files_js
            .get_stream("SYNCWAVE_COLLABORATION_EVENTS")
            .await
            .is_err(),
        "files user must not read collaboration stream"
    );
    assert!(
        files_js.get_stream("SYNCWAVE_REALTIME_DLQ").await.is_err(),
        "files user must not read realtime DLQ"
    );
    assert!(
        realtime_js
            .get_stream("SYNCWAVE_COLLABORATION_EVENTS")
            .await
            .is_err(),
        "legacy realtime stream-info permission is retired with the router"
    );
    assert!(
        realtime_js
            .get_stream("SYNCWAVE_FILES_REF_EVENTS")
            .await
            .is_err(),
        "realtime must not read files stream"
    );
    assert!(
        realtime_js
            .get_stream("SYNCWAVE_FILES_REF_DLQ")
            .await
            .is_err(),
        "realtime must not read files DLQ"
    );

    // Outbox user may publish a Files reference event (valid no-op confirm).
    let generator = common::test_generator();
    let noop_message = generator.next().unwrap();
    let room = generator.next().unwrap();
    let noop_file = generator.next().unwrap();
    let noop_payload = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        noop_message,
        1,
        common::reference_data("message", noop_message, Some(room), 1, &[noop_file]),
    );
    let ack = tokio::time::timeout(Duration::from_secs(5), async {
        let ack = outbox_js
            .publish(
                "events.files.file_reference.confirmed",
                noop_payload.clone().into(),
            )
            .await?;
        ack.await
    })
    .await
    .expect("outbox publish did not hang")
    .expect("outbox may publish files reference events");
    let _ = ack;

    // Files user may not publish business events or collaboration events.
    let denied = tokio::time::timeout(Duration::from_secs(2), async {
        match files_js
            .publish(
                "events.files.file_reference.confirmed",
                noop_payload.clone().into(),
            )
            .await
        {
            Ok(ack) => ack.await.map(|_| ()).map_err(|_| ()),
            Err(_) => Err(()),
        }
    })
    .await;
    assert!(
        !matches!(denied, Ok(Ok(()))),
        "files user must not publish reference events"
    );
    let denied_collab = tokio::time::timeout(Duration::from_secs(2), async {
        match files_js
            .publish("events.collaboration.message.created", b"x".to_vec().into())
            .await
        {
            Ok(ack) => ack.await.map(|_| ()).map_err(|_| ()),
            Err(_) => Err(()),
        }
    })
    .await;
    assert!(
        !matches!(denied_collab, Ok(Ok(()))),
        "files user must not publish collaboration events"
    );
}

#[tokio::test]
async fn nats_favorite_events_confirm_scope_release_are_real() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let owner = common::test_user();
    let fan = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(12, 12);
    let favorite_file = common::upload_bytes(&service, &owner, "sticker", "fav.png", &png)
        .await
        .unwrap()
        .id;
    let message_file = common::upload_bytes(&service, &owner, "sticker", "msg.png", &png)
        .await
        .unwrap()
        .id;
    let message_id = generator.next().unwrap();
    let room = generator.next().unwrap();
    let token = common::required_env("SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN");
    service
        .reserve(
            &token,
            ReserveRequest {
                ref_type: "sticker_favorite".into(),
                ref_id: fan.user_id,
                scope_id: None,
                ref_version: 1,
                actor_user_id: fan.user_id,
                items: vec![ReserveItem {
                    file_id: favorite_file,
                    use_kind: "favorite".into(),
                    use_basis: "source_visible".into(),
                }],
            },
        )
        .await
        .expect("favorite reserve");
    service
        .reserve(
            &token,
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: message_id,
                scope_id: Some(room),
                ref_version: 1,
                actor_user_id: owner.user_id,
                items: vec![ReserveItem {
                    file_id: message_file,
                    use_kind: "sticker".into(),
                    use_basis: "owner".into(),
                }],
            },
        )
        .await
        .expect("message reserve");

    let mut worker_config = common::test_worker_config();
    worker_config.gc_interval = Duration::from_millis(3_600_000);
    let stop = CancellationToken::new();
    let worker_handle = tokio::spawn(worker::run_with_stop(worker_config, stop.clone()));
    let outbox = connect_user("outbox", &env("NATS_OUTBOX_PASSWORD")).await;

    let confirm = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        fan.user_id,
        1,
        common::reference_data("sticker_favorite", fan.user_id, None, 1, &[favorite_file]),
    );
    outbox
        .publish("events.files.file_reference.confirmed", confirm.into())
        .await
        .expect("publish favorite confirm");
    outbox.flush().await.expect("flush favorite confirm");
    wait_for("favorite confirmed", || {
        let pool = pool.clone();
        async move {
            let confirmed: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM file_references WHERE file_id = $1 \
                 AND ref_type = 'sticker_favorite' AND ref_id = $2 AND confirmed_at IS NOT NULL",
            )
            .bind(favorite_file)
            .bind(fan.user_id)
            .fetch_one(&pool)
            .await
            .unwrap_or(0);
            confirmed == 1
        }
    })
    .await;

    // Room scope release deletes the message reference and preserves the
    // sticker_favorite reference.
    let scope_event = common::event_envelope(
        generator.next().unwrap(),
        "file.scope.released",
        room,
        5,
        serde_json::json!({"scope_type": "room", "scope_id": room}),
    );
    outbox
        .publish(
            "events.files.file_reference.scope.released",
            scope_event.into(),
        )
        .await
        .expect("publish scope release");
    outbox.flush().await.expect("flush scope release");
    wait_for("message ref released by scope", || {
        let pool = pool.clone();
        async move {
            let remaining: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM file_references WHERE ref_type = 'message' AND ref_id = $1",
            )
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .unwrap_or(1);
            remaining == 0
        }
    })
    .await;
    let favorite_after_scope: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE file_id = $1 AND ref_type = 'sticker_favorite'",
    )
    .bind(favorite_file)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        favorite_after_scope, 1,
        "scope release never removes favorites"
    );

    let release = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        fan.user_id,
        2,
        common::reference_data("sticker_favorite", fan.user_id, None, 2, &[favorite_file]),
    );
    outbox
        .publish("events.files.file_reference.released", release.into())
        .await
        .expect("publish favorite release");
    outbox.flush().await.expect("flush favorite release");
    wait_for("favorite released", || {
        let pool = pool.clone();
        async move {
            let remaining: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM file_references WHERE file_id = $1 \
                 AND ref_type = 'sticker_favorite' AND ref_id = $2",
            )
            .bind(favorite_file)
            .bind(fan.user_id)
            .fetch_one(&pool)
            .await
            .unwrap_or(1);
            remaining == 0
        }
    })
    .await;

    stop.cancel();
    let result = tokio::time::timeout(Duration::from_secs(15), worker_handle)
        .await
        .expect("worker stops in time")
        .expect("worker task");
    assert!(result.is_ok(), "worker stopped cleanly: {result:?}");
    common::cleanup_file(&pool, &store, favorite_file).await;
    common::cleanup_file(&pool, &store, message_file).await;
    pool.close().await;
}
