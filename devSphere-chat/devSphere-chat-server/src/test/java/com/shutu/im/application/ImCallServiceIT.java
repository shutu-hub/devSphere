package com.shutu.im.application;

import com.fasterxml.jackson.databind.ObjectMapper;
import com.shutu.im.domain.ImActor;
import com.shutu.im.migration.ImSchemaMigrator;
import com.shutu.im.protocol.ImCallRequests;
import com.shutu.im.protocol.ImCallSignal;
import com.shutu.im.protocol.ImCallViews;
import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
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
 * 真实 MySQL 通话闭环：创建 → 接听 → 挂断、幂等、忙线、通话卡片、历史分页、信令隐式建会话。
 */
@Testcontainers(disabledWithoutDocker = true)
class ImCallServiceIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_call")
            .withUsername("im")
            .withPassword("im-test-pass");

    private final ObjectMapper mapper = new ImProtocolCodec().mapper();
    private ImCallCommandService commandService;
    private ImCallQueryService queryService;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
                    "im_call_session", "im_call_participant", "im_call_active",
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

            st.execute("""
                    INSERT INTO dev_sphere_room(id,type,last_message_seq,last_event_seq,room_status)
                    VALUES (101,2,0,0,'ACTIVE'),(102,2,0,0,'ACTIVE')
                    """);
            st.execute("""
                    INSERT INTO dev_sphere_user_room_relate(user_id, room_id, membership_status)
                    VALUES (1,101,'ACTIVE'),(2,101,'ACTIVE'),(2,102,'ACTIVE'),(3,102,'ACTIVE')
                    """);
            st.execute("""
                    INSERT INTO dev_sphere_room_friend(room_id, uid1, uid2, room_key, status, relationship_status)
                    VALUES (101,1,2,'1_2',0,'ACTIVE'),(102,2,3,'2_3',0,'ACTIVE')
                    """);
        }

        ImMessageCommandService messageService = new ImMessageCommandService(DATA_SOURCE, new LocalImAttachmentPort());
        ImLegacySendAdapter adapter = new ImLegacySendAdapter(messageService);
        commandService = new ImCallCommandService(DATA_SOURCE, adapter, event -> { }, true, 4);
        queryService = new ImCallQueryService(DATA_SOURCE, commandService,
                new ImCursorCodec("im-call-cursor-secret-0123456789"));
    }

    @Test
    void p2pLifecycleWritesSingleCallRecord() throws Exception {
        ImCallViews.CallView created = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "VIDEO", "m-1"));
        assertEquals("RINGING", created.status());
        assertEquals("VIDEO", created.callType());
        assertEquals(2, created.participants().size());

        ImCallViews.CallView active = commandService.accept(ImActor.ofUser(2L), created.callId());
        assertEquals("ACTIVE", active.status());
        assertNotNull(active.answeredAt());

        ImCallViews.CallView ended = commandService.hangup(ImActor.ofUser(2L), created.callId());
        assertEquals("ENDED", ended.status());
        assertEquals("COMPLETED", ended.endReason());
        assertNotNull(ended.durationSeconds());

        assertEquals(1, count("SELECT COUNT(*) FROM dev_sphere_message_2 WHERE room_id=101 AND type=9"));
        assertEquals(0, count("SELECT COUNT(*) FROM im_call_active"));
        assertEquals(1, count("SELECT COUNT(*) FROM im_call_session WHERE status='ENDED'"));

        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery(
                     "SELECT content FROM dev_sphere_message_2 WHERE room_id=101 AND type=9")) {
            assertTrue(rs.next());
            assertTrue(rs.getString(1).startsWith("DURATION:"));
        }
    }

    @Test
    void createAndHangupAreIdempotent() throws Exception {
        ImCallViews.CallView first = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "AUDIO", "same-mutation"));
        ImCallViews.CallView replay = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "AUDIO", "same-mutation"));
        assertEquals(first.callId(), replay.callId());
        assertEquals(1, count("SELECT COUNT(*) FROM im_call_session"));
        assertEquals(2, count("SELECT COUNT(*) FROM im_call_participant"));

        ImCallViews.CallView ended = commandService.hangup(ImActor.ofUser(1L), first.callId());
        assertEquals("CANCELLED", ended.endReason());
        ImCallViews.CallView again = commandService.hangup(ImActor.ofUser(1L), first.callId());
        assertEquals("ENDED", again.status());
        assertEquals("CANCELLED", again.endReason());
        assertEquals(1, count("SELECT COUNT(*) FROM dev_sphere_message_2 WHERE room_id=101 AND type=8"));
    }

    @Test
    void rejectEndsWithRejectedAndMarksInvitee() throws Exception {
        ImCallViews.CallView created = commandService.create(ImActor.ofUser(2L),
                new ImCallRequests.CreateCall("P2P", "3", null, "AUDIO", "m-reject"));

        ImCallViews.CallView rejected = commandService.reject(ImActor.ofUser(3L), created.callId(), null);
        assertEquals("ENDED", rejected.status());
        assertEquals("REJECTED", rejected.endReason());
        assertEquals(0, count("SELECT COUNT(*) FROM im_call_active"));
    }

    @Test
    void calleeInCallReturnsBusy() {
        ImCallViews.CallView created = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "AUDIO", "m-busy-1"));
        assertEquals("RINGING", created.status());

        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> commandService.create(ImActor.ofUser(3L),
                        new ImCallRequests.CreateCall("P2P", "2", null, "AUDIO", "m-busy-2")));
        assertEquals(ImErrorCode.CALL_BUSY, ex.getCode());
    }

    @Test
    void nonFriendCannotCreateCall() {
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> commandService.create(ImActor.ofUser(1L),
                        new ImCallRequests.CreateCall("P2P", "9", null, "AUDIO", "m-stranger")));
        assertEquals(ImErrorCode.FRIENDSHIP_REQUIRED, ex.getCode());
    }

    @Test
    void nonParticipantCannotReadOrHangup() {
        ImCallViews.CallView created = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "AUDIO", "m-guard"));

        ImProtocolException read = assertThrows(ImProtocolException.class,
                () -> commandService.get(ImActor.ofUser(3L), created.callId()));
        assertEquals(ImErrorCode.CALL_ACCESS_DENIED, read.getCode());

        ImProtocolException hangup = assertThrows(ImProtocolException.class,
                () -> commandService.hangup(ImActor.ofUser(3L), created.callId()));
        assertEquals(ImErrorCode.CALL_ACCESS_DENIED, hangup.getCode());
    }

    @Test
    void historyPagesEndedCallsOnly() throws Exception {
        ImCallViews.CallView first = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "AUDIO", "h-1"));
        commandService.accept(ImActor.ofUser(2L), first.callId());
        commandService.hangup(ImActor.ofUser(1L), first.callId());

        ImCallViews.CallView second = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "VIDEO", "h-2"));
        commandService.hangup(ImActor.ofUser(1L), second.callId());

        ImCallViews.CallView third = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "AUDIO", "h-3"));

        ImViews.CursorPage<ImCallViews.CallView> page = queryService.history(ImActor.ofUser(1L), null, 10);
        assertEquals(2, page.items().size());

        ImViews.CursorPage<ImCallViews.CallView> one = queryService.history(ImActor.ofUser(1L), null, 1);
        assertEquals(1, one.items().size());
        assertTrue(one.hasMore());
        assertNotNull(one.nextCursor());

        ImViews.CursorPage<ImCallViews.CallView> next =
                queryService.history(ImActor.ofUser(1L), one.nextCursor(), 1);
        assertEquals(1, next.items().size());
        assertNotEquals(one.items().get(0).callId(), next.items().get(0).callId());

        // 仍在进行的通话不进入历史
        ImViews.CursorPage<ImCallViews.CallView> all = queryService.history(ImActor.ofUser(1L), null, 10);
        assertFalse(all.items().stream().anyMatch(c -> c.callId().equals(third.callId())));
    }

    @Test
    void signalPathCreatesSessionAndAnswerActivatesIt() throws Exception {
        String offer = """
                {"type":"offer","payload":{"type":"offer","sdp":"v=0"},"senderId":1,
                 "senderUserInfo":{"id":1,"callType":"audio","callMode":"p2p"}}
                """;
        long callId = commandService.resolveForSignal(ImCallSignal.parse(mapper, offer, 1L), 2L);
        assertEquals("RINGING", commandService.get(ImActor.ofUser(1L), Long.toString(callId)).status());

        String answer = """
                {"type":"answer","payload":{"type":"answer","sdp":"v=0"},"senderId":2,
                 "senderUserInfo":{"id":2,"callType":"audio","callMode":"p2p"}}
                """;
        long sameCallId = commandService.resolveForSignal(ImCallSignal.parse(mapper, answer, 2L), 1L);
        assertEquals(callId, sameCallId);
        assertEquals("ACTIVE", commandService.get(ImActor.ofUser(1L), Long.toString(callId)).status());

        String hangup = """
                {"type":"hangup","payload":null,"senderId":2,
                 "senderUserInfo":{"id":2,"callType":"audio","callMode":"p2p"}}
                """;
        commandService.resolveForSignal(ImCallSignal.parse(mapper, hangup, 2L), 1L);
        ImCallViews.CallView ended = commandService.get(ImActor.ofUser(1L), Long.toString(callId));
        assertEquals("ENDED", ended.status());
        assertEquals("COMPLETED", ended.endReason());
    }

    @Test
    void reaperEndsStaleRingingAsMissed() throws Exception {
        ImCallViews.CallView created = commandService.create(ImActor.ofUser(1L),
                new ImCallRequests.CreateCall("P2P", "2", null, "AUDIO", "m-reap"));
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("UPDATE im_call_session SET last_signal_at = DATE_SUB(NOW(3), INTERVAL 600 SECOND)"
                    + " WHERE call_id=" + created.callId());
        }

        int ended = commandService.reapTimeouts(45, 120);
        assertEquals(1, ended);
        ImCallViews.CallView view = commandService.get(ImActor.ofUser(1L), created.callId());
        assertEquals("MISSED", view.endReason());
        assertEquals(0, count("SELECT COUNT(*) FROM im_call_active"));
    }

    private int count(String sql) throws SQLException {
        try (Connection conn = open(); Statement st = conn.createStatement(); ResultSet rs = st.executeQuery(sql)) {
            assertTrue(rs.next());
            return rs.getInt(1);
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

    /** 测试用：每次 getConnection 打开新的 MySQL 连接。 */
    private static final class TestDataSource implements javax.sql.DataSource {
        @Override
        public Connection getConnection() throws SQLException {
            Properties props = new Properties();
            props.setProperty("user", MYSQL.getUsername());
            props.setProperty("password", MYSQL.getPassword());
            props.setProperty("useSSL", "false");
            props.setProperty("allowPublicKeyRetrieval", "true");
            return DriverManager.getConnection(MYSQL.getJdbcUrl(), props);
        }

        @Override
        public Connection getConnection(String username, String password) throws SQLException {
            return getConnection();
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

    private static final TestDataSource DATA_SOURCE = new TestDataSource();
}
