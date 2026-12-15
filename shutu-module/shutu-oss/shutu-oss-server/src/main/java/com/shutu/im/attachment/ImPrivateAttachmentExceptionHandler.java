package com.shutu.im.attachment;

import jakarta.servlet.http.HttpServletRequest;
import org.springframework.http.HttpStatus;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.ExceptionHandler;
import org.springframework.web.bind.annotation.RestControllerAdvice;

@RestControllerAdvice(basePackages = "com.shutu.im.attachment")
public class ImPrivateAttachmentExceptionHandler {

    @ExceptionHandler(ImPrivateAttachmentException.class)
    public ResponseEntity<ImPrivateAttachmentException.ErrorBody> handle(ImPrivateAttachmentException ex,
                                                                         HttpServletRequest request) {
        String requestId = request.getHeader("X-Request-Id");
        HttpStatus status = switch (ex.getCode()) {
            case "AUTH_REQUIRED" -> HttpStatus.UNAUTHORIZED;
            case "ATTACHMENT_ACCESS_DENIED" -> HttpStatus.FORBIDDEN;
            case "ATTACHMENT_NOT_FOUND" -> HttpStatus.NOT_FOUND;
            case "SERVICE_UNAVAILABLE" -> HttpStatus.SERVICE_UNAVAILABLE;
            default -> HttpStatus.BAD_REQUEST;
        };
        return ResponseEntity.status(status).body(ex.toErrorBody(requestId));
    }
}
