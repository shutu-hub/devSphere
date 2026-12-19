use crate::{
    config::{CollaborationConfig, CollaborationSettings},
    contacts::{self, RequestAction},
    conversations,
    error::ApiError,
    file_refs::{self, FileGrantsInput},
    files::{FileGrantSigner, FilesClient},
    identity::{AuthenticatedUser, IdentityCallError, IdentityClient},
    message_accept::{self, MessageRuntime},
    message_metadata::MessageSendMetadata,
    message_search_query, message_status, message_stream,
    push_eligibility::{self, PushEligibilityRequest, PushEligibilityResponse},
    service::{self, ServiceError},
    stickers,
    sync::{self, SyncIdentity, SyncTokenCodec},
};
use axum::{
    body::Bytes,
    extract::{
        rejection::{JsonRejection, QueryRejection},
        DefaultBodyLimit, Extension, Path, Query, RawQuery, Request, State,
    },
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::Response,
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use syncwave_platform::{
    health::Dependencies,
    id::{IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};

const BODY_LIMIT_BYTES: usize = 512 * 1024;

#[derive(Clone)]
pub(crate) struct AppState {
    pool: sqlx::PgPool,
    identity: IdentityClient,
    realtime_service_token: String,
    files_caller_token: String,
    social_caller_token: String,
    notifications_caller_token: String,
    sync_tokens: Arc<SyncTokenCodec>,
    id_generator: IdGenerator,
    files: FilesClient,
    file_grants: FileGrantSigner,
    message: Arc<MessageRuntime>,
}

impl AppState {
    pub(crate) fn from_env(deps: Arc<Dependencies>) -> Result<Self, SafeError> {
        let config = CollaborationConfig::from_env()?;
        let id_generator =
            IdGenerator::new(IdNamespace::Collaboration, config.snowflake_instance_id)
                .map_err(|_| SafeError("collaboration_id_generator_init_failed"))?;
        Self::assemble(deps, config.settings, id_generator)
    }

    pub(crate) fn from_env_with_generator(
        deps: Arc<Dependencies>,
        id_generator: IdGenerator,
    ) -> Result<Self, SafeError> {
        let settings = CollaborationSettings::from_env()?;
        Self::assemble(deps, settings, id_generator)
    }

    pub(crate) fn assemble(
        deps: Arc<Dependencies>,
        settings: CollaborationSettings,
        id_generator: IdGenerator,
    ) -> Result<Self, SafeError> {
        let pool = deps
            .postgres
            .clone()
            .ok_or(SafeError("collaboration_requires_postgres"))?;
        Self::from_pool(pool, settings, id_generator)
    }

    pub(crate) fn from_pool(
        pool: sqlx::PgPool,
        settings: CollaborationSettings,
        id_generator: IdGenerator,
    ) -> Result<Self, SafeError> {
        let identity = IdentityClient::from_settings(&settings)?;
        let files = FilesClient::from_settings(&settings)?;
        let file_grants = FileGrantSigner::new(&settings.files_read_grant_secret);
        let message = Arc::new(message_accept::runtime_from_env()?);
        Ok(Self {
            pool,
            identity,
            realtime_service_token: settings.realtime_service_token,
            files_caller_token: settings.files_caller_token,
            social_caller_token: settings.social_caller_token,
            notifications_caller_token: settings.notifications_service_token,
            sync_tokens: Arc::new(SyncTokenCodec::new(&settings.sync_token_secret)),
            id_generator,
            files,
            file_grants,
            message,
        })
    }

    pub(crate) async fn ensure_message_ready(&self) -> Result<(), SafeError> {
        self.message.ensure_ready().await
    }
}

#[derive(Clone, Copy)]
struct RealtimeCaller;

#[derive(Clone, Copy)]
struct FilesCaller;

#[derive(Clone, Copy)]
struct SocialCaller;

#[derive(Clone, Copy)]
struct NotificationsCaller;

pub(crate) fn router(state: AppState) -> Router {
    let external = Router::new()
        .route("/v1/conversations", get(list_conversations))
        .route("/v1/conversations/all", get(list_all_conversations))
        .route("/v1/conversations/ids", get(list_conversation_ids))
        .route("/v1/conversations/changes", get(list_conversation_changes))
        .route(
            "/v1/conversations/update-all",
            post(update_all_conversations),
        )
        .route("/v1/conversations/clear-all", post(clear_all_conversations))
        .route(
            "/v1/conversations/batch-update",
            post(batch_update_conversations),
        )
        .route(
            "/v1/conversations/{room_id}",
            get(get_conversation)
                .patch(patch_conversation)
                .delete(hide_conversation),
        )
        .route(
            "/v1/conversations/{room_id}/clear",
            post(clear_conversation),
        )
        .route(
            "/v1/conversations/{room_id}/read",
            put(set_conversation_read),
        )
        .route(
            "/v1/conversations/{room_id}/read-state",
            get(get_conversation_read_state),
        )
        .route("/v1/messages/by-seq", post(messages_by_seqs))
        .route("/v1/messages/search", post(search_messages))
        .route("/v1/messages/send-status", get(message_send_status))
        .route("/v1/messages/server-time", get(message_server_time))
        .route("/v1/messages/{message_id}/stream", get(get_message_stream))
        .route(
            "/v1/messages/{message_id}/stream/append",
            post(append_message_stream),
        )
        .route("/v1/rooms", get(list_rooms).post(create_room))
        .route("/v1/rooms/join-requests", get(list_group_join_requests))
        .route(
            "/v1/rooms/join-requests/count",
            get(group_join_request_count),
        )
        .route(
            "/v1/rooms/join-requests/{request_id}/accept",
            post(accept_group_join_request),
        )
        .route(
            "/v1/rooms/join-requests/{request_id}/reject",
            post(reject_group_join_request),
        )
        .route(
            "/v1/rooms/members/changes",
            post(list_members_changes_batch),
        )
        .route(
            "/v1/rooms/{room_id}/join-requests",
            get(list_room_group_join_requests).post(create_group_join_request),
        )
        .route(
            "/v1/rooms/{room_id}/join-requests/{user_id}",
            get(get_room_group_join_request),
        )
        .route("/v1/rooms/group-ids", get(list_group_ids))
        .route("/v1/rooms/group-changes", get(list_group_changes))
        .route(
            "/v1/rooms/{room_id}",
            get(get_room)
                .patch(update_room_profile)
                .delete(disband_room),
        )
        .route("/v1/rooms/{room_id}/summary", get(get_group_summary))
        .route("/v1/rooms/{room_id}/member-ids", get(list_member_ids))
        .route(
            "/v1/rooms/{room_id}/members",
            get(list_members).post(add_member),
        )
        .route(
            "/v1/rooms/{room_id}/members/batch",
            post(list_members_batch),
        )
        .route(
            "/v1/rooms/{room_id}/members/changes",
            get(list_member_changes),
        )
        .route(
            "/v1/rooms/{room_id}/members/{user_id}",
            get(get_room_member)
                .delete(remove_member)
                .patch(mute_member),
        )
        .route(
            "/v1/rooms/{room_id}/members/{user_id}/role",
            patch(change_member_role),
        )
        .route(
            "/v1/rooms/{room_id}/members/{user_id}/profile",
            patch(update_member_profile),
        )
        .route(
            "/v1/rooms/{room_id}/members/{user_id}/friend-requests",
            post(send_group_friend_request),
        )
        .route("/v1/rooms/{room_id}/owner-transfer", post(transfer_owner))
        .route("/v1/rooms/{room_id}/mute-all", put(set_mute_all))
        .route(
            "/v1/rooms/{room_id}/messages",
            get(list_messages).post(send_message),
        )
        .route(
            "/v1/rooms/{room_id}/messages/max-seq",
            get(room_message_max_seq),
        )
        .route(
            "/v1/rooms/{room_id}/messages/{message_id}/recall",
            post(recall_message),
        )
        .route("/v1/file-grants", post(issue_file_grants))
        .route("/v1/stickers/favorites", post(add_sticker_favorite))
        .route(
            "/v1/stickers/favorites/{file_id}",
            delete(remove_sticker_favorite),
        )
        .route(
            "/v1/contacts/requests",
            get(list_friend_requests).post(send_friend_request),
        )
        .route("/v1/contacts/requests/count", get(friend_request_count))
        .route(
            "/v1/contacts/requests/{request_id}",
            get(get_friend_request),
        )
        .route(
            "/v1/contacts/requests/{request_id}/accept",
            post(accept_friend_request),
        )
        .route(
            "/v1/contacts/requests/{request_id}/reject",
            post(reject_friend_request),
        )
        .route(
            "/v1/contacts/requests/{request_id}/cancel",
            post(cancel_friend_request),
        )
        .route(
            "/v1/contacts",
            get(list_friends).patch(update_contact_remarks),
        )
        .route("/v1/contacts/import", post(import_contacts))
        .route("/v1/contacts/ids", get(list_friend_ids))
        .route("/v1/contacts/changes", get(list_friend_changes))
        .route("/v1/contacts/blocks", get(list_blocks))
        .route("/v1/contacts/blocks/ids", get(list_block_ids))
        .route("/v1/contacts/blocks/changes", get(list_block_changes))
        .route(
            "/v1/contacts/blocks/{user_id}",
            get(get_block).put(block_user).delete(unblock_user),
        )
        .route(
            "/v1/contacts/{user_id}",
            get(get_friend)
                .patch(set_contact_remark)
                .delete(remove_friend),
        )
        .route("/v1/contacts/{user_id}/is-friend", get(is_friend))
        .route_layer(middleware::from_fn_with_state(state.clone(), external_auth))
        .with_state(state.clone());
    let realtime_internal = Router::new()
        .route(
            "/internal/v1/rooms/{room_id}/messages",
            post(internal_send_message),
        )
        .route(
            "/internal/v1/rooms/{room_id}/read",
            put(internal_update_read),
        )
        .route(
            "/internal/v1/rooms/{room_id}/membership-snapshot",
            get(internal_membership_snapshot),
        )
        .route("/internal/v1/sync", get(internal_sync))
        .route(
            "/internal/v1/users/{user_id}/conversations",
            get(internal_owner_conversations),
        )
        .route(
            "/internal/v1/users/{user_id}/conversations/ids",
            get(internal_owner_conversation_ids),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            realtime_internal_auth,
        ))
        .with_state(state.clone());
    let files_internal = Router::new()
        .route(
            "/internal/v1/file-references/verify",
            post(internal_verify_file_references),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            files_internal_auth,
        ))
        .with_state(state.clone());
    let social_internal = Router::new()
        .route(
            "/internal/v1/relationships/friend-snapshot",
            post(internal_friend_snapshot),
        )
        .route(
            "/internal/v1/relationships/friend-status",
            post(internal_friend_status),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            social_internal_auth,
        ))
        .with_state(state.clone());
    let notifications_internal = Router::new()
        .route(
            "/internal/v1/notifications/push-eligibility",
            post(internal_push_eligibility),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            notifications_internal_auth,
        ))
        .with_state(state.clone());
    Router::new()
        .merge(external)
        .merge(realtime_internal)
        .merge(files_internal)
        .merge(social_internal)
        .merge(notifications_internal)
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}

async fn method_not_allowed() -> ApiError {
    ApiError::method_not_allowed()
}

async fn external_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers())
        .map(str::to_string)
        .ok_or_else(ApiError::unauthorized)?;
    let user = state
        .identity
        .verify_session(&token)
        .await
        .map_err(|error| match error {
            IdentityCallError::Unauthorized => ApiError::unauthorized(),
            IdentityCallError::Unavailable => ApiError::dependency_unavailable(),
        })?;
    request.extensions_mut().insert(user);
    Ok(next.run(request).await)
}

async fn realtime_internal_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers()).ok_or_else(ApiError::unauthorized)?;
    if !bool::from(
        token
            .as_bytes()
            .ct_eq(state.realtime_service_token.as_bytes()),
    ) {
        return Err(ApiError::unauthorized());
    }
    request.extensions_mut().insert(RealtimeCaller);
    Ok(next.run(request).await)
}

async fn files_internal_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers()).ok_or_else(ApiError::unauthorized)?;
    if !bool::from(token.as_bytes().ct_eq(state.files_caller_token.as_bytes())) {
        return Err(ApiError::unauthorized());
    }
    request.extensions_mut().insert(FilesCaller);
    Ok(next.run(request).await)
}

async fn social_internal_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers()).ok_or_else(ApiError::unauthorized)?;
    if !bool::from(token.as_bytes().ct_eq(state.social_caller_token.as_bytes())) {
        return Err(ApiError::unauthorized());
    }
    request.extensions_mut().insert(SocialCaller);
    Ok(next.run(request).await)
}

async fn notifications_internal_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers()).ok_or_else(ApiError::unauthorized)?;
    if !bool::from(
        token
            .as_bytes()
            .ct_eq(state.notifications_caller_token.as_bytes()),
    ) {
        return Err(ApiError::unauthorized());
    }
    request.extensions_mut().insert(NotificationsCaller);
    Ok(next.run(request).await)
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer")
        || token.is_empty()
        || token.bytes().any(|byte| byte.is_ascii_whitespace())
    {
        return None;
    }
    Some(token)
}

fn parse_json<T>(payload: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    payload
        .map(|Json(value)| value)
        .map_err(ApiError::from_json_rejection)
}

fn parse_optional_json<T>(body: Bytes) -> Result<T, ApiError>
where
    T: Default + serde::de::DeserializeOwned,
{
    if body.is_empty() {
        return Ok(T::default());
    }
    serde_json::from_slice(&body).map_err(|_| ApiError::invalid_request())
}

fn parse_query<T>(payload: Result<Query<T>, QueryRejection>) -> Result<T, ApiError> {
    payload
        .map(|Query(value)| value)
        .map_err(|_| ApiError::invalid_request())
}

fn parse_id(raw: &str) -> Result<SnowflakeId, ApiError> {
    raw.parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())
}

fn require_empty_query(query: RawQuery) -> Result<(), ApiError> {
    if query.0.as_deref().is_some_and(|raw| !raw.is_empty()) {
        return Err(ApiError::invalid_request());
    }
    Ok(())
}

fn internal_identity(headers: &HeaderMap) -> Result<SyncIdentity, ApiError> {
    let parse = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<SnowflakeId>().ok())
            .ok_or_else(ApiError::invalid_request)
    };
    Ok(SyncIdentity {
        user_id: parse("x-syncwave-user-id")?,
        device_id: parse("x-syncwave-device-id")?,
        session_id: parse("x-syncwave-session-id")?,
    })
}

impl From<ServiceError> for ApiError {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::InvalidRequest => ApiError::invalid_request(),
            ServiceError::InvalidContentType => ApiError::invalid_content_type(),
            ServiceError::InvalidContent => ApiError::invalid_content(),
            ServiceError::PayloadTooLarge => ApiError::payload_too_large(),
            ServiceError::InvalidOption => ApiError::invalid_option(),
            ServiceError::InvalidMention => ApiError::invalid_mention(),
            ServiceError::FileUnavailable => ApiError::file_unavailable(),
            ServiceError::StickerFavoriteSourceNotVisible => {
                ApiError::sticker_favorite_source_not_visible()
            }
            ServiceError::StickerFavoriteVersionConflict => {
                ApiError::sticker_favorite_version_conflict()
            }
            ServiceError::InvalidCursor => ApiError::invalid_cursor(),
            ServiceError::InvalidMember => ApiError::invalid_member(),
            ServiceError::Forbidden => ApiError::forbidden(),
            ServiceError::GroupMemberVisibilityForbidden => {
                ApiError::group_member_visibility_forbidden()
            }
            ServiceError::GroupMemberFriendDisabled => ApiError::group_member_friend_disabled(),
            ServiceError::FriendshipRequired => ApiError::friendship_required(),
            ServiceError::FriendRequestUnavailable => ApiError::friend_request_unavailable(),
            ServiceError::ContactRequestConflict => ApiError::contact_request_conflict(),
            ServiceError::ContactRequestNotFound => ApiError::contact_request_not_found(),
            ServiceError::GroupRequestNotFound => ApiError::group_request_not_found(),
            ServiceError::GroupRequestConflict => ApiError::group_request_conflict(),
            ServiceError::ContactNotFound => ApiError::contact_not_found(),
            ServiceError::BlockNotFound => ApiError::block_not_found(),
            ServiceError::UserNotFound => ApiError::user_not_found(),
            ServiceError::ProfileVersionConflict => ApiError::profile_version_conflict(),
            ServiceError::AclVersionConflict => ApiError::acl_version_conflict(),
            ServiceError::MuteAllActive => ApiError::mute_all_active(),
            ServiceError::NotGroupRoom => ApiError::not_group_room(),
            ServiceError::NotRoomMember => ApiError::not_room_member(),
            ServiceError::RoomNotFound => ApiError::room_not_found(),
            ServiceError::ConversationNotFound => ApiError::conversation_not_found(),
            ServiceError::ConversationFieldReadOnly => ApiError::conversation_field_read_only(),
            ServiceError::ConversationVersionConflict => ApiError::conversation_version_conflict(),
            ServiceError::MemberNotFound => ApiError::member_not_found(),
            ServiceError::MemberExists => ApiError::member_exists(),
            ServiceError::OwnerCannotLeave => ApiError::owner_cannot_leave(),
            ServiceError::OwnerCannotBeRemoved => ApiError::owner_cannot_be_removed(),
            ServiceError::OwnerCannotBeMuted => ApiError::owner_cannot_be_muted(),
            ServiceError::DirectMembersImmutable => ApiError::direct_members_immutable(),
            ServiceError::RoomMemberLimit => ApiError::room_member_limit(),
            ServiceError::MembershipEpochConflict => ApiError::membership_epoch_conflict(),
            ServiceError::MessageConflict => ApiError::message_conflict(),
            ServiceError::Muted => ApiError::muted(),
            ServiceError::ReadSeqRegression => ApiError::read_seq_regression(),
            ServiceError::ReadSeqOutOfRange => ApiError::read_seq_out_of_range(),
            ServiceError::MessageNotFound => ApiError::message_not_found(),
            ServiceError::MessageNotVisible => ApiError::message_not_visible(),
            ServiceError::MessageRecallForbidden => ApiError::message_recall_forbidden(),
            ServiceError::MessageInProgress => ApiError::message_in_progress(),
            ServiceError::MessageQueueUnavailable => ApiError::message_queue_unavailable(),
            ServiceError::MessageStateUnavailable => ApiError::message_state_unavailable(),
            ServiceError::SearchUnavailable => ApiError::search_unavailable(),
            ServiceError::MessagePendingPersistence => ApiError::message_pending_persistence(),
            ServiceError::StreamForbidden => ApiError::stream_forbidden(),
            ServiceError::StreamPositionConflict => ApiError::stream_position_conflict(),
            ServiceError::StreamEnded => ApiError::stream_ended(),
            ServiceError::StreamExpired => ApiError::stream_expired(),
            ServiceError::ResetRequiredSync => ApiError::reset_required("sync"),
            ServiceError::ResetRequiredRoom => ApiError::reset_required("room"),
            ServiceError::ResetRequiredGroupChanges => ApiError::reset_required("group_changes"),
            ServiceError::DependencyUnavailable => ApiError::dependency_unavailable(),
            ServiceError::Internal => ApiError::internal(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoomListQuery {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConversationListQuery {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    pinned: Option<bool>,
    #[serde(default)]
    notify: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConversationFilterQuery {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    pinned: Option<bool>,
    #[serde(default)]
    notify: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConversationChangesQuery {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConversationReadInput {
    target: String,
    #[serde(default)]
    last_read_seq: Option<i64>,
    #[serde(default)]
    message_ids: Option<Vec<SnowflakeId>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchUpdateRequest {
    updates: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageBySeqInput {
    room_id: SnowflakeId,
    seqs: Vec<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateAllConversationsInput {
    ex: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberListQuery {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    role: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberChangesQuery {
    cursor: String,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupChangesQuery {
    cursor: String,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageHistoryQuery {
    #[serde(default)]
    before_seq: Option<i64>,
    #[serde(default)]
    after_seq: Option<i64>,
    #[serde(default)]
    after_change: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendStatusQuery {
    room_id: SnowflakeId,
    client_msg_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamReadQuery {
    #[serde(default)]
    start_index: Option<u64>,
    #[serde(default)]
    limit: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncQuery {
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DisbandRoomQuery {
    expected_acl_version: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveMemberQuery {
    expected_epoch: i64,
}

#[derive(Deserialize)]
struct InternalUpdateReadInput {
    user_id: SnowflakeId,
    last_read_seq: i64,
}

#[derive(Deserialize)]
struct InternalSendMessageInput {
    user_id: SnowflakeId,
    client_msg_id: String,
    content_type: String,
    content: String,
    #[serde(default)]
    metadata: MessageSendMetadata,
    #[serde(default)]
    sender_platform: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MuteMemberInput {
    #[serde(default, deserialize_with = "deserialize_muted_until")]
    muted_until: Option<Option<DateTime<Utc>>>,
    expected_epoch: i64,
}

fn deserialize_muted_until<'de, D>(
    deserializer: D,
) -> Result<Option<Option<DateTime<Utc>>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Some(Option::<DateTime<Utc>>::deserialize(deserializer)?))
}

async fn list_conversations(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<ConversationListQuery>, QueryRejection>,
) -> Result<Json<conversations::ConversationListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        conversations::list_conversations(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            query.kind,
            query.pinned,
            query.notify,
            query.cursor,
            query.limit,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn list_all_conversations(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<ConversationFilterQuery>, QueryRejection>,
) -> Result<Json<conversations::ConversationAllResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        conversations::all_conversations(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            query.kind,
            query.pinned,
            query.notify,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn list_conversation_ids(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<ConversationFilterQuery>, QueryRejection>,
) -> Result<Json<conversations::ConversationIdsResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        conversations::conversation_ids(
            &state.pool,
            auth.user_id,
            query.kind,
            query.pinned,
            query.notify,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn list_conversation_changes(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<ConversationChangesQuery>, QueryRejection>,
) -> Result<Json<conversations::ConversationChangesResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        conversations::conversation_changes(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            query.cursor,
            query.limit,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn get_conversation(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
) -> Result<Json<conversations::ConversationView>, ApiError> {
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        conversations::get_conversation(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            room_id,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn patch_conversation(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<conversations::ConversationSettingsInput>, JsonRejection>,
) -> Result<Json<conversations::ConversationView>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        conversations::update_conversation_settings(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            room_id,
            input,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn clear_conversation(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
) -> Result<Json<conversations::ConversationView>, ApiError> {
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        conversations::clear_conversation(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            room_id,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn hide_conversation(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
) -> Result<Json<conversations::ConversationView>, ApiError> {
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        conversations::hide_conversation(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            room_id,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn clear_all_conversations(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
) -> Result<Json<conversations::ConversationClearAllResponse>, ApiError> {
    Ok(Json(
        conversations::clear_all_conversations(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn batch_update_conversations(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<BatchUpdateRequest>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let input = parse_json(payload)?;
    if input.updates.is_empty() || input.updates.len() > 100 {
        return Err(ApiError::invalid_request());
    }
    let mut seen = HashSet::with_capacity(input.updates.len());
    let mut updates = Vec::with_capacity(input.updates.len());
    for raw in input.updates {
        let mut object = match raw {
            Value::Object(object) => object,
            _ => return Err(ApiError::invalid_request()),
        };
        let room_id_value = object
            .remove("room_id")
            .ok_or_else(ApiError::invalid_request)?;
        let room_id: SnowflakeId =
            serde_json::from_value(room_id_value).map_err(|_| ApiError::invalid_request())?;
        if !seen.insert(room_id) {
            return Err(ApiError::invalid_request());
        }
        let settings: conversations::ConversationSettingsInput =
            serde_json::from_value(Value::Object(object))
                .map_err(|_| ApiError::invalid_request())?;
        updates.push(conversations::BatchConversationUpdate { room_id, settings });
    }
    let outcomes = conversations::batch_update_conversations(
        &state.pool,
        state.message.store.as_ref(),
        auth.user_id,
        updates,
    )
    .await
    .map_err(ApiError::from)?;
    let items = outcomes
        .into_iter()
        .map(|outcome| match outcome.result {
            Ok(conversation) => json!({
                "room_id": outcome.room_id,
                "ok": true,
                "conversation": conversation
            }),
            Err(error) => {
                let api = ApiError::from(error);
                json!({
                    "room_id": outcome.room_id,
                    "ok": false,
                    "error": {
                        "code": api.code,
                        "message": api.message
                    }
                })
            }
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({ "items": items })))
}

async fn messages_by_seqs(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<MessageBySeqInput>, JsonRejection>,
) -> Result<Json<service::MessageBySeqResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        service::messages_by_seqs(&state.pool, auth.user_id, input.room_id, input.seqs)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn message_send_status(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<SendStatusQuery>, QueryRejection>,
) -> Result<Json<message_status::MessageSendStatusView>, ApiError> {
    let query = parse_query(query)?;
    if !service::valid_client_msg_id(&query.client_msg_id) {
        return Err(ApiError::invalid_request());
    }
    Ok(Json(
        message_status::send_status(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            query.room_id,
            &query.client_msg_id,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn message_server_time(
    Extension(_auth): Extension<AuthenticatedUser>,
    query: RawQuery,
) -> Result<Json<message_status::MessageServerTimeView>, ApiError> {
    require_empty_query(query)?;
    Ok(Json(message_status::server_time()))
}

async fn append_message_stream(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(message_id): Path<String>,
    payload: Result<Json<message_stream::StreamAppendInput>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let message_id = parse_id(&message_id)?;
    let input = parse_json(payload)?;
    message_stream::append_stream(
        &state.pool,
        state.message.store.as_ref(),
        state.message.publisher.as_ref(),
        &state.id_generator,
        auth.user_id,
        message_id,
        &input,
    )
    .await
    .map_err(ApiError::from)?;
    Ok(Json(json!({})))
}

async fn get_message_stream(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(message_id): Path<String>,
    query: Result<Query<StreamReadQuery>, QueryRejection>,
) -> Result<Json<message_stream::StreamReadView>, ApiError> {
    let message_id = parse_id(&message_id)?;
    let query = parse_query(query)?;
    Ok(Json(
        message_stream::read_stream(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            message_id,
            query.start_index,
            query.limit,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn room_message_max_seq(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
) -> Result<Json<conversations::RoomMessageMaxSeqResponse>, ApiError> {
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        conversations::room_message_max_seq(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            room_id,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn set_conversation_read(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<ConversationReadInput>, JsonRejection>,
) -> Result<Json<conversations::ConversationReadState>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    let target = match (
        input.target.as_str(),
        input.last_read_seq,
        input.message_ids,
    ) {
        ("all", None, None) => conversations::ConversationReadTarget::All,
        ("sequence", Some(last_read_seq), None) => {
            conversations::ConversationReadTarget::Sequence(last_read_seq)
        }
        ("messages", None, Some(message_ids)) => {
            conversations::ConversationReadTarget::Messages(message_ids)
        }
        _ => return Err(ApiError::invalid_request()),
    };
    Ok(Json(
        conversations::advance_conversation_read(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            room_id,
            target,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn get_conversation_read_state(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
) -> Result<Json<conversations::ConversationReadState>, ApiError> {
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        conversations::conversation_read_state(
            &state.pool,
            state.message.store.as_ref(),
            auth.user_id,
            room_id,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn update_all_conversations(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<UpdateAllConversationsInput>, JsonRejection>,
) -> Result<Json<conversations::ConversationUpdateAllResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        conversations::update_all_conversation_ex(&state.pool, auth.user_id, input.ex)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn internal_owner_conversations(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    query: Result<Query<ConversationListQuery>, QueryRejection>,
) -> Result<Json<conversations::ConversationListResponse>, ApiError> {
    let user_id = parse_id(&user_id)?;
    let query = parse_query(query)?;
    Ok(Json(
        conversations::owner_conversations(
            &state.pool,
            state.message.store.as_ref(),
            user_id,
            query.kind,
            query.pinned,
            query.notify,
            query.cursor,
            query.limit,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn internal_owner_conversation_ids(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    query: Result<Query<ConversationFilterQuery>, QueryRejection>,
) -> Result<Json<conversations::ConversationIdsResponse>, ApiError> {
    let user_id = parse_id(&user_id)?;
    let query = parse_query(query)?;
    Ok(Json(
        conversations::owner_conversation_ids(
            &state.pool,
            user_id,
            query.kind,
            query.pinned,
            query.notify,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn create_room(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<service::CreateRoomInput>, JsonRejection>,
) -> Result<(StatusCode, Json<service::RoomDetail>), ApiError> {
    let input = parse_json(payload)?;
    let result = service::create_room(
        &state.pool,
        &state.identity,
        &state.files,
        &state.id_generator,
        state.message.store.as_ref(),
        auth.user_id,
        input,
    )
    .await
    .map_err(ApiError::from)?;
    Ok((
        if result.created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(result.room),
    ))
}

async fn list_rooms(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<RoomListQuery>, QueryRejection>,
) -> Result<Json<service::RoomListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        service::list_rooms(
            &state.pool,
            auth.user_id,
            query.kind,
            query.cursor,
            query.limit,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn list_group_ids(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: RawQuery,
) -> Result<Json<service::GroupIdListResponse>, ApiError> {
    require_empty_query(query)?;
    Ok(Json(
        service::list_group_ids(&state.pool, auth.user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_group_changes(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<GroupChangesQuery>, QueryRejection>,
) -> Result<Json<service::GroupChangeListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        service::list_group_changes(&state.pool, auth.user_id, query.cursor, query.limit)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn get_room(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
) -> Result<Json<service::RoomDetail>, ApiError> {
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        service::get_room(&state.pool, auth.user_id, room_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_members(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: Result<Query<MemberListQuery>, QueryRejection>,
) -> Result<Json<service::MemberListResponse>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let query = parse_query(query)?;
    Ok(Json(
        service::list_members(
            &state.pool,
            auth.user_id,
            room_id,
            query.role,
            query.cursor,
            query.limit,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn get_room_member(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path((room_id, user_id)): Path<(String, String)>,
    query: RawQuery,
) -> Result<Json<service::RoomMemberView>, ApiError> {
    require_empty_query(query)?;
    let room_id = parse_id(&room_id)?;
    let target = parse_id(&user_id)?;
    Ok(Json(
        service::get_room_member(&state.pool, auth.user_id, room_id, target)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_members_batch(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: RawQuery,
    payload: Result<Json<service::MemberBatchInput>, JsonRejection>,
) -> Result<Json<service::MemberBatchResponse>, ApiError> {
    require_empty_query(query)?;
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        service::list_members_batch(&state.pool, auth.user_id, room_id, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_member_ids(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: RawQuery,
) -> Result<Json<service::MemberIdListResponse>, ApiError> {
    require_empty_query(query)?;
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        service::list_member_ids(&state.pool, auth.user_id, room_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_member_changes(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: Result<Query<MemberChangesQuery>, QueryRejection>,
) -> Result<Json<service::MemberChangeListResponse>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let query = parse_query(query)?;
    Ok(Json(
        service::list_member_changes(
            &state.pool,
            auth.user_id,
            room_id,
            query.cursor,
            query.limit,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn list_members_changes_batch(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: RawQuery,
    payload: Result<Json<service::MemberChangesQueryInput>, JsonRejection>,
) -> Result<Json<service::GroupMemberChangesResponse>, ApiError> {
    require_empty_query(query)?;
    let input = parse_json(payload)?;
    Ok(Json(
        service::list_members_changes_batch(&state.pool, auth.user_id, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn update_member_profile(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path((room_id, user_id)): Path<(String, String)>,
    query: RawQuery,
    payload: Result<Json<service::MemberProfileInput>, JsonRejection>,
) -> Result<Json<service::RoomMemberView>, ApiError> {
    require_empty_query(query)?;
    let room_id = parse_id(&room_id)?;
    let target = parse_id(&user_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        service::update_member_profile(&state.pool, auth.user_id, room_id, target, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn send_group_friend_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path((room_id, user_id)): Path<(String, String)>,
    payload: Result<Json<service::GroupFriendRequestInput>, JsonRejection>,
) -> Result<(StatusCode, Json<contacts::SendFriendRequestResponse>), ApiError> {
    let room_id = parse_id(&room_id)?;
    let target = parse_id(&user_id)?;
    let input = parse_json(payload)?;
    let result = service::send_group_friend_request(
        &state.pool,
        &state.id_generator,
        auth.user_id,
        room_id,
        target,
        input.message,
    )
    .await
    .map_err(ApiError::from)?;
    Ok((
        if result.created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(result.response),
    ))
}

async fn get_group_summary(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: RawQuery,
) -> Result<Json<service::GroupSummary>, ApiError> {
    require_empty_query(query)?;
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        service::get_group_summary(&state.pool, auth.user_id, room_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn add_member(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<service::AddMemberInput>, JsonRejection>,
) -> Result<(StatusCode, Json<service::AddMemberResponse>), ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    let response = service::add_member(
        &state.pool,
        &state.identity,
        &state.id_generator,
        state.message.store.as_ref(),
        auth.user_id,
        room_id,
        input.user_id,
    )
    .await
    .map_err(ApiError::from)?;
    let status = match &response {
        service::AddMemberResponse::Member(_) => StatusCode::CREATED,
        service::AddMemberResponse::Pending(_) => StatusCode::ACCEPTED,
    };
    Ok((status, Json(response)))
}

async fn remove_member(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path((room_id, user_id)): Path<(String, String)>,
    query: Result<Query<RemoveMemberQuery>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    let room_id = parse_id(&room_id)?;
    let target = parse_id(&user_id)?;
    let query = parse_query(query)?;
    service::remove_member(
        &state.pool,
        &state.id_generator,
        auth.user_id,
        room_id,
        target,
        query.expected_epoch,
    )
    .await
    .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn mute_member(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path((room_id, user_id)): Path<(String, String)>,
    payload: Result<Json<MuteMemberInput>, JsonRejection>,
) -> Result<Json<service::RoomMemberView>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let target = parse_id(&user_id)?;
    let input = parse_json(payload)?;
    let Some(muted_until) = input.muted_until else {
        return Err(ApiError::invalid_request());
    };
    let member = service::mute_member(
        &state.pool,
        auth.user_id,
        room_id,
        target,
        muted_until,
        input.expected_epoch,
    )
    .await
    .map_err(ApiError::from)?;
    Ok(Json(member))
}

async fn update_room_profile(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<service::UpdateRoomProfileInput>, JsonRejection>,
) -> Result<Json<service::RoomDetail>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        service::update_room_profile(
            &state.pool,
            &state.id_generator,
            &state.files,
            auth.user_id,
            room_id,
            input,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn disband_room(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: Result<Query<DisbandRoomQuery>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    let room_id = parse_id(&room_id)?;
    let query = parse_query(query)?;
    service::disband_room(
        &state.pool,
        &state.id_generator,
        auth.user_id,
        room_id,
        query.expected_acl_version,
    )
    .await
    .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_group_join_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: RawQuery,
    body: Bytes,
) -> Result<(StatusCode, Json<service::GroupJoinResponse>), ApiError> {
    require_empty_query(query)?;
    let room_id = parse_id(&room_id)?;
    let input = parse_optional_json::<service::GroupJoinRequestInput>(body)?;
    let result = service::create_group_join_request(
        &state.pool,
        &state.id_generator,
        auth.user_id,
        room_id,
        input,
    )
    .await
    .map_err(ApiError::from)?;
    Ok((
        if result.created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(result.response),
    ))
}

async fn accept_group_join_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(request_id): Path<String>,
    query: RawQuery,
    body: Bytes,
) -> Result<Json<service::GroupJoinResponse>, ApiError> {
    require_empty_query(query)?;
    let request_id = parse_id(&request_id)?;
    let input = parse_optional_json::<service::GroupJoinDecisionInput>(body)?;
    Ok(Json(
        service::accept_group_join_request(
            &state.pool,
            &state.id_generator,
            auth.user_id,
            request_id,
            input,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn reject_group_join_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(request_id): Path<String>,
    query: RawQuery,
    body: Bytes,
) -> Result<Json<service::GroupJoinResponse>, ApiError> {
    require_empty_query(query)?;
    let request_id = parse_id(&request_id)?;
    let input = parse_optional_json::<service::GroupJoinDecisionInput>(body)?;
    Ok(Json(
        service::reject_group_join_request(&state.pool, auth.user_id, request_id, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_group_join_requests(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<service::GroupJoinRequestListQuery>, QueryRejection>,
) -> Result<Json<service::GroupJoinRequestListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        service::list_group_join_requests(&state.pool, auth.user_id, query)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn group_join_request_count(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: RawQuery,
) -> Result<Json<service::GroupJoinRequestCountResponse>, ApiError> {
    require_empty_query(query)?;
    Ok(Json(
        service::count_incoming_group_join_requests(&state.pool, auth.user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_room_group_join_requests(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: Result<Query<service::GroupRoomJoinRequestQuery>, QueryRejection>,
) -> Result<Json<service::GroupJoinRequestListResponse>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let query = parse_query(query)?;
    Ok(Json(
        service::list_room_group_join_requests(&state.pool, auth.user_id, room_id, query)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn get_room_group_join_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path((room_id, user_id)): Path<(String, String)>,
    query: RawQuery,
) -> Result<Json<service::GroupJoinRequestView>, ApiError> {
    require_empty_query(query)?;
    let room_id = parse_id(&room_id)?;
    let target_user = parse_id(&user_id)?;
    Ok(Json(
        service::get_room_group_join_request(&state.pool, auth.user_id, room_id, target_user)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn change_member_role(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path((room_id, user_id)): Path<(String, String)>,
    payload: Result<Json<service::RoleChangeInput>, JsonRejection>,
) -> Result<Json<service::RoomMemberView>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let target = parse_id(&user_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        service::change_member_role(
            &state.pool,
            auth.user_id,
            room_id,
            target,
            &input.role,
            input.expected_epoch,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn transfer_owner(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<service::TransferOwnerInput>, JsonRejection>,
) -> Result<Json<service::RoomDetail>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        service::transfer_owner(
            &state.pool,
            auth.user_id,
            room_id,
            input.target_user_id,
            input.expected_acl_version,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn set_mute_all(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<service::MuteAllInput>, JsonRejection>,
) -> Result<Json<service::RoomDetail>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        service::set_mute_all(
            &state.pool,
            auth.user_id,
            room_id,
            input.mute_all,
            input.expected_acl_version,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn list_friends(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<contacts::FriendListQuery>, QueryRejection>,
) -> Result<Json<contacts::FriendListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        contacts::list_friends(&state.pool, auth.user_id, query)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_friend_ids(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: RawQuery,
) -> Result<Json<contacts::FriendIdListResponse>, ApiError> {
    require_empty_query(query)?;
    Ok(Json(
        contacts::list_friend_ids(&state.pool, auth.user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_friend_changes(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<contacts::FriendChangeListQuery>, QueryRejection>,
) -> Result<Json<contacts::FriendChangeListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        contacts::list_friend_changes(&state.pool, auth.user_id, query)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_blocks(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<contacts::BlockListQuery>, QueryRejection>,
) -> Result<Json<contacts::BlockListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        contacts::list_blocks(&state.pool, auth.user_id, query)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_block_ids(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: RawQuery,
) -> Result<Json<contacts::BlockIdListResponse>, ApiError> {
    require_empty_query(query)?;
    Ok(Json(
        contacts::list_block_ids(&state.pool, auth.user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_block_changes(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<contacts::BlockChangeListQuery>, QueryRejection>,
) -> Result<Json<contacts::BlockChangeListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        contacts::list_block_changes(&state.pool, auth.user_id, query)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn get_block(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(user_id): Path<String>,
    query: RawQuery,
) -> Result<Json<contacts::BlockView>, ApiError> {
    let user_id = parse_id(&user_id)?;
    require_empty_query(query)?;
    Ok(Json(
        contacts::get_block(&state.pool, auth.user_id, user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn get_friend(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(user_id): Path<String>,
    query: RawQuery,
) -> Result<Json<contacts::FriendView>, ApiError> {
    let user_id = parse_id(&user_id)?;
    require_empty_query(query)?;
    Ok(Json(
        contacts::get_friend(&state.pool, auth.user_id, user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn is_friend(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(user_id): Path<String>,
    query: RawQuery,
) -> Result<Json<contacts::IsFriendResponse>, ApiError> {
    let user_id = parse_id(&user_id)?;
    require_empty_query(query)?;
    Ok(Json(
        contacts::is_friend(&state.pool, auth.user_id, user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn import_contacts(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: RawQuery,
    payload: Result<Json<contacts::ContactImportInput>, JsonRejection>,
) -> Result<Json<contacts::ContactBatchResponse>, ApiError> {
    require_empty_query(query)?;
    let input = parse_json(payload)?;
    Ok(Json(
        contacts::import_friends(&state.pool, &state.identity, auth.user_id, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn update_contact_remarks(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: RawQuery,
    payload: Result<Json<contacts::ContactBatchRemarkInput>, JsonRejection>,
) -> Result<Json<contacts::ContactBatchResponse>, ApiError> {
    require_empty_query(query)?;
    let input = parse_json(payload)?;
    Ok(Json(
        contacts::update_contact_remarks(&state.pool, auth.user_id, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_friend_requests(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: Result<Query<contacts::FriendRequestListQuery>, QueryRejection>,
) -> Result<Json<contacts::FriendRequestListResponse>, ApiError> {
    let query = parse_query(query)?;
    Ok(Json(
        contacts::list_friend_requests(&state.pool, auth.user_id, query)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn friend_request_count(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    query: RawQuery,
) -> Result<Json<contacts::IncomingPendingCountResponse>, ApiError> {
    require_empty_query(query)?;
    Ok(Json(
        contacts::count_incoming_pending_requests(&state.pool, auth.user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn get_friend_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(request_id): Path<String>,
    query: RawQuery,
) -> Result<Json<contacts::FriendRequestResponse>, ApiError> {
    let request_id = parse_id(&request_id)?;
    require_empty_query(query)?;
    Ok(Json(
        contacts::get_friend_request(&state.pool, auth.user_id, request_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn send_friend_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<contacts::SendFriendRequestInput>, JsonRejection>,
) -> Result<(StatusCode, Json<contacts::SendFriendRequestResponse>), ApiError> {
    let input = parse_json(payload)?;
    let result = contacts::send_friend_request(
        &state.pool,
        &state.identity,
        &state.id_generator,
        auth.user_id,
        input,
    )
    .await
    .map_err(ApiError::from)?;
    Ok((
        if result.created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(result.response),
    ))
}

async fn accept_friend_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(request_id): Path<String>,
) -> Result<Json<contacts::AcceptFriendRequestResponse>, ApiError> {
    let request_id = parse_id(&request_id)?;
    Ok(Json(
        contacts::respond_friend_request(
            &state.pool,
            auth.user_id,
            request_id,
            RequestAction::Accept,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn reject_friend_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(request_id): Path<String>,
) -> Result<Json<contacts::FriendRequestResponse>, ApiError> {
    let request_id = parse_id(&request_id)?;
    let result = contacts::respond_friend_request(
        &state.pool,
        auth.user_id,
        request_id,
        RequestAction::Reject,
    )
    .await
    .map_err(ApiError::from)?;
    Ok(Json(contacts::FriendRequestResponse {
        request: result.request,
    }))
}

async fn cancel_friend_request(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(request_id): Path<String>,
) -> Result<Json<contacts::FriendRequestResponse>, ApiError> {
    let request_id = parse_id(&request_id)?;
    let result = contacts::respond_friend_request(
        &state.pool,
        auth.user_id,
        request_id,
        RequestAction::Cancel,
    )
    .await
    .map_err(ApiError::from)?;
    Ok(Json(contacts::FriendRequestResponse {
        request: result.request,
    }))
}

async fn set_contact_remark(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(user_id): Path<String>,
    payload: Result<Json<contacts::RemarkInput>, JsonRejection>,
) -> Result<Json<contacts::RemarkResponse>, ApiError> {
    let user_id = parse_id(&user_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        contacts::set_remark(&state.pool, auth.user_id, user_id, input.remark)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn remove_friend(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(user_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let user_id = parse_id(&user_id)?;
    contacts::remove_friend(&state.pool, auth.user_id, user_id)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn block_user(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(user_id): Path<String>,
    query: RawQuery,
) -> Result<StatusCode, ApiError> {
    let user_id = parse_id(&user_id)?;
    require_empty_query(query)?;
    contacts::block_user(&state.pool, &state.identity, auth.user_id, user_id)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unblock_user(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(user_id): Path<String>,
    query: RawQuery,
) -> Result<StatusCode, ApiError> {
    let user_id = parse_id(&user_id)?;
    require_empty_query(query)?;
    contacts::unblock_user(&state.pool, auth.user_id, user_id)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send_message(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<service::SendMessageInput>, JsonRejection>,
) -> Result<Json<service::AcceptedAck>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        message_accept::accept_message(
            &state.pool,
            &state.id_generator,
            &state.files,
            state.message.as_ref(),
            message_accept::MessageSender {
                id: auth.user_id,
                platform: &auth.platform,
            },
            room_id,
            &input,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn list_messages(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: Result<Query<MessageHistoryQuery>, QueryRejection>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let query = parse_query(query)?;
    let identity = SyncIdentity::from_authenticated(&auth);
    let value = if let Some(after_change) = query.after_change {
        if query.before_seq.is_some() || query.after_seq.is_some() {
            return Err(ApiError::invalid_request());
        }
        serde_json::to_value(
            service::list_after_change(
                &state.pool,
                state.sync_tokens.as_ref(),
                &identity,
                room_id,
                &after_change,
                query.limit,
            )
            .await
            .map_err(ApiError::from)?,
        )
        .map_err(|_| ApiError::internal())?
    } else {
        serde_json::to_value(
            service::list_messages(
                &state.pool,
                state.sync_tokens.as_ref(),
                &identity,
                state.message.store.as_ref(),
                room_id,
                query.before_seq,
                query.after_seq,
                query.limit,
            )
            .await
            .map_err(ApiError::from)?,
        )
        .map_err(|_| ApiError::internal())?
    };
    Ok(Json(value))
}

async fn search_messages(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<message_search_query::MessageSearchInput>, JsonRejection>,
) -> Result<Json<message_search_query::MessageSearchResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        message_search_query::search_messages(&state.pool, auth.user_id, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn recall_message(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path((room_id, message_id)): Path<(String, String)>,
) -> Result<Json<service::MessageView>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let message_id = parse_id(&message_id)?;
    Ok(Json(
        service::recall_message(
            &state.pool,
            &state.id_generator,
            state.message.store.as_ref(),
            state.message.publisher.as_ref(),
            auth.user_id,
            room_id,
            message_id,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn internal_sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<SyncQuery>, QueryRejection>,
) -> Result<Json<sync::SyncResponse>, ApiError> {
    let query = parse_query(query)?;
    let identity = internal_identity(&headers)?;
    Ok(Json(
        sync::sync(
            &state.pool,
            state.sync_tokens.as_ref(),
            &identity,
            query.since,
            query.limit,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn internal_send_message(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    payload: Result<Json<InternalSendMessageInput>, JsonRejection>,
) -> Result<Json<service::AcceptedAck>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    let user_id = input.user_id;
    let sender_platform = input
        .sender_platform
        .unwrap_or_else(|| "unknown".to_owned());
    let send_input = service::SendMessageInput {
        client_msg_id: input.client_msg_id,
        content_type: input.content_type,
        content: input.content,
        metadata: input.metadata,
    };
    Ok(Json(
        message_accept::accept_message(
            &state.pool,
            &state.id_generator,
            &state.files,
            state.message.as_ref(),
            message_accept::MessageSender {
                id: user_id,
                platform: &sender_platform,
            },
            room_id,
            &send_input,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn internal_update_read(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    payload: Result<Json<InternalUpdateReadInput>, JsonRejection>,
) -> Result<Json<service::ReadResponse>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    let read_state = conversations::advance_conversation_read(
        &state.pool,
        state.message.store.as_ref(),
        input.user_id,
        room_id,
        conversations::ConversationReadTarget::Sequence(input.last_read_seq),
    )
    .await
    .map_err(ApiError::from)?;
    Ok(Json(service::ReadResponse {
        room_id,
        last_read_seq: read_state.last_read_seq,
    }))
}

async fn internal_membership_snapshot(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
) -> Result<Json<service::MembershipSnapshot>, ApiError> {
    let room_id = parse_id(&room_id)?;
    Ok(Json(
        service::membership_snapshot(&state.pool, room_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn issue_file_grants(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<FileGrantsInput>, JsonRejection>,
) -> Result<Json<file_refs::FileGrantsResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        file_refs::issue_file_grants(
            &state.pool,
            &state.file_grants,
            state.message.store.as_ref(),
            auth.user_id,
            auth.session_id,
            input,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn internal_verify_file_references(
    State(state): State<AppState>,
    Extension(_caller): Extension<FilesCaller>,
    payload: Result<Json<file_refs::VerifyInput>, JsonRejection>,
) -> Result<Json<file_refs::VerifyResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        file_refs::verify_file_references(&state.pool, state.message.store.as_ref(), input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn add_sticker_favorite(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<stickers::AddStickerFavoriteInput>, JsonRejection>,
) -> Result<Json<stickers::StickerFavoriteResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        stickers::add_sticker_favorite(
            &state.pool,
            &state.id_generator,
            &state.files,
            state.message.store.as_ref(),
            auth.user_id,
            input,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn remove_sticker_favorite(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(file_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let file_id = parse_id(&file_id)?;
    stickers::remove_sticker_favorite(&state.pool, &state.id_generator, auth.user_id, file_id)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn internal_friend_snapshot(
    State(state): State<AppState>,
    Extension(_caller): Extension<SocialCaller>,
    payload: Result<Json<contacts::FriendSnapshotInput>, JsonRejection>,
) -> Result<Json<contacts::FriendIdListResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        contacts::list_friend_ids(&state.pool, input.user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn internal_friend_status(
    State(state): State<AppState>,
    Extension(_caller): Extension<SocialCaller>,
    payload: Result<Json<contacts::FriendStatusInput>, JsonRejection>,
) -> Result<Json<contacts::FriendStatusResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        contacts::friend_status_batch(&state.pool, input.user_id, &input.target_user_ids)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn internal_push_eligibility(
    State(state): State<AppState>,
    Extension(_caller): Extension<NotificationsCaller>,
    payload: Result<Json<PushEligibilityRequest>, JsonRejection>,
) -> Result<Json<PushEligibilityResponse>, ApiError> {
    let request = parse_json(payload)?;
    if !push_eligibility::validate_request(&request) {
        return Err(ApiError::invalid_request());
    }
    let items = push_eligibility::push_eligibility(
        &state.pool,
        state.message.store.as_ref(),
        &request.items,
    )
    .await
    .map_err(|_| ApiError::dependency_unavailable())?;
    Ok(Json(PushEligibilityResponse { items }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_unavailable_maps_to_the_contract_error() {
        let error = ApiError::from(ServiceError::SearchUnavailable);
        assert_eq!(error.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(error.code, "search_unavailable");
    }
}
