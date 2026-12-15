package com.shutu.im.application;

import com.shutu.im.domain.ImIdGenerator;
import com.shutu.im.persistence.ImEventRecord;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImProtocolCodec;

import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.SQLIntegrityConstraintViolationException;
import java.sql.Timestamp;
import java.sql.Types;
import java.time.Instant;
import java.util.Map;

/**
 * 在调用方事务内写入 ROOM/USER 事件并分配单调 event_seq。不推送。
 */
public final class ImEventWriter {

    public static final String SCOPE_ROOM = "ROOM";
    public static final String SCOPE_USER = "USER";
    public static final String STATUS_PENDING = "PENDING";

    private ImEventWriter() {
    }

    public static ImEventRecord writeRoom(Connection conn, ImProtocolCodec codec, long roomId,
                                          ImEventType type, String referenceId, Integer referenceVersion,
                                          Map<String, Object> payload) throws SQLException {
        long nextSeq = lockAndBumpRoomEventSeq(conn, roomId);
        return insert(conn, codec, SCOPE_ROOM, roomId, nextSeq, type, referenceId, referenceVersion, payload);
    }

    public static ImEventRecord writeUser(Connection conn, ImProtocolCodec codec, long userId,
                                          ImEventType type, String referenceId, Integer referenceVersion,
                                          Map<String, Object> payload) throws SQLException {
        long nextSeq = lockAndBumpUserEventSeq(conn, userId);
        return insert(conn, codec, SCOPE_USER, userId, nextSeq, type, referenceId, referenceVersion, payload);
    }

    /**
     * 在用户状态行锁内按 (event_type, reference_id) 幂等写入；已存在则返回 null，不推进 event_seq。
     * 配合 uk_session_revoked_dedupe，跨节点并发也不会重复落库。
     */
    public static ImEventRecord writeUserOnceByReference(Connection conn, ImProtocolCodec codec, long userId,
                                                         ImEventType type, String referenceId,
                                                         Integer referenceVersion,
                                                         Map<String, Object> payload) throws SQLException {
        if (referenceId == null || referenceId.isBlank()) {
            throw new SQLException("referenceId required for idempotent user event");
        }
        ensureUserStateRow(conn, userId);
        long current = lockUserEventSeq(conn, userId);
        if (existsUserEventByReference(conn, userId, type, referenceId)) {
            return null;
        }
        long next = current + 1;
        bumpUserEventSeq(conn, userId, next);
        try {
            return insert(conn, codec, SCOPE_USER, userId, next, type, referenceId, referenceVersion, payload);
        } catch (SQLIntegrityConstraintViolationException dup) {
            bumpUserEventSeq(conn, userId, current);
            return null;
        }
    }

    private static ImEventRecord insert(Connection conn, ImProtocolCodec codec, String scopeType, long scopeId,
                                        long eventSeq, ImEventType type, String referenceId,
                                        Integer referenceVersion, Map<String, Object> payload) throws SQLException {
        long eventId = ImIdGenerator.nextEventId();
        Timestamp now = Timestamp.from(Instant.now());
        String payloadJson = payload == null ? null : codec.toJson(payload);
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_event
                (event_id, scope_type, scope_id, event_seq, event_type, reference_id, reference_version,
                 payload_json, publish_status, publish_attempts, created_at)
                VALUES (?,?,?,?,?,?,?,?,?,0,?)
                """)) {
            ps.setLong(1, eventId);
            ps.setString(2, scopeType);
            ps.setLong(3, scopeId);
            ps.setLong(4, eventSeq);
            ps.setString(5, type.name());
            ps.setString(6, referenceId);
            if (referenceVersion == null) {
                ps.setNull(7, Types.INTEGER);
            } else {
                ps.setInt(7, referenceVersion);
            }
            ps.setString(8, payloadJson);
            ps.setString(9, STATUS_PENDING);
            ps.setTimestamp(10, now);
            ps.executeUpdate();
        }
        return new ImEventRecord(eventId, scopeType, scopeId, eventSeq, type.name(), referenceId,
                referenceVersion, null, payloadJson, STATUS_PENDING, 0, null, null, null, now);
    }

    private static long lockAndBumpRoomEventSeq(Connection conn, long roomId) throws SQLException {
        long current;
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COALESCE(last_event_seq,0) FROM dev_sphere_room WHERE id=? FOR UPDATE")) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new SQLException("room not found: " + roomId);
                }
                current = rs.getLong(1);
            }
        }
        long next = current + 1;
        try (PreparedStatement ps = conn.prepareStatement(
                "UPDATE dev_sphere_room SET last_event_seq=?, update_time=CURRENT_TIMESTAMP(3) WHERE id=?")) {
            ps.setLong(1, next);
            ps.setLong(2, roomId);
            ps.executeUpdate();
        }
        return next;
    }

    private static long lockAndBumpUserEventSeq(Connection conn, long userId) throws SQLException {
        ensureUserStateRow(conn, userId);
        long current = lockUserEventSeq(conn, userId);
        long next = current + 1;
        bumpUserEventSeq(conn, userId, next);
        return next;
    }

    private static void ensureUserStateRow(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_user_state(user_id, last_event_seq)
                VALUES (?,0)
                ON DUPLICATE KEY UPDATE user_id=user_id
                """)) {
            ps.setLong(1, userId);
            ps.executeUpdate();
        }
    }

    private static long lockUserEventSeq(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT last_event_seq FROM im_user_state WHERE user_id=? FOR UPDATE")) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new SQLException("user state missing: " + userId);
                }
                return rs.getLong(1);
            }
        }
    }

    private static void bumpUserEventSeq(Connection conn, long userId, long next) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "UPDATE im_user_state SET last_event_seq=? WHERE user_id=?")) {
            ps.setLong(1, next);
            ps.setLong(2, userId);
            ps.executeUpdate();
        }
    }

    private static boolean existsUserEventByReference(Connection conn, long userId, ImEventType type,
                                                      String referenceId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT 1 FROM im_event
                WHERE scope_type=? AND scope_id=? AND event_type=? AND reference_id=?
                LIMIT 1
                """)) {
            ps.setString(1, SCOPE_USER);
            ps.setLong(2, userId);
            ps.setString(3, type.name());
            ps.setString(4, referenceId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next();
            }
        }
    }
}
