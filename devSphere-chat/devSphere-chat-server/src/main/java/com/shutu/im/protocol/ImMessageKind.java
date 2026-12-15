package com.shutu.im.protocol;

/**
 * 新协议消息类型（字符串）。对外一律使用本枚举名，不用数字。
 */
public enum ImMessageKind {
    TEXT,
    IMAGE,
    FILE,
    CODE,
    SYSTEM,
    /** 旧语音，首期只识别不完整实现 */
    VOICE_LEGACY,
    /** 旧视频，首期只识别不完整实现 */
    VIDEO_LEGACY,
    /** 旧撤回类型兼容读取；新协议用 status=RECALLED + MESSAGE_RECALLED 事件 */
    RECALL_LEGACY,
    /** 语音通话记录卡片（仅服务端可写） */
    CALL_AUDIO,
    /** 视频通话记录卡片（仅服务端可写） */
    CALL_VIDEO;

    /**
     * 后端旧数字 type → 新 kind。
     * 后端：1文本 2撤回 3图片 4语音 5视频 6文件 7群通话邀请 8语音通话记录 9视频通话记录。
     * 前端曾出现 FILE=4 / 视频=6 冲突，新协议禁止再用数字。
     */
    public static ImMessageKind fromLegacyType(Integer legacyType) {
        if (legacyType == null) {
            return TEXT;
        }
        return switch (legacyType) {
            case 1 -> TEXT;
            case 2 -> RECALL_LEGACY;
            case 3 -> IMAGE;
            case 4 -> VOICE_LEGACY;
            case 5 -> VIDEO_LEGACY;
            case 6 -> FILE;
            case 8 -> CALL_AUDIO;
            case 9 -> CALL_VIDEO;
            default -> throw new IllegalArgumentException("Unknown legacy message type: " + legacyType);
        };
    }

    public Integer toLegacyTypeOrNull() {
        return switch (this) {
            case TEXT -> 1;
            case RECALL_LEGACY -> 2;
            case IMAGE -> 3;
            case VOICE_LEGACY -> 4;
            case VIDEO_LEGACY -> 5;
            case FILE -> 6;
            case CALL_AUDIO -> 8;
            case CALL_VIDEO -> 9;
            case CODE, SYSTEM -> null;
        };
    }

    /** 通话记录卡片；只允许服务端组装，客户端发送入口必须拒绝。 */
    public boolean isCallRecord() {
        return this == CALL_AUDIO || this == CALL_VIDEO;
    }
}
