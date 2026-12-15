package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.protocol.ImContactRequests;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImViews;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * 联系人标签：CRUD + 好友打标签。
 * <p>
 * "特别关心"以系统标签 {@link #SYS_SPECIAL_CARE} 实现，与普通标签共用关联表，
 * 避免再维护一套星标字段。
 */
@Service
public class ImContactTagService {

    public static final String SYS_SPECIAL_CARE = "SPECIAL_CARE";
    private static final int MAX_NAME_LENGTH = 32;
    private static final int MAX_COLOR_LENGTH = 16;
    private static final int MAX_TAGS_PER_CONTACT = 20;

    private final DataSource dataSource;
    private final boolean enabled;
    private final int maxTagsPerUser;

    public ImContactTagService(DataSource dataSource,
                               @Value("${im.contact.tag.enabled:true}") boolean enabled,
                               @Value("${im.contact.tag.max-per-user:50}") int maxTagsPerUser) {
        this.dataSource = dataSource;
        this.enabled = enabled;
        this.maxTagsPerUser = maxTagsPerUser > 0 ? maxTagsPerUser : 50;
    }

    public List<ImViews.ContactTagView> list(ImActor actor) {
        requireEnabled();
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureSystemTag(conn, actor.userId());
            List<ImViews.ContactTagView> out = new ArrayList<>();
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT t.id, t.name, t.color, t.sys_key, t.sort_order,
                           (SELECT COUNT(*) FROM im_contact_tag_rel r
                             WHERE r.user_id=t.user_id AND r.tag_id=t.id) AS contact_count
                    FROM im_contact_tag t
                    WHERE t.user_id=?
                    ORDER BY t.sort_order ASC, t.id ASC
                    """)) {
                ps.setLong(1, actor.userId());
                try (ResultSet rs = ps.executeQuery()) {
                    while (rs.next()) {
                        out.add(new ImViews.ContactTagView(
                                Long.toString(rs.getLong("id")),
                                rs.getString("name"),
                                rs.getString("color"),
                                rs.getString("sys_key"),
                                rs.getInt("sort_order"),
                                rs.getInt("contact_count")));
                    }
                }
            }
            return out;
        } catch (SQLException ex) {
            throw unavailable("list tags failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ContactTagView create(ImActor actor, ImContactRequests.CreateContactTag request) {
        requireEnabled();
        String name = validName(request == null ? null : request.name());
        String color = validColor(request == null ? null : request.color());
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureSystemTag(conn, actor.userId());
            if (countTags(conn, actor.userId()) >= maxTagsPerUser) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED,
                        "tag limit reached (" + maxTagsPerUser + ")");
            }
            int sortOrder = nextSortOrder(conn, actor.userId());
            long tagId;
            try (PreparedStatement ps = conn.prepareStatement("""
                    INSERT INTO im_contact_tag (user_id, name, color, sys_key, sort_order, created_at, updated_at)
                    VALUES (?,?,?,NULL,?,CURRENT_TIMESTAMP(3),CURRENT_TIMESTAMP(3))
                    """, java.sql.Statement.RETURN_GENERATED_KEYS)) {
                ps.setLong(1, actor.userId());
                ps.setString(2, name);
                ps.setString(3, color);
                ps.setInt(4, sortOrder);
                ps.executeUpdate();
                try (ResultSet keys = ps.getGeneratedKeys()) {
                    if (!keys.next()) {
                        throw new SQLException("no generated tag id");
                    }
                    tagId = keys.getLong(1);
                }
            } catch (java.sql.SQLIntegrityConstraintViolationException dup) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "tag name already exists");
            }
            return new ImViews.ContactTagView(Long.toString(tagId), name, color, null, sortOrder, 0);
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("create tag failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public ImViews.ContactTagView update(ImActor actor, String tagIdStr, ImContactRequests.UpdateContactTag request) {
        requireEnabled();
        long tagId = parseTagId(tagIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            TagRow row = loadTag(conn, actor.userId(), tagId);
            if (row == null) {
                throw new ImProtocolException(ImErrorCode.CONTACT_TAG_NOT_FOUND, "tag not found");
            }
            String name = request == null || request.name() == null || request.name().isBlank()
                    ? row.name()
                    : validName(request.name());
            String color = request == null || request.color() == null
                    ? row.color()
                    : validColor(request.color());
            try (PreparedStatement ps = conn.prepareStatement("""
                    UPDATE im_contact_tag SET name=?, color=? WHERE id=? AND user_id=?
                    """)) {
                ps.setString(1, name);
                ps.setString(2, color);
                ps.setLong(3, tagId);
                ps.setLong(4, actor.userId());
                ps.executeUpdate();
            } catch (java.sql.SQLIntegrityConstraintViolationException dup) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "tag name already exists");
            }
            return new ImViews.ContactTagView(Long.toString(tagId), name, color, row.sysKey(),
                    row.sortOrder(), countTagContacts(conn, actor.userId(), tagId));
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("update tag failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    @Transactional(rollbackFor = Exception.class)
    public void delete(ImActor actor, String tagIdStr) {
        requireEnabled();
        long tagId = parseTagId(tagIdStr);
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            TagRow row = loadTag(conn, actor.userId(), tagId);
            if (row == null) {
                throw new ImProtocolException(ImErrorCode.CONTACT_TAG_NOT_FOUND, "tag not found");
            }
            if (row.sysKey() != null && !row.sysKey().isBlank()) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "system tag cannot be deleted");
            }
            try (PreparedStatement ps = conn.prepareStatement(
                    "DELETE FROM im_contact_tag_rel WHERE user_id=? AND tag_id=?")) {
                ps.setLong(1, actor.userId());
                ps.setLong(2, tagId);
                ps.executeUpdate();
            }
            try (PreparedStatement ps = conn.prepareStatement(
                    "DELETE FROM im_contact_tag WHERE id=? AND user_id=?")) {
                ps.setLong(1, tagId);
                ps.setLong(2, actor.userId());
                ps.executeUpdate();
            }
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("delete tag failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    /**
     * 全量替换某位好友的标签集合。必须先确认好友关系，避免给任意用户打标签。
     */
    @Transactional(rollbackFor = Exception.class)
    public List<String> setTags(ImActor actor, String contactUserIdStr, ImContactRequests.SetContactTags request) {
        requireEnabled();
        long contactUserId = ImIdRules.toLongOrNull(
                ImIdRules.requireDecimalId("userId", contactUserIdStr));
        if (contactUserId == actor.userId()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "cannot tag yourself");
        }
        List<Long> tagIds = new ArrayList<>();
        if (request != null && request.tagIds() != null) {
            if (request.tagIds().size() > MAX_TAGS_PER_CONTACT) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED,
                        "too many tags (max " + MAX_TAGS_PER_CONTACT + ")");
            }
            for (String raw : new LinkedHashSet<>(request.tagIds())) {
                tagIds.add(parseTagId(raw));
            }
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            if (!isActiveFriend(conn, actor.userId(), contactUserId)) {
                throw new ImProtocolException(ImErrorCode.FRIENDSHIP_REQUIRED, "not an active friend");
            }
            ensureSystemTag(conn, actor.userId());
            for (Long tagId : tagIds) {
                if (loadTag(conn, actor.userId(), tagId) == null) {
                    throw new ImProtocolException(ImErrorCode.CONTACT_TAG_NOT_FOUND,
                            "tag not found: " + tagId);
                }
            }
            try (PreparedStatement ps = conn.prepareStatement(
                    "DELETE FROM im_contact_tag_rel WHERE user_id=? AND contact_user_id=?")) {
                ps.setLong(1, actor.userId());
                ps.setLong(2, contactUserId);
                ps.executeUpdate();
            }
            for (Long tagId : tagIds) {
                try (PreparedStatement ps = conn.prepareStatement("""
                        INSERT INTO im_contact_tag_rel (user_id, tag_id, contact_user_id, created_at)
                        VALUES (?,?,?,CURRENT_TIMESTAMP(3))
                        """)) {
                    ps.setLong(1, actor.userId());
                    ps.setLong(2, tagId);
                    ps.setLong(3, contactUserId);
                    ps.executeUpdate();
                }
            }
            List<String> out = new ArrayList<>();
            for (Long tagId : tagIds) {
                out.add(Long.toString(tagId));
            }
            return out;
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (SQLException ex) {
            throw unavailable("set tags failed", ex);
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    // ------------------------------------------------------------ 供好友列表复用

    /** 幂等确保系统标签存在（"特别关心"）。 */
    public static void ensureSystemTag(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_contact_tag (user_id, name, color, sys_key, sort_order, created_at, updated_at)
                VALUES (?, '特别关心', '#F5A623', ?, 0, CURRENT_TIMESTAMP(3), CURRENT_TIMESTAMP(3))
                ON DUPLICATE KEY UPDATE sys_key=sys_key
                """)) {
            ps.setLong(1, userId);
            ps.setString(2, SYS_SPECIAL_CARE);
            ps.executeUpdate();
        } catch (SQLException ex) {
            if (!tableMissing(ex)) {
                throw ex;
            }
        }
    }

    public static long specialCareTagId(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT id FROM im_contact_tag WHERE user_id=? AND sys_key=? LIMIT 1
                """)) {
            ps.setLong(1, userId);
            ps.setString(2, SYS_SPECIAL_CARE);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? rs.getLong(1) : 0L;
            }
        } catch (SQLException ex) {
            if (tableMissing(ex)) {
                return 0L;
            }
            throw ex;
        }
    }

    /** contactUserId → tagId 列表。 */
    public static Map<Long, List<Long>> tagIdsByContact(Connection conn, long userId) throws SQLException {
        Map<Long, List<Long>> out = new HashMap<>();
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT contact_user_id, tag_id FROM im_contact_tag_rel WHERE user_id=?")) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    out.computeIfAbsent(rs.getLong(1), k -> new ArrayList<>()).add(rs.getLong(2));
                }
            }
        } catch (SQLException ex) {
            if (!tableMissing(ex)) {
                throw ex;
            }
        }
        return out;
    }

    // ------------------------------------------------------------ 内部

    private TagRow loadTag(Connection conn, long userId, long tagId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT id, name, color, sys_key, sort_order FROM im_contact_tag
                WHERE id=? AND user_id=? LIMIT 1
                """)) {
            ps.setLong(1, tagId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                return new TagRow(rs.getLong("id"), rs.getString("name"), rs.getString("color"),
                        rs.getString("sys_key"), rs.getInt("sort_order"));
            }
        }
    }

    private boolean isActiveFriend(Connection conn, long userId, long contactUserId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT 1 FROM dev_sphere_user_friend_relate
                WHERE user_id=? AND relate_id=? AND COALESCE(relate_type,2)=2
                  AND COALESCE(relationship_status,'ACTIVE')='ACTIVE'
                LIMIT 1
                """)) {
            ps.setLong(1, userId);
            ps.setLong(2, contactUserId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next();
            }
        } catch (SQLException ex) {
            if (ex.getMessage() != null && ex.getMessage().toLowerCase().contains("unknown column")) {
                try (PreparedStatement ps = conn.prepareStatement(
                        "SELECT 1 FROM dev_sphere_user_friend_relate WHERE user_id=? AND relate_id=? LIMIT 1")) {
                    ps.setLong(1, userId);
                    ps.setLong(2, contactUserId);
                    try (ResultSet rs = ps.executeQuery()) {
                        return rs.next();
                    }
                }
            }
            throw ex;
        }
    }

    private long countTags(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM im_contact_tag WHERE user_id=?")) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1);
            }
        }
    }

    private int countTagContacts(Connection conn, long userId, long tagId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM im_contact_tag_rel WHERE user_id=? AND tag_id=?")) {
            ps.setLong(1, userId);
            ps.setLong(2, tagId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getInt(1);
            }
        }
    }

    private int nextSortOrder(Connection conn, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COALESCE(MAX(sort_order),0) FROM im_contact_tag WHERE user_id=?")) {
            ps.setLong(1, userId);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getInt(1) + 1;
            }
        }
    }

    private void requireEnabled() {
        if (!enabled) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "contact tag disabled");
        }
    }

    private static String validName(String raw) {
        if (raw == null || raw.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "tag name required");
        }
        String name = raw.trim();
        if (name.length() > MAX_NAME_LENGTH) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED,
                    "tag name too long (max " + MAX_NAME_LENGTH + ")");
        }
        return name;
    }

    private static String validColor(String raw) {
        if (raw == null || raw.isBlank()) {
            return null;
        }
        String color = raw.trim();
        if (color.length() > MAX_COLOR_LENGTH) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "color too long");
        }
        return color;
    }

    private static long parseTagId(String value) {
        try {
            return ImIdRules.toLongOrNull(ImIdRules.requireDecimalId("tagId", value));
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

    private record TagRow(long id, String name, String color, String sysKey, int sortOrder) {
    }
}
