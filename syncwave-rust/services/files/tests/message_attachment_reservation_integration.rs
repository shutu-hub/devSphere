#![cfg(feature = "integration")]

mod common;

use syncwave_files::{
    error::ServiceError,
    service::{ReserveItem, ReserveRequest},
};
use syncwave_platform::id::SnowflakeId;

fn message_reserve(
    file_id: SnowflakeId,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    actor_user_id: SnowflakeId,
    use_kind: &str,
) -> ReserveRequest {
    ReserveRequest {
        ref_type: "message".to_string(),
        ref_id: message_id,
        scope_id: Some(room_id),
        ref_version: 1,
        actor_user_id,
        items: vec![ReserveItem {
            file_id,
            use_kind: use_kind.to_string(),
            use_basis: "owner".to_string(),
        }],
    }
}

#[tokio::test]
async fn message_voice_and_video_reservations_use_message_owner_files() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let owner = common::test_user();
    let other = common::test_user();
    let generator = common::test_generator();
    let token = common::required_env("SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN");
    let png = common::png_bytes(24, 24);

    let image = common::upload_bytes(&service, &owner, "message", "att.png", &png)
        .await
        .expect("image upload")
        .id;
    let voice = common::upload_bytes(
        &service,
        &owner,
        "message",
        "voice.ogg",
        b"OggS\x00\x02syncwave voice fixture",
    )
    .await
    .expect("voice upload")
    .id;
    let video = common::upload_bytes(
        &service,
        &owner,
        "message",
        "video.mp4",
        b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isomiso2",
    )
    .await
    .expect("video upload")
    .id;
    let file = common::upload_bytes(
        &service,
        &owner,
        "message",
        "notes.txt",
        b"syncwave file fixture",
    )
    .await
    .expect("file upload")
    .id;
    let wrong_purpose = common::upload_bytes(&service, &owner, "sticker", "sticker.png", &png)
        .await
        .expect("sticker upload")
        .id;

    let cases = [
        (image, "image"),
        (voice, "voice"),
        (video, "video"),
        (file, "file"),
    ];
    let mut messages = Vec::new();
    for (file_id, use_kind) in cases {
        let message_id = generator.next().unwrap();
        let room_id = generator.next().unwrap();
        service
            .reserve(
                &token,
                message_reserve(file_id, message_id, room_id, owner.user_id, use_kind),
            )
            .await
            .unwrap_or_else(|error| panic!("{use_kind} message reservation: {error:?}"));
        messages.push(message_id);
    }
    let reference_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references \
         WHERE ref_type = 'message' AND ref_id = ANY($1::bigint[]) AND confirmed_at IS NULL",
    )
    .bind(messages.iter().map(|id| id.get()).collect::<Vec<_>>())
    .fetch_one(&pool)
    .await
    .expect("count message references");
    assert_eq!(
        reference_count, 4,
        "one unconfirmed reference per attachment"
    );

    for use_kind in ["voice", "video"] {
        let message_id = generator.next().unwrap();
        let room_id = generator.next().unwrap();
        assert_eq!(
            service
                .reserve(
                    &token,
                    message_reserve(voice, message_id, room_id, other.user_id, use_kind),
                )
                .await
                .unwrap_err(),
            ServiceError::ReferenceForbidden,
            "{use_kind} must require the Files owner"
        );
    }
    let message_id = generator.next().unwrap();
    let room_id = generator.next().unwrap();
    assert_eq!(
        service
            .reserve(
                &token,
                message_reserve(wrong_purpose, message_id, room_id, owner.user_id, "voice",),
            )
            .await
            .unwrap_err(),
        ServiceError::ReferenceForbidden,
        "voice must come from a message-purpose Files row"
    );

    for file_id in [image, voice, video, file, wrong_purpose] {
        common::cleanup_file(&pool, &store, file_id).await;
    }
    pool.close().await;
}
