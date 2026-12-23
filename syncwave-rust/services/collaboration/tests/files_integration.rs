use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine as _,
};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{sync::Arc, time::Duration as StdDuration};
use syncwave_collaboration::{
    build_router_with_generator, build_router_with_generator_and_files_url,
};
use syncwave_platform::{
    health::Dependencies,
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
};
use tower::ServiceExt;

type HmacSha256 = Hmac<Sha256>;

// Deterministic 1x1 RGB PNG (see evidence scripts/gen_png_fixture.py).
const PNG_1X1_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing real test environment: {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn test_generator(instance_id: u16) -> IdGenerator {
    IdGenerator::new(IdNamespace::Test, instance_id).expect("explicit test id generator")
}

fn next_test_id(instance_id: u16) -> SnowflakeId {
    test_generator(instance_id)
        .next()
        .expect("test snowflake id")
}

async fn test_app(instance_id: u16) -> (Router, Arc<Dependencies>) {
    build_router_with_generator(test_generator(instance_id))
        .await
        .expect("real Collaboration assembly must succeed")
}

async fn test_app_with_files_url(
    instance_id: u16,
    files_internal_url: &str,
) -> (Router, Arc<Dependencies>) {
    build_router_with_generator_and_files_url(
        test_generator(instance_id),
        files_internal_url.to_string(),
    )
    .await
    .expect("real Collaboration assembly with Files URL override must succeed")
}

async fn db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(StdDuration::from_secs(5))
        .connect(&env("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("inspect through real collaboration runtime PostgreSQL role")
}

async fn files_db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(StdDuration::from_secs(5))
        .connect(&env("SYNCWAVE_TEST_FILES_POSTGRES_URL"))
        .await
        .expect("inspect through real files runtime PostgreSQL role")
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    bearer: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri);
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(token) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(match body {
            Some(value) => Body::from(value.to_string()),
            None => Body::empty(),
        })
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

async fn call_raw(
    app: &Router,
    method: &str,
    uri: &str,
    bearer: Option<&str>,
    body: &str,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = builder.body(Body::from(body.to_string())).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

async fn identity_user(prefix: &str) -> (SnowflakeId, String) {
    let base = env("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let client = reqwest::Client::new();
    let username = unique(prefix);
    let password = "correct horse battery";
    let register = client
        .post(format!("{base}/v1/auth/register"))
        .json(&json!({"username": username, "password": password}))
        .send()
        .await
        .expect("real Identity register");
    assert_eq!(register.status(), reqwest::StatusCode::CREATED);
    let login = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "Files integration", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
    assert_eq!(login.status(), reqwest::StatusCode::OK);
    let body: Value = login.json().await.unwrap();
    let user_id = body["user"]["id"]
        .as_str()
        .expect("snowflake user id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake user id");
    (user_id, body["access_token"].as_str().unwrap().to_string())
}

fn snowflake_id(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake id")
}

async fn make_friends(
    app: &Router,
    requester_token: &str,
    target_token: &str,
    target_id: SnowflakeId,
) {
    let (status, body) = call(
        app,
        "POST",
        "/v1/contacts/requests",
        Some(requester_token),
        &[],
        Some(json!({"target_id": target_id})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "friend request: {body}");
    let request_id = body["request"]["id"].as_str().expect("request id");
    let (status, accepted) = call(
        app,
        "POST",
        &format!("/v1/contacts/requests/{request_id}/accept"),
        Some(target_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept request: {accepted}");
    assert_eq!(accepted["friendship_created"], true);
}

async fn create_group(
    app: &Router,
    token: &str,
    name: &str,
    members: &[SnowflakeId],
) -> SnowflakeId {
    let (status, body) = call(
        app,
        "POST",
        "/v1/rooms",
        Some(token),
        &[],
        Some(json!({"type": "group", "name": name, "member_ids": members})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create group: {body}");
    snowflake_id(&body["id"])
}

async fn create_direct(app: &Router, token: &str, peer: SnowflakeId) -> SnowflakeId {
    let (status, body) = call(
        app,
        "POST",
        "/v1/rooms",
        Some(token),
        &[],
        Some(json!({"type": "direct", "member_ids": [peer]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create direct: {body}");
    snowflake_id(&body["id"])
}

async fn send_message(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
    content_type: &str,
    content: &str,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(token),
        &[],
        Some(json!({
            "client_msg_id": client_msg_id,
            "content_type": content_type,
            "content": content
        })),
    )
    .await
}

fn file_content(file_id: SnowflakeId) -> String {
    format!("{{\"file_id\":\"{file_id}\"}}")
}

fn png_bytes() -> Vec<u8> {
    STANDARD.decode(PNG_1X1_BASE64).expect("PNG fixture base64")
}

async fn upload_file(token: &str, purpose: &str, name: &str, bytes: &[u8]) -> (u16, Value) {
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let client = reqwest::Client::builder()
        .timeout(StdDuration::from_secs(20))
        .no_proxy()
        .build()
        .expect("http client");
    let response = client
        .post(format!("{base}/v1/files"))
        .bearer_auth(token)
        .header("x-syncwave-purpose", purpose)
        .header("x-syncwave-filename", name)
        .header("content-length", bytes.len().to_string())
        .header("content-type", "application/octet-stream")
        .body(bytes.to_vec())
        .send()
        .await
        .expect("real Files upload request");
    let status = response.status().as_u16();
    let value: Value = response.json().await.unwrap_or(Value::Null);
    (status, value)
}

async fn upload_ready(token: &str, purpose: &str, name: &str, bytes: &[u8]) -> SnowflakeId {
    let (status, view) = upload_file(token, purpose, name, bytes).await;
    assert_eq!(status, 201, "Files upload must succeed: {view}");
    snowflake_id(&view["id"])
}

async fn files_metadata(token: &str, items: Value) -> (u16, Value) {
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let client = reqwest::Client::builder()
        .timeout(StdDuration::from_secs(10))
        .no_proxy()
        .build()
        .expect("http client");
    let response = client
        .post(format!("{base}/v1/files/metadata"))
        .bearer_auth(token)
        .json(&json!({ "items": items }))
        .send()
        .await
        .expect("real Files metadata request");
    let status = response.status().as_u16();
    let value: Value = response.json().await.unwrap_or(Value::Null);
    (status, value)
}

async fn files_single(token: &str, file_id: SnowflakeId, grant: Option<&str>) -> (u16, Value) {
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let client = reqwest::Client::builder()
        .timeout(StdDuration::from_secs(10))
        .no_proxy()
        .build()
        .expect("http client");
    let mut builder = client
        .get(format!("{base}/v1/files/{file_id}"))
        .bearer_auth(token);
    if let Some(grant) = grant {
        builder = builder.header("x-syncwave-file-grant", grant);
    }
    let response = builder.send().await.expect("real Files read request");
    let status = response.status().as_u16();
    let value: Value = response.json().await.unwrap_or(Value::Null);
    (status, value)
}

fn verify_grant_claims(grant: &str) -> Value {
    let secret = env("SYNCWAVE_FILES_READ_GRANT_SECRET");
    let mut parts = grant.split('.');
    assert_eq!(parts.next(), Some("v1"), "grant version prefix");
    let payload_b64 = parts.next().expect("grant payload");
    let signature_b64 = parts.next().expect("grant signature");
    assert!(parts.next().is_none(), "grant has three dot parts");
    let payload = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .expect("payload base64url");
    let signature = URL_SAFE_NO_PAD
        .decode(signature_b64)
        .expect("signature base64url");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(&payload);
    assert_eq!(
        mac.finalize().into_bytes().as_slice(),
        signature.as_slice(),
        "Files grant HMAC must cover the raw decompressed payload bytes"
    );
    serde_json::from_slice(&payload).expect("grant claims json")
}

async fn grants(app: &Router, token: &str, items: Value) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/v1/file-grants",
        Some(token),
        &[],
        Some(json!({ "items": items })),
    )
    .await
}

fn message_grant_item(file_id: SnowflakeId, message_id: SnowflakeId) -> Value {
    json!({"file_id": file_id, "context": {"kind": "message", "message_id": message_id}})
}

fn avatar_grant_item(file_id: SnowflakeId, room_id: SnowflakeId) -> Value {
    json!({"file_id": file_id, "context": {"kind": "room_avatar", "room_id": room_id}})
}

async fn outbox_for_room(
    pool: &PgPool,
    room_id: SnowflakeId,
) -> Vec<(String, String, SnowflakeId, i64, Value)> {
    let room_text = room_id.to_string();
    sqlx::query_as(
        "SELECT event_type, aggregate_type, aggregate_id, aggregate_version, payload \
         FROM outbox_events \
         WHERE event_type IN ('message.created', 'message.updated', \
                              'file.reference.confirmed', 'file.reference.released', \
                              'file.scope.released') \
           AND (aggregate_id = $1 OR payload->>'scope_id' = $2 OR payload->>'room_id' = $2) \
         ORDER BY created_at, id",
    )
    .bind(room_id)
    .bind(room_text)
    .fetch_all(pool)
    .await
    .expect("outbox query")
}

async fn room_counters(pool: &PgPool, room_id: SnowflakeId) -> (i64, i64, i64, i64, DateTime<Utc>) {
    sqlx::query_as(
        "SELECT last_seq, last_change_seq, profile_version, acl_version, last_activity_at \
         FROM rooms WHERE id = $1",
    )
    .bind(room_id)
    .fetch_one(pool)
    .await
    .expect("room counters")
}

async fn membership_epoch(pool: &PgPool, room_id: SnowflakeId, user_id: SnowflakeId) -> i64 {
    sqlx::query_scalar(
        "SELECT membership_epoch FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("membership epoch")
}

#[tokio::test]
async fn file_message_content_validation_rejects_before_any_write() {
    let (app, deps) = test_app(6101).await;
    let pool = db().await;
    let (_a, a_token) = identity_user("fva").await;
    let (b, b_token) = identity_user("fvb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let room = create_group(&app, &a_token, "Validation group", &[b]).await;
    let room_text = room.to_string();
    let baseline: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM messages WHERE room_id = $1), \
                (SELECT count(*) FROM room_events WHERE room_id = $1), \
                (SELECT count(*) FROM outbox_events \
                  WHERE aggregate_id = $1 OR payload->>'room_id' = $2 \
                     OR payload->>'scope_id' = $2)",
    )
    .bind(room)
    .bind(&room_text)
    .fetch_one(&pool)
    .await
    .unwrap();

    let cases: Vec<(&str, String, &str, StatusCode)> = vec![
        (
            "application/json",
            "x".into(),
            "invalid_content_type",
            StatusCode::BAD_REQUEST,
        ),
        (
            "video/mp4",
            "x".into(),
            "invalid_content_type",
            StatusCode::BAD_REQUEST,
        ),
        (
            "IMAGE",
            "{}".into(),
            "invalid_content_type",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            String::new(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            "not json".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            "{}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            "{\"file_id\": \"123\"}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            "{\"file_id\":123}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            "{\"file_id\":\"123\",\"name\":\"a.png\"}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            "{\"file_id\":\"123\",\"size\":1}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            "{\"file_ids\":[\"123\"]}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "file",
            "{\"file_id\":[\"123\",\"456\"]}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "file",
            "{\"file_id\":\"0\"}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "file",
            "{\"file_id\":\"01\"}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "sticker",
            "{\"file_id\":\"123\",\"url\":\"https://example\"}".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "sticker",
            "[]".into(),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
        (
            "image",
            "x".repeat(8193),
            "invalid_content",
            StatusCode::BAD_REQUEST,
        ),
    ];
    for (index, (kind, content, code, expected_status)) in cases.iter().enumerate() {
        let key = format!("invalid-{index}");
        let (status, body) = send_message(&app, &a_token, room, &key, kind, content).await;
        assert_eq!(status, *expected_status, "case {index} ({kind}): {body}");
        assert_eq!(body["error"]["code"], *code, "case {index} ({kind})");
    }
    // Non-canonical variants of a valid snowflake id are rejected too.
    let valid_id = next_test_id(6102);
    for content in [
        format!("{{\"file_id\":\"{valid_id}\"}} "),
        format!("{{\"file_id\": \"{valid_id}\"}}"),
        format!("{{\"file_id\":\"{valid_id}\",\"file_id\":\"{valid_id}\"}}"),
    ] {
        let (status, body) =
            send_message(&app, &a_token, room, &unique("dup"), "image", &content).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{content}");
        assert_eq!(body["error"]["code"], "invalid_content");
    }
    // No message, room event or outbox row was created by any rejected request.
    let after: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM messages WHERE room_id = $1), \
                (SELECT count(*) FROM room_events WHERE room_id = $1), \
                (SELECT count(*) FROM outbox_events \
                  WHERE aggregate_id = $1 OR payload->>'room_id' = $2 \
                     OR payload->>'scope_id' = $2)",
    )
    .bind(room)
    .bind(&room_text)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        baseline, after,
        "invalid file content must have zero side effects"
    );

    // text/plain keeps its P1 behaviour, including its content-size error.
    let (status, ack) = send_message(&app, &a_token, room, "text-ok", "text/plain", "hello").await;
    assert_eq!(status, StatusCode::OK, "text: {ack}");
    assert_eq!(ack["room_seq"], 1);
    let (status, _) = send_message(
        &app,
        &a_token,
        room,
        "text-long",
        "text/plain",
        &"x".repeat(65_537),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let stored: (String, String, i32) = sqlx::query_as(
        "SELECT content_type, content, version FROM messages WHERE room_id = $1 AND room_seq = 1",
    )
    .bind(room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, ("text/plain".into(), "hello".into(), 1));

    // Unknown client_msg_id shape still uses invalid_request.
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/messages"),
        Some(&a_token),
        &[],
        Some(json!({"client_msg_id": "bad key", "content_type": "image", "content": file_content(valid_id)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_creation_accepts_real_avatar_and_profile_policies() {
    let (app, deps) = test_app(6161).await;
    let pool = db().await;
    let (a, a_token) = identity_user("cga").await;
    let (b, b_token) = identity_user("cgb").await;
    let (c, c_token) = identity_user("cgc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let avatar = upload_ready(&a_token, "room_avatar", "group-create.png", &png_bytes()).await;

    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Avatar policy group",
            "member_ids": [b, c],
            "avatar_file_id": avatar.to_string(),
            "announcement": "welcome",
            "introduction": "about",
            "ex": "ext",
            "need_verification": 2,
            "look_member_info": 1,
            "apply_member_friend": 1
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create avatar group: {created}"
    );
    let room_id = snowflake_id(&created["id"]);
    assert_eq!(created["avatar_file_id"], avatar.to_string());
    assert_eq!(created["owner_user_id"], a.to_string());
    assert_eq!(created["member_count"], 3);
    assert_eq!(created["introduction"], "about");
    assert_eq!(created["need_verification"], 2);
    assert_eq!(created["look_member_info"], 1);
    assert_eq!(created["apply_member_friend"], 1);
    assert_eq!(created["profile_version"], 1);

    let outbox = outbox_for_room(&pool, room_id).await;
    let confirmed = outbox
        .iter()
        .find(|(event_type, _, _, _, payload)| {
            event_type == "file.reference.confirmed"
                && payload["ref_type"] == "room_avatar"
                && payload["ref_version"] == 1
        })
        .expect("group creation must confirm the reserved avatar reference");
    let file_ids = confirmed.4["file_ids"].as_array().unwrap();
    assert!(file_ids
        .iter()
        .any(|file_id| file_id == &json!(avatar.to_string())));
    assert_eq!(confirmed.3, 1);

    let (status, member_grants) =
        grants(&app, &b_token, json!([avatar_grant_item(avatar, room_id)])).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "group avatar grant after creation: {member_grants}"
    );
    let grant_list = member_grants["grants"].as_array().unwrap();
    assert_eq!(grant_list.len(), 1);
    let grant = grant_list[0]["grant"].as_str().unwrap().to_string();
    let claims = verify_grant_claims(&grant);
    assert_eq!(claims["purpose"], "room_avatar");
    assert_eq!(claims["fid"], avatar.to_string());
    assert_eq!(claims["sub"], b.to_string());

    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn file_message_send_recall_grants_and_lifecycle_are_real() {
    let (app, deps) = test_app(6111).await;
    let pool = db().await;
    let fpool = files_db().await;
    let (_a, a_token) = identity_user("fma").await;
    let (b, b_token) = identity_user("fmb").await;
    let (c, c_token) = identity_user("fmc").await;
    let (_d, d_token) = identity_user("fmd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let room = create_group(&app, &a_token, "Files group", &[b, c]).await;

    let png = png_bytes();
    let (status, image_view) = upload_file(&b_token, "message", "pic.png", &png).await;
    assert_eq!(status, 201, "image upload: {image_view}");
    let image_file = snowflake_id(&image_view["id"]);
    assert_eq!(image_view["content_type"], "image/png");
    assert_eq!(image_view["width"], 1);
    assert_eq!(image_view["height"], 1);
    assert!(image_view.get("url").is_none());
    assert!(image_view.get("owner_id").is_none());
    let (status, doc_view) = upload_file(&b_token, "message", "note.txt", b"hello file").await;
    assert_eq!(status, 201, "doc upload: {doc_view}");
    let doc_file = snowflake_id(&doc_view["id"]);
    assert_eq!(doc_view["content_type"], "application/octet-stream");
    assert!(doc_view["width"].is_null());
    let (status, sticker_view) = upload_file(&b_token, "sticker", "sticker.png", &png).await;
    assert_eq!(status, 201, "sticker upload: {sticker_view}");
    let sticker_file = snowflake_id(&sticker_view["id"]);

    // --- image message send -------------------------------------------------
    let content = file_content(image_file);
    let (status, ack) = send_message(&app, &b_token, room, "img-1", "image", &content).await;
    assert_eq!(status, StatusCode::OK, "image send: {ack}");
    let message_id = snowflake_id(&ack["message_id"]);
    assert_eq!(ack["room_seq"], 1);
    let stored: (String, String, i32) =
        sqlx::query_as("SELECT content_type, content, version FROM messages WHERE id = $1")
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, ("image".into(), content.clone(), 1));

    // history, after_change, room summary/last_message and sync all expose only
    // the canonical content_type/content (no file metadata).
    let (status, history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room}/messages?limit=50"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "history: {history}");
    let item = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == message_id)
        .expect("image message in history");
    assert_eq!(item["content_type"], "image");
    assert_eq!(item["content"], content);
    for forbidden in [
        "name",
        "url",
        "thumb_url",
        "storage_key",
        "owner_id",
        "size",
        "width",
        "height",
        "duration_ms",
        "has_thumbnail",
    ] {
        assert!(
            item.get(forbidden).is_none(),
            "message must not carry {forbidden}"
        );
    }
    let change_token = history["change_token"].as_str().unwrap();
    let (status, changes) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room}/messages?after_change={change_token}&limit=50"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "after_change: {changes}");
    assert!(changes["items"].as_array().unwrap().is_empty());

    let (status, list) = call(
        &app,
        "GET",
        "/v1/rooms?limit=100",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "room list: {list}");
    let summary = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|room_item| snowflake_id(&room_item["id"]) == room)
        .expect("room in list");
    assert_eq!(summary["last_message"]["content_type"], "image");
    assert_eq!(summary["last_message"]["content"], content);
    assert!(
        summary["avatar_file_id"].is_null(),
        "new group has no avatar"
    );
    assert_eq!(summary["profile_version"], 1);
    for forbidden in [
        "name",
        "url",
        "storage_key",
        "size",
        "width",
        "height",
        "duration_ms",
        "has_thumbnail",
    ] {
        assert!(summary["last_message"].get(forbidden).is_none());
    }
    let (status, detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "detail: {detail}");
    assert!(detail["avatar_file_id"].is_null());
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (status, sync) = internal_sync(&app, &service_token, b, 6112).await;
    assert_eq!(status, StatusCode::OK, "sync: {sync}");
    let sync_room = sync["rooms"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|room_item| snowflake_id(&room_item["id"]) == room)
        .expect("room in sync");
    assert_eq!(sync_room["last_message"]["content_type"], "image");
    assert!(sync_room["avatar_file_id"].is_null());
    assert_eq!(sync_room["profile_version"], 1);

    // Outbox: message.created + minimal file.reference.confirmed in the same tx.
    let image_outbox = outbox_for_room(&pool, room).await;
    assert_eq!(
        image_outbox.len(),
        2,
        "exactly message.created + file.reference.confirmed: {image_outbox:?}"
    );
    let confirmed = image_outbox
        .iter()
        .find(|row| row.0 == "file.reference.confirmed")
        .expect("confirmed outbox");
    assert_eq!(confirmed.1, "message");
    assert_eq!(confirmed.2, message_id);
    assert_eq!(confirmed.3, 1);
    assert_eq!(
        confirmed.4,
        json!({
            "ref_type": "message",
            "ref_id": message_id.to_string(),
            "scope_id": room.to_string(),
            "ref_version": 1,
            "file_ids": [image_file.to_string()]
        }),
        "file.reference.confirmed carries only reference identity/version/file ids"
    );
    let created = image_outbox
        .iter()
        .find(|row| row.0 == "message.created")
        .expect("message.created outbox");
    assert_eq!(created.4["content"], content);
    assert_eq!(created.4["content_type"], "image");
    for forbidden in ["name", "url", "storage_key", "size", "width", "height"] {
        assert!(created.4.get(forbidden).is_none());
    }
    let schema_version: i32 =
        sqlx::query_scalar("SELECT schema_version FROM outbox_events WHERE event_type = 'file.reference.confirmed' AND payload->>'ref_id' = $1")
            .bind(message_id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(schema_version, 2);

    // Files reservation exists and confirmation is async through Outbox (not yet consumed).
    let reservation: (String, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT ref_type, confirmed_at FROM file_references \
         WHERE file_id = $1 AND ref_type = 'message' AND ref_id = $2",
    )
    .bind(image_file)
    .bind(message_id)
    .fetch_one(&fpool)
    .await
    .expect("Files reserved message reference");
    assert_eq!(reservation.0, "message");

    // --- idempotency and conflict ------------------------------------------
    let counters_before = room_counters(&pool, room).await;
    let outbox_before = outbox_for_room(&pool, room).await.len();
    let (status, replay) = send_message(&app, &b_token, room, "img-1", "image", &content).await;
    assert_eq!(status, StatusCode::OK, "replay: {replay}");
    assert_eq!(replay["message_id"], ack["message_id"]);
    assert_eq!(replay["room_seq"], ack["room_seq"]);
    let (status, conflict) = send_message(
        &app,
        &b_token,
        room,
        "img-1",
        "image",
        &file_content(sticker_file),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "conflict: {conflict}");
    assert_eq!(conflict["error"]["code"], "message_conflict");
    let (status, conflict_type) =
        send_message(&app, &b_token, room, "img-1", "file", &content).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "type conflict: {conflict_type}"
    );
    assert_eq!(conflict_type["error"]["code"], "message_conflict");
    assert_eq!(counters_before, room_counters(&pool, room).await);
    assert_eq!(outbox_before, outbox_for_room(&pool, room).await.len());

    // --- ownership / Files business rejections -----------------------------
    let counters_before = room_counters(&pool, room).await;
    let outbox_before = outbox_for_room(&pool, room).await.len();
    // C is an active member but not the upload owner.
    let (status, body) = send_message(&app, &c_token, room, "not-owner", "image", &content).await;
    assert_eq!(status, StatusCode::CONFLICT, "non-owner: {body}");
    assert_eq!(body["error"]["code"], "file_unavailable");
    // Sticker upload purpose is required for sticker messages.
    let (status, body) =
        send_message(&app, &b_token, room, "wrong-purpose", "sticker", &content).await;
    assert_eq!(status, StatusCode::CONFLICT, "wrong purpose: {body}");
    assert_eq!(body["error"]["code"], "file_unavailable");
    // Image messages require a safe bitmap even when purpose=message.
    let (status, body) = send_message(
        &app,
        &b_token,
        room,
        "opaque-image",
        "image",
        &file_content(doc_file),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "opaque image: {body}");
    assert_eq!(body["error"]["code"], "file_unavailable");
    // Nonexistent file is indistinguishable from the above.
    let (status, body) = send_message(
        &app,
        &b_token,
        room,
        "missing-file",
        "image",
        &file_content(next_test_id(6113)),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "missing file: {body}");
    assert_eq!(body["error"]["code"], "file_unavailable");
    // IDs cannot be enumerated through error codes or bodies.
    assert!(!body.to_string().contains(&image_file.to_string()));
    assert_eq!(counters_before, room_counters(&pool, room).await);
    assert_eq!(outbox_before, outbox_for_room(&pool, room).await.len());

    // --- file and sticker messages succeed ----------------------------------
    let (status, file_ack) = send_message(
        &app,
        &b_token,
        room,
        "doc-1",
        "file",
        &file_content(doc_file),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "file message: {file_ack}");
    assert_eq!(file_ack["room_seq"], 2);
    let (status, sticker_ack) = send_message(
        &app,
        &b_token,
        room,
        "stk-1",
        "sticker",
        &file_content(sticker_file),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sticker message: {sticker_ack}");
    assert_eq!(sticker_ack["room_seq"], 3);
    let (status, c_sticker) = upload_file(&c_token, "sticker", "c.png", &png).await;
    assert_eq!(status, 201);
    let c_sticker_file = snowflake_id(&c_sticker["id"]);
    let (status, c_ack) = send_message(
        &app,
        &c_token,
        room,
        "c-stk",
        "sticker",
        &file_content(c_sticker_file),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner sticker: {c_ack}");
    assert_eq!(c_ack["room_seq"], 4);
    let stored_types: Vec<(String, String)> = sqlx::query_as(
        "SELECT content_type, content FROM messages WHERE room_id = $1 ORDER BY room_seq",
    )
    .bind(room)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        stored_types,
        vec![
            ("image".into(), file_content(image_file)),
            ("file".into(), file_content(doc_file)),
            ("sticker".into(), file_content(sticker_file)),
            ("sticker".into(), file_content(c_sticker_file)),
        ]
    );

    // --- grants: message context + real Files verification ------------------
    let secret_check =
        |grant: &str, expected_user: SnowflakeId, expected_file: SnowflakeId, purpose: &str| {
            let claims = verify_grant_claims(grant);
            assert_eq!(
                claims.as_object().unwrap().len(),
                9,
                "claims shape: {claims}"
            );
            assert_eq!(claims["v"], 1);
            assert_eq!(claims["iss"], "collaboration");
            assert_eq!(claims["aud"], "files");
            assert_eq!(claims["sub"], expected_user.to_string());
            assert_eq!(claims["fid"], expected_file.to_string());
            assert_eq!(claims["purpose"], purpose);
            let iat = claims["iat"].as_i64().unwrap();
            let exp = claims["exp"].as_i64().unwrap();
            assert_eq!(exp - iat, 30);
            assert!(iat <= Utc::now().timestamp() + 5);
            claims
        };
    let (status, grant_response) = grants(
        &app,
        &c_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "grants: {grant_response}");
    let grant_list = grant_response["grants"].as_array().unwrap();
    assert_eq!(grant_list.len(), 1);
    assert_eq!(grant_list[0]["file_id"], image_file.to_string());
    let cited_grant = grant_list[0]["grant"].as_str().expect("grant").to_string();
    let expires_at = DateTime::parse_from_rfc3339(grant_list[0]["expires_at"].as_str().unwrap())
        .expect("expires_at rfc3339")
        .with_timezone(&Utc);
    let claims = secret_check(&cited_grant, c, image_file, "message");
    assert_eq!(expires_at.timestamp(), claims["exp"].as_i64().unwrap());
    assert!(expires_at > Utc::now());
    assert!(expires_at <= Utc::now() + chrono::Duration::seconds(31));
    // Real Files accepts the Collaboration grant for a non-owner current member.
    let (status, metadata) = files_metadata(
        &c_token,
        json!([{"file_id": image_file.to_string(), "grant": cited_grant}]),
    )
    .await;
    assert_eq!(status, 200, "Files metadata: {metadata}");
    assert_eq!(metadata["files"].as_array().unwrap().len(), 1);
    assert_eq!(metadata["files"][0]["id"], image_file.to_string());
    assert_eq!(metadata["files"][0]["name"], "pic.png");
    let (status, single) = files_single(&c_token, image_file, Some(&cited_grant)).await;
    assert_eq!(status, 200, "Files single with grant: {single}");
    assert_eq!(single["id"], image_file.to_string());
    // Without a grant Files denies the bound/non-owner read; Collaboration never
    // proxies bytes or metadata and metadata batch omits denied items.
    let (status, denied) = files_single(&c_token, image_file, None).await;
    assert_eq!(status, 404, "Files without grant: {denied}");
    assert!(denied.get("name").is_none());
    let (status, metadata_without) =
        files_metadata(&c_token, json!([{"file_id": image_file.to_string()}])).await;
    assert_eq!(status, 200);
    assert!(metadata_without["files"].as_array().unwrap().is_empty());

    // Rejected grant items are omitted, never distinguished.
    let (status, mixed) = grants(
        &app,
        &c_token,
        json!([
            message_grant_item(image_file, message_id),
            message_grant_item(doc_file, message_id),
            message_grant_item(image_file, next_test_id(6114)),
            message_grant_item(sticker_file, message_id),
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mixed grants: {mixed}");
    let mixed_grants = mixed["grants"].as_array().unwrap();
    assert_eq!(
        mixed_grants.len(),
        1,
        "only the matching allowed item is returned: {mixed}"
    );
    assert_eq!(mixed_grants[0]["file_id"], image_file.to_string());
    for grant in mixed_grants {
        assert!(grant.get("name").is_none() && grant.get("size").is_none());
        assert!(grant.get("url").is_none());
    }
    let (status, outsider) = grants(
        &app,
        &d_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        outsider["grants"].as_array().unwrap().is_empty(),
        "non-member gets nothing"
    );
    // Text message context never yields a grant.
    let (status, text_ack) =
        send_message(&app, &a_token, room, "text-1", "text/plain", "hello").await;
    assert_eq!(status, StatusCode::OK, "text: {text_ack}");
    let text_message = snowflake_id(&text_ack["message_id"]);
    let (status, text_grant) = grants(
        &app,
        &a_token,
        json!([message_grant_item(image_file, text_message)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(text_grant["grants"].as_array().unwrap().is_empty());
    // Unknown/unsupported contexts and malformed requests are rejected strictly.
    let (status, body) = grants(
        &app,
        &a_token,
        json!([{"file_id": image_file.to_string(), "context": {"kind": "sticker_pack"}}]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/file-grants",
        Some(&a_token),
        &[],
        Some(json!({"items": [{"file_id": image_file.to_string(), "context": {"kind": "message", "message_id": message_id.to_string()}, "extra": 1}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = call_raw(&app, "POST", "/v1/file-grants", Some(&a_token), "{").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_json");
    let mut too_many = Vec::new();
    for _ in 0..51 {
        too_many.push(message_grant_item(image_file, message_id));
    }
    let (status, body) = grants(&app, &a_token, Value::Array(too_many)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "invalid_request");
    let mut fifty = Vec::new();
    for _ in 0..50 {
        fifty.push(message_grant_item(image_file, message_id));
    }
    let (status, fifty_body) = grants(&app, &a_token, Value::Array(fifty)).await;
    assert_eq!(status, StatusCode::OK, "fifty items: {fifty_body}");
    assert_eq!(fifty_body["grants"].as_array().unwrap().len(), 50);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/file-grants",
        None,
        &[],
        Some(json!({"items": []})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // --- membership removal / re-entry controls grants ----------------------
    let c_epoch = membership_epoch(&pool, room, c).await;
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room}/members/{c}?expected_epoch={c_epoch}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "remove C: {body}");
    let (status, removed_grant) = grants(
        &app,
        &c_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        removed_grant["grants"].as_array().unwrap().is_empty(),
        "removed member gets no grant"
    );
    let (status, readd) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "re-add C: {readd}");
    let (status, reentry_grant) = grants(
        &app,
        &c_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        reentry_grant["grants"].as_array().unwrap().is_empty(),
        "re-entry sees only messages after new join_seq"
    );
    // Member removal does not release message references (no Files release event).
    let release_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE event_type = 'file.reference.released' AND payload->>'ref_id' = $1",
    )
    .bind(message_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        release_events, 0,
        "member removal must not release file references"
    );

    // --- recall releases the file reference ---------------------------------
    let outbox_before_recall = outbox_for_room(&pool, room).await.len();
    let (status, recalled) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/messages/{message_id}/recall"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "recall: {recalled}");
    assert_eq!(recalled["content"], "");
    assert_eq!(recalled["content_type"], "image");
    assert_eq!(recalled["version"], 2);
    assert!(recalled["recalled_at"].is_string());
    let outbox_after_recall = outbox_for_room(&pool, room).await;
    assert_eq!(
        outbox_after_recall.len(),
        outbox_before_recall + 2,
        "message.updated + file.reference.released"
    );
    let released = outbox_after_recall
        .iter()
        .find(|row| row.0 == "file.reference.released")
        .expect("released outbox");
    assert_eq!(released.1, "message");
    assert_eq!(released.2, message_id);
    assert_eq!(released.3, 2);
    assert_eq!(
        released.4,
        json!({
            "ref_type": "message",
            "ref_id": message_id.to_string(),
            "scope_id": room.to_string(),
            "ref_version": 2,
            "file_ids": [image_file.to_string()]
        })
    );
    let updated = outbox_after_recall
        .iter()
        .find(|row| row.0 == "message.updated")
        .expect("message.updated outbox");
    assert!(
        updated.4.get("content").is_none(),
        "recall outbox carries no content"
    );
    // Request fingerprint is unchanged: same key/content still returns original ACK.
    let (status, replay_after_recall) =
        send_message(&app, &b_token, room, "img-1", "image", &content).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "old ACK after recall: {replay_after_recall}"
    );
    assert_eq!(replay_after_recall["message_id"], ack["message_id"]);
    // Recalled message no longer yields grants; repeated recall is idempotent.
    let (status, after_recall_grant) = grants(
        &app,
        &b_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(after_recall_grant["grants"].as_array().unwrap().is_empty());
    let (status, recall_again) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/messages/{message_id}/recall"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(recall_again["version"], 2);
    assert_eq!(
        outbox_for_room(&pool, room).await.len(),
        outbox_after_recall.len()
    );
    // History still carries the tombstone with content_type retained and no metadata.
    let (status, history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room}/messages?limit=50"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let recalled_item = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == message_id)
        .expect("recalled message in history");
    assert_eq!(recalled_item["content"], "");
    assert_eq!(recalled_item["content_type"], "image");
    assert_eq!(recalled_item["version"], 2);
    assert!(recalled_item.get("name").is_none() && recalled_item.get("url").is_none());

    // --- Files worker verify contract ----------------------------------------
    let files_caller = env("SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN");
    let verify_body = |items: Value| json!({"items": items});
    let (status, verify) = call(
        &app,
        "POST",
        "/internal/v1/file-references/verify",
        Some(&files_caller),
        &[],
        Some(verify_body(json!([
            {"file_id": image_file.to_string(), "ref_type": "message", "ref_id": message_id.to_string(), "scope_id": room.to_string(), "ref_version": 1},
            {"file_id": image_file.to_string(), "ref_type": "message", "ref_id": next_test_id(6115).to_string(), "scope_id": room.to_string(), "ref_version": 1}
        ]))),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "verify: {verify}");
    let items = verify["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["file_id"], image_file.to_string());
    assert_eq!(items[0]["ref_type"], "message");
    assert_eq!(items[0]["ref_id"], message_id.to_string());
    assert_eq!(
        items[0]["active"], false,
        "recalled message reference is inactive"
    );
    assert_eq!(items[0]["current_version"], 2);
    assert_eq!(items[0].as_object().unwrap().len(), 5);
    assert_eq!(items[1]["active"], false);
    assert_eq!(items[1]["current_version"], 0);
    assert!(!verify.to_string().contains(&content));
    // Auth: only the Files caller token works; realtime/user/missing tokens are 401.
    let realtime = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    for bad in [Some(&realtime), Some(&b_token), None] {
        let token = bad.map(|value| value.as_str());
        let (status, _) = call(
            &app,
            "POST",
            "/internal/v1/file-references/verify",
            token,
            &[],
            Some(verify_body(json!([
                {"file_id": image_file.to_string(), "ref_type": "message", "ref_id": message_id.to_string(), "scope_id": room.to_string(), "ref_version": 1}
            ]))),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "verify token must be the Files caller"
        );
    }
    // The Files caller token cannot use realtime-only internal endpoints.
    let (status, _) = call(
        &app,
        "GET",
        "/internal/v1/sync?limit=10",
        Some(&files_caller),
        &[
            ("x-syncwave-user-id", &b.to_string()),
            ("x-syncwave-device-id", &next_test_id(6116).to_string()),
            ("x-syncwave-session-id", &next_test_id(6117).to_string()),
        ],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        &format!("/internal/v1/rooms/{room}/messages"),
        Some(&files_caller),
        &[],
        Some(json!({"user_id": b.to_string(), "client_msg_id": "x", "content_type": "text/plain", "content": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Unsupported verify types and item bounds are stable 400 invalid_request.
    for body in [
        verify_body(json!([{"file_id": image_file.to_string(), "ref_type": "unknown_type", "ref_id": b.to_string(), "scope_id": b.to_string(), "ref_version": 1}])),
        verify_body(json!([])),
        verify_body(Value::Array((0..51).map(|_| json!({"file_id": image_file.to_string(), "ref_type": "message", "ref_id": message_id.to_string(), "scope_id": room.to_string(), "ref_version": 1})).collect())),
        verify_body(json!([{"file_id": image_file.to_string(), "ref_type": "message", "ref_id": message_id.to_string(), "scope_id": room.to_string(), "ref_version": 0}])),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            "/internal/v1/file-references/verify",
            Some(&files_caller),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "verify rejection: {body}");
        assert_eq!(body["error"]["code"], "invalid_request");
    }

    deps.close().await;
    pool.close().await;
    fpool.close().await;
}

async fn internal_sync(
    app: &Router,
    service_token: &str,
    user: SnowflakeId,
    device_instance: u16,
) -> (StatusCode, Value) {
    let user_text = user.to_string();
    let device_text = next_test_id(device_instance).to_string();
    let session_text = next_test_id(device_instance.saturating_add(1)).to_string();
    call(
        app,
        "GET",
        "/internal/v1/sync?limit=100",
        Some(service_token),
        &[
            ("x-syncwave-user-id", user_text.as_str()),
            ("x-syncwave-device-id", device_text.as_str()),
            ("x-syncwave-session-id", session_text.as_str()),
        ],
        None,
    )
    .await
}

#[tokio::test]
async fn room_avatar_set_replace_clear_grants_and_verify_are_real() {
    let (app, deps) = test_app(6121).await;
    let pool = db().await;
    let fpool = files_db().await;
    let (_a, a_token) = identity_user("ava").await;
    let (b, b_token) = identity_user("avb").await;
    let (c, c_token) = identity_user("avc").await;
    let (_d, d_token) = identity_user("avd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let room = create_group(&app, &a_token, "Avatar group", &[b, c]).await;
    let png = png_bytes();
    let a1 = upload_ready(&a_token, "room_avatar", "a1.png", &png).await;
    let a2 = upload_ready(&a_token, "room_avatar", "a2.png", &png).await;
    let b1 = upload_ready(&b_token, "room_avatar", "b1.png", &png).await;
    let c1 = upload_ready(&c_token, "room_avatar", "c1.png", &png).await;
    let wrong_purpose = upload_ready(&a_token, "message", "msg.png", &png).await;

    // Promote B to admin so both owner and admin paths are exercised.
    let b_epoch = membership_epoch(&pool, room, b).await;
    let (status, role_changed) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}/members/{b}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": b_epoch})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "promote B: {role_changed}");
    assert_eq!(role_changed["role"], "admin");

    let baseline_outbox = outbox_for_room(&pool, room).await.len();
    let baseline_events: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM room_events WHERE room_id = $1), \
                (SELECT count(*) FROM user_control_events WHERE room_id = $1), \
                (SELECT count(*) FROM messages WHERE room_id = $1)",
    )
    .bind(room)
    .fetch_one(&pool)
    .await
    .unwrap();
    let baseline_counters = room_counters(&pool, room).await;

    // Set avatar as owner.
    let (status, set_body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "avatar_file_id": a1.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "set avatar: {set_body}");
    assert_eq!(set_body["avatar_file_id"], a1.to_string());
    assert_eq!(set_body["profile_version"], 2);
    let counters_after_set = room_counters(&pool, room).await;
    assert_eq!(
        counters_after_set.0, baseline_counters.0,
        "avatar must not advance room seq"
    );
    assert_eq!(
        counters_after_set.1, baseline_counters.1,
        "avatar must not advance change seq"
    );
    assert_eq!(counters_after_set.2, 2);
    assert_eq!(
        counters_after_set.3, baseline_counters.3,
        "avatar must not change acl_version"
    );
    assert_eq!(
        counters_after_set.4, baseline_counters.4,
        "avatar must not change last_activity_at"
    );
    let events_after_set: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM room_events WHERE room_id = $1), \
                (SELECT count(*) FROM user_control_events WHERE room_id = $1), \
                (SELECT count(*) FROM messages WHERE room_id = $1)",
    )
    .bind(room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        events_after_set, baseline_events,
        "avatar writes no room events/controls/messages"
    );
    let avatar_outbox = outbox_for_room(&pool, room).await;
    assert_eq!(avatar_outbox.len(), baseline_outbox + 1);
    let confirmed = avatar_outbox
        .iter()
        .find(|row| row.0 == "file.reference.confirmed")
        .expect("avatar confirmed outbox");
    assert_eq!(confirmed.1, "room");
    assert_eq!(confirmed.2, room);
    assert_eq!(confirmed.3, 2);
    assert_eq!(
        confirmed.4,
        json!({
            "ref_type": "room_avatar",
            "ref_id": room.to_string(),
            "scope_id": room.to_string(),
            "ref_version": 2,
            "file_ids": [a1.to_string()]
        })
    );

    // Summary/detail/sync expose avatar_file_id alongside profile_version only.
    let (status, detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "detail: {detail}");
    assert_eq!(detail["avatar_file_id"], a1.to_string());
    assert_eq!(detail["profile_version"], 2);
    for forbidden in [
        "avatar_url",
        "avatarUrl",
        "avatar",
        "size",
        "content_type",
        "thumbnail_url",
    ] {
        assert!(detail.get(forbidden).is_none());
    }
    let (status, list) = call(
        &app,
        "GET",
        "/v1/rooms?limit=100",
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let listed = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == room)
        .expect("room in list");
    assert_eq!(listed["avatar_file_id"], a1.to_string());
    assert_eq!(listed["profile_version"], 2);
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (status, sync) = internal_sync(&app, &service_token, c, 6122).await;
    assert_eq!(status, StatusCode::OK);
    let synced = sync["rooms"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == room)
        .expect("room in sync");
    assert_eq!(synced["avatar_file_id"], a1.to_string());
    assert_eq!(synced["profile_version"], 2);
    assert!(synced.get("avatar_url").is_none());

    // room_avatar grants: current active members only, current avatar only.
    let (status, member_grants) =
        grants(&app, &c_token, json!([avatar_grant_item(a1, room)])).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "member avatar grant: {member_grants}"
    );
    let grant_list = member_grants["grants"].as_array().unwrap();
    assert_eq!(grant_list.len(), 1);
    let member_avatar_grant = grant_list[0]["grant"].as_str().unwrap().to_string();
    let claims = verify_grant_claims(&member_avatar_grant);
    assert_eq!(claims["purpose"], "room_avatar");
    assert_eq!(claims["fid"], a1.to_string());
    assert_eq!(claims["sub"], c.to_string());
    // Files authorizes purpose=room_avatar only for room_avatar safe bitmaps.
    let (status, metadata) = files_metadata(
        &c_token,
        json!([{"file_id": a1.to_string(), "grant": member_avatar_grant}]),
    )
    .await;
    assert_eq!(status, 200, "Files avatar metadata: {metadata}");
    assert_eq!(metadata["files"].as_array().unwrap().len(), 1);
    let (status, outsider_grant) =
        grants(&app, &d_token, json!([avatar_grant_item(a1, room)])).await;
    assert_eq!(status, StatusCode::OK);
    assert!(outsider_grant["grants"].as_array().unwrap().is_empty());
    let (status, wrong_avatar) = grants(&app, &c_token, json!([avatar_grant_item(a2, room)])).await;
    assert_eq!(status, StatusCode::OK);
    assert!(wrong_avatar["grants"].as_array().unwrap().is_empty());
    // Owner-uploaded avatar file cannot be read by a non-member with a message
    // purpose grant (the issuer never signs one for an avatar).
    let (status, message_ctx) = grants(
        &app,
        &c_token,
        json!([message_grant_item(a1, next_test_id(6123))]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(message_ctx["grants"].as_array().unwrap().is_empty());

    // Replace avatar as admin (same profile_version 2 -> 3): confirm new + release old.
    let (status, replace_body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&b_token),
        &[],
        Some(json!({"expected_profile_version": 2, "avatar_file_id": b1.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "replace avatar: {replace_body}");
    assert_eq!(replace_body["avatar_file_id"], b1.to_string());
    assert_eq!(replace_body["profile_version"], 3);
    let replace_outbox = outbox_for_room(&pool, room).await;
    assert_eq!(replace_outbox.len(), baseline_outbox + 3);
    let replace_confirmed = replace_outbox
        .iter()
        .rfind(|row| row.0 == "file.reference.confirmed")
        .expect("new confirmed");
    assert_eq!(replace_confirmed.3, 3);
    assert_eq!(replace_confirmed.4["file_ids"], json!([b1.to_string()]));
    assert_eq!(replace_confirmed.4["ref_version"], 3);
    let replace_released = replace_outbox
        .iter()
        .find(|row| row.0 == "file.reference.released")
        .expect("old released");
    assert_eq!(replace_released.1, "room");
    assert_eq!(replace_released.2, room);
    assert_eq!(replace_released.3, 3);
    assert_eq!(
        replace_released.4,
        json!({
            "ref_type": "room_avatar",
            "ref_id": room.to_string(),
            "scope_id": room.to_string(),
            "ref_version": 3,
            "file_ids": [a1.to_string()]
        })
    );
    // Old avatar immediately loses new grants; new avatar is granted.
    let (status, old_avatar_grant) =
        grants(&app, &c_token, json!([avatar_grant_item(a1, room)])).await;
    assert_eq!(status, StatusCode::OK);
    assert!(old_avatar_grant["grants"].as_array().unwrap().is_empty());
    let (status, new_avatar_grant) =
        grants(&app, &c_token, json!([avatar_grant_item(b1, room)])).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(new_avatar_grant["grants"].as_array().unwrap().len(), 1);

    // No-op avatar request: same value, no version bump, no events, no Files call.
    let before_noop = outbox_for_room(&pool, room).await.len();
    let (status, noop) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 3, "avatar_file_id": b1.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "no-op: {noop}");
    assert_eq!(noop["profile_version"], 3);
    assert_eq!(noop["avatar_file_id"], b1.to_string());
    assert_eq!(outbox_for_room(&pool, room).await.len(), before_noop);
    // Request with no profile field at all is invalid.
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "invalid_request");

    // Version conflicts and permission failures leave the room unchanged.
    let (status, stale) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 2, "avatar_file_id": a2.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "stale version: {stale}");
    assert_eq!(stale["error"]["code"], "profile_version_conflict");
    let (status, member) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&c_token),
        &[],
        Some(json!({"expected_profile_version": 3, "avatar_file_id": c1.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "member: {member}");
    assert_eq!(member["error"]["code"], "forbidden");
    let (status, outsider) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&d_token),
        &[],
        Some(json!({"expected_profile_version": 3, "avatar_file_id": a2.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "outsider: {outsider}");
    assert_eq!(outsider["error"]["code"], "not_room_member");
    // Wrong file purpose / non-owner is a stable unavailable error, room unchanged.
    let (status, wrong) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 3, "avatar_file_id": wrong_purpose.to_string()})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "wrong purpose avatar: {wrong}"
    );
    assert_eq!(wrong["error"]["code"], "file_unavailable");
    let (status, not_owner) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 3, "avatar_file_id": c1.to_string()})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "non-owner avatar: {not_owner}"
    );
    assert_eq!(not_owner["error"]["code"], "file_unavailable");
    assert_eq!(
        room_counters(&pool, room).await.2,
        3,
        "failed avatar updates must not bump profile_version"
    );
    let (status, detail_after_failures) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail_after_failures["avatar_file_id"], b1.to_string());

    // Direct rooms reject avatar updates without Files.
    let direct = create_direct(&app, &a_token, b).await;
    let (status, direct_body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{direct}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "avatar_file_id": a1.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "direct avatar: {direct_body}");
    assert_eq!(direct_body["error"]["code"], "not_group_room");

    // Concurrent avatar updates with the same expected version: exactly one wins.
    let current_version = room_counters(&pool, room).await.2;
    let a3 = upload_ready(&a_token, "room_avatar", "a3.png", &png).await;
    let a4 = upload_ready(&a_token, "room_avatar", "a4.png", &png).await;
    let app_one = app.clone();
    let token_one = a_token.clone();
    let uri_one = format!("/v1/rooms/{room}");
    let body_one =
        json!({"expected_profile_version": current_version, "avatar_file_id": a3.to_string()});
    let app_two = app.clone();
    let token_two = a_token.clone();
    let uri_two = format!("/v1/rooms/{room}");
    let body_two =
        json!({"expected_profile_version": current_version, "avatar_file_id": a4.to_string()});
    let (one, two) = tokio::join!(
        async move {
            call(
                &app_one,
                "PATCH",
                &uri_one,
                Some(&token_one),
                &[],
                Some(body_one),
            )
            .await
        },
        async move {
            call(
                &app_two,
                "PATCH",
                &uri_two,
                Some(&token_two),
                &[],
                Some(body_two),
            )
            .await
        }
    );
    let statuses = [one.0, two.0];
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::OK)
            .count(),
        1,
        "exactly one concurrent avatar update wins: {one:?} {two:?}"
    );
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::CONFLICT)
            .count(),
        1
    );
    assert_eq!(room_counters(&pool, room).await.2, current_version + 1);
    let winner_avatar = if one.0 == StatusCode::OK {
        snowflake_id(&one.1["avatar_file_id"])
    } else {
        snowflake_id(&two.1["avatar_file_id"])
    };
    assert!(winner_avatar == a3 || winner_avatar == a4);

    // Files worker verify: current avatar active, other file inactive.
    let files_caller = env("SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN");
    let version = current_version + 1;
    let verify_item = |file: SnowflakeId| json!({"file_id": file.to_string(), "ref_type": "room_avatar", "ref_id": room.to_string(), "scope_id": room.to_string(), "ref_version": version});
    let (status, verify) = call(
        &app,
        "POST",
        "/internal/v1/file-references/verify",
        Some(&files_caller),
        &[],
        Some(json!({"items": [verify_item(winner_avatar), verify_item(b1)]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "verify avatar: {verify}");
    let items = verify["items"].as_array().unwrap();
    assert_eq!(items[0]["active"], true, "current avatar active");
    assert_eq!(items[0]["current_version"], version);
    assert_eq!(items[1]["active"], false, "old avatar inactive");
    assert_eq!(items[1]["current_version"], version);
    assert_eq!(items[1].as_object().unwrap().len(), 5);

    // Clear avatar (explicit null): release old, bump once, no new file.
    let before_clear = outbox_for_room(&pool, room).await.len();
    let (status, cleared) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": version, "avatar_file_id": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear avatar: {cleared}");
    assert!(cleared["avatar_file_id"].is_null());
    assert_eq!(cleared["profile_version"], version + 1);
    let clear_outbox = outbox_for_room(&pool, room).await;
    assert_eq!(
        clear_outbox.len(),
        before_clear + 1,
        "only a release is written on clear"
    );
    let clear_release = clear_outbox.iter().last().expect("clear release");
    assert_eq!(clear_release.0, "file.reference.released");
    assert_eq!(clear_release.1, "room");
    assert_eq!(clear_release.3, version + 1);
    assert_eq!(
        clear_release.4,
        json!({
            "ref_type": "room_avatar",
            "ref_id": room.to_string(),
            "scope_id": room.to_string(),
            "ref_version": version + 1,
            "file_ids": [winner_avatar.to_string()]
        })
    );
    // Clearing again is a no-op; clearing when no avatar existed never touches Files.
    let (status, clear_noop) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": version + 1, "avatar_file_id": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear no-op: {clear_noop}");
    assert_eq!(clear_noop["profile_version"], version + 1);
    assert_eq!(outbox_for_room(&pool, room).await.len(), clear_outbox.len());
    // No grants after clear.
    let (status, cleared_grant) = grants(
        &app,
        &c_token,
        json!([avatar_grant_item(winner_avatar, room)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(cleared_grant["grants"].as_array().unwrap().is_empty());

    // Files reservations for room avatars exist in Files DB.
    let reserved_avatar_refs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references \
         WHERE ref_type = 'room_avatar' AND ref_id = $1 AND scope_id = $1",
    )
    .bind(room)
    .fetch_one(&fpool)
    .await
    .unwrap();
    assert!(
        reserved_avatar_refs >= 2,
        "Files holds room_avatar references"
    );

    deps.close().await;
    pool.close().await;
    fpool.close().await;
}

#[tokio::test]
async fn disband_writes_room_scope_release_and_revokes_grant_facts() {
    let (app, deps) = test_app(6131).await;
    let pool = db().await;
    let (_a, a_token) = identity_user("dsa").await;
    let (b, b_token) = identity_user("dsb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let room = create_group(&app, &a_token, "Disband files", &[b]).await;
    let png = png_bytes();
    let image_file = upload_ready(&b_token, "message", "pic.png", &png).await;
    let avatar_file = upload_ready(&a_token, "room_avatar", "avatar.png", &png).await;
    let (status, ack) = send_message(
        &app,
        &b_token,
        room,
        "img-1",
        "image",
        &file_content(image_file),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "image: {ack}");
    let message_id = snowflake_id(&ack["message_id"]);
    let (status, set_avatar) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "avatar_file_id": avatar_file.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "avatar: {set_avatar}");
    // Member self-leave (退出) immediately revokes new grants while the room
    // stays active; re-entry does not expose the old message again.
    let b_epoch = membership_epoch(&pool, room, b).await;
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room}/members/{b}?expected_epoch={b_epoch}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "member self-leave");
    let (status, left_grant) = grants(
        &app,
        &b_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        left_grant["grants"].as_array().unwrap().is_empty(),
        "left member gets no grant"
    );
    let (status, a_grant) = grants(
        &app,
        &a_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        a_grant["grants"].as_array().unwrap().len(),
        1,
        "remaining active member still reads history"
    );
    let (status, readd_b) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": b})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "re-add B: {readd_b}");
    let (status, reentry_grant) = grants(
        &app,
        &b_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        reentry_grant["grants"].as_array().unwrap().is_empty(),
        "re-entry hides old messages"
    );
    let leave_releases: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE event_type = 'file.reference.released' \
         AND payload->>'ref_id' = $1",
    )
    .bind(message_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        leave_releases, 0,
        "leave/re-entry must not release file references"
    );
    let acl_version = room_counters(&pool, room).await.3;
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room}?expected_acl_version={acl_version}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "disband: {body}");
    let outbox = outbox_for_room(&pool, room).await;
    let scope_events: Vec<&(String, String, SnowflakeId, i64, Value)> = outbox
        .iter()
        .filter(|row| row.0 == "file.scope.released")
        .collect();
    assert_eq!(scope_events.len(), 1, "exactly one room-scope release");
    let scope = scope_events[0];
    assert_eq!(scope.1, "room");
    assert_eq!(scope.2, room);
    assert_eq!(scope.3, acl_version + 1);
    assert_eq!(
        scope.4,
        json!({"scope_type": "room", "scope_id": room.to_string()}),
        "scope release data is minimal and uses scope_type=room"
    );
    // No per-message or per-avatar release events are produced by disband.
    assert!(
        !outbox.iter().any(|row| row.0 == "file.reference.released"),
        "disband does not enumerate message/avatar references"
    );
    // Grants are immediately denied based on current facts.
    let (status, member) = grants(
        &app,
        &b_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        member["grants"].as_array().unwrap().is_empty(),
        "disbanded room message grant denied"
    );
    let (status, avatar) = grants(
        &app,
        &a_token,
        json!([avatar_grant_item(avatar_file, room)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        avatar["grants"].as_array().unwrap().is_empty(),
        "disbanded room avatar grant denied"
    );
    // Verify returns inactive for both reference kinds after disband.
    let files_caller = env("SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN");
    let (status, verify) = call(
        &app,
        "POST",
        "/internal/v1/file-references/verify",
        Some(&files_caller),
        &[],
        Some(json!({"items": [
            {"file_id": image_file.to_string(), "ref_type": "message", "ref_id": message_id.to_string(), "scope_id": room.to_string(), "ref_version": 1},
            {"file_id": avatar_file.to_string(), "ref_type": "room_avatar", "ref_id": room.to_string(), "scope_id": room.to_string(), "ref_version": 2}
        ]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "verify disbanded: {verify}");
    let items = verify["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["active"], false);
    assert_eq!(items[1]["active"], false);
    assert!(items[0]["current_version"].as_i64().unwrap() >= 1);
    // History still carries the original file message (no content rewrite on disband).
    let stored: (String, String) =
        sqlx::query_as("SELECT content_type, content FROM messages WHERE id = $1")
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, ("image".into(), file_content(image_file)));

    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn files_unavailable_fails_closed_but_old_ack_text_clear_and_grants_still_work() {
    let (real, real_deps) = test_app(6141).await;
    let dead_url = "http://127.0.0.1:1".to_string();
    let (dead, dead_deps) = test_app_with_files_url(6142, &dead_url).await;
    let pool = db().await;
    let fpool = files_db().await;
    let (_a, a_token) = identity_user("ufa").await;
    let (b, b_token) = identity_user("ufb").await;
    make_friends(&real, &a_token, &b_token, b).await;
    let room = create_group(&real, &a_token, "Files unavailable", &[b]).await;
    let png = png_bytes();
    let image_file = upload_ready(&a_token, "message", "pic.png", &png).await;
    let content = file_content(image_file);
    let (status, ack) = send_message(&real, &a_token, room, "img-1", "image", &content).await;
    assert_eq!(status, StatusCode::OK, "real send: {ack}");
    let message_id = snowflake_id(&ack["message_id"]);
    let counters_before = room_counters(&pool, room).await;
    let outbox_before = outbox_for_room(&pool, room).await.len();

    // Old ACK is returned before any Files call even when Files is unreachable.
    let (status, replay) = send_message(&dead, &a_token, room, "img-1", "image", &content).await;
    assert_eq!(status, StatusCode::OK, "old ACK with dead Files: {replay}");
    assert_eq!(replay["message_id"], ack["message_id"]);
    assert_eq!(replay["room_seq"], ack["room_seq"]);
    let (status, conflict) = send_message(
        &dead,
        &a_token,
        room,
        "img-1",
        "image",
        &file_content(next_test_id(6143)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "conflict with dead Files: {conflict}"
    );
    assert_eq!(conflict["error"]["code"], "message_conflict");

    // New file message with Files unavailable: stable 503, zero local writes.
    let (status, failed) = send_message(&dead, &a_token, room, "img-new", "image", &content).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "dead Files send: {failed}"
    );
    assert_eq!(failed["error"]["code"], "dependency_unavailable");
    let new_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages WHERE room_id = $1 AND client_msg_id = 'img-new'",
    )
    .bind(room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(new_rows, 0);
    assert_eq!(counters_before, room_counters(&pool, room).await);
    assert_eq!(outbox_before, outbox_for_room(&pool, room).await.len());

    // Text messages are unaffected by Files being unavailable.
    let (status, text) =
        send_message(&dead, &a_token, room, "text-1", "text/plain", "still works").await;
    assert_eq!(status, StatusCode::OK, "text with dead Files: {text}");

    // Grants do not call Files.
    let (status, grant) = grants(
        &dead,
        &b_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "grant with dead Files: {grant}");
    assert_eq!(grant["grants"].as_array().unwrap().len(), 1);

    // Setting/replacing an avatar fails closed when Files is unavailable.
    let avatar_one = upload_ready(&a_token, "room_avatar", "a1.png", &png).await;
    let (status, failed_set) = call(
        &dead,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "avatar_file_id": avatar_one.to_string()})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "avatar set dead Files: {failed_set}"
    );
    assert_eq!(failed_set["error"]["code"], "dependency_unavailable");
    let (status, unchanged) = call(
        &real,
        "GET",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(unchanged["avatar_file_id"].is_null());
    assert_eq!(unchanged["profile_version"], 1);

    // Set it for real, then clear it through the dead-Files app: local clear and
    // the queued release must not depend on Files availability.
    let (status, set_body) = call(
        &real,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "avatar_file_id": avatar_one.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "real avatar set: {set_body}");
    let outbox_with_avatar = outbox_for_room(&pool, room).await.len();
    let (status, cleared) = call(
        &dead,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 2, "avatar_file_id": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear with dead Files: {cleared}");
    assert!(cleared["avatar_file_id"].is_null());
    assert_eq!(cleared["profile_version"], 3);
    let cleared_outbox = outbox_for_room(&pool, room).await;
    assert_eq!(cleared_outbox.len(), outbox_with_avatar + 1);
    let release = cleared_outbox.last().unwrap();
    assert_eq!(release.0, "file.reference.released");
    assert_eq!(
        release.4,
        json!({
            "ref_type": "room_avatar",
            "ref_id": room.to_string(),
            "scope_id": room.to_string(),
            "ref_version": 3,
            "file_ids": [avatar_one.to_string()]
        })
    );

    // Non-member with own uploaded image still reserves outside the transaction
    // and then fails the local membership check without local writes; the
    // unconfirmed Files reservation remains for reconciliation.
    let (outsider, outsider_token) = identity_user("ufd").await;
    let outsider_file = upload_ready(&outsider_token, "message", "o.png", &png).await;
    let (status, body) = send_message(
        &dead,
        &outsider_token,
        room,
        "outsider",
        "image",
        &file_content(outsider_file),
    )
    .await;
    // dead Files fails the reserve first (503); no local writes either way.
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    let (status, body) = send_message(
        &real,
        &outsider_token,
        room,
        "outsider",
        "image",
        &file_content(outsider_file),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "non-member after reserve: {body}"
    );
    assert_eq!(body["error"]["code"], "not_room_member");
    let outsider_messages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1 AND sender_id = $2")
            .bind(room)
            .bind(outsider)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(outsider_messages, 0);
    let unconfirmed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references \
         WHERE file_id = $1 AND ref_type = 'message' AND confirmed_at IS NULL",
    )
    .bind(outsider_file)
    .fetch_one(&fpool)
    .await
    .unwrap();
    assert_eq!(
        unconfirmed, 1,
        "reserve happened before the local transaction failed"
    );
    // Muted member with own file: reserve succeeds, transaction fails muted, no message.
    let muted_epoch = membership_epoch(&pool, room, b).await;
    let mute_until = (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
    let (status, _) = call(
        &real,
        "PATCH",
        &format!("/v1/rooms/{room}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": mute_until, "expected_epoch": muted_epoch})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let b_file = upload_ready(&b_token, "message", "b.png", &png).await;
    let (status, muted_body) = send_message(
        &real,
        &b_token,
        room,
        "muted-send",
        "image",
        &file_content(b_file),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "muted file send: {muted_body}"
    );
    assert_eq!(muted_body["error"]["code"], "muted");
    let muted_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages WHERE room_id = $1 AND client_msg_id = 'muted-send'",
    )
    .bind(room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(muted_rows, 0);
    let muted_unconfirmed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references \
         WHERE file_id = $1 AND ref_type = 'message' AND confirmed_at IS NULL",
    )
    .bind(b_file)
    .fetch_one(&fpool)
    .await
    .unwrap();
    assert_eq!(
        muted_unconfirmed, 1,
        "muted send left an unconfirmed reservation for reconciliation"
    );
    let muted_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE payload->>'client_msg_id' = 'muted-send'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(muted_events, 0);

    real_deps.close().await;
    dead_deps.close().await;
    pool.close().await;
    fpool.close().await;
}

#[tokio::test]
async fn friend_removal_keeps_direct_history_grants_but_blocks_new_file_messages() {
    let (app, deps) = test_app(6151).await;
    let pool = db().await;
    let (_a, a_token) = identity_user("fra").await;
    let (b, b_token) = identity_user("frb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let direct = create_direct(&app, &a_token, b).await;
    let png = png_bytes();
    let image_file = upload_ready(&b_token, "message", "pic.png", &png).await;
    let (status, ack) = send_message(
        &app,
        &b_token,
        direct,
        "img-1",
        "image",
        &file_content(image_file),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "direct image: {ack}");
    let message_id = snowflake_id(&ack["message_id"]);

    // Removing the friendship (or blocking) does not revoke existing direct
    // history file reads for active members.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, a_grant) = grants(
        &app,
        &a_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "grant after friend removal: {a_grant}"
    );
    assert_eq!(a_grant["grants"].as_array().unwrap().len(), 1);
    let (status, b_grant) = grants(
        &app,
        &b_token,
        json!([message_grant_item(image_file, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b_grant["grants"].as_array().unwrap().len(), 1);

    // New direct file message still requires the current friendship; Files
    // reserve happens first, then the local gate rejects without local writes.
    let before: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM messages WHERE room_id = $1), \
                (SELECT count(*) FROM outbox_events WHERE payload->>'room_id' = $2)",
    )
    .bind(direct)
    .bind(direct.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, body) = send_message(
        &app,
        &b_token,
        direct,
        "img-2",
        "image",
        &file_content(image_file),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "new send after friend removal: {body}"
    );
    assert_eq!(body["error"]["code"], "friendship_required");
    let (status, text_body) =
        send_message(&app, &b_token, direct, "text-2", "text/plain", "hi").await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "text after friend removal: {text_body}"
    );
    assert_eq!(text_body["error"]["code"], "friendship_required");
    let after: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM messages WHERE room_id = $1), \
                (SELECT count(*) FROM outbox_events WHERE payload->>'room_id' = $2)",
    )
    .bind(direct)
    .bind(direct.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        before, after,
        "friend gate rejection writes no message/outbox"
    );
    // The old file message is still in history with its canonical content.
    let (status, history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct}/messages?limit=50"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let item = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == message_id)
        .expect("history survives friend removal");
    assert_eq!(item["content_type"], "image");
    assert_eq!(item["content"], file_content(image_file));

    deps.close().await;
    pool.close().await;
}
