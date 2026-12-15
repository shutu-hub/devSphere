package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.migration.ImSchemaMigrator;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.testcontainers.containers.MySQLContainer;
import org.testcontainers.junit.jupiter.Container;
import org.testcontainers.junit.jupiter.Testcontainers;

import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Statement;
import java.util.List;
import java.util.Properties;

import static org.junit.jupiter.api.Assertions.*;

/**
 * 真实 MySQL：双用户发送、幂等回放、冲突、序号单调、事务回滚无残留。
 */
@Testcontainers(disabledWithoutDocker = true)
class ImMessageCommandIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_cmd")
            .withUsername("im")
            .withPassword("im-test-pass");

    private ImMessageCommandService service;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
                    "im_message_attachment", "im_event", "im_command", "im_user_state",
                    "im_private_attachment", "im_desktop_session",
                    "dev_sphere_message_0", "dev_sphere_message_1", "dev_sphere_message_2",
                    "dev_sphere_message_archive", "dev_sphere_user_room_relate",
                    "dev_sphere_room_friend", "dev_sphere_room_group", "dev_sphere_room",
                    "im_legacy_msg_map", "im_backfill_progress")) {
                st.execute("DROP TABLE IF EXISTS " + table);
            }
            st.execute("SET FOREIGN_KEY_CHECKS=1");
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            st.execute("INSERT INTO dev_sphere_room(id,type,last_message_seq,last_event_seq,room_status) VALUES (101,2,0,0,'ACTIVE')");
            st.execute("""
                    INSERT INTO dev_sphere_user_room_relate(user_id, room_id, membership_status)
                    VALUES (1,101,'ACTIVE'),(2,101,'ACTIVE')
                    """);
            st.execute("""
                    INSERT INTO dev_sphere_room_friend(room_id, uid1, uid2, room_key, status, relationship_status)
                    VALUES (101,1,2,'1_2',0,'ACTIVE')
                    """);
        }
        service = new ImMessageCommandService(
                new SingleConnectionDataSource(),
                new LocalImAttachmentPort()
        );
    }

    /** 测试用：每次 getConnection 打开新的 MySQL 连接。 */
    private final class SingleConnectionDataSource implements javax.sql.DataSource {
        @Override
        public Connection getConnection() throws SQLException {
            return open();
        }

        @Override
        public Connection getConnection(String username, String password) throws SQLException {
            return open();
        }

        @Override
        public java.io.PrintWriter getLogWriter() {
            return null;
        }

        @Override
        public void setLogWriter(java.io.PrintWriter out) {
        }

        @Override
        public void setLoginTimeout(int seconds) {
        }

        @Override
        public int getLoginTimeout() {
            return 0;
        }

        @Override
        public java.util.logging.Logger getParentLogger() {
            return java.util.logging.Logger.getGlobal();
        }

        @Override
        public <T> T unwrap(Class<T> iface) {
            throw new UnsupportedOperationException();
        }

        @Override
        public boolean isWrapperFor(Class<?> iface) {
            return false;
        }
    }

    @Test
    void twoUsersSendMonotonicSeqAndIdempotentReplay() throws Exception {
        String c1 = ImIdRules.newClientMessageId();
        String c2 = ImIdRules.newClientMessageId();
        ImViews.MessageView m1 = service.send(ImActor.ofUser(1L), text(101, c1, "hello-from-1"));
        ImViews.MessageView m2 = service.send(ImActor.ofUser(2L), text(101, c2, "hello-from-2"));

        assertEquals("1", m1.messageSeq());
        assertEquals("2", m2.messageSeq());
        assertNotEquals(m1.messageId(), m2.messageId());
        assertFalse(m1.messageId().equals(String.valueOf(m1.messageSeq())));

        ImViews.MessageView replay = service.send(ImActor.ofUser(1L), text(101, c1, "hello-from-1"));
        assertEquals(m1.messageId(), replay.messageId());
        assertEquals(m1.messageSeq(), replay.messageSeq());

        ImProtocolException conflict = assertThrows(ImProtocolException.class,
                () -> service.send(ImActor.ofUser(1L), text(101, c1, "different-payload")));
        assertEquals(ImErrorCode.IDEMPOTENCY_CONFLICT, conflict.getCode());

        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery(
                     "SELECT COUNT(*) FROM dev_sphere_message_2 WHERE room_id=101")) {
            // 101 % 3 = 2
            assertTrue(rs.next());
            assertEquals(2L, rs.getLong(1));
        }
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT last_message_seq FROM dev_sphere_room WHERE id=101")) {
            assertTrue(rs.next());
            assertEquals(2L, rs.getLong(1));
        }
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM im_event WHERE scope_id=101")) {
            assertTrue(rs.next());
            assertEquals(2L, rs.getLong(1));
        }

        ImViews.AckPersisted ack = service.toAck(m1);
        assertEquals("PERSISTED", ack.stage());
    }

    @Test
    void rollbackLeavesNoResidue() throws Exception {
        try (Connection conn = open()) {
            conn.setAutoCommit(false);
            ImViews.MessageView ok = service.sendInConnection(conn, ImActor.ofUser(1L),
                    text(101, ImIdRules.newClientMessageId(), "will-rollback"));
            assertEquals("1", ok.messageSeq());
            conn.rollback();
        }
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery(
                     "SELECT COUNT(*) FROM dev_sphere_message_2 WHERE room_id=101")) {
            assertTrue(rs.next());
            assertEquals(0L, rs.getLong(1));
        }
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT last_message_seq, last_event_seq FROM dev_sphere_room WHERE id=101")) {
            assertTrue(rs.next());
            assertEquals(0L, rs.getLong(1));
            assertEquals(0L, rs.getLong(2));
        }
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM im_event WHERE scope_id=101")) {
            assertTrue(rs.next());
            assertEquals(0L, rs.getLong(1));
        }
    }

    @Test
    void nonMemberDenied() {
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> service.send(ImActor.ofUser(9L), text(101, ImIdRules.newClientMessageId(), "nope")));
        assertEquals(ImErrorCode.ROOM_ACCESS_DENIED, ex.getCode());
    }

    private static ImRequests.SendMessage text(long roomId, String clientMessageId, String body) {
        return new ImRequests.SendMessage(
                Long.toString(roomId),
                clientMessageId,
                "TEXT",
                new ImRequests.MessageBody(body, null, null, null),
                null
        );
    }

    private Connection open() throws SQLException {
        Properties props = new Properties();
        props.setProperty("user", MYSQL.getUsername());
        props.setProperty("password", MYSQL.getPassword());
        props.setProperty("useSSL", "false");
        props.setProperty("allowPublicKeyRetrieval", "true");
        return DriverManager.getConnection(MYSQL.getJdbcUrl(), props);
    }
}
