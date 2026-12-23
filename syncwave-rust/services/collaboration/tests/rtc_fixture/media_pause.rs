use super::{
    call_api, cuttable_authority,
    identity_restart_fixture::{expect_stage, media_grants},
    isolated_media_command, required, start_call_server, CandidateNode, EndpointSession,
};
use axum::http::{Method, StatusCode};
use reqwest::Client;
use serde_json::json;
use sqlx::PgPool;
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::io::{AsRawHandle, RawHandle},
    process::{Child, Stdio},
    time::{Duration, Instant},
};
use syncwave_platform::id::SnowflakeId;

const READY: &str = "SYNCWAVE_PAUSE_MEDIA_READY";
const QUIET: &str = "SYNCWAVE_PAUSE_MEDIA_QUIET";
const BASELINE: &str = "SYNCWAVE_PAUSE_PRE_RESUME_BASELINE";
const FENCED: &str = "SYNCWAVE_PAUSE_RESUMED_FENCED";

#[link(name = "ntdll")]
extern "system" {
    fn NtSuspendProcess(process: RawHandle) -> i32;
    fn NtResumeProcess(process: RawHandle) -> i32;
}

struct PausedChild<'a> {
    child: &'a Child,
    paused: bool,
}

impl<'a> PausedChild<'a> {
    fn suspend(child: &'a Child) -> Self {
        // The handle belongs to a process started and owned by this test.
        let status = unsafe { NtSuspendProcess(child.as_raw_handle()) };
        assert!(
            status >= 0,
            "cannot pause the fixture child: NTSTATUS {status:#x}"
        );
        Self {
            child,
            paused: true,
        }
    }

    fn resume(mut self) {
        let status = unsafe { NtResumeProcess(self.child.as_raw_handle()) };
        assert!(
            status >= 0,
            "cannot resume the fixture child: NTSTATUS {status:#x}"
        );
        self.paused = false;
    }
}

impl Drop for PausedChild<'_> {
    fn drop(&mut self) {
        if self.paused {
            unsafe { NtResumeProcess(self.child.as_raw_handle()) };
        }
    }
}

pub(super) async fn verify(
    pool: &PgPool,
    call: SnowflakeId,
    actors: [&EndpointSession; 2],
    binary: &str,
    identity: &str,
) {
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(350))
        .build()
        .unwrap();
    let app = start_call_server(145).await;
    let partition =
        std::env::var("SYNCWAVE_RTC_FIXTURE_PAUSED_AUTHORITY_PARTITION").as_deref() == Ok("true");
    let (authority, cut) = if partition {
        let (address, task) =
            cuttable_authority(app.base.trim_start_matches("http://").parse().unwrap()).await;
        (format!("http://{address}"), Some(task))
    } else {
        (app.base.clone(), None)
    };
    let mut node = CandidateNode::start(binary, &authority, &required("SYNCWAVE_P0_NODE_A_TOKEN"));
    node.ready(&http).await;
    let pid = node.process.id();
    let ready = format!("http://127.0.0.1:{}/", node.port);
    let tokens = media_grants(&app, call, actors).await;
    let mut driver = isolated_media_command(required("SYNCWAVE_RTC_P0_CANDIDATE_DRIVER"))
        .args([
            "-test.run=^TestSyncwaveCandidatePauseRevocation$",
            "-test.timeout=45s",
            "-test.v",
        ])
        .env("SYNCWAVE_RTC_P0_FIRST_PORT", node.port.to_string())
        .env("SYNCWAVE_RTC_P0_FIRST_TOKEN", &tokens[0])
        .env("SYNCWAVE_RTC_P0_SECOND_TOKEN", &tokens[1])
        .env("SYNCWAVE_RTC_P0_MEDIA_FAULT", "media-node-pause")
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
            if matches!(line.as_str(), READY | QUIET | BASELINE | FENCED) {
                let _ = markers.send(line);
            } else if line.starts_with("SYNCWAVE_PAUSE_WIRE ")
                || line.contains("Error Trace:")
                || line.contains("Error:")
                || line.starts_with("--- FAIL:")
            {
                eprintln!("Go pause probe: {line}");
            }
        }
        driver.wait().unwrap()
    });
    expect_stage(&mut observed, READY, Duration::from_secs(12)).await;
    let started = Instant::now();
    let paused = PausedChild::suspend(&node.process);
    control.write_all(b"{\"Paused\":true}\n").unwrap();
    assert!(
        http.get(&ready).send().await.is_err(),
        "a paused process must not respond"
    );
    expect_stage(
        &mut observed,
        QUIET,
        Duration::from_secs(3).saturating_sub(started.elapsed()),
    )
    .await;
    let quiet_ms = started.elapsed().as_millis();

    let logout = http
        .post(format!("{identity}/v1/auth/logout"))
        .bearer_auth(&actors[0].access)
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::NO_CONTENT);
    let committed = Instant::now();
    let mut checks = Vec::with_capacity(2);
    for actor in actors {
        let (participant, seat): (SnowflakeId, i64) = sqlx::query_as(
            "SELECT participant_id, seat_generation FROM rtc_call_members WHERE call_id = $1 AND user_id = $2",
        ).bind(call).bind(actor.user).fetch_one(pool).await.unwrap();
        checks.push(json!({
            "call_id": call, "room_generation": 1, "participant_id": participant, "seat_generation": seat,
        }));
    }
    let response = http
        .post(format!("{}/internal/v1/rtc/lease-checks", app.base))
        .bearer_auth(required("SYNCWAVE_P0_NODE_A_TOKEN"))
        .json(&json!({"nonce":"81c738826ce84052924542073397e56b","checks": checks}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let decision: serde_json::Value = response.json().await.unwrap();
    assert_eq!(decision["checks"][0]["allowed"], false);
    assert_eq!(decision["checks"][1]["allowed"], true);
    println!("rtc_media_pause_authority=revoked_denied,remaining_allowed");
    if let Some(cut) = cut {
        cut.abort();
        let _ = cut.await;
    }
    tokio::time::sleep(Duration::from_millis(3250)).await;
    control.write_all(b"{\"CaptureBaseline\":true}\n").unwrap();
    expect_stage(&mut observed, BASELINE, Duration::from_secs(2)).await;
    let pause_after_revocation_ms = committed.elapsed().as_millis();
    paused.resume();
    node.ready(&http).await;
    assert_eq!(node.process.id(), pid);
    serde_json::to_writer(
        &mut control,
        &json!({"Resumed": true, "Partition": partition}),
    )
    .unwrap();
    control.write_all(b"\n").unwrap();
    drop(control);
    expect_stage(&mut observed, FENCED, Duration::from_secs(14)).await;
    assert!(result.await.unwrap().success());

    let path = format!("/v1/calls/{call}/media-authorization");
    let (revoked, _) = call_api(&app, Method::POST, &path, actors[0], None).await;
    let (retained, _) = call_api(&app, Method::POST, &path, actors[1], None).await;
    assert_eq!(revoked, StatusCode::UNAUTHORIZED);
    assert_eq!(retained, StatusCode::OK);
    let binding: (String, i64) =
        sqlx::query_as("SELECT media_node_id, room_generation FROM rtc_calls WHERE id = $1")
            .bind(call)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(binding, ("p0-a".to_owned(), 1));
    println!("rtc_media_pause pid={pid} initial_quiet_upper_ms={quiet_ms} pause_after_revocation_ms={pause_after_revocation_ms} authority_partition={partition}");
    println!("rtc_media_pause_resume=same_pid,no_old_rtp,first_and_resume_fenced revoked=401 remaining=200");
}
