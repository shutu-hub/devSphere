#![cfg(feature = "integration")]

mod common;

use reqwest::{
    header::{CONTENT_TYPE, LOCATION},
    Client, StatusCode,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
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
    format!("objau{prefix}{millis}{sequence}")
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

async fn login_user(
    client: &Client,
    identity_base: &str,
    username: &str,
    password: &str,
) -> (String, SnowflakeId) {
    let login = client
        .post(format!("{identity_base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "object-auth-http-test", "platform": "test"}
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
    (token, user_id)
}

async fn register_and_login(
    client: &Client,
    identity_base: &str,
    username: &str,
) -> (String, SnowflakeId) {
    let password = "Object-Authorization-Password-1";
    let register = client
        .post(format!("{identity_base}/v1/auth/register"))
        .json(&json!({"username": username, "password": password}))
        .send()
        .await
        .expect("real Identity register request");
    let registered = expect_json(register, StatusCode::CREATED).await;
    let (token, user_id) = login_user(client, identity_base, username, password).await;
    assert_eq!(registered["user"]["id"], user_id.to_string());
    (token, user_id)
}

async fn post_form(
    client: &Client,
    url: &str,
    fields: &BTreeMap<String, String>,
    bytes: &[u8],
    filename: &str,
) -> reqwest::Response {
    let boundary = "----syncwave-auth-http-form-boundary";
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
async fn revoked_identity_session_denies_new_object_access_but_already_issued_url_has_its_short_ttl(
) {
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

    let username = unique_username("a");
    let password = "Object-Authorization-Password-1";
    let (token_a, user_a) = register_and_login(&client, &identity_base, &username).await;
    let (token_b, user_b) =
        register_and_login(&client, &identity_base, &unique_username("b")).await;

    expect_error(
        client
            .post(format!("{base}/v1/object/access-url"))
            .json(&json!({"file_id": "1"}))
            .send()
            .await
            .unwrap(),
        StatusCode::UNAUTHORIZED,
        "unauthorized",
    )
    .await;

    // Create one ready object via the real form policy route.
    let png = common::png_bytes(64, 48);
    let form_init = expect_json(
        client
            .post(format!("{base}/v1/object/form/initiate"))
            .bearer_auth(&token_a)
            .json(&json!({
                "purpose": "message",
                "name": "auth-http.png",
                "size": png.len(),
                "content_type": "image/png",
                "idempotency_key": "auth-http-revoked"
            }))
            .send()
            .await
            .unwrap(),
        StatusCode::CREATED,
    )
    .await;
    let upload_id = form_init["upload_id"].as_str().unwrap().to_string();
    let mut fields = BTreeMap::new();
    for (name, value) in form_init["fields"].as_object().expect("form fields") {
        fields.insert(name.clone(), value.as_str().unwrap().to_string());
    }
    let form_response = post_form(
        &client,
        form_init["url"].as_str().unwrap(),
        &fields,
        &png,
        "auth-http.png",
    )
    .await;
    assert!(
        form_response.status().is_success(),
        "form upload status {}",
        form_response.status()
    );
    let completed = expect_json(
        client
            .post(format!("{base}/v1/object/form/complete"))
            .bearer_auth(&token_a)
            .json(&json!({"upload_id": upload_id}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    let file_id = completed["id"].as_str().unwrap().to_string();

    let access = expect_json(
        client
            .post(format!("{base}/v1/object/access-url"))
            .bearer_auth(&token_a)
            .json(&json!({"file_id": file_id}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    let issued_url = access["url"].as_str().expect("access URL").to_string();
    let issued_url_fetch = client
        .get(&issued_url)
        .send()
        .await
        .expect("fetch before revoke")
        .bytes()
        .await
        .expect("issued bytes");
    assert_eq!(issued_url_fetch, png);

    let redirect = client
        .get(format!("{base}/v1/object/redirect/{file_id}"))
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
    assert!(
        redirect.headers().get(LOCATION).is_some(),
        "authorized redirect has a Location"
    );

    // An unrelated user without a grant gets no URL and no redirect Location.
    expect_error(
        client
            .post(format!("{base}/v1/object/access-url"))
            .bearer_auth(&token_b)
            .json(&json!({"file_id": file_id}))
            .send()
            .await
            .unwrap(),
        StatusCode::NOT_FOUND,
        "file_not_found",
    )
    .await;
    let denied_redirect = client
        .get(format!("{base}/v1/object/redirect/{file_id}"))
        .bearer_auth(&token_b)
        .send()
        .await
        .unwrap();
    assert_eq!(denied_redirect.status(), StatusCode::NOT_FOUND);
    assert!(
        denied_redirect.headers().get(LOCATION).is_none(),
        "denied redirect must not leak a Location"
    );

    // Revoke the Identity session through the real Identity endpoint.
    let logout = client
        .post(format!("{identity_base}/v1/auth/logout"))
        .bearer_auth(&token_a)
        .send()
        .await
        .expect("real Identity logout");
    assert!(
        logout.status().is_success(),
        "logout status {}",
        logout.status()
    );
    let logout_body = logout.text().await.unwrap_or_default();
    assert!(
        !logout_body.contains(&token_a),
        "logout response must not echo the access token"
    );

    // Any new authenticated object request with the revoked session is denied.
    expect_error(
        client
            .post(format!("{base}/v1/object/access-url"))
            .bearer_auth(&token_a)
            .json(&json!({"file_id": file_id}))
            .send()
            .await
            .unwrap(),
        StatusCode::UNAUTHORIZED,
        "unauthorized",
    )
    .await;
    let revoked_redirect = client
        .get(format!("{base}/v1/object/redirect/{file_id}"))
        .bearer_auth(&token_a)
        .send()
        .await
        .unwrap();
    assert_eq!(revoked_redirect.status(), StatusCode::UNAUTHORIZED);
    assert!(revoked_redirect.headers().get(LOCATION).is_none());
    expect_error(
        client
            .get(format!("{base}/v1/object/uploads/{upload_id}"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap(),
        StatusCode::UNAUTHORIZED,
        "unauthorized",
    )
    .await;
    expect_error(
        client
            .get(format!("{base}/v1/object/part-limit?purpose=message"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap(),
        StatusCode::UNAUTHORIZED,
        "unauthorized",
    )
    .await;

    // A URL that was already issued stays usable only for its short TTL.
    let after_revoke = client
        .get(&issued_url)
        .send()
        .await
        .expect("fetch old URL after revoke");
    assert!(
        after_revoke.status().is_success(),
        "already-issued short URL status {}",
        after_revoke.status()
    );

    // A fresh login gets a new session and normal owner access again.
    let (new_token, new_user) = login_user(&client, &identity_base, &username, password).await;
    assert_eq!(new_user, user_a);
    let refreshed = expect_json(
        client
            .post(format!("{base}/v1/object/access-url"))
            .bearer_auth(&new_token)
            .json(&json!({"file_id": file_id}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert!(refreshed["url"].as_str().is_some());

    cleanup_owner(&pool, &store, user_a).await;
    cleanup_owner(&pool, &store, user_b).await;
    server.abort();
}
