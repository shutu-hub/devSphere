package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.protocol.ImCallViews;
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
import java.time.Instant;
import java.time.LocalDateTime;
import java.time.format.DateTimeFormatter;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;

/**
 * 通话只读查询：详情与本人历史游标分页。不隐式改状态。
 */
@Service
public class ImCallQueryService {

    private static final int DEFAULT_LIMIT = 30;
    private static final int MAX_LIMIT = 100;
    private static final String SCOPE_HISTORY = "CALL_HISTORY";
    private static final DateTimeFormatter BOUNDARY_FORMAT =
            DateTimeFormatter.ofPattern("yyyyMMddHHmmssSSSSSS");

    private final DataSource dataSource;
    private final ImCallCommandService commandService;
    private final ImCursorCodec cursorCodec;

    public ImCallQueryService(DataSource dataSource, ImCallCommandService commandService,
                              ImCursorCodec cursorCodec) {
        this.dataSource = dataSource;
        this.commandService = commandService;
        this.cursorCodec = cursorCodec;
    }

    public ImCallViews.CallView get(ImActor actor, String callId) {
        return commandService.get(actor, callId);
    }

    /**
     * 本人通话历史：按结束时间倒序。游标上下文绑定本人 userId，换人或改筛选会失效。
     */
    public ImViews.CursorPage<ImCallViews.CallView> history(ImActor actor, String cursor, Integer limit) {
        int pageSize = normalizeLimit(limit);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            String boundary = null;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                assertCursorContext(payload, actor);
                boundary = payload.boundarySeq();
            }
            List<ImCallViews.CallView> items = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT s.call_id
                    FROM im_call_participant p
                    JOIN im_call_session s ON s.call_id = p.call_id
                    WHERE p.user_id = ?
                      AND s.status = 'ENDED'
                      AND (? IS NULL OR CONCAT(
                            DATE_FORMAT(COALESCE(s.ended_at, s.started_at), '%Y%m%d%H%i%s%f'), ':',
                            LPAD(s.call_id, 20, '0')) < ?)
                    ORDER BY COALESCE(s.ended_at, s.started_at) DESC, s.call_id DESC
                    LIMIT ?
                    """)) {
                ps.setLong(1, actor.userId());
                ps.setString(2, boundary);
                ps.setString(3, boundary);
                ps.setInt(4, pageSize + 1);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        items.add(commandService.loadView(conn, rs.getLong(1), actor.userId()));
                    }
                }
            }
            boolean hasMore = items.size() > pageSize;
            if (hasMore) {
                items = new ArrayList<>(items.subList(0, pageSize));
            }
            String next = null;
            if (hasMore && !items.isEmpty()) {
                String lastCallId = items.get(items.size() - 1).callId();
                String bound = encodeBoundary(conn, Long.parseLong(lastCallId));
                next = cursorCodec.encode(new ImCursorCodec.CursorPayload(
                        ImCursorCodec.CURSOR_VERSION, SCOPE_HISTORY, Long.toString(actor.userId()),
                        bound, "", Instant.now().getEpochSecond()));
            }
            return new ImViews.CursorPage<>(items, next, hasMore, null);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "list call history failed: " + ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    private void assertCursorContext(ImCursorCodec.CursorPayload payload, ImActor actor) {
        if (!Objects.equals(payload.scope(), SCOPE_HISTORY)
                || !Objects.equals(payload.roomId(), Long.toString(actor.userId()))) {
            throw new ImProtocolException(ImErrorCode.INVALID_CURSOR, "cursor call context mismatch");
        }
    }

    /**
     * 边界格式必须与 SQL 中 DATE_FORMAT('%Y%m%d%H%i%s%f') 完全一致：
     * 使用无时区的 LocalDateTime，避免驱动时区与 MySQL 会话时区不一致导致翻页丢数据。
     */
    private String encodeBoundary(Connection conn, long callId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COALESCE(ended_at, started_at) FROM im_call_session WHERE call_id=?")) {
            ps.setLong(1, callId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.CALL_NOT_FOUND, "call not found");
                }
                LocalDateTime at = rs.getObject(1, LocalDateTime.class);
                String prefix = at == null ? "19700101000000000000" : at.format(BOUNDARY_FORMAT);
                return prefix + ":" + String.format("%020d", callId);
            }
        }
    }

    private static int normalizeLimit(Integer limit) {
        if (limit == null || limit <= 0) {
            return DEFAULT_LIMIT;
        }
        return Math.min(limit, MAX_LIMIT);
    }
}
