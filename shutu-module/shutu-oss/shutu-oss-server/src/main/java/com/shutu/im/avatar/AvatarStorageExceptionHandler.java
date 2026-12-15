package com.shutu.im.avatar;

import jakarta.servlet.http.HttpServletRequest;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.ExceptionHandler;
import org.springframework.web.bind.annotation.RestControllerAdvice;

@RestControllerAdvice(basePackages = "com.shutu.im.avatar")
public class AvatarStorageExceptionHandler {

    @ExceptionHandler(AvatarStorageException.class)
    public ResponseEntity<AvatarStorageException.ErrorBody> handle(AvatarStorageException ex, HttpServletRequest request) {
        return ResponseEntity.status(ex.getHttpStatus())
                .body(ex.toErrorBody(request.getHeader("X-Request-Id")));
    }
}
