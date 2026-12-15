package com.shutu.im.domain;

/**
 * 通话会话状态机：RINGING -> ACTIVE -> ENDED，任何活跃态均可直接结束。
 * 迁移合法性由本枚举单点判定，写库时再叠加条件更新保证并发安全。
 */
public enum ImCallStatus {
    RINGING,
    ACTIVE,
    ENDED;

    public boolean canTransitionTo(ImCallStatus next) {
        if (next == null) {
            return false;
        }
        return switch (this) {
            case RINGING -> next == ACTIVE || next == ENDED;
            case ACTIVE -> next == ENDED;
            case ENDED -> false;
        };
    }

    public boolean isLive() {
        return this != ENDED;
    }

    public static ImCallStatus require(String value) {
        if (value == null || value.isBlank()) {
            throw new IllegalArgumentException("status required");
        }
        try {
            return valueOf(value.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            throw new IllegalArgumentException("unknown call status: " + value);
        }
    }
}
