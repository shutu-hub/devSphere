#![cfg(feature = "integration")]

//! Task 10.7: real MinIO outage/restart, cancellation, expiry cleanup and
//! access-control evidence.
//!
//! Run only with the external coordinator (`run-minio-fault-restart.sh`), which
//! stops/starts the isolated real MinIO container when this test writes the
//! synchronized request files into `SYNCWAVE_TEST_MINIO_FAULT_DIR`. The test is
//! ignored by default because it would otherwise block without the controller.

mod common;

use object_store::ObjectStore;
use reqwest::{
    header::{CONTENT_TYPE, ETAG},
    Client, StatusCode,
};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_files::{
    objects,
    s3::{S3Client, S3Error},
    store, worker,
};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};

const PASSWORD: &str = "Minio-Fault-Regression-Password-1";

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing test env {name}"))
}

fn http() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("real HTTP client")
}

fn unique_username(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("m{}{}", prefix, &suffix[..18])
}

fn snowflake_id(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake id")
}

async fn expect_json(response: reqwest::Response, expected: StatusCode) -> Value {
    let status = response.status();
    let body = response.text().await.expect("response body");
    assert_eq!(status, expected, "body={body}");
    serde_json::from_str(&body).expect("JSON response")
}

async fn expect_error(response: reqwest::Response, expected: StatusCode, code: &str) -> Value {
    let body = expect_json(response, expected).await;
    assert_eq!(body["error"]["code"], code, "error body={body}");
    body
}

async fn register_and_login(
    client: &Client,
    identity_base: &str,
    prefix: &str,
) -> (String, SnowflakeId) {
    let username = unique_username(prefix);
    let register = client
        .post(format!("{identity_base}/v1/auth/register"))
        .json(&json!({"username": username, "password": PASSWORD}))
        .send()
        .await
        .expect("real Identity register");
    expect_json(register, StatusCode::CREATED).await;
    let login = client
        .post(format!("{identity_base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": PASSWORD,
            "device": {"name": "minio-fault-integration", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
    let value = expect_json(login, StatusCode::OK).await;
    (
        value["access_token"]
            .as_str()
            .expect("access token")
            .to_string(),
        snowflake_id(&value["user"]["id"]),
    )
}

async fn upload_ready(
    client: &Client,
    base: &str,
    token: &str,
    name: &str,
    bytes: &[u8],
) -> SnowflakeId {
    let response = client
        .post(format!("{base}/v1/files"))
        .bearer_auth(token)
        .header("x-syncwave-purpose", "message")
        .header("x-syncwave-filename", name)
        .header("content-length", bytes.len().to_string())
        .header(CONTENT_TYPE, "application/octet-stream")
        .body(bytes.to_vec())
        .send()
        .await
        .expect("real Files single-request upload");
    let body = expect_json(response, StatusCode::CREATED).await;
    snowflake_id(&body["id"])
}

fn object_request(
    purpose: &str,
    name: &str,
    size: usize,
    content_type: Option<&str>,
    key: &str,
) -> Value {
    let mut body = json!({
        "purpose": purpose,
        "name": name,
        "size": size,
        "idempotency_key": key
    });
    if let Some(content_type) = content_type {
        body["content_type"] = json!(content_type);
    }
    body
}

async fn initiate_multipart(
    client: &Client,
    base: &str,
    token: &str,
    request: &Value,
) -> (SnowflakeId, SnowflakeId) {
    let response = client
        .post(format!("{base}/v1/object/multipart/initiate"))
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .expect("real multipart initiate");
    let body = expect_json(response, StatusCode::CREATED).await;
    assert_eq!(body["mode"], "multipart");
    assert_eq!(body["state"], "open");
    (
        snowflake_id(&body["upload_id"]),
        snowflake_id(&body["file_id"]),
    )
}

async fn upload_part(
    client: &Client,
    base: &str,
    token: &str,
    upload_id: SnowflakeId,
    bytes: &[u8],
) -> String {
    let signed = client
        .post(format!("{base}/v1/object/multipart/sign"))
        .bearer_auth(token)
        .json(&json!({"upload_id": upload_id, "part_numbers": [1]}))
        .send()
        .await
        .expect("real multipart sign");
    let signed = expect_json(signed, StatusCode::OK).await;
    let url = signed["parts"][0]["url"]
        .as_str()
        .expect("signed part URL")
        .to_string();
    let part = client
        .put(url)
        .body(bytes.to_vec())
        .send()
        .await
        .expect("real MinIO part PUT");
    assert!(
        part.status().is_success(),
        "part PUT status {}",
        part.status()
    );
    part.headers()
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
    let boundary = "----syncwave-minio-fault-boundary";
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

async fn content_get(
    client: &Client,
    base: &str,
    token: Option<&str>,
    file_id: SnowflakeId,
) -> reqwest::Response {
    let request = client.get(format!("{base}/v1/files/{file_id}/content"));
    let request = match token {
        Some(token) => request.bearer_auth(token),
        None => request,
    };
    request.send().await.expect("real Files content request")
}

async fn record_denied(
    response: reqwest::Response,
    expected: StatusCode,
    code: &str,
    denied: &mut Vec<StatusCode>,
) {
    denied.push(response.status());
    expect_error(response, expected, code).await;
}

async fn request_minio(control: &Path, request: &str, ack: &str) {
    let request = control.join(request);
    let ack = control.join(ack);
    let _ = fs::remove_file(&ack);
    fs::write(&request, b"request").expect("write real MinIO control request");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if ack.is_file() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for MinIO control ack {}",
            ack.display()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn worker_config() -> syncwave_files::config::WorkerConfig {
    let mut config = common::test_worker_config();
    config.upload_grace = Duration::from_secs(3600);
    config.unbound_grace = Duration::from_secs(3600);
    config.released_grace = Duration::from_secs(3600);
    config.gc_batch = 100;
    config
}

async fn cleanup_owner(pool: &PgPool, store: &Arc<dyn ObjectStore>, owner: SnowflakeId) {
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

#[tokio::test]
#[ignore = "requires run-minio-fault-restart.sh controller for real MinIO stop/start"]
async fn minio_outage_upload_cancel_expiry_and_access_recovery_is_real() {
    let control = PathBuf::from(required("SYNCWAVE_TEST_MINIO_FAULT_DIR"));
    let pool = common::test_pool().await;
    let store = common::test_store();
    let service = common::test_service(pool.clone()).await;
    let app = syncwave_files::router_for_service(service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind Files HTTP");
    let address = listener.local_addr().expect("Files HTTP address");
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("Files HTTP server");
    });
    let base = format!("http://127.0.0.1:{}", address.port());
    let client = http();
    let identity_base = required("SYNCWAVE_TEST_FILES_IDENTITY_INTERNAL_URL");
    let (token_a, user_a) = register_and_login(&client, &identity_base, "fa").await;
    let (token_b, _user_b) = register_and_login(&client, &identity_base, "fb").await;
    let png = common::png_bytes(64, 64);
    let ready_file = upload_ready(&client, &base, &token_a, "fault-ready.png", &png).await;
    let ready_status = content_get(&client, &base, Some(&token_a), ready_file)
        .await
        .status();
    assert_eq!(ready_status, StatusCode::OK, "readiness before outage");

    // Multipart session that will be cancelled during the outage.
    let (cancel_upload, cancel_file) = initiate_multipart(
        &client,
        &base,
        &token_a,
        &object_request("message", "fault-cancel.bin", 1024, None, "fault-cancel-1"),
    )
    .await;
    let cancel_etag = upload_part(&client, &base, &token_a, cancel_upload, &[7u8; 1024]).await;
    assert!(!cancel_etag.is_empty());
    let cancel_storage = store::get_upload_session(&pool, cancel_upload)
        .await
        .unwrap()
        .expect("cancel session")
        .storage_upload_id
        .expect("cancel storage upload id");

    // Multipart session that will be expired and reclaimed by the real GC.
    let (expiry_upload, expiry_file) = initiate_multipart(
        &client,
        &base,
        &token_a,
        &object_request("message", "fault-expiry.bin", 1024, None, "fault-expiry-1"),
    )
    .await;
    let _ = upload_part(&client, &base, &token_a, expiry_upload, &[9u8; 1024]).await;
    sqlx::query(
        "UPDATE file_upload_sessions SET expires_at = now() - interval '1 minute' \
         WHERE upload_id = $1",
    )
    .bind(expiry_upload)
    .execute(&pool)
    .await
    .expect("expire isolated session");
    let expiry_storage = store::get_upload_session(&pool, expiry_upload)
        .await
        .unwrap()
        .expect("expiry session")
        .storage_upload_id
        .expect("expiry storage upload id");

    // Multipart session whose completion must fail during the outage and
    // succeed after MinIO restarts.
    let (complete_upload, complete_file) = initiate_multipart(
        &client,
        &base,
        &token_a,
        &object_request(
            "message",
            "fault-complete.png",
            png.len(),
            Some("image/png"),
            "fault-complete-1",
        ),
    )
    .await;
    let complete_etag = upload_part(&client, &base, &token_a, complete_upload, &png).await;

    // Form session uploaded before the outage; only complete is retried.
    let form_png = common::png_bytes(80, 80);
    let form_init = client
        .post(format!("{base}/v1/object/form/initiate"))
        .bearer_auth(&token_a)
        .json(&object_request(
            "message",
            "fault-form.png",
            form_png.len(),
            Some("image/png"),
            "fault-form-1",
        ))
        .send()
        .await
        .expect("real form initiate");
    let form_init = expect_json(form_init, StatusCode::CREATED).await;
    let form_upload = snowflake_id(&form_init["upload_id"]);
    let form_file = snowflake_id(&form_init["file_id"]);
    let form_url = form_init["url"].as_str().expect("form URL").to_string();
    let form_fields: BTreeMap<String, String> = form_init["fields"]
        .as_object()
        .expect("form fields")
        .iter()
        .map(|(key, value)| {
            (
                key.clone(),
                value.as_str().expect("form field string").to_string(),
            )
        })
        .collect();
    let form_upload_response = post_form(
        &client,
        &form_url,
        &form_fields,
        &form_png,
        "fault-form.png",
    )
    .await;
    assert!(
        form_upload_response.status().is_success(),
        "form policy upload status {}",
        form_upload_response.status()
    );

    // Real MinIO outage.
    request_minio(&control, "stop.request", "stop.ack").await;
    println!("minio_stopped=true");

    let outage_initiate = client
        .post(format!("{base}/v1/object/multipart/initiate"))
        .bearer_auth(&token_a)
        .json(&object_request(
            "message",
            "fault-during-outage.bin",
            1024,
            None,
            "fault-during-outage-1",
        ))
        .send()
        .await
        .expect("initiate during outage");
    expect_error(
        outage_initiate,
        StatusCode::SERVICE_UNAVAILABLE,
        "dependency_unavailable",
    )
    .await;

    let outage_complete = client
        .post(format!("{base}/v1/object/multipart/complete"))
        .bearer_auth(&token_a)
        .json(&json!({
            "upload_id": complete_upload,
            "parts": [{"part_number": 1, "etag": complete_etag}]
        }))
        .send()
        .await
        .expect("complete during outage");
    expect_error(
        outage_complete,
        StatusCode::SERVICE_UNAVAILABLE,
        "dependency_unavailable",
    )
    .await;
    let complete_state = client
        .get(format!("{base}/v1/object/uploads/{complete_upload}"))
        .bearer_auth(&token_a)
        .send()
        .await
        .expect("state during outage");
    let complete_state = expect_json(complete_state, StatusCode::OK).await;
    assert_eq!(complete_state["state"], "open");
    assert_eq!(
        store::get_file(&pool, complete_file)
            .await
            .unwrap()
            .expect("complete file")
            .state,
        "uploading"
    );

    let outage_form_complete = client
        .post(format!("{base}/v1/object/form/complete"))
        .bearer_auth(&token_a)
        .json(&json!({"upload_id": form_upload}))
        .send()
        .await
        .expect("form complete during outage");
    expect_error(
        outage_form_complete,
        StatusCode::SERVICE_UNAVAILABLE,
        "dependency_unavailable",
    )
    .await;
    let outage_abort = client
        .delete(format!("{base}/v1/object/uploads/{cancel_upload}"))
        .bearer_auth(&token_a)
        .send()
        .await
        .expect("abort during outage");
    expect_error(
        outage_abort,
        StatusCode::SERVICE_UNAVAILABLE,
        "dependency_unavailable",
    )
    .await;
    let cancel_state = client
        .get(format!("{base}/v1/object/uploads/{cancel_upload}"))
        .bearer_auth(&token_a)
        .send()
        .await
        .expect("cancel state during outage");
    let cancel_state = expect_json(cancel_state, StatusCode::OK).await;
    assert_eq!(cancel_state["state"], "open");

    let outage_content = content_get(&client, &base, Some(&token_a), ready_file).await;
    expect_error(
        outage_content,
        StatusCode::SERVICE_UNAVAILABLE,
        "dependency_unavailable",
    )
    .await;

    // Expired-session cleanup must defer while the real object store is down.
    let deferred_gc = worker::gc_cycle(&pool, &store, &worker_config()).await;
    println!(
        "minio_down_sessions_expired={} sessions_deferred={}",
        deferred_gc.sessions_expired, deferred_gc.sessions_deferred
    );
    assert_eq!(deferred_gc.sessions_expired, 0);
    assert!(deferred_gc.sessions_deferred >= 1);
    assert_eq!(
        store::get_upload_session(&pool, expiry_upload)
            .await
            .unwrap()
            .expect("expiry session during outage")
            .state,
        "open"
    );

    // Unauthorized and unauthenticated requests must stay denied while the
    // object store is unavailable; no success may be counted.
    let mut denied = Vec::new();
    record_denied(
        content_get(&client, &base, Some(&token_b), ready_file).await,
        StatusCode::NOT_FOUND,
        "file_not_found",
        &mut denied,
    )
    .await;
    record_denied(
        content_get(&client, &base, None, ready_file).await,
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        &mut denied,
    )
    .await;
    record_denied(
        client
            .get(format!("{base}/v1/object/uploads/{complete_upload}"))
            .bearer_auth(&token_b)
            .send()
            .await
            .expect("other user upload state"),
        StatusCode::NOT_FOUND,
        "upload_not_found",
        &mut denied,
    )
    .await;
    record_denied(
        client
            .post(format!("{base}/v1/object/access-url"))
            .bearer_auth(&token_b)
            .json(&json!({"file_id": ready_file}))
            .send()
            .await
            .expect("other user access URL"),
        StatusCode::NOT_FOUND,
        "file_not_found",
        &mut denied,
    )
    .await;
    record_denied(
        client
            .delete(format!("{base}/v1/object/uploads/{cancel_upload}"))
            .bearer_auth(&token_b)
            .send()
            .await
            .expect("other user abort"),
        StatusCode::NOT_FOUND,
        "upload_not_found",
        &mut denied,
    )
    .await;
    record_denied(
        client
            .post(format!("{base}/v1/object/form/complete"))
            .bearer_auth(&token_b)
            .json(&json!({"upload_id": form_upload}))
            .send()
            .await
            .expect("other user form complete"),
        StatusCode::NOT_FOUND,
        "upload_not_found",
        &mut denied,
    )
    .await;

    // Real MinIO restart.
    request_minio(&control, "start.request", "start.ack").await;
    println!("minio_restarted=true");

    let recovered_initiate = client
        .post(format!("{base}/v1/object/multipart/initiate"))
        .bearer_auth(&token_a)
        .json(&object_request(
            "message",
            "fault-during-outage.bin",
            1024,
            None,
            "fault-during-outage-1",
        ))
        .send()
        .await
        .expect("initiate after restart");
    expect_json(recovered_initiate, StatusCode::CREATED).await;

    let recovered_complete = client
        .post(format!("{base}/v1/object/multipart/complete"))
        .bearer_auth(&token_a)
        .json(&json!({
            "upload_id": complete_upload,
            "parts": [{"part_number": 1, "etag": complete_etag}]
        }))
        .send()
        .await
        .expect("complete after restart");
    let recovered_complete = expect_json(recovered_complete, StatusCode::OK).await;
    assert_eq!(recovered_complete["id"], complete_file.to_string());
    let complete_content = content_get(&client, &base, Some(&token_a), complete_file)
        .await
        .bytes()
        .await
        .expect("completed bytes");
    assert_eq!(complete_content.as_ref(), png.as_slice());

    let recovered_form = client
        .post(format!("{base}/v1/object/form/complete"))
        .bearer_auth(&token_a)
        .json(&json!({"upload_id": form_upload}))
        .send()
        .await
        .expect("form complete after restart");
    let recovered_form = expect_json(recovered_form, StatusCode::OK).await;
    assert_eq!(recovered_form["id"], form_file.to_string());
    let form_content = content_get(&client, &base, Some(&token_a), form_file)
        .await
        .bytes()
        .await
        .expect("form bytes");
    assert_eq!(form_content.as_ref(), form_png.as_slice());

    let recovered_abort = client
        .delete(format!("{base}/v1/object/uploads/{cancel_upload}"))
        .bearer_auth(&token_a)
        .send()
        .await
        .expect("abort after restart");
    assert_eq!(recovered_abort.status(), StatusCode::NO_CONTENT);
    let aborted = client
        .get(format!("{base}/v1/object/uploads/{cancel_upload}"))
        .bearer_auth(&token_a)
        .send()
        .await
        .expect("aborted state");
    let aborted = expect_json(aborted, StatusCode::OK).await;
    assert_eq!(aborted["state"], "aborted");
    let s3 = S3Client::new(&common::test_s3()).expect("real S3 control client");
    assert_eq!(
        s3.list_parts(&objects::staging_key(cancel_file), &cancel_storage)
            .await
            .unwrap_err(),
        S3Error::NoSuchUpload,
        "real cancellation must remove the MinIO multipart upload"
    );

    let retried_gc = worker::gc_cycle(&pool, &store, &worker_config()).await;
    println!(
        "minio_up_sessions_expired={} sessions_deferred={}",
        retried_gc.sessions_expired, retried_gc.sessions_deferred
    );
    assert!(retried_gc.sessions_expired >= 1, "retry GC: {retried_gc:?}");
    assert_eq!(retried_gc.sessions_deferred, 0);
    assert_eq!(
        store::get_upload_session(&pool, expiry_upload)
            .await
            .unwrap()
            .expect("expiry session after retry")
            .state,
        "expired"
    );
    assert_eq!(
        s3.list_parts(&objects::staging_key(expiry_file), &expiry_storage)
            .await
            .unwrap_err(),
        S3Error::NoSuchUpload,
        "real expiry cleanup must abort the MinIO multipart upload"
    );

    let recovered_content = content_get(&client, &base, Some(&token_a), ready_file).await;
    assert_eq!(recovered_content.status(), StatusCode::OK);
    assert_eq!(
        recovered_content
            .bytes()
            .await
            .expect("ready content bytes")
            .as_ref(),
        png.as_slice()
    );

    // Repeat the denial checks after recovery. Any 2xx would be a real
    // unauthorized success and fails the test.
    record_denied(
        content_get(&client, &base, Some(&token_b), ready_file).await,
        StatusCode::NOT_FOUND,
        "file_not_found",
        &mut denied,
    )
    .await;
    record_denied(
        content_get(&client, &base, None, ready_file).await,
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        &mut denied,
    )
    .await;
    record_denied(
        client
            .get(format!("{base}/v1/object/uploads/{cancel_upload}"))
            .bearer_auth(&token_b)
            .send()
            .await
            .expect("other user aborted state"),
        StatusCode::NOT_FOUND,
        "upload_not_found",
        &mut denied,
    )
    .await;
    assert!(
        denied.iter().all(|status| !status.is_success()),
        "all unauthorized attempts must be non-success: {denied:?}"
    );
    let unauthorized_successes = denied.iter().filter(|status| status.is_success()).count();
    println!(
        "unauthorized_denied_requests={} unauthorized_successes={}",
        denied.len(),
        unauthorized_successes
    );
    assert_eq!(unauthorized_successes, 0);
    println!("minio_outage_cycle=recovered");
    println!("minio_fault_matrix_real=true");

    server.abort();
    let _ = server.await;
    cleanup_owner(&pool, &store, user_a).await;
    pool.close().await;
}
