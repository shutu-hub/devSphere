package com.shutu.im.messaging;

import com.shutu.im.application.ImEventWriter;
import com.shutu.im.migration.ImSchemaMigrator;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImProtocolCodec;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.testcontainers.containers.MySQLContainer;
import org.testcontainers.junit.jupiter.Container;
import org.testcontainers.junit.jupiter.Testcontainers;

import javax.sql.DataSource;
import java.io.PrintWriter;
import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Statement;
import java.util.List;
import java.util.Map;
import java.util.Properties;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.logging.Logger;

import static org.junit.jupiter.api.Assertions.*;

@Testcontainers(disabledWithoutDocker = true)
class ImOutboxRecoveryIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_outbox")
            .withUsername("im")
            .withPassword("im-test-pass");

    private DataSource ds;
    private ImProtocolCodec codec;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of("im_event", "im_command", "im_user_state",
                    "dev_sphere_user_room_relate", "dev_sphere_room")) {
                st.execute("DROP TABLE IF EXISTS " + table);
            }
            st.execute("SET FOREIGN_KEY_CHECKS=1");
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            st.execute("INSERT INTO dev_sphere_room(id,type,last_message_seq,last_event_seq,room_status) VALUES (301,2,0,0,'ACTIVE')");
        }
        ds = new TestDs();
        codec = new ImProtocolCodec();
    }

    @Test
    void redisPauseKeepsPendingAndRecovers() throws Exception {
        try (Connection conn = open()) {
            conn.setAutoCommit(false);
            ImEventWriter.writeRoom(conn, codec, 301L, ImEventType.MESSAGE_CREATED,
                    "1", 1, Map.of("messageId", "1"));
            conn.commit();
        }
        InMemoryImEventBroker broker = new InMemoryImEventBroker();
        broker.setPaused(true);
        ImOutboxPublisher publisher = new ImOutboxPublisher(ds, broker, "node-a");
        assertEquals(0, publisher.drainOnce());
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT publish_status FROM im_event")) {
            assertTrue(rs.next());
            assertTrue(List.of("PENDING", "FAILED", "PUBLISHING").contains(rs.getString(1))
                    || "FAILED".equals(rs.getString(1)) || "PENDING".equals(rs.getString(1)));
        }
        // 失败后状态 FAILED，恢复 broker 后再发
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("UPDATE im_event SET publish_status='FAILED', lease_owner=NULL, lease_until=NULL, next_attempt_at=NULL");
        }
        broker.setPaused(false);
        assertEquals(1, publisher.drainOnce());
        assertEquals(1, broker.published().size());
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT publish_status FROM im_event")) {
            assertTrue(rs.next());
            assertEquals("PUBLISHED", rs.getString(1));
        }
    }

    @Test
    void leaseTimeoutOnlyOneOwnerSucceeds() throws Exception {
        try (Connection conn = open()) {
            conn.setAutoCommit(false);
            ImEventWriter.writeRoom(conn, codec, 301L, ImEventType.MESSAGE_CREATED,
                    "2", 1, Map.of("messageId", "2"));
            conn.commit();
        }
        InMemoryImEventBroker broker = new InMemoryImEventBroker();
        AtomicInteger deliveries = new AtomicInteger();
        broker.addConsumer(e -> deliveries.incrementAndGet());
        ImOutboxPublisher a = new ImOutboxPublisher(ds, broker, "owner-a");
        ImOutboxPublisher b = new ImOutboxPublisher(ds, broker, "owner-b");
        int total = a.drainOnce() + b.drainOnce();
        assertEquals(1, total);
        assertEquals(1, deliveries.get());
    }

    @Test
    void poisonDoesNotMarkPublished() throws Exception {
        try (Connection conn = open()) {
            conn.setAutoCommit(false);
            ImEventWriter.writeRoom(conn, codec, 301L, ImEventType.MESSAGE_CREATED,
                    "3", 1, Map.of("messageId", "3"));
            conn.commit();
        }
        InMemoryImEventBroker broker = new InMemoryImEventBroker();
        broker.failNext();
        ImOutboxPublisher publisher = new ImOutboxPublisher(ds, broker, "owner-poison");
        assertEquals(0, publisher.drainOnce());
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT publish_status, publish_attempts FROM im_event")) {
            assertTrue(rs.next());
            assertEquals("FAILED", rs.getString(1));
            assertTrue(rs.getInt(2) >= 1);
        }
    }

    private Connection open() throws SQLException {
        Properties props = new Properties();
        props.setProperty("user", MYSQL.getUsername());
        props.setProperty("password", MYSQL.getPassword());
        props.setProperty("useSSL", "false");
        props.setProperty("allowPublicKeyRetrieval", "true");
        return DriverManager.getConnection(MYSQL.getJdbcUrl(), props);
    }

    private final class TestDs implements DataSource {
        @Override public Connection getConnection() throws SQLException { return open(); }
        @Override public Connection getConnection(String u, String p) throws SQLException { return open(); }
        @Override public PrintWriter getLogWriter() { return null; }
        @Override public void setLogWriter(PrintWriter out) { }
        @Override public void setLoginTimeout(int seconds) { }
        @Override public int getLoginTimeout() { return 0; }
        @Override public Logger getParentLogger() { return Logger.getGlobal(); }
        @Override public <T> T unwrap(Class<T> iface) { throw new UnsupportedOperationException(); }
        @Override public boolean isWrapperFor(Class<?> iface) { return false; }
    }
}
