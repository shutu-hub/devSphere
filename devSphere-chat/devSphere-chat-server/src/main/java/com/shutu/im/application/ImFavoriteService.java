package com.shutu.im.application;

import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.domain.ImMessageLocator;
import com.shutu.im.domain.ImMessageVisibilityPolicy;
import com.shutu.im.protocol.ImActionRequests;
import com.shutu.im.protocol.ImActionViews;
import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImMessageKind;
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
import java.time.Instant;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * 消息收藏：只保存引用，不保存正文快照。
 * 源消息撤回/删除后列表返回 EXPIRED，且不返回任何正文。
 */
@Service
public class ImFavoriteService {

    private static final Logger log = LoggerFactory.getLogger(ImFavoriteService.class);
    private static final String SCOPE_FAVORITE = "MESSAGE_FAVORITE";
    private static final int DEFAULT_LIMIT = 30;
    private static final int MAX_LIMIT = 100;
    private static final int SNIPPET_LIMIT = 120;

    private final DataSource dataSource;
    private final ImCursorCodec cursorCodec;
    private final ImProtocolCodec codec = new ImProtocolCodec();
    private final boolean enabled;
    private final int maxPerUser;

    public ImFavoriteService(DataSource dataSource, ImCursorCodec cursorCodec,
                             @Value("${im.message.action.favorite.enabled:false}") boolean enabled,
                             @Value("${im.message.favorite.max-per-user:5000}") int maxPerUser) {
        this.dataSource = dataSource;
        this.cursorCodec = cursorCodec;
        this.enabled = enabled;
        this.maxPerUser = maxPerUser > 0 ? maxPerUser : 5000;
    }

    @Transactional(rollbackFor = Exception.class)
    public ImActionViews.FavoriteView add(ImActor actor, ImActionRequests.CreateFavorite request) {
        requireEnabled();
        if (request == null) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "request required");
        }
        long roomId = parseId(request.roomId(), "roomId");
        long messageId = parseId(request.messageId(), "messageId");
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            ImMessageLocator.MessageRow row = ImMessageLocator.find(conn, roomId, messageId);
            ImMessageVisibilityPolicy.requireVisible(conn, roomId, actor.userId(), row);

            boolean exists = existsFavorite(conn, actor.userId(), messageId);
            if (!exists && countFavorites(conn, actor.userId()) >= maxPerUser) {
                throw new ImProtocolException(ImErrorCode.FAVORITE_LIMIT_EXCEEDED,
                        "favorite limit reached (" + maxPerUser + ")");
            }
            if (!exists) {
                insertFavorite(conn, actor.userId(), roomId, messageId, kindOf(row.type()).name());
                writeEvent(conn, actor.userId(), roomId, messageId, ImEventType.MESSAGE_FAVORITED);
            }
            return loadFavorite(conn, actor.userId(), messageId);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("favorite add failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public Map<String, Object> remove(ImActor actor, String messageIdStr) {
        requireEnabled();
        long messageId = parseId(messageIdStr, "messageId");
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            int affected;
            try (PreparedStatement ps = conn.prepareStatement(
                    "DELETE FROM im_message_favorite WHERE user_id=? AND message_id=?")) {
                ps.setLong(1, actor.userId());
                ps.setLong(2, messageId);
                affected = ps.executeUpdate();
            }
            if (affected > 0) {
                writeEvent(conn, actor.userId(), 0L, messageId, ImEventType.MESSAGE_UNFAVORITED);
            }
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("messageId", Long.toString(messageId));
            out.put("removed", true);
            return out;
        } catch (SQLException ex) {
            throw unavailable("favorite remove failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(readOnly = true)
    public ImViews.CursorPage<ImActionViews.FavoriteView> list(ImActor actor, String cursor, Integer limit) {
        requireEnabled();
        int pageSize = normalizeLimit(limit);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            Long beforeId = null;
            if (cursor != null && !cursor.isBlank()) {
                ImCursorCodec.CursorPayload payload = cursorCodec.decode(cursor);
                if (!SCOPE_FAVORITE.equals(payload.scope())
                        || !Long.toString(actor.userId()).equals(payload.roomId())) {
                    throw new ImProtocolException(ImErrorCode.INVALID_CURSOR, "cursor favorite context mismatch");
                }
                beforeId = ImIdRules.toLongOrNull(payload.boundarySeq());
            }
            List<Long> ids = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT id, message_id FROM im_message_favorite
                    WHERE user_id=? AND (? IS NULL OR id < ?)
                    ORDER BY id DESC LIMIT ?
                    """)) {
                ps.setLong(1, actor.userId());
                if (beforeId == null) {
                    ps.setNull(2, java.sql.Types.BIGINT);
                    ps.setNull(3, java.sql.Types.BIGINT);
                } else {
                    ps.setLong(2, beforeId);
                    ps.setLong(3, beforeId);
                }
                ps.setInt(4, pageSize + 1);
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        ids.add(rs.getLong("message_id"));
                    }
                }
            }
            boolean hasMore = ids.size() > pageSize;
            if (hasMore) {
                ids = new ArrayList<>(ids.subList(0, pageSize));
            }
            List<ImActionViews.FavoriteView> items = new ArrayList<>();
            for (Long id : ids) {
                items.add(loadFavorite(conn, actor.userId(), id));
            }
            String next = null;
            if (hasMore && !items.isEmpty()) {
                long lastFavoriteId = lastFavoriteRowId(conn, actor.userId(), Long.parseLong(items.get(items.size() - 1).messageId()));
                next = cursorCodec.encode(new ImCursorCodec.CursorPayload(
                        ImCursorCodec.CURSOR_VERSION, SCOPE_FAVORITE, Long.toString(actor.userId()),
                        Long.toString(lastFavoriteId), "", Instant.now().getEpochSecond()));
            }
            return new ImViews.CursorPage<>(items, next, hasMore, null);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("favorite list failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    private ImActionViews.FavoriteView loadFavorite(Connection conn, long userId, long messageId) throws SQLException {
        long roomId;
        String createdAt;
        String kind;
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT room_id, created_at, source_kind FROM im_message_favorite WHERE user_id=? AND message_id=?")) {
            ps.setLong(1, userId);
            ps.setLong(2, messageId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "favorite not found");
                }
                roomId = rs.getLong("room_id");
                Timestamp ts = rs.getTimestamp("created_at");
                createdAt = ts == null ? null : codec.formatInstant(ts.toInstant());
                kind = rs.getString("source_kind");
            }
        }
        ImMessageLocator.MessageRow row = ImMessageLocator.find(conn, roomId, messageId);
        boolean visible = row != null && ImMessageVisibilityPolicy.isVisible(conn, roomId, userId, row);
        if (!visible) {
            return new ImActionViews.FavoriteView(Long.toString(messageId), Long.toString(roomId), createdAt,
                    "EXPIRED", new ImActionViews.FavoriteMessageView(kind, null, "", null));
        }
        String snippet = row.content() == null ? "" : row.content();
        if (snippet.length() > SNIPPET_LIMIT) {
            snippet = snippet.substring(0, SNIPPET_LIMIT);
        }
        Timestamp created = row.createTime();
        return new ImActionViews.FavoriteView(Long.toString(messageId), Long.toString(roomId), createdAt, "OK",
                new ImActionViews.FavoriteMessageView(kindOf(row.type()).name(), Long.toString(row.fromUid()),
                        snippet, created == null ? null : codec.formatInstant(created.toInstant())));
    }

    private boolean existsFavorite(Connection conn, long userId, long messageId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT 1 FROM im_message_favorite WHERE user_id=? AND message_id=? LIMIT 1")) {
            ps.setLong(1, userId);
            ps.setLong(2, messageId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next();
            }
        }
    }

    private long countFavorites(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM im_message_favorite WHERE user_id=?")) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1);
            }
        }
    }

    private void insertFavorite(Connection conn, long userId, long roomId, long messageId, String kind)
            throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_message_favorite (user_id, room_id, message_id, source_kind, created_at)
                VALUES (?,?,?,?,CURRENT_TIMESTAMP(3))
                ON DUPLICATE KEY UPDATE message_id=message_id
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, roomId);
            ps.setLong(3, messageId);
            ps.setString(4, kind);
            ps.executeUpdate();
        }
    }

    private long lastFavoriteRowId(Connection conn, long userId, long messageId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT id FROM im_message_favorite WHERE user_id=? AND message_id=?")) {
            ps.setLong(1, userId);
            ps.setLong(2, messageId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? rs.getLong(1) : 0L;
            }
        }
    }

    private void writeEvent(Connection conn, long userId, long roomId, long messageId, ImEventType type) {
        Map<String, Object> payload = new LinkedHashMap<>();
        payload.put("messageId", Long.toString(messageId));
        if (roomId > 0) {
            payload.put("roomId", Long.toString(roomId));
        }
        try {
            ImEventWriter.writeUser(conn, codec, userId, type, Long.toString(messageId), 1, payload);
        } catch (SQLException ex) {
            log.warn("favorite event write failed userId={} messageId={} type={}", userId, messageId, type, ex);
        }
    }

    private ImMessageKind kindOf(int legacyType) {
        try {
            return ImMessageKind.fromLegacyType(legacyType);
        } catch (IllegalArgumentException ex) {
            return ImMessageKind.TEXT;
        }
    }

    private void requireEnabled() {
        if (!enabled) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "message favorite disabled");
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
}
