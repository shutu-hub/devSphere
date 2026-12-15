package com.shutu.im.messaging;

import com.shutu.im.persistence.ImEventRecord;

import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.sql.Types;
import java.time.Instant;
import java.time.temporal.ChronoUnit;
import java.util.ArrayList;
import java.util.List;

/**
 * 发件箱租约领取与状态更新。多节点不依赖进程内锁。
 */
public final class ImOutboxStore {

    public static final String PENDING = "PENDING";
    public static final String FAILED = "FAILED";
    public static final String PUBLISHING = "PUBLISHING";
    public static final String PUBLISHED = "PUBLISHED";
    public static final String DEAD = "DEAD";
    public static final int MAX_ATTEMPTS = 12;
    public static final int LEASE_SECONDS = 30;

    private ImOutboxStore() {
    }

    public static List<ImEventRecord> claim(Connection conn, String owner, int batchSize) throws SQLException {
        Timestamp leaseUntil = Timestamp.from(Instant.now().plusSeconds(LEASE_SECONDS));
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_event
                SET lease_owner=?, lease_until=?, publish_status=?
                WHERE publish_status IN (?,?,?)
                  AND (lease_until IS NULL OR lease_until < CURRENT_TIMESTAMP(3))
                  AND (next_attempt_at IS NULL OR next_attempt_at <= CURRENT_TIMESTAMP(3))
                ORDER BY created_at
                LIMIT ?
                """)) {
            ps.setString(1, owner);
            ps.setTimestamp(2, leaseUntil);
            ps.setString(3, PUBLISHING);
            ps.setString(4, PENDING);
            ps.setString(5, FAILED);
            ps.setString(6, PUBLISHING);
            ps.setInt(7, batchSize);
            ps.executeUpdate();
        }
        List<ImEventRecord> out = new ArrayList<>();
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT event_id, scope_type, scope_id, event_seq, event_type, reference_id, reference_version,
                       audience_json, payload_json, publish_status, publish_attempts, next_attempt_at,
                       lease_owner, lease_until, created_at
                FROM im_event
                WHERE lease_owner=? AND publish_status=?
                ORDER BY created_at
                """)) {
            ps.setString(1, owner);
            ps.setString(2, PUBLISHING);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    out.add(map(rs));
                }
            }
        }
        return out;
    }

    public static boolean markPublished(Connection conn, long eventId, String owner) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_event
                SET publish_status=?, lease_owner=NULL, lease_until=NULL, next_attempt_at=NULL
                WHERE event_id=? AND lease_owner=? AND publish_status=?
                """)) {
            ps.setString(1, PUBLISHED);
            ps.setLong(2, eventId);
            ps.setString(3, owner);
            ps.setString(4, PUBLISHING);
            return ps.executeUpdate() == 1;
        }
    }

    public static void markFailed(Connection conn, long eventId, String owner, int previousAttempts)
            throws SQLException {
        int attempts = previousAttempts + 1;
        boolean dead = attempts >= MAX_ATTEMPTS;
        Timestamp next = dead ? null : Timestamp.from(Instant.now().plus(backoffSeconds(attempts), ChronoUnit.SECONDS));
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_event
                SET publish_status=?, publish_attempts=?, next_attempt_at=?,
                    lease_owner=NULL, lease_until=NULL
                WHERE event_id=? AND lease_owner=?
                """)) {
            ps.setString(1, dead ? DEAD : FAILED);
            ps.setInt(2, attempts);
            if (next == null) {
                ps.setNull(3, Types.TIMESTAMP);
            } else {
                ps.setTimestamp(3, next);
            }
            ps.setLong(4, eventId);
            ps.setString(5, owner);
            ps.executeUpdate();
        }
    }

    public static int purgePublished(Connection conn, Instant olderThan) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                DELETE FROM im_event
                WHERE publish_status=? AND created_at < ?
                  AND (lease_until IS NULL OR lease_until < CURRENT_TIMESTAMP(3))
                """)) {
            ps.setString(1, PUBLISHED);
            ps.setTimestamp(2, Timestamp.from(olderThan));
            return ps.executeUpdate();
        }
    }

    public static long backoffSeconds(int attempts) {
        long exp = 1L << Math.min(attempts, 8);
        return Math.min(300L, exp);
    }

    private static ImEventRecord map(ResultSet rs) throws SQLException {
        Integer refVer = rs.getObject("reference_version") == null ? null : rs.getInt("reference_version");
        return new ImEventRecord(
                rs.getLong("event_id"),
                rs.getString("scope_type"),
                rs.getLong("scope_id"),
                rs.getLong("event_seq"),
                rs.getString("event_type"),
                rs.getString("reference_id"),
                refVer,
                rs.getString("audience_json"),
                rs.getString("payload_json"),
                rs.getString("publish_status"),
                rs.getInt("publish_attempts"),
                rs.getTimestamp("next_attempt_at"),
                rs.getString("lease_owner"),
                rs.getTimestamp("lease_until"),
                rs.getTimestamp("created_at")
        );
    }
}
