use crate::{error::ServiceError, model::*, moments::parse_limit, state::AppState, visibility};
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use syncwave_platform::id::SnowflakeId;

const MAX_COMMENT_CHARS: usize = 500;
const DEFAULT_LIKES_LIMIT: i64 = 50;
const MAX_LIKES_LIMIT: i64 = 100;
const DEFAULT_COMMENTS_LIMIT: i64 = 20;
const MAX_COMMENTS_LIMIT: i64 = 50;
const DEFAULT_REPLIES_LIMIT: i64 = 50;
const MAX_REPLIES_LIMIT: i64 = 100;

async fn set_like(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
    liked: bool,
) -> Result<LikeResult, ServiceError> {
    let row = visibility::load_moment(&state.pool, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    visibility::ensure_visible(state, user.user_id, &row).await?;
    let mut tx = state.pool.begin().await.map_err(crate::error::db_error)?;
    let locked = visibility::lock_moment(&mut tx, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    if !visibility::local_visible_tx(&mut tx, user.user_id, &locked).await? {
        return Err(ServiceError::MomentNotFound);
    }
    let count = if liked {
        let inserted: Option<SnowflakeId> = sqlx::query_scalar(
            "INSERT INTO moment_likes (moment_id, user_id) VALUES ($1, $2) \
             ON CONFLICT (moment_id, user_id) DO NOTHING RETURNING user_id",
        )
        .bind(moment_id)
        .bind(user.user_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(crate::error::db_error)?;
        if inserted.is_some() {
            sqlx::query_scalar(
                "UPDATE moments SET like_count = like_count + 1, updated_at = now() \
                 WHERE id = $1 RETURNING like_count",
            )
            .bind(moment_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(crate::error::db_error)?
        } else {
            locked.like_count
        }
    } else {
        let deleted: Option<SnowflakeId> = sqlx::query_scalar(
            "DELETE FROM moment_likes WHERE moment_id = $1 AND user_id = $2 RETURNING user_id",
        )
        .bind(moment_id)
        .bind(user.user_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(crate::error::db_error)?;
        if deleted.is_some() {
            sqlx::query_scalar(
                "UPDATE moments SET like_count = GREATEST(like_count - 1, 0), updated_at = now() \
                 WHERE id = $1 RETURNING like_count",
            )
            .bind(moment_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(crate::error::db_error)?
        } else {
            locked.like_count
        }
    };
    tx.commit().await.map_err(crate::error::db_error)?;
    Ok(LikeResult {
        moment_id,
        liked,
        like_count: count,
    })
}

pub async fn like(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
) -> Result<LikeResult, ServiceError> {
    set_like(state, user, moment_id, true).await
}

pub async fn unlike(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
) -> Result<LikeResult, ServiceError> {
    set_like(state, user, moment_id, false).await
}

pub async fn list_likes(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
    query: PageQuery,
) -> Result<LikesPage, ServiceError> {
    let limit = parse_limit(query.limit, DEFAULT_LIKES_LIMIT, MAX_LIKES_LIMIT)?;
    let cursor = query
        .cursor
        .as_deref()
        .map(|raw| {
            state
                .cursors
                .decode(raw, "likes", user.user_id, Some(moment_id))
        })
        .transpose()?;
    let row = visibility::load_moment(&state.pool, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    visibility::ensure_visible(state, user.user_id, &row).await?;
    let after_at = cursor.as_ref().map(|value| value.after_at);
    let after_id = cursor.as_ref().map(|value| value.after_id);
    let mut rows: Vec<(SnowflakeId, DateTime<Utc>)> = sqlx::query_as(
        "SELECT user_id, created_at FROM moment_likes \
         WHERE moment_id = $1 \
           AND ($2::timestamptz IS NULL OR (created_at, user_id) < ($2::timestamptz, $3::bigint)) \
         ORDER BY created_at DESC, user_id DESC LIMIT $4",
    )
    .bind(moment_id)
    .bind(after_at)
    .bind(after_id)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(crate::error::db_error)?;
    let has_more = rows.len() as i64 > limit;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|(user_id, created_at)| {
                state.cursors.encode(
                    "likes",
                    user.user_id,
                    Some(moment_id),
                    *created_at,
                    *user_id,
                )
            })
            .transpose()?
    } else {
        None
    };
    Ok(LikesPage {
        items: rows
            .into_iter()
            .map(|(user_id, created_at)| LikeView {
                user_id,
                created_at,
            })
            .collect(),
        next_cursor,
        has_more,
    })
}

#[derive(Debug)]
struct CommentRow {
    id: SnowflakeId,
    moment_id: SnowflakeId,
    author_id: SnowflakeId,
    root_comment_id: Option<SnowflakeId>,
    reply_to_comment_id: Option<SnowflakeId>,
    reply_to_user_id: Option<SnowflakeId>,
    content: String,
    created_at: DateTime<Utc>,
}

impl From<CommentRow> for CommentView {
    fn from(row: CommentRow) -> Self {
        Self {
            id: row.id,
            moment_id: row.moment_id,
            author_id: row.author_id,
            content: row.content,
            root_comment_id: row.root_comment_id,
            reply_to_comment_id: row.reply_to_comment_id,
            reply_to_user_id: row.reply_to_user_id,
            created_at: row.created_at,
        }
    }
}

const COMMENT_COLUMNS: &str = "c.id, c.moment_id, c.author_id, c.content, \
    c.root_comment_id, c.reply_to_comment_id, c.reply_to_user_id, c.created_at";

#[derive(sqlx::FromRow)]
struct CommentRowRow {
    id: SnowflakeId,
    moment_id: SnowflakeId,
    author_id: SnowflakeId,
    root_comment_id: Option<SnowflakeId>,
    reply_to_comment_id: Option<SnowflakeId>,
    reply_to_user_id: Option<SnowflakeId>,
    content: String,
    created_at: DateTime<Utc>,
}

impl From<CommentRowRow> for CommentRow {
    fn from(row: CommentRowRow) -> Self {
        Self {
            id: row.id,
            moment_id: row.moment_id,
            author_id: row.author_id,
            root_comment_id: row.root_comment_id,
            reply_to_comment_id: row.reply_to_comment_id,
            reply_to_user_id: row.reply_to_user_id,
            content: row.content,
            created_at: row.created_at,
        }
    }
}

pub async fn create_comment(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
    input: CreateCommentRequest,
) -> Result<CommentView, ServiceError> {
    let content_len = input.content.chars().count();
    if !(1..=MAX_COMMENT_CHARS).contains(&content_len) {
        return Err(ServiceError::InvalidRequest);
    }
    let moment = visibility::load_moment(&state.pool, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    visibility::ensure_visible(state, user.user_id, &moment).await?;
    let mut tx = state.pool.begin().await.map_err(crate::error::db_error)?;
    let locked = visibility::lock_moment(&mut tx, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    if !visibility::local_visible_tx(&mut tx, user.user_id, &locked).await? {
        return Err(ServiceError::MomentNotFound);
    }
    let (root_comment_id, reply_to_comment_id, reply_to_user_id) =
        if let Some(target_id) = input.reply_to_comment_id {
            let target: Option<(SnowflakeId, Option<SnowflakeId>, Option<DateTime<Utc>>)> =
                sqlx::query_as(
                    "SELECT author_id, root_comment_id, deleted_at FROM moment_comments \
                     WHERE id = $1 AND moment_id = $2",
                )
                .bind(target_id)
                .bind(moment_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(crate::error::db_error)?;
            let Some((author_id, target_root, deleted_at)) = target else {
                return Err(ServiceError::CommentNotFound);
            };
            if deleted_at.is_some() {
                return Err(ServiceError::CommentNotFound);
            }
            let root_id = target_root.unwrap_or(target_id);
            if target_root.is_some() {
                let root_alive: Option<i32> = sqlx::query_scalar(
                    "SELECT 1 FROM moment_comments \
                     WHERE id = $1 AND moment_id = $2 AND root_comment_id IS NULL \
                       AND deleted_at IS NULL",
                )
                .bind(root_id)
                .bind(moment_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(crate::error::db_error)?;
                if root_alive.is_none() {
                    return Err(ServiceError::CommentNotFound);
                }
            }
            (Some(root_id), Some(target_id), Some(author_id))
        } else {
            (None, None, None)
        };
    let comment_id = state
        .id_generator
        .next()
        .map_err(|_| ServiceError::Internal)?;
    sqlx::query(
        "INSERT INTO moment_comments \
         (id, moment_id, author_id, root_comment_id, reply_to_comment_id, reply_to_user_id, content) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(comment_id)
    .bind(moment_id)
    .bind(user.user_id)
    .bind(root_comment_id)
    .bind(reply_to_comment_id)
    .bind(reply_to_user_id)
    .bind(&input.content)
    .execute(&mut *tx)
    .await
    .map_err(crate::error::db_error)?;
    sqlx::query(
        "UPDATE moments SET comment_count = comment_count + 1, updated_at = now() WHERE id = $1",
    )
    .bind(moment_id)
    .execute(&mut *tx)
    .await
    .map_err(crate::error::db_error)?;
    tx.commit().await.map_err(crate::error::db_error)?;
    Ok(CommentView {
        id: comment_id,
        moment_id,
        author_id: user.user_id,
        content: input.content,
        root_comment_id,
        reply_to_comment_id,
        reply_to_user_id,
        created_at: Utc::now(),
    })
}

pub async fn list_comments(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
    query: PageQuery,
) -> Result<CommentsPage, ServiceError> {
    let limit = parse_limit(query.limit, DEFAULT_COMMENTS_LIMIT, MAX_COMMENTS_LIMIT)?;
    let cursor = query
        .cursor
        .as_deref()
        .map(|raw| {
            state
                .cursors
                .decode(raw, "comments", user.user_id, Some(moment_id))
        })
        .transpose()?;
    let moment = visibility::load_moment(&state.pool, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    visibility::ensure_visible(state, user.user_id, &moment).await?;
    let after_at = cursor.as_ref().map(|value| value.after_at);
    let after_id = cursor.as_ref().map(|value| value.after_id);
    let mut roots: Vec<CommentRow> = sqlx::query_as::<_, CommentRowRow>(&format!(
        "SELECT {COMMENT_COLUMNS} FROM moment_comments c \
         WHERE c.moment_id = $1 AND c.root_comment_id IS NULL AND c.deleted_at IS NULL \
           AND ($2::timestamptz IS NULL OR (c.created_at, c.id) > ($2::timestamptz, $3::bigint)) \
         ORDER BY c.created_at ASC, c.id ASC LIMIT $4"
    ))
    .bind(moment_id)
    .bind(after_at)
    .bind(after_id)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(crate::error::db_error)?
    .into_iter()
    .map(CommentRow::from)
    .collect();
    let has_more = roots.len() as i64 > limit;
    if has_more {
        roots.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        roots
            .last()
            .map(|row| {
                state.cursors.encode(
                    "comments",
                    user.user_id,
                    Some(moment_id),
                    row.created_at,
                    row.id,
                )
            })
            .transpose()?
    } else {
        None
    };
    let root_ids: Vec<SnowflakeId> = roots.iter().map(|row| row.id).collect();
    let reply_counts: HashMap<SnowflakeId, i64> = if root_ids.is_empty() {
        HashMap::new()
    } else {
        let rows: Vec<(SnowflakeId, i64)> = sqlx::query_as(
            "SELECT root_comment_id, count(*)::bigint FROM moment_comments \
             WHERE moment_id = $1 AND root_comment_id = ANY($2::bigint[]) \
               AND deleted_at IS NULL \
             GROUP BY root_comment_id",
        )
        .bind(moment_id)
        .bind(&root_ids)
        .fetch_all(&state.pool)
        .await
        .map_err(crate::error::db_error)?;
        rows.into_iter().collect()
    };
    let mut latest_replies: HashMap<SnowflakeId, Vec<CommentView>> = HashMap::new();
    if !root_ids.is_empty() {
        let rows: Vec<CommentReplyPreviewRow> = sqlx::query_as(
            "SELECT root_comment_id, id, moment_id, author_id, content, \
                    reply_to_comment_id, reply_to_user_id, created_at \
             FROM ( \
               SELECT c.root_comment_id, c.id, c.moment_id, c.author_id, c.content, \
                      c.reply_to_comment_id, c.reply_to_user_id, c.created_at, \
                      row_number() OVER ( \
                        PARTITION BY c.root_comment_id ORDER BY c.created_at DESC, c.id DESC \
                      ) AS rn \
               FROM moment_comments c \
               WHERE c.moment_id = $1 AND c.root_comment_id = ANY($2::bigint[]) \
                 AND c.deleted_at IS NULL \
             ) x WHERE rn <= 2 \
             ORDER BY x.root_comment_id, x.created_at ASC, x.id ASC",
        )
        .bind(moment_id)
        .bind(&root_ids)
        .fetch_all(&state.pool)
        .await
        .map_err(crate::error::db_error)?;
        for row in rows {
            latest_replies
                .entry(row.root_comment_id)
                .or_default()
                .push(CommentView {
                    id: row.id,
                    moment_id: row.moment_id,
                    author_id: row.author_id,
                    content: row.content,
                    root_comment_id: Some(row.root_comment_id),
                    reply_to_comment_id: row.reply_to_comment_id,
                    reply_to_user_id: row.reply_to_user_id,
                    created_at: row.created_at,
                });
        }
    }
    Ok(CommentsPage {
        items: roots
            .into_iter()
            .map(|row| CommentThreadView {
                reply_count: reply_counts.get(&row.id).copied().unwrap_or(0),
                latest_replies: latest_replies.remove(&row.id).unwrap_or_default(),
                comment: row.into(),
            })
            .collect(),
        next_cursor,
        has_more,
    })
}

#[derive(sqlx::FromRow)]
struct CommentReplyPreviewRow {
    root_comment_id: SnowflakeId,
    id: SnowflakeId,
    moment_id: SnowflakeId,
    author_id: SnowflakeId,
    content: String,
    reply_to_comment_id: Option<SnowflakeId>,
    reply_to_user_id: Option<SnowflakeId>,
    created_at: DateTime<Utc>,
}

pub async fn list_replies(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
    comment_id: SnowflakeId,
    query: PageQuery,
) -> Result<RepliesPage, ServiceError> {
    let limit = parse_limit(query.limit, DEFAULT_REPLIES_LIMIT, MAX_REPLIES_LIMIT)?;
    let cursor = query
        .cursor
        .as_deref()
        .map(|raw| {
            state
                .cursors
                .decode(raw, "replies", user.user_id, Some(comment_id))
        })
        .transpose()?;
    let moment = visibility::load_moment(&state.pool, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    visibility::ensure_visible(state, user.user_id, &moment).await?;
    let root: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM moment_comments \
         WHERE id = $1 AND moment_id = $2 AND root_comment_id IS NULL AND deleted_at IS NULL",
    )
    .bind(comment_id)
    .bind(moment_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(crate::error::db_error)?;
    if root.is_none() {
        return Err(ServiceError::CommentNotFound);
    }
    let after_at = cursor.as_ref().map(|value| value.after_at);
    let after_id = cursor.as_ref().map(|value| value.after_id);
    let mut rows: Vec<CommentRow> = sqlx::query_as::<_, CommentRowRow>(&format!(
        "SELECT {COMMENT_COLUMNS} FROM moment_comments c \
         WHERE c.moment_id = $1 AND c.root_comment_id = $2 AND c.deleted_at IS NULL \
           AND ($3::timestamptz IS NULL OR (c.created_at, c.id) > ($3::timestamptz, $4::bigint)) \
         ORDER BY c.created_at ASC, c.id ASC LIMIT $5"
    ))
    .bind(moment_id)
    .bind(comment_id)
    .bind(after_at)
    .bind(after_id)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(crate::error::db_error)?
    .into_iter()
    .map(CommentRow::from)
    .collect();
    let has_more = rows.len() as i64 > limit;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|row| {
                state.cursors.encode(
                    "replies",
                    user.user_id,
                    Some(comment_id),
                    row.created_at,
                    row.id,
                )
            })
            .transpose()?
    } else {
        None
    };
    Ok(RepliesPage {
        items: rows.into_iter().map(CommentView::from).collect(),
        next_cursor,
        has_more,
    })
}

pub async fn delete_comment(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
    comment_id: SnowflakeId,
) -> Result<(), ServiceError> {
    let moment = visibility::load_moment(&state.pool, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    visibility::ensure_visible(state, user.user_id, &moment).await?;
    let mut tx = state.pool.begin().await.map_err(crate::error::db_error)?;
    let locked = visibility::lock_moment(&mut tx, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    if !visibility::local_visible_tx(&mut tx, user.user_id, &locked).await? {
        return Err(ServiceError::MomentNotFound);
    }
    let comment: Option<(SnowflakeId, Option<SnowflakeId>, Option<DateTime<Utc>>)> =
        sqlx::query_as(
            "SELECT author_id, root_comment_id, deleted_at FROM moment_comments \
             WHERE id = $1 AND moment_id = $2",
        )
        .bind(comment_id)
        .bind(moment_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(crate::error::db_error)?;
    let Some((author_id, root_comment_id, deleted_at)) = comment else {
        return Err(ServiceError::CommentNotFound);
    };
    if deleted_at.is_some() {
        return Err(ServiceError::CommentNotFound);
    }
    if user.user_id != author_id && user.user_id != locked.author_id {
        return Err(ServiceError::Forbidden);
    }
    let deleted: Vec<SnowflakeId> = if root_comment_id.is_none() {
        sqlx::query_scalar(
            "UPDATE moment_comments SET deleted_at = now() \
             WHERE moment_id = $1 AND (id = $2 OR root_comment_id = $2) \
               AND deleted_at IS NULL RETURNING id",
        )
        .bind(moment_id)
        .bind(comment_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(crate::error::db_error)?
    } else {
        sqlx::query_scalar(
            "UPDATE moment_comments SET deleted_at = now() \
             WHERE moment_id = $1 AND id = $2 AND deleted_at IS NULL RETURNING id",
        )
        .bind(moment_id)
        .bind(comment_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(crate::error::db_error)?
    };
    if !deleted.is_empty() {
        sqlx::query(
            "UPDATE moments SET comment_count = GREATEST(comment_count - $2, 0), \
             updated_at = now() WHERE id = $1",
        )
        .bind(moment_id)
        .bind(deleted.len() as i64)
        .execute(&mut *tx)
        .await
        .map_err(crate::error::db_error)?;
    }
    tx.commit().await.map_err(crate::error::db_error)?;
    Ok(())
}
