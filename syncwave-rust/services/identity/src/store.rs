use crate::security;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use syncwave_platform::{health::Dependencies, id::SnowflakeId, SafeError};

const USER_COLUMNS: &str = "id, username, display_name, bio, avatar_url, ex, \
    global_recv_msg_opt, app_manager_level, created_at, updated_at";

#[derive(Clone, Debug, sqlx::FromRow, Serialize)]
pub struct UserRow {
    pub id: SnowflakeId,
    pub username: String,
    pub display_name: String,
    pub bio: String,
    pub avatar_url: Option<String>,
    pub ex: String,
    pub global_recv_msg_opt: i16,
    pub app_manager_level: i16,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AuthContext {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub access_expires_at: DateTime<Utc>,
    pub platform: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct TicketContext {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RefreshResult {
    pub access_expires_at: DateTime<Utc>,
    pub refresh_expires_at: DateTime<Utc>,
}

pub enum RefreshOutcome {
    Rotated(RefreshResult),
    Replayed,
}

pub enum AvatarChange {
    Keep,
    Clear,
    Set(String),
}

#[derive(Clone, Copy)]
pub struct SessionIds {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
}

#[derive(sqlx::FromRow)]
struct AccessSessionRow {
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    access_token_hash: Vec<u8>,
    access_expires_at: DateTime<Utc>,
    not_revoked: bool,
    access_valid: bool,
    platform: String,
}

#[derive(sqlx::FromRow)]
struct RefreshSessionRow {
    refresh_token_hash: Vec<u8>,
    revoked_at: Option<DateTime<Utc>>,
    refresh_valid: bool,
}

#[derive(sqlx::FromRow)]
struct TicketSessionRow {
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    not_revoked: bool,
    refresh_valid: bool,
    platform: String,
}

#[derive(sqlx::FromRow)]
pub struct SessionListRow {
    pub id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub device_name: String,
    pub platform: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub access_expires_at: DateTime<Utc>,
    pub refresh_expires_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct LogoutSessionRow {
    access_token_hash: Vec<u8>,
    revoked_at: Option<DateTime<Utc>>,
    access_valid: bool,
}

#[derive(Serialize, Deserialize)]
struct TicketRecord {
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    session_id: SnowflakeId,
    expires_at_unix: i64,
}

pub async fn insert_registration(
    pool: &PgPool,
    user_id: SnowflakeId,
    username: &str,
    display_name: &str,
    bio: &str,
    avatar_url: Option<&str>,
    password_hash: &str,
) -> Result<UserRow, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let user = sqlx::query_as::<_, UserRow>(&format!(
        "INSERT INTO users (id, username, display_name, bio, avatar_url) \
         VALUES ($1, $2, $3, $4, $5) RETURNING {USER_COLUMNS}"
    ))
    .bind(user_id)
    .bind(username)
    .bind(display_name)
    .bind(bio)
    .bind(avatar_url)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO user_credentials (user_id, password_hash) VALUES ($1, $2)")
        .bind(user_id)
        .bind(password_hash)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(user)
}

pub async fn find_user_by_username(
    pool: &PgPool,
    username: &str,
) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as::<_, UserRow>(&format!(
        "SELECT {USER_COLUMNS} FROM users WHERE username = $1"
    ))
    .bind(username)
    .fetch_optional(pool)
    .await
}

pub async fn find_password_hash(
    pool: &PgPool,
    user_id: SnowflakeId,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT password_hash FROM user_credentials WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

pub async fn get_user(pool: &PgPool, user_id: SnowflakeId) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as::<_, UserRow>(&format!("SELECT {USER_COLUMNS} FROM users WHERE id = $1"))
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

pub async fn get_users(
    pool: &PgPool,
    user_ids: &[SnowflakeId],
) -> Result<Vec<UserRow>, sqlx::Error> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as::<_, UserRow>(&format!(
        "SELECT {USER_COLUMNS} FROM users WHERE id = ANY($1)"
    ))
    .bind(user_ids.to_vec())
    .fetch_all(pool)
    .await
}

pub async fn existing_user_ids(
    pool: &PgPool,
    user_ids: &[SnowflakeId],
) -> Result<Vec<SnowflakeId>, sqlx::Error> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_scalar("SELECT id FROM users WHERE id = ANY($1)")
        .bind(user_ids.to_vec())
        .fetch_all(pool)
        .await
}

#[derive(Clone, Debug, Serialize)]
pub struct AdminUserFilters {
    pub user_id: Option<SnowflakeId>,
    pub username: Option<String>,
    pub display_name_prefix: Option<String>,
    pub app_manager_level: Option<i16>,
}

fn escape_like_prefix(prefix: &str) -> String {
    let mut escaped = String::with_capacity(prefix.len() + 4);
    for ch in prefix.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('%');
    escaped
}

fn push_admin_user_filters(builder: &mut QueryBuilder<'_, Postgres>, filters: &AdminUserFilters) {
    builder.push(" WHERE 1=1");
    if let Some(user_id) = filters.user_id {
        builder.push(" AND id = ").push_bind(user_id);
    }
    if let Some(username) = &filters.username {
        builder.push(" AND username = ").push_bind(username.clone());
    }
    if let Some(prefix) = &filters.display_name_prefix {
        builder
            .push(" AND lower(display_name) LIKE lower(")
            .push_bind(escape_like_prefix(prefix))
            .push(") ESCAPE '\\'");
    }
    if let Some(level) = filters.app_manager_level {
        builder.push(" AND app_manager_level = ").push_bind(level);
    }
}

pub async fn list_users_for_admin(
    pool: &PgPool,
    filters: &AdminUserFilters,
    cursor: Option<SnowflakeId>,
    limit: i64,
) -> Result<(i64, Vec<UserRow>), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;

    let mut count_builder = QueryBuilder::<Postgres>::new("SELECT count(*) FROM users");
    push_admin_user_filters(&mut count_builder, filters);
    let total: i64 = count_builder
        .build_query_scalar()
        .fetch_one(&mut *tx)
        .await?;

    let mut page_builder = QueryBuilder::<Postgres>::new("SELECT ");
    page_builder.push(USER_COLUMNS).push(" FROM users");
    push_admin_user_filters(&mut page_builder, filters);
    if let Some(cursor) = cursor {
        page_builder.push(" AND id > ").push_bind(cursor);
    }
    page_builder
        .push(" ORDER BY id ASC LIMIT ")
        .push_bind(limit);
    let users: Vec<UserRow> = page_builder
        .build_query_as::<UserRow>()
        .fetch_all(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok((total, users))
}

#[derive(Clone, Debug, Serialize)]
pub struct NotificationAccountFilters {
    pub user_id: Option<SnowflakeId>,
    pub display_name_prefix: Option<String>,
    pub app_manager_level: Option<i16>,
    pub excluded_user_ids: Vec<SnowflakeId>,
}

fn push_notification_account_filters(
    builder: &mut QueryBuilder<'_, Postgres>,
    filters: &NotificationAccountFilters,
) {
    builder.push(" WHERE app_manager_level >= 3");
    if let Some(user_id) = filters.user_id {
        builder.push(" AND id = ").push_bind(user_id);
    }
    if let Some(prefix) = &filters.display_name_prefix {
        builder
            .push(" AND lower(display_name) LIKE lower(")
            .push_bind(escape_like_prefix(prefix))
            .push(") ESCAPE '\\'");
    }
    if let Some(level) = filters.app_manager_level {
        builder.push(" AND app_manager_level = ").push_bind(level);
    }
    if !filters.excluded_user_ids.is_empty() {
        builder
            .push(" AND NOT (id = ANY(")
            .push_bind(filters.excluded_user_ids.clone())
            .push("))");
    }
}

pub async fn list_notification_accounts_for_admin(
    pool: &PgPool,
    filters: &NotificationAccountFilters,
    cursor: Option<SnowflakeId>,
    limit: i64,
) -> Result<(i64, Vec<UserRow>), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;

    let mut count_builder = QueryBuilder::<Postgres>::new("SELECT count(*) FROM users");
    push_notification_account_filters(&mut count_builder, filters);
    let total: i64 = count_builder
        .build_query_scalar()
        .fetch_one(&mut *tx)
        .await?;

    let mut page_builder = QueryBuilder::<Postgres>::new("SELECT ");
    page_builder.push(USER_COLUMNS).push(" FROM users");
    push_notification_account_filters(&mut page_builder, filters);
    if let Some(cursor) = cursor {
        page_builder.push(" AND id > ").push_bind(cursor);
    }
    page_builder
        .push(" ORDER BY id ASC LIMIT ")
        .push_bind(limit);
    let accounts: Vec<UserRow> = page_builder
        .build_query_as::<UserRow>()
        .fetch_all(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok((total, accounts))
}

pub async fn update_profile(
    pool: &PgPool,
    user_id: SnowflakeId,
    display_name: Option<String>,
    bio: Option<String>,
    avatar: AvatarChange,
    ex: Option<String>,
) -> Result<Option<UserRow>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let current = sqlx::query_as::<_, UserRow>(&format!(
        "SELECT {USER_COLUMNS} FROM users WHERE id = $1 FOR UPDATE"
    ))
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(mut user) = current else {
        tx.rollback().await?;
        return Ok(None);
    };
    if let Some(value) = display_name {
        user.display_name = value;
    }
    if let Some(value) = bio {
        user.bio = value;
    }
    if let Some(value) = ex {
        user.ex = value;
    }
    match avatar {
        AvatarChange::Keep => {}
        AvatarChange::Clear => user.avatar_url = None,
        AvatarChange::Set(value) => user.avatar_url = Some(value),
    }
    let updated = sqlx::query_as::<_, UserRow>(&format!(
        "UPDATE users SET display_name = $2, bio = $3, avatar_url = $4, ex = $5, \
                          updated_at = now() \
         WHERE id = $1 RETURNING {USER_COLUMNS}"
    ))
    .bind(user.id)
    .bind(user.display_name.as_str())
    .bind(user.bio.as_str())
    .bind(user.avatar_url.as_deref())
    .bind(user.ex.as_str())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(updated))
}

pub async fn create_session(
    pool: &PgPool,
    ids: SessionIds,
    device_name: &str,
    platform: &str,
    access_hash: &[u8; 32],
    refresh_hash: &[u8; 32],
) -> Result<(SnowflakeId, DateTime<Utc>, DateTime<Utc>), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO devices (id, user_id, name, platform) VALUES ($1, $2, $3, $4)")
        .bind(ids.device_id)
        .bind(ids.user_id)
        .bind(device_name)
        .bind(platform)
        .execute(&mut *tx)
        .await?;
    let row = sqlx::query(
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, \
          access_expires_at, refresh_expires_at) \
         VALUES ($1, $2, $3, $4, $5, \
                 now() + ($6 * interval '1 second'), \
                 now() + ($7 * interval '1 second')) \
         RETURNING access_expires_at, refresh_expires_at",
    )
    .bind(ids.session_id)
    .bind(ids.user_id)
    .bind(ids.device_id)
    .bind(access_hash.as_slice())
    .bind(refresh_hash.as_slice())
    .bind(security::ACCESS_TTL_SECONDS)
    .bind(security::REFRESH_TTL_SECONDS)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        ids.device_id,
        row.try_get("access_expires_at")?,
        row.try_get("refresh_expires_at")?,
    ))
}

pub async fn verify_access_session(
    pool: &PgPool,
    session_id: SnowflakeId,
    submitted_hash: &[u8; 32],
) -> Result<Option<AuthContext>, sqlx::Error> {
    let row = sqlx::query_as::<_, AccessSessionRow>(
        "SELECT s.user_id, s.device_id, s.access_token_hash, s.access_expires_at, \
                s.revoked_at IS NULL AS not_revoked, \
                s.access_expires_at > now() AS access_valid, \
                COALESCE(d.platform, '') AS platform \
         FROM sessions s LEFT JOIN devices d ON d.id = s.device_id \
         WHERE s.id = $1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    if !security::constant_time_eq(&row.access_token_hash, submitted_hash)
        || !row.not_revoked
        || !row.access_valid
    {
        return Ok(None);
    }
    Ok(Some(AuthContext {
        user_id: row.user_id,
        device_id: row.device_id,
        session_id,
        access_expires_at: row.access_expires_at,
        platform: security::normalize_platform(&row.platform),
    }))
}

pub async fn rotate_refresh(
    pool: &PgPool,
    session_id: SnowflakeId,
    submitted_hash: &[u8; 32],
    new_access_hash: &[u8; 32],
    new_refresh_hash: &[u8; 32],
) -> Result<RefreshOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<_, RefreshSessionRow>(
        "SELECT refresh_token_hash, revoked_at, \
                refresh_expires_at > now() AS refresh_valid \
         FROM sessions WHERE id = $1 FOR UPDATE",
    )
    .bind(session_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        tx.rollback().await?;
        return Ok(RefreshOutcome::Replayed);
    };
    if row.revoked_at.is_some() || !row.refresh_valid {
        tx.rollback().await?;
        return Ok(RefreshOutcome::Replayed);
    }
    let current_match = security::constant_time_eq(&row.refresh_token_hash, submitted_hash);
    if current_match {
        let rotated = sqlx::query(
            "UPDATE sessions SET \
                previous_refresh_token_hash = $2, \
                refresh_token_hash = $3, \
                access_token_hash = $4, \
                refresh_generation = refresh_generation + 1, \
                access_expires_at = now() + ($5 * interval '1 second'), \
                last_seen_at = now() \
             WHERE id = $1 \
             RETURNING access_expires_at, refresh_expires_at",
        )
        .bind(session_id)
        .bind(&row.refresh_token_hash)
        .bind(new_refresh_hash.as_slice())
        .bind(new_access_hash.as_slice())
        .bind(security::ACCESS_TTL_SECONDS)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(RefreshOutcome::Rotated(RefreshResult {
            access_expires_at: rotated.try_get("access_expires_at")?,
            refresh_expires_at: rotated.try_get("refresh_expires_at")?,
        }));
    }
    // A stale or otherwise mismatched secret for a live session is treated as
    // refresh-token replay: revoke, never grant a grace period.
    sqlx::query(
        "UPDATE sessions SET revoked_at = now(), revoked_reason = 'refresh_replay', \
                             last_seen_at = now() \
         WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(session_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(RefreshOutcome::Replayed)
}

const SESSION_LIST_SQL: &str = "\
    SELECT s.id, s.device_id, COALESCE(d.name, '') AS device_name, \
           COALESCE(d.platform, '') AS platform, s.created_at, s.last_seen_at, \
           s.access_expires_at, s.refresh_expires_at \
    FROM sessions s LEFT JOIN devices d ON d.id = s.device_id \
    WHERE s.user_id = $1 AND s.revoked_at IS NULL AND s.refresh_expires_at > now() \
    ORDER BY s.created_at DESC, s.id DESC LIMIT $2";

const SESSION_LIST_AFTER_SQL: &str = "\
    SELECT s.id, s.device_id, COALESCE(d.name, '') AS device_name, \
           COALESCE(d.platform, '') AS platform, s.created_at, s.last_seen_at, \
           s.access_expires_at, s.refresh_expires_at \
    FROM sessions s LEFT JOIN devices d ON d.id = s.device_id \
    WHERE s.user_id = $1 AND s.revoked_at IS NULL AND s.refresh_expires_at > now() \
      AND (s.created_at < $2 OR (s.created_at = $2 AND s.id < $3)) \
    ORDER BY s.created_at DESC, s.id DESC LIMIT $4";

pub async fn list_active_sessions(
    pool: &PgPool,
    user_id: SnowflakeId,
    cursor: Option<(DateTime<Utc>, SnowflakeId)>,
    limit: i64,
) -> Result<Vec<SessionListRow>, sqlx::Error> {
    if let Some((created_at, session_id)) = cursor {
        sqlx::query_as::<_, SessionListRow>(SESSION_LIST_AFTER_SQL)
            .bind(user_id)
            .bind(created_at)
            .bind(session_id)
            .bind(limit)
            .fetch_all(pool)
            .await
    } else {
        sqlx::query_as::<_, SessionListRow>(SESSION_LIST_SQL)
            .bind(user_id)
            .bind(limit)
            .fetch_all(pool)
            .await
    }
}

pub async fn revoke_current_session(
    pool: &PgPool,
    session_id: SnowflakeId,
    submitted_hash: &[u8; 32],
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query_as::<_, LogoutSessionRow>(
        "SELECT access_token_hash, revoked_at, \
                access_expires_at > now() AS access_valid \
         FROM sessions WHERE id = $1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(false);
    };
    if !security::constant_time_eq(&row.access_token_hash, submitted_hash) {
        return Ok(false);
    }
    if row.revoked_at.is_some() {
        return Ok(true);
    }
    if !row.access_valid {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE sessions SET revoked_at = now(), revoked_reason = 'logout', \
                             last_seen_at = now() \
         WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(true)
}

pub async fn revoke_owned_session(
    pool: &PgPool,
    user_id: SnowflakeId,
    session_id: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    let updated: Option<SnowflakeId> = sqlx::query_scalar(
        "UPDATE sessions SET revoked_at = now(), revoked_reason = 'logout', \
                             last_seen_at = now() \
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL \
         RETURNING id",
    )
    .bind(session_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    if updated.is_some() {
        return Ok(true);
    }
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sessions WHERE id = $1 AND user_id = $2)")
            .bind(session_id)
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    Ok(exists)
}

pub async fn force_logout_sessions(
    pool: &PgPool,
    user_id: SnowflakeId,
    platform: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "WITH targets AS ( \
            SELECT s.id FROM sessions s \
            LEFT JOIN devices d ON d.id = s.device_id \
            WHERE s.user_id = $1 AND s.revoked_at IS NULL \
              AND s.refresh_expires_at > now() \
              AND ($2::text IS NULL OR \
                   CASE WHEN COALESCE(d.platform, '') = '' \
                             OR char_length(COALESCE(d.platform, '')) > 32 \
                             OR octet_length(COALESCE(d.platform, '')) > 128 \
                        THEN 'unknown' ELSE d.platform END = $2) \
        ) \
        UPDATE sessions SET revoked_at = now(), revoked_reason = 'force_logout', \
                            last_seen_at = now() \
        WHERE id IN (SELECT id FROM targets)",
    )
    .bind(user_id)
    .bind(platform)
    .execute(pool)
    .await?;
    Ok(())
}

/// Session liveness for an already-established WebSocket connection. Access
/// token expiry alone does not close an existing connection; logout or refresh
/// expiry does.
pub async fn session_is_active(
    pool: &PgPool,
    session_id: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    let active: Option<bool> = sqlx::query_scalar(
        "SELECT revoked_at IS NULL AND refresh_expires_at > now() \
         FROM sessions WHERE id = $1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    Ok(active.unwrap_or(false))
}

#[derive(Debug, sqlx::FromRow)]
pub struct SessionBatchRow {
    pub id: SnowflakeId,
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub active: bool,
    pub platform: String,
}

pub async fn session_batch_rows(
    pool: &PgPool,
    session_ids: &[SnowflakeId],
) -> Result<Vec<SessionBatchRow>, sqlx::Error> {
    sqlx::query_as::<_, SessionBatchRow>(
        "SELECT s.id, s.user_id, s.device_id, \
                s.revoked_at IS NULL AND s.refresh_expires_at > now() AS active, \
                d.platform \
         FROM sessions s \
         JOIN users u ON u.id = s.user_id \
         JOIN devices d ON d.id = s.device_id AND d.user_id = s.user_id \
         WHERE s.id = ANY($1)",
    )
    .bind(session_ids)
    .fetch_all(pool)
    .await
}

pub async fn issue_ws_ticket(
    deps: &Dependencies,
    context: &AuthContext,
) -> Result<(String, DateTime<Utc>), SafeError> {
    let expires_at = Utc::now() + Duration::seconds(security::WS_TICKET_TTL_SECONDS as i64);
    for _ in 0..3 {
        let ticket = security::issue_ws_ticket();
        let record = TicketRecord {
            user_id: context.user_id,
            device_id: context.device_id,
            session_id: context.session_id,
            expires_at_unix: expires_at.timestamp(),
        };
        let value =
            serde_json::to_string(&record).map_err(|_| SafeError("ws_ticket_encoding_failed"))?;
        let key = security::ticket_hash_key(&ticket);
        if deps
            .redis_business_set_ex_nx(&key, &value, security::WS_TICKET_TTL_SECONDS)
            .await?
        {
            return Ok((ticket, expires_at));
        }
    }
    Err(SafeError("ws_ticket_collision"))
}

pub async fn consume_ws_ticket(
    deps: &Dependencies,
    pool: &PgPool,
    ticket: &str,
) -> Result<Option<TicketContext>, SafeError> {
    if !security::valid_ws_ticket(ticket) {
        return Ok(None);
    }
    let key = security::ticket_hash_key(ticket);
    let Some(value) = deps.redis_business_get_del(&key).await? else {
        return Ok(None);
    };
    let Ok(record) = serde_json::from_str::<TicketRecord>(&value) else {
        return Ok(None);
    };
    if record.expires_at_unix <= Utc::now().timestamp() {
        return Ok(None);
    }
    let row = sqlx::query_as::<_, TicketSessionRow>(
        "SELECT s.user_id, s.device_id, s.revoked_at IS NULL AS not_revoked, \
                s.refresh_expires_at > now() AS refresh_valid, \
                COALESCE(d.platform, '') AS platform \
         FROM sessions s LEFT JOIN devices d ON d.id = s.device_id WHERE s.id = $1",
    )
    .bind(record.session_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| SafeError("identity_store_error"))?;
    let Some(row) = row else {
        return Ok(None);
    };
    if !row.not_revoked
        || !row.refresh_valid
        || row.user_id != record.user_id
        || row.device_id != record.device_id
    {
        return Ok(None);
    }
    Ok(Some(TicketContext {
        user_id: row.user_id,
        device_id: row.device_id,
        session_id: record.session_id,
        platform: security::normalize_platform(&row.platform),
    }))
}

const MAX_COMMANDS_PER_USER: i64 = 100;

#[derive(Clone, Debug, sqlx::FromRow, Serialize)]
pub struct CommandRow {
    #[serde(rename = "type")]
    pub command_type: i32,
    #[serde(rename = "uuid")]
    pub command_uuid: String,
    pub value: String,
    pub ex: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, sqlx::FromRow, Serialize)]
pub struct ClientConfigRow {
    #[serde(rename = "key")]
    pub config_key: String,
    #[serde(rename = "value")]
    pub config_value: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub enum CreateCommandOutcome {
    Created(CommandRow),
    Existing(CommandRow),
    Conflict,
    LimitExceeded,
    UserNotFound,
}

pub enum UpdateCommandOutcome {
    Updated(CommandRow),
    Unchanged(CommandRow),
    NotFound,
    UserNotFound,
}

pub enum DeleteCommandOutcome {
    Deleted,
    UserNotFound,
}

pub enum ClientConfigWriteOutcome {
    Updated,
    UserNotFound,
}

async fn lock_user_for_update(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    user_id: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM users WHERE id = $1 FOR UPDATE")
        .bind(user_id)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(exists.is_some())
}

async fn select_command_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    command_type: i32,
    command_uuid: &str,
) -> Result<Option<CommandRow>, sqlx::Error> {
    sqlx::query_as::<_, CommandRow>(
        "SELECT command_type, command_uuid, value, ex, created_at, updated_at \
         FROM user_commands \
         WHERE user_id = $1 AND command_type = $2 AND command_uuid = $3",
    )
    .bind(user_id)
    .bind(command_type)
    .bind(command_uuid)
    .fetch_optional(&mut **tx)
    .await
}

pub async fn set_global_recv_opt(
    pool: &PgPool,
    user_id: SnowflakeId,
    global_recv_msg_opt: i16,
) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as::<_, UserRow>(&format!(
        "UPDATE users SET global_recv_msg_opt = $2, updated_at = now() \
         WHERE id = $1 RETURNING {USER_COLUMNS}"
    ))
    .bind(user_id)
    .bind(global_recv_msg_opt)
    .fetch_optional(pool)
    .await
}

pub async fn list_commands(
    pool: &PgPool,
    user_id: SnowflakeId,
    command_type: Option<i32>,
) -> Result<Option<Vec<CommandRow>>, sqlx::Error> {
    let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    if exists.is_none() {
        return Ok(None);
    }
    let commands = if let Some(command_type) = command_type {
        sqlx::query_as::<_, CommandRow>(
            "SELECT command_type, command_uuid, value, ex, created_at, updated_at \
             FROM user_commands \
             WHERE user_id = $1 AND command_type = $2 \
             ORDER BY command_type ASC, command_uuid ASC",
        )
        .bind(user_id)
        .bind(command_type)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_as::<_, CommandRow>(
            "SELECT command_type, command_uuid, value, ex, created_at, updated_at \
             FROM user_commands WHERE user_id = $1 \
             ORDER BY command_type ASC, command_uuid ASC",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await?
    };
    Ok(Some(commands))
}

pub async fn list_commands_page(
    pool: &PgPool,
    user_id: SnowflakeId,
    after: Option<(i32, &str)>,
    limit: i64,
) -> Result<Option<Vec<CommandRow>>, sqlx::Error> {
    let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    if exists.is_none() {
        return Ok(None);
    }
    let commands = if let Some((after_type, after_uuid)) = after {
        sqlx::query_as::<_, CommandRow>(
            "SELECT command_type, command_uuid, value, ex, created_at, updated_at \
             FROM user_commands \
             WHERE user_id = $1 AND (command_type, command_uuid) > ($2, $3) \
             ORDER BY command_type ASC, command_uuid ASC LIMIT $4",
        )
        .bind(user_id)
        .bind(after_type)
        .bind(after_uuid)
        .bind(limit)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_as::<_, CommandRow>(
            "SELECT command_type, command_uuid, value, ex, created_at, updated_at \
             FROM user_commands WHERE user_id = $1 \
             ORDER BY command_type ASC, command_uuid ASC LIMIT $2",
        )
        .bind(user_id)
        .bind(limit)
        .fetch_all(pool)
        .await?
    };
    Ok(Some(commands))
}

pub async fn create_command(
    pool: &PgPool,
    user_id: SnowflakeId,
    command_type: i32,
    command_uuid: &str,
    value: &str,
    ex: &str,
) -> Result<CreateCommandOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !lock_user_for_update(&mut tx, user_id).await? {
        tx.rollback().await?;
        return Ok(CreateCommandOutcome::UserNotFound);
    }
    if let Some(existing) =
        select_command_in_tx(&mut tx, user_id, command_type, command_uuid).await?
    {
        let outcome = if existing.value == value && existing.ex == ex {
            CreateCommandOutcome::Existing(existing)
        } else {
            CreateCommandOutcome::Conflict
        };
        tx.rollback().await?;
        return Ok(outcome);
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM user_commands WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
    if count >= MAX_COMMANDS_PER_USER {
        tx.rollback().await?;
        return Ok(CreateCommandOutcome::LimitExceeded);
    }
    let row = sqlx::query_as::<_, CommandRow>(
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING command_type, command_uuid, value, ex, created_at, updated_at",
    )
    .bind(user_id)
    .bind(command_type)
    .bind(command_uuid)
    .bind(value)
    .bind(ex)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(CreateCommandOutcome::Created(row))
}

pub async fn update_command(
    pool: &PgPool,
    user_id: SnowflakeId,
    command_type: i32,
    command_uuid: &str,
    value: &str,
    ex: &str,
) -> Result<UpdateCommandOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !lock_user_for_update(&mut tx, user_id).await? {
        tx.rollback().await?;
        return Ok(UpdateCommandOutcome::UserNotFound);
    }
    let Some(existing) = select_command_in_tx(&mut tx, user_id, command_type, command_uuid).await?
    else {
        tx.rollback().await?;
        return Ok(UpdateCommandOutcome::NotFound);
    };
    if existing.value == value && existing.ex == ex {
        tx.rollback().await?;
        return Ok(UpdateCommandOutcome::Unchanged(existing));
    }
    let row = sqlx::query_as::<_, CommandRow>(
        "UPDATE user_commands SET value = $4, ex = $5, updated_at = now() \
         WHERE user_id = $1 AND command_type = $2 AND command_uuid = $3 \
         RETURNING command_type, command_uuid, value, ex, created_at, updated_at",
    )
    .bind(user_id)
    .bind(command_type)
    .bind(command_uuid)
    .bind(value)
    .bind(ex)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(UpdateCommandOutcome::Updated(row))
}

pub async fn delete_command(
    pool: &PgPool,
    user_id: SnowflakeId,
    command_type: i32,
    command_uuid: &str,
) -> Result<DeleteCommandOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !lock_user_for_update(&mut tx, user_id).await? {
        tx.rollback().await?;
        return Ok(DeleteCommandOutcome::UserNotFound);
    }
    sqlx::query(
        "DELETE FROM user_commands \
         WHERE user_id = $1 AND command_type = $2 AND command_uuid = $3",
    )
    .bind(user_id)
    .bind(command_type)
    .bind(command_uuid)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(DeleteCommandOutcome::Deleted)
}

pub async fn get_client_configs(
    pool: &PgPool,
    user_id: SnowflakeId,
) -> Result<Option<Vec<(String, String)>>, sqlx::Error> {
    let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    if exists.is_none() {
        return Ok(None);
    }
    let configs = sqlx::query_as::<_, (String, String)>(
        "SELECT config_key, config_value FROM user_client_configs \
         WHERE user_id = $1 ORDER BY config_key ASC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(Some(configs))
}

pub async fn upsert_client_configs(
    pool: &PgPool,
    user_id: SnowflakeId,
    configs: &[(String, String)],
) -> Result<ClientConfigWriteOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !lock_user_for_update(&mut tx, user_id).await? {
        tx.rollback().await?;
        return Ok(ClientConfigWriteOutcome::UserNotFound);
    }
    for (key, value) in configs {
        sqlx::query(
            "INSERT INTO user_client_configs AS current \
             (user_id, config_key, config_value) \
             VALUES ($1, $2, $3) \
             ON CONFLICT (user_id, config_key) DO UPDATE \
             SET config_value = EXCLUDED.config_value, updated_at = now() \
             WHERE current.config_value IS DISTINCT FROM EXCLUDED.config_value",
        )
        .bind(user_id)
        .bind(key.as_str())
        .bind(value.as_str())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(ClientConfigWriteOutcome::Updated)
}

pub async fn delete_client_configs(
    pool: &PgPool,
    user_id: SnowflakeId,
    keys: &[String],
) -> Result<ClientConfigWriteOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !lock_user_for_update(&mut tx, user_id).await? {
        tx.rollback().await?;
        return Ok(ClientConfigWriteOutcome::UserNotFound);
    }
    sqlx::query("DELETE FROM user_client_configs WHERE user_id = $1 AND config_key = ANY($2)")
        .bind(user_id)
        .bind(keys.to_vec())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(ClientConfigWriteOutcome::Updated)
}

pub async fn list_client_configs_for_user(
    pool: &PgPool,
    user_id: SnowflakeId,
    key_filter: Option<&str>,
    cursor: Option<&str>,
    limit: i64,
) -> Result<Option<(i64, Vec<ClientConfigRow>)>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;
    let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?;
    if exists.is_none() {
        tx.rollback().await?;
        return Ok(None);
    }

    let mut count_builder =
        QueryBuilder::<Postgres>::new("SELECT count(*) FROM user_client_configs WHERE user_id = ");
    count_builder.push_bind(user_id);
    if let Some(key) = key_filter {
        count_builder
            .push(" AND config_key = ")
            .push_bind(key.to_owned());
    }
    let total: i64 = count_builder
        .build_query_scalar()
        .fetch_one(&mut *tx)
        .await?;

    let mut page_builder = QueryBuilder::<Postgres>::new(
        "SELECT config_key, config_value, created_at, updated_at \
         FROM user_client_configs WHERE user_id = ",
    );
    page_builder.push_bind(user_id);
    if let Some(key) = key_filter {
        page_builder
            .push(" AND config_key = ")
            .push_bind(key.to_owned());
    }
    if let Some(cursor) = cursor {
        page_builder
            .push(" AND config_key > ")
            .push_bind(cursor.to_owned());
    }
    page_builder
        .push(" ORDER BY config_key ASC LIMIT ")
        .push_bind(limit);
    let configs: Vec<ClientConfigRow> = page_builder
        .build_query_as::<ClientConfigRow>()
        .fetch_all(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(Some((total, configs)))
}

pub struct NewNotificationAccount {
    pub user_id: SnowflakeId,
    pub username: String,
    pub display_name: String,
    pub bio: String,
    pub avatar_url: Option<String>,
    pub ex: String,
    pub app_manager_level: i16,
}

pub async fn insert_notification_account(
    pool: &PgPool,
    account: NewNotificationAccount,
) -> Result<UserRow, sqlx::Error> {
    sqlx::query_as::<_, UserRow>(&format!(
        "INSERT INTO users \
         (id, username, display_name, bio, avatar_url, ex, app_manager_level) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {USER_COLUMNS}"
    ))
    .bind(account.user_id)
    .bind(account.username.as_str())
    .bind(account.display_name.as_str())
    .bind(account.bio.as_str())
    .bind(account.avatar_url.as_deref())
    .bind(account.ex.as_str())
    .bind(account.app_manager_level)
    .fetch_one(pool)
    .await
}

pub enum SetAppManagerLevelOutcome {
    Updated(UserRow),
    UserNotFound,
    InteractiveStatePresent,
}

pub async fn set_app_manager_level(
    pool: &PgPool,
    user_id: SnowflakeId,
    app_manager_level: i16,
) -> Result<SetAppManagerLevelOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !lock_user_for_update(&mut tx, user_id).await? {
        tx.rollback().await?;
        return Ok(SetAppManagerLevelOutcome::UserNotFound);
    }
    if app_manager_level >= 3 {
        let has_credentials: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM user_credentials WHERE user_id = $1)")
                .bind(user_id)
                .fetch_one(&mut *tx)
                .await?;
        if has_credentials {
            tx.rollback().await?;
            return Ok(SetAppManagerLevelOutcome::InteractiveStatePresent);
        }
        let has_active_sessions: bool = sqlx::query_scalar(
            "SELECT EXISTS(\
                SELECT 1 FROM sessions \
                WHERE user_id = $1 AND revoked_at IS NULL AND refresh_expires_at > now()\
             )",
        )
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_active_sessions {
            tx.rollback().await?;
            return Ok(SetAppManagerLevelOutcome::InteractiveStatePresent);
        }
    }
    let user = sqlx::query_as::<_, UserRow>(&format!(
        "UPDATE users SET app_manager_level = $2, updated_at = now() \
         WHERE id = $1 RETURNING {USER_COLUMNS}"
    ))
    .bind(user_id)
    .bind(app_manager_level)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(SetAppManagerLevelOutcome::Updated(user))
}

pub async fn app_manager_levels(
    pool: &PgPool,
    user_ids: &[SnowflakeId],
) -> Result<Vec<(SnowflakeId, i16)>, sqlx::Error> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as("SELECT id, app_manager_level FROM users WHERE id = ANY($1)")
        .bind(user_ids.to_vec())
        .fetch_all(pool)
        .await
}

pub async fn global_recv_settings(
    pool: &PgPool,
    user_ids: &[SnowflakeId],
) -> Result<Vec<(SnowflakeId, i16)>, sqlx::Error> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as("SELECT id, global_recv_msg_opt FROM users WHERE id = ANY($1)")
        .bind(user_ids.to_vec())
        .fetch_all(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_ticket_record_serializes_business_ids_as_decimal_strings() {
        let record = TicketRecord {
            user_id: SnowflakeId::from_raw(9_223_372_036_854_775_001).unwrap(),
            device_id: SnowflakeId::from_raw(9_223_372_036_854_775_002).unwrap(),
            session_id: SnowflakeId::from_raw(9_223_372_036_854_775_003).unwrap(),
            expires_at_unix: 1_800_000_000,
        };
        let value = serde_json::to_value(&record).expect("ticket record json");
        assert_eq!(value["user_id"], "9223372036854775001");
        assert_eq!(value["device_id"], "9223372036854775002");
        assert_eq!(value["session_id"], "9223372036854775003");
        assert_eq!(value["expires_at_unix"], 1_800_000_000);
    }
}
