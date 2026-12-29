use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use syncwave_platform::{
    id::{random_correlation_id, SnowflakeId},
    SafeError,
};
use url::Url;

const REQUEST_TIMEOUT: Duration = Duration::from_millis(1500);
const LEASE_LIFETIME: Duration = Duration::from_secs(2);
const MAX_RESPONSE_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct LeaseScope {
    call_id: SnowflakeId,
    room_generation: i64,
    participant_id: SnowflakeId,
    seat_generation: i64,
}

impl LeaseScope {
    pub fn parse(room: &str, identity: &str) -> Option<Self> {
        let (call_id, room_generation) = parse_binding(room, "rtc_")?;
        let (participant_id, seat_generation) = parse_binding(identity, "p_")?;
        Some(Self {
            call_id,
            room_generation,
            participant_id,
            seat_generation,
        })
    }
}

fn parse_binding(value: &str, prefix: &str) -> Option<(SnowflakeId, i64)> {
    let (id, generation) = value.strip_prefix(prefix)?.split_once('_')?;
    Some((
        id.parse().ok()?,
        generation.parse::<SnowflakeId>().ok()?.get(),
    ))
}

#[derive(Serialize)]
struct LeaseRequest<'a> {
    nonce: &'a str,
    checks: [LeaseScope; 1],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LeaseResponse {
    nonce: String,
    checks: [Decision; 1],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    call_id: SnowflakeId,
    room_generation: i64,
    participant_id: SnowflakeId,
    seat_generation: i64,
    allowed: bool,
}

impl Decision {
    fn scope(&self) -> LeaseScope {
        LeaseScope {
            call_id: self.call_id,
            room_generation: self.room_generation,
            participant_id: self.participant_id,
            seat_generation: self.seat_generation,
        }
    }
}

pub struct Authority {
    client: reqwest::Client,
    endpoint: Url,
    token: String,
}

impl Authority {
    pub fn new(base: &str, token: String) -> Result<Self, SafeError> {
        let invalid = || SafeError("invalid_rtc_authority_config");
        let mut endpoint = Url::parse(base).map_err(|_| invalid())?;
        if !matches!(endpoint.scheme(), "http" | "https")
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.path() != "/"
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !(32..=256).contains(&token.len())
            || !token.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return Err(invalid());
        }
        endpoint.set_path("/internal/v1/rtc/lease-checks");
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| invalid())?;
        Ok(Self {
            client,
            endpoint,
            token,
        })
    }

    pub async fn lease(&self, scope: LeaseScope) -> Result<Option<Instant>, SafeError> {
        let unavailable = || SafeError("rtc_authority_unavailable");
        let nonce = random_correlation_id();
        let started = Instant::now();
        let mut response = self
            .client
            .post(self.endpoint.clone())
            .bearer_auth(&self.token)
            .json(&LeaseRequest {
                nonce: &nonce,
                checks: [scope],
            })
            .send()
            .await
            .map_err(|_| unavailable())?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(unavailable());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
            if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
                return Err(unavailable());
            }
            body.extend_from_slice(&chunk);
        }
        let LeaseResponse {
            nonce: received,
            checks: [decision],
        } = serde_json::from_slice(&body).map_err(|_| unavailable())?;
        if received != nonce || decision.scope() != scope || started.elapsed() >= LEASE_LIFETIME {
            return Err(unavailable());
        }
        Ok(decision.allowed.then_some(started + LEASE_LIFETIME))
    }
}
