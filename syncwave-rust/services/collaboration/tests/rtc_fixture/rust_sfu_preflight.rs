use super::{
    add_room_member, call_api, call_command, call_state, callback_key, callback_secret,
    cuttable_authority, identity_restart_fixture::media_grants, isolated_media_command,
    login_device, required, start_call_server, CallApi, CandidateFixtureOptions, CandidateNode,
    EndpointSession,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener},
    process::{Child, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};

struct RoomServiceFixture {
    command: String,
    bind: std::net::SocketAddr,
    api_key: String,
    secret: String,
    go_public: String,
}

impl RoomServiceFixture {
    fn new(command: String, go_port: u16) -> Self {
        Self {
            command,
            bind: TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap(),
            api_key: random_correlation_id(),
            secret: format!("{}{}", random_correlation_id(), random_correlation_id()),
            go_public: format!("http://127.0.0.1:{go_port}"),
        }
    }

    async fn probe(&self, endpoint: &str, media_token: &str, phase: &str) {
        let payload = media_token.split('.').nth(1).unwrap();
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
        let mut command = isolated_media_command(&self.command);
        command
            .args([
                "-test.run=^TestRustRoomServiceReads$",
                "-test.v",
                "-test.timeout=15s",
            ])
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE",
                format!("http://{}", self.bind),
            )
            .env("SYNCWAVE_RTC_TEST_ROOM_SERVICE_PUBLIC", endpoint)
            .env("SYNCWAVE_RTC_TEST_ROOM_SERVICE_GO_PUBLIC", &self.go_public)
            .env("SYNCWAVE_RTC_TEST_ROOM_SERVICE_KEY", &self.api_key)
            .env("SYNCWAVE_RTC_TEST_ROOM_SERVICE_SECRET", &self.secret)
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE_NAME",
                claims["video"]["room"].as_str().unwrap(),
            )
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE_IDENTITY",
                claims["sub"].as_str().unwrap(),
            )
            .env("SYNCWAVE_RTC_TEST_ROOM_SERVICE_MEDIA_GRANT", media_token)
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE_MEDIA_SOURCES",
                claims["video"]["canPublishSources"].to_string(),
            )
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE_MUTE",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_MUTE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE_SUBSCRIPTIONS",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_SUBSCRIPTIONS").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE_METADATA",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_METADATA").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE_REMOVE",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_REMOVE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_TEST_ROOM_SERVICE_PARTICIPANT_UPDATE",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_PARTICIPANT_UPDATE")
                    .unwrap_or_default(),
            )
            .env("SYNCWAVE_RTC_TEST_ROOM_SERVICE_PHASE", phase);
        let output = tokio::task::spawn_blocking(move || command.output())
            .await
            .unwrap()
            .unwrap();
        assert!(
            output.status.success(),
            "RoomService probe: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        println!("{}", String::from_utf8_lossy(&output.stdout).trim());
    }
}

struct RustNode {
    process: Child,
    url: String,
}

impl RustNode {
    fn start(
        binary: &str,
        authority: &str,
        token: &str,
        node: &str,
        service: Option<&RoomServiceFixture>,
        bind: Option<SocketAddr>,
    ) -> Self {
        let bind = bind.unwrap_or_else(|| {
            TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
        });
        let mut command = isolated_media_command(binary);
        if let Ok(port) = std::env::var("SYNCWAVE_RTC_R1_ISSUED_TURN_PORT") {
            command
                .env(
                    "SYNCWAVE_SFU_TURN_URLS",
                    format!("turns:turn.syncwave.test:{port}?transport=tcp"),
                )
                .env(
                    "SYNCWAVE_SFU_TURN_SHARED_SECRET",
                    required("SYNCWAVE_RTC_R1_ISSUED_TURN_SECRET"),
                );
        }
        if std::env::var("SYNCWAVE_RTC_R1_PACING_TRACE").as_deref() == Ok("true") {
            command.env("SYNCWAVE_SFU_PACING_TRACE", "1");
        }
        if std::env::var("SYNCWAVE_RTC_R1_PION_HIGH_PUBLISHER").is_ok_and(|path| !path.is_empty()) {
            command.env("SYNCWAVE_SFU_TRACE_EGRESS", "1");
        }
        let capacity = std::env::var("SYNCWAVE_RTC_R1_NODE_CAPACITY").as_deref() == Ok("true");
        if capacity {
            command.env("SYNCWAVE_SFU_MAX_SESSIONS", "2");
        }
        let verified_removal = service.is_some()
            && std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_REMOVE")
                .is_ok_and(|mode| !mode.is_empty());
        if capacity
            || verified_removal
            || std::env::var("SYNCWAVE_RTC_R1_WSS_ADAPTIVE").as_deref() == Ok("true")
        {
            command
                .env("SYNCWAVE_SFU_WEBHOOK_API_KEY", callback_key(node))
                .env("SYNCWAVE_SFU_WEBHOOK_API_SECRET", callback_secret(node));
        }
        if let Some(service) = service {
            command
                .env("SYNCWAVE_SFU_ROOM_SERVICE_BIND", service.bind.to_string())
                .env("SYNCWAVE_SFU_ROOM_SERVICE_API_KEY", &service.api_key)
                .env("SYNCWAVE_SFU_ROOM_SERVICE_API_SECRET", &service.secret);
        }
        let process = command
            .env("SYNCWAVE_SFU_BIND", bind.to_string())
            .env("SYNCWAVE_RTC_AUTHORITY_URL", authority)
            .env("SYNCWAVE_RTC_AUTHORITY_TOKEN", token)
            .env(
                "SYNCWAVE_RTC_LIVEKIT_API_KEY",
                required("SYNCWAVE_RTC_LIVEKIT_API_KEY"),
            )
            .env(
                "SYNCWAVE_RTC_LIVEKIT_API_SECRET",
                required("SYNCWAVE_RTC_LIVEKIT_API_SECRET"),
            )
            .spawn()
            .expect("Rust SFU candidate started");
        Self {
            process,
            url: format!("http://{bind}"),
        }
    }

    async fn ready(&mut self, client: &Client) {
        tokio::time::timeout(Duration::from_secs(6), async {
            loop {
                assert!(
                    self.process.try_wait().unwrap().is_none(),
                    "Rust SFU exited before bind"
                );
                if client
                    .get(format!("{}/rtc/validate", self.url))
                    .send()
                    .await
                    .is_ok_and(|response| response.status() == StatusCode::UNAUTHORIZED)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("Rust SFU did not serve preflight");
    }
}

impl Drop for RustNode {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct RestartableMedia<'a> {
    go: &'a mut CandidateNode,
    rust: &'a mut RustNode,
    authority: &'a str,
    token: &'a str,
    go_binary: &'a str,
    rust_binary: &'a str,
}

impl RestartableMedia<'_> {
    async fn restart(&mut self, engine: &str, client: &Client) {
        let (old_pid, new_pid) = match engine {
            "go" => {
                let port = self.go.port;
                let old = self.go.process.id();
                self.go
                    .process
                    .kill()
                    .expect("terminate the protected fixture process");
                self.go
                    .process
                    .wait()
                    .expect("reap the protected fixture process");
                *self.go = CandidateNode::start_configured(
                    self.go_binary,
                    self.authority,
                    self.token,
                    CandidateFixtureOptions {
                        signal_port: Some(port),
                        ..Default::default()
                    },
                );
                self.go.ready(client).await;
                assert_eq!(self.go.port, port);
                (old, self.go.process.id())
            }
            "rust" => {
                let url = self.rust.url.clone();
                let bind = url.strip_prefix("http://").unwrap().parse().unwrap();
                let old = self.rust.process.id();
                self.rust
                    .process
                    .kill()
                    .expect("terminate the Rust fixture process");
                self.rust
                    .process
                    .wait()
                    .expect("reap the Rust fixture process");
                *self.rust = RustNode::start(
                    self.rust_binary,
                    self.authority,
                    self.token,
                    "p0-a",
                    None,
                    Some(bind),
                );
                self.rust.ready(client).await;
                assert_eq!(self.rust.url, url);
                (old, self.rust.process.id())
            }
            _ => unreachable!("the fixture owns only the two selected media processes"),
        };
        assert_ne!(old_pid, new_pid);
        println!("R1_V1_MEDIA_NODE_RESTARTED engine={engine} old_pid={old_pid} new_pid={new_pid} same_address=true");
    }
}

struct JoinProbe(Child);

impl Drop for JoinProbe {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn assert_phase(phase: &str, endpoints: &Value, tokens: &[String; 2]) {
    let mut command = isolated_media_command(required("SYNCWAVE_RTC_R1_NODE"));
    command
        .arg(required("SYNCWAVE_RTC_R1_PREFLIGHT_PROBE"))
        .env("SYNCWAVE_RTC_PREFLIGHT_ENDPOINTS", endpoints.to_string())
        .env("SYNCWAVE_RTC_PREFLIGHT_PHASE", phase)
        .env("SYNCWAVE_RTC_PREFLIGHT_FIRST", &tokens[0])
        .env("SYNCWAVE_RTC_PREFLIGHT_SECOND", &tokens[1])
        .env(
            "SYNCWAVE_RTC_PREFLIGHT_SIGNING_SECRET",
            required("SYNCWAVE_RTC_LIVEKIT_API_SECRET"),
        );
    if let Ok(chromium) = std::env::var("SYNCWAVE_RTC_R1_CHROMIUM") {
        command.env("SYNCWAVE_RTC_R1_CHROMIUM", chromium);
        #[cfg(windows)]
        command.env("TEMP", required("TEMP"));
    }
    let result = tokio::task::spawn_blocking(move || command.output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        result.status.success(),
        "preflight comparison {phase}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    println!("{}", String::from_utf8_lossy(&result.stdout).trim());
}

async fn wait_for_removal_media_state(
    app: &CallApi,
    call: SnowflakeId,
    actor: &EndpointSession,
    media_state: &str,
) -> Value {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let snapshot = call_state(app, call, actor).await;
            if snapshot["my_seat"]["media_state"] == media_state {
                assert_eq!(snapshot["state"], "active");
                return snapshot;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("signed media callback reached Collaboration")
}

async fn assert_v1_join(
    script: String,
    endpoints: &Value,
    app: &CallApi,
    call: SnowflakeId,
    actors: [&EndpointSession; 2],
    identity: &str,
    upstream: tokio::task::JoinHandle<()>,
    room_service: Option<&RoomServiceFixture>,
    observer: Option<&EndpointSession>,
    mut restart: Option<&mut RestartableMedia<'_>>,
) -> [String; 2] {
    let capacity = std::env::var("SYNCWAVE_RTC_R1_NODE_CAPACITY").as_deref() == Ok("true");
    let share_priority =
        std::env::var("SYNCWAVE_RTC_R1_WSS_SHARE_PRIORITY").as_deref() == Ok("true");
    let share_observer = share_priority && observer.is_some();
    let isolate_share_publisher =
        std::env::var("SYNCWAVE_RTC_R1_ISOLATE_SHARE_PUBLISHER").as_deref() == Ok("true");
    assert!(!isolate_share_publisher || share_observer);
    let join_tokens = media_grants(app, call, actors).await;
    let observer_token = match observer.filter(|_| !capacity && !share_observer) {
        Some(observer) => {
            let [token] = media_grants(app, call, [observer]).await;
            token
        }
        None => String::new(),
    };
    let node = required("SYNCWAVE_RTC_R1_NODE");
    let certificate = required("SYNCWAVE_RTC_R1_WSS_CERT_DIR");
    let mut command = if let Ok(turn) = std::env::var("SYNCWAVE_RTC_R1_TURN_PROBE") {
        let mut command = isolated_media_command(turn);
        let files = std::path::Path::new(&certificate);
        command
            .arg(node)
            .env(
                "SYNCWAVE_R0_TURN_TRANSPORT",
                required("SYNCWAVE_RTC_R1_TURN_TRANSPORT"),
            )
            .env("SYNCWAVE_R0_TURN_TLS_HOST", "turn.syncwave.test")
            .env("SYNCWAVE_R0_TURN_TLS_CERT", files.join("turn.pem"))
            .env("SYNCWAVE_R0_TURN_TLS_KEY", files.join("turn-key.pem"));
        if let Ok(port) = std::env::var("SYNCWAVE_RTC_R1_ISSUED_TURN_PORT") {
            command.env("SYNCWAVE_R0_TURN_BIND_PORT", port).env(
                "SYNCWAVE_R0_TURN_REST_SECRET",
                required("SYNCWAVE_RTC_R1_ISSUED_TURN_SECRET"),
            );
        }
        if let Ok(seed) = std::env::var("SYNCWAVE_RTC_R1_WEAK_TURN_SEED") {
            command.env("SYNCWAVE_RTC_R1_WEAK_TURN_SEED", seed);
        }
        if let Ok(twcc) = std::env::var("SYNCWAVE_RTC_R1_TWCC") {
            command.env("SYNCWAVE_RTC_R1_TWCC", twcc);
        }
        if let Ok(reports) = std::env::var("SYNCWAVE_RTC_R1_RTCP_REPORTS") {
            command.env("SYNCWAVE_RTC_R1_RTCP_REPORTS", reports);
        }
        command
    } else {
        isolated_media_command(node)
    };
    let mut probe = JoinProbe(
        command
            .arg(script)
            .env("SYNCWAVE_RTC_PREFLIGHT_ENDPOINTS", endpoints.to_string())
            .env("SYNCWAVE_RTC_PREFLIGHT_FIRST", &join_tokens[0])
            .env("SYNCWAVE_RTC_PREFLIGHT_SECOND", &join_tokens[1])
            .env("SYNCWAVE_RTC_PREFLIGHT_OBSERVER", observer_token)
            .env(
                "SYNCWAVE_RTC_PREFLIGHT_SHARE_OBSERVER",
                if share_observer { "true" } else { "false" },
            )
            .env(
                "SYNCWAVE_RTC_R1_NODE_CAPACITY",
                std::env::var("SYNCWAVE_RTC_R1_NODE_CAPACITY").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE",
                std::env::var("SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_GO_PARTITION_FIRST",
                std::env::var("SYNCWAVE_RTC_R1_GO_PARTITION_FIRST").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_GO_SEND_SIDE_BWE",
                std::env::var("SYNCWAVE_RTC_R1_GO_SEND_SIDE_BWE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_CHROMIUM",
                required("SYNCWAVE_RTC_R1_CHROMIUM"),
            )
            .env("SYNCWAVE_RTC_R1_WSS_CERT_DIR", certificate)
            .env(
                "SYNCWAVE_RTC_R1_ROOM_SERVICE_MUTE",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_MUTE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_ROOM_SERVICE_SUBSCRIPTIONS",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_SUBSCRIPTIONS").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_ROOM_SERVICE_METADATA",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_METADATA").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_ROOM_SERVICE_REMOVE",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_REMOVE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_ROOM_SERVICE_PARTICIPANT_UPDATE",
                std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_PARTICIPANT_UPDATE")
                    .unwrap_or_default(),
            )
            .env("TEMP", required("TEMP"))
            .env(
                "SYNCWAVE_RTC_R1_WSS_OPUS",
                std::env::var("SYNCWAVE_RTC_R1_WSS_OPUS").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_DATA_POLICY",
                std::env::var("SYNCWAVE_RTC_R1_DATA_POLICY").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_WSS_VP8",
                std::env::var("SYNCWAVE_RTC_R1_WSS_VP8").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_WSS_SIMULCAST",
                std::env::var("SYNCWAVE_RTC_R1_WSS_SIMULCAST").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_WSS_SHARE",
                std::env::var("SYNCWAVE_RTC_R1_WSS_SHARE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_WSS_SHARE_COEXIST",
                std::env::var("SYNCWAVE_RTC_R1_WSS_SHARE_COEXIST").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_WSS_SHARE_PRIORITY",
                std::env::var("SYNCWAVE_RTC_R1_WSS_SHARE_PRIORITY").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_ISOLATE_SHARE_PUBLISHER",
                if isolate_share_publisher {
                    "true"
                } else {
                    "false"
                },
            )
            .env(
                "SYNCWAVE_RTC_R1_SHARE_ENCODER_PROBE_KBPS",
                std::env::var("SYNCWAVE_RTC_R1_SHARE_ENCODER_PROBE_KBPS").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_CAMERA_LOW_PROBE_KBPS",
                std::env::var("SYNCWAVE_RTC_R1_CAMERA_LOW_PROBE_KBPS").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_CAMERA_LOW_6FPS",
                std::env::var("SYNCWAVE_RTC_R1_CAMERA_LOW_6FPS").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_SHARE_MOTION_PROBE",
                std::env::var("SYNCWAVE_RTC_R1_SHARE_MOTION_PROBE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_SHARE_SPEECH_PROBE",
                std::env::var("SYNCWAVE_RTC_R1_SHARE_SPEECH_PROBE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_SHARE_OPUS_40MS",
                std::env::var("SYNCWAVE_RTC_R1_SHARE_OPUS_40MS").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_SHARE_SCALABILITY_PROBE",
                std::env::var("SYNCWAVE_RTC_R1_SHARE_SCALABILITY_PROBE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_WSS_H264",
                std::env::var("SYNCWAVE_RTC_R1_WSS_H264").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_H264_SPS",
                std::env::var("SYNCWAVE_RTC_R1_H264_SPS").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_H264_ASYMMETRIC_HIGH",
                std::env::var("SYNCWAVE_RTC_R1_H264_ASYMMETRIC_HIGH").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_H264_MAIN_SOURCE",
                std::env::var("SYNCWAVE_RTC_R1_H264_MAIN_SOURCE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_PION_HIGH_PUBLISHER",
                std::env::var("SYNCWAVE_RTC_R1_PION_HIGH_PUBLISHER").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_PION_HIGH_PROFILE",
                std::env::var("SYNCWAVE_RTC_R1_PION_HIGH_PROFILE").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_RTX",
                std::env::var("SYNCWAVE_RTC_R1_RTX").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_RTX_RETRY",
                std::env::var("SYNCWAVE_RTC_R1_RTX_RETRY").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_H264_FORMAT",
                std::env::var("SYNCWAVE_RTC_R1_H264_FORMAT").unwrap_or_else(|_| "42e01f/1".into()),
            )
            .env(
                "SYNCWAVE_RTC_R1_WSS_RESUME",
                std::env::var("SYNCWAVE_RTC_R1_WSS_RESUME").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_ICE_RESTART",
                std::env::var("SYNCWAVE_RTC_R1_ICE_RESTART").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_FULL_RECONNECT",
                if restart.is_some() { "true" } else { "false" },
            )
            .env(
                "SYNCWAVE_RTC_R1_WSS_REFRESH",
                std::env::var("SYNCWAVE_RTC_R1_WSS_REFRESH").unwrap_or_default(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("official SDK WSS probe started"),
    );
    let pipe = probe.0.stdout.take().unwrap();
    let (sender, mut stage) = tokio::sync::mpsc::channel(8);
    let reader = tokio::task::spawn_blocking(move || {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            if line.starts_with("R1_V1_") {
                println!("{line}");
                if (line.starts_with("R1_V1_JOIN_")
                    || line.starts_with("R1_V1_ADAPTIVE_CONNECTED")
                    || line.starts_with("R1_V1_SHARE_BROWSER_PROCESSES ")
                    || line.starts_with("R1_V1_CAPACITY_READY")
                    || line.starts_with("R1_V1_ROOM_SERVICE_MUTE")
                    || line.starts_with("R1_V1_ROOM_SERVICE_SUBSCRIPTIONS")
                    || line.starts_with("R1_V1_ROOM_SERVICE_METADATA")
                    || line.starts_with("R1_V1_ROOM_SERVICE_REMOVE")
                    || line.starts_with("R1_V1_ROOM_SERVICE_PARTICIPANT_UPDATE_RESTRICTED ")
                    || line.starts_with("R1_V1_ROOM_SERVICE_PARTICIPANT_UPDATE_RESTORED "))
                    && sender.blocking_send(line).is_err()
                {
                    break;
                }
            }
        }
    });
    let expires_original = std::env::var("SYNCWAVE_RTC_R1_WSS_REFRESH").as_deref() == Ok("true");
    let weak_turn = std::env::var_os("SYNCWAVE_RTC_R1_WEAK_TURN_SEED").is_some();
    let share_coexist = std::env::var("SYNCWAVE_RTC_R1_WSS_SHARE_COEXIST").as_deref() == Ok("true");
    let join_timeout = Duration::from_secs(if share_priority {
        115
    } else if observer.is_some() {
        90
    } else if expires_original || weak_turn || share_coexist {
        65
    } else {
        35
    });
    if share_observer {
        let topology = tokio::time::timeout(join_timeout, stage.recv())
            .await
            .expect("SDK started the expected browser processes")
            .expect("SDK browser topology marker");
        let publisher = if isolate_share_publisher {
            "independent"
        } else {
            "shared-with-shaped"
        };
        assert_eq!(
            topology,
            format!("R1_V1_SHARE_BROWSER_PROCESSES publisher={publisher} observer=independent")
        );
    }
    let go_reference =
        std::env::var("SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE").as_deref() == Ok("true");
    let engines: &[&str] = if go_reference {
        &["go"]
    } else if capacity
        || share_observer
        || std::env::var_os("SYNCWAVE_RTC_R1_ISSUED_TURN_PORT").is_some()
    {
        &["rust"]
    } else {
        &["go", "rust"]
    };
    for &engine in engines {
        let request = tokio::time::timeout(join_timeout, stage.recv())
            .await
            .unwrap_or_else(|_| {
                panic!("SDK did not request {engine} grants within {join_timeout:?}")
            })
            .expect("SDK grant request marker");
        assert_eq!(request, format!("R1_V1_JOIN_GRANT_REQUEST engine={engine}"));
        let join_grants = media_grants(app, call, actors).await;
        let observer_grant =
            match observer.filter(|_| !capacity && (go_reference || engine == "rust")) {
                Some(observer) => {
                    if share_observer {
                        invite_fixture_observer(app, call, actors[0], observer).await;
                    }
                    let [grant] = media_grants(app, call, [observer]).await;
                    Some(grant)
                }
                None => None,
            };
        writeln!(
            probe.0.stdin.as_mut().unwrap(),
            "{}",
            json!({"joinGrants":join_grants, "observerGrant":observer_grant})
        )
        .unwrap();
        if let Some(nodes) = restart.as_deref_mut() {
            let request = tokio::time::timeout(join_timeout, stage.recv())
                .await
                .expect("active media before full reconnect")
                .expect("fixture restart request");
            assert_eq!(
                request,
                format!("R1_V1_JOIN_RESTART_REQUEST engine={engine}")
            );
            let original = call_state(app, call, actors[0]).await;
            nodes.restart(engine, &app.http).await;
            writeln!(
                probe.0.stdin.as_mut().unwrap(),
                "{}",
                json!({"mediaRestarted": engine})
            )
            .unwrap();
            let joined = tokio::time::timeout(Duration::from_secs(16), stage.recv())
                .await
                .expect("connected media after full reconnect")
                .expect("fixture rejoin marker");
            assert!(joined.starts_with(&format!("R1_V1_JOIN_RESTARTED engine={engine} ")));
            for actor in actors {
                let state = call_state(app, call, actor).await;
                assert_eq!(state["call_id"], original["call_id"]);
                assert_eq!(state["room_generation"], original["room_generation"]);
                assert_eq!(state["my_seat"]["state"], "joined");
            }
            println!("R1_V1_RESTART_AUTHORITY engine={engine} same_call=true generation_kept=true both_seats_joined=true");
        }
    }
    let mut joined = tokio::time::timeout(join_timeout, stage.recv())
        .await
        .unwrap_or_else(|_| {
            panic!("SDK did not complete the final media arm within {join_timeout:?}")
        })
        .expect("SDK join marker");
    if capacity {
        assert!(joined.starts_with("R1_V1_CAPACITY_READY"));
        let observer = observer.expect("capacity fixture group member");
        invite_fixture_observer(app, call, actors[0], observer).await;
        let [token] = media_grants(app, call, [observer]).await;
        writeln!(
            probe.0.stdin.as_mut().unwrap(),
            "{}",
            json!({"capacityToken": token})
        )
        .unwrap();
        joined = tokio::time::timeout(Duration::from_secs(15), stage.recv())
            .await
            .expect("capacity probe completed")
            .expect("capacity SDK join marker");
    }
    if let Some(observer) = observer.filter(|_| !capacity) {
        assert!(joined.starts_with("R1_V1_ADAPTIVE_CONNECTED"));
        let state = call_state(app, call, observer).await;
        assert_eq!(state["my_seat"]["state"], "joined");
        assert_eq!(state["my_seat"]["media_state"], "connected");
        println!("R1_V1_ADAPTIVE_AUTHORITY observer=connected");
        joined = tokio::time::timeout(Duration::from_secs(35), stage.recv())
            .await
            .expect("adaptive media scenario completed")
            .expect("adaptive SDK join marker");
    }
    assert!(joined.starts_with("R1_V1_JOIN_READY"));
    // Keep the HTTP fault probes within the real grant lifetime independently of media playback.
    let mut fault_tokens = media_grants(app, call, actors).await;
    if std::env::var("SYNCWAVE_RTC_R1_GO_PARTITION_FIRST").as_deref() == Ok("true") {
        assert_v1_isolated(&mut probe, &mut stage, upstream).await;
        reader.await.unwrap();
        return fault_tokens;
    }
    if let Some(service) = room_service {
        let rust_endpoint = endpoints["rustA"].as_str().unwrap();
        service
            .probe(rust_endpoint, &fault_tokens[0], "connected")
            .await;
        if std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_PARTICIPANT_UPDATE")
            .is_ok_and(|mode| !mode.is_empty())
        {
            for (phase, reply, marker) in [
                (
                    "participant-update-restrict",
                    "restricted",
                    "R1_V1_ROOM_SERVICE_PARTICIPANT_UPDATE_RESTRICTED",
                ),
                (
                    "participant-update-restore",
                    "restored",
                    "R1_V1_ROOM_SERVICE_PARTICIPANT_UPDATE_RESTORED",
                ),
            ] {
                let update_started = unix_millis();
                service.probe(rust_endpoint, &fault_tokens[0], phase).await;
                writeln!(
                    probe.0.stdin.as_mut().unwrap(),
                    "{}",
                    json!({"participantUpdate":reply, "updateStartedAt":update_started, "priorGrant":fault_tokens[0]})
                ).unwrap();
                let observed = tokio::time::timeout(Duration::from_secs(15), stage.recv())
                    .await
                    .expect("SDK participant update observed")
                    .expect("SDK participant update marker");
                assert!(observed.starts_with(marker), "{observed}");
            }
            fault_tokens = media_grants(app, call, actors).await;
        }
        if std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_REMOVE").is_ok_and(|mode| !mode.is_empty()) {
            let initial = wait_for_removal_media_state(app, call, actors[0], "connected").await;
            let removal_started = unix_millis();
            service
                .probe(rust_endpoint, &fault_tokens[0], "admin-remove")
                .await;
            writeln!(
                probe.0.stdin.as_mut().unwrap(),
                "{}",
                json!({"removedAt":removal_started, "removedToken":fault_tokens[0]})
            )
            .unwrap();
            let evicted = tokio::time::timeout(Duration::from_secs(12), stage.recv())
                .await
                .expect("SDK observes media removal")
                .expect("SDK media removal marker");
            assert!(evicted.starts_with("R1_V1_ROOM_SERVICE_REMOVE_EVICTED"));
            let detached = wait_for_removal_media_state(app, call, actors[0], "reconnecting").await;
            assert_eq!(detached["call_id"], initial["call_id"]);
            assert_eq!(detached["room_generation"], initial["room_generation"]);
            // Cross both the default whole-second cutoff and the explicit future cutoff.
            let reissue_at = (unix_millis() / 1000 + 3) * 1000;
            tokio::time::sleep(Duration::from_millis(
                (reissue_at - unix_millis()).max(0) as u64
            ))
            .await;
            let [grant] = media_grants(app, call, [actors[0]]).await;
            fault_tokens[0] = grant;
            writeln!(
                probe.0.stdin.as_mut().unwrap(),
                "{}",
                json!({"rejoinToken":fault_tokens[0]})
            )
            .unwrap();
            let joined = tokio::time::timeout(Duration::from_secs(15), stage.recv())
                .await
                .expect("fresh authority grant rejoined")
                .expect("SDK replacement media marker");
            assert!(joined.starts_with("R1_V1_ROOM_SERVICE_REMOVE_REJOINED"));
            let restored = wait_for_removal_media_state(app, call, actors[0], "connected").await;
            for field in ["call_id", "room_generation", "connected_at"] {
                assert_eq!(restored[field], initial[field]);
            }
            println!("R1_V1_ROOM_SERVICE_REMOVE_AUTHORITY signedCallbacks=true sameCall=true generationKept=true");
        }
        if std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_METADATA").is_ok_and(|mode| !mode.is_empty())
        {
            for (phase, reply, marker) in [
                (
                    "metadata-set",
                    "Syncwave RTC fixture metadata",
                    "R1_V1_ROOM_SERVICE_METADATA_DETACHED",
                ),
                ("metadata-clear", "", "R1_V1_ROOM_SERVICE_METADATA_RESUMED"),
            ] {
                service.probe(rust_endpoint, &fault_tokens[0], phase).await;
                writeln!(
                    probe.0.stdin.as_mut().unwrap(),
                    "{}",
                    json!({"metadata": reply})
                )
                .unwrap();
                let observed = tokio::time::timeout(Duration::from_secs(12), stage.recv())
                    .await
                    .expect("the SDK must observe the RoomService metadata change")
                    .expect("SDK metadata marker");
                assert!(observed.starts_with(marker), "{observed}");
            }
        }
        if std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_MUTE").is_ok_and(|mode| !mode.is_empty()) {
            writeln!(probe.0.stdin.as_mut().unwrap(), "{{\"muted\":true}}").unwrap();
            let resumed = tokio::time::timeout(Duration::from_secs(12), stage.recv())
                .await
                .expect("the SDK must observe admin mute and owner unmute")
                .expect("SDK mute marker");
            assert!(resumed.starts_with("R1_V1_ROOM_SERVICE_MUTE"));
            service
                .probe(rust_endpoint, &fault_tokens[0], "restored")
                .await;
        }
        if std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_SUBSCRIPTIONS")
            .is_ok_and(|mode| !mode.is_empty())
        {
            for (subscribe, phase, marker) in [
                (
                    false,
                    "subscriptions-off",
                    "R1_V1_ROOM_SERVICE_SUBSCRIPTIONS_OFF",
                ),
                (
                    true,
                    "subscriptions-on",
                    "R1_V1_ROOM_SERVICE_SUBSCRIPTIONS_ON",
                ),
            ] {
                service.probe(rust_endpoint, &fault_tokens[1], phase).await;
                writeln!(
                    probe.0.stdin.as_mut().unwrap(),
                    "{}",
                    json!({"subscriptions": subscribe})
                )
                .unwrap();
                let observed = tokio::time::timeout(Duration::from_secs(12), stage.recv())
                    .await
                    .expect("SDK must observe the actual subscription change")
                    .expect("SDK subscription marker");
                assert!(observed.starts_with(marker), "{observed}");
            }
        }
    }
    let revoked_at = unix_millis();
    let logout = app
        .http
        .post(format!("{identity}/v1/auth/logout"))
        .bearer_auth(&actors[0].access)
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::NO_CONTENT);
    let replacement = if capacity {
        let [token] = media_grants(app, call, [observer.expect("live third member")]).await;
        Some(token)
    } else {
        None
    };
    writeln!(
        probe.0.stdin.as_mut().unwrap(),
        "{}",
        json!({"revokedAt":revoked_at, "revokedToken":fault_tokens[0], "replacementToken": replacement})
    )
    .unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(12), stage.recv())
        .await
        .expect("SDK revocation and surviving lease observed")
        .expect("SDK revocation marker");
    assert!(ended.starts_with("R1_V1_JOIN_REVOKED"));
    if capacity {
        let state = call_state(app, call, observer.expect("replacement member")).await;
        assert_eq!(state["my_seat"]["state"], "joined");
        assert_eq!(state["my_seat"]["media_state"], "connected");
        println!("R1_V1_CAPACITY_AUTHORITY replacement=connected");
    }
    if let Some(service) = room_service {
        service
            .probe(
                endpoints["rustA"].as_str().unwrap(),
                &fault_tokens[0],
                "revoked",
            )
            .await;
    }
    assert_phase("revoked", endpoints, &fault_tokens).await;
    assert_v1_isolated(&mut probe, &mut stage, upstream).await;
    reader.await.unwrap();
    fault_tokens
}

async fn assert_v1_isolated(
    probe: &mut JoinProbe,
    stage: &mut tokio::sync::mpsc::Receiver<String>,
    upstream: tokio::task::JoinHandle<()>,
) {
    let isolated_at = unix_millis();
    upstream.abort();
    let _ = upstream.await;
    writeln!(
        probe.0.stdin.take().unwrap(),
        "{}",
        json!({"isolatedAt":isolated_at})
    )
    .unwrap();
    let isolated = tokio::time::timeout(Duration::from_secs(8), stage.recv())
        .await
        .expect("isolated WSS lease closed")
        .expect("SDK isolation marker");
    assert!(isolated.starts_with("R1_V1_JOIN_ISOLATED"));
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(status) = probe.0.try_wait().unwrap() {
                assert!(status.success(), "SDK WSS probe exited with {status}");
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("SDK WSS probe disposed");
}

fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

async fn invite_fixture_observer(
    app: &CallApi,
    call: SnowflakeId,
    host: &EndpointSession,
    observer: &EndpointSession,
) {
    let (invited, _) = call_api(
        app,
        Method::POST,
        &format!("/v1/calls/{call}/invite"),
        host,
        Some(json!({"command_id": random_correlation_id(), "invite_user_ids": [observer.user]})),
    )
    .await;
    assert_eq!(invited, StatusCode::OK);
    assert_eq!(
        call_command(app, call, "accept", observer).await.0,
        StatusCode::OK
    );
}

pub(super) async fn verify(
    pool: &PgPool,
    call: SnowflakeId,
    actors: [&EndpointSession; 2],
    go_binary: &str,
    identity: &str,
) {
    let app = start_call_server(145).await;
    if [
        "SYNCWAVE_RTC_R1_WSS_VP8",
        "SYNCWAVE_RTC_R1_WSS_SHARE",
        "SYNCWAVE_RTC_R1_WSS_H264",
    ]
    .into_iter()
    .any(|flag| std::env::var(flag).as_deref() == Ok("true"))
    {
        let updated = sqlx::query("UPDATE rtc_calls SET media_kind = 'video' WHERE id = $1")
            .bind(call)
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(updated.rows_affected(), 1);
    }
    let target = app.base.strip_prefix("http://").unwrap().parse().unwrap();
    let (proxy, upstream) = cuttable_authority(target).await;
    let authority = format!("http://{proxy}");
    let token_a = required("SYNCWAVE_P0_NODE_A_TOKEN");
    let token_b = required("SYNCWAVE_P0_NODE_B_TOKEN");
    let rust_binary = required("SYNCWAVE_RTC_R1_SFU_BINARY");
    let callback = format!("{authority}/internal/v1/rtc/media-events");
    let go_reference =
        std::env::var("SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE").as_deref() == Ok("true");
    let mut go_a = CandidateNode::start_configured(
        go_binary,
        &authority,
        &token_a,
        CandidateFixtureOptions {
            webhook: go_reference.then_some(("p0-a", callback.as_str())),
            send_side_bwe: go_reference
                && std::env::var("SYNCWAVE_RTC_R1_GO_SEND_SIDE_BWE").as_deref() == Ok("true"),
            ..Default::default()
        },
    );
    let mut go_b = CandidateNode::start(go_binary, &authority, &token_b);
    let room_service = std::env::var("SYNCWAVE_RTC_R1_ROOM_SERVICE_PROBE")
        .ok()
        .map(|command| RoomServiceFixture::new(command, go_a.port));
    let mut rust_a = RustNode::start(
        &rust_binary,
        &authority,
        &token_a,
        "p0-a",
        room_service.as_ref(),
        None,
    );
    let mut rust_b = RustNode::start(&rust_binary, &authority, &token_b, "p0-b", None, None);
    go_a.ready(&app.http).await;
    go_b.ready(&app.http).await;
    rust_a.ready(&app.http).await;
    rust_b.ready(&app.http).await;

    let tokens = media_grants(&app, call, actors).await;
    let endpoints = json!({
        "goA": format!("http://127.0.0.1:{}", go_a.port),
        "goB": format!("http://127.0.0.1:{}", go_b.port),
        "rustA": rust_a.url,
        "rustB": rust_b.url,
    });
    assert_phase("initial", &endpoints, &tokens).await;
    let observer = if [
        "SYNCWAVE_RTC_R1_WSS_ADAPTIVE",
        "SYNCWAVE_RTC_R1_NODE_CAPACITY",
    ]
    .into_iter()
    .any(|key| std::env::var(key).as_deref() == Ok("true"))
    {
        let caller = required("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
        let observer = login_device(&app.http, identity, &caller).await;
        let room: SnowflakeId = sqlx::query_scalar("SELECT room_id FROM rtc_calls WHERE id=$1")
            .bind(call)
            .fetch_one(pool)
            .await
            .unwrap();
        add_room_member(pool, room, observer.user, 1, "member").await;
        if std::env::var("SYNCWAVE_RTC_R1_WSS_ADAPTIVE").as_deref() == Ok("true")
            && std::env::var("SYNCWAVE_RTC_R1_WSS_SHARE_PRIORITY").as_deref() != Ok("true")
        {
            invite_fixture_observer(&app, call, actors[0], &observer).await;
        }
        Some(observer)
    } else {
        None
    };
    let fault_tokens = if let Ok(script) = std::env::var("SYNCWAVE_RTC_R1_WSS_PROBE") {
        let mut restart = (std::env::var("SYNCWAVE_RTC_R1_FULL_RECONNECT").as_deref()
            == Ok("true"))
        .then_some(RestartableMedia {
            go: &mut go_a,
            rust: &mut rust_a,
            authority: &authority,
            token: &token_a,
            go_binary,
            rust_binary: &rust_binary,
        });
        assert_v1_join(
            script,
            &endpoints,
            &app,
            call,
            actors,
            identity,
            upstream,
            room_service.as_ref(),
            observer.as_ref(),
            restart.as_mut(),
        )
        .await
    } else {
        let logout = app
            .http
            .post(format!("{identity}/v1/auth/logout"))
            .bearer_auth(&actors[0].access)
            .send()
            .await
            .unwrap();
        assert_eq!(logout.status(), StatusCode::NO_CONTENT);
        assert_phase("revoked", &endpoints, &tokens).await;
        upstream.abort();
        let _ = upstream.await;
        tokens
    };
    assert!(tokio::net::TcpStream::connect(proxy).await.is_err());
    assert_phase("outage", &endpoints, &fault_tokens).await;

    let binding: (String, i64) =
        sqlx::query_as("SELECT media_node_id, room_generation FROM rtc_calls WHERE id = $1")
            .bind(call)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(binding, ("p0-a".to_owned(), 1));
    println!("R1_PREFLIGHT read_only_node_binding=true");
}
