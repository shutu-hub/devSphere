package com.shutu.im.protocol;

import java.util.List;

/**
 * 对外视图模型，不直接暴露实体。
 */
public final class ImViews {

    private ImViews() {
    }

    public record ErrorBody(
            String code,
            String message,
            String requestId,
            boolean retryable
    ) {
    }

    public record CursorPage<T>(
            List<T> items,
            String nextCursor,
            boolean hasMore,
            String upperBound
    ) {
    }

    public record MessageView(
            String roomId,
            String messageId,
            String messageSeq,
            int messageVersion,
            String clientMessageId,
            String fromUserId,
            String kind,
            String status,
            ImRequests.MessageBody body,
            String replyToMessageId,
            String createdAt,
            String recalledAt
    ) {
    }

    public record ConversationView(
            String roomId,
            String roomType,
            String membershipStatus,
            long membershipVersion,
            String latestMessageSeq,
            String roomEventWatermark,
            String readSeq,
            String minVisibleSeq,
            boolean pinned,
            boolean muted,
            boolean hidden,
            MessageView lastMessage,
            int unreadCount
    ) {
    }

    public record MemberView(
            String userId,
            String role,
            String membershipStatus,
            String joinedMessageSeq
    ) {
    }

    public record ContactView(
            String userId,
            String displayName,
            String avatar,
            String remark,
            String relationshipStatus
    ) {
    }

    public record NoticeView(
            String noticeId,
            String noticeType,
            String fromUserId,
            String toUserId,
            String processStatus,
            boolean read,
            String createdAt
    ) {
    }

    public record AttachmentView(
            String attachmentId,
            String name,
            String mimeType,
            long sizeBytes,
            String sha256,
            String status
    ) {
    }

    public record BootstrapView(
            String currentUserId,
            List<String> capabilities,
            String userEventWatermark,
            List<ConversationView> conversations,
            NoticeSummary noticeSummary
    ) {
    }

    public record NoticeSummary(
            int unreadCount,
            int pendingRequests
    ) {
    }

    public record SyncEventView(
            String eventId,
            String scope,
            String scopeId,
            String eventSeq,
            String eventType,
            String referenceId,
            Integer referenceVersion,
            Object data
    ) {
    }

    public record AckPersisted(
            String stage,
            String roomId,
            String clientMessageId,
            String messageId,
            String messageSeq,
            String createdAt
    ) {
        public static AckPersisted of(String roomId, String clientMessageId, String messageId,
                                      String messageSeq, String createdAt) {
            return new AckPersisted("PERSISTED", roomId, clientMessageId, messageId, messageSeq, createdAt);
        }
    }
}
