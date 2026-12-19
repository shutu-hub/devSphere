use axum::{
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
    pub reset_scope: Option<&'static str>,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
        Self {
            status,
            code,
            message,
            reset_scope: None,
        }
    }

    pub fn invalid_request() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Invalid request",
        )
    }

    /// The WebSocket upgrade did not offer the exact protocol v5
    /// subprotocol. Returned before ticket parsing/consumption, Identity
    /// ticket verification or any Redis lease write.
    pub fn unsupported_protocol() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "unsupported_protocol",
            "WebSocket subprotocol not supported",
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
        Self::new(StatusCode::FORBIDDEN, "forbidden", "Origin not allowed")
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

    pub fn invalid_cursor() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_cursor", "Invalid cursor")
    }

    pub fn reset_required(scope: &'static str) -> Self {
        let mut error = Self::new(
            StatusCode::CONFLICT,
            "reset_required",
            "Sync position must be reset",
        );
        error.reset_scope = Some(scope);
        error
    }

    /// The Gateway BFF refused a Collaboration sync response that exceeded the
    /// shared 2 MiB transport limit. No bytes are forwarded or truncated and
    /// no cursor is issued; the caller keeps its previous cursor.
    pub fn sync_response_too_large() -> Self {
        Self::new(
            StatusCode::BAD_GATEWAY,
            "sync_response_too_large",
            "Sync response exceeded the size limit",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let request_id = random_correlation_id();
        let mut error = json!({
            "code": self.code,
            "message": self.message,
            "request_id": request_id,
        });
        if let Some(scope) = self.reset_scope {
            error["reset_scope"] = json!(scope);
        }
        let mut response = Json(json!({ "error": error })).into_response();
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
    use axum::body::to_bytes;

    #[tokio::test]
    async fn error_body_and_header_carry_non_uuid_correlation_ids() {
        let response = ApiError::reset_required("sync").into_response();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let header = response
            .headers()
            .get("x-request-id")
            .expect("x-request-id header")
            .to_str()
            .expect("ascii correlation id")
            .to_string();
        assert_eq!(header.len(), 32);
        assert!(header.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(!header.contains('-'));

        let body = to_bytes(response.into_body(), 4_096)
            .await
            .expect("error body");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("json body");
        assert_eq!(value["error"]["code"], "reset_required");
        assert_eq!(value["error"]["reset_scope"], "sync");
        assert_eq!(value["error"]["request_id"], header.as_str());
    }

    #[tokio::test]
    async fn sync_response_too_large_is_a_stable_502_error_envelope() {
        let response = ApiError::sync_response_too_large().into_response();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        let body = to_bytes(response.into_body(), 4_096)
            .await
            .expect("error body");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("json body");
        assert_eq!(value["error"]["code"], "sync_response_too_large");
        assert_eq!(
            value["error"]["message"],
            "Sync response exceeded the size limit"
        );
        let request_id = value["error"]["request_id"].as_str().expect("request id");
        assert_eq!(request_id.len(), 32);
        assert!(request_id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(value["error"].get("reset_scope").is_none());
    }

    #[tokio::test]
    async fn unsupported_protocol_is_a_stable_400_error_envelope() {
        let response = ApiError::unsupported_protocol().into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let header = response
            .headers()
            .get("x-request-id")
            .expect("x-request-id header")
            .to_str()
            .expect("ascii correlation id")
            .to_string();
        let body = to_bytes(response.into_body(), 4_096)
            .await
            .expect("error body");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("json body");
        assert_eq!(value["error"]["code"], "unsupported_protocol");
        assert_eq!(
            value["error"]["message"],
            "WebSocket subprotocol not supported"
        );
        assert_eq!(value["error"]["request_id"], header.as_str());
        assert!(value["error"].get("reset_scope").is_none());
    }
}
