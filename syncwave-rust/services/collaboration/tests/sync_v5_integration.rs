//! Final /v1/sync v5 real PostgreSQL/Identity integration coverage.
use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::time::Duration as StdDuration;
use syncwave_collaboration::build_router_with_pool;
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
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

async fn test_app(instance_id: u16) -> (Router, PgPool) {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(StdDuration::from_secs(5))
        .connect(&env("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("collaboration runtime db");
    let app = build_router_with_pool(pool.clone(), test_generator(instance_id))
        .await
        .expect("real Collaboration assembly must succeed");
    (app, pool)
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
            "device": {"name": "G2 sync v3 test", "platform": "test"}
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

async fn identity_rest(
    method: &str,
    path: &str,
    access_token: &str,
    body: Option<Value>,
) -> (reqwest::StatusCode, Value) {
    let base = env("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let client = reqwest::Client::new();
    let method = reqwest::Method::from_bytes(method.as_bytes()).expect("valid HTTP method");
    let mut request = client
        .request(method, format!("{base}{path}"))
        .bearer_auth(access_token);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("real Identity HTTP request");
    let status = response.status();
    let text = response
        .text()
        .await
        .expect("real Identity HTTP response body");
    let value = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).expect("real Identity HTTP JSON response")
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

fn items(page: &Value, segment: &str) -> Vec<Value> {
    page[segment]["items"].as_array().unwrap().clone()
}

const SYNC_V5_SEGMENTS: [&str; 13] = [
    "control",
    "rooms",
    "conversations",
    "profile",
    "user_commands",
    "client_configs",
    "groups",
    "group_members",
    "group_join_requests",
    "contacts",
    "friend_requests",
    "blocks",
    "sticker_favorites",
];

async fn sync_full_round(
    app: &Router,
    service_token: &str,
    user: SnowflakeId,
    device: SnowflakeId,
    session: SnowflakeId,
    since: Option<&str>,
    limit: i64,
) -> (Value, String, usize) {
    let mut current = since.map(str::to_string);
    let mut groups = Vec::new();
    let mut group_members = Vec::new();
    let mut group_join_requests = Vec::new();
    let mut profile = Vec::new();
    let mut user_commands = Vec::new();
    let mut client_configs = Vec::new();
    let mut control = Vec::new();
    let mut rooms = Vec::new();
    let mut conversations = Vec::new();
    let mut contacts = Vec::new();
    let mut friend_requests = Vec::new();
    let mut blocks = Vec::new();
    let mut sticker_favorites = Vec::new();
    let mut pages = 0usize;
    loop {
        let (status, page) = sync_call(
            app,
            service_token,
            user,
            device,
            session,
            current.as_deref(),
            limit,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "sync v5 page: {page}");
        let mut segment_keys: Vec<&str> = page
            .as_object()
            .expect("sync page object")
            .keys()
            .map(String::as_str)
            .collect();
        segment_keys.sort_unstable();
        let mut expected_keys = SYNC_V5_SEGMENTS.to_vec();
        expected_keys.push("token");
        expected_keys.sort_unstable();
        assert_eq!(
            segment_keys, expected_keys,
            "only the final sync segments may be emitted"
        );
        groups.extend(items(&page, "groups"));
        group_members.extend(items(&page, "group_members"));
        group_join_requests.extend(items(&page, "group_join_requests"));
        profile.extend(items(&page, "profile"));
        user_commands.extend(items(&page, "user_commands"));
        client_configs.extend(items(&page, "client_configs"));
        control.extend(items(&page, "control"));
        rooms.extend(items(&page, "rooms"));
        conversations.extend(items(&page, "conversations"));
        contacts.extend(items(&page, "contacts"));
        friend_requests.extend(items(&page, "friend_requests"));
        blocks.extend(items(&page, "blocks"));
        sticker_favorites.extend(items(&page, "sticker_favorites"));
        current = Some(page["token"].as_str().expect("sync token").to_string());
        pages += 1;
        let round_complete = SYNC_V5_SEGMENTS
            .iter()
            .all(|segment| page[*segment]["has_more"].as_bool() == Some(false));
        if round_complete {
            break;
        }
        assert!(
            pages < 500,
            "sync v5 pagination did not complete after {pages} pages"
        );
    }
    (
        json!({
            "groups": groups,
            "group_members": group_members,
            "group_join_requests": group_join_requests,
            "profile": profile,
            "user_commands": user_commands,
            "client_configs": client_configs,
            "control": control,
            "rooms": rooms,
            "conversations": conversations,
            "contacts": contacts,
            "friend_requests": friend_requests,
            "blocks": blocks,
            "sticker_favorites": sticker_favorites,
        }),
        current.expect("completed sync token"),
        pages,
    )
}

fn group_item(round: &Value, room_id: SnowflakeId) -> Option<&Value> {
    round["groups"]
        .as_array()?
        .iter()
        .find(|item| snowflake_id(&item["id"]) == room_id)
}

fn group_member_item(round: &Value, room_id: SnowflakeId, user_id: SnowflakeId) -> Option<&Value> {
    round["group_members"].as_array()?.iter().find(|item| {
        snowflake_id(&item["room_id"]) == room_id && snowflake_id(&item["user_id"]) == user_id
    })
}

async fn create_sync_group(
    app: &Router,
    token: &str,
    name: &str,
    member_ids: &[SnowflakeId],
    need_verification: i64,
) -> Value {
    let (status, body) = call(
        app,
        "POST",
        "/v1/rooms",
        Some(token),
        &[],
        Some(json!({
            "type": "group",
            "name": name,
            "member_ids": member_ids,
            "need_verification": need_verification,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create group: {body}");
    body
}

#[tokio::test]
async fn sync_v5_enumerates_contacts_requests_blocks_with_pagination() {
    let (app, pool) = test_app(5051).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("sa").await;
    let (b, b_token) = identity_user("sb").await;
    let (c, c_token) = identity_user("sc").await;
    let (d, d_token) = identity_user("sd").await;
    let (e, _e_token) = identity_user("se").await;
    let (f, f_token) = identity_user("sf").await;
    let (g, _g_token) = identity_user("sg").await;
    let _ = (&c_token, &d_token);
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &a_token, &d_token, d).await;
    // A sets one private remark; C and D stay unremarkable.
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/contacts/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"remark": "bee"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Pending requests in both directions (E has not answered, A has not answered F).
    let (status, outgoing) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": e, "message": "hi E"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "outgoing: {outgoing}");
    let outgoing_id = snowflake_id(&outgoing["request"]["id"]);
    let (status, incoming) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&f_token),
        &[],
        Some(json!({"target_id": a, "message": "hi A"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "incoming: {incoming}");
    let incoming_id = snowflake_id(&incoming["request"]["id"]);
    // A blocks G (also removes nothing else because they were not friends).
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{g}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Full round with limit=1 forces pagination across contacts and friend_requests.
    let device = next_test_id(5052);
    let session = next_test_id(5053);
    let mut since: Option<String> = None;
    let mut contacts = Vec::new();
    let mut friend_requests = Vec::new();
    let mut blocks = Vec::new();
    let mut round_complete_token: Option<String> = None;
    for page_index in 0..20 {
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
        assert!(token.starts_with("v5."), "token prefix: {token}");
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
                "segment {segment} items missing: {page}"
            );
            assert!(page[segment]["has_more"].is_boolean());
        }
        contacts.extend(items(&page, "contacts"));
        friend_requests.extend(items(&page, "friend_requests"));
        blocks.extend(items(&page, "blocks"));
        let round_done = [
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
        if round_done {
            round_complete_token = Some(token);
            break;
        }
    }
    let complete_token = round_complete_token.expect("sync round must complete");
    assert_eq!(contacts.len(), 3, "contacts: {contacts:?}");
    assert_eq!(friend_requests.len(), 2, "requests: {friend_requests:?}");
    assert_eq!(blocks.len(), 1, "blocks: {blocks:?}");
    let contact_ids: Vec<SnowflakeId> = contacts
        .iter()
        .map(|item| snowflake_id(&item["user_id"]))
        .collect();
    assert_eq!(
        contact_ids,
        vec![b, c, d],
        "contacts are keyset ordered by user id"
    );
    for contact in &contacts {
        let object = contact.as_object().unwrap();
        assert_eq!(object.len(), 3, "contact shape: {contact}");
        assert!(contact["created_at"].is_string());
    }
    let contact_b = contacts
        .iter()
        .find(|item| item["user_id"] == b.to_string())
        .unwrap();
    assert_eq!(contact_b["remark"], "bee");
    let contact_c = contacts
        .iter()
        .find(|item| item["user_id"] == c.to_string())
        .unwrap();
    assert!(contact_c["remark"].is_null());
    for request in &friend_requests {
        let object = request.as_object().unwrap();
        assert_eq!(object.len(), 6, "pending request shape: {request}");
        assert_eq!(request["status"], "pending");
        assert!(request.get("resolved_at").is_none());
        assert!(request["created_at"].is_string());
    }
    let outgoing_item = friend_requests
        .iter()
        .find(|item| snowflake_id(&item["id"]) == outgoing_id)
        .expect("outgoing pending");
    assert_eq!(outgoing_item["requester_id"], a.to_string());
    assert_eq!(outgoing_item["target_id"], e.to_string());
    assert_eq!(outgoing_item["message"], "hi E");
    let incoming_item = friend_requests
        .iter()
        .find(|item| snowflake_id(&item["id"]) == incoming_id)
        .expect("incoming pending");
    assert_eq!(incoming_item["requester_id"], f.to_string());
    assert_eq!(incoming_item["target_id"], a.to_string());
    assert_eq!(incoming_item["message"], "hi A");
    assert_eq!(blocks[0]["user_id"], g.to_string());
    assert_eq!(blocks[0].as_object().unwrap().len(), 2);
    assert!(blocks[0]["created_at"].is_string());
    assert_eq!(blocks[0].as_object().unwrap().len(), 2);

    // A completed token starts a new full-enumeration round on the next call.
    let (status, new_round) = sync_call(
        &app,
        &service_token,
        a,
        device,
        session,
        Some(&complete_token),
        100,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "new round: {new_round}");
    assert_eq!(items(&new_round, "contacts").len(), 3);
    assert_eq!(items(&new_round, "friend_requests").len(), 2);
    assert_eq!(items(&new_round, "blocks").len(), 1);
    assert_eq!(new_round["contacts"]["has_more"], false);
    assert_eq!(new_round["sticker_favorites"]["has_more"], false);
    let after_round_token = new_round["token"].as_str().unwrap().to_string();

    // A block removes the friendship and remark; the next round reflects the complete set.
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
    let (status, next_round) = sync_call(
        &app,
        &service_token,
        a,
        device,
        session,
        Some(&after_round_token),
        100,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "round after block: {next_round}");
    let next_contacts: Vec<SnowflakeId> = items(&next_round, "contacts")
        .iter()
        .map(|item| snowflake_id(&item["user_id"]))
        .collect();
    assert_eq!(next_contacts, vec![c, d]);
    let next_blocks: Vec<SnowflakeId> = items(&next_round, "blocks")
        .iter()
        .map(|item| snowflake_id(&item["user_id"]))
        .collect();
    assert!(next_blocks.contains(&g) && next_blocks.contains(&b));
    assert_eq!(next_blocks.len(), 2);

    let (status, body) = sync_call(
        &app,
        &service_token,
        a,
        device,
        session,
        Some("not-a-token"),
        100,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_cursor");
    let tampered = format!("{after_round_token}x");
    let (status, body) = sync_call(
        &app,
        &service_token,
        a,
        device,
        session,
        Some(&tampered),
        100,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_cursor");
    let (status, body) = sync_call(
        &app,
        &service_token,
        a,
        next_test_id(5054),
        session,
        Some(&after_round_token),
        100,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_cursor");

    // Room after_change uses the same v5 codec.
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
    let room_id = snowflake_id(&direct["id"]);
    let (status, first) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&a_token),
        &[],
        Some(json!({"client_msg_id": "s1", "content_type": "text/plain", "content": "one"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "first message: {first}");
    let (status, history) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let change_token = history["change_token"].as_str().unwrap().to_string();
    assert!(
        change_token.starts_with("v5."),
        "change token: {change_token}"
    );
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?after_change=not-a-room-token"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_cursor");
    let (status, after_change) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?after_change={change_token}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "after_change: {after_change}");
    assert!(after_change["next"].as_str().unwrap().starts_with("v5."));
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?after_change={tampered}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/rooms/{room_id}/messages?after_change={change_token}"),
        Some(&c_token),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "room token is bound to A: {body}"
    );
    assert_eq!(body["error"]["code"], "invalid_cursor");
    let _ = (a_token, b_token, &e, &f, &g);
    pool.close().await;
}

#[tokio::test]
async fn sync_v5_final_authority_round_covers_every_final_fragment() {
    let (app, pool) = test_app(5401).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("synfa").await;
    let (b, b_token) = identity_user("synfb").await;
    let (c, c_token) = identity_user("synfc").await;
    let (d, d_token) = identity_user("synfd").await;
    let (e, _e_token) = identity_user("synfe").await;
    let (_f, f_token) = identity_user("synff").await;
    let (g, _g_token) = identity_user("synfg").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    make_friends(&app, &a_token, &d_token, d).await;

    let (status, outgoing) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&a_token),
        &[],
        Some(json!({"target_id": e, "message": "outgoing e"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "outgoing request: {outgoing}");
    let outgoing_id = snowflake_id(&outgoing["request"]["id"]);
    let (status, incoming) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&f_token),
        &[],
        Some(json!({"target_id": a, "message": "incoming a"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "incoming request: {incoming}");
    let incoming_id = snowflake_id(&incoming["request"]["id"]);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{g}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let group1 = create_sync_group(&app, &a_token, &unique("synf-g1-"), &[b], 1).await;
    let group2 = create_sync_group(&app, &a_token, &unique("synf-g2-"), &[c], 0).await;
    let group1_id = snowflake_id(&group1["id"]);
    let group2_id = snowflake_id(&group2["id"]);
    let (status, direct) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct room: {direct}");
    let direct_id = snowflake_id(&direct["id"]);
    let (status, join_request) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group1_id}/join-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "join final sync group"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "join request: {join_request}");
    let join_request_id = snowflake_id(&join_request["request"]["id"]);
    let (status, patched_conversation) = call(
        &app,
        "PATCH",
        &format!("/v1/conversations/{group1_id}"),
        Some(&a_token),
        &[],
        Some(json!({"recv_msg_opt": 1})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "conversation receive setting: {patched_conversation}"
    );
    assert_eq!(patched_conversation["recv_msg_opt"], 1);

    let (status, _) = identity_rest(
        "PATCH",
        "/v1/users/me",
        &a_token,
        Some(json!({
            "display_name": "Final Sync A",
            "bio": "final sync composite",
            "avatar_url": "https://avatar.example.test/final.png",
            "ex": "final-sync-ex",
        })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let (status, _) = identity_rest(
        "PUT",
        &format!("/v1/users/{a}/global-recv-opt"),
        &a_token,
        Some(json!({"global_recv_msg_opt": 1})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    for (command_type, uuid) in [(2, "alpha"), (7, "beta")] {
        let (status, command) = identity_rest(
            "POST",
            &format!("/v1/users/{a}/commands"),
            &a_token,
            Some(json!({
                "type": command_type,
                "uuid": uuid,
                "value": format!("value-{uuid}"),
            })),
        )
        .await;
        assert_eq!(
            status,
            reqwest::StatusCode::CREATED,
            "command {uuid}: {command}"
        );
    }
    let (status, _) = identity_rest(
        "PUT",
        &format!("/v1/users/{a}/client-config"),
        &a_token,
        Some(json!({"configs": {"cfg_a": "va", "cfg_b": "vb"}})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::NO_CONTENT);
    let sticker_file = next_test_id(5410);
    let favorite_version: i64 =
        sqlx::query_scalar("SELECT nextval('user_sticker_favorite_version_seq')")
            .fetch_one(&pool)
            .await
            .expect("sticker favorite version");
    sqlx::query(
        "INSERT INTO user_sticker_favorites (user_id, file_id, favorite_version) \
         VALUES ($1, $2, $3)",
    )
    .bind(a)
    .bind(sticker_file)
    .bind(favorite_version)
    .execute(&pool)
    .await
    .expect("seed real sticker favorite");

    let (status, profile) = identity_rest("GET", "/v1/users/me", &a_token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(profile["global_recv_msg_opt"], 1);
    let (status, commands) =
        identity_rest("GET", &format!("/v1/users/{a}/commands"), &a_token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let expected_commands = commands["commands"].as_array().expect("commands").clone();
    let (status, configs) = identity_rest(
        "GET",
        &format!("/v1/users/{a}/client-config/page?limit=100"),
        &a_token,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let expected_configs = configs["configs"].as_array().expect("configs").clone();

    let device1 = next_test_id(5402);
    let session1 = next_test_id(5403);
    let (round1, token1, pages1) =
        sync_full_round(&app, &service_token, a, device1, session1, None, 1).await;
    assert!(pages1 > 1, "final round must paginate with limit=1");
    assert!(token1.starts_with("v5."));
    let profile_items = round1["profile"].as_array().expect("profile");
    assert_eq!(profile_items.len(), 1, "profile is emitted once per round");
    assert_eq!(&profile_items[0], &profile);
    assert_eq!(round1["user_commands"], json!(expected_commands));
    assert_eq!(round1["client_configs"], json!(expected_configs));

    let mut contact_ids: Vec<SnowflakeId> = round1["contacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| snowflake_id(&item["user_id"]))
        .collect();
    let mut expected_contacts = vec![b, c, d];
    contact_ids.sort();
    expected_contacts.sort();
    assert_eq!(contact_ids, expected_contacts);
    let mut request_ids: Vec<SnowflakeId> = round1["friend_requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| snowflake_id(&item["id"]))
        .collect();
    let mut expected_requests = vec![outgoing_id, incoming_id];
    request_ids.sort();
    expected_requests.sort();
    assert_eq!(request_ids, expected_requests);
    assert_eq!(
        round1["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| snowflake_id(&item["user_id"]))
            .collect::<Vec<_>>(),
        vec![g]
    );
    assert_eq!(
        round1["sticker_favorites"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| snowflake_id(&item["file_id"]))
            .collect::<Vec<_>>(),
        vec![sticker_file]
    );
    let mut group_ids: Vec<SnowflakeId> = round1["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| snowflake_id(&item["id"]))
        .collect();
    let mut expected_groups = vec![group1_id, group2_id];
    group_ids.sort();
    expected_groups.sort();
    assert_eq!(group_ids, expected_groups);
    let member_pairs: Vec<(SnowflakeId, SnowflakeId)> = round1["group_members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                snowflake_id(&item["room_id"]),
                snowflake_id(&item["user_id"]),
            )
        })
        .collect();
    assert_eq!(member_pairs.len(), 4);
    for expected in [
        (group1_id, a),
        (group1_id, b),
        (group2_id, a),
        (group2_id, c),
    ] {
        assert!(member_pairs.contains(&expected));
    }
    let requests = round1["group_join_requests"].as_array().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["id"], join_request_id.to_string());
    assert_eq!(requests[0]["room_id"], group1_id.to_string());
    assert_eq!(requests[0]["user_id"], c.to_string());
    assert_eq!(requests[0]["direction"], "incoming");
    assert_eq!(requests[0]["status"], "pending");

    let mut room_ids: Vec<SnowflakeId> = round1["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| snowflake_id(&item["id"]))
        .collect();
    let mut expected_rooms = vec![group1_id, group2_id, direct_id];
    room_ids.sort();
    expected_rooms.sort();
    assert_eq!(room_ids, expected_rooms);
    let conversations = round1["conversations"].as_array().unwrap();
    assert_eq!(conversations.len(), 3);
    for conversation in conversations {
        let room_id = snowflake_id(&conversation["room_id"]);
        if room_id == group1_id {
            assert_eq!(
                conversation["recv_msg_opt"], 1,
                "conversation-level notification receive setting must be authoritative"
            );
        }
        let (status, over_http) = call(
            &app,
            "GET",
            &format!("/v1/conversations/{room_id}"),
            Some(&a_token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "HTTP conversation {room_id}");
        assert_eq!(conversation, &over_http);
    }
    assert!(round1["control"].as_array().unwrap().iter().all(|item| {
        matches!(
            item["event_type"].as_str(),
            Some("room.added") | Some("room.removed")
        )
    }));

    let device2 = next_test_id(5404);
    let session2 = next_test_id(5405);
    let (round2, token2, _) =
        sync_full_round(&app, &service_token, a, device2, session2, None, 1).await;
    assert!(token2.starts_with("v5."));
    for segment in SYNC_V5_SEGMENTS {
        assert_eq!(
            round1[segment], round2[segment],
            "two devices must converge on final segment {segment}"
        );
    }

    let (status, _) = identity_rest(
        "PATCH",
        "/v1/users/me",
        &a_token,
        Some(json!({"display_name": "Final Sync A Updated"})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let (status, _) = identity_rest(
        "POST",
        &format!("/v1/users/{a}/commands"),
        &a_token,
        Some(json!({"type": 9, "uuid": "gamma", "value": "value-gamma"})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::CREATED);
    let (status, updated_profile) = identity_rest("GET", "/v1/users/me", &a_token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let (status, updated_commands) =
        identity_rest("GET", &format!("/v1/users/{a}/commands"), &a_token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let expected_updated_commands = updated_commands["commands"].as_array().unwrap().clone();
    let (replayed, replay_token, _) =
        sync_full_round(&app, &service_token, a, device1, session1, Some(&token1), 1).await;
    assert!(replay_token.starts_with("v5."));
    assert_eq!(
        replayed["profile"].as_array().unwrap(),
        &vec![updated_profile]
    );
    assert_eq!(replayed["user_commands"], json!(expected_updated_commands));
    assert!(replayed["profile"].as_array().unwrap().len() == 1);

    pool.close().await;
}
#[tokio::test]
async fn sync_v5_rooms_include_group_fields_and_membership_muted_until() {
    let (app, pool) = test_app(5055).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("sga").await;
    let (b, b_token) = identity_user("sgb").await;
    let (c, c_token) = identity_user("sgc").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;
    let (status, group) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "group", "name": "Sync group", "member_ids": [b, c]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "group: {group}");
    let room_id = snowflake_id(&group["id"]);
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}"),
        Some(&a_token),
        &[],
        Some(
            json!({"expected_profile_version": 1, "name": "Sync group 2", "announcement": "hello"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mute_until = (chrono::Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room_id}/members/{b}"),
        Some(&a_token),
        &[],
        Some(json!({"muted_until": mute_until, "expected_epoch": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, sync) = sync_call(
        &app,
        &service_token,
        b,
        next_test_id(5056),
        next_test_id(5057),
        None,
        100,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sync B: {sync}");
    let rooms = items(&sync, "rooms");
    let room = rooms
        .iter()
        .find(|item| snowflake_id(&item["id"]) == room_id)
        .expect("group in B sync rooms");
    assert_eq!(room["status"], "active");
    assert_eq!(room["mute_all"], false);
    assert_eq!(room["profile_version"], 2);
    assert_eq!(room["acl_version"], 2);
    assert_eq!(room["membership"]["role"], "member");
    assert!(room["membership"]["muted_until"].is_string());
    assert!(room.get("announcement").is_none());
    assert_eq!(room["membership"]["pinned"], false);
    assert_eq!(room["membership"]["preferences_version"], 1);
    let (status, sync_a) = sync_call(
        &app,
        &service_token,
        a,
        next_test_id(5058),
        next_test_id(5059),
        None,
        100,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let room_a = items(&sync_a, "rooms")
        .into_iter()
        .find(|item| snowflake_id(&item["id"]) == room_id)
        .expect("group in A sync rooms");
    assert_eq!(room_a["membership"]["role"], "owner");
    assert!(room_a["membership"]["muted_until"].is_null());
    let _ = (a_token, b_token, c_token);
    pool.close().await;
}

#[tokio::test]
async fn sync_v5_group_members_and_requests_are_authoritative_across_devices_and_rejoin() {
    let (app, pool) = test_app(5061).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("sync9a").await;
    let (b, b_token) = identity_user("sync9b").await;
    let (c, c_token) = identity_user("sync9c").await;
    make_friends(&app, &a_token, &b_token, b).await;
    make_friends(&app, &a_token, &c_token, c).await;

    let group1 = create_sync_group(&app, &a_token, &unique("sync-v5-g1-"), &[b], 1).await;
    let group1_id = snowflake_id(&group1["id"]);
    let group2 = create_sync_group(&app, &a_token, &unique("sync-v5-g2-"), &[c], 0).await;
    let group2_id = snowflake_id(&group2["id"]);

    let (status, membership_request) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group1_id}/join-requests"),
        Some(&c_token),
        &[],
        Some(json!({"message": "please add me"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "group join request: {membership_request}"
    );
    let request_id = snowflake_id(&membership_request["request"]["id"]);

    let a_device1 = next_test_id(5062);
    let a_session1 = next_test_id(5063);
    let a_device2 = next_test_id(5064);
    let a_session2 = next_test_id(5065);

    let (round_a1, token_a1, pages_a1) =
        sync_full_round(&app, &service_token, a, a_device1, a_session1, None, 1).await;
    assert!(
        pages_a1 >= 3,
        "group/member pagination should require multiple pages, got {pages_a1}"
    );
    assert!(token_a1.starts_with("v5."), "sync token must be v5");

    let group1_item = group_item(&round_a1, group1_id).expect("group1 in A groups");
    assert_eq!(group1_item["type"], "group");
    assert_eq!(group1_item["status"], "active");
    assert_eq!(group1_item["member_count"], 2);
    assert_eq!(group1_item["owner_user_id"], a.to_string());
    assert_eq!(group1_item["need_verification"], 1);
    assert_eq!(group1_item["acl_version"], 1);
    assert_eq!(group1_item["membership"]["role"], "owner");
    assert_eq!(
        group_item(&round_a1, group2_id).expect("group2 in A groups")["member_count"],
        2
    );

    let member_pairs_a1: Vec<(SnowflakeId, SnowflakeId)> = round_a1["group_members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                snowflake_id(&item["room_id"]),
                snowflake_id(&item["user_id"]),
            )
        })
        .collect();
    assert_eq!(member_pairs_a1.len(), 4);
    for expected in [
        (group1_id, a),
        (group1_id, b),
        (group2_id, a),
        (group2_id, c),
    ] {
        assert!(
            member_pairs_a1.contains(&expected),
            "group member set must contain {expected:?}"
        );
    }
    assert!(
        group_member_item(&round_a1, group1_id, c).is_none(),
        "a pending join request must not appear as an active member"
    );
    let b_epoch = group_member_item(&round_a1, group1_id, b).expect("B membership in group1")
        ["membership_epoch"]
        .as_i64()
        .expect("B membership epoch");
    assert!(b_epoch > 0);

    let requests_a1 = round_a1["group_join_requests"].as_array().unwrap();
    assert_eq!(requests_a1.len(), 1);
    assert_eq!(requests_a1[0]["id"], request_id.to_string());
    assert_eq!(requests_a1[0]["room_id"], group1_id.to_string());
    assert_eq!(requests_a1[0]["user_id"], c.to_string());
    assert_eq!(requests_a1[0]["direction"], "incoming");
    assert_eq!(requests_a1[0]["status"], "pending");

    let (status, cross_device) = sync_call(
        &app,
        &service_token,
        a,
        a_device2,
        a_session2,
        Some(&token_a1),
        1,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(cross_device["error"]["code"], "invalid_cursor");

    let (round_a2, _, _) =
        sync_full_round(&app, &service_token, a, a_device2, a_session2, None, 1).await;
    let mut member_pairs_a2: Vec<(SnowflakeId, SnowflakeId)> = round_a2["group_members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                snowflake_id(&item["room_id"]),
                snowflake_id(&item["user_id"]),
            )
        })
        .collect();
    member_pairs_a2.sort();
    let mut member_pairs_a1_sorted = member_pairs_a1.clone();
    member_pairs_a1_sorted.sort();
    assert_eq!(member_pairs_a2, member_pairs_a1_sorted);

    let (round_c, _, _) = sync_full_round(
        &app,
        &service_token,
        c,
        next_test_id(5066),
        next_test_id(5067),
        None,
        1,
    )
    .await;
    assert!(group_item(&round_c, group1_id).is_none());
    assert!(group_item(&round_c, group2_id).is_some());
    assert!(group_member_item(&round_c, group2_id, c).is_some());
    let requests_c = round_c["group_join_requests"].as_array().unwrap();
    assert_eq!(requests_c.len(), 1);
    assert_eq!(requests_c[0]["id"], request_id.to_string());
    assert_eq!(requests_c[0]["direction"], "outgoing");
    assert_eq!(requests_c[0]["status"], "pending");

    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{group1_id}/members/{b}?expected_epoch={b_epoch}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "remove B");

    let (round_removed, token_a_removed, _) = sync_full_round(
        &app,
        &service_token,
        a,
        a_device1,
        a_session1,
        Some(&token_a1),
        1,
    )
    .await;
    assert!(group_member_item(&round_removed, group1_id, b).is_none());
    let removed_group = group_item(&round_removed, group1_id).expect("group1 after removal");
    assert_eq!(removed_group["member_count"], 1);
    assert!(removed_group["acl_version"].as_i64().unwrap() > 1);
    assert_eq!(removed_group["profile_version"], 1);
    assert_eq!(
        round_removed["group_join_requests"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let b_device = next_test_id(5068);
    let b_session = next_test_id(5069);
    let (round_b_removed, token_b_removed, _) =
        sync_full_round(&app, &service_token, b, b_device, b_session, None, 1).await;
    assert!(group_item(&round_b_removed, group1_id).is_none());
    assert!(round_b_removed["group_members"]
        .as_array()
        .unwrap()
        .is_empty());

    let (status, readded) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{group1_id}/members"),
        Some(&a_token),
        &[],
        Some(json!({"user_id": b.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "re-add B: {readded}");
    let rejoined_epoch = readded["membership_epoch"]
        .as_i64()
        .expect("rejoined membership epoch");
    assert!(rejoined_epoch > b_epoch);

    let (round_b_rejoined, _, _) = sync_full_round(
        &app,
        &service_token,
        b,
        b_device,
        b_session,
        Some(&token_b_removed),
        1,
    )
    .await;
    let group_b = group_item(&round_b_rejoined, group1_id).expect("group1 after rejoin");
    assert_eq!(group_b["membership"]["membership_epoch"], rejoined_epoch);
    assert_eq!(
        group_member_item(&round_b_rejoined, group1_id, b).expect("B after rejoin")
            ["membership_epoch"],
        rejoined_epoch
    );

    let (round_a_rejoined, _, _) = sync_full_round(
        &app,
        &service_token,
        a,
        a_device1,
        a_session1,
        Some(&token_a_removed),
        1,
    )
    .await;
    assert_eq!(
        group_member_item(&round_a_rejoined, group1_id, b)
            .expect("B in A group members after rejoin")["membership_epoch"],
        rejoined_epoch
    );
    assert_eq!(
        group_item(&round_a_rejoined, group1_id).expect("group1 after rejoin")["member_count"],
        2
    );
    let _ = (b_token, token_a_removed);
    pool.close().await;
}

#[tokio::test]
async fn sync_v5_group_page_failure_retry_and_service_restart_are_real() {
    let (app, pool) = test_app(5071).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("sync9ra").await;
    let (b, b_token) = identity_user("sync9rb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group = create_sync_group(&app, &a_token, &unique("sync-v5-restart-"), &[b], 0).await;
    let room_id = snowflake_id(&group["id"]);
    let device = next_test_id(5072);
    let session = next_test_id(5073);

    let (initial_round, completed_token, _) =
        sync_full_round(&app, &service_token, a, device, session, None, 1).await;
    assert!(group_item(&initial_round, room_id).is_some());
    assert!(group_member_item(&initial_round, room_id, b).is_some());

    let (status, first_page) = sync_call(
        &app,
        &service_token,
        a,
        device,
        session,
        Some(&completed_token),
        1,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "first page after completed round");
    let page_token = first_page["token"].as_str().unwrap().to_string();
    let tampered = format!("{page_token}x");
    let (status, error) =
        sync_call(&app, &service_token, a, device, session, Some(&tampered), 1).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["code"], "invalid_cursor");
    assert!(error.get("token").is_none());

    let (status, error) = sync_call(
        &app,
        &service_token,
        a,
        device,
        session,
        Some(&page_token),
        0,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["code"], "invalid_request");
    assert!(error.get("token").is_none());

    drop(app);
    pool.close().await;
    let (restarted_app, restarted_pool) = test_app(5074).await;

    let (continued, _, continued_pages) = sync_full_round(
        &restarted_app,
        &service_token,
        a,
        device,
        session,
        Some(&page_token),
        1,
    )
    .await;
    assert!(continued_pages > 0);
    let (round_after_restart, final_token, _) =
        sync_full_round(&restarted_app, &service_token, a, device, session, None, 1).await;
    assert!(final_token.starts_with("v5."));
    assert!(group_item(&round_after_restart, room_id).is_some());
    assert!(group_member_item(&round_after_restart, room_id, b).is_some());
    let _ = (continued, a_token, b_token, completed_token);
    restarted_pool.close().await;
}

#[tokio::test]
async fn group_ids_and_group_changes_are_snapshot_paginated_and_reset_safe() {
    let (app, pool) = test_app(5081).await;
    let (a, a_token) = identity_user("sync9ga").await;
    let (b, b_token) = identity_user("sync9gb").await;
    make_friends(&app, &a_token, &b_token, b).await;

    let (status, initial_ids) = call(
        &app,
        "GET",
        "/v1/rooms/group-ids",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "initial group ids: {initial_ids}");
    assert_eq!(initial_ids["group_ids"], json!([]));
    let initial_cursor = initial_ids["snapshot_cursor"]
        .as_str()
        .expect("initial snapshot cursor")
        .to_string();

    let (status, direct) = call(
        &app,
        "POST",
        "/v1/rooms",
        Some(&a_token),
        &[],
        Some(json!({"type": "direct", "member_ids": [b]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "direct room: {direct}");
    let direct_id = snowflake_id(&direct["id"]);
    let (status, after_direct) = call(
        &app,
        "GET",
        "/v1/rooms/group-ids",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        after_direct["group_ids"],
        json!([]),
        "direct rooms must not appear in group-ids"
    );

    let group1 = create_sync_group(&app, &a_token, &unique("sync-v5-id1-"), &[b], 0).await;
    let group2 = create_sync_group(&app, &a_token, &unique("sync-v5-id2-"), &[b], 0).await;
    let group3 = create_sync_group(&app, &a_token, &unique("sync-v5-id3-"), &[b], 0).await;
    let group_ids = [
        snowflake_id(&group1["id"]),
        snowflake_id(&group2["id"]),
        snowflake_id(&group3["id"]),
    ];
    let (status, ids_after_groups) = call(
        &app,
        "GET",
        "/v1/rooms/group-ids",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "group ids: {ids_after_groups}");
    let listed: Vec<SnowflakeId> = ids_after_groups["group_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    assert_eq!(listed, group_ids);
    assert!(!listed.contains(&direct_id));
    let after_groups_cursor = ids_after_groups["snapshot_cursor"]
        .as_str()
        .expect("groups snapshot cursor")
        .to_string();

    let mut cursor = initial_cursor.clone();
    let mut added_changes = Vec::new();
    let mut pages = 0usize;
    let final_cursor = loop {
        let (status, page) = call(
            &app,
            "GET",
            &format!("/v1/rooms/group-changes?cursor={cursor}&limit=1"),
            Some(&b_token),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "group changes: {page}");
        added_changes.extend(page["items"].as_array().unwrap().clone());
        pages += 1;
        let has_more = page["has_more"].as_bool().expect("has_more");
        if has_more {
            cursor = page["next_cursor"]
                .as_str()
                .expect("next cursor")
                .to_string();
        } else {
            break page["next_cursor"]
                .as_str()
                .expect("final cursor")
                .to_string();
        }
        assert!(pages < 20, "group changes pagination did not complete");
    };
    assert_eq!(pages, 3, "one group change per page");
    assert_eq!(added_changes.len(), 3);
    for item in &added_changes {
        assert_eq!(item["change"], "added");
        assert!(item["control_seq"].is_string());
        assert_ne!(snowflake_id(&item["room_id"]), direct_id);
    }
    let changed_rooms: Vec<SnowflakeId> = added_changes
        .iter()
        .map(|item| snowflake_id(&item["room_id"]))
        .collect();
    assert_eq!(changed_rooms, group_ids);
    assert_eq!(final_cursor, after_groups_cursor);

    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{}/members/{b}?expected_epoch=1", group_ids[1]),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "remove B from group2");

    let (status, removed_page) = call(
        &app,
        "GET",
        &format!("/v1/rooms/group-changes?cursor={after_groups_cursor}&limit=100"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "removed changes: {removed_page}");
    let removed_items = removed_page["items"].as_array().unwrap();
    assert_eq!(removed_items.len(), 1);
    assert_eq!(removed_items[0]["change"], "removed");
    assert_eq!(snowflake_id(&removed_items[0]["room_id"]), group_ids[1]);
    assert!(removed_items[0]["control_seq"].is_string());

    let (status, ids_after_removal) = call(
        &app,
        "GET",
        "/v1/rooms/group-ids",
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let remaining: Vec<SnowflakeId> = ids_after_removal["group_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    assert_eq!(remaining, vec![group_ids[0], group_ids[2]]);

    // Simulate a lost control-event prefix; a cursor that cannot be covered
    // must return group_changes-scoped reset_required rather than a fake empty page.
    sqlx::query(
        "DELETE FROM user_control_events \
         WHERE user_id = $1 \
           AND control_seq < (SELECT MAX(control_seq) FROM user_control_events WHERE user_id = $1)",
    )
    .bind(b)
    .execute(&pool)
    .await
    .expect("remove old B control events");
    let (status, error) = call(
        &app,
        "GET",
        &format!("/v1/rooms/group-changes?cursor={initial_cursor}&limit=100"),
        Some(&b_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "reset_required");
    assert_eq!(error["error"]["reset_scope"], "group_changes");

    let _ = (a, a_token, initial_cursor);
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

fn sorted_conversations(page: &Value) -> Vec<Value> {
    let mut conversations = items(page, "conversations");
    conversations.sort_by_key(|item| snowflake_id(&item["room_id"]));
    conversations
}

#[tokio::test]
async fn sync_v5_conversations_match_http_dual_device_and_fail_closed() {
    let (app, pool) = test_app(5060).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (a, a_token) = identity_user("syncva").await;
    let (b, b_token) = identity_user("syncvb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let group1 = create_sync_group(&app, &a_token, &unique("sync-conv-1-"), &[b], 0).await;
    let group2 = create_sync_group(&app, &a_token, &unique("sync-conv-2-"), &[b], 0).await;
    let group3 = create_sync_group(&app, &a_token, &unique("sync-conv-3-"), &[b], 0).await;
    let room1 = snowflake_id(&group1["id"]);
    let room2 = snowflake_id(&group2["id"]);
    let room3 = snowflake_id(&group3["id"]);

    let (status, patched) = call(
        &app,
        "PATCH",
        &format!("/v1/conversations/{room1}"),
        Some(&a_token),
        &[],
        Some(json!({
            "pinned": true,
            "recv_msg_opt": 1,
            "is_msg_destruct": true,
            "msg_destruct_time": 300
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "patch conversation: {patched}");
    assert_eq!(patched["pinned"], true);
    assert_eq!(patched["recv_msg_opt"], 1);
    assert_eq!(patched["is_msg_destruct"], true);
    assert_eq!(patched["msg_destruct_time"], 300);
    let (status, hidden) = call(
        &app,
        "DELETE",
        &format!("/v1/conversations/{room2}"),
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "hide conversation: {hidden}");
    assert_eq!(hidden["hidden"], true);

    let mut expected_views = Vec::new();
    for room_id in [room1, room2, room3] {
        let (status, view) = call(
            &app,
            "GET",
            &format!("/v1/conversations/{room_id}"),
            Some(&a_token),
            &[],
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "HTTP conversation {room_id}: {view}"
        );
        expected_views.push(view);
    }
    expected_views.sort_by_key(|item| snowflake_id(&item["room_id"]));

    let device1 = next_test_id(5071);
    let session1 = next_test_id(5072);
    let (status, page1) = sync_call(&app, &service_token, a, device1, session1, None, 100).await;
    assert_eq!(status, StatusCode::OK, "conversation sync: {page1}");
    assert_eq!(
        page1["conversations"]["items"]
            .as_array()
            .expect("conversations items")
            .len(),
        3
    );
    assert_eq!(page1["conversations"]["has_more"], false);
    assert_eq!(
        sorted_conversations(&page1),
        expected_views,
        "sync conversations must be the same ConversationView facts as HTTP"
    );
    let control_items = items(&page1, "control");
    assert!(
        !control_items.is_empty(),
        "room.added control events must remain present"
    );
    assert!(
        control_items.iter().all(|item| {
            matches!(
                item["event_type"].as_str(),
                Some("room.added") | Some("room.removed")
            )
        }),
        "conversation.changed must not be projected into the room control page"
    );
    let synced_room1 = sorted_conversations(&page1)
        .into_iter()
        .find(|item| snowflake_id(&item["room_id"]) == room1)
        .expect("room1 conversation in sync");
    assert_eq!(synced_room1["pinned"], true);
    assert_eq!(synced_room1["recv_msg_opt"], 1);
    assert_eq!(synced_room1["is_msg_destruct"], true);
    let synced_room2 = sorted_conversations(&page1)
        .into_iter()
        .find(|item| snowflake_id(&item["room_id"]) == room2)
        .expect("hidden room2 conversation in sync");
    assert_eq!(synced_room2["hidden"], true);

    let (status, changes) = call(
        &app,
        "GET",
        "/v1/conversations/changes?limit=50",
        Some(&a_token),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "conversation changes: {changes}");
    let changed_items = changes["items"].as_array().expect("changed items");
    assert_eq!(changed_items.len(), 3);

    let device_b = next_test_id(5073);
    let session_b = next_test_id(5074);
    let (status, b_page) = sync_call(&app, &service_token, b, device_b, session_b, None, 100).await;
    assert_eq!(status, StatusCode::OK, "B conversation sync: {b_page}");
    let b_room1 = items(&b_page, "conversations")
        .into_iter()
        .find(|item| snowflake_id(&item["room_id"]) == room1)
        .expect("B sees room1");
    assert_eq!(b_room1["pinned"], false);
    assert_eq!(b_room1["recv_msg_opt"], 0);
    let b_room2 = items(&b_page, "conversations")
        .into_iter()
        .find(|item| snowflake_id(&item["room_id"]) == room2)
        .expect("B sees room2");
    assert_eq!(b_room2["hidden"], false);

    let device2 = next_test_id(5075);
    let session2 = next_test_id(5076);
    let (status, page2) = sync_call(&app, &service_token, a, device2, session2, None, 100).await;
    assert_eq!(status, StatusCode::OK, "second device: {page2}");
    assert_eq!(
        page2["conversations"]["items"], page1["conversations"]["items"],
        "two devices must converge on the same conversation authority set"
    );

    let device3 = next_test_id(5077);
    let session3 = next_test_id(5078);
    let mut since: Option<String> = None;
    let mut paginated = Vec::new();
    let mut pages = 0usize;
    let mut saw_more = false;
    loop {
        let (status, page) = sync_call(
            &app,
            &service_token,
            a,
            device3,
            session3,
            since.as_deref(),
            1,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "conversation page: {page}");
        let has_more = page["conversations"]["has_more"]
            .as_bool()
            .expect("conversations has_more");
        saw_more |= has_more;
        paginated.extend(items(&page, "conversations"));
        since = Some(page["token"].as_str().expect("token").to_string());
        pages += 1;
        if !has_more {
            break;
        }
        assert!(pages < 100, "conversation sync did not complete");
    }
    assert!(
        saw_more,
        "limit=1 must paginate the conversation collection"
    );
    assert!(pages > 1);
    paginated.sort_by_key(|item| snowflake_id(&item["room_id"]));
    assert_eq!(
        paginated, expected_views,
        "pagination must return the complete conversation set exactly once"
    );

    let last_token = since.expect("last sync token");
    let tampered = format!("{last_token}x");
    let (status, error) = sync_call(
        &app,
        &service_token,
        a,
        device3,
        session3,
        Some(&tampered),
        1,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["code"], "invalid_cursor");
    assert!(
        error.get("token").is_none(),
        "failed sync must not issue a token"
    );

    let (restarted_app, restarted_pool) = test_app(5069).await;
    let device_restart = next_test_id(5079);
    let session_restart = next_test_id(5080);
    let (status, restarted) = sync_call(
        &restarted_app,
        &service_token,
        a,
        device_restart,
        session_restart,
        None,
        100,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "restarted service: {restarted}");
    let mut restarted_views = sorted_conversations(&restarted);
    restarted_views.sort_by_key(|item| snowflake_id(&item["room_id"]));
    assert_eq!(restarted_views, expected_views);

    let last_seq: i64 = sqlx::query_scalar("SELECT last_seq FROM rooms WHERE id = $1")
        .bind(room1)
        .fetch_one(&pool)
        .await
        .expect("read room1 last_seq");
    delete_room_sequence(room1).await;
    let device_fail = next_test_id(5081);
    let session_fail = next_test_id(5082);
    let (status, failed) = sync_call(
        &app,
        &service_token,
        a,
        device_fail,
        session_fail,
        None,
        100,
    )
    .await;
    set_room_sequence(room1, last_seq).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "missing sequence must fail closed: {failed}"
    );
    assert_eq!(failed["error"]["code"], "message_state_unavailable");
    assert!(
        failed.get("token").is_none(),
        "failed sync must not issue a token"
    );

    let (status, retried) = sync_call(
        &app,
        &service_token,
        a,
        device_fail,
        session_fail,
        None,
        100,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "retry after state recovery: {retried}"
    );
    assert_eq!(sorted_conversations(&retried), expected_views);

    restarted_pool.close().await;
    pool.close().await;
}

fn assert_identity_round(
    round: &Value,
    expected_profile: &Value,
    expected_commands: &[Value],
    expected_configs: &[Value],
) {
    let profiles = round["profile"].as_array().expect("profile sync items");
    assert_eq!(
        profiles.len(),
        1,
        "the profile authority must be emitted exactly once per sync round"
    );
    assert_eq!(&profiles[0], expected_profile);
    assert_eq!(
        round["user_commands"]
            .as_array()
            .expect("user command sync items")
            .as_slice(),
        expected_commands
    );
    assert_eq!(
        round["client_configs"]
            .as_array()
            .expect("client config sync items")
            .as_slice(),
        expected_configs
    );
}

#[tokio::test]
async fn sync_v5_identity_profile_settings_and_permissions_are_authoritative_across_devices() {
    let (app, pool) = test_app(5083).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let (user, access) = identity_user("syncid").await;

    for (command_type, uuid, value, ex) in [
        (2, "alpha", "v2a", "e2a"),
        (7, "beta", "v7b", ""),
        (7, "zeta", "v7z", "e7z"),
    ] {
        let (status, created) = identity_rest(
            "POST",
            &format!("/v1/users/{user}/commands"),
            &access,
            Some(json!({
                "type": command_type,
                "uuid": uuid,
                "value": value,
                "ex": ex,
            })),
        )
        .await;
        assert_eq!(
            status,
            reqwest::StatusCode::CREATED,
            "create command: {created}"
        );
    }
    let (status, _) = identity_rest(
        "PUT",
        &format!("/v1/users/{user}/client-config"),
        &access,
        Some(json!({"configs": {"cfg_a": "va", "cfg_b": "vb", "cfg_c": "vc"}})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::NO_CONTENT);
    let (status, profile) = identity_rest(
        "PATCH",
        "/v1/users/me",
        &access,
        Some(json!({
            "display_name": "Sync Identity A",
            "bio": "identity sync profile",
            "avatar_url": "https://avatar.example.test/a.png",
            "ex": "identity-ex",
        })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "patch profile: {profile}");
    let (status, _) = identity_rest(
        "PUT",
        &format!("/v1/users/{user}/global-recv-opt"),
        &access,
        Some(json!({"global_recv_msg_opt": 1})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);

    let fetch_expected = || async {
        let (status, profile) = identity_rest("GET", "/v1/users/me", &access, None).await;
        assert_eq!(status, reqwest::StatusCode::OK);
        let (status, commands) =
            identity_rest("GET", &format!("/v1/users/{user}/commands"), &access, None).await;
        assert_eq!(status, reqwest::StatusCode::OK);
        let (status, configs) = identity_rest(
            "GET",
            &format!("/v1/users/{user}/client-config/page?limit=100"),
            &access,
            None,
        )
        .await;
        assert_eq!(status, reqwest::StatusCode::OK);
        (
            profile,
            commands["commands"]
                .as_array()
                .expect("public commands")
                .clone(),
            configs["configs"]
                .as_array()
                .expect("public client configs")
                .clone(),
        )
    };
    let (expected_profile, expected_commands, expected_configs) = fetch_expected().await;
    assert_eq!(expected_profile["global_recv_msg_opt"], 1);
    assert_eq!(expected_profile["app_manager_level"], 0);
    assert_eq!(expected_commands.len(), 3);
    assert_eq!(expected_configs.len(), 3);

    let device1 = next_test_id(5084);
    let session1 = next_test_id(5085);
    let device2 = next_test_id(5086);
    let session2 = next_test_id(5087);
    let (round1, token1, _) =
        sync_full_round(&app, &service_token, user, device1, session1, None, 100).await;
    let (round2, token2, _) =
        sync_full_round(&app, &service_token, user, device2, session2, None, 100).await;
    assert_identity_round(
        &round1,
        &expected_profile,
        &expected_commands,
        &expected_configs,
    );
    assert_identity_round(
        &round2,
        &expected_profile,
        &expected_commands,
        &expected_configs,
    );

    let (status, profile) = identity_rest(
        "PATCH",
        "/v1/users/me",
        &access,
        Some(json!({
            "display_name": "Sync Identity A Updated",
            "bio": "identity sync profile 2",
            "avatar_url": null,
            "ex": "identity-ex-2",
        })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "patch profile: {profile}");
    let (status, _) = identity_rest(
        "PUT",
        &format!("/v1/users/{user}/global-recv-opt"),
        &access,
        Some(json!({"global_recv_msg_opt": 2})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let (status, _) = identity_rest(
        "DELETE",
        &format!("/v1/users/{user}/commands/7/beta"),
        &access,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::NO_CONTENT);
    let (status, _) = identity_rest(
        "POST",
        &format!("/v1/users/{user}/commands"),
        &access,
        Some(json!({"type": 9, "uuid": "delta", "value": "v9d"})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::CREATED);
    let (status, _) = identity_rest(
        "PUT",
        &format!("/v1/users/{user}/client-config"),
        &access,
        Some(json!({"configs": {"cfg_a": "va2", "cfg_d": "vd"}})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::NO_CONTENT);
    let (status, _) = identity_rest(
        "DELETE",
        &format!("/v1/users/{user}/client-config"),
        &access,
        Some(json!({"keys": ["cfg_b"]})),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::NO_CONTENT);

    let (updated_profile, updated_commands, updated_configs) = fetch_expected().await;
    assert_eq!(updated_profile["display_name"], "Sync Identity A Updated");
    assert_eq!(updated_profile["avatar_url"], Value::Null);
    assert_eq!(updated_profile["global_recv_msg_opt"], 2);
    assert_eq!(updated_commands.len(), 3);
    assert_eq!(updated_configs.len(), 3);

    let (round1_after, _, _) = sync_full_round(
        &app,
        &service_token,
        user,
        device1,
        session1,
        Some(&token1),
        100,
    )
    .await;
    let (round2_after, _, _) = sync_full_round(
        &app,
        &service_token,
        user,
        device2,
        session2,
        Some(&token2),
        100,
    )
    .await;
    assert_identity_round(
        &round1_after,
        &updated_profile,
        &updated_commands,
        &updated_configs,
    );
    assert_identity_round(
        &round2_after,
        &updated_profile,
        &updated_commands,
        &updated_configs,
    );

    let device3 = next_test_id(5088);
    let session3 = next_test_id(5089);
    let (paged, _, pages) =
        sync_full_round(&app, &service_token, user, device3, session3, None, 1).await;
    assert!(pages > 1, "limit=1 must paginate identity collections");
    assert_identity_round(
        &paged,
        &updated_profile,
        &updated_commands,
        &updated_configs,
    );

    let (status, invalid) = sync_call(
        &app,
        &service_token,
        user,
        device2,
        session2,
        Some(&token1),
        1,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid["error"]["code"], "invalid_cursor");
    assert!(invalid.get("token").is_none());

    let (status, non_sync_token) = sync_call(
        &app,
        &service_token,
        user,
        device3,
        session3,
        Some(&access),
        1,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(non_sync_token["error"]["code"], "invalid_cursor");
    assert!(non_sync_token.get("token").is_none());

    let missing = next_test_id(5090);
    let (status, unavailable) = sync_call(
        &app,
        &service_token,
        missing,
        next_test_id(5091),
        next_test_id(5092),
        None,
        10,
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(unavailable["error"]["code"], "dependency_unavailable");
    assert!(unavailable.get("token").is_none());

    let (peer, peer_access) = identity_user("syncib").await;
    make_friends(&app, &access, &peer_access, peer).await;
    let _group = create_sync_group(&app, &access, &unique("sync-id-reset-"), &[peer], 0).await;
    let (status, before_reset) = sync_call(
        &app,
        &service_token,
        user,
        device1,
        session1,
        Some(&token1),
        100,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sync before reset: {before_reset}");
    let reset_token = before_reset["token"]
        .as_str()
        .expect("token before reset")
        .to_string();
    sqlx::query("UPDATE user_sync_counters SET last_control_seq = 0 WHERE user_id = $1")
        .bind(user)
        .execute(&pool)
        .await
        .expect("simulate lost sync control counter");
    let (status, reset) = sync_call(
        &app,
        &service_token,
        user,
        device1,
        session1,
        Some(&reset_token),
        100,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "stale upper must reset: {reset}"
    );
    assert_eq!(reset["error"]["code"], "reset_required");
    assert_eq!(reset["error"]["reset_scope"], "sync");
    assert!(reset.get("token").is_none());

    pool.close().await;
}
