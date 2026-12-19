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

fn percentile(sorted: &[Duration], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() as f64 * fraction).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[index].as_secs_f64() * 1000.0
}

fn push_sample(samples: &Samples, name: &'static str, started: Instant, ok: bool) {
    samples
        .lock()
        .expect("samples lock")
        .push((name.to_string(), started.elapsed(), ok));
}

async fn wait_moment_media_ready(
    moment: SnowflakeId,
    files: &[SnowflakeId],
    social_pool: &sqlx::PgPool,
    files_pool: &sqlx::PgPool,
) {
    for file in files {
        let mut published = false;
        for _ in 0..120 {
            let status: Option<String> = sqlx::query_scalar(
                "SELECT status FROM outbox_events \
                 WHERE event_type = 'file.reference.confirmed' AND aggregate_id = $1 \
                 ORDER BY id DESC LIMIT 1",
            )
            .bind(moment)
            .fetch_optional(social_pool)
            .await
            .expect("outbox status query");
            if status.as_deref() == Some("published") {
                published = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert!(published, "Social outbox published media confirmation");

        let mut confirmed = false;
        for _ in 0..120 {
            let confirmed_at: Option<Option<chrono::DateTime<chrono::Utc>>> = sqlx::query_scalar(
                "SELECT confirmed_at FROM file_references \
                 WHERE file_id = $1 AND ref_type = 'moment' AND ref_id = $2",
            )
            .bind(file)
            .bind(moment)
            .fetch_optional(files_pool)
            .await
            .expect("files reference query");
            if confirmed_at.flatten().is_some() {
                confirmed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert!(confirmed, "Files worker confirmed media reference");
    }
}

struct MediaContext {
    owner_token: String,
    friend_token: String,
    media: Vec<(SnowflakeId, SnowflakeId)>,
}

async fn setup_media(http: &reqwest::Client) -> (MediaContext, usize) {
    let (_owner_id, owner_token) = register_user(http, "perfmedia").await;
    let (friend_id, friend_token) = register_user(http, "perfmedia").await;
    common::make_friends(http, &owner_token, &friend_token, friend_id).await;
    let social_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");
    let files_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_FILES_POSTGRES_URL"))
        .await
        .expect("files runtime database");
    let payload = png_bytes(512, 512);
    let bytes = payload.len();
    let mut media = Vec::new();
    for _ in 0..10 {
        let image = common::upload_moment_image(http, &owner_token, payload.clone()).await;
        let (status, created) = call(
            http,
            &social_base(),
            Method::POST,
            "/v1/moments",
            Some(&owner_token),
            Some(json!({
                "client_moment_id": common::unique("perf-media-moment"),
                "content": "perf media moment",
                "media": [{"file_id": image, "kind": "image"}],
                "visibility": "friends"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "media moment: {created}");
        let moment = common::snowflake(&created["id"]);
        wait_moment_media_ready(moment, &[image], &social_pool, &files_pool).await;
        media.push((image, moment));
    }
    let nine_files: Vec<SnowflakeId> = {
        let mut files = Vec::new();
        for _ in 0..9 {
            files.push(common::upload_moment_image(http, &owner_token, payload.clone()).await);
        }
        files
    };
    let nine_media: Vec<serde_json::Value> = nine_files
        .iter()
        .map(|file_id| json!({"file_id": file_id, "kind": "image"}))
        .collect();
    let (status, nine_created) = call(
        http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(&owner_token),
        Some(json!({
            "client_moment_id": common::unique("perf-media-nine"),
            "content": "perf nine image moment",
            "media": nine_media,
            "visibility": "friends"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "nine media moment: {nine_created}"
    );
    let nine_moment = common::snowflake(&nine_created["id"]);
    wait_moment_media_ready(nine_moment, &nine_files, &social_pool, &files_pool).await;
    for file_id in nine_files {
        media.push((file_id, nine_moment));
    }
    let video_bytes = vec![
        0, 0, 0, 24, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm', 0, 0, 0, 0, b'i', b's', b'o',
        b'm',
    ];
    let (status, video_upload) =
        common::upload_file(http, &owner_token, "moment", "clip.mp4", video_bytes).await;
    assert_eq!(status, StatusCode::CREATED, "video upload: {video_upload}");
    let video_id = common::snowflake(&video_upload["id"]);
    let (status, video_created) = call(
        http,
        &social_base(),
        Method::POST,
        "/v1/moments",
        Some(&owner_token),
        Some(json!({
            "client_moment_id": common::unique("perf-media-video"),
            "content": "perf video moment",
            "media": [{"file_id": video_id, "kind": "video"}],
            "visibility": "friends"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "video moment: {video_created}");
    let video_moment = common::snowflake(&video_created["id"]);
    wait_moment_media_ready(video_moment, &[video_id], &social_pool, &files_pool).await;
    media.push((video_id, video_moment));
    (
        MediaContext {
            owner_token,
            friend_token,
            media,
        },
        bytes,
    )
}

async fn run_media(
    http: &reqwest::Client,
    ctx: &MediaContext,
    worker: usize,
    index: usize,
    samples: &Samples,
    payload: &[u8],
) -> Result<(), String> {
    match index % 3 {
        0 => {
            let started = Instant::now();
            let (status, body) = common::upload_file(
                http,
                &ctx.owner_token,
                "moment",
                "perf-media.png",
                payload.to_vec(),
            )
            .await;
            push_sample(
                samples,
                "media_upload",
                started,
                status == StatusCode::CREATED,
            );
            if status != StatusCode::CREATED {
                return Err(format!("media upload: {status} {body}"));
            }
        }
        1 => {
            let (image, moment) = ctx.media[(worker + index) % ctx.media.len()];
            let started = Instant::now();
            let (status, body) = call(
                http,
                &social_base(),
                Method::POST,
                "/v1/moments/file-grants",
                Some(&ctx.friend_token),
                Some(json!({
                    "items": [{
                        "file_id": image,
                        "context": {"kind": "moment", "moment_id": moment}
                    }]
                })),
            )
            .await;
            let ok = status == StatusCode::OK
                && body["grants"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty());
            push_sample(samples, "media_grant", started, ok);
            if !ok {
                return Err(format!("media grant: {status} {body}"));
            }
        }
        _ => {
            let (image, moment) = ctx.media[(worker + index) % ctx.media.len()];
            let (status, grants) = call(
                http,
                &social_base(),
                Method::POST,
                "/v1/moments/file-grants",
                Some(&ctx.friend_token),
                Some(json!({
                    "items": [{
                        "file_id": image,
                        "context": {"kind": "moment", "moment_id": moment}
                    }]
                })),
            )
            .await;
            if status != StatusCode::OK {
                return Err(format!("media grant before read: {status} {grants}"));
            }
            let grant = grants["grants"][0]["grant"]
                .as_str()
                .ok_or("media grant missing token")?;
            let started = Instant::now();
            let response = http
                .get(format!("{}/v1/files/{image}/content", common::files_base()))
                .bearer_auth(&ctx.friend_token)
                .header("X-Syncwave-File-Grant", grant)
                .send()
                .await
                .map_err(|error| format!("media content request: {error}"))?;
            let content_status = response.status();
            let bytes = response.bytes().await.unwrap_or_default();
            push_sample(
                samples,
                "media_content_read",
                started,
                content_status == StatusCode::OK && !bytes.is_empty(),
            );
            if content_status != StatusCode::OK || bytes.is_empty() {
                return Err(format!("media content read: {content_status}"));
            }
        }
    }
    Ok(())
}

fn print_summary(
    concurrency: usize,
    results: &[(String, Duration, bool)],
    failures: usize,
    wall_ms: f64,
    payload_bytes: usize,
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
        "PERF MEDIA concurrency={concurrency} samples={total} ok={} failed={failures} wall_ms={wall_ms:.1} p50_ms={:.2} p95_ms={:.2} p99_ms={:.2} upload_png_bytes={payload_bytes}",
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
            "PERF_MEDIA_OP concurrency={concurrency} op={name} samples={} p50_ms={:.2} p95_ms={:.2} p99_ms={:.2}",
            durations.len(),
            percentile(&durations, 0.50),
            percentile(&durations, 0.95),
            percentile(&durations, 0.99)
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "explicit real-dependency media/Files performance run required"]
async fn media_upload_grant_and_content_under_1_5_10() {
    let http = http();
    let (ctx, payload_bytes) = setup_media(&http).await;
    let ctx = Arc::new(ctx);
    let payload = Arc::new(png_bytes(512, 512));
    for concurrency in [1usize, 5, 10] {
        let samples: Samples = Arc::new(Mutex::new(Vec::new()));
        let next = Arc::new(AtomicUsize::new(0));
        let started = Instant::now();
        let mut handles = Vec::new();
        for worker in 0..concurrency {
            let http = http.clone();
            let ctx = ctx.clone();
            let payload = payload.clone();
            let samples = samples.clone();
            let next = next.clone();
            handles.push(tokio::spawn(async move {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= 1000 {
                        break;
                    }
                    if let Err(error) =
                        run_media(&http, &ctx, worker, index, &samples, &payload).await
                    {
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
            handle.await.expect("media performance worker");
        }
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        let results = samples.lock().unwrap().clone();
        let failures = results.iter().filter(|(_, _, ok)| !ok).count();
        let total = results.len();
        print_summary(concurrency, &results, failures, wall_ms, payload_bytes);
        assert_eq!(
            failures, 0,
            "media no failed samples at concurrency {concurrency}"
        );
        assert!(total >= 1000, "media at least 1000 samples (got {total})");
    }
}
