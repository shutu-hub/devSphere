#![cfg(feature = "integration")]

mod common;

use reqwest::{
    header::{CONTENT_TYPE, ETAG},
    Client, StatusCode,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use syncwave_files::{
    error::ServiceError,
    identity::AuthenticatedUser,
    objects,
    s3::{CompletePart, S3Client},
    service::{
        AccessUrlRequest, FilesService, FormCompleteRequest, MultipartCompleteRequest,
        MultipartPartInput, MultipartSignRequest, ObjectInitiateRequest, PartSizeRequest,
    },
    store::{self, FileView},
};
use syncwave_platform::id::SnowflakeId;

fn object_request(
    purpose: &str,
    name: &str,
    size: usize,
    content_type: Option<&str>,
    key: &str,
) -> ObjectInitiateRequest {
    ObjectInitiateRequest {
        purpose: purpose.to_string(),
        name: name.to_string(),
        size: size as u64,
        content_type: content_type.map(str::to_string),
        idempotency_key: key.to_string(),
    }
}

fn binary_bytes(size: usize) -> Vec<u8> {
    (0..size)
        .map(|index| ((index.wrapping_mul(37) + 11) % 251) as u8)
        .collect()
}

fn http() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("test HTTP client")
}

async fn cleanup_owner(
    pool: &sqlx::PgPool,
    store: &std::sync::Arc<dyn object_store::ObjectStore>,
    owner: SnowflakeId,
) {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM files WHERE owner_id = $1 \
         UNION SELECT file_id FROM file_upload_sessions WHERE owner_id = $1",
    )
    .bind(owner)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for raw in ids {
        if let Ok(id) = SnowflakeId::from_raw(raw) {
            common::cleanup_file(pool, store, id).await;
        }
    }
    let _ = sqlx::query("DELETE FROM file_upload_sessions WHERE owner_id = $1")
        .bind(owner)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM files WHERE owner_id = $1")
        .bind(owner)
        .execute(pool)
        .await;
}

fn assert_same_file(left: &FileView, right: &FileView) {
    assert_eq!(left.id, right.id);
    assert_eq!(left.name, right.name);
    assert_eq!(left.content_type, right.content_type);
    assert_eq!(left.size, right.size);
    assert_eq!(left.width, right.width);
    assert_eq!(left.height, right.height);
    assert_eq!(left.duration_ms, right.duration_ms);
    assert_eq!(left.has_thumbnail, right.has_thumbnail);
}

fn etag(response: &reqwest::Response) -> String {
    response
        .headers()
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .expect("part ETag")
        .to_string()
}

async fn post_form(
    client: &Client,
    url: &str,
    fields: &BTreeMap<String, String>,
    bytes: &[u8],
    filename: &str,
) -> reqwest::Response {
    let boundary = "----syncwave-object-upload-boundary";
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n")
                .as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    client
        .post(url)
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .expect("real MinIO form upload")
}

async fn completed_form_image(
    service: &FilesService,
    client: &Client,
    user: &AuthenticatedUser,
    png: &[u8],
    key: &str,
) -> FileView {
    let initiated = service
        .object_form_initiate(
            user,
            object_request("message", "access.png", png.len(), Some("image/png"), key),
        )
        .await
        .expect("form initiate");
    let response = post_form(client, &initiated.url, &initiated.fields, png, "access.png").await;
    assert!(
        matches!(
            response.status(),
            StatusCode::NO_CONTENT | StatusCode::CREATED | StatusCode::OK
        ),
        "form upload status {}",
        response.status()
    );
    service
        .object_form_complete(
            user,
            FormCompleteRequest {
                upload_id: initiated.upload_id,
            },
        )
        .await
        .expect("form complete")
}

#[tokio::test]
async fn part_limits_and_part_size_follow_the_final_contract() {
    let pool = common::test_pool().await;
    let service = common::test_service(pool).await;
    let message = service.object_part_limit("message").expect("message limit");
    assert_eq!(message.purpose, "message");
    assert_eq!(message.max_file_bytes, 25 * 1024 * 1024);
    assert_eq!(message.min_part_size, 5 * 1024 * 1024);
    assert_eq!(message.max_part_size, 25 * 1024 * 1024);
    assert_eq!(message.max_parts, 5);

    let moment = service.object_part_limit("moment").expect("moment limit");
    assert_eq!(moment.max_file_bytes, 25 * 1024 * 1024);
    assert_eq!(moment.max_parts, 5);
    let sticker = service.object_part_limit("sticker").expect("sticker limit");
    assert_eq!(sticker.max_file_bytes, 5 * 1024 * 1024);
    assert_eq!(sticker.max_parts, 1);
    let room_avatar = service
        .object_part_limit("room_avatar")
        .expect("room avatar limit");
    assert_eq!(room_avatar.max_parts, 1);
    assert_eq!(
        service.object_part_limit("audio").unwrap_err(),
        ServiceError::InvalidPurpose
    );

    let six_mib = service
        .object_part_size(&PartSizeRequest {
            purpose: "message".to_string(),
            size: 6 * 1024 * 1024,
        })
        .expect("six MiB plan");
    assert_eq!(six_mib.part_size, 5 * 1024 * 1024);
    assert_eq!(six_mib.part_count, 2);
    assert_eq!(six_mib.max_file_bytes, 25 * 1024 * 1024);
    let full = service
        .object_part_size(&PartSizeRequest {
            purpose: "message".to_string(),
            size: 25 * 1024 * 1024,
        })
        .expect("full plan");
    assert_eq!(full.part_count, 5);
    let tiny = service
        .object_part_size(&PartSizeRequest {
            purpose: "moment".to_string(),
            size: 1,
        })
        .expect("tiny plan");
    assert_eq!(tiny.part_size, 5 * 1024 * 1024);
    assert_eq!(tiny.part_count, 1);
    let small = service
        .object_part_size(&PartSizeRequest {
            purpose: "sticker".to_string(),
            size: 5 * 1024 * 1024,
        })
        .expect("small purpose plan");
    assert_eq!(small.part_count, 1);
    assert_eq!(
        service
            .object_part_size(&PartSizeRequest {
                purpose: "sticker".to_string(),
                size: 5 * 1024 * 1024 + 1,
            })
            .unwrap_err(),
        ServiceError::PayloadTooLarge
    );
    assert_eq!(
        service
            .object_part_size(&PartSizeRequest {
                purpose: "message".to_string(),
                size: 0,
            })
            .unwrap_err(),
        ServiceError::FileEmpty
    );
    assert_eq!(
        service
            .object_part_size(&PartSizeRequest {
                purpose: "audio".to_string(),
                size: 1,
            })
            .unwrap_err(),
        ServiceError::InvalidPurpose
    );
}

#[tokio::test]
async fn multipart_image_upload_is_idempotent_and_survives_service_restart() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let png = common::png_bytes(400, 200);
    let request = object_request(
        "message",
        "photo.png",
        png.len(),
        Some("image/png"),
        "mp-image-1",
    );
    let first = service
        .object_multipart_initiate(&user, request.clone())
        .await
        .expect("multipart initiate");
    assert_eq!(first.mode, "multipart");
    assert_eq!(first.state, "open");
    assert_eq!(first.part_size, 5 * 1024 * 1024);
    assert_eq!(first.part_count, 1);
    assert!(first.expires_at > chrono::Utc::now() + chrono::Duration::hours(23));

    let retry = service
        .object_multipart_initiate(&user, request.clone())
        .await
        .expect("idempotent initiate retry");
    assert_eq!(retry.upload_id, first.upload_id);
    assert_eq!(retry.file_id, first.file_id);
    let mut changed_name = request.clone();
    changed_name.name = "other.png".to_string();
    assert_eq!(
        service
            .object_multipart_initiate(&user, changed_name)
            .await
            .unwrap_err(),
        ServiceError::UploadIdempotencyConflict
    );
    assert_eq!(
        service
            .object_form_initiate(&user, request.clone())
            .await
            .unwrap_err(),
        ServiceError::UploadIdempotencyConflict
    );
    let sessions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM file_upload_sessions WHERE owner_id = $1")
            .bind(user.user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let files: i64 = sqlx::query_scalar("SELECT count(*) FROM files WHERE owner_id = $1")
        .bind(user.user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((sessions, files), (1, 1));

    let sign = service
        .object_multipart_sign(
            &user,
            MultipartSignRequest {
                upload_id: first.upload_id,
                part_numbers: vec![1],
            },
        )
        .await
        .expect("sign part");
    assert_eq!(sign.parts.len(), 1);
    assert_eq!(sign.parts[0].method, "PUT");
    assert!(sign.parts[0].headers.is_empty());
    assert!(sign.parts[0].url.contains("partNumber=1"));
    let part = http()
        .put(&sign.parts[0].url)
        .body(png.clone())
        .send()
        .await;
    let part = part.expect("real presigned part PUT");
    assert!(
        part.status().is_success(),
        "part PUT status {}",
        part.status()
    );
    let etag = etag(&part);

    // A fresh service and object-store client share only PostgreSQL/MinIO
    // state with the first instance, which is the process-restart boundary.
    let restarted = common::test_service(pool.clone()).await;
    let state = restarted
        .object_upload_state(&user, first.upload_id)
        .await
        .expect("state after restart");
    assert_eq!(state.state, "open");
    assert_eq!(state.part_count, Some(1));
    let complete_request = MultipartCompleteRequest {
        upload_id: first.upload_id,
        parts: vec![MultipartPartInput {
            part_number: 1,
            etag: etag.clone(),
        }],
    };
    let completed = restarted
        .object_multipart_complete(&user, complete_request.clone())
        .await
        .expect("complete after restart");
    assert_eq!(completed.id, first.file_id);
    assert_eq!(completed.name, "photo.png");
    assert_eq!(completed.content_type, "image/png");
    assert_eq!(completed.size, png.len() as i64);
    assert_eq!((completed.width, completed.height), (Some(400), Some(200)));
    assert!(completed.has_thumbnail);

    let repeated = service
        .object_multipart_complete(&user, complete_request)
        .await
        .expect("repeated complete is idempotent");
    assert_same_file(&repeated, &completed);
    let completed_retry = service
        .object_multipart_initiate(&user, request)
        .await
        .expect("multipart initiate retry reports the completed session");
    assert_eq!(completed_retry.upload_id, first.upload_id);
    assert_eq!(completed_retry.file_id, first.file_id);
    assert_eq!(completed_retry.state, "completed");
    assert_eq!(
        service
            .object_abort_upload(&user, first.upload_id)
            .await
            .unwrap_err(),
        ServiceError::UploadStateConflict
    );
    let row = store::get_file(&pool, first.file_id)
        .await
        .unwrap()
        .expect("file row");
    assert_eq!(row.state, "ready");
    let session = store::get_upload_session(&pool, first.upload_id)
        .await
        .unwrap()
        .expect("session row");
    assert_eq!(session.state, "completed");
    let stored = store
        .get(&objects::original_path(first.file_id))
        .await
        .expect("original object")
        .bytes()
        .await
        .expect("original bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&stored)),
        hex::encode(Sha256::digest(&png))
    );
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::staging_path(first.file_id))
            .await
            .unwrap(),
        None
    );
    assert!(
        objects::object_size(store.as_ref(), &objects::thumbnail_path(first.file_id))
            .await
            .unwrap()
            .is_some()
    );
    cleanup_owner(&pool, &store, user.user_id).await;
}

#[tokio::test]
async fn multipart_minio_completion_before_db_finalization_recovers_on_retry() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let bytes = binary_bytes(4096);
    let initiated = service
        .object_multipart_initiate(
            &user,
            object_request("message", "recover.bin", bytes.len(), None, "mp-recover-1"),
        )
        .await
        .expect("multipart initiate");
    let signed = service
        .object_multipart_sign(
            &user,
            MultipartSignRequest {
                upload_id: initiated.upload_id,
                part_numbers: vec![1],
            },
        )
        .await
        .expect("sign recover part");
    let response = http()
        .put(&signed.parts[0].url)
        .body(bytes.clone())
        .send()
        .await
        .expect("part upload");
    assert!(response.status().is_success());
    let part_etag = etag(&response);
    let session = store::get_upload_session(&pool, initiated.upload_id)
        .await
        .unwrap()
        .expect("session");
    let s3 = S3Client::new(&common::test_s3()).expect("S3 client");
    s3.complete_multipart(
        &objects::staging_key(initiated.file_id),
        session
            .storage_upload_id
            .as_deref()
            .expect("MinIO upload id"),
        &[CompletePart {
            part_number: 1,
            etag: part_etag.clone(),
        }],
    )
    .await
    .expect("MinIO multipart completes before Files finalizes");
    let row = store::get_file(&pool, initiated.file_id)
        .await
        .unwrap()
        .expect("uploading row");
    assert_eq!(row.state, "uploading");
    assert_eq!(
        store::get_upload_session(&pool, initiated.upload_id)
            .await
            .unwrap()
            .expect("open session")
            .state,
        "open"
    );

    let restarted = common::test_service(pool.clone()).await;
    let completed = restarted
        .object_multipart_complete(
            &user,
            MultipartCompleteRequest {
                upload_id: initiated.upload_id,
                parts: vec![MultipartPartInput {
                    part_number: 1,
                    etag: part_etag,
                }],
            },
        )
        .await
        .expect("retry completes interrupted finalization");
    assert_eq!(completed.id, initiated.file_id);
    assert_eq!(completed.size, bytes.len() as i64);
    assert_eq!(completed.content_type, "application/octet-stream");
    let row = store::get_file(&pool, initiated.file_id)
        .await
        .unwrap()
        .expect("ready row");
    assert_eq!(row.state, "ready");
    assert_eq!(
        store::get_upload_session(&pool, initiated.upload_id)
            .await
            .unwrap()
            .expect("completed session")
            .state,
        "completed"
    );
    let stored = store
        .get(&objects::original_path(completed.id))
        .await
        .expect("original")
        .bytes()
        .await
        .expect("bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&stored)),
        hex::encode(Sha256::digest(&bytes))
    );
    cleanup_owner(&pool, &store, user.user_id).await;
}

#[tokio::test]
async fn multipart_failures_leave_upload_open_until_valid_parts_complete() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let part_size = 5 * 1024 * 1024usize;
    let size = 6 * 1024 * 1024 + 123;
    let bytes = binary_bytes(size);
    let request = object_request(
        "message",
        "video.bin",
        size,
        Some("application/octet-stream"),
        "mp-binary-1",
    );
    let initiated = service
        .object_multipart_initiate(&user, request)
        .await
        .expect("multipart initiate");
    assert_eq!(initiated.part_size, part_size as u64);
    assert_eq!(initiated.part_count, 2);
    let signed = service
        .object_multipart_sign(
            &user,
            MultipartSignRequest {
                upload_id: initiated.upload_id,
                part_numbers: vec![1, 2],
            },
        )
        .await
        .expect("sign both parts");
    assert_eq!(signed.parts.len(), 2);
    assert_eq!(signed.parts[0].part_number, 1);
    assert_eq!(signed.parts[1].part_number, 2);
    let client = http();
    let short_part = &bytes[..1024 * 1024];
    let uploaded = client
        .put(&signed.parts[0].url)
        .body(short_part.to_vec())
        .send()
        .await
        .expect("short part upload");
    assert!(uploaded.status().is_success());
    let short_etag = etag(&uploaded);

    let two_parts = |first_etag: &str, second_etag: &str| MultipartCompleteRequest {
        upload_id: initiated.upload_id,
        parts: vec![
            MultipartPartInput {
                part_number: 1,
                etag: first_etag.to_string(),
            },
            MultipartPartInput {
                part_number: 2,
                etag: second_etag.to_string(),
            },
        ],
    };
    // Request covers every part, but MinIO has only part 1.
    assert_eq!(
        service
            .object_multipart_complete(&user, two_parts(&short_etag, "deadbeef"))
            .await
            .unwrap_err(),
        ServiceError::UploadIncomplete
    );

    let second = &bytes[part_size..];
    let uploaded = client
        .put(&signed.parts[1].url)
        .body(second.to_vec())
        .send()
        .await
        .expect("part two upload");
    assert!(uploaded.status().is_success());
    let second_etag = etag(&uploaded);
    assert_eq!(
        service
            .object_multipart_complete(&user, two_parts(&short_etag, &second_etag))
            .await
            .unwrap_err(),
        ServiceError::UploadPartConflict,
        "part 1 is shorter than the declared part size"
    );
    // Request-level missing, duplicate and out-of-range parts.
    let missing = MultipartCompleteRequest {
        upload_id: initiated.upload_id,
        parts: vec![MultipartPartInput {
            part_number: 1,
            etag: short_etag.clone(),
        }],
    };
    assert_eq!(
        service
            .object_multipart_complete(&user, missing)
            .await
            .unwrap_err(),
        ServiceError::UploadIncomplete
    );
    let duplicate = MultipartCompleteRequest {
        upload_id: initiated.upload_id,
        parts: vec![
            MultipartPartInput {
                part_number: 1,
                etag: short_etag.clone(),
            },
            MultipartPartInput {
                part_number: 1,
                etag: short_etag.clone(),
            },
        ],
    };
    assert_eq!(
        service
            .object_multipart_complete(&user, duplicate)
            .await
            .unwrap_err(),
        ServiceError::UploadPartConflict
    );
    let out_of_range = MultipartCompleteRequest {
        upload_id: initiated.upload_id,
        parts: vec![
            MultipartPartInput {
                part_number: 1,
                etag: short_etag.clone(),
            },
            MultipartPartInput {
                part_number: 3,
                etag: second_etag.clone(),
            },
        ],
    };
    assert_eq!(
        service
            .object_multipart_complete(&user, out_of_range)
            .await
            .unwrap_err(),
        ServiceError::UploadPartConflict
    );
    let row = store::get_file(&pool, initiated.file_id)
        .await
        .unwrap()
        .expect("file row");
    assert_eq!(row.state, "uploading");
    let session = store::get_upload_session(&pool, initiated.upload_id)
        .await
        .unwrap()
        .expect("session row");
    assert_eq!(session.state, "open");

    let uploaded = client
        .put(&signed.parts[0].url)
        .body(bytes[..part_size].to_vec())
        .send()
        .await
        .expect("correct part one upload");
    assert!(uploaded.status().is_success());
    let first_etag = etag(&uploaded);
    assert_eq!(
        service
            .object_multipart_complete(&user, two_parts(&"0".repeat(32), &second_etag))
            .await
            .unwrap_err(),
        ServiceError::UploadPartConflict,
        "server-side ETag must match the listed MinIO part"
    );
    let completed = service
        .object_multipart_complete(&user, two_parts(&first_etag, &second_etag))
        .await
        .expect("valid complete");
    assert_eq!(completed.id, initiated.file_id);
    assert_eq!(completed.content_type, "application/octet-stream");
    assert_eq!(completed.size, size as i64);
    assert_eq!((completed.width, completed.height), (None, None));
    assert!(!completed.has_thumbnail);
    let stored = store
        .get(&objects::original_path(completed.id))
        .await
        .expect("original")
        .bytes()
        .await
        .expect("bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&stored)),
        hex::encode(Sha256::digest(&bytes))
    );
    let repeated = service
        .object_multipart_complete(&user, two_parts(&first_etag, &second_etag))
        .await
        .expect("repeat complete");
    assert_same_file(&repeated, &completed);
    let row = store::get_file(&pool, initiated.file_id)
        .await
        .unwrap()
        .expect("file row");
    assert_eq!(row.state, "ready");
    cleanup_owner(&pool, &store, user.user_id).await;
}

#[tokio::test]
async fn form_upload_uses_real_minio_policy_and_rejects_wrong_sizes() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let png = common::png_bytes(320, 240);
    let request = object_request(
        "message",
        "form.png",
        png.len(),
        Some("image/png"),
        "form-image-1",
    );
    let initiated = service
        .object_form_initiate(&user, request.clone())
        .await
        .expect("form initiate");
    assert_eq!(initiated.method, "POST");
    assert_eq!(initiated.state, "open");
    let endpoint = common::required_env("SYNCWAVE_TEST_FILES_S3_ENDPOINT");
    let bucket = common::required_env("SYNCWAVE_TEST_FILES_S3_BUCKET");
    assert_eq!(initiated.url, format!("{endpoint}/{bucket}"));
    assert_eq!(
        initiated.fields.get("key"),
        Some(&format!("staging/{}", initiated.file_id))
    );
    assert!(initiated.fields.contains_key("policy"));
    assert!(initiated.fields.contains_key("x-amz-signature"));
    let secret = common::required_env("SYNCWAVE_TEST_FILES_S3_SECRET_KEY");
    assert!(initiated
        .fields
        .values()
        .all(|value| !value.contains(&secret)));

    let retry = service
        .object_form_initiate(&user, request.clone())
        .await
        .expect("idempotent form retry");
    assert_eq!(retry.upload_id, initiated.upload_id);
    assert_eq!(retry.file_id, initiated.file_id);
    let mut changed = request.clone();
    changed.size = png.len() as u64 + 1;
    assert_eq!(
        service
            .object_form_initiate(&user, changed)
            .await
            .unwrap_err(),
        ServiceError::UploadIdempotencyConflict
    );
    assert_eq!(
        service
            .object_multipart_initiate(&user, request.clone())
            .await
            .unwrap_err(),
        ServiceError::UploadIdempotencyConflict
    );
    assert_eq!(
        service
            .object_form_complete(
                &user,
                FormCompleteRequest {
                    upload_id: initiated.upload_id,
                },
            )
            .await
            .unwrap_err(),
        ServiceError::UploadIncomplete
    );

    let client = http();
    let wrong = post_form(
        &client,
        &initiated.url,
        &initiated.fields,
        &binary_bytes(png.len() + 1),
        "wrong.png",
    )
    .await;
    assert!(
        !wrong.status().is_success(),
        "MinIO must reject a real upload outside the bounded size policy, got {}",
        wrong.status()
    );
    assert_eq!(
        service
            .object_form_complete(
                &user,
                FormCompleteRequest {
                    upload_id: initiated.upload_id,
                },
            )
            .await
            .unwrap_err(),
        ServiceError::UploadIncomplete
    );
    let uploaded = post_form(&client, &initiated.url, &initiated.fields, &png, "form.png").await;
    assert!(
        matches!(
            uploaded.status(),
            StatusCode::NO_CONTENT | StatusCode::CREATED | StatusCode::OK
        ),
        "form upload status {}",
        uploaded.status()
    );
    let completed = service
        .object_form_complete(
            &user,
            FormCompleteRequest {
                upload_id: initiated.upload_id,
            },
        )
        .await
        .expect("form complete");
    assert_eq!(completed.id, initiated.file_id);
    assert_eq!(completed.name, "form.png");
    assert_eq!(completed.content_type, "image/png");
    assert_eq!(completed.size, png.len() as i64);
    assert_eq!((completed.width, completed.height), (Some(320), Some(240)));
    assert!(completed.has_thumbnail);
    let repeated = service
        .object_form_complete(
            &user,
            FormCompleteRequest {
                upload_id: initiated.upload_id,
            },
        )
        .await
        .expect("repeat form complete");
    assert_same_file(&repeated, &completed);
    assert_eq!(
        service
            .object_form_initiate(&user, request)
            .await
            .unwrap_err(),
        ServiceError::UploadStateConflict
    );
    let stored = store
        .get(&objects::original_path(completed.id))
        .await
        .expect("original")
        .bytes()
        .await
        .expect("bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&stored)),
        hex::encode(Sha256::digest(&png))
    );
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::staging_path(completed.id))
            .await
            .unwrap(),
        None
    );
    let session = store::get_upload_session(&pool, initiated.upload_id)
        .await
        .unwrap()
        .expect("session");
    assert_eq!(session.state, "completed");
    cleanup_owner(&pool, &store, user.user_id).await;
}

#[tokio::test]
async fn access_urls_fetch_real_objects_and_respect_current_authorization() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let other = common::test_user();
    let png = common::png_bytes(300, 120);
    let client = http();
    let view = completed_form_image(&service, &client, &user, &png, "access-image-1").await;
    let file_id = view.id;
    let now = chrono::Utc::now();
    let original = service
        .object_access_url(
            &user,
            AccessUrlRequest {
                file_id,
                variant: None,
            },
            None,
        )
        .await
        .expect("owner original access URL");
    assert_eq!(original.variant, "original");
    assert!(original.expires_at > now);
    assert!(original.expires_at <= now + chrono::Duration::seconds(31));
    let bytes = client
        .get(&original.url)
        .send()
        .await
        .expect("real access URL GET")
        .bytes()
        .await
        .expect("access bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&bytes)),
        hex::encode(Sha256::digest(&png))
    );
    let thumbnail = service
        .object_access_url(
            &user,
            AccessUrlRequest {
                file_id,
                variant: Some("thumbnail".to_string()),
            },
            None,
        )
        .await
        .expect("owner thumbnail access URL");
    let thumbnail_bytes = client
        .get(&thumbnail.url)
        .send()
        .await
        .expect("thumbnail GET")
        .bytes()
        .await
        .expect("thumbnail bytes");
    assert!(thumbnail_bytes.starts_with(&[0x89, b'P', b'N', b'G']));
    assert_eq!(
        service
            .object_access_url(
                &other,
                AccessUrlRequest {
                    file_id,
                    variant: None,
                },
                None,
            )
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    assert_eq!(
        service
            .object_access_url(
                &user,
                AccessUrlRequest {
                    file_id,
                    variant: Some("video".to_string()),
                },
                None,
            )
            .await
            .unwrap_err(),
        ServiceError::InvalidRequest
    );
    let epoch = chrono::Utc::now().timestamp();
    let grant = common::sign_grant_for(&other, file_id, "message", epoch, 30);
    let shared = service
        .object_access_url(
            &other,
            AccessUrlRequest {
                file_id,
                variant: None,
            },
            Some(&grant),
        )
        .await
        .expect("granted recipient access URL");
    let shared_bytes = client
        .get(&shared.url)
        .send()
        .await
        .expect("granted GET")
        .bytes()
        .await
        .expect("granted bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&shared_bytes)),
        hex::encode(Sha256::digest(&png))
    );
    let wrong_purpose = common::sign_grant_for(&other, file_id, "room_avatar", epoch, 30);
    assert_eq!(
        service
            .object_access_url(
                &other,
                AccessUrlRequest {
                    file_id,
                    variant: None,
                },
                Some(&wrong_purpose),
            )
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    let expired = common::sign_grant_for(&other, file_id, "message", epoch - 120, 30);
    assert_eq!(
        service
            .object_access_url(
                &other,
                AccessUrlRequest {
                    file_id,
                    variant: None,
                },
                Some(&expired),
            )
            .await
            .unwrap_err(),
        ServiceError::FileGrantExpired
    );
    cleanup_owner(&pool, &store, user.user_id).await;
}

#[tokio::test]
async fn abort_and_expiry_are_idempotent_and_refuse_new_work() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let user = common::test_user();
    let other = common::test_user();
    let request = object_request("message", "cancel.bin", 1024, None, "abort-1");
    let initiated = service
        .object_multipart_initiate(&user, request.clone())
        .await
        .expect("initiate");
    service
        .object_abort_upload(&user, initiated.upload_id)
        .await
        .expect("abort open upload");
    assert_eq!(
        service
            .object_upload_state(&user, initiated.upload_id)
            .await
            .unwrap()
            .state,
        "aborted"
    );
    service
        .object_abort_upload(&user, initiated.upload_id)
        .await
        .expect("repeat abort is idempotent");
    let aborted_retry = service
        .object_multipart_initiate(&user, request)
        .await
        .expect("multipart initiate retry reports the aborted session");
    assert_eq!(aborted_retry.upload_id, initiated.upload_id);
    assert_eq!(aborted_retry.state, "aborted");
    assert_eq!(
        service
            .object_multipart_sign(
                &user,
                MultipartSignRequest {
                    upload_id: initiated.upload_id,
                    part_numbers: vec![1],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::UploadStateConflict
    );
    assert_eq!(
        service
            .object_abort_upload(&other, initiated.upload_id)
            .await
            .unwrap_err(),
        ServiceError::UploadNotFound
    );
    let row = store::get_file(&pool, initiated.file_id)
        .await
        .unwrap()
        .expect("file row");
    assert_eq!(row.state, "deleting");

    let expiring_request = object_request("message", "expire.bin", 1024, None, "expire-1");
    let expiring = service
        .object_multipart_initiate(&user, expiring_request.clone())
        .await
        .expect("initiate expiring");
    sqlx::query(
        "UPDATE file_upload_sessions SET expires_at = now() - interval '1 second' \
         WHERE upload_id = $1",
    )
    .bind(expiring.upload_id)
    .execute(&pool)
    .await
    .expect("fixture expiry");
    assert_eq!(
        service
            .object_upload_state(&user, expiring.upload_id)
            .await
            .unwrap()
            .state,
        "expired"
    );
    assert_eq!(
        service
            .object_multipart_sign(
                &user,
                MultipartSignRequest {
                    upload_id: expiring.upload_id,
                    part_numbers: vec![1],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::UploadExpired
    );
    assert_eq!(
        service
            .object_multipart_complete(
                &user,
                MultipartCompleteRequest {
                    upload_id: expiring.upload_id,
                    parts: vec![MultipartPartInput {
                        part_number: 1,
                        etag: "etag".to_string(),
                    }],
                },
            )
            .await
            .unwrap_err(),
        ServiceError::UploadExpired
    );
    assert_eq!(
        service
            .object_multipart_initiate(&user, expiring_request)
            .await
            .unwrap_err(),
        ServiceError::UploadExpired
    );
    service
        .object_abort_upload(&user, expiring.upload_id)
        .await
        .expect("expired upload can be safely cancelled");
    assert_eq!(
        service
            .object_abort_upload(&user, expiring.upload_id)
            .await
            .expect("repeat expired cancel"),
        ()
    );
    cleanup_owner(&pool, &store, user.user_id).await;
}
