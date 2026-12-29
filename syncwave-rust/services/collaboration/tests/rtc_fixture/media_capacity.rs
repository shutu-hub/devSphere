use super::{
    add_room_member, attach_media_seat, isolated_media_command, issue_media, login_device,
    media_cpu_affinity::{self, MediaCpuAffinity},
    required, CandidateFixtureOptions, CandidateNode, EndpointSession, MEDIA_EVENTS_URI,
};
use axum::{
    extract::Request,
    http::StatusCode,
    middleware::{self, Next},
    Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{stream, StreamExt};
use reqwest::Client;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    fs::File,
    io::{BufRead, BufReader, BufWriter, Write},
    net::Ipv4Addr,
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use syncwave_collaboration::rtc_lease_timings::{self, LeaseAuthorityTimings};
use syncwave_platform::id::{random_correlation_id, IdGenerator, SnowflakeId};
use tokio::{net::TcpListener, sync::oneshot};

#[path = "media_soak_handoff.rs"]
mod soak_handoff;

#[derive(Serialize)]
struct LeaseStageSample {
    started_ms: i64,
    elapsed_us: u64,
    status: u16,
    #[serde(flatten)]
    timings: LeaseAuthorityTimings,
}

#[derive(Default)]
struct LeaseSamples {
    http: Vec<(u128, u16)>,
    stages: Vec<LeaseStageSample>,
}

fn write_lease_stage_samples(path: &Path, samples: Vec<LeaseStageSample>) -> std::io::Result<()> {
    let mut file = BufWriter::new(File::create(path)?);
    for sample in samples {
        serde_json::to_writer(&mut file, &sample).map_err(std::io::Error::other)?;
        writeln!(&mut file)?;
    }
    file.flush()
}

fn reserve_udp_range(ip: Ipv4Addr, count: u16) -> (Vec<std::net::UdpSocket>, (u16, u16)) {
    use std::net::UdpSocket;
    for _ in 0..40 {
        let first = UdpSocket::bind((ip, 0)).unwrap();
        let start = first.local_addr().unwrap().port();
        let Some(end) = start.checked_add(count - 1) else {
            continue;
        };
        let attempts = (1..count).map(|offset| UdpSocket::bind((ip, start + offset)));
        if let Ok(rest) = attempts.collect::<Result<Vec<_>, _>>() {
            let sockets = std::iter::once(first).chain(rest).collect();
            return (sockets, (start, end));
        }
    }
    panic!("could not reserve isolated UDP ports for the media fixture");
}

fn reserve_ice_udp_range(ip: Ipv4Addr, count: u16) -> (Vec<std::net::UdpSocket>, (u16, u16)) {
    use std::net::UdpSocket;
    // Keep long fixture ranges below the default Windows dynamic port range.
    const FIRST: u16 = 20_000;
    const LAST: u16 = 47_999;
    let blocks = (LAST - FIRST + 1) / count;
    let seed = UdpSocket::bind((ip, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    for offset in 0..blocks {
        let first = FIRST + ((seed % blocks + offset) % blocks) * count;
        let last = first + count - 1;
        if let Ok(sockets) = (first..=last)
            .map(|port| UdpSocket::bind((ip, port)))
            .collect::<Result<Vec<_>, _>>()
        {
            return (sockets, (first, last));
        }
    }
    panic!("could not reserve a dedicated ICE UDP range for the fixture");
}

async fn record_node_metrics(
    http: Client,
    ports: [u16; 2],
    path: String,
    mut stop: oneshot::Receiver<()>,
) {
    let mut writer = BufWriter::new(File::create(path).unwrap());
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    loop {
        tokio::select! {
            _ = &mut stop => return,
            _ = tick.tick() => {}
        }
        let timestamp = chrono::Utc::now().to_rfc3339();
        for (index, port) in ports.into_iter().enumerate() {
            let reply = http
                .get(format!("http://127.0.0.1:{port}/metrics"))
                .timeout(Duration::from_secs(1))
                .send()
                .await;
            let lines = match reply {
                Ok(response) if response.status().is_success() => response.text().await.ok(),
                _ => None,
            };
            let values = lines.as_deref().map(|lines| {
                lines
                    .lines()
                    .filter(|line| {
                        [
                            "livekit_packet_total{",
                            "livekit_packet_bytes{",
                            "livekit_nack_total{",
                            "livekit_rtx_capped_total{",
                            "livekit_room_total{",
                            "livekit_participant_total{",
                            "livekit_track_subscribed_total{",
                        ]
                        .iter()
                        .any(|prefix| line.starts_with(prefix))
                    })
                    .collect::<Vec<_>>()
            });
            serde_json::to_writer(
                &mut writer,
                &json!({"utc":timestamp,"node":index,"metrics":values}),
            )
            .unwrap();
            writer.write_all(b"\n").unwrap();
        }
        writer.flush().unwrap();
    }
}

#[derive(Clone, Copy)]
enum Profile {
    DirectAudio,
    DirectVideo,
    Group,
}

impl Profile {
    fn named(name: &str) -> Self {
        match name {
            "direct-audio" => Self::DirectAudio,
            "direct-video" => Self::DirectVideo,
            "group" => Self::Group,
            _ => panic!("unknown RTC media load profile"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::DirectAudio => "direct-audio",
            Self::DirectVideo => "direct-video",
            Self::Group => "group",
        }
    }

    fn seats(&self) -> usize {
        if self.is_group() {
            16
        } else {
            2
        }
    }

    fn is_group(&self) -> bool {
        matches!(self, Self::Group)
    }

    fn media_kind(&self) -> &'static str {
        if matches!(self, Self::DirectAudio) {
            "audio"
        } else {
            "video"
        }
    }
}

#[derive(Serialize)]
struct RoomGrant {
    room: usize,
    port: u16,
    media_ip: Ipv4Addr,
    #[serde(skip_serializing_if = "Option::is_none")]
    media_udp_range: Option<(u16, u16)>,
    profile: &'static str,
    join_delay_ms: u64,
    publish_delay_ms: u64,
    seat_join_parallel: u16,
    seat_publish_parallel: u16,
    worker_seat_limit: usize,
    defer_publish: bool,
    graceful_leave: bool,
    room_source_clock: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    fixed_opus_rtp: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stagger_voice_clocks: Option<bool>,
    source_clock_seats: usize,
    soak_sample_seconds: u64,
    soak_retirable: bool,
    tokens: Vec<String>,
}

#[derive(Clone)]
struct RemoteLoad {
    ssh: String,
    target: String,
    known_hosts: String,
    driver: String,
    source_directory: String,
    launcher: String,
    launcher_sha256: String,
    driver_sha256: String,
    manifest_sha256: String,
    local_host_id: String,
    first_port: u16,
    media_ip: Ipv4Addr,
}

impl RemoteLoad {
    fn from_environment(workers: usize) -> Option<Self> {
        let target = std::env::var("SYNCWAVE_RTC_MEDIA_LOAD_SSH_TARGET").ok()?;
        let first_port: u16 = required("SYNCWAVE_RTC_MEDIA_LOAD_REMOTE_FIRST_PORT")
            .parse()
            .unwrap();
        assert!(first_port >= 1024 && first_port.checked_add((2 * workers - 1) as u16).is_some());
        let media_ip: Ipv4Addr = required("SYNCWAVE_RTC_MEDIA_LOAD_NODE_IP").parse().unwrap();
        assert!(!media_ip.is_loopback() && !media_ip.is_unspecified() && !media_ip.is_multicast());
        Some(Self {
            target,
            first_port,
            media_ip,
            ssh: required("SYNCWAVE_RTC_MEDIA_LOAD_SSH_EXE"),
            known_hosts: required("SYNCWAVE_RTC_MEDIA_LOAD_KNOWN_HOSTS"),
            driver: required("SYNCWAVE_RTC_MEDIA_LOAD_REMOTE_DRIVER"),
            source_directory: required("SYNCWAVE_RTC_MEDIA_LOAD_REMOTE_SOURCES"),
            launcher: required("SYNCWAVE_RTC_MEDIA_LOAD_REMOTE_LAUNCHER"),
            launcher_sha256: required("SYNCWAVE_RTC_MEDIA_LOAD_LAUNCHER_SHA256"),
            driver_sha256: required("SYNCWAVE_RTC_MEDIA_LOAD_DRIVER_SHA256"),
            manifest_sha256: required("SYNCWAVE_RTC_MEDIA_LOAD_MANIFEST_SHA256"),
            local_host_id: required("SYNCWAVE_RTC_MEDIA_LOAD_CONTROLLER_ID"),
        })
    }

    fn ports(&self, worker: usize) -> [u16; 2] {
        let port = self.first_port + (2 * worker) as u16;
        [port, port + 1]
    }

    fn command(&self, worker: usize, local_ports: [u16; 2], seconds: u64, rooms: usize) -> Command {
        let mut command = isolated_media_command(&self.ssh);
        command.env("USERPROFILE", required("USERPROFILE"));
        command.args([
            "-F",
            "none",
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "GlobalKnownHostsFile=none",
            "-o",
            "UpdateHostKeys=no",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ConnectTimeout=8",
            "-o",
            "ServerAliveInterval=5",
            "-o",
            "ServerAliveCountMax=2",
            "-o",
        ]);
        command.arg(format!("UserKnownHostsFile=\"{}\"", self.known_hosts));
        let [first, second] = self.ports(worker);
        for (port, local) in [first, second].into_iter().zip(local_ports) {
            command.args(["-R", &format!("127.0.0.1:{port}:127.0.0.1:{local}")]);
        }
        let setup = format!(
            "$ErrorActionPreference='Stop'\n$launcher={}\n$launcherHash={}\n$driver={}\n$sources={}\n$driverHash={}\n$manifestHash={}\n$controllerId={}\n$profiles={}\n$seconds={seconds}\n$worker={worker}\n$rooms={rooms}\n$tunnelPorts=@({first},{second})\n$goProcs={}\n",
            ps_literal(&self.launcher),
            ps_literal(&self.launcher_sha256),
            ps_literal(&self.driver),
            ps_literal(&self.source_directory),
            ps_literal(&self.driver_sha256),
            ps_literal(&self.manifest_sha256),
            ps_literal(&self.local_host_id),
            ps_literal(&required("SYNCWAVE_RTC_MEDIA_LOAD_PROFILE")),
            ps_literal(&std::env::var("SYNCWAVE_RTC_MEDIA_WORKER_GO_PROCS").unwrap_or_default()),
        );
        // Verify the staged script while keeping the SSH shell command small on Windows.
        let bootstrap = "$code=[IO.File]::ReadAllBytes($launcher)\n$hash=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($code)).Replace('-','')\nif ($hash -ne $launcherHash) { [Console]::WriteLine('SYNCWAVE_RTC_WORKER_ERROR code=launcher_hash'); exit 1 }\n. ([ScriptBlock]::Create([Text.Encoding]::UTF8.GetString($code)))";
        let encoded = STANDARD.encode(
            setup
                .encode_utf16()
                .chain(bootstrap.encode_utf16())
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        command.args([
            &self.target,
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &encoded,
        ]);
        command
    }
}

fn ps_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

struct LoadWorker {
    process: Child,
    input: Option<ChildStdin>,
    output: Option<std::thread::JoinHandle<(Vec<String>, usize)>>,
    panics: Option<std::thread::JoinHandle<Vec<&'static str>>>,
    expected_samples: usize,
}

impl Drop for LoadWorker {
    fn drop(&mut self) {
        if self.process.try_wait().ok().flatten().is_none() {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}

enum WorkerReadiness {
    Transport,
    Media,
    SteadyArmed(i64),
    SteadyStarted(i64),
    SteadyRejected,
    SoakRetirementWindow {
        index: u64,
        passed: bool,
        utc: chrono::DateTime<chrono::Utc>,
    },
    SoakRetired(Value),
}

#[derive(Clone, Copy)]
struct SoakRetirement {
    room: usize,
    windows: u64,
    period: u64,
    seats: usize,
}

fn collect_load_output(
    stdout: ChildStdout,
    index: usize,
    ready: mpsc::Sender<(usize, WorkerReadiness)>,
    mut sample_log: Option<File>,
    retirement: Option<SoakRetirement>,
) -> (Vec<String>, usize) {
    let mut output = Vec::new();
    let mut samples = 0;
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let safe = line.trim();
        let state = match safe {
            "SYNCWAVE_RTC_WORKER_TRANSPORT_READY" => Some(WorkerReadiness::Transport),
            "SYNCWAVE_RTC_WORKER_READY" => Some(WorkerReadiness::Media),
            _ => steady_window_event(safe),
        };
        if let Some(state) = state {
            let _ = ready.send((index, state));
        }
        if let Some(sample) = safe.strip_prefix("SYNCWAVE_RTC_SOAK_SAMPLE ") {
            let log = sample_log
                .as_mut()
                .expect("soak worker requires a streaming evidence file");
            writeln!(log, "{sample}").expect("write soak sample");
            samples += 1;
            if let Some(target) = retirement {
                let sample: Value = serde_json::from_str(sample).expect("soak sample JSON");
                if sample["room"].as_u64() == Some(target.room as u64)
                    && sample["index"]
                        .as_u64()
                        .is_some_and(|value| value >= target.windows)
                {
                    let _ = ready.send((
                        index,
                        WorkerReadiness::SoakRetirementWindow {
                            index: sample["index"].as_u64().unwrap(),
                            passed: sample["passed"].as_bool() == Some(true),
                            utc: sample["utc"]
                                .as_str()
                                .unwrap()
                                .parse()
                                .expect("soak sample timestamp"),
                        },
                    ));
                }
            }
            continue;
        }
        if let (Some(_), Some(data)) = (retirement, safe.strip_prefix("SYNCWAVE_RTC_SOAK_RETIRED "))
        {
            let _ = ready.send((
                index,
                WorkerReadiness::SoakRetired(
                    serde_json::from_str(data).expect("retirement evidence JSON"),
                ),
            ));
        }
        if safe.starts_with("SYNCWAVE_RTC_")
            || safe.starts_with("--- FAIL:")
            || safe.starts_with("--- PASS:")
            || safe.starts_with("Error Trace:")
            || safe.starts_with("Messages:")
        {
            output.push(line);
        }
    }
    (output, samples)
}

fn steady_window_event(line: &str) -> Option<WorkerReadiness> {
    if line.starts_with("SYNCWAVE_RTC_BARRIER_ERROR ") {
        return Some(WorkerReadiness::SteadyRejected);
    }
    if let Some(scheduled) = line.strip_prefix("SYNCWAVE_RTC_STEADY_ARMED scheduled_unix_ms=") {
        return scheduled.parse().ok().map(WorkerReadiness::SteadyArmed);
    }
    line.strip_prefix("SYNCWAVE_RTC_STEADY_STARTED unix_ms=")?
        .parse()
        .ok()
        .map(WorkerReadiness::SteadyStarted)
}

fn collect_worker_panics(stderr: std::process::ChildStderr) -> Vec<&'static str> {
    BufReader::new(stderr)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| {
            let panic = line.trim_start().strip_prefix("panic:")?;
            // WebSocket or HTTP errors can contain connection metadata. Keep only these categories.
            Some(if panic.contains("websocket: bad handshake") {
                "websocket_upgrade"
            } else if panic.contains("i/o timeout") || panic.contains("deadline exceeded") {
                "timeout"
            } else {
                "panic"
            })
        })
        .collect()
}

fn start_load_worker(
    index: usize,
    grants: &[RoomGrant],
    seconds: u64,
    ready: mpsc::Sender<(usize, WorkerReadiness)>,
    remote: Option<&RemoteLoad>,
    local_ports: [u16; 2],
    cycle: usize,
    retirement: Option<SoakRetirement>,
    replacement_log: Option<&Path>,
    cpu_mask: Option<usize>,
) -> LoadWorker {
    let mut command = match remote {
        Some(remote) => remote.command(index, local_ports, seconds, grants.len()),
        None => {
            let mut command = isolated_media_command(required("SYNCWAVE_RTC_P0_CANDIDATE_DRIVER"));
            if let Ok(procs) = std::env::var("SYNCWAVE_RTC_MEDIA_WORKER_GO_PROCS") {
                command.env("GOMAXPROCS", procs);
            }
            command
                .env(
                    "SYNCWAVE_RTC_MEDIA_LOAD_SOURCES",
                    required("SYNCWAVE_RTC_MEDIA_LOAD_SOURCES"),
                )
                .env(
                    "SYNCWAVE_RTC_MEDIA_LOAD_PROFILE",
                    required("SYNCWAVE_RTC_MEDIA_LOAD_PROFILE"),
                )
                .env("SYNCWAVE_RTC_MEDIA_LOAD_SECONDS", seconds.to_string())
                .env("SYNCWAVE_RTC_MEDIA_LOAD_WORKER", index.to_string())
                .args(["-test.run=^TestSyncwaveConcurrentRoomSources$", "-test.v"])
                .arg(format!("-test.parallel={}", grants.len()))
                .arg(format!("-test.timeout={}s", seconds + 120));
            command
        }
    };
    let sample_seconds = grants[0].soak_sample_seconds;
    let sample_log = (sample_seconds > 0).then(|| {
        let directory = required("SYNCWAVE_RTC_MEDIA_SOAK_EVIDENCE");
        let path = replacement_log.map(Path::to_path_buf).unwrap_or_else(|| {
            Path::new(&directory).join(format!("soak-cycle-{cycle}-worker-{index}.jsonl"))
        });
        File::create(path).expect("create soak worker evidence")
    });
    let expected_samples = if sample_seconds > 0 {
        (seconds / sample_seconds) as usize * grants.len()
    } else {
        0
    };
    let mut process = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start RTC capacity driver");
    if let Some(mask) = cpu_mask {
        media_cpu_affinity::apply_to_child(&mut process, mask, &format!("load-worker-{index}"));
    }
    let stdout = process.stdout.take().unwrap();
    let stderr = process.stderr.take().unwrap();
    let output = std::thread::spawn(move || {
        collect_load_output(stdout, index, ready, sample_log, retirement)
    });
    let panics = std::thread::spawn(move || collect_worker_panics(stderr));
    let mut input = process.stdin.take().unwrap();
    let sent = serde_json::to_writer(&mut input, grants).is_ok()
        && input.write_all(b"\n").and_then(|()| input.flush()).is_ok();
    if !sent {
        println!("rtc_capacity_worker index={index} unable_to_send_grants=true");
    }
    LoadWorker {
        process,
        input: sent.then_some(input),
        output: Some(output),
        panics: Some(panics),
        expected_samples,
    }
}

fn run_load_workers(
    batches: mpsc::Receiver<Vec<RoomGrant>>,
    workers: usize,
    seconds: u64,
    profile: Option<&Path>,
    process_ids: [u32; 2],
    local_ports: [u16; 2],
    remote: Option<RemoteLoad>,
    cycle: usize,
    defer_publish: bool,
    publish_spread_ms: i64,
    room_publish_spread: bool,
    soak_started: Option<oneshot::Sender<bool>>,
    retirement: Option<SoakRetirement>,
    handoff: Option<soak_handoff::WorkerHandoff>,
    cpu_masks: Option<&[usize]>,
) -> bool {
    let (ready_tx, ready_rx) = mpsc::channel();
    let deadline = Instant::now() + Duration::from_secs(65);
    let mut drivers = Vec::with_capacity(workers);
    for index in 0..workers {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let Ok(mut batch) = batches.recv_timeout(remaining) else {
            println!("rtc_capacity_batch_missing cycle={cycle} worker={index}");
            break;
        };
        assert!(!batch.is_empty());
        assert!(batch.iter().all(|grant| grant.room % workers == index));
        if let Some(remote) = &remote {
            for grant in &mut batch {
                let node = local_ports
                    .iter()
                    .position(|port| *port == grant.port)
                    .unwrap();
                grant.port = remote.ports(index)[node];
            }
        }
        let driver = start_load_worker(
            index,
            &batch,
            seconds,
            ready_tx.clone(),
            remote.as_ref(),
            local_ports,
            cycle,
            retirement.filter(|target| target.room % workers == index),
            None,
            cpu_masks.map(|masks| masks[index]),
        );
        println!(
            "rtc_capacity_worker_started cycle={cycle} worker={index} rooms={} utc={}",
            batch.len(),
            chrono::Utc::now().to_rfc3339()
        );
        drivers.push(driver);
        record_load_targets(&drivers, process_ids, remote.is_none(), cycle);
    }
    drop(batches);
    drop(ready_tx);

    let mut announced = vec![false; workers];
    let mut transport_announced = vec![false; workers];
    let mut publish_released = !defer_publish;
    let ready = 'preparing: loop {
        while let Ok((index, state)) = ready_rx.try_recv() {
            match state {
                WorkerReadiness::Transport => transport_announced[index] = true,
                WorkerReadiness::Media => announced[index] = true,
                WorkerReadiness::SteadyArmed(_)
                | WorkerReadiness::SteadyStarted(_)
                | WorkerReadiness::SteadyRejected => {
                    println!("rtc_capacity_steady_window premature_confirmation worker={index}");
                    break 'preparing false;
                }
                WorkerReadiness::SoakRetirementWindow { .. } | WorkerReadiness::SoakRetired(_) => {
                    unreachable!("a soak sample cannot precede shared window scheduling")
                }
            }
        }
        if !publish_released && transport_announced.iter().all(|value| *value) {
            let worker_spread_ms = if room_publish_spread {
                0
            } else {
                publish_spread_ms
            };
            let Some(start) = schedule_workers(&mut drivers, worker_spread_ms) else {
                println!("rtc_capacity_publish_window dispatch_failed");
                break false;
            };
            println!(
                "rtc_capacity_publish_window scheduled_unix_ms={start} load_workers={workers} spread_ms={publish_spread_ms}"
            );
            if room_publish_spread {
                println!("rtc_capacity_publish_scope scope=room window_ms={publish_spread_ms}");
            }
            publish_released = true;
        }
        if announced.iter().all(|value| *value) {
            if !start_steady_window(&mut drivers, &ready_rx) {
                break false;
            }
            if let Some(directory) = profile {
                std::fs::write(directory.join("begin-profile"), "start\n").unwrap();
            }
            break true;
        }
        if Instant::now() >= deadline
            || drivers.len() != workers
            || drivers
                .iter_mut()
                .any(|d| d.process.try_wait().unwrap().is_some())
        {
            if !publish_released {
                let ready_workers = transport_announced.iter().filter(|ready| **ready).count();
                println!(
                    "rtc_capacity_publish_window did_not_start workers_ready={ready_workers} workers={workers}"
                );
            }
            println!("rtc_capacity_window did_not_start load_workers={workers}");
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if let Some(started) = soak_started {
        let _ = started.send(ready);
    }
    if !ready {
        for driver in &mut drivers {
            driver.input.take();
        }
        // EOF releases workers waiting at the barrier so their deferred Leave can run.
        let cleanup_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut remaining = 0;
            for driver in &mut drivers {
                if driver.process.try_wait().unwrap().is_none() {
                    remaining += 1;
                }
            }
            if remaining == 0 || Instant::now() >= cleanup_deadline {
                println!("rtc_capacity_worker_abort cycle={cycle} forced_stops={remaining}");
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        for driver in &mut drivers {
            if driver.process.try_wait().unwrap().is_none() {
                let _ = driver.process.kill();
            }
        }
    }
    let mut succeeded = ready;
    let mut handoff = handoff;
    let retirement_sent = if ready {
        retirement.and_then(|target| {
            retire_soak_room(
                &mut drivers,
                &ready_rx,
                workers,
                seconds,
                target,
                handoff.as_mut(),
            )
        })
    } else {
        None
    };
    let mut retirement_confirmed = false;
    for (index, driver) in drivers.iter_mut().enumerate() {
        let status = driver.process.wait().unwrap();
        driver.input.take();
        let (lines, samples) = driver.output.take().unwrap().join().unwrap();
        for line in lines {
            if let Some(data) = line.trim().strip_prefix("SYNCWAVE_RTC_SOAK_RETIRED ") {
                let evidence: Value = serde_json::from_str(data).expect("retirement evidence JSON");
                let target = retirement.expect("unexpected planned room retirement");
                let valid = retirement_sent
                    .is_some_and(|windows| valid_retirement(&evidence, target, windows))
                    && !retirement_confirmed
                    && index == target.room % workers;
                succeeded &= valid;
                retirement_confirmed = true;
            }
            println!("{line}");
        }
        for category in driver.panics.take().unwrap().join().unwrap() {
            println!("rtc_capacity_worker_panic index={index} category={category}");
        }
        println!("rtc_capacity_worker index={index} exit={status}");
        if driver.expected_samples > 0 {
            println!(
                "rtc_soak_samples cycle={cycle} worker={index} observed={samples} expected={}",
                driver.expected_samples
            );
        }
        succeeded &= status.success() && samples == driver.expected_samples;
    }
    if retirement.is_some() {
        succeeded &= retirement_sent.is_some() && retirement_confirmed;
    }
    succeeded
}

fn valid_retirement(evidence: &Value, target: SoakRetirement, windows: u64) -> bool {
    evidence["room"] == target.room
        && evidence["windows"] == windows
        && evidence["failing_windows"] == 0
        && evidence["seats"] == target.seats
        && evidence["leave_acks"] == target.seats
}

fn retire_soak_room(
    drivers: &mut [LoadWorker],
    ready: &mpsc::Receiver<(usize, WorkerReadiness)>,
    workers: usize,
    seconds: u64,
    target: SoakRetirement,
    mut handoff: Option<&mut soak_handoff::WorkerHandoff>,
) -> Option<u64> {
    let worker = target.room % workers;
    let deadline = Instant::now() + Duration::from_secs(seconds + 5);
    let mut replacement = None;
    while let Ok((index, event)) =
        ready.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        if index != worker {
            continue;
        }
        let WorkerReadiness::SoakRetirementWindow {
            index: windows,
            passed,
            utc,
        } = event
        else {
            continue;
        };
        if !passed {
            println!(
                "rtc_soak_retirement_not_issued room={} reason=invalid_window",
                target.room
            );
            return None;
        }
        if let Some(control) = handoff.as_mut() {
            if replacement.is_none() {
                replacement = Some(control.await_replacement(deadline)?);
                continue;
            }
            if replacement.is_some_and(|ready_utc| utc < ready_utc) {
                continue;
            }
        }
        let Some(pipe) = drivers[worker].input.as_mut() else {
            return None;
        };
        let sent = serde_json::to_writer(
            &mut *pipe,
            &json!({"action":"retire-room","room":target.room}),
        )
        .is_ok()
            && pipe.write_all(b"\n").and_then(|()| pipe.flush()).is_ok();
        if !sent {
            return None;
        }
        drivers[worker].expected_samples -= (seconds / target.period - windows) as usize;
        println!(
            "rtc_soak_retirement_sent room={} after_windows={windows} worker={worker}",
            target.room
        );
        if let Some(control) = handoff {
            let evidence = loop {
                let Ok((index, event)) =
                    ready.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                else {
                    break None;
                };
                if index == worker {
                    if let WorkerReadiness::SoakRetired(evidence) = event {
                        break valid_retirement(&evidence, target, windows).then_some(evidence);
                    }
                }
            };
            control.notify_retired(evidence?);
        }
        return Some(windows);
    }
    println!(
        "rtc_soak_retirement_not_issued room={} reason=window_unobserved",
        target.room
    );
    None
}

fn schedule_workers(drivers: &mut [LoadWorker], spread_ms: i64) -> Option<i64> {
    let start = chrono::Utc::now().timestamp_millis() + 1000;
    send_scheduled_window(drivers, start, spread_ms).then_some(start)
}

fn send_scheduled_window(drivers: &mut [LoadWorker], start: i64, spread_ms: i64) -> bool {
    let mut dispatched = true;
    let slots = drivers.len().saturating_sub(1).max(1) as i64;
    for (index, driver) in drivers.iter_mut().enumerate() {
        let release = start + index as i64 * spread_ms / slots;
        dispatched &= driver.input.as_mut().is_some_and(|input| {
            writeln!(input, "{release}")
                .and_then(|()| input.flush())
                .is_ok()
        });
    }
    dispatched
}

const STEADY_WINDOW_LEAD: Duration = Duration::from_secs(6);
const STEADY_WINDOW_REPORT_GRACE: Duration = Duration::from_millis(750);
const STEADY_WINDOW_TOLERANCE_MS: u64 = 250;

fn start_steady_window(
    drivers: &mut [LoadWorker],
    events: &mpsc::Receiver<(usize, WorkerReadiness)>,
) -> bool {
    let end = Instant::now() + STEADY_WINDOW_LEAD + STEADY_WINDOW_REPORT_GRACE;
    let start = chrono::Utc::now().timestamp_millis() + STEADY_WINDOW_LEAD.as_millis() as i64;
    if !send_scheduled_window(drivers, start, 0) {
        println!("rtc_capacity_steady_window dispatch_failed");
        return false;
    }
    println!(
        "rtc_capacity_window scheduled_unix_ms={start} load_workers={}",
        drivers.len()
    );
    let mut states = vec![SteadyWindowState::Waiting; drivers.len()];
    while !states
        .iter()
        .all(|state| *state == SteadyWindowState::Started)
    {
        let Ok((worker, event)) =
            events.recv_timeout(end.saturating_duration_since(Instant::now()))
        else {
            println!("rtc_capacity_steady_window confirmation_timeout");
            return false;
        };
        if !states
            .get_mut(worker)
            .is_some_and(|state| state.apply(event, start))
        {
            println!("rtc_capacity_steady_window confirmation_rejected worker={worker}");
            return false;
        }
    }
    println!(
        "rtc_capacity_steady_window confirmed_unix_ms={start} load_workers={}",
        drivers.len()
    );
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SteadyWindowState {
    Waiting,
    Armed,
    Started,
}

impl SteadyWindowState {
    fn apply(&mut self, event: WorkerReadiness, start: i64) -> bool {
        match (*self, event) {
            (Self::Waiting, WorkerReadiness::SteadyArmed(target)) if target == start => {
                *self = Self::Armed;
            }
            (Self::Armed, WorkerReadiness::SteadyStarted(actual))
                if start.abs_diff(actual) <= STEADY_WINDOW_TOLERANCE_MS =>
            {
                *self = Self::Started;
            }
            _ => return false,
        }
        true
    }
}

#[test]
fn steady_window_requires_the_right_arming_and_an_in_tolerance_start() {
    let start = 10_000;
    let mut state = SteadyWindowState::Waiting;
    assert!(!state.apply(WorkerReadiness::SteadyStarted(start), start));
    assert!(!state.apply(WorkerReadiness::SteadyArmed(start + 1), start));
    assert!(state.apply(WorkerReadiness::SteadyArmed(start), start));
    assert!(!state.apply(WorkerReadiness::SteadyArmed(start), start));
    assert!(!state.apply(WorkerReadiness::SteadyStarted(start + 251), start));
    assert!(!state.apply(WorkerReadiness::SteadyStarted(start - 251), start));
    assert!(state.apply(WorkerReadiness::SteadyStarted(start + 250), start));
    assert!(!state.apply(WorkerReadiness::SteadyStarted(start), start));
}

fn record_load_targets(drivers: &[LoadWorker], process_ids: [u32; 2], local: bool, cycle: usize) {
    if let Ok(path) = std::env::var("SYNCWAVE_RTC_MEDIA_LOAD_RESOURCE_TARGETS") {
        let mut targets = serde_json::Map::new();
        targets.insert("sfu_a".into(), process_ids[0].into());
        targets.insert("sfu_b".into(), process_ids[1].into());
        targets.insert("authority".into(), std::process::id().into());
        if local {
            for (index, driver) in drivers.iter().enumerate() {
                targets.insert(format!("load_{index}"), driver.process.id().into());
            }
        }
        let path = format!("{path}.{cycle}.{}", drivers.len());
        let pending = format!("{path}.pending");
        std::fs::write(&pending, json!(targets).to_string()).unwrap();
        std::fs::rename(pending, path).unwrap();
    }
}

struct LoadRoom {
    id: SnowflakeId,
    profile: Profile,
    members: Vec<EndpointSession>,
    expected_node: Option<&'static str>,
}

fn capacity_room_id(ids: &IdGenerator, expected: Option<&str>) -> SnowflakeId {
    use sha2::{Digest, Sha256};

    let Some(expected) = expected else {
        return ids.next().unwrap();
    };
    // Match the pinned Collaboration initial placement, then verify against
    // each real call's authority state. This only selects fixture inputs.
    for _ in 0..128 {
        let id = ids.next().unwrap();
        let text = id.to_string();
        let selected = ["p0-a", "p0-b"].into_iter().max_by_key(|node| {
            let mut digest = Sha256::new();
            digest.update(text.as_bytes());
            digest.update(b":");
            digest.update(node.as_bytes());
            (digest.finalize(), *node)
        });
        if selected == Some(expected) {
            return id;
        }
    }
    panic!("the fixture could not prepare a room for its planned media node");
}

async fn seed_room(pool: &PgPool, room: &LoadRoom) {
    let owner = room.members[0].user;
    let room_type = if room.profile.is_group() {
        "group"
    } else {
        "direct"
    };
    let name = room
        .profile
        .is_group()
        .then_some("RTC media capacity fixture");
    sqlx::query("INSERT INTO rooms (id,type,name,created_by) VALUES ($1,$2,$3,$4)")
        .bind(room.id)
        .bind(room_type)
        .bind(name)
        .bind(owner)
        .execute(pool)
        .await
        .unwrap();
    if !room.profile.is_group() {
        let peer = room.members[1].user;
        let low = owner.min(peer);
        let high = owner.max(peer);
        sqlx::query("INSERT INTO room_pairs (room_id,user_low,user_high) VALUES ($1,$2,$3)")
            .bind(room.id)
            .bind(low)
            .bind(high)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO friendships (user_low,user_high) VALUES ($1,$2)")
            .bind(low)
            .bind(high)
            .execute(pool)
            .await
            .unwrap();
    }
    for (seat, actor) in room.members.iter().enumerate() {
        let role = if seat == 0 && room.profile.is_group() {
            "owner"
        } else {
            "member"
        };
        add_room_member(pool, room.id, actor.user, 1, role).await;
    }
}

async fn create_load_call(http: &Client, authority: &str, room: &LoadRoom) -> Option<SnowflakeId> {
    let mut command = json!({
        "command_id": random_correlation_id(),
        "media_kind": room.profile.media_kind(),
    });
    if room.profile.is_group() {
        command["invite_user_ids"] = json!(room.members[1..]
            .iter()
            .map(|actor| actor.user)
            .collect::<Vec<_>>());
    }
    let response = http
        .post(format!("{authority}/v1/rooms/{}/calls", room.id))
        .bearer_auth(&room.members[0].access)
        .json(&command)
        .send()
        .await
        .ok()?;
    if response.status() != StatusCode::CREATED {
        return None;
    }
    response.json::<Value>().await.ok()?["call_id"]
        .as_str()?
        .parse()
        .ok()
}

async fn accept_load_call(
    http: &Client,
    authority: &str,
    room: &LoadRoom,
    call: SnowflakeId,
) -> bool {
    let accepted: Vec<bool> = stream::iter(&room.members[1..])
        .map(|actor| async move {
            let response = http
                .post(format!("{authority}/v1/calls/{call}/accept"))
                .bearer_auth(&actor.access)
                .json(&json!({"command_id":random_correlation_id()}))
                .send()
                .await;
            response.is_ok_and(|reply| reply.status() == StatusCode::OK)
        })
        .buffer_unordered(4)
        .collect()
        .await;
    accepted.into_iter().all(|item| item)
}

async fn start_call(http: &Client, authority: &str, room: &LoadRoom) -> SnowflakeId {
    let call = create_load_call(http, authority, room)
        .await
        .expect("load create failed");
    assert!(
        accept_load_call(http, authority, room, call).await,
        "load accept failed for call {call}"
    );
    call
}

async fn seed_active_call(
    pool: &PgPool,
    ids: &IdGenerator,
    room: &LoadRoom,
    node: &str,
) -> SnowflakeId {
    let call = ids.next().unwrap();
    sqlx::query("INSERT INTO rtc_calls (id,room_id,initiator_user_id,media_kind,state,media_node_id,room_generation,connected_at) \
                 VALUES ($1,$2,$3,$4,'active',$5,1,clock_timestamp())")
        .bind(call).bind(room.id).bind(room.members[0].user).bind(room.profile.media_kind())
        .bind(node).execute(pool).await.unwrap();
    for actor in &room.members {
        attach_media_seat(pool, call, ids.next().unwrap(), actor).await;
    }
    call
}

async fn refresh_load_accounts(http: &Client, identity: &str, rooms: &mut [LoadRoom]) {
    assert!(
        try_refresh_load_accounts(http, identity, rooms).await,
        "load access refresh failed"
    );
}

async fn try_refresh_load_accounts(http: &Client, identity: &str, rooms: &mut [LoadRoom]) -> bool {
    let url = format!("{identity}/v1/auth/refresh");
    let refreshed: Vec<bool> = stream::iter(rooms.iter_mut().flat_map(|room| &mut room.members))
        .map(|actor| {
            let url = &url;
            async move {
                let Ok(response) = http
                    .post(url)
                    .json(&json!({"refresh_token":actor.refresh}))
                    .send()
                    .await
                else {
                    return false;
                };
                if response.status() != StatusCode::OK {
                    return false;
                }
                let Ok(body) = response.json::<Value>().await else {
                    return false;
                };
                let (Some(access), Some(refresh)) = (
                    body["access_token"].as_str(),
                    body["refresh_token"].as_str(),
                ) else {
                    return false;
                };
                actor.access = access.to_owned();
                actor.refresh = refresh.to_owned();
                true
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;
    refreshed.into_iter().all(|item| item)
}

fn reclamation_metric(metrics: &str, name: &str) -> Option<u64> {
    let mut seen = false;
    let total = metrics
        .lines()
        .filter(|line| {
            line.strip_prefix(name)
                .is_some_and(|tail| tail.starts_with('{') || tail.starts_with(' '))
        })
        .try_fold(0_u64, |total, line| {
            let (_, value) = line.rsplit_once(' ')?;
            seen = true;
            total.checked_add(value.parse::<u64>().ok()?)
        })?;
    seen.then_some(total)
}

#[test]
fn rtc_reclamation_gauges_must_be_present() {
    let metrics = "livekit_room_total{node=\"fixture\"} 0\nlivekit_participant_total_created 123";
    assert_eq!(reclamation_metric(metrics, "livekit_room_total"), Some(0));
    assert_eq!(
        reclamation_metric(metrics, "livekit_participant_total"),
        None
    );
    assert_eq!(
        reclamation_metric("livekit_participant_total 2", "livekit_participant_total"),
        Some(2)
    );
    assert_eq!(
        reclamation_metric(
            "livekit_participant_total{node=\"fixture\"} NaN",
            "livekit_participant_total"
        ),
        None
    );
}

async fn measure_reclamation(http: &Client, ports: [u16; 2]) -> bool {
    let started = Instant::now();
    println!(
        "rtc_capacity_reclamation_started utc={}",
        chrono::Utc::now().to_rfc3339()
    );
    let mut last_metrics = [None; 2];
    let result = tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            for (index, port) in ports.into_iter().enumerate() {
                let response = http
                    .get(format!("http://127.0.0.1:{port}/metrics"))
                    .send()
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                let metrics = response.text().await.unwrap();
                assert!(metrics.contains("livekit_"), "missing LiveKit metrics");
                last_metrics[index] = reclamation_metric(&metrics, "livekit_room_total")
                    .zip(reclamation_metric(&metrics, "livekit_participant_total"));
            }
            if last_metrics == [Some((0, 0)); 2] {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await;
    println!(
        "rtc_capacity_reclamation_last rooms_and_participants={last_metrics:?} utc={}",
        chrono::Utc::now().to_rfc3339()
    );
    if result.is_err() {
        println!("rtc_capacity_reclamation_timeout media_nodes=2");
        return false;
    }
    println!(
        "rtc_capacity_reclaimed media_nodes=2 rooms=0 participants=0 wait_ms={}",
        started.elapsed().as_millis()
    );
    true
}

async fn verify_join_receipts(
    pool: &PgPool,
    calls: &[SnowflakeId],
    expected_seats: i64,
    cycle: usize,
) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut last_counts = None;
    let result = tokio::time::timeout_at(deadline, async {
        loop {
            let connected: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM rtc_calls WHERE id=ANY($1) AND connected_at IS NOT NULL",
            )
            .bind(calls)
            .fetch_one(pool)
            .await?;
            let (joined, applied): (i64, i64) = sqlx::query_as(
                "SELECT count(DISTINCT (r.call_id,r.participant_id)), \
                 count(DISTINCT (r.call_id,r.participant_id)) FILTER (WHERE m.provider_sid=r.provider_sid) \
                 FROM rtc_media_event_receipts r \
                 JOIN rtc_calls c ON c.id=r.call_id AND c.media_node_id=r.node_id AND c.room_generation=r.room_generation \
                 LEFT JOIN rtc_call_members m ON m.call_id=r.call_id AND m.participant_id=r.participant_id AND m.seat_generation=r.seat_generation \
                 WHERE r.call_id=ANY($1) AND r.joined",
            )
            .bind(calls)
            .fetch_one(pool)
            .await?;
            last_counts = Some((connected, joined, applied));
            if connected == calls.len() as i64 && joined == expected_seats && applied == expected_seats {
                return Ok::<(), sqlx::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    if let Some((connected, joined, applied)) = last_counts {
        println!(
            "rtc_capacity_callbacks cycle={cycle} calls_connected={connected} seats_joined={joined} expected_seats={expected_seats} seats_applied={applied}"
        );
    }
    let reason = match result {
        Ok(Ok(())) => return true,
        Ok(Err(sqlx::Error::PoolTimedOut)) => "pool_timeout",
        Ok(Err(_)) => "query_failed",
        Err(_) => "deadline",
    };
    println!("rtc_capacity_callbacks_unavailable cycle={cycle} reason={reason}");
    false
}

#[tokio::test]
async fn closed_receipt_pool_returns_a_capacity_failure() {
    let pool = PgPool::connect_lazy("postgres://127.0.0.1/syncwave_rtc_aborted_fixture").unwrap();
    pool.close().await;
    assert!(!verify_join_receipts(&pool, &[], 1, 1).await);
}

pub(super) async fn verify(
    app: &Router,
    pool: &PgPool,
    ids: &IdGenerator,
    identity: &str,
    rooms: usize,
) {
    let churn = std::env::var("SYNCWAVE_RTC_MEDIA_CHURN_ROUNDS")
        .ok()
        .map(|value| value.parse::<usize>().unwrap());
    let mix = churn.and_then(|_| std::env::var("SYNCWAVE_RTC_MEDIA_LOAD_MIX").ok());
    let profiles = if let Some(mix) = mix {
        let counts: Vec<usize> = mix.split(',').map(|value| value.parse().unwrap()).collect();
        assert_eq!(counts.len(), 3);
        [Profile::DirectAudio, Profile::DirectVideo, Profile::Group]
            .into_iter()
            .zip(counts)
            .flat_map(|(profile, count)| std::iter::repeat_n(profile, count))
            .collect::<Vec<_>>()
    } else {
        vec![Profile::named(&required("SYNCWAVE_RTC_MEDIA_LOAD_PROFILE")); rooms]
    };
    let join_ramp_ms = std::env::var("SYNCWAVE_RTC_MEDIA_JOIN_RAMP_MS")
        .ok()
        .map_or(0, |value| value.parse::<u64>().unwrap());
    let batch_delay = std::env::var("SYNCWAVE_RTC_MEDIA_PREPARE_BATCH_DELAY_MS")
        .ok()
        .map_or(Duration::ZERO, |value| {
            Duration::from_millis(value.parse().unwrap())
        });
    let defer_publish = std::env::var("SYNCWAVE_RTC_MEDIA_DEFER_PUBLISH").as_deref() == Ok("true");
    let graceful_leave =
        std::env::var("SYNCWAVE_RTC_MEDIA_GRACEFUL_LEAVE").as_deref() == Ok("true");
    let room_source_clock =
        std::env::var("SYNCWAVE_RTC_MEDIA_ROOM_SOURCE_CLOCK").as_deref() == Ok("true");
    let fixed_opus_rtp = (std::env::var("SYNCWAVE_RTC_MEDIA_FIXED_OPUS_RTP").as_deref()
        == Ok("true"))
    .then_some(true);
    let stagger_voice_clocks =
        (std::env::var("SYNCWAVE_RTC_MEDIA_STAGGER_VOICE_CLOCKS").as_deref() == Ok("true"))
            .then_some(true);
    let source_clock_seats = std::env::var("SYNCWAVE_RTC_MEDIA_SOURCE_CLOCK_SEATS")
        .ok()
        .map_or(16, |value| value.parse::<usize>().unwrap());
    assert!((1..=16).contains(&source_clock_seats));
    let publish_spread_ms = std::env::var("SYNCWAVE_RTC_MEDIA_PUBLISH_SPREAD_MS")
        .ok()
        .map_or(0, |value| value.parse::<i64>().unwrap());
    assert!((0..=1800).contains(&publish_spread_ms));
    let room_publish_spread =
        std::env::var("SYNCWAVE_RTC_MEDIA_SPREAD_ROOM_PUBLISH").as_deref() == Ok("true");
    assert!(!room_publish_spread || (defer_publish && publish_spread_ms > 0));
    let seat_join_parallel = std::env::var("SYNCWAVE_RTC_MEDIA_SEAT_JOIN_PARALLEL")
        .ok()
        .map_or(1, |value| value.parse::<u16>().unwrap());
    assert!((1..=16).contains(&seat_join_parallel));
    let seat_publish_parallel = std::env::var("SYNCWAVE_RTC_MEDIA_SEAT_PUBLISH_PARALLEL")
        .ok()
        .map_or(1, |value| value.parse::<u16>().unwrap());
    assert!((1..=16).contains(&seat_publish_parallel));
    assert_eq!(profiles.len(), rooms);
    let seconds: u64 = required("SYNCWAVE_RTC_MEDIA_LOAD_SECONDS").parse().unwrap();
    let soak_sample_seconds = std::env::var("SYNCWAVE_RTC_MEDIA_SOAK_SAMPLE_SECONDS")
        .ok()
        .map_or(0, |value| {
            value.parse::<u64>().expect("valid soak sample interval")
        });
    assert!(
        soak_sample_seconds == 0
            || (churn.is_some() && seconds > 0 && seconds % soak_sample_seconds == 0)
    );
    let retirement = std::env::var("SYNCWAVE_RTC_SOAK_RETIRE_ROOM")
        .ok()
        .map(|raw| {
            let room: usize = raw.parse().expect("valid retirement room index");
            let windows: u64 = required("SYNCWAVE_RTC_SOAK_RETIRE_AFTER_WINDOWS")
                .parse()
                .expect("valid retirement window index");
            assert!(room < rooms && graceful_leave && soak_sample_seconds > 0);
            assert!(windows > 0 && windows < seconds / soak_sample_seconds);
            SoakRetirement {
                room,
                windows,
                period: soak_sample_seconds,
                seats: profiles[room].seats(),
            }
        });
    let workers: usize = required("SYNCWAVE_RTC_MEDIA_LOAD_WORKERS").parse().unwrap();
    assert!((1..=rooms).contains(&workers));
    let remote = RemoteLoad::from_environment(workers);
    let media_ip = remote.as_ref().map(|load| load.media_ip);
    let replacement_profile =
        (std::env::var("SYNCWAVE_RTC_SOAK_REPLACE_ROOM").as_deref() == Ok("true")).then(|| {
            assert!(
                remote.is_none(),
                "replacement diagnostic currently uses the approved local worker topology"
            );
            profiles[retirement
                .expect("replacement requires a retirable room")
                .room]
        });
    let affinity = MediaCpuAffinity::from_environment(workers);
    if let Some(affinity) = &affinity {
        assert!(
            remote.is_none() && replacement_profile.is_none(),
            "CPU isolation covers the fixed local worker processes"
        );
        affinity.apply_control();
    }
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let caller = required("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
    let actors = stream::iter(0..profiles.iter().map(Profile::seats).sum::<usize>())
        .map(|_| login_device(&http, identity, &caller))
        .buffered(8)
        .collect::<Vec<_>>()
        .await;
    let mut actors = actors.into_iter();
    let balanced_profiles =
        std::env::var("SYNCWAVE_RTC_MEDIA_BALANCE_NODE_PROFILES").as_deref() == Ok("true");
    assert!(
        !balanced_profiles || churn.is_some(),
        "profile balance requires real call placement"
    );
    let mut profile_counts = std::collections::BTreeMap::<&str, usize>::new();
    let mut load_rooms: Vec<_> = profiles
        .into_iter()
        .map(|profile| {
            let expected_node = balanced_profiles.then(|| {
                let count = profile_counts.entry(profile.name()).or_default();
                let node = ["p0-a", "p0-b"][*count % 2];
                *count += 1;
                node
            });
            LoadRoom {
                id: capacity_room_id(ids, expected_node),
                profile,
                members: actors.by_ref().take(profile.seats()).collect(),
                expected_node,
            }
        })
        .collect();
    for room in &load_rooms {
        seed_room(pool, room).await;
    }
    let mut spare = if let Some(profile) = replacement_profile {
        let members = stream::iter(0..profile.seats())
            .map(|_| login_device(&http, identity, &caller))
            .buffered(8)
            .collect()
            .await;
        let expected_node = load_rooms[retirement.unwrap().room].expected_node;
        let room = LoadRoom {
            id: capacity_room_id(ids, expected_node),
            profile,
            members,
            expected_node,
        };
        seed_room(pool, &room).await;
        Some(room)
    } else {
        None
    };

    let authority = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let authority_url = format!("http://{}", authority.local_addr().unwrap());
    let webhook_url = format!("{authority_url}{MEDIA_EVENTS_URI}");
    let profile_directory =
        std::env::var_os("SYNCWAVE_RTC_FIXTURE_PROFILE_DIRECTORY").map(std::path::PathBuf::from);
    let record_stages = profile_directory.is_some();
    let lease_timings = Arc::new(Mutex::new(LeaseSamples::default()));
    let recorder = Arc::clone(&lease_timings);
    let router = app
        .clone()
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            let recorder = Arc::clone(&recorder);
            async move {
                let record = request.uri().path() == "/internal/v1/rtc/lease-checks";
                if !record {
                    return next.run(request).await;
                }
                let started = Instant::now();
                let (response, stages) = if record_stages {
                    let started_ms = chrono::Utc::now().timestamp_millis();
                    let (response, timings) = rtc_lease_timings::observe(next.run(request)).await;
                    (response, Some((started_ms, timings)))
                } else {
                    (next.run(request).await, None)
                };
                let elapsed_us = started.elapsed().as_micros();
                let status = response.status().as_u16();
                let mut recorder = recorder.lock().unwrap();
                recorder.http.push((elapsed_us, status));
                if let Some((started_ms, timings)) = stages {
                    recorder.stages.push(LeaseStageSample {
                        started_ms,
                        elapsed_us: elapsed_us as u64,
                        status,
                        timings,
                    });
                }
                response
            }
        }));
    let authority_task = tokio::spawn(async move { axum::serve(authority, router).await.unwrap() });
    let binary = required("SYNCWAVE_RTC_P0_CANDIDATE");
    let reserved = [0, 1].map(|_| std::net::TcpListener::bind("127.0.0.1:0").unwrap());
    let ports = reserved
        .each_ref()
        .map(|listener| listener.local_addr().unwrap().port());
    drop(reserved);
    let profile_names =
        ["sfu-a", "sfu-b"].map(|node| profile_directory.as_ref().map(|dir| dir.join(node)));
    let node_go_procs = std::env::var("SYNCWAVE_RTC_MEDIA_NODE_GO_PROCS")
        .ok()
        .map(|value| value.parse().unwrap());
    let udp_sockets: u16 = required("SYNCWAVE_RTC_MEDIA_LOAD_UDP_SOCKETS")
        .parse()
        .unwrap();
    assert!((1..=32).contains(&udp_sockets));
    let ice_ports = std::env::var("SYNCWAVE_RTC_MEDIA_LOAD_ICE_PORTS")
        .ok()
        .map(|value| value.parse::<u16>().unwrap());
    if let Some(count) = ice_ports {
        assert!((32..=1024).contains(&count));
    }
    let reserve = || {
        let ip = media_ip.unwrap_or(Ipv4Addr::LOCALHOST);
        match ice_ports {
            Some(count) => reserve_ice_udp_range(ip, count),
            None => reserve_udp_range(ip, udp_sockets),
        }
    };
    let [(first_reservation, first_udp), (second_reservation, second_udp)] = [reserve(), reserve()];
    let ice_ranges = [first_udp, second_udp].map(|range| ice_ports.is_some().then_some(range));
    drop(first_reservation);
    let mut first = CandidateNode::start_configured(
        &binary,
        &authority_url,
        &required("SYNCWAVE_P0_NODE_A_TOKEN"),
        CandidateFixtureOptions {
            metrics_port: Some(ports[0]),
            profile: profile_names[0].as_deref().map(|name| (name, seconds)),
            udp_range: ice_ports.is_none().then_some(first_udp),
            ice_udp_range: ice_ranges[0],
            go_procs: node_go_procs,
            cpu_affinity: affinity.as_ref().map(|mask| ("sfu-a", mask.nodes[0])),
            media_ip,
            webhook: churn.map(|_| ("p0-a", webhook_url.as_str())),
            ..Default::default()
        },
    );
    drop(second_reservation);
    let mut second = CandidateNode::start_configured(
        &binary,
        &authority_url,
        &required("SYNCWAVE_P0_NODE_B_TOKEN"),
        CandidateFixtureOptions {
            metrics_port: Some(ports[1]),
            profile: profile_names[1].as_deref().map(|name| (name, seconds)),
            udp_range: ice_ports.is_none().then_some(second_udp),
            ice_udp_range: ice_ranges[1],
            go_procs: node_go_procs,
            cpu_affinity: affinity.as_ref().map(|mask| ("sfu-b", mask.nodes[1])),
            media_ip,
            webhook: churn.map(|_| ("p0-b", webhook_url.as_str())),
            ..Default::default()
        },
    );
    first.ready(&http).await;
    second.ready(&http).await;
    let udp_mode = if ice_ports.is_some() {
        "dedicated-ice"
    } else {
        "mux"
    };
    let port_count = ice_ports.unwrap_or(udp_sockets);
    println!(
        "rtc_capacity_udp_sockets mode={udp_mode} count_per_node={port_count} first={}-{} second={}-{}",
        first_udp.0, first_udp.1, second_udp.0, second_udp.1
    );

    let (stop_metrics, stop_signal) = oneshot::channel();
    let metric_task = tokio::spawn(record_node_metrics(
        http.clone(),
        ports,
        required("SYNCWAVE_RTC_MEDIA_LOAD_NODE_METRICS"),
        stop_signal,
    ));
    let process_ids = [first.process.id(), second.process.id()];
    let signal_ports = [first.port, second.port];
    let expected_seats: i64 = load_rooms
        .iter()
        .map(|room| room.members.len() as i64)
        .sum();
    let rounds = churn.unwrap_or(1);
    let mut succeeded = true;
    for cycle in 1..=rounds {
        if cycle > 1 {
            refresh_load_accounts(&http, identity, &mut load_rooms).await;
            println!("rtc_capacity_sessions_refreshed cycle={cycle} seats={expected_seats}");
        }
        println!(
            "rtc_capacity_cycle_start cycle={cycle} total={rounds} rooms={rooms} seats={expected_seats}"
        );
        let preparing = Instant::now();
        let base = &authority_url;
        let http = &http;
        let profiles = profile_directory.clone();
        let use_remote = remote.clone();
        let worker_masks = affinity.as_ref().map(|mask| mask.workers.clone());
        let (batch_tx, batch_rx) = mpsc::channel();
        let (soak_started, soak_progress) = if soak_sample_seconds > 0 {
            let (started, progress) = oneshot::channel();
            (Some(started), Some(progress))
        } else {
            (None, None)
        };
        let (worker_handoff, caller_handoff) = if spare.is_some() {
            let (worker, caller) = soak_handoff::handoff_channels();
            (Some(worker), Some(caller))
        } else {
            (None, None)
        };
        let media = tokio::task::spawn_blocking(move || {
            run_load_workers(
                batch_rx,
                workers,
                seconds,
                profiles.as_deref(),
                process_ids,
                signal_ports,
                use_remote,
                cycle,
                defer_publish,
                publish_spread_ms,
                room_publish_spread,
                soak_started,
                retirement,
                worker_handoff,
                worker_masks.as_deref(),
            )
        });
        let mut calls_by_room = Vec::with_capacity(rooms);
        let mut first_node_rooms = 0;
        let workers_per_batch = if batch_delay.is_zero() { workers } else { 1 };
        for first_worker in (0..workers).step_by(workers_per_batch) {
            if first_worker > 0 {
                tokio::time::sleep(batch_delay).await;
            }
            let end_worker = (first_worker + workers_per_batch).min(workers);
            let rooms_for_batch = load_rooms
                .iter()
                .enumerate()
                .filter(|(index, _)| (first_worker..end_worker).contains(&(*index % workers)));
            let batch_started = Instant::now();
            let prepared = stream::iter(rooms_for_batch)
                .map(|(index, room)| async move {
                    let (call, port) = if churn.is_some() {
                        let call = start_call(http, base, room).await;
                        let node: String =
                            sqlx::query_scalar("SELECT media_node_id FROM rtc_calls WHERE id=$1")
                                .bind(call)
                                .fetch_one(pool)
                                .await
                                .unwrap();
                        if let Some(expected) = room.expected_node {
                            assert_eq!(node, expected, "fixture {index} authority placement differs");
                            println!("rtc_capacity_profile_placement room={index} profile={} node={node}", room.profile.name());
                        }
                        let port = match node.as_str() {
                            "p0-a" => signal_ports[0],
                            "p0-b" => signal_ports[1],
                            _ => panic!("unexpected media node for call {call}"),
                        };
                        (call, port)
                    } else {
                        let node = if index % 2 == 0 { "p0-a" } else { "p0-b" };
                        (
                            seed_active_call(pool, ids, room, node).await,
                            signal_ports[index % 2],
                        )
                    };
                    let tokens = stream::iter(&room.members)
                        .map(|actor| async move {
                            if churn.is_none() {
                                let reply = issue_media(app, call, &actor.access).await;
                                assert_eq!(reply.0, StatusCode::OK);
                                return reply.2["token"].as_str().unwrap().to_owned();
                            }
                            let response = http
                                .post(format!("{base}/v1/calls/{call}/media-authorization"))
                                .bearer_auth(&actor.access)
                                .send()
                                .await
                                .unwrap();
                            assert_eq!(
                                response.status(),
                                StatusCode::OK,
                                "load grant failed for call {call}"
                            );
                            response.json::<Value>().await.unwrap()["token"]
                                .as_str()
                                .unwrap()
                                .to_owned()
                        })
                        .buffered(4)
                        .collect()
                        .await;
                    (
                        call,
                        RoomGrant {
                            room: index,
                            port,
                            media_ip: media_ip.unwrap_or(Ipv4Addr::LOCALHOST),
                            media_udp_range: ice_ranges[usize::from(port != signal_ports[0])],
                            profile: room.profile.name(),
                            // The fixed permutation interleaves the contiguous profile groups.
                            join_delay_ms: ((index * 127) % rooms) as u64 * join_ramp_ms
                                / rooms as u64,
                            publish_delay_ms: if room_publish_spread {
                                ((index * 127) % rooms) as u64 * publish_spread_ms as u64
                                    / rooms as u64
                            } else {
                                0
                            },
                            seat_join_parallel,
                            seat_publish_parallel,
                            worker_seat_limit: (128 / workers).min(32),
                            defer_publish,
                            graceful_leave,
                            room_source_clock,
                            fixed_opus_rtp,
                            stagger_voice_clocks,
                            source_clock_seats,
                            soak_sample_seconds,
                            soak_retirable: retirement.is_some_and(|target| target.room == index),
                            tokens,
                        },
                    )
                })
                .buffered(4)
                .collect::<Vec<_>>()
                .await;
            let mut grants_by_worker: Vec<Vec<RoomGrant>> =
                (first_worker..end_worker).map(|_| Vec::new()).collect();
            for (call, grant) in prepared {
                calls_by_room.push((grant.room, call));
                first_node_rooms += usize::from(grant.port == signal_ports[0]);
                let worker_in_batch = grant.room % workers - first_worker;
                grants_by_worker[worker_in_batch].push(grant);
            }
            for (index, batch) in (first_worker..end_worker).zip(grants_by_worker) {
                println!(
                    "rtc_capacity_worker_prepared cycle={cycle} worker={index} rooms={} setup_ms={} utc={}",
                    batch.len(),
                    batch_started.elapsed().as_millis(),
                    chrono::Utc::now().to_rfc3339()
                );
                if batch_tx.send(batch).is_err() {
                    println!("rtc_capacity_batch_dispatch_failed cycle={cycle} worker={index}");
                    succeeded = false;
                }
            }
        }
        drop(batch_tx);
        calls_by_room.sort_unstable_by_key(|(room, _)| *room);
        assert_eq!(calls_by_room.len(), rooms);
        let calls: Vec<_> = calls_by_room.into_iter().map(|(_, call)| call).collect();
        println!(
            "rtc_capacity_prepared cycle={cycle} calls={} node_a={} node_b={} setup_ms={}",
            calls.len(),
            first_node_rooms,
            calls.len() - first_node_rooms,
            preparing.elapsed().as_millis()
        );
        if let Some(progress) = soak_progress {
            // Join receipts are retained for 15 minutes. Check them when the shared window opens.
            if progress.await.unwrap_or(false) {
                succeeded &= verify_join_receipts(pool, &calls, expected_seats, cycle).await;
            } else {
                succeeded = false;
            }
        }
        let handoff_env = soak_handoff::HandoffEnvironment {
            pool,
            http,
            identity,
            authority: base,
            signal_ports,
            ice_ranges,
            seconds,
            cycle,
        };
        let mut early_ended = None;
        let mut replacement = None;
        if let Some(control) = caller_handoff {
            if succeeded {
                let target = retirement.unwrap();
                let replacement_grant = RoomGrant {
                    room: target.room,
                    port: 0, // The real call placement determines the signaling endpoint.
                    media_ip: media_ip.unwrap_or(Ipv4Addr::LOCALHOST),
                    media_udp_range: None, // Filled alongside authoritative signaling placement.
                    profile: load_rooms[target.room].profile.name(),
                    join_delay_ms: 0,
                    publish_delay_ms: 0,
                    seat_join_parallel,
                    seat_publish_parallel,
                    worker_seat_limit: 32,
                    defer_publish,
                    graceful_leave,
                    room_source_clock,
                    fixed_opus_rtp,
                    stagger_voice_clocks,
                    source_clock_seats,
                    soak_sample_seconds,
                    soak_retirable: false,
                    tokens: Vec::new(),
                };
                let result = soak_handoff::run_handoff(
                    control,
                    &handoff_env,
                    target,
                    calls[target.room],
                    &mut load_rooms[target.room],
                    spare.as_mut().unwrap(),
                    replacement_grant,
                )
                .await;
                succeeded &= result.old_ended;
                early_ended = result.old_ended.then_some(target.room);
                replacement = result.replacement;
            }
        }
        let mut media_ok = media.await.unwrap();
        if let Some(room) = replacement {
            media_ok &= room.finish(&handoff_env, spare.as_mut().unwrap()).await;
        }

        if churn.is_some() && soak_sample_seconds == 0 {
            succeeded &= verify_join_receipts(pool, &calls, expected_seats, cycle).await;
        }

        let LeaseSamples {
            http: mut timings,
            stages,
        } = std::mem::take(&mut *lease_timings.lock().unwrap());
        {
            timings.sort_unstable();
            let p99 = if timings.is_empty() {
                0
            } else {
                timings[(timings.len() * 99).div_ceil(100) - 1].0
            };
            let max = timings.last().map_or(0, |entry| entry.0);
            let rejected = timings.iter().filter(|(_, status)| *status != 200).count();
            println!(
                "rtc_capacity_lease_http requests={} non_200={rejected} p99_us={p99} max_us={max}",
                timings.len()
            );
            if churn.is_some() {
                let mut statuses = std::collections::BTreeMap::new();
                for (_, status) in timings {
                    *statuses.entry(status).or_insert(0) += 1;
                }
                println!("rtc_capacity_lease_statuses cycle={cycle} statuses={statuses:?}");
            }
        }
        if let Some(directory) = &profile_directory {
            let file = directory.join(format!("authority-lease-stages-{cycle}.jsonl"));
            if let Err(error) = write_lease_stage_samples(&file, stages) {
                println!(
                    "rtc_capacity_lease_stage_write_failed cycle={cycle} kind={:?}",
                    error.kind()
                );
                succeeded = false;
            }
        }
        if churn.is_some() && (!media_ok || !succeeded) {
            let diagnostic = tokio::time::timeout(Duration::from_secs(5), async {
                let states: Vec<(String, String, i64)> = sqlx::query_as(
                    "SELECT state, COALESCE(end_reason,'-'), count(*) FROM rtc_calls WHERE id=ANY($1) GROUP BY 1,2 ORDER BY 1,2",
                ).bind(&calls).fetch_all(pool).await?;
                let missing: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT m.state, count(*) FROM rtc_call_members m WHERE m.call_id=ANY($1) \
                     AND NOT EXISTS(SELECT 1 FROM rtc_media_event_receipts r WHERE r.call_id=m.call_id AND r.participant_id=m.participant_id AND r.joined) \
                     GROUP BY 1 ORDER BY 1",
                ).bind(&calls).fetch_all(pool).await?;
                Ok::<_, sqlx::Error>((states, missing))
            })
            .await;
            if let Ok(Ok((states, missing))) = diagnostic {
                println!(
                    "rtc_capacity_pre_cleanup cycle={cycle} calls={states:?} seats_without_join_receipt={missing:?}"
                );
            } else {
                println!("rtc_capacity_pre_cleanup_unavailable cycle={cycle}");
            }
        }
        if soak_sample_seconds > 0 {
            refresh_load_accounts(http, identity, &mut load_rooms).await;
            println!("rtc_soak_teardown_sessions_refreshed cycle={cycle} seats={expected_seats}");
        }
        let end_responses: Vec<_> = stream::iter(calls.iter().zip(&load_rooms).enumerate())
            .filter(|(index, _)| futures_util::future::ready(Some(*index) != early_ended))
            .map(|(_, (call, room))| async move {
                http.post(format!("{base}/v1/calls/{call}/end"))
                    .bearer_auth(&room.members[0].access)
                    .json(&json!({"command_id":random_correlation_id()}))
                    .send()
                    .await
                    .map(|response| response.status().as_u16())
            })
            .buffered(4)
            .collect()
            .await;
        let mut end_statuses = std::collections::BTreeMap::new();
        if early_ended.is_some() {
            end_statuses.insert(200, 1);
        }
        for status in end_responses {
            *end_statuses.entry(status.unwrap_or(0)).or_insert(0) += 1;
        }
        println!("rtc_capacity_end_commands cycle={cycle} statuses={end_statuses:?}");
        let cleanup = tokio::time::timeout(
            Duration::from_secs(5),
            sqlx::query_as::<_, (i64, i64)>(
                "SELECT (SELECT count(*) FROM rtc_calls WHERE id=ANY($1) AND state='ended'), \
                        (SELECT count(*) FROM rtc_user_slots WHERE call_id=ANY($1))",
            )
            .bind(&calls)
            .fetch_one(pool),
        )
        .await;
        let cleanup_valid = if let Ok(Ok((ended, slots))) = cleanup {
            println!("rtc_capacity_cleanup ended={ended} slots_remaining={slots}");
            ended == rooms as i64 && slots == 0
        } else {
            println!("rtc_capacity_cleanup_unavailable cycle={cycle}");
            false
        };
        println!("rtc_capacity_cycle_end cycle={cycle} media_ok={media_ok}");
        succeeded &= media_ok && cleanup_valid && end_statuses.get(&200) == Some(&rooms);
        if !succeeded {
            break;
        }
    }
    if churn.is_some() {
        succeeded &= measure_reclamation(&http, ports).await;
    }
    stop_metrics.send(()).unwrap();
    metric_task.await.unwrap();
    authority_task.abort();
    assert!(
        succeeded,
        "concurrent RTC capacity media or webhook observation failed"
    );
}
