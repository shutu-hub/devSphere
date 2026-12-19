//! Public Notifications API error envelope (task 9.6).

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

    pub fn invalid_provider() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_provider",
            "Unknown push provider",
        )
    }

    pub fn invalid_push_token() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_push_token",
            "Invalid push token",
        )
    }

    pub fn push_provider_unsupported() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "push_provider_unsupported",
            "Push provider does not support this platform",
        )
    }

    pub fn push_token_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "push_token_conflict",
            "Push token is bound to another active session",
        )
    }

    pub fn push_provider_not_configured() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "push_provider_not_configured",
            "Push provider is not configured",
        )
    }

    pub fn badge_out_of_range() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "badge_out_of_range",
            "Badge is outside the supported range",
        )
    }

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Authentication required",
        )
    }

    pub fn dependency_unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "dependency_unavailable",
            "Required dependency unavailable",
        )
    }

    pub fn notification_state_unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "notification_state_unavailable",
            "Notification state unavailable",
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
