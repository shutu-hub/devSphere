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
    const fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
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

    pub fn invalid_cursor() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_cursor", "Invalid cursor")
    }

    pub fn invalid_audience() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_audience",
            "Invalid moment audience",
        )
    }

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Authentication required",
        )
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "Operation not allowed")
    }

    pub fn friendship_required() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "friendship_required",
            "Friendship required",
        )
    }

    pub fn moment_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "moment_not_found",
            "Moment not found",
        )
    }

    pub fn comment_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "comment_not_found",
            "Comment not found",
        )
    }

    pub fn profile_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "profile_not_found",
            "Moments profile not found",
        )
    }

    pub fn moment_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "moment_conflict",
            "Moment idempotency key conflicts with another request",
        )
    }

    pub fn moment_deleted() -> Self {
        Self::new(StatusCode::GONE, "moment_deleted", "Moment was deleted")
    }

    pub fn file_unavailable() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "file_unavailable",
            "File is not available for this operation",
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

    pub fn payload_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "Request body too large",
        )
    }

    pub fn unsupported_media_type() -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Unsupported media type",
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
            return Self::invalid_request();
        }
        Self::invalid_request()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let request_id = syncwave_platform::id::random_correlation_id();
        let mut response = Json(
            json!({"error": {"code": self.code, "message": self.message, "request_id": request_id}}),
        )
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
    InvalidCursor,
    InvalidAudience,
    Unauthorized,
    Forbidden,
    FriendshipRequired,
    MomentNotFound,
    CommentNotFound,
    ProfileNotFound,
    MomentConflict,
    MomentDeleted,
    FileUnavailable,
    DependencyUnavailable,
    Internal,
}

impl From<ServiceError> for ApiError {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::InvalidRequest => Self::invalid_request(),
            ServiceError::InvalidCursor => Self::invalid_cursor(),
            ServiceError::InvalidAudience => Self::invalid_audience(),
            ServiceError::Unauthorized => Self::unauthorized(),
            ServiceError::Forbidden => Self::forbidden(),
            ServiceError::FriendshipRequired => Self::friendship_required(),
            ServiceError::MomentNotFound => Self::moment_not_found(),
            ServiceError::CommentNotFound => Self::comment_not_found(),
            ServiceError::ProfileNotFound => Self::profile_not_found(),
            ServiceError::MomentConflict => Self::moment_conflict(),
            ServiceError::MomentDeleted => Self::moment_deleted(),
            ServiceError::FileUnavailable => Self::file_unavailable(),
            ServiceError::DependencyUnavailable => Self::dependency_unavailable(),
            ServiceError::Internal => Self::internal(),
        }
    }
}

/// Service-owned PostgreSQL outages must be explicit 503 dependency failures;
/// malformed data or programming errors remain internal errors. The policy
/// mirrors the Files service so Social never reports an empty success while its
/// own database is unavailable.
pub fn db_error(error: sqlx::Error) -> ServiceError {
    use sqlx::Error;
    match &error {
        Error::PoolTimedOut
        | Error::PoolClosed
        | Error::Io(_)
        | Error::Tls(_)
        | Error::Protocol(_)
        | Error::WorkerCrashed => ServiceError::DependencyUnavailable,
        _ => ServiceError::Internal,
    }
}
