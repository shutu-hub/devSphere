package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImIdGenerator;
import com.shutu.im.domain.ImMessageLocator;
import com.shutu.im.domain.ImMessageVisibilityPolicy;
import com.shutu.im.protocol.ImActionRequests;
import com.shutu.im.protocol.ImActionViews;
import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImViews;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.time.Duration;
import java.time.Instant;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * 消息提醒：创建/取消/列表 + 到期扫描。
 * <p>
 * 到期用条件更新抢占（PENDING → FIRED），多节点并发扫描不会重复推送。
 */
@Service
public class ImReminderService {

    private static final Logger log = LoggerFactory.getLogger(ImReminderService.class);
    private static final String SCOPE_REMINDER = "MESSAGE_REMINDER";
    private static final int DEFAULT_LIMIT = 30;
    private static final int MAX_LIMIT = 100;

    private final DataSource dataSource;
    private final ImCursorCodec cursorCodec;
    private final ImProtocolCodec codec = new ImProtocolCodec();
    private final boolean enabled;
    private final int maxPerUser;
    private final int maxDaysAhead;

    public ImReminderService(DataSource dataSource, ImCursorCodec cursorCodec,
                             @Value("${im.message.action.reminder.enabled:false}") boolean enabled,
                             @Value("${im.message.reminder.max-per-user:200}") int maxPerUser,
                             @Value("${im.message.reminder.max-days-ahead:365}") int maxDaysAhead) {
        this.dataSource = dataSource;
        this.cursorCodec = cursorCodec;
        this.enabled = enabled;
        this.maxPerUser = maxPerUser > 0 ? maxPerUser : 200;
        this.maxDaysAhead = maxDaysAhead > 0 ? maxDaysAhead : 365;
    }

    @Transactional(rollbackFor = Exception.class)
    public ImActionViews.ReminderView create(ImActor actor, ImActionRequests.CreateReminder request) {
        requireEnabled();
        if (request == null) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "request required");
        }
        long roomId = parseId(request.roomId(), "roomId");
        long messageId = parseId(request.messageId(), "messageId");
        // DATETIME(3) 只有毫秒精度：先对齐，否则幂等回查会因纳秒差异而漏判
        Instant remindAt = Instant.ofEpochMilli(parseTime(request.remindAt()).toEpochMilli());
        Instant now = Instant.now();
        if (!remindAt.isAfter(now) || remindAt.isAfter(now.plus(Duration.ofDays(maxDaysAhead)))) {
            throw new ImProtocolException(ImErrorCode.REMINDER_TIME_INVALID,
                    "remindAt must be in the future and within " + maxDaysAhead + " days");
        }

        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            ImMessageLocator.MessageRow row = ImMessageLocator.find(conn, roomId, messageId);
            ImMessageVisibilityPolicy.requireVisible(conn, roomId, actor.userId(), row);

            ImActionViews.ReminderView existing = findByTime(conn, actor.userId(), messageId, remindAt);
            if (existing != null) {
                return existing;
            }
            if (countPending(conn, actor.userId()) >= maxPerUser) {
                throw new ImProtocolException(ImErrorCode.REMINDER_LIMIT_EXCEEDED,
                        "pending reminder limit reached (" + maxPerUser + ")");
            }
            long reminderId = ImIdGenerator.nextEventId();
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO im_message_reminder
                    (reminder_id, user_id, room_id, message_id, remind_at, status, created_at, updated_at)
                    VALUES (?,?,?,?,?,'PENDING',CURRENT_TIMESTAMP(3),CURRENT_TIMESTAMP(3))
                    """)) {
                ps.setLong(1, reminderId);
                ps.setLong(2, actor.userId());
                ps.setLong(3, roomId);
                ps.setLong(4, messageId);
                ps.setTimestamp(5, Timestamp.from(remindAt));
                ps.executeUpdate();
            } catch (java.sql.SQLIntegrityConstraintViolationException dup) {
                // 并发重复提交：命中唯一键后回查已存在记录
                ImActionViews.ReminderView again = findByTime(conn, actor.userId(), messageId, remindAt);
                if (again != null) {
                    return again;
                }
                throw unavailable("create reminder failed", dup);
            }
            writeEvent(conn, actor.userId(), reminderId, messageId, roomId, ImEventType.MESSAGE_REMINDER_CREATED);
            return new ImActionViews.ReminderView(Long.toString(reminderId), Long.toString(roomId),
                    Long.toString(messageId), remindAt.toString(), "PENDING",
                    codec.formatInstant(now), null);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("create reminder failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public Map<String, Object> cancel(ImActor actor, String reminderIdStr) {
        requireEnabled();
        long reminderId = parseId(reminderIdStr, "reminderId");
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ReminderRow row = findById(conn, actor.userId(), reminderId);
            if (row == null) {
                throw new ImProtocolException(ImErrorCode.REMINDER_NOT_FOUND, "reminder not found");
            }
            if (!"PENDING".equals(row.status())) {
                Map<String, Object> out = new LinkedHashMap<>();
                out.put("reminderId", Long.toString(reminderId));
                out.put("cancelled", true);
                return out;
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE im_message_reminder SET status='CANCELLED'
                    WHERE reminder_id=? AND user_id=? AND status='PENDING'
                    """)) {
                ps.setLong(1, reminderId);
                ps.setLong(2, actor.userId());
                ps.executeUpdate();
            }
            writeEvent(conn, actor.userId(), reminderId, row.messageId(), row.roomId(),
                    ImEventType.MESSAGE_REMINDER_CANCELLED);
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("reminderId", Long.toString(reminderId));
            out.put("cancelled", true);
            return out;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("cancel reminder failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(readOnly = true)
    public ImViews.CursorPage<ImActionViews.ReminderView> list(ImActor actor, String status,
                                                              String cursor, Integer limit) {
        requireEnabled();
        int pageSize = normalizeLimit(limit);
        String statusFilter = status == null || status.isBlank() ? null : status.trim().toUpperCase();
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            Long beforeId = null;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                if (!SCOPE_REMINDER.equals(payload.scope())
                        || !Long.toString(actor.userId()).equals(payload.roomId())) {
                    throw new ImProtocolException(ImErrorCode.INVALID_CURSOR, "cursor reminder context mismatch");
                }
                beforeId = ImIdRules.toLongOrNull(payload.boundarySeq());
            }
            List<ImActionViews.ReminderView> items = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT reminder_id, room_id, message_id, remind_at, status, created_at, fired_at
                    FROM im_message_reminder
                    WHERE user_id=? AND (? IS NULL OR status=?)
                      AND (? IS NULL OR reminder_id < ?)
                    ORDER BY reminder_id DESC LIMIT ?
                    """)) {
                ps.setLong(1, actor.userId());
                ps.setString(2, statusFilter);
                ps.setString(3, statusFilter);
                if (beforeId == null) {
                    ps.setNull(4, java.sql.Types.BIGINT);
                    ps.setNull(5, java.sql.Types.BIGINT);
                } else {
                    ps.setLong(4, beforeId);
                    ps.setLong(5, beforeId);
                }
                ps.setInt(6, pageSize + 1);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        items.add(mapView(rs));
                    }
                }
            }
            boolean hasMore = items.size() > pageSize;
            if (hasMore) {
                items = new ArrayList<>(items.subList(0, pageSize));
            }
            String next = null;
            if (hasMore && !items.isEmpty()) {
                next = cursorCodec.encode(new ImCursorCodec.CursorPayload(
                        ImCursorCodec.CURSOR_VERSION, SCOPE_REMINDER, Long.toString(actor.userId()),
                        items.get(items.size() - 1).reminderId(), "", Instant.now().getEpochSecond()));
            }
            return new ImViews.CursorPage<>(items, next, hasMore, null);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("list reminders failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    /**
     * 到期扫结：条件更新抢占后写用户事件。返回本次真正触发的条数。
     */
    @Transactional(rollbackFor = Exception.class)
    public int fireDue(int batchSize) {
        if (!enabled) {
            return 0;
        }
        int size = batchSize <= 0 ? 200 : Math.min(batchSize, 500);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            List<ReminderRow> due = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT reminder_id, user_id, room_id, message_id
                    FROM im_message_reminder
                    WHERE status='PENDING' AND remind_at <= NOW(3)
                    ORDER BY remind_at ASC LIMIT ?
                    """)) {
                ps.setInt(1, size);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        due.add(new ReminderRow(rs.getLong(1), rs.getLong(2), rs.getLong(3), rs.getLong(4),
                                null, null, null, null));
                    }
                }
            }
            int fired = 0;
            for (ReminderRow row : due) {
                try (PreparedStatement ps = conn.prepareStatement("""
                        UPDATE im_message_reminder SET status='FIRED', fired_at=NOW(3)
                        WHERE reminder_id=? AND status='PENDING'
                        """)) {
                    ps.setLong(1, row.reminderId());
                    if (ps.executeUpdate() == 0) {
                        continue;
                    }
                }
                writeEvent(conn, row.userId(), row.reminderId(), row.messageId(), row.roomId(),
                        ImEventType.MESSAGE_REMINDER_DUE);
                fired++;
            }
            return fired;
        } catch (SQLException ex) {
            log.warn("reminder scan failed", ex);
            return 0;
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    private void writeEvent(Connection conn, long userId, long reminderId, long messageId, long roomId,
                            ImEventType type) {
        Map<String, Object> payload = new LinkedHashMap<>();
        payload.put("reminderId", Long.toString(reminderId));
        payload.put("messageId", Long.toString(messageId));
        payload.put("roomId", Long.toString(roomId));
        try {
            ImEventWriter.writeUser(conn, codec, userId, type, Long.toString(reminderId), 1, payload);
        } catch (SQLException ex) {
            log.warn("reminder event write failed userId={} reminderId={}", userId, reminderId, ex);
        }
    }

    private ReminderRow findById(Connection conn, long userId, long reminderId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT reminder_id, user_id, room_id, message_id, status FROM im_message_reminder"
                        + " WHERE reminder_id=? AND user_id=?")) {
            ps.setLong(1, reminderId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                return new ReminderRow(rs.getLong("reminder_id"), rs.getLong("user_id"),
                        rs.getLong("room_id"), rs.getLong("message_id"), rs.getString("status"), null, null, null);
            }
        }
    }

    private ImActionViews.ReminderView findByTime(Connection conn, long userId, long messageId, Instant remindAt)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT reminder_id, room_id, message_id, remind_at, status, created_at, fired_at
                FROM im_message_reminder
                WHERE user_id=? AND message_id=? AND remind_at=?
                LIMIT 1
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, messageId);
            ps.setTimestamp(3, Timestamp.from(remindAt));
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? mapView(rs) : null;
            }
        }
    }

    private long countPending(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM im_message_reminder WHERE user_id=? AND status='PENDING'")) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1);
            }
        }
    }

    private ImActionViews.ReminderView mapView(ResultSet rs) throws SQLException {
        Timestamp remindAt = rs.getTimestamp("remind_at");
        Timestamp createdAt = rs.getTimestamp("created_at");
        Timestamp firedAt = rs.getTimestamp("fired_at");
        return new ImActionViews.ReminderView(
                Long.toString(rs.getLong("reminder_id")),
                Long.toString(rs.getLong("room_id")),
                Long.toString(rs.getLong("message_id")),
                remindAt == null ? null : codec.formatInstant(remindAt.toInstant()),
                rs.getString("status"),
                createdAt == null ? null : codec.formatInstant(createdAt.toInstant()),
                firedAt == null ? null : codec.formatInstant(firedAt.toInstant()));
    }

    private void requireEnabled() {
        if (!enabled) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "message reminder disabled");
        }
    }

    private static Instant parseTime(String value) {
        if (value == null || value.isBlank()) {
            throw new ImProtocolException(ImErrorCode.REMINDER_TIME_INVALID, "remindAt required");
        }
        try {
            return Instant.parse(value.trim());
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.REMINDER_TIME_INVALID, "remindAt must be ISO-8601");
        }
    }

    private static long parseId(String value, String field) {
        try {
            return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId(field, value));
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
    }

    private static int normalizeLimit(Integer limit) {
        if (limit == null || limit <= 0) {
            return DEFAULT_LIMIT;
        }
        return Math.min(limit, MAX_LIMIT);
    }

    private static ImProtocolException unavailable(String message, SQLException ex) {
        return new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, message + ": " + ex.getMessage());
    }

    private record ReminderRow(long reminderId, long userId, long roomId, long messageId, String status,
                               String remindAt, String createdAt, String firedAt) {
    }
}
