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
    net::TcpListener,
    process::{Child, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use syncwave_platform::id::{random_correlation_id, SnowflakeId};

struct RoomServiceFixture {
    command: String,
    bind: std::net::SocketAddr,
    api_key: String,
    secret: String,
}

impl RoomServiceFixture {
    fn new(command: String) -> Self {
        Self {
            command,
            bind: TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap(),
            api_key: random_correlation_id(),
            secret: format!("{}{}", random_correlation_id(), random_correlation_id()),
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
    ) -> Self {
        let bind = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let mut command = isolated_media_command(binary);
        if std::env::var("SYNCWAVE_RTC_R1_PACING_TRACE").as_deref() == Ok("true") {
            command.env("SYNCWAVE_SFU_PACING_TRACE", "1");
        }
        if std::env::var("SYNCWAVE_RTC_R1_WSS_ADAPTIVE").as_deref() == Ok("true") {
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
) -> [String; 2] {
    let join_tokens = media_grants(app, call, actors).await;
    let observer_token = match observer {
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
                "SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE",
                std::env::var("SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE").unwrap_or_default(),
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
            .env("TEMP", required("TEMP"))
            .env(
                "SYNCWAVE_RTC_R1_WSS_OPUS",
                std::env::var("SYNCWAVE_RTC_R1_WSS_OPUS").unwrap_or_default(),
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
                "SYNCWAVE_RTC_R1_WSS_H264",
                std::env::var("SYNCWAVE_RTC_R1_WSS_H264").unwrap_or_default(),
            )
            .env(
                "SYNCWAVE_RTC_R1_RTX",
                std::env::var("SYNCWAVE_RTC_R1_RTX").unwrap_or_default(),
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
                if (line.starts_with("R1_V1_JOIN_") || line.starts_with("R1_V1_ADAPTIVE_CONNECTED"))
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
    let share_priority = std::env::var("SYNCWAVE_RTC_R1_WSS_SHARE_PRIORITY").as_deref() == Ok("true");
    let join_timeout = Duration::from_secs(if share_priority {
        115
    } else if observer.is_some() {
        90
    } else if expires_original || weak_turn || share_coexist {
        65
    } else {
        35
    });
    let mut joined = tokio::time::timeout(join_timeout, stage.recv())
        .await
        .expect("SDK joined before credential expiry")
        .expect("SDK join marker");
    if let Some(observer) = observer {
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
    let fault_tokens = media_grants(app, call, actors).await;
    if let Some(service) = room_service {
        service
            .probe(
                endpoints["rustA"].as_str().unwrap(),
                &fault_tokens[0],
                "connected",
            )
            .await;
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
    writeln!(
        probe.0.stdin.as_mut().unwrap(),
        "{}",
        json!({"revokedAt":revoked_at, "revokedToken":fault_tokens[0]})
    )
    .unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(12), stage.recv())
        .await
        .expect("SDK revocation and surviving lease observed")
        .expect("SDK revocation marker");
    assert!(ended.starts_with("R1_V1_JOIN_REVOKED"));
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
    reader.await.unwrap();
    fault_tokens
}

fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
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
        .map(RoomServiceFixture::new);
    let mut rust_a = RustNode::start(
        &rust_binary,
        &authority,
        &token_a,
        "p0-a",
        room_service.as_ref(),
    );
    let mut rust_b = RustNode::start(&rust_binary, &authority, &token_b, "p0-b", None);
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
    let observer = if std::env::var("SYNCWAVE_RTC_R1_WSS_ADAPTIVE").as_deref() == Ok("true") {
        let caller = required("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
        let observer = login_device(&app.http, identity, &caller).await;
        let room: SnowflakeId = sqlx::query_scalar("SELECT room_id FROM rtc_calls WHERE id=$1")
            .bind(call)
            .fetch_one(pool)
            .await
            .unwrap();
        add_room_member(pool, room, observer.user, 1, "member").await;
        let (invited, _) = call_api(
            &app,
            Method::POST,
            &format!("/v1/calls/{call}/invite"),
            actors[0],
            Some(
                json!({"command_id": random_correlation_id(), "invite_user_ids": [observer.user]}),
            ),
        )
        .await;
        assert_eq!(invited, StatusCode::OK);
        assert_eq!(
            call_command(&app, call, "accept", &observer).await.0,
            StatusCode::OK
        );
        Some(observer)
    } else {
        None
    };
    let fault_tokens = if let Ok(script) = std::env::var("SYNCWAVE_RTC_R1_WSS_PROBE") {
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
