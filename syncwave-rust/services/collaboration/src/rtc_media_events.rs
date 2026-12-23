use crate::{
    contacts::lock_contact_pair,
    identity::IdentityClient,
    rtc::{current_seats, filter_active_seats, LeaseCheck, LeaseCheckError, MediaNodeCredentials},
    rtc_outbox::enqueue_change,
    service::ServiceError,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine as _,
};
use chrono::Utc;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Deserializer};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use subtle::ConstantTimeEq;
use syncwave_platform::{
    id::{IdGenerator, SnowflakeId},
    SafeError,
};

pub(crate) const BODY_LIMIT: usize = 64 * 1024;
const JWT_LIMIT: usize = 4096;
const MAX_AGE_SECONDS: i64 = 300;
const CLOCK_SKEW_SECONDS: i64 = 5;
pub(crate) const RECONNECT_SECONDS: i32 = 15;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Default, Clone)]
pub(crate) struct WebhookKeys(Arc<HashMap<String, WebhookKey>>);

struct WebhookKey {
    node: String,
    verifier: Hmac<Sha256>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WebhookConfig {
    node_id: String,
    api_key: String,
    secret: String,
}

#[derive(Debug)]
pub(crate) enum EventError {
    Invalid,
    Unauthorized,
    Conflict,
    Unavailable,
}

impl From<sqlx::Error> for EventError {
    fn from(error: sqlx::Error) -> Self {
        let sqlstate = error.as_database_error().and_then(|error| error.code());
        tracing::error!(
            code = "rtc_media_event_store_failed",
            sqlstate = sqlstate.as_deref()
        );
        Self::Unavailable
    }
}

impl From<LeaseCheckError> for EventError {
    fn from(_: LeaseCheckError) -> Self {
        Self::Unavailable
    }
}

impl From<ServiceError> for EventError {
    fn from(_: ServiceError) -> Self {
        Self::Unavailable
    }
}

#[derive(Deserialize)]
struct JwtHeader {
    alg: String,
}

#[derive(Deserialize)]
struct JwtClaims {
    iss: String,
    iat: i64,
    nbf: i64,
    exp: i64,
    sha256: String,
}

impl WebhookKeys {
    pub(crate) fn load(
        raw: Option<&str>,
        nodes: &MediaNodeCredentials,
        media_key: Option<&str>,
        media_secret: Option<&str>,
        reserved_secrets: &[&str],
    ) -> Result<Self, SafeError> {
        let Some(raw) = raw else {
            return Ok(Self::default());
        };
        let invalid = || SafeError("config_invalid_rtc_webhook_nodes");
        if raw.len() > 64 * 1024 {
            return Err(invalid());
        }
        let config: Vec<WebhookConfig> = serde_json::from_str(raw).map_err(|_| invalid())?;
        if config.is_empty() || config.len() > 128 {
            return Err(invalid());
        }
        let mut by_key = HashMap::with_capacity(config.len());
        let mut seen_nodes = HashSet::new();
        let mut seen_secrets = HashSet::new();
        for entry in &config {
            if !nodes.contains(&entry.node_id)
                || !seen_nodes.insert(entry.node_id.as_str())
                || !(1..=128).contains(&entry.api_key.len())
                || !entry.api_key.bytes().all(|byte| byte.is_ascii_graphic())
                || Some(entry.api_key.as_str()) == media_key
                || by_key.contains_key(&entry.api_key)
                || !(32..=256).contains(&entry.secret.len())
                || !entry.secret.bytes().all(|byte| byte.is_ascii_graphic())
                || Some(entry.secret.as_str()) == media_secret
                || reserved_secrets.contains(&entry.secret.as_str())
                || nodes.authenticate(&entry.secret).is_some()
                || !seen_secrets.insert(entry.secret.as_str())
            {
                return Err(invalid());
            }
            let verifier =
                Hmac::<Sha256>::new_from_slice(entry.secret.as_bytes()).map_err(|_| invalid())?;
            by_key.insert(
                entry.api_key.clone(),
                WebhookKey {
                    node: entry.node_id.clone(),
                    verifier,
                },
            );
        }
        Ok(Self(Arc::new(by_key)))
    }

    fn verify(&self, token: &str, digest: &[u8], now: i64) -> Result<&str, EventError> {
        let denied = EventError::Unauthorized;
        if token.len() > JWT_LIMIT {
            return Err(denied);
        }
        let (signed, signature) = token.rsplit_once('.').ok_or(EventError::Unauthorized)?;
        let (header, payload) = signed.split_once('.').ok_or(EventError::Unauthorized)?;
        let decode = |value| {
            URL_SAFE_NO_PAD
                .decode(value)
                .map_err(|_| EventError::Unauthorized)
        };
        let header: JwtHeader =
            serde_json::from_slice(&decode(header)?).map_err(|_| EventError::Unauthorized)?;
        if header.alg != "HS256" {
            return Err(denied);
        }
        let claims: JwtClaims =
            serde_json::from_slice(&decode(payload)?).map_err(|_| EventError::Unauthorized)?;
        let key = self.0.get(&claims.iss).ok_or(EventError::Unauthorized)?;
        let mut verifier = key.verifier.clone();
        verifier.update(signed.as_bytes());
        verifier
            .verify_slice(&decode(signature)?)
            .map_err(|_| EventError::Unauthorized)?;
        let age = claims.exp.checked_sub(claims.iat);
        if !age.is_some_and(|seconds| (1..=MAX_AGE_SECONDS).contains(&seconds))
            || claims.nbf != claims.iat
            || claims.iat > now + CLOCK_SKEW_SECONDS
            || claims.exp <= now
            || !bool::from(
                STANDARD
                    .encode(digest)
                    .as_bytes()
                    .ct_eq(claims.sha256.as_bytes()),
            )
        {
            return Err(denied);
        }
        Ok(&key.node)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EventKind {
    ParticipantJoined,
    ParticipantLeft,
    ParticipantConnectionAborted,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireEvent {
    id: String,
    event: EventKind,
    #[serde(deserialize_with = "media_integer")]
    created_at: i64,
    room: WireRoom,
    participant: WireParticipant,
}

#[derive(Deserialize)]
struct WireRoom {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireParticipant {
    identity: String,
    sid: String,
    state: Option<String>,
    #[serde(deserialize_with = "media_integer")]
    joined_at_ms: i64,
}

fn media_integer<'de, D: Deserializer<'de>>(input: D) -> Result<i64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Integer(i64),
        Text(String),
    }
    match Number::deserialize(input)? {
        Number::Integer(value) => Ok(value),
        Number::Text(value) => value.parse().map_err(serde::de::Error::custom),
    }
}

struct MediaEvent {
    id: String,
    joined: bool,
    connection: MediaConnection,
}

pub(crate) struct MediaConnection {
    pub(crate) sid: String,
    pub(crate) joined_at_ms: i64,
    pub(crate) scope: LeaseCheck,
}

impl MediaConnection {
    pub(crate) fn from_participant(
        call_id: SnowflakeId,
        room_generation: i64,
        identity: &str,
        sid: String,
        joined_at_ms: i64,
    ) -> Result<Self, EventError> {
        let (participant_id, seat_generation) = scope_ids(identity, "p_")?;
        if !canonical_provider_id(&sid, "PA_") || joined_at_ms <= 0 {
            return Err(EventError::Invalid);
        }
        Ok(Self {
            sid,
            joined_at_ms,
            scope: LeaseCheck {
                call_id,
                room_generation,
                participant_id,
                seat_generation,
            },
        })
    }
}

impl MediaEvent {
    fn parse(body: &[u8], now: i64) -> Result<Self, EventError> {
        let wire: WireEvent = serde_json::from_slice(body).map_err(|_| EventError::Invalid)?;
        let joined = wire.event == EventKind::ParticipantJoined;
        if !canonical_provider_id(&wire.id, "EV_")
            || wire.created_at < now - MAX_AGE_SECONDS - CLOCK_SKEW_SECONDS
            || wire.created_at > now + CLOCK_SKEW_SECONDS
            || wire.participant.joined_at_ms / 1000 > wire.created_at + 1
            || (joined && wire.participant.state.as_deref() != Some("ACTIVE"))
        {
            return Err(EventError::Invalid);
        }
        let (call_id, room_generation) = scope_ids(&wire.room.name, "rtc_")?;
        Ok(Self {
            id: wire.id,
            joined,
            connection: MediaConnection::from_participant(
                call_id,
                room_generation,
                &wire.participant.identity,
                wire.participant.sid,
                wire.participant.joined_at_ms,
            )?,
        })
    }
}

fn canonical_provider_id(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|suffix| {
        (1..=61).contains(&suffix.len()) && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

fn scope_ids(value: &str, prefix: &str) -> Result<(SnowflakeId, i64), EventError> {
    let (id, generation) = value
        .strip_prefix(prefix)
        .and_then(|scope| scope.split_once('_'))
        .ok_or(EventError::Invalid)?;
    let id = id.parse().map_err(|_| EventError::Invalid)?;
    let generation: SnowflakeId = generation.parse().map_err(|_| EventError::Invalid)?;
    Ok((id, generation.get()))
}

pub(crate) async fn receive(
    pool: &PgPool,
    ids: &IdGenerator,
    identity: &IdentityClient,
    keys: &WebhookKeys,
    token: &str,
    content_type: &str,
    body: &[u8],
) -> Result<(), EventError> {
    let digest = Sha256::digest(body);
    let now = Utc::now().timestamp();
    let node = keys.verify(token, &digest, now)?;
    if !content_type.eq_ignore_ascii_case("application/webhook+json") {
        return Err(EventError::Invalid);
    }
    let event = MediaEvent::parse(body, now)?;
    tokio::time::timeout(
        PROCESS_TIMEOUT,
        apply(pool, ids, identity, node, event, &digest),
    )
    .await
    .map_err(|_| EventError::Unavailable)?
}

async fn receipt_matches<'e>(
    connection: impl sqlx::PgExecutor<'e>,
    node: &str,
    id: &str,
    digest: &[u8],
) -> Result<bool, EventError> {
    let stored: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload_digest FROM rtc_media_event_receipts WHERE node_id = $1 AND event_id = $2",
    )
    .bind(node)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    match stored {
        None => Ok(false),
        Some(stored) if stored == digest => Ok(true),
        Some(_) => Err(EventError::Conflict),
    }
}

async fn apply(
    pool: &PgPool,
    ids: &IdGenerator,
    identity: &IdentityClient,
    node: &str,
    event: MediaEvent,
    digest: &[u8],
) -> Result<(), EventError> {
    if receipt_matches(pool, node, &event.id, digest).await? {
        return Ok(());
    }
    let connection = &event.connection;
    let scope = connection.scope;
    let mut approved = None;
    if event.joined {
        let seats = current_seats(pool, node, &[scope]).await?;
        approved = filter_active_seats(identity, seats).await?.pop();
    }

    let mut tx = pool.begin().await?;
    let recorded = sqlx::query(
        "INSERT INTO rtc_media_event_receipts (node_id, event_id, payload_digest, call_id, room_generation, \
         participant_id, seat_generation, provider_sid, joined) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) \
         ON CONFLICT (node_id, event_id) DO NOTHING",
    ).bind(node).bind(&event.id).bind(digest).bind(scope.call_id).bind(scope.room_generation)
        .bind(scope.participant_id).bind(scope.seat_generation).bind(&connection.sid).bind(event.joined)
        .execute(&mut *tx).await?;
    if recorded.rows_affected() == 0 {
        receipt_matches(&mut *tx, node, &event.id, digest).await?;
    } else if let Some(room) = lock_room_and_call(
        &mut tx,
        node,
        scope.call_id,
        scope.room_generation,
        None,
        event.joined,
    )
    .await?
    {
        let revised = if let Some(approved) = approved {
            let current = current_seats(&mut *tx, node, &[scope]).await?;
            if current.iter().any(|seat| seat.same_binding(&approved)) {
                apply_joined(&mut tx, node, connection, &room.kind).await?
            } else {
                None
            }
        } else if !event.joined {
            apply_disconnected(&mut tx, scope, &connection.sid).await?
        } else {
            None
        };
        if let Some(version) = revised {
            enqueue_change(&mut tx, ids, scope.call_id, room.id, version).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

pub(crate) struct LockedCallRoom {
    pub(crate) id: SnowflakeId,
    pub(crate) kind: String,
}

pub(crate) async fn lock_room_and_call(
    tx: &mut Transaction<'_, Postgres>,
    node: &str,
    call_id: SnowflakeId,
    room_generation: i64,
    version: Option<i64>,
    joining: bool,
) -> Result<Option<LockedCallRoom>, EventError> {
    let room: Option<(SnowflakeId, String)> = sqlx::query_as(
        "SELECT r.id, r.type FROM rooms r JOIN rtc_calls c ON c.room_id = r.id WHERE c.id = $1 \
         AND r.status = 'active' AND c.media_node_id = $2 AND c.room_generation = $3 \
         AND c.state IN ('joining', 'active') FOR UPDATE OF r",
    )
    .bind(call_id)
    .bind(node)
    .bind(room_generation)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((room, kind)) = room else {
        return Ok(None);
    };
    if joining && kind == "direct" {
        let pair: Option<(SnowflakeId, SnowflakeId)> =
            sqlx::query_as("SELECT user_low, user_high FROM room_pairs WHERE room_id = $1")
                .bind(room)
                .fetch_optional(&mut **tx)
                .await?;
        let Some((low, high)) = pair else {
            return Ok(None);
        };
        lock_contact_pair(tx, low, high).await?;
    }
    let current: Option<SnowflakeId> = sqlx::query_scalar(
        "SELECT id FROM rtc_calls WHERE id = $1 AND media_node_id = $2 AND room_generation = $3 \
         AND state IN ('joining', 'active') AND ($4::bigint IS NULL OR version = $4) FOR UPDATE",
    )
    .bind(call_id)
    .bind(node)
    .bind(room_generation)
    .bind(version)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(current.map(|_| LockedCallRoom { id: room, kind }))
}

pub(crate) async fn apply_joined(
    tx: &mut Transaction<'_, Postgres>,
    node: &str,
    connection: &MediaConnection,
    room_kind: &str,
) -> Result<Option<i64>, EventError> {
    let scope = connection.scope;
    let changed = sqlx::query(
        "UPDATE rtc_call_members m SET state = 'joined', media_deadline = NULL, provider_sid = $5, provider_joined_at_ms = $6 \
         WHERE m.call_id = $1 AND m.participant_id = $3 AND m.seat_generation = $4 \
         AND (m.provider_joined_at_ms IS NULL OR m.provider_joined_at_ms < $6) \
         AND NOT EXISTS (SELECT 1 FROM rtc_media_event_receipts r WHERE r.call_id = $1 AND r.room_generation = $2 \
           AND r.participant_id = $3 AND r.seat_generation = $4 AND r.provider_sid = $5 AND r.node_id = $7 AND NOT r.joined)",
    ).bind(scope.call_id).bind(scope.room_generation).bind(scope.participant_id).bind(scope.seat_generation)
        .bind(&connection.sid).bind(connection.joined_at_ms).bind(node).execute(&mut **tx).await?;
    if changed.rows_affected() == 0 {
        return Ok(None);
    }
    let activate = if room_kind == "group" {
        true
    } else {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM rtc_call_members WHERE call_id = $1 AND state = 'joined' AND media_deadline IS NULL",
        ).bind(scope.call_id).fetch_one(&mut **tx).await? == 2
    };
    let version = sqlx::query_scalar(
        "UPDATE rtc_calls SET version = version + 1, \
         state = CASE WHEN $2 THEN 'active' ELSE state END, \
         connected_at = CASE WHEN $2 THEN COALESCE(connected_at, statement_timestamp()) ELSE connected_at END \
         WHERE id = $1 RETURNING version",
    ).bind(scope.call_id).bind(activate).fetch_one(&mut **tx).await?;
    Ok(Some(version))
}

pub(crate) async fn apply_disconnected(
    tx: &mut Transaction<'_, Postgres>,
    scope: LeaseCheck,
    sid: &str,
) -> Result<Option<i64>, EventError> {
    Ok(sqlx::query_scalar(
        "WITH seat AS (UPDATE rtc_call_members SET media_deadline = statement_timestamp() + $5::int * interval '1 second' \
           WHERE call_id = $1 AND participant_id = $2 AND seat_generation = $3 AND provider_sid = $4 \
             AND state = 'joined' AND media_deadline IS NULL RETURNING call_id) \
         UPDATE rtc_calls SET version = version + 1 FROM seat WHERE rtc_calls.id = seat.call_id RETURNING version",
    ).bind(scope.call_id).bind(scope.participant_id).bind(scope.seat_generation).bind(sid)
        .bind(RECONNECT_SECONDS).fetch_optional(&mut **tx).await?)
}

pub(crate) async fn prune_receipts(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "WITH cleanup AS MATERIALIZED ( \
            SELECT pg_try_advisory_xact_lock(hashtextextended('syncwave:rtc:media-receipts', 0)) AS acquired \
         ) DELETE FROM rtc_media_event_receipts r USING ( \
            SELECT node_id, event_id FROM rtc_media_event_receipts \
            WHERE (SELECT acquired FROM cleanup) AND received_at < statement_timestamp() - interval '15 minutes' \
            ORDER BY received_at LIMIT 4096 \
         ) expired WHERE r.node_id = expired.node_id AND r.event_id = expired.event_id",
    )
    .execute(pool)
    .await?;
    Ok(())
}
