#![cfg(feature = "integration")]

mod common;

use object_store::path::Path as ObjectPath;
use reqwest::{header::CONTENT_TYPE, Client, StatusCode};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{collections::BTreeMap, time::Duration};
use syncwave_files::{
    objects,
    s3::{S3Client, S3Error},
    service::{
        FilesService, FormCompleteRequest, MultipartSignRequest, ObjectInitiateRequest,
        ReserveItem, ReserveRequest,
    },
    store::{self, FileView},
    worker::{self, EventOutcome},
};
use syncwave_platform::id::random_correlation_id;
use url::Url;

struct TempFilesDb {
    name: String,
    admin: PgPool,
    _admin_base: Url,
    _migrator_url: Url,
    _runtime_url: Url,
}

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing {name}"))
}

async fn connect(url: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .connect(url)
        .await
        .expect("test role connects")
}

fn admin_base_url(migrate_url: &str) -> Url {
    let mut url = Url::parse(migrate_url).expect("valid migrate URL");
    url.set_username("syncwave_fixture_admin")
        .expect("admin username");
    url.set_password(Some(&required("PG_ADMIN_PASSWORD")))
        .expect("admin password");
    url.set_path("/syncwave_fixture_admin");
    url
}

async fn create_temp_database(tag: &str) -> (TempFilesDb, PgPool) {
    let migrate_url = required("SYNCWAVE_TEST_FILES_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_FILES_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let name = format!("syncwave_files_{tag}_{}", &random_correlation_id()[..12]);
    let admin = connect(admin_base.as_str()).await;
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin)
        .await
        .expect("create temp database");
    sqlx::query(&format!(
        "GRANT CONNECT ON DATABASE {name} TO syncwave_files_migrator, syncwave_files_runtime"
    ))
    .execute(&admin)
    .await
    .expect("grant temp connect");
    let mut fresh_admin = admin_base.clone();
    fresh_admin.set_path(&format!("/{name}"));
    let fresh_admin_pool = connect(fresh_admin.as_str()).await;
    for sql in [
        "REVOKE CREATE ON SCHEMA public FROM PUBLIC",
        "GRANT USAGE, CREATE ON SCHEMA public TO syncwave_files_migrator",
        "GRANT USAGE ON SCHEMA public TO syncwave_files_runtime",
    ] {
        sqlx::query(sql)
            .execute(&fresh_admin_pool)
            .await
            .expect("prepare temp schema privileges");
    }
    fresh_admin_pool.close().await;

    let mut migrator_url = Url::parse(&migrate_url).expect("valid migrate URL");
    migrator_url.set_path(&format!("/{name}"));
    let mut runtime_url = Url::parse(&runtime_url).expect("valid runtime URL");
    runtime_url.set_path(&format!("/{name}"));
    let migrator = connect(migrator_url.as_str()).await;
    sqlx::migrate!("./migrations")
        .run(&migrator)
        .await
        .expect("temp migrations apply");
    migrator.close().await;
    let runtime = connect(runtime_url.as_str()).await;
    (
        TempFilesDb {
            name,
            admin,
            _admin_base: admin_base,
            _migrator_url: migrator_url,
            _runtime_url: runtime_url,
        },
        runtime,
    )
}

async fn drop_temp_database(temp: TempFilesDb, runtime: PgPool) {
    runtime.close().await;
    sqlx::query(&format!("DROP DATABASE {} WITH (FORCE)", temp.name))
        .execute(&temp.admin)
        .await
        .expect("drop temp database");
    temp.admin.close().await;
}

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

fn http() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("test HTTP client")
}

fn worker_config(
    upload_grace: Duration,
    unbound_grace: Duration,
    released_grace: Duration,
) -> syncwave_files::config::WorkerConfig {
    let mut config = common::test_worker_config();
    config.upload_grace = upload_grace;
    config.unbound_grace = unbound_grace;
    config.released_grace = released_grace;
    config.gc_batch = 1000;
    config
}

async fn post_form(
    client: &Client,
    url: &str,
    fields: &BTreeMap<String, String>,
    bytes: &[u8],
    filename: &str,
) -> reqwest::Response {
    let boundary = "----syncwave-object-cleanup-boundary";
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
            object_request(
                "message",
                "referenced.png",
                png.len(),
                Some("image/png"),
                key,
            ),
        )
        .await
        .expect("form initiate");
    let response = post_form(
        client,
        &initiated.url,
        &initiated.fields,
        png,
        "referenced.png",
    )
    .await;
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

fn object_path_text(path: &ObjectPath) -> String {
    path.as_ref().to_string()
}

#[tokio::test]
async fn expired_upload_sessions_are_cleaned_without_touching_active_or_referenced_objects() {
    let (temp, pool) = create_temp_database("gc").await;
    let store = common::test_store();
    let service = FilesService::new(
        pool.clone(),
        common::test_settings(common::test_s3()),
        store.clone(),
    )
    .expect("temp FilesService");
    let client = http();
    let user = common::test_user();
    let active_user = common::test_user();
    let generator = common::test_generator();

    // Expired multipart session with a real part already uploaded to MinIO.
    let expired_multipart = service
        .object_multipart_initiate(
            &user,
            object_request(
                "message",
                "expired.bin",
                1024,
                Some("application/octet-stream"),
                "gc-expired-multipart",
            ),
        )
        .await
        .expect("expired multipart initiate");
    let part_bytes = vec![3u8; 1024];
    let sign = service
        .object_multipart_sign(
            &user,
            MultipartSignRequest {
                upload_id: expired_multipart.upload_id,
                part_numbers: vec![1],
            },
        )
        .await
        .expect("expired multipart sign");
    let uploaded = client
        .put(&sign.parts[0].url)
        .body(part_bytes.clone())
        .send()
        .await
        .expect("real part upload");
    assert!(
        uploaded.status().is_success(),
        "part status {}",
        uploaded.status()
    );
    let expired_multipart_row = store::get_upload_session(&pool, expired_multipart.upload_id)
        .await
        .unwrap()
        .expect("expired multipart session");
    let expired_multipart_storage = expired_multipart_row
        .storage_upload_id
        .clone()
        .expect("multipart storage upload id");
    sqlx::query(
        "UPDATE file_upload_sessions SET expires_at = now() - interval '1 minute' \
         WHERE upload_id = $1",
    )
    .bind(expired_multipart.upload_id)
    .execute(&pool)
    .await
    .unwrap();

    // Expired form session with its real staging object.
    let png = common::png_bytes(64, 64);
    let expired_form = service
        .object_form_initiate(
            &user,
            object_request(
                "message",
                "expired-form.png",
                png.len(),
                Some("image/png"),
                "gc-expired-form",
            ),
        )
        .await
        .expect("expired form initiate");
    let form_response = post_form(
        &client,
        &expired_form.url,
        &expired_form.fields,
        &png,
        "expired-form.png",
    )
    .await;
    assert!(
        form_response.status().is_success(),
        "form status {}",
        form_response.status()
    );
    sqlx::query(
        "UPDATE file_upload_sessions SET expires_at = now() - interval '1 minute' \
         WHERE upload_id = $1",
    )
    .bind(expired_form.upload_id)
    .execute(&pool)
    .await
    .unwrap();

    // An active, unexpired multipart session must survive the sweep.
    let active = service
        .object_multipart_initiate(
            &active_user,
            object_request(
                "message",
                "active.bin",
                part_bytes.len(),
                Some("application/octet-stream"),
                "gc-active-multipart",
            ),
        )
        .await
        .expect("active multipart initiate");
    let active_sign = service
        .object_multipart_sign(
            &active_user,
            MultipartSignRequest {
                upload_id: active.upload_id,
                part_numbers: vec![1],
            },
        )
        .await
        .expect("active multipart sign");
    let active_part = client
        .put(&active_sign.parts[0].url)
        .body(part_bytes.clone())
        .send()
        .await
        .expect("active part upload");
    assert!(
        active_part.status().is_success(),
        "active part {}",
        active_part.status()
    );
    let active_row = store::get_upload_session(&pool, active.upload_id)
        .await
        .unwrap()
        .expect("active session");
    let active_storage = active_row
        .storage_upload_id
        .clone()
        .expect("active storage upload id");

    // A real referenced object-uploaded file must be protected from GC.
    let referenced =
        completed_form_image(&service, &client, &user, &png, "gc-referenced-form").await;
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
                actor_user_id: user.user_id,
                items: vec![ReserveItem {
                    file_id: referenced.id,
                    use_kind: "image".to_string(),
                    use_basis: "owner".to_string(),
                }],
            },
        )
        .await
        .expect("reserve referenced file");
    let confirm = common::event_envelope(
        generator.next().unwrap(),
        "file.reference.confirmed",
        message_id,
        1,
        common::reference_data("message", message_id, Some(room_id), 1, &[referenced.id]),
    );
    assert_eq!(
        worker::apply_reference_event(&pool, &confirm, "events.files.file_reference.confirmed")
            .await,
        EventOutcome::Ack
    );
    assert!(store::get_file(&pool, referenced.id)
        .await
        .unwrap()
        .expect("referenced row")
        .bound_at
        .is_some());

    // Real unowned objects in all three owned prefixes plus an unmanaged path.
    let orphan_staging = generator.next().unwrap();
    let orphan_original = generator.next().unwrap();
    let orphan_thumbnail = generator.next().unwrap();
    for (path, bytes) in [
        (
            objects::staging_path(orphan_staging),
            b"orphan staging".to_vec(),
        ),
        (
            objects::original_path(orphan_original),
            b"orphan original".to_vec(),
        ),
        (
            objects::thumbnail_path(orphan_thumbnail),
            b"orphan thumb".to_vec(),
        ),
    ] {
        objects::put_bytes(store.as_ref(), &path, bytes)
            .await
            .expect("orphan object");
    }
    let unmanaged = ObjectPath::from(format!("unmanaged/{}", random_correlation_id()));
    objects::put_bytes(store.as_ref(), &unmanaged, b"unmanaged".to_vec())
        .await
        .expect("unmanaged object");

    // Phase 1: session expiry is independent of the uploading-file grace.
    let config = worker_config(
        Duration::from_secs(3600),
        Duration::from_secs(3600),
        Duration::from_secs(0),
    );
    let report = worker::gc_cycle(&pool, &store, &config).await;
    assert!(report.sessions_expired >= 2, "expired sessions: {report:?}");
    assert_eq!(
        report.sessions_deferred, 0,
        "no deferred sessions: {report:?}"
    );
    let s3 = S3Client::new(&common::test_s3()).expect("real S3 control client");
    for upload_id in [expired_multipart.upload_id, expired_form.upload_id] {
        assert_eq!(
            store::get_upload_session(&pool, upload_id)
                .await
                .unwrap()
                .expect("expired session row")
                .state,
            "expired"
        );
    }
    assert_eq!(
        service
            .object_upload_state(&user, expired_multipart.upload_id)
            .await
            .expect("expired multipart state view")
            .state,
        "expired"
    );
    assert_eq!(
        service
            .object_upload_state(&user, expired_form.upload_id)
            .await
            .expect("expired form state view")
            .state,
        "expired"
    );
    assert!(
        store::get_file(&pool, expired_multipart.file_id)
            .await
            .unwrap()
            .is_none(),
        "expired multipart file row reclaimed"
    );
    assert!(
        store::get_file(&pool, expired_form.file_id)
            .await
            .unwrap()
            .is_none(),
        "expired form file row reclaimed"
    );
    assert_eq!(
        s3.list_parts(
            &objects::staging_key(expired_multipart.file_id),
            &expired_multipart_storage,
        )
        .await
        .unwrap_err(),
        S3Error::NoSuchUpload,
        "expired multipart is really aborted in MinIO"
    );
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::staging_path(expired_form.file_id))
            .await
            .unwrap(),
        None,
        "expired form staging object removed"
    );

    // Active session and its real multipart upload are untouched.
    assert_eq!(
        store::get_upload_session(&pool, active.upload_id)
            .await
            .unwrap()
            .expect("active session")
            .state,
        "open"
    );
    assert_eq!(
        store::get_file(&pool, active.file_id)
            .await
            .unwrap()
            .expect("active file row")
            .state,
        "uploading"
    );
    let active_parts = s3
        .list_parts(&objects::staging_key(active.file_id), &active_storage)
        .await
        .expect("active MinIO upload remains");
    assert_eq!(active_parts.len(), 1);
    assert_eq!(active_parts[0].size, part_bytes.len() as u64);

    // Referenced file is protected; original/thumbnail orphans and only the
    // owned prefixes are swept under the released grace, unmanaged stays.
    let referenced_row = store::get_file(&pool, referenced.id)
        .await
        .unwrap()
        .expect("referenced row survives");
    assert_eq!(referenced_row.state, "ready");
    assert!(
        objects::object_size(store.as_ref(), &objects::original_path(referenced.id))
            .await
            .unwrap()
            .is_some()
    );
    let reference_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM file_references WHERE file_id = $1")
            .bind(referenced.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(reference_count, 1);
    for path in [
        objects::original_path(orphan_original),
        objects::thumbnail_path(orphan_thumbnail),
    ] {
        assert_eq!(
            objects::object_size(store.as_ref(), &path).await.unwrap(),
            None,
            "orphan {} swept",
            object_path_text(&path)
        );
    }
    assert!(
        objects::object_size(store.as_ref(), &objects::staging_path(orphan_staging))
            .await
            .unwrap()
            .is_some(),
        "staging orphan waits for upload grace"
    );
    assert!(
        objects::object_size(store.as_ref(), &unmanaged)
            .await
            .unwrap()
            .is_some(),
        "unmanaged prefix is never swept"
    );

    // Abort the active session through the real API, then a zero-grace cycle
    // sweeps the staging orphan and any aborted file rows. The referenced
    // object survives repeated cycles.
    service
        .object_abort_upload(&active_user, active.upload_id)
        .await
        .expect("abort active session");
    let zero = worker_config(Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let _ = worker::gc_cycle(&pool, &store, &zero).await;
    assert_eq!(
        objects::object_size(store.as_ref(), &objects::staging_path(orphan_staging))
            .await
            .unwrap(),
        None,
        "staging orphan swept after grace expires"
    );
    let _ = worker::gc_cycle(&pool, &store, &zero).await;
    let referenced_row = store::get_file(&pool, referenced.id)
        .await
        .unwrap()
        .expect("repeated GC still protects referenced file");
    assert_eq!(referenced_row.state, "ready");
    assert!(store::get_file(&pool, active.file_id)
        .await
        .unwrap()
        .is_none());
    assert!(objects::object_size(store.as_ref(), &unmanaged)
        .await
        .unwrap()
        .is_some());

    objects::delete_object(store.as_ref(), &objects::original_path(referenced.id))
        .await
        .expect("cleanup referenced original");
    objects::delete_object(store.as_ref(), &objects::thumbnail_path(referenced.id))
        .await
        .expect("cleanup referenced thumbnail");
    objects::delete_object(store.as_ref(), &unmanaged)
        .await
        .expect("cleanup unmanaged");
    drop_temp_database(temp, pool).await;
}

#[tokio::test]
async fn expired_session_cleanup_is_retried_after_a_real_minio_failure() {
    let (temp, pool) = create_temp_database("gcfail").await;
    let store = common::test_store();
    let service = FilesService::new(
        pool.clone(),
        common::test_settings(common::test_s3()),
        store.clone(),
    )
    .expect("temp FilesService");
    let client = http();
    let user = common::test_user();

    let session = service
        .object_multipart_initiate(
            &user,
            object_request(
                "message",
                "retry.bin",
                1024,
                Some("application/octet-stream"),
                "gc-retry-multipart",
            ),
        )
        .await
        .expect("retry multipart initiate");
    let sign = service
        .object_multipart_sign(
            &user,
            MultipartSignRequest {
                upload_id: session.upload_id,
                part_numbers: vec![1],
            },
        )
        .await
        .expect("retry multipart sign");
    let response = client
        .put(&sign.parts[0].url)
        .body(vec![9u8; 1024])
        .send()
        .await
        .expect("retry part upload");
    assert!(response.status().is_success(), "part {}", response.status());
    let row = store::get_upload_session(&pool, session.upload_id)
        .await
        .unwrap()
        .expect("retry session");
    let storage_upload_id = row.storage_upload_id.clone().expect("storage upload id");
    sqlx::query(
        "UPDATE file_upload_sessions SET expires_at = now() - interval '1 minute' \
         WHERE upload_id = $1",
    )
    .bind(session.upload_id)
    .execute(&pool)
    .await
    .unwrap();

    // Real MinIO failure: the worker's S3 control client targets a bucket that
    // does not exist. Its object-store client still target the test bucket.
    let mut broken = worker_config(
        Duration::from_secs(3600),
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    broken.s3.bucket = "syncwave-gc-missing-bucket".to_string();
    let failed = worker::gc_cycle(&pool, &store, &broken).await;
    assert!(
        failed.sessions_deferred >= 1,
        "failed real abort is deferred: {failed:?}"
    );
    assert_eq!(failed.sessions_expired, 0);
    assert_eq!(
        store::get_upload_session(&pool, session.upload_id)
            .await
            .unwrap()
            .expect("session after failure")
            .state,
        "open",
        "failed cleanup must not persist expiry"
    );
    let s3 = S3Client::new(&common::test_s3()).expect("real S3 control client");
    let parts = s3
        .list_parts(&objects::staging_key(session.file_id), &storage_upload_id)
        .await
        .expect("failed cleanup leaves the real upload addressable");
    assert_eq!(parts.len(), 1);

    // Retry with the real test bucket; the same session now completes cleanup.
    let healthy = worker_config(
        Duration::from_secs(3600),
        Duration::from_secs(3600),
        Duration::from_secs(3600),
    );
    let retried = worker::gc_cycle(&pool, &store, &healthy).await;
    assert!(retried.sessions_expired >= 1, "retry result: {retried:?}");
    assert_eq!(retried.sessions_deferred, 0);
    assert_eq!(
        store::get_upload_session(&pool, session.upload_id)
            .await
            .unwrap()
            .expect("session after retry")
            .state,
        "expired"
    );
    assert_eq!(
        s3.list_parts(&objects::staging_key(session.file_id), &storage_upload_id)
            .await
            .unwrap_err(),
        S3Error::NoSuchUpload
    );
    assert!(store::get_file(&pool, session.file_id)
        .await
        .unwrap()
        .is_none());
    drop_temp_database(temp, pool).await;
}
