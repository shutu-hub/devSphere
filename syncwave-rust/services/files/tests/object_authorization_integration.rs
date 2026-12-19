#![cfg(feature = "integration")]

mod common;

use chrono::{Duration as ChronoDuration, Utc};
use reqwest::{header::CONTENT_TYPE, Client, StatusCode};
use std::{collections::BTreeMap, time::Duration};
use syncwave_files::{
    error::ServiceError,
    objects,
    s3::S3Client,
    service::{
        AccessUrlRequest, FilesService, FormCompleteRequest, ObjectInitiateRequest, ReserveItem,
        ReserveRequest,
    },
    store::{self, FileView},
    worker::{self, EventOutcome},
};

fn object_request(
    name: &str,
    size: usize,
    content_type: Option<&str>,
    key: &str,
) -> ObjectInitiateRequest {
    ObjectInitiateRequest {
        purpose: "message".to_string(),
        name: name.to_string(),
        size: size as u64,
        content_type: content_type.map(str::to_string),
        idempotency_key: key.to_string(),
    }
}

fn http() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("test HTTP client")
}

async fn post_form(
    client: &Client,
    url: &str,
    fields: &BTreeMap<String, String>,
    bytes: &[u8],
    filename: &str,
) -> reqwest::Response {
    let boundary = "----syncwave-object-auth-boundary";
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
    user: &syncwave_files::identity::AuthenticatedUser,
    png: &[u8],
    key: &str,
) -> FileView {
    let initiated = service
        .object_form_initiate(
            user,
            object_request("auth.png", png.len(), Some("image/png"), key),
        )
        .await
        .expect("form initiate");
    let response = post_form(client, &initiated.url, &initiated.fields, png, "auth.png").await;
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
async fn access_urls_are_short_lived_and_minio_enforces_the_signed_expiry() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let client = http();
    let user = common::test_user();
    let png = common::png_bytes(72, 48);
    let file = completed_form_image(&service, &client, &user, &png, "auth-short-url").await;

    let before = Utc::now();
    let access = service
        .object_access_url(
            &user,
            AccessUrlRequest {
                file_id: file.id,
                variant: None,
            },
            None,
        )
        .await
        .expect("access URL for unbound object-owned file");
    assert_eq!(access.variant, "original");
    assert!(access.expires_at > before);
    assert!(
        access.expires_at <= Utc::now() + ChronoDuration::seconds(31),
        "access URL TTL is capped at 30 seconds"
    );
    let fetched = client
        .get(&access.url)
        .send()
        .await
        .expect("fetch access URL");
    assert!(
        fetched.status().is_success(),
        "access URL status {}",
        fetched.status()
    );
    assert!(!fetched.bytes().await.unwrap().is_empty());

    // A real pre-signed URL from the same control-plane client expires in MinIO.
    let s3 = S3Client::new(&common::test_s3()).expect("real S3 control client");
    let short = s3
        .presigned_get(&objects::original_key(file.id), Utc::now(), 2)
        .expect("two-second signed GET");
    let immediate = client
        .get(short.as_str())
        .send()
        .await
        .expect("short URL fetch");
    assert!(
        immediate.status().is_success(),
        "short URL status {}",
        immediate.status()
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    let expired = client
        .get(short.as_str())
        .send()
        .await
        .expect("expired URL fetch");
    assert_eq!(
        expired.status(),
        StatusCode::FORBIDDEN,
        "expired signed URL is denied by MinIO"
    );

    let refreshed = service
        .object_access_url(
            &user,
            AccessUrlRequest {
                file_id: file.id,
                variant: None,
            },
            None,
        )
        .await
        .expect("fresh access URL after expiry");
    let fresh = client
        .get(&refreshed.url)
        .send()
        .await
        .expect("fresh URL fetch");
    assert!(
        fresh.status().is_success(),
        "fresh URL status {}",
        fresh.status()
    );

    common::cleanup_file(&pool, &store, file.id).await;
    pool.close().await;
}

#[tokio::test]
async fn bound_files_require_a_current_grant_and_wrong_or_expired_grants_are_denied() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let client = http();
    let owner = common::test_user();
    let other = common::test_user();
    let generator = common::test_generator();
    let png = common::png_bytes(64, 64);
    let file = completed_form_image(&service, &client, &owner, &png, "auth-bound").await;

    let message_id = generator.next().unwrap();
    let room_id = generator.next().unwrap();
    service
        .reserve(
            &common::required_env("SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN"),
            ReserveRequest {
                ref_type: "message".to_string(),
                ref_id: message_id,
                scope_id: Some(room_id),
                ref_version: 1,
                actor_user_id: owner.user_id,
                items: vec![ReserveItem {
                    file_id: file.id,
                    use_kind: "image".to_string(),
                    use_basis: "owner".to_string(),
                }],
            },
        )
        .await
        .expect("reserve message reference");
    let confirm = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        message_id,
        1,
        common::reference_data("message", message_id, Some(room_id), 1, &[file.id]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    assert!(store::get_file(&pool, file.id)
        .await
        .unwrap()
        .expect("bound file")
        .bound_at
        .is_some());
    let request = AccessUrlRequest {
        file_id: file.id,
        variant: None,
    };

    // Bound files require a grant for the owner and every other user.
    assert_eq!(
        service
            .object_access_url(&owner, request.clone(), None)
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    assert_eq!(
        service
            .object_access_url(&other, request.clone(), None)
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    let now = Utc::now().timestamp();
    let valid = common::sign_grant_for(&other, file.id, "message", now, 30);
    assert!(service
        .object_access_url(&other, request.clone(), Some(&valid))
        .await
        .is_ok());
    let expired = common::sign_grant_for(&other, file.id, "message", now - 120, 30);
    assert_eq!(
        service
            .object_access_url(&other, request.clone(), Some(&expired))
            .await
            .unwrap_err(),
        ServiceError::FileGrantExpired
    );
    let wrong_user = common::sign_grant_for(&owner, file.id, "message", now, 30);
    assert_eq!(
        service
            .object_access_url(&other, request.clone(), Some(&wrong_user))
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    let wrong_purpose = common::sign_grant_for(&other, file.id, "room_avatar", now, 30);
    assert_eq!(
        service
            .object_access_url(&other, request.clone(), Some(&wrong_purpose))
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );

    // A released message reference removes the Files lifecycle fact, but does
    // not make a bound file readable again without a current grant. The grant
    // issuer owns recall/member rejection; Files still requires the short grant.
    let release = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.released",
        message_id,
        2,
        common::reference_data("message", message_id, Some(room_id), 2, &[file.id]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &release, "events.files.file_reference.released")
            .await,
        EventOutcome::Ack
    );
    let references: i64 =
        sqlx::query_scalar("SELECT count(*) FROM file_references WHERE file_id = $1")
            .bind(file.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(references, 0);
    assert!(store::get_file(&pool, file.id).await.unwrap().is_some());
    assert_eq!(
        service
            .object_access_url(&owner, request.clone(), None)
            .await
            .unwrap_err(),
        ServiceError::FileNotFound
    );
    // An already-issued grant remains valid only for its short TTL; the
    // Collaboration grant issuer is responsible for withholding new grants.
    assert!(service
        .object_access_url(&other, request.clone(), Some(&valid))
        .await
        .is_ok());
    let owner_valid = common::sign_grant_for(&owner, file.id, "message", now, 30);
    assert!(service
        .object_access_url(&owner, request, Some(&owner_valid))
        .await
        .is_ok());

    common::cleanup_file(&pool, &store, file.id).await;
    pool.close().await;
}
