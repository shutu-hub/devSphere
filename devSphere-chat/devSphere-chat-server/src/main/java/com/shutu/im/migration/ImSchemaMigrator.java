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
        applyV008(conn);
        applyV009(conn);
        applyV010(conn);
        applyV011(conn);
        applyV012(conn);
        applyV013(conn);
        applyV014(conn);
        applyV015(conn);
        applyV016(conn);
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

    public static void applyV008(Connection conn) throws SQLException {
        addIndex(conn, "im_event", "idx_event_created", "(created_at)");
        // SESSION_REVOKED 按 session 幂等：仅该类型生成去重键，其它事件为 NULL（允许多行）
        if (!columnExists(conn, "im_event", "session_revoke_key")) {
            try (Statement st = conn.createStatement()) {
                st.execute("""
                        ALTER TABLE im_event
                          ADD COLUMN session_revoke_key VARCHAR(160)
                            GENERATED ALWAYS AS (
                              IF(event_type = 'SESSION_REVOKED' AND reference_id IS NOT NULL,
                                 CONCAT(scope_type, ':', scope_id, ':', reference_id),
                                 NULL)
                            ) STORED
                        """);
            }
        }
        addUniqueIndex(conn, "im_event", "uk_session_revoked_dedupe", "(session_revoke_key)");
    }

    public static void applyV009(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_reception_point (
                      id BIGINT UNSIGNED NOT NULL,
                      name VARCHAR(64) NOT NULL,
                      avatar VARCHAR(512) NULL,
                      description VARCHAR(512) NULL,
                      status VARCHAR(16) NOT NULL DEFAULT 'OPEN',
                      timezone VARCHAR(64) NOT NULL DEFAULT 'UTC',
                      queue_limit INT NOT NULL DEFAULT 100,
                      agent_concurrency_limit INT NOT NULL DEFAULT 5,
                      welcome_message VARCHAR(1024) NULL,
                      allowed_message_kinds VARCHAR(128) NOT NULL DEFAULT 'TEXT,IMAGE,FILE,CODE',
                      allow_attachments TINYINT(1) NOT NULL DEFAULT 1,
                      config_version BIGINT NOT NULL DEFAULT 1,
                      created_by BIGINT NOT NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      KEY idx_point_status_updated (status, updated_at)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_reception_agent (
                      id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
                      reception_point_id BIGINT UNSIGNED NOT NULL,
                      user_id BIGINT NOT NULL,
                      role VARCHAR(16) NOT NULL DEFAULT 'AGENT',
                      status VARCHAR(16) NOT NULL DEFAULT 'OFFLINE',
                      capacity INT NOT NULL DEFAULT 5,
                      active_assignments INT NOT NULL DEFAULT 0,
                      authorization_status VARCHAR(16) NOT NULL DEFAULT 'ACTIVE',
                      state_version BIGINT NOT NULL DEFAULT 1,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      UNIQUE KEY uk_point_user (reception_point_id, user_id),
                      KEY idx_agent_user (user_id, authorization_status),
                      KEY idx_agent_point_status (reception_point_id, status, authorization_status)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_reception_session (
                      session_id BIGINT UNSIGNED NOT NULL,
                      reception_point_id BIGINT UNSIGNED NOT NULL,
                      visitor_user_id BIGINT NOT NULL,
                      room_id BIGINT UNSIGNED NOT NULL,
                      status VARCHAR(16) NOT NULL,
                      priority INT NOT NULL DEFAULT 0,
                      assigned_agent_id BIGINT NULL,
                      state_version BIGINT NOT NULL DEFAULT 1,
                      subject VARCHAR(256) NULL,
                      metadata_json JSON NULL,
                      queue_entered_at DATETIME(3) NULL,
                      assigned_at DATETIME(3) NULL,
                      last_activity_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      closed_at DATETIME(3) NULL,
                      expire_at DATETIME(3) NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (session_id),
                      UNIQUE KEY uk_room (room_id),
                      KEY idx_visitor_created (visitor_user_id, created_at),
                      KEY idx_queue (reception_point_id, status, priority, created_at, session_id),
                      KEY idx_agent_live (assigned_agent_id, status),
                      KEY idx_point_closed (reception_point_id, closed_at)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_reception_session_active (
                      reception_point_id BIGINT UNSIGNED NOT NULL,
                      visitor_user_id BIGINT NOT NULL,
                      session_id BIGINT UNSIGNED NOT NULL,
                      PRIMARY KEY (reception_point_id, visitor_user_id),
                      UNIQUE KEY uk_active_session (session_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_reception_audit (
                      id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
                      session_id BIGINT UNSIGNED NULL,
                      reception_point_id BIGINT UNSIGNED NOT NULL,
                      actor_user_id BIGINT NOT NULL,
                      action VARCHAR(64) NOT NULL,
                      from_status VARCHAR(16) NULL,
                      to_status VARCHAR(16) NULL,
                      reason VARCHAR(512) NULL,
                      request_id VARCHAR(64) NULL,
                      client_mutation_id VARCHAR(64) NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      KEY idx_audit_session (session_id, id),
                      KEY idx_audit_point (reception_point_id, created_at)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static void applyV010(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_call_session (
                      call_id BIGINT UNSIGNED NOT NULL,
                      scope_type VARCHAR(8) NOT NULL,
                      room_id BIGINT UNSIGNED NOT NULL,
                      group_id BIGINT UNSIGNED NULL,
                      initiator_user_id BIGINT NOT NULL,
                      callee_user_id BIGINT NULL,
                      call_type VARCHAR(8) NOT NULL,
                      status VARCHAR(16) NOT NULL,
                      end_reason VARCHAR(16) NULL,
                      ended_by_user_id BIGINT NULL,
                      started_at DATETIME(3) NOT NULL,
                      answered_at DATETIME(3) NULL,
                      ended_at DATETIME(3) NULL,
                      duration_seconds INT NULL,
                      participant_count INT NOT NULL DEFAULT 0,
                      last_signal_at DATETIME(3) NOT NULL,
                      state_version BIGINT NOT NULL DEFAULT 1,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (call_id),
                      KEY idx_pair_live (scope_type, callee_user_id, status),
                      KEY idx_group_live (group_id, status),
                      KEY idx_initiator (initiator_user_id, started_at),
                      KEY idx_reap (status, last_signal_at)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_call_participant (
                      call_id BIGINT UNSIGNED NOT NULL,
                      user_id BIGINT NOT NULL,
                      role VARCHAR(16) NOT NULL,
                      state VARCHAR(16) NOT NULL,
                      device_id VARCHAR(64) NULL,
                      joined_at DATETIME(3) NULL,
                      left_at DATETIME(3) NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (call_id, user_id),
                      KEY idx_participant_user (user_id, call_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_call_active (
                      user_id BIGINT NOT NULL,
                      call_id BIGINT UNSIGNED NOT NULL,
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (user_id),
                      KEY idx_active_call (call_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static void applyV011(Connection conn) throws SQLException {
        List<String> tables = new ArrayList<>(List.of(ImLegacyMessageBackfillJob.HOT_TABLES));
        if (tableExists(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE)) {
            tables.add(ImLegacyMessageBackfillJob.ARCHIVE_TABLE);
        }
        for (String table : tables) {
            addColumn(conn, table, "forwarded_from_message_id", "BIGINT NULL");
            addColumn(conn, table, "forwarded_from_room_id", "BIGINT NULL");
            addIndex(conn, table, "idx_forwarded_from", "(forwarded_from_room_id, forwarded_from_message_id)");
        }
    }

    public static void applyV012(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_message_deletion (
                      user_id BIGINT NOT NULL,
                      message_id BIGINT NOT NULL,
                      room_id BIGINT NOT NULL,
                      deleted_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (user_id, message_id),
                      KEY idx_deletion_room (room_id, user_id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static void applyV013(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_message_favorite (
                      id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
                      user_id BIGINT NOT NULL,
                      room_id BIGINT NOT NULL,
                      message_id BIGINT NOT NULL,
                      source_kind VARCHAR(32) NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      UNIQUE KEY uk_user_message (user_id, message_id),
                      KEY idx_user_created (user_id, created_at, id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static void applyV014(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_message_translation (
                      message_id BIGINT NOT NULL,
                      target_language VARCHAR(16) NOT NULL,
                      provider VARCHAR(32) NOT NULL,
                      provider_version VARCHAR(32) NOT NULL,
                      content_hash CHAR(64) NOT NULL,
                      source_language VARCHAR(16) NULL,
                      translated_text TEXT NOT NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (message_id, target_language, provider, provider_version, content_hash),
                      KEY idx_translation_created (created_at)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static void applyV015(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_message_reminder (
                      reminder_id BIGINT UNSIGNED NOT NULL,
                      user_id BIGINT NOT NULL,
                      room_id BIGINT NOT NULL,
                      message_id BIGINT NOT NULL,
                      remind_at DATETIME(3) NOT NULL,
                      status VARCHAR(16) NOT NULL DEFAULT 'PENDING',
                      fired_at DATETIME(3) NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (reminder_id),
                      UNIQUE KEY uk_user_message_at (user_id, message_id, remind_at),
                      KEY idx_due (status, remind_at),
                      KEY idx_user_status (user_id, status, remind_at)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
        }
    }

    public static void applyV016(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_contact_tag (
                      id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
                      user_id BIGINT NOT NULL,
                      name VARCHAR(32) NOT NULL,
                      color VARCHAR(16) NULL,
                      sys_key VARCHAR(32) NULL,
                      sort_order INT NOT NULL DEFAULT 0,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      updated_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (id),
                      UNIQUE KEY uk_user_name (user_id, name),
                      UNIQUE KEY uk_user_sys (user_id, sys_key),
                      KEY idx_user_sort (user_id, sort_order, id)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci
                    """);
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_contact_tag_rel (
                      user_id BIGINT NOT NULL,
                      tag_id BIGINT UNSIGNED NOT NULL,
                      contact_user_id BIGINT NOT NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      PRIMARY KEY (user_id, tag_id, contact_user_id),
                      KEY idx_contact (user_id, contact_user_id)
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
        }
        // 跨热分表 UNION：同一房间若误落在多个物理表且 room_seq 相同，必须阻断
        long crossHotDupSeq = scalar(conn, """
                SELECT COUNT(*) FROM (
                  SELECT room_id, room_seq FROM (
                    SELECT room_id, room_seq FROM dev_sphere_message_0 WHERE room_seq IS NOT NULL
                    UNION ALL SELECT room_id, room_seq FROM dev_sphere_message_1 WHERE room_seq IS NOT NULL
                    UNION ALL SELECT room_id, room_seq FROM dev_sphere_message_2 WHERE room_seq IS NOT NULL
                  ) x
                  GROUP BY room_id, room_seq HAVING COUNT(*) > 1
                ) t
                """);
        if (crossHotDupSeq > 0) {
            blockers.add("cross-hot-shard dup room_seq groups=" + crossHotDupSeq);
        }
        if (tableExists(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE)) {
            long archiveDupSeq = scalar(conn, """
                    SELECT COUNT(*) FROM (
                      SELECT room_id, room_seq FROM dev_sphere_message_archive
                      WHERE room_seq IS NOT NULL
                      GROUP BY room_id, room_seq HAVING COUNT(*) > 1
                    ) t
                    """);
            if (archiveDupSeq > 0) {
                blockers.add(ImLegacyMessageBackfillJob.ARCHIVE_TABLE + " dup room_seq groups=" + archiveDupSeq);
            }
        }
        StringBuilder tempUnion = new StringBuilder("""
                SELECT room_id, from_uid, temp_id FROM dev_sphere_message_0
                  WHERE temp_id IS NOT NULL AND temp_id <> ''
                UNION ALL SELECT room_id, from_uid, temp_id FROM dev_sphere_message_1
                  WHERE temp_id IS NOT NULL AND temp_id <> ''
                UNION ALL SELECT room_id, from_uid, temp_id FROM dev_sphere_message_2
                  WHERE temp_id IS NOT NULL AND temp_id <> ''
                """);
        if (tableExists(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE)) {
            tempUnion.append("""
                    UNION ALL SELECT room_id, from_uid, temp_id FROM dev_sphere_message_archive
                      WHERE temp_id IS NOT NULL AND temp_id <> ''
                    """);
        }
        long crossTempDup = scalar(conn, """
                SELECT COUNT(*) FROM (
                  SELECT room_id, from_uid, temp_id FROM (
                    %s
                  ) x
                  GROUP BY room_id, from_uid, temp_id HAVING COUNT(*) > 1
                ) t
                """.formatted(tempUnion));
        if (crossTempDup > 0) {
            blockers.add("cross-table dup temp_id groups=" + crossTempDup);
        }
        return blockers;
    }

    public static void applyV007(Connection conn) throws SQLException {
        for (String table : ImLegacyMessageBackfillJob.HOT_TABLES) {
            try (Statement st = conn.createStatement()) {
                // 先 NOT NULL，再 UNIQUE，避免多个 NULL 绕过唯一约束
                st.execute("ALTER TABLE " + table
                        + " MODIFY COLUMN room_seq BIGINT NOT NULL,"
                        + " MODIFY COLUMN server_msg_id BIGINT NOT NULL,"
                        + " MODIFY COLUMN temp_id VARCHAR(64) NOT NULL");
            }
            addUniqueIndex(conn, table, "uk_room_seq", "(room_id, room_seq)");
            addUniqueIndex(conn, table, "uk_room_from_temp", "(room_id, from_uid, temp_id)");
        }
        if (tableExists(conn, ImLegacyMessageBackfillJob.ARCHIVE_TABLE)) {
            try (Statement st = conn.createStatement()) {
                st.execute("ALTER TABLE " + ImLegacyMessageBackfillJob.ARCHIVE_TABLE
                        + " MODIFY COLUMN room_seq BIGINT NOT NULL,"
                        + " MODIFY COLUMN server_msg_id BIGINT NOT NULL,"
                        + " MODIFY COLUMN temp_id VARCHAR(64) NOT NULL");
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
