package com.shutu.im.desktop;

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

import java.io.IOException;

@RestController
@RequiredArgsConstructor
@Tag(name = "auth-desktop")
@RequestMapping("/desktop/v1/me")
public class DesktopAvatarController {

    private final CurrentUserAvatarUploader uploader;

    @PostMapping(value = "/avatar", consumes = MediaType.MULTIPART_FORM_DATA_VALUE, produces = MediaType.APPLICATION_JSON_VALUE)
    @Operation(summary = "上传当前桌面用户头像")
    public DesktopAvatarView upload(@RequestPart("file") MultipartFile file) {
        Long userId = SecurityUser.getUserId();
        if (userId == null) {
            throw DesktopSessionException.auth("login required");
        }
        if (file == null || file.isEmpty()) {
            throw DesktopSessionException.fileEmpty("file required");
        }
        try {
            return uploader.upload(userId, file.getBytes());
        } catch (IOException ex) {
            throw DesktopSessionException.imageDecode("image read failed");
        }
    }
}
