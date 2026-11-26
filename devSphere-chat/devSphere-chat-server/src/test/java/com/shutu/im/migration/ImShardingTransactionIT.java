package com.shutu.im.migration;

import org.apache.shardingsphere.driver.api.yaml.YamlShardingSphereDataSourceFactory;
import org.junit.jupiter.api.Test;
import org.testcontainers.containers.MySQLContainer;
import org.testcontainers.junit.jupiter.Container;
import org.testcontainers.junit.jupiter.Testcontainers;

import javax.sql.DataSource;
import java.nio.charset.StandardCharsets;
import java.sql.Connection;
import java.sql.ResultSet;
import java.sql.Statement;

import static org.junit.jupiter.api.Assertions.*;

/**
 * 使用真实 MySQL + 动态 ShardingSphere YAML，验证单表路由与消息/房间/事件同事务提交与回滚。
 */
@Testcontainers(disabledWithoutDocker = true)
class ImShardingTransactionIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_shard")
            .withUsername("im")
            .withPassword("im-test-pass");

    @Test
    void singleTableRoutingAndTransactionalRollback() throws Exception {
        try (Connection raw = MYSQL.createConnection("")) {
            ImSchemaMigrator.applyChatBaselineAndV002toV007(raw, false);
            try (Statement st = raw.createStatement()) {
                st.execute("INSERT INTO dev_sphere_room(id,type) VALUES (3,2)");
            }
        }

        String jdbc = MYSQL.getJdbcUrl();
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
                """.formatted(jdbc, MYSQL.getUsername(), MYSQL.getPassword());

        DataSource ds = YamlShardingSphereDataSourceFactory.createDataSource(
                yaml.getBytes(StandardCharsets.UTF_8));

        // room_id=3 => shard 0
        try (Connection conn = ds.getConnection()) {
            conn.setAutoCommit(false);
            try (Statement st = conn.createStatement()) {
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
                conn.commit();
            }
        }

        try (Connection raw = MYSQL.createConnection(""); Statement st = raw.createStatement()) {
            try (ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM dev_sphere_message_0 WHERE server_msg_id=7001")) {
                rs.next();
                assertEquals(1L, rs.getLong(1));
            }
            try (ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM dev_sphere_message_1 WHERE server_msg_id=7001")) {
                rs.next();
                assertEquals(0L, rs.getLong(1));
            }
            try (ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM im_event WHERE event_id=8001")) {
                rs.next();
                assertEquals(1L, rs.getLong(1));
            }
        }

        try (Connection conn = ds.getConnection()) {
            conn.setAutoCommit(false);
            try (Statement st = conn.createStatement()) {
                st.execute("""
                        INSERT INTO dev_sphere_message
                        (server_msg_id, temp_id, room_id, from_uid, content, room_seq, message_version)
                        VALUES (7002, 't-roll', 3, 1, 'will-rollback', 2, 1)
                        """);
                st.execute("""
                        INSERT INTO im_event
                        (event_id, scope_type, scope_id, event_seq, event_type, publish_status)
                        VALUES (8002, 'ROOM', 3, 2, 'MESSAGE_CREATED', 'PENDING')
                        """);
                conn.rollback();
            }
        }

        try (Connection raw = MYSQL.createConnection(""); Statement st = raw.createStatement()) {
            try (ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM dev_sphere_message_0 WHERE server_msg_id=7002")) {
                rs.next();
                assertEquals(0L, rs.getLong(1));
            }
            try (ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM im_event WHERE event_id=8002")) {
                rs.next();
                assertEquals(0L, rs.getLong(1));
            }
            try (ResultSet rs = st.executeQuery("SELECT last_message_seq FROM dev_sphere_room WHERE id=3")) {
                rs.next();
                assertEquals(1L, rs.getLong(1));
            }
        }
    }
}
