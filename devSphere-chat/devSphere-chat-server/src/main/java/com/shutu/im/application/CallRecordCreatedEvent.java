package com.shutu.im.application;

/**
 * 通话记录卡片已落库。旧 WS 通道监听后向房间成员广播 CHAT 帧，
 * 新协议客户端由 im_event → outbox 自动推送，两条通道互不重复。
 */
public record CallRecordCreatedEvent(
        long roomId,
        long fromUserId,
        String messageId,
        String clientMessageId,
        String content,
        int legacyType,
        String createdAt
) {
}
