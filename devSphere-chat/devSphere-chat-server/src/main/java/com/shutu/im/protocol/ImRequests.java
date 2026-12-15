package com.shutu.im.protocol;

import java.util.List;

/**
 * HTTP / WS 共用请求模型。所有 ID 均为字符串。阶段一仅冻结契约，无业务 Controller。
 */
public final class ImRequests {

    private ImRequests() {
    }

    public record MessageBody(
            String text,
            String language,
            String code,
            List<AttachmentRef> attachments
    ) {
    }

    public record AttachmentRef(
            String attachmentId,
            String name,
            String mimeType,
            Long sizeBytes,
            String sha256
    ) {
    }

    public record SendMessage(
            String roomId,
            String clientMessageId,
            String kind,
            MessageBody body,
            String replyToMessageId
    ) {
    }

    public record RecallMessage(
            String roomId,
            String messageId,
            String clientMutationId
    ) {
    }

    public record ReportRead(
            String messageSeq
    ) {
    }

    public record UpdatePreferences(
            Boolean pinned,
            Boolean muted,
            Boolean hidden,
            String clientMutationId
    ) {
    }

    public record ClearHistory(
            String clientMutationId
    ) {
    }

    public record CreateGroup(
            String name,
            String avatar,
            List<String> memberUserIds,
            String clientMutationId
    ) {
    }

    public record InviteMembers(
            List<String> memberUserIds,
            String clientMutationId
    ) {
    }

    public record ContactRequest(
            String targetUserId,
            String message,
            String clientMutationId
    ) {
    }

    public record ResolveContactRequest(
            String noticeId,
            String decision,
            String clientMutationId
    ) {
    }

    public record CreateReceptionPoint(
            String name,
            String avatar,
            String description,
            String status,
            String timezone,
            Integer queueLimit,
            Integer agentConcurrencyLimit,
            String welcomeMessage,
            String allowedMessageKinds,
            Boolean allowAttachments,
            String clientMutationId
    ) {
    }

    public record UpdateReceptionPoint(
            String name,
            String avatar,
            String description,
            String status,
            String timezone,
            Integer queueLimit,
            Integer agentConcurrencyLimit,
            String welcomeMessage,
            String allowedMessageKinds,
            Boolean allowAttachments,
            Integer expectedConfigVersion,
            String clientMutationId
    ) {
    }

    public record UpsertReceptionAgent(
            String agentUserId,
            String role,
            Integer capacity,
            String clientMutationId
    ) {
    }

    public record CreateReceptionSession(
            String receptionPointId,
            String subject,
            String metadata,
            Integer priority,
            String clientMutationId
    ) {
    }

    public record ReceptionSessionAction(
            String reason,
            String expectedVersion,
            String targetAgentUserId,
            String clientMutationId
    ) {
    }

    public record UpdateReceptionAgentStatus(
            String status,
            String clientMutationId
    ) {
    }
}
