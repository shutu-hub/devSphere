package com.shutu.im.migration;

import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.testcontainers.containers.MySQLContainer;
import org.testcontainers.junit.jupiter.Container;
import org.testcontainers.junit.jupiter.Testcontainers;

import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.SQLException;
import java.sql.Statement;
import java.util.List;
import java.util.Properties;

import static org.junit.jupiter.api.Assertions.*;

/**
 * V005 活跃会话唯一性、V007 跨分表序号冲突与 NOT NULL 前置约束。
 */
@Testcontainers(disabledWithoutDocker = true)
class ImSchemaConstraintIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_constraint")
            .withUsername("im")
            .withPassword("im-test-pass");

    @BeforeEach
    void resetSchema() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
                    "im_desktop_session",
                    "dev_sphere_message_0", "dev_sphere_message_1", "dev_sphere_message_2",
                    "dev_sphere_message_archive", "dev_sphere_user_room_relate", "dev_sphere_room_group",
                    "dev_sphere_room", "im_event", "im_command", "im_user_state",
                    "im_message_attachment", "im_private_attachment",
                    "im_legacy_msg_map", "im_backfill_progress")) {
                st.execute("DROP TABLE IF EXISTS " + table);
            }
            st.execute("SET FOREIGN_KEY_CHECKS=1");
        }
    }

    private Connection open() throws Exception {
        Properties props = new Properties();
        props.setProperty("user", MYSQL.getUsername());
        props.setProperty("password", MYSQL.getPassword());
        props.setProperty("useSSL", "false");
        props.setProperty("allowPublicKeyRetrieval", "true");
        return DriverManager.getConnection(MYSQL.getJdbcUrl(), props);
    }

    @Test
    void desktopSessionEnforcesOneActivePerUserDevice() throws Exception {
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            ImSchemaMigrator.applyV005(conn);

            st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at)
                    VALUES (
                      's1', 1, 'device-a', REPEAT('a',64), REPEAT('b',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY))
                    """);

            // 同用户另一设备：允许
            st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at)
                    VALUES (
                      's2', 1, 'device-b', REPEAT('c',64), REPEAT('d',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY))
                    """);

            // 同用户同设备再插活跃：必须失败
            SQLException dup = assertThrows(SQLException.class, () -> st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at)
                    VALUES (
                      's3', 1, 'device-a', REPEAT('e',64), REPEAT('f',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY))
                    """));
            assertTrue(dup.getMessage().toLowerCase().contains("duplicate")
                    || dup.getErrorCode() == 1062);

            // 撤销后同设备可重新登录
            st.execute("UPDATE im_desktop_session SET revoked_at=NOW(3) WHERE session_id='s1'");
            st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at)
                    VALUES (
                      's4', 1, 'device-a', REPEAT('g',64), REPEAT('h',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY))
                    """);

            // 历史撤销行可多条（active_flag 均为 NULL）
            st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at, revoked_at)
                    VALUES (
                      's5', 1, 'device-a', REPEAT('i',64), REPEAT('j',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY), NOW(3))
                    """);
        }
    }

    @Test
    void v007BlocksCrossShardDuplicateRoomSeq() throws Exception {
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            // 故意把同一 room 的相同 room_seq 写进不同热分表
            st.execute("""
                    INSERT INTO dev_sphere_message_0
                    (id, server_msg_id, temp_id, room_id, from_uid, content, room_seq, create_time)
                    VALUES (1, 1001, 't-a', 99, 1, 'a', 7, '2026-03-01 00:00:01.000')
                    """);
            st.execute("""
                    INSERT INTO dev_sphere_message_1
                    (id, server_msg_id, temp_id, room_id, from_uid, content, room_seq, create_time)
                    VALUES (2, 1002, 't-b', 99, 2, 'b', 7, '2026-03-01 00:00:02.000')
                    """);

            List<String> blockers = ImSchemaMigrator.validateForV007(conn);
            assertTrue(blockers.stream().anyMatch(b -> b.contains("cross-hot-shard dup room_seq")),
                    () -> "expected cross-hot blocker, got " + blockers);
            SQLException blocked = assertThrows(SQLException.class,
                    () -> ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, true));
            assertTrue(blocked.getMessage().contains("V007 blocked"));
        }
    }

    @Test
    void v007BlocksNullServerMsgIdOnArchiveAndRequiresNotNullBeforeUnique() throws Exception {
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            st.execute("""
                    INSERT INTO dev_sphere_message_archive
                    (id, server_msg_id, temp_id, room_id, from_uid, content, room_seq, create_time)
                    VALUES (1, NULL, 't-arch', 11, 1, 'cold', 1, '2025-01-01 00:00:00.000')
                    """);
            List<String> blockers = ImSchemaMigrator.validateForV007(conn);
            assertTrue(blockers.stream().anyMatch(b -> b.contains("null server_msg_id")),
                    () -> "expected null server_msg_id blocker, got " + blockers);

            st.execute("UPDATE dev_sphere_message_archive SET server_msg_id=9001 WHERE id=1");
            // 热表也补一条合法行，避免其它空表外的阻断；空表无 null 不算 bad
            assertTrue(ImSchemaMigrator.validateForV007(conn).isEmpty());

            ImSchemaMigrator.applyV007(conn);
            // NOT NULL 生效后再插 NULL 必须失败
            SQLException nullSid = assertThrows(SQLException.class, () -> st.execute("""
                    INSERT INTO dev_sphere_message_archive
                    (id, server_msg_id, temp_id, room_id, from_uid, content, room_seq, create_time)
                    VALUES (2, NULL, 't-arch-2', 11, 1, 'cold2', 2, '2025-01-01 00:00:01.000')
                    """));
            assertNotNull(nullSid.getMessage());
        }
    }
}
