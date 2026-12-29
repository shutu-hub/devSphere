//! Contact HTTP endpoints and relationship reads for Social.

use super::{parse_id, parse_json, parse_query, require_empty_query, AppState, SocialCaller};
use crate::{
    contacts::{self, RequestAction},
    error::ApiError,
    identity::AuthenticatedUser,
};
use axum::{
    extract::{
        rejection::{JsonRejection, QueryRejection},
        Extension, Path, Query, RawQuery, State,
    },
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};

pub(super) fn user_routes() -> Router<AppState> {
    Router::new()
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
}

pub(super) fn social_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/internal/v1/relationships/friend-snapshot",
            post(internal_friend_snapshot),
        )
        .route(
            "/internal/v1/relationships/friend-status",
            post(internal_friend_status),
        )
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
