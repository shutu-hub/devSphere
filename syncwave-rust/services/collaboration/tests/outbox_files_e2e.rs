//! Live end-to-end check of the Collaboration Outbox -> NATS Files reference
//! stream -> Files worker consumer -> Files DB lifecycle. It is ignored by
//! default because it needs the running live outbox worker and Files worker.
use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{sync::Arc, time::Duration as StdDuration};
use syncwave_collaboration::build_router_with_generator;
use syncwave_platform::{
    health::Dependencies,
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
};
use tower::ServiceExt;

const PNG_1X1_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";

macro_rules! wait_until {
    ($label:expr, $timeout:expr, async $body:block) => {{
        let deadline = tokio::time::Instant::now() + StdDuration::from_secs($timeout);
        loop {
            #[allow(clippy::redundant_closure_call)]
            let ready = (|| async $body)().await;
            if ready {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!("timed out waiting for {}", $label);
            }
            tokio::time::sleep(StdDuration::from_millis(300)).await;
        }
    }};
}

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
        .expect("collaboration runtime db")
}

async fn files_db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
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
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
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
            "device": {"name": "Outbox Files E2E", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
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
        Some(json!({"type": "group", "name": format!("Outbox files {}", unique("g")), "member_ids": members})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "group: {body}");
    snowflake_id(&body["id"])
}

async fn upload_ready(token: &str, purpose: &str, name: &str) -> SnowflakeId {
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let bytes = STANDARD.decode(PNG_1X1_BASE64).expect("png fixture");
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

async fn send_message(
    app: &Router,
    token: &str,
    room_id: SnowflakeId,
    client_msg_id: &str,
    content_type: &str,
    content: &str,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/v1/rooms/{room_id}/messages"),
        Some(token),
        Some(json!({
            "client_msg_id": client_msg_id,
            "content_type": content_type,
            "content": content
        })),
    )
    .await
}

async fn files_single(token: &str, file_id: SnowflakeId, grant: Option<&str>) -> (u16, Value) {
    let base = env("SYNCWAVE_FILES_INTERNAL_URL");
    let client = reqwest::Client::builder()
        .timeout(StdDuration::from_secs(10))
        .no_proxy()
        .build()
        .expect("http client");
    let mut builder = client
        .get(format!("{base}/v1/files/{file_id}"))
        .bearer_auth(token);
    if let Some(grant) = grant {
        builder = builder.header("x-syncwave-file-grant", grant);
    }
    let response = builder.send().await.expect("Files read");
    let status = response.status().as_u16();
    let value: Value = response.json().await.unwrap_or(Value::Null);
    (status, value)
}

#[tokio::test]
#[ignore = "requires running live outbox worker, NATS Files stream and Files worker"]
async fn outbox_and_files_worker_confirm_release_avatar_and_scope_references() {
    let (app, deps) = test_app(6201).await;
    let pool = db().await;
    let fpool = files_db().await;
    let (_a, a_token) = identity_user("e2ea").await;
    let (b, b_token) = identity_user("e2eb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let room = create_group(&app, &a_token, &[b]).await;

    // --- message reference confirm -----------------------------------------
    let image_file = upload_ready(&b_token, "message", "e2e.png").await;
    let content = format!("{{\"file_id\":\"{image_file}\"}}");
    let (status, ack) = send_message(&app, &b_token, room, "e2e-img", "image", &content).await;
    assert_eq!(status, StatusCode::OK, "image send: {ack}");
    let message_id = snowflake_id(&ack["message_id"]);

    wait_until!("file.reference.confirmed outbox published", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events \
             WHERE event_type = 'file.reference.confirmed' AND status = 'published' \
               AND aggregate_type = 'message' AND aggregate_id = $1",
        )
        .bind(message_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        count == 1
    });
    wait_until!("Files message reference confirmed and bound", 30, async {
        let reference: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'message' AND ref_id = $2 \
               AND confirmed_at IS NOT NULL",
        )
        .bind(image_file)
        .bind(message_id)
        .fetch_one(&fpool)
        .await
        .unwrap();
        let bound: i64 =
            sqlx::query_scalar("SELECT count(*) FROM files WHERE id = $1 AND bound_at IS NOT NULL")
                .bind(image_file)
                .fetch_one(&fpool)
                .await
                .unwrap();
        reference == 1 && bound == 1
    });
    // Once bound, even the upload owner needs a Collaboration grant.
    let (status, body) = files_single(&b_token, image_file, None).await;
    assert_eq!(status, 404, "bound owner without grant: {body}");
    let (status, grant_body) = call(
        &app,
        "POST",
        "/v1/file-grants",
        Some(&b_token),
        Some(json!({"items": [{"file_id": image_file.to_string(), "context": {"kind": "message", "message_id": message_id.to_string()}}]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "grant: {grant_body}");
    let grant = grant_body["grants"][0]["grant"].as_str().unwrap();
    let (status, single) = files_single(&b_token, image_file, Some(grant)).await;
    assert_eq!(status, 200, "bound owner with grant: {single}");
    assert_eq!(single["id"], image_file.to_string());

    // --- message reference release on recall --------------------------------
    let (status, recalled) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/messages/{message_id}/recall"),
        Some(&b_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "recall: {recalled}");
    wait_until!("file.reference.released outbox published", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events \
             WHERE event_type = 'file.reference.released' AND status = 'published' \
               AND aggregate_type = 'message' AND aggregate_id = $1 AND aggregate_version = 2",
        )
        .bind(message_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        count == 1
    });
    wait_until!("Files message reference released", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'message' AND ref_id = $2",
        )
        .bind(image_file)
        .bind(message_id)
        .fetch_one(&fpool)
        .await
        .unwrap();
        count == 0
    });

    // --- room avatar confirm / replace / clear ------------------------------
    let avatar_one = upload_ready(&a_token, "room_avatar", "a1.png").await;
    let avatar_two = upload_ready(&a_token, "room_avatar", "a2.png").await;
    let (status, set) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        Some(json!({"expected_profile_version": 1, "avatar_file_id": avatar_one.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "set avatar: {set}");
    wait_until!("avatar reference confirmed", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'room_avatar' AND ref_id = $2 \
               AND scope_id = $2 AND ref_version = 2 AND confirmed_at IS NOT NULL",
        )
        .bind(avatar_one)
        .bind(room)
        .fetch_one(&fpool)
        .await
        .unwrap();
        let bound: i64 =
            sqlx::query_scalar("SELECT count(*) FROM files WHERE id = $1 AND bound_at IS NOT NULL")
                .bind(avatar_one)
                .fetch_one(&fpool)
                .await
                .unwrap();
        count == 1 && bound == 1
    });
    let (status, replace) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        Some(json!({"expected_profile_version": 2, "avatar_file_id": avatar_two.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "replace avatar: {replace}");
    wait_until!("old avatar released and new avatar confirmed", 30, async {
        let old: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'room_avatar' AND ref_id = $2",
        )
        .bind(avatar_one)
        .bind(room)
        .fetch_one(&fpool)
        .await
        .unwrap();
        let new: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'room_avatar' AND ref_id = $2 \
               AND ref_version = 3 AND confirmed_at IS NOT NULL",
        )
        .bind(avatar_two)
        .bind(room)
        .fetch_one(&fpool)
        .await
        .unwrap();
        old == 0 && new == 1
    });
    let (status, cleared) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        Some(json!({"expected_profile_version": 3, "avatar_file_id": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear avatar: {cleared}");
    wait_until!("cleared avatar reference released", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'room_avatar' AND ref_id = $2",
        )
        .bind(avatar_two)
        .bind(room)
        .fetch_one(&fpool)
        .await
        .unwrap();
        count == 0
    });

    // --- disband room scope release (message + room_avatar) -----------------
    let avatar_three = upload_ready(&a_token, "room_avatar", "a3.png").await;
    let (status, set3) = call(
        &app,
        "PATCH",
        &format!("/v1/rooms/{room}"),
        Some(&a_token),
        Some(json!({"expected_profile_version": 4, "avatar_file_id": avatar_three.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "set avatar 3: {set3}");
    let image_two = upload_ready(&b_token, "message", "m2.png").await;
    let content_two = format!("{{\"file_id\":\"{image_two}\"}}");
    let (status, ack_two) =
        send_message(&app, &b_token, room, "e2e-img-2", "image", &content_two).await;
    assert_eq!(status, StatusCode::OK, "second image: {ack_two}");
    let message_two = snowflake_id(&ack_two["message_id"]);
    wait_until!("scope references confirmed before disband", 30, async {
        let refs: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE scope_id = $1 AND ref_type IN ('message', 'room_avatar') \
               AND confirmed_at IS NOT NULL",
        )
        .bind(room)
        .fetch_one(&fpool)
        .await
        .unwrap();
        refs >= 2
    });
    let acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room)
        .fetch_one(&pool)
        .await
        .unwrap();
    let (status, disband_body) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room}?expected_acl_version={acl_version}"),
        Some(&a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "disband: {disband_body}");
    wait_until!("file.scope.released outbox published", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events \
             WHERE event_type = 'file.scope.released' AND status = 'published' \
               AND aggregate_type = 'room' AND aggregate_id = $1",
        )
        .bind(room)
        .fetch_one(&pool)
        .await
        .unwrap();
        count == 1
    });
    wait_until!("Files room scope references released", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE scope_id = $1 AND ref_type IN ('message', 'room_avatar')",
        )
        .bind(room)
        .fetch_one(&fpool)
        .await
        .unwrap();
        count == 0
    });
    // Sanity: unrelated message reference remained protected until scope release.
    let message_two_refs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references WHERE ref_type = 'message' AND ref_id = $1",
    )
    .bind(message_two)
    .fetch_one(&fpool)
    .await
    .unwrap();
    assert_eq!(message_two_refs, 0);

    deps.close().await;
    pool.close().await;
    fpool.close().await;
}
