use crate::contacts::{
    friendship_exists, normalized_pair, send_friend_request_in_tx, validate_friend_request_message,
    SendFriendRequestResult,
};
use crate::content::stored_file_id;
use crate::files::FilesClient;
use crate::identity::{IdentityCallError, IdentityClient};
use crate::message_pipeline::{
    MessageEnvelope, MessageUpdatedData, EVENT_MESSAGE_UPDATED, MESSAGE_SCHEMA_VERSION,
};
use crate::message_publisher::MessagePublisher;
use crate::message_store::{CachedMessage, MessageStore, MessageStoreError};
use crate::sync::{begin_read_snapshot, RoomTokenData, SyncIdentity, SyncTokenCodec, TokenError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sqlx::{FromRow, PgPool, Postgres, Transaction};
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use syncwave_platform::id::{random_correlation_id, IdError, IdGenerator, SnowflakeId};

const DEFAULT_PAGE_LIMIT: i64 = 50;
const MAX_PAGE_LIMIT: i64 = 100;
// The desktop transport accepts 2 MiB; leave room for the enclosing result and cursor.
const MESSAGE_PAGE_ITEM_BYTES: usize = 2 * 1024 * 1024 - 4096;
const MAX_GROUP_MEMBERS: i64 = 500;
const MESSAGE_COLUMNS: &str = "id, room_id, room_seq, sender_id, client_msg_id, content_type, content, version, recalled_at, recalled_by, created_at, updated_at";
const GROUP_JOIN_REQUEST_COLUMNS: &str = "id, room_id, user_id, status, message, handle_message, join_source, inviter_user_id, handled_by, created_at, resolved_at, ex";
const ROOM_MEMBER_COLUMNS: &str = "user_id, role, membership_epoch, join_seq, muted_until, joined_at, left_at, join_source, inviter_user_id, operator_user_id, group_nickname, member_ex, member_acl_version";
const GROUP_MEMBER_CHANGE_COLUMNS: &str = "user_id, role, membership_epoch, join_seq, muted_until, joined_at, left_at, join_source, inviter_user_id, operator_user_id, group_nickname, member_ex, member_acl_version";

pub(crate) const ROOM_SUMMARY_SELECT: &str = r#"
SELECT r.id,
       r.type AS kind,
       r.name,
       r.created_by,
       r.last_seq,
       r.last_change_seq,
       r.acl_version,
       r.last_activity_at,
       r.created_at,
       r.status,
       r.mute_all,
       r.profile_version,
       r.announcement,
       r.avatar_file_id,
       r.introduction,
       r.ex,
       r.group_type,
       r.need_verification,
       r.look_member_info,
       r.apply_member_friend,
       r.announcement_updated_at,
       r.announcement_updated_by,
       (SELECT owner_m.user_id
          FROM room_members owner_m
         WHERE owner_m.room_id = r.id
           AND owner_m.role = 'owner'
           AND owner_m.left_at IS NULL
         LIMIT 1) AS owner_user_id,
       (SELECT count(*)
          FROM room_members count_m
         WHERE count_m.room_id = r.id
           AND count_m.left_at IS NULL) AS member_count,
       rm.membership_epoch,
       rm.role,
       rm.join_seq,
       rm.last_read_seq,
       rm.muted_until,
       rm.pinned,
       rm.preferences_version,
       (r.last_seq > rm.last_read_seq) AS has_unread,
       m.id AS last_message_id,
       m.room_id AS last_message_room_id,
       m.room_seq AS last_message_room_seq,
       m.sender_id AS last_message_sender_id,
       m.client_msg_id AS last_message_client_msg_id,
       m.content_type AS last_message_content_type,
       m.content AS last_message_content,
       m.version AS last_message_version,
       m.recalled_at AS last_message_recalled_at,
       m.recalled_by AS last_message_recalled_by,
       m.created_at AS last_message_created_at,
       m.updated_at AS last_message_updated_at
FROM rooms r
JOIN room_members rm ON rm.room_id = r.id AND rm.user_id = $1 AND rm.left_at IS NULL
    AND r.status = 'active'
LEFT JOIN LATERAL (
    SELECT m.* FROM messages m
    WHERE m.room_id = r.id AND m.room_seq > rm.join_seq
      AND NOT EXISTS (
          SELECT 1 FROM message_user_deletions d
          WHERE d.user_id = $1 AND d.message_id = m.id
      )
    ORDER BY m.room_seq DESC
    LIMIT 1
) m ON true
"#;

#[derive(Debug)]
pub enum ServiceError {
    InvalidRequest,
    InvalidContentType,
    InvalidContent,
    PayloadTooLarge,
    FileUnavailable,
    StickerFavoriteSourceNotVisible,
    StickerFavoriteVersionConflict,
    InvalidCursor,
    InvalidMember,
    Forbidden,
    GroupMemberVisibilityForbidden,
    GroupMemberFriendDisabled,
    FriendshipRequired,
    FriendRequestUnavailable,
    ContactRequestConflict,
    ContactRequestNotFound,
    GroupRequestNotFound,
    GroupRequestConflict,
    ContactNotFound,
    BlockNotFound,
    UserNotFound,
    ConversationNotFound,
    ConversationFieldReadOnly,
    ConversationVersionConflict,
    ProfileVersionConflict,
    AclVersionConflict,
    MuteAllActive,
    NotGroupRoom,
    NotRoomMember,
    RoomNotFound,
    MemberNotFound,
    MemberExists,
    OwnerCannotLeave,
    OwnerCannotBeRemoved,
    OwnerCannotBeMuted,
    DirectMembersImmutable,
    RoomMemberLimit,
    MembershipEpochConflict,
    InvalidOption,
    InvalidMention,
    MessageConflict,
    Muted,
    ReadSeqRegression,
    ReadSeqOutOfRange,
    MessageNotFound,
    MessageNotVisible,
    MessageRecallForbidden,
    MessageInProgress,
    MessageQueueUnavailable,
    MessageStateUnavailable,
    SearchUnavailable,
    MessagePendingPersistence,
    StreamForbidden,
    StreamPositionConflict,
    StreamEnded,
    StreamExpired,
    ResetRequiredSync,
    ResetRequiredRoom,
    ResetRequiredGroupChanges,
    DependencyUnavailable,
    Internal,
}

impl From<sqlx::Error> for ServiceError {
    fn from(error: sqlx::Error) -> Self {
        let unavailable = match &error {
            sqlx::Error::Io(_)
            | sqlx::Error::Tls(_)
            | sqlx::Error::PoolTimedOut
            | sqlx::Error::PoolClosed
            | sqlx::Error::WorkerCrashed => true,
            sqlx::Error::Database(error) => error.code().is_some_and(|code| {
                code.starts_with("08") || matches!(code.as_ref(), "57P01" | "57P02" | "57P03")
            }),
            _ => false,
        };
        if unavailable {
            tracing::error!(code = "collaboration_store_unavailable");
            Self::DependencyUnavailable
        } else {
            tracing::error!(code = "collaboration_store_error");
            Self::Internal
        }
    }
}

impl From<IdentityCallError> for ServiceError {
    fn from(_: IdentityCallError) -> Self {
        Self::DependencyUnavailable
    }
}

impl From<IdError> for ServiceError {
    fn from(error: IdError) -> Self {
        tracing::error!(code = %error, "collaboration_id_generation_failed");
        Self::Internal
    }
}

impl From<MessageStoreError> for ServiceError {
    fn from(_: MessageStoreError) -> Self {
        Self::MessageStateUnavailable
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MembershipView {
    pub membership_epoch: i64,
    pub role: String,
    pub join_seq: i64,
    pub last_read_seq: i64,
    pub muted_until: Option<DateTime<Utc>>,
    pub pinned: bool,
    pub preferences_version: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MessageView {
    pub id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub content_type: String,
    pub content: String,
    pub version: i32,
    pub recalled_at: Option<DateTime<Utc>>,
    pub recalled_by: Option<SnowflakeId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomSummary {
    pub id: SnowflakeId,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: Option<String>,
    pub created_by: SnowflakeId,
    pub last_seq: i64,
    pub last_change_seq: i64,
    pub acl_version: i64,
    pub status: String,
    pub mute_all: bool,
    pub profile_version: i64,
    pub avatar_file_id: Option<SnowflakeId>,
    pub last_activity_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub membership: MembershipView,
    pub has_unread: bool,
    pub last_message: Option<MessageView>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GroupFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<SnowflakeId>,
    /// Present on HTTP room-list items; RoomDetail carries member_count at top level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_count: Option<i64>,
    /// Present on HTTP room-list items; RoomDetail carries announcement at top level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announcement: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announcement_updated_at: Option<Option<DateTime<Utc>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announcement_updated_by: Option<Option<SnowflakeId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub introduction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_type: Option<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub need_verification: Option<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_member_info: Option<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apply_member_friend: Option<i16>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomDetail {
    #[serde(flatten)]
    pub summary: RoomSummary,
    pub announcement: String,
    pub member_count: i64,
    #[serde(flatten)]
    pub group: GroupFields,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct RoomMemberView {
    pub user_id: SnowflakeId,
    pub role: String,
    pub membership_epoch: i64,
    pub join_seq: i64,
    pub muted_until: Option<DateTime<Utc>>,
    pub joined_at: DateTime<Utc>,
    pub left_at: Option<DateTime<Utc>>,
    pub join_source: String,
    pub inviter_user_id: Option<SnowflakeId>,
    pub operator_user_id: Option<SnowflakeId>,
    pub group_nickname: String,
    pub member_ex: String,
    pub member_acl_version: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomListResponse {
    pub items: Vec<RoomListItem>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomListItem {
    #[serde(flatten)]
    pub summary: RoomSummary,
    #[serde(flatten)]
    pub group: GroupFields,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemberListResponse {
    pub items: Vec<RoomMemberView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
    pub acl_version: i64,
    pub member_cursor: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct GroupMemberChangeView {
    pub user_id: SnowflakeId,
    pub role: String,
    pub membership_epoch: i64,
    pub join_seq: i64,
    pub muted_until: Option<DateTime<Utc>>,
    pub joined_at: DateTime<Utc>,
    pub left_at: Option<DateTime<Utc>>,
    pub join_source: String,
    pub inviter_user_id: Option<SnowflakeId>,
    pub operator_user_id: Option<SnowflakeId>,
    pub group_nickname: String,
    pub member_ex: String,
    pub member_acl_version: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemberIdListResponse {
    pub user_ids: Vec<SnowflakeId>,
    pub acl_version: i64,
    pub member_cursor: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemberBatchResponse {
    pub items: Vec<RoomMemberView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemberChangeListResponse {
    pub items: Vec<GroupMemberChangeView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupMemberChangesGroup {
    pub room_id: SnowflakeId,
    pub items: Vec<GroupMemberChangeView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupMemberChangesResponse {
    pub groups: Vec<GroupMemberChangesGroup>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupIdListResponse {
    pub group_ids: Vec<SnowflakeId>,
    pub snapshot_cursor: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct GroupChangeView {
    #[serde(serialize_with = "serialize_i64_as_string")]
    pub control_seq: i64,
    pub room_id: SnowflakeId,
    pub change: String,
    pub acl_version: i64,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupChangeListResponse {
    pub items: Vec<GroupChangeView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

fn serialize_i64_as_string<S>(value: &i64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(&value.to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupSummary {
    pub id: SnowflakeId,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: Option<String>,
    pub avatar_file_id: Option<SnowflakeId>,
    pub owner_user_id: Option<SnowflakeId>,
    pub member_count: i64,
    pub announcement: String,
    pub announcement_updated_at: Option<DateTime<Utc>>,
    pub announcement_updated_by: Option<SnowflakeId>,
    pub introduction: String,
    pub ex: String,
    pub group_type: i16,
    pub need_verification: i16,
    pub look_member_info: i16,
    pub apply_member_friend: i16,
    pub status: String,
    pub profile_version: i64,
    pub acl_version: i64,
    pub mute_all: bool,
    pub created_by: SnowflakeId,
    pub created_at: DateTime<Utc>,
    pub last_activity_at: DateTime<Utc>,
    pub last_seq: i64,
    pub last_change_seq: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberBatchInput {
    pub user_ids: Vec<SnowflakeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberProfileInput {
    #[serde(default)]
    pub group_nickname: Option<String>,
    #[serde(default)]
    pub member_ex: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberChangesQueryInput {
    pub groups: Vec<MemberChangesGroupInput>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberChangesGroupInput {
    pub room_id: SnowflakeId,
    pub cursor: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct GroupJoinRequestView {
    pub id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub user_id: SnowflakeId,
    pub status: String,
    pub message: String,
    pub handle_message: String,
    pub join_source: String,
    pub inviter_user_id: Option<SnowflakeId>,
    pub handled_by: Option<SnowflakeId>,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub ex: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupJoinResponse {
    pub outcome: &'static str,
    pub request: Option<GroupJoinRequestView>,
    pub member: Option<RoomMemberView>,
}

#[derive(Debug)]
pub struct GroupJoinRequestResult {
    pub response: GroupJoinResponse,
    pub created: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupJoinRequestListResponse {
    pub items: Vec<GroupJoinRequestView>,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupJoinRequestCountResponse {
    pub incoming_pending: i64,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum AddMemberResponse {
    Member(RoomMemberView),
    Pending(GroupJoinRequestView),
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupJoinRequestInput {
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub ex: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupJoinDecisionInput {
    #[serde(default)]
    pub handle_message: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupJoinRequestListQuery {
    #[serde(default)]
    pub direction: Option<String>,
    #[serde(default)]
    pub room_id: Option<SnowflakeId>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupRoomJoinRequestQuery {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AcceptedAck {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub client_msg_id: String,
    pub created_at: DateTime<Utc>,
}

pub(crate) fn accepted_ack(
    room_id: SnowflakeId,
    client_msg_id: String,
    message_id: SnowflakeId,
    created_at: DateTime<Utc>,
) -> AcceptedAck {
    AcceptedAck {
        message_id,
        room_id,
        client_msg_id,
        created_at,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageListResponse {
    pub items: Vec<MessageView>,
    pub has_more: bool,
    pub next_before_seq: Option<i64>,
    pub next_after_seq: Option<i64>,
    pub change_token: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageBySeqResponse {
    pub messages: Vec<MessageView>,
    pub omitted_seqs: Vec<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeleteMessagesResponse {
    pub room_id: SnowflakeId,
    pub deleted_count: i64,
    pub changed: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct DeleteTargetRow {
    id: SnowflakeId,
    content_type: String,
    content: String,
    recalled_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AfterChangeResponse {
    pub items: Vec<MessageView>,
    pub has_more: bool,
    pub next: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReadResponse {
    pub room_id: SnowflakeId,
    pub last_read_seq: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MembershipSnapshotMember {
    pub user_id: SnowflakeId,
    pub role: String,
    pub membership_epoch: i64,
    pub join_seq: i64,
    pub muted_until: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MembershipSnapshot {
    pub room_id: SnowflakeId,
    pub status: String,
    pub acl_version: i64,
    pub profile_version: i64,
    pub members: Vec<MembershipSnapshotMember>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateRoomResult {
    pub room: RoomDetail,
    pub created: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRoomInput {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub member_ids: Vec<SnowflakeId>,
    #[serde(default)]
    pub admin_ids: Vec<SnowflakeId>,
    #[serde(default)]
    pub avatar_file_id: Option<SnowflakeId>,
    #[serde(default)]
    pub announcement: Option<String>,
    #[serde(default)]
    pub introduction: Option<String>,
    #[serde(default)]
    pub ex: Option<String>,
    #[serde(default)]
    pub group_type: Option<i16>,
    #[serde(default)]
    pub need_verification: Option<i16>,
    #[serde(default)]
    pub look_member_info: Option<i16>,
    #[serde(default)]
    pub apply_member_friend: Option<i16>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendMessageInput {
    pub client_msg_id: String,
    pub content_type: String,
    pub content: String,
    #[serde(default)]
    pub metadata: crate::message_metadata::MessageSendMetadata,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddMemberInput {
    pub user_id: SnowflakeId,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupFriendRequestInput {
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct RoomLockRow {
    kind: String,
    status: String,
    name: Option<String>,
    acl_version: i64,
    last_seq: i64,
    announcement: String,
    profile_version: i64,
    mute_all: bool,
    avatar_file_id: Option<SnowflakeId>,
    introduction: String,
    ex: String,
    group_type: i16,
    need_verification: i16,
    look_member_info: i16,
    apply_member_friend: i16,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct MemberRow {
    membership_epoch: i64,
    role: String,
    join_seq: i64,
    muted_until: Option<DateTime<Utc>>,
}

#[derive(Debug, sqlx::FromRow)]
pub(crate) struct RoomSummaryRow {
    id: SnowflakeId,
    kind: String,
    name: Option<String>,
    created_by: SnowflakeId,
    last_seq: i64,
    last_change_seq: i64,
    acl_version: i64,
    status: String,
    mute_all: bool,
    profile_version: i64,
    announcement: String,
    avatar_file_id: Option<SnowflakeId>,
    introduction: String,
    ex: String,
    group_type: i16,
    need_verification: i16,
    look_member_info: i16,
    apply_member_friend: i16,
    announcement_updated_at: Option<DateTime<Utc>>,
    announcement_updated_by: Option<SnowflakeId>,
    owner_user_id: Option<SnowflakeId>,
    member_count: i64,
    last_activity_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    membership_epoch: i64,
    role: String,
    join_seq: i64,
    last_read_seq: i64,
    muted_until: Option<DateTime<Utc>>,
    pinned: bool,
    preferences_version: i64,
    has_unread: bool,
    last_message_id: Option<SnowflakeId>,
    last_message_room_id: Option<SnowflakeId>,
    last_message_room_seq: Option<i64>,
    last_message_sender_id: Option<SnowflakeId>,
    last_message_client_msg_id: Option<String>,
    last_message_content_type: Option<String>,
    last_message_content: Option<String>,
    last_message_version: Option<i32>,
    last_message_recalled_at: Option<DateTime<Utc>>,
    last_message_recalled_by: Option<SnowflakeId>,
    last_message_created_at: Option<DateTime<Utc>>,
    last_message_updated_at: Option<DateTime<Utc>>,
}

impl RoomSummaryRow {
    pub(crate) fn id(&self) -> SnowflakeId {
        self.id
    }

    fn group_fields(&self, include_list_fields: bool) -> GroupFields {
        if self.kind != "group" {
            return GroupFields::default();
        }
        GroupFields {
            owner_user_id: self.owner_user_id,
            member_count: include_list_fields.then_some(self.member_count),
            announcement: include_list_fields.then(|| self.announcement.clone()),
            announcement_updated_at: Some(self.announcement_updated_at),
            announcement_updated_by: Some(self.announcement_updated_by),
            introduction: Some(self.introduction.clone()),
            ex: Some(self.ex.clone()),
            group_type: Some(self.group_type),
            need_verification: Some(self.need_verification),
            look_member_info: Some(self.look_member_info),
            apply_member_friend: Some(self.apply_member_friend),
        }
    }

    fn last_message(&self) -> Option<MessageView> {
        Some(MessageView {
            id: self.last_message_id?,
            room_id: self.last_message_room_id?,
            room_seq: self.last_message_room_seq?,
            sender_id: self.last_message_sender_id?,
            client_msg_id: self.last_message_client_msg_id.clone()?,
            content_type: self.last_message_content_type.clone()?,
            content: self.last_message_content.clone()?,
            version: self.last_message_version?,
            recalled_at: self.last_message_recalled_at,
            recalled_by: self.last_message_recalled_by,
            created_at: self.last_message_created_at?,
            updated_at: self.last_message_updated_at?,
        })
    }

    pub(crate) fn into_summary(self) -> RoomSummary {
        let last_message = self.last_message();
        RoomSummary {
            id: self.id,
            kind: self.kind,
            name: self.name,
            created_by: self.created_by,
            last_seq: self.last_seq,
            last_change_seq: self.last_change_seq,
            acl_version: self.acl_version,
            status: self.status,
            mute_all: self.mute_all,
            profile_version: self.profile_version,
            avatar_file_id: self.avatar_file_id,
            last_activity_at: self.last_activity_at,
            created_at: self.created_at,
            membership: MembershipView {
                membership_epoch: self.membership_epoch,
                role: self.role,
                join_seq: self.join_seq,
                last_read_seq: self.last_read_seq,
                muted_until: self.muted_until,
                pinned: self.pinned,
                preferences_version: self.preferences_version,
            },
            has_unread: self.has_unread,
            last_message,
        }
    }

    pub(crate) fn into_list_item(self) -> RoomListItem {
        let group = self.group_fields(true);
        RoomListItem {
            summary: self.into_summary(),
            group,
        }
    }
}

#[derive(Debug, sqlx::FromRow)]
struct RoomChangeRow {
    change_seq: i64,
    message_id: SnowflakeId,
}

async fn begin_room_read(pool: &PgPool) -> Result<Transaction<'_, Postgres>, ServiceError> {
    begin_read_snapshot(pool).await.map_err(ServiceError::from)
}

pub(crate) fn valid_client_msg_id(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
}

pub(crate) fn parse_limit(limit: Option<i64>) -> Result<i64, ServiceError> {
    let limit = limit.unwrap_or(DEFAULT_PAGE_LIMIT);
    if !(1..=MAX_PAGE_LIMIT).contains(&limit) {
        return Err(ServiceError::InvalidRequest);
    }
    Ok(limit)
}

fn room_token_error(error: TokenError) -> ServiceError {
    match error {
        TokenError::Invalid => ServiceError::InvalidCursor,
    }
}

fn encode_room_cursor(at: DateTime<Utc>, room_id: SnowflakeId) -> String {
    hex::encode(format!("{}:{}", at.timestamp_micros(), room_id))
}

fn decode_room_cursor(raw: &str) -> Result<(DateTime<Utc>, SnowflakeId), ServiceError> {
    let bytes = hex::decode(raw).map_err(|_| ServiceError::InvalidCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| ServiceError::InvalidCursor)?;
    let (micros, room_id) = text.split_once(':').ok_or(ServiceError::InvalidCursor)?;
    let micros = micros
        .parse::<i64>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    let at = DateTime::from_timestamp_micros(micros).ok_or(ServiceError::InvalidCursor)?;
    let room_id = room_id
        .parse::<SnowflakeId>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    Ok((at, room_id))
}

fn encode_group_changes_cursor(control_seq: i64) -> String {
    hex::encode(format!("gc1:{control_seq}"))
}

fn decode_group_changes_cursor(raw: &str) -> Result<i64, ServiceError> {
    let bytes = hex::decode(raw).map_err(|_| ServiceError::InvalidCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| ServiceError::InvalidCursor)?;
    let seq = text
        .strip_prefix("gc1:")
        .ok_or(ServiceError::InvalidCursor)?
        .parse::<i64>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    if seq < 0 {
        return Err(ServiceError::InvalidCursor);
    }
    Ok(seq)
}

fn encode_member_cursor(user_id: SnowflakeId) -> String {
    hex::encode(user_id.to_string())
}

fn decode_member_cursor(raw: &str) -> Result<SnowflakeId, ServiceError> {
    let bytes = hex::decode(raw).map_err(|_| ServiceError::InvalidCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| ServiceError::InvalidCursor)?;
    text.parse::<SnowflakeId>()
        .map_err(|_| ServiceError::InvalidCursor)
}

#[derive(Debug, Clone, Copy)]
struct MemberChangesCursorState {
    snapshot_acl_version: i64,
    after: Option<(i64, SnowflakeId, i64)>,
}

fn encode_member_snapshot_cursor(room_id: SnowflakeId, acl_version: i64) -> String {
    hex::encode(format!("m1:{room_id}:{acl_version}"))
}

fn encode_member_changes_page_cursor(
    room_id: SnowflakeId,
    snapshot_acl_version: i64,
    member_acl_version: i64,
    user_id: SnowflakeId,
    membership_epoch: i64,
) -> String {
    hex::encode(format!(
        "m2:{room_id}:{snapshot_acl_version}:{member_acl_version}:{user_id}:{membership_epoch}"
    ))
}

fn decode_member_changes_cursor(
    raw: &str,
    expected_room_id: SnowflakeId,
) -> Result<MemberChangesCursorState, ServiceError> {
    let bytes = hex::decode(raw).map_err(|_| ServiceError::InvalidCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| ServiceError::InvalidCursor)?;
    let parts: Vec<&str> = text.split(':').collect();
    let parse_room = |raw: &str| -> Result<(), ServiceError> {
        let room_id = raw
            .parse::<SnowflakeId>()
            .map_err(|_| ServiceError::InvalidCursor)?;
        if room_id != expected_room_id {
            return Err(ServiceError::InvalidCursor);
        }
        Ok(())
    };
    match parts.as_slice() {
        ["m1", room, acl] => {
            parse_room(room)?;
            let snapshot_acl_version = acl
                .parse::<i64>()
                .map_err(|_| ServiceError::InvalidCursor)?;
            if snapshot_acl_version <= 0 {
                return Err(ServiceError::InvalidCursor);
            }
            Ok(MemberChangesCursorState {
                snapshot_acl_version,
                after: None,
            })
        }
        ["m2", room, snapshot_acl, after_acl, user_id, epoch] => {
            parse_room(room)?;
            let snapshot_acl_version = snapshot_acl
                .parse::<i64>()
                .map_err(|_| ServiceError::InvalidCursor)?;
            let member_acl_version = after_acl
                .parse::<i64>()
                .map_err(|_| ServiceError::InvalidCursor)?;
            let user_id = user_id
                .parse::<SnowflakeId>()
                .map_err(|_| ServiceError::InvalidCursor)?;
            let membership_epoch = epoch
                .parse::<i64>()
                .map_err(|_| ServiceError::InvalidCursor)?;
            if snapshot_acl_version <= 0
                || member_acl_version <= snapshot_acl_version
                || membership_epoch <= 0
            {
                return Err(ServiceError::InvalidCursor);
            }
            Ok(MemberChangesCursorState {
                snapshot_acl_version,
                after: Some((member_acl_version, user_id, membership_epoch)),
            })
        }
        _ => Err(ServiceError::InvalidCursor),
    }
}

async fn room_exists(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM rooms WHERE id = $1)")
        .bind(room_id)
        .fetch_one(&mut **tx)
        .await
}

async fn lock_room(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
) -> Result<Option<RoomLockRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT type AS kind, status, name, acl_version, last_seq, announcement, \
         profile_version, mute_all, avatar_file_id, introduction, ex, \
         group_type, need_verification, look_member_info, apply_member_friend \
         FROM rooms WHERE id = $1 FOR UPDATE",
    )
    .bind(room_id)
    .fetch_optional(&mut **tx)
    .await
}

async fn active_member(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<Option<MemberRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT membership_epoch, role, join_seq, muted_until \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(&mut **tx)
    .await
}

async fn ensure_active_member(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<MemberRow, ServiceError> {
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_optional(&mut **tx)
        .await?;
    match status.as_deref() {
        None => Err(ServiceError::RoomNotFound),
        Some("active") => match active_member(tx, room_id, user_id).await? {
            Some(member) => Ok(member),
            None => Err(ServiceError::NotRoomMember),
        },
        Some(_) => Err(ServiceError::NotRoomMember),
    }
}

async fn bump_control_seq(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO user_sync_counters (user_id, last_control_seq) VALUES ($1, 1) \
         ON CONFLICT (user_id) DO UPDATE \
         SET last_control_seq = user_sync_counters.last_control_seq + 1, updated_at = now() \
         RETURNING last_control_seq",
    )
    .bind(user_id)
    .fetch_one(&mut **tx)
    .await
}

pub(crate) async fn add_control_event(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
    event_type: &str,
    membership_epoch: i64,
    acl_version: i64,
) -> Result<(), sqlx::Error> {
    let control_seq = bump_control_seq(tx, user_id).await?;
    sqlx::query(
        "INSERT INTO user_control_events \
         (user_id, control_seq, room_id, event_type, membership_epoch, acl_version) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(user_id)
    .bind(control_seq)
    .bind(room_id)
    .bind(event_type)
    .bind(membership_epoch)
    .bind(acl_version)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn add_outbox_event(
    tx: &mut Transaction<'_, Postgres>,
    ids: &IdGenerator,
    event_type: &str,
    aggregate_type: &str,
    aggregate_id: SnowflakeId,
    aggregate_version: i64,
    payload: serde_json::Value,
) -> Result<(), ServiceError> {
    let event_id = ids.next()?;
    sqlx::query(
        "INSERT INTO outbox_events \
         (id, event_type, schema_version, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(event_id)
    .bind(event_type)
    .bind(crate::OUTBOX_EVENT_SCHEMA_VERSION)
    .bind(aggregate_type)
    .bind(aggregate_id)
    .bind(aggregate_version)
    .bind(random_correlation_id())
    .bind(payload)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn ensure_users_exist(
    identity: &IdentityClient,
    user_ids: &[SnowflakeId],
) -> Result<(), ServiceError> {
    if user_ids.is_empty() {
        return Ok(());
    }
    let found = identity.existing_users(user_ids).await?;
    let found: HashSet<SnowflakeId> = found.into_iter().collect();
    if user_ids.iter().any(|id| !found.contains(id)) {
        return Err(ServiceError::InvalidMember);
    }
    Ok(())
}

pub(crate) async fn current_sequence_for_write(
    pool: &PgPool,
    store: &MessageStore,
    room_id: SnowflakeId,
) -> Result<i64, ServiceError> {
    match store.current_sequence(room_id).await {
        Ok(sequence) => Ok(sequence),
        Err(MessageStoreError::MissingSequence) => {
            let room_exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM rooms WHERE id = $1)")
                    .bind(room_id)
                    .fetch_one(pool)
                    .await?;
            if room_exists {
                Err(ServiceError::MessageStateUnavailable)
            } else {
                Err(ServiceError::RoomNotFound)
            }
        }
        Err(_) => Err(ServiceError::MessageStateUnavailable),
    }
}

async fn fetch_room_summary(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<Option<RoomSummaryRow>, sqlx::Error> {
    let sql = format!("{ROOM_SUMMARY_SELECT} WHERE r.id = $2");
    sqlx::query_as::<_, RoomSummaryRow>(&sql)
        .bind(user_id)
        .bind(room_id)
        .fetch_optional(&mut **tx)
        .await
}

async fn fetch_room_detail(
    pool: &PgPool,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<RoomDetail, ServiceError> {
    let mut tx = pool.begin().await?;
    let Some(row) = fetch_room_summary(&mut tx, room_id, user_id).await? else {
        return if room_exists(&mut tx, room_id).await? {
            Err(ServiceError::NotRoomMember)
        } else {
            Err(ServiceError::RoomNotFound)
        };
    };
    let group = row.group_fields(false);
    let announcement = row.announcement.clone();
    let member_count = row.member_count;
    tx.commit().await?;
    Ok(RoomDetail {
        summary: row.into_summary(),
        announcement,
        member_count,
        group,
    })
}

pub async fn get_room(
    pool: &PgPool,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<RoomDetail, ServiceError> {
    fetch_room_detail(pool, room_id, user_id).await
}

pub async fn create_room(
    pool: &PgPool,
    identity: &IdentityClient,
    files: &FilesClient,
    generator: &IdGenerator,
    message_store: &MessageStore,
    current_user: SnowflakeId,
    input: CreateRoomInput,
) -> Result<CreateRoomResult, ServiceError> {
    let kind = input.kind.as_str();
    if !matches!(kind, "direct" | "group") {
        return Err(ServiceError::InvalidRequest);
    }
    let mut ids = HashSet::new();
    if input
        .member_ids
        .iter()
        .any(|id| *id == current_user || !ids.insert(*id))
    {
        return Err(ServiceError::InvalidMember);
    }
    let mut admin_ids = HashSet::new();
    let mut announcement = String::new();
    let mut introduction = String::new();
    let mut ex = String::new();
    let mut group_type = 2i16;
    let mut need_verification = 0i16;
    let mut look_member_info = 0i16;
    let mut apply_member_friend = 0i16;
    if kind == "direct" {
        let has_group_input = !input.admin_ids.is_empty()
            || input.avatar_file_id.is_some()
            || input.announcement.is_some()
            || input.introduction.is_some()
            || input.ex.is_some()
            || input.group_type.is_some()
            || input.need_verification.is_some()
            || input.look_member_info.is_some()
            || input.apply_member_friend.is_some();
        if input.name.is_some() || input.member_ids.len() != 1 || has_group_input {
            return Err(ServiceError::InvalidMember);
        }
    } else {
        let Some(name) = input.name.as_deref() else {
            return Err(ServiceError::InvalidRequest);
        };
        if !(1..=60).contains(&name.chars().count()) {
            return Err(ServiceError::InvalidRequest);
        }
        if input.member_ids.len() > 499 {
            return Err(ServiceError::RoomMemberLimit);
        }
        if input.member_ids.is_empty() {
            return Err(ServiceError::InvalidMember);
        }
        if input
            .admin_ids
            .iter()
            .any(|id| *id == current_user || !ids.contains(id) || !admin_ids.insert(*id))
        {
            return Err(ServiceError::InvalidMember);
        }
        announcement = input.announcement.clone().unwrap_or_default();
        introduction = input.introduction.clone().unwrap_or_default();
        ex = input.ex.clone().unwrap_or_default();
        if announcement.chars().count() > 500
            || introduction.chars().count() > 500
            || ex.chars().count() > 4096
        {
            return Err(ServiceError::InvalidRequest);
        }
        group_type = input.group_type.unwrap_or(2);
        need_verification = input.need_verification.unwrap_or(0);
        look_member_info = input.look_member_info.unwrap_or(0);
        apply_member_friend = input.apply_member_friend.unwrap_or(0);
        if group_type != 2
            || !(0..=2).contains(&need_verification)
            || !(0..=1).contains(&look_member_info)
            || !(0..=1).contains(&apply_member_friend)
        {
            return Err(ServiceError::InvalidRequest);
        }
    }
    ensure_users_exist(identity, &input.member_ids).await?;

    if kind == "direct" {
        let peer = input.member_ids[0];
        let (low, high) = if current_user < peer {
            (current_user, peer)
        } else {
            (peer, current_user)
        };
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("direct:{low}:{high}"))
            .execute(&mut *tx)
            .await?;
        let existing: Option<SnowflakeId> = sqlx::query_scalar(
            "SELECT room_id FROM room_pairs WHERE user_low = $1 AND user_high = $2",
        )
        .bind(low)
        .bind(high)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(room_id) = existing {
            tx.commit().await?;
            return Ok(CreateRoomResult {
                room: fetch_room_detail(pool, room_id, current_user).await?,
                created: false,
            });
        }
        if !friendship_exists(&mut tx, current_user, peer).await? {
            return Err(ServiceError::FriendshipRequired);
        }
        let room_id = generator.next()?;
        message_store.initialize_sequence(room_id).await?;
        let (created_at, _): (DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
            "INSERT INTO rooms (id, type, created_by) VALUES ($1, 'direct', $2) \
             RETURNING created_at, last_activity_at",
        )
        .bind(room_id)
        .bind(current_user)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO room_pairs (room_id, user_low, user_high) VALUES ($1, $2, $3)")
            .bind(room_id)
            .bind(low)
            .bind(high)
            .execute(&mut *tx)
            .await?;
        let mut members = vec![(current_user, "member"), (peer, "member")];
        members.sort_by_key(|(user_id, _)| *user_id);
        for (user_id, role) in &members {
            sqlx::query(
                "INSERT INTO room_members \
                 (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
                 VALUES ($1, $2, 1, $3, 0, 0)",
            )
            .bind(room_id)
            .bind(user_id)
            .bind(role)
            .execute(&mut *tx)
            .await?;
        }
        add_room_created_events(
            &mut tx,
            generator,
            RoomCreatedEvent {
                room_id,
                kind,
                name: None,
                created_by: current_user,
                created_at,
                members: &members,
            },
        )
        .await?;
        let detail = room_detail_in_tx(&mut tx, room_id, current_user).await?;
        tx.commit().await?;
        return Ok(CreateRoomResult {
            room: detail,
            created: true,
        });
    }

    let group_name = input.name.as_deref();
    ensure_group_limits(&input.member_ids)?;
    let mut member_lows = Vec::with_capacity(input.member_ids.len());
    let mut member_highs = Vec::with_capacity(input.member_ids.len());
    for member_id in &input.member_ids {
        let (low, high) = normalized_pair(current_user, *member_id);
        member_lows.push(low);
        member_highs.push(high);
    }
    let friend_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friendships f \
         JOIN unnest($1::bigint[], $2::bigint[]) AS wanted(user_low, user_high) \
           ON f.user_low = wanted.user_low AND f.user_high = wanted.user_high",
    )
    .bind(&member_lows)
    .bind(&member_highs)
    .fetch_one(pool)
    .await?;
    if friend_count != input.member_ids.len() as i64 {
        return Err(ServiceError::FriendshipRequired);
    }
    let room_id = generator.next()?;
    message_store.initialize_sequence(room_id).await?;
    if let Some(avatar_file_id) = input.avatar_file_id {
        files
            .reserve_room_avatar(room_id, current_user, avatar_file_id, 1)
            .await?;
    }
    let mut tx = pool.begin().await?;
    let friend_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM friendships f \
         JOIN unnest($1::bigint[], $2::bigint[]) AS wanted(user_low, user_high) \
           ON f.user_low = wanted.user_low AND f.user_high = wanted.user_high",
    )
    .bind(&member_lows)
    .bind(&member_highs)
    .fetch_one(&mut *tx)
    .await?;
    if friend_count != input.member_ids.len() as i64 {
        return Err(ServiceError::FriendshipRequired);
    }
    let (created_at, _): (DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO rooms \
         (id, type, name, created_by, avatar_file_id, announcement, introduction, ex, \
          group_type, need_verification, look_member_info, apply_member_friend, \
          announcement_updated_at, announcement_updated_by) \
         VALUES ($1, 'group', $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, \
                 CASE WHEN $5 = '' THEN NULL ELSE now() END, \
                 CASE WHEN $5 = '' THEN NULL ELSE $3 END) \
         RETURNING created_at, last_activity_at",
    )
    .bind(room_id)
    .bind(group_name)
    .bind(current_user)
    .bind(input.avatar_file_id)
    .bind(&announcement)
    .bind(&introduction)
    .bind(&ex)
    .bind(group_type)
    .bind(need_verification)
    .bind(look_member_info)
    .bind(apply_member_friend)
    .fetch_one(&mut *tx)
    .await?;
    let mut members = Vec::with_capacity(input.member_ids.len() + 1);
    members.push((current_user, "owner"));
    members.extend(input.member_ids.iter().map(|id| {
        (
            *id,
            if admin_ids.contains(id) {
                "admin"
            } else {
                "member"
            },
        )
    }));
    members.sort_by_key(|(user_id, _)| *user_id);
    for (user_id, role) in &members {
        let inviter_user_id = (*user_id != current_user).then_some(current_user);
        sqlx::query(
            "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, \
              join_source, inviter_user_id, operator_user_id, group_nickname, member_ex, \
              member_acl_version) \
             VALUES ($1, $2, 1, $3, 0, 0, 'create', $4, $5, '', '', 1)",
        )
        .bind(room_id)
        .bind(user_id)
        .bind(role)
        .bind(inviter_user_id)
        .bind(current_user)
        .execute(&mut *tx)
        .await?;
    }
    add_room_created_events(
        &mut tx,
        generator,
        RoomCreatedEvent {
            room_id,
            kind,
            name: group_name,
            created_by: current_user,
            created_at,
            members: &members,
        },
    )
    .await?;
    if let Some(file_id) = input.avatar_file_id {
        add_outbox_event(
            &mut tx,
            generator,
            "file.reference.confirmed",
            "room",
            room_id,
            1,
            file_reference_payload("room_avatar", room_id, Some(room_id), 1, &[file_id]),
        )
        .await?;
    }
    let detail = room_detail_in_tx(&mut tx, room_id, current_user).await?;
    tx.commit().await?;
    Ok(CreateRoomResult {
        room: detail,
        created: true,
    })
}

/// Ensures the real direct conversation used by a privileged business
/// notification target. Notification senders are not required to be friends
/// with the target user (the endpoint verifies the platform admin caller and
/// the notification account separately), so this deliberately does not call
/// the user-facing friendship gate. The pair is still unique and serialized
/// with the same advisory lock as normal direct-room creation.
pub async fn ensure_notification_direct_room(
    pool: &PgPool,
    message_store: &MessageStore,
    generator: &IdGenerator,
    notification_sender: SnowflakeId,
    target_user: SnowflakeId,
) -> Result<SnowflakeId, ServiceError> {
    if notification_sender == target_user {
        return Err(ServiceError::InvalidRequest);
    }
    let (low, high) = normalized_pair(notification_sender, target_user);
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("direct:{low}:{high}"))
        .execute(&mut *tx)
        .await?;
    let existing: Option<SnowflakeId> =
        sqlx::query_scalar("SELECT room_id FROM room_pairs WHERE user_low = $1 AND user_high = $2")
            .bind(low)
            .bind(high)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(room_id) = existing {
        let status: Option<String> = sqlx::query_scalar("SELECT status FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_optional(&mut *tx)
            .await?;
        tx.commit().await?;
        return status
            .filter(|status| status == "active")
            .map(|_| room_id)
            .ok_or(ServiceError::RoomNotFound);
    }

    let room_id = generator.next()?;
    message_store.initialize_sequence(room_id).await?;
    let (created_at, _): (DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO rooms (id, type, created_by) VALUES ($1, 'direct', $2) \
         RETURNING created_at, last_activity_at",
    )
    .bind(room_id)
    .bind(notification_sender)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO room_pairs (room_id, user_low, user_high) VALUES ($1, $2, $3)")
        .bind(room_id)
        .bind(low)
        .bind(high)
        .execute(&mut *tx)
        .await?;
    let mut members = vec![(notification_sender, "member"), (target_user, "member")];
    members.sort_by_key(|(user_id, _)| *user_id);
    for (user_id, role) in &members {
        sqlx::query(
            "INSERT INTO room_members \
             (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
             VALUES ($1, $2, 1, $3, 0, 0)",
        )
        .bind(room_id)
        .bind(user_id)
        .bind(role)
        .execute(&mut *tx)
        .await?;
    }
    add_room_created_events(
        &mut tx,
        generator,
        RoomCreatedEvent {
            room_id,
            kind: "direct",
            name: None,
            created_by: notification_sender,
            created_at,
            members: &members,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(room_id)
}

fn ensure_group_limits(member_ids: &[SnowflakeId]) -> Result<(), ServiceError> {
    if 1 + member_ids.len() as i64 > MAX_GROUP_MEMBERS {
        return Err(ServiceError::RoomMemberLimit);
    }
    Ok(())
}

struct RoomCreatedEvent<'a> {
    room_id: SnowflakeId,
    kind: &'a str,
    name: Option<&'a str>,
    created_by: SnowflakeId,
    created_at: DateTime<Utc>,
    members: &'a [(SnowflakeId, &'a str)],
}

async fn add_room_created_events(
    tx: &mut Transaction<'_, Postgres>,
    generator: &IdGenerator,
    event: RoomCreatedEvent<'_>,
) -> Result<(), ServiceError> {
    for (user_id, _) in event.members {
        add_control_event(tx, *user_id, event.room_id, "room.added", 1, 1).await?;
    }
    let member_payload: Vec<serde_json::Value> = event
        .members
        .iter()
        .map(|(user_id, role)| {
            serde_json::json!({
                "user_id": user_id,
                "membership_epoch": 1,
                "role": role,
                "join_seq": 0,
            })
        })
        .collect();
    add_outbox_event(
        tx,
        generator,
        "room.created",
        "room",
        event.room_id,
        1,
        serde_json::json!({
            "room_id": event.room_id,
            "type": event.kind,
            "name": event.name,
            "created_by": event.created_by,
            "acl_version": 1,
            "created_at": event.created_at,
            "members": member_payload,
        }),
    )
    .await
}

pub async fn list_rooms(
    pool: &PgPool,
    user_id: SnowflakeId,
    kind: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
) -> Result<RoomListResponse, ServiceError> {
    if let Some(kind) = kind.as_deref() {
        if !matches!(kind, "direct" | "group") {
            return Err(ServiceError::InvalidRequest);
        }
    }
    let limit = parse_limit(limit)?;
    let cursor = match cursor {
        Some(raw) => Some(decode_room_cursor(&raw)?),
        None => None,
    };
    let cursor_at = cursor.map(|(at, _)| at);
    let cursor_id = cursor.map(|(_, id)| id);
    let sql = format!(
        "{ROOM_SUMMARY_SELECT} \
         WHERE ($2::timestamptz IS NULL OR (r.last_activity_at, r.id) < ($2::timestamptz, $3::bigint)) \
           AND ($4::text IS NULL OR r.type = $4) \
         ORDER BY r.last_activity_at DESC, r.id DESC LIMIT $5"
    );
    let mut tx = pool.begin().await?;
    let mut rows = sqlx::query_as::<_, RoomSummaryRow>(&sql)
        .bind(user_id)
        .bind(cursor_at)
        .bind(cursor_id)
        .bind(kind)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|row| encode_room_cursor(row.last_activity_at, row.id))
    } else {
        None
    };
    Ok(RoomListResponse {
        items: rows
            .into_iter()
            .map(|row| {
                let group = row.group_fields(true);
                RoomListItem {
                    summary: row.into_summary(),
                    group,
                }
            })
            .collect(),
        has_more,
        next_cursor,
    })
}

pub async fn list_members(
    pool: &PgPool,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
    role: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
) -> Result<MemberListResponse, ServiceError> {
    validate_member_role_filter(role.as_deref())?;
    let limit = parse_limit(limit)?;
    let cursor = match cursor {
        Some(raw) => Some(decode_member_cursor(&raw)?),
        None => None,
    };
    let mut tx = begin_room_read(pool).await?;
    ensure_member_read_access(&mut tx, room_id, user_id, None).await?;
    let acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
    let member_cursor = encode_member_snapshot_cursor(room_id, acl_version);
    let mut rows = sqlx::query_as::<_, RoomMemberView>(&format!(
        "SELECT {ROOM_MEMBER_COLUMNS} FROM room_members \
         WHERE room_id = $1 AND left_at IS NULL \
         AND ($2::bigint IS NULL OR user_id > $2::bigint) \
         AND ($3::text IS NULL OR role = $3) \
         ORDER BY user_id ASC LIMIT $4"
    ))
    .bind(room_id)
    .bind(cursor)
    .bind(role)
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|member| encode_member_cursor(member.user_id))
    } else {
        None
    };
    Ok(MemberListResponse {
        items: rows,
        has_more,
        next_cursor,
        acl_version,
        member_cursor,
    })
}

pub async fn get_room_member(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
) -> Result<RoomMemberView, ServiceError> {
    let mut tx = begin_room_read(pool).await?;
    ensure_member_read_access(
        &mut tx,
        room_id,
        current_user,
        (target_user == current_user).then_some(current_user),
    )
    .await?;
    let member = active_member_view(&mut tx, room_id, target_user)
        .await?
        .ok_or(ServiceError::MemberNotFound)?;
    tx.commit().await?;
    Ok(member)
}

pub async fn list_members_batch(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    input: MemberBatchInput,
) -> Result<MemberBatchResponse, ServiceError> {
    if input.user_ids.len() > MAX_GROUP_MEMBERS as usize {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = begin_room_read(pool).await?;
    ensure_member_read_access(&mut tx, room_id, current_user, None).await?;
    let items = if input.user_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as::<_, RoomMemberView>(&format!(
            "SELECT {ROOM_MEMBER_COLUMNS} FROM room_members \
             WHERE room_id = $1 AND left_at IS NULL \
               AND user_id = ANY($2::bigint[]) \
             ORDER BY user_id ASC"
        ))
        .bind(room_id)
        .bind(&input.user_ids)
        .fetch_all(&mut *tx)
        .await?
    };
    tx.commit().await?;
    Ok(MemberBatchResponse { items })
}

pub async fn list_member_ids(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<MemberIdListResponse, ServiceError> {
    let mut tx = begin_room_read(pool).await?;
    ensure_member_read_access(&mut tx, room_id, current_user, None).await?;
    let acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
    let user_ids: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT user_id FROM room_members \
         WHERE room_id = $1 AND left_at IS NULL ORDER BY user_id ASC",
    )
    .bind(room_id)
    .fetch_all(&mut *tx)
    .await?;
    let member_cursor = encode_member_snapshot_cursor(room_id, acl_version);
    tx.commit().await?;
    Ok(MemberIdListResponse {
        user_ids,
        acl_version,
        member_cursor,
    })
}

pub async fn list_member_changes(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    cursor: String,
    limit: Option<i64>,
) -> Result<MemberChangeListResponse, ServiceError> {
    let limit = parse_limit(limit)?;
    let mut tx = begin_room_read(pool).await?;
    ensure_member_read_access(&mut tx, room_id, current_user, None).await?;
    let acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
    let state = decode_member_changes_cursor(&cursor, room_id)?;
    if state.snapshot_acl_version > acl_version {
        return Err(ServiceError::InvalidCursor);
    }
    let page = fetch_member_changes_page(
        &mut tx,
        room_id,
        state.snapshot_acl_version,
        state.after,
        limit,
    )
    .await?;
    tx.commit().await?;
    Ok(page)
}

pub async fn list_members_changes_batch(
    pool: &PgPool,
    current_user: SnowflakeId,
    input: MemberChangesQueryInput,
) -> Result<GroupMemberChangesResponse, ServiceError> {
    if input.groups.len() > 50 {
        return Err(ServiceError::InvalidRequest);
    }
    let limit = parse_limit(input.limit)?;
    let mut tx = begin_room_read(pool).await?;
    let mut contexts = Vec::with_capacity(input.groups.len());
    for group in &input.groups {
        ensure_member_read_access(&mut tx, group.room_id, current_user, None).await?;
        let acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
            .bind(group.room_id)
            .fetch_one(&mut *tx)
            .await?;
        let state = decode_member_changes_cursor(&group.cursor, group.room_id)?;
        if state.snapshot_acl_version > acl_version {
            return Err(ServiceError::InvalidCursor);
        }
        contexts.push((group.room_id, state));
    }
    let mut groups = Vec::with_capacity(contexts.len());
    for (room_id, state) in contexts {
        let page = fetch_member_changes_page(
            &mut tx,
            room_id,
            state.snapshot_acl_version,
            state.after,
            limit,
        )
        .await?;
        groups.push(GroupMemberChangesGroup {
            room_id,
            items: page.items,
            has_more: page.has_more,
            next_cursor: page.next_cursor,
        });
    }
    tx.commit().await?;
    Ok(GroupMemberChangesResponse { groups })
}

pub async fn update_member_profile(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
    input: MemberProfileInput,
) -> Result<RoomMemberView, ServiceError> {
    if input
        .group_nickname
        .as_deref()
        .is_some_and(|value| value.chars().count() > 60)
        || input
            .member_ex
            .as_deref()
            .is_some_and(|value| value.chars().count() > 4096)
    {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = pool.begin().await?;
    lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    ensure_member_profile_access(&mut tx, room_id, current_user, target_user).await?;
    let current = active_member_view(&mut tx, room_id, target_user)
        .await?
        .ok_or(ServiceError::MemberNotFound)?;
    let group_nickname = input
        .group_nickname
        .unwrap_or_else(|| current.group_nickname.clone());
    let member_ex = input.member_ex.unwrap_or_else(|| current.member_ex.clone());
    if group_nickname == current.group_nickname && member_ex == current.member_ex {
        tx.commit().await?;
        return Ok(current);
    }
    let new_acl_version: i64 = sqlx::query_scalar(
        "UPDATE rooms SET acl_version = acl_version + 1 WHERE id = $1 RETURNING acl_version",
    )
    .bind(room_id)
    .fetch_one(&mut *tx)
    .await?;
    let member = sqlx::query_as::<_, RoomMemberView>(&format!(
        "UPDATE room_members \
         SET group_nickname = $1, member_ex = $2, member_acl_version = $3 \
         WHERE room_id = $4 AND user_id = $5 AND membership_epoch = $6 AND left_at IS NULL \
         RETURNING {ROOM_MEMBER_COLUMNS}"
    ))
    .bind(group_nickname)
    .bind(member_ex)
    .bind(new_acl_version)
    .bind(room_id)
    .bind(target_user)
    .bind(current.membership_epoch)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(member)
}

pub async fn send_group_friend_request(
    pool: &PgPool,
    generator: &IdGenerator,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
    message: Option<String>,
) -> Result<SendFriendRequestResult, ServiceError> {
    if target_user == current_user {
        return Err(ServiceError::InvalidRequest);
    }
    let message = message.unwrap_or_default();
    validate_friend_request_message(&message)?;
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    active_member(&mut tx, room_id, target_user)
        .await?
        .ok_or(ServiceError::MemberNotFound)?;
    if caller.role != "owner" && caller.role != "admin" && room.apply_member_friend == 1 {
        return Err(ServiceError::GroupMemberFriendDisabled);
    }
    let result =
        send_friend_request_in_tx(&mut tx, generator, current_user, target_user, message).await?;
    tx.commit().await?;
    Ok(result)
}

pub async fn get_group_summary(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
) -> Result<GroupSummary, ServiceError> {
    let mut tx = begin_room_read(pool).await?;
    ensure_active_group_member(&mut tx, room_id, current_user).await?;
    let row = fetch_room_summary(&mut tx, room_id, current_user)
        .await?
        .ok_or(ServiceError::Internal)?;
    let summary = GroupSummary {
        id: row.id,
        kind: row.kind,
        name: row.name,
        avatar_file_id: row.avatar_file_id,
        owner_user_id: row.owner_user_id,
        member_count: row.member_count,
        announcement: row.announcement,
        announcement_updated_at: row.announcement_updated_at,
        announcement_updated_by: row.announcement_updated_by,
        introduction: row.introduction,
        ex: row.ex,
        group_type: row.group_type,
        need_verification: row.need_verification,
        look_member_info: row.look_member_info,
        apply_member_friend: row.apply_member_friend,
        status: row.status,
        profile_version: row.profile_version,
        acl_version: row.acl_version,
        mute_all: row.mute_all,
        created_by: row.created_by,
        created_at: row.created_at,
        last_activity_at: row.last_activity_at,
        last_seq: row.last_seq,
        last_change_seq: row.last_change_seq,
    };
    tx.commit().await?;
    Ok(summary)
}

pub async fn add_member(
    pool: &PgPool,
    identity: &IdentityClient,
    generator: &IdGenerator,
    message_store: &MessageStore,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
) -> Result<AddMemberResponse, ServiceError> {
    ensure_users_exist(identity, &[target_user]).await?;
    let join_seq = current_sequence_for_write(pool, message_store, room_id).await?;
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind == "direct" {
        return Err(ServiceError::DirectMembersImmutable);
    }
    if active_member(&mut tx, room_id, target_user)
        .await?
        .is_some()
    {
        return Err(ServiceError::MemberExists);
    }
    if !friendship_exists(&mut tx, current_user, target_user).await? {
        return Err(ServiceError::FriendshipRequired);
    }
    if caller.role != "owner" && caller.role != "admin" && room.need_verification == 1 {
        if let Some(request) = fetch_pending_group_request(&mut tx, room_id, target_user).await? {
            tx.commit().await?;
            return Ok(AddMemberResponse::Pending(request));
        }
        if active_member_count(&mut tx, room_id).await? >= MAX_GROUP_MEMBERS {
            return Err(ServiceError::RoomMemberLimit);
        }
        let request = sqlx::query_as::<_, GroupJoinRequestView>(&format!(
            "INSERT INTO group_join_requests \
             (id, room_id, user_id, join_source, inviter_user_id, message, ex) \
             VALUES ($1, $2, $3, 'invite', $4, '', '') \
             RETURNING {GROUP_JOIN_REQUEST_COLUMNS}"
        ))
        .bind(generator.next()?)
        .bind(room_id)
        .bind(target_user)
        .bind(current_user)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(AddMemberResponse::Pending(request));
    }
    if active_member_count(&mut tx, room_id).await? >= MAX_GROUP_MEMBERS {
        return Err(ServiceError::RoomMemberLimit);
    }
    let member = insert_group_member_in_tx(
        &mut tx,
        generator,
        room_id,
        target_user,
        join_seq,
        "invite",
        Some(current_user),
        current_user,
    )
    .await?;
    cancel_pending_group_requests_in_tx(&mut tx, room_id, target_user).await?;
    tx.commit().await?;
    Ok(AddMemberResponse::Member(member))
}

fn validate_group_request_status(status: Option<&str>) -> Result<(), ServiceError> {
    match status {
        None | Some("pending" | "accepted" | "rejected" | "cancelled") => Ok(()),
        Some(_) => Err(ServiceError::InvalidRequest),
    }
}

fn validate_group_request_direction(direction: Option<&str>) -> Result<(), ServiceError> {
    match direction {
        Some("incoming" | "outgoing") => Ok(()),
        _ => Err(ServiceError::InvalidRequest),
    }
}

async fn fetch_pending_group_request(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<Option<GroupJoinRequestView>, sqlx::Error> {
    sqlx::query_as::<_, GroupJoinRequestView>(&format!(
        "SELECT {GROUP_JOIN_REQUEST_COLUMNS} FROM group_join_requests \
         WHERE room_id = $1 AND user_id = $2 AND status = 'pending' \
         ORDER BY created_at DESC, id DESC LIMIT 1"
    ))
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(&mut **tx)
    .await
}

async fn fetch_latest_group_request(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<Option<GroupJoinRequestView>, sqlx::Error> {
    sqlx::query_as::<_, GroupJoinRequestView>(&format!(
        "SELECT {GROUP_JOIN_REQUEST_COLUMNS} FROM group_join_requests \
         WHERE room_id = $1 AND user_id = $2 \
         ORDER BY created_at DESC, id DESC LIMIT 1"
    ))
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(&mut **tx)
    .await
}

async fn lock_group_join_request_for_decision(
    tx: &mut Transaction<'_, Postgres>,
    request_id: SnowflakeId,
    room_id: SnowflakeId,
    current_user: SnowflakeId,
) -> Result<(RoomLockRow, GroupJoinRequestView), ServiceError> {
    let room = lock_active_group_for_admin(tx, room_id, current_user).await?;
    let request = sqlx::query_as::<_, GroupJoinRequestView>(&format!(
        "SELECT {GROUP_JOIN_REQUEST_COLUMNS} FROM group_join_requests \
         WHERE id = $1 AND room_id = $2 FOR UPDATE"
    ))
    .bind(request_id)
    .bind(room_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(ServiceError::GroupRequestNotFound)?;
    Ok((room, request))
}

pub async fn create_group_join_request(
    pool: &PgPool,
    generator: &IdGenerator,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    input: GroupJoinRequestInput,
) -> Result<GroupJoinRequestResult, ServiceError> {
    let message = input.message.unwrap_or_default();
    let ex = input.ex.unwrap_or_default();
    if message.chars().count() > 200 || ex.chars().count() > 4096 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    if room.kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    if room.status != "active" {
        return Err(ServiceError::RoomNotFound);
    }
    if let Some(member) = active_member_view(&mut tx, room_id, current_user).await? {
        tx.commit().await?;
        return Ok(GroupJoinRequestResult {
            response: GroupJoinResponse {
                outcome: "already_member",
                request: None,
                member: Some(member),
            },
            created: false,
        });
    }
    if room.need_verification == 2 {
        if active_member_count(&mut tx, room_id).await? >= MAX_GROUP_MEMBERS {
            return Err(ServiceError::RoomMemberLimit);
        }
        let member = insert_group_member_in_tx(
            &mut tx,
            generator,
            room_id,
            current_user,
            room.last_seq,
            "direct",
            None,
            current_user,
        )
        .await?;
        cancel_pending_group_requests_in_tx(&mut tx, room_id, current_user).await?;
        tx.commit().await?;
        return Ok(GroupJoinRequestResult {
            response: GroupJoinResponse {
                outcome: "joined",
                request: None,
                member: Some(member),
            },
            created: true,
        });
    }
    if let Some(request) = fetch_pending_group_request(&mut tx, room_id, current_user).await? {
        tx.commit().await?;
        return Ok(GroupJoinRequestResult {
            response: GroupJoinResponse {
                outcome: "pending",
                request: Some(request),
                member: None,
            },
            created: false,
        });
    }
    if active_member_count(&mut tx, room_id).await? >= MAX_GROUP_MEMBERS {
        return Err(ServiceError::RoomMemberLimit);
    }
    let request = sqlx::query_as::<_, GroupJoinRequestView>(&format!(
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, join_source, message, ex) \
         VALUES ($1, $2, $3, 'request', $4, $5) \
         RETURNING {GROUP_JOIN_REQUEST_COLUMNS}"
    ))
    .bind(generator.next()?)
    .bind(room_id)
    .bind(current_user)
    .bind(message)
    .bind(ex)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(GroupJoinRequestResult {
        response: GroupJoinResponse {
            outcome: "pending",
            request: Some(request),
            member: None,
        },
        created: true,
    })
}

pub async fn accept_group_join_request(
    pool: &PgPool,
    generator: &IdGenerator,
    current_user: SnowflakeId,
    request_id: SnowflakeId,
    input: GroupJoinDecisionInput,
) -> Result<GroupJoinResponse, ServiceError> {
    let handle_message = input.handle_message.unwrap_or_default();
    if handle_message.chars().count() > 200 {
        return Err(ServiceError::InvalidRequest);
    }
    let room_id: Option<SnowflakeId> =
        sqlx::query_scalar("SELECT room_id FROM group_join_requests WHERE id = $1")
            .bind(request_id)
            .fetch_optional(pool)
            .await?;
    let room_id = room_id.ok_or(ServiceError::GroupRequestNotFound)?;
    let mut tx = pool.begin().await?;
    let (room, request) =
        lock_group_join_request_for_decision(&mut tx, request_id, room_id, current_user).await?;
    match request.status.as_str() {
        "accepted" => {
            let member = active_member_view(&mut tx, room_id, request.user_id).await?;
            tx.commit().await?;
            Ok(GroupJoinResponse {
                outcome: "accepted",
                request: Some(request),
                member,
            })
        }
        "pending" => {
            if active_member(&mut tx, room_id, request.user_id)
                .await?
                .is_some()
            {
                return Err(ServiceError::GroupRequestConflict);
            }
            if active_member_count(&mut tx, room_id).await? >= MAX_GROUP_MEMBERS {
                return Err(ServiceError::RoomMemberLimit);
            }
            let member = insert_group_member_in_tx(
                &mut tx,
                generator,
                room_id,
                request.user_id,
                room.last_seq,
                &request.join_source,
                request.inviter_user_id,
                current_user,
            )
            .await?;
            let request = sqlx::query_as::<_, GroupJoinRequestView>(&format!(
                "UPDATE group_join_requests \
                 SET status = 'accepted', handled_by = $2, handle_message = $3, resolved_at = now() \
                 WHERE id = $1 \
                 RETURNING {GROUP_JOIN_REQUEST_COLUMNS}"
            ))
            .bind(request_id)
            .bind(current_user)
            .bind(handle_message)
            .fetch_one(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(GroupJoinResponse {
                outcome: "accepted",
                request: Some(request),
                member: Some(member),
            })
        }
        "rejected" | "cancelled" => Err(ServiceError::GroupRequestConflict),
        _ => Err(ServiceError::Internal),
    }
}

pub async fn reject_group_join_request(
    pool: &PgPool,
    current_user: SnowflakeId,
    request_id: SnowflakeId,
    input: GroupJoinDecisionInput,
) -> Result<GroupJoinResponse, ServiceError> {
    let handle_message = input.handle_message.unwrap_or_default();
    if handle_message.chars().count() > 200 {
        return Err(ServiceError::InvalidRequest);
    }
    let room_id: Option<SnowflakeId> =
        sqlx::query_scalar("SELECT room_id FROM group_join_requests WHERE id = $1")
            .bind(request_id)
            .fetch_optional(pool)
            .await?;
    let room_id = room_id.ok_or(ServiceError::GroupRequestNotFound)?;
    let mut tx = pool.begin().await?;
    let (_room, request) =
        lock_group_join_request_for_decision(&mut tx, request_id, room_id, current_user).await?;
    match request.status.as_str() {
        "rejected" => {
            tx.commit().await?;
            Ok(GroupJoinResponse {
                outcome: "rejected",
                request: Some(request),
                member: None,
            })
        }
        "pending" => {
            let request = sqlx::query_as::<_, GroupJoinRequestView>(&format!(
                "UPDATE group_join_requests \
                 SET status = 'rejected', handled_by = $2, handle_message = $3, resolved_at = now() \
                 WHERE id = $1 \
                 RETURNING {GROUP_JOIN_REQUEST_COLUMNS}"
            ))
            .bind(request_id)
            .bind(current_user)
            .bind(handle_message)
            .fetch_one(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(GroupJoinResponse {
                outcome: "rejected",
                request: Some(request),
                member: None,
            })
        }
        "accepted" | "cancelled" => Err(ServiceError::GroupRequestConflict),
        _ => Err(ServiceError::Internal),
    }
}

pub async fn list_group_join_requests(
    pool: &PgPool,
    current_user: SnowflakeId,
    query: GroupJoinRequestListQuery,
) -> Result<GroupJoinRequestListResponse, ServiceError> {
    let GroupJoinRequestListQuery {
        direction,
        room_id,
        status,
        cursor,
        limit,
    } = query;
    validate_group_request_direction(direction.as_deref())?;
    validate_group_request_status(status.as_deref())?;
    let limit = parse_limit(limit)?;
    let cursor = match cursor {
        Some(raw) => Some(decode_room_cursor(&raw)?),
        None => None,
    };
    let cursor_at = cursor.map(|(created_at, _)| created_at);
    let cursor_id = cursor.map(|(_, id)| id);
    let mut tx = begin_read_snapshot(pool).await?;
    let sql = match direction.as_deref() {
        Some("incoming") => format!(
            "SELECT {GROUP_JOIN_REQUEST_COLUMNS} FROM group_join_requests g \
             WHERE EXISTS ( \
                 SELECT 1 FROM rooms r \
                 JOIN room_members m ON m.room_id = r.id AND m.user_id = $1 AND m.left_at IS NULL \
                 WHERE r.id = g.room_id AND r.type = 'group' AND r.status = 'active' \
                   AND m.role IN ('owner', 'admin') \
             ) \
             AND ($2::bigint IS NULL OR g.room_id = $2) \
             AND ($3::text IS NULL OR g.status = $3) \
             AND ($4::timestamptz IS NULL OR (g.created_at, g.id) < ($4::timestamptz, $5::bigint)) \
             ORDER BY g.created_at DESC, g.id DESC LIMIT $6"
        ),
        Some("outgoing") => format!(
            "SELECT {GROUP_JOIN_REQUEST_COLUMNS} FROM group_join_requests g \
             WHERE g.user_id = $1 \
             AND ($2::bigint IS NULL OR g.room_id = $2) \
             AND ($3::text IS NULL OR g.status = $3) \
             AND ($4::timestamptz IS NULL OR (g.created_at, g.id) < ($4::timestamptz, $5::bigint)) \
             ORDER BY g.created_at DESC, g.id DESC LIMIT $6"
        ),
        _ => return Err(ServiceError::InvalidRequest),
    };
    let mut rows = sqlx::query_as::<_, GroupJoinRequestView>(&sql)
        .bind(current_user)
        .bind(room_id)
        .bind(status)
        .bind(cursor_at)
        .bind(cursor_id)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|request| encode_room_cursor(request.created_at, request.id))
    } else {
        None
    };
    Ok(GroupJoinRequestListResponse {
        items: rows,
        has_more,
        next_cursor,
    })
}

pub async fn list_room_group_join_requests(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    query: GroupRoomJoinRequestQuery,
) -> Result<GroupJoinRequestListResponse, ServiceError> {
    validate_group_request_status(query.status.as_deref())?;
    let limit = parse_limit(query.limit)?;
    let cursor = match query.cursor {
        Some(raw) => Some(decode_room_cursor(&raw)?),
        None => None,
    };
    let cursor_at = cursor.map(|(created_at, _)| created_at);
    let cursor_id = cursor.map(|(_, id)| id);
    let mut tx = begin_read_snapshot(pool).await?;
    ensure_active_group_read(&mut tx, room_id).await?;
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(current_user)
    .fetch_optional(&mut *tx)
    .await?;
    match role.as_deref() {
        None => return Err(ServiceError::NotRoomMember),
        Some("owner" | "admin") => {}
        Some(_) => return Err(ServiceError::Forbidden),
    }
    let mut rows = sqlx::query_as::<_, GroupJoinRequestView>(&format!(
        "SELECT {GROUP_JOIN_REQUEST_COLUMNS} FROM group_join_requests \
         WHERE room_id = $1 \
         AND ($2::text IS NULL OR status = $2) \
         AND ($3::timestamptz IS NULL OR (created_at, id) < ($3::timestamptz, $4::bigint)) \
         ORDER BY created_at DESC, id DESC LIMIT $5"
    ))
    .bind(room_id)
    .bind(query.status)
    .bind(cursor_at)
    .bind(cursor_id)
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|request| encode_room_cursor(request.created_at, request.id))
    } else {
        None
    };
    Ok(GroupJoinRequestListResponse {
        items: rows,
        has_more,
        next_cursor,
    })
}

pub async fn list_group_ids(
    pool: &PgPool,
    current_user: SnowflakeId,
) -> Result<GroupIdListResponse, ServiceError> {
    let mut tx = begin_read_snapshot(pool).await?;
    let group_ids = sqlx::query_scalar::<_, SnowflakeId>(
        "SELECT r.id \
         FROM rooms r \
         JOIN room_members rm \
           ON rm.room_id = r.id AND rm.user_id = $1 AND rm.left_at IS NULL \
         WHERE r.type = 'group' AND r.status = 'active' \
         ORDER BY r.id ASC",
    )
    .bind(current_user)
    .fetch_all(&mut *tx)
    .await?;
    let control_seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE( \
             (SELECT last_control_seq FROM user_sync_counters WHERE user_id = $1), \
             0 \
         )",
    )
    .bind(current_user)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(GroupIdListResponse {
        group_ids,
        snapshot_cursor: encode_group_changes_cursor(control_seq),
    })
}

pub async fn list_group_changes(
    pool: &PgPool,
    current_user: SnowflakeId,
    cursor: String,
    limit: Option<i64>,
) -> Result<GroupChangeListResponse, ServiceError> {
    let limit = parse_limit(limit)?;
    let after = decode_group_changes_cursor(&cursor)?;
    let mut tx = begin_read_snapshot(pool).await?;
    let upper: i64 = sqlx::query_scalar(
        "SELECT COALESCE( \
             (SELECT last_control_seq FROM user_sync_counters WHERE user_id = $1), \
             0 \
         )",
    )
    .bind(current_user)
    .fetch_one(&mut *tx)
    .await?;
    if after > upper {
        return Err(ServiceError::ResetRequiredGroupChanges);
    }
    let min: Option<i64> =
        sqlx::query_scalar("SELECT MIN(control_seq) FROM user_control_events WHERE user_id = $1")
            .bind(current_user)
            .fetch_one(&mut *tx)
            .await?;
    if min.is_some_and(|min| after.saturating_add(1) < min) {
        return Err(ServiceError::ResetRequiredGroupChanges);
    }
    let mut rows = sqlx::query_as::<_, GroupChangeView>(
        "SELECT e.control_seq, \
                e.room_id, \
                CASE e.event_type WHEN 'room.added' THEN 'added' ELSE 'removed' END AS change, \
                e.acl_version, \
                e.occurred_at \
         FROM user_control_events e \
         JOIN rooms r ON r.id = e.room_id AND r.type = 'group' \
         WHERE e.user_id = $1 \
           AND e.control_seq > $2 \
           AND e.control_seq <= $3 \
         ORDER BY e.control_seq ASC \
         LIMIT $4",
    )
    .bind(current_user)
    .bind(after)
    .bind(upper)
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_seq = if has_more {
        rows.last().map(|row| row.control_seq).unwrap_or(after)
    } else {
        upper
    };
    tx.commit().await?;
    Ok(GroupChangeListResponse {
        items: rows,
        has_more,
        next_cursor: Some(encode_group_changes_cursor(next_seq)),
    })
}

pub async fn get_room_group_join_request(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
) -> Result<GroupJoinRequestView, ServiceError> {
    let mut tx = begin_read_snapshot(pool).await?;
    ensure_active_group_read(&mut tx, room_id).await?;
    if current_user != target_user {
        let role: Option<String> = sqlx::query_scalar(
            "SELECT role FROM room_members \
             WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
        )
        .bind(room_id)
        .bind(current_user)
        .fetch_optional(&mut *tx)
        .await?;
        match role.as_deref() {
            None => return Err(ServiceError::NotRoomMember),
            Some("owner" | "admin") => {}
            Some(_) => return Err(ServiceError::Forbidden),
        }
    }
    let request = fetch_latest_group_request(&mut tx, room_id, target_user)
        .await?
        .ok_or(ServiceError::GroupRequestNotFound)?;
    tx.commit().await?;
    Ok(request)
}

pub async fn count_incoming_group_join_requests(
    pool: &PgPool,
    current_user: SnowflakeId,
) -> Result<GroupJoinRequestCountResponse, ServiceError> {
    let mut tx = begin_read_snapshot(pool).await?;
    let incoming_pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_join_requests g \
         WHERE g.status = 'pending' AND EXISTS ( \
             SELECT 1 FROM rooms r \
             JOIN room_members m ON m.room_id = r.id AND m.user_id = $1 AND m.left_at IS NULL \
             WHERE r.id = g.room_id AND r.type = 'group' AND r.status = 'active' \
               AND m.role IN ('owner', 'admin') \
         )",
    )
    .bind(current_user)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(GroupJoinRequestCountResponse { incoming_pending })
}

pub async fn remove_member(
    pool: &PgPool,
    generator: &IdGenerator,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
    expected_epoch: i64,
) -> Result<(), ServiceError> {
    if expected_epoch <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind == "direct" {
        return Err(ServiceError::DirectMembersImmutable);
    }
    let target = if target_user == current_user {
        if caller.role == "owner" {
            return Err(ServiceError::OwnerCannotLeave);
        }
        caller
    } else {
        let target = active_member(&mut tx, room_id, target_user)
            .await?
            .ok_or(ServiceError::MemberNotFound)?;
        match caller.role.as_str() {
            "owner" => {}
            "admin" if target.role == "member" => {}
            _ => return Err(ServiceError::Forbidden),
        }
        target
    };
    if target.role == "owner" {
        return Err(ServiceError::OwnerCannotBeRemoved);
    }
    if target.membership_epoch != expected_epoch {
        return Err(ServiceError::MembershipEpochConflict);
    }
    let new_acl_version: i64 = sqlx::query_scalar(
        "UPDATE rooms SET acl_version = acl_version + 1 WHERE id = $1 RETURNING acl_version",
    )
    .bind(room_id)
    .fetch_one(&mut *tx)
    .await?;
    let updated = sqlx::query(
        "UPDATE room_members SET left_at = now(), member_acl_version = $4 \
         WHERE room_id = $1 AND user_id = $2 AND membership_epoch = $3 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(target_user)
    .bind(expected_epoch)
    .bind(new_acl_version)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(ServiceError::MembershipEpochConflict);
    }
    add_control_event(
        &mut tx,
        target_user,
        room_id,
        "room.removed",
        target.membership_epoch,
        new_acl_version,
    )
    .await?;
    add_member_changed_event(
        &mut tx,
        generator,
        room_id,
        MemberChange {
            user_id: target_user,
            operation: "removed",
            membership_epoch: target.membership_epoch,
            acl_version: new_acl_version,
            join_seq: target.join_seq,
            role: &target.role,
            muted_until: target.muted_until,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn mute_member(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
    muted_until: Option<DateTime<Utc>>,
    expected_epoch: i64,
) -> Result<RoomMemberView, ServiceError> {
    if expected_epoch <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind == "direct" {
        return Err(ServiceError::DirectMembersImmutable);
    }
    let target = active_member(&mut tx, room_id, target_user)
        .await?
        .ok_or(ServiceError::MemberNotFound)?;
    if target.role == "owner" {
        return Err(ServiceError::OwnerCannotBeMuted);
    }
    match caller.role.as_str() {
        "owner" => {}
        "admin" if target.role == "member" => {}
        _ => return Err(ServiceError::Forbidden),
    }
    if target.membership_epoch != expected_epoch {
        return Err(ServiceError::MembershipEpochConflict);
    }
    if target.muted_until == muted_until {
        let member = active_member_view(&mut tx, room_id, target_user)
            .await?
            .ok_or(ServiceError::MemberNotFound)?;
        tx.commit().await?;
        return Ok(member);
    }
    let new_acl_version: i64 = sqlx::query_scalar(
        "UPDATE rooms SET acl_version = acl_version + 1 WHERE id = $1 RETURNING acl_version",
    )
    .bind(room_id)
    .fetch_one(&mut *tx)
    .await?;
    let member = sqlx::query_as::<_, RoomMemberView>(
        "UPDATE room_members SET muted_until = $1, member_acl_version = $5 \
         WHERE room_id = $2 AND user_id = $3 AND membership_epoch = $4 AND left_at IS NULL \
         RETURNING user_id, role, membership_epoch, join_seq, muted_until, joined_at, left_at, join_source, inviter_user_id, operator_user_id, group_nickname, member_ex, member_acl_version",
    )
    .bind(muted_until)
    .bind(room_id)
    .bind(target_user)
    .bind(expected_epoch)
    .bind(new_acl_version)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(member)
}

async fn room_detail_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<RoomDetail, ServiceError> {
    let Some(row) = fetch_room_summary(tx, room_id, user_id).await? else {
        return Err(ServiceError::Internal);
    };
    let group = row.group_fields(false);
    let announcement = row.announcement.clone();
    let member_count = row.member_count;
    Ok(RoomDetail {
        summary: row.into_summary(),
        announcement,
        member_count,
        group,
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateRoomProfileInput {
    pub expected_profile_version: i64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub announcement: Option<String>,
    /// Absent = unchanged, explicit `null` = clear, decimal string = set.
    #[serde(default, deserialize_with = "deserialize_avatar_file_id")]
    pub avatar_file_id: Option<Option<SnowflakeId>>,
    #[serde(default)]
    pub introduction: Option<String>,
    #[serde(default)]
    pub ex: Option<String>,
    #[serde(default)]
    pub group_type: Option<i16>,
    #[serde(default)]
    pub need_verification: Option<i16>,
    #[serde(default)]
    pub look_member_info: Option<i16>,
    #[serde(default)]
    pub apply_member_friend: Option<i16>,
}

fn deserialize_avatar_file_id<'de, D>(
    deserializer: D,
) -> Result<Option<Option<SnowflakeId>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Some(Option::<SnowflakeId>::deserialize(deserializer)?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransferOwnerInput {
    pub target_user_id: SnowflakeId,
    pub expected_acl_version: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuteAllInput {
    pub mute_all: bool,
    pub expected_acl_version: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleChangeInput {
    pub role: String,
    pub expected_epoch: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct ProfilePrecheckRow {
    kind: String,
    status: String,
    avatar_file_id: Option<SnowflakeId>,
    profile_version: i64,
    role: Option<String>,
}

/// Pre-read used only to avoid a pointless Files reserve for no-op, stale or
/// unauthorized requests. The authoritative checks happen again under the room
/// lock; a reservation is never assumed inside the transaction.
async fn load_profile_precheck(
    pool: &PgPool,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<Option<ProfilePrecheckRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.type AS kind, r.status, r.avatar_file_id, r.profile_version, rm.role \
         FROM rooms r \
         LEFT JOIN room_members rm \
           ON rm.room_id = r.id AND rm.user_id = $2 AND rm.left_at IS NULL \
         WHERE r.id = $1",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// Minimal Files reference event payload. Only reference identity/version and
/// file ids are written; no file metadata, message content or URLs.
pub(crate) fn file_reference_payload(
    ref_type: &str,
    ref_id: SnowflakeId,
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
    file_ids: &[SnowflakeId],
) -> serde_json::Value {
    let mut payload = serde_json::json!({
        "ref_type": ref_type,
        "ref_id": ref_id,
        "ref_version": ref_version,
        "file_ids": file_ids,
    });
    if let Some(scope_id) = scope_id {
        payload["scope_id"] = serde_json::json!(scope_id);
    }
    payload
}

pub async fn update_room_profile(
    pool: &PgPool,
    generator: &IdGenerator,
    files: &FilesClient,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    input: UpdateRoomProfileInput,
) -> Result<RoomDetail, ServiceError> {
    if input.expected_profile_version <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    if input.name.is_none()
        && input.announcement.is_none()
        && input.avatar_file_id.is_none()
        && input.introduction.is_none()
        && input.ex.is_none()
        && input.group_type.is_none()
        && input.need_verification.is_none()
        && input.look_member_info.is_none()
        && input.apply_member_friend.is_none()
    {
        return Err(ServiceError::InvalidRequest);
    }
    if let Some(name) = &input.name {
        if !(1..=60).contains(&name.chars().count()) {
            return Err(ServiceError::InvalidRequest);
        }
    }
    if let Some(announcement) = &input.announcement {
        if announcement.chars().count() > 500 {
            return Err(ServiceError::InvalidRequest);
        }
    }
    if input
        .introduction
        .as_deref()
        .is_some_and(|value| value.chars().count() > 500)
        || input
            .ex
            .as_deref()
            .is_some_and(|value| value.chars().count() > 4096)
        || input.group_type.is_some_and(|value| value != 2)
        || input
            .need_verification
            .is_some_and(|value| !(0..=2).contains(&value))
        || input
            .look_member_info
            .is_some_and(|value| !(0..=1).contains(&value))
        || input
            .apply_member_friend
            .is_some_and(|value| !(0..=1).contains(&value))
    {
        return Err(ServiceError::InvalidRequest);
    }
    // Reserve the new avatar outside the database transaction. Clearing the
    // avatar (explicit null) never needs a new file or Files availability.
    let mut reserved_avatar: Option<(SnowflakeId, i64)> = None;
    if let Some(Some(new_avatar)) = input.avatar_file_id {
        let new_profile_version = input.expected_profile_version + 1;
        if let Some(precheck) = load_profile_precheck(pool, room_id, current_user).await? {
            let eligible = precheck.kind == "group"
                && precheck.status == "active"
                && matches!(precheck.role.as_deref(), Some("owner" | "admin"))
                && precheck.profile_version == input.expected_profile_version
                && precheck.avatar_file_id != Some(new_avatar);
            if eligible {
                files
                    .reserve_room_avatar(room_id, current_user, new_avatar, new_profile_version)
                    .await?;
                reserved_avatar = Some((new_avatar, new_profile_version));
            }
        }
    }
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    if !matches!(caller.role.as_str(), "owner" | "admin") {
        return Err(ServiceError::Forbidden);
    }
    if room.profile_version != input.expected_profile_version {
        return Err(ServiceError::ProfileVersionConflict);
    }
    let name_changed = input
        .name
        .as_deref()
        .is_some_and(|name| Some(name) != room.name.as_deref());
    let announcement_changed = input
        .announcement
        .as_deref()
        .is_some_and(|announcement| announcement != room.announcement);
    let avatar_changed = input
        .avatar_file_id
        .is_some_and(|requested| requested != room.avatar_file_id);
    let introduction_changed = input
        .introduction
        .as_deref()
        .is_some_and(|introduction| introduction != room.introduction);
    let ex_changed = input.ex.as_deref().is_some_and(|ex| ex != room.ex);
    let group_type_changed = input
        .group_type
        .is_some_and(|group_type| group_type != room.group_type);
    let need_verification_changed = input
        .need_verification
        .is_some_and(|need_verification| need_verification != room.need_verification);
    let look_member_info_changed = input
        .look_member_info
        .is_some_and(|look_member_info| look_member_info != room.look_member_info);
    let apply_member_friend_changed = input
        .apply_member_friend
        .is_some_and(|apply_member_friend| apply_member_friend != room.apply_member_friend);
    if name_changed
        || announcement_changed
        || avatar_changed
        || introduction_changed
        || ex_changed
        || group_type_changed
        || need_verification_changed
        || look_member_info_changed
        || apply_member_friend_changed
    {
        let new_profile_version = room.profile_version + 1;
        let new_avatar = match input.avatar_file_id {
            Some(requested) => requested,
            None => room.avatar_file_id,
        };
        let new_name = input
            .name
            .as_deref()
            .or(room.name.as_deref())
            .ok_or(ServiceError::Internal)?;
        let new_announcement = input
            .announcement
            .as_deref()
            .unwrap_or(room.announcement.as_str());
        let new_introduction = input
            .introduction
            .as_deref()
            .unwrap_or(room.introduction.as_str());
        let new_ex = input.ex.as_deref().unwrap_or(room.ex.as_str());
        let new_group_type = input.group_type.unwrap_or(room.group_type);
        let new_need_verification = input.need_verification.unwrap_or(room.need_verification);
        let new_look_member_info = input.look_member_info.unwrap_or(room.look_member_info);
        let new_apply_member_friend = input
            .apply_member_friend
            .unwrap_or(room.apply_member_friend);
        sqlx::query(
            "UPDATE rooms SET name = $1, announcement = $2, avatar_file_id = $3, \
             profile_version = $4, introduction = $5, ex = $6, group_type = $7, \
             need_verification = $8, look_member_info = $9, apply_member_friend = $10, \
             announcement_updated_at = CASE WHEN $11 THEN now() ELSE announcement_updated_at END, \
             announcement_updated_by = CASE WHEN $11 THEN $12 ELSE announcement_updated_by END \
             WHERE id = $13",
        )
        .bind(new_name)
        .bind(new_announcement)
        .bind(new_avatar)
        .bind(new_profile_version)
        .bind(new_introduction)
        .bind(new_ex)
        .bind(new_group_type)
        .bind(new_need_verification)
        .bind(new_look_member_info)
        .bind(new_apply_member_friend)
        .bind(announcement_changed)
        .bind(current_user)
        .bind(room_id)
        .execute(&mut *tx)
        .await?;
        if avatar_changed {
            if let Some(new_file) = new_avatar {
                // A concurrent role/version race may make the pre-read skip the
                // reserve; never commit a new avatar without its reservation.
                if reserved_avatar != Some((new_file, new_profile_version)) {
                    return Err(ServiceError::ProfileVersionConflict);
                }
                add_outbox_event(
                    &mut tx,
                    generator,
                    "file.reference.confirmed",
                    "room",
                    room_id,
                    new_profile_version,
                    file_reference_payload(
                        "room_avatar",
                        room_id,
                        Some(room_id),
                        new_profile_version,
                        &[new_file],
                    ),
                )
                .await?;
            }
            if let Some(old_file) = room.avatar_file_id {
                add_outbox_event(
                    &mut tx,
                    generator,
                    "file.reference.released",
                    "room",
                    room_id,
                    new_profile_version,
                    file_reference_payload(
                        "room_avatar",
                        room_id,
                        Some(room_id),
                        new_profile_version,
                        &[old_file],
                    ),
                )
                .await?;
            }
        }
    }
    let detail = room_detail_in_tx(&mut tx, room_id, current_user).await?;
    tx.commit().await?;
    Ok(detail)
}

pub async fn change_member_role(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
    role: &str,
    expected_epoch: i64,
) -> Result<RoomMemberView, ServiceError> {
    if expected_epoch <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    if !matches!(role, "admin" | "member") {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind == "direct" {
        return Err(ServiceError::DirectMembersImmutable);
    }
    if caller.role != "owner" {
        return Err(ServiceError::Forbidden);
    }
    let target = active_member(&mut tx, room_id, target_user)
        .await?
        .ok_or(ServiceError::MemberNotFound)?;
    if target.role == "owner" {
        return Err(ServiceError::Forbidden);
    }
    if target.membership_epoch != expected_epoch {
        return Err(ServiceError::MembershipEpochConflict);
    }
    if target.role == role {
        let member = active_member_view(&mut tx, room_id, target_user)
            .await?
            .ok_or(ServiceError::MemberNotFound)?;
        tx.commit().await?;
        return Ok(member);
    }
    let new_acl_version: i64 = sqlx::query_scalar(
        "UPDATE rooms SET acl_version = acl_version + 1 WHERE id = $1 RETURNING acl_version",
    )
    .bind(room_id)
    .fetch_one(&mut *tx)
    .await?;
    let member = sqlx::query_as::<_, RoomMemberView>(
        "UPDATE room_members SET role = $1, member_acl_version = $5 \
         WHERE room_id = $2 AND user_id = $3 AND membership_epoch = $4 AND left_at IS NULL \
         RETURNING user_id, role, membership_epoch, join_seq, muted_until, joined_at, left_at, join_source, inviter_user_id, operator_user_id, group_nickname, member_ex, member_acl_version",
    )
    .bind(role)
    .bind(room_id)
    .bind(target_user)
    .bind(expected_epoch)
    .bind(new_acl_version)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(member)
}

pub async fn transfer_owner(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
    expected_acl_version: i64,
) -> Result<RoomDetail, ServiceError> {
    if expected_acl_version <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    if target_user == current_user {
        return Err(ServiceError::InvalidMember);
    }
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    if caller.role != "owner" {
        return Err(ServiceError::Forbidden);
    }
    if room.acl_version != expected_acl_version {
        return Err(ServiceError::AclVersionConflict);
    }
    let target = active_member(&mut tx, room_id, target_user)
        .await?
        .ok_or(ServiceError::MemberNotFound)?;
    if target.role == "owner" {
        return Err(ServiceError::InvalidMember);
    }
    let new_acl_version: i64 = sqlx::query_scalar(
        "UPDATE rooms SET acl_version = acl_version + 1 WHERE id = $1 RETURNING acl_version",
    )
    .bind(room_id)
    .fetch_one(&mut *tx)
    .await?;
    // Demote the current owner first so the partial unique active-owner index is never violated.
    let demoted = sqlx::query(
        "UPDATE room_members SET role = 'member', member_acl_version = $4 \
         WHERE room_id = $1 AND user_id = $2 AND membership_epoch = $3 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(current_user)
    .bind(caller.membership_epoch)
    .bind(new_acl_version)
    .execute(&mut *tx)
    .await?;
    if demoted.rows_affected() != 1 {
        return Err(ServiceError::Internal);
    }
    let promoted = sqlx::query(
        "UPDATE room_members SET role = 'owner', muted_until = NULL, member_acl_version = $4 \
         WHERE room_id = $1 AND user_id = $2 AND membership_epoch = $3 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(target_user)
    .bind(target.membership_epoch)
    .bind(new_acl_version)
    .execute(&mut *tx)
    .await?;
    if promoted.rows_affected() != 1 {
        return Err(ServiceError::Internal);
    }
    let detail = room_detail_in_tx(&mut tx, room_id, current_user).await?;
    tx.commit().await?;
    Ok(detail)
}

pub async fn set_mute_all(
    pool: &PgPool,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    mute_all: bool,
    expected_acl_version: i64,
) -> Result<RoomDetail, ServiceError> {
    if expected_acl_version <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    if caller.role != "owner" {
        return Err(ServiceError::Forbidden);
    }
    if room.acl_version != expected_acl_version {
        return Err(ServiceError::AclVersionConflict);
    }
    if room.mute_all != mute_all {
        let new_acl_version: i64 = sqlx::query_scalar(
            "UPDATE rooms SET mute_all = $1, acl_version = acl_version + 1 \
             WHERE id = $2 RETURNING acl_version",
        )
        .bind(mute_all)
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE room_members SET member_acl_version = $2 \
             WHERE room_id = $1 AND left_at IS NULL",
        )
        .bind(room_id)
        .bind(new_acl_version)
        .execute(&mut *tx)
        .await?;
    }
    let detail = room_detail_in_tx(&mut tx, room_id, current_user).await?;
    tx.commit().await?;
    Ok(detail)
}

#[derive(Debug, sqlx::FromRow)]
struct DisbandMemberRow {
    user_id: SnowflakeId,
    membership_epoch: i64,
}

pub async fn disband_room(
    pool: &PgPool,
    generator: &IdGenerator,
    current_user: SnowflakeId,
    room_id: SnowflakeId,
    expected_acl_version: i64,
) -> Result<(), ServiceError> {
    if expected_acl_version <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let caller = ensure_active_member(&mut tx, room_id, current_user).await?;
    if room.kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    if caller.role != "owner" {
        return Err(ServiceError::Forbidden);
    }
    if room.acl_version != expected_acl_version {
        return Err(ServiceError::AclVersionConflict);
    }
    let members = sqlx::query_as::<_, DisbandMemberRow>(
        "SELECT user_id, membership_epoch FROM room_members \
         WHERE room_id = $1 AND left_at IS NULL ORDER BY user_id ASC FOR UPDATE",
    )
    .bind(room_id)
    .fetch_all(&mut *tx)
    .await?;
    let new_acl_version: i64 = sqlx::query_scalar(
        "UPDATE rooms SET status = 'disbanded', acl_version = acl_version + 1 \
         WHERE id = $1 RETURNING acl_version",
    )
    .bind(room_id)
    .fetch_one(&mut *tx)
    .await?;
    for member in &members {
        sqlx::query(
            "UPDATE room_members SET left_at = now(), member_acl_version = $4 \
             WHERE room_id = $1 AND user_id = $2 AND membership_epoch = $3 AND left_at IS NULL",
        )
        .bind(room_id)
        .bind(member.user_id)
        .bind(member.membership_epoch)
        .bind(new_acl_version)
        .execute(&mut *tx)
        .await?;
    }
    // Ordered by user_id so concurrent multi-room disbands share the same counter lock order.
    for member in &members {
        add_control_event(
            &mut tx,
            member.user_id,
            room_id,
            "room.removed",
            member.membership_epoch,
            new_acl_version,
        )
        .await?;
    }
    add_outbox_event(
        &mut tx,
        generator,
        "room.member.changed",
        "room",
        room_id,
        new_acl_version,
        serde_json::json!({
            "room_id": room_id,
            "operation": "disbanded",
            "acl_version": new_acl_version,
            "status": "disbanded",
        }),
    )
    .await?;
    // One room-scope release covers every message and room_avatar reference of
    // this room in Files; it does not release user sticker favorites and never
    // enumerates messages one by one.
    add_outbox_event(
        &mut tx,
        generator,
        "file.scope.released",
        "room",
        room_id,
        new_acl_version,
        serde_json::json!({
            "scope_type": "room",
            "scope_id": room_id,
        }),
    )
    .await?;
    sqlx::query(
        "UPDATE group_join_requests SET status = 'cancelled', resolved_at = now() \
         WHERE room_id = $1 AND status = 'pending'",
    )
    .bind(room_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

struct MemberChange<'a> {
    user_id: SnowflakeId,
    operation: &'a str,
    membership_epoch: i64,
    acl_version: i64,
    join_seq: i64,
    role: &'a str,
    muted_until: Option<DateTime<Utc>>,
}

async fn add_member_changed_event(
    tx: &mut Transaction<'_, Postgres>,
    generator: &IdGenerator,
    room_id: SnowflakeId,
    change: MemberChange<'_>,
) -> Result<(), ServiceError> {
    add_outbox_event(
        tx,
        generator,
        "room.member.changed",
        "room",
        room_id,
        change.acl_version,
        serde_json::json!({
            "room_id": room_id,
            "user_id": change.user_id,
            "operation": change.operation,
            "membership_epoch": change.membership_epoch,
            "acl_version": change.acl_version,
            "join_seq": change.join_seq,
            "role": change.role,
            "muted_until": change.muted_until,
        }),
    )
    .await
}

async fn active_member_view(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<Option<RoomMemberView>, sqlx::Error> {
    sqlx::query_as::<_, RoomMemberView>(
        "SELECT user_id, role, membership_epoch, join_seq, muted_until, joined_at, left_at, join_source, inviter_user_id, operator_user_id, group_nickname, member_ex, member_acl_version \
         FROM room_members WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_optional(&mut **tx)
    .await
}

async fn active_member_count(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM room_members WHERE room_id = $1 AND left_at IS NULL")
        .bind(room_id)
        .fetch_one(&mut **tx)
        .await
}

async fn insert_group_member_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    generator: &IdGenerator,
    room_id: SnowflakeId,
    target_user: SnowflakeId,
    join_seq: i64,
    join_source: &str,
    inviter_user_id: Option<SnowflakeId>,
    operator_user_id: SnowflakeId,
) -> Result<RoomMemberView, ServiceError> {
    let epoch: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(membership_epoch), 0) + 1 \
         FROM room_members WHERE room_id = $1 AND user_id = $2",
    )
    .bind(room_id)
    .bind(target_user)
    .fetch_one(&mut **tx)
    .await?;
    let new_acl_version: i64 = sqlx::query_scalar(
        "UPDATE rooms SET acl_version = acl_version + 1 WHERE id = $1 RETURNING acl_version",
    )
    .bind(room_id)
    .fetch_one(&mut **tx)
    .await?;
    let member = sqlx::query_as::<_, RoomMemberView>(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, \
          join_source, inviter_user_id, operator_user_id, member_acl_version) \
         VALUES ($1, $2, $3, 'member', $4, $4, $5, $6, $7, $8) \
         RETURNING user_id, role, membership_epoch, join_seq, muted_until, joined_at, left_at, join_source, inviter_user_id, operator_user_id, group_nickname, member_ex, member_acl_version",
    )
    .bind(room_id)
    .bind(target_user)
    .bind(epoch)
    .bind(join_seq)
    .bind(join_source)
    .bind(inviter_user_id)
    .bind(operator_user_id)
    .bind(new_acl_version)
    .fetch_one(&mut **tx)
    .await?;
    add_control_event(
        &mut *tx,
        target_user,
        room_id,
        "room.added",
        epoch,
        new_acl_version,
    )
    .await?;
    add_member_changed_event(
        &mut *tx,
        generator,
        room_id,
        MemberChange {
            user_id: target_user,
            operation: "added",
            membership_epoch: epoch,
            acl_version: new_acl_version,
            join_seq: member.join_seq,
            role: &member.role,
            muted_until: member.muted_until,
        },
    )
    .await?;
    Ok(member)
}

async fn cancel_pending_group_requests_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE group_join_requests SET status = 'cancelled', resolved_at = now() \
         WHERE room_id = $1 AND user_id = $2 AND status = 'pending'",
    )
    .bind(room_id)
    .bind(user_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn ensure_active_group_read(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
) -> Result<(), ServiceError> {
    let meta: Option<(String, String)> =
        sqlx::query_as("SELECT type, status FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_optional(&mut **tx)
            .await?;
    match meta {
        None => Err(ServiceError::RoomNotFound),
        Some((kind, _)) if kind != "group" => Err(ServiceError::NotGroupRoom),
        Some((_, status)) if status != "active" => Err(ServiceError::RoomNotFound),
        Some(_) => Ok(()),
    }
}

async fn lock_active_group_for_admin(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    current_user: SnowflakeId,
) -> Result<RoomLockRow, ServiceError> {
    let room = lock_room(tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    if room.kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    if room.status != "active" {
        return Err(ServiceError::RoomNotFound);
    }
    let caller = ensure_active_member(tx, room_id, current_user).await?;
    if caller.role != "owner" && caller.role != "admin" {
        return Err(ServiceError::Forbidden);
    }
    Ok(room)
}

fn validate_member_role_filter(role: Option<&str>) -> Result<(), ServiceError> {
    match role {
        None | Some("owner" | "admin" | "member") => Ok(()),
        Some(_) => Err(ServiceError::InvalidRequest),
    }
}

async fn ensure_member_read_access(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    current_user: SnowflakeId,
    self_target: Option<SnowflakeId>,
) -> Result<(), ServiceError> {
    let caller = ensure_active_member(tx, room_id, current_user).await?;
    let (kind, look_member_info): (String, i16) =
        sqlx::query_as("SELECT type, look_member_info FROM rooms WHERE id = $1")
            .bind(room_id)
            .fetch_one(&mut **tx)
            .await?;
    if kind == "group"
        && look_member_info == 1
        && caller.role != "owner"
        && caller.role != "admin"
        && self_target != Some(current_user)
    {
        return Err(ServiceError::GroupMemberVisibilityForbidden);
    }
    Ok(())
}

async fn ensure_member_profile_access(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    current_user: SnowflakeId,
    target_user: SnowflakeId,
) -> Result<(), ServiceError> {
    let caller = ensure_active_member(tx, room_id, current_user).await?;
    let kind: String = sqlx::query_scalar("SELECT type FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&mut **tx)
        .await?;
    if kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    if target_user != current_user && caller.role != "owner" && caller.role != "admin" {
        return Err(ServiceError::Forbidden);
    }
    Ok(())
}

async fn ensure_active_group_member(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    current_user: SnowflakeId,
) -> Result<(), ServiceError> {
    ensure_active_member(tx, room_id, current_user).await?;
    let kind: String = sqlx::query_scalar("SELECT type FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&mut **tx)
        .await?;
    if kind != "group" {
        return Err(ServiceError::NotGroupRoom);
    }
    Ok(())
}

async fn fetch_member_changes_page(
    tx: &mut Transaction<'_, Postgres>,
    room_id: SnowflakeId,
    snapshot_acl_version: i64,
    after: Option<(i64, SnowflakeId, i64)>,
    limit: i64,
) -> Result<MemberChangeListResponse, ServiceError> {
    let (after_acl, after_user, after_epoch) = match after {
        Some((acl, user, epoch)) => (Some(acl), Some(user), Some(epoch)),
        None => (None, None, None),
    };
    let mut rows = sqlx::query_as::<_, GroupMemberChangeView>(&format!(
        "SELECT {GROUP_MEMBER_CHANGE_COLUMNS} FROM room_members \
         WHERE room_id = $1 AND member_acl_version > $2 \
         AND ($3::bigint IS NULL \
              OR (member_acl_version, user_id, membership_epoch) > ($3::bigint, $4::bigint, $5::bigint)) \
         ORDER BY member_acl_version ASC, user_id ASC, membership_epoch ASC \
         LIMIT $6"
    ))
    .bind(room_id)
    .bind(snapshot_acl_version)
    .bind(after_acl)
    .bind(after_user)
    .bind(after_epoch)
    .bind(limit + 1)
    .fetch_all(&mut **tx)
    .await?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last().map(|row| {
            encode_member_changes_page_cursor(
                room_id,
                snapshot_acl_version,
                row.member_acl_version,
                row.user_id,
                row.membership_epoch,
            )
        })
    } else {
        None
    };
    Ok(MemberChangeListResponse {
        items: rows,
        has_more,
        next_cursor,
    })
}

fn message_view_from_cached(cached: CachedMessage) -> MessageView {
    MessageView {
        id: cached.id,
        room_id: cached.room_id,
        room_seq: cached.room_seq,
        sender_id: cached.sender_id,
        client_msg_id: cached.client_msg_id,
        content_type: cached.content_type,
        content: cached.content,
        version: cached.version,
        recalled_at: cached.recalled_at,
        recalled_by: cached.recalled_by,
        created_at: cached.created_at,
        updated_at: cached.updated_at,
    }
}

#[derive(Default)]
struct JsonLength(usize);

impl Write for JsonLength {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn message_page_bytes(message: &MessageView) -> Result<usize, ServiceError> {
    let mut size = JsonLength::default();
    serde_json::to_writer(&mut size, message).map_err(|_| ServiceError::Internal)?;
    let with_separator = size.0 + 1;
    if with_separator > MESSAGE_PAGE_ITEM_BYTES {
        return Err(ServiceError::Internal);
    }
    Ok(with_separator)
}

fn limit_history_page(messages: &mut Vec<MessageView>, limit: usize) -> Result<bool, ServiceError> {
    let mut remaining = MESSAGE_PAGE_ITEM_BYTES;
    let mut kept = 0;
    for message in messages.iter().take(limit) {
        let bytes = message_page_bytes(message)?;
        if bytes > remaining {
            break;
        }
        remaining -= bytes;
        kept += 1;
    }
    let has_more = kept < messages.len();
    messages.truncate(kept);
    Ok(has_more)
}

pub async fn list_messages(
    pool: &PgPool,
    codec: &SyncTokenCodec,
    identity: &SyncIdentity,
    message_store: &MessageStore,
    room_id: SnowflakeId,
    before_seq: Option<i64>,
    after_seq: Option<i64>,
    limit: Option<i64>,
) -> Result<MessageListResponse, ServiceError> {
    if before_seq.is_some() && after_seq.is_some() {
        return Err(ServiceError::InvalidRequest);
    }
    if before_seq.is_some_and(|value| value <= 0) || after_seq.is_some_and(|value| value < 0) {
        return Err(ServiceError::InvalidRequest);
    }
    let limit = parse_limit(limit)?;
    let window = HistoryWindow {
        before_seq,
        after_seq,
        limit,
    };
    let first =
        read_history_page(pool, codec, identity, message_store, room_id, &window, None).await?;
    let HistoryRead::RefreshSnapshot(upper) = first else {
        return first.into_page();
    };
    // The worker deletes cached bodies only after its PG commit. A snapshot
    // created before that commit can miss both copies. Recheck the same range
    // and current membership in a fresh snapshot, once, without moving its upper bound.
    read_history_page(
        pool,
        codec,
        identity,
        message_store,
        room_id,
        &window,
        Some(upper),
    )
    .await?
    .into_page()
}

struct HistoryWindow {
    before_seq: Option<i64>,
    after_seq: Option<i64>,
    limit: i64,
}

enum HistoryRead {
    Page(MessageListResponse),
    RefreshSnapshot(i64),
}

impl HistoryRead {
    fn into_page(self) -> Result<MessageListResponse, ServiceError> {
        match self {
            Self::Page(page) => Ok(page),
            Self::RefreshSnapshot(_) => Err(ServiceError::MessageStateUnavailable),
        }
    }
}

async fn read_history_page(
    pool: &PgPool,
    codec: &SyncTokenCodec,
    identity: &SyncIdentity,
    message_store: &MessageStore,
    room_id: SnowflakeId,
    window: &HistoryWindow,
    observed_upper: Option<i64>,
) -> Result<HistoryRead, ServiceError> {
    let HistoryWindow {
        before_seq,
        after_seq,
        limit,
    } = *window;
    let limit_plus = limit + 1;
    let mut tx = begin_room_read(pool).await?;
    let member = ensure_active_member(&mut tx, room_id, identity.user_id).await?;
    let (persisted_last_seq, last_change_seq, min_seq): (i64, i64, i64) = sqlx::query_as(
        "SELECT r.last_seq, r.last_change_seq, m.min_seq FROM rooms r JOIN room_members m \
         ON m.room_id = r.id AND m.user_id = $2 AND m.left_at IS NULL WHERE r.id = $1",
    )
    .bind(room_id)
    .bind(identity.user_id)
    .fetch_one(&mut *tx)
    .await?;
    let visible_after = member.join_seq.max(min_seq);
    let change_token = codec
        .sign_room(
            identity,
            &RoomTokenData {
                room_id,
                membership_epoch: member.membership_epoch,
                upper: last_change_seq,
                scan_seq: last_change_seq,
            },
        )
        .map_err(|_| ServiceError::Internal)?;
    let upper = match observed_upper {
        Some(previous) => previous,
        None => {
            let current = message_store.current_sequence(room_id).await?;
            if current < persisted_last_seq {
                return Err(ServiceError::MessageStateUnavailable);
            }
            current
        }
    };

    let (items, has_more, next_before_seq, next_after_seq) = if let Some(after_seq) = after_seq {
        let lower_exclusive = visible_after.max(after_seq);
        if lower_exclusive >= upper {
            tx.commit().await?;
            return Ok(HistoryRead::Page(MessageListResponse {
                items: Vec::new(),
                has_more: false,
                next_before_seq: None,
                next_after_seq: None,
                change_token,
            }));
        }
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages \
             WHERE room_id = $1 AND room_seq > $2 AND room_seq <= $3 \
             AND NOT EXISTS ( \
                 SELECT 1 FROM message_user_deletions d \
                 WHERE d.user_id = $4 AND d.message_id = messages.id \
             ) \
             ORDER BY room_seq ASC LIMIT $5"
        );
        let mut rows = sqlx::query_as::<_, MessageView>(&sql)
            .bind(room_id)
            .bind(lower_exclusive)
            .bind(persisted_last_seq.min(upper))
            .bind(identity.user_id)
            .bind(limit_plus)
            .fetch_all(&mut *tx)
            .await?;
        if rows.len() < limit_plus as usize {
            let pending_low =
                (lower_exclusive.saturating_add(1)).max(persisted_last_seq.saturating_add(1));
            if upper >= pending_low {
                let need = limit_plus as usize - rows.len();
                let available = (upper - pending_low + 1) as usize;
                let take = need.min(available);
                if take > 0 {
                    let fetch_high = pending_low + take as i64 - 1;
                    let cached = match message_store
                        .cached_messages_in_range(room_id, pending_low, fetch_high)
                        .await
                    {
                        Ok(cached) => cached,
                        Err(MessageStoreError::MissingCachedMessage) => {
                            return Ok(HistoryRead::RefreshSnapshot(upper))
                        }
                        Err(error) => return Err(error.into()),
                    };
                    rows.extend(cached.into_iter().map(message_view_from_cached));
                }
            }
        }
        let has_more = limit_history_page(&mut rows, limit as usize)?;
        let next_after_seq = if has_more {
            rows.last().map(|message| message.room_seq)
        } else {
            None
        };
        (rows, has_more, None, next_after_seq)
    } else {
        let upper_inclusive = match before_seq {
            Some(before_seq) => (before_seq - 1).min(upper),
            None => upper,
        };
        if upper_inclusive <= visible_after {
            tx.commit().await?;
            return Ok(HistoryRead::Page(MessageListResponse {
                items: Vec::new(),
                has_more: false,
                next_before_seq: None,
                next_after_seq: None,
                change_token,
            }));
        }
        let pending_low = visible_after.max(persisted_last_seq).saturating_add(1);
        let mut rows: Vec<MessageView> = Vec::new();
        if upper_inclusive >= pending_low {
            let available = upper_inclusive - pending_low + 1;
            let take = available.min(limit_plus);
            let fetch_low = upper_inclusive - take + 1;
            let cached = match message_store
                .cached_messages_in_range(room_id, fetch_low, upper_inclusive)
                .await
            {
                Ok(cached) => cached,
                Err(MessageStoreError::MissingCachedMessage) => {
                    return Ok(HistoryRead::RefreshSnapshot(upper))
                }
                Err(error) => return Err(error.into()),
            };
            rows.extend(cached.into_iter().rev().map(message_view_from_cached));
        }
        if rows.len() < limit_plus as usize {
            let pg_high = persisted_last_seq.min(upper_inclusive);
            if pg_high > visible_after {
                let need = limit_plus - rows.len() as i64;
                let sql = format!(
                    "SELECT {MESSAGE_COLUMNS} FROM messages \
                     WHERE room_id = $1 AND room_seq > $2 AND room_seq <= $3 \
                     AND NOT EXISTS ( \
                         SELECT 1 FROM message_user_deletions d \
                         WHERE d.user_id = $4 AND d.message_id = messages.id \
                     ) \
                     ORDER BY room_seq DESC LIMIT $5"
                );
                let pg_rows = sqlx::query_as::<_, MessageView>(&sql)
                    .bind(room_id)
                    .bind(visible_after)
                    .bind(pg_high)
                    .bind(identity.user_id)
                    .bind(need)
                    .fetch_all(&mut *tx)
                    .await?;
                rows.extend(pg_rows);
            }
        }
        let has_more = limit_history_page(&mut rows, limit as usize)?;
        rows.reverse();
        let next_before_seq = if has_more {
            rows.first().map(|message| message.room_seq)
        } else {
            None
        };
        (rows, has_more, next_before_seq, None)
    };
    tx.commit().await?;
    Ok(HistoryRead::Page(MessageListResponse {
        items,
        has_more,
        next_before_seq,
        next_after_seq,
        change_token,
    }))
}

pub async fn messages_by_seqs(
    pool: &PgPool,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
    seqs: Vec<i64>,
) -> Result<MessageBySeqResponse, ServiceError> {
    if seqs.is_empty() || seqs.len() > 200 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut seen = HashSet::with_capacity(seqs.len());
    if seqs.iter().any(|seq| *seq <= 0 || !seen.insert(*seq)) {
        return Err(ServiceError::InvalidRequest);
    }
    let mut tx = begin_room_read(pool).await?;
    let member = ensure_active_member(&mut tx, room_id, user_id).await?;
    let min_seq: i64 = sqlx::query_scalar(
        "SELECT min_seq FROM room_members \
         WHERE room_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(room_id)
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await?;
    let effective_min = member.join_seq.max(min_seq);
    let visible_seqs: Vec<i64> = seqs
        .iter()
        .copied()
        .filter(|seq| *seq > effective_min)
        .collect();
    let messages = if visible_seqs.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages \
             WHERE room_id = $1 AND room_seq = ANY($2) \
             AND NOT EXISTS ( \
                 SELECT 1 FROM message_user_deletions d \
                 WHERE d.user_id = $3 AND d.message_id = messages.id \
             ) \
             ORDER BY room_seq ASC"
        );
        sqlx::query_as::<_, MessageView>(&sql)
            .bind(room_id)
            .bind(&visible_seqs)
            .bind(user_id)
            .fetch_all(&mut *tx)
            .await?
    };
    tx.commit().await?;
    let returned: HashSet<i64> = messages.iter().map(|message| message.room_seq).collect();
    let mut omitted_seqs: Vec<i64> = seqs
        .into_iter()
        .filter(|seq| !returned.contains(seq))
        .collect();
    omitted_seqs.sort_unstable();
    Ok(MessageBySeqResponse {
        messages,
        omitted_seqs,
    })
}

pub async fn list_after_change(
    pool: &PgPool,
    codec: &SyncTokenCodec,
    identity: &SyncIdentity,
    room_id: SnowflakeId,
    after_change: &str,
    limit: Option<i64>,
) -> Result<AfterChangeResponse, ServiceError> {
    let limit = parse_limit(limit)?;
    let mut tx = begin_room_read(pool).await?;
    let member = ensure_active_member(&mut tx, room_id, identity.user_id).await?;
    let current_upper: i64 = sqlx::query_scalar("SELECT last_change_seq FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;

    let (upper, scan_seq) = if after_change.is_empty() {
        (current_upper, current_upper)
    } else {
        let data = codec
            .verify_room(after_change, identity)
            .map_err(room_token_error)?;
        if data.room_id != room_id {
            return Err(ServiceError::InvalidCursor);
        }
        if data.membership_epoch != member.membership_epoch || data.upper > current_upper {
            return Err(ServiceError::ResetRequiredRoom);
        }
        if data.scan_seq < data.upper {
            (data.upper, data.scan_seq)
        } else {
            (current_upper, data.upper)
        }
    };

    let (mut next_scan, mut has_more, change_rows) = if scan_seq < upper {
        let (min, max): (Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT MIN(change_seq), MAX(change_seq) FROM room_events WHERE room_id = $1",
        )
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
        if !matches!(
            (min, max),
            (Some(min), Some(max)) if min <= scan_seq + 1 && max >= upper
        ) {
            return Err(ServiceError::ResetRequiredRoom);
        }
        let mut rows = sqlx::query_as::<_, RoomChangeRow>(
            "SELECT change_seq, message_id FROM room_events \
             WHERE room_id = $1 AND change_seq > $2 AND change_seq <= $3 \
             ORDER BY change_seq ASC LIMIT $4",
        )
        .bind(room_id)
        .bind(scan_seq)
        .bind(upper)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let next_scan = if has_more {
            rows.last().map(|row| row.change_seq).unwrap_or(scan_seq)
        } else {
            upper
        };
        (next_scan, has_more, rows)
    } else {
        (upper, false, Vec::new())
    };

    let ids: Vec<SnowflakeId> = change_rows
        .iter()
        .map(|row| row.message_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut items = if ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages \
             WHERE room_id = $1 AND id = ANY($2::bigint[]) AND room_seq > $3 \
             AND NOT EXISTS ( \
                 SELECT 1 FROM message_user_deletions d \
                 WHERE d.user_id = $4 AND d.message_id = messages.id \
             ) \
             ORDER BY room_seq ASC, id ASC"
        );
        sqlx::query_as::<_, MessageView>(&sql)
            .bind(room_id)
            .bind(&ids)
            .bind(member.join_seq)
            .bind(identity.user_id)
            .fetch_all(&mut *tx)
            .await?
    };
    let mut sizes = items
        .iter()
        .map(|message| Ok((message.id, message_page_bytes(message)?)))
        .collect::<Result<HashMap<_, _>, ServiceError>>()?;
    let mut remaining = MESSAGE_PAGE_ITEM_BYTES;
    let mut last_included = scan_seq;
    for row in &change_rows {
        if let Some(bytes) = sizes.get(&row.message_id).copied() {
            if bytes > remaining {
                // No unseen change can be skipped, even if its message ID also
                // occurs later in this page.
                items.retain(|message| !sizes.contains_key(&message.id));
                next_scan = last_included;
                has_more = true;
                break;
            }
            remaining -= bytes;
            sizes.remove(&row.message_id);
        }
        last_included = row.change_seq;
    }
    let next = codec
        .sign_room(
            identity,
            &RoomTokenData {
                room_id,
                membership_epoch: member.membership_epoch,
                upper,
                scan_seq: next_scan,
            },
        )
        .map_err(|_| ServiceError::Internal)?;
    tx.commit().await?;
    Ok(AfterChangeResponse {
        items,
        has_more,
        next,
    })
}

fn validate_delete_message_ids(ids: &[SnowflakeId]) -> Result<(), ServiceError> {
    if ids.is_empty() || ids.len() > 200 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut seen = HashSet::with_capacity(ids.len());
    if ids.iter().any(|id| !seen.insert(*id)) {
        return Err(ServiceError::InvalidRequest);
    }
    Ok(())
}

fn validate_delete_seqs(seqs: &[i64]) -> Result<(), ServiceError> {
    if seqs.is_empty() || seqs.len() > 200 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut seen = HashSet::with_capacity(seqs.len());
    if seqs.iter().any(|seq| *seq <= 0 || !seen.insert(*seq)) {
        return Err(ServiceError::InvalidRequest);
    }
    Ok(())
}

async fn enqueue_search_delete(
    tx: &mut Transaction<'_, Postgres>,
    message_id: SnowflakeId,
    message_version: i32,
) -> Result<(), ServiceError> {
    sqlx::query(
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES ($1, $2, 'delete') ON CONFLICT (message_id, message_version, operation) DO NOTHING",
    )
    .bind(message_id)
    .bind(message_version)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn delete_messages_for_user(
    pool: &PgPool,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
    message_ids: Vec<SnowflakeId>,
) -> Result<DeleteMessagesResponse, ServiceError> {
    validate_delete_message_ids(&message_ids)?;
    let mut tx = pool.begin().await?;
    let room = lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let member = ensure_active_member(&mut tx, room_id, user_id).await?;
    let ids: Vec<i64> = message_ids.iter().map(|id| id.get()).collect();
    let found: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT id FROM messages WHERE room_id = $1 AND id = ANY($2::bigint[]) \
         ORDER BY id FOR SHARE",
    )
    .bind(room_id)
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    if found.len() != message_ids.len() {
        return Err(ServiceError::MessageNotFound);
    }
    let mut changed = false;
    for message_id in &message_ids {
        let inserted = sqlx::query(
            "INSERT INTO message_user_deletions (user_id, room_id, message_id) \
             VALUES ($1, $2, $3) ON CONFLICT (user_id, message_id) DO NOTHING",
        )
        .bind(user_id)
        .bind(room_id)
        .bind(message_id)
        .execute(&mut *tx)
        .await?;
        changed |= inserted.rows_affected() == 1;
    }
    if changed {
        add_control_event(
            &mut tx,
            user_id,
            room_id,
            "conversation.changed",
            member.membership_epoch,
            room.acl_version,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(DeleteMessagesResponse {
        room_id,
        deleted_count: message_ids.len() as i64,
        changed,
    })
}

enum PhysicalDeleteSelection<'a> {
    MessageIds(&'a [SnowflakeId]),
    Seqs(&'a [i64]),
}

pub async fn physical_delete_messages(
    pool: &PgPool,
    generator: &IdGenerator,
    administrator_id: SnowflakeId,
    room_id: SnowflakeId,
    message_ids: Vec<SnowflakeId>,
) -> Result<DeleteMessagesResponse, ServiceError> {
    validate_delete_message_ids(&message_ids)?;
    physical_delete_selected(
        pool,
        generator,
        administrator_id,
        room_id,
        PhysicalDeleteSelection::MessageIds(&message_ids),
    )
    .await
}

pub async fn physical_delete_messages_by_seq(
    pool: &PgPool,
    generator: &IdGenerator,
    administrator_id: SnowflakeId,
    room_id: SnowflakeId,
    seqs: Vec<i64>,
) -> Result<DeleteMessagesResponse, ServiceError> {
    validate_delete_seqs(&seqs)?;
    physical_delete_selected(
        pool,
        generator,
        administrator_id,
        room_id,
        PhysicalDeleteSelection::Seqs(&seqs),
    )
    .await
}

async fn physical_delete_selected(
    pool: &PgPool,
    generator: &IdGenerator,
    administrator_id: SnowflakeId,
    room_id: SnowflakeId,
    selection: PhysicalDeleteSelection<'_>,
) -> Result<DeleteMessagesResponse, ServiceError> {
    let expected_count = match selection {
        PhysicalDeleteSelection::MessageIds(ids) => ids.len(),
        PhysicalDeleteSelection::Seqs(seqs) => seqs.len(),
    };
    let mut tx = pool.begin().await?;
    lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let targets: Vec<DeleteTargetRow> = match selection {
        PhysicalDeleteSelection::MessageIds(ids) => {
            let raw_ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            sqlx::query_as(
                "SELECT id, content_type, content, recalled_at FROM messages \
                 WHERE room_id = $1 AND id = ANY($2::bigint[]) ORDER BY id FOR UPDATE",
            )
            .bind(room_id)
            .bind(&raw_ids)
            .fetch_all(&mut *tx)
            .await?
        }
        PhysicalDeleteSelection::Seqs(seqs) => {
            sqlx::query_as(
                "SELECT id, content_type, content, recalled_at FROM messages \
                 WHERE room_id = $1 AND room_seq = ANY($2::bigint[]) ORDER BY room_seq FOR UPDATE",
            )
            .bind(room_id)
            .bind(seqs)
            .fetch_all(&mut *tx)
            .await?
        }
    };
    if targets.len() != expected_count {
        return Err(ServiceError::MessageNotFound);
    }
    let mut changed = false;
    for target in targets {
        if target.recalled_at.is_some() {
            continue;
        }
        let file_id = stored_file_id(&target.content_type, &target.content);
        let version: i32 = sqlx::query_scalar(
            "UPDATE messages SET content = '', version = version + 1, \
             recalled_at = now(), recalled_by = $1, updated_at = now() \
             WHERE id = $2 AND room_id = $3 RETURNING version",
        )
        .bind(administrator_id)
        .bind(target.id)
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
        let change_cursor: i64 = sqlx::query_scalar(
            "UPDATE rooms SET last_change_seq = last_change_seq + 1 \
             WHERE id = $1 RETURNING last_change_seq",
        )
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO room_events \
             (room_id, change_seq, event_type, message_id, message_version) \
             VALUES ($1, $2, 'message.updated', $3, $4)",
        )
        .bind(room_id)
        .bind(change_cursor)
        .bind(target.id)
        .bind(version)
        .execute(&mut *tx)
        .await?;
        enqueue_search_delete(&mut tx, target.id, version).await?;
        if let Some(file_id) = file_id {
            add_outbox_event(
                &mut tx,
                generator,
                "file.reference.released",
                "message",
                target.id,
                i64::from(version),
                file_reference_payload(
                    "message",
                    target.id,
                    Some(room_id),
                    i64::from(version),
                    &[file_id],
                ),
            )
            .await?;
        }
        changed = true;
    }
    tx.commit().await?;
    Ok(DeleteMessagesResponse {
        room_id,
        deleted_count: expected_count as i64,
        changed,
    })
}

pub async fn recall_message(
    pool: &PgPool,
    generator: &IdGenerator,
    message_store: &MessageStore,
    publisher: &MessagePublisher,
    user_id: SnowflakeId,
    room_id: SnowflakeId,
    message_id: SnowflakeId,
) -> Result<MessageView, ServiceError> {
    let mut tx = pool.begin().await?;
    lock_room(&mut tx, room_id)
        .await?
        .ok_or(ServiceError::RoomNotFound)?;
    let member = ensure_active_member(&mut tx, room_id, user_id).await?;
    let sql = format!(
        "SELECT {MESSAGE_COLUMNS} FROM messages \
         WHERE id = $1 AND room_id = $2 FOR UPDATE"
    );
    let message = sqlx::query_as::<_, MessageView>(&sql)
        .bind(message_id)
        .bind(room_id)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(message) = message else {
        let cached = message_store.cached_message_by_id(message_id).await?;
        if let Some(cached) = cached {
            if cached.room_id != room_id {
                return Err(ServiceError::MessageNotFound);
            }
            if cached.sender_id != user_id {
                return Err(ServiceError::MessageRecallForbidden);
            }
            return Err(ServiceError::MessagePendingPersistence);
        }
        if let Some(marker) = message_store.accepted_marker(message_id).await? {
            if marker.room_id != room_id {
                return Err(ServiceError::MessageNotFound);
            }
            if marker.sender_id != user_id {
                return Err(ServiceError::MessageRecallForbidden);
            }
            return Err(ServiceError::MessagePendingPersistence);
        }
        if message_store.has_preparation(message_id).await? {
            return Err(ServiceError::MessagePendingPersistence);
        }
        return Err(ServiceError::MessageNotFound);
    };
    if message.room_seq <= member.join_seq {
        return Err(ServiceError::MessageNotVisible);
    }
    if message.sender_id != user_id {
        return Err(ServiceError::MessageRecallForbidden);
    }
    if message.recalled_at.is_some() {
        tx.commit().await?;
        return Ok(message);
    }
    let released_file = stored_file_id(&message.content_type, &message.content);

    let recall_sql = format!(
        "UPDATE messages SET content = '', version = version + 1, \
         recalled_at = now(), recalled_by = $1, updated_at = now() \
         WHERE id = $2 AND room_id = $3 \
         RETURNING {MESSAGE_COLUMNS}"
    );
    let updated = sqlx::query_as::<_, MessageView>(&recall_sql)
        .bind(user_id)
        .bind(message_id)
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
    let change_cursor: i64 = sqlx::query_scalar(
        "UPDATE rooms SET last_change_seq = last_change_seq + 1 \
         WHERE id = $1 RETURNING last_change_seq",
    )
    .bind(room_id)
    .fetch_one(&mut *tx)
    .await?;
    let acl_version: i64 = sqlx::query_scalar("SELECT acl_version FROM rooms WHERE id = $1")
        .bind(room_id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES ($1, $2, 'message.updated', $3, $4)",
    )
    .bind(room_id)
    .bind(change_cursor)
    .bind(message_id)
    .bind(updated.version)
    .execute(&mut *tx)
    .await?;
    enqueue_search_delete(&mut tx, message_id, updated.version).await?;
    if let Some(file_id) = released_file {
        add_outbox_event(
            &mut tx,
            generator,
            "file.reference.released",
            "message",
            message_id,
            i64::from(updated.version),
            file_reference_payload(
                "message",
                message_id,
                Some(room_id),
                i64::from(updated.version),
                &[file_id],
            ),
        )
        .await?;
    }
    tx.commit().await?;

    // Notification is explicitly not part of the persistent transaction.
    // Failure is recovered through /v1/sync; the recall response still reports
    // the already-committed state.
    let Some(recalled_at) = updated.recalled_at else {
        tracing::warn!(code = "message_recall_notification_missing_recalled_at");
        return Ok(updated);
    };
    let Some(recalled_by) = updated.recalled_by else {
        tracing::warn!(code = "message_recall_notification_missing_recalled_by");
        return Ok(updated);
    };
    let event_id = match generator.next() {
        Ok(event_id) => event_id,
        Err(_) => {
            tracing::warn!(code = "message_recall_notification_id_failed");
            return Ok(updated);
        }
    };
    let envelope = MessageEnvelope {
        schema_version: MESSAGE_SCHEMA_VERSION,
        event_id,
        event_type: EVENT_MESSAGE_UPDATED.to_string(),
        occurred_at: Utc::now(),
        trace_id: random_correlation_id(),
        data: MessageUpdatedData {
            message_id,
            room_id,
            room_seq: updated.room_seq,
            message_version: updated.version,
            change_cursor,
            room_acl_version: acl_version,
            recalled_at,
            recalled_by,
        },
    };
    if let Err(error) = publisher.publish_updated(room_id, &envelope).await {
        tracing::warn!(
            code = "message_recall_notification_failed",
            reason = ?error
        );
    }
    Ok(updated)
}

/// Authoritative current active membership for the P1 single Router. The room
/// row is share-locked so acl_version and member rows come from one snapshot.
pub async fn membership_snapshot(
    pool: &PgPool,
    room_id: SnowflakeId,
) -> Result<MembershipSnapshot, ServiceError> {
    let mut tx = pool.begin().await?;
    let room: Option<(i64, i64, String)> = sqlx::query_as(
        "SELECT acl_version, profile_version, status FROM rooms WHERE id = $1 FOR SHARE",
    )
    .bind(room_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((acl_version, profile_version, status)) = room else {
        return Err(ServiceError::RoomNotFound);
    };
    let members = if status == "active" {
        sqlx::query_as::<_, MembershipSnapshotMember>(
            "SELECT user_id, role, membership_epoch, join_seq, muted_until \
             FROM room_members WHERE room_id = $1 AND left_at IS NULL \
             ORDER BY user_id ASC",
        )
        .bind(room_id)
        .fetch_all(&mut *tx)
        .await?
    } else {
        Vec::new()
    };
    tx.commit().await?;
    Ok(MembershipSnapshot {
        room_id,
        status: status.clone(),
        acl_version,
        profile_version,
        members,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use syncwave_platform::id::IdNamespace;

    fn test_generator(instance_id: u16) -> IdGenerator {
        IdGenerator::new(IdNamespace::Test, instance_id).expect("explicit test id generator")
    }

    #[test]
    fn room_and_member_cursors_use_snowflake_ids_and_reject_legacy_cursors() {
        let generator = test_generator(1);
        let room_id = generator.next().expect("room id");
        let at = DateTime::from_timestamp_micros(1_700_000_000_000_000).expect("timestamp");

        let room_cursor = encode_room_cursor(at, room_id);
        let (decoded_at, decoded_room) = decode_room_cursor(&room_cursor).expect("room cursor");
        assert_eq!(decoded_at, at);
        assert_eq!(decoded_room, room_id);

        let legacy_room_cursor = hex::encode(format!(
            "{}:{}",
            at.timestamp_micros(),
            "0190a5c4-7b4e-7c3a-9f2e-1d2c3b4a5f60"
        ));
        assert!(matches!(
            decode_room_cursor(&legacy_room_cursor),
            Err(ServiceError::InvalidCursor)
        ));

        let member_cursor = encode_member_cursor(room_id);
        assert_eq!(
            decode_member_cursor(&member_cursor).expect("member cursor"),
            room_id
        );
        let legacy_member_cursor = hex::encode([0u8; 16]);
        assert!(matches!(
            decode_member_cursor(&legacy_member_cursor),
            Err(ServiceError::InvalidCursor)
        ));
        let legacy_text_cursor = hex::encode("0190a5c4-7b4e-7c3a-9f2e-1d2c3b4a5f60");
        assert!(matches!(
            decode_member_cursor(&legacy_text_cursor),
            Err(ServiceError::InvalidCursor)
        ));
    }

    #[test]
    fn manually_built_payload_ids_serialize_as_decimal_strings() {
        let generator = test_generator(2);
        let id = generator.next().expect("id");
        let value = serde_json::json!({
            "room_id": id,
            "user_id": id,
            "recalled_by": Some(id),
            "recalled_by_none": Option::<SnowflakeId>::None,
        });
        assert_eq!(value["room_id"], id.to_string());
        assert_eq!(value["user_id"], id.to_string());
        assert_eq!(value["recalled_by"], id.to_string());
        assert!(value["room_id"].is_string());
        assert!(value["user_id"].is_string());
        assert!(value["recalled_by"].is_string());
        assert!(value["recalled_by_none"].is_null());
    }
}
