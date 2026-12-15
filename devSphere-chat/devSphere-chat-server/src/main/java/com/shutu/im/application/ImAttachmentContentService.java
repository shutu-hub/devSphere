package com.shutu.im.application;

import com.shutu.dto.ImAttachmentDTO;
import com.shutu.feign.ImAttachmentFeignClient;
import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;
import lombok.RequiredArgsConstructor;
import org.springframework.beans.factory.ObjectProvider;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.core.io.FileSystemResource;
import org.springframework.core.io.Resource;
import org.springframework.http.HttpHeaders;
import org.springframework.http.MediaType;
import org.springframework.http.ResponseEntity;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;
import org.springframework.web.client.RestClient;

import javax.sql.DataSource;
import java.nio.file.Files;
import java.nio.file.Path;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;

/**
 * 聊天侧鉴权后代理私有附件内容：房间成员 + 消息附件引用；优先本地共享目录，否则拉 OSS 内部流。
 */
@Service
@RequiredArgsConstructor
public class ImAttachmentContentService {

    private final DataSource dataSource;
    private final ObjectProvider<ImAttachmentFeignClient> feignClient;

    @Value("${im.attachment.local-root:}")
    private String localRoot;

    @Value("${im.attachment.oss-content-base-url:}")
    private String ossContentBaseUrl;

    @Value("${im.attachment.internal-token:}")
    private String ossInternalToken;

    public ResponseEntity<Resource> download(ImActor actor, String roomIdStr, String attachmentId) {
        if (attachmentId == null || attachmentId.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "attachmentId required");
        }
        long roomId;
        try {
            roomId = Long.parseLong(roomIdStr);
        } catch (NumberFormatException e) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "roomId invalid");
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImAccessPolicy.requireReadableRoom(conn, roomId, actor.userId());
            long minVisible = minVisibleSeq(conn, roomId, actor.userId());
            if (!attachmentVisibleInRoom(conn, roomId, attachmentId.trim(), minVisible)) {
                throw new ImProtocolException(ImErrorCode.ATTACHMENT_ACCESS_DENIED,
                        "attachment not visible in room");
            }
        } catch (SQLException e) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "attachment auth failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }

        ImAttachmentDTO meta = resolveMeta(attachmentId.trim());
        if (meta == null || !"READY".equalsIgnoreCase(meta.getStatus())) {
            throw new ImProtocolException(ImErrorCode.ATTACHMENT_NOT_READY, "attachment not ready");
        }

        MediaType mediaType = meta.getMimeType() == null || meta.getMimeType().isBlank()
                ? MediaType.APPLICATION_OCTET_STREAM
                : MediaType.parseMediaType(meta.getMimeType());

        if (localRoot != null && !localRoot.isBlank() && meta.getObjectKey() != null) {
            Path root = Path.of(localRoot).toAbsolutePath().normalize();
            Path file = root.resolve(meta.getObjectKey()).normalize();
            if (!file.startsWith(root) || !Files.isRegularFile(file)) {
                throw new ImProtocolException(ImErrorCode.ATTACHMENT_NOT_FOUND, "attachment blob missing");
            }
            return ResponseEntity.ok()
                    .header(HttpHeaders.CONTENT_DISPOSITION,
                            "attachment; filename=\"" + meta.getOriginalName() + "\"")
                    .contentType(mediaType)
                    .contentLength(meta.getSizeBytes() == null ? 0 : meta.getSizeBytes())
                    .body(new FileSystemResource(file));
        }

        if (ossContentBaseUrl == null || ossContentBaseUrl.isBlank()) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE,
                    "im.attachment.local-root or oss-content-base-url required");
        }
        var spec = RestClient.create()
                .get()
                .uri(ossContentBaseUrl.replaceAll("/$", "") + "/internal/im/v1/attachments/{id}/content",
                        attachmentId.trim());
        if (ossInternalToken != null && !ossInternalToken.isBlank()) {
            spec = spec.header("X-Internal-Token", ossInternalToken);
        }
        byte[] bytes = spec.retrieve().body(byte[].class);
        if (bytes == null) {
            throw new ImProtocolException(ImErrorCode.ATTACHMENT_NOT_FOUND, "empty content");
        }
        return ResponseEntity.ok()
                .header(HttpHeaders.CONTENT_DISPOSITION,
                        "attachment; filename=\"" + meta.getOriginalName() + "\"")
                .contentType(mediaType)
                .contentLength(bytes.length)
                .body(new org.springframework.core.io.ByteArrayResource(bytes));
    }

    private ImAttachmentDTO resolveMeta(String attachmentId) {
        ImAttachmentFeignClient client = feignClient.getIfAvailable();
        if (client != null) {
            ImAttachmentDTO dto = client.getMetadata(attachmentId, null);
            if (dto != null) {
                return dto;
            }
        }
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT attachment_id, owner_user_id, object_key, original_name, mime_type,
                       size_bytes, sha256, storage_backend, status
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
                return dto;
            }
        } catch (SQLException e) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "load attachment meta failed");
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    /**
     * 附件须挂在房间消息上，且消息对当前用户可见（room_seq &gt; minVisible、未撤回）。
     */
    private boolean attachmentVisibleInRoom(Connection conn, long roomId, String attachmentId, long minVisible)
            throws SQLException {
        String table = com.shutu.im.persistence.ImMessageTables.resolve(conn, roomId);
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT m.room_seq, m.recalled_at
                FROM im_message_attachment a
                JOIN %s m ON m.room_id=a.room_id AND m.server_msg_id=a.message_id
                WHERE a.room_id=? AND a.attachment_id=? LIMIT 1
                """.formatted(table))) {
            ps.setLong(1, roomId);
            ps.setString(2, attachmentId);
            try (ResultSet rs = ps.executeQuery()) {
                if (!rs.next()) {
                    return false;
                }
                long seq = rs.getLong("room_seq");
                return seq > minVisible && rs.getTimestamp("recalled_at") == null;
            }
        }
    }

    private long minVisibleSeq(Connection conn, long roomId, long userId) throws SQLException {
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT COALESCE(min_visible_seq,0) FROM dev_sphere_user_room_relate
                WHERE room_id=? AND user_id=? LIMIT 1
                """)) {
            ps.setLong(1, roomId);
            ps.setLong(2, userId);
            try (ResultSet rs = ps.executeQuery()) {
                return rs.next() ? rs.getLong(1) : 0L;
            }
        }
    }
}
