package com.shutu.model.dto;

import lombok.Data;

/**
 * 桌面设备会话契约 DTO。阶段一仅冻结字段，不提供可调用 Controller。
 * 与旧 sys_user_token 并存：旧表偏单用户单记录；新表按 deviceId 独立会话。
 */
public final class DesktopSessionDTO {

    private DesktopSessionDTO() {
    }

    @Data
    public static class LoginRequest {
        private String username;
        private String password;
        private String deviceId;
        private String deviceName;
        /** 可选：短信/验证码登录扩展 */
        private String captcha;
    }

    @Data
    public static class RefreshRequest {
        private String refreshToken;
        private String deviceId;
        /** 客户端重试窗口内相同请求应回放同一轮换结果 */
        private String refreshAttemptId;
    }

    @Data
    public static class SessionView {
        private String sessionId;
        private String userId;
        private String deviceId;
        private String deviceName;
        private String createdAt;
        private String lastSeenAt;
        private boolean current;
    }

    @Data
    public static class TokenPairView {
        private String accessToken;
        private String refreshToken;
        private String accessExpiresAt;
        private String refreshExpiresAt;
        private String sessionId;
        private String userId;
        private String deviceId;
    }

    @Data
    public static class RevokeRequest {
        private String sessionId;
        private String clientMutationId;
    }
}
