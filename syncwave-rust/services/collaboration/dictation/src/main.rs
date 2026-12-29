mod protocol;
mod qwen;

use axum::{
    extract::{
        ws::{Message, WebSocket},
        State, WebSocketUpgrade,
    },
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use protocol::{AudioBudget, Command, MAX_FRAME, SESSION_TIME, SUBPROTOCOL};
use redis::{aio::MultiplexedConnection, Client};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_platform::id::SnowflakeId;
use tokio::{
    sync::Semaphore,
    time::{interval_at, sleep, timeout, MissedTickBehavior},
};

const DEPENDENCY_TIMEOUT: Duration = Duration::from_millis(700);
const WRITE_TIMEOUT: Duration = Duration::from_millis(500);
const QWEN_START_TIMEOUT: Duration = Duration::from_secs(3);
const FINAL_TIMEOUT: Duration = Duration::from_secs(5);

struct App {
    http: reqwest::Client,
    identity: String,
    identity_token: String,
    redis: Client,
    prefix: String,
    channel: qwen::Channel,
    capacity: Arc<Semaphore>,
}

#[derive(Deserialize)]
struct IdentitySession {
    user_id: SnowflakeId,
    session_id: SnowflakeId,
}

#[derive(Deserialize)]
struct SessionStatus {
    active: bool,
}

#[derive(Default)]
struct StreamStats {
    ready: Option<Instant>,
    first_result: Option<Instant>,
    stop: Option<Instant>,
    pcm_bytes: usize,
}

const CLAIM: &str = r#"
if redis.call('EXISTS', KEYS[1]) ~= 0 then return 0 end
local count = redis.call('INCR', KEYS[2])
if count == 1 then redis.call('PEXPIRE', KEYS[2], 60000) end
if count > 6 then return 0 end
redis.call('SET', KEYS[1], ARGV[1], 'PX', 6000)
return 1
"#;
const RENEW: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
  return redis.call('PEXPIRE', KEYS[1], 6000)
end
return 0
"#;
const RELEASE: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
  return redis.call('DEL', KEYS[1])
end
return 0
"#;

struct Lease {
    redis: MultiplexedConnection,
    key: String,
    owner: String,
}

impl Lease {
    async fn claim(app: &App, user: SnowflakeId, owner: &str) -> Result<Self, &'static str> {
        let account = hex::encode(Sha256::digest(user.to_string()));
        let key = format!("{}:{{{account}}}:lease", app.prefix);
        let rate = format!("{}:{{{account}}}:rate", app.prefix);
        let mut redis = timeout(
            DEPENDENCY_TIMEOUT,
            app.redis.get_multiplexed_async_connection(),
        )
        .await
        .map_err(|_| "quota_unavailable")?
        .map_err(|_| "quota_unavailable")?;
        let mut command = redis::cmd("EVAL");
        command.arg(CLAIM).arg(2).arg(&key).arg(rate).arg(owner);
        if Self::eval(&mut redis, command).await? != 1 {
            return Err("rate_limited");
        }
        Ok(Self {
            redis,
            key,
            owner: owner.to_owned(),
        })
    }

    async fn eval(
        redis: &mut MultiplexedConnection,
        command: redis::Cmd,
    ) -> Result<u64, &'static str> {
        timeout(DEPENDENCY_TIMEOUT, command.query_async(redis))
            .await
            .map_err(|_| "quota_unavailable")?
            .map_err(|_| "quota_unavailable")
    }

    async fn maintain(&mut self, script: &str) -> Result<u64, &'static str> {
        let mut command = redis::cmd("EVAL");
        command.arg(script).arg(1).arg(&self.key).arg(&self.owner);
        Self::eval(&mut self.redis, command).await
    }
}

impl App {
    fn from_env() -> Result<(SocketAddr, Self), &'static str> {
        let address = env::var("SYNCWAVE_DICTATION_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:17011".into())
            .parse()
            .map_err(|_| "invalid_address")?;
        let identity =
            env::var("SYNCWAVE_DICTATION_IDENTITY_URL").map_err(|_| "missing_identity_url")?;
        let identity_url = url::Url::parse(&identity).map_err(|_| "invalid_identity_url")?;
        if !matches!(identity_url.scheme(), "http" | "https")
            || identity_url.host_str().is_none()
            || !identity_url.username().is_empty()
            || identity_url.password().is_some()
            || identity_url.query().is_some()
            || identity_url.fragment().is_some()
            || identity_url.path() != "/"
        {
            return Err("invalid_identity_url");
        }
        let identity_token = env::var("SYNCWAVE_IDENTITY_SERVICE_DICTATION_TOKEN")
            .map_err(|_| "missing_identity_token")?;
        if !(32..=256).contains(&identity_token.len())
            || !identity_token.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err("invalid_identity_token");
        }
        let redis = Client::open(
            env::var("SYNCWAVE_DICTATION_REDIS_URL").map_err(|_| "missing_redis_url")?,
        )
        .map_err(|_| "invalid_redis_url")?;
        let prefix = env::var("SYNCWAVE_DICTATION_REDIS_PREFIX")
            .unwrap_or_else(|_| "syncwave:dictation".into());
        if prefix.is_empty()
            || prefix.len() > 96
            || !prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b":_-".contains(&b))
        {
            return Err("invalid_redis_prefix");
        }
        let capacity = env::var("SYNCWAVE_DICTATION_CAPACITY")
            .unwrap_or_else(|_| "32".into())
            .parse::<usize>()
            .ok()
            .filter(|value| (1..=32).contains(value))
            .ok_or("invalid_capacity")?;
        let http = reqwest::Client::builder()
            .timeout(DEPENDENCY_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "http_client")?;
        Ok((
            address,
            Self {
                http,
                identity: identity.trim_end_matches('/').to_owned(),
                identity_token,
                redis,
                prefix,
                channel: qwen::Channel::from_env()?,
                capacity: Arc::new(Semaphore::new(capacity)),
            },
        ))
    }

    async fn identity<T: serde::de::DeserializeOwned>(
        &self,
        operation: &str,
        input: Value,
    ) -> Result<T, &'static str> {
        let response = self
            .http
            .post(format!(
                "{}/internal/v1/auth/sessions/{operation}",
                self.identity
            ))
            .bearer_auth(&self.identity_token)
            .json(&input)
            .send()
            .await
            .map_err(|_| "identity_unavailable")?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED && operation == "verify" {
            return Err("unauthorized");
        }
        response
            .error_for_status()
            .map_err(|_| "identity_unavailable")?
            .json()
            .await
            .map_err(|_| "identity_unavailable")
    }

    async fn active(&self, session: &IdentitySession) -> Result<(), &'static str> {
        let status: SessionStatus = self
            .identity("status", json!({"session_id":session.session_id}))
            .await?;
        if status.active {
            Ok(())
        } else {
            Err("unauthorized")
        }
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("bearer")
        && !token.is_empty()
        && token.len() <= 512
        && token.bytes().all(|byte| byte.is_ascii_graphic()))
    .then_some(token)
}

fn offers_protocol(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .any(|value| {
            value.to_str().is_ok_and(|protocols| {
                protocols
                    .split(',')
                    .any(|protocol| protocol.trim() == SUBPROTOCOL)
            })
        })
}

fn error(status: StatusCode, code: &'static str) -> Response {
    (status, Json(json!({"code":code}))).into_response()
}

async fn upgrade(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if headers.contains_key(header::ORIGIN) || !offers_protocol(&headers) {
        return error(StatusCode::BAD_REQUEST, "invalid_protocol");
    }
    let Some(token) = bearer(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    };
    let Ok(permit) = app.capacity.clone().try_acquire_owned() else {
        return error(StatusCode::TOO_MANY_REQUESTS, "capacity");
    };
    let session: IdentitySession = match app.identity("verify", json!({"access_token":token})).await
    {
        Ok(session) => session,
        Err("unauthorized") => return error(StatusCode::UNAUTHORIZED, "unauthorized"),
        Err(code) => return error(StatusCode::SERVICE_UNAVAILABLE, code),
    };
    ws.protocols([SUBPROTOCOL])
        .write_buffer_size(0)
        .max_write_buffer_size(64 * 1024)
        .max_message_size(MAX_FRAME)
        .max_frame_size(MAX_FRAME)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            serve(socket, app, session).await;
        })
}

async fn publish(socket: &mut WebSocket, message: Value) -> Result<(), &'static str> {
    timeout(
        WRITE_TIMEOUT,
        socket.send(Message::Text(message.to_string().into())),
    )
    .await
    .map_err(|_| "client_backpressure")?
    .map_err(|_| "client_disconnected")
}

async fn serve(mut socket: WebSocket, app: Arc<App>, session: IdentitySession) {
    let start = Instant::now();
    let owner = hex::encode(rand::random::<[u8; 16]>());
    let mut lease = match Lease::claim(&app, session.user_id, &owner).await {
        Ok(lease) => lease,
        Err(code) => {
            let _ = publish(&mut socket, json!({"type":"error","code":code})).await;
            tracing::info!(code, "dictation_session_rejected");
            return;
        }
    };
    let mut stats = StreamStats::default();
    let result = stream(&mut socket, &app, &session, &mut lease, &owner, &mut stats).await;
    let terminal = Instant::now();
    let code = match result {
        Ok(Some(text)) => match publish(&mut socket, json!({"type":"final","text":text})).await {
            Ok(()) => "completed",
            Err(code) => code,
        },
        Ok(None) => "cancelled",
        Err(code) => {
            let _ = publish(&mut socket, json!({"type":"error","code":code})).await;
            code
        }
    };
    if lease.maintain(RELEASE).await.is_err() {
        tracing::warn!(code = "dictation_lease_release");
    }
    tracing::info!(
        code,
        elapsed_ms = start.elapsed().as_millis() as u64,
        pcm_bytes = stats.pcm_bytes,
        ready_ms = stats
            .ready
            .map(|ready| ready.duration_since(start).as_millis() as u64),
        first_partial_after_ready_ms = stats
            .first_result
            .zip(stats.ready)
            .map(|(first, ready)| first.duration_since(ready).as_millis() as u64),
        stop_to_terminal_ms = stats
            .stop
            .map(|stop| terminal.duration_since(stop).as_millis() as u64),
        "dictation_session"
    );
}

async fn stream(
    socket: &mut WebSocket,
    app: &App,
    session: &IdentitySession,
    lease: &mut Lease,
    owner: &str,
    stats: &mut StreamStats,
) -> Result<Option<String>, &'static str> {
    let mut upstream = tokio::select! {
        opened = timeout(QWEN_START_TIMEOUT, qwen::Upstream::open(&app.channel, owner.to_owned())) =>
            opened.map_err(|_| "asr_start_timeout")??,
        frame = socket.recv() => {
            return match frame {
                Some(Ok(Message::Text(body))) if matches!(protocol::command(&body), Ok(Command::Cancel)) => Ok(None),
                Some(Ok(Message::Close(_))) | None => Ok(None),
                _ => Err("not_ready"),
            };
        }
    };
    app.active(session).await?;
    if lease.maintain(RENEW).await? != 1 {
        return Err("lease_expired");
    }
    publish(socket, json!({"type":"ready","session_id":owner})).await?;
    stats.ready = Some(Instant::now());
    let mut audio = AudioBudget::new(Instant::now());
    let mut revision: u64 = 0;
    let deadline = sleep(SESSION_TIME + FINAL_TIMEOUT);
    let capture_limit = sleep(SESSION_TIME);
    let final_limit = sleep(SESSION_TIME + FINAL_TIMEOUT);
    tokio::pin!(deadline, capture_limit, final_limit);
    let mut sessions = interval_at(
        tokio::time::Instant::now() + Duration::from_secs(1),
        Duration::from_secs(1),
    );
    let mut renewal = interval_at(
        tokio::time::Instant::now() + Duration::from_secs(2),
        Duration::from_secs(2),
    );
    sessions.set_missed_tick_behavior(MissedTickBehavior::Skip);
    renewal.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            _ = &mut deadline => return Err("audio_limit"),
            _ = &mut capture_limit, if !audio.stopped() => return Err("audio_limit"),
            _ = &mut final_limit, if audio.stopped() => return Err("asr_final_timeout"),
            _ = sessions.tick() => app.active(session).await?,
            _ = renewal.tick() => if lease.maintain(RENEW).await? != 1 { return Err("lease_expired") },
            output = upstream.next() => match output? {
                qwen::Update::Partial(text) => {
                    revision += 1;
                    publish(socket, json!({"type":"partial","revision":revision,"text":text})).await?;
                    stats.first_result.get_or_insert_with(Instant::now);
                }
                qwen::Update::Final(text) => {
                    if !audio.stopped() { return Err("asr_protocol") }
                    let text = text.trim();
                    if text.is_empty() { return Err("no_speech") }
                    app.active(session).await?;
                    return Ok(Some(text.to_owned()));
                }
                qwen::Update::Ignored => {}
            },
            frame = socket.recv() => match frame {
                Some(Ok(Message::Binary(data))) => {
                    audio.accept(data.len(), Instant::now())?;
                    stats.pcm_bytes += data.len();
                    upstream.audio(data).await?;
                }
                Some(Ok(Message::Text(body))) if body.len() <= 64 => {
                    match protocol::command(&body).map_err(|_| "invalid_command")? {
                        Command::Cancel => return Ok(None),
                        Command::Stop => {
                            audio.stop()?;
                            stats.stop = Some(Instant::now());
                            final_limit.as_mut().reset(tokio::time::Instant::now() + FINAL_TIMEOUT);
                            upstream.finish().await?;
                        }
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) | None => return Ok(None),
                _ => return Err("invalid_frame"),
            },
        }
    }
}

async fn run() -> Result<(), &'static str> {
    let (address, app) = App::from_env()?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|_| "listen_failed")?;
    let router = Router::new()
        .route(
            "/health/live",
            get(|| async { Json(json!({"status":"ok"})) }),
        )
        .route("/v1/dictation/live", get(upgrade))
        .with_state(Arc::new(app));
    tracing::info!(%address, "dictation_started");
    axum::serve(listener, router)
        .await
        .map_err(|_| "serve_failed")
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .json()
        .with_max_level(tracing::Level::INFO)
        .init();
    if let Err(code) = run().await {
        tracing::error!(code, "dictation_start_failed");
        std::process::exit(1);
    }
}
