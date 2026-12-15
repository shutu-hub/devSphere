package com.shutu.im.protocol;

import java.util.List;

/**
 * 消息操作类请求体。所有 userId 均取自认证上下文，不接受客户端传入。
 */
public final class ImActionRequests {

    private ImActionRequests() {
    }

    public record BatchDelete(
            List<String> messageIds,
            String clientMutationId
    ) {
    }

    public record ForwardMessages(
            List<String> messageIds,
            List<String> targetRoomIds,
            String note,
            String clientMutationId
    ) {
    }

    public record CreateFavorite(
            String roomId,
            String messageId,
            String clientMutationId
    ) {
    }

    public record TranslateMessage(
            String targetLanguage,
            String clientRequestId
    ) {
    }

    public record CreateReminder(
            String roomId,
            String messageId,
            String remindAt,
            String clientMutationId
    ) {
    }
}
