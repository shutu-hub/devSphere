use super::{observe_pool, request, seed_lane, summary, write_line, CallApi, EndpointSession};
use axum::http::{Method, StatusCode};
use futures_util::{stream, StreamExt};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    time::Instant,
};
use syncwave_platform::id::{IdGenerator, SnowflakeId};
use tokio::sync::oneshot;

const ENDED_CALLS: usize = 20_000;
const PAGE_SIZE: usize = 5;
const DEEP_PAGE: usize = 6;

async fn seed_history(
    pool: &PgPool,
    ids: &IdGenerator,
    room: SnowflakeId,
    host: &EndpointSession,
    viewer: &EndpointSession,
) -> Vec<String> {
    let calls: Vec<_> = (0..ENDED_CALLS).map(|_| ids.next().unwrap()).collect();
    let participants: Vec<_> = (0..ENDED_CALLS).map(|_| ids.next().unwrap()).collect();
    let mut tx = pool.begin().await.unwrap();
    let epoch: i64 = sqlx::query_scalar(
        "UPDATE room_members SET membership_epoch = membership_epoch + 1 \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL RETURNING membership_epoch",
    )
    .bind(room)
    .bind(viewer.user)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO rtc_calls (id,room_id,initiator_user_id,media_kind,state,version,media_node_id, \
         room_generation,created_at,ended_at,end_reason) \
         SELECT call.id,$2,$3,'video','ended',2,'p0-a',1, \
           statement_timestamp() - interval '1 day' + call.ordinality * interval '1 second', \
           statement_timestamp() - interval '1 day' + call.ordinality * interval '1 second' + interval '1 second', 'finished' \
         FROM unnest($1::bigint[]) WITH ORDINALITY AS call(id, ordinality)",
    ).bind(&calls).bind(room).bind(host.user).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO rtc_call_members (call_id,user_id,membership_epoch,state,participant_id,seat_generation,session_id,device_id,platform) \
         SELECT call, $3, 1, 'left', participant, 1, $4, $5, $6 \
         FROM unnest($1::bigint[], $2::bigint[]) AS history(call, participant)",
    ).bind(&calls).bind(&participants).bind(host.user).bind(host.session).bind(host.device).bind(&host.platform)
        .execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO rtc_call_members (call_id,user_id,membership_epoch,state) \
         SELECT call.id,$2,CASE WHEN call.ordinality % 500 = 55 THEN $3::bigint ELSE $3::bigint - 1 END,'missed' \
         FROM unnest($1::bigint[]) WITH ORDINALITY AS call(id, ordinality) WHERE call.ordinality % 500 IN (55,499)",
    ).bind(&calls).bind(viewer.user).bind(epoch).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    calls
        .iter()
        .enumerate()
        .rev()
        .filter(|(index, _)| (index + 1) % 500 == 55)
        .map(|(_, id)| id.to_string())
        .collect()
}

fn exact_page(body: &Value, expected: &[String], has_next: bool) -> bool {
    body["next_cursor"].is_string() == has_next
        && body["items"].as_array().is_some_and(|items| {
            items.len() == expected.len()
                && items.iter().zip(expected).all(|(item, id)| {
                    item["call_id"] == *id
                        && item["state"] == "ended"
                        && item["my_seat"]["state"] == "missed"
                })
        })
}

pub(crate) async fn verify(
    app: &CallApi,
    pool: &PgPool,
    ids: &IdGenerator,
    identity: &str,
    caller: &str,
    evidence: &Path,
    rounds: usize,
) {
    let lane = seed_lane(app, pool, identity, caller, true).await;
    let viewer = lane.late.as_ref().unwrap();
    let expected = seed_history(pool, ids, lane.room, &lane.caller, viewer).await;
    let first = format!("/v1/rooms/{}/calls?limit={PAGE_SIZE}", lane.room);
    let mut pages = Vec::new();
    let mut path = first.clone();
    for (index, expected) in expected.chunks(PAGE_SIZE).enumerate() {
        let next_exists = (index + 1) * PAGE_SIZE < ENDED_CALLS / 500;
        let response = request(app, Method::GET, &path, viewer, None).await;
        assert_eq!(response.sample.status, Some(StatusCode::OK.as_u16()));
        assert!(
            exact_page(&response.body, expected, next_exists),
            "incorrect page at offset {index}"
        );
        pages.push((path, expected));
        if let Some(cursor) = response.body["next_cursor"].as_str() {
            path = format!("{first}&cursor={cursor}");
        } else {
            break;
        }
    }
    assert_eq!(pages.len() * PAGE_SIZE, expected.len());

    let mut writer = BufWriter::new(File::create(evidence).unwrap());
    write_line(
        &mut writer,
        json!({"type":"sparse_fixture", "ended_calls":ENDED_CALLS, "visible_calls":expected.len(),
        "old_epoch_calls":ENDED_CALLS / 500, "tested_pages":pages.len(), "page_size":PAGE_SIZE, "deep_offset":DEEP_PAGE * PAGE_SIZE}),
    );
    let mut success = true;
    for concurrency in [1, 5, 10] {
        for (operation, (path, rows)) in
            [("first_page", &pages[0]), ("deep_page", &pages[DEEP_PAGE])]
        {
            let (stop, stopped) = oneshot::channel();
            let monitor = tokio::spawn({
                let pool = pool.clone();
                async move { observe_pool(&pool, stopped).await }
            });
            let started = Instant::now();
            let samples: Vec<_> = stream::iter(0..rounds)
                .map(|_| async {
                    let response = request(app, Method::GET, path, viewer, None).await;
                    let valid = exact_page(&response.body, rows, true);
                    response.finish(operation, StatusCode::OK, valid)
                })
                .buffer_unordered(concurrency)
                .collect()
                .await;
            let duration = started.elapsed().as_secs_f64();
            stop.send(()).unwrap();
            let pool_samples = monitor.await.unwrap();
            success &= samples.iter().all(|sample| sample.matched);
            for sample in &samples {
                write_line(
                    &mut writer,
                    json!({"type":"sparse_sample", "concurrency":concurrency, "request":sample}),
                );
            }
            let timings = summary(samples.iter().collect());
            println!(
                "rtc_sparse_history {operation} concurrency={concurrency} p99_us={} matched={}/{}",
                timings["p99_us"], timings["matched"], rounds
            );
            write_line(
                &mut writer,
                json!({"type":"sparse_grade", "operation":operation, "concurrency":concurrency,
                "requests_per_second":rounds as f64 / duration, "pool_samples":pool_samples, "timings":timings}),
            );
            writer.flush().unwrap();
        }
    }
    assert!(
        success,
        "sparse history results did not match the expected pages"
    );
}
