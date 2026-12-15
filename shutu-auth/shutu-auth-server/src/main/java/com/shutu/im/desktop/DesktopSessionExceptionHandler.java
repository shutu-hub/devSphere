package com.shutu.im.desktop;

import jakarta.servlet.http.HttpServletRequest;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.ExceptionHandler;
import org.springframework.web.bind.annotation.RestControllerAdvice;
import org.springframework.web.multipart.MaxUploadSizeExceededException;
import org.springframework.web.multipart.MultipartException;
import org.springframework.web.multipart.support.MissingServletRequestPartException;

@RestControllerAdvice(basePackages = "com.shutu.im.desktop")
public class DesktopSessionExceptionHandler {

    @ExceptionHandler(DesktopSessionException.class)
    public ResponseEntity<DesktopSessionException.ErrorBody> handle(DesktopSessionException ex,
                                                                    HttpServletRequest request) {
        return ResponseEntity.status(DesktopHttpStatus.of(ex.getCode())).body(ex.toErrorBody(requestId(request)));
    }

    @ExceptionHandler(MaxUploadSizeExceededException.class)
    public ResponseEntity<DesktopSessionException.ErrorBody> fileTooLarge(MaxUploadSizeExceededException ex,
                                                                          HttpServletRequest request) {
        DesktopSessionException mapped = DesktopSessionException.fileTooLarge("file exceeds max size");
        return ResponseEntity.status(DesktopHttpStatus.of(mapped.getCode()))
                .body(mapped.toErrorBody(requestId(request)));
    }

    @ExceptionHandler(MissingServletRequestPartException.class)
    public ResponseEntity<DesktopSessionException.ErrorBody> missingFile(MissingServletRequestPartException ex,
                                                                         HttpServletRequest request) {
        DesktopSessionException mapped = DesktopSessionException.fileEmpty("file required");
        return ResponseEntity.status(DesktopHttpStatus.of(mapped.getCode()))
                .body(mapped.toErrorBody(requestId(request)));
    }

    @ExceptionHandler(MultipartException.class)
    public ResponseEntity<DesktopSessionException.ErrorBody> multipart(MultipartException ex,
                                                                       HttpServletRequest request) {
        DesktopSessionException mapped = DesktopSessionException.validation("invalid multipart body");
        return ResponseEntity.status(DesktopHttpStatus.of(mapped.getCode()))
                .body(mapped.toErrorBody(requestId(request)));
    }

    private static String requestId(HttpServletRequest request) {
        return request.getHeader("X-Request-Id");
    }
}
