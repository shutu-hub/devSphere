package com.shutu.im.web;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImViews;
import jakarta.servlet.http.HttpServletRequest;
import org.springframework.http.HttpStatus;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.ExceptionHandler;
import org.springframework.web.bind.annotation.RestControllerAdvice;

@RestControllerAdvice(basePackages = "com.shutu.im.web")
public class ImExceptionHandler {

    @ExceptionHandler(ImProtocolException.class)
    public ResponseEntity<ImViews.ErrorBody> handleProtocol(ImProtocolException ex, HttpServletRequest request) {
        String requestId = request.getHeader("X-Request-Id");
        HttpStatus status = switch (ex.getCode()) {
            case AUTH_REQUIRED, SESSION_EXPIRED, SESSION_REVOKED -> HttpStatus.UNAUTHORIZED;
            case ROOM_ACCESS_DENIED, FRIENDSHIP_REQUIRED, ATTACHMENT_ACCESS_DENIED, AGENT_NOT_ALLOWED,
                    CALL_ACCESS_DENIED -> HttpStatus.FORBIDDEN;
            case MESSAGE_NOT_FOUND, ATTACHMENT_NOT_FOUND, RECEPTION_POINT_NOT_FOUND, CALL_NOT_FOUND,
                    REMINDER_NOT_FOUND, CONTACT_TAG_NOT_FOUND -> HttpStatus.NOT_FOUND;
            case CALL_STATE_CONFLICT, CALL_BUSY -> HttpStatus.CONFLICT;
            case RATE_LIMITED, TRANSLATION_RATE_LIMITED -> HttpStatus.TOO_MANY_REQUESTS;
            case SERVICE_UNAVAILABLE, CALL_DISABLED, TRANSLATION_DISABLED, TRANSLATION_UNAVAILABLE
                    -> HttpStatus.SERVICE_UNAVAILABLE;
            default -> HttpStatus.BAD_REQUEST;
        };
        return ResponseEntity.status(status).body(ex.toErrorBody(requestId));
    }

    @ExceptionHandler(Exception.class)
    public ResponseEntity<ImViews.ErrorBody> handleOther(Exception ex, HttpServletRequest request) {
        String requestId = request.getHeader("X-Request-Id");
        ImViews.ErrorBody body = new ImViews.ErrorBody(
                ImErrorCode.SERVICE_UNAVAILABLE.name(),
                "internal error",
                requestId,
                true
        );
        return ResponseEntity.status(HttpStatus.INTERNAL_SERVER_ERROR).body(body);
    }
}
