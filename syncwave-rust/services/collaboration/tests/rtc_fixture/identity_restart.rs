use super::{
    call_api, isolated_media_command, required, start_call_server_for_identity, CallApi,
    CandidateNode, EndpointSession,
};
use axum::http::{Method, StatusCode};
use reqwest::Client;
use serde_json::json;
use sqlx::PgPool;
use std::{
    io::{BufRead, BufReader, Write},
    net::SocketAddr,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::SnowflakeId;
use tokio::{sync::mpsc, time::timeout};

const READY: &str = "SYNCWAVE_IDENTITY_MEDIA_READY";
const STOPPED: &str = "SYNCWAVE_IDENTITY_MEDIA_STOPPED";
const OUTAGE_REJECTED: &str = "SYNCWAVE_IDENTITY_OUTAGE_REJECTED";
const RESTORED: &str = "SYNCWAVE_IDENTITY_MEDIA_RESTORED";
const ONE_SEAT_RESTORED: &str = "SYNCWAVE_IDENTITY_ONE_SEAT_RESTORED";
const LOGOUT_STOPPED: &str = "SYNCWAVE_IDENTITY_LOGOUT_MEDIA_STOPPED";

pub(super) struct IdentityProcess {
    child: Child,
}

impl IdentityProcess {
    pub(super) async fn start(bind: SocketAddr, http: &Client) -> Self {
        let capacity_threads = std::env::var("SYNCWAVE_RTC_MEDIA_IDENTITY_PROCESS_THREADS").ok();
        let mut command = Command::new(required("SYNCWAVE_RTC_IDENTITY_FIXTURE_BINARY"));
        command
            .env("SYNCWAVE_BIND", bind.to_string())
            .env(
                "SYNCWAVE_POSTGRES_URL",
                required("SYNCWAVE_P0_IDENTITY_POSTGRES_URL"),
            )
            .env(
                "SYNCWAVE_REDIS_URL",
                required("SYNCWAVE_RTC_IDENTITY_FIXTURE_HEALTH_REDIS"),
            )
            .env(
                "SYNCWAVE_BUSINESS_REDIS_URL",
                required("SYNCWAVE_RTC_IDENTITY_FIXTURE_BUSINESS_REDIS"),
            )
            .env("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "147");
        if let Some(threads) = &capacity_threads {
            command
                .env("TOKIO_WORKER_THREADS", threads)
                .env("RUST_LOG", "warn");
        }
        let mut process = Self {
            child: command.spawn().expect("start actual isolated Identity"),
        };
        if let Some(threads) = capacity_threads {
            if let Ok(mask) = std::env::var("SYNCWAVE_RTC_MEDIA_CONTROL_CPU_MASK") {
                let mask = usize::from_str_radix(&mask, 16).expect("valid control CPU mask");
                super::media_cpu_affinity::apply_to_child(&mut process.child, mask, "identity");
            }
            println!(
                "rtc_capacity_identity_process pid={} workers={threads}",
                process.child.id()
            );
        }
        let ready = format!("http://{bind}/health/ready");
        timeout(Duration::from_secs(6), async {
            loop {
                assert!(
                    process.child.try_wait().unwrap().is_none(),
                    "Identity exited before readiness"
                );
                if http
                    .get(&ready)
                    .send()
                    .await
                    .is_ok_and(|response| response.status().is_success())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("the fixture's Identity process did not become ready");
        process
    }
}

impl Drop for IdentityProcess {
    fn drop(&mut self) {
        if self.child.try_wait().is_ok_and(|status| status.is_none()) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub(super) async fn media_grants<const N: usize>(
    api: &CallApi,
    call: SnowflakeId,
    actors: [&EndpointSession; N],
) -> [String; N] {
    let mut grants = Vec::with_capacity(N);
    for actor in actors {
        let (status, body) = call_api(
            api,
            Method::POST,
            &format!("/v1/calls/{call}/media-authorization"),
            actor,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["url"], "wss://p0-a.fixture.invalid/");
        assert_eq!(body["room_generation"], 1);
        grants.push(body["token"].as_str().unwrap().to_owned());
    }
    grants.try_into().unwrap()
}

pub(super) async fn expect_stage(
    observed: &mut mpsc::UnboundedReceiver<String>,
    expected: &str,
    budget: Duration,
) {
    let found = timeout(budget, observed.recv())
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {expected}"));
    assert_eq!(found.as_deref(), Some(expected));
}

pub(super) async fn verify(
    pool: &PgPool,
    call: SnowflakeId,
    actors: [&EndpointSession; 2],
    binary: &str,
) {
    let bind = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(350))
        .build()
        .unwrap();
    let mut identity = IdentityProcess::start(bind, &http).await;
    let first_identity_pid = identity.child.id();
    let identity_url = format!("http://{bind}");
    let authority = start_call_server_for_identity(145, Some(&identity_url)).await;
    let mut primary = CandidateNode::start(
        binary,
        &authority.base,
        &required("SYNCWAVE_P0_NODE_A_TOKEN"),
    );
    let mut secondary = CandidateNode::start(
        binary,
        &authority.base,
        &required("SYNCWAVE_P0_NODE_B_TOKEN"),
    );
    primary.ready(&http).await;
    secondary.ready(&http).await;
    let old = media_grants(&authority, call, actors).await;

    let mut probe = isolated_media_command(required("SYNCWAVE_RTC_P0_CANDIDATE_DRIVER"))
        .args([
            "-test.run=^TestSyncwaveCandidateIdentityRestart$",
            "-test.timeout=45s",
            "-test.parallel=4",
            "-test.v",
        ])
        .env("SYNCWAVE_RTC_P0_FIRST_PORT", primary.port.to_string())
        .env("SYNCWAVE_RTC_P0_SECOND_PORT", secondary.port.to_string())
        .env("SYNCWAVE_RTC_P0_FIRST_TOKEN", &old[0])
        .env("SYNCWAVE_RTC_P0_SECOND_TOKEN", &old[1])
        .env("SYNCWAVE_RTC_P0_MEDIA_FAULT", "identity-restart")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut control = probe.stdin.take().unwrap();
    let output = probe.stdout.take().unwrap();
    let (markers, mut observed) = mpsc::unbounded_channel();
    let result = tokio::task::spawn_blocking(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if matches!(
                line.as_str(),
                READY | STOPPED | OUTAGE_REJECTED | RESTORED | ONE_SEAT_RESTORED | LOGOUT_STOPPED
            ) {
                let _ = markers.send(line);
            } else if line.contains("Error Trace:")
                || line.contains("Error:")
                || line.starts_with("--- FAIL:")
            {
                eprintln!("Go Identity probe: {line}");
            }
        }
        probe.wait().unwrap()
    });
    expect_stage(&mut observed, READY, Duration::from_secs(12)).await;
    let stopping = Instant::now();
    identity
        .child
        .kill()
        .expect("kill only the fixture's Identity process");
    let exited = identity.child.wait().expect("reap Identity");
    assert!(!exited.success());
    assert!(http
        .get(format!("{identity_url}/health/ready"))
        .send()
        .await
        .is_err());
    println!("rtc_identity_process_stopped pid={first_identity_pid}");
    control.write_all(b"{\"Unreachable\":true}\n").unwrap();
    expect_stage(
        &mut observed,
        STOPPED,
        Duration::from_secs(3).saturating_sub(stopping.elapsed()),
    )
    .await;
    let cap = stopping.elapsed().as_millis();
    for actor in actors {
        let (status, _) = call_api(
            &authority,
            Method::POST,
            &format!("/v1/calls/{call}/media-authorization"),
            actor,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }
    expect_stage(&mut observed, OUTAGE_REJECTED, Duration::from_secs(18)).await;
    println!(
        "rtc_identity_outage_stop_upper_ms={cap} authorization=503 websocket_first_resume=503"
    );

    let recovering = Instant::now();
    let restarted = IdentityProcess::start(bind, &http).await;
    println!(
        "rtc_identity_process_restarted pid={}",
        restarted.child.id()
    );
    if std::env::var("SYNCWAVE_RTC_FIXTURE_REVOKE_BEFORE_MEDIA").as_deref() == Ok("true") {
        let logout = http
            .post(format!("{identity_url}/v1/auth/logout"))
            .bearer_auth(&actors[0].access)
            .send()
            .await
            .unwrap();
        assert_eq!(logout.status(), StatusCode::NO_CONTENT);
        let path = format!("/v1/calls/{call}/media-authorization");
        let (revoked, _) = call_api(&authority, Method::POST, &path, actors[0], None).await;
        let (retained, authorized) =
            call_api(&authority, Method::POST, &path, actors[1], None).await;
        assert_eq!(revoked, StatusCode::UNAUTHORIZED);
        assert_eq!(retained, StatusCode::OK);
        assert_eq!(authorized["room_generation"], 1);
        assert_eq!(authorized["url"], "wss://p0-a.fixture.invalid/");
        serde_json::to_writer(
            &mut control,
            &json!({
                "RevokedBeforeRecovery": true,
                "Tokens": ["", authorized["token"]],
            }),
        )
        .unwrap();
        control.write_all(b"\n").unwrap();
        drop(control);
        expect_stage(
            &mut observed,
            ONE_SEAT_RESTORED,
            Duration::from_secs(12).saturating_sub(recovering.elapsed()),
        )
        .await;
        assert!(result.await.unwrap().success());
        println!("rtc_identity_revoked_before_recovery=first_and_resume_denied surviving_seat_connected=true upper_ms={}",
            recovering.elapsed().as_millis());
        return;
    }
    let fresh = media_grants(&authority, call, actors).await;
    serde_json::to_writer(&mut control, &json!({"Tokens": fresh})).unwrap();
    control.write_all(b"\n").unwrap();
    expect_stage(
        &mut observed,
        RESTORED,
        Duration::from_secs(12).saturating_sub(recovering.elapsed()),
    )
    .await;
    let binding: (String, i64) =
        sqlx::query_as("SELECT media_node_id, room_generation FROM rtc_calls WHERE id = $1")
            .bind(call)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(binding, ("p0-a".to_owned(), 1));
    println!(
        "rtc_identity_restore_to_media_upper_ms={} generation=1",
        recovering.elapsed().as_millis()
    );

    let revoking = Instant::now();
    let logout = http
        .post(format!("{identity_url}/v1/auth/logout"))
        .bearer_auth(&actors[0].access)
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::NO_CONTENT);
    control.write_all(b"{\"Applied\":true}\n").unwrap();
    drop(control);
    expect_stage(
        &mut observed,
        LOGOUT_STOPPED,
        Duration::from_secs(3).saturating_sub(revoking.elapsed()),
    )
    .await;
    let fenced_ms = revoking.elapsed().as_millis();
    let (revoked, _) = call_api(
        &authority,
        Method::POST,
        &format!("/v1/calls/{call}/media-authorization"),
        actors[0],
        None,
    )
    .await;
    assert_eq!(revoked, StatusCode::UNAUTHORIZED);
    let (retained, _) = call_api(
        &authority,
        Method::POST,
        &format!("/v1/calls/{call}/media-authorization"),
        actors[1],
        None,
    )
    .await;
    assert_eq!(retained, StatusCode::OK);
    assert!(result.await.unwrap().success());
    println!("rtc_identity_post_restart_logout_upper_ms={fenced_ms} revoked=401 remaining=200");
}
