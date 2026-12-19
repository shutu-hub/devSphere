use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use chrono::{Duration, Utc};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration as StdDuration;
use syncwave_collaboration::build_router_with_generator;
use syncwave_platform::{
    health::Dependencies,
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
};
use tower::ServiceExt;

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
        .acquire_timeout(StdDuration::from_secs(5))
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
    let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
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
    content_type: Option<&str>,
    bearer: Option<&str>,
    body: &str,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(Method::from_bytes(method.as_bytes()).unwrap())
        .uri(uri);
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    if let Some(token) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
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
            "device": {"name": "S3 collaboration test", "platform": "test"}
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

/// Establishes a real friendship through the public contact write APIs.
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

async fn send(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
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
            "content_type": "text/plain",
            "content": content
        })),
    )
    .await
}

#[tokio::test]
async fn direct_and_group_rooms_members_epochs_and_outbox_are_real() {
    let (app, deps) = test_app(4001).await;
    let pool = db().await;
    let (a, a_token) = identity_user("ica").await;
    let (b, b_token) = identity_user("icb").await;
    let (c, c_token) = identity_user("icc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;

    // Direct rooms are unique for the unordered pair and immutable.
    let (status, direct) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create direct: {direct}");
    assert_eq!(direct["membership"]["role"], "member");
    let direct_id = snowflake_id(&direct["id"]);
    let (status, again) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snowflake_id(&again["id"]), direct_id);
    let (status, reverse) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&b_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [a]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snowflake_id(&reverse["id"]), direct_id);
    let pair_count: i64 = sqlx::query_scalar("SELECT count(*) FROM room_pairs WHERE room_id = $1")
        .bind(direct_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(pair_count, 1);
    let direct_outbox: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'room.created'",
    )
    .bind(direct_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(direct_outbox, 1);
    let direct_created: Value = sqlx::query_scalar(
        "SELECT payload FROM outbox_events \
         WHERE aggregate_id = $1 AND event_type = 'room.created'",
    )
    .bind(direct_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(direct_created["type"], "direct");
    assert!(direct_created["name"].is_null());
    assert_eq!(direct_created["members"].as_array().unwrap().len(), 2);
    assert_eq!(direct_created["acl_version"], 1);
    let direct_controls: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_control_events WHERE room_id = $1")
            .bind(direct_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(direct_controls, 2);
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{direct_id}/members/{a}?expected_epoch=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "direct_members_immutable");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{direct_id}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": (Utc::now() + Duration::minutes(5)).to_rfc3339(), "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "direct_members_immutable");

    let group = create_group(&app, &a_token, "S3 group", &[b]).await;
    assert_eq!(group["membership"]["role"], "owner");
    let group_id = snowflake_id(&group["id"]);
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&b_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "friendship_required");
    make_friends(&app, &b_token, &c_token, c).await;
    let (status, added) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&b_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "add C: {added}");
    assert_eq!(added["membership_epoch"], 1);
    assert_eq!(added["join_seq"], 0);
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group_id}/members/{a}?expected_epoch=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": next_test_id(4101)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_member");
    let fake_members: Vec<SnowflakeId> = {
        let generator = test_generator(4102);
        (0..500)
            .map(|_| generator.next().expect("fake member id"))
            .collect()
    };
    let (status, body) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Too large",
            "member_ids": fake_members
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "room_member_limit");

    // Remove, rejoin with a new epoch, stale-epoch protection, mute and owner rules.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group_id}/members/{c}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let left: Option<chrono::DateTime<Utc>> = sqlx::query_scalar(
        "SELECT left_at FROM room_members WHERE room_id = $1 AND user_id = $2 AND membership_epoch = 1",
    )
    .bind(group_id)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(left.is_some());
    let (status, readded) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(readded["membership_epoch"], 2);
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group_id}/members/{c}?expected_epoch=1"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "membership_epoch_conflict");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "member_exists");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{group_id}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "membership_epoch_conflict");
    let muted_until = (Utc::now() + Duration::minutes(10)).to_rfc3339();
    let (status, muted) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{group_id}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": muted_until, "expected_epoch": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(muted["muted_until"].as_str().is_some());
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{group_id}/members/{a}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "owner_cannot_be_muted");
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group_id}/members/{a}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "owner_cannot_leave");
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group_id}/members/{c}?expected_epoch=2"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(group_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(acl_version, 6);
    let active_members: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(group_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_members, 2);
    let group_events: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_control_events WHERE room_id = $1")
            .bind(group_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(group_events, 6);
    let changed_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'room.member.changed'",
    )
    .bind(group_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(changed_events, 4);
    let group_created: Value = sqlx::query_scalar(
        "SELECT payload FROM outbox_events \
         WHERE aggregate_id = $1 AND event_type = 'room.created'",
    )
    .bind(group_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(group_created["type"], "group");
    assert_eq!(group_created["acl_version"], 1);
    assert_eq!(group_created["members"].as_array().unwrap().len(), 2);
    let fake_member_generator = test_generator(4103);
    for _ in 0..498 {
        sqlx::query(
            "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
             VALUES ($1, $2, 1, 'member', 0, 0)",
        )
        .bind(group_id)
        .bind(fake_member_generator.next().expect("fake room member id"))
        .execute(&pool)
        .await
        .unwrap();
    }
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "room_member_limit");
    deps.close().await;
}

#[tokio::test]
async fn message_idempotency_visibility_read_and_mute_are_real() {
    let (app, deps) = test_app(4002).await;
    let pool = db().await;
    let (a, a_token) = identity_user("ima").await;
    let (b, b_token) = identity_user("imb").await;
    let (c, c_token) = identity_user("imc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let group = create_group(&app, &a_token, "S3 history", &[b]).await;
    let room_id = snowflake_id(&group["id"]);

    let (status, first) = send(&app, &a_token, room_id, "m1", "one").await;
    assert_eq!(status, StatusCode::OK, "first send: {first}");
    assert_eq!(first["room_seq"], 1);
    let message_id = snowflake_id(&first["message_id"]);
    let (status, duplicate) = send(&app, &a_token, room_id, "m1", "one").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snowflake_id(&duplicate["message_id"]), message_id);
    assert_eq!(duplicate["room_seq"], 1);
    let (status, body) = send(&app, &a_token, room_id, "m1", "different").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "message_conflict");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let (status, second) = send(&app, &a_token, room_id, "m2", "two").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["room_seq"], 2);
    let a_read: i64 = sqlx::query_scalar(
        "SELECT last_read_seq FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(a_read, 2);

    // C joins after two messages: no old history or last-message leakage.
    let (status, added) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(added["join_seq"], 2);
    let (status, empty_history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(empty_history["items"].as_array().unwrap().len(), 0);
    let (status, c_list) = call(&app, "GET", "/v1/rooms", Some(&c_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let c_room = c_list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == room_id)
        .expect("C room list contains group");
    assert!(c_room["last_message"].is_null());
    assert_eq!(c_room["has_unread"], false);
    assert_eq!(c_room["membership"]["join_seq"], 2);

    let (status, b_history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let b_items = b_history["items"].as_array().unwrap();
    assert_eq!(b_items.len(), 2);
    assert_eq!(
        b_items
            .iter()
            .map(|item| item["room_seq"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert!(b_history["next_before_seq"].is_null());
    let (status, page) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?before_seq=2&limit=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["room_seq"], 1);
    let (status, after) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?after_seq=1&limit=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["items"][0]["room_seq"], 2);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?before_seq=2&after_seq=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?after_change=abc"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?limit=0"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (_, third) = send(&app, &a_token, room_id, "m3", "three").await;
    assert_eq!(third["room_seq"], 3);
    let (_, c_history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    let c_seqs: Vec<i64> = c_history["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["room_seq"].as_i64().unwrap())
        .collect();
    assert_eq!(c_seqs, vec![3]);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{c}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");
    let (_, readded) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(readded["membership_epoch"], 2);
    assert_eq!(readded["join_seq"], 3);
    let (_, fourth) = send(&app, &a_token, room_id, "m4", "four").await;
    assert_eq!(fourth["room_seq"], 4);
    let (_, c_history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    let c_seqs: Vec<i64> = c_history["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["room_seq"].as_i64().unwrap())
        .collect();
    assert_eq!(c_seqs, vec![4]);
    let (status, b_list) = call(&app, "GET", "/v1/rooms", Some(&b_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let b_room = b_list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == room_id)
        .expect("B room list contains group");
    assert_eq!(b_room["has_unread"], true);
    assert_eq!(b_room["membership"]["last_read_seq"], 0);
    assert_eq!(b_room["last_message"]["room_seq"], 4);
    assert_eq!(b_room["last_message"]["content"], "four");
    let (status, older_page) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?before_seq=5&limit=2"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let older_seqs: Vec<i64> = older_page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["room_seq"].as_i64().unwrap())
        .collect();
    assert_eq!(older_seqs, vec![3, 4]);
    assert_eq!(older_page["has_more"], true);
    assert_eq!(older_page["next_before_seq"], 3);
    let (status, older_tail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?before_seq=3&limit=2"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tail_seqs: Vec<i64> = older_tail["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["room_seq"].as_i64().unwrap())
        .collect();
    assert_eq!(tail_seqs, vec![1, 2]);
    assert_eq!(older_tail["has_more"], false);
    assert!(older_tail["next_before_seq"].is_null());
    let (status, forward_page) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?after_seq=1&limit=2"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let forward_seqs: Vec<i64> = forward_page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["room_seq"].as_i64().unwrap())
        .collect();
    assert_eq!(forward_seqs, vec![2, 3]);
    assert_eq!(forward_page["has_more"], true);
    assert_eq!(forward_page["next_after_seq"], 3);

    // Monotonic read position and range checks.
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/conversations/{room_id}/read"),
        Some(&b_token),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["last_read_seq"], 2);
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/conversations/{room_id}/read"),
        Some(&b_token),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "read_seq_regression");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/conversations/{room_id}/read"),
        Some(&b_token),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 999})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "read_seq_out_of_range");
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/conversations/{room_id}/read"),
        Some(&b_token),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let b_read: i64 = sqlx::query_scalar(
        "SELECT last_read_seq FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_read, 2);
    let (status, b_existing) = send(&app, &b_token, room_id, "b0", "zero").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b_existing["room_seq"], 5);

    // Mute blocks only new keys; old idempotent ACK remains available.
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": (Utc::now() + Duration::minutes(10)).to_rfc3339(), "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = send(&app, &b_token, room_id, "new-muted", "blocked").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "muted");
    let (status, replay) = send(&app, &b_token, room_id, "b0", "zero").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        snowflake_id(&replay["message_id"]),
        snowflake_id(&b_existing["message_id"])
    );
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, b_send) = send(&app, &b_token, room_id, "b1", "five").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b_send["room_seq"], 6);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{b}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, replay) = send(&app, &b_token, room_id, "b0", "zero").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        snowflake_id(&replay["message_id"]),
        snowflake_id(&b_existing["message_id"])
    );
    let (status, body) = send(&app, &b_token, room_id, "removed-new", "blocked").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (message_count, change_count, outbox_count, control_count, changed_count): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM messages WHERE room_id = $1), \
          (SELECT count(*) FROM room_events WHERE room_id = $1), \
          (SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'message.created'), \
          (SELECT count(*) FROM user_control_events WHERE room_id = $1), \
          (SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'room.member.changed')",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(message_count, 6);
    assert_eq!(change_count, 6);
    assert_eq!(outbox_count, 6);
    assert_eq!(control_count, 6);
    assert_eq!(changed_count, 4);
    let message_payload: Value = sqlx::query_scalar(
        "SELECT payload FROM outbox_events \
         WHERE aggregate_id = $1 AND event_type = 'message.created' \
         AND payload->>'message_id' = $2",
    )
    .bind(room_id)
    .bind(message_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(message_payload["message_id"], message_id.to_string());
    assert_eq!(message_payload["room_seq"], 1);
    assert_eq!(message_payload["message_version"], 1);
    assert_eq!(message_payload["change_cursor"], 1);
    assert_eq!(message_payload["content_type"], "text/plain");
    assert_eq!(message_payload["content"], "one");
    assert_eq!(message_payload["room_acl_version"], 1);
    assert!(message_payload.get("request_hash").is_none());
    let last_seq: i64 = sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(last_seq, 6);
    deps.close().await;
}

async fn same_key_many(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
    workers: usize,
) -> Vec<(StatusCode, Value)> {
    let attempts_per_worker = 100 / workers;
    let mut handles = Vec::new();
    for _ in 0..workers {
        let app = app.clone();
        let token = token.to_string();
        let uri = format!("/v1/rooms/{room_id}/messages");
        let client_msg_id = client_msg_id.to_string();
        handles.push(tokio::spawn(async move {
            let mut results = Vec::new();
            for _ in 0..attempts_per_worker {
                results.push(
                    call(
                        &app,
                        "POST",
                        &uri,
                        Some(&token),
                        &[],
                        Some(json!({
                            "client_msg_id": client_msg_id,
                            "content_type": "text/plain",
                            "content": "same key"
                        })),
                    )
                    .await,
                );
            }
            results
        }));
    }
    let mut results = Vec::new();
    for handle in handles {
        results.extend(handle.await.unwrap());
    }
    results
}

#[tokio::test]
async fn concurrent_direct_creation_and_message_keys_are_serialized() {
    let (app, deps) = test_app(4003).await;
    let pool = db().await;
    let (a, a_token) = identity_user("cca").await;
    let (b, b_token) = identity_user("ccb").await;
    make_friends(&app, &a_token, &b_token, b).await;

    let a_create = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    );
    let b_create = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&b_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [a]})),
    );
    let ((a_status, a_room), (b_status, b_room)) = tokio::join!(a_create, b_create);
    assert!(
        (a_status == StatusCode::CREATED && b_status == StatusCode::OK)
            || (a_status == StatusCode::OK && b_status == StatusCode::CREATED),
        "exactly one concurrent direct creation wins: a={a_status}, b={b_status}"
    );
    assert_eq!(snowflake_id(&a_room["id"]), snowflake_id(&b_room["id"]));
    let direct_id = snowflake_id(&a_room["id"]);
    let pair_count: i64 = sqlx::query_scalar("SELECT count(*) FROM room_pairs WHERE room_id = $1")
        .bind(direct_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(pair_count, 1);

    let group = create_group(&app, &a_token, "S3 concurrency", &[b]).await;
    let room_id = snowflake_id(&group["id"]);
    for (workers, key) in [(1usize, "tier1"), (5, "tier5"), (10, "tier10")] {
        let results = same_key_many(&app, &a_token, room_id, key, workers).await;
        assert_eq!(results.len(), 100);
        let mut ids = HashSet::new();
        let mut seqs = HashSet::new();
        for (status, body) in results {
            assert_eq!(status, StatusCode::OK, "same key {key}: {body}");
            ids.insert(snowflake_id(&body["message_id"]));
            seqs.insert(body["room_seq"].as_i64().unwrap());
        }
        assert_eq!(ids.len(), 1);
        assert_eq!(seqs.len(), 1);
    }
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages WHERE room_id = $1 AND client_msg_id IN ('tier1','tier5','tier10')",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 3);

    // 100 unique keys from 10 workers must produce one contiguous room_seq range.
    let mut handles = Vec::new();
    for worker in 0..10 {
        let app = app.clone();
        let token = a_token.clone();
        handles.push(tokio::spawn(async move {
            let mut seqs = Vec::new();
            for index in 0..10 {
                let key = format!("u{worker}-{index}");
                let (status, body) = call(
                    &app,
                    "POST",
                    &format!("/v1/rooms/{room_id}/messages"),
                    Some(&token),
                    &[],
                    Some(json!({
                        "client_msg_id": key,
                        "content_type": "text/plain",
                        "content": key
                    })),
                )
                .await;
                assert_eq!(status, StatusCode::OK);
                seqs.push(body["room_seq"].as_i64().unwrap());
            }
            seqs
        }));
    }
    let mut seqs = Vec::new();
    for handle in handles {
        seqs.extend(handle.await.unwrap());
    }
    seqs.sort_unstable();
    assert_eq!(seqs, (4..=103).collect::<Vec<_>>());
    let last_seq: i64 = sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(last_seq, 103);
    deps.close().await;
}

#[tokio::test]
async fn internal_endpoints_auth_headers_pagination_and_error_boundaries_are_real() {
    let (app, deps) = test_app(4004).await;
    let pool = db().await;
    let (a, a_token) = identity_user("eaa").await;
    let (b, b_token) = identity_user("eab").await;
    let (c, c_token) = identity_user("eac").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &b_token, &c_token, c).await;
    let realtime_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");

    let (_, direct_ab) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    let direct_ab_id = snowflake_id(&direct_ab["id"]);
    let group = create_group(&app, &a_token, "S3 API boundary", &[b, c]).await;
    let group_id = snowflake_id(&group["id"]);
    let (_, direct_bc) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&b_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [c]})),
    )
    .await;
    let direct_bc_id = snowflake_id(&direct_bc["id"]);

    // Room list pagination and strict cursor/limit validation.
    let (status, page1) = call(&app, "GET", "/v1/rooms?limit=1", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page1["items"].as_array().unwrap().len(), 1);
    assert_eq!(page1["has_more"], true);
    let cursor = page1["next_cursor"].as_str().unwrap();
    let (status, page2) = call(
        &app,
        "GET",
        &format!("/v1/rooms?limit=1&cursor={cursor}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page2["has_more"], false);
    let mut a_rooms = HashSet::new();
    for page in [&page1, &page2] {
        for item in page["items"].as_array().unwrap() {
            a_rooms.insert(snowflake_id(&item["id"]));
        }
    }
    assert_eq!(
        a_rooms,
        HashSet::from([direct_ab_id, group_id]),
        "forged X-User-Id must not switch A's room list to B"
    );
    let (status, body) = call(
        &app,
        "GET",
        "/v1/rooms?cursor=not-hex",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_cursor");
    let (status, _) = call(
        &app,
        "GET",
        "/v1/rooms?limit=101",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "GET",
        "/v1/rooms?unknown=1",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["member_count"], 3);
    let (status, detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct_ab_id}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["member_count"], 2);
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct_ab_id}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");

    // Member list pagination sees only active members, in stable user_id order.
    let mut member_ids = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let uri = match &cursor {
            Some(cursor) => format!("/v1/rooms/{group_id}/members?limit=1&cursor={cursor}"),
            None => format!("/v1/rooms/{group_id}/members?limit=1"),
        };
        let (status, page) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::OK);
        for item in page["items"].as_array().unwrap() {
            member_ids.push(snowflake_id(&item["user_id"]));
        }
        if page["has_more"] == false {
            break;
        }
        cursor = page["next_cursor"].as_str().map(str::to_string);
    }
    let mut sorted = vec![a, b, c];
    sorted.sort_unstable();
    assert_eq!(member_ids, sorted);
    let (status, first_members) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group_id}/members?limit=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first_members["acl_version"], 1);
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct_ab_id}/members"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");

    // External identity comes only from Identity verification, never from headers.
    let (status, _) = call(
        &app,
        "GET",
        "/v1/rooms",
        None,
        &[("x-user-id", &a.to_string())],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = call(
        &app,
        "GET",
        "/v1/rooms",
        Some("not-a-real-access-token"),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, list) = call(
        &app,
        "GET",
        "/v1/rooms",
        Some(&a_token),
        &[("x-user-id", &b.to_string())],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ids: HashSet<SnowflakeId> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| snowflake_id(&item["id"]))
        .collect();
    assert_eq!(ids, HashSet::from([direct_ab_id, group_id]));
    assert!(!ids.contains(&direct_bc_id));

    // Internal send/read require the Realtime service token and share real business logic.
    let internal_body = json!({
        "user_id": a,
        "client_msg_id": "internal-1",
        "content_type": "text/plain",
        "content": "from realtime"
    });
    let (status, _) = call(
        &app,
        "POST",
        &format!("/internal/v1/rooms/{group_id}/messages"),
        Some(&a_token),
        &[],
        Some(internal_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        &format!("/internal/v1/rooms/{group_id}/messages"),
        None,
        &[("x-syncwave-service", "realtime")],
        Some(internal_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, ack) = call(
        &app,
        "POST",
        &format!("/internal/v1/rooms/{group_id}/messages"),
        Some(&realtime_token),
        &[],
        Some(internal_body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "internal send: {ack}");
    assert_eq!(ack["room_seq"], 1);
    let (status, read) = call(
        &app,
        "PUT",
        &format!("/internal/v1/rooms/{group_id}/read"),
        Some(&realtime_token),
        &[],
        Some(json!({"user_id": b, "last_read_seq": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read["last_read_seq"], 1);
    let b_read: i64 = sqlx::query_scalar(
        "SELECT last_read_seq FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group_id)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_read, 1);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/internal/v1/rooms/{group_id}/read"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": b, "last_read_seq": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, snapshot) = call(
        &app,
        "GET",
        &format!("/internal/v1/rooms/{group_id}/membership-snapshot"),
        Some(&realtime_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "membership snapshot: {snapshot}");
    assert_eq!(snapshot["room_id"], group_id.to_string());
    assert_eq!(snapshot["acl_version"], 1);
    let snapshot_members = snapshot["members"].as_array().unwrap();
    assert_eq!(snapshot_members.len(), 3);
    for member in snapshot_members {
        assert!(member["user_id"].as_str().is_some());
        assert!(member["role"].as_str().is_some());
        assert!(member["membership_epoch"].as_i64().is_some());
        assert!(member["join_seq"].as_i64().is_some());
    }
    let (status, _) = call(
        &app,
        "GET",
        &format!("/internal/v1/rooms/{group_id}/membership-snapshot"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Legacy UUID-shaped entity IDs are rejected on paths, JSON bodies and
    // internal sync headers; no Snowflake id is ever parsed from UUID text.
    let legacy_uuid = "00000000-0000-0000-0000-000000000001";
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{legacy_uuid}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [legacy_uuid]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": legacy_uuid})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, _) = call(
        &app,
        "GET",
        "/internal/v1/sync",
        Some(&realtime_token),
        &[
            ("x-syncwave-user-id", legacy_uuid),
            ("x-syncwave-device-id", legacy_uuid),
            ("x-syncwave-session-id", legacy_uuid),
        ],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Input, JSON/body/type/method/route boundaries use safe envelopes.
    let (status, body) = send_content_type(&app, &a_token, group_id, "application/json").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_content_type");
    let (status, _) = send(&app, &a_token, group_id, "too-large", &"x".repeat(65_537)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(&app, &a_token, group_id, "bad key", "x").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = send(
        &app,
        &a_token,
        group_id,
        "huge-body",
        &"x".repeat(600 * 1024),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["code"], "payload_too_large");
    let (status, body) = call_raw(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/messages"),
        Some("application/json"),
        Some(&a_token),
        "{",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_json");
    let (status, body) = call_raw(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/messages"),
        Some("text/plain"),
        Some(&a_token),
        "{}",
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["error"]["code"], "unsupported_media_type");
    let (status, body) = call(&app, "GET", "/v1/not-a-route", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
    let (status, body) = call(&app, "PUT", "/v1/rooms", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["error"]["code"], "method_not_allowed");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b, c]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_member");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{group_id}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    deps.close().await;
}

async fn send_content_type(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    content_type: &str,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(token),
        &[],
        Some(json!({
            "client_msg_id": "bad-type",
            "content_type": content_type,
            "content": "x"
        })),
    )
    .await
}

async fn active_epoch(pool: &PgPool, room_id: SnowflakeId, user_id: SnowflakeId) -> i64 {
    sqlx::query_scalar(
        "SELECT membership_epoch FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn send_remove_and_mute_races_are_linearized_by_the_room_lock() {
    let (app, deps) = test_app(4005).await;
    let pool = db().await;
    let (_a, a_token) = identity_user("raa").await;
    let (b, b_token) = identity_user("rab").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group = create_group(&app, &a_token, "S3 races", &[b]).await;
    let room_id = snowflake_id(&group["id"]);
    let mut expected_messages = 0i64;

    // Send new keys racing owner mute. A mute and a send must serialize on the room row.
    for index in 0..10 {
        let client_msg_id = format!("mute-race-{index}");
        let send_future = send(&app, &b_token, room_id, &client_msg_id, "race");
        let mute_uri = format!("/v1/rooms/{room_id}/members/{b}");
        let mute_future = call(
            &app,
            "PATCH",
            &mute_uri,
            Some(&a_token),
            &[],
            Some(json!({
                "muted_until": (Utc::now() + Duration::minutes(5)).to_rfc3339(),
                "expected_epoch": 1
            })),
        );
        let ((send_status, send_body), (mute_status, mute_body)) =
            tokio::join!(send_future, mute_future);
        assert_eq!(
            mute_status,
            StatusCode::OK,
            "mute race {index}: {mute_body}"
        );
        match send_status {
            StatusCode::OK => expected_messages += 1,
            StatusCode::FORBIDDEN => assert_eq!(send_body["error"]["code"], "muted"),
            other => panic!("unexpected send status in mute race {index}: {other}"),
        }
        let (unmute_status, unmute_body) = call(
            &app,
            "PATCH",
            &format!("/v1/rooms/{room_id}/members/{b}"),
            Some(&a_token),
            &[],
            Some(json!({"muted_until": null, "expected_epoch": 1})),
        )
        .await;
        assert_eq!(unmute_status, StatusCode::OK, "unmute: {unmute_body}");
    }

    // A read may only reach a sequence after the corresponding send commits.
    for index in 0..10 {
        let last_seq: i64 = sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        let target = last_seq + 1;
        let read_uri = format!("/v1/conversations/{room_id}/read");
        let read_future = call(
            &app,
            "PUT",
            &read_uri,
            Some(&b_token),
            &[],
            Some(json!({"target": "sequence", "last_read_seq": target})),
        );
        let race_key = format!("read-race-{index}");
        let send_future = send(&app, &a_token, room_id, &race_key, "race");
        let ((read_status, read_body), (send_status, send_body)) =
            tokio::join!(read_future, send_future);
        let read_succeeded = read_status == StatusCode::OK;
        assert_eq!(send_status, StatusCode::OK, "read race send: {send_body}");
        match read_status {
            StatusCode::OK => assert_eq!(read_body["last_read_seq"], target),
            StatusCode::CONFLICT => {
                assert_eq!(read_body["error"]["code"], "read_seq_out_of_range")
            }
            other => panic!("unexpected read status in read race: {other}"),
        }
        expected_messages += 1;
        let (stored_read, stored_seq): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT last_read_seq FROM room_members \
                     WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL), \
                    (SELECT last_seq FROM rooms WHERE id = $1)",
        )
        .bind(room_id)
        .bind(b)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(stored_read <= stored_seq);
        if read_succeeded {
            assert_eq!(stored_read, target);
        } else {
            assert!(stored_read < target);
        }
        assert_eq!(stored_seq, target);
    }

    // Send new keys racing owner removal; after each iteration re-add B with a new epoch.
    for index in 0..10 {
        let epoch = active_epoch(&pool, room_id, b).await;
        let client_msg_id = format!("remove-race-{index}");
        let send_future = send(&app, &b_token, room_id, &client_msg_id, "race");
        let remove_uri = format!("/v1/rooms/{room_id}/members/{b}?expected_epoch={epoch}");
        let remove_future = call(&app, "DELETE", &remove_uri, Some(&a_token), &[], None);
        let ((send_status, send_body), (remove_status, remove_body)) =
            tokio::join!(send_future, remove_future);
        assert_eq!(
            remove_status,
            StatusCode::NO_CONTENT,
            "remove race {index}: {remove_body}"
        );
        match send_status {
            StatusCode::OK => expected_messages += 1,
            StatusCode::FORBIDDEN => {
                assert_eq!(send_body["error"]["code"], "not_room_member")
            }
            other => panic!("unexpected send status in remove race {index}: {other}"),
        }
        if index < 9 {
            let (status, readded) = call(
                &app,
                "POST",
                &format!("/v1/rooms/{room_id}/members"),
                Some(&a_token),
                &[],
                Some(json!({"user_id": b})),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "readd: {readded}");
            assert_eq!(readded["membership_epoch"], epoch + 1);
        }
    }

    let (message_count, outbox_count, last_seq): (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM messages WHERE room_id = $1), \
          (SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'message.created'), \
          (SELECT last_seq FROM rooms WHERE id = $1)",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(message_count, expected_messages);
    assert_eq!(outbox_count, expected_messages);
    assert_eq!(last_seq, expected_messages);
    deps.close().await;
}

#[tokio::test]
async fn failed_message_transactions_roll_back_all_side_effects() {
    let (app, deps) = test_app(4006).await;
    let pool = db().await;
    let (_a, a_token) = identity_user("rla").await;
    let (b, _b_token) = identity_user("rlb").await;
    make_friends(&app, &a_token, &_b_token, b).await;
    let group = create_group(&app, &a_token, "S3 rollback", &[b]).await;
    let room_id = snowflake_id(&group["id"]);
    let (status, first) = send(&app, &a_token, room_id, "m1", "one").await;
    assert_eq!(status, StatusCode::OK);
    let first_id = snowflake_id(&first["message_id"]);

    // A conflicting room_events change_seq is a real PostgreSQL unique-constraint
    // failure after the new message insert; the whole transaction must roll back.
    sqlx::query(
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES ($1, 2, 'message.created', $2, 1)",
    )
    .bind(room_id)
    .bind(first_id)
    .execute(&pool)
    .await
    .unwrap();
    let (status, body) = send(&app, &a_token, room_id, "m2", "two").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"]["code"], "internal_error");
    let (message_count, event_count, outbox_count, last_seq, last_change): (i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT \
              (SELECT count(*) FROM messages WHERE room_id = $1), \
              (SELECT count(*) FROM room_events WHERE room_id = $1), \
              (SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'message.created'), \
              (SELECT last_seq FROM rooms WHERE id = $1), \
              (SELECT last_change_seq FROM rooms WHERE id = $1)",
        )
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(message_count, 1);
    assert_eq!(event_count, 2);
    assert_eq!(outbox_count, 1);
    assert_eq!(last_seq, 1);
    assert_eq!(last_change, 1);
    sqlx::query("DELETE FROM room_events WHERE room_id = $1 AND change_seq = 2")
        .bind(room_id)
        .execute(&pool)
        .await
        .unwrap();

    // A decoy message at the next room_seq makes the message insert itself fail;
    // room counter increments must not survive either.
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES ($1, $2, 2, $3, 'decoy-message', $4, 'text/plain', 'decoy')",
    )
    .bind(next_test_id(4104))
    .bind(room_id)
    .bind(b)
    .bind(vec![0u8; 32])
    .execute(&pool)
    .await
    .unwrap();
    let (status, body) = send(&app, &a_token, room_id, "m2", "two").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"]["code"], "internal_error");
    let (message_count, event_count, outbox_count, last_seq, last_change): (i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT \
              (SELECT count(*) FROM messages WHERE room_id = $1), \
              (SELECT count(*) FROM room_events WHERE room_id = $1), \
              (SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'message.created'), \
              (SELECT last_seq FROM rooms WHERE id = $1), \
              (SELECT last_change_seq FROM rooms WHERE id = $1)",
        )
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(message_count, 2);
    assert_eq!(event_count, 1);
    assert_eq!(outbox_count, 1);
    assert_eq!(last_seq, 1);
    assert_eq!(last_change, 1);
    sqlx::query("DELETE FROM messages WHERE room_id = $1 AND client_msg_id = 'decoy-message'")
        .bind(room_id)
        .execute(&pool)
        .await
        .unwrap();
    deps.close().await;
}

#[tokio::test]
async fn missing_parent_room_is_rejected_by_service_without_orphan_message() {
    let (app, deps) = test_app(4110).await;
    let (_user, token) = identity_user("nofk").await;
    let missing_room = next_test_id(4111);
    let (status, body) = send(
        &app,
        &token,
        missing_room,
        "missing-room-message",
        "must not persist",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "missing room: {body}");
    assert_eq!(body["error"]["code"], "room_not_found");
    let pool = db().await;
    let orphan_messages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id = $1")
            .bind(missing_room)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(orphan_messages, 0);
    deps.close().await;
}
