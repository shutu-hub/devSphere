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

    /** 被引用消息的安全摘要；消息不可见时仅返回 recalled/deleted 标记，不返回正文。 */
    public record ReplyPreviewView(
            String messageId,
            String fromUserId,
            String kind,
            String snippet,
            boolean recalled,
            boolean deleted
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
            String recalledAt,
            String eventId,
            String eventSeq,
            ReplyPreviewView replyPreview
    ) {
        /** 查询路径无事件上下文时使用。 */
        public MessageView(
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
            this(roomId, messageId, messageSeq, messageVersion, clientMessageId, fromUserId, kind, status,
                    body, replyToMessageId, createdAt, recalledAt, null, null, null);
        }

        /** 写入路径带事件上下文。 */
        public MessageView(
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
                String recalledAt,
                String eventId,
                String eventSeq
        ) {
            this(roomId, messageId, messageSeq, messageVersion, clientMessageId, fromUserId, kind, status,
                    body, replyToMessageId, createdAt, recalledAt, eventId, eventSeq, null);
        }

        public MessageView withReplyPreview(ReplyPreviewView preview) {
            return new MessageView(roomId, messageId, messageSeq, messageVersion, clientMessageId, fromUserId,
                    kind, status, body, replyToMessageId, createdAt, recalledAt, eventId, eventSeq, preview);
        }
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
            String relationshipStatus,
            List<String> tagIds,
            boolean specialCare
    ) {
        /** 兼容无标签上下文（搜索、名片）的构造。 */
        public ContactView(String userId, String displayName, String avatar, String remark,
                           String relationshipStatus) {
            this(userId, displayName, avatar, remark, relationshipStatus, List.of(), false);
        }
    }

    public record ContactTagView(
            String tagId,
            String name,
            String color,
            String sysKey,
            int sortOrder,
            int contactCount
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
            NoticeSummary noticeSummary,
            String contactVersion
    ) {
        public BootstrapView(String currentUserId, List<String> capabilities, String userEventWatermark,
                             List<ConversationView> conversations, NoticeSummary noticeSummary) {
            this(currentUserId, capabilities, userEventWatermark, conversations, noticeSummary, null);
        }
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

    public record ReceptionPointView(
            String receptionPointId,
            String name,
            String avatar,
            String description,
            String status,
            String timezone,
            int queueLimit,
            int agentConcurrencyLimit,
            String welcomeMessage,
            String allowedMessageKinds,
            boolean allowAttachments,
            long configVersion,
            boolean acceptingVisitors,
            Integer approximateQueueLength,
            String updatedAt
    ) {
    }

    public record ReceptionSessionView(
            String sessionId,
            String receptionPointId,
            String visitorUserId,
            String roomId,
            String status,
            int priority,
            String assignedAgentUserId,
            String stateVersion,
            String subject,
            Integer queuePosition,
            String queueEnteredAt,
            String assignedAt,
            String lastActivityAt,
            String closedAt,
            String createdAt
    ) {
    }

    public record ReceptionAgentView(
            String receptionPointId,
            String agentUserId,
            String role,
            String status,
            int capacity,
            int activeAssignments,
            String authorizationStatus,
            String stateVersion,
            String updatedAt
    ) {
    }

    public record ReceptionAuditView(
            String auditId,
            String sessionId,
            String receptionPointId,
            String actorUserId,
            String action,
            String fromStatus,
            String toStatus,
            String reason,
            String requestId,
            String clientMutationId,
            String createdAt
    ) {
    }

    public record ReceptionMetricsView(
            String receptionPointId,
            String from,
            String to,
            long waitingCount,
            long activeCount,
            long closedCount,
            Double averageWaitSeconds,
            List<ReceptionAgentLoadView> agentLoads
    ) {
    }

    public record ReceptionAgentLoadView(
            String agentUserId,
            String status,
            int capacity,
            int activeAssignments
    ) {
    }
}
