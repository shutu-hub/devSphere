package com.shutu.im.domain;

/**
 * 通话参与者的入会状态。
 */
public enum ImCallParticipantState {
    INVITED,
    JOINED,
    LEFT,
    REJECTED,
    MISSED;

    public boolean isPresent() {
        return this == JOINED;
    }

    public boolean isFinal() {
        return this == LEFT || this == REJECTED || this == MISSED;
    }

    public static ImCallParticipantState require(String value) {
        if (value == null || value.isBlank()) {
            throw new IllegalArgumentException("participant state required");
        }
        try {
            return valueOf(value.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            throw new IllegalArgumentException("unknown participant state: " + value);
        }
    }
}
