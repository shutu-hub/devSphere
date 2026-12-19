//! Real PostgreSQL / Identity / Files integration tests for im-stickers
//! Collaboration APIs (favorites, source qualification, version tombstones,
//! Files reserve basis, user-aggregate Outbox, sticker send qualification,
//! favorite grants/verify and sync v5).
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
use std::time::Duration as StdDuration;
use syncwave_collaboration::build_router_with_pool;
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tower::ServiceExt;

type HmacSha256 = Hmac<Sha256>;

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

async fn test_app(instance_id: u16) -> (Router, PgPool) {
    let pool = db().await;
    let app = build_router_with_pool(pool.clone(), test_generator(instance_id))
        .await
        .expect("real Collaboration assembly must succeed");
    (app, pool)
}

async fn db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(StdDuration::from_secs(5))
        .connect(&env("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("collaboration runtime db")
}

async fn files_db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(StdDuration::from_secs(5))
        .connect(&env("SYNCWAVE_TEST_FILES_POSTGRES_URL"))
        .await
        .expect("files runtime db")
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    bearer: Option<&str>,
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

fn png_bytes() -> Vec<u8> {
    STANDARD.decode(PNG_1X1_BASE64).expect("PNG fixture base64")
}

async fn upload_ready(token: &str, purpose: &str, name: &str) -> SnowflakeId {
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let bytes = png_bytes();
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
        .body(bytes)
        .send()
        .await
        .expect("Files upload");
    let status = response.status().as_u16();
    let view: Value = response.json().await.unwrap_or(Value::Null);
    assert_eq!(status, 201, "upload: {view}");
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
        .expect("Files metadata");
    let status = response.status().as_u16();
    let value: Value = response.json().await.unwrap_or(Value::Null);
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
        .expect("Identity register");
    assert_eq!(register.status(), reqwest::StatusCode::CREATED);
    let login = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "Stickers integration", "platform": "test"}
        }))
        .send()
        .await
        .expect("Identity login");
    assert_eq!(login.status(), reqwest::StatusCode::OK);
    let body: Value = login.json().await.unwrap();
    let user_id = body["user"]["id"]
        .as_str()
        .expect("user id")
        .parse::<SnowflakeId>()
        .expect("snowflake user id");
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
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{accepted}");
}

async fn create_group(app: &Router, token: &str, members: &[SnowflakeId]) -> SnowflakeId {
    let (status, body) = call(
        app,
        "POST",
        "/v1/rooms",
        Some(token),
        Some(json!({"type": "group", "name": format!("Sticker {}", unique("g")), "member_ids": members})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "group: {body}");
    snowflake_id(&body["id"])
}

async fn send_message(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
    content_type: &str,
    file_id: SnowflakeId,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(token),
        Some(json!({
            "client_msg_id": client_msg_id,
            "content_type": content_type,
            "content": format!("{{\"file_id\":\"{file_id}\"}}")
        })),
    )
    .await
}

async fn add_favorite(
    app: &Router,
    token: &str,
    file_id: SnowflakeId,
    source_message_id: Option<SnowflakeId>,
) -> (StatusCode, Value) {
    let body = match source_message_id {
        Some(message_id) => {
            json!({"file_id": file_id.to_string(), "source_message_id": message_id.to_string()})
        }
        None => json!({"file_id": file_id.to_string()}),
    };
    call(
        app,
        "POST",
        "/v1/stickers/favorites",
        Some(token),
        Some(body),
    )
    .await
}

async fn remove_favorite(app: &Router, token: &str, file_id: SnowflakeId) -> (StatusCode, Value) {
    call(
        app,
        "DELETE",
        &format!("/v1/stickers/favorites/{file_id}"),
        Some(token),
        None,
    )
    .await
}

async fn grants(app: &Router, token: &str, items: Value) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/v1/file-grants",
        Some(token),
        Some(json!({ "items": items })),
    )
    .await
}

fn verify_grant_claims(grant: &str) -> Value {
    let secret = env("SYNCWAVE_FILES_READ_GRANT_SECRET");
    let mut parts = grant.split('.');
    assert_eq!(parts.next(), Some("v1"));
    let payload_b64 = parts.next().expect("payload");
    let signature_b64 = parts.next().expect("signature");
    assert!(parts.next().is_none());
    let payload = URL_SAFE_NO_PAD.decode(payload_b64).expect("payload b64");
    let signature = URL_SAFE_NO_PAD.decode(signature_b64).expect("sig b64");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac");
    mac.update(&payload);
    assert_eq!(mac.finalize().into_bytes().as_slice(), signature.as_slice());
    serde_json::from_slice(&payload).expect("claims")
}

async fn user_outbox(
    pool: &PgPool,
    user_id: SnowflakeId,
) -> Vec<(String, String, SnowflakeId, i64, Value)> {
    sqlx::query_as(
        "SELECT event_type, aggregate_type, aggregate_id, aggregate_version, payload \
         FROM outbox_events WHERE aggregate_type = 'user' AND aggregate_id = $1 \
         ORDER BY id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
    .expect("user outbox query")
}

async fn favorite_row(
    pool: &PgPool,
    user_id: SnowflakeId,
    file_id: SnowflakeId,
) -> Option<(i64, DateTime<Utc>, Option<DateTime<Utc>>)> {
    sqlx::query_as(
        "SELECT favorite_version, saved_at, removed_at FROM user_sticker_favorites \
         WHERE user_id = $1 AND file_id = $2",
    )
    .bind(user_id)
    .bind(file_id)
    .fetch_optional(pool)
    .await
    .expect("favorite row")
}

async fn sync_call(
    app: &Router,
    service_token: &str,
    user: SnowflakeId,
    device: SnowflakeId,
    session: SnowflakeId,
    since: Option<&str>,
    limit: i64,
) -> (StatusCode, Value) {
    let user_text = user.to_string();
    let device_text = device.to_string();
    let session_text = session.to_string();
    let uri = match since {
        Some(token) => format!("/internal/v1/sync?limit={limit}&since={token}"),
        None => format!("/internal/v1/sync?limit={limit}"),
    };
    let mut builder = Request::builder().method(Method::GET).uri(&uri);
    if let Some(token) = Some(service_token) {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder = builder
        .header("x-syncwave-user-id", user_text)
        .header("x-syncwave-device-id", device_text)
        .header("x-syncwave-session-id", session_text);
    let response = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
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

async fn verify_references(app: &Router, files_caller: &str, items: Value) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/internal/v1/file-references/verify",
        Some(files_caller),
        Some(json!({"items": items})),
    )
    .await
}

#[tokio::test]
async fn favorites_source_versions_tombstones_grants_and_verify_are_real() {
    let (app, pool) = test_app(6301).await;
    let fpool = files_db().await;
    let (a, a_token) = identity_user("sfa").await;
    let (b, b_token) = identity_user("sfb").await;
    let (c, c_token) = identity_user("sfc").await;
    let (d, d_token) = identity_user("sfd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let room = create_group(&app, &a_token, &[b, c]).await;

    // B owns sticker files and sends sticker messages; B also sends an image.
    let sticker_file = upload_ready(&b_token, "sticker", "s1.png").await;
    let other_sticker = upload_ready(&b_token, "sticker", "s2.png").await;
    let image_file = upload_ready(&b_token, "message", "img.png").await;
    let (status, sticker_msg) =
        send_message(&app, &b_token, room, "stk-1", "sticker", sticker_file).await;
    assert_eq!(status, StatusCode::OK, "sticker message: {sticker_msg}");
    let sticker_message = snowflake_id(&sticker_msg["message_id"]);
    let (status, second_msg) =
        send_message(&app, &b_token, room, "stk-2", "sticker", other_sticker).await;
    assert_eq!(status, StatusCode::OK, "second sticker: {second_msg}");
    let second_message = snowflake_id(&second_msg["message_id"]);
    let (status, image_msg) =
        send_message(&app, &b_token, room, "img-1", "image", image_file).await;
    assert_eq!(status, StatusCode::OK, "image message: {image_msg}");
    let image_message = snowflake_id(&image_msg["message_id"]);

    let counters_before: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM messages WHERE room_id = $1), \
                (SELECT count(*) FROM room_events WHERE room_id = $1), \
                (SELECT count(*) FROM user_control_events WHERE room_id = $1), \
                (SELECT count(*) FROM user_sync_counters WHERE user_id = $2)",
    )
    .bind(room)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();

    // --- add from visible sticker message ----------------------------------
    let (status, added) = add_favorite(&app, &a_token, sticker_file, Some(sticker_message)).await;
    assert_eq!(status, StatusCode::OK, "add favorite: {added}");
    assert_eq!(
        added.as_object().unwrap().len(),
        2,
        "response shape: {added}"
    );
    assert_eq!(added["file_id"], sticker_file.to_string());
    let saved_at = DateTime::parse_from_rfc3339(added["saved_at"].as_str().expect("saved_at"))
        .expect("saved_at rfc3339")
        .with_timezone(&Utc);
    let row = favorite_row(&pool, a, sticker_file)
        .await
        .expect("favorite row");
    assert!(row.0 > 0);
    assert_eq!(row.1, saved_at);
    assert!(row.2.is_none());
    let version = row.0;
    assert!(added.get("favorite_version").is_none() && added.get("removed_at").is_none());

    // User aggregate Outbox: confirmed with the favorite version and minimal data.
    let outbox = user_outbox(&pool, a).await;
    assert_eq!(outbox.len(), 1, "one user outbox event: {outbox:?}");
    let (event_type, aggregate_type, aggregate_id, aggregate_version, payload) = &outbox[0];
    assert_eq!(event_type, "file.reference.confirmed");
    assert_eq!(aggregate_type, "user");
    assert_eq!(*aggregate_id, a);
    assert_eq!(*aggregate_version, version);
    assert_eq!(
        payload,
        &json!({
            "ref_type": "sticker_favorite",
            "ref_id": a.to_string(),
            "ref_version": version,
            "file_ids": [sticker_file.to_string()]
        }),
        "favorite payload has no scope_id, message content or file metadata"
    );
    assert!(payload.get("scope_id").is_none());
    let schema_version: i32 = sqlx::query_scalar(
        "SELECT schema_version FROM outbox_events WHERE aggregate_type = 'user' AND aggregate_id = $1",
    )
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(schema_version, 2);
    // No message/room/control/sync-counter side effects from favorite writes.
    let counters_after: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM messages WHERE room_id = $1), \
                (SELECT count(*) FROM room_events WHERE room_id = $1), \
                (SELECT count(*) FROM user_control_events WHERE room_id = $1), \
                (SELECT count(*) FROM user_sync_counters WHERE user_id = $2)",
    )
    .bind(room)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counters_before, counters_after);

    // Files favorite reference uses scope_id NULL with the same version.
    let files_reservation: (Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT scope_id, ref_version FROM file_references \
         WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2",
    )
    .bind(sticker_file)
    .bind(a)
    .fetch_one(&fpool)
    .await
    .expect("Files favorite reservation");
    assert!(
        files_reservation.0.is_none(),
        "sticker_favorite must have scope_id NULL"
    );
    assert_eq!(files_reservation.1, version);

    // Active retry is target-state idempotent: same saved_at, no new version/outbox.
    let (status, replay) = add_favorite(&app, &a_token, sticker_file, None).await;
    assert_eq!(status, StatusCode::OK, "active replay: {replay}");
    assert_eq!(replay["saved_at"], added["saved_at"]);
    assert_eq!(
        user_outbox(&pool, a).await.len(),
        1,
        "no new outbox on active replay"
    );
    assert_eq!(
        favorite_row(&pool, a, sticker_file).await.unwrap().0,
        version
    );

    // --- source visibility and file errors ----------------------------------
    // Ordinary image message source is rejected (only sticker messages qualify).
    let (status, body) = add_favorite(&app, &a_token, image_file, Some(image_message)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "image source: {body}");
    assert_eq!(body["error"]["code"], "sticker_favorite_source_not_visible");
    // Non-member cannot use the source message.
    let (status, body) = add_favorite(&app, &d_token, other_sticker, Some(second_message)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "sticker_favorite_source_not_visible");
    // file_id must match the source message content.
    let (status, body) = add_favorite(&app, &a_token, other_sticker, Some(sticker_message)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "sticker_favorite_source_not_visible");
    // Nonexistent source and nonexistent source message are indistinguishable.
    let (status, body) =
        add_favorite(&app, &a_token, other_sticker, Some(next_test_id(6302))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "sticker_favorite_source_not_visible");
    // Non-owner without source_message_id goes through Files owner validation.
    let (status, body) = add_favorite(&app, &a_token, other_sticker, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "non-owner owner-path: {body}");
    assert_eq!(body["error"]["code"], "file_unavailable");
    assert!(favorite_row(&pool, a, other_sticker).await.is_none());
    assert_eq!(user_outbox(&pool, a).await.len(), 1);
    // Wrong purpose file on the owner path is rejected by Files.
    let own_image = upload_ready(&a_token, "message", "own-image.png").await;
    let (status, body) = add_favorite(&app, &a_token, own_image, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "wrong purpose: {body}");
    assert_eq!(body["error"]["code"], "file_unavailable");
    // Strict body validation.
    for bad in [
        json!({"file_id": sticker_file.to_string(), "extra": 1}),
        json!({"file_id": sticker_file.to_string(), "user_id": d.to_string()}),
        json!({"file_id": sticker_file.to_string(), "source_message_id": 1}),
        json!({"file_id": 123}),
        json!({}),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            "/v1/stickers/favorites",
            Some(&a_token),
            Some(bad.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body {bad}: {body}");
        assert_eq!(body["error"]["code"], "invalid_request");
    }
    let (status, _) = call(
        &app,
        "POST",
        "/v1/stickers/favorites",
        None,
        Some(json!({"file_id": sticker_file.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // No HTTP GET favorite list exists.
    let (status, body) = call(&app, "GET", "/v1/stickers/favorites", Some(&a_token), None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");
    assert_eq!(body["error"]["code"], "method_not_allowed");

    // --- owner-upload favorite path (no source) -----------------------------
    let own_sticker = upload_ready(&b_token, "sticker", "own.png").await;
    let (status, owner_added) = add_favorite(&app, &b_token, own_sticker, None).await;
    assert_eq!(status, StatusCode::OK, "owner favorite: {owner_added}");
    let owner_row = favorite_row(&pool, b, own_sticker)
        .await
        .expect("owner favorite row");
    assert!(owner_row.2.is_none());
    let owner_events = user_outbox(&pool, b).await;
    assert_eq!(owner_events.len(), 1);
    assert_eq!(owner_events[0].0, "file.reference.confirmed");
    assert_eq!(owner_events[0].3, owner_row.0);

    // --- grants: active favorite independent of source room -----------------
    let (status, favorite_grants) = grants(
        &app,
        &a_token,
        json!([{"file_id": sticker_file.to_string(), "context": {"kind": "sticker_favorite"}}]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "favorite grant: {favorite_grants}");
    let grant_list = favorite_grants["grants"].as_array().unwrap();
    assert_eq!(grant_list.len(), 1);
    let active_grant = grant_list[0]["grant"].as_str().expect("grant").to_string();
    let claims = verify_grant_claims(&active_grant);
    assert_eq!(claims["purpose"], "sticker_favorite");
    assert_eq!(claims["fid"], sticker_file.to_string());
    assert_eq!(claims["sub"], a.to_string());
    assert_eq!(
        claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
        30
    );
    // The real Files service accepts the Collaboration grant for the favorite.
    let (status, metadata) = files_metadata(
        &a_token,
        json!([{"file_id": sticker_file.to_string(), "grant": active_grant}]),
    )
    .await;
    assert_eq!(
        status, 200,
        "Files metadata with favorite grant: {metadata}"
    );
    assert_eq!(metadata["files"].as_array().unwrap().len(), 1);
    assert_eq!(metadata["files"][0]["id"], sticker_file.to_string());
    // A user without an active favorite gets no grant for that file.
    let (status, d_grant) = grants(
        &app,
        &d_token,
        json!([{"file_id": sticker_file.to_string(), "context": {"kind": "sticker_favorite"}}]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(d_grant["grants"].as_array().unwrap().is_empty());
    // Mixed requests: only active favorites are returned; ≤50 limit enforced.
    let (status, mixed) = grants(
        &app,
        &a_token,
        json!([
            {"file_id": sticker_file.to_string(), "context": {"kind": "sticker_favorite"}},
            {"file_id": other_sticker.to_string(), "context": {"kind": "sticker_favorite"}},
            {"file_id": other_sticker.to_string(), "context": {"kind": "message", "message_id": next_test_id(6303)}}
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(mixed["grants"].as_array().unwrap().len(), 1);
    let mut fifty = Vec::new();
    for _ in 0..50 {
        fifty.push(
            json!({"file_id": sticker_file.to_string(), "context": {"kind": "sticker_favorite"}}),
        );
    }
    let (status, fifty_body) = grants(&app, &a_token, Value::Array(fifty)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fifty_body["grants"].as_array().unwrap().len(), 50);
    let mut fifty_one = Vec::new();
    for _ in 0..51 {
        fifty_one.push(
            json!({"file_id": sticker_file.to_string(), "context": {"kind": "sticker_favorite"}}),
        );
    }
    let (status, body) = grants(&app, &a_token, Value::Array(fifty_one)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // --- Files verify favorite branch ---------------------------------------
    let files_caller = env("SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN");
    let verify_item = |file: SnowflakeId, scope: Value, version: i64| json!({"file_id": file.to_string(), "ref_type": "sticker_favorite", "ref_id": a.to_string(), "scope_id": scope, "ref_version": version});
    let (status, verify) = verify_references(
        &app,
        &files_caller,
        json!([
            verify_item(sticker_file, Value::Null, version),
            verify_item(sticker_file, Value::Null, version + 1),
            {"file_id": other_sticker.to_string(), "ref_type": "sticker_favorite", "ref_id": a.to_string(), "ref_version": 1}
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "verify favorites: {verify}");
    let items = verify["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["active"], true, "active favorite matches version");
    assert_eq!(items[0]["current_version"], version);
    assert_eq!(items[0].as_object().unwrap().len(), 5);
    assert_eq!(items[1]["active"], false, "stale version is inactive");
    assert_eq!(items[1]["current_version"], version);
    assert_eq!(items[2]["active"], false, "no favorite row is inactive");
    assert_eq!(items[2]["current_version"], 0);
    // scope_id is required for message/room_avatar and rejected for favorites.
    let (status, _) = verify_references(
        &app,
        &files_caller,
        json!([{"file_id": sticker_file.to_string(), "ref_type": "sticker_favorite", "ref_id": a.to_string(), "scope_id": room.to_string(), "ref_version": version}]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = verify_references(
        &app,
        &files_caller,
        json!([{"file_id": sticker_file.to_string(), "ref_type": "message", "ref_id": sticker_message.to_string(), "ref_version": 1}]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // --- cancel: tombstone, higher version, release Outbox, idempotency -----
    let old_saved_at = favorite_row(&pool, a, sticker_file).await.unwrap().1;
    let (status, body) = remove_favorite(&app, &a_token, sticker_file).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "cancel: {body}");
    let tomb = favorite_row(&pool, a, sticker_file)
        .await
        .expect("tombstone row");
    assert!(
        tomb.0 > version,
        "cancel allocates a higher favorite version"
    );
    assert!(tomb.2.is_some(), "cancel keeps a tombstone with removed_at");
    assert_eq!(tomb.1, old_saved_at, "cancel keeps the original saved_at");
    let cancel_events = user_outbox(&pool, a).await;
    assert_eq!(cancel_events.len(), 2);
    let released = cancel_events
        .iter()
        .find(|row| row.0 == "file.reference.released")
        .expect("release event");
    assert_eq!(released.1, "user");
    assert_eq!(released.2, a);
    assert_eq!(released.3, tomb.0);
    assert_eq!(
        released.4,
        json!({
            "ref_type": "sticker_favorite",
            "ref_id": a.to_string(),
            "ref_version": tomb.0,
            "file_ids": [sticker_file.to_string()]
        })
    );
    // Repeated cancel and unknown file cancel are idempotent 204 with no events.
    let (status, _) = remove_favorite(&app, &a_token, sticker_file).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = remove_favorite(&app, &a_token, next_test_id(6304)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(user_outbox(&pool, a).await.len(), 2);
    assert_eq!(
        favorite_row(&pool, a, sticker_file).await.unwrap().0,
        tomb.0
    );
    // New grants are omitted immediately after cancel; Files still honors a
    // previously issued grant within its remaining TTL.
    let (status, canceled_grant) = grants(
        &app,
        &a_token,
        json!([{"file_id": sticker_file.to_string(), "context": {"kind": "sticker_favorite"}}]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(canceled_grant["grants"].as_array().unwrap().is_empty());
    let (status, old_grant_metadata) = files_metadata(
        &a_token,
        json!([{"file_id": sticker_file.to_string(), "grant": active_grant}]),
    )
    .await;
    assert_eq!(
        status, 200,
        "old grant valid within 30s TTL: {old_grant_metadata}"
    );
    assert_eq!(old_grant_metadata["files"].as_array().unwrap().len(), 1);
    // Verify after cancel: inactive with the tombstone version.
    let (status, verify_after) = verify_references(
        &app,
        &files_caller,
        json!([verify_item(sticker_file, Value::Null, version)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let item = &verify_after["items"][0];
    assert_eq!(item["active"], false);
    assert_eq!(item["current_version"], tomb.0);

    // --- re-add with a higher version; old request cannot revive/overwrite --
    let (status, readded) = add_favorite(&app, &a_token, sticker_file, Some(sticker_message)).await;
    assert_eq!(status, StatusCode::OK, "re-add: {readded}");
    let active = favorite_row(&pool, a, sticker_file)
        .await
        .expect("re-added row");
    assert!(active.0 > tomb.0, "re-add gets a higher version");
    assert!(active.2.is_none(), "re-add clears removed_at");
    assert!(active.1 >= old_saved_at);
    let events_after_readd = user_outbox(&pool, a).await;
    assert_eq!(events_after_readd.len(), 3);
    assert_eq!(
        events_after_readd.last().unwrap().4,
        json!({
            "ref_type": "sticker_favorite",
            "ref_id": a.to_string(),
            "ref_version": active.0,
            "file_ids": [sticker_file.to_string()]
        })
    );
    let (status, grant_after_readd) = grants(
        &app,
        &a_token,
        json!([{"file_id": sticker_file.to_string(), "context": {"kind": "sticker_favorite"}}]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(grant_after_readd["grants"].as_array().unwrap().len(), 1);
    let (status, verify_readd) = verify_references(
        &app,
        &files_caller,
        json!([
            verify_item(sticker_file, Value::Null, active.0),
            verify_item(sticker_file, Value::Null, tomb.0)
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(verify_readd["items"][0]["active"], true);
    assert_eq!(verify_readd["items"][1]["active"], false);

    // --- source recall / leave / disband do not delete active favorites -----
    // C favorites B's second sticker message, then B recalls it.
    let (status, c_added) = add_favorite(&app, &c_token, other_sticker, Some(second_message)).await;
    assert_eq!(status, StatusCode::OK, "C favorite: {c_added}");
    let (status, _) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/messages/{second_message}/recall"),
        Some(&b_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let c_row = favorite_row(&pool, c, other_sticker)
        .await
        .expect("C favorite after recall");
    assert!(
        c_row.2.is_none(),
        "source recall must not delete the favorite"
    );
    let (status, c_grant) = grants(
        &app,
        &c_token,
        json!([{"file_id": other_sticker.to_string(), "context": {"kind": "sticker_favorite"}}]),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "C grant after source recall: {c_grant}"
    );
    assert_eq!(
        c_grant["grants"].as_array().unwrap().len(),
        1,
        "favorite grant independent of source"
    );
    // The recalled source message itself still refuses a new favorite.
    let (status, body) = add_favorite(&app, &a_token, other_sticker, Some(second_message)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "recalled source: {body}");
    assert_eq!(body["error"]["code"], "sticker_favorite_source_not_visible");
    // A's favorite remains active after C self-leaves and after group disband.
    let c_epoch: i64 = sqlx::query_scalar(
        "SELECT membership_epoch FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room}/members/{c}?expected_epoch={c_epoch}"),
        Some(&c_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Re-entry does not restore visibility of the old source message.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/members"),
        Some(&a_token),
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // Cancel C's favorite, then the recalled + old-join_seq source message must
    // not qualify a new favorite.
    let (status, _) = remove_favorite(&app, &c_token, other_sticker).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, hidden) = add_favorite(&app, &c_token, other_sticker, Some(second_message)).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "hidden source after re-entry: {hidden}"
    );
    assert_eq!(
        hidden["error"]["code"],
        "sticker_favorite_source_not_visible"
    );
    let acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room)
        .fetch_one(&pool)
        .await
        .unwrap();
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room}?expected_acl_version={acl_version}"),
        Some(&a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, after_disband_grant) = grants(
        &app,
        &a_token,
        json!([{"file_id": sticker_file.to_string(), "context": {"kind": "sticker_favorite"}}]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        after_disband_grant["grants"].as_array().unwrap().len(),
        1,
        "disband keeps favorite grants"
    );
    let still_active = favorite_row(&pool, a, sticker_file).await.unwrap();
    assert!(still_active.2.is_none());

    pool.close().await;
    fpool.close().await;
}

#[tokio::test]
async fn sticker_send_qualification_owner_or_active_favorite_is_real() {
    let (app, pool) = test_app(6311).await;
    let fpool = files_db().await;
    let (a, a_token) = identity_user("ssa").await;
    let (b, b_token) = identity_user("ssb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let room = create_group(&app, &a_token, &[b]).await;

    let sticker_file = upload_ready(&b_token, "sticker", "s.png").await;
    let image_file = upload_ready(&b_token, "message", "i.png").await;
    let (status, sticker_msg) =
        send_message(&app, &b_token, room, "owner-stk", "sticker", sticker_file).await;
    assert_eq!(status, StatusCode::OK, "owner sticker: {sticker_msg}");
    let sticker_message = snowflake_id(&sticker_msg["message_id"]);

    // A (member, not owner) favorites B's sticker, then sends it as a sticker.
    let (status, added) = add_favorite(&app, &a_token, sticker_file, Some(sticker_message)).await;
    assert_eq!(status, StatusCode::OK, "A favorite: {added}");
    let favorite_version = favorite_row(&pool, a, sticker_file).await.unwrap().0;
    let (status, ack) =
        send_message(&app, &a_token, room, "fav-send-1", "sticker", sticker_file).await;
    assert_eq!(status, StatusCode::OK, "favorite send: {ack}");
    let message_id = snowflake_id(&ack["message_id"]);
    let stored: (String, String) =
        sqlx::query_as("SELECT content_type, content FROM messages WHERE id = $1")
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        stored,
        (
            "sticker".into(),
            format!("{{\"file_id\":\"{sticker_file}\"}}")
        )
    );
    // Files holds the message reference (use_basis=favorite accepted by Files).
    let message_ref: (Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT scope_id, ref_version FROM file_references \
         WHERE file_id = $1 AND ref_type = 'message' AND ref_id = $2",
    )
    .bind(sticker_file)
    .bind(message_id)
    .fetch_one(&fpool)
    .await
    .expect("message reference reserved with favorite basis");
    assert_eq!(message_ref.0, Some(room));
    assert_eq!(message_ref.1, 1);
    // Message.confirmed outbox uses the existing message aggregate.
    let message_event: Value = sqlx::query_scalar(
        "SELECT payload FROM outbox_events WHERE event_type = 'file.reference.confirmed' \
         AND aggregate_type = 'message' AND aggregate_id = $1",
    )
    .bind(message_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        message_event,
        json!({
            "ref_type": "message",
            "ref_id": message_id.to_string(),
            "scope_id": room.to_string(),
            "ref_version": 1,
            "file_ids": [sticker_file.to_string()]
        })
    );

    // Cancel A's favorite, then: old key replay returns the original ACK, a new
    // key is rejected (no owner/favorite qualification), no partial writes.
    let (status, _) = remove_favorite(&app, &a_token, sticker_file).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let counters_before = room_counters(&pool, room).await;
    let outbox_before = outbox_for_room(&pool, room).await.len();
    let (status, replay) =
        send_message(&app, &a_token, room, "fav-send-1", "sticker", sticker_file).await;
    assert_eq!(status, StatusCode::OK, "old ACK replay: {replay}");
    assert_eq!(replay["message_id"], ack["message_id"]);
    let (status, rejected) =
        send_message(&app, &a_token, room, "fav-send-2", "sticker", sticker_file).await;
    assert_eq!(status, StatusCode::CONFLICT, "no qualification: {rejected}");
    assert_eq!(rejected["error"]["code"], "file_unavailable");
    assert_eq!(counters_before, room_counters(&pool, room).await);
    assert_eq!(outbox_before, outbox_for_room(&pool, room).await.len());
    let new_key_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages WHERE room_id = $1 AND client_msg_id = 'fav-send-2'",
    )
    .bind(room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(new_key_rows, 0);

    // Image and file messages remain owner-only for A.
    let (status, image_rejected) =
        send_message(&app, &a_token, room, "img-non-owner", "image", image_file).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "non-owner image: {image_rejected}"
    );
    assert_eq!(image_rejected["error"]["code"], "file_unavailable");

    // Owner B can still send the sticker without any favorite (owner basis).
    let (status, owner_ack) =
        send_message(&app, &b_token, room, "owner-again", "sticker", sticker_file).await;
    assert_eq!(status, StatusCode::OK, "owner send: {owner_ack}");

    // Sending while actively favorited uses the favorite basis; then race a
    // send with cancel and verify only consistent outcomes.
    let (status, _) = add_favorite(&app, &a_token, sticker_file, Some(sticker_message)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, race_ack) = send_message(
        &app,
        &a_token,
        room,
        "fav-before-race",
        "sticker",
        sticker_file,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "favorite send: {race_ack}");
    let race_file_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE file_id = $1 AND ref_type = 'message' AND scope_id = $2",
    )
    .bind(sticker_file)
    .bind(room)
    .fetch_one(&fpool)
    .await
    .unwrap();
    assert!(
        race_file_rows >= 2,
        "message refs independent from favorite ref"
    );
    // Concurrent send + cancel: both outcomes are legitimate; never a partial message.
    let app_one = app.clone();
    let token_one = a_token.clone();
    let uri_one = format!("/v1/rooms/{room}/messages");
    let body_one = json!({"client_msg_id": "fav-race", "content_type": "sticker", "content": format!("{{\"file_id\":\"{sticker_file}\"}}")});
    let app_two = app.clone();
    let token_two = a_token.clone();
    let uri_two = format!("/v1/stickers/favorites/{sticker_file}");
    let (send_result, cancel_result) = tokio::join!(
        async move { call(&app_one, "POST", &uri_one, Some(&token_one), Some(body_one)).await },
        async move { call(&app_two, "DELETE", &uri_two, Some(&token_two), None).await }
    );
    assert_eq!(
        cancel_result.0,
        StatusCode::NO_CONTENT,
        "cancel race: {cancel_result:?}"
    );
    match send_result.0 {
        StatusCode::OK => {
            let message_id = snowflake_id(&send_result.1["message_id"]);
            let rows: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM messages WHERE id = $1 AND content_type = 'sticker'",
            )
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(rows, 1);
        }
        StatusCode::CONFLICT => {
            let rows: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM messages WHERE room_id = $1 AND client_msg_id = 'fav-race'",
            )
            .bind(room)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(rows, 0, "failed favorite send writes no message");
        }
        other => panic!(
            "unexpected concurrent send status {other}: {:?}",
            send_result.1
        ),
    }
    let final_favorite = favorite_row(&pool, a, sticker_file).await.unwrap();
    assert!(final_favorite.2.is_some(), "cancel wins the favorite state");
    // The cancel release event references the new tombstone version.
    let events = user_outbox(&pool, a).await;
    assert_eq!(events.last().unwrap().0, "file.reference.released");
    assert!(events.last().unwrap().3 > favorite_version);

    pool.close().await;
    fpool.close().await;
}

async fn outbox_for_room(
    pool: &PgPool,
    room_id: SnowflakeId,
) -> Vec<(String, String, SnowflakeId, i64, Value)> {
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
    .bind(room_id.to_string())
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

#[tokio::test]
async fn sync_v5_favorite_page_tokens_and_keyset_are_real() {
    let (app, pool) = test_app(6321).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("sya").await;
    let (b, b_token) = identity_user("syb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    // A favorites three of their own sticker uploads (owner path), cancels one.
    let mut active_files = Vec::new();
    for index in 0..3 {
        let file = upload_ready(&a_token, "sticker", &format!("sync-{index}.png")).await;
        let (status, body) = add_favorite(&app, &a_token, file, None).await;
        assert_eq!(status, StatusCode::OK, "favorite {index}: {body}");
        active_files.push(file);
    }
    let (status, _) = remove_favorite(&app, &a_token, active_files[1]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let mut expected_active = vec![active_files[0], active_files[2]];
    expected_active.sort();
    let device = next_test_id(6322);
    let session = next_test_id(6323);

    // Page through the complete v5 round with limit=1.
    let mut since: Option<String> = None;
    let mut collected: Vec<Value> = Vec::new();
    let mut complete_token = None;
    for page_index in 0..80 {
        let (status, page) = sync_call(
            &app,
            &service_token,
            a,
            device,
            session,
            since.as_deref(),
            1,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "sync page {page_index}: {page}");
        let token = page["token"].as_str().expect("token").to_string();
        assert!(token.starts_with("v5."), "sync token must be v5: {token}");
        for segment in [
            "control",
            "rooms",
            "contacts",
            "friend_requests",
            "blocks",
            "sticker_favorites",
        ] {
            assert!(
                page[segment]["items"].is_array(),
                "segment {segment}: {page}"
            );
            assert!(page[segment]["has_more"].is_boolean());
        }
        collected.extend(
            page["sticker_favorites"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
        let done = [
            "control",
            "rooms",
            "contacts",
            "friend_requests",
            "blocks",
            "sticker_favorites",
        ]
        .iter()
        .all(|segment| page[segment]["has_more"] == false);
        since = Some(token.clone());
        if done {
            complete_token = Some(token);
            break;
        }
    }
    assert!(complete_token.is_some(), "v5 sync round must complete");
    let ids: Vec<SnowflakeId> = collected
        .iter()
        .map(|item| snowflake_id(&item["file_id"]))
        .collect();
    assert_eq!(
        ids, expected_active,
        "only active rows, ordered by file_id; tombstones absent"
    );
    for item in &collected {
        let object = item.as_object().unwrap();
        assert_eq!(object.len(), 2, "favorite sync item shape: {item}");
        assert!(item["saved_at"].is_string());
        assert!(item.get("favorite_version").is_none());
        assert!(item.get("removed_at").is_none());
        assert!(item.get("user_id").is_none());
    }
    // The completed token starts a fresh round on the next call.
    let (status, next_round) = sync_call(
        &app,
        &service_token,
        a,
        device,
        session,
        complete_token.as_deref(),
        100,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "new round: {next_round}");
    assert_eq!(next_round["sticker_favorites"]["has_more"], false);
    assert_eq!(
        next_round["sticker_favorites"]["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Room after_change uses the shared v5 codec.
    let (status, group) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        Some(
            json!({"type": "group", "name": format!("Sync v5 {}", unique("g")), "member_ids": [b]}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "group: {group}");
    let room_id = snowflake_id(&group["id"]);
    let (status, history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let change_token = history["change_token"].as_str().unwrap().to_string();
    assert!(
        change_token.starts_with("v5."),
        "room token v5: {change_token}"
    );
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?after_change=not-a-room-token"),
        Some(&a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_cursor");
    pool.close().await;
}

#[tokio::test]
async fn concurrent_favorite_add_remove_keeps_highest_version_and_consistent_outbox() {
    let (app, pool) = test_app(6331).await;
    let (a, a_token) = identity_user("sca").await;
    let file = upload_ready(&a_token, "sticker", "race.png").await;
    let (status, body) = add_favorite(&app, &a_token, file, None).await;
    assert_eq!(status, StatusCode::OK, "initial favorite: {body}");
    let mut observed_conflict = false;
    for round in 0..6 {
        let mut handles = Vec::new();
        for index in 0..4 {
            let app = app.clone();
            let token = a_token.clone();
            handles.push(tokio::spawn(async move {
                if index % 2 == 0 {
                    add_favorite(&app, &token, file, None).await
                } else {
                    remove_favorite(&app, &token, file).await
                }
            }));
        }
        for handle in handles {
            let (status, body) = handle.await.unwrap();
            match status {
                StatusCode::OK | StatusCode::NO_CONTENT => {}
                StatusCode::CONFLICT => {
                    assert_eq!(body["error"]["code"], "sticker_favorite_version_conflict");
                    observed_conflict = true;
                }
                other => panic!("unexpected concurrent favorite status {other}: {body}"),
            }
        }
        let row = favorite_row(&pool, a, file)
            .await
            .expect("favorite row survives concurrency");
        let events = user_outbox(&pool, a).await;
        let last = events.last().expect("at least one favorite event");
        assert_eq!(last.2, a);
        assert_eq!(
            last.3, row.0,
            "round {round}: outbox version matches row version"
        );
        let expected_type = if row.2.is_some() {
            "file.reference.released"
        } else {
            "file.reference.confirmed"
        };
        assert_eq!(
            last.0, expected_type,
            "round {round}: last outbox event matches current favorite state"
        );
        assert_eq!(
            last.4,
            json!({
                "ref_type": "sticker_favorite",
                "ref_id": a.to_string(),
                "ref_version": row.0,
                "file_ids": [file.to_string()]
            })
        );
        let rows: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM user_sticker_favorites WHERE user_id = $1 AND file_id = $2",
        )
        .bind(a)
        .bind(file)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(rows, 1, "exactly one natural-key row");
        let versions: Vec<i64> = sqlx::query_scalar(
            "SELECT aggregate_version FROM outbox_events \
             WHERE aggregate_type = 'user' AND aggregate_id = $1 \
               AND event_type IN ('file.reference.confirmed', 'file.reference.released') \
             ORDER BY created_at, id",
        )
        .bind(a)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!(
            versions.windows(2).all(|pair| pair[1] > pair[0]),
            "round {round}: committed favorite event versions strictly increase: {versions:?}"
        );
    }
    // Conflict is an expected outcome under some interleavings; if it was not
    // observed, the sequential conflict semantics are still covered elsewhere.
    let _ = observed_conflict;
    pool.close().await;
}
