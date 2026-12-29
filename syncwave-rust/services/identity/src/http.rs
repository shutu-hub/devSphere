use crate::{
    config::IdentityConfig,
    error::ApiError,
    security::{self, TokenKind},
    store::{self, AuthContext, AvatarChange, RefreshOutcome, UserRow},
};
use axum::{
    body::Bytes,
    extract::{
        rejection::{BytesRejection, JsonRejection, QueryRejection},
        DefaultBodyLimit, Extension, Path, Query, Request, State,
    },
    http::{
        header::{AUTHORIZATION, CONTENT_TYPE},
        HeaderMap, StatusCode,
    },
    middleware::{self, Next},
    response::Response,
    routing::{get, post, put},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{
    de::{MapAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use syncwave_platform::{
    health::Dependencies,
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};

const BODY_LIMIT_BYTES: usize = 64 * 1024;
const SESSION_STATUS_BATCH_BODY_LIMIT_BYTES: usize = 256 * 1024;
const RTC_SESSION_STATUS_BATCH_LIMIT: usize = 100;

#[derive(Clone)]
pub(crate) struct AppState {
    pool: sqlx::PgPool,
    deps: Arc<Dependencies>,
    service_tokens: crate::config::ServiceTokens,
    presence: crate::presence::PresenceClient,
    dummy_password_hash: String,
    id_generator: IdGenerator,
    admin_user_ids: BTreeSet<SnowflakeId>,
}

impl AppState {
    pub(crate) fn from_env(deps: Arc<Dependencies>) -> Result<Self, SafeError> {
        let config = IdentityConfig::from_env()?;
        let id_generator = IdGenerator::new(IdNamespace::Identity, config.snowflake_instance_id)
            .map_err(|_| SafeError("identity_id_generator_init_failed"))?;
        Self::assemble(
            deps,
            config.service_tokens,
            config.presence,
            id_generator,
            config.admin_user_ids,
        )
    }

    pub(crate) fn from_env_with_generator(
        deps: Arc<Dependencies>,
        id_generator: IdGenerator,
    ) -> Result<Self, SafeError> {
        let (service_tokens, presence) = IdentityConfig::service_tokens_and_presence_from_env()?;
        let admin_user_ids = IdentityConfig::admin_user_ids_from_env()?;
        Self::assemble(deps, service_tokens, presence, id_generator, admin_user_ids)
    }

    pub(crate) fn from_env_with_generator_and_admin_ids(
        deps: Arc<Dependencies>,
        id_generator: IdGenerator,
        admin_user_ids: BTreeSet<SnowflakeId>,
    ) -> Result<Self, SafeError> {
        let (service_tokens, presence) = IdentityConfig::service_tokens_and_presence_from_env()?;
        Self::assemble(deps, service_tokens, presence, id_generator, admin_user_ids)
    }

    fn assemble(
        deps: Arc<Dependencies>,
        service_tokens: crate::config::ServiceTokens,
        presence: crate::config::PresenceConfig,
        id_generator: IdGenerator,
        admin_user_ids: BTreeSet<SnowflakeId>,
    ) -> Result<Self, SafeError> {
        let pool = deps
            .postgres
            .clone()
            .ok_or(SafeError("identity_requires_postgres"))?;
        let dummy_password_hash = security::hash_password("syncwave-dummy-password-not-used")
            .map_err(|_| SafeError("identity_bootstrap_failed"))?;
        let presence =
            crate::presence::PresenceClient::new(&presence.internal_url, &presence.service_token)?;
        Ok(Self {
            pool,
            deps,
            service_tokens,
            presence,
            dummy_password_hash,
            id_generator,
            admin_user_ids,
        })
    }

    fn is_admin(&self, user_id: SnowflakeId) -> bool {
        self.admin_user_ids.contains(&user_id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServiceCaller {
    Collaboration,
    Realtime,
    Files,
    Social,
    Notifications,
    Dictation,
}

pub(crate) fn router(state: AppState) -> Router {
    let external = Router::new()
        .route("/v1/auth/register", post(register))
        .route("/v1/auth/login", post(login))
        .route("/v1/auth/refresh", post(refresh))
        .route("/v1/auth/logout", post(logout))
        .route("/v1/auth/sessions", get(list_sessions))
        .route("/v1/auth/force-logout", post(force_logout))
        .route("/v1/auth/ws-ticket", post(ws_ticket))
        .route("/v1/users/me", get(me).patch(patch_me))
        .route("/v1/users/batch", post(batch_users))
        .route("/v1/users/online-status", post(online_status))
        .route(
            "/v1/users/by-username/{username}",
            get(get_user_by_username),
        )
        .route("/v1/users/{user_id}", get(get_user).patch(patch_user))
        .route(
            "/v1/users/{user_id}/global-recv-opt",
            put(update_global_recv_opt),
        )
        .route(
            "/v1/users/{user_id}/commands",
            get(list_commands).post(create_command),
        )
        .route(
            "/v1/users/{user_id}/commands/{command_type}/{command_uuid}",
            put(update_command).delete(delete_command),
        )
        .route(
            "/v1/users/{user_id}/client-config",
            get(get_client_config)
                .put(put_client_config)
                .delete(delete_client_config),
        )
        .route(
            "/v1/users/{user_id}/client-config/page",
            get(page_client_config),
        )
        .route("/v1/admin/users", get(admin_users))
        .route("/v1/admin/users/account-check", post(admin_account_check))
        .route(
            "/v1/admin/users/{user_id}/app-manager-level",
            put(update_app_manager_level),
        )
        .route(
            "/v1/admin/notification-accounts",
            get(admin_notification_accounts).post(create_notification_account),
        )
        .route(
            "/v1/admin/notification-accounts/{user_id}",
            get(get_notification_account),
        )
        .with_state(state.clone());
    let internal = Router::new()
        .route(
            "/internal/v1/auth/sessions/verify",
            post(internal_verify_session),
        )
        .route(
            "/internal/v1/auth/platform-admin/verify",
            post(internal_verify_platform_admin),
        )
        .route(
            "/internal/v1/auth/ws-tickets/verify",
            post(internal_verify_ws_ticket),
        )
        .route("/internal/v1/users/batch", post(internal_batch_users))
        .route(
            "/internal/v1/users/{user_id}/commands",
            get(internal_sync_commands),
        )
        .route(
            "/internal/v1/users/{user_id}/client-configs",
            get(internal_sync_client_configs),
        )
        .route(
            "/internal/v1/users/receive-settings",
            post(internal_receive_settings),
        )
        .route(
            "/internal/v1/auth/sessions/status",
            post(internal_session_status),
        )
        .route(
            "/internal/v1/auth/sessions/rtc-status-batch",
            post(internal_rtc_session_status_batch),
        )
        .route(
            "/internal/v1/users/notification-senders/verify",
            post(internal_verify_notification_senders),
        )
        .merge(
            Router::new()
                .route(
                    "/internal/v1/auth/sessions/status-batch",
                    post(internal_session_status_batch),
                )
                .route_layer(DefaultBodyLimit::max(SESSION_STATUS_BATCH_BODY_LIMIT_BYTES)),
        )
        .route_layer(middleware::from_fn_with_state(state.clone(), service_auth))
        .with_state(state);
    Router::new()
        .merge(external)
        .merge(internal)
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

async fn service_auth(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let Some(caller) = resolve_caller(request.headers(), &state.service_tokens) else {
        return Err(ApiError::unauthorized());
    };
    request.extensions_mut().insert(caller);
    Ok(next.run(request).await)
}

fn resolve_caller(
    headers: &HeaderMap,
    tokens: &crate::config::ServiceTokens,
) -> Option<ServiceCaller> {
    let token = bearer_token(headers)?;
    if security::constant_time_eq(token.as_bytes(), tokens.collaboration.as_bytes()) {
        return Some(ServiceCaller::Collaboration);
    }
    if security::constant_time_eq(token.as_bytes(), tokens.realtime.as_bytes()) {
        return Some(ServiceCaller::Realtime);
    }
    if security::constant_time_eq(token.as_bytes(), tokens.files.as_bytes()) {
        return Some(ServiceCaller::Files);
    }
    if security::constant_time_eq(token.as_bytes(), tokens.social.as_bytes()) {
        return Some(ServiceCaller::Social);
    }
    if security::constant_time_eq(token.as_bytes(), tokens.notifications.as_bytes()) {
        return Some(ServiceCaller::Notifications);
    }
    if tokens
        .dictation
        .as_deref()
        .is_some_and(|secret| security::constant_time_eq(token.as_bytes(), secret.as_bytes()))
    {
        return Some(ServiceCaller::Dictation);
    }
    None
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

fn is_json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
}

fn require_caller(caller: ServiceCaller, allowed: &[ServiceCaller]) -> Result<(), ApiError> {
    if allowed.contains(&caller) {
        Ok(())
    } else {
        Err(ApiError::service_not_allowed())
    }
}

fn internal_db() -> ApiError {
    tracing::error!(code = "identity_store_error");
    ApiError::internal()
}

async fn hash_password_offloaded(password: String) -> Result<String, ApiError> {
    match tokio::task::spawn_blocking(move || security::hash_password(&password)).await {
        Ok(Ok(hash)) => Ok(hash),
        Ok(Err(error)) => {
            tracing::error!(code = error.0, "identity_password_hash_failed");
            Err(ApiError::internal())
        }
        Err(error) => {
            tracing::error!(
                code = "identity_password_task_failed",
                error = %error,
                "identity_password_hash_failed"
            );
            Err(ApiError::internal())
        }
    }
}

async fn verify_password_offloaded(
    password: String,
    password_hash: String,
) -> Result<bool, ApiError> {
    tokio::task::spawn_blocking(move || security::verify_password(&password, &password_hash))
        .await
        .map_err(|error| {
            tracing::error!(
                code = "identity_password_task_failed",
                error = %error,
                "identity_password_verify_failed"
            );
            ApiError::internal()
        })
}

fn next_id(generator: &IdGenerator) -> Result<SnowflakeId, ApiError> {
    generator.next().map_err(|error| {
        tracing::error!(code = %error, "identity_id_generation_failed");
        ApiError::internal()
    })
}

fn ticket_dependency(error: SafeError) -> ApiError {
    tracing::error!(code = error.0);
    if error.0 == "redis_business_unavailable" {
        ApiError::dependency_unavailable()
    } else {
        ApiError::internal()
    }
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(database)
        if database.code().as_deref() == Some("23505"))
}

fn parse_json<T>(payload: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    payload
        .map(|Json(value)| value)
        .map_err(ApiError::from_json_rejection)
}

fn parse_presence_json(
    payload: Result<Json<OnlineStatusRequest>, JsonRejection>,
) -> Result<OnlineStatusRequest, ApiError> {
    match payload {
        Ok(Json(value)) => Ok(value),
        Err(JsonRejection::JsonDataError(_)) => Err(ApiError::invalid_request()),
        Err(rejection) => Err(ApiError::from_json_rejection(rejection)),
    }
}

fn normalize_username(raw: &str) -> Option<String> {
    let username = raw.to_ascii_lowercase();
    if !(3..=32).contains(&username.len())
        || !username
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    {
        return None;
    }
    Some(username)
}

fn valid_display_name(value: &str) -> bool {
    (1..=60).contains(&value.chars().count())
}

fn valid_bio(value: &str) -> bool {
    value.chars().count() <= 280
}

fn valid_avatar(value: &str) -> bool {
    value.chars().count() <= 512
}

fn valid_ex(value: &str) -> bool {
    value.len() <= 4096
}

fn valid_device(value: &str, max: usize) -> bool {
    value.chars().count() <= max
}

fn validate_unique_user_ids(user_ids: Vec<SnowflakeId>) -> Result<Vec<SnowflakeId>, ApiError> {
    validate_unique_user_ids_with_limit(user_ids, 100)
}

fn validate_unique_user_ids_with_limit(
    user_ids: Vec<SnowflakeId>,
    limit: usize,
) -> Result<Vec<SnowflakeId>, ApiError> {
    if user_ids.is_empty() || user_ids.len() > limit {
        return Err(ApiError::invalid_request());
    }
    let mut seen = HashSet::with_capacity(user_ids.len());
    if user_ids.iter().any(|id| !seen.insert(*id)) {
        return Err(ApiError::invalid_request());
    }
    Ok(user_ids)
}

fn validate_presence_user_ids(user_ids: Vec<SnowflakeId>) -> Result<Vec<SnowflakeId>, ApiError> {
    if user_ids.is_empty() {
        return Err(ApiError::invalid_request());
    }
    if user_ids.len() > crate::presence::MAX_PRESENCE_TARGETS {
        return Err(ApiError::presence_limit_exceeded());
    }
    let mut seen = HashSet::with_capacity(user_ids.len());
    if user_ids.iter().any(|id| !seen.insert(*id)) {
        return Err(ApiError::invalid_request());
    }
    Ok(user_ids)
}

fn valid_identifier_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
}

fn valid_command_uuid(value: &str) -> bool {
    valid_identifier_token(value, 64)
}

fn valid_client_config_key(value: &str) -> bool {
    valid_identifier_token(value, 128)
}

fn order_users_by_ids(users: Vec<UserRow>, ids: &[SnowflakeId]) -> Vec<UserRow> {
    let mut by_id: HashMap<SnowflakeId, UserRow> =
        users.into_iter().map(|user| (user.id, user)).collect();
    ids.iter().filter_map(|id| by_id.remove(id)).collect()
}

async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<AuthContext, ApiError> {
    let token = bearer_token(headers).ok_or_else(ApiError::unauthorized)?;
    let parsed =
        security::parse_token(token, TokenKind::Access).ok_or_else(ApiError::unauthorized)?;
    let hash = security::hash_secret(&parsed.secret);
    store::verify_access_session(&state.pool, parsed.session_id, &hash)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::unauthorized)
}

fn parse_path_user_id(raw_user_id: &str) -> Result<SnowflakeId, ApiError> {
    raw_user_id
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())
}

fn authorize_self_or_admin(
    state: &AppState,
    auth: &AuthContext,
    target_id: SnowflakeId,
) -> Result<(), ApiError> {
    if target_id != auth.user_id && !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    Ok(())
}

fn parse_no_query(query: Result<Query<EmptyQuery>, QueryRejection>) -> Result<(), ApiError> {
    query.map(|_| ()).map_err(|_| ApiError::invalid_request())
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyQuery {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterRequest {
    username: String,
    password: String,
    #[serde(default, deserialize_with = "deserialize_present_string")]
    display_name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_present_string")]
    bio: Option<String>,
    #[serde(default, deserialize_with = "deserialize_present_string")]
    avatar_url: Option<String>,
}

#[derive(Serialize)]
struct RegisterResponse {
    user: UserRow,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    platform: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest {
    username: String,
    password: String,
    #[serde(default)]
    device: Option<DeviceInput>,
}

#[derive(Serialize)]
struct LoginResponse {
    access_token: String,
    refresh_token: String,
    token_type: &'static str,
    expires_in: u64,
    access_expires_at: DateTime<Utc>,
    refresh_expires_at: DateTime<Utc>,
    user: UserRow,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefreshRequest {
    refresh_token: String,
}

#[derive(Serialize)]
struct RefreshResponse {
    access_token: String,
    refresh_token: String,
    token_type: &'static str,
    expires_in: u64,
    access_expires_at: DateTime<Utc>,
    refresh_expires_at: DateTime<Utc>,
}

#[derive(Serialize)]
struct WsTicketResponse {
    ticket: String,
    expires_at: DateTime<Utc>,
    expires_in: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LogoutRequest {
    #[serde(default)]
    session_id: Option<SnowflakeId>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionsQuery {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Serialize)]
struct SessionInfo {
    session_id: SnowflakeId,
    device_id: SnowflakeId,
    device_name: String,
    platform: String,
    created_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    access_expires_at: DateTime<Utc>,
    refresh_expires_at: DateTime<Utc>,
    is_current: bool,
}

#[derive(Serialize)]
struct SessionListResponse {
    current_session_id: SnowflakeId,
    sessions: Vec<SessionInfo>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForceLogoutRequest {
    user_id: SnowflakeId,
    #[serde(default)]
    platform: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdminUsersQuery {
    #[serde(default)]
    user_id: Option<SnowflakeId>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    display_name_prefix: Option<String>,
    #[serde(default)]
    app_manager_level: Option<i16>,
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

struct SessionCursor {
    created_at: DateTime<Utc>,
    session_id: SnowflakeId,
}

fn parse_optional_logout_request(body: &[u8]) -> Result<Option<LogoutRequest>, ApiError> {
    if body.is_empty() {
        return Ok(None);
    }
    let request =
        serde_json::from_slice::<LogoutRequest>(body).map_err(|error| match error.classify() {
            serde_json::error::Category::Data => ApiError::invalid_request(),
            serde_json::error::Category::Syntax
            | serde_json::error::Category::Eof
            | serde_json::error::Category::Io => ApiError::invalid_json(),
        })?;
    Ok(Some(request))
}

fn encode_session_cursor(
    user_id: SnowflakeId,
    created_at: DateTime<Utc>,
    session_id: SnowflakeId,
    key: &[u8; 32],
) -> String {
    let payload = format!(
        "v1:{user_id}:{}:{session_id}",
        created_at.timestamp_micros()
    );
    let mac = security::hmac_sha256(key, payload.as_bytes());
    format!("{payload}:{}", hex::encode(mac))
}

fn decode_session_cursor(
    raw: &str,
    user_id: SnowflakeId,
    key: &[u8; 32],
) -> Result<SessionCursor, ApiError> {
    let Some((payload, mac_hex)) = raw.rsplit_once(':') else {
        return Err(ApiError::invalid_request());
    };
    let provided_mac = hex::decode(mac_hex).map_err(|_| ApiError::invalid_request())?;
    let expected_mac = security::hmac_sha256(key, payload.as_bytes());
    if !security::constant_time_eq(&provided_mac, &expected_mac) {
        return Err(ApiError::invalid_request());
    }
    let parts: Vec<&str> = payload.split(':').collect();
    if parts.len() != 4 || parts[0] != "v1" {
        return Err(ApiError::invalid_request());
    }
    let cursor_user = parts[1]
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())?;
    if cursor_user != user_id {
        return Err(ApiError::invalid_request());
    }
    let microseconds = parts[2]
        .parse::<i64>()
        .map_err(|_| ApiError::invalid_request())?;
    let seconds = microseconds.div_euclid(1_000_000);
    let nanos = (microseconds.rem_euclid(1_000_000) as u32) * 1_000;
    let created_at =
        DateTime::<Utc>::from_timestamp(seconds, nanos).ok_or_else(ApiError::invalid_request)?;
    let session_id = parts[3]
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())?;
    Ok(SessionCursor {
        created_at,
        session_id,
    })
}

fn cursor_signing_key(service_tokens: &crate::config::ServiceTokens, domain: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update([0]);
    hasher.update(service_tokens.collaboration.as_bytes());
    hasher.update([0]);
    hasher.update(service_tokens.realtime.as_bytes());
    hasher.update([0]);
    hasher.update(service_tokens.files.as_bytes());
    hasher.finalize().into()
}

fn session_cursor_key(service_tokens: &crate::config::ServiceTokens) -> [u8; 32] {
    cursor_signing_key(service_tokens, b"syncwave.identity.session-cursor.v1")
}

fn admin_users_cursor_key(service_tokens: &crate::config::ServiceTokens) -> [u8; 32] {
    cursor_signing_key(service_tokens, b"syncwave.identity.admin-users-cursor.v1")
}

fn encode_admin_users_cursor(
    caller_id: SnowflakeId,
    filter_fingerprint: &str,
    last_id: SnowflakeId,
    key: &[u8; 32],
) -> String {
    let payload = format!("v1:{caller_id}:{filter_fingerprint}:{last_id}");
    let mac = security::hmac_sha256(key, payload.as_bytes());
    format!("{payload}:{}", hex::encode(mac))
}

fn decode_admin_users_cursor(
    raw: &str,
    caller_id: SnowflakeId,
    filter_fingerprint: &str,
    key: &[u8; 32],
) -> Result<SnowflakeId, ApiError> {
    let Some((payload, mac_hex)) = raw.rsplit_once(':') else {
        return Err(ApiError::invalid_request());
    };
    let provided_mac = hex::decode(mac_hex).map_err(|_| ApiError::invalid_request())?;
    let expected_mac = security::hmac_sha256(key, payload.as_bytes());
    if !security::constant_time_eq(&provided_mac, &expected_mac) {
        return Err(ApiError::invalid_request());
    }
    let parts: Vec<&str> = payload.split(':').collect();
    if parts.len() != 4 || parts[0] != "v1" {
        return Err(ApiError::invalid_request());
    }
    let cursor_caller = parts[1]
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())?;
    if cursor_caller != caller_id || parts[2] != filter_fingerprint {
        return Err(ApiError::invalid_request());
    }
    parts[3]
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())
}

fn admin_users_filter_fingerprint(filters: &store::AdminUserFilters) -> Result<String, ApiError> {
    let bytes = serde_json::to_vec(filters).map_err(|_| ApiError::internal())?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

#[derive(Serialize)]
struct ClientConfigPageFilter<'a> {
    key: Option<&'a str>,
}

fn client_config_page_filter_fingerprint(key: Option<&str>) -> Result<String, ApiError> {
    let bytes =
        serde_json::to_vec(&ClientConfigPageFilter { key }).map_err(|_| ApiError::internal())?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

fn client_config_cursor_key(service_tokens: &crate::config::ServiceTokens) -> [u8; 32] {
    cursor_signing_key(service_tokens, b"syncwave.identity.client-config-cursor.v1")
}

fn notification_accounts_filter_fingerprint(
    filters: &store::NotificationAccountFilters,
) -> Result<String, ApiError> {
    let bytes = serde_json::to_vec(filters).map_err(|_| ApiError::internal())?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

fn notification_accounts_cursor_key(service_tokens: &crate::config::ServiceTokens) -> [u8; 32] {
    cursor_signing_key(
        service_tokens,
        b"syncwave.identity.notification-accounts-cursor.v1",
    )
}

fn encode_client_config_cursor(
    caller_id: SnowflakeId,
    target_id: SnowflakeId,
    filter_fingerprint: &str,
    last_key: &str,
    key: &[u8; 32],
) -> String {
    let payload = format!(
        "v1:{caller_id}:{target_id}:{filter_fingerprint}:{}",
        hex::encode(last_key.as_bytes())
    );
    let mac = security::hmac_sha256(key, payload.as_bytes());
    format!("{payload}:{}", hex::encode(mac))
}

fn decode_client_config_cursor(
    raw: &str,
    caller_id: SnowflakeId,
    target_id: SnowflakeId,
    filter_fingerprint: &str,
    key: &[u8; 32],
) -> Result<String, ApiError> {
    let Some((payload, mac_hex)) = raw.rsplit_once(':') else {
        return Err(ApiError::invalid_request());
    };
    let provided_mac = hex::decode(mac_hex).map_err(|_| ApiError::invalid_request())?;
    let expected_mac = security::hmac_sha256(key, payload.as_bytes());
    if !security::constant_time_eq(&provided_mac, &expected_mac) {
        return Err(ApiError::invalid_request());
    }
    let parts: Vec<&str> = payload.split(':').collect();
    if parts.len() != 5 || parts[0] != "v1" {
        return Err(ApiError::invalid_request());
    }
    let cursor_caller = parts[1]
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())?;
    let cursor_target = parts[2]
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())?;
    if cursor_caller != caller_id || cursor_target != target_id || parts[3] != filter_fingerprint {
        return Err(ApiError::invalid_request());
    }
    let key_bytes = hex::decode(parts[4]).map_err(|_| ApiError::invalid_request())?;
    let last_key = String::from_utf8(key_bytes).map_err(|_| ApiError::invalid_request())?;
    if !valid_client_config_key(&last_key) {
        return Err(ApiError::invalid_request());
    }
    Ok(last_key)
}

fn deserialize_avatar<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

fn deserialize_present_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Some(String::deserialize(deserializer)?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateProfileRequest {
    #[serde(default, deserialize_with = "deserialize_present_string")]
    display_name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_present_string")]
    bio: Option<String>,
    #[serde(default, deserialize_with = "deserialize_avatar")]
    avatar_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_present_string")]
    ex: Option<String>,
}

struct ProfileUpdate {
    display_name: Option<String>,
    bio: Option<String>,
    avatar: AvatarChange,
    ex: Option<String>,
}

fn parse_profile_update(request: UpdateProfileRequest) -> Result<ProfileUpdate, ApiError> {
    if request.display_name.is_none()
        && request.bio.is_none()
        && request.avatar_url.is_none()
        && request.ex.is_none()
    {
        return Err(ApiError::invalid_request());
    }
    if request
        .display_name
        .as_deref()
        .is_some_and(|value| !valid_display_name(value))
        || request
            .bio
            .as_deref()
            .is_some_and(|value| !valid_bio(value))
        || request.ex.as_deref().is_some_and(|value| !valid_ex(value))
    {
        return Err(ApiError::invalid_request());
    }
    let avatar = match request.avatar_url {
        None => AvatarChange::Keep,
        Some(None) => AvatarChange::Clear,
        Some(Some(value)) if value.is_empty() => AvatarChange::Clear,
        Some(Some(value)) if valid_avatar(&value) => AvatarChange::Set(value),
        Some(Some(_)) => return Err(ApiError::invalid_request()),
    };
    Ok(ProfileUpdate {
        display_name: request.display_name,
        bio: request.bio,
        avatar,
        ex: request.ex,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessTokenRequest {
    access_token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketRequest {
    ticket: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchUsersRequest {
    user_ids: Vec<SnowflakeId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlatformAdminVerifyRequest {
    user_id: SnowflakeId,
}

#[derive(Serialize)]
struct PlatformAdminVerifyResponse {
    is_platform_admin: bool,
}

#[derive(Serialize)]
struct BatchUsersResponse {
    users: Vec<UserRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReceiveSettingsRequest {
    user_ids: Vec<SnowflakeId>,
}

#[derive(Serialize)]
struct ReceiveSettingsUser {
    user_id: SnowflakeId,
    global_recv_msg_opt: i16,
}

#[derive(Serialize)]
struct ReceiveSettingsResponse {
    users: Vec<ReceiveSettingsUser>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OnlineStatusRequest {
    user_ids: Vec<SnowflakeId>,
}

#[derive(Serialize)]
struct OnlineStatusResponse {
    statuses: Vec<crate::presence::PresenceStatus>,
}

#[derive(Serialize)]
struct AdminUsersResponse {
    total: i64,
    users: Vec<UserRow>,
    next_cursor: Option<String>,
}

#[derive(Serialize)]
struct AccountCheckResult {
    user_id: SnowflakeId,
    status: &'static str,
}

#[derive(Serialize)]
struct AccountCheckResponse {
    results: Vec<AccountCheckResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GlobalRecvOptRequest {
    global_recv_msg_opt: i16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateCommandRequest {
    #[serde(rename = "type")]
    command_type: i32,
    uuid: String,
    value: String,
    #[serde(default)]
    ex: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateCommandRequest {
    value: String,
    ex: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandListQuery {
    #[serde(default, rename = "type")]
    command_type: Option<i32>,
}

#[derive(Serialize)]
struct CommandListResponse {
    commands: Vec<store::CommandRow>,
}

struct ClientConfigMap(Vec<(String, String)>);

impl<'de> Deserialize<'de> for ClientConfigMap {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ClientConfigMapVisitor;
        impl<'de> Visitor<'de> for ClientConfigMapVisitor {
            type Value = ClientConfigMap;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an object mapping client config keys to string values")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut seen = HashSet::new();
                let mut entries = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(serde::de::Error::custom("duplicate client config key"));
                    }
                    entries.push((key, value));
                }
                Ok(ClientConfigMap(entries))
            }
        }
        deserializer.deserialize_map(ClientConfigMapVisitor)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutClientConfigRequest {
    configs: ClientConfigMap,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteClientConfigRequest {
    keys: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClientConfigPageQuery {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Serialize)]
struct ClientConfigGetResponse {
    configs: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct ClientConfigPageResponse {
    total: i64,
    configs: Vec<store::ClientConfigRow>,
    next_cursor: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct InternalCommandPageQuery {
    #[serde(default)]
    after_type: Option<i32>,
    #[serde(default)]
    after_uuid: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Serialize)]
struct InternalCommandPageResponse {
    commands: Vec<store::CommandRow>,
    has_more: bool,
    next_after_type: Option<i32>,
    next_after_uuid: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct InternalClientConfigPageQuery {
    #[serde(default)]
    after_key: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Serialize)]
struct InternalClientConfigPageResponse {
    configs: Vec<store::ClientConfigRow>,
    has_more: bool,
    next_after_key: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct NotificationAccountsQuery {
    #[serde(default)]
    user_id: Option<SnowflakeId>,
    #[serde(default)]
    display_name_prefix: Option<String>,
    #[serde(default)]
    app_manager_level: Option<i16>,
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Serialize)]
struct NotificationAccountsResponse {
    total: i64,
    accounts: Vec<UserRow>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateNotificationAccountRequest {
    display_name: String,
    #[serde(default, deserialize_with = "deserialize_present_string")]
    bio: Option<String>,
    #[serde(default, deserialize_with = "deserialize_avatar")]
    avatar_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_present_string")]
    ex: Option<String>,
    app_manager_level: i16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppManagerLevelRequest {
    app_manager_level: i16,
}

#[derive(Serialize)]
struct NotificationSenderResult {
    user_id: SnowflakeId,
    eligible: bool,
    app_manager_level: i16,
}

#[derive(Serialize)]
struct NotificationSenderVerifyResponse {
    results: Vec<NotificationSenderResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionStatusRequest {
    session_id: SnowflakeId,
}

#[derive(Serialize)]
struct SessionStatusResponse {
    active: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionStatusBatchRequest {
    sessions: Vec<SessionStatusBatchItem>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionStatusBatchItem {
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    session_id: SnowflakeId,
    platform: String,
}

#[derive(Serialize)]
struct SessionStatusBatchResponse {
    sessions: Vec<SessionStatusBatchResult>,
}

#[derive(Serialize)]
struct SessionStatusBatchResult {
    session_id: SnowflakeId,
    active: bool,
}

async fn register(
    State(state): State<AppState>,
    payload: Result<Json<RegisterRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<RegisterResponse>), ApiError> {
    let request = parse_json(payload)?;
    let username = normalize_username(&request.username).ok_or_else(ApiError::invalid_request)?;
    if !security::password_length_valid(&request.password) {
        return Err(ApiError::invalid_request());
    }
    let display_name = request.display_name.unwrap_or_else(|| username.clone());
    if !valid_display_name(&display_name) {
        return Err(ApiError::invalid_request());
    }
    let bio = request.bio.unwrap_or_default();
    if !valid_bio(&bio) {
        return Err(ApiError::invalid_request());
    }
    if request
        .avatar_url
        .as_deref()
        .is_some_and(|value| !valid_avatar(value))
    {
        return Err(ApiError::invalid_request());
    }
    let password_hash = hash_password_offloaded(request.password.clone()).await?;
    let user_id = next_id(&state.id_generator)?;
    let user = store::insert_registration(
        &state.pool,
        user_id,
        &username,
        &display_name,
        &bio,
        request.avatar_url.as_deref(),
        &password_hash,
    )
    .await
    .map_err(|error| {
        if is_unique_violation(&error) {
            ApiError::username_taken()
        } else {
            internal_db()
        }
    })?;
    Ok((StatusCode::CREATED, Json(RegisterResponse { user })))
}

async fn login(
    State(state): State<AppState>,
    payload: Result<Json<LoginRequest>, JsonRejection>,
) -> Result<Json<LoginResponse>, ApiError> {
    let request = parse_json(payload)?;
    let username = normalize_username(&request.username).ok_or_else(ApiError::invalid_request)?;
    if !security::password_length_valid(&request.password) {
        return Err(ApiError::invalid_request());
    }
    let device = request.device.unwrap_or_default();
    let device_name = device.name.unwrap_or_default();
    let platform = device.platform.unwrap_or_default();
    if !valid_device(&device_name, 80) || !valid_device(&platform, 32) {
        return Err(ApiError::invalid_request());
    }
    let Some(user) = store::find_user_by_username(&state.pool, &username)
        .await
        .map_err(|_| internal_db())?
    else {
        let _ =
            verify_password_offloaded(request.password.clone(), state.dummy_password_hash.clone())
                .await?;
        return Err(ApiError::invalid_credentials());
    };
    if user.app_manager_level >= 3 {
        let _ =
            verify_password_offloaded(request.password.clone(), state.dummy_password_hash.clone())
                .await?;
        return Err(ApiError::invalid_credentials());
    }
    let Some(password_hash) = store::find_password_hash(&state.pool, user.id)
        .await
        .map_err(|_| internal_db())?
    else {
        let _ =
            verify_password_offloaded(request.password.clone(), state.dummy_password_hash.clone())
                .await?;
        return Err(ApiError::invalid_credentials());
    };
    if !verify_password_offloaded(request.password.clone(), password_hash).await? {
        return Err(ApiError::invalid_credentials());
    }
    let session_id = next_id(&state.id_generator)?;
    let device_id = next_id(&state.id_generator)?;
    let (access_token, access_hash) = security::issue_token_and_hash(TokenKind::Access, session_id);
    let (refresh_token, refresh_hash) =
        security::issue_token_and_hash(TokenKind::Refresh, session_id);
    let (_, access_expires_at, refresh_expires_at) = store::create_session(
        &state.pool,
        store::SessionIds {
            user_id: user.id,
            device_id,
            session_id,
        },
        &device_name,
        &platform,
        &access_hash,
        &refresh_hash,
    )
    .await
    .map_err(|_| internal_db())?;
    Ok(Json(LoginResponse {
        access_token,
        refresh_token,
        token_type: "Bearer",
        expires_in: security::ACCESS_TTL_SECONDS as u64,
        access_expires_at,
        refresh_expires_at,
        user,
    }))
}

async fn refresh(
    State(state): State<AppState>,
    payload: Result<Json<RefreshRequest>, JsonRejection>,
) -> Result<Json<RefreshResponse>, ApiError> {
    let request = parse_json(payload)?;
    let parsed = security::parse_token(&request.refresh_token, TokenKind::Refresh)
        .ok_or_else(ApiError::invalid_refresh_token)?;
    let submitted_hash = security::hash_secret(&parsed.secret);
    let (access_token, access_hash) =
        security::issue_token_and_hash(TokenKind::Access, parsed.session_id);
    let (refresh_token, refresh_hash) =
        security::issue_token_and_hash(TokenKind::Refresh, parsed.session_id);
    let outcome = store::rotate_refresh(
        &state.pool,
        parsed.session_id,
        &submitted_hash,
        &access_hash,
        &refresh_hash,
    )
    .await
    .map_err(|_| internal_db())?;
    match outcome {
        RefreshOutcome::Rotated(result) => Ok(Json(RefreshResponse {
            access_token,
            refresh_token,
            token_type: "Bearer",
            expires_in: security::ACCESS_TTL_SECONDS as u64,
            access_expires_at: result.access_expires_at,
            refresh_expires_at: result.refresh_expires_at,
        })),
        RefreshOutcome::Replayed => Err(ApiError::invalid_refresh_token()),
    }
}

async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, ApiError> {
    let token = bearer_token(&headers).ok_or_else(ApiError::unauthorized)?;
    let parsed =
        security::parse_token(token, TokenKind::Access).ok_or_else(ApiError::unauthorized)?;
    let body = body.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::payload_too_large()
        } else {
            ApiError::invalid_request()
        }
    })?;
    if !body.is_empty() && !is_json_content_type(&headers) {
        return Err(ApiError::unsupported_media_type());
    }
    let request = parse_optional_logout_request(&body)?;
    let target = request.and_then(|request| request.session_id);
    if let Some(target_session) = target {
        if target_session != parsed.session_id {
            let auth = authenticate(&state, &headers).await?;
            let found = store::revoke_owned_session(&state.pool, auth.user_id, target_session)
                .await
                .map_err(|_| internal_db())?;
            if !found {
                return Err(ApiError::session_not_found());
            }
            return Ok(StatusCode::NO_CONTENT);
        }
    }
    let hash = security::hash_secret(&parsed.secret);
    let revoked = store::revoke_current_session(&state.pool, parsed.session_id, &hash)
        .await
        .map_err(|_| internal_db())?;
    if revoked {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::unauthorized())
    }
}

async fn list_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<SessionsQuery>, QueryRejection>,
) -> Result<Json<SessionListResponse>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let Query(query) = query.map_err(|_| ApiError::invalid_request())?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_request());
    }
    let cursor_key = session_cursor_key(&state.service_tokens);
    let cursor = query
        .cursor
        .as_deref()
        .map(|raw| decode_session_cursor(raw, auth.user_id, &cursor_key))
        .transpose()?;
    let mut rows = store::list_active_sessions(
        &state.pool,
        auth.user_id,
        cursor.map(|cursor| (cursor.created_at, cursor.session_id)),
        i64::from(limit) + 1,
    )
    .await
    .map_err(|_| internal_db())?;
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|row| encode_session_cursor(auth.user_id, row.created_at, row.id, &cursor_key))
    } else {
        None
    };
    let sessions = rows
        .into_iter()
        .map(|row| SessionInfo {
            session_id: row.id,
            device_id: row.device_id,
            device_name: row.device_name,
            platform: security::normalize_platform(&row.platform),
            created_at: row.created_at,
            last_seen_at: row.last_seen_at,
            access_expires_at: row.access_expires_at,
            refresh_expires_at: row.refresh_expires_at,
            is_current: row.id == auth.session_id,
        })
        .collect();
    Ok(Json(SessionListResponse {
        current_session_id: auth.session_id,
        sessions,
        next_cursor,
    }))
}

async fn force_logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<ForceLogoutRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    if !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    let request = parse_json(payload)?;
    if request
        .platform
        .as_deref()
        .is_some_and(|platform| !security::valid_platform(platform))
    {
        return Err(ApiError::invalid_request());
    }
    let target = store::get_user(&state.pool, request.user_id)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::user_not_found)?;
    store::force_logout_sessions(&state.pool, target.id, request.platform.as_deref())
        .await
        .map_err(|_| internal_db())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn ws_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<WsTicketResponse>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let (ticket, expires_at) = store::issue_ws_ticket(&state.deps, &auth)
        .await
        .map_err(ticket_dependency)?;
    Ok(Json(WsTicketResponse {
        ticket,
        expires_at,
        expires_in: security::WS_TICKET_TTL_SECONDS,
    }))
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<UserRow>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let user = store::get_user(&state.pool, auth.user_id)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::user_not_found)?;
    Ok(Json(user))
}

async fn get_user(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<UserRow>, ApiError> {
    let _auth = authenticate(&state, &headers).await?;
    let user_id = user_id
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())?;
    let user = store::get_user(&state.pool, user_id)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::user_not_found)?;
    Ok(Json(user))
}

async fn get_user_by_username(
    State(state): State<AppState>,
    Path(raw_username): Path<String>,
    headers: HeaderMap,
) -> Result<Json<UserRow>, ApiError> {
    let _auth = authenticate(&state, &headers).await?;
    let username = normalize_username(&raw_username).ok_or_else(ApiError::invalid_request)?;
    let user = store::find_user_by_username(&state.pool, &username)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::user_not_found)?;
    Ok(Json(user))
}

async fn patch_me(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<UpdateProfileRequest>, JsonRejection>,
) -> Result<Json<UserRow>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let request = parse_json(payload)?;
    let update = parse_profile_update(request)?;
    let user = store::update_profile(
        &state.pool,
        auth.user_id,
        update.display_name,
        update.bio,
        update.avatar,
        update.ex,
    )
    .await
    .map_err(|_| internal_db())?
    .ok_or_else(ApiError::user_not_found)?;
    Ok(Json(user))
}

async fn batch_users(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<BatchUsersRequest>, JsonRejection>,
) -> Result<Json<BatchUsersResponse>, ApiError> {
    let _auth = authenticate(&state, &headers).await?;
    let request = parse_json(payload)?;
    let ids = validate_unique_user_ids(request.user_ids)?;
    let users = store::get_users(&state.pool, &ids)
        .await
        .map_err(|_| internal_db())?;
    Ok(Json(BatchUsersResponse {
        users: order_users_by_ids(users, &ids),
    }))
}

async fn online_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
    payload: Result<Json<OnlineStatusRequest>, JsonRejection>,
) -> Result<Json<OnlineStatusResponse>, ApiError> {
    let _auth = authenticate(&state, &headers).await?;
    parse_no_query(query)?;
    let request = parse_presence_json(payload)?;
    let ids = validate_presence_user_ids(request.user_ids)?;
    let existing = store::existing_user_ids(&state.pool, &ids)
        .await
        .map_err(|_| internal_db())?;
    if existing.len() != ids.len() {
        return Err(ApiError::presence_not_allowed());
    }
    let statuses = state
        .presence
        .query(&ids)
        .await
        .map_err(|_| ApiError::presence_state_unavailable())?;
    Ok(Json(OnlineStatusResponse { statuses }))
}

async fn patch_user(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    payload: Result<Json<UpdateProfileRequest>, JsonRejection>,
) -> Result<Json<UserRow>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = raw_user_id
        .parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())?;
    if target_id != auth.user_id && !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    let request = parse_json(payload)?;
    let update = parse_profile_update(request)?;
    let user = store::update_profile(
        &state.pool,
        target_id,
        update.display_name,
        update.bio,
        update.avatar,
        update.ex,
    )
    .await
    .map_err(|_| internal_db())?
    .ok_or_else(ApiError::user_not_found)?;
    Ok(Json(user))
}

async fn admin_users(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<AdminUsersQuery>, QueryRejection>,
) -> Result<Json<AdminUsersResponse>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    if !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    let Query(query) = query.map_err(|_| ApiError::invalid_request())?;
    let AdminUsersQuery {
        user_id,
        username,
        display_name_prefix,
        app_manager_level,
        cursor,
        limit,
    } = query;
    let limit = limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_request());
    }
    let username = match username {
        Some(raw) => Some(normalize_username(&raw).ok_or_else(ApiError::invalid_request)?),
        None => None,
    };
    let display_name_prefix = match display_name_prefix {
        Some(value) => {
            if !(1..=60).contains(&value.chars().count()) {
                return Err(ApiError::invalid_request());
            }
            Some(value)
        }
        None => None,
    };
    let app_manager_level = match app_manager_level {
        Some(level) if (0..=4).contains(&level) => Some(level),
        Some(_) => return Err(ApiError::invalid_request()),
        None => None,
    };
    let filters = store::AdminUserFilters {
        user_id,
        username,
        display_name_prefix,
        app_manager_level,
    };
    let fingerprint = admin_users_filter_fingerprint(&filters)?;
    let key = admin_users_cursor_key(&state.service_tokens);
    let cursor = match cursor {
        Some(raw) => Some(decode_admin_users_cursor(
            &raw,
            auth.user_id,
            &fingerprint,
            &key,
        )?),
        None => None,
    };
    let (total, mut users) =
        store::list_users_for_admin(&state.pool, &filters, cursor, i64::from(limit) + 1)
            .await
            .map_err(|_| internal_db())?;
    let has_more = users.len() > limit as usize;
    if has_more {
        users.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        users
            .last()
            .map(|user| encode_admin_users_cursor(auth.user_id, &fingerprint, user.id, &key))
    } else {
        None
    };
    Ok(Json(AdminUsersResponse {
        total,
        users,
        next_cursor,
    }))
}

async fn admin_account_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<BatchUsersRequest>, JsonRejection>,
) -> Result<Json<AccountCheckResponse>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    if !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    let request = parse_json(payload)?;
    let ids = validate_unique_user_ids(request.user_ids)?;
    let existing: HashSet<SnowflakeId> = store::existing_user_ids(&state.pool, &ids)
        .await
        .map_err(|_| internal_db())?
        .into_iter()
        .collect();
    let results = ids
        .into_iter()
        .map(|user_id| AccountCheckResult {
            user_id,
            status: if existing.contains(&user_id) {
                "registered"
            } else {
                "unregistered"
            },
        })
        .collect();
    Ok(Json(AccountCheckResponse { results }))
}

async fn update_global_recv_opt(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
    payload: Result<Json<GlobalRecvOptRequest>, JsonRejection>,
) -> Result<Json<UserRow>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    parse_no_query(query)?;
    let request = parse_json(payload)?;
    if !(0..=2).contains(&request.global_recv_msg_opt) {
        return Err(ApiError::invalid_request());
    }
    let user = store::set_global_recv_opt(&state.pool, target_id, request.global_recv_msg_opt)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::user_not_found)?;
    Ok(Json(user))
}

async fn list_commands(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<CommandListQuery>, QueryRejection>,
) -> Result<Json<CommandListResponse>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    let Query(query) = query.map_err(|_| ApiError::invalid_request())?;
    if query.command_type.is_some_and(|value| value < 0) {
        return Err(ApiError::invalid_request());
    }
    let commands = store::list_commands(&state.pool, target_id, query.command_type)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::user_not_found)?;
    Ok(Json(CommandListResponse { commands }))
}

async fn create_command(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
    payload: Result<Json<CreateCommandRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<store::CommandRow>), ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    parse_no_query(query)?;
    let request = parse_json(payload)?;
    if request.command_type < 0
        || !valid_command_uuid(&request.uuid)
        || !valid_ex(&request.value)
        || !valid_ex(&request.ex)
    {
        return Err(ApiError::invalid_request());
    }
    let outcome = store::create_command(
        &state.pool,
        target_id,
        request.command_type,
        &request.uuid,
        &request.value,
        &request.ex,
    )
    .await
    .map_err(|_| internal_db())?;
    match outcome {
        store::CreateCommandOutcome::Created(command) => Ok((StatusCode::CREATED, Json(command))),
        store::CreateCommandOutcome::Existing(command) => Ok((StatusCode::OK, Json(command))),
        store::CreateCommandOutcome::Conflict => Err(ApiError::user_command_conflict()),
        store::CreateCommandOutcome::LimitExceeded => Err(ApiError::user_command_limit_exceeded()),
        store::CreateCommandOutcome::UserNotFound => Err(ApiError::user_not_found()),
    }
}

async fn update_command(
    State(state): State<AppState>,
    Path((raw_user_id, raw_command_type, raw_command_uuid)): Path<(String, String, String)>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
    payload: Result<Json<UpdateCommandRequest>, JsonRejection>,
) -> Result<Json<store::CommandRow>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    let command_type = raw_command_type
        .parse::<i32>()
        .map_err(|_| ApiError::invalid_request())?;
    if command_type < 0 || !valid_command_uuid(&raw_command_uuid) {
        return Err(ApiError::invalid_request());
    }
    parse_no_query(query)?;
    let request = parse_json(payload)?;
    if !valid_ex(&request.value) || !valid_ex(&request.ex) {
        return Err(ApiError::invalid_request());
    }
    let outcome = store::update_command(
        &state.pool,
        target_id,
        command_type,
        &raw_command_uuid,
        &request.value,
        &request.ex,
    )
    .await
    .map_err(|_| internal_db())?;
    match outcome {
        store::UpdateCommandOutcome::Updated(command)
        | store::UpdateCommandOutcome::Unchanged(command) => Ok(Json(command)),
        store::UpdateCommandOutcome::NotFound => Err(ApiError::user_command_not_found()),
        store::UpdateCommandOutcome::UserNotFound => Err(ApiError::user_not_found()),
    }
}

async fn delete_command(
    State(state): State<AppState>,
    Path((raw_user_id, raw_command_type, raw_command_uuid)): Path<(String, String, String)>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    let command_type = raw_command_type
        .parse::<i32>()
        .map_err(|_| ApiError::invalid_request())?;
    if command_type < 0 || !valid_command_uuid(&raw_command_uuid) {
        return Err(ApiError::invalid_request());
    }
    parse_no_query(query)?;
    match store::delete_command(&state.pool, target_id, command_type, &raw_command_uuid)
        .await
        .map_err(|_| internal_db())?
    {
        store::DeleteCommandOutcome::Deleted => Ok(StatusCode::NO_CONTENT),
        store::DeleteCommandOutcome::UserNotFound => Err(ApiError::user_not_found()),
    }
}

async fn get_client_config(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
) -> Result<Json<ClientConfigGetResponse>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    parse_no_query(query)?;
    let rows = store::get_client_configs(&state.pool, target_id)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::user_not_found)?;
    let configs = rows.into_iter().collect::<BTreeMap<_, _>>();
    Ok(Json(ClientConfigGetResponse { configs }))
}

async fn put_client_config(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
    payload: Result<Json<PutClientConfigRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    parse_no_query(query)?;
    let request = parse_json(payload)?;
    let configs = request.configs.0;
    if !(1..=64).contains(&configs.len()) {
        return Err(ApiError::invalid_request());
    }
    if configs
        .iter()
        .any(|(key, value)| !valid_client_config_key(key) || !valid_ex(value))
    {
        return Err(ApiError::invalid_request());
    }
    match store::upsert_client_configs(&state.pool, target_id, &configs)
        .await
        .map_err(|_| internal_db())?
    {
        store::ClientConfigWriteOutcome::Updated => Ok(StatusCode::NO_CONTENT),
        store::ClientConfigWriteOutcome::UserNotFound => Err(ApiError::user_not_found()),
    }
}

async fn delete_client_config(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
    payload: Result<Json<DeleteClientConfigRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    parse_no_query(query)?;
    let request = parse_json(payload)?;
    if !(1..=64).contains(&request.keys.len()) {
        return Err(ApiError::invalid_request());
    }
    let mut seen = HashSet::with_capacity(request.keys.len());
    if request
        .keys
        .iter()
        .any(|key| !valid_client_config_key(key) || !seen.insert(key.as_str()))
    {
        return Err(ApiError::invalid_request());
    }
    match store::delete_client_configs(&state.pool, target_id, &request.keys)
        .await
        .map_err(|_| internal_db())?
    {
        store::ClientConfigWriteOutcome::Updated => Ok(StatusCode::NO_CONTENT),
        store::ClientConfigWriteOutcome::UserNotFound => Err(ApiError::user_not_found()),
    }
}

async fn page_client_config(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<ClientConfigPageQuery>, QueryRejection>,
) -> Result<Json<ClientConfigPageResponse>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    authorize_self_or_admin(&state, &auth, target_id)?;
    let Query(query) = query.map_err(|_| ApiError::invalid_request())?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_request());
    }
    let key = match query.key {
        Some(value) => {
            if !valid_client_config_key(&value) {
                return Err(ApiError::invalid_request());
            }
            Some(value)
        }
        None => None,
    };
    let fingerprint = client_config_page_filter_fingerprint(key.as_deref())?;
    let signing_key = client_config_cursor_key(&state.service_tokens);
    let cursor = match query.cursor {
        Some(raw) => Some(decode_client_config_cursor(
            &raw,
            auth.user_id,
            target_id,
            &fingerprint,
            &signing_key,
        )?),
        None => None,
    };
    let (total, mut configs) = store::list_client_configs_for_user(
        &state.pool,
        target_id,
        key.as_deref(),
        cursor.as_deref(),
        i64::from(limit) + 1,
    )
    .await
    .map_err(|_| internal_db())?
    .ok_or_else(ApiError::user_not_found)?;
    let has_more = configs.len() > limit as usize;
    if has_more {
        configs.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        configs.last().map(|config| {
            encode_client_config_cursor(
                auth.user_id,
                target_id,
                &fingerprint,
                &config.config_key,
                &signing_key,
            )
        })
    } else {
        None
    };
    Ok(Json(ClientConfigPageResponse {
        total,
        configs,
        next_cursor,
    }))
}

async fn admin_notification_accounts(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<NotificationAccountsQuery>, QueryRejection>,
) -> Result<Json<NotificationAccountsResponse>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    if !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    let Query(query) = query.map_err(|_| ApiError::invalid_request())?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_request());
    }
    let display_name_prefix = match query.display_name_prefix {
        Some(value) => {
            if !(1..=60).contains(&value.chars().count()) {
                return Err(ApiError::invalid_request());
            }
            Some(value)
        }
        None => None,
    };
    let app_manager_level = match query.app_manager_level {
        Some(level) if level == 3 || level == 4 => Some(level),
        Some(_) => return Err(ApiError::invalid_request()),
        None => None,
    };
    let filters = store::NotificationAccountFilters {
        user_id: query.user_id,
        display_name_prefix,
        app_manager_level,
        excluded_user_ids: state.admin_user_ids.iter().copied().collect(),
    };
    let fingerprint = notification_accounts_filter_fingerprint(&filters)?;
    let key = notification_accounts_cursor_key(&state.service_tokens);
    let cursor = match query.cursor {
        Some(raw) => Some(decode_admin_users_cursor(
            &raw,
            auth.user_id,
            &fingerprint,
            &key,
        )?),
        None => None,
    };
    let (total, mut accounts) = store::list_notification_accounts_for_admin(
        &state.pool,
        &filters,
        cursor,
        i64::from(limit) + 1,
    )
    .await
    .map_err(|_| internal_db())?;
    let has_more = accounts.len() > limit as usize;
    if has_more {
        accounts.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        accounts
            .last()
            .map(|account| encode_admin_users_cursor(auth.user_id, &fingerprint, account.id, &key))
    } else {
        None
    };
    Ok(Json(NotificationAccountsResponse {
        total,
        accounts,
        next_cursor,
    }))
}

async fn get_notification_account(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
) -> Result<Json<UserRow>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    if !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    let target_id = parse_path_user_id(&raw_user_id)?;
    parse_no_query(query)?;
    let user = store::get_user(&state.pool, target_id)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::notification_account_not_found)?;
    if user.app_manager_level < 2 {
        return Err(ApiError::notification_account_not_found());
    }
    Ok(Json(user))
}

async fn create_notification_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
    payload: Result<Json<CreateNotificationAccountRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<UserRow>), ApiError> {
    let auth = authenticate(&state, &headers).await?;
    if !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    parse_no_query(query)?;
    let request = parse_json(payload)?;
    if !valid_display_name(&request.display_name) || !(3..=4).contains(&request.app_manager_level) {
        return Err(ApiError::invalid_request());
    }
    let bio = request.bio.unwrap_or_default();
    if !valid_bio(&bio) {
        return Err(ApiError::invalid_request());
    }
    let ex = request.ex.unwrap_or_default();
    if !valid_ex(&ex) {
        return Err(ApiError::invalid_request());
    }
    let avatar_url = match request.avatar_url {
        None => None,
        Some(None) => None,
        Some(Some(value)) if valid_avatar(&value) => Some(value),
        Some(Some(_)) => return Err(ApiError::invalid_request()),
    };
    let user_id = next_id(&state.id_generator)?;
    let username = format!("notify_{}", &random_correlation_id()[..24]);
    let user = store::insert_notification_account(
        &state.pool,
        store::NewNotificationAccount {
            user_id,
            username,
            display_name: request.display_name,
            bio,
            avatar_url,
            ex,
            app_manager_level: request.app_manager_level,
        },
    )
    .await
    .map_err(|_| internal_db())?;
    Ok((StatusCode::CREATED, Json(user)))
}

async fn update_app_manager_level(
    State(state): State<AppState>,
    Path(raw_user_id): Path<String>,
    headers: HeaderMap,
    query: Result<Query<EmptyQuery>, QueryRejection>,
    payload: Result<Json<AppManagerLevelRequest>, JsonRejection>,
) -> Result<Json<UserRow>, ApiError> {
    let auth = authenticate(&state, &headers).await?;
    if !state.is_admin(auth.user_id) {
        return Err(ApiError::forbidden());
    }
    let target_id = parse_path_user_id(&raw_user_id)?;
    parse_no_query(query)?;
    let request = parse_json(payload)?;
    if !(0..=4).contains(&request.app_manager_level) {
        return Err(ApiError::invalid_request());
    }
    let outcome = store::set_app_manager_level(&state.pool, target_id, request.app_manager_level)
        .await
        .map_err(|_| internal_db())?;
    match outcome {
        store::SetAppManagerLevelOutcome::Updated(user) => Ok(Json(user)),
        store::SetAppManagerLevelOutcome::UserNotFound => Err(ApiError::user_not_found()),
        store::SetAppManagerLevelOutcome::InteractiveStatePresent => {
            Err(ApiError::interactive_state_present())
        }
    }
}

async fn internal_verify_notification_senders(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<BatchUsersRequest>, JsonRejection>,
) -> Result<Json<NotificationSenderVerifyResponse>, ApiError> {
    require_caller(caller, &[ServiceCaller::Collaboration])?;
    let request = parse_json(payload)?;
    let ids = validate_unique_user_ids(request.user_ids)?;
    let rows = store::app_manager_levels(&state.pool, &ids)
        .await
        .map_err(|_| internal_db())?;
    let levels: HashMap<SnowflakeId, i16> = rows.into_iter().collect();
    let mut results = Vec::with_capacity(ids.len());
    for user_id in ids {
        let Some(level) = levels.get(&user_id).copied() else {
            return Err(ApiError::user_not_found());
        };
        results.push(NotificationSenderResult {
            user_id,
            eligible: level >= 2,
            app_manager_level: level,
        });
    }
    Ok(Json(NotificationSenderVerifyResponse { results }))
}

async fn internal_verify_session(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<AccessTokenRequest>, JsonRejection>,
) -> Result<Json<AuthContext>, ApiError> {
    require_caller(
        caller,
        &[
            ServiceCaller::Collaboration,
            ServiceCaller::Realtime,
            ServiceCaller::Files,
            ServiceCaller::Social,
            ServiceCaller::Notifications,
            ServiceCaller::Dictation,
        ],
    )?;
    let request = parse_json(payload)?;
    let parsed = security::parse_token(&request.access_token, TokenKind::Access)
        .ok_or_else(ApiError::unauthorized)?;
    let hash = security::hash_secret(&parsed.secret);
    let context = store::verify_access_session(&state.pool, parsed.session_id, &hash)
        .await
        .map_err(|_| internal_db())?
        .ok_or_else(ApiError::unauthorized)?;
    Ok(Json(context))
}

async fn internal_verify_platform_admin(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<PlatformAdminVerifyRequest>, JsonRejection>,
) -> Result<Json<PlatformAdminVerifyResponse>, ApiError> {
    require_caller(caller, &[ServiceCaller::Collaboration])?;
    let request = parse_json(payload)?;
    Ok(Json(PlatformAdminVerifyResponse {
        is_platform_admin: state.is_admin(request.user_id),
    }))
}

async fn internal_verify_ws_ticket(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<TicketRequest>, JsonRejection>,
) -> Result<Json<store::TicketContext>, ApiError> {
    require_caller(caller, &[ServiceCaller::Realtime])?;
    let request = parse_json(payload)?;
    let context = store::consume_ws_ticket(&state.deps, &state.pool, &request.ticket)
        .await
        .map_err(ticket_dependency)?
        .ok_or_else(ApiError::unauthorized)?;
    Ok(Json(context))
}

async fn internal_batch_users(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<BatchUsersRequest>, JsonRejection>,
) -> Result<Json<BatchUsersResponse>, ApiError> {
    require_caller(
        caller,
        &[ServiceCaller::Collaboration, ServiceCaller::Realtime],
    )?;
    let request = parse_json(payload)?;
    if request.user_ids.len() > 100 {
        return Err(ApiError::invalid_request());
    }
    let mut ids = Vec::new();
    for id in request.user_ids {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let users = store::get_users(&state.pool, &ids)
        .await
        .map_err(|_| internal_db())?;
    let mut by_id: HashMap<SnowflakeId, UserRow> =
        users.into_iter().map(|user| (user.id, user)).collect();
    let users = ids.into_iter().filter_map(|id| by_id.remove(&id)).collect();
    Ok(Json(BatchUsersResponse { users }))
}

async fn internal_sync_commands(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    Path(raw_user_id): Path<String>,
    query: Result<Query<InternalCommandPageQuery>, QueryRejection>,
) -> Result<Json<InternalCommandPageResponse>, ApiError> {
    require_caller(caller, &[ServiceCaller::Collaboration])?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    let Query(query) = query.map_err(|_| ApiError::invalid_request())?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(ApiError::invalid_request());
    }
    let after = match (query.after_type, query.after_uuid) {
        (None, None) => None,
        (Some(command_type), Some(command_uuid))
            if command_type >= 0 && valid_command_uuid(&command_uuid) =>
        {
            Some((command_type, command_uuid))
        }
        _ => return Err(ApiError::invalid_request()),
    };
    let mut commands = store::list_commands_page(
        &state.pool,
        target_id,
        after
            .as_ref()
            .map(|(command_type, command_uuid)| (*command_type, command_uuid.as_str())),
        i64::from(limit) + 1,
    )
    .await
    .map_err(|_| internal_db())?
    .ok_or_else(ApiError::user_not_found)?;
    let has_more = commands.len() > limit as usize;
    if has_more {
        commands.truncate(limit as usize);
    }
    let (next_after_type, next_after_uuid) = if has_more {
        commands.last().map_or((None, None), |command| {
            (
                Some(command.command_type),
                Some(command.command_uuid.clone()),
            )
        })
    } else {
        (None, None)
    };
    Ok(Json(InternalCommandPageResponse {
        commands,
        has_more,
        next_after_type,
        next_after_uuid,
    }))
}

async fn internal_sync_client_configs(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    Path(raw_user_id): Path<String>,
    query: Result<Query<InternalClientConfigPageQuery>, QueryRejection>,
) -> Result<Json<InternalClientConfigPageResponse>, ApiError> {
    require_caller(caller, &[ServiceCaller::Collaboration])?;
    let target_id = parse_path_user_id(&raw_user_id)?;
    let Query(query) = query.map_err(|_| ApiError::invalid_request())?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(ApiError::invalid_request());
    }
    if query
        .after_key
        .as_deref()
        .is_some_and(|key| !valid_client_config_key(key))
    {
        return Err(ApiError::invalid_request());
    }
    let (_, mut configs) = store::list_client_configs_for_user(
        &state.pool,
        target_id,
        None,
        query.after_key.as_deref(),
        i64::from(limit) + 1,
    )
    .await
    .map_err(|_| internal_db())?
    .ok_or_else(ApiError::user_not_found)?;
    let has_more = configs.len() > limit as usize;
    if has_more {
        configs.truncate(limit as usize);
    }
    let next_after_key = if has_more {
        configs.last().map(|config| config.config_key.clone())
    } else {
        None
    };
    Ok(Json(InternalClientConfigPageResponse {
        configs,
        has_more,
        next_after_key,
    }))
}

async fn internal_receive_settings(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<ReceiveSettingsRequest>, JsonRejection>,
) -> Result<Json<ReceiveSettingsResponse>, ApiError> {
    require_caller(
        caller,
        &[ServiceCaller::Realtime, ServiceCaller::Notifications],
    )?;
    let request = parse_json(payload)?;
    let ids = validate_unique_user_ids_with_limit(request.user_ids, 1000)?;
    let rows = store::global_recv_settings(&state.pool, &ids)
        .await
        .map_err(|_| internal_db())?;
    let mut by_id: HashMap<SnowflakeId, i16> = rows.into_iter().collect();
    let mut users = Vec::with_capacity(ids.len());
    for user_id in ids {
        let Some(global_recv_msg_opt) = by_id.remove(&user_id) else {
            return Err(ApiError::user_not_found());
        };
        users.push(ReceiveSettingsUser {
            user_id,
            global_recv_msg_opt,
        });
    }
    Ok(Json(ReceiveSettingsResponse { users }))
}

async fn internal_session_status(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<SessionStatusRequest>, JsonRejection>,
) -> Result<Json<SessionStatusResponse>, ApiError> {
    require_caller(caller, &[ServiceCaller::Realtime, ServiceCaller::Dictation])?;
    let request = parse_json(payload)?;
    let active = store::session_is_active(&state.pool, request.session_id)
        .await
        .map_err(|_| internal_db())?;
    Ok(Json(SessionStatusResponse { active }))
}

async fn internal_session_status_batch(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<SessionStatusBatchRequest>, JsonRejection>,
) -> Result<Json<SessionStatusBatchResponse>, ApiError> {
    require_caller(caller, &[ServiceCaller::Notifications])?;
    session_status_batch(&state, parse_json(payload)?, 1000).await
}

async fn internal_rtc_session_status_batch(
    State(state): State<AppState>,
    Extension(caller): Extension<ServiceCaller>,
    payload: Result<Json<SessionStatusBatchRequest>, JsonRejection>,
) -> Result<Json<SessionStatusBatchResponse>, ApiError> {
    require_caller(caller, &[ServiceCaller::Collaboration])?;
    session_status_batch(&state, parse_json(payload)?, RTC_SESSION_STATUS_BATCH_LIMIT).await
}

async fn session_status_batch(
    state: &AppState,
    request: SessionStatusBatchRequest,
    max_sessions: usize,
) -> Result<Json<SessionStatusBatchResponse>, ApiError> {
    if request.sessions.is_empty() || request.sessions.len() > max_sessions {
        return Err(ApiError::invalid_request());
    }
    let mut ids = Vec::with_capacity(request.sessions.len());
    let mut seen = HashSet::with_capacity(request.sessions.len());
    for item in &request.sessions {
        if !security::valid_platform(&item.platform) || !seen.insert(item.session_id) {
            return Err(ApiError::invalid_request());
        }
        ids.push(item.session_id);
    }
    let rows = store::session_batch_rows(&state.pool, &ids)
        .await
        .map_err(|_| {
            tracing::error!(code = "identity_store_error");
            ApiError::dependency_unavailable()
        })?;
    let by_id: HashMap<SnowflakeId, store::SessionBatchRow> =
        rows.into_iter().map(|row| (row.id, row)).collect();
    let sessions = request
        .sessions
        .into_iter()
        .map(|item| {
            let active = by_id.get(&item.session_id).is_some_and(|row| {
                row.active
                    && row.user_id == item.user_id
                    && row.device_id == item.device_id
                    && security::normalize_platform(&row.platform) == item.platform
            });
            SessionStatusBatchResult {
                session_id: item.session_id,
                active,
            }
        })
        .collect();
    Ok(Json(SessionStatusBatchResponse { sessions }))
}
