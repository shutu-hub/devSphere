use crate::message_store::MessageStore;
use crate::service::{add_control_event, current_sequence_for_write, ServiceError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::{HashMap, HashSet};
use syncwave_platform::id::SnowflakeId;

const DEFAULT_CONVERSATION_LIMIT: i64 = 50;
const MAX_CONVERSATION_LIMIT: i64 = 200;
const MAX_EX_BYTES: usize = 4096;
const MAX_DESTRUCT_TIME: i32 = 2_592_000;
const MAX_OFFLINE_PUSH_CANDIDATES: usize = 1000;

const CONVERSATION_SELECT: &str = r#"
SELECT
    r.id AS room_id,
    r.type AS kind,
    r.name,
    r.last_activity_at,
    rm.membership_epoch,
    rm.preferences_version,
    rm.pinned,
    rm.recv_msg_opt,
    rm.attached_info,
    rm.is_private_chat,
    rm.ex,
    rm.is_msg_destruct,
    rm.msg_destruct_time,
    rm.latest_msg_destruct_time,
    GREATEST(rm.join_seq, rm.min_seq) AS min_seq,
    r.last_seq AS max_seq,
    rm.last_read_seq,
    COALESCE((
        SELECT count(*)
        FROM messages unread
        WHERE unread.room_id = r.id
          AND unread.room_seq > GREATEST(rm.join_seq, rm.min_seq, rm.last_read_seq)
          AND unread.room_seq <= r.last_seq
          AND unread.recalled_at IS NULL
          AND NOT EXISTS (
              SELECT 1 FROM message_user_deletions d
              WHERE d.user_id = $1 AND d.message_id = unread.id
          )
          AND COALESCE((unread.options->>'is_unread_count')::boolean, true)
    ), 0) AS unread_count,
    CASE
        WHEN r.type = 'group' THEN COALESCE((
            SELECT
                (CASE WHEN COALESCE(bool_or(unread.at_all), false) THEN 2 ELSE 0 END)
                | (CASE WHEN COALESCE(bool_or($1 = ANY(unread.at_user_id_list)), false) THEN 1 ELSE 0 END)
            FROM messages unread
            WHERE unread.room_id = r.id
              AND unread.room_seq > GREATEST(rm.join_seq, rm.min_seq, rm.last_read_seq)
              AND unread.room_seq <= r.last_seq
              AND unread.recalled_at IS NULL
              AND NOT EXISTS (
                  SELECT 1 FROM message_user_deletions d
                  WHERE d.user_id = $1 AND d.message_id = unread.id
              )
              AND COALESCE((unread.options->>'is_unread_count')::boolean, true)
        ), 0)::integer
        ELSE 0
    END AS group_at_type,
    (rm.hidden AND r.last_seq <= GREATEST(rm.join_seq, rm.min_seq, rm.hidden_through_seq)) AS hidden,
    lm.id AS latest_message_id,
    lm.room_seq AS latest_message_room_seq,
    lm.sender_id AS latest_message_sender_id,
    lm.content_type AS latest_message_content_type,
    lm.content AS latest_message_content,
    lm.version AS latest_message_version,
    lm.recalled_at AS latest_message_recalled_at,
    lm.recalled_by AS latest_message_recalled_by,
    lm.created_at AS latest_message_created_at,
    lm.updated_at AS latest_message_updated_at
FROM rooms r
JOIN room_members rm
  ON rm.room_id = r.id
 AND rm.user_id = $1
 AND rm.left_at IS NULL
LEFT JOIN LATERAL (
    SELECT lm.*
    FROM messages lm
    WHERE lm.room_id = r.id
      AND lm.room_seq > GREATEST(rm.join_seq, rm.min_seq)
      AND lm.room_seq <= r.last_seq
      AND NOT EXISTS (
          SELECT 1 FROM message_user_deletions d
          WHERE d.user_id = $1 AND d.message_id = lm.id
      )
    ORDER BY lm.room_seq DESC
    LIMIT 1
) lm ON true
WHERE r.status = 'active'
"#;

#[derive(Debug, Clone, Serialize)]
pub struct ConversationLatestMessage {
    pub message_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub content_type: String,
    pub content: String,
    pub message_version: i32,
    pub recalled_at: Option<DateTime<Utc>>,
    pub recalled_by: Option<SnowflakeId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationView {
    pub room_id: SnowflakeId,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: Option<String>,
    pub last_activity_at: DateTime<Utc>,
    pub membership_epoch: i64,
    pub preferences_version: i64,
    pub pinned: bool,
    pub recv_msg_opt: i16,
    pub attached_info: String,
    pub is_private_chat: bool,
    pub ex: String,
    pub is_msg_destruct: bool,
    pub msg_destruct_time: i32,
    pub latest_msg_destruct_time: Option<DateTime<Utc>>,
    pub min_seq: i64,
    pub max_seq: i64,
    pub last_read_seq: i64,
    pub unread_count: i64,
    pub group_at_type: i32,
    pub hidden: bool,
    pub latest_message: Option<ConversationLatestMessage>,
}

#[derive(Debug, Serialize)]
pub struct ConversationListResponse {
    pub items: Vec<ConversationView>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct ConversationAllResponse {
    pub items: Vec<ConversationView>,
    pub snapshot_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct ConversationIdsResponse {
    pub room_ids: Vec<SnowflakeId>,
    pub snapshot_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflinePushCandidatesRequest {
    pub room_id: SnowflakeId,
    pub user_ids: Vec<SnowflakeId>,
}

#[derive(Debug, Serialize)]
pub struct OfflinePushCandidatesResponse {
    pub user_ids: Vec<SnowflakeId>,
}

#[derive(Debug, Serialize)]
pub struct ConversationUpdateAllResponse {
    pub updated_count: i64,
    pub unchanged_count: i64,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ConversationChangeItem {
    Active(ConversationView),
    Removed {
        room_id: SnowflakeId,
        removed: bool,
        membership_epoch: i64,
    },
}

#[derive(Debug, Serialize)]
pub struct ConversationChangesResponse {
    pub items: Vec<ConversationChangeItem>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug)]
pub enum ConversationReadTarget {
    All,
    Sequence(i64),
    Messages(Vec<SnowflakeId>),
}

#[derive(Debug, Serialize)]
pub struct ConversationReadState {
    pub room_id: SnowflakeId,
    pub min_seq: i64,
    pub max_seq: i64,
    pub last_read_seq: i64,
    pub unread_count: i64,
    pub preferences_version: i64,
    pub membership_epoch: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct ReadStateRow {
    room_id: SnowflakeId,
    min_seq: i64,
    persisted_max_seq: i64,
    last_read_seq: i64,
    unread_count: i64,
    preferences_version: i64,
    membership_epoch: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct ReadLockRow {
    membership_epoch: i64,
    preferences_version: i64,
    join_seq: i64,
    min_seq: i64,
    last_read_seq: i64,
    persisted_max_seq: i64,
    acl_version: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct ReadMessageRow {
    room_seq: i64,
    recalled_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversationSettingsInput {
    #[serde(default)]
    pub recv_msg_opt: Option<i16>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub attached_info: Option<String>,
    #[serde(default)]
    pub is_private_chat: Option<bool>,
    #[serde(default)]
    pub ex: Option<String>,
    #[serde(default)]
    pub is_msg_destruct: Option<bool>,
    #[serde(default)]
    pub msg_destruct_time: Option<i32>,
    #[serde(default)]
    pub expected_membership_epoch: Option<i64>,
    #[serde(default)]
    pub expected_preferences_version: Option<i64>,
    #[serde(default, deserialize_with = "present_value")]
    pub group_at_type: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    pub min_seq: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    pub max_seq: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    pub last_read_seq: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    pub unread_count: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    pub hidden: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    pub latest_msg_destruct_time: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    pub membership_epoch: Option<Value>,
    #[serde(default, deserialize_with = "present_value")]
    pub preferences_version: Option<Value>,
}

fn present_value<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Value::deserialize(deserializer)?))
}

impl ConversationSettingsInput {
    fn has_read_only_field(&self) -> bool {
        self.group_at_type.is_some()
            || self.min_seq.is_some()
            || self.max_seq.is_some()
            || self.last_read_seq.is_some()
            || self.unread_count.is_some()
            || self.hidden.is_some()
            || self.latest_msg_destruct_time.is_some()
            || self.membership_epoch.is_some()
            || self.preferences_version.is_some()
    }

    fn has_writable_field(&self) -> bool {
        self.recv_msg_opt.is_some()
            || self.pinned.is_some()
            || self.attached_info.is_some()
            || self.is_private_chat.is_some()
            || self.ex.is_some()
            || self.is_msg_destruct.is_some()
            || self.msg_destruct_time.is_some()
    }
}

#[derive(Debug, sqlx::FromRow)]
struct ConversationSettingsRow {
    membership_epoch: i64,
    preferences_version: i64,
    recv_msg_opt: i16,
    pinned: bool,
    attached_info: String,
    is_private_chat: bool,
    ex: String,
    is_msg_destruct: bool,
    msg_destruct_time: i32,
    kind: String,
    acl_version: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct ConversationMaintenanceRow {
    room_id: SnowflakeId,
    membership_epoch: i64,
    join_seq: i64,
    min_seq: i64,
    last_read_seq: i64,
    hidden: bool,
    hidden_through_seq: i64,
    persisted_max_seq: i64,
    acl_version: i64,
}

#[derive(Debug, Serialize)]
pub struct ConversationClearAllResponse {
    pub cleared_count: i64,
    pub unchanged_count: i64,
}

#[derive(Debug, Serialize)]
pub struct RoomMessageMaxSeqResponse {
    pub room_id: SnowflakeId,
    pub max_seq: i64,
}

#[derive(Debug)]
pub struct BatchConversationUpdate {
    pub room_id: SnowflakeId,
    pub settings: ConversationSettingsInput,
}

#[derive(Debug)]
pub struct BatchConversationUpdateOutcome {
    pub room_id: SnowflakeId,
    pub result: Result<ConversationView, ServiceError>,
}

#[derive(Debug, sqlx::FromRow)]
struct ConversationRow {
    room_id: SnowflakeId,
    kind: String,
    name: Option<String>,
    last_activity_at: DateTime<Utc>,
    membership_epoch: i64,
    preferences_version: i64,
    pinned: bool,
    recv_msg_opt: i16,
    attached_info: String,
    is_private_chat: bool,
    ex: String,
    is_msg_destruct: bool,
    msg_destruct_time: i32,
    latest_msg_destruct_time: Option<DateTime<Utc>>,
    min_seq: i64,
    max_seq: i64,
    last_read_seq: i64,
    unread_count: i64,
    group_at_type: i32,
    hidden: bool,
    latest_message_id: Option<SnowflakeId>,
    latest_message_room_seq: Option<i64>,
    latest_message_sender_id: Option<SnowflakeId>,
    latest_message_content_type: Option<String>,
    latest_message_content: Option<String>,
    latest_message_version: Option<i32>,
    latest_message_recalled_at: Option<DateTime<Utc>>,
    latest_message_recalled_by: Option<SnowflakeId>,
    latest_message_created_at: Option<DateTime<Utc>>,
    latest_message_updated_at: Option<DateTime<Utc>>,
}

impl ConversationRow {
    fn latest_message(&self) -> Option<ConversationLatestMessage> {
        Some(ConversationLatestMessage {
            message_id: self.latest_message_id?,
            room_seq: self.latest_message_room_seq?,
            sender_id: self.latest_message_sender_id?,
            content_type: self.latest_message_content_type.clone()?,
            content: self.latest_message_content.clone()?,
            message_version: self.latest_message_version?,
            recalled_at: self.latest_message_recalled_at,
            recalled_by: self.latest_message_recalled_by,
            created_at: self.latest_message_created_at?,
            updated_at: self.latest_message_updated_at?,
        })
    }

    fn into_view(self) -> ConversationView {
        let latest_message = self.latest_message();
        ConversationView {
            room_id: self.room_id,
            kind: self.kind,
            name: self.name,
            last_activity_at: self.last_activity_at,
            membership_epoch: self.membership_epoch,
            preferences_version: self.preferences_version,
            pinned: self.pinned,
            recv_msg_opt: self.recv_msg_opt,
            attached_info: self.attached_info,
            is_private_chat: self.is_private_chat,
            ex: self.ex,
            is_msg_destruct: self.is_msg_destruct,
            msg_destruct_time: self.msg_destruct_time,
            latest_msg_destruct_time: self.latest_msg_destruct_time,
            min_seq: self.min_seq,
            max_seq: self.max_seq,
            last_read_seq: self.last_read_seq,
            unread_count: self.unread_count,
            group_at_type: self.group_at_type,
            hidden: self.hidden,
            latest_message,
        }
    }
}

#[derive(Debug, sqlx::FromRow)]
struct ControlEventRow {
    control_seq: i64,
    room_id: SnowflakeId,
    membership_epoch: i64,
}

#[derive(Debug, Clone, Copy)]
struct ConversationCursor {
    pinned: bool,
    last_activity_at: DateTime<Utc>,
    room_id: SnowflakeId,
}

fn validate_kind(kind: Option<&str>) -> Result<(), ServiceError> {
    if let Some(kind) = kind {
        if !matches!(kind, "direct" | "group") {
            return Err(ServiceError::InvalidRequest);
        }
    }
    Ok(())
}

pub fn validate_offline_push_candidates_request(
    request: &OfflinePushCandidatesRequest,
) -> Result<(), ServiceError> {
    if request.user_ids.is_empty() || request.user_ids.len() > MAX_OFFLINE_PUSH_CANDIDATES {
        return Err(ServiceError::InvalidRequest);
    }
    let mut seen = HashSet::with_capacity(request.user_ids.len());
    if request
        .user_ids
        .iter()
        .any(|user_id| !seen.insert(*user_id))
    {
        return Err(ServiceError::InvalidRequest);
    }
    Ok(())
}

fn parse_limit(limit: Option<i64>) -> Result<i64, ServiceError> {
    let limit = limit.unwrap_or(DEFAULT_CONVERSATION_LIMIT);
    if !(1..=MAX_CONVERSATION_LIMIT).contains(&limit) {
        return Err(ServiceError::InvalidRequest);
    }
    Ok(limit)
}

fn encode_cursor(
    user_id: SnowflakeId,
    pinned: bool,
    at: DateTime<Utc>,
    room_id: SnowflakeId,
) -> String {
    hex::encode(format!(
        "cv1:{user_id}:{}:{}:{room_id}",
        if pinned { 1 } else { 0 },
        at.timestamp_micros()
    ))
}

fn decode_cursor(
    expected_user: SnowflakeId,
    raw: &str,
) -> Result<ConversationCursor, ServiceError> {
    let bytes = hex::decode(raw).map_err(|_| ServiceError::InvalidCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| ServiceError::InvalidCursor)?;
    let mut parts = text.split(':');
    let version_ok = parts.next() == Some("cv1");
    let user_ok = parts
        .next()
        .and_then(|value| value.parse::<SnowflakeId>().ok())
        == Some(expected_user);
    if !version_ok || !user_ok {
        return Err(ServiceError::InvalidCursor);
    }
    let pinned = match parts.next() {
        Some("1") => true,
        Some("0") => false,
        _ => return Err(ServiceError::InvalidCursor),
    };
    let micros = parts
        .next()
        .ok_or(ServiceError::InvalidCursor)?
        .parse::<i64>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    let at = DateTime::from_timestamp_micros(micros).ok_or(ServiceError::InvalidCursor)?;
    let room_id = parts
        .next()
        .ok_or(ServiceError::InvalidCursor)?
        .parse::<SnowflakeId>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    if parts.next().is_some() {
        return Err(ServiceError::InvalidCursor);
    }
    Ok(ConversationCursor {
        pinned,
        last_activity_at: at,
        room_id,
    })
}

fn encode_changes_cursor(user_id: SnowflakeId, seq: i64) -> String {
    hex::encode(format!("cc1:{user_id}:{seq}"))
}

fn decode_changes_cursor(expected_user: SnowflakeId, raw: &str) -> Result<i64, ServiceError> {
    let bytes = hex::decode(raw).map_err(|_| ServiceError::InvalidCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| ServiceError::InvalidCursor)?;
    let mut parts = text.split(':');
    let version_ok = parts.next() == Some("cc1");
    let user_ok = parts
        .next()
        .and_then(|value| value.parse::<SnowflakeId>().ok())
        == Some(expected_user);
    if !version_ok || !user_ok {
        return Err(ServiceError::InvalidCursor);
    }
    let seq = parts
        .next()
        .ok_or(ServiceError::InvalidCursor)?
        .parse::<i64>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    if seq < 0 || parts.next().is_some() {
        return Err(ServiceError::InvalidCursor);
    }
    Ok(seq)
}

async fn fetch_rows<'e, E>(
    executor: E,
    user_id: SnowflakeId,
    kind: Option<&str>,
    pinned: Option<bool>,
    notify: Option<bool>,
    cursor: Option<ConversationCursor>,
    limit: i64,
    include_hidden: bool,
    room_filter: Option<SnowflakeId>,
) -> Result<Vec<ConversationRow>, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let cursor_pinned = cursor.map(|value| value.pinned);
    let cursor_at = cursor.map(|value| value.last_activity_at);
    let cursor_id = cursor.map(|value| value.room_id);
    let sql = format!(
        "WITH conversations AS ({CONVERSATION_SELECT}) \
         SELECT * FROM conversations \
         WHERE ($2::boolean IS NULL OR pinned = $2::boolean) \
           AND ($3::text IS NULL OR kind = $3::text) \
           AND ( \
               $4::boolean IS NULL \
               OR ($4::boolean AND recv_msg_opt = 0) \
               OR (NOT $4::boolean AND recv_msg_opt <> 0) \
           ) \
           AND ($5::boolean OR NOT hidden) \
           AND ($6::bigint IS NULL OR room_id = $6::bigint) \
           AND ( \
               $7::boolean IS NULL \
               OR (pinned, last_activity_at, room_id) < \
                  ($7::boolean, $8::timestamptz, $9::bigint) \
           ) \
         ORDER BY pinned DESC, last_activity_at DESC, room_id DESC \
         LIMIT $10"
    );
    sqlx::query_as::<_, ConversationRow>(&sql)
        .bind(user_id)
        .bind(pinned)
        .bind(kind)
        .bind(notify)
        .bind(include_hidden)
        .bind(room_filter)
        .bind(cursor_pinned)
        .bind(cursor_at)
        .bind(cursor_id)
        .bind(limit)
        .fetch_all(executor)
        .await
}

async fn rows_to_views(
    pool: &PgPool,
    message_store: &MessageStore,
    rows: Vec<ConversationRow>,
) -> Result<Vec<ConversationView>, ServiceError> {
    let mut views = Vec::with_capacity(rows.len());
    for mut row in rows {
        let current = current_sequence_for_write(pool, message_store, row.room_id).await?;
        row.max_seq = row.max_seq.max(current);
        views.push(row.into_view());
    }
    Ok(views)
}

async fn rows_to_views_from_store(
    rows: Vec<ConversationRow>,
    message_store: &MessageStore,
) -> Result<Vec<ConversationView>, ServiceError> {
    let mut views = Vec::with_capacity(rows.len());
    for mut row in rows {
        let current = message_store
            .current_sequence(row.room_id)
            .await
            .map_err(|_| ServiceError::MessageStateUnavailable)?;
        row.max_seq = row.max_seq.max(current);
        views.push(row.into_view());
    }
    Ok(views)
}

pub(crate) async fn sync_conversations_page(
    tx: &mut Transaction<'_, Postgres>,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    after_room: Option<SnowflakeId>,
    limit: i64,
) -> Result<(Vec<ConversationView>, bool, Option<SnowflakeId>), ServiceError> {
    if !(1..=MAX_CONVERSATION_LIMIT).contains(&limit) {
        return Err(ServiceError::InvalidRequest);
    }
    let mut rows = sqlx::query_as::<_, ConversationRow>(&format!(
        "WITH conversations AS ({CONVERSATION_SELECT}) \
         SELECT * FROM conversations \
         WHERE ($2::bigint IS NULL OR room_id > $2::bigint) \
         ORDER BY room_id ASC LIMIT $3"
    ))
    .bind(user_id)
    .bind(after_room)
    .bind(limit + 1)
    .fetch_all(&mut **tx)
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_after = rows.last().map(|row| row.room_id).or(after_room);
    let views = rows_to_views_from_store(rows, message_store).await?;
    Ok((views, has_more, next_after))
}

async fn fetch_current(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<Option<ConversationView>, ServiceError> {
    let rows = fetch_rows(
        pool,
        user_id,
        None,
        None,
        None,
        None,
        1,
        true,
        Some(room_id),
    )
    .await?;
    Ok(rows_to_views(pool, message_store, rows)
        .await?
        .into_iter()
        .next())
}

async fn ensure_active_conversation(
    pool: &PgPool,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<(), ServiceError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS ( \
            SELECT 1 FROM room_members rm \
            JOIN rooms r ON r.id = rm.room_id \
            WHERE rm.room_id = $1 AND rm.user_id = $2 AND rm.left_at IS NULL \
              AND r.status = 'active' \
         )",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    if exists {
        Ok(())
    } else {
        Err(ServiceError::ConversationNotFound)
    }
}

pub async fn list_conversations(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    kind: Option<String>,
    pinned: Option<bool>,
    notify: Option<bool>,
    cursor: Option<String>,
    limit: Option<i64>,
) -> Result<ConversationListResponse, ServiceError> {
    validate_kind(kind.as_deref())?;
    let limit = parse_limit(limit)?;
    let cursor = cursor
        .as_deref()
        .map(|raw| decode_cursor(user_id, raw))
        .transpose()?;
    let mut rows = fetch_rows(
        pool,
        user_id,
        kind.as_deref(),
        pinned,
        notify,
        cursor,
        limit + 1,
        false,
        None,
    )
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|row| encode_cursor(user_id, row.pinned, row.last_activity_at, row.room_id))
    } else {
        None
    };
    Ok(ConversationListResponse {
        items: rows_to_views(pool, message_store, rows).await?,
        next_cursor,
        has_more,
    })
}

pub async fn all_conversations(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    kind: Option<String>,
    pinned: Option<bool>,
    notify: Option<bool>,
) -> Result<ConversationAllResponse, ServiceError> {
    validate_kind(kind.as_deref())?;
    let rows = fetch_rows(
        pool,
        user_id,
        kind.as_deref(),
        pinned,
        notify,
        None,
        i64::MAX,
        false,
        None,
    )
    .await?;
    Ok(ConversationAllResponse {
        items: rows_to_views(pool, message_store, rows).await?,
        snapshot_at: Utc::now(),
    })
}

pub async fn conversation_ids(
    pool: &PgPool,
    user_id: SnowflakeId,
    kind: Option<String>,
    pinned: Option<bool>,
    notify: Option<bool>,
) -> Result<ConversationIdsResponse, ServiceError> {
    validate_kind(kind.as_deref())?;
    let rows = fetch_rows(
        pool,
        user_id,
        kind.as_deref(),
        pinned,
        notify,
        None,
        i64::MAX,
        false,
        None,
    )
    .await?;
    Ok(ConversationIdsResponse {
        room_ids: rows.into_iter().map(|row| row.room_id).collect(),
        snapshot_at: Utc::now(),
    })
}

pub async fn get_conversation(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<ConversationView, ServiceError> {
    fetch_current(pool, message_store, user_id, room_id)
        .await?
        .ok_or(ServiceError::ConversationNotFound)
}

pub async fn owner_conversations(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    kind: Option<String>,
    pinned: Option<bool>,
    notify: Option<bool>,
    cursor: Option<String>,
    limit: Option<i64>,
) -> Result<ConversationListResponse, ServiceError> {
    validate_kind(kind.as_deref())?;
    let limit = parse_limit(limit)?;
    let cursor = cursor
        .as_deref()
        .map(|raw| decode_cursor(user_id, raw))
        .transpose()?;
    let mut rows = fetch_rows(
        pool,
        user_id,
        kind.as_deref(),
        pinned,
        notify,
        cursor,
        limit + 1,
        true,
        None,
    )
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|row| encode_cursor(user_id, row.pinned, row.last_activity_at, row.room_id))
    } else {
        None
    };
    Ok(ConversationListResponse {
        items: rows_to_views(pool, message_store, rows).await?,
        next_cursor,
        has_more,
    })
}

pub async fn owner_conversation_ids(
    pool: &PgPool,
    user_id: SnowflakeId,
    kind: Option<String>,
    pinned: Option<bool>,
    notify: Option<bool>,
) -> Result<ConversationIdsResponse, ServiceError> {
    validate_kind(kind.as_deref())?;
    let rows = fetch_rows(
        pool,
        user_id,
        kind.as_deref(),
        pinned,
        notify,
        None,
        i64::MAX,
        true,
        None,
    )
    .await?;
    Ok(ConversationIdsResponse {
        room_ids: rows.into_iter().map(|row| row.room_id).collect(),
        snapshot_at: Utc::now(),
    })
}

/// Reads the authoritative active membership + per-conversation receive
/// option subset. The caller still has to apply Identity's global receive
/// settings and final message/ACL/visibility checks before delivering.
pub async fn offline_push_candidates(
    pool: &PgPool,
    request: &OfflinePushCandidatesRequest,
) -> Result<Vec<SnowflakeId>, sqlx::Error> {
    let candidate_ids: Vec<i64> = request
        .user_ids
        .iter()
        .copied()
        .map(SnowflakeId::get)
        .collect();
    let eligible: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT member.user_id FROM room_members AS member \
         JOIN rooms AS room ON room.id = member.room_id \
         WHERE room.id = $1 AND room.status = 'active' \
           AND member.left_at IS NULL AND member.recv_msg_opt = 0 \
           AND member.user_id = ANY($2)",
    )
    .bind(request.room_id)
    .bind(candidate_ids)
    .fetch_all(pool)
    .await?;
    let eligible: HashSet<SnowflakeId> = eligible.into_iter().collect();
    Ok(request
        .user_ids
        .iter()
        .copied()
        .filter(|user_id| eligible.contains(user_id))
        .collect())
}

pub async fn conversation_changes(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    cursor: Option<String>,
    limit: Option<i64>,
) -> Result<ConversationChangesResponse, ServiceError> {
    let limit = parse_limit(limit)?;
    let cursor_seq = cursor
        .as_deref()
        .map(|raw| decode_changes_cursor(user_id, raw))
        .transpose()?
        .unwrap_or(0);
    let last_control_seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT last_control_seq FROM user_sync_counters WHERE user_id = $1), 0)",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    if cursor_seq > last_control_seq {
        return Err(ServiceError::InvalidCursor);
    }
    let mut events = sqlx::query_as::<_, ControlEventRow>(
        "SELECT control_seq, room_id, membership_epoch \
         FROM user_control_events \
         WHERE user_id = $1 AND control_seq > $2 \
           AND event_type IN ('room.added', 'room.removed', 'conversation.changed') \
         ORDER BY control_seq ASC LIMIT $3",
    )
    .bind(user_id)
    .bind(cursor_seq)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?;
    let has_more = events.len() > limit as usize;
    if has_more {
        events.truncate(limit as usize);
    }
    let next_seq = events
        .last()
        .map(|event| event.control_seq)
        .unwrap_or(cursor_seq);
    let mut order = Vec::new();
    let mut epochs = HashMap::new();
    for event in &events {
        if !epochs.contains_key(&event.room_id) {
            order.push(event.room_id);
        }
        epochs.insert(event.room_id, event.membership_epoch);
    }
    let mut items = Vec::with_capacity(order.len());
    for room_id in order {
        match fetch_current(pool, message_store, user_id, room_id).await? {
            Some(view) => items.push(ConversationChangeItem::Active(view)),
            None => items.push(ConversationChangeItem::Removed {
                room_id,
                removed: true,
                membership_epoch: epochs.get(&room_id).copied().unwrap_or_default(),
            }),
        }
    }
    Ok(ConversationChangesResponse {
        items,
        next_cursor: Some(encode_changes_cursor(user_id, next_seq)),
        has_more,
    })
}

pub async fn update_all_conversation_ex(
    pool: &PgPool,
    user_id: SnowflakeId,
    ex: String,
) -> Result<ConversationUpdateAllResponse, ServiceError> {
    if ex.len() > MAX_EX_BYTES {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = pool.begin().await?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members rm \
         JOIN rooms r ON r.id = rm.room_id \
         WHERE rm.user_id = $1 AND rm.left_at IS NULL AND r.status = 'active'",
    )
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await?;
    let rows: Vec<(SnowflakeId, i64, i64)> = sqlx::query_as(
        "SELECT rm.room_id, rm.membership_epoch, r.acl_version \
         FROM room_members rm \
         JOIN rooms r ON r.id = rm.room_id \
         WHERE rm.user_id = $1 AND rm.left_at IS NULL AND r.status = 'active' \
           AND rm.ex IS DISTINCT FROM $2 \
         ORDER BY rm.room_id ASC \
         FOR UPDATE OF rm",
    )
    .bind(user_id)
    .bind(&ex)
    .fetch_all(&mut *tx)
    .await?;
    let updated_count = rows.len() as i64;
    for (room_id, membership_epoch, acl_version) in rows {
        sqlx::query(
            "UPDATE room_members SET ex = $1, preferences_version = preferences_version + 1 \
             WHERE room_id = $2 AND user_id = $3 AND membership_epoch = $4 AND left_at IS NULL",
        )
        .bind(&ex)
        .bind(room_id)
        .bind(user_id)
        .bind(membership_epoch)
        .execute(&mut *tx)
        .await?;
        add_control_event(
            &mut tx,
            user_id,
            room_id,
            "conversation.changed",
            membership_epoch,
            acl_version,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(ConversationUpdateAllResponse {
        updated_count,
        unchanged_count: total - updated_count,
    })
}

async fn update_conversation_settings_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
    input: ConversationSettingsInput,
) -> Result<ConversationView, ServiceError> {
    if input.has_read_only_field() {
        return Err(ServiceError::ConversationFieldReadOnly);
    }
    if !input.has_writable_field() {
        return Err(ServiceError::InvalidRequest);
    }
    if input
        .attached_info
        .as_ref()
        .is_some_and(|value| value.len() > MAX_EX_BYTES)
        || input
            .ex
            .as_ref()
            .is_some_and(|value| value.len() > MAX_EX_BYTES)
    {
        return Err(ServiceError::InvalidRequest);
    }
    if input
        .recv_msg_opt
        .is_some_and(|value| !(0..=2).contains(&value))
        || input
            .msg_destruct_time
            .is_some_and(|value| !(0..=MAX_DESTRUCT_TIME).contains(&value))
    {
        return Err(ServiceError::InvalidRequest);
    }

    let current = sqlx::query_as::<_, ConversationSettingsRow>(
        "SELECT rm.membership_epoch, rm.preferences_version, rm.recv_msg_opt, rm.pinned, \
                rm.attached_info, rm.is_private_chat, rm.ex, rm.is_msg_destruct, \
                rm.msg_destruct_time, r.type AS kind, r.acl_version \
         FROM room_members rm \
         JOIN rooms r ON r.id = rm.room_id \
         WHERE rm.room_id = $1 AND rm.user_id = $2 AND rm.left_at IS NULL \
           AND r.status = 'active' \
         FOR UPDATE OF rm",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(current) = current else {
        return Err(ServiceError::ConversationNotFound);
    };
    if let Some(expected) = input.expected_membership_epoch {
        if expected != current.membership_epoch {
            return Err(ServiceError::MembershipEpochConflict);
        }
    }
    if let Some(expected) = input.expected_preferences_version {
        if expected != current.preferences_version {
            return Err(ServiceError::ConversationVersionConflict);
        }
    }
    if current.kind != "direct" && input.is_private_chat == Some(true) {
        return Err(ServiceError::InvalidRequest);
    }

    let recv_msg_opt = input.recv_msg_opt.unwrap_or(current.recv_msg_opt);
    let pinned = input.pinned.unwrap_or(current.pinned);
    let attached_info = input
        .attached_info
        .unwrap_or_else(|| current.attached_info.clone());
    let is_private_chat = input.is_private_chat.unwrap_or(current.is_private_chat);
    let ex = input.ex.unwrap_or_else(|| current.ex.clone());
    let is_msg_destruct = input.is_msg_destruct.unwrap_or(current.is_msg_destruct);
    let msg_destruct_time = input.msg_destruct_time.unwrap_or(current.msg_destruct_time);
    if current.kind != "direct" && is_private_chat {
        return Err(ServiceError::InvalidRequest);
    }
    if is_msg_destruct && !(1..=MAX_DESTRUCT_TIME).contains(&msg_destruct_time) {
        return Err(ServiceError::InvalidRequest);
    }
    let changed = recv_msg_opt != current.recv_msg_opt
        || pinned != current.pinned
        || attached_info != current.attached_info
        || is_private_chat != current.is_private_chat
        || ex != current.ex
        || is_msg_destruct != current.is_msg_destruct
        || msg_destruct_time != current.msg_destruct_time;

    if changed {
        let updated = sqlx::query(
            "UPDATE room_members \
             SET recv_msg_opt = $1, pinned = $2, attached_info = $3, \
                 is_private_chat = $4, ex = $5, is_msg_destruct = $6, \
                 msg_destruct_time = $7, preferences_version = preferences_version + 1 \
             WHERE room_id = $8 AND user_id = $9 AND membership_epoch = $10 AND left_at IS NULL",
        )
        .bind(recv_msg_opt)
        .bind(pinned)
        .bind(&attached_info)
        .bind(is_private_chat)
        .bind(&ex)
        .bind(is_msg_destruct)
        .bind(msg_destruct_time)
        .bind(room_id)
        .bind(user_id)
        .bind(current.membership_epoch)
        .execute(&mut **tx)
        .await?;
        if updated.rows_affected() != 1 {
            return Err(ServiceError::ConversationNotFound);
        }
        add_control_event(
            tx,
            user_id,
            room_id,
            "conversation.changed",
            current.membership_epoch,
            current.acl_version,
        )
        .await?;
    }
    let view = fetch_rows(
        &mut **tx,
        user_id,
        None,
        None,
        None,
        None,
        1,
        true,
        Some(room_id),
    )
    .await?
    .into_iter()
    .next()
    .map(ConversationRow::into_view);
    view.ok_or(ServiceError::ConversationNotFound)
}

pub async fn update_conversation_settings(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
    input: ConversationSettingsInput,
) -> Result<ConversationView, ServiceError> {
    let mut tx = pool.begin().await?;
    let mut view = update_conversation_settings_in_tx(&mut tx, user_id, room_id, input).await?;
    tx.commit().await?;
    let current = current_sequence_for_write(pool, message_store, room_id).await?;
    view.max_seq = view.max_seq.max(current);
    Ok(view)
}

pub async fn conversation_read_state(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<ConversationReadState, ServiceError> {
    let row = sqlx::query_as::<_, ReadStateRow>(
        "SELECT r.id AS room_id, \
                GREATEST(rm.join_seq, rm.min_seq) AS min_seq, \
                r.last_seq AS persisted_max_seq, rm.last_read_seq, \
                COALESCE(( \
                    SELECT count(*) FROM messages unread \
                    WHERE unread.room_id = r.id \
                      AND unread.room_seq > GREATEST(rm.join_seq, rm.min_seq, rm.last_read_seq) \
                    AND unread.room_seq <= r.last_seq \
                    AND unread.recalled_at IS NULL \
                    AND NOT EXISTS ( \
                        SELECT 1 FROM message_user_deletions d \
                        WHERE d.user_id = $2 AND d.message_id = unread.id \
                    ) \
                    AND COALESCE((unread.options->>'is_unread_count')::boolean, true) \
                ), 0) AS unread_count, \
                rm.preferences_version, rm.membership_epoch \
         FROM rooms r \
         JOIN room_members rm ON rm.room_id = r.id \
         WHERE rm.room_id = $1 AND rm.user_id = $2 AND rm.left_at IS NULL \
           AND r.status = 'active'",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Err(ServiceError::ConversationNotFound);
    };
    let current = current_sequence_for_write(pool, message_store, room_id).await?;
    Ok(ConversationReadState {
        room_id: row.room_id,
        min_seq: row.min_seq,
        max_seq: row.persisted_max_seq.max(current),
        last_read_seq: row.last_read_seq,
        unread_count: row.unread_count,
        preferences_version: row.preferences_version,
        membership_epoch: row.membership_epoch,
    })
}

pub async fn room_message_max_seq(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<RoomMessageMaxSeqResponse, ServiceError> {
    let state = conversation_read_state(pool, message_store, user_id, room_id).await?;
    Ok(RoomMessageMaxSeqResponse {
        room_id,
        max_seq: state.max_seq,
    })
}

pub async fn advance_conversation_read(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
    target: ConversationReadTarget,
) -> Result<ConversationReadState, ServiceError> {
    if let ConversationReadTarget::Sequence(sequence) = &target {
        if *sequence < 0 {
            return Err(ServiceError::InvalidRequest);
        }
    }
    if let ConversationReadTarget::Messages(message_ids) = &target {
        if message_ids.is_empty() || message_ids.len() > 200 {
            return Err(ServiceError::InvalidRequest);
        }
        let mut seen = HashSet::with_capacity(message_ids.len());
        if message_ids.iter().any(|id| !seen.insert(*id)) {
            return Err(ServiceError::InvalidRequest);
        }
    }

    ensure_active_conversation(pool, user_id, room_id).await?;
    let redis_current = current_sequence_for_write(pool, message_store, room_id).await?;
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<_, ReadLockRow>(
        "SELECT rm.membership_epoch, rm.preferences_version, rm.join_seq, rm.min_seq, \
                rm.last_read_seq, r.last_seq AS persisted_max_seq, r.acl_version \
         FROM room_members rm \
         JOIN rooms r ON r.id = rm.room_id \
         WHERE rm.room_id = $1 AND rm.user_id = $2 AND rm.left_at IS NULL \
           AND r.status = 'active' \
         FOR UPDATE OF rm",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return Err(ServiceError::ConversationNotFound);
    };
    let effective_min = row.join_seq.max(row.min_seq);
    let upper = row.persisted_max_seq.max(redis_current);
    let target_sequence = match target {
        ConversationReadTarget::All => upper,
        ConversationReadTarget::Sequence(sequence) => {
            if sequence < row.last_read_seq {
                return Err(ServiceError::ReadSeqRegression);
            }
            if sequence > upper {
                return Err(ServiceError::ReadSeqOutOfRange);
            }
            sequence
        }
        ConversationReadTarget::Messages(message_ids) => {
            let messages = sqlx::query_as::<_, ReadMessageRow>(
                "SELECT room_seq, recalled_at FROM messages \
                 WHERE room_id = $1 AND id = ANY($2::bigint[]) \
                   AND NOT EXISTS ( \
                       SELECT 1 FROM message_user_deletions d \
                       WHERE d.user_id = $3 AND d.message_id = messages.id \
                   )",
            )
            .bind(room_id)
            .bind(&message_ids)
            .bind(user_id)
            .fetch_all(&mut *tx)
            .await?;
            if messages.len() != message_ids.len() {
                return Err(ServiceError::MessageNotFound);
            }
            let mut max = 0i64;
            for message in messages {
                if message.recalled_at.is_some()
                    || message.room_seq <= effective_min
                    || message.room_seq > upper
                {
                    return Err(ServiceError::MessageNotVisible);
                }
                max = max.max(message.room_seq);
            }
            max
        }
    };
    let (last_read_seq, preferences_version, updated) = if target_sequence > row.last_read_seq {
        let updated = sqlx::query(
            "UPDATE room_members \
                 SET last_read_seq = $1, preferences_version = preferences_version + 1 \
                 WHERE room_id = $2 AND user_id = $3 AND membership_epoch = $4 AND left_at IS NULL",
        )
        .bind(target_sequence)
        .bind(room_id)
        .bind(user_id)
        .bind(row.membership_epoch)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() != 1 {
            return Err(ServiceError::ConversationNotFound);
        }
        add_control_event(
            &mut tx,
            user_id,
            room_id,
            "conversation.changed",
            row.membership_epoch,
            row.acl_version,
        )
        .await?;
        (target_sequence, row.preferences_version + 1, true)
    } else {
        (row.last_read_seq, row.preferences_version, false)
    };
    let _ = updated;
    let unread_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages unread \
         WHERE unread.room_id = $1 \
           AND unread.room_seq > GREATEST($2::bigint, $3::bigint) \
           AND unread.room_seq <= $4::bigint \
           AND unread.recalled_at IS NULL \
           AND NOT EXISTS ( \
               SELECT 1 FROM message_user_deletions d \
               WHERE d.user_id = $5 AND d.message_id = unread.id \
           ) \
           AND COALESCE((unread.options->>'is_unread_count')::boolean, true)",
    )
    .bind(room_id)
    .bind(effective_min)
    .bind(last_read_seq)
    .bind(row.persisted_max_seq)
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(ConversationReadState {
        room_id,
        min_seq: effective_min,
        max_seq: upper,
        last_read_seq,
        unread_count,
        preferences_version,
        membership_epoch: row.membership_epoch,
    })
}

const MAINTENANCE_ROW_SELECT: &str = r#"
SELECT rm.room_id, rm.membership_epoch, rm.join_seq,
       rm.min_seq, rm.last_read_seq, rm.hidden, rm.hidden_through_seq,
       r.last_seq AS persisted_max_seq, r.acl_version
FROM room_members rm
JOIN rooms r ON r.id = rm.room_id
WHERE rm.user_id = $1 AND rm.left_at IS NULL AND r.status = 'active'
"#;

async fn lock_maintenance_row(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<Option<ConversationMaintenanceRow>, sqlx::Error> {
    let sql = format!("{MAINTENANCE_ROW_SELECT} AND rm.room_id = $2 FOR UPDATE OF rm");
    sqlx::query_as::<_, ConversationMaintenanceRow>(&sql)
        .bind(user_id)
        .bind(room_id)
        .fetch_optional(&mut **tx)
        .await
}

async fn clear_maintenance_row(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    row: &ConversationMaintenanceRow,
    redis_current: i64,
) -> Result<bool, ServiceError> {
    let upper = row.persisted_max_seq.max(redis_current);
    let new_min = row.min_seq.max(upper);
    let effective_min = row.join_seq.max(new_min);
    let new_last_read = row.last_read_seq.max(effective_min);
    if new_min == row.min_seq && new_last_read == row.last_read_seq {
        return Ok(false);
    }
    let updated = sqlx::query(
        "UPDATE room_members \
         SET min_seq = $1, last_read_seq = $2, preferences_version = preferences_version + 1 \
         WHERE room_id = $3 AND user_id = $4 AND membership_epoch = $5 AND left_at IS NULL",
    )
    .bind(new_min)
    .bind(new_last_read)
    .bind(row.room_id)
    .bind(user_id)
    .bind(row.membership_epoch)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(ServiceError::ConversationNotFound);
    }
    add_control_event(
        tx,
        user_id,
        row.room_id,
        "conversation.changed",
        row.membership_epoch,
        row.acl_version,
    )
    .await?;
    Ok(true)
}

pub async fn clear_conversation(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<ConversationView, ServiceError> {
    ensure_active_conversation(pool, user_id, room_id).await?;
    let redis_current = current_sequence_for_write(pool, message_store, room_id).await?;
    let mut tx = pool.begin().await?;
    let Some(row) = lock_maintenance_row(&mut tx, user_id, room_id).await? else {
        return Err(ServiceError::ConversationNotFound);
    };
    clear_maintenance_row(&mut tx, user_id, &row, redis_current).await?;
    tx.commit().await?;
    fetch_current(pool, message_store, user_id, room_id)
        .await?
        .ok_or(ServiceError::ConversationNotFound)
}

pub async fn hide_conversation(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<ConversationView, ServiceError> {
    ensure_active_conversation(pool, user_id, room_id).await?;
    let redis_current = current_sequence_for_write(pool, message_store, room_id).await?;
    let mut tx = pool.begin().await?;
    let Some(row) = lock_maintenance_row(&mut tx, user_id, room_id).await? else {
        return Err(ServiceError::ConversationNotFound);
    };
    let effective_min = row.join_seq.max(row.min_seq);
    let effective_hidden =
        row.hidden && row.persisted_max_seq <= effective_min.max(row.hidden_through_seq);
    if !effective_hidden {
        let upper = row.persisted_max_seq.max(redis_current);
        let updated = sqlx::query(
            "UPDATE room_members \
         SET hidden = true, hidden_through_seq = $1, \
             preferences_version = preferences_version + 1 \
             WHERE room_id = $2 AND user_id = $3 AND membership_epoch = $4 AND left_at IS NULL",
        )
        .bind(upper)
        .bind(row.room_id)
        .bind(user_id)
        .bind(row.membership_epoch)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() != 1 {
            return Err(ServiceError::ConversationNotFound);
        }
        add_control_event(
            &mut tx,
            user_id,
            row.room_id,
            "conversation.changed",
            row.membership_epoch,
            row.acl_version,
        )
        .await?;
    }
    tx.commit().await?;
    fetch_current(pool, message_store, user_id, room_id)
        .await?
        .ok_or(ServiceError::ConversationNotFound)
}

pub async fn clear_all_conversations(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
) -> Result<ConversationClearAllResponse, ServiceError> {
    let initial_rows = sqlx::query_as::<_, ConversationMaintenanceRow>(&format!(
        "{MAINTENANCE_ROW_SELECT} ORDER BY rm.room_id ASC"
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let mut current_sequences = Vec::with_capacity(initial_rows.len());
    for row in &initial_rows {
        current_sequences.push(current_sequence_for_write(pool, message_store, row.room_id).await?);
    }
    let mut tx = pool.begin().await?;
    let mut cleared_count = 0i64;
    let mut unchanged_count = 0i64;
    for (initial, redis_current) in initial_rows.into_iter().zip(current_sequences.into_iter()) {
        let Some(row) = lock_maintenance_row(&mut tx, user_id, initial.room_id).await? else {
            unchanged_count += 1;
            continue;
        };
        if clear_maintenance_row(&mut tx, user_id, &row, redis_current).await? {
            cleared_count += 1;
        } else {
            unchanged_count += 1;
        }
    }
    tx.commit().await?;
    Ok(ConversationClearAllResponse {
        cleared_count,
        unchanged_count,
    })
}

pub async fn batch_update_conversations(
    pool: &PgPool,
    message_store: &MessageStore,
    user_id: SnowflakeId,
    updates: Vec<BatchConversationUpdate>,
) -> Result<Vec<BatchConversationUpdateOutcome>, ServiceError> {
    if updates.is_empty() || updates.len() > 100 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut seen = HashSet::with_capacity(updates.len());
    if updates.iter().any(|update| !seen.insert(update.room_id)) {
        return Err(ServiceError::InvalidRequest);
    }
    let room_ids: Vec<SnowflakeId> = updates.iter().map(|update| update.room_id).collect();
    let mut ordered: Vec<(usize, BatchConversationUpdate)> =
        updates.into_iter().enumerate().collect();
    ordered.sort_by_key(|(_, update)| update.room_id);
    let mut results: Vec<Option<Result<ConversationView, ServiceError>>> =
        (0..room_ids.len()).map(|_| None).collect();
    let mut tx = pool.begin().await?;
    for (original_index, update) in ordered {
        match update_conversation_settings_in_tx(&mut tx, user_id, update.room_id, update.settings)
            .await
        {
            Ok(view) => results[original_index] = Some(Ok(view)),
            Err(error)
                if matches!(
                    error,
                    ServiceError::Internal
                        | ServiceError::DependencyUnavailable
                        | ServiceError::MessageStateUnavailable
                ) =>
            {
                return Err(error);
            }
            Err(error) => results[original_index] = Some(Err(error)),
        }
    }
    tx.commit().await?;
    let mut outcomes = Vec::with_capacity(room_ids.len());
    for (index, result) in results.into_iter().enumerate() {
        let room_id = room_ids[index];
        let result = match result.expect("every batch item was processed") {
            Ok(mut view) => {
                let current = current_sequence_for_write(pool, message_store, room_id).await?;
                view.max_seq = view.max_seq.max(current);
                Ok(view)
            }
            Err(error) => Err(error),
        };
        outcomes.push(BatchConversationUpdateOutcome { room_id, result });
    }
    Ok(outcomes)
}
