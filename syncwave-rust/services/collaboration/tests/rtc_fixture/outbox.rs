use super::{call_api, call_state, id, required, CallApi, EndpointSession};
use async_nats::jetstream::{self, consumer::pull, stream::Config, AckKind};
use axum::http::{Method, StatusCode};
use futures_util::StreamExt;
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    ops::AsyncFnMut,
    process::{Child, Command},
    time::Duration,
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, SnowflakeId};

const EVENT: &str = "call.changed";
const SUBJECT: &str = "events.collaboration.call.changed";
const STREAM: &str = "SYNCWAVE_COLLABORATION_EVENTS";

pub(super) fn test_summary_sources() -> bool {
    std::env::var("SYNCWAVE_RTC_FIXTURE_CALL_SUMMARIES").as_deref() == Ok("true")
}

async fn summary_source_count(pool: &PgPool, call: SnowflakeId) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM rtc_call_summaries WHERE call_id = $1")
        .bind(call)
        .fetch_one(pool)
        .await
        .expect("RTC terminal summary requires a durable PostgreSQL source")
}

pub(super) async fn verify_summary_sources(pool: &PgPool, calls: [SnowflakeId; 4]) {
    for (call, reason) in calls
        .into_iter()
        .zip(["finished", "missed", "all_left", "media_timeout"])
    {
        let actual: String = sqlx::query_scalar(
            "SELECT end_reason FROM rtc_calls WHERE id = $1 AND state = 'ended'",
        )
        .bind(call)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(actual, reason);
    }
    println!("rtc_summary_terminal_inputs=finished,missed,all_left,media_timeout");
    for call in calls {
        assert_eq!(summary_source_count(pool, call).await, 1);
    }
    let mismatches: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM rtc_calls c FULL JOIN rtc_call_summaries s ON c.id = s.call_id \
         WHERE (c.state = 'ended') IS DISTINCT FROM (s.call_id IS NOT NULL)",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        mismatches, 0,
        "all committed terminal outcomes must have exactly one source"
    );
    println!("rtc_summary_sources=one_per_committed_terminal_call");
}

struct Worker(Child);

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) async fn verify_sources(
    pool: &PgPool,
    media_call: SnowflakeId,
    expired_call: SnowflakeId,
    swept_group: SnowflakeId,
    actual_media: bool,
) {
    for (call, mandatory) in [
        (
            media_call,
            if actual_media {
                &[1, 2, 4, 5, 6, 7][..]
            } else {
                &[1, 2, 3][..]
            },
        ),
        (expired_call, &[1, 2]),
        (swept_group, &[1, 2, 3, 4]),
    ] {
        let revisions: Vec<i64> = sqlx::query_scalar(
            "SELECT aggregate_version FROM outbox_events WHERE event_type = $1 AND aggregate_id = $2 ORDER BY aggregate_version",
        ).bind(EVENT).bind(call).fetch_all(pool).await.unwrap();
        for version in mandatory {
            assert!(
                revisions.contains(version),
                "missing committed RTC revision {version}"
            );
        }
        assert!(revisions.windows(2).all(|pair| pair[0] < pair[1]));
    }
    let missing: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM rtc_calls c WHERE NOT EXISTS (
           SELECT 1 FROM outbox_events e WHERE e.aggregate_id = c.id AND e.event_type = $1
             AND e.aggregate_version = c.version AND e.payload = jsonb_build_object('room_id', c.room_id::text)
         )",
    ).bind(EVENT).fetch_one(pool).await.unwrap();
    assert_eq!(missing, 0);
    println!("rtc_outbox_sources=command,elapsed_invite,partial_and_terminal_sweep actual_media={actual_media}");
}

pub(super) async fn verify_atomic_rollback(
    app: &CallApi,
    pool: &PgPool,
    ids: &IdGenerator,
    room: SnowflakeId,
    actor: &EndpointSession,
) {
    let started = call_api(
        app,
        Method::POST,
        &format!("/v1/rooms/{room}/calls"),
        actor,
        Some(json!({"command_id":random_correlation_id(), "media_kind":"audio"})),
    )
    .await;
    assert_eq!(started.0, StatusCode::CREATED);
    let call = id(&started.1["call_id"]);
    if test_summary_sources() {
        assert_eq!(summary_source_count(pool, call).await, 0);
    }
    let conflicting_event = ids.next().unwrap();
    sqlx::query(
        "INSERT INTO outbox_events (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload)
         VALUES ($1, $2, 'rtc_call', $3, 2, 'rtc-rollback-fixture', $4)",
    ).bind(conflicting_event).bind(EVENT).bind(call).bind(json!({"room_id":room}))
        .execute(pool).await.unwrap();
    let command = random_correlation_id();
    let end = format!("/v1/calls/{call}/end");
    let body = json!({"command_id":command});
    let failed = call_api(app, Method::POST, &end, actor, Some(body.clone())).await;
    assert_eq!(failed.0, StatusCode::INTERNAL_SERVER_ERROR);
    let state = call_state(app, call, actor).await;
    assert_eq!(state["state"], "joining");
    assert_eq!(state["version"], 1);
    assert_eq!(state["my_seat"]["state"], "joining");
    let (slot, receipt): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM rtc_user_slots WHERE user_id = $1 AND call_id = $2),
                EXISTS (SELECT 1 FROM rtc_call_commands WHERE user_id = $1 AND command_id = $3)",
    )
    .bind(actor.user)
    .bind(call)
    .bind(&command)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(slot);
    assert!(!receipt);
    if test_summary_sources() {
        assert_eq!(summary_source_count(pool, call).await, 0);
    }
    sqlx::query("DELETE FROM outbox_events WHERE id = $1")
        .bind(conflicting_event)
        .execute(pool)
        .await
        .unwrap();
    let committed = call_api(app, Method::POST, &end, actor, Some(body.clone())).await;
    assert_eq!(committed.0, StatusCode::OK);
    assert_eq!(committed.1["version"], 2);
    assert_eq!(
        call_api(app, Method::POST, &end, actor, Some(body)).await,
        committed
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = $2 AND aggregate_version = 2")
        .bind(call).bind(EVENT).fetch_one(pool).await.unwrap();
    assert_eq!(count, 1);
    if test_summary_sources() {
        assert_eq!(summary_source_count(pool, call).await, 1);
        println!("rtc_summary_atomicity=rolled_back_with_call_and_idempotent_replay");
    }
    println!(
        "rtc_outbox_failed_insert=state_receipt_and_slot_rolled_back replay_event_count={count}"
    );
}

async fn eventually(mut condition: impl AsyncFnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(25), async {
        while !condition().await {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("real RTC Outbox condition did not settle");
}

pub(super) async fn verify_transport(pool: &PgPool) {
    let nats = async_nats::ConnectOptions::new()
        .user_and_password(
            required("SYNCWAVE_NATS_USER"),
            required("SYNCWAVE_NATS_PASSWORD"),
        )
        .connect(required("SYNCWAVE_NATS_URL"))
        .await
        .unwrap();
    let js = jetstream::new(nats);
    let mut config = Config {
        name: STREAM.to_owned(),
        subjects: vec!["events.collaboration.room.>".into()],
        duplicate_window: Duration::from_secs(120),
        ..Config::default()
    };
    js.create_stream(config.clone()).await.unwrap();
    for (name, subject) in [
        ("SYNCWAVE_FILES_REF_EVENTS", "events.files.file_reference.>"),
        (
            "SYNCWAVE_NOTIFICATION_FANOUT",
            "events.notification.fanout.>",
        ),
    ] {
        js.create_stream(Config {
            name: name.to_owned(),
            subjects: vec![subject.to_owned()],
            ..Config::default()
        })
        .await
        .unwrap();
    }
    let _worker = Worker(
        Command::new(env!("CARGO_BIN_EXE_collaboration-outbox"))
            .env("SYNCWAVE_OUTBOX_WORKER_ID", "rtc-outbox-proof")
            .spawn()
            .unwrap(),
    );
    eventually(async || {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM outbox_events WHERE event_type = $1 AND status = 'pending'
                AND attempts > 0 AND last_error = 'outbox_publish_failed')",
        ).bind(EVENT).fetch_one(pool).await.unwrap()
    })
    .await;
    config.subjects = vec!["events.collaboration.>".into()];
    js.update_stream(config).await.unwrap();
    eventually(async || {
        sqlx::query_scalar::<_, bool>(
            "SELECT NOT EXISTS (SELECT 1 FROM outbox_events WHERE event_type = $1 AND status <> 'published')",
        ).bind(EVENT).fetch_one(pool).await.unwrap()
    }).await;

    let mut stream = js.get_stream(STREAM).await.unwrap();
    let durable = stream
        .create_consumer(pull::Config {
            durable_name: Some("rtc-event-evidence".into()),
            filter_subject: SUBJECT.into(),
            max_ack_pending: 1,
            ack_wait: Duration::from_secs(5),
            ..pull::Config::default()
        })
        .await
        .unwrap();
    let mut messages = durable.messages().await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(7), messages.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let body: Value = serde_json::from_slice(&first.payload).unwrap();
    let event_id = id(&body["event_id"]);
    let (call, revision, payload, generation): (SnowflakeId, i64, Value, i64) = sqlx::query_as(
        "SELECT aggregate_id, aggregate_version, payload, claim_generation FROM outbox_events WHERE id = $1 AND status = 'published'",
    ).bind(event_id).fetch_one(pool).await.unwrap();
    assert_eq!(body.as_object().unwrap().len(), 8);
    assert_eq!(body["event_type"], EVENT);
    assert_eq!(body["schema_version"], 2);
    assert_eq!(body["aggregate_id"], json!(call));
    assert_eq!(body["aggregate_version"], revision);
    assert_eq!(body["data"], payload);
    assert_eq!(payload.as_object().unwrap().len(), 1);
    assert_eq!(first.subject.as_str(), SUBJECT);
    assert_eq!(
        first
            .headers
            .as_ref()
            .unwrap()
            .get(async_nats::header::NATS_MESSAGE_ID)
            .unwrap()
            .as_str(),
        event_id.to_string()
    );
    first.ack_with(AckKind::Nak(None)).await.unwrap();
    let second = tokio::time::timeout(Duration::from_secs(7), messages.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(second.payload, first.payload);
    assert!(second.info().unwrap().delivered >= 2);
    second.ack().await.unwrap();

    let before = stream.info().await.unwrap().state.messages;
    sqlx::query(
        "UPDATE outbox_events SET status = 'pending', published_at = NULL, available_at = statement_timestamp(),
                 claimed_by = NULL, claim_expires_at = NULL WHERE id = $1",
    ).bind(event_id).execute(pool).await.unwrap();
    eventually(async || {
        sqlx::query_scalar::<_, bool>(
            "SELECT status = 'published' AND claim_generation > $2 FROM outbox_events WHERE id = $1",
        ).bind(event_id).bind(generation).fetch_one(pool).await.unwrap()
    }).await;
    assert_eq!(stream.info().await.unwrap().state.messages, before);
    println!("rtc_outbox_jetstream=subject_outage_recovered,explicit_redelivery,deduplicated_outbox_replay retained={before}");
}
