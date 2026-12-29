use super::{bearer_token, parse_id, parse_json, parse_query, AppState};
use crate::{
    error::ApiError,
    identity::AuthenticatedUser,
    rtc::{
        self, LeaseCheckError, LeaseChecksRequest, LeaseChecksResponse, MediaAuthorization,
        MediaAuthorizationError,
    },
    rtc_commands::{
        self,
        group::{
            self as rtc_group, CallParticipants, GroupCallChange, InviteCallMembers,
            RemoveCallMember,
        },
        CallAction, CallReceipt, SeatCommand, StartCall,
    },
    rtc_media_events,
    rtc_reads::{self, CallPage, CallPageQuery},
};
use axum::{
    body::Bytes,
    extract::{
        rejection::{JsonRejection, QueryRejection},
        DefaultBodyLimit, Extension, Path, Query, State,
    },
    http::{
        header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE},
        HeaderMap, HeaderValue, StatusCode,
    },
    routing::{get, post},
    Json, Router,
};
use syncwave_platform::{
    id::SnowflakeId,
    rtc_delivery::{CallScope, CallView, DeliveryProjection, DeliveryRequest},
};

pub(super) fn user_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/v1/rooms/{room_id}/calls",
            get(list_rtc_call_history).post(start_rtc_call),
        )
        .route("/v1/calls/active", get(list_active_rtc_calls))
        .route("/v1/calls/{call_id}", get(get_rtc_call))
        .route(
            "/v1/calls/{call_id}/participants",
            get(list_rtc_participants),
        )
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
}

pub(super) fn realtime_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/internal/v1/rtc/calls/{call_id}/audience",
            post(internal_rtc_audience),
        )
        .route(
            "/internal/v1/rtc/calls/{call_id}/delivery",
            post(internal_rtc_delivery),
        )
}

pub(super) fn media_node_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/internal/v1/rtc/lease-checks",
            post(internal_rtc_lease_checks).layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route(
            "/internal/v1/rtc/media-events",
            post(internal_rtc_media_events)
                .layer(DefaultBodyLimit::max(rtc_media_events::BODY_LIMIT)),
        )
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
    let token = authorizations
        .next()
        .and_then(|value| value.to_str().ok())
        .filter(|_| authorizations.next().is_none())
        .ok_or_else(ApiError::unauthorized)?;
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    rtc_media_events::receive(
        &state.pool,
        &state.id_generator,
        &state.identity,
        &state.rtc_webhooks,
        token,
        content_type,
        &body,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn internal_rtc_audience(
    State(state): State<AppState>,
    Path(call_id): Path<String>,
    payload: Result<Json<CallScope>, JsonRejection>,
) -> Result<Json<Vec<SnowflakeId>>, ApiError> {
    Ok(Json(
        rtc_reads::rtc_audience(&state.pool, parse_id(&call_id)?, parse_json(payload)?).await?,
    ))
}

async fn internal_rtc_delivery(
    State(state): State<AppState>,
    Path(call_id): Path<String>,
    payload: Result<Json<DeliveryRequest>, JsonRejection>,
) -> Result<Json<Vec<DeliveryProjection>>, ApiError> {
    Ok(Json(
        rtc_reads::rtc_delivery(
            &state.pool,
            &state.identity,
            parse_id(&call_id)?,
            parse_json(payload)?,
        )
        .await?,
    ))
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
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    Path(call_id): Path<String>,
    payload: Result<Json<InviteCallMembers>, JsonRejection>,
) -> Result<Json<CallReceipt>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        rtc_group::change_group_call(
            &state.pool,
            &state.id_generator,
            &actor,
            parse_id(&call_id)?,
            input.command_id,
            GroupCallChange::Invite {
                users: input.invite_user_ids,
            },
        )
        .await?,
    ))
}

async fn remove_rtc_member(
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    Path(call_id): Path<String>,
    payload: Result<Json<RemoveCallMember>, JsonRejection>,
) -> Result<Json<CallReceipt>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        rtc_group::change_group_call(
            &state.pool,
            &state.id_generator,
            &actor,
            parse_id(&call_id)?,
            input.command_id,
            GroupCallChange::Remove {
                user_id: input.user_id,
            },
        )
        .await?,
    ))
}

async fn list_rtc_participants(
    State(state): State<AppState>,
    Extension(actor): Extension<AuthenticatedUser>,
    Path(call_id): Path<String>,
) -> Result<(HeaderMap, Json<CallParticipants>), ApiError> {
    Ok(private_rtc_response(
        rtc_group::group_call_participants(&state.pool, &actor, parse_id(&call_id)?).await?,
    ))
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
