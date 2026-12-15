package com.shutu.im.domain;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;

import java.util.EnumSet;
import java.util.Map;
import java.util.Set;

/**
 * 公开接待会话状态机。REOPENED 作为动作结果，持久化为 WAITING。
 */
public enum ReceptionSessionStatus {
    NEW,
    WAITING,
    ASSIGNED,
    ACTIVE,
    PAUSED,
    CLOSED,
    EXPIRED;

    private static final Map<ReceptionSessionStatus, Set<ReceptionSessionStatus>> TRANSITIONS = Map.of(
            NEW, EnumSet.of(WAITING, EXPIRED, CLOSED),
            WAITING, EnumSet.of(ASSIGNED, EXPIRED, CLOSED),
            ASSIGNED, EnumSet.of(ACTIVE, WAITING, CLOSED, PAUSED),
            // ASSIGNED：主管转派时可保持/回到已分配
            ACTIVE, EnumSet.of(PAUSED, WAITING, CLOSED, ASSIGNED),
            PAUSED, EnumSet.of(ACTIVE, WAITING, CLOSED, ASSIGNED),
            CLOSED, EnumSet.of(WAITING),
            EXPIRED, EnumSet.noneOf(ReceptionSessionStatus.class)
    );

    public static ReceptionSessionStatus require(String raw) {
        if (raw == null || raw.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "status required");
        }
        try {
            return ReceptionSessionStatus.valueOf(raw.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "unknown status: " + raw);
        }
    }

    public void requireTransition(ReceptionSessionStatus to) {
        Set<ReceptionSessionStatus> allowed = TRANSITIONS.getOrDefault(this, Set.of());
        if (!allowed.contains(to)) {
            throw new ImProtocolException(ImErrorCode.SESSION_STATE_CONFLICT,
                    "illegal transition " + this + " -> " + to);
        }
    }

    public boolean isOpenQueueable() {
        return this == NEW || this == WAITING;
    }

    public boolean isAssignable() {
        return this == WAITING || this == NEW;
    }

    public boolean isLive() {
        return this == ASSIGNED || this == ACTIVE || this == PAUSED;
    }

    public boolean countsTowardAgentLoad() {
        return this == ASSIGNED || this == ACTIVE || this == PAUSED;
    }
}
