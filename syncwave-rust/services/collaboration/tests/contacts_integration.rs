use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{sync::Arc, time::Duration as StdDuration};
use syncwave_collaboration::{build_router_with_generator, build_router_with_pool};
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
            "device": {"name": "G2 contacts test", "platform": "test"}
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

fn request_ids(body: &Value) -> Vec<SnowflakeId> {
    body["items"]
        .as_array()
        .expect("request list items")
        .iter()
        .map(|item| snowflake_id(&item["id"]))
        .collect()
}

fn friend_view_ids(body: &Value) -> Vec<SnowflakeId> {
    body["items"]
        .as_array()
        .expect("friend list items")
        .iter()
        .map(|item| snowflake_id(&item["user_id"]))
        .collect()
}

fn block_view_ids(body: &Value) -> Vec<SnowflakeId> {
    body["items"]
        .as_array()
        .expect("block list items")
        .iter()
        .map(|item| snowflake_id(&item["user_id"]))
        .collect()
}

async fn relationship_version(pool: &PgPool, owner: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT change_seq FROM relationship_versions WHERE owner_id = $1")
        .bind(owner)
        .fetch_optional(pool)
        .await
        .unwrap()
        .unwrap_or(0)
}

async fn relationship_event_count(
    pool: &PgPool,
    owner: SnowflakeId,
    target: SnowflakeId,
    relation: &str,
    change: &str,
) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM relationship_changes \
         WHERE owner_id = $1 AND target_id = $2 AND relation = $3 AND change = $4",
    )
    .bind(owner)
    .bind(target)
    .bind(relation)
    .bind(change)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn assert_relation_response_safe(value: &Value, forbidden_values: &[&str]) {
    const BANNED_KEYS: &[&str] = &[
        "password",
        "password_hash",
        "access_token",
        "refresh_token",
        "token",
        "allowlist",
        "admin_user_ids",
        "username",
        "display_name",
        "avatar_url",
        "bio",
        "ex",
        "app_manager_level",
        "global_recv_msg_opt",
        "email",
        "phone",
        "blocker",
        "blocked_by",
        "block_reason",
        "blocked_reason",
        "secret",
        "internal_url",
        "dsn",
    ];
    fn walk(value: &Value, banned: &[&str]) {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    assert!(
                        !banned.contains(&key.as_str()),
                        "relation response leaked banned key {key}: {value}"
                    );
                    walk(child, banned);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, banned);
                }
            }
            _ => {}
        }
    }
    walk(value, BANNED_KEYS);
    let text = value.to_string();
    for forbidden in forbidden_values {
        assert!(
            !text.contains(forbidden),
            "relation response leaked a credential value: {value}"
        );
    }
    for marker in [
        "swa2.",
        "swr2.",
        "postgres://",
        "SYNCWAVE_IDENTITY_ADMIN_USER_IDS",
    ] {
        assert!(
            !text.contains(marker),
            "relation response leaked marker {marker}: {value}"
        );
    }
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
    call(
        app,
        "GET",
        &uri,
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
async fn friend_request_state_machine_remarks_privacy_and_sync_are_real() {
    let (app, deps) = test_app(5001).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("ca").await;
    let (b, b_token) = identity_user("cb").await;
    let (c, c_token) = identity_user("cc").await;
    let (d, d_token) = identity_user("cd").await;

    // New pending request with an optional message.
    let (status, created) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": b, "message": "hi"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create request: {created}");
    assert_eq!(created["outcome"], "pending");
    assert_eq!(created["request"]["requester_id"], a.to_string());
    assert_eq!(created["request"]["target_id"], b.to_string());
    assert_eq!(created["request"]["message"], "hi");
    assert_eq!(created["request"]["status"], "pending");
    assert!(created["request"]["resolved_at"].is_null());
    assert_eq!(snowflake_id(&created["request"]["requester_id"]), a);
    assert_eq!(snowflake_id(&created["request"]["target_id"]), b);
    let request_id = snowflake_id(&created["request"]["id"]);
    let pending_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests WHERE status = 'pending' \
         AND LEAST(requester_id, target_id) = $1 AND GREATEST(requester_id, target_id) = $2",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_count, 1);

    // Same-direction repeat returns the original request and does not update its message.
    let (status, repeated) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": b, "message": "changed"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(repeated["outcome"], "pending");
    assert_eq!(snowflake_id(&repeated["request"]["id"]), request_id);
    assert_eq!(repeated["request"]["message"], "hi");

    // Reverse pending request auto-accepts the original in one transaction.
    let (status, reverse) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&b_token),
        &[],
        Some(json!({"target_id": a})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reverse request: {reverse}");
    assert_eq!(reverse["outcome"], "accepted");
    assert_eq!(snowflake_id(&reverse["request"]["id"]), request_id);
    assert_eq!(reverse["request"]["status"], "accepted");
    assert!(reverse["request"]["resolved_at"].is_string());
    let friendship_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(friendship_count, 1);
    let pending_after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests WHERE status = 'pending' \
         AND ((requester_id = $1 AND target_id = $2) OR (requester_id = $2 AND target_id = $1))",
    )
    .bind(a)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_after, 0);

    let (status, already) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": b})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(already["outcome"], "already_friends");
    assert!(already["request"].is_null());

    // Input and Identity-existence validation.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": a})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": next_test_id(5002)})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&c_token),
        &[],
        Some(json!({"target_id": d, "message": "x".repeat(201)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&c_token),
        &[],
        Some(json!({"target_id": d, "extra": true})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    // Reject/accept/cancel terminal transitions, idempotency and role checks.
    let (status, cd) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&c_token),
        &[],
        Some(json!({"target_id": d, "message": "let us chat"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let cd_id = snowflake_id(&cd["request"]["id"]);
    let (status, rejected) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_id}/reject"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reject: {rejected}");
    assert_eq!(rejected["request"]["status"], "rejected");
    assert!(rejected["request"]["resolved_at"].is_string());
    let (status, rejected_again) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_id}/reject"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rejected_again["request"]["status"], "rejected");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_id}/accept"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "contact_request_conflict");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_id}/cancel"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "contact_request_conflict");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_id}/accept"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_id}/accept"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "contact_request_not_found");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{}/accept", next_test_id(5003)),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "contact_request_not_found");

    let (status, cd_new) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&c_token),
        &[],
        Some(json!({"target_id": d})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let cd_new_id = snowflake_id(&cd_new["request"]["id"]);
    assert_ne!(cd_new_id, cd_id);
    let (status, cancelled) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_new_id}/cancel"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cancel: {cancelled}");
    assert_eq!(cancelled["request"]["status"], "cancelled");
    let (status, cancelled_again) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_new_id}/cancel"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cancelled_again["request"]["status"], "cancelled");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_new_id}/accept"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "contact_request_conflict");

    // Accept success with friendship_created and idempotent retry.
    let (status, cd_third) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&c_token),
        &[],
        Some(json!({"target_id": d})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let cd_third_id = snowflake_id(&cd_third["request"]["id"]);
    let (status, accepted) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_third_id}/accept"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept: {accepted}");
    assert_eq!(accepted["friendship_created"], true);
    assert_eq!(accepted["request"]["status"], "accepted");
    let (status, accepted_again) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{cd_third_id}/accept"),
        Some(&d_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(accepted_again["friendship_created"], false);
    let c_direct: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM rooms WHERE type = 'direct' \
         AND id IN (SELECT room_id FROM room_pairs WHERE user_low = $1 AND user_high = $2)",
    )
    .bind(c.min(d))
    .bind(c.max(d))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        c_direct, 0,
        "accepting a friend request must not create a direct room"
    );

    // Private remarks require friendship and are visible only to their owner via sync.
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{c}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": "nope"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "friendship_required");
    let (status, remark) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": "bestie"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "remark: {remark}");
    assert_eq!(remark["user_id"], b.to_string());
    assert_eq!(remark["remark"], "bestie");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": "x".repeat(61)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": "ok", "other": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, remark_b) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{a}"),
        Some(&b_token),
        &[],
        Some(json!({"remark": "pal"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(remark_b["remark"], "pal");

    let device_a = next_test_id(5010);
    let session_a = next_test_id(5011);
    let (status, sync_a) = sync_call(&app, &service_token, a, device_a, session_a, None, 100).await;
    assert_eq!(status, StatusCode::OK, "sync A: {sync_a}");
    let contacts_a = sync_a["contacts"]["items"].as_array().unwrap();
    let contact_b = contacts_a
        .iter()
        .find(|item| item["user_id"] == b.to_string())
        .expect("B in A contacts");
    assert_eq!(contact_b["remark"], "bestie");
    assert!(contact_b["created_at"].is_string());
    assert_eq!(contacts_a.len(), 1, "only current friends are listed");
    assert_eq!(sync_a["blocks"]["items"].as_array().unwrap().len(), 0);
    let pending_a = sync_a["friend_requests"]["items"].as_array().unwrap();
    assert!(pending_a.is_empty(), "accepted requests are not pending");
    let (_, sync_b) = sync_call(
        &app,
        &service_token,
        b,
        next_test_id(5012),
        next_test_id(5013),
        None,
        100,
    )
    .await;
    let contacts_b = sync_b["contacts"]["items"].as_array().unwrap();
    assert_eq!(contacts_b.len(), 1);
    assert_eq!(contacts_b[0]["user_id"], a.to_string());
    assert_eq!(contacts_b[0]["remark"], "pal");
    let (_, sync_c) = sync_call(
        &app,
        &service_token,
        c,
        next_test_id(5014),
        next_test_id(5015),
        None,
        100,
    )
    .await;
    let contacts_c = sync_c["contacts"]["items"].as_array().unwrap();
    assert!(
        contacts_c
            .iter()
            .all(|item| item["user_id"] != a.to_string() && item["user_id"] != b.to_string()),
        "remarks and relations must never leak to unrelated users"
    );

    let (status, cleared) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(cleared["remark"].is_null());

    // Removing a friendship is symmetric, idempotent and clears both remarks.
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
    let after_remove: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2), \
                (SELECT count(*) FROM contact_remarks \
                 WHERE (owner_id = $3 AND friend_id = $4) OR (owner_id = $4 AND friend_id = $3))",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .bind(a)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(after_remove, (0, 0));
    // Replaying an old accepted request returns its terminal state without re-creating
    // the friendship after it was removed.
    let (status, replayed) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{request_id}/accept"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "old accepted replay: {replayed}");
    assert_eq!(replayed["request"]["status"], "accepted");
    assert_eq!(replayed["friendship_created"], false);
    let friendship_after_replay: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(friendship_after_replay, 0);
    let (_, sync_b_after) = sync_call(
        &app,
        &service_token,
        b,
        next_test_id(5016),
        next_test_id(5017),
        None,
        100,
    )
    .await;
    assert!(sync_b_after["contacts"]["items"]
        .as_array()
        .unwrap()
        .is_empty());
    let (status, again_request) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&b_token),
        &[],
        Some(json!({"target_id": a})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(again_request["outcome"], "pending");

    let _ = (device_a, session_a);
    deps.close().await;
}

#[tokio::test]
async fn relationship_privacy_revocation_and_response_safety_are_real() {
    let (app, deps) = test_app(5014).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("ra").await;
    let (b, b_token) = identity_user("rb").await;
    let (c, c_token) = identity_user("rc").await;
    let (d, _d_token) = identity_user("rd").await;
    let forbidden_values = [a_token.as_str(), b_token.as_str(), service_token.as_str()];

    make_friends(&app, &a_token, &b_token, b).await;
    for (token, target, remark) in [(&a_token, b, "buddy"), (&b_token, a, "pal")] {
        let (status, body) = call(
            &app,
            "PATCH",
            &format!("/v1/contacts/{target}"),
            Some(token.as_str()),
            &[],
            Some(json!({"remark": remark})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "remark: {body}");
    }
    let (status, pending) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&c_token),
        &[],
        Some(json!({"target_id": a, "message": "please"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "pending: {pending}");
    let pending_id = snowflake_id(&pending["request"]["id"]);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{d}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let mut safe_responses = Vec::new();
    for (uri, expected) in [
        ("/v1/contacts".to_string(), StatusCode::OK),
        ("/v1/contacts/ids".to_string(), StatusCode::OK),
        (format!("/v1/contacts/{b}"), StatusCode::OK),
        (
            "/v1/contacts/requests?direction=incoming".to_string(),
            StatusCode::OK,
        ),
        (
            format!("/v1/contacts/requests/{pending_id}"),
            StatusCode::OK,
        ),
        ("/v1/contacts/requests/count".to_string(), StatusCode::OK),
        ("/v1/contacts/changes?limit=100".to_string(), StatusCode::OK),
        ("/v1/contacts/blocks".to_string(), StatusCode::OK),
        ("/v1/contacts/blocks/ids".to_string(), StatusCode::OK),
        (
            "/v1/contacts/blocks/changes?limit=100".to_string(),
            StatusCode::OK,
        ),
        (format!("/v1/contacts/blocks/{d}"), StatusCode::OK),
        (format!("/v1/contacts/{c}"), StatusCode::NOT_FOUND),
    ] {
        let (status, body) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, expected, "{uri}: {body}");
        if expected == StatusCode::OK {
            safe_responses.push(body);
        } else {
            assert_eq!(body["error"]["code"], "contact_not_found");
            assert_relation_response_safe(&body, &forbidden_values);
        }
    }
    for response in &safe_responses {
        assert_relation_response_safe(response, &forbidden_values);
    }

    let auth_cases: Vec<(&str, String, Option<Value>)> = vec![
        ("GET", "/v1/contacts".to_string(), None),
        ("GET", "/v1/contacts/ids".to_string(), None),
        ("GET", "/v1/contacts/changes".to_string(), None),
        ("GET", "/v1/contacts/blocks".to_string(), None),
        ("GET", "/v1/contacts/blocks/ids".to_string(), None),
        ("GET", "/v1/contacts/blocks/changes".to_string(), None),
        ("GET", format!("/v1/contacts/blocks/{d}"), None),
        (
            "POST",
            "/v1/contacts/requests".to_string(),
            Some(json!({"target_id": c})),
        ),
        (
            "PATCH",
            "/v1/contacts".to_string(),
            Some(json!({"user_ids": [a], "remark": "hijack"})),
        ),
        (
            "PATCH",
            format!("/v1/contacts/{a}"),
            Some(json!({"remark": "hijack"})),
        ),
        ("PUT", format!("/v1/contacts/blocks/{c}"), None),
        ("DELETE", format!("/v1/contacts/{a}"), None),
    ];
    for (method, uri, body) in &auth_cases {
        for token in [None, Some(service_token.as_str())] {
            let (status, response) = call(&app, method, uri, token, &[], body.clone()).await;
            assert_eq!(
                status,
                StatusCode::UNAUTHORIZED,
                "{method} {uri}: {response}"
            );
            assert_eq!(response["error"]["code"], "unauthorized");
            assert_relation_response_safe(&response, &forbidden_values);
        }
    }

    let (status, b_contacts_granted) =
        call(&app, "GET", "/v1/contacts", Some(&b_token), &[], None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "B active session: {b_contacts_granted}"
    );
    assert_relation_response_safe(&b_contacts_granted, &forbidden_values);
    let identity_base = env("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let logout = reqwest::Client::new()
        .post(format!("{identity_base}/v1/auth/logout"))
        .bearer_auth(&b_token)
        .send()
        .await
        .expect("revoke B session at real Identity");
    assert_eq!(logout.status(), reqwest::StatusCode::NO_CONTENT);

    for (method, uri, body) in &auth_cases {
        let (status, response) = call(&app, method, uri, Some(&b_token), &[], body.clone()).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "revoked B token must fail: {method} {uri}: {response}"
        );
        assert_eq!(response["error"]["code"], "unauthorized");
        assert_relation_response_safe(&response, &forbidden_values);
    }
    let (status, still_allowed) =
        call(&app, "GET", "/v1/contacts", Some(&a_token), &[], None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "A session must still work: {still_allowed}"
    );
    assert_relation_response_safe(&still_allowed, &forbidden_values);

    let state: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2), \
          (SELECT count(*) FROM user_blocks WHERE owner_id = $1 AND blocked_id = $3), \
          (SELECT count(*) FROM user_blocks WHERE owner_id = $1 AND blocked_id = $4), \
          (SELECT count(*) FROM user_blocks WHERE owner_id = $5 AND blocked_id = $4), \
          (SELECT count(*) FROM friend_requests WHERE status = 'pending' \
             AND LEAST(requester_id, target_id) = $6 \
             AND GREATEST(requester_id, target_id) = $7)",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .bind(d)
    .bind(c)
    .bind(b)
    .bind(c.min(a))
    .bind(c.max(a))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, (1, 1, 0, 0, 1));
    let a_remark: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(a)
    .bind(b)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(a_remark.as_deref(), Some("buddy"));
    let b_remark: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(b)
    .bind(a)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(b_remark.as_deref(), Some("pal"));
    let pending_status: String =
        sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
            .bind(pending_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pending_status, "pending");
    let b_c_pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests WHERE status = 'pending' \
         AND LEAST(requester_id, target_id) = $1 \
         AND GREATEST(requester_id, target_id) = $2",
    )
    .bind(b.min(c))
    .bind(b.max(c))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_c_pending, 0);
    let b_c_blocks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_blocks \
         WHERE (owner_id = $1 AND blocked_id = $2) OR (owner_id = $2 AND blocked_id = $1)",
    )
    .bind(b)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_c_blocks, 0);
    deps.close().await;
}

#[tokio::test]
async fn friend_request_queries_pagination_permissions_and_counts_are_real() {
    let (app, deps) = test_app(5007).await;
    let pool = db().await;
    let (a, a_token) = identity_user("qa").await;
    let (b, b_token) = identity_user("qb").await;
    let (c, c_token) = identity_user("qc").await;
    let (d, _d_token) = identity_user("qd").await;
    let (e, e_token) = identity_user("qe").await;
    let (f, f_token) = identity_user("qf").await;

    let mut created_ids = Vec::new();
    for (target, message) in [
        (b, "to-b"),
        (c, "to-c"),
        (d, "to-d"),
        (e, "to-e"),
        (f, "to-f"),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            "/v1/contacts/requests",
            Some(&a_token),
            &[],
            Some(json!({"target_id": target, "message": message})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "create request: {body}");
        assert_eq!(body["outcome"], "pending");
        created_ids.push(snowflake_id(&body["request"]["id"]));
    }
    let req_b = created_ids[0];
    let req_c = created_ids[1];
    let req_d = created_ids[2];
    let req_e = created_ids[3];
    let req_f = created_ids[4];

    // Make created_at deterministic so pagination order does not depend on clock ties
    // or Snowflake generation order.
    for (request_id, minutes) in [(req_b, 1), (req_c, 2), (req_d, 3), (req_e, 4), (req_f, 5)] {
        sqlx::query(
            "UPDATE friend_requests SET created_at = now() - make_interval(mins => $2) \
             WHERE id = $1",
        )
        .bind(request_id)
        .bind(minutes)
        .execute(&pool)
        .await
        .expect("set deterministic request created_at");
    }

    let (status, accepted) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{req_b}/accept"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept: {accepted}");
    assert_eq!(accepted["request"]["status"], "accepted");
    assert_eq!(accepted["friendship_created"], true);
    let (status, rejected) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{req_c}/reject"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reject: {rejected}");
    assert_eq!(rejected["request"]["status"], "rejected");
    assert!(rejected.get("friendship_created").is_none());
    let (status, cancelled) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{req_d}/cancel"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cancel: {cancelled}");
    assert_eq!(cancelled["request"]["status"], "cancelled");
    assert!(cancelled.get("friendship_created").is_none());

    // Acceptance writes exactly one friend insert event per owner; reject/cancel do not.
    let (owner_versions, insert_events): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM relationship_versions WHERE owner_id IN ($1, $2)), \
                (SELECT count(*) FROM relationship_changes \
                  WHERE relation = 'friend' AND change = 'insert' \
                    AND ((owner_id = $1 AND target_id = $2) \
                      OR (owner_id = $2 AND target_id = $1)))",
    )
    .bind(a)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((owner_versions, insert_events), (2, 2));
    let sequences: Vec<(SnowflakeId, i64)> = sqlx::query_as(
        "SELECT owner_id, change_seq FROM relationship_versions \
         WHERE owner_id IN ($1, $2) ORDER BY owner_id",
    )
    .bind(a)
    .bind(b)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(sequences, vec![(a.min(b), 1), (a.max(b), 1)]);
    let other_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM relationship_changes \
         WHERE owner_id IN ($1, $2, $3, $4)",
    )
    .bind(c)
    .bind(d)
    .bind(e)
    .bind(f)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(other_events, 0);

    let (status, page1) = call(
        &app,
        "GET",
        "/v1/contacts/requests?direction=outgoing&limit=3",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "page1: {page1}");
    assert_eq!(request_ids(&page1), vec![req_b, req_c, req_d]);
    assert_eq!(page1["items"][0]["status"], "accepted");
    assert_eq!(page1["items"][1]["status"], "rejected");
    assert_eq!(page1["items"][2]["status"], "cancelled");
    assert_eq!(page1["has_more"], true);
    let cursor = page1["next_cursor"]
        .as_str()
        .expect("next request cursor")
        .to_string();
    let (status, page2) = call(
        &app,
        "GET",
        &format!("/v1/contacts/requests?direction=outgoing&limit=3&cursor={cursor}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "page2: {page2}");
    assert_eq!(request_ids(&page2), vec![req_e, req_f]);
    assert_eq!(page2["has_more"], false);
    assert!(page2["next_cursor"].is_null());

    let (status, pending) = call(
        &app,
        "GET",
        "/v1/contacts/requests?direction=outgoing&status=pending",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(request_ids(&pending), vec![req_e, req_f]);
    assert_eq!(pending["has_more"], false);
    assert!(pending["next_cursor"].is_null());
    for (status_filter, expected) in [
        ("accepted", req_b),
        ("rejected", req_c),
        ("cancelled", req_d),
    ] {
        let (status, body) = call(
            &app,
            "GET",
            &format!("/v1/contacts/requests?direction=outgoing&status={status_filter}"),
            Some(&a_token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "status {status_filter}: {body}");
        assert_eq!(request_ids(&body), vec![expected]);
    }

    let (status, peer_filter) = call(
        &app,
        "GET",
        &format!("/v1/contacts/requests?direction=outgoing&peer_user_id={b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(request_ids(&peer_filter), vec![req_b]);
    let (status, incoming_a) = call(
        &app,
        "GET",
        "/v1/contacts/requests?direction=incoming",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(incoming_a["items"].as_array().unwrap().is_empty());
    let (status, incoming_b) = call(
        &app,
        "GET",
        "/v1/contacts/requests?direction=incoming",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(request_ids(&incoming_b), vec![req_b]);
    let (status, outgoing_b) = call(
        &app,
        "GET",
        "/v1/contacts/requests?direction=outgoing",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(outgoing_b["items"].as_array().unwrap().is_empty());
    let (status, incoming_e) = call(
        &app,
        "GET",
        "/v1/contacts/requests?direction=incoming",
        Some(&e_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(request_ids(&incoming_e), vec![req_e]);

    for (user, token, expected) in [
        (a, &a_token, 0i64),
        (b, &b_token, 0i64),
        (c, &c_token, 0i64),
        (e, &e_token, 1i64),
    ] {
        let (status, count) = call(
            &app,
            "GET",
            "/v1/contacts/requests/count",
            Some(token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "count for {user}: {count}");
        assert_eq!(count["incoming_pending"], expected);
        let database_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM friend_requests WHERE target_id = $1 AND status = 'pending'",
        )
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(database_count, expected);
    }

    for token in [&a_token, &b_token] {
        let (status, detail) = call(
            &app,
            "GET",
            &format!("/v1/contacts/requests/{req_b}"),
            Some(token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "detail: {detail}");
        assert_eq!(snowflake_id(&detail["request"]["id"]), req_b);
        assert_eq!(detail["request"]["status"], "accepted");
    }
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/contacts/requests/{req_b}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "contact_request_not_found");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/contacts/requests/{}", next_test_id(5009)),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "contact_request_not_found");
    let (status, body) = call(
        &app,
        "GET",
        "/v1/contacts/requests/not-an-id",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/contacts/requests/{req_b}?extra=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "GET",
        "/v1/contacts/requests/count?extra=1",
        Some(&e_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let unauthenticated = [
        "/v1/contacts/requests?direction=outgoing".to_string(),
        "/v1/contacts/requests/count".to_string(),
        format!("/v1/contacts/requests/{req_b}"),
    ];
    for uri in unauthenticated {
        let (status, _) = call(&app, "GET", &uri, None, &[], None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "unauthenticated {uri}");
    }

    let invalid_queries = [
        "/v1/contacts/requests".to_string(),
        "/v1/contacts/requests?direction=sideways".to_string(),
        "/v1/contacts/requests?direction=outgoing&status=unknown".to_string(),
        "/v1/contacts/requests?direction=outgoing&status=".to_string(),
        "/v1/contacts/requests?direction=outgoing&peer_user_id=not-an-id".to_string(),
        "/v1/contacts/requests?direction=outgoing&peer_user_id=".to_string(),
        "/v1/contacts/requests?direction=outgoing&limit=0".to_string(),
        "/v1/contacts/requests?direction=outgoing&limit=101".to_string(),
        "/v1/contacts/requests?direction=outgoing&extra=1".to_string(),
        "/v1/contacts/requests?direction=outgoing&direction=incoming".to_string(),
    ];
    for uri in invalid_queries {
        let (status, body) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
        assert_eq!(body["error"]["code"], "invalid_request", "{uri}: {body}");
    }
    for uri in [
        "/v1/contacts/requests?direction=outgoing&cursor=not-hex".to_string(),
        format!(
            "/v1/contacts/requests?direction=outgoing&cursor={}",
            hex::encode("0:not-a-snowflake")
        ),
    ] {
        let (status, body) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
        assert_eq!(body["error"]["code"], "invalid_cursor", "{uri}: {body}");
    }

    let unicode_message = "🙂".repeat(200);
    let (status, created) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&f_token),
        &[],
        Some(json!({"target_id": e, "message": unicode_message.clone()})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "200-char request: {created}");
    assert_eq!(created["outcome"], "pending");
    assert_eq!(created["request"]["message"], unicode_message);
    let (status, count_e) = call(
        &app,
        "GET",
        "/v1/contacts/requests/count",
        Some(&e_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count_e["incoming_pending"], 2);

    deps.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn friend_request_concurrent_transitions_and_duplicate_sends_are_real() {
    let (app, deps) = test_app(5008).await;
    let pool = db().await;
    let (g, g_token) = identity_user("cg").await;
    let (h, h_token) = identity_user("ch").await;

    let (status, created) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&g_token),
        &[],
        Some(json!({"target_id": h, "message": "race"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "race request: {created}");
    let request_id = snowflake_id(&created["request"]["id"]);
    let accept_path = format!("/v1/contacts/requests/{request_id}/accept");
    let reject_path = format!("/v1/contacts/requests/{request_id}/reject");
    let cancel_path = format!("/v1/contacts/requests/{request_id}/cancel");

    let accept_task = {
        let app = app.clone();
        let token = h_token.clone();
        tokio::spawn(async move { call(&app, "POST", &accept_path, Some(&token), &[], None).await })
    };
    let reject_task = {
        let app = app.clone();
        let token = h_token.clone();
        tokio::spawn(async move { call(&app, "POST", &reject_path, Some(&token), &[], None).await })
    };
    let cancel_task = {
        let app = app.clone();
        let token = g_token.clone();
        tokio::spawn(async move { call(&app, "POST", &cancel_path, Some(&token), &[], None).await })
    };
    let reverse_task = {
        let app = app.clone();
        let token = h_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "POST",
                "/v1/contacts/requests",
                Some(&token),
                &[],
                Some(json!({"target_id": g})),
            )
            .await
        })
    };

    let (accept_result, reject_result, cancel_result, reverse_result) =
        tokio::join!(accept_task, reject_task, cancel_task, reverse_task);
    let (accept_status, accept_body) = accept_result.expect("accept task");
    let (reject_status, reject_body) = reject_result.expect("reject task");
    let (cancel_status, cancel_body) = cancel_result.expect("cancel task");
    let (reverse_status, reverse_body) = reverse_result.expect("reverse send task");

    let final_status: String =
        sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
            .bind(request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        matches!(final_status.as_str(), "accepted" | "rejected" | "cancelled"),
        "unexpected terminal status: {final_status}"
    );
    let friendship_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2",
    )
    .bind(g.min(h))
    .bind(g.max(h))
    .fetch_one(&pool)
    .await
    .unwrap();
    let pending_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests WHERE status = 'pending' \
         AND ((requester_id = $1 AND target_id = $2) \
           OR (requester_id = $2 AND target_id = $1))",
    )
    .bind(g)
    .bind(h)
    .fetch_one(&pool)
    .await
    .unwrap();
    let owner_versions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM relationship_versions WHERE owner_id IN ($1, $2)")
            .bind(g)
            .bind(h)
            .fetch_one(&pool)
            .await
            .unwrap();
    let insert_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM relationship_changes \
         WHERE relation = 'friend' AND change = 'insert' \
           AND ((owner_id = $1 AND target_id = $2) \
             OR (owner_id = $2 AND target_id = $1))",
    )
    .bind(g)
    .bind(h)
    .fetch_one(&pool)
    .await
    .unwrap();

    let assert_conflict = |status: StatusCode, body: &Value| {
        assert_eq!(status, StatusCode::CONFLICT, "conflict: {body}");
        assert_eq!(body["error"]["code"], "contact_request_conflict");
    };
    match final_status.as_str() {
        "accepted" => {
            assert_eq!(accept_status, StatusCode::OK, "accept: {accept_body}");
            assert_eq!(accept_body["request"]["status"], "accepted");
            assert_eq!(reject_status, StatusCode::CONFLICT);
            assert_eq!(cancel_status, StatusCode::CONFLICT);
            assert_eq!(reverse_status, StatusCode::OK);
            assert!(
                matches!(
                    reverse_body["outcome"].as_str(),
                    Some("accepted" | "already_friends")
                ),
                "reverse outcome: {reverse_body}"
            );
            assert_eq!(friendship_count, 1);
            assert_eq!(pending_count, 0);
            assert_eq!(owner_versions, 2);
            assert_eq!(insert_events, 2);
        }
        "rejected" => {
            assert_eq!(reject_status, StatusCode::OK, "reject: {reject_body}");
            assert_eq!(reject_body["request"]["status"], "rejected");
            assert_conflict(accept_status, &accept_body);
            assert_conflict(cancel_status, &cancel_body);
            assert_eq!(reverse_status, StatusCode::CREATED);
            assert_eq!(reverse_body["outcome"], "pending");
            assert_eq!(friendship_count, 0);
            assert_eq!(pending_count, 1);
            assert_eq!(owner_versions, 0);
            assert_eq!(insert_events, 0);
        }
        "cancelled" => {
            assert_eq!(cancel_status, StatusCode::OK, "cancel: {cancel_body}");
            assert_eq!(cancel_body["request"]["status"], "cancelled");
            assert_conflict(accept_status, &accept_body);
            assert_conflict(reject_status, &reject_body);
            assert_eq!(reverse_status, StatusCode::CREATED);
            assert_eq!(reverse_body["outcome"], "pending");
            assert_eq!(friendship_count, 0);
            assert_eq!(pending_count, 1);
            assert_eq!(owner_versions, 0);
            assert_eq!(insert_events, 0);
        }
        other => panic!("unexpected terminal status: {other}"),
    }

    let expected_g_pending = if final_status == "accepted" { 0 } else { 1 };
    for (user, token, expected) in [(g, &g_token, expected_g_pending), (h, &h_token, 0i64)] {
        let database_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM friend_requests WHERE target_id = $1 AND status = 'pending'",
        )
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(database_count, expected);
        let (status, count) = call(
            &app,
            "GET",
            "/v1/contacts/requests/count",
            Some(token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "count: {count}");
        assert_eq!(count["incoming_pending"], expected);
    }

    let (i, i_token) = identity_user("ci").await;
    let (j, j_token) = identity_user("cj").await;
    let first_send = {
        let app = app.clone();
        let token = i_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "POST",
                "/v1/contacts/requests",
                Some(&token),
                &[],
                Some(json!({"target_id": j, "message": "same"})),
            )
            .await
        })
    };
    let second_send = {
        let app = app.clone();
        let token = i_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "POST",
                "/v1/contacts/requests",
                Some(&token),
                &[],
                Some(json!({"target_id": j, "message": "same"})),
            )
            .await
        })
    };
    let (first_result, second_result) = tokio::join!(first_send, second_send);
    let (first_status, first_body) = first_result.expect("first send task");
    let (second_status, second_body) = second_result.expect("second send task");
    assert!(
        (first_status == StatusCode::CREATED && second_status == StatusCode::OK)
            || (first_status == StatusCode::OK && second_status == StatusCode::CREATED),
        "duplicate sends must yield one create and one idempotent pending: \
         first={first_status} {first_body}, second={second_status} {second_body}"
    );
    assert_eq!(first_body["outcome"], "pending");
    assert_eq!(second_body["outcome"], "pending");
    let first_request_id = snowflake_id(&first_body["request"]["id"]);
    let second_request_id = snowflake_id(&second_body["request"]["id"]);
    assert_eq!(first_request_id, second_request_id);
    let pending_ij: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests WHERE status = 'pending' \
         AND ((requester_id = $1 AND target_id = $2) \
           OR (requester_id = $2 AND target_id = $1))",
    )
    .bind(i)
    .bind(j)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_ij, 1);
    let (status, count_j) = call(
        &app,
        "GET",
        "/v1/contacts/requests/count",
        Some(&j_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count_j["incoming_pending"], 1);
    let (status, incoming_j) = call(
        &app,
        "GET",
        "/v1/contacts/requests?direction=incoming",
        Some(&j_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(request_ids(&incoming_j), vec![first_request_id]);
    let no_relationship_logs: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM relationship_versions WHERE owner_id IN ($1, $2)) \
              + (SELECT count(*) FROM relationship_changes \
                  WHERE (owner_id = $1 AND target_id = $2) \
                     OR (owner_id = $2 AND target_id = $1))",
    )
    .bind(i)
    .bind(j)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(no_relationship_logs, 0);

    deps.close().await;
}

#[tokio::test]
async fn friend_queries_ids_detail_and_privacy_are_real() {
    let (app, deps) = test_app(5009).await;
    let pool = db().await;
    let (a, a_token) = identity_user("fa").await;
    let (b, b_token) = identity_user("fb").await;
    let (c, c_token) = identity_user("fc").await;
    let (d, d_token) = identity_user("fd").await;
    let (e, e_token) = identity_user("fe").await;
    let (g, g_token) = identity_user("fg").await;

    for (token, target) in [(&b_token, b), (&c_token, c), (&d_token, d), (&e_token, e)] {
        make_friends(&app, &a_token, token, target).await;
    }
    for (target, remark) in [(b, "b-remark"), (d, "d-remark")] {
        let (status, body) = call(
            &app,
            "PATCH",
            &format!("/v1/contacts/{target}"),
            Some(&a_token),
            &[],
            Some(json!({"remark": remark})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "remark: {body}");
    }
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{a}"),
        Some(&b_token),
        &[],
        Some(json!({"remark": "pal"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "B remark: {body}");

    let expected_order: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT CASE WHEN user_low = $1 THEN user_high ELSE user_low END AS user_id \
         FROM friendships WHERE user_low = $1 OR user_high = $1 \
         ORDER BY created_at DESC, user_id DESC",
    )
    .bind(a)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(expected_order.len(), 4);

    let expected_ascending: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT CASE WHEN user_low = $1 THEN user_high ELSE user_low END AS user_id \
         FROM friendships WHERE user_low = $1 OR user_high = $1 \
         ORDER BY user_id ASC",
    )
    .bind(a)
    .fetch_all(&pool)
    .await
    .unwrap();

    let (status, full) = call(&app, "GET", "/v1/contacts", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK, "friend list: {full}");
    assert_eq!(friend_view_ids(&full), expected_order);
    assert_eq!(full["has_more"], false);
    assert!(full["next_cursor"].is_null());
    let items = full["items"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    let item_b = items
        .iter()
        .find(|item| item["user_id"] == b.to_string())
        .expect("B in A friend list");
    assert_eq!(item_b["remark"], "b-remark");
    assert!(item_b["created_at"].is_string());
    assert_eq!(
        item_b.as_object().unwrap().len(),
        3,
        "FriendView must not carry profile copies"
    );
    let item_d = items
        .iter()
        .find(|item| item["user_id"] == d.to_string())
        .expect("D in A friend list");
    assert_eq!(item_d["remark"], "d-remark");

    let (status, page1) = call(
        &app,
        "GET",
        "/v1/contacts?limit=2",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "friend page1: {page1}");
    assert_eq!(friend_view_ids(&page1), expected_order[..2].to_vec());
    assert_eq!(page1["has_more"], true);
    let cursor = page1["next_cursor"]
        .as_str()
        .expect("friend next cursor")
        .to_string();
    let (status, page2) = call(
        &app,
        "GET",
        &format!("/v1/contacts?limit=2&cursor={cursor}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "friend page2: {page2}");
    assert_eq!(friend_view_ids(&page2), expected_order[2..].to_vec());
    assert_eq!(page2["has_more"], false);
    assert!(page2["next_cursor"].is_null());

    let (status, empty) = call(&app, "GET", "/v1/contacts", Some(&g_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty["items"].as_array().unwrap().is_empty());
    assert_eq!(empty["has_more"], false);
    assert!(empty["next_cursor"].is_null());
    let (status, b_list) = call(&app, "GET", "/v1/contacts", Some(&b_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(friend_view_ids(&b_list), vec![a]);
    assert_eq!(b_list["items"][0]["remark"], "pal");

    let (status, ids_a) = call(&app, "GET", "/v1/contacts/ids", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK, "friend ids: {ids_a}");
    let returned_ids: Vec<SnowflakeId> = ids_a["friend_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    assert_eq!(returned_ids, expected_ascending);
    let owner_version: i64 =
        sqlx::query_scalar("SELECT change_seq FROM relationship_versions WHERE owner_id = $1")
            .bind(a)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(ids_a["snapshot_cursor"], owner_version.to_string());
    let (status, ids_g) = call(&app, "GET", "/v1/contacts/ids", Some(&g_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(ids_g["friend_ids"].as_array().unwrap().is_empty());
    assert_eq!(ids_g["snapshot_cursor"], "0");

    let (status, friend_b) = call(
        &app,
        "GET",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "designated friend: {friend_b}");
    assert_eq!(friend_b["user_id"], b.to_string());
    assert_eq!(friend_b["remark"], "b-remark");
    assert!(friend_b["created_at"].is_string());
    assert!(friend_b.get("request").is_none());
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/contacts/{a}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["remark"], "pal");
    for (uri, token) in [
        (format!("/v1/contacts/{g}"), &a_token),
        (format!("/v1/contacts/{b}"), &g_token),
        (format!("/v1/contacts/{d}"), &b_token),
        (format!("/v1/contacts/{}", next_test_id(5011)), &a_token),
    ] {
        let (status, body) = call(&app, "GET", &uri, Some(token), &[], None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {body}");
        assert_eq!(body["error"]["code"], "contact_not_found");
    }
    let (status, body) = call(
        &app,
        "GET",
        "/v1/contacts/not-an-id",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/contacts/{b}?limit=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let (status, is_friend) = call(
        &app,
        "GET",
        &format!("/v1/contacts/{b}/is-friend"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(is_friend, json!({"is_friend": true}));
    let (status, not_friend) = call(
        &app,
        "GET",
        &format!("/v1/contacts/{g}/is-friend"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(not_friend["is_friend"], false);
    let (status, missing_friend) = call(
        &app,
        "GET",
        &format!("/v1/contacts/{}/is-friend", next_test_id(5012)),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(missing_friend["is_friend"], false);
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/contacts/{b}/is-friend?x=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    for (uri, code) in [
        ("/v1/contacts?limit=0", "invalid_request"),
        ("/v1/contacts?limit=101", "invalid_request"),
        ("/v1/contacts?cursor=not-hex", "invalid_cursor"),
        ("/v1/contacts?cursor=", "invalid_cursor"),
        ("/v1/contacts?extra=1", "invalid_request"),
        ("/v1/contacts?limit=1&limit=2", "invalid_request"),
    ] {
        let (status, body) = call(&app, "GET", uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
        assert_eq!(body["error"]["code"], code, "{uri}: {body}");
    }
    let (status, body) = call(
        &app,
        "GET",
        "/v1/contacts/ids?limit=1",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    for uri in [
        "/v1/contacts".to_string(),
        "/v1/contacts/ids".to_string(),
        format!("/v1/contacts/{b}"),
        format!("/v1/contacts/{b}/is-friend"),
    ] {
        let (status, _) = call(&app, "GET", &uri, None, &[], None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "unauthenticated {uri}");
    }

    deps.close().await;
}

#[tokio::test]
async fn friend_changes_snapshots_restart_and_event_lifecycle_are_real() {
    let (app, deps) = test_app(5010).await;
    let pool = db().await;
    let (a, a_token) = identity_user("ga").await;
    let (b, b_token) = identity_user("gb").await;
    let (c, c_token) = identity_user("gc").await;

    let (status, initial_ids) =
        call(&app, "GET", "/v1/contacts/ids", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(initial_ids["friend_ids"].as_array().unwrap().is_empty());
    assert_eq!(initial_ids["snapshot_cursor"], "0");
    let (status, initial_changes) = call(
        &app,
        "GET",
        "/v1/contacts/changes",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(initial_changes["items"].as_array().unwrap().is_empty());
    assert_eq!(initial_changes["has_more"], false);
    assert!(initial_changes["next_cursor"].is_null());

    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;

    let (status, snapshot) = call(&app, "GET", "/v1/contacts/ids", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK, "snapshot: {snapshot}");
    let snapshot_cursor = snapshot["snapshot_cursor"]
        .as_str()
        .expect("snapshot cursor")
        .to_string();
    let snapshot_start_seq: i64 = snapshot_cursor.parse().unwrap();
    let snapshot_start_ids: Vec<SnowflakeId> = snapshot["friend_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    assert_eq!(snapshot_start_ids, vec![b.min(c), b.max(c)]);

    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": "buddy"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "set remark: {body}");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": "buddy"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "same remark: {body}");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear remark: {body}");
    assert!(body["remark"].is_null());

    for _ in 0..2 {
        let (status, _) = call(
            &app,
            "DELETE",
            &format!("/v1/contacts/{c}"),
            Some(&a_token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (status, after_remove_list) =
        call(&app, "GET", "/v1/contacts", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(friend_view_ids(&after_remove_list), vec![b]);
    let (status, c_is_friend) = call(
        &app,
        "GET",
        &format!("/v1/contacts/{c}/is-friend"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(c_is_friend["is_friend"], false);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let after_block_version: i64 =
        sqlx::query_scalar("SELECT change_seq FROM relationship_versions WHERE owner_id = $1")
            .bind(a)
            .fetch_one(&pool)
            .await
            .unwrap();
    let (status, blocked_ids) =
        call(&app, "GET", "/v1/contacts/ids", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(blocked_ids["friend_ids"].as_array().unwrap().is_empty());
    assert_eq!(
        blocked_ids["snapshot_cursor"],
        after_block_version.to_string()
    );
    let (status, blocked_list) = call(&app, "GET", "/v1/contacts", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(blocked_list["items"].as_array().unwrap().is_empty());
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, still_empty) =
        call(&app, "GET", "/v1/contacts/ids", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(still_empty["friend_ids"].as_array().unwrap().is_empty());
    make_friends(&app, &a_token, &b_token, b).await;

    let (status, final_ids) =
        call(&app, "GET", "/v1/contacts/ids", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let final_friend_ids: Vec<SnowflakeId> = final_ids["friend_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    assert_eq!(final_friend_ids, vec![b]);
    let final_cursor = final_ids["snapshot_cursor"]
        .as_str()
        .expect("final snapshot cursor")
        .to_string();
    let final_version: i64 =
        sqlx::query_scalar("SELECT change_seq FROM relationship_versions WHERE owner_id = $1")
            .bind(a)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(final_cursor, final_version.to_string());

    let mut items: Vec<Value> = Vec::new();
    let mut next: Option<String> = None;
    let mut pages = 0;
    loop {
        let uri = match &next {
            Some(cursor) => {
                format!("/v1/contacts/changes?limit=2&cursor={cursor}")
            }
            None => "/v1/contacts/changes?limit=2".to_string(),
        };
        let (status, page) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::OK, "changes page {uri}: {page}");
        let page_items = page["items"].as_array().unwrap();
        assert!(
            page_items.len() <= 2,
            "change page exceeded requested limit"
        );
        for item in page_items {
            items.push(item.clone());
        }
        pages += 1;
        if page["has_more"] == true {
            assert!(!page_items.is_empty());
            assert_eq!(
                page["next_cursor"].as_str(),
                page_items.last().unwrap()["change_seq"].as_str()
            );
            next = Some(
                page["next_cursor"]
                    .as_str()
                    .expect("next change cursor")
                    .to_string(),
            );
        } else {
            if let Some(last) = page_items.last() {
                assert_eq!(
                    page["next_cursor"].as_str(),
                    last["change_seq"].as_str(),
                    "non-empty terminal page must still provide its last cursor"
                );
            } else {
                assert!(page["next_cursor"].is_null());
            }
            break;
        }
        assert!(pages < 20, "changes pagination did not terminate");
    }

    assert!(
        pages > 1,
        "change feed must be exercised across multiple pages"
    );
    assert_eq!(items.len(), 7, "friend change event count: {items:?}");
    let expected_changes = [
        "insert", "insert", "update", "update", "delete", "delete", "insert",
    ];
    let expected_users = [b, c, b, b, c, b, b];
    for (index, item) in items.iter().enumerate() {
        assert_eq!(item["change"], expected_changes[index], "{item}");
        assert_eq!(snowflake_id(&item["user_id"]), expected_users[index]);
        if index == 2 {
            assert_eq!(item["remark"], "buddy");
        } else {
            assert!(item["remark"].is_null(), "{item}");
        }
        assert!(item["occurred_at"].is_string());
    }
    assert_eq!(
        items[2]["created_at"], items[0]["created_at"],
        "remark update must carry the friendship creation time"
    );
    assert_eq!(items[3]["created_at"], items[0]["created_at"]);
    assert_eq!(
        items[4]["created_at"], items[1]["created_at"],
        "friend delete must carry the removed friendship creation time"
    );
    assert_eq!(items[5]["created_at"], items[0]["created_at"]);
    let sequences: Vec<i64> = items
        .iter()
        .map(|item| item["change_seq"].as_str().unwrap().parse().unwrap())
        .collect();
    assert!(sequences.windows(2).all(|pair| pair[0] < pair[1]));
    let last_seq = items.last().unwrap()["change_seq"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(final_cursor, last_seq);

    let mut applied = snapshot_start_ids.clone();
    for item in &items {
        let seq: i64 = item["change_seq"].as_str().unwrap().parse().unwrap();
        if seq <= snapshot_start_seq {
            continue;
        }
        let target = snowflake_id(&item["user_id"]);
        match item["change"].as_str().unwrap() {
            "insert" => {
                assert!(!applied.contains(&target), "duplicate insert in feed");
                applied.push(target);
            }
            "update" => assert!(applied.contains(&target)),
            "delete" => {
                assert!(applied.contains(&target), "delete of unknown friend");
                applied.retain(|id| *id != target);
            }
            other => panic!("unexpected friend change: {other}"),
        }
    }
    applied.sort();
    assert_eq!(
        applied, final_friend_ids,
        "snapshot plus incremental feed must converge"
    );

    let (status, b_page) = call(
        &app,
        "GET",
        "/v1/contacts/changes?limit=100",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "B changes: {b_page}");
    let b_items = b_page["items"].as_array().unwrap();
    assert_eq!(b_items.len(), 3);
    for (index, expected_change) in ["insert", "delete", "insert"].iter().enumerate() {
        assert_eq!(b_items[index]["change"], *expected_change);
        assert_eq!(snowflake_id(&b_items[index]["user_id"]), a);
        assert!(b_items[index]["remark"].is_null());
    }
    assert_eq!(b_items[0]["created_at"], b_items[1]["created_at"]);
    let (status, c_page) = call(
        &app,
        "GET",
        "/v1/contacts/changes?limit=100",
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "C changes: {c_page}");
    let c_items = c_page["items"].as_array().unwrap();
    assert_eq!(c_items.len(), 2);
    assert_eq!(c_items[0]["change"], "insert");
    assert_eq!(c_items[1]["change"], "delete");
    assert_eq!(snowflake_id(&c_items[0]["user_id"]), a);
    assert_eq!(c_items[0]["created_at"], c_items[1]["created_at"]);

    let (status, exhausted) = call(
        &app,
        "GET",
        &format!("/v1/contacts/changes?cursor={last_seq}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(exhausted["items"].as_array().unwrap().is_empty());
    assert_eq!(exhausted["has_more"], false);
    assert!(exhausted["next_cursor"].is_null());

    for (uri, code) in [
        ("/v1/contacts/changes?cursor=not-a-number", "invalid_cursor"),
        ("/v1/contacts/changes?cursor=-1", "invalid_cursor"),
        ("/v1/contacts/changes?cursor=", "invalid_cursor"),
        (
            "/v1/contacts/changes?cursor=999999999999999999999999",
            "invalid_cursor",
        ),
        ("/v1/contacts/changes?limit=0", "invalid_request"),
        ("/v1/contacts/changes?limit=101", "invalid_request"),
        ("/v1/contacts/changes?unknown=1", "invalid_request"),
        ("/v1/contacts/changes?cursor=1&cursor=2", "invalid_request"),
    ] {
        let (status, body) = call(&app, "GET", uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
        assert_eq!(body["error"]["code"], code, "{uri}: {body}");
    }
    let (status, valid_after_failure) = call(
        &app,
        "GET",
        &format!("/v1/contacts/changes?cursor={snapshot_cursor}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(valid_after_failure["items"].as_array().unwrap().len(), 5);

    let broken_pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(StdDuration::from_secs(1))
        .connect_lazy(
            "postgres://syncwave_collaboration_runtime:offline@127.0.0.1:1/syncwave_collaboration",
        )
        .expect("lazy PostgreSQL URL");
    let broken_app = build_router_with_pool(broken_pool, test_generator(5012))
        .await
        .expect("real router assembly with unavailable PostgreSQL");
    let (status, failure_body) = call(
        &broken_app,
        "GET",
        "/v1/contacts/ids",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "database failure must not look like an empty friend set: {failure_body}"
    );
    assert_eq!(failure_body["error"]["code"], "dependency_unavailable");
    let (status, recovered) =
        call(&app, "GET", "/v1/contacts/ids", Some(&a_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(recovered["friend_ids"], final_ids["friend_ids"]);
    assert_eq!(recovered["snapshot_cursor"], final_cursor);

    let (restarted_app, restarted_deps) = test_app(5011).await;
    let (status, restarted_ids) = call(
        &restarted_app,
        "GET",
        "/v1/contacts/ids",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "restarted ids: {restarted_ids}");
    assert_eq!(restarted_ids["friend_ids"], json!([b.to_string()]));
    assert_eq!(restarted_ids["snapshot_cursor"], final_cursor);
    let (status, restarted_list) = call(
        &restarted_app,
        "GET",
        "/v1/contacts",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(friend_view_ids(&restarted_list), vec![b]);
    assert!(restarted_list["items"][0]["remark"].is_null());
    let (status, restarted_changes) = call(
        &restarted_app,
        "GET",
        &format!("/v1/contacts/changes?limit=100&cursor={snapshot_cursor}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        restarted_changes["items"].as_array().unwrap().len(),
        5,
        "restarted app must resume from the persisted snapshot cursor"
    );
    restarted_deps.close().await;
    deps.close().await;
}

#[tokio::test]
async fn block_semantics_are_atomic_private_and_history_preserving() {
    let (app, deps) = test_app(5004).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("ba").await;
    let (b, b_token) = identity_user("bb").await;
    let (c, c_token) = identity_user("bc").await;
    let (d, d_token) = identity_user("bd").await;
    let (e, e_token) = identity_user("be").await;

    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;

    // Existing direct and group history that a block must not modify.
    let (status, direct) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct: {direct}");
    let direct_id = snowflake_id(&direct["id"]);
    let (status, group) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Block history", "member_ids": [b, c]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "group: {group}");
    let group_id = snowflake_id(&group["id"]);
    let (status, first_ack) = send_message(&app, &b_token, direct_id, "bm1", "hello").await;
    assert_eq!(status, StatusCode::OK, "B message: {first_ack}");
    let first_message_id = snowflake_id(&first_ack["message_id"]);
    let (status, group_ack) = send_message(&app, &b_token, group_id, "bg1", "group hello").await;
    assert_eq!(status, StatusCode::OK, "B group message: {group_ack}");
    let (status, _) = send_message(&app, &a_token, group_id, "ag1", "owner group hello").await;
    assert_eq!(status, StatusCode::OK);

    // Private remarks both ways.
    for (token, target, remark) in [(&a_token, b, "buddy"), (&b_token, a, "pal")] {
        let (status, _) = call(
            &app,
            "PATCH",
            &format!("/v1/contacts/{target}"),
            Some(token.as_str()),
            &[],
            Some(json!({"remark": remark})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    // Blocking terminates a pending request where the blocker is the target.
    let (status, pending) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&c_token),
        &[],
        Some(json!({"target_id": b})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let pending_id = snowflake_id(&pending["request"]["id"]);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{c}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let pending_status: String =
        sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
            .bind(pending_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pending_status, "rejected");
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/contacts/blocks/{c}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let pending_after_unblock: String =
        sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
            .bind(pending_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        pending_after_unblock, "rejected",
        "unblock must not revive history"
    );

    // Blocking A/B: no Outbox or control event may be written by contact operations.
    let (outbox_before, control_before): (i64, i64) = sqlx::query_as(
        "SELECT \
           (SELECT count(*) FROM outbox_events \
             WHERE aggregate_id IN ($1, $2) \
                OR payload->>'room_id' IN ($3, $4) \
                OR payload->>'scope_id' IN ($3, $4)), \
           (SELECT count(*) FROM user_control_events WHERE user_id IN ($5, $6, $7))",
    )
    .bind(direct_id)
    .bind(group_id)
    .bind(direct_id.to_string())
    .bind(group_id.to_string())
    .bind(a)
    .bind(b)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (outbox_after, control_after): (i64, i64) = sqlx::query_as(
        "SELECT \
           (SELECT count(*) FROM outbox_events \
             WHERE aggregate_id IN ($1, $2) \
                OR payload->>'room_id' IN ($3, $4) \
                OR payload->>'scope_id' IN ($3, $4)), \
           (SELECT count(*) FROM user_control_events WHERE user_id IN ($5, $6, $7))",
    )
    .bind(direct_id)
    .bind(group_id)
    .bind(direct_id.to_string())
    .bind(group_id.to_string())
    .bind(a)
    .bind(b)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (outbox_before, control_before),
        (outbox_after, control_after)
    );
    let state: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2), \
          (SELECT count(*) FROM friendships WHERE user_low = $3 AND user_high = $4), \
          (SELECT count(*) FROM contact_remarks \
           WHERE (owner_id = $1 AND friend_id = $2) OR (owner_id = $2 AND friend_id = $1))",
    )
    .bind(a)
    .bind(b)
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, (1, 0, 0));
    let rooms_after: (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM rooms WHERE id = $1), \
          (SELECT count(*) FROM room_members WHERE room_id IN ($1, $2) AND left_at IS NULL)",
    )
    .bind(direct_id)
    .bind(group_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        rooms_after,
        (1, 5),
        "direct + group history must remain intact"
    );

    // A's own block list is visible; B is not told who blocked whom.
    let (_, sync_a) = sync_call(
        &app,
        &service_token,
        a,
        next_test_id(5020),
        next_test_id(5021),
        None,
        100,
    )
    .await;
    let blocks_a = sync_a["blocks"]["items"].as_array().unwrap();
    assert_eq!(blocks_a.len(), 1);
    assert_eq!(blocks_a[0]["user_id"], b.to_string());
    assert!(blocks_a[0]["created_at"].is_string());
    assert!(
        sync_a["contacts"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["user_id"] != b.to_string()),
        "blocked friend must disappear from contacts"
    );
    let (_, sync_b) = sync_call(
        &app,
        &service_token,
        b,
        next_test_id(5022),
        next_test_id(5023),
        None,
        100,
    )
    .await;
    assert!(sync_b["blocks"]["items"].as_array().unwrap().is_empty());
    assert!(sync_b["contacts"]["items"].as_array().unwrap().is_empty());

    // Generic unavailability: both directions reveal nothing about the block.
    for token in [&a_token, &b_token] {
        let target = if token == &a_token { b } else { a };
        let (status, body) = call(
            &app,
            "POST",
            "/v1/contacts/requests",
            Some(token.as_str()),
            &[],
            Some(json!({"target_id": target})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "friend_request_unavailable");
        assert!(!body.to_string().contains("blocked"));
    }
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": "still?"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "friendship_required");

    // Existing direct history stays readable and old ACKs keep priority.
    let (status, _) = send_message(&app, &b_token, direct_id, "bm2", "new key").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_status, new_body) = send_message(&app, &b_token, direct_id, "bm2", "new key").await;
    assert_eq!(new_body["error"]["code"], "friendship_required");
    let messages_for_room: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM messages WHERE room_id = $1), \
                (SELECT count(*) FROM room_events WHERE room_id = $1), \
                (SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'message.created')",
    )
    .bind(direct_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(messages_for_room, (1, 1, 1));
    let (status, replay) = send_message(&app, &b_token, direct_id, "bm1", "hello").await;
    assert_eq!(status, StatusCode::OK, "old ACK: {replay}");
    assert_eq!(snowflake_id(&replay["message_id"]), first_message_id);
    assert_eq!(replay["room_seq"], 1);
    let (status, body) = send_message(&app, &b_token, direct_id, "bm1", "different").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "message_conflict");
    let (status, history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct_id}/messages"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history["items"].as_array().unwrap().len(), 1);
    // Group membership and group sending do not depend on friendship.
    let (status, _) = send_message(&app, &b_token, group_id, "bg2", "still in group").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, existing) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&b_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [a]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "existing direct pair stays openable: {existing}"
    );
    assert_eq!(snowflake_id(&existing["id"]), direct_id);

    // Repeat block is idempotent; unblock does not restore the relationship.
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let blocks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2",
    )
    .bind(a)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(blocks, 1);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let after_unblock: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2), \
          (SELECT count(*) FROM friendships WHERE user_low = $3 AND user_high = $4), \
          (SELECT count(*) FROM contact_remarks \
           WHERE (owner_id = $1 AND friend_id = $2) OR (owner_id = $2 AND friend_id = $1))",
    )
    .bind(a)
    .bind(b)
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(after_unblock, (0, 0, 0));
    let (status, restored) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&b_token),
        &[],
        Some(json!({"target_id": a})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "request after unblock: {restored}"
    );
    let restored_id = snowflake_id(&restored["request"]["id"]);
    let (status, accepted) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{restored_id}/accept"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(accepted["friendship_created"], true);
    let (status, new_ack) = send_message(&app, &b_token, direct_id, "bm3", "back again").await;
    assert_eq!(status, StatusCode::OK, "new key after re-friend: {new_ack}");
    assert_eq!(new_ack["room_seq"], 2);

    // Non-friends cannot create a new direct room; no rows or events are written.
    let pair_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_pairs WHERE user_low = $1 AND user_high = $2",
    )
    .bind(d.min(e))
    .bind(d.max(e))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pair_count, 0);
    let rooms_before: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms")
        .fetch_one(&pool)
        .await
        .unwrap();
    let (status, body) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&d_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [e]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "friendship_required");
    let rooms_after_failed: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rooms_before, rooms_after_failed);
    make_friends(&app, &d_token, &e_token, e).await;
    let (status, direct_de) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&d_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [e]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "direct after friendship: {direct_de}"
    );
    let _ = (d_token, e_token);

    // Concurrent accept vs block on the same pair linearizes with no half state.
    let (df, df_token) = identity_user("bd1").await;
    let (ef, ef_token) = identity_user("bd2").await;
    let (status, pending) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&df_token),
        &[],
        Some(json!({"target_id": ef})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let pending_id = snowflake_id(&pending["request"]["id"]);
    let accept_uri = format!("/v1/contacts/requests/{pending_id}/accept");
    let block_uri = format!("/v1/contacts/blocks/{ef}");
    let accept_future = call(&app, "POST", &accept_uri, Some(&ef_token), &[], None);
    let block_future = call(&app, "PUT", &block_uri, Some(&df_token), &[], None);
    let ((accept_status, accept_body), (block_status, _)) =
        tokio::join!(accept_future, block_future);
    assert_eq!(block_status, StatusCode::NO_CONTENT);
    match accept_status {
        StatusCode::OK => {
            assert_eq!(accept_body["friendship_created"], true);
        }
        StatusCode::CONFLICT => {
            assert_eq!(accept_body["error"]["code"], "contact_request_conflict");
        }
        other => panic!("unexpected accept status in block race: {other}: {accept_body}"),
    }
    let race_state: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2), \
          (SELECT count(*) FROM user_blocks WHERE owner_id = $3 AND blocked_id = $4), \
          (SELECT count(*) FROM friend_requests WHERE status = 'pending' \
           AND LEAST(requester_id, target_id) = $1 AND GREATEST(requester_id, target_id) = $2)",
    )
    .bind(df.min(ef))
    .bind(df.max(ef))
    .bind(df)
    .bind(ef)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(race_state, (0, 1, 0));

    // Concurrent identical accepts are idempotent.
    let (_hf, hf_token) = identity_user("bd3").await;
    let (if_, if_token) = identity_user("bd4").await;
    let (status, pending) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&hf_token),
        &[],
        Some(json!({"target_id": if_})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let pending_id = snowflake_id(&pending["request"]["id"]);
    let accept_uri = format!("/v1/contacts/requests/{pending_id}/accept");
    let accept_one = call(&app, "POST", &accept_uri, Some(&if_token), &[], None);
    let accept_two = call(&app, "POST", &accept_uri, Some(&if_token), &[], None);
    let ((s1, b1), (s2, b2)) = tokio::join!(accept_one, accept_two);
    assert_eq!(s1, StatusCode::OK, "accept one: {b1}");
    assert_eq!(s2, StatusCode::OK, "accept two: {b2}");
    let created_flags = [
        b1["friendship_created"].as_bool().unwrap(),
        b2["friendship_created"].as_bool().unwrap(),
    ];
    assert_eq!(
        created_flags.iter().filter(|flag| **flag).count(),
        1,
        "exactly one accept creates the friendship"
    );

    // Concurrent reverse requests collapse to one friendship and no pending rows.
    let (jf, jf_token) = identity_user("bd5").await;
    let (kf, kf_token) = identity_user("bd6").await;
    let reverse_one_uri = "/v1/contacts/requests";
    let reverse_two_uri = "/v1/contacts/requests";
    let reverse_one_body = Some(json!({"target_id": kf}));
    let reverse_two_body = Some(json!({"target_id": jf}));
    let request_one = call(
        &app,
        "POST",
        reverse_one_uri,
        Some(&jf_token),
        &[],
        reverse_one_body,
    );
    let request_two = call(
        &app,
        "POST",
        reverse_two_uri,
        Some(&kf_token),
        &[],
        reverse_two_body,
    );
    let ((s1, b1), (s2, b2)) = tokio::join!(request_one, request_two);
    let statuses = [s1, s2];
    assert!(
        statuses.contains(&StatusCode::CREATED) && statuses.contains(&StatusCode::OK),
        "concurrent reverse requests: {s1}/{s2} {b1} {b2}"
    );
    let reverse_state: (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2), \
          (SELECT count(*) FROM friend_requests WHERE status = 'pending' \
           AND LEAST(requester_id, target_id) = $1 AND GREATEST(requester_id, target_id) = $2)",
    )
    .bind(jf.min(kf))
    .bind(jf.max(kf))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reverse_state, (1, 0));
    let _ = (b1, b2);
    deps.close().await;
}

#[tokio::test]
async fn block_reads_events_privacy_and_unblock_are_real() {
    let (app, deps) = test_app(5012).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("ma").await;
    let (b, b_token) = identity_user("mb").await;
    let (d, _d_token) = identity_user("md").await;
    let (e, e_token) = identity_user("me").await;
    let (f, _f_token) = identity_user("mf").await;
    let missing = next_test_id(5014);

    let (status, _) = call(&app, "GET", "/v1/contacts/blocks", None, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "GET",
        "/v1/contacts/blocks",
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    for (method, uri, code) in [
        (
            "GET",
            "/v1/contacts/blocks?limit=0".to_string(),
            "invalid_request",
        ),
        (
            "GET",
            "/v1/contacts/blocks?cursor=not-hex".to_string(),
            "invalid_cursor",
        ),
        (
            "GET",
            "/v1/contacts/blocks?offset=1".to_string(),
            "invalid_request",
        ),
        (
            "GET",
            "/v1/contacts/blocks/ids?extra=1".to_string(),
            "invalid_request",
        ),
        (
            "GET",
            format!("/v1/contacts/blocks/ids?owner_user_id={a}"),
            "invalid_request",
        ),
        (
            "GET",
            "/v1/contacts/blocks/changes?cursor=not-a-seq".to_string(),
            "invalid_cursor",
        ),
        (
            "GET",
            "/v1/contacts/blocks/changes?limit=0".to_string(),
            "invalid_request",
        ),
        (
            "GET",
            "/v1/contacts/blocks/changes?unknown=1".to_string(),
            "invalid_request",
        ),
        (
            "GET",
            format!("/v1/contacts/blocks/{b}?extra=1"),
            "invalid_request",
        ),
        (
            "PUT",
            format!("/v1/contacts/blocks/{b}?extra=1"),
            "invalid_request",
        ),
        (
            "DELETE",
            format!("/v1/contacts/blocks/{b}?extra=1"),
            "invalid_request",
        ),
    ] {
        let (status, error) = call(&app, method, &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{method} {uri}: {error}");
        assert_eq!(error["error"]["code"], code, "{method} {uri}: {error}");
    }
    let (status, get_before) = call(
        &app,
        "GET",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(get_before["error"]["code"], "block_not_found");
    let (status, self_block) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{a}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(self_block["error"]["code"], "invalid_request");
    let (status, missing_block) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{missing}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing_block["error"]["code"], "user_not_found");

    make_friends(&app, &a_token, &b_token, b).await;
    for (token, target, remark) in [(&a_token, b, "buddy"), (&b_token, a, "pal")] {
        let (status, _) = call(
            &app,
            "PATCH",
            &format!("/v1/contacts/{target}"),
            Some(token.as_str()),
            &[],
            Some(json!({"remark": remark})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, direct) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct: {direct}");
    let direct_id = snowflake_id(&direct["id"]);
    let (status, group) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Block read history", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "group: {group}");
    let group_id = snowflake_id(&group["id"]);
    let (status, a_to_d) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": d})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let a_to_d_id = snowflake_id(&a_to_d["request"]["id"]);
    let (status, e_to_a) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&e_token),
        &[],
        Some(json!({"target_id": a})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let e_to_a_id = snowflake_id(&e_to_a["request"]["id"]);

    let a_version_before = relationship_version(&pool, a).await;
    let b_version_before = relationship_version(&pool, b).await;
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        relationship_version(&pool, a).await,
        a_version_before + 2,
        "block insert + friend delete must advance the owner version by two"
    );
    assert_eq!(
        relationship_version(&pool, b).await,
        b_version_before + 1,
        "the blocked friend only receives the friend delete event"
    );
    assert_eq!(
        relationship_event_count(&pool, a, b, "block", "insert").await,
        1
    );
    assert_eq!(
        relationship_event_count(&pool, a, b, "friend", "delete").await,
        1
    );
    assert_eq!(
        relationship_event_count(&pool, b, a, "friend", "delete").await,
        1
    );
    assert_eq!(
        relationship_event_count(&pool, b, a, "block", "insert").await,
        0
    );
    let block_version_after_first = relationship_version(&pool, a).await;
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        relationship_version(&pool, a).await,
        block_version_after_first,
        "repeated block must not create an event or version increment"
    );
    assert_eq!(
        relationship_event_count(&pool, a, b, "block", "insert").await,
        1
    );
    let removed: (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2), \
          (SELECT count(*) FROM contact_remarks \
           WHERE (owner_id = $3 AND friend_id = $4) OR (owner_id = $4 AND friend_id = $3))",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .bind(a)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(removed, (0, 0));
    let rooms_after_block: (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM rooms WHERE id = $1), \
          (SELECT count(*) FROM room_members WHERE room_id IN ($1, $2) AND left_at IS NULL)",
    )
    .bind(direct_id)
    .bind(group_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        rooms_after_block,
        (1, 4),
        "rooms and members must survive a block"
    );
    let (status, history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct_id}/messages"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "blocked member keeps room history access: {history}"
    );
    let (status, blocked_send) =
        send_message(&app, &b_token, direct_id, "blocked-message", "blocked").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(blocked_send["error"]["code"], "friendship_required");
    let direct_side_effects: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM messages WHERE room_id = $1), \
          (SELECT count(*) FROM room_events WHERE room_id = $1), \
          (SELECT count(*) FROM outbox_events \
           WHERE aggregate_id = $1 AND event_type = 'message.created')",
    )
    .bind(direct_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        direct_side_effects,
        (0, 0, 0),
        "blocked new direct message must not persist or emit side effects"
    );

    for (target, expected_version_after) in [
        (d, a_version_before + 3),
        (e, a_version_before + 4),
        (f, a_version_before + 5),
    ] {
        let (status, _) = call(
            &app,
            "PUT",
            &format!("/v1/contacts/blocks/{target}"),
            Some(&a_token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(relationship_version(&pool, a).await, expected_version_after);
    }
    let a_to_d_status: String =
        sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
            .bind(a_to_d_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(a_to_d_status, "cancelled");
    let e_to_a_status: String =
        sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
            .bind(e_to_a_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(e_to_a_status, "rejected");

    let (status, block_list) = call(
        &app,
        "GET",
        "/v1/contacts/blocks",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "block list: {block_list}");
    let list_items = block_list["items"].as_array().unwrap();
    assert_eq!(list_items.len(), 4);
    for item in list_items {
        let object = item.as_object().expect("block view object");
        assert_eq!(object.len(), 2);
        assert!(object.contains_key("user_id"));
        assert!(object.contains_key("created_at"));
    }
    let db_order: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT blocked_id FROM user_blocks WHERE owner_id = $1 \
         ORDER BY created_at DESC, blocked_id DESC",
    )
    .bind(a)
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut paged_ids = Vec::new();
    let mut next: Option<String> = None;
    let mut pages = 0;
    loop {
        let uri = match &next {
            Some(cursor) => format!("/v1/contacts/blocks?limit=2&cursor={cursor}"),
            None => "/v1/contacts/blocks?limit=2".to_string(),
        };
        let (status, page) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::OK, "block page {uri}: {page}");
        let ids = block_view_ids(&page);
        assert!(ids.len() <= 2);
        paged_ids.extend(ids.iter().copied());
        pages += 1;
        if page["has_more"] == true {
            assert!(!ids.is_empty());
            next = Some(
                page["next_cursor"]
                    .as_str()
                    .expect("block next cursor")
                    .to_string(),
            );
        } else {
            assert!(page["next_cursor"].is_null());
            break;
        }
        assert!(pages < 5, "block pagination did not terminate");
    }
    assert_eq!(pages, 2);
    assert_eq!(paged_ids, db_order);

    let mut expected_blocks = vec![b, d, e, f];
    expected_blocks.sort_unstable();
    let (status, block_ids) = call(
        &app,
        "GET",
        "/v1/contacts/blocks/ids",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        block_ids["blocked_user_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(snowflake_id)
            .collect::<Vec<_>>(),
        expected_blocks
    );
    assert_eq!(
        block_ids["snapshot_cursor"],
        relationship_version(&pool, a).await.to_string()
    );
    let block_snapshot_cursor = block_ids["snapshot_cursor"].as_str().unwrap().to_string();

    for target in [b, d, e, f] {
        let (status, block) = call(
            &app,
            "GET",
            &format!("/v1/contacts/blocks/{target}"),
            Some(&a_token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "get block {target}: {block}");
        assert_eq!(block["user_id"], target.to_string());
        assert!(block["created_at"].is_string());
    }
    let (status, b_blocks) = call(
        &app,
        "GET",
        "/v1/contacts/blocks",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(b_blocks["items"].as_array().unwrap().is_empty());
    let (status, b_block_a) = call(
        &app,
        "GET",
        &format!("/v1/contacts/blocks/{a}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(b_block_a["error"]["code"], "block_not_found");
    let (status, b_block_ids) = call(
        &app,
        "GET",
        "/v1/contacts/blocks/ids",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(b_block_ids["blocked_user_ids"]
        .as_array()
        .unwrap()
        .is_empty());
    let (status, b_block_changes) = call(
        &app,
        "GET",
        "/v1/contacts/blocks/changes",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(b_block_changes["items"].as_array().unwrap().is_empty());
    let (status, blocked_request) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&b_token),
        &[],
        Some(json!({"target_id": a})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        blocked_request["error"]["code"],
        "friend_request_unavailable"
    );
    assert!(!blocked_request.to_string().contains("block"));
    let pending_after_block: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests WHERE status = 'pending' \
         AND LEAST(requester_id, target_id) = $1 AND GREATEST(requester_id, target_id) = $2",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_after_block, 0);

    let mut insert_events = Vec::new();
    let mut changes_next: Option<String> = None;
    let mut change_pages = 0;
    loop {
        let uri = match &changes_next {
            Some(cursor) => {
                format!("/v1/contacts/blocks/changes?limit=1&cursor={cursor}")
            }
            None => "/v1/contacts/blocks/changes?limit=1".to_string(),
        };
        let (status, page) = call(&app, "GET", &uri, Some(&a_token), &[], None).await;
        assert_eq!(status, StatusCode::OK, "block changes {uri}: {page}");
        let items = page["items"].as_array().unwrap();
        assert!(items.len() <= 1);
        for item in items {
            assert_eq!(item["change"], "insert");
            insert_events.push(item.clone());
        }
        change_pages += 1;
        if page["has_more"] == true {
            changes_next = Some(
                page["next_cursor"]
                    .as_str()
                    .expect("block changes next cursor")
                    .to_string(),
            );
        } else {
            if let Some(last) = items.last() {
                assert_eq!(page["next_cursor"], last["change_seq"]);
            } else {
                assert!(page["next_cursor"].is_null());
            }
            break;
        }
        assert!(
            change_pages < 10,
            "block changes pagination did not terminate"
        );
    }
    assert_eq!(change_pages, 4);
    assert_eq!(insert_events.len(), 4);
    let (status, block_list_for_created) = call(
        &app,
        "GET",
        "/v1/contacts/blocks",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let block_created = |target: SnowflakeId| -> String {
        block_list_for_created["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["user_id"] == target.to_string())
            .expect("block in list")["created_at"]
            .as_str()
            .unwrap()
            .to_string()
    };
    for event in &insert_events {
        let target = snowflake_id(&event["user_id"]);
        assert_eq!(event["created_at"], block_created(target));
    }

    let b_block_after = call(
        &app,
        "DELETE",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(b_block_after.0, StatusCode::NO_CONTENT);
    let a_version_after_b_unblock = relationship_version(&pool, a).await;
    assert_eq!(a_version_after_b_unblock, a_version_before + 6);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/contacts/blocks/{b}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        relationship_version(&pool, a).await,
        a_version_after_b_unblock
    );
    let (status, new_request) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&b_token),
        &[],
        Some(json!({"target_id": a})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "post-unblock request: {new_request}"
    );
    let b_new_request_id = snowflake_id(&new_request["request"]["id"]);

    for target in [d, e, f] {
        let (status, _) = call(
            &app,
            "DELETE",
            &format!("/v1/contacts/blocks/{target}"),
            Some(&a_token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    assert_eq!(relationship_version(&pool, a).await, a_version_before + 9);
    let d_status: String = sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
        .bind(a_to_d_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(d_status, "cancelled");
    let e_status: String = sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
        .bind(e_to_a_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(e_status, "rejected");
    let (ab_friendship_after_unblock, ab_remarks_after_unblock): (i64, i64) = sqlx::query_as(
        "SELECT \
              (SELECT count(*) FROM friendships \
               WHERE user_low = $1 AND user_high = $2), \
              (SELECT count(*) FROM contact_remarks \
               WHERE (owner_id = $3 AND friend_id = $4) \
                  OR (owner_id = $4 AND friend_id = $3))",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .bind(a)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (ab_friendship_after_unblock, ab_remarks_after_unblock),
        (0, 0),
        "unblocking must not restore friendship or remarks"
    );
    let (status, empty_list) = call(
        &app,
        "GET",
        "/v1/contacts/blocks",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty_list["items"].as_array().unwrap().is_empty());
    let (status, empty_ids) = call(
        &app,
        "GET",
        "/v1/contacts/blocks/ids",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty_ids["blocked_user_ids"].as_array().unwrap().is_empty());
    let (status, all_changes) = call(
        &app,
        "GET",
        "/v1/contacts/blocks/changes?limit=100",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "block changes: {all_changes}");
    let all_items = all_changes["items"].as_array().unwrap();
    assert_eq!(all_items.len(), 8);
    let all_sequences: Vec<i64> = all_items
        .iter()
        .map(|item| item["change_seq"].as_str().unwrap().parse().unwrap())
        .collect();
    assert!(
        all_sequences.windows(2).all(|pair| pair[0] < pair[1]),
        "block changes must be ordered by numeric change_seq: {all_sequences:?}"
    );
    let delete_events: Vec<&Value> = all_items
        .iter()
        .filter(|item| item["change"] == "delete")
        .collect();
    assert_eq!(delete_events.len(), 4);
    for target in [b, d, e, f] {
        let event = delete_events
            .iter()
            .find(|item| item["user_id"] == target.to_string())
            .expect("block delete event");
        assert_eq!(event["created_at"], block_created(target));
    }
    let (status, snapshot_deletes) = call(
        &app,
        "GET",
        &format!("/v1/contacts/blocks/changes?cursor={block_snapshot_cursor}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let snapshot_items = snapshot_deletes["items"].as_array().unwrap();
    assert_eq!(snapshot_items.len(), 4);
    assert!(snapshot_items.iter().all(|item| item["change"] == "delete"));
    let final_cursor = all_items.last().unwrap()["change_seq"].as_str().unwrap();
    let (status, exhausted) = call(
        &app,
        "GET",
        &format!("/v1/contacts/blocks/changes?cursor={final_cursor}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        exhausted["items"].as_array().unwrap().is_empty(),
        "unexpected extra block changes after cursor {final_cursor}: {exhausted}"
    );
    assert!(exhausted["next_cursor"].is_null());

    let (status, accepted) = call(
        &app,
        "POST",
        &format!("/v1/contacts/requests/{b_new_request_id}/accept"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept after unblock: {accepted}");
    assert_eq!(accepted["friendship_created"], true);
    let (status, friend_changes) = call(
        &app,
        "GET",
        "/v1/contacts/changes?limit=100",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let friend_items = friend_changes["items"].as_array().unwrap();
    let friend_sequences: Vec<i64> = friend_items
        .iter()
        .map(|item| item["change_seq"].as_str().unwrap().parse().unwrap())
        .collect();
    assert!(
        friend_sequences.windows(2).all(|pair| pair[0] < pair[1]),
        "friend changes must be ordered by numeric change_seq: {friend_sequences:?}"
    );
    assert!(
        friend_sequences.iter().any(|sequence| *sequence >= 10),
        "the rerun must exercise two-digit change sequences: {friend_sequences:?}"
    );
    assert_eq!(friend_items.last().unwrap()["change"], "insert");
    assert_eq!(friend_items.last().unwrap()["user_id"], b.to_string());

    let broken_pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(StdDuration::from_secs(1))
        .connect_lazy(
            "postgres://syncwave_collaboration_runtime:offline@127.0.0.1:1/syncwave_collaboration",
        )
        .expect("lazy PostgreSQL URL");
    let broken_app = build_router_with_pool(broken_pool, test_generator(5015))
        .await
        .expect("real router assembly with unavailable PostgreSQL");
    let (status, failure_body) = call(
        &broken_app,
        "GET",
        "/v1/contacts/blocks/ids",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "database failure must not look like an empty block set: {failure_body}"
    );
    assert_eq!(failure_body["error"]["code"], "dependency_unavailable");
    let (status, recovered_blocks) = call(
        &app,
        "GET",
        "/v1/contacts/blocks/ids",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(recovered_blocks["blocked_user_ids"]
        .as_array()
        .unwrap()
        .is_empty());

    let _ = (b_token, e_token);
    deps.close().await;
}

#[tokio::test]
async fn block_concurrent_transitions_and_event_consistency_are_real() {
    let (app, deps) = test_app(5013).await;
    let pool = db().await;
    let (a, a_token) = identity_user("na").await;
    let (b, b_token) = identity_user("nb").await;
    let (c, c_token) = identity_user("nc").await;
    let (d, d_token) = identity_user("nd").await;
    let (e, e_token) = identity_user("ne").await;
    let (f, f_token) = identity_user("nf").await;
    let (g, g_token) = identity_user("ng").await;
    let (h, _h_token) = identity_user("nh").await;

    let (status, ab_request) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": b})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "A/B pending: {ab_request}");
    let ab_request_id = snowflake_id(&ab_request["request"]["id"]);
    make_friends(&app, &c_token, &d_token, d).await;
    for (token, target, remark) in [(&c_token, d, "cd-remark"), (&d_token, c, "dc-remark")] {
        let (status, _) = call(
            &app,
            "PATCH",
            &format!("/v1/contacts/{target}"),
            Some(token.as_str()),
            &[],
            Some(json!({"remark": remark})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    let block_ab = {
        let app = app.clone();
        let token = a_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "PUT",
                &format!("/v1/contacts/blocks/{b}"),
                Some(&token),
                &[],
                None,
            )
            .await
        })
    };
    let accept_ab = {
        let app = app.clone();
        let token = b_token.clone();
        let path = format!("/v1/contacts/requests/{ab_request_id}/accept");
        tokio::spawn(async move { call(&app, "POST", &path, Some(&token), &[], None).await })
    };
    let (block_ab_result, accept_ab_result) =
        tokio::time::timeout(StdDuration::from_secs(20), async {
            tokio::join!(block_ab, accept_ab)
        })
        .await
        .expect("A/B block/accept race must not deadlock");
    let (block_ab_status, block_ab_body) = block_ab_result.expect("A/B block task");
    let (accept_ab_status, accept_ab_body) = accept_ab_result.expect("A/B accept task");
    assert_eq!(
        block_ab_status,
        StatusCode::NO_CONTENT,
        "A/B block: {block_ab_body}"
    );
    assert!(
        accept_ab_status == StatusCode::OK || accept_ab_status == StatusCode::CONFLICT,
        "A/B accept outcome: {accept_ab_status} {accept_ab_body}"
    );
    let ab_final_status: String =
        sqlx::query_scalar("SELECT status FROM friend_requests WHERE id = $1")
            .bind(ab_request_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let ab_friend_inserts = relationship_event_count(&pool, a, b, "friend", "insert").await;
    let ab_friend_deletes = relationship_event_count(&pool, a, b, "friend", "delete").await;
    let ab_friendship: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2",
    )
    .bind(a.min(b))
    .bind(a.max(b))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ab_friendship, 0);
    let ab_blocks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2",
    )
    .bind(a)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ab_blocks, 1);
    assert_eq!(
        relationship_event_count(&pool, a, b, "block", "insert").await,
        1
    );
    assert_eq!(
        relationship_event_count(&pool, b, a, "block", "insert").await,
        0
    );
    if accept_ab_status == StatusCode::OK {
        assert_eq!(ab_final_status, "accepted");
        assert_eq!(ab_friend_inserts, 1);
        assert_eq!(ab_friend_deletes, 1);
    } else {
        assert_eq!(ab_final_status, "cancelled");
        assert_eq!(ab_friend_inserts, 0);
        assert_eq!(ab_friend_deletes, 0);
    }

    let block_cd = {
        let app = app.clone();
        let token = c_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "PUT",
                &format!("/v1/contacts/blocks/{d}"),
                Some(&token),
                &[],
                None,
            )
            .await
        })
    };
    let remove_cd = {
        let app = app.clone();
        let token = c_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "DELETE",
                &format!("/v1/contacts/{d}"),
                Some(&token),
                &[],
                None,
            )
            .await
        })
    };
    let (block_cd_result, remove_cd_result) =
        tokio::time::timeout(StdDuration::from_secs(20), async {
            tokio::join!(block_cd, remove_cd)
        })
        .await
        .expect("C/D block/remove race must not deadlock");
    let (block_cd_status, block_cd_body) = block_cd_result.expect("C/D block task");
    let (remove_cd_status, remove_cd_body) = remove_cd_result.expect("C/D remove task");
    assert_eq!(
        block_cd_status,
        StatusCode::NO_CONTENT,
        "C/D block: {block_cd_body}"
    );
    assert_eq!(
        remove_cd_status,
        StatusCode::NO_CONTENT,
        "C/D remove: {remove_cd_body}"
    );
    let cd_state: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM friendships WHERE user_low = $1 AND user_high = $2), \
          (SELECT count(*) FROM user_blocks WHERE owner_id = $3 AND blocked_id = $4), \
          (SELECT count(*) FROM contact_remarks \
           WHERE (owner_id = $3 AND friend_id = $4) OR (owner_id = $4 AND friend_id = $3))",
    )
    .bind(c.min(d))
    .bind(c.max(d))
    .bind(c)
    .bind(d)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cd_state, (0, 1, 0));
    assert_eq!(
        relationship_event_count(&pool, c, d, "friend", "delete").await,
        1
    );
    assert_eq!(
        relationship_event_count(&pool, d, c, "friend", "delete").await,
        1
    );
    assert_eq!(
        relationship_event_count(&pool, c, d, "block", "insert").await,
        1
    );

    let block_ef = {
        let app = app.clone();
        let token = e_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "PUT",
                &format!("/v1/contacts/blocks/{f}"),
                Some(&token),
                &[],
                None,
            )
            .await
        })
    };
    let request_fe = {
        let app = app.clone();
        let token = f_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "POST",
                "/v1/contacts/requests",
                Some(&token),
                &[],
                Some(json!({"target_id": e})),
            )
            .await
        })
    };
    let (block_ef_result, request_fe_result) =
        tokio::time::timeout(StdDuration::from_secs(20), async {
            tokio::join!(block_ef, request_fe)
        })
        .await
        .expect("E/F block/request race must not deadlock");
    let (block_ef_status, block_ef_body) = block_ef_result.expect("E/F block task");
    let (request_fe_status, request_fe_body) = request_fe_result.expect("F/E request task");
    assert_eq!(
        block_ef_status,
        StatusCode::NO_CONTENT,
        "E/F block: {block_ef_body}"
    );
    assert!(
        request_fe_status == StatusCode::CREATED || request_fe_status == StatusCode::FORBIDDEN,
        "F/E request outcome: {request_fe_status} {request_fe_body}"
    );
    let ef_pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests WHERE status = 'pending' \
         AND LEAST(requester_id, target_id) = $1 AND GREATEST(requester_id, target_id) = $2",
    )
    .bind(e.min(f))
    .bind(e.max(f))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ef_pending, 0);
    let ef_requests: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests \
         WHERE LEAST(requester_id, target_id) = $1 AND GREATEST(requester_id, target_id) = $2",
    )
    .bind(e.min(f))
    .bind(e.max(f))
    .fetch_one(&pool)
    .await
    .unwrap();
    if request_fe_status == StatusCode::CREATED {
        assert_eq!(ef_requests, 1);
        let status: String = sqlx::query_scalar(
            "SELECT status FROM friend_requests \
             WHERE LEAST(requester_id, target_id) = $1 AND GREATEST(requester_id, target_id) = $2",
        )
        .bind(e.min(f))
        .bind(e.max(f))
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(status, "rejected");
    } else {
        assert_eq!(ef_requests, 0);
    }
    assert_eq!(
        relationship_event_count(&pool, e, f, "block", "insert").await,
        1
    );
    assert_eq!(
        relationship_event_count(&pool, f, e, "block", "insert").await,
        0
    );

    let block_gh = {
        let app = app.clone();
        let token = g_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "PUT",
                &format!("/v1/contacts/blocks/{h}"),
                Some(&token),
                &[],
                None,
            )
            .await
        })
    };
    let unblock_gh = {
        let app = app.clone();
        let token = g_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "DELETE",
                &format!("/v1/contacts/blocks/{h}"),
                Some(&token),
                &[],
                None,
            )
            .await
        })
    };
    let (block_gh_result, unblock_gh_result) =
        tokio::time::timeout(StdDuration::from_secs(20), async {
            tokio::join!(block_gh, unblock_gh)
        })
        .await
        .expect("G/H block/unblock race must not deadlock");
    let (block_gh_status, block_gh_body) = block_gh_result.expect("G/H block task");
    let (unblock_gh_status, unblock_gh_body) = unblock_gh_result.expect("G/H unblock task");
    assert_eq!(
        block_gh_status,
        StatusCode::NO_CONTENT,
        "G/H block: {block_gh_body}"
    );
    assert_eq!(
        unblock_gh_status,
        StatusCode::NO_CONTENT,
        "G/H unblock: {unblock_gh_body}"
    );
    let gh_blocks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2",
    )
    .bind(g)
    .bind(h)
    .fetch_one(&pool)
    .await
    .unwrap();
    let gh_inserts = relationship_event_count(&pool, g, h, "block", "insert").await;
    let gh_deletes = relationship_event_count(&pool, g, h, "block", "delete").await;
    assert_eq!(gh_inserts, 1);
    if gh_blocks == 1 {
        assert_eq!(gh_deletes, 0);
        assert_eq!(relationship_version(&pool, g).await, 1);
    } else {
        assert_eq!(gh_blocks, 0);
        assert_eq!(gh_deletes, 1);
        assert_eq!(relationship_version(&pool, g).await, 2);
    }

    deps.close().await;
}
