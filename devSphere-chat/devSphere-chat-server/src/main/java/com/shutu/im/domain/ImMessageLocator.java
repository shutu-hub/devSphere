package com.shutu.im.domain;

import com.shutu.im.persistence.ImMessageTables;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;

import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * 消息行定位唯一入口：按 room_id % 3 命中热表，未命中再回查 archive。
 * 业务代码禁止自行拼接消息表名。
 */
public final class ImMessageLocator {

    private static final String COLS = """
            server_msg_id, room_seq, from_uid, room_id, type, content, body_json,
            create_time, recalled_at, message_version, reply_msg_id
            """;

    private ImMessageLocator() {
    }

    public record MessageRow(
            long messageId,
            long roomId,
            long roomSeq,
            long fromUid,
            int type,
            String content,
            String bodyJson,
            Timestamp createTime,
            Timestamp recalledAt,
            int messageVersion,
            Long replyToMessageId
    ) {
        public boolean recalled() {
            return recalledAt != null;
        }
    }

    public static MessageRow find(Connection conn, long roomId, long messageId) throws SQLException {
        String hot = ImMessageTables.resolve(conn, roomId);
        boolean hasArchive = ImMessageTables.archiveExists(conn);
        String sql = hasArchive
                ? """
                SELECT %s FROM (
                  SELECT %s FROM %s WHERE room_id=? AND server_msg_id=?
                  UNION ALL
                  SELECT %s FROM %s WHERE room_id=? AND server_msg_id=?
                ) t LIMIT 1
                """.formatted(COLS, COLS, hot, COLS, ImMessageTables.ARCHIVE)
                : "SELECT %s FROM %s WHERE room_id=? AND server_msg_id=? LIMIT 1".formatted(COLS, hot);
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            ps.setLong(1, roomId);
            ps.setLong(2, messageId);
            if (hasArchive) {
                ps.setLong(3, roomId);
                ps.setLong(4, messageId);
            }
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? map(rs) : null;
            }
        }
    }

    /**
     * 批量定位，返回 messageId → row；缺失的 ID 不出现在结果中。
     */
    public static Map<Long, MessageRow> findAll(Connection conn, long roomId, Collection<Long> messageIds)
            throws SQLException {
        Map<Long, MessageRow> out = new LinkedHashMap<>();
        if (messageIds == null || messageIds.isEmpty()) {
            return out;
        }
        List<Long> ids = new ArrayList<>(messageIds);
        int batch = 200;
        for (int from = 0; from < ids.size(); from += batch) {
            List<Long> slice = ids.subList(from, Math.min(from + batch, ids.size()));
            String hot = ImMessageTables.resolve(conn, roomId);
            boolean hasArchive = ImMessageTables.archiveExists(conn);
            String placeholders = String.join(",", java.util.Collections.nCopies(slice.size(), "?"));
            String hotSql = "SELECT %s FROM %s WHERE room_id=? AND server_msg_id IN (%s)"
                    .formatted(COLS, hot, placeholders);
            String sql = hasArchive
                    ? hotSql + " UNION ALL SELECT %s FROM %s WHERE room_id=? AND server_msg_id IN (%s)"
                    .formatted(COLS, ImMessageTables.ARCHIVE, placeholders)
                    : hotSql;
            try (PreparedStatement ps = conn.prepareStatement(sql)) {
                int i = 1;
                ps.setLong(i++, roomId);
                for (Long id : slice) {
                    ps.setLong(i++, id);
                }
                if (hasArchive) {
                    ps.setLong(i++, roomId);
                    for (Long id : slice) {
                        ps.setLong(i++, id);
                    }
                }
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        MessageRow row = map(rs);
                        out.putIfAbsent(row.messageId(), row);
                    }
                }
            }
        }
        return out;
    }

    public static MessageRow require(Connection conn, long roomId, long messageId) throws SQLException {
        MessageRow row = find(conn, roomId, messageId);
        if (row == null) {
            throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message not found");
        }
        return row;
    }

    private static MessageRow map(ResultSet rs) throws SQLException {
        long replyRaw = rs.getLong("reply_msg_id");
        Long reply = rs.wasNull() ? null : replyRaw;
        int version = rs.getObject("message_version") == null ? 1 : rs.getInt("message_version");
        return new MessageRow(
                rs.getLong("server_msg_id"),
                rs.getLong("room_id"),
                rs.getLong("room_seq"),
                rs.getLong("from_uid"),
                rs.getInt("type"),
                rs.getString("content"),
                rs.getString("body_json"),
                rs.getTimestamp("create_time"),
                rs.getTimestamp("recalled_at"),
                version,
                reply);
    }
}
