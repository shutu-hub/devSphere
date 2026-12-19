use crate::{error::ServiceError, state::AppState};
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use syncwave_platform::id::SnowflakeId;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct MomentRow {
    pub id: SnowflakeId,
    pub author_id: SnowflakeId,
    pub content: String,
    pub visibility: String,
    pub like_count: i64,
    pub comment_count: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

const MOMENT_COLUMNS: &str = "id, author_id, content, visibility, like_count, \
    comment_count, created_at, updated_at, deleted_at";

pub async fn load_moment(
    pool: &PgPool,
    moment_id: SnowflakeId,
) -> Result<Option<MomentRow>, ServiceError> {
    sqlx::query_as::<_, MomentRow>(&format!(
        "SELECT {MOMENT_COLUMNS} FROM moments WHERE id = $1"
    ))
    .bind(moment_id)
    .fetch_optional(pool)
    .await
    .map_err(crate::error::db_error)
}

pub async fn lock_moment(
    tx: &mut Transaction<'_, Postgres>,
    moment_id: SnowflakeId,
) -> Result<Option<MomentRow>, ServiceError> {
    sqlx::query_as::<_, MomentRow>(&format!(
        "SELECT {MOMENT_COLUMNS} FROM moments WHERE id = $1 FOR UPDATE"
    ))
    .bind(moment_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(crate::error::db_error)
}

async fn local_visibility_query<'e, E>(
    executor: E,
    viewer_id: SnowflakeId,
    row: &MomentRow,
) -> Result<bool, ServiceError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    if viewer_id == row.author_id {
        return Ok(true);
    }
    let visible: Option<bool> = sqlx::query_scalar(
        "SELECT NOT EXISTS ( \
                SELECT 1 FROM moment_privacy p \
                WHERE (p.owner_id = $1 AND p.target_id = $2 AND p.hide_their_moments) \
                   OR (p.owner_id = $2 AND p.target_id = $1 AND p.hide_my_moments) \
             ) AND CASE $4 \
                WHEN 'friends' THEN true \
                WHEN 'selected' THEN EXISTS ( \
                    SELECT 1 FROM moment_targets t \
                    WHERE t.moment_id = $3 AND t.target_user_id = $1 \
                ) \
                WHEN 'excluded' THEN NOT EXISTS ( \
                    SELECT 1 FROM moment_targets t \
                    WHERE t.moment_id = $3 AND t.target_user_id = $1 \
                ) \
                ELSE false \
             END",
    )
    .bind(viewer_id)
    .bind(row.author_id)
    .bind(row.id)
    .bind(&row.visibility)
    .fetch_optional(executor)
    .await
    .map_err(crate::error::db_error)?;
    Ok(visible.unwrap_or(false))
}

pub async fn local_visible(
    pool: &PgPool,
    viewer_id: SnowflakeId,
    row: &MomentRow,
) -> Result<bool, ServiceError> {
    if row.deleted_at.is_some() {
        return Ok(false);
    }
    local_visibility_query(pool, viewer_id, row).await
}

pub async fn local_visible_tx(
    tx: &mut Transaction<'_, Postgres>,
    viewer_id: SnowflakeId,
    row: &MomentRow,
) -> Result<bool, ServiceError> {
    if row.deleted_at.is_some() {
        return Ok(false);
    }
    local_visibility_query(&mut **tx, viewer_id, row).await
}

pub async fn is_friend(
    state: &AppState,
    user_id: SnowflakeId,
    target_id: SnowflakeId,
) -> Result<bool, ServiceError> {
    if user_id == target_id {
        return Ok(false);
    }
    let flags = state
        .relationships
        .friend_status(user_id, &[target_id])
        .await
        .map_err(|_| {
            tracing::error!(code = "social_relationship_unavailable");
            ServiceError::DependencyUnavailable
        })?;
    Ok(flags.first().copied().unwrap_or(false))
}

/// Checks current friendship and the local visibility facts for a moment the
/// caller already loaded. Missing/deleted/invisible resources all become
/// `MomentNotFound`; dependency failures stay explicit.
pub async fn ensure_visible(
    state: &AppState,
    viewer_id: SnowflakeId,
    row: &MomentRow,
) -> Result<(), ServiceError> {
    if row.deleted_at.is_some() {
        return Err(ServiceError::MomentNotFound);
    }
    if viewer_id != row.author_id && !is_friend(state, viewer_id, row.author_id).await? {
        return Err(ServiceError::MomentNotFound);
    }
    if !local_visible(&state.pool, viewer_id, row).await? {
        return Err(ServiceError::MomentNotFound);
    }
    Ok(())
}

pub async fn ensure_friend(
    state: &AppState,
    user_id: SnowflakeId,
    target_id: SnowflakeId,
) -> Result<(), ServiceError> {
    if is_friend(state, user_id, target_id).await? {
        Ok(())
    } else {
        Err(ServiceError::FriendshipRequired)
    }
}

pub async fn profile_privacy_allows(
    pool: &PgPool,
    viewer_id: SnowflakeId,
    target_id: SnowflakeId,
) -> Result<bool, ServiceError> {
    let hidden: bool = sqlx::query_scalar(
        "SELECT EXISTS ( \
            SELECT 1 FROM moment_privacy p \
            WHERE (p.owner_id = $1 AND p.target_id = $2 AND p.hide_their_moments) \
               OR (p.owner_id = $2 AND p.target_id = $1 AND p.hide_my_moments) \
         )",
    )
    .bind(viewer_id)
    .bind(target_id)
    .fetch_one(pool)
    .await
    .map_err(crate::error::db_error)?;
    Ok(!hidden)
}
