package com.shutu.im.migration;

import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.SQLException;
import java.sql.Statement;
import java.util.List;
import java.util.Properties;

/**
 * Docker CLI 隔离库验证 V005 活跃会话唯一性与 V007 跨分表校验（不依赖 Testcontainers）。
 * <pre>
 * java ... ImSchemaConstraintVerifyMain jdbc:mysql://127.0.0.1:3311/im_constraint im im-test-pass
 * </pre>
 */
public final class ImSchemaConstraintVerifyMain {

    public static void main(String[] args) throws Exception {
        if (args.length < 3) {
            System.err.println("Usage: ImSchemaConstraintVerifyMain <jdbcUrl> <user> <password>");
            System.exit(2);
        }
        try (Connection conn = open(args[0], args[1], args[2])) {
            reset(conn);
            verifyDesktopSession(conn);
            reset(conn);
            verifyCrossShardDupBlocked(conn);
            reset(conn);
            verifyArchiveNullServerMsgIdBlocked(conn);
            System.out.println("SCHEMA CONSTRAINT VERIFY PASSED");
        } catch (Exception e) {
            e.printStackTrace(System.err);
            System.err.println("SCHEMA CONSTRAINT VERIFY FAILED: " + e.getMessage());
            System.exit(1);
        }
    }

    private static void verifyDesktopSession(Connection conn) throws Exception {
        ImSchemaMigrator.applyV005(conn);
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at)
                    VALUES (
                      's1', 1, 'device-a', REPEAT('a',64), REPEAT('b',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY))
                    """);
            st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at)
                    VALUES (
                      's2', 1, 'device-b', REPEAT('c',64), REPEAT('d',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY))
                    """);
            try {
                st.execute("""
                        INSERT INTO im_desktop_session(
                          session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                          access_expires_at, refresh_expires_at)
                        VALUES (
                          's3', 1, 'device-a', REPEAT('e',64), REPEAT('f',64),
                          NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY))
                        """);
                fail("expected duplicate active session to fail");
            } catch (SQLException expected) {
                // ok
            }
            st.execute("UPDATE im_desktop_session SET revoked_at=NOW(3) WHERE session_id='s1'");
            st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at)
                    VALUES (
                      's4', 1, 'device-a', REPEAT('g',64), REPEAT('h',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY))
                    """);
            st.execute("""
                    INSERT INTO im_desktop_session(
                      session_id, user_id, device_id, access_token_hash, refresh_token_hash,
                      access_expires_at, refresh_expires_at, revoked_at)
                    VALUES (
                      's5', 1, 'device-a', REPEAT('i',64), REPEAT('j',64),
                      NOW(3), DATE_ADD(NOW(3), INTERVAL 7 DAY), NOW(3))
                    """);
        }
        System.out.println("OK desktop multi-device / revoke-relogin");
    }

    private static void verifyCrossShardDupBlocked(Connection conn) throws Exception {
        ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
        try (Statement st = conn.createStatement()) {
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
        }
        List<String> blockers = ImSchemaMigrator.validateForV007(conn);
        if (blockers.stream().noneMatch(b -> b.contains("cross-hot-shard dup room_seq"))) {
            fail("expected cross-hot-shard blocker, got " + blockers);
        }
        try {
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, true);
            fail("expected V007 blocked");
        } catch (SQLException expected) {
            if (!expected.getMessage().contains("V007 blocked")) {
                throw expected;
            }
        }
        System.out.println("OK cross-shard room_seq blocked");
    }

    private static void verifyArchiveNullServerMsgIdBlocked(Connection conn) throws Exception {
        ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
        try (Statement st = conn.createStatement()) {
            st.execute("""
                    INSERT INTO dev_sphere_message_archive
                    (id, server_msg_id, temp_id, room_id, from_uid, content, room_seq, create_time)
                    VALUES (1, NULL, 't-arch', 11, 1, 'cold', 1, '2025-01-01 00:00:00.000')
                    """);
        }
        List<String> blockers = ImSchemaMigrator.validateForV007(conn);
        if (blockers.stream().noneMatch(b -> b.contains("null server_msg_id"))) {
            fail("expected null server_msg_id blocker, got " + blockers);
        }
        try (Statement st = conn.createStatement()) {
            st.execute("UPDATE dev_sphere_message_archive SET server_msg_id=9001 WHERE id=1");
        }
        if (!ImSchemaMigrator.validateForV007(conn).isEmpty()) {
            fail("expected clean validate after fix: " + ImSchemaMigrator.validateForV007(conn));
        }
        ImSchemaMigrator.applyV007(conn);
        try (Statement st = conn.createStatement()) {
            try {
                st.execute("""
                        INSERT INTO dev_sphere_message_archive
                        (id, server_msg_id, temp_id, room_id, from_uid, content, room_seq, create_time)
                        VALUES (2, NULL, 't-arch-2', 11, 1, 'cold2', 2, '2025-01-01 00:00:01.000')
                        """);
                fail("expected NOT NULL on server_msg_id");
            } catch (SQLException expected) {
                // ok
            }
        }
        System.out.println("OK archive server_msg_id NOT NULL");
    }

    private static void reset(Connection conn) throws SQLException {
        try (Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
                    "im_desktop_session",
                    "dev_sphere_message_0", "dev_sphere_message_1", "dev_sphere_message_2",
                    "dev_sphere_message_archive", "dev_sphere_user_room_relate", "dev_sphere_room_group",
                    "dev_sphere_room", "im_event", "im_command", "im_user_state",
                    "im_message_attachment", "im_private_attachment",
                    "im_legacy_msg_map", "im_backfill_progress", "dev_sphere_user_friend_relate",
                    "dev_sphere_room_friend", "dev_sphere_notice_message")) {
                st.execute("DROP TABLE IF EXISTS " + table);
            }
            st.execute("SET FOREIGN_KEY_CHECKS=1");
        }
    }

    private static Connection open(String jdbc, String user, String password) throws Exception {
        Properties props = new Properties();
        props.setProperty("user", user);
        props.setProperty("password", password);
        props.setProperty("useSSL", "false");
        props.setProperty("allowPublicKeyRetrieval", "true");
        return DriverManager.getConnection(jdbc, props);
    }

    private static void fail(String msg) {
        throw new IllegalStateException(msg);
    }
}
