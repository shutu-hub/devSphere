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
            "device": {"name": "Pin integration", "platform": "test"}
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

async fn identity_user_with_second_session(prefix: &str) -> (SnowflakeId, String, String) {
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
    let first_login = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "Settings integration web", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
    assert_eq!(first_login.status(), reqwest::StatusCode::OK);
    let first_body: Value = first_login.json().await.unwrap();
    let user_id = first_body["user"]["id"]
        .as_str()
        .expect("snowflake user id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake user id");
    let first = first_body["access_token"].as_str().unwrap().to_string();

    let second_login = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "Settings integration win32", "platform": "win32"}
        }))
        .send()
        .await
        .expect("real Identity second login");
    assert_eq!(second_login.status(), reqwest::StatusCode::OK);
    let second_body: Value = second_login.json().await.unwrap();
    let second = second_body["access_token"].as_str().unwrap().to_string();
    (user_id, first, second)
}

async fn changed_event_count(pool: &PgPool, user_id: SnowflakeId, room_id: SnowflakeId) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events \
         WHERE user_id = $1 AND room_id = $2 AND event_type = 'conversation.changed'",
    )
    .bind(user_id)
    .bind(room_id)
    .fetch_one(pool)
    .await
    .expect("count conversation.changed events")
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

async fn create_group(app: &Router, token: &str, members: &[SnowflakeId]) -> SnowflakeId {
    let (status, body) = call(
        app,
        "POST",
        "/v1/rooms",
        Some(token),
        &[],
        Some(json!({
            "type": "group",
            "name": format!("Pin test {}", next_test_id(5099)),
            "member_ids": members
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create group: {body}");
    snowflake_id(&body["id"])
}

async fn pin(app: &Router, token: &str, room_id: SnowflakeId, pinned: bool) -> (StatusCode, Value) {
    call(
        app,
        "PATCH",
        &format!("/v1/conversations/{room_id}"),
        Some(token),
        &[],
        Some(json!({"pinned": pinned})),
    )
    .await
}

async fn sync_rooms(
    app: &Router,
    service_token: &str,
    user: SnowflakeId,
    device: SnowflakeId,
    session: SnowflakeId,
) -> Value {
    let user_text = user.to_string();
    let device_text = device.to_string();
    let session_text = session.to_string();
    let (status, page) = call(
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
    .await;
    assert_eq!(status, StatusCode::OK, "sync: {page}");
    page
}

async fn concurrent_pin(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    count: usize,
    pinned_for: impl Fn(usize) -> bool + Send + Sync + 'static,
) -> Vec<(StatusCode, Value)> {
    let mut handles = Vec::new();
    for index in 0..count {
        let app = app.clone();
        let token = token.to_string();
        let uri = format!("/v1/conversations/{room_id}");
        let pinned = pinned_for(index);
        handles.push(tokio::spawn(async move {
            call(
                &app,
                "PATCH",
                &uri,
                Some(&token),
                &[],
                Some(json!({"pinned": pinned})),
            )
            .await
        }));
    }
    let mut results = Vec::new();
    for handle in handles {
        results.push(handle.await.unwrap());
    }
    results
}

#[tokio::test]
async fn pin_target_state_versions_membership_fields_and_no_side_effects_are_real() {
    let (app, deps) = test_app(5061).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("pina").await;
    let (b, b_token) = identity_user("pinb").await;
    let (_c, c_token) = identity_user("pinc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let direct_id = create_direct(&app, &a_token, b).await;
    let group_id = create_group(&app, &a_token, &[b]).await;

    let room_state = || async {
        sqlx::query_as::<_, (SnowflakeId, i64, i64, i64, i64, DateTime<Utc>, String)>(
            "SELECT id, last_seq, last_change_seq, acl_version, profile_version, \
                    last_activity_at, status FROM rooms WHERE id IN ($1, $2) ORDER BY id",
        )
        .bind(direct_id)
        .bind(group_id)
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let event_counts = || async {
        sqlx::query_as::<_, (i64, i64, i64, i64, i64)>(
            "SELECT \
              (SELECT count(*) FROM outbox_events WHERE aggregate_type = 'room' \
                AND aggregate_id IN ($1, $2)), \
              (SELECT count(*) FROM user_control_events WHERE room_id IN ($1, $2)), \
              (SELECT count(*) FROM room_events WHERE room_id IN ($1, $2)), \
              (SELECT count(*) FROM messages WHERE room_id IN ($1, $2)), \
              (SELECT count(*) FROM room_members WHERE room_id IN ($1, $2) AND left_at IS NULL)",
        )
        .bind(direct_id)
        .bind(group_id)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let rooms_before = room_state().await;
    let events_before = event_counts().await;

    // First actual change: version 1 -> 2. PATCH returns the full conversation view.
    let (status, first) = pin(&app, &b_token, direct_id, true).await;
    assert_eq!(status, StatusCode::OK, "pin direct: {first}");
    assert_eq!(first["type"], "direct");
    assert_eq!(snowflake_id(&first["room_id"]), direct_id);
    assert_eq!(first["membership_epoch"], 1);
    assert_eq!(first["pinned"], true);
    assert_eq!(first["preferences_version"], 2);

    // Target-state idempotency: same target value does not bump the version.
    let (status, repeat) = pin(&app, &b_token, direct_id, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(repeat["pinned"], true);
    assert_eq!(repeat["preferences_version"], 2);

    // Detail, room list and v3 sync all expose membership pin fields for the current user.
    let (status, detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{direct_id}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "detail: {detail}");
    assert_eq!(detail["membership"]["pinned"], true);
    assert_eq!(detail["membership"]["preferences_version"], 2);
    let (status, list) = call(&app, "GET", "/v1/rooms", Some(&b_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let direct_summary = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == direct_id)
        .expect("direct summary");
    assert_eq!(direct_summary["membership"]["pinned"], true);
    assert_eq!(direct_summary["membership"]["preferences_version"], 2);

    let device = next_test_id(5062);
    let session = next_test_id(5063);
    let sync_before = sync_rooms(&app, &service_token, b, device, session).await;
    assert!(sync_before["token"].as_str().unwrap().starts_with("v5."));
    let sync_direct = sync_before["rooms"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == direct_id)
        .expect("pinned room in v5 sync");
    assert_eq!(sync_direct["membership"]["pinned"], true);
    assert_eq!(sync_direct["membership"]["preferences_version"], 2);

    // Group direct/group pin is allowed for any active member; owner A is unaffected.
    let (status, group_pin) = pin(&app, &b_token, group_id, true).await;
    assert_eq!(status, StatusCode::OK, "pin group: {group_pin}");
    assert_eq!(group_pin["pinned"], true);
    assert_eq!(group_pin["preferences_version"], 2);
    let (status, detail_a) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail_a["membership"]["pinned"], false);
    assert_eq!(detail_a["membership"]["preferences_version"], 1);
    let (status, owner_pin) = pin(&app, &a_token, group_id, true).await;
    assert_eq!(status, StatusCode::OK, "owner can pin: {owner_pin}");
    assert_eq!(owner_pin["pinned"], true);
    assert_eq!(owner_pin["preferences_version"], 2);

    // Unpin increments only on the actual change (2 -> 3), repeated false is a no-op.
    let (status, unpinned) = pin(&app, &b_token, direct_id, false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unpinned["pinned"], false);
    assert_eq!(unpinned["preferences_version"], 3);
    let (status, repeat_off) = pin(&app, &b_token, direct_id, false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(repeat_off["pinned"], false);
    assert_eq!(repeat_off["preferences_version"], 3);

    // Input, path, nonexistent, non-member and permission errors do not write preferences.
    for (body, label) in [
        (Some(json!({})), "missing pinned"),
        (Some(json!({"pinned": true, "extra": 1})), "unknown field"),
        (Some(json!({"pinned": "yes"})), "wrong type"),
        (Some(json!({"pinned": 1})), "number type"),
    ] {
        let (status, error) = call(
            &app,
            "PATCH",
            &format!("/v1/conversations/{direct_id}"),
            Some(&b_token),
            &[],
            body,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}: {error}");
        assert_eq!(error["error"]["code"], "invalid_request");
    }
    let (status, error) = call(
        &app,
        "PATCH",
        "/v1/conversations/not-a-snowflake",
        Some(&b_token),
        &[],
        Some(json!({"pinned": true})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["code"], "invalid_request");
    let absent = next_test_id(5064);
    let (status, error) = pin(&app, &b_token, absent, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "nonexistent room: {error}");
    assert_eq!(error["error"]["code"], "conversation_not_found");
    let (status, error) = pin(&app, &c_token, group_id, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "conversation_not_found");
    let (status, error) = pin(&app, &b_token, absent, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "conversation_not_found");

    // Settings writes never change room counters, messages, memberships, Outbox or
    // room events; each actual preference change writes only user_control_events.
    assert_eq!(room_state().await, rooms_before);
    let events_after = event_counts().await;
    assert_eq!(events_after.0, events_before.0);
    assert_eq!(events_after.1, events_before.1 + 4);
    assert_eq!(events_after.2, events_before.2);
    assert_eq!(events_after.3, events_before.3);
    assert_eq!(events_after.4, events_before.4);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group_id}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let _ = (a, c_token);
    deps.close().await;
}

#[tokio::test]
async fn pin_removed_disbanded_and_reentry_reset_are_real() {
    let (app, deps) = test_app(5071).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("pina2").await;
    let (b, b_token) = identity_user("pinb2").await;
    let (_c, c_token) = identity_user("pinc2").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group_id = create_group(&app, &a_token, &[b]).await;

    let (status, pinned) = pin(&app, &b_token, group_id, true).await;
    assert_eq!(status, StatusCode::OK, "member pin: {pinned}");
    assert_eq!(pinned["preferences_version"], 2);

    // Removing the member ends the active membership: old preferences are not usable.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group_id}/members/{b}?expected_epoch=1"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, error) = pin(&app, &b_token, group_id, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "removed member pin: {error}");
    assert_eq!(error["error"]["code"], "conversation_not_found");
    let (status, error) = pin(&app, &c_token, group_id, false).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "non-member pin: {error}");
    assert_eq!(error["error"]["code"], "conversation_not_found");

    // Re-entry is a new epoch with default pinned=false / preferences_version=1.
    let (status, readded) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": b})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "reinvite: {readded}");
    assert_eq!(readded["membership_epoch"], 2);
    let (status, detail) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group_id}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rejoined detail: {detail}");
    assert_eq!(detail["membership"]["membership_epoch"], 2);
    assert_eq!(detail["membership"]["pinned"], false);
    assert_eq!(detail["membership"]["preferences_version"], 1);
    let device = next_test_id(5072);
    let session = next_test_id(5073);
    let sync = sync_rooms(&app, &service_token, b, device, session).await;
    let sync_room = sync["rooms"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| snowflake_id(&item["id"]) == group_id)
        .expect("rejoined room in sync");
    assert_eq!(sync_room["membership"]["membership_epoch"], 2);
    assert_eq!(sync_room["membership"]["pinned"], false);
    assert_eq!(sync_room["membership"]["preferences_version"], 1);
    let (status, new_pin) = pin(&app, &b_token, group_id, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(new_pin["membership_epoch"], 2);
    assert_eq!(new_pin["pinned"], true);
    assert_eq!(new_pin["preferences_version"], 2);

    // Disband closes every active membership; pin on the disbanded room is rejected.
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
    let acl_version = detail["acl_version"].as_i64().unwrap();
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group_id}?expected_acl_version={acl_version}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for token in [&a_token, &b_token, &c_token] {
        let (status, error) = pin(&app, token, group_id, true).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "disbanded pin: {error}");
        assert_eq!(error["error"]["code"], "conversation_not_found");
    }
    let room: (String, i64) = sqlx::query_as(
        "SELECT status, (SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL) \
         FROM rooms WHERE id = $1",
    )
    .bind(group_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let room = (room.0, room.1);
    assert_eq!(room.0, "disbanded");
    assert_eq!(room.1, 0);
    // Historical row keeps its data but is not an active preference.
    let inactive: Vec<(bool, i64)> = sqlx::query_as(
        "SELECT pinned, preferences_version FROM room_members \
         WHERE room_id = $1 AND user_id = $2 ORDER BY membership_epoch",
    )
    .bind(group_id)
    .bind(b)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(inactive, vec![(true, 2), (true, 2)]);
    let _ = (a, c_token);
    deps.close().await;
}

#[tokio::test]
async fn pin_concurrency_and_membership_races_are_safe() {
    let (app, deps) = test_app(5081).await;
    let pool = db().await;
    let (a, a_token) = identity_user("pina3").await;
    let (b, b_token) = identity_user("pinb3").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group_id = create_group(&app, &a_token, &[b]).await;

    // 10 concurrent identical target requests: all succeed with the single changed version.
    let results = concurrent_pin(&app, &b_token, group_id, 10, |_| true).await;
    for (status, body) in &results {
        assert_eq!(*status, StatusCode::OK, "concurrent pin true: {body}");
        assert_eq!(body["pinned"], true);
        assert_eq!(body["preferences_version"], 2);
    }
    let (pinned, version): (bool, i64) = sqlx::query_as(
        "SELECT pinned, preferences_version FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group_id)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((pinned, version), (true, 2));

    // Mixed concurrent targets: every request succeeds; the final state is the highest version
    // response, and the version only advances on real changes.
    let results = concurrent_pin(&app, &b_token, group_id, 20, |index| index % 2 == 0).await;
    let mut max_version = 0i64;
    let mut max_version_pinned = Vec::new();
    for (status, body) in &results {
        assert_eq!(*status, StatusCode::OK, "mixed pin: {body}");
        let value = body["preferences_version"]
            .as_i64()
            .expect("version integer");
        assert!(
            value >= 2,
            "versions are monotonic and never below the default+change"
        );
        if value > max_version {
            max_version = value;
            max_version_pinned = vec![body["pinned"].as_bool().unwrap()];
        } else if value == max_version {
            max_version_pinned.push(body["pinned"].as_bool().unwrap());
        }
    }
    let (final_pinned, final_version): (bool, i64) = sqlx::query_as(
        "SELECT pinned, preferences_version FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group_id)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(final_version, max_version);
    assert!(
        max_version_pinned
            .iter()
            .all(|value| *value == final_pinned),
        "the highest-version response must describe the final pinned state"
    );

    // Settings racing with removal: removal always commits; settings is either
    // committed before it or rejected fail-closed; no half state.
    let race_group = create_group(&app, &a_token, &[b]).await;
    let events_before: (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM outbox_events WHERE aggregate_type = 'room' AND aggregate_id = $1), \
          (SELECT count(*) FROM user_control_events WHERE room_id = $1)",
    )
    .bind(race_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    let pin_uri = format!("/v1/conversations/{race_group}");
    let remove_uri = format!("/v1/rooms/{race_group}/members/{b}?expected_epoch=1");
    let pin_future = call(
        &app,
        "PATCH",
        &pin_uri,
        Some(&b_token),
        &[],
        Some(json!({"pinned": true})),
    );
    let remove_future = call(&app, "DELETE", &remove_uri, Some(&a_token), &[], None);
    let ((pin_status, pin_body), (remove_status, remove_body)) =
        tokio::join!(pin_future, remove_future);
    assert_eq!(
        remove_status,
        StatusCode::NO_CONTENT,
        "remove: {remove_body}"
    );
    match pin_status {
        StatusCode::OK => {
            assert_eq!(pin_body["room_id"], race_group.to_string());
            assert_eq!(pin_body["pinned"], true);
        }
        StatusCode::NOT_FOUND => {
            assert_eq!(pin_body["error"]["code"], "conversation_not_found");
        }
        other => panic!("unexpected pin status in removal race: {other}: {pin_body}"),
    }
    let active_members: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL",
    )
    .bind(race_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_members, 1, "only the owner remains active");
    let events_after: (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM outbox_events WHERE aggregate_type = 'room' AND aggregate_id = $1), \
          (SELECT count(*) FROM user_control_events WHERE room_id = $1)",
    )
    .bind(race_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        events_after.0,
        events_before.0 + 1,
        "removal writes one member event"
    );
    assert!(
        events_after.1 == events_before.1 + 1 || events_after.1 == events_before.1 + 2,
        "removal writes one control event and an earlier committed settings write may add one"
    );
    let (status, error) = pin(&app, &b_token, race_group, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "conversation_not_found");

    // Pin racing with disband: disband always commits and the pin fails closed or committed first.
    let disband_group = create_group(&app, &a_token, &[b]).await;
    let events_before: (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM outbox_events WHERE aggregate_type = 'room' AND aggregate_id = $1), \
          (SELECT count(*) FROM user_control_events WHERE room_id = $1)",
    )
    .bind(disband_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    let pin_uri = format!("/v1/conversations/{disband_group}");
    let disband_uri = format!("/v1/rooms/{disband_group}?expected_acl_version=1");
    let pin_future = call(
        &app,
        "PATCH",
        &pin_uri,
        Some(&b_token),
        &[],
        Some(json!({"pinned": true})),
    );
    let disband_future = call(&app, "DELETE", &disband_uri, Some(&a_token), &[], None);
    let ((pin_status, pin_body), (disband_status, disband_body)) =
        tokio::join!(pin_future, disband_future);
    assert_eq!(
        disband_status,
        StatusCode::NO_CONTENT,
        "disband: {disband_body}"
    );
    assert!(
        pin_status == StatusCode::OK || pin_status == StatusCode::NOT_FOUND,
        "unexpected pin status in disband race: {pin_status}: {pin_body}"
    );
    if pin_status == StatusCode::NOT_FOUND {
        assert_eq!(pin_body["error"]["code"], "conversation_not_found");
    }
    let status_row: (String, i64) = sqlx::query_as(
        "SELECT status, (SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL) \
         FROM rooms WHERE id = $1",
    )
    .bind(disband_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(status_row.0, "disbanded");
    assert_eq!(status_row.1, 0);
    let events_after: (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM outbox_events WHERE aggregate_type = 'room' AND aggregate_id = $1), \
          (SELECT count(*) FROM user_control_events WHERE room_id = $1)",
    )
    .bind(disband_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        events_after.0,
        events_before.0 + 2,
        "disband writes one room-level member event and one file.scope.released event"
    );
    let disband_member_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events \
         WHERE aggregate_type = 'room' AND aggregate_id = $1 \
           AND event_type = 'room.member.changed'",
    )
    .bind(disband_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    let disband_scope_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events \
         WHERE aggregate_type = 'room' AND aggregate_id = $1 \
           AND event_type = 'file.scope.released'",
    )
    .bind(disband_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        disband_member_events, 1,
        "dissolve writes one room.member.changed"
    );
    assert_eq!(
        disband_scope_events, 1,
        "dissolve writes one file.scope.released"
    );
    let disband_scope_payload: Value = sqlx::query_scalar(
        "SELECT payload FROM outbox_events \
         WHERE aggregate_type = 'room' AND aggregate_id = $1 \
           AND event_type = 'file.scope.released'",
    )
    .bind(disband_group)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        disband_scope_payload,
        json!({"scope_type": "room", "scope_id": disband_group.to_string()}),
        "file.scope.released covers the whole room scope for message and room_avatar"
    );
    assert!(
        events_after.1 == events_before.1 + 2 || events_after.1 == events_before.1 + 3,
        "disband writes two member control events and an earlier committed settings write may add one"
    );
    let (status, error) = pin(&app, &b_token, disband_group, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "conversation_not_found");
    let _ = a;
    deps.close().await;
}

#[tokio::test]
async fn conversation_settings_validate_conflict_concurrently_and_converge_across_devices() {
    let (app, deps) = test_app(7360).await;
    let pool = db().await;
    let (a, a_token1, a_token2) = identity_user_with_second_session("seta").await;
    let (b, b_token) = identity_user("setb").await;
    let (c, c_token) = identity_user("setc").await;
    make_friends(&app, &a_token1, &b_token, b).await;
    let direct = create_direct(&app, &a_token1, b).await;
    let group = create_group(&app, &a_token1, &[b]).await;
    let direct_uri = format!("/v1/conversations/{direct}");
    let group_uri = format!("/v1/conversations/{group}");

    let (status, first) = call(
        &app,
        "PATCH",
        &direct_uri,
        Some(&a_token1),
        &[],
        Some(json!({
            "recv_msg_opt": 2,
            "pinned": true,
            "attached_info": "first-attach",
            "is_private_chat": true,
            "ex": "first-ex",
            "is_msg_destruct": true,
            "msg_destruct_time": 300
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "first settings PATCH: {first}");
    assert_eq!(first["room_id"], direct.to_string());
    assert_eq!(first["type"], "direct");
    assert_eq!(first["recv_msg_opt"], 2);
    assert_eq!(first["pinned"], true);
    assert_eq!(first["attached_info"], "first-attach");
    assert_eq!(first["is_private_chat"], true);
    assert_eq!(first["ex"], "first-ex");
    assert_eq!(first["is_msg_destruct"], true);
    assert_eq!(first["msg_destruct_time"], 300);
    assert_eq!(first["membership_epoch"], 1);
    assert_eq!(first["preferences_version"], 2);
    assert_eq!(first["hidden"], false);
    assert_eq!(first["unread_count"], 0);
    assert_eq!(first["group_at_type"], 0);
    assert_eq!(changed_event_count(&pool, a, direct).await, 1);

    let (status, retired) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{direct}/pin"),
        Some(&a_token1),
        &[],
        Some(json!({"pinned": false})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "retired room pin route: {retired}"
    );

    let (b_private, b_pinned, b_version, b_recv): (bool, bool, i64, i16) = sqlx::query_as(
        "SELECT is_private_chat, pinned, preferences_version, recv_msg_opt \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (b_private, b_pinned, b_version, b_recv),
        (false, false, 1, 0),
        "conversation settings must be user-local"
    );

    let (status, no_op) = call(
        &app,
        "PATCH",
        &direct_uri,
        Some(&a_token1),
        &[],
        Some(json!({"pinned": true, "expected_preferences_version": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "no-op PATCH: {no_op}");
    assert_eq!(no_op["preferences_version"], 2);
    assert_eq!(changed_event_count(&pool, a, direct).await, 1);

    let (status, other_device) = call(&app, "GET", &direct_uri, Some(&a_token2), &[], None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "other device detail: {other_device}"
    );
    assert_eq!(other_device["recv_msg_opt"], 2);
    assert_eq!(other_device["pinned"], true);
    assert_eq!(other_device["attached_info"], "first-attach");
    assert_eq!(other_device["is_private_chat"], true);
    assert_eq!(other_device["ex"], "first-ex");
    assert_eq!(other_device["is_msg_destruct"], true);
    assert_eq!(other_device["msg_destruct_time"], 300);
    assert_eq!(other_device["preferences_version"], 2);

    let (status, epoch_conflict) = call(
        &app,
        "PATCH",
        &direct_uri,
        Some(&a_token1),
        &[],
        Some(json!({"pinned": false, "expected_membership_epoch": 99})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "epoch conflict: {epoch_conflict}"
    );
    assert_eq!(epoch_conflict["error"]["code"], "membership_epoch_conflict");
    let (status, version_conflict) = call(
        &app,
        "PATCH",
        &direct_uri,
        Some(&a_token1),
        &[],
        Some(json!({"pinned": false, "expected_preferences_version": 1})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "version conflict: {version_conflict}"
    );
    assert_eq!(
        version_conflict["error"]["code"],
        "conversation_version_conflict"
    );
    assert_eq!(changed_event_count(&pool, a, direct).await, 1);

    let long = "x".repeat(4097);
    let invalid_cases = vec![
        (json!({}), "empty body"),
        (
            json!({"expected_preferences_version": 2}),
            "expected fields only",
        ),
        (json!({"burn_duration": 60}), "burn_duration"),
        (
            json!({"burn_duration_seconds": 60}),
            "burn_duration_seconds",
        ),
        (json!({"recv_msg_opt": 3}), "recv_msg_opt out of range"),
        (json!({"recv_msg_opt": -1}), "recv_msg_opt negative"),
        (
            json!({"msg_destruct_time": 2_592_001}),
            "destruct time too large",
        ),
        (
            json!({"msg_destruct_time": 0}),
            "destruct enabled with zero",
        ),
        (
            json!({"attached_info": long.clone()}),
            "attached_info too long",
        ),
        (json!({"ex": long}), "ex too long"),
        (json!({"pinned": "yes"}), "wrong type"),
        (json!({"extra": 1}), "unknown field"),
    ];
    for (body, label) in invalid_cases {
        let (status, error) =
            call(&app, "PATCH", &direct_uri, Some(&a_token1), &[], Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}: {error}");
        assert_eq!(
            error["error"]["code"], "invalid_request",
            "{label}: {error}"
        );
    }

    let read_only_fields = [
        ("group_at_type", json!(2)),
        ("min_seq", json!(0)),
        ("max_seq", json!(0)),
        ("last_read_seq", json!(0)),
        ("unread_count", json!(0)),
        ("hidden", json!(true)),
        ("latest_msg_destruct_time", Value::Null),
        ("membership_epoch", json!(1)),
        ("preferences_version", json!(2)),
    ];
    for (field, value) in read_only_fields {
        let mut body = serde_json::Map::new();
        body.insert(field.to_string(), value);
        let (status, error) = call(
            &app,
            "PATCH",
            &direct_uri,
            Some(&a_token1),
            &[],
            Some(Value::Object(body)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}: {error}");
        assert_eq!(
            error["error"]["code"], "conversation_field_read_only",
            "{field}: {error}"
        );
    }

    let (status, group_private) = call(
        &app,
        "PATCH",
        &group_uri,
        Some(&a_token1),
        &[],
        Some(json!({"is_private_chat": true})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "group private: {group_private}"
    );
    assert_eq!(group_private["error"]["code"], "invalid_request");
    let (group_version, group_pinned): (i64, bool) = sqlx::query_as(
        "SELECT preferences_version, pinned FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((group_version, group_pinned), (1, false));

    let (status, missing) = call(
        &app,
        "PATCH",
        &direct_uri,
        Some(&c_token),
        &[],
        Some(json!({"pinned": false})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "non-member PATCH: {missing}");
    assert_eq!(missing["error"]["code"], "conversation_not_found");
    let absent = next_test_id(7361);
    let (status, absent_error) = call(
        &app,
        "PATCH",
        &format!("/v1/conversations/{absent}"),
        Some(&a_token1),
        &[],
        Some(json!({"pinned": false})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "absent PATCH: {absent_error}"
    );
    assert_eq!(absent_error["error"]["code"], "conversation_not_found");
    let (status, invalid_path) = call(
        &app,
        "PATCH",
        "/v1/conversations/not-a-snowflake",
        Some(&a_token1),
        &[],
        Some(json!({"pinned": false})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "invalid path: {invalid_path}"
    );
    let (status, _) = call(
        &app,
        "PATCH",
        &direct_uri,
        None,
        &[],
        Some(json!({"pinned": false})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(changed_event_count(&pool, a, direct).await, 1);

    let (status, second_device_change) = call(
        &app,
        "PATCH",
        &direct_uri,
        Some(&a_token2),
        &[],
        Some(json!({
            "recv_msg_opt": 1,
            "pinned": false,
            "msg_destruct_time": 2_592_000,
            "expected_membership_epoch": 1,
            "expected_preferences_version": 2
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "second device settings change: {second_device_change}"
    );
    assert_eq!(second_device_change["recv_msg_opt"], 1);
    assert_eq!(second_device_change["pinned"], false);
    assert_eq!(second_device_change["is_msg_destruct"], true);
    assert_eq!(second_device_change["msg_destruct_time"], 2_592_000);
    assert_eq!(second_device_change["preferences_version"], 3);
    assert_eq!(changed_event_count(&pool, a, direct).await, 2);
    let (status, converged) = call(&app, "GET", &direct_uri, Some(&a_token1), &[], None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "first device convergence: {converged}"
    );
    assert_eq!(converged["recv_msg_opt"], 1);
    assert_eq!(converged["pinned"], false);
    assert_eq!(converged["msg_destruct_time"], 2_592_000);
    assert_eq!(converged["preferences_version"], 3);

    let (status, group_change) = call(
        &app,
        "PATCH",
        &group_uri,
        Some(&a_token1),
        &[],
        Some(json!({"recv_msg_opt": 2, "pinned": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "group settings: {group_change}");
    assert_eq!(group_change["recv_msg_opt"], 2);
    assert_eq!(group_change["pinned"], true);
    assert_eq!(group_change["preferences_version"], 2);

    let ((status_one, body_one), (status_two, body_two)) = tokio::join!(
        call(
            &app,
            "PATCH",
            &direct_uri,
            Some(&a_token1),
            &[],
            Some(json!({"attached_info": "concurrent-attach"}))
        ),
        call(
            &app,
            "PATCH",
            &direct_uri,
            Some(&a_token2),
            &[],
            Some(json!({"ex": "concurrent-ex"}))
        )
    );
    assert_eq!(
        (status_one, status_two),
        (StatusCode::OK, StatusCode::OK),
        "concurrent: {body_one} / {body_two}"
    );
    let mut concurrent_versions = vec![
        body_one["preferences_version"].as_i64().unwrap(),
        body_two["preferences_version"].as_i64().unwrap(),
    ];
    concurrent_versions.sort_unstable();
    assert_eq!(concurrent_versions, vec![4, 5]);
    let (final_attached, final_ex, final_version): (String, String, i64) = sqlx::query_as(
        "SELECT attached_info, ex, preferences_version FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (final_attached.as_str(), final_ex.as_str(), final_version),
        ("concurrent-attach", "concurrent-ex", 5)
    );
    assert_eq!(changed_event_count(&pool, a, direct).await, 4);

    let (status, destruct_off) = call(
        &app,
        "PATCH",
        &direct_uri,
        Some(&a_token1),
        &[],
        Some(json!({"is_msg_destruct": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "disable destruct: {destruct_off}");
    assert_eq!(destruct_off["is_msg_destruct"], false);
    assert_eq!(destruct_off["msg_destruct_time"], 2_592_000);
    assert_eq!(destruct_off["preferences_version"], 6);
    assert_eq!(changed_event_count(&pool, a, direct).await, 5);

    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group}/members/{b}?expected_epoch=1"),
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, old_removed) = call(
        &app,
        "PATCH",
        &group_uri,
        Some(&b_token),
        &[],
        Some(json!({"pinned": true, "expected_membership_epoch": 1})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "removed epoch: {old_removed}"
    );
    assert_eq!(old_removed["error"]["code"], "conversation_not_found");
    let (status, readded) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group}/members"),
        Some(&a_token1),
        &[],
        Some(json!({"user_id": b})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "re-add: {readded}");
    assert_eq!(readded["membership_epoch"], 2);
    let (status, old_epoch) = call(
        &app,
        "PATCH",
        &group_uri,
        Some(&b_token),
        &[],
        Some(json!({"pinned": true, "expected_membership_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "old epoch: {old_epoch}");
    assert_eq!(old_epoch["error"]["code"], "membership_epoch_conflict");
    let (status, new_epoch) = call(
        &app,
        "PATCH",
        &group_uri,
        Some(&b_token),
        &[],
        Some(json!({"pinned": true, "expected_membership_epoch": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "new epoch: {new_epoch}");
    assert_eq!(new_epoch["membership_epoch"], 2);
    assert_eq!(new_epoch["preferences_version"], 2);
    assert_eq!(new_epoch["pinned"], true);

    let _ = (c, c_token);
    pool.close().await;
    deps.close().await;
}
