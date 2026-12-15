package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImMessageVisibilityPolicy;
import com.shutu.im.persistence.ImMessageTables;
import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImIdempotencyRules;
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
// Timestamp used for last-message mapping
import java.util.ArrayList;
import java.util.List;
import java.util.Set;

/**
 * 会话列表/详情/偏好/清空/显式已读。查询路径不改已读。
 */
@Service
public class ImConversationService {

    public static final String SCOPE_CONVERSATIONS = "CONVERSATIONS";
    private static final int DEFAULT_LIMIT = 20;
    private static final int MAX_LIMIT = 100;

    private final DataSource dataSource;
    private final ImCursorCodec cursorCodec;
    private final ImProtocolCodec codec;

    public ImConversationService(DataSource dataSource, ImCursorCodec cursorCodec, ImProtocolCodec codec) {
        this.dataSource = dataSource;
        this.cursorCodec = cursorCodec;
        this.codec = codec;
    }

    public ImViews.CursorPage<ImViews.ConversationView> list(ImActor actor, String cursor, Integer limit,
                                                             String filter) {
        int pageSize = ImMessageQueryService.clampLimit(limit);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            Integer beforePinned = null;
            Long beforeActive = null;
            Long beforeRoomId = null;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                if (!SCOPE_CONVERSATIONS.equals(payload.scope())) {
                    throw new ImProtocolException(ImErrorCode.INVALID_CURSOR, "cursor context mismatch");
                }
                // boundarySeq = "pinned:activeEpoch:roomId"，同活跃时间用 roomId 打破平局
                String bound = payload.boundarySeq();
                if (bound != null && bound.contains(":")) {
                    String[] parts = bound.split(":", 3);
                    beforePinned = Integer.parseInt(parts[0]);
                    beforeActive = Long.parseLong(parts[1]);
                    if (parts.length >= 3) {
                        beforeRoomId = Long.parseLong(parts[2]);
                    }
                } else if (bound != null) {
                    beforeActive = Long.parseLong(bound);
                }
            }
            List<ImViews.ConversationView> items = loadConversations(conn, actor.userId(), filter,
                    beforePinned, beforeActive, beforeRoomId, pageSize + 1);
            boolean hasMore = items.size() > pageSize;
            if (hasMore) {
                items = new ArrayList<>(items.subList(0, pageSize));
            }
            String next = null;
            if (hasMore && !items.isEmpty()) {
                ImViews.ConversationView last = items.get(items.size() - 1);
                long roomId = ImIdRules.toLongOrNull(last.roomId());
                int pinned = last.pinned() ? 1 : 0;
                next = cursorCodec.encode(new ImCursorCodec.CursorPayload(
                        ImCursorCodec.CURSOR_VERSION, SCOPE_CONVERSATIONS, "0",
                        pinned + ":" + activeEpoch(conn, roomId) + ":" + roomId,
                        filter == null ? "ALL" : filter,
                        Instant.now().getEpochSecond()));
            }
            return new ImViews.CursorPage<>(items, next, hasMore, null);
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "list conversations failed");
        } catch (RuntimeException ex) {
            // ShardingSphere 元数据/解析异常不是 SQLException，转成协议错误，避免裸 500
            if (isShardingSphereError(ex)) {
                throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "list conversations failed");
            }
            throw ex;
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    private static boolean isShardingSphereError(Throwable error) {
        for (Throwable cause = error; cause != null; cause = cause.getCause()) {
            if (cause.getClass().getName().startsWith("org.apache.shardingsphere.")) {
                return true;
            }
        }
        return false;
    }

    public ImViews.ConversationView get(ImActor actor, String roomIdStr) {
        long roomId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", roomIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            ImViews.ConversationView view = loadOne(conn, actor.userId(), roomId);
            if (view == null) {
                throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "conversation not found");
            }
            return view;
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "get conversation failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ConversationView updatePreferences(ImActor actor, String roomIdStr,
                                                      ImRequests.UpdatePreferences req) {
        if (req == null || req.clientMutationId() == null || req.clientMutationId().isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
        long roomId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", roomIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            String hash = ImIdempotencyRules.payloadHash(codec.toJson(req));
            if (replayCommand(conn, actor.userId(), req.clientMutationId(), hash) != null) {
                return loadOne(conn, actor.userId(), roomId);
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE dev_sphere_user_room_relate
                    SET pinned=COALESCE(?, pinned),
                        muted=COALESCE(?, muted),
                        hidden=COALESCE(?, hidden),
                        prefs_version=prefs_version+1,
                        update_time=CURRENT_TIMESTAMP(3)
                    WHERE room_id=? AND user_id=?
                    """)) {
                setBool(ps, 1, req.pinned());
                setBool(ps, 2, req.muted());
                setBool(ps, 3, req.hidden());
                ps.setLong(4, roomId);
                ps.setLong(5, actor.userId());
                ps.executeUpdate();
            }
            saveCommand(conn, actor.userId(), req.clientMutationId(), "UPDATE_PREFS", hash,
                    roomResultJson(roomIdStr));
            ImEventWriter.writeUser(conn, codec, actor.userId(),
                    com.shutu.im.protocol.ImEventType.CONVERSATION_UPDATED,
                    roomIdStr, null,
                    java.util.Map.of(
                            "roomId", roomIdStr,
                            "pinned", req.pinned() == null ? "" : req.pinned().toString(),
                            "muted", req.muted() == null ? "" : req.muted().toString(),
                            "hidden", req.hidden() == null ? "" : req.hidden().toString(),
                            "clientMutationId", req.clientMutationId()
                    ));
            return loadOne(conn, actor.userId(), roomId);
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "update preferences failed");
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public void clearHistory(ImActor actor, String roomIdStr, String clientMutationId) {
        if (clientMutationId == null || clientMutationId.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "clientMutationId required");
        }
        long roomId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", roomIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            String hash = ImIdempotencyRules.payloadHash("CLEAR:" + roomIdStr);
            if (replayCommand(conn, actor.userId(), clientMutationId, hash) != null) {
                return;
            }
            long lastSeq;
            try (PreparedStatement ps = conn.prepareStatement(
                    "SELECT COALESCE(last_message_seq,0) FROM dev_sphere_room WHERE id=?")) {
                ps.setLong(1, roomId);
                try (ResultSet rs = ps.executeQuery()) {
                    rs.next();
                    lastSeq = rs.getLong(1);
                }
            }
            // 空房间边界必须是 0，禁止 Long.MAX_VALUE
            long boundary = lastSeq <= 0 ? 0L : lastSeq;
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE dev_sphere_user_room_relate
                    SET min_visible_seq=?, update_time=CURRENT_TIMESTAMP(3)
                    WHERE room_id=? AND user_id=?
                    """)) {
                ps.setLong(1, boundary);
                ps.setLong(2, roomId);
                ps.setLong(3, actor.userId());
                ps.executeUpdate();
            }
            saveCommand(conn, actor.userId(), clientMutationId, "CLEAR_HISTORY", hash,
                    "{\"minVisibleSeq\":\"" + boundary + "\"}");
            ImEventWriter.writeUser(conn, codec, actor.userId(),
                    com.shutu.im.protocol.ImEventType.CONVERSATION_UPDATED,
                    roomIdStr, null,
                    java.util.Map.of(
                            "roomId", roomIdStr,
                            "minVisibleSeq", Long.toString(boundary),
                            "action", "CLEAR_HISTORY",
                            "clientMutationId", clientMutationId
                    ));
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "clear failed");
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public void reportRead(ImActor actor, String roomIdStr, String messageSeqStr) {
        long roomId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("roomId", roomIdStr));
        long messageSeq = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("messageSeq", messageSeqStr));
        if (messageSeq < 0) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "messageSeq invalid");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            // 单调推进：GREATEST(read_seq, ?)
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE dev_sphere_user_room_relate
                    SET read_seq=GREATEST(COALESCE(read_seq,0), ?),
                        update_time=CURRENT_TIMESTAMP(3)
                    WHERE room_id=? AND user_id=?
                    """)) {
                ps.setLong(1, messageSeq);
                ps.setLong(2, roomId);
                ps.setLong(3, actor.userId());
                ps.executeUpdate();
            }
            ImEventWriter.writeUser(conn, codec, actor.userId(),
                    com.shutu.im.protocol.ImEventType.MESSAGE_READ,
                    roomIdStr, null,
                    java.util.Map.of("roomId", roomIdStr, "messageSeq", messageSeqStr));
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "report read failed");
        }
    }

    private List<ImViews.ConversationView> loadConversations(Connection conn, long userId, String filter,
                                                             Integer beforePinned, Long beforeActiveEpoch,
                                                             Long beforeRoomId, int limit) throws SQLException {
        StringBuilder sql = new StringBuilder("""
                SELECT r.id, r.type, COALESCE(r.last_message_seq,0) last_message_seq,
                       COALESCE(r.last_event_seq,0) last_event_seq,
                       COALESCE(u.membership_status,'ACTIVE') membership_status,
                       COALESCE(u.membership_version,1) membership_version,
                       COALESCE(u.read_seq,0) read_seq,
                       COALESCE(u.min_visible_seq,0) min_visible_seq,
                       COALESCE(u.pinned,0) pinned, COALESCE(u.muted,0) muted, COALESCE(u.hidden,0) hidden,
                       UNIX_TIMESTAMP(COALESCE(r.active_time,r.update_time,r.create_time)) active_epoch
                FROM dev_sphere_user_room_relate u
                JOIN dev_sphere_room r ON r.id=u.room_id
                WHERE u.user_id=?
                  AND COALESCE(u.membership_status,'ACTIVE') NOT IN ('REMOVED','LEFT')
                """);
        if (filter != null && "UNREAD".equalsIgnoreCase(filter)) {
            sql.append(" AND COALESCE(r.last_message_seq,0) > COALESCE(u.read_seq,0) ");
        }
        if (beforePinned != null && beforeActiveEpoch != null) {
            long roomTie = beforeRoomId == null ? Long.MAX_VALUE : beforeRoomId;
            sql.append("""
                     AND (
                       COALESCE(u.pinned,0) < ?
                       OR (COALESCE(u.pinned,0) = ? AND
                           UNIX_TIMESTAMP(COALESCE(r.active_time,r.update_time,r.create_time)) < ?)
                       OR (COALESCE(u.pinned,0) = ? AND
                           UNIX_TIMESTAMP(COALESCE(r.active_time,r.update_time,r.create_time)) = ?
                           AND r.id < ?)
                     )
                    """);
            sql.append(" ORDER BY COALESCE(u.pinned,0) DESC, active_epoch DESC, r.id DESC LIMIT ? ");
            try (PreparedStatement ps = conn.prepareStatement(sql.toString())) {
                int i = 1;
                ps.setLong(i++, userId);
                ps.setInt(i++, beforePinned);
                ps.setInt(i++, beforePinned);
                ps.setLong(i++, beforeActiveEpoch);
                ps.setInt(i++, beforePinned);
                ps.setLong(i++, beforeActiveEpoch);
                ps.setLong(i++, roomTie);
                ps.setInt(i, limit);
                return mapConversationRows(conn, userId, ps);
            }
        }
        if (beforeActiveEpoch != null) {
            long roomTie = beforeRoomId == null ? Long.MAX_VALUE : beforeRoomId;
            sql.append("""
                     AND (
                       UNIX_TIMESTAMP(COALESCE(r.active_time,r.update_time,r.create_time)) < ?
                       OR (UNIX_TIMESTAMP(COALESCE(r.active_time,r.update_time,r.create_time)) = ?
                           AND r.id < ?)
                     )
                    """);
            sql.append(" ORDER BY COALESCE(u.pinned,0) DESC, active_epoch DESC, r.id DESC LIMIT ? ");
            try (PreparedStatement ps = conn.prepareStatement(sql.toString())) {
                int i = 1;
                ps.setLong(i++, userId);
                ps.setLong(i++, beforeActiveEpoch);
                ps.setLong(i++, beforeActiveEpoch);
                ps.setLong(i++, roomTie);
                ps.setInt(i, limit);
                return mapConversationRows(conn, userId, ps);
            }
        }
        sql.append(" ORDER BY COALESCE(u.pinned,0) DESC, active_epoch DESC, r.id DESC LIMIT ? ");
        try (PreparedStatement ps = conn.prepareStatement(sql.toString())) {
            ps.setLong(1, userId);
            ps.setInt(2, limit);
            return mapConversationRows(conn, userId, ps);
        }
    }

    private List<ImViews.ConversationView> mapConversationRows(Connection conn, long userId, PreparedStatement ps)
            throws SQLException {
        List<ImViews.ConversationView> out = new ArrayList<>();
        try (ResultSet rs = ps.executeQuery()) {
            while (rs.next()) {
                out.add(mapConversation(conn, userId, rs));
            }
        }
        return out;
    }

    private ImViews.ConversationView loadOne(Connection conn, long userId, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT r.id, r.type, COALESCE(r.last_message_seq,0) last_message_seq,
                       COALESCE(r.last_event_seq,0) last_event_seq,
                       COALESCE(u.membership_status,'ACTIVE') membership_status,
                       COALESCE(u.membership_version,1) membership_version,
                       COALESCE(u.read_seq,0) read_seq,
                       COALESCE(u.min_visible_seq,0) min_visible_seq,
                       COALESCE(u.pinned,0) pinned, COALESCE(u.muted,0) muted, COALESCE(u.hidden,0) hidden,
                       UNIX_TIMESTAMP(COALESCE(r.active_time,r.update_time,r.create_time)) active_epoch
                FROM dev_sphere_user_room_relate u
                JOIN dev_sphere_room r ON r.id=u.room_id
                WHERE u.user_id=? AND u.room_id=?
                LIMIT 1
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                return mapConversation(conn, userId, rs);
            }
        }
    }

    private ImViews.ConversationView mapConversation(Connection conn, long userId, ResultSet rs) throws SQLException {
        long roomId = rs.getLong("id");
        int type = rs.getInt("type");
        long lastSeq = rs.getLong("last_message_seq");
        long eventSeq = rs.getLong("last_event_seq");
        long readSeq = rs.getLong("read_seq");
        long minVisible = rs.getLong("min_visible_seq");
        int unread = (int) Math.max(0, lastSeq - Math.max(readSeq, minVisible));
        ImViews.MessageView lastMessage = null;
        if (lastSeq > minVisible) {
            // 个人删除不应让会话摘要停留在已删消息上：向下回退到上一条可见消息
            lastMessage = loadLastVisible(conn, roomId, minVisible, userId);
        }
        return new ImViews.ConversationView(
                Long.toString(roomId),
                type == 1 ? "GROUP" : (type == 3 ? "RECEPTION" : "PRIVATE"),
                rs.getString("membership_status"),
                rs.getLong("membership_version"),
                Long.toString(lastSeq),
                Long.toString(eventSeq),
                Long.toString(readSeq),
                Long.toString(minVisible),
                rs.getInt("pinned") == 1,
                rs.getInt("muted") == 1,
                rs.getInt("hidden") == 1,
                lastMessage,
                unread
        );
    }

    private ImViews.MessageView loadLastVisible(Connection conn, long roomId, long minVisible, long userId)
            throws SQLException {
        Set<Long> deleted = ImMessageVisibilityPolicy.deletedIds(conn, roomId, userId);
        String table = ImMessageTables.resolve(conn, roomId);
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT server_msg_id, room_seq, temp_id, from_uid, room_id, body_json, content,
                       type, status, create_time, recalled_at, message_version
                FROM %s WHERE room_id=? AND room_seq>? ORDER BY room_seq DESC LIMIT 50
                """.formatted(table))) {
            ps.setLong(1, roomId);
            ps.setLong(2, minVisible);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                if (deleted.contains(rs.getLong("server_msg_id"))) {
                    continue;
                }
                boolean recalled = rs.getTimestamp("recalled_at") != null
                        || rs.getInt("status") == 1;
                String bodyJson = rs.getString("body_json");
                ImRequests.MessageBody body = recalled
                        ? new ImRequests.MessageBody(null, null, null, null)
                        : parseBody(bodyJson, rs.getString("content"));
                String kind = recalled ? "RECALL_LEGACY" : resolveKindName(bodyJson, rs.getInt("type"));
                Timestamp created = rs.getTimestamp("create_time");
                Timestamp recalledAt = rs.getTimestamp("recalled_at");
                return new ImViews.MessageView(
                        Long.toString(roomId),
                        Long.toString(rs.getLong("server_msg_id")),
                        Long.toString(rs.getLong("room_seq")),
                        rs.getObject("message_version") == null ? 1 : rs.getInt("message_version"),
                        rs.getString("temp_id"),
                        Long.toString(rs.getLong("from_uid")),
                        kind,
                        recalled ? "RECALLED" : "NORMAL",
                        body,
                        null,
                        created == null ? null : codec.formatInstant(created.toInstant()),
                        recalledAt == null ? null : codec.formatInstant(recalledAt.toInstant())
                );
                }
                return null;
            }
        }
    }

    private long activeEpoch(Connection conn, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT UNIX_TIMESTAMP(COALESCE(active_time,update_time,create_time)) FROM dev_sphere_room WHERE id=?
                """)) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1);
            }
        }
    }

    private String replayCommand(Connection conn, long actorUserId, String mutationId, String hash)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT payload_hash, result_json FROM im_command
                WHERE actor_user_id=? AND client_mutation_id=? LIMIT 1
                """)) {
            ps.setLong(1, actorUserId);
            ps.setString(2, mutationId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                ImIdempotencyRules.assertSamePayloadOrConflict(rs.getString("payload_hash"), hash);
                return rs.getString("result_json");
            }
        }
    }

    private void saveCommand(Connection conn, long actorUserId, String mutationId, String action,
                             String hash, String resultJson) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_command(actor_user_id, client_mutation_id, action, payload_hash, result_json)
                VALUES (?,?,?,?,?)
                """)) {
            ps.setLong(1, actorUserId);
            ps.setString(2, mutationId);
            ps.setString(3, action);
            ps.setString(4, hash);
            ps.setString(5, resultJson);
            ps.executeUpdate();
        }
    }

    private static void setBool(PreparedStatement ps, int idx, Boolean value) throws SQLException {
        if (value == null) {
            ps.setObject(idx, null);
        } else {
            ps.setInt(idx, value ? 1 : 0);
        }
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

    private String resolveKindName(String bodyJson, int type) {
        try {
            if (bodyJson != null && !bodyJson.isBlank()) {
                var node = codec.mapper().readTree(bodyJson);
                if (node.hasNonNull("kind")) {
                    return node.get("kind").asText();
                }
            }
        } catch (Exception ignored) {
            // fall through
        }
        try {
            return com.shutu.im.protocol.ImMessageKind.fromLegacyType(type).name();
        } catch (Exception e) {
            return "TEXT";
        }
    }

    private static String roomResultJson(String roomId) {
        return "{\"roomId\":\"" + roomId + "\"}";
    }
}
