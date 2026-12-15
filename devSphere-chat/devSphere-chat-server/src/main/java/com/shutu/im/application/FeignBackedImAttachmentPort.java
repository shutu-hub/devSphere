package com.shutu.im.application;

import com.shutu.dto.ImAttachmentDTO;
import com.shutu.feign.ImAttachmentFeignClient;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import lombok.RequiredArgsConstructor;
import org.springframework.beans.factory.ObjectProvider;
import org.springframework.context.annotation.Primary;
import org.springframework.stereotype.Component;

import java.sql.Connection;
import java.sql.SQLException;
import java.util.List;

/**
 * 优先走 OSS Feign 内部元数据；不可用时回退本地表（单库联调）。
 */
@Primary
@Component
@RequiredArgsConstructor
public class FeignBackedImAttachmentPort implements ImAttachmentPort {

    private final ObjectProvider<ImAttachmentFeignClient> feignClient;
    private final LocalImAttachmentPort localPort;

    @Override
    public void assertReadyOwnedAttachments(Connection conn, long ownerUserId, List<ImRequests.AttachmentRef> refs)
            throws SQLException {
        if (refs == null || refs.isEmpty()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "attachments required");
        }
        if (refs.size() > 9) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "too many attachments");
        }
        ImAttachmentFeignClient client = feignClient.getIfAvailable();
        if (client == null) {
            localPort.assertReadyOwnedAttachments(conn, ownerUserId, refs);
            return;
        }
        try {
            boolean anyMissing = false;
            for (ImRequests.AttachmentRef ref : refs) {
                if (ref == null || ref.attachmentId() == null || ref.attachmentId().isBlank()) {
                    throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "attachmentId required");
                }
                ImAttachmentDTO dto = client.getMetadata(ref.attachmentId().trim(), ownerUserId);
                if (dto == null) {
                    anyMissing = true;
                    break;
                }
                if (!Long.toString(ownerUserId).equals(dto.getOwnerUserId())) {
                    throw new ImProtocolException(ImErrorCode.ATTACHMENT_ACCESS_DENIED, "attachment owner mismatch");
                }
                if (!"READY".equalsIgnoreCase(dto.getStatus())) {
                    throw new ImProtocolException(ImErrorCode.ATTACHMENT_NOT_READY, "attachment status=" + dto.getStatus());
                }
            }
            if (anyMissing) {
                localPort.assertReadyOwnedAttachments(conn, ownerUserId, refs);
            }
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (RuntimeException ex) {
            // Feign/网络故障时回退本地表（单库联调）
            localPort.assertReadyOwnedAttachments(conn, ownerUserId, refs);
        }
    }
}
