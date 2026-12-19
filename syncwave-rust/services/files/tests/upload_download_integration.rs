#![cfg(feature = "integration")]

mod common;

use bytes::Bytes;
use chrono::Utc;
use futures_util::stream;
use object_store::ObjectStore;
use sha2::{Digest, Sha256};
use syncwave_files::{
    error::ServiceError,
    objects,
    service::{BoxError, ReserveItem, ReserveRequest},
    store,
    worker::{self, EventOutcome},
};
use syncwave_platform::id::SnowflakeId;

fn collab_token() -> String {
    common::required_env("SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN")
}

async fn cleanup_owner(
    pool: &sqlx::PgPool,
    store: &std::sync::Arc<dyn ObjectStore>,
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

async fn upload_declared(
    service: &syncwave_files::service::FilesService,
    user: &syncwave_files::identity::AuthenticatedUser,
    purpose: &str,
    name: &str,
    declared: u64,
    items: Vec<Result<Bytes, BoxError>>,
) -> Result<store::FileView, ServiceError> {
    service
        .upload(
            user,
            purpose,
            name.to_string(),
            declared,
            stream::iter(items),
        )
        .await
}

#[tokio::test]
async fn image_upload_storage_reserve_confirm_and_grant_reads_are_real() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let other = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(400, 200);
    let view = common::upload_bytes(&service, &user, "message", "photo.png", &png)
        .await
        .expect("png upload succeeds");
    let file_id = view.id;
    assert_eq!(view.name, "photo.png");
    assert_eq!(view.content_type, "image/png");
    assert_eq!(view.size, png.len() as i64);
    assert_eq!((view.width, view.height), (Some(400), Some(200)));
    assert!(view.has_thumbnail);

    let row = store::get_file(&pool, file_id).await.unwrap().expect("row");
    assert_eq!(row.owner_id, user.user_id);
    assert_eq!(row.purpose, "message");
    assert_eq!(row.state, "ready");
    assert_eq!(row.content_type.as_deref(), Some("image/png"));
    assert_eq!(row.size, png.len() as i64);
    assert_eq!((row.width, row.height), (Some(400), Some(200)));
    assert!(row.has_thumbnail);
    assert!(row.bound_at.is_none());

    let original = objects::original_path(file_id);
    assert_eq!(
        objects::object_size(store.as_ref(), &original)
            .await
            .unwrap(),
        Some(png.len() as u64)
    );
    let stored = store
        .get(&original)
        .await
        .expect("get original")
        .bytes()
        .await
        .expect("bytes");
    let expected_hash = Sha256::digest(&png);
    let actual_hash = Sha256::digest(&stored);
    assert_eq!(hex::encode(expected_hash), hex::encode(actual_hash));
    let staging = objects::staging_path(file_id);
    assert_eq!(
        objects::object_size(store.as_ref(), &staging)
            .await
            .unwrap(),
        None
    );

    let thumbnail_path = objects::thumbnail_path(file_id);
    let thumbnail = store
        .get(&thumbnail_path)
        .await
        .expect("get thumbnail")
        .bytes()
        .await
        .expect("thumbnail bytes");
    assert!(thumbnail.starts_with(&[0x89, b'P', b'N', b'G']));
    let thumbnail_image = image::load_from_memory(&thumbnail).expect("thumbnail decodes");
    assert!(thumbnail_image.width().max(thumbnail_image.height()) <= 320);

    // Owner can preview while the file has no bound reference.
    service
        .single_view(&user, file_id, None)
        .await
        .expect("owner-unbound preview");
    let unbound_batch = service
        .metadata_batch(&user, &[(file_id, None)])
        .await
        .expect("unbound batch");
    assert_eq!(
        unbound_batch.len(),
        1,
        "owner can batch-read an unbound file"
    );
    assert_eq!(
        service.read_file(&other, file_id, None).await.unwrap_err(),
        ServiceError::FileNotFound
    );
    assert_eq!(
        service
            .single_view(&other, file_id, Some("not-a-grant"))
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );

    // Reserve a message reference, confirm it through a real event envelope.
    let message_id = generator.next().unwrap();
    let room_id = generator.next().unwrap();
    let reserve = ReserveRequest {
        ref_type: "message".into(),
        ref_id: message_id,
        scope_id: Some(room_id),
        ref_version: 1,
        actor_user_id: user.user_id,
        items: vec![ReserveItem {
            file_id,
            use_kind: "image".into(),
            use_basis: "owner".into(),
        }],
    };
    let reserved = service
        .reserve(&collab_token(), reserve.clone())
        .await
        .expect("reserve success");
    assert_eq!(reserved.len(), 1);
    assert_eq!(reserved[0].ref_version, 1);
    assert!(!reserved[0].confirmed);
    assert_eq!(reserved[0].scope_id, Some(room_id));
    // Same version is idempotent.
    assert_eq!(
        service.reserve(&collab_token(), reserve).await.unwrap(),
        reserved
    );
    let confirmed_at: Option<chrono::DateTime<Utc>> = sqlx::query_scalar(
        "SELECT confirmed_at FROM file_references WHERE file_id = $1 AND ref_type = 'message'",
    )
    .bind(file_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(confirmed_at.is_none(), "reserve must not confirm by itself");
    let bound_before: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("SELECT bound_at FROM files WHERE id = $1")
            .bind(file_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(bound_before.is_none());
    // Owner preview is still allowed while only reserved.
    service
        .single_view(&user, file_id, None)
        .await
        .expect("still unbound");

    let event_id = generator.next().unwrap();
    let data = common::reference_data("message", message_id, Some(room_id), 1, &[file_id]);
    let event = common::event_envelope(event_id, "file.reference.confirmed", message_id, 1, data);
    assert_eq!(
        worker::apply_reference_event(&pool, &event, "events.files.file_reference.confirmed").await,
        EventOutcome::Ack
    );
    let confirmed_at: Option<chrono::DateTime<Utc>> = sqlx::query_scalar(
        "SELECT confirmed_at FROM file_references WHERE file_id = $1 AND ref_type = 'message'",
    )
    .bind(file_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(confirmed_at.is_some());
    let bound: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("SELECT bound_at FROM files WHERE id = $1")
            .bind(file_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(bound.is_some());
    // Duplicate confirmation is a no-op ACK.
    assert_eq!(
        worker::apply_reference_event(&pool, &event, "events.files.file_reference.confirmed").await,
        EventOutcome::Ack
    );

    // Once bound, the uploader has no permanent exemption.
    assert_eq!(
        service.single_view(&user, file_id, None).await.unwrap_err(),
        ServiceError::FileNotFound
    );
    let now = Utc::now().timestamp();
    let grant = common::sign_grant_for(&user, file_id, "message", now, 30);
    service
        .single_view(&user, file_id, Some(&grant))
        .await
        .expect("valid message grant");
    let other_grant = common::sign_grant_for(&other, file_id, "message", now, 30);
    assert_eq!(
        service
            .single_view(&user, file_id, Some(&other_grant))
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    let expired = common::sign_grant_for(&user, file_id, "message", now - 60, 30);
    assert_eq!(
        service
            .single_view(&user, file_id, Some(&expired))
            .await
            .unwrap_err(),
        ServiceError::FileGrantExpired
    );
    let wrong_purpose = common::sign_grant_for(&user, file_id, "room_avatar", now, 30);
    assert_eq!(
        service
            .single_view(&user, file_id, Some(&wrong_purpose))
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    let missing_id = generator.next().unwrap();
    let views = service
        .metadata_batch(
            &user,
            &[
                (file_id, Some(grant.clone())),
                (missing_id, Some(grant.clone())),
                (file_id, None),
            ],
        )
        .await
        .expect("metadata batch");
    assert_eq!(views.len(), 1, "only allowed items are returned");
    assert_eq!(views[0].id, file_id);

    let (size, stream) = objects::get_stream(store.as_ref(), &original, None)
        .await
        .expect("stream original");
    assert_eq!(size, png.len() as u64);
    use futures_util::StreamExt;
    let mut stream = stream;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        bytes.extend_from_slice(&chunk.expect("stream chunk"));
    }
    assert_eq!(
        hex::encode(Sha256::digest(&bytes)),
        hex::encode(Sha256::digest(&png))
    );

    cleanup_owner(&pool, &store, user.user_id).await;
    cleanup_owner(&pool, &store, other.user_id).await;
    pool.close().await;
}

#[tokio::test]
async fn upload_failures_limits_and_sticker_avatar_purposes_are_enforced() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let other = common::test_user();
    let generator = common::test_generator();

    // Opaque generic message file.
    let opaque = b"plain attachment bytes";
    let view = common::upload_bytes(&service, &user, "message", "note.txt", opaque)
        .await
        .expect("opaque message upload");
    assert_eq!(view.content_type, "application/octet-stream");
    assert_eq!((view.width, view.height), (None, None));
    assert!(!view.has_thumbnail);
    let opaque_id = view.id;
    let opaque2 = common::upload_bytes(&service, &user, "message", "note2.txt", opaque)
        .await
        .expect("second opaque message upload");
    let opaque_id2 = opaque2.id;

    // Message use=file succeeds; use=image fails; a mixed batch fails atomically.
    let message_id = generator.next().unwrap();
    let room_id = generator.next().unwrap();
    let file_item = ReserveItem {
        file_id: opaque_id,
        use_kind: "file".into(),
        use_basis: "owner".into(),
    };
    let bad_image_item = ReserveItem {
        file_id: opaque_id,
        use_kind: "image".into(),
        use_basis: "owner".into(),
    };
    let bad_image_item2 = ReserveItem {
        file_id: opaque_id2,
        use_kind: "image".into(),
        use_basis: "owner".into(),
    };
    let image_reject = service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: message_id,
                scope_id: Some(room_id),
                ref_version: 1,
                actor_user_id: user.user_id,
                items: vec![bad_image_item.clone()],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(image_reject, ServiceError::ReferenceForbidden);
    let file_ok = service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: message_id,
                scope_id: Some(room_id),
                ref_version: 1,
                actor_user_id: user.user_id,
                items: vec![file_item.clone()],
            },
        )
        .await
        .expect("message use=file reserve");
    assert_eq!(file_ok.len(), 1);
    let second_message = generator.next().unwrap();
    let atomic = service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: second_message,
                scope_id: Some(room_id),
                ref_version: 1,
                actor_user_id: user.user_id,
                items: vec![file_item, bad_image_item2],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(atomic, ServiceError::ReferenceForbidden);
    let second_refs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type = 'message' AND ref_id = $1",
    )
    .bind(second_message)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        second_refs, 0,
        "failed reserve must not leave partial references"
    );

    // Wrong token / actor are rejected.
    assert_eq!(
        service
            .reserve(
                "user-access-token-like-value",
                ReserveRequest {
                    ref_type: "message".into(),
                    ref_id: second_message,
                    scope_id: Some(room_id),
                    ref_version: 1,
                    actor_user_id: user.user_id,
                    items: vec![ReserveItem {
                        file_id: opaque_id,
                        use_kind: "file".into(),
                        use_basis: "owner".into(),
                    }],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::Unauthorized
    );
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "message".into(),
                    ref_id: second_message,
                    scope_id: Some(room_id),
                    ref_version: 1,
                    actor_user_id: other.user_id,
                    items: vec![ReserveItem {
                        file_id: opaque_id,
                        use_kind: "file".into(),
                        use_basis: "owner".into(),
                    }],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden
    );

    // Active content is rejected under every purpose.
    for purpose in ["message", "sticker", "room_avatar"] {
        let result = common::upload_bytes(
            &service,
            &user,
            purpose,
            "evil.png",
            b"<!doctype html><html><body>x</body></html>",
        )
        .await;
        assert_eq!(result.unwrap_err(), ServiceError::UnsupportedMediaType);
    }
    // Opaque bytes are only allowed for message purpose.
    for purpose in ["sticker", "room_avatar"] {
        let result = common::upload_bytes(&service, &user, purpose, "x.bin", b"opaque").await;
        assert_eq!(result.unwrap_err(), ServiceError::UnsupportedMediaType);
    }
    // Corrupted image is rejected and never becomes ready.
    let png = common::png_bytes(64, 64);
    let result = common::upload_bytes(&service, &user, "message", "broken.png", &png[..30]).await;
    assert_eq!(result.unwrap_err(), ServiceError::ImageInvalid);
    let ready_broken: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM files WHERE owner_id = $1 AND name = 'broken.png' AND state = 'ready'",
    )
    .bind(user.user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ready_broken, 0);

    // Empty/oversize/mismatched declared lengths fail before any ready file.
    let empty = upload_declared(&service, &user, "message", "empty", 0, vec![]).await;
    assert_eq!(empty.unwrap_err(), ServiceError::FileEmpty);
    let too_large = upload_declared(
        &service,
        &user,
        "message",
        "big",
        25 * 1024 * 1024 + 1,
        vec![],
    )
    .await;
    assert_eq!(too_large.unwrap_err(), ServiceError::PayloadTooLarge);
    let too_large_small = upload_declared(
        &service,
        &user,
        "sticker",
        "big",
        5 * 1024 * 1024 + 1,
        vec![],
    )
    .await;
    assert_eq!(too_large_small.unwrap_err(), ServiceError::PayloadTooLarge);
    let short = upload_declared(
        &service,
        &user,
        "message",
        "short",
        10,
        vec![Ok(Bytes::from_static(b"abc"))],
    )
    .await;
    assert_eq!(short.unwrap_err(), ServiceError::InvalidRequest);
    let long = upload_declared(
        &service,
        &user,
        "message",
        "long",
        3,
        vec![Ok(Bytes::from_static(b"abcdef"))],
    )
    .await;
    assert_eq!(long.unwrap_err(), ServiceError::InvalidRequest);
    let cancelled = upload_declared(
        &service,
        &user,
        "message",
        "cancel",
        100,
        vec![
            Ok(Bytes::from_static(b"partial")),
            Err(Box::new(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "client disconnected",
            )) as BoxError),
        ],
    )
    .await;
    assert_eq!(cancelled.unwrap_err(), ServiceError::InvalidRequest);
    let ready_failed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM files WHERE owner_id = $1 AND name IN ('short','long','cancel') \
         AND state = 'ready'",
    )
    .bind(user.user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ready_failed, 0);

    // Sticker and room_avatar require safe bitmaps and their own purpose/use rules.
    let sticker = common::upload_bytes(&service, &user, "sticker", "s.png", &png)
        .await
        .expect("sticker upload");
    assert_eq!(sticker.content_type, "image/png");
    let avatar = common::upload_bytes(&service, &user, "room_avatar", "a.png", &png)
        .await
        .expect("avatar upload");
    assert_eq!(avatar.content_type, "image/png");
    let message_image = common::upload_bytes(&service, &user, "message", "m.png", &png)
        .await
        .expect("message image upload");
    assert_eq!(message_image.content_type, "image/png");

    let sticker_msg = generator.next().unwrap();
    let room = generator.next().unwrap();
    let reserved = service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: sticker_msg,
                scope_id: Some(room),
                ref_version: 1,
                actor_user_id: user.user_id,
                items: vec![ReserveItem {
                    file_id: sticker.id,
                    use_kind: "sticker".into(),
                    use_basis: "owner".into(),
                }],
            },
        )
        .await
        .expect("sticker message reserve");
    assert_eq!(reserved[0].ref_type, "message");
    // Sticker message use with favorite basis is accepted as a trusted contract
    // path for the future sticker owner (no favorite relation is created here).
    let favorite_asserted_msg = generator.next().unwrap();
    service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: favorite_asserted_msg,
                scope_id: Some(room),
                ref_version: 1,
                actor_user_id: other.user_id,
                items: vec![ReserveItem {
                    file_id: sticker.id,
                    use_kind: "sticker".into(),
                    use_basis: "favorite".into(),
                }],
            },
        )
        .await
        .expect("sticker favorite basis contract");
    // A message-purpose file cannot be reserved as a sticker message file.
    let bad_sticker_msg = generator.next().unwrap();
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "message".into(),
                    ref_id: bad_sticker_msg,
                    scope_id: Some(room),
                    ref_version: 1,
                    actor_user_id: user.user_id,
                    items: vec![ReserveItem {
                        file_id: message_image.id,
                        use_kind: "sticker".into(),
                        use_basis: "owner".into(),
                    }],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden
    );
    // room_avatar reference is single-item, scoped to the room, profile-versioned.
    let avatar_room = generator.next().unwrap();
    let avatar_ref = service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "room_avatar".into(),
                ref_id: avatar_room,
                scope_id: Some(avatar_room),
                ref_version: 2,
                actor_user_id: user.user_id,
                items: vec![ReserveItem {
                    file_id: avatar.id,
                    use_kind: "room_avatar".into(),
                    use_basis: "owner".into(),
                }],
            },
        )
        .await
        .expect("room_avatar reserve");
    assert_eq!(avatar_ref[0].ref_version, 2);
    assert_eq!(avatar_ref[0].scope_id, Some(avatar_room));
    // Using a room_avatar file as an image message file is forbidden.
    let bad_avatar_msg = generator.next().unwrap();
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "message".into(),
                    ref_id: bad_avatar_msg,
                    scope_id: Some(room),
                    ref_version: 1,
                    actor_user_id: user.user_id,
                    items: vec![ReserveItem {
                        file_id: avatar.id,
                        use_kind: "image".into(),
                        use_basis: "owner".into(),
                    }],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden
    );
    // sticker_favorite contract is ready (scope_id NULL, ref_id = user_id).
    let favorite_id = generator.next().unwrap();
    let favorite = service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "sticker_favorite".into(),
                ref_id: favorite_id,
                scope_id: None,
                ref_version: 3,
                actor_user_id: other.user_id,
                items: vec![ReserveItem {
                    file_id: sticker.id,
                    use_kind: "favorite".into(),
                    use_basis: "source_visible".into(),
                }],
            },
        )
        .await
        .expect("sticker_favorite contract");
    assert_eq!(favorite[0].scope_id, None);
    let favorite_scope: Option<i64> = sqlx::query_scalar(
        "SELECT scope_id FROM file_references WHERE file_id = $1 AND ref_type = 'sticker_favorite'",
    )
    .bind(sticker.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(favorite_scope.is_none());

    cleanup_owner(&pool, &store, user.user_id).await;
    cleanup_owner(&pool, &store, other.user_id).await;
    pool.close().await;
}
