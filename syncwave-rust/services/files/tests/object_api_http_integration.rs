#![cfg(feature = "integration")]

mod common;

use reqwest::{
    header::{CONTENT_TYPE, ETAG, LOCATION},
    Client, StatusCode,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use syncwave_files::{
    grants::{sign_grant, GrantClaims},
    objects, store,
};
use syncwave_platform::id::SnowflakeId;

static USER_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn http() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("test HTTP client")
}

fn unique_username(prefix: &str) -> String {
    let sequence = USER_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis()
        % 10_000_000_000;
    format!("obj{prefix}{millis}{sequence}")
}

fn token_session_id(token: &str) -> SnowflakeId {
    token
        .split('.')
        .nth(1)
        .expect("token session segment")
        .parse()
        .expect("decimal snowflake session id")
}

async fn expect_json(response: reqwest::Response, expected: StatusCode) -> Value {
    let status = response.status();
    let body = response.text().await.expect("response body");
    assert_eq!(status, expected, "body={body}");
    serde_json::from_str(&body).expect("JSON response")
}

async fn expect_error(response: reqwest::Response, expected: StatusCode, code: &str) {
    let body = expect_json(response, expected).await;
    assert_eq!(body["error"]["code"], code, "error body={body}");
}

async fn register_and_login(
    client: &Client,
    identity_base: &str,
    username: &str,
) -> (String, SnowflakeId) {
    let password = "Object-Api-Http-Password-1";
    let register = client
        .post(format!("{identity_base}/v1/auth/register"))
        .json(&json!({"username": username, "password": password}))
        .send()
        .await
        .expect("real Identity register request");
    let registered = expect_json(register, StatusCode::CREATED).await;
    let login = client
        .post(format!("{identity_base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "object-http-test", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login request");
    let logged_in = expect_json(login, StatusCode::OK).await;
    let token = logged_in["access_token"]
        .as_str()
        .expect("access token")
        .to_string();
    let user_id = logged_in["user"]["id"]
        .as_str()
        .expect("user id")
        .parse::<SnowflakeId>()
        .expect("decimal user id");
    assert_eq!(registered["user"]["id"], logged_in["user"]["id"]);
    (token, user_id)
}

async fn post_form(
    client: &Client,
    url: &str,
    fields: &BTreeMap<String, String>,
    bytes: &[u8],
    filename: &str,
) -> reqwest::Response {
    let boundary = "----syncwave-http-object-upload-boundary";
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

#[tokio::test]
async fn object_http_routes_use_real_identity_postgres_and_minio() {
    let pool = common::test_pool().await;
    let store = common::test_store();
    let identity_base = common::required_env("SYNCWAVE_TEST_FILES_IDENTITY_INTERNAL_URL");
    let client = http();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind Files HTTP");
    let address = listener.local_addr().expect("Files HTTP address");
    let app = syncwave_files::router_for_service(common::test_service(pool.clone()).await);
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("Files HTTP server");
    });
    let base = format!("http://127.0.0.1:{}", address.port());

    let (token_a, user_a) =
        register_and_login(&client, &identity_base, &unique_username("a")).await;
    let (token_b, user_b) =
        register_and_login(&client, &identity_base, &unique_username("b")).await;

    let unauthenticated = client
        .get(format!("{base}/v1/object/part-limit?purpose=message"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);

    let limit = expect_json(
        client
            .get(format!("{base}/v1/object/part-limit?purpose=message"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(limit["purpose"], "message");
    assert_eq!(limit["max_file_bytes"], 25 * 1024 * 1024);
    assert_eq!(limit["min_part_size"], 5 * 1024 * 1024);
    assert_eq!(limit["max_parts"], 5);
    expect_error(
        client
            .get(format!("{base}/v1/object/part-limit?purpose=audio"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap(),
        StatusCode::BAD_REQUEST,
        "invalid_purpose",
    )
    .await;
    expect_error(
        client
            .get(format!(
                "{base}/v1/object/part-limit?purpose=message&extra=1"
            ))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap(),
        StatusCode::BAD_REQUEST,
        "invalid_request",
    )
    .await;

    let size = expect_json(
        client
            .post(format!("{base}/v1/object/part-size"))
            .bearer_auth(&token_a)
            .json(&json!({"purpose": "message", "size": 6291456}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(size["part_size"], 5 * 1024 * 1024);
    assert_eq!(size["part_count"], 2);
    assert_eq!(size["max_file_bytes"], 25 * 1024 * 1024);

    let png = common::png_bytes(300, 180);
    let multipart_request = json!({
        "purpose": "message",
        "name": "http.png",
        "size": png.len(),
        "content_type": "image/png",
        "idempotency_key": "http-mp-1"
    });
    let initiated = expect_json(
        client
            .post(format!("{base}/v1/object/multipart/initiate"))
            .bearer_auth(&token_a)
            .json(&multipart_request)
            .send()
            .await
            .unwrap(),
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(initiated["mode"], "multipart");
    assert_eq!(initiated["state"], "open");
    assert_eq!(initiated["part_count"], 1);
    let upload_id = initiated["upload_id"].as_str().unwrap().to_string();
    let file_id = initiated["file_id"].as_str().unwrap().to_string();
    expect_error(
        client
            .post(format!("{base}/v1/object/multipart/initiate"))
            .bearer_auth(&token_a)
            .json(&json!({
                "purpose": "message",
                "name": "x.png",
                "size": 1,
                "idempotency_key": "http-unknown-1",
                "urlPrefix": "http://evil"
            }))
            .send()
            .await
            .unwrap(),
        StatusCode::BAD_REQUEST,
        "invalid_request",
    )
    .await;
    let signed = expect_json(
        client
            .post(format!("{base}/v1/object/multipart/sign"))
            .bearer_auth(&token_a)
            .json(&json!({"upload_id": upload_id, "part_numbers": [1]}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    let part_url = signed["parts"][0]["url"].as_str().unwrap().to_string();
    let part_response = client
        .put(&part_url)
        .body(png.clone())
        .send()
        .await
        .expect("real MinIO part upload");
    assert!(part_response.status().is_success());
    let part_etag = part_response
        .headers()
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .expect("part ETag")
        .to_string();

    // A fresh real router/service instance is the process-restart boundary.
    let listener_restarted = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind restarted Files HTTP");
    let restarted_address = listener_restarted.local_addr().expect("restarted address");
    let restarted_app =
        syncwave_files::router_for_service(common::test_service(pool.clone()).await);
    let restarted = tokio::spawn(async move {
        axum::serve(listener_restarted, restarted_app)
            .await
            .expect("restarted Files HTTP server");
    });
    let restarted_base = format!("http://127.0.0.1:{}", restarted_address.port());
    let state = expect_json(
        client
            .get(format!("{restarted_base}/v1/object/uploads/{upload_id}"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(state["state"], "open");
    assert_eq!(state["upload_id"], upload_id);
    let complete_body = json!({
        "upload_id": upload_id,
        "parts": [{"part_number": 1, "etag": part_etag}]
    });
    let completed = expect_json(
        client
            .post(format!("{restarted_base}/v1/object/multipart/complete"))
            .bearer_auth(&token_a)
            .json(&complete_body)
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(completed["id"], file_id);
    assert_eq!(completed["name"], "http.png");
    assert_eq!(completed["content_type"], "image/png");
    assert_eq!(completed["size"], png.len());
    assert_eq!(completed["has_thumbnail"], true);
    let repeated = expect_json(
        client
            .post(format!("{base}/v1/object/multipart/complete"))
            .bearer_auth(&token_a)
            .json(&complete_body)
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(repeated, completed);
    expect_error(
        client
            .get(format!("{base}/v1/object/uploads/{upload_id}"))
            .bearer_auth(&token_b)
            .send()
            .await
            .unwrap(),
        StatusCode::NOT_FOUND,
        "upload_not_found",
    )
    .await;

    let abort_request = json!({
        "purpose": "message",
        "name": "abort.bin",
        "size": 10,
        "idempotency_key": "http-abort-1"
    });
    let abort_init = expect_json(
        client
            .post(format!("{base}/v1/object/multipart/initiate"))
            .bearer_auth(&token_a)
            .json(&abort_request)
            .send()
            .await
            .unwrap(),
        StatusCode::CREATED,
    )
    .await;
    let abort_upload = abort_init["upload_id"].as_str().unwrap();
    assert_eq!(
        client
            .delete(format!("{base}/v1/object/uploads/{abort_upload}"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        client
            .delete(format!("{base}/v1/object/uploads/{abort_upload}"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );

    let form_png = common::png_bytes(280, 140);
    let form_request = json!({
        "purpose": "message",
        "name": "http-form.png",
        "size": form_png.len(),
        "content_type": "image/png",
        "idempotency_key": "http-form-1"
    });
    let form_init = expect_json(
        client
            .post(format!("{base}/v1/object/form/initiate"))
            .bearer_auth(&token_a)
            .json(&form_request)
            .send()
            .await
            .unwrap(),
        StatusCode::CREATED,
    )
    .await;
    let form_upload = form_init["upload_id"].as_str().unwrap().to_string();
    let mut fields = BTreeMap::new();
    for (name, value) in form_init["fields"].as_object().expect("form fields") {
        fields.insert(name.clone(), value.as_str().unwrap().to_string());
    }
    let form_response = post_form(
        &client,
        form_init["url"].as_str().unwrap(),
        &fields,
        &form_png,
        "http-form.png",
    )
    .await;
    assert!(
        matches!(
            form_response.status(),
            StatusCode::NO_CONTENT | StatusCode::CREATED | StatusCode::OK
        ),
        "form upload status {}",
        form_response.status()
    );
    let form_completed = expect_json(
        client
            .post(format!("{base}/v1/object/form/complete"))
            .bearer_auth(&token_a)
            .json(&json!({"upload_id": form_upload}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(form_completed["content_type"], "image/png");
    assert_eq!(form_completed["has_thumbnail"], true);
    let form_file_id = form_completed["id"].as_str().unwrap().to_string();

    let access = expect_json(
        client
            .post(format!("{base}/v1/object/access-url"))
            .bearer_auth(&token_a)
            .json(&json!({"file_id": form_file_id}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(access["variant"], "original");
    let original = client
        .get(access["url"].as_str().unwrap())
        .send()
        .await
        .expect("real access URL")
        .bytes()
        .await
        .expect("original bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&original)),
        hex::encode(Sha256::digest(&form_png))
    );
    let redirect = client
        .get(format!("{base}/v1/object/redirect/{form_file_id}"))
        .bearer_auth(&token_a)
        .send()
        .await
        .unwrap();
    assert_eq!(redirect.status(), StatusCode::FOUND);
    assert_eq!(
        redirect
            .headers()
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
    let location = redirect
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("redirect Location")
        .to_string();
    let redirected = client
        .get(&location)
        .send()
        .await
        .expect("redirected object GET")
        .bytes()
        .await
        .expect("redirected bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&redirected)),
        hex::encode(Sha256::digest(&form_png))
    );
    expect_error(
        client
            .post(format!("{base}/v1/object/access-url"))
            .bearer_auth(&token_b)
            .json(&json!({"file_id": form_file_id}))
            .send()
            .await
            .unwrap(),
        StatusCode::NOT_FOUND,
        "file_not_found",
    )
    .await;
    let file_id_snowflake: SnowflakeId = form_file_id.parse().expect("form file id");
    let now = chrono::Utc::now().timestamp();
    let grant = sign_grant(
        &common::required_env("SYNCWAVE_TEST_FILES_READ_GRANT_SECRET"),
        &GrantClaims {
            v: 1,
            iss: "collaboration".to_string(),
            aud: "files".to_string(),
            sub: user_b,
            sid: token_session_id(&token_b),
            fid: file_id_snowflake,
            purpose: "message".to_string(),
            iat: now,
            exp: now + 30,
            jti: None,
        },
    );
    let granted = expect_json(
        client
            .post(format!("{base}/v1/object/access-url"))
            .bearer_auth(&token_b)
            .header("x-syncwave-file-grant", &grant)
            .json(&json!({"file_id": form_file_id, "variant": "original"}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    let granted_bytes = client
        .get(granted["url"].as_str().unwrap())
        .send()
        .await
        .expect("granted access URL GET")
        .bytes()
        .await
        .expect("granted bytes");
    assert_eq!(
        hex::encode(Sha256::digest(&granted_bytes)),
        hex::encode(Sha256::digest(&form_png))
    );
    expect_error(
        client
            .get(format!(
                "{base}/v1/object/redirect/{form_file_id}?variant=video"
            ))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap(),
        StatusCode::BAD_REQUEST,
        "invalid_request",
    )
    .await;

    let file_row = store::get_file(
        &pool,
        file_id.parse::<SnowflakeId>().expect("multipart file id"),
    )
    .await
    .unwrap()
    .expect("multipart file row");
    assert_eq!(file_row.state, "ready");
    assert!(
        objects::object_size(store.as_ref(), &objects::original_path(file_row.id))
            .await
            .unwrap()
            .is_some()
    );

    cleanup_owner(&pool, &store, user_a).await;
    cleanup_owner(&pool, &store, user_b).await;
    server.abort();
    restarted.abort();
}
