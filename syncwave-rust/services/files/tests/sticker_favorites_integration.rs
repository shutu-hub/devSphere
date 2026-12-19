#![cfg(feature = "integration")]

mod common;

use chrono::Utc;
use object_store::ObjectStore;
use std::sync::Arc;
use std::time::Duration;
use syncwave_files::{
    error::ServiceError,
    service::{ReserveItem, ReserveRequest},
    store::{self, ReferenceRow},
    worker::{self, EventOutcome, VerifyClient},
};
use syncwave_platform::id::SnowflakeId;

fn collab_token() -> String {
    common::required_env("SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN")
}

fn favorite_request(
    file_id: SnowflakeId,
    user_id: SnowflakeId,
    version: i64,
    actor: SnowflakeId,
    basis: &str,
) -> ReserveRequest {
    ReserveRequest {
        ref_type: "sticker_favorite".into(),
        ref_id: user_id,
        scope_id: None,
        ref_version: version,
        actor_user_id: actor,
        items: vec![ReserveItem {
            file_id,
            use_kind: "favorite".into(),
            use_basis: basis.into(),
        }],
    }
}

fn message_request(
    file_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    actor: SnowflakeId,
    use_kind: &str,
    basis: &str,
    version: i64,
) -> ReserveRequest {
    ReserveRequest {
        ref_type: "message".into(),
        ref_id: message_id,
        scope_id: Some(room_id),
        ref_version: version,
        actor_user_id: actor,
        items: vec![ReserveItem {
            file_id,
            use_kind: use_kind.into(),
            use_basis: basis.into(),
        }],
    }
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

fn zero_grace_config() -> syncwave_files::config::WorkerConfig {
    let mut config = common::test_worker_config();
    config.upload_grace = Duration::from_millis(0);
    config.unbound_grace = Duration::from_millis(0);
    config.released_grace = Duration::from_millis(0);
    config.gc_batch = 100;
    config
}

#[tokio::test]
async fn reserve_sticker_favorite_basis_matrix_versions_and_atomicity() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let owner = common::test_user();
    let other = common::test_user();
    let favorite_user = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(16, 16);
    let sticker_safe = common::upload_bytes(&service, &owner, "sticker", "s.png", &png)
        .await
        .unwrap()
        .id;
    let message_safe = common::upload_bytes(&service, &owner, "message", "m.png", &png)
        .await
        .unwrap()
        .id;
    let message_opaque = common::upload_bytes(&service, &owner, "message", "o.bin", b"opaque")
        .await
        .unwrap()
        .id;
    let avatar_safe = common::upload_bytes(&service, &owner, "room_avatar", "a.png", &png)
        .await
        .unwrap()
        .id;

    let message_owner = generator.next().unwrap();
    let message_favorite = generator.next().unwrap();
    let message_message_safe = generator.next().unwrap();
    let room = generator.next().unwrap();

    // Owner-basis sticker message requires owner + purpose=sticker + safe bitmap.
    service
        .reserve(
            &collab_token(),
            message_request(
                sticker_safe,
                message_owner,
                room,
                owner.user_id,
                "sticker",
                "owner",
                1,
            ),
        )
        .await
        .expect("owner sticker message reserve");
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                message_request(
                    message_safe,
                    message_message_safe,
                    room,
                    owner.user_id,
                    "sticker",
                    "owner",
                    1,
                ),
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden,
        "owner sticker message needs purpose=sticker"
    );
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                message_request(
                    message_opaque,
                    message_message_safe,
                    room,
                    owner.user_id,
                    "sticker",
                    "owner",
                    1,
                ),
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden,
        "sticker message needs a safe bitmap"
    );

    // Trusted favorite assertion for sticker messages: no owner, ready+bitmap.
    service
        .reserve(
            &collab_token(),
            message_request(
                sticker_safe,
                message_favorite,
                room,
                other.user_id,
                "sticker",
                "favorite",
                1,
            ),
        )
        .await
        .expect("favorite sticker message reserve without owner");
    service
        .reserve(
            &collab_token(),
            ReserveRequest {
                ref_type: "message".into(),
                ref_id: generator.next().unwrap(),
                scope_id: Some(room),
                ref_version: 1,
                actor_user_id: other.user_id,
                items: vec![ReserveItem {
                    file_id: message_safe,
                    use_kind: "sticker".into(),
                    use_basis: "favorite".into(),
                }],
            },
        )
        .await
        .expect("trusted favorite assertion checks only ready+safe bitmap");
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                message_request(
                    message_opaque,
                    generator.next().unwrap(),
                    room,
                    other.user_id,
                    "sticker",
                    "favorite",
                    1,
                ),
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden,
        "favorite assertion still requires safe bitmap"
    );

    // image/file message references remain upload-owner only.
    service
        .reserve(
            &collab_token(),
            message_request(
                message_safe,
                generator.next().unwrap(),
                room,
                owner.user_id,
                "image",
                "owner",
                1,
            ),
        )
        .await
        .expect("owner image reserve");
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                message_request(
                    message_safe,
                    generator.next().unwrap(),
                    room,
                    other.user_id,
                    "image",
                    "owner",
                    1,
                ),
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden
    );
    // Invalid basis combinations are rejected as invalid requests.
    for (use_kind, basis) in [
        ("image", "favorite"),
        ("file", "favorite"),
        ("sticker", "source_visible"),
        ("sticker", "bogus"),
    ] {
        assert_eq!(
            service
                .reserve(
                    &collab_token(),
                    message_request(
                        message_safe,
                        generator.next().unwrap(),
                        room,
                        owner.user_id,
                        use_kind,
                        basis,
                        1,
                    ),
                )
                .await
                .unwrap_err(),
            ServiceError::InvalidRequest,
            "invalid message basis {use_kind}/{basis}"
        );
    }

    // sticker_favorite owner basis: owner + purpose=sticker + safe bitmap.
    let favorite_owner_ref = generator.next().unwrap();
    let reserved_owner = service
        .reserve(
            &collab_token(),
            favorite_request(sticker_safe, favorite_owner_ref, 1, owner.user_id, "owner"),
        )
        .await
        .expect("owner favorite reserve");
    assert_eq!(reserved_owner[0].scope_id, None);
    for (file_id, actor, label) in [
        (sticker_safe, other.user_id, "non-owner"),
        (message_safe, owner.user_id, "purpose message"),
        (message_opaque, owner.user_id, "opaque"),
        (avatar_safe, owner.user_id, "purpose room_avatar"),
    ] {
        assert_eq!(
            service
                .reserve(
                    &collab_token(),
                    favorite_request(file_id, generator.next().unwrap(), 1, actor, "owner",),
                )
                .await
                .unwrap_err(),
            ServiceError::ReferenceForbidden,
            "favorite owner basis rejects {label}"
        );
    }

    // sticker_favorite source_visible: trusted assertion checks ready+safe
    // bitmap only (no owner/purpose check).
    let source_user = generator.next().unwrap();
    service
        .reserve(
            &collab_token(),
            favorite_request(
                sticker_safe,
                source_user,
                3,
                other.user_id,
                "source_visible",
            ),
        )
        .await
        .expect("source_visible favorite reserve");
    service
        .reserve(
            &collab_token(),
            favorite_request(
                message_safe,
                generator.next().unwrap(),
                4,
                other.user_id,
                "source_visible",
            ),
        )
        .await
        .expect("trusted source_visible assertion checks only ready+safe bitmap");
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                favorite_request(
                    message_opaque,
                    generator.next().unwrap(),
                    1,
                    other.user_id,
                    "source_visible"
                ),
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden
    );

    // Invalid favorite shapes / bases.
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "sticker_favorite".into(),
                    ref_id: generator.next().unwrap(),
                    scope_id: Some(room),
                    ref_version: 1,
                    actor_user_id: owner.user_id,
                    items: vec![ReserveItem {
                        file_id: sticker_safe,
                        use_kind: "favorite".into(),
                        use_basis: "owner".into(),
                    }],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::InvalidRequest,
        "favorite must have NULL scope"
    );
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "sticker_favorite".into(),
                    ref_id: generator.next().unwrap(),
                    scope_id: None,
                    ref_version: 1,
                    actor_user_id: owner.user_id,
                    items: vec![ReserveItem {
                        file_id: sticker_safe,
                        use_kind: "favorite".into(),
                        use_basis: "favorite".into(),
                    }],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::InvalidRequest
    );
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "sticker_favorite".into(),
                    ref_id: generator.next().unwrap(),
                    scope_id: None,
                    ref_version: 1,
                    actor_user_id: owner.user_id,
                    items: vec![
                        ReserveItem {
                            file_id: sticker_safe,
                            use_kind: "favorite".into(),
                            use_basis: "owner".into(),
                        },
                        ReserveItem {
                            file_id: message_safe,
                            use_kind: "favorite".into(),
                            use_basis: "owner".into(),
                        },
                    ],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::InvalidRequest
    );
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "sticker_favorite".into(),
                    ref_id: generator.next().unwrap(),
                    scope_id: None,
                    ref_version: 1,
                    actor_user_id: owner.user_id,
                    items: vec![ReserveItem {
                        file_id: sticker_safe,
                        use_kind: "sticker".into(),
                        use_basis: "owner".into(),
                    }],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::InvalidRequest
    );

    // Message with an invalid item fails atomically (no partial reference).
    let atomic_message = generator.next().unwrap();
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "message".into(),
                    ref_id: atomic_message,
                    scope_id: Some(room),
                    ref_version: 1,
                    actor_user_id: other.user_id,
                    items: vec![
                        ReserveItem {
                            file_id: sticker_safe,
                            use_kind: "sticker".into(),
                            use_basis: "favorite".into(),
                        },
                        ReserveItem {
                            file_id: message_opaque,
                            use_kind: "sticker".into(),
                            use_basis: "favorite".into(),
                        },
                    ],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden
    );
    let atomic_refs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type = 'message' AND ref_id = $1",
    )
    .bind(atomic_message)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(atomic_refs, 0);
    let atomic_shape = generator.next().unwrap();
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                ReserveRequest {
                    ref_type: "message".into(),
                    ref_id: atomic_shape,
                    scope_id: Some(room),
                    ref_version: 1,
                    actor_user_id: owner.user_id,
                    items: vec![
                        ReserveItem {
                            file_id: message_safe,
                            use_kind: "image".into(),
                            use_basis: "owner".into(),
                        },
                        ReserveItem {
                            file_id: sticker_safe,
                            use_kind: "image".into(),
                            use_basis: "favorite".into(),
                        },
                    ],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::InvalidRequest
    );
    let shape_refs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type = 'message' AND ref_id = $1",
    )
    .bind(atomic_shape)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(shape_refs, 0);

    // Favorite reference versioning: idempotent same version, lower conflict,
    // higher reset, stale confirm no-op, duplicate confirm ack.
    let target_user = generator.next().unwrap();
    let base = favorite_request(sticker_safe, target_user, 10, owner.user_id, "owner");
    let reserved = service
        .reserve(&collab_token(), base.clone())
        .await
        .expect("favorite v10");
    assert_eq!(reserved[0].ref_version, 10);
    assert!(!reserved[0].confirmed);
    assert_eq!(
        service
            .reserve(&collab_token(), base.clone())
            .await
            .unwrap(),
        reserved
    );
    assert_eq!(
        service
            .reserve(
                &collab_token(),
                favorite_request(sticker_safe, target_user, 9, owner.user_id, "owner"),
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceVersionConflict
    );
    service
        .reserve(
            &collab_token(),
            favorite_request(sticker_safe, target_user, 11, owner.user_id, "owner"),
        )
        .await
        .expect("favorite v11 reset");
    let (version, confirmed): (i64, bool) = sqlx::query_as(
        "SELECT ref_version, confirmed_at IS NOT NULL FROM file_references \
         WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2",
    )
    .bind(sticker_safe)
    .bind(target_user)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((version, confirmed), (11, false));
    let confirm_v11 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        target_user,
        11,
        common::reference_data("sticker_favorite", target_user, None, 11, &[sticker_safe]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm_v11, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    let confirmed_now: bool = sqlx::query_scalar(
        "SELECT confirmed_at IS NOT NULL FROM file_references \
         WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2",
    )
    .bind(sticker_safe)
    .bind(target_user)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(confirmed_now);
    let same_v11 = service
        .reserve(
            &collab_token(),
            favorite_request(sticker_safe, target_user, 11, owner.user_id, "owner"),
        )
        .await
        .unwrap();
    assert!(same_v11[0].confirmed);
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm_v11, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    let v12 = service
        .reserve(
            &collab_token(),
            favorite_request(sticker_safe, target_user, 12, owner.user_id, "owner"),
        )
        .await
        .unwrap();
    assert!(!v12[0].confirmed);
    let stale_confirm_v11 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        target_user,
        11,
        common::reference_data("sticker_favorite", target_user, None, 11, &[sticker_safe]),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &stale_confirm_v11,
            "events.files.file_reference.confirmed"
        )
        .await,
        EventOutcome::Ack
    );
    let v12_confirmed: bool = sqlx::query_scalar(
        "SELECT confirmed_at IS NOT NULL FROM file_references \
         WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2",
    )
    .bind(sticker_safe)
    .bind(target_user)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        !v12_confirmed,
        "stale confirm must not confirm the higher version"
    );

    cleanup_owner(&pool, &store, owner.user_id).await;
    cleanup_owner(&pool, &store, other.user_id).await;
    cleanup_owner(&pool, &store, favorite_user.user_id).await;
    pool.close().await;
}

#[tokio::test]
async fn favorite_ref_events_grant_true_path_gc_and_scope_release_are_supported() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let owner = common::test_user();
    let fan = common::test_user();
    let outsider = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(20, 20);
    let sticker = common::upload_bytes(&service, &owner, "sticker", "sticker.png", &png)
        .await
        .unwrap()
        .id;
    let opaque = common::upload_bytes(&service, &owner, "message", "note.bin", b"opaque")
        .await
        .unwrap()
        .id;

    service
        .reserve(
            &collab_token(),
            favorite_request(sticker, fan.user_id, 1, fan.user_id, "source_visible"),
        )
        .await
        .expect("favorite reserve");

    // Real purpose=sticker_favorite grant path (Files-side HMAC contract).
    let now = Utc::now().timestamp();
    let grant = common::sign_grant_for(&fan, sticker, "sticker_favorite", now, 30);
    service
        .read_file(&fan, sticker, Some(&grant))
        .await
        .expect("sticker_favorite grant reads a safe bitmap");
    let favorite_metadata = service
        .metadata_batch(&fan, &[(sticker, Some(grant.clone()))])
        .await
        .expect("favorite metadata batch");
    assert_eq!(favorite_metadata.len(), 1);
    assert_eq!(favorite_metadata[0].id, sticker);
    assert!(service
        .metadata_batch(&outsider, &[(sticker, Some(grant.clone()))])
        .await
        .expect("wrong-user metadata omission")
        .is_empty());
    assert_eq!(
        service.single_view(&fan, sticker, None).await.unwrap_err(),
        ServiceError::FileNotFound
    );
    assert_eq!(
        service
            .read_file(&outsider, sticker, Some(&grant))
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    let expired = common::sign_grant_for(&fan, sticker, "sticker_favorite", now - 60, 30);
    assert_eq!(
        service
            .read_file(&fan, sticker, Some(&expired))
            .await
            .unwrap_err(),
        ServiceError::FileGrantExpired
    );
    let opaque_grant = common::sign_grant_for(&fan, opaque, "sticker_favorite", now, 30);
    assert_eq!(
        service
            .read_file(&fan, opaque, Some(&opaque_grant))
            .await
            .unwrap_err(),
        ServiceError::FileNotFound,
        "sticker_favorite grant requires a safe bitmap"
    );

    // Confirm favorite version 1 through the real generic event path.
    let confirm_v1 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        fan.user_id,
        1,
        common::reference_data("sticker_favorite", fan.user_id, None, 1, &[sticker]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm_v1, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    let (confirmed, bound): (bool, bool) = sqlx::query_as(
        "SELECT r.confirmed_at IS NOT NULL, f.bound_at IS NOT NULL \
         FROM file_references r JOIN files f ON f.id = r.file_id \
         WHERE r.file_id = $1 AND r.ref_type = 'sticker_favorite' AND r.ref_id = $2",
    )
    .bind(sticker)
    .bind(fan.user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(confirmed && bound);
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm_v1, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    assert_eq!(
        service
            .single_view(&owner, sticker, None)
            .await
            .unwrap_err(),
        ServiceError::FileNotFound,
        "bound file: even the upload owner needs a grant"
    );

    // Scope release must not delete favorite references.
    let scope = generator.next().unwrap();
    let scope_event = common::event_envelope(
        generator.next().unwrap(),
        "file.scope.released",
        scope,
        7,
        serde_json::json!({"scope_type": "room", "scope_id": scope}),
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
    let still_favorite: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE file_id = $1 AND ref_type = 'sticker_favorite'",
    )
    .bind(sticker)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_favorite, 1);

    // Higher version resets; stale release cannot delete it; later confirm and
    // strict-higher release work; scope_id on a favorite event is poison.
    service
        .reserve(
            &collab_token(),
            favorite_request(sticker, fan.user_id, 2, fan.user_id, "source_visible"),
        )
        .await
        .expect("favorite v2");
    let release_v2 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        fan.user_id,
        2,
        common::reference_data("sticker_favorite", fan.user_id, None, 2, &[sticker]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &release_v2, "events.files.file_reference.released")
            .await,
        EventOutcome::Ack
    );
    let exists_v2: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE file_id = $1 AND ref_type = 'sticker_favorite' \
         AND ref_version = 2",
    )
    .bind(sticker)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(exists_v2, 1, "release requires a strictly higher version");
    let confirm_v2 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        fan.user_id,
        2,
        common::reference_data("sticker_favorite", fan.user_id, None, 2, &[sticker]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm_v2, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    let release_v3 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        fan.user_id,
        3,
        common::reference_data("sticker_favorite", fan.user_id, None, 3, &[sticker]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &release_v3, "events.files.file_reference.released")
            .await,
        EventOutcome::Ack
    );
    let gone: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE file_id = $1 AND ref_type = 'sticker_favorite'",
    )
    .bind(sticker)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(gone, 0);
    let scoped_poison = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        fan.user_id,
        4,
        common::reference_data("sticker_favorite", fan.user_id, Some(scope), 4, &[sticker]),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &scoped_poison,
            "events.files.file_reference.confirmed"
        )
        .await,
        EventOutcome::Poison("unexpected_reference_scope")
    );

    // GC protects a file with an active favorite reference, then reclaims it
    // after release with zero released grace.
    service
        .reserve(
            &collab_token(),
            favorite_request(sticker, fan.user_id, 4, fan.user_id, "source_visible"),
        )
        .await
        .expect("favorite v4");
    let confirm_v4 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        fan.user_id,
        4,
        common::reference_data("sticker_favorite", fan.user_id, None, 4, &[sticker]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm_v4, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    let config = zero_grace_config();
    let report = worker::gc_cycle(&pool, &store, &config).await;
    let _ = report;
    let row = store::get_file(&pool, sticker)
        .await
        .unwrap()
        .expect("favorite protects file");
    assert_eq!(row.state, "ready");
    assert!(syncwave_files::objects::object_size(
        store.as_ref(),
        &syncwave_files::objects::original_path(sticker)
    )
    .await
    .unwrap()
    .is_some());
    let release_v5 = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        fan.user_id,
        5,
        common::reference_data("sticker_favorite", fan.user_id, None, 5, &[sticker]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &release_v5, "events.files.file_reference.released")
            .await,
        EventOutcome::Ack
    );
    worker::gc_cycle(&pool, &store, &config).await;
    assert!(store::get_file(&pool, sticker).await.unwrap().is_none());
    assert_eq!(
        syncwave_files::objects::object_size(
            store.as_ref(),
            &syncwave_files::objects::original_path(sticker)
        )
        .await
        .unwrap(),
        None
    );

    // Message and favorite references are independent: releasing the favorite
    // leaves the message reference protecting the file.
    let sticker2 = common::upload_bytes(&service, &owner, "sticker", "sticker2.png", &png)
        .await
        .unwrap()
        .id;
    let message_id = generator.next().unwrap();
    let room = generator.next().unwrap();
    service
        .reserve(
            &collab_token(),
            message_request(
                sticker2,
                message_id,
                room,
                owner.user_id,
                "sticker",
                "owner",
                1,
            ),
        )
        .await
        .expect("message ref");
    service
        .reserve(
            &collab_token(),
            favorite_request(sticker2, fan.user_id, 1, fan.user_id, "source_visible"),
        )
        .await
        .expect("favorite ref");
    let message_confirm = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        message_id,
        1,
        common::reference_data("message", message_id, Some(room), 1, &[sticker2]),
    );
    let favorite_confirm = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        fan.user_id,
        1,
        common::reference_data("sticker_favorite", fan.user_id, None, 1, &[sticker2]),
    );
    for (event, subject) in [
        (&message_confirm, "events.files.file_reference.confirmed"),
        (&favorite_confirm, "events.files.file_reference.confirmed"),
    ] {
        assert_eq!(
            worker::apply_reference_event(&pool, event, subject).await,
            EventOutcome::Ack
        );
    }
    let favorite_release = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        fan.user_id,
        2,
        common::reference_data("sticker_favorite", fan.user_id, None, 2, &[sticker2]),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &favorite_release,
            "events.files.file_reference.released"
        )
        .await,
        EventOutcome::Ack
    );
    worker::gc_cycle(&pool, &store, &config).await;
    assert_eq!(
        store::get_file(&pool, sticker2)
            .await
            .unwrap()
            .expect("message ref still protects")
            .state,
        "ready"
    );
    let message_release = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        message_id,
        2,
        common::reference_data("message", message_id, Some(room), 2, &[sticker2]),
    );
    assert_eq!(
        worker::apply_reference_event(
            &pool,
            &message_release,
            "events.files.file_reference.released"
        )
        .await,
        EventOutcome::Ack
    );
    worker::gc_cycle(&pool, &store, &config).await;
    assert!(store::get_file(&pool, sticker2).await.unwrap().is_none());

    cleanup_owner(&pool, &store, owner.user_id).await;
    cleanup_owner(&pool, &store, fan.user_id).await;
    cleanup_owner(&pool, &store, outsider.user_id).await;
    pool.close().await;
}

#[tokio::test]
async fn reconcile_selection_supports_favorite_and_verify_failure_keeps_reservation() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let png = common::png_bytes(12, 12);
    let file = common::upload_bytes(&service, &user, "sticker", "reconcile.png", &png)
        .await
        .unwrap()
        .id;
    service
        .reserve(
            &collab_token(),
            favorite_request(file, user.user_id, 1, user.user_id, "source_visible"),
        )
        .await
        .expect("favorite reserve");

    let pending = store::select_unconfirmed_for_reconcile(&pool, 0, 50)
        .await
        .expect("select unconfirmed");
    let favorite = pending
        .iter()
        .find(|reference| {
            reference.ref_type == "sticker_favorite" && reference.ref_id == user.user_id
        })
        .expect("sticker_favorite reservation is selectable for reconciliation")
        .clone();
    assert_eq!(favorite.file_id, file);
    assert_eq!(favorite.scope_id, None);
    assert_eq!(favorite.ref_version, 1);
    assert!(store::confirm_reconciled(&pool, &favorite).await.unwrap());
    assert!(!store::confirm_reconciled(&pool, &favorite).await.unwrap());

    // Version guards: a stale verification snapshot cannot confirm/release a
    // newer reservation.
    service
        .reserve(
            &collab_token(),
            favorite_request(file, user.user_id, 2, user.user_id, "source_visible"),
        )
        .await
        .expect("favorite v2");
    let current = store::select_unconfirmed_for_reconcile(&pool, 0, 50)
        .await
        .unwrap()
        .into_iter()
        .find(|reference| {
            reference.ref_type == "sticker_favorite" && reference.ref_id == user.user_id
        })
        .expect("favorite v2");
    assert_eq!(current.ref_version, 2);
    let stale = ReferenceRow {
        ref_version: 1,
        confirmed_at: None,
        ..current.clone()
    };
    assert!(!store::confirm_reconciled(&pool, &stale).await.unwrap());
    assert_eq!(store::release_unconfirmed(&pool, &stale).await.unwrap(), 0);
    let still_v2: (i64, bool) = sqlx::query_as(
        "SELECT ref_version, confirmed_at IS NOT NULL FROM file_references \
         WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2",
    )
    .bind(file)
    .bind(user.user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_v2, (2, false));
    assert_eq!(
        store::release_unconfirmed(&pool, &current).await.unwrap(),
        1
    );

    // Verify failure/timeout must keep a favorite reservation (no fake confirm
    // or release).
    service
        .reserve(
            &collab_token(),
            favorite_request(file, user.user_id, 3, user.user_id, "source_visible"),
        )
        .await
        .expect("favorite v3");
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
    let kept: (i64, bool) = sqlx::query_as(
        "SELECT ref_version, confirmed_at IS NOT NULL FROM file_references \
         WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2",
    )
    .bind(file)
    .bind(user.user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, (3, false), "verify failure keeps the reservation");

    cleanup_owner(&pool, &store, user.user_id).await;
    pool.close().await;
}
