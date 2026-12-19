#![cfg(feature = "integration")]

mod common;

use common::{call, http, register_user, social_base};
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

#[derive(Clone)]
struct PerfContext {
    http: reqwest::Client,
    token: String,
    user_id: SnowflakeId,
    target_moment: SnowflakeId,
    root_comment: SnowflakeId,
    privacy_target: SnowflakeId,
    level: usize,
}

type Samples = Arc<Mutex<Vec<(String, Duration, bool)>>>;

async fn timed(
    samples: &Samples,
    name: &'static str,
    future: impl std::future::Future<Output = (StatusCode, serde_json::Value)>,
) -> (StatusCode, serde_json::Value) {
    let started = Instant::now();
    let result = future.await;
    let elapsed = started.elapsed();
    samples
        .lock()
        .expect("samples lock")
        .push((name.to_string(), elapsed, result.0.is_success()));
    result
}

async fn run_operation(ctx: &PerfContext, samples: &Samples, index: usize) -> Result<(), String> {
    let token = &ctx.token;
    let base = social_base();
    let moment = ctx.target_moment;
    let target_author = ctx.user_id;
    match index % 14 {
        0 => {
            let (status, body) = timed(
                samples,
                "feed",
                call(
                    &ctx.http,
                    &base,
                    Method::GET,
                    "/v1/moments/feed?limit=20",
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("feed: {status} {body}"));
            }
        }
        1 => {
            let (status, body) = timed(
                samples,
                "user_moments",
                call(
                    &ctx.http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/users/{target_author}?limit=20"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("user moments: {status} {body}"));
            }
        }
        2 => {
            let (status, body) = timed(
                samples,
                "detail",
                call(
                    &ctx.http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/{moment}"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("detail: {status} {body}"));
            }
        }
        3 => {
            let (status, body) = timed(
                samples,
                "likes_list",
                call(
                    &ctx.http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/{moment}/likes?limit=50"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("likes list: {status} {body}"));
            }
        }
        4 => {
            let (status, body) = timed(
                samples,
                "comments_list",
                call(
                    &ctx.http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/{moment}/comments?limit=20"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("comments list: {status} {body}"));
            }
        }
        5 => {
            let (status, body) = timed(
                samples,
                "replies_list",
                call(
                    &ctx.http,
                    &base,
                    Method::GET,
                    &format!(
                        "/v1/moments/{moment}/comments/{}/replies?limit=50",
                        ctx.root_comment
                    ),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("replies list: {status} {body}"));
            }
        }
        6 => {
            let (status, body) = timed(
                samples,
                "like",
                call(
                    &ctx.http,
                    &base,
                    Method::PUT,
                    &format!("/v1/moments/{moment}/like"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("like: {status} {body}"));
            }
        }
        7 => {
            let (status, body) = timed(
                samples,
                "unlike",
                call(
                    &ctx.http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{moment}/like"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("unlike: {status} {body}"));
            }
        }
        8 => {
            let (status, body) = timed(
                samples,
                "comment_create",
                call(
                    &ctx.http,
                    &base,
                    Method::POST,
                    &format!("/v1/moments/{moment}/comments"),
                    Some(token),
                    Some(json!({"content": format!("perf comment {index}")})),
                ),
            )
            .await;
            if status != StatusCode::CREATED {
                return Err(format!("comment create: {status} {body}"));
            }
        }
        9 => {
            let (status, body) = timed(
                samples,
                "privacy_get",
                call(
                    &ctx.http,
                    &base,
                    Method::GET,
                    &format!("/v1/moments/privacy/{}", ctx.privacy_target),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("privacy get: {status} {body}"));
            }
        }
        10 => {
            let (status, body) = timed(
                samples,
                "privacy_put",
                call(
                    &ctx.http,
                    &base,
                    Method::PUT,
                    &format!("/v1/moments/privacy/{}", ctx.privacy_target),
                    Some(token),
                    Some(json!({
                        "hide_their_moments": index.is_multiple_of(2),
                        "hide_my_moments": !index.is_multiple_of(2)
                    })),
                ),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("privacy put: {status} {body}"));
            }
        }
        11 => {
            let (status, body) = timed(
                samples,
                "cover_clear",
                call(
                    &ctx.http,
                    &base,
                    Method::DELETE,
                    "/v1/moments/cover",
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::NO_CONTENT {
                return Err(format!("cover clear: {status} {body}"));
            }
        }
        12 => {
            let client_id = format!("perf{}-cm{index}", ctx.level);
            let (status, created) = timed(
                samples,
                "create_temp",
                call(
                    &ctx.http,
                    &base,
                    Method::POST,
                    "/v1/moments",
                    Some(token),
                    Some(json!({
                        "client_moment_id": client_id,
                        "content": "perf temp moment",
                        "media": [],
                        "visibility": "friends"
                    })),
                ),
            )
            .await;
            if status != StatusCode::CREATED {
                return Err(format!("create temp: {status} {created}"));
            }
            let id = created["id"].as_str().ok_or("create temp missing id")?;
            let (status, body) = timed(
                samples,
                "delete_moment",
                call(
                    &ctx.http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{id}"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::NO_CONTENT {
                return Err(format!("delete moment: {status} {body}"));
            }
        }
        13 => {
            let (status, created) = timed(
                samples,
                "comment_create_temp",
                call(
                    &ctx.http,
                    &base,
                    Method::POST,
                    &format!("/v1/moments/{moment}/comments"),
                    Some(token),
                    Some(json!({"content": format!("perf delete comment {index}")})),
                ),
            )
            .await;
            if status != StatusCode::CREATED {
                return Err(format!("create temp comment: {status} {created}"));
            }
            let id = created["id"]
                .as_str()
                .ok_or("create temp comment missing id")?;
            let (status, body) = timed(
                samples,
                "comment_delete",
                call(
                    &ctx.http,
                    &base,
                    Method::DELETE,
                    &format!("/v1/moments/{moment}/comments/{id}"),
                    Some(token),
                    None,
                ),
            )
            .await;
            if status != StatusCode::NO_CONTENT {
                return Err(format!("delete comment: {status} {body}"));
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn percentile(sorted: &[Duration], percentile: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() as f64 * percentile).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[index].as_secs_f64() * 1000.0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "explicit real-dependency performance run required"]
async fn core_moments_api_latency_under_1_5_10_concurrency() {
    let http = http();
    let (user_id, token) = register_user(&http, "perf").await;
    let collab_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required(
            "SYNCWAVE_TEST_SOCIAL_COLLABORATION_POSTGRES_URL",
        ))
        .await
        .expect("collaboration runtime database");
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
    .execute(&collab_pool)
    .await
    .expect("seed real Collaboration friendships for the 500-friend fixture");
    let (feed_status, feed) = call(
        &http,
        &social_base(),
        Method::GET,
        "/v1/moments/feed?limit=20",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(feed_status, StatusCode::OK, "500-friend feed: {feed}");
    assert!(
        !feed["items"].as_array().expect("feed items").is_empty(),
        "the 500-friend fixture must have visible seeded moments"
    );

    let (status, target) = call(
        &http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(&token),
        Some(json!({
            "client_moment_id": common::unique("perftarget"),
            "content": "perf target moment",
            "media": [],
            "visibility": "friends"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "perf target create: {target}");
    let target_moment = common::snowflake(&target["id"]);
    let (status, root) = call(
        &http,
        &social_base(),
        Method::POST,
        &format!("/v1/moments/{target_moment}/comments"),
        Some(&token),
        Some(json!({"content": "perf root comment"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "perf root comment: {root}");
    let root_comment = common::snowflake(&root["id"]);
    let privacy_target = SnowflakeId::from_raw(2_000_009_999).unwrap();

    for concurrency in [1usize, 5, 10] {
        let samples: Samples = Arc::new(Mutex::new(Vec::new()));
        let next = Arc::new(AtomicUsize::new(0));
        let context = Arc::new(PerfContext {
            http: http.clone(),
            token: token.clone(),
            user_id,
            target_moment,
            root_comment,
            privacy_target,
            level: concurrency,
        });
        let started = Instant::now();
        let mut handles = Vec::new();
        for _ in 0..concurrency {
            let context = context.clone();
            let samples = samples.clone();
            let next = next.clone();
            handles.push(tokio::spawn(async move {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= 1000 {
                        break;
                    }
                    if let Err(error) = run_operation(&context, &samples, index).await {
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
            handle.await.expect("performance worker");
        }
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        let samples = samples.lock().unwrap();
        let results: Vec<_> = samples.clone();
        let mut by_name: HashMap<&str, Vec<Duration>> = HashMap::new();
        let mut failures = 0usize;
        let mut total = 0usize;
        let mut all = Vec::with_capacity(results.len());
        for (name, duration, ok) in &results {
            total += 1;
            if *ok {
                by_name.entry(name.as_str()).or_default().push(*duration);
                all.push(*duration);
            } else {
                failures += 1;
            }
        }
        all.sort();
        println!(
            "PERF concurrency={concurrency} samples={total} ok={} failed={failures} wall_ms={wall_ms:.1} p50_ms={:.2} p95_ms={:.2} p99_ms={:.2}",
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
                "PERF_OP concurrency={concurrency} op={name} samples={} p50_ms={:.2} p95_ms={:.2} p99_ms={:.2}",
                durations.len(),
                percentile(&durations, 0.50),
                percentile(&durations, 0.95),
                percentile(&durations, 0.99)
            );
        }
        assert_eq!(
            failures, 0,
            "no failed samples at concurrency {concurrency}"
        );
        assert!(
            total >= 1000,
            "at least 1000 core samples per concurrency level (got {total})"
        );
    }
}
