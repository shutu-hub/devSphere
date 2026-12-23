use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration as StdDuration, Instant},
};
use syncwave_collaboration::build_router_with_generator;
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

struct TestWorker {
    label: &'static str,
    child: Option<Child>,
}

impl TestWorker {
    fn spawn(label: &'static str, binary: &str, extra_env: &[(&str, &str)]) -> Self {
        let mut command = Command::new(binary);
        command.env_clear();
        for key in ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"] {
            if let Ok(value) = std::env::var(key) {
                command.env(key, value);
            }
        }
        command
            .env("SYNCWAVE_POSTGRES_URL", env("SYNCWAVE_POSTGRES_URL"))
            .env("RUST_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        for (key, value) in extra_env {
            command.env(key, value);
        }
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {label} failed: {error}"));
        Self {
            label,
            child: Some(child),
        }
    }

    fn assert_running(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                self.child = None;
                panic!("{} exited before the test completed: {status}", self.label);
            }
            Ok(None) => {}
            Err(error) => panic!("waiting for {} failed: {error}", self.label),
        }
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for TestWorker {
    fn drop(&mut self) {
        self.stop();
    }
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

fn item_for<'a>(items: &'a [Value], room_id: SnowflakeId) -> Option<&'a Value> {
    items
        .iter()
        .find(|item| snowflake_id(&item["room_id"]) == room_id)
}

async fn register_account(prefix: &str, device_name: &str) -> (SnowflakeId, String, String) {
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
    let user_id = body["user"]["id"]
        .as_str()
        .expect("snowflake user id string")
        .parse::<SnowflakeId>()
        .expect("valid snowflake user id");
    (
        user_id,
        username,
        body["access_token"].as_str().unwrap().to_string(),
    )
}

async fn login_existing(username: &str, device_name: &str) -> String {
    let base = env("SYNCWAVE_IDENTITY_INTERNAL_URL")
        .trim_end_matches('/')
        .to_string();
    let login = reqwest::Client::new()
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": PASSWORD,
            "device": {"name": device_name, "platform": "win32"}
        }))
        .send()
        .await
        .expect("real Identity additional login");
    assert_eq!(login.status(), reqwest::StatusCode::OK);
    let body: Value = login.json().await.unwrap();
    body["access_token"].as_str().unwrap().to_string()
}

async fn identity_user(prefix: &str) -> (SnowflakeId, String) {
    let (user_id, _username, token) = register_account(prefix, "Conversation integration").await;
    (user_id, token)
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

#[tokio::test]
async fn conversation_read_sort_pin_page_owner_update_all_and_changes_are_real() {
    let (app, _deps) = test_app(7310).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");

    let (a, a_username, a_token1) = register_account("conva", "conversation a web").await;
    let a_token2 = login_existing(&a_username, "conversation a win32").await;
    let (b, b_token) = identity_user("convb").await;
    let (c, c_token) = identity_user("convc").await;

    make_friends(&app, &a_token1, &b_token, b).await;
    make_friends(&app, &a_token1, &c_token, c).await;
    let direct_ab = create_direct(&app, &a_token1, b).await;
    let direct_ac = create_direct(&app, &a_token1, c).await;
    let group = create_group(
        &app,
        &a_token1,
        &format!("Conversation test {}", next_test_id(7311)),
        &[b, c],
    )
    .await;
    let seed_one = next_test_id(7314);
    let seed_two = next_test_id(7315);

    for (room_id, age) in [
        (direct_ab, "3 hours"),
        (group, "2 hours"),
        (direct_ac, "1 hour"),
    ] {
        sqlx::query(&format!(
            "UPDATE rooms SET last_activity_at = now() - interval '{age}' WHERE id = $1"
        ))
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("set deterministic real room activity");
    }

    // Existing pin endpoint is the transitional writer until 7.4. Pinning the
    // oldest room proves pinned-first sorting before unpinned activity order.
    let (status, pin_body) = call(
        &app,
        "PATCH",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token1),
        &[],
        Some(json!({"pinned": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "pin: {pin_body}");
    assert_eq!(pin_body["preferences_version"], 2);

    let (status, page1) = call(
        &app,
        "GET",
        "/v1/conversations?limit=2",
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "conversation list: {page1}");
    let first = page1["items"].as_array().expect("items");
    assert_eq!(first.len(), 2);
    assert_eq!(snowflake_id(&first[0]["room_id"]), direct_ab);
    assert_eq!(snowflake_id(&first[1]["room_id"]), direct_ac);
    assert_eq!(page1["has_more"], true);
    let cursor = page1["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_string();

    let (status, page2_other_device) = call(
        &app,
        "GET",
        &format!("/v1/conversations?limit=2&cursor={cursor}"),
        Some(&a_token2),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "second device page: {page2_other_device}"
    );
    let second = page2_other_device["items"].as_array().expect("items");
    assert_eq!(second.len(), 1);
    assert_eq!(snowflake_id(&second[0]["room_id"]), group);
    assert_eq!(page2_other_device["has_more"], false);
    assert!(page2_other_device["next_cursor"].is_null());

    let (status, page1_other_device) = call(
        &app,
        "GET",
        "/v1/conversations?limit=2",
        Some(&a_token2),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page1_other_device["items"], page1["items"]);
    assert_eq!(page1_other_device["next_cursor"], page1["next_cursor"]);

    let (status, all) = call(
        &app,
        "GET",
        "/v1/conversations/all",
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "all: {all}");
    let all_items = all["items"].as_array().expect("all items");
    assert_eq!(all_items.len(), 3);
    assert!(all.get("snapshot_at").is_some());
    let order: Vec<SnowflakeId> = all_items
        .iter()
        .map(|item| snowflake_id(&item["room_id"]))
        .collect();
    assert_eq!(order, vec![direct_ab, direct_ac, group]);

    let (status, ids) = call(
        &app,
        "GET",
        "/v1/conversations/ids",
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ids: {ids}");
    let returned_ids: Vec<SnowflakeId> = ids["room_ids"]
        .as_array()
        .expect("room ids")
        .iter()
        .map(snowflake_id)
        .collect();
    assert_eq!(returned_ids, order);

    let (status, pinned_only) = call(
        &app,
        "GET",
        "/v1/conversations?pinned=true",
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let pinned_items = pinned_only["items"].as_array().expect("pinned items");
    assert_eq!(pinned_items.len(), 1);
    assert_eq!(snowflake_id(&pinned_items[0]["room_id"]), direct_ab);

    let (status, group_only) = call(
        &app,
        "GET",
        "/v1/conversations?type=group",
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(group_only["items"].as_array().unwrap().len(), 1);
    assert_eq!(snowflake_id(&group_only["items"][0]["room_id"]), group);

    let (status, no_notify) = call(
        &app,
        "GET",
        "/v1/conversations?notify=false",
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(no_notify["items"].as_array().unwrap().is_empty());

    let (status, detail) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "detail: {detail}");
    assert_eq!(detail["room_id"], direct_ab.to_string());
    assert_eq!(detail["type"], "direct");
    assert_eq!(detail["name"], Value::Null);
    assert_eq!(detail["membership_epoch"], 1);
    assert_eq!(detail["preferences_version"], 2);
    assert_eq!(detail["pinned"], true);
    assert_eq!(detail["recv_msg_opt"], 0);
    assert_eq!(detail["attached_info"], "");
    assert_eq!(detail["is_private_chat"], false);
    assert_eq!(detail["ex"], "");
    assert_eq!(detail["is_msg_destruct"], false);
    assert_eq!(detail["msg_destruct_time"], 0);
    assert!(detail["latest_msg_destruct_time"].is_null());
    assert_eq!(detail["min_seq"], 0);
    assert_eq!(detail["max_seq"], 0);
    assert_eq!(detail["last_read_seq"], 0);
    assert_eq!(detail["unread_count"], 0);
    assert_eq!(detail["group_at_type"], 0);
    assert_eq!(detail["hidden"], false);
    assert!(detail["latest_message"].is_null());

    let (status, list_c) = call(&app, "GET", "/v1/conversations", Some(&c_token), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let c_items = list_c["items"].as_array().expect("C conversations");
    assert_eq!(c_items.len(), 2);
    assert!(item_for(c_items, direct_ab).is_none());
    assert!(item_for(c_items, direct_ac).is_some());
    assert!(item_for(c_items, group).is_some());

    let (status, missing) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "non-member detail: {missing}"
    );
    assert_eq!(missing["error"]["code"], "conversation_not_found");

    for (uri, expected_code) in [
        ("/v1/conversations?cursor=not-a-cursor", "invalid_cursor"),
        ("/v1/conversations?limit=201", "invalid_request"),
        ("/v1/conversations?unknown=1", "invalid_request"),
    ] {
        let (status, error) = call(&app, "GET", uri, Some(&a_token1), &[], None).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "invalid query {uri}: {error}"
        );
        assert_eq!(
            error["error"]["code"], expected_code,
            "query {uri}: {error}"
        );
    }

    let (status, owner_list) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{a}/conversations?limit=2"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner list: {owner_list}");
    assert_eq!(owner_list["items"].as_array().unwrap().len(), 2);
    assert_eq!(owner_list["has_more"], true);

    let (status, _) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{a}/conversations"),
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, owner_ids) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{a}/conversations/ids"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner ids: {owner_ids}");
    assert_eq!(owner_ids["room_ids"].as_array().unwrap().len(), 3);

    // Seed persisted message facts (real PostgreSQL rows, no mock) so the
    // read projection must derive maxSeq, unreadCount, groupAt and latest
    // message from the authoritative message table.
    for (message_id, room_seq, content, at_all) in [
        (seed_one, 1, "seeded message one", false),
        (seed_two, 2, "seeded message two", true),
    ] {
        sqlx::query(
            "INSERT INTO messages \
             (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
              content_type, content, options, at_all) \
             VALUES ($1, $2, $3, $4, $5, decode(repeat('ab', 32), 'hex'), \
                     'text/plain', $6, '{\"is_unread_count\": true}'::jsonb, $7)",
        )
        .bind(message_id)
        .bind(group)
        .bind(room_seq)
        .bind(b)
        .bind(format!("conversation-seed-{room_seq}"))
        .bind(content)
        .bind(at_all)
        .execute(&pool)
        .await
        .expect("seed persisted message row");
    }
    sqlx::query("UPDATE rooms SET last_seq = 2, last_activity_at = now() WHERE id = $1")
        .bind(group)
        .execute(&pool)
        .await
        .expect("advance group sequence");
    let redis_client =
        redis::Client::open(env("SYNCWAVE_MESSAGE_REDIS_URL").as_str()).expect("real Redis client");
    let mut redis_connection = redis_client
        .get_multiplexed_async_connection()
        .await
        .expect("real Redis connection");
    let _: () = redis::cmd("SET")
        .arg(format!("syncwave:message:room:{group}:seq"))
        .arg(2)
        .query_async(&mut redis_connection)
        .await
        .expect("set persisted message sequence");
    sqlx::query(
        "UPDATE room_members SET last_read_seq = 2 \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group)
    .bind(b)
    .execute(&pool)
    .await
    .expect("sender read position advances with own messages");

    let (status, seeded_detail) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{group}"),
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "seeded detail: {seeded_detail}");
    assert_eq!(seeded_detail["max_seq"], 2);
    assert_eq!(seeded_detail["min_seq"], 0);
    assert_eq!(seeded_detail["last_read_seq"], 0);
    assert_eq!(seeded_detail["unread_count"], 2);
    assert_eq!(seeded_detail["group_at_type"], 2);
    assert_eq!(
        seeded_detail["latest_message"]["message_id"],
        seed_two.to_string()
    );
    assert_eq!(seeded_detail["latest_message"]["room_seq"], 2);
    assert_eq!(seeded_detail["latest_message"]["sender_id"], b.to_string());
    assert_eq!(seeded_detail["latest_message"]["message_version"], 1);
    assert_eq!(
        seeded_detail["latest_message"]["content"],
        "seeded message two"
    );
    let latest_object = seeded_detail["latest_message"]
        .as_object()
        .expect("latest message object");
    let mut latest_keys: Vec<&str> = latest_object.keys().map(String::as_str).collect();
    latest_keys.sort_unstable();
    assert_eq!(
        latest_keys,
        vec![
            "content",
            "content_type",
            "created_at",
            "message_id",
            "message_version",
            "recalled_at",
            "recalled_by",
            "room_seq",
            "sender_id",
            "updated_at",
        ]
    );

    let (status, sender_detail) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{group}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sender detail: {sender_detail}");
    assert_eq!(sender_detail["last_read_seq"], 2);
    assert_eq!(sender_detail["unread_count"], 0);
    assert_eq!(sender_detail["group_at_type"], 0);

    let (status, updated) = call(
        &app,
        "POST",
        "/v1/conversations/update-all",
        Some(&a_token1),
        &[],
        Some(json!({"ex": "round49-all"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "update-all: {updated}");
    assert_eq!(updated["updated_count"], 3);
    assert_eq!(updated["unchanged_count"], 0);

    for (room_id, expected_version) in [(direct_ab, 3i64), (direct_ac, 2i64), (group, 2i64)] {
        let row: (i64, String) = sqlx::query_as(
            "SELECT preferences_version, ex FROM room_members \
             WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
        )
        .bind(room_id)
        .bind(a)
        .fetch_one(&pool)
        .await
        .expect("updated member row");
        assert_eq!(row.0, expected_version);
        assert_eq!(row.1, "round49-all");
    }
    let b_changed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members WHERE user_id = $1 AND ex = 'round49-all'",
    )
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_changed, 0, "update-all must not touch another user");
    let changed_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events \
         WHERE user_id = $1 AND event_type = 'conversation.changed'",
    )
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    // One conversation.changed came from the transitional pin PATCH above;
    // update-all adds three more actual preference changes.
    assert_eq!(changed_events, 4);

    let (status, updated_again) = call(
        &app,
        "POST",
        "/v1/conversations/update-all",
        Some(&a_token2),
        &[],
        Some(json!({"ex": "round49-all"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated_again["updated_count"], 0);
    assert_eq!(updated_again["unchanged_count"], 3);

    let (status, changes) = call(
        &app,
        "GET",
        "/v1/conversations/changes?limit=50",
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "changes: {changes}");
    let changed_items = changes["items"].as_array().expect("changed items");
    assert_eq!(changed_items.len(), 3);
    assert!(item_for(changed_items, direct_ab).is_some());
    assert!(item_for(changed_items, direct_ac).is_some());
    assert!(item_for(changed_items, group).is_some());
    assert_eq!(changes["has_more"], false);
    let next_cursor = changes["next_cursor"].as_str().expect("changes cursor");
    let (status, changes_again) = call(
        &app,
        "GET",
        &format!("/v1/conversations/changes?limit=50&cursor={next_cursor}"),
        Some(&a_token2),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "changes second read: {changes_again}"
    );
    assert!(changes_again["items"].as_array().unwrap().is_empty());

    // The final sync room-control projection must not leak the new
    // conversation.changed version-log event type.
    let device = next_test_id(7312).to_string();
    let session = next_test_id(7313).to_string();
    let a_text = a.to_string();
    let (status, sync) = call(
        &app,
        "GET",
        "/internal/v1/sync?limit=100",
        Some(&service_token),
        &[
            ("x-syncwave-user-id", a_text.as_str()),
            ("x-syncwave-device-id", device.as_str()),
            ("x-syncwave-session-id", session.as_str()),
        ],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sync: {sync}");
    let control_items = sync["control"]["items"].as_array().expect("control items");
    assert!(
        !control_items.is_empty(),
        "the room.added control items should still be present"
    );
    assert!(control_items.iter().all(|item| {
        matches!(
            item["event_type"].as_str(),
            Some("room.added") | Some("room.removed")
        )
    }));

    pool.close().await;
}

async fn set_room_sequence(room_id: SnowflakeId, sequence: i64) {
    let client =
        redis::Client::open(env("SYNCWAVE_MESSAGE_REDIS_URL").as_str()).expect("real Redis client");
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .expect("real Redis connection");
    let _: () = redis::cmd("SET")
        .arg(format!("syncwave:message:room:{room_id}:seq"))
        .arg(sequence)
        .query_async(&mut connection)
        .await
        .expect("set real Redis room sequence");
}

async fn delete_room_sequence(room_id: SnowflakeId) {
    let client =
        redis::Client::open(env("SYNCWAVE_MESSAGE_REDIS_URL").as_str()).expect("real Redis client");
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .expect("real Redis connection");
    let _: () = redis::cmd("DEL")
        .arg(format!("syncwave:message:room:{room_id}:seq"))
        .query_async(&mut connection)
        .await
        .expect("delete real Redis room sequence");
}

async fn seed_read_message(
    pool: &PgPool,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender: SnowflakeId,
    content: &str,
    options: &str,
    recalled: bool,
) {
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, options, recalled_at, recalled_by) \
         VALUES ($1, $2, $3, $4, $5, decode(repeat('ab', 32), 'hex'), \
                 'text/plain', $6, $7::jsonb, \
                 CASE WHEN $8 THEN now() ELSE NULL END, \
                 CASE WHEN $8 THEN $4::bigint ELSE NULL END)",
    )
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender)
    .bind(format!("read-seed-{room_seq}-{message_id}"))
    .bind(content)
    .bind(options)
    .bind(recalled)
    .execute(pool)
    .await
    .expect("seed persisted message");
}

async fn conversation_changed_count(
    pool: &PgPool,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM user_control_events \
         WHERE user_id = $1 AND room_id = $2 AND event_type = 'conversation.changed'",
    )
    .bind(user_id)
    .bind(room_id)
    .fetch_one(pool)
    .await
    .expect("count conversation.changed")
}

#[tokio::test]
async fn conversation_read_targets_read_state_redis_upper_and_retired_read_are_real() {
    let (app, _deps) = test_app(7370).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_username, a_token1) = register_account("reada", "read state web").await;
    let a_token2 = login_existing(&a_username, "read state win32").await;
    let (b, b_token) = identity_user("readb").await;
    let (_c, c_token) = identity_user("readc").await;
    make_friends(&app, &a_token1, &b_token, b).await;
    let direct = create_direct(&app, &a_token1, b).await;
    let group = create_group(
        &app,
        &a_token1,
        &format!("Read state {}", next_test_id(7371)),
        &[b],
    )
    .await;
    let message_1 = next_test_id(7372);
    let message_2 = next_test_id(7373);
    let message_3 = next_test_id(7374);
    let message_4 = next_test_id(7375);
    let group_message = next_test_id(7376);
    for (message_id, room_seq, options, recalled, content) in [
        (
            message_1,
            1,
            r#"{"is_unread_count": true}"#,
            false,
            "read one",
        ),
        (
            message_2,
            2,
            r#"{"is_unread_count": false}"#,
            false,
            "read two",
        ),
        (message_3, 3, r#"{"is_unread_count": true}"#, true, ""),
        (message_4, 4, "{}", false, "read four"),
    ] {
        seed_read_message(
            &pool, message_id, direct, room_seq, b, content, options, recalled,
        )
        .await;
    }
    seed_read_message(&pool, group_message, group, 1, b, "other room", "{}", false).await;
    sqlx::query("UPDATE rooms SET last_seq = 4 WHERE id = $1")
        .bind(direct)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE rooms SET last_seq = 1 WHERE id = $1")
        .bind(group)
        .execute(&pool)
        .await
        .unwrap();
    set_room_sequence(direct, 4).await;
    set_room_sequence(group, 1).await;
    let read_uri = format!("/v1/conversations/{direct}/read");
    let state_uri = format!("/v1/conversations/{direct}/read-state");

    let (status, state) = call(&app, "GET", &state_uri, Some(&a_token1), &[], None).await;
    assert_eq!(status, StatusCode::OK, "initial read-state: {state}");
    assert_eq!(state["room_id"], direct.to_string());
    assert_eq!(state["min_seq"], 0);
    assert_eq!(state["max_seq"], 4);
    assert_eq!(state["last_read_seq"], 0);
    assert_eq!(state["unread_count"], 2);
    assert_eq!(state["preferences_version"], 1);
    assert_eq!(state["membership_epoch"], 1);

    let (status, retired) = call(
        &app,
        "PUT",
        &format!("/v1/rooms/{direct}/read"),
        Some(&a_token1),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 1})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "retired room read: {retired}"
    );

    let (status, first) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "messages", "message_ids": [message_1]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "messages read: {first}");
    assert_eq!(first["last_read_seq"], 1);
    assert_eq!(first["preferences_version"], 2);
    assert_eq!(first["unread_count"], 1);
    assert_eq!(first["max_seq"], 4);
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 1);

    let (status, other_device_state) =
        call(&app, "GET", &state_uri, Some(&a_token2), &[], None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "other device read-state: {other_device_state}"
    );
    assert_eq!(other_device_state["last_read_seq"], 1);
    assert_eq!(other_device_state["preferences_version"], 2);

    let (status, second) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token2),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sequence read: {second}");
    assert_eq!(second["last_read_seq"], 2);
    assert_eq!(second["preferences_version"], 3);
    assert_eq!(second["unread_count"], 1);
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 2);
    let (status, first_device_state) =
        call(&app, "GET", &state_uri, Some(&a_token1), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first_device_state["last_read_seq"], 2);
    assert_eq!(first_device_state["preferences_version"], 3);

    let (status, no_op) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "no-op read: {no_op}");
    assert_eq!(no_op["preferences_version"], 3);
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 2);

    for (body, code) in [
        (
            json!({"target": "sequence", "last_read_seq": 1}),
            "read_seq_regression",
        ),
        (
            json!({"target": "sequence", "last_read_seq": 5}),
            "read_seq_out_of_range",
        ),
        (
            json!({"target": "sequence", "last_read_seq": -1}),
            "invalid_request",
        ),
        (
            json!({"target": "all", "last_read_seq": 2}),
            "invalid_request",
        ),
        (json!({"target": "sequence"}), "invalid_request"),
        (
            json!({"target": "messages", "message_ids": []}),
            "invalid_request",
        ),
        (
            json!({"target": "messages", "message_ids": [message_1, message_1]}),
            "invalid_request",
        ),
        (json!({"target": "unknown"}), "invalid_request"),
        (
            json!({"target": "messages", "message_ids": (0..201).map(|_| next_test_id(7377)).collect::<Vec<_>>() }),
            "invalid_request",
        ),
    ] {
        let (status, error) = call(&app, "PUT", &read_uri, Some(&a_token1), &[], Some(body)).await;
        let expected_status = if code == "invalid_request" {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::CONFLICT
        };
        assert_eq!(status, expected_status, "invalid read {code}: {error}");
        assert_eq!(error["error"]["code"], code, "invalid read: {error}");
    }
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 2);

    let (status, all_read) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "all"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "read all: {all_read}");
    assert_eq!(all_read["last_read_seq"], 4);
    assert_eq!(all_read["preferences_version"], 4);
    assert_eq!(all_read["unread_count"], 0);
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 3);
    let (status, all_no_op) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token2),
        &[],
        Some(json!({"target": "all"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(all_no_op["preferences_version"], 4);
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 3);

    let (status, cross_room) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "messages", "message_ids": [group_message]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "cross-room target: {cross_room}"
    );
    assert_eq!(cross_room["error"]["code"], "message_not_found");
    let (status, recalled) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "messages", "message_ids": [message_3]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "recalled target: {recalled}");
    assert_eq!(recalled["error"]["code"], "message_not_visible");
    let (status, absent) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "messages", "message_ids": [next_test_id(7378)]})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "absent target: {absent}");
    assert_eq!(absent["error"]["code"], "message_not_found");
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 3);

    set_room_sequence(direct, 6).await;
    let (status, ahead_state) = call(&app, "GET", &state_uri, Some(&a_token1), &[], None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "Redis-ahead read-state: {ahead_state}"
    );
    assert_eq!(ahead_state["max_seq"], 6);
    assert_eq!(ahead_state["last_read_seq"], 4);
    assert_eq!(ahead_state["preferences_version"], 4);
    let (status, ahead_view) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct}"),
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "Redis-ahead view: {ahead_view}");
    assert_eq!(ahead_view["max_seq"], 6);
    assert_eq!(ahead_view["last_read_seq"], 4);
    assert_eq!(ahead_view["unread_count"], 0);

    let (status, internal_read) = call(
        &app,
        "PUT",
        &format!("/internal/v1/rooms/{direct}/read"),
        Some(&service_token),
        &[],
        Some(json!({"user_id": a, "last_read_seq": 5})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "internal read: {internal_read}");
    assert_eq!(internal_read["room_id"], direct.to_string());
    assert_eq!(internal_read["last_read_seq"], 5);
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 4);

    let ((status_five, body_five), (status_six, body_six)) = tokio::join!(
        call(
            &app,
            "PUT",
            &read_uri,
            Some(&a_token1),
            &[],
            Some(json!({"target": "all"}))
        ),
        call(
            &app,
            "PUT",
            &read_uri,
            Some(&a_token2),
            &[],
            Some(json!({"target": "sequence", "last_read_seq": 6}))
        )
    );
    assert_eq!(
        (status_five, status_six),
        (StatusCode::OK, StatusCode::OK),
        "concurrent read: {body_five} / {body_six}"
    );
    let mut versions = vec![
        body_five["preferences_version"].as_i64().unwrap(),
        body_six["preferences_version"].as_i64().unwrap(),
    ];
    versions.sort_unstable();
    assert_eq!(versions, vec![6, 6]);
    let (status, after_concurrent) =
        call(&app, "GET", &state_uri, Some(&a_token1), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after_concurrent["last_read_seq"], 6);
    assert_eq!(after_concurrent["preferences_version"], 6);
    assert_eq!(after_concurrent["unread_count"], 0);
    assert_eq!(conversation_changed_count(&pool, a, direct).await, 5);
    let (status, regression) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 5})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "regression after ahead: {regression}"
    );
    assert_eq!(regression["error"]["code"], "read_seq_regression");
    let (status, out_of_range) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 7})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "out of range after ahead: {out_of_range}"
    );
    assert_eq!(out_of_range["error"]["code"], "read_seq_out_of_range");

    sqlx::query(
        "UPDATE room_members SET min_seq = 2 \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct)
    .bind(a)
    .execute(&pool)
    .await
    .expect("simulate cleared min boundary");
    let (status, cleared) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "messages", "message_ids": [message_1]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "cleared target: {cleared}");
    assert_eq!(cleared["error"]["code"], "message_not_visible");
    let (status, cleared_state) = call(&app, "GET", &state_uri, Some(&a_token1), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cleared_state["min_seq"], 2);

    delete_room_sequence(direct).await;
    let (status, unavailable) = call(&app, "GET", &state_uri, Some(&a_token1), &[], None).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "missing Redis sequence: {unavailable}"
    );
    assert_eq!(unavailable["error"]["code"], "message_state_unavailable");
    let (status, read_unavailable) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&a_token1),
        &[],
        Some(json!({"target": "sequence", "last_read_seq": 6})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        read_unavailable["error"]["code"],
        "message_state_unavailable"
    );
    set_room_sequence(direct, 6).await;

    let (status, missing) = call(&app, "GET", &state_uri, Some(&c_token), &[], None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "non-member read-state: {missing}"
    );
    assert_eq!(missing["error"]["code"], "conversation_not_found");
    let (status, _) = call(
        &app,
        "PUT",
        &read_uri,
        Some(&c_token),
        &[],
        Some(json!({"target": "all"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, "GET", &state_uri, None, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    pool.close().await;
}

#[tokio::test]
async fn conversation_clear_hide_recovery_and_clear_all_are_real() {
    let (app, _deps) = test_app(7380).await;
    let pool = db().await;
    let (a, a_username, a_token) = register_account("cleara", "clear state web").await;
    let _a_token2 = login_existing(&a_username, "clear state win32").await;
    let (b, b_token) = identity_user("clearb").await;
    let (c, c_token) = identity_user("clearc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let direct_ab = create_direct(&app, &a_token, b).await;
    let group = create_group(
        &app,
        &a_token,
        &format!("Clear state {}", next_test_id(7381)),
        &[b],
    )
    .await;
    let direct_ac = create_direct(&app, &a_token, c).await;

    let message_1 = next_test_id(7382);
    let message_2 = next_test_id(7383);
    let group_message = next_test_id(7384);
    let direct_ac_message = next_test_id(7385);
    seed_read_message(&pool, message_1, direct_ab, 1, b, "one", "{}", false).await;
    seed_read_message(&pool, message_2, direct_ab, 2, b, "two", "{}", false).await;
    seed_read_message(&pool, group_message, group, 1, b, "group", "{}", false).await;
    seed_read_message(&pool, direct_ac_message, direct_ac, 1, c, "ac", "{}", false).await;
    sqlx::query("UPDATE rooms SET last_seq = 2 WHERE id = $1")
        .bind(direct_ab)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE rooms SET last_seq = 1 WHERE id = $1")
        .bind(group)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE rooms SET last_seq = 1 WHERE id = $1")
        .bind(direct_ac)
        .execute(&pool)
        .await
        .unwrap();
    set_room_sequence(direct_ab, 2).await;
    set_room_sequence(group, 1).await;
    set_room_sequence(direct_ac, 1).await;

    let b_direct_before: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ab)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    let c_direct_before: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ac)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    let room_last_seq_before: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT last_seq FROM rooms WHERE id = $1), \
          (SELECT last_seq FROM rooms WHERE id = $2), \
          (SELECT last_seq FROM rooms WHERE id = $3)",
    )
    .bind(direct_ab)
    .bind(group)
    .bind(direct_ac)
    .fetch_one(&pool)
    .await
    .unwrap();
    let message_count_before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id IN ($1, $2, $3)")
            .bind(direct_ab)
            .bind(group)
            .bind(direct_ac)
            .fetch_one(&pool)
            .await
            .unwrap();

    let (status, cleared) = call(
        &app,
        "POST",
        &format!("/v1/conversations/{direct_ab}/clear"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear: {cleared}");
    assert_eq!(cleared["min_seq"], 2);
    assert_eq!(cleared["last_read_seq"], 2);
    assert_eq!(cleared["unread_count"], 0);
    assert_eq!(cleared["preferences_version"], 2);
    assert_eq!(cleared["hidden"], false);
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 1);
    let a_after_clear: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ab)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(a_after_clear, (2, 2, false, 2));
    let b_after_clear: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ab)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_after_clear, b_direct_before);

    let (status, cleared_again) = call(
        &app,
        "POST",
        &format!("/v1/conversations/{direct_ab}/clear"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "repeated clear: {cleared_again}");
    assert_eq!(cleared_again["preferences_version"], 2);
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 1);

    let message_3 = next_test_id(7386);
    seed_read_message(&pool, message_3, direct_ab, 3, b, "three", "{}", false).await;
    sqlx::query("UPDATE rooms SET last_seq = 3 WHERE id = $1")
        .bind(direct_ab)
        .execute(&pool)
        .await
        .unwrap();
    set_room_sequence(direct_ab, 3).await;
    let (status, after_clear_message) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after_clear_message["min_seq"], 2);
    assert_eq!(after_clear_message["max_seq"], 3);
    assert_eq!(after_clear_message["last_read_seq"], 2);
    assert_eq!(after_clear_message["unread_count"], 1);
    assert_eq!(after_clear_message["hidden"], false);
    assert_eq!(after_clear_message["latest_message"]["room_seq"], 3);

    let (status, hidden) = call(
        &app,
        "DELETE",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "hide: {hidden}");
    assert_eq!(hidden["hidden"], true);
    assert_eq!(hidden["preferences_version"], 3);
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 2);
    let (hidden_raw, hidden_through, version): (bool, i64, i64) = sqlx::query_as(
        "SELECT hidden, hidden_through_seq, preferences_version FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ab)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((hidden_raw, hidden_through, version), (true, 3, 3));
    let (status, ids) = call(
        &app,
        "GET",
        "/v1/conversations/ids",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ids_after_hide: Vec<SnowflakeId> = ids["room_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    assert!(!ids_after_hide.contains(&direct_ab));
    let (status, hidden_detail) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hidden_detail["hidden"], true);
    let (status, b_hidden_detail) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b_hidden_detail["hidden"], false);

    let (status, hidden_again) = call(
        &app,
        "DELETE",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "repeat hide: {hidden_again}");
    assert_eq!(hidden_again["preferences_version"], 3);
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 2);

    let message_4 = next_test_id(7387);
    seed_read_message(&pool, message_4, direct_ab, 4, b, "four", "{}", false).await;
    sqlx::query("UPDATE rooms SET last_seq = 4 WHERE id = $1")
        .bind(direct_ab)
        .execute(&pool)
        .await
        .unwrap();
    set_room_sequence(direct_ab, 4).await;
    let (status, recovered) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(recovered["hidden"], false);
    assert_eq!(recovered["max_seq"], 4);
    assert_eq!(recovered["unread_count"], 2);
    let (status, hidden_after_new_message) = call(
        &app,
        "DELETE",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hidden_after_new_message["hidden"], true);
    assert_eq!(hidden_after_new_message["preferences_version"], 4);
    let (_, hidden_through, _): (bool, i64, i64) = sqlx::query_as(
        "SELECT hidden, hidden_through_seq, preferences_version FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ab)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(hidden_through, 4);

    let (status, cleared_hidden) = call(
        &app,
        "POST",
        &format!("/v1/conversations/{direct_ab}/clear"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cleared_hidden["min_seq"], 4);
    assert_eq!(cleared_hidden["last_read_seq"], 4);
    assert_eq!(cleared_hidden["hidden"], true);
    assert_eq!(cleared_hidden["preferences_version"], 5);
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 4);

    let message_5 = next_test_id(7388);
    seed_read_message(&pool, message_5, direct_ab, 5, b, "five", "{}", false).await;
    sqlx::query("UPDATE rooms SET last_seq = 5 WHERE id = $1")
        .bind(direct_ab)
        .execute(&pool)
        .await
        .unwrap();
    set_room_sequence(direct_ab, 5).await;
    let (status, visible_again) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(visible_again["hidden"], false);
    assert_eq!(visible_again["min_seq"], 4);
    assert_eq!(visible_again["max_seq"], 5);
    assert_eq!(visible_again["last_read_seq"], 4);
    assert_eq!(visible_again["unread_count"], 1);
    let (status, ids) = call(
        &app,
        "GET",
        "/v1/conversations/ids",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(ids["room_ids"]
        .as_array()
        .unwrap()
        .iter()
        .any(|id| snowflake_id(id) == direct_ab));

    let (status, missing) = call(
        &app,
        "POST",
        &format!("/v1/conversations/{direct_ab}/clear"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "non-member clear: {missing}");
    assert_eq!(missing["error"]["code"], "conversation_not_found");
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &app,
        "POST",
        &format!("/v1/conversations/{direct_ab}/clear"),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let a_direct_before_clear_all: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ab)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    let a_group_before_clear_all: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    let a_ac_before_clear_all: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ac)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();

    delete_room_sequence(group).await;
    let (status, unavailable) = call(
        &app,
        "POST",
        "/v1/conversations/clear-all",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "clear-all missing sequence: {unavailable}"
    );
    assert_eq!(unavailable["error"]["code"], "message_state_unavailable");
    let a_direct_after_failed_clear_all: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ab)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    let a_group_after_failed_clear_all: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    let a_ac_after_failed_clear_all: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ac)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(a_direct_after_failed_clear_all, a_direct_before_clear_all);
    assert_eq!(a_group_after_failed_clear_all, a_group_before_clear_all);
    assert_eq!(a_ac_after_failed_clear_all, a_ac_before_clear_all);
    set_room_sequence(group, 1).await;

    let (status, cleared_all) = call(
        &app,
        "POST",
        "/v1/conversations/clear-all",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear-all: {cleared_all}");
    assert_eq!(cleared_all["cleared_count"], 3);
    assert_eq!(cleared_all["unchanged_count"], 0);
    let a_rows_after_clear_all: Vec<(SnowflakeId, i64, i64, bool, i64)> = sqlx::query_as(
        "SELECT room_id, min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE user_id = $1 AND left_at IS NULL \
           AND room_id IN ($2, $3, $4) ORDER BY room_id",
    )
    .bind(a)
    .bind(direct_ab)
    .bind(group)
    .bind(direct_ac)
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut expected_versions = [
        (direct_ab, 5, 5, true, 6),
        (group, 1, 1, false, 2),
        (direct_ac, 1, 1, false, 2),
    ];
    expected_versions.sort_by_key(|entry| entry.0);
    assert_eq!(a_rows_after_clear_all.len(), expected_versions.len());
    for (row, expected) in a_rows_after_clear_all.iter().zip(expected_versions.iter()) {
        assert_eq!(
            (row.0, row.1, row.2, row.3, row.4),
            (expected.0, expected.1, expected.2, expected.3, expected.4)
        );
    }
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 5);
    assert_eq!(conversation_changed_count(&pool, a, group).await, 1);
    assert_eq!(conversation_changed_count(&pool, a, direct_ac).await, 1);
    let b_after_clear_all: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ab)
    .bind(b)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_after_clear_all, b_direct_before);
    let c_after_clear_all: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(direct_ac)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(c_after_clear_all, c_direct_before);
    let room_last_seq_after: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT last_seq FROM rooms WHERE id = $1), \
          (SELECT last_seq FROM rooms WHERE id = $2), \
          (SELECT last_seq FROM rooms WHERE id = $3)",
    )
    .bind(direct_ab)
    .bind(group)
    .bind(direct_ac)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(room_last_seq_after.0, 5);
    assert_eq!(room_last_seq_after.1, 1);
    assert_eq!(room_last_seq_after.2, 1);
    assert_eq!(room_last_seq_before, (2, 1, 1));
    let message_count_after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE room_id IN ($1, $2, $3)")
            .bind(direct_ab)
            .bind(group)
            .bind(direct_ac)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(message_count_after, message_count_before + 3);
    let (status, hidden_final) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{direct_ab}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hidden_final["hidden"], true);
    assert_eq!(hidden_final["min_seq"], 5);
    assert_eq!(hidden_final["max_seq"], 5);

    let (status, repeated_clear_all) = call(
        &app,
        "POST",
        "/v1/conversations/clear-all",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(repeated_clear_all["cleared_count"], 0);
    assert_eq!(repeated_clear_all["unchanged_count"], 3);
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 5);

    let race_group = create_group(
        &app,
        &a_token,
        &format!("Clear race {}", next_test_id(7389)),
        &[b],
    )
    .await;
    let race_message = next_test_id(7390);
    seed_read_message(&pool, race_message, race_group, 1, b, "race", "{}", false).await;
    sqlx::query("UPDATE rooms SET last_seq = 1 WHERE id = $1")
        .bind(race_group)
        .execute(&pool)
        .await
        .unwrap();
    set_room_sequence(race_group, 1).await;
    let race_clear_uri = format!("/v1/conversations/{race_group}/clear");
    let race_hide_uri = format!("/v1/conversations/{race_group}");
    let ((clear_status, clear_body), (hide_status, hide_body)) = tokio::join!(
        call(&app, "POST", &race_clear_uri, Some(&a_token), &[], None),
        call(&app, "DELETE", &race_hide_uri, Some(&a_token), &[], None)
    );
    assert_eq!(
        (clear_status, hide_status),
        (StatusCode::OK, StatusCode::OK),
        "clear/hide race: {clear_body} / {hide_body}"
    );
    let race_final: (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT min_seq, last_read_seq, hidden, preferences_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(race_group)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(race_final, (1, 1, true, 3));
    assert_eq!(conversation_changed_count(&pool, a, race_group).await, 2);
    pool.close().await;
}

#[tokio::test]
async fn conversation_batch_update_partial_results_and_db_failure_are_real() {
    let (app, _deps) = test_app(7390).await;
    let pool = db().await;
    let (a, a_token) = identity_user("batcha").await;
    let (b, b_token) = identity_user("batchb").await;
    let (c, c_token) = identity_user("batchc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let direct_ab = create_direct(&app, &a_token, b).await;
    let group = create_group(
        &app,
        &a_token,
        &format!("Batch state {}", next_test_id(7391)),
        &[b],
    )
    .await;
    let direct_ac = create_direct(&app, &a_token, c).await;
    let missing_room = next_test_id(7392);

    let (status, batch) = call(
        &app,
        "POST",
        "/v1/conversations/batch-update",
        Some(&a_token),
        &[],
        Some(json!({
            "updates": [
                {"room_id": group, "group_at_type": 2},
                {"room_id": direct_ab, "pinned": true},
                {"room_id": missing_room, "pinned": true},
                {
                    "room_id": direct_ac,
                    "recv_msg_opt": 2,
                    "expected_preferences_version": 99
                }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "batch: {batch}");
    let items = batch["items"].as_array().expect("batch items");
    assert_eq!(items.len(), 4);
    assert_eq!(items[0]["room_id"], group.to_string());
    assert_eq!(items[0]["ok"], false);
    assert_eq!(items[0]["error"]["code"], "conversation_field_read_only");
    assert_eq!(items[1]["room_id"], direct_ab.to_string());
    assert_eq!(items[1]["ok"], true);
    assert_eq!(items[1]["conversation"]["pinned"], true);
    assert_eq!(items[1]["conversation"]["preferences_version"], 2);
    assert_eq!(items[2]["room_id"], missing_room.to_string());
    assert_eq!(items[2]["ok"], false);
    assert_eq!(items[2]["error"]["code"], "conversation_not_found");
    assert_eq!(items[3]["room_id"], direct_ac.to_string());
    assert_eq!(items[3]["ok"], false);
    assert_eq!(items[3]["error"]["code"], "conversation_version_conflict");
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 1);
    assert_eq!(conversation_changed_count(&pool, a, group).await, 0);
    assert_eq!(conversation_changed_count(&pool, a, direct_ac).await, 0);
    let rows: Vec<(SnowflakeId, bool, i16, String, i64)> = sqlx::query_as(
        "SELECT room_id, pinned, recv_msg_opt, attached_info, preferences_version \
         FROM room_members WHERE user_id = $1 AND left_at IS NULL \
           AND room_id IN ($2, $3, $4) ORDER BY room_id",
    )
    .bind(a)
    .bind(direct_ab)
    .bind(group)
    .bind(direct_ac)
    .fetch_all(&pool)
    .await
    .unwrap();
    for row in &rows {
        if row.0 == direct_ab {
            assert_eq!((row.1, row.2, row.3.as_str(), row.4), (true, 0, "", 2));
        } else {
            assert_eq!((row.1, row.2, row.3.as_str(), row.4), (false, 0, "", 1));
        }
    }

    let updates = (0..101)
        .map(|_| json!({"room_id": direct_ab, "pinned": true}))
        .collect::<Vec<_>>();
    let invalid_requests = vec![
        (json!({"updates": []}), "empty updates"),
        (json!({"updates": updates}), "too many updates"),
        (
            json!({"updates": [
                {"room_id": direct_ab, "pinned": true},
                {"room_id": direct_ab, "pinned": false}
            ]}),
            "duplicate room_id",
        ),
        (
            json!({"updates": [{"room_id": direct_ab, "pinned": true}], "extra": 1}),
            "unknown request field",
        ),
        (
            json!({"updates": [{"room_id": direct_ab, "pinned": true, "extra": 1}]}),
            "unknown item field",
        ),
        (json!({"updates": [{"pinned": true}]}), "missing room_id"),
        (
            json!({"updates": [{"room_id": "not-a-snowflake", "pinned": true}]}),
            "invalid room_id",
        ),
    ];
    for (body, label) in invalid_requests {
        let (status, error) = call(
            &app,
            "POST",
            "/v1/conversations/batch-update",
            Some(&a_token),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}: {error}");
        assert_eq!(
            error["error"]["code"], "invalid_request",
            "{label}: {error}"
        );
    }
    assert_eq!(conversation_changed_count(&pool, a, direct_ab).await, 1);
    assert_eq!(conversation_changed_count(&pool, a, group).await, 0);
    assert_eq!(conversation_changed_count(&pool, a, direct_ac).await, 0);

    let control_before: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT last_control_seq FROM user_sync_counters WHERE user_id = $1), 0)",
    )
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    let conflicting_seq = control_before + 1;
    sqlx::query(
        "INSERT INTO user_control_events \
         (user_id, control_seq, room_id, event_type, membership_epoch, acl_version) \
         VALUES ($1, $2, $3, 'room.added', 1, 1)",
    )
    .bind(a)
    .bind(conflicting_seq)
    .bind(group)
    .execute(&pool)
    .await
    .expect("insert future control event to force a real DB conflict");
    let (status, failed_batch) = call(
        &app,
        "POST",
        "/v1/conversations/batch-update",
        Some(&a_token),
        &[],
        Some(json!({"updates": [{"room_id": group, "attached_info": "rolled-back"}]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "forced DB failure: {failed_batch}"
    );
    assert_eq!(failed_batch["error"]["code"], "internal_error");
    let (group_attached, group_version): (String, i64) = sqlx::query_as(
        "SELECT attached_info, preferences_version FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((group_attached.as_str(), group_version), ("", 1));
    assert_eq!(conversation_changed_count(&pool, a, group).await, 0);
    let control_after: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT last_control_seq FROM user_sync_counters WHERE user_id = $1), 0)",
    )
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(control_after, control_before);
    sqlx::query("DELETE FROM user_control_events WHERE user_id = $1 AND control_seq = $2")
        .bind(a)
        .bind(conflicting_seq)
        .execute(&pool)
        .await
        .unwrap();
    let _ = (b_token, c_token);
    pool.close().await;
}

#[tokio::test]
async fn conversation_message_max_seq_and_by_seq_reads_are_real() {
    let (app, _deps) = test_app(7410).await;
    let pool = db().await;
    let (_a, a_username, a_token1) = register_account("seqreada", "message reads web").await;
    let a_token2 = login_existing(&a_username, "message reads win32").await;
    let (b, b_token) = identity_user("seqreadb").await;
    let (_c, c_token) = identity_user("seqreadc").await;
    make_friends(&app, &a_token1, &b_token, b).await;
    let group = create_group(
        &app,
        &a_token1,
        &format!("Message reads {}", next_test_id(7411)),
        &[b],
    )
    .await;
    let message_1 = next_test_id(7412);
    let message_2 = next_test_id(7413);
    let message_3 = next_test_id(7414);
    seed_read_message(&pool, message_1, group, 1, b, "one", "{}", false).await;
    seed_read_message(&pool, message_2, group, 2, b, "two", "{}", false).await;
    seed_read_message(&pool, message_3, group, 3, b, "three", "{}", false).await;
    sqlx::query("UPDATE rooms SET last_seq = 3 WHERE id = $1")
        .bind(group)
        .execute(&pool)
        .await
        .unwrap();
    set_room_sequence(group, 5).await;

    let (status, max_seq) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group}/messages/max-seq"),
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "max-seq: {max_seq}");
    assert_eq!(snowflake_id(&max_seq["room_id"]), group);
    assert_eq!(max_seq["max_seq"], 5);
    let (status, max_seq_second_device) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group}/messages/max-seq"),
        Some(&a_token2),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(max_seq_second_device["max_seq"], 5);
    let (status, max_nonmember) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group}/messages/max-seq"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "non-member max-seq: {max_nonmember}"
    );
    assert_eq!(max_nonmember["error"]["code"], "conversation_not_found");
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group}/messages/max-seq"),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    delete_room_sequence(group).await;
    let (status, unavailable) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{group}/messages/max-seq"),
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(unavailable["error"]["code"], "message_state_unavailable");
    let (status, persisted_by_seq) = call(
        &app,
        "POST",
        "/v1/messages/by-seq",
        Some(&a_token1),
        &[],
        Some(json!({"room_id": group, "seqs": [1]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "persisted by-seq without Redis: {persisted_by_seq}"
    );
    assert_eq!(persisted_by_seq["messages"].as_array().unwrap().len(), 1);
    set_room_sequence(group, 5).await;

    let (status, by_seq) = call(
        &app,
        "POST",
        "/v1/messages/by-seq",
        Some(&a_token1),
        &[],
        Some(json!({"room_id": group, "seqs": [3, 1, 99, 2, 4]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "by-seq: {by_seq}");
    let messages = by_seq["messages"].as_array().expect("by-seq messages");
    assert_eq!(messages.len(), 3);
    assert_eq!(
        messages
            .iter()
            .map(|message| message["room_seq"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(
        messages
            .iter()
            .map(|message| message["content"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["one", "two", "three"]
    );
    assert_eq!(
        by_seq["omitted_seqs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![4, 99]
    );

    let invalid_by_seq = [
        (json!({"room_id": group, "seqs": []}), "empty"),
        (json!({"room_id": group, "seqs": [1, 1]}), "duplicate"),
        (json!({"room_id": group, "seqs": [0]}), "zero"),
        (
            json!({"room_id": group, "seqs": (1..=201).collect::<Vec<i64>>()}),
            "too many",
        ),
    ];
    for (body, label) in invalid_by_seq {
        let (status, error) = call(
            &app,
            "POST",
            "/v1/messages/by-seq",
            Some(&a_token1),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}: {error}");
        assert_eq!(error["error"]["code"], "invalid_request");
    }
    let (status, nonmember_by_seq) = call(
        &app,
        "POST",
        "/v1/messages/by-seq",
        Some(&c_token),
        &[],
        Some(json!({"room_id": group, "seqs": [1]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "non-member by-seq: {nonmember_by_seq}"
    );
    assert_eq!(nonmember_by_seq["error"]["code"], "not_room_member");

    let (status, read) = call(
        &app,
        "PUT",
        &format!("/v1/conversations/{group}/read"),
        Some(&a_token1),
        &[],
        Some(json!({"target": "messages", "message_ids": [message_1, message_3]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "group messages read: {read}");
    assert_eq!(read["last_read_seq"], 3);
    let (status, read_state_other_device) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{group}/read-state"),
        Some(&a_token2),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read_state_other_device["last_read_seq"], 3);
    assert_eq!(read_state_other_device["max_seq"], 5);
    let (status, b_read_state) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{group}/read-state"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b_read_state["last_read_seq"], 0);

    let (status, cleared) = call(
        &app,
        "POST",
        &format!("/v1/conversations/{group}/clear"),
        Some(&a_token1),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear: {cleared}");
    assert_eq!(cleared["min_seq"], 5);
    let (status, cleared_by_seq) = call(
        &app,
        "POST",
        "/v1/messages/by-seq",
        Some(&a_token1),
        &[],
        Some(json!({"room_id": group, "seqs": [1, 2, 3]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cleared_by_seq["messages"].as_array().unwrap().len(), 0);
    assert_eq!(
        cleared_by_seq["omitted_seqs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    let (status, b_by_seq) = call(
        &app,
        "POST",
        "/v1/messages/by-seq",
        Some(&b_token),
        &[],
        Some(json!({"room_id": group, "seqs": [1, 2]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b_by_seq["messages"].as_array().unwrap().len(), 2);
    assert_eq!(b_by_seq["omitted_seqs"].as_array().unwrap().len(), 0);
    pool.close().await;
}

#[tokio::test]
async fn conversation_preference_read_paths_are_real() {
    let (app, _deps) = test_app(7420).await;
    let pool = db().await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");

    let (a, _a_username, a_token) = register_account("prefa", "preference a").await;
    let (b, b_token) = identity_user("prefb").await;
    let (c, c_token) = identity_user("prefc").await;
    let (d, _d_token) = identity_user("prefd").await;

    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let direct_ab = create_direct(&app, &a_token, b).await;
    let group_abc = create_group(
        &app,
        &a_token,
        &format!("Preference test {}", next_test_id(7421)),
        &[b, c],
    )
    .await;

    for (response, label) in [
        (
            call(
                &app,
                "PATCH",
                &format!("/v1/conversations/{direct_ab}"),
                Some(&b_token),
                &[],
                Some(json!({"pinned": true})),
            )
            .await,
            "pin direct conversation",
        ),
        (
            call(
                &app,
                "PATCH",
                &format!("/v1/conversations/{group_abc}"),
                Some(&b_token),
                &[],
                Some(json!({"recv_msg_opt": 1})),
            )
            .await,
            "set b group receive option",
        ),
        (
            call(
                &app,
                "PATCH",
                &format!("/v1/conversations/{group_abc}"),
                Some(&c_token),
                &[],
                Some(json!({"recv_msg_opt": 2})),
            )
            .await,
            "set c group receive option",
        ),
    ] {
        let (status, body) = response;
        assert_eq!(status, StatusCode::OK, "{label}: {body}");
    }

    // Service credentials are required; user tokens are not an internal
    // caller identity and cannot read an arbitrary owner's sets.
    for (uri, bearer) in [
        (
            format!("/internal/v1/users/{b}/conversations/pinned-ids"),
            None,
        ),
        (
            format!("/internal/v1/users/{b}/conversations/pinned-ids"),
            Some(b_token.as_str()),
        ),
        (
            format!("/internal/v1/users/{b}/conversations/not-notify-ids"),
            Some(b_token.as_str()),
        ),
    ] {
        let (status, _) = call(&app, "GET", &uri, bearer, &[], None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
    }
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/conversations/offline-push-candidates",
        Some(&b_token),
        &[],
        Some(json!({"room_id": group_abc, "user_ids": [a, b, c]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, pinned) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{b}/conversations/pinned-ids"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "pinned ids: {pinned}");
    assert_eq!(
        pinned["room_ids"]
            .as_array()
            .expect("pinned room ids")
            .iter()
            .map(|value| snowflake_id(value))
            .collect::<Vec<_>>(),
        vec![direct_ab]
    );
    assert!(pinned["snapshot_at"].as_str().is_some());

    let (status, not_notify) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{b}/conversations/not-notify-ids"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "not-notify ids: {not_notify}");
    assert_eq!(
        not_notify["room_ids"]
            .as_array()
            .expect("not-notify room ids")
            .iter()
            .map(|value| snowflake_id(value))
            .collect::<Vec<_>>(),
        vec![group_abc]
    );

    let (status, candidates) = call(
        &app,
        "POST",
        "/internal/v1/conversations/offline-push-candidates",
        Some(&service_token),
        &[],
        Some(json!({"room_id": group_abc, "user_ids": [a, b, c, d]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "offline push candidates: {candidates}"
    );
    assert_eq!(
        candidates["user_ids"]
            .as_array()
            .expect("candidate user ids")
            .iter()
            .map(|value| snowflake_id(value))
            .collect::<Vec<_>>(),
        vec![a]
    );

    // The session receive option is also the current input to Notifications'
    // final authorization endpoint: both 1 and 2 are rejected for the same
    // active room while the account-level check remains a separate caller step.
    let notifications_token = env("SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN");
    let eligibility_message = next_test_id(7422);
    let (status, eligibility) = call(
        &app,
        "POST",
        "/internal/v1/notifications/push-eligibility",
        Some(&notifications_token),
        &[],
        Some(json!({"items": [
            {
                "intent_id": next_test_id(7423),
                "message_id": eligibility_message,
                "room_id": group_abc,
                "room_seq": 1,
                "target_user_id": b
            },
            {
                "intent_id": next_test_id(7424),
                "message_id": eligibility_message,
                "room_id": group_abc,
                "room_seq": 1,
                "target_user_id": c
            }
        ]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "eligibility: {eligibility}");
    for item in eligibility["items"].as_array().expect("eligibility items") {
        assert_eq!(item["status"], "ineligible");
        assert_eq!(item["reason"], "recv_opt_blocked");
    }

    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/conversations/{group_abc}"),
        Some(&b_token),
        &[],
        Some(json!({"recv_msg_opt": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, candidates) = call(
        &app,
        "POST",
        "/internal/v1/conversations/offline-push-candidates",
        Some(&service_token),
        &[],
        Some(json!({"room_id": group_abc, "user_ids": [c, b, a, d]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "offline push candidates after setting change: {candidates}"
    );
    assert_eq!(
        candidates["user_ids"]
            .as_array()
            .expect("candidate user ids")
            .iter()
            .map(|value| snowflake_id(value))
            .collect::<Vec<_>>(),
        vec![b, a]
    );
    let (status, eligibility) = call(
        &app,
        "POST",
        "/internal/v1/notifications/push-eligibility",
        Some(&notifications_token),
        &[],
        Some(json!({"items": [{
            "intent_id": next_test_id(7425),
            "message_id": eligibility_message,
            "room_id": group_abc,
            "room_seq": 1,
            "target_user_id": b
        }]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "eligibility after reset: {eligibility}"
    );
    assert_ne!(
        eligibility["items"][0]["reason"], "recv_opt_blocked",
        "the current receive option is no longer blocking this target"
    );
    let (status, not_notify) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{b}/conversations/not-notify-ids"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "not-notify ids after reset: {not_notify}"
    );
    assert!(not_notify["room_ids"].as_array().unwrap().is_empty());

    let (status, pinned) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{b}/conversations/pinned-ids"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        pinned["room_ids"].as_array().unwrap().len(),
        1,
        "direct conversation remains pinned"
    );

    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/conversations/{group_abc}"),
        Some(&b_token),
        &[],
        Some(json!({"pinned": true, "recv_msg_opt": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let membership_epoch: i64 = sqlx::query_scalar(
        "SELECT membership_epoch FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(group_abc)
    .bind(b)
    .fetch_one(&pool)
    .await
    .expect("active membership epoch");
    let (status, removed) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group_abc}/members/{b}?expected_epoch={membership_epoch}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "remove b: {removed}");

    let (status, pinned) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{b}/conversations/pinned-ids"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "pinned ids after removal: {pinned}");
    assert_eq!(
        pinned["room_ids"]
            .as_array()
            .expect("pinned room ids")
            .iter()
            .map(|value| snowflake_id(value))
            .collect::<Vec<_>>(),
        vec![direct_ab]
    );
    let (status, not_notify) = call(
        &app,
        "GET",
        &format!("/internal/v1/users/{b}/conversations/not-notify-ids"),
        Some(&service_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        not_notify["room_ids"].as_array().unwrap().is_empty(),
        "removed membership is not an active not-notify conversation"
    );

    for (body, label) in [
        (json!({"room_id": group_abc, "user_ids": []}), "empty"),
        (
            json!({"room_id": group_abc, "user_ids": [a, a]}),
            "duplicate",
        ),
        (
            json!({"room_id": group_abc, "user_ids": vec![a; 1001]}),
            "too many",
        ),
        (
            json!({"room_id": group_abc, "user_ids": [a], "extra": true}),
            "unknown field",
        ),
    ] {
        let (status, error) = call(
            &app,
            "POST",
            "/internal/v1/conversations/offline-push-candidates",
            Some(&service_token),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}: {error}");
        assert_eq!(error["error"]["code"], "invalid_request", "{label}");
    }

    pool.close().await;
}

fn spawn_retention_worker() -> TestWorker {
    TestWorker::spawn(
        "conversation-retention",
        env!("CARGO_BIN_EXE_collaboration-conversation-retention"),
        &[
            ("SYNCWAVE_RETENTION_POLL_MS", "25"),
            ("SYNCWAVE_RETENTION_BATCH_SIZE", "100"),
        ],
    )
}

fn spawn_search_worker() -> TestWorker {
    TestWorker::spawn(
        "search-worker",
        env!("CARGO_BIN_EXE_collaboration-search-worker"),
        &[
            ("SYNCWAVE_SEARCH_POLL_MS", "25"),
            ("SYNCWAVE_SEARCH_RETRY_BASE_MS", "100"),
        ],
    )
}

async fn wait_retention_min_seq(
    pool: &PgPool,
    worker: &mut TestWorker,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
    expected: i64,
) {
    let deadline = Instant::now() + StdDuration::from_secs(20);
    loop {
        worker.assert_running();
        let min_seq: i64 = sqlx::query_scalar(
            "SELECT min_seq FROM room_members \
             WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
        )
        .bind(room_id)
        .bind(user_id)
        .fetch_one(pool)
        .await
        .expect("read retention min_seq");
        if min_seq >= expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "retention min_seq for {user_id} in {room_id} did not reach {expected}"
        );
        tokio::time::sleep(StdDuration::from_millis(20)).await;
    }
}

async fn wait_search_documents(
    pool: &PgPool,
    worker: &mut TestWorker,
    room_id: SnowflakeId,
    expected: i64,
) {
    let deadline = Instant::now() + StdDuration::from_secs(20);
    loop {
        worker.assert_running();
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM message_search_documents WHERE room_id = $1")
                .bind(room_id)
                .fetch_one(pool)
                .await
                .expect("count search documents");
        if count >= expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "search documents for {room_id} did not reach {expected}"
        );
        tokio::time::sleep(StdDuration::from_millis(20)).await;
    }
}

async fn seed_retention_file_message(
    pool: &PgPool,
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender: SnowflakeId,
    file_id: SnowflakeId,
    age_seconds: i64,
) {
    let content = format!("{{\"file_id\":\"{file_id}\"}}");
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, created_at) \
         VALUES ($1, $2, $3, $4, $5, decode(repeat('ab', 32), 'hex'), \
                 'file', $6, now() - make_interval(secs => $7::double precision))",
    )
    .bind(message_id)
    .bind(room_id)
    .bind(room_seq)
    .bind(sender)
    .bind(format!("retention-file-{message_id}"))
    .bind(content)
    .bind(age_seconds)
    .execute(pool)
    .await
    .expect("seed retention file message");
}

#[tokio::test]
async fn retention_cleanup_is_consistent_across_conversation_history_search_file_and_push_paths() {
    let (app, _deps) = test_app(7430).await;
    let pool = db().await;
    let (a, _a_username, a_token) = register_account("reta", "retention a").await;
    let (b, _b_username, b_token) = register_account("retb", "retention b").await;
    let (c, _c_username, _c_token) = register_account("retc", "retention c").await;
    let generator = IdGenerator::new(IdNamespace::Test, 7432).expect("retention test IDs");
    let room_id = generator.next().expect("room id");
    let message_old_text = generator.next().expect("old text id");
    let message_old_file = generator.next().expect("old file id");
    let message_recent_text = generator.next().expect("recent text id");
    let file_id = generator.next().expect("file id");
    let intent_a = generator.next().expect("intent a");
    let intent_b = generator.next().expect("intent b");

    sqlx::query("INSERT INTO rooms (id, type, name, created_by) VALUES ($1, 'group', $2, $3)")
        .bind(room_id)
        .bind(format!("retention-api-{room_id}"))
        .bind(a)
        .execute(&pool)
        .await
        .expect("seed retention room");
    for (user_id, role) in [(a, "owner"), (b, "member"), (c, "member")] {
        sqlx::query(
            "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
             VALUES ($1, $2, 1, $3, 0, 0)",
        )
        .bind(room_id)
        .bind(user_id)
        .bind(role)
        .execute(&pool)
        .await
        .expect("seed retention member");
    }

    seed_read_message(
        &pool,
        message_old_text,
        room_id,
        1,
        c,
        "retentionoldtoken old text",
        "{}",
        false,
    )
    .await;
    sqlx::query("UPDATE messages SET created_at = now() - interval '10 minutes' WHERE id = $1")
        .bind(message_old_text)
        .execute(&pool)
        .await
        .expect("age old text message");
    seed_retention_file_message(&pool, message_old_file, room_id, 2, c, file_id, 600).await;
    seed_read_message(
        &pool,
        message_recent_text,
        room_id,
        3,
        c,
        "retentionrecenttoken recent text",
        "{}",
        false,
    )
    .await;
    sqlx::query("UPDATE rooms SET last_seq = 3, last_activity_at = now() WHERE id = $1")
        .bind(room_id)
        .execute(&pool)
        .await
        .expect("set retention room sequence");
    set_room_sequence(room_id, 3).await;
    let (status, policy) = call(
        &app,
        "PATCH",
        &format!("/v1/conversations/{room_id}"),
        Some(&a_token),
        &[],
        Some(json!({"is_msg_destruct": true, "msg_destruct_time": 300})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "set retention policy: {policy}");
    assert_eq!(policy["preferences_version"], 2);

    for message_id in [message_old_text, message_old_file, message_recent_text] {
        sqlx::query(
            "INSERT INTO message_search_tasks (message_id, message_version, operation) \
             VALUES ($1, 1, 'upsert') ON CONFLICT (message_id, message_version, operation) DO NOTHING",
        )
        .bind(message_id)
        .execute(&pool)
        .await
        .expect("insert retention search task");
    }

    let mut search_worker = spawn_search_worker();
    wait_search_documents(&pool, &mut search_worker, room_id, 3).await;
    let mut retention_worker = spawn_retention_worker();
    wait_retention_min_seq(&pool, &mut retention_worker, room_id, a, 2).await;
    retention_worker.assert_running();

    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT min_seq FROM room_members \
             WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
        )
        .bind(room_id)
        .bind(b)
        .fetch_one(&pool)
        .await
        .expect("read B min_seq"),
        0,
        "B is not subject to A's retention"
    );
    assert_eq!(
        conversation_changed_count(&pool, a, room_id).await,
        2,
        "PATCH plus one retention advance"
    );
    assert_eq!(conversation_changed_count(&pool, b, room_id).await, 0);

    let (status, a_view) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{room_id}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "A conversation view: {a_view}");
    assert_eq!(a_view["min_seq"], 2);
    assert_eq!(a_view["last_read_seq"], 2);
    assert_eq!(a_view["unread_count"], 1);
    assert_eq!(a_view["latest_message"]["room_seq"], 3);
    assert!(a_view["latest_msg_destruct_time"].is_string());
    assert_eq!(a_view["preferences_version"], 3);
    let (status, b_view) = call(
        &app,
        "GET",
        &format!("/v1/conversations/{room_id}"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "B conversation view: {b_view}");
    assert_eq!(b_view["min_seq"], 0);
    assert_eq!(b_view["unread_count"], 3);
    assert_eq!(b_view["latest_message"]["room_seq"], 3);
    assert!(b_view["latest_msg_destruct_time"].is_null());

    let (status, a_history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?limit=10"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "A history: {a_history}");
    let (status, b_history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?limit=10"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "B history: {b_history}");
    let history_seqs = |response: &Value| {
        let mut seqs = response["items"]
            .as_array()
            .expect("history items")
            .iter()
            .map(|item| item["room_seq"].as_i64().expect("history room_seq"))
            .collect::<Vec<_>>();
        seqs.sort_unstable();
        seqs
    };
    assert_eq!(history_seqs(&a_history), vec![3]);
    assert_eq!(history_seqs(&b_history), vec![1, 2, 3]);

    let search_body = json!({
        "query": "retentionold",
        "room_ids": [room_id.to_string()],
        "content_types": ["text/plain"]
    });
    let (status, a_search) = call(
        &app,
        "POST",
        "/v1/messages/search",
        Some(&a_token),
        &[],
        Some(search_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "A search: {a_search}");
    let (status, b_search) = call(
        &app,
        "POST",
        "/v1/messages/search",
        Some(&b_token),
        &[],
        Some(search_body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "B search: {b_search}");
    assert!(a_search["messages"].as_array().unwrap().is_empty());
    let b_matches = b_search["messages"].as_array().unwrap();
    assert_eq!(b_matches.len(), 1);
    assert_eq!(b_matches[0]["id"], message_old_text.to_string());

    let grant_body = json!({
        "items": [{
            "file_id": file_id.to_string(),
            "context": {"kind": "message", "message_id": message_old_file.to_string()}
        }]
    });
    let (status, a_grants) = call(
        &app,
        "POST",
        "/v1/file-grants",
        Some(&a_token),
        &[],
        Some(grant_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "A file grants: {a_grants}");
    assert!(a_grants["grants"].as_array().unwrap().is_empty());
    let (status, b_grants) = call(
        &app,
        "POST",
        "/v1/file-grants",
        Some(&b_token),
        &[],
        Some(grant_body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "B file grants: {b_grants}");
    let b_grants = b_grants["grants"].as_array().unwrap();
    assert_eq!(b_grants.len(), 1);
    assert_eq!(b_grants[0]["file_id"], file_id.to_string());

    let notifications_token = env("SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN");
    let eligibility_body = json!({
        "items": [
            {
                "intent_id": intent_a.to_string(),
                "message_id": message_old_text.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 1,
                "target_user_id": a.to_string()
            },
            {
                "intent_id": intent_b.to_string(),
                "message_id": message_old_text.to_string(),
                "room_id": room_id.to_string(),
                "room_seq": 1,
                "target_user_id": b.to_string()
            }
        ]
    });
    let (status, eligibility) = call(
        &app,
        "POST",
        "/internal/v1/notifications/push-eligibility",
        Some(&notifications_token),
        &[],
        Some(eligibility_body),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "push eligibility after retention: {eligibility}"
    );
    let items = eligibility["items"].as_array().expect("eligibility items");
    assert_eq!(items[0]["status"], "ineligible");
    assert_eq!(items[0]["reason"], "conversation_cleared");
    assert_eq!(items[1]["status"], "eligible");
    assert_eq!(items[1]["reason"], "eligible");

    let realtime_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let a_device = next_test_id(7438).to_string();
    let a_session = next_test_id(7439).to_string();
    let a_id = a.to_string();
    let (status, a_sync) = call(
        &app,
        "GET",
        "/internal/v1/sync?limit=100",
        Some(&realtime_token),
        &[
            ("x-syncwave-user-id", a_id.as_str()),
            ("x-syncwave-device-id", a_device.as_str()),
            ("x-syncwave-session-id", a_session.as_str()),
        ],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "A conversation sync after retention: {a_sync}"
    );
    let a_sync_items = a_sync["conversations"]["items"]
        .as_array()
        .expect("A sync conversations");
    let a_sync_room = a_sync_items
        .iter()
        .find(|item| item["room_id"] == room_id.to_string())
        .expect("A's retained room in sync");
    assert_eq!(
        a_sync_room, &a_view,
        "sync conversation view must match the HTTP ConversationView after retention"
    );
    assert_eq!(a_sync_room["min_seq"], 2);
    assert_eq!(a_sync_room["max_seq"], 3);
    assert_eq!(a_sync_room["latest_msg_destruct_time"].is_string(), true);
    let b_device = next_test_id(7440).to_string();
    let b_session = next_test_id(7441).to_string();
    let b_id = b.to_string();
    let (status, b_sync) = call(
        &app,
        "GET",
        "/internal/v1/sync?limit=100",
        Some(&realtime_token),
        &[
            ("x-syncwave-user-id", b_id.as_str()),
            ("x-syncwave-device-id", b_device.as_str()),
            ("x-syncwave-session-id", b_session.as_str()),
        ],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "B conversation sync after A retention: {b_sync}"
    );
    let b_sync_room = b_sync["conversations"]["items"]
        .as_array()
        .expect("B sync conversations")
        .iter()
        .find(|item| item["room_id"] == room_id.to_string())
        .expect("B's room in sync");
    assert_eq!(b_sync_room, &b_view);
    assert_eq!(b_sync_room["min_seq"], 0);

    retention_worker.stop();
    search_worker.stop();
    delete_room_sequence(room_id).await;
    pool.close().await;
}
