use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Serialize;
use sqlx::{PgPool, Postgres, Transaction};
use std::time::Duration;
use syncwave_platform::id::SnowflakeId;

pub const FILE_COLUMNS: &str = "id, owner_id, purpose, state, name, content_type, size, width, height, duration_ms, has_thumbnail, bound_at, created_at, updated_at";
pub const UPLOAD_SESSION_COLUMNS: &str = "upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, storage_upload_id, declared_size, part_size, part_count, state, expires_at, created_at, updated_at";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct FileRow {
    pub id: SnowflakeId,
    pub owner_id: SnowflakeId,
    pub purpose: String,
    pub state: String,
    pub name: String,
    pub content_type: Option<String>,
    pub size: i64,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub duration_ms: Option<i64>,
    pub has_thumbnail: bool,
    pub bound_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl FileRow {
    pub fn is_safe_bitmap(&self) -> bool {
        matches!(
            self.content_type.as_deref(),
            Some("image/png") | Some("image/jpeg") | Some("image/gif") | Some("image/webp")
        ) && self.width.is_some()
            && self.height.is_some()
    }

    pub fn is_safe_moment_video(&self) -> bool {
        self.purpose == "moment"
            && matches!(
                self.content_type.as_deref(),
                Some("video/mp4") | Some("video/webm")
            )
    }

    pub fn view(&self) -> FileView {
        FileView {
            id: self.id,
            name: self.name.clone(),
            content_type: self
                .content_type
                .clone()
                .unwrap_or_else(|| "application/octet-stream".to_string()),
            size: self.size,
            width: self.width,
            height: self.height,
            duration_ms: self.duration_ms,
            has_thumbnail: self.has_thumbnail,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct FileView {
    pub id: SnowflakeId,
    pub name: String,
    pub content_type: String,
    pub size: i64,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub duration_ms: Option<i64>,
    pub has_thumbnail: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ReferenceRow {
    pub file_id: SnowflakeId,
    pub ref_type: String,
    pub ref_id: SnowflakeId,
    pub scope_id: Option<SnowflakeId>,
    pub ref_version: i64,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct UploadSessionRow {
    pub upload_id: SnowflakeId,
    pub file_id: SnowflakeId,
    pub owner_id: SnowflakeId,
    pub purpose: String,
    pub mode: String,
    pub idempotency_key: String,
    pub request_fingerprint: String,
    pub storage_upload_id: Option<String>,
    pub declared_size: i64,
    pub part_size: Option<i64>,
    pub part_count: Option<i32>,
    pub state: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct NewUploadSession<'a> {
    pub upload_id: SnowflakeId,
    pub file_id: SnowflakeId,
    pub owner_id: SnowflakeId,
    pub purpose: &'a str,
    pub mode: &'a str,
    pub idempotency_key: &'a str,
    pub request_fingerprint: &'a str,
    pub storage_upload_id: Option<&'a str>,
    pub declared_size: i64,
    pub part_size: Option<i64>,
    pub part_count: Option<i32>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadCompletionOutcome {
    Completed,
    AlreadyCompleted,
    Expired,
    StateConflict,
    Missing,
}

pub struct UploadCompletion<'a> {
    pub content_type: &'a str,
    pub size: i64,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub duration_ms: Option<i64>,
    pub has_thumbnail: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadFinishState {
    Aborted,
    Failed,
}

impl UploadFinishState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Aborted => "aborted",
            Self::Failed => "failed",
        }
    }
}

pub async fn insert_uploading(
    pool: &PgPool,
    id: SnowflakeId,
    owner_id: SnowflakeId,
    purpose: &str,
    name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO files (id, owner_id, purpose, state, name) VALUES ($1, $2, $3, 'uploading', $4)",
    )
    .bind(id)
    .bind(owner_id)
    .bind(purpose)
    .bind(name)
    .execute(pool)
    .await
    .map(|_| ())
}

pub async fn insert_uploading_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    id: SnowflakeId,
    owner_id: SnowflakeId,
    purpose: &str,
    name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO files (id, owner_id, purpose, state, name) VALUES ($1, $2, $3, 'uploading', $4)",
    )
    .bind(id)
    .bind(owner_id)
    .bind(purpose)
    .bind(name)
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

pub async fn insert_upload_session(
    tx: &mut Transaction<'_, Postgres>,
    session: &NewUploadSession<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 'open', $12)",
    )
    .bind(session.upload_id)
    .bind(session.file_id)
    .bind(session.owner_id)
    .bind(session.purpose)
    .bind(session.mode)
    .bind(session.idempotency_key)
    .bind(session.request_fingerprint)
    .bind(session.storage_upload_id)
    .bind(session.declared_size)
    .bind(session.part_size)
    .bind(session.part_count)
    .bind(session.expires_at)
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

pub async fn get_upload_session(
    pool: &PgPool,
    upload_id: SnowflakeId,
) -> Result<Option<UploadSessionRow>, sqlx::Error> {
    sqlx::query_as::<_, UploadSessionRow>(&format!(
        "SELECT {UPLOAD_SESSION_COLUMNS} FROM file_upload_sessions WHERE upload_id = $1"
    ))
    .bind(upload_id)
    .fetch_optional(pool)
    .await
}

pub async fn get_upload_session_by_owner_key(
    pool: &PgPool,
    owner_id: SnowflakeId,
    idempotency_key: &str,
) -> Result<Option<UploadSessionRow>, sqlx::Error> {
    sqlx::query_as::<_, UploadSessionRow>(&format!(
        "SELECT {UPLOAD_SESSION_COLUMNS} FROM file_upload_sessions \
         WHERE owner_id = $1 AND idempotency_key = $2"
    ))
    .bind(owner_id)
    .bind(idempotency_key)
    .fetch_optional(pool)
    .await
}

pub async fn lock_upload_session(
    tx: &mut Transaction<'_, Postgres>,
    upload_id: SnowflakeId,
) -> Result<Option<UploadSessionRow>, sqlx::Error> {
    sqlx::query_as::<_, UploadSessionRow>(&format!(
        "SELECT {UPLOAD_SESSION_COLUMNS} FROM file_upload_sessions \
         WHERE upload_id = $1 FOR UPDATE"
    ))
    .bind(upload_id)
    .fetch_optional(&mut **tx)
    .await
}

pub async fn lock_upload_session_by_owner_key(
    tx: &mut Transaction<'_, Postgres>,
    owner_id: SnowflakeId,
    idempotency_key: &str,
) -> Result<Option<UploadSessionRow>, sqlx::Error> {
    sqlx::query_as::<_, UploadSessionRow>(&format!(
        "SELECT {UPLOAD_SESSION_COLUMNS} FROM file_upload_sessions \
         WHERE owner_id = $1 AND idempotency_key = $2 FOR UPDATE"
    ))
    .bind(owner_id)
    .bind(idempotency_key)
    .fetch_optional(&mut **tx)
    .await
}

/// Atomically moves an open upload session and its uploading file to a
/// terminal state. The session row is the lock; a completed session is never
/// overwritten by abort/failure cleanup.
pub async fn finish_upload_session(
    pool: &PgPool,
    upload_id: SnowflakeId,
    file_id: SnowflakeId,
    state: UploadFinishState,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let changed = sqlx::query(
        "UPDATE file_upload_sessions SET state = $3, updated_at = now() \
         WHERE upload_id = $1 AND file_id = $2 AND state = 'open'",
    )
    .bind(upload_id)
    .bind(file_id)
    .bind(state.as_str())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE files SET state = 'deleting', updated_at = now() \
         WHERE id = $1 AND state = 'uploading'",
    )
    .bind(file_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(changed.rows_affected() == 1)
}

pub async fn mark_file_deleting(pool: &PgPool, file_id: SnowflakeId) -> Result<bool, sqlx::Error> {
    let changed = sqlx::query(
        "UPDATE files SET state = 'deleting', updated_at = now() \
         WHERE id = $1 AND state = 'uploading'",
    )
    .bind(file_id)
    .execute(pool)
    .await?;
    Ok(changed.rows_affected() == 1)
}

pub async fn expired_upload_sessions(
    pool: &PgPool,
    limit: i64,
) -> Result<Vec<UploadSessionRow>, sqlx::Error> {
    sqlx::query_as::<_, UploadSessionRow>(&format!(
        "SELECT {UPLOAD_SESSION_COLUMNS} FROM file_upload_sessions \
         WHERE state = 'open' AND expires_at <= now() \
         ORDER BY expires_at, upload_id LIMIT $1"
    ))
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// Locks one expired open session for maintenance. Sessions currently locked
/// by another transaction are skipped and retried on the next cycle.
pub async fn lock_expired_upload_session(
    tx: &mut Transaction<'_, Postgres>,
    upload_id: SnowflakeId,
) -> Result<Option<UploadSessionRow>, sqlx::Error> {
    sqlx::query_as::<_, UploadSessionRow>(&format!(
        "SELECT {UPLOAD_SESSION_COLUMNS} FROM file_upload_sessions \
         WHERE upload_id = $1 AND state = 'open' AND expires_at <= now() \
         FOR UPDATE SKIP LOCKED"
    ))
    .bind(upload_id)
    .fetch_optional(&mut **tx)
    .await
}

/// Marks the already-locked, expired open session terminal and moves its
/// uploading file into the normal deletion/GC path in one transaction.
pub async fn mark_upload_session_expired(
    tx: &mut Transaction<'_, Postgres>,
    upload_id: SnowflakeId,
    file_id: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    let changed = sqlx::query(
        "UPDATE file_upload_sessions SET state = 'expired', updated_at = now() \
         WHERE upload_id = $1 AND file_id = $2 AND state = 'open' AND expires_at <= now()",
    )
    .bind(upload_id)
    .bind(file_id)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE files SET state = 'deleting', updated_at = now() \
         WHERE id = $1 AND state = 'uploading'",
    )
    .bind(file_id)
    .execute(&mut **tx)
    .await?;
    Ok(changed.rows_affected() == 1)
}

/// Locks the session and, only while it is open and not expired, marks both
/// the file ready and the session completed in the same transaction.
pub async fn complete_upload_session(
    pool: &PgPool,
    upload_id: SnowflakeId,
    file_id: SnowflakeId,
    completion: &UploadCompletion<'_>,
) -> Result<UploadCompletionOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let row = lock_upload_session(&mut tx, upload_id).await?;
    let Some(session) = row else {
        tx.rollback().await?;
        return Ok(UploadCompletionOutcome::Missing);
    };
    if session.file_id != file_id {
        tx.rollback().await?;
        return Ok(UploadCompletionOutcome::StateConflict);
    }
    if session.state == "completed" {
        tx.rollback().await?;
        return Ok(UploadCompletionOutcome::AlreadyCompleted);
    }
    if session.state == "open" && session.expires_at <= Utc::now() {
        tx.rollback().await?;
        return Ok(UploadCompletionOutcome::Expired);
    }
    if session.state != "open" {
        tx.rollback().await?;
        return Ok(UploadCompletionOutcome::StateConflict);
    }
    let updated = sqlx::query(
        "UPDATE files SET content_type = $2, size = $3, width = $4, height = $5, \
         duration_ms = $6, has_thumbnail = $7, state = 'ready', updated_at = now() \
         WHERE id = $1 AND state = 'uploading'",
    )
    .bind(file_id)
    .bind(completion.content_type)
    .bind(completion.size)
    .bind(completion.width)
    .bind(completion.height)
    .bind(completion.duration_ms)
    .bind(completion.has_thumbnail)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        tx.rollback().await?;
        return Ok(UploadCompletionOutcome::StateConflict);
    }
    sqlx::query(
        "UPDATE file_upload_sessions SET state = 'completed', updated_at = now() \
         WHERE upload_id = $1",
    )
    .bind(upload_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(UploadCompletionOutcome::Completed)
}

pub async fn finalize_upload(
    pool: &PgPool,
    id: SnowflakeId,
    content_type: &str,
    size: i64,
    width: Option<i32>,
    height: Option<i32>,
    duration_ms: Option<i64>,
    has_thumbnail: bool,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE files SET content_type = $2, size = $3, width = $4, height = $5, \
         duration_ms = $6, has_thumbnail = $7, state = 'ready', updated_at = now() \
         WHERE id = $1 AND state = 'uploading'",
    )
    .bind(id)
    .bind(content_type)
    .bind(size)
    .bind(width)
    .bind(height)
    .bind(duration_ms)
    .bind(has_thumbnail)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn mark_upload_failed(pool: &PgPool, id: SnowflakeId) {
    let _ = sqlx::query(
        "UPDATE files SET state = 'deleting', updated_at = now() \
         WHERE id = $1 AND state = 'uploading'",
    )
    .bind(id)
    .execute(pool)
    .await;
}

pub async fn get_file(pool: &PgPool, id: SnowflakeId) -> Result<Option<FileRow>, sqlx::Error> {
    sqlx::query_as::<_, FileRow>(&format!("SELECT {FILE_COLUMNS} FROM files WHERE id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn get_files(pool: &PgPool, ids: &[SnowflakeId]) -> Result<Vec<FileRow>, sqlx::Error> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    sqlx::query_as::<_, FileRow>(&format!(
        "SELECT {FILE_COLUMNS} FROM files WHERE id = ANY($1)"
    ))
    .bind(&raw)
    .fetch_all(pool)
    .await
}

pub async fn file_state(pool: &PgPool, id: SnowflakeId) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT state FROM files WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn lock_file(
    tx: &mut Transaction<'_, Postgres>,
    id: SnowflakeId,
) -> Result<Option<FileRow>, sqlx::Error> {
    sqlx::query_as::<_, FileRow>(&format!(
        "SELECT {FILE_COLUMNS} FROM files WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
}

pub async fn lock_reference(
    tx: &mut Transaction<'_, Postgres>,
    file_id: SnowflakeId,
    ref_type: &str,
    ref_id: SnowflakeId,
) -> Result<Option<ReferenceRow>, sqlx::Error> {
    sqlx::query_as::<_, ReferenceRow>(
        "SELECT file_id, ref_type, ref_id, scope_id, ref_version, confirmed_at, created_at \
         FROM file_references WHERE file_id = $1 AND ref_type = $2 AND ref_id = $3 FOR UPDATE",
    )
    .bind(file_id)
    .bind(ref_type)
    .bind(ref_id)
    .fetch_optional(&mut **tx)
    .await
}

pub async fn insert_reference(
    tx: &mut Transaction<'_, Postgres>,
    file_id: SnowflakeId,
    ref_type: &str,
    ref_id: SnowflakeId,
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO file_references \
         (file_id, ref_type, ref_id, scope_id, ref_version, confirmed_at, created_at) \
         VALUES ($1, $2, $3, $4, $5, NULL, now())",
    )
    .bind(file_id)
    .bind(ref_type)
    .bind(ref_id)
    .bind(scope_id)
    .bind(ref_version)
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

pub async fn reset_reference_reservation(
    tx: &mut Transaction<'_, Postgres>,
    file_id: SnowflakeId,
    ref_type: &str,
    ref_id: SnowflakeId,
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE file_references SET scope_id = $4, ref_version = $5, \
         confirmed_at = NULL, created_at = now() \
         WHERE file_id = $1 AND ref_type = $2 AND ref_id = $3",
    )
    .bind(file_id)
    .bind(ref_type)
    .bind(ref_id)
    .bind(scope_id)
    .bind(ref_version)
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

/// Confirms an existing reservation with an exactly matching version. Never
/// creates a reference. Returns true when this call performed the confirmation.
pub async fn confirm_reference(
    tx: &mut Transaction<'_, Postgres>,
    file_id: SnowflakeId,
    ref_type: &str,
    ref_id: SnowflakeId,
    ref_version: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query("SELECT id FROM files WHERE id = $1 FOR UPDATE")
        .bind(file_id)
        .fetch_optional(&mut **tx)
        .await?;
    let result = sqlx::query(
        "UPDATE file_references SET confirmed_at = now() \
         WHERE file_id = $1 AND ref_type = $2 AND ref_id = $3 \
           AND ref_version = $4 AND confirmed_at IS NULL",
    )
    .bind(file_id)
    .bind(ref_type)
    .bind(ref_id)
    .bind(ref_version)
    .execute(&mut **tx)
    .await?;
    if result.rows_affected() == 1 {
        sqlx::query(
            "UPDATE files SET bound_at = COALESCE(bound_at, now()), updated_at = now() \
             WHERE id = $1",
        )
        .bind(file_id)
        .execute(&mut **tx)
        .await?;
        return Ok(true);
    }
    Ok(false)
}

/// Release deletes only a reference whose stored version is strictly lower
/// than the event version. Touches the file's GC grace start.
pub async fn release_reference(
    tx: &mut Transaction<'_, Postgres>,
    file_id: SnowflakeId,
    ref_type: &str,
    ref_id: SnowflakeId,
    event_version: i64,
) -> Result<u64, sqlx::Error> {
    sqlx::query("SELECT id FROM files WHERE id = $1 FOR UPDATE")
        .bind(file_id)
        .fetch_optional(&mut **tx)
        .await?;
    let deleted: Vec<i64> = sqlx::query_scalar(
        "DELETE FROM file_references \
         WHERE file_id = $1 AND ref_type = $2 AND ref_id = $3 AND ref_version < $4 \
         RETURNING file_id",
    )
    .bind(file_id)
    .bind(ref_type)
    .bind(ref_id)
    .bind(event_version)
    .fetch_all(&mut **tx)
    .await?;
    if !deleted.is_empty() {
        sqlx::query("UPDATE files SET updated_at = now() WHERE id = ANY($1)")
            .bind(&deleted)
            .execute(&mut **tx)
            .await?;
    }
    Ok(deleted.len() as u64)
}

/// Social file-reference releases carry the same `ref_version` that was
/// reserved (see the Social contract), so an exact-version release must remove
/// the current reservation. Moment references are immutable and a higher cover
/// revision is protected by the `<=` comparison. Existing message/room/sticker
/// releases keep the strictly-lower-version behavior above.
pub async fn release_social_reference(
    tx: &mut Transaction<'_, Postgres>,
    file_id: SnowflakeId,
    ref_type: &str,
    ref_id: SnowflakeId,
    event_version: i64,
) -> Result<u64, sqlx::Error> {
    sqlx::query("SELECT id FROM files WHERE id = $1 FOR UPDATE")
        .bind(file_id)
        .fetch_optional(&mut **tx)
        .await?;
    let deleted: Vec<i64> = sqlx::query_scalar(
        "DELETE FROM file_references \
         WHERE file_id = $1 AND ref_type = $2 AND ref_id = $3 AND ref_version <= $4 \
         RETURNING file_id",
    )
    .bind(file_id)
    .bind(ref_type)
    .bind(ref_id)
    .bind(event_version)
    .fetch_all(&mut **tx)
    .await?;
    if !deleted.is_empty() {
        sqlx::query("UPDATE files SET updated_at = now() WHERE id = ANY($1)")
            .bind(&deleted)
            .execute(&mut **tx)
            .await?;
    }
    Ok(deleted.len() as u64)
}

/// Room scope release removes all message and room_avatar references for the
/// room; sticker_favorite references are preserved.
pub async fn release_scope(
    tx: &mut Transaction<'_, Postgres>,
    scope_id: SnowflakeId,
) -> Result<u64, sqlx::Error> {
    let file_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT file_id FROM file_references \
         WHERE scope_id = $1 AND ref_type IN ('message', 'room_avatar') \
         ORDER BY file_id",
    )
    .bind(scope_id)
    .fetch_all(&mut **tx)
    .await?;
    if !file_ids.is_empty() {
        sqlx::query("SELECT id FROM files WHERE id = ANY($1::bigint[]) ORDER BY id FOR UPDATE")
            .bind(&file_ids)
            .fetch_all(&mut **tx)
            .await?;
    }
    let deleted: Vec<i64> = sqlx::query_scalar(
        "DELETE FROM file_references \
         WHERE scope_id = $1 AND ref_type IN ('message', 'room_avatar') \
         RETURNING file_id",
    )
    .bind(scope_id)
    .fetch_all(&mut **tx)
    .await?;
    if !deleted.is_empty() {
        sqlx::query("UPDATE files SET updated_at = now() WHERE id = ANY($1)")
            .bind(&deleted)
            .execute(&mut **tx)
            .await?;
    }
    Ok(deleted.len() as u64)
}

/// Removes an unconfirmed reservation only if the stored version still matches
/// the version that was verified. Touches the file's GC grace start.
pub async fn release_unconfirmed_matching(
    tx: &mut Transaction<'_, Postgres>,
    file_id: SnowflakeId,
    ref_type: &str,
    ref_id: SnowflakeId,
    ref_version: i64,
) -> Result<u64, sqlx::Error> {
    sqlx::query("SELECT id FROM files WHERE id = $1 FOR UPDATE")
        .bind(file_id)
        .fetch_optional(&mut **tx)
        .await?;
    let deleted: Vec<i64> = sqlx::query_scalar(
        "DELETE FROM file_references \
         WHERE file_id = $1 AND ref_type = $2 AND ref_id = $3 \
           AND ref_version = $4 AND confirmed_at IS NULL \
         RETURNING file_id",
    )
    .bind(file_id)
    .bind(ref_type)
    .bind(ref_id)
    .bind(ref_version)
    .fetch_all(&mut **tx)
    .await?;
    if !deleted.is_empty() {
        sqlx::query("UPDATE files SET updated_at = now() WHERE id = ANY($1)")
            .bind(&deleted)
            .execute(&mut **tx)
            .await?;
    }
    Ok(deleted.len() as u64)
}

pub async fn select_unconfirmed_for_reconcile(
    pool: &PgPool,
    horizon_ms: i64,
    limit: i64,
) -> Result<Vec<ReferenceRow>, sqlx::Error> {
    sqlx::query_as::<_, ReferenceRow>(
        "SELECT file_id, ref_type, ref_id, scope_id, ref_version, confirmed_at, created_at \
         FROM file_references \
         WHERE confirmed_at IS NULL \
           AND ref_type IN ('message', 'room_avatar', 'sticker_favorite', 'moment', 'moment_cover') \
           AND created_at <= now() - ($1::bigint * interval '1 millisecond') \
         ORDER BY created_at, file_id, ref_type, ref_id LIMIT $2",
    )
    .bind(horizon_ms)
    .bind(limit)
    .fetch_all(pool)
    .await
}

pub async fn confirm_reconciled(
    pool: &PgPool,
    reference: &ReferenceRow,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let confirmed = confirm_reference(
        &mut tx,
        reference.file_id,
        &reference.ref_type,
        reference.ref_id,
        reference.ref_version,
    )
    .await?;
    tx.commit().await?;
    Ok(confirmed)
}

pub async fn release_unconfirmed(
    pool: &PgPool,
    reference: &ReferenceRow,
) -> Result<u64, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let removed = release_unconfirmed_matching(
        &mut tx,
        reference.file_id,
        &reference.ref_type,
        reference.ref_id,
        reference.ref_version,
    )
    .await?;
    tx.commit().await?;
    Ok(removed)
}

/// Candidate ids are only hints; each id is re-locked and rechecked before it
/// is marked deleting.
///
/// The selection is split into index-friendly branches instead of one OR
/// predicate across (state, updated_at) so each branch can use
/// `files_gc_idx`/`file_references_pkey` and stop early at the bounded batch.
pub async fn gc_candidates(
    pool: &PgPool,
    upload_grace: Duration,
    unbound_grace: Duration,
    released_grace: Duration,
    limit: i64,
) -> Result<Vec<SnowflakeId>, sqlx::Error> {
    let upload_ms = grace_ms(upload_grace);
    let unbound_ms = grace_ms(unbound_grace);
    let released_ms = grace_ms(released_grace);
    let mut found: std::collections::BTreeSet<SnowflakeId> = std::collections::BTreeSet::new();
    let deleting: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT id FROM files WHERE state = 'deleting' ORDER BY updated_at, id LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    found.extend(deleting);
    if found.len() < limit as usize {
        let remaining = limit - found.len() as i64;
        let uploading: Vec<SnowflakeId> = sqlx::query_scalar(
            "SELECT f.id FROM files f WHERE f.state = 'uploading' \
             AND f.updated_at <= now() - ($1::bigint * interval '1 millisecond') \
             AND NOT EXISTS (SELECT 1 FROM sticker_pack_items s WHERE s.file_id = f.id) \
             ORDER BY f.updated_at, f.id LIMIT $2",
        )
        .bind(upload_ms)
        .bind(remaining)
        .fetch_all(pool)
        .await?;
        found.extend(uploading);
    }
    if found.len() < limit as usize {
        let remaining = limit - found.len() as i64;
        let unbound: Vec<SnowflakeId> = sqlx::query_scalar(
            "SELECT f.id FROM files f WHERE f.state = 'ready' AND f.bound_at IS NULL \
             AND f.updated_at <= now() - ($1::bigint * interval '1 millisecond') \
             AND NOT EXISTS (SELECT 1 FROM file_references r WHERE r.file_id = f.id) \
             AND NOT EXISTS (SELECT 1 FROM sticker_pack_items s WHERE s.file_id = f.id) \
             ORDER BY f.updated_at, f.id LIMIT $2",
        )
        .bind(unbound_ms)
        .bind(remaining)
        .fetch_all(pool)
        .await?;
        found.extend(unbound);
    }
    if found.len() < limit as usize {
        let remaining = limit - found.len() as i64;
        let released: Vec<SnowflakeId> = sqlx::query_scalar(
            "SELECT f.id FROM files f WHERE f.state = 'ready' \
             AND f.updated_at <= now() - ($1::bigint * interval '1 millisecond') \
             AND NOT EXISTS (SELECT 1 FROM file_references r WHERE r.file_id = f.id) \
             AND NOT EXISTS (SELECT 1 FROM sticker_pack_items s WHERE s.file_id = f.id) \
             ORDER BY f.updated_at, f.id LIMIT $2",
        )
        .bind(released_ms)
        .bind(remaining)
        .fetch_all(pool)
        .await?;
        found.extend(released);
    }
    Ok(found.into_iter().take(limit as usize).collect())
}

/// Locks the file row, rechecks state/grace/reference absence, and marks it
/// deleting. Returns true only when the row is now in `deleting`.
pub async fn mark_deleting_if_eligible(
    pool: &PgPool,
    id: SnowflakeId,
    upload_grace: Duration,
    unbound_grace: Duration,
    released_grace: Duration,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let row: Option<(String, Option<DateTime<Utc>>, DateTime<Utc>)> =
        sqlx::query_as("SELECT state, bound_at, updated_at FROM files WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((state, bound_at, updated_at)) = row else {
        tx.rollback().await?;
        return Ok(false);
    };
    let retained: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM file_references WHERE file_id = $1) \
             OR EXISTS(SELECT 1 FROM sticker_pack_items WHERE file_id = $1)",
    )
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if retained {
        tx.rollback().await?;
        return Ok(false);
    }
    let now = Utc::now();
    let eligible = match state.as_str() {
        "deleting" => true,
        "uploading" => updated_at <= now - chrono_grace(upload_grace),
        "ready" => {
            let grace = if bound_at.is_none() {
                unbound_grace
            } else {
                released_grace
            };
            updated_at <= now - chrono_grace(grace)
        }
        _ => false,
    };
    if !eligible {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query("UPDATE files SET state = 'deleting', updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn delete_file_row(pool: &PgPool, id: SnowflakeId) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM files WHERE id = $1 AND state = 'deleting'")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Large-file unknown-state helper for the orphan object sweep: returns true
/// when a files row for the id exists in any state.
pub async fn file_row_exists(pool: &PgPool, id: SnowflakeId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM files WHERE id = $1)")
        .bind(id)
        .fetch_one(pool)
        .await
}

fn grace_ms(grace: Duration) -> i64 {
    grace.as_millis().min(i64::MAX as u128) as i64
}

fn chrono_grace(grace: Duration) -> ChronoDuration {
    ChronoDuration::milliseconds(grace_ms(grace))
}
