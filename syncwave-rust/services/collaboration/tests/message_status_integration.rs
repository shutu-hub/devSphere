//! Real read-side coverage for task 8.4: send status and server time.
//!
//! The test binds the real Collaboration router to real PostgreSQL, Redis and
//! Identity. It seeds the four send-status facts through the same production
//! stores the pipeline uses (PostgreSQL message row, Redis accepted idempotency
//! record, and worker terminal-failure marker) and verifies the HTTP contract.
//! The real worker transition is covered by the ignored send-status pipeline
//! E2E test.

use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{sync::Arc, time::Duration as StdDuration};
use syncwave_collaboration::{
    build_router_with_generator,
    message_config::MessageStoreConfig,
    message_status,
    message_store::{
        AcceptedMarker, IdempotencyRecord, IdempotencyState, MessageFailureContext, MessageStore,
    },
};
use syncwave_platform::{
    health::Dependencies,
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";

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

fn snowflake_id(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake id")
}

async fn register_account(prefix: &str, device_name: &str) -> (SnowflakeId, String) {
    let base = env("SYNCWAVE_IDENTITY_INTERNAL_URL")
        .trim_end_matches('/')
        .to_string();
    let client = reqwest::Client::new();
    let username = unique(prefix);
    let register = client
        .post(format!("{base}/v1/auth/register"))
        .json(&json!({"username": username, "password": PASSWORD}))
        .send()
        .await
        .expect("real Identity register");
    assert_eq!(register.status(), reqwest::StatusCode::CREATED);
    let login = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": PASSWORD,
            "device": {"name": device_name, "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
    assert_eq!(login.status(), reqwest::StatusCode::OK);
    let body: Value = login.json().await.unwrap();
    (
        snowflake_id(&body["user"]["id"]),
        body["access_token"].as_str().unwrap().to_string(),
    )
}

async fn make_friends(
    app: &Router,
    requester_token: &str,
    target_token: &str,
    target: SnowflakeId,
) {
    let (status, body) = call(
        app,
        "POST",
        "/v1/contacts/requests",
        Some(requester_token),
        &[],
        Some(json!({"target_id": target})),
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

fn accepted_record(message_id: SnowflakeId, event_id: SnowflakeId) -> IdempotencyRecord {
    let now = Utc::now();
    IdempotencyRecord {
        version: 1,
        state: IdempotencyState::Accepted,
        request_fingerprint_version: 2,
        request_hash: "ab".repeat(32),
        notification_policy_hash: None,
        message_id,
        event_id,
        created_at: now,
        claim_token: "status-test-claim".to_string(),
        claim_until_ms: 0,
        room_acl_version: Some(1),
        sender_membership_epoch: Some(1),
        private_chat: None,
        accepted_at: Some(now),
    }
}

async fn seed_accepted(
    store: &MessageStore,
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
    message_id: SnowflakeId,
    event_id: SnowflakeId,
) {
    let key = MessageStore::idempotency_key(room_id, sender_id, client_msg_id);
    assert!(
        store
            .write_claim_if_absent(&key, &accepted_record(message_id, event_id))
            .await
            .expect("write real accepted idempotency record"),
        "test accepted idempotency key must be fresh"
    );
}

async fn redis_del(keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    let client =
        redis::Client::open(env("SYNCWAVE_MESSAGE_REDIS_URL").as_str()).expect("real Redis client");
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .expect("real Redis connection");
    let mut command = redis::cmd("DEL");
    for key in keys {
        command.arg(key);
    }
    let _: i64 = command
        .query_async(&mut connection)
        .await
        .expect("delete task test Redis fixtures");
}

fn assert_status_keys(value: &Value) {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("send-status object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "client_msg_id",
            "failure_code",
            "message_id",
            "message_version",
            "room_id",
            "room_seq",
            "server_time",
            "state",
        ]
    );
}

#[tokio::test]
async fn send_status_reports_real_states_server_time_and_access_scope() {
    let (app, _deps) = test_app(7501).await;
    let pool = db().await;
    let config = MessageStoreConfig::from_env().expect("real message Redis config");
    let store = MessageStore::from_env("collaboration", config)
        .expect("real message Redis store for state fixtures");
    let (a, a_token) = register_account("statusa", "status test a").await;
    let (b, b_token) = register_account("statusb", "status test b").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let room = create_direct(&app, &a_token, b).await;

    let before = Utc::now();
    let (status, time_value) = call(
        &app,
        "GET",
        "/v1/messages/server-time",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "server-time: {time_value}");
    let after = Utc::now();
    let parsed_time = DateTime::parse_from_rfc3339(
        time_value["server_time"]
            .as_str()
            .expect("server_time string"),
    )
    .expect("valid RFC3339 server_time")
    .with_timezone(&Utc);
    assert!(parsed_time >= before - ChronoDuration::seconds(1));
    assert!(parsed_time <= after + ChronoDuration::seconds(1));
    assert_eq!(
        time_value["server_time_ms"].as_i64(),
        Some(parsed_time.timestamp_millis())
    );
    let (status, rejected) = call(
        &app,
        "GET",
        "/v1/messages/server-time?client_time=1970-01-01T00:00:00Z",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "server-time query: {rejected}"
    );
    assert_eq!(rejected["error"]["code"], "invalid_request");
    let (status, _) = call(&app, "GET", "/v1/messages/server-time", None, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A missing key must stay missing after the read-only status query.
    let not_found_client = unique("status-not-found-");
    let (status, not_found) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id={not_found_client}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "not_found: {not_found}");
    assert_status_keys(&not_found);
    assert_eq!(not_found["state"], "not_found");
    assert!(not_found["message_id"].is_null());
    assert!(not_found["room_seq"].is_null());
    assert!(not_found["message_version"].is_null());
    assert!(not_found["failure_code"].is_null());
    DateTime::parse_from_rfc3339(not_found["server_time"].as_str().unwrap())
        .expect("valid status server_time");
    let not_found_key = MessageStore::idempotency_key(room, a, &not_found_client);
    assert!(store
        .read_idempotency(&not_found_key)
        .await
        .expect("read not-found idempotency state")
        .is_none());
    assert!(store
        .terminal_failure(room, a, &not_found_client)
        .await
        .expect("read not-found failure state")
        .is_none());

    // A real accepted idempotency fact appears as accepted, not persisted.
    let accepted_client = unique("status-accepted-");
    let accepted_message = next_test_id(7501);
    seed_accepted(
        &store,
        room,
        a,
        &accepted_client,
        accepted_message,
        next_test_id(7501),
    )
    .await;
    let (status, accepted) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id={accepted_client}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accepted: {accepted}");
    assert_status_keys(&accepted);
    assert_eq!(accepted["state"], "accepted");
    assert_eq!(accepted["message_id"], accepted_message.to_string());
    assert!(accepted["room_seq"].is_null());
    assert!(accepted["message_version"].is_null());
    assert!(accepted["failure_code"].is_null());

    // A terminal failure marker written by the owning worker overrides the
    // accepted idempotency state, and removes the pending read-through marker.
    let failed_client = unique("status-failed-");
    let failed_message = next_test_id(7501);
    seed_accepted(
        &store,
        room,
        a,
        &failed_client,
        failed_message,
        next_test_id(7501),
    )
    .await;
    store
        .write_accepted_marker(
            failed_message,
            &AcceptedMarker {
                room_id: room,
                sender_id: a,
                client_msg_id: failed_client.clone(),
                created_at: Utc::now(),
            },
        )
        .await
        .expect("seed accepted marker");
    store
        .record_terminal_failure(
            &MessageFailureContext::new(failed_message, room, a, &failed_client),
            "client_msg_id_conflict",
        )
        .await
        .expect("record real terminal failure");
    assert!(store
        .accepted_marker(failed_message)
        .await
        .expect("read deleted accepted marker")
        .is_none());
    let (status, failed) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id={failed_client}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "failed: {failed}");
    assert_status_keys(&failed);
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["message_id"], failed_message.to_string());
    assert_eq!(failed["failure_code"], "client_msg_id_conflict");
    assert!(failed["room_seq"].is_null());
    assert!(failed["message_version"].is_null());

    // A persisted message is resolved from PostgreSQL and carries real
    // room_seq/message_version; no Redis accepted fact is needed.
    let persisted_client = unique("status-persisted-");
    let persisted_message = next_test_id(7501);
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, options, at_all) \
         VALUES ($1, $2, 1, $3, $4, decode(repeat('ab', 32), 'hex'), \
                 'text/plain', 'status persisted message', \
                 '{\"is_unread_count\": true}'::jsonb, false)",
    )
    .bind(persisted_message)
    .bind(room)
    .bind(a)
    .bind(&persisted_client)
    .execute(&pool)
    .await
    .expect("seed real persisted message");
    let (status, persisted) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id={persisted_client}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "persisted: {persisted}");
    assert_status_keys(&persisted);
    assert_eq!(persisted["state"], "persisted");
    assert_eq!(persisted["message_id"], persisted_message.to_string());
    assert_eq!(persisted["room_seq"], 1);
    assert_eq!(persisted["message_version"], 1);
    assert!(persisted["failure_code"].is_null());

    // A different authenticated user cannot discover the first sender's state.
    let (status, other) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id={accepted_client}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "other sender status: {other}");
    assert_eq!(other["state"], "not_found");
    assert!(other["message_id"].is_null());

    // The status route is authenticated and strictly validates its query.
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id={accepted_client}"),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id=bad!id"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id={accepted_client}&extra=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A corrupt Redis state must fail closed with the stable state error, not
    // masquerade as not_found.
    let corrupt_client = unique("status-corrupt-");
    let corrupt_key = MessageStore::failure_key(room, a, &corrupt_client);
    let raw_redis =
        redis::Client::open(env("SYNCWAVE_MESSAGE_REDIS_URL").as_str()).expect("real Redis client");
    let mut raw_connection = raw_redis
        .get_multiplexed_async_connection()
        .await
        .expect("real Redis connection");
    let _: () = redis::cmd("SET")
        .arg(&corrupt_key)
        .arg("not valid json")
        .arg("PX")
        .arg(60_000)
        .query_async(&mut raw_connection)
        .await
        .expect("seed corrupt failure state");
    let (status, corrupt) = call(
        &app,
        "GET",
        &format!("/v1/messages/send-status?room_id={room}&client_msg_id={corrupt_client}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "corrupt: {corrupt}"
    );
    assert_eq!(corrupt["error"]["code"], "message_state_unavailable");

    sqlx::query("DELETE FROM messages WHERE id = $1")
        .bind(persisted_message)
        .execute(&pool)
        .await
        .expect("delete persisted message fixture");
    redis_del(&[
        MessageStore::idempotency_key(room, a, &accepted_client),
        MessageStore::idempotency_key(room, a, &failed_client),
        MessageStore::failure_key(room, a, &failed_client),
        MessageStore::accepted_marker_key(failed_message),
        corrupt_key,
    ])
    .await;
}

#[tokio::test]
async fn send_status_fails_closed_when_the_real_redis_store_is_unreachable() {
    let pool = db().await;
    let config = MessageStoreConfig::from_env().expect("real message Redis config");
    let unavailable = MessageStore::from_url("redis://127.0.0.1:1", config)
        .expect("construct fail-closed store for unreachable endpoint");
    let sender = next_test_id(7502);
    let room = next_test_id(7502);
    let result =
        message_status::send_status(&pool, &unavailable, sender, room, "status-unreachable-1")
            .await;
    assert!(
        result.is_err(),
        "unreachable Redis must not yield not_found"
    );
}
