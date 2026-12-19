#![cfg(feature = "integration")]

mod common;

use common::{call, http, png_bytes, register_user, social_base};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;
use syncwave_platform::id::SnowflakeId;

fn new_client_moment_id(prefix: &str) -> String {
    common::unique(prefix)
}

async fn create_moment(http: &reqwest::Client, token: &str, body: Value) -> (StatusCode, Value) {
    call(
        http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(token),
        Some(body),
    )
    .await
}

async fn feed_ids(http: &reqwest::Client, token: &str, query: &str) -> (Vec<SnowflakeId>, Value) {
    let (status, body) = call(
        http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/feed?{query}"),
        Some(token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "feed: {body}");
    let ids = body["items"]
        .as_array()
        .expect("feed items")
        .iter()
        .map(|item| common::snowflake(&item["id"]))
        .collect();
    (ids, body)
}

#[tokio::test]
async fn friends_visibility_likes_comments_privacy_and_idempotency_are_real() {
    let http = http();
    let (alice_id, alice) = register_user(&http, "socialm").await;
    let (bob_id, bob) = register_user(&http, "socialm").await;
    let (_carol_id, carol) = register_user(&http, "socialm").await;
    common::make_friends(&http, &alice, &bob, bob_id).await;
    assert_ne!(alice_id, bob_id);

    let client_moment_id = new_client_moment_id("moment");
    let (status, created) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": client_moment_id.clone(),
            "content": "real social moment",
            "media": [],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create moment: {created}");
    let moment_id = common::snowflake(&created["id"]);

    let (bob_feed, bob_feed_body) = feed_ids(&http, &bob, "limit=50").await;
    assert!(bob_feed.contains(&moment_id), "friend feed sees moment");
    assert_eq!(bob_feed_body["viewer_cover_file_id"], Value::Null);
    let (carol_feed, _) = feed_ids(&http, &carol, "limit=50").await;
    assert!(
        !carol_feed.contains(&moment_id),
        "non-friend feed hides moment"
    );

    let (status, detail) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "friend detail: {detail}");
    let (status, hidden) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment_id}"),
        Some(&carol),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(hidden["error"]["code"], "moment_not_found");

    let (status, liked) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/{moment_id}/like"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "like: {liked}");
    assert_eq!(liked["liked"], true);
    assert_eq!(liked["like_count"], 1);
    let (status, likes) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment_id}/likes?limit=50"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(likes["items"].as_array().unwrap().len(), 1);
    assert_eq!(common::snowflake(&likes["items"][0]["user_id"]), bob_id);
    let (_, bob_feed_body) = feed_ids(&http, &bob, "limit=50").await;
    let viewed = bob_feed_body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| common::snowflake(&item["id"]) == moment_id)
        .expect("feed item");
    assert_eq!(viewed["viewer_liked"], true);
    assert_eq!(viewed["like_count"], 1);
    assert_eq!(viewed["likes_preview"].as_array().unwrap().len(), 1);
    let (status, repeated) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/{moment_id}/like"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(repeated["like_count"], 1, "repeated like is idempotent");
    let (status, removed) = call(
        &http,
        &social_base(),
        Method::DELETE,
        &format!("/v1/moments/{moment_id}/like"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(removed["liked"], false);
    assert_eq!(removed["like_count"], 0);
    let (status, removed_again) = call(
        &http,
        &social_base(),
        Method::DELETE,
        &format!("/v1/moments/{moment_id}/like"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        removed_again["like_count"], 0,
        "repeated unlike never goes negative"
    );

    let (status, root) = call(
        &http,
        &social_base(),
        Method::POST,
        &format!("/v1/moments/{moment_id}/comments"),
        Some(&bob),
        Some(json!({"content": "root comment"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "root comment: {root}");
    let root_id = common::snowflake(&root["id"]);
    let (status, reply) = call(
        &http,
        &social_base(),
        Method::POST,
        &format!("/v1/moments/{moment_id}/comments"),
        Some(&alice),
        Some(json!({"content": "reply", "reply_to_comment_id": root_id})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "reply: {reply}");
    assert_eq!(reply["reply_to_comment_id"], root_id.to_string());
    assert_eq!(common::snowflake(&reply["reply_to_user_id"]), bob_id);
    let (status, threads) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment_id}/comments?limit=20"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "comments: {threads}");
    let thread = &threads["items"][0];
    assert_eq!(thread["reply_count"], 1);
    assert_eq!(thread["latest_replies"].as_array().unwrap().len(), 1);
    let (status, replies) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment_id}/comments/{root_id}/replies?limit=50"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "replies: {replies}");
    assert_eq!(replies["items"].as_array().unwrap().len(), 1);
    let (status, _) = call(
        &http,
        &social_base(),
        Method::DELETE,
        &format!("/v1/moments/{moment_id}/comments/{root_id}"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, empty) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment_id}/comments?limit=20"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty["items"].as_array().unwrap().is_empty());
    let (_, detail) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(detail["comment_count"], 0);

    let replay_id = new_client_moment_id("replay");
    let replay = json!({
        "client_moment_id": replay_id.clone(),
        "content": "same request",
        "media": [],
        "visibility": "friends"
    });
    let (status, first) = create_moment(&http, &alice, replay.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "first replay create: {first}");
    let (status, second) = create_moment(&http, &alice, replay).await;
    assert_eq!(status, StatusCode::OK, "same key replay: {second}");
    assert_eq!(second["id"], first["id"]);
    let (status, conflict) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": replay_id.clone(),
            "content": "different request",
            "media": [],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "conflicting replay: {conflict}"
    );
    assert_eq!(conflict["error"]["code"], "moment_conflict");
    let replay_moment_id = common::snowflake(&first["id"]);
    let (status, _) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/{replay_moment_id}/like"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &http,
        &social_base(),
        Method::POST,
        &format!("/v1/moments/{replay_moment_id}/comments"),
        Some(&alice),
        Some(json!({"content": "replay preview comment"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, replay_after_activity) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": replay_id,
            "content": "same request",
            "media": [],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "replay after activity: {replay_after_activity}"
    );
    assert_eq!(replay_after_activity["id"], first["id"]);
    assert_eq!(replay_after_activity["like_count"], 1);
    assert_eq!(replay_after_activity["comment_count"], 1);
    assert!(
        replay_after_activity["likes_preview"]
            .as_array()
            .unwrap()
            .is_empty(),
        "idempotent replay keeps response previews empty"
    );
    assert!(
        replay_after_activity["comments_preview"]
            .as_array()
            .unwrap()
            .is_empty(),
        "idempotent replay keeps response previews empty"
    );

    let (status, privacy) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/privacy/{alice_id}"),
        Some(&bob),
        Some(json!({"hide_their_moments": true, "hide_my_moments": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "hide privacy: {privacy}");
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(
        !bob_feed.contains(&moment_id),
        "hide_their_moments filters feed"
    );
    let (status, hidden_profile) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/users/{alice_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(hidden_profile["error"]["code"], "profile_not_found");
    let (status, _) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/privacy/{alice_id}"),
        Some(&bob),
        Some(json!({"hide_their_moments": false, "hide_my_moments": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(bob_feed.contains(&moment_id));

    // Cursor pagination returns each visible moment once and rejects tampering.
    for index in 0..3 {
        let (status, _) = create_moment(
            &http,
            &alice,
            json!({
                "client_moment_id": new_client_moment_id(&format!("page{index}")),
                "content": format!("page {index}"),
                "media": [],
                "visibility": "friends"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let query = match &cursor {
            Some(cursor) => format!("limit=2&cursor={cursor}"),
            None => "limit=2".to_string(),
        };
        let (ids, body) = feed_ids(&http, &bob, &query).await;
        seen.extend(ids);
        cursor = body["next_cursor"].as_str().map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    assert!(seen.contains(&moment_id));
    let unique: std::collections::HashSet<_> = seen.iter().collect();
    assert_eq!(
        unique.len(),
        seen.len(),
        "cursor must not duplicate moments"
    );
    let mut tampered = cursor.unwrap_or_else(|| "m1.invalid.invalid".to_string());
    tampered.push('x');
    let (status, invalid) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/feed?cursor={tampered}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "invalid cursor: {invalid}");
    assert_eq!(invalid["error"]["code"], "invalid_cursor");

    let (status, forbidden) = call(
        &http,
        &social_base(),
        Method::DELETE,
        &format!("/v1/moments/{moment_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "non-author delete: {forbidden}"
    );
    let (status, _) = call(
        &http,
        &social_base(),
        Method::DELETE,
        &format!("/v1/moments/{moment_id}"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, gone) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{moment_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "deleted moment: {gone}");
    let (status, deleted_replay) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": client_moment_id,
            "content": "real social moment",
            "media": [],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::GONE,
        "deleted idempotency key: {deleted_replay}"
    );
    assert_eq!(deleted_replay["error"]["code"], "moment_deleted");
}

#[tokio::test]
async fn media_cover_file_grants_and_outbox_worker_are_real() {
    let http = http();
    let (alice_id, alice) = register_user(&http, "socialp").await;
    let (bob_id, bob) = register_user(&http, "socialp").await;
    let (_carol_id, carol) = register_user(&http, "socialp").await;
    common::make_friends(&http, &alice, &bob, bob_id).await;

    let image = common::upload_moment_image(&http, &alice, png_bytes(32, 32)).await;
    let (status, created) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("photo"),
            "content": "",
            "media": [{"file_id": image, "kind": "image"}],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "media moment: {created}");
    let moment_id = common::snowflake(&created["id"]);
    assert_eq!(created["media"][0]["file_id"], image.to_string());

    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");
    let mut published = false;
    for _ in 0..60 {
        let status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM outbox_events \
             WHERE event_type = 'file.reference.confirmed' AND aggregate_id = $1 \
             ORDER BY id DESC LIMIT 1",
        )
        .bind(moment_id)
        .fetch_optional(&pool)
        .await
        .expect("outbox query");
        if status.as_deref() == Some("published") {
            published = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(published, "Social outbox worker published confirmed event");

    let files_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_FILES_POSTGRES_URL"))
        .await
        .expect("files runtime database for cross-service check");
    let mut confirmed = false;
    for _ in 0..60 {
        let confirmed_at: Option<Option<chrono::DateTime<chrono::Utc>>> = sqlx::query_scalar(
            "SELECT confirmed_at FROM file_references \
             WHERE file_id = $1 AND ref_type = 'moment' AND ref_id = $2",
        )
        .bind(image)
        .bind(moment_id)
        .fetch_optional(&files_pool)
        .await
        .expect("files reference query");
        if confirmed_at.flatten().is_some() {
            confirmed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        confirmed,
        "Files worker consumed Social confirmed event and confirmed the reference"
    );

    let (status, grants) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments/file-grants",
        Some(&bob),
        Some(json!({
            "items": [{
                "file_id": image,
                "context": {"kind": "moment", "moment_id": moment_id}
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "moment file grants: {grants}");
    let grants = grants["grants"].as_array().expect("grants array");
    assert_eq!(grants.len(), 1);
    let grant = grants[0]["grant"].as_str().expect("grant token");
    let claims = common::decode_grant_payload(grant);
    assert_eq!(claims["iss"], "social");
    assert_eq!(claims["aud"], "files");
    assert_eq!(claims["purpose"], "moment");
    assert_eq!(claims["fid"], image.to_string());
    assert_eq!(claims["sub"], bob_id.to_string());
    let response = http
        .get(format!("{}/v1/files/{image}/content", common::files_base()))
        .bearer_auth(&bob)
        .header("X-Syncwave-File-Grant", grant)
        .send()
        .await
        .expect("Files content request");
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "friend can read moment media with grant"
    );
    let metadata = http
        .get(format!("{}/v1/files/{image}", common::files_base()))
        .bearer_auth(&bob)
        .header("X-Syncwave-File-Grant", grant)
        .send()
        .await
        .expect("Files metadata request");
    assert_eq!(metadata.status(), StatusCode::OK);
    let thumbnail = http
        .get(format!(
            "{}/v1/files/{image}/thumbnail",
            common::files_base()
        ))
        .bearer_auth(&bob)
        .header("X-Syncwave-File-Grant", grant)
        .send()
        .await
        .expect("Files thumbnail request");
    assert_eq!(thumbnail.status(), StatusCode::OK);

    let (status, denied) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments/file-grants",
        Some(&carol),
        Some(json!({
            "items": [{
                "file_id": image,
                "context": {"kind": "moment", "moment_id": moment_id}
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "non-friend grants: {denied}");
    assert!(denied["grants"].as_array().unwrap().is_empty());
    let response = http
        .get(format!("{}/v1/files/{image}/content", common::files_base()))
        .bearer_auth(&carol)
        .send()
        .await
        .expect("Files denied content request");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let cover = common::upload_moment_image(&http, &alice, png_bytes(40, 24)).await;
    let (status, cover_response) = call(
        &http,
        &social_base(),
        Method::PUT,
        "/v1/moments/cover",
        Some(&alice),
        Some(json!({"file_id": cover})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cover: {cover_response}");
    let (status, feed) = call(
        &http,
        &social_base(),
        Method::GET,
        "/v1/moments/feed?limit=50",
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(feed["viewer_cover_file_id"], cover.to_string());
    let (status, profile) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/users/{alice_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "friend profile: {profile}");
    assert_eq!(profile["cover_file_id"], cover.to_string());
    let (status, cover_grants) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments/file-grants",
        Some(&bob),
        Some(json!({
            "items": [{
                "file_id": cover,
                "context": {"kind": "moment_cover", "user_id": alice_id}
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cover grants: {cover_grants}");
    let cover_grant = cover_grants["grants"][0]["grant"]
        .as_str()
        .expect("cover grant");
    let claims = common::decode_grant_payload(cover_grant);
    assert_eq!(claims["purpose"], "moment");
    assert_eq!(claims["iss"], "social");

    let (status, _) = call(
        &http,
        &social_base(),
        Method::DELETE,
        "/v1/moments/cover",
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, feed) = call(
        &http,
        &social_base(),
        Method::GET,
        "/v1/moments/feed?limit=50",
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(feed["viewer_cover_file_id"], Value::Null);
    let (status, expired_cover_grants) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments/file-grants",
        Some(&bob),
        Some(json!({
            "items": [{
                "file_id": cover,
                "context": {"kind": "moment_cover", "user_id": alice_id}
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(expired_cover_grants["grants"]
        .as_array()
        .unwrap()
        .is_empty());

    let (status, _) = call(
        &http,
        &social_base(),
        Method::DELETE,
        &format!("/v1/moments/{moment_id}"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, after_delete_grants) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments/file-grants",
        Some(&bob),
        Some(json!({
            "items": [{
                "file_id": image,
                "context": {"kind": "moment", "moment_id": moment_id}
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(after_delete_grants["grants"].as_array().unwrap().is_empty());
    let mut released = false;
    for _ in 0..60 {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'moment' AND ref_id = $2",
        )
        .bind(image)
        .bind(moment_id)
        .fetch_one(&files_pool)
        .await
        .expect("files reference query");
        if count == 0 {
            released = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(released, "deleting a moment releases its Files references");

    let mut cover_released = false;
    for _ in 0..60 {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'moment_cover' AND ref_id = $2",
        )
        .bind(cover)
        .bind(alice_id)
        .fetch_one(&files_pool)
        .await
        .expect("files cover reference query");
        if count == 0 {
            cover_released = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        cover_released,
        "clearing a cover releases its Files reference"
    );
}

#[tokio::test]
async fn selected_excluded_privacy_and_refriend_persistence_are_real() {
    let http = http();
    let (alice_id, alice) = register_user(&http, "sociala").await;
    let (bob_id, bob) = register_user(&http, "sociala").await;
    let (_carol_id, carol) = register_user(&http, "sociala").await;
    common::make_friends(&http, &alice, &bob, bob_id).await;

    let (status, selected) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("selected"),
            "content": "selected only",
            "media": [],
            "visibility": "selected",
            "target_user_ids": [bob_id]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "selected create: {selected}");
    let selected_id = common::snowflake(&selected["id"]);
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(bob_feed.contains(&selected_id));
    let (carol_feed, _) = feed_ids(&http, &carol, "limit=50").await;
    assert!(!carol_feed.contains(&selected_id));
    let (alice_feed, _) = feed_ids(&http, &alice, "limit=50").await;
    assert!(alice_feed.contains(&selected_id));
    let (status, invalid_audience) = create_moment(
        &http,
        &carol,
        json!({
            "client_moment_id": new_client_moment_id("bad-audience"),
            "content": "not a friend",
            "media": [],
            "visibility": "selected",
            "target_user_ids": [alice_id]
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "non-friend audience: {invalid_audience}"
    );
    assert_eq!(invalid_audience["error"]["code"], "invalid_audience");
    let (status, bad_friends_audience) = create_moment(
        &http,
        &carol,
        json!({
            "client_moment_id": new_client_moment_id("bad-audience2"),
            "content": "friends with target",
            "media": [],
            "visibility": "friends",
            "target_user_ids": [alice_id]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(bad_friends_audience["error"]["code"], "invalid_audience");

    let (status, excluded) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("excluded"),
            "content": "excluded only",
            "media": [],
            "visibility": "excluded",
            "target_user_ids": [bob_id]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "excluded create: {excluded}");
    let excluded_id = common::snowflake(&excluded["id"]);
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(!bob_feed.contains(&excluded_id));
    let (alice_feed, _) = feed_ids(&http, &alice, "limit=50").await;
    assert!(alice_feed.contains(&excluded_id));

    let (status, friends_moment) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("friends"),
            "content": "friends all",
            "media": [],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "friends create: {friends_moment}"
    );
    let friends_id = common::snowflake(&friends_moment["id"]);

    let (status, privacy) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/privacy/{alice_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "privacy default: {privacy}");
    assert_eq!(privacy["hide_their_moments"], false);
    assert_eq!(privacy["hide_my_moments"], false);
    let (status, non_friend_privacy) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/privacy/{alice_id}"),
        Some(&carol),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "non-friend privacy: {non_friend_privacy}"
    );
    assert_eq!(non_friend_privacy["error"]["code"], "friendship_required");

    let (status, _) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/privacy/{alice_id}"),
        Some(&bob),
        Some(json!({"hide_their_moments": true, "hide_my_moments": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(!bob_feed.contains(&friends_id));
    assert!(!bob_feed.contains(&selected_id));
    let (status, detail) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/{friends_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "privacy hidden detail: {detail}"
    );
    let (status, profile) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/users/{alice_id}"),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(profile["error"]["code"], "profile_not_found");
    let (status, _) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/privacy/{alice_id}"),
        Some(&bob),
        Some(json!({"hide_their_moments": false, "hide_my_moments": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(bob_feed.contains(&friends_id));

    // The owner's hide_my_moments direction persists across unfriend/refriend.
    let (status, _) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/privacy/{bob_id}"),
        Some(&alice),
        Some(json!({"hide_their_moments": false, "hide_my_moments": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(!bob_feed.contains(&friends_id));
    let (status, _) = call(
        &http,
        &common::collaboration_base(),
        Method::DELETE,
        &format!("/v1/contacts/{bob_id}"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    common::make_friends(&http, &alice, &bob, bob_id).await;
    let (status, persisted) = call(
        &http,
        &social_base(),
        Method::GET,
        &format!("/v1/moments/privacy/{bob_id}"),
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        persisted["hide_my_moments"], true,
        "privacy survives unfriend/refriend"
    );
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(!bob_feed.contains(&friends_id));
    let (status, _) = call(
        &http,
        &social_base(),
        Method::PUT,
        &format!("/v1/moments/privacy/{bob_id}"),
        Some(&alice),
        Some(json!({"hide_their_moments": false, "hide_my_moments": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (bob_feed, _) = feed_ids(&http, &bob, "limit=50").await;
    assert!(bob_feed.contains(&friends_id));
}

#[tokio::test]
async fn nine_image_chunking_video_and_rejected_media_are_real() {
    let http = http();
    let (_alice_id, alice) = register_user(&http, "socialv").await;
    let mut files = Vec::new();
    for index in 0..9 {
        files.push(
            common::upload_moment_image(&http, &alice, png_bytes(12 + index, 12 + index)).await,
        );
    }
    let media: Vec<Value> = files
        .iter()
        .map(|file_id| json!({"file_id": file_id, "kind": "image"}))
        .collect();
    let (status, nine) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("nine"),
            "content": "nine images",
            "media": media,
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "nine images: {nine}");
    assert_eq!(nine["media"].as_array().unwrap().len(), 9);
    let moment_id = common::snowflake(&nine["id"]);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events \
         WHERE event_type = 'file.reference.confirmed' AND aggregate_id = $1",
    )
    .bind(moment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        events, 2,
        "nine images create two <=8 file confirmation events"
    );

    let video_bytes = vec![
        0, 0, 0, 24, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm', 0, 0, 0, 0, b'i', b's', b'o',
        b'm',
    ];
    let (status, video_upload) =
        common::upload_file(&http, &alice, "moment", "clip.mp4", video_bytes).await;
    assert_eq!(status, StatusCode::CREATED, "video upload: {video_upload}");
    assert_eq!(video_upload["content_type"], "video/mp4");
    let video_id = common::snowflake(&video_upload["id"]);
    let (status, video_moment) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("video"),
            "content": "video",
            "media": [{"file_id": video_id, "kind": "video"}],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "video create: {video_moment}");
    assert_eq!(video_moment["media"][0]["kind"], "video");
    let video_moment_id = common::snowflake(&video_moment["id"]);
    let (status, video_grants) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments/file-grants",
        Some(&alice),
        Some(json!({
            "items": [{
                "file_id": video_id,
                "context": {"kind": "moment", "moment_id": video_moment_id}
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "video grants: {video_grants}");
    let video_grant = video_grants["grants"][0]["grant"]
        .as_str()
        .expect("video grant");
    let video_content = http
        .get(format!(
            "{}/v1/files/{video_id}/content",
            common::files_base()
        ))
        .bearer_auth(&alice)
        .header("X-Syncwave-File-Grant", video_grant)
        .send()
        .await
        .expect("video content request");
    assert_eq!(
        video_content.status(),
        StatusCode::OK,
        "moment video reads through the controlled Files grant path"
    );
    assert_eq!(
        video_content
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("video/mp4"),
        "moment video keeps its safe MIME type for controlled playback"
    );

    let (status, mixed) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("mixed"),
            "content": "mixed",
            "media": [
                {"file_id": files[0], "kind": "image"},
                {"file_id": video_id, "kind": "video"}
            ],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "mixed media: {mixed}");
    assert_eq!(mixed["error"]["code"], "invalid_request");
    let (status, two_videos) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("two-videos"),
            "content": "two videos",
            "media": [
                {"file_id": video_id, "kind": "video"},
                {"file_id": video_id, "kind": "video"}
            ],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "two videos: {two_videos}");

    let (message_status, message_file) =
        common::upload_file(&http, &alice, "message", "message.png", png_bytes(16, 16)).await;
    assert_eq!(message_status, StatusCode::CREATED);
    let message_file_id = common::snowflake(&message_file["id"]);
    let (status, unavailable) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("wrong-purpose"),
            "content": "wrong purpose",
            "media": [{"file_id": message_file_id, "kind": "image"}],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "wrong purpose: {unavailable}"
    );
    assert_eq!(unavailable["error"]["code"], "file_unavailable");
}

#[tokio::test]
async fn collaboration_internal_friend_endpoints_are_social_caller_only() {
    let http = http();
    let (alice_id, alice) = register_user(&http, "socialc").await;
    let (bob_id, _bob) = register_user(&http, "socialc").await;
    let (_carol_id, _carol) = register_user(&http, "socialc").await;
    common::make_friends(&http, &alice, &_bob, bob_id).await;
    let social_token = common::required("SYNCWAVE_TEST_SOCIAL_COLLABORATION_SERVICE_TOKEN");
    let (status, snapshot) = call(
        &http,
        &common::collaboration_base(),
        Method::POST,
        "/internal/v1/relationships/friend-snapshot",
        Some(&social_token),
        Some(json!({"user_id": alice_id})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "friend snapshot: {snapshot}");
    assert!(snapshot["friend_ids"]
        .as_array()
        .unwrap()
        .iter()
        .any(|id| common::snowflake(id) == bob_id));
    assert!(snapshot["snapshot_cursor"].is_string());

    let (status, statuses) = call(
        &http,
        &common::collaboration_base(),
        Method::POST,
        "/internal/v1/relationships/friend-status",
        Some(&social_token),
        Some(json!({"user_id": alice_id, "target_user_ids": [bob_id, _carol_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "friend status: {statuses}");
    let items = statuses["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(common::snowflake(&items[0]["user_id"]), bob_id);
    assert_eq!(items[0]["is_friend"], true);
    assert_eq!(common::snowflake(&items[1]["user_id"]), _carol_id);
    assert_eq!(items[1]["is_friend"], false);

    let (status, unauthorized) = call(
        &http,
        &common::collaboration_base(),
        Method::POST,
        "/internal/v1/relationships/friend-snapshot",
        Some(&alice),
        Some(json!({"user_id": alice_id})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "user token: {unauthorized}"
    );
    let (status, duplicate) = call(
        &http,
        &common::collaboration_base(),
        Method::POST,
        "/internal/v1/relationships/friend-status",
        Some(&social_token),
        Some(json!({"user_id": alice_id, "target_user_ids": [bob_id, bob_id]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "duplicate target: {duplicate}"
    );
}

#[tokio::test]
async fn files_worker_reconciliation_verifies_moment_refs_with_social() {
    let http = http();
    let (alice_id, alice) = register_user(&http, "socialw").await;
    let image = common::upload_moment_image(&http, &alice, png_bytes(20, 20)).await;
    let (status, created) = create_moment(
        &http,
        &alice,
        json!({
            "client_moment_id": new_client_moment_id("reconcile"),
            "content": "",
            "media": [{"file_id": image, "kind": "image"}],
            "visibility": "friends"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "moment for reconcile: {created}"
    );
    let moment_id = common::snowflake(&created["id"]);
    let files_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_FILES_POSTGRES_URL"))
        .await
        .expect("files runtime database");
    let mut confirmed = false;
    for _ in 0..60 {
        let row: Option<Option<chrono::DateTime<chrono::Utc>>> = sqlx::query_scalar(
            "SELECT confirmed_at FROM file_references \
             WHERE file_id = $1 AND ref_type = 'moment' AND ref_id = $2",
        )
        .bind(image)
        .bind(moment_id)
        .fetch_optional(&files_pool)
        .await
        .unwrap();
        if row.flatten().is_some() {
            confirmed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(confirmed);
    sqlx::query(
        "DELETE FROM file_references WHERE file_id = $1 AND ref_type = 'moment' AND ref_id = $2",
    )
    .bind(image)
    .bind(moment_id)
    .execute(&files_pool)
    .await
    .expect("test fixture removes confirmed reference");
    let social_token = common::required("SYNCWAVE_TEST_SOCIAL_FILES_SERVICE_TOKEN");
    let (status, reserved) = call(
        &http,
        &common::files_base(),
        Method::POST,
        "/internal/v1/files/references/reserve",
        Some(&social_token),
        Some(json!({
            "ref_type": "moment",
            "ref_id": moment_id,
            "scope_id": null,
            "ref_version": 1,
            "actor_user_id": alice_id,
            "items": [{"file_id": image, "use": "image", "use_basis": "owner"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "re-reserve unconfirmed: {reserved}");
    let mut reconciled = false;
    for _ in 0..60 {
        let row: Option<Option<chrono::DateTime<chrono::Utc>>> = sqlx::query_scalar(
            "SELECT confirmed_at FROM file_references \
             WHERE file_id = $1 AND ref_type = 'moment' AND ref_id = $2",
        )
        .bind(image)
        .bind(moment_id)
        .fetch_optional(&files_pool)
        .await
        .unwrap();
        if row.flatten().is_some() {
            reconciled = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        reconciled,
        "Files Worker uses Social internal verify to confirm an unconfirmed moment ref"
    );

    // A ref for a nonexistent moment is inactive and must be released.
    let fake_moment =
        syncwave_platform::id::IdGenerator::new(syncwave_platform::id::IdNamespace::Test, 991)
            .unwrap()
            .next()
            .unwrap();
    let (status, reserved) = call(
        &http,
        &common::files_base(),
        Method::POST,
        "/internal/v1/files/references/reserve",
        Some(&social_token),
        Some(json!({
            "ref_type": "moment",
            "ref_id": fake_moment,
            "scope_id": null,
            "ref_version": 1,
            "actor_user_id": alice_id,
            "items": [{"file_id": image, "use": "image", "use_basis": "owner"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reserve inactive: {reserved}");
    let mut released = false;
    for _ in 0..60 {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file_references \
             WHERE file_id = $1 AND ref_type = 'moment' AND ref_id = $2",
        )
        .bind(image)
        .bind(fake_moment)
        .fetch_one(&files_pool)
        .await
        .unwrap();
        if count == 0 {
            released = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        released,
        "Files Worker releases an inactive Social moment ref"
    );
}

#[tokio::test]
async fn concurrent_same_idempotency_key_creates_only_one_moment() {
    let http = http();
    let (alice_id, alice) = register_user(&http, "sociali").await;
    let client_moment_id = new_client_moment_id("concurrent");
    let body = json!({
        "client_moment_id": client_moment_id.clone(),
        "content": "concurrent publish",
        "media": [],
        "visibility": "friends"
    });
    let (left, right) = tokio::join!(
        create_moment(&http, &alice, body.clone()),
        create_moment(&http, &alice, body)
    );
    let statuses = [left.0, right.0];
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::CREATED)
            .count(),
        1,
        "exactly one concurrent request creates: {left:?} {right:?}"
    );
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::OK)
            .count(),
        1,
        "the loser replays the committed moment: {left:?} {right:?}"
    );
    assert_eq!(left.1["id"], right.1["id"]);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM moments WHERE author_id = $1 AND client_moment_id = $2",
    )
    .bind(alice_id)
    .bind(&client_moment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
}
