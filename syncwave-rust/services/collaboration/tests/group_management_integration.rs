use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{sync::Arc, time::Duration as StdDuration};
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
            "device": {"name": "G2 group test", "platform": "test"}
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

async fn identity_user_two_sessions(prefix: &str) -> (SnowflakeId, String, String) {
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
    let login_one = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "G2 group device one", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login one");
    assert_eq!(login_one.status(), reqwest::StatusCode::OK);
    let login_two = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "G2 group device two", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login two");
    assert_eq!(login_two.status(), reqwest::StatusCode::OK);
    let body_one: Value = login_one.json().await.unwrap();
    let body_two: Value = login_two.json().await.unwrap();
    let user_one = snowflake_id(&body_one["user"]["id"]);
    let user_two = snowflake_id(&body_two["user"]["id"]);
    assert_eq!(user_one, user_two, "two sessions must belong to one user");
    let token_one = body_one["access_token"].as_str().unwrap().to_string();
    let token_two = body_two["access_token"].as_str().unwrap().to_string();
    assert_ne!(token_one, token_two, "two device sessions are distinct");
    (user_one, token_one, token_two)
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
    assert_eq!(status, StatusCode::OK, "accept: {accepted}");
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

async fn send_message(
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

async fn room_acl(pool: &PgPool, room_id: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn room_state(
    pool: &PgPool,
    room_id: SnowflakeId,
) -> (String, i64, bool, i64, i64, i64, DateTime<Utc>) {
    sqlx::query_as(
        "SELECT status, acl_version, mute_all, profile_version, last_seq, last_change_seq, \
                last_activity_at FROM rooms WHERE id = $1",
    )
    .bind(room_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn event_counts(pool: &PgPool, room_id: SnowflakeId) -> (i64, i64, i64) {
    sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM outbox_events WHERE aggregate_type = 'room' AND aggregate_id = $1), \
          (SELECT count(*) FROM user_control_events WHERE room_id = $1), \
          (SELECT count(*) FROM room_events WHERE room_id = $1)",
    )
    .bind(room_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn concurrent_calls(
    app: &Router,
    count: usize,
    method: &'static str,
    uri: String,
    bearer: String,
    body: Option<Value>,
) -> Vec<(StatusCode, Value)> {
    let mut handles = Vec::new();
    for _ in 0..count {
        let app = app.clone();
        let uri = uri.clone();
        let bearer = bearer.clone();
        let body = body.clone();
        handles.push(tokio::spawn(async move {
            call(&app, method, &uri, Some(&bearer), &[], body).await
        }));
    }
    let mut results = Vec::new();
    for handle in handles {
        results.push(handle.await.unwrap());
    }
    results
}

#[tokio::test]
async fn group_profile_roles_mutes_and_mute_all_are_versioned_without_events() {
    let (app, deps) = test_app(5031).await;
    let pool = db().await;
    let (a, a_token) = identity_user("ga").await;
    let (b, b_token) = identity_user("gb").await;
    let (c, c_token) = identity_user("gc").await;
    let (_d, d_token) = identity_user("gd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;

    let group = create_group(&app, &a_token, "Core", &[b, c]).await;
    let room_id = snowflake_id(&group["id"]);
    assert_eq!(group["type"], "group");
    assert_eq!(group["status"], "active");
    assert_eq!(group["mute_all"], false);
    assert_eq!(group["profile_version"], 1);
    assert_eq!(group["acl_version"], 1);
    assert_eq!(group["announcement"], "");
    assert_eq!(group["member_count"], 3);
    assert_eq!(group["membership"]["role"], "owner");
    assert!(group["membership"]["muted_until"].is_null());

    let baseline = room_state(&pool, room_id).await;
    assert_eq!(baseline.0, "active");
    assert_eq!(baseline.1, 1);
    assert!(!baseline.2);
    let baseline_events = event_counts(&pool, room_id).await;
    assert_eq!(baseline_events, (1, 3, 0));

    // Profile permissions and validation.
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&c_token),
        &[],
        Some(json!({"expected_profile_version": 1, "name": "Nope"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&d_token),
        &[],
        Some(json!({"expected_profile_version": 1, "name": "Nope"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    for body_json in [
        json!({"expected_profile_version": 1, "name": ""}),
        json!({"expected_profile_version": 1, "name": "x".repeat(61)}),
        json!({"expected_profile_version": 1, "announcement": "x".repeat(501)}),
        json!({"expected_profile_version": 1, "name": "Ok", "extra": 1}),
        json!({"name": "Ok"}),
    ] {
        let (status, body) = call(
            &app,
            "PATCH",
            &format!("/v1/rooms/{room_id}"),
            Some(&a_token),
            &[],
            Some(body_json),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_request");
    }
    let (status, updated) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "name": "Core 2"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "profile update: {updated}");
    assert_eq!(updated["name"], "Core 2");
    assert_eq!(updated["profile_version"], 2);
    assert_eq!(updated["acl_version"], 1);
    assert_eq!(updated["announcement"], "");
    let (status, noop) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 2, "name": "Core 2"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        noop["profile_version"], 2,
        "no-op must not bump profile_version"
    );
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "name": "Stale"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "profile_version_conflict");
    let (status, announced) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 2, "announcement": "hello"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(announced["announcement"], "hello");
    assert_eq!(announced["profile_version"], 3);
    let after_profile = room_state(&pool, room_id).await;
    assert_eq!(after_profile.1, baseline.1);
    assert_eq!(after_profile.4, baseline.4);
    assert_eq!(after_profile.5, baseline.5);
    assert_eq!(
        after_profile.6, baseline.6,
        "profile updates must not move activity"
    );
    assert_eq!(event_counts(&pool, room_id).await, baseline_events);
    let (status, detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["announcement"], "hello");
    assert_eq!(detail["member_count"], 3);
    assert_eq!(detail["status"], "active");
    let (status, list) = call(&app, "GET", "/v1/rooms", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let summary = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == room_id)
        .expect("group summary");
    assert_eq!(summary["status"], "active");
    assert_eq!(summary["mute_all"], false);
    assert_eq!(summary["profile_version"], 3);
    assert_eq!(summary["announcement"], "hello");
    assert!(summary["membership"]["muted_until"].is_null());
    let (status, members) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(members["acl_version"], 1);
    assert_eq!(members["items"].as_array().unwrap().len(), 3);

    // Roles: owner-only promotion with no-op and permission boundaries.
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}/role"),
        Some(&c_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "owner", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{a}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, promoted) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "promote: {promoted}");
    assert_eq!(promoted["role"], "admin");
    assert_eq!(promoted["user_id"], b.to_string());
    assert_eq!(room_acl(&pool, room_id).await, 2);
    let (status, noop) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(noop["role"], "admin");
    assert_eq!(
        room_acl(&pool, room_id).await,
        2,
        "same-role no-op must not bump acl"
    );
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&b_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, edited) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&b_token),
        &[],
        Some(json!({"expected_profile_version": 3, "announcement": "hello 2"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "admin profile edit: {edited}");
    assert_eq!(edited["profile_version"], 4);
    assert_eq!(edited["announcement"], "hello 2");
    let after_role = room_state(&pool, room_id).await;
    assert_eq!(after_role.1, 2);
    assert_eq!(after_role.4, baseline.4);
    assert_eq!(after_role.5, baseline.5);
    assert_eq!(after_role.6, baseline.6);
    assert_eq!(event_counts(&pool, room_id).await, baseline_events);

    // Personal mute boundaries and old-ACK priority.
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{a}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(), "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "owner_cannot_be_muted");
    let mute_until = (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
    let (status, muted) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": mute_until, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "admin mute member: {muted}");
    assert!(muted["muted_until"].is_string());
    let muted_value = muted["muted_until"].as_str().unwrap().to_string();
    assert_eq!(room_acl(&pool, room_id).await, 3);
    let (status, noop) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": muted_value, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(noop["muted_until"], muted_value);
    assert_eq!(
        room_acl(&pool, room_id).await,
        3,
        "same mute value must not bump acl"
    );
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&c_token),
        &[],
        Some(json!({"client_msg_id": "c2", "content_type": "text/plain", "content": "blocked"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "muted");
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(room_acl(&pool, room_id).await, 4);
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body["error"]["code"], "forbidden",
        "admin cannot manage itself"
    );
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&c_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, muted_b) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(), "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner mute admin: {muted_b}");
    assert_eq!(room_acl(&pool, room_id).await, 5);
    let (status, body) = send_message(&app, &b_token, room_id, "b1", "blocked").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "muted");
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
    assert_eq!(room_acl(&pool, room_id).await, 6);

    // Mute-all: owner only, versioned, no Outbox/control/room events, owner/admin exempt.
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{room_id}/mute-all"),
        Some(&b_token),
        &[],
        Some(json!({"mute_all": true, "expected_acl_version": 6})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{room_id}/mute-all"),
        Some(&a_token),
        &[],
        Some(json!({"mute_all": true, "expected_acl_version": 5})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "acl_version_conflict");
    let events_before_mute_all = event_counts(&pool, room_id).await;
    let state_before_mute_all = room_state(&pool, room_id).await;
    let (status, mute_all_on) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{room_id}/mute-all"),
        Some(&a_token),
        &[],
        Some(json!({"mute_all": true, "expected_acl_version": 6})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mute-all on: {mute_all_on}");
    assert_eq!(mute_all_on["mute_all"], true);
    assert_eq!(mute_all_on["acl_version"], 7);
    assert_eq!(mute_all_on["profile_version"], 4);
    let (status, noop) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{room_id}/mute-all"),
        Some(&a_token),
        &[],
        Some(json!({"mute_all": true, "expected_acl_version": 7})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(noop["acl_version"], 7, "mute-all no-op must not bump acl");
    let events_after_mute_all = event_counts(&pool, room_id).await;
    assert_eq!(events_after_mute_all, events_before_mute_all);
    let state_after_mute_all = room_state(&pool, room_id).await;
    assert_eq!(state_after_mute_all.1, 7);
    assert_eq!(state_after_mute_all.6, state_before_mute_all.6);
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&c_token),
        &[],
        Some(json!({"client_msg_id": "c3", "content_type": "text/plain", "content": "blocked"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "mute_all_active");
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{room_id}/mute-all"),
        Some(&a_token),
        &[],
        Some(json!({"mute_all": false, "expected_acl_version": 7})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Event minimality over the whole test: only group creation wrote Outbox/control.
    let (outbox, controls, room_events) = event_counts(&pool, room_id).await;
    assert_eq!(controls, 3, "only room creation writes control events here");
    assert_eq!(
        room_events, 0,
        "group state updates do not write room_events"
    );
    let outbox_types: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT event_type FROM outbox_events \
         WHERE aggregate_type = 'room' AND aggregate_id = $1 ORDER BY event_type",
    )
    .bind(room_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(outbox_types, vec!["room.created"]);
    assert_eq!(outbox, 1);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let final_state = room_state(&pool, room_id).await;
    assert_eq!(final_state.0, "active");
    assert_eq!(final_state.3, 4);
    assert!(!final_state.2);
    let _ = d_token;
    deps.close().await;
}

#[tokio::test]
async fn owner_transfer_removal_matrix_disband_and_router_snapshot_are_real() {
    let (app, deps) = test_app(5032).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("ha").await;
    let (b, b_token) = identity_user("hb").await;
    let (c, c_token) = identity_user("hc").await;
    let (d, d_token) = identity_user("hd").await;
    let _ = d_token;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;

    let group = create_group(&app, &a_token, "Team", &[b, c]).await;
    let room_id = snowflake_id(&group["id"]);
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(room_acl(&pool, room_id).await, 2);
    // Active snapshot includes roles and the current acl_version.
    let (status, snap) = call(
        &app,
        "GET",
        &format!("/internal/v1/rooms/{room_id}/membership-snapshot"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "snapshot: {snap}");
    assert_eq!(snap["room_id"], room_id.to_string());
    assert_eq!(snap["acl_version"], 2);
    let snap_members = snap["members"].as_array().unwrap();
    assert_eq!(snap_members.len(), 3);
    assert!(snap_members
        .iter()
        .any(|m| m["user_id"] == b.to_string() && m["role"] == "admin"));

    // Owner transfer permission, validation and version checks.
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&b_token),
        &[],
        Some(json!({"target_user_id": c, "expected_acl_version": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&a_token),
        &[],
        Some(json!({"target_user_id": a, "expected_acl_version": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_member");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&a_token),
        &[],
        Some(json!({"target_user_id": d, "expected_acl_version": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "member_not_found");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&a_token),
        &[],
        Some(json!({"target_user_id": c, "expected_acl_version": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "acl_version_conflict");
    // Mute C, then transferring makes C the unmuted owner.
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339(), "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(room_acl(&pool, room_id).await, 3);
    let events_before_transfer = event_counts(&pool, room_id).await;
    let (status, transferred) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&a_token),
        &[],
        Some(json!({"target_user_id": c, "expected_acl_version": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "transfer: {transferred}");
    assert_eq!(transferred["membership"]["role"], "member");
    assert_eq!(transferred["acl_version"], 4);
    assert_eq!(event_counts(&pool, room_id).await, events_before_transfer);
    let owner_state: Vec<(SnowflakeId, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT user_id, role, muted_until FROM room_members \
         WHERE room_id = $1 AND left_at IS NULL ORDER BY user_id",
    )
    .bind(room_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        owner_state
            .iter()
            .filter(|(_, role, _)| role == "owner")
            .count(),
        1
    );
    let c_role = owner_state.iter().find(|(user, _, _)| *user == c).unwrap();
    assert_eq!(c_role.1, "owner");
    assert!(
        c_role.2.is_none(),
        "transfer must clear the new owner's mute"
    );
    assert_eq!(
        owner_state
            .iter()
            .find(|(user, _, _)| *user == a)
            .unwrap()
            .1,
        "member"
    );
    // Old owner loses privileged operations immediately.
    for (method, uri, body) in [
        (
            "POST",
            format!("/v1/rooms/{room_id}/owner-transfer"),
            Some(json!({"target_user_id": b, "expected_acl_version": 4})),
        ),
        (
            "PUT",
            format!("/v1/rooms/{room_id}/mute-all"),
            Some(json!({"mute_all": true, "expected_acl_version": 4})),
        ),
        (
            "DELETE",
            format!("/v1/rooms/{room_id}?expected_acl_version=4"),
            None,
        ),
        (
            "PATCH",
            format!("/v1/rooms/{room_id}"),
            Some(json!({"expected_profile_version": 1, "name": "Nope"})),
        ),
    ] {
        let (status, body) = call(&app, method, &uri, Some(&a_token), &[], body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}: {body}");
        assert_eq!(body["error"]["code"], "forbidden");
    }
    // Transfer back to A makes C a member again.
    let (status, back) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&c_token),
        &[],
        Some(json!({"target_user_id": a, "expected_acl_version": 4})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "transfer back: {back}");
    assert_eq!(
        back["membership"]["role"], "member",
        "the response reports the caller's new membership"
    );
    assert_eq!(back["acl_version"], 5);
    assert_eq!(event_counts(&pool, room_id).await, events_before_transfer);

    // Removal matrix and epochs.
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{a}?expected_epoch=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body["error"]["code"], "forbidden",
        "admin cannot remove owner"
    );
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{c}?expected_epoch=999"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "membership_epoch_conflict");
    let before_remove_events = event_counts(&pool, room_id).await;
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{c}?expected_epoch=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(room_acl(&pool, room_id).await, 6);
    let after_remove_events = event_counts(&pool, room_id).await;
    assert_eq!(after_remove_events.0, before_remove_events.0 + 1);
    assert_eq!(after_remove_events.1, before_remove_events.1 + 1);
    for (method, path) in [
        ("GET", format!("/v1/rooms/{room_id}")),
        ("GET", format!("/v1/rooms/{room_id}/members")),
        ("GET", format!("/v1/rooms/{room_id}/messages")),
    ] {
        let (status, body) = call(&app, method, &path, Some(&c_token), &[], None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(body["error"]["code"], "not_room_member");
    }
    let (status, body) = send_message(&app, &c_token, room_id, "c-gone", "nope").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");

    // Re-invite creates a new membership epoch.
    let (status, readded) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "reinvite: {readded}");
    assert_eq!(readded["membership_epoch"], 2);

    // Admin can remove members, not other admins; member can leave.
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{b}?expected_epoch=1"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body["error"]["code"], "forbidden",
        "admin cannot remove admin"
    );
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "member", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{b}?expected_epoch=1"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{a}?expected_epoch=1"),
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
        &format!("/v1/rooms/{room_id}/members/{c}?expected_epoch=2"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "admin may leave");
    let active_members: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_members, 1);

    // Disband: version checks, then terminal state with per-member control and one room event.
    let acl_before_disband = room_acl(&pool, room_id).await;
    let (status, body) = call(
        &app,
        "DELETE",
        &format!(
            "/v1/rooms/{room_id}?expected_acl_version={}",
            acl_before_disband - 1
        ),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "acl_version_conflict");
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let state_before_disband = room_state(&pool, room_id).await;
    let events_before_disband = event_counts(&pool, room_id).await;
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}?expected_acl_version={acl_before_disband}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let state_after_disband = room_state(&pool, room_id).await;
    assert_eq!(state_after_disband.0, "disbanded");
    assert_eq!(state_after_disband.1, acl_before_disband + 1);
    assert_eq!(state_after_disband.4, state_before_disband.4);
    assert_eq!(state_after_disband.5, state_before_disband.5);
    assert_eq!(state_after_disband.6, state_before_disband.6);
    let active_after_disband: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_after_disband, 0);
    let events_after_disband = event_counts(&pool, room_id).await;
    assert_eq!(
        events_after_disband.1,
        events_before_disband.1 + active_members,
        "one room.removed per active member"
    );
    assert_eq!(
        events_after_disband.0,
        events_before_disband.0 + 2,
        "room.member.changed plus one file.scope.released"
    );
    assert_eq!(events_after_disband.2, events_before_disband.2);
    let scope_payload: Value = sqlx::query_scalar(
        "SELECT payload FROM outbox_events WHERE aggregate_id = $1 \
         AND event_type = 'file.scope.released' ORDER BY id DESC LIMIT 1",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        scope_payload,
        json!({"scope_type": "room", "scope_id": room_id.to_string()})
    );
    let disband_payload: Value = sqlx::query_scalar(
        "SELECT payload FROM outbox_events WHERE aggregate_id = $1 \
         AND event_type = 'room.member.changed' ORDER BY id DESC LIMIT 1",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(disband_payload["room_id"], room_id.to_string());
    assert_eq!(disband_payload["operation"], "disbanded");
    assert_eq!(disband_payload["acl_version"], acl_before_disband + 1);
    let removed_controls: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events WHERE room_id = $1 \
         AND event_type = 'room.removed' AND acl_version = $2",
    )
    .bind(room_id)
    .bind(acl_before_disband + 1)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(removed_controls, active_members);

    // Snapshot after disband is 200 with empty members and the current acl_version.
    let (status, snap) = call(
        &app,
        "GET",
        &format!("/internal/v1/rooms/{room_id}/membership-snapshot"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "disbanded snapshot: {snap}");
    assert_eq!(snap["room_id"], room_id.to_string());
    assert_eq!(snap["acl_version"], acl_before_disband + 1);
    assert_eq!(snap["members"].as_array().unwrap().len(), 0);
    let (status, body) = call(
        &app,
        "GET",
        &format!(
            "/internal/v1/rooms/{}/membership-snapshot",
            next_test_id(5033)
        ),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "room_not_found");

    // Disbanded group rejects all business access.
    for (method, path) in [
        ("GET", format!("/v1/rooms/{room_id}")),
        ("GET", format!("/v1/rooms/{room_id}/members")),
        ("GET", format!("/v1/rooms/{room_id}/messages")),
    ] {
        let (status, body) = call(&app, method, &path, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(body["error"]["code"], "not_room_member");
    }
    let (status, body) = send_message(&app, &a_token, room_id, "gone", "nope").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");
    let (status, body) = call(
        &app,
        "DELETE",
        &format!(
            "/v1/rooms/{room_id}?expected_acl_version={}",
            acl_before_disband + 1
        ),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");

    // Group-only operations on a direct room use the frozen not_group_room error.
    let (status, direct) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [c]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct: {direct}");
    let direct_id = snowflake_id(&direct["id"]);
    for (method, uri, body) in [
        (
            "PATCH",
            format!("/v1/rooms/{direct_id}"),
            Some(json!({"expected_profile_version": 1, "name": "Nope"})),
        ),
        (
            "POST",
            format!("/v1/rooms/{direct_id}/owner-transfer"),
            Some(json!({"target_user_id": c, "expected_acl_version": 1})),
        ),
        (
            "PUT",
            format!("/v1/rooms/{direct_id}/mute-all"),
            Some(json!({"mute_all": true, "expected_acl_version": 1})),
        ),
        (
            "DELETE",
            format!("/v1/rooms/{direct_id}?expected_acl_version=1"),
            None,
        ),
    ] {
        let (status, body) = call(&app, method, &uri, Some(&a_token), &[], body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{method} {uri}: {body}");
        assert_eq!(body["error"]["code"], "not_group_room");
    }
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{direct_id}/members/{c}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "direct_members_immutable");
    deps.close().await;
}

#[tokio::test]
async fn group_creation_invite_validation_concurrency_and_scale_are_real() {
    let (app, deps) = test_app(5034).await;
    let pool = db().await;
    let (a, a_token) = identity_user("ia").await;
    let (b, b_token) = identity_user("ib").await;
    let (c, c_token) = identity_user("ic").await;
    let (d, d_token) = identity_user("id").await;
    let (e, _e_token) = identity_user("ie").await;
    let _ = (&c_token, &d_token, &b_token);
    make_friends(&app, &a_token, &b_token, b).await;

    let test_users: Vec<SnowflakeId> = vec![a, b, c, d, e];
    let counts_before: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms WHERE created_by = $1), \
                (SELECT count(*) FROM room_members WHERE user_id = ANY($2::bigint[])), \
                (SELECT count(*) FROM outbox_events WHERE payload->>'created_by' = $3), \
                (SELECT count(*) FROM user_control_events WHERE user_id = ANY($2::bigint[]))",
    )
    .bind(a)
    .bind(&test_users)
    .bind(a.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    for (payload, status, code) in [
        (
            json!({"type": "group", "name": "", "member_ids": [b]}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"type": "group", "name": "x".repeat(61), "member_ids": [b]}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"type": "group", "name": "Ok", "member_ids": []}),
            StatusCode::BAD_REQUEST,
            "invalid_member",
        ),
        (
            json!({"type": "group", "name": "Ok", "member_ids": [a]}),
            StatusCode::BAD_REQUEST,
            "invalid_member",
        ),
        (
            json!({"type": "group", "name": "Ok", "member_ids": [b, b]}),
            StatusCode::BAD_REQUEST,
            "invalid_member",
        ),
        (
            json!({"type": "group", "name": "Ok", "member_ids": [next_test_id(5035)]}),
            StatusCode::BAD_REQUEST,
            "invalid_member",
        ),
        (
            json!({"type": "group", "name": "Ok", "member_ids": [c]}),
            StatusCode::FORBIDDEN,
            "friendship_required",
        ),
        (
            json!({"type": "group", "name": "Ok", "member_ids": [b], "extra": 1}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
    ] {
        let (actual, body) = call(
            &app,
            "POST",
            "/v1/rooms",
            Some(&a_token),
            &[],
            Some(payload),
        )
        .await;
        assert_eq!(actual, status, "group create validation: {body}");
        assert_eq!(body["error"]["code"], code);
    }
    let counts_after: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms WHERE created_by = $1), \
                (SELECT count(*) FROM room_members WHERE user_id = ANY($2::bigint[])), \
                (SELECT count(*) FROM outbox_events WHERE payload->>'created_by' = $3), \
                (SELECT count(*) FROM user_control_events WHERE user_id = ANY($2::bigint[]))",
    )
    .bind(a)
    .bind(&test_users)
    .bind(a.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        counts_before, counts_after,
        "failed group creation must write nothing"
    );

    // Invite permissions, friendship gate and duplicate handling.
    let group = create_group(&app, &a_token, "Invite", &[b]).await;
    let room_id = snowflake_id(&group["id"]);
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&d_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "not_room_member");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "friendship_required");
    make_friends(&app, &a_token, &c_token, c).await;
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": next_test_id(5036)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_member");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c, "extra": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let before_invite_events = event_counts(&pool, room_id).await;
    make_friends(&app, &b_token, &c_token, c).await;
    let (status, added) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&b_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "member invites friend: {added}"
    );
    assert_eq!(added["membership_epoch"], 1);
    let after_invite_events = event_counts(&pool, room_id).await;
    assert_eq!(after_invite_events.0, before_invite_events.0 + 1);
    assert_eq!(after_invite_events.1, before_invite_events.1 + 1);
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "member_exists");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": e})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "friendship_required");
    let e_members: i64 =
        sqlx::query_scalar("SELECT count(*) FROM room_members WHERE room_id = $1 AND user_id = $2")
            .bind(room_id)
            .bind(e)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(e_members, 0);

    // Concurrent invites of the same user: one success, the rest member_exists, one event each.
    let events_before_race = event_counts(&pool, room_id).await;
    let acl_before_race = room_acl(&pool, room_id).await;
    let d_friend = {
        // Make A and D friends so the only remaining failure reason is membership.
        make_friends(&app, &a_token, &d_token, d).await;
        d
    };
    let results = concurrent_calls(
        &app,
        10,
        "POST",
        format!("/v1/rooms/{room_id}/members"),
        a_token.clone(),
        Some(json!({"user_id": d_friend})),
    )
    .await;
    let created = results
        .iter()
        .filter(|(status, _)| *status == StatusCode::CREATED)
        .count();
    let exists = results
        .iter()
        .filter(|(status, body)| {
            *status == StatusCode::CONFLICT && body["error"]["code"] == "member_exists"
        })
        .count();
    assert_eq!((created, exists), (1, 9), "concurrent invites: {results:?}");
    assert_eq!(room_acl(&pool, room_id).await, acl_before_race + 1);
    let events_after_race = event_counts(&pool, room_id).await;
    assert_eq!(events_after_race.0, events_before_race.0 + 1);
    assert_eq!(events_after_race.1, events_before_race.1 + 1);
    // Concurrent identical role changes: all succeed, only one actual change and acl bump.
    let acl_before_role = room_acl(&pool, room_id).await;
    let results = concurrent_calls(
        &app,
        10,
        "PATCH",
        format!("/v1/rooms/{room_id}/members/{c}/role"),
        a_token.clone(),
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert!(
        results.iter().all(|(status, _)| *status == StatusCode::OK),
        "concurrent no-op role changes: {results:?}"
    );
    assert_eq!(room_acl(&pool, room_id).await, acl_before_role + 1);

    // Concurrent owner transfers with the same expected acl: exactly one wins.
    let (_owner, owner_token) = identity_user("o1").await;
    let (t1, t1_token) = identity_user("o2").await;
    let (t2, t2_token) = identity_user("o3").await;
    make_friends(&app, &owner_token, &t1_token, t1).await;
    make_friends(&app, &owner_token, &t2_token, t2).await;
    let race_group = create_group(&app, &owner_token, "Transfer race", &[t1, t2]).await;
    let race_room = snowflake_id(&race_group["id"]);
    let transfer_uri = format!("/v1/rooms/{race_room}/owner-transfer");
    let transfer_one = call(
        &app,
        "POST",
        &transfer_uri,
        Some(&owner_token),
        &[],
        Some(json!({"target_user_id": t1, "expected_acl_version": 1})),
    );
    let transfer_two = call(
        &app,
        "POST",
        &transfer_uri,
        Some(&owner_token),
        &[],
        Some(json!({"target_user_id": t2, "expected_acl_version": 1})),
    );
    let ((s1, b1), (s2, b2)) = tokio::join!(transfer_one, transfer_two);
    let wins = [s1, s2].iter().filter(|s| **s == StatusCode::OK).count();
    assert_eq!(
        wins, 1,
        "exactly one owner transfer wins: {s1} {s2} {b1} {b2}"
    );
    for (status, body) in [(s1, b1), (s2, b2)] {
        if status != StatusCode::OK {
            assert_eq!(status, StatusCode::FORBIDDEN, "loser: {body}");
            assert_eq!(body["error"]["code"], "forbidden");
        }
    }
    let owners: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND role = 'owner' AND left_at IS NULL",
    )
    .bind(race_room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owners, 1);
    assert_eq!(room_acl(&pool, race_room).await, 2);

    // Concurrent identical disbands: one success, one event set, no duplicate removals.
    let (_df, df_token) = identity_user("d1").await;
    let (ef, ef_token) = identity_user("d2").await;
    make_friends(&app, &df_token, &ef_token, ef).await;
    let disband_group = create_group(&app, &df_token, "Disband race", &[ef]).await;
    let disband_room = snowflake_id(&disband_group["id"]);
    let results = concurrent_calls(
        &app,
        10,
        "DELETE",
        format!("/v1/rooms/{disband_room}?expected_acl_version=1"),
        df_token.clone(),
        None,
    )
    .await;
    let success = results
        .iter()
        .filter(|(status, _)| *status == StatusCode::NO_CONTENT)
        .count();
    let rejected = results
        .iter()
        .filter(|(status, body)| {
            *status == StatusCode::FORBIDDEN && body["error"]["code"] == "not_room_member"
        })
        .count();
    assert_eq!(
        (success, rejected),
        (1, 9),
        "concurrent disbands: {results:?}"
    );
    let control_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_control_events WHERE room_id = $1")
            .bind(disband_room)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(control_count, 4, "2 creation + 2 removals exactly once");
    let changed_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 \
         AND event_type = 'room.member.changed'",
    )
    .bind(disband_room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(changed_count, 1);
    assert_eq!(room_acl(&pool, disband_room).await, 2);

    // 500 active members: capacity fixture then a real owner disband with ordered controls.
    let (sf, sf_token) = identity_user("s1").await;
    make_friends(&app, &df_token, &sf_token, sf).await;
    let scale_group = create_group(&app, &df_token, "Scale", &[ef]).await;
    let scale_room = snowflake_id(&scale_group["id"]);
    let fake_generator = test_generator(5040);
    for _ in 0..498 {
        sqlx::query(
            "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
             VALUES ($1, $2, 1, 'member', 0, 0)",
        )
        .bind(scale_room)
        .bind(fake_generator.next().expect("capacity fixture member id"))
        .execute(&pool)
        .await
        .unwrap();
    }
    let scale_members: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(scale_room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(scale_members, 500);
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{scale_room}/members"),
        Some(&df_token),
        &[],
        Some(json!({"user_id": sf})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "capacity invite: {body}");
    assert_eq!(body["error"]["code"], "room_member_limit");
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{scale_room}?expected_acl_version=1"),
        Some(&df_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let scale_removed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events WHERE room_id = $1 \
         AND event_type = 'room.removed'",
    )
    .bind(scale_room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(scale_removed, 500);
    let scale_changed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 \
         AND event_type = 'room.member.changed'",
    )
    .bind(scale_room)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(scale_changed, 1);

    // Two groups sharing a member disband concurrently without deadlock or lost controls.
    let (_gx, gx_token) = identity_user("gx").await;
    let (_gy, gy_token) = identity_user("gy").await;
    let (gz, gz_token) = identity_user("gz").await;
    make_friends(&app, &gx_token, &gz_token, gz).await;
    make_friends(&app, &gy_token, &gz_token, gz).await;
    let group_x = create_group(&app, &gx_token, "Shared X", &[gz]).await;
    let group_y = create_group(&app, &gy_token, "Shared Y", &[gz]).await;
    let room_x = snowflake_id(&group_x["id"]);
    let room_y = snowflake_id(&group_y["id"]);
    let disband_x_uri = format!("/v1/rooms/{room_x}?expected_acl_version=1");
    let disband_y_uri = format!("/v1/rooms/{room_y}?expected_acl_version=1");
    let disband_x = call(&app, "DELETE", &disband_x_uri, Some(&gx_token), &[], None);
    let disband_y = call(&app, "DELETE", &disband_y_uri, Some(&gy_token), &[], None);
    let ((sx, bx), (sy, by)) = tokio::join!(disband_x, disband_y);
    assert_eq!(sx, StatusCode::NO_CONTENT, "{bx}");
    assert_eq!(sy, StatusCode::NO_CONTENT, "{by}");
    let shared_removed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events WHERE user_id = $1 \
         AND event_type = 'room.removed' AND room_id IN ($2, $3)",
    )
    .bind(gz)
    .bind(room_x)
    .bind(room_y)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(shared_removed, 2);
    let _ = (t1_token, t2_token, &t1, &t2, e, &c_token, sf_token);
    deps.close().await;
}

#[tokio::test]
async fn group_openim_profile_fields_versions_filters_and_invalid_input_are_real() {
    let (app, deps) = test_app(5036).await;
    let pool = db().await;
    let (a, a_token, a_second) = identity_user_two_sessions("gpa").await;
    let (b, b_token) = identity_user("gpb").await;
    let (c, c_token) = identity_user("gpc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;

    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Profile Group",
            "member_ids": [b, c],
            "admin_ids": [b],
            "announcement": "welcome",
            "introduction": "about",
            "ex": "ext",
            "group_type": 2,
            "need_verification": 1,
            "look_member_info": 1,
            "apply_member_friend": 1
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create extended group: {created}"
    );
    let room_id = snowflake_id(&created["id"]);
    assert_eq!(created["owner_user_id"], a.to_string());
    assert_eq!(created["member_count"], 3);
    assert_eq!(created["announcement"], "welcome");
    assert_eq!(created["announcement_updated_by"], a.to_string());
    assert!(created["announcement_updated_at"].is_string());
    assert_eq!(created["introduction"], "about");
    assert_eq!(created["ex"], "ext");
    assert_eq!(created["group_type"], 2);
    assert_eq!(created["need_verification"], 1);
    assert_eq!(created["look_member_info"], 1);
    assert_eq!(created["apply_member_friend"], 1);
    assert_eq!(created["profile_version"], 1);
    assert_eq!(created["acl_version"], 1);

    let roles: Vec<(SnowflakeId, String)> = sqlx::query_as(
        "SELECT user_id, role FROM room_members \
         WHERE room_id = $1 AND left_at IS NULL ORDER BY user_id",
    )
    .bind(room_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut expected_roles = vec![
        (a, "owner".to_string()),
        (b, "admin".to_string()),
        (c, "member".to_string()),
    ];
    expected_roles.sort_by_key(|(user_id, _)| *user_id);
    assert_eq!(roles, expected_roles);
    let member_meta: (String, Option<SnowflakeId>, Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT join_source, inviter_user_id, operator_user_id, member_acl_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(member_meta, ("create".to_string(), Some(a), Some(a), 1));

    let creation_events = event_counts(&pool, room_id).await;
    assert_eq!(creation_events, (1, 3, 0));

    let (status, second_device_detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_second),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "second device: {second_device_detail}"
    );
    assert_eq!(second_device_detail["introduction"], "about");
    assert_eq!(second_device_detail["owner_user_id"], a.to_string());

    let (status, direct_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create direct: {direct_created}"
    );
    let direct_id = snowflake_id(&direct_created["id"]);

    let (status, group_list) = call(
        &app,
        "GET",
        "/v1/rooms?type=group&limit=100",
        Some(&a_second),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "group list: {group_list}");
    let group_item = group_list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == room_id)
        .expect("group in filtered list");
    assert_eq!(group_item["owner_user_id"], a.to_string());
    assert_eq!(group_item["member_count"], 3);
    assert_eq!(group_item["announcement"], "welcome");
    assert_eq!(group_item["introduction"], "about");
    assert_eq!(group_item["ex"], "ext");
    assert_eq!(group_item["group_type"], 2);
    assert_eq!(group_item["need_verification"], 1);
    assert_eq!(group_item["look_member_info"], 1);
    assert_eq!(group_item["apply_member_friend"], 1);
    assert!(group_list["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| snowflake_id(&item["id"]) != direct_id));
    let (status, direct_list) = call(
        &app,
        "GET",
        "/v1/rooms?type=direct&limit=100",
        Some(&a_second),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "direct list: {direct_list}");
    let direct_item = direct_list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == direct_id)
        .expect("direct in filtered list");
    assert!(direct_item.get("owner_user_id").is_none());
    assert!(direct_item.get("introduction").is_none());
    assert!(direct_item.get("group_type").is_none());
    let (status, bad_filter) = call(
        &app,
        "GET",
        "/v1/rooms?type=channel",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "invalid type filter: {bad_filter}"
    );

    let profile_patch = json!({
        "expected_profile_version": 1,
        "name": "Profile Group Renamed",
        "announcement": "new welcome",
        "introduction": "new intro",
        "ex": "new ext",
        "group_type": 2,
        "need_verification": 2,
        "look_member_info": 0,
        "apply_member_friend": 0
    });
    let (status, updated) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(profile_patch.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "update group profile: {updated}");
    assert_eq!(updated["profile_version"], 2);
    assert_eq!(updated["name"], "Profile Group Renamed");
    assert_eq!(updated["announcement"], "new welcome");
    assert_eq!(updated["introduction"], "new intro");
    assert_eq!(updated["need_verification"], 2);
    assert_eq!(updated["look_member_info"], 0);
    assert_eq!(updated["apply_member_friend"], 0);
    assert_eq!(updated["announcement_updated_by"], a.to_string());
    let announcement_at = updated["announcement_updated_at"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, second_device_updated) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_second),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second_device_updated["profile_version"], 2);
    assert_eq!(second_device_updated["introduction"], "new intro");

    let mut noop_body = profile_patch.clone();
    noop_body["expected_profile_version"] = json!(2);
    let (status, noop) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_second),
        &[],
        Some(noop_body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "no-op profile update: {noop}");
    assert_eq!(noop["profile_version"], 2);
    assert_eq!(noop["announcement_updated_at"], announcement_at);
    assert_eq!(event_counts(&pool, room_id).await, creation_events);

    let (status, admin_update) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&b_token),
        &[],
        Some(json!({"expected_profile_version": 2, "announcement": "admin welcome"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "admin update: {admin_update}");
    assert_eq!(admin_update["profile_version"], 3);
    assert_eq!(admin_update["announcement_updated_by"], b.to_string());
    assert_eq!(event_counts(&pool, room_id).await, creation_events);

    let (status, forbidden) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&c_token),
        &[],
        Some(json!({"expected_profile_version": 3, "introduction": "forbidden"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "ordinary member: {forbidden}"
    );
    assert_eq!(forbidden["error"]["code"], "forbidden");
    let (status, conflict) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 2, "name": "Stale"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "stale version: {conflict}");
    assert_eq!(conflict["error"]["code"], "profile_version_conflict");
    let (status, direct_patch) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{direct_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "introduction": "direct intro"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "direct profile: {direct_patch}"
    );
    assert_eq!(direct_patch["error"]["code"], "not_group_room");

    let rooms_before: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms WHERE created_by = $1")
        .bind(a)
        .fetch_one(&pool)
        .await
        .unwrap();
    let too_long = "x".repeat(501);
    let invalid_requests = vec![
        json!({"type": "group", "name": "Bad", "member_ids": [b], "group_type": 1}),
        json!({"type": "group", "name": "Bad", "member_ids": [b], "need_verification": 3}),
        json!({"type": "group", "name": "Bad", "member_ids": [b], "look_member_info": 2}),
        json!({"type": "group", "name": "Bad", "member_ids": [b], "apply_member_friend": 2}),
        json!({"type": "group", "name": "Bad", "member_ids": [b], "announcement": too_long.clone()}),
        json!({"type": "group", "name": "Bad", "member_ids": [b], "introduction": too_long}),
        json!({"type": "group", "name": "Bad", "member_ids": [b], "ex": "x".repeat(4097)}),
        json!({"type": "group", "name": "", "member_ids": [b]}),
        json!({"type": "group", "name": "Bad", "member_ids": [b], "unknown": true}),
    ];
    for invalid in invalid_requests {
        let (status, response) = call(
            &app,
            "POST",
            "/v1/rooms",
            Some(&a_token),
            &[],
            Some(invalid),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "invalid group request: {response}"
        );
    }
    let invalid_members = vec![
        json!({"type": "group", "name": "Bad", "member_ids": [b, c], "admin_ids": [a]}),
        json!({"type": "group", "name": "Bad", "member_ids": [b, c], "admin_ids": [b, b]}),
        json!({"type": "group", "name": "Bad", "member_ids": [b], "admin_ids": [c]}),
        json!({"type": "group", "name": "Bad", "member_ids": [b, b]}),
        json!({"type": "group", "name": "Bad", "member_ids": []}),
        json!({"type": "direct", "member_ids": [b], "introduction": "direct"}),
    ];
    for invalid in invalid_members {
        let (status, response) = call(
            &app,
            "POST",
            "/v1/rooms",
            Some(&a_token),
            &[],
            Some(invalid),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "invalid member request: {response}"
        );
    }
    let rooms_after: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms WHERE created_by = $1")
        .bind(a)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rooms_after, rooms_before);
    assert_eq!(event_counts(&pool, room_id).await, creation_events);

    for invalid_update in [
        json!({"expected_profile_version": 3, "group_type": 1}),
        json!({"expected_profile_version": 3, "need_verification": 3}),
        json!({"expected_profile_version": 3, "introduction": "x".repeat(501)}),
    ] {
        let (status, response) = call(
            &app,
            "PATCH",
            &format!("/v1/rooms/{room_id}"),
            Some(&a_token),
            &[],
            Some(invalid_update),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "invalid profile update: {response}"
        );
    }

    let (status, final_detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(final_detail["profile_version"], 3);
    assert_eq!(final_detail["announcement"], "admin welcome");
    assert_eq!(final_detail["introduction"], "new intro");
    assert_eq!(final_detail["announcement_updated_by"], b.to_string());
    let (status, defaults) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Default Group", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "default group: {defaults}");
    assert_eq!(defaults["announcement"], "");
    assert!(defaults["announcement_updated_at"].is_null());
    assert!(defaults["announcement_updated_by"].is_null());
    assert_eq!(defaults["introduction"], "");
    assert_eq!(defaults["ex"], "");
    assert_eq!(defaults["group_type"], 2);
    assert_eq!(defaults["need_verification"], 0);
    assert_eq!(defaults["look_member_info"], 0);
    assert_eq!(defaults["apply_member_friend"], 0);
    assert_eq!(defaults["owner_user_id"], a.to_string());
    assert_eq!(defaults["member_count"], 2);
    deps.close().await;
}

#[tokio::test]
async fn group_join_request_flow_queries_idempotency_and_versions_are_real() {
    let (app, deps) = test_app(5037).await;
    let pool = db().await;
    let (a, a_token) = identity_user("jra").await;
    let (b, b_token) = identity_user("jrb").await;
    let (c, c_token) = identity_user("jrc").await;
    let (d, d_token) = identity_user("jrd").await;
    let (e, e_token) = identity_user("jre").await;
    let (f, f_token) = identity_user("jrf").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Join Requests",
            "member_ids": [b, c],
            "admin_ids": [b]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create request group: {created}"
    );
    let room_id = snowflake_id(&created["id"]);
    let room_before = room_state(&pool, room_id).await;
    let events_before = event_counts(&pool, room_id).await;
    assert_eq!(events_before, (1, 3, 0));
    for token in [&a_token, &b_token, &c_token, &d_token] {
        let (status, count) = call(
            &app,
            "GET",
            "/v1/rooms/join-requests/count",
            Some(token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "empty count: {count}");
        assert_eq!(count["incoming_pending"], 0);
    }

    let (status, applied) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&d_token),
        &[],
        Some(json!({"message": "let me in", "ex": "ext"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "D application: {applied}");
    assert_eq!(applied["outcome"], "pending");
    assert_eq!(applied["member"], Value::Null);
    assert_eq!(applied["request"]["room_id"], room_id.to_string());
    assert_eq!(applied["request"]["user_id"], d.to_string());
    assert_eq!(applied["request"]["status"], "pending");
    assert_eq!(applied["request"]["join_source"], "request");
    assert_eq!(applied["request"]["inviter_user_id"], Value::Null);
    assert_eq!(applied["request"]["handled_by"], Value::Null);
    assert_eq!(applied["request"]["message"], "let me in");
    assert_eq!(applied["request"]["ex"], "ext");
    assert_eq!(applied["request"]["handle_message"], "");
    assert!(applied["request"]["resolved_at"].is_null());
    assert!(applied["request"]["created_at"].is_string());
    let request_id = snowflake_id(&applied["request"]["id"]);

    let (status, duplicate) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&d_token),
        &[],
        Some(json!({"message": "changed", "ex": "other"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "duplicate application: {duplicate}");
    assert_eq!(duplicate["outcome"], "pending");
    assert_eq!(duplicate["request"]["id"], request_id.to_string());
    assert_eq!(duplicate["request"]["message"], "let me in");
    assert_eq!(duplicate["request"]["ex"], "ext");
    assert_eq!(room_state(&pool, room_id).await, room_before);
    assert_eq!(event_counts(&pool, room_id).await, events_before);
    let pending_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests \
         WHERE room_id = $1 AND status = 'pending'",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_rows, 1);

    for (token, expected) in [(&a_token, 1), (&b_token, 1), (&c_token, 0), (&d_token, 0)] {
        let (status, count) = call(
            &app,
            "GET",
            "/v1/rooms/join-requests/count",
            Some(token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(count["incoming_pending"], expected, "count for {expected}");
    }

    let (status, incoming_a) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=incoming",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "incoming owner: {incoming_a}");
    assert_eq!(incoming_a["items"].as_array().unwrap().len(), 1);
    assert_eq!(incoming_a["items"][0]["id"], request_id.to_string());
    let (status, incoming_b) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=incoming",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "incoming admin: {incoming_b}");
    assert_eq!(incoming_b["items"].as_array().unwrap().len(), 1);
    let (status, incoming_c) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=incoming",
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "incoming member: {incoming_c}");
    assert!(incoming_c["items"].as_array().unwrap().is_empty());
    let (status, outgoing_d) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=outgoing",
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "outgoing applicant: {outgoing_d}");
    assert_eq!(outgoing_d["items"].as_array().unwrap().len(), 1);
    assert_eq!(outgoing_d["items"][0]["id"], request_id.to_string());
    let (status, outgoing_a) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=outgoing",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(outgoing_a["items"].as_array().unwrap().is_empty());

    let (status, pending_filter) = call(
        &app,
        "GET",
        &format!("/v1/rooms/join-requests?direction=incoming&status=pending&room_id={room_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "incoming filters: {pending_filter}");
    assert_eq!(pending_filter["items"].as_array().unwrap().len(), 1);
    let (status, accepted_filter) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=incoming&status=accepted",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(accepted_filter["items"].as_array().unwrap().is_empty());
    for uri in [
        "/v1/rooms/join-requests",
        "/v1/rooms/join-requests?direction=sideways",
        "/v1/rooms/join-requests?direction=incoming&cursor=zzzz",
    ] {
        let (status, bad) = call(&app, "GET", uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "bad query {uri}: {bad}");
    }

    let (status, group_requests) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "room requests: {group_requests}");
    assert_eq!(group_requests["items"].as_array().unwrap().len(), 1);
    let (status, self_request) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests/{d}"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "self request: {self_request}");
    assert_eq!(self_request["id"], request_id.to_string());
    let (status, owner_request) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests/{d}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(owner_request["id"], request_id.to_string());
    let (status, member_denied) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "member list: {member_denied}"
    );
    assert_eq!(member_denied["error"]["code"], "forbidden");
    let (status, outsider_denied) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(outsider_denied["error"]["code"], "not_room_member");
    let (status, member_denied_user) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests/{d}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "member user query: {member_denied_user}"
    );
    assert_eq!(member_denied_user["error"]["code"], "forbidden");
    let (status, missing_user) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests/{f}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "missing request: {missing_user}"
    );
    assert_eq!(missing_user["error"]["code"], "group_request_not_found");
    let (status, too_long_message) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&f_token),
        &[],
        Some(json!({"message": "x".repeat(201)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(too_long_message["error"]["code"], "invalid_request");
    let (status, too_long_ex) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&f_token),
        &[],
        Some(json!({"ex": "x".repeat(4097)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(too_long_ex["error"]["code"], "invalid_request");

    let (status, member_accept) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{request_id}/accept"),
        Some(&c_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "member accept: {member_accept}"
    );
    let (status, accepted) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{request_id}/accept"),
        Some(&b_token),
        &[],
        Some(json!({"handle_message": "welcome"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "admin accept: {accepted}");
    assert_eq!(accepted["outcome"], "accepted");
    assert_eq!(accepted["request"]["status"], "accepted");
    assert_eq!(accepted["request"]["handled_by"], b.to_string());
    assert_eq!(accepted["request"]["handle_message"], "welcome");
    assert!(accepted["request"]["resolved_at"].is_string());
    assert_eq!(accepted["member"]["user_id"], d.to_string());
    assert_eq!(accepted["member"]["role"], "member");
    assert_eq!(accepted["member"]["join_seq"], 0);
    let member_meta: (String, Option<SnowflakeId>, Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT join_source, inviter_user_id, operator_user_id, member_acl_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(d)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(member_meta, ("request".to_string(), None, Some(b), 2));
    let room_after_accept = room_state(&pool, room_id).await;
    assert_eq!(room_after_accept.0, "active");
    assert_eq!(room_after_accept.1, room_before.1 + 1);
    assert_eq!(room_after_accept.3, room_before.3);
    assert_eq!(room_after_accept.4, room_before.4);
    assert_eq!(room_after_accept.5, room_before.5);
    assert_eq!(room_after_accept.6, room_before.6);
    let events_after_accept = event_counts(&pool, room_id).await;
    assert_eq!(
        events_after_accept,
        (events_before.0 + 1, events_before.1 + 1, events_before.2)
    );
    let (status, accepted_again) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{request_id}/accept"),
        Some(&b_token),
        &[],
        Some(json!({"handle_message": "second"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "repeat accept: {accepted_again}");
    assert_eq!(accepted_again["outcome"], "accepted");
    assert_eq!(accepted_again["request"]["handle_message"], "welcome");
    assert_eq!(accepted_again["member"]["user_id"], d.to_string());
    assert_eq!(room_state(&pool, room_id).await, room_after_accept);
    assert_eq!(event_counts(&pool, room_id).await, events_after_accept);
    let (status, conflict_reject) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{request_id}/reject"),
        Some(&a_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "reverse action: {conflict_reject}"
    );
    assert_eq!(conflict_reject["error"]["code"], "group_request_conflict");
    let (status, already_member) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&d_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "already member: {already_member}");
    assert_eq!(already_member["outcome"], "already_member");
    assert_eq!(already_member["member"]["user_id"], d.to_string());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM group_join_requests WHERE room_id = $1")
            .bind(room_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );

    let (status, e_applied) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&e_token),
        &[],
        Some(json!({"message": "please"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "E application: {e_applied}");
    let e_request_id = snowflake_id(&e_applied["request"]["id"]);
    let (status, rejected) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{e_request_id}/reject"),
        Some(&a_token),
        &[],
        Some(json!({"handle_message": "no"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner reject: {rejected}");
    assert_eq!(rejected["outcome"], "rejected");
    assert_eq!(rejected["request"]["status"], "rejected");
    assert_eq!(rejected["request"]["handled_by"], a.to_string());
    assert_eq!(rejected["request"]["handle_message"], "no");
    assert!(rejected["member"].is_null());
    assert_eq!(room_state(&pool, room_id).await, room_after_accept);
    assert_eq!(event_counts(&pool, room_id).await, events_after_accept);
    assert!(!active_member_exists(&pool, room_id, e).await);
    let (status, rejected_again) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{e_request_id}/reject"),
        Some(&b_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "repeat reject by admin: {rejected_again}"
    );
    assert_eq!(rejected_again["outcome"], "rejected");
    assert_eq!(rejected_again["request"]["handled_by"], a.to_string());
    let (status, accept_rejected) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{e_request_id}/accept"),
        Some(&a_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "accept rejected: {accept_rejected}"
    );
    assert_eq!(accept_rejected["error"]["code"], "group_request_conflict");
    let (status, e_reapplied) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&e_token),
        &[],
        Some(json!({"message": "again"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "E reapplication: {e_reapplied}"
    );
    let e_pending_id = snowflake_id(&e_reapplied["request"]["id"]);
    assert_ne!(e_pending_id, e_request_id);

    let (status, profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "need_verification": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "set verification mode: {profile}");
    assert_eq!(profile["profile_version"], 2);
    assert_eq!(profile["need_verification"], 1);
    assert_eq!(event_counts(&pool, room_id).await, events_after_accept);
    let (status, f_applied) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&f_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "mode 1 application: {f_applied}"
    );
    let f_request_id = snowflake_id(&f_applied["request"]["id"]);
    let (status, count_a) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests/count",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count_a["incoming_pending"], 2);
    let (status, page_one) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=incoming&status=pending&limit=1",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "page one: {page_one}");
    let page_one_items = page_one["items"].as_array().unwrap();
    assert_eq!(page_one_items.len(), 1);
    assert_eq!(page_one["has_more"], true);
    let cursor = page_one["next_cursor"]
        .as_str()
        .expect("pending next cursor");
    let (status, page_two) = call(
        &app,
        "GET",
        &format!(
            "/v1/rooms/join-requests?direction=incoming&status=pending&limit=1&cursor={cursor}"
        ),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "page two: {page_two}");
    let page_two_items = page_two["items"].as_array().unwrap();
    assert_eq!(page_two_items.len(), 1);
    assert_eq!(page_two["has_more"], false);
    let paged_ids = [
        snowflake_id(&page_one_items[0]["id"]),
        snowflake_id(&page_two_items[0]["id"]),
    ];
    assert!(paged_ids.contains(&e_pending_id));
    assert!(paged_ids.contains(&f_request_id));
    let (status, rejected_filter) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=outgoing&status=rejected",
        Some(&e_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "outgoing rejected filter: {rejected_filter}"
    );
    assert_eq!(rejected_filter["items"].as_array().unwrap().len(), 1);
    assert_eq!(rejected_filter["items"][0]["id"], e_request_id.to_string());
    let (status, outgoing_e) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=outgoing",
        Some(&e_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(outgoing_e["items"].as_array().unwrap().len(), 2);
    let (status, latest_f) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests/{f}"),
        Some(&f_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "self latest request: {latest_f}");
    assert_eq!(latest_f["id"], f_request_id.to_string());
    assert_eq!(latest_f["status"], "pending");
    deps.close().await;
    pool.close().await;
}

async fn active_member_exists(pool: &PgPool, room_id: SnowflakeId, user_id: SnowflakeId) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL)",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn group_direct_join_pending_cancellation_disband_and_errors_are_real() {
    let (app, deps) = test_app(5038).await;
    let pool = db().await;
    let (a, a_token) = identity_user("jda").await;
    let (b, b_token) = identity_user("jdb").await;
    let (c, c_token) = identity_user("jdc").await;
    let (d, d_token) = identity_user("jdd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &d_token, d).await;

    let (status, direct_join) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Direct Join",
            "member_ids": [b],
            "need_verification": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "mode 2 group: {direct_join}");
    let direct_join_id = snowflake_id(&direct_join["id"]);
    let direct_join_before = room_state(&pool, direct_join_id).await;
    let direct_join_events = event_counts(&pool, direct_join_id).await;
    assert_eq!(direct_join_events, (1, 2, 0));
    let (status, joined) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{direct_join_id}/join-requests"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct join: {joined}");
    assert_eq!(joined["outcome"], "joined");
    assert!(joined["request"].is_null());
    assert_eq!(joined["member"]["user_id"], c.to_string());
    let direct_meta: (String, Option<SnowflakeId>, Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT join_source, inviter_user_id, operator_user_id, member_acl_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_join_id)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(direct_meta, ("direct".to_string(), None, Some(c), 2));
    let direct_join_after = room_state(&pool, direct_join_id).await;
    assert_eq!(direct_join_after.1, direct_join_before.1 + 1);
    assert_eq!(direct_join_after.3, direct_join_before.3);
    assert_eq!(direct_join_after.4, direct_join_before.4);
    assert_eq!(direct_join_after.5, direct_join_before.5);
    assert_eq!(direct_join_after.6, direct_join_before.6);
    assert_eq!(
        event_counts(&pool, direct_join_id).await,
        (
            direct_join_events.0 + 1,
            direct_join_events.1 + 1,
            direct_join_events.2
        )
    );
    let (status, joined_again) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{direct_join_id}/join-requests"),
        Some(&c_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "already joined: {joined_again}");
    assert_eq!(joined_again["outcome"], "already_member");
    assert_eq!(joined_again["member"]["user_id"], c.to_string());
    assert_eq!(
        event_counts(&pool, direct_join_id).await.0,
        direct_join_events.0 + 1
    );

    let (status, direct_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct room: {direct_created}");
    let direct_id = snowflake_id(&direct_created["id"]);
    let (status, direct_join_rejected) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{direct_id}/join-requests"),
        Some(&c_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "direct join request: {direct_join_rejected}"
    );
    assert_eq!(direct_join_rejected["error"]["code"], "not_group_room");
    let missing_room = next_test_id(6500);
    let (status, missing) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{missing_room}/join-requests"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "missing room: {missing}");
    assert_eq!(missing["error"]["code"], "room_not_found");

    let (status, pending_direct) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Pending Direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let pending_direct_id = snowflake_id(&pending_direct["id"]);
    let (status, pending) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{pending_direct_id}/join-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "pending before switch"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "pending before switch: {pending}"
    );
    let pending_id = snowflake_id(&pending["request"]["id"]);
    let (status, patched) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{pending_direct_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "need_verification": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "switch to direct: {patched}");
    let (status, joined_after_sweep) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{pending_direct_id}/join-requests"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "join sweep: {joined_after_sweep}"
    );
    assert_eq!(joined_after_sweep["outcome"], "joined");
    let (pending_status, handled_by, resolved_at): (
        String,
        Option<SnowflakeId>,
        Option<DateTime<Utc>>,
    ) = sqlx::query_as(
        "SELECT status, handled_by, resolved_at FROM group_join_requests WHERE id = $1",
    )
    .bind(pending_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_status, "cancelled");
    assert!(handled_by.is_none());
    assert!(resolved_at.is_some());
    let (status, accept_cancelled) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{pending_id}/accept"),
        Some(&a_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "accept cancelled: {accept_cancelled}"
    );
    assert_eq!(accept_cancelled["error"]["code"], "group_request_conflict");
    let pending_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests \
         WHERE room_id = $1 AND status = 'pending'",
    )
    .bind(pending_direct_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_rows, 0);

    let (status, invite_cancel_group) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Invite Cancels Pending", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let invite_cancel_id = snowflake_id(&invite_cancel_group["id"]);
    let (status, d_pending) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{invite_cancel_id}/join-requests"),
        Some(&d_token),
        &[],
        Some(json!({"message": "will be invited"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "D pending: {d_pending}");
    let d_pending_id = snowflake_id(&d_pending["request"]["id"]);
    let (status, invited) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{invite_cancel_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": d})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "immediate invite: {invited}");
    assert_eq!(invited["user_id"], d.to_string());
    let (cancelled_status, invite_handled_by, invite_resolved_at): (
        String,
        Option<SnowflakeId>,
        Option<DateTime<Utc>>,
    ) = sqlx::query_as(
        "SELECT status, handled_by, resolved_at FROM group_join_requests WHERE id = $1",
    )
    .bind(d_pending_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cancelled_status, "cancelled");
    assert!(invite_handled_by.is_none());
    assert!(invite_resolved_at.is_some());
    let invited_meta: (String, Option<SnowflakeId>, Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT join_source, inviter_user_id, operator_user_id, member_acl_version \
             FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(invite_cancel_id)
    .bind(d)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(invited_meta, ("invite".to_string(), Some(a), Some(a), 2));
    let (status, accept_invited_pending) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{d_pending_id}/accept"),
        Some(&a_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "accept after direct invite: {accept_invited_pending}"
    );

    let (status, disband_group) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Disband Pending", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let disband_id = snowflake_id(&disband_group["id"]);
    let (status, e_pending) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{disband_id}/join-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "before disband"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "pending before disband: {e_pending}"
    );
    let disband_request_id = snowflake_id(&e_pending["request"]["id"]);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{disband_id}?expected_acl_version=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "disband pending group");
    let (db_status, db_handled_by, db_resolved_at): (
        String,
        Option<SnowflakeId>,
        Option<DateTime<Utc>>,
    ) = sqlx::query_as(
        "SELECT status, handled_by, resolved_at FROM group_join_requests WHERE id = $1",
    )
    .bind(disband_request_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(db_status, "cancelled");
    assert!(db_handled_by.is_none());
    assert!(db_resolved_at.is_some());
    let (status, invisible) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{disband_id}/join-requests"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "disbanded request read: {invisible}"
    );
    assert_eq!(invisible["error"]["code"], "room_not_found");
    let (status, accept_disbanded) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{disband_request_id}/accept"),
        Some(&a_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "accept disbanded: {accept_disbanded}"
    );
    assert_eq!(accept_disbanded["error"]["code"], "room_not_found");
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_join_request_concurrent_decisions_and_duplicate_creation_are_real() {
    let (app, deps) = test_app(5039).await;
    let pool = db().await;
    let (a, a_token) = identity_user("jca").await;
    let (b, b_token) = identity_user("jcb").await;
    let (c, c_token) = identity_user("jcc").await;
    let (d, d_token) = identity_user("jcd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Concurrent Requests",
            "member_ids": [b],
            "admin_ids": [b]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "concurrency group: {created}");
    let room_id = snowflake_id(&created["id"]);
    let state_before = room_state(&pool, room_id).await;
    let events_before = event_counts(&pool, room_id).await;
    let (status, pending) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "race me"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "pending race request: {pending}"
    );
    let request_id = snowflake_id(&pending["request"]["id"]);
    let accept_uri = format!("/v1/rooms/join-requests/{request_id}/accept");
    let reject_uri = format!("/v1/rooms/join-requests/{request_id}/reject");
    let (accept_result, reject_result) = tokio::join!(
        call(
            &app,
            "POST",
            &accept_uri,
            Some(&b_token),
            &[],
            Some(json!({})),
        ),
        call(
            &app,
            "POST",
            &reject_uri,
            Some(&a_token),
            &[],
            Some(json!({})),
        ),
    );
    let accept_won = accept_result.0 == StatusCode::OK;
    let reject_won = reject_result.0 == StatusCode::OK;
    assert_eq!(
        (accept_won as usize) + (reject_won as usize),
        1,
        "exactly one decision wins: accept={accept_result:?} reject={reject_result:?}"
    );
    let (db_status, handled_by): (String, Option<SnowflakeId>) =
        sqlx::query_as("SELECT status, handled_by FROM group_join_requests WHERE id = $1")
            .bind(request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let state_after = room_state(&pool, room_id).await;
    let events_after = event_counts(&pool, room_id).await;
    if accept_won {
        assert_eq!(accept_result.1["outcome"], "accepted");
        assert_eq!(reject_result.0, StatusCode::CONFLICT);
        assert_eq!(reject_result.1["error"]["code"], "group_request_conflict");
        assert_eq!(db_status, "accepted");
        assert_eq!(handled_by, Some(b));
        assert!(active_member_exists(&pool, room_id, c).await);
        assert_eq!(state_after.1, state_before.1 + 1);
        assert_eq!(events_after.0, events_before.0 + 1);
        assert_eq!(events_after.1, events_before.1 + 1);
        assert_eq!(events_after.2, events_before.2);
    } else {
        assert_eq!(reject_result.1["outcome"], "rejected");
        assert_eq!(accept_result.0, StatusCode::CONFLICT);
        assert_eq!(accept_result.1["error"]["code"], "group_request_conflict");
        assert_eq!(db_status, "rejected");
        assert_eq!(handled_by, Some(a));
        assert!(!active_member_exists(&pool, room_id, c).await);
        assert_eq!(state_after, state_before);
        assert_eq!(events_after, events_before);
    }

    let duplicate_uri = format!("/v1/rooms/{room_id}/join-requests");
    let (first, second) = tokio::join!(
        call(
            &app,
            "POST",
            &duplicate_uri,
            Some(&d_token),
            &[],
            Some(json!({"message": "duplicate concurrent"})),
        ),
        call(
            &app,
            "POST",
            &duplicate_uri,
            Some(&d_token),
            &[],
            Some(json!({"message": "duplicate concurrent"})),
        ),
    );
    let statuses = [first.0, second.0];
    assert!(
        statuses.contains(&StatusCode::CREATED) && statuses.contains(&StatusCode::OK),
        "one creates and one reuses pending: first={first:?} second={second:?}"
    );
    assert_eq!(first.1["outcome"], "pending");
    assert_eq!(second.1["outcome"], "pending");
    assert_eq!(first.1["request"]["id"], second.1["request"]["id"]);
    let d_request_id = snowflake_id(&first.1["request"]["id"]);
    let pending_d: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests \
         WHERE room_id = $1 AND user_id = $2 AND status = 'pending'",
    )
    .bind(room_id)
    .bind(d)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_d, 1);
    assert!(!active_member_exists(&pool, room_id, d).await);
    assert_eq!(room_state(&pool, room_id).await, state_after);
    assert_eq!(event_counts(&pool, room_id).await, events_after);
    let (status, latest_d) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests/{d}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "latest concurrent request: {latest_d}"
    );
    assert_eq!(latest_d["id"], d_request_id.to_string());
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_join_request_member_limit_failure_is_atomic_and_retryable() {
    let (app, deps) = test_app(5041).await;
    let pool = db().await;
    let (a, a_token) = identity_user("jla").await;
    let (b, b_token) = identity_user("jlb").await;
    let (d, d_token) = identity_user("jld").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Limit Requests", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "limit group: {created}");
    let room_id = snowflake_id(&created["id"]);
    let state_before = room_state(&pool, room_id).await;
    let events_before = event_counts(&pool, room_id).await;
    let fake_generator = test_generator(5043);
    let mut first_fake = None;
    for _ in 0..497 {
        let fake_id = fake_generator.next().expect("fake member id");
        if first_fake.is_none() {
            first_fake = Some(fake_id);
        }
        sqlx::query(
            "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
             VALUES ($1, $2, 1, 'member', 0, 0)",
        )
        .bind(room_id)
        .bind(fake_id)
        .execute(&pool)
        .await
        .unwrap();
    }
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active, 499);
    let (status, pending) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&d_token),
        &[],
        Some(json!({"message": "one more"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "pending at 499: {pending}");
    let request_id = snowflake_id(&pending["request"]["id"]);
    let extra_fake = fake_generator.next().expect("extra fake member id");
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES ($1, $2, 1, 'member', 0, 0)",
    )
    .bind(room_id)
    .bind(extra_fake)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL"
        )
        .bind(room_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        500
    );
    let state_before_accept = room_state(&pool, room_id).await;
    let events_before_accept = event_counts(&pool, room_id).await;
    let (status, limit_error) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{request_id}/accept"),
        Some(&a_token),
        &[],
        Some(json!({"handle_message": "full"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "accept full group: {limit_error}"
    );
    assert_eq!(limit_error["error"]["code"], "room_member_limit");
    let request_status: String =
        sqlx::query_scalar("SELECT status FROM group_join_requests WHERE id = $1")
            .bind(request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(request_status, "pending");
    assert!(!active_member_exists(&pool, room_id, d).await);
    assert_eq!(room_state(&pool, room_id).await, state_before_accept);
    assert_eq!(event_counts(&pool, room_id).await, events_before_accept);
    assert_eq!(state_before_accept.1, state_before.1);
    assert_eq!(events_before_accept, events_before);

    let first_fake = first_fake.expect("at least one fake member");
    sqlx::query(
        "UPDATE room_members SET left_at = now() \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(first_fake)
    .execute(&pool)
    .await
    .unwrap();
    let (status, accepted) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{request_id}/accept"),
        Some(&a_token),
        &[],
        Some(json!({"handle_message": "space now"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "retry accept: {accepted}");
    assert_eq!(accepted["outcome"], "accepted");
    assert_eq!(accepted["request"]["status"], "accepted");
    assert_eq!(accepted["request"]["handled_by"], a.to_string());
    assert_eq!(accepted["member"]["user_id"], d.to_string());
    assert!(active_member_exists(&pool, room_id, d).await);
    let final_state = room_state(&pool, room_id).await;
    assert_eq!(final_state.1, state_before.1 + 1);
    assert_eq!(final_state.3, state_before.3);
    assert_eq!(final_state.4, state_before.4);
    assert_eq!(final_state.5, state_before.5);
    assert_eq!(final_state.6, state_before.6);
    let final_events = event_counts(&pool, room_id).await;
    assert_eq!(final_events.0, events_before.0 + 1);
    assert_eq!(final_events.1, events_before.1 + 1);
    assert_eq!(final_events.2, events_before.2);
    let member_meta: (String, Option<SnowflakeId>, Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT join_source, inviter_user_id, operator_user_id, member_acl_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(d)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(member_meta, ("request".to_string(), None, Some(a), 2));
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_join_request_accept_and_immediate_invite_race_is_linearized() {
    let (app, deps) = test_app(5044).await;
    let pool = db().await;
    let (a, a_token) = identity_user("jva").await;
    let (b, b_token) = identity_user("jvb").await;
    let (e, e_token) = identity_user("jve").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &e_token, e).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Accept Invite Race", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "race group: {created}");
    let room_id = snowflake_id(&created["id"]);
    let state_before = room_state(&pool, room_id).await;
    let events_before = event_counts(&pool, room_id).await;
    let (status, pending) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&e_token),
        &[],
        Some(json!({"message": "accept or invite"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "race pending: {pending}");
    let request_id = snowflake_id(&pending["request"]["id"]);
    let accept_uri = format!("/v1/rooms/join-requests/{request_id}/accept");
    let invite_uri = format!("/v1/rooms/{room_id}/members");
    let (accept_result, invite_result) = tokio::join!(
        call(
            &app,
            "POST",
            &accept_uri,
            Some(&a_token),
            &[],
            Some(json!({})),
        ),
        call(
            &app,
            "POST",
            &invite_uri,
            Some(&a_token),
            &[],
            Some(json!({"user_id": e})),
        ),
    );
    let accept_won = accept_result.0 == StatusCode::OK;
    let invite_won = invite_result.0 == StatusCode::CREATED;
    assert_eq!(
        (accept_won as usize) + (invite_won as usize),
        1,
        "exactly one path wins: accept={accept_result:?} invite={invite_result:?}"
    );
    let (request_status, handled_by): (String, Option<SnowflakeId>) =
        sqlx::query_as("SELECT status, handled_by FROM group_join_requests WHERE id = $1")
            .bind(request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let member_meta: (String, Option<SnowflakeId>, Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT join_source, inviter_user_id, operator_user_id, member_acl_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(e)
    .fetch_one(&pool)
    .await
    .unwrap();
    let member_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(e)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(member_rows, 1);
    let state_after = room_state(&pool, room_id).await;
    let events_after = event_counts(&pool, room_id).await;
    assert_eq!(state_after.1, state_before.1 + 1);
    assert_eq!(events_after.0, events_before.0 + 1);
    assert_eq!(events_after.1, events_before.1 + 1);
    assert_eq!(events_after.2, events_before.2);
    if accept_won {
        assert_eq!(accept_result.1["outcome"], "accepted");
        assert_eq!(invite_result.0, StatusCode::CONFLICT);
        assert_eq!(invite_result.1["error"]["code"], "member_exists");
        assert_eq!(request_status, "accepted");
        assert_eq!(handled_by, Some(a));
        assert_eq!(member_meta, ("request".to_string(), None, Some(a), 2));
    } else {
        assert_eq!(invite_result.1["user_id"], e.to_string());
        assert_eq!(accept_result.0, StatusCode::CONFLICT);
        assert_eq!(accept_result.1["error"]["code"], "group_request_conflict");
        assert_eq!(request_status, "cancelled");
        assert!(handled_by.is_none());
        assert_eq!(member_meta, ("invite".to_string(), Some(a), Some(a), 2));
    }
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_pending_invite_source_is_listed_and_accepted_through_same_decision_path() {
    let (app, deps) = test_app(5045).await;
    let pool = db().await;
    let (a, a_token) = identity_user("jia").await;
    let (b, b_token) = identity_user("jib").await;
    let (c, c_token) = identity_user("jic").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Invite Source Group",
            "member_ids": [b],
            "admin_ids": [b]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "invite source group: {created}"
    );
    let room_id = snowflake_id(&created["id"]);
    let state_before = room_state(&pool, room_id).await;
    let events_before = event_counts(&pool, room_id).await;
    let invite_generator = test_generator(5046);
    let invite_request_id = invite_generator.next().expect("invite request id");
    sqlx::query(
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, join_source, inviter_user_id, message) \
         VALUES ($1, $2, $3, 'invite', $4, 'invite from A')",
    )
    .bind(invite_request_id)
    .bind(room_id)
    .bind(c)
    .bind(a)
    .execute(&pool)
    .await
    .unwrap();
    let (status, incoming) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=incoming",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "incoming invite source: {incoming}");
    let item = incoming["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == invite_request_id)
        .expect("invite source in incoming list");
    assert_eq!(item["join_source"], "invite");
    assert_eq!(item["inviter_user_id"], a.to_string());
    assert_eq!(item["status"], "pending");
    let (status, count_a) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests/count",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count_a["incoming_pending"], 1);
    let (status, accepted) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{invite_request_id}/accept"),
        Some(&b_token),
        &[],
        Some(json!({"handle_message": "accepted"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept invite source: {accepted}");
    assert_eq!(accepted["outcome"], "accepted");
    assert_eq!(accepted["request"]["join_source"], "invite");
    assert_eq!(accepted["request"]["inviter_user_id"], a.to_string());
    assert_eq!(accepted["request"]["handled_by"], b.to_string());
    assert_eq!(accepted["member"]["user_id"], c.to_string());
    let member_meta: (String, Option<SnowflakeId>, Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT join_source, inviter_user_id, operator_user_id, member_acl_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(member_meta, ("invite".to_string(), Some(a), Some(b), 2));
    let state_after = room_state(&pool, room_id).await;
    let events_after = event_counts(&pool, room_id).await;
    assert_eq!(state_after.1, state_before.1 + 1);
    assert_eq!(events_after.0, events_before.0 + 1);
    assert_eq!(events_after.1, events_before.1 + 1);
    assert_eq!(events_after.2, events_before.2);
    let (status, outgoing) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=outgoing",
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "outgoing invite source: {outgoing}");
    let outgoing_item = outgoing["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == invite_request_id)
        .expect("accepted invite in outgoing history");
    assert_eq!(outgoing_item["status"], "accepted");
    assert_eq!(outgoing_item["join_source"], "invite");
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn member_read_surface_policies_profile_and_summary_are_real() {
    let (app, deps) = test_app(5047).await;
    let pool = db().await;
    let (a, a_token) = identity_user("mra").await;
    let (b, b_token) = identity_user("mrb").await;
    let (c, c_token) = identity_user("mrc").await;
    let (d, d_token) = identity_user("mrd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Member Read Group",
            "member_ids": [b, c],
            "admin_ids": [b],
            "look_member_info": 1
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "member read group: {created}");
    let room_id = snowflake_id(&created["id"]);
    let state_after_create = room_state(&pool, room_id).await;
    let events_after_create = event_counts(&pool, room_id).await;
    assert_eq!(events_after_create, (1, 3, 0));

    let (status, owner_list) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members?limit=100"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner member list: {owner_list}");
    assert_eq!(owner_list["acl_version"], 1);
    assert!(owner_list["member_cursor"].is_string());
    let initial_cursor = owner_list["member_cursor"].as_str().unwrap().to_string();
    let members = owner_list["items"].as_array().unwrap();
    assert_eq!(members.len(), 3);
    for member in members {
        assert_eq!(member["join_source"], "create");
        assert_eq!(member["member_acl_version"], 1);
        assert_eq!(member["group_nickname"], "");
        assert_eq!(member["member_ex"], "");
        assert!(member.get("left_at").is_some());
        assert!(member["left_at"].is_null());
        assert!(member.get("username").is_none());
        assert!(member.get("display_name").is_none());
        assert!(member.get("avatar_url").is_none());
        assert!(member.get("bio").is_none());
    }
    let owner_item = members
        .iter()
        .find(|member| snowflake_id(&member["user_id"]) == a)
        .unwrap();
    assert_eq!(owner_item["role"], "owner");
    assert!(owner_item["inviter_user_id"].is_null());
    assert_eq!(owner_item["operator_user_id"], a.to_string());
    let admin_item = members
        .iter()
        .find(|member| snowflake_id(&member["user_id"]) == b)
        .unwrap();
    assert_eq!(admin_item["role"], "admin");
    assert_eq!(admin_item["inviter_user_id"], a.to_string());
    let member_item = members
        .iter()
        .find(|member| snowflake_id(&member["user_id"]) == c)
        .unwrap();
    assert_eq!(member_item["role"], "member");
    assert_eq!(member_item["inviter_user_id"], a.to_string());

    for (role, expected) in [("owner", 1usize), ("admin", 1), ("member", 1)] {
        let (status, filtered) = call(
            &app,
            "GET",
            &format!("/v1/rooms/{room_id}/members?role={role}"),
            Some(&a_token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "role filter {role}: {filtered}");
        assert_eq!(filtered["items"].as_array().unwrap().len(), expected);
        assert!(filtered["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|member| member["role"] == role));
    }
    let (status, bad_role) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members?role=guest"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "bad role filter: {bad_role}"
    );

    let mut paged_ids = Vec::new();
    let mut page_cursor: Option<String> = None;
    for _ in 0..5 {
        let uri = match &page_cursor {
            Some(cursor) => format!("/v1/rooms/{room_id}/members?limit=1&cursor={cursor}"),
            None => format!("/v1/rooms/{room_id}/members?limit=1"),
        };
        let (status, page) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::OK, "member page: {page}");
        assert_eq!(page["acl_version"], 1);
        assert_eq!(page["member_cursor"], initial_cursor);
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        paged_ids.push(snowflake_id(&items[0]["user_id"]));
        if page["has_more"] == true {
            page_cursor = page["next_cursor"].as_str().map(str::to_string);
            assert!(page_cursor.is_some());
        } else {
            assert!(page["next_cursor"].is_null());
            break;
        }
    }
    paged_ids.sort();
    let mut expected_ids = vec![a, b, c];
    expected_ids.sort();
    assert_eq!(paged_ids, expected_ids);
    let (status, invalid_cursor) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members?cursor=not-a-cursor"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "invalid member cursor: {invalid_cursor}"
    );
    assert_eq!(invalid_cursor["error"]["code"], "invalid_cursor");

    let (status, detail_b) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "member detail: {detail_b}");
    assert_eq!(detail_b["user_id"], b.to_string());
    assert_eq!(detail_b["role"], "admin");
    assert!(detail_b.get("username").is_none());
    let (status, missing_detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members/{d}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "missing member detail: {missing_detail}"
    );
    assert_eq!(missing_detail["error"]["code"], "member_not_found");

    let (status, batch) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/batch"),
        Some(&a_token),
        &[],
        Some(json!({"user_ids": [b, c, d]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "member batch: {batch}");
    let batch_items = batch["items"].as_array().unwrap();
    assert_eq!(batch_items.len(), 2);
    assert!(batch_items
        .iter()
        .all(|member| snowflake_id(&member["user_id"]) != d));
    assert!(batch_items
        .iter()
        .all(|member| member.get("username").is_none()));
    let (status, oversized_batch) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/batch"),
        Some(&a_token),
        &[],
        Some(json!({"user_ids": vec![b; 501]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "oversized batch: {oversized_batch}"
    );

    let (status, member_ids) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/member-ids"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "member ids: {member_ids}");
    assert_eq!(member_ids["acl_version"], 1);
    assert_eq!(member_ids["member_cursor"], initial_cursor);
    assert_eq!(member_ids["user_ids"].as_array().unwrap().len(), 3);
    assert_eq!(member_ids["user_ids"][0], expected_ids[0].to_string());

    let (status, summary) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/summary"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "group summary: {summary}");
    assert_eq!(summary["id"], room_id.to_string());
    assert_eq!(summary["type"], "group");
    assert_eq!(summary["owner_user_id"], a.to_string());
    assert_eq!(summary["member_count"], 3);
    assert_eq!(summary["look_member_info"], 1);
    assert_eq!(summary["acl_version"], 1);
    assert_eq!(summary["profile_version"], 1);
    assert!(summary.get("membership").is_none());
    assert!(summary.get("last_message").is_none());

    for (method, path) in [
        ("GET", format!("/v1/rooms/{room_id}/members")),
        ("GET", format!("/v1/rooms/{room_id}/member-ids")),
        ("GET", format!("/v1/rooms/{room_id}/members/{b}")),
        ("GET", format!("/v1/rooms/{room_id}/members/{d}")),
        (
            "GET",
            format!("/v1/rooms/{room_id}/members/changes?cursor={initial_cursor}"),
        ),
    ] {
        let (status, body) = call(&app, method, &path, Some(&c_token), &[], None).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "visibility {method} {path}: {body}"
        );
        assert_eq!(body["error"]["code"], "group_member_visibility_forbidden");
    }
    let (status, self_batch) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/batch"),
        Some(&c_token),
        &[],
        Some(json!({"user_ids": [c]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "self batch under visibility policy: {self_batch}"
    );
    assert_eq!(
        self_batch["error"]["code"],
        "group_member_visibility_forbidden"
    );
    let (status, self_detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "self detail under visibility policy: {self_detail}"
    );
    assert_eq!(self_detail["user_id"], c.to_string());
    let (status, member_summary) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/summary"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "member summary: {member_summary}");
    let (status, outsider_summary) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/summary"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "outsider summary: {outsider_summary}"
    );
    assert_eq!(outsider_summary["error"]["code"], "not_room_member");
    for (method, path) in [
        ("GET", format!("/v1/rooms/{room_id}/members")),
        ("GET", format!("/v1/rooms/{room_id}/member-ids")),
        ("GET", format!("/v1/rooms/{room_id}/members/{d}")),
        (
            "GET",
            format!("/v1/rooms/{room_id}/members/changes?cursor={initial_cursor}"),
        ),
    ] {
        let (status, body) = call(&app, method, &path, Some(&d_token), &[], None).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "outsider {method} {path}: {body}"
        );
        assert_eq!(body["error"]["code"], "not_room_member");
    }
    let (status, outsider_batch) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/batch"),
        Some(&d_token),
        &[],
        Some(json!({"user_ids": [c]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "outsider batch: {outsider_batch}"
    );
    assert_eq!(outsider_batch["error"]["code"], "not_room_member");

    let (status, admin_list) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "admin list under policy: {admin_list}"
    );
    let (status, admin_detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "admin detail under policy: {admin_detail}"
    );

    let (status, self_profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/profile"),
        Some(&c_token),
        &[],
        Some(json!({"group_nickname": "C-nick", "member_ex": "C-ext"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "self profile update: {self_profile}"
    );
    assert_eq!(self_profile["user_id"], c.to_string());
    assert_eq!(self_profile["group_nickname"], "C-nick");
    assert_eq!(self_profile["member_ex"], "C-ext");
    assert_eq!(self_profile["member_acl_version"], 2);
    let state_after_self_profile = room_state(&pool, room_id).await;
    assert_eq!(state_after_self_profile.1, state_after_create.1 + 1);
    assert_eq!(state_after_self_profile.3, state_after_create.3);
    assert_eq!(state_after_self_profile.4, state_after_create.4);
    assert_eq!(state_after_self_profile.5, state_after_create.5);
    assert_eq!(state_after_self_profile.6, state_after_create.6);
    assert_eq!(event_counts(&pool, room_id).await, events_after_create);
    let (status, self_noop) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/profile"),
        Some(&c_token),
        &[],
        Some(json!({"group_nickname": "C-nick", "member_ex": "C-ext"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "no-op self profile: {self_noop}");
    assert_eq!(self_noop["member_acl_version"], 2);
    assert_eq!(room_acl(&pool, room_id).await, 2);
    assert_eq!(event_counts(&pool, room_id).await, events_after_create);

    let (status, policy_patch) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"expected_profile_version": 1, "look_member_info": 0})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "visibility policy patch: {policy_patch}"
    );
    assert_eq!(policy_patch["look_member_info"], 0);
    assert_eq!(policy_patch["profile_version"], 2);
    assert_eq!(room_acl(&pool, room_id).await, 2);
    assert_eq!(event_counts(&pool, room_id).await, events_after_create);

    let (status, c_list) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "member list after policy switch: {c_list}"
    );
    let (status, c_ids) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/member-ids"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "member ids after policy switch: {c_ids}"
    );
    let (status, c_batch) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/batch"),
        Some(&c_token),
        &[],
        Some(json!({"user_ids": [b]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "member batch after policy switch: {c_batch}"
    );
    let (status, c_changes) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members/changes?cursor={initial_cursor}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "member changes after policy switch: {c_changes}"
    );
    assert_eq!(c_changes["items"].as_array().unwrap().len(), 1);
    assert_eq!(c_changes["items"][0]["user_id"], c.to_string());
    assert_eq!(c_changes["items"][0]["member_acl_version"], 2);
    assert!(c_changes["items"][0]["left_at"].is_null());

    let (status, admin_profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/profile"),
        Some(&b_token),
        &[],
        Some(json!({"member_ex": "admin-ext"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "admin profile update: {admin_profile}"
    );
    assert_eq!(admin_profile["member_ex"], "admin-ext");
    assert_eq!(admin_profile["member_acl_version"], 3);
    assert_eq!(admin_profile["role"], "member");
    let (status, owner_profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/profile"),
        Some(&a_token),
        &[],
        Some(json!({"group_nickname": "C-owner-nick"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "owner profile update: {owner_profile}"
    );
    assert_eq!(owner_profile["group_nickname"], "C-owner-nick");
    assert_eq!(owner_profile["member_acl_version"], 4);
    assert_eq!(room_acl(&pool, room_id).await, 4);
    let (status, forbidden_profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}/profile"),
        Some(&c_token),
        &[],
        Some(json!({"group_nickname": "not-allowed"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "member edits other: {forbidden_profile}"
    );
    assert_eq!(forbidden_profile["error"]["code"], "forbidden");
    let (status, long_profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/profile"),
        Some(&a_token),
        &[],
        Some(json!({"group_nickname": "x".repeat(61)})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "overlong profile: {long_profile}"
    );
    let (status, unknown_profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/profile"),
        Some(&a_token),
        &[],
        Some(json!({"group_nickname": "C-owner-nick", "role": "owner"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "unknown profile field: {unknown_profile}"
    );
    let (status, noop_owner_profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/profile"),
        Some(&a_token),
        &[],
        Some(json!({"group_nickname": "C-owner-nick", "member_ex": "admin-ext"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "owner no-op profile: {noop_owner_profile}"
    );
    assert_eq!(noop_owner_profile["member_acl_version"], 4);
    assert_eq!(room_acl(&pool, room_id).await, 4);
    assert_eq!(event_counts(&pool, room_id).await, events_after_create);

    let (status, final_summary) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/summary"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "final summary: {final_summary}");
    assert_eq!(final_summary["member_count"], 3);
    assert_eq!(final_summary["owner_user_id"], a.to_string());
    assert_eq!(final_summary["acl_version"], 4);
    assert_eq!(final_summary["profile_version"], 2);
    assert_eq!(final_summary["look_member_info"], 0);

    let (status, direct_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct room: {direct_created}");
    let direct_id = snowflake_id(&direct_created["id"]);
    let (status, direct_members) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct_id}/members"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "direct member list: {direct_members}"
    );
    assert_eq!(direct_members["items"].as_array().unwrap().len(), 2);
    assert!(direct_members["member_cursor"].is_string());
    let (status, direct_summary) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct_id}/summary"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "direct summary: {direct_summary}"
    );
    assert_eq!(direct_summary["error"]["code"], "not_group_room");
    let (status, direct_profile) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{direct_id}/members/{b}/profile"),
        Some(&a_token),
        &[],
        Some(json!({"group_nickname": "direct"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "direct profile: {direct_profile}"
    );
    assert_eq!(direct_profile["error"]["code"], "not_group_room");
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn member_changes_track_join_leave_role_mute_profile_transfer_disband_are_real() {
    let (app, deps) = test_app(5048).await;
    let pool = db().await;
    let (a, a_token) = identity_user("mca").await;
    let (b, b_token) = identity_user("mcb").await;
    let (c, c_token) = identity_user("mcc").await;
    let (d, d_token) = identity_user("mcd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &a_token, &d_token, d).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Member Changes", "member_ids": [b, c]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "member changes group: {created}"
    );
    let room_id = snowflake_id(&created["id"]);
    let (initial_list, cursor_s0, acl_s0) = member_snapshot(&app, &a_token, room_id).await;
    assert_eq!(initial_list["items"].as_array().unwrap().len(), 3);
    assert_eq!(acl_s0, 1);

    let (status, invited_d) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": d})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "invite D: {invited_d}");
    assert_eq!(invited_d["join_source"], "invite");
    assert_eq!(invited_d["inviter_user_id"], a.to_string());
    assert_eq!(invited_d["operator_user_id"], a.to_string());
    assert_eq!(invited_d["member_acl_version"], 2);
    let (status, changes_d) = member_changes_page(&app, &a_token, room_id, &cursor_s0, 100).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "changes after D invite: {changes_d}"
    );
    let d_items = changes_d["items"].as_array().unwrap();
    assert_eq!(d_items.len(), 1);
    assert_eq!(d_items[0]["user_id"], d.to_string());
    assert_eq!(d_items[0]["member_acl_version"], 2);
    assert!(d_items[0]["left_at"].is_null());
    assert_eq!(d_items[0]["join_source"], "invite");
    assert_eq!(changes_d["has_more"], false);
    assert!(changes_d["next_cursor"].is_null());

    let (_, cursor_s1, acl_s1) = member_snapshot(&app, &a_token, room_id).await;
    assert_eq!(acl_s1, 2);
    let (status, kicked_c) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{c}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "kick C: {kicked_c}");
    let (status, changes_kicked) =
        member_changes_page(&app, &a_token, room_id, &cursor_s1, 100).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "changes after kick: {changes_kicked}"
    );
    let kicked_items = changes_kicked["items"].as_array().unwrap();
    assert_eq!(kicked_items.len(), 1);
    assert_eq!(kicked_items[0]["user_id"], c.to_string());
    assert_eq!(kicked_items[0]["membership_epoch"], 1);
    assert_eq!(kicked_items[0]["member_acl_version"], 3);
    assert!(kicked_items[0]["left_at"].is_string());
    let (_, cursor_s2, acl_s2) = member_snapshot(&app, &a_token, room_id).await;
    assert_eq!(acl_s2, 3);

    let (status, reinvited_c) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "reinvite C: {reinvited_c}");
    assert_eq!(reinvited_c["membership_epoch"], 2);
    assert_eq!(reinvited_c["join_source"], "invite");
    assert_eq!(reinvited_c["member_acl_version"], 4);
    assert_eq!(reinvited_c["group_nickname"], "");
    assert_eq!(reinvited_c["member_ex"], "");
    let (status, changes_rejoined) =
        member_changes_page(&app, &a_token, room_id, &cursor_s2, 100).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "changes after reinvite: {changes_rejoined}"
    );
    let rejoined_items = changes_rejoined["items"].as_array().unwrap();
    assert_eq!(rejoined_items.len(), 1);
    assert_eq!(rejoined_items[0]["user_id"], c.to_string());
    assert_eq!(rejoined_items[0]["membership_epoch"], 2);
    assert_eq!(rejoined_items[0]["member_acl_version"], 4);
    assert!(rejoined_items[0]["left_at"].is_null());
    let (_, cursor_s3, acl_s3) = member_snapshot(&app, &a_token, room_id).await;
    assert_eq!(acl_s3, 4);

    let (status, role_changed) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "role change: {role_changed}");
    assert_eq!(role_changed["role"], "admin");
    assert_eq!(role_changed["member_acl_version"], 5);
    let (status, changes_role) =
        member_changes_page(&app, &a_token, room_id, &cursor_s3, 100).await;
    assert_eq!(status, StatusCode::OK, "changes after role: {changes_role}");
    let role_items = changes_role["items"].as_array().unwrap();
    assert_eq!(role_items.len(), 1);
    assert_eq!(role_items[0]["user_id"], b.to_string());
    assert_eq!(role_items[0]["role"], "admin");
    assert_eq!(role_items[0]["member_acl_version"], 5);
    let (_, cursor_s4, acl_s4) = member_snapshot(&app, &a_token, room_id).await;
    assert_eq!(acl_s4, 5);

    let muted_until = (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
    let (status, muted) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": muted_until, "expected_epoch": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mute C: {muted}");
    assert!(muted["muted_until"].is_string());
    assert_eq!(muted["member_acl_version"], 6);
    let (status, changes_muted) =
        member_changes_page(&app, &a_token, room_id, &cursor_s4, 100).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "changes after mute: {changes_muted}"
    );
    let muted_items = changes_muted["items"].as_array().unwrap();
    assert_eq!(muted_items.len(), 1);
    assert_eq!(muted_items[0]["user_id"], c.to_string());
    assert_eq!(muted_items[0]["member_acl_version"], 6);
    assert!(muted_items[0]["muted_until"].is_string());
    let (_, cursor_s5, acl_s5) = member_snapshot(&app, &a_token, room_id).await;
    assert_eq!(acl_s5, 6);

    let (status, profile_changed) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/profile"),
        Some(&c_token),
        &[],
        Some(json!({"group_nickname": "rejoined", "member_ex": "post-rejoin"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "profile change C: {profile_changed}"
    );
    assert_eq!(profile_changed["group_nickname"], "rejoined");
    assert_eq!(profile_changed["member_ex"], "post-rejoin");
    assert_eq!(profile_changed["member_acl_version"], 7);
    let (status, changes_profile) =
        member_changes_page(&app, &a_token, room_id, &cursor_s5, 100).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "changes after profile: {changes_profile}"
    );
    let profile_items = changes_profile["items"].as_array().unwrap();
    assert_eq!(profile_items.len(), 1);
    assert_eq!(profile_items[0]["user_id"], c.to_string());
    assert_eq!(profile_items[0]["member_acl_version"], 7);
    assert_eq!(profile_items[0]["group_nickname"], "rejoined");
    assert_eq!(profile_items[0]["member_ex"], "post-rejoin");
    let (_, cursor_s6, acl_s6) = member_snapshot(&app, &a_token, room_id).await;
    assert_eq!(acl_s6, 7);

    let (status, transferred) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&a_token),
        &[],
        Some(json!({"target_user_id": b, "expected_acl_version": 7})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner transfer: {transferred}");
    let (status, transfer_page_one) =
        member_changes_page(&app, &a_token, room_id, &cursor_s6, 1).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "transfer page one: {transfer_page_one}"
    );
    let page_one_items = transfer_page_one["items"].as_array().unwrap();
    assert_eq!(page_one_items.len(), 1);
    assert_eq!(transfer_page_one["has_more"], true);
    let transfer_cursor = transfer_page_one["next_cursor"].as_str().unwrap();
    assert_eq!(page_one_items[0]["member_acl_version"], 8);
    let (status, transfer_page_two) =
        member_changes_page(&app, &a_token, room_id, transfer_cursor, 1).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "transfer page two: {transfer_page_two}"
    );
    let page_two_items = transfer_page_two["items"].as_array().unwrap();
    assert_eq!(page_two_items.len(), 1);
    assert_eq!(transfer_page_two["has_more"], false);
    assert!(transfer_page_two["next_cursor"].is_null());
    assert_eq!(page_two_items[0]["member_acl_version"], 8);
    let transfer_ids: Vec<SnowflakeId> = page_one_items
        .iter()
        .chain(page_two_items.iter())
        .map(|item| snowflake_id(&item["user_id"]))
        .collect();
    assert!(transfer_ids.contains(&a));
    assert!(transfer_ids.contains(&b));
    let a_transfer = page_one_items
        .iter()
        .chain(page_two_items.iter())
        .find(|item| snowflake_id(&item["user_id"]) == a)
        .unwrap();
    let b_transfer = page_one_items
        .iter()
        .chain(page_two_items.iter())
        .find(|item| snowflake_id(&item["user_id"]) == b)
        .unwrap();
    assert_eq!(a_transfer["role"], "member");
    assert_eq!(b_transfer["role"], "owner");
    let (_, cursor_s7, acl_s7) = member_snapshot(&app, &b_token, room_id).await;
    assert_eq!(acl_s7, 8);

    let (status, changes_from_initial) =
        member_changes_page(&app, &b_token, room_id, &cursor_s0, 100).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "changes from initial cursor: {changes_from_initial}"
    );
    assert_eq!(changes_from_initial["items"].as_array().unwrap().len(), 5);
    let c_rows: Vec<&Value> = changes_from_initial["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| snowflake_id(&item["user_id"]) == c)
        .collect();
    assert_eq!(c_rows.len(), 2);
    let mut c_epochs: Vec<(i64, Option<i64>)> = c_rows
        .iter()
        .map(|item| {
            (
                item["membership_epoch"].as_i64().unwrap(),
                item["member_acl_version"].as_i64(),
            )
        })
        .collect();
    c_epochs.sort();
    assert_eq!(c_epochs, vec![(1, Some(3)), (2, Some(7))]);

    let (status, disbanded) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}?expected_acl_version=8"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "disband: {disbanded}");
    let disband_rows: Vec<(SnowflakeId, i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT user_id, member_acl_version, left_at FROM room_members \
         WHERE room_id = $1 AND member_acl_version = 9 ORDER BY user_id",
    )
    .bind(room_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(disband_rows.len(), 4);
    assert!(disband_rows
        .iter()
        .all(|(_user, version, left_at)| *version == 9 && left_at.is_some()));
    let c_history: Vec<(i64, i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT membership_epoch, member_acl_version, left_at FROM room_members \
         WHERE room_id = $1 AND user_id = $2 ORDER BY membership_epoch",
    )
    .bind(room_id)
    .bind(c)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(c_history.len(), 2);
    assert_eq!(c_history[0].0, 1);
    assert_eq!(c_history[0].1, 3);
    assert!(c_history[0].2.is_some());
    assert_eq!(c_history[1].0, 2);
    assert_eq!(c_history[1].1, 9);
    assert!(c_history[1].2.is_some());
    let (status, changes_after_disband) =
        member_changes_page(&app, &b_token, room_id, &cursor_s7, 100).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "changes after disband: {changes_after_disband}"
    );
    assert_eq!(changes_after_disband["error"]["code"], "not_room_member");
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn member_changes_batch_is_group_scoped_and_all_or_nothing_are_real() {
    let (app, deps) = test_app(5049).await;
    let _pool = db().await;
    let (a, a_token) = identity_user("mba").await;
    let (b, b_token) = identity_user("mbb").await;
    let (c, c_token) = identity_user("mbc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &b_token, &c_token, c).await;
    let (status, g1_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Batch Changes One", "member_ids": [b, c]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "batch group one: {g1_created}");
    let g1 = snowflake_id(&g1_created["id"]);
    let (_, cursor_g1, acl_g1) = member_snapshot(&app, &a_token, g1).await;
    assert_eq!(acl_g1, 1);
    let (status, g2_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Batch Changes Two", "member_ids": [b, c]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "batch group two: {g2_created}");
    let g2 = snowflake_id(&g2_created["id"]);
    let (_, cursor_g2, acl_g2) = member_snapshot(&app, &a_token, g2).await;
    assert_eq!(acl_g2, 1);
    let (status, g3_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&b_token),
        &[],
        Some(json!({"type": "group", "name": "Batch Changes Three", "member_ids": [c]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "batch group three: {g3_created}"
    );
    let g3 = snowflake_id(&g3_created["id"]);
    let (_, cursor_g3, _) = member_snapshot(&app, &b_token, g3).await;

    let (status, transferred) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/owner-transfer"),
        Some(&a_token),
        &[],
        Some(json!({"target_user_id": b, "expected_acl_version": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "batch transfer: {transferred}");
    let muted_until = (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
    let (status, muted) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{g2}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": muted_until, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "batch mute: {muted}");

    let (status, batch) = call(
        &app,
        "POST",
        "/v1/rooms/members/changes",
        Some(&a_token),
        &[],
        Some(json!({
            "groups": [
                {"room_id": g1, "cursor": cursor_g1},
                {"room_id": g2, "cursor": cursor_g2}
            ],
            "limit": 1
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "batch member changes: {batch}");
    let groups = batch["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["room_id"], g1.to_string());
    assert_eq!(groups[1]["room_id"], g2.to_string());
    assert_eq!(groups[0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(groups[0]["has_more"], true);
    let g1_next = groups[0]["next_cursor"].as_str().unwrap();
    assert_eq!(groups[0]["items"][0]["member_acl_version"], 2);
    assert_eq!(groups[1]["items"].as_array().unwrap().len(), 1);
    assert_eq!(groups[1]["has_more"], false);
    assert!(groups[1]["next_cursor"].is_null());
    assert_eq!(groups[1]["items"][0]["user_id"], c.to_string());
    assert_eq!(groups[1]["items"][0]["member_acl_version"], 2);
    let (status, g1_page_two) = call(
        &app,
        "POST",
        "/v1/rooms/members/changes",
        Some(&a_token),
        &[],
        Some(json!({
            "groups": [{"room_id": g1, "cursor": g1_next}],
            "limit": 1
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "batch second page: {g1_page_two}");
    let groups_two = g1_page_two["groups"].as_array().unwrap();
    assert_eq!(groups_two.len(), 1);
    assert_eq!(groups_two[0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(groups_two[0]["has_more"], false);
    let other_owner = snowflake_id(&groups_two[0]["items"][0]["user_id"]);
    assert!(other_owner == a || other_owner == b);
    assert_eq!(groups[0]["items"][0]["member_acl_version"], 2);

    let (status, outsider_batch) = call(
        &app,
        "POST",
        "/v1/rooms/members/changes",
        Some(&a_token),
        &[],
        Some(json!({
            "groups": [
                {"room_id": g1, "cursor": cursor_g1},
                {"room_id": g3, "cursor": cursor_g3}
            ],
            "limit": 10
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "batch outsider group: {outsider_batch}"
    );
    assert_eq!(outsider_batch["error"]["code"], "not_room_member");
    assert!(outsider_batch.get("groups").is_none());
    let (status, wrong_room_cursor) = call(
        &app,
        "POST",
        "/v1/rooms/members/changes",
        Some(&a_token),
        &[],
        Some(json!({
            "groups": [{"room_id": g2, "cursor": cursor_g1}],
            "limit": 10
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "cursor from another room: {wrong_room_cursor}"
    );
    assert_eq!(wrong_room_cursor["error"]["code"], "invalid_cursor");
    let mut too_many_groups = Vec::new();
    for _ in 0..51 {
        too_many_groups.push(json!({"room_id": g1, "cursor": cursor_g1}));
    }
    let (status, oversized_groups) = call(
        &app,
        "POST",
        "/v1/rooms/members/changes",
        Some(&a_token),
        &[],
        Some(json!({"groups": too_many_groups, "limit": 10})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "too many batch groups: {oversized_groups}"
    );
    deps.close().await;
}

#[tokio::test]
async fn member_large_group_pagination_ids_summary_and_removal_are_real() {
    let (app, deps) = test_app(5050).await;
    let pool = db().await;
    let (a, a_token) = identity_user("mla").await;
    let (b, b_token) = identity_user("mlb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Large Member Group", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "large group: {created}");
    let room_id = snowflake_id(&created["id"]);
    let fake_generator = test_generator(5051);
    let mut fake_ids = Vec::with_capacity(498);
    for _ in 0..498 {
        let fake_id = fake_generator.next().expect("fake large member id");
        sqlx::query(
            "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
             VALUES ($1, $2, 1, 'member', 0, 0)",
        )
        .bind(room_id)
        .bind(fake_id)
        .execute(&pool)
        .await
        .unwrap();
        fake_ids.push(fake_id);
    }
    let mut expected_ids = vec![a, b];
    expected_ids.extend(fake_ids.iter().copied());
    expected_ids.sort();

    let (status, first_page) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members?limit=100"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "large member page one: {first_page}"
    );
    let member_cursor = first_page["member_cursor"].as_str().unwrap().to_string();
    assert_eq!(first_page["acl_version"], 1);
    let mut collected = Vec::with_capacity(500);
    let mut page_cursor: Option<String> = None;
    for _ in 0..10 {
        let uri = match &page_cursor {
            Some(cursor) => format!("/v1/rooms/{room_id}/members?limit=100&cursor={cursor}"),
            None => format!("/v1/rooms/{room_id}/members?limit=100"),
        };
        let (status, page) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::OK, "large page: {page}");
        assert_eq!(page["acl_version"], 1);
        assert_eq!(page["member_cursor"], member_cursor);
        for item in page["items"].as_array().unwrap() {
            collected.push(snowflake_id(&item["user_id"]));
        }
        if page["has_more"] == true {
            page_cursor = page["next_cursor"].as_str().map(str::to_string);
        } else {
            break;
        }
    }
    collected.sort();
    assert_eq!(collected.len(), 500);
    assert_eq!(collected, expected_ids);

    let (status, owner_filter) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members?role=owner"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "large role filter: {owner_filter}");
    assert_eq!(owner_filter["items"].as_array().unwrap().len(), 1);
    assert_eq!(owner_filter["items"][0]["user_id"], a.to_string());

    let (status, ids) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/member-ids"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "large member ids: {ids}");
    assert_eq!(ids["acl_version"], 1);
    assert_eq!(ids["member_cursor"], member_cursor);
    let returned_ids: Vec<SnowflakeId> = ids["user_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    assert_eq!(returned_ids, expected_ids);

    let (status, batch) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/batch"),
        Some(&a_token),
        &[],
        Some(json!({"user_ids": expected_ids.clone()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "large member batch: {batch}");
    assert_eq!(batch["items"].as_array().unwrap().len(), 500);

    let (status, summary) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/summary"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "large summary: {summary}");
    assert_eq!(summary["member_count"], 500);
    assert_eq!(summary["owner_user_id"], a.to_string());
    assert_eq!(summary["acl_version"], 1);
    let (status, no_changes) =
        member_changes_page(&app, &a_token, room_id, &member_cursor, 10).await;
    assert_eq!(status, StatusCode::OK, "large no changes: {no_changes}");
    assert!(no_changes["items"].as_array().unwrap().is_empty());
    assert_eq!(no_changes["has_more"], false);

    let (status, removed) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{b}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "remove from large group: {removed}"
    );
    let (status, summary_after) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/summary"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "summary after removal: {summary_after}"
    );
    assert_eq!(summary_after["member_count"], 499);
    assert_eq!(summary_after["owner_user_id"], a.to_string());
    assert_eq!(summary_after["acl_version"], 2);
    let (status, ids_after) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/member-ids"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ids after removal: {ids_after}");
    assert_eq!(ids_after["user_ids"].as_array().unwrap().len(), 499);
    assert!(ids_after["user_ids"]
        .as_array()
        .unwrap()
        .iter()
        .all(|id| snowflake_id(id) != b));
    let (status, removal_change) =
        member_changes_page(&app, &a_token, room_id, &member_cursor, 10).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "change after removal: {removal_change}"
    );
    let removal_items = removal_change["items"].as_array().unwrap();
    assert_eq!(removal_items.len(), 1);
    assert_eq!(removal_items[0]["user_id"], b.to_string());
    assert_eq!(removal_items[0]["member_acl_version"], 2);
    assert!(removal_items[0]["left_at"].is_string());
    deps.close().await;
    pool.close().await;
}

async fn member_snapshot(app: &Router, token: &str, room_id: SnowflakeId) -> (Value, String, i64) {
    let (status, body) = call(
        app,
        "GET",
        &format!("/v1/rooms/{room_id}/members?limit=100"),
        Some(token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "member snapshot: {body}");
    let cursor = body["member_cursor"]
        .as_str()
        .expect("member snapshot cursor")
        .to_string();
    let acl_version = body["acl_version"]
        .as_i64()
        .expect("member snapshot acl version");
    (body, cursor, acl_version)
}

async fn member_changes_page(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    cursor: &str,
    limit: i64,
) -> (StatusCode, Value) {
    call(
        app,
        "GET",
        &format!("/v1/rooms/{room_id}/members/changes?cursor={cursor}&limit={limit}"),
        Some(token),
        &[],
        None,
    )
    .await
}

#[tokio::test]
async fn group_invitation_policy_matrix_and_pending_convergence_are_real() {
    let (app, deps) = test_app(5052).await;
    let pool = db().await;
    let (a, a_token) = identity_user("gpma").await;
    let (b, b_token) = identity_user("gpmb").await;
    let (c, c_token) = identity_user("gpmc").await;
    let (d, d_token) = identity_user("gpmd").await;
    let (e, e_token) = identity_user("gpme").await;
    let (f, f_token) = identity_user("gpmf").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &a_token, &d_token, d).await;
    make_friends(&app, &b_token, &e_token, e).await;
    make_friends(&app, &c_token, &e_token, e).await;
    make_friends(&app, &c_token, &f_token, f).await;
    let (status, g1_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Invite Policy Mode One",
            "member_ids": [b, c],
            "admin_ids": [b],
            "need_verification": 1
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "invite policy group: {g1_created}"
    );
    let g1 = snowflake_id(&g1_created["id"]);
    let base_events = event_counts(&pool, g1).await;
    assert_eq!(base_events, (1, 3, 0));

    // E has a pending self request; an ordinary-member invite returns it unchanged.
    let (status, e_request) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/join-requests"),
        Some(&e_token),
        &[],
        Some(json!({"message": "let me in"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "E self request: {e_request}");
    let e_request_id = snowflake_id(&e_request["request"]["id"]);
    assert_eq!(event_counts(&pool, g1).await, base_events);
    let (status, c_invites_e) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/members"),
        Some(&c_token),
        &[],
        Some(json!({"user_id": e})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "ordinary mode-1 invite E: {c_invites_e}"
    );
    assert_eq!(c_invites_e["id"], e_request_id.to_string());
    assert_eq!(c_invites_e["join_source"], "request");
    assert_eq!(c_invites_e["inviter_user_id"], Value::Null);
    assert_eq!(c_invites_e["status"], "pending");
    let pending_e: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests \
         WHERE room_id = $1 AND user_id = $2 AND status = 'pending'",
    )
    .bind(g1)
    .bind(e)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_e, 1);
    assert_eq!(event_counts(&pool, g1).await, base_events);

    // Admin invite in mode 1 is immediate and cancels the pending request.
    let (status, b_invites_e) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/members"),
        Some(&b_token),
        &[],
        Some(json!({"user_id": e})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "admin mode-1 invite E: {b_invites_e}"
    );
    assert_eq!(b_invites_e["user_id"], e.to_string());
    assert_eq!(b_invites_e["join_source"], "invite");
    assert_eq!(b_invites_e["inviter_user_id"], b.to_string());
    assert_eq!(b_invites_e["operator_user_id"], b.to_string());
    assert_eq!(b_invites_e["member_acl_version"], 2);
    assert_eq!(room_acl(&pool, g1).await, 2);
    let (e_status, e_handled, e_resolved): (String, Option<SnowflakeId>, Option<DateTime<Utc>>) =
        sqlx::query_as(
            "SELECT status, handled_by, resolved_at FROM group_join_requests WHERE id = $1",
        )
        .bind(e_request_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(e_status, "cancelled");
    assert!(e_handled.is_none());
    assert!(e_resolved.is_some());
    assert_eq!(event_counts(&pool, g1).await, (2, 4, 0));

    // Ordinary member in mode 1 creates a real pending invite for a new target.
    let (status, c_invites_f) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/members"),
        Some(&c_token),
        &[],
        Some(json!({"user_id": f})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "ordinary mode-1 invite F: {c_invites_f}"
    );
    assert_eq!(c_invites_f["status"], "pending");
    assert_eq!(c_invites_f["join_source"], "invite");
    assert_eq!(c_invites_f["inviter_user_id"], c.to_string());
    assert_eq!(c_invites_f["message"], "");
    assert_eq!(c_invites_f["ex"], "");
    assert!(c_invites_f["handled_by"].is_null());
    assert!(c_invites_f["resolved_at"].is_null());
    let f_request_id = snowflake_id(&c_invites_f["id"]);
    assert!(!active_member_exists(&pool, g1, f).await);
    assert_eq!(room_acl(&pool, g1).await, 2);
    assert_eq!(event_counts(&pool, g1).await, (2, 4, 0));
    let (status, count_one) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests/count",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count_one["incoming_pending"], 1);

    // Owner accepts the invite-source request; F joins with inviter C and approver A.
    let (status, accepted_f) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{f_request_id}/accept"),
        Some(&a_token),
        &[],
        Some(json!({"handle_message": "ok"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept F invite: {accepted_f}");
    assert_eq!(accepted_f["outcome"], "accepted");
    assert_eq!(accepted_f["request"]["join_source"], "invite");
    assert_eq!(accepted_f["request"]["inviter_user_id"], c.to_string());
    assert_eq!(accepted_f["member"]["user_id"], f.to_string());
    assert_eq!(accepted_f["member"]["member_acl_version"], 3);
    let f_meta: (String, Option<SnowflakeId>, Option<SnowflakeId>, i64) = sqlx::query_as(
        "SELECT join_source, inviter_user_id, operator_user_id, member_acl_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(g1)
    .bind(f)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(f_meta, ("invite".to_string(), Some(c), Some(a), 3));
    assert_eq!(room_acl(&pool, g1).await, 3);
    assert_eq!(event_counts(&pool, g1).await, (3, 5, 0));
    let (status, count_zero) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests/count",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count_zero["incoming_pending"], 0);

    // D has a pending request but C is not D's friend; C cannot use invite to bypass it.
    let (status, d_request) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/join-requests"),
        Some(&d_token),
        &[],
        Some(json!({"message": "D asks"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "D self request: {d_request}");
    let d_request_id = snowflake_id(&d_request["request"]["id"]);
    let (status, c_invites_d) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/members"),
        Some(&c_token),
        &[],
        Some(json!({"user_id": d})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "nonfriend invite D: {c_invites_d}"
    );
    assert_eq!(c_invites_d["error"]["code"], "friendship_required");
    let d_pending: (String, String) =
        sqlx::query_as("SELECT status, join_source FROM group_join_requests WHERE id = $1")
            .bind(d_request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(d_pending, ("pending".to_string(), "request".to_string()));
    assert_eq!(room_acl(&pool, g1).await, 3);
    assert_eq!(event_counts(&pool, g1).await, (3, 5, 0));

    // Owner invite bypasses mode 1 and converges the pending request.
    let (status, a_invites_d) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": d})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "owner mode-1 invite D: {a_invites_d}"
    );
    assert_eq!(a_invites_d["user_id"], d.to_string());
    assert_eq!(a_invites_d["join_source"], "invite");
    assert_eq!(a_invites_d["inviter_user_id"], a.to_string());
    assert_eq!(a_invites_d["operator_user_id"], a.to_string());
    assert_eq!(a_invites_d["member_acl_version"], 4);
    let (d_status, d_handled, d_resolved): (String, Option<SnowflakeId>, Option<DateTime<Utc>>) =
        sqlx::query_as(
            "SELECT status, handled_by, resolved_at FROM group_join_requests WHERE id = $1",
        )
        .bind(d_request_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(d_status, "cancelled");
    assert!(d_handled.is_none());
    assert!(d_resolved.is_some());
    assert_eq!(room_acl(&pool, g1).await, 4);
    assert_eq!(event_counts(&pool, g1).await, (4, 6, 0));
    let pending_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests WHERE room_id = $1 AND status = 'pending'",
    )
    .bind(g1)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_rows, 0);
    let (status, already_member) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g1}/members"),
        Some(&c_token),
        &[],
        Some(json!({"user_id": e})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "invite active member: {already_member}"
    );
    assert_eq!(already_member["error"]["code"], "member_exists");
    assert_eq!(room_acl(&pool, g1).await, 4);
    assert_eq!(event_counts(&pool, g1).await, (4, 6, 0));
    let (status, g1_summary) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{g1}/summary"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "invite policy summary: {g1_summary}"
    );
    assert_eq!(g1_summary["member_count"], 6);
    assert_eq!(g1_summary["need_verification"], 1);
    assert_eq!(g1_summary["acl_version"], 4);

    // Mode 0 ordinary invite is immediate and cancels a pending self request.
    let (status, g0_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Invite Policy Mode Zero",
            "member_ids": [b, c],
            "need_verification": 0
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "mode 0 group: {g0_created}");
    let g0 = snowflake_id(&g0_created["id"]);
    let g0_events = event_counts(&pool, g0).await;
    let (status, f_pending_g0) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g0}/join-requests"),
        Some(&f_token),
        &[],
        Some(json!({"message": "pending in mode zero"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "mode 0 F pending: {f_pending_g0}"
    );
    let g0_request_id = snowflake_id(&f_pending_g0["request"]["id"]);
    let (status, c_invites_f_g0) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g0}/members"),
        Some(&c_token),
        &[],
        Some(json!({"user_id": f})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "mode 0 ordinary invite F: {c_invites_f_g0}"
    );
    assert_eq!(c_invites_f_g0["user_id"], f.to_string());
    assert_eq!(c_invites_f_g0["member_acl_version"], 2);
    let g0_request_status: String =
        sqlx::query_scalar("SELECT status FROM group_join_requests WHERE id = $1")
            .bind(g0_request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(g0_request_status, "cancelled");
    assert_eq!(room_acl(&pool, g0).await, 2);
    assert_eq!(
        event_counts(&pool, g0).await,
        (g0_events.0 + 1, g0_events.1 + 1, g0_events.2)
    );

    // Mode 2 ordinary invite is immediate without a pending request.
    let (status, g2_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Invite Policy Mode Two",
            "member_ids": [b, c],
            "need_verification": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "mode 2 group: {g2_created}");
    let g2 = snowflake_id(&g2_created["id"]);
    let g2_events = event_counts(&pool, g2).await;
    let (status, c_invites_f_g2) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{g2}/members"),
        Some(&c_token),
        &[],
        Some(json!({"user_id": f})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "mode 2 ordinary invite F: {c_invites_f_g2}"
    );
    assert_eq!(c_invites_f_g2["user_id"], f.to_string());
    assert_eq!(c_invites_f_g2["member_acl_version"], 2);
    let g2_pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests WHERE room_id = $1 AND status = 'pending'",
    )
    .bind(g2)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(g2_pending, 0);
    assert_eq!(room_acl(&pool, g2).await, 2);
    assert_eq!(
        event_counts(&pool, g2).await,
        (g2_events.0 + 1, g2_events.1 + 1, g2_events.2)
    );
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_role_kick_leave_transfer_disband_matrix_and_snapshot_are_real() {
    let (app, deps) = test_app(5053).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("glma").await;
    let (b, b_token) = identity_user("glmb").await;
    let (c, c_token) = identity_user("glmc").await;
    let (d, d_token) = identity_user("glmd").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &a_token, &d_token, d).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Lifecycle Matrix",
            "member_ids": [b, c, d],
            "admin_ids": [b]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "lifecycle group: {created}");
    let room_id = snowflake_id(&created["id"]);
    let snap0 = membership_snapshot(&app, &service_token, room_id).await;
    assert_eq!(snap0["acl_version"], 1);
    assert_eq!(snap0["members"].as_array().unwrap().len(), 4);
    let base_events = event_counts(&pool, room_id).await;
    assert_eq!(base_events, (1, 4, 0));
    assert!(snap0["members"]
        .as_array()
        .unwrap()
        .iter()
        .any(|member| member["user_id"] == b.to_string() && member["role"] == "admin"));

    // Admin cannot manage roles, transfer ownership, remove an owner, or remove an admin.
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&b_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "admin promotes: {body}");
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{d}/role"),
        Some(&c_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "member promotes: {body}");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&b_token),
        &[],
        Some(json!({"target_user_id": c, "expected_acl_version": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "admin transfers: {body}");
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{d}?expected_epoch=1"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "member kicks: {body}");
    assert_eq!(room_acl(&pool, room_id).await, 1);

    // Owner can grant and revoke admin.
    let (status, promoted) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner promotes C: {promoted}");
    assert_eq!(promoted["role"], "admin");
    assert_eq!(promoted["member_acl_version"], 2);
    assert_eq!(room_acl(&pool, room_id).await, 2);
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{c}?expected_epoch=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "admin removes admin: {body}");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&b_token),
        &[],
        Some(json!({"role": "member", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "admin demotes admin: {body}");
    let (status, demoted) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "member", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner demotes C: {demoted}");
    assert_eq!(demoted["role"], "member");
    assert_eq!(demoted["member_acl_version"], 3);
    assert_eq!(room_acl(&pool, room_id).await, 3);
    let (status, noop_role) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "member", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "role no-op: {noop_role}");
    assert_eq!(noop_role["member_acl_version"], 3);
    assert_eq!(room_acl(&pool, room_id).await, 3);
    let (status, stale_role) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 99})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "stale role epoch: {stale_role}"
    );
    assert_eq!(stale_role["error"]["code"], "membership_epoch_conflict");
    let (status, owner_role) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{a}/role"),
        Some(&a_token),
        &[],
        Some(json!({"role": "member", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "owner role change: {owner_role}"
    );
    assert_eq!(owner_role["error"]["code"], "forbidden");
    assert_eq!(room_acl(&pool, room_id).await, 3);
    assert_eq!(event_counts(&pool, room_id).await, base_events);

    // Admin cannot remove the owner; admin can remove a plain member; owner can remove an admin.
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{a}?expected_epoch=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "admin removes owner: {body}");
    assert_eq!(room_acl(&pool, room_id).await, 3);
    let (status, kicked_d) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{d}?expected_epoch=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "admin removes D: {kicked_d}"
    );
    assert_eq!(room_acl(&pool, room_id).await, 4);
    assert_eq!(event_counts(&pool, room_id).await, (2, 5, 0));
    let (d_version, d_left): (i64, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT member_acl_version, left_at FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND membership_epoch = 1",
    )
    .bind(room_id)
    .bind(d)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(d_version, 4);
    assert!(d_left.is_some());
    let (status, d_read) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "removed member read: {d_read}"
    );
    assert_eq!(d_read["error"]["code"], "not_room_member");
    let (status, kicked_b) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{b}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "owner removes admin B: {kicked_b}"
    );
    assert_eq!(room_acl(&pool, room_id).await, 5);
    assert_eq!(event_counts(&pool, room_id).await, (3, 6, 0));
    let (status, b_read) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "removed admin read: {b_read}"
    );
    assert_eq!(b_read["error"]["code"], "not_room_member");
    let (status, owner_leave) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{a}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "owner leaves: {owner_leave}");
    assert_eq!(owner_leave["error"]["code"], "owner_cannot_leave");
    assert_eq!(room_acl(&pool, room_id).await, 5);
    assert_eq!(event_counts(&pool, room_id).await, (3, 6, 0));

    // A plain member leaves and rejoins with a new epoch.
    let (status, c_left) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{c}?expected_epoch=1"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "C leaves: {c_left}");
    assert_eq!(room_acl(&pool, room_id).await, 6);
    assert_eq!(event_counts(&pool, room_id).await, (4, 7, 0));
    let (status, c_read_after_leave) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "member after leave read: {c_read_after_leave}"
    );
    let (status, c_rejoined) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": c})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "reinvite C: {c_rejoined}");
    assert_eq!(c_rejoined["membership_epoch"], 2);
    assert_eq!(c_rejoined["join_source"], "invite");
    assert_eq!(c_rejoined["member_acl_version"], 7);
    assert_eq!(room_acl(&pool, room_id).await, 7);
    assert_eq!(event_counts(&pool, room_id).await, (5, 8, 0));

    // Target mute is cleared by owner transfer; the unique owner moves atomically.
    let muted_until = (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
    let (status, muted_c) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": muted_until, "expected_epoch": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mute C before transfer: {muted_c}");
    assert!(muted_c["muted_until"].is_string());
    assert_eq!(room_acl(&pool, room_id).await, 8);
    let (status, stale_transfer) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&a_token),
        &[],
        Some(json!({"target_user_id": c, "expected_acl_version": 7})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "stale transfer: {stale_transfer}"
    );
    assert_eq!(stale_transfer["error"]["code"], "acl_version_conflict");
    let (status, transferred) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&a_token),
        &[],
        Some(json!({"target_user_id": c, "expected_acl_version": 8})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner transfer to C: {transferred}");
    assert_eq!(transferred["acl_version"], 9);
    let owner_rows: Vec<MemberLifecycleRow> = sqlx::query_as(
        "SELECT user_id, role, membership_epoch, muted_until, member_acl_version \
         FROM room_members WHERE room_id = $1 AND left_at IS NULL ORDER BY user_id",
    )
    .bind(room_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(owner_rows.len(), 2);
    assert_member_row(&owner_rows, c, "owner", 2, None, 9);
    assert_member_row(&owner_rows, a, "member", 1, None, 9);
    assert_eq!(event_counts(&pool, room_id).await, (5, 8, 0));
    let owner_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members \
         WHERE room_id = $1 AND left_at IS NULL AND role = 'owner'",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owner_count, 1);
    let snap_before_disband = membership_snapshot(&app, &service_token, room_id).await;
    assert_eq!(snap_before_disband["acl_version"], 9);
    assert_eq!(snap_before_disband["members"].as_array().unwrap().len(), 2);
    assert!(snap_before_disband["members"]
        .as_array()
        .unwrap()
        .iter()
        .any(|member| member["user_id"] == c.to_string() && member["role"] == "owner"));

    let (status, d_request) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&d_token),
        &[],
        Some(json!({"message": "D asks after removal"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "D request before disband: {d_request}"
    );
    let d_request_id = snowflake_id(&d_request["request"]["id"]);
    assert_eq!(event_counts(&pool, room_id).await, (5, 8, 0));
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}?expected_acl_version=9"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "former owner disbands: {body}"
    );
    assert_eq!(room_acl(&pool, room_id).await, 9);
    let (status, disbanded) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}?expected_acl_version=9"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "owner disbands: {disbanded}"
    );
    let (room_status, acl_after, _mute_all, _profile, _last_seq, _last_change, _activity) =
        room_state(&pool, room_id).await;
    assert_eq!(room_status, "disbanded");
    assert_eq!(acl_after, 10);
    assert_eq!(event_counts(&pool, room_id).await, (7, 10, 0));
    let disb_rows: Vec<(String, i64, i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT role, membership_epoch, member_acl_version, left_at FROM room_members \
         WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(room_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(disb_rows.is_empty());
    let closed_rows: Vec<(SnowflakeId, i64, i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT user_id, membership_epoch, member_acl_version, left_at FROM room_members \
         WHERE room_id = $1 AND member_acl_version = 10 ORDER BY user_id",
    )
    .bind(room_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(closed_rows.len(), 2);
    assert!(closed_rows
        .iter()
        .all(|(_user, _epoch, version, left_at)| *version == 10 && left_at.is_some()));
    let (d_status, d_handled, d_resolved): (String, Option<SnowflakeId>, Option<DateTime<Utc>>) =
        sqlx::query_as(
            "SELECT status, handled_by, resolved_at FROM group_join_requests WHERE id = $1",
        )
        .bind(d_request_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(d_status, "cancelled");
    assert!(d_handled.is_none());
    assert!(d_resolved.is_some());
    let (status, snap_after) = call(
        &app,
        "GET",
        &format!("/internal/v1/rooms/{room_id}/membership-snapshot"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "disbanded snapshot: {snap_after}");
    assert_eq!(snap_after["acl_version"], 10);
    assert!(snap_after["members"].as_array().unwrap().is_empty());
    let (status, repeated_disband) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}?expected_acl_version=10"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "repeated disband: {repeated_disband}"
    );
    assert_eq!(repeated_disband["error"]["code"], "not_room_member");
    let (status, a_reads_after) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "read after disband: {a_reads_after}"
    );
    deps.close().await;
    pool.close().await;
}

async fn membership_snapshot(app: &Router, service_token: &str, room_id: SnowflakeId) -> Value {
    let (status, snapshot) = call(
        app,
        "GET",
        &format!("/internal/v1/rooms/{room_id}/membership-snapshot"),
        Some(service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "membership snapshot: {snapshot}");
    snapshot
}

fn assert_member_row(
    rows: &[MemberLifecycleRow],
    user_id: SnowflakeId,
    role: &str,
    epoch: i64,
    muted_until: Option<DateTime<Utc>>,
    member_acl_version: i64,
) {
    let row = rows
        .iter()
        .find(|row| row.0 == user_id)
        .expect("member lifecycle row");
    assert_eq!(row.1, role);
    assert_eq!(row.2, epoch);
    assert_eq!(row.3, muted_until);
    assert_eq!(row.4, member_acl_version);
}

type MemberLifecycleRow = (SnowflakeId, String, i64, Option<DateTime<Utc>>, i64);

#[tokio::test]
async fn group_lifecycle_concurrent_transfer_disband_and_invite_are_real() {
    let (app, deps) = test_app(5054).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("glca").await;
    let (b, b_token) = identity_user("glcb").await;
    let (c, c_token) = identity_user("glcc").await;
    let (d, d_token) = identity_user("glcd").await;
    let _ = d_token;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &b_token, &d_token, d).await;
    make_friends(&app, &c_token, &d_token, d).await;

    // Two concurrent owner transfers with the same expected ACL: exactly one wins.
    let (status, g1_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Concurrent Transfer", "member_ids": [b, c]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "concurrent transfer group: {g1_created}"
    );
    let g1 = snowflake_id(&g1_created["id"]);
    let g1_transfer_uri = format!("/v1/rooms/{g1}/owner-transfer");
    let (to_b, to_c) = tokio::join!(
        call(
            &app,
            "POST",
            &g1_transfer_uri,
            Some(&a_token),
            &[],
            Some(json!({"target_user_id": b, "expected_acl_version": 1}))
        ),
        call(
            &app,
            "POST",
            &g1_transfer_uri,
            Some(&a_token),
            &[],
            Some(json!({"target_user_id": c, "expected_acl_version": 1}))
        )
    );
    let mut transfer_statuses = vec![to_b.0, to_c.0];
    transfer_statuses.sort_by_key(|status| status.as_u16());
    assert_eq!(
        transfer_statuses,
        vec![StatusCode::OK, StatusCode::FORBIDDEN],
        "concurrent transfer outcomes: {:?} / {:?}",
        to_b.1,
        to_c.1
    );
    let transfer_loser = if to_b.0 == StatusCode::FORBIDDEN {
        &to_b.1
    } else {
        &to_c.1
    };
    assert_eq!(transfer_loser["error"]["code"], "forbidden");
    let winners: Vec<(i64, Option<SnowflakeId>)> = sqlx::query_as(
        "SELECT count(*), min(user_id) FROM room_members \
         WHERE room_id = $1 AND role = 'owner' AND left_at IS NULL",
    )
    .bind(g1)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(winners.len(), 1);
    assert_eq!(winners[0].0, 1);
    let new_owner = winners[0].1.expect("one new owner");
    assert!(new_owner == b || new_owner == c);
    let a_role_after_transfer: String = sqlx::query_scalar(
        "SELECT role FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(g1)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(a_role_after_transfer, "member");
    assert_eq!(room_acl(&pool, g1).await, 2);
    let g1_snapshot = membership_snapshot(&app, &service_token, g1).await;
    assert_eq!(g1_snapshot["acl_version"], 2);
    assert_eq!(g1_snapshot["members"].as_array().unwrap().len(), 3);

    // Two ordinary-member invites in mode 1 converge on one pending request.
    let (status, g2_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Concurrent Invite",
            "member_ids": [b, c],
            "need_verification": 1
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "concurrent invite group: {g2_created}"
    );
    let g2 = snowflake_id(&g2_created["id"]);
    let g2_events = event_counts(&pool, g2).await;
    let g2_invite_uri = format!("/v1/rooms/{g2}/members");
    let (invite_b, invite_c) = tokio::join!(
        call(
            &app,
            "POST",
            &g2_invite_uri,
            Some(&b_token),
            &[],
            Some(json!({"user_id": d}))
        ),
        call(
            &app,
            "POST",
            &g2_invite_uri,
            Some(&c_token),
            &[],
            Some(json!({"user_id": d}))
        )
    );
    assert_eq!(
        invite_b.0,
        StatusCode::ACCEPTED,
        "B invite race: {}",
        invite_b.1
    );
    assert_eq!(
        invite_c.0,
        StatusCode::ACCEPTED,
        "C invite race: {}",
        invite_c.1
    );
    let raced_request_id = snowflake_id(&invite_b.1["id"]);
    assert_eq!(snowflake_id(&invite_c.1["id"]), raced_request_id);
    assert_eq!(invite_b.1["status"], "pending");
    assert_eq!(invite_c.1["status"], "pending");
    let pending_invites: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests \
         WHERE room_id = $1 AND user_id = $2 AND status = 'pending'",
    )
    .bind(g2)
    .bind(d)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_invites, 1);
    let raced_inviter: Option<SnowflakeId> =
        sqlx::query_scalar("SELECT inviter_user_id FROM group_join_requests WHERE id = $1")
            .bind(raced_request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(raced_inviter == Some(b) || raced_inviter == Some(c));
    assert!(!active_member_exists(&pool, g2, d).await);
    assert_eq!(room_acl(&pool, g2).await, 1);
    assert_eq!(event_counts(&pool, g2).await, g2_events);
    let (status, accepted_d) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{raced_request_id}/accept"),
        Some(&a_token),
        &[],
        Some(json!({"handle_message": "race accepted"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept raced invite: {accepted_d}");
    assert_eq!(accepted_d["outcome"], "accepted");
    assert!(active_member_exists(&pool, g2, d).await);
    assert_eq!(room_acl(&pool, g2).await, 2);

    // Disband racing owner transfer: exactly one terminal action succeeds.
    let (status, g3_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Concurrent Disband", "member_ids": [b, c]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "concurrent disband group: {g3_created}"
    );
    let g3 = snowflake_id(&g3_created["id"]);
    let g3_transfer_uri = format!("/v1/rooms/{g3}/owner-transfer");
    let g3_disband_uri = format!("/v1/rooms/{g3}?expected_acl_version=1");
    let (transfer_during_disband, disband) = tokio::join!(
        call(
            &app,
            "POST",
            &g3_transfer_uri,
            Some(&a_token),
            &[],
            Some(json!({"target_user_id": b, "expected_acl_version": 1}))
        ),
        call(&app, "DELETE", &g3_disband_uri, Some(&a_token), &[], None)
    );
    let transfer_succeeded = transfer_during_disband.0 == StatusCode::OK;
    let disband_succeeded = disband.0 == StatusCode::NO_CONTENT;
    assert!(
        transfer_succeeded ^ disband_succeeded,
        "exactly one of transfer/disband succeeds: {:?} / {:?}",
        transfer_during_disband.1,
        disband.1
    );
    let loser = if transfer_succeeded {
        &disband.1
    } else {
        &transfer_during_disband.1
    };
    assert_eq!(
        loser["error"]["code"],
        if transfer_succeeded {
            "forbidden"
        } else {
            "not_room_member"
        }
    );
    let (g3_status, g3_acl, _mute_all, _profile, _last_seq, _last_change, _activity) =
        room_state(&pool, g3).await;
    assert_eq!(g3_acl, 2);
    let g3_snapshot = membership_snapshot(&app, &service_token, g3).await;
    assert_eq!(g3_snapshot["acl_version"], 2);
    if transfer_succeeded {
        assert_eq!(g3_status, "active");
        assert_eq!(g3_snapshot["members"].as_array().unwrap().len(), 3);
        assert!(g3_snapshot["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|member| member["user_id"] == b.to_string() && member["role"] == "owner"));
    } else {
        assert_eq!(g3_status, "disbanded");
        assert!(g3_snapshot["members"].as_array().unwrap().is_empty());
    }
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_personal_and_all_member_mute_policy_enforcement_are_real() {
    let (app, deps) = test_app(5055).await;
    let pool = db().await;
    let (a, a_token) = identity_user("gmta").await;
    let (b, b_token) = identity_user("gmtb").await;
    let (c, c_token) = identity_user("gmtc").await;
    let (d, d_token) = identity_user("gmtd").await;
    let _ = d_token;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &a_token, &d_token, d).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Mute Policy Group",
            "member_ids": [b, c, d],
            "admin_ids": [b, d]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "mute policy group: {created}");
    let room_id = snowflake_id(&created["id"]);
    let base_events = event_counts(&pool, room_id).await;
    assert_eq!(base_events, (1, 4, 0));

    let mute_time = (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{d}"),
        Some(&c_token),
        &[],
        Some(json!({"muted_until": mute_time, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "member mutes admin: {body}");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{d}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": mute_time, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "admin mutes admin: {body}");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{a}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": mute_time, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "admin mutes owner: {body}");
    assert_eq!(body["error"]["code"], "owner_cannot_be_muted");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{a}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": mute_time, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "owner mutes self: {body}");
    assert_eq!(body["error"]["code"], "owner_cannot_be_muted");
    assert_eq!(room_acl(&pool, room_id).await, 1);

    // Owner may mute an admin; individual mute also blocks that admin's sending.
    let (status, muted_b) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": mute_time, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner mutes admin: {muted_b}");
    assert!(muted_b["muted_until"].is_string());
    assert_eq!(muted_b["role"], "admin");
    assert_eq!(muted_b["member_acl_version"], 2);
    assert_eq!(room_acl(&pool, room_id).await, 2);
    let (status, b_blocked) = send_message(&app, &b_token, room_id, "muted-b", "blocked").await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "muted admin send: {b_blocked}"
    );
    assert_eq!(b_blocked["error"]["code"], "muted");
    assert_eq!(event_counts(&pool, room_id).await, base_events);
    let state_after_blocked = room_state(&pool, room_id).await;
    assert_eq!(state_after_blocked.4, 0);
    let blocked_b_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE client_msg_id = 'muted-b'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(blocked_b_count, 0);
    let (status, unmuted_b) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner unmutes admin: {unmuted_b}");
    assert!(unmuted_b["muted_until"].is_null());
    assert_eq!(unmuted_b["member_acl_version"], 3);
    assert_eq!(room_acl(&pool, room_id).await, 3);

    // Admin may mute a plain member; no-op/versioned failures do not mutate or bump ACL.
    let (status, muted_c) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": mute_time, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "admin mutes member: {muted_c}");
    assert_eq!(muted_c["member_acl_version"], 4);
    let c_mute_value = muted_c["muted_until"].as_str().unwrap().to_string();
    assert_eq!(room_acl(&pool, room_id).await, 4);
    let (status, noop_mute) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": c_mute_value, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mute no-op: {noop_mute}");
    assert_eq!(noop_mute["member_acl_version"], 4);
    assert_eq!(room_acl(&pool, room_id).await, 4);
    let (status, stale_mute) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": mute_time, "expected_epoch": 99})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "stale mute: {stale_mute}");
    assert_eq!(stale_mute["error"]["code"], "membership_epoch_conflict");
    assert_eq!(room_acl(&pool, room_id).await, 4);
    let (status, c_blocked) = send_message(&app, &c_token, room_id, "muted-c", "blocked").await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "muted member send: {c_blocked}"
    );
    assert_eq!(c_blocked["error"]["code"], "muted");
    assert_eq!(event_counts(&pool, room_id).await, base_events);
    let (status, unmuted_c) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&b_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "admin unmutes member: {unmuted_c}");
    assert_eq!(unmuted_c["member_acl_version"], 5);
    assert_eq!(room_acl(&pool, room_id).await, 5);
    let (status, allowed_c) = send_message(&app, &c_token, room_id, "allowed-c", "hello").await;
    assert_eq!(status, StatusCode::OK, "unmuted member send: {allowed_c}");
    assert_eq!(allowed_c["client_msg_id"], "allowed-c");
    assert!(allowed_c["message_id"].is_string());

    // Short mute expires: the same member can send without an explicit unmute.
    let short_mute = (Utc::now() + chrono::Duration::seconds(2)).to_rfc3339();
    let (status, short_muted) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": short_mute, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "short mute: {short_muted}");
    assert_eq!(room_acl(&pool, room_id).await, 6);
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let (status, expired_send) = send_message(&app, &c_token, room_id, "expired-c", "hello").await;
    assert_eq!(status, StatusCode::OK, "expired mute send: {expired_send}");
    let (status, cleared_expired) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": null, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "clear expired mute: {cleared_expired}"
    );
    assert!(cleared_expired["muted_until"].is_null());
    assert_eq!(cleared_expired["member_acl_version"], 7);
    assert_eq!(room_acl(&pool, room_id).await, 7);

    // Mute-all is owner-only; owner/admin are exempt, ordinary member sends are rejected.
    let (status, g2_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Mute All Group",
            "member_ids": [b, c],
            "admin_ids": [b]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "mute-all group: {g2_created}");
    let g2 = snowflake_id(&g2_created["id"]);
    let g2_base_events = event_counts(&pool, g2).await;
    assert_eq!(g2_base_events, (1, 3, 0));
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{g2}/mute-all"),
        Some(&b_token),
        &[],
        Some(json!({"mute_all": true, "expected_acl_version": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "admin mute-all: {body}");
    let (status, mute_all_on) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{g2}/mute-all"),
        Some(&a_token),
        &[],
        Some(json!({"mute_all": true, "expected_acl_version": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner mute-all on: {mute_all_on}");
    assert_eq!(mute_all_on["mute_all"], true);
    assert_eq!(mute_all_on["acl_version"], 2);
    assert_eq!(event_counts(&pool, g2).await, g2_base_events);
    let (status, blocked_all) = send_message(&app, &c_token, g2, "mute-all-c", "blocked").await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "mute-all member send: {blocked_all}"
    );
    assert_eq!(blocked_all["error"]["code"], "mute_all_active");
    let blocked_all_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE client_msg_id = 'mute-all-c'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(blocked_all_count, 0);
    assert_eq!(event_counts(&pool, g2).await, g2_base_events);
    let (status, owner_send) = send_message(&app, &a_token, g2, "mute-all-a", "owner").await;
    assert_eq!(status, StatusCode::OK, "owner exempt send: {owner_send}");
    let (status, admin_send) = send_message(&app, &b_token, g2, "mute-all-b", "admin").await;
    assert_eq!(status, StatusCode::OK, "admin exempt send: {admin_send}");
    let (status, mute_all_off) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{g2}/mute-all"),
        Some(&a_token),
        &[],
        Some(json!({"mute_all": false, "expected_acl_version": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner mute-all off: {mute_all_off}");
    assert_eq!(mute_all_off["mute_all"], false);
    assert_eq!(mute_all_off["acl_version"], 3);
    let (status, allowed_after_all) =
        send_message(&app, &c_token, g2, "mute-all-free", "free").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "member send after mute-all off: {allowed_after_all}"
    );
    let (status, noop_all) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{g2}/mute-all"),
        Some(&a_token),
        &[],
        Some(json!({"mute_all": false, "expected_acl_version": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mute-all no-op: {noop_all}");
    assert_eq!(noop_all["acl_version"], 3);
    let (status, stale_all) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{g2}/mute-all"),
        Some(&a_token),
        &[],
        Some(json!({"mute_all": true, "expected_acl_version": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "stale mute-all: {stale_all}");
    assert_eq!(stale_all["error"]["code"], "acl_version_conflict");
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_policy_updates_and_member_friend_requests_are_real() {
    let (app, deps) = test_app(5056).await;
    let pool = db().await;
    let (a, a_token) = identity_user("gpfa").await;
    let (b, b_token) = identity_user("gpfb").await;
    let (c, c_token) = identity_user("gpfc").await;
    let (d, d_token) = identity_user("gpfd").await;
    let (f, f_token) = identity_user("gpff").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &a_token, &d_token, d).await;
    let (status, created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({
            "type": "group",
            "name": "Friend Policy Group",
            "member_ids": [b, c, d],
            "admin_ids": [b],
            "apply_member_friend": 1
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "friend policy group: {created}"
    );
    let room_id = snowflake_id(&created["id"]);
    let base_events = event_counts(&pool, room_id).await;
    assert_eq!(base_events, (1, 4, 0));
    assert_eq!(room_acl(&pool, room_id).await, 1);

    // Ordinary member is blocked by policy=1, including before any target relationship check.
    let (status, c_blocked) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "not allowed yet"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "ordinary member friend request under policy: {c_blocked}"
    );
    assert_eq!(c_blocked["error"]["code"], "group_member_friend_disabled");
    let no_request: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests \
         WHERE LEAST(requester_id, target_id) = $1 AND GREATEST(requester_id, target_id) = $2",
    )
    .bind(c.min(d))
    .bind(c.max(d))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(no_request, 0);

    // Admin and owner bypass policy=1; already-friends still reports its own stable outcome.
    let (status, owner_friend) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&a_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "owner bypass policy: {owner_friend}"
    );
    assert_eq!(owner_friend["outcome"], "already_friends");
    let (status, admin_request) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&b_token),
        &[],
        Some(json!({"message": "admin request"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "admin bypass policy: {admin_request}"
    );
    assert_eq!(admin_request["outcome"], "pending");
    assert_eq!(admin_request["request"]["requester_id"], b.to_string());
    assert_eq!(admin_request["request"]["target_id"], d.to_string());
    assert_eq!(admin_request["request"]["message"], "admin request");
    let admin_request_id = snowflake_id(&admin_request["request"]["id"]);
    let (status, admin_repeat) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&b_token),
        &[],
        Some(json!({"message": "changed message must not overwrite"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "admin request repeat: {admin_repeat}"
    );
    assert_eq!(admin_repeat["outcome"], "pending");
    assert_eq!(admin_repeat["request"]["id"], admin_request_id.to_string());
    assert_eq!(admin_repeat["request"]["message"], "admin request");
    let pair_pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests \
         WHERE status = 'pending' \
           AND LEAST(requester_id, target_id) = $1 \
           AND GREATEST(requester_id, target_id) = $2",
    )
    .bind(b.min(d))
    .bind(b.max(d))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pair_pending, 1);
    assert_eq!(room_acl(&pool, room_id).await, 1);
    assert_eq!(event_counts(&pool, room_id).await, base_events);

    // General friend-request endpoint is unaffected by the group policy and accepts the reverse request.
    let (status, reverse) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&d_token),
        &[],
        Some(json!({"target_id": b, "message": "general path"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "general friend request: {reverse}");
    assert_eq!(reverse["outcome"], "accepted");
    assert_eq!(reverse["request"]["status"], "accepted");
    assert_eq!(reverse["request"]["id"], admin_request_id.to_string());
    let (status, admin_after_friend) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&b_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "admin group request after friendship: {admin_after_friend}"
    );
    assert_eq!(admin_after_friend["outcome"], "already_friends");
    assert_eq!(event_counts(&pool, room_id).await, base_events);

    // Ordinary member cannot update group policy.
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&c_token),
        &[],
        Some(json!({"expected_profile_version": 1, "apply_member_friend": 0})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "member changes policy: {body}"
    );
    let (status, group_after_denied) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(group_after_denied["profile_version"], 1);
    assert_eq!(group_after_denied["apply_member_friend"], 1);

    // Owner updates policy and announcement atomically; ACL/group membership do not change.
    let (status, policy_updated) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({
            "expected_profile_version": 1,
            "apply_member_friend": 0,
            "announcement": "Members may add friends"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "policy update: {policy_updated}");
    assert_eq!(policy_updated["profile_version"], 2);
    assert_eq!(policy_updated["apply_member_friend"], 0);
    assert_eq!(policy_updated["announcement"], "Members may add friends");
    assert_eq!(policy_updated["announcement_updated_by"], a.to_string());
    assert!(policy_updated["announcement_updated_at"].is_string());
    assert_eq!(policy_updated["acl_version"], 1);
    assert_eq!(event_counts(&pool, room_id).await, base_events);

    // A block closes the group friend-request path with the relationship privacy error.
    let (status, blocked) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{c}"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "D blocks C: {blocked}");
    let (status, blocked_request) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "blocked"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "blocked group friend request: {blocked_request}"
    );
    assert_eq!(
        blocked_request["error"]["code"],
        "friend_request_unavailable"
    );
    let (status, unblocked) = call(
        &app,
        "DELETE",
        &format!("/v1/contacts/blocks/{c}"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "D unblocks C: {unblocked}");

    // After policy=0, ordinary member uses the group endpoint; duplicate is idempotent.
    let (status, c_request) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "group hello"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "ordinary member request after policy: {c_request}"
    );
    assert_eq!(c_request["outcome"], "pending");
    assert_eq!(c_request["request"]["requester_id"], c.to_string());
    assert_eq!(c_request["request"]["target_id"], d.to_string());
    assert_eq!(c_request["request"]["message"], "group hello");
    let c_request_id = snowflake_id(&c_request["request"]["id"]);
    let (status, c_repeat) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "must not overwrite"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "repeat C request: {c_repeat}");
    assert_eq!(c_repeat["outcome"], "pending");
    assert_eq!(c_repeat["request"]["id"], c_request_id.to_string());
    assert_eq!(c_repeat["request"]["message"], "group hello");
    let pending_pair: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests \
         WHERE status = 'pending' \
           AND LEAST(requester_id, target_id) = $1 \
           AND GREATEST(requester_id, target_id) = $2",
    )
    .bind(c.min(d))
    .bind(c.max(d))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_pair, 1);
    // The reverse group request accepts the existing pending request and creates friendship.
    let (status, reverse_group) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{c}/friend-requests"),
        Some(&d_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "reverse group friend request: {reverse_group}"
    );
    assert_eq!(reverse_group["outcome"], "accepted");
    assert_eq!(reverse_group["request"]["id"], c_request_id.to_string());
    let (status, c_after_friend) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&c_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "C after friendship: {c_after_friend}"
    );
    assert_eq!(c_after_friend["outcome"], "already_friends");

    // Self, overlong message, non-member caller/target, and direct room boundaries.
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{c}/friend-requests"),
        Some(&c_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "self group friend request: {body}"
    );
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "x".repeat(201)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "overlong message: {body}");
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{d}/friend-requests"),
        Some(&f_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "non-member caller: {body}");
    assert_eq!(body["error"]["code"], "not_room_member");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members/{f}/friend-requests"),
        Some(&a_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "non-member target: {body}");
    assert_eq!(body["error"]["code"], "member_not_found");
    let (status, direct_created) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct room: {direct_created}");
    let direct_id = snowflake_id(&direct_created["id"]);
    let (status, direct_friend) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{direct_id}/members/{b}/friend-requests"),
        Some(&a_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "direct friend request: {direct_friend}"
    );
    assert_eq!(direct_friend["error"]["code"], "not_group_room");

    // Only the owner profile patch changed profile_version; group membership/ACL/events stayed stable.
    let (status, summary) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/summary"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "friend policy summary: {summary}");
    assert_eq!(summary["member_count"], 4);
    assert_eq!(summary["owner_user_id"], a.to_string());
    assert_eq!(summary["apply_member_friend"], 0);
    assert_eq!(summary["announcement"], "Members may add friends");
    assert_eq!(summary["profile_version"], 2);
    assert_eq!(summary["acl_version"], 1);
    assert_eq!(event_counts(&pool, room_id).await, base_events);
    deps.close().await;
    pool.close().await;
}

#[tokio::test]
async fn group_blacklist_friend_gate_privacy_and_permission_negatives_are_real() {
    let (app, deps) = test_app(5100).await;
    let pool = db().await;
    let (a, a_token) = identity_user("gnega").await;
    let (b, b_token) = identity_user("gnegb").await;
    let (c, _c_token) = identity_user("gnegc").await;
    let (d, d_token) = identity_user("gnegd").await;
    let (e, e_token) = identity_user("gnege").await;
    let (f, f_token) = identity_user("gnegf").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &_c_token, c).await;
    make_friends(&app, &a_token, &e_token, e).await;
    make_friends(&app, &a_token, &f_token, f).await;

    let group = create_group(&app, &a_token, &unique("gneg-"), &[b, c, e]).await;
    let room_id = snowflake_id(&group["id"]);
    let state_before_block = room_state(&pool, room_id).await;
    let events_before_block = event_counts(&pool, room_id).await;
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{a}"),
        Some(&e_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "E blocks A");
    assert!(
        active_member_exists(&pool, room_id, e).await,
        "blocking must not delete an existing group membership"
    );
    assert_eq!(
        room_state(&pool, room_id).await,
        state_before_block,
        "blocking must not mutate group state"
    );
    assert_eq!(
        event_counts(&pool, room_id).await,
        events_before_block,
        "blocking must not emit group events"
    );
    let (status, blocked_member_send) = send_message(
        &app,
        &e_token,
        room_id,
        "gneg-e-send",
        "still visible to group",
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a blocked user who remains an active group member may still write: {blocked_member_send}"
    );
    assert!(blocked_member_send["message_id"].is_string());

    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{a}"),
        Some(&f_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "F blocks A");

    let excluded = vec![d, f];
    let rooms_before: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms WHERE created_by = $1")
        .bind(a)
        .fetch_one(&pool)
        .await
        .unwrap();
    let controls_before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events WHERE user_id = ANY($1::bigint[])",
    )
    .bind(&excluded)
    .fetch_one(&pool)
    .await
    .unwrap();
    let state_before_gate = room_state(&pool, room_id).await;
    let events_before_gate = event_counts(&pool, room_id).await;

    for (label, target) in [("nonfriend", d), ("blocked", f)] {
        let (status, body) = call(
            &app,
            "POST",
            "/v1/rooms",
            Some(&a_token),
            &[],
            Some(json!({
                "type": "group",
                "name": unique("gneg-denied-"),
                "member_ids": [target],
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "group creation with {label}: {body}"
        );
        assert_eq!(body["error"]["code"], "friendship_required");
    }
    for target in [d, f] {
        let (status, body) = call(
            &app,
            "POST",
            &format!("/v1/rooms/{room_id}/members"),
            Some(&a_token),
            &[],
            Some(json!({"user_id": target.to_string()})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "blocked/non-friend invite must fail: {body}"
        );
        assert_eq!(body["error"]["code"], "friendship_required");
    }
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&b_token),
        &[],
        Some(json!({"user_id": d.to_string()})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "ordinary member invite: {body}"
    );
    assert_eq!(body["error"]["code"], "friendship_required");

    let rooms_after: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms WHERE created_by = $1")
        .bind(a)
        .fetch_one(&pool)
        .await
        .unwrap();
    let controls_after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events WHERE user_id = ANY($1::bigint[])",
    )
    .bind(&excluded)
    .fetch_one(&pool)
    .await
    .unwrap();
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests \
         WHERE room_id = $1 AND user_id = ANY($2::bigint[]) AND status = 'pending'",
    )
    .bind(room_id)
    .bind(&excluded)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        rooms_before, rooms_after,
        "failed group creation wrote a room"
    );
    assert_eq!(
        controls_before, controls_after,
        "failed gate wrote control events"
    );
    assert_eq!(pending, 0, "failed invite created a pending request");
    assert!(!active_member_exists(&pool, room_id, d).await);
    assert!(!active_member_exists(&pool, room_id, f).await);
    assert_eq!(room_state(&pool, room_id).await, state_before_gate);
    assert_eq!(event_counts(&pool, room_id).await, events_before_gate);

    let (status, policy) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({
            "expected_profile_version": 1,
            "look_member_info": 1,
            "need_verification": 1,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "privacy policy update: {policy}");
    assert_eq!(policy["profile_version"], 2);
    assert_eq!(policy["acl_version"], 1);
    assert_eq!(
        event_counts(&pool, room_id).await,
        events_before_gate,
        "policy update must not emit group events"
    );

    for path in [
        format!("/v1/rooms/{room_id}"),
        format!("/v1/rooms/{room_id}/summary"),
        format!("/v1/rooms/{room_id}/members"),
        format!("/v1/rooms/{room_id}/member-ids"),
    ] {
        let (status, body) = call(&app, "GET", &path, Some(&d_token), &[], None).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "non-member read {path}: {body}"
        );
        assert_eq!(body["error"]["code"], "not_room_member");
    }
    for path in [
        format!("/v1/rooms/{room_id}/members"),
        format!("/v1/rooms/{room_id}/members/{c}"),
        format!("/v1/rooms/{room_id}/members/{a}"),
    ] {
        let (status, body) = call(&app, "GET", &path, Some(&b_token), &[], None).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "visibility policy read {path}: {body}"
        );
        assert_eq!(body["error"]["code"], "group_member_visibility_forbidden");
    }
    let (status, self_member) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "own member read: {self_member}");
    let (status, owner_members) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/members"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner member read: {owner_members}");

    let (status, applied) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&d_token),
        &[],
        Some(json!({"message": "let me in"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "D join request: {applied}");
    let request_id = snowflake_id(&applied["request"]["id"]);

    let (status, member_room_requests) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "ordinary member room request list: {member_room_requests}"
    );
    assert_eq!(member_room_requests["error"]["code"], "forbidden");
    let (status, member_global_incoming) = call(
        &app,
        "GET",
        "/v1/rooms/join-requests?direction=incoming",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        member_global_incoming["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| snowflake_id(&item["id"]) != request_id),
        "ordinary member must not see another user's incoming request"
    );
    let (status, member_request_denied) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/join-requests/{d}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(member_request_denied["error"]["code"], "forbidden");

    let state_before_denials = room_state(&pool, room_id).await;
    let events_before_denials = event_counts(&pool, room_id).await;
    let active_members_before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let acl = room_acl(&pool, room_id).await;
    let (status, denied_patch) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&b_token),
        &[],
        Some(json!({"expected_profile_version": 2, "name": "member-hacked"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(denied_patch["error"]["code"], "forbidden");
    let (status, denied_role) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}/role"),
        Some(&b_token),
        &[],
        Some(json!({"role": "admin", "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(denied_role["error"]["code"], "forbidden");
    let (status, denied_mute) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{c}"),
        Some(&b_token),
        &[],
        Some(json!({
            "muted_until": (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
            "expected_epoch": 1,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(denied_mute["error"]["code"], "forbidden");
    let (status, denied_remove) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}/members/{c}?expected_epoch=1"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(denied_remove["error"]["code"], "forbidden");
    let (status, denied_transfer) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/owner-transfer"),
        Some(&b_token),
        &[],
        Some(json!({"target_user_id": c, "expected_acl_version": acl})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(denied_transfer["error"]["code"], "forbidden");
    let (status, denied_disband) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room_id}?expected_acl_version={acl}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(denied_disband["error"]["code"], "forbidden");
    let (status, denied_accept) = call(
        &app,
        "POST",
        &format!("/v1/rooms/join-requests/{request_id}/accept"),
        Some(&b_token),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(denied_accept["error"]["code"], "forbidden");
    let active_members_after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(room_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let request_status: String =
        sqlx::query_scalar("SELECT status FROM group_join_requests WHERE id = $1")
            .bind(request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        active_members_after, active_members_before,
        "denied group mutations changed active membership"
    );
    assert_eq!(request_status, "pending");
    assert_eq!(room_state(&pool, room_id).await, state_before_denials);
    assert_eq!(event_counts(&pool, room_id).await, events_before_denials);
    assert!(active_member_exists(&pool, room_id, b).await);
    assert!(active_member_exists(&pool, room_id, c).await);

    let state_before_nonmember_send = room_state(&pool, room_id).await;
    let events_before_nonmember_send = event_counts(&pool, room_id).await;
    let (status, nonmember_send) =
        send_message(&app, &d_token, room_id, "gneg-d-send", "not a member").await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "non-member send: {nonmember_send}"
    );
    assert_eq!(nonmember_send["error"]["code"], "not_room_member");
    assert_eq!(
        room_state(&pool, room_id).await,
        state_before_nonmember_send,
        "denied group send mutated room state"
    );
    assert_eq!(
        event_counts(&pool, room_id).await,
        events_before_nonmember_send,
        "denied group send emitted group events"
    );

    let (status, summary_before_race) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/summary"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "summary before race: {summary_before_race}"
    );
    let profile_version_before_race = summary_before_race["profile_version"]
        .as_i64()
        .expect("profile version before race");
    let race_uri = format!("/v1/rooms/{room_id}");
    let (first_patch, second_patch) = tokio::join!(
        call(
            &app,
            "PATCH",
            &race_uri,
            Some(&a_token),
            &[],
            Some(json!({
                "expected_profile_version": profile_version_before_race,
                "name": "race-owner-one",
            })),
        ),
        call(
            &app,
            "PATCH",
            &race_uri,
            Some(&a_token),
            &[],
            Some(json!({
                "expected_profile_version": profile_version_before_race,
                "name": "race-owner-two",
            })),
        ),
    );
    let patch_results = [first_patch, second_patch];
    let successful = patch_results
        .iter()
        .filter(|(status, _)| *status == StatusCode::OK)
        .count();
    assert_eq!(
        successful, 1,
        "exactly one concurrent profile update succeeds"
    );
    let winning_name = patch_results
        .iter()
        .find(|(status, _)| *status == StatusCode::OK)
        .map(|(_, body)| body["name"].as_str().expect("winning name").to_string())
        .expect("one concurrent profile update wins");
    let loser = patch_results
        .iter()
        .find(|(status, _)| *status != StatusCode::OK)
        .expect("one concurrent profile update loses");
    assert_eq!(loser.0, StatusCode::CONFLICT);
    assert_eq!(loser.1["error"]["code"], "profile_version_conflict");
    let (status, final_room) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "final room: {final_room}");
    assert_eq!(
        final_room["profile_version"],
        profile_version_before_race + 1
    );
    assert_eq!(final_room["name"], winning_name);
    assert_eq!(final_room["acl_version"], 1);
    assert_eq!(
        event_counts(&pool, room_id).await,
        events_before_nonmember_send,
        "concurrent profile update race must not emit group events"
    );

    let _ = f_token;
    deps.close().await;
    pool.close().await;
}
