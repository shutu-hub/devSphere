use std::{
    collections::HashSet,
    env,
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use syncwave_platform::SafeError;
use tokio::{net::TcpListener, sync::Semaphore};

use super::{ObservedParticipant, Rooms};

const OBSERVATION_PATH: &str = "/internal/v1/rtc/room-observations";
const BODY_LIMIT: usize = 4096;

#[derive(Clone)]
struct Service {
    rooms: Arc<Rooms>,
    authorization: Arc<[u8]>,
    requests: Arc<Semaphore>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservationRequest {
    nonce: String,
    rooms: Vec<String>,
}

#[derive(Serialize)]
struct Observation {
    room: String,
    participants: Vec<ObservedParticipant>,
}

#[derive(Serialize)]
struct ObservationResponse {
    nonce: String,
    rooms: Vec<Observation>,
}

pub(crate) async fn bind(
    rooms: Arc<Rooms>,
    media_secret: &str,
    authority_token: &str,
) -> Result<Option<(TcpListener, Router)>, SafeError> {
    let invalid = || SafeError("invalid_sfu_observation_config");
    let (bind, token) = match (
        env::var_os("SYNCWAVE_RTC_OBSERVATION_BIND"),
        env::var_os("SYNCWAVE_RTC_OBSERVATION_TOKEN"),
    ) {
        (None, None) => return Ok(None),
        (Some(bind), Some(token)) => (bind, token),
        _ => return Err(invalid()),
    };
    let address: SocketAddr = bind
        .to_str()
        .ok_or_else(invalid)?
        .parse()
        .map_err(|_| invalid())?;
    let token = token.to_str().ok_or_else(invalid)?;
    let private = match address.ip() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    };
    if !private
        || address.port() == 0
        || !(32..=256).contains(&token.len())
        || !token.bytes().all(|byte| byte.is_ascii_graphic())
        || token == authority_token
        || token == media_secret
        || [
            "SYNCWAVE_SFU_ROOM_SERVICE_API_SECRET",
            "SYNCWAVE_SFU_WEBHOOK_API_SECRET",
        ]
        .iter()
        .any(|name| env::var_os(name).as_deref() == Some(std::ffi::OsStr::new(token)))
    {
        return Err(invalid());
    }
    let listener = TcpListener::bind(address)
        .await
        .map_err(|_| SafeError("sfu_observation_bind_failed"))?;
    let service = Service {
        rooms,
        authorization: format!("Bearer {token}").into_bytes().into(),
        requests: Arc::new(Semaphore::new(8)),
    };
    let routes = Router::new()
        .route(OBSERVATION_PATH, post(observe))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(service);
    Ok(Some((listener, routes)))
}

async fn observe(State(service): State<Service>, headers: HeaderMap, body: Bytes) -> Response {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    if !values
        .next()
        .is_some_and(|value| bool::from(value.as_bytes().ct_eq(&service.authorization)))
        || values.next().is_some()
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(_slot) = service.requests.try_acquire() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let Ok(request) = serde_json::from_slice::<ObservationRequest>(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let mut seen = HashSet::new();
    if request.nonce.len() != 32
        || !request
            .nonce
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || !(1..=32).contains(&request.rooms.len())
        || !request
            .rooms
            .iter()
            .all(|room| valid_room(room) && seen.insert(room))
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let rooms = request
        .rooms
        .into_iter()
        .map(|room| Observation {
            participants: service.rooms.observed_participants(&room),
            room,
        })
        .collect();
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(ObservationResponse {
            nonce: request.nonce,
            rooms,
        }),
    )
        .into_response()
}

fn valid_room(room: &str) -> bool {
    let Some((call, generation)) = room
        .strip_prefix("rtc_")
        .and_then(|scope| scope.split_once('_'))
    else {
        return false;
    };
    [call, generation].into_iter().all(|field| {
        field
            .parse::<i64>()
            .is_ok_and(|value| value > 0 && value.to_string() == field)
    })
}
