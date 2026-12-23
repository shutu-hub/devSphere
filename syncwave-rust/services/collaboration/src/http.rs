use crate::{
    config::{CollaborationConfig, CollaborationSettings},
    contacts::{self, RequestAction},
    content::{business_notification_content, validate_message_content},
    conversations,
    error::ApiError,
    file_refs::{self, FileGrantsInput},
    files::{FileGrantSigner, FilesClient},
    identity::{AuthenticatedUser, IdentityCallError, IdentityClient},
    message_accept::{self, MessageRuntime},
    message_metadata::MessageSendMetadata,
    message_options::{MessageOptions, NotificationPolicy, NotificationReliability},
    message_search_query, message_status, message_stream,
    push_eligibility::{
        self, FanoutCandidatesRequest, FanoutCandidatesResponse, PushEligibilityRequest,
        PushEligibilityResponse,
    },
    rtc::{
        self, LeaseCheckError, LeaseChecksRequest, LeaseChecksResponse, MediaAuthorization,
        MediaAuthorizationError, MediaNodeCredentials, MediaTokenIssuer,
    },
    rtc_commands::{self, CallAction, CallReceipt, SeatCommand, StartCall},
    rtc_commands::group::{self as rtc_group, CallParticipants, GroupCallChange, InviteCallMembers, RemoveCallMember},
    rtc_media_events::{self, WebhookKeys},
    rtc_media_reconcile::MediaReconciler,
    rtc_reads::{self, CallPage, CallPageQuery},
    service::{self, ServiceError},
    stickers,
    sync::{self, SyncIdentity, SyncTokenCodec},
};
use axum::{
    body::Bytes,
    extract::{
        rejection::{JsonRejection, QueryRejection},
        DefaultBodyLimit, Extension, MatchedPath, Path, Query, RawQuery, Request, State,
    },
    http::{
        header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE},
        HeaderMap, HeaderValue, Method, StatusCode,
    },
    middleware::{self, Next},
    response::Response,
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use syncwave_platform::{
    health::Dependencies,
    id::{IdGenerator, IdNamespace, SnowflakeId},
    rtc_delivery::{CallScope, CallView, DeliveryProjection, DeliveryRequest},
    SafeError,
};

const BODY_LIMIT_BYTES: usize = 512 * 1024;
const BATCH_BODY_LIMIT_BYTES: usize = 8 * 1024 * 1024;
const MAX_BATCH_ITEMS: usize = 100;

#[derive(Clone)]
pub(crate) struct AppState {
    pool: sqlx::PgPool,
    identity: IdentityClient,
    realtime_service_token: String,
    files_caller_token: String,
    social_caller_token: String,
    notifications_caller_token: String,
    rtc_media_nodes: MediaNodeCredentials,
    rtc_issuer: Option<Arc<MediaTokenIssuer>>,
    rtc_webhooks: WebhookKeys,
    rtc_reconciler: Option<MediaReconciler>,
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
            rtc_media_nodes: settings.rtc_media_nodes,
            rtc_issuer: settings.rtc_issuer,
            rtc_webhooks: settings.rtc_webhooks,
            rtc_reconciler: settings.rtc_reconciler,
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

    pub(crate) fn spawn_call_expiry_worker(
        &self,
        stop: tokio_util::sync::CancellationToken,
        metrics: Arc<syncwave_platform::telemetry::Metrics>,
    ) -> tokio::task::JoinHandle<()> {
        let pool = self.pool.clone();
        let ids = self.id_generator.clone();
        let identity = self.identity.clone();
        let reconciler = self.rtc_reconciler.clone();
        let issuer = self.rtc_issuer.clone();
        let files = self.files.clone();
        let message = self.message.clone();
        tokio::spawn(async move {
            let expiry = rtc_commands::expire_calls(pool.clone(), &ids, stop.clone());
            let summary = crate::rtc_call_summary::run(&pool, &ids, &files, &message, stop.clone());
            if let Some(reconciler) = reconciler {
                tokio::join!(expiry, summary, reconciler.run(&pool, &ids, &identity, issuer.as_deref(), &metrics, stop));
            } else {
                tokio::join!(expiry, summary);
            }
        })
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
        .route(
            "/v1/messages/batch-send",
            post(batch_send_messages).layer(DefaultBodyLimit::max(BATCH_BODY_LIMIT_BYTES)),
        )
        .route(
            "/v1/messages/business-notification",
            post(send_business_notification),
        )
        .route(
            "/v1/admin/messages/physical-delete",
            post(physical_delete_messages),
        )
        .route(
            "/v1/admin/messages/physical-delete-by-seq",
            post(physical_delete_messages_by_seq),
        )
        .route("/v1/messages/{message_id}/stream", get(get_message_stream))
        .route(
            "/v1/messages/{message_id}/stream/append",
            post(append_message_stream),
        )
        .route("/v1/rooms", get(list_rooms).post(create_room))
        .route(
            "/v1/rooms/{room_id}/calls",
            get(list_rtc_call_history).post(start_rtc_call),
        )
        .route("/v1/calls/active", get(list_active_rtc_calls))
        .route("/v1/calls/{call_id}", get(get_rtc_call))
        .route("/v1/calls/{call_id}/participants", get(list_rtc_participants))
        .route("/v1/calls/{call_id}/invite", post(invite_rtc_members))
        .route("/v1/calls/{call_id}/remove", post(remove_rtc_member))
        .route(
            "/v1/calls/{call_id}/accept",
            post(act_on_rtc_call).layer(Extension(CallAction::Accept)),
        )
        .route(
            "/v1/calls/{call_id}/decline",
            post(act_on_rtc_call).layer(Extension(CallAction::Decline)),
        )
        .route(
            "/v1/calls/{call_id}/cancel",
            post(act_on_rtc_call).layer(Extension(CallAction::Cancel)),
        )
        .route(
            "/v1/calls/{call_id}/leave",
            post(act_on_rtc_call).layer(Extension(CallAction::Leave)),
        )
        .route(
            "/v1/calls/{call_id}/end",
            post(act_on_rtc_call).layer(Extension(CallAction::End)),
        )
        .route(
            "/v1/calls/{call_id}/media-authorization",
            post(issue_rtc_media_authorization),
        )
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
            "/v1/rooms/{room_id}/messages/delete",
            post(delete_messages_for_user),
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
        .route("/internal/v1/rtc/calls/{call_id}/audience", post(internal_rtc_audience))
        .route("/internal/v1/rtc/calls/{call_id}/delivery", post(internal_rtc_delivery))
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
        .route(
            "/internal/v1/users/{user_id}/conversations/pinned-ids",
            get(internal_owner_pinned_conversation_ids),
        )
        .route(
            "/internal/v1/users/{user_id}/conversations/not-notify-ids",
            get(internal_owner_not_notify_conversation_ids),
        )
        .route(
            "/internal/v1/conversations/offline-push-candidates",
            post(internal_offline_push_candidates),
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
            "/internal/v1/notifications/fanout-candidates",
            post(internal_fanout_candidates),
        )
        .route(
            "/internal/v1/notifications/push-eligibility",
            post(internal_push_eligibility),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            notifications_internal_auth,
        ))
        .with_state(state.clone());
    let rtc_internal = Router::new()
        .route(
            "/internal/v1/rtc/lease-checks",
            post(internal_rtc_lease_checks).layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route(
            "/internal/v1/rtc/media-events",
            post(internal_rtc_media_events).layer(DefaultBodyLimit::max(rtc_media_events::BODY_LIMIT)),
        )
        .with_state(state);
    Router::new()
        .merge(external)
        .merge(realtime_internal)
        .merge(files_internal)
        .merge(social_internal)
        .merge(notifications_internal)
        .merge(rtc_internal)
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
}

async fn internal_rtc_lease_checks(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<LeaseChecksRequest>, JsonRejection>,
) -> Result<Json<LeaseChecksResponse>, ApiError> {
    let node = bearer_token(&headers)
        .and_then(|token| state.rtc_media_nodes.authenticate(token))
        .ok_or_else(ApiError::unauthorized)?;
    let request = parse_json(payload)?;
    rtc::check_leases(&state.pool, &state.identity, node, request)
        .await
        .map(Json)
        .map_err(|error| match error {
            LeaseCheckError::Invalid => ApiError::invalid_request(),
            LeaseCheckError::Unavailable => ApiError::dependency_unavailable(),
        })
}

async fn internal_rtc_media_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let mut authorizations = headers.get_all(AUTHORIZATION).iter();
    let token = authorizations.next().and_then(|value| value.to_str().ok())
        .filter(|_| authorizations.next().is_none())
        .ok_or_else(ApiError::unauthorized)?;
    let content_type = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
    rtc_media_events::receive(&state.pool, &state.id_generator, &state.identity, &state.rtc_webhooks, token, content_type, &body).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn internal_rtc_audience(
    State(state): State<AppState>,
    Path(call_id): Path<String>,
    payload: Result<Json<CallScope>, JsonRejection>,
) -> Result<Json<Vec<SnowflakeId>>, ApiError> {
    Ok(Json(rtc_reads::rtc_audience(&state.pool, parse_id(&call_id)?, parse_json(payload)?).await?))
}

async fn internal_rtc_delivery(
    State(state): State<AppState>,
    Path(call_id): Path<String>,
    payload: Result<Json<DeliveryRequest>, JsonRejection>,
) -> Result<Json<Vec<DeliveryProjection>>, ApiError> {
    Ok(Json(rtc_reads::rtc_delivery(&state.pool, &state.identity, parse_id(&call_id)?, parse_json(payload)?).await?))
}

async fn start_rtc_call(
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<StartCall>, JsonRejection>,
) -> Result<(StatusCode, Json<CallReceipt>), ApiError> {
    let receipt = rtc_commands::start_call(
        &state.pool,
        state.rtc_issuer.as_deref(),
        &state.id_generator,
        &actor,
        parse_id(&room_id)?,
        parse_json(payload)?,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(receipt)))
}

async fn invite_rtc_members(
    State(state): State<AppState>, Extension(actor): Extension<AuthenticatedUser>, Path(call_id): Path<String>,
    payload: Result<Json<InviteCallMembers>, JsonRejection>,
) -> Result<Json<CallReceipt>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(rtc_group::change_group_call(&state.pool, &state.id_generator, &actor, parse_id(&call_id)?,
        input.command_id, GroupCallChange::Invite { users: input.invite_user_ids }).await?))
}

async fn remove_rtc_member(
    State(state): State<AppState>, Extension(actor): Extension<AuthenticatedUser>, Path(call_id): Path<String>,
    payload: Result<Json<RemoveCallMember>, JsonRejection>,
) -> Result<Json<CallReceipt>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(rtc_group::change_group_call(&state.pool, &state.id_generator, &actor, parse_id(&call_id)?,
        input.command_id, GroupCallChange::Remove { user_id: input.user_id }).await?))
}

async fn list_rtc_participants(
    State(state): State<AppState>, Extension(actor): Extension<AuthenticatedUser>, Path(call_id): Path<String>,
) -> Result<(HeaderMap, Json<CallParticipants>), ApiError> {
    Ok(private_rtc_response(rtc_group::group_call_participants(&state.pool, &actor, parse_id(&call_id)?).await?))
}

async fn act_on_rtc_call(
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    Extension(action): Extension<CallAction>,
    Path(call_id): Path<String>,
    payload: Result<Json<SeatCommand>, JsonRejection>,
) -> Result<Json<CallReceipt>, ApiError> {
    let receipt = rtc_commands::act_on_call(
        &state.pool,
        &state.id_generator,
        &actor,
        parse_id(&call_id)?,
        action,
        parse_json(payload)?,
    )
    .await?;
    Ok(Json(receipt))
}

async fn get_rtc_call(
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    Path(call_id): Path<String>,
) -> Result<(HeaderMap, Json<CallView>), ApiError> {
    let call = rtc_reads::get_call(&state.pool, &actor, parse_id(&call_id)?)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(private_rtc_response(call))
}

async fn list_active_rtc_calls(
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    query: Result<Query<CallPageQuery>, QueryRejection>,
) -> Result<(HeaderMap, Json<CallPage>), ApiError> {
    let page = rtc_reads::page(
        &state.pool,
        &state.sync_tokens,
        &actor,
        None,
        parse_query(query)?,
    )
    .await?;
    Ok(private_rtc_response(page))
}

async fn list_rtc_call_history(
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    query: Result<Query<CallPageQuery>, QueryRejection>,
) -> Result<(HeaderMap, Json<CallPage>), ApiError> {
    let page = rtc_reads::page(
        &state.pool,
        &state.sync_tokens,
        &actor,
        Some(parse_id(&room_id)?),
        parse_query(query)?,
    )
    .await?;
    Ok(private_rtc_response(page))
}

fn private_rtc_response<T>(body: T) -> (HeaderMap, Json<T>) {
    let mut headers = HeaderMap::new();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    (headers, Json(body))
}

async fn issue_rtc_media_authorization(
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    Path(call_id): Path<String>,
    body: Bytes,
) -> Result<(HeaderMap, Json<MediaAuthorization>), ApiError> {
    let call_id = parse_id(&call_id)?;
    if !body.is_empty() {
        return Err(ApiError::invalid_request());
    }
    let issuer = state
        .rtc_issuer
        .as_deref()
        .ok_or_else(ApiError::dependency_unavailable)?;
    let authorization =
        rtc::issue_media_authorization(&state.pool, &state.identity, issuer, &actor, call_id)
            .await
            .map_err(|error| match error {
                MediaAuthorizationError::AccessExpired => ApiError::unauthorized(),
                MediaAuthorizationError::Forbidden => ApiError::forbidden(),
                MediaAuthorizationError::Unavailable => ApiError::dependency_unavailable(),
            })?;
    Ok(private_rtc_response(authorization))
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
    let started = (request.method() == Method::POST
        && request
            .extensions()
            .get::<MatchedPath>()
            .is_some_and(|path| path.as_str() == "/v1/rooms/{room_id}/messages"))
    .then(Instant::now);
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
    let authenticated = started.map(|start| start.elapsed());
    request.extensions_mut().insert(user);
    let response = next.run(request).await;
    if response.status() == StatusCode::OK {
        if let (Some(started), Some(authenticated)) = (started, authenticated) {
            record_http_message_accept(authenticated, started.elapsed());
        }
    }
    Ok(response)
}

fn record_http_message_accept(auth: Duration, total: Duration) {
    const BATCH: usize = 128;
    static SAMPLES: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
    let Ok(mut samples) = SAMPLES.lock() else {
        return;
    };
    samples.push((auth.as_micros() as u64, total.as_micros() as u64));
    if samples.len() < BATCH {
        return;
    }
    let mut batch = std::mem::take(&mut *samples);
    drop(samples);
    let percentile = (BATCH * 99).div_ceil(100) - 1;
    batch.select_nth_unstable_by_key(percentile, |&(auth, _)| auth);
    let auth_p99_us = batch[percentile].0;
    batch.select_nth_unstable_by_key(percentile, |&(_, total)| total);
    tracing::info!(
        code = "http_message_accept_timings",
        samples = BATCH,
        auth_p99_us,
        accept_p99_us = batch[percentile].1,
    );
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

async fn internal_owner_pinned_conversation_ids(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
) -> Result<Json<conversations::ConversationIdsResponse>, ApiError> {
    let user_id = parse_id(&user_id)?;
    Ok(Json(
        conversations::owner_conversation_ids(&state.pool, user_id, None, Some(true), None)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn internal_owner_not_notify_conversation_ids(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
) -> Result<Json<conversations::ConversationIdsResponse>, ApiError> {
    let user_id = parse_id(&user_id)?;
    Ok(Json(
        conversations::owner_conversation_ids(&state.pool, user_id, None, None, Some(false))
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn internal_offline_push_candidates(
    State(state): State<AppState>,
    payload: Result<Json<conversations::OfflinePushCandidatesRequest>, JsonRejection>,
) -> Result<Json<conversations::OfflinePushCandidatesResponse>, ApiError> {
    let request = parse_json(payload)?;
    conversations::validate_offline_push_candidates_request(&request)?;
    let user_ids = conversations::offline_push_candidates(&state.pool, &request)
        .await
        .map_err(|_| ApiError::dependency_unavailable())?;
    Ok(Json(conversations::OfflinePushCandidatesResponse {
        user_ids,
    }))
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchSendInput {
    items: Vec<BatchSendItem>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchSendItem {
    room_id: SnowflakeId,
    client_msg_id: String,
    content_type: String,
    content: String,
    #[serde(default)]
    metadata: MessageSendMetadata,
}

#[derive(Debug, Serialize)]
struct BatchSendErrorBody {
    code: &'static str,
    message: &'static str,
}

#[derive(Debug, Serialize)]
struct BatchSendItemResult {
    room_id: SnowflakeId,
    client_msg_id: String,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    accepted: Option<service::AcceptedAck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<BatchSendErrorBody>,
}

#[derive(Debug, Serialize)]
struct BatchSendResponse {
    items: Vec<BatchSendItemResult>,
    accepted_count: usize,
    failed_count: usize,
}

fn validate_batch_input(input: &BatchSendInput) -> Result<(), ApiError> {
    if !(1..=MAX_BATCH_ITEMS).contains(&input.items.len()) {
        return Err(ApiError::invalid_request());
    }
    let mut ids = HashSet::with_capacity(input.items.len());
    if input
        .items
        .iter()
        .any(|item| !ids.insert((item.room_id, item.client_msg_id.as_str())))
    {
        return Err(ApiError::invalid_request());
    }
    Ok(())
}

async fn batch_send_messages(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<BatchSendInput>, JsonRejection>,
) -> Result<Json<BatchSendResponse>, ApiError> {
    let input = parse_json(payload)?;
    validate_batch_input(&input)?;
    let mut results = Vec::with_capacity(input.items.len());
    let mut accepted_count = 0usize;
    let mut failed_count = 0usize;
    for item in input.items {
        let room_id = item.room_id;
        let client_msg_id = item.client_msg_id;
        let message = service::SendMessageInput {
            client_msg_id: client_msg_id.clone(),
            content_type: item.content_type,
            content: item.content,
            metadata: item.metadata,
        };
        let result = message_accept::accept_message(
            &state.pool,
            &state.id_generator,
            &state.files,
            state.message.as_ref(),
            message_accept::MessageSender {
                id: auth.user_id,
                platform: &auth.platform,
            },
            room_id,
            &message,
        )
        .await;
        match result {
            Ok(accepted) => {
                accepted_count += 1;
                results.push(BatchSendItemResult {
                    room_id,
                    client_msg_id,
                    ok: true,
                    accepted: Some(accepted),
                    error: None,
                });
            }
            Err(error) => {
                let error: ApiError = error.into();
                failed_count += 1;
                results.push(BatchSendItemResult {
                    room_id,
                    client_msg_id,
                    ok: false,
                    accepted: None,
                    error: Some(BatchSendErrorBody {
                        code: error.code,
                        message: error.message,
                    }),
                });
            }
        }
    }
    Ok(Json(BatchSendResponse {
        items: results,
        accepted_count,
        failed_count,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BusinessNotificationInput {
    sender_id: SnowflakeId,
    #[serde(default)]
    recv_user_id: Option<SnowflakeId>,
    #[serde(default)]
    recv_room_id: Option<SnowflakeId>,
    client_msg_id: String,
    key: String,
    data: String,
    #[serde(default)]
    send_msg: bool,
    #[serde(default = "default_business_notification_reliability")]
    reliability_level: i32,
}

const fn default_business_notification_reliability() -> i32 {
    1
}

fn business_notification_copy_client_msg_id(
    room_id: SnowflakeId,
    sender_id: SnowflakeId,
    client_msg_id: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"syncwave.business-notification.copy.v1\0");
    hasher.update(room_id.get().to_be_bytes());
    hasher.update(sender_id.get().to_be_bytes());
    hasher.update(client_msg_id.as_bytes());
    format!("bnc_{}", hex::encode(&hasher.finalize()[..24]))
}

async fn send_business_notification(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<BusinessNotificationInput>, JsonRejection>,
) -> Result<Json<service::AcceptedAck>, ApiError> {
    let input = parse_json(payload)?;
    let recv_user_id = match (input.recv_user_id, input.recv_room_id) {
        (Some(user_id), None) => Some(user_id),
        (None, Some(_)) => None,
        _ => return Err(ApiError::invalid_request()),
    };
    let reliability = match input.reliability_level {
        1 => NotificationReliability::Unreliable,
        2 => NotificationReliability::ReliableNoMessage,
        _ => return Err(ApiError::invalid_request()),
    };
    if !service::valid_client_msg_id(&input.client_msg_id) {
        return Err(ApiError::invalid_request());
    }
    let content = business_notification_content(&input.key, &input.data);
    validate_message_content("business_notification", &content).map_err(ApiError::from)?;

    if !state
        .identity
        .is_platform_admin(auth.user_id)
        .await
        .map_err(|_| ApiError::dependency_unavailable())?
    {
        return Err(ApiError::notification_sender_forbidden());
    }
    if !state
        .identity
        .notification_sender_eligible(input.sender_id)
        .await
        .map_err(|_| ApiError::dependency_unavailable())?
    {
        return Err(ApiError::notification_sender_forbidden());
    }

    let room_id = if let Some(target_user) = recv_user_id {
        if target_user == input.sender_id {
            return Err(ApiError::invalid_request());
        }
        let found = state
            .identity
            .existing_users(&[target_user])
            .await
            .map_err(|_| ApiError::dependency_unavailable())?;
        if found.is_empty() {
            return Err(ApiError::notification_target_not_found());
        }
        service::ensure_notification_direct_room(
            &state.pool,
            state.message.store.as_ref(),
            &state.id_generator,
            input.sender_id,
            target_user,
        )
        .await
        .map_err(ApiError::from)?
    } else {
        let room_id = input.recv_room_id.ok_or_else(ApiError::invalid_request)?;
        let room: Option<(String, String)> =
            sqlx::query_as("SELECT type, status FROM rooms WHERE id = $1")
                .bind(room_id)
                .fetch_optional(&state.pool)
                .await
                .map_err(|_| ApiError::dependency_unavailable())?;
        match room {
            Some((kind, status)) if kind == "group" && status == "active" => room_id,
            _ => return Err(ApiError::room_not_found()),
        }
    };

    let message = service::SendMessageInput {
        client_msg_id: input.client_msg_id,
        content_type: "business_notification".to_string(),
        content,
        metadata: MessageSendMetadata {
            client_format_version: 2,
            ..Default::default()
        },
    };
    let policy_offline_push = false;
    let mut options = MessageOptions::for_notification(NotificationPolicy {
        send_message: input.send_msg,
        reliability,
        offline_push: policy_offline_push,
    });
    let copy_options = if input.send_msg {
        let mut copy = MessageOptions::user_message_defaults();
        copy.is_offline_push = options.is_offline_push;
        copy.is_unread_count = options.is_unread_count;
        options.is_offline_push = false;
        options.is_unread_count = false;
        Some(copy)
    } else {
        None
    };
    let accepted = message_accept::accept_business_notification(
        &state.pool,
        &state.id_generator,
        &state.files,
        state.message.as_ref(),
        input.sender_id,
        room_id,
        &message,
        options,
    )
    .await
    .map_err(ApiError::from)?;
    if let Some(copy_options) = copy_options {
        let copy = service::SendMessageInput {
            client_msg_id: business_notification_copy_client_msg_id(
                room_id,
                input.sender_id,
                &message.client_msg_id,
            ),
            content_type: message.content_type.clone(),
            content: message.content.clone(),
            metadata: message.metadata.clone(),
        };
        message_accept::accept_business_notification(
            &state.pool,
            &state.id_generator,
            &state.files,
            state.message.as_ref(),
            input.sender_id,
            room_id,
            &copy,
            copy_options,
        )
        .await
        .map_err(ApiError::from)?;
    }
    Ok(Json(accepted))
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteMessagesInput {
    message_ids: Vec<SnowflakeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PhysicalDeleteMessagesInput {
    room_id: SnowflakeId,
    message_ids: Vec<SnowflakeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PhysicalDeleteMessagesBySeqInput {
    room_id: SnowflakeId,
    seqs: Vec<i64>,
}

async fn delete_messages_for_user(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(room_id): Path<String>,
    payload: Result<Json<DeleteMessagesInput>, JsonRejection>,
) -> Result<Json<service::DeleteMessagesResponse>, ApiError> {
    let room_id = parse_id(&room_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        service::delete_messages_for_user(&state.pool, auth.user_id, room_id, input.message_ids)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn physical_delete_messages(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<PhysicalDeleteMessagesInput>, JsonRejection>,
) -> Result<Json<service::DeleteMessagesResponse>, ApiError> {
    let input = parse_json(payload)?;
    if !state
        .identity
        .is_platform_admin(auth.user_id)
        .await
        .map_err(|_| ApiError::dependency_unavailable())?
    {
        return Err(ApiError::message_delete_forbidden());
    }
    Ok(Json(
        service::physical_delete_messages(
            &state.pool,
            &state.id_generator,
            auth.user_id,
            input.room_id,
            input.message_ids,
        )
        .await
        .map_err(ApiError::from)?,
    ))
}

async fn physical_delete_messages_by_seq(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    payload: Result<Json<PhysicalDeleteMessagesBySeqInput>, JsonRejection>,
) -> Result<Json<service::DeleteMessagesResponse>, ApiError> {
    let input = parse_json(payload)?;
    if !state
        .identity
        .is_platform_admin(auth.user_id)
        .await
        .map_err(|_| ApiError::dependency_unavailable())?
    {
        return Err(ApiError::message_delete_forbidden());
    }
    Ok(Json(
        service::physical_delete_messages_by_seq(
            &state.pool,
            &state.id_generator,
            auth.user_id,
            input.room_id,
            input.seqs,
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
            state.message.store.as_ref(),
            &state.identity,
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

async fn internal_fanout_candidates(
    State(state): State<AppState>,
    Extension(_caller): Extension<NotificationsCaller>,
    payload: Result<Json<FanoutCandidatesRequest>, JsonRejection>,
) -> Result<Json<FanoutCandidatesResponse>, ApiError> {
    let request = parse_json(payload)?;
    if request.room_seq <= 0 || request.room_acl_version <= 0 {
        return Err(ApiError::invalid_request());
    }
    let user_ids = push_eligibility::fanout_candidates(&state.pool, &request)
        .await
        .map_err(|_| ApiError::dependency_unavailable())?;
    Ok(Json(FanoutCandidatesResponse { user_ids }))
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
