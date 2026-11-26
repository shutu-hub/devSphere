package com.shutu.im.migration;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.ResultSet;
import java.sql.Statement;
import java.util.Properties;

import org.apache.shardingsphere.driver.api.yaml.YamlShardingSphereDataSourceFactory;

import javax.sql.DataSource;

/**
 * 不依赖 Testcontainers 的隔离验证入口（Docker CLI 起的 MySQL）。
 * <pre>
 * java ... ImIsolationVerifyMain jdbc:mysql://127.0.0.1:3310/im_phase1 im im-test-pass
 * </pre>
 * 退出码 0=通过。
 */
public final class ImIsolationVerifyMain {

    public static void main(String[] args) throws Exception {
        if (args.length < 3) {
            System.err.println("Usage: ImIsolationVerifyMain <jdbcUrl> <user> <password>");
            System.exit(2);
        }
        String jdbc = args[0];
        String user = args[1];
        String password = args[2];
        Path report = Path.of("tmp/im-isolation-verify");
        Files.createDirectories(report);

        try (Connection conn = open(jdbc, user, password)) {
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            try (Statement st = conn.createStatement()) {
                st.execute("INSERT INTO dev_sphere_room(id,type,last_msg_id) VALUES (101,2,10),(102,2,NULL),(3,2,NULL)");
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
                st.execute("""
                        INSERT INTO dev_sphere_message_archive
                        (id, server_msg_id, temp_id, room_id, from_uid, content, create_time)
                        VALUES (9, 4001, 'c0', 101, 1, 'cold', '2026-01-01 00:00:00.000')
                        """);
                st.execute("""
                        INSERT INTO dev_sphere_user_room_relate(user_id, room_id, latest_read_msg_id, min_msg_id)
                        VALUES (1, 101, 10, 9)
                        """);
            }

            ImLegacyMessageBackfillJob dry = new ImLegacyMessageBackfillJob(
                    jdbc, user, password, ImLegacyMessageBackfillJob.Mode.DRY_RUN, 10, null, report, 900000L);
            int dryCode = dry.run();
            if (dryCode != 0) {
                fail("dry-run exit=" + dryCode);
            }
            ImLegacyMessageBackfillJob exec = new ImLegacyMessageBackfillJob(
                    jdbc, user, password, ImLegacyMessageBackfillJob.Mode.EXECUTE, 10, null, report, 900000L);
            if (exec.run() != 0) {
                fail("execute exit != 0");
            }
            if (exec.run() != 0) {
                fail("replay execute exit != 0");
            }

            try (Statement st = conn.createStatement();
                 ResultSet rs = st.executeQuery(
                         "SELECT room_seq, server_msg_id FROM dev_sphere_message_2 WHERE room_id=101 AND id=10")) {
                rs.next();
                if (rs.getLong("room_seq") != 2L) {
                    fail("expected room_seq=2");
                }
                if (rs.getObject("server_msg_id") == null) {
                    fail("server_msg_id still null");
                }
            }

            // duplicate temp should block (must run while room_seq still nullable, before V007)
            try (Statement st = conn.createStatement()) {
                st.execute("INSERT INTO dev_sphere_room(id,type) VALUES (301,2)");
                st.execute("""
                        INSERT INTO dev_sphere_message_0
                        (id, server_msg_id, temp_id, room_id, from_uid, content, create_time)
                        VALUES
                        (21, 21, 'same-temp', 301, 7, 'a', '2026-02-01 00:00:01.000'),
                        (22, 22, 'same-temp', 301, 7, 'b', '2026-02-01 00:00:02.000')
                        """);
            }
            ImLegacyMessageBackfillJob dup = new ImLegacyMessageBackfillJob(
                    jdbc, user, password, ImLegacyMessageBackfillJob.Mode.EXECUTE, 10, 300L,
                    report.resolve("dup"), 930000L);
            if (dup.run() != 3) {
                fail("duplicate temp expected exit 3");
            }

            // remove blocked room so V007 completeness checks pass
            try (Statement st = conn.createStatement()) {
                st.execute("DELETE FROM dev_sphere_message_0 WHERE room_id=301");
                st.execute("DELETE FROM dev_sphere_room WHERE id=301");
                st.execute("DELETE FROM im_backfill_progress WHERE room_id=301");
            }

            ImSchemaMigrator.applyV007(conn);

            // sharding transaction
            String yaml = """
                    mode:
                      type: Standalone
                      repository:
                        type: JDBC
                    dataSources:
                      ds0:
                        dataSourceClassName: com.alibaba.druid.pool.DruidDataSource
                        driverClassName: com.mysql.cj.jdbc.Driver
                        url: %s
                        username: %s
                        password: %s
                    rules:
                      - !SHARDING
                        tables:
                          dev_sphere_message:
                            actualDataNodes: ds0.dev_sphere_message_$->{0..2}
                            tableStrategy:
                              standard:
                                shardingColumn: room_id
                                shardingAlgorithmName: message-room-id-inline
                        shardingAlgorithms:
                          message-room-id-inline:
                            type: INLINE
                            props:
                              algorithm-expression: dev_sphere_message_$->{room_id %% 3}
                      - !SINGLE
                        tables:
                          - ds0.*
                    props:
                      sql-show: false
                    """.formatted(jdbc, user, password);
            DataSource ds = YamlShardingSphereDataSourceFactory.createDataSource(
                    yaml.getBytes(StandardCharsets.UTF_8));
            try (Connection c = ds.getConnection()) {
                c.setAutoCommit(false);
                try (Statement st = c.createStatement()) {
                    st.execute("""
                            INSERT INTO dev_sphere_message
                            (server_msg_id, temp_id, room_id, from_uid, content, room_seq, message_version)
                            VALUES (7001, 't-shard', 3, 1, 'hello', 1, 1)
                            """);
                    st.execute("""
                            INSERT INTO im_event
                            (event_id, scope_type, scope_id, event_seq, event_type, publish_status)
                            VALUES (8001, 'ROOM', 3, 1, 'MESSAGE_CREATED', 'PENDING')
                            """);
                    st.execute("UPDATE dev_sphere_room SET last_message_seq=1, last_event_seq=1 WHERE id=3");
                    c.commit();
                }
            }
            try (Statement st = conn.createStatement();
                 ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM dev_sphere_message_0 WHERE server_msg_id=7001")) {
                rs.next();
                if (rs.getLong(1) != 1L) {
                    fail("shard routing failed");
                }
            }
            try (Connection c = ds.getConnection()) {
                c.setAutoCommit(false);
                try (Statement st = c.createStatement()) {
                    st.execute("""
                            INSERT INTO im_event
                            (event_id, scope_type, scope_id, event_seq, event_type, publish_status)
                            VALUES (8002, 'ROOM', 3, 2, 'MESSAGE_CREATED', 'PENDING')
                            """);
                    c.rollback();
                }
            }
            try (Statement st = conn.createStatement();
                 ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM im_event WHERE event_id=8002")) {
                rs.next();
                if (rs.getLong(1) != 0L) {
                    fail("rollback failed");
                }
            }
        }

        System.out.println("ISOLATION VERIFY PASSED");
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
        System.err.println("FAIL: " + msg);
        System.exit(1);
    }
}
