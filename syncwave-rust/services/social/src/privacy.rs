use crate::{
    error::ServiceError,
    files::ReserveItem,
    model::{CoverRequest, CoverView, PrivacyRequest, PrivacyView},
    moments::insert_cover,
    outbox::enqueue_file_reference_event,
    state::AppState,
    visibility,
};
use syncwave_platform::id::SnowflakeId;

pub async fn get_privacy(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    target_user_id: SnowflakeId,
) -> Result<PrivacyView, ServiceError> {
    if target_user_id == user.user_id {
        return Err(ServiceError::FriendshipRequired);
    }
    visibility::ensure_friend(state, user.user_id, target_user_id).await?;
    let row: Option<(bool, bool)> = sqlx::query_as(
        "SELECT hide_their_moments, hide_my_moments FROM moment_privacy \
         WHERE owner_id = $1 AND target_id = $2",
    )
    .bind(user.user_id)
    .bind(target_user_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(crate::error::db_error)?;
    let (hide_their_moments, hide_my_moments) = row.unwrap_or((false, false));
    Ok(PrivacyView {
        target_user_id,
        hide_their_moments,
        hide_my_moments,
    })
}

pub async fn put_privacy(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    target_user_id: SnowflakeId,
    input: PrivacyRequest,
) -> Result<PrivacyView, ServiceError> {
    if target_user_id == user.user_id {
        return Err(ServiceError::FriendshipRequired);
    }
    visibility::ensure_friend(state, user.user_id, target_user_id).await?;
    if input.hide_their_moments || input.hide_my_moments {
        sqlx::query(
            "INSERT INTO moment_privacy \
             (owner_id, target_id, hide_their_moments, hide_my_moments, updated_at) \
             VALUES ($1, $2, $3, $4, now()) \
             ON CONFLICT (owner_id, target_id) DO UPDATE \
             SET hide_their_moments = EXCLUDED.hide_their_moments, \
                 hide_my_moments = EXCLUDED.hide_my_moments, updated_at = now()",
        )
        .bind(user.user_id)
        .bind(target_user_id)
        .bind(input.hide_their_moments)
        .bind(input.hide_my_moments)
        .execute(&state.pool)
        .await
        .map_err(crate::error::db_error)?;
    } else {
        sqlx::query("DELETE FROM moment_privacy WHERE owner_id = $1 AND target_id = $2")
            .bind(user.user_id)
            .bind(target_user_id)
            .execute(&state.pool)
            .await
            .map_err(crate::error::db_error)?;
    }
    Ok(PrivacyView {
        target_user_id,
        hide_their_moments: input.hide_their_moments,
        hide_my_moments: input.hide_my_moments,
    })
}

pub async fn put_cover(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    input: CoverRequest,
) -> Result<CoverView, ServiceError> {
    let revision = state
        .id_generator
        .next()
        .map_err(|_| ServiceError::Internal)?
        .get();
    state
        .files
        .reserve(
            "moment_cover",
            user.user_id,
            revision,
            user.user_id,
            &[ReserveItem {
                file_id: input.file_id,
                use_kind: "moment_cover".to_string(),
            }],
        )
        .await?;
    let mut tx = state.pool.begin().await.map_err(crate::error::db_error)?;
    insert_cover(
        &mut tx,
        user.user_id,
        input.file_id,
        revision,
        &state.id_generator,
    )
    .await?;
    tx.commit().await.map_err(crate::error::db_error)?;
    Ok(CoverView {
        file_id: input.file_id,
    })
}

pub async fn delete_cover(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
) -> Result<(), ServiceError> {
    let mut tx = state.pool.begin().await.map_err(crate::error::db_error)?;
    let old: Option<(Option<SnowflakeId>, i64)> =
        sqlx::query_as("SELECT file_id, revision FROM moment_covers WHERE user_id = $1 FOR UPDATE")
            .bind(user.user_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(crate::error::db_error)?;
    let Some((Some(old_file), old_revision)) = old else {
        tx.commit().await.map_err(crate::error::db_error)?;
        return Ok(());
    };
    sqlx::query("UPDATE moment_covers SET file_id = NULL, updated_at = now() WHERE user_id = $1")
        .bind(user.user_id)
        .execute(&mut *tx)
        .await
        .map_err(crate::error::db_error)?;
    enqueue_file_reference_event(
        &mut tx,
        &state.id_generator,
        "file.reference.released",
        "user",
        user.user_id,
        old_revision,
        "moment_cover",
        user.user_id,
        old_revision,
        &[old_file],
    )
    .await?;
    tx.commit().await.map_err(crate::error::db_error)?;
    Ok(())
}
