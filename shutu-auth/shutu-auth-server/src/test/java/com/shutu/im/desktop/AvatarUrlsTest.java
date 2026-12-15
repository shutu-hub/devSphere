package com.shutu.im.desktop;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

class AvatarUrlsTest {

    @Test
    void matchesObjectKeyIgnoringQuery() {
        assertTrue(AvatarUrls.pointsAt(
                "https://cdn.example.com/upload/avatars/7/a.png?x=1",
                "upload/avatars/7/a.png"));
        assertFalse(AvatarUrls.pointsAt(
                "https://cdn.example.com/upload/avatars/7/b.png",
                "upload/avatars/7/a.png"));
        assertFalse(AvatarUrls.pointsAt(null, "upload/avatars/7/a.png"));
    }
}
