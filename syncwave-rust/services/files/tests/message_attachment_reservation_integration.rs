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
    let voice_view = common::upload_bytes(&service, &owner, "message", "voice.wav", &wav(250))
        .await
        .expect("voice upload");
    assert_eq!(voice_view.content_type, "audio/wav");
    assert_eq!(voice_view.duration_ms, Some(250));
    let voice = voice_view.id;
    let video_view = common::upload_bytes(&service, &owner, "message", "video.mp4", &mp4(1_500))
        .await
        .expect("video upload");
    assert_eq!(video_view.content_type, "video/mp4");
    assert_eq!(video_view.duration_ms, Some(1_500));
    let video = video_view.id;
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
    let invalid_voice = common::upload_bytes(
        &service,
        &owner,
        "message",
        "broken.ogg",
        b"OggS\x00\x02syncwave voice fixture",
    )
    .await
    .expect("broken voice upload")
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
    for (file_id, use_kind) in [(video, "voice"), (voice, "video"), (invalid_voice, "voice")] {
        let message_id = generator.next().unwrap();
        let room_id = generator.next().unwrap();
        assert_eq!(
            service
                .reserve(
                    &token,
                    message_reserve(file_id, message_id, room_id, owner.user_id, use_kind),
                )
                .await
                .unwrap_err(),
            ServiceError::ReferenceForbidden,
            "{use_kind} must reject a mismatched/invalid media file"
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

    for file_id in [image, voice, video, file, wrong_purpose, invalid_voice] {
        common::cleanup_file(&pool, &store, file_id).await;
    }
    pool.close().await;
}

fn wav(duration_ms: u32) -> Vec<u8> {
    let byte_rate = 16_000u32;
    let data_len = byte_rate * duration_ms / 1_000;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&16_000u32.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.extend(std::iter::repeat_n(0u8, data_len as usize));
    bytes
}

fn mp4(duration_ms: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&24u32.to_be_bytes());
    bytes.extend_from_slice(b"ftyp");
    bytes.extend_from_slice(b"isom");
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(b"isom");
    bytes.extend_from_slice(b"iso2");
    let mut mvhd = vec![0u8; 100];
    mvhd[12..16].copy_from_slice(&1_000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&duration_ms.to_be_bytes());
    let mut moov = Vec::new();
    moov.extend_from_slice(&(8u32 + 8 + mvhd.len() as u32).to_be_bytes());
    moov.extend_from_slice(b"moov");
    moov.extend_from_slice(&(8u32 + mvhd.len() as u32).to_be_bytes());
    moov.extend_from_slice(b"mvhd");
    moov.extend_from_slice(&mvhd);
    bytes.extend_from_slice(&moov);
    bytes
}
