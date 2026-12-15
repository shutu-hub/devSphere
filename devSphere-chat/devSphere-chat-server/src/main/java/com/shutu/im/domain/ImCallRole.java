package com.shutu.im.domain;

/**
 * 参与者在通话中的角色。
 */
public enum ImCallRole {
    CALLER,
    CALLEE,
    MEMBER;

    public static ImCallRole require(String value) {
        if (value == null || value.isBlank()) {
            throw new IllegalArgumentException("role required");
        }
        try {
            return valueOf(value.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            throw new IllegalArgumentException("unknown call role: " + value);
        }
    }

    public boolean canInitiate() {
        return this == CALLER;
    }
}
