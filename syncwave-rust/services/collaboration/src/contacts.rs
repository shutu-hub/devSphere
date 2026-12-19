use crate::{
    identity::IdentityClient,
    service::{parse_limit, ServiceError},
    sync::begin_read_snapshot,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use syncwave_platform::id::{IdGenerator, SnowflakeId};

const MAX_REQUEST_MESSAGE_CHARS: usize = 200;
const MAX_REMARK_CHARS: usize = 60;

pub(crate) fn validate_friend_request_message(message: &str) -> Result<(), ServiceError> {
    if message.chars().count() > MAX_REQUEST_MESSAGE_CHARS {
        return Err(ServiceError::InvalidRequest);
    }
    Ok(())
}

pub(crate) fn normalized_pair(a: SnowflakeId, b: SnowflakeId) -> (SnowflakeId, SnowflakeId) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

pub(crate) async fn lock_contact_pair(
    tx: &mut Transaction<'_, Postgres>,
    low: SnowflakeId,
    high: SnowflakeId,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("contacts:{low}:{high}"))
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(crate) async fn friendship_exists(
    tx: &mut Transaction<'_, Postgres>,
    a: SnowflakeId,
    b: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    let (low, high) = normalized_pair(a, b);
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM friendships WHERE user_low = $1 AND user_high = $2)",
    )
    .bind(low)
    .bind(high)
    .fetch_one(&mut **tx)
    .await
}

pub(crate) async fn block_exists(
    tx: &mut Transaction<'_, Postgres>,
    a: SnowflakeId,
    b: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM user_blocks \
         WHERE (owner_id = $1 AND blocked_id = $2) OR (owner_id = $2 AND blocked_id = $1))",
    )
    .bind(a)
    .bind(b)
    .fetch_one(&mut **tx)
    .await
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct FriendRequestView {
    pub id: SnowflakeId,
    pub requester_id: SnowflakeId,
    pub target_id: SnowflakeId,
    pub message: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

const FRIEND_REQUEST_COLUMNS: &str =
    "id, requester_id, target_id, message, status, created_at, resolved_at";

fn encode_time_id_cursor(created_at: DateTime<Utc>, id: SnowflakeId) -> String {
    hex::encode(format!("{}:{}", created_at.timestamp_micros(), id))
}

fn decode_time_id_cursor(raw: &str) -> Result<(DateTime<Utc>, SnowflakeId), ServiceError> {
    let bytes = hex::decode(raw).map_err(|_| ServiceError::InvalidCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| ServiceError::InvalidCursor)?;
    let (micros, request_id) = text.split_once(':').ok_or(ServiceError::InvalidCursor)?;
    let micros = micros
        .parse::<i64>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    let created_at = DateTime::from_timestamp_micros(micros).ok_or(ServiceError::InvalidCursor)?;
    let request_id = request_id
        .parse::<SnowflakeId>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    Ok((created_at, request_id))
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FriendRequestDirection {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FriendRequestStatus {
    Pending,
    Accepted,
    Rejected,
    Cancelled,
}

impl FriendRequestStatus {
    fn as_str(self) -> &'static str {
        match self {
            FriendRequestStatus::Pending => "pending",
            FriendRequestStatus::Accepted => "accepted",
            FriendRequestStatus::Rejected => "rejected",
            FriendRequestStatus::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FriendRequestListQuery {
    pub direction: FriendRequestDirection,
    #[serde(default)]
    pub status: Option<FriendRequestStatus>,
    #[serde(default)]
    pub peer_user_id: Option<SnowflakeId>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

async fn record_owner_relationship_event(
    tx: &mut Transaction<'_, Postgres>,
    owner_id: SnowflakeId,
    target_id: SnowflakeId,
    relation: &str,
    change: &str,
    remark: Option<&str>,
    subject_created_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let change_seq: i64 = sqlx::query_scalar(
        "INSERT INTO relationship_versions (owner_id, change_seq, updated_at) \
         VALUES ($1, 1, now()) \
         ON CONFLICT (owner_id) DO UPDATE \
         SET change_seq = relationship_versions.change_seq + 1, updated_at = now() \
         RETURNING change_seq",
    )
    .bind(owner_id)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(owner_id)
    .bind(change_seq)
    .bind(target_id)
    .bind(relation)
    .bind(change)
    .bind(remark)
    .bind(subject_created_at)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn record_friend_insert(
    tx: &mut Transaction<'_, Postgres>,
    low: SnowflakeId,
    high: SnowflakeId,
    subject_created_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    record_owner_relationship_event(tx, low, high, "friend", "insert", None, subject_created_at)
        .await?;
    record_owner_relationship_event(tx, high, low, "friend", "insert", None, subject_created_at)
        .await?;
    Ok(())
}

async fn record_friend_delete(
    tx: &mut Transaction<'_, Postgres>,
    low: SnowflakeId,
    high: SnowflakeId,
    subject_created_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    record_owner_relationship_event(tx, low, high, "friend", "delete", None, subject_created_at)
        .await?;
    record_owner_relationship_event(tx, high, low, "friend", "delete", None, subject_created_at)
        .await?;
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct SendFriendRequestResponse {
    pub outcome: &'static str,
    pub request: Option<FriendRequestView>,
}

#[derive(Debug)]
pub struct SendFriendRequestResult {
    pub response: SendFriendRequestResponse,
    pub created: bool,
}

#[derive(Debug, Serialize)]
pub struct AcceptFriendRequestResponse {
    pub request: FriendRequestView,
    pub friendship_created: bool,
}

#[derive(Debug, Serialize)]
pub struct FriendRequestResponse {
    pub request: FriendRequestView,
}

#[derive(Debug, Serialize)]
pub struct FriendRequestListResponse {
    pub items: Vec<FriendRequestView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct IncomingPendingCountResponse {
    pub incoming_pending: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct FriendView {
    pub user_id: SnowflakeId,
    pub remark: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct FriendListResponse {
    pub items: Vec<FriendView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FriendIdListResponse {
    pub friend_ids: Vec<SnowflakeId>,
    pub snapshot_cursor: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FriendSnapshotInput {
    pub user_id: SnowflakeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FriendStatusInput {
    pub user_id: SnowflakeId,
    pub target_user_ids: Vec<SnowflakeId>,
}

#[derive(Debug, Serialize)]
pub struct FriendStatusItem {
    pub user_id: SnowflakeId,
    pub is_friend: bool,
}

#[derive(Debug, Serialize)]
pub struct FriendStatusResponse {
    pub items: Vec<FriendStatusItem>,
}

#[derive(Debug, Serialize)]
pub struct IsFriendResponse {
    pub is_friend: bool,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct FriendChangeView {
    pub change_seq: String,
    pub user_id: SnowflakeId,
    pub change: String,
    pub remark: Option<String>,
    pub created_at: DateTime<Utc>,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct FriendChangeListResponse {
    pub items: Vec<FriendChangeView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct BlockView {
    pub user_id: SnowflakeId,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct BlockListResponse {
    pub items: Vec<BlockView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct BlockIdListResponse {
    pub blocked_user_ids: Vec<SnowflakeId>,
    pub snapshot_cursor: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct BlockChangeView {
    pub change_seq: String,
    pub user_id: SnowflakeId,
    pub change: String,
    pub created_at: DateTime<Utc>,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct BlockChangeListResponse {
    pub items: Vec<BlockChangeView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FriendListQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FriendChangeListQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockListQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockChangeListQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

fn parse_change_cursor(cursor: Option<&str>) -> Result<i64, ServiceError> {
    let cursor = cursor.unwrap_or("0");
    if cursor.is_empty() || !cursor.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ServiceError::InvalidCursor);
    }
    cursor
        .parse::<i64>()
        .map_err(|_| ServiceError::InvalidCursor)
}

const MAX_BATCH_USERS: usize = 100;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactImportInput {
    pub user_ids: Vec<SnowflakeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactBatchRemarkInput {
    pub user_ids: Vec<SnowflakeId>,
    pub remark: String,
}

#[derive(Debug, Serialize)]
pub struct ContactBatchResult {
    pub user_id: SnowflakeId,
    pub outcome: &'static str,
    pub code: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct ContactBatchResponse {
    pub results: Vec<ContactBatchResult>,
}

fn validate_batch_user_ids(user_ids: &[SnowflakeId]) -> Result<(), ServiceError> {
    if user_ids.is_empty() || user_ids.len() > MAX_BATCH_USERS {
        return Err(ServiceError::InvalidRequest);
    }
    for (index, user_id) in user_ids.iter().enumerate() {
        if user_ids[..index].contains(user_id) {
            return Err(ServiceError::InvalidRequest);
        }
    }
    Ok(())
}

async fn lock_owner_versions(
    tx: &mut Transaction<'_, Postgres>,
    owners: &[SnowflakeId],
) -> Result<(), sqlx::Error> {
    let mut owners = owners.to_vec();
    owners.sort_unstable();
    owners.dedup();
    for owner in owners {
        sqlx::query(
            "INSERT INTO relationship_versions (owner_id, change_seq, updated_at) \
             VALUES ($1, 0, now()) \
             ON CONFLICT (owner_id) DO NOTHING",
        )
        .bind(owner)
        .execute(&mut **tx)
        .await?;
        sqlx::query("SELECT change_seq FROM relationship_versions WHERE owner_id = $1 FOR UPDATE")
            .bind(owner)
            .fetch_one(&mut **tx)
            .await?;
    }
    Ok(())
}

enum ImportRowPlan {
    Error(&'static str),
    AlreadyFriends,
    New,
}

enum UpdateRowPlan {
    Error(&'static str),
    Unchanged,
    Updated(DateTime<Utc>),
}

#[derive(Debug, Serialize)]
pub struct RemarkResponse {
    pub user_id: SnowflakeId,
    pub remark: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendFriendRequestInput {
    pub target_id: SnowflakeId,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemarkInput {
    pub remark: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestAction {
    Accept,
    Reject,
    Cancel,
}

impl RequestAction {
    fn terminal_status(self) -> &'static str {
        match self {
            RequestAction::Accept => "accepted",
            RequestAction::Reject => "rejected",
            RequestAction::Cancel => "cancelled",
        }
    }
}

pub async fn send_friend_request(
    pool: &sqlx::PgPool,
    identity: &IdentityClient,
    generator: &IdGenerator,
    current_user: SnowflakeId,
    input: SendFriendRequestInput,
) -> Result<SendFriendRequestResult, ServiceError> {
    let target = input.target_id;
    if target == current_user {
        return Err(ServiceError::InvalidRequest);
    }
    let message = input.message.unwrap_or_default();
    validate_friend_request_message(&message)?;
    let found = identity.existing_users(&[target]).await?;
    if !found.contains(&target) {
        return Err(ServiceError::UserNotFound);
    }
    let mut tx = pool.begin().await?;
    let result =
        send_friend_request_in_tx(&mut tx, generator, current_user, target, message).await?;
    tx.commit().await?;
    Ok(result)
}

pub(crate) async fn send_friend_request_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    generator: &IdGenerator,
    current_user: SnowflakeId,
    target: SnowflakeId,
    message: String,
) -> Result<SendFriendRequestResult, ServiceError> {
    validate_friend_request_message(&message)?;
    let (low, high) = normalized_pair(current_user, target);
    lock_contact_pair(tx, low, high).await?;
    if block_exists(tx, current_user, target).await? {
        return Err(ServiceError::FriendRequestUnavailable);
    }
    if friendship_exists(tx, current_user, target).await? {
        return Ok(SendFriendRequestResult {
            response: SendFriendRequestResponse {
                outcome: "already_friends",
                request: None,
            },
            created: false,
        });
    }
    let pending = sqlx::query_as::<_, FriendRequestView>(&format!(
        "SELECT {FRIEND_REQUEST_COLUMNS} FROM friend_requests \
         WHERE status = 'pending' \
           AND LEAST(requester_id, target_id) = $1 \
           AND GREATEST(requester_id, target_id) = $2 \
         FOR UPDATE"
    ))
    .bind(low)
    .bind(high)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(pending) = pending {
        if pending.requester_id == current_user {
            return Ok(SendFriendRequestResult {
                response: SendFriendRequestResponse {
                    outcome: "pending",
                    request: Some(pending),
                },
                created: false,
            });
        }
        // The other user already has a pending request: accept it in this transaction.
        let accepted = sqlx::query_as::<_, FriendRequestView>(&format!(
            "UPDATE friend_requests SET status = 'accepted', resolved_at = now() \
             WHERE id = $1 AND status = 'pending' \
             RETURNING {FRIEND_REQUEST_COLUMNS}"
        ))
        .bind(pending.id)
        .fetch_one(&mut **tx)
        .await?;
        let friendship_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
            "INSERT INTO friendships (user_low, user_high) VALUES ($1, $2) \
             ON CONFLICT (user_low, user_high) DO NOTHING RETURNING created_at",
        )
        .bind(low)
        .bind(high)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(created_at) = friendship_created_at {
            record_friend_insert(tx, low, high, created_at).await?;
        }
        return Ok(SendFriendRequestResult {
            response: SendFriendRequestResponse {
                outcome: "accepted",
                request: Some(accepted),
            },
            created: false,
        });
    }
    let request_id = generator.next()?;
    let created = sqlx::query_as::<_, FriendRequestView>(&format!(
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES ($1, $2, $3, $4, 'pending') RETURNING {FRIEND_REQUEST_COLUMNS}"
    ))
    .bind(request_id)
    .bind(current_user)
    .bind(target)
    .bind(&message)
    .fetch_one(&mut **tx)
    .await?;
    Ok(SendFriendRequestResult {
        response: SendFriendRequestResponse {
            outcome: "pending",
            request: Some(created),
        },
        created: true,
    })
}

pub async fn respond_friend_request(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    request_id: SnowflakeId,
    action: RequestAction,
) -> Result<AcceptFriendRequestResponse, ServiceError> {
    let mut tx = pool.begin().await?;
    let pair: Option<(SnowflakeId, SnowflakeId)> =
        sqlx::query_as("SELECT requester_id, target_id FROM friend_requests WHERE id = $1")
            .bind(request_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((requester_id, target_id)) = pair else {
        return Err(ServiceError::ContactRequestNotFound);
    };
    if current_user != requester_id && current_user != target_id {
        return Err(ServiceError::ContactRequestNotFound);
    }
    match action {
        RequestAction::Accept | RequestAction::Reject => {
            if current_user != target_id {
                return Err(ServiceError::Forbidden);
            }
        }
        RequestAction::Cancel => {
            if current_user != requester_id {
                return Err(ServiceError::Forbidden);
            }
        }
    }
    let (low, high) = normalized_pair(requester_id, target_id);
    lock_contact_pair(&mut tx, low, high).await?;
    let request = sqlx::query_as::<_, FriendRequestView>(&format!(
        "SELECT {FRIEND_REQUEST_COLUMNS} FROM friend_requests WHERE id = $1 FOR UPDATE"
    ))
    .bind(request_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ServiceError::ContactRequestNotFound)?;
    let desired = action.terminal_status();
    if request.status == "pending" {
        if action == RequestAction::Accept {
            if block_exists(&mut tx, requester_id, target_id).await? {
                return Err(ServiceError::FriendRequestUnavailable);
            }
            let accepted = sqlx::query_as::<_, FriendRequestView>(&format!(
                "UPDATE friend_requests SET status = 'accepted', resolved_at = now() \
                 WHERE id = $1 AND status = 'pending' \
                 RETURNING {FRIEND_REQUEST_COLUMNS}"
            ))
            .bind(request_id)
            .fetch_one(&mut *tx)
            .await?;
            let friendship_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
                "INSERT INTO friendships (user_low, user_high) VALUES ($1, $2) \
                 ON CONFLICT (user_low, user_high) DO NOTHING RETURNING created_at",
            )
            .bind(low)
            .bind(high)
            .fetch_optional(&mut *tx)
            .await?;
            let friendship_created = friendship_created_at.is_some();
            if let Some(created_at) = friendship_created_at {
                record_friend_insert(&mut tx, low, high, created_at).await?;
            }
            tx.commit().await?;
            return Ok(AcceptFriendRequestResponse {
                request: accepted,
                friendship_created,
            });
        }
        let updated = sqlx::query_as::<_, FriendRequestView>(&format!(
            "UPDATE friend_requests SET status = $1, resolved_at = now() \
             WHERE id = $2 AND status = 'pending' \
             RETURNING {FRIEND_REQUEST_COLUMNS}"
        ))
        .bind(desired)
        .bind(request_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(AcceptFriendRequestResponse {
            request: updated,
            friendship_created: false,
        });
    }
    if request.status == desired {
        tx.commit().await?;
        return Ok(AcceptFriendRequestResponse {
            request,
            friendship_created: false,
        });
    }
    Err(ServiceError::ContactRequestConflict)
}

pub async fn list_friend_requests(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    query: FriendRequestListQuery,
) -> Result<FriendRequestListResponse, ServiceError> {
    let FriendRequestListQuery {
        direction,
        status,
        peer_user_id,
        cursor,
        limit,
    } = query;
    let limit = parse_limit(limit)?;
    let cursor = match cursor {
        Some(raw) => Some(decode_time_id_cursor(&raw)?),
        None => None,
    };
    let cursor_at = cursor.map(|(created_at, _)| created_at);
    let cursor_id = cursor.map(|(_, id)| id);
    let scope_filter = match direction {
        FriendRequestDirection::Incoming => "target_id = $1",
        FriendRequestDirection::Outgoing => "requester_id = $1",
    };
    let peer_filter = match direction {
        FriendRequestDirection::Incoming => "($3::bigint IS NULL OR requester_id = $3)",
        FriendRequestDirection::Outgoing => "($3::bigint IS NULL OR target_id = $3)",
    };
    let sql = format!(
        "SELECT {FRIEND_REQUEST_COLUMNS} FROM friend_requests \
         WHERE {scope_filter} \
           AND ($2::text IS NULL OR status = $2) \
           AND {peer_filter} \
           AND ($4::timestamptz IS NULL OR (created_at, id) < ($4::timestamptz, $5::bigint)) \
         ORDER BY created_at DESC, id DESC \
         LIMIT $6"
    );
    let mut rows = sqlx::query_as::<_, FriendRequestView>(&sql)
        .bind(current_user)
        .bind(status.map(FriendRequestStatus::as_str))
        .bind(peer_user_id)
        .bind(cursor_at)
        .bind(cursor_id)
        .bind(limit + 1)
        .fetch_all(pool)
        .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|request| encode_time_id_cursor(request.created_at, request.id))
    } else {
        None
    };
    Ok(FriendRequestListResponse {
        items: rows,
        has_more,
        next_cursor,
    })
}

pub async fn count_incoming_pending_requests(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
) -> Result<IncomingPendingCountResponse, ServiceError> {
    let incoming_pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friend_requests WHERE target_id = $1 AND status = 'pending'",
    )
    .bind(current_user)
    .fetch_one(pool)
    .await?;
    Ok(IncomingPendingCountResponse { incoming_pending })
}

pub async fn get_friend_request(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    request_id: SnowflakeId,
) -> Result<FriendRequestResponse, ServiceError> {
    let request = sqlx::query_as::<_, FriendRequestView>(&format!(
        "SELECT {FRIEND_REQUEST_COLUMNS} FROM friend_requests \
         WHERE id = $1 AND (requester_id = $2 OR target_id = $2)"
    ))
    .bind(request_id)
    .bind(current_user)
    .fetch_optional(pool)
    .await?
    .ok_or(ServiceError::ContactRequestNotFound)?;
    Ok(FriendRequestResponse { request })
}

pub async fn list_friends(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    query: FriendListQuery,
) -> Result<FriendListResponse, ServiceError> {
    let limit = parse_limit(query.limit)?;
    let cursor = match query.cursor {
        Some(raw) => Some(decode_time_id_cursor(&raw)?),
        None => None,
    };
    let cursor_at = cursor.map(|(created_at, _)| created_at);
    let cursor_id = cursor.map(|(_, id)| id);
    let mut rows = sqlx::query_as::<_, FriendView>(
        "SELECT f.user_id, cr.remark, f.created_at \
         FROM ( \
           SELECT user_high AS user_id, created_at \
           FROM friendships WHERE user_low = $1 \
           UNION ALL \
           SELECT user_low AS user_id, created_at \
           FROM friendships WHERE user_high = $1 \
         ) f \
         LEFT JOIN contact_remarks cr \
           ON cr.owner_id = $1 AND cr.friend_id = f.user_id \
         WHERE ($2::timestamptz IS NULL \
                OR (f.created_at, f.user_id) < ($2::timestamptz, $3::bigint)) \
         ORDER BY f.created_at DESC, f.user_id DESC \
         LIMIT $4",
    )
    .bind(current_user)
    .bind(cursor_at)
    .bind(cursor_id)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|friend| encode_time_id_cursor(friend.created_at, friend.user_id))
    } else {
        None
    };
    Ok(FriendListResponse {
        items: rows,
        has_more,
        next_cursor,
    })
}

pub async fn list_friend_ids(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
) -> Result<FriendIdListResponse, ServiceError> {
    list_friend_ids_snapshot(pool, current_user)
        .await
        .map_err(|_| {
            tracing::error!(code = "collaboration_relationship_snapshot_error");
            ServiceError::DependencyUnavailable
        })
}

async fn list_friend_ids_snapshot(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
) -> Result<FriendIdListResponse, sqlx::Error> {
    let mut tx = begin_read_snapshot(pool).await?;
    let snapshot_cursor: Option<i64> =
        sqlx::query_scalar("SELECT change_seq FROM relationship_versions WHERE owner_id = $1")
            .bind(current_user)
            .fetch_optional(&mut *tx)
            .await?;
    let friend_ids: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT user_id FROM ( \
           SELECT user_high AS user_id FROM friendships WHERE user_low = $1 \
           UNION ALL \
           SELECT user_low AS user_id FROM friendships WHERE user_high = $1 \
         ) f ORDER BY user_id ASC",
    )
    .bind(current_user)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(FriendIdListResponse {
        friend_ids,
        snapshot_cursor: snapshot_cursor.unwrap_or(0).to_string(),
    })
}

pub async fn list_friend_changes(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    query: FriendChangeListQuery,
) -> Result<FriendChangeListResponse, ServiceError> {
    let limit = parse_limit(query.limit)?;
    let cursor = parse_change_cursor(query.cursor.as_deref())?;
    let mut rows = sqlx::query_as::<_, FriendChangeView>(
        "SELECT change_seq::text AS change_seq, target_id AS user_id, change, remark, \
                subject_created_at AS created_at, changed_at AS occurred_at \
         FROM relationship_changes \
         WHERE owner_id = $1 AND relation = 'friend' AND change_seq > $2 \
         ORDER BY relationship_changes.change_seq ASC \
         LIMIT $3",
    )
    .bind(current_user)
    .bind(cursor)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = rows.last().map(|change| change.change_seq.clone());
    Ok(FriendChangeListResponse {
        items: rows,
        has_more,
        next_cursor,
    })
}

pub async fn get_friend(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    friend_id: SnowflakeId,
) -> Result<FriendView, ServiceError> {
    let (low, high) = normalized_pair(current_user, friend_id);
    let row: Option<(Option<String>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT cr.remark, f.created_at \
         FROM friendships f \
         LEFT JOIN contact_remarks cr \
           ON cr.owner_id = $1 AND cr.friend_id = $2 \
         WHERE f.user_low = $3 AND f.user_high = $4",
    )
    .bind(current_user)
    .bind(friend_id)
    .bind(low)
    .bind(high)
    .fetch_optional(pool)
    .await?;
    let Some((remark, created_at)) = row else {
        return Err(ServiceError::ContactNotFound);
    };
    Ok(FriendView {
        user_id: friend_id,
        remark,
        created_at,
    })
}

pub async fn is_friend(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    friend_id: SnowflakeId,
) -> Result<IsFriendResponse, ServiceError> {
    let (low, high) = normalized_pair(current_user, friend_id);
    let is_friend: bool = sqlx::query_scalar(
        "SELECT EXISTS ( \
           SELECT 1 FROM friendships WHERE user_low = $1 AND user_high = $2 \
         )",
    )
    .bind(low)
    .bind(high)
    .fetch_one(pool)
    .await?;
    Ok(IsFriendResponse { is_friend })
}

pub async fn friend_status_batch(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    targets: &[SnowflakeId],
) -> Result<FriendStatusResponse, ServiceError> {
    if targets.is_empty() || targets.len() > 100 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut seen = std::collections::HashSet::with_capacity(targets.len());
    if targets
        .iter()
        .any(|target| *target == current_user || !seen.insert(*target))
    {
        return Err(ServiceError::InvalidRequest);
    }
    let rows: Vec<(SnowflakeId, bool)> = sqlx::query_as(
        "SELECT t.target_id, EXISTS ( \
           SELECT 1 FROM friendships f \
           WHERE f.user_low = LEAST($1::bigint, t.target_id) \
             AND f.user_high = GREATEST($1::bigint, t.target_id) \
         ) AS is_friend \
         FROM unnest($2::bigint[]) WITH ORDINALITY AS t(target_id, ord) \
         ORDER BY t.ord",
    )
    .bind(current_user)
    .bind(targets)
    .fetch_all(pool)
    .await?;
    if rows.len() != targets.len() {
        return Err(ServiceError::Internal);
    }
    Ok(FriendStatusResponse {
        items: rows
            .into_iter()
            .map(|(user_id, is_friend)| FriendStatusItem { user_id, is_friend })
            .collect(),
    })
}

pub async fn list_blocks(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    query: BlockListQuery,
) -> Result<BlockListResponse, ServiceError> {
    let limit = parse_limit(query.limit)?;
    let cursor = match query.cursor {
        Some(raw) => Some(decode_time_id_cursor(&raw)?),
        None => None,
    };
    let cursor_at = cursor.map(|(created_at, _)| created_at);
    let cursor_id = cursor.map(|(_, id)| id);
    let mut rows = sqlx::query_as::<_, BlockView>(
        "SELECT blocked_id AS user_id, created_at \
         FROM user_blocks \
         WHERE owner_id = $1 \
           AND ($2::timestamptz IS NULL \
                OR (created_at, blocked_id) < ($2::timestamptz, $3::bigint)) \
         ORDER BY created_at DESC, blocked_id DESC \
         LIMIT $4",
    )
    .bind(current_user)
    .bind(cursor_at)
    .bind(cursor_id)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|block| encode_time_id_cursor(block.created_at, block.user_id))
    } else {
        None
    };
    Ok(BlockListResponse {
        items: rows,
        has_more,
        next_cursor,
    })
}

pub async fn list_block_ids(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
) -> Result<BlockIdListResponse, ServiceError> {
    list_block_ids_snapshot(pool, current_user)
        .await
        .map_err(|_| {
            tracing::error!(code = "collaboration_relationship_snapshot_error");
            ServiceError::DependencyUnavailable
        })
}

async fn list_block_ids_snapshot(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
) -> Result<BlockIdListResponse, sqlx::Error> {
    let mut tx = begin_read_snapshot(pool).await?;
    let snapshot_cursor: Option<i64> =
        sqlx::query_scalar("SELECT change_seq FROM relationship_versions WHERE owner_id = $1")
            .bind(current_user)
            .fetch_optional(&mut *tx)
            .await?;
    let blocked_user_ids: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT blocked_id FROM user_blocks WHERE owner_id = $1 ORDER BY blocked_id ASC",
    )
    .bind(current_user)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(BlockIdListResponse {
        blocked_user_ids,
        snapshot_cursor: snapshot_cursor.unwrap_or(0).to_string(),
    })
}

pub async fn list_block_changes(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    query: BlockChangeListQuery,
) -> Result<BlockChangeListResponse, ServiceError> {
    let limit = parse_limit(query.limit)?;
    let cursor = parse_change_cursor(query.cursor.as_deref())?;
    let mut rows = sqlx::query_as::<_, BlockChangeView>(
        "SELECT change_seq::text AS change_seq, target_id AS user_id, change, \
                subject_created_at AS created_at, changed_at AS occurred_at \
         FROM relationship_changes \
         WHERE owner_id = $1 AND relation = 'block' AND change_seq > $2 \
         ORDER BY relationship_changes.change_seq ASC \
         LIMIT $3",
    )
    .bind(current_user)
    .bind(cursor)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = rows.last().map(|change| change.change_seq.clone());
    Ok(BlockChangeListResponse {
        items: rows,
        has_more,
        next_cursor,
    })
}

pub async fn get_block(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    blocked_id: SnowflakeId,
) -> Result<BlockView, ServiceError> {
    let block = sqlx::query_as::<_, BlockView>(
        "SELECT blocked_id AS user_id, created_at \
         FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2",
    )
    .bind(current_user)
    .bind(blocked_id)
    .fetch_optional(pool)
    .await?
    .ok_or(ServiceError::BlockNotFound)?;
    Ok(block)
}

pub async fn set_remark(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    friend_id: SnowflakeId,
    remark: String,
) -> Result<RemarkResponse, ServiceError> {
    if remark.chars().count() > MAX_REMARK_CHARS {
        return Err(ServiceError::InvalidRequest);
    }
    let (low, high) = normalized_pair(current_user, friend_id);
    let mut tx = pool.begin().await?;
    lock_contact_pair(&mut tx, low, high).await?;
    if block_exists(&mut tx, current_user, friend_id).await? {
        return Err(ServiceError::FriendshipRequired);
    }
    let friendship_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT created_at FROM friendships WHERE user_low = $1 AND user_high = $2",
    )
    .bind(low)
    .bind(high)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(friendship_created_at) = friendship_created_at else {
        return Err(ServiceError::FriendshipRequired);
    };
    let existing: Option<String> = sqlx::query_scalar(
        "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
    )
    .bind(current_user)
    .bind(friend_id)
    .fetch_optional(&mut *tx)
    .await?;
    let desired = if remark.is_empty() {
        None
    } else {
        Some(remark)
    };
    if existing == desired {
        tx.commit().await?;
        return Ok(RemarkResponse {
            user_id: friend_id,
            remark: desired,
        });
    }
    if let Some(remark) = desired.as_deref() {
        sqlx::query(
            "INSERT INTO contact_remarks (owner_id, friend_id, remark, updated_at) \
             VALUES ($1, $2, $3, now()) \
             ON CONFLICT (owner_id, friend_id) DO UPDATE \
             SET remark = EXCLUDED.remark, updated_at = now()",
        )
        .bind(current_user)
        .bind(friend_id)
        .bind(remark)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query("DELETE FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2")
            .bind(current_user)
            .bind(friend_id)
            .execute(&mut *tx)
            .await?;
    }
    record_owner_relationship_event(
        &mut tx,
        current_user,
        friend_id,
        "friend",
        "update",
        desired.as_deref(),
        friendship_created_at,
    )
    .await?;
    tx.commit().await?;
    Ok(RemarkResponse {
        user_id: friend_id,
        remark: desired,
    })
}

pub async fn remove_friend(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    friend_id: SnowflakeId,
) -> Result<(), ServiceError> {
    if current_user == friend_id {
        return Ok(());
    }
    let (low, high) = normalized_pair(current_user, friend_id);
    let mut tx = pool.begin().await?;
    lock_contact_pair(&mut tx, low, high).await?;
    let friendship_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "DELETE FROM friendships WHERE user_low = $1 AND user_high = $2 \
         RETURNING created_at",
    )
    .bind(low)
    .bind(high)
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM contact_remarks \
         WHERE (owner_id = $1 AND friend_id = $2) OR (owner_id = $2 AND friend_id = $1)",
    )
    .bind(current_user)
    .bind(friend_id)
    .execute(&mut *tx)
    .await?;
    if let Some(created_at) = friendship_created_at {
        record_friend_delete(&mut tx, low, high, created_at).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn block_user(
    pool: &sqlx::PgPool,
    identity: &IdentityClient,
    current_user: SnowflakeId,
    target: SnowflakeId,
) -> Result<(), ServiceError> {
    if target == current_user {
        return Err(ServiceError::InvalidRequest);
    }
    let found = identity.existing_users(&[target]).await?;
    if !found.contains(&target) {
        return Err(ServiceError::UserNotFound);
    }
    let (low, high) = normalized_pair(current_user, target);
    let mut tx = pool.begin().await?;
    lock_contact_pair(&mut tx, low, high).await?;
    let block_existed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2)",
    )
    .bind(current_user)
    .bind(target)
    .fetch_one(&mut *tx)
    .await?;
    let friendship_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT created_at FROM friendships WHERE user_low = $1 AND user_high = $2",
    )
    .bind(low)
    .bind(high)
    .fetch_optional(&mut *tx)
    .await?;
    let mut owner_ids = Vec::new();
    if !block_existed {
        owner_ids.push(current_user);
    }
    if friendship_created_at.is_some() {
        owner_ids.push(low);
        owner_ids.push(high);
    }
    if !owner_ids.is_empty() {
        lock_owner_versions(&mut tx, &owner_ids).await?;
    }
    if !block_existed {
        let block_created_at: DateTime<Utc> = sqlx::query_scalar(
            "INSERT INTO user_blocks (owner_id, blocked_id) VALUES ($1, $2) \
             RETURNING created_at",
        )
        .bind(current_user)
        .bind(target)
        .fetch_one(&mut *tx)
        .await?;
        record_owner_relationship_event(
            &mut tx,
            current_user,
            target,
            "block",
            "insert",
            None,
            block_created_at,
        )
        .await?;
    }
    if let Some(created_at) = friendship_created_at {
        sqlx::query("DELETE FROM friendships WHERE user_low = $1 AND user_high = $2")
            .bind(low)
            .bind(high)
            .execute(&mut *tx)
            .await?;
        record_friend_delete(&mut tx, low, high, created_at).await?;
    }
    sqlx::query(
        "DELETE FROM contact_remarks \
         WHERE (owner_id = $1 AND friend_id = $2) OR (owner_id = $2 AND friend_id = $1)",
    )
    .bind(current_user)
    .bind(target)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE friend_requests \
         SET status = CASE WHEN requester_id = $1 THEN 'cancelled' ELSE 'rejected' END, \
             resolved_at = now() \
         WHERE status = 'pending' \
           AND LEAST(requester_id, target_id) = $2 \
           AND GREATEST(requester_id, target_id) = $3",
    )
    .bind(current_user)
    .bind(low)
    .bind(high)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn unblock_user(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    target: SnowflakeId,
) -> Result<(), ServiceError> {
    let (low, high) = normalized_pair(current_user, target);
    let mut tx = pool.begin().await?;
    lock_contact_pair(&mut tx, low, high).await?;
    let block_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT created_at FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2",
    )
    .bind(current_user)
    .bind(target)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(block_created_at) = block_created_at else {
        tx.commit().await?;
        return Ok(());
    };
    lock_owner_versions(&mut tx, &[current_user]).await?;
    sqlx::query("DELETE FROM user_blocks WHERE owner_id = $1 AND blocked_id = $2")
        .bind(current_user)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    record_owner_relationship_event(
        &mut tx,
        current_user,
        target,
        "block",
        "delete",
        None,
        block_created_at,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn import_friends(
    pool: &sqlx::PgPool,
    identity: &IdentityClient,
    current_user: SnowflakeId,
    input: ContactImportInput,
) -> Result<ContactBatchResponse, ServiceError> {
    validate_batch_user_ids(&input.user_ids)?;
    if !identity.is_platform_admin(current_user).await? {
        return Err(ServiceError::Forbidden);
    }
    let existing = identity.existing_users(&input.user_ids).await?;
    let mut pairs = Vec::new();
    for target in &input.user_ids {
        if *target != current_user && existing.contains(target) {
            pairs.push(normalized_pair(current_user, *target));
        }
    }
    pairs.sort_unstable();
    pairs.dedup();

    let mut tx = pool.begin().await?;
    for (low, high) in &pairs {
        lock_contact_pair(&mut tx, *low, *high).await?;
    }

    let mut plans = Vec::with_capacity(input.user_ids.len());
    let mut owner_ids = Vec::new();
    for target in &input.user_ids {
        if *target == current_user {
            plans.push(ImportRowPlan::Error("invalid_request"));
            continue;
        }
        if !existing.contains(target) {
            plans.push(ImportRowPlan::Error("user_not_found"));
            continue;
        }
        if block_exists(&mut tx, current_user, *target).await? {
            plans.push(ImportRowPlan::Error("friend_request_unavailable"));
            continue;
        }
        if friendship_exists(&mut tx, current_user, *target).await? {
            plans.push(ImportRowPlan::AlreadyFriends);
        } else {
            plans.push(ImportRowPlan::New);
            owner_ids.push(current_user);
            owner_ids.push(*target);
        }
    }
    if !owner_ids.is_empty() {
        lock_owner_versions(&mut tx, &owner_ids).await?;
    }

    let mut results = Vec::with_capacity(input.user_ids.len());
    for (target, plan) in input.user_ids.iter().zip(plans) {
        match plan {
            ImportRowPlan::Error(code) => results.push(ContactBatchResult {
                user_id: *target,
                outcome: "error",
                code: Some(code),
            }),
            ImportRowPlan::AlreadyFriends => results.push(ContactBatchResult {
                user_id: *target,
                outcome: "already_friends",
                code: None,
            }),
            ImportRowPlan::New => {
                let (low, high) = normalized_pair(current_user, *target);
                let created_at: DateTime<Utc> = sqlx::query_scalar(
                    "INSERT INTO friendships (user_low, user_high) VALUES ($1, $2) \
                     RETURNING created_at",
                )
                .bind(low)
                .bind(high)
                .fetch_one(&mut *tx)
                .await?;
                record_friend_insert(&mut tx, low, high, created_at).await?;
                sqlx::query(
                    "UPDATE friend_requests \
                     SET status = 'accepted', resolved_at = now() \
                     WHERE status = 'pending' \
                       AND ((requester_id = $1 AND target_id = $2) \
                         OR (requester_id = $2 AND target_id = $1))",
                )
                .bind(low)
                .bind(high)
                .execute(&mut *tx)
                .await?;
                results.push(ContactBatchResult {
                    user_id: *target,
                    outcome: "created",
                    code: None,
                });
            }
        }
    }
    tx.commit().await?;
    Ok(ContactBatchResponse { results })
}

pub async fn update_contact_remarks(
    pool: &sqlx::PgPool,
    current_user: SnowflakeId,
    input: ContactBatchRemarkInput,
) -> Result<ContactBatchResponse, ServiceError> {
    validate_batch_user_ids(&input.user_ids)?;
    if input.remark.chars().count() > MAX_REMARK_CHARS {
        return Err(ServiceError::InvalidRequest);
    }
    let desired = if input.remark.is_empty() {
        None
    } else {
        Some(input.remark.clone())
    };
    let mut pairs = Vec::new();
    for target in &input.user_ids {
        if *target != current_user {
            pairs.push(normalized_pair(current_user, *target));
        }
    }
    pairs.sort_unstable();
    pairs.dedup();

    let mut tx = pool.begin().await?;
    for (low, high) in &pairs {
        lock_contact_pair(&mut tx, *low, *high).await?;
    }

    let mut plans = Vec::with_capacity(input.user_ids.len());
    for target in &input.user_ids {
        if *target == current_user {
            plans.push(UpdateRowPlan::Error("friendship_required"));
            continue;
        }
        if block_exists(&mut tx, current_user, *target).await? {
            plans.push(UpdateRowPlan::Error("friendship_required"));
            continue;
        }
        let (low, high) = normalized_pair(current_user, *target);
        let friendship_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT created_at FROM friendships WHERE user_low = $1 AND user_high = $2",
        )
        .bind(low)
        .bind(high)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(friendship_created_at) = friendship_created_at else {
            plans.push(UpdateRowPlan::Error("friendship_required"));
            continue;
        };
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT remark FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
        )
        .bind(current_user)
        .bind(target)
        .fetch_optional(&mut *tx)
        .await?;
        if existing == desired {
            plans.push(UpdateRowPlan::Unchanged);
        } else {
            plans.push(UpdateRowPlan::Updated(friendship_created_at));
        }
    }
    if plans
        .iter()
        .any(|plan| matches!(plan, UpdateRowPlan::Updated(_)))
    {
        lock_owner_versions(&mut tx, &[current_user]).await?;
    }

    let mut results = Vec::with_capacity(input.user_ids.len());
    for (target, plan) in input.user_ids.iter().zip(plans) {
        match plan {
            UpdateRowPlan::Error(code) => results.push(ContactBatchResult {
                user_id: *target,
                outcome: "error",
                code: Some(code),
            }),
            UpdateRowPlan::Unchanged => results.push(ContactBatchResult {
                user_id: *target,
                outcome: "unchanged",
                code: None,
            }),
            UpdateRowPlan::Updated(friendship_created_at) => {
                if let Some(remark) = desired.as_deref() {
                    sqlx::query(
                        "INSERT INTO contact_remarks (owner_id, friend_id, remark, updated_at) \
                         VALUES ($1, $2, $3, now()) \
                         ON CONFLICT (owner_id, friend_id) DO UPDATE \
                         SET remark = EXCLUDED.remark, updated_at = now()",
                    )
                    .bind(current_user)
                    .bind(target)
                    .bind(remark)
                    .execute(&mut *tx)
                    .await?;
                } else {
                    sqlx::query(
                        "DELETE FROM contact_remarks WHERE owner_id = $1 AND friend_id = $2",
                    )
                    .bind(current_user)
                    .bind(target)
                    .execute(&mut *tx)
                    .await?;
                }
                record_owner_relationship_event(
                    &mut tx,
                    current_user,
                    *target,
                    "friend",
                    "update",
                    desired.as_deref(),
                    friendship_created_at,
                )
                .await?;
                results.push(ContactBatchResult {
                    user_id: *target,
                    outcome: "updated",
                    code: None,
                });
            }
        }
    }
    tx.commit().await?;
    Ok(ContactBatchResponse { results })
}

#[cfg(test)]
mod tests {
    use super::*;
    use syncwave_platform::id::{IdGenerator, IdNamespace};

    #[test]
    fn relationship_cursors_use_decimal_snowflake_ids_and_reject_invalid_values() {
        let generator = IdGenerator::new(IdNamespace::Test, 1).expect("test id generator");
        let request_id = generator.next().expect("request id");
        let created_at = DateTime::from_timestamp_micros(1_700_000_000_000_000).expect("timestamp");

        let cursor = encode_time_id_cursor(created_at, request_id);
        assert_eq!(
            decode_time_id_cursor(&cursor).expect("relationship cursor"),
            (created_at, request_id)
        );
        assert!(matches!(
            decode_time_id_cursor("not-hex"),
            Err(ServiceError::InvalidCursor)
        ));
        let missing_separator = hex::encode(created_at.timestamp_micros().to_string());
        assert!(matches!(
            decode_time_id_cursor(&missing_separator),
            Err(ServiceError::InvalidCursor)
        ));
        let legacy_uuid = hex::encode(format!(
            "{}:0190a5c4-7b4e-7c3a-9f2e-1d2c3b4a5f60",
            created_at.timestamp_micros()
        ));
        assert!(matches!(
            decode_time_id_cursor(&legacy_uuid),
            Err(ServiceError::InvalidCursor)
        ));
        let invalid_timestamp = hex::encode(format!("not-a-timestamp:{request_id}"));
        assert!(matches!(
            decode_time_id_cursor(&invalid_timestamp),
            Err(ServiceError::InvalidCursor)
        ));
    }
}
