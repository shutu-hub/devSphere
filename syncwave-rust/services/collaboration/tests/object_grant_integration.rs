#![cfg(feature = "integration")]

use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{sync::Arc, time::Duration};
use syncwave_collaboration::build_router_with_generator;
use syncwave_platform::{
    health::Dependencies,
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
};
use tower::ServiceExt;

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

async fn db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&env("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("collaboration runtime PostgreSQL")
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
    let password = "Correct-Horse-Object-Grant-1";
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
            "device": {"name": "object grant integration", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
    assert_eq!(login.status(), reqwest::StatusCode::OK);
    let body: Value = login.json().await.unwrap();
    let user_id = body["user"]["id"]
        .as_str()
        .expect("snowflake user id")
        .parse::<SnowflakeId>()
        .expect("valid user id");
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

async fn grants(app: &Router, token: &str, items: Value) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/v1/file-grants",
        Some(token),
        &[],
        Some(json!({"items": items})),
    )
    .await
}

fn message_grant_item(file_id: SnowflakeId, message_id: SnowflakeId) -> Value {
    json!({"file_id": file_id, "context": {"kind": "message", "message_id": message_id}})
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

fn png_bytes() -> Vec<u8> {
    STANDARD.decode(PNG_1X1_BASE64).expect("PNG fixture")
}

async fn upload_file(token: &str, name: &str, bytes: &[u8]) -> SnowflakeId {
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .no_proxy()
        .build()
        .expect("Files HTTP client");
    let response = client
        .post(format!("{base}/v1/files"))
        .bearer_auth(token)
        .header("x-syncwave-purpose", "message")
        .header("x-syncwave-filename", name)
        .header("content-length", bytes.len().to_string())
        .header("content-type", "application/octet-stream")
        .body(bytes.to_vec())
        .send()
        .await
        .expect("real Files upload");
    let status = response.status().as_u16();
    let value: Value = response.json().await.unwrap_or(Value::Null);
    assert_eq!(status, 201, "Files upload: {value}");
    snowflake_id(&value["id"])
}

async fn access_url(token: &str, file_id: SnowflakeId, grant: Option<&str>) -> (u16, Value) {
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .no_proxy()
        .build()
        .expect("Files HTTP client");
    let mut request = client
        .post(format!("{base}/v1/object/access-url"))
        .bearer_auth(token)
        .json(&json!({"file_id": file_id}));
    if let Some(grant) = grant {
        request = request.header("x-syncwave-file-grant", grant);
    }
    let response = request.send().await.expect("real Files access URL request");
    let status = response.status().as_u16();
    let value: Value = response.json().await.unwrap_or(Value::Null);
    (status, value)
}

async fn fetch_url(url: &str) -> reqwest::Response {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .no_proxy()
        .build()
        .expect("object fetch client")
        .get(url)
        .send()
        .await
        .expect("real object GET")
}

#[tokio::test]
async fn current_message_membership_controls_real_file_grants_and_object_access() {
    let (app, deps): (Router, Arc<Dependencies>) =
        build_router_with_generator(test_generator(6201))
            .await
            .expect("real Collaboration assembly");
    let pool = db().await;
    let (_a, a_token) = identity_user("oga").await;
    let (b, b_token) = identity_user("ogb").await;
    let (c, c_token) = identity_user("ogc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let room = create_group(&app, &a_token, "Object grant group", &[b, c]).await;

    // The file is a real Files object in real MinIO; the message row below is
    // the persisted form of a file message whose File reference is owned by
    // Collaboration. Only the Facts needed for grant issuance are seeded.
    let png = png_bytes();
    let file_id = upload_file(&b_token, "object-grant.png", &png).await;
    let generator = test_generator(6202);
    let message_id = generator.next().unwrap();
    let client_msg_id = unique("grantmsg");
    let content = format!("{{\"file_id\":\"{file_id}\"}}");
    let mut tx = pool.begin().await.expect("fixture transaction");
    let room_seq: i64 =
        sqlx::query_scalar("SELECT last_seq + 1 FROM rooms WHERE id = $1 FOR UPDATE")
            .bind(room)
            .fetch_one(&mut *tx)
            .await
            .expect("next room_seq");
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES ($1, $2, $3, $4, $5, $6, 'image', $7)",
    )
    .bind(message_id)
    .bind(room)
    .bind(room_seq)
    .bind(b)
    .bind(&client_msg_id)
    .bind(vec![0u8; 32])
    .bind(&content)
    .execute(&mut *tx)
    .await
    .expect("persisted fixture message");
    let change_seq: i64 = sqlx::query_scalar(
        "UPDATE rooms SET last_seq = $2, last_change_seq = last_change_seq + 1, \
         last_activity_at = now() WHERE id = $1 RETURNING last_change_seq",
    )
    .bind(room)
    .bind(room_seq)
    .fetch_one(&mut *tx)
    .await
    .expect("room cursor update");
    sqlx::query(
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES ($1, $2, 'message.created', $3, 1)",
    )
    .bind(room)
    .bind(change_seq)
    .bind(message_id)
    .execute(&mut *tx)
    .await
    .expect("room event fixture");
    tx.commit().await.expect("commit fixture");

    // Current member C gets a real short-lived grant for the persisted message,
    // then reads the real object through the Files access-URL endpoint.
    let (status, granted) = grants(
        &app,
        &c_token,
        json!([message_grant_item(file_id, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "grants before removal: {granted}");
    let grant_list = granted["grants"].as_array().unwrap();
    assert_eq!(grant_list.len(), 1);
    let grant = grant_list[0]["grant"].as_str().unwrap().to_string();
    let (status, access) = access_url(&c_token, file_id, Some(&grant)).await;
    assert_eq!(status, 200, "Files access URL with real grant: {access}");
    let fetched = fetch_url(access["url"].as_str().unwrap()).await;
    assert!(fetched.status().is_success());
    assert_eq!(fetched.bytes().await.unwrap(), png);
    let redirect_path = format!(
        "{}/v1/object/redirect/{file_id}",
        env("SYNCWAVE_FILES_INTERNAL_URL")
    );
    let redirect_client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let redirect = redirect_client
        .get(&redirect_path)
        .bearer_auth(&c_token)
        .header("x-syncwave-file-grant", &grant)
        .send()
        .await
        .unwrap();
    assert_eq!(redirect.status(), reqwest::StatusCode::FOUND);
    let location = redirect
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .expect("authorized redirect Location")
        .to_string();
    let redirected = fetch_url(&location).await;
    assert!(redirected.status().is_success());
    assert_eq!(redirected.bytes().await.unwrap(), png);
    let (status, denied) = access_url(&c_token, file_id, None).await;
    assert_eq!(
        status, 404,
        "bound-context read without grant must be denied"
    );
    assert!(denied.get("url").is_none());
    let redirect = redirect_client
        .get(&redirect_path)
        .bearer_auth(&c_token)
        .send()
        .await
        .unwrap();
    assert_eq!(redirect.status(), reqwest::StatusCode::NOT_FOUND);
    assert!(redirect.headers().get("location").is_none());

    // Removing C from the room stops new grants and Files rejects new access;
    // the Message reference is not released by membership removal.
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
        json!([message_grant_item(file_id, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(removed_grant["grants"].as_array().unwrap().is_empty());
    let (status, denied_after_removal) = access_url(&c_token, file_id, None).await;
    assert_eq!(status, 404, "removed member has no current grant");
    assert!(denied_after_removal.get("url").is_none());
    let release_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events \
         WHERE event_type = 'file.reference.released' AND payload->>'ref_id' = $1",
    )
    .bind(message_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        release_events, 0,
        "member removal does not release file refs"
    );

    // Recalling the message stops new grants for all remaining members and
    // emits the Files reference release fact; Files still requires a current
    // grant for any access request after the earlier grant expires.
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
    assert_eq!(recalled["version"], 2);
    assert!(recalled["recalled_at"].is_string());
    let (status, after_recall) = grants(
        &app,
        &a_token,
        json!([message_grant_item(file_id, message_id)]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(after_recall["grants"].as_array().unwrap().is_empty());
    let release_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events \
         WHERE event_type = 'file.reference.released' AND payload->>'ref_id' = $1",
    )
    .bind(message_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        release_events, 1,
        "recall emits one Files reference release"
    );
    let recalled_row: (String, bool) =
        sqlx::query_as("SELECT content, recalled_at IS NOT NULL FROM messages WHERE id = $1")
            .bind(message_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(recalled_row, (String::new(), true));
    let (status, recalled_files_denied) = access_url(&a_token, file_id, None).await;
    assert_eq!(status, 404, "recalled message member has no new grant");
    assert!(recalled_files_denied.get("url").is_none());

    deps.close().await;
    pool.close().await;
}
