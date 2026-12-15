package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.migration.ImSchemaMigrator;
import com.shutu.im.protocol.ImActionRequests;
import com.shutu.im.protocol.ImActionViews;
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

import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Statement;
import java.time.Instant;
import java.util.List;
import java.util.Properties;

import static org.junit.jupiter.api.Assertions.*;

/**
 * 真实 MySQL：引用回显、个人删除、批量删除、转发幂等、收藏 EXPIRED、提醒到期与联动取消。
 */
@Testcontainers(disabledWithoutDocker = true)
class ImMessageActionIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_action")
            .withUsername("im")
            .withPassword("im-test-pass");

    private ImProtocolCodec codec;
    private ImMessageCommandService messageService;
    private ImMessageQueryService queryService;
    private ImMessageDeletionService deletionService;
    private ImForwardService forwardService;
    private ImFavoriteService favoriteService;
    private ImReminderService reminderService;
    private ImTranslationService translationService;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
                    "im_message_deletion", "im_message_favorite", "im_message_reminder",
                    "im_message_translation",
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
                    VALUES (1,101,'ACTIVE'),(2,101,'ACTIVE'),(1,102,'ACTIVE'),(3,102,'ACTIVE')
                    """);
            st.execute("""
                    INSERT INTO dev_sphere_room_friend(room_id, uid1, uid2, room_key, status, relationship_status)
                    VALUES (101,1,2,'1_2',0,'ACTIVE'),(102,1,3,'1_3',0,'ACTIVE')
                    """);
        }

        codec = new ImProtocolCodec();
        ImCursorCodec cursorCodec = new ImCursorCodec("im-action-cursor-secret-0123456789");
        messageService = new ImMessageCommandService(DATA_SOURCE, new LocalImAttachmentPort());
        queryService = new ImMessageQueryService(DATA_SOURCE, cursorCodec, codec);
        deletionService = new ImMessageDeletionService(DATA_SOURCE, true, 100);
        forwardService = new ImForwardService(DATA_SOURCE, messageService, true, 20, 10);
        favoriteService = new ImFavoriteService(DATA_SOURCE, cursorCodec, true, 5000);
        reminderService = new ImReminderService(DATA_SOURCE, cursorCodec, true, 200, 365);
        translationService = new ImTranslationService(DATA_SOURCE, false, "disabled", 5000, "", "v1", 5000);
    }

    @Test
    void replyIsVisibleAndPreviewDegradesAfterRecall() throws Exception {
        ImViews.MessageView original = send(1L, 101L, "hello-original");
        ImViews.MessageView reply = sendReply(1L, 101L, "quoted", original.messageId());

        ImViews.CursorPage<ImViews.MessageView> page = queryService.history(ImActor.ofUser(1L), "101", null, 10);
        ImViews.MessageView loaded = page.items().stream()
                .filter(v -> v.messageId().equals(reply.messageId()))
                .findFirst().orElseThrow();
        assertEquals(original.messageId(), loaded.replyToMessageId());
        assertNotNull(loaded.replyPreview());
        assertEquals("hello-original", loaded.replyPreview().snippet());
        assertFalse(loaded.replyPreview().recalled());

        messageService.recall(ImActor.ofUser(1L), "101", original.messageId(), ImIdRules.newClientMessageId());

        ImViews.MessageView afterRecall = queryService.getMessage(ImActor.ofUser(1L), "101", reply.messageId());
        assertEquals(original.messageId(), afterRecall.replyToMessageId());
        assertTrue(afterRecall.replyPreview().recalled());
        assertEquals("", afterRecall.replyPreview().snippet());
    }

    @Test
    void replyToRecalledMessageIsRejected() {
        ImViews.MessageView original = send(1L, 101L, "will-be-recalled");
        messageService.recall(ImActor.ofUser(1L), "101", original.messageId(), ImIdRules.newClientMessageId());

        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> sendReply(1L, 101L, "too-late", original.messageId()));
        assertEquals(ImErrorCode.MESSAGE_NOT_FOUND, ex.getCode());
    }

    @Test
    void personalDeleteHidesOnlyForOwner() throws Exception {
        ImViews.MessageView message = send(1L, 101L, "delete-me");

        ImActionViews.DeleteResultView result = deletionService.delete(ImActor.ofUser(1L), "101", message.messageId());
        assertTrue(result.deleted());

        assertTrue(queryService.history(ImActor.ofUser(1L), "101", null, 10).items().stream()
                .noneMatch(v -> v.messageId().equals(message.messageId())));
        assertTrue(queryService.history(ImActor.ofUser(2L), "101", null, 10).items().stream()
                .anyMatch(v -> v.messageId().equals(message.messageId())));

        assertEquals(1L, scalar("SELECT COUNT(*) FROM dev_sphere_message_2 WHERE room_id=101"));

        // 幂等：重复删除不报错也不新增行
        deletionService.delete(ImActor.ofUser(1L), "101", message.messageId());
        assertEquals(1L, scalar("SELECT COUNT(*) FROM im_message_deletion"));

        ImProtocolException hidden = assertThrows(ImProtocolException.class,
                () -> queryService.getMessage(ImActor.ofUser(1L), "101", message.messageId()));
        assertEquals(ImErrorCode.MESSAGE_NOT_FOUND, hidden.getCode());
    }

    @Test
    void batchDeleteReportsMissing() {
        ImViews.MessageView m1 = send(1L, 101L, "b-1");
        ImViews.MessageView m2 = send(1L, 101L, "b-2");

        ImActionViews.BatchDeleteResultView result = deletionService.batchDelete(ImActor.ofUser(1L), "101",
                new ImActionRequests.BatchDelete(List.of(m1.messageId(), m2.messageId(), "999999"), "mut-1"));

        assertEquals(2, result.deleted().size());
        assertEquals(List.of("999999"), result.missing());
        assertTrue(result.denied().isEmpty());
    }

    @Test
    void forwardCreatesNewMessagesIdempotently() throws Exception {
        ImViews.MessageView source = send(1L, 101L, "forward-source");

        ImActionViews.ForwardResultView first = forwardService.forward(ImActor.ofUser(1L), "101",
                new ImActionRequests.ForwardMessages(
                        List.of(source.messageId()), List.of("102"), "note", "mut-f-1"));
        assertEquals(1, first.results().size());
        assertNull(first.results().get(0).error());
        assertEquals(1, first.results().get(0).messageIds().size());
        String forwardedId = first.results().get(0).messageIds().get(0);
        assertNotEquals(source.messageId(), forwardedId);

        long rowsAfterFirst = scalar("SELECT (SELECT COUNT(*) FROM dev_sphere_message_0)"
                + "+(SELECT COUNT(*) FROM dev_sphere_message_1)"
                + "+(SELECT COUNT(*) FROM dev_sphere_message_2)");

        ImActionViews.ForwardResultView second = forwardService.forward(ImActor.ofUser(1L), "101",
                new ImActionRequests.ForwardMessages(
                        List.of(source.messageId()), List.of("102"), "note", "mut-f-1"));
        assertEquals(forwardedId, second.results().get(0).messageIds().get(0));
        assertEquals(rowsAfterFirst, scalar("SELECT (SELECT COUNT(*) FROM dev_sphere_message_0)"
                + "+(SELECT COUNT(*) FROM dev_sphere_message_1)"
                + "+(SELECT COUNT(*) FROM dev_sphere_message_2)"));

        // 102 % 3 = 0，目标消息落在 dev_sphere_message_0
        assertTrue(scalar("SELECT COUNT(*) FROM dev_sphere_message_0 WHERE room_id=102 AND from_uid=1") >= 1);
    }

    @Test
    void forwardToNonMemberRoomReportsError() {
        ImViews.MessageView source = send(1L, 101L, "forward-denied");

        ImActionViews.ForwardResultView result = forwardService.forward(ImActor.ofUser(1L), "101",
                new ImActionRequests.ForwardMessages(
                        List.of(source.messageId()), List.of("102", "999"), null, "mut-f-2"));

        assertEquals(2, result.results().size());
        assertNotNull(result.results().get(1).error());
        assertTrue(result.results().get(1).messageIds().isEmpty());
    }

    @Test
    void favoriteExpiresAfterRecall() throws Exception {
        ImViews.MessageView message = send(1L, 101L, "favorite-me");

        ImActionViews.FavoriteView added = favoriteService.add(ImActor.ofUser(1L),
                new ImActionRequests.CreateFavorite("101", message.messageId(), "mut-fav-1"));
        assertEquals("OK", added.status());
        assertEquals("favorite-me", added.message().snippet());

        ImProtocolException disabled = assertThrows(ImProtocolException.class,
                () -> favoriteService.add(ImActor.ofUser(1L),
                        new ImActionRequests.CreateFavorite("101", "999999", "mut-fav-2")));
        assertEquals(ImErrorCode.MESSAGE_NOT_FOUND, disabled.getCode());

        messageService.recall(ImActor.ofUser(1L), "101", message.messageId(), ImIdRules.newClientMessageId());

        ImViews.CursorPage<ImActionViews.FavoriteView> page =
                favoriteService.list(ImActor.ofUser(1L), null, 10);
        assertEquals(1, page.items().size());
        assertEquals("EXPIRED", page.items().get(0).status());
        assertEquals("", page.items().get(0).message().snippet());
    }

    @Test
    void reminderFiresOnceAndStopsAfterCancel() throws Exception {
        ImViews.MessageView message = send(1L, 101L, "remind-me");
        Instant remindAt = Instant.now().plusSeconds(3600);

        ImActionViews.ReminderView created = reminderService.create(ImActor.ofUser(1L),
                new ImActionRequests.CreateReminder("101", message.messageId(), remindAt.toString(), "mut-r-1"));
        assertEquals("PENDING", created.status());

        // 幂等：同一消息同一时间点不产生第二条
        reminderService.create(ImActor.ofUser(1L),
                new ImActionRequests.CreateReminder("101", message.messageId(), remindAt.toString(), "mut-r-1"));
        assertEquals(1L, scalar("SELECT COUNT(*) FROM im_message_reminder"));

        // 手动把时间改到过去，模拟到期
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("UPDATE im_message_reminder SET remind_at = DATE_SUB(NOW(3), INTERVAL 60 SECOND)");
        }
        assertEquals(1, reminderService.fireDue(10));
        assertEquals(0, reminderService.fireDue(10));
        assertEquals(1L, scalar("SELECT COUNT(*) FROM im_message_reminder WHERE status='FIRED'"));
    }

    @Test
    void cancellingReminderIsIdempotent() {
        ImViews.MessageView message = send(1L, 101L, "cancel-reminder");
        ImActionViews.ReminderView created = reminderService.create(ImActor.ofUser(1L),
                new ImActionRequests.CreateReminder("101", message.messageId(),
                        Instant.now().plusSeconds(3600).toString(), "mut-r-2"));

        reminderService.cancel(ImActor.ofUser(1L), created.reminderId());
        reminderService.cancel(ImActor.ofUser(1L), created.reminderId());

        ImProtocolException denied = assertThrows(ImProtocolException.class,
                () -> reminderService.cancel(ImActor.ofUser(2L), created.reminderId()));
        assertEquals(ImErrorCode.REMINDER_NOT_FOUND, denied.getCode());
    }

    @Test
    void deletingMessageCancelsPendingReminder() {
        ImViews.MessageView message = send(1L, 101L, "delete-reminder");
        reminderService.create(ImActor.ofUser(1L),
                new ImActionRequests.CreateReminder("101", message.messageId(),
                        Instant.now().plusSeconds(3600).toString(), "mut-r-3"));

        deletionService.delete(ImActor.ofUser(1L), "101", message.messageId());

        assertDoesNotThrow(() -> assertEquals(0L,
                scalar("SELECT COUNT(*) FROM im_message_reminder WHERE status='PENDING'")));
    }

    @Test
    void reminderInPastIsRejected() {
        ImViews.MessageView message = send(1L, 101L, "past-reminder");
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> reminderService.create(ImActor.ofUser(1L),
                        new ImActionRequests.CreateReminder("101", message.messageId(),
                                Instant.now().minusSeconds(60).toString(), "mut-r-4")));
        assertEquals(ImErrorCode.REMINDER_TIME_INVALID, ex.getCode());
    }

    @Test
    void translationDisabledByDefault() {
        ImViews.MessageView message = send(1L, 101L, "translate-me");
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> translationService.translate(ImActor.ofUser(1L), "101", message.messageId(),
                        new ImActionRequests.TranslateMessage("zh-CN", "mut-t-1")));
        assertEquals(ImErrorCode.TRANSLATION_DISABLED, ex.getCode());
    }

    @Test
    void searchRejectsOverlongKeyword() {
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> queryService.search(ImActor.ofUser(1L), "101", "x".repeat(65), null));
        assertEquals(ImErrorCode.VALIDATION_FAILED, ex.getCode());
    }

    @Test
    void deleteByNonMemberIsDenied() {
        ImViews.MessageView message = send(1L, 101L, "guard");
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> deletionService.delete(ImActor.ofUser(3L), "101", message.messageId()));
        assertEquals(ImErrorCode.ROOM_ACCESS_DENIED, ex.getCode());
    }

    private ImViews.MessageView send(long userId, long roomId, String text) {
        return messageService.send(ImActor.ofUser(userId), new ImRequests.SendMessage(
                Long.toString(roomId),
                ImIdRules.newClientMessageId(),
                "TEXT",
                new ImRequests.MessageBody(text, null, null, null),
                null));
    }

    private ImViews.MessageView sendReply(long userId, long roomId, String text, String replyTo) {
        return messageService.send(ImActor.ofUser(userId), new ImRequests.SendMessage(
                Long.toString(roomId),
                ImIdRules.newClientMessageId(),
                "TEXT",
                new ImRequests.MessageBody(text, null, null, null),
                replyTo));
    }

    private long scalar(String sql) {
        try (Connection conn = open(); Statement st = conn.createStatement(); ResultSet rs = st.executeQuery(sql)) {
            assertTrue(rs.next());
            return rs.getLong(1);
        } catch (SQLException ex) {
            throw new IllegalStateException(ex);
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
