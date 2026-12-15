package com.shutu.im.avatar;

import lombok.Getter;

@Getter
public class AvatarStorageException extends RuntimeException {

    private final String code;
    private final int httpStatus;
    private final boolean retryable;

    private AvatarStorageException(String code, String message, int httpStatus, boolean retryable) {
        super(message);
        this.code = code;
        this.httpStatus = httpStatus;
        this.retryable = retryable;
    }

    public static AvatarStorageException auth(String message) {
        return new AvatarStorageException("AUTH_REQUIRED", message, 401, false);
    }

    public static AvatarStorageException invalid(String message) {
        return new AvatarStorageException("VALIDATION_FAILED", message, 400, false);
    }

    public static AvatarStorageException unsupported(String message) {
        return new AvatarStorageException("UNSUPPORTED_MEDIA_TYPE", message, 415, false);
    }

    public static AvatarStorageException tooLarge(String message) {
        return new AvatarStorageException("FILE_TOO_LARGE", message, 413, false);
    }

    public static AvatarStorageException unavailable(String message) {
        return new AvatarStorageException("STORAGE_UNAVAILABLE", message, 503, true);
    }

    public ErrorBody toErrorBody(String requestId) {
        return new ErrorBody(code, getMessage(), requestId, retryable);
    }

    public record ErrorBody(String code, String message, String requestId, boolean retryable) {
    }
}
