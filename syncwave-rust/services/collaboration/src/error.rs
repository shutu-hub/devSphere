use axum::{
    extract::rejection::JsonRejection,
    http::{header::HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

impl From<crate::rtc_media_events::EventError> for ApiError {
    fn from(error: crate::rtc_media_events::EventError) -> Self {
        use crate::rtc_media_events::EventError;
        match error {
            EventError::Invalid => Self::invalid_request(),
            EventError::Unauthorized => Self::unauthorized(),
            EventError::Conflict => Self::new(StatusCode::CONFLICT, "rtc_media_event_conflict", "RTC event ID was reused"),
            EventError::Unavailable => Self::dependency_unavailable(),
        }
    }
}

impl From<crate::rtc_commands::CommandError> for ApiError {
    fn from(error: crate::rtc_commands::CommandError) -> Self {
        use crate::rtc_commands::CommandError;

        let (code, message) = match error {
            CommandError::Invalid => return Self::invalid_request(),
            CommandError::Forbidden => return Self::forbidden(),
            CommandError::NotFound => return Self::not_found(),
            CommandError::Unavailable => return Self::dependency_unavailable(),
            CommandError::Internal => return Self::internal(),
            CommandError::Busy => ("rtc_busy", "User already has a call seat"),
            CommandError::Capacity => ("rtc_capacity", "Call has reached capacity"),
            CommandError::StateConflict => (
                "rtc_state_conflict",
                "Call state does not permit this operation",
            ),
            CommandError::CommandConflict => (
                "rtc_command_conflict",
                "Command ID was used for a different request",
            ),
        };
        Self::new(StatusCode::CONFLICT, code, message)
    }
}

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

    pub fn invalid_json() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_json", "Invalid JSON body")
    }

    pub fn invalid_cursor() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_cursor", "Invalid cursor")
    }

    pub fn invalid_content_type() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_content_type",
            "Unsupported message content type",
        )
    }

    pub fn invalid_content() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_content",
            "Invalid message content",
        )
    }

    pub fn invalid_option() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_option",
            "Invalid message options",
        )
    }

    pub fn invalid_mention() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_mention",
            "Invalid message mention target",
        )
    }

    pub fn file_unavailable() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "file_unavailable",
            "File is not available for this operation",
        )
    }

    pub fn sticker_favorite_source_not_visible() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "sticker_favorite_source_not_visible",
            "Sticker favorite source is not visible",
        )
    }

    pub fn sticker_favorite_version_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "sticker_favorite_version_conflict",
            "Sticker favorite state changed concurrently",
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

    pub fn notification_sender_forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "notification_sender_forbidden",
            "Caller or notification sender is not authorized",
        )
    }

    pub fn notification_target_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "notification_target_not_found",
            "Notification target was not found",
        )
    }

    pub fn friendship_required() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "friendship_required",
            "A current friendship is required for this operation",
        )
    }

    pub fn friend_request_unavailable() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "friend_request_unavailable",
            "Friend request is not available for this user",
        )
    }

    pub fn contact_request_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "contact_request_conflict",
            "Friend request is already in a different terminal state",
        )
    }

    pub fn contact_request_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "contact_request_not_found",
            "Friend request not found",
        )
    }

    pub fn group_request_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "group_request_conflict",
            "Group join request is already in a different terminal state",
        )
    }

    pub fn group_member_visibility_forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "group_member_visibility_forbidden",
            "Group members are not visible under the current group policy",
        )
    }

    pub fn group_member_friend_disabled() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "group_member_friend_disabled",
            "Adding group members as friends is disabled by the current group policy",
        )
    }

    pub fn group_request_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "group_request_not_found",
            "Group join request not found",
        )
    }

    pub fn contact_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "contact_not_found",
            "Contact not found",
        )
    }

    pub fn block_not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "block_not_found", "Block not found")
    }

    pub fn user_not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "user_not_found", "User not found")
    }

    pub fn profile_version_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "profile_version_conflict",
            "Room profile version does not match the current profile",
        )
    }

    pub fn acl_version_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "acl_version_conflict",
            "Room ACL version does not match the current room state",
        )
    }

    pub fn mute_all_active() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "mute_all_active",
            "All members are muted in this room",
        )
    }

    pub fn not_group_room() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "not_group_room",
            "Operation is only available for group rooms",
        )
    }

    pub fn not_room_member() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "not_room_member",
            "Not a current room member",
        )
    }

    pub fn room_not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "room_not_found", "Room not found")
    }

    pub fn conversation_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "Conversation not found",
        )
    }

    pub fn conversation_field_read_only() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "conversation_field_read_only",
            "Conversation field is read-only",
        )
    }

    pub fn conversation_version_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "conversation_version_conflict",
            "Conversation preferences version does not match the current state",
        )
    }

    pub fn member_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "member_not_found",
            "Member not found",
        )
    }

    pub fn invalid_member() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_member", "Invalid member")
    }

    pub fn member_exists() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "member_exists",
            "User is already an active member",
        )
    }

    pub fn owner_cannot_leave() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "owner_cannot_leave",
            "Room owner cannot leave",
        )
    }

    pub fn owner_cannot_be_removed() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "owner_cannot_be_removed",
            "Room owner cannot be removed",
        )
    }

    pub fn owner_cannot_be_muted() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "owner_cannot_be_muted",
            "Room owner cannot be muted",
        )
    }

    pub fn direct_members_immutable() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "direct_members_immutable",
            "Direct room membership is immutable",
        )
    }

    pub fn room_member_limit() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "room_member_limit",
            "Room active member limit reached",
        )
    }

    pub fn membership_epoch_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "membership_epoch_conflict",
            "Membership epoch does not match the current membership",
        )
    }

    pub fn message_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "message_conflict",
            "client_msg_id was used with different message content",
        )
    }

    pub fn message_in_progress() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "message_in_progress",
            "Message acceptance is still in progress",
        )
    }

    pub fn message_queue_unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "message_queue_unavailable",
            "Message queue is unavailable",
        )
    }

    pub fn message_state_unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "message_state_unavailable",
            "Message state is unavailable",
        )
    }

    pub fn search_unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "search_unavailable",
            "Message search is unavailable",
        )
    }

    pub fn message_pending_persistence() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "message_pending_persistence",
            "Message has not been persisted yet",
        )
    }

    pub fn stream_forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "stream_forbidden",
            "Only the original sender can append to this stream",
        )
    }

    pub fn stream_position_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "stream_position_conflict",
            "Stream packets do not match the committed position",
        )
    }

    pub fn stream_ended() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "stream_ended",
            "The stream has already ended",
        )
    }

    pub fn stream_expired() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "stream_expired",
            "The stream has exceeded its active deadline",
        )
    }

    pub fn muted() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "muted",
            "You are muted and cannot send new messages",
        )
    }

    pub fn read_seq_regression() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "read_seq_regression",
            "Read position cannot move backwards",
        )
    }

    pub fn read_seq_out_of_range() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "read_seq_out_of_range",
            "Read position exceeds the current room sequence",
        )
    }

    pub fn message_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "message_not_found",
            "Message not found",
        )
    }

    pub fn message_not_visible() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "message_not_visible",
            "Message is not visible in the current membership",
        )
    }

    pub fn message_recall_forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "message_recall_forbidden",
            "Only the original sender can recall this message",
        )
    }

    pub fn message_delete_forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "message_delete_forbidden",
            "Message deletion is not allowed for this caller or target",
        )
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
        let request_id = syncwave_platform::id::random_correlation_id();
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
