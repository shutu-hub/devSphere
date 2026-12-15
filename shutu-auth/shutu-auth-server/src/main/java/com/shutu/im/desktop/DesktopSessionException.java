package com.shutu.im.desktop;

import lombok.Getter;

@Getter
public class DesktopSessionException extends RuntimeException {

    private final String code;
    private final boolean retryable;

    private DesktopSessionException(String code, String message, boolean retryable) {
        super(message);
        this.code = code;
        this.retryable = retryable;
    }

    public static DesktopSessionException validation(String message) {
        return new DesktopSessionException("VALIDATION_FAILED", message, false);
    }

    public static DesktopSessionException auth(String message) {
        return new DesktopSessionException("AUTH_REQUIRED", message, false);
    }

    public static DesktopSessionException revoked(String message) {
        return new DesktopSessionException("SESSION_REVOKED", message, false);
    }

    public static DesktopSessionException expired(String message) {
        return new DesktopSessionException("SESSION_EXPIRED", message, false);
    }

    public static DesktopSessionException conflict(String message) {
        return new DesktopSessionException("IDEMPOTENCY_CONFLICT", message, true);
    }

    public static DesktopSessionException notFound(String message) {
        return new DesktopSessionException("SESSION_NOT_FOUND", message, false);
    }

    public static DesktopSessionException unavailable(String message) {
        return new DesktopSessionException("SERVICE_UNAVAILABLE", message, true);
    }

    public static DesktopSessionException fileEmpty(String message) {
        return new DesktopSessionException("FILE_EMPTY", message, false);
    }

    public static DesktopSessionException unsupportedMedia(String message) {
        return new DesktopSessionException("UNSUPPORTED_MEDIA_TYPE", message, false);
    }

    public static DesktopSessionException fileTooLarge(String message) {
        return new DesktopSessionException("FILE_TOO_LARGE", message, false);
    }

    public static DesktopSessionException imageDecode(String message) {
        return new DesktopSessionException("IMAGE_DECODE_FAILED", message, false);
    }

    public static DesktopSessionException imageDimensions(String message) {
        return new DesktopSessionException("IMAGE_DIMENSIONS_EXCEEDED", message, false);
    }

    public static DesktopSessionException animated(String message) {
        return new DesktopSessionException("ANIMATED_IMAGE_REJECTED", message, false);
    }

    public static DesktopSessionException storage(String message) {
        return new DesktopSessionException("STORAGE_UNAVAILABLE", message, true);
    }

    public static DesktopSessionException userMissing(String message) {
        return new DesktopSessionException("USER_NOT_FOUND", message, false);
    }

    public static DesktopSessionException updateFailed(String message) {
        return new DesktopSessionException("AVATAR_UPDATE_FAILED", message, true);
    }

    public ErrorBody toErrorBody(String requestId) {
        return new ErrorBody(code, getMessage(), requestId, retryable);
    }

    public record ErrorBody(String code, String message, String requestId, boolean retryable) {
    }
}
