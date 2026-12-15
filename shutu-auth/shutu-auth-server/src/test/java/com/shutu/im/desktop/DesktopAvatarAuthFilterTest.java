package com.shutu.im.desktop;

import org.junit.jupiter.api.Test;
import org.springframework.mock.web.MockHttpServletRequest;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

class DesktopAvatarAuthFilterTest {

    @Test
    void matchesOnlyAvatarUploadPath() {
        MockHttpServletRequest ok = new MockHttpServletRequest("POST", "/auth/desktop/v1/me/avatar");
        ok.setServletPath("/desktop/v1/me/avatar");
        assertTrue(DesktopAvatarAuthFilter.isAvatarUpload(ok));

        MockHttpServletRequest get = new MockHttpServletRequest("GET", "/auth/desktop/v1/me/avatar");
        assertFalse(DesktopAvatarAuthFilter.isAvatarUpload(get));

        MockHttpServletRequest other = new MockHttpServletRequest("POST", "/auth/desktop/v1/sessions/login");
        assertFalse(DesktopAvatarAuthFilter.isAvatarUpload(other));
    }
}
