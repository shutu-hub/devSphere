#![allow(dead_code)]
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::Utc;
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use std::{env, time::Duration};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};

pub fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing real Social test environment: {name}"))
}

pub fn optional(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

pub fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

pub fn http() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(15))
        .build()
        .expect("http client")
}

pub fn social_base() -> String {
    required("SYNCWAVE_TEST_SOCIAL_INTERNAL_URL")
}

pub fn identity_base() -> String {
    required("SYNCWAVE_TEST_SOCIAL_IDENTITY_INTERNAL_URL")
}

pub fn collaboration_base() -> String {
    required("SYNCWAVE_TEST_SOCIAL_COLLABORATION_INTERNAL_URL")
}

pub fn files_base() -> String {
    required("SYNCWAVE_TEST_SOCIAL_FILES_INTERNAL_URL")
}

pub fn snowflake(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake string")
        .parse()
        .expect("valid snowflake id")
}

pub async fn call(
    http: &Client,
    base: &str,
    method: Method,
    path: &str,
    bearer: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = http.request(method, format!("{base}{path}"));
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("real HTTP request");
    let status = response.status();
    let text = response.text().await.expect("response body");
    let value = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    };
    (status, value)
}

pub async fn register_user(http: &Client, prefix: &str) -> (SnowflakeId, String) {
    let username = unique(prefix);
    let password = "social integration password";
    let (status, _) = call(
        http,
        &identity_base(),
        Method::POST,
        "/v1/auth/register",
        None,
        Some(json!({"username": username, "password": password})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "register new user");
    let (status, body) = call(
        http,
        &identity_base(),
        Method::POST,
        "/v1/auth/login",
        None,
        Some(json!({
            "username": username,
            "password": password,
            "device": {"name": "social integration", "platform": "test"}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login new user");
    let user_id = snowflake(&body["user"]["id"]);
    let token = body["access_token"]
        .as_str()
        .expect("access token")
        .to_string();
    (user_id, token)
}

pub async fn make_friends(
    http: &Client,
    requester_token: &str,
    target_token: &str,
    target_id: SnowflakeId,
) {
    let (status, created) = call(
        http,
        &collaboration_base(),
        Method::POST,
        "/v1/contacts/requests",
        Some(requester_token),
        Some(json!({"target_id": target_id})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create friend request: {created}"
    );
    let request_id = snowflake(&created["request"]["id"]);
    let (status, accepted) = call(
        http,
        &collaboration_base(),
        Method::POST,
        &format!("/v1/contacts/requests/{request_id}/accept"),
        Some(target_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept friend request: {accepted}");
}

pub fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb([17, 34, 51])));
    let mut cursor = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut cursor, ImageFormat::Png)
        .expect("png encode");
    cursor.into_inner()
}

pub async fn upload_moment_image(http: &Client, bearer: &str, bytes: Vec<u8>) -> SnowflakeId {
    let (status, body) = upload_file(http, bearer, "moment", "moment.png", bytes).await;
    assert_eq!(status, StatusCode::CREATED, "Files upload status: {body}");
    snowflake(&body["id"])
}

pub async fn upload_file(
    http: &Client,
    bearer: &str,
    purpose: &str,
    name: &str,
    bytes: Vec<u8>,
) -> (StatusCode, Value) {
    let response = http
        .post(format!("{}/v1/files", files_base()))
        .bearer_auth(bearer)
        .header("X-Syncwave-Purpose", purpose)
        .header("X-Syncwave-Filename", name)
        .body(bytes)
        .send()
        .await
        .expect("Files upload");
    let status = response.status();
    let body = response.json().await.unwrap_or(Value::Null);
    (status, body)
}

pub fn decode_grant_payload(grant: &str) -> Value {
    let mut parts = grant.split('.');
    assert_eq!(parts.next(), Some("v1"));
    let payload = parts.next().expect("payload");
    let signature = parts.next().expect("signature");
    assert!(parts.next().is_none());
    assert_eq!(
        URL_SAFE_NO_PAD
            .decode(signature)
            .expect("signature bytes")
            .len(),
        32
    );
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).expect("payload bytes"))
        .expect("payload json")
}

pub fn now_epoch() -> i64 {
    Utc::now().timestamp()
}
