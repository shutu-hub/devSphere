package com.shutu.im.migration;

import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.testcontainers.containers.MySQLContainer;
import org.testcontainers.junit.jupiter.Container;
import org.testcontainers.junit.jupiter.Testcontainers;

import java.nio.file.Files;
import java.nio.file.Path;
import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.ResultSet;
import java.sql.Statement;
import java.util.List;
import java.util.Properties;

import static org.junit.jupiter.api.Assertions.*;

/**
 * 隔离 MySQL：迁移 + 回填场景（含跨分表同 id、缺失 server_msg_id、热冷合并、阻断、续跑）。
 */
@Testcontainers(disabledWithoutDocker = true)
class ImMigrationBackfillIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_phase1")
            .withUsername("im")
            .withPassword("im-test-pass");

    @BeforeEach
    void resetSchema() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
                    "im_legacy_msg_map", "im_backfill_progress", "im_message_attachment", "im_event",
                    "im_command", "im_user_state", "im_desktop_session", "im_private_attachment",
                    "dev_sphere_message_0", "dev_sphere_message_1", "dev_sphere_message_2",
                    "dev_sphere_message_archive", "dev_sphere_user_room_relate", "dev_sphere_user_friend_relate",
                    "dev_sphere_room_friend", "dev_sphere_room_group", "dev_sphere_notice_message",
                    "dev_sphere_room")) {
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
    void migrateBackfillReplayAndBlockAmbiguousReference() throws Exception {
        Path reportDir = Files.createTempDirectory("im-backfill-it");
        try (Connection conn = open()) {
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);

            // room 101 -> shard 101%3=2 ; room 102 -> shard 0
            try (Statement st = conn.createStatement()) {
                st.execute("INSERT INTO dev_sphere_room(id,type,last_msg_id) VALUES (101,2,10),(102,2,NULL)");
                // same auto-increment id=10 on two physical shards (不同房间)
                st.execute("""
                        INSERT INTO dev_sphere_message_2
                        (id, server_msg_id, temp_id, room_id, from_uid, content, create_time)
                        VALUES (10, NULL, 'c1', 101, 1, 'hot-a', '2026-01-01 00:00:01.000')
                        """);
                st.execute("""
                        INSERT INTO dev_sphere_message_0
                        (id, server_msg_id, temp_id, room_id, from_uid, content, create_time)
                        VALUES (10, 5001, 'c2', 102, 2, 'other-shard', '2026-01-01 00:00:01.000')
                        """);
                // archive older message for room 101, same-time stable order with hot
                st.execute("""
                        INSERT INTO dev_sphere_message_archive
                        (id, server_msg_id, temp_id, room_id, from_uid, content, create_time)
                        VALUES (9, 4001, 'c0', 101, 1, 'cold', '2026-01-01 00:00:00.000')
                        """);
                // duplicate client message id in room 101 -> should block when inserted for negative path later
                st.execute("""
                        INSERT INTO dev_sphere_user_room_relate(user_id, room_id, latest_read_msg_id, min_msg_id)
                        VALUES (1, 101, 10, 9)
                        """);
            }

            ImLegacyMessageBackfillJob dry = new ImLegacyMessageBackfillJob(
                    MYSQL.getJdbcUrl(), MYSQL.getUsername(), MYSQL.getPassword(),
                    ImLegacyMessageBackfillJob.Mode.DRY_RUN, 10, null, reportDir, 900000L);
            assertEquals(0, dry.run());

            ImLegacyMessageBackfillJob exec = new ImLegacyMessageBackfillJob(
                    MYSQL.getJdbcUrl(), MYSQL.getUsername(), MYSQL.getPassword(),
                    ImLegacyMessageBackfillJob.Mode.EXECUTE, 10, null, reportDir, 900000L);
            assertEquals(0, exec.run());

            try (Statement st = conn.createStatement();
                 ResultSet rs = st.executeQuery(
                         "SELECT room_seq, server_msg_id FROM dev_sphere_message_2 WHERE room_id=101 AND id=10")) {
                assertTrue(rs.next());
                assertEquals(2L, rs.getLong("room_seq")); // archive first => seq1, hot => seq2
                assertNotNull(rs.getObject("server_msg_id"));
            }
            try (Statement st = conn.createStatement();
                 ResultSet rs = st.executeQuery("SELECT last_message_seq FROM dev_sphere_room WHERE id=101")) {
                assertTrue(rs.next());
                assertEquals(2L, rs.getLong(1));
            }
            try (Statement st = conn.createStatement();
                 ResultSet rs = st.executeQuery(
                         "SELECT read_seq, min_visible_seq FROM dev_sphere_user_room_relate WHERE room_id=101")) {
                assertTrue(rs.next());
                assertEquals(2L, rs.getLong("read_seq"));
                assertEquals(1L, rs.getLong("min_visible_seq"));
            }

            // 重复执行不得重编号
            long seqBefore;
            try (Statement st = conn.createStatement();
                 ResultSet rs = st.executeQuery(
                         "SELECT room_seq FROM dev_sphere_message_2 WHERE room_id=101 AND id=10")) {
                rs.next();
                seqBefore = rs.getLong(1);
            }
            assertEquals(0, exec.run());
            try (Statement st = conn.createStatement();
                 ResultSet rs = st.executeQuery(
                         "SELECT room_seq FROM dev_sphere_message_2 WHERE room_id=101 AND id=10")) {
                rs.next();
                assertEquals(seqBefore, rs.getLong(1));
            }

            ImSchemaMigrator.applyV007(conn);

            // 空房间清空边界：sentinel min_msg_id 必须阻断
            try (Statement st = conn.createStatement()) {
                st.execute("INSERT INTO dev_sphere_room(id,type) VALUES (201,2)");
                st.execute("""
                        INSERT INTO dev_sphere_user_room_relate(user_id, room_id, min_msg_id)
                        VALUES (9, 201, 9223372036854775807)
                        """);
            }
            ImLegacyMessageBackfillJob blocked = new ImLegacyMessageBackfillJob(
                    MYSQL.getJdbcUrl(), MYSQL.getUsername(), MYSQL.getPassword(),
                    ImLegacyMessageBackfillJob.Mode.EXECUTE, 10, 102L, reportDir.resolve("block"), 910000L);
            // resume after 102 => only process 201+
            assertEquals(3, blocked.run());
        }
    }

    @Test
    void duplicateClientMessageIdBlocks() throws Exception {
        Path reportDir = Files.createTempDirectory("im-backfill-dup");
        try (Connection conn = open()) {
            // fresh schema in same container - use dedicated room only
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            try (Statement st = conn.createStatement()) {
                st.execute("INSERT INTO dev_sphere_room(id,type) VALUES (301,2)");
                st.execute("""
                        INSERT INTO dev_sphere_message_0
                        (id, server_msg_id, temp_id, room_id, from_uid, content, create_time)
                        VALUES
                        (1, 1, 'same-temp', 301, 7, 'a', '2026-02-01 00:00:01.000'),
                        (2, 2, 'same-temp', 301, 7, 'b', '2026-02-01 00:00:02.000')
                        """);
            }
            ImLegacyMessageBackfillJob job = new ImLegacyMessageBackfillJob(
                    MYSQL.getJdbcUrl(), MYSQL.getUsername(), MYSQL.getPassword(),
                    ImLegacyMessageBackfillJob.Mode.EXECUTE, 10, 300L, reportDir, 920000L);
            assertEquals(3, job.run());
        }
    }

    @Test
    void v007RefusesWhenNullSeqRemain() throws Exception {
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            st.execute("""
                    INSERT INTO dev_sphere_message_1(id,server_msg_id,temp_id,room_id,from_uid,content)
                    VALUES (1,1,'t',1,1,'x')
                    """);
            var blockers = ImSchemaMigrator.validateForV007(conn);
            assertFalse(blockers.isEmpty());
            assertThrows(Exception.class, () -> ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, true));
        }
    }
}
