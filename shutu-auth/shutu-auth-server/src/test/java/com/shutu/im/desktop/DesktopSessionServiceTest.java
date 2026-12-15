package com.shutu.im.desktop;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.*;

class DesktopSessionServiceTest {

    @Test
    void sha256IsStableHex64() {
        String hash = DesktopSessionService.sha256("token-plain");
        assertEquals(64, hash.length());
        assertEquals(hash, DesktopSessionService.sha256("token-plain"));
        assertNotEquals(hash, DesktopSessionService.sha256("other"));
    }

    @Test
    void exceptionCodesMatchContractStyle() {
        assertEquals("VALIDATION_FAILED", DesktopSessionException.validation("x").getCode());
        assertEquals("AUTH_REQUIRED", DesktopSessionException.auth("x").getCode());
        assertEquals("SESSION_REVOKED", DesktopSessionException.revoked("x").getCode());
        assertTrue(DesktopSessionException.conflict("x").isRetryable());
        DesktopSessionException.ErrorBody body = DesktopSessionException.expired("gone").toErrorBody("r1");
        assertEquals("SESSION_EXPIRED", body.code());
        assertEquals("r1", body.requestId());
        assertFalse(body.retryable());
    }
}
