package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.messaging.ImEventProjector;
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
import java.sql.SQLException;
import java.sql.Statement;
import java.util.List;
import java.util.Properties;
import java.util.logging.Logger;

import static org.junit.jupiter.api.Assertions.*;

@Testcontainers(disabledWithoutDocker = true)
class ImSyncRecoveryIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_sync")
            .withUsername("im")
            .withPassword("im-test-pass");

    private ImMessageCommandService commandService;
    private ImConversationService conversationService;
    private ImSyncService syncService;
    private ImCursorCodec cursorCodec;
    private DataSource ds;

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
                    "dev_sphere_notice_message", "dev_sphere_user_friend_relate",
                    "im_legacy_msg_map", "im_backfill_progress")) {
                st.execute("DROP TABLE IF EXISTS " + table);
            }
            st.execute("SET FOREIGN_KEY_CHECKS=1");
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            st.execute("INSERT INTO dev_sphere_room(id,type,last_message_seq,last_event_seq,room_status) VALUES (401,2,0,0,'ACTIVE')");
            st.execute("""
                    INSERT INTO dev_sphere_user_room_relate(user_id, room_id, membership_status, read_seq, min_visible_seq)
                    VALUES (1,401,'ACTIVE',0,0),(2,401,'ACTIVE',0,0)
                    """);
            st.execute("""
                    INSERT INTO dev_sphere_room_friend(room_id, uid1, uid2, room_key, status, relationship_status)
                    VALUES (401,1,2,'1_2',0,'ACTIVE')
                    """);
        }
        ds = new TestDs();
        ImProtocolCodec codec = new ImProtocolCodec();
        cursorCodec = new ImCursorCodec("phase3-sync-cursor-secret");
        LocalImAttachmentPort attachments = new LocalImAttachmentPort();
        commandService = new ImMessageCommandService(ds, attachments);
        conversationService = new ImConversationService(ds, cursorCodec, codec);
        ImMessageQueryService queryService = new ImMessageQueryService(ds, cursorCodec, codec);
        ImEventProjector projector = new ImEventProjector(codec, queryService);
        syncService = new ImSyncService(ds, conversationService, cursorCodec, projector);
    }

    @Test
    void bootstrapAndRoomEventsRecoverOfflineWrites() {
        commandService.send(ImActor.ofUser(1L), text(401, "offline-1"));
        commandService.send(ImActor.ofUser(1L), text(401, "offline-2"));
        ImViews.BootstrapView boot = syncService.bootstrap(ImActor.ofUser(2L));
        assertEquals("2", boot.currentUserId());
        assertFalse(boot.conversations().isEmpty());
        assertEquals("401", boot.conversations().get(0).roomId());
        ImViews.CursorPage<ImViews.SyncEventView> page =
                syncService.roomEvents(ImActor.ofUser(2L), "401", null, 10);
        assertTrue(page.items().size() >= 2);
        assertNotNull(page.upperBound());
        assertNotNull(page.items().get(0).eventId());
        assertNotNull(page.items().get(0).eventSeq());
    }

    @Test
    void invalidCursorRejected() {
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> syncService.roomEvents(ImActor.ofUser(1L), "401", "bad", 10));
        assertEquals(ImErrorCode.INVALID_CURSOR, ex.getCode());
    }

    @Test
    void removedMemberCannotReadHistoryOrEvents() throws Exception {
        commandService.send(ImActor.ofUser(1L), text(401, "secret"));
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("UPDATE dev_sphere_user_room_relate SET membership_status='REMOVED' WHERE user_id=2 AND room_id=401");
        }
        ImProtocolException hist = assertThrows(ImProtocolException.class,
                () -> new ImMessageQueryService(ds, cursorCodec, new ImProtocolCodec())
                        .history(ImActor.ofUser(2L), "401", null, 10));
        assertEquals(ImErrorCode.ROOM_ACCESS_DENIED, hist.getCode());
        ImProtocolException events = assertThrows(ImProtocolException.class,
                () -> syncService.roomEvents(ImActor.ofUser(2L), "401", null, 10));
        assertEquals(ImErrorCode.ROOM_ACCESS_DENIED, events.getCode());
    }

    @Test
    void longCodeSearchTextDoesNotFailInsert() {
        String code = "x".repeat(1025);
        ImViews.MessageView view = commandService.send(ImActor.ofUser(1L), new ImRequests.SendMessage(
                "401", ImIdRules.newClientMessageId(), "CODE",
                new ImRequests.MessageBody(null, "java", code, null), null));
        assertNotNull(view.messageId());
        ImViews.CursorPage<ImViews.MessageView> search =
                new ImMessageQueryService(ds, cursorCodec, new ImProtocolCodec())
                        .search(ImActor.ofUser(1L), "401", "xxx", null);
        assertFalse(search.items().isEmpty());
    }

    @Test
    void prefsWriteUserEvent() {
        conversationService.updatePreferences(ImActor.ofUser(1L), "401",
                new ImRequests.UpdatePreferences(true, false, false, ImIdRules.newClientMessageId()));
        ImViews.CursorPage<ImViews.SyncEventView> page =
                syncService.userEvents(ImActor.ofUser(1L), null, 20);
        assertTrue(page.items().stream().anyMatch(e -> "CONVERSATION_UPDATED".equals(e.eventType())));
    }

    private static ImRequests.SendMessage text(long roomId, String body) {
        return new ImRequests.SendMessage(Long.toString(roomId), ImIdRules.newClientMessageId(), "TEXT",
                new ImRequests.MessageBody(body, null, null, null), null);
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
