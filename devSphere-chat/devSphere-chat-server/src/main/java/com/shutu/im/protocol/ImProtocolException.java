package com.shutu.im.protocol;

import java.util.Objects;

public class ImProtocolException extends RuntimeException {

    private final ImErrorCode code;

    public ImProtocolException(ImErrorCode code, String message) {
        super(message);
        this.code = Objects.requireNonNull(code, "code");
    }

    public ImErrorCode getCode() {
        return code;
    }

    public ImViews.ErrorBody toErrorBody(String requestId) {
        return new ImViews.ErrorBody(code.name(), getMessage(), requestId, code.isRetryable());
    }
}
