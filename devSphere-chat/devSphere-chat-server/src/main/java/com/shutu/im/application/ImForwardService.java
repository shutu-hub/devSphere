package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImMessageLocator;
import com.shutu.im.domain.ImMessageVisibilityPolicy;
import com.shutu.im.persistence.ImMessageTables;
import com.shutu.im.protocol.ImActionRequests;
import com.shutu.im.protocol.ImActionViews;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImMessageKind;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.nio.charset.StandardCharsets;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.SQLException;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.UUID;

/**
 * 消息转发：复用统一发送闭环创建目标房间的新消息。
 * <p>
 * 幂等：clientMessageId 由 (clientMutationId, targetRoomId, sourceMessageId) 派生，重试不会重复。
 * 本期只转发文本与代码；图片/文件需要重建附件引用，暂不支持并明确返回原因，避免复用源签名 URL 造成越权。
 */
@Service
public class ImForwardService {

    private static final Logger log = LoggerFactory.getLogger(ImForwardService.class);

    private final DataSource dataSource;
    private final ImMessageCommandService messageCommandService;
    private final ImProtocolCodec codec = new ImProtocolCodec();
    private final boolean enabled;
    private final int maxMessages;
    private final int maxTargets;

    public ImForwardService(DataSource dataSource,
                            ImMessageCommandService messageCommandService,
                            @Value("${im.message.action.forward.enabled:false}") boolean enabled,
                            @Value("${im.message.forward.max-messages:20}") int maxMessages,
                            @Value("${im.message.forward.max-targets:10}") int maxTargets) {
        this.dataSource = dataSource;
        this.messageCommandService = messageCommandService;
        this.enabled = enabled;
        this.maxMessages = maxMessages > 0 ? maxMessages : 20;
        this.maxTargets = maxTargets > 0 ? maxTargets : 10;
    }

    @Transactional(rollbackFor = Exception.class)
    public ImActionViews.ForwardResultView forward(ImActor actor, String sourceRoomIdStr,
                                                   ImActionRequests.ForwardMessages request) {
        requireEnabled();
        if (request == null || request.messageIds() == null || request.messageIds().isEmpty()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "messageIds required");
        }
        if (request.targetRoomIds() == null || request.targetRoomIds().isEmpty()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "targetRoomIds required");
        }
        if (request.messageIds().size() > maxMessages) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED,
                    "too many messages (max " + maxMessages + ")");
        }
        if (request.targetRoomIds().size() > maxTargets) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED,
                    "too many targets (max " + maxTargets + ")");
        }

        long sourceRoomId = parseRoomId(sourceRoomIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, sourceRoomId, actor.userId());
            List<ImActionViews.ForwardSkipped> skipped = new ArrayList<>();
            List<Forwardable> forwardable = new ArrayList<>();
            for (String rawId : new LinkedHashSet<>(request.messageIds())) {
                long messageId;
                try {
                    messageId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("messageId", rawId));
                } catch (IllegalArgumentException ex) {
                    skipped.add(new ImActionViews.ForwardSkipped(rawId, "INVALID_ID"));
                    continue;
                }
                ImMessageLocator.MessageRow row = ImMessageLocator.find(conn, sourceRoomId, messageId);
                if (row == null || !ImMessageVisibilityPolicy.isVisible(conn, sourceRoomId, actor.userId(), row)) {
                    skipped.add(new ImActionViews.ForwardSkipped(rawId, "MESSAGE_NOT_FOUND"));
                    continue;
                }
                ImMessageKind kind = kindOf(row.type());
                if (kind != ImMessageKind.TEXT && kind != ImMessageKind.CODE) {
                    skipped.add(new ImActionViews.ForwardSkipped(rawId, "UNSUPPORTED_KIND"));
                    continue;
                }
                forwardable.add(new Forwardable(messageId, kind, textOf(row)));
            }
            if (forwardable.isEmpty()) {
                return new ImActionViews.ForwardResultView(List.of(), skipped);
            }

            String mutationId = request.clientMutationId() == null || request.clientMutationId().isBlank()
                    ? UUID.randomUUID().toString()
                    : request.clientMutationId().trim();
            List<ImActionViews.ForwardTargetResult> results = new ArrayList<>();
            for (String targetRaw : new LinkedHashSet<>(request.targetRoomIds())) {
                long targetRoomId;
                try {
                    targetRoomId = parseRoomId(targetRaw);
                } catch (ImProtocolException ex) {
                    results.add(new ImActionViews.ForwardTargetResult(targetRaw, List.of(), "VALIDATION_FAILED"));
                    continue;
                }
                try {
                    ImAccessPolicy.requireSendableRoom(conn, targetRoomId, actor.userId());
                } catch (ImProtocolException ex) {
                    results.add(new ImActionViews.ForwardTargetResult(
                            Long.toString(targetRoomId), List.of(), ex.getCode().name()));
                    continue;
                }
                List<String> created = new ArrayList<>();
                try {
                    for (Forwardable src : forwardable) {
                        String clientMessageId = UUID.nameUUIDFromBytes(
                                ("fwd:" + mutationId + ":" + targetRoomId + ":" + src.messageId())
                                        .getBytes(StandardCharsets.UTF_8)).toString();
                        String text = request.note() == null || request.note().isBlank()
                                ? src.text()
                                : request.note().trim() + "\n" + src.text();
                        ImRequests.SendMessage sync = new ImRequests.SendMessage(
                                Long.toString(targetRoomId),
                                clientMessageId,
                                src.kind().name(),
                                new ImRequests.MessageBody(text, null, null, null),
                                null);
                        var view = messageCommandService.sendInConnection(conn, actor, sync);
                        markForwarded(conn, targetRoomId, Long.parseLong(view.messageId()),
                                src.messageId(), sourceRoomId);
                        created.add(view.messageId());
                    }
                    results.add(new ImActionViews.ForwardTargetResult(
                            Long.toString(targetRoomId), created, null));
                } catch (Exception ex) {
                    log.warn("forward to room {} failed", targetRoomId, ex);
                    results.add(new ImActionViews.ForwardTargetResult(
                            Long.toString(targetRoomId), created, "SERVICE_UNAVAILABLE"));
                }
            }
            return new ImActionViews.ForwardResultView(results, skipped);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "forward failed: " + ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    private void markForwarded(Connection conn, long targetRoomId, long newMessageId,
                               long sourceMessageId, long sourceRoomId) {
        try {
            String table = ImMessageTables.resolve(conn, targetRoomId);
            try (PreparedStatement ps = conn.prepareStatement(
                    "UPDATE " + table + " SET forwarded_from_message_id=?, forwarded_from_room_id=?"
                            + " WHERE server_msg_id=?")) {
                ps.setLong(1, sourceMessageId);
                ps.setLong(2, sourceRoomId);
                ps.setLong(3, newMessageId);
                ps.executeUpdate();
            }
        } catch (SQLException ex) {
            // V011 未执行时该列不存在；来源标记缺失不影响消息本体
            log.debug("mark forwarded skipped: {}", ex.getMessage());
        }
    }

    private ImMessageKind kindOf(int legacyType) {
        try {
            return ImMessageKind.fromLegacyType(legacyType);
        } catch (IllegalArgumentException ex) {
            return ImMessageKind.TEXT;
        }
    }

    private String textOf(ImMessageLocator.MessageRow row) {
        try {
            if (row.bodyJson() != null && !row.bodyJson().isBlank()) {
                var node = codec.mapper().readTree(row.bodyJson());
                var body = node.has("body") ? node.get("body") : node;
                if (body.hasNonNull("text")) {
                    return body.get("text").asText();
                }
                if (body.hasNonNull("code")) {
                    return body.get("code").asText();
                }
            }
        } catch (Exception ignored) {
            // 回退到 content
        }
        return row.content() == null ? "" : row.content();
    }

    private void requireEnabled() {
        if (!enabled) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "message forward disabled");
        }
    }

    private static long parseRoomId(String value) {
        try {
            return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", value));
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
    }

    private record Forwardable(long messageId, ImMessageKind kind, String text) {
    }
}
