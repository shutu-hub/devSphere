use crate::identity::{AuthenticatedUser, IdentityClient, RtcSessionBinding};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use sqlx::{PgPool, Postgres, Transaction};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use subtle::ConstantTimeEq;
use syncwave_platform::{id::SnowflakeId, SafeError};
use url::Url;

const BATCH_LIMIT: usize = 100;
const NODE_LIMIT: usize = 128;
const AUTHORITY_TIMEOUT: Duration = Duration::from_millis(1200);
const MEDIA_TOKEN_TTL_SECONDS: i64 = 30;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeCredential {
    id: String,
    token: String,
}

#[derive(Clone, Default)]
pub(crate) struct MediaNodeCredentials(Arc<[NodeCredential]>);

impl MediaNodeCredentials {
    pub(crate) fn load(raw: Option<&str>, reserved_tokens: &[&str]) -> Result<Self, SafeError> {
        let Some(raw) = raw else {
            return Ok(Self::default());
        };
        if raw.len() > 48 * 1024 {
            return Err(SafeError("config_invalid_rtc_media_nodes"));
        }
        let nodes: Vec<NodeCredential> =
            serde_json::from_str(raw).map_err(|_| SafeError("config_invalid_rtc_media_nodes"))?;
        if nodes.len() > NODE_LIMIT {
            return Err(SafeError("config_invalid_rtc_media_nodes"));
        }
        let mut ids = HashSet::new();
        let mut tokens = HashSet::new();
        for node in &nodes {
            if !(1..=64).contains(&node.id.len())
                || !node
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
                || !(32..=256).contains(&node.token.len())
                || !node.token.bytes().all(|byte| byte.is_ascii_graphic())
                || reserved_tokens.contains(&node.token.as_str())
                || !ids.insert(node.id.as_str())
                || !tokens.insert(node.token.as_str())
            {
                return Err(SafeError("config_invalid_rtc_media_nodes"));
            }
        }
        Ok(Self(nodes.into()))
    }

    pub(crate) fn authenticate(&self, token: &str) -> Option<&str> {
        let mut matched = None;
        for node in self.0.iter() {
            if bool::from(token.as_bytes().ct_eq(node.token.as_bytes())) {
                matched = Some(node.id.as_str());
            }
        }
        matched
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|node| node.id == id)
    }
}

pub(crate) struct MediaTokenIssuer {
    api_key: String,
    signer: Hmac<Sha256>,
    signaling: HashMap<String, Url>,
}

impl MediaTokenIssuer {
    pub(crate) fn load(
        key: Option<String>,
        secret: Option<String>,
        signaling: Option<String>,
        nodes: &MediaNodeCredentials,
        reserved: &[&str],
    ) -> Result<Option<Arc<Self>>, SafeError> {
        let invalid = || SafeError("config_invalid_rtc_media_signing");
        let (key, secret, raw) = match (key, secret, signaling) {
            (None, None, None) => return Ok(None),
            (Some(key), Some(secret), Some(raw)) => (key, secret, raw),
            _ => return Err(invalid()),
        };
        if !(1..=128).contains(&key.len())
            || !key.bytes().all(|byte| byte.is_ascii_graphic())
            || !(32..=256).contains(&secret.len())
            || !secret.bytes().all(|byte| byte.is_ascii_graphic())
            || reserved.contains(&secret.as_str())
            || nodes.authenticate(&secret).is_some()
            || raw.len() > 48 * 1024
        {
            return Err(invalid());
        }
        let configured: HashMap<String, String> =
            serde_json::from_str(&raw).map_err(|_| invalid())?;
        if configured.is_empty() || configured.len() > NODE_LIMIT {
            return Err(invalid());
        }
        let mut signaling = HashMap::with_capacity(configured.len());
        for (id, address) in configured {
            if !nodes.contains(&id) {
                return Err(invalid());
            }
            let url = Url::parse(&address).map_err(|_| invalid())?;
            if url.scheme() != "wss"
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || url.path() != "/"
            {
                return Err(invalid());
            }
            signaling.insert(id, url);
        }
        Ok(Some(Arc::new(Self {
            api_key: key,
            signer: Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|_| invalid())?,
            signaling,
        })))
    }

    pub(crate) fn initial_node(
        &self,
        room_id: SnowflakeId,
        draining: &HashSet<String>,
    ) -> Option<&str> {
        use sha2::Digest;

        let room = room_id.to_string();
        self.signaling
            .keys()
            .filter(|node| !draining.contains(*node))
            .map(|node| {
                let mut hash = Sha256::new();
                hash.update(room.as_bytes());
                hash.update(b":");
                hash.update(node.as_bytes());
                (hash.finalize(), node.as_str())
            })
            .max()
            .map(|(_, node)| node)
    }

    pub(crate) fn has_signaling_node(&self, node: &str) -> bool {
        self.signaling.contains_key(node)
    }
}

pub(crate) async fn lock_media_placement(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock_shared(hashtextextended('syncwave:rtc:media-placement', 0))",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn draining_nodes<'e>(
    connection: impl sqlx::PgExecutor<'e>,
) -> Result<HashSet<String>, sqlx::Error> {
    let nodes = sqlx::query_scalar("SELECT node_id FROM rtc_media_node_drains")
        .fetch_all(connection)
        .await?;
    Ok(nodes.into_iter().collect())
}

#[derive(Serialize)]
pub(crate) struct MediaAuthorization {
    url: String,
    token: String,
    expires_at: DateTime<Utc>,
    room_generation: i64,
}

pub(crate) enum MediaAuthorizationError {
    AccessExpired,
    Forbidden,
    Unavailable,
}

fn media_claim_expiry(
    now: i64,
    access_expires_at: DateTime<Utc>,
) -> Result<i64, MediaAuthorizationError> {
    let expiry = (now + MEDIA_TOKEN_TTL_SECONDS).min(access_expires_at.timestamp());
    if expiry <= now {
        return Err(MediaAuthorizationError::AccessExpired);
    }
    Ok(expiry)
}

#[derive(sqlx::FromRow)]
struct MediaBinding {
    media_node_id: String,
    room_generation: i64,
    participant_id: SnowflakeId,
    seat_generation: i64,
}

pub(crate) async fn issue_media_authorization(
    pool: &PgPool,
    identity: &IdentityClient,
    issuer: &MediaTokenIssuer,
    actor: &AuthenticatedUser,
    call_id: SnowflakeId,
) -> Result<MediaAuthorization, MediaAuthorizationError> {
    let (binding, seat) = tokio::time::timeout(AUTHORITY_TIMEOUT, async {
        let binding = sqlx::query_as::<_, MediaBinding>(
            "SELECT c.media_node_id, c.room_generation, m.participant_id, m.seat_generation \
             FROM rtc_calls c JOIN rtc_call_members m ON m.call_id = c.id AND m.user_id = $2 \
             WHERE c.id = $1 AND c.media_node_id IS NOT NULL AND m.participant_id IS NOT NULL \
               AND m.device_id = $3 AND m.session_id = $4 AND m.platform = $5",
        )
        .bind(call_id)
        .bind(actor.user_id)
        .bind(actor.device_id)
        .bind(actor.session_id)
        .bind(&actor.platform)
        .fetch_optional(pool)
        .await
        .map_err(|_| MediaAuthorizationError::Unavailable)?
        .ok_or(MediaAuthorizationError::Forbidden)?;
        let check = LeaseCheck {
            call_id,
            room_generation: binding.room_generation,
            participant_id: binding.participant_id,
            seat_generation: binding.seat_generation,
        };
        let mut seats = current_seats(pool, &binding.media_node_id, &[check])
            .await
            .map_err(|_| MediaAuthorizationError::Unavailable)?;
        let seat = seats
            .pop()
            .filter(|seat| {
                seat.user_id == actor.user_id
                    && seat.device_id == actor.device_id
                    && seat.session_id == actor.session_id
                    && seat.platform == actor.platform
            })
            .ok_or(MediaAuthorizationError::Forbidden)?;
        let active = identity
            .active_rtc_sessions(&[seat.identity_binding()])
            .await
            .map_err(|_| MediaAuthorizationError::Unavailable)?;
        if !active.contains(&actor.session_id) {
            return Err(MediaAuthorizationError::Forbidden);
        }
        Ok((binding, seat))
    })
    .await
    .map_err(|_| MediaAuthorizationError::Unavailable)??;

    let url = issuer
        .signaling
        .get(&binding.media_node_id)
        .ok_or(MediaAuthorizationError::Unavailable)?;
    let now = Utc::now().timestamp();
    let expiry = media_claim_expiry(now, actor.access_expires_at)?;
    let expires_at =
        DateTime::from_timestamp(expiry, 0).ok_or(MediaAuthorizationError::Unavailable)?;
    let sources: &[&str] = match seat.media_kind.as_str() {
        "audio" => &["microphone"],
        "video" => &["microphone", "camera", "screen_share"],
        _ => return Err(MediaAuthorizationError::Unavailable),
    };
    let claims = json!({
        "iss": issuer.api_key,
        "sub": format!("p_{}_{}", binding.participant_id, binding.seat_generation),
        "nbf": now,
        "exp": expiry,
        "video": {
            "room": format!("rtc_{}_{}", call_id, binding.room_generation),
            "roomJoin": true,
            "canPublish": true,
            "canSubscribe": true,
            "canPublishSources": sources,
            "canPublishData": false,
            "canUpdateOwnMetadata": false,
        },
    });
    let claims = serde_json::to_vec(&claims).map_err(|_| MediaAuthorizationError::Unavailable)?;
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(claims);
    let signed = format!("{header}.{payload}");
    let mut signer = issuer.signer.clone();
    signer.update(signed.as_bytes());
    let signature = URL_SAFE_NO_PAD.encode(signer.finalize().into_bytes());
    Ok(MediaAuthorization {
        url: url.to_string(),
        token: format!("{signed}.{signature}"),
        expires_at,
        room_generation: binding.room_generation,
    })
}

#[cfg(test)]
mod media_claim_expiry_tests {
    use super::*;

    #[test]
    fn rejects_subsecond_access_window_as_refreshable_expiry() {
        let now = 1_797_871_026;
        let access_expires_at = DateTime::from_timestamp(now, 900_000_000).unwrap();
        assert!(matches!(
            media_claim_expiry(now, access_expires_at),
            Err(MediaAuthorizationError::AccessExpired)
        ));
    }

    #[test]
    fn keeps_both_media_ttl_and_session_expiry_bounds() {
        let now = 1_797_871_026;
        let soon = DateTime::from_timestamp(now + 1, 900_000_000).unwrap();
        let far = DateTime::from_timestamp(now + 900, 0).unwrap();
        assert!(matches!(media_claim_expiry(now, soon), Ok(expiry) if expiry == now + 1));
        assert!(
            matches!(media_claim_expiry(now, far), Ok(expiry) if expiry == now + MEDIA_TOKEN_TTL_SECONDS)
        );
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LeaseCheck {
    pub(crate) call_id: SnowflakeId,
    pub(crate) room_generation: i64,
    pub(crate) participant_id: SnowflakeId,
    pub(crate) seat_generation: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LeaseChecksRequest {
    nonce: String,
    checks: Vec<LeaseCheck>,
}

#[derive(Serialize)]
struct LeaseDecision {
    #[serde(flatten)]
    check: LeaseCheck,
    allowed: bool,
}

#[derive(Serialize)]
pub(crate) struct LeaseChecksResponse {
    nonce: String,
    checks: Vec<LeaseDecision>,
}

pub(crate) enum LeaseCheckError {
    Invalid,
    Unavailable,
}

#[derive(sqlx::FromRow)]
pub(crate) struct CurrentSeat {
    call_id: SnowflakeId,
    pub(crate) participant_id: SnowflakeId,
    user_id: SnowflakeId,
    pub(crate) session_id: SnowflakeId,
    device_id: SnowflakeId,
    platform: String,
    media_kind: String,
}

impl CurrentSeat {
    pub(crate) fn identity_binding(&self) -> RtcSessionBinding {
        RtcSessionBinding {
            user_id: self.user_id,
            device_id: self.device_id,
            session_id: self.session_id,
            platform: self.platform.clone(),
        }
    }

    pub(crate) fn same_binding(&self, other: &Self) -> bool {
        self.user_id == other.user_id
            && self.session_id == other.session_id
            && self.device_id == other.device_id
            && self.platform == other.platform
    }
}

pub(crate) async fn check_leases(
    pool: &PgPool,
    identity: &IdentityClient,
    node: &str,
    request: LeaseChecksRequest,
) -> Result<LeaseChecksResponse, LeaseCheckError> {
    if request.nonce.len() != 32
        || !request
            .nonce
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || !(1..=BATCH_LIMIT).contains(&request.checks.len())
    {
        return Err(LeaseCheckError::Invalid);
    }
    let mut unique = HashSet::with_capacity(request.checks.len());
    for check in &request.checks {
        if check.room_generation <= 0
            || check.seat_generation <= 0
            || !unique.insert((check.call_id, check.participant_id))
        {
            return Err(LeaseCheckError::Invalid);
        }
    }

    let allowed = tokio::time::timeout(
        AUTHORITY_TIMEOUT,
        current_allowed_seats(pool, identity, node, &request.checks),
    )
    .await
    .map_err(|_| LeaseCheckError::Unavailable)??;
    Ok(LeaseChecksResponse {
        nonce: request.nonce,
        checks: request
            .checks
            .into_iter()
            .map(|check| LeaseDecision {
                allowed: allowed.contains(&(check.call_id, check.participant_id)),
                check,
            })
            .collect(),
    })
}

async fn current_allowed_seats(
    pool: &PgPool,
    identity: &IdentityClient,
    node: &str,
    checks: &[LeaseCheck],
) -> Result<HashSet<(SnowflakeId, SnowflakeId)>, LeaseCheckError> {
    let connection = pool.acquire();
    #[cfg(feature = "integration")]
    let connection =
        crate::rtc_lease_timings::measure(crate::rtc_lease_timings::Stage::Pool, connection);
    let mut connection = connection.await.map_err(|_| LeaseCheckError::Unavailable)?;
    let seats = current_seats(&mut *connection, node, checks);
    #[cfg(feature = "integration")]
    let seats = crate::rtc_lease_timings::measure(crate::rtc_lease_timings::Stage::Database, seats);
    let seats = seats.await?;
    drop(connection);
    let active = filter_active_seats(identity, seats);
    #[cfg(feature = "integration")]
    let active =
        crate::rtc_lease_timings::measure(crate::rtc_lease_timings::Stage::Identity, active);
    Ok(active
        .await?
        .into_iter()
        .map(|seat| (seat.call_id, seat.participant_id))
        .collect())
}

pub(crate) async fn filter_active_seats(
    identity: &IdentityClient,
    rows: Vec<CurrentSeat>,
) -> Result<Vec<CurrentSeat>, LeaseCheckError> {
    if rows.is_empty() {
        return Ok(rows);
    }
    let identities: Vec<_> = rows.iter().map(CurrentSeat::identity_binding).collect();
    let active = identity
        .active_rtc_sessions(&identities)
        .await
        .map_err(|_| LeaseCheckError::Unavailable)?;
    Ok(rows
        .into_iter()
        .filter(|seat| active.contains(&seat.session_id))
        .collect())
}

pub(crate) async fn current_seats<'e>(
    connection: impl sqlx::PgExecutor<'e>,
    node: &str,
    checks: &[LeaseCheck],
) -> Result<Vec<CurrentSeat>, LeaseCheckError> {
    let calls: Vec<_> = checks.iter().map(|check| check.call_id).collect();
    let rooms: Vec<_> = checks.iter().map(|check| check.room_generation).collect();
    let participants: Vec<_> = checks.iter().map(|check| check.participant_id).collect();
    let generations: Vec<_> = checks.iter().map(|check| check.seat_generation).collect();
    sqlx::query_as::<_, CurrentSeat>(
        r#"
        SELECT c.id AS call_id, m.participant_id, m.user_id, m.session_id, m.device_id, m.platform, c.media_kind
        FROM unnest($2::bigint[], $3::bigint[], $4::bigint[], $5::bigint[])
            AS wanted(call_id, room_generation, participant_id, seat_generation)
        JOIN rtc_calls c ON c.id = wanted.call_id
            AND c.media_node_id = $1
            AND c.room_generation = wanted.room_generation
            AND c.state IN ('joining', 'active')
        JOIN rtc_call_members m ON m.call_id = c.id
            AND m.participant_id = wanted.participant_id
            AND m.seat_generation = wanted.seat_generation
            AND m.state IN ('joining', 'joined')
            AND (m.media_deadline IS NULL OR m.media_deadline > statement_timestamp())
        JOIN rtc_user_slots slot ON slot.user_id = m.user_id AND slot.call_id = c.id
        JOIN rooms r ON r.id = c.room_id AND r.status = 'active'
        JOIN room_members rm ON rm.room_id = r.id
            AND rm.user_id = m.user_id
            AND rm.membership_epoch = m.membership_epoch
            AND rm.left_at IS NULL
        WHERE r.type = 'group' OR EXISTS (
            SELECT 1
            FROM room_pairs p
            JOIN friendships f ON f.user_low = p.user_low AND f.user_high = p.user_high
            JOIN room_members peer ON peer.room_id = p.room_id AND peer.left_at IS NULL
                AND peer.user_id = CASE WHEN p.user_low = m.user_id THEN p.user_high ELSE p.user_low END
            WHERE p.room_id = r.id AND m.user_id IN (p.user_low, p.user_high)
                AND NOT EXISTS (
                    SELECT 1 FROM user_blocks b
                    WHERE (b.owner_id, b.blocked_id) IN ((p.user_low, p.user_high), (p.user_high, p.user_low))
                )
        )
        "#,
    )
    .bind(node)
    .bind(&calls)
    .bind(&rooms)
    .bind(&participants)
    .bind(&generations)
    .fetch_all(connection)
    .await
    .map_err(|_| LeaseCheckError::Unavailable)
}
