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
import java.util.List;
import java.util.Properties;
import java.util.logging.Logger;

import static org.junit.jupiter.api.Assertions.*;

/**
 * 历史查询不改已读；显式已读单调；清空用 minVisibleSeq=0 空房边界；无效游标报错。
 */
@Testcontainers(disabledWithoutDocker = true)
class ImHttpQueryIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_http")
            .withUsername("im")
            .withPassword("im-test-pass");

    private ImMessageCommandService commandService;
    private ImMessageQueryService queryService;
    private ImConversationService conversationService;
    private ImCursorCodec cursorCodec;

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
            st.execute("INSERT INTO dev_sphere_room(id,type,last_message_seq,last_event_seq,room_status) VALUES (102,2,0,0,'ACTIVE')");
            st.execute("""
                    INSERT INTO dev_sphere_user_room_relate(user_id, room_id, membership_status, read_seq, min_visible_seq)
                    VALUES (1,102,'ACTIVE',0,0),(2,102,'ACTIVE',0,0)
                    """);
            st.execute("""
                    INSERT INTO dev_sphere_room_friend(room_id, uid1, uid2, room_key, status, relationship_status)
                    VALUES (102,1,2,'1_2',0,'ACTIVE')
                    """);
        }
        DataSource ds = new TestDs();
        LocalImAttachmentPort attachments = new LocalImAttachmentPort();
        commandService = new ImMessageCommandService(ds, attachments);
        ImProtocolCodec codec = new ImProtocolCodec();
        cursorCodec = new ImCursorCodec("phase2-http-cursor-secret");
        queryService = new ImMessageQueryService(ds, cursorCodec, codec);
        conversationService = new ImConversationService(ds, cursorCodec, codec);

        commandService.send(ImActor.ofUser(1L), text(102, "hello-a"));
        commandService.send(ImActor.ofUser(2L), text(102, "hello-b"));
    }

    @Test
    void historyDoesNotChangeReadSeq() throws Exception {
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("UPDATE dev_sphere_user_room_relate SET read_seq=0 WHERE user_id=1 AND room_id=102");
        }
        ImViews.CursorPage<ImViews.MessageView> page =
                queryService.history(ImActor.ofUser(1L), "102", null, 10);
        assertEquals(2, page.items().size());
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery(
                     "SELECT read_seq FROM dev_sphere_user_room_relate WHERE user_id=1 AND room_id=102")) {
            assertTrue(rs.next());
            assertEquals(0L, rs.getLong(1));
        }
    }

    @Test
    void explicitReadIsMonotonic() throws Exception {
        conversationService.reportRead(ImActor.ofUser(1L), "102", "1");
        conversationService.reportRead(ImActor.ofUser(1L), "102", "2");
        conversationService.reportRead(ImActor.ofUser(1L), "102", "1"); // 不应回退
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery(
                     "SELECT read_seq FROM dev_sphere_user_room_relate WHERE user_id=1 AND room_id=102")) {
            assertTrue(rs.next());
            assertEquals(2L, rs.getLong(1));
        }
    }

    @Test
    void clearEmptyRoomUsesZeroNotMaxLong() throws Exception {
        // 新房间无消息
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("INSERT INTO dev_sphere_room(id,type,last_message_seq,room_status) VALUES (201,2,0,'ACTIVE')");
            st.execute("""
                    INSERT INTO dev_sphere_user_room_relate(user_id, room_id, membership_status, min_visible_seq)
                    VALUES (1,201,'ACTIVE',0)
                    """);
        }
        conversationService.clearHistory(ImActor.ofUser(1L), "201", ImIdRules.newClientMessageId());
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery(
                     "SELECT min_visible_seq FROM dev_sphere_user_room_relate WHERE user_id=1 AND room_id=201")) {
            assertTrue(rs.next());
            assertEquals(0L, rs.getLong(1));
            assertNotEquals(Long.MAX_VALUE, rs.getLong(1));
        }
    }

    @Test
    void invalidCursorIsNotEmptyPage() {
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> queryService.history(ImActor.ofUser(1L), "102", "not-a-cursor", 10));
        assertEquals(ImErrorCode.INVALID_CURSOR, ex.getCode());
    }

    @Test
    void recallHidesBodyFromHistoryAndSearch() {
        ImViews.MessageView sent = commandService.send(ImActor.ofUser(1L), text(102, "secret-text"));
        commandService.recall(ImActor.ofUser(1L), "102", sent.messageId(), ImIdRules.newClientMessageId());
        ImViews.MessageView got = queryService.getMessage(ImActor.ofUser(2L), "102", sent.messageId());
        assertEquals("RECALLED", got.status());
        assertTrue(got.body() == null || got.body().text() == null || got.body().text().isBlank());
        ImViews.CursorPage<ImViews.MessageView> search =
                queryService.search(ImActor.ofUser(2L), "102", "secret-text", null);
        assertTrue(search.items().stream().noneMatch(m -> sent.messageId().equals(m.messageId())));
    }

    @Test
    void conversationPageStableWhenActiveTimeTied() throws Exception {
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("INSERT INTO dev_sphere_room(id,type,last_message_seq,room_status,active_time) VALUES (501,2,0,'ACTIVE','2026-01-01 00:00:00')");
            st.execute("INSERT INTO dev_sphere_room(id,type,last_message_seq,room_status,active_time) VALUES (502,2,0,'ACTIVE','2026-01-01 00:00:00')");
            st.execute("INSERT INTO dev_sphere_room(id,type,last_message_seq,room_status,active_time) VALUES (503,2,0,'ACTIVE','2026-01-01 00:00:00')");
            st.execute("""
                    INSERT INTO dev_sphere_user_room_relate(user_id, room_id, membership_status)
                    VALUES (8,501,'ACTIVE'),(8,502,'ACTIVE'),(8,503,'ACTIVE')
                    """);
        }
        ImViews.CursorPage<ImViews.ConversationView> p1 = conversationService.list(ImActor.ofUser(8L), null, 2, null);
        assertEquals(2, p1.items().size());
        assertTrue(p1.hasMore());
        assertNotNull(p1.nextCursor());
        ImViews.CursorPage<ImViews.ConversationView> p2 =
                conversationService.list(ImActor.ofUser(8L), p1.nextCursor(), 2, null);
        assertFalse(p2.items().isEmpty());
        var ids = new java.util.HashSet<String>();
        p1.items().forEach(c -> ids.add(c.roomId()));
        p2.items().forEach(c -> ids.add(c.roomId()));
        assertEquals(java.util.Set.of("501", "502", "503"), ids);
        assertEquals(ids.size(), p1.items().size() + p2.items().size());
    }

    private static ImRequests.SendMessage text(long roomId, String body) {
        return new ImRequests.SendMessage(
                Long.toString(roomId),
                ImIdRules.newClientMessageId(),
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
