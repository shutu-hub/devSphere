package com.shutu.im.attachment;

import com.shutu.dto.ImAttachmentDTO;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;
import org.springframework.jdbc.datasource.DriverManagerDataSource;
import org.springframework.mock.web.MockMultipartFile;
import org.testcontainers.containers.MySQLContainer;
import org.testcontainers.junit.jupiter.Container;
import org.testcontainers.junit.jupiter.Testcontainers;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.Statement;
import java.util.Properties;

import static org.junit.jupiter.api.Assertions.*;

@Testcontainers(disabledWithoutDocker = true)
class ImPrivateAttachmentServiceIT {

    @Container
    @SuppressWarnings("resource")
    static MySQLContainer<?> MYSQL = new MySQLContainer<>("mysql:8.0")
            .withDatabaseName("oss_im")
            .withUsername("im")
            .withPassword("im-test-pass");

    @TempDir
    Path tempDir;

    private ImPrivateAttachmentService service;

    @BeforeEach
    void setUp() throws Exception {
        assertTrue(MYSQL.isRunning());
        Properties props = new Properties();
        props.setProperty("user", MYSQL.getUsername());
        props.setProperty("password", MYSQL.getPassword());
        props.setProperty("useSSL", "false");
        props.setProperty("allowPublicKeyRetrieval", "true");
        try (Connection conn = DriverManager.getConnection(MYSQL.getJdbcUrl(), props);
             Statement st = conn.createStatement()) {
            st.execute("DROP TABLE IF EXISTS im_private_attachment");
        }

        DriverManagerDataSource ds = new DriverManagerDataSource();
        ds.setUrl(MYSQL.getJdbcUrl());
        ds.setUsername(MYSQL.getUsername());
        ds.setPassword(MYSQL.getPassword());
        ds.setDriverClassName("com.mysql.cj.jdbc.Driver");

        ImAttachmentProperties propsCfg = new ImAttachmentProperties();
        propsCfg.setLocalRoot(tempDir.toString());
        propsCfg.setMaxBytes(1024);
        service = new ImPrivateAttachmentService(ds, propsCfg);
    }

    @Test
    void uploadReadyOwnerCheckAndRejectOversize() throws Exception {
        MockMultipartFile file = new MockMultipartFile(
                "file", "hello.txt", "text/plain", "hello-im".getBytes(StandardCharsets.UTF_8));
        ImPrivateAttachmentService.AttachmentView view = service.upload(42L, file);
        assertEquals("READY", view.status());
        assertEquals("hello.txt", view.name());
        assertEquals(8, view.sizeBytes());
        assertEquals(64, view.sha256().length());
        assertTrue(Files.isRegularFile(tempDir.resolve("42").resolve(view.attachmentId())));

        ImAttachmentDTO meta = service.requireReady(view.attachmentId(), 42L);
        assertEquals("42", meta.getOwnerUserId());
        assertEquals(view.sha256(), meta.getSha256());

        ImPrivateAttachmentException denied = assertThrows(ImPrivateAttachmentException.class,
                () -> service.requireReady(view.attachmentId(), 99L));
        assertEquals("ATTACHMENT_ACCESS_DENIED", denied.getCode());

        byte[] big = new byte[2048];
        MockMultipartFile huge = new MockMultipartFile("file", "big.bin", "application/octet-stream", big);
        ImPrivateAttachmentException tooBig = assertThrows(ImPrivateAttachmentException.class,
                () -> service.upload(42L, huge));
        assertEquals("VALIDATION_FAILED", tooBig.getCode());
    }
}
