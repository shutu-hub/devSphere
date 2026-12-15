package com.shutu.im.persistence;

import java.sql.Connection;
import java.sql.ResultSet;
import java.sql.SQLException;

/**
 * 消息表解析：有逻辑表用逻辑名；裸 JDBC IT 按 room_id % 3 落物理表。
 */
public final class ImMessageTables {

    public static final String ARCHIVE = "dev_sphere_message_archive";

    private ImMessageTables() {
    }

    public static String resolve(Connection conn, long roomId) throws SQLException {
        try (ResultSet rs = conn.getMetaData().getTables(conn.getCatalog(), null, "dev_sphere_message", null)) {
            if (rs.next()) {
                return "dev_sphere_message";
            }
        }
        return "dev_sphere_message_" + Math.floorMod(roomId, 3);
    }

    public static boolean archiveExists(Connection conn) throws SQLException {
        try (ResultSet rs = conn.getMetaData().getTables(conn.getCatalog(), null, ARCHIVE, null)) {
            return rs.next();
        }
    }
}
