package com.shutu.im.domain;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;

/**
 * 坐席在线状态。OFFLINE/PAUSED 不可领取新会话。
 */
public enum ReceptionAgentStatus {
    OFFLINE,
    AVAILABLE,
    BUSY,
    PAUSED;

    public static ReceptionAgentStatus require(String raw) {
        if (raw == null || raw.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "agent status required");
        }
        try {
            return ReceptionAgentStatus.valueOf(raw.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "unknown agent status: " + raw);
        }
    }

    public boolean canClaim() {
        return this == AVAILABLE || this == BUSY;
    }
}
