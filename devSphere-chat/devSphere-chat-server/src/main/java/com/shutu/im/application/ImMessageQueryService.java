package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImMessageLocator;
import com.shutu.im.domain.ImMessageVisibilityPolicy;
import com.shutu.im.persistence.ImMessageTables;
import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImMessageKind;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * 消息查询：历史/单条/搜索/文件。查询绝不更新已读。
 */
@Service
public class ImMessageQueryService {

    public static final int DEFAULT_LIMIT = 20;
    public static final int MAX_LIMIT = 100;
    public static final String SCOPE_ROOM_HISTORY = "ROOM_HISTORY";
    public static final String SCOPE_ROOM_SEARCH = "ROOM_SEARCH";
    public static final int MAX_KEYWORD_LENGTH = 64;
    private static final int PREVIEW_SNIPPET_LIMIT = 120;

    private final DataSource dataSource;
    private final ImCursorCodec cursorCodec;
    private final ImProtocolCodec codec;

    public ImMessageQueryService(DataSource dataSource, ImCursorCodec cursorCodec, ImProtocolCodec codec) {
        this.dataSource = dataSource;
        this.cursorCodec = cursorCodec;
        this.codec = codec;
    }

    @Transactional(readOnly = true)
    public ImViews.CursorPage<ImViews.MessageView> history(ImActor actor, String roomIdStr,
                                                           String cursor, Integer limit) {
        int pageSize = clampLimit(limit);
        long roomId = parseRoomId(roomIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            long minVisible = minVisibleSeq(conn, roomId, actor.userId());
            Long beforeSeq = null;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                cursorCodec.assertRoomContext(payload, roomIdStr, SCOPE_ROOM_HISTORY);
                beforeSeq = ImIdRules.toLongOrNull(payload.boundarySeq());
            }
            Set<Long> deleted = ImMessageVisibilityPolicy.deletedIds(conn, roomId, actor.userId());
            List<ImViews.MessageView> rows = loadHistory(conn, roomId, minVisible, beforeSeq,
                    pageSize + 1 + Math.min(deleted.size(), 50));
            rows.removeIf(v -> deleted.contains(Long.parseLong(v.messageId())));
            boolean hasMore = rows.size() > pageSize;
            if (hasMore) {
                rows = new ArrayList<>(rows.subList(0, pageSize));
            }
            attachReplyPreviews(conn, roomId, rows, deleted);
            String next = null;
            if (hasMore && !rows.isEmpty()) {
                ImViews.MessageView oldest = rows.get(rows.size() - 1);
                next = cursorCodec.encode(new ImCursorCodec.CursorPayload(
                        ImCursorCodec.CURSOR_VERSION, SCOPE_ROOM_HISTORY, roomIdStr,
                        oldest.messageSeq(), "none", Instant.now().getEpochSecond()));
            }
            String upperBound = rows.isEmpty() ? null : rows.get(0).messageSeq();
            return new ImViews.CursorPage<>(rows, next, hasMore, upperBound);
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "history failed: " + ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(readOnly = true)
    public ImViews.MessageView getMessage(ImActor actor, String roomIdStr, String messageIdStr) {
        long roomId = parseRoomId(roomIdStr);
        long messageId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("messageId", messageIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            long minVisible = minVisibleSeq(conn, roomId, actor.userId());
            ImViews.MessageView view = loadOne(conn, roomId, messageId);
            if (view == null) {
                throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message not found");
            }
            long seq = ImIdRules.toLongOrNull(view.messageSeq());
            if (seq <= minVisible) {
                throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message not visible");
            }
            if (ImMessageVisibilityPolicy.isDeletedBy(conn, actor.userId(), messageId)) {
                throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message deleted");
            }
            List<ImViews.MessageView> single = new ArrayList<>();
            single.add(view);
            attachReplyPreviews(conn, roomId, single, Set.of());
            return single.get(0);
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "get message failed: " + ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(readOnly = true)
    public ImViews.CursorPage<ImViews.MessageView> search(ImActor actor, String roomIdStr, String q,
                                                          String cursor) {
        if (q == null || q.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "q required");
        }
        String keyword = q.trim();
        if (keyword.length() > MAX_KEYWORD_LENGTH) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED,
                    "keyword too long (max " + MAX_KEYWORD_LENGTH + ")");
        }
        int pageSize = DEFAULT_LIMIT;
        long roomId = parseRoomId(roomIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            long minVisible = minVisibleSeq(conn, roomId, actor.userId());
            Long beforeSeq = null;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                cursorCodec.assertRoomContext(payload, roomIdStr, SCOPE_ROOM_SEARCH);
                beforeSeq = ImIdRules.toLongOrNull(payload.boundarySeq());
            }
            Set<Long> deleted = ImMessageVisibilityPolicy.deletedIds(conn, roomId, actor.userId());
            List<ImViews.MessageView> rows = loadSearch(conn, roomId, minVisible, keyword, beforeSeq,
                    pageSize + 1 + Math.min(deleted.size(), 50));
            rows.removeIf(v -> deleted.contains(Long.parseLong(v.messageId())));
            boolean hasMore = rows.size() > pageSize;
            if (hasMore) {
                rows = new ArrayList<>(rows.subList(0, pageSize));
            }
            attachReplyPreviews(conn, roomId, rows, deleted);
            String next = null;
            if (hasMore && !rows.isEmpty()) {
                ImViews.MessageView oldest = rows.get(rows.size() - 1);
                next = cursorCodec.encode(new ImCursorCodec.CursorPayload(
                        ImCursorCodec.CURSOR_VERSION, SCOPE_ROOM_SEARCH, roomIdStr,
                        oldest.messageSeq(), digest(q), Instant.now().getEpochSecond()));
            }
            return new ImViews.CursorPage<>(rows, next, hasMore, rows.isEmpty() ? null : rows.get(0).messageSeq());
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "search failed: " + ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(readOnly = true)
    public ImViews.CursorPage<ImViews.AttachmentView> listFiles(ImActor actor, String roomIdStr) {
        long roomId = parseRoomId(roomIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            long minVisible = minVisibleSeq(conn, roomId, actor.userId());
            List<ImViews.AttachmentView> items = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT a.attachment_id, a.name, a.mime_type, a.size_bytes, a.sha256
                    FROM im_message_attachment a
                    WHERE a.room_id=?
                    ORDER BY a.id DESC
                    LIMIT 100
                    """)) {
                ps.setLong(1, roomId);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        items.add(new ImViews.AttachmentView(
                                rs.getString("attachment_id"),
                                rs.getString("name"),
                                rs.getString("mime_type"),
                                rs.getLong("size_bytes"),
                                rs.getString("sha256"),
                                "READY"
                        ));
                    }
                }
            }
            List<ImViews.AttachmentView> visible = filterVisibleAttachments(conn, roomId, minVisible, items);
            return new ImViews.CursorPage<>(visible, null, false, null);
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "files failed: " + ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public static int clampLimit(Integer limit) {
        if (limit == null) {
            return DEFAULT_LIMIT;
        }
        if (limit < 1) {
            return 1;
        }
        return Math.min(limit, MAX_LIMIT);
    }

    private List<ImViews.MessageView> loadHistory(Connection conn, long roomId, long minVisible,
                                                  Long beforeSeq, int limit) throws SQLException {
        String hot = ImMessageTables.resolve(conn, roomId);
        boolean hasArchive = ImMessageTables.archiveExists(conn);
        String cols = """
                server_msg_id, room_seq, temp_id, from_uid, room_id, body_json, content,
                type, status, create_time, recalled_at, message_version, reply_msg_id
                """;
        String sql;
        if (hasArchive) {
            sql = beforeSeq == null
                    ? """
                    SELECT %s FROM (
                      SELECT %s FROM %s WHERE room_id=? AND room_seq>?
                      UNION ALL
                      SELECT %s FROM %s WHERE room_id=? AND room_seq>?
                    ) t ORDER BY room_seq DESC LIMIT ?
                    """.formatted(cols, cols, hot, cols, ImMessageTables.ARCHIVE)
                    : """
                    SELECT %s FROM (
                      SELECT %s FROM %s WHERE room_id=? AND room_seq>? AND room_seq<?
                      UNION ALL
                      SELECT %s FROM %s WHERE room_id=? AND room_seq>? AND room_seq<?
                    ) t ORDER BY room_seq DESC LIMIT ?
                    """.formatted(cols, cols, hot, cols, ImMessageTables.ARCHIVE);
        } else {
            sql = beforeSeq == null
                    ? """
                    SELECT %s FROM %s WHERE room_id=? AND room_seq>? ORDER BY room_seq DESC LIMIT ?
                    """.formatted(cols, hot)
                    : """
                    SELECT %s FROM %s WHERE room_id=? AND room_seq>? AND room_seq<? ORDER BY room_seq DESC LIMIT ?
                    """.formatted(cols, hot);
        }
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            int i = 1;
            if (hasArchive) {
                ps.setLong(i++, roomId);
                ps.setLong(i++, minVisible);
                if (beforeSeq != null) {
                    ps.setLong(i++, beforeSeq);
                }
                ps.setLong(i++, roomId);
                ps.setLong(i++, minVisible);
                if (beforeSeq != null) {
                    ps.setLong(i++, beforeSeq);
                }
                ps.setInt(i, limit);
            } else {
                ps.setLong(i++, roomId);
                ps.setLong(i++, minVisible);
                if (beforeSeq != null) {
                    ps.setLong(i++, beforeSeq);
                }
                ps.setInt(i, limit);
            }
            return mapMessages(ps);
        }
    }

    private List<ImViews.MessageView> loadSearch(Connection conn, long roomId, long minVisible, String q,
                                                 Long beforeSeq, int limit) throws SQLException {
        String table = ImMessageTables.resolve(conn, roomId);
        boolean hasArchive = ImMessageTables.archiveExists(conn);
        String like = "%" + q + "%";
        String cols = """
                server_msg_id, room_seq, temp_id, from_uid, room_id, body_json, content,
                type, status, create_time, recalled_at, message_version, reply_msg_id
                """;
        String hotWhere = beforeSeq == null
                ? "room_id=? AND room_seq>? AND recalled_at IS NULL AND (search_text LIKE ? OR content LIKE ?)"
                : "room_id=? AND room_seq>? AND room_seq<? AND recalled_at IS NULL AND (search_text LIKE ? OR content LIKE ?)";
        String sql;
        if (hasArchive) {
            sql = """
                    SELECT %s FROM (
                      SELECT %s FROM %s WHERE %s
                      UNION ALL
                      SELECT %s FROM %s WHERE %s
                    ) t ORDER BY room_seq DESC LIMIT ?
                    """.formatted(cols, cols, table, hotWhere, cols, ImMessageTables.ARCHIVE, hotWhere);
        } else {
            sql = "SELECT %s FROM %s WHERE %s ORDER BY room_seq DESC LIMIT ?".formatted(cols, table, hotWhere);
        }
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            int i = 1;
            i = bindSearch(ps, i, roomId, minVisible, beforeSeq, like);
            if (hasArchive) {
                i = bindSearch(ps, i, roomId, minVisible, beforeSeq, like);
            }
            ps.setInt(i, limit);
            return mapMessages(ps);
        }
    }

    private int bindSearch(PreparedStatement ps, int i, long roomId, long minVisible, Long beforeSeq, String like)
            throws SQLException {
        ps.setLong(i++, roomId);
        ps.setLong(i++, minVisible);
        if (beforeSeq != null) {
            ps.setLong(i++, beforeSeq);
        }
        ps.setString(i++, like);
        ps.setString(i++, like);
        return i;
    }

    private ImViews.MessageView loadOne(Connection conn, long roomId, long serverMsgId) throws SQLException {
        String hot = ImMessageTables.resolve(conn, roomId);
        String cols = """
                server_msg_id, room_seq, temp_id, from_uid, room_id, body_json, content,
                type, status, create_time, recalled_at, message_version, reply_msg_id
                """;
        String sql = ImMessageTables.archiveExists(conn)
                ? """
                SELECT %s FROM (
                  SELECT %s FROM %s WHERE room_id=? AND server_msg_id=?
                  UNION ALL
                  SELECT %s FROM %s WHERE room_id=? AND server_msg_id=?
                ) t LIMIT 1
                """.formatted(cols, cols, hot, cols, ImMessageTables.ARCHIVE)
                : """
                SELECT %s FROM %s WHERE room_id=? AND server_msg_id=? LIMIT 1
                """.formatted(cols, hot);
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            ps.setLong(1, roomId);
            ps.setLong(2, serverMsgId);
            if (ImMessageTables.archiveExists(conn)) {
                ps.setLong(3, roomId);
                ps.setLong(4, serverMsgId);
            }
            List<ImViews.MessageView> list = mapMessages(ps);
            return list.isEmpty() ? null : list.get(0);
        }
    }

    /**
     * 为引用消息补充安全摘要：已撤回/已删除时只给标记，不给正文。
     */
    private void attachReplyPreviews(Connection conn, long roomId, List<ImViews.MessageView> rows,
                                     Set<Long> deleted) throws SQLException {
        List<Long> replyIds = new ArrayList<>();
        for (ImViews.MessageView v : rows) {
            if (v.replyToMessageId() != null && !v.replyToMessageId().isBlank()) {
                replyIds.add(Long.parseLong(v.replyToMessageId()));
            }
        }
        if (replyIds.isEmpty()) {
            return;
        }
        Map<Long, ImMessageLocator.MessageRow> found = ImMessageLocator.findAll(conn, roomId, replyIds);
        for (int i = 0; i < rows.size(); i++) {
            ImViews.MessageView v = rows.get(i);
            if (v.replyToMessageId() == null || v.replyToMessageId().isBlank()) {
                continue;
            }
            long id = Long.parseLong(v.replyToMessageId());
            ImMessageLocator.MessageRow row = found.get(id);
            if (row == null) {
                rows.set(i, v.withReplyPreview(new ImViews.ReplyPreviewView(
                        Long.toString(id), null, null, "", false, true)));
                continue;
            }
            boolean isDeleted = deleted.contains(id);
            boolean recalled = row.recalled();
            String snippet = isDeleted || recalled ? "" : snippetOf(row.content());
            rows.set(i, v.withReplyPreview(new ImViews.ReplyPreviewView(
                    Long.toString(id), Long.toString(row.fromUid()), kindOf(row).name(),
                    snippet, recalled, isDeleted)));
        }
    }

    private static String snippetOf(String content) {
        if (content == null || content.isBlank()) {
            return "";
        }
        return content.length() > PREVIEW_SNIPPET_LIMIT
                ? content.substring(0, PREVIEW_SNIPPET_LIMIT)
                : content;
    }

    private ImMessageKind kindOf(ImMessageLocator.MessageRow row) {
        try {
            return resolveKind(row.bodyJson(), row.type(), row.recalled());
        } catch (Exception ex) {
            return ImMessageKind.TEXT;
        }
    }

    private List<ImViews.AttachmentView> filterVisibleAttachments(Connection conn, long roomId, long minVisible,
                                                                  List<ImViews.AttachmentView> items)
            throws SQLException {
        if (items.isEmpty()) {
            return items;
        }
        String table = ImMessageTables.resolve(conn, roomId);
        List<ImViews.AttachmentView> out = new ArrayList<>();
        for (ImViews.AttachmentView att : items) {
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT m.room_seq, m.recalled_at FROM im_message_attachment a
                    JOIN %s m ON m.room_id=a.room_id AND m.server_msg_id=a.message_id
                    WHERE a.room_id=? AND a.attachment_id=? LIMIT 1
                    """.formatted(table))) {
                ps.setLong(1, roomId);
                ps.setString(2, att.attachmentId());
                try (ResultSet rs = ps.executeQuery()) {
                    if (!rs.next()) {
                        continue;
                    }
                    long seq = rs.getLong("room_seq");
                    Timestamp recalled = rs.getTimestamp("recalled_at");
                    if (seq > minVisible && recalled == null) {
                        out.add(att);
                    }
                }
            }
        }
        return out;
    }

    private List<ImViews.MessageView> mapMessages(PreparedStatement ps) throws SQLException {
        List<ImViews.MessageView> list = new ArrayList<>();
        try (ResultSet rs = ps.executeQuery()) {
            while (rs.next()) {
                list.add(toView(rs));
            }
        }
        return list;
    }

    private ImViews.MessageView toView(ResultSet rs) throws SQLException {
        long serverMsgId = rs.getLong("server_msg_id");
        long roomSeq = rs.getLong("room_seq");
        long roomId = rs.getLong("room_id");
        long fromUid = rs.getLong("from_uid");
        String tempId = rs.getString("temp_id");
        String bodyJson = rs.getString("body_json");
        String content = rs.getString("content");
        int type = rs.getInt("type");
        Timestamp createTime = rs.getTimestamp("create_time");
        Timestamp recalledAt = rs.getTimestamp("recalled_at");
        int version = rs.getObject("message_version") == null ? 1 : rs.getInt("message_version");
        long replyRaw = rs.getLong("reply_msg_id");
        Long replyTo = rs.wasNull() ? null : replyRaw;
        boolean recalled = recalledAt != null;
        ImRequests.MessageBody body;
        if (recalled) {
            body = new ImRequests.MessageBody(null, null, null, null);
        } else {
            body = parseBody(bodyJson, content);
        }
        ImMessageKind kind = resolveKind(bodyJson, type, recalled);
        return new ImViews.MessageView(
                Long.toString(roomId),
                Long.toString(serverMsgId),
                Long.toString(roomSeq),
                version,
                tempId,
                Long.toString(fromUid),
                kind.name(),
                recalled ? "RECALLED" : "NORMAL",
                body,
                replyTo == null ? null : Long.toString(replyTo),
                createTime == null ? null : codec.formatInstant(createTime.toInstant()),
                recalledAt == null ? null : codec.formatInstant(recalledAt.toInstant())
        );
    }

    private ImRequests.MessageBody parseBody(String bodyJson, String content) {
        try {
            if (bodyJson != null && !bodyJson.isBlank()) {
                var node = codec.mapper().readTree(bodyJson);
                if (node.has("body")) {
                    return codec.mapper().treeToValue(node.get("body"), ImRequests.MessageBody.class);
                }
                return codec.mapper().treeToValue(node, ImRequests.MessageBody.class);
            }
        } catch (Exception ignored) {
            // fall through
        }
        return new ImRequests.MessageBody(content, null, null, null);
    }

    private ImMessageKind resolveKind(String bodyJson, int type, boolean recalled) {
        if (recalled) {
            return ImMessageKind.RECALL_LEGACY;
        }
        try {
            if (bodyJson != null && !bodyJson.isBlank()) {
                var node = codec.mapper().readTree(bodyJson);
                if (node.hasNonNull("kind")) {
                    return ImMessageKind.valueOf(node.get("kind").asText());
                }
            }
        } catch (Exception ignored) {
            // fall through
        }
        try {
            return ImMessageKind.fromLegacyType(type);
        } catch (Exception e) {
            return ImMessageKind.TEXT;
        }
    }

    private long minVisibleSeq(Connection conn, long roomId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT COALESCE(min_visible_seq,0) FROM dev_sphere_user_room_relate
                WHERE room_id=? AND user_id=? LIMIT 1
                """)) {
            ps.setLong(1, roomId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return 0L;
                }
                return rs.getLong(1);
            }
        } catch (SQLException ex) {
            if (ex.getMessage() != null && ex.getMessage().toLowerCase().contains("unknown column")) {
                return 0L;
            }
            throw ex;
        }
    }

    private static long parseRoomId(String roomIdStr) {
        return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", roomIdStr));
    }

    private static String digest(String q) {
        return Integer.toHexString(q.hashCode());
    }
}
