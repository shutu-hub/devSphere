#![cfg(feature = "integration")]

mod common;

use chrono::Utc;
use serde::Deserialize;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use std::collections::BTreeSet;
use std::str::FromStr;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;
use syncwave_files::{
    error::ServiceError,
    service::{ReserveItem, ReserveRequest},
    store,
    worker::{self, EventOutcome, VerifyClient},
};
use syncwave_platform::id::SnowflakeId;

fn collab_token() -> String {
    common::required_env("SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN")
}

fn reserve_message(
    file_ids: &[SnowflakeId],
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    actor: SnowflakeId,
    version: i64,
) -> ReserveRequest {
    ReserveRequest {
        ref_type: "message".into(),
        ref_id: message_id,
        scope_id: Some(room_id),
        ref_version: version,
        actor_user_id: actor,
        items: file_ids
            .iter()
            .map(|file_id| ReserveItem {
                file_id: *file_id,
                use_kind: "image".into(),
                use_basis: "owner".into(),
            })
            .collect(),
    }
}

async fn cleanup_owner(
    pool: &sqlx::PgPool,
    store: &std::sync::Arc<dyn object_store::ObjectStore>,
    owner: SnowflakeId,
) {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM files WHERE owner_id = $1")
        .bind(owner)
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    for raw in ids {
        if let Ok(id) = SnowflakeId::from_raw(raw) {
            common::cleanup_file(pool, store, id).await;
        }
    }
}

#[tokio::test]
async fn reserve_versions_confirm_release_and_scope_events_are_real() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(24, 24);
    let file_a = common::upload_bytes(&service, &user, "message", "a.png", &png)
        .await
        .unwrap()
        .id;
    let file_b = common::upload_bytes(&service, &user, "message", "b.png", &png)
        .await
        .unwrap()
        .id;
    let file_c = common::upload_bytes(&service, &user, "message", "c.png", &png)
        .await
        .unwrap()
        .id;
    let sticker = common::upload_bytes(&service, &user, "sticker", "s.png", &png)
        .await
        .unwrap()
        .id;
    let avatar = common::upload_bytes(&service, &user, "room_avatar", "v.png", &png)
        .await
        .unwrap()
        .id;
    let message_id = generator.next().unwrap();
    let room_id = generator.next().unwrap();

    // Multi-item message reservation, version 1.
    let reserved = service
        .reserve(
            &collab_token(),
            reserve_message(&[file_a, file_b], message_id, room_id, user.user_id, 1),
        )
        .await
        .expect("message reserve");
    assert_eq!(reserved.len(), 2);
    let rows: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT ref_version, confirmed_at IS NOT NULL FROM file_references \
         WHERE ref_type = 'message' AND ref_id = $1 ORDER BY file_id",
    )
    .bind(message_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows, vec![(1, false), (1, false)]);

    let confirm_v1 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        message_id,
        1,
        common::reference_data("message", message_id, Some(room_id), 1, &[file_a, file_b]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm_v1, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    let confirmed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type = 'message' AND ref_id = $1 \
         AND confirmed_at IS NOT NULL",
    )
    .bind(message_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(confirmed, 2);
    let bound: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM files WHERE id IN ($1, $2) AND bound_at IS NOT NULL",
    )
    .bind(file_a)
    .bind(file_b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bound, 2, "confirm sets bound_at on referenced files");

    // A confirm for a version that does not match is an ACKed no-op.
    let stale_confirm = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        message_id,
        2,
        common::reference_data("message", message_id, Some(room_id), 2, &[file_a]),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &stale_confirm,
            "events.files.file_reference.confirmed"
        )
        .await,
        EventOutcome::Ack
    );
    let versions_after_stale: Vec<i64> = sqlx::query_scalar(
        "SELECT ref_version FROM file_references WHERE ref_type = 'message' AND ref_id = $1",
    )
    .bind(message_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(versions_after_stale.iter().all(|version| *version == 1));
    assert_eq!(
        versions_after_stale.len(),
        2,
        "confirm never creates references"
    );

    // Higher version resets the reservation to unconfirmed; lower version conflicts.
    let v2 = service
        .reserve(
            &collab_token(),
            reserve_message(&[file_a, file_b], message_id, room_id, user.user_id, 2),
        )
        .await
        .expect("higher version reserve");
    assert!(v2.iter().all(|reference| !reference.confirmed));
    let rows: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT ref_version, confirmed_at IS NOT NULL FROM file_references \
         WHERE ref_type = 'message' AND ref_id = $1",
    )
    .bind(message_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows, vec![(2, false), (2, false)]);
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                reserve_message(&[file_a], message_id, room_id, user.user_id, 1),
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceVersionConflict
    );

    // Reset GC grace start, then release with a strictly higher event version.
    sqlx::query("UPDATE files SET updated_at = '2000-01-01T00:00:00Z' WHERE id IN ($1, $2)")
        .bind(file_a)
        .bind(file_b)
        .execute(&pool)
        .await
        .unwrap();
    let release = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        message_id,
        3,
        common::reference_data("message", message_id, Some(room_id), 3, &[file_a, file_b]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &release, "events.files.file_reference.released")
            .await,
        EventOutcome::Ack
    );
    let remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type = 'message' AND ref_id = $1",
    )
    .bind(message_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remaining, 0);
    let touched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM files WHERE id IN ($1, $2) AND updated_at > '2020-01-01T00:00:00Z'",
    )
    .bind(file_a)
    .bind(file_b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(touched, 2, "release moves the file GC grace start");

    // room_avatar references carry the room scope and version guard.
    let avatar_room = generator.next().unwrap();
    let avatar_reserve = ReserveRequest {
        ref_type: "room_avatar".into(),
        ref_id: avatar_room,
        scope_id: Some(avatar_room),
        ref_version: 2,
        actor_user_id: user.user_id,
        items: vec![ReserveItem {
            file_id: avatar,
            use_kind: "room_avatar".into(),
            use_basis: "owner".into(),
        }],
    };
    service
        .reserve(&collab_token(), avatar_reserve.clone())
        .await
        .expect("avatar reserve");
    let avatar_confirm = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        avatar_room,
        2,
        common::reference_data("room_avatar", avatar_room, Some(avatar_room), 2, &[avatar]),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &avatar_confirm,
            "events.files.file_reference.confirmed"
        )
        .await,
        EventOutcome::Ack
    );
    let mut avatar_v3 = avatar_reserve.clone();
    avatar_v3.ref_version = 3;
    service
        .reserve(&collab_token(), avatar_v3)
        .await
        .expect("avatar version reset");
    // release event with the same version must not delete.
    let avatar_release_same = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        avatar_room,
        3,
        common::reference_data("room_avatar", avatar_room, Some(avatar_room), 3, &[avatar]),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &avatar_release_same,
            "events.files.file_reference.released"
        )
        .await,
        EventOutcome::Ack
    );
    let still_avatar: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE file_id = $1 AND ref_type = 'room_avatar'",
    )
    .bind(avatar)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        still_avatar, 1,
        "release requires a strictly higher version"
    );
    let avatar_release_higher = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        avatar_room,
        4,
        common::reference_data("room_avatar", avatar_room, Some(avatar_room), 4, &[avatar]),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &avatar_release_higher,
            "events.files.file_reference.released"
        )
        .await,
        EventOutcome::Ack
    );
    let avatar_gone: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE file_id = $1 AND ref_type = 'room_avatar'",
    )
    .bind(avatar)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(avatar_gone, 0);

    // Room scope release deletes message + room_avatar references for that
    // room, keeps sticker_favorite and other rooms' references.
    let scope_room = generator.next().unwrap();
    let other_room = generator.next().unwrap();
    let scoped_message = generator.next().unwrap();
    let other_message = generator.next().unwrap();
    service
        .reserve(
            &collab_token(),
            reserve_message(&[file_c], scoped_message, scope_room, user.user_id, 1),
        )
        .await
        .expect("scoped message reserve");
    service
        .reserve(
            &collab_token(),
            reserve_message(&[file_c], other_message, other_room, user.user_id, 1),
        )
        .await
        .expect("other room message reserve");
    let scoped_avatar = ReserveRequest {
        ref_type: "room_avatar".into(),
        ref_id: scope_room,
        scope_id: Some(scope_room),
        ref_version: 1,
        actor_user_id: user.user_id,
        items: vec![ReserveItem {
            file_id: avatar,
            use_kind: "room_avatar".into(),
            use_basis: "owner".into(),
        }],
    };
    service
        .reserve(&collab_token(), scoped_avatar)
        .await
        .expect("scoped avatar reserve");
    let favorite_id = generator.next().unwrap();
    service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "sticker_favorite".into(),
                ref_id: favorite_id,
                scope_id: None,
                ref_version: 1,
                actor_user_id: user.user_id,
                items: vec![ReserveItem {
                    file_id: sticker,
                    use_kind: "favorite".into(),
                    use_basis: "owner".into(),
                }],
            },
        )
        .await
        .expect("favorite reserve");
    let scope_event = common::event_envelope(
        generator.next().unwrap(),
        "file.scope.released",
        scope_room,
        7,
        serde_json::json!({"scope_type": "room", "scope_id": scope_room}),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &scope_event,
            "events.files.file_reference.scope.released"
        )
        .await,
        EventOutcome::Ack
    );
    let scoped_remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE scope_id = $1 AND ref_type IN ('message','room_avatar')",
    )
    .bind(scope_room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        scoped_remaining, 0,
        "room scope release removes message+avatar refs"
    );
    let favorite_remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE file_id = $1 AND ref_type = 'sticker_favorite'",
    )
    .bind(sticker)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        favorite_remaining, 1,
        "scope release preserves sticker_favorite"
    );
    let other_room_refs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM file_references WHERE scope_id = $1")
            .bind(other_room)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(other_room_refs, 1, "scope release is limited to one room");

    // Poison events are rejected without DB side effects.
    let invalid_cases: Vec<(Vec<u8>, &str, &str)> = vec![
        (
            b"not-json".to_vec(),
            "events.files.file_reference.confirmed",
            "invalid_event_envelope",
        ),
        (
            serde_json::to_vec(&serde_json::json!({
                "event_id": generator.next().unwrap(),
                "event_type": "file.reference.confirmed",
                "schema_version": 1,
                "aggregate_id": message_id,
                "aggregate_version": 1,
                "occurred_at": Utc::now(),
                "trace_id": "t",
                "data": common::reference_data("message", message_id, Some(room_id), 1, &[file_a]),
            }))
            .unwrap(),
            "events.files.file_reference.confirmed",
            "unsupported_schema_version",
        ),
        (
            serde_json::to_vec(&serde_json::json!({
                "event_id": generator.next().unwrap(),
                "event_type": "file.unknown",
                "schema_version": 2,
                "aggregate_id": message_id,
                "aggregate_version": 1,
                "occurred_at": Utc::now(),
                "trace_id": "t",
                "data": {},
            }))
            .unwrap(),
            "events.files.file_reference.confirmed",
            "unsupported_event_type",
        ),
        (
            common::event_envelope(
                generator.next().unwrap(),
                "file.reference.confirmed",
                message_id,
                1,
                common::reference_data("message", message_id, Some(room_id), 1, &[file_a]),
            ),
            "events.files.file_reference.released",
            "subject_event_mismatch",
        ),
        (
            common::event_envelope(
                generator.next().unwrap(),
                "file.reference.confirmed",
                message_id,
                1,
                serde_json::json!({"ref_type":"message","ref_id":message_id,"ref_version":1,"file_ids":[file_a]}),
            ),
            "events.files.file_reference.confirmed",
            "missing_reference_scope",
        ),
        (
            common::event_envelope(
                generator.next().unwrap(),
                "file.reference.confirmed",
                message_id,
                1,
                serde_json::json!({"ref_type":"message","ref_id":message_id,"scope_id":room_id,"ref_version":1,"file_ids":[file_a],"content_type":"text/plain"}),
            ),
            "events.files.file_reference.confirmed",
            "invalid_reference_event_data",
        ),
        (
            common::event_envelope(
                generator.next().unwrap(),
                "file.reference.confirmed",
                message_id,
                9,
                common::reference_data("message", message_id, Some(room_id), 1, &[file_a]),
            ),
            "events.files.file_reference.confirmed",
            "reference_aggregate_mismatch",
        ),
        (
            common::event_envelope(
                generator.next().unwrap(),
                "file.scope.released",
                scope_room,
                7,
                serde_json::json!({"scope_type": "user", "scope_id": scope_room}),
            ),
            "events.files.file_reference.scope.released",
            "unsupported_scope_type",
        ),
    ];
    for (payload, subject, reason) in invalid_cases {
        assert_eq!(
            worker::apply_reference_event(&pool, &payload, subject).await,
            EventOutcome::Poison(reason),
            "poison reason mismatch"
        );
    }
    let our_message_ids: Vec<i64> =
        vec![message_id.get(), scoped_message.get(), other_message.get()];
    let our_message_refs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type = 'message' AND ref_id = ANY($1)",
    )
    .bind(&our_message_ids)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        our_message_refs, 1,
        "only the other room message ref remains"
    );

    cleanup_owner(&pool, &store, user.user_id).await;
    pool.close().await;
}

#[tokio::test]
async fn reconcile_store_paths_and_verify_failure_keep_reservations() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(8, 8);
    let file = common::upload_bytes(&service, &user, "message", "r.png", &png)
        .await
        .unwrap()
        .id;
    let message_a = generator.next().unwrap();
    let message_b = generator.next().unwrap();
    let room = generator.next().unwrap();
    service
        .reserve(
            &collab_token(),
            reserve_message(&[file], message_a, room, user.user_id, 1),
        )
        .await
        .expect("reserve a");
    service
        .reserve(
            &collab_token(),
            reserve_message(&[file], message_b, room, user.user_id, 1),
        )
        .await
        .expect("reserve b");

    let reservations = store::select_unconfirmed_for_reconcile(&pool, 0, 50)
        .await
        .expect("select unconfirmed");
    let a = reservations
        .iter()
        .find(|reference| reference.ref_id == message_a)
        .expect("reservation a selected")
        .clone();
    let b = reservations
        .iter()
        .find(|reference| reference.ref_id == message_b)
        .expect("reservation b selected")
        .clone();
    assert_eq!(a.file_id, file);
    assert_eq!(a.ref_version, 1);
    assert!(store::confirm_reconciled(&pool, &a).await.unwrap());
    assert!(!store::confirm_reconciled(&pool, &a).await.unwrap());
    let confirmed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type='message' AND ref_id=$1 \
         AND confirmed_at IS NOT NULL",
    )
    .bind(message_a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(confirmed, 1);
    // A confirmed reference is never released by the unconfirmed-reservation path.
    assert_eq!(store::release_unconfirmed(&pool, &a).await.unwrap(), 0);
    assert_eq!(store::release_unconfirmed(&pool, &b).await.unwrap(), 1);
    let b_gone: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type='message' AND ref_id=$1",
    )
    .bind(message_b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_gone, 0);

    // Verify-unavailable path: a fresh reservation must be kept.
    let message_c = generator.next().unwrap();
    service
        .reserve(
            &collab_token(),
            reserve_message(&[file], message_c, room, user.user_id, 1),
        )
        .await
        .expect("reserve c");
    let mut config = common::test_worker_config();
    config.reconcile_after = Duration::from_millis(0);
    config.reconcile_batch = 50;
    let unreachable = VerifyClient::new(
        "http://127.0.0.1:1",
        &"x".repeat(40),
        "http://127.0.0.1:1",
        &"y".repeat(40),
    )
    .unwrap();
    worker::reconcile_cycle(&pool, &config, &unreachable).await;
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type='message' AND ref_id=$1 \
         AND confirmed_at IS NULL",
    )
    .bind(message_c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, 1, "verify failure must keep the reservation");

    // Unconfirmed reserved files still protect the object from GC.
    assert!(!store::mark_deleting_if_eligible(
        &pool,
        file,
        Duration::from_millis(0),
        Duration::from_millis(0),
        Duration::from_millis(0),
    )
    .await
    .unwrap());

    cleanup_owner(&pool, &store, user.user_id).await;
    pool.close().await;
}

#[derive(Deserialize)]
struct VerifyFixture {
    room_id: SnowflakeId,
    owner_id: SnowflakeId,
    references: Vec<VerifyFixtureReference>,
}

#[derive(Deserialize)]
struct VerifyFixtureReference {
    message_id: SnowflakeId,
    file_id: SnowflakeId,
}

#[tokio::test]
#[ignore = "requires a real Files reservation fixture and its Collaboration authority"]
async fn reconcile_keeps_references_until_real_verify_recovers() {
    let fixture: VerifyFixture = serde_json::from_reader(
        std::fs::File::open(common::required_env("SYNCWAVE_TEST_FILES_VERIFY_FIXTURE"))
            .expect("open actual persisted attachment fixture"),
    )
    .expect("read attachment fixture");
    let windows = [1usize, 5, 10, 1, 5, 10, 1, 5, 10, 5];
    assert_eq!(fixture.references.len(), windows.iter().sum::<usize>());

    let options = PgConnectOptions::from_str(&common::required_env(
        "SYNCWAVE_TEST_FILES_VERIFY_POSTGRES_URL",
    ))
    .expect("parse dedicated Files test database URL");
    assert_eq!(options.get_host(), "127.0.0.1");
    assert_eq!(options.get_port(), 38132);
    assert_eq!(options.get_username(), "syncwave_files_runtime");
    assert!(options
        .get_database()
        .is_some_and(|database| database.starts_with("syncwave_files_verify_")));
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("connect to the dedicated migrated Files database");
    let initial: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM files), (SELECT count(*) FROM file_references)",
    )
    .fetch_one(&pool)
    .await
    .expect("inspect the dedicated Files database");
    assert_eq!(
        initial,
        (0, 0),
        "verification requires a fresh Files database"
    );

    let file_ids: BTreeSet<_> = fixture
        .references
        .iter()
        .map(|reference| reference.file_id.get())
        .collect();
    let source = common::test_pool().await;
    let metadata = sqlx::query_scalar::<_, sqlx::types::Json<serde_json::Value>>(
        "SELECT to_jsonb(f) FROM files f WHERE id = ANY($1) AND owner_id = $2",
    )
    .bind(file_ids.iter().copied().collect::<Vec<_>>())
    .bind(fixture.owner_id)
    .fetch_all(&source)
    .await
    .expect("read only test-owned Files metadata");
    assert_eq!(metadata.len(), file_ids.len());
    source.close().await;
    for row in metadata {
        sqlx::query("INSERT INTO files SELECT * FROM jsonb_populate_record(NULL::files, $1)")
            .bind(row)
            .execute(&pool)
            .await
            .expect("seed the dedicated Files database with the test attachments");
    }

    let mut config = common::test_worker_config();
    config.reconcile_after = Duration::ZERO;
    config.reconcile_batch = 2;
    let authority_url = common::required_env("SYNCWAVE_TEST_FILES_COLLABORATION_INTERNAL_URL");
    assert!(matches!(
        authority_url.as_str(),
        "http://127.0.0.1:38102" | "http://127.0.0.1:39296"
    ));
    let caller = common::required_env("SYNCWAVE_TEST_FILES_COLLABORATION_CALLER_TOKEN");
    let authority = VerifyClient::new(&authority_url, &caller, "http://127.0.0.1:1", &caller)
        .expect("real verify client");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("verify fault transport");
    let fault_url = format!("http://{}", listener.local_addr().unwrap());
    let interrupted = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&interrupted);
    let fault = tokio::spawn(async move {
        while let Ok((connection, _)) = listener.accept().await {
            observed.fetch_add(1, Ordering::Relaxed);
            drop(connection);
        }
    });
    let unavailable = VerifyClient::new(&fault_url, &caller, "http://127.0.0.1:1", &caller)
        .expect("verify client on interrupted transport");
    let service = common::test_service(pool.clone()).await;
    let generator = common::test_generator();
    let mut references = fixture.references.into_iter();
    let mut checked = 0;
    for (index, size) in windows.into_iter().enumerate() {
        for _ in 0..size {
            let active = references.next().unwrap();
            let orphan = generator.next().unwrap();
            for id in [active.message_id, orphan] {
                let reserved = service
                    .reserve(
                        &collab_token(),
                        reserve_message(
                            &[active.file_id],
                            id,
                            fixture.room_id,
                            fixture.owner_id,
                            1,
                        ),
                    )
                    .await
                    .expect("reserve a test-owned image reference");
                assert_eq!(reserved.len(), 1);
                assert!(!reserved[0].confirmed);
            }
            worker::reconcile_cycle(&pool, &config, &unavailable).await;
            let pending = store::select_unconfirmed_for_reconcile(&pool, 0, 3)
                .await
                .unwrap();
            assert_eq!(pending.len(), 2);
            assert!(pending.iter().any(|row| row.ref_id == active.message_id));
            assert!(pending.iter().any(|row| row.ref_id == orphan));

            worker::reconcile_cycle(&pool, &config, &authority).await;
            let outcome: Vec<(i64, bool)> = sqlx::query_as(
                "SELECT ref_id, confirmed_at IS NOT NULL FROM file_references WHERE ref_id IN ($1, $2)",
            )
            .bind(active.message_id)
            .bind(orphan)
            .fetch_all(&pool)
            .await
            .unwrap();
            assert_eq!(outcome, [(active.message_id.get(), true)]);
            checked += 1;
        }
        println!(
            "verify window={} pairs={} retained_and_reconciled={checked}",
            index + 1,
            size
        );
    }
    assert!(references.next().is_none());
    let interrupted = interrupted.load(Ordering::Relaxed);
    assert_eq!(interrupted, checked);
    assert!(interrupted + checked >= 100);
    println!("verify_interrupted={interrupted} verify_recovered={checked} confirmed={checked} released_orphans={checked}");
    fault.abort();
    pool.close().await;
}
