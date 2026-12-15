package com.shutu.im.desktop;

import java.time.Instant;

/**
 * 缓存缺失时的会话判定。即使数据库里的 access token 尚未过期，也不恢复已丢失的登录缓存。
 */
public final class DesktopAccessDecisions {

    private DesktopAccessDecisions() {
    }

    public static DesktopSessionException decide(boolean rowFound, boolean revoked, Instant accessExpiresAt, Instant now) {
        if (!rowFound) {
            return DesktopSessionException.auth("login required");
        }
        if (revoked) {
            return DesktopSessionException.revoked("session revoked");
        }
        if (accessExpiresAt == null || now == null || !accessExpiresAt.isAfter(now)) {
            return DesktopSessionException.expired("access token expired");
        }
        return DesktopSessionException.expired("access token expired");
    }
}
