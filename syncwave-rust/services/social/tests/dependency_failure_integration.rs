#![cfg(feature = "integration")]

mod common;

use common::{call, http, register_user, social_base};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;

#[tokio::test]
#[ignore = "run only while the Social test stack Identity container is stopped"]
async fn identity_outage_returns_503() {
    let http = http();
    let (status, body) = call(
        &http,
        &social_base(),
        Method::GET,
        "/v1/moments/feed?limit=20",
        Some("opaque-access-token"),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "identity outage: {body}"
    );
    assert_eq!(body["error"]["code"], "dependency_unavailable");
}

#[tokio::test]
#[ignore = "run only while the Social test stack Collaboration container is stopped"]
async fn collaboration_outage_returns_503_instead_of_empty_feed() {
    let http = http();
    let (_user_id, token) = register_user(&http, "socialfail").await;
    let (status, body) = call(
        &http,
        &social_base(),
        Method::GET,
        "/v1/moments/feed?limit=20",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "collaboration outage: {body}"
    );
    assert_eq!(body["error"]["code"], "dependency_unavailable");
    let (status, privacy) = call(
        &http,
        &social_base(),
        Method::GET,
        "/v1/moments/privacy/9007199254740993001",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(privacy["error"]["code"], "dependency_unavailable");
}

#[tokio::test]
#[ignore = "run only while the Social test stack Files container is stopped"]
async fn files_outage_returns_503_and_creates_no_moment() {
    let http = http();
    let (user_id, token) = register_user(&http, "socialfail").await;
    let client_moment_id = common::unique("failure");
    let (status, body) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(&token),
        Some(json!({
            "client_moment_id": client_moment_id,
            "content": "must not persist",
            "media": [{"file_id": "9007199254740993001", "kind": "image"}],
            "visibility": "friends"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "files outage: {body}"
    );
    assert_eq!(body["error"]["code"], "dependency_unavailable");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM moments WHERE author_id = $1 AND client_moment_id = $2",
    )
    .bind(user_id)
    .bind(&client_moment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0, "dependency failure must not leave a moment");
}

#[tokio::test]
#[ignore = "run only while the Social test stack PostgreSQL container is stopped"]
async fn postgres_outage_health_is_not_ready() {
    let http = http();
    let response = http
        .get(format!("{}/health/ready", social_base()))
        .send()
        .await
        .expect("health response");
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body: Value = response.json().await.expect("health body");
    assert_eq!(body["service"], "social");
    assert_eq!(body["checks"]["postgres"]["required"], true);
    assert_ne!(body["checks"]["postgres"]["status"], "ok");
}
