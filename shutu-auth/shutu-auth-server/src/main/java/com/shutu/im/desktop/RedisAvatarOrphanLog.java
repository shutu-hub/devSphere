package com.shutu.im.desktop;

import com.shutu.commons.tools.redis.RedisUtils;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.stereotype.Component;

@Slf4j
@Component
@RequiredArgsConstructor
public class RedisAvatarOrphanLog implements AvatarOrphanLog {

    static final String KEY = "im:avatar:orphan";

    private final RedisUtils redisUtils;

    @Override
    public void record(long userId, String objectKey, String reason) {
        String payload = "{\"userId\":" + userId
                + ",\"objectKey\":\"" + escape(objectKey)
                + "\",\"reason\":\"" + escape(reason) + "\"}";
        log.error("avatar orphan object userId={} objectKey={} reason={}", userId, objectKey, reason);
        try {
            redisUtils.leftPush(KEY, payload, RedisUtils.NOT_EXPIRE);
        } catch (RuntimeException ex) {
            log.error("avatar orphan queue write failed userId={} objectKey={}", userId, objectKey);
        }
    }

    private static String escape(String value) {
        if (value == null) {
            return "";
        }
        return value.replace("\\", "\\\\").replace("\"", "\\\"");
    }
}
