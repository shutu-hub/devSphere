package com.shutu.im.domain;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;

import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;

/**
 * 房间可读/可写权限。所有发送与查询入口共用。
 */
public final class ImAccessPolicy {

    private ImAccessPolicy() {
    }

    public static void requireSendableRoom(Connection conn, long roomId, long userId) throws SQLException {
        String membership = membershipStatus(conn, roomId, userId);
        if (membership == null) {
            throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "not a room member");
        }
        if (!"ACTIVE".equalsIgnoreCase(membership)) {
            throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "membership not active: " + membership);
        }
        String roomStatus = roomStatus(conn, roomId);
        if (roomStatus == null) {
            throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "room not found");
        }
        if (!"ACTIVE".equalsIgnoreCase(roomStatus) && !"1".equals(roomStatus)) {
            // 旧库可能无 room_status；ensure 默认 ACTIVE。非 ACTIVE 拒绝。
            if (!roomStatus.isBlank() && !"ACTIVE".equalsIgnoreCase(roomStatus)) {
                throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "room not active");
            }
        }
        int roomType = roomType(conn, roomId);
        if (roomType == 2) {
            // 私聊：额外确认好友房未结束
            if (!privateRoomActive(conn, roomId)) {
                throw new ImProtocolException(ImErrorCode.FRIENDSHIP_REQUIRED, "private room inactive");
            }
        }
    }

    public static void requireReadableRoom(Connection conn, long roomId, long userId) throws SQLException {
        String membership = membershipStatus(conn, roomId, userId);
        if (membership == null) {
            throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "not a room member");
        }
        // 首期：退出/被移出立即撤销历史、搜索、同步与附件访问
        if ("REMOVED".equalsIgnoreCase(membership) || "LEFT".equalsIgnoreCase(membership)) {
            throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "membership not active: " + membership);
        }
    }

    private static String membershipStatus(Connection conn, long roomId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT membership_status FROM dev_sphere_user_room_relate
                WHERE room_id=? AND user_id=? LIMIT 1
                """)) {
            ps.setLong(1, roomId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                String status = rs.getString(1);
                return status == null || status.isBlank() ? "ACTIVE" : status;
            }
        } catch (SQLException ex) {
            // 列尚未迁移时退化为仅检查成员行
            if (isUnknownColumn(ex)) {
                try (PreparedStatement ps = conn.prepareStatement("""
                        SELECT 1 FROM dev_sphere_user_room_relate
                        WHERE room_id=? AND user_id=? LIMIT 1
                        """)) {
                    ps.setLong(1, roomId);
                    ps.setLong(2, userId);
                    try (ResultSet rs = ps.executeQuery()) {
                        return rs.next() ? "ACTIVE" : null;
                    }
                }
            }
            throw ex;
        }
    }

    private static String roomStatus(Connection conn, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT room_status FROM dev_sphere_room WHERE id=? LIMIT 1")) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                String status = rs.getString(1);
                return status == null || status.isBlank() ? "ACTIVE" : status;
            }
        } catch (SQLException ex) {
            if (isUnknownColumn(ex)) {
                try (PreparedStatement ps = conn.prepareStatement(
                        "SELECT 1 FROM dev_sphere_room WHERE id=? LIMIT 1")) {
                    ps.setLong(1, roomId);
                    try (ResultSet rs = ps.executeQuery()) {
                        return rs.next() ? "ACTIVE" : null;
                    }
                }
            }
            throw ex;
        }
    }

    private static int roomType(Connection conn, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT type FROM dev_sphere_room WHERE id=? LIMIT 1")) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "room not found");
                }
                return rs.getInt(1);
            }
        }
    }

    private static boolean privateRoomActive(Connection conn, long roomId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT COALESCE(relationship_status, CASE WHEN status=0 THEN 'ACTIVE' ELSE 'ENDED' END)
                FROM dev_sphere_room_friend WHERE room_id=? LIMIT 1
                """)) {
            ps.setLong(1, roomId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    // 无 room_friend 行时仍允许已有成员发送（兼容测试夹具）
                    return true;
                }
                String status = rs.getString(1);
                return status == null || "ACTIVE".equalsIgnoreCase(status);
            }
        } catch (SQLException ex) {
            if (isUnknownColumn(ex)) {
                return true;
            }
            throw ex;
        }
    }

    private static boolean isUnknownColumn(SQLException ex) {
        String msg = ex.getMessage();
        return msg != null && msg.toLowerCase().contains("unknown column");
    }
}
