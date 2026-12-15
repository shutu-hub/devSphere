package com.shutu.im.attachment;

import com.shutu.dto.ImAttachmentDTO;
import io.swagger.v3.oas.annotations.Hidden;
import lombok.RequiredArgsConstructor;
import org.springframework.core.io.FileSystemResource;
import org.springframework.core.io.Resource;
import org.springframework.http.HttpHeaders;
import org.springframework.http.MediaType;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.RequestHeader;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;

import java.nio.file.Path;

/**
 * 内部元数据与私有流读取。必须携带 X-Internal-Token；网关应禁止外部访问 /internal/**。
 */
@Hidden
@RestController
@RequiredArgsConstructor
@RequestMapping("/internal/im/v1/attachments")
public class InternalImAttachmentController {

    public static final String INTERNAL_TOKEN_HEADER = "X-Internal-Token";

    private final ImPrivateAttachmentService attachmentService;
    private final ImAttachmentProperties properties;

    @GetMapping("/{attachmentId}")
    public ImAttachmentDTO metadata(@PathVariable String attachmentId,
                                    @RequestParam(required = false) Long ownerUserId,
                                    @RequestHeader(value = INTERNAL_TOKEN_HEADER, required = false) String token) {
        assertInternalToken(token);
        if (ownerUserId != null) {
            return attachmentService.requireReady(attachmentId, ownerUserId);
        }
        return attachmentService.getMetadata(attachmentId);
    }

    @GetMapping("/{attachmentId}/content")
    public ResponseEntity<Resource> content(@PathVariable String attachmentId,
                                            @RequestHeader(value = INTERNAL_TOKEN_HEADER, required = false) String token) {
        assertInternalToken(token);
        ImAttachmentDTO meta = attachmentService.requireReady(attachmentId, null);
        Path path = attachmentService.openReadyContent(attachmentId);
        MediaType mediaType = meta.getMimeType() == null || meta.getMimeType().isBlank()
                ? MediaType.APPLICATION_OCTET_STREAM
                : MediaType.parseMediaType(meta.getMimeType());
        return ResponseEntity.ok()
                .header(HttpHeaders.CONTENT_DISPOSITION,
                        "attachment; filename=\"" + meta.getOriginalName() + "\"")
                .contentType(mediaType)
                .contentLength(meta.getSizeBytes() == null ? 0 : meta.getSizeBytes())
                .body(new FileSystemResource(path));
    }

    private void assertInternalToken(String token) {
        String expected = properties.getInternalToken();
        if (expected == null || expected.isBlank() || token == null || !expected.equals(token)) {
            throw ImPrivateAttachmentException.auth("internal token required");
        }
    }
}
