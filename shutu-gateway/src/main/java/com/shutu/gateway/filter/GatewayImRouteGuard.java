package com.shutu.gateway.filter;

public final class GatewayImRouteGuard {

    /** 与认证服务 max-request-size 对齐，并高于 5 MiB 头像上限。 */
    public static final long AVATAR_MAX_CONTENT_LENGTH = 8L * 1024 * 1024;

    private GatewayImRouteGuard() {
    }

    public static boolean internalPath(String path) {
        if (path == null || path.isBlank()) {
            return false;
        }
        return "/internal".equals(path) || path.startsWith("/internal/") || path.contains("/internal/");
    }

    public static boolean avatarUpload(String method, String path) {
        return method != null
                && "POST".equalsIgnoreCase(method)
                && path != null
                && path.endsWith("/desktop/v1/me/avatar");
    }

    public static boolean contentLengthExceeds(String header, long max) {
        if (header == null || header.isBlank()) {
            return false;
        }
        try {
            return Long.parseLong(header.trim()) > max;
        } catch (NumberFormatException ex) {
            return false;
        }
    }
}
