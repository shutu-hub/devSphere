package com.shutu.im.desktop;

import org.junit.jupiter.api.Test;
import org.springframework.http.HttpStatus;

import static org.junit.jupiter.api.Assertions.assertEquals;

class DesktopHttpStatusTest {

    @Test
    void mapsAvatarErrorCodes() {
        assertEquals(HttpStatus.UNAUTHORIZED, DesktopHttpStatus.of("AUTH_REQUIRED"));
        assertEquals(HttpStatus.UNAUTHORIZED, DesktopHttpStatus.of("SESSION_EXPIRED"));
        assertEquals(HttpStatus.UNAUTHORIZED, DesktopHttpStatus.of("SESSION_REVOKED"));
        assertEquals(HttpStatus.NOT_FOUND, DesktopHttpStatus.of("USER_NOT_FOUND"));
        assertEquals(HttpStatus.PAYLOAD_TOO_LARGE, DesktopHttpStatus.of("FILE_TOO_LARGE"));
        assertEquals(HttpStatus.UNSUPPORTED_MEDIA_TYPE, DesktopHttpStatus.of("UNSUPPORTED_MEDIA_TYPE"));
        assertEquals(HttpStatus.SERVICE_UNAVAILABLE, DesktopHttpStatus.of("STORAGE_UNAVAILABLE"));
        assertEquals(HttpStatus.SERVICE_UNAVAILABLE, DesktopHttpStatus.of("AVATAR_UPDATE_FAILED"));
        assertEquals(HttpStatus.BAD_REQUEST, DesktopHttpStatus.of("FILE_EMPTY"));
    }
}
