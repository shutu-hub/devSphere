#![cfg(feature = "integration")]

mod common;

use common::{call, http, identity_base, required, social_base};
use reqwest::{Method, StatusCode};
use serde_json::json;

const PASSWORD: &str = "postgres restart integration password";

fn username() -> String {
    format!(
        "pgrestart_{}",
        required("SYNCWAVE_TEST_SOCIAL_PG_RESTART_RUN")
    )
}

fn content() -> String {
    format!(
        "pg restart persisted {}",
        required("SYNCWAVE_TEST_SOCIAL_PG_RESTART_RUN")
    )
}

async fn login(http: &reqwest::Client) -> (String, String) {
    let (status, body) = call(
        http,
        &identity_base(),
        Method::POST,
        "/v1/auth/login",
        None,
        Some(json!({
            "username": username(),
            "password": PASSWORD,
            "device": {"name": "postgres restart", "platform": "test"}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login after restart: {body}");
    (
        body["user"]["id"].as_str().expect("user id").to_string(),
        body["access_token"].as_str().expect("token").to_string(),
    )
}

#[tokio::test]
#[ignore = "run only through run-postgres-restart-social-it.sh"]
async fn postgres_restart_prepare_persists_moment() {
    let http = http();
    let (status, _) = call(
        &http,
        &identity_base(),
        Method::POST,
        "/v1/auth/register",
        None,
        Some(json!({
            "username": username(),
            "password": PASSWORD,
            "display_name": "Postgres Restart"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "register restart fixture");
    let (_, token) = login(&http).await;
    let (status, body) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(&token),
        Some(json!({
            "client_moment_id": "pg-restart-prepared",
            "content": content(),
            "media": [],
            "visibility": "private"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "prepare moment: {body}");
}

#[tokio::test]
#[ignore = "run only through run-postgres-restart-social-it.sh"]
async fn postgres_restart_api_recovers_and_reads_committed_data() {
    let http = http();
    let (user_id, token) = login(&http).await;
    let (status, feed) = call(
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
        StatusCode::OK,
        "feed after PostgreSQL restart: {feed}"
    );
    let marker = content();
    let found = feed["items"]
        .as_array()
        .expect("feed items")
        .iter()
        .any(|item| {
            item["author_id"].as_str() == Some(user_id.as_str())
                && item["content"].as_str() == Some(marker.as_str())
        });
    assert!(
        found,
        "committed moment remains readable after PostgreSQL restart: {feed}"
    );
}
