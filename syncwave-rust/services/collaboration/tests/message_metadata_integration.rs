use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{Duration as ChronoDuration, Utc};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{postgres::PgPoolOptions, FromRow, PgPool};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_collaboration::{build_router_with_generator, message_options::MessageOptions};
use syncwave_platform::{
    health::Dependencies,
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
};
use tower::ServiceExt;

// Deterministic 1x1 RGB PNG used by the existing real Files integration tests.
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

async fn db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&env("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("inspect through real collaboration runtime PostgreSQL role")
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

fn snowflake_id(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake id")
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
            "device": {"name": "Metadata integration test", "platform": "test"}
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
    let request_id = body["request"]["id"].as_str().expect("friend request id");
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

async fn create_group(app: &Router, token: &str, name: &str, members: &[SnowflakeId]) -> Value {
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
    body
}

async fn create_direct(app: &Router, token: &str, member: SnowflakeId) -> Value {
    let (status, body) = call(
        app,
        "POST",
        "/v1/rooms",
        Some(token),
        &[],
        Some(json!({"type": "direct", "member_ids": [member]})),
    )
    .await;
    assert!(
        status == StatusCode::CREATED || status == StatusCode::OK,
        "create direct: {body}"
    );
    body
}

async fn send_message(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    body: Value,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(token),
        &[],
        Some(body),
    )
    .await
}

async fn upload_png(token: &str) -> SnowflakeId {
    let bytes = STANDARD.decode(PNG_1X1_BASE64).expect("PNG fixture");
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .no_proxy()
        .build()
        .expect("Files client");
    let response = client
        .post(format!("{base}/v1/files"))
        .bearer_auth(token)
        .header("x-syncwave-purpose", "message")
        .header("x-syncwave-filename", "metadata-image.png")
        .header("content-length", bytes.len().to_string())
        .header("content-type", "application/octet-stream")
        .body(bytes)
        .send()
        .await
        .expect("real Files upload");
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let view: Value = response.json().await.expect("Files response JSON");
    snowflake_id(&view["id"])
}

#[derive(Debug, FromRow)]
struct PersistedMetadataRow {
    content_type: String,
    content: String,
    sender_platform: String,
    options: Value,
    at_user_id_list: Vec<i64>,
    at_all: bool,
    attached_info: String,
    ex: String,
    offline_push_info: Option<Value>,
    client_format_version: i32,
    request_fingerprint_version: i32,
}

async fn wait_for_metadata_row(pool: &PgPool, message_id: SnowflakeId) -> PersistedMetadataRow {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let row: Option<PersistedMetadataRow> = sqlx::query_as(
            "SELECT content_type, content, sender_platform, options, at_user_id_list, at_all, \
                    attached_info, ex, offline_push_info, client_format_version, \
                    request_fingerprint_version \
             FROM messages WHERE id = $1",
        )
        .bind(message_id)
        .fetch_optional(pool)
        .await
        .expect("query persisted message");
        if let Some(row) = row {
            return row;
        }
        assert!(
            Instant::now() < deadline,
            "message {message_id} was not persisted by the real pipeline in time"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn metadata_options_fingerprint_and_legacy_acceptance_are_real() {
    let (app, _deps) = test_app(6201).await;
    let pool = db().await;
    let (a, a_token) = identity_user("oma").await;
    let (b, b_token) = identity_user("omb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group = create_group(&app, &a_token, "metadata group", &[b]).await;
    let room_id = snowflake_id(&group["id"]);

    let key = unique("meta");
    let metadata = json!({
        "at_user_id_list": [b.to_string()],
        "at_all": false,
        "attached_info": "attached-info",
        "ex": "extension",
        "offline_push_info": {
            "title": "T",
            "desc": "D",
            "ex": "E",
            "ios_push_sound": "default",
            "ios_badge_count": 3
        },
        "client_format_version": 2
    });
    let body = json!({
        "client_msg_id": key,
        "content_type": "text/plain",
        "content": "hello metadata",
        "metadata": metadata.clone()
    });
    let (status, ack) = send_message(&app, &a_token, room_id, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "metadata send: {ack}");
    let message_id = snowflake_id(&ack["message_id"]);

    let row = wait_for_metadata_row(&pool, message_id).await;
    assert_eq!(row.content_type, "text/plain");
    assert_eq!(row.content, "hello metadata");
    assert_eq!(row.sender_platform, "test");
    assert_eq!(
        row.options,
        serde_json::to_value(MessageOptions::user_message_defaults()).unwrap()
    );
    assert_eq!(row.at_user_id_list, vec![b.get()]);
    assert!(!row.at_all);
    assert_eq!(row.attached_info, "attached-info");
    assert_eq!(row.ex, "extension");
    assert_eq!(
        row.offline_push_info,
        Some(json!({
            "title": "T",
            "desc": "D",
            "ex": "E",
            "ios_push_sound": "default",
            "ios_badge_count": 3
        }))
    );
    assert_eq!(row.client_format_version, 2);
    assert_eq!(row.request_fingerprint_version, 2);

    let (status, retry) = send_message(&app, &a_token, room_id, body).await;
    assert_eq!(status, StatusCode::OK, "same request retry: {retry}");
    assert_eq!(snowflake_id(&retry["message_id"]), message_id);

    let mut changed = metadata;
    changed["attached_info"] = json!("changed-after-acceptance");
    let (status, conflict) = send_message(
        &app,
        &a_token,
        room_id,
        json!({
            "client_msg_id": key,
            "content_type": "text/plain",
            "content": "hello metadata",
            "metadata": changed
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "same key changed metadata: {conflict}"
    );
    assert_eq!(conflict["error"]["code"], "message_conflict");
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages WHERE room_id = $1 AND sender_id = $2 AND client_msg_id = $3",
    )
    .bind(room_id)
    .bind(a)
    .bind(&key)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1);

    // A message written by the pre-metadata code has the v1 formula and version 1.
    let legacy_group = create_group(&app, &a_token, "legacy group", &[b]).await;
    let legacy_room = snowflake_id(&legacy_group["id"]);
    let legacy_key = unique("legacy");
    let legacy_content = "legacy message";
    let legacy_created_at = Utc::now() - ChronoDuration::seconds(30);
    let legacy_id = next_test_id(6202);
    let mut hasher = Sha256::new();
    hasher.update(b"text/plain");
    hasher.update([0u8]);
    hasher.update(legacy_content.as_bytes());
    let legacy_hash = hasher.finalize().to_vec();
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content, \
          created_at, updated_at) \
         VALUES ($1, $2, 1, $3, $4, $5, 'text/plain', $6, $7, $7)",
    )
    .bind(legacy_id)
    .bind(legacy_room)
    .bind(a)
    .bind(&legacy_key)
    .bind(&legacy_hash)
    .bind(legacy_content)
    .bind(legacy_created_at)
    .execute(&pool)
    .await
    .expect("seed legacy v1 message row");
    let legacy_row_version: i32 =
        sqlx::query_scalar("SELECT request_fingerprint_version FROM messages WHERE id = $1")
            .bind(legacy_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(legacy_row_version, 1);

    let legacy_body = json!({
        "client_msg_id": legacy_key,
        "content_type": "text/plain",
        "content": legacy_content
    });
    let (status, legacy_ack) = send_message(&app, &a_token, legacy_room, legacy_body).await;
    assert_eq!(status, StatusCode::OK, "legacy retry: {legacy_ack}");
    assert_eq!(snowflake_id(&legacy_ack["message_id"]), legacy_id);
    let (status, legacy_conflict) = send_message(
        &app,
        &a_token,
        legacy_room,
        json!({
            "client_msg_id": legacy_key,
            "content_type": "text/plain",
            "content": legacy_content,
            "metadata": {"is_online_only": true}
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "legacy content with new semantic metadata must conflict: {legacy_conflict}"
    );
    assert_eq!(legacy_conflict["error"]["code"], "message_conflict");
    let legacy_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages WHERE room_id = $1 AND sender_id = $2 AND client_msg_id = $3",
    )
    .bind(legacy_room)
    .bind(a)
    .bind(&legacy_key)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(legacy_count, 1);
}

#[tokio::test]
async fn invalid_options_mentions_and_server_fields_are_rejected_without_message_effects() {
    let (app, _deps) = test_app(6203).await;
    let pool = db().await;
    let (_a, a_token) = identity_user("oia").await;
    let (b, b_token) = identity_user("oib").await;
    let (c, _c_token) = identity_user("oic").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group = create_group(&app, &a_token, "invalid metadata group", &[b]).await;
    let room_id = snowflake_id(&group["id"]);

    let before_seq: i64 = sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let before_messages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    let (status, invalid_option) = send_message(
        &app,
        &a_token,
        room_id,
        json!({
            "client_msg_id": unique("opt"),
            "content_type": "stream",
            "content": "{}",
            "metadata": {"is_online_only": true}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid_option["error"]["code"], "invalid_option");

    let (status, invalid_mention) = send_message(
        &app,
        &a_token,
        room_id,
        json!({
            "client_msg_id": unique("at"),
            "content_type": "text/plain",
            "content": "mention",
            "metadata": {"at_user_id_list": [c.to_string()]}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid_mention["error"]["code"], "invalid_mention");

    let (status, server_field) = send_message(
        &app,
        &a_token,
        room_id,
        json!({
            "client_msg_id": unique("srv"),
            "content_type": "text/plain",
            "content": "forged",
            "metadata": {"options": {"is_history": false, "is_persistent": false}}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(server_field["error"]["code"], "invalid_request");

    let after_seq: i64 = sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let after_messages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(after_seq, before_seq);
    assert_eq!(after_messages, before_messages);

    // at_all is a group-only semantic and must not take effect in a direct room.
    let direct = create_direct(&app, &a_token, b).await;
    let direct_id = snowflake_id(&direct["id"]);
    let (status, direct_at_all) = send_message(
        &app,
        &a_token,
        direct_id,
        json!({
            "client_msg_id": unique("atall"),
            "content_type": "text/plain",
            "content": "all",
            "metadata": {"at_all": true}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(direct_at_all["error"]["code"], "invalid_mention");
    let direct_messages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
            .bind(direct_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(direct_messages, 0);
}

#[tokio::test]
async fn custom_and_image_messages_persist_the_extended_metadata() {
    let (app, _deps) = test_app(6204).await;
    let pool = db().await;
    let (_a, a_token) = identity_user("oma2").await;
    let (b, b_token) = identity_user("omb2").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group = create_group(&app, &a_token, "custom and media group", &[b]).await;
    let room_id = snowflake_id(&group["id"]);

    let custom_key = unique("custom");
    let (status, custom_ack) = send_message(
        &app,
        &a_token,
        room_id,
        json!({
            "client_msg_id": custom_key,
            "content_type": "custom",
            "content": "{\"kind\":\"custom-payload\"}",
            "metadata": {"attached_info": "custom-meta", "client_format_version": 3}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "custom send: {custom_ack}");
    let custom_row = wait_for_metadata_row(&pool, snowflake_id(&custom_ack["message_id"])).await;
    assert_eq!(custom_row.content_type, "custom");
    assert_eq!(custom_row.content, "{\"kind\":\"custom-payload\"}");
    assert_eq!(custom_row.sender_platform, "test");
    assert_eq!(custom_row.attached_info, "custom-meta");
    assert_eq!(custom_row.client_format_version, 3);
    assert_eq!(custom_row.request_fingerprint_version, 2);
    assert_eq!(
        custom_row.options,
        serde_json::to_value(MessageOptions::user_message_defaults()).unwrap()
    );

    let image_file = upload_png(&a_token).await;
    let image_content = format!("{{\"file_id\":\"{image_file}\"}}");
    let image_key = unique("image");
    let (status, image_ack) = send_message(
        &app,
        &a_token,
        room_id,
        json!({
            "client_msg_id": image_key,
            "content_type": "image",
            "content": image_content,
            "metadata": {"attached_info": "image-meta"}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "image send: {image_ack}");
    let image_row = wait_for_metadata_row(&pool, snowflake_id(&image_ack["message_id"])).await;
    assert_eq!(image_row.content_type, "image");
    assert_eq!(
        image_row.content,
        format!("{{\"file_id\":\"{image_file}\"}}")
    );
    assert_eq!(image_row.sender_platform, "test");
    assert_eq!(image_row.attached_info, "image-meta");
    assert_eq!(image_row.request_fingerprint_version, 2);
    assert_eq!(
        image_row.options,
        serde_json::to_value(MessageOptions::user_message_defaults()).unwrap()
    );
}

#[tokio::test]
async fn internal_gateway_send_keeps_the_legacy_payload_compatible() {
    let (app, _deps) = test_app(6205).await;
    let pool = db().await;
    let (a, a_token) = identity_user("oma3").await;
    let (b, b_token) = identity_user("omb3").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group = create_group(&app, &a_token, "internal legacy group", &[b]).await;
    let room_id = snowflake_id(&group["id"]);
    let realtime_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");

    let (status, ack) = call(
        &app,
        "POST",
        &format!("/internal/v1/rooms/{room_id}/messages"),
        Some(&realtime_token),
        &[],
        Some(json!({
            "user_id": a.to_string(),
            "client_msg_id": unique("internal"),
            "content_type": "text/plain",
            "content": "internal legacy payload"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "internal send: {ack}");
    let row = wait_for_metadata_row(&pool, snowflake_id(&ack["message_id"])).await;
    assert_eq!(row.content_type, "text/plain");
    assert_eq!(row.content, "internal legacy payload");
    assert_eq!(row.sender_platform, "unknown");
    assert_eq!(row.client_format_version, 1);
    assert!(row.at_user_id_list.is_empty());
    assert!(!row.at_all);
    assert_eq!(row.request_fingerprint_version, 2);
    assert_eq!(
        row.options,
        serde_json::to_value(MessageOptions::user_message_defaults()).unwrap()
    );
}
