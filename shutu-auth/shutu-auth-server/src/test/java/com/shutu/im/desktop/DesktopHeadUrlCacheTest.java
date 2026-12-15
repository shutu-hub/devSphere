package com.shutu.im.desktop;

import com.shutu.commons.security.user.UserDetail;
import org.junit.jupiter.api.Test;

import java.util.HashMap;
import java.util.List;
import java.util.Map;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

class DesktopHeadUrlCacheTest {

    @Test
    void refreshesOnlyLiveTokensAndKeepsRemainingTtl() {
        Map<String, UserDetail> users = new HashMap<>();
        Map<String, Long> expires = new HashMap<>();
        Map<String, Long> savedExpires = new HashMap<>();

        UserDetail live = new UserDetail();
        live.setId(7L);
        live.setHeadUrl("old");
        users.put("live", live);
        expires.put("live", 90L);

        UserDetail other = new UserDetail();
        other.setId(8L);
        other.setHeadUrl("other");
        users.put("other", other);
        expires.put("other", 90L);

        expires.put("expired", 0L);
        users.put("revoked", null);

        DesktopHeadUrlCache.TokenCache cache = new DesktopHeadUrlCache.TokenCache() {
            @Override
            public UserDetail getUser(String accessToken) {
                return users.get(accessToken);
            }

            @Override
            public Long getExpire(String accessToken) {
                return expires.get(accessToken);
            }

            @Override
            public void saveUser(String accessToken, UserDetail user, long expireSeconds) {
                users.put(accessToken, user);
                savedExpires.put(accessToken, expireSeconds);
            }
        };

        DesktopHeadUrlCache.refresh(List.of("live", "other", "expired", "revoked", "missing"),
                7L, "https://cdn.example.com/new.png", cache);

        assertEquals("https://cdn.example.com/new.png", users.get("live").getHeadUrl());
        assertEquals(90L, savedExpires.get("live"));
        assertEquals("other", users.get("other").getHeadUrl());
        assertNull(savedExpires.get("other"));
        assertNull(savedExpires.get("expired"));
        assertNull(savedExpires.get("revoked"));
        assertNull(savedExpires.get("missing"));
    }

    @Test
    void collectsAccessTokensFromSessionKeys() {
        List<String> tokens = DesktopHeadUrlCache.accessTokens(
                List.of("s1", "s2", "blank"),
                sessionId -> switch (sessionId) {
                    case "s1" -> "token-a";
                    case "s2" -> "";
                    default -> null;
                });
        assertEquals(List.of("token-a"), tokens);
    }
}
