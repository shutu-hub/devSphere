#![cfg(feature = "integration")]

mod common;

use object_store::{path::Path as ObjectPath, ObjectStore};
use std::sync::Arc;
use std::time::Duration;
use syncwave_files::{
    config::{S3Settings, WorkerConfig},
    error::ServiceError,
    objects,
    service::{ReserveItem, ReserveRequest},
    store,
    worker::{self, EventOutcome},
};
use syncwave_platform::id::SnowflakeId;

fn collab_token() -> String {
    common::required_env("SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN")
}

fn zero_grace_config() -> WorkerConfig {
    let mut config = common::test_worker_config();
    config.upload_grace = Duration::from_millis(0);
    config.unbound_grace = Duration::from_millis(0);
    config.released_grace = Duration::from_millis(0);
    config.gc_batch = 100;
    config
}

async fn cleanup_owner(pool: &sqlx::PgPool, store: &Arc<dyn ObjectStore>, owner: SnowflakeId) {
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
async fn gc_keeps_referenced_files_and_reclaims_unbound_uploading_and_released_files() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(16, 16);
    let config = zero_grace_config();

    // Still-referenced file.
    let referenced = common::upload_bytes(&service, &user, "message", "ref.png", &png)
        .await
        .unwrap()
        .id;
    let message_id = generator.next().unwrap();
    let room_id = generator.next().unwrap();
    service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: message_id,
                scope_id: Some(room_id),
                ref_version: 1,
                actor_user_id: user.user_id,
                items: vec![ReserveItem {
                    file_id: referenced,
                    use_kind: "image".into(),
                    use_basis: "owner".into(),
                }],
            },
        )
        .await
        .expect("reserve");
    let confirm = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        message_id,
        1,
        common::reference_data("message", message_id, Some(room_id), 1, &[referenced]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );

    // Unbound ready file.
    let unbound = common::upload_bytes(&service, &user, "message", "unbound.png", &png)
        .await
        .unwrap()
        .id;

    // Stale uploading row with its staging object.
    let uploading = generator.next().unwrap();
    sqlx::query(
        "INSERT INTO files (id, owner_id, purpose, state, name, updated_at) \
         VALUES ($1, $2, 'message', 'uploading', 'old', now() - interval '2 hours')",
    )
    .bind(uploading)
    .bind(user.user_id)
    .execute(&pool)
    .await
    .unwrap();
    objects::put_bytes(
        store.as_ref(),
        &objects::staging_path(uploading),
        b"partial".to_vec(),
    )
    .await
    .expect("staging object");

    // Ready file whose object is missing: GC treats missing object as deleted.
    let missing_object = common::upload_bytes(&service, &user, "message", "missing.png", &png)
        .await
        .unwrap()
        .id;
    objects::delete_object(store.as_ref(), &objects::original_path(missing_object))
        .await
        .expect("delete original to simulate missing object");

    let report = worker::gc_cycle(&pool, &store, &config).await;
    assert!(
        report.examined >= 3,
        "unbound, uploading and missing-object candidates"
    );
    assert!(
        report.deleted >= 3,
        "unbound, uploading and missing-object files reclaimed"
    );

    // Referenced file is protected even with zero grace and after reserve+confirm.
    let referenced_row = store::get_file(&pool, referenced)
        .await
        .unwrap()
        .expect("referenced row");
    assert_eq!(referenced_row.state, "ready");
    assert!(
        objects::object_size(store.as_ref(), &objects::original_path(referenced))
            .await
            .unwrap()
            .is_some()
    );
    let ref_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM file_references WHERE file_id = $1")
            .bind(referenced)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(ref_count, 1);

    // Unbound ready file and stale uploading row are gone with their objects.
    assert!(store::get_file(&pool, unbound).await.unwrap().is_none());
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::original_path(unbound))
            .await
            .unwrap(),
        None
    );
    assert!(store::get_file(&pool, uploading).await.unwrap().is_none());
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::staging_path(uploading))
            .await
            .unwrap(),
        None
    );
    assert!(store::get_file(&pool, missing_object)
        .await
        .unwrap()
        .is_none());

    // Release the reference; the file becomes reclaimable after the release grace.
    let release = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        message_id,
        2,
        common::reference_data("message", message_id, Some(room_id), 2, &[referenced]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &release, "events.files.file_reference.released")
            .await,
        EventOutcome::Ack
    );
    let report = worker::gc_cycle(&pool, &store, &config).await;
    assert!(report.deleted >= 1);
    assert!(store::get_file(&pool, referenced).await.unwrap().is_none());
    assert_eq!(
        service
            .single_view(&user, referenced, None)
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::original_path(referenced))
            .await
            .unwrap(),
        None
    );

    // A ready file whose object was deleted is a read anomaly, never fake bytes.
    let broken = common::upload_bytes(&service, &user, "message", "broken.png", &png)
        .await
        .unwrap()
        .id;
    objects::delete_object(store.as_ref(), &objects::original_path(broken))
        .await
        .expect("delete broken original");
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::original_path(broken))
            .await
            .unwrap(),
        None
    );
    assert!(
        objects::get_stream(store.as_ref(), &objects::original_path(broken), None)
            .await
            .is_err()
    );
    // DB still has the ready row and logs the anomaly on read in the HTTP layer.
    assert_eq!(
        store::get_file(&pool, broken).await.unwrap().unwrap().state,
        "ready"
    );

    cleanup_owner(&pool, &store, user.user_id).await;
    pool.close().await;
}

#[tokio::test]
async fn gc_object_delete_failure_keeps_deleting_and_retries_then_succeeds() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let png = common::png_bytes(8, 8);
    let config = zero_grace_config();
    let file = common::upload_bytes(&service, &user, "message", "fail.png", &png)
        .await
        .unwrap()
        .id;
    // A store using the dev bucket with test-bucket credentials: real MinIO
    // permission failure on deletion, not a mock.
    let mut bad_s3 = common::test_s3();
    bad_s3.bucket = "syncwave-files".to_string();
    let bad_store = objects::build_store(&bad_s3).expect("bad store builds");
    let report = worker::gc_cycle(&pool, &bad_store, &config).await;
    assert_eq!(report.deleted, 0);
    let row = store::get_file(&pool, file)
        .await
        .unwrap()
        .expect("row stays");
    assert_eq!(row.state, "deleting", "object failure keeps deleting state");
    assert!(
        objects::object_size(store.as_ref(), &objects::original_path(file))
            .await
            .unwrap()
            .is_some()
    );
    // Retry with the correct store completes object delete then row delete.
    let report = worker::gc_cycle(&pool, &store, &config).await;
    assert!(report.deleted >= 1);
    assert!(store::get_file(&pool, file).await.unwrap().is_none());
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::original_path(file))
            .await
            .unwrap(),
        None
    );

    cleanup_owner(&pool, &store, user.user_id).await;
    pool.close().await;
}

#[tokio::test]
async fn gc_races_with_reserve_like_reference_insertion_without_losing_the_reference() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(8, 8);
    let config = zero_grace_config();
    let file = common::upload_bytes(&service, &user, "message", "race.png", &png)
        .await
        .unwrap()
        .id;
    let message_id = generator.next().unwrap();
    let room_id = generator.next().unwrap();

    // Hold the file row lock while GC's candidate selection runs, then commit a
    // reference while GC is waiting for the row lock.
    let mut tx = pool.begin().await.unwrap();
    let locked = store::lock_file(&mut tx, file)
        .await
        .unwrap()
        .expect("file row locked");
    assert_eq!(locked.id, file);
    let pool2 = pool.clone();
    let store2 = store.clone();
    let config2 = config.clone();
    let gc = tokio::spawn(async move { worker::gc_cycle(&pool2, &store2, &config2).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    store::insert_reference(&mut tx, file, "message", message_id, Some(room_id), 1)
        .await
        .expect("insert reference under lock");
    tx.commit().await.expect("commit reference");
    let report = gc.await.expect("gc task");
    assert!(report.marked <= 1);
    let row = store::get_file(&pool, file)
        .await
        .unwrap()
        .expect("file still exists");
    assert_eq!(
        row.state, "ready",
        "GC must not delete a file that gained a reference"
    );
    let refs: i64 = sqlx::query_scalar("SELECT count(*) FROM file_references WHERE file_id = $1")
        .bind(file)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(refs, 1);
    assert!(
        objects::object_size(store.as_ref(), &objects::original_path(file))
            .await
            .unwrap()
            .is_some()
    );

    cleanup_owner(&pool, &store, user.user_id).await;
    pool.close().await;
}

#[tokio::test]
async fn orphan_objects_in_owned_prefixes_are_reclaimed_but_unknown_prefixes_are_not() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let config = zero_grace_config();
    let generator = common::test_generator();
    let orphan_staging = generator.next().unwrap();
    let orphan_original = generator.next().unwrap();
    let orphan_thumbnail = generator.next().unwrap();
    for path in [
        objects::staging_path(orphan_staging),
        objects::original_path(orphan_original),
        objects::thumbnail_path(orphan_thumbnail),
    ] {
        objects::put_bytes(store.as_ref(), &path, b"orphan".to_vec())
            .await
            .expect("orphan object");
    }
    let unknown = ObjectPath::from(format!("unmanaged/{orphan_staging}"));
    objects::put_bytes(store.as_ref(), &unknown, b"unmanaged".to_vec())
        .await
        .expect("unmanaged object");

    let report = worker::gc_cycle(&pool, &store, &config).await;
    assert!(report.orphan_deleted >= 3);
    for path in [
        objects::staging_path(orphan_staging),
        objects::original_path(orphan_original),
        objects::thumbnail_path(orphan_thumbnail),
    ] {
        assert_eq!(
            objects::object_size(store.as_ref(), &path).await.unwrap(),
            None,
            "owned orphan prefix object removed"
        );
    }
    assert_eq!(
        objects::object_size(store.as_ref(), &unknown)
            .await
            .unwrap(),
        Some(9),
        "unknown prefix must not be swept"
    );
    let _ = objects::delete_object(store.as_ref(), &unknown).await;
    let _ = S3Settings {
        endpoint: String::new(),
        region: String::new(),
        bucket: String::new(),
        access_key: String::new(),
        secret_key: String::new(),
        force_path_style: true,
    };
    pool.close().await;
}
