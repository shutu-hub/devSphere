package com.shutu.im.attachment;

import com.baomidou.mybatisplus.core.toolkit.IdWorker;
import com.shutu.dto.ImAttachmentDTO;
import lombok.RequiredArgsConstructor;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import org.springframework.web.multipart.MultipartFile;

import javax.sql.DataSource;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.DigestInputStream;
import java.security.MessageDigest;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Timestamp;
import java.time.Instant;
import java.util.HexFormat;

/**
 * IM 私有附件：服务端落盘并算哈希；客户端不可伪造 object_key / size / sha256。
 */
@Service
@RequiredArgsConstructor
public class ImPrivateAttachmentService {

    private final DataSource dataSource;
    private final ImAttachmentProperties properties;

    @Transactional(rollbackFor = Exception.class)
    public AttachmentView upload(long ownerUserId, MultipartFile file) {
        if (ownerUserId <= 0) {
            throw ImPrivateAttachmentException.auth("login required");
        }
        if (file == null || file.isEmpty()) {
            throw ImPrivateAttachmentException.validation("file required");
        }
        if (file.getSize() > properties.getMaxBytes()) {
            throw ImPrivateAttachmentException.validation("file exceeds maxBytes=" + properties.getMaxBytes());
        }

        String attachmentId = "att_" + IdWorker.getIdStr();
        String originalName = sanitizeName(file.getOriginalFilename());
        String mimeType = file.getContentType();
        String objectKey = ownerUserId + "/" + attachmentId;
        Path dest = resolvePath(objectKey);

        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            insertUploading(conn, attachmentId, ownerUserId, objectKey, originalName, mimeType);

            long size;
            String sha256;
            try {
                Files.createDirectories(dest.getParent());
                MessageDigest digest = MessageDigest.getInstance("SHA-256");
                try (InputStream in = file.getInputStream();
                     DigestInputStream din = new DigestInputStream(in, digest);
                     OutputStream out = Files.newOutputStream(dest)) {
                    size = din.transferTo(out);
                }
                if (size > properties.getMaxBytes()) {
                    Files.deleteIfExists(dest);
                    markFailed(conn, attachmentId);
                    throw ImPrivateAttachmentException.validation("file exceeds maxBytes");
                }
                sha256 = HexFormat.of().formatHex(digest.digest());
            } catch (ImPrivateAttachmentException ex) {
                throw ex;
            } catch (Exception ex) {
                markFailed(conn, attachmentId);
                Files.deleteIfExists(dest);
                throw ImPrivateAttachmentException.unavailable("upload failed: " + ex.getMessage());
            }

            markReady(conn, attachmentId, size, sha256);
            return new AttachmentView(attachmentId, originalName, mimeType, size, sha256, "READY");
        } catch (SQLException | IOException e) {
            throw ImPrivateAttachmentException.unavailable("upload failed: " + e.getMessage());
        }
    }

    public ImAttachmentDTO requireReady(String attachmentId, Long expectedOwnerUserId) {
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            ImAttachmentDTO dto = load(conn, attachmentId);
            if (dto == null) {
                throw ImPrivateAttachmentException.notFound("attachment not found");
            }
            if (expectedOwnerUserId != null
                    && !expectedOwnerUserId.toString().equals(dto.getOwnerUserId())) {
                throw ImPrivateAttachmentException.accessDenied("attachment owner mismatch");
            }
            if (!"READY".equalsIgnoreCase(dto.getStatus())) {
                throw ImPrivateAttachmentException.notReady("attachment status=" + dto.getStatus());
            }
            return dto;
        } catch (SQLException e) {
            throw ImPrivateAttachmentException.unavailable("load attachment failed");
        }
    }

    public ImAttachmentDTO getMetadata(String attachmentId) {
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ensureTable(conn);
            ImAttachmentDTO dto = load(conn, attachmentId);
            if (dto == null) {
                throw ImPrivateAttachmentException.notFound("attachment not found");
            }
            return dto;
        } catch (SQLException e) {
            throw ImPrivateAttachmentException.unavailable("load attachment failed");
        }
    }

    public Path openReadyContent(String attachmentId) {
        ImAttachmentDTO dto = requireReady(attachmentId, null);
        Path path = resolvePath(dto.getObjectKey());
        if (!Files.isRegularFile(path)) {
            throw ImPrivateAttachmentException.unavailable("attachment blob missing");
        }
        return path;
    }

    private void insertUploading(Connection conn, String attachmentId, long ownerUserId,
                                 String objectKey, String originalName, String mimeType) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                INSERT INTO im_private_attachment(
                  attachment_id, owner_user_id, object_key, original_name, mime_type,
                  size_bytes, storage_backend, status, created_at)
                VALUES (?,?,?,?,?,0,'LOCAL','UPLOADING',?)
                """)) {
            ps.setString(1, attachmentId);
            ps.setLong(2, ownerUserId);
            ps.setString(3, objectKey);
            ps.setString(4, originalName);
            ps.setString(5, mimeType);
            ps.setTimestamp(6, Timestamp.from(Instant.now()));
            ps.executeUpdate();
        }
    }

    private void markReady(Connection conn, String attachmentId, long size, String sha256) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_private_attachment
                SET size_bytes=?, sha256=?, status='READY', completed_at=?
                WHERE attachment_id=? AND status='UPLOADING'
                """)) {
            ps.setLong(1, size);
            ps.setString(2, sha256);
            ps.setTimestamp(3, Timestamp.from(Instant.now()));
            ps.setString(4, attachmentId);
            if (ps.executeUpdate() != 1) {
                throw ImPrivateAttachmentException.unavailable("mark READY failed");
            }
        }
    }

    private void markFailed(Connection conn, String attachmentId) {
        try (PreparedStatement ps = conn.prepareStatement("""
                UPDATE im_private_attachment SET status='FAILED' WHERE attachment_id=?
                """)) {
            ps.setString(1, attachmentId);
            ps.executeUpdate();
        } catch (SQLException ignored) {
            // best-effort
        }
    }

    private ImAttachmentDTO load(Connection conn, String attachmentId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT attachment_id, owner_user_id, object_key, original_name, mime_type,
                       size_bytes, sha256, storage_backend, status, created_at, completed_at
                FROM im_private_attachment WHERE attachment_id=? LIMIT 1
                """)) {
            ps.setString(1, attachmentId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return null;
                }
                ImAttachmentDTO dto = new ImAttachmentDTO();
                dto.setAttachmentId(rs.getString("attachment_id"));
                dto.setOwnerUserId(Long.toString(rs.getLong("owner_user_id")));
                dto.setObjectKey(rs.getString("object_key"));
                dto.setOriginalName(rs.getString("original_name"));
                dto.setMimeType(rs.getString("mime_type"));
                dto.setSizeBytes(rs.getLong("size_bytes"));
                dto.setSha256(rs.getString("sha256"));
                dto.setStorageBackend(rs.getString("storage_backend"));
                dto.setStatus(rs.getString("status"));
                Timestamp created = rs.getTimestamp("created_at");
                Timestamp completed = rs.getTimestamp("completed_at");
                dto.setCreatedAt(created == null ? null : created.toInstant().toString());
                dto.setCompletedAt(completed == null ? null : completed.toInstant().toString());
                return dto;
            }
        }
    }

    private Path resolvePath(String objectKey) {
        Path root = Path.of(properties.getLocalRoot()).toAbsolutePath().normalize();
        Path resolved = root.resolve(objectKey).normalize();
        if (!resolved.startsWith(root)) {
            throw ImPrivateAttachmentException.validation("invalid object key");
        }
        return resolved;
    }

    private void ensureTable(Connection conn) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement(
                "SELECT 1 FROM information_schema.tables WHERE table_schema=DATABASE() AND table_name='im_private_attachment'")) {
            try (ResultSet rs = ps.executeQuery()) {
                if (rs.next()) {
                    return;
                }
            }
        }
        try (var st = conn.createStatement()) {
            st.execute("""
                    CREATE TABLE IF NOT EXISTS im_private_attachment (
                      attachment_id VARCHAR(64) NOT NULL,
                      owner_user_id BIGINT NOT NULL,
                      object_key VARCHAR(512) NOT NULL,
                      original_name VARCHAR(256) NOT NULL,
                      mime_type VARCHAR(128) NULL,
                      size_bytes BIGINT NOT NULL DEFAULT 0,
                      sha256 CHAR(64) NULL,
                      storage_backend VARCHAR(32) NOT NULL DEFAULT 'LOCAL',
                      status VARCHAR(32) NOT NULL,
                      created_at DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
                      completed_at DATETIME(3) NULL,
                      PRIMARY KEY (attachment_id),
                      KEY idx_owner_status (owner_user_id, status),
                      KEY idx_object_key (object_key)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4
                    """);
        }
    }

    private static String sanitizeName(String name) {
        if (name == null || name.isBlank()) {
            return "file.bin";
        }
        String base = Path.of(name).getFileName().toString();
        if (base.length() > 240) {
            return base.substring(0, 240);
        }
        return base;
    }

    public record AttachmentView(
            String attachmentId,
            String name,
            String mimeType,
            long sizeBytes,
            String sha256,
            String status
    ) {
    }
}
