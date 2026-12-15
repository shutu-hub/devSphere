package com.shutu.im.desktop;

import com.shutu.commons.security.user.UserDetail;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;

/**
 * 只更新仍然存在的 token 缓存。不创建新会话，并把原剩余有效期原样写回。
 */
public final class DesktopHeadUrlCache {

    private DesktopHeadUrlCache() {
    }

    public interface TokenCache {
        UserDetail getUser(String accessToken);

        Long getExpire(String accessToken);

        void saveUser(String accessToken, UserDetail user, long expireSeconds);
    }

    public static List<String> accessTokens(List<String> sessionIds, Function<String, Object> sessionValue) {
        List<String> tokens = new ArrayList<>();
        if (sessionIds == null || sessionValue == null) {
            return tokens;
        }
        for (String sessionId : sessionIds) {
            if (sessionId == null || sessionId.isBlank()) {
                continue;
            }
            Object raw = sessionValue.apply(sessionId);
            if (raw instanceof String token && !token.isBlank()) {
                tokens.add(token);
            }
        }
        return tokens;
    }

    public static void refresh(List<String> accessTokens, long userId, String headUrl, TokenCache cache) {
        if (accessTokens == null || headUrl == null || cache == null) {
            return;
        }
        for (String token : accessTokens) {
            if (token == null || token.isBlank()) {
                continue;
            }
            UserDetail user = cache.getUser(token);
            Long expire = cache.getExpire(token);
            if (user == null || user.getId() == null || user.getId() != userId) {
                continue;
            }
            if (expire == null || expire <= 0) {
                continue;
            }
            user.setHeadUrl(headUrl);
            cache.saveUser(token, user, expire);
        }
    }
}
