package com.shutu.im.domain;

/**
 * 通话结束原因。messageToken 与前端既有通话气泡解析保持一致：
 * COMPLETED 输出 {@code DURATION:MM:SS}，其余输出枚举名（CANCELLED/REJECTED/MISSED/BUSY/FAILED/LOST）。
 */
public enum ImCallEndReason {
    /** 已接通并正常挂断 */
    COMPLETED,
    /** 主叫在被接听前取消 */
    CANCELLED,
    /** 被叫明确拒接 */
    REJECTED,
    /** 响铃超时无人接听 */
    MISSED,
    /** 目标忙线（已在另一通话中） */
    BUSY,
    /** 建立失败，例如媒体协商异常 */
    FAILED,
    /** 连接异常断开且无法确认正常结束 */
    LOST;

    public boolean isAnswered() {
        return this == COMPLETED;
    }

    public String messageToken(Integer durationSeconds) {
        if (this == COMPLETED) {
            return "DURATION:" + formatDuration(durationSeconds == null ? 0 : durationSeconds);
        }
        return name();
    }

    public static String formatDuration(int seconds) {
        int safe = Math.max(seconds, 0);
        int minutes = safe / 60;
        int remain = safe % 60;
        return String.format("%02d:%02d", minutes, remain);
    }

    public static ImCallEndReason require(String value) {
        if (value == null || value.isBlank()) {
            throw new IllegalArgumentException("reason required");
        }
        try {
            return valueOf(value.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            throw new IllegalArgumentException("unknown call end reason: " + value);
        }
    }

    public static ImCallEndReason ofNullable(String value) {
        if (value == null || value.isBlank()) {
            return null;
        }
        try {
            return valueOf(value.trim().toUpperCase());
        } catch (IllegalArgumentException ex) {
            return null;
        }
    }
}
