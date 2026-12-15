package com.shutu.im.domain;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;

import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.util.Collections;
import java.util.HashSet;
import java.util.Set;

/**
 * 单条消息对某个用户是否可见的唯一判定：
 * 成员有效边界（min_visible_seq）+ 未撤回 + 未被该用户个人删除。
 * <p>
 * 所有"按消息 ID 操作"的入口都必须先过这里，禁止各服务自行拼条件。
 */
public final class ImMessageVisibilityPolicy {

    private ImMessageVisibilityPolicy() {
    }

    public static long minVisibleSeq(Connection conn, long roomId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT COALESCE(min_visible_seq, 0) FROM dev_sphere_user_room_relate
                WHERE room_id=? AND user_id=? LIMIT 1
                """)) {
            ps.setLong(1, roomId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? rs.getLong(1) : 0L;
            }
        } catch (SQLException ex) {
            if (!unknownColumn(ex)) {
                throw ex;
            }
            return 0L;
        } catch (RuntimeException ex) {
            // ShardingSphere 元数据异常不是 SQLException，按同样规则降级
            if (!unknownColumn(ex)) {
                throw ex;
            }
            return 0L;
        }
    }

    /**
     * 校验消息对该用户可见；不可见统一抛 MESSAGE_NOT_FOUND，避免泄露资源存在性。
     */
    public static void requireVisible(Connection conn, long roomId, long userId,
                                      ImMessageLocator.MessageRow row) throws SQLException {
        if (row == null) {
            throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message not found");
        }
        if (row.recalled()) {
            throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message recalled");
        }
        if (row.roomSeq() <= minVisibleSeq(conn, roomId, userId)) {
            throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message not visible");
        }
        if (isDeletedBy(conn, userId, row.messageId())) {
            throw new ImProtocolException(ImErrorCode.MESSAGE_NOT_FOUND, "message deleted");
        }
    }

    public static boolean isVisible(Connection conn, long roomId, long userId,
                                    ImMessageLocator.MessageRow row) throws SQLException {
        if (row == null || row.recalled()) {
            return false;
        }
        if (row.roomSeq() <= minVisibleSeq(conn, roomId, userId)) {
            return false;
        }
        return !isDeletedBy(conn, userId, row.messageId());
    }

    public static boolean isDeletedBy(Connection conn, long userId, long messageId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT 1 FROM im_message_deletion WHERE user_id=? AND message_id=? LIMIT 1")) {
            ps.setLong(1, userId);
            ps.setLong(2, messageId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next();
            }
        } catch (SQLException ex) {
            // 迁移未执行时视为未删除，避免整条链路不可用
            if (tableMissing(ex)) {
                return false;
            }
            throw ex;
        } catch (RuntimeException ex) {
            // ShardingSphere 表不存在异常不是 SQLException，同样降级
            if (tableMissing(ex)) {
                return false;
            }
            throw ex;
        }
    }

    /**
     * 该用户在房间内的已删除消息集合（房间内个人删除量级小，一次取回后内存过滤）。
     */
    public static Set<Long> deletedIds(Connection conn, long roomId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT message_id FROM im_message_deletion WHERE user_id=? AND room_id=?")) {
            ps.setLong(1, userId);
            ps.setLong(2, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                Set<Long> ids = new HashSet<>();
                while (rs.next()) {
                    ids.add(rs.getLong(1));
                }
                return ids;
            }
        } catch (SQLException ex) {
            if (tableMissing(ex)) {
                return Collections.emptySet();
            }
            throw ex;
        } catch (RuntimeException ex) {
            // ShardingSphere 表不存在异常不是 SQLException，同样降级
            if (tableMissing(ex)) {
                return Collections.emptySet();
            }
            throw ex;
        }
    }

    private static boolean unknownColumn(Throwable ex) {
        String msg = ex.getMessage();
        return msg != null && msg.toLowerCase().contains("unknown column");
    }

    private static boolean tableMissing(Throwable ex) {
        String msg = ex.getMessage();
        if (msg == null) {
            return false;
        }
        String lower = msg.toLowerCase();
        return lower.contains("doesn't exist") || lower.contains("does not exist")
                || lower.contains("unknown table") || lower.contains("no such table");
    }
}
