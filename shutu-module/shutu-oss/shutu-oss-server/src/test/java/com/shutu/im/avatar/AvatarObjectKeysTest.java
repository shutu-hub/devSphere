package com.shutu.im.avatar;

import org.junit.jupiter.api.Test;

import java.util.HashSet;
import java.util.Set;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

class AvatarObjectKeysTest {

    @Test
    void buildsUniqueOwnedObjectKeys() {
        Set<String> keys = new HashSet<>();
        for (int i = 0; i < 20; i++) {
            String key = AvatarObjectKeys.objectKey("upload", 7L, "png");
            assertTrue(key.startsWith("upload/avatars/7/"));
            assertTrue(key.endsWith(".png"));
            assertTrue(AvatarObjectKeys.deletable("upload", 7L, key));
            assertFalse(AvatarObjectKeys.deletable("upload", 8L, key));
            keys.add(key);
        }
        assertEquals(20, keys.size());
    }

    @Test
    void rejectsConsolePortAndUnsafeDeletes() {
        assertThrows(IllegalArgumentException.class,
                () -> AvatarObjectKeys.publicBase(null, "http://127.0.0.1:9001", null, "devsphere"));
        assertFalse(AvatarObjectKeys.deletable("upload", 7L, "upload/avatars/7/../secret.png"));
        assertFalse(AvatarObjectKeys.deletable("upload", 7L, "other/avatars/7/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png"));
        assertEquals("https://cdn.example.com/devsphere/upload/avatars/7/a.png",
                AvatarObjectKeys.publicUrl("https://cdn.example.com/devsphere", "upload/avatars/7/a.png"));
    }
}
