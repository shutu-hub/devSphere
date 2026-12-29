use super::{
    accept_load_call, create_load_call, schedule_workers, start_load_worker, start_steady_window,
    try_refresh_load_accounts, verify_join_receipts, Client, LoadRoom, RoomGrant, SoakRetirement,
    WorkerReadiness,
};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use futures_util::{stream, StreamExt};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};
use tokio::{sync::oneshot, task::JoinHandle, time::timeout};

pub(super) struct WorkerHandoff {
    eligible: Option<oneshot::Sender<()>>,
    approval: mpsc::Receiver<Option<DateTime<Utc>>>,
    retired: Option<oneshot::Sender<Value>>,
}

impl WorkerHandoff {
    pub(super) fn await_replacement(&mut self, deadline: Instant) -> Option<DateTime<Utc>> {
        self.eligible.take()?.send(()).ok()?;
        self.approval
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
            .flatten()
    }

    pub(super) fn notify_retired(&mut self, evidence: Value) {
        if let Some(retired) = self.retired.take() {
            let _ = retired.send(evidence);
        }
    }
}

pub(super) struct HandoffControl {
    eligible: oneshot::Receiver<()>,
    approval: mpsc::Sender<Option<DateTime<Utc>>>,
    retired: oneshot::Receiver<Value>,
}

pub(super) fn handoff_channels() -> (WorkerHandoff, HandoffControl) {
    let (eligible_tx, eligible_rx) = oneshot::channel();
    let (approval_tx, approval_rx) = mpsc::channel();
    let (retired_tx, retired_rx) = oneshot::channel();
    (
        WorkerHandoff {
            eligible: Some(eligible_tx),
            approval: approval_rx,
            retired: Some(retired_tx),
        },
        HandoffControl {
            eligible: eligible_rx,
            approval: approval_tx,
            retired: retired_rx,
        },
    )
}

pub(super) struct HandoffEnvironment<'a> {
    pub(super) pool: &'a PgPool,
    pub(super) http: &'a Client,
    pub(super) identity: &'a str,
    pub(super) authority: &'a str,
    pub(super) signal_ports: [u16; 2],
    pub(super) ice_ranges: [Option<(u16, u16)>; 2],
    pub(super) seconds: u64,
    pub(super) cycle: usize,
}

pub(super) struct ReplacementRoom {
    call: SnowflakeId,
    worker: JoinHandle<bool>,
    cancel: mpsc::Sender<()>,
}

impl ReplacementRoom {
    fn cancel(&self) {
        let _ = self.cancel.send(());
    }

    pub(super) async fn finish(self, env: &HandoffEnvironment<'_>, room: &mut LoadRoom) -> bool {
        let media_ok = self.worker.await.unwrap();
        let ended = end_and_verify(env, self.call, room, false).await;
        println!(
            "rtc_soak_handoff_replacement_end cycle={} call={} media_ok={media_ok} ended={ended}",
            env.cycle, self.call
        );
        media_ok && ended
    }
}

pub(super) struct HandoffResult {
    pub(super) replacement: Option<ReplacementRoom>,
    pub(super) old_ended: bool,
}

async fn end_and_verify(
    env: &HandoffEnvironment<'_>,
    call: SnowflakeId,
    room: &mut LoadRoom,
    allow_already_terminal: bool,
) -> bool {
    let Ok(Some((state, has_slot))) = sqlx::query_as::<_, (String, bool)>(
        "SELECT state, EXISTS(SELECT 1 FROM rtc_user_slots WHERE call_id=$1) FROM rtc_calls WHERE id=$1",
    ).bind(call).fetch_optional(env.pool).await else { return false; };
    if state == "ended" {
        return allow_already_terminal && !has_slot;
    }
    if !try_refresh_load_accounts(env.http, env.identity, std::slice::from_mut(room)).await {
        return false;
    }
    let action = if state == "ringing" { "cancel" } else { "end" };
    let Ok(response) = env
        .http
        .post(format!("{}/v1/calls/{call}/{action}", env.authority))
        .bearer_auth(&room.members[0].access)
        .json(&json!({"command_id":random_correlation_id()}))
        .send()
        .await
    else {
        return false;
    };
    if response.status() != StatusCode::OK {
        return false;
    }
    sqlx::query_scalar::<_, bool>(
        "SELECT state='ended' AND NOT EXISTS(SELECT 1 FROM rtc_user_slots WHERE call_id=$1) FROM rtc_calls WHERE id=$1",
    ).bind(call).fetch_one(env.pool).await.unwrap_or(false)
}

async fn decline_preparation(
    env: &HandoffEnvironment<'_>,
    spare: &mut LoadRoom,
    call: Option<SnowflakeId>,
    phase: &'static str,
) -> HandoffResult {
    // If the create response was lost, check the pre-provisioned spare room.
    // Do not issue a second create for the same uncertain attempt.
    let call = match call {
        Some(call) => Some(call),
        None => sqlx::query_scalar("SELECT id FROM rtc_calls WHERE room_id=$1 AND state<>'ended'")
            .bind(spare.id)
            .fetch_optional(env.pool)
            .await
            .ok()
            .flatten(),
    };
    let cleaned = match call {
        Some(call) => Some(end_and_verify(env, call, spare, true).await),
        None => None,
    };
    println!(
        "rtc_soak_handoff_declined phase={phase} spare_call={call:?} cleanup_verified={cleaned:?}"
    );
    HandoffResult {
        replacement: None,
        old_ended: false,
    }
}

pub(super) async fn run_handoff(
    control: HandoffControl,
    env: &HandoffEnvironment<'_>,
    target: SoakRetirement,
    old_call: SnowflakeId,
    old_room: &mut LoadRoom,
    spare: &mut LoadRoom,
    mut grant: RoomGrant,
) -> HandoffResult {
    let HandoffControl {
        eligible,
        approval,
        retired,
    } = control;
    if !matches!(
        timeout(Duration::from_secs(env.seconds + 5), eligible).await,
        Ok(Ok(()))
    ) {
        println!(
            "rtc_soak_handoff_declined room={} reason=old_window_unobserved",
            target.room
        );
        return HandoffResult {
            replacement: None,
            old_ended: false,
        };
    }

    if !try_refresh_load_accounts(env.http, env.identity, std::slice::from_mut(spare)).await {
        return decline_preparation(env, spare, None, "spare_session").await;
    }
    let Some(new_call) = create_load_call(env.http, env.authority, spare).await else {
        return decline_preparation(env, spare, None, "create").await;
    };
    if !accept_load_call(env.http, env.authority, spare, new_call).await {
        return decline_preparation(env, spare, Some(new_call), "accept").await;
    }
    let Ok(node) =
        sqlx::query_scalar::<_, String>("SELECT media_node_id FROM rtc_calls WHERE id=$1")
            .bind(new_call)
            .fetch_one(env.pool)
            .await
    else {
        return decline_preparation(env, spare, Some(new_call), "placement").await;
    };
    if spare
        .expected_node
        .is_some_and(|expected| expected != node.as_str())
    {
        return decline_preparation(env, spare, Some(new_call), "placement").await;
    }
    let node_index = match node.as_str() {
        "p0-a" => 0,
        "p0-b" => 1,
        _ => return decline_preparation(env, spare, Some(new_call), "placement").await,
    };
    grant.port = env.signal_ports[node_index];
    grant.media_udp_range = env.ice_ranges[node_index];
    let tokens: Vec<Option<String>> = stream::iter(&spare.members)
        .map(|actor| async move {
            let response = env
                .http
                .post(format!(
                    "{}/v1/calls/{new_call}/media-authorization",
                    env.authority
                ))
                .bearer_auth(&actor.access)
                .send()
                .await
                .ok()?;
            if response.status() != StatusCode::OK {
                return None;
            }
            Some(
                response.json::<Value>().await.ok()?["token"]
                    .as_str()?
                    .to_owned(),
            )
        })
        .buffered(4)
        .collect()
        .await;
    let Some(tokens) = tokens.into_iter().collect::<Option<Vec<_>>>() else {
        return decline_preparation(env, spare, Some(new_call), "media_authorization").await;
    };
    grant.tokens = tokens;
    let (started_tx, started) = oneshot::channel();
    let (qualified_tx, qualified) = oneshot::channel();
    let seconds = env.seconds - target.period * target.windows;
    let cycle = env.cycle;
    let (cancel, cancelled) = mpsc::channel();
    let worker = tokio::task::spawn_blocking(move || {
        run_replacement_worker(
            grant,
            seconds,
            cycle,
            target,
            started_tx,
            qualified_tx,
            cancelled,
        )
    });
    let replacement = ReplacementRoom {
        call: new_call,
        worker,
        cancel,
    };
    let signed_join = match timeout(Duration::from_secs(65), started).await {
        Ok(Ok(true)) => {
            verify_join_receipts(env.pool, &[new_call], spare.members.len() as i64, cycle).await
        }
        _ => false,
    };
    let ready_utc = if signed_join {
        timeout(Duration::from_secs(target.period + 10), qualified)
            .await
            .ok()
            .and_then(Result::ok)
            .flatten()
    } else {
        None
    };
    println!("rtc_soak_handoff_replacement cycle={cycle} room={} call={new_call} signed_join={signed_join} first_verified_utc={ready_utc:?}", target.room);
    if approval.send(ready_utc).is_err() || ready_utc.is_none() {
        replacement.cancel();
        return HandoffResult {
            replacement: Some(replacement),
            old_ended: false,
        };
    }
    let Ok(Ok(evidence)) = timeout(Duration::from_secs(target.period + 10), retired).await else {
        println!(
            "rtc_soak_handoff_declined room={} reason=old_cleanup_unconfirmed",
            target.room
        );
        replacement.cancel();
        return HandoffResult {
            replacement: Some(replacement),
            old_ended: false,
        };
    };
    let old_until: DateTime<Utc> = evidence["observed_until_utc"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    if old_until < ready_utc.unwrap() {
        println!(
            "rtc_soak_handoff_declined room={} reason=overlap_unconfirmed",
            target.room
        );
        replacement.cancel();
        return HandoffResult {
            replacement: Some(replacement),
            old_ended: false,
        };
    }
    let old_ended = end_and_verify(env, old_call, old_room, false).await;
    println!(
        "SYNCWAVE_RTC_SOAK_HANDOFF {}",
        json!({
            "cycle": cycle, "room": target.room, "old_call": old_call, "replacement_call": new_call,
            "old_observed_until": old_until, "replacement_verified_at": ready_utc, "old_ended": old_ended,
        })
    );
    if !old_ended {
        replacement.cancel();
    }
    HandoffResult {
        replacement: Some(replacement),
        old_ended,
    }
}

fn run_replacement_worker(
    grant: RoomGrant,
    seconds: u64,
    cycle: usize,
    target: SoakRetirement,
    started: oneshot::Sender<bool>,
    qualified: oneshot::Sender<Option<DateTime<Utc>>>,
    cancelled: mpsc::Receiver<()>,
) -> bool {
    let (ready_tx, ready) = mpsc::channel();
    let deferred = grant.defer_publish;
    let directory = super::required("SYNCWAVE_RTC_MEDIA_SOAK_EVIDENCE");
    let log = Path::new(&directory).join(format!("soak-handoff-replacement-{cycle}.jsonl"));
    let watch = SoakRetirement {
        windows: 1,
        ..target
    };
    let mut driver = start_load_worker(
        0,
        &[grant],
        seconds,
        ready_tx,
        None,
        [0, 0],
        cycle,
        Some(watch),
        Some(&log),
        None,
    );
    println!(
        "rtc_soak_handoff_worker cycle={cycle} pid={}",
        driver.process.id()
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let active = loop {
        let Ok((_, event)) = ready.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        else {
            break false;
        };
        match event {
            WorkerReadiness::Transport if deferred => {
                if schedule_workers(std::slice::from_mut(&mut driver), 0).is_none() {
                    break false;
                }
            }
            WorkerReadiness::Media => {
                break start_steady_window(std::slice::from_mut(&mut driver), &ready)
            }
            _ => break false,
        }
    };
    let _ = started.send(active);
    if !active {
        let _ = qualified.send(None);
        return false;
    }
    let proof = match ready.recv_timeout(Duration::from_secs(target.period + 10)) {
        Ok((
            _,
            WorkerReadiness::SoakRetirementWindow {
                index: 1,
                passed: true,
                utc,
            },
        )) => Some(utc),
        _ => None,
    };
    let _ = qualified.send(proof);
    let status = loop {
        if let Some(status) = driver.process.try_wait().unwrap() {
            break status;
        }
        match cancelled.recv_timeout(Duration::from_millis(100)) {
            Ok(()) => {
                driver.input.take();
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until && driver.process.try_wait().unwrap().is_none() {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if driver.process.try_wait().unwrap().is_none() {
                    let _ = driver.process.kill();
                }
                break driver.process.wait().unwrap();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break driver.process.wait().unwrap(),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    driver.input.take();
    let (lines, samples) = driver.output.take().unwrap().join().unwrap();
    for line in lines {
        println!("rtc_soak_handoff_worker_output {line}");
    }
    for panic in driver.panics.take().unwrap().join().unwrap() {
        println!("rtc_soak_handoff_worker_panic category={panic}");
    }
    println!(
        "rtc_soak_handoff_worker_exit cycle={cycle} status={status} observed={samples} expected={}",
        driver.expected_samples
    );
    proof.is_some() && status.success() && samples == driver.expected_samples
}
