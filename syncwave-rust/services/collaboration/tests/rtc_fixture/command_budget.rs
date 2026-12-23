use super::{
    call_api, id, login_device, login_existing_device, required, CallApi, EndpointSession, NONCE,
};
use axum::http::{Method, StatusCode};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use futures_util::{stream, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tokio::sync::oneshot;

#[path = "sparse_history_budget.rs"]
mod sparse_history_budget;
pub(super) use sparse_history_budget::verify as verify_sparse_history;

const LANES: usize = 10;
const SUMMARY_HISTORY: usize = 20_000;

struct Lane {
    room: SnowflakeId,
    caller: EndpointSession,
    callee: EndpointSession,
    second_device: EndpointSession,
    late: Option<EndpointSession>,
}

async fn seed_lane(
    app: &CallApi,
    pool: &PgPool,
    identity: &str,
    caller_token: &str,
    group: bool,
) -> Lane {
    let caller = login_device(&app.http, identity, caller_token).await;
    let callee = login_device(&app.http, identity, caller_token).await;
    let second_device =
        login_existing_device(&app.http, identity, caller_token, &callee.username, "web").await;
    let late = if group {
        Some(login_device(&app.http, identity, caller_token).await)
    } else {
        None
    };
    let members = std::iter::once(callee.user)
        .chain(late.as_ref().map(|actor| actor.user))
        .collect::<Vec<_>>();
    for member in &members {
        sqlx::query("INSERT INTO friendships (user_low, user_high) VALUES ($1, $2)")
            .bind(caller.user.min(*member))
            .bind(caller.user.max(*member))
            .execute(pool)
            .await
            .unwrap();
    }
    let input = if group {
        json!({"type":"group", "name":"RTC command budget", "member_ids":members})
    } else {
        json!({"type":"direct", "member_ids":members})
    };
    let (status, room) = call_api(app, Method::POST, "/v1/rooms", &caller, Some(input)).await;
    assert_eq!(status, StatusCode::CREATED);
    Lane {
        room: id(&room["id"]),
        caller,
        callee,
        second_device,
        late,
    }
}

#[derive(Serialize)]
struct Sample {
    operation: &'static str,
    duration_us: u64,
    status: Option<u16>,
    error: Option<String>,
    matched: bool,
}

struct Response {
    sample: Sample,
    body: Value,
}

impl Response {
    fn finish(mut self, operation: &'static str, status: StatusCode, contract_met: bool) -> Sample {
        self.sample.operation = operation;
        self.sample.matched = self.sample.status == Some(status.as_u16()) && contract_met;
        self.sample
    }

    fn receipt(self, operation: &'static str, call: SnowflakeId, version: u64) -> Sample {
        let contract = self.body["call_id"] == call.to_string() && self.body["version"] == version;
        self.finish(operation, StatusCode::OK, contract)
    }
}

async fn request(
    app: &CallApi,
    method: Method,
    path: &str,
    actor: &EndpointSession,
    body: Option<Value>,
) -> Response {
    request_with_access(app, method, path, &actor.access, body).await
}

async fn request_with_access(
    app: &CallApi,
    method: Method,
    path: &str,
    access: &str,
    body: Option<Value>,
) -> Response {
    let mut request = app
        .http
        .request(method, format!("{}{path}", app.base))
        .bearer_auth(access);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let start = Instant::now();
    let (status, body, error) = match request.send().await {
        Ok(response) => {
            let status = Some(response.status().as_u16());
            match response.json::<Value>().await {
                Ok(body) => {
                    let error = body["error"]["code"].as_str().map(str::to_owned);
                    (status, body, error)
                }
                Err(_) => (status, Value::Null, Some("response_body".to_owned())),
            }
        }
        Err(error) => (
            None,
            Value::Null,
            Some(
                if error.is_timeout() {
                    "timeout"
                } else {
                    "transport"
                }
                .to_owned(),
            ),
        ),
    };
    Response {
        sample: Sample {
            operation: "",
            duration_us: start.elapsed().as_micros() as u64,
            status,
            error,
            matched: false,
        },
        body,
    }
}

fn command() -> Option<Value> {
    Some(json!({"command_id": random_correlation_id()}))
}

fn contains_call(body: &Value, call: SnowflakeId, state: &str) -> bool {
    let call = call.to_string();
    body["items"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["call_id"] == call && item["state"] == state)
    })
}

async fn direct_round(app: &CallApi, lane: &Lane, race: bool) -> Vec<Sample> {
    let mut samples = Vec::with_capacity(8);
    let room_path = format!("/v1/rooms/{}/calls", lane.room);
    let created = request(
        app,
        Method::POST,
        &room_path,
        &lane.caller,
        Some(json!({"command_id": random_correlation_id(), "media_kind": "audio"})),
    )
    .await;
    let call = created.body["call_id"]
        .as_str()
        .and_then(|raw| raw.parse::<SnowflakeId>().ok());
    let created_on_first_version = created.body["version"] == 1;
    let sample = created.finish(
        "create",
        StatusCode::CREATED,
        call.is_some() && created_on_first_version,
    );
    let created = sample.matched;
    samples.push(sample);
    let Some(call) = call.filter(|_| created) else {
        return samples;
    };

    let accept = format!("/v1/calls/{call}/accept");
    let actor = accept_first(app, lane, &accept, call, race, &mut samples).await;
    if let Some(actor) = actor {
        let auth_path = format!("/v1/calls/{call}/media-authorization");
        let grant = request(app, Method::POST, &auth_path, actor, None).await;
        let issued = grant.body["token"]
            .as_str()
            .is_some_and(|value| !value.is_empty());
        samples.push(grant.finish("issue_media", StatusCode::OK, issued));

        let detail = request(app, Method::GET, &format!("/v1/calls/{call}"), actor, None).await;
        let current =
            detail.body["state"] == "joining" && detail.body["my_seat"]["on_this_device"] == true;
        samples.push(detail.finish("get_call", StatusCode::OK, current));

        let active = request(app, Method::GET, "/v1/calls/active", actor, None).await;
        let present = contains_call(&active.body, call, "joining");
        samples.push(active.finish("list_active", StatusCode::OK, present));
    }

    let joined = actor.is_some();
    let end_path = format!("/v1/calls/{call}/{}", if joined { "end" } else { "cancel" });
    let end = request(app, Method::POST, &end_path, &lane.caller, command()).await;
    let version = end.body["version"]
        .as_u64()
        .is_some_and(|version| version >= 2);
    samples.push(end.finish(
        if joined {
            "end"
        } else {
            "failed_round_cleanup"
        },
        StatusCode::OK,
        version,
    ));

    samples.push(history_sample(app, &room_path, &lane.caller, call).await);
    samples
}

async fn accept_first<'a>(
    app: &CallApi,
    lane: &'a Lane,
    accept: &str,
    call: SnowflakeId,
    race: bool,
    samples: &mut Vec<Sample>,
) -> Option<&'a EndpointSession> {
    let (response, actor) = if race {
        let (first, second) = tokio::join!(
            request(app, Method::POST, accept, &lane.callee, command()),
            request(app, Method::POST, accept, &lane.second_device, command()),
        );
        let (accepted, refused, actor) =
            if second.sample.status == Some(200) && first.sample.status != Some(200) {
                (second, first, &lane.second_device)
            } else {
                (first, second, &lane.callee)
            };
        let conflict = refused.sample.error.as_deref() == Some("rtc_state_conflict");
        samples.push(refused.finish("accept_conflict", StatusCode::CONFLICT, conflict));
        (accepted, actor)
    } else {
        (
            request(app, Method::POST, accept, &lane.callee, command()).await,
            &lane.callee,
        )
    };
    let accepted = response.receipt("accept", call, 2);
    let joined = accepted.matched;
    samples.push(accepted);
    joined.then_some(actor)
}

async fn history_sample(
    app: &CallApi,
    room_path: &str,
    actor: &EndpointSession,
    call: SnowflakeId,
) -> Sample {
    let history = request(
        app,
        Method::GET,
        &format!("{room_path}?limit=1"),
        actor,
        None,
    )
    .await;
    let ended = contains_call(&history.body, call, "ended");
    history.finish("list_history", StatusCode::OK, ended)
}

fn media_seat(body: &Value) -> Option<(SnowflakeId, i64)> {
    let payload = body["token"].as_str()?.split('.').nth(1)?;
    let value: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    let (id, generation) = value["sub"].as_str()?.strip_prefix("p_")?.split_once('_')?;
    Some((id.parse().ok()?, generation.parse().ok()?))
}

async fn group_round(
    app: &CallApi,
    lane: &Lane,
    late: &EndpointSession,
    race: bool,
) -> Vec<Sample> {
    let mut samples = Vec::with_capacity(15);
    let room_path = format!("/v1/rooms/{}/calls", lane.room);
    let created = request(app, Method::POST, &room_path, &lane.caller,
        Some(json!({"command_id":random_correlation_id(),"media_kind":"video","invite_user_ids":[lane.callee.user]}))).await;
    let call = created.body["call_id"]
        .as_str()
        .and_then(|raw| raw.parse::<SnowflakeId>().ok());
    let version = created.body["version"] == 1;
    let sample = created.finish("create", StatusCode::CREATED, call.is_some() && version);
    let created = sample.matched;
    samples.push(sample);
    let Some(call) = call.filter(|_| created) else {
        return samples;
    };

    let path = format!("/v1/calls/{call}");
    let accept = format!("{path}/accept");
    accept_first(app, lane, &accept, call, race, &mut samples).await;
    let invite = format!("{path}/invite");
    let add = || Some(json!({"command_id":random_correlation_id(),"invite_user_ids":[late.user]}));
    let first = request(app, Method::POST, &invite, &lane.caller, add()).await;
    samples.push(first.receipt("invite", call, 3));

    let roster = request(
        app,
        Method::GET,
        &format!("{path}/participants"),
        &lane.caller,
        None,
    )
    .await;
    let present = roster.body["can_manage"] == true
        && roster.body["items"].as_array().is_some_and(|items| {
            items
                .iter()
                .any(|row| row["user_id"] == late.user.to_string() && row["state"] == "invited")
        });
    samples.push(roster.finish("participants", StatusCode::OK, present));

    let initial = request(app, Method::POST, &accept, late, command()).await;
    samples.push(initial.receipt("late_accept", call, 4));
    let media = format!("{path}/media-authorization");
    let initial = request(app, Method::POST, &media, late, None).await;
    let old = media_seat(&initial.body);
    samples.push(initial.finish("issue_media", StatusCode::OK, old.is_some()));

    let removed = request(
        app,
        Method::POST,
        &format!("{path}/remove"),
        &lane.caller,
        Some(json!({"command_id":random_correlation_id(),"user_id":late.user})),
    )
    .await;
    samples.push(removed.receipt("remove", call, 5));
    let revoked = request(app, Method::POST, &media, late, None).await;
    samples.push(revoked.finish("media_revoked", StatusCode::FORBIDDEN, true));

    let again = request(app, Method::POST, &invite, &lane.caller, add()).await;
    samples.push(again.receipt("reinvite", call, 6));
    let again = request(app, Method::POST, &accept, late, command()).await;
    samples.push(again.receipt("reaccept", call, 7));
    let grant = request(app, Method::POST, &media, late, None).await;
    let node = match grant.body["url"].as_str() {
        Some("wss://p0-a.fixture.invalid/") => Some("SYNCWAVE_P0_NODE_A_TOKEN"),
        Some("wss://p0-b.fixture.invalid/") => Some("SYNCWAVE_P0_NODE_B_TOKEN"),
        _ => None,
    };
    let new = media_seat(&grant.body);
    let fresh = old
        .zip(new)
        .is_some_and(|(old, new)| old.0 != new.0 && new.1 > old.1);
    samples.push(grant.finish("issue_media_rejoin", StatusCode::OK, fresh));
    if let (Some(old), Some(new), Some(node)) = (old, new, node) {
        let checks = [old, new].map(|(participant, generation)| {
            json!({"call_id":call,"room_generation":1,
            "participant_id":participant,"seat_generation":generation})
        });
        let result = request_with_access(
            app,
            Method::POST,
            "/internal/v1/rtc/lease-checks",
            &required(node),
            Some(json!({"nonce":NONCE,"checks":checks})),
        )
        .await;
        let fenced = result.body["checks"][0]["allowed"] == false
            && result.body["checks"][1]["allowed"] == true;
        samples.push(result.finish("lease_fence", StatusCode::OK, fenced));
    }

    let end = request(
        app,
        Method::POST,
        &format!("{path}/end"),
        &lane.caller,
        command(),
    )
    .await;
    samples.push(end.receipt("end", call, 8));
    samples.push(history_sample(app, &room_path, late, call).await);
    samples
}

#[derive(Serialize, sqlx::FromRow)]
struct PoolSample {
    connections: i64,
    active: i64,
    lock_waiting: i64,
}

async fn observe_pool(pool: &PgPool, mut stop: oneshot::Receiver<()>) -> Vec<PoolSample> {
    let mut samples = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_millis(75));
    loop {
        tokio::select! {
            _ = &mut stop => return samples,
            _ = tick.tick() => {
                samples.push(sqlx::query_as::<_, PoolSample>(
                    "SELECT count(*) AS connections, count(*) FILTER (WHERE state='active') AS active, \
                       count(*) FILTER (WHERE wait_event_type='Lock') AS lock_waiting FROM pg_stat_activity \
                       WHERE datname=current_database() AND usename=current_user AND pid<>pg_backend_pid() \
                         AND backend_type='client backend'"
                ).fetch_one(pool).await.unwrap());
            }
        }
    }
}

fn write_line(writer: &mut BufWriter<File>, value: Value) {
    serde_json::to_writer(&mut *writer, &value).unwrap();
    writer.write_all(b"\n").unwrap();
}

async fn seed_closed_summary_history(pool: &PgPool, host: SnowflakeId) {
    let ids = IdGenerator::new(IdNamespace::Test, 149).unwrap();
    let room = ids.next().unwrap();
    let calls: Vec<_> = (0..SUMMARY_HISTORY).map(|_| ids.next().unwrap()).collect();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO rooms (id, type, name, created_by, status) VALUES ($1, 'group', 'Closed RTC history', $2, 'disbanded')")
        .bind(room).bind(host).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO rtc_calls (id, room_id, initiator_user_id, media_kind, state, version, created_at, ended_at, end_reason) \
         SELECT id, $2, $3, 'audio', 'ended', 2, statement_timestamp() - interval '7 days', \
             statement_timestamp() - interval '6 days', 'room_disbanded' FROM unnest($1::bigint[]) AS source(id)",
    ).bind(&calls).bind(room).bind(host).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO rtc_call_summaries (call_id, attempts, outcome, next_attempt_at) \
         SELECT id, 1, 'room_closed', statement_timestamp() - interval '6 days' FROM unnest($1::bigint[]) AS source(id)",
    ).bind(&calls).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let maintainer = PgPool::connect(&required("SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL")).await.unwrap();
    sqlx::query("ANALYZE rtc_calls, rtc_call_summaries").execute(&maintainer).await.unwrap();
    maintainer.close().await;
}

async fn verify_summary_grade(
    pool: &PgPool,
    grade_start: chrono::DateTime<chrono::Utc>,
    rounds: usize,
) -> Value {
    tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let (total, delivered, failed): (i64, i64, i64) = sqlx::query_as(
                "SELECT count(*), count(*) FILTER (WHERE s.outcome = 'delivered'), \
                    count(*) FILTER (WHERE s.outcome IN ('failed', 'room_closed')) \
                 FROM rtc_calls c JOIN rtc_call_summaries s ON s.call_id = c.id WHERE c.ended_at >= $1",
            ).bind(grade_start).fetch_one(pool).await.unwrap();
            assert_eq!(total, rounds as i64, "every terminal call has a summary source");
            assert_eq!(failed, 0, "eligible summaries must be delivered");
            if delivered == total {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }).await.expect("summary queue did not drain within the fixture observation window");
    let (matched, p50, p95, p99): (i64, f64, f64, f64) = sqlx::query_as(
        "SELECT count(*), \
            percentile_disc(0.50) WITHIN GROUP (ORDER BY extract(epoch FROM s.next_attempt_at - c.ended_at)::float8 * 1000), \
            percentile_disc(0.95) WITHIN GROUP (ORDER BY extract(epoch FROM s.next_attempt_at - c.ended_at)::float8 * 1000), \
            percentile_disc(0.99) WITHIN GROUP (ORDER BY extract(epoch FROM s.next_attempt_at - c.ended_at)::float8 * 1000) \
         FROM rtc_calls c JOIN rtc_call_summaries s ON s.call_id = c.id JOIN messages m ON m.id = s.message_id \
         WHERE c.ended_at >= $1 AND s.outcome = 'delivered' AND m.room_id = c.room_id AND m.sender_id = c.room_id \
            AND m.client_msg_id = 'rtc-summary:' || c.id::text AND m.content_type = 'rtc_call_summary'",
    ).bind(grade_start).fetch_one(pool).await.unwrap();
    assert_eq!(matched, rounds as i64, "every delivered source resolves to its own persisted message");
    json!({"type":"summary_delivery_grade", "matched":matched, "p50_ms":p50, "p95_ms":p95, "p99_ms":p99})
}

fn summary(mut samples: Vec<&Sample>) -> Value {
    samples.sort_unstable_by_key(|sample| sample.duration_us);
    let quantile =
        |percent: usize| samples[(samples.len() * percent).div_ceil(100) - 1].duration_us;
    let mut outcomes = BTreeMap::new();
    for sample in &samples {
        *outcomes
            .entry((sample.status, sample.error.as_deref()))
            .or_insert(0) += 1;
    }
    json!({"attempted": samples.len(), "matched": samples.iter().filter(|sample| sample.matched).count(),
        "p50_us": quantile(50), "p95_us": quantile(95), "p99_us": quantile(99),
        "outcomes": outcomes.into_iter().map(|((status, error), count)| json!({"status": status, "error": error, "count": count})).collect::<Vec<_>>()})
}

pub(super) async fn verify(
    app: &CallApi,
    pool: &PgPool,
    identity: &str,
    caller: &str,
    evidence: &Path,
    rounds: usize,
    group: bool,
) {
    let mut writer = BufWriter::new(File::create(evidence).unwrap());
    let lanes = stream::iter(0..LANES)
        .map(|_| seed_lane(app, pool, identity, caller, group))
        .buffered(4)
        .collect::<Vec<_>>()
        .await;
    let measure_summaries = std::env::var("SYNCWAVE_RTC_CONTROL_BUDGET_SUMMARY").as_deref() == Ok("true");
    if measure_summaries {
        seed_closed_summary_history(pool, lanes[0].caller.user).await;
        println!("rtc_summary_control_fixture closed_history={SUMMARY_HISTORY}");
    }

    let mut all_matched = true;
    for (threads, race) in [(1, false), (5, false), (LANES, false), (LANES, true)] {
        let grade_start = if measure_summaries {
            Some(sqlx::query_scalar("SELECT clock_timestamp()").fetch_one(pool).await.unwrap())
        } else {
            None
        };
        let (stop, stopped) = oneshot::channel();
        let monitor = tokio::spawn({
            let pool = pool.clone();
            async move { observe_pool(&pool, stopped).await }
        });
        let start = Instant::now();
        let measured = stream::iter(lanes.iter().take(threads).enumerate())
            .map(|(lane_index, lane)| async move {
                let mut outcomes = Vec::new();
                for sequence in (lane_index..rounds).step_by(threads) {
                    let samples = match &lane.late {
                        Some(late) => group_round(app, lane, late, race).await,
                        None => direct_round(app, lane, race).await,
                    };
                    outcomes.push((sequence, samples));
                }
                outcomes
            })
            .buffer_unordered(threads)
            .collect::<Vec<_>>()
            .await;
        let duration = start.elapsed().as_secs_f64();
        stop.send(()).unwrap();
        let observed_pool = monitor.await.unwrap();

        let mut operations = BTreeMap::<_, Vec<_>>::new();
        for (sequence, samples) in measured.iter().flatten() {
            for sample in samples {
                write_line(
                    &mut writer,
                    json!({"type": "sample", "concurrent_calls": threads,
                    "dual_device_race": race, "round": sequence, "request": sample}),
                );
                operations.entry(sample.operation).or_default().push(sample);
            }
        }
        let expected: &[&str] = if group {
            &[
                "create",
                "accept",
                "invite",
                "participants",
                "late_accept",
                "issue_media",
                "remove",
                "media_revoked",
                "reinvite",
                "reaccept",
                "issue_media_rejoin",
                "lease_fence",
                "end",
                "list_history",
            ]
        } else {
            &[
                "create",
                "accept",
                "issue_media",
                "get_call",
                "list_active",
                "end",
                "list_history",
            ]
        };
        let contracts_match = expected
            .iter()
            .chain(race.then_some(&"accept_conflict"))
            .all(|name| {
                operations.get(name).is_some_and(|samples| {
                    samples.len() == rounds && samples.iter().all(|sample| sample.matched)
                })
            });
        all_matched &= contracts_match;
        let request_count: usize = operations.values().map(Vec::len).sum();
        let stats = json!({"type": "grade", "concurrent_calls": threads, "dual_device_race": race,
            "intended_calls": rounds, "attempted_requests": request_count, "elapsed_seconds": duration,
            "requests_per_second": request_count as f64 / duration, "matched_all_contracts": contracts_match,
            "pool_samples": observed_pool,
            "operations": operations.into_iter().map(|(operation, samples)| (operation, summary(samples))).collect::<BTreeMap<_, _>>()});
        write_line(&mut writer, stats);
        if let Some(grade_start) = grade_start {
            let mut delivery = verify_summary_grade(pool, grade_start, rounds).await;
            delivery["concurrent_calls"] = json!(threads);
            delivery["dual_device_race"] = json!(race);
            println!("rtc_summary_control={delivery}");
            write_line(&mut writer, delivery);
        }
        writer.flush().unwrap();
        println!("rtc_control_budget concurrency={threads} dual_device_race={race} calls={rounds} requests={request_count} seconds={duration:.2} matched={contracts_match}");
    }
    let measured_rooms: Vec<_> = lanes.iter().map(|lane| lane.room).collect();
    let terminal: i64 = sqlx::query_scalar("SELECT count(*) FROM rtc_calls WHERE state='ended' AND room_id = ANY($1)")
        .bind(&measured_rooms)
        .fetch_one(pool)
        .await
        .unwrap();
    let slots: i64 = sqlx::query_scalar("SELECT count(*) FROM rtc_user_slots")
        .fetch_one(pool)
        .await
        .unwrap();
    let sql = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(s) FROM (SELECT query, calls, rows, min_exec_time, mean_exec_time, max_exec_time, \
         shared_blks_hit, shared_blks_read, temp_blks_written, wal_bytes FROM pg_stat_statements \
         WHERE dbid = (SELECT oid FROM pg_database WHERE datname = current_database()) \
           AND userid = (SELECT oid FROM pg_roles WHERE rolname = current_user) \
           AND query ~ 'rtc_(calls|call_members|call_commands|user_slots)' \
           AND query NOT LIKE '%FROM pg_stat_statements%' ORDER BY calls DESC, query) s",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert!(!sql.is_empty());
    for statement in sql {
        write_line(
            &mut writer,
            json!({"type": "sql_statement", "statement": statement}),
        );
    }
    write_line(
        &mut writer,
        json!({"type": "terminal", "ended": terminal, "slots_remaining": slots}),
    );
    writer.flush().unwrap();
    assert!(
        all_matched,
        "HTTP outcome or denominator mismatch in {evidence:?}"
    );
    assert_eq!(terminal, (rounds * 4) as i64);
    assert_eq!(slots, 0);
    if let Ok(path) = std::env::var("SYNCWAVE_RTC_BACKUP_HISTORY_WITNESS") {
        let lane = &lanes[0];
        let page = call_api(
            app, Method::GET, &format!("/v1/rooms/{}/calls?limit=1", lane.room), &lane.caller, None,
        ).await;
        assert_eq!(page.0, StatusCode::OK);
        assert_eq!(page.1["items"][0]["state"], "ended");
        std::fs::write(path, json!({"username":lane.caller.username, "user":lane.caller.user,
            "room":lane.room, "item":page.1["items"][0]}).to_string()).unwrap();
    }
}
