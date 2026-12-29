use std::{
    collections::HashMap,
    io::Read,
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use base64::{
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
    Engine as _,
};
use flate2::read::MultiGzDecoder;
use hmac::{Hmac, Mac};
use prost::Message;
use serde::Deserialize;
use sha2::Sha256;
use syncwave_platform::SafeError;

use crate::{
    authority::{Authority, LeaseScope},
    rooms::Rooms,
};

#[allow(dead_code)]
pub(crate) mod livekit {
    include!(concat!(env!("OUT_DIR"), "/livekit.rs"));
}

const REQUEST_LIMIT: usize = 1024 * 1024;
pub(crate) const MEDIA_GRANT_SECONDS: u64 = 30;

pub(crate) fn unix_seconds() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

#[derive(Clone, Copy)]
pub enum Rejection {
    Unauthorized,
    Forbidden,
    InvalidRequest,
    Unavailable,
}

#[derive(Deserialize)]
struct JwtHeader {
    alg: String,
}

#[derive(Deserialize)]
pub(crate) struct Claims {
    iss: String,
    #[serde(default)]
    sub: String,
    nbf: Option<u64>,
    exp: u64,
    pub video: Option<VideoGrant>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoGrant {
    #[serde(default)]
    pub room: String,
    #[serde(default)]
    room_join: bool,
    #[serde(default)]
    pub room_list: bool,
    #[serde(default)]
    pub room_admin: bool,
    #[serde(default)]
    can_update_own_metadata: bool,
    #[serde(default)]
    can_publish: bool,
    #[serde(default)]
    can_subscribe: bool,
    #[serde(default)]
    can_publish_sources: Vec<String>,
}

pub(crate) struct Admission {
    pub room: String,
    pub identity: String,
    pub permission: livekit::ParticipantPermission,
    pub scope: LeaseScope,
    pub issued_at: u64,
    pub expires_at: u64,
    pub deadline: Instant,
    pub request: Option<livekit::JoinRequest>,
}

pub(crate) struct GrantVerifier {
    issuer: String,
    key: Hmac<Sha256>,
}

impl GrantVerifier {
    pub fn new(issuer: String, secret: &str) -> Result<Self, SafeError> {
        let invalid = || SafeError("invalid_rtc_signing_config");
        if !(1..=128).contains(&issuer.len())
            || !issuer.bytes().all(|byte| byte.is_ascii_graphic())
            || !(32..=256).contains(&secret.len())
            || !secret.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return Err(invalid());
        }
        let key = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|_| invalid())?;
        Ok(Self { issuer, key })
    }

    pub fn verify(&self, token: &str) -> Option<Claims> {
        let (message, signature) = token.rsplit_once('.')?;
        let (header, body) = message.split_once('.')?;
        let header: JwtHeader =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).ok()?).ok()?;
        if header.alg != "HS256" {
            return None;
        }
        let mut key = self.key.clone();
        key.update(message.as_bytes());
        key.verify_slice(&URL_SAFE_NO_PAD.decode(signature).ok()?)
            .ok()?;
        let claims: Claims = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).ok()?).ok()?;
        let now = unix_seconds()?;
        if claims.iss != self.issuer
            || claims.exp <= now
            || claims.nbf.is_some_and(|start| start > now)
        {
            return None;
        }
        Some(claims)
    }

    pub fn sign(&self, claims: &serde_json::Value) -> Result<String, serde_json::Error> {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims)?);
        let signed = format!("{header}.{payload}");
        let mut mac = self.key.clone();
        mac.update(signed.as_bytes());
        let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        Ok(format!("{signed}.{signature}"))
    }
}

pub struct Preflight {
    grants: GrantVerifier,
    authority: Authority,
    rooms: Arc<Rooms>,
}

impl Preflight {
    pub fn new(
        issuer: String,
        secret: &str,
        authority: Authority,
        rooms: Arc<Rooms>,
    ) -> Result<Self, SafeError> {
        Ok(Self {
            grants: GrantVerifier::new(issuer, secret)?,
            authority,
            rooms,
        })
    }

    pub async fn validate(
        &self,
        header: Option<&str>,
        query: &str,
        require_envelope: bool,
    ) -> Result<(), Rejection> {
        self.authorize(header, query, require_envelope)
            .await
            .map(|_| ())
    }

    pub async fn renew(&self, scope: LeaseScope) -> Result<Option<Instant>, SafeError> {
        self.authority.lease(scope).await
    }

    pub fn refresh_grant(
        &self,
        admission: &Admission,
        permission: &livekit::ParticipantPermission,
        now: u64,
    ) -> Result<String, SafeError> {
        let unavailable = || SafeError("sfu_signal_refresh_failed");
        let expires = now
            .checked_add(MEDIA_GRANT_SECONDS)
            .ok_or_else(unavailable)?;
        let sources: Vec<_> = permission
            .can_publish_sources
            .iter()
            .filter_map(|value| livekit::TrackSource::try_from(*value).ok())
            .map(|source| source.as_str_name().to_ascii_lowercase())
            .collect();
        let claims = serde_json::json!({
            "iss": self.grants.issuer,
            "sub": admission.identity,
            "nbf": now,
            "exp": expires,
            "video": {
                "room": admission.room,
                "roomJoin": true,
                "canPublish": permission.can_publish,
                "canSubscribe": permission.can_subscribe,
                "canPublishSources": sources,
                "canPublishData": false,
                "canUpdateOwnMetadata": permission.can_update_metadata,
            },
        });
        self.grants.sign(&claims).map_err(|_| unavailable())
    }

    pub async fn authorize(
        &self,
        header: Option<&str>,
        query: &str,
        require_envelope: bool,
    ) -> Result<Admission, Rejection> {
        if query.len() > REQUEST_LIMIT {
            return Err(Rejection::InvalidRequest);
        }
        let read = |field| {
            url::form_urlencoded::parse(query.as_bytes())
                .find_map(|(key, value)| (key == field).then_some(value))
        };
        let query_token = read("access_token");
        let token = match header.filter(|value| !value.is_empty()) {
            Some(value) => value.strip_prefix("Bearer "),
            None => query_token.as_deref(),
        }
        .ok_or(Rejection::Unauthorized)?;
        let Claims {
            sub,
            video,
            nbf,
            exp,
            ..
        } = self.grants.verify(token).ok_or(Rejection::Unauthorized)?;
        let grant = video.ok_or(Rejection::Unauthorized)?;
        if !grant.room_join {
            return Err(Rejection::Forbidden);
        }
        let issued_at = nbf
            .filter(|issued| exp > *issued && exp - *issued <= MEDIA_GRANT_SECONDS)
            .ok_or(Rejection::Unauthorized)?;
        let scope = LeaseScope::parse(&grant.room, &sub).ok_or(Rejection::Forbidden)?;
        let deadline = self
            .authority
            .lease(scope)
            .await
            .map_err(|_| Rejection::Unavailable)?
            .ok_or(Rejection::Forbidden)?;
        if self.rooms.grant_revoked(scope, issued_at) {
            return Err(Rejection::Forbidden);
        }
        if unix_seconds().is_none_or(|now| now >= exp) {
            return Err(Rejection::Unauthorized);
        }

        let (requested_metadata, publish_suffix, request) =
            if let Some(encoded) = read("join_request").filter(|value| !value.is_empty()) {
                let request = decode_join(&encoded).ok_or(Rejection::InvalidRequest)?;
                (
                    !request.metadata.is_empty() || !request.participant_attributes.is_empty(),
                    false,
                    Some(request),
                )
            } else {
                if require_envelope {
                    return Err(Rejection::InvalidRequest);
                }
                let attributes =
                    if let Some(encoded) = read("attributes").filter(|value| !value.is_empty()) {
                        let body = URL_SAFE
                            .decode(encoded.as_bytes())
                            .map_err(|_| Rejection::InvalidRequest)?;
                        serde_json::from_slice::<Option<HashMap<String, String>>>(&body)
                            .map_err(|_| Rejection::InvalidRequest)?
                    } else {
                        None
                    };
                (
                    attributes.is_some_and(|values| !values.is_empty()),
                    read("publish").is_some_and(|value| !value.is_empty()),
                    None,
                )
            };
        if requested_metadata && !grant.can_update_own_metadata {
            return Err(Rejection::Unauthorized);
        }
        if publish_suffix {
            return Err(Rejection::InvalidRequest);
        }
        let can_publish_sources = grant
            .can_publish_sources
            .iter()
            .filter_map(|source| {
                let track = match source.as_str() {
                    "microphone" => livekit::TrackSource::Microphone,
                    "camera" => livekit::TrackSource::Camera,
                    "screen_share" => livekit::TrackSource::ScreenShare,
                    "screen_share_audio" => livekit::TrackSource::ScreenShareAudio,
                    _ => return None,
                };
                Some(track as i32)
            })
            .collect();
        Ok(Admission {
            room: grant.room,
            identity: sub,
            permission: livekit::ParticipantPermission {
                can_publish: grant.can_publish,
                can_subscribe: grant.can_subscribe,
                can_publish_sources,
                can_update_metadata: grant.can_update_own_metadata,
                ..Default::default()
            },
            scope,
            issued_at,
            expires_at: exp,
            deadline,
            request,
        })
    }
}

fn decode_join(encoded: &str) -> Option<livekit::JoinRequest> {
    use livekit::wrapped_join_request::Compression;
    let bytes = URL_SAFE.decode(encoded).ok()?;
    let envelope = livekit::WrappedJoinRequest::decode(bytes.as_slice()).ok()?;
    let body = match Compression::try_from(envelope.compression).ok()? {
        Compression::None => envelope.join_request,
        Compression::Gzip => {
            let mut body = Vec::new();
            MultiGzDecoder::new(envelope.join_request.as_slice())
                .take((REQUEST_LIMIT + 1) as u64)
                .read_to_end(&mut body)
                .ok()?;
            body
        }
    };
    if body.len() > REQUEST_LIMIT {
        return None;
    }
    livekit::JoinRequest::decode(body.as_slice()).ok()
}
