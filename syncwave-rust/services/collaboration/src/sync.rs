use crate::{
    conversations::{sync_conversations_page, ConversationView},
    identity::{
        AuthenticatedUser, IdentityClient, IdentityClientConfig, IdentityCommand, IdentityProfile,
    },
    message_store::MessageStore,
    service::{
        self, GroupJoinRequestView, RoomListItem, RoomSummary, RoomSummaryRow, ServiceError,
        ROOM_SUMMARY_SELECT,
    },
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use sqlx::{FromRow, PgPool, Postgres, Transaction};
use syncwave_platform::id::SnowflakeId;

const TOKEN_VERSION: u8 = 5;
const TOKEN_PREFIX: &str = "v5";

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenError {
    Invalid,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SyncIdentity {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
}

impl SyncIdentity {
    pub(crate) fn from_authenticated(auth: &AuthenticatedUser) -> Self {
        Self {
            user_id: auth.user_id,
            device_id: auth.device_id,
            session_id: auth.session_id,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SyncTokenData {
    pub upper: i64,
    pub control_seq: i64,
    pub control_done: bool,
    pub dir_after: Option<SnowflakeId>,
    pub dir_done: bool,
    pub contacts_after: Option<SnowflakeId>,
    pub contacts_done: bool,
    pub friend_requests_after: Option<SnowflakeId>,
    pub friend_requests_done: bool,
    pub blocks_after: Option<SnowflakeId>,
    pub blocks_done: bool,
    pub sticker_favorites_after: Option<SnowflakeId>,
    pub sticker_favorites_done: bool,
    pub groups_after: Option<SnowflakeId>,
    pub groups_done: bool,
    pub group_members_room_after: Option<SnowflakeId>,
    pub group_members_user_after: Option<SnowflakeId>,
    pub group_members_done: bool,
    pub group_join_requests_after: Option<SnowflakeId>,
    pub group_join_requests_done: bool,
    pub conversations_after: Option<SnowflakeId>,
    pub conversations_done: bool,
    pub profile_done: bool,
    pub user_commands_after_type: Option<i32>,
    pub user_commands_after_uuid: Option<String>,
    pub user_commands_done: bool,
    pub client_configs_after: Option<String>,
    pub client_configs_done: bool,
}

impl SyncTokenData {
    fn all_done(&self) -> bool {
        self.control_done
            && self.dir_done
            && self.contacts_done
            && self.friend_requests_done
            && self.blocks_done
            && self.sticker_favorites_done
            && self.groups_done
            && self.group_members_done
            && self.group_join_requests_done
            && self.conversations_done
            && self.profile_done
            && self.user_commands_done
            && self.client_configs_done
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RoomTokenData {
    pub room_id: SnowflakeId,
    pub membership_epoch: i64,
    pub upper: i64,
    pub scan_seq: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum TokenPayload {
    Sync {
        v: u8,
        uid: SnowflakeId,
        did: SnowflakeId,
        sid: SnowflakeId,
        upper: i64,
        control_seq: i64,
        control_done: bool,
        dir_after: Option<SnowflakeId>,
        dir_done: bool,
        contacts_after: Option<SnowflakeId>,
        contacts_done: bool,
        friend_requests_after: Option<SnowflakeId>,
        friend_requests_done: bool,
        blocks_after: Option<SnowflakeId>,
        blocks_done: bool,
        sticker_favorites_after: Option<SnowflakeId>,
        sticker_favorites_done: bool,
        groups_after: Option<SnowflakeId>,
        groups_done: bool,
        group_members_room_after: Option<SnowflakeId>,
        group_members_user_after: Option<SnowflakeId>,
        group_members_done: bool,
        group_join_requests_after: Option<SnowflakeId>,
        group_join_requests_done: bool,
        conversations_after: Option<SnowflakeId>,
        conversations_done: bool,
        profile_done: bool,
        user_commands_after_type: Option<i32>,
        user_commands_after_uuid: Option<String>,
        user_commands_done: bool,
        client_configs_after: Option<String>,
        client_configs_done: bool,
    },
    Room {
        v: u8,
        uid: SnowflakeId,
        did: SnowflakeId,
        sid: SnowflakeId,
        room_id: SnowflakeId,
        membership_epoch: i64,
        upper: i64,
        scan_seq: i64,
    },
    RtcPage {
        v: u8,
        uid: SnowflakeId,
        did: SnowflakeId,
        sid: SnowflakeId,
        room: Option<(SnowflakeId, i64)>,
        timestamp: DateTime<Utc>,
        call_id: SnowflakeId,
    },
}

#[derive(Clone)]
pub(crate) struct SyncTokenCodec {
    key: Vec<u8>,
}

impl SyncTokenCodec {
    pub(crate) fn new(secret: &str) -> Self {
        Self {
            key: secret.as_bytes().to_vec(),
        }
    }

    fn sign(&self, payload: &TokenPayload) -> Result<String, TokenError> {
        let json = serde_json::to_vec(payload).map_err(|_| TokenError::Invalid)?;
        let encoded = URL_SAFE_NO_PAD.encode(json);
        let signing_input = format!("{TOKEN_PREFIX}.{encoded}");
        let mut mac = HmacSha256::new_from_slice(&self.key).map_err(|_| TokenError::Invalid)?;
        mac.update(signing_input.as_bytes());
        let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        Ok(format!("{signing_input}.{signature}"))
    }

    fn verify(&self, token: &str) -> Result<TokenPayload, TokenError> {
        let (prefix, rest) = token.split_once('.').ok_or(TokenError::Invalid)?;
        if prefix != TOKEN_PREFIX {
            return Err(TokenError::Invalid);
        }
        let (payload, signature) = rest.split_once('.').ok_or(TokenError::Invalid)?;
        let signature = URL_SAFE_NO_PAD
            .decode(signature)
            .map_err(|_| TokenError::Invalid)?;
        let mut mac = HmacSha256::new_from_slice(&self.key).map_err(|_| TokenError::Invalid)?;
        mac.update(format!("{prefix}.{payload}").as_bytes());
        mac.verify_slice(&signature)
            .map_err(|_| TokenError::Invalid)?;
        let payload = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| TokenError::Invalid)?;
        let parsed: TokenPayload =
            serde_json::from_slice(&payload).map_err(|_| TokenError::Invalid)?;
        let version = match &parsed {
            TokenPayload::Sync { v, .. }
            | TokenPayload::Room { v, .. }
            | TokenPayload::RtcPage { v, .. } => *v,
        };
        if version != TOKEN_VERSION {
            return Err(TokenError::Invalid);
        }
        Ok(parsed)
    }

    pub(crate) fn sign_sync(
        &self,
        identity: &SyncIdentity,
        data: &SyncTokenData,
    ) -> Result<String, TokenError> {
        self.sign(&TokenPayload::Sync {
            v: TOKEN_VERSION,
            uid: identity.user_id,
            did: identity.device_id,
            sid: identity.session_id,
            upper: data.upper,
            control_seq: data.control_seq,
            control_done: data.control_done,
            dir_after: data.dir_after,
            dir_done: data.dir_done,
            contacts_after: data.contacts_after,
            contacts_done: data.contacts_done,
            friend_requests_after: data.friend_requests_after,
            friend_requests_done: data.friend_requests_done,
            blocks_after: data.blocks_after,
            blocks_done: data.blocks_done,
            sticker_favorites_after: data.sticker_favorites_after,
            sticker_favorites_done: data.sticker_favorites_done,
            groups_after: data.groups_after,
            groups_done: data.groups_done,
            group_members_room_after: data.group_members_room_after,
            group_members_user_after: data.group_members_user_after,
            group_members_done: data.group_members_done,
            group_join_requests_after: data.group_join_requests_after,
            group_join_requests_done: data.group_join_requests_done,
            conversations_after: data.conversations_after,
            conversations_done: data.conversations_done,
            profile_done: data.profile_done,
            user_commands_after_type: data.user_commands_after_type,
            user_commands_after_uuid: data.user_commands_after_uuid.clone(),
            user_commands_done: data.user_commands_done,
            client_configs_after: data.client_configs_after.clone(),
            client_configs_done: data.client_configs_done,
        })
    }

    pub(crate) fn verify_sync(
        &self,
        token: &str,
        identity: &SyncIdentity,
    ) -> Result<SyncTokenData, TokenError> {
        match self.verify(token)? {
            TokenPayload::Sync {
                uid,
                did,
                sid,
                upper,
                control_seq,
                control_done,
                dir_after,
                dir_done,
                contacts_after,
                contacts_done,
                friend_requests_after,
                friend_requests_done,
                blocks_after,
                blocks_done,
                sticker_favorites_after,
                sticker_favorites_done,
                groups_after,
                groups_done,
                group_members_room_after,
                group_members_user_after,
                group_members_done,
                group_join_requests_after,
                group_join_requests_done,
                conversations_after,
                conversations_done,
                profile_done,
                user_commands_after_type,
                user_commands_after_uuid,
                user_commands_done,
                client_configs_after,
                client_configs_done,
                ..
            } => {
                if uid != identity.user_id
                    || did != identity.device_id
                    || sid != identity.session_id
                    || upper < 0
                    || control_seq < 0
                    || control_seq > upper
                    || (control_done && control_seq != upper)
                    || (group_members_room_after.is_some() != group_members_user_after.is_some())
                    || (user_commands_after_type.is_some() != user_commands_after_uuid.is_some())
                    || user_commands_after_type.is_some_and(|command_type| command_type < 0)
                    || client_configs_after.as_deref().is_some_and(str::is_empty)
                {
                    return Err(TokenError::Invalid);
                }
                Ok(SyncTokenData {
                    upper,
                    control_seq,
                    control_done,
                    dir_after,
                    dir_done,
                    contacts_after,
                    contacts_done,
                    friend_requests_after,
                    friend_requests_done,
                    blocks_after,
                    blocks_done,
                    sticker_favorites_after,
                    sticker_favorites_done,
                    groups_after,
                    groups_done,
                    group_members_room_after,
                    group_members_user_after,
                    group_members_done,
                    group_join_requests_after,
                    group_join_requests_done,
                    conversations_after,
                    conversations_done,
                    profile_done,
                    user_commands_after_type,
                    user_commands_after_uuid,
                    user_commands_done,
                    client_configs_after,
                    client_configs_done,
                })
            }
            _ => Err(TokenError::Invalid),
        }
    }

    pub(crate) fn sign_room(
        &self,
        identity: &SyncIdentity,
        data: &RoomTokenData,
    ) -> Result<String, TokenError> {
        self.sign(&TokenPayload::Room {
            v: TOKEN_VERSION,
            uid: identity.user_id,
            did: identity.device_id,
            sid: identity.session_id,
            room_id: data.room_id,
            membership_epoch: data.membership_epoch,
            upper: data.upper,
            scan_seq: data.scan_seq,
        })
    }

    pub(crate) fn verify_room(
        &self,
        token: &str,
        identity: &SyncIdentity,
    ) -> Result<RoomTokenData, TokenError> {
        match self.verify(token)? {
            TokenPayload::Room {
                uid,
                did,
                sid,
                room_id,
                membership_epoch,
                upper,
                scan_seq,
                ..
            } => {
                if uid != identity.user_id
                    || did != identity.device_id
                    || sid != identity.session_id
                    || membership_epoch <= 0
                    || upper < 0
                    || scan_seq < 0
                    || scan_seq > upper
                {
                    return Err(TokenError::Invalid);
                }
                Ok(RoomTokenData {
                    room_id,
                    membership_epoch,
                    upper,
                    scan_seq,
                })
            }
            _ => Err(TokenError::Invalid),
        }
    }

    pub(crate) fn sign_rtc_page(
        &self,
        identity: &SyncIdentity,
        room: Option<(SnowflakeId, i64)>,
        timestamp: DateTime<Utc>,
        call_id: SnowflakeId,
    ) -> Result<String, TokenError> {
        self.sign(&TokenPayload::RtcPage {
            v: TOKEN_VERSION,
            uid: identity.user_id,
            did: identity.device_id,
            sid: identity.session_id,
            room,
            timestamp,
            call_id,
        })
    }

    pub(crate) fn verify_rtc_page(
        &self,
        token: &str,
        identity: &SyncIdentity,
        scope: Option<(SnowflakeId, i64)>,
    ) -> Result<(DateTime<Utc>, SnowflakeId), TokenError> {
        if token.len() > 1024 {
            return Err(TokenError::Invalid);
        }
        match self.verify(token)? {
            TokenPayload::RtcPage {
                uid, did, sid, room, timestamp, call_id, ..
            } if uid == identity.user_id
                && did == identity.device_id
                && sid == identity.session_id
                && room == scope => Ok((timestamp, call_id)),
            _ => Err(TokenError::Invalid),
        }
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub(crate) struct ControlEventItem {
    pub control_seq: i64,
    pub room_id: SnowflakeId,
    pub event_type: String,
    pub membership_epoch: i64,
    pub acl_version: i64,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncControlPage {
    pub items: Vec<ControlEventItem>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncRoomsPage {
    pub items: Vec<RoomSummary>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncConversationsPage {
    pub items: Vec<ConversationView>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncProfilePage {
    pub items: Vec<IdentityProfile>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncUserCommandsPage {
    pub items: Vec<IdentityCommand>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncClientConfigsPage {
    pub items: Vec<IdentityClientConfig>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub(crate) struct ContactSyncItem {
    pub user_id: SnowflakeId,
    pub remark: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncContactsPage {
    pub items: Vec<ContactSyncItem>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub(crate) struct FriendRequestSyncItem {
    pub id: SnowflakeId,
    pub requester_id: SnowflakeId,
    pub target_id: SnowflakeId,
    pub message: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncFriendRequestsPage {
    pub items: Vec<FriendRequestSyncItem>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub(crate) struct BlockSyncItem {
    pub user_id: SnowflakeId,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncBlocksPage {
    pub items: Vec<BlockSyncItem>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub(crate) struct StickerFavoriteSyncItem {
    pub file_id: SnowflakeId,
    pub saved_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncStickerFavoritesPage {
    pub items: Vec<StickerFavoriteSyncItem>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncGroupsPage {
    pub items: Vec<RoomListItem>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub(crate) struct GroupMemberSyncItem {
    pub room_id: SnowflakeId,
    pub room_acl_version: i64,
    pub user_id: SnowflakeId,
    pub role: String,
    pub membership_epoch: i64,
    pub join_seq: i64,
    pub muted_until: Option<DateTime<Utc>>,
    pub joined_at: DateTime<Utc>,
    pub join_source: String,
    pub inviter_user_id: Option<SnowflakeId>,
    pub operator_user_id: Option<SnowflakeId>,
    pub group_nickname: String,
    pub member_ex: String,
    pub member_acl_version: i64,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncGroupMembersPage {
    pub items: Vec<GroupMemberSyncItem>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
struct GroupJoinRequestSyncRow {
    direction: String,
    id: SnowflakeId,
    room_id: SnowflakeId,
    user_id: SnowflakeId,
    status: String,
    message: String,
    handle_message: String,
    join_source: String,
    inviter_user_id: Option<SnowflakeId>,
    handled_by: Option<SnowflakeId>,
    created_at: DateTime<Utc>,
    resolved_at: Option<DateTime<Utc>>,
    ex: String,
}

impl GroupJoinRequestSyncRow {
    fn into_item(self) -> GroupRequestSyncItem {
        GroupRequestSyncItem {
            direction: self.direction,
            request: GroupJoinRequestView {
                id: self.id,
                room_id: self.room_id,
                user_id: self.user_id,
                status: self.status,
                message: self.message,
                handle_message: self.handle_message,
                join_source: self.join_source,
                inviter_user_id: self.inviter_user_id,
                handled_by: self.handled_by,
                created_at: self.created_at,
                resolved_at: self.resolved_at,
                ex: self.ex,
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct GroupRequestSyncItem {
    pub direction: String,
    #[serde(flatten)]
    pub request: GroupJoinRequestView,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncGroupJoinRequestsPage {
    pub items: Vec<GroupRequestSyncItem>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct SyncResponse {
    pub token: String,
    pub control: SyncControlPage,
    pub rooms: SyncRoomsPage,
    pub conversations: SyncConversationsPage,
    pub profile: SyncProfilePage,
    pub user_commands: SyncUserCommandsPage,
    pub client_configs: SyncClientConfigsPage,
    pub groups: SyncGroupsPage,
    pub group_members: SyncGroupMembersPage,
    pub group_join_requests: SyncGroupJoinRequestsPage,
    pub contacts: SyncContactsPage,
    pub friend_requests: SyncFriendRequestsPage,
    pub blocks: SyncBlocksPage,
    pub sticker_favorites: SyncStickerFavoritesPage,
}

fn token_error_sync(error: TokenError) -> ServiceError {
    match error {
        TokenError::Invalid => ServiceError::InvalidCursor,
    }
}

pub(crate) async fn begin_read_snapshot(
    pool: &PgPool,
) -> Result<Transaction<'_, Postgres>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

async fn control_bounds(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
) -> Result<(Option<i64>, Option<i64>), sqlx::Error> {
    sqlx::query_as(
        "SELECT MIN(control_seq), MAX(control_seq) \
         FROM user_control_events WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(&mut **tx)
    .await
}

async fn control_coverage(
    tx: &mut Transaction<'_, Postgres>,
    user_id: SnowflakeId,
    after: i64,
    upper: i64,
) -> Result<bool, sqlx::Error> {
    let (min, max) = control_bounds(tx, user_id).await?;
    Ok(matches!(
        (min, max),
        (Some(min), Some(max)) if min <= after + 1 && max >= upper
    ))
}

pub(crate) async fn sync(
    pool: &PgPool,
    codec: &SyncTokenCodec,
    message_store: &MessageStore,
    identity_client: &IdentityClient,
    identity: &SyncIdentity,
    since: Option<String>,
    limit: Option<i64>,
) -> Result<SyncResponse, ServiceError> {
    let limit = service::parse_limit(limit)?;
    let mut tx = begin_read_snapshot(pool).await?;
    let current_upper: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT last_control_seq FROM user_sync_counters WHERE user_id = $1), 0)",
    )
    .bind(identity.user_id)
    .fetch_one(&mut *tx)
    .await?;

    let (
        upper,
        control_seq,
        control_done,
        dir_after,
        dir_done,
        contacts_after,
        contacts_done,
        friend_requests_after,
        friend_requests_done,
        blocks_after,
        blocks_done,
        sticker_favorites_after,
        sticker_favorites_done,
        groups_after,
        groups_done,
        group_members_room_after,
        group_members_user_after,
        group_members_done,
        group_join_requests_after,
        group_join_requests_done,
        conversations_after,
        conversations_done,
        profile_done,
        user_commands_after_type,
        user_commands_after_uuid,
        user_commands_done,
        client_configs_after,
        client_configs_done,
    ) = if let Some(raw) = since.filter(|value| !value.is_empty()) {
        let data = codec
            .verify_sync(&raw, identity)
            .map_err(token_error_sync)?;
        if data.upper > current_upper {
            return Err(ServiceError::ResetRequiredSync);
        }
        if data.all_done() {
            (
                current_upper,
                data.upper,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                None,
                false,
                None,
                false,
                None,
                false,
                false,
                None,
                None,
                false,
                None,
                false,
            )
        } else {
            (
                data.upper,
                data.control_seq,
                data.control_done,
                data.dir_after,
                data.dir_done,
                data.contacts_after,
                data.contacts_done,
                data.friend_requests_after,
                data.friend_requests_done,
                data.blocks_after,
                data.blocks_done,
                data.sticker_favorites_after,
                data.sticker_favorites_done,
                data.groups_after,
                data.groups_done,
                data.group_members_room_after,
                data.group_members_user_after,
                data.group_members_done,
                data.group_join_requests_after,
                data.group_join_requests_done,
                data.conversations_after,
                data.conversations_done,
                data.profile_done,
                data.user_commands_after_type,
                data.user_commands_after_uuid,
                data.user_commands_done,
                data.client_configs_after,
                data.client_configs_done,
            )
        }
    } else {
        let (min, _) = control_bounds(&mut tx, identity.user_id).await?;
        if current_upper == 0 {
            (
                0, 0, true, None, false, None, false, None, false, None, false, None, false, None,
                false, None, None, false, None, false, None, false, false, None, None, false, None,
                false,
            )
        } else if let Some(min) = min {
            (
                current_upper,
                min - 1,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                None,
                false,
                None,
                false,
                None,
                false,
                false,
                None,
                None,
                false,
                None,
                false,
            )
        } else {
            (
                current_upper,
                current_upper,
                true,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                None,
                false,
                None,
                false,
                None,
                false,
                false,
                None,
                None,
                false,
                None,
                false,
            )
        }
    };

    let (control_items, control_has_more, next_control_seq, next_control_done) =
        if control_done || control_seq >= upper {
            (Vec::new(), false, upper, true)
        } else {
            if !control_coverage(&mut tx, identity.user_id, control_seq, upper).await? {
                return Err(ServiceError::ResetRequiredSync);
            }
            let mut rows = sqlx::query_as::<_, ControlEventItem>(
            "SELECT control_seq, room_id, event_type, membership_epoch, acl_version, occurred_at \
                 FROM user_control_events \
                 WHERE user_id = $1 AND control_seq > $2 AND control_seq <= $3 \
                   AND event_type IN ('room.added', 'room.removed') \
                 ORDER BY control_seq ASC LIMIT $4",
        )
        .bind(identity.user_id)
        .bind(control_seq)
        .bind(upper)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
            let control_has_more = rows.len() > limit as usize;
            if control_has_more {
                rows.truncate(limit as usize);
            }
            let next_control_seq = if control_has_more {
                rows.last()
                    .map(|row| row.control_seq)
                    .unwrap_or(control_seq)
            } else {
                upper
            };
            (rows, control_has_more, next_control_seq, !control_has_more)
        };

    let (room_items, room_has_more, next_dir_after, next_dir_done) = if dir_done {
        (Vec::new(), false, dir_after, true)
    } else {
        let sql = format!(
            "{ROOM_SUMMARY_SELECT} \
             WHERE ($2::bigint IS NULL OR r.id > $2::bigint) \
             ORDER BY r.id ASC LIMIT $3"
        );
        let mut rows = sqlx::query_as::<_, RoomSummaryRow>(&sql)
            .bind(identity.user_id)
            .bind(dir_after)
            .bind(limit + 1)
            .fetch_all(&mut *tx)
            .await?;
        let room_has_more = rows.len() > limit as usize;
        if room_has_more {
            rows.truncate(limit as usize);
        }
        let next_dir_after = rows.last().map(RoomSummaryRow::id).or(dir_after);
        (
            rows.into_iter().map(RoomSummaryRow::into_summary).collect(),
            room_has_more,
            next_dir_after,
            !room_has_more,
        )
    };

    let (
        conversation_items,
        conversations_has_more,
        next_conversations_after,
        next_conversations_done,
    ) = if conversations_done {
        (Vec::new(), false, conversations_after, true)
    } else {
        let (items, has_more, next_after) = sync_conversations_page(
            &mut tx,
            message_store,
            identity.user_id,
            conversations_after,
            limit,
        )
        .await?;
        (items, has_more, next_after, !has_more)
    };

    let (group_items, groups_has_more, next_groups_after, next_groups_done) = if groups_done {
        (Vec::new(), false, groups_after, true)
    } else {
        let sql = format!(
            "{ROOM_SUMMARY_SELECT} \
             WHERE r.type = 'group' \
               AND ($2::bigint IS NULL OR r.id > $2::bigint) \
             ORDER BY r.id ASC LIMIT $3"
        );
        let mut rows = sqlx::query_as::<_, RoomSummaryRow>(&sql)
            .bind(identity.user_id)
            .bind(groups_after)
            .bind(limit + 1)
            .fetch_all(&mut *tx)
            .await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let next_after = rows.last().map(RoomSummaryRow::id).or(groups_after);
        (
            rows.into_iter()
                .map(RoomSummaryRow::into_list_item)
                .collect(),
            has_more,
            next_after,
            !has_more,
        )
    };

    let (
        group_member_items,
        group_members_has_more,
        next_group_members_room_after,
        next_group_members_user_after,
        next_group_members_done,
    ) = if group_members_done {
        (
            Vec::new(),
            false,
            group_members_room_after,
            group_members_user_after,
            true,
        )
    } else {
        let mut rows = sqlx::query_as::<_, GroupMemberSyncItem>(
            r#"SELECT m.room_id,
                      r.acl_version AS room_acl_version,
                      m.user_id,
                      m.role,
                      m.membership_epoch,
                      m.join_seq,
                      m.muted_until,
                      m.joined_at,
                      m.join_source,
                      m.inviter_user_id,
                      m.operator_user_id,
                      m.group_nickname,
                      m.member_ex,
                      m.member_acl_version
               FROM room_members m
               JOIN rooms r
                 ON r.id = m.room_id AND r.type = 'group' AND r.status = 'active'
               WHERE m.left_at IS NULL
                 AND EXISTS (
                     SELECT 1 FROM room_members self_m
                     WHERE self_m.room_id = m.room_id
                       AND self_m.user_id = $1
                       AND self_m.left_at IS NULL
                 )
                 AND (
                     $2::bigint IS NULL
                     OR (m.room_id, m.user_id) > ($2::bigint, COALESCE($3::bigint, 0))
                 )
               ORDER BY m.room_id ASC, m.user_id ASC
               LIMIT $4"#,
        )
        .bind(identity.user_id)
        .bind(group_members_room_after)
        .bind(group_members_user_after)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let next_room_after = rows
            .last()
            .map(|row| row.room_id)
            .or(group_members_room_after);
        let next_user_after = rows
            .last()
            .map(|row| row.user_id)
            .or(group_members_user_after);
        (rows, has_more, next_room_after, next_user_after, !has_more)
    };

    let (
        group_join_request_items,
        group_join_requests_has_more,
        next_group_join_requests_after,
        next_group_join_requests_done,
    ) = if group_join_requests_done {
        (Vec::new(), false, group_join_requests_after, true)
    } else {
        let mut rows = sqlx::query_as::<_, GroupJoinRequestSyncRow>(
            r#"SELECT CASE WHEN g.user_id = $1 THEN 'outgoing' ELSE 'incoming' END AS direction,
                      g.id,
                      g.room_id,
                      g.user_id,
                      g.status,
                      g.message,
                      g.handle_message,
                      g.join_source,
                      g.inviter_user_id,
                      g.handled_by,
                      g.created_at,
                      g.resolved_at,
                      g.ex
               FROM group_join_requests g
               JOIN rooms r
                 ON r.id = g.room_id AND r.type = 'group' AND r.status = 'active'
               WHERE g.status = 'pending'
                 AND (
                     g.user_id = $1
                     OR EXISTS (
                         SELECT 1 FROM room_members m
                         WHERE m.room_id = g.room_id
                           AND m.user_id = $1
                           AND m.left_at IS NULL
                           AND m.role IN ('owner', 'admin')
                     )
                 )
                 AND ($2::bigint IS NULL OR g.id > $2::bigint)
               ORDER BY g.id ASC
               LIMIT $3"#,
        )
        .bind(identity.user_id)
        .bind(group_join_requests_after)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let next_after = rows.last().map(|row| row.id).or(group_join_requests_after);
        (
            rows.into_iter()
                .map(GroupJoinRequestSyncRow::into_item)
                .collect(),
            has_more,
            next_after,
            !has_more,
        )
    };

    let (contact_items, contacts_has_more, next_contacts_after, next_contacts_done) =
        if contacts_done {
            (Vec::new(), false, contacts_after, true)
        } else {
            let mut rows = sqlx::query_as::<_, ContactSyncItem>(
                "SELECT f.user_id, cr.remark, f.created_at \
                 FROM ( \
                     (SELECT user_high AS user_id, created_at FROM friendships \
                      WHERE user_low = $1 AND user_high > COALESCE($2::bigint, 0) \
                      ORDER BY user_high ASC LIMIT $3) \
                     UNION ALL \
                     (SELECT user_low AS user_id, created_at FROM friendships \
                      WHERE user_high = $1 AND user_low > COALESCE($2::bigint, 0) \
                      ORDER BY user_low ASC LIMIT $3) \
                 ) f \
                 LEFT JOIN contact_remarks cr \
                   ON cr.owner_id = $1 AND cr.friend_id = f.user_id \
                 ORDER BY f.user_id ASC LIMIT $3",
            )
            .bind(identity.user_id)
            .bind(contacts_after)
            .bind(limit + 1)
            .fetch_all(&mut *tx)
            .await?;
            let has_more = rows.len() > limit as usize;
            if has_more {
                rows.truncate(limit as usize);
            }
            let next_after = rows.last().map(|row| row.user_id).or(contacts_after);
            (rows, has_more, next_after, !has_more)
        };

    let (
        friend_request_items,
        friend_requests_has_more,
        next_friend_requests_after,
        next_friend_requests_done,
    ) = if friend_requests_done {
        (Vec::new(), false, friend_requests_after, true)
    } else {
        let mut rows = sqlx::query_as::<_, FriendRequestSyncItem>(
            "SELECT r.id, r.requester_id, r.target_id, r.message, r.status, r.created_at \
             FROM ( \
                 (SELECT id, requester_id, target_id, message, status, created_at \
                  FROM friend_requests \
                  WHERE status = 'pending' AND target_id = $1 \
                    AND id > COALESCE($2::bigint, 0) \
                  ORDER BY id ASC LIMIT $3) \
                 UNION ALL \
                 (SELECT id, requester_id, target_id, message, status, created_at \
                  FROM friend_requests \
                  WHERE status = 'pending' AND requester_id = $1 \
                    AND id > COALESCE($2::bigint, 0) \
                  ORDER BY id ASC LIMIT $3) \
             ) r \
             ORDER BY r.id ASC LIMIT $3",
        )
        .bind(identity.user_id)
        .bind(friend_requests_after)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let next_after = rows.last().map(|row| row.id).or(friend_requests_after);
        (rows, has_more, next_after, !has_more)
    };

    let (block_items, blocks_has_more, next_blocks_after, next_blocks_done) = if blocks_done {
        (Vec::new(), false, blocks_after, true)
    } else {
        let mut rows = sqlx::query_as::<_, BlockSyncItem>(
            "SELECT blocked_id AS user_id, created_at FROM user_blocks \
             WHERE owner_id = $1 AND blocked_id > COALESCE($2::bigint, 0) \
             ORDER BY blocked_id ASC LIMIT $3",
        )
        .bind(identity.user_id)
        .bind(blocks_after)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let next_after = rows.last().map(|row| row.user_id).or(blocks_after);
        (rows, has_more, next_after, !has_more)
    };

    let (
        sticker_favorite_items,
        sticker_favorites_has_more,
        next_sticker_favorites_after,
        next_sticker_favorites_done,
    ) = if sticker_favorites_done {
        (Vec::new(), false, sticker_favorites_after, true)
    } else {
        let mut rows = sqlx::query_as::<_, StickerFavoriteSyncItem>(
            "SELECT file_id, saved_at FROM user_sticker_favorites \
             WHERE user_id = $1 AND removed_at IS NULL \
               AND file_id > COALESCE($2::bigint, 0) \
             ORDER BY file_id ASC LIMIT $3",
        )
        .bind(identity.user_id)
        .bind(sticker_favorites_after)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let next_after = rows
            .last()
            .map(|row| row.file_id)
            .or(sticker_favorites_after);
        (rows, has_more, next_after, !has_more)
    };

    tx.commit().await?;

    let profile_items = if profile_done {
        Vec::new()
    } else {
        vec![identity_client.sync_profile(identity.user_id).await?]
    };

    let (
        user_command_items,
        user_commands_has_more,
        next_user_commands_after_type,
        next_user_commands_after_uuid,
        next_user_commands_done,
    ) = if user_commands_done {
        (
            Vec::new(),
            false,
            user_commands_after_type,
            user_commands_after_uuid,
            true,
        )
    } else {
        let page = identity_client
            .sync_commands(
                identity.user_id,
                user_commands_after_type.zip(user_commands_after_uuid.as_deref()),
                limit,
            )
            .await?;
        let has_more = page.has_more;
        let next_after_type = page.next_after_type.or(user_commands_after_type);
        let next_after_uuid = page.next_after_uuid.or(user_commands_after_uuid.clone());
        (
            page.commands,
            has_more,
            next_after_type,
            next_after_uuid,
            !has_more,
        )
    };

    let (
        client_config_items,
        client_configs_has_more,
        next_client_configs_after,
        next_client_configs_done,
    ) = if client_configs_done {
        (Vec::new(), false, client_configs_after, true)
    } else {
        let page = identity_client
            .sync_client_configs(identity.user_id, client_configs_after.as_deref(), limit)
            .await?;
        let has_more = page.has_more;
        let next_after = page.next_after_key.or(client_configs_after.clone());
        (page.configs, has_more, next_after, !has_more)
    };

    let data = SyncTokenData {
        upper,
        control_seq: next_control_seq,
        control_done: next_control_done,
        dir_after: next_dir_after,
        dir_done: next_dir_done,
        contacts_after: next_contacts_after,
        contacts_done: next_contacts_done,
        friend_requests_after: next_friend_requests_after,
        friend_requests_done: next_friend_requests_done,
        blocks_after: next_blocks_after,
        blocks_done: next_blocks_done,
        sticker_favorites_after: next_sticker_favorites_after,
        sticker_favorites_done: next_sticker_favorites_done,
        groups_after: next_groups_after,
        groups_done: next_groups_done,
        group_members_room_after: next_group_members_room_after,
        group_members_user_after: next_group_members_user_after,
        group_members_done: next_group_members_done,
        group_join_requests_after: next_group_join_requests_after,
        group_join_requests_done: next_group_join_requests_done,
        conversations_after: next_conversations_after,
        conversations_done: next_conversations_done,
        profile_done: true,
        user_commands_after_type: next_user_commands_after_type,
        user_commands_after_uuid: next_user_commands_after_uuid,
        user_commands_done: next_user_commands_done,
        client_configs_after: next_client_configs_after,
        client_configs_done: next_client_configs_done,
    };
    let token = codec
        .sign_sync(identity, &data)
        .map_err(|_| ServiceError::Internal)?;

    Ok(SyncResponse {
        token,
        control: SyncControlPage {
            items: control_items,
            has_more: control_has_more,
        },
        rooms: SyncRoomsPage {
            items: room_items,
            has_more: room_has_more,
        },
        conversations: SyncConversationsPage {
            items: conversation_items,
            has_more: conversations_has_more,
        },
        profile: SyncProfilePage {
            items: profile_items,
            has_more: false,
        },
        user_commands: SyncUserCommandsPage {
            items: user_command_items,
            has_more: user_commands_has_more,
        },
        client_configs: SyncClientConfigsPage {
            items: client_config_items,
            has_more: client_configs_has_more,
        },
        groups: SyncGroupsPage {
            items: group_items,
            has_more: groups_has_more,
        },
        group_members: SyncGroupMembersPage {
            items: group_member_items,
            has_more: group_members_has_more,
        },
        group_join_requests: SyncGroupJoinRequestsPage {
            items: group_join_request_items,
            has_more: group_join_requests_has_more,
        },
        contacts: SyncContactsPage {
            items: contact_items,
            has_more: contacts_has_more,
        },
        friend_requests: SyncFriendRequestsPage {
            items: friend_request_items,
            has_more: friend_requests_has_more,
        },
        blocks: SyncBlocksPage {
            items: block_items,
            has_more: blocks_has_more,
        },
        sticker_favorites: SyncStickerFavoritesPage {
            items: sticker_favorite_items,
            has_more: sticker_favorites_has_more,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use syncwave_platform::id::{IdGenerator, IdNamespace};

    fn test_generator(instance_id: u16) -> IdGenerator {
        IdGenerator::new(IdNamespace::Test, instance_id).expect("explicit test id generator")
    }

    fn identity(generator: &IdGenerator) -> SyncIdentity {
        SyncIdentity {
            user_id: generator.next().expect("user id"),
            device_id: generator.next().expect("device id"),
            session_id: generator.next().expect("session id"),
        }
    }

    #[test]
    fn opaque_tokens_are_bound_and_tamper_evident() {
        let codec = SyncTokenCodec::new(&"s".repeat(40));
        let generator = test_generator(1);
        let identity = identity(&generator);
        let sync = SyncTokenData {
            upper: 7,
            control_seq: 3,
            control_done: false,
            dir_after: Some(generator.next().expect("directory cursor")),
            dir_done: false,
            contacts_after: Some(generator.next().expect("contacts cursor")),
            contacts_done: false,
            friend_requests_after: Some(generator.next().expect("requests cursor")),
            friend_requests_done: true,
            blocks_after: Some(generator.next().expect("blocks cursor")),
            blocks_done: false,
            sticker_favorites_after: Some(generator.next().expect("favorites cursor")),
            sticker_favorites_done: false,
            groups_after: Some(generator.next().expect("groups cursor")),
            groups_done: false,
            group_members_room_after: Some(generator.next().expect("group member room cursor")),
            group_members_user_after: Some(generator.next().expect("group member user cursor")),
            group_members_done: false,
            group_join_requests_after: Some(generator.next().expect("group request cursor")),
            group_join_requests_done: true,
            conversations_after: Some(generator.next().expect("conversations cursor")),
            conversations_done: true,
            profile_done: true,
            user_commands_after_type: Some(11),
            user_commands_after_uuid: Some("cmd-1".into()),
            user_commands_done: false,
            client_configs_after: Some("cfg-1".into()),
            client_configs_done: false,
        };
        let token = codec.sign_sync(&identity, &sync).expect("sign");
        assert!(token.starts_with("v5."));
        let (_, rest) = token.split_once('.').expect("version prefix");
        let (payload, _) = rest.split_once('.').expect("payload and signature");
        let payload = URL_SAFE_NO_PAD.decode(payload).expect("payload base64");
        let payload: serde_json::Value = serde_json::from_slice(&payload).expect("payload json");
        assert_eq!(payload["v"], 5);
        assert_eq!(payload["kind"], "sync");
        assert_eq!(payload["uid"], identity.user_id.to_string());
        assert_eq!(payload["did"], identity.device_id.to_string());
        assert_eq!(payload["sid"], identity.session_id.to_string());
        assert_eq!(
            payload["dir_after"],
            sync.dir_after.expect("dir_after").to_string()
        );
        assert_eq!(
            payload["contacts_after"],
            sync.contacts_after.expect("contacts_after").to_string()
        );
        assert_eq!(payload["friend_requests_done"], true);
        assert_eq!(
            payload["blocks_after"],
            sync.blocks_after.expect("blocks_after").to_string()
        );
        assert_eq!(
            payload["sticker_favorites_after"],
            sync.sticker_favorites_after
                .expect("sticker_favorites_after")
                .to_string()
        );
        assert_eq!(payload["sticker_favorites_done"], false);
        assert_eq!(
            payload["groups_after"],
            sync.groups_after.expect("groups_after").to_string()
        );
        assert_eq!(
            payload["group_members_room_after"],
            sync.group_members_room_after
                .expect("group_members_room_after")
                .to_string()
        );
        assert_eq!(
            payload["group_members_user_after"],
            sync.group_members_user_after
                .expect("group_members_user_after")
                .to_string()
        );
        assert_eq!(payload["group_join_requests_done"], true);
        assert_eq!(
            payload["conversations_after"],
            sync.conversations_after
                .expect("conversations_after")
                .to_string()
        );
        assert_eq!(payload["conversations_done"], true);
        assert_eq!(payload["profile_done"], true);
        assert_eq!(payload["user_commands_after_type"], 11);
        assert_eq!(payload["user_commands_after_uuid"], "cmd-1");
        assert_eq!(payload["user_commands_done"], false);
        assert_eq!(payload["client_configs_after"], "cfg-1");
        assert_eq!(payload["client_configs_done"], false);
        let decoded = codec.verify_sync(&token, &identity).expect("verify");
        assert_eq!(decoded.upper, 7);
        assert_eq!(decoded.control_seq, 3);
        assert_eq!(decoded.dir_after, sync.dir_after);
        assert_eq!(decoded.contacts_after, sync.contacts_after);
        assert!(decoded.friend_requests_done);
        assert_eq!(decoded.blocks_after, sync.blocks_after);
        assert_eq!(
            decoded.sticker_favorites_after,
            sync.sticker_favorites_after
        );
        assert!(!decoded.sticker_favorites_done);
        assert_eq!(decoded.groups_after, sync.groups_after);
        assert_eq!(
            decoded.group_members_room_after,
            sync.group_members_room_after
        );
        assert_eq!(
            decoded.group_members_user_after,
            sync.group_members_user_after
        );
        assert_eq!(
            decoded.group_join_requests_after,
            sync.group_join_requests_after
        );
        assert!(decoded.group_join_requests_done);
        assert_eq!(decoded.conversations_after, sync.conversations_after);
        assert!(decoded.conversations_done);
        assert!(decoded.profile_done);
        assert_eq!(decoded.user_commands_after_type, Some(11));
        assert_eq!(
            decoded.user_commands_after_uuid.as_deref(),
            sync.user_commands_after_uuid.as_deref()
        );
        assert!(!decoded.user_commands_done);
        assert_eq!(
            decoded.client_configs_after.as_deref(),
            sync.client_configs_after.as_deref()
        );
        assert!(!decoded.client_configs_done);

        let mut other = identity;
        other.device_id = generator.next().expect("other device id");
        assert!(matches!(
            codec.verify_sync(&token, &other),
            Err(TokenError::Invalid)
        ));

        let tampered = format!("{token}x");
        assert!(matches!(
            codec.verify_sync(&tampered, &identity),
            Err(TokenError::Invalid)
        ));

        let room = RoomTokenData {
            room_id: generator.next().expect("room id"),
            membership_epoch: 2,
            upper: 8,
            scan_seq: 5,
        };
        let room_token = codec.sign_room(&identity, &room).expect("sign room");
        assert!(room_token.starts_with("v5."));
        assert!(matches!(
            codec.verify_sync(&room_token, &identity),
            Err(TokenError::Invalid)
        ));
        assert!(matches!(
            codec.verify_room(&room_token, &identity),
            Ok(data) if data.room_id == room.room_id && data.scan_seq == 5
        ));
    }

    #[test]
    fn incompatible_and_malformed_tokens_are_rejected() {
        let codec = SyncTokenCodec::new(&"s".repeat(40));
        let identity = identity(&test_generator(2));
        assert!(matches!(
            codec.verify_sync("v6.invalid.invalid", &identity),
            Err(TokenError::Invalid)
        ));
        assert!(matches!(
            codec.verify_room("v6.invalid.invalid", &identity),
            Err(TokenError::Invalid)
        ));
        assert!(matches!(
            codec.verify_sync("not-a-token", &identity),
            Err(TokenError::Invalid)
        ));
    }
}
