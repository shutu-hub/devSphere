use super::{
    call_api, cuttable_authority, id, login_device, login_existing_device, required,
    start_call_server, start_call_server_with_endpoints, CallApi, EndpointSession,
};
use async_nats::jetstream::{self, consumer::pull, stream, Context};
use axum::http::{Method, StatusCode};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    collections::BTreeMap,
    process::{Child, Command},
    time::{Duration, Instant},
};
use syncwave_collaboration::{
    message_config::MessageStoreConfig,
    message_pipeline::{consumer_for, owner_key, subject_for, MessageStage, STREAM_MESSAGE_DLQ},
    message_store::MessageStore,
};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};

pub(super) struct Worker(Child);

impl Worker {
    fn start(binary: &str) -> Self {
        Self(
            Command::new(binary)
                .env("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "148")
                .spawn()
                .expect("start native message worker"),
        )
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) async fn prepare_pipeline() -> Context {
    let client = async_nats::ConnectOptions::new()
        .user_and_password(
            required("SYNCWAVE_NATS_USER"),
            required("SYNCWAVE_NATS_PASSWORD"),
        )
        .connect(required("SYNCWAVE_NATS_URL"))
        .await
        .unwrap();
    let js = jetstream::new(client);
    for (stage, pending) in [
        (MessageStage::Seq, 1),
        (MessageStage::Push, 1),
        (MessageStage::Persist, 8),
    ] {
        let stream = js
            .create_stream(stream::Config {
                name: stage.stream().to_owned(),
                subjects: vec![format!("{}.>", stage.subject_prefix())],
                retention: stream::RetentionPolicy::WorkQueue,
                ..Default::default()
            })
            .await
            .unwrap();
        let name = consumer_for(stage, 0);
        stream
            .create_consumer(pull::Config {
                durable_name: Some(name),
                filter_subject: subject_for(stage, 0),
                max_ack_pending: pending,
                max_deliver: -1,
                ..Default::default()
            })
            .await
            .unwrap();
    }
    js.create_stream(stream::Config {
        name: STREAM_MESSAGE_DLQ.to_owned(),
        subjects: vec!["events.message.dlq.>".to_owned()],
        ..Default::default()
    })
    .await
    .unwrap();
    js
}

async fn open_group(app: &CallApi, host: &EndpointSession, members: &[SnowflakeId]) -> SnowflakeId {
    let (status, room) = call_api(
        app,
        Method::POST,
        "/v1/rooms",
        host,
        Some(json!({"type":"group", "name":"RTC summary delivery", "member_ids":members})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create actual group: {room}");
    id(&room["id"])
}

async fn befriend(app: &CallApi, owner: &EndpointSession, friend: &EndpointSession) {
    let (status, created) = call_api(
        app,
        Method::POST,
        "/v1/contacts/requests",
        owner,
        Some(json!({"target_id":friend.user})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create real friend request: {created}"
    );
    let request = id(&created["request"]["id"]);
    let (status, accepted) = call_api(
        app,
        Method::POST,
        &format!("/v1/contacts/requests/{request}/accept"),
        friend,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "accept real friend request: {accepted}"
    );
}

async fn start_call(
    app: &CallApi,
    room: SnowflakeId,
    host: &EndpointSession,
    invited: &EndpointSession,
) -> SnowflakeId {
    let (status, receipt) = call_api(app, Method::POST, &format!("/v1/rooms/{room}/calls"), host,
        Some(json!({"command_id":random_correlation_id(), "media_kind":"video", "invite_user_ids":[invited.user]}))).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "start actual group call: {receipt}"
    );
    id(&receipt["call_id"])
}

pub(super) async fn wait_for_outcome(pool: &PgPool, call: SnowflakeId, expected: &str) {
    tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
                "SELECT outcome, last_error FROM rtc_call_summaries WHERE call_id = $1",
            )
            .bind(call)
            .fetch_optional(pool)
            .await
            .unwrap();
            if let Some((Some(outcome), last_error)) = row {
                assert_eq!(outcome, expected, "summary terminal state {last_error:?}");
                return;
            }
            tokio::time::sleep(Duration::from_millis(75)).await;
        }
    })
    .await
    .expect("summary did not settle");
}

pub(super) fn start_workers() -> (Worker, Worker) {
    (
        Worker::start(env!("CARGO_BIN_EXE_collaboration-msgtransfer")),
        Worker::start(env!("CARGO_BIN_EXE_collaboration-msgpersist")),
    )
}

pub(super) async fn verify_restored(
    pool: &PgPool,
    identity: &str,
    witness: &Value,
    expected: usize,
) {
    let pending: Vec<(SnowflakeId, Option<SnowflakeId>, Option<SnowflakeId>)> = sqlx::query_as(
        "SELECT call_id, message_id, event_id FROM rtc_call_summaries WHERE outcome IS NULL",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(pending.len(), expected, "restored pending denominator");
    let mut pending_by_key: BTreeMap<_, _> = pending
        .into_iter()
        .map(|(call, message, event)| (format!("rtc-summary:{call}"), (message, event)))
        .collect();
    let (summaries, messages): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rtc_call_summaries), (SELECT count(*) FROM messages)",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!((summaries, messages), (expected as i64, 0));
    println!("rtc_restored_summary_source pending={expected} messages={messages}");

    let js = prepare_pipeline().await;
    let mut seq = js.get_stream(MessageStage::Seq.stream()).await.unwrap();
    assert_eq!(seq.info().await.unwrap().state.last_sequence, 0);
    let started = Instant::now();
    let app = start_call_server(144).await;
    let actor = login_existing_device(
        &app.http,
        identity,
        &required("SYNCWAVE_IDENTITY_SERVICE_TOKEN"),
        witness["username"].as_str().unwrap(),
        "win32",
    )
    .await;
    assert_eq!(actor.user, id(&witness["user"]));
    let room = id(&witness["room"]);
    let history_path = format!("/v1/rooms/{room}/calls?limit=1");
    let (status, history) = call_api(&app, Method::GET, &history_path, &actor, None).await;
    assert_eq!(status, StatusCode::OK);
    // The restored call belongs to the original device, while login creates a fresh session.
    let mut terminal_call = witness["item"].clone();
    terminal_call["my_seat"]["on_this_device"] = Value::Bool(false);
    assert_eq!(history["items"][0], terminal_call);
    println!("rtc_restored_history=real_identity_login,room_epoch,terminal_call_and_current_device_verified");

    let accepted = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let count = seq.info().await.unwrap().state.messages;
            assert!(count <= expected as u64, "unexpected accepted events");
            if count == expected as u64 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let mut accepted = Vec::with_capacity(expected);
        for sequence in 1..=expected as u64 {
            accepted.push(seq.get_raw_message(sequence).await.unwrap());
        }
        accepted
    })
    .await
    .expect("restored sources did not all reach JetStream");
    let mut accepted_by_key = BTreeMap::new();
    for raw in &accepted {
        let event: Value = serde_json::from_slice(&raw.payload).unwrap();
        let key = event["data"]["client_msg_id"].as_str().unwrap();
        let (prior_message, prior_event) = pending_by_key
            .remove(key)
            .expect("one event per restored call");
        let message = id(&event["data"]["message_id"]);
        let event_id = id(&event["event_id"]);
        if let Some(prior_message) = prior_message {
            assert_eq!(
                message, prior_message,
                "reserved message ID changed for {key}"
            );
        }
        if let Some(prior_event) = prior_event {
            assert_eq!(event_id, prior_event, "reserved event ID changed for {key}");
        }
        accepted_by_key.insert(key.to_owned(), (message, event_id));
    }
    assert!(pending_by_key.is_empty());
    println!(
        "rtc_restored_summary_accepted count={} elapsed_ms={}",
        accepted.len(),
        started.elapsed().as_millis()
    );

    let mut transfer = Worker::start(env!("CARGO_BIN_EXE_collaboration-msgtransfer"));
    let mut persist_stream = js.get_stream(MessageStage::Persist.stream()).await.unwrap();
    let to_persist = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let count = persist_stream.info().await.unwrap().state.messages;
            assert!(count <= expected as u64, "unexpected persistence events");
            if count == expected as u64 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let mut to_persist = Vec::with_capacity(expected);
        for sequence in 1..=expected as u64 {
            to_persist.push(persist_stream.get_raw_message(sequence).await.unwrap());
        }
        to_persist
    })
    .await
    .expect("accepted summaries did not all reach the persistence stream");
    let mut persist = Worker::start(env!("CARGO_BIN_EXE_collaboration-msgpersist"));
    let delivered = restored_messages(pool, expected).await;
    assert!(transfer.0.try_wait().unwrap().is_none());
    assert!(persist.0.try_wait().unwrap().is_none());
    for row in &delivered {
        let key = row["client_msg_id"].as_str().unwrap();
        assert_eq!(
            (id(&row["message_id"]), id(&row["event_id"])),
            accepted_by_key[key],
            "persisted identity for {key}"
        );
        println!("rtc_restored_summary_row {row}");
    }
    println!(
        "rtc_restored_summary_delivered count={} elapsed_ms={}",
        delivered.len(),
        started.elapsed().as_millis()
    );

    let message_path = format!("/v1/rooms/{room}/messages?limit=50");
    let (status, before_replay) = call_api(&app, Method::GET, &message_path, &actor, None).await;
    assert_eq!(status, StatusCode::OK);
    let call = id(&terminal_call["call_id"]);
    let (message, _) = accepted_by_key[&format!("rtc-summary:{call}")];
    let item = before_replay["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == json!(message))
        .expect("restored summary is visible over HTTP");
    assert_eq!(item["sender_id"], json!(room));
    assert_eq!(item["content_type"], "rtc_call_summary");

    let store_config = MessageStoreConfig::from_env().unwrap();
    let owner_timeout = store_config.owner_ttl + Duration::from_secs(5);
    let store = MessageStore::from_env("collaboration", store_config).unwrap();
    let seq_owner = owner_key(MessageStage::Seq, 0);
    let persist_owner = owner_key(MessageStage::Persist, 0);
    assert!(store.get_raw(&seq_owner).await.unwrap().is_some());
    assert!(store.get_raw(&persist_owner).await.unwrap().is_some());
    let restart = Instant::now();
    drop((app, transfer, persist));
    let app = start_call_server(145).await;
    tokio::time::timeout(owner_timeout, async {
        while store.get_raw(&seq_owner).await.unwrap().is_some()
            || store.get_raw(&persist_owner).await.unwrap().is_some()
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("killed workers' Redis ownership did not expire");
    println!(
        "rtc_restored_summary_owner_expired elapsed_ms={}",
        restart.elapsed().as_millis()
    );
    let (mut transfer, mut persist) = start_workers();
    let mut replay_through = 0;
    for raw in to_persist {
        // Republish the original persistence event so the durable must reapply it to PostgreSQL.
        let ack = js
            .publish(raw.subject, raw.payload)
            .await
            .unwrap()
            .await
            .unwrap();
        assert!(!ack.duplicate);
        replay_through = ack.sequence;
    }
    let mut seq_consumer: jetstream::consumer::PullConsumer = seq
        .get_consumer(&consumer_for(MessageStage::Seq, 0))
        .await
        .unwrap();
    let mut persist_consumer: jetstream::consumer::PullConsumer = persist_stream
        .get_consumer(&consumer_for(MessageStage::Persist, 0))
        .await
        .unwrap();
    let mut dlq = js.get_stream(STREAM_MESSAGE_DLQ).await.unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            assert!(
                transfer.0.try_wait().unwrap().is_none(),
                "restarted Seq exited"
            );
            assert!(
                persist.0.try_wait().unwrap().is_none(),
                "restarted Persist exited"
            );
            let seq = seq_consumer.info().await.unwrap();
            let persist = persist_consumer.info().await.unwrap();
            assert_eq!(
                dlq.info().await.unwrap().state.messages,
                0,
                "message replay DLQ"
            );
            if seq.num_pending == 0
                && seq.num_ack_pending == 0
                && persist.ack_floor.stream_sequence >= replay_through
                && persist.num_pending == 0
                && persist.num_ack_pending == 0
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("workers did not acknowledge the restored replay");
    assert!(transfer.0.try_wait().unwrap().is_none());
    assert!(persist.0.try_wait().unwrap().is_none());
    assert_eq!(
        seq.info().await.unwrap().state.last_sequence,
        expected as u64
    );
    assert_eq!(restored_messages(pool, expected).await, delivered);
    let room_watermarks: Vec<(SnowflakeId, i64)> = sqlx::query_as("SELECT id, last_seq FROM rooms")
        .fetch_all(pool)
        .await
        .unwrap();
    for (room, last_seq) in &room_watermarks {
        assert_eq!(
            store.current_sequence(*room).await.unwrap(),
            *last_seq,
            "room {room} sequence after replay"
        );
    }
    assert_eq!(
        call_api(&app, Method::GET, &message_path, &actor, None)
            .await
            .1["items"],
        before_replay["items"]
    );
    println!("rtc_restored_summary_replayed count={expected} ack_floor={replay_through} stable_messages={} verified_room_sequences={} dlq=0 http_unchanged=true", delivered.len(), room_watermarks.len());
}

async fn restored_messages(pool: &PgPool, expected: usize) -> Vec<Value> {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let (delivered, errors): (i64, i64) = sqlx::query_as(
                "SELECT count(*) FILTER (WHERE outcome = 'delivered'), \
                 count(*) FILTER (WHERE outcome NOT IN ('delivered') OR last_error IS NOT NULL) \
                 FROM rtc_call_summaries",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(errors, 0, "restored summary settlement errors");
            assert!(delivered <= expected as i64);
            if delivered == expected as i64 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("restored summaries did not all reach delivered");
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('call_id', s.call_id::text, 'message_id', m.id::text, \
           'event_id', s.event_id::text, 'client_msg_id', m.client_msg_id, 'room_id', m.room_id::text, \
           'room_seq', m.room_seq, 'content', m.content) \
         FROM rtc_call_summaries s JOIN rtc_calls c ON c.id = s.call_id \
         JOIN messages m ON m.id = s.message_id AND m.room_id = c.room_id AND m.sender_id = c.room_id \
           AND m.client_msg_id = 'rtc-summary:' || s.call_id::text \
           AND m.content_type = 'rtc_call_summary' AND m.sender_platform = 'system' \
           AND m.created_at = c.ended_at \
         ORDER BY s.call_id",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(count, expected as i64, "persisted message denominator");
    assert_eq!(rows.len(), expected, "one linked summary per restored call");
    rows
}

pub(super) async fn verify(pool: &PgPool, identity: &str) {
    let js = prepare_pipeline().await;
    let dependency = required("SYNCWAVE_RTC_FIXTURE_SUMMARY_FAULT");
    let transport = match dependency.as_str() {
        "JetStream" => "SYNCWAVE_NATS_URL",
        "Redis" => "SYNCWAVE_MESSAGE_REDIS_URL",
        _ => panic!("unknown isolated summary dependency"),
    };
    let mut endpoint = url::Url::parse(&required(transport)).unwrap();
    assert_eq!(endpoint.host_str(), Some("127.0.0.1"));
    let target = ([127, 0, 0, 1], endpoint.port().unwrap()).into();
    let (relay, network) = cuttable_authority(target).await;
    endpoint.set_port(Some(relay.port())).unwrap();
    let app =
        start_call_server_with_endpoints(144, None, Some((transport, endpoint.as_str()))).await;
    let caller = required("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
    let registration = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();
    let owner = login_device(&registration, identity, &caller).await;
    let invited = login_device(&registration, identity, &caller).await;
    let member = login_device(&registration, identity, &caller).await;
    let outsider = login_device(&registration, identity, &caller).await;
    befriend(&app, &owner, &invited).await;
    befriend(&app, &owner, &member).await;
    let room = open_group(&app, &owner, &[invited.user, member.user]).await;
    let path = format!("/v1/rooms/{room}/messages");
    let (status, initial) = call_api(&app, Method::GET, &path, &member, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(initial["items"].as_array().unwrap().is_empty());
    let change_token = initial["change_token"].as_str().unwrap();
    let call = start_call(&app, room, &owner, &invited).await;
    let key = format!("rtc-summary:{call}");
    let content =
        "{\"media_kind\":\"video\",\"outcome\":\"unconnected\",\"duration_seconds\":null}";
    let forged = json!({"client_msg_id":key, "content_type":"rtc_call_summary", "content":content});
    let (status, error) = call_api(&app, Method::POST, &path, &owner, Some(forged.clone())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["code"], "invalid_content_type");
    let mut item = forged;
    item["room_id"] = json!(room);
    let (status, result) = call_api(
        &app,
        Method::POST,
        "/v1/messages/batch-send",
        &owner,
        Some(json!({"items":[item]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["items"][0]["error"]["code"], "invalid_content_type");
    let (status, _) = call_api(
        &app,
        Method::POST,
        "/v1/messages/business-notification",
        &owner,
        Some(
            json!({"client_msg_id":key,"sender_id":owner.user,"recv_group_id":room,
            "key":"rtc_call_summary","data":content,"content_type":"rtc_call_summary"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let receipt = json!({"command_id":random_correlation_id()});
    let end_path = format!("/v1/calls/{call}/end");
    network.abort();
    let _ = network.await;
    assert!(tokio::net::TcpStream::connect(relay).await.is_err());
    let ended = call_api(&app, Method::POST, &end_path, &owner, Some(receipt.clone())).await;
    assert_eq!(ended.0, StatusCode::OK);
    let reserved: (SnowflakeId, SnowflakeId) = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let row = sqlx::query_as(
                "SELECT message_id, event_id FROM rtc_call_summaries \
                 WHERE call_id = $1 AND attempts >= 2 AND outcome IS NULL AND message_id IS NOT NULL",
            ).bind(call).fetch_optional(pool).await.unwrap();
            if let Some(reserved) = row { break reserved }
            tokio::time::sleep(Duration::from_millis(75)).await;
        }
    }).await.expect("summary did not retry across dependency cut");
    let mut seq = js.get_stream(MessageStage::Seq.stream()).await.unwrap();
    assert_eq!(seq.info().await.unwrap().state.messages, 0);
    println!("rtc_summary_dependency_cut={dependency} end_committed,stable_ids_reserved,retry_without_publication");

    drop(app);
    let app = start_call_server(145).await;
    let accepted = tokio::time::timeout(Duration::from_secs(35), async {
        loop {
            if let Ok(message) = seq.get_raw_message(1).await {
                break message;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("terminal call did not produce a durable accepted event");
    let event: Value = serde_json::from_slice(&accepted.payload).unwrap();
    let target: (SnowflakeId, SnowflakeId, Option<String>) = sqlx::query_as(
        "SELECT message_id, event_id, outcome FROM rtc_call_summaries WHERE call_id = $1",
    )
    .bind(call)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(target.2, None);
    assert_eq!((target.0, target.1), reserved);
    assert_eq!(event["event_id"], json!(target.1));
    assert_eq!(event["data"]["message_id"], json!(target.0));
    assert_eq!(event["data"]["sender_id"], json!(room));
    let persisted: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE id = $1)")
            .bind(target.0)
            .fetch_one(pool)
            .await
            .unwrap();
    assert!(!persisted);
    println!("rtc_summary_durable_acceptance=pending_before_persist");

    drop(app);
    let app = start_call_server(146).await;
    let replay = call_api(&app, Method::POST, &end_path, &owner, Some(receipt)).await;
    assert_eq!(replay, ended);
    js.publish(accepted.subject, accepted.payload)
        .await
        .unwrap()
        .await
        .unwrap();
    let (mut transfer, mut persist) = start_workers();
    wait_for_outcome(pool, call, "delivered").await;
    assert!(transfer.0.try_wait().unwrap().is_none());
    assert!(persist.0.try_wait().unwrap().is_none());
    println!("rtc_summary_restart=collaboration_replaced,accepted_event_replayed,persisted");

    let (status, history) = call_api(&app, Method::GET, &path, &member, None).await;
    assert_eq!(status, StatusCode::OK);
    let items = history["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let message = &items[0];
    assert_eq!(message["id"], json!(target.0));
    assert_eq!(message["sender_id"], json!(room));
    assert_eq!(message["content_type"], "rtc_call_summary");
    assert_eq!(message["content"], content);
    let (platform, options): (String, Value) =
        sqlx::query_as("SELECT sender_platform, options FROM messages WHERE id = $1")
            .bind(target.0)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(event["data"]["metadata"]["sender_platform"], "system");
    assert_eq!(platform, "system");
    assert_eq!(options["is_offline_push"], false);
    let delta_path = format!("{path}?after_change={change_token}");
    let (status, page) = call_api(&app, Method::GET, &delta_path, &member, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["items"], history["items"]);
    assert_eq!(
        call_api(&app, Method::GET, &path, &outsider, None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call_api(
            &app,
            Method::GET,
            &format!("/v1/calls/{call}"),
            &member,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let kick = format!("/v1/rooms/{room}/members/{}?expected_epoch=1", member.user);
    assert_eq!(
        call_api(&app, Method::DELETE, &kick, &owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call_api(&app, Method::GET, &delta_path, &member, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    let closing = open_group(&app, &owner, &[invited.user]).await;
    let closing_call = start_call(&app, closing, &owner, &invited).await;
    let room_path = format!("/v1/rooms/{closing}");
    let (status, detail) = call_api(&app, Method::GET, &room_path, &owner, None).await;
    assert_eq!(status, StatusCode::OK);
    let disband = format!(
        "{room_path}?expected_acl_version={}",
        detail["acl_version"].as_i64().unwrap()
    );
    assert_eq!(
        call_api(&app, Method::DELETE, &disband, &owner, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    wait_for_outcome(pool, closing_call, "room_closed").await;
    assert_eq!(
        call_api(
            &app,
            Method::GET,
            &format!("/v1/rooms/{closing}/messages"),
            &owner,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    println!("rtc_summary_audience=history,room_delta,outsider_denied,removed_epoch_denied,disband_suppressed,forgery_denied");
}
