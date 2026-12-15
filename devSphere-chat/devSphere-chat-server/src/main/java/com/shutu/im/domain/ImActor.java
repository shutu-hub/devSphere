package com.shutu.im.domain;

import java.util.Objects;

/**
 * 应用层不可变身份上下文。身份只来自认证，不来自请求正文。
 */
public record ImActor(
        long userId,
        String sessionId,
        String deviceId
) {
    public ImActor {
        if (userId <= 0) {
            throw new IllegalArgumentException("userId must be positive");
        }
    }

    public static ImActor ofUser(long userId) {
        return new ImActor(userId, null, null);
    }

    public static ImActor of(long userId, String sessionId, String deviceId) {
        return new ImActor(userId, sessionId, deviceId);
    }

    public String userIdString() {
        return Long.toString(userId);
    }

    public boolean sameUser(long other) {
        return userId == other;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof ImActor actor)) {
            return false;
        }
        return userId == actor.userId
                && Objects.equals(sessionId, actor.sessionId)
                && Objects.equals(deviceId, actor.deviceId);
    }
}
