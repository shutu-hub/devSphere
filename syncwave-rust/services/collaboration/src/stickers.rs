use crate::content::stored_file_id;
use crate::files::FilesClient;
use crate::message_store::MessageStore;
use crate::service::{add_outbox_event, file_reference_payload, ServiceError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use syncwave_platform::id::{IdGenerator, SnowflakeId};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AddStickerFavoriteInput {
    pub file_id: SnowflakeId,
    #[serde(default)]
    pub source_message_id: Option<SnowflakeId>,
}

#[derive(Debug, Serialize)]
pub(crate) struct StickerFavoriteResponse {
    pub file_id: SnowflakeId,
    pub saved_at: DateTime<Utc>,
}

#[derive(Debug, sqlx::FromRow)]
struct FavoriteRow {
    saved_at: DateTime<Utc>,
    removed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, sqlx::FromRow)]
pub(crate) struct FavoriteVerifyRow {
    pub user_id: SnowflakeId,
    pub file_id: SnowflakeId,
    pub favorite_version: i64,
    pub removed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, sqlx::FromRow)]
struct SourceMessageFacts {
    room_seq: i64,
    content_type: String,
    content: String,
    recalled_at: Option<DateTime<Utc>>,
    room_status: String,
    visible_after: Option<i64>,
    is_member: bool,
    user_deleted: bool,
}

/// Strictly monotonic favorite version source; the sequence is deliberately
/// read outside the local transaction / Files reserve so gaps on failure are
/// allowed while committed versions never go backwards.
async fn next_favorite_version(pool: &PgPool) -> Result<i64, ServiceError> {
    sqlx::query_scalar("SELECT nextval('user_sticker_favorite_version_seq')")
        .fetch_one(pool)
        .await
        .map_err(ServiceError::from)
}

async fn read_favorite(
    pool: &PgPool,
    user_id: SnowflakeId,
    file_id: SnowflakeId,
) -> Result<Option<FavoriteRow>, ServiceError> {
    sqlx::query_as::<_, FavoriteRow>(
        "SELECT saved_at, removed_at \
         FROM user_sticker_favorites WHERE user_id = $1 AND file_id = $2",
    )
    .bind(user_id)
    .bind(file_id)
    .fetch_optional(pool)
    .await
    .map_err(ServiceError::from)
}

async fn read_favorite_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    file_id: SnowflakeId,
) -> Result<Option<FavoriteRow>, sqlx::Error> {
    sqlx::query_as::<_, FavoriteRow>(
        "SELECT saved_at, removed_at \
         FROM user_sticker_favorites WHERE user_id = $1 AND file_id = $2",
    )
    .bind(user_id)
    .bind(file_id)
    .fetch_optional(&mut **tx)
    .await
}

/// Re-validation of the favorite inside the message send transaction. No
/// network call and no fallback to the owner basis.
pub(crate) async fn active_favorite_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    file_id: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM user_sticker_favorites \
         WHERE user_id = $1 AND file_id = $2 AND removed_at IS NULL)",
    )
    .bind(user_id)
    .bind(file_id)
    .fetch_one(&mut **tx)
    .await
}

/// Active favorite file ids for grants (current user only, independent of any
/// source room/message/friendship state).
pub(crate) async fn active_favorite_file_ids(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    file_ids: &[SnowflakeId],
) -> Result<Vec<SnowflakeId>, sqlx::Error> {
    if file_ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_scalar(
        "SELECT file_id FROM user_sticker_favorites \
         WHERE user_id = $1 AND removed_at IS NULL AND file_id = ANY($2::bigint[])",
    )
    .bind(user_id)
    .bind(file_ids)
    .fetch_all(&mut **tx)
    .await
}

/// Batch facts for the Files worker favorite reconcile verify path. The
/// `(user_ids[i], file_ids[i])` pairs are the requested favorite identities.
pub(crate) async fn load_favorite_verify_rows(
    tx: &mut Transaction<'_, Postgres>,
    user_ids: &[SnowflakeId],
    file_ids: &[SnowflakeId],
) -> Result<Vec<FavoriteVerifyRow>, sqlx::Error> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as::<_, FavoriteVerifyRow>(
        "SELECT f.user_id, f.file_id, f.favorite_version, f.removed_at \
         FROM user_sticker_favorites f \
         JOIN unnest($1::bigint[], $2::bigint[]) AS wanted(user_id, file_id) \
           ON f.user_id = wanted.user_id AND f.file_id = wanted.file_id",
    )
    .bind(user_ids)
    .bind(file_ids)
    .fetch_all(&mut **tx)
    .await
}

async fn source_message_visible(
    pool: &PgPool,
    message_store: &MessageStore,
    message_id: SnowflakeId,
    user_id: SnowflakeId,
    file_id: SnowflakeId,
) -> Result<bool, ServiceError> {
    let cached = message_store.cached_message_by_id(message_id).await;
    let row = sqlx::query_as::<_, SourceMessageFacts>(
        "SELECT m.room_seq, m.content_type, m.content, m.recalled_at, \
                r.status AS room_status, \
                GREATEST(rm.join_seq, rm.min_seq) AS visible_after, \
                (rm.user_id IS NOT NULL) AS is_member, \
                EXISTS ( \
                    SELECT 1 FROM message_user_deletions d \
                    WHERE d.user_id = $2 AND d.message_id = m.id \
                ) AS user_deleted \
         FROM messages m \
         JOIN rooms r ON r.id = m.room_id \
         LEFT JOIN room_members rm \
           ON rm.room_id = m.room_id AND rm.user_id = $2 AND rm.left_at IS NULL \
         WHERE m.id = $1",
    )
    .bind(message_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(ServiceError::from)?;
    if let Some(row) = row {
        return Ok(row.room_status == "active"
            && row.is_member
            && row
                .visible_after
                .is_some_and(|visible_after| row.room_seq > visible_after)
            && row.recalled_at.is_none()
            && !row.user_deleted
            && row.content_type == "sticker"
            && stored_file_id(&row.content_type, &row.content) == Some(file_id));
    }
    let message = match cached {
        Ok(Some(message)) => message,
        Ok(None) => {
            let marker = message_store
                .accepted_marker(message_id)
                .await
                .map_err(|_| ServiceError::MessageStateUnavailable)?;
            if marker.is_some() {
                return Err(ServiceError::MessageStateUnavailable);
            }
            return Ok(false);
        }
        Err(_) => return Err(ServiceError::MessageStateUnavailable),
    };
    let facts: Option<(String, bool, Option<i64>, bool)> = sqlx::query_as(
        "SELECT r.status, (rm.user_id IS NOT NULL) AS is_member, \
                GREATEST(rm.join_seq, rm.min_seq) AS visible_after, \
                EXISTS ( \
                    SELECT 1 FROM message_user_deletions d \
                    WHERE d.user_id = $2 AND d.message_id = $3 \
                ) AS user_deleted \
         FROM rooms r \
         LEFT JOIN room_members rm \
           ON rm.room_id = r.id AND rm.user_id = $2 AND rm.left_at IS NULL \
         WHERE r.id = $1",
    )
    .bind(message.room_id)
    .bind(user_id)
    .bind(message.id)
    .fetch_optional(pool)
    .await
    .map_err(ServiceError::from)?;
    Ok(
        facts.is_some_and(|(room_status, is_member, visible_after, user_deleted)| {
            room_status == "active"
                && is_member
                && visible_after.is_some_and(|seq| message.room_seq > seq)
                && message.recalled_at.is_none()
                && !user_deleted
                && message.content_type == "sticker"
                && stored_file_id(&message.content_type, &message.content) == Some(file_id)
        }),
    )
}

/// Adds the current user's favorite for `file_id`. Target-state idempotent:
/// an already-active favorite returns its current `saved_at` without touching
/// Files or the version sequence. The inactive -> active path validates the
/// source (visible sticker message or owner-upload path), allocates a strictly
/// newer version, reserves the Files favorite reference outside the database
/// transaction, then conditionally upserts the favorite plus the user-aggregate
/// `file.reference.confirmed` Outbox in one local transaction.
pub(crate) async fn add_sticker_favorite(
    pool: &PgPool,
    generator: &IdGenerator,
    files: &FilesClient,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    input: AddStickerFavoriteInput,
) -> Result<StickerFavoriteResponse, ServiceError> {
    if let Some(existing) = read_favorite(pool, user_id, input.file_id).await? {
        if existing.removed_at.is_none() {
            return Ok(StickerFavoriteResponse {
                file_id: input.file_id,
                saved_at: existing.saved_at,
            });
        }
    }
    let use_basis = if let Some(source_message_id) = input.source_message_id {
        if !source_message_visible(
            pool,
            message_store,
            source_message_id,
            user_id,
            input.file_id,
        )
        .await?
        {
            return Err(ServiceError::StickerFavoriteSourceNotVisible);
        }
        "source_visible"
    } else {
        "owner"
    };
    let version = next_favorite_version(pool).await?;
    files
        .reserve_sticker_favorite(user_id, input.file_id, version, use_basis)
        .await?;

    let mut tx = pool.begin().await?;
    let applied: Option<(i64, DateTime<Utc>)> = sqlx::query_as(
        "INSERT INTO user_sticker_favorites \
         (user_id, file_id, favorite_version, saved_at, removed_at) \
         VALUES ($1, $2, $3, now(), NULL) \
         ON CONFLICT (user_id, file_id) DO UPDATE \
         SET favorite_version = EXCLUDED.favorite_version, \
             saved_at = now(), removed_at = NULL \
         WHERE user_sticker_favorites.favorite_version < EXCLUDED.favorite_version \
         RETURNING favorite_version, saved_at",
    )
    .bind(user_id)
    .bind(input.file_id)
    .bind(version)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((stored_version, saved_at)) = applied {
        add_outbox_event(
            &mut tx,
            generator,
            "file.reference.confirmed",
            "user",
            user_id,
            stored_version,
            file_reference_payload(
                "sticker_favorite",
                user_id,
                None,
                stored_version,
                &[input.file_id],
            ),
        )
        .await?;
        tx.commit().await?;
        return Ok(StickerFavoriteResponse {
            file_id: input.file_id,
            saved_at,
        });
    }
    let current = read_favorite_in_tx(&mut tx, user_id, input.file_id).await?;
    match current {
        // A concurrent operation already reached the active target state.
        Some(row) if row.removed_at.is_none() => {
            tx.commit().await?;
            Ok(StickerFavoriteResponse {
                file_id: input.file_id,
                saved_at: row.saved_at,
            })
        }
        // Higher/equal version exists but the active target was not reached.
        Some(_) => Err(ServiceError::StickerFavoriteVersionConflict),
        None => Err(ServiceError::Internal),
    }
}

/// Cancels the current user's favorite. Already inactive/absent is an
/// idempotent 204 with no new version or Outbox. The active -> inactive path
/// writes the tombstone (`removed_at`, higher `favorite_version`, old
/// `saved_at` kept) and the user-aggregate `file.reference.released` Outbox in
/// one local transaction; Files is never called over HTTP here.
pub(crate) async fn remove_sticker_favorite(
    pool: &PgPool,
    generator: &IdGenerator,
    user_id: SnowflakeId,
    file_id: SnowflakeId,
) -> Result<(), ServiceError> {
    match read_favorite(pool, user_id, file_id).await? {
        None => return Ok(()),
        Some(row) if row.removed_at.is_some() => return Ok(()),
        Some(_) => {}
    }
    let version = next_favorite_version(pool).await?;
    let mut tx = pool.begin().await?;
    let updated: Option<i64> = sqlx::query_scalar(
        "UPDATE user_sticker_favorites \
         SET removed_at = now(), favorite_version = $3 \
         WHERE user_id = $1 AND file_id = $2 \
           AND removed_at IS NULL AND favorite_version < $3 \
         RETURNING favorite_version",
    )
    .bind(user_id)
    .bind(file_id)
    .bind(version)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(new_version) = updated {
        add_outbox_event(
            &mut tx,
            generator,
            "file.reference.released",
            "user",
            user_id,
            new_version,
            file_reference_payload("sticker_favorite", user_id, None, new_version, &[file_id]),
        )
        .await?;
        tx.commit().await?;
        return Ok(());
    }
    let current = read_favorite_in_tx(&mut tx, user_id, file_id).await?;
    match current {
        Some(row) if row.removed_at.is_some() => {
            tx.commit().await?;
            Ok(())
        }
        Some(_) => Err(ServiceError::StickerFavoriteVersionConflict),
        None => {
            tx.commit().await?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_request_is_strict() {
        let parsed: AddStickerFavoriteInput =
            serde_json::from_str(r#"{"file_id":"11","source_message_id":"22"}"#).expect("valid");
        assert_eq!(parsed.file_id.to_string(), "11");
        assert_eq!(parsed.source_message_id.unwrap().to_string(), "22");
        let parsed: AddStickerFavoriteInput =
            serde_json::from_str(r#"{"file_id":"11"}"#).expect("valid without source");
        assert!(parsed.source_message_id.is_none());
        for invalid in [
            r#"{"file_id":"11","source_message_id":"22","extra":1}"#,
            r#"{"file_id":"11","user_id":"22"}"#,
            r#"{"file_id":11}"#,
            r#"{"file_id":"0"}"#,
            r#"{"file_id":"11","source_message_id":22}"#,
            r#"{}"#,
        ] {
            assert!(
                serde_json::from_str::<AddStickerFavoriteInput>(invalid).is_err(),
                "request must be rejected: {invalid}"
            );
        }
    }
}
