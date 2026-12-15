package com.shutu.im.domain;

/**
 * 通话作用域：P2P 双人通话与 GROUP 群聊 mesh 通话共用同一套会话模型。
 */
public enum ImCallScope {
    P2P,
    GROUP;

    public static ImCallScope require(String value) {
        if (value == null || value.isBlank()) {
            throw new IllegalArgumentException("scope required");
        }
        try {
            return valueOf(value.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            throw new IllegalArgumentException("unknown call scope: " + value);
        }
    }

    public boolean isGroup() {
        return this == GROUP;
    }
}
