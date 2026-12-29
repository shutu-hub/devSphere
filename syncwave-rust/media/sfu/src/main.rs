use std::{
    env,
    net::{IpAddr, SocketAddr},
    process::ExitCode,
    sync::Arc,
};

use axum::{
    extract::{
        ws::{rejection::WebSocketUpgradeRejection, WebSocketUpgrade},
        State,
    },
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use syncwave_platform::SafeError;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

mod authority;
mod media;
mod media_webhook;
mod rooms;
mod session;
mod signaling;
mod tracks;
mod turn;
mod video_layers;
mod video_pacer;
mod video_probe;
mod video_reorder;

use authority::Authority;
use media_webhook::MediaWebhook;
use rooms::{management, observation, Rooms};
use signaling::{Preflight, Rejection};
use turn::TurnConfiguration;

#[derive(Clone)]
struct AppState {
    preflight: Arc<Preflight>,
    rooms: Arc<Rooms>,
    media_ip: IpAddr,
    webhook: Option<Arc<MediaWebhook>>,
    turn: Option<Arc<TurnConfiguration>>,
    media_slots: Arc<Semaphore>,
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.0);
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), SafeError> {
    let required = |name| env::var(name).map_err(|_| SafeError("missing_sfu_environment"));
    let bind: SocketAddr = required("SYNCWAVE_SFU_BIND")?
        .parse()
        .map_err(|_| SafeError("invalid_sfu_bind"))?;
    let authority_token = required("SYNCWAVE_RTC_AUTHORITY_TOKEN")?;
    let secret = required("SYNCWAVE_RTC_LIVEKIT_API_SECRET")?;
    let media_key = required("SYNCWAVE_RTC_LIVEKIT_API_KEY")?;
    let max_sessions = match env::var("SYNCWAVE_SFU_MAX_SESSIONS") {
        Ok(value) => value
            .parse::<usize>()
            .ok()
            .filter(|value| (1..=4096).contains(value))
            .ok_or(SafeError("invalid_sfu_max_sessions"))?,
        Err(env::VarError::NotPresent) => 512,
        Err(_) => return Err(SafeError("invalid_sfu_max_sessions")),
    };
    if authority_token == secret {
        return Err(SafeError("sfu_credentials_must_be_distinct"));
    }
    let authority_url = required("SYNCWAVE_RTC_AUTHORITY_URL")?;
    let authority = Authority::new(&authority_url, authority_token.clone())?;
    let webhook = MediaWebhook::configured(&authority_url, &media_key, &secret, &authority_token)?;
    let turn = TurnConfiguration::configured(&secret, &authority_token)?.map(Arc::new);
    let rooms = Arc::<Rooms>::default();
    let preflight = Arc::new(Preflight::new(
        media_key.clone(),
        &secret,
        authority,
        Arc::clone(&rooms),
    )?);
    let media_ip: IpAddr = env::var("SYNCWAVE_SFU_MEDIA_IP")
        .map(|value| value.parse().map_err(|_| SafeError("invalid_sfu_media_ip")))
        .unwrap_or(Ok(bind.ip()))?;
    if media_ip.is_unspecified() {
        return Err(SafeError("invalid_sfu_media_ip"));
    }
    let management =
        management::bind(Arc::clone(&rooms), &media_key, &secret, &authority_token).await?;
    let observations = observation::bind(Arc::clone(&rooms), &secret, &authority_token).await?;
    let state = AppState {
        preflight,
        media_ip,
        rooms,
        webhook,
        turn,
        media_slots: Arc::new(Semaphore::new(max_sessions)),
    };
    let routes = Router::new()
        .route("/rtc/validate", get(validate).head(not_found))
        .route("/rtc/v1/validate", get(validate).head(not_found))
        .route("/rtc/v1", get(upgrade_v1).head(not_found))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|_| SafeError("sfu_bind_failed"))?;
    let shutdown = CancellationToken::new();
    let signal = shutdown.clone();
    tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal.cancel();
    });
    let serve_management = async {
        if let Some((listener, routes)) = management {
            axum::serve(listener, routes)
                .with_graceful_shutdown(shutdown.clone().cancelled_owned())
                .await
                .map_err(|_| SafeError("sfu_room_service_listener_failed"))?;
        }
        Ok(())
    };
    let serve_signaling = async {
        axum::serve(listener, routes)
            .with_graceful_shutdown(shutdown.clone().cancelled_owned())
            .await
            .map_err(|_| SafeError("sfu_listener_failed"))
    };
    let serve_observations = async {
        if let Some((listener, routes)) = observations {
            axum::serve(listener, routes)
                .with_graceful_shutdown(shutdown.clone().cancelled_owned())
                .await
                .map_err(|_| SafeError("sfu_observation_listener_failed"))?;
        }
        Ok(())
    };
    tokio::try_join!(serve_signaling, serve_management, serve_observations).map(|_| ())
}

async fn not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

fn authorization(headers: &HeaderMap) -> Result<Option<&str>, Rejection> {
    headers
        .get(header::AUTHORIZATION)
        .map(|value| value.to_str())
        .transpose()
        .map_err(|_| Rejection::Unauthorized)
}

async fn validate(State(state): State<AppState>, uri: Uri, headers: HeaderMap) -> Response {
    let result = match authorization(&headers) {
        Ok(header) => {
            state
                .preflight
                .validate(
                    header,
                    uri.query().unwrap_or_default(),
                    uri.path() == "/rtc/v1/validate",
                )
                .await
        }
        Err(error) => Err(error),
    };
    preflight_response(result)
}

async fn upgrade_v1(
    State(state): State<AppState>,
    uri: Uri,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let header = match authorization(&headers) {
        Ok(header) => header,
        Err(error) => return preflight_response(Err(error)),
    };
    let admission = match state
        .preflight
        .authorize(header, uri.query().unwrap_or_default(), true)
        .await
    {
        Ok(admission) => admission,
        Err(error) => return preflight_response(Err(error)),
    };
    let slot = if admission
        .request
        .as_ref()
        .is_some_and(|request| request.reconnect)
    {
        None
    } else {
        match state.media_slots.try_acquire_owned() {
            Ok(slot) => Some(slot),
            Err(_) => return preflight_response(Err(Rejection::Unavailable)),
        }
    };
    upgrade
        .max_message_size(session::SIGNAL_LIMIT)
        .max_frame_size(session::SIGNAL_LIMIT)
        .on_upgrade(move |socket| async move {
            let _slot = slot;
            if let Err(error) = session::run(
                socket,
                admission,
                state.preflight,
                state.rooms,
                state.media_ip,
                state.webhook,
                state.turn,
            )
            .await
            {
                eprintln!("{}", error.0);
            }
        })
}

fn preflight_response(result: Result<(), Rejection>) -> Response {
    let (status, body) = match result {
        Ok(()) => (StatusCode::OK, "success"),
        Err(Rejection::Unauthorized) => (StatusCode::UNAUTHORIZED, "invalid RTC credentials"),
        Err(Rejection::Forbidden) => (StatusCode::FORBIDDEN, "RTC admission denied"),
        Err(Rejection::Unavailable) => {
            (StatusCode::SERVICE_UNAVAILABLE, "RTC admission unavailable")
        }
        Err(Rejection::InvalidRequest) => (StatusCode::BAD_REQUEST, "invalid RTC join request"),
    };
    (status, [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")], body).into_response()
}
