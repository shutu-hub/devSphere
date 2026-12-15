package com.shutu.im.desktop;

import org.springframework.http.HttpStatus;

final class DesktopHttpStatus {

    private DesktopHttpStatus() {
    }

    static HttpStatus of(String code) {
        return switch (code == null ? "" : code) {
            case "AUTH_REQUIRED", "SESSION_EXPIRED", "SESSION_REVOKED" -> HttpStatus.UNAUTHORIZED;
            case "SESSION_NOT_FOUND", "USER_NOT_FOUND" -> HttpStatus.NOT_FOUND;
            case "SERVICE_UNAVAILABLE", "STORAGE_UNAVAILABLE", "AVATAR_UPDATE_FAILED" -> HttpStatus.SERVICE_UNAVAILABLE;
            case "IDEMPOTENCY_CONFLICT" -> HttpStatus.CONFLICT;
            case "FILE_TOO_LARGE" -> HttpStatus.PAYLOAD_TOO_LARGE;
            case "UNSUPPORTED_MEDIA_TYPE" -> HttpStatus.UNSUPPORTED_MEDIA_TYPE;
            default -> HttpStatus.BAD_REQUEST;
        };
    }
}
