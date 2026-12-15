package com.shutu.im.attachment;

import com.shutu.commons.security.user.SecurityUser;
import io.swagger.v3.oas.annotations.Operation;
import io.swagger.v3.oas.annotations.tags.Tag;
import lombok.RequiredArgsConstructor;
import org.springframework.http.MediaType;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestPart;
import org.springframework.web.bind.annotation.RestController;
import org.springframework.web.multipart.MultipartFile;

@RestController
@RequiredArgsConstructor
@Tag(name = "attachments")
@RequestMapping("/oss/im/v1/attachments")
public class ImPrivateAttachmentController {

    private final ImPrivateAttachmentService attachmentService;

    @PostMapping(consumes = MediaType.MULTIPART_FORM_DATA_VALUE)
    @Operation(summary = "私有附件流式上传 → status=READY")
    public ImPrivateAttachmentService.AttachmentView upload(@RequestPart("file") MultipartFile file) {
        Long userId = SecurityUser.getUserId();
        if (userId == null) {
            throw ImPrivateAttachmentException.auth("login required");
        }
        return attachmentService.upload(userId, file);
    }
}
