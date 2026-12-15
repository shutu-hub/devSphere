package com.shutu.im.desktop;

import org.junit.jupiter.api.Test;

import java.time.Instant;

import static org.junit.jupiter.api.Assertions.assertEquals;

class DesktopAccessDecisionsTest {

    @Test
    void distinguishesMissingRevokedAndExpiredSessions() {
        Instant now = Instant.parse("2026-03-07T00:00:00Z");
        assertEquals("AUTH_REQUIRED", DesktopAccessDecisions.decide(false, false, null, now).getCode());
        assertEquals("SESSION_REVOKED", DesktopAccessDecisions.decide(true, true, now.plusSeconds(60), now).getCode());
        assertEquals("SESSION_EXPIRED", DesktopAccessDecisions.decide(true, false, now.minusSeconds(1), now).getCode());
        assertEquals("SESSION_EXPIRED", DesktopAccessDecisions.decide(true, false, now.plusSeconds(60), now).getCode());
    }
}
