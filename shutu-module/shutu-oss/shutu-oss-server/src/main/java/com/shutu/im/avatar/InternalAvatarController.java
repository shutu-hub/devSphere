package com.shutu.im.avatar;

import com.shutu.dto.AvatarStoredDTO;
import com.shutu.im.attachment.ImAttachmentProperties;
import com.shutu.im.attachment.InternalImAttachmentController;
import io.swagger.v3.oas.annotations.Hidden;
import lombok.RequiredArgsConstructor;
import org.springframework.http.MediaType;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.DeleteMapping;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestHeader;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RequestPart;
import org.springframework.web.bind.annotation.RestController;
import org.springframework.web.multipart.MultipartFile;

/**
 * 认证服务上传头像的内部入口。必须携带 X-Internal-Token。网关拒绝 /internal/。
 */
@Hidden
@RestController
@RequiredArgsConstructor
@RequestMapping("/internal/im/v1/avatars")
public class InternalAvatarController {

    private final AvatarObjectStorage storage;
    private final ImAttachmentProperties properties;

    @PostMapping(consumes = MediaType.MULTIPART_FORM_DATA_VALUE)
    public AvatarStoredDTO store(@RequestPart("file") MultipartFile file,
                                 @RequestParam("userId") long userId,
                                 @RequestParam(value = "extension", required = false) String extension,
                                 @RequestParam(value = "contentType", required = false) String contentType,
                                 @RequestHeader(value = InternalImAttachmentController.INTERNAL_TOKEN_HEADER, required = false) String token) {
        assertToken(token);
        if (contentType != null && contentType.length() > 100) {
            throw AvatarStorageException.invalid("content type is invalid");
        }
        return storage.store(userId, file, extension);
    }

    @DeleteMapping
    public ResponseEntity<Void> delete(@RequestParam("userId") long userId,
                                       @RequestParam("objectKey") String objectKey,
                                       @RequestHeader(value = InternalImAttachmentController.INTERNAL_TOKEN_HEADER, required = false) String token) {
        assertToken(token);
        storage.delete(userId, objectKey);
        return ResponseEntity.noContent().build();
    }

    private void assertToken(String token) {
        String expected = properties.getInternalToken();
        if (expected == null || expected.isBlank() || token == null || !expected.equals(token)) {
            throw AvatarStorageException.auth("internal token required");
        }
    }
}
