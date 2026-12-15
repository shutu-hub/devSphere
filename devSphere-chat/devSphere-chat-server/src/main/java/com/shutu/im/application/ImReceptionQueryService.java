package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ReceptionAgentRole;
import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImViews;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;

/**
 * 公开接待只读查询：列表、详情、队列、指标、审计。不隐式改状态。
 */
@Service
public class ImReceptionQueryService {

    private static final int DEFAULT_LIMIT = 50;
    private static final int MAX_LIMIT = 100;
    private static final String SCOPE_POINT = "RECEPTION_POINT";
    private static final String SCOPE_SESSION = "RECEPTION_SESSION";
    private static final String SCOPE_AUDIT = "RECEPTION_AUDIT";

    private final DataSource dataSource;
    private final ImCursorCodec cursorCodec;
    private final ImReceptionCommandService commandService;

    public ImReceptionQueryService(DataSource dataSource, ImCursorCodec cursorCodec,
                                   ImReceptionCommandService commandService) {
        this.dataSource = dataSource;
        this.cursorCodec = cursorCodec;
        this.commandService = commandService;
    }

    public ImViews.CursorPage<ImViews.ReceptionPointView> listPoints(ImActor actor, String statusFilter,
                                                                     String cursor, Integer limit) {
        int pageSize = normalizeLimit(limit);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            Instant upperBound = Instant.now();
            String filter = statusFilter == null || statusFilter.isBlank() ? null : statusFilter.toUpperCase();
            String filterDigest = filter == null ? "" : filter;
            String boundary = null;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                assertCursorContext(payload, SCOPE_POINT, null, filterDigest);
                boundary = payload.boundarySeq();
            }
            List<ImViews.ReceptionPointView> items = new ArrayList<>();
            String sql = """
                    SELECT id FROM im_reception_point
                    WHERE (? IS NULL OR status=?)
                      AND (? IS NULL OR CONCAT(LPAD(UNIX_TIMESTAMP(updated_at)*1000,15,'0'), ':', LPAD(id,20,'0')) < ?)
                    ORDER BY updated_at DESC, id DESC
                    LIMIT ?
                    """;
            try (PreparedStatement ps = conn.prepareStatement(sql)) {
                ps.setString(1, filter);
                ps.setString(2, filter);
                ps.setString(3, boundary);
                ps.setString(4, boundary);
                ps.setInt(5, pageSize + 1);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        items.add(commandService.loadPointView(conn, rs.getLong(1), true));
                    }
                }
            }
            boolean hasMore = items.size() > pageSize;
            if (hasMore) {
                items = new ArrayList<>(items.subList(0, pageSize));
            }
            String next = null;
            if (hasMore && !items.isEmpty()) {
                ImViews.ReceptionPointView last = items.get(items.size() - 1);
                String bound = encodePointBoundary(conn, Long.parseLong(last.receptionPointId()));
                next = cursorCodec.encode(new ImCursorCodec.CursorPayload(
                        ImCursorCodec.CURSOR_VERSION, SCOPE_POINT, null, bound,
                        filterDigest, Instant.now().getEpochSecond()));
            }
            return new ImViews.CursorPage<>(items, next, hasMore, Long.toString(upperBound.toEpochMilli()));
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "list points failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public ImViews.ReceptionPointView getPoint(ImActor actor, String pointIdStr) {
        long pointId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("receptionPointId", pointIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            return commandService.loadPointView(conn, pointId, true);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "get point failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public ImViews.CursorPage<ImViews.ReceptionSessionView> listSessions(
            ImActor actor, String receptionPointId, String status, String cursor, Integer limit) {
        int pageSize = normalizeLimit(limit);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            Long pointId = receptionPointId == null || receptionPointId.isBlank()
                    ? null : ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("receptionPointId", receptionPointId));
            boolean asAgent = pointId != null && isAuthorizedAgent(conn, pointId, actor.userId());
            String statusFilter = status == null || status.isBlank() ? null : status.toUpperCase();
            String filterDigest = (asAgent ? "agent|" : "visitor|")
                    + (statusFilter == null ? "" : statusFilter);
            String expectedRoomId = pointId == null ? null : Long.toString(pointId);
            String boundary = null;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                assertCursorContext(payload, SCOPE_SESSION, expectedRoomId, filterDigest);
                boundary = payload.boundarySeq();
            }
            List<ImViews.ReceptionSessionView> items = new ArrayList<>();
            String sql;
            if (asAgent) {
                // 将 priority DESC 编码为升序键（999999-priority），下一页用 > boundary
                sql = """
                        SELECT session_id FROM im_reception_session
                        WHERE reception_point_id=?
                          AND (? IS NULL OR status=?)
                          AND (? IS NULL OR CONCAT(LPAD(999999-priority,6,'0'), ':',
                               LPAD(UNIX_TIMESTAMP(created_at)*1000,15,'0'), ':', LPAD(session_id,20,'0')) > ?)
                        ORDER BY priority DESC, created_at ASC, session_id ASC
                        LIMIT ?
                        """;
            } else {
                sql = """
                        SELECT session_id FROM im_reception_session
                        WHERE visitor_user_id=?
                          AND (? IS NULL OR reception_point_id=?)
                          AND (? IS NULL OR status=?)
                          AND (? IS NULL OR CONCAT(LPAD(UNIX_TIMESTAMP(created_at)*1000,15,'0'), ':',
                               LPAD(session_id,20,'0')) < ?)
                        ORDER BY created_at DESC, session_id DESC
                        LIMIT ?
                        """;
            }
            try (PreparedStatement ps = conn.prepareStatement(sql)) {
                if (asAgent) {
                    ps.setLong(1, pointId);
                    ps.setString(2, statusFilter);
                    ps.setString(3, statusFilter);
                    ps.setString(4, boundary);
                    ps.setString(5, boundary);
                    ps.setInt(6, pageSize + 1);
                } else {
                    ps.setLong(1, actor.userId());
                    if (pointId == null) {
                        ps.setNull(2, java.sql.Types.BIGINT);
                        ps.setNull(3, java.sql.Types.BIGINT);
                    } else {
                        ps.setLong(2, pointId);
                        ps.setLong(3, pointId);
                    }
                    ps.setString(4, statusFilter);
                    ps.setString(5, statusFilter);
                    ps.setString(6, boundary);
                    ps.setString(7, boundary);
                    ps.setInt(8, pageSize + 1);
                }
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        items.add(commandService.loadSessionView(conn, rs.getLong(1), true));
                    }
                }
            }
            boolean hasMore = items.size() > pageSize;
            if (hasMore) {
                items = new ArrayList<>(items.subList(0, pageSize));
            }
            String next = null;
            if (hasMore && !items.isEmpty()) {
                ImViews.ReceptionSessionView last = items.get(items.size() - 1);
                String bound = asAgent
                        ? encodeQueueBoundary(last)
                        : encodeSessionBoundary(conn, Long.parseLong(last.sessionId()));
                next = cursorCodec.encode(new ImCursorCodec.CursorPayload(
                        ImCursorCodec.CURSOR_VERSION, SCOPE_SESSION, expectedRoomId, bound,
                        filterDigest, Instant.now().getEpochSecond()));
            }
            return new ImViews.CursorPage<>(items, next, hasMore, null);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "list sessions failed: " + ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public ImViews.ReceptionSessionView getSession(ImActor actor, String sessionIdStr) {
        long sessionId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("sessionId", sessionIdStr));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImViews.ReceptionSessionView view = commandService.loadSessionView(conn, sessionId, true);
            if (!canReadSession(conn, actor.userId(), view)) {
                throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "session access denied");
            }
            return view;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "get session failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public List<ImViews.ReceptionAgentView> listAgents(ImActor actor, String receptionPointId) {
        long pointId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("receptionPointId", receptionPointId));
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            if (!isAuthorizedAgent(conn, pointId, actor.userId())) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "not authorized");
            }
            List<ImViews.ReceptionAgentView> out = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT user_id FROM im_reception_agent
                    WHERE reception_point_id=? AND authorization_status='ACTIVE'
                    ORDER BY user_id ASC
                    """)) {
                ps.setLong(1, pointId);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        out.add(commandService.loadAgentView(conn, pointId, rs.getLong(1)));
                    }
                }
            }
            return out;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "list agents failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public ImViews.ReceptionMetricsView metrics(ImActor actor, String pointIdStr, String from, String to) {
        long pointId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("receptionPointId", pointIdStr));
        if (from == null || to == null || from.isBlank() || to.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "from/to required");
        }
        Instant fromTs = Instant.parse(from);
        Instant toTs = Instant.parse(to);
        if (!toTs.isAfter(fromTs)) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "to must be after from");
        }
        if (toTs.toEpochMilli() - fromTs.toEpochMilli() > 31L * 24 * 3600 * 1000) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "range must be <= 31 days");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            AgentAuth auth = requireAgentRole(conn, pointId, actor.userId());
            if (!auth.role.canViewMetrics()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "metrics not allowed");
            }
            long waiting = countStatus(conn, pointId, "WAITING");
            long active = countStatus(conn, pointId, "ASSIGNED")
                    + countStatus(conn, pointId, "ACTIVE")
                    + countStatus(conn, pointId, "PAUSED");
            long closed;
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT COUNT(*) FROM im_reception_session
                    WHERE reception_point_id=? AND status='CLOSED'
                      AND closed_at >= ? AND closed_at < ?
                    """)) {
                ps.setLong(1, pointId);
                ps.setTimestamp(2, Timestamp.from(fromTs));
                ps.setTimestamp(3, Timestamp.from(toTs));
                try (ResultSet rs = ps.executeQuery()) {
                    rs.next();
                    closed = rs.getLong(1);
                }
            }
            Double avgWait = null;
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT AVG(TIMESTAMPDIFF(SECOND, queue_entered_at, assigned_at))
                    FROM im_reception_session
                    WHERE reception_point_id=? AND assigned_at IS NOT NULL
                      AND assigned_at >= ? AND assigned_at < ?
                    """)) {
                ps.setLong(1, pointId);
                ps.setTimestamp(2, Timestamp.from(fromTs));
                ps.setTimestamp(3, Timestamp.from(toTs));
                try (ResultSet rs = ps.executeQuery()) {
                    if (rs.next()) {
                        double v = rs.getDouble(1);
                        if (!rs.wasNull()) {
                            avgWait = v;
                        }
                    }
                }
            }
            List<ImViews.ReceptionAgentLoadView> loads = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT user_id, status, capacity, active_assignments
                    FROM im_reception_agent
                    WHERE reception_point_id=? AND authorization_status='ACTIVE'
                    ORDER BY user_id
                    """)) {
                ps.setLong(1, pointId);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        loads.add(new ImViews.ReceptionAgentLoadView(
                                Long.toString(rs.getLong(1)),
                                rs.getString(2),
                                rs.getInt(3),
                                rs.getInt(4)));
                    }
                }
            }
            return new ImViews.ReceptionMetricsView(
                    Long.toString(pointId), from, to, waiting, active, closed, avgWait, loads);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "metrics failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public ImViews.CursorPage<ImViews.ReceptionAuditView> listAudit(ImActor actor, String sessionIdStr,
                                                                    String cursor, Integer limit) {
        long sessionId = ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("sessionId", sessionIdStr));
        int pageSize = normalizeLimit(limit);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImViews.ReceptionSessionView session = commandService.loadSessionView(conn, sessionId, false);
            AgentAuth auth = requireAgentRole(conn, Long.parseLong(session.receptionPointId()), actor.userId());
            if (!auth.role.canViewAudit()) {
                throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "audit not allowed");
            }
            long afterId = 0;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                assertCursorContext(payload, SCOPE_AUDIT, sessionIdStr, "");
                afterId = Long.parseLong(payload.boundarySeq());
            }
            List<ImViews.ReceptionAuditView> items = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT id, session_id, reception_point_id, actor_user_id, action, from_status, to_status,
                           reason, request_id, client_mutation_id, created_at
                    FROM im_reception_audit
                    WHERE session_id=? AND id > ?
                    ORDER BY id ASC
                    LIMIT ?
                    """)) {
                ps.setLong(1, sessionId);
                ps.setLong(2, afterId);
                ps.setInt(3, pageSize + 1);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        Long sid = rs.getObject("session_id") == null ? null : rs.getLong("session_id");
                        items.add(new ImViews.ReceptionAuditView(
                                Long.toString(rs.getLong("id")),
                                sid == null ? null : Long.toString(sid),
                                Long.toString(rs.getLong("reception_point_id")),
                                Long.toString(rs.getLong("actor_user_id")),
                                rs.getString("action"),
                                rs.getString("from_status"),
                                rs.getString("to_status"),
                                rs.getString("reason"),
                                rs.getString("request_id"),
                                rs.getString("client_mutation_id"),
                                rs.getTimestamp("created_at").toInstant().toString()));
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
                        ImCursorCodec.CURSOR_VERSION, SCOPE_AUDIT, sessionIdStr,
                        items.get(items.size() - 1).auditId(), "", Instant.now().getEpochSecond()));
            }
            return new ImViews.CursorPage<>(items, next, hasMore, null);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "list audit failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    private void assertCursorContext(ImCursorCodec.CursorPayload payload, String expectedScope,
                                     String expectedRoomOrPointId, String expectedFilterDigest) {
        if (!Objects.equals(payload.scope(), expectedScope)) {
            throw new ImProtocolException(ImErrorCode.INVALID_CURSOR, "wrong cursor scope");
        }
        String cursorRoom = payload.roomId() == null ? "" : payload.roomId();
        String expectedRoom = expectedRoomOrPointId == null ? "" : expectedRoomOrPointId;
        if (!Objects.equals(cursorRoom, expectedRoom)) {
            throw new ImProtocolException(ImErrorCode.INVALID_CURSOR, "cursor reception context mismatch");
        }
        String cursorFilter = payload.filterDigest() == null ? "" : payload.filterDigest();
        String expectedFilter = expectedFilterDigest == null ? "" : expectedFilterDigest;
        if (!Objects.equals(cursorFilter, expectedFilter)) {
            throw new ImProtocolException(ImErrorCode.INVALID_CURSOR, "cursor filter mismatch");
        }
    }

    private boolean canReadSession(Connection conn, long userId, ImViews.ReceptionSessionView view)
            throws SQLException {
        if (Long.parseLong(view.visitorUserId()) == userId) {
            return true;
        }
        return isAuthorizedAgent(conn, Long.parseLong(view.receptionPointId()), userId);
    }

    private boolean isAuthorizedAgent(Connection conn, long pointId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT 1 FROM im_reception_agent
                WHERE reception_point_id=? AND user_id=? AND authorization_status='ACTIVE' LIMIT 1
                """)) {
            ps.setLong(1, pointId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next();
            }
        }
    }

    private AgentAuth requireAgentRole(Connection conn, long pointId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT role FROM im_reception_agent
                WHERE reception_point_id=? AND user_id=? AND authorization_status='ACTIVE' LIMIT 1
                """)) {
            ps.setLong(1, pointId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.AGENT_NOT_ALLOWED, "not authorized");
                }
                return new AgentAuth(ReceptionAgentRole.require(rs.getString(1)));
            }
        }
    }

    private long countStatus(Connection conn, long pointId, String status) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM im_reception_session WHERE reception_point_id=? AND status=?")) {
            ps.setLong(1, pointId);
            ps.setString(2, status);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1);
            }
        }
    }

    private String encodePointBoundary(Connection conn, long pointId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT updated_at FROM im_reception_point WHERE id=?")) {
            ps.setLong(1, pointId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                long ms = rs.getTimestamp(1).getTime();
                return String.format("%015d:%020d", ms, pointId);
            }
        }
    }

    private String encodeSessionBoundary(Connection conn, long sessionId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT created_at FROM im_reception_session WHERE session_id=?")) {
            ps.setLong(1, sessionId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                long ms = rs.getTimestamp(1).getTime();
                return String.format("%015d:%020d", ms, sessionId);
            }
        }
    }

    private String encodeQueueBoundary(ImViews.ReceptionSessionView last) {
        Instant created = Instant.parse(last.createdAt());
        // 与 SQL 中 999999-priority 升序键一致，便于下一页用 >
        return String.format("%06d:%015d:%020d",
                999999 - last.priority(), created.toEpochMilli(), Long.parseLong(last.sessionId()));
    }

    private static int normalizeLimit(Integer limit) {
        if (limit == null || limit <= 0) {
            return DEFAULT_LIMIT;
        }
        return Math.min(limit, MAX_LIMIT);
    }

    private record AgentAuth(ReceptionAgentRole role) {
    }
}
