package com.shutu.gateway.filter;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

class GatewayImRouteGuardTest {

    @Test
    void blocksInternalAndOversizedAvatarUploads() {
        assertTrue(GatewayImRouteGuard.internalPath("/internal/im/v1/avatars"));
        assertTrue(GatewayImRouteGuard.internalPath("/oss/internal/im/v1/avatars"));
        assertFalse(GatewayImRouteGuard.internalPath("/auth/desktop/v1/me/avatar"));
        assertTrue(GatewayImRouteGuard.avatarUpload("POST", "/auth/desktop/v1/me/avatar"));
        assertTrue(GatewayImRouteGuard.contentLengthExceeds("9000000", GatewayImRouteGuard.AVATAR_MAX_CONTENT_LENGTH));
        assertFalse(GatewayImRouteGuard.contentLengthExceeds("100", GatewayImRouteGuard.AVATAR_MAX_CONTENT_LENGTH));
    }
}
