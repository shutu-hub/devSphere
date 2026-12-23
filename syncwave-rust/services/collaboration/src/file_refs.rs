use crate::content::{is_file_content_type, stored_file_id};
use crate::files::{FileGrantSigner, IssuedFileGrant};
use crate::message_store::{CachedMessage, MessageStore};
use crate::service::ServiceError;
use crate::sync::begin_read_snapshot;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::{HashMap, HashSet};
use syncwave_platform::id::SnowflakeId;

pub(crate) const MAX_FILE_GRANT_ITEMS: usize = 50;
pub(crate) const MAX_VERIFY_ITEMS: usize = 50;
const PURPOSE_MESSAGE: &str = "message";
const PURPOSE_ROOM_AVATAR: &str = "room_avatar";
const PURPOSE_STICKER_FAVORITE: &str = "sticker_favorite";

type FavoriteVerifyState = (i64, Option<DateTime<Utc>>);
type FavoriteVerifyMap = HashMap<(SnowflakeId, SnowflakeId), FavoriteVerifyState>;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileGrantsInput {
    pub items: Vec<FileGrantItemInput>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileGrantItemInput {
    pub file_id: SnowflakeId,
    pub context: FileGrantContext,
}

/// Explicit context kinds. Unknown fields and mixed/unknown kinds are rejected
/// as invalid requests.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileGrantContext {
    pub kind: String,
    #[serde(default)]
    pub message_id: Option<SnowflakeId>,
    #[serde(default)]
    pub room_id: Option<SnowflakeId>,
}

#[derive(Debug, Serialize)]
pub(crate) struct FileGrantsResponse {
    pub grants: Vec<IssuedFileGrant>,
}

enum ResolvedContext {
    Message(SnowflakeId),
    RoomAvatar(SnowflakeId),
    StickerFavorite,
}

impl FileGrantContext {
    fn resolve(&self) -> Result<ResolvedContext, ServiceError> {
        match self.kind.as_str() {
            "message" if self.room_id.is_none() => self
                .message_id
                .map(ResolvedContext::Message)
                .ok_or(ServiceError::InvalidRequest),
            "room_avatar" if self.message_id.is_none() => self
                .room_id
                .map(ResolvedContext::RoomAvatar)
                .ok_or(ServiceError::InvalidRequest),
            "sticker_favorite" if self.message_id.is_none() && self.room_id.is_none() => {
                Ok(ResolvedContext::StickerFavorite)
            }
            _ => Err(ServiceError::InvalidRequest),
        }
    }
}

#[derive(sqlx::FromRow)]
struct MessageGrantFacts {
    id: SnowflakeId,
    room_seq: i64,
    content_type: String,
    content: String,
    recalled_at: Option<DateTime<Utc>>,
    room_status: String,
    is_member: bool,
    visible_after: Option<i64>,
    user_deleted: bool,
}

#[derive(sqlx::FromRow)]
struct MessageRoomMemberFacts {
    id: SnowflakeId,
    room_status: String,
    is_member: bool,
    visible_after: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct RoomAvatarFacts {
    id: SnowflakeId,
    kind: String,
    status: String,
    avatar_file_id: Option<SnowflakeId>,
    is_member: bool,
}

async fn load_message_grant_facts(
    tx: &mut Transaction<'_, Postgres>,
    ids: &[SnowflakeId],
    user_id: SnowflakeId,
) -> Result<HashMap<SnowflakeId, MessageGrantFacts>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query_as::<_, MessageGrantFacts>(
        "SELECT m.id, m.room_seq, m.content_type, m.content, m.recalled_at, \
                r.status AS room_status, (rm.user_id IS NOT NULL) AS is_member, \
                GREATEST(rm.join_seq, rm.min_seq) AS visible_after, \
                EXISTS ( \
                    SELECT 1 FROM message_user_deletions d \
                    WHERE d.user_id = $2 AND d.message_id = m.id \
                ) AS user_deleted \
         FROM messages m \
         JOIN rooms r ON r.id = m.room_id \
         LEFT JOIN room_members rm \
           ON rm.room_id = m.room_id AND rm.user_id = $2 AND rm.left_at IS NULL \
         WHERE m.id = ANY($1::bigint[])",
    )
    .bind(ids)
    .bind(user_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

async fn load_message_room_facts(
    tx: &mut Transaction<'_, Postgres>,
    room_ids: &[SnowflakeId],
    user_id: SnowflakeId,
) -> Result<HashMap<SnowflakeId, MessageRoomMemberFacts>, sqlx::Error> {
    if room_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query_as::<_, MessageRoomMemberFacts>(
        "SELECT r.id, r.status AS room_status, \
                (rm.user_id IS NOT NULL) AS is_member, GREATEST(rm.join_seq, rm.min_seq) AS visible_after \
         FROM rooms r \
         LEFT JOIN room_members rm \
           ON rm.room_id = r.id AND rm.user_id = $2 AND rm.left_at IS NULL \
         WHERE r.id = ANY($1::bigint[])",
    )
    .bind(room_ids)
    .bind(user_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

async fn load_room_avatar_facts(
    tx: &mut Transaction<'_, Postgres>,
    ids: &[SnowflakeId],
    user_id: SnowflakeId,
) -> Result<HashMap<SnowflakeId, RoomAvatarFacts>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query_as::<_, RoomAvatarFacts>(
        "SELECT r.id, r.type AS kind, r.status, r.avatar_file_id, \
                (rm.user_id IS NOT NULL) AS is_member \
         FROM rooms r \
         LEFT JOIN room_members rm \
           ON rm.room_id = r.id AND rm.user_id = $2 AND rm.left_at IS NULL \
         WHERE r.id = ANY($1::bigint[])",
    )
    .bind(ids)
    .bind(user_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

/// Issues short-lived file-level read grants from current database facts only.
/// Rejected items are omitted without any existence/error detail; Files is not
/// called and no grant is logged. The context (message/room avatar) is checked
/// here; the signed grant carries only file-level claims.
pub(crate) async fn issue_file_grants(
    pool: &PgPool,
    signer: &FileGrantSigner,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    session_id: SnowflakeId,
    input: FileGrantsInput,
) -> Result<FileGrantsResponse, ServiceError> {
    if input.items.len() > MAX_FILE_GRANT_ITEMS {
        return Err(ServiceError::InvalidRequest);
    }
    let mut message_ids: Vec<SnowflakeId> = Vec::new();
    let mut room_ids: Vec<SnowflakeId> = Vec::new();
    let mut favorite_ids: Vec<SnowflakeId> = Vec::new();
    let mut resolved = Vec::with_capacity(input.items.len());
    for item in &input.items {
        match item.context.resolve()? {
            ResolvedContext::Message(message_id) => {
                if !message_ids.contains(&message_id) {
                    message_ids.push(message_id);
                }
                resolved.push(ResolvedContext::Message(message_id));
            }
            ResolvedContext::RoomAvatar(room_id) => {
                if !room_ids.contains(&room_id) {
                    room_ids.push(room_id);
                }
                resolved.push(ResolvedContext::RoomAvatar(room_id));
            }
            ResolvedContext::StickerFavorite => {
                if !favorite_ids.contains(&item.file_id) {
                    favorite_ids.push(item.file_id);
                }
                resolved.push(ResolvedContext::StickerFavorite);
            }
        }
    }
    if input.items.is_empty() {
        return Ok(FileGrantsResponse { grants: Vec::new() });
    }

    // Capture pending cache entries before opening the PostgreSQL snapshot.
    // If a message transitions from cache to PostgreSQL in between, the later
    // snapshot sees the durable row instead of the two sources both missing
    // it. Persisted-only requests must not depend on Redis; the lookup error
    // is surfaced only when an id is absent from PostgreSQL.
    let pending_lookup = message_store.cached_messages_by_ids(&message_ids).await;
    let mut tx = begin_read_snapshot(pool).await?;
    let mut messages = load_message_grant_facts(&mut tx, &message_ids, user_id).await?;
    let missing_message_ids: Vec<SnowflakeId> = message_ids
        .iter()
        .copied()
        .filter(|message_id| !messages.contains_key(message_id))
        .collect();
    if !missing_message_ids.is_empty() {
        let pending = pending_lookup.map_err(|_| ServiceError::MessageStateUnavailable)?;
        let mut pending_rooms: Vec<SnowflakeId> = Vec::new();
        for message_id in &missing_message_ids {
            if let Some(message) = pending.get(message_id) {
                if !pending_rooms.contains(&message.room_id) {
                    pending_rooms.push(message.room_id);
                }
            }
        }
        let room_facts = load_message_room_facts(&mut tx, &pending_rooms, user_id).await?;
        let mut unresolved: Vec<SnowflakeId> = Vec::new();
        for message_id in missing_message_ids {
            let Some(message) = pending.get(&message_id) else {
                unresolved.push(message_id);
                continue;
            };
            let Some(room) = room_facts.get(&message.room_id) else {
                unresolved.push(message_id);
                continue;
            };
            messages.insert(
                message_id,
                MessageGrantFacts {
                    id: message.id,
                    room_seq: message.room_seq,
                    content_type: message.content_type.clone(),
                    content: message.content.clone(),
                    recalled_at: message.recalled_at,
                    room_status: room.room_status.clone(),
                    is_member: room.is_member,
                    visible_after: room.visible_after,
                    user_deleted: false,
                },
            );
        }
        if !unresolved.is_empty() {
            let markers = message_store
                .accepted_markers(&unresolved)
                .await
                .map_err(|_| ServiceError::MessageStateUnavailable)?;
            if !markers.is_empty() {
                // Accepted but not yet sequenced/cached. The caller may retry;
                // do not report the message as absent.
                return Err(ServiceError::MessageStateUnavailable);
            }
        }
    }
    let rooms = load_room_avatar_facts(&mut tx, &room_ids, user_id).await?;
    let active_favorites: HashSet<SnowflakeId> =
        crate::stickers::active_favorite_file_ids(&mut tx, user_id, &favorite_ids)
            .await?
            .into_iter()
            .collect();
    tx.commit().await?;

    // One timestamp for every grant in this request; TTL is fixed at 30s.
    let now = Utc::now();
    let mut grants = Vec::new();
    for (item, context) in input.items.iter().zip(resolved.iter()) {
        let purpose = match context {
            ResolvedContext::Message(message_id) => {
                let Some(message) = messages.get(message_id) else {
                    continue;
                };
                if message.room_status != "active" {
                    continue;
                }
                if !message.is_member {
                    continue;
                }
                let Some(visible_after) = message.visible_after else {
                    continue;
                };
                if message.room_seq <= visible_after {
                    continue;
                }
                if message.recalled_at.is_some() {
                    continue;
                }
                if message.user_deleted {
                    continue;
                }
                if !is_file_content_type(&message.content_type) {
                    continue;
                }
                if stored_file_id(&message.content_type, &message.content) != Some(item.file_id) {
                    continue;
                }
                PURPOSE_MESSAGE
            }
            ResolvedContext::RoomAvatar(room_id) => {
                let Some(room) = rooms.get(room_id) else {
                    continue;
                };
                if room.status != "active" || room.kind != "group" || !room.is_member {
                    continue;
                }
                if room.avatar_file_id != Some(item.file_id) {
                    continue;
                }
                PURPOSE_ROOM_AVATAR
            }
            ResolvedContext::StickerFavorite => {
                // Only the current user's active favorite row grants this
                // context; source room/message/friendship state is irrelevant.
                if !active_favorites.contains(&item.file_id) {
                    continue;
                }
                PURPOSE_STICKER_FAVORITE
            }
        };
        let grant = signer
            .sign(user_id, session_id, item.file_id, purpose, now)
            .map_err(|_| ServiceError::Internal)?;
        grants.push(grant);
    }
    Ok(FileGrantsResponse { grants })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VerifyInput {
    pub items: Vec<VerifyInputItem>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VerifyInputItem {
    pub file_id: SnowflakeId,
    pub ref_type: String,
    pub ref_id: SnowflakeId,
    #[serde(default)]
    pub scope_id: Option<SnowflakeId>,
    pub ref_version: i64,
}

fn validate_verify_item(item: &VerifyInputItem) -> Result<(), ServiceError> {
    if item.ref_version <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    match item.ref_type.as_str() {
        "message" | "room_avatar" => {
            if item.scope_id.is_none() {
                return Err(ServiceError::InvalidRequest);
            }
        }
        "sticker_favorite" => {
            if item.scope_id.is_some() {
                return Err(ServiceError::InvalidRequest);
            }
        }
        _ => return Err(ServiceError::InvalidRequest),
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub(crate) struct VerifyResponse {
    pub items: Vec<VerifyResultItem>,
}

#[derive(Debug, Serialize)]
pub(crate) struct VerifyResultItem {
    pub file_id: SnowflakeId,
    pub ref_type: String,
    pub ref_id: SnowflakeId,
    pub active: bool,
    pub current_version: i64,
}

#[derive(sqlx::FromRow)]
struct VerifyMessageFacts {
    id: SnowflakeId,
    version: i32,
    recalled_at: Option<DateTime<Utc>>,
    content_type: String,
    content: String,
    room_status: String,
}

#[derive(sqlx::FromRow)]
struct VerifyRoomFacts {
    id: SnowflakeId,
    kind: String,
    status: String,
    avatar_file_id: Option<SnowflakeId>,
    profile_version: i64,
}

async fn load_verify_messages(
    tx: &mut Transaction<'_, Postgres>,
    ids: &[SnowflakeId],
) -> Result<HashMap<SnowflakeId, VerifyMessageFacts>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query_as::<_, VerifyMessageFacts>(
        "SELECT m.id, m.version, m.recalled_at, m.content_type, m.content, \
                r.status AS room_status \
         FROM messages m JOIN rooms r ON r.id = m.room_id \
         WHERE m.id = ANY($1::bigint[])",
    )
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

async fn load_verify_rooms(
    tx: &mut Transaction<'_, Postgres>,
    ids: &[SnowflakeId],
) -> Result<HashMap<SnowflakeId, VerifyRoomFacts>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query_as::<_, VerifyRoomFacts>(
        "SELECT id, type AS kind, status, avatar_file_id, profile_version \
         FROM rooms WHERE id = ANY($1::bigint[])",
    )
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

/// Minimal Files worker reconciliation read model for message, room_avatar and
/// sticker_favorite references; an unsupported type rejects the whole request
/// stably. Every requested item receives one result with no message content or
/// file metadata. Favorite active is true only when the row exists, is not
/// removed, and its current favorite_version equals the requested ref_version.
pub(crate) async fn verify_file_references(
    pool: &PgPool,
    message_store: &MessageStore,
    input: VerifyInput,
) -> Result<VerifyResponse, ServiceError> {
    if input.items.is_empty() || input.items.len() > MAX_VERIFY_ITEMS {
        return Err(ServiceError::InvalidRequest);
    }
    let mut message_ids: Vec<SnowflakeId> = Vec::new();
    let mut room_ids: Vec<SnowflakeId> = Vec::new();
    let mut favorite_pairs: Vec<(SnowflakeId, SnowflakeId)> = Vec::new();
    for item in &input.items {
        validate_verify_item(item)?;
        match item.ref_type.as_str() {
            "message" => {
                if !message_ids.contains(&item.ref_id) {
                    message_ids.push(item.ref_id);
                }
            }
            "room_avatar" => {
                if !room_ids.contains(&item.ref_id) {
                    room_ids.push(item.ref_id);
                }
            }
            "sticker_favorite" => {
                let pair = (item.ref_id, item.file_id);
                if !favorite_pairs.contains(&pair) {
                    favorite_pairs.push(pair);
                }
            }
            _ => return Err(ServiceError::InvalidRequest),
        }
    }

    let pending_lookup = message_store.cached_messages_by_ids(&message_ids).await;
    let mut tx = begin_read_snapshot(pool).await?;
    let messages = load_verify_messages(&mut tx, &message_ids).await?;
    let missing_message_ids: Vec<SnowflakeId> = message_ids
        .iter()
        .copied()
        .filter(|message_id| !messages.contains_key(message_id))
        .collect();
    let pending_messages: HashMap<SnowflakeId, CachedMessage> = if missing_message_ids.is_empty() {
        HashMap::new()
    } else {
        let pending = pending_lookup.map_err(|_| ServiceError::MessageStateUnavailable)?;
        let mut pending_messages = HashMap::new();
        let mut unresolved: Vec<SnowflakeId> = Vec::new();
        for message_id in missing_message_ids {
            if let Some(message) = pending.get(&message_id) {
                if !room_ids.contains(&message.room_id) {
                    room_ids.push(message.room_id);
                }
                pending_messages.insert(message_id, message.clone());
            } else {
                unresolved.push(message_id);
            }
        }
        if !unresolved.is_empty() {
            let markers = message_store
                .accepted_markers(&unresolved)
                .await
                .map_err(|_| ServiceError::MessageStateUnavailable)?;
            if !markers.is_empty() {
                // Never let the Files reconciler release a reference while an
                // accepted message may still be between queue accept and seq.
                return Err(ServiceError::MessageStateUnavailable);
            }
        }
        pending_messages
    };
    let rooms = load_verify_rooms(&mut tx, &room_ids).await?;
    let favorite_user_ids: Vec<SnowflakeId> = favorite_pairs.iter().map(|pair| pair.0).collect();
    let favorite_file_ids: Vec<SnowflakeId> = favorite_pairs.iter().map(|pair| pair.1).collect();
    let favorite_rows =
        crate::stickers::load_favorite_verify_rows(&mut tx, &favorite_user_ids, &favorite_file_ids)
            .await?;
    let favorites: FavoriteVerifyMap = favorite_rows
        .into_iter()
        .map(|row| {
            (
                (row.user_id, row.file_id),
                (row.favorite_version, row.removed_at),
            )
        })
        .collect();
    tx.commit().await?;

    let mut results = Vec::with_capacity(input.items.len());
    for item in &input.items {
        let (active, current_version) = match item.ref_type.as_str() {
            "message" => match messages.get(&item.ref_id) {
                Some(message) => {
                    let active = message.room_status == "active"
                        && message.recalled_at.is_none()
                        && is_file_content_type(&message.content_type)
                        && stored_file_id(&message.content_type, &message.content)
                            == Some(item.file_id);
                    (active, i64::from(message.version))
                }
                None => match pending_messages.get(&item.ref_id) {
                    Some(message) => {
                        let active = rooms
                            .get(&message.room_id)
                            .is_some_and(|room| room.status == "active")
                            && message.recalled_at.is_none()
                            && is_file_content_type(&message.content_type)
                            && stored_file_id(&message.content_type, &message.content)
                                == Some(item.file_id);
                        (active, i64::from(message.version))
                    }
                    None => (false, 0),
                },
            },
            "room_avatar" => match rooms.get(&item.ref_id) {
                Some(room) => {
                    let active = room.status == "active"
                        && room.kind == "group"
                        && room.avatar_file_id == Some(item.file_id);
                    (active, room.profile_version)
                }
                None => (false, 0),
            },
            "sticker_favorite" => match favorites.get(&(item.ref_id, item.file_id)) {
                Some((favorite_version, removed_at)) => {
                    let active = removed_at.is_none() && *favorite_version == item.ref_version;
                    (active, *favorite_version)
                }
                None => (false, 0),
            },
            _ => return Err(ServiceError::InvalidRequest),
        };
        results.push(VerifyResultItem {
            file_id: item.file_id,
            ref_type: item.ref_type.clone(),
            ref_id: item.ref_id,
            active,
            current_version,
        });
    }
    Ok(VerifyResponse { items: results })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_requests_are_strict() {
        let valid = r#"{"items":[{"file_id":"11","context":{"kind":"message","message_id":"21"}},{"file_id":"12","context":{"kind":"room_avatar","room_id":"22"}}]}"#;
        let parsed: FileGrantsInput = serde_json::from_str(valid).expect("valid grant request");
        assert_eq!(parsed.items.len(), 2);
        assert_eq!(parsed.items[0].context.kind, "message");
        assert_eq!(parsed.items[1].context.kind, "room_avatar");

        for invalid in [
            r#"{"items":[{"file_id":"11","context":{"kind":"message","message_id":"21"},"extra":1}]}"#,
            r#"{"items":[{"file_id":"11","context":{"kind":"message","message_id":"21","x":1}}]}"#,
            r#"{"items":[{"file_id":"11","context":{"kind":"message","message_id":21}}]}"#,
            r#"{"items":[{"file_id":11,"context":{"kind":"message","message_id":"21"}}]}"#,
            r#"{"items":[{"file_id":"11"}]}"#,
            r#"{"items":[],"extra":true}"#,
        ] {
            assert!(
                serde_json::from_str::<FileGrantsInput>(invalid).is_err(),
                "request must be rejected: {invalid}"
            );
        }
        // Unknown kind and mixed context fields deserialize as JSON but are
        // rejected by the service-level context validation (400 invalid_request).
        for invalid in [
            r#"{"items":[{"file_id":"11","context":{"kind":"message"}}]}"#,
            r#"{"items":[{"file_id":"11","context":{"kind":"message","message_id":"21","room_id":"22"}}]}"#,
            r#"{"items":[{"file_id":"11","context":{"kind":"room_avatar","message_id":"21"}}]}"#,
            r#"{"items":[{"file_id":"11","context":{"kind":"room_avatar"}}]}"#,
            r#"{"items":[{"file_id":"11","context":{"kind":"sticker_favorite","room_id":"22"}}]}"#,
            r#"{"items":[{"file_id":"11","context":{"kind":"sticker_favorite","message_id":"21"}}]}"#,
            r#"{"items":[{"file_id":"11","context":{"kind":"unknown"}}]}"#,
        ] {
            let parsed: FileGrantsInput =
                serde_json::from_str(invalid).unwrap_or_else(|_| panic!("JSON shape: {invalid}"));
            assert!(
                matches!(
                    parsed.items[0].context.resolve(),
                    Err(ServiceError::InvalidRequest)
                ),
                "context must be rejected: {invalid}"
            );
        }
        let parsed: FileGrantsInput = serde_json::from_str(
            r#"{"items":[{"file_id":"11","context":{"kind":"message","message_id":"21"}}]}"#,
        )
        .expect("valid context");
        assert!(matches!(
            parsed.items[0].context.resolve(),
            Ok(ResolvedContext::Message(_))
        ));
        let parsed: FileGrantsInput = serde_json::from_str(
            r#"{"items":[{"file_id":"11","context":{"kind":"sticker_favorite"}}]}"#,
        )
        .expect("valid favorite context");
        assert!(matches!(
            parsed.items[0].context.resolve(),
            Ok(ResolvedContext::StickerFavorite)
        ));
        let via_extra: FileGrantsInput = serde_json::from_str(
            r#"{"items":[{"file_id":"11","context":{"kind":"sticker_favorite","room_id":"22"}}]}"#,
        )
        .expect("JSON with extra context field");
        assert!(matches!(
            via_extra.items[0].context.resolve(),
            Err(ServiceError::InvalidRequest)
        ));
    }

    #[test]
    fn verify_requests_are_strict_and_counted() {
        let valid = r#"{"items":[{"file_id":"11","ref_type":"message","ref_id":"21","scope_id":"31","ref_version":1},{"file_id":"12","ref_type":"room_avatar","ref_id":"22","scope_id":"22","ref_version":2},{"file_id":"13","ref_type":"sticker_favorite","ref_id":"33","scope_id":null,"ref_version":4},{"file_id":"14","ref_type":"sticker_favorite","ref_id":"34","ref_version":5}]}"#;
        let parsed: VerifyInput = serde_json::from_str(valid).expect("valid verify request");
        assert_eq!(parsed.items.len(), 4);
        assert!(parsed.items[2].scope_id.is_none());
        assert!(parsed.items[3].scope_id.is_none());
        for invalid in [
            r#"{"items":[{"file_id":"11","ref_type":"message","ref_id":"21","scope_id":"31","ref_version":1,"extra":1}]}"#,
            r#"{"items":[{"file_id":"11","ref_type":"message","ref_id":"21","scope_id":"31"}]}"#,
            r#"{"items":[{"file_id":"11","ref_type":"sticker_favorite","ref_id":"33","scope_id":"33","ref_version":4,"extra":1}]}"#,
            r#"{"items":[],"extra":true}"#,
        ] {
            assert!(
                serde_json::from_str::<VerifyInput>(invalid).is_err(),
                "verify request must be rejected: {invalid}"
            );
        }
        assert!(validate_verify_item(&parsed.items[0]).is_ok());
        assert!(validate_verify_item(&parsed.items[1]).is_ok());
        assert!(validate_verify_item(&parsed.items[2]).is_ok());
        // Missing scope for message/room_avatar and non-null scope for
        // sticker_favorite are stable invalid requests at the service layer.
        let missing_scope: VerifyInput = serde_json::from_str(
            r#"{"items":[{"file_id":"11","ref_type":"message","ref_id":"21","ref_version":1}]}"#,
        )
        .expect("missing scope JSON");
        assert!(matches!(
            validate_verify_item(&missing_scope.items[0]),
            Err(ServiceError::InvalidRequest)
        ));
        let null_scope_message: VerifyInput = serde_json::from_str(
            r#"{"items":[{"file_id":"11","ref_type":"message","ref_id":"21","scope_id":null,"ref_version":1}]}"#,
        )
        .expect("null scope JSON");
        assert!(matches!(
            validate_verify_item(&null_scope_message.items[0]),
            Err(ServiceError::InvalidRequest)
        ));
        let scoped_favorite: VerifyInput = serde_json::from_str(
            r#"{"items":[{"file_id":"11","ref_type":"sticker_favorite","ref_id":"33","scope_id":"33","ref_version":1}]}"#,
        )
        .expect("scoped favorite JSON");
        assert!(matches!(
            validate_verify_item(&scoped_favorite.items[0]),
            Err(ServiceError::InvalidRequest)
        ));
        let bad_version: VerifyInput = serde_json::from_str(
            r#"{"items":[{"file_id":"11","ref_type":"sticker_favorite","ref_id":"33","ref_version":0}]}"#,
        )
        .expect("zero version JSON");
        assert!(matches!(
            validate_verify_item(&bad_version.items[0]),
            Err(ServiceError::InvalidRequest)
        ));
        let unknown_type: VerifyInput = serde_json::from_str(
            r#"{"items":[{"file_id":"11","ref_type":"unknown","ref_id":"33","scope_id":null,"ref_version":1}]}"#,
        )
        .expect("unknown type JSON");
        assert!(matches!(
            validate_verify_item(&unknown_type.items[0]),
            Err(ServiceError::InvalidRequest)
        ));
    }
}
