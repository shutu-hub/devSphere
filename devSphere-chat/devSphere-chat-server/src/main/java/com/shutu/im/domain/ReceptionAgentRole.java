package com.shutu.im.domain;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;

/**
 * 接待点授权角色。与会话成员权限分离。
 */
public enum ReceptionAgentRole {
    AGENT,
    SUPERVISOR,
    ADMIN;

    public static ReceptionAgentRole require(String raw) {
        if (raw == null || raw.isBlank()) {
            return AGENT;
        }
        try {
            return ReceptionAgentRole.valueOf(raw.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "unknown agent role: " + raw);
        }
    }

    public boolean canManageAgents() {
        return this == SUPERVISOR || this == ADMIN;
    }

    public boolean canConfigurePoint() {
        return this == ADMIN;
    }

    public boolean canForceAssign() {
        return this == SUPERVISOR || this == ADMIN;
    }

    public boolean canViewAudit() {
        return this == SUPERVISOR || this == ADMIN;
    }

    public boolean canViewMetrics() {
        return this == SUPERVISOR || this == ADMIN || this == AGENT;
    }
}
