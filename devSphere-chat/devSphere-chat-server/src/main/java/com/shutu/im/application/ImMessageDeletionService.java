package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImMessageLocator;
import com.shutu.im.domain.ImMessageVisibilityPolicy;
import com.shutu.im.protocol.ImActionRequests;
import com.shutu.im.protocol.ImActionViews;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.SQLException;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;

/**
 * 个人消息删除：只影响本人可见性，不修改消息行与房间序号。
 * <p>
 * 幂等：重复删除命中主键，不产生第二行，也不重复写事件。
 */
@Service
public class ImMessageDeletionService {

    private static final Logger log = LoggerFactory.getLogger(ImMessageDeletionService.class);

    private final DataSource dataSource;
    private final ImProtocolCodec codec = new ImProtocolCodec();
    private final boolean enabled;
    private final int batchMax;

    public ImMessageDeletionService(DataSource dataSource,
                                    @Value("${im.message.action.delete.enabled:false}") boolean enabled,
                                    @Value("${im.message.delete.batch-max:100}") int batchMax) {
        this.dataSource = dataSource;
        this.enabled = enabled;
        this.batchMax = batchMax > 0 ? batchMax : 100;
    }

    @Transactional(rollbackFor = Exception.class)
    public ImActionViews.DeleteResultView delete(ImActor actor, String roomIdStr, String messageIdStr) {
        requireEnabled();
        long roomId = parseRoomId(roomIdStr);
        long messageId = parseMessageId(messageIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            ImMessageLocator.MessageRow row = ImMessageLocator.find(conn, roomId, messageId);
            if (row == null) {
                throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message not found");
            }
            boolean inserted = markDeleted(conn, actor.userId(), roomId, messageId);
            if (inserted) {
                cancelPendingReminders(conn, actor.userId(), messageId);
                writeEvent(conn, actor.userId(), roomId, messageId);
            }
            return new ImActionViews.DeleteResultView(Long.toString(messageId), true);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("delete message failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImActionViews.BatchDeleteResultView batchDelete(ImActor actor, String roomIdStr,
                                                           ImActionRequests.BatchDelete request) {
        requireEnabled();
        if (request == null || request.messageIds() == null || request.messageIds().isEmpty()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "messageIds required");
        }
        if (request.messageIds().size() > batchMax) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED,
                    "too many messages (max " + batchMax + ")");
        }
        long roomId = parseRoomId(roomIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            List<String> deleted = new ArrayList<>();
            List<String> missing = new ArrayList<>();
            List<String> denied = new ArrayList<>();
            for (String rawId : new LinkedHashSet<>(request.messageIds())) {
                long messageId;
                try {
                    messageId = parseMessageId(rawId);
                } catch (ImProtocolException ex) {
                    missing.add(rawId);
                    continue;
                }
                ImMessageLocator.MessageRow row = ImMessageLocator.find(conn, roomId, messageId);
                if (row == null) {
                    missing.add(rawId);
                    continue;
                }
                if (markDeleted(conn, actor.userId(), roomId, messageId)) {
                    cancelPendingReminders(conn, actor.userId(), messageId);
                    writeEvent(conn, actor.userId(), roomId, messageId);
                }
                deleted.add(Long.toString(messageId));
            }
            return new ImActionViews.BatchDeleteResultView(deleted, missing, denied);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("batch delete failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    private boolean markDeleted(Connection conn, long userId, long roomId, long messageId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT IGNORE INTO im_message_deletion (user_id, message_id, room_id, deleted_at)
                VALUES (?,?,?,CURRENT_TIMESTAMP(3))
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, messageId);
            ps.setLong(3, roomId);
            return ps.executeUpdate() > 0;
        }
    }

    private void cancelPendingReminders(Connection conn, long userId, long messageId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_message_reminder SET status='CANCELLED'
                WHERE user_id=? AND message_id=? AND status='PENDING'
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, messageId);
            ps.executeUpdate();
        } catch (SQLException ex) {
            if (!tableMissing(ex)) {
                throw ex;
            }
        }
    }

    private void writeEvent(Connection conn, long userId, long roomId, long messageId) {
        Map<String, Object> payload = new LinkedHashMap<>();
        payload.put("messageId", Long.toString(messageId));
        payload.put("roomId", Long.toString(roomId));
        payload.put("action", "DELETE_PERSONAL");
        try {
            ImEventWriter.writeUser(conn, codec, userId, ImEventType.MESSAGE_DELETED_PERSONAL,
                    Long.toString(messageId), 1, payload);
        } catch (SQLException ex) {
            log.warn("personal delete event write failed userId={} messageId={}", userId, messageId, ex);
        }
    }

    private void requireEnabled() {
        if (!enabled) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "message delete disabled");
        }
    }

    private static long parseRoomId(String value) {
        try {
            return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", value));
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
    }

    private static long parseMessageId(String value) {
        try {
            return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("messageId", value));
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
    }

    private static boolean tableMissing(SQLException ex) {
        String msg = ex.getMessage();
        if (msg == null) {
            return false;
        }
        String lower = msg.toLowerCase();
        return lower.contains("doesn't exist") || lower.contains("unknown table");
    }

    private static ImProtocolException unavailable(String message, SQLException ex) {
        return new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, message + ": " + ex.getMessage());
    }
}
