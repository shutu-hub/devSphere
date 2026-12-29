use axum::{
    body::{to_bytes, Body, Bytes},
    extract::State,
    http::{header, HeaderMap, HeaderValue, Method, Request, StatusCode},
    routing::post,
    Router,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine as _,
};
use hmac::{Hmac, Mac};
use reqwest::Client;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::{HashMap, VecDeque},
    env,
    io::{BufRead, BufReader, Write},
    net::SocketAddr,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    sync::oneshot,
    task::JoinSet,
};
use tower::ServiceExt;

#[path = "rtc_fixture/command_budget.rs"]
mod command_budget_fixture;
#[path = "rtc_fixture/group_call.rs"]
mod group_call_fixture;
#[path = "rtc_fixture/identity_restart.rs"]
mod identity_restart_fixture;
#[path = "rtc_fixture/media_capacity.rs"]
mod media_capacity_fixture;
#[path = "rtc_fixture/media_cpu_affinity.rs"]
mod media_cpu_affinity;
#[cfg(windows)]
#[path = "rtc_fixture/media_pause.rs"]
mod media_pause_fixture;
#[path = "rtc_fixture/outbox.rs"]
mod outbox_fixture;
#[path = "rtc_fixture/publish_quota.rs"]
mod publish_quota_fixture;
#[path = "rtc_fixture/realtime.rs"]
mod realtime_fixture;
#[path = "rtc_fixture/rust_sfu_preflight.rs"]
mod rust_sfu_preflight_fixture;
#[path = "rtc_fixture/signal_recovery.rs"]
mod signal_recovery_fixture;
#[path = "rtc_fixture/summary_delivery.rs"]
mod summary_delivery_fixture;

const LEASE_URI: &str = "/internal/v1/rtc/lease-checks";
const NONCE: &str = "f5f673ca84a05eee783aae3b134aef06";
const PASSWORD: &str = "RTC lease integration fixture password";
const MEDIA_EVENTS_URI: &str = "/internal/v1/rtc/media-events";
const ROOM_OBSERVATIONS_URI: &str = "/internal/v1/rtc/room-observations";

fn test_reconciliation() -> bool {
    env::var("SYNCWAVE_RTC_P1_MEDIA_RECONCILE").as_deref() == Ok("true")
}

fn observation_env(node: &str) -> (&'static str, &'static str) {
    match node {
        "p0-a" => (
            "SYNCWAVE_RTC_FIXTURE_OBSERVE_A_BIND",
            "SYNCWAVE_RTC_FIXTURE_OBSERVE_A_TOKEN",
        ),
        "p0-b" => (
            "SYNCWAVE_RTC_FIXTURE_OBSERVE_B_BIND",
            "SYNCWAVE_RTC_FIXTURE_OBSERVE_B_TOKEN",
        ),
        _ => panic!("unknown fixture media node"),
    }
}

struct PendingObservation {
    room: String,
    captured: oneshot::Sender<(Instant, oneshot::Sender<()>)>,
}

struct ObservationRelay {
    pending: Arc<Mutex<Option<PendingObservation>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ObservationRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl ObservationRelay {
    async fn start(backend: String) -> (String, Self) {
        #[derive(Clone)]
        struct RelayState {
            http: Client,
            backend: String,
            pending: Arc<Mutex<Option<PendingObservation>>>,
        }
        async fn forward(
            State(state): State<RelayState>,
            headers: HeaderMap,
            body: Bytes,
        ) -> (StatusCode, HeaderMap, Bytes) {
            let started = Instant::now();
            let failed = || {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    HeaderMap::new(),
                    Bytes::new(),
                )
            };
            let Some(token) = headers.get(header::AUTHORIZATION) else {
                return failed();
            };
            let Ok(reply) = state
                .http
                .post(&state.backend)
                .header(header::AUTHORIZATION, token)
                .header(header::CONTENT_TYPE, "application/json")
                .body(body)
                .send()
                .await
            else {
                return failed();
            };
            let status = reply.status();
            let mut response_headers = HeaderMap::new();
            if let Some(content_type) = reply.headers().get(header::CONTENT_TYPE) {
                response_headers.insert(header::CONTENT_TYPE, content_type.clone());
            }
            let Ok(body) = reply.bytes().await else {
                return failed();
            };
            let pending = {
                let mut pending = state.pending.lock().unwrap();
                let matching = pending.as_ref().is_some_and(|target| {
                    let Ok(document) = serde_json::from_slice::<Value>(&body) else {
                        return false;
                    };
                    document["rooms"].as_array().is_some_and(|rooms| {
                        rooms.iter().any(|room| {
                            room["room"] == target.room
                                && room["participants"]
                                    .as_array()
                                    .is_some_and(|peers| peers.len() == 1)
                        })
                    })
                });
                if matching {
                    pending.take()
                } else {
                    None
                }
            };
            if let Some(hold) = pending {
                let (release, wait) = oneshot::channel();
                if hold.captured.send((started, release)).is_ok() {
                    let _ = tokio::time::timeout(Duration::from_millis(500), wait).await;
                }
            }
            (status, response_headers, body)
        }
        let pending = Arc::new(Mutex::new(None));
        let state = RelayState {
            http: Client::builder()
                .no_proxy()
                .timeout(Duration::from_millis(600))
                .build()
                .unwrap(),
            backend,
            pending: Arc::clone(&pending),
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = Router::new()
            .route(ROOM_OBSERVATIONS_URI, post(forward))
            .with_state(state);
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (
            format!("http://{address}{ROOM_OBSERVATIONS_URI}"),
            Self { pending, task },
        )
    }

    fn hold_next_partial_room(
        &self,
        call: SnowflakeId,
    ) -> oneshot::Receiver<(Instant, oneshot::Sender<()>)> {
        let (captured, wait) = oneshot::channel();
        let mut pending = self.pending.lock().unwrap();
        assert!(pending.is_none());
        *pending = Some(PendingObservation {
            room: format!("rtc_{call}_1"),
            captured,
        });
        wait
    }
}

async fn configure_observation_fixture() -> HashMap<String, ObservationRelay> {
    let listeners: Vec<_> = (0..2)
        .map(|_| std::net::TcpListener::bind("127.0.0.1:0").unwrap())
        .collect();
    let mut nodes = Vec::new();
    let mut relays = HashMap::new();
    for (node, listener) in ["p0-a", "p0-b"].into_iter().zip(&listeners) {
        let bind = listener.local_addr().unwrap().to_string();
        let token = format!("{}{}", random_correlation_id(), random_correlation_id());
        let (bind_env, token_env) = observation_env(node);
        env::set_var(bind_env, &bind);
        env::set_var(token_env, &token);
        let (url, relay) =
            ObservationRelay::start(format!("http://{bind}{ROOM_OBSERVATIONS_URI}")).await;
        relays.insert(node.to_owned(), relay);
        nodes.push(json!({"node_id": node, "url": url, "token": token}));
    }
    env::set_var("SYNCWAVE_RTC_OBSERVATION_NODES", json!(nodes).to_string());
    relays
}

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing isolated RTC test environment: {name}"))
}

fn isolated_media_command(binary: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(binary);
    command.env_clear();
    #[cfg(windows)]
    command.env("SystemRoot", required("SystemRoot"));
    command
}

fn isolated_app_listener(desktop_port: &str) -> std::net::TcpListener {
    match env::var(desktop_port) {
        Ok(raw) => std::net::TcpListener::bind(("0.0.0.0", raw.parse::<u16>().unwrap())).unwrap(),
        Err(_) => std::net::TcpListener::bind("127.0.0.1:0").unwrap(),
    }
}

fn id(value: &Value) -> SnowflakeId {
    value.as_str().expect("decimal identity").parse().unwrap()
}

async fn check(app: &Router, token: &str, checks: Vec<Value>) -> (StatusCode, Value) {
    let request = Request::post(LEASE_URI)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            json!({"nonce": NONCE, "checks": checks}).to_string(),
        ))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn issue_media(
    app: &Router,
    call: SnowflakeId,
    access: &str,
) -> (StatusCode, HeaderMap, Value) {
    let request = Request::post(format!("/v1/calls/{call}/media-authorization"))
        .header("authorization", format!("Bearer {access}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 64 * 1024).await.unwrap();
    (
        parts.status,
        parts.headers,
        serde_json::from_slice(&bytes).unwrap(),
    )
}

struct CallApi {
    http: Client,
    base: String,
    server: Child,
}

impl Drop for CallApi {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

async fn call_api(
    app: &CallApi,
    method: Method,
    path: &str,
    actor: &EndpointSession,
    input: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = app
        .http
        .request(method, format!("{}{path}", app.base))
        .bearer_auth(&actor.access);
    if let Some(input) = input {
        request = request.json(&input);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    if status == StatusCode::NO_CONTENT {
        return (status, Value::Null);
    }
    (status, response.json().await.unwrap())
}

async fn call_command(
    app: &CallApi,
    call: SnowflakeId,
    action: &str,
    actor: &EndpointSession,
) -> (StatusCode, Value) {
    call_api(
        app,
        Method::POST,
        &format!("/v1/calls/{call}/{action}"),
        actor,
        Some(json!({"command_id": random_correlation_id()})),
    )
    .await
}

async fn call_state(app: &CallApi, call: SnowflakeId, actor: &EndpointSession) -> Value {
    let (status, state) =
        call_api(app, Method::GET, &format!("/v1/calls/{call}"), actor, None).await;
    assert_eq!(status, StatusCode::OK);
    state
}

async fn call_page(app: &CallApi, path: &str, actor: &EndpointSession) -> Value {
    let reply = app
        .http
        .get(format!("{}{path}", app.base))
        .bearer_auth(&actor.access)
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    assert_eq!(reply.headers()[header::CACHE_CONTROL], "no-store");
    reply.json().await.unwrap()
}

fn page_ids(page: &Value) -> Vec<SnowflakeId> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| id(&call["call_id"]))
        .collect()
}

fn test_call_reads() -> bool {
    env::var("SYNCWAVE_RTC_P1_CALL_READS").as_deref() == Ok("true")
}

fn test_call_events() -> bool {
    env::var("SYNCWAVE_RTC_P1_CALL_EVENTS").as_deref() == Ok("true")
}

fn test_call_delivery() -> bool {
    env::var("SYNCWAVE_RTC_P1_CALL_DELIVERY").as_deref() == Ok("true")
}

async fn media_status(app: &CallApi, call: SnowflakeId, actor: &EndpointSession) -> StatusCode {
    call_api(
        app,
        Method::POST,
        &format!("/v1/calls/{call}/media-authorization"),
        actor,
        None,
    )
    .await
    .0
}

async fn start_call_server(instance: u16) -> CallApi {
    start_call_server_for_identity(instance, None).await
}

async fn start_call_server_for_identity(instance: u16, identity: Option<&str>) -> CallApi {
    start_call_server_with_endpoints(instance, identity, None).await
}

async fn start_call_server_with_endpoints(
    instance: u16,
    identity: Option<&str>,
    transport: Option<(&str, &str)>,
) -> CallApi {
    use syncwave_collaboration::message_pipeline::MessageStage;
    let nats = async_nats::ConnectOptions::new()
        .user_and_password(
            required("SYNCWAVE_NATS_USER"),
            required("SYNCWAVE_NATS_PASSWORD"),
        )
        .connect(required("SYNCWAVE_NATS_URL"))
        .await
        .unwrap();
    let js = async_nats::jetstream::new(nats);
    for stage in [MessageStage::Seq, MessageStage::Push] {
        js.get_or_create_stream(async_nats::jetstream::stream::Config {
            name: stage.stream().to_owned(),
            subjects: vec![format!("{}.>", stage.subject_prefix())],
            ..Default::default()
        })
        .await
        .unwrap();
    }
    let reserved = if instance == 144 {
        isolated_app_listener("SYNCWAVE_RTC_DESKTOP_COLLABORATION_PORT")
    } else {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap()
    };
    let bind = reserved.local_addr().unwrap();
    drop(reserved);
    let mut command = Command::new(env!("CARGO_BIN_EXE_collaboration-server"));
    command
        .env("SYNCWAVE_BIND", bind.to_string())
        .env("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", instance.to_string());
    if let Some(identity) = identity {
        command.env("SYNCWAVE_IDENTITY_INTERNAL_URL", identity);
    }
    if let Some((key, endpoint)) = transport {
        command.env(key, endpoint);
    }
    let server = command.spawn().unwrap();
    let mut app = CallApi {
        http: Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap(),
        base: format!("http://127.0.0.1:{}", bind.port()),
        server,
    };
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            assert!(
                app.server.try_wait().unwrap().is_none(),
                "Collaboration exited during startup"
            );
            if app
                .http
                .get(format!("{}/health/ready", app.base))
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
    .expect("Collaboration startup timed out");
    app
}

async fn verify_call_commands(
    app: &CallApi,
    pool: &PgPool,
    ids: &IdGenerator,
    identity: &str,
    caller: &str,
    relays: &HashMap<String, ObservationRelay>,
) {
    let http = Client::builder().no_proxy().build().unwrap();
    let mut alice = login_device(&http, identity, caller).await;
    let bob = login_device(&http, identity, caller).await;
    let bob_other = login_existing_device(&http, identity, caller, &bob.username, "web").await;
    let guest = login_device(&http, identity, caller).await;
    let direct = ids.next().unwrap();
    let group = ids.next().unwrap();
    sqlx::query("INSERT INTO rooms (id, type, created_by) VALUES ($1, 'direct', $2)")
        .bind(direct)
        .bind(alice.user)
        .execute(pool)
        .await
        .unwrap();
    let (low, high) = (alice.user.min(bob.user), alice.user.max(bob.user));
    sqlx::query("INSERT INTO room_pairs (room_id, user_low, user_high) VALUES ($1, $2, $3)")
        .bind(direct)
        .bind(low)
        .bind(high)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO friendships (user_low, user_high) VALUES ($1, $2)")
        .bind(low)
        .bind(high)
        .execute(pool)
        .await
        .unwrap();
    add_room_member(pool, direct, alice.user, 1, "member").await;
    add_room_member(pool, direct, bob.user, 1, "member").await;
    sqlx::query("INSERT INTO rooms (id, type, name, created_by) VALUES ($1, 'group', 'RTC command fixture', $2)")
        .bind(group).bind(alice.user).execute(pool).await.unwrap();
    add_room_member(pool, group, alice.user, 1, "owner").await;
    add_room_member(pool, group, bob.user, 1, "member").await;
    add_room_member(pool, group, guest.user, 1, "member").await;

    let direct_url = format!("/v1/rooms/{direct}/calls");
    let group_url = format!("/v1/rooms/{group}/calls");
    let check_reads = test_call_reads();
    if check_reads {
        for path in ["/v1/calls/active", direct_url.as_str()] {
            let (status, state) = call_api(app, Method::GET, path, &alice, None).await;
            println!(
                "rtc_call_read_initial_status={} path={}",
                status.as_u16(),
                if path == "/v1/calls/active" {
                    "active"
                } else {
                    "history"
                }
            );
            assert_eq!(status, StatusCode::OK);
            assert_eq!(state, json!({"items": [], "next_cursor": null}));
        }
    }
    let create = json!({"command_id": random_correlation_id(), "media_kind": "audio"});
    let first = call_api(app, Method::POST, &direct_url, &alice, Some(create.clone())).await;
    assert_eq!(first.0, StatusCode::CREATED, "{:?}", first.1);
    let call = id(&first.1["call_id"]);
    assert_eq!(first.1["version"], 1);
    if test_call_delivery() {
        let url = format!("{}/internal/v1/rtc/calls/{call}/audience", app.base);
        let response = app
            .http
            .post(url)
            .bearer_auth(required("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN"))
            .json(&json!({"room_id": direct, "min_version": 1}))
            .send()
            .await
            .unwrap();
        println!(
            "rtc_realtime_audience_initial_status={}",
            response.status().as_u16()
        );
        assert_eq!(response.status(), StatusCode::OK);
        let accounts: Vec<SnowflakeId> = response.json().await.unwrap();
        assert_eq!(
            accounts
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>(),
            [alice.user, bob.user].into_iter().collect()
        );
    }
    if test_call_events() {
        let records: Vec<Value> = sqlx::query_scalar("SELECT payload FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'call.changed' AND aggregate_version = 1")
            .bind(call).fetch_all(pool).await.unwrap();
        println!("rtc_call_create_outbox_rows={}", records.len());
        assert_eq!(records, vec![json!({"room_id": direct})]);
    }
    assert_eq!(call_state(app, call, &bob).await["state"], "ringing");
    if check_reads {
        for endpoint in [&alice, &bob, &bob_other] {
            let page = call_page(app, "/v1/calls/active", endpoint).await;
            assert_eq!(page_ids(&page), [call]);
            assert_eq!(page["items"][0], call_state(app, call, endpoint).await);
        }
        assert!(page_ids(&call_page(app, "/v1/calls/active", &guest).await).is_empty());
    }
    assert_eq!(media_status(app, call, &alice).await, StatusCode::FORBIDDEN);
    let replay = call_api(app, Method::POST, &direct_url, &alice, Some(create.clone())).await;
    assert_eq!(replay, first);
    let mut changed = create;
    changed["media_kind"] = json!("video");
    let conflict = call_api(app, Method::POST, &direct_url, &alice, Some(changed)).await;
    assert_eq!(conflict.0, StatusCode::CONFLICT);
    assert_eq!(conflict.1["error"]["code"], "rtc_command_conflict");
    let busy = call_api(app, Method::POST, &group_url, &alice,
        Some(json!({"command_id": random_correlation_id(), "media_kind": "audio", "invite_user_ids": [bob.user]}))).await;
    assert_eq!(busy.0, StatusCode::CONFLICT);
    assert_eq!(busy.1["error"]["code"], "rtc_busy");
    assert_eq!(
        call_api(app, Method::GET, &format!("/v1/calls/{call}"), &guest, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    let accept_url = format!("/v1/calls/{call}/accept");
    let desktop_command = json!({"command_id": random_correlation_id()});
    let web_command = json!({"command_id": random_correlation_id()});
    let (desktop, web) = tokio::join!(
        call_api(
            app,
            Method::POST,
            &accept_url,
            &bob,
            Some(desktop_command.clone())
        ),
        call_api(
            app,
            Method::POST,
            &accept_url,
            &bob_other,
            Some(web_command.clone())
        ),
    );
    let (winner, loser, accepted, refused, winning_command) = if desktop.0 == StatusCode::OK {
        (&bob, &bob_other, desktop, web, desktop_command)
    } else {
        (&bob_other, &bob, web, desktop, web_command)
    };
    assert_eq!(accepted.0, StatusCode::OK);
    assert_eq!(accepted.1["version"], 2);
    assert_eq!(refused.0, StatusCode::CONFLICT);
    let replay = call_api(
        app,
        Method::POST,
        &accept_url,
        winner,
        Some(winning_command.clone()),
    )
    .await;
    assert_eq!(replay, accepted);
    let other_device = call_api(app, Method::POST, &accept_url, loser, Some(winning_command)).await;
    assert_eq!(other_device.0, StatusCode::CONFLICT);
    assert_eq!(other_device.1["error"]["code"], "rtc_command_conflict");
    let view = call_state(app, call, winner).await;
    assert_eq!(view["state"], "joining");
    assert_eq!(view["my_seat"]["on_this_device"], true);
    if test_call_delivery() {
        verify_delivery_projection(app, ids, direct, call, winner, loser, &guest).await;
    }
    assert_eq!(
        call_state(app, call, loser).await["my_seat"]["on_this_device"],
        false
    );
    if check_reads {
        for (endpoint, bound) in [(winner, true), (loser, false)] {
            let page = call_page(app, "/v1/calls/active", endpoint).await;
            assert_eq!(page_ids(&page), [call]);
            assert_eq!(page["items"][0]["my_seat"]["on_this_device"], bound);
        }
    }
    assert_eq!(media_status(app, call, &alice).await, StatusCode::OK);
    assert_eq!(media_status(app, call, winner).await, StatusCode::OK);
    assert_eq!(media_status(app, call, loser).await, StatusCode::FORBIDDEN);
    if env::var("SYNCWAVE_RTC_MEDIA_EXPIRY_BOUNDARY").as_deref() == Ok("true") {
        verify_media_expiry_boundary(app, identity, call, &mut alice).await;
    }
    assert_eq!(
        call_command(app, call, "end", loser).await.0,
        StatusCode::FORBIDDEN
    );
    if let Ok(binary) = env::var("SYNCWAVE_RTC_P0_CANDIDATE") {
        end_call_with_media(app, call, &alice, winner, &binary, None).await;
    } else {
        assert_eq!(
            call_command(app, call, "end", winner).await.0,
            StatusCode::OK
        );
    }
    assert_eq!(call_state(app, call, winner).await["state"], "ended");
    if check_reads {
        assert!(page_ids(&call_page(app, "/v1/calls/active", winner).await).is_empty());
    }
    assert_eq!(media_status(app, call, winner).await, StatusCode::FORBIDDEN);
    let slots: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM rtc_user_slots WHERE call_id = $1")
        .bind(call)
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(slots, 0);

    let create = || json!({"command_id": random_correlation_id(), "media_kind": "audio"});
    let (status, ringing) = call_api(app, Method::POST, &direct_url, &alice, Some(create())).await;
    assert_eq!(status, StatusCode::CREATED);
    let expired_call = id(&ringing["call_id"]);
    sqlx::query("UPDATE rtc_calls SET ring_deadline = now() - interval '1 second' WHERE id = $1")
        .bind(expired_call)
        .execute(pool)
        .await
        .unwrap();
    if check_reads {
        assert!(page_ids(&call_page(app, "/v1/calls/active", &bob).await).is_empty());
    }
    assert_eq!(
        call_command(app, expired_call, "accept", &bob).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call_state(app, expired_call, &bob).await["end_reason"],
        "missed"
    );
    let (status, ringing) = call_api(app, Method::POST, &direct_url, &alice, Some(create())).await;
    assert_eq!(status, StatusCode::CREATED);
    let declined = id(&ringing["call_id"]);
    assert_eq!(
        call_command(app, declined, "decline", &bob).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call_state(app, declined, &alice).await["end_reason"],
        "declined"
    );
    let (status, ringing) = call_api(app, Method::POST, &direct_url, &alice, Some(create())).await;
    assert_eq!(status, StatusCode::CREATED);
    let cancelled = id(&ringing["call_id"]);
    assert_eq!(
        call_command(app, cancelled, "cancel", &alice).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call_state(app, cancelled, &alice).await["end_reason"],
        "cancelled"
    );
    if check_reads {
        verify_history_pages(
            app,
            pool,
            direct,
            group,
            &bob,
            &bob_other,
            [cancelled, declined, expired_call, call],
        )
        .await;
    }

    let group_request = json!({"command_id": random_correlation_id(), "media_kind": "audio", "invite_user_ids": [guest.user, bob.user]});
    let (status, group_call) =
        call_api(app, Method::POST, &group_url, &alice, Some(group_request)).await;
    assert_eq!(status, StatusCode::CREATED);
    let group_call = id(&group_call["call_id"]);
    assert_eq!(
        call_state(app, group_call, &guest).await["my_seat"]["state"],
        "invited"
    );
    assert_eq!(
        call_command(app, group_call, "accept", &bob).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call_command(app, group_call, "end", &bob).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call_command(app, group_call, "leave", &alice).await.0,
        StatusCode::OK
    );
    assert_eq!(call_state(app, group_call, &bob).await["state"], "joining");
    if check_reads {
        assert!(page_ids(&call_page(app, "/v1/calls/active", &alice).await).is_empty());
        assert_eq!(
            page_ids(&call_page(app, "/v1/calls/active", &bob).await),
            [group_call]
        );
    }
    assert_eq!(media_status(app, group_call, &bob).await, StatusCode::OK);
    assert_eq!(
        media_status(app, group_call, &alice).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call_command(app, group_call, "leave", &bob).await.0,
        StatusCode::OK
    );
    assert_eq!(call_state(app, group_call, &guest).await["state"], "ended");

    let (status, waiting) = call_api(app, Method::POST, &group_url, &alice,
        Some(json!({"command_id": random_correlation_id(), "media_kind": "video", "invite_user_ids": [bob.user]}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let waiting = id(&waiting["call_id"]);
    assert_eq!(
        call_command(app, waiting, "accept", &bob).await.0,
        StatusCode::OK
    );
    for (endpoint, expected_seat, expected_call) in
        [(&alice, "left", "joining"), (&bob, "left", "ended")]
    {
        sqlx::query("UPDATE rtc_call_members SET media_deadline = clock_timestamp() - interval '1 second' WHERE call_id = $1 AND user_id = $2")
            .bind(waiting).bind(endpoint.user).execute(pool).await.unwrap();
        assert_eq!(
            media_status(app, waiting, endpoint).await,
            StatusCode::FORBIDDEN
        );
        let state = tokio::time::timeout(Duration::from_secs(4), async {
            loop {
                let state = call_state(app, waiting, endpoint).await;
                if state["my_seat"]["state"] == expected_seat {
                    break state;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("Collaboration did not sweep an expired media seat");
        assert_eq!(state["state"], expected_call);
        let occupied: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM rtc_user_slots WHERE user_id = $1)")
                .bind(endpoint.user)
                .fetch_one(pool)
                .await
                .unwrap();
        assert!(!occupied);
        if expected_call == "joining" {
            assert_eq!(media_status(app, waiting, &bob).await, StatusCode::OK);
        } else {
            assert_eq!(state["end_reason"], "media_timeout");
        }
    }
    if env::var("SYNCWAVE_RTC_P1_MEDIA_CALLBACKS").as_deref() == Ok("true") {
        let (status, started) = call_api(app, Method::POST, &group_url, &alice,
            Some(json!({"command_id": random_correlation_id(), "media_kind": "audio", "invite_user_ids": [bob.user, guest.user]}))).await;
        assert_eq!(status, StatusCode::CREATED);
        let call = id(&started["call_id"]);
        assert_eq!(
            call_command(app, call, "accept", &bob).await.0,
            StatusCode::OK
        );
        end_call_with_media(
            app,
            call,
            &alice,
            &bob,
            &required("SYNCWAVE_RTC_P0_CANDIDATE"),
            Some((&guest, relays)),
        )
        .await;
    }
    verify_call_contention(app, direct, &alice, &bob).await;
    if env::var("SYNCWAVE_RTC_P1_GROUP_CONTROLS").as_deref() == Ok("true") {
        group_call_fixture::verify(app, pool, group, [&alice, &bob, &bob_other, &guest]).await;
    }
    if check_reads {
        verify_active_pages_and_revocation(
            app,
            pool,
            ids,
            direct,
            group,
            [&alice, &bob, &guest],
            group_call,
            waiting,
        )
        .await;
    }
    if outbox_fixture::test_summary_sources() {
        outbox_fixture::verify_summary_sources(pool, [call, expired_call, group_call, waiting])
            .await;
        outbox_fixture::verify_atomic_rollback(app, pool, ids, group, &alice).await;
    }
    if test_call_events() {
        let actual_media = env::var("SYNCWAVE_RTC_P1_MEDIA_CALLBACKS").as_deref() == Ok("true");
        outbox_fixture::verify_sources(pool, call, expired_call, waiting, actual_media).await;
        if !outbox_fixture::test_summary_sources() {
            outbox_fixture::verify_atomic_rollback(app, pool, ids, group, &alice).await;
        }
        outbox_fixture::verify_transport(pool).await;
        if env::var("SYNCWAVE_RTC_P1_CALL_REALTIME").as_deref() == Ok("true") {
            realtime_fixture::verify(
                app,
                pool,
                identity,
                group,
                [&alice, &bob, &bob_other, &guest],
            )
            .await;
        }
    }
    println!("rtc_commands=direct_group_idempotency_race_timeout_passed");
}

async fn verify_media_expiry_boundary(
    app: &CallApi,
    identity: &str,
    call: SnowflakeId,
    actor: &mut EndpointSession,
) {
    let identity_pool = PgPool::connect(&required("SYNCWAVE_P0_IDENTITY_POSTGRES_URL"))
        .await
        .unwrap();
    let mut observed = false;
    for _ in 0..3 {
        let now: chrono::DateTime<chrono::Utc> = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&identity_pool)
            .await
            .unwrap();
        let next_second = 1_000_000 - u64::from(now.timestamp_subsec_micros());
        tokio::time::sleep(Duration::from_micros(next_second + 20_000)).await;
        let expiry: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
            "UPDATE sessions SET access_expires_at = date_trunc('second', clock_timestamp()) + interval '900 milliseconds' \
             WHERE id=$1 RETURNING access_expires_at",
        ).bind(actor.session).fetch_one(&identity_pool).await.unwrap();
        let status = media_status(app, call, actor).await;
        let checked: chrono::DateTime<chrono::Utc> = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&identity_pool)
            .await
            .unwrap();
        if checked < expiry && checked.timestamp() == expiry.timestamp() {
            assert_eq!(
                status,
                StatusCode::UNAUTHORIZED,
                "a subsecond access window must request refresh"
            );
            println!(
                "rtc_media_expiry_boundary=401 before_full_precision_expiry residual_ms={}",
                (expiry - checked).num_milliseconds()
            );
            observed = true;
            break;
        }
    }
    assert!(
        observed,
        "did not measure the HTTP outcome before the full-precision expiry"
    );
    let refreshed = app
        .http
        .post(format!("{identity}/v1/auth/refresh"))
        .json(&json!({"refresh_token":actor.refresh}))
        .send()
        .await
        .unwrap();
    assert_eq!(refreshed.status(), StatusCode::OK);
    let body: Value = refreshed.json().await.unwrap();
    actor.access = body["access_token"].as_str().unwrap().to_owned();
    actor.refresh = body["refresh_token"].as_str().unwrap().to_owned();
    assert_eq!(media_status(app, call, actor).await, StatusCode::OK);
    println!("rtc_media_expiry_boundary_refresh=media_authorized_same_device_and_seat");
    identity_pool.close().await;
}

async fn verify_history_pages(
    app: &CallApi,
    pool: &PgPool,
    direct: SnowflakeId,
    group: SnowflakeId,
    bob: &EndpointSession,
    other_device: &EndpointSession,
    expected: [SnowflakeId; 4],
) {
    sqlx::query("UPDATE rtc_calls SET ended_at = (SELECT ended_at FROM rtc_calls WHERE id = $1) WHERE id = $2")
        .bind(expected[0]).bind(expected[1]).execute(pool).await.unwrap();
    let url = format!("/v1/rooms/{direct}/calls");
    let first = call_page(app, &format!("{url}?limit=1"), bob).await;
    assert_eq!(page_ids(&first), expected[..1]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let newer = call_api(
        app,
        Method::POST,
        &url,
        bob,
        Some(json!({"command_id":random_correlation_id(),"media_kind":"video"})),
    )
    .await;
    assert_eq!(newer.0, StatusCode::CREATED);
    let newer = id(&newer.1["call_id"]);
    assert_eq!(
        call_command(app, newer, "cancel", bob).await.0,
        StatusCode::OK
    );
    assert_eq!(
        page_ids(&call_page(app, &format!("{url}?limit=1"), bob).await),
        [newer]
    );
    let rest_url = format!("{url}?limit=3&cursor={cursor}");
    let rest = call_page(app, &rest_url, bob).await;
    assert_eq!(page_ids(&rest), expected[1..]);
    assert_eq!(rest["items"][0]["ended_at"], first["items"][0]["ended_at"]);
    assert_eq!(rest["items"][0]["end_reason"], "declined");
    assert_eq!(rest["next_cursor"], Value::Null);
    let mut tampered = cursor.to_owned().into_bytes();
    let signature = tampered.iter().rposition(|b| *b == b'.').unwrap() + 1;
    tampered[signature] = if tampered[signature] == b'A' {
        b'B'
    } else {
        b'A'
    };
    let tampered = String::from_utf8(tampered).unwrap();
    for (path, actor) in [
        (rest_url, other_device),
        (format!("/v1/rooms/{group}/calls?cursor={cursor}"), bob),
        (format!("/v1/calls/active?cursor={cursor}"), bob),
        (format!("{url}?cursor={tampered}"), bob),
    ] {
        let (status, response) = call_api(app, Method::GET, &path, actor, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(response["error"]["code"], "invalid_cursor");
    }
    println!(
        "rtc_call_history=timestamp_tie,new_terminal_between_pages,signed_device_room_view_cursors"
    );
}

async fn verify_active_pages_and_revocation(
    app: &CallApi,
    pool: &PgPool,
    ids: &IdGenerator,
    direct: SnowflakeId,
    group: SnowflakeId,
    actors: [&EndpointSession; 3],
    prior: SnowflakeId,
    not_invited: SnowflakeId,
) {
    let [alice, bob, guest] = actors;
    let group_history = format!("/v1/rooms/{group}/calls");
    let initial_history = page_ids(&call_page(app, &group_history, guest).await);
    assert!(initial_history.contains(&prior));
    assert!(!initial_history.contains(&not_invited));
    let visible = call_page(app, &format!("{group_history}?limit=1"), guest).await;
    assert_eq!(page_ids(&visible), [initial_history[0]]);
    assert_eq!(
        visible["next_cursor"].is_string(),
        initial_history.len() > 1
    );
    let outsider = call_api(
        app,
        Method::GET,
        &format!("/v1/calls/{not_invited}"),
        guest,
        None,
    )
    .await;
    assert_eq!(outsider.0, StatusCode::FORBIDDEN);

    let another_group = ids.next().unwrap();
    sqlx::query("INSERT INTO rooms (id, type, name, created_by) VALUES ($1, 'group', 'RTC paging fixture', $2)")
        .bind(another_group).bind(bob.user).execute(pool).await.unwrap();
    add_room_member(pool, another_group, bob.user, 1, "owner").await;
    add_room_member(pool, another_group, guest.user, 1, "member").await;
    let mut calls = Vec::new();
    for (room, starter) in [(group, alice), (another_group, bob)] {
        let started = call_api(app, Method::POST, &format!("/v1/rooms/{room}/calls"), starter,
            Some(json!({"command_id":random_correlation_id(),"media_kind":"audio","invite_user_ids":[guest.user]}))).await;
        assert_eq!(started.0, StatusCode::CREATED);
        calls.push(id(&started.1["call_id"]));
    }
    let first = call_page(app, "/v1/calls/active?limit=1", guest).await;
    assert_eq!(page_ids(&first), [calls[1]]);
    let active_cursor = first["next_cursor"].as_str().unwrap();
    let next = call_page(
        app,
        &format!("/v1/calls/active?limit=1&cursor={active_cursor}"),
        guest,
    )
    .await;
    assert_eq!(page_ids(&next), [calls[0]]);
    assert_eq!(next["next_cursor"], Value::Null);
    for path in ["/v1/calls/active?limit=0", "/v1/calls/active?limit=101"] {
        assert_eq!(
            call_api(app, Method::GET, path, guest, None).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let anonymous = app
        .http
        .get(format!("{}/v1/calls/active", app.base))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    assert_eq!(
        call_command(app, calls[1], "decline", guest).await.0,
        StatusCode::OK
    );
    assert_eq!(
        page_ids(&call_page(app, "/v1/calls/active", guest).await),
        [calls[0]]
    );
    sqlx::query("DELETE FROM rtc_user_slots WHERE call_id = $1 AND user_id = $2")
        .bind(calls[0])
        .bind(alice.user)
        .execute(pool)
        .await
        .unwrap();
    for actor in [alice, guest] {
        assert!(page_ids(&call_page(app, "/v1/calls/active", actor).await).is_empty());
    }
    assert_eq!(
        call_command(app, calls[0], "end", alice).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call_command(app, calls[1], "end", bob).await.0,
        StatusCode::OK
    );
    let page_before_leave = call_page(app, &format!("{group_history}?limit=1"), guest).await;
    let epoch_cursor = page_before_leave["next_cursor"].as_str().unwrap();
    sqlx::query(
        "UPDATE room_members SET left_at = clock_timestamp() WHERE room_id = $1 AND user_id = $2",
    )
    .bind(group)
    .bind(guest.user)
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(
        call_api(app, Method::GET, &group_history, guest, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    sqlx::query("UPDATE room_members SET left_at = NULL, membership_epoch = membership_epoch + 1 WHERE room_id = $1 AND user_id = $2")
        .bind(group).bind(guest.user).execute(pool).await.unwrap();
    assert!(page_ids(&call_page(app, &group_history, guest).await).is_empty());
    let invalid = call_api(
        app,
        Method::GET,
        &format!("{group_history}?cursor={epoch_cursor}"),
        guest,
        None,
    )
    .await;
    assert_eq!(invalid.0, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.1["error"]["code"], "invalid_cursor");

    let direct_url = format!("/v1/rooms/{direct}/calls");
    let ringing = call_api(
        app,
        Method::POST,
        &direct_url,
        alice,
        Some(json!({"command_id":random_correlation_id(),"media_kind":"audio"})),
    )
    .await;
    assert_eq!(ringing.0, StatusCode::CREATED);
    let ringing = id(&ringing.1["call_id"]);
    assert_eq!(
        page_ids(&call_page(app, "/v1/calls/active", bob).await),
        [ringing]
    );
    let block = app
        .http
        .put(format!("{}/v1/contacts/blocks/{}", app.base, alice.user))
        .bearer_auth(&bob.access)
        .send()
        .await
        .unwrap();
    assert_eq!(block.status(), StatusCode::NO_CONTENT);
    if test_call_delivery() {
        let authority = app
            .http
            .post(format!(
                "{}/internal/v1/rtc/calls/{ringing}/audience",
                app.base
            ))
            .bearer_auth(required("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN"))
            .json(&json!({"room_id":direct,"min_version":1}))
            .send()
            .await
            .unwrap();
        assert_eq!(authority.status(), StatusCode::OK);
        assert_eq!(authority.json::<Value>().await.unwrap(), json!([]));
        println!("rtc_delivery_audience=blocked_direct_empty");
    }
    for endpoint in [alice, bob] {
        assert!(page_ids(&call_page(app, "/v1/calls/active", endpoint).await).is_empty());
        for path in [&direct_url, &format!("/v1/calls/{ringing}")] {
            assert_eq!(
                call_api(app, Method::GET, path, endpoint, None).await.0,
                StatusCode::FORBIDDEN
            );
        }
    }
    assert_eq!(
        call_command(app, ringing, "cancel", alice).await.0,
        StatusCode::OK
    );
    println!("rtc_call_reads=active_pagination,expired_invite,multi_device,decline,slot_release,epoch,block_revocation");
}

async fn verify_call_contention(
    first: &CallApi,
    room: SnowflakeId,
    alice: &EndpointSession,
    bob: &EndpointSession,
) {
    const REPEATS: usize = 12;
    let second = start_call_server(145).await;
    let create_url = format!("/v1/rooms/{room}/calls");
    let create = || json!({"command_id": random_correlation_id(), "media_kind": "audio"});

    for _ in 0..REPEATS {
        let (from_alice, from_bob) = tokio::join!(
            call_api(first, Method::POST, &create_url, alice, Some(create())),
            call_api(&second, Method::POST, &create_url, bob, Some(create())),
        );
        let (winner, cancelling_api, created, rejected) = if from_alice.0 == StatusCode::CREATED {
            (alice, &second, from_alice, from_bob)
        } else {
            (bob, first, from_bob, from_alice)
        };
        assert_eq!(created.0, StatusCode::CREATED);
        assert_eq!(rejected.0, StatusCode::CONFLICT);
        assert_eq!(rejected.1["error"]["code"], "rtc_state_conflict");
        let call = id(&created.1["call_id"]);
        assert_eq!(
            call_command(cancelling_api, call, "cancel", winner).await.0,
            StatusCode::OK
        );
    }

    let mut accepted_first = 0;
    let mut cancelled_first = 0;
    for _ in 0..REPEATS {
        let (status, started) =
            call_api(first, Method::POST, &create_url, alice, Some(create())).await;
        assert_eq!(status, StatusCode::CREATED);
        let call = id(&started["call_id"]);
        let (accepted, cancelled) = tokio::join!(
            call_command(&second, call, "accept", bob),
            call_command(first, call, "cancel", alice),
        );
        if accepted.0 == StatusCode::OK {
            accepted_first += 1;
            assert_eq!(accepted.1["version"], 2);
            assert_eq!(cancelled.0, StatusCode::CONFLICT);
            assert_eq!(
                call_command(first, call, "end", bob).await.0,
                StatusCode::OK
            );
        } else {
            cancelled_first += 1;
            assert_eq!(accepted.0, StatusCode::CONFLICT);
            assert_eq!(cancelled.0, StatusCode::OK);
            assert_eq!(cancelled.1["version"], 2);
            assert_eq!(
                media_status(&second, call, bob).await,
                StatusCode::FORBIDDEN
            );
        }
    }
    println!("rtc_command_contention=servers:2,cross_dials:{REPEATS},accept_cancel:{REPEATS},accepted_first:{accepted_first},cancelled_first:{cancelled_first}");
}

fn assert_grant(reply: &(StatusCode, HeaderMap, Value), bound: &Value, sources: &[&str]) {
    assert_eq!(reply.0, StatusCode::OK);
    assert_eq!(reply.1.get("cache-control").unwrap(), "no-store");
    assert_eq!(reply.2["url"], "wss://p0-a.fixture.invalid/");
    let token = reply.2["token"].as_str().expect("signed media token");
    let claims = token.split('.').nth(1).expect("JWT payload");
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
    let room = format!(
        "rtc_{}_{}",
        bound["call_id"].as_str().unwrap(),
        bound["room_generation"]
    );
    let participant = format!(
        "p_{}_{}",
        bound["participant_id"].as_str().unwrap(),
        bound["seat_generation"]
    );
    assert_eq!(claims["sub"], participant);
    let grant = &claims["video"];
    assert_eq!(grant["room"], room);
    assert_eq!(grant["roomJoin"], true);
    assert_eq!(grant["canPublish"], true);
    assert_eq!(grant["canSubscribe"], true);
    assert_eq!(grant["canPublishData"], false);
    assert_eq!(grant["canUpdateOwnMetadata"], false);
    assert_eq!(grant["canPublishSources"], json!(sources));
    assert_ne!(grant["roomAdmin"], true);
    assert_ne!(grant["roomRecord"], true);
    assert!(claims.get("session_id").is_none());
    let expiry = claims["exp"].as_i64().unwrap();
    let not_before = claims["nbf"].as_i64().unwrap();
    assert!((1..=30).contains(&(expiry - not_before)));
    assert_eq!(
        chrono::DateTime::parse_from_rfc3339(reply.2["expires_at"].as_str().unwrap())
            .unwrap()
            .timestamp(),
        expiry,
    );
}

fn seat_check(
    call_id: SnowflakeId,
    participant_id: SnowflakeId,
    room_generation: i64,
    seat_generation: i64,
) -> Value {
    json!({
        "call_id": call_id, "room_generation": room_generation,
        "participant_id": participant_id, "seat_generation": seat_generation,
    })
}

fn assert_decisions(result: (StatusCode, Value), checks: &[Value], allowed: &[bool]) {
    assert_eq!(result.0, StatusCode::OK, "{:?}", result.1);
    let returned: Vec<_> = checks
        .iter()
        .zip(allowed)
        .map(|(check, allowed)| {
            let mut decision = check.clone();
            decision["allowed"] = json!(allowed);
            decision
        })
        .collect();
    assert_eq!(result.1, json!({"nonce": NONCE, "checks": returned}));
}

struct EndpointSession {
    username: String,
    user: SnowflakeId,
    device: SnowflakeId,
    session: SnowflakeId,
    platform: String,
    access: String,
    refresh: String,
}

async fn login_device(http: &Client, identity: &str, caller: &str) -> EndpointSession {
    let username = format!("rt{}", &random_correlation_id()[..15]);
    let reply = http
        .post(format!("{identity}/v1/auth/register"))
        .json(&json!({"username": username, "password": PASSWORD}))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::CREATED);
    login_existing_device(http, identity, caller, &username, "win32").await
}

async fn login_existing_device(
    http: &Client,
    identity: &str,
    caller: &str,
    username: &str,
    platform: &str,
) -> EndpointSession {
    let reply = http
        .post(format!("{identity}/v1/auth/login"))
        .json(&json!({
            "username": username, "password": PASSWORD,
            "device": {"name": "RTC lease endpoint", "platform": platform},
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    let login: Value = reply.json().await.unwrap();
    let access = login["access_token"].as_str().unwrap().to_owned();
    let reply = http
        .post(format!("{identity}/internal/v1/auth/sessions/verify"))
        .bearer_auth(caller)
        .json(&json!({"access_token": access}))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    let context: Value = reply.json().await.unwrap();
    assert_eq!(context["platform"], platform);
    EndpointSession {
        username: username.to_string(),
        user: id(&context["user_id"]),
        device: id(&context["device_id"]),
        session: id(&context["session_id"]),
        platform: platform.to_owned(),
        access,
        refresh: login["refresh_token"].as_str().unwrap().to_owned(),
    }
}

async fn add_room_member(
    pool: &PgPool,
    room: SnowflakeId,
    user: SnowflakeId,
    epoch: i64,
    role: &str,
) {
    sqlx::query(
        "INSERT INTO room_members (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES ($1, $2, $3, $4, 0, 0)",
    )
    .bind(room)
    .bind(user)
    .bind(epoch)
    .bind(role)
    .execute(pool)
    .await
    .unwrap();
}

async fn verify_delivery_projection(
    app: &CallApi,
    ids: &IdGenerator,
    room: SnowflakeId,
    call: SnowflakeId,
    winner: &EndpointSession,
    other: &EndpointSession,
    guest: &EndpointSession,
) {
    let url = format!("{}/internal/v1/rtc/calls/{call}/delivery", app.base);
    let actual_scope = json!({"room_id": room, "min_version": 1});
    let targets: Vec<_> = [winner, other, guest].into_iter().map(|actor| json!({
        "connection_id": ids.next().unwrap(), "user_id":actor.user, "device_id": actor.device,
        "session_id":actor.session,"platform":actor.platform,"node_generation":ids.next().unwrap(),
    })).collect();
    let request = json!({"scope": actual_scope,"targets": targets});
    let token = required("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let unauthorized = app
        .http
        .post(&url)
        .bearer_auth(&winner.access)
        .json(&request)
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    let authorized = app
        .http
        .post(&url)
        .bearer_auth(&token)
        .json(&request)
        .send()
        .await
        .unwrap();
    assert_eq!(authorized.status(), StatusCode::OK);
    let values: Value = authorized.json().await.unwrap();
    assert_eq!(
        values,
        json!([
            {"connection_id": targets[0]["connection_id"], "call": call_state(app, call, winner).await},
            {"connection_id": targets[1]["connection_id"], "call": call_state(app, call, other).await},
        ])
    );
    let mut wrong = request.clone();
    wrong["targets"][0]["device_id"] = json!(ids.next().unwrap());
    let rejected = app
        .http
        .post(&url)
        .bearer_auth(&token)
        .json(&wrong)
        .send()
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::OK);
    assert_eq!(rejected.json::<Value>().await.unwrap(), json!([values[1]]));
    let mut duplicate = request.clone();
    duplicate["targets"][1]["connection_id"] = duplicate["targets"][0]["connection_id"].clone();
    assert_eq!(
        app.http
            .post(&url)
            .bearer_auth(&token)
            .json(&duplicate)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let mut not_current = request;
    not_current["scope"]["min_version"] = json!(99);
    let stale = app
        .http
        .post(&url)
        .bearer_auth(&token)
        .json(&not_current)
        .send()
        .await
        .unwrap();
    assert_eq!(stale.status(), StatusCode::OK);
    assert_eq!(stale.json::<Value>().await.unwrap(), json!([]));
    println!("rtc_delivery_authority=internal_key,device_binding,non_recipient,connection_uniqueness,version_fence");
}

async fn attach_media_seat(
    pool: &PgPool,
    call: SnowflakeId,
    participant: SnowflakeId,
    auth: &EndpointSession,
) {
    sqlx::query(
        "INSERT INTO rtc_call_members \
          (call_id, user_id, membership_epoch, state, participant_id, seat_generation, session_id, device_id, platform) \
         VALUES ($1, $2, 1, 'joined', $3, 1, $4, $5, 'win32')",
    )
    .bind(call)
    .bind(auth.user)
    .bind(participant)
    .bind(auth.session)
    .bind(auth.device)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO rtc_user_slots (user_id, call_id) VALUES ($1, $2)")
        .bind(auth.user)
        .bind(call)
        .execute(pool)
        .await
        .unwrap();
}

async fn end_call_with_media(
    app: &CallApi,
    call: SnowflakeId,
    caller: &EndpointSession,
    callee: &EndpointSession,
    binary: &str,
    group: Option<(&EndpointSession, &HashMap<String, ObservationRelay>)>,
) {
    let path = format!("/v1/calls/{call}/media-authorization");
    let (first_status, first) = call_api(app, Method::POST, &path, caller, None).await;
    let (second_status, second) = call_api(app, Method::POST, &path, callee, None).await;
    assert_eq!(first_status, StatusCode::OK);
    assert_eq!(second_status, StatusCode::OK);
    assert_eq!(first["url"], second["url"]);
    let (node, node_token) = match first["url"].as_str().unwrap() {
        "wss://p0-a.fixture.invalid/" => ("p0-a", "SYNCWAVE_P0_NODE_A_TOKEN"),
        "wss://p0-b.fixture.invalid/" => ("p0-b", "SYNCWAVE_P0_NODE_B_TOKEN"),
        _ => panic!("unexpected media node"),
    };
    let mut callbacks = if env::var("SYNCWAVE_RTC_P1_MEDIA_CALLBACKS").as_deref() == Ok("true") {
        Some(MediaCallbacks::capture(node).await)
    } else {
        None
    };
    let mut candidate = CandidateNode::start_with_callbacks(
        binary,
        &app.base,
        &required(node_token),
        callbacks.as_ref(),
    );
    candidate.ready(&app.http).await;
    if test_reconciliation() {
        verify_observation_boundary(app, node, node_token, candidate.port, call).await;
    }
    let reconnect = callbacks.is_some() && group.is_none();
    let expire = callbacks.is_some() && group.is_some();
    let mut driver = isolated_media_command(required("SYNCWAVE_RTC_P0_CANDIDATE_DRIVER"))
        .args([
            "-test.run=^TestSyncwaveCandidateCallEnd$",
            "-test.timeout=45s",
            "-test.v",
        ])
        .env("SYNCWAVE_RTC_P1_MEDIA_RECONNECT", reconnect.to_string())
        .env("SYNCWAVE_RTC_P1_MEDIA_EXPIRE", expire.to_string())
        .env("SYNCWAVE_RTC_P0_FIRST_PORT", candidate.port.to_string())
        .env(
            "SYNCWAVE_RTC_P0_FIRST_TOKEN",
            first["token"].as_str().unwrap(),
        )
        .env(
            "SYNCWAVE_RTC_P0_SECOND_TOKEN",
            second["token"].as_str().unwrap(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut control = driver.stdin.take().unwrap();
    let output = driver.stdout.take().unwrap();
    let (markers, mut observed) = tokio::sync::mpsc::unbounded_channel();
    let result = tokio::task::spawn_blocking(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if matches!(
                line.as_str(),
                "SYNCWAVE_P1_RTP_ACTIVE"
                    | "SYNCWAVE_P1_RTP_RECONNECTED"
                    | "SYNCWAVE_P1_RTP_STOPPED"
            ) {
                let _ = markers.send(line);
            } else if line.starts_with("--- FAIL") || line.starts_with("FAIL") {
                eprintln!("{line}");
            }
        }
        driver.wait()
    });
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(9), observed.recv())
            .await
            .unwrap()
            .as_deref(),
        Some("SYNCWAVE_P1_RTP_ACTIVE"),
    );
    if let Some(callbacks) = &mut callbacks {
        let joined = if test_reconciliation() {
            callbacks
                .verify_joined_without_push(app, call, caller, callee)
                .await
        } else {
            callbacks
                .verify_joined(app, call, caller, callee, group.is_some())
                .await
        };
        if reconnect {
            let token = second["token"].as_str().unwrap();
            let claims: Value = serde_json::from_slice(
                &URL_SAFE_NO_PAD
                    .decode(token.split('.').nth(1).unwrap())
                    .unwrap(),
            )
            .unwrap();
            let initial = joined
                .into_iter()
                .find(|event| event.payload()["participant"]["identity"] == claims["sub"])
                .unwrap();
            callbacks
                .verify_recovery(app, call, callee, initial, &mut control)
                .await;
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(6), observed.recv())
                    .await
                    .unwrap()
                    .as_deref(),
                Some("SYNCWAVE_P1_RTP_RECONNECTED")
            );
        } else if let Some((decliner, relays)) = group {
            let stale_probe = relays
                .get(node)
                .map(|relay| (decliner, relay.hold_next_partial_room(call)));
            callbacks
                .verify_expired_group_seat(app, call, caller, callee, &mut control, stale_probe)
                .await;
        }
    }
    let end_requested = Instant::now();
    assert_eq!(
        call_command(
            app,
            call,
            "end",
            if group.is_some() { caller } else { callee }
        )
        .await
        .0,
        StatusCode::OK
    );
    writeln!(control, "{}", json!({"Ended": true})).unwrap();
    drop(control);
    if !expire {
        assert_eq!(
            tokio::time::timeout_at(
                (end_requested + Duration::from_secs(3)).into(),
                observed.recv(),
            )
            .await
            .expect("call exceeded the media stop budget")
            .as_deref(),
            Some("SYNCWAVE_P1_RTP_STOPPED"),
        );
        println!(
            "rtc_call_end_rtp_stop_upper_bound_ms={}",
            end_requested.elapsed().as_millis()
        );
    }
    assert!(
        result.await.unwrap().unwrap().success(),
        "ended call credentials were not consistently rejected"
    );
}

struct CapturedWebhook {
    authorization: HeaderValue,
    content_type: HeaderValue,
    body: Bytes,
}

async fn verify_observation_boundary(
    app: &CallApi,
    node: &str,
    node_token: &str,
    signal_port: u16,
    call: SnowflakeId,
) {
    let (bind, token) = observation_env(node);
    let observations = format!("http://{}{ROOM_OBSERVATIONS_URI}", required(bind));
    let request =
        json!({"nonce": NONCE, "rooms": [format!("rtc_{call}_1"), format!("rtc_{call}_2")]});
    for (url, token, status) in [
        (
            format!("http://127.0.0.1:{signal_port}{ROOM_OBSERVATIONS_URI}"),
            required(token),
            StatusCode::NOT_FOUND,
        ),
        (
            observations.clone(),
            required(node_token),
            StatusCode::UNAUTHORIZED,
        ),
    ] {
        assert_eq!(
            app.http
                .post(url)
                .bearer_auth(token)
                .json(&request)
                .send()
                .await
                .unwrap()
                .status(),
            status
        );
    }
    let reply = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let reply = app
                .http
                .post(&observations)
                .bearer_auth(required(token))
                .json(&request)
                .send()
                .await
                .unwrap();
            if reply.status() != StatusCode::SERVICE_UNAVAILABLE {
                break reply;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("private observations did not become ready after signaling");
    assert_eq!(reply.status(), StatusCode::OK);
    let mut duplicate = request.clone();
    duplicate["rooms"][1] = request["rooms"][0].clone();
    assert_eq!(
        app.http
            .post(&observations)
            .bearer_auth(required(token))
            .json(&duplicate)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let reply: Value = reply.json().await.unwrap();
    assert_eq!(
        reply,
        json!({"nonce": NONCE, "rooms": [
            {"room": request["rooms"][0], "participants": []},
            {"room": request["rooms"][1], "participants": []},
        ]})
    );
    println!("rtc_observation_boundary=private_only,key_scope,duplicates,empty_rooms");
}

impl CapturedWebhook {
    fn payload(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    fn signed_fixture_event(node: &str, payload: Value, issued_at: i64) -> Self {
        let body = serde_json::to_vec(&payload).unwrap();
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&json!({
            "iss": callback_key(node), "iat": issued_at, "nbf": issued_at, "exp": issued_at + 300,
            "sha256": STANDARD.encode(Sha256::digest(&body)),
        })).unwrap());
        let signed = format!("{header}.{claims}");
        let secret = callback_secret(node);
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(signed.as_bytes());
        let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        Self {
            authorization: HeaderValue::from_str(&format!("{signed}.{signature}")).unwrap(),
            content_type: HeaderValue::from_static("application/webhook+json"),
            body: body.into(),
        }
    }

    async fn deliver(&self, app: &CallApi) -> StatusCode {
        app.http
            .post(format!("{}{MEDIA_EVENTS_URI}", app.base))
            .header(header::AUTHORIZATION, &self.authorization)
            .header(header::CONTENT_TYPE, &self.content_type)
            .body(self.body.clone())
            .send()
            .await
            .unwrap()
            .status()
    }
}

fn callback_key(node: &str) -> String {
    format!("fixture-callback-{node}")
}

fn callback_secret(node: &str) -> String {
    required(match node {
        "p0-a" => "SYNCWAVE_RTC_P0_NODE_A_CALLBACK_SECRET",
        "p0-b" => "SYNCWAVE_RTC_P0_NODE_B_CALLBACK_SECRET",
        _ => panic!("unexpected callback node"),
    })
}

struct MediaCallbacks {
    node: String,
    url: String,
    events: tokio::sync::mpsc::Receiver<CapturedWebhook>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for MediaCallbacks {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl MediaCallbacks {
    async fn capture(node: &str) -> Self {
        async fn receive(
            State(events): State<tokio::sync::mpsc::Sender<CapturedWebhook>>,
            headers: HeaderMap,
            body: Bytes,
        ) -> StatusCode {
            let (Some(authorization), Some(content_type)) = (
                headers.get(header::AUTHORIZATION),
                headers.get(header::CONTENT_TYPE),
            ) else {
                return StatusCode::BAD_REQUEST;
            };
            let event = CapturedWebhook {
                authorization: authorization.clone(),
                content_type: content_type.clone(),
                body,
            };
            match events.try_send(event) {
                Ok(()) => StatusCode::NO_CONTENT,
                Err(_) => StatusCode::SERVICE_UNAVAILABLE,
            }
        }
        let (sender, events) = tokio::sync::mpsc::channel(16);
        let router = Router::new()
            .route("/webhook", post(receive))
            .with_state(sender);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/webhook", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            node: node.to_owned(),
            url,
            events,
            server,
        }
    }

    async fn next_event(&mut self, kind: &str) -> CapturedWebhook {
        let event = tokio::time::timeout(Duration::from_secs(4), self.events.recv())
            .await
            .expect("LiveKit webhook was not delivered")
            .unwrap();
        assert_eq!(event.payload()["event"], kind);
        event
    }

    async fn event_transition(
        app: &CallApi,
        call: SnowflakeId,
        actor: &EndpointSession,
        event: &CapturedWebhook,
        expected: &str,
    ) -> Value {
        if !test_reconciliation() {
            assert_eq!(event.deliver(app).await, StatusCode::NO_CONTENT);
            return call_state(app, call, actor).await;
        }
        let start = Instant::now();
        let state = tokio::time::timeout(Duration::from_secs(6), async {
            loop {
                let state = call_state(app, call, actor).await;
                if state["my_seat"]["media_state"] == expected {
                    break state;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("withheld LiveKit callback was not repaired from the node");
        println!(
            "rtc_reconcile_without_push_state={expected} observed_ms={}",
            start.elapsed().as_millis()
        );
        state
    }

    async fn verify_joined_without_push(
        &mut self,
        app: &CallApi,
        call: SnowflakeId,
        caller: &EndpointSession,
        callee: &EndpointSession,
    ) -> Vec<CapturedWebhook> {
        let events = vec![
            self.next_event("participant_joined").await,
            self.next_event("participant_joined").await,
        ];
        println!("rtc_reconcile_withheld=participant_joined:2");
        let start = Instant::now();
        tokio::time::timeout(Duration::from_secs(6), async {
            loop {
                let caller = call_state(app, call, caller).await;
                let callee = call_state(app, call, callee).await;
                if caller["state"] == "active"
                    && caller["my_seat"]["media_state"] == "connected"
                    && callee["my_seat"]["media_state"] == "connected"
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("actual media connected but missing join webhooks were not repaired");
        println!("rtc_reconcile_joined_ms={}", start.elapsed().as_millis());
        let (bind, token) = observation_env(&self.node);
        let url = format!("http://{}{ROOM_OBSERVATIONS_URI}", required(bind));
        let rooms = [format!("rtc_{call}_1"), format!("rtc_{call}_2")];
        let response = app
            .http
            .post(url)
            .bearer_auth(required(token))
            .json(&json!({"nonce": NONCE, "rooms": rooms}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response: Value = response.json().await.unwrap();
        assert_eq!(response["nonce"], NONCE);
        assert_eq!(response["rooms"][0]["room"], rooms[0]);
        assert_eq!(
            response["rooms"][1],
            json!({"room": rooms[1], "participants": []})
        );
        let participants = response["rooms"][0]["participants"].as_array().unwrap();
        assert_eq!(participants.len(), events.len());
        for event in &events {
            let provider = &event.payload()["participant"];
            assert!(participants.iter().any(|participant| {
                participant["identity"] == provider["identity"]
                    && participant["sid"] == provider["sid"]
                    && participant.as_object().unwrap().len() == 3
            }));
        }
        println!("rtc_observation_active_projection=current_generation_only");
        events
    }

    async fn verify_joined(
        &mut self,
        app: &CallApi,
        call: SnowflakeId,
        caller: &EndpointSession,
        callee: &EndpointSession,
        group: bool,
    ) -> Vec<CapturedWebhook> {
        assert_eq!(call_state(app, call, caller).await["state"], "joining");
        let mut previous_identity = None;
        let mut accepted = Vec::new();
        for expected in [if group { "active" } else { "joining" }, "active"] {
            let event = self.next_event("participant_joined").await;
            let payload = event.payload();
            assert_eq!(payload["room"]["name"], format!("rtc_{call}_1"));
            assert_eq!(payload["participant"]["state"], "ACTIVE");
            let identity = payload["participant"]["identity"].as_str().unwrap();
            assert_ne!(Some(identity), previous_identity.as_deref());
            previous_identity = Some(identity.to_owned());
            if accepted.is_empty() {
                self.verify_invalid_events(app, call, caller, &event).await;
            }
            let status = event.deliver(app).await;
            println!(
                "rtc_provider_joined_status={} group={group} expected_state={expected}",
                status.as_u16()
            );
            assert_eq!(status, StatusCode::NO_CONTENT);
            let state = call_state(app, call, caller).await;
            assert_eq!(state["state"], expected);
            assert_eq!(event.deliver(app).await, StatusCode::NO_CONTENT);
            let mut conflicting = payload;
            conflicting["participant"]["sid"] = json!("PA_FixtureConflictingSID");
            let conflict = CapturedWebhook::signed_fixture_event(
                &self.node,
                conflicting,
                chrono::Utc::now().timestamp(),
            );
            assert_eq!(conflict.deliver(app).await, StatusCode::CONFLICT);
            assert_eq!(
                call_state(app, call, caller).await["version"],
                state["version"]
            );
            accepted.push(event);
        }
        for endpoint in [caller, callee] {
            assert_eq!(
                call_state(app, call, endpoint).await["my_seat"]["state"],
                "joined"
            );
        }
        accepted
    }

    async fn verify_invalid_events(
        &self,
        app: &CallApi,
        call: SnowflakeId,
        caller: &EndpointSession,
        event: &CapturedWebhook,
    ) {
        let before = call_state(app, call, caller).await;
        let mut tampered_body = event.body.to_vec();
        tampered_body.push(b' ');
        let tampered = CapturedWebhook {
            authorization: event.authorization.clone(),
            content_type: event.content_type.clone(),
            body: tampered_body.into(),
        };
        assert_eq!(tampered.deliver(app).await, StatusCode::UNAUTHORIZED);
        let now = chrono::Utc::now().timestamp();
        let expired = CapturedWebhook::signed_fixture_event(&self.node, event.payload(), now - 301);
        assert_eq!(expired.deliver(app).await, StatusCode::UNAUTHORIZED);
        let sibling = if self.node == "p0-a" { "p0-b" } else { "p0-a" };
        let foreign = CapturedWebhook::signed_fixture_event(sibling, event.payload(), now);
        assert_eq!(foreign.deliver(app).await, StatusCode::NO_CONTENT);
        let mut old = event.payload();
        old["id"] = json!(format!("EV_{}", random_correlation_id()));
        old["room"]["name"] = json!(format!("rtc_{call}_2"));
        let obsolete = CapturedWebhook::signed_fixture_event(&self.node, old, now);
        assert_eq!(obsolete.deliver(app).await, StatusCode::NO_CONTENT);
        assert_eq!(call_state(app, call, caller).await, before);
    }

    async fn verify_recovery(
        &mut self,
        app: &CallApi,
        call: SnowflakeId,
        callee: &EndpointSession,
        initial: CapturedWebhook,
        control: &mut impl Write,
    ) {
        let state = call_state(app, call, callee).await;
        assert_eq!(state["my_seat"]["media_state"], "connected");
        let original_binding = initial.payload()["participant"].clone();
        writeln!(control, "{}", json!({"Disconnect": true})).unwrap();
        let left = self.next_event("participant_left").await;
        assert_eq!(
            left.payload()["participant"]["sid"],
            original_binding["sid"]
        );
        let reconnecting = Self::event_transition(app, call, callee, &left, "reconnecting").await;
        assert_eq!(reconnecting["state"], "active");
        assert_eq!(reconnecting["my_seat"]["media_state"], "reconnecting");
        if test_call_reads() {
            let snapshot = call_page(app, "/v1/calls/active", callee).await;
            assert_eq!(page_ids(&snapshot), [call]);
            assert_eq!(snapshot["items"][0], reconnecting);
        }
        assert_eq!(
            reconnecting["version"].as_i64().unwrap(),
            state["version"].as_i64().unwrap() + 1
        );

        let now = chrono::Utc::now().timestamp();
        let mut stale_join = initial.payload();
        stale_join["id"] = json!(format!("EV_{}", random_correlation_id()));
        let stale_join = CapturedWebhook::signed_fixture_event(&self.node, stale_join, now);
        assert_eq!(stale_join.deliver(app).await, StatusCode::NO_CONTENT);
        if !test_reconciliation() {
            assert_eq!(left.deliver(app).await, StatusCode::NO_CONTENT);
        }
        assert_eq!(call_state(app, call, callee).await, reconnecting);

        writeln!(control, "{}", json!({"Reconnect": true})).unwrap();
        let new = self.next_event("participant_joined").await;
        assert_eq!(
            new.payload()["participant"]["identity"],
            original_binding["identity"]
        );
        assert_ne!(new.payload()["participant"]["sid"], original_binding["sid"]);
        let connected = Self::event_transition(app, call, callee, &new, "connected").await;
        assert_eq!(connected["my_seat"]["media_state"], "connected");
        assert_eq!(connected["connected_at"], state["connected_at"]);
        if test_call_reads() {
            let snapshot = call_page(app, "/v1/calls/active", callee).await;
            assert_eq!(page_ids(&snapshot), [call]);
            assert_eq!(snapshot["items"][0], connected);
            println!("rtc_call_snapshot=real_media_reconnecting_and_recovered");
        }

        let mut stale_left = left.payload();
        stale_left["id"] = json!(format!("EV_{}", random_correlation_id()));
        let stale_left = CapturedWebhook::signed_fixture_event(
            &self.node,
            stale_left,
            chrono::Utc::now().timestamp(),
        );
        assert_eq!(stale_left.deliver(app).await, StatusCode::NO_CONTENT);
        assert_eq!(call_state(app, call, callee).await, connected);
        println!(
            "rtc_callback_recovery=actual_disconnect,reconnected_sid,late_join_and_leave_fenced"
        );
    }
    async fn verify_expired_group_seat(
        &mut self,
        app: &CallApi,
        call: SnowflakeId,
        caller: &EndpointSession,
        callee: &EndpointSession,
        control: &mut impl Write,
        stale_probe: Option<(
            &EndpointSession,
            oneshot::Receiver<(Instant, oneshot::Sender<()>)>,
        )>,
    ) {
        writeln!(control, "{}", json!({"Disconnect": true})).unwrap();
        let left = self.next_event("participant_left").await;
        let start = Instant::now();
        if let Some((decliner, probe)) = stale_probe {
            let (requested, release) = tokio::time::timeout(Duration::from_secs(5), probe)
                .await
                .expect("node did not produce its real partial snapshot")
                .unwrap();
            let declined = call_command(app, call, "decline", decliner).await;
            assert_eq!(declined.0, StatusCode::OK);
            assert!(requested.elapsed() < Duration::from_millis(400));
            release.send(()).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            let current = call_state(app, call, callee).await;
            assert_eq!(current["version"], declined.1["version"]);
            assert_eq!(current["my_seat"]["media_state"], "connected");
            println!("rtc_reconcile_stale_snapshot=ignored_after_live_version_change");
        }
        let reconnecting = Self::event_transition(app, call, callee, &left, "reconnecting").await;
        assert_eq!(reconnecting["my_seat"]["media_state"], "reconnecting");
        let expired = tokio::time::timeout(Duration::from_secs(18), async {
            loop {
                let state = call_state(app, call, callee).await;
                if state["my_seat"]["state"] == "left" {
                    break state;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("actual group callback seat did not expire");
        let observed = start.elapsed();
        assert!(observed >= Duration::from_secs(15));
        assert_eq!(expired["state"], "active");
        assert_eq!(media_status(app, call, callee).await, StatusCode::FORBIDDEN);
        assert_eq!(media_status(app, call, caller).await, StatusCode::OK);
        assert_eq!(
            call_state(app, call, caller).await["my_seat"]["media_state"],
            "connected"
        );
        println!("rtc_callback_group_timeout_ms={}", observed.as_millis());
    }
}

struct CandidateNode {
    process: std::process::Child,
    port: u16,
    tail: Arc<Mutex<VecDeque<String>>>,
}

#[derive(Default)]
struct CandidateFixtureOptions<'a> {
    callbacks: Option<&'a MediaCallbacks>,
    webhook: Option<(&'a str, &'a str)>,
    observation_node: Option<&'a str>,
    metrics_port: Option<u16>,
    profile: Option<(&'a std::path::Path, u64)>,
    udp_range: Option<(u16, u16)>,
    ice_udp_range: Option<(u16, u16)>,
    go_procs: Option<u16>,
    signal_port: Option<u16>,
    media_ip: Option<std::net::Ipv4Addr>,
    cpu_affinity: Option<(&'a str, usize)>,
    send_side_bwe: bool,
}

impl CandidateNode {
    fn start(binary: &str, authority: &str, node_token: &str) -> Self {
        Self::start_with_callbacks(binary, authority, node_token, None)
    }

    fn start_with_callbacks(
        binary: &str,
        authority: &str,
        node_token: &str,
        callbacks: Option<&MediaCallbacks>,
    ) -> Self {
        Self::start_configured(
            binary,
            authority,
            node_token,
            CandidateFixtureOptions {
                callbacks,
                ..Default::default()
            },
        )
    }

    fn start_configured(
        binary: &str,
        authority: &str,
        node_token: &str,
        options: CandidateFixtureOptions<'_>,
    ) -> Self {
        let port = options.signal_port.unwrap_or_else(|| {
            std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port()
        });
        let udp = match (options.ice_udp_range, options.udp_range) {
            (Some((first, last)), None) => {
                format!("port_range_start: {first}\n  port_range_end: {last}")
            }
            (None, Some((first, last))) if first < last => format!("udp_port: {first}-{last}"),
            (None, Some((port, _))) => format!("udp_port: {port}"),
            (None, None) => {
                let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
                format!("udp_port: {}", socket.local_addr().unwrap().port())
            }
            _ => panic!("choose one fixture media UDP allocation mode"),
        };
        let key = required("SYNCWAVE_RTC_LIVEKIT_API_KEY");
        let secret = required("SYNCWAVE_RTC_LIVEKIT_API_SECRET");
        let media_ip = options.media_ip.unwrap_or(std::net::Ipv4Addr::LOCALHOST);
        let loopback_media = media_ip.is_loopback();
        let bwe = if options.send_side_bwe {
            "  congestion_control:\n    use_send_side_bwe: true\n"
        } else {
            ""
        };
        let mut config = format!(
            "port: {port}\nbind_addresses: [127.0.0.1]\nrtc:\n  {udp}\n  tcp_port: 0\n  node_ip: {media_ip}\n  enable_loopback_candidate: {loopback_media}\n  use_external_ip: false\n  ips:\n    includes: [{media_ip}/32]\n{bwe}keys:\n  {key}: \"{secret}\"\n"
        );
        if let Some((node, url)) = options.webhook.or_else(|| {
            options
                .callbacks
                .map(|callback| (callback.node.as_str(), callback.url.as_str()))
        }) {
            let callback_key = callback_key(node);
            let callback_secret = callback_secret(node);
            config.push_str(&format!("  {callback_key}: \"{callback_secret}\"\nwebhook:\n  api_key: {callback_key}\n  urls: [\"{url}\"]\n  filter_params:\n    include_events: [participant_joined, participant_left, participant_connection_aborted]\n"));
        }
        if let Some(metrics_port) = options.metrics_port {
            config.push_str(&format!("prometheus:\n  port: {metrics_port}\n"));
        }
        let mut command = isolated_media_command(binary);
        if let Some(procs) = options.go_procs {
            command.env("GOMAXPROCS", procs.to_string());
        }
        if let Some((name, seconds)) = options.profile {
            command
                .env("SYNCWAVE_RTC_FIXTURE_PROFILE_NAME", name)
                .env("SYNCWAVE_RTC_FIXTURE_PROFILE_SECONDS", seconds.to_string());
        }
        let observation = options.observation_node.or_else(|| {
            options
                .callbacks
                .filter(|_| test_reconciliation())
                .map(|callbacks| callbacks.node.as_str())
        });
        if let Some(node) = observation {
            let (bind, token) = observation_env(node);
            command
                .env("SYNCWAVE_RTC_OBSERVATION_BIND", required(bind))
                .env("SYNCWAVE_RTC_OBSERVATION_TOKEN", required(token));
        }
        let mut process = command
            .env("LIVEKIT_CONFIG", config)
            .env("SYNCWAVE_RTC_AUTHORITY_URL", authority)
            .env("SYNCWAVE_RTC_AUTHORITY_TOKEN", node_token)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start independent LiveKit process");
        if let Some((role, mask)) = options.cpu_affinity {
            media_cpu_affinity::apply_to_child(&mut process, mask, role);
        }
        let tail = Arc::new(Mutex::new(VecDeque::with_capacity(12)));
        let stdout = process.stdout.take().unwrap();
        let stderr = process.stderr.take().unwrap();
        for (reader, tail) in [
            (
                Box::new(stdout) as Box<dyn std::io::Read + Send>,
                Arc::clone(&tail),
            ),
            (
                Box::new(stderr) as Box<dyn std::io::Read + Send>,
                Arc::clone(&tail),
            ),
        ] {
            std::thread::spawn(move || {
                for line in BufReader::new(reader).lines().map_while(Result::ok) {
                    if line.starts_with("SYNCWAVE_RTC_AUDIO_FANOUT_ACTIVE ")
                        || line.starts_with("SYNCWAVE_GO_RTP_EGRESS")
                    {
                        println!("{line}");
                    }
                    let mut messages = tail.lock().unwrap();
                    if messages.len() >= 12 {
                        messages.pop_front();
                    }
                    messages.push_back(line.split('\t').take(4).collect::<Vec<_>>().join("\t"));
                }
            });
        }
        Self {
            process,
            port,
            tail,
        }
    }

    async fn ready(&mut self, http: &Client) {
        let url = format!("http://127.0.0.1:{}/", self.port);
        let result = tokio::time::timeout(Duration::from_secs(6), async {
            loop {
                if let Some(status) = self.process.try_wait().unwrap() {
                    panic!(
                        "LiveKit exited before readiness: {status}, {:?}",
                        self.tail.lock().unwrap()
                    );
                }
                if http
                    .get(&url)
                    .timeout(Duration::from_millis(250))
                    .send()
                    .await
                    .is_ok_and(|reply| reply.status() == StatusCode::OK)
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(70)).await;
            }
        })
        .await;
        assert!(
            result.is_ok(),
            "LiveKit did not become ready: {:?}",
            self.tail.lock().unwrap()
        );
    }
}

impl Drop for CandidateNode {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

async fn cuttable_authority(target: SocketAddr) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = proxy.local_addr().unwrap();
    let network = tokio::spawn(async move {
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                incoming = proxy.accept() => {
                    let (mut downstream, _) = incoming.unwrap();
                    connections.spawn(async move {
                        if let Ok(mut upstream) = TcpStream::connect(target).await {
                            let _ = copy_bidirectional(&mut downstream, &mut upstream).await;
                        }
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
    });
    (address, network)
}

struct RestartedFixturePostgres {
    data: std::path::PathBuf,
    log: std::path::PathBuf,
}

impl Drop for RestartedFixturePostgres {
    fn drop(&mut self) {
        if let Ok(log) = std::fs::File::create(&self.log) {
            let mut command = Command::new("pg_ctl.exe");
            command
                .arg("stop")
                .arg("-D")
                .arg(&self.data)
                .args(["-m", "fast", "-w", "-t", "10"])
                .stderr(Stdio::from(log.try_clone().unwrap()))
                .stdout(Stdio::from(log));
            if !command.status().is_ok_and(|status| status.success()) {
                eprintln!(
                    "could not stop restarted fixture PostgreSQL: {:?}",
                    self.log
                );
            }
        }
    }
}

async fn control_fixture_postgres(restart: bool) -> Option<RestartedFixturePostgres> {
    let data = std::fs::canonicalize(required("SYNCWAVE_RTC_P0_POSTGRES_FIXTURE_DATA")).unwrap();
    assert_eq!(data.file_name().unwrap(), "pgdata");
    assert!(data
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("rtc-group-fixture-"));
    assert!(data.join("PG_VERSION").is_file());
    let port: u16 = required("SYNCWAVE_RTC_P0_POSTGRES_FIXTURE_PORT")
        .parse()
        .unwrap();
    let evidence = std::path::PathBuf::from(required("SYNCWAVE_RTC_P0_POSTGRES_FAULT_EVIDENCE"));
    let restarted = restart.then(|| RestartedFixturePostgres {
        data: data.clone(),
        log: evidence.join("fault-pg-restored-cleanup.log"),
    });
    let output = tokio::task::spawn_blocking(move || {
        let mut command = Command::new("pg_ctl.exe");
        command
            .arg(if restart { "start" } else { "stop" })
            .arg("-D")
            .arg(&data)
            .args(["-w", "-t", "10"]);
        if restart {
            command
                .arg("-l")
                .arg(data.parent().unwrap().join("postgres-restarted.log"))
                .arg("-o")
                .arg(format!("-h 127.0.0.1 -p {port}"));
        } else {
            command.args(["-m", "fast"]);
        }
        let log = evidence.join(if restart {
            "fault-pg-start.log"
        } else {
            "fault-pg-stop.log"
        });
        // pg_ctl can pass inherited output handles to the restarted Windows process.
        // A file sink lets the test wait on pg_ctl without waiting for PostgreSQL to exit.
        let log = std::fs::File::create(log).unwrap();
        command
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        output.success(),
        "isolated PostgreSQL control failed: {output}"
    );
    restarted
}

async fn move_candidate_room(pool: &PgPool, call: SnowflakeId) {
    let changed = sqlx::query(
        "UPDATE rtc_calls SET media_node_id = 'p0-b', room_generation = 2 \
         WHERE id = $1 AND media_node_id = 'p0-a' AND room_generation = 1",
    )
    .bind(call)
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(changed.rows_affected(), 1);
}

async fn takeover_counters(api: &CallApi, replica: Option<&CallApi>) -> (u64, u64) {
    let mut blocked = 0;
    let mut committed = 0;
    for server in std::iter::once(api).chain(replica) {
        let body = server
            .http
            .get(format!("{}/metrics", server.base))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap();
        let read = |prefix: &str| -> u64 {
            body.lines()
                .find_map(|line| line.strip_prefix(prefix))
                .unwrap_or_else(|| panic!("missing live takeover counter {prefix}"))
                .parse()
                .unwrap()
        };
        blocked += read("syncwave_rtc_takeovers_blocked_total ");
        committed += read("syncwave_rtc_takeovers_committed_total ");
    }
    (blocked, committed)
}

async fn verify_candidate_nodes(
    app: &Router,
    http: &Client,
    pool: &PgPool,
    call: SnowflakeId,
    actors: [&EndpointSession; 2],
    binary: &str,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = listener.local_addr().unwrap();
    let authority = format!("http://{target}");
    let authority_app = app.clone();
    let authority_server =
        tokio::spawn(async move { axum::serve(listener, authority_app).await.unwrap() });
    let fault = env::var("SYNCWAVE_RTC_P0_MEDIA_FAULT").unwrap_or_else(|_| "healthy".to_owned());
    let partition = fault == "partition";
    let postgres_restart = fault == "postgres-restart";
    let media_node_exit = fault == "media-node-exit";
    let reconciliation = if media_node_exit {
        let relays = configure_observation_fixture().await;
        let primary = start_call_server(145).await;
        let peer = if env::var("SYNCWAVE_RTC_FIXTURE_CONCURRENT_TAKEOVER").as_deref() == Ok("true")
        {
            Some(start_call_server(146).await)
        } else {
            None
        };
        println!(
            "rtc_candidate_reconciliation_replicas={}",
            if peer.is_some() { 2 } else { 1 }
        );
        Some((relays, primary, peer))
    } else {
        None
    };
    if let Some((_, primary, peer)) = &reconciliation {
        assert_eq!(takeover_counters(primary, peer.as_ref()).await, (0, 0));
        println!("rtc_takeover_metrics_before_fault=blocked_0,committed_0");
    }
    let (first_authority, cut) = if partition {
        let (proxy, task) = cuttable_authority(target).await;
        (format!("http://{proxy}"), Some(task))
    } else {
        (authority.clone(), None)
    };
    let mut a = CandidateNode::start_configured(
        binary,
        &first_authority,
        &required("SYNCWAVE_P0_NODE_A_TOKEN"),
        CandidateFixtureOptions {
            observation_node: media_node_exit.then_some("p0-a"),
            ..Default::default()
        },
    );
    let mut b = CandidateNode::start_configured(
        binary,
        &authority,
        &required("SYNCWAVE_P0_NODE_B_TOKEN"),
        CandidateFixtureOptions {
            observation_node: media_node_exit.then_some("p0-b"),
            ..Default::default()
        },
    );
    a.ready(http).await;
    b.ready(http).await;
    let first = issue_media(app, call, &actors[0].access).await;
    let second = issue_media(app, call, &actors[1].access).await;
    for issued in [&first, &second] {
        assert_eq!(issued.0, StatusCode::OK);
        assert_eq!(issued.2["url"], "wss://p0-a.fixture.invalid/");
    }
    let mut go = isolated_media_command(required("SYNCWAVE_RTC_P0_CANDIDATE_DRIVER"))
        .args([
            "-test.run=^TestSyncwaveCandidateOwnership$",
            "-test.timeout=45s",
            "-test.v",
        ])
        .env("SYNCWAVE_RTC_P0_FIRST_PORT", a.port.to_string())
        .env("SYNCWAVE_RTC_P0_SECOND_PORT", b.port.to_string())
        .env(
            "SYNCWAVE_RTC_P0_FIRST_TOKEN",
            first.2["token"].as_str().unwrap(),
        )
        .env(
            "SYNCWAVE_RTC_P0_SECOND_TOKEN",
            second.2["token"].as_str().unwrap(),
        )
        .env("SYNCWAVE_RTC_P0_MEDIA_FAULT", &fault)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut control = go.stdin.take().unwrap();
    let output = go.stdout.take().unwrap();
    let (markers, mut observed) = tokio::sync::mpsc::unbounded_channel();
    let go_result = tokio::task::spawn_blocking(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if matches!(
                line.as_str(),
                "SYNCWAVE_P0_CANDIDATE_READY"
                    | "SYNCWAVE_P0_CANDIDATE_OLD_MEDIA_STOPPED"
                    | "SYNCWAVE_P0_CANDIDATE_DB_OUTAGE_REJECTED"
                    | "SYNCWAVE_P0_CANDIDATE_DB_RESTORED_FENCED"
                    | "SYNCWAVE_P0_CANDIDATE_NEW_MEDIA_ACTIVE"
                    | "SYNCWAVE_P0_CANDIDATE_RESTARTED_NODE_FENCED"
            ) {
                let _ = markers.send(line);
            } else if line.contains("CANDIDATE_WRONG_NODE")
                || line.contains("Error Trace:")
                || line.contains("Error:")
                || line.starts_with("--- FAIL:")
            {
                eprintln!("Go candidate assertion: {line}");
            }
        }
        go.wait()
    });
    let ready = tokio::time::timeout(Duration::from_secs(20), observed.recv())
        .await
        .unwrap();
    assert_eq!(ready.as_deref(), Some("SYNCWAVE_P0_CANDIDATE_READY"));
    let worker_before_exit = if media_node_exit {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let observed: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM rtc_call_members WHERE call_id = $1 AND state = 'joined' AND provider_sid IS NOT NULL",
                ).bind(call).fetch_one(pool).await.unwrap();
                if observed == 2 { break; }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }).await.expect("production reconciliation did not observe both real participants");
        println!("rtc_candidate_before_exit_reconciled_participants=2");
        let original: (i64, Option<chrono::DateTime<chrono::Utc>>) =
            sqlx::query_as("SELECT version, connected_at FROM rtc_calls WHERE id = $1")
                .bind(call)
                .fetch_one(pool)
                .await
                .unwrap();
        Some(original)
    } else {
        None
    };
    if let Some(cut) = cut {
        cut.abort();
        let _ = cut.await;
    }
    let drained_standby = if media_node_exit
        && env::var("SYNCWAVE_RTC_FIXTURE_STANDBY_DRAINED").as_deref() == Ok("true")
    {
        let operator = PgPool::connect(&required("SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL"))
            .await
            .unwrap();
        sqlx::query("INSERT INTO rtc_media_node_drains (node_id) VALUES ('p0-b')")
            .execute(&operator)
            .await
            .unwrap();
        Some(operator)
    } else {
        None
    };

    // Start timing before the authoritative commit and include the receive-side quiet period.
    let move_started = Instant::now();
    let mut recovery_started = move_started;
    if postgres_restart {
        assert!(control_fixture_postgres(false).await.is_none());
    } else if media_node_exit {
        let pid = a.process.id();
        a.process
            .kill()
            .expect("terminate the fixture-owned media node");
        let exit = a.process.wait().expect("reap the fixture-owned media node");
        assert!(!exit.success());
        println!("rtc_candidate_killed_pid={pid} exit={exit}");
    } else {
        move_candidate_room(pool, call).await;
    }
    control.write_all(b"{\"Moved\":true}\n").unwrap();
    let stopped = tokio::time::timeout(
        Duration::from_secs(3).saturating_sub(move_started.elapsed()),
        observed.recv(),
    )
    .await
    .expect("old media node exceeded its three-second lease budget");
    assert_eq!(
        stopped.as_deref(),
        Some("SYNCWAVE_P0_CANDIDATE_OLD_MEDIA_STOPPED")
    );
    let stop_upper_bound_ms = move_started.elapsed().as_millis();
    let mut recovery = None;
    let mut restarted_postgres = None;
    if postgres_restart {
        assert_eq!(
            issue_media(app, call, &actors[0].access).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        let rejected = tokio::time::timeout(Duration::from_secs(20), observed.recv())
            .await
            .unwrap();
        assert_eq!(
            rejected.as_deref(),
            Some("SYNCWAVE_P0_CANDIDATE_DB_OUTAGE_REJECTED")
        );
        recovery = Some(Instant::now());
        restarted_postgres = control_fixture_postgres(true).await;
        move_candidate_room(pool, call).await;
    }
    if let Some(operator) = &drained_standby {
        let deadline = move_started + Duration::from_secs(5);
        let before: chrono::DateTime<chrono::Utc> =
            sqlx::query_scalar("SELECT next_media_probe_at FROM rtc_calls WHERE id = $1")
                .bind(call)
                .fetch_one(pool)
                .await
                .unwrap();
        loop {
            let binding: (String, i64) = sqlx::query_as(
                "SELECT media_node_id, room_generation FROM rtc_calls WHERE id = $1",
            )
            .bind(call)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(binding, ("p0-a".to_owned(), 1));
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let after: chrono::DateTime<chrono::Utc> =
            sqlx::query_scalar("SELECT next_media_probe_at FROM rtc_calls WHERE id = $1")
                .bind(call)
                .fetch_one(pool)
                .await
                .unwrap();
        assert!(after > before);
        b.ready(http).await;
        let (_, primary, peer) = reconciliation.as_ref().unwrap();
        let (blocked, committed) = takeover_counters(primary, peer.as_ref()).await;
        assert!(blocked > 0);
        assert_eq!(committed, 0);
        println!("rtc_takeover_metrics_blocked={blocked} committed={committed} local_rule=raised");
        println!(
            "rtc_candidate_drained_standby_skipped=true generation=1 reconciliation_advanced=true"
        );
        recovery_started = Instant::now();
        sqlx::query("DELETE FROM rtc_media_node_drains WHERE node_id = 'p0-b'")
            .execute(operator)
            .await
            .unwrap();
    }
    if let Some((_, running_api, peer_api)) = &reconciliation {
        let deadline = recovery_started + Duration::from_secs(12);
        let (node, generation, version, connected_at) =
            tokio::time::timeout_at(deadline.into(), async {
                loop {
                    let binding: (String, i64, i64, Option<chrono::DateTime<chrono::Utc>>) =
                        sqlx::query_as(
                            "SELECT media_node_id, room_generation, version, connected_at FROM rtc_calls WHERE id = $1",
                        ).bind(call).fetch_one(pool).await.unwrap();
                    if binding.1 != 1 { break binding; }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }).await.expect("the production worker did not reassign the call automatically");
        let (prior_version, prior_connected_at) = worker_before_exit.unwrap();
        assert_eq!(node, "p0-b");
        assert_eq!(generation, 2);
        assert_eq!(version, prior_version + 1);
        assert_eq!(connected_at, prior_connected_at);
        let events: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events WHERE aggregate_type = 'rtc_call' AND aggregate_id = $1 \
             AND aggregate_version = $2 AND event_type = 'call.changed'",
        ).bind(call).bind(version).fetch_one(pool).await.unwrap();
        assert_eq!(events, 1);
        b.ready(http).await;
        println!(
            "rtc_candidate_automatic_reassignment_ms={} generation=2 outbox_events=1",
            recovery_started.elapsed().as_millis()
        );
        let mut fresh = Vec::with_capacity(2);
        for (index, actor) in actors.into_iter().enumerate() {
            let api = if index == 1 {
                peer_api.as_ref().unwrap_or(running_api)
            } else {
                running_api
            };
            let (status, issued) = call_api(
                api,
                Method::POST,
                &format!("/v1/calls/{call}/media-authorization"),
                actor,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(issued["url"], "wss://p0-b.fixture.invalid/");
            fresh.push(issued["token"].as_str().unwrap().to_owned());
        }
        serde_json::to_writer(&mut control, &json!({"Tokens": fresh})).unwrap();
    } else {
        let first = issue_media(app, call, &actors[0].access).await;
        let second = issue_media(app, call, &actors[1].access).await;
        for issued in [&first, &second] {
            assert_eq!(issued.0, StatusCode::OK);
            assert_eq!(issued.2["url"], "wss://p0-b.fixture.invalid/");
        }
        serde_json::to_writer(
            &mut control,
            &json!({"Tokens": [first.2["token"], second.2["token"]]}),
        )
        .unwrap();
    }
    control.write_all(b"\n").unwrap();
    if postgres_restart {
        let fenced = tokio::time::timeout(Duration::from_secs(15), observed.recv())
            .await
            .unwrap();
        assert_eq!(
            fenced.as_deref(),
            Some("SYNCWAVE_P0_CANDIDATE_DB_RESTORED_FENCED")
        );
    }
    let transfer_budget = if media_node_exit {
        Duration::from_secs(12).saturating_sub(recovery_started.elapsed())
    } else {
        Duration::from_secs(20)
    };
    let transferred = tokio::time::timeout(transfer_budget, observed.recv())
        .await
        .expect("new node did not restore bidirectional RTP within the recovery budget");
    assert_eq!(
        transferred.as_deref(),
        Some("SYNCWAVE_P0_CANDIDATE_NEW_MEDIA_ACTIVE")
    );
    let restarted_media = if media_node_exit {
        let restored_ms = recovery_started.elapsed().as_millis();
        let (_, primary, peer) = reconciliation.as_ref().unwrap();
        let (blocked, committed) = takeover_counters(primary, peer.as_ref()).await;
        assert_eq!(committed, 1);
        println!("rtc_takeover_metrics_after_recovery=blocked_{blocked},committed_{committed}");
        println!("rtc_candidate_automatic_recovery=passed upper_ms={restored_ms}");
        let mut restarted = CandidateNode::start_configured(
            binary,
            &authority,
            &required("SYNCWAVE_P0_NODE_A_TOKEN"),
            CandidateFixtureOptions {
                observation_node: Some("p0-a"),
                ..Default::default()
            },
        );
        restarted.ready(http).await;
        serde_json::to_writer(&mut control, &json!({"RestartedPort": restarted.port})).unwrap();
        control.write_all(b"\n").unwrap();
        let fenced = tokio::time::timeout(Duration::from_secs(10), observed.recv())
            .await
            .unwrap();
        assert_eq!(
            fenced.as_deref(),
            Some("SYNCWAVE_P0_CANDIDATE_RESTARTED_NODE_FENCED")
        );
        println!("rtc_candidate_restarted_source_fenced=true");
        Some(restarted)
    } else {
        None
    };
    drop(control);
    assert!(go_result.await.unwrap().unwrap().success());
    assert_eq!(a.process.try_wait().unwrap().is_some(), media_node_exit);
    assert!(b.process.try_wait().unwrap().is_none());
    println!(
        "rtc_candidate_old_media_stop_upper_bound_ms={stop_upper_bound_ms} new_node_media=passed fault={fault}"
    );
    if let Some(recovery) = recovery {
        println!(
            "rtc_candidate_pg_restart_to_new_media_upper_ms={} old_generation=denied",
            recovery.elapsed().as_millis()
        );
    }
    drop(restarted_media);
    authority_server.abort();

    let mut missing = CandidateNode::start(binary, "", "");
    let status = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(status) = missing.process.try_wait().unwrap() {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("unconfigured candidate must exit before serving");
    assert!(!status.success());
    println!("rtc_candidate_missing_authority_startup=rejected");
    drop(restarted_postgres);
}

enum LiveKitProbe<'a> {
    Media(&'a Value),
    Admission(&'a str),
}

async fn verify_live_logout(
    app: &Router,
    http: &Client,
    identity: &str,
    actor: &EndpointSession,
    node_token: &str,
    probe: &str,
    subject: LiveKitProbe<'_>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = listener.local_addr().unwrap();
    let authority_app = app.clone();
    let server = tokio::spawn(async move { axum::serve(listener, authority_app).await.unwrap() });
    let partition = env::var("SYNCWAVE_RTC_P0_MEDIA_FAULT").as_deref() == Ok("partition");
    let (node_address, network) = if partition {
        let (address, network) = cuttable_authority(target).await;
        (address, Some(network))
    } else {
        (target, None)
    };
    let (test, ready_marker, done_marker, timeout, measure_media) = match subject {
        LiveKitProbe::Media(_) => (
            "TestSyncwaveP0AuthorityLogoutStopsMedia",
            "SYNCWAVE_P0_MEDIA_READY",
            "SYNCWAVE_P0_MEDIA_STOPPED",
            Duration::from_secs(3),
            true,
        ),
        LiveKitProbe::Admission(_) => (
            "TestSyncwaveP0AdmissionRevocation",
            "SYNCWAVE_P0_ADMISSION_READY",
            "SYNCWAVE_P0_ADMISSION_REJECTED",
            Duration::from_secs(10),
            false,
        ),
    };
    let mut command = isolated_media_command(probe);
    command
        .arg(format!("-test.run=^{test}$"))
        .args(["-test.timeout=40s", "-test.v"])
        .env(
            "SYNCWAVE_RTC_AUTHORITY_URL",
            format!("http://{node_address}"),
        )
        .env("SYNCWAVE_RTC_AUTHORITY_TOKEN", node_token)
        .env(
            "SYNCWAVE_RTC_P0_MEDIA_FAULT",
            if partition { "partition" } else { "healthy" },
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match subject {
        LiveKitProbe::Media(binding) => {
            command
                .env(
                    "SYNCWAVE_RTC_AUTHORITY_CALL",
                    binding["call_id"].as_str().unwrap(),
                )
                .env(
                    "SYNCWAVE_RTC_AUTHORITY_PARTICIPANT",
                    binding["participant_id"].as_str().unwrap(),
                );
        }
        LiveKitProbe::Admission(token) => {
            command
                .env("SYNCWAVE_RTC_P0_ADMISSION", "1")
                .env("SYNCWAVE_RTC_P0_JOIN_TOKEN", token)
                .env(
                    "SYNCWAVE_RTC_P0_LIVEKIT_KEY",
                    required("SYNCWAVE_RTC_LIVEKIT_API_KEY"),
                )
                .env(
                    "SYNCWAVE_RTC_P0_LIVEKIT_SECRET",
                    required("SYNCWAVE_RTC_LIVEKIT_API_SECRET"),
                );
        }
    }
    let mut go = command
        .spawn()
        .expect("start isolated LiveKit and its real media clients");
    let mut control = go.stdin.take().unwrap();
    let output = go.stdout.take().unwrap();
    let diagnostics = go.stderr.take().unwrap();
    let go_diagnostics = tokio::task::spawn_blocking(move || {
        let mut tail = VecDeque::with_capacity(8);
        for line in BufReader::new(diagnostics).lines().map_while(Result::ok) {
            if tail.len() >= 8 {
                tail.pop_front();
            }
            tail.push_back(line.split('\t').take(4).collect::<Vec<_>>().join("\t"));
        }
        tail
    });
    let (markers, mut observed) = tokio::sync::mpsc::unbounded_channel();
    let go_result = tokio::task::spawn_blocking(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if line == ready_marker || line == done_marker {
                let _ = markers.send(line);
            } else if line.contains("Error Trace:")
                || line.contains("Error:")
                || line.starts_with("--- FAIL:")
                || line.contains("P0_ADMISSION_STATUS")
            {
                eprintln!("Go media probe assertion: {line}");
            }
        }
        go.wait()
    });
    let ready = tokio::time::timeout(Duration::from_secs(23), observed.recv())
        .await
        .expect("initial authorized LiveKit operation must succeed");
    assert_eq!(ready.as_deref(), Some(ready_marker));
    if let Some(network) = network {
        // Cancel the proxy and all open HTTP transports towards the real authority.
        network.abort();
        let _ = network.await;
    }

    // Timing starts before the revoke request, so this is a conservative upper
    // bound on the interval from its committed PostgreSQL revocation to stop.
    let revoke_started = Instant::now();
    let reply = http
        .post(format!("{identity}/v1/auth/logout"))
        .bearer_auth(&actor.access)
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::NO_CONTENT);
    control.write_all(b"1").unwrap();
    drop(control);
    let stopped = tokio::time::timeout(
        timeout.saturating_sub(revoke_started.elapsed()),
        observed.recv(),
    )
    .await
    .expect("revoked LiveKit operation exceeded its deadline");
    assert_eq!(stopped.as_deref(), Some(done_marker));
    let duration = revoke_started.elapsed().as_millis();
    let status = go_result.await.unwrap().unwrap();
    let diagnostics = go_diagnostics.await.unwrap();
    assert!(
        status.success(),
        "Go LiveKit probe did not complete: {diagnostics:?}"
    );
    if measure_media {
        println!("rtc_media_logout_upper_bound_ms={duration} partition={partition}");
    } else {
        println!("rtc_admission_replay_matrix=passed partition={partition}");
    }
    server.abort();
}

#[test]
fn rtc_leases_follow_authoritative_room_seat_node_and_identity() {
    if env::var("SYNCWAVE_RTC_FIXTURE_LOGS").as_deref() == Ok("true") {
        syncwave_platform::telemetry::init().expect("initialize RTC fixture diagnostics");
    }
    let mut runtime = if let Ok(value) = env::var("SYNCWAVE_RTC_MEDIA_CONTROL_THREADS") {
        let threads = value
            .parse::<usize>()
            .expect("valid media control thread count");
        assert!((2..=16).contains(&threads));
        let identity_threads = env::var("SYNCWAVE_RTC_MEDIA_IDENTITY_PROCESS_THREADS")
            .ok()
            .map_or(0, |value| {
                value
                    .parse::<usize>()
                    .expect("valid Identity process thread count")
            });
        assert!(identity_threads < threads);
        let mut runtime = tokio::runtime::Builder::new_multi_thread();
        runtime.worker_threads(threads - identity_threads);
        if identity_threads != 0 {
            println!(
                "rtc_capacity_process_workers control={} identity={identity_threads} total={threads}",
                threads - identity_threads
            );
        }
        runtime
    } else {
        tokio::runtime::Builder::new_current_thread()
    };
    runtime
        .enable_all()
        .build()
        .unwrap()
        .block_on(run_rtc_lease_fixture());
}

async fn run_rtc_lease_fixture() {
    let collaboration_dsn = required("SYNCWAVE_POSTGRES_URL");
    env::set_var(
        "SYNCWAVE_POSTGRES_URL",
        required("SYNCWAVE_P0_IDENTITY_POSTGRES_URL"),
    );
    let make_ids = |instance| IdGenerator::new(IdNamespace::Test, instance).unwrap();
    let (identity_app, identity_deps) =
        syncwave_identity::build_router_with_generator(make_ids(141))
            .await
            .unwrap();
    let listener = isolated_app_listener("SYNCWAVE_RTC_DESKTOP_IDENTITY_PORT");
    listener.set_nonblocking(true).unwrap();
    let listener = TcpListener::from_std(listener).unwrap();
    let identity_address = listener.local_addr().unwrap();
    let identity = format!("http://{identity_address}");
    let mut identity_server =
        tokio::spawn(async move { axum::serve(listener, identity_app).await.unwrap() });
    // This test binary has one test. Identity retains its own startup settings and database pool.
    env::set_var("SYNCWAVE_POSTGRES_URL", collaboration_dsn);
    env::remove_var("SYNCWAVE_BUSINESS_REDIS_URL");
    env::remove_var("SYNCWAVE_REDIS_URL");
    env::set_var("SYNCWAVE_IDENTITY_INTERNAL_URL", &identity);
    let node_a = required("SYNCWAVE_P0_NODE_A_TOKEN");
    let node_b = required("SYNCWAVE_P0_NODE_B_TOKEN");
    env::set_var(
        "SYNCWAVE_RTC_MEDIA_NODES",
        json!([
            {"id": "p0-a", "token": node_a}, {"id": "p0-b", "token": node_b}
        ])
        .to_string(),
    );
    let desktop_signal = env::var("SYNCWAVE_RTC_DESKTOP_SIGNAL_ORIGIN").ok();
    let signaling = match &desktop_signal {
        Some(origin) => {
            let mut nodes = json!({"p0-a": format!("{origin}/")});
            if let Ok(standby) = env::var("SYNCWAVE_RTC_DESKTOP_STANDBY_SIGNAL_ORIGIN") {
                nodes["p0-b"] = json!(format!("{standby}/"));
            }
            nodes
        }
        None => {
            json!({"p0-a": "wss://p0-a.fixture.invalid/", "p0-b": "wss://p0-b.fixture.invalid/"})
        }
    };
    env::set_var("SYNCWAVE_RTC_SIGNALING_URLS", signaling.to_string());
    if env::var("SYNCWAVE_RTC_P1_MEDIA_CALLBACKS").as_deref() == Ok("true")
        || env::var("SYNCWAVE_RTC_R1_WSS_ADAPTIVE").as_deref() == Ok("true")
        || env::var("SYNCWAVE_RTC_R1_NODE_CAPACITY").as_deref() == Ok("true")
        || env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_REMOVE").is_ok_and(|mode| !mode.is_empty())
        || desktop_signal.is_some()
    {
        let keys: Vec<_> = ["p0-a", "p0-b"]
            .into_iter()
            .map(|node| {
                json!({
                    "node_id": node, "api_key": callback_key(node), "secret": callback_secret(node),
                })
            })
            .collect();
        env::set_var("SYNCWAVE_RTC_WEBHOOK_NODES", json!(keys).to_string());
    }
    let (app, deps) = syncwave_collaboration::build_router_with_generator(make_ids(142))
        .await
        .unwrap();
    let pool = deps.postgres.as_ref().unwrap();
    let ids = make_ids(143);
    if env::var("SYNCWAVE_RTC_FIXTURE_SUMMARY_DELIVERY").as_deref() == Ok("true") {
        summary_delivery_fixture::verify(pool, &identity).await;
        identity_server.abort();
        identity_deps.close().await;
        deps.close().await;
        return;
    }
    if env::var("SYNCWAVE_RTC_DESKTOP_SUMMARY").as_deref() == Ok("true") {
        summary_delivery_fixture::prepare_pipeline().await;
        let call_api = start_call_server(144).await;
        realtime_fixture::verify_summary_desktop(&call_api, pool, &identity).await;
        drop(call_api);
        identity_server.abort();
        identity_deps.close().await;
        deps.close().await;
        return;
    }
    if let Ok(path) = env::var("SYNCWAVE_RTC_RESTORED_HISTORY_WITNESS") {
        let witness: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let rounds: usize = required("SYNCWAVE_RTC_CONTROL_BUDGET_ROUNDS")
            .parse()
            .unwrap();
        summary_delivery_fixture::verify_restored(pool, &identity, &witness, rounds * 4).await;
        identity_server.abort();
        identity_deps.close().await;
        deps.close().await;
        return;
    }
    if let Ok(rounds) = env::var("SYNCWAVE_RTC_CONTROL_BUDGET_ROUNDS") {
        let rounds = rounds.parse::<usize>().expect("valid budget rounds");
        let output = required("SYNCWAVE_RTC_CONTROL_BUDGET_OUTPUT");
        let _summary_workers =
            if env::var("SYNCWAVE_RTC_CONTROL_BUDGET_SUMMARY").as_deref() == Ok("true") {
                summary_delivery_fixture::prepare_pipeline().await;
                Some(summary_delivery_fixture::start_workers())
            } else {
                None
            };
        let call_api = start_call_server(144).await;
        let caller = required("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
        let output = std::path::Path::new(&output);
        if env::var("SYNCWAVE_RTC_CONTROL_BUDGET_SPARSE").as_deref() == Ok("true") {
            command_budget_fixture::verify_sparse_history(
                &call_api, pool, &ids, &identity, &caller, output, rounds,
            )
            .await;
        } else {
            command_budget_fixture::verify(
                &call_api,
                pool,
                &identity,
                &caller,
                output,
                rounds,
                env::var("SYNCWAVE_RTC_CONTROL_BUDGET_GROUP").as_deref() == Ok("true"),
            )
            .await;
        }
        drop(call_api);
        identity_server.abort();
        identity_deps.close().await;
        deps.close().await;
        return;
    }
    if let Ok(rooms) = env::var("SYNCWAVE_RTC_MEDIA_LOAD_ROOMS") {
        let rooms = rooms.parse::<usize>().expect("valid concurrent room count");
        let external_identity = if env::var("SYNCWAVE_RTC_MEDIA_IDENTITY_PROCESS_THREADS").is_ok() {
            identity_server.abort();
            let _ = (&mut identity_server).await;
            identity_deps.close().await;
            let http = Client::builder()
                .no_proxy()
                .timeout(Duration::from_millis(350))
                .build()
                .unwrap();
            Some(identity_restart_fixture::IdentityProcess::start(identity_address, &http).await)
        } else {
            None
        };
        media_capacity_fixture::verify(&app, pool, &ids, &identity, rooms).await;
        if external_identity.is_none() {
            identity_server.abort();
        }
        drop(external_identity);
        return;
    }
    if env::var("SYNCWAVE_RTC_P1_PUBLISH_QUOTA").as_deref() == Ok("true") {
        publish_quota_fixture::verify(&app, pool, &ids, &identity).await;
        identity_server.abort();
        return;
    }
    if env::var("SYNCWAVE_RTC_P1_CALL_COMMANDS").as_deref() == Ok("true") {
        let relays = if test_reconciliation() {
            configure_observation_fixture().await
        } else {
            HashMap::new()
        };
        let check_cleanup = env::var("SYNCWAVE_RTC_P1_MEDIA_CALLBACKS").as_deref() == Ok("true");
        let trace_history =
            env::var("SYNCWAVE_RTC_FIXTURE_CALLBACK_HISTORY").as_deref() == Ok("true");
        if check_cleanup {
            if trace_history {
                let written = sqlx::query(
                    "INSERT INTO rtc_media_event_receipts (node_id, event_id, payload_digest, call_id, room_generation, \
                     participant_id, seat_generation, provider_sid, joined, received_at) \
                     SELECT 'p0-a', 'EV_FixtureHistory' || n, decode(repeat('ab', 32), 'hex'), n, 1, n, 1, \
                            'PA_FixtureHistory' || n, n % 2 = 0, statement_timestamp() - \
                            CASE WHEN n <= 2048 THEN interval '16 minutes' ELSE interval '5 minutes' END \
                     FROM generate_series(1, 20000) AS history(n)",
                ).execute(pool).await.unwrap();
                assert_eq!(written.rows_affected(), 20_000);
                let migrator =
                    PgPool::connect(&required("SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL"))
                        .await
                        .unwrap();
                sqlx::query("ANALYZE rtc_media_event_receipts")
                    .execute(&migrator)
                    .await
                    .unwrap();
                migrator.close().await;
            } else {
                sqlx::query(
                "INSERT INTO rtc_media_event_receipts (node_id, event_id, payload_digest, call_id, room_generation, \
                 participant_id, seat_generation, provider_sid, joined, received_at) \
                 VALUES ('p0-a', 'EV_FixtureExpiredReceipt', decode(repeat('ab', 32), 'hex'), 1, 1, 1, 1, \
                 'PA_FixtureExpired', false, statement_timestamp() - interval '16 minutes')",
                ).execute(pool).await.unwrap();
            }
        }
        let call_api = start_call_server(144).await;
        if check_cleanup {
            tokio::time::timeout(Duration::from_secs(4), async {
                loop {
                    let exists: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM rtc_media_event_receipts WHERE event_id = 'EV_FixtureExpiredReceipt' \
                         OR (event_id LIKE 'EV_FixtureHistory%' AND received_at < statement_timestamp() - interval '15 minutes'))",
                    ).fetch_one(pool).await.unwrap();
                    if !exists { break; }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }).await.expect("Collaboration runtime did not prune expired media event receipt");
            if trace_history {
                let retained: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM rtc_media_event_receipts WHERE event_id LIKE 'EV_FixtureHistory%'",
                ).fetch_one(pool).await.unwrap();
                assert_eq!(retained, 17_952);
                println!("rtc_callback_history seeded=20000 expired=2048 retained={retained}");
            }
            println!("rtc_callback_receipt_prune=passed");
        }
        verify_call_commands(
            &call_api,
            pool,
            &ids,
            &identity,
            &required("SYNCWAVE_IDENTITY_SERVICE_TOKEN"),
            &relays,
        )
        .await;
        drop(call_api);
        identity_server.abort();
        identity_deps.close().await;
        deps.close().await;
        return;
    }
    let call_id = ids.next().unwrap();
    let first = seat_check(call_id, ids.next().unwrap(), 1, 1);
    assert_decisions(
        check(&app, &node_a, vec![first.clone()]).await,
        &[first.clone()],
        &[false],
    );

    let http = Client::builder().no_proxy().build().unwrap();
    let caller = required("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
    let alice = login_device(&http, &identity, &caller).await;
    let bob = login_device(&http, &identity, &caller).await;
    let room = ids.next().unwrap();
    sqlx::query("INSERT INTO rooms (id, type, name, created_by) VALUES ($1, 'group', 'RTC group fixture', $2)")
        .bind(room).bind(alice.user).execute(pool).await.unwrap();
    add_room_member(pool, room, alice.user, 1, "owner").await;
    add_room_member(pool, room, bob.user, 1, "member").await;
    sqlx::query(
        "INSERT INTO rtc_calls (id, room_id, initiator_user_id, media_kind, state, media_node_id, room_generation, connected_at) \
         VALUES ($1, $2, $3, 'audio', 'active', 'p0-a', 1, now())",
    )
    .bind(call_id).bind(room).bind(alice.user).execute(pool).await.unwrap();
    attach_media_seat(pool, call_id, id(&first["participant_id"]), &alice).await;
    let bob_participant = ids.next().unwrap();
    attach_media_seat(pool, call_id, bob_participant, &bob).await;
    let second = seat_check(call_id, bob_participant, 1, 1);
    let checks = vec![first.clone(), second.clone()];
    assert_decisions(
        check(&app, &node_a, checks.clone()).await,
        &checks,
        &[true, true],
    );
    let issued = issue_media(&app, call_id, &alice.access).await;
    assert_grant(&issued, &first, &["microphone"]);
    if let Ok(binary) = env::var("SYNCWAVE_RTC_P0_CANDIDATE") {
        match env::var("SYNCWAVE_RTC_P0_MEDIA_FAULT").as_deref() {
            Ok("rust-sfu-preflight") => {
                rust_sfu_preflight_fixture::verify(
                    pool,
                    call_id,
                    [&alice, &bob],
                    &binary,
                    &identity,
                )
                .await;
            }
            Ok("sdk-signal-recovery") => {
                signal_recovery_fixture::verify(pool, call_id, [&alice, &bob], &binary).await;
            }
            Ok("identity-restart") => {
                identity_restart_fixture::verify(pool, call_id, [&alice, &bob], &binary).await;
            }
            Ok("media-node-pause") => {
                #[cfg(windows)]
                media_pause_fixture::verify(pool, call_id, [&alice, &bob], &binary, &identity)
                    .await;
                #[cfg(not(windows))]
                panic!("media process pause fixture requires Windows");
            }
            _ => verify_candidate_nodes(&app, &http, pool, call_id, [&alice, &bob], &binary).await,
        }
        identity_server.abort();
        identity_deps.close().await;
        deps.close().await;
        return;
    }
    sqlx::query("UPDATE rtc_calls SET media_kind = 'video' WHERE id = $1")
        .bind(call_id)
        .execute(pool)
        .await
        .unwrap();
    assert_grant(
        &issue_media(&app, call_id, &alice.access).await,
        &first,
        &["microphone", "camera", "screen_share"],
    );
    let another = login_existing_device(&http, &identity, &caller, &alice.username, "web").await;
    assert_ne!(another.device, alice.device);
    assert_eq!(
        issue_media(&app, call_id, &another.access).await.0,
        StatusCode::FORBIDDEN,
    );
    assert_decisions(
        check(&app, &node_b, checks.clone()).await,
        &checks,
        &[false, false],
    );
    assert_eq!(
        check(&app, &caller, checks.clone()).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        check(&app, &alice.access, checks.clone()).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        check(&app, &node_a, vec![first.clone(), first.clone()])
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    let stale = vec![
        seat_check(call_id, id(&first["participant_id"]), 2, 1),
        seat_check(call_id, bob_participant, 1, 2),
    ];
    assert_decisions(
        check(&app, &node_a, stale.clone()).await,
        &stale,
        &[false, false],
    );
    let oversized = (0..101)
        .map(|_| seat_check(call_id, ids.next().unwrap(), 1, 1))
        .collect();
    assert_eq!(
        check(&app, &node_a, oversized).await.0,
        StatusCode::BAD_REQUEST
    );
    sqlx::query("UPDATE rtc_calls SET media_node_id = 'p0-b', room_generation = 2 WHERE id = $1")
        .bind(call_id)
        .execute(pool)
        .await
        .unwrap();
    assert_decisions(
        check(&app, &node_a, checks.clone()).await,
        &checks,
        &[false, false],
    );
    assert_decisions(
        check(&app, &node_b, checks.clone()).await,
        &checks,
        &[false, false],
    );
    let checks = vec![
        seat_check(call_id, id(&first["participant_id"]), 2, 1),
        seat_check(call_id, bob_participant, 2, 1),
    ];
    assert_decisions(
        check(&app, &node_b, checks.clone()).await,
        &checks,
        &[true, true],
    );
    sqlx::query(
        "UPDATE rtc_call_members SET media_deadline = now() - interval '1 second' \
         WHERE call_id = $1 AND user_id = $2",
    )
    .bind(call_id)
    .bind(bob.user)
    .execute(pool)
    .await
    .unwrap();
    assert_decisions(
        check(&app, &node_b, checks.clone()).await,
        &checks,
        &[true, false],
    );
    sqlx::query(
        "UPDATE rtc_call_members SET media_deadline = NULL WHERE call_id = $1 AND user_id = $2",
    )
    .bind(call_id)
    .bind(bob.user)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM rtc_user_slots WHERE user_id = $1")
        .bind(alice.user)
        .execute(pool)
        .await
        .unwrap();
    assert_decisions(
        check(&app, &node_b, checks.clone()).await,
        &checks,
        &[false, true],
    );
    sqlx::query("INSERT INTO rtc_user_slots (user_id, call_id) VALUES ($1, $2)")
        .bind(alice.user)
        .bind(call_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE room_members SET left_at = now() WHERE room_id = $1 AND user_id = $2")
        .bind(room)
        .bind(alice.user)
        .execute(pool)
        .await
        .unwrap();
    add_room_member(pool, room, alice.user, 2, "member").await;
    assert_decisions(
        check(&app, &node_b, checks.clone()).await,
        &checks,
        &[false, true],
    );
    assert_eq!(
        issue_media(&app, call_id, &alice.access).await.0,
        StatusCode::FORBIDDEN
    );

    let reply = http
        .post(format!("{identity}/v1/auth/logout"))
        .bearer_auth(&bob.access)
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        issue_media(&app, call_id, &bob.access).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_decisions(
        check(&app, &node_b, checks.clone()).await,
        &checks,
        &[false, false],
    );

    // A distinct direct room checks connection to the current pair and both directions of blocks.
    sqlx::query("DELETE FROM rtc_user_slots WHERE call_id = $1")
        .bind(call_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE rtc_calls SET state = 'ended', ended_at = now(), end_reason = 'finished' WHERE id = $1")
        .bind(call_id).execute(pool).await.unwrap();
    let direct_room = ids.next().unwrap();
    let direct_call = ids.next().unwrap();
    let direct_participant = ids.next().unwrap();
    sqlx::query("INSERT INTO rooms (id, type, created_by) VALUES ($1, 'direct', $2)")
        .bind(direct_room)
        .bind(alice.user)
        .execute(pool)
        .await
        .unwrap();
    let (low, high) = (alice.user.min(bob.user), alice.user.max(bob.user));
    sqlx::query("INSERT INTO room_pairs (room_id, user_low, user_high) VALUES ($1, $2, $3)")
        .bind(direct_room)
        .bind(low)
        .bind(high)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO friendships (user_low, user_high) VALUES ($1, $2)")
        .bind(low)
        .bind(high)
        .execute(pool)
        .await
        .unwrap();
    add_room_member(pool, direct_room, alice.user, 1, "member").await;
    add_room_member(pool, direct_room, bob.user, 1, "member").await;
    sqlx::query(
        "INSERT INTO rtc_calls (id, room_id, initiator_user_id, media_kind, state, media_node_id, room_generation, connected_at) \
         VALUES ($1, $2, $3, 'audio', 'active', 'p0-a', 1, now())",
    )
    .bind(direct_call).bind(direct_room).bind(alice.user).execute(pool).await.unwrap();
    attach_media_seat(pool, direct_call, direct_participant, &alice).await;
    let direct = vec![seat_check(direct_call, direct_participant, 1, 1)];
    assert_decisions(check(&app, &node_a, direct.clone()).await, &direct, &[true]);
    for (owner, blocked) in [(alice.user, bob.user), (bob.user, alice.user)] {
        sqlx::query("INSERT INTO user_blocks (owner_id, blocked_id) VALUES ($1, $2)")
            .bind(owner)
            .bind(blocked)
            .execute(pool)
            .await
            .unwrap();
        assert_decisions(
            check(&app, &node_a, direct.clone()).await,
            &direct,
            &[false],
        );
        sqlx::query("DELETE FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2")
            .bind(owner)
            .bind(blocked)
            .execute(pool)
            .await
            .unwrap();
    }
    if let Ok(probe) = env::var("SYNCWAVE_RTC_P0_ADMISSION_PROBE") {
        let issued = issue_media(&app, direct_call, &alice.access).await;
        assert_grant(&issued, &direct[0], &["microphone"]);
        let token = issued.2["token"].as_str().unwrap();
        verify_live_logout(
            &app,
            &http,
            &identity,
            &alice,
            &node_a,
            &probe,
            LiveKitProbe::Admission(token),
        )
        .await;
        assert_eq!(
            issue_media(&app, direct_call, &alice.access).await.0,
            StatusCode::UNAUTHORIZED
        );
        identity_deps.close().await;
    } else if let Ok(probe) = env::var("SYNCWAVE_RTC_P0_MEDIA_PROBE") {
        verify_live_logout(
            &app,
            &http,
            &identity,
            &alice,
            &node_a,
            &probe,
            LiveKitProbe::Media(&direct[0]),
        )
        .await;
        assert_decisions(
            check(&app, &node_a, direct.clone()).await,
            &direct,
            &[false],
        );
        identity_deps.close().await;
    } else {
        identity_deps.close().await;
        assert_eq!(
            check(&app, &node_a, direct).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
    identity_server.abort();
    deps.close().await;
}
