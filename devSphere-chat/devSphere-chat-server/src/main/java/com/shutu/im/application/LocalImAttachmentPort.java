package com.shutu.im.application;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import org.springframework.stereotype.Component;

import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.util.List;

/**
 * 基于 im_private_attachment 的本地校验。OSS 远程实现就绪前使用。
 */
@Component
public class LocalImAttachmentPort implements ImAttachmentPort {

    @Override
    public void assertReadyOwnedAttachments(Connection conn, long ownerUserId, List<ImRequests.AttachmentRef> refs)
            throws SQLException {
        if (refs == null || refs.isEmpty()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "attachments required");
        }
        if (refs.size() > 9) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "too many attachments");
        }
        for (ImRequests.AttachmentRef ref : refs) {
            if (ref == null || ref.attachmentId() == null || ref.attachmentId().isBlank()) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "attachmentId required");
            }
            try (PreparedStatement ps = conn.prepareStatement("""
                    SELECT owner_user_id, status FROM im_private_attachment
                    WHERE attachment_id=? LIMIT 1
                    """)) {
                ps.setString(1, ref.attachmentId().trim());
                try (ResultSet rs = ps.executeQuery()) {
                    if (!rs.next()) {
                        throw new ImProtocolException(ImErrorCode.ATTACHMENT_ACCESS_DENIED,
                                "attachment not found: " + ref.attachmentId());
                    }
                    long owner = rs.getLong("owner_user_id");
                    String status = rs.getString("status");
                    if (owner != ownerUserId) {
                        throw new ImProtocolException(ImErrorCode.ATTACHMENT_ACCESS_DENIED,
                                "attachment owner mismatch");
                    }
                    if (!"READY".equalsIgnoreCase(status)) {
                        throw new ImProtocolException(ImErrorCode.ATTACHMENT_NOT_READY,
                                "attachment status=" + status);
                    }
                }
            }
        }
    }
}
