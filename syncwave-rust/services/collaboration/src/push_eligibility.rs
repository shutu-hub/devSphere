//! Current-state authorization for Notifications offline-push intents.
//!
//! This is not a replay of the ACL snapshot in the intent. It reads current
//! room/member/message/blacklist facts and can distinguish an accepted message
//! that is still pending persistence from one that is already visible.

use crate::message_store::MessageStore;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::collections::HashSet;
use syncwave_platform::id::SnowflakeId;

const MAX_PUSH_ELIGIBILITY_ITEMS: usize = 200;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PushEligibilityRequest {
    pub items: Vec<PushEligibilityItem>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PushEligibilityItem {
    pub intent_id: SnowflakeId,
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub target_user_id: SnowflakeId,
}

#[derive(Debug, Serialize)]
pub(crate) struct PushEligibilityResponse {
    pub items: Vec<PushEligibilityResult>,
}

#[derive(Debug, Serialize)]
pub(crate) struct PushEligibilityResult {
    pub intent_id: SnowflakeId,
    pub status: &'static str,
    pub reason: &'static str,
}

pub(crate) enum PushEligibilityError {
    StateUnavailable,
}

pub(crate) const FANOUT_PAGE_SIZE: usize = 100;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FanoutCandidatesRequest {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub room_acl_version: i64,
    pub after_user_id: Option<SnowflakeId>,
}

#[derive(Debug, Serialize)]
pub(crate) struct FanoutCandidatesResponse {
    pub user_ids: Vec<SnowflakeId>,
}

pub(crate) async fn fanout_candidates(
    pool: &PgPool,
    request: &FanoutCandidatesRequest,
) -> Result<Vec<SnowflakeId>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT member.user_id FROM messages AS message \
         JOIN rooms AS room ON room.id = message.room_id \
         JOIN room_members AS member ON member.room_id = room.id \
         WHERE message.id = $1 AND room.id = $2 AND message.room_seq = $3 \
           AND message.sender_id = $4 AND message.recalled_at IS NULL \
           AND message.options @> '{\"is_offline_push\":true,\"is_history\":true,\"is_persistent\":true}' \
           AND room.status = 'active' AND room.acl_version >= $5 \
           AND member.left_at IS NULL AND member.recv_msg_opt = 0 \
           AND member.user_id <> message.sender_id AND member.user_id > $6 \
           AND message.room_seq > GREATEST(member.join_seq, member.min_seq) \
           AND (NOT member.hidden OR message.room_seq > member.hidden_through_seq) \
           AND NOT EXISTS ( \
               SELECT 1 FROM message_user_deletions AS deleted \
               WHERE deleted.user_id = member.user_id AND deleted.message_id = message.id \
           ) \
           AND NOT EXISTS (SELECT 1 FROM user_blocks AS block \
               WHERE (block.owner_id = member.user_id AND block.blocked_id = message.sender_id) \
                  OR (block.owner_id = message.sender_id AND block.blocked_id = member.user_id)) \
         ORDER BY member.user_id LIMIT $7",
    )
    .bind(request.message_id)
    .bind(request.room_id)
    .bind(request.room_seq)
    .bind(request.sender_id)
    .bind(request.room_acl_version)
    .bind(request.after_user_id.map_or(0, SnowflakeId::get))
    .bind(FANOUT_PAGE_SIZE as i64)
    .fetch_all(pool)
    .await
}

pub(crate) fn validate_request(request: &PushEligibilityRequest) -> bool {
    if request.items.is_empty() || request.items.len() > MAX_PUSH_ELIGIBILITY_ITEMS {
        return false;
    }
    let mut seen = HashSet::with_capacity(request.items.len());
    request
        .items
        .iter()
        .all(|item| item.room_seq > 0 && seen.insert(item.intent_id))
}

struct PersistedMessage {
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    recalled_at: Option<DateTime<Utc>>,
}

impl PersistedMessage {
    fn is_visible_for(&self, item: &PushEligibilityItem) -> bool {
        self.room_id == item.room_id && self.room_seq == item.room_seq
    }
}

async fn load_message(
    pool: &PgPool,
    message_id: SnowflakeId,
) -> Result<Option<PersistedMessage>, sqlx::Error> {
    let row: Option<(SnowflakeId, i64, SnowflakeId, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT room_id, room_seq, sender_id, recalled_at FROM messages WHERE id = $1",
    )
    .bind(message_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(
        |(room_id, room_seq, sender_id, recalled_at)| PersistedMessage {
            room_id,
            room_seq,
            sender_id,
            recalled_at,
        },
    ))
}

fn result(
    item: &PushEligibilityItem,
    status: &'static str,
    reason: &'static str,
) -> PushEligibilityResult {
    PushEligibilityResult {
        intent_id: item.intent_id,
        status,
        reason,
    }
}

pub(crate) async fn push_eligibility(
    pool: &PgPool,
    message_store: &MessageStore,
    items: &[PushEligibilityItem],
) -> Result<Vec<PushEligibilityResult>, PushEligibilityError> {
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        let room: Option<String> = sqlx::query_scalar("SELECT status FROM rooms WHERE id = $1")
            .bind(item.room_id)
            .fetch_optional(pool)
            .await
            .map_err(|_| PushEligibilityError::StateUnavailable)?;
        let Some(room_status) = room else {
            results.push(result(item, "ineligible", "room_not_found"));
            continue;
        };
        if room_status != "active" {
            results.push(result(item, "ineligible", "room_inactive"));
            continue;
        }

        let member: Option<(i64, i64, bool, i64, i16)> = sqlx::query_as(
            "SELECT join_seq, min_seq, hidden, hidden_through_seq, recv_msg_opt \
             FROM room_members \
             WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
        )
        .bind(item.room_id)
        .bind(item.target_user_id)
        .fetch_optional(pool)
        .await
        .map_err(|_| PushEligibilityError::StateUnavailable)?;
        let Some((join_seq, min_seq, hidden, hidden_through_seq, recv_msg_opt)) = member else {
            results.push(result(item, "ineligible", "not_room_member"));
            continue;
        };
        if recv_msg_opt != 0 {
            results.push(result(item, "ineligible", "recv_opt_blocked"));
            continue;
        }
        if item.room_seq <= join_seq {
            results.push(result(item, "ineligible", "message_not_visible"));
            continue;
        }
        if item.room_seq <= min_seq {
            results.push(result(item, "ineligible", "conversation_cleared"));
            continue;
        }
        if hidden && item.room_seq <= hidden_through_seq {
            results.push(result(item, "ineligible", "conversation_hidden"));
            continue;
        }

        let mut message = load_message(pool, item.message_id)
            .await
            .map_err(|_| PushEligibilityError::StateUnavailable)?;
        if message.is_none() {
            let cached = message_store
                .cached_message_by_id(item.message_id)
                .await
                .map_err(|_| PushEligibilityError::StateUnavailable)?;
            if cached.is_some_and(|message| message.room_id == item.room_id) {
                results.push(result(item, "pending", "message_pending"));
                continue;
            }
            let accepted = message_store
                .accepted_marker(item.message_id)
                .await
                .map_err(|_| PushEligibilityError::StateUnavailable)?;
            if accepted.is_some_and(|marker| marker.room_id == item.room_id) {
                results.push(result(item, "pending", "message_pending"));
                continue;
            }
            if message_store
                .has_preparation(item.message_id)
                .await
                .map_err(|_| PushEligibilityError::StateUnavailable)?
            {
                results.push(result(item, "pending", "message_pending"));
                continue;
            }
            // Close the persist/marker-delete race before declaring the
            // message absent.
            message = load_message(pool, item.message_id)
                .await
                .map_err(|_| PushEligibilityError::StateUnavailable)?;
            if message.is_none() {
                results.push(result(item, "ineligible", "message_not_found"));
                continue;
            }
        }
        let message = message.expect("message was loaded above");
        if !message.is_visible_for(item) {
            results.push(result(item, "ineligible", "message_not_visible"));
            continue;
        }
        if message.recalled_at.is_some() {
            results.push(result(item, "ineligible", "message_recalled"));
            continue;
        }
        let user_deleted: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM message_user_deletions \
             WHERE user_id = $1 AND message_id = $2)",
        )
        .bind(item.target_user_id)
        .bind(item.message_id)
        .fetch_one(pool)
        .await
        .map_err(|_| PushEligibilityError::StateUnavailable)?;
        if user_deleted {
            results.push(result(item, "ineligible", "message_not_visible"));
            continue;
        }
        if message.sender_id == item.target_user_id {
            results.push(result(item, "ineligible", "self_target"));
            continue;
        }
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM user_blocks \
             WHERE (owner_id = $1 AND blocked_id = $2) \
                OR (owner_id = $2 AND blocked_id = $1))",
        )
        .bind(item.target_user_id)
        .bind(message.sender_id)
        .fetch_one(pool)
        .await
        .map_err(|_| PushEligibilityError::StateUnavailable)?;
        if blocked {
            results.push(result(item, "ineligible", "blocked"));
            continue;
        }
        results.push(result(item, "eligible", "eligible"));
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake")
    }

    fn item(intent: i64) -> PushEligibilityItem {
        PushEligibilityItem {
            intent_id: id(intent),
            message_id: id(1000),
            room_id: id(2000),
            room_seq: 3,
            target_user_id: id(3000),
        }
    }

    #[test]
    fn request_bounds_and_unique_intent_ids_are_enforced() {
        let empty = PushEligibilityRequest { items: Vec::new() };
        assert!(!validate_request(&empty));

        let mut duplicate = PushEligibilityRequest {
            items: vec![item(1), item(1)],
        };
        assert!(!validate_request(&duplicate));

        duplicate.items[1].intent_id = id(2);
        assert!(validate_request(&duplicate));

        let invalid_seq = PushEligibilityRequest {
            items: vec![PushEligibilityItem {
                room_seq: 0,
                ..item(3)
            }],
        };
        assert!(!validate_request(&invalid_seq));

        let over_limit = PushEligibilityRequest {
            items: (0..=MAX_PUSH_ELIGIBILITY_ITEMS as i64)
                .map(|index| item(10_000 + index))
                .collect(),
        };
        assert!(!validate_request(&over_limit));
    }
}
