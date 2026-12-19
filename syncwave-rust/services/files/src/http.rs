use crate::{
    config::FilesSettings,
    error::ApiError,
    identity::AuthenticatedUser,
    objects,
    service::{
        sanitize_filename, AccessUrlRequest, AccessUrlView, BoxError, FilesService,
        FormCompleteRequest, FormInitiateView, MultipartCompleteRequest, MultipartInitiateView,
        MultipartSignRequest, MultipartSignView, ObjectInitiateRequest, PartLimitView,
        PartSizeRequest, PartSizeView, ReserveRequest, UploadPurpose, UploadStateView,
        MAX_METADATA_ITEMS,
    },
    sticker_catalog,
    store::FileView,
};
use axum::{
    body::Body,
    extract::{
        rejection::{JsonRejection, QueryRejection}, DefaultBodyLimit, Extension, Path as AxumPath,
        Query, RawQuery, Request, State,
    },
    http::{
        header::{
            AUTHORIZATION, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG,
            IF_NONE_MATCH, IF_RANGE, LOCATION, RANGE,
        },
        HeaderMap, HeaderValue, StatusCode,
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::StreamExt;
use object_store::GetRange;
use serde::Deserialize;
use std::sync::Arc;
use syncwave_platform::{health::Dependencies, id::SnowflakeId, SafeError};

const BODY_LIMIT_BYTES: usize = 64 * 1024;

pub(crate) async fn build_service(deps: Arc<Dependencies>) -> Result<FilesService, SafeError> {
    let settings = FilesSettings::from_env()?;
    let store = objects::build_store(&settings.s3)?;
    objects::probe(store.as_ref())
        .await
        .map_err(|_| SafeError("files_object_storage_startup_failed"))?;
    let pool = deps
        .postgres
        .clone()
        .ok_or(SafeError("files_requires_postgres"))?;
    let service = FilesService::new(pool, settings, store.clone())?;
    deps.register_probe(objects::health_probe(store));
    Ok(service)
}

pub(crate) fn router(service: FilesService) -> Router {
    let limited = Router::new()
        .route("/v1/files/metadata", post(metadata_batch))
        .route("/v1/files/{file_id}", get(get_file))
        .route("/v1/files/{file_id}/content", get(get_content))
        .route("/v1/files/{file_id}/thumbnail", get(get_thumbnail))
        .route("/v1/sticker-packs", get(list_sticker_packs))
        .route("/v1/sticker-packs/items/{file_id}/thumbnail", get(get_sticker_pack_thumbnail))
        .route("/v1/object/part-limit", get(object_part_limit))
        .route("/v1/object/part-size", post(object_part_size))
        .route(
            "/v1/object/multipart/initiate",
            post(object_multipart_initiate),
        )
        .route("/v1/object/multipart/sign", post(object_multipart_sign))
        .route(
            "/v1/object/multipart/complete",
            post(object_multipart_complete),
        )
        .route("/v1/object/form/initiate", post(object_form_initiate))
        .route("/v1/object/form/complete", post(object_form_complete))
        .route(
            "/v1/object/uploads/{upload_id}",
            get(object_upload_state).delete(object_abort_upload),
        )
        .route("/v1/object/access-url", post(object_access_url))
        .route("/v1/object/redirect/{file_id}", get(object_redirect))
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES));
    let upload = Router::new()
        .route("/v1/files", post(upload))
        .layer(DefaultBodyLimit::disable());
    let external = limited
        .merge(upload)
        .route_layer(middleware::from_fn_with_state(
            service.clone(),
            external_auth,
        ))
        .with_state(service.clone());
    let internal = Router::new()
        .route("/internal/v1/files/references/reserve", post(reserve))
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
        .with_state(service);
    Router::new()
        .merge(external)
        .merge(internal)
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}

async fn method_not_allowed() -> ApiError {
    ApiError::method_not_allowed()
}

async fn external_auth(
    State(state): State<FilesService>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers())
        .map(str::to_string)
        .ok_or_else(ApiError::unauthorized)?;
    let user = state.authenticate(&token).await.map_err(ApiError::from)?;
    request.extensions_mut().insert(user);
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

fn parse_id(raw: &str) -> Result<SnowflakeId, ApiError> {
    raw.parse::<SnowflakeId>()
        .map_err(|_| ApiError::invalid_request())
}

fn grant_header(headers: &HeaderMap) -> Result<Option<&str>, ApiError> {
    match headers.get("x-syncwave-file-grant") {
        None => Ok(None),
        Some(value) => value
            .to_str()
            .map(Some)
            .map_err(|_| ApiError::file_not_found()),
    }
}

fn percent_decode(raw: &str) -> Option<Vec<u8>> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                if index + 2 >= bytes.len() {
                    return None;
                }
                let high = (bytes[index + 1] as char).to_digit(16)?;
                let low = (bytes[index + 2] as char).to_digit(16)?;
                out.push(((high << 4) | low) as u8);
                index += 3;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    Some(out)
}

fn parse_filename(headers: &HeaderMap) -> Result<String, ApiError> {
    let Some(value) = headers.get("x-syncwave-filename") else {
        return Ok("file".to_string());
    };
    let raw = value.to_str().map_err(|_| ApiError::invalid_filename())?;
    if raw.len() > 1024 {
        return Err(ApiError::invalid_filename());
    }
    let decoded = percent_decode(raw).ok_or_else(ApiError::invalid_filename)?;
    let decoded = String::from_utf8(decoded).map_err(|_| ApiError::invalid_filename())?;
    Ok(sanitize_filename(&decoded))
}

fn parse_content_length(headers: &HeaderMap) -> Result<u64, ApiError> {
    let Some(value) = headers.get(CONTENT_LENGTH) else {
        return Err(ApiError::length_required());
    };
    let raw = value.to_str().map_err(|_| ApiError::invalid_request())?;
    raw.parse::<u64>().map_err(|_| ApiError::invalid_request())
}

fn percent_encode_rfc5987(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            )
        {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn content_disposition(inline: bool, name: &str) -> String {
    let kind = if inline { "inline" } else { "attachment" };
    let fallback: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_graphic() && !matches!(character, '"' | '\\' | ';') {
                character
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let fallback = if fallback.is_empty() {
        "file".to_string()
    } else {
        fallback
    };
    format!(
        "{kind}; filename=\"{fallback}\"; filename*=UTF-8''{}",
        percent_encode_rfc5987(name)
    )
}

fn etag_matches(header: Option<&str>, etag: &str) -> bool {
    let Some(value) = header else {
        return false;
    };
    value.split(',').any(|candidate| {
        let candidate = candidate.trim();
        candidate == "*"
            || candidate.trim_start_matches("W/").trim() == etag.trim_start_matches("W/").trim()
    })
}

fn if_range_matches(header: Option<&str>, etag: &str) -> bool {
    header.is_some_and(|value| value.trim() == etag)
}

fn parse_range(value: &str, size: u64) -> Result<(u64, u64), ()> {
    let spec = value.strip_prefix("bytes=").ok_or(())?;
    if spec.contains(',') {
        return Err(());
    }
    if size == 0 {
        return Err(());
    }
    let (start_raw, end_raw) = spec.split_once('-').ok_or(())?;
    if start_raw.is_empty() {
        let suffix = end_raw.parse::<u64>().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let start = size.saturating_sub(suffix);
        return Ok((start, size - 1));
    }
    let start = start_raw.parse::<u64>().map_err(|_| ())?;
    if start >= size {
        return Err(());
    }
    let end = if end_raw.is_empty() {
        size - 1
    } else {
        let end = end_raw.parse::<u64>().map_err(|_| ())?;
        if end < start {
            return Err(());
        }
        end.min(size - 1)
    };
    Ok((start, end))
}

async fn upload(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    headers: HeaderMap,
    request: Request,
) -> Result<impl IntoResponse, ApiError> {
    let purpose = headers
        .get("x-syncwave-purpose")
        .and_then(|value| value.to_str().ok())
        .ok_or_else(ApiError::invalid_purpose)?;
    if UploadPurpose::parse(purpose).is_none() {
        return Err(ApiError::invalid_purpose());
    }
    let name = parse_filename(&headers)?;
    let declared = parse_content_length(&headers)?;
    let stream = request
        .into_body()
        .into_data_stream()
        .map(|item| item.map_err(|error| -> BoxError { Box::new(error) }));
    let view = state
        .upload(&user, purpose, name, declared, stream)
        .await
        .map_err(ApiError::from)?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn get_file(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    AxumPath(raw_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<FileView>, ApiError> {
    let file_id = parse_id(&raw_id)?;
    let grant = grant_header(&headers)?;
    let view = state
        .single_view(&user, file_id, grant)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MetadataRequest {
    items: Vec<MetadataItem>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MetadataItem {
    file_id: SnowflakeId,
    #[serde(default)]
    grant: Option<String>,
}

async fn metadata_batch(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<MetadataRequest>, JsonRejection>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let request = parse_json(payload)?;
    if request.items.len() > MAX_METADATA_ITEMS {
        return Err(ApiError::invalid_request());
    }
    let items: Vec<(SnowflakeId, Option<String>)> = request
        .items
        .into_iter()
        .map(|item| (item.file_id, item.grant))
        .collect();
    let views = state
        .metadata_batch(&user, &items)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!({ "files": views })))
}

fn security_headers(builder: axum::http::response::Builder) -> axum::http::response::Builder {
    builder
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", "default-src 'none'; sandbox")
        .header("referrer-policy", "no-referrer")
        .header("cache-control", "private, no-store")
}

fn not_modified(etag: &str) -> Result<Response, ApiError> {
    security_headers(Response::builder().status(StatusCode::NOT_MODIFIED))
        .header(ETAG, etag)
        .body(Body::empty())
        .map_err(|_| ApiError::internal())
}

fn range_not_satisfiable(etag: &str, size: i64) -> Result<Response, ApiError> {
    security_headers(Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE))
        .header(ETAG, etag)
        .header(CONTENT_RANGE, format!("bytes */{size}"))
        .body(Body::empty())
        .map_err(|_| ApiError::internal())
}

async fn get_content(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    AxumPath(raw_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file_id = parse_id(&raw_id)?;
    let grant = grant_header(&headers)?;
    let row = state
        .read_file(&user, file_id, grant)
        .await
        .map_err(ApiError::from)?;
    let safe_bitmap = row.is_safe_bitmap();
    let content_type = if safe_bitmap || row.is_safe_moment_video() {
        row.content_type
            .clone()
            .unwrap_or_else(|| "application/octet-stream".to_string())
    } else {
        "application/octet-stream".to_string()
    };
    let etag = format!("\"f{}\"", file_id.get());
    if etag_matches(
        headers
            .get(IF_NONE_MATCH)
            .and_then(|value| value.to_str().ok()),
        &etag,
    ) {
        return not_modified(&etag);
    }
    let size = row.size;
    let range_header = headers
        .get(RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let if_range = headers.get(IF_RANGE).and_then(|value| value.to_str().ok());
    let allow_range = if_range
        .map(|value| if_range_matches(Some(value), &etag))
        .unwrap_or(true);
    let effective_range = match &range_header {
        Some(value) if allow_range => match parse_range(value, size as u64) {
            Ok(range) => Some(range),
            Err(()) => return range_not_satisfiable(&etag, size),
        },
        _ => None,
    };
    let (status, content_length, get_range) = match effective_range {
        Some((start, end)) => (
            StatusCode::PARTIAL_CONTENT,
            end - start + 1,
            Some(GetRange::Bounded(start..end + 1)),
        ),
        None => (StatusCode::OK, size as u64, None),
    };
    let original = objects::original_path(file_id);
    let (stream_size, stream) =
        match objects::get_stream(state.store.as_ref(), &original, get_range).await {
            Ok(value) => value,
            Err(error) => {
                if objects::is_not_found(&error) {
                    tracing::error!(code = "files_object_missing_ready", file_id = %file_id);
                    return Err(ApiError::internal());
                }
                tracing::error!(code = "files_object_read_failed", file_id = %file_id);
                return Err(ApiError::dependency_unavailable());
            }
        };
    if stream_size != size as u64 {
        tracing::error!(code = "files_object_size_mismatch", file_id = %file_id);
        return Err(ApiError::internal());
    }
    let mut builder = security_headers(Response::builder().status(status))
        .header(CONTENT_TYPE, content_type.clone())
        .header(
            CONTENT_DISPOSITION,
            content_disposition(safe_bitmap, &row.name),
        )
        .header(CONTENT_LENGTH, content_length.to_string())
        .header(ETAG, etag)
        .header("accept-ranges", "bytes");
    if let Some((start, end)) = effective_range {
        builder = builder.header(CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    builder
        .body(Body::from_stream(stream))
        .map_err(|_| ApiError::internal())
}

async fn get_thumbnail(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    AxumPath(raw_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file_id = parse_id(&raw_id)?;
    let grant = grant_header(&headers)?;
    let row = state
        .read_file(&user, file_id, grant)
        .await
        .map_err(ApiError::from)?;
    thumbnail_response(&state, row, &headers).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StickerPackQuery {
    after: Option<SnowflakeId>,
    limit: Option<i64>,
}

async fn list_sticker_packs(
    State(state): State<FilesService>,
    Extension(_user): Extension<AuthenticatedUser>,
    query: Result<Query<StickerPackQuery>, QueryRejection>,
) -> Result<Json<sticker_catalog::StickerPage>, ApiError> {
    let Query(params) = query.map_err(|_| ApiError::invalid_request())?;
    sticker_catalog::list(&state.pool, params.after, params.limit)
        .await.map(Json).map_err(ApiError::from)
}

async fn get_sticker_pack_thumbnail(
    State(state): State<FilesService>,
    Extension(_user): Extension<AuthenticatedUser>,
    AxumPath(raw_id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file_id = parse_id(&raw_id)?;
    let row = sticker_catalog::preview_file(&state, file_id).await.map_err(ApiError::from)?;
    thumbnail_response(&state, row, &headers).await
}

async fn thumbnail_response(
    state: &FilesService,
    row: crate::store::FileRow,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let file_id = row.id;
    if !row.has_thumbnail || !row.is_safe_bitmap() {
        return Err(ApiError::file_not_found());
    }
    let etag = format!("\"f{}-t1\"", file_id.get());
    if etag_matches(
        headers
            .get(IF_NONE_MATCH)
            .and_then(|value| value.to_str().ok()),
        &etag,
    ) {
        return not_modified(&etag);
    }
    let path = objects::thumbnail_path(file_id);
    let (size, stream) = match objects::get_stream(state.store.as_ref(), &path, None).await {
        Ok(value) => value,
        Err(error) => {
            if objects::is_not_found(&error) {
                tracing::error!(code = "files_object_missing_ready", file_id = %file_id);
                return Err(ApiError::internal());
            }
            tracing::error!(code = "files_object_read_failed", file_id = %file_id);
            return Err(ApiError::dependency_unavailable());
        }
    };
    let builder = security_headers(Response::builder().status(StatusCode::OK))
        .header(CONTENT_TYPE, "image/png")
        .header(CONTENT_DISPOSITION, content_disposition(true, &row.name))
        .header(CONTENT_LENGTH, size.to_string())
        .header(ETAG, etag);
    builder
        .body(Body::from_stream(stream))
        .map_err(|_| ApiError::internal())
}

fn single_query_value(raw: Option<String>, allowed: &str) -> Result<Option<String>, ApiError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let mut value = None;
    for (name, item) in url::form_urlencoded::parse(raw.as_bytes()) {
        if name.as_ref() != allowed || value.is_some() {
            return Err(ApiError::invalid_request());
        }
        value = Some(item.into_owned());
    }
    Ok(value)
}

async fn object_part_limit(
    State(state): State<FilesService>,
    RawQuery(query): RawQuery,
) -> Result<Json<PartLimitView>, ApiError> {
    let purpose = single_query_value(query, "purpose")?.ok_or_else(ApiError::invalid_purpose)?;
    state
        .object_part_limit(&purpose)
        .map(Json)
        .map_err(ApiError::from)
}

async fn object_part_size(
    State(state): State<FilesService>,
    payload: Result<Json<PartSizeRequest>, JsonRejection>,
) -> Result<Json<PartSizeView>, ApiError> {
    let request = parse_json(payload)?;
    state
        .object_part_size(&request)
        .map(Json)
        .map_err(ApiError::from)
}

async fn object_multipart_initiate(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<ObjectInitiateRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<MultipartInitiateView>), ApiError> {
    let request = parse_json(payload)?;
    let view = state
        .object_multipart_initiate(&user, request)
        .await
        .map_err(ApiError::from)?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn object_multipart_sign(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<MultipartSignRequest>, JsonRejection>,
) -> Result<Json<MultipartSignView>, ApiError> {
    let request = parse_json(payload)?;
    let view = state
        .object_multipart_sign(&user, request)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(view))
}

async fn object_multipart_complete(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<MultipartCompleteRequest>, JsonRejection>,
) -> Result<Json<FileView>, ApiError> {
    let request = parse_json(payload)?;
    let view = state
        .object_multipart_complete(&user, request)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(view))
}

async fn object_form_initiate(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<ObjectInitiateRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<FormInitiateView>), ApiError> {
    let request = parse_json(payload)?;
    let view = state
        .object_form_initiate(&user, request)
        .await
        .map_err(ApiError::from)?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn object_form_complete(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    payload: Result<Json<FormCompleteRequest>, JsonRejection>,
) -> Result<Json<FileView>, ApiError> {
    let request = parse_json(payload)?;
    let view = state
        .object_form_complete(&user, request)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(view))
}

async fn object_upload_state(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    AxumPath(raw_upload_id): AxumPath<String>,
) -> Result<Json<UploadStateView>, ApiError> {
    let upload_id = parse_id(&raw_upload_id)?;
    let view = state
        .object_upload_state(&user, upload_id)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(view))
}

async fn object_abort_upload(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    AxumPath(raw_upload_id): AxumPath<String>,
) -> Result<StatusCode, ApiError> {
    let upload_id = parse_id(&raw_upload_id)?;
    state
        .object_abort_upload(&user, upload_id)
        .await
        .map_err(ApiError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn object_access_url(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    headers: HeaderMap,
    payload: Result<Json<AccessUrlRequest>, JsonRejection>,
) -> Result<Json<AccessUrlView>, ApiError> {
    let request = parse_json(payload)?;
    let grant = grant_header(&headers)?;
    let view = state
        .object_access_url(&user, request, grant)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(view))
}

async fn object_redirect(
    State(state): State<FilesService>,
    Extension(user): Extension<AuthenticatedUser>,
    AxumPath(raw_file_id): AxumPath<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file_id = parse_id(&raw_file_id)?;
    let variant = single_query_value(query, "variant")?;
    let grant = grant_header(&headers)?;
    let view = state
        .object_access_url(&user, AccessUrlRequest { file_id, variant }, grant)
        .await
        .map_err(ApiError::from)?;
    object_redirect_response(&view.url)
}

fn object_redirect_response(url: &str) -> Result<Response, ApiError> {
    let location = HeaderValue::from_str(url).map_err(|_| ApiError::internal())?;
    Response::builder()
        .status(StatusCode::FOUND)
        .header(LOCATION, location)
        .header("cache-control", "no-store")
        .header("x-content-type-options", "nosniff")
        .body(Body::empty())
        .map_err(|_| ApiError::internal())
}

async fn reserve(
    State(state): State<FilesService>,
    headers: HeaderMap,
    payload: Result<Json<ReserveRequest>, JsonRejection>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let token = bearer_token(&headers)
        .map(str::to_string)
        .ok_or_else(ApiError::unauthorized)?;
    let request = parse_json(payload)?;
    let references = state
        .reserve(&token, request)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(serde_json::json!({ "references": references })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_sanitization_is_safe_and_bounded() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(sanitize_filename("...."), "file");
        assert_eq!(sanitize_filename(""), "file");
        assert_eq!(sanitize_filename("a\r\nb"), "a__b");
        assert_eq!(sanitize_filename(&"x".repeat(300)).chars().count(), 200);
        assert_eq!(percent_decode("a%2Fb.png").unwrap(), b"a/b.png".to_vec());
        assert!(percent_decode("bad%zz").is_none());
        assert!(percent_decode("bad%2").is_none());
    }

    #[test]
    fn range_parsing_supports_single_ranges_only() {
        assert_eq!(parse_range("bytes=0-0", 10), Ok((0, 0)));
        assert_eq!(parse_range("bytes=0-", 10), Ok((0, 9)));
        assert_eq!(parse_range("bytes=-3", 10), Ok((7, 9)));
        assert_eq!(parse_range("bytes=5-100", 10), Ok((5, 9)));
        assert!(parse_range("bytes=10-", 10).is_err());
        assert!(parse_range("bytes=-0", 10).is_err());
        assert!(parse_range("bytes=0-1,3-4", 10).is_err());
        assert!(parse_range("items=0-1", 10).is_err());
        assert!(parse_range("bytes=0-1", 0).is_err());
    }

    #[test]
    fn etag_matching_handles_weak_and_lists() {
        let etag = "\"f123\"";
        assert!(etag_matches(Some("\"f123\""), etag));
        assert!(etag_matches(Some("W/\"f123\""), etag));
        assert!(etag_matches(Some("\"other\", \"f123\""), etag));
        assert!(etag_matches(Some("*"), etag));
        assert!(!etag_matches(Some("\"other\""), etag));
        assert!(!etag_matches(None, etag));
        assert!(if_range_matches(Some("\"f123\""), etag));
        assert!(!if_range_matches(Some("W/\"f123\""), etag));
    }

    #[test]
    fn content_disposition_is_ascii_safe() {
        let disposition = content_disposition(true, "图片 1.png");
        assert!(disposition.starts_with("inline; filename=\""));
        assert!(disposition.contains("filename*=UTF-8''"));
        assert!(disposition.is_ascii());
        assert!(!disposition.contains('\r'));
        assert!(!disposition.contains('\n'));
    }

    #[test]
    fn object_redirect_is_a_no_store_302_to_the_bound_short_lived_url() {
        let response = object_redirect_response(
            "http://minio:9000/syncwave-files-test/original/1?X-Amz-Expires=30&X-Amz-Signature=abc",
        )
        .expect("redirect response");
        assert_eq!(response.status(), StatusCode::FOUND);
        assert_eq!(
            response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok()),
            Some(
                "http://minio:9000/syncwave-files-test/original/1?X-Amz-Expires=30&X-Amz-Signature=abc"
            )
        );
        assert_eq!(
            response
                .headers()
                .get("cache-control")
                .and_then(|value| value.to_str().ok()),
            Some("no-store")
        );
        assert!(object_redirect_response("bad\nlocation").is_err());
    }
}
