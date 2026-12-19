#![cfg(feature = "integration")]

mod common;

use common::{call, http, png_bytes, register_user, social_base};
use reqwest::{Method, StatusCode};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use syncwave_platform::id::SnowflakeId;

type Samples = Arc<Mutex<Vec<(String, Duration, bool)>>>;

#[derive(Clone)]
struct AUser {
    id: SnowflakeId,
    token: String,
    moment: SnowflakeId,
    root: SnowflakeId,
    cover: SnowflakeId,
    privacy_target: SnowflakeId,
}

fn percentile(sorted: &[Duration], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() as f64 * fraction).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[index].as_secs_f64() * 1000.0
}

async fn timed(
    samples: &Samples,
    name: &'static str,
    future: impl std::future::Future<Output = (StatusCode, serde_json::Value)>,
) -> (StatusCode, serde_json::Value) {
    let started = Instant::now();
    let result = future.await;
    samples.lock().expect("samples lock").push((
        name.to_string(),
        started.elapsed(),
        result.0.is_success(),
    ));
    result
}

async fn seed_friendships(pool: &sqlx::PgPool, user_id: SnowflakeId) {
    let mut friend_ids: Vec<SnowflakeId> = (0..500)
        .map(|index| SnowflakeId::from_raw(2_000_000_000 + index).unwrap())
        .collect();
    friend_ids.push(SnowflakeId::from_raw(2_000_009_999).unwrap());
    sqlx::query(
        "INSERT INTO friendships (user_low, user_high, created_at) \
         SELECT LEAST($1, f), GREATEST($1, f), now() FROM unnest($2::bigint[]) AS f \
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(&friend_ids)
    .execute(pool)
    .await
    .expect("seed real Collaboration friendships");
}

async fn setup_a_users(http: &reqwest::Client, count: usize) -> Vec<AUser> {
    let collab_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required(
            "SYNCWAVE_TEST_SOCIAL_COLLABORATION_POSTGRES_URL",
        ))
        .await
        .expect("collaboration runtime database");
    let mut users = Vec::new();
    for _ in 0..count {
        let (id, token) = register_user(http, "perfa").await;
        seed_friendships(&collab_pool, id).await;
        let (status, moment) = call(
            http,
            &social_base(),
            Method::POST,
            "/v1/moments",
            Some(&token),
            Some(json!({
                "client_moment_id": common::unique("perf-a-moment"),
                "content": "perf A independent moment",
                "media": [],
                "visibility": "friends"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "A target create: {moment}");
        let moment_id = common::snowflake(&moment["id"]);
        let (status, root) = call(
            http,
            &social_base(),
            Method::POST,
            &format!("/v1/moments/{moment_id}/comments"),
            Some(&token),
            Some(json!({"content": common::unique("perf-a-root")})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "A root create: {root}");
        let cover = common::upload_moment_image(http, &token, png_bytes(40, 24)).await;
        users.push(AUser {
            id,
            token,
            moment: moment_id,
            root: common::snowflake(&root["id"]),
            cover,
            privacy_target: SnowflakeId::from_raw(2_000_009_999).unwrap(),
        });
    }
    users
}

async fn run_a(
    http: &reqwest::Client,
    users: &[AUser],
    worker: usize,
    index: usize,
    samples: &Samples,
) -> Result<(), String> {
    let user = &users[(worker + index) % users.len()];
    let token = &user.token;
    let base = social_base();
    let moment = user.moment;
    match index % 15 {
        0 => {
            let (status, body) = timed(
                samples,
                "a_feed",
                call(
                    http,
                    &base,
                    Method::GET,
                    "/v1/moments/feed?limit=20",
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A feed: {status} {body}"));
            }
        }
        1 => {
            let (status, body) = timed(
                samples,
                "a_user_moments",
                call(
                    http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/users/{}?limit=20", user.id),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A user moments: {status} {body}"));
            }
        }
        2 => {
            let (status, body) = timed(
                samples,
                "a_detail",
                call(
                    http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/{moment}"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A detail: {status} {body}"));
            }
        }
        3 => {
            let (status, body) = timed(
                samples,
                "a_likes_list",
                call(
                    http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/{moment}/likes?limit=50"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A likes list: {status} {body}"));
            }
        }
        4 => {
            let (status, body) = timed(
                samples,
                "a_comments_list",
                call(
                    http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/{moment}/comments?limit=20"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A comments list: {status} {body}"));
            }
        }
        5 => {
            let (status, body) = timed(
                samples,
                "a_replies_list",
                call(
                    http,
                    &base,
                    Method::GET,
                    &format!(
                        "/v1/moments/{moment}/comments/{}/replies?limit=50",
                        user.root
                    ),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A replies list: {status} {body}"));
            }
        }
        6 => {
            let (status, body) = timed(
                samples,
                "a_like",
                call(
                    http,
                    &base,
                    Method::PUT,
                    &format!("/v1/moments/{moment}/like"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A like: {status} {body}"));
            }
        }
        7 => {
            let (status, body) = timed(
                samples,
                "a_unlike",
                call(
                    http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{moment}/like"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A unlike: {status} {body}"));
            }
        }
        8 => {
            let (status, body) = timed(
                samples,
                "a_privacy_get",
                call(
                    http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/privacy/{}", user.privacy_target),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A privacy get: {status} {body}"));
            }
        }
        9 => {
            let (status, body) = timed(
                samples,
                "a_privacy_put",
                call(
                    http,
                    &base,
                    Method::PUT,
                    &format!("/v1/moments/privacy/{}", user.privacy_target),
                    Some(token),
                    Some(json!({
                        "hide_their_moments": index.is_multiple_of(2),
                        "hide_my_moments": !index.is_multiple_of(2)
                    })),
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A privacy put: {status} {body}"));
            }
        }
        10 => {
            let (status, created) = timed(
                samples,
                "a_comment_create",
                call(
                    http,
                    &base,
                    Method::POST,
                    &format!("/v1/moments/{moment}/comments"),
                    Some(token),
                    Some(json!({"content": format!("perf A comment {index}")})),
                ),
            )
            .await;
            if status != StatusCode::CREATED {
                return Err(format!("A comment create: {status} {created}"));
            }
            let id = created["id"].as_str().ok_or("A comment missing id")?;
            let (status, body) = timed(
                samples,
                "a_comment_delete",
                call(
                    http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{moment}/comments/{id}"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::NO_CONTENT {
                return Err(format!("A comment delete: {status} {body}"));
            }
        }
        11 => {
            let (status, created) = timed(
                samples,
                "a_create_temp",
                call(
                    http,
                    &base,
                    Method::POST,
                    "/v1/moments",
                    Some(token),
                    Some(json!({
                        "client_moment_id": common::unique("perf-a-temp"),
                        "content": "perf A temp moment",
                        "media": [],
                        "visibility": "friends"
                    })),
                ),
            )
            .await;
            if status != StatusCode::CREATED {
                return Err(format!("A create temp: {status} {created}"));
            }
            let id = created["id"].as_str().ok_or("A moment missing id")?;
            let (status, body) = timed(
                samples,
                "a_delete_moment",
                call(
                    http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{id}"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::NO_CONTENT {
                return Err(format!("A delete moment: {status} {body}"));
            }
        }
        12 => {
            let (status, body) = timed(
                samples,
                "a_cover_put",
                call(
                    http,
                    &base,
                    Method::PUT,
                    "/v1/moments/cover",
                    Some(token),
                    Some(json!({"file_id": user.cover})),
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("A cover put: {status} {body}"));
            }
        }
        13 => {
            let (status, body) = timed(
                samples,
                "a_cover_clear",
                call(
                    http,
                    &base,
                    Method::DELETE,
                    "/v1/moments/cover",
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::NO_CONTENT {
                return Err(format!("A cover clear: {status} {body}"));
            }
        }
        14 => {
            let (status, created) = timed(
                samples,
                "a_reply_create",
                call(
                    http,
                    &base,
                    Method::POST,
                    &format!("/v1/moments/{moment}/comments"),
                    Some(token),
                    Some(json!({
                        "content": format!("perf A reply {index}"),
                        "reply_to_comment_id": user.root
                    })),
                ),
            )
            .await;
            if status != StatusCode::CREATED {
                return Err(format!("A reply create: {status} {created}"));
            }
            let id = created["id"].as_str().ok_or("A reply missing id")?;
            let (status, body) = timed(
                samples,
                "a_reply_delete",
                call(
                    http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{moment}/comments/{id}"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::NO_CONTENT {
                return Err(format!("A reply delete: {status} {body}"));
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn print_summary(
    prefix: &str,
    concurrency: usize,
    results: &[(String, Duration, bool)],
    failures: usize,
    wall_ms: f64,
) {
    let mut by_name: HashMap<&str, Vec<Duration>> = HashMap::new();
    let mut all = Vec::new();
    let mut total = 0usize;
    for (name, duration, ok) in results {
        total += 1;
        if *ok {
            by_name.entry(name.as_str()).or_default().push(*duration);
            all.push(*duration);
        }
    }
    all.sort();
    println!(
        "PERF {prefix} concurrency={concurrency} samples={total} ok={} failed={failures} wall_ms={wall_ms:.1} p50_ms={:.2} p95_ms={:.2} p99_ms={:.2}",
        total - failures,
        percentile(&all, 0.50),
        percentile(&all, 0.95),
        percentile(&all, 0.99)
    );
    let mut names: Vec<_> = by_name.keys().copied().collect();
    names.sort();
    for name in names {
        let mut durations = by_name.remove(name).unwrap_or_default();
        durations.sort();
        println!(
            "PERF_OP {prefix} concurrency={concurrency} op={name} samples={} p50_ms={:.2} p95_ms={:.2} p99_ms={:.2}",
            durations.len(),
            percentile(&durations, 0.50),
            percentile(&durations, 0.95),
            percentile(&durations, 0.99)
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "explicit real-dependency A-class performance run required"]
async fn a_class_independent_users_and_moments_under_1_5_10() {
    let http = http();
    let users = Arc::new(setup_a_users(&http, 10).await);
    for concurrency in [1usize, 5, 10] {
        let samples: Samples = Arc::new(Mutex::new(Vec::new()));
        let next = Arc::new(AtomicUsize::new(0));
        let started = Instant::now();
        let mut handles = Vec::new();
        for worker in 0..concurrency {
            let http = http.clone();
            let samples = samples.clone();
            let next = next.clone();
            let users = users.clone();
            handles.push(tokio::spawn(async move {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= 1000 {
                        break;
                    }
                    if let Err(error) = run_a(&http, &users, worker, index, &samples).await {
                        samples.lock().unwrap().push((
                            format!("ERROR:{error}"),
                            Duration::ZERO,
                            false,
                        ));
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }));
        }
        for handle in handles {
            handle.await.expect("A performance worker");
        }
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        let results = samples.lock().unwrap().clone();
        let failures = results.iter().filter(|(_, _, ok)| !ok).count();
        let total = results.len();
        print_summary("A", concurrency, &results, failures, wall_ms);
        assert_eq!(
            failures, 0,
            "A no failed samples at concurrency {concurrency}"
        );
        assert!(total >= 1000, "A at least 1000 samples (got {total})");
    }
}

struct BContext {
    users: Vec<AUser>,
    hot: SnowflakeId,
}

async fn setup_b_with_users(http: &reqwest::Client, users: Vec<AUser>) -> BContext {
    let owner_id = users[0].id;
    let owner_token = users[0].token.clone();
    for user in users.iter().skip(1) {
        common::make_friends(http, &user.token, &owner_token, owner_id).await;
    }
    let (status, hot) = call(
        http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(&owner_token),
        Some(json!({
            "client_moment_id": common::unique("perf-b-hot"),
            "content": "perf B hot moment",
            "media": [],
            "visibility": "friends"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "B hot moment: {hot}");
    BContext {
        users,
        hot: common::snowflake(&hot["id"]),
    }
}

async fn setup_b(http: &reqwest::Client) -> BContext {
    let users = setup_a_users(http, 10).await;
    setup_b_with_users(http, users).await
}

async fn run_b(
    http: &reqwest::Client,
    ctx: &BContext,
    worker: usize,
    index: usize,
    samples: &Samples,
) -> Result<(), String> {
    let user = &ctx.users[(worker + index) % ctx.users.len()];
    let token = &user.token;
    let base = social_base();
    match index % 4 {
        0 => {
            let (status, body) = timed(
                samples,
                "b_like_hot",
                call(
                    http,
                    &base,
                    Method::PUT,
                    &format!("/v1/moments/{}/like", ctx.hot),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("B like: {status} {body}"));
            }
        }
        1 => {
            let (status, body) = timed(
                samples,
                "b_unlike_hot",
                call(
                    http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{}/like", ctx.hot),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("B unlike: {status} {body}"));
            }
        }
        2 | 3 => {
            let (status, created) = timed(
                samples,
                "b_comment_create_hot",
                call(
                    http,
                    &base,
                    Method::POST,
                    &format!("/v1/moments/{}/comments", ctx.hot),
                    Some(token),
                    Some(json!({"content": format!("perf B hot comment {index}")})),
                ),
            )
            .await;
            if status != StatusCode::CREATED {
                return Err(format!("B comment create: {status} {created}"));
            }
            let id = created["id"].as_str().ok_or("B comment missing id")?;
            let (status, body) = timed(
                samples,
                "b_comment_delete_hot",
                call(
                    http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{}/comments/{id}", ctx.hot),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::NO_CONTENT {
                return Err(format!("B comment delete: {status} {body}"));
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "explicit real-dependency B-class performance run required"]
async fn b_class_single_hot_moment_under_1_5_10() {
    let http = http();
    let ctx = Arc::new(setup_b(&http).await);
    for concurrency in [1usize, 5, 10] {
        let samples: Samples = Arc::new(Mutex::new(Vec::new()));
        let next = Arc::new(AtomicUsize::new(0));
        let started = Instant::now();
        let mut handles = Vec::new();
        for worker in 0..concurrency {
            let http = http.clone();
            let samples = samples.clone();
            let next = next.clone();
            let ctx = ctx.clone();
            handles.push(tokio::spawn(async move {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= 1000 {
                        break;
                    }
                    if let Err(error) = run_b(&http, &ctx, worker, index, &samples).await {
                        samples.lock().unwrap().push((
                            format!("ERROR:{error}"),
                            Duration::ZERO,
                            false,
                        ));
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }));
        }
        for handle in handles {
            handle.await.expect("B performance worker");
        }
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        let results = samples.lock().unwrap().clone();
        let failures = results.iter().filter(|(_, _, ok)| !ok).count();
        let total = results.len();
        print_summary("B", concurrency, &results, failures, wall_ms);
        assert_eq!(
            failures, 0,
            "B no failed samples at concurrency {concurrency}"
        );
        assert!(total >= 1000, "B at least 1000 samples (got {total})");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "explicit real-dependency A/B soak required"]
async fn soak_a_and_b_under_concurrency_10() {
    let soak_seconds: u64 = std::env::var("SOCIAL_PERF_SOAK_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(600);
    let http = http();
    let a_users = Arc::new(setup_a_users(&http, 10).await);
    let b_ctx = Arc::new(setup_b_with_users(&http, (*a_users).clone()).await);
    let samples: Samples = Arc::new(Mutex::new(Vec::new()));
    let next = Arc::new(AtomicUsize::new(0));
    let deadline = Instant::now() + Duration::from_secs(soak_seconds);
    let started = Instant::now();
    let mut handles = Vec::new();
    for worker in 0..10usize {
        let http = http.clone();
        let a_users = a_users.clone();
        let b_ctx = b_ctx.clone();
        let samples = samples.clone();
        let next = next.clone();
        handles.push(tokio::spawn(async move {
            while Instant::now() < deadline {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let result = if index.is_multiple_of(2) {
                    run_a(&http, &a_users, worker, index, &samples).await
                } else {
                    run_b(&http, &b_ctx, worker, index, &samples).await
                };
                if let Err(error) = result {
                    samples
                        .lock()
                        .unwrap()
                        .push((format!("ERROR:{error}"), Duration::ZERO, false));
                    break;
                }
                tokio::task::yield_now().await;
            }
        }));
    }
    for handle in handles {
        handle.await.expect("soak worker");
    }
    let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
    let results = samples.lock().unwrap().clone();
    let failures = results.iter().filter(|(_, _, ok)| !ok).count();
    let total = results.len();
    print_summary("SOAK", 10, &results, failures, wall_ms);
    println!(
        "SOAK_RESULT seconds={soak_seconds} samples={total} ok={} failed={failures}",
        total - failures
    );
    assert_eq!(failures, 0, "soak had failed samples");
    assert!(
        total >= 1000,
        "soak expected sustained samples (got {total})"
    );

    tokio::time::sleep(Duration::from_secs(2)).await;
    let (status, feed) = call(
        &http,
        &social_base(),
        Method::GET,
        "/v1/moments/feed?limit=20",
        Some(&a_users[0].token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "post-soak feed recovery: {feed}");
    println!("SOAK_RECOVERY feed_status={status}");
}
