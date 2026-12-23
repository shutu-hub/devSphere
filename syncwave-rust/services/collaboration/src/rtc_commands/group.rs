use super::{
    digest, expire_call, record, replay, room_lock, room_member, touch_call, Call, CallReceipt,
    CommandError, Tx, GROUP_CAPACITY,
};
use crate::{
    identity::AuthenticatedUser, rtc_outbox::enqueue_change, service::ServiceError,
    sync::begin_read_snapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use syncwave_platform::id::{IdGenerator, SnowflakeId};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InviteCallMembers {
    pub command_id: String,
    pub invite_user_ids: Vec<SnowflakeId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveCallMember {
    pub command_id: String,
    pub user_id: SnowflakeId,
}

#[derive(Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub(crate) enum GroupCallChange {
    Invite { users: Vec<SnowflakeId> },
    Remove { user_id: SnowflakeId },
}

fn can_manage(initiator: SnowflakeId, user: SnowflakeId, role: &str) -> bool {
    initiator == user || matches!(role, "owner" | "admin")
}

pub(crate) async fn change_group_call(
    pool: &PgPool,
    ids: &IdGenerator,
    actor: &AuthenticatedUser,
    call_id: SnowflakeId,
    command_id: String,
    mut change: GroupCallChange,
) -> Result<CallReceipt, CommandError> {
    match &mut change {
        GroupCallChange::Invite { users } => {
            if users.is_empty() || users.len() >= GROUP_CAPACITY || users.contains(&actor.user_id) {
                return Err(CommandError::Invalid);
            }
            users.sort_unstable();
            if users.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(CommandError::Invalid);
            }
        }
        GroupCallChange::Remove { user_id } if *user_id == actor.user_id => {
            return Err(CommandError::Invalid)
        }
        GroupCallChange::Remove { .. } => {}
    }
    let fingerprint = digest(
        json!({"op": "group_call", "call": call_id, "session": actor.session_id, "change": change}),
    );
    let mut tx = pool.begin().await?;
    if let Some(receipt) = replay(&mut tx, actor, &command_id, &fingerprint).await? {
        tx.commit().await?;
        return Ok(receipt);
    }
    let room_id: SnowflakeId = sqlx::query_scalar("SELECT room_id FROM rtc_calls WHERE id=$1")
        .bind(call_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(CommandError::NotFound)?;
    let room = room_lock(&mut tx, room_id).await?;
    if room.kind != "group" {
        return Err(CommandError::Forbidden);
    }
    let member = room_member(&mut tx, room_id, actor.user_id).await?;
    let call = sqlx::query_as::<_, Call>(
        "SELECT id,state,initiator_user_id FROM rtc_calls WHERE id=$1 AND room_id=$2 FOR UPDATE",
    )
    .bind(call_id)
    .bind(room_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CommandError::NotFound)?;
    if !can_manage(call.initiator_user_id, actor.user_id, &member.role) {
        return Err(CommandError::Forbidden);
    }
    if !matches!(call.state.as_str(), "joining" | "active") {
        return Err(CommandError::StateConflict);
    }
    if expire_call(&mut tx, ids, room_id, call_id).await? {
        tx.commit().await?;
        return Err(CommandError::StateConflict);
    }
    let bound: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM rtc_call_members m JOIN rtc_user_slots s ON s.call_id=m.call_id AND s.user_id=m.user_id
          WHERE m.call_id=$1 AND m.user_id=$2 AND m.membership_epoch=$3 AND m.session_id=$4 AND m.device_id=$5
            AND m.state IN ('joining','joined') AND (m.media_deadline IS NULL OR m.media_deadline > statement_timestamp()))",
    ).bind(call_id).bind(actor.user_id).bind(member.membership_epoch).bind(actor.session_id).bind(actor.device_id)
        .fetch_one(&mut *tx).await?;
    if !bound {
        return Err(CommandError::Forbidden);
    }
    match change {
        GroupCallChange::Invite { users } => {
            invite_users(&mut tx, room_id, call_id, &users).await?
        }
        GroupCallChange::Remove { user_id } => {
            remove_user(&mut tx, room_id, call_id, user_id).await?
        }
    }
    let version = touch_call(&mut tx, call_id).await?;
    let receipt = CallReceipt { call_id, version };
    record(&mut tx, actor, &command_id, &fingerprint, &receipt).await?;
    enqueue_change(&mut tx, ids, call_id, room_id, version).await?;
    tx.commit().await?;
    Ok(receipt)
}

// Current roster predicate shared by the admission budget and public roster view.
const LIVE_ROSTER: &str = "m.state IN ('invited','joining','joined')
  AND (m.state='invited' OR ((m.media_deadline IS NULL OR m.media_deadline > statement_timestamp())
    AND EXISTS(SELECT 1 FROM rtc_user_slots slot WHERE slot.user_id=m.user_id AND slot.call_id=m.call_id)))";

async fn invite_users(
    tx: &mut Tx<'_>,
    room: SnowflakeId,
    call: SnowflakeId,
    users: &[SnowflakeId],
) -> Result<(), CommandError> {
    let roster = sqlx::query(&format!(
        "SELECT m.user_id FROM rtc_call_members m JOIN room_members rm ON rm.user_id=m.user_id
          AND rm.room_id=$1 AND rm.membership_epoch=m.membership_epoch AND rm.left_at IS NULL
         WHERE m.call_id=$2 AND ({LIVE_ROSTER})",
    ))
    .bind(room)
    .bind(call)
    .fetch_all(&mut **tx)
    .await?;
    if roster.len() + users.len() > GROUP_CAPACITY {
        return Err(CommandError::Capacity);
    }

    let changed = sqlx::query(
        "INSERT INTO rtc_call_members (call_id,user_id,membership_epoch,state)
         SELECT $1,user_id,membership_epoch,'invited' FROM room_members
          WHERE room_id=$2 AND user_id=ANY($3) AND left_at IS NULL
         ON CONFLICT (call_id,user_id) DO UPDATE
           SET membership_epoch=EXCLUDED.membership_epoch,state='invited',media_deadline=NULL,
               provider_sid=NULL,provider_joined_at_ms=NULL
           WHERE rtc_call_members.membership_epoch <> EXCLUDED.membership_epoch
              OR rtc_call_members.state IN ('left','declined','missed','revoked')",
    )
    .bind(call)
    .bind(room)
    .bind(users)
    .execute(&mut **tx)
    .await?;
    if changed.rows_affected() != users.len() as u64 {
        return Err(CommandError::StateConflict);
    }

    // A previous room epoch may still have a slot for this call, but an invite must not own it.
    sqlx::query("DELETE FROM rtc_user_slots WHERE call_id=$1 AND user_id=ANY($2)")
        .bind(call)
        .bind(users)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn remove_user(
    tx: &mut Tx<'_>,
    room: SnowflakeId,
    call: SnowflakeId,
    user: SnowflakeId,
) -> Result<(), CommandError> {
    let changed = sqlx::query(
        "UPDATE rtc_call_members m SET state='revoked', media_deadline=NULL
          WHERE m.call_id=$1 AND m.user_id=$2 AND m.state IN ('invited','joining','joined')
            AND EXISTS(SELECT 1 FROM room_members rm WHERE rm.room_id=$3 AND rm.user_id=m.user_id
                       AND rm.membership_epoch=m.membership_epoch AND rm.left_at IS NULL)",
    )
    .bind(call)
    .bind(user)
    .bind(room)
    .execute(&mut **tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(CommandError::StateConflict);
    }
    sqlx::query("DELETE FROM rtc_user_slots WHERE call_id=$1 AND user_id=$2")
        .bind(call)
        .bind(user)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct ParticipantItem {
    user_id: SnowflakeId,
    state: String,
}

#[derive(Serialize)]
pub(crate) struct CallParticipants {
    can_manage: bool,
    items: Vec<ParticipantItem>,
}

pub(crate) async fn group_call_participants(
    pool: &PgPool,
    actor: &AuthenticatedUser,
    call: SnowflakeId,
) -> Result<CallParticipants, ServiceError> {
    let mut tx = begin_read_snapshot(pool).await?;
    let (room, initiator, role): (SnowflakeId, SnowflakeId, String) = sqlx::query_as(
        "SELECT c.room_id,c.initiator_user_id,rm.role FROM rtc_calls c
           JOIN rooms r ON r.id=c.room_id AND r.type='group' AND r.status='active'
           JOIN rtc_call_members m ON m.call_id=c.id AND m.user_id=$2 AND m.state IN ('joining','joined')
           JOIN room_members rm ON rm.room_id=c.room_id AND rm.user_id=m.user_id AND rm.membership_epoch=m.membership_epoch AND rm.left_at IS NULL
           JOIN rtc_user_slots s ON s.user_id=m.user_id AND s.call_id=m.call_id
         WHERE c.id=$1 AND c.state IN ('joining','active') AND m.session_id=$3 AND m.device_id=$4
           AND (m.media_deadline IS NULL OR m.media_deadline > statement_timestamp())",
    ).bind(call).bind(actor.user_id).bind(actor.session_id).bind(actor.device_id)
        .fetch_optional(&mut *tx).await?.ok_or(ServiceError::Forbidden)?;
    let items = sqlx::query_as::<_, ParticipantItem>(&format!(
        "SELECT m.user_id,m.state FROM rtc_call_members m JOIN room_members rm ON rm.room_id=$1
           AND rm.user_id=m.user_id AND rm.left_at IS NULL AND rm.membership_epoch=m.membership_epoch
         WHERE m.call_id=$2 AND ({LIVE_ROSTER}) ORDER BY m.user_id",
    )).bind(room).bind(call).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(CallParticipants {
        can_manage: can_manage(initiator, actor.user_id, &role),
        items,
    })
}
