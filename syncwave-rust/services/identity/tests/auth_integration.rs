use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{collections::BTreeSet, sync::Arc};
use syncwave_identity::{build_router_with_generator, build_router_with_generator_and_admin_ids};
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

fn token_session_id(token: &str) -> SnowflakeId {
    token
        .split('.')
        .nth(1)
        .expect("token session segment")
        .parse()
        .expect("decimal snowflake session id")
}

fn assert_correlation_id(value: &str) {
    assert_eq!(value.len(), 32);
    assert!(value.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert!(!value.contains('-'));
}

async fn test_app(instance_id: u16) -> (Router, Arc<Dependencies>) {
    build_router_with_generator(test_generator(instance_id))
        .await
        .expect("real Identity assembly must succeed")
}

async fn test_app_with_admin_ids(
    instance_id: u16,
    admin_user_ids: BTreeSet<SnowflakeId>,
) -> (Router, Arc<Dependencies>) {
    build_router_with_generator_and_admin_ids(test_generator(instance_id), admin_user_ids)
        .await
        .expect("real Identity assembly with admin allowlist must succeed")
}

async fn db() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .connect(&env("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("inspect through real runtime PostgreSQL role")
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
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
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
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

async fn register(app: &Router, username: &str, password: &str) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/v1/auth/register",
        None,
        &[],
        Some(json!({"username": username, "password": password})),
    )
    .await
}

async fn login(app: &Router, username: &str, password: &str) -> (StatusCode, Value) {
    login_with_device(app, username, password, "P1 test device", "test").await
}

async fn login_with_device(
    app: &Router,
    username: &str,
    password: &str,
    name: &str,
    platform: &str,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/v1/auth/login",
        None,
        &[],
        Some(json!({
            "username": username,
            "password": password,
            "device": {"name": name, "platform": platform}
        })),
    )
    .await
}

fn access_token(login: &Value) -> String {
    login["access_token"].as_str().unwrap().to_string()
}

fn refresh_token(login: &Value) -> String {
    login["refresh_token"].as_str().unwrap().to_string()
}

fn session_by_id(body: &Value, session_id: SnowflakeId) -> &Value {
    body["sessions"]
        .as_array()
        .expect("sessions array")
        .iter()
        .find(|session| session["session_id"] == session_id.to_string())
        .expect("session present")
}

fn session_page_ids(body: &Value) -> Vec<SnowflakeId> {
    body["sessions"]
        .as_array()
        .expect("sessions array")
        .iter()
        .map(|session| {
            session["session_id"]
                .as_str()
                .expect("session id")
                .parse()
                .expect("decimal session id")
        })
        .collect()
}

fn snowflake_from_value(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("SnowflakeId JSON string")
        .parse()
        .expect("decimal SnowflakeId")
}

fn query_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(*byte as char);
            }
            other => encoded.push_str(&format!("%{other:02X}")),
        }
    }
    encoded
}

fn user_page_ids(body: &Value) -> Vec<SnowflakeId> {
    body["users"]
        .as_array()
        .expect("users array")
        .iter()
        .map(|user| snowflake_from_value(&user["id"]))
        .collect()
}

fn assert_user_info_shape(value: &Value) {
    for field in [
        "id",
        "username",
        "display_name",
        "bio",
        "avatar_url",
        "ex",
        "global_recv_msg_opt",
        "app_manager_level",
        "created_at",
        "updated_at",
    ] {
        assert!(value.get(field).is_some(), "missing UserInfo field {field}");
    }
    for forbidden in [
        "password",
        "password_hash",
        "password_algorithm",
        "access_token",
        "refresh_token",
        "access_token_hash",
        "refresh_token_hash",
    ] {
        assert!(
            value.get(forbidden).is_none(),
            "unexpected private field {forbidden}"
        );
    }
}

fn assert_command_shape(value: &Value) {
    let object = value.as_object().expect("CommandInfo object");
    assert_eq!(object.len(), 6, "unexpected CommandInfo field set");
    for field in ["type", "uuid", "value", "ex", "created_at", "updated_at"] {
        assert!(
            object.contains_key(field),
            "missing CommandInfo field {field}"
        );
    }
}

fn assert_client_config_entry_shape(value: &Value) {
    let object = value.as_object().expect("client config entry object");
    assert_eq!(object.len(), 4, "unexpected client config field set");
    for field in ["key", "value", "created_at", "updated_at"] {
        assert!(
            object.contains_key(field),
            "missing client config field {field}"
        );
    }
}

fn client_config_page_keys(body: &Value) -> Vec<String> {
    body["configs"]
        .as_array()
        .expect("configs array")
        .iter()
        .map(|entry| entry["key"].as_str().expect("config key").to_string())
        .collect()
}

fn notification_page_ids(body: &Value) -> Vec<SnowflakeId> {
    body["accounts"]
        .as_array()
        .expect("notification accounts array")
        .iter()
        .map(|account| snowflake_from_value(&account["id"]))
        .collect()
}

async fn admin_notification_accounts(
    app: &Router,
    token: &str,
    query: &str,
) -> (StatusCode, Value) {
    let uri = if query.is_empty() {
        "/v1/admin/notification-accounts".to_string()
    } else {
        format!("/v1/admin/notification-accounts?{query}")
    };
    call(app, "GET", &uri, Some(token), &[], None).await
}

async fn create_notification_account(
    app: &Router,
    token: &str,
    display_name: &str,
    app_manager_level: i16,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/v1/admin/notification-accounts",
        Some(token),
        &[],
        Some(json!({
            "display_name": display_name,
            "app_manager_level": app_manager_level
        })),
    )
    .await
}

async fn set_manager_level(
    app: &Router,
    token: &str,
    user_id: SnowflakeId,
    app_manager_level: i16,
) -> (StatusCode, Value) {
    call(
        app,
        "PUT",
        &format!("/v1/admin/users/{user_id}/app-manager-level"),
        Some(token),
        &[],
        Some(json!({"app_manager_level": app_manager_level})),
    )
    .await
}

struct AdminFixtureUser {
    id: SnowflakeId,
    username: String,
    display_name: String,
    app_manager_level: i16,
}

fn expected_fixture_ids(
    fixtures: &[AdminFixtureUser],
    predicate: impl Fn(&AdminFixtureUser) -> bool,
) -> Vec<SnowflakeId> {
    let mut ids: Vec<SnowflakeId> = fixtures
        .iter()
        .filter(|fixture| predicate(fixture))
        .map(|fixture| fixture.id)
        .collect();
    ids.sort();
    ids
}

async fn profile_row(
    pool: &PgPool,
    user_id: SnowflakeId,
) -> (
    String,
    String,
    Option<String>,
    String,
    i16,
    i16,
    chrono::DateTime<chrono::Utc>,
) {
    sqlx::query_as(
        "SELECT display_name, bio, avatar_url, ex, global_recv_msg_opt, app_manager_level, \
                updated_at \
         FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("profile row")
}

async fn admin_search(app: &Router, token: &str, query: &str) -> (StatusCode, Value) {
    let uri = if query.is_empty() {
        "/v1/admin/users".to_string()
    } else {
        format!("/v1/admin/users?{query}")
    };
    call(app, "GET", &uri, Some(token), &[], None).await
}

#[tokio::test]
async fn registration_login_profile_and_logout_use_real_postgres() {
    let (app, deps) = test_app(1).await;
    let username = unique("reg");
    let mixed = format!("Mixed_{}", &username[3..]);
    let password = "correct horse battery";

    // Username normalization and invalid input rules.
    let (status, body) = register(&app, &mixed, password).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["user"]["username"], mixed.to_ascii_lowercase());
    assert!(body["user"].get("password_hash").is_none());
    assert!(body.get("password").is_none());
    let (status, body) = register(&app, &mixed.to_ascii_lowercase(), password).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "username_taken");

    let (status, body) = register(&app, "Bad Name", password).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    assert_correlation_id(body["error"]["request_id"].as_str().unwrap());
    let (status, _) = register(&app, &unique("short"), "1234567").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = register(&app, &unique("long"), &"x".repeat(129)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Generic credential failure for unknown and wrong password.
    let (status, _) = login(&app, &unique("missing"), password).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = login(&app, &mixed, "wrong password").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, login_body) = login(&app, &mixed, password).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(login_body["token_type"], "Bearer");
    assert_eq!(login_body["expires_in"], 900);
    assert_eq!(login_body["user"]["username"], mixed.to_ascii_lowercase());
    let access = access_token(&login_body);
    let refresh = refresh_token(&login_body);
    assert!(access.starts_with("swa2."));
    assert!(refresh.starts_with("swr2."));
    let user_id = login_body["user"]["id"].as_str().unwrap().to_string();
    let user_id_value: SnowflakeId = user_id.parse().expect("decimal snowflake user id");
    let session_id = token_session_id(&access);
    assert_eq!(session_id, token_session_id(&refresh));
    assert!(session_id.get() > 0);

    let pool = db().await;
    let hash: String =
        sqlx::query_scalar("SELECT password_hash FROM user_credentials WHERE user_id = $1")
            .bind(user_id_value)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(hash.starts_with("$argon2id$v=19$m=65536,t=3,p=1$"));
    assert!(!hash.contains(password));
    assert!(!login_body.to_string().contains(&hash));
    let hash_lengths: (i32, i32) = sqlx::query_as(
        "SELECT octet_length(access_token_hash), octet_length(refresh_token_hash) \
         FROM sessions WHERE id = $1",
    )
    .bind(session_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(hash_lengths, (32, 32));

    let (status, me) = call(&app, "GET", "/v1/users/me", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["id"], user_id);
    let (status, patched) = call(
        &app,
        "PATCH",
        "/v1/users/me",
        Some(&access),
        &[],
        Some(json!({"display_name": "P1 User", "bio": "real profile", "avatar_url": "https://example.test/a.png"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(patched["display_name"], "P1 User");
    assert_eq!(patched["bio"], "real profile");
    let (status, target) = call(
        &app,
        "GET",
        &format!("/v1/users/{user_id}"),
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(target["id"], user_id);
    let (status, _) = call(
        &app,
        "GET",
        "/v1/users/00000000-0000-0000-0000-000000001001",
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let missing_id = test_generator(101).next().expect("test missing user id");
    let (status, missing) = call(
        &app,
        "GET",
        &format!("/v1/users/{missing_id}"),
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["error"]["code"], "user_not_found");

    // Exact username lookup is authenticated and reuses the public profile view.
    let (status, found) = call(
        &app,
        "GET",
        &format!("/v1/users/by-username/{}", mixed.to_ascii_uppercase()),
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(found["id"], user_id);
    assert_eq!(found["username"], mixed.to_ascii_lowercase());
    assert_eq!(found["display_name"], "P1 User");
    assert!(found.get("password_hash").is_none());
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/users/by-username/{mixed}"),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, missing) = call(
        &app,
        "GET",
        &format!("/v1/users/by-username/{}", unique("lookup")),
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["error"]["code"], "user_not_found");
    let (status, invalid) = call(
        &app,
        "GET",
        "/v1/users/by-username/not-a-valid-name",
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid["error"]["code"], "invalid_request");

    let (status, _) = call(&app, "POST", "/v1/auth/logout", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/refresh",
        None,
        &[],
        Some(json!({"refresh_token": refresh})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let revoked_at: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT revoked_at FROM sessions WHERE id = $1")
            .bind(session_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(revoked_at.is_some());
    oracle_cleanup(&pool, user_id_value).await;
    deps.close().await;
}

#[tokio::test]
async fn internal_sync_commands_and_client_configs_are_real_and_service_scoped() {
    let (app, deps) = test_app(94).await;
    let password = "internal sync identity password";
    let username = unique("syncint");
    let (status, registered) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&registered["user"]["id"]);
    let (status, login) =
        login_with_device(&app, &username, password, "Internal sync test", "test").await;
    assert_eq!(status, StatusCode::OK);
    let access = access_token(&login);
    let pool = db().await;
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let commands_uri = format!("/v1/users/{user_id}/commands");

    for (command_type, uuid) in [(2, "alpha"), (7, "beta"), (7, "zeta")] {
        let (status, created) = call(
            &app,
            "POST",
            &commands_uri,
            Some(&access),
            &[],
            Some(json!({
                "type": command_type,
                "uuid": uuid,
                "value": format!("value-{uuid}"),
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "seed command: {created}");
    }
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/users/{user_id}/client-config"),
        Some(&access),
        &[],
        Some(json!({"configs": {"cfg_a": "va", "cfg_b": "vb"}})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let internal_commands = format!("/internal/v1/users/{user_id}/commands");
    let (status, first_page) = call(
        &app,
        "GET",
        &format!("{internal_commands}?limit=2"),
        Some(&collaboration),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "commands page: {first_page}");
    assert_eq!(
        first_page["commands"].as_array().expect("commands").len(),
        2
    );
    assert_eq!(first_page["has_more"], true);
    let next_type = first_page["next_after_type"].as_i64().expect("next type");
    let next_uuid = first_page["next_after_uuid"]
        .as_str()
        .expect("next uuid")
        .to_string();
    let (status, second_page) = call(
        &app,
        "GET",
        &format!(
            "{internal_commands}?limit=2&after_type={next_type}&after_uuid={}",
            query_encode(&next_uuid)
        ),
        Some(&collaboration),
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "commands second page: {second_page}"
    );
    assert_eq!(
        second_page["commands"].as_array().expect("commands").len(),
        1
    );
    assert_eq!(second_page["has_more"], false);
    assert!(second_page["next_after_type"].is_null());
    assert!(second_page["next_after_uuid"].is_null());
    for uri in [
        format!("{internal_commands}?after_type=7"),
        format!("{internal_commands}?after_type=7&after_uuid=bad%20uuid"),
        format!("{internal_commands}?limit=201"),
    ] {
        let (status, error) = call(&app, "GET", &uri, Some(&collaboration), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "invalid query: {error}");
    }
    for (label, token) in [
        ("realtime", Some(realtime.as_str())),
        ("user", Some(access.as_str())),
        ("missing", None),
    ] {
        let (status, error) = call(
            &app,
            "GET",
            &format!("{internal_commands}?limit=1"),
            token,
            &[],
            None,
        )
        .await;
        let expected = if label == "realtime" {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::UNAUTHORIZED
        };
        assert_eq!(status, expected, "{label}: {error}");
    }

    let internal_configs = format!("/internal/v1/users/{user_id}/client-configs");
    let (status, first_page) = call(
        &app,
        "GET",
        &format!("{internal_configs}?limit=1"),
        Some(&collaboration),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "config page: {first_page}");
    assert_eq!(first_page["configs"].as_array().expect("configs").len(), 1);
    assert_eq!(first_page["has_more"], true);
    let next_key = first_page["next_after_key"]
        .as_str()
        .expect("next config key")
        .to_string();
    let (status, second_page) = call(
        &app,
        "GET",
        &format!(
            "{internal_configs}?limit=1&after_key={}",
            query_encode(&next_key)
        ),
        Some(&collaboration),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "config second page: {second_page}");
    assert_eq!(second_page["configs"].as_array().expect("configs").len(), 1);
    assert_eq!(second_page["has_more"], false);
    assert!(second_page["next_after_key"].is_null());
    for uri in [
        format!("{internal_configs}?after_key=bad%20key"),
        format!("{internal_configs}?limit=201"),
    ] {
        let (status, error) = call(&app, "GET", &uri, Some(&collaboration), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "invalid query: {error}");
    }
    let (status, error) = call(
        &app,
        "GET",
        &format!("{internal_configs}?limit=1"),
        Some(&realtime),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(error["error"]["code"], "service_not_allowed");
    let (status, error) = call(
        &app,
        "GET",
        &format!("{internal_configs}?limit=1"),
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(error["error"]["code"], "unauthorized");

    let missing = test_generator(95).next().expect("missing user id");
    for uri in [
        format!("/internal/v1/users/{missing}/commands"),
        format!("/internal/v1/users/{missing}/client-configs"),
    ] {
        let (status, error) = call(&app, "GET", &uri, Some(&collaboration), &[], None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "missing user: {error}");
        assert_eq!(error["error"]["code"], "user_not_found");
    }

    oracle_cleanup(&pool, user_id).await;
    deps.close().await;
}

async fn oracle_cleanup(pool: &PgPool, user_id: SnowflakeId) {
    // Test data is isolated to the dedicated user; cleanup proves no dependency
    // on pre-seeded accounts and keeps repeated real runs bounded. There are no
    // database cascades: remove dependent rows explicitly under the no-FK rule.
    let mut tx = pool.begin().await.expect("cleanup transaction");
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .expect("cleanup sessions");
    sqlx::query("DELETE FROM devices WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .expect("cleanup devices");
    sqlx::query("DELETE FROM user_commands WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .expect("cleanup commands");
    sqlx::query("DELETE FROM user_client_configs WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .expect("cleanup client configs");
    sqlx::query("DELETE FROM user_credentials WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .expect("cleanup credentials");
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .expect("cleanup user");
    tx.commit().await.expect("cleanup commit");
}

async fn oracle_cleanup_many(pool: &PgPool, user_ids: &[SnowflakeId]) {
    if user_ids.is_empty() {
        return;
    }
    let ids = user_ids.to_vec();
    let mut tx = pool.begin().await.expect("cleanup transaction");
    sqlx::query("DELETE FROM sessions WHERE user_id = ANY($1)")
        .bind(ids.clone())
        .execute(&mut *tx)
        .await
        .expect("cleanup sessions");
    sqlx::query("DELETE FROM devices WHERE user_id = ANY($1)")
        .bind(ids.clone())
        .execute(&mut *tx)
        .await
        .expect("cleanup devices");
    sqlx::query("DELETE FROM user_commands WHERE user_id = ANY($1)")
        .bind(ids.clone())
        .execute(&mut *tx)
        .await
        .expect("cleanup commands");
    sqlx::query("DELETE FROM user_client_configs WHERE user_id = ANY($1)")
        .bind(ids.clone())
        .execute(&mut *tx)
        .await
        .expect("cleanup client configs");
    sqlx::query("DELETE FROM user_credentials WHERE user_id = ANY($1)")
        .bind(ids.clone())
        .execute(&mut *tx)
        .await
        .expect("cleanup credentials");
    sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(ids)
        .execute(&mut *tx)
        .await
        .expect("cleanup users");
    tx.commit().await.expect("cleanup commit");
}

#[tokio::test]
async fn refresh_rotation_replay_retry_and_logout_are_real() {
    let (app, deps) = test_app(2).await;
    let username = unique("ref");
    let password = "refresh password 123";
    let (status, _) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, first_login) = login(&app, &username, password).await;
    let first_access = access_token(&first_login);
    let first_refresh = refresh_token(&first_login);
    let user_id: SnowflakeId = first_login["user"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .expect("decimal snowflake user id");
    let first_session = token_session_id(&first_access);

    let (status, rotated) = call(
        &app,
        "POST",
        "/v1/auth/refresh",
        None,
        &[],
        Some(json!({"refresh_token": first_refresh})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(rotated["access_token"]
        .as_str()
        .unwrap()
        .starts_with("swa2."));
    assert!(rotated["refresh_token"]
        .as_str()
        .unwrap()
        .starts_with("swr2."));
    assert_ne!(rotated["access_token"], first_login["access_token"]);
    assert_ne!(rotated["refresh_token"], first_login["refresh_token"]);
    assert_eq!(rotated["expires_in"], 900);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&first_access), &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let second_access = rotated["access_token"].as_str().unwrap().to_string();
    assert_eq!(token_session_id(&second_access), first_session);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&second_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);

    // Reusing the rotated-away refresh token is a replay and revokes the session.
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/refresh",
        None,
        &[],
        Some(json!({"refresh_token": first_refresh})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "invalid_refresh_token");
    let pool = db().await;
    let session_id = token_session_id(&second_access);
    let (revoked_reason, generation): (Option<String>, i64) =
        sqlx::query_as("SELECT revoked_reason, refresh_generation FROM sessions WHERE id = $1")
            .bind(session_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(generation, 1);
    assert_eq!(revoked_reason.as_deref(), Some("refresh_replay"));

    // A concurrent refresh race: exactly one rotates, the rest detect replay and
    // the session ends revoked. The lock/transaction is real PostgreSQL.
    let (_, second_login) = login(&app, &username, password).await;
    let concurrent_refresh = refresh_token(&second_login);
    let second_session = token_session_id(&access_token(&second_login));
    let (a, b, c, d, e) = tokio::join!(
        call(
            &app,
            "POST",
            "/v1/auth/refresh",
            None,
            &[],
            Some(json!({"refresh_token": concurrent_refresh}))
        ),
        call(
            &app,
            "POST",
            "/v1/auth/refresh",
            None,
            &[],
            Some(json!({"refresh_token": concurrent_refresh}))
        ),
        call(
            &app,
            "POST",
            "/v1/auth/refresh",
            None,
            &[],
            Some(json!({"refresh_token": concurrent_refresh}))
        ),
        call(
            &app,
            "POST",
            "/v1/auth/refresh",
            None,
            &[],
            Some(json!({"refresh_token": concurrent_refresh}))
        ),
        call(
            &app,
            "POST",
            "/v1/auth/refresh",
            None,
            &[],
            Some(json!({"refresh_token": concurrent_refresh}))
        ),
    );
    let successes = [&a, &b, &c, &d, &e]
        .into_iter()
        .filter(|(status, _)| *status == StatusCode::OK)
        .count();
    assert_eq!(successes, 1);
    let reason: Option<String> =
        sqlx::query_scalar("SELECT revoked_reason FROM sessions WHERE id = $1")
            .bind(second_session)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(reason.as_deref(), Some("refresh_replay"));
    oracle_cleanup(&pool, user_id).await;
    deps.close().await;
}

#[tokio::test]
async fn ws_tickets_are_real_redis_single_use_and_internal_only() {
    let (app, deps) = test_app(3).await;
    let username = unique("tkt");
    let password = "ws ticket password";
    let (_, _) = register(&app, &username, password).await;
    let (_, login_body) =
        login_with_device(&app, &username, password, "Ticket device", "win32").await;
    let access = access_token(&login_body);
    let user_id: SnowflakeId = login_body["user"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .expect("decimal snowflake user id");
    let session_id = token_session_id(&access);
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");

    let (status, ticket_body) =
        call(&app, "POST", "/v1/auth/ws-ticket", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let ticket = ticket_body["ticket"].as_str().unwrap().to_string();
    assert!(ticket.starts_with("wst2."));
    assert_eq!(ticket_body["expires_in"], 60);
    let key = format!(
        "syncwave:identity:ws_ticket:{}",
        hex::encode(Sha256::digest(ticket.as_bytes()))
    );
    let client = redis::Client::open(env("SYNCWAVE_BUSINESS_REDIS_URL")).unwrap();
    let mut redis_conn = client.get_multiplexed_async_connection().await.unwrap();
    let ttl: i64 = redis::cmd("TTL")
        .arg(&key)
        .query_async(&mut redis_conn)
        .await
        .unwrap();
    assert!((1..=60).contains(&ttl));

    // Browser/ordinary access token/forged headers cannot call internal verify.
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        None,
        &[],
        Some(json!({"ticket": ticket})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        Some(&access),
        &[],
        Some(json!({"ticket": ticket})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        Some(&collaboration),
        &[],
        Some(json!({"ticket": ticket})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, verified) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        Some(&realtime),
        &[],
        Some(json!({"ticket": ticket})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(verified["user_id"], user_id.to_string());
    assert_eq!(verified["session_id"], session_id.to_string());
    assert_eq!(verified["platform"], "win32");
    let verified_device: SnowflakeId = verified["device_id"]
        .as_str()
        .unwrap()
        .parse()
        .expect("decimal snowflake device id");
    assert!(verified_device.get() > 0);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        Some(&realtime),
        &[],
        Some(json!({"ticket": ticket})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A ticket issued before logout must fail after the session is revoked.
    let (_, login_two) = login(&app, &username, password).await;
    let access_two = access_token(&login_two);
    let (_, ticket_two_body) = call(
        &app,
        "POST",
        "/v1/auth/ws-ticket",
        Some(&access_two),
        &[],
        None,
    )
    .await;
    let ticket_two = ticket_two_body["ticket"].as_str().unwrap().to_string();
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&access_two),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        Some(&realtime),
        &[],
        Some(json!({"ticket": ticket_two})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Concurrent consumption: exactly one real Redis GETDEL succeeds.
    let (_, login_three) = login(&app, &username, password).await;
    let access_three = access_token(&login_three);
    let (_, ticket_three_body) = call(
        &app,
        "POST",
        "/v1/auth/ws-ticket",
        Some(&access_three),
        &[],
        None,
    )
    .await;
    let ticket_three = ticket_three_body["ticket"].as_str().unwrap().to_string();
    let (a, b, c, d, e) = tokio::join!(
        call(
            &app,
            "POST",
            "/internal/v1/auth/ws-tickets/verify",
            Some(&realtime),
            &[],
            Some(json!({"ticket": ticket_three}))
        ),
        call(
            &app,
            "POST",
            "/internal/v1/auth/ws-tickets/verify",
            Some(&realtime),
            &[],
            Some(json!({"ticket": ticket_three}))
        ),
        call(
            &app,
            "POST",
            "/internal/v1/auth/ws-tickets/verify",
            Some(&realtime),
            &[],
            Some(json!({"ticket": ticket_three}))
        ),
        call(
            &app,
            "POST",
            "/internal/v1/auth/ws-tickets/verify",
            Some(&realtime),
            &[],
            Some(json!({"ticket": ticket_three}))
        ),
        call(
            &app,
            "POST",
            "/internal/v1/auth/ws-tickets/verify",
            Some(&realtime),
            &[],
            Some(json!({"ticket": ticket_three}))
        ),
    );
    assert_eq!(
        [&a, &b, &c, &d, &e]
            .into_iter()
            .filter(|(status, _)| *status == StatusCode::OK)
            .count(),
        1
    );
    let pool = db().await;
    oracle_cleanup(&pool, user_id).await;
    deps.close().await;
}

#[tokio::test]
async fn internal_session_verify_and_batch_allowlist_are_real() {
    let (app, deps) = test_app(4).await;
    let username_a = unique("ina");
    let username_b = unique("inb");
    let password = "internal caller password";
    let (_, _) = register(&app, &username_a, password).await;
    let (_, _) = register(&app, &username_b, password).await;
    let (_, login_a) = login(&app, &username_a, password).await;
    let (_, login_b) = login(&app, &username_b, password).await;
    let access_a = access_token(&login_a);
    let user_a: SnowflakeId = login_a["user"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .expect("decimal snowflake user id");
    let user_b: SnowflakeId = login_b["user"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .expect("decimal snowflake user id");
    let user_a_text = user_a.to_string();
    let user_b_text = user_b.to_string();
    let session_a = token_session_id(&access_a);
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let files = env("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN");
    let social = env("SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN");
    let notifications = env("SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN");

    for (token, expected) in [
        (&collaboration, StatusCode::OK),
        (&realtime, StatusCode::OK),
        (&files, StatusCode::OK),
        (&social, StatusCode::OK),
        (&notifications, StatusCode::OK),
    ] {
        let (status, context) = call(
            &app,
            "POST",
            "/internal/v1/auth/sessions/verify",
            Some(token),
            &[],
            Some(json!({"access_token": access_a})),
        )
        .await;
        assert_eq!(status, expected);
        assert_eq!(context["user_id"], user_a_text);
        assert_eq!(context["session_id"], session_a.to_string());
    }
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&access_a),
        &[],
        Some(json!({"access_token": access_a})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        None,
        &[
            ("x-user-id", &user_a_text),
            ("x-syncwave-service", "realtime"),
        ],
        Some(json!({"access_token": access_a})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, realtime_batch) = call(
        &app,
        "POST",
        "/internal/v1/users/batch",
        Some(&realtime),
        &[],
        Some(json!({"user_ids": [user_a, user_b]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(realtime_batch["users"].as_array().unwrap().len(), 2);
    let (status, batch) = call(
        &app,
        "POST",
        "/internal/v1/users/batch",
        Some(&collaboration),
        &[],
        Some(json!({"user_ids": [user_a, user_b, user_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let users = batch["users"].as_array().unwrap();
    assert_eq!(users.len(), 2);
    assert_eq!(users[0]["id"], user_a_text);
    assert_eq!(users[1]["id"], user_b_text);
    assert!(users.iter().all(|user| user.get("password_hash").is_none()));
    for user in users {
        assert_user_info_shape(user);
    }
    let too_many: Vec<SnowflakeId> = (0..101).map(|_| user_a).collect();
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/users/batch",
        Some(&collaboration),
        &[],
        Some(json!({"user_ids": too_many})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/users/batch",
        Some(&collaboration),
        &[],
        Some(json!({"user_ids": ["00000000-0000-0000-0000-000000001001"]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let pool = db().await;
    oracle_cleanup(&pool, user_a).await;
    oracle_cleanup(&pool, user_b).await;
    deps.close().await;
}

async fn call_status_batch(
    app: &Router,
    token: Option<&str>,
    sessions: Vec<Value>,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/internal/v1/auth/sessions/status-batch",
        token,
        &[],
        Some(json!({"sessions": sessions})),
    )
    .await
}

#[tokio::test]
async fn notifications_session_status_batch_and_revocation_are_real() {
    let password = "notifications session batch password";
    let admin_username = unique("nba");
    let target_username = unique("nbt");
    let (provision_app, provision_deps) = test_app(34).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, target_registered) = register(&provision_app, &target_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let target_id = snowflake_from_value(&target_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(35, BTreeSet::from([admin_id])).await;
    let notifications = env("SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN");
    let verify_uri = "/internal/v1/auth/sessions/verify";
    let batch_uri = "/internal/v1/auth/sessions/status-batch";

    let mut accesses = Vec::new();
    let mut contexts = Vec::new();
    for (name, platform) in [
        ("Notifications android", "android"),
        ("Notifications ios", "ios"),
        ("Notifications web", "web"),
    ] {
        let (status, login) =
            login_with_device(&app, &target_username, password, name, platform).await;
        assert_eq!(status, StatusCode::OK);
        let access = access_token(&login);
        let (status, context) = call(
            &app,
            "POST",
            verify_uri,
            Some(&notifications),
            &[],
            Some(json!({"access_token": access})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(context["user_id"], target_id.to_string());
        assert_eq!(context["platform"], platform);
        accesses.push(access);
        contexts.push(context);
    }
    let target_access = accesses[0].clone();
    let batch_item = |context: &Value| {
        json!({
            "user_id": context["user_id"].clone(),
            "device_id": context["device_id"].clone(),
            "session_id": context["session_id"].clone(),
            "platform": context["platform"].clone(),
        })
    };
    let items: Vec<Value> = contexts.iter().map(batch_item).collect();

    let (status, batch) = call_status_batch(&app, Some(&notifications), items.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let returned = batch["sessions"].as_array().expect("batch sessions");
    assert_eq!(returned.len(), 3);
    for (index, context) in contexts.iter().enumerate() {
        assert_eq!(returned[index]["session_id"], context["session_id"]);
        assert_eq!(returned[index]["active"], true);
        let keys: BTreeSet<&str> = returned[index]
            .as_object()
            .expect("session result object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, BTreeSet::from(["active", "session_id"]));
    }

    let unknown_id = test_generator(36).next().expect("unknown test id");
    let mut wrong_device = items[0].clone();
    wrong_device["device_id"] = json!(unknown_id);
    let mut wrong_platform = items[1].clone();
    wrong_platform["platform"] = json!("android");
    let mut wrong_user = items[2].clone();
    wrong_user["user_id"] = json!(admin_id);
    let mut unknown_session = items[0].clone();
    unknown_session["session_id"] = json!(unknown_id);
    let (status, batch) = call_status_batch(
        &app,
        Some(&notifications),
        vec![wrong_device, wrong_platform, wrong_user, unknown_session],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for item in batch["sessions"].as_array().expect("mismatch results") {
        assert_eq!(item["active"], false);
    }

    for body in [
        json!({"sessions": []}),
        json!({"sessions": [items[0], items[0]]}),
        json!({"sessions": [items[0], items[0], items[0]]}),
        json!({"sessions": [{"user_id": target_id}]}),
        json!({"sessions": [{"user_id": target_id, "device_id": contexts[0]["device_id"], "session_id": contexts[0]["session_id"], "platform": ""}]}),
        json!({"sessions": [{"user_id": target_id, "device_id": contexts[0]["device_id"], "session_id": contexts[0]["session_id"], "platform": "ios", "extra": true}]}),
        json!({"sessions": [], "extra": true}),
    ] {
        let (status, response) = call(
            &app,
            "POST",
            batch_uri,
            Some(&notifications),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(response["error"]["code"], "invalid_request");
    }
    let mut maximum = Vec::with_capacity(1000);
    let generator = test_generator(38);
    for _ in 0..1000 {
        maximum.push(json!({
            "user_id": generator.next().expect("maximum user id"),
            "device_id": generator.next().expect("maximum device id"),
            "session_id": generator.next().expect("maximum session id"),
            "platform": "android",
        }));
    }
    let (status, response) = call_status_batch(&app, Some(&notifications), maximum).await;
    assert_eq!(status, StatusCode::OK);
    let maximum_results = response["sessions"].as_array().expect("maximum batch");
    assert_eq!(maximum_results.len(), 1000);
    assert!(maximum_results.iter().all(|item| item["active"] == false));

    let mut too_many = Vec::with_capacity(1001);
    let generator = test_generator(39);
    for _ in 0..1001 {
        too_many.push(json!({
            "user_id": generator.next().expect("bulk user id"),
            "device_id": generator.next().expect("bulk device id"),
            "session_id": generator.next().expect("bulk session id"),
            "platform": "android",
        }));
    }
    let (status, response) = call_status_batch(&app, Some(&notifications), too_many).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_request");

    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let files = env("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN");
    let social = env("SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN");
    assert_ne!(notifications, collaboration);
    for (label, token) in [
        ("collaboration", &collaboration),
        ("realtime", &realtime),
        ("files", &files),
        ("social", &social),
    ] {
        let (status, response) = call_status_batch(&app, Some(token), items.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{label}");
        assert_eq!(response["error"]["code"], "service_not_allowed", "{label}");
    }
    for (label, token) in [("access", Some(target_access.as_str())), ("missing", None)] {
        let (status, response) = call_status_batch(&app, token, items.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{label}");
        assert_eq!(response["error"]["code"], "unauthorized", "{label}");
    }
    let (status, response) = call(
        &app,
        "POST",
        "/internal/v1/users/batch",
        Some(&notifications),
        &[],
        Some(json!({"user_ids": [target_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"]["code"], "service_not_allowed");
    let (status, response) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&notifications),
        &[],
        Some(json!({"session_id": contexts[0]["session_id"]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"]["code"], "service_not_allowed");

    // Normal logout revokes only the current device session.
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&target_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, batch) = call_status_batch(&app, Some(&notifications), items.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let active: Vec<bool> = batch["sessions"]
        .as_array()
        .expect("post-logout batch")
        .iter()
        .map(|item| item["active"].as_bool().expect("active bool"))
        .collect();
    assert_eq!(active, vec![false, true, true]);

    // Real platform force logout revokes the ios session; the web session
    // remains active until its own expiry.
    let (status, admin_login) = login_with_device(
        &app,
        &admin_username,
        password,
        "Notifications admin",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": target_id, "platform": "ios"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, batch) = call_status_batch(&app, Some(&notifications), items.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let active: Vec<bool> = batch["sessions"]
        .as_array()
        .expect("post-force-logout batch")
        .iter()
        .map(|item| item["active"].as_bool().expect("active bool"))
        .collect();
    assert_eq!(active, vec![false, false, true]);

    let pool = db().await;
    sqlx::query(
        "UPDATE sessions \
         SET created_at = now() - interval '3 seconds', \
             access_expires_at = now() - interval '2 seconds', \
             refresh_expires_at = now() - interval '1 second' \
         WHERE id = $1",
    )
    .bind(snowflake_from_value(&contexts[2]["session_id"]))
    .execute(&pool)
    .await
    .expect("expire web test session");
    let (status, batch) = call_status_batch(&app, Some(&notifications), items).await;
    assert_eq!(status, StatusCode::OK);
    for item in batch["sessions"].as_array().expect("expired batch") {
        assert_eq!(item["active"], false);
    }

    oracle_cleanup(&pool, admin_id).await;
    oracle_cleanup(&pool, target_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn rtc_status_batch_checks_real_sessions_for_collaboration_only() {
    let (app, deps) = test_app(89).await;
    let username = unique("rtc");
    let password = "rtc session authority password";
    let (status, registered) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&registered["user"]["id"]);
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let mut sessions = Vec::new();
    let mut accesses = Vec::new();

    for (device, platform) in [("RTC Windows desktop", "win32"), ("RTC browser", "web")] {
        let (status, login) = login_with_device(&app, &username, password, device, platform).await;
        assert_eq!(status, StatusCode::OK);
        let access = access_token(&login);
        let (status, context) = call(
            &app,
            "POST",
            "/internal/v1/auth/sessions/verify",
            Some(&collaboration),
            &[],
            Some(json!({"access_token": access})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(context["user_id"], user_id.to_string());
        assert_eq!(context["platform"], platform);
        sessions.push(json!({
            "user_id": context["user_id"].clone(),
            "device_id": context["device_id"].clone(),
            "session_id": context["session_id"].clone(),
            "platform": context["platform"].clone(),
        }));
        accesses.push(access);
    }

    let endpoint = "/internal/v1/auth/sessions/rtc-status-batch";
    let batch = json!({"sessions": sessions.clone()});
    let expected = |a: bool, b: bool| {
        json!({"sessions": [
            {"session_id": sessions[0]["session_id"].clone(), "active": a},
            {"session_id": sessions[1]["session_id"].clone(), "active": b},
        ]})
    };
    let (status, response) = call(
        &app,
        "POST",
        endpoint,
        Some(&collaboration),
        &[],
        Some(batch.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response, expected(true, true));

    for key in [
        "SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN",
        "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN",
        "SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN",
        "SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN",
    ] {
        let token = env(key);
        let (status, _) = call(
            &app,
            "POST",
            endpoint,
            Some(&token),
            &[],
            Some(batch.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{key}");
    }
    for token in [None, Some(accesses[0].as_str())] {
        let (status, _) = call(&app, "POST", endpoint, token, &[], Some(batch.clone())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    let mut mismatched = sessions[0].clone();
    mismatched["device_id"] = sessions[1]["device_id"].clone();
    let (status, response) = call(
        &app,
        "POST",
        endpoint,
        Some(&collaboration),
        &[],
        Some(json!({"sessions": [mismatched, sessions[1].clone()]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response, expected(false, true));

    let ids = test_generator(90);
    let limit_cases: Vec<_> = (0..101)
        .map(|_| {
            json!({
                "user_id": user_id,
                "device_id": sessions[0]["device_id"].clone(),
                "session_id": ids.next().expect("fixture session id"),
                "platform": "win32",
            })
        })
        .collect();
    let (status, response) = call(
        &app,
        "POST",
        endpoint,
        Some(&collaboration),
        &[],
        Some(json!({"sessions": &limit_cases[..100]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let missing = response["sessions"]
        .as_array()
        .expect("missing session results");
    assert_eq!(missing.len(), 100);
    for (item, result) in limit_cases.iter().zip(missing) {
        assert_eq!(
            result,
            &json!({"session_id": item["session_id"].clone(), "active": false})
        );
    }
    for body in [
        json!({"sessions": []}),
        json!({"sessions": [sessions[0].clone(), sessions[0].clone()]}),
        json!({"sessions": limit_cases}),
    ] {
        let (status, _) = call(
            &app,
            "POST",
            endpoint,
            Some(&collaboration),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&accesses[0]),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, response) = call(
        &app,
        "POST",
        endpoint,
        Some(&collaboration),
        &[],
        Some(batch.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response, expected(false, true));

    let pool = db().await;
    let browser_device_id = snowflake_from_value(&sessions[1]["device_id"]);
    sqlx::query("UPDATE devices SET user_id = $1 WHERE id = $2")
        .bind(ids.next().expect("unrelated device owner id"))
        .bind(browser_device_id)
        .execute(&pool)
        .await
        .expect("seed inconsistent RTC device binding in fixture");
    let (status, response) = call(
        &app,
        "POST",
        endpoint,
        Some(&collaboration),
        &[],
        Some(batch.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response, expected(false, false));
    sqlx::query("UPDATE devices SET user_id = $1 WHERE id = $2")
        .bind(user_id)
        .bind(browser_device_id)
        .execute(&pool)
        .await
        .expect("restore RTC browser device binding");

    sqlx::query(
        "UPDATE sessions \
         SET created_at = now() - interval '3 seconds', \
             access_expires_at = now() - interval '2 seconds', \
             refresh_expires_at = now() - interval '1 second' \
         WHERE id = $1",
    )
    .bind(snowflake_from_value(&sessions[1]["session_id"]))
    .execute(&pool)
    .await
    .expect("expire RTC browser session in fixture");
    let (status, response) = call(
        &app,
        "POST",
        endpoint,
        Some(&collaboration),
        &[],
        Some(batch),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response, expected(false, false));

    oracle_cleanup(&pool, user_id).await;
    pool.close().await;
    deps.close().await;

    let (status, response) = call(
        &app,
        "POST",
        endpoint,
        Some(&collaboration),
        &[],
        Some(json!({"sessions": [sessions[0].clone()]})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response["error"]["code"], "dependency_unavailable");
}

#[tokio::test]
async fn routing_validation_and_limits_use_safe_error_envelopes() {
    let (app, deps) = test_app(5).await;

    let (status, body) = call(&app, "GET", "/v1/does-not-exist", None, &[], None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
    assert_correlation_id(body["error"]["request_id"].as_str().unwrap());

    let (status, body) = call(&app, "GET", "/v1/auth/login", None, &[], None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["error"]["code"], "method_not_allowed");

    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/register",
        None,
        &[("x-user-id", "forged")],
        Some(json!({
            "username": unique("body"),
            "password": "x".repeat(60_000)
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/register",
        None,
        &[],
        Some(json!({
            "username": unique("body"),
            "password": "x".repeat(70_000)
        })),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["code"], "payload_too_large");

    let (status, body) = call_raw(
        &app,
        "POST",
        "/v1/auth/register",
        Some("application/json"),
        None,
        "{not valid json",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_json");

    let (status, body) = call_raw(
        &app,
        "POST",
        "/v1/auth/register",
        Some("text/plain"),
        None,
        "{}",
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["error"]["code"], "unsupported_media_type");

    let (status, body) = call(
        &app,
        "GET",
        "/v1/users/me",
        None,
        &[("x-user-id", "forged")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some("not-a-service-token"),
        &[("x-syncwave-service", "realtime")],
        Some(json!({"access_token": "swa2.invalid"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    deps.close().await;
}

#[tokio::test]
async fn internal_session_status_requires_realtime_caller_and_reflects_revocation() {
    let (app, deps) = test_app(6).await;
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let username = unique("sts");
    let password = "correct horse battery";
    let (status, _) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, login_body) = login(&app, &username, password).await;
    assert_eq!(status, StatusCode::OK);
    let access = access_token(&login_body);
    let session_id = token_session_id(&access);
    let user_id = snowflake_from_value(&login_body["user"]["id"]);

    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&realtime),
        &[],
        Some(json!({"session_id": session_id})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], true);
    assert!(body.get("access_token").is_none());
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&collaboration),
        &[],
        Some(json!({"session_id": session_id})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "service_not_allowed");
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&access),
        &[],
        Some(json!({"session_id": session_id})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&realtime),
        &[],
        Some(json!({"session_id": "00000000-0000-0000-0000-000000001001"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let (status, _) = call(&app, "POST", "/v1/auth/logout", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&realtime),
        &[],
        Some(json!({"session_id": session_id})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], false);

    // Refresh expiry is also terminal for an established WS session; access
    // token expiry is intentionally not checked by this status route.
    let (status, login_body) = login(&app, &username, password).await;
    assert_eq!(status, StatusCode::OK);
    let access = access_token(&login_body);
    let session_id = token_session_id(&access);
    let pool = db().await;
    sqlx::query(
        "UPDATE sessions SET created_at = now() - interval '2 hours', \
         access_expires_at = now() - interval '1 second', \
         refresh_expires_at = now() + interval '5 minutes' WHERE id = $1",
    )
    .bind(session_id)
    .execute(&pool)
    .await
    .unwrap();
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&realtime),
        &[],
        Some(json!({"session_id": session_id})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], true);
    sqlx::query(
        "UPDATE sessions SET access_expires_at = now() - interval '2 seconds', \
         refresh_expires_at = now() - interval '1 second' WHERE id = $1",
    )
    .bind(session_id)
    .execute(&pool)
    .await
    .unwrap();
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&realtime),
        &[],
        Some(json!({"session_id": session_id})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active"], false);
    oracle_cleanup(&pool, user_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn files_caller_is_limited_to_session_verify_without_widening_other_callers() {
    let (app, deps) = test_app(8).await;
    let username = unique("fil");
    let password = "files caller password";
    let (status, _) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, login_body) = login(&app, &username, password).await;
    assert_eq!(status, StatusCode::OK);
    let access = access_token(&login_body);
    let user_id: SnowflakeId = login_body["user"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .expect("decimal snowflake user id");
    let user_id_text = user_id.to_string();
    let session_id = token_session_id(&access);
    let files = env("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN");
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    assert_ne!(files, realtime);
    assert_ne!(files, collaboration);

    // The Files caller may verify a live user session.
    let (status, context) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&files),
        &[],
        Some(json!({"access_token": access})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(context["user_id"], user_id_text);
    assert_eq!(context["session_id"], session_id.to_string());
    assert!(context.get("access_token").is_none());
    assert!(context.get("refresh_token").is_none());
    assert!(context.get("password_hash").is_none());
    assert!(!context.to_string().contains(&files));

    // An authorized caller still gets a generic unauthorized for invalid user tokens.
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&files),
        &[],
        Some(json!({"access_token": "swa2.invalid"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    // Files is resolved as a caller but is denied every non-allowlisted internal route.
    for (uri, body) in [
        (
            "/internal/v1/auth/ws-tickets/verify",
            json!({"ticket": format!("wst2.{}", "a".repeat(64))}),
        ),
        ("/internal/v1/users/batch", json!({"user_ids": [user_id]})),
        (
            "/internal/v1/auth/sessions/status",
            json!({"session_id": session_id.to_string()}),
        ),
        (
            "/internal/v1/auth/sessions/status-batch",
            json!({"sessions": []}),
        ),
    ] {
        let (status, body) = call(&app, "POST", uri, Some(&files), &[], Some(body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(body["error"]["code"], "service_not_allowed", "{uri}");
    }

    // The Files service token is not a user token on external user endpoints.
    for (method, uri, body) in [
        ("GET", "/v1/users/me", None),
        ("POST", "/v1/auth/ws-ticket", None),
        ("POST", "/v1/auth/logout", None),
        (
            "PATCH",
            "/v1/users/me",
            Some(json!({"display_name": "forged"})),
        ),
    ] {
        let (status, body) = call(&app, method, uri, Some(&files), &[], body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        assert_eq!(body["error"]["code"], "unauthorized", "{method} {uri}");
    }

    // A near-match of the Files token is not resolved as any caller.
    let mut tampered = files.clone().into_bytes();
    let last = tampered.last_mut().unwrap();
    *last = if *last == b'a' { b'b' } else { b'a' };
    let tampered = String::from_utf8(tampered).unwrap();
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&tampered),
        &[],
        Some(json!({"access_token": access})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    // Existing caller allowlists are not widened by the new Files caller.
    for token in [&collaboration, &realtime] {
        let (status, context) = call(
            &app,
            "POST",
            "/internal/v1/auth/sessions/verify",
            Some(token),
            &[],
            Some(json!({"access_token": access})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(context["user_id"], user_id_text);
    }
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/users/batch",
        Some(&realtime),
        &[],
        Some(json!({"user_ids": [user_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["users"][0]["id"], user_id_text);
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&collaboration),
        &[],
        Some(json!({"session_id": session_id.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "service_not_allowed");
    let (status, batch) = call(
        &app,
        "POST",
        "/internal/v1/users/batch",
        Some(&collaboration),
        &[],
        Some(json!({"user_ids": [user_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(batch["users"][0]["id"], user_id_text);

    // Session revocation still takes effect for the Files caller.
    let (status, _) = call(&app, "POST", "/v1/auth/logout", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&files),
        &[],
        Some(json!({"access_token": access})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let pool = db().await;
    oracle_cleanup(&pool, user_id).await;
    deps.close().await;
}

#[tokio::test]
async fn legacy_v1_tokens_and_tickets_are_rejected() {
    let (app, deps) = test_app(7).await;
    let session = test_generator(107)
        .next()
        .expect("explicit test session id");
    let secret = format!("{}{}", random_correlation_id(), random_correlation_id());
    assert_eq!(secret.len(), 64);
    let uuid = "00000000-0000-0000-0000-000000001001";
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");

    for token in [
        format!("swa1.{uuid}.{secret}"),
        format!("swa1.{session}.{secret}"),
        format!("swa2.{uuid}.{secret}"),
    ] {
        let (status, _) = call(&app, "GET", "/v1/users/me", Some(&token), &[], None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{token}");
    }

    for token in [
        format!("swr1.{uuid}.{secret}"),
        format!("swr1.{session}.{secret}"),
        format!("swr2.{uuid}.{secret}"),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            "/v1/auth/refresh",
            None,
            &[],
            Some(json!({"refresh_token": token})),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{token}");
        assert_eq!(body["error"]["code"], "invalid_refresh_token");
    }

    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&collaboration),
        &[],
        Some(json!({"access_token": format!("swa1.{session}.{secret}")})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let old_ticket = format!("wst1.{secret}");
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        Some(&realtime),
        &[],
        Some(json!({"ticket": old_ticket})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    deps.close().await;
}

#[tokio::test]
async fn multi_device_sessions_controlled_logout_and_idempotence_are_real() {
    let (app, deps) = test_app(3).await;
    let pool = db().await;
    let username = unique("ses");
    let other_username = unique("oth");
    let password = "session password 123";

    let (status, registered) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id: SnowflakeId = registered["user"]["id"]
        .as_str()
        .expect("user id")
        .parse()
        .expect("decimal user id");
    let (status, other_registered) = register(&app, &other_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let other_user_id: SnowflakeId = other_registered["user"]["id"]
        .as_str()
        .expect("other user id")
        .parse()
        .expect("decimal other user id");

    let (status, other_login) =
        login_with_device(&app, &other_username, password, "Other device", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let other_access = access_token(&other_login);
    let other_session = token_session_id(&other_access);

    let (status, login_a) = login_with_device(&app, &username, password, "Device A", "win32").await;
    assert_eq!(status, StatusCode::OK);
    let access_a = access_token(&login_a);
    let refresh_a = refresh_token(&login_a);
    let session_a = token_session_id(&access_a);

    let (status, login_b) = login_with_device(&app, &username, password, "Device B", "").await;
    assert_eq!(status, StatusCode::OK);
    let access_b = access_token(&login_b);
    let refresh_b = refresh_token(&login_b);
    let session_b = token_session_id(&access_b);
    assert_ne!(session_a, session_b);

    let (status, _) = call(&app, "GET", "/v1/auth/sessions", None, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, list) = call(&app, "GET", "/v1/auth/sessions", Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["current_session_id"], session_a.to_string());
    let sessions = list["sessions"].as_array().expect("sessions array");
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["session_id"], session_b.to_string());
    assert_eq!(sessions[0]["device_name"], "Device B");
    assert_eq!(sessions[0]["platform"], "unknown");
    assert_eq!(sessions[0]["is_current"], false);
    assert_eq!(sessions[1]["session_id"], session_a.to_string());
    assert_eq!(sessions[1]["device_name"], "Device A");
    assert_eq!(sessions[1]["platform"], "win32");
    assert_eq!(sessions[1]["is_current"], true);
    assert_eq!(
        session_by_id(&list, session_a)["session_id"],
        session_a.to_string()
    );
    let session_a_view = session_by_id(&list, session_a);
    for field in [
        "device_id",
        "created_at",
        "last_seen_at",
        "access_expires_at",
        "refresh_expires_at",
    ] {
        assert!(session_a_view.get(field).is_some(), "{field}");
    }
    for forbidden in [
        "access_token",
        "refresh_token",
        "access_token_hash",
        "refresh_token_hash",
        "revoked_at",
        "revoked_reason",
    ] {
        assert!(session_a_view.get(forbidden).is_none(), "{forbidden}");
    }
    let rendered = list.to_string();
    for secret in [&access_a, &access_b, &refresh_a, &refresh_b] {
        assert!(!rendered.contains(secret.as_str()));
    }

    let (status, first_page) = call(
        &app,
        "GET",
        "/v1/auth/sessions?limit=1",
        Some(&access_a),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first_page["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(
        first_page["sessions"][0]["session_id"],
        session_b.to_string()
    );
    assert_eq!(first_page["current_session_id"], session_a.to_string());
    let raw_cursor = first_page["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_string();
    let cursor = raw_cursor.replace(':', "%3A");
    let second_uri = format!("/v1/auth/sessions?limit=1&cursor={cursor}");
    let (status, second_page) = call(&app, "GET", &second_uri, Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let second_sessions = second_page["sessions"].as_array().unwrap();
    assert_eq!(second_sessions.len(), 1);
    assert_eq!(second_sessions[0]["session_id"], session_a.to_string());
    assert_eq!(second_sessions[0]["is_current"], true);
    assert!(second_page["next_cursor"].is_null());

    let mut tampered = raw_cursor.clone();
    let last = tampered.pop().expect("cursor character");
    tampered.push(if last == 'a' { 'b' } else { 'a' });
    let tampered_uri = format!(
        "/v1/auth/sessions?limit=1&cursor={}",
        tampered.replace(':', "%3A")
    );
    let (status, body) = call(&app, "GET", &tampered_uri, Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let cross_user_uri = format!("/v1/auth/sessions?limit=1&cursor={cursor}");
    let (status, body) = call(&app, "GET", &cross_user_uri, Some(&other_access), &[], None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    for bad_query in [
        "/v1/auth/sessions?cursor=bad",
        "/v1/auth/sessions?limit=0",
        "/v1/auth/sessions?limit=101",
        "/v1/auth/sessions?limit=abc",
        "/v1/auth/sessions?foo=1",
    ] {
        let (status, body) = call(&app, "GET", bad_query, Some(&access_a), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad_query}");
        assert_eq!(body["error"]["code"], "invalid_request", "{bad_query}");
    }

    let logout_body = json!({"session_id": session_a}).to_string();
    let (status, body) = call_raw(
        &app,
        "POST",
        "/v1/auth/logout",
        Some("text/plain"),
        Some(&access_a),
        &logout_body,
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["error"]["code"], "unsupported_media_type");
    let (status, body) = call_raw(
        &app,
        "POST",
        "/v1/auth/logout",
        Some("application/json"),
        Some(&access_a),
        "{",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_json");
    let duplicate = format!("{{\"session_id\":\"{session_a}\",\"session_id\":\"{session_a}\"}}");
    let (status, body) = call_raw(
        &app,
        "POST",
        "/v1/auth/logout",
        Some("application/json"),
        Some(&access_a),
        &duplicate,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let (status, ticket_response) = call(
        &app,
        "POST",
        "/v1/auth/ws-ticket",
        Some(&access_b),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ticket_b = ticket_response["ticket"]
        .as_str()
        .expect("ticket")
        .to_string();

    let (status, context_a) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&collaboration),
        &[],
        Some(json!({"access_token": access_a})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(context_a["platform"], "win32");
    let (status, context_b) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&collaboration),
        &[],
        Some(json!({"access_token": access_b})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(context_b["platform"], "unknown");

    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&access_a),
        &[],
        Some(json!({"session_id": session_b})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&access_b), &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/refresh",
        None,
        &[],
        Some(json!({"refresh_token": refresh_b})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        Some(&realtime),
        &[],
        Some(json!({"ticket": ticket_b})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let target_revoked_at: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT revoked_at FROM sessions WHERE id = $1")
            .bind(session_b)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(target_revoked_at.is_some());
    let source_revoked_at: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT revoked_at FROM sessions WHERE id = $1")
            .bind(session_a)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(source_revoked_at.is_none());
    let target_reason: Option<String> =
        sqlx::query_scalar("SELECT revoked_reason FROM sessions WHERE id = $1")
            .bind(session_b)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(target_reason.as_deref(), Some("logout"));
    let (_, after_b) = call(&app, "GET", "/v1/auth/sessions", Some(&access_a), &[], None).await;
    let after_b_sessions = after_b["sessions"].as_array().unwrap();
    assert_eq!(after_b_sessions.len(), 1);
    assert_eq!(after_b_sessions[0]["session_id"], session_a.to_string());

    let (status, _) = call(&app, "POST", "/v1/auth/logout", Some(&access_b), &[], None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&access_b),
        &[],
        Some(json!({"session_id": session_a})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&access_a),
        &[],
        Some(json!({"session_id": session_b})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&access_a),
        &[],
        Some(json!({"session_id": other_session})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "session_not_found");
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&other_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let missing_session = test_generator(300).next().expect("missing session id");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&access_a),
        &[],
        Some(json!({"session_id": missing_session})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "session_not_found");

    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&access_a),
        &[],
        Some(json!({"session_id": session_a, "user_id": user_id.to_string()})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = call(&app, "POST", "/v1/auth/logout", Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, "POST", "/v1/auth/logout", Some(&access_a), &[], None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/logout",
        Some(&access_a),
        &[],
        Some(json!({"session_id": session_a})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active, 0);
    let reasons: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT revoked_reason::text FROM sessions \
         WHERE user_id = $1 AND revoked_at IS NOT NULL ORDER BY id",
    )
    .bind(user_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(reasons
        .iter()
        .all(|reason| reason.as_deref() == Some("logout")));
    oracle_cleanup(&pool, user_id).await;
    oracle_cleanup(&pool, other_user_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn admin_force_logout_platforms_permissions_and_ticket_effects_are_real() {
    let password = "admin force password 123";
    let admin_username = unique("adm");
    let target_username = unique("tgt");
    let (provision_app, provision_deps) = test_app(4).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id: SnowflakeId = admin_registered["user"]["id"]
        .as_str()
        .expect("admin id")
        .parse()
        .expect("decimal admin id");
    let (status, target_registered) = register(&provision_app, &target_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let target_id: SnowflakeId = target_registered["user"]["id"]
        .as_str()
        .expect("target id")
        .parse()
        .expect("decimal target id");
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(5, BTreeSet::from([admin_id])).await;
    let (status, admin_login) =
        login_with_device(&app, &admin_username, password, "Admin device", "test").await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);

    let (status, t1_login) =
        login_with_device(&app, &target_username, password, "Target one", "win32").await;
    assert_eq!(status, StatusCode::OK);
    let t1_access = access_token(&t1_login);
    let t1_refresh = refresh_token(&t1_login);
    let t1_session = token_session_id(&t1_access);

    let (status, t2_login) =
        login_with_device(&app, &target_username, password, "Target two", "").await;
    assert_eq!(status, StatusCode::OK);
    let t2_access = access_token(&t2_login);
    let t2_session = token_session_id(&t2_access);

    let (status, t3_login) =
        login_with_device(&app, &target_username, password, "Target three", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let t3_access = access_token(&t3_login);
    let t3_session = token_session_id(&t3_access);

    let (status, list) = call(
        &app,
        "GET",
        "/v1/auth/sessions",
        Some(&t3_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(session_by_id(&list, t1_session)["platform"], "win32");
    assert_eq!(session_by_id(&list, t2_session)["platform"], "unknown");
    assert_eq!(session_by_id(&list, t3_session)["is_current"], true);

    let (status, ticket_response) = call(
        &app,
        "POST",
        "/v1/auth/ws-ticket",
        Some(&t1_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let t1_ticket = ticket_response["ticket"]
        .as_str()
        .expect("ticket")
        .to_string();
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");

    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&t3_access),
        &[],
        Some(json!({"user_id": target_id})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        None,
        &[],
        Some(json!({"user_id": target_id})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": target_id, "platform": "x".repeat(33)})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let missing_user = test_generator(401).next().expect("missing user id");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": missing_user})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&t3_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": target_id, "platform": "win32"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&t1_access), &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/refresh",
        None,
        &[],
        Some(json!({"refresh_token": t1_refresh})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/verify",
        Some(&collaboration),
        &[],
        Some(json!({"access_token": t1_access})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, status_body) = call(
        &app,
        "POST",
        "/internal/v1/auth/sessions/status",
        Some(&realtime),
        &[],
        Some(json!({"session_id": t1_session})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(status_body["active"], false);
    let (status, _) = call(
        &app,
        "POST",
        "/internal/v1/auth/ws-tickets/verify",
        Some(&realtime),
        &[],
        Some(json!({"ticket": t1_ticket})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for access in [&t2_access, &t3_access] {
        let (status, _) = call(&app, "GET", "/v1/users/me", Some(access), &[], None).await;
        assert_eq!(status, StatusCode::OK);
    }

    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": target_id, "platform": "win32"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&t3_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": target_id, "platform": "macos"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&t3_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": target_id, "platform": "unknown"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&t2_access), &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&t3_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": target_id})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&t3_access), &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/auth/force-logout",
        Some(&admin_access),
        &[],
        Some(json!({"user_id": target_id})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", "/v1/users/me", Some(&admin_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);

    let pool = db().await;
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(target_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active, 0);
    let bad_reasons: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions \
         WHERE user_id = $1 AND revoked_reason IS DISTINCT FROM 'force_logout'",
    )
    .bind(target_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bad_reasons, 0);
    let admin_active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(admin_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(admin_active, 1);
    oracle_cleanup(&pool, target_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn client_config_page_key_filter_cursor_and_permissions_are_real() {
    let password = "client page password 123";
    let admin_username = unique("adm");
    let user_username = unique("ccp");
    let other_username = unique("ccq");
    let (provision_app, provision_deps) = test_app(21).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, user_registered) = register(&provision_app, &user_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&user_registered["user"]["id"]);
    let (status, other_registered) = register(&provision_app, &other_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let other_id = snowflake_from_value(&other_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(22, BTreeSet::from([admin_id])).await;
    let (status, admin_login) =
        login_with_device(&app, &admin_username, password, "Page admin", "test").await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, user_login) =
        login_with_device(&app, &user_username, password, "Page user", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let user_access = access_token(&user_login);
    let (status, other_login) =
        login_with_device(&app, &other_username, password, "Page other", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let other_access = access_token(&other_login);
    let pool = db().await;
    sqlx::query(
        "INSERT INTO user_client_configs (user_id, config_key, config_value) \
         SELECT $1, 'cfg' || lpad(gs::text, 3, '0'), 'value' || gs::text \
         FROM generate_series(0, 124) AS gs",
    )
    .bind(user_id)
    .execute(&pool)
    .await
    .expect("insert client config page fixtures");
    let page_uri = format!("/v1/users/{user_id}/client-config/page");
    let other_page_uri = format!("/v1/users/{other_id}/client-config/page");
    let expected_keys: Vec<String> = (0..125).map(|index| format!("cfg{index:03}")).collect();

    let (status, first_page) = call(&app, "GET", &page_uri, Some(&admin_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first_page.as_object().unwrap().len(), 3);
    assert_eq!(first_page["total"], 125);
    assert_eq!(first_page["configs"].as_array().unwrap().len(), 50);
    for entry in first_page["configs"].as_array().unwrap() {
        assert_client_config_entry_shape(entry);
    }
    let first_cursor = first_page["next_cursor"]
        .as_str()
        .expect("first page cursor")
        .to_string();
    let mut page_keys = client_config_page_keys(&first_page);
    assert_eq!(page_keys, expected_keys[..50].to_vec());
    let mut cursor = Some(first_cursor.clone());
    let mut pages = 1;
    while let Some(next) = cursor {
        let (status, page) = call(
            &app,
            "GET",
            &format!("{page_uri}?cursor={}", query_encode(&next)),
            Some(&admin_access),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["total"], 125);
        for entry in page["configs"].as_array().unwrap() {
            assert_client_config_entry_shape(entry);
        }
        page_keys.extend(client_config_page_keys(&page));
        cursor = page["next_cursor"].as_str().map(str::to_string);
        pages += 1;
        assert!(pages < 10, "client config pagination did not terminate");
    }
    assert_eq!(pages, 3);
    assert_eq!(page_keys, expected_keys);

    let (status, hundred) = call(
        &app,
        "GET",
        &format!("{page_uri}?limit=100"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hundred["total"], 125);
    assert_eq!(
        client_config_page_keys(&hundred),
        expected_keys[..100].to_vec()
    );
    let hundred_cursor = hundred["next_cursor"]
        .as_str()
        .expect("hundred page cursor");
    let (status, hundred_second) = call(
        &app,
        "GET",
        &format!(
            "{page_uri}?limit=100&cursor={}",
            query_encode(hundred_cursor)
        ),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hundred_second["total"], 125);
    assert_eq!(
        client_config_page_keys(&hundred_second),
        expected_keys[100..].to_vec()
    );
    assert!(hundred_second["next_cursor"].is_null());

    let (status, filtered) = call(
        &app,
        "GET",
        &format!("{page_uri}?key=cfg007"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(filtered["total"], 1);
    assert_eq!(
        client_config_page_keys(&filtered),
        vec!["cfg007".to_string()]
    );
    assert_eq!(filtered["configs"][0]["value"], "value7");
    assert!(filtered["next_cursor"].is_null());
    let (status, missing_key) = call(
        &app,
        "GET",
        &format!("{page_uri}?key=doesnotexist"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(missing_key["total"], 0);
    assert_eq!(missing_key["configs"].as_array().unwrap().len(), 0);
    assert!(missing_key["next_cursor"].is_null());

    let mut tampered = first_cursor.clone();
    let last = tampered.pop().expect("cursor character");
    tampered.push(if last == 'a' { 'b' } else { 'a' });
    for (label, uri, token) in [
        (
            "tampered",
            format!("{page_uri}?cursor={}", query_encode(&tampered)),
            admin_access.as_str(),
        ),
        (
            "filter_mismatch",
            format!(
                "{page_uri}?key=cfg007&cursor={}",
                query_encode(&first_cursor)
            ),
            admin_access.as_str(),
        ),
        (
            "target_mismatch",
            format!("{other_page_uri}?cursor={}", query_encode(&first_cursor)),
            admin_access.as_str(),
        ),
        (
            "caller_mismatch",
            format!("{page_uri}?cursor={}", query_encode(&first_cursor)),
            user_access.as_str(),
        ),
    ] {
        let (status, body) = call(&app, "GET", &uri, Some(token), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(body["error"]["code"], "invalid_request", "{label}");
    }

    for (label, query) in [
        (
            "cursor_unknown",
            format!("cursor={}&extra=1", query_encode(&first_cursor)),
        ),
        ("key_empty", "key=".to_string()),
        (
            "key_long",
            format!("key={}", query_encode(&"k".repeat(129))),
        ),
        ("key_invalid", format!("key={}", query_encode("bad/key"))),
        ("limit_zero", "limit=0".to_string()),
        ("limit_101", "limit=101".to_string()),
        ("limit_abc", "limit=abc".to_string()),
        ("unknown", "unknown=1".to_string()),
        ("cursor_invalid", "cursor=not-a-cursor".to_string()),
    ] {
        let uri = format!("{page_uri}?{query}");
        let (status, body) = call(&app, "GET", &uri, Some(&admin_access), &[], None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(body["error"]["code"], "invalid_request", "{label}");
    }

    let (status, body) = call(
        &app,
        "GET",
        &format!("{page_uri}?key=cfg000&extra=1"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let (status, body) = call(&app, "GET", &page_uri, Some(&other_access), &[], None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "GET",
        &format!("{page_uri}?limit=0"),
        Some(&other_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, other_own_page) =
        call(&app, "GET", &other_page_uri, Some(&other_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other_own_page["total"], 0);
    assert!(other_own_page["next_cursor"].is_null());
    let (status, user_own_page) = call(&app, "GET", &page_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(user_own_page["total"], 125);
    let (status, admin_other_page) =
        call(&app, "GET", &other_page_uri, Some(&admin_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_other_page["total"], 0);
    assert!(admin_other_page["next_cursor"].is_null());
    let (status, body) = call(&app, "GET", &page_uri, None, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let missing_user = test_generator(153).next().expect("missing user id");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/users/{missing_user}/client-config/page"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");

    oracle_cleanup(&pool, user_id).await;
    oracle_cleanup(&pool, other_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn client_config_crud_isolation_and_validation_are_real() {
    let password = "client config password 123";
    let admin_username = unique("adm");
    let user_username = unique("ccr");
    let other_username = unique("ccb");
    let (provision_app, provision_deps) = test_app(19).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, user_registered) = register(&provision_app, &user_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&user_registered["user"]["id"]);
    let (status, other_registered) = register(&provision_app, &other_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let other_id = snowflake_from_value(&other_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(20, BTreeSet::from([admin_id])).await;
    let (status, admin_login) =
        login_with_device(&app, &admin_username, password, "Config admin", "test").await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, user_login) =
        login_with_device(&app, &user_username, password, "Config user", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let user_access = access_token(&user_login);
    let (status, other_login) =
        login_with_device(&app, &other_username, password, "Config other", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let other_access = access_token(&other_login);
    let pool = db().await;
    let config_uri = format!("/v1/users/{user_id}/client-config");
    let other_config_uri = format!("/v1/users/{other_id}/client-config");

    let (status, initial) = call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(initial, json!({"configs": {}}));
    let (status, _) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&user_access),
        &[],
        Some(json!({
            "configs": {
                "alpha": "one",
                "cfg:beta-1": "two",
                "empty": ""
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, stored) = call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored["configs"]["alpha"], "one");
    assert_eq!(stored["configs"]["cfg:beta-1"], "two");
    assert_eq!(stored["configs"]["empty"], "");
    let (status, _) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&user_access),
        &[],
        Some(json!({"configs": {"alpha": "two"}})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, updated) = call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["configs"]["alpha"], "two");
    assert_eq!(updated["configs"]["cfg:beta-1"], "two");

    let mut many = serde_json::Map::new();
    for index in 0..64 {
        many.insert(format!("batch{index:02}"), json!("x"));
    }
    let (status, _) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&user_access),
        &[],
        Some(json!({"configs": many})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let max_key = "k".repeat(128);
    let max_value = "v".repeat(4096);
    let mut max_config = serde_json::Map::new();
    max_config.insert(max_key.clone(), Value::String(max_value.clone()));
    let (status, _) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&user_access),
        &[],
        Some(json!({"configs": max_config})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, after_boundary) =
        call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        after_boundary["configs"][max_key.as_str()].as_str(),
        Some(max_value.as_str())
    );

    let (status, _) = call(
        &app,
        "DELETE",
        &config_uri,
        Some(&user_access),
        &[],
        Some(json!({"keys": ["alpha"]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "DELETE",
        &config_uri,
        Some(&user_access),
        &[],
        Some(json!({"keys": ["alpha", "missing-key"]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, after_delete) =
        call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(after_delete["configs"].get("alpha").is_none());
    assert_eq!(after_delete["configs"]["cfg:beta-1"], "two");

    let (status, _) = call(
        &app,
        "PUT",
        &other_config_uri,
        Some(&other_access),
        &[],
        Some(json!({"configs": {"b": "keep"}})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(
        &app,
        "GET",
        &other_config_uri,
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, other_stored) = call(
        &app,
        "GET",
        &other_config_uri,
        Some(&other_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other_stored["configs"]["b"], "keep");

    let (status, snapshot) = call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let count_snapshot: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_client_configs WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let mut long_key_config = serde_json::Map::new();
    long_key_config.insert("k".repeat(129), json!("x"));
    let long_key_body = json!({"configs": long_key_config});
    for (label, body) in [
        ("empty_map", json!({"configs": {}})),
        ("missing_configs", json!({})),
        (
            "unknown_outer",
            json!({"configs": {"new-key": "x"}, "extra": true}),
        ),
        ("null_configs", json!({"configs": null})),
        ("array_configs", json!({"configs": []})),
        ("empty_key", json!({"configs": {"": "x"}})),
        ("long_key", long_key_body),
        ("bad_key_slash", json!({"configs": {"bad/key": "x"}})),
        ("bad_key_space", json!({"configs": {"bad key": "x"}})),
        (
            "long_value",
            json!({"configs": {"long-value": "v".repeat(4097)}}),
        ),
        ("number_value", json!({"configs": {"number-value": 5}})),
        ("null_value", json!({"configs": {"null-value": null}})),
        (
            "mixed_partial",
            json!({
                "configs": {
                    "should_not_exist": "x",
                    "bad/key": "y"
                }
            }),
        ),
    ] {
        let (status, response) = call(
            &app,
            "PUT",
            &config_uri,
            Some(&user_access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    let mut over_limit = serde_json::Map::new();
    for index in 0..65 {
        over_limit.insert(format!("too-many-{index:02}"), json!("x"));
    }
    let (status, response) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&user_access),
        &[],
        Some(json!({"configs": over_limit})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_request");
    let (status, response) = call_raw(
        &app,
        "PUT",
        &config_uri,
        Some("application/json"),
        Some(&user_access),
        "{\"configs\":{\"dupconfig\":\"one\",\"dupconfig\":\"two\"}}",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_request");
    let (status, body) = call_raw(
        &app,
        "PUT",
        &config_uri,
        Some("text/plain"),
        Some(&user_access),
        "{\"configs\":{\"x\":\"y\"}}",
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["error"]["code"], "unsupported_media_type");
    let (status, body) = call_raw(
        &app,
        "PUT",
        &config_uri,
        Some("application/json"),
        Some(&user_access),
        "{",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_json");
    let (status, body) = call(
        &app,
        "GET",
        &format!("{config_uri}?unexpected=1"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    for (label, body) in [
        ("empty_keys", json!({"keys": []})),
        ("missing_keys", json!({})),
        (
            "overflow_keys",
            json!({"keys": (0..65).map(|i| format!("k{i}")).collect::<Vec<_>>()}),
        ),
        ("duplicate_keys", json!({"keys": ["dup", "dup"]})),
        ("bad_key", json!({"keys": ["bad/key"]})),
        ("non_string_key", json!({"keys": [5]})),
        ("null_keys", json!({"keys": null})),
        ("unknown_outer", json!({"keys": ["a"], "extra": true})),
        ("mixed_delete", json!({"keys": ["cfg:beta-1", "bad/key"]})),
    ] {
        let (status, response) = call(
            &app,
            "DELETE",
            &config_uri,
            Some(&user_access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    let (status, after_invalid) =
        call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after_invalid, snapshot);
    let count_after_invalid: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_client_configs WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count_after_invalid, count_snapshot);
    assert!(after_invalid["configs"].get("should_not_exist").is_none());
    assert!(after_invalid["configs"].get("dupconfig").is_none());

    let (status, body) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&other_access),
        &[],
        Some(json!({"configs": {"intrude": "x"}})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&other_access),
        &[],
        Some(json!({"configs": {}})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "DELETE",
        &config_uri,
        Some(&other_access),
        &[],
        Some(json!({"keys": ["cfg:beta-1"]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(&app, "GET", &config_uri, Some(&other_access), &[], None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PUT",
        &other_config_uri,
        Some(&user_access),
        &[],
        Some(json!({"configs": {"intrude": "x"}})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, after_denied) =
        call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after_denied, snapshot);
    let (status, other_stored) = call(
        &app,
        "GET",
        &other_config_uri,
        Some(&other_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other_stored["configs"]["b"], "keep");

    let (status, admin_view) = call(&app, "GET", &config_uri, Some(&admin_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_view, snapshot);
    let (status, _) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&admin_access),
        &[],
        Some(json!({"configs": {"admin-set": "yes"}})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "DELETE",
        &config_uri,
        Some(&admin_access),
        &[],
        Some(json!({"keys": ["admin-set"]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, user_view) = call(&app, "GET", &config_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(user_view, snapshot);

    let missing_user = test_generator(152).next().expect("missing user id");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/users/{missing_user}/client-config"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/users/{missing_user}/client-config"),
        Some(&admin_access),
        &[],
        Some(json!({"configs": {"a": "b"}})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/users/{missing_user}/client-config"),
        Some(&admin_access),
        &[],
        Some(json!({"keys": ["a"]})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(&app, "GET", &config_uri, None, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    oracle_cleanup(&pool, user_id).await;
    oracle_cleanup(&pool, other_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn user_commands_crud_listing_isolation_and_validation_are_real() {
    let password = "user commands password 123";
    let admin_username = unique("adm");
    let user_username = unique("ucm");
    let other_username = unique("ucb");
    let (provision_app, provision_deps) = test_app(17).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, user_registered) = register(&provision_app, &user_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&user_registered["user"]["id"]);
    let (status, other_registered) = register(&provision_app, &other_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let other_id = snowflake_from_value(&other_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(18, BTreeSet::from([admin_id])).await;
    let (status, admin_login) =
        login_with_device(&app, &admin_username, password, "Commands admin", "test").await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, user_login) =
        login_with_device(&app, &user_username, password, "Commands user", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let user_access = access_token(&user_login);
    let (status, other_login) =
        login_with_device(&app, &other_username, password, "Commands other", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let other_access = access_token(&other_login);
    let pool = db().await;
    let commands_uri = format!("/v1/users/{user_id}/commands");
    let other_commands_uri = format!("/v1/users/{other_id}/commands");

    let (status, c1) = call(
        &app,
        "POST",
        &commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": 7, "uuid": "zeta", "value": "v7z", "ex": "e7z"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_command_shape(&c1);
    assert_eq!(c1["type"], 7);
    assert_eq!(c1["uuid"], "zeta");
    assert_eq!(c1["value"], "v7z");
    assert_eq!(c1["ex"], "e7z");
    let c1_created_at = c1["created_at"].as_str().unwrap().to_string();
    let c1_updated_at = c1["updated_at"].as_str().unwrap().to_string();

    let (status, c2) = call(
        &app,
        "POST",
        &commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": 2, "uuid": "beta", "value": "v2b"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_command_shape(&c2);
    assert_eq!(c2["type"], 2);
    assert_eq!(c2["uuid"], "beta");
    assert_eq!(c2["value"], "v2b");
    assert_eq!(c2["ex"], "");

    let (status, c3) = call(
        &app,
        "POST",
        &commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": 7, "uuid": "alpha", "value": "v7a", "ex": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_command_shape(&c3);
    let c3_created_at = c3["created_at"].as_str().unwrap().to_string();

    let (status, c1_again) = call(
        &app,
        "POST",
        &commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": 7, "uuid": "zeta", "value": "v7z", "ex": "e7z"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_command_shape(&c1_again);
    assert_eq!(c1_again["created_at"], c1_created_at);
    assert_eq!(c1_again["updated_at"], c1_updated_at);
    let (status, _) = call(
        &app,
        "POST",
        &commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": 7, "uuid": "zeta", "value": "different"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = call(
        &app,
        "POST",
        &commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": 7, "uuid": "zeta", "value": "v7z", "ex": "different"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "user_command_conflict");

    let (status, list) = call(&app, "GET", &commands_uri, Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let commands = list["commands"].as_array().expect("commands array");
    assert_eq!(commands.len(), 3);
    let order: Vec<&str> = commands
        .iter()
        .map(|command| {
            assert_command_shape(command);
            command["uuid"].as_str().expect("command uuid")
        })
        .collect();
    assert_eq!(order, vec!["beta", "alpha", "zeta"]);
    assert_eq!(commands[0]["type"], 2);
    assert_eq!(commands[1]["type"], 7);
    assert_eq!(commands[2]["type"], 7);
    let (status, filtered) = call(
        &app,
        "GET",
        &format!("{commands_uri}?type=7"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let filtered_commands = filtered["commands"].as_array().unwrap();
    assert_eq!(filtered_commands.len(), 2);
    assert_eq!(filtered_commands[0]["uuid"], "alpha");
    assert_eq!(filtered_commands[1]["uuid"], "zeta");
    let (status, filtered_empty) = call(
        &app,
        "GET",
        &format!("{commands_uri}?type=99"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(filtered_empty["commands"].as_array().unwrap().len(), 0);

    let (status, updated) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/7/alpha"),
        Some(&user_access),
        &[],
        Some(json!({"value": "v7a2", "ex": "ex2"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_command_shape(&updated);
    assert_eq!(updated["value"], "v7a2");
    assert_eq!(updated["ex"], "ex2");
    assert_eq!(updated["created_at"], c3_created_at);
    let updated_at = updated["updated_at"].as_str().unwrap().to_string();
    let (status, updated_again) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/7/alpha"),
        Some(&user_access),
        &[],
        Some(json!({"value": "v7a2", "ex": "ex2"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated_again["updated_at"], updated_at);
    let (status, body) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/9/missing"),
        Some(&user_access),
        &[],
        Some(json!({"value": "v", "ex": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_command_not_found");

    let (status, body) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/7/alpha"),
        Some(&user_access),
        &[],
        Some(json!({"value": "changed"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/7/alpha"),
        Some(&user_access),
        &[],
        Some(json!({"value": "x".repeat(4097), "ex": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, _) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/-1/alpha"),
        Some(&user_access),
        &[],
        Some(json!({"value": "v", "ex": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/abc/alpha"),
        Some(&user_access),
        &[],
        Some(json!({"value": "v", "ex": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/7/bad!uuid"),
        Some(&user_access),
        &[],
        Some(json!({"value": "v", "ex": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &app,
        "DELETE",
        &format!("{commands_uri}/2/beta"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("{commands_uri}/2/beta"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("{commands_uri}/9/missing"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("{commands_uri}/7/bad!uuid"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let special_uuid = "cmd:alpha.1_beta-2";
    let (status, special) = call(
        &app,
        "POST",
        &commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": 9, "uuid": special_uuid, "value": "v9"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_command_shape(&special);
    let (status, special_updated) = call(
        &app,
        "PUT",
        &format!("{commands_uri}/9/{special_uuid}"),
        Some(&user_access),
        &[],
        Some(json!({"value": "v9b", "ex": "e9"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_command_shape(&special_updated);
    assert_eq!(special_updated["value"], "v9b");
    assert_eq!(special_updated["ex"], "e9");
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("{commands_uri}/9/{special_uuid}"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let boundary_uuid = "u".repeat(64);
    let (status, boundary) = call(
        &app,
        "POST",
        &commands_uri,
        Some(&user_access),
        &[],
        Some(json!({
            "type": 2_147_483_647_i32,
            "uuid": boundary_uuid,
            "value": "v".repeat(4096),
            "ex": "e".repeat(4096)
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_command_shape(&boundary);
    assert_eq!(boundary["type"], 2_147_483_647_i64);
    assert_eq!(boundary["uuid"], boundary_uuid);
    assert_eq!(boundary["value"].as_str().unwrap().len(), 4096);
    assert_eq!(boundary["ex"].as_str().unwrap().len(), 4096);

    let count_before_invalid: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_commands WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count_before_invalid, 3);
    for (label, body) in [
        (
            "type_negative",
            json!({"type": -1, "uuid": "a", "value": "v"}),
        ),
        (
            "type_overflow",
            json!({"type": 2_147_483_648_i64, "uuid": "a", "value": "v"}),
        ),
        ("uuid_empty", json!({"type": 1, "uuid": "", "value": "v"})),
        (
            "uuid_long",
            json!({"type": 1, "uuid": "u".repeat(65), "value": "v"}),
        ),
        (
            "uuid_bad",
            json!({"type": 1, "uuid": "bad/uuid", "value": "v"}),
        ),
        (
            "value_long",
            json!({"type": 1, "uuid": "a", "value": "v".repeat(4097)}),
        ),
        (
            "ex_long",
            json!({"type": 1, "uuid": "a", "value": "v", "ex": "e".repeat(4097)}),
        ),
        ("missing_type", json!({"uuid": "a", "value": "v"})),
        ("missing_uuid", json!({"type": 1, "value": "v"})),
        ("missing_value", json!({"type": 1, "uuid": "a"})),
        (
            "unknown_field",
            json!({"type": 1, "uuid": "a", "value": "v", "extra": true}),
        ),
        ("null_value", json!({"type": 1, "uuid": "a", "value": null})),
        (
            "null_ex",
            json!({"type": 1, "uuid": "a", "value": "v", "ex": null}),
        ),
    ] {
        let (status, response) = call(
            &app,
            "POST",
            &commands_uri,
            Some(&user_access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    let (status, response) = call_raw(
        &app,
        "POST",
        &commands_uri,
        Some("application/json"),
        Some(&user_access),
        "{\"type\":1,\"uuid\":\"dup\",\"value\":\"one\",\"value\":\"two\"}",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_request");
    let count_after_invalid: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_commands WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count_after_invalid, count_before_invalid);

    for query in ["type=-1", "type=2147483648", "type=abc", "unknown=1"] {
        let (status, response) = call(
            &app,
            "GET",
            &format!("{commands_uri}?{query}"),
            Some(&user_access),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(response["error"]["code"], "invalid_request", "{query}");
    }

    let (status, body) = call(
        &app,
        "GET",
        &other_commands_uri,
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "GET",
        &format!("{other_commands_uri}?type=-1"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        &other_commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": 1, "uuid": "a", "value": "v"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        &other_commands_uri,
        Some(&user_access),
        &[],
        Some(json!({"type": -1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("{other_commands_uri}/1/a"),
        Some(&user_access),
        &[],
        Some(json!({"value": "v", "ex": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("{other_commands_uri}/1/a"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");

    let (status, other_list) = call(
        &app,
        "GET",
        &other_commands_uri,
        Some(&other_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other_list["commands"].as_array().unwrap().len(), 0);
    let (status, _) = call(
        &app,
        "POST",
        &other_commands_uri,
        Some(&admin_access),
        &[],
        Some(json!({"type": 3, "uuid": "admin-made", "value": "v"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, other_list) = call(
        &app,
        "GET",
        &other_commands_uri,
        Some(&other_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other_list["commands"].as_array().unwrap().len(), 1);
    let (status, admin_list) = call(
        &app,
        "GET",
        &other_commands_uri,
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_list["commands"].as_array().unwrap().len(), 1);
    let (status, admin_updated) = call(
        &app,
        "PUT",
        &format!("{other_commands_uri}/3/admin-made"),
        Some(&admin_access),
        &[],
        Some(json!({"value": "v2", "ex": "e2"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_command_shape(&admin_updated);
    assert_eq!(admin_updated["value"], "v2");
    let (status, other_list_after_admin) = call(
        &app,
        "GET",
        &other_commands_uri,
        Some(&other_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other_list_after_admin["commands"][0]["value"], "v2");
    assert_eq!(other_list_after_admin["commands"][0]["ex"], "e2");
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("{other_commands_uri}/3/admin-made"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let missing_user = test_generator(151).next().expect("missing user id");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/users/{missing_user}/commands"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "POST",
        &format!("/v1/users/{missing_user}/commands"),
        Some(&admin_access),
        &[],
        Some(json!({"type": 1, "uuid": "a", "value": "v"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/users/{missing_user}/commands/1/a"),
        Some(&admin_access),
        &[],
        Some(json!({"value": "v", "ex": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "DELETE",
        &format!("/v1/users/{missing_user}/commands/1/a"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(&app, "GET", &commands_uri, None, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let final_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_commands WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(final_count, 3);
    oracle_cleanup(&pool, user_id).await;
    oracle_cleanup(&pool, other_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_login_and_logout_tiers_are_real() {
    let (app, deps) = test_app(6).await;
    let username = unique("conc");
    let password = "concurrent password 123";
    let (status, registered) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id: SnowflakeId = registered["user"]["id"]
        .as_str()
        .expect("user id")
        .parse()
        .expect("decimal user id");
    let pool = db().await;

    for concurrency in [1_usize, 5, 10] {
        let mut login_tasks = Vec::new();
        for index in 0..concurrency {
            let app = app.clone();
            let username = username.clone();
            login_tasks.push(tokio::spawn(async move {
                call(
                    &app,
                    "POST",
                    "/v1/auth/login",
                    None,
                    &[],
                    Some(json!({
                        "username": username,
                        "password": password,
                        "device": {
                            "name": format!("Concurrent {concurrency}-{index}"),
                            "platform": "test"
                        }
                    })),
                )
                .await
            }));
        }
        let mut tokens = Vec::new();
        let mut session_ids = BTreeSet::new();
        for task in login_tasks {
            let (status, body) = task.await.expect("login task");
            assert_eq!(
                status,
                StatusCode::OK,
                "concurrency tier {concurrency}: login failed: {body}"
            );
            let token = access_token(&body);
            let session_id = token_session_id(&token);
            assert!(session_ids.insert(session_id), "session id must be unique");
            tokens.push(token);
        }
        assert_eq!(session_ids.len(), concurrency);
        let active: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sessions WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(active, concurrency as i64);

        let mut logout_tasks = Vec::new();
        for token in tokens {
            let app = app.clone();
            logout_tasks.push(tokio::spawn(async move {
                call(&app, "POST", "/v1/auth/logout", Some(&token), &[], None).await
            }));
        }
        for task in logout_tasks {
            let (status, _) = task.await.expect("logout task");
            assert_eq!(status, StatusCode::NO_CONTENT);
        }
        let active: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sessions WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(active, 0);
    }

    oracle_cleanup(&pool, user_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn session_list_large_fixture_pagination_and_active_filter_are_real() {
    let (app, deps) = test_app(8).await;
    let pool = db().await;
    let username = unique("pag");
    let password = "pagination password 123";
    let (status, registered) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id: SnowflakeId = registered["user"]["id"]
        .as_str()
        .expect("user id")
        .parse()
        .expect("decimal user id");
    let (status, login_body) =
        login_with_device(&app, &username, password, "Pagination device", "win32").await;
    assert_eq!(status, StatusCode::OK);
    let access = access_token(&login_body);
    let current_session = token_session_id(&access);

    let generator = test_generator(310);
    let mut fixture_sessions = Vec::with_capacity(101);
    let mut tx = pool.begin().await.expect("fixture transaction");
    for index in 0..101 {
        let device_id = generator.next().expect("fixture device id");
        let session_id = generator.next().expect("fixture session id");
        fixture_sessions.push(session_id);
        sqlx::query("INSERT INTO devices (id, user_id, name, platform) VALUES ($1, $2, $3, $4)")
            .bind(device_id)
            .bind(user_id)
            .bind(format!("Fixture device {index}"))
            .bind("linux")
            .execute(&mut *tx)
            .await
            .expect("fixture device");
        let access_hash = Sha256::digest(format!("fixture-access-{index}").as_bytes());
        let refresh_hash = Sha256::digest(format!("fixture-refresh-{index}").as_bytes());
        sqlx::query(
            "INSERT INTO sessions \
             (id, user_id, device_id, access_token_hash, refresh_token_hash, \
              access_expires_at, refresh_expires_at) \
             VALUES ($1, $2, $3, $4, $5, \
                     now() + interval '15 minutes', now() + interval '30 days')",
        )
        .bind(session_id)
        .bind(user_id)
        .bind(device_id)
        .bind(access_hash.as_slice())
        .bind(refresh_hash.as_slice())
        .execute(&mut *tx)
        .await
        .expect("fixture session");
    }
    tx.commit().await.expect("commit fixtures");
    let revoked_fixture = fixture_sessions[0];
    let expired_fixture = fixture_sessions[1];
    sqlx::query("UPDATE sessions SET revoked_at = now(), revoked_reason = 'logout' WHERE id = $1")
        .bind(revoked_fixture)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE sessions SET created_at = now() - interval '2 minutes', \
                             last_seen_at = now() - interval '2 minutes', \
                             access_expires_at = now() - interval '1 minute', \
                             refresh_expires_at = now() - interval '1 second' \
         WHERE id = $1",
    )
    .bind(expired_fixture)
    .execute(&pool)
    .await
    .unwrap();

    let expected: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT id FROM sessions \
         WHERE user_id = $1 AND revoked_at IS NULL AND refresh_expires_at > now() \
         ORDER BY created_at DESC, id DESC",
    )
    .bind(user_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(expected.len(), 100);
    assert!(expected.contains(&current_session));
    assert!(!expected.contains(&revoked_fixture));
    assert!(!expected.contains(&expired_fixture));

    let (status, default_first) =
        call(&app, "GET", "/v1/auth/sessions", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(default_first["sessions"].as_array().unwrap().len(), 50);
    assert_eq!(
        default_first["current_session_id"],
        current_session.to_string()
    );
    let default_cursor = default_first["next_cursor"]
        .as_str()
        .expect("next cursor")
        .replace(':', "%3A");
    let second_uri = format!("/v1/auth/sessions?cursor={default_cursor}");
    let (status, default_second) = call(&app, "GET", &second_uri, Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(default_second["sessions"].as_array().unwrap().len(), 50);
    assert!(default_second["next_cursor"].is_null());
    let mut default_ids = session_page_ids(&default_first);
    default_ids.extend(session_page_ids(&default_second));
    assert_eq!(default_ids, expected);
    assert_eq!(
        default_ids
            .iter()
            .filter(|id| **id == current_session)
            .count(),
        1
    );

    let (status, maximum_page) = call(
        &app,
        "GET",
        "/v1/auth/sessions?limit=100",
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(session_page_ids(&maximum_page), expected);
    assert!(maximum_page["next_cursor"].is_null());

    oracle_cleanup(&pool, user_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn profile_fields_public_views_and_public_batch_are_real() {
    let (app, deps) = test_app(9).await;
    let username_a = unique("pro");
    let username_b = unique("prb");
    let password = "profile password 123";

    let (status, registered_a) = register(&app, &username_a, password).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_user_info_shape(&registered_a["user"]);
    assert_eq!(
        registered_a["user"]["username"],
        username_a.to_ascii_lowercase()
    );
    assert_eq!(
        registered_a["user"]["display_name"],
        username_a.to_ascii_lowercase()
    );
    assert_eq!(registered_a["user"]["bio"], "");
    assert!(registered_a["user"]["avatar_url"].is_null());
    assert_eq!(registered_a["user"]["ex"], "");
    assert_eq!(registered_a["user"]["global_recv_msg_opt"], 0);
    assert_eq!(registered_a["user"]["app_manager_level"], 0);
    let user_a = snowflake_from_value(&registered_a["user"]["id"]);

    let (status, registered_b) = register(&app, &username_b, password).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_user_info_shape(&registered_b["user"]);
    let user_b = snowflake_from_value(&registered_b["user"]["id"]);

    let (status, login_a) =
        login_with_device(&app, &username_a, password, "Profile device", "linux").await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&login_a["user"]);
    let access = access_token(&login_a);
    let (status, me_before) = call(&app, "GET", "/v1/users/me", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&me_before);
    let updated_before = me_before["updated_at"]
        .as_str()
        .expect("updated_at")
        .to_string();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;

    let ex_value = "{\"k\":\"值\"}";
    let (status, patched) = call(
        &app,
        "PATCH",
        "/v1/users/me",
        Some(&access),
        &[],
        Some(json!({
            "display_name": "资料 A 👤",
            "bio": "real profile",
            "avatar_url": "https://example.test/avatar.png",
            "ex": ex_value
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&patched);
    assert_eq!(patched["id"], user_a.to_string());
    assert_eq!(patched["username"], username_a.to_ascii_lowercase());
    assert_eq!(patched["display_name"], "资料 A 👤");
    assert_eq!(patched["bio"], "real profile");
    assert_eq!(patched["avatar_url"], "https://example.test/avatar.png");
    assert_eq!(patched["ex"], ex_value);
    assert_eq!(patched["global_recv_msg_opt"], 0);
    assert_eq!(patched["app_manager_level"], 0);
    assert_ne!(
        patched["updated_at"].as_str().expect("updated_at"),
        updated_before.as_str()
    );

    let (status, cleared) = call(
        &app,
        "PATCH",
        "/v1/users/me",
        Some(&access),
        &[],
        Some(json!({"avatar_url": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(cleared["avatar_url"].is_null());
    assert_eq!(cleared["display_name"], "资料 A 👤");
    assert_eq!(cleared["bio"], "real profile");
    assert_eq!(cleared["ex"], ex_value);

    let (status, via_self_path) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{user_a}"),
        Some(&access),
        &[],
        Some(json!({"bio": "via self path", "ex": "self-path-ex"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(via_self_path["bio"], "via self path");
    assert_eq!(via_self_path["ex"], "self-path-ex");
    assert_eq!(via_self_path["display_name"], "资料 A 👤");

    let max_ex = "e".repeat(4096);
    let (status, max_ex_response) = call(
        &app,
        "PATCH",
        "/v1/users/me",
        Some(&access),
        &[],
        Some(json!({"ex": max_ex.clone()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        max_ex_response["ex"].as_str(),
        Some(max_ex.as_str()),
        "4096 UTF-8 byte ex must be accepted"
    );
    let (status, me_after) = call(&app, "GET", "/v1/users/me", Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me_after["display_name"], "资料 A 👤");
    assert_eq!(me_after["bio"], "via self path");
    assert!(me_after["avatar_url"].is_null());
    assert_eq!(me_after["ex"].as_str(), Some(max_ex.as_str()));
    assert_eq!(me_after["global_recv_msg_opt"], 0);
    assert_eq!(me_after["app_manager_level"], 0);

    let (status, target_b) = call(
        &app,
        "GET",
        &format!("/v1/users/{user_b}"),
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&target_b);
    assert_eq!(target_b["id"], user_b.to_string());
    assert_eq!(target_b["username"], username_b.to_ascii_lowercase());
    assert!(target_b["avatar_url"].is_null());
    assert_eq!(target_b["ex"], "");
    assert_eq!(target_b["global_recv_msg_opt"], 0);
    assert_eq!(target_b["app_manager_level"], 0);

    let (status, by_username_b) = call(
        &app,
        "GET",
        &format!("/v1/users/by-username/{}", username_b.to_ascii_uppercase()),
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_username_b["id"], user_b.to_string());
    assert_user_info_shape(&by_username_b);

    let (status, by_username_a) = call(
        &app,
        "GET",
        &format!("/v1/users/by-username/{}", username_a.to_ascii_uppercase()),
        Some(&access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_username_a["display_name"], "资料 A 👤");
    assert_eq!(by_username_a["bio"], "via self path");
    assert_eq!(by_username_a["ex"].as_str(), Some(max_ex.as_str()));
    assert_eq!(by_username_a["app_manager_level"], 0);

    let missing_user = test_generator(322).next().expect("missing user id");
    let (status, batch) = call(
        &app,
        "POST",
        "/v1/users/batch",
        Some(&access),
        &[],
        Some(json!({"user_ids": [user_b, missing_user, user_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let users = batch["users"].as_array().expect("users array");
    assert_eq!(users.len(), 2);
    assert_eq!(users[0]["id"], user_b.to_string());
    assert_eq!(users[1]["id"], user_a.to_string());
    for user in users {
        assert_user_info_shape(user);
    }
    assert_eq!(users[1]["display_name"], "资料 A 👤");
    assert_eq!(users[1]["bio"], "via self path");
    assert_eq!(users[1]["ex"].as_str(), Some(max_ex.as_str()));

    let batch_generator = test_generator(324);
    let too_many: Vec<SnowflakeId> = (0..101)
        .map(|_| batch_generator.next().expect("batch fixture id"))
        .collect();
    for (label, body) in [
        ("empty", json!({"user_ids": []})),
        ("duplicate", json!({"user_ids": [user_a, user_a]})),
        ("over_limit", json!({"user_ids": too_many})),
        (
            "invalid_id",
            json!({"user_ids": ["00000000-0000-0000-0000-000000001001"]}),
        ),
        (
            "unknown_field",
            json!({"user_ids": [user_a], "extra": true}),
        ),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            "/v1/users/batch",
            Some(&access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(body["error"]["code"], "invalid_request", "{label}");
    }
    let (status, body) = call(
        &app,
        "POST",
        "/v1/users/batch",
        None,
        &[],
        Some(json!({"user_ids": [user_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let pool = db().await;
    let row = profile_row(&pool, user_a).await;
    assert_eq!(row.0, "资料 A 👤");
    assert_eq!(row.1, "via self path");
    assert_eq!(row.2, None);
    assert_eq!(row.3, max_ex);
    assert_eq!(row.4, 0);
    assert_eq!(row.5, 0);
    oracle_cleanup(&pool, user_a).await;
    oracle_cleanup(&pool, user_b).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_profile_patches_preserve_fields_are_real() {
    let (app, deps) = test_app(14).await;
    let username = unique("cpr");
    let password = "concurrent profile 123";
    let (status, _) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, login_body) =
        login_with_device(&app, &username, password, "Concurrent profile", "test").await;
    assert_eq!(status, StatusCode::OK);
    let access = access_token(&login_body);
    let user_id = snowflake_from_value(&login_body["user"]["id"]);
    let pool = db().await;

    for tier in [1_usize, 5, 10] {
        let display_base = format!("Tier {tier} Display");
        let bio_base = format!("Tier {tier} Bio");
        let mut tasks = Vec::new();
        if tier == 1 {
            let app = app.clone();
            let access = access.clone();
            let display = format!("{display_base} 0");
            let bio = format!("{bio_base} 0");
            tasks.push(tokio::spawn(async move {
                call(
                    &app,
                    "PATCH",
                    "/v1/users/me",
                    Some(&access),
                    &[],
                    Some(json!({"display_name": display, "bio": bio})),
                )
                .await
            }));
        } else {
            for index in 0..tier {
                let app = app.clone();
                let access = access.clone();
                if index % 2 == 0 {
                    let value = format!("{display_base} {index}");
                    tasks.push(tokio::spawn(async move {
                        call(
                            &app,
                            "PATCH",
                            "/v1/users/me",
                            Some(&access),
                            &[],
                            Some(json!({"display_name": value})),
                        )
                        .await
                    }));
                } else {
                    let value = format!("{bio_base} {index}");
                    tasks.push(tokio::spawn(async move {
                        call(
                            &app,
                            "PATCH",
                            "/v1/users/me",
                            Some(&access),
                            &[],
                            Some(json!({"bio": value})),
                        )
                        .await
                    }));
                }
            }
        }
        for task in tasks {
            let (status, body) = task.await.expect("profile patch task");
            assert_eq!(status, StatusCode::OK, "tier {tier}: {body}");
        }
        let (status, me) = call(&app, "GET", "/v1/users/me", Some(&access), &[], None).await;
        assert_eq!(status, StatusCode::OK);
        assert_user_info_shape(&me);
        let final_display = me["display_name"]
            .as_str()
            .expect("display_name")
            .to_string();
        let final_bio = me["bio"].as_str().expect("bio").to_string();
        if tier == 1 {
            assert_eq!(final_display, format!("{display_base} 0"));
            assert_eq!(final_bio, format!("{bio_base} 0"));
        } else {
            let display_values: Vec<String> = (0..tier)
                .filter(|index| index % 2 == 0)
                .map(|index| format!("{display_base} {index}"))
                .collect();
            let bio_values: Vec<String> = (0..tier)
                .filter(|index| index % 2 == 1)
                .map(|index| format!("{bio_base} {index}"))
                .collect();
            assert!(
                display_values.contains(&final_display),
                "tier {tier} display_name {final_display} was not a submitted value"
            );
            assert!(
                bio_values.contains(&final_bio),
                "tier {tier} bio {final_bio} was not a submitted value"
            );
        }
        assert_eq!(me["id"], user_id.to_string());
        assert_eq!(me["username"], username.to_ascii_lowercase());
        assert_eq!(me["global_recv_msg_opt"], 0);
        assert_eq!(me["app_manager_level"], 0);
        let row = profile_row(&pool, user_id).await;
        assert_eq!(row.0, final_display);
        assert_eq!(row.1, final_bio);
        assert_eq!(row.2, None);
        assert_eq!(row.3, "");
        assert_eq!(row.4, 0);
        assert_eq!(row.5, 0);
    }

    oracle_cleanup(&pool, user_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn profile_permissions_forbidden_fields_and_atomic_rejection_are_real() {
    let password = "profile permissions 123";
    let admin_username = unique("adm");
    let user_username = unique("prm");
    let target_username = unique("prt");
    let (provision_app, provision_deps) = test_app(10).await;

    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, user_registered) = register(&provision_app, &user_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&user_registered["user"]["id"]);
    let (status, target_registered) = register(&provision_app, &target_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let target_id = snowflake_from_value(&target_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(11, BTreeSet::from([admin_id])).await;
    let (status, admin_login) = login_with_device(
        &app,
        &admin_username,
        password,
        "Admin profile device",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, user_login) = login_with_device(
        &app,
        &user_username,
        password,
        "Normal profile device",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let user_access = access_token(&user_login);
    let pool = db().await;

    let target_before = profile_row(&pool, target_id).await;
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{target_id}"),
        Some(&user_access),
        &[],
        Some(json!({"display_name": "Hacked"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    assert_eq!(profile_row(&pool, target_id).await, target_before);
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{target_id}"),
        Some(&user_access),
        &[],
        Some(json!({"display_name": 42})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let missing_user = test_generator(323).next().expect("missing user id");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{missing_user}"),
        Some(&user_access),
        &[],
        Some(json!({"display_name": "No One"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    assert_eq!(profile_row(&pool, target_id).await, target_before);

    let (status, admin_patched) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{target_id}"),
        Some(&admin_access),
        &[],
        Some(json!({
            "display_name": "Admin Updated Target",
            "bio": "admin bio",
            "avatar_url": "https://example.test/target.png",
            "ex": "admin-ex"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&admin_patched);
    assert_eq!(admin_patched["id"], target_id.to_string());
    assert_eq!(
        admin_patched["username"],
        target_username.to_ascii_lowercase()
    );
    assert_eq!(admin_patched["display_name"], "Admin Updated Target");
    assert_eq!(admin_patched["bio"], "admin bio");
    assert_eq!(
        admin_patched["avatar_url"],
        "https://example.test/target.png"
    );
    assert_eq!(admin_patched["ex"], "admin-ex");
    assert_eq!(admin_patched["global_recv_msg_opt"], 0);
    assert_eq!(admin_patched["app_manager_level"], 0);
    let target_after_admin = profile_row(&pool, target_id).await;
    assert_eq!(target_after_admin.0, "Admin Updated Target");
    assert_eq!(target_after_admin.1, "admin bio");
    assert_eq!(
        target_after_admin.2.as_deref(),
        Some("https://example.test/target.png")
    );
    assert_eq!(target_after_admin.3, "admin-ex");
    assert_eq!(target_after_admin.4, 0);
    assert_eq!(target_after_admin.5, 0);
    assert_ne!(target_after_admin.6, target_before.6);

    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{missing_user}"),
        Some(&admin_access),
        &[],
        Some(json!({"display_name": "No One"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{target_id}"),
        Some(&admin_access),
        &[],
        Some(json!({"app_manager_level": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    assert_eq!(profile_row(&pool, target_id).await, target_after_admin);

    let user_before = profile_row(&pool, user_id).await;
    let invalid_bodies: Vec<(&str, Value)> = vec![
        ("empty", json!({})),
        ("display_empty", json!({"display_name": ""})),
        ("display_long", json!({"display_name": "x".repeat(61)})),
        ("bio_long", json!({"bio": "x".repeat(281)})),
        ("avatar_long", json!({"avatar_url": "x".repeat(513)})),
        ("ex_long", json!({"ex": "x".repeat(4097)})),
        ("ex_multibyte_long", json!({"ex": "é".repeat(2049)})),
        ("display_null", json!({"display_name": null})),
        ("bio_null", json!({"bio": null})),
        ("ex_null", json!({"ex": null})),
        ("bio_type", json!({"bio": 42})),
        (
            "no_partial",
            json!({"display_name": "Would Change", "bio": "x".repeat(281)}),
        ),
        (
            "unknown_field",
            json!({"display_name": "Would Change", "unknown": true}),
        ),
        ("id_field", json!({"id": user_id.to_string()})),
        ("username_field", json!({"username": "changed_name"})),
        ("level_field", json!({"app_manager_level": 2})),
        ("recv_opt_field", json!({"global_recv_msg_opt": 1})),
    ];
    for (label, body) in invalid_bodies {
        let (status, response) = call(
            &app,
            "PATCH",
            "/v1/users/me",
            Some(&user_access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    assert_eq!(profile_row(&pool, user_id).await, user_before);

    let (status, body) = call_raw(
        &app,
        "PATCH",
        "/v1/users/me",
        Some("application/json"),
        Some(&user_access),
        "{\"display_name\":\"Dup One\",\"display_name\":\"Dup Two\"}",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call_raw(
        &app,
        "PATCH",
        "/v1/users/me",
        Some("text/plain"),
        Some(&user_access),
        "{\"bio\":\"changed\"}",
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["error"]["code"], "unsupported_media_type");
    let (status, body) = call_raw(
        &app,
        "PATCH",
        "/v1/users/me",
        Some("application/json"),
        Some(&user_access),
        "{",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_json");
    assert_eq!(profile_row(&pool, user_id).await, user_before);

    let blocked_username = unique("forbid");
    let forbidden_fields: Vec<(&str, Value)> = vec![
        ("id", json!(user_id.to_string())),
        ("app_manager_level", json!(2)),
        ("global_recv_msg_opt", json!(1)),
        ("ex", json!("x")),
        ("extra", json!(true)),
    ];
    for (field, value) in forbidden_fields {
        let mut body = json!({
            "username": blocked_username,
            "password": password
        });
        body.as_object_mut()
            .expect("registration body object")
            .insert(field.to_string(), value);
        let (status, response) =
            call(&app, "POST", "/v1/auth/register", None, &[], Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}");
        assert_eq!(response["error"]["code"], "invalid_request", "{field}");
    }
    let (status, body) = call(
        &app,
        "POST",
        "/v1/auth/register",
        None,
        &[],
        Some(json!({
            "username": blocked_username,
            "password": password,
            "display_name": null
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let blocked_count: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE username = $1")
        .bind(blocked_username.to_ascii_lowercase())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(blocked_count, 0);

    oracle_cleanup(&pool, user_id).await;
    oracle_cleanup(&pool, target_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn admin_user_search_account_check_and_access_control_are_real() {
    let password = "admin search password 123";
    let admin_username = unique("adm");
    let normal_username = unique("nrm");
    let (provision_app, provision_deps) = test_app(12).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, normal_registered) = register(&provision_app, &normal_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let normal_id = snowflake_from_value(&normal_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(13, BTreeSet::from([admin_id])).await;
    let (status, admin_login) = login_with_device(
        &app,
        &admin_username,
        password,
        "Admin search device",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, normal_login) = login_with_device(
        &app,
        &normal_username,
        password,
        "Normal search device",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let normal_access = access_token(&normal_login);
    let pool = db().await;

    let marker = format!("srch{}", &random_correlation_id()[..8]);
    let name_marker = format!("srch{}", &random_correlation_id()[..8]);
    let generator = test_generator(330);
    let mut fixtures: Vec<AdminFixtureUser> = Vec::with_capacity(205);
    let mut tx = pool.begin().await.expect("fixture transaction");
    for index in 0..205 {
        let id = generator.next().expect("fixture user id");
        let username = format!("{name_marker}{index:03}");
        let (display_name, level) = if index < 120 {
            let base = if index % 2 == 0 {
                marker.to_ascii_uppercase()
            } else {
                marker.clone()
            };
            let display_name = match index {
                0 => format!("{base}%Literal"),
                1 => format!("{base}_Literal"),
                _ => format!("{base} User {index}"),
            };
            let level = match index % 4 {
                0 => 2,
                1 => 1,
                _ => 0,
            };
            (display_name, level)
        } else {
            (format!("Other User {index}"), 0)
        };
        sqlx::query(
            "INSERT INTO users \
             (id, username, display_name, bio, ex, global_recv_msg_opt, app_manager_level) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id)
        .bind(&username)
        .bind(&display_name)
        .bind(format!("bio {index}"))
        .bind(format!("ex {index}"))
        .bind((index % 3) as i16)
        .bind(level)
        .execute(&mut *tx)
        .await
        .expect("fixture user");
        fixtures.push(AdminFixtureUser {
            id,
            username,
            display_name,
            app_manager_level: level,
        });
    }
    tx.commit().await.expect("commit fixtures");

    let (status, unfiltered) = admin_search(&app, &admin_access, "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(unfiltered["total"].as_i64().expect("total") >= 207);
    assert_eq!(unfiltered["users"].as_array().unwrap().len(), 50);
    for user in unfiltered["users"].as_array().unwrap() {
        assert_user_info_shape(user);
    }

    let expected_marker = expected_fixture_ids(&fixtures, |fixture| {
        fixture
            .display_name
            .to_lowercase()
            .starts_with(marker.as_str())
    });
    assert_eq!(expected_marker.len(), 120);

    let marker_query = format!("display_name_prefix={}", query_encode(&marker));
    let (status, first) = admin_search(&app, &admin_access, &marker_query).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["total"], 120);
    assert_eq!(first["users"].as_array().unwrap().len(), 50);
    for user in first["users"].as_array().unwrap() {
        assert_user_info_shape(user);
    }
    let mut collected = user_page_ids(&first);
    let mut cursor = first["next_cursor"].as_str().map(str::to_string);
    let mut pages = 1;
    while let Some(next) = cursor {
        assert!(!next.is_empty());
        let query = format!("{marker_query}&cursor={}", query_encode(&next));
        let (status, page) = admin_search(&app, &admin_access, &query).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["total"], 120);
        collected.extend(user_page_ids(&page));
        cursor = page["next_cursor"].as_str().map(str::to_string);
        pages += 1;
        assert!(pages < 10, "pagination did not terminate");
    }
    assert_eq!(pages, 3);
    assert_eq!(collected, expected_marker);

    let (status, hundred) =
        admin_search(&app, &admin_access, &format!("{marker_query}&limit=100")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hundred["total"], 120);
    let hundred_ids = user_page_ids(&hundred);
    assert_eq!(hundred_ids.len(), 100);
    let hundred_cursor = hundred["next_cursor"]
        .as_str()
        .expect("100-page cursor")
        .to_string();
    let (status, hundred_second) = admin_search(
        &app,
        &admin_access,
        &format!(
            "{marker_query}&limit=100&cursor={}",
            query_encode(&hundred_cursor)
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hundred_second["total"], 120);
    let mut combined = hundred_ids;
    combined.extend(user_page_ids(&hundred_second));
    assert_eq!(combined, expected_marker);
    assert!(hundred_second["next_cursor"].is_null());

    let uppercase_marker = marker.to_ascii_uppercase();
    let (status, case_insensitive) = admin_search(
        &app,
        &admin_access,
        &format!("display_name_prefix={}", query_encode(&uppercase_marker)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(case_insensitive["total"], 120);

    let fixture = &fixtures[2];
    let (status, by_id) =
        admin_search(&app, &admin_access, &format!("user_id={}", fixture.id)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_id["total"], 1);
    assert_eq!(user_page_ids(&by_id), vec![fixture.id]);
    assert_user_info_shape(&by_id["users"][0]);
    assert_eq!(by_id["users"][0]["username"], fixture.username);
    assert_eq!(by_id["users"][0]["display_name"], fixture.display_name);
    assert_eq!(by_id["users"][0]["bio"], "bio 2");
    assert_eq!(by_id["users"][0]["ex"], "ex 2");
    assert_eq!(by_id["users"][0]["global_recv_msg_opt"], 2);
    assert_eq!(by_id["users"][0]["app_manager_level"], 0);

    let (status, by_username) = admin_search(
        &app,
        &admin_access,
        &format!(
            "username={}",
            query_encode(&fixtures[3].username.to_ascii_uppercase())
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_username["total"], 1);
    assert_eq!(user_page_ids(&by_username), vec![fixtures[3].id]);

    let expected_level_two = expected_fixture_ids(&fixtures, |fixture| {
        fixture
            .display_name
            .to_lowercase()
            .starts_with(marker.as_str())
            && fixture.app_manager_level == 2
    });
    let (status, level_two) = admin_search(
        &app,
        &admin_access,
        &format!("{marker_query}&app_manager_level=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(level_two["total"], expected_level_two.len());
    assert_eq!(user_page_ids(&level_two), expected_level_two);
    assert!(!expected_level_two.is_empty());
    for user in level_two["users"].as_array().unwrap() {
        assert_eq!(user["app_manager_level"], 2);
    }

    let (status, combined_filters) = admin_search(
        &app,
        &admin_access,
        &format!(
            "{marker_query}&app_manager_level=0&username={}",
            query_encode(&fixtures[2].username)
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(combined_filters["total"], 1);
    assert_eq!(user_page_ids(&combined_filters), vec![fixtures[2].id]);

    let percent_prefix = format!("{marker}%");
    let (status, percent_page) = admin_search(
        &app,
        &admin_access,
        &format!("display_name_prefix={}", query_encode(&percent_prefix)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(percent_page["total"], 1);
    assert_eq!(user_page_ids(&percent_page), vec![fixtures[0].id]);
    let underscore_prefix = format!("{marker}_");
    let (status, underscore_page) = admin_search(
        &app,
        &admin_access,
        &format!("display_name_prefix={}", query_encode(&underscore_prefix)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(underscore_page["total"], 1);
    assert_eq!(user_page_ids(&underscore_page), vec![fixtures[1].id]);

    let mut tampered_cursor = hundred_cursor.clone();
    let last = tampered_cursor.pop().expect("cursor character");
    tampered_cursor.push(if last == 'a' { 'b' } else { 'a' });
    let (status, body) = admin_search(
        &app,
        &admin_access,
        &format!(
            "{marker_query}&limit=100&cursor={}",
            query_encode(&tampered_cursor)
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = admin_search(
        &app,
        &admin_access,
        &format!(
            "display_name_prefix={}&limit=100&cursor={}",
            query_encode(&percent_prefix),
            query_encode(&hundred_cursor)
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let invalid_queries: Vec<(&str, String)> = vec![
        ("prefix_empty", "display_name_prefix=".to_string()),
        (
            "prefix_long",
            format!("display_name_prefix={}", query_encode(&"x".repeat(61))),
        ),
        ("level_5", "app_manager_level=5".to_string()),
        ("level_negative", "app_manager_level=-1".to_string()),
        ("level_abc", "app_manager_level=abc".to_string()),
        (
            "username_invalid",
            format!("username={}", query_encode("Bad Name")),
        ),
        (
            "user_id_uuid",
            "user_id=00000000-0000-0000-0000-000000001001".to_string(),
        ),
        ("limit_zero", format!("{marker_query}&limit=0")),
        ("limit_101", format!("{marker_query}&limit=101")),
        ("limit_abc", format!("{marker_query}&limit=abc")),
        ("unknown_query", "unknown=1".to_string()),
        ("bad_cursor", format!("{marker_query}&cursor=bad")),
    ];
    for (label, query) in invalid_queries {
        let (status, body) = admin_search(&app, &admin_access, &query).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(body["error"]["code"], "invalid_request", "{label}");
    }

    let (status, body) = admin_search(&app, &normal_access, &marker_query).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = admin_search(&app, &normal_access, "limit=0").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(&app, "GET", "/v1/admin/users", None, &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let missing_user = test_generator(331).next().expect("missing user id");
    let (status, check) = call(
        &app,
        "POST",
        "/v1/admin/users/account-check",
        Some(&admin_access),
        &[],
        Some(json!({
            "user_ids": [fixtures[0].id, missing_user, admin_id, fixtures[1].id]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let results = check["results"].as_array().expect("account results");
    assert_eq!(results.len(), 4);
    assert_eq!(results[0]["user_id"], fixtures[0].id.to_string());
    assert_eq!(results[0]["status"], "registered");
    assert_eq!(results[1]["user_id"], missing_user.to_string());
    assert_eq!(results[1]["status"], "unregistered");
    assert_eq!(results[2]["user_id"], admin_id.to_string());
    assert_eq!(results[2]["status"], "registered");
    assert_eq!(results[3]["user_id"], fixtures[1].id.to_string());
    assert_eq!(results[3]["status"], "registered");

    let hundred_account_ids: Vec<SnowflakeId> = fixtures
        .iter()
        .take(100)
        .map(|fixture| fixture.id)
        .collect();
    let (status, check_hundred) = call(
        &app,
        "POST",
        "/v1/admin/users/account-check",
        Some(&admin_access),
        &[],
        Some(json!({"user_ids": hundred_account_ids})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(check_hundred["results"].as_array().unwrap().len(), 100);
    assert!(check_hundred["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|result| result["status"] == "registered"));

    let over_limit_account_ids: Vec<SnowflakeId> = fixtures
        .iter()
        .take(101)
        .map(|fixture| fixture.id)
        .collect();
    for (label, body) in [
        ("empty", json!({"user_ids": []})),
        (
            "duplicate",
            json!({"user_ids": [fixtures[0].id, fixtures[0].id]}),
        ),
        ("over_limit", json!({"user_ids": over_limit_account_ids})),
        (
            "invalid_id",
            json!({"user_ids": ["00000000-0000-0000-0000-000000001001"]}),
        ),
        (
            "unknown_field",
            json!({"user_ids": [fixtures[0].id], "extra": true}),
        ),
    ] {
        let (status, response) = call(
            &app,
            "POST",
            "/v1/admin/users/account-check",
            Some(&admin_access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    let (status, body) = call(
        &app,
        "POST",
        "/v1/admin/users/account-check",
        Some(&normal_access),
        &[],
        Some(json!({"user_ids": [fixtures[0].id]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/admin/users/account-check",
        None,
        &[],
        Some(json!({"user_ids": [fixtures[0].id]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let fixture_ids: Vec<SnowflakeId> = fixtures.iter().map(|fixture| fixture.id).collect();
    oracle_cleanup_many(&pool, &fixture_ids).await;
    oracle_cleanup(&pool, admin_id).await;
    oracle_cleanup(&pool, normal_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn global_recv_opt_updates_are_persisted_and_authorized_are_real() {
    let password = "global recv password 123";
    let admin_username = unique("adm");
    let user_username = unique("grs");
    let other_username = unique("gro");
    let (provision_app, provision_deps) = test_app(15).await;

    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, user_registered) = register(&provision_app, &user_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&user_registered["user"]["id"]);
    let (status, other_registered) = register(&provision_app, &other_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let other_id = snowflake_from_value(&other_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(16, BTreeSet::from([admin_id])).await;
    let (status, admin_login) =
        login_with_device(&app, &admin_username, password, "Settings admin", "test").await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, user_login) = login_with_device(
        &app,
        &user_username,
        password,
        "Settings device one",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let user_access = access_token(&user_login);
    assert_eq!(snowflake_from_value(&user_login["user"]["id"]), user_id);
    let (status, other_login) = login_with_device(
        &app,
        &other_username,
        password,
        "Settings other device",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let other_access = access_token(&other_login);
    let pool = db().await;

    let (status, initial) = call(
        &app,
        "GET",
        &format!("/v1/users/{user_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&initial);
    assert_eq!(initial["global_recv_msg_opt"], 0);
    let initial_updated = initial["updated_at"].as_str().unwrap().to_string();

    for value in [1_i16, 0, 2] {
        let (status, updated) = call(
            &app,
            "PUT",
            &format!("/v1/users/{user_id}/global-recv-opt"),
            Some(&user_access),
            &[],
            Some(json!({"global_recv_msg_opt": value})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "set {value}");
        assert_user_info_shape(&updated);
        assert_eq!(updated["id"], user_id.to_string());
        assert_eq!(
            updated["display_name"],
            user_registered["user"]["display_name"]
        );
        assert_eq!(
            updated["global_recv_msg_opt"].as_i64(),
            Some(i64::from(value))
        );
        assert_eq!(updated["app_manager_level"], 0);
        let (status, admin_read) = call(
            &app,
            "GET",
            &format!("/v1/users/{user_id}"),
            Some(&admin_access),
            &[],
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            admin_read["global_recv_msg_opt"].as_i64(),
            Some(i64::from(value))
        );
        let db_value: i16 =
            sqlx::query_scalar("SELECT global_recv_msg_opt FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(db_value, value);
    }

    let (status, second_login) = login_with_device(
        &app,
        &user_username,
        password,
        "Settings device two",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second_login["user"]["global_recv_msg_opt"], 2);
    let second_access = access_token(&second_login);
    let (status, me) = call(&app, "GET", "/v1/users/me", Some(&second_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&me);
    assert_eq!(me["global_recv_msg_opt"], 2);
    assert_ne!(me["updated_at"].as_str().unwrap(), initial_updated.as_str());

    let before_invalid = profile_row(&pool, user_id).await;
    for (label, body) in [
        ("three", json!({"global_recv_msg_opt": 3})),
        ("negative", json!({"global_recv_msg_opt": -1})),
        ("string", json!({"global_recv_msg_opt": "2"})),
        ("null", json!({"global_recv_msg_opt": null})),
        ("empty", json!({})),
        ("unknown", json!({"global_recv_msg_opt": 2, "extra": true})),
    ] {
        let (status, response) = call(
            &app,
            "PUT",
            &format!("/v1/users/{user_id}/global-recv-opt"),
            Some(&user_access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    assert_eq!(profile_row(&pool, user_id).await, before_invalid);
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/users/{user_id}/global-recv-opt?unexpected=1"),
        Some(&user_access),
        &[],
        Some(json!({"global_recv_msg_opt": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call_raw(
        &app,
        "PUT",
        &format!("/v1/users/{user_id}/global-recv-opt"),
        Some("text/plain"),
        Some(&user_access),
        "{\"global_recv_msg_opt\":0}",
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["error"]["code"], "unsupported_media_type");
    assert_eq!(profile_row(&pool, user_id).await, before_invalid);

    let other_before = profile_row(&pool, other_id).await;
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/users/{other_id}/global-recv-opt"),
        Some(&user_access),
        &[],
        Some(json!({"global_recv_msg_opt": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    assert_eq!(profile_row(&pool, other_id).await, other_before);
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/users/{other_id}/global-recv-opt"),
        Some(&user_access),
        &[],
        Some(json!({"global_recv_msg_opt": 9})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");

    let (status, admin_updated) = call(
        &app,
        "PUT",
        &format!("/v1/users/{other_id}/global-recv-opt"),
        Some(&admin_access),
        &[],
        Some(json!({"global_recv_msg_opt": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_updated["global_recv_msg_opt"], 1);
    let (status, other_me) =
        call(&app, "GET", "/v1/users/me", Some(&other_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other_me["global_recv_msg_opt"], 1);

    let missing_user = test_generator(150).next().expect("missing user id");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/users/{missing_user}/global-recv-opt"),
        Some(&admin_access),
        &[],
        Some(json!({"global_recv_msg_opt": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/users/{user_id}/global-recv-opt"),
        None,
        &[],
        Some(json!({"global_recv_msg_opt": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    oracle_cleanup(&pool, user_id).await;
    oracle_cleanup(&pool, other_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn settings_commands_and_configs_concurrency_and_limits_are_real() {
    let (app, deps) = test_app(23).await;
    let password = "concurrency settings password 123";
    let username = unique("con");
    let limit_username = unique("lim");
    let (status, user_registered) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&user_registered["user"]["id"]);
    let (status, limit_registered) = register(&app, &limit_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let limit_user_id = snowflake_from_value(&limit_registered["user"]["id"]);
    let (status, user_login) =
        login_with_device(&app, &username, password, "Concurrency user", "linux").await;
    assert_eq!(status, StatusCode::OK);
    let access = access_token(&user_login);
    let (status, limit_login) = login_with_device(
        &app,
        &limit_username,
        password,
        "Concurrency limit",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let limit_access = access_token(&limit_login);
    let pool = db().await;
    let commands_uri = format!("/v1/users/{user_id}/commands");
    let config_uri = format!("/v1/users/{user_id}/client-config");
    let limit_commands_uri = format!("/v1/users/{limit_user_id}/commands");

    for tier in [1_usize, 5, 10] {
        let command_uuid = format!("conflict{tier:02}");
        let mut tasks = Vec::new();
        for index in 0..tier {
            let app = app.clone();
            let access = access.clone();
            let uri = commands_uri.clone();
            let uuid = command_uuid.clone();
            let value = format!("value-{tier}-{index}");
            tasks.push(tokio::spawn(async move {
                call(
                    &app,
                    "POST",
                    &uri,
                    Some(&access),
                    &[],
                    Some(json!({
                        "type": 5,
                        "uuid": uuid,
                        "value": value
                    })),
                )
                .await
            }));
        }
        let mut created = 0usize;
        let mut conflicts = 0usize;
        let mut winner = None;
        for task in tasks {
            let (status, response) = task.await.expect("command conflict task");
            if status == StatusCode::CREATED {
                created += 1;
                winner = Some(
                    response["value"]
                        .as_str()
                        .expect("created command value")
                        .to_string(),
                );
            } else {
                assert_eq!(status, StatusCode::CONFLICT);
                assert_eq!(response["error"]["code"], "user_command_conflict");
                conflicts += 1;
            }
        }
        assert_eq!(created, 1, "tier {tier}");
        assert_eq!(conflicts, tier - 1, "tier {tier}");
        let row_value: Option<String> = sqlx::query_scalar(
            "SELECT value FROM user_commands \
             WHERE user_id = $1 AND command_type = $2 AND command_uuid = $3",
        )
        .bind(user_id)
        .bind(5)
        .bind(&command_uuid)
        .fetch_optional(&pool)
        .await
        .unwrap();
        assert_eq!(row_value, winner, "tier {tier}");
        let row_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM user_commands \
             WHERE user_id = $1 AND command_type = $2 AND command_uuid = $3",
        )
        .bind(user_id)
        .bind(5)
        .bind(&command_uuid)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row_count, 1, "tier {tier}");

        let config_key = format!("race{tier:02}");
        let mut tasks = Vec::new();
        let mut submitted = Vec::new();
        for index in 0..tier {
            let app = app.clone();
            let access = access.clone();
            let uri = config_uri.clone();
            let key = config_key.clone();
            let value = format!("config-{tier}-{index}");
            submitted.push(value.clone());
            tasks.push(tokio::spawn(async move {
                let mut config = serde_json::Map::new();
                config.insert(key, Value::String(value));
                call(
                    &app,
                    "PUT",
                    &uri,
                    Some(&access),
                    &[],
                    Some(json!({"configs": config})),
                )
                .await
            }));
        }
        for task in tasks {
            let (status, response) = task.await.expect("config race task");
            assert_eq!(status, StatusCode::NO_CONTENT, "{response}");
        }
        let (status, configs) = call(&app, "GET", &config_uri, Some(&access), &[], None).await;
        assert_eq!(status, StatusCode::OK);
        let final_value = configs["configs"][config_key.as_str()]
            .as_str()
            .expect("race config value");
        assert!(
            submitted.iter().any(|value| value.as_str() == final_value),
            "tier {tier} final config {final_value}"
        );
    }

    let mut tasks = Vec::new();
    for _ in 0..10 {
        let app = app.clone();
        let access = access.clone();
        let uri = commands_uri.clone();
        tasks.push(tokio::spawn(async move {
            call(
                &app,
                "POST",
                &uri,
                Some(&access),
                &[],
                Some(json!({
                    "type": 6,
                    "uuid": "same10",
                    "value": "same-value",
                    "ex": "same-ex"
                })),
            )
            .await
        }));
    }
    let mut created = 0;
    let mut existing = 0;
    for task in tasks {
        let (status, response) = task.await.expect("command idempotency task");
        match status {
            StatusCode::CREATED => created += 1,
            StatusCode::OK => {
                assert_eq!(response["uuid"], "same10");
                existing += 1;
            }
            other => panic!("unexpected status {other} for idempotent command create"),
        }
    }
    assert_eq!(created, 1);
    assert_eq!(existing, 9);
    let same_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_commands \
         WHERE user_id = $1 AND command_type = 6 AND command_uuid = 'same10'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(same_count, 1);

    let (status, _) = call(
        &app,
        "PUT",
        &config_uri,
        Some(&access),
        &[],
        Some(json!({
            "configs": {"stable-key": "keep", "contend-key": "initial"}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let mut tasks = Vec::new();
    let mut submitted_values = Vec::new();
    for index in 0..10 {
        let app = app.clone();
        let access = access.clone();
        let uri = config_uri.clone();
        if index % 2 == 0 {
            let value = format!("contend-{index}");
            submitted_values.push(value.clone());
            tasks.push(tokio::spawn(async move {
                let mut config = serde_json::Map::new();
                config.insert("contend-key".to_string(), Value::String(value));
                call(
                    &app,
                    "PUT",
                    &uri,
                    Some(&access),
                    &[],
                    Some(json!({"configs": config})),
                )
                .await
            }));
        } else {
            tasks.push(tokio::spawn(async move {
                call(
                    &app,
                    "DELETE",
                    &uri,
                    Some(&access),
                    &[],
                    Some(json!({"keys": ["contend-key"]})),
                )
                .await
            }));
        }
    }
    for task in tasks {
        let (status, response) = task.await.expect("config upsert/delete task");
        assert_eq!(status, StatusCode::NO_CONTENT, "{response}");
    }
    let (status, configs) = call(&app, "GET", &config_uri, Some(&access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(configs["configs"]["stable-key"], "keep");
    if let Some(value) = configs["configs"].get("contend-key") {
        let value = value.as_str().expect("contend config value");
        assert!(submitted_values
            .iter()
            .any(|submitted| submitted.as_str() == value));
    }

    sqlx::query(
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         SELECT $1, 0, 'seed' || lpad(gs::text, 3, '0'), '', '' \
         FROM generate_series(0, 94) AS gs",
    )
    .bind(limit_user_id)
    .execute(&pool)
    .await
    .expect("seed limit commands");
    let seeded: i64 = sqlx::query_scalar("SELECT count(*) FROM user_commands WHERE user_id = $1")
        .bind(limit_user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(seeded, 95);
    let mut tasks = Vec::new();
    for index in 0..10 {
        let app = app.clone();
        let access = limit_access.clone();
        let uri = limit_commands_uri.clone();
        let uuid = format!("limit{index:02}");
        tasks.push(tokio::spawn(async move {
            call(
                &app,
                "POST",
                &uri,
                Some(&access),
                &[],
                Some(json!({
                    "type": 1,
                    "uuid": uuid,
                    "value": "v"
                })),
            )
            .await
        }));
    }
    let mut created = 0;
    let mut limited = 0;
    let mut winner = None;
    for task in tasks {
        let (status, response) = task.await.expect("command limit task");
        if status == StatusCode::CREATED {
            created += 1;
            winner = Some(
                response["uuid"]
                    .as_str()
                    .expect("created limit command uuid")
                    .to_string(),
            );
        } else {
            assert_eq!(status, StatusCode::CONFLICT);
            assert_eq!(response["error"]["code"], "user_command_limit_exceeded");
            limited += 1;
        }
    }
    assert_eq!(created, 5);
    assert_eq!(limited, 5);
    let after_limit: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_commands WHERE user_id = $1")
            .bind(limit_user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(after_limit, 100);
    let winning_uuid = winner.expect("at least one concurrent create succeeded");
    let (status, body) = call(
        &app,
        "POST",
        &limit_commands_uri,
        Some(&limit_access),
        &[],
        Some(json!({
            "type": 1,
            "uuid": "limit-new",
            "value": "v"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "user_command_limit_exceeded");
    let (status, idempotent) = call(
        &app,
        "POST",
        &limit_commands_uri,
        Some(&limit_access),
        &[],
        Some(json!({
            "type": 1,
            "uuid": winning_uuid,
            "value": "v"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_command_shape(&idempotent);
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("{limit_commands_uri}/0/seed000"),
        Some(&limit_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, created_after_delete) = call(
        &app,
        "POST",
        &limit_commands_uri,
        Some(&limit_access),
        &[],
        Some(json!({
            "type": 1,
            "uuid": "limit-new",
            "value": "v"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_command_shape(&created_after_delete);
    let final_limit_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_commands WHERE user_id = $1")
            .bind(limit_user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(final_limit_count, 100);

    oracle_cleanup(&pool, user_id).await;
    oracle_cleanup(&pool, limit_user_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn notification_account_creation_permissions_and_login_are_real() {
    let password = "notification account password 123";
    let admin_username = unique("adm");
    let normal_username = unique("ntn");
    let (provision_app, provision_deps) = test_app(24).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, normal_registered) = register(&provision_app, &normal_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let normal_id = snowflake_from_value(&normal_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(25, BTreeSet::from([admin_id])).await;
    let (status, admin_login) = login_with_device(
        &app,
        &admin_username,
        password,
        "Notification admin",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, normal_login) = login_with_device(
        &app,
        &normal_username,
        password,
        "Notification normal",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let normal_access = access_token(&normal_login);
    let pool = db().await;
    let collaboration_token = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let accounts_uri = "/v1/admin/notification-accounts";

    let (status, created_three) = call(
        &app,
        "POST",
        accounts_uri,
        Some(&admin_access),
        &[],
        Some(json!({
            "display_name": "Notify Three",
            "bio": "notify bio",
            "avatar_url": null,
            "ex": "notify-ex-3",
            "app_manager_level": 3
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_user_info_shape(&created_three);
    assert_eq!(created_three["display_name"], "Notify Three");
    assert_eq!(created_three["bio"], "notify bio");
    assert!(created_three["avatar_url"].is_null());
    assert_eq!(created_three["ex"], "notify-ex-3");
    assert_eq!(created_three["global_recv_msg_opt"], 0);
    assert_eq!(created_three["app_manager_level"], 3);
    let three_id = snowflake_from_value(&created_three["id"]);
    let three_username = created_three["username"]
        .as_str()
        .expect("notification username")
        .to_string();
    assert!(three_username.starts_with("notify_"));
    assert_eq!(three_username.len(), 31);
    assert!(three_username
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'));

    let (status, created_four) = call(
        &app,
        "POST",
        accounts_uri,
        Some(&admin_access),
        &[],
        Some(json!({
            "display_name": "Notify Four",
            "bio": "",
            "avatar_url": "https://example.test/notify-four.png",
            "ex": "",
            "app_manager_level": 4
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_user_info_shape(&created_four);
    assert_eq!(
        created_four["avatar_url"],
        "https://example.test/notify-four.png"
    );
    assert_eq!(created_four["app_manager_level"], 4);
    let four_id = snowflake_from_value(&created_four["id"]);
    let four_username = created_four["username"]
        .as_str()
        .expect("notification username")
        .to_string();
    assert_ne!(three_username, four_username);
    assert_eq!(four_username.len(), 31);
    assert_eq!(created_four["global_recv_msg_opt"], 0);

    for account_id in [three_id, four_id] {
        let credentials: i64 =
            sqlx::query_scalar("SELECT count(*) FROM user_credentials WHERE user_id = $1")
                .bind(account_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(credentials, 0);
        let devices: i64 = sqlx::query_scalar("SELECT count(*) FROM devices WHERE user_id = $1")
            .bind(account_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(devices, 0);
        let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE user_id = $1")
            .bind(account_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sessions, 0);
    }

    let (status, login_body) = login_with_device(
        &app,
        &three_username,
        password,
        "Notification login attempt",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(login_body["error"]["code"], "invalid_credentials");
    let sessions_after_login: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sessions WHERE user_id = $1")
            .bind(three_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sessions_after_login, 0);

    let (status, fetched) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{three_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&fetched);
    assert_eq!(fetched["id"], three_id.to_string());
    assert_eq!(fetched["username"], three_username);
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{three_id}?unexpected=1"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let (status, patched) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{three_id}"),
        Some(&admin_access),
        &[],
        Some(json!({
            "display_name": "Notify Three Updated",
            "bio": "updated notification bio",
            "avatar_url": "https://example.test/notify-updated.png",
            "ex": "updated-ex"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&patched);
    assert_eq!(patched["display_name"], "Notify Three Updated");
    assert_eq!(patched["bio"], "updated notification bio");
    assert_eq!(
        patched["avatar_url"],
        "https://example.test/notify-updated.png"
    );
    assert_eq!(patched["ex"], "updated-ex");
    assert_eq!(patched["username"], three_username);
    assert_eq!(patched["app_manager_level"], 3);
    let (status, fetched) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{three_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["display_name"], "Notify Three Updated");

    let (status, body) =
        create_notification_account(&app, &normal_access, "Normal Create", 3).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        accounts_uri,
        Some(&normal_access),
        &[],
        Some(json!({"display_name": "Invalid Normal", "app_manager_level": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "POST",
        accounts_uri,
        None,
        &[],
        Some(json!({"display_name": "Anonymous", "app_manager_level": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = call(
        &app,
        "POST",
        accounts_uri,
        Some(&collaboration_token),
        &[],
        Some(json!({"display_name": "Service", "app_manager_level": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = call(&app, "GET", accounts_uri, Some(&normal_access), &[], None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{three_id}"),
        Some(&normal_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");

    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{four_id}"),
        Some(&normal_access),
        &[],
        Some(json!({"display_name": "Normal Hacked"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{four_id}"),
        Some(&collaboration_token),
        &[],
        Some(json!({"display_name": "Service Hacked"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, fetched_four) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{four_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched_four["display_name"], "Notify Four");

    let user_count_before_invalid: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    for (label, body) in [
        ("missing_display", json!({"app_manager_level": 3})),
        ("missing_level", json!({"display_name": "Missing Level"})),
        (
            "level_zero",
            json!({"display_name": "Level Zero", "app_manager_level": 0}),
        ),
        (
            "level_one",
            json!({"display_name": "Level One", "app_manager_level": 1}),
        ),
        (
            "level_two",
            json!({"display_name": "Level Two", "app_manager_level": 2}),
        ),
        (
            "level_five",
            json!({"display_name": "Level Five", "app_manager_level": 5}),
        ),
        (
            "level_negative",
            json!({"display_name": "Level Negative", "app_manager_level": -1}),
        ),
        (
            "level_string",
            json!({"display_name": "Level String", "app_manager_level": "3"}),
        ),
        (
            "level_null",
            json!({"display_name": "Level Null", "app_manager_level": null}),
        ),
        (
            "display_empty",
            json!({"display_name": "", "app_manager_level": 3}),
        ),
        (
            "display_long",
            json!({"display_name": "d".repeat(61), "app_manager_level": 3}),
        ),
        (
            "display_null",
            json!({"display_name": null, "app_manager_level": 3}),
        ),
        (
            "bio_long",
            json!({"display_name": "Bio Long", "bio": "b".repeat(281), "app_manager_level": 3}),
        ),
        (
            "bio_null",
            json!({"display_name": "Bio Null", "bio": null, "app_manager_level": 3}),
        ),
        (
            "avatar_long",
            json!({"display_name": "Avatar Long", "avatar_url": "a".repeat(513), "app_manager_level": 3}),
        ),
        (
            "avatar_type",
            json!({"display_name": "Avatar Type", "avatar_url": 5, "app_manager_level": 3}),
        ),
        (
            "ex_long",
            json!({"display_name": "Ex Long", "ex": "e".repeat(4097), "app_manager_level": 3}),
        ),
        (
            "ex_null",
            json!({"display_name": "Ex Null", "ex": null, "app_manager_level": 3}),
        ),
        (
            "unknown_password",
            json!({"display_name": "Unknown Password", "password": "password 123", "app_manager_level": 3}),
        ),
        (
            "unknown_username",
            json!({"display_name": "Unknown Username", "username": "chosen_name", "app_manager_level": 3}),
        ),
        (
            "unknown_id",
            json!({"id": three_id.to_string(), "display_name": "Unknown Id", "app_manager_level": 3}),
        ),
        (
            "unknown_field",
            json!({"display_name": "Unknown Field", "extra": true, "app_manager_level": 3}),
        ),
    ] {
        let (status, response) = call(
            &app,
            "POST",
            accounts_uri,
            Some(&admin_access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    let (status, response) = call_raw(
        &app,
        "POST",
        accounts_uri,
        Some("application/json"),
        Some(&admin_access),
        "{\"display_name\":\"One\",\"display_name\":\"Two\",\"app_manager_level\":3}",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_request");
    let (status, response) = call_raw(
        &app,
        "POST",
        accounts_uri,
        Some("text/plain"),
        Some(&admin_access),
        "{\"display_name\":\"Content Type\",\"app_manager_level\":3}",
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(response["error"]["code"], "unsupported_media_type");
    let (status, response) = call_raw(
        &app,
        "POST",
        accounts_uri,
        Some("application/json"),
        Some(&admin_access),
        "{",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_json");
    let (status, response) = call(
        &app,
        "POST",
        &format!("{accounts_uri}?unexpected=1"),
        Some(&admin_access),
        &[],
        Some(json!({"display_name": "Unknown Query", "app_manager_level": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_request");
    let user_count_after_invalid: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(user_count_after_invalid, user_count_before_invalid);

    oracle_cleanup(&pool, three_id).await;
    oracle_cleanup(&pool, four_id).await;
    oracle_cleanup(&pool, normal_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn notification_account_search_get_filters_and_pagination_are_real() {
    let password = "notification search password 123";
    let admin_username = unique("adm");
    let level_two_username = unique("ntl");
    let allowlist_username = unique("ntx");
    let marker = format!("ntq{}", &random_correlation_id()[..8]);
    let (provision_app, provision_deps) = test_app(26).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, level_two_registered) =
        register(&provision_app, &level_two_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let level_two_id = snowflake_from_value(&level_two_registered["user"]["id"]);
    provision_deps.close().await;

    let pool = db().await;
    let allowlist_id = test_generator(260)
        .next()
        .expect("allowlisted notification fixture id");
    let allowlist_display_name = format!("{marker} Allowlisted");
    sqlx::query(
        "INSERT INTO users (id, username, display_name, app_manager_level) \
         VALUES ($1, $2, $3, 3)",
    )
    .bind(allowlist_id)
    .bind(&allowlist_username)
    .bind(&allowlist_display_name)
    .execute(&pool)
    .await
    .expect("insert allowlisted notification fixture");

    let (app, deps) = test_app_with_admin_ids(27, BTreeSet::from([admin_id, allowlist_id])).await;
    let (status, admin_login) = login_with_device(
        &app,
        &admin_username,
        password,
        "Notification search admin",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let collaboration_token = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");

    let mut expected_levels: Vec<(SnowflakeId, i16)> = Vec::new();
    for index in 0..55 {
        let level = if index % 2 == 0 { 3_i16 } else { 4_i16 };
        let display_name = format!("{marker} Account {index:02}");
        let (status, created) =
            create_notification_account(&app, &admin_access, &display_name, level).await;
        assert_eq!(status, StatusCode::CREATED, "create account {index}");
        assert_user_info_shape(&created);
        assert_eq!(
            created["app_manager_level"].as_i64(),
            Some(i64::from(level))
        );
        expected_levels.push((snowflake_from_value(&created["id"]), level));
    }
    let mut expected_ids: Vec<SnowflakeId> = expected_levels.iter().map(|(id, _)| *id).collect();
    expected_ids.sort();
    let mut expected_three: Vec<SnowflakeId> = expected_levels
        .iter()
        .filter(|(_, level)| *level == 3)
        .map(|(id, _)| *id)
        .collect();
    expected_three.sort();
    let mut expected_four: Vec<SnowflakeId> = expected_levels
        .iter()
        .filter(|(_, level)| *level == 4)
        .map(|(id, _)| *id)
        .collect();
    expected_four.sort();
    assert_eq!(expected_ids.len(), 55);
    assert_eq!(expected_three.len(), 28);
    assert_eq!(expected_four.len(), 27);

    let level_two_display_name = format!("{marker} Level Two");
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/v1/users/{level_two_id}"),
        Some(&admin_access),
        &[],
        Some(json!({"display_name": level_two_display_name})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, leveled) = set_manager_level(&app, &admin_access, level_two_id, 2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(leveled["app_manager_level"], 2);
    let (status, level_two_login) = login_with_device(
        &app,
        &level_two_username,
        password,
        "Notification level two",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let level_two_access = access_token(&level_two_login);

    let prefix_query = format!("display_name_prefix={}", query_encode(&marker));
    let (status, first_page) =
        admin_notification_accounts(&app, &admin_access, &prefix_query).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first_page.as_object().unwrap().len(), 3);
    assert_eq!(first_page["total"], 55);
    assert_eq!(first_page["accounts"].as_array().unwrap().len(), 50);
    for account in first_page["accounts"].as_array().unwrap() {
        assert_user_info_shape(account);
    }
    let first_cursor = first_page["next_cursor"]
        .as_str()
        .expect("notification first page cursor")
        .to_string();
    let mut collected = notification_page_ids(&first_page);
    assert_eq!(collected, expected_ids[..50].to_vec());
    let mut cursor = Some(first_cursor.clone());
    let mut pages = 1;
    while let Some(next) = cursor {
        let (status, page) = admin_notification_accounts(
            &app,
            &admin_access,
            &format!("{prefix_query}&cursor={}", query_encode(&next)),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["total"], 55);
        for account in page["accounts"].as_array().unwrap() {
            assert_user_info_shape(account);
        }
        collected.extend(notification_page_ids(&page));
        cursor = page["next_cursor"].as_str().map(str::to_string);
        pages += 1;
        assert!(
            pages < 10,
            "notification account pagination did not terminate"
        );
    }
    assert_eq!(pages, 2);
    assert_eq!(collected, expected_ids);

    let (status, hundred) =
        admin_notification_accounts(&app, &admin_access, &format!("{prefix_query}&limit=100"))
            .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hundred["total"], 55);
    assert_eq!(hundred["accounts"].as_array().unwrap().len(), 55);
    assert_eq!(notification_page_ids(&hundred), expected_ids);
    assert!(hundred["next_cursor"].is_null());

    let (status, case_insensitive) = admin_notification_accounts(
        &app,
        &admin_access,
        &format!(
            "display_name_prefix={}",
            query_encode(&marker.to_ascii_uppercase())
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(case_insensitive["total"], 55);

    let (status, level_three) = admin_notification_accounts(
        &app,
        &admin_access,
        &format!("{prefix_query}&app_manager_level=3"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(level_three["total"], 28);
    assert_eq!(notification_page_ids(&level_three), expected_three);
    assert!(level_three["next_cursor"].is_null());
    let (status, level_four) = admin_notification_accounts(
        &app,
        &admin_access,
        &format!("{prefix_query}&app_manager_level=4"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(level_four["total"], 27);
    assert_eq!(notification_page_ids(&level_four), expected_four);
    assert!(level_four["next_cursor"].is_null());

    let first_api_id = expected_levels[0].0;
    let (status, by_user_id) =
        admin_notification_accounts(&app, &admin_access, &format!("user_id={first_api_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_user_id["total"], 1);
    assert_eq!(notification_page_ids(&by_user_id), vec![first_api_id]);
    let (status, by_level_two) =
        admin_notification_accounts(&app, &admin_access, &format!("user_id={level_two_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_level_two["total"], 0);
    assert_eq!(by_level_two["accounts"].as_array().unwrap().len(), 0);
    let (status, by_allowlist) =
        admin_notification_accounts(&app, &admin_access, &format!("user_id={allowlist_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_allowlist["total"], 0);
    assert_eq!(by_allowlist["accounts"].as_array().unwrap().len(), 0);

    for (label, query) in [
        (
            "level_two_filter",
            format!("{prefix_query}&app_manager_level=2"),
        ),
        (
            "level_five_filter",
            format!("{prefix_query}&app_manager_level=5"),
        ),
        ("prefix_empty", "display_name_prefix=".to_string()),
        (
            "prefix_long",
            format!("display_name_prefix={}", query_encode(&"x".repeat(61))),
        ),
        ("limit_zero", format!("{prefix_query}&limit=0")),
        ("limit_101", format!("{prefix_query}&limit=101")),
        ("limit_abc", format!("{prefix_query}&limit=abc")),
        ("unknown", "unknown=1".to_string()),
        (
            "invalid_user_id",
            "user_id=00000000-0000-0000-0000-000000001001".to_string(),
        ),
        (
            "invalid_cursor",
            format!("{prefix_query}&cursor=not-a-cursor"),
        ),
    ] {
        let (status, body) = admin_notification_accounts(&app, &admin_access, &query).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(body["error"]["code"], "invalid_request", "{label}");
    }
    let mut tampered_cursor = first_cursor.clone();
    let last = tampered_cursor.pop().expect("cursor character");
    tampered_cursor.push(if last == 'a' { 'b' } else { 'a' });
    let (status, body) = admin_notification_accounts(
        &app,
        &admin_access,
        &format!("{prefix_query}&cursor={}", query_encode(&tampered_cursor)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = admin_notification_accounts(
        &app,
        &admin_access,
        &format!(
            "{prefix_query}&app_manager_level=3&cursor={}",
            query_encode(&first_cursor)
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let (status, body) = admin_notification_accounts(&app, &level_two_access, &prefix_query).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = admin_notification_accounts(&app, &level_two_access, "limit=0").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) =
        admin_notification_accounts(&app, &collaboration_token, &prefix_query).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = call(
        &app,
        "GET",
        "/v1/admin/notification-accounts",
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let api_level_three_id = expected_levels[0].0;
    let (status, fetched) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{api_level_three_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&fetched);
    assert_eq!(fetched["app_manager_level"], 3);
    let (status, fetched_level_two) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{level_two_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&fetched_level_two);
    assert_eq!(fetched_level_two["app_manager_level"], 2);
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{admin_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "notification_account_not_found");
    let missing_account = test_generator(263).next().expect("missing account id");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{missing_account}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "notification_account_not_found");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{api_level_three_id}?unexpected=1"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{api_level_three_id}"),
        Some(&level_two_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{api_level_three_id}"),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    let mut cleanup_ids = expected_ids.clone();
    cleanup_ids.push(allowlist_id);
    oracle_cleanup_many(&pool, &cleanup_ids).await;
    oracle_cleanup(&pool, level_two_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn app_manager_level_updates_guard_interactive_state_are_real() {
    let password = "manager level password 123";
    let admin_username = unique("adm");
    let user_username = unique("nta");
    let (provision_app, provision_deps) = test_app(28).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, user_registered) = register(&provision_app, &user_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&user_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(29, BTreeSet::from([admin_id])).await;
    let (status, admin_login) = login_with_device(
        &app,
        &admin_username,
        password,
        "Manager level admin",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let (status, user_login) = login_with_device(
        &app,
        &user_username,
        password,
        "Manager level user one",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let user_access = access_token(&user_login);
    let collaboration_token = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let pool = db().await;

    let (status, initial) = call(
        &app,
        "GET",
        &format!("/v1/users/{user_id}"),
        Some(&user_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(initial["app_manager_level"], 0);
    let (status, body) = set_manager_level(&app, &user_access, user_id, 3).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");
    let (status, body) = call(
        &app,
        "PATCH",
        "/v1/users/me",
        Some(&user_access),
        &[],
        Some(json!({"app_manager_level": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    for level in [0_i16, 1, 2] {
        let (status, user) = set_manager_level(&app, &admin_access, user_id, level).await;
        assert_eq!(status, StatusCode::OK);
        assert_user_info_shape(&user);
        assert_eq!(user["app_manager_level"].as_i64(), Some(i64::from(level)));
    }
    let (status, me) = call(&app, "GET", "/v1/users/me", Some(&user_access), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["app_manager_level"], 2);
    let (status, second_login) = login_with_device(
        &app,
        &user_username,
        password,
        "Manager level user two",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second_login["user"]["app_manager_level"], 2);
    let second_access = access_token(&second_login);
    let (status, body) = call(
        &app,
        "GET",
        "/v1/admin/notification-accounts",
        Some(&second_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");

    let (status, body) = set_manager_level(&app, &admin_access, user_id, 3).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "interactive_state_present");
    let current_level: i16 =
        sqlx::query_scalar("SELECT app_manager_level FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(current_level, 2);

    sqlx::query(
        "UPDATE sessions SET revoked_at = now(), revoked_reason = 'level_guard_test' \
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();
    let active_sessions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions \
         WHERE user_id = $1 AND revoked_at IS NULL AND refresh_expires_at > now()",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_sessions, 0);
    let (status, body) = set_manager_level(&app, &admin_access, user_id, 3).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "interactive_state_present");
    let current_level: i16 =
        sqlx::query_scalar("SELECT app_manager_level FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(current_level, 2);

    let (status, notification) =
        create_notification_account(&app, &admin_access, "Level Guard Notification", 3).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_user_info_shape(&notification);
    let notification_id = snowflake_from_value(&notification["id"]);
    let notification_username = notification["username"]
        .as_str()
        .expect("notification username")
        .to_string();
    let (status, four) = set_manager_level(&app, &admin_access, notification_id, 4).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(four["app_manager_level"], 4);
    let (status, two) = set_manager_level(&app, &admin_access, notification_id, 2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(two["app_manager_level"], 2);
    let (status, fetched) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{notification_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["app_manager_level"], 2);
    let (status, no_credentials_login) = login_with_device(
        &app,
        &notification_username,
        password,
        "Level guard notification login",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(no_credentials_login["error"]["code"], "invalid_credentials");

    let session_id = test_generator(270)
        .next()
        .expect("manager level session fixture id");
    let device_id = test_generator(271)
        .next()
        .expect("manager level device fixture id");
    sqlx::query("INSERT INTO devices (id, user_id, name, platform) VALUES ($1, $2, $3, $4)")
        .bind(device_id)
        .bind(notification_id)
        .bind("Level guard fixture")
        .bind("test")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, \
          access_expires_at, refresh_expires_at) \
         VALUES ($1, $2, $3, $4, $5, now() + interval '15 minutes', now() + interval '1 hour')",
    )
    .bind(session_id)
    .bind(notification_id)
    .bind(device_id)
    .bind(vec![0_u8; 32])
    .bind(vec![0_u8; 32])
    .execute(&pool)
    .await
    .unwrap();
    let active_sessions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions \
         WHERE user_id = $1 AND revoked_at IS NULL AND refresh_expires_at > now()",
    )
    .bind(notification_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_sessions, 1);
    let (status, body) = set_manager_level(&app, &admin_access, notification_id, 3).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "interactive_state_present");
    let (status, body) = set_manager_level(&app, &admin_access, notification_id, 4).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "interactive_state_present");
    let current_level: i16 =
        sqlx::query_scalar("SELECT app_manager_level FROM users WHERE id = $1")
            .bind(notification_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(current_level, 2);

    sqlx::query(
        "UPDATE sessions SET revoked_at = now(), revoked_reason = 'level_guard_test' \
         WHERE id = $1",
    )
    .bind(session_id)
    .execute(&pool)
    .await
    .unwrap();
    let (status, three) = set_manager_level(&app, &admin_access, notification_id, 3).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(three["app_manager_level"], 3);
    let sessions_before_login: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sessions WHERE user_id = $1")
            .bind(notification_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let (status, level_guard_login) = login_with_device(
        &app,
        &notification_username,
        password,
        "Level guard notification login two",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(level_guard_login["error"]["code"], "invalid_credentials");
    let sessions_after_login: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sessions WHERE user_id = $1")
            .bind(notification_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sessions_after_login, sessions_before_login);

    for (label, body) in [
        ("level_five", json!({"app_manager_level": 5})),
        ("level_negative", json!({"app_manager_level": -1})),
        ("level_string", json!({"app_manager_level": "3"})),
        ("level_null", json!({"app_manager_level": null})),
        ("missing_level", json!({})),
        (
            "unknown_field",
            json!({"app_manager_level": 2, "extra": true}),
        ),
    ] {
        let (status, response) = call(
            &app,
            "PUT",
            &format!("/v1/admin/users/{user_id}/app-manager-level"),
            Some(&admin_access),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    let (status, response) = call_raw(
        &app,
        "PUT",
        &format!("/v1/admin/users/{user_id}/app-manager-level"),
        Some("application/json"),
        Some(&admin_access),
        "{\"app_manager_level\":2,\"app_manager_level\":3}",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_request");
    let (status, response) = call(
        &app,
        "PUT",
        &format!("/v1/admin/users/{user_id}/app-manager-level?unexpected=1"),
        Some(&admin_access),
        &[],
        Some(json!({"app_manager_level": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_request");
    let (status, response) = call_raw(
        &app,
        "PUT",
        &format!("/v1/admin/users/{user_id}/app-manager-level"),
        Some("text/plain"),
        Some(&admin_access),
        "{\"app_manager_level\":2}",
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(response["error"]["code"], "unsupported_media_type");
    let (status, response) = call_raw(
        &app,
        "PUT",
        &format!("/v1/admin/users/{user_id}/app-manager-level"),
        Some("application/json"),
        Some(&admin_access),
        "{",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_json");

    let current_level: i16 =
        sqlx::query_scalar("SELECT app_manager_level FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(current_level, 2);
    let missing_user = test_generator(272).next().expect("missing user id");
    let (status, body) = set_manager_level(&app, &admin_access, missing_user, 3).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/admin/users/{user_id}/app-manager-level"),
        Some(&collaboration_token),
        &[],
        Some(json!({"app_manager_level": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = call(
        &app,
        "PUT",
        &format!("/v1/admin/users/{user_id}/app-manager-level"),
        None,
        &[],
        Some(json!({"app_manager_level": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    oracle_cleanup(&pool, notification_id).await;
    oracle_cleanup(&pool, user_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn internal_notification_sender_verification_is_real() {
    let password = "sender verification password 123";
    let admin_username = unique("adm");
    let one_username = unique("ntv");
    let two_username = unique("ntv");
    let (provision_app, provision_deps) = test_app(30).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, one_registered) = register(&provision_app, &one_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let one_id = snowflake_from_value(&one_registered["user"]["id"]);
    let (status, two_registered) = register(&provision_app, &two_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let two_id = snowflake_from_value(&two_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(31, BTreeSet::from([admin_id])).await;
    let (status, admin_login) = login_with_device(
        &app,
        &admin_username,
        password,
        "Sender verify admin",
        "test",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let pool = db().await;
    let collaboration_token = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let realtime_token = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let files_token = env("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN");
    let (status, one) = set_manager_level(&app, &admin_access, one_id, 1).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(one["app_manager_level"], 1);
    let (status, two) = set_manager_level(&app, &admin_access, two_id, 2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(two["app_manager_level"], 2);
    let (status, notification_three) =
        create_notification_account(&app, &admin_access, "Sender Notification Three", 3).await;
    assert_eq!(status, StatusCode::CREATED);
    let three_id = snowflake_from_value(&notification_three["id"]);
    let three_username = notification_three["username"]
        .as_str()
        .expect("notification username")
        .to_string();
    let (status, notification_four) =
        create_notification_account(&app, &admin_access, "Sender Notification Four", 4).await;
    assert_eq!(status, StatusCode::CREATED);
    let four_id = snowflake_from_value(&notification_four["id"]);
    let verify_uri = "/internal/v1/users/notification-senders/verify";
    let ordered_ids = vec![admin_id, four_id, two_id, one_id, three_id];
    let (status, body) = call(
        &app,
        "POST",
        verify_uri,
        Some(&collaboration_token),
        &[],
        Some(json!({"user_ids": ordered_ids})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_object().unwrap().len(), 1);
    let results = body["results"]
        .as_array()
        .expect("notification sender results");
    let expected = [
        (admin_id, false, 0_i64),
        (four_id, true, 4),
        (two_id, true, 2),
        (one_id, false, 1),
        (three_id, true, 3),
    ];
    assert_eq!(results.len(), expected.len());
    for (result, (user_id, eligible, level)) in results.iter().zip(expected) {
        let object = result
            .as_object()
            .expect("notification sender result object");
        assert_eq!(object.len(), 3);
        assert_eq!(result["user_id"], user_id.to_string());
        assert_eq!(result["eligible"].as_bool(), Some(eligible));
        assert_eq!(result["app_manager_level"].as_i64(), Some(level));
    }

    let (status, _) = set_manager_level(&app, &admin_access, one_id, 2).await;
    assert_eq!(status, StatusCode::OK);
    let (status, changed) = call(
        &app,
        "POST",
        verify_uri,
        Some(&collaboration_token),
        &[],
        Some(json!({"user_ids": [one_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(changed["results"][0]["eligible"], true);
    assert_eq!(changed["results"][0]["app_manager_level"], 2);
    let (status, _) = set_manager_level(&app, &admin_access, three_id, 1).await;
    assert_eq!(status, StatusCode::OK);
    let (status, changed) = call(
        &app,
        "POST",
        verify_uri,
        Some(&collaboration_token),
        &[],
        Some(json!({"user_ids": [three_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(changed["results"][0]["eligible"], false);
    assert_eq!(changed["results"][0]["app_manager_level"], 1);
    let (status, body) = call(
        &app,
        "GET",
        &format!("/v1/admin/notification-accounts/{three_id}"),
        Some(&admin_access),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "notification_account_not_found");
    let (status, search_after_downgrade) =
        admin_notification_accounts(&app, &admin_access, &format!("user_id={three_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(search_after_downgrade["total"], 0);
    let (status, login_after_downgrade) = login_with_device(
        &app,
        &three_username,
        password,
        "Sender downgraded login",
        "linux",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        login_after_downgrade["error"]["code"],
        "invalid_credentials"
    );

    let missing_user = test_generator(273).next().expect("missing user id");
    let (status, body) = call(
        &app,
        "POST",
        verify_uri,
        Some(&collaboration_token),
        &[],
        Some(json!({"user_ids": [two_id, missing_user]})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "user_not_found");
    let too_many = vec![admin_id; 101];
    for (label, body) in [
        ("empty", json!({"user_ids": []})),
        ("duplicate", json!({"user_ids": [one_id, one_id]})),
        ("over_limit", json!({"user_ids": too_many})),
        (
            "invalid_id",
            json!({"user_ids": ["00000000-0000-0000-0000-000000001001"]}),
        ),
        (
            "unknown_field",
            json!({"user_ids": [one_id], "extra": true}),
        ),
        ("missing_field", json!({})),
    ] {
        let (status, response) = call(
            &app,
            "POST",
            verify_uri,
            Some(&collaboration_token),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    let (status, response) = call_raw(
        &app,
        "POST",
        verify_uri,
        Some("application/json"),
        Some(&collaboration_token),
        "{\"user_ids\":[",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"]["code"], "invalid_json");

    for (label, token) in [("realtime", &realtime_token), ("files", &files_token)] {
        let (status, body) = call(
            &app,
            "POST",
            verify_uri,
            Some(token),
            &[],
            Some(json!({"user_ids": [one_id]})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{label}");
        assert_eq!(body["error"]["code"], "service_not_allowed", "{label}");
    }
    let (status, body) = call(
        &app,
        "POST",
        verify_uri,
        Some(&admin_access),
        &[],
        Some(json!({"user_ids": [one_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = call(
        &app,
        "POST",
        verify_uri,
        None,
        &[],
        Some(json!({"user_ids": [one_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    oracle_cleanup(&pool, three_id).await;
    oracle_cleanup(&pool, four_id).await;
    oracle_cleanup(&pool, one_id).await;
    oracle_cleanup(&pool, two_id).await;
    oracle_cleanup(&pool, admin_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn internal_profile_and_receive_settings_reads_are_fresh_and_scoped() {
    let (app, deps) = test_app(33).await;
    let password = "internal profile reads password 123";
    let username_a = unique("ipr");
    let username_b = unique("ips");
    let (status, registered_a) = register(&app, &username_a, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, registered_b) = register(&app, &username_b, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_a = snowflake_from_value(&registered_a["user"]["id"]);
    let user_b = snowflake_from_value(&registered_b["user"]["id"]);
    let missing_user = test_generator(133).next().expect("missing test user id");
    let (status, login_a) =
        login_with_device(&app, &username_a, password, "Internal profile A", "win32").await;
    assert_eq!(status, StatusCode::OK);
    let (status, login_b) =
        login_with_device(&app, &username_b, password, "Internal profile B", "web").await;
    assert_eq!(status, StatusCode::OK);
    let access_a = access_token(&login_a);
    let access_b = access_token(&login_b);
    let realtime_token = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let collaboration_token = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let files_token = env("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN");
    let notifications_token = env("SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN");

    let display_name = format!("fresh-{}", &random_correlation_id()[..10]);
    let avatar_url = "https://example.test/fresh-profile.png";
    let bio = "latest public profile";
    let ex = "{\"read\":\"live\"}";
    let (status, patched) = call(
        &app,
        "PATCH",
        "/v1/users/me",
        Some(&access_a),
        &[],
        Some(json!({
            "display_name": display_name,
            "bio": bio,
            "avatar_url": avatar_url,
            "ex": ex
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(patched["display_name"], display_name);
    assert_eq!(patched["bio"], bio);
    assert_eq!(patched["avatar_url"], avatar_url);
    assert_eq!(patched["ex"], ex);
    for (access, user_id, value) in [(&access_a, user_a, 2_i16), (&access_b, user_b, 1_i16)] {
        let (status, updated) = call(
            &app,
            "PUT",
            &format!("/v1/users/{user_id}/global-recv-opt"),
            Some(access),
            &[],
            Some(json!({"global_recv_msg_opt": value})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            updated["global_recv_msg_opt"].as_i64(),
            Some(i64::from(value))
        );
    }

    let internal_batch_uri = "/internal/v1/users/batch";
    for (label, token) in [
        ("realtime", &realtime_token),
        ("collaboration", &collaboration_token),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            internal_batch_uri,
            Some(token),
            &[],
            Some(json!({"user_ids": [user_b, user_a]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{label}");
        let users = body["users"].as_array().expect("internal batch users");
        assert_eq!(users.len(), 2, "{label}");
        assert_eq!(users[0]["id"], user_b.to_string(), "{label}");
        assert_eq!(users[1]["id"], user_a.to_string(), "{label}");
        assert_eq!(users[1]["display_name"], display_name, "{label}");
        assert_eq!(users[1]["avatar_url"], avatar_url, "{label}");
        assert_eq!(users[1]["bio"], bio, "{label}");
        assert_eq!(users[1]["ex"], ex, "{label}");
        assert_eq!(users[1]["global_recv_msg_opt"], 2, "{label}");
    }
    let (status, response) = call(
        &app,
        "POST",
        internal_batch_uri,
        Some(&notifications_token),
        &[],
        Some(json!({"user_ids": [user_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"]["code"], "service_not_allowed");

    let receive_settings_uri = "/internal/v1/users/receive-settings";
    let (status, settings) = call(
        &app,
        "POST",
        receive_settings_uri,
        Some(&realtime_token),
        &[],
        Some(json!({"user_ids": [user_b, user_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let users = settings["users"]
        .as_array()
        .expect("receive settings users");
    assert_eq!(users.len(), 2);
    assert_eq!(users[0]["user_id"], user_b.to_string());
    assert_eq!(users[0]["global_recv_msg_opt"], 1);
    assert_eq!(users[1]["user_id"], user_a.to_string());
    assert_eq!(users[1]["global_recv_msg_opt"], 2);
    for user in users {
        let object = user.as_object().expect("receive setting object");
        assert_eq!(object.len(), 2, "unexpected receive setting fields");
        assert!(object.contains_key("user_id"));
        assert!(object.contains_key("global_recv_msg_opt"));
        assert!(object.get("display_name").is_none());
        assert!(object.get("avatar_url").is_none());
    }
    let (status, notifications_settings) = call(
        &app,
        "POST",
        receive_settings_uri,
        Some(&notifications_token),
        &[],
        Some(json!({"user_ids": [user_b, user_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(notifications_settings["users"], settings["users"]);

    let (status, public_batch) = call(
        &app,
        "POST",
        "/v1/users/batch",
        Some(&access_a),
        &[],
        Some(json!({"user_ids": [user_a, user_b]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_user_info_shape(&public_batch["users"][0]);
    assert_eq!(public_batch["users"][0]["display_name"], display_name);
    assert_eq!(public_batch["users"][0]["avatar_url"], avatar_url);
    let (status, public_single) = call(
        &app,
        "GET",
        &format!("/v1/users/{user_a}"),
        Some(&access_a),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(public_single["display_name"], display_name);
    assert_eq!(public_single["avatar_url"], avatar_url);

    // A rejected partial profile or receive-setting update must not become
    // visible through either authoritative read path.
    let (status, _) = call(
        &app,
        "PATCH",
        "/v1/users/me",
        Some(&access_a),
        &[],
        Some(json!({"display_name": "must-not-stick", "avatar_url": 7})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/users/{user_a}/global-recv-opt"),
        Some(&access_a),
        &[],
        Some(json!({"global_recv_msg_opt": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = call(
        &app,
        "POST",
        internal_batch_uri,
        Some(&realtime_token),
        &[],
        Some(json!({"user_ids": [user_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["users"][0]["display_name"], display_name);
    assert_eq!(body["users"][0]["avatar_url"], avatar_url);
    let (status, body) = call(
        &app,
        "POST",
        receive_settings_uri,
        Some(&realtime_token),
        &[],
        Some(json!({"user_ids": [user_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["users"][0]["global_recv_msg_opt"], 2);

    for (label, body) in [
        ("missing", json!({"user_ids": [user_a, missing_user]})),
        ("missing_only", json!({"user_ids": [missing_user]})),
    ] {
        let (status, response) = call(
            &app,
            "POST",
            receive_settings_uri,
            Some(&realtime_token),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label}");
        assert_eq!(response["error"]["code"], "user_not_found", "{label}");
        assert!(response.get("users").is_none(), "{label}");
    }
    for (label, body) in [
        ("empty", json!({"user_ids": []})),
        ("duplicate", json!({"user_ids": [user_a, user_a]})),
        (
            "unknown_field",
            json!({"user_ids": [user_a], "extra": true}),
        ),
    ] {
        let (status, _) = call(
            &app,
            "POST",
            receive_settings_uri,
            Some(&realtime_token),
            &[],
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
    }
    let mut too_many_ids = Vec::with_capacity(1001);
    let generator = test_generator(134);
    for _ in 0..1001 {
        too_many_ids.push(generator.next().expect("bulk test user id"));
    }
    let (status, _) = call(
        &app,
        "POST",
        receive_settings_uri,
        Some(&realtime_token),
        &[],
        Some(json!({"user_ids": too_many_ids})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    for (label, token) in [
        ("collaboration", &collaboration_token),
        ("files", &files_token),
    ] {
        let (status, response) = call(
            &app,
            "POST",
            receive_settings_uri,
            Some(token),
            &[],
            Some(json!({"user_ids": [user_a]})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{label}");
        assert_eq!(response["error"]["code"], "service_not_allowed", "{label}");
    }
    for (label, token) in [("access", Some(access_a.as_str())), ("none", None)] {
        let (status, response) = call(
            &app,
            "POST",
            receive_settings_uri,
            token,
            &[],
            Some(json!({"user_ids": [user_a]})),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{label}");
        assert_eq!(response["error"]["code"], "unauthorized", "{label}");
    }

    let pool = db().await;
    oracle_cleanup(&pool, user_a).await;
    oracle_cleanup(&pool, user_b).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn online_status_input_and_existence_boundaries_are_real() {
    let (app, deps) = test_app(32).await;
    let username = unique("ons");
    let password = "online status validation 123";
    let (status, registered) = register(&app, &username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let user_id = snowflake_from_value(&registered["user"]["id"]);
    let (status, login_body) =
        login_with_device(&app, &username, password, "Online status device", "win32").await;
    assert_eq!(status, StatusCode::OK);
    let access = access_token(&login_body);
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let uri = "/v1/users/online-status";

    let (status, body) = call(
        &app,
        "POST",
        uri,
        None,
        &[],
        Some(json!({"user_ids": [user_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = call(
        &app,
        "POST",
        uri,
        Some(&collaboration),
        &[],
        Some(json!({"user_ids": [user_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    for (label, body) in [
        ("empty", json!({"user_ids": []})),
        ("duplicate", json!({"user_ids": [user_id, user_id]})),
        (
            "invalid_id",
            json!({"user_ids": ["00000000-0000-0000-0000-000000001001"]}),
        ),
        ("missing_field", json!({})),
        (
            "unknown_field",
            json!({"user_ids": [user_id], "extra": true}),
        ),
    ] {
        let (status, response) = call(&app, "POST", uri, Some(&access), &[], Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "invalid_request", "{label}");
    }
    let too_many: Vec<SnowflakeId> = (1..=1001)
        .map(|offset| {
            SnowflakeId::from_raw(9_000_000_000_000_000_000 + offset)
                .expect("valid large snowflake id")
        })
        .collect();
    let (status, body) = call(
        &app,
        "POST",
        uri,
        Some(&access),
        &[],
        Some(json!({"user_ids": too_many})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "presence_limit_exceeded");
    let (status, body) = call(
        &app,
        "POST",
        &format!("{uri}?unexpected=1"),
        Some(&access),
        &[],
        Some(json!({"user_ids": [user_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");

    let missing_id =
        SnowflakeId::from_raw(9_000_000_000_000_009_999).expect("missing snowflake id");
    let (status, body) = call(
        &app,
        "POST",
        uri,
        Some(&access),
        &[],
        Some(json!({"user_ids": [missing_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "presence_not_allowed");
    let (status, body) = call(
        &app,
        "POST",
        uri,
        Some(&access),
        &[],
        Some(json!({"user_ids": [user_id, missing_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "presence_not_allowed");

    let pool = db().await;
    oracle_cleanup(&pool, user_id).await;
    pool.close().await;
    deps.close().await;
}

#[tokio::test]
async fn internal_platform_admin_verify_uses_allowlist_and_caller_scope() {
    let password = "platform admin password";
    let admin_username = unique("padm");
    let regular_username = unique("preg");
    let (provision_app, provision_deps) = test_app(6100).await;
    let (status, admin_registered) = register(&provision_app, &admin_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_id = snowflake_from_value(&admin_registered["user"]["id"]);
    let (status, regular_registered) = register(&provision_app, &regular_username, password).await;
    assert_eq!(status, StatusCode::CREATED);
    let regular_id = snowflake_from_value(&regular_registered["user"]["id"]);
    provision_deps.close().await;

    let (app, deps) = test_app_with_admin_ids(6101, BTreeSet::from([admin_id])).await;
    let collaboration = env("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN");
    let realtime = env("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
    let files = env("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN");
    let (status, admin_login) = login(&app, &admin_username, password).await;
    assert_eq!(status, StatusCode::OK);
    let admin_access = access_token(&admin_login);
    let nonexistent_id = test_generator(6102).next().expect("nonexistent id");

    let uri = "/internal/v1/auth/platform-admin/verify";
    for (user_id, expected) in [
        (admin_id, true),
        (regular_id, false),
        (nonexistent_id, false),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            uri,
            Some(&collaboration),
            &[],
            Some(json!({"user_id": user_id})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "collaboration verify: {body}");
        assert_eq!(body, json!({"is_platform_admin": expected}));
    }

    for token in [realtime.as_str(), files.as_str()] {
        let (status, body) = call(
            &app,
            "POST",
            uri,
            Some(token),
            &[],
            Some(json!({"user_id": admin_id})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "service_not_allowed");
        assert!(body.get("is_platform_admin").is_none());
    }
    for token in [
        None,
        Some(admin_access.as_str()),
        Some("not-a-service-token"),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            uri,
            token,
            &[],
            Some(json!({"user_id": admin_id})),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "unauthorized");
    }
    for body in [
        json!({"user_id": admin_id, "extra": true}),
        json!({"user_id": "not-an-id"}),
        json!({}),
    ] {
        let (status, error) = call(&app, "POST", uri, Some(&collaboration), &[], Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "invalid body: {error}");
    }
    deps.close().await;
}
