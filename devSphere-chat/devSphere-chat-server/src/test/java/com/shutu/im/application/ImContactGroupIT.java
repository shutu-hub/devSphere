package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.messaging.ImEventProjector;
import com.shutu.im.migration.ImSchemaMigrator;
import com.shutu.im.protocol.ImCursorCodec;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolCodec;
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
import java.util.Map;
import java.util.Properties;
import java.util.logging.Logger;

import static org.junit.jupiter.api.Assertions.*;

@Testcontainers(disabledWithoutDocker = true)
class ImContactGroupIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_cg")
            .withUsername("im")
            .withPassword("im-test-pass");

    private ImContactService contactService;
    private ImGroupService groupService;
    private ImSyncService syncService;
    private DataSource ds;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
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
        ds = new TestDs();
        ImProtocolCodec codec = new ImProtocolCodec();
        ImCursorCodec cursorCodec = new ImCursorCodec("phase3-contact-cursor-secret");
        contactService = new ImContactService(ds, codec);
        groupService = new ImGroupService(ds, codec);
        ImConversationService conversations = new ImConversationService(ds, cursorCodec, codec);
        ImMessageQueryService query = new ImMessageQueryService(ds, cursorCodec, codec);
        syncService = new ImSyncService(ds, conversations, cursorCodec, new ImEventProjector(codec, query));
    }

    @Test
    void contactRequestAcceptIsIdempotentAndCreatesEvents() throws Exception {
        String mutation = ImIdRules.newClientMessageId();
        ImViews.NoticeView notice = contactService.createRequest(ImActor.ofUser(1L),
                new ImRequests.ContactRequest("2", "hi", mutation));
        ImViews.NoticeView replay = contactService.createRequest(ImActor.ofUser(1L),
                new ImRequests.ContactRequest("2", "hi", mutation));
        assertEquals(notice.noticeId(), replay.noticeId());

        String resolveMutation = ImIdRules.newClientMessageId();
        ImViews.NoticeView accepted = contactService.resolve(ImActor.ofUser(2L), notice.noticeId(),
                new ImRequests.ResolveContactRequest(notice.noticeId(), "ACCEPT", resolveMutation));
        assertEquals("ACCEPTED", accepted.processStatus());
        ImViews.NoticeView acceptedReplay = contactService.resolve(ImActor.ofUser(2L), notice.noticeId(),
                new ImRequests.ResolveContactRequest(notice.noticeId(), "ACCEPT", resolveMutation));
        assertEquals(accepted.processStatus(), acceptedReplay.processStatus());

        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM im_event WHERE scope_type='USER'")) {
            assertTrue(rs.next());
            assertTrue(rs.getLong(1) >= 2);
        }
        assertFalse(contactService.listContacts(ImActor.ofUser(1L)).isEmpty());
    }

    @Test
    void createGroupRetryDoesNotDuplicate() throws Exception {
        String mutation = ImIdRules.newClientMessageId();
        ImRequests.CreateGroup req = new ImRequests.CreateGroup("demo", null, List.of("2", "3"), mutation);
        Map<String, Object> first = groupService.createGroup(ImActor.ofUser(1L), req);
        Map<String, Object> second = groupService.createGroup(ImActor.ofUser(1L), req);
        assertEquals(first.get("roomId"), second.get("roomId"));
        try (Connection conn = open(); Statement st = conn.createStatement();
             ResultSet rs = st.executeQuery("SELECT COUNT(*) FROM dev_sphere_room WHERE type=1")) {
            assertTrue(rs.next());
            assertEquals(1L, rs.getLong(1));
        }
        ImViews.BootstrapView boot = syncService.bootstrap(ImActor.ofUser(2L));
        assertTrue(boot.conversations().stream().anyMatch(c -> c.roomId().equals(first.get("roomId"))));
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
