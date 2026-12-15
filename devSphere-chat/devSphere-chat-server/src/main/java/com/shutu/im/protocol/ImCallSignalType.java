package com.shutu.im.protocol;

import java.util.Locale;

/**
 * 旧 WS RTC_SIGNAL 信令类型白名单。
 * 与前端 WebRTCService 的 wire 值保持一致（小写下划线）。
 */
public enum ImCallSignalType {
    OFFER("offer", true),
    ANSWER("answer", true),
    CANDIDATE("candidate", false),
    HANGUP("hangup", true),
    REJECT("reject", true),
    BUSY("busy", true),
    NEW_MEMBER("new_member", false);

    private final String wire;
    private final boolean persistent;

    ImCallSignalType(String wire, boolean persistent) {
        this.wire = wire;
        this.persistent = persistent;
    }

    public String wire() {
        return wire;
    }

    /**
     * 是否需要事务写会话状态。候选与成员广播为高频信令，只走节点内存快路径。
     */
    public boolean isPersistent() {
        return persistent;
    }

    public static ImCallSignalType fromWire(String value) {
        if (value == null || value.isBlank()) {
            return null;
        }
        String normalized = value.trim().toLowerCase(Locale.ROOT).replace('-', '_');
        for (ImCallSignalType type : values()) {
            if (type.wire.equals(normalized)) {
                return type;
            }
        }
        return null;
    }
}
