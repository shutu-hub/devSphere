#![cfg(feature = "integration")]

mod common;

use common::{call, http, register_user, social_base};
use reqwest::{Method, StatusCode};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use std::{fs, path::PathBuf, time::Duration};

fn state_path() -> PathBuf {
    std::env::current_dir()
        .expect("cargo test working directory")
        .join("social.it.outbox-state.json")
}

#[tokio::test]
async fn unsupported_schema_outbox_event_is_marked_failed_without_publishing() {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");
    let event_id: i64 = 9_000_000_000_000_000_001;
    sqlx::query("DELETE FROM outbox_events WHERE id = $1")
        .bind(event_id)
        .execute(&pool)
        .await
        .expect("clean poison event");
    sqlx::query(
        "INSERT INTO outbox_events \
         (id, event_type, schema_version, aggregate_type, aggregate_id, \
          aggregate_version, trace_id, payload, status, available_at) \
         VALUES ($1, 'file.reference.confirmed', 99, 'moment', 1000000000, \
                 1, 'social-outbox-poison', \
                 '{\"ref_type\":\"moment\",\"ref_id\":\"1000000000\",\"ref_version\":1,\"file_ids\":[]}'::jsonb, \
                 'pending', now())",
    )
    .bind(event_id)
    .execute(&pool)
    .await
    .expect("insert poison event");
    let mut outcome: Option<(
        String,
        Option<String>,
        Option<chrono::DateTime<chrono::Utc>>,
    )> = None;
    for _ in 0..80 {
        let row: Option<(
            String,
            Option<String>,
            Option<chrono::DateTime<chrono::Utc>>,
        )> = sqlx::query_as(
            "SELECT status, last_error, published_at FROM outbox_events WHERE id = $1",
        )
        .bind(event_id)
        .fetch_optional(&pool)
        .await
        .expect("outbox poison query");
        if let Some(row) = row {
            if row.0 == "failed" {
                outcome = Some(row);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let (status, last_error, published_at) = outcome.expect("unsupported schema poison is failed");
    assert_eq!(status, "failed");
    assert_eq!(
        last_error.as_deref(),
        Some("social_outbox_unsupported_schema_version")
    );
    assert!(published_at.is_none(), "poison must not be published");
    sqlx::query("DELETE FROM outbox_events WHERE id = $1")
        .bind(event_id)
        .execute(&pool)
        .await
        .expect("remove poison event");
}

#[tokio::test]
#[ignore = "run only from the controlled NATS outage/recovery script"]
async fn outbox_nats_outage_and_recovery_are_real() {
    let phase = common::required("SYNCWAVE_TEST_SOCIAL_OUTBOX_PHASE");
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database");
    let files_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&common::required("SYNCWAVE_TEST_SOCIAL_FILES_POSTGRES_URL"))
        .await
        .expect("files runtime database");
    let state_file = state_path();
    match phase.as_str() {
        "outage" => {
            let http = http();
            let (_user_id, token) = register_user(&http, "socialnats").await;
            let image = common::upload_moment_image(&http, &token, common::png_bytes(24, 24)).await;
            let (status, created) = call(
                &http,
                &social_base(),
                Method::POST,
                "/v1/moments",
                Some(&token),
                Some(json!({
                    "client_moment_id": common::unique("nats"),
                    "content": "",
                    "media": [{"file_id": image, "kind": "image"}],
                    "visibility": "friends"
                })),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::CREATED,
                "moment create while NATS is down: {created}"
            );
            let moment_id = common::snowflake(&created["id"]);
            let mut observed = false;
            let mut last_status = String::new();
            let mut last_attempts = -1i32;
            for _ in 0..80 {
                let row: Option<(String, i32)> = sqlx::query_as(
                    "SELECT status, attempts FROM outbox_events \
                     WHERE aggregate_id = $1 AND event_type = 'file.reference.confirmed' \
                     ORDER BY id DESC LIMIT 1",
                )
                .bind(moment_id)
                .fetch_optional(&pool)
                .await
                .expect("outbox query");
                if let Some((status, attempts)) = row {
                    last_status = status.clone();
                    last_attempts = attempts;
                    if status == "pending" && attempts >= 1 {
                        observed = true;
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            assert!(
                observed,
                "NATS outage leaves the Social outbox pending after a bounded claim (status={last_status}, attempts={last_attempts})"
            );
            fs::write(
                &state_file,
                serde_json::to_vec(&json!({
                    "moment_id": moment_id,
                    "file_id": image
                }))
                .unwrap(),
            )
            .unwrap();
        }
        "recovery" => {
            let state: serde_json::Value =
                serde_json::from_slice(&fs::read(&state_file).expect("outage state file"))
                    .expect("outage state JSON");
            let moment_id = common::snowflake(&state["moment_id"]);
            let file_id = common::snowflake(&state["file_id"]);
            let mut published = false;
            for _ in 0..120 {
                let status: Option<String> = sqlx::query_scalar(
                    "SELECT status FROM outbox_events \
                     WHERE aggregate_id = $1 AND event_type = 'file.reference.confirmed' \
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
            assert!(published, "outbox worker publishes after NATS recovery");
            let mut confirmed = false;
            for _ in 0..120 {
                let row: Option<Option<chrono::DateTime<chrono::Utc>>> = sqlx::query_scalar(
                    "SELECT confirmed_at FROM file_references \
                     WHERE file_id = $1 AND ref_type = 'moment' AND ref_id = $2",
                )
                .bind(file_id)
                .bind(moment_id)
                .fetch_optional(&files_pool)
                .await
                .expect("files reference query");
                if row.flatten().is_some() {
                    confirmed = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            assert!(
                confirmed,
                "Files worker confirms the recovered Social event"
            );
            let _ = fs::remove_file(&state_file);
        }
        other => panic!("unknown outbox fault phase: {other}"),
    }
}
