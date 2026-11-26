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
    ATTACHMENT_ACCESS_DENIED(false),
    IDEMPOTENCY_CONFLICT(false),
    INVALID_CURSOR(false),
    SYNC_RESET_REQUIRED(false),
    RATE_LIMITED(true),
    SERVICE_UNAVAILABLE(true),
    VALIDATION_FAILED(false),
    UNSUPPORTED_PROTOCOL_VERSION(false),
    UNKNOWN_FRAME_TYPE(false);

    private final boolean retryable;

    ImErrorCode(boolean retryable) {
        this.retryable = retryable;
    }

    public boolean isRetryable() {
        return retryable;
    }
}
