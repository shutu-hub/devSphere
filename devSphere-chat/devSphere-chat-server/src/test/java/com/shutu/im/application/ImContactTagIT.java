package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.migration.ImSchemaMigrator;
import com.shutu.im.protocol.ImContactRequests;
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
 * 真实 MySQL：系统标签、标签 CRUD、好友打标签、按标签过滤、越权与重名。
 */
@Testcontainers(disabledWithoutDocker = true)
class ImContactTagIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("im_tag")
            .withUsername("im")
            .withPassword("im-test-pass");

    private ImContactService contactService;
    private ImContactTagService tagService;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        try (Connection conn = open(); Statement st = conn.createStatement()) {
            st.execute("SET FOREIGN_KEY_CHECKS=0");
            for (String table : List.of(
                    "im_contact_tag_rel", "im_contact_tag",
                    "im_message_deletion", "im_message_favorite", "im_message_reminder",
                    "im_message_translation", "im_message_attachment", "im_event", "im_command",
                    "im_user_state", "im_private_attachment", "im_desktop_session",
                    "dev_sphere_message_0", "dev_sphere_message_1", "dev_sphere_message_2",
                    "dev_sphere_message_archive", "dev_sphere_user_room_relate",
                    "dev_sphere_user_friend_relate", "dev_sphere_room_friend",
                    "dev_sphere_room_group", "dev_sphere_room",
                    "im_legacy_msg_map", "im_backfill_progress")) {
                st.execute("DROP TABLE IF EXISTS " + table);
            }
            st.execute("SET FOREIGN_KEY_CHECKS=1");
            ImSchemaMigrator.applyChatBaselineAndV002toV007(conn, false);
            st.execute("""
                    INSERT INTO dev_sphere_user_friend_relate
                    (user_id, relate_id, relate_type, relationship_status)
                    VALUES (1,2,2,'ACTIVE'),(2,1,2,'ACTIVE'),(1,3,2,'ACTIVE'),(3,1,2,'ACTIVE')
                    """);
        }
        ImProtocolCodec codec = new ImProtocolCodec();
        contactService = new ImContactService(DATA_SOURCE, codec);
        tagService = new ImContactTagService(DATA_SOURCE, true, 50);
    }

    @Test
    void systemSpecialCareTagIsEnsuredOnFirstList() {
        List<ImViews.ContactTagView> tags = tagService.list(ImActor.ofUser(1L));
        assertEquals(1, tags.size());
        assertEquals(ImContactTagService.SYS_SPECIAL_CARE, tags.get(0).sysKey());
        assertEquals("特别关心", tags.get(0).name());

        // 幂等：再次 list 不会重复创建
        assertEquals(1, tagService.list(ImActor.ofUser(1L)).size());
    }

    @Test
    void createListAndUpdateTag() {
        ImViews.ContactTagView created = tagService.create(ImActor.ofUser(1L),
                new ImContactRequests.CreateContactTag("同事", "#4A90D9"));
        assertEquals("同事", created.name());
        assertEquals("#4A90D9", created.color());
        assertNull(created.sysKey());

        List<ImViews.ContactTagView> tags = tagService.list(ImActor.ofUser(1L));
        assertEquals(2, tags.size());

        ImViews.ContactTagView updated = tagService.update(ImActor.ofUser(1L), created.tagId(),
                new ImContactRequests.UpdateContactTag("旧同事", null));
        assertEquals("旧同事", updated.name());
        assertEquals("#4A90D9", updated.color());
    }

    @Test
    void duplicateNameIsRejected() {
        tagService.create(ImActor.ofUser(1L), new ImContactRequests.CreateContactTag("同事", null));
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> tagService.create(ImActor.ofUser(1L), new ImContactRequests.CreateContactTag("同事", null)));
        assertEquals(ImErrorCode.VALIDATION_FAILED, ex.getCode());
    }

    @Test
    void assignTagsAndMarkSpecialCare() {
        ImViews.ContactTagView tag = tagService.create(ImActor.ofUser(1L),
                new ImContactRequests.CreateContactTag("同事", null));
        long specialCareId = specialCareTagId(1L);

        tagService.setTags(ImActor.ofUser(1L), "2",
                new ImContactRequests.SetContactTags(List.of(tag.tagId(), Long.toString(specialCareId))));

        ImViews.ContactView contact = find(contactService.listContacts(ImActor.ofUser(1L)), "2");
        assertEquals(2, contact.tagIds().size());
        assertTrue(contact.specialCare());

        ImViews.ContactView other = find(contactService.listContacts(ImActor.ofUser(1L)), "3");
        assertTrue(other.tagIds().isEmpty());
        assertFalse(other.specialCare());
    }

    @Test
    void filterContactsByTag() {
        ImViews.ContactTagView tag = tagService.create(ImActor.ofUser(1L),
                new ImContactRequests.CreateContactTag("项目组", null));
        tagService.setTags(ImActor.ofUser(1L), "2", new ImContactRequests.SetContactTags(List.of(tag.tagId())));

        List<ImViews.ContactView> filtered = contactService.listContacts(ImActor.ofUser(1L), tag.tagId());
        assertEquals(1, filtered.size());
        assertEquals("2", filtered.get(0).userId());

        assertEquals(2, contactService.listContacts(ImActor.ofUser(1L), null).size());
    }

    @Test
    void setTagsIsFullReplace() {
        ImViews.ContactTagView a = tagService.create(ImActor.ofUser(1L),
                new ImContactRequests.CreateContactTag("A", null));
        ImViews.ContactTagView b = tagService.create(ImActor.ofUser(1L),
                new ImContactRequests.CreateContactTag("B", null));

        tagService.setTags(ImActor.ofUser(1L), "2", new ImContactRequests.SetContactTags(List.of(a.tagId())));
        tagService.setTags(ImActor.ofUser(1L), "2", new ImContactRequests.SetContactTags(List.of(b.tagId())));

        ImViews.ContactView contact = find(contactService.listContacts(ImActor.ofUser(1L)), "2");
        assertEquals(List.of(b.tagId()), contact.tagIds());
        assertEquals(1L, scalar("SELECT COUNT(*) FROM im_contact_tag_rel WHERE user_id=1 AND contact_user_id=2"));
    }

    @Test
    void taggingNonFriendIsRejected() {
        ImViews.ContactTagView tag = tagService.create(ImActor.ofUser(1L),
                new ImContactRequests.CreateContactTag("陌生人", null));
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> tagService.setTags(ImActor.ofUser(1L), "99",
                        new ImContactRequests.SetContactTags(List.of(tag.tagId()))));
        assertEquals(ImErrorCode.FRIENDSHIP_REQUIRED, ex.getCode());
    }

    @Test
    void taggingWithOthersTagIsRejected() {
        ImViews.ContactTagView otherUsersTag = tagService.create(ImActor.ofUser(2L),
                new ImContactRequests.CreateContactTag("别人的标签", null));
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> tagService.setTags(ImActor.ofUser(1L), "2",
                        new ImContactRequests.SetContactTags(List.of(otherUsersTag.tagId()))));
        assertEquals(ImErrorCode.CONTACT_TAG_NOT_FOUND, ex.getCode());
    }

    @Test
    void systemTagCannotBeDeleted() {
        long specialCareId = specialCareTagId(1L);
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> tagService.delete(ImActor.ofUser(1L), Long.toString(specialCareId)));
        assertEquals(ImErrorCode.VALIDATION_FAILED, ex.getCode());
    }

    @Test
    void deletingTagRemovesRelations() {
        ImViews.ContactTagView tag = tagService.create(ImActor.ofUser(1L),
                new ImContactRequests.CreateContactTag("临时", null));
        tagService.setTags(ImActor.ofUser(1L), "2", new ImContactRequests.SetContactTags(List.of(tag.tagId())));

        tagService.delete(ImActor.ofUser(1L), tag.tagId());

        assertEquals(0L, scalar("SELECT COUNT(*) FROM im_contact_tag_rel WHERE tag_id=" + tag.tagId()));
        assertEquals(0L, scalar("SELECT COUNT(*) FROM im_contact_tag WHERE id=" + tag.tagId()));
        assertTrue(find(contactService.listContacts(ImActor.ofUser(1L)), "2").tagIds().isEmpty());
    }

    @Test
    void unknownTagUpdateIsNotFound() {
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> tagService.update(ImActor.ofUser(1L), "999999",
                        new ImContactRequests.UpdateContactTag("x", null)));
        assertEquals(ImErrorCode.CONTACT_TAG_NOT_FOUND, ex.getCode());
    }

    @Test
    void tagLimitIsEnforced() {
        ImContactTagService limited = new ImContactTagService(DATA_SOURCE, true, 2);
        limited.list(ImActor.ofUser(5L)); // 预置系统标签
        limited.create(ImActor.ofUser(5L), new ImContactRequests.CreateContactTag("T1", null));
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> limited.create(ImActor.ofUser(5L), new ImContactRequests.CreateContactTag("T2", null)));
        assertEquals(ImErrorCode.VALIDATION_FAILED, ex.getCode());
    }

    private long specialCareTagId(long userId) {
        return tagService.list(ImActor.ofUser(userId)).stream()
                .filter(t -> ImContactTagService.SYS_SPECIAL_CARE.equals(t.sysKey()))
                .map(t -> Long.parseLong(t.tagId()))
                .findFirst().orElseThrow();
    }

    private static ImViews.ContactView find(List<ImViews.ContactView> contacts, String userId) {
        return contacts.stream().filter(c -> userId.equals(c.userId())).findFirst().orElseThrow();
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
