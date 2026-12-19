use axum::{
    extract::rejection::JsonRejection,
    http::{header::HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use syncwave_platform::id::random_correlation_id;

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

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Authentication required",
        )
    }

    pub fn invalid_credentials() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "Invalid username or password",
        )
    }

    pub fn invalid_refresh_token() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_refresh_token",
            "Invalid refresh token",
        )
    }

    pub fn service_not_allowed() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "service_not_allowed",
            "Service caller not allowed",
        )
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "Forbidden")
    }

    pub fn session_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "session_not_found",
            "Session not found",
        )
    }

    pub fn username_taken() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "username_taken",
            "Username is already taken",
        )
    }

    pub fn user_not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "user_not_found", "User not found")
    }

    pub fn user_command_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "user_command_conflict",
            "User command conflicts with an existing record",
        )
    }

    pub fn user_command_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "user_command_not_found",
            "User command not found",
        )
    }

    pub fn user_command_limit_exceeded() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "user_command_limit_exceeded",
            "User command limit exceeded",
        )
    }

    pub fn interactive_state_present() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "interactive_state_present",
            "Interactive account state is present",
        )
    }

    pub fn notification_account_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "notification_account_not_found",
            "Notification account not found",
        )
    }

    pub fn presence_not_allowed() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "presence_not_allowed",
            "Presence target not allowed",
        )
    }

    pub fn presence_limit_exceeded() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "presence_limit_exceeded",
            "Presence target limit exceeded",
        )
    }

    pub fn presence_state_unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "presence_state_unavailable",
            "Presence state unavailable",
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
        let request_id = random_correlation_id();
        let mut response = Json(json!({
            "error": {
                "code": self.code,
                "message": self.message,
                "request_id": request_id,
            }
        }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_id_is_a_non_uuid_correlation_value() {
        let response = ApiError::not_found().into_response();
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .expect("x-request-id header");
        assert_eq!(request_id.len(), 32);
        assert!(request_id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(!request_id.contains('-'));
    }
}
