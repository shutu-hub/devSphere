package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.migration.ImSchemaMigrator;
import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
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
import java.time.Instant;
import java.time.temporal.ChronoUnit;
import java.util.List;
import java.util.Properties;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.logging.Logger;

import static org.junit.jupiter.api.Assertions.*;

@Testcontainers(disabledWithoutDocker = true)
class ImReceptionIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_reception")
            .withUsername("im")
            .withPassword("im-test-pass");

    private ImReceptionCommandService commands;
    private ImReceptionQueryService queries;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
                    "im_reception_audit", "im_reception_session_active", "im_reception_session",
                    "im_reception_agent", "im_reception_point",
                    "im_message_attachment", "im_event", "im_command", "im_user_state",
                    "dev_sphere_message_0", "dev_sphere_message_1", "dev_sphere_message_2",
                    "dev_sphere_message_archive", "dev_sphere_user_room_relate",
                    "dev_sphere_room_friend", "dev_sphere_room_group", "dev_sphere_room",
                    "dev_sphere_notice_message", "dev_sphere_user_friend_relate")) {
                st.execute("DROP TABLE IF EXISTS " + table);
            }
            st.execute("SET FOREIGN_KEY_CHECKS=1");
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
        }
        DataSource ds = new TestDs();
        ImProtocolCodec codec = new ImProtocolCodec();
        ImCursorCodec cursorCodec = new ImCursorCodec("phase4-reception-cursor-secret");
        commands = new ImReceptionCommandService(ds, codec);
        queries = new ImReceptionQueryService(ds, cursorCodec, commands);
    }

    @Test
    void createClaimCloseIsIdempotentAndWritesEvents() throws Exception {
        ImActor admin = ImActor.ofUser(10L);
        ImViews.ReceptionPointView point = commands.createPoint(admin, new ImRequests.CreateReceptionPoint(
                "Help Desk", null, "public desk", "OPEN", "UTC", 10, 3,
                "welcome", "TEXT,IMAGE", true, ImIdRules.newClientMessageId()));
        assertEquals("OPEN", point.status());

        commands.upsertAgent(admin, point.receptionPointId(), new ImRequests.UpsertReceptionAgent(
                "20", "AGENT", 2, ImIdRules.newClientMessageId()));
        commands.updateMyStatus(ImActor.ofUser(20L),
                new ImRequests.UpdateReceptionAgentStatus("AVAILABLE", ImIdRules.newClientMessageId()),
                Long.parseLong(point.receptionPointId()));

        String createMutation = ImIdRules.newClientMessageId();
        ImRequests.CreateReceptionSession createReq = new ImRequests.CreateReceptionSession(
                point.receptionPointId(), "need help", null, 1, createMutation);
        ImViews.ReceptionSessionView session = commands.createSession(ImActor.ofUser(30L), createReq);
        assertEquals("WAITING", session.status());
        assertNotNull(session.roomId());
        ImViews.ReceptionSessionView replay = commands.createSession(ImActor.ofUser(30L), createReq);
        assertEquals(session.sessionId(), replay.sessionId());

        String claimMutation = ImIdRules.newClientMessageId();
        ImRequests.ReceptionSessionAction claim = new ImRequests.ReceptionSessionAction(
                "taking", session.stateVersion(), null, claimMutation);
        ImViews.ReceptionSessionView claimed = commands.claim(ImActor.ofUser(20L), session.sessionId(), claim);
        assertEquals("ASSIGNED", claimed.status());
        assertEquals("20", claimed.assignedAgentUserId());
        ImViews.ReceptionSessionView claimReplay = commands.claim(ImActor.ofUser(20L), session.sessionId(), claim);
        assertEquals(claimed.stateVersion(), claimReplay.stateVersion());

        ImViews.ReceptionSessionView closed = commands.close(ImActor.ofUser(20L), session.sessionId(),
                new ImRequests.ReceptionSessionAction("done", claimed.stateVersion(), null,
                        ImIdRules.newClientMessageId()));
        assertEquals("CLOSED", closed.status());

        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery(
                     "SELECT COUNT(*) FROM im_event WHERE event_type LIKE 'RECEPTION_%'")) {
            assertTrue(rs.next());
            assertTrue(rs.getLong(1) >= 3);
        }
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery(
                     "SELECT COUNT(*) FROM im_reception_audit WHERE session_id=" + session.sessionId())) {
            assertTrue(rs.next());
            assertTrue(rs.getLong(1) >= 2);
        }
    }

    @Test
    void concurrentClaimOnlyOneWins() throws Exception {
        ImActor admin = ImActor.ofUser(11L);
        ImViews.ReceptionPointView point = commands.createPoint(admin, new ImRequests.CreateReceptionPoint(
                "Race Desk", null, null, "OPEN", "UTC", 20, 5,
                null, null, true, ImIdRules.newClientMessageId()));
        commands.upsertAgent(admin, point.receptionPointId(), new ImRequests.UpsertReceptionAgent(
                "21", "AGENT", 5, ImIdRules.newClientMessageId()));
        commands.upsertAgent(admin, point.receptionPointId(), new ImRequests.UpsertReceptionAgent(
                "22", "AGENT", 5, ImIdRules.newClientMessageId()));
        commands.updateMyStatus(ImActor.ofUser(21L),
                new ImRequests.UpdateReceptionAgentStatus("AVAILABLE", ImIdRules.newClientMessageId()),
                Long.parseLong(point.receptionPointId()));
        commands.updateMyStatus(ImActor.ofUser(22L),
                new ImRequests.UpdateReceptionAgentStatus("AVAILABLE", ImIdRules.newClientMessageId()),
                Long.parseLong(point.receptionPointId()));

        ImViews.ReceptionSessionView session = commands.createSession(ImActor.ofUser(31L),
                new ImRequests.CreateReceptionSession(point.receptionPointId(), null, null, 0,
                        ImIdRules.newClientMessageId()));

        AtomicInteger wins = new AtomicInteger();
        AtomicInteger conflicts = new AtomicInteger();
        ExecutorService pool = Executors.newFixedThreadPool(2);
        Callable<Void> a = () -> {
            try {
                commands.claim(ImActor.ofUser(21L), session.sessionId(),
                        new ImRequests.ReceptionSessionAction(null, session.stateVersion(), null,
                                ImIdRules.newClientMessageId()));
                wins.incrementAndGet();
            } catch (ImProtocolException ex) {
                if (ex.getCode() == ImErrorCode.SESSION_VERSION_CONFLICT
                        || ex.getCode() == ImErrorCode.SESSION_STATE_CONFLICT) {
                    conflicts.incrementAndGet();
                } else {
                    throw ex;
                }
            }
            return null;
        };
        Callable<Void> b = () -> {
            try {
                commands.claim(ImActor.ofUser(22L), session.sessionId(),
                        new ImRequests.ReceptionSessionAction(null, session.stateVersion(), null,
                                ImIdRules.newClientMessageId()));
                wins.incrementAndGet();
            } catch (ImProtocolException ex) {
                if (ex.getCode() == ImErrorCode.SESSION_VERSION_CONFLICT
                        || ex.getCode() == ImErrorCode.SESSION_STATE_CONFLICT) {
                    conflicts.incrementAndGet();
                } else {
                    throw ex;
                }
            }
            return null;
        };
        Future<Void> f1 = pool.submit(a);
        Future<Void> f2 = pool.submit(b);
        f1.get();
        f2.get();
        pool.shutdownNow();
        assertEquals(1, wins.get());
        assertEquals(1, conflicts.get());
    }

    @Test
    void queueFullAndClosedPointErrors() {
        ImActor admin = ImActor.ofUser(12L);
        ImViews.ReceptionPointView point = commands.createPoint(admin, new ImRequests.CreateReceptionPoint(
                "Tiny", null, null, "OPEN", "UTC", 1, 1, null, null, true,
                ImIdRules.newClientMessageId()));
        commands.createSession(ImActor.ofUser(40L), new ImRequests.CreateReceptionSession(
                point.receptionPointId(), null, null, 0, ImIdRules.newClientMessageId()));
        ImProtocolException full = assertThrows(ImProtocolException.class,
                () -> commands.createSession(ImActor.ofUser(41L), new ImRequests.CreateReceptionSession(
                        point.receptionPointId(), null, null, 0, ImIdRules.newClientMessageId())));
        assertEquals(ImErrorCode.QUEUE_FULL, full.getCode());

        commands.updatePoint(admin, point.receptionPointId(), new ImRequests.UpdateReceptionPoint(
                null, null, null, "CLOSED", null, null, null, null, null, null, null,
                ImIdRules.newClientMessageId()));
        ImProtocolException closed = assertThrows(ImProtocolException.class,
                () -> commands.createSession(ImActor.ofUser(42L), new ImRequests.CreateReceptionSession(
                        point.receptionPointId(), null, null, 0, ImIdRules.newClientMessageId())));
        assertEquals(ImErrorCode.RECEPTION_CLOSED, closed.getCode());
    }

    @Test
    void metricsAndAuditRequireAgentScope() {
        ImActor admin = ImActor.ofUser(13L);
        ImViews.ReceptionPointView point = commands.createPoint(admin, new ImRequests.CreateReceptionPoint(
                "Metrics", null, null, "OPEN", "UTC", 5, 2, null, null, true,
                ImIdRules.newClientMessageId()));
        ImViews.ReceptionSessionView session = commands.createSession(ImActor.ofUser(50L),
                new ImRequests.CreateReceptionSession(point.receptionPointId(), "q", null, 0,
                        ImIdRules.newClientMessageId()));
        Instant to = Instant.now().plus(1, ChronoUnit.HOURS);
        Instant from = to.minus(1, ChronoUnit.DAYS);
        ImViews.ReceptionMetricsView metrics = queries.metrics(admin, point.receptionPointId(),
                from.toString(), to.toString());
        assertEquals(1, metrics.waitingCount());
        assertThrows(ImProtocolException.class,
                () -> queries.listAudit(ImActor.ofUser(50L), session.sessionId(), null, 20));
        assertFalse(queries.listAudit(admin, session.sessionId(), null, 20).items().isEmpty());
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
        @Override
        public Connection getConnection() throws SQLException {
            return open();
        }

        @Override
        public Connection getConnection(String username, String password) throws SQLException {
            return open();
        }

        @Override
        public PrintWriter getLogWriter() {
            return null;
        }

        @Override
        public void setLogWriter(PrintWriter out) {
        }

        @Override
        public void setLoginTimeout(int seconds) {
        }

        @Override
        public int getLoginTimeout() {
            return 0;
        }

        @Override
        public Logger getParentLogger() {
            return Logger.getGlobal();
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
}
