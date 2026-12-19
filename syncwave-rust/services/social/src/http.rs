use crate::{
    error::ApiError,
    files::VerifyInput,
    identity::{AuthenticatedUser, IdentityCallError},
    interactions,
    model::*,
    moments, privacy,
    state::AppState,
};
use axum::{
    extract::{
        rejection::{JsonRejection, QueryRejection},
        DefaultBodyLimit, Extension, Path, Query, Request, State,
    },
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use subtle::ConstantTimeEq;
use syncwave_platform::id::SnowflakeId;

const BODY_LIMIT_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub struct FilesCaller;

pub fn router(state: AppState) -> Router {
    let metrics_state = state.clone();
    let external = Router::new()
        .route("/v1/moments", post(create_moment))
        .route("/v1/moments/feed", get(feed))
        .route("/v1/moments/file-grants", post(issue_file_grants))
        .route("/v1/moments/cover", put(put_cover).delete(delete_cover))
        .route(
            "/v1/moments/privacy/{target_user_id}",
            get(get_privacy).put(put_privacy),
        )
        .route("/v1/moments/users/{user_id}", get(user_moments))
        .route(
            "/v1/moments/{moment_id}",
            get(get_moment).delete(delete_moment),
        )
        .route(
            "/v1/moments/{moment_id}/like",
            put(like_moment).delete(unlike_moment),
        )
        .route("/v1/moments/{moment_id}/likes", get(list_likes))
        .route(
            "/v1/moments/{moment_id}/comments",
            get(list_comments).post(create_comment),
        )
        .route(
            "/v1/moments/{moment_id}/comments/{comment_id}/replies",
            get(list_replies),
        )
        .route(
            "/v1/moments/{moment_id}/comments/{comment_id}",
            delete(delete_comment),
        )
        .route_layer(middleware::from_fn_with_state(state.clone(), external_auth))
        .with_state(state.clone());
    let internal = Router::new()
        .route(
            "/internal/v1/file-references/verify",
            post(verify_file_references),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            files_internal_auth,
        ))
        .with_state(state);
    Router::new()
        .merge(external)
        .merge(internal)
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(middleware::from_fn_with_state(
            metrics_state,
            metrics_middleware,
        ))
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
}

async fn metrics_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let response = next.run(request).await;
    let status = response.status();
    if status.is_server_error() {
        state
            .metrics
            .counter_inc("syncwave_social_http_errors_5xx_total");
        if status == StatusCode::SERVICE_UNAVAILABLE {
            state
                .metrics
                .counter_inc("syncwave_social_dependency_failures_total");
        }
    }
    response
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}

async fn method_not_allowed() -> ApiError {
    ApiError::method_not_allowed()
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
    let user = state
        .identity
        .verify_session(&token)
        .await
        .map_err(|error| match error {
            IdentityCallError::Unauthorized => ApiError::unauthorized(),
            IdentityCallError::Unavailable => {
                tracing::error!(code = "social_identity_unavailable");
                ApiError::dependency_unavailable()
            }
        })?;
    request.extensions_mut().insert(user);
    Ok(next.run(request).await)
}

async fn files_internal_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers())
        .map(str::to_string)
        .ok_or_else(ApiError::unauthorized)?;
    if !bool::from(token.as_bytes().ct_eq(state.files_caller_token.as_bytes())) {
        return Err(ApiError::unauthorized());
    }
    request.extensions_mut().insert(FilesCaller);
    Ok(next.run(request).await)
}

fn parse_json<T>(payload: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    payload
        .map(|Json(value)| value)
        .map_err(ApiError::from_json_rejection)
}

fn parse_query<T>(query: Result<Query<T>, QueryRejection>) -> Result<T, ApiError> {
    query
        .map(|Query(value)| value)
        .map_err(|_| ApiError::invalid_request())
}

fn parse_id(raw: &str) -> Result<SnowflakeId, ApiError> {
    raw.parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())
}

async fn create_moment(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<CreateMomentRequest>, JsonRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let input = parse_json(payload)?;
    let (view, replayed) = moments::create(&state, &user, input)
        .await
        .map_err(ApiError::from)?;
    let status = if replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(view)))
}

async fn feed(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<FeedResponse>, ApiError> {
    Ok(Json(
        moments::feed(&state, &user, parse_query(query)?)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn user_moments(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(user_id): Path<String>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<UserMomentsResponse>, ApiError> {
    let target_id = parse_id(&user_id)?;
    Ok(Json(
        moments::user_moments(&state, &user, target_id, parse_query(query)?)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn get_moment(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(moment_id): Path<String>,
) -> Result<Json<MomentView>, ApiError> {
    let moment_id = parse_id(&moment_id)?;
    Ok(Json(
        moments::get(&state, &user, moment_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn delete_moment(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(moment_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let moment_id = parse_id(&moment_id)?;
    moments::delete(&state, &user, moment_id)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn like_moment(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(moment_id): Path<String>,
) -> Result<Json<LikeResult>, ApiError> {
    let moment_id = parse_id(&moment_id)?;
    Ok(Json(
        interactions::like(&state, &user, moment_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn unlike_moment(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(moment_id): Path<String>,
) -> Result<Json<LikeResult>, ApiError> {
    let moment_id = parse_id(&moment_id)?;
    Ok(Json(
        interactions::unlike(&state, &user, moment_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_likes(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(moment_id): Path<String>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<LikesPage>, ApiError> {
    let moment_id = parse_id(&moment_id)?;
    Ok(Json(
        interactions::list_likes(&state, &user, moment_id, parse_query(query)?)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn create_comment(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(moment_id): Path<String>,
    payload: Result<Json<CreateCommentRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<CommentView>), ApiError> {
    let moment_id = parse_id(&moment_id)?;
    let input = parse_json(payload)?;
    let view = interactions::create_comment(&state, &user, moment_id, input)
        .await
        .map_err(ApiError::from)?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn list_comments(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(moment_id): Path<String>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<CommentsPage>, ApiError> {
    let moment_id = parse_id(&moment_id)?;
    Ok(Json(
        interactions::list_comments(&state, &user, moment_id, parse_query(query)?)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn list_replies(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path((moment_id, comment_id)): Path<(String, String)>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<RepliesPage>, ApiError> {
    let moment_id = parse_id(&moment_id)?;
    let comment_id = parse_id(&comment_id)?;
    Ok(Json(
        interactions::list_replies(&state, &user, moment_id, comment_id, parse_query(query)?)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn delete_comment(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path((moment_id, comment_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let moment_id = parse_id(&moment_id)?;
    let comment_id = parse_id(&comment_id)?;
    interactions::delete_comment(&state, &user, moment_id, comment_id)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_privacy(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(target_user_id): Path<String>,
) -> Result<Json<PrivacyView>, ApiError> {
    let target_user_id = parse_id(&target_user_id)?;
    Ok(Json(
        privacy::get_privacy(&state, &user, target_user_id)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn put_privacy(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    Path(target_user_id): Path<String>,
    payload: Result<Json<PrivacyRequest>, JsonRejection>,
) -> Result<Json<PrivacyView>, ApiError> {
    let target_user_id = parse_id(&target_user_id)?;
    let input = parse_json(payload)?;
    Ok(Json(
        privacy::put_privacy(&state, &user, target_user_id, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn put_cover(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<CoverRequest>, JsonRejection>,
) -> Result<Json<CoverView>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        privacy::put_cover(&state, &user, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn delete_cover(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
) -> Result<StatusCode, ApiError> {
    privacy::delete_cover(&state, &user)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn issue_file_grants(
    State(state): State<AppState>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<FileGrantsInput>, JsonRejection>,
) -> Result<Json<FileGrantsResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        moments::file_grants(&state, &user, input)
            .await
            .map_err(ApiError::from)?,
    ))
}

async fn verify_file_references(
    State(state): State<AppState>,
    Extension(_caller): Extension<FilesCaller>,
    payload: Result<Json<VerifyInput>, JsonRejection>,
) -> Result<Json<crate::files::VerifyResponse>, ApiError> {
    let input = parse_json(payload)?;
    Ok(Json(
        moments::verify_file_references(&state, input)
            .await
            .map_err(ApiError::from)?,
    ))
}
