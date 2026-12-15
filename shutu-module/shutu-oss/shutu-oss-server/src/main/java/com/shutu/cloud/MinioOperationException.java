package com.shutu.cloud;

public class MinioOperationException extends RuntimeException {

    public enum Kind {
        DENIED,
        UNAVAILABLE
    }

    private final Kind kind;

    public MinioOperationException(Kind kind, String message, Throwable cause) {
        super(message, cause);
        this.kind = kind;
    }

    public Kind getKind() {
        return kind;
    }
}
