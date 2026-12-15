package com.shutu.im.protocol;

/**
 * 统一业务错误码。HTTP 与 WS 共用。
 */
public enum ImErrorCode {
    AUTH_REQUIRED(false),
    SESSION_EXPIRED(false),
    SESSION_REVOKED(false),
    ROOM_ACCESS_DENIED(false),
    FRIENDSHIP_REQUIRED(false),
    MESSAGE_NOT_FOUND(false),
    MESSAGE_RECALL_EXPIRED(false),
    ATTACHMENT_NOT_READY(false),
    ATTACHMENT_NOT_FOUND(false),
    ATTACHMENT_ACCESS_DENIED(false),
    IDEMPOTENCY_CONFLICT(false),
    INVALID_CURSOR(false),
    SYNC_RESET_REQUIRED(false),
    RATE_LIMITED(true),
    SERVICE_UNAVAILABLE(true),
    VALIDATION_FAILED(false),
    UNSUPPORTED_PROTOCOL_VERSION(false),
    UNKNOWN_FRAME_TYPE(false),
    RECEPTION_POINT_NOT_FOUND(false),
    RECEPTION_CLOSED(false),
    QUEUE_FULL(false),
    SESSION_STATE_CONFLICT(false),
    SESSION_VERSION_CONFLICT(false),
    AGENT_NOT_ALLOWED(false),
    AGENT_CAPACITY_EXCEEDED(false),
    CALL_NOT_FOUND(false),
    CALL_ACCESS_DENIED(false),
    CALL_STATE_CONFLICT(false),
    CALL_BUSY(false),
    CALL_SELF_INVITE(false),
    CALL_PARTICIPANT_LIMIT(false),
    CALL_DISABLED(true),
    FAVORITE_LIMIT_EXCEEDED(false),
    TRANSLATION_DISABLED(true),
    TRANSLATION_UNAVAILABLE(true),
    TRANSLATION_RATE_LIMITED(true),
    TRANSLATION_CONTENT_TOO_LONG(false),
    REMINDER_NOT_FOUND(false),
    REMINDER_LIMIT_EXCEEDED(false),
    REMINDER_TIME_INVALID(false),
    CONTACT_TAG_NOT_FOUND(false);

    private final boolean retryable;

    ImErrorCode(boolean retryable) {
        this.retryable = retryable;
    }

    public boolean isRetryable() {
        return retryable;
    }
}
