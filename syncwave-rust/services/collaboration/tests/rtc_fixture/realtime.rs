use super::summary_delivery_fixture;
use super::{
    add_room_member, call_api, call_command, call_page, call_state, callback_key, callback_secret,
    id, isolated_app_listener, login_device, observation_env, page_ids, required, CallApi,
    EndpointSession,
};
use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy},
    stream::Config,
};
use axum::http::{HeaderValue, Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    net::SocketAddr,
    process::{Child, Command},
    time::Duration,
};
use syncwave_platform::{
    id::{random_correlation_id, SnowflakeId},
    rtc_delivery,
};
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
    MaybeTlsStream, WebSocketStream,
};

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const WS_WAIT: Duration = Duration::from_secs(6);
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn rtc_broker() -> jetstream::Context {
    let client = async_nats::ConnectOptions::new()
        .user_and_password(
            required("SYNCWAVE_NATS_USER"),
            required("SYNCWAVE_NATS_PASSWORD"),
        )
        .connect(required("SYNCWAVE_NATS_URL"))
        .await
        .unwrap();
    jetstream::new(client)
}

fn realtime_process(
    app: &CallApi,
    identity: &str,
    binary: &str,
    role: &str,
    password: &str,
) -> Command {
    let root = required("CARGO_TARGET_DIR");
    let mut command = Command::new(format!("{root}/debug/{binary}"));
    command
        .env_remove("SYNCWAVE_POSTGRES_URL")
        .env("SYNCWAVE_REDIS_URL", required("SYNCWAVE_RTC_HEALTH_REDIS"))
        .env(
            "SYNCWAVE_BUSINESS_REDIS_URL",
            required("SYNCWAVE_RTC_REALTIME_REDIS"),
        )
        .env("SYNCWAVE_IDENTITY_INTERNAL_URL", identity)
        .env(
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
            required("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN"),
        )
        .env("SYNCWAVE_COLLABORATION_INTERNAL_URL", &app.base)
        .env(
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
            required("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN"),
        )
        .env("SYNCWAVE_REALTIME_NATS_USER", role)
        .env("SYNCWAVE_REALTIME_NATS_PASSWORD", password);
    command
}

async fn gateway(app: &CallApi, identity: &str, name: &str, instance: u16) -> (u16, Process) {
    let reserved = if name == "rtc-a" {
        isolated_app_listener("SYNCWAVE_RTC_DESKTOP_GATEWAY_PORT")
    } else {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap()
    };
    let bind = reserved.local_addr().unwrap();
    drop(reserved);
    (
        bind.port(),
        gateway_at(app, identity, name, instance, bind).await,
    )
}

async fn gateway_at(
    app: &CallApi,
    identity: &str,
    name: &str,
    instance: u16,
    bind: SocketAddr,
) -> Process {
    let mut process = Process(
        realtime_process(
            app,
            identity,
            "realtime-gateway",
            "realtime",
            &required("SYNCWAVE_RTC_GATEWAY_NATS_PASSWORD"),
        )
        .env("SYNCWAVE_NODE_ID", name)
        .env("SYNCWAVE_BIND", bind.to_string())
        .env("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", instance.to_string())
        .spawn()
        .unwrap(),
    );
    timeout(Duration::from_secs(12), async {
        loop {
            assert!(
                process.0.try_wait().unwrap().is_none(),
                "Gateway exited during startup"
            );
            if app
                .http
                .get(format!("http://127.0.0.1:{}/health/ready", bind.port()))
                .send()
                .await
                .is_ok_and(|response| response.status().is_success())
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("RTC Gateway did not become ready");
    process
}

fn spawn_router(app: &CallApi, identity: &str) -> Process {
    Process(
        realtime_process(
            app,
            identity,
            "realtime-rtc-router",
            "realtime-rtc",
            &required("SYNCWAVE_RTC_ROUTER_NATS_PASSWORD"),
        )
        .spawn()
        .unwrap(),
    )
}

async fn socket(app: &CallApi, identity: &str, port: u16, actor: &EndpointSession) -> Socket {
    let ticket = app
        .http
        .post(format!("{identity}/v1/auth/ws-ticket"))
        .bearer_auth(&actor.access)
        .send()
        .await
        .unwrap();
    assert_eq!(ticket.status(), StatusCode::OK);
    let ticket: Value = ticket.json().await.unwrap();
    socket_with_ticket(port, actor, ticket["ticket"].as_str().unwrap()).await
}

async fn socket_with_ticket(port: u16, actor: &EndpointSession, ticket: &str) -> Socket {
    let mut request = format!("ws://127.0.0.1:{port}/ws?ticket={ticket}")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "sec-websocket-protocol",
        HeaderValue::from_static("syncwave.ws.v5"),
    );
    let (mut socket, response) = timeout(WS_WAIT, connect_async(request))
        .await
        .expect("RTC WS handshake timed out")
        .unwrap_or_else(|_| panic!("RTC WS handshake failed"));
    assert_eq!(
        response.headers()["sec-websocket-protocol"],
        "syncwave.ws.v5"
    );
    let ready = timeout(
        WS_WAIT,
        frame(&mut socket, |value| value["type"] == "connection.ready"),
    )
    .await
    .unwrap();
    assert_eq!(ready["user_id"], json!(actor.user));
    socket
}

async fn frame(socket: &mut Socket, wanted: impl Fn(&Value) -> bool) -> Value {
    while let Some(message) = socket.next().await {
        match message.unwrap() {
            Message::Text(text) => {
                let value: Value = serde_json::from_str(text.as_str()).unwrap();
                if wanted(&value) {
                    return value;
                }
            }
            Message::Ping(payload) => socket.send(Message::Pong(payload)).await.unwrap(),
            Message::Close(_) => break,
            _ => {}
        }
    }
    panic!("RTC WS disconnected before the expected frame")
}

async fn call_frame(socket: &mut Socket, call: SnowflakeId, revision: i64) -> Value {
    let call = json!(call);
    let response = timeout(
        WS_WAIT,
        frame(socket, |value| {
            value["type"] == "call.changed"
                && value["data"]["call_id"] == call
                && value["data"]["version"] == revision
        }),
    )
    .await
    .expect("call.changed frame timed out");
    assert_eq!(response["version"], 5);
    id(&response["event_id"]);
    response
}

async fn no_call_frame(socket: &mut Socket, call: SnowflakeId) {
    let call = json!(call);
    assert!(
        timeout(
            Duration::from_millis(550),
            frame(socket, |value| value["type"] == "call.changed"
                && value["data"]["call_id"] == call)
        )
        .await
        .is_err(),
        "ineligible live socket received RTC state"
    );
}

async fn drained(consumer: &mut jetstream::consumer::PullConsumer) {
    timeout(Duration::from_secs(18), async {
        loop {
            let info = consumer.info().await.unwrap();
            if info.num_pending == 0 && info.num_ack_pending == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    })
    .await
    .expect("RTC durable did not drain");
}

pub(super) async fn verify(
    app: &CallApi,
    pool: &PgPool,
    identity: &str,
    room: SnowflakeId,
    actors: [&EndpointSession; 4],
) {
    let [alice, bob, other_device, guest] = actors;
    let admin = async_nats::ConnectOptions::new()
        .user_and_password(
            required("SYNCWAVE_NATS_USER"),
            required("SYNCWAVE_NATS_PASSWORD"),
        )
        .connect(required("SYNCWAVE_NATS_URL"))
        .await
        .unwrap();
    let js = jetstream::new(admin.clone());
    js.create_stream(Config {
        name: rtc_delivery::DLQ_STREAM.into(),
        subjects: vec![rtc_delivery::DLQ_SUBJECT.into()],
        ..Default::default()
    })
    .await
    .unwrap();
    let stream = js.get_stream(rtc_delivery::STREAM).await.unwrap();
    let mut consumer = stream
        .create_consumer(pull::Config {
            durable_name: Some(rtc_delivery::CONSUMER.into()),
            filter_subject: rtc_delivery::SUBJECT.into(),
            ack_policy: AckPolicy::Explicit,
            max_deliver: -1,
            max_ack_pending: 1,
            ack_wait: Duration::from_secs(20),
            deliver_policy: DeliverPolicy::All,
            ..Default::default()
        })
        .await
        .unwrap();
    let mut router = spawn_router(app, identity);
    let target = required("CARGO_TARGET_DIR");
    let _outbox = Process(
        Command::new(format!("{target}/debug/collaboration-outbox"))
            .env("SYNCWAVE_OUTBOX_WORKER_ID", "rtc-ws-proof")
            .spawn()
            .unwrap(),
    );
    drained(&mut consumer).await;
    let (a, mut gateway_a) = gateway(app, identity, "rtc-a", 190).await;
    let (b, _gateway_b) = gateway(app, identity, "rtc-b", 191).await;
    let (mut caller, mut callee, mut other, mut non_recipient) = tokio::join!(
        socket(app, identity, a, alice),
        socket(app, identity, a, bob),
        socket(app, identity, b, other_device),
        socket(app, identity, b, guest),
    );
    let mut hints = admin.subscribe("delivery.rtc.node.>").await.unwrap();
    admin.flush().await.unwrap();
    let result = call_api(app, Method::POST, &format!("/v1/rooms/{room}/calls"), alice,
        Some(json!({"command_id":random_correlation_id(), "media_kind":"audio", "invite_user_ids":[bob.user]}))).await;
    assert_eq!(result.0, StatusCode::CREATED);
    let call = id(&result.1["call_id"]);
    let (caller_view, invite, second_invite) = tokio::join!(
        call_frame(&mut caller, call, 1),
        call_frame(&mut callee, call, 1),
        call_frame(&mut other, call, 1)
    );
    assert_eq!(invite["data"]["my_seat"]["state"], "invited");
    assert_eq!(invite["data"], second_invite["data"]);
    assert_eq!(caller_view["data"]["my_seat"]["on_this_device"], true);
    no_call_frame(&mut non_recipient, call).await;
    assert_eq!(
        call_command(app, call, "accept", bob).await.0,
        StatusCode::OK
    );
    let (winner, losing_device) = tokio::join!(
        call_frame(&mut callee, call, 2),
        call_frame(&mut other, call, 2)
    );
    call_frame(&mut caller, call, 2).await;
    assert_eq!(winner["data"]["my_seat"]["on_this_device"], true);
    assert_eq!(losing_device["data"]["my_seat"]["on_this_device"], false);
    assert_eq!(winner["data"], call_state(app, call, bob).await);
    println!("rtc_desktop_wire_sample={winner}");

    let replays = timeout(WS_WAIT, async {
        let mut replays = std::collections::BTreeMap::new();
        while replays.len() < 2 {
            let message = hints.next().await.unwrap();
            let hint: rtc_delivery::RtcHint = serde_json::from_slice(&message.payload).unwrap();
            if hint.call_id == call && hint.request.scope.min_version == 2 {
                replays.insert(hint.node_id, message);
            }
        }
        replays
    })
    .await
    .expect("RTC Core hints did not reach both nodes");
    let response = app
        .http
        .post(format!("{identity}/v1/auth/logout"))
        .bearer_auth(&other_device.access)
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let stale_b = &replays["rtc-b"];
    admin
        .publish(stale_b.subject.clone(), stale_b.payload.clone())
        .await
        .unwrap();
    admin.flush().await.unwrap();
    no_call_frame(&mut other, call).await;

    let removal = app
        .http
        .delete(format!(
            "{}/v1/rooms/{room}/members/{}?expected_epoch=1",
            app.base, bob.user
        ))
        .bearer_auth(&alice.access)
        .send()
        .await
        .unwrap();
    assert_eq!(removal.status(), StatusCode::NO_CONTENT);
    let stale_a = &replays["rtc-a"];
    admin
        .publish(stale_a.subject.clone(), stale_a.payload.clone())
        .await
        .unwrap();
    admin.flush().await.unwrap();
    no_call_frame(&mut callee, call).await;
    assert!(page_ids(&call_page(app, "/v1/calls/active", bob).await).is_empty());

    caller.close(None).await.unwrap();
    drop(caller);
    let ended = call_command(app, call, "end", alice).await;
    assert_eq!(ended.0, StatusCode::OK);
    let version = ended.1["version"].as_i64().unwrap();
    timeout(WS_WAIT, async {
        loop {
            let published: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM outbox_events WHERE event_type='call.changed' AND aggregate_id=$1 AND aggregate_version=$2 AND status='published')")
                .bind(call).bind(version).fetch_one(pool).await.unwrap();
            if published { break; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }).await.expect("terminal call event was not published");
    drained(&mut consumer).await;
    let _replacement = socket(app, identity, b, alice).await;
    assert!(page_ids(&call_page(app, "/v1/calls/active", alice).await).is_empty());
    assert_eq!(call_state(app, call, alice).await["state"], "ended");
    println!("rtc_ws=two_gateways,four_real_sockets,device_fence,non_recipient,stale_hint_logout_and_removal,snapshot_recovered");

    js.publish(
        rtc_delivery::SUBJECT,
        b"{\"event_type\":\"call.changed\"}".as_slice().into(),
    )
    .await
    .unwrap()
    .await
    .unwrap();
    let mut dlq = js.get_stream(rtc_delivery::DLQ_STREAM).await.unwrap();
    timeout(WS_WAIT, async {
        loop {
            if dlq.info().await.unwrap().state.messages == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("RTC poison event did not reach the real DLQ");
    drained(&mut consumer).await;
    println!("rtc_router_dlq=committed_before_input_ack");
    if let Ok(exchange) = std::env::var("SYNCWAVE_RTC_DESKTOP_EXCHANGE") {
        let exchange = std::path::Path::new(&exchange);
        if std::env::var("SYNCWAVE_RTC_DESKTOP_SIGNAL_ORIGIN").is_ok() {
            let runtime = match std::env::var("SYNCWAVE_RTC_DESKTOP_DEPENDENCY_RESTART").as_deref()
            {
                Ok("Gateway") => Some(&mut gateway_a),
                Ok("RtcRouter") => Some(&mut router),
                _ => None,
            };
            verify_audio_desktop(app, pool, identity, a, exchange, runtime).await;
        } else {
            verify_desktop(app, pool, identity, a, room, alice, &mut router, exchange).await;
        }
    }
}

async fn verify_audio_desktop(
    app: &CallApi,
    pool: &PgPool,
    identity: &str,
    gateway: u16,
    exchange: &std::path::Path,
    runtime: Option<&mut Process>,
) {
    let drain = std::env::var("SYNCWAVE_RTC_DESKTOP_DRAIN").as_deref() == Ok("true");
    let engine_rollback =
        std::env::var("SYNCWAVE_RTC_DESKTOP_ENGINE_ROLLBACK").as_deref() == Ok("true");
    let summary = std::env::var("SYNCWAVE_RTC_DESKTOP_SUMMARY").as_deref() == Ok("true");
    let credential = required("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
    let caller = login_device(&app.http, identity, &credential).await;
    let callee = login_device(&app.http, identity, &credential).await;
    let guest = if std::env::var("SYNCWAVE_RTC_DESKTOP_GROUP").as_deref() == Ok("true") {
        Some(login_device(&app.http, identity, &credential).await)
    } else {
        None
    };
    let mut invitees = vec![callee.user];
    invitees.extend(guest.as_ref().map(|actor| actor.user));
    for &invitee in &invitees {
        sqlx::query("INSERT INTO friendships (user_low,user_high) VALUES ($1,$2)")
            .bind(caller.user.min(invitee))
            .bind(caller.user.max(invitee))
            .execute(pool)
            .await
            .unwrap();
    }
    let room_command = if guest.is_some() {
        json!({"type":"group","name":"RTC desktop group","member_ids":invitees})
    } else {
        json!({"type":"direct","member_ids":invitees})
    };
    let created = call_api(app, Method::POST, "/v1/rooms", &caller, Some(room_command)).await;
    assert_eq!(created.0, StatusCode::CREATED);
    let room = id(&created.1["id"]);
    if summary {
        let mut probe = socket(app, identity, gateway, &caller).await;
        let request_id = random_correlation_id();
        probe.send(Message::Text(json!({
            "type":"message.send", "version":5, "request_id":request_id,
            "room_id":room, "client_msg_id":"forged-rtc-summary", "content_type":"rtc_call_summary",
            "content":"{\"media_kind\":\"audio\",\"outcome\":\"missed\",\"duration_seconds\":null}"
        }).to_string().into())).await.unwrap();
        let rejected = timeout(
            WS_WAIT,
            frame(&mut probe, |value| value["request_id"] == request_id),
        )
        .await
        .unwrap();
        assert_eq!(rejected["type"], "error");
        assert_eq!(rejected["code"], "invalid_content_type");
        probe.close(None).await.unwrap();
        println!("rtc_summary_forged_ws=invalid_content_type");
    }
    let dependency = std::env::var("SYNCWAVE_RTC_DESKTOP_DEPENDENCY_RESTART").ok();
    let outage_room = if matches!(dependency.as_deref(), Some("JetStream" | "RtcRouter")) {
        let host = login_device(&app.http, identity, &credential).await;
        let guest = login_device(&app.http, identity, &credential).await;
        sqlx::query("INSERT INTO friendships (user_low, user_high) VALUES ($1, $2)")
            .bind(host.user.min(guest.user))
            .bind(host.user.max(guest.user))
            .execute(pool)
            .await
            .unwrap();
        let created = call_api(app, Method::POST, "/v1/rooms", &host,
            Some(json!({"type":"group", "name":"RTC broker restart fixture", "member_ids":[guest.user]}))).await;
        assert_eq!(created.0, StatusCode::CREATED);
        Some((host, guest.user, id(&created.1["id"])))
    } else {
        None
    };
    let endpoints = std::env::var_os("SYNCWAVE_RTC_DESKTOP_GATEWAY_PORT")
        .is_none()
        .then(|| {
            json!({"identity": identity, "collaboration": &app.base,
                "realtime": format!("http://127.0.0.1:{gateway}")})
        });
    let failover = std::env::var("SYNCWAVE_RTC_DESKTOP_FAILOVER").as_deref() == Ok("true");
    let drain_operator = if drain {
        let can_write: bool = sqlx::query_scalar(
            "SELECT has_table_privilege(current_user, 'rtc_media_node_drains', 'INSERT, UPDATE, DELETE, TRUNCATE')",
        ).fetch_one(pool).await.unwrap();
        assert!(
            !can_write,
            "the online service cannot modify the operator drain marker"
        );
        let operator = PgPool::connect(&required("SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL"))
            .await
            .unwrap();
        if engine_rollback {
            sqlx::query("INSERT INTO rtc_media_node_drains (node_id) VALUES ('p0-b')")
                .execute(&operator)
                .await
                .unwrap();
        }
        Some(operator)
    } else {
        None
    };
    let provider = |node: &str, credential: &str| {
        let mut fields = json!({
            "mediaKey": required("SYNCWAVE_RTC_LIVEKIT_API_KEY"),
            "mediaSecret": required("SYNCWAVE_RTC_LIVEKIT_API_SECRET"),
            "nodeToken": required(credential),
            "callbackKey": callback_key(node),
            "callbackSecret": callback_secret(node),
        });
        if failover || drain {
            let (bind, token) = observation_env(node);
            fields["observeBind"] = json!(required(bind));
            fields["observeToken"] = json!(required(token));
        }
        fields
    };
    std::fs::write(
        exchange.join("desktop-ready.pending"),
        json!({"caller":caller.username,"callee":callee.username,"room":room,
            "guest": guest.as_ref().map(|actor| &actor.username),
            "endpoints": endpoints,
            "verifyVideo": std::env::var("SYNCWAVE_RTC_DESKTOP_VIDEO").as_deref() == Ok("true"),
            "verifyShare": std::env::var("SYNCWAVE_RTC_DESKTOP_SHARE").as_deref() == Ok("true"),
            "verifySummary": summary,
            "provider": provider("p0-a", "SYNCWAVE_P0_NODE_A_TOKEN"),
            "standby": (failover || drain).then(|| provider("p0-b", "SYNCWAVE_P0_NODE_B_TOKEN")),
        })
        .to_string(),
    )
    .unwrap();
    std::fs::rename(
        exchange.join("desktop-ready.pending"),
        exchange.join("desktop-ready.json"),
    )
    .unwrap();
    if let Some(guest) = guest {
        verify_group_desktop(pool, room, guest.user, exchange).await;
        return;
    }
    if let Some(per_kind) = std::env::var("SYNCWAVE_RTC_DESKTOP_LATENCY_TRIALS")
        .ok()
        .map(|value| {
            value
                .parse::<usize>()
                .expect("valid RTC latency trial count")
        })
        .filter(|count| *count > 0)
    {
        verify_latency_campaign(pool, room, exchange, per_kind, [caller.user, callee.user]).await;
        return;
    }
    if std::env::var("SYNCWAVE_RTC_DESKTOP_TURN_MODE").as_deref() == Ok("turn-tls-untrusted") {
        desktop_step(exchange, "desktop-turn-untrusted-ended").await;
        let (state, never_connected): (String, bool) =
            sqlx::query_as("SELECT state, connected_at IS NULL FROM rtc_calls WHERE room_id=$1")
                .bind(room)
                .fetch_one(pool)
                .await
                .expect("TURN fixture must create one real call");
        assert_eq!(state, "ended");
        assert!(never_connected, "a call with rejected media became active");
        println!("rtc_desktop_turn_untrusted=never_active_then_ended");
        return;
    }
    desktop_step(exchange, "desktop-audio-decoded").await;
    let call: SnowflakeId =
        sqlx::query_scalar("SELECT id FROM rtc_calls WHERE room_id=$1 AND state='active'")
            .bind(room)
            .fetch_one(pool)
            .await
            .expect("real media callbacks did not activate the call");
    std::fs::write(exchange.join("desktop-authority-active"), "active").unwrap();
    if std::env::var_os("SYNCWAVE_RTC_DESKTOP_TURN_RESTART").is_some() {
        let before = call_state(app, call, &caller).await;
        let binding = media_binding(pool, call).await;
        desktop_step(exchange, "desktop-turn-restarted-media-restored").await;
        let after = call_state(app, call, &caller).await;
        assert_eq!(after["state"], "active");
        assert_eq!(after["connected_at"], before["connected_at"]);
        assert_eq!(media_binding(pool, call).await, binding);
        println!("rtc_desktop_turn_restart_authority=original_active_call,original_generation,original_node");
        std::fs::write(exchange.join("desktop-turn-restart-confirmed"), "confirmed").unwrap();
    }
    let drainage = if let Some(operator) = drain_operator {
        let original = media_binding(pool, call).await;
        assert_eq!(original.1, 1);
        let connected_at = call_state(app, call, &caller).await["connected_at"].clone();
        if engine_rollback {
            assert_eq!(original.0, "p0-a");
            let swapped = sqlx::query(
                "UPDATE rtc_media_node_drains SET node_id = 'p0-a', drained_at = statement_timestamp() WHERE node_id = 'p0-b'",
            ).execute(&operator).await.unwrap();
            assert_eq!(swapped.rows_affected(), 1);
        } else {
            sqlx::query("INSERT INTO rtc_media_node_drains (node_id) VALUES ($1)")
                .bind(&original.0)
                .execute(&operator)
                .await
                .unwrap();
        }
        std::fs::write(exchange.join("desktop-drain-active"), "drained").unwrap();
        desktop_step(exchange, "desktop-drain-stable").await;
        assert_eq!(media_binding(pool, call).await, original);
        let state = call_state(app, call, &caller).await;
        assert_eq!(state["state"], "active");
        assert_eq!(state["connected_at"], connected_at);
        println!("rtc_desktop_drain=live_call_kept,generation_1,runtime_read_only");
        std::fs::write(exchange.join("desktop-drain-stable-confirmed"), "confirmed").unwrap();
        Some((operator, original.0))
    } else {
        None
    };
    if let Some(dependency) = dependency {
        verify_active_dependency_restart(
            app,
            pool,
            identity,
            gateway,
            exchange,
            &caller,
            call,
            &dependency,
            outage_room,
            runtime,
        )
        .await;
    }
    desktop_step(exchange, "desktop-audio-ended").await;
    assert_eq!(call_state(app, call, &caller).await["state"], "ended");
    assert_eq!(call_state(app, call, &caller).await["end_reason"], "left");
    println!("rtc_desktop_audio_authority=active_then_left");
    if summary {
        summary_delivery_fixture::wait_for_outcome(pool, call, "delivered").await;
        let (message, duration): (SnowflakeId, i64) = sqlx::query_as(
            "SELECT s.message_id, floor(extract(epoch FROM c.ended_at - c.connected_at))::bigint \
             FROM rtc_call_summaries s JOIN rtc_calls c ON c.id = s.call_id WHERE s.call_id = $1",
        )
        .bind(call)
        .fetch_one(pool)
        .await
        .unwrap();
        std::fs::write(
            exchange.join("desktop-summary.pending"),
            json!({"id":message,"duration":duration}).to_string(),
        )
        .unwrap();
        std::fs::rename(
            exchange.join("desktop-summary.pending"),
            exchange.join("desktop-summary.json"),
        )
        .unwrap();
        desktop_step(exchange, "desktop-summary-visible").await;
        println!("rtc_summary_desktop_authority=connected_duration_and_message_id_verified");
    }
    if let Some((operator, original)) = &drainage {
        let alternate = if original == "p0-a" { "p0-b" } else { "p0-a" };
        sqlx::query("INSERT INTO rtc_media_node_drains (node_id) VALUES ($1)")
            .bind(alternate)
            .execute(operator)
            .await
            .unwrap();
        let (status, _) = call_api(app, Method::POST, &format!("/v1/rooms/{room}/calls"), &caller,
            Some(json!({"command_id":random_correlation_id(), "media_kind":"audio", "invite_user_ids":[]}))).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        let live: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM rtc_calls WHERE room_id = $1 AND state <> 'ended'",
        )
        .bind(room)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(live, 0);
        sqlx::query("DELETE FROM rtc_media_node_drains WHERE node_id = $1")
            .bind(alternate)
            .execute(operator)
            .await
            .unwrap();
        println!("rtc_desktop_drain_all_marked=503,no_call_created");
        std::fs::write(exchange.join("desktop-drain-placement-ready"), "ready").unwrap();
    }
    if std::env::var("SYNCWAVE_RTC_DESKTOP_VIDEO").as_deref() == Ok("true") {
        desktop_step(exchange, "desktop-video-decoded").await;
        let video_call = timeout(Duration::from_secs(5), async {
            loop {
                let current: Option<SnowflakeId> = sqlx::query_scalar("SELECT id FROM rtc_calls WHERE room_id=$1 AND media_kind='video' AND state='active'")
                    .bind(room).fetch_optional(pool).await.unwrap();
                if let Some(current) = current { break current; }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }).await.expect("real video call did not reach active authority");
        let before = if failover {
            Some(call_state(app, video_call, &caller).await)
        } else {
            None
        };
        std::fs::write(exchange.join("desktop-video-authority-active"), "active").unwrap();
        if std::env::var("SYNCWAVE_RTC_DESKTOP_TURN_NAT_REBIND").as_deref() == Ok("true") {
            let initial = call_state(app, video_call, &caller).await;
            let binding = media_binding(pool, video_call).await;
            for endpoint in 0..2 {
                desktop_step(exchange, &format!("desktop-nat-rebound-{endpoint}")).await;
                assert_eq!(media_binding(pool, video_call).await, binding);
                for actor in [&caller, &callee] {
                    let state = call_state(app, video_call, actor).await;
                    assert_eq!(state["state"], "active");
                    assert_eq!(state["connected_at"], initial["connected_at"]);
                    assert_eq!(state["my_seat"]["media_state"], "connected");
                }
                std::fs::write(
                    exchange.join(format!("desktop-nat-rebound-confirmed-{endpoint}")),
                    "confirmed",
                )
                .unwrap();
                println!("rtc_desktop_nat_rebind_authority endpoint={endpoint} original_generation_both_connected");
            }
        }
        if let Some(cycles) = std::env::var("SYNCWAVE_RTC_DESKTOP_CAMERA_ENDURANCE")
            .ok()
            .map(|value| {
                value
                    .parse::<usize>()
                    .expect("valid camera endurance cycle count")
            })
            .filter(|count| *count > 0)
        {
            assert!(cycles <= 300);
            let initial = call_state(app, video_call, &caller).await;
            for cycle in 1..=cycles {
                desktop_step(exchange, &format!("desktop-camera-endurance-{cycle}")).await;
            }
            let final_state = call_state(app, video_call, &caller).await;
            assert_eq!(final_state["state"], "active");
            assert_eq!(final_state["room_generation"], initial["room_generation"]);
            assert_eq!(final_state["connected_at"], initial["connected_at"]);
            println!("rtc_camera_endurance_authority cycles={cycles} active_same_generation");
            std::fs::write(
                exchange.join("desktop-camera-endurance-authority-confirmed"),
                "confirmed",
            )
            .unwrap();
        }
        if let Some((operator, original)) = &drainage {
            desktop_step(exchange, "desktop-drain-bypassed").await;
            let placed = media_binding(pool, video_call).await;
            assert_ne!(&placed.0, original);
            assert_eq!(placed.1, 1);
            let connected_at = call_state(app, video_call, &caller).await["connected_at"].clone();
            if engine_rollback {
                assert_eq!(placed.0, "p0-b");
                let swapped = sqlx::query(
                    "UPDATE rtc_media_node_drains SET node_id = 'p0-b', drained_at = statement_timestamp() WHERE node_id = 'p0-a'",
                ).execute(operator).await.unwrap();
                assert_eq!(swapped.rows_affected(), 1);
            } else {
                sqlx::query("DELETE FROM rtc_media_node_drains WHERE node_id = $1")
                    .bind(original)
                    .execute(operator)
                    .await
                    .unwrap();
            }
            std::fs::write(exchange.join("desktop-drain-cleared"), "clear").unwrap();
            desktop_step(exchange, "desktop-drain-video-stable").await;
            assert_eq!(media_binding(pool, video_call).await, placed);
            let state = call_state(app, video_call, &caller).await;
            assert_eq!(state["state"], "active");
            assert_eq!(state["connected_at"], connected_at);
            if engine_rollback {
                println!("rtc_desktop_engine_rollback=rust_call_active_same_generation_while_rust_draining");
            } else {
                println!("rtc_desktop_drain=new_call_on_alternate,undrain_kept_alternate_call");
            }
            std::fs::write(exchange.join("desktop-drain-video-confirmed"), "confirmed").unwrap();
        }
        if let Some(before) = before {
            desktop_step(exchange, "desktop-failover-recovered").await;
            let after = call_state(app, video_call, &caller).await;
            assert_eq!(after["state"], "active");
            assert_eq!(after["room_generation"], 2);
            assert_eq!(before["room_generation"], 1);
            assert_eq!(after["connected_at"], before["connected_at"]);
            timeout(Duration::from_secs(3), async {
                loop {
                    let a = call_state(app, video_call, &caller).await;
                    let b = call_state(app, video_call, &callee).await;
                    if [a, b]
                        .iter()
                        .all(|view| view["my_seat"]["media_state"] == "connected")
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .expect("both recovered seats must converge in authoritative state");
            println!(
                "rtc_desktop_failover_authority=same_active_call,generation_2,both_seats_connected"
            );
            std::fs::write(exchange.join("desktop-failover-confirmed"), "confirmed").unwrap();
        }
        desktop_step(exchange, "desktop-video-ended").await;
        assert_eq!(call_state(app, video_call, &caller).await["state"], "ended");
        println!("rtc_desktop_video_authority=active_then_left");
    }
    if let Some((_, original)) = drainage {
        desktop_step(exchange, "desktop-drain-returned").await;
        let returned: SnowflakeId = timeout(Duration::from_secs(5), async {
            loop {
                let current = sqlx::query_scalar(
                    "SELECT id FROM rtc_calls WHERE room_id = $1 AND state = 'active'",
                )
                .bind(room)
                .fetch_optional(pool)
                .await
                .unwrap();
                if let Some(current) = current {
                    break current;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the call after clearing drain must reach active authority");
        assert_eq!(media_binding(pool, returned).await, (original, 1));
        std::fs::write(exchange.join("desktop-drain-return-confirmed"), "confirmed").unwrap();
        desktop_step(exchange, "desktop-drain-done").await;
        assert_eq!(call_state(app, returned, &caller).await["state"], "ended");
        println!("rtc_desktop_drain=original_node_reused_for_new_call");
    }
}

pub(super) async fn verify_summary_desktop(app: &CallApi, pool: &PgPool, identity: &str) {
    let js = rtc_broker().await;
    for (name, subject) in [
        (rtc_delivery::STREAM, "events.collaboration.>"),
        (rtc_delivery::DLQ_STREAM, rtc_delivery::DLQ_SUBJECT),
        ("SYNCWAVE_FILES_REF_EVENTS", "events.files.file_reference.>"),
        (
            "SYNCWAVE_NOTIFICATION_FANOUT",
            "events.notification.fanout.>",
        ),
    ] {
        js.create_stream(Config {
            name: name.to_owned(),
            subjects: vec![subject.to_owned()],
            ..Default::default()
        })
        .await
        .unwrap();
    }
    js.get_stream(rtc_delivery::STREAM)
        .await
        .unwrap()
        .create_consumer(pull::Config {
            durable_name: Some(rtc_delivery::CONSUMER.into()),
            filter_subject: rtc_delivery::SUBJECT.into(),
            ack_policy: AckPolicy::Explicit,
            max_deliver: -1,
            max_ack_pending: 1,
            ..Default::default()
        })
        .await
        .unwrap();
    let _router = spawn_router(app, identity);
    let _outbox = Process(
        Command::new(env!("CARGO_BIN_EXE_collaboration-outbox"))
            .spawn()
            .unwrap(),
    );
    let (port, _gateway) = gateway(app, identity, "rtc-a", 190).await;
    let _workers = summary_delivery_fixture::start_workers();
    let _push = Process(
        realtime_process(
            app,
            identity,
            "realtime-push",
            "realtime",
            &required("SYNCWAVE_RTC_GATEWAY_NATS_PASSWORD"),
        )
        .env(
            "SYNCWAVE_MESSAGE_REDIS_URL",
            required("SYNCWAVE_RTC_PUSH_REDIS"),
        )
        .spawn()
        .unwrap(),
    );
    let exchange = required("SYNCWAVE_RTC_DESKTOP_EXCHANGE");
    verify_audio_desktop(
        app,
        pool,
        identity,
        port,
        std::path::Path::new(&exchange),
        None,
    )
    .await;
}

async fn media_binding(pool: &PgPool, call: SnowflakeId) -> (String, i64) {
    sqlx::query_as("SELECT media_node_id, room_generation FROM rtc_calls WHERE id = $1")
        .bind(call)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[allow(clippy::too_many_arguments)]
async fn verify_active_dependency_restart(
    app: &CallApi,
    pool: &PgPool,
    identity: &str,
    gateway: u16,
    exchange: &std::path::Path,
    caller: &EndpointSession,
    call: SnowflakeId,
    dependency: &str,
    outage_room: Option<(EndpointSession, SnowflakeId, SnowflakeId)>,
    mut runtime: Option<&mut Process>,
) {
    let before = call_state(app, call, caller).await;
    assert_eq!(before["state"], "active");
    let published = if outage_room.is_some() {
        let stream = rtc_broker()
            .await
            .get_stream(rtc_delivery::STREAM)
            .await
            .unwrap();
        Some(
            stream
                .get_last_raw_message_by_subject(rtc_delivery::SUBJECT)
                .await
                .unwrap(),
        )
    } else {
        None
    };
    std::fs::write(exchange.join("desktop-dependency-ready"), "ready").unwrap();
    if let Some(process) = runtime.as_deref_mut() {
        desktop_step(exchange, "desktop-dependency-restart").await;
        let old = process.0.id();
        process.0.kill().unwrap();
        process.0.wait().unwrap();
        println!("rtc_dependency_process dependency={dependency} state=down pid={old}");
        std::fs::write(exchange.join("desktop-dependency-down"), "down").unwrap();
    }
    // Wait for the process test to confirm the actual original listener exited.
    desktop_step(exchange, "desktop-dependency-down").await;
    assert_eq!(call_state(app, call, caller).await, before);
    let pending = if let Some((host, guest, room)) = &outage_room {
        let created = call_api(app, Method::POST, &format!("/v1/rooms/{room}/calls"), host,
            Some(json!({"command_id":random_correlation_id(), "media_kind":"audio", "invite_user_ids":[guest]}))).await;
        assert_eq!(created.0, StatusCode::CREATED);
        let call = id(&created.1["call_id"]);
        let event = timeout(Duration::from_secs(10), async {
            loop {
                let found: Option<SnowflakeId> = sqlx::query_scalar(
                    "SELECT id FROM outbox_events WHERE event_type='call.changed' AND aggregate_id=$1 \
                      AND aggregate_version=1 AND (($2 AND status='pending' AND attempts>0) OR (NOT $2 AND status='published'))"
                ).bind(call).bind(dependency == "JetStream").fetch_optional(pool).await.unwrap();
                if let Some(event) = found { break event; }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }).await.expect("durable RTC event did not enter the expected state during the outage");
        if dependency == "RtcRouter" {
            let stream = rtc_broker()
                .await
                .get_stream(rtc_delivery::STREAM)
                .await
                .unwrap();
            let mut consumer: jetstream::consumer::PullConsumer =
                stream.get_consumer(rtc_delivery::CONSUMER).await.unwrap();
            assert!(consumer.info().await.unwrap().num_pending > 0);
            println!(
                "rtc_dependency=RtcRouter durable_event=published_and_pending_while_router_stopped"
            );
        } else {
            println!(
                "rtc_dependency=JetStream durable_event=created_and_pending_retry_during_outage"
            );
        }
        Some((call, event))
    } else {
        None
    };
    desktop_step(exchange, "desktop-dependency-media-observed").await;
    std::fs::write(exchange.join("desktop-dependency-observed"), "verified").unwrap();
    if let Some(process) = runtime {
        *process = match dependency {
            "Gateway" => {
                gateway_at(
                    app,
                    identity,
                    "rtc-a",
                    190,
                    SocketAddr::from(([127, 0, 0, 1], gateway)),
                )
                .await
            }
            "RtcRouter" => spawn_router(app, identity),
            _ => unreachable!("only fixture runtime processes restart here"),
        };
        println!(
            "rtc_dependency_process dependency={dependency} state=up pid={}",
            process.0.id()
        );
        std::fs::write(exchange.join("desktop-dependency-restored"), "restored").unwrap();
    }
    desktop_step(exchange, "desktop-dependency-restored").await;
    if let (Some(published), Some((pending_call, pending_event)), Some((host, _, _))) =
        (published, pending, outage_room.as_ref())
    {
        let mut stream = rtc_broker()
            .await
            .get_stream(rtc_delivery::STREAM)
            .await
            .unwrap();
        assert_eq!(
            stream
                .get_raw_message(published.sequence)
                .await
                .unwrap()
                .payload,
            published.payload
        );
        timeout(Duration::from_secs(15), async {
            loop {
                let delivered: bool =
                    sqlx::query_scalar("SELECT status='published' FROM outbox_events WHERE id=$1")
                        .bind(pending_event)
                        .fetch_one(pool)
                        .await
                        .unwrap();
                if delivered {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .expect("interrupted event did not receive a real PubAck after JetStream restart");
        let last = stream.info().await.unwrap().state.last_sequence;
        let mut copies = 0;
        for sequence in published.sequence + 1..=last {
            let message = stream.get_raw_message(sequence).await.unwrap();
            if message.subject.as_str() == rtc_delivery::SUBJECT {
                let body: Value = serde_json::from_slice(&message.payload).unwrap();
                if body["event_id"] == json!(pending_event) {
                    assert_eq!(body["aggregate_id"], json!(pending_call));
                    copies += 1;
                }
            }
        }
        assert_eq!(copies, 1);
        assert_eq!(
            call_command(app, pending_call, "end", host).await.0,
            StatusCode::OK
        );
        if dependency == "RtcRouter" {
            let mut consumer: jetstream::consumer::PullConsumer =
                stream.get_consumer(rtc_delivery::CONSUMER).await.unwrap();
            drained(&mut consumer).await;
        }
        println!("rtc_dependency={dependency} old_sequence_preserved=true interrupted_event_puback=one_copy");
    }
    let ticket = timeout(Duration::from_secs(15), async {
        loop {
            let gateway_ready = app
                .http
                .get(format!("http://127.0.0.1:{gateway}/health/ready"))
                .send()
                .await;
            if gateway_ready.is_ok_and(|r| r.status().is_success()) {
                let identity_ticket = app
                    .http
                    .post(format!("{identity}/v1/auth/ws-ticket"))
                    .bearer_auth(&caller.access)
                    .send()
                    .await
                    .unwrap();
                if identity_ticket.status() == StatusCode::OK {
                    let body: Value = identity_ticket.json().await.unwrap();
                    break body["ticket"].as_str().unwrap().to_owned();
                }
                assert_eq!(identity_ticket.status(), StatusCode::SERVICE_UNAVAILABLE);
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    })
    .await
    .expect("gateway readiness and real Identity websocket ticket did not recover");
    let mut replacement = socket_with_ticket(gateway, caller, &ticket).await;
    assert!(page_ids(&call_page(app, "/v1/calls/active", caller).await).contains(&call));
    assert_eq!(call_state(app, call, caller).await, before);
    replacement.close(None).await.unwrap();
    std::fs::write(
        exchange.join("desktop-dependency-authority-recovered"),
        "active",
    )
    .unwrap();
    desktop_step(exchange, "desktop-dependency-recovered").await;
    println!("rtc_dependency={dependency} post_restart_ws=ready active_snapshot=preserved");
}

async fn verify_group_desktop(
    pool: &PgPool,
    room: SnowflakeId,
    guest: SnowflakeId,
    exchange: &std::path::Path,
) {
    async fn participant(
        pool: &PgPool,
        room: SnowflakeId,
        guest: SnowflakeId,
    ) -> (SnowflakeId, SnowflakeId, i64, String) {
        sqlx::query_as(
            "SELECT c.id,m.participant_id,m.seat_generation,m.state
               FROM rtc_calls c JOIN rtc_call_members m ON m.call_id=c.id
              WHERE c.room_id=$1 AND m.user_id=$2",
        )
        .bind(room)
        .bind(guest)
        .fetch_one(pool)
        .await
        .unwrap()
    }
    desktop_step(exchange, "desktop-group-connected").await;
    let (call, old_id, old_generation, state) = participant(pool, room, guest).await;
    assert_eq!(state, "joined");
    let joined: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM rtc_call_members WHERE call_id=$1 AND state='joined'",
    )
    .bind(call)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(joined, 3);
    std::fs::write(exchange.join("desktop-group-authority-connected"), "active").unwrap();

    desktop_step(exchange, "desktop-group-removed").await;
    assert_eq!(participant(pool, room, guest).await.3, "revoked");
    std::fs::write(exchange.join("desktop-group-authority-removed"), "revoked").unwrap();
    desktop_step(exchange, "desktop-group-rejoined").await;
    let (_, new_id, new_generation, state) = participant(pool, room, guest).await;
    assert_eq!(state, "joined");
    assert_ne!(new_id, old_id);
    assert!(new_generation > old_generation);
    std::fs::write(exchange.join("desktop-group-authority-rejoined"), "active").unwrap();

    desktop_step(exchange, "desktop-group-ended").await;
    let state: String = sqlx::query_scalar("SELECT state FROM rtc_calls WHERE id=$1")
        .bind(call)
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(state, "ended");
    println!(
        "rtc_desktop_group_authority=three_connected,revoked,new_participant_and_generation,ended"
    );
}

async fn desktop_step(exchange: &std::path::Path, marker: &str) {
    desktop_step_with_limit(exchange, marker, Duration::from_secs(45)).await;
}

async fn desktop_step_with_limit(exchange: &std::path::Path, marker: &str, limit: Duration) {
    timeout(limit, async {
        loop {
            if exchange.join(marker).is_file() {
                break;
            }
            if let Ok(exit) = std::fs::read_to_string(exchange.join("node-exit.txt")) {
                panic!("desktop test exited before {marker}: {}", exit.trim());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("desktop fixture timed out waiting for {marker}"));
}

async fn verify_latency_campaign(
    pool: &PgPool,
    room: SnowflakeId,
    exchange: &std::path::Path,
    per_kind: usize,
    users: [SnowflakeId; 2],
) {
    use std::io::Write;

    assert!((1..=1000).contains(&per_kind));
    let video_only =
        std::env::var("SYNCWAVE_RTC_DESKTOP_LATENCY_VIDEO_ONLY").as_deref() == Ok("true");
    let planned = if video_only { per_kind } else { per_kind * 2 };
    let expiry_trials: Vec<usize> =
        std::env::var("SYNCWAVE_RTC_DESKTOP_LATENCY_EXPIRE_ACCESS_AFTER")
            .ok()
            .map(|value| {
                value
                    .split(',')
                    .map(|trial| trial.parse().expect("valid expiry trial index"))
                    .collect()
            })
            .unwrap_or_default();
    let identity_pool = if expiry_trials.is_empty() {
        None
    } else {
        assert!(
            video_only
                && expiry_trials
                    .iter()
                    .all(|trial| *trial > 0 && *trial < planned)
        );
        Some(
            PgPool::connect(&required("SYNCWAVE_P0_IDENTITY_POSTGRES_URL"))
                .await
                .unwrap(),
        )
    };
    let mut ledger = std::fs::File::create(exchange.join("latency-authority.jsonl")).unwrap();
    let mut previous: Option<SnowflakeId> = None;
    let mut failures = 0;
    for trial in 1..=planned {
        let marker = format!("latency-trial-{trial}");
        let request = format!("{marker}.json");
        desktop_step_with_limit(exchange, &request, Duration::from_secs(60)).await;
        let sample: Value =
            serde_json::from_slice(&std::fs::read(exchange.join(request)).unwrap()).unwrap();
        let media = if !video_only && trial % 2 == 1 {
            "audio"
        } else {
            "video"
        };
        assert_eq!(sample["trial"], trial);
        assert_eq!(sample["mediaKind"], media);
        let created = sample["dial"]["status"]
            .as_u64()
            .is_some_and(|code| (200..300).contains(&code));
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        let rows: Vec<(SnowflakeId, String, String, bool, Option<String>, bool)> = loop {
            let rows: Vec<(SnowflakeId, String, String, bool, Option<String>, bool)> = sqlx::query_as(
                "SELECT c.id, c.media_kind, c.state, c.connected_at IS NOT NULL, c.end_reason, \
                 EXISTS(SELECT 1 FROM rtc_user_slots s WHERE s.call_id=c.id) \
                 FROM rtc_calls c WHERE c.room_id=$1 AND ($2::bigint IS NULL OR c.id>$2) ORDER BY c.id LIMIT 2",
            )
            .bind(room)
            .bind(previous)
            .fetch_all(pool)
            .await
            .unwrap();
            let terminal = rows.iter().all(|row| row.2 == "ended" && !row.5);
            if (terminal && (!created || !rows.is_empty())) || tokio::time::Instant::now() >= until
            {
                break rows;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let can_continue = rows.len() <= 1 && rows.iter().all(|row| row.2 == "ended" && !row.5);
        let passed = can_continue
            && created
            && rows.len() == 1
            && rows[0].1 == media
            && rows[0].3
            && rows[0].4.as_deref() == Some("left");
        if !passed || sample["status"] != "passed" {
            failures += 1;
        }
        let mut expired_sessions = 0;
        if can_continue && expiry_trials.contains(&trial) {
            expired_sessions = sqlx::query(
                "UPDATE sessions SET access_expires_at = clock_timestamp() - interval '1 second' \
                 WHERE user_id = ANY($1) AND revoked_at IS NULL AND access_expires_at > clock_timestamp()",
            )
            .bind(&users[..])
            .execute(identity_pool.as_ref().unwrap())
            .await
            .unwrap()
            .rows_affected();
            assert!(
                expired_sessions >= 2,
                "expected live fixture sessions for both desktops"
            );
        }
        let authority = json!({
            "trial": trial, "mediaKind": media, "passed": passed, "canContinue": can_continue, "expiredFixtureSessions": expired_sessions,
            "calls": rows.iter().map(|(id, kind, state, connected, reason, slot)| json!({
                "id":id, "mediaKind":kind, "state":state, "wasConnected":connected, "endReason":reason, "slotPresent":slot,
            })).collect::<Vec<_>>(),
        });
        if let Some(row) = rows.last() {
            previous = Some(row.0);
        }
        writeln!(ledger, "{authority}").unwrap();
        ledger.flush().unwrap();
        let pending = exchange.join(format!("{marker}-authority.pending"));
        std::fs::write(&pending, authority.to_string()).unwrap();
        std::fs::rename(pending, exchange.join(format!("{marker}-authority.json"))).unwrap();
        assert!(
            can_continue,
            "latency trial {trial} left its call or slot active"
        );
    }
    desktop_step(exchange, "latency-campaign-ended").await;
    println!("rtc_desktop_latency_authority trials={planned} failures={failures}");
}

async fn verify_desktop(
    app: &CallApi,
    pool: &PgPool,
    identity: &str,
    port: u16,
    room: SnowflakeId,
    caller: &EndpointSession,
    router: &mut Process,
    exchange: &std::path::Path,
) {
    let callee = login_device(
        &app.http,
        identity,
        &required("SYNCWAVE_IDENTITY_SERVICE_TOKEN"),
    )
    .await;
    let outsider = login_device(
        &app.http,
        identity,
        &required("SYNCWAVE_IDENTITY_SERVICE_TOKEN"),
    )
    .await;
    add_room_member(pool, room, callee.user, 1, "member").await;
    let ready = json!({"identity":identity,"collaboration":app.base,
        "realtime":format!("http://127.0.0.1:{port}"),"username":callee.username,"outsider_username":outsider.username});
    std::fs::write(exchange.join("desktop-ready.pending"), ready.to_string()).unwrap();
    std::fs::rename(
        exchange.join("desktop-ready.pending"),
        exchange.join("desktop-ready.json"),
    )
    .unwrap();
    desktop_step(exchange, "desktop-authenticated").await;
    for (kind, marker) in [
        ("audio", "desktop-realtime-declined"),
        ("video", "desktop-snapshot-declined"),
    ] {
        if kind == "video" {
            router.0.kill().unwrap();
            router.0.wait().unwrap();
        }
        let started = call_api(app, Method::POST, &format!("/v1/rooms/{room}/calls"), caller,
            Some(json!({"command_id":random_correlation_id(),"media_kind":kind,"invite_user_ids":[callee.user]}))).await;
        assert_eq!(started.0, StatusCode::CREATED);
        let call = id(&started.1["call_id"]);
        desktop_step(exchange, marker).await;
        let state: String = sqlx::query_scalar(
            "SELECT state FROM rtc_call_members WHERE call_id=$1 AND user_id=$2",
        )
        .bind(call)
        .bind(callee.user)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(state, "declined");
        assert_eq!(
            call_command(app, call, "end", caller).await.0,
            StatusCode::OK
        );
        println!(
            "rtc_desktop_decline_confirmed=media_kind:{kind},router_running:{}",
            kind == "audio"
        );
    }
    let still_ringing = call_api(app, Method::POST, &format!("/v1/rooms/{room}/calls"), caller,
        Some(json!({"command_id":random_correlation_id(),"media_kind":"audio","invite_user_ids":[callee.user]}))).await;
    assert_eq!(still_ringing.0, StatusCode::CREATED);
    let call = id(&still_ringing.1["call_id"]);
    desktop_step(exchange, "desktop-account-switched").await;
    assert_eq!(
        call_state(app, call, &callee).await["my_seat"]["state"],
        "invited"
    );
    assert_eq!(call_state(app, call, caller).await["state"], "joining");
    assert_eq!(
        call_command(app, call, "end", caller).await.0,
        StatusCode::OK
    );
    println!("rtc_desktop_account_switch=previous_invitation_still_authoritative");
}
