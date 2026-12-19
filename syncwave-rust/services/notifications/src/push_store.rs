//! Device push token and badge persistence for task 9.6.

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use syncwave_platform::id::SnowflakeId;

#[derive(Clone, Debug, sqlx::FromRow)]
pub(crate) struct PushTokenRow {
    pub token_id: SnowflakeId,
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
    pub provider: String,
    pub token_hash: Vec<u8>,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub(crate) struct NewPushToken<'a> {
    pub token_id: SnowflakeId,
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: &'a str,
    pub provider: &'a str,
    pub token: &'a str,
    pub token_hash: [u8; 32],
}

#[derive(Clone, Copy, Debug, sqlx::FromRow)]
pub(crate) struct BadgeRow {
    pub badge_count: i32,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug)]
pub(crate) enum PushStoreError {
    Conflict,
    Unavailable,
}

pub(crate) fn valid_push_token(token: &str) -> bool {
    (1..=4096).contains(&token.len()) && !token.chars().any(char::is_control)
}

/// Domain-separated hash used only for token identity matching. The plaintext
/// token is stored solely for the future provider adapter; no API/log/hash
/// output reveals it.
pub(crate) fn token_hash(provider: &str, token: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"syncwave.notifications.push-token.v1");
    hasher.update([0]);
    hasher.update(provider.as_bytes());
    hasher.update([0]);
    hasher.update(token.as_bytes());
    hasher.finalize().into()
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Database(database) => database.code().as_deref() == Some("23505"),
        _ => false,
    }
}

pub(crate) async fn active_for_session(
    pool: &PgPool,
    session_id: SnowflakeId,
) -> Result<Option<PushTokenRow>, PushStoreError> {
    sqlx::query_as::<_, PushTokenRow>(
        "SELECT token_id, user_id, device_id, session_id, platform, provider, \
                token_hash, state, created_at, updated_at \
         FROM push_tokens \
         WHERE session_id = $1 AND state = 'active'",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| PushStoreError::Unavailable)
}

pub(crate) async fn active_by_provider_hash(
    pool: &PgPool,
    provider: &str,
    hash: &[u8; 32],
) -> Result<Option<PushTokenRow>, PushStoreError> {
    sqlx::query_as::<_, PushTokenRow>(
        "SELECT token_id, user_id, device_id, session_id, platform, provider, \
                token_hash, state, created_at, updated_at \
         FROM push_tokens \
         WHERE provider = $1 AND token_hash = $2 AND state = 'active'",
    )
    .bind(provider)
    .bind(hash.as_slice())
    .fetch_optional(pool)
    .await
    .map_err(|_| PushStoreError::Unavailable)
}

pub(crate) async fn insert_active_token(
    pool: &PgPool,
    new: &NewPushToken<'_>,
    revoke_current: Option<SnowflakeId>,
    invalidate_conflict: Option<SnowflakeId>,
) -> Result<PushTokenRow, PushStoreError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| PushStoreError::Unavailable)?;
    if let Some(token_id) = revoke_current {
        sqlx::query(
            "UPDATE push_tokens SET state = 'revoked', updated_at = now() \
             WHERE token_id = $1 AND state = 'active'",
        )
        .bind(token_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| PushStoreError::Unavailable)?;
    }
    if let Some(token_id) = invalidate_conflict {
        if Some(token_id) != revoke_current {
            sqlx::query(
                "UPDATE push_tokens SET state = 'invalid', updated_at = now() \
                 WHERE token_id = $1 AND state = 'active'",
            )
            .bind(token_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| PushStoreError::Unavailable)?;
        }
    }
    let inserted = sqlx::query_as::<_, PushTokenRow>(
        "INSERT INTO push_tokens \
             (token_id, user_id, device_id, session_id, platform, provider, \
              token, token_hash, state) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'active') \
         RETURNING token_id, user_id, device_id, session_id, platform, provider, \
                   token_hash, state, created_at, updated_at",
    )
    .bind(new.token_id)
    .bind(new.user_id)
    .bind(new.device_id)
    .bind(new.session_id)
    .bind(new.platform)
    .bind(new.provider)
    .bind(new.token)
    .bind(new.token_hash.as_slice())
    .fetch_one(&mut *tx)
    .await;
    match inserted {
        Ok(row) => {
            tx.commit().await.map_err(|_| PushStoreError::Unavailable)?;
            Ok(row)
        }
        Err(error) => {
            if is_unique_violation(&error) {
                Err(PushStoreError::Conflict)
            } else {
                Err(PushStoreError::Unavailable)
            }
        }
    }
}

pub(crate) async fn revoke_session_token(
    pool: &PgPool,
    session_id: SnowflakeId,
    provider: &str,
) -> Result<u64, PushStoreError> {
    let affected = sqlx::query(
        "UPDATE push_tokens SET state = 'revoked', updated_at = now() \
         WHERE session_id = $1 AND provider = $2 AND state = 'active'",
    )
    .bind(session_id)
    .bind(provider)
    .execute(pool)
    .await
    .map_err(|_| PushStoreError::Unavailable)?
    .rows_affected();
    Ok(affected)
}

pub(crate) async fn upsert_badge(
    pool: &PgPool,
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    session_id: SnowflakeId,
    platform: &str,
    badge: i32,
) -> Result<BadgeRow, PushStoreError> {
    sqlx::query_as::<_, BadgeRow>(
        "INSERT INTO push_device_states \
             (user_id, device_id, session_id, platform, badge_count) \
         VALUES ($1, $2, $3, $4, $5) \
         ON CONFLICT (user_id, device_id, session_id) DO UPDATE \
             SET platform = EXCLUDED.platform, \
                 badge_count = EXCLUDED.badge_count, \
                 updated_at = now() \
         RETURNING badge_count, updated_at",
    )
    .bind(user_id)
    .bind(device_id)
    .bind(session_id)
    .bind(platform)
    .bind(badge)
    .fetch_one(pool)
    .await
    .map_err(|_| PushStoreError::Unavailable)
}

pub(crate) async fn badge_for_session(
    pool: &PgPool,
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    session_id: SnowflakeId,
) -> Result<Option<BadgeRow>, PushStoreError> {
    sqlx::query_as::<_, BadgeRow>(
        "SELECT badge_count, updated_at \
         FROM push_device_states \
         WHERE user_id = $1 AND device_id = $2 AND session_id = $3",
    )
    .bind(user_id)
    .bind(device_id)
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| PushStoreError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_validation_and_hash_are_domain_separated() {
        assert!(valid_push_token("opaque-token"));
        assert!(valid_push_token(&"x".repeat(4096)));
        assert!(!valid_push_token(""));
        assert!(!valid_push_token(&"x".repeat(4097)));
        assert!(!valid_push_token("opaque\ncontrol"));
        assert!(!valid_push_token("opaque\0control"));

        let left = token_hash("fcm", "same-token");
        let right = token_hash("jpush", "same-token");
        assert_eq!(left.len(), 32);
        assert_ne!(left, right);
        assert_eq!(left, token_hash("fcm", "same-token"));
    }
}
