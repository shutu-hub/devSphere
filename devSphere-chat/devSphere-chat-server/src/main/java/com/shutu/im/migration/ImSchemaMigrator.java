package com.shutu.im.migration;

import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Statement;
import java.util.ArrayList;
import java.util.List;

/**
 * 幂等应用 V002-V007 结构变更（隔离测试与演练用）。
 * 生产可用同等 SQL 文件 + 变更审核流程；本类避免 DELIMITER 过程依赖。
 */
public final class ImSchemaMigrator {

    private ImSchemaMigrator() {
    }

    public static void applyChatBaselineAndV002toV007(Connection conn, boolean applyV007Constraints) throws SQLException {
        ensureBaselineChatTables(conn);
        applyV002(conn);
        applyV003(conn);
        applyV004(conn);
        // V005/V006 可同库演练
        applyV005(conn);
        applyV006(conn);
        if (applyV007Constraints) {
            List<String> blockers = validateForV007(conn);
            if (!blockers.isEmpty()) {
                throw new SQLException("V007 blocked: " + String.join("; ", blockers));
            }
            applyV007(conn);
        }
    }

    public static void ensureBaselineChatTables(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS dev_sphere_room (
                      id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
                      type INT NOT NULL,
                      hot_flag INT NULL DEFAULT 0,
                      active_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      last_msg_id BIGINT NULL,
                      ext_json JSON NULL,
                      create_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      update_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            String messageDdl = """
                    (
                      id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
                      server_msg_id BIGINT NULL,
                      temp_id VARCHAR(64) NULL,
                      room_id BIGINT NOT NULL,
                      from_uid BIGINT NOT NULL,
                      content VARCHAR(1024) NULL,
                      reply_msg_id BIGINT NULL,
                      status INT NOT NULL DEFAULT 0,
                      gap_count INT NULL,
                      type INT NULL DEFAULT 1,
                      extra JSON NULL,
                      create_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      update_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      UNIQUE KEY idx_server_msg_id (server_msg_id),
                      KEY idx_room_id (room_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """;
            for (String t : ImLegacyMessageBackfillJob.HOT_TABLES) {
                st.execute("CREATE TABLE IF NOT EXISTS " + t + " " + messageDdl);
            }
            st.execute("CREATE TABLE IF NOT EXISTS " + ImLegacyMessageBackfillJob.ARCHIVE_TABLE + " " + messageDdl);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS dev_sphere_user_room_relate (
                      id BIGINT NOT NULL AUTO_INCREMENT,
                      user_id BIGINT NOT NULL,
                      room_id BIGINT NOT NULL,
                      latest_read_msg_id BIGINT NULL,
                      create_time TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                      update_time TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
                      min_msg_id BIGINT NULL DEFAULT 0,
                      is_deleted TINYINT NULL DEFAULT 0,
                      PRIMARY KEY (id),
                      KEY idx_user_room_id (user_id, room_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS dev_sphere_user_friend_relate (
                      id BIGINT NOT NULL AUTO_INCREMENT,
                      user_id BIGINT NOT NULL,
                      relate_id BIGINT NOT NULL,
                      relate_type INT NULL,
                      remark VARCHAR(50) NULL,
                      create_time TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                      update_time TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
                      PRIMARY KEY (id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS dev_sphere_room_friend (
                      id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
                      room_id BIGINT NOT NULL,
                      uid1 BIGINT NOT NULL,
                      uid2 BIGINT NOT NULL,
                      room_key VARCHAR(64) NOT NULL,
                      status INT NOT NULL DEFAULT 0,
                      create_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      update_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      UNIQUE KEY roomKey (room_key)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS dev_sphere_room_group (
                      id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
                      owner_id BIGINT NOT NULL,
                      room_id BIGINT NOT NULL,
                      name VARCHAR(16) NOT NULL,
                      avatar VARCHAR(256) NOT NULL,
                      ext_json JSON NULL,
                      delete_status INT NOT NULL DEFAULT 0,
                      create_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      update_time DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS dev_sphere_notice_message (
                      id BIGINT NOT NULL AUTO_INCREMENT,
                      user_id BIGINT NOT NULL,
                      to_user_id BIGINT NOT NULL,
                      notice_type INT NULL,
                      notice_content VARCHAR(512) NULL,
                      read_target TINYINT NOT NULL DEFAULT 0,
                      process_result VARCHAR(128) NULL,
                      create_time TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                      update_time TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
                      PRIMARY KEY (id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4
                    """);
        }
    }

    public static void applyV002(Connection conn) throws SQLException {
        for (String table : List.of(
                "dev_sphere_message_0", "dev_sphere_message_1", "dev_sphere_message_2",
                "dev_sphere_message_archive")) {
            addColumn(conn, table, "room_seq", "BIGINT NULL");
            addColumn(conn, table, "message_version", "INT NOT NULL DEFAULT 1");
            addColumn(conn, table, "body_json", "JSON NULL");
            addColumn(conn, table, "search_text", "VARCHAR(1024) NULL");
            addColumn(conn, table, "recalled_at", "DATETIME(3) NULL");
            addIndex(conn, table, "idx_room_seq", "(room_id, room_seq)");
        }
        addColumn(conn, "dev_sphere_room", "last_message_seq", "BIGINT NOT NULL DEFAULT 0");
        addColumn(conn, "dev_sphere_room", "last_event_seq", "BIGINT NOT NULL DEFAULT 0");
        addColumn(conn, "dev_sphere_room", "last_message_server_id", "BIGINT NULL");
        addColumn(conn, "dev_sphere_room", "room_status", "VARCHAR(32) NOT NULL DEFAULT 'ACTIVE'");
    }

    public static void applyV003(Connection conn) throws SQLException {
        addColumn(conn, "dev_sphere_user_room_relate", "membership_status", "VARCHAR(32) NOT NULL DEFAULT 'ACTIVE'");
        addColumn(conn, "dev_sphere_user_room_relate", "membership_version", "BIGINT NOT NULL DEFAULT 1");
        addColumn(conn, "dev_sphere_user_room_relate", "joined_message_seq", "BIGINT NOT NULL DEFAULT 0");
        addColumn(conn, "dev_sphere_user_room_relate", "read_seq", "BIGINT NOT NULL DEFAULT 0");
        addColumn(conn, "dev_sphere_user_room_relate", "min_visible_seq", "BIGINT NOT NULL DEFAULT 0");
        addColumn(conn, "dev_sphere_user_room_relate", "pinned", "TINYINT NOT NULL DEFAULT 0");
        addColumn(conn, "dev_sphere_user_room_relate", "muted", "TINYINT NOT NULL DEFAULT 0");
        addColumn(conn, "dev_sphere_user_room_relate", "hidden", "TINYINT NOT NULL DEFAULT 0");
        addColumn(conn, "dev_sphere_user_room_relate", "prefs_version", "BIGINT NOT NULL DEFAULT 1");
        addColumn(conn, "dev_sphere_user_friend_relate", "relationship_status", "VARCHAR(32) NOT NULL DEFAULT 'ACTIVE'");
        addColumn(conn, "dev_sphere_user_friend_relate", "relation_biz_key", "VARCHAR(128) NULL");
        addColumn(conn, "dev_sphere_room_friend", "relationship_status", "VARCHAR(32) NOT NULL DEFAULT 'ACTIVE'");
        addColumn(conn, "dev_sphere_room_group", "group_status", "VARCHAR(32) NOT NULL DEFAULT 'ACTIVE'");
        addColumn(conn, "dev_sphere_room_group", "profile_version", "BIGINT NOT NULL DEFAULT 1");
        addColumn(conn, "dev_sphere_notice_message", "process_status", "VARCHAR(32) NULL");
        addColumn(conn, "dev_sphere_notice_message", "biz_idempotency_key", "VARCHAR(128) NULL");
    }

    public static void applyV004(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_command (
                      id BIGINT NOT NULL AUTO_INCREMENT,
                      actor_user_id BIGINT NOT NULL,
                      client_mutation_id VARCHAR(64) NOT NULL,
                      action VARCHAR(64) NOT NULL,
                      payload_hash CHAR(64) NOT NULL,
                      result_json JSON NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      UNIQUE KEY uk_actor_mutation (actor_user_id, client_mutation_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_event (
                      event_id BIGINT NOT NULL,
                      scope_type VARCHAR(16) NOT NULL,
                      scope_id BIGINT NOT NULL,
                      event_seq BIGINT NOT NULL,
                      event_type VARCHAR(64) NOT NULL,
                      reference_id VARCHAR(64) NULL,
                      reference_version INT NULL,
                      audience_json JSON NULL,
                      payload_json JSON NULL,
                      publish_status VARCHAR(32) NOT NULL DEFAULT 'PENDING',
                      publish_attempts INT NOT NULL DEFAULT 0,
                      next_attempt_at DATETIME(3) NULL,
                      lease_owner VARCHAR(128) NULL,
                      lease_until DATETIME(3) NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (event_id),
                      UNIQUE KEY uk_scope_seq (scope_type, scope_id, event_seq),
                      KEY idx_publish (publish_status, next_attempt_at)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_user_state (
                      user_id BIGINT NOT NULL,
                      last_event_seq BIGINT NOT NULL DEFAULT 0,
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (user_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_message_attachment (
                      id BIGINT NOT NULL AUTO_INCREMENT,
                      room_id BIGINT NOT NULL,
                      message_id BIGINT NOT NULL,
                      attachment_id VARCHAR(64) NOT NULL,
                      owner_user_id BIGINT NOT NULL,
                      name VARCHAR(256) NOT NULL,
                      mime_type VARCHAR(128) NULL,
                      size_bytes BIGINT NOT NULL DEFAULT 0,
                      sha256 CHAR(64) NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      UNIQUE KEY uk_room_msg_att (room_id, message_id, attachment_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static void applyV005(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_desktop_session (
                      session_id VARCHAR(64) NOT NULL,
                      user_id BIGINT NOT NULL,
                      device_id VARCHAR(128) NOT NULL,
                      device_name VARCHAR(128) NULL,
                      access_token_hash CHAR(64) NOT NULL,
                      refresh_token_hash CHAR(64) NOT NULL,
                      access_expires_at DATETIME(3) NOT NULL,
                      refresh_expires_at DATETIME(3) NOT NULL,
                      revoked_at DATETIME(3) NULL,
                      active_flag CHAR(1) GENERATED ALWAYS AS (CASE WHEN revoked_at IS NULL THEN 'Y' ELSE NULL END) STORED,
                      version BIGINT NOT NULL DEFAULT 1,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      last_seen_at DATETIME(3) NULL,
                      PRIMARY KEY (session_id),
                      UNIQUE KEY uk_user_device_active (user_id, device_id, active_flag),
                      KEY idx_refresh_hash (refresh_token_hash),
                      KEY idx_user (user_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static void applyV006(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_private_attachment (
                      attachment_id VARCHAR(64) NOT NULL,
                      owner_user_id BIGINT NOT NULL,
                      object_key VARCHAR(512) NOT NULL,
                      original_name VARCHAR(256) NOT NULL,
                      mime_type VARCHAR(128) NULL,
                      size_bytes BIGINT NOT NULL DEFAULT 0,
                      sha256 CHAR(64) NULL,
                      storage_backend VARCHAR(32) NOT NULL DEFAULT 'LOCAL',
                      status VARCHAR(32) NOT NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      completed_at DATETIME(3) NULL,
                      PRIMARY KEY (attachment_id),
                      KEY idx_owner_status (owner_user_id, status)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static List<String> validateForV007(Connection conn) throws SQLException {
        List<String> blockers = new ArrayList<>();
        List<String> tables = new ArrayList<>(List.of(ImLegacyMessageBackfillJob.HOT_TABLES));
        if (tableExists(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE)) {
            tables.add(ImLegacyMessageBackfillJob.ARCHIVE_TABLE);
        }
        for (String table : tables) {
            long nullSeq = scalar(conn, "SELECT COUNT(*) FROM " + table + " WHERE room_seq IS NULL");
            if (nullSeq > 0) {
                blockers.add(table + " null room_seq=" + nullSeq);
            }
            long nullSid = scalar(conn, "SELECT COUNT(*) FROM " + table + " WHERE server_msg_id IS NULL");
            if (nullSid > 0) {
                blockers.add(table + " null server_msg_id=" + nullSid);
            }
            long blankTemp = scalar(conn,
                    "SELECT COUNT(*) FROM " + table + " WHERE temp_id IS NULL OR temp_id=''");
            if (blankTemp > 0) {
                blockers.add(table + " blank temp_id=" + blankTemp);
            }
            long dupSeq = scalar(conn, """
                    SELECT COUNT(*) FROM (
                      SELECT room_id, room_seq FROM %s WHERE room_seq IS NOT NULL
                      GROUP BY room_id, room_seq HAVING COUNT(*)>1
                    ) t
                    """.formatted(table));
            if (dupSeq > 0) {
                blockers.add(table + " dup room_seq groups=" + dupSeq);
            }
        }
        return blockers;
    }

    public static void applyV007(Connection conn) throws SQLException {
        for (String table : ImLegacyMessageBackfillJob.HOT_TABLES) {
            try (Statement st = conn.createStatement()) {
                st.execute("ALTER TABLE " + table + " MODIFY COLUMN room_seq BIGINT NOT NULL");
            }
            addUniqueIndex(conn, table, "uk_room_seq", "(room_id, room_seq)");
            addUniqueIndex(conn, table, "uk_room_from_temp", "(room_id, from_uid, temp_id)");
        }
        if (tableExists(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE)) {
            try (Statement st = conn.createStatement()) {
                st.execute("ALTER TABLE " + ImLegacyMessageBackfillJob.ARCHIVE_TABLE
                        + " MODIFY COLUMN room_seq BIGINT NOT NULL");
            }
            addUniqueIndex(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE, "uk_room_message_id",
                    "(room_id, server_msg_id)");
            addUniqueIndex(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE, "uk_room_seq", "(room_id, room_seq)");
            addUniqueIndex(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE, "uk_room_from_temp",
                    "(room_id, from_uid, temp_id)");
        }
        addUniqueIndex(conn, "dev_sphere_user_room_relate", "uk_user_room", "(user_id, room_id)");
        addUniqueIndex(conn, "dev_sphere_room_group", "uk_room", "(room_id)");
    }

    private static boolean tableExists(Connection conn, String table) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema=DATABASE() AND table_name=?")) {
            ps.setString(1, table);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1) > 0;
            }
        }
    }

    private static void addColumn(Connection conn, String table, String column, String definition) throws SQLException {
        if (columnExists(conn, table, column)) {
            return;
        }
        try (Statement st = conn.createStatement()) {
            st.execute("ALTER TABLE " + table + " ADD COLUMN " + column + " " + definition);
        }
    }

    private static void addIndex(Connection conn, String table, String index, String cols) throws SQLException {
        if (indexExists(conn, table, index)) {
            return;
        }
        try (Statement st = conn.createStatement()) {
            st.execute("ALTER TABLE " + table + " ADD INDEX " + index + " " + cols);
        }
    }

    private static void addUniqueIndex(Connection conn, String table, String index, String cols) throws SQLException {
        if (indexExists(conn, table, index)) {
            return;
        }
        try (Statement st = conn.createStatement()) {
            st.execute("ALTER TABLE " + table + " ADD UNIQUE KEY " + index + " " + cols);
        }
    }

    private static boolean columnExists(Connection conn, String table, String column) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM information_schema.columns WHERE table_schema=DATABASE() AND table_name=? AND column_name=?")) {
            ps.setString(1, table);
            ps.setString(2, column);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1) > 0;
            }
        }
    }

    private static boolean indexExists(Connection conn, String table, String index) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT COUNT(*) FROM information_schema.statistics WHERE table_schema=DATABASE() AND table_name=? AND index_name=?")) {
            ps.setString(1, table);
            ps.setString(2, index);
            try (ResultSet rs = ps.executeQuery()) {
                rs.next();
                return rs.getLong(1) > 0;
            }
        }
    }

    private static long scalar(Connection conn, String sql) throws SQLException {
        try (Statement st = conn.createStatement(); ResultSet rs = st.executeQuery(sql)) {
            rs.next();
            return rs.getLong(1);
        }
    }
}
