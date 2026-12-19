use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use reqwest::Client as HttpClient;
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{
    collections::{BTreeSet, HashMap},
    env, fs,
    path::PathBuf,
    time::Duration,
};
use syncwave_collaboration::build_router_with_generator;
use syncwave_identity::build_router_with_generator_and_admin_ids;
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tower::ServiceExt;

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing real test environment: {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn test_generator(instance_id: u16) -> IdGenerator {
    IdGenerator::new(IdNamespace::Test, instance_id).expect("explicit test id generator")
}

fn read_env_map(path: &PathBuf) -> HashMap<String, String> {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read local env file {}: {error}", path.display()));
    let mut values = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let value = raw.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or(value);
        values.insert(key.trim().to_string(), value.to_string());
    }
    values
}

fn restore_env(saved: &HashMap<String, String>, overrides: &[(&str, &str)]) {
    let current: Vec<String> = env::vars().map(|(key, _)| key).collect();
    for key in current {
        if !saved.contains_key(&key) {
            env::remove_var(key);
        }
    }
    for (key, value) in saved {
        env::set_var(key, value);
    }
    for (key, value) in overrides {
        env::set_var(key, value);
    }
}

fn snowflake_id(value: &Value) -> SnowflakeId {
    value
        .as_str()
        .expect("snowflake id string")
        .parse()
        .expect("valid snowflake id")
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
        .uri(uri);
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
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

async fn register_live_user(
    http: &HttpClient,
    identity_base: &str,
    prefix: &str,
) -> (SnowflakeId, String) {
    let username = unique(prefix);
    let password = "batch integration password";
    let register = http
        .post(format!("{identity_base}/v1/auth/register"))
        .json(&json!({"username": username, "password": password}))
        .send()
        .await
        .expect("live Identity register");
    assert_eq!(register.status(), reqwest::StatusCode::CREATED);
    let login = http
        .post(format!("{identity_base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "relationship batch test", "platform": "test"}
        }))
        .send()
        .await
        .expect("live Identity login");
    assert_eq!(login.status(), reqwest::StatusCode::OK);
    let body: Value = login.json().await.expect("live Identity login body");
    (
        snowflake_id(&body["user"]["id"]),
        body["access_token"].as_str().unwrap().to_string(),
    )
}

async fn identity_admin_check(
    http: &HttpClient,
    identity_base: &str,
    bearer: Option<&str>,
    user_id: SnowflakeId,
) -> (reqwest::StatusCode, Value) {
    let mut request = http
        .post(format!(
            "{identity_base}/internal/v1/auth/platform-admin/verify"
        ))
        .json(&json!({"user_id": user_id}));
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.expect("Identity admin verify request");
    let status = response.status();
    let body = response.json().await.unwrap_or(Value::Null);
    (status, body)
}

async fn owner_version(pool: &PgPool, owner: SnowflakeId) -> i64 {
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

async fn make_friends(
    app: &Router,
    requester_token: &str,
    target_token: &str,
    target: SnowflakeId,
) {
    let (status, created) = call(
        app,
        "POST",
        "/v1/contacts/requests",
        Some(requester_token),
        Some(json!({"target_id": target})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create friend request: {created}"
    );
    let request_id = snowflake_id(&created["request"]["id"]);
    let (status, accepted) = call(
        app,
        "POST",
        &format!("/v1/contacts/requests/{request_id}/accept"),
        Some(target_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "accept friend request: {accepted}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn imported_admin_check_batch_import_and_remark_updates_are_real() {
    let saved_env: HashMap<String, String> = env::vars().collect();
    let live_identity_base = required("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let http = HttpClient::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("real HTTP client");

    // Register and authenticate before the real Identity router is assembled
    // with the test-only platform-admin allowlist. Both routers use the same
    // real Identity database and Redis.
    let (admin, admin_token) = register_live_user(&http, &live_identity_base, "badm").await;
    let (b, b_token) = register_live_user(&http, &live_identity_base, "bb").await;
    let (c, _) = register_live_user(&http, &live_identity_base, "bc").await;
    let (d, _d_token) = register_live_user(&http, &live_identity_base, "bd").await;
    let (e, e_token) = register_live_user(&http, &live_identity_base, "be").await;
    let (f, _) = register_live_user(&http, &live_identity_base, "bf").await;
    let (g, _) = register_live_user(&http, &live_identity_base, "bg").await;
    let (h, _) = register_live_user(&http, &live_identity_base, "bh").await;
    let (i, _) = register_live_user(&http, &live_identity_base, "bi").await;

    let identity_env_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../identity.local.env");
    let identity_env = read_env_map(&identity_env_path);
    let identity_collaboration_token = identity_env
        .get("SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN")
        .expect("identity collaboration token")
        .clone();
    let identity_realtime_token = identity_env
        .get("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN")
        .expect("identity realtime token")
        .clone();
    let identity_files_token = identity_env
        .get("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN")
        .expect("identity files token")
        .clone();

    for (key, value) in &identity_env {
        env::set_var(key, value);
    }
    let (identity_router, identity_deps) =
        build_router_with_generator_and_admin_ids(test_generator(6201), BTreeSet::from([admin]))
            .await
            .expect("real Identity assembly with explicit admin allowlist");
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind in-process Identity");
    let identity_address = listener.local_addr().expect("Identity address");
    let identity_base = format!("http://{identity_address}");

    let identity_server = tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, identity_router).await {
            eprintln!("in-process Identity server failed: {error}");
        }
    });
    restore_env(
        &saved_env,
        &[("SYNCWAVE_IDENTITY_INTERNAL_URL", identity_base.as_str())],
    );
    let (app, collaboration_deps) = build_router_with_generator(test_generator(6202))
        .await
        .expect("real Collaboration assembly against in-process Identity");
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&required("SYNCWAVE_POSTGRES_URL"))
        .await
        .expect("real collaboration PostgreSQL");

    // The new endpoint is authoritative for the allowlist and only accepts
    // the Collaboration service caller; it never returns the allowlist itself.
    let (status, body) = identity_admin_check(
        &http,
        &identity_base,
        Some(&identity_collaboration_token),
        admin,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "admin check: {body}");
    assert_eq!(body, json!({"is_platform_admin": true}));
    let (status, body) = identity_admin_check(
        &http,
        &identity_base,
        Some(&identity_collaboration_token),
        b,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "non-admin check: {body}");
    assert_eq!(body, json!({"is_platform_admin": false}));
    for token in [
        identity_realtime_token.as_str(),
        identity_files_token.as_str(),
    ] {
        let (status, body) = identity_admin_check(&http, &identity_base, Some(token), admin).await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "service_not_allowed");
        assert!(body.get("is_platform_admin").is_none());
    }
    let (status, body) =
        identity_admin_check(&http, &identity_base, Some(&admin_token), admin).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
    let (status, body) = identity_admin_check(&http, &identity_base, None, admin).await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    // Setup: B is already a friend, C is blocked by the admin, E has a pending
    // inbound application, and F remains a non-friend.
    make_friends(&app, &admin_token, &b_token, b).await;
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/v1/contacts/blocks/{c}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, pending) = call(
        &app,
        "POST",
        "/v1/contacts/requests",
        Some(&e_token),
        Some(json!({"target_id": admin})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "E pending request: {pending}");
    let pending_id = snowflake_id(&pending["request"]["id"]);

    let nonexistent =
        SnowflakeId::from_raw(9_000_000_000_000_009_999).expect("reserved nonexistent snowflake");
    let admin_version_before_import = owner_version(&pool, admin).await;
    let (status, imported) = call(
        &app,
        "POST",
        "/v1/contacts/import",
        Some(&admin_token),
        Some(json!({"user_ids": [b, c, d, e, nonexistent, admin]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "batch import: {imported}");
    let results = imported["results"].as_array().expect("import results");
    assert_eq!(results.len(), 6);
    let expected_outcomes = [
        (b, "already_friends", None),
        (c, "error", Some("friend_request_unavailable")),
        (d, "created", None),
        (e, "created", None),
        (nonexistent, "error", Some("user_not_found")),
        (admin, "error", Some("invalid_request")),
    ];
    for (result, (user_id, outcome, code)) in results.iter().zip(expected_outcomes) {
        assert_eq!(result["user_id"], user_id.to_string(), "{result}");
        assert_eq!(result["outcome"], outcome, "{result}");
        match code {
            Some(code) => assert_eq!(result["code"], code, "{result}"),
            None => assert!(result["code"].is_null(), "{result}"),
        }
    }
    assert_eq!(
        owner_version(&pool, admin).await,
        admin_version_before_import + 2,
        "only D/E inserts may advance the admin owner version"
    );
    for target in [d, e] {
        let pair_logs: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM relationship_changes \
             WHERE relation = 'friend' AND change = 'insert' \
               AND ((owner_id = $1 AND target_id = $2) \
                 OR (owner_id = $2 AND target_id = $1))",
        )
        .bind(admin)
        .bind(target)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(pair_logs, 2, "new friendship must log both owners");
    }
    let c_friendship: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friendships \
         WHERE user_low = LEAST($1, $2) AND user_high = GREATEST($1, $2)",
    )
    .bind(admin)
    .bind(c)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(c_friendship, 0);
    let request_state: (String, bool) =
        sqlx::query_as("SELECT status, resolved_at IS NOT NULL FROM friend_requests WHERE id = $1")
            .bind(pending_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(request_state, ("accepted".to_string(), true));
    let (status, after_import_ids) =
        call(&app, "GET", "/v1/contacts/ids", Some(&admin_token), None).await;
    assert_eq!(status, StatusCode::OK);
    let friend_ids: Vec<SnowflakeId> = after_import_ids["friend_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    let mut expected_ids = vec![b, d, e];
    expected_ids.sort_unstable();
    assert_eq!(friend_ids, expected_ids);

    let admin_version_before_update = owner_version(&pool, admin).await;
    let update_body = json!({"user_ids": [b, d, e, f, c, admin], "remark": "bulk"});
    let (status, updated) = call(
        &app,
        "PATCH",
        "/v1/contacts",
        Some(&admin_token),
        Some(update_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "batch remark update: {updated}");
    let update_results = updated["results"].as_array().expect("update results");
    assert_eq!(update_results.len(), 6);
    let expected_update = [
        (b, "updated", None),
        (d, "updated", None),
        (e, "updated", None),
        (f, "error", Some("friendship_required")),
        (c, "error", Some("friendship_required")),
        (admin, "error", Some("friendship_required")),
    ];
    for (result, (user_id, outcome, code)) in update_results.iter().zip(expected_update) {
        assert_eq!(result["user_id"], user_id.to_string(), "{result}");
        assert_eq!(result["outcome"], outcome, "{result}");
        match code {
            Some(code) => assert_eq!(result["code"], code, "{result}"),
            None => assert!(result["code"].is_null(), "{result}"),
        }
    }
    assert_eq!(
        owner_version(&pool, admin).await,
        admin_version_before_update + 3,
        "only the three actual remark updates may advance the owner version"
    );
    for target in [b, d, e] {
        let remark: Option<String> = sqlx::query_scalar(
            "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
        )
        .bind(admin)
        .bind(target)
        .fetch_optional(&pool)
        .await
        .unwrap();
        assert_eq!(remark.as_deref(), Some("bulk"));
    }
    for target in [c, f] {
        let remark: Option<String> = sqlx::query_scalar(
            "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
        )
        .bind(admin)
        .bind(target)
        .fetch_optional(&pool)
        .await
        .unwrap();
        assert!(remark.is_none());
    }
    let same_version = owner_version(&pool, admin).await;
    let (status, unchanged) = call(
        &app,
        "PATCH",
        "/v1/contacts",
        Some(&admin_token),
        Some(update_body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "same batch remark: {unchanged}");
    let unchanged_results = unchanged["results"].as_array().expect("unchanged results");
    assert_eq!(unchanged_results[0]["outcome"], "unchanged");
    assert_eq!(unchanged_results[1]["outcome"], "unchanged");
    assert_eq!(unchanged_results[2]["outcome"], "unchanged");
    assert_eq!(unchanged_results[3]["outcome"], "error");
    assert_eq!(unchanged_results[4]["outcome"], "error");
    assert_eq!(unchanged_results[5]["outcome"], "error");
    assert_eq!(owner_version(&pool, admin).await, same_version);
    let update_event_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM relationship_changes \
         WHERE owner_id = $1 AND relation = 'friend' AND change = 'update'",
    )
    .bind(admin)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(update_event_count, 3);
    let (status, sixty_chars) = call(
        &app,
        "PATCH",
        "/v1/contacts",
        Some(&admin_token),
        Some(json!({"user_ids": [b], "remark": "y".repeat(60)})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "60-char remark: {sixty_chars}");
    assert_eq!(sixty_chars["results"][0]["outcome"], "updated");
    let sixty_remark: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(admin)
    .bind(b)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(
        sixty_remark.as_deref().map(|value| value.chars().count()),
        Some(60)
    );
    let (status, cleared) = call(
        &app,
        "PATCH",
        "/v1/contacts",
        Some(&admin_token),
        Some(json!({"user_ids": [b], "remark": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear remark: {cleared}");
    assert_eq!(cleared["results"][0]["outcome"], "updated");
    let cleared_remark: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(admin)
    .bind(b)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert!(cleared_remark.is_none());
    let (status, one_char) = call(
        &app,
        "PATCH",
        "/v1/contacts",
        Some(&admin_token),
        Some(json!({"user_ids": [b], "remark": "z"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "1-char remark: {one_char}");
    assert_eq!(one_char["results"][0]["outcome"], "updated");
    let one_char_remark: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(admin)
    .bind(b)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(one_char_remark.as_deref(), Some("z"));
    let (status, cleared_again) = call(
        &app,
        "PATCH",
        "/v1/contacts",
        Some(&admin_token),
        Some(json!({"user_ids": [b], "remark": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "second clear: {cleared_again}");
    assert_eq!(cleared_again["results"][0]["outcome"], "updated");

    // A non-admin user cannot import; a normal user's batch update only sees
    // its own (empty) friendship set.
    let (status, denied) = call(
        &app,
        "POST",
        "/v1/contacts/import",
        Some(&b_token),
        Some(json!({"user_ids": [f]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "non-admin import: {denied}");
    assert_eq!(denied["error"]["code"], "forbidden");
    let (status, b_update) = call(
        &app,
        "PATCH",
        "/v1/contacts",
        Some(&b_token),
        Some(json!({"user_ids": [d], "remark": "hijack"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "cross-user batch update: {b_update}"
    );
    assert_eq!(b_update["results"][0]["outcome"], "error");
    assert_eq!(b_update["results"][0]["code"], "friendship_required");
    let (status, service_import) = call(
        &app,
        "POST",
        "/v1/contacts/import",
        Some(&identity_realtime_token),
        Some(json!({"user_ids": [f]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(service_import["error"]["code"], "unauthorized");
    let (status, anonymous_import) = call(
        &app,
        "POST",
        "/v1/contacts/import",
        None,
        Some(json!({"user_ids": [f]})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(anonymous_import["error"]["code"], "unauthorized");
    let admin_remark_d: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(admin)
    .bind(d)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(admin_remark_d.as_deref(), Some("bulk"));
    let b_f_friendship: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friendships WHERE user_low = LEAST($1, $2) \
         AND user_high = GREATEST($1, $2)",
    )
    .bind(b)
    .bind(f)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(b_f_friendship, 0);

    // Envelope errors reject the whole request before any relationship write.
    let generated = test_generator(6204);
    let hundred_one: Vec<String> = (0..101)
        .map(|_| generated.next().expect("generated id").to_string())
        .collect();
    for body in [
        json!({"user_ids": []}),
        json!({"user_ids": [b, b]}),
        json!({"user_ids": [b], "owner_user_id": admin}),
        json!({"user_ids": [b], "remark": "not allowed"}),
        json!({"user_ids": hundred_one.clone()}),
    ] {
        let (status, error) = call(
            &app,
            "POST",
            "/v1/contacts/import",
            Some(&admin_token),
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "invalid import: {error}");
    }
    for body in [
        json!({"user_ids": [b]}),
        json!({"user_ids": [b, b], "remark": "bulk"}),
        json!({"user_ids": [b], "remark": "bulk", "extra": 1}),
        json!({"user_ids": [b], "remark": null}),
        json!({"user_ids": [b], "remark": "x".repeat(61)}),
        json!({"user_ids": hundred_one, "remark": "bulk"}),
    ] {
        let (status, error) = call(
            &app,
            "PATCH",
            "/v1/contacts",
            Some(&admin_token),
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "invalid update: {error}");
    }
    let (status, error) = call(
        &app,
        "POST",
        "/v1/contacts/import?extra=1",
        Some(&admin_token),
        Some(json!({"user_ids": [f]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["code"], "invalid_request");
    let (status, error) = call(
        &app,
        "PATCH",
        "/v1/contacts?extra=1",
        Some(&admin_token),
        Some(json!({"user_ids": [b], "remark": "bulk"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["code"], "invalid_request");

    // Real concurrent batch imports with overlapping targets and owner versions.
    let (status, pre_snapshot) =
        call(&app, "GET", "/v1/contacts/ids", Some(&admin_token), None).await;
    assert_eq!(status, StatusCode::OK, "pre-race snapshot: {pre_snapshot}");
    let pre_snapshot_cursor = pre_snapshot["snapshot_cursor"]
        .as_str()
        .expect("pre-race snapshot cursor")
        .to_string();
    let admin_version_before_races = owner_version(&pool, admin).await;
    assert_eq!(pre_snapshot_cursor, admin_version_before_races.to_string());

    let import_gh = {
        let app = app.clone();
        let token = admin_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "POST",
                "/v1/contacts/import",
                Some(&token),
                Some(json!({"user_ids": [g, h]})),
            )
            .await
        })
    };
    let import_hi = {
        let app = app.clone();
        let token = admin_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "POST",
                "/v1/contacts/import",
                Some(&token),
                Some(json!({"user_ids": [h, i]})),
            )
            .await
        })
    };
    let (import_gh_result, import_hi_result) =
        tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(import_gh, import_hi)
        })
        .await
        .expect("overlapping batch imports must not deadlock");
    let (status_gh, body_gh) = import_gh_result.expect("import GH task");
    let (status_hi, body_hi) = import_hi_result.expect("import HI task");
    assert_eq!(status_gh, StatusCode::OK, "import GH: {body_gh}");
    assert_eq!(status_hi, StatusCode::OK, "import HI: {body_hi}");
    let results_gh = body_gh["results"].as_array().expect("import GH results");
    let results_hi = body_hi["results"].as_array().expect("import HI results");
    let mut import_created = 0;
    let mut import_already = 0;
    for (results, first_target, second_target) in [(results_gh, g, h), (results_hi, h, i)] {
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["user_id"], first_target.to_string());
        assert_eq!(results[1]["user_id"], second_target.to_string());
        for result in results {
            assert!(result["code"].is_null(), "{result}");
            match result["outcome"].as_str().expect("import outcome") {
                "created" => import_created += 1,
                "already_friends" => import_already += 1,
                other => panic!("unexpected overlapping import outcome {other}: {result}"),
            }
        }
    }
    assert_eq!(
        (import_created, import_already),
        (3, 1),
        "overlapping targets must create each pair once and converge the duplicate row"
    );
    let admin_version_after_imports = admin_version_before_races + 3;
    assert_eq!(
        owner_version(&pool, admin).await,
        admin_version_after_imports
    );
    for target in [g, h, i] {
        let friendship: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM friendships \
             WHERE user_low = $1 AND user_high = $2",
        )
        .bind(admin.min(target))
        .bind(admin.max(target))
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(friendship, 1);
        assert_eq!(owner_version(&pool, target).await, 1);
        assert_eq!(
            relationship_event_count(&pool, admin, target, "friend", "insert").await,
            1
        );
        assert_eq!(
            relationship_event_count(&pool, target, admin, "friend", "insert").await,
            1
        );
    }

    // Concurrent overlapping remark batches must serialize pair/owner writes and
    // keep owner versions/change sequences monotonic with no lost update.
    let update_gh = {
        let app = app.clone();
        let token = admin_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "PATCH",
                "/v1/contacts",
                Some(&token),
                Some(json!({"user_ids": [g, h], "remark": "race-gh"})),
            )
            .await
        })
    };
    let update_hi = {
        let app = app.clone();
        let token = admin_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "PATCH",
                "/v1/contacts",
                Some(&token),
                Some(json!({"user_ids": [h, i], "remark": "race-hi"})),
            )
            .await
        })
    };
    let (update_gh_result, update_hi_result) =
        tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(update_gh, update_hi)
        })
        .await
        .expect("overlapping batch updates must not deadlock");
    let (status_update_gh, body_update_gh) = update_gh_result.expect("update GH task");
    let (status_update_hi, body_update_hi) = update_hi_result.expect("update HI task");
    assert_eq!(
        status_update_gh,
        StatusCode::OK,
        "update GH: {body_update_gh}"
    );
    assert_eq!(
        status_update_hi,
        StatusCode::OK,
        "update HI: {body_update_hi}"
    );
    for (body, first_target, second_target) in [(&body_update_gh, g, h), (&body_update_hi, h, i)] {
        let results = body["results"].as_array().expect("update results");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["user_id"], first_target.to_string());
        assert_eq!(results[1]["user_id"], second_target.to_string());
        for result in results {
            assert_eq!(result["outcome"], "updated", "{result}");
            assert!(result["code"].is_null(), "{result}");
        }
    }
    let admin_version_after_updates = admin_version_before_races + 7;
    assert_eq!(
        owner_version(&pool, admin).await,
        admin_version_after_updates
    );
    for target in [g, h, i] {
        assert_eq!(owner_version(&pool, target).await, 1);
    }
    assert_eq!(
        relationship_event_count(&pool, admin, g, "friend", "update").await,
        1
    );
    assert_eq!(
        relationship_event_count(&pool, admin, h, "friend", "update").await,
        2,
        "both overlapping remark batches must update the shared target"
    );
    assert_eq!(
        relationship_event_count(&pool, admin, i, "friend", "update").await,
        1
    );
    let remark_g: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(admin)
    .bind(g)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(remark_g.as_deref(), Some("race-gh"));
    let remark_h: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(admin)
    .bind(h)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert!(
        matches!(remark_h.as_deref(), Some("race-gh") | Some("race-hi")),
        "shared remark must converge to one submitted value: {remark_h:?}"
    );
    let remark_i: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(admin)
    .bind(i)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(remark_i.as_deref(), Some("race-hi"));
    let last_h_update: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM relationship_changes \
         WHERE owner_id = $1 AND target_id = $2 AND relation = 'friend' AND change = 'update' \
         ORDER BY change_seq DESC LIMIT 1",
    )
    .bind(admin)
    .bind(h)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(last_h_update, remark_h);
    let (event_count, max_seq, distinct_count): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), COALESCE(max(change_seq), 0), count(DISTINCT change_seq) \
         FROM relationship_changes WHERE owner_id = $1",
    )
    .bind(admin)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(event_count, admin_version_after_updates);
    assert_eq!(max_seq, admin_version_after_updates);
    assert_eq!(distinct_count, event_count);

    let (status, incremental) = call(
        &app,
        "GET",
        &format!("/v1/contacts/changes?limit=100&cursor={pre_snapshot_cursor}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "incremental after races: {incremental}"
    );
    let incremental_items = incremental["items"].as_array().unwrap();
    assert_eq!(incremental_items.len(), 7);
    let incremental_sequences: Vec<i64> = incremental_items
        .iter()
        .map(|item| item["change_seq"].as_str().unwrap().parse().unwrap())
        .collect();
    assert!(incremental_sequences
        .windows(2)
        .all(|pair| pair[0] < pair[1]));
    let mut incremental_inserts = 0;
    let mut incremental_updates = 0;
    for item in incremental_items {
        match item["change"].as_str().unwrap() {
            "insert" => incremental_inserts += 1,
            "update" => incremental_updates += 1,
            other => panic!("unexpected incremental change {other}: {item}"),
        }
    }
    assert_eq!((incremental_inserts, incremental_updates), (3, 4));
    assert_eq!(incremental["has_more"], false);
    let (status, final_snapshot) =
        call(&app, "GET", "/v1/contacts/ids", Some(&admin_token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        final_snapshot["snapshot_cursor"],
        admin_version_after_updates.to_string()
    );
    let final_snapshot_ids: Vec<SnowflakeId> = final_snapshot["friend_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(snowflake_id)
        .collect();
    for target in [g, h, i] {
        assert!(final_snapshot_ids.contains(&target));
    }

    // A batch import raced with blocking the same target must converge to a
    // block with no friendship and consistent owner events.
    let admin_version_before_block_import = owner_version(&pool, admin).await;
    let import_f = {
        let app = app.clone();
        let token = admin_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "POST",
                "/v1/contacts/import",
                Some(&token),
                Some(json!({"user_ids": [f]})),
            )
            .await
        })
    };
    let block_f = {
        let app = app.clone();
        let token = admin_token.clone();
        tokio::spawn(async move {
            call(
                &app,
                "PUT",
                &format!("/v1/contacts/blocks/{f}"),
                Some(&token),
                None,
            )
            .await
        })
    };
    let (import_f_result, block_f_result) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(import_f, block_f)
    })
    .await
    .expect("batch import/block race must not deadlock");
    let (status_import_f, body_import_f) = import_f_result.expect("import F task");
    let (status_block_f, body_block_f) = block_f_result.expect("block F task");
    assert_eq!(status_import_f, StatusCode::OK, "import F: {body_import_f}");
    assert_eq!(
        status_block_f,
        StatusCode::NO_CONTENT,
        "block F: {body_block_f}"
    );
    let import_f_results = body_import_f["results"].as_array().unwrap();
    assert_eq!(import_f_results.len(), 1);
    assert_eq!(import_f_results[0]["user_id"], f.to_string());
    let import_f_created = match import_f_results[0]["outcome"].as_str().unwrap() {
        "created" => {
            assert!(import_f_results[0]["code"].is_null());
            true
        }
        "error" => {
            assert_eq!(
                import_f_results[0]["code"], "friend_request_unavailable",
                "{}",
                import_f_results[0]
            );
            false
        }
        other => panic!("unexpected import/block race outcome {other}: {body_import_f}"),
    };
    let (f_blocks, f_friendship): (i64, i64) = sqlx::query_as(
        "SELECT \
          (SELECT count(*) FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2), \
          (SELECT count(*) FROM friendships WHERE user_low = $3 AND user_high = $4)",
    )
    .bind(admin)
    .bind(f)
    .bind(admin.min(f))
    .bind(admin.max(f))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((f_blocks, f_friendship), (1, 0));
    assert_eq!(
        relationship_event_count(&pool, admin, f, "block", "insert").await,
        1
    );
    let f_friend_inserts = relationship_event_count(&pool, admin, f, "friend", "insert").await;
    let f_friend_deletes = relationship_event_count(&pool, admin, f, "friend", "delete").await;
    let expected_friend_events = if import_f_created { 1 } else { 0 };
    assert_eq!(f_friend_inserts, expected_friend_events);
    assert_eq!(f_friend_deletes, expected_friend_events);
    assert_eq!(owner_version(&pool, f).await, expected_friend_events * 2);
    assert_eq!(
        owner_version(&pool, admin).await,
        admin_version_before_block_import + 1 + expected_friend_events * 2
    );

    // A real Identity outage blocks the import before any write.
    identity_server.abort();
    let _ = identity_server.await;
    let admin_version_before_outage = owner_version(&pool, admin).await;
    let (status, outage) = call(
        &app,
        "POST",
        "/v1/contacts/import",
        Some(&admin_token),
        Some(json!({"user_ids": [f]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "Identity outage must fail closed: {outage}"
    );
    assert_eq!(outage["error"]["code"], "dependency_unavailable");
    assert_eq!(
        owner_version(&pool, admin).await,
        admin_version_before_outage
    );
    let (still_absent, admin_version_after_outage): (i64, i64) = sqlx::query_as(
        "SELECT \
           (SELECT count(*) FROM friendships WHERE user_low = LEAST($1, $2) \
              AND user_high = GREATEST($1, $2)), \
           (SELECT change_seq FROM relationship_versions WHERE owner_id = $1)",
    )
    .bind(admin)
    .bind(f)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_absent, 0);
    assert_eq!(admin_version_after_outage, admin_version_before_outage);
    pool.close().await;
    collaboration_deps.close().await;
    identity_deps.close().await;
}
