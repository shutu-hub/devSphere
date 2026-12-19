#![cfg(feature = "integration")]

mod common;

use common::{call, http, png_bytes, register_user, social_base};
use reqwest::{Method, StatusCode};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;

#[tokio::test]
async fn failed_publish_has_no_moment_and_batch_previews_are_complete() {
    let http = http();
    let (alice_id, alice) = register_user(&http, "socialtx").await;
    let (_bob_id, bob) = register_user(&http, "socialtx").await;
    common::make_friends(&http, &bob, &alice, alice_id).await;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");

    let (status, wrong_file) = common::upload_file(
        &http,
        &alice,
        "message",
        "not-moment.png",
        png_bytes(16, 16),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "wrong-purpose upload");
    let wrong_file_id = common::snowflake(&wrong_file["id"]);
    let failed_client_id = common::unique("tx-failed");
    let (status, failed) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(&alice),
        Some(json!({
            "client_moment_id": failed_client_id,
            "content": "must not be persisted",
            "media": [{"file_id": wrong_file_id, "kind": "image"}],
            "visibility": "friends"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "wrong purpose: {failed}");
    let failed_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM moments WHERE client_moment_id = $1")
            .bind(&failed_client_id)
            .fetch_one(&pool)
            .await
            .expect("failed publish side-effect count");
    assert_eq!(
        failed_count, 0,
        "failed publish must not create a moment row"
    );

    let mut moment_ids = Vec::new();
    for index in 0..20 {
        let (status, created) = call(
            &http,
            &social_base(),
            Method::POST,
            "/v1/moments",
            Some(&alice),
            Some(json!({
                "client_moment_id": common::unique("tx-batch"),
                "content": format!("tx batch moment {index}"),
                "media": [],
                "visibility": "friends"
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "batch moment {index}: {created}"
        );
        moment_ids.push(common::snowflake(&created["id"]));
    }
    for (index, moment) in moment_ids.iter().take(10).enumerate() {
        let (status, liked) = call(
            &http,
            &social_base(),
            Method::PUT,
            &format!("/v1/moments/{moment}/like"),
            Some(&bob),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "batch like {index}: {liked}");
        let (status, commented) = call(
            &http,
            &social_base(),
            Method::POST,
            &format!("/v1/moments/{moment}/comments"),
            Some(&bob),
            Some(json!({"content": format!("batch comment {index}")})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "batch comment {index}: {commented}"
        );
    }
    let (status, feed) = call(
        &http,
        &social_base(),
        Method::GET,
        "/v1/moments/feed?limit=20",
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "batch feed: {feed}");
    let items = feed["items"].as_array().expect("feed items");
    assert_eq!(items.len(), 20, "all 20 batch moments are in one page");
    for moment in moment_ids.iter().take(10) {
        let item = items
            .iter()
            .find(|item| item["id"] == moment.to_string())
            .expect("previewed batch moment");
        assert_eq!(item["likes_preview"].as_array().unwrap().len(), 1);
        assert_eq!(item["comments_preview"].as_array().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn concurrent_likes_and_comments_keep_counts_consistent() {
    let http = http();
    let (author_id, author) = register_user(&http, "socialtxc").await;
    let mut users = Vec::new();
    for _ in 0..6 {
        let (id, token) = register_user(&http, "socialtxc").await;
        common::make_friends(&http, &token, &author, author_id).await;
        users.push((id, token));
    }
    let (status, created) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(&author),
        Some(json!({
            "client_moment_id": common::unique("tx-concurrent"),
            "content": "concurrent counter moment",
            "media": [],
            "visibility": "friends"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "concurrent moment: {created}");
    let moment = common::snowflake(&created["id"]);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");

    let mut handles = Vec::new();
    for (_, token) in users.iter() {
        let http = http.clone();
        let token = token.clone();
        handles.push(tokio::spawn(async move {
            call(
                &http,
                &social_base(),
                Method::PUT,
                &format!("/v1/moments/{moment}/like"),
                Some(&token),
                None,
            )
            .await
        }));
    }
    for handle in handles {
        let (status, body) = handle.await.expect("concurrent like task");
        assert_eq!(status, StatusCode::OK, "concurrent like: {body}");
    }
    let (status, detail) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment}"),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "like detail: {detail}");
    assert_eq!(detail["like_count"], users.len());
    let like_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM moment_likes WHERE moment_id = $1")
            .bind(moment)
            .fetch_one(&pool)
            .await
            .expect("like row count");
    assert_eq!(like_rows as usize, users.len());

    let mut comment_handles = Vec::new();
    for (index, (_, token)) in users.iter().enumerate() {
        let http = http.clone();
        let token = token.clone();
        comment_handles.push(tokio::spawn(async move {
            call(
                &http,
                &social_base(),
                Method::POST,
                &format!("/v1/moments/{moment}/comments"),
                Some(&token),
                Some(json!({"content": format!("concurrent comment {index}")})),
            )
            .await
        }));
    }
    let mut comment_ids = Vec::new();
    for handle in comment_handles {
        let (status, body) = handle.await.expect("concurrent comment task");
        assert_eq!(status, StatusCode::CREATED, "concurrent comment: {body}");
        comment_ids.push(common::snowflake(&body["id"]));
    }
    let (status, detail) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment}"),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "comment detail: {detail}");
    assert_eq!(detail["comment_count"], comment_ids.len());
    let comment_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM moment_comments WHERE moment_id = $1 AND deleted_at IS NULL",
    )
    .bind(moment)
    .fetch_one(&pool)
    .await
    .expect("comment row count");
    assert_eq!(comment_rows as usize, comment_ids.len());

    let (status, _) = call(
        &http,
        &social_base(),
        Method::DELETE,
        &format!("/v1/moments/{moment}/comments/{}", comment_ids[0]),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "delete concurrent root comment"
    );
    let (status, detail) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment}"),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "after comment delete: {detail}");
    assert_eq!(detail["comment_count"], comment_ids.len() - 1);
    let remaining_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM moment_comments WHERE moment_id = $1 AND deleted_at IS NULL",
    )
    .bind(moment)
    .fetch_one(&pool)
    .await
    .expect("remaining comment row count");
    assert_eq!(remaining_rows as usize, comment_ids.len() - 1);
}
