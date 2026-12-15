package com.shutu.im.attachment;

import lombok.Getter;

@Getter
public class ImPrivateAttachmentException extends RuntimeException {

    private final String code;
    private final boolean retryable;

    private ImPrivateAttachmentException(String code, String message, boolean retryable) {
        super(message);
        this.code = code;
        this.retryable = retryable;
    }

    public static ImPrivateAttachmentException validation(String message) {
        return new ImPrivateAttachmentException("VALIDATION_FAILED", message, false);
    }

    public static ImPrivateAttachmentException auth(String message) {
        return new ImPrivateAttachmentException("AUTH_REQUIRED", message, false);
    }

    public static ImPrivateAttachmentException accessDenied(String message) {
        return new ImPrivateAttachmentException("ATTACHMENT_ACCESS_DENIED", message, false);
    }

    public static ImPrivateAttachmentException notReady(String message) {
        return new ImPrivateAttachmentException("ATTACHMENT_NOT_READY", message, false);
    }

    public static ImPrivateAttachmentException notFound(String message) {
        return new ImPrivateAttachmentException("ATTACHMENT_NOT_FOUND", message, false);
    }

    public static ImPrivateAttachmentException unavailable(String message) {
        return new ImPrivateAttachmentException("SERVICE_UNAVAILABLE", message, true);
    }

    public ErrorBody toErrorBody(String requestId) {
        return new ErrorBody(code, getMessage(), requestId, retryable);
    }

    public record ErrorBody(String code, String message, String requestId, boolean retryable) {
    }
}
