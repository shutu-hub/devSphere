use axum::{
    extract::rejection::JsonRejection,
    http::{header::HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: &'static str,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
        Self {
            status,
            code,
            message,
        }
    }

    pub fn invalid_request() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Invalid request",
        )
    }

    pub fn invalid_json() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_json", "Invalid JSON body")
    }

    pub fn invalid_purpose() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_purpose",
            "Invalid upload purpose",
        )
    }

    pub fn invalid_filename() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_filename",
            "Invalid upload filename",
        )
    }

    pub fn length_required() -> Self {
        Self::new(
            StatusCode::LENGTH_REQUIRED,
            "length_required",
            "Content-Length is required",
        )
    }

    pub fn payload_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "Request body too large",
        )
    }

    pub fn file_empty() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "file_empty", "File is empty")
    }

    pub fn image_invalid() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "image_invalid",
            "Image could not be decoded",
        )
    }

    pub fn image_limit_exceeded() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "image_limit_exceeded",
            "Image dimensions or frames exceed limits",
        )
    }

    pub fn unsupported_media_type() -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Unsupported media type",
        )
    }

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Authentication required",
        )
    }

    pub fn file_grant_expired() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "file_grant_expired",
            "File grant expired",
        )
    }

    pub fn file_not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "file_not_found", "File not found")
    }

    pub fn file_unavailable() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "file_unavailable",
            "File is not available for this operation",
        )
    }

    pub fn file_reference_forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "file_reference_forbidden",
            "File reference is not allowed",
        )
    }

    pub fn upload_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "upload_not_found",
            "Upload not found",
        )
    }

    pub fn upload_expired() -> Self {
        Self::new(StatusCode::GONE, "upload_expired", "Upload expired")
    }

    pub fn upload_state_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "upload_state_conflict",
            "Upload state conflict",
        )
    }

    pub fn upload_idempotency_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "upload_idempotency_conflict",
            "Upload idempotency conflict",
        )
    }

    pub fn upload_part_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "upload_part_conflict",
            "Upload part conflict",
        )
    }

    pub fn upload_incomplete() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "upload_incomplete",
            "Upload incomplete",
        )
    }

    pub fn reference_version_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "reference_version_conflict",
            "Reference version conflicts with the current reference",
        )
    }

    pub fn reference_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "reference_conflict",
            "Reference conflicts with the current reference",
        )
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "Not found")
    }

    pub fn method_not_allowed() -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            "Method not allowed",
        )
    }

    pub fn dependency_unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "dependency_unavailable",
            "Required dependency unavailable",
        )
    }

    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "Internal error",
        )
    }

    pub fn from_json_rejection(rejection: JsonRejection) -> Self {
        let status = rejection.status();
        if status == StatusCode::PAYLOAD_TOO_LARGE {
            return Self::payload_too_large();
        }
        if status == StatusCode::UNSUPPORTED_MEDIA_TYPE {
            return Self::unsupported_media_type();
        }
        if status == StatusCode::BAD_REQUEST {
            return Self::invalid_json();
        }
        Self::invalid_request()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let request_id = syncwave_platform::id::random_correlation_id();
        let mut response =
            Json(json!({"error": {"code": self.code, "message": self.message, "request_id": request_id}}))
                .into_response();
        *response.status_mut() = self.status;
        if let Ok(value) = HeaderValue::from_str(&request_id) {
            response
                .headers_mut()
                .insert(HeaderName::from_static("x-request-id"), value);
        }
        response
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceError {
    InvalidRequest,
    InvalidPurpose,
    InvalidFilename,
    LengthRequired,
    PayloadTooLarge,
    FileEmpty,
    ImageInvalid,
    ImageLimitExceeded,
    UnsupportedMediaType,
    Unauthorized,
    FileGrantExpired,
    FileNotFound,
    FileUnavailable,
    UploadNotFound,
    UploadExpired,
    UploadStateConflict,
    UploadIdempotencyConflict,
    UploadPartConflict,
    UploadIncomplete,
    ReferenceForbidden,
    ReferenceVersionConflict,
    ReferenceConflict,
    DependencyUnavailable,
    Internal,
}

impl From<ServiceError> for ApiError {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::InvalidRequest => Self::invalid_request(),
            ServiceError::InvalidPurpose => Self::invalid_purpose(),
            ServiceError::InvalidFilename => Self::invalid_filename(),
            ServiceError::LengthRequired => Self::length_required(),
            ServiceError::PayloadTooLarge => Self::payload_too_large(),
            ServiceError::FileEmpty => Self::file_empty(),
            ServiceError::ImageInvalid => Self::image_invalid(),
            ServiceError::ImageLimitExceeded => Self::image_limit_exceeded(),
            ServiceError::UnsupportedMediaType => Self::unsupported_media_type(),
            ServiceError::Unauthorized => Self::unauthorized(),
            ServiceError::FileGrantExpired => Self::file_grant_expired(),
            ServiceError::FileNotFound => Self::file_not_found(),
            ServiceError::FileUnavailable => Self::file_unavailable(),
            ServiceError::UploadNotFound => Self::upload_not_found(),
            ServiceError::UploadExpired => Self::upload_expired(),
            ServiceError::UploadStateConflict => Self::upload_state_conflict(),
            ServiceError::UploadIdempotencyConflict => Self::upload_idempotency_conflict(),
            ServiceError::UploadPartConflict => Self::upload_part_conflict(),
            ServiceError::UploadIncomplete => Self::upload_incomplete(),
            ServiceError::ReferenceForbidden => Self::file_reference_forbidden(),
            ServiceError::ReferenceVersionConflict => Self::reference_version_conflict(),
            ServiceError::ReferenceConflict => Self::reference_conflict(),
            ServiceError::DependencyUnavailable => Self::dependency_unavailable(),
            ServiceError::Internal => Self::internal(),
        }
    }
}
