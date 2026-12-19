//! Live end-to-end check of favorite user-aggregate Outbox -> NATS Files
//! reference stream -> Files worker -> Files DB lifecycle. Ignored by default
//! because it requires the running live outbox worker and Files worker; run
//! explicitly after the coordinated 0007/v4 cutover window.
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
        .expect("Identity register");
    assert_eq!(register.status(), reqwest::StatusCode::CREATED);
    let login = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "Favorites outbox E2E", "platform": "test"}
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
        Some(json!({"type": "group", "name": format!("Favorites {}", unique("g")), "member_ids": members})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "group: {body}");
    snowflake_id(&body["id"])
}

async fn upload_sticker(token: &str) -> SnowflakeId {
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
        .header("x-syncwave-purpose", "sticker")
        .header("x-syncwave-filename", "fav-e2e.png")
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

#[tokio::test]
#[ignore = "requires running live outbox worker, NATS Files stream and Files worker"]
async fn favorite_outbox_confirm_release_readd_and_scope_preserve_are_live() {
    let (app, deps) = test_app(6401).await;
    let pool = db().await;
    let fpool = files_db().await;
    let (a, a_token) = identity_user("fave2ea").await;
    let (b, b_token) = identity_user("fave2eb").await;
    make_friends(&app, &a_token, &b_token, b).await;
    let room = create_group(&app, &a_token, &[b]).await;

    // B owns a sticker, sends a sticker message; A favorites it from source.
    let sticker_file = upload_sticker(&b_token).await;
    let content = format!("{{\"file_id\":\"{sticker_file}\"}}");
    let (status, ack) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/messages"),
        Some(&b_token),
        Some(
            json!({"client_msg_id": "src-sticker", "content_type": "sticker", "content": content}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sticker message: {ack}");
    let source_message = snowflake_id(&ack["message_id"]);
    let (status, added) = call(
        &app,
        "POST",
        "/v1/stickers/favorites",
        Some(&a_token),
        Some(json!({"file_id": sticker_file.to_string(), "source_message_id": source_message.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "favorite add: {added}");
    let first_version: i64 = sqlx::query_scalar(
        "SELECT favorite_version FROM user_sticker_favorites WHERE user_id = $1 AND file_id = $2",
    )
    .bind(a)
    .bind(sticker_file)
    .fetch_one(&pool)
    .await
    .unwrap();

    wait_until!("favorite confirmed outbox published", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events \
             WHERE event_type = 'file.reference.confirmed' AND status = 'published' \
               AND aggregate_type = 'user' AND aggregate_id = $1 AND aggregate_version = $2",
        )
        .bind(a)
        .bind(first_version)
        .fetch_one(&pool)
        .await
        .unwrap();
        count == 1
    });
    wait_until!("Files favorite reference confirmed", 30, async {
        let reference: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2 \
               AND scope_id IS NULL AND ref_version = $3 AND confirmed_at IS NOT NULL",
        )
        .bind(sticker_file)
        .bind(a)
        .bind(first_version)
        .fetch_one(&fpool)
        .await
        .unwrap();
        reference == 1
    });

    // Cancel favorite: user release event published, Files favorite reference gone.
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/stickers/favorites/{sticker_file}"),
        Some(&a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let tomb_version: i64 = sqlx::query_scalar(
        "SELECT favorite_version FROM user_sticker_favorites WHERE user_id = $1 AND file_id = $2",
    )
    .bind(a)
    .bind(sticker_file)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(tomb_version > first_version);
    wait_until!("favorite released outbox published", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events \
             WHERE event_type = 'file.reference.released' AND status = 'published' \
               AND aggregate_type = 'user' AND aggregate_id = $1 AND aggregate_version = $2",
        )
        .bind(a)
        .bind(tomb_version)
        .fetch_one(&pool)
        .await
        .unwrap();
        count == 1
    });
    wait_until!("Files favorite reference released", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2",
        )
        .bind(sticker_file)
        .bind(a)
        .fetch_one(&fpool)
        .await
        .unwrap();
        count == 0
    });

    // Re-add from the still-visible source message: higher version confirmed.
    let (status, readd) = call(
        &app,
        "POST",
        "/v1/stickers/favorites",
        Some(&a_token),
        Some(json!({"file_id": sticker_file.to_string(), "source_message_id": source_message.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "re-add: {readd}");
    let readd_version: i64 = sqlx::query_scalar(
        "SELECT favorite_version FROM user_sticker_favorites WHERE user_id = $1 AND file_id = $2",
    )
    .bind(a)
    .bind(sticker_file)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(readd_version > tomb_version);
    wait_until!("favorite re-add confirmed in Files", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2 \
               AND scope_id IS NULL AND ref_version = $3 AND confirmed_at IS NOT NULL",
        )
        .bind(sticker_file)
        .bind(a)
        .bind(readd_version)
        .fetch_one(&fpool)
        .await
        .unwrap();
        count == 1
    });

    // Source message recall releases the message reference but keeps the favorite.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/v1/rooms/{room}/messages/{source_message}/recall"),
        Some(&b_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    wait_until!("files message reference released after recall", 30, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'message' AND ref_id = $2",
        )
        .bind(sticker_file)
        .bind(source_message)
        .fetch_one(&fpool)
        .await
        .unwrap();
        count == 0
    });
    let favorite_still_there: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_references \
         WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2 \
           AND confirmed_at IS NOT NULL",
    )
    .bind(sticker_file)
    .bind(a)
    .fetch_one(&fpool)
    .await
    .unwrap();
    assert_eq!(
        favorite_still_there, 1,
        "source recall must not release favorite ref"
    );

    // Disband room: room scope release clears message/room_avatar refs but keeps favorites.
    let acl: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room)
        .fetch_one(&pool)
        .await
        .unwrap();
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/rooms/{room}?expected_acl_version={acl}"),
        Some(&a_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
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
    // Give the Files worker time to consume the scope event and verify the
    // favorite reference survives (retry a few times while scope cleanup runs).
    let deadline = tokio::time::Instant::now() + StdDuration::from_secs(15);
    loop {
        let scoped: i64 =
            sqlx::query_scalar("SELECT count(*) FROM file_references WHERE scope_id = $1")
                .bind(room)
                .fetch_one(&fpool)
                .await
                .unwrap();
        let favorites: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'sticker_favorite' AND ref_id = $2 \
               AND confirmed_at IS NOT NULL",
        )
        .bind(sticker_file)
        .bind(a)
        .fetch_one(&fpool)
        .await
        .unwrap();
        if scoped == 0 && favorites == 1 {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("favorite reference must survive disband scope release (scoped={scoped}, favorites={favorites})");
        }
        tokio::time::sleep(StdDuration::from_millis(300)).await;
    }

    deps.close().await;
    pool.close().await;
    fpool.close().await;
}
