//! Public Notifications push-token and badge APIs (task 9.6).

use crate::{
    error::ApiError,
    identity_client::{AuthenticatedUser, IdentityCallError, IdentityClient, SessionBinding},
    providers::{known, supports_platform, valid_provider_token, EnabledProviders},
    push_store::{self, NewPushToken, PushStoreError, PushTokenRow},
};
use axum::{
    extract::{rejection::JsonRejection, DefaultBodyLimit, Extension, Path, Request, State},
    http::{header::AUTHORIZATION, HeaderMap, StatusCode, Uri},
    middleware::{self, Next},
    response::Response,
    routing::{get, put},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use syncwave_platform::id::{IdGenerator, SnowflakeId};

const BODY_LIMIT_BYTES: usize = 64 * 1024;
const MAX_BADGE: i64 = 1_000_000;

#[derive(Clone)]
pub(crate) struct AppState {
    pub pool: PgPool,
    pub identity: IdentityClient,
    pub ids: IdGenerator,
    pub providers: EnabledProviders,
}

pub(crate) fn router(state: AppState) -> Router {
    Router::new()
        .route("/v1/push/tokens", get(list_push_tokens))
        .route(
            "/v1/push/tokens/{provider}",
            put(put_push_token).delete(delete_push_token),
        )
        .route("/v1/push/badge", get(get_badge).put(put_badge))
        .route_layer(middleware::from_fn_with_state(state.clone(), external_auth))
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
        .with_state(state)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PushTokenRequest {
    token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BadgeRequest {
    badge: i64,
}

#[derive(Serialize)]
struct PushTokenMetadata {
    token_id: SnowflakeId,
    provider: String,
    platform: String,
    state: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Serialize)]
struct PushTokenListResponse {
    tokens: Vec<PushTokenMetadata>,
}

#[derive(Serialize)]
struct BadgeResponse {
    badge: Option<i32>,
    updated_at: Option<DateTime<Utc>>,
}

fn metadata(row: &PushTokenRow) -> PushTokenMetadata {
    PushTokenMetadata {
        token_id: row.token_id,
        provider: row.provider.clone(),
        platform: row.platform.clone(),
        state: row.state.clone(),
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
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

async fn external_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers())
        .map(str::to_string)
        .ok_or_else(ApiError::unauthorized)?;
    let user = match state.identity.verify_session(&token).await {
        Ok(user) => user,
        Err(IdentityCallError::Unauthorized) => return Err(ApiError::unauthorized()),
        Err(IdentityCallError::Unavailable) => {
            tracing::warn!(code = "notifications_identity_unavailable");
            return Err(ApiError::dependency_unavailable());
        }
    };
    request.extensions_mut().insert(user);
    Ok(next.run(request).await)
}

fn parse_json<T>(payload: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    payload
        .map(|Json(value)| value)
        .map_err(ApiError::from_json_rejection)
}

fn reject_query(uri: &Uri) -> Result<(), ApiError> {
    if uri.query().is_some() {
        Err(ApiError::invalid_request())
    } else {
        Ok(())
    }
}

fn validate_provider(
    provider: &str,
    platform: &str,
    enabled: EnabledProviders,
) -> Result<(), ApiError> {
    if !known(provider) {
        return Err(ApiError::invalid_provider());
    }
    if !supports_platform(provider, platform) {
        return Err(ApiError::push_provider_unsupported());
    }
    if !enabled.is_enabled(provider) {
        return Err(ApiError::push_provider_not_configured());
    }
    Ok(())
}

fn store_error(error: PushStoreError) -> ApiError {
    match error {
        PushStoreError::Conflict => ApiError::push_token_conflict(),
        PushStoreError::Unavailable => {
            tracing::error!(code = "notifications_store_error");
            ApiError::notification_state_unavailable()
        }
    }
}

fn token_matches(
    row: &PushTokenRow,
    auth: &AuthenticatedUser,
    provider: &str,
    hash: &[u8; 32],
) -> bool {
    row.state == "active"
        && row.user_id == auth.user_id
        && row.device_id == auth.device_id
        && row.session_id == auth.session_id
        && row.provider == provider
        && row.platform == auth.platform
        && row.token_hash.as_slice() == hash
}

async fn list_push_tokens(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    uri: Uri,
) -> Result<Json<PushTokenListResponse>, ApiError> {
    reject_query(&uri)?;
    let row = push_store::active_for_session(&state.pool, auth.session_id)
        .await
        .map_err(store_error)?;
    let tokens = row.iter().map(metadata).collect();
    Ok(Json(PushTokenListResponse { tokens }))
}

async fn put_push_token(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(provider): Path<String>,
    uri: Uri,
    payload: Result<Json<PushTokenRequest>, JsonRejection>,
) -> Result<Json<PushTokenMetadata>, ApiError> {
    reject_query(&uri)?;
    let request = parse_json(payload)?;
    if !push_store::valid_push_token(&request.token) {
        return Err(ApiError::invalid_push_token());
    }
    validate_provider(&provider, &auth.platform, state.providers)?;
    if !valid_provider_token(&provider, &request.token) {
        return Err(ApiError::invalid_push_token());
    }
    let hash = push_store::token_hash(&provider, &request.token);
    let current = push_store::active_for_session(&state.pool, auth.session_id)
        .await
        .map_err(store_error)?;
    if let Some(row) = current.as_ref() {
        if token_matches(row, &auth, &provider, &hash) {
            return Ok(Json(metadata(row)));
        }
    }
    let conflict = push_store::active_by_provider_hash(&state.pool, &provider, &hash)
        .await
        .map_err(store_error)?;
    let mut revoke_current = current.as_ref().map(|row| row.token_id);
    if let Some(row) = conflict.as_ref() {
        if row.session_id == auth.session_id && revoke_current.is_none() {
            revoke_current = Some(row.token_id);
        }
    }
    let mut invalidate_conflict = None;
    let mut rebound_from = None;
    if let Some(row) = conflict
        .as_ref()
        .filter(|row| row.session_id != auth.session_id)
    {
        let binding = SessionBinding {
            user_id: row.user_id,
            device_id: row.device_id,
            session_id: row.session_id,
            platform: row.platform.clone(),
        };
        match state.identity.session_is_active(&binding).await {
            Ok(true) => {
                tracing::info!(
                    code = "notifications_push_token_conflict",
                    provider,
                    current_session_id = %auth.session_id,
                    conflicting_session_id = %row.session_id
                );
                return Err(ApiError::push_token_conflict());
            }
            Ok(false) => {
                invalidate_conflict = Some(row.token_id);
                rebound_from = Some((row.token_id, row.session_id));
            }
            Err(_) => {
                tracing::warn!(code = "notifications_identity_status_unavailable");
                return Err(ApiError::dependency_unavailable());
            }
        }
    }
    let token_id = state.ids.next().map_err(|_| {
        tracing::error!(code = "notifications_id_generator_failed");
        ApiError::internal()
    })?;
    let new = NewPushToken {
        token_id,
        user_id: auth.user_id,
        device_id: auth.device_id,
        session_id: auth.session_id,
        platform: &auth.platform,
        provider: &provider,
        token: &request.token,
        token_hash: hash,
    };
    let row = match push_store::insert_active_token(
        &state.pool,
        &new,
        revoke_current,
        invalidate_conflict,
    )
    .await
    {
        Ok(row) => row,
        Err(PushStoreError::Conflict) => {
            if let Some(row) = push_store::active_for_session(&state.pool, auth.session_id)
                .await
                .map_err(store_error)?
            {
                if token_matches(&row, &auth, &provider, &hash) {
                    return Ok(Json(metadata(&row)));
                }
            }
            tracing::info!(
                code = "notifications_push_token_conflict",
                provider,
                session_id = %auth.session_id
            );
            return Err(ApiError::push_token_conflict());
        }
        Err(error) => return Err(store_error(error)),
    };
    if let Some((_old_token_id, old_session_id)) = rebound_from {
        tracing::info!(
            code = "notifications_push_token_rebound",
            token_id = %row.token_id,
            previous_session_id = %old_session_id,
            provider
        );
    }
    if let Some(previous_token_id) = revoke_current {
        tracing::info!(
            code = "notifications_push_token_rotated",
            token_id = %row.token_id,
            previous_token_id = %previous_token_id,
            provider
        );
    }
    tracing::info!(
        code = "notifications_push_token_registered",
        token_id = %row.token_id,
        provider,
        platform = %row.platform
    );
    Ok(Json(metadata(&row)))
}

async fn delete_push_token(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    Path(provider): Path<String>,
    uri: Uri,
) -> Result<StatusCode, ApiError> {
    reject_query(&uri)?;
    validate_provider(&provider, &auth.platform, state.providers)?;
    let affected = push_store::revoke_session_token(&state.pool, auth.session_id, &provider)
        .await
        .map_err(store_error)?;
    if affected > 0 {
        tracing::info!(
            code = "notifications_push_token_deleted",
            provider,
            session_id = %auth.session_id
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn get_badge(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    uri: Uri,
) -> Result<Json<BadgeResponse>, ApiError> {
    reject_query(&uri)?;
    let row =
        push_store::badge_for_session(&state.pool, auth.user_id, auth.device_id, auth.session_id)
            .await
            .map_err(store_error)?;
    let (badge, updated_at) = match row {
        Some(row) => (Some(row.badge_count), Some(row.updated_at)),
        None => (None, None),
    };
    Ok(Json(BadgeResponse { badge, updated_at }))
}

async fn put_badge(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthenticatedUser>,
    uri: Uri,
    payload: Result<Json<BadgeRequest>, JsonRejection>,
) -> Result<Json<BadgeResponse>, ApiError> {
    reject_query(&uri)?;
    let request = parse_json(payload)?;
    if !(0..=MAX_BADGE).contains(&request.badge) {
        return Err(ApiError::badge_out_of_range());
    }
    let badge = i32::try_from(request.badge).map_err(|_| ApiError::badge_out_of_range())?;
    let row = push_store::upsert_badge(
        &state.pool,
        auth.user_id,
        auth.device_id,
        auth.session_id,
        &auth.platform,
        badge,
    )
    .await
    .map_err(store_error)?;
    tracing::info!(
        code = "notifications_push_badge_updated",
        session_id = %auth.session_id,
        badge = row.badge_count
    );
    Ok(Json(BadgeResponse {
        badge: Some(row.badge_count),
        updated_at: Some(row.updated_at),
    }))
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}

async fn method_not_allowed() -> ApiError {
    ApiError::method_not_allowed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn bearer_token_requires_a_single_bearer_scheme() {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer token"));
        assert_eq!(bearer_token(&headers), Some("token"));
        headers.insert(AUTHORIZATION, HeaderValue::from_static("bearer token"));
        assert_eq!(bearer_token(&headers), Some("token"));
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Basic token"));
        assert_eq!(bearer_token(&headers), None);
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer"));
        assert_eq!(bearer_token(&headers), None);
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer two words"));
        assert_eq!(bearer_token(&headers), None);
        assert_eq!(bearer_token(&HeaderMap::new()), None);
    }
}
