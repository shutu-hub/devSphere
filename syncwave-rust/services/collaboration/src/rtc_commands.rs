use crate::{
    contacts::{block_exists, friendship_exists, lock_contact_pair},
    identity::AuthenticatedUser,
    rtc::{draining_nodes, lock_media_placement, MediaTokenIssuer},
    rtc_outbox::enqueue_change,
    service::ServiceError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use std::time::Duration;
use syncwave_platform::id::{IdGenerator, SnowflakeId};
use tokio_util::sync::CancellationToken;

pub(crate) mod group;

const GROUP_CAPACITY: usize = 16;
const SWEEP_BATCH: i64 = 32;
const RING_SECONDS: i32 = 30;
const JOIN_SECONDS: i32 = 15;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MediaKind {
    Audio,
    Video,
}

impl MediaKind {
    fn label(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Video => "video",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StartCall {
    pub command_id: String,
    pub media_kind: MediaKind,
    #[serde(default)]
    pub invite_user_ids: Vec<SnowflakeId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeatCommand {
    pub command_id: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CallAction {
    Accept,
    Decline,
    Cancel,
    Leave,
    End,
}

#[derive(Debug)]
pub(crate) enum CommandError {
    Invalid,
    Forbidden,
    NotFound,
    Busy,
    Capacity,
    StateConflict,
    CommandConflict,
    Unavailable,
    Internal,
}

impl From<sqlx::Error> for CommandError {
    fn from(error: sqlx::Error) -> Self {
        let sqlstate = error.as_database_error().and_then(|error| error.code());
        tracing::error!(
            code = "rtc_command_postgres_error",
            sqlstate = sqlstate.as_deref()
        );
        Self::Internal
    }
}

impl From<ServiceError> for CommandError {
    fn from(_: ServiceError) -> Self {
        Self::Internal
    }
}

#[derive(Serialize)]
pub(crate) struct CallReceipt {
    pub call_id: SnowflakeId,
    pub version: i64,
}

#[derive(sqlx::FromRow)]
struct StoredCommand {
    session_id: SnowflakeId,
    request_fingerprint: Vec<u8>,
    call_id: SnowflakeId,
    call_version: i64,
}

#[derive(sqlx::FromRow)]
struct Room {
    kind: String,
    status: String,
}

#[derive(sqlx::FromRow)]
struct RoomMember {
    user_id: SnowflakeId,
    membership_epoch: i64,
    role: String,
}

#[derive(sqlx::FromRow)]
struct Call {
    id: SnowflakeId,
    state: String,
    initiator_user_id: SnowflakeId,
}

#[derive(sqlx::FromRow)]
struct Seat {
    state: String,
    session_id: Option<SnowflakeId>,
    device_id: Option<SnowflakeId>,
}

impl Seat {
    fn bound_to(&self, actor: &AuthenticatedUser) -> bool {
        self.session_id == Some(actor.session_id) && self.device_id == Some(actor.device_id)
    }

    fn accepted(&self) -> bool {
        matches!(self.state.as_str(), "joining" | "joined")
    }
}

type Tx<'a> = Transaction<'a, Postgres>;

fn next_id(ids: &IdGenerator) -> Result<SnowflakeId, CommandError> {
    ids.next().map_err(|_| CommandError::Internal)
}

fn digest(value: Value) -> [u8; 32] {
    Sha256::digest(value.to_string().as_bytes()).into()
}

async fn replay(
    tx: &mut Tx<'_>,
    actor: &AuthenticatedUser,
    command: &str,
    fingerprint: &[u8],
) -> Result<Option<CallReceipt>, CommandError> {
    if command.len() != 32
        || !command
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(CommandError::Invalid);
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("rtc-command:{}:{command}", actor.user_id))
        .execute(&mut **tx)
        .await?;
    let stored = sqlx::query_as::<_, StoredCommand>(
        "SELECT session_id, request_fingerprint, call_id, call_version \
         FROM rtc_call_commands WHERE user_id = $1 AND command_id = $2",
    )
    .bind(actor.user_id)
    .bind(command)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(stored) = stored else {
        return Ok(None);
    };
    if stored.session_id != actor.session_id || stored.request_fingerprint != fingerprint {
        return Err(CommandError::CommandConflict);
    }
    Ok(Some(CallReceipt {
        call_id: stored.call_id,
        version: stored.call_version,
    }))
}

async fn record(
    tx: &mut Tx<'_>,
    actor: &AuthenticatedUser,
    command: &str,
    fingerprint: &[u8],
    receipt: &CallReceipt,
) -> Result<(), CommandError> {
    sqlx::query(
        "INSERT INTO rtc_call_commands \
         (user_id, command_id, session_id, request_fingerprint, call_id, call_version) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(actor.user_id)
    .bind(command)
    .bind(actor.session_id)
    .bind(fingerprint)
    .bind(receipt.call_id)
    .bind(receipt.version)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn room_lock(tx: &mut Tx<'_>, room: SnowflakeId) -> Result<Room, CommandError> {
    let room = sqlx::query_as::<_, Room>(
        "SELECT type AS kind, status FROM rooms WHERE id = $1 FOR UPDATE",
    )
    .bind(room)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(CommandError::NotFound)?;
    if room.status != "active" {
        return Err(CommandError::Forbidden);
    }
    Ok(room)
}

async fn room_member(
    tx: &mut Tx<'_>,
    room: SnowflakeId,
    user: SnowflakeId,
) -> Result<RoomMember, CommandError> {
    sqlx::query_as::<_, RoomMember>(
        "SELECT user_id, membership_epoch, role FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room)
    .bind(user)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(CommandError::Forbidden)
}

async fn direct_peer(
    tx: &mut Tx<'_>,
    room: SnowflakeId,
    user: SnowflakeId,
    require_relationship: bool,
) -> Result<SnowflakeId, CommandError> {
    let (low, high) = sqlx::query_as::<_, (SnowflakeId, SnowflakeId)>(
        "SELECT user_low, user_high FROM room_pairs WHERE room_id = $1",
    )
    .bind(room)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(CommandError::Forbidden)?;
    let peer = if user == low {
        high
    } else if user == high {
        low
    } else {
        return Err(CommandError::Forbidden);
    };
    lock_contact_pair(tx, low, high).await?;
    if require_relationship {
        if !friendship_exists(tx, low, high).await? || block_exists(tx, low, high).await? {
            return Err(CommandError::Forbidden);
        }
        room_member(tx, room, peer).await?;
    }
    Ok(peer)
}

async fn retain_slot(
    tx: &mut Tx<'_>,
    call: SnowflakeId,
    user: SnowflakeId,
) -> Result<(), CommandError> {
    let inserted = sqlx::query("INSERT INTO rtc_user_slots (user_id, call_id) VALUES ($1, $2) ON CONFLICT (user_id) DO NOTHING")
        .bind(user).bind(call).execute(&mut **tx).await?;
    if inserted.rows_affected() != 1 {
        return Err(CommandError::Busy);
    }
    Ok(())
}

async fn finish_call(
    tx: &mut Tx<'_>,
    call: SnowflakeId,
    reason: &str,
) -> Result<i64, CommandError> {
    let version = sqlx::query_scalar(
        "WITH ended AS ( \
             UPDATE rtc_calls SET state = 'ended', ended_at = clock_timestamp(), end_reason = $2, version = version + 1 \
             WHERE id = $1 AND state <> 'ended' RETURNING id, version \
         ), summary AS ( \
             INSERT INTO rtc_call_summaries (call_id) SELECT id FROM ended RETURNING call_id \
         ) SELECT ended.version FROM ended JOIN summary ON summary.call_id = ended.id",
    )
    .bind(call)
    .bind(reason)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE rtc_call_members \
         SET state = CASE WHEN state = 'invited' THEN 'missed' ELSE 'left' END \
         WHERE call_id = $1 AND state IN ('invited', 'joining', 'joined')",
    )
    .bind(call)
    .execute(&mut **tx)
    .await?;
    sqlx::query("DELETE FROM rtc_user_slots WHERE call_id = $1")
        .bind(call)
        .execute(&mut **tx)
        .await?;
    Ok(version)
}

async fn expire_call(
    tx: &mut Tx<'_>,
    ids: &IdGenerator,
    room: SnowflakeId,
    call: SnowflakeId,
) -> Result<bool, CommandError> {
    let reason: Option<String> = sqlx::query_scalar(
        "SELECT CASE \
         WHEN r.status <> 'active' THEN 'room_disbanded' \
         WHEN c.state = 'ringing' AND c.ring_deadline <= clock_timestamp() THEN 'missed' \
         WHEN c.state IN ('joining', 'active') AND (NOT EXISTS ( \
           SELECT 1 FROM rtc_call_members m WHERE m.call_id = c.id AND m.state IN ('joining', 'joined') \
           AND (m.media_deadline IS NULL OR m.media_deadline > statement_timestamp()) \
         ) OR (r.type = 'direct' AND EXISTS (SELECT 1 FROM rtc_call_members m WHERE m.call_id = c.id \
           AND m.state IN ('joining', 'joined') AND m.media_deadline <= statement_timestamp()))) \
         THEN 'media_timeout' END FROM rtc_calls c JOIN rooms r ON r.id = c.room_id \
         WHERE c.id = $1 AND c.state <> 'ended'",
    ).bind(call).fetch_optional(&mut **tx).await?.flatten();
    if let Some(reason) = reason {
        let version = finish_call(tx, call, &reason).await?;
        enqueue_change(tx, ids, call, room, version).await?;
        return Ok(true);
    }
    Ok(false)
}

async fn live_room_call(
    tx: &mut Tx<'_>,
    room: SnowflakeId,
) -> Result<Option<SnowflakeId>, CommandError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM rtc_calls WHERE room_id = $1 AND state <> 'ended' FOR UPDATE",
    )
    .bind(room)
    .fetch_optional(&mut **tx)
    .await?)
}

pub(crate) async fn start_call(
    pool: &PgPool,
    issuer: Option<&MediaTokenIssuer>,
    ids: &IdGenerator,
    actor: &AuthenticatedUser,
    room_id: SnowflakeId,
    mut input: StartCall,
) -> Result<CallReceipt, CommandError> {
    if input.invite_user_ids.len() >= GROUP_CAPACITY
        || input.invite_user_ids.contains(&actor.user_id)
    {
        return Err(CommandError::Invalid);
    }
    input.invite_user_ids.sort_unstable();
    if input
        .invite_user_ids
        .windows(2)
        .any(|pair| pair[0] == pair[1])
    {
        return Err(CommandError::Invalid);
    }
    let fingerprint = digest(
        json!({"op": "start", "room": room_id, "session": actor.session_id,
        "kind": input.media_kind, "invites": input.invite_user_ids}),
    );
    let mut tx = pool.begin().await?;
    if let Some(receipt) = replay(&mut tx, actor, &input.command_id, &fingerprint).await? {
        tx.commit().await?;
        return Ok(receipt);
    }
    let room = room_lock(&mut tx, room_id).await?;
    let member = room_member(&mut tx, room_id, actor.user_id).await?;
    let direct = room.kind == "direct";
    if direct {
        if !input.invite_user_ids.is_empty() {
            return Err(CommandError::Invalid);
        }
        input
            .invite_user_ids
            .push(direct_peer(&mut tx, room_id, actor.user_id, true).await?);
    }
    let invited = sqlx::query_as::<_, RoomMember>(
        "SELECT user_id, membership_epoch, role FROM room_members \
         WHERE room_id = $1 AND user_id = ANY($2) AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(&input.invite_user_ids)
    .fetch_all(&mut *tx)
    .await?;
    if invited.len() != input.invite_user_ids.len() {
        return Err(CommandError::Forbidden);
    }
    if let Some(existing) = live_room_call(&mut tx, room_id).await? {
        if !expire_call(&mut tx, ids, room_id, existing).await? {
            return Err(CommandError::StateConflict);
        }
    }
    lock_media_placement(&mut tx).await?;
    let draining = draining_nodes(&mut *tx).await?;
    let media_node = issuer
        .and_then(|issuer| issuer.initial_node(room_id, &draining))
        .ok_or(CommandError::Unavailable)?;
    let call = next_id(ids)?;
    let state = if direct { "ringing" } else { "joining" };
    sqlx::query(
        "INSERT INTO rtc_calls (id, room_id, initiator_user_id, media_kind, state, media_node_id, room_generation, ring_deadline) \
         VALUES ($1, $2, $3, $4, $5, $6, 1, CASE WHEN $5 = 'ringing' \
           THEN clock_timestamp() + $7::int * interval '1 second' ELSE NULL END)",
    ).bind(call).bind(room_id).bind(actor.user_id).bind(input.media_kind.label()).bind(state)
        .bind(media_node).bind(RING_SECONDS).execute(&mut *tx).await?;
    retain_slot(&mut tx, call, actor.user_id).await?;
    sqlx::query(
        "INSERT INTO rtc_call_members (call_id, user_id, membership_epoch, state, participant_id, seat_generation, session_id, device_id, platform, media_deadline) \
         VALUES ($1, $2, $3, 'joining', $4, 1, $5, $6, $7, clock_timestamp() + $8::int * interval '1 second')",
    )
    .bind(call).bind(actor.user_id).bind(member.membership_epoch).bind(next_id(ids)?)
    .bind(actor.session_id).bind(actor.device_id).bind(&actor.platform)
    .bind(if direct { RING_SECONDS } else { JOIN_SECONDS }).execute(&mut *tx).await?;
    if !invited.is_empty() {
        let users: Vec<_> = invited.iter().map(|member| member.user_id).collect();
        let epochs: Vec<_> = invited
            .iter()
            .map(|member| member.membership_epoch)
            .collect();
        sqlx::query(
            "INSERT INTO rtc_call_members (call_id, user_id, membership_epoch, state) \
             SELECT $1, user_id, epoch, 'invited' FROM unnest($2::bigint[], $3::bigint[]) AS invited(user_id, epoch)",
        ).bind(call).bind(&users).bind(&epochs).execute(&mut *tx).await?;
    }
    let receipt = CallReceipt {
        call_id: call,
        version: 1,
    };
    record(&mut tx, actor, &input.command_id, &fingerprint, &receipt).await?;
    enqueue_change(&mut tx, ids, call, room_id, receipt.version).await?;
    tx.commit().await?;
    Ok(receipt)
}

pub(crate) async fn act_on_call(
    pool: &PgPool,
    ids: &IdGenerator,
    actor: &AuthenticatedUser,
    call_id: SnowflakeId,
    action: CallAction,
    input: SeatCommand,
) -> Result<CallReceipt, CommandError> {
    let fingerprint = digest(json!({"op": action, "call": call_id, "session": actor.session_id}));
    let mut tx = pool.begin().await?;
    if let Some(receipt) = replay(&mut tx, actor, &input.command_id, &fingerprint).await? {
        tx.commit().await?;
        return Ok(receipt);
    }
    let room_id: SnowflakeId = sqlx::query_scalar("SELECT room_id FROM rtc_calls WHERE id = $1")
        .bind(call_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(CommandError::NotFound)?;
    let room = room_lock(&mut tx, room_id).await?;
    let member = room_member(&mut tx, room_id, actor.user_id).await?;
    let direct = room.kind == "direct";
    if direct {
        direct_peer(
            &mut tx,
            room_id,
            actor.user_id,
            action == CallAction::Accept,
        )
        .await?;
    }
    let call = sqlx::query_as::<_, Call>(
        "SELECT id, state, initiator_user_id FROM rtc_calls WHERE id = $1 AND room_id = $2 FOR UPDATE",
    ).bind(call_id).bind(room_id).fetch_optional(&mut *tx).await?.ok_or(CommandError::NotFound)?;
    let seat = sqlx::query_as::<_, Seat>(
        "SELECT state, session_id, device_id FROM rtc_call_members \
         WHERE call_id = $1 AND user_id = $2 AND membership_epoch = $3",
    )
    .bind(call_id)
    .bind(actor.user_id)
    .bind(member.membership_epoch)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CommandError::Forbidden)?;
    if call.state == "ended" {
        return Err(CommandError::StateConflict);
    }
    if expire_call(&mut tx, ids, room_id, call_id).await? {
        tx.commit().await?;
        return Err(CommandError::StateConflict);
    }

    let version = match action {
        CallAction::Accept => accept_seat(&mut tx, ids, actor, &call, &seat, direct).await?,
        CallAction::Decline => {
            if seat.state != "invited" || (direct && call.state != "ringing") {
                return Err(CommandError::StateConflict);
            }
            set_seat_state(&mut tx, call.id, actor.user_id, "declined").await?;
            if direct {
                finish_call(&mut tx, call.id, "declined").await?
            } else {
                touch_call(&mut tx, call.id).await?
            }
        }
        CallAction::Cancel => {
            if call.initiator_user_id != actor.user_id || !seat.bound_to(actor) {
                return Err(CommandError::Forbidden);
            }
            if !direct || call.state != "ringing" {
                return Err(CommandError::StateConflict);
            }
            finish_call(&mut tx, call.id, "cancelled").await?
        }
        CallAction::Leave | CallAction::End => {
            if !seat.accepted() || !seat.bound_to(actor) {
                return Err(CommandError::Forbidden);
            }
            if call.state == "ringing" {
                return Err(CommandError::StateConflict);
            }
            if action == CallAction::End {
                if !direct
                    && call.initiator_user_id != actor.user_id
                    && !matches!(member.role.as_str(), "owner" | "admin")
                {
                    return Err(CommandError::Forbidden);
                }
                finish_call(&mut tx, call.id, "finished").await?
            } else if direct {
                finish_call(&mut tx, call.id, "left").await?
            } else {
                set_seat_state(&mut tx, call.id, actor.user_id, "left").await?;
                sqlx::query("DELETE FROM rtc_user_slots WHERE user_id = $1 AND call_id = $2")
                    .bind(actor.user_id)
                    .bind(call.id)
                    .execute(&mut *tx)
                    .await?;
                if accepted_count(&mut tx, call.id).await? == 0 {
                    finish_call(&mut tx, call.id, "all_left").await?
                } else {
                    touch_call(&mut tx, call.id).await?
                }
            }
        }
    };
    let receipt = CallReceipt { call_id, version };
    record(&mut tx, actor, &input.command_id, &fingerprint, &receipt).await?;
    enqueue_change(&mut tx, ids, call_id, room_id, version).await?;
    tx.commit().await?;
    Ok(receipt)
}

async fn accept_seat(
    tx: &mut Tx<'_>,
    ids: &IdGenerator,
    actor: &AuthenticatedUser,
    call: &Call,
    seat: &Seat,
    direct: bool,
) -> Result<i64, CommandError> {
    if seat.state != "invited"
        || (direct && call.state != "ringing")
        || (!direct && !matches!(call.state.as_str(), "joining" | "active"))
    {
        return Err(CommandError::StateConflict);
    }
    if !direct && accepted_count(tx, call.id).await? >= GROUP_CAPACITY as i64 {
        return Err(CommandError::Capacity);
    }
    retain_slot(tx, call.id, actor.user_id).await?;
    sqlx::query(
        "UPDATE rtc_call_members SET state = 'joining', participant_id = $3, seat_generation = seat_generation + 1, \
         session_id = $4, device_id = $5, platform = $6, media_deadline = clock_timestamp() + $7::int * interval '1 second' \
         WHERE call_id = $1 AND user_id = $2 AND state = 'invited'",
    )
    .bind(call.id).bind(actor.user_id).bind(next_id(ids)?).bind(actor.session_id)
    .bind(actor.device_id).bind(&actor.platform).bind(JOIN_SECONDS).execute(&mut **tx).await?;
    if direct {
        sqlx::query(
            "UPDATE rtc_call_members SET media_deadline = clock_timestamp() + $3::int * interval '1 second' \
             WHERE call_id = $1 AND user_id = $2 AND state = 'joining'",
        ).bind(call.id).bind(call.initiator_user_id).bind(JOIN_SECONDS).execute(&mut **tx).await?;
        return Ok(sqlx::query_scalar(
            "UPDATE rtc_calls SET state = 'joining', version = version + 1 WHERE id = $1 RETURNING version",
        ).bind(call.id).fetch_one(&mut **tx).await?);
    }
    touch_call(tx, call.id).await
}

async fn accepted_count(tx: &mut Tx<'_>, call: SnowflakeId) -> Result<i64, CommandError> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM rtc_call_members WHERE call_id = $1 AND state IN ('joining', 'joined')")
        .bind(call).fetch_one(&mut **tx).await?)
}

async fn set_seat_state(
    tx: &mut Tx<'_>,
    call: SnowflakeId,
    user: SnowflakeId,
    state: &str,
) -> Result<(), CommandError> {
    sqlx::query("UPDATE rtc_call_members SET state = $3 WHERE call_id = $1 AND user_id = $2")
        .bind(call)
        .bind(user)
        .bind(state)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn touch_call(tx: &mut Tx<'_>, call: SnowflakeId) -> Result<i64, CommandError> {
    Ok(sqlx::query_scalar(
        "UPDATE rtc_calls SET version = version + 1 WHERE id = $1 RETURNING version",
    )
    .bind(call)
    .fetch_one(&mut **tx)
    .await?)
}

pub(crate) async fn expire_calls(pool: PgPool, ids: &IdGenerator, stop: CancellationToken) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut receipts = tokio::time::interval(Duration::from_secs(30));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    receipts.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = receipts.tick() => {
                let result = tokio::select! {
                    _ = stop.cancelled() => return,
                    result = crate::rtc_media_events::prune_receipts(&pool) => result,
                };
                if let Err(error) = result {
                    let sqlstate = error.as_database_error().and_then(|error| error.code());
                    tracing::warn!(code = "rtc_media_event_prune_failed", sqlstate = sqlstate.as_deref());
                }
            }
            _ = tick.tick() => {
                let result = tokio::select! {
                    _ = stop.cancelled() => return,
                    result = sweep(&pool, ids) => result,
                };
                if result.is_err() {
                    tracing::warn!(code = "rtc_expiry_sweep_failed");
                }
            }
        }
    }
}

async fn sweep(pool: &PgPool, ids: &IdGenerator) -> Result<(), CommandError> {
    let candidates: Vec<(SnowflakeId, SnowflakeId)> = sqlx::query_as(
        "SELECT c.id, c.room_id FROM rtc_calls c JOIN rooms r ON r.id = c.room_id \
         WHERE c.state <> 'ended' AND (r.status <> 'active' \
            OR (c.state = 'ringing' AND c.ring_deadline <= clock_timestamp()) \
            OR (c.state IN ('joining', 'active') AND EXISTS (SELECT 1 FROM rtc_call_members m \
                WHERE m.call_id = c.id AND m.state IN ('joining', 'joined') AND m.media_deadline <= statement_timestamp()))) \
         ORDER BY c.created_at, c.id LIMIT $1",
    ).bind(SWEEP_BATCH).fetch_all(pool).await?;
    for (call, room) in candidates {
        let mut tx = pool.begin().await?;
        let locked = sqlx::query_scalar::<_, SnowflakeId>(
            "SELECT id FROM rooms WHERE id = $1 FOR UPDATE SKIP LOCKED",
        )
        .bind(room)
        .fetch_optional(&mut *tx)
        .await?;
        if locked.is_some()
            && live_room_call(&mut tx, room).await? == Some(call)
            && !expire_call(&mut tx, ids, room, call).await?
        {
            if let Some(version) = expire_group_seats(&mut tx, call).await? {
                enqueue_change(&mut tx, ids, call, room, version).await?;
            }
        }
        tx.commit().await?;
    }
    Ok(())
}

async fn expire_group_seats(
    tx: &mut Tx<'_>,
    call: SnowflakeId,
) -> Result<Option<i64>, CommandError> {
    let expired: Vec<SnowflakeId> = sqlx::query_scalar(
        "UPDATE rtc_call_members m SET state = 'left' FROM rtc_calls c JOIN rooms r \
         ON r.id = c.room_id AND r.type = 'group' \
         WHERE m.call_id = $1 AND m.call_id = c.id AND m.state IN ('joining', 'joined') \
         AND m.media_deadline <= statement_timestamp() RETURNING m.user_id",
    )
    .bind(call)
    .fetch_all(&mut **tx)
    .await?;
    if !expired.is_empty() {
        sqlx::query("DELETE FROM rtc_user_slots WHERE call_id = $1 AND user_id = ANY($2)")
            .bind(call)
            .bind(&expired)
            .execute(&mut **tx)
            .await?;
        return touch_call(tx, call).await.map(Some);
    }
    Ok(None)
}
