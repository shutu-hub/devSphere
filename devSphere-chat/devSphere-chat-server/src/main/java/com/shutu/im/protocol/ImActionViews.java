package com.shutu.im.protocol;

import java.util.List;

/**
 * 消息操作类视图。
 */
public final class ImActionViews {

    private ImActionViews() {
    }

    public record DeleteResultView(
            String messageId,
            boolean deleted
    ) {
    }

    public record BatchDeleteResultView(
            List<String> deleted,
            List<String> missing,
            List<String> denied
    ) {
    }

    public record ForwardTargetResult(
            String targetRoomId,
            List<String> messageIds,
            String error
    ) {
    }

    public record ForwardSkipped(
            String messageId,
            String reason
    ) {
    }

    public record ForwardResultView(
            List<ForwardTargetResult> results,
            List<ForwardSkipped> skipped
    ) {
    }

    /** status=OK 时 message 有值；EXPIRED 表示源消息已撤回/删除，正文置空。 */
    public record FavoriteView(
            String messageId,
            String roomId,
            String createdAt,
            String status,
            FavoriteMessageView message
    ) {
    }

    public record FavoriteMessageView(
            String kind,
            String fromUserId,
            String snippet,
            String createdAt
    ) {
    }

    public record TranslationView(
            String messageId,
            String targetLanguage,
            String sourceLanguage,
            String translatedText,
            String provider,
            boolean cached,
            int messageVersion
    ) {
    }

    public record ReminderView(
            String reminderId,
            String roomId,
            String messageId,
            String remindAt,
            String status,
            String createdAt,
            String firedAt
    ) {
    }
}
