package com.shutu.im.desktop;

import com.shutu.model.dto.SysUserDTO;
import com.shutu.service.SysUserService;
import com.shutu.service.SysUserTokenService;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.stereotype.Service;

/**
 * 先上传对象，再短事务更新当前用户头像。上传失败不写库；写库失败只清理本次新对象。
 * 并发上传各自使用新对象名，后写入的 head_url 生效，不删除另一请求已经保存的头像。
 */
@Slf4j
@Service
@RequiredArgsConstructor
public class DesktopAvatarService implements CurrentUserAvatarUploader {

    private final AvatarImageValidator validator;
    private final AvatarStorageClient storage;
    private final SysUserService sysUserService;
    private final DesktopSessionService desktopSessionService;
    private final SysUserTokenService sysUserTokenService;
    private final AvatarOrphanLog orphanLog;

    @Override
    public DesktopAvatarView upload(long userId, byte[] data) {
        ValidatedAvatarImage image = validator.validate(data);
        AvatarStored stored = storage.store(userId, image.bytes(), image.extension(), image.contentType());
        String persisted;
        try {
            persisted = sysUserService.updateOwnHeadUrl(userId, stored.publicUrl());
        } catch (RuntimeException ex) {
            log.warn("avatar database update failed userId={}", userId);
            compensate(userId, stored.objectKey());
            throw DesktopSessionException.updateFailed("avatar update failed");
        }
        if (persisted == null || persisted.isBlank()) {
            compensate(userId, stored.objectKey());
            throw DesktopSessionException.userMissing("user not found");
        }
        refreshCaches(userId, persisted);
        return new DesktopAvatarView(Long.toString(userId), persisted);
    }

    private void refreshCaches(long userId, String headUrl) {
        try {
            desktopSessionService.refreshCachedHeadUrl(userId, headUrl);
        } catch (RuntimeException ex) {
            log.warn("desktop avatar cache refresh failed userId={}", userId);
        }
        try {
            sysUserTokenService.updateCacheAuthByUserId(userId);
        } catch (RuntimeException ex) {
            log.warn("admin token avatar cache refresh failed userId={}", userId);
        }
    }

    private void compensate(long userId, String objectKey) {
        if (objectKey == null || objectKey.isBlank()) {
            return;
        }
        if (AvatarUrls.pointsAt(currentHeadUrl(userId), objectKey)) {
            log.warn("skip avatar compensation because object is the current head userId={}", userId);
            return;
        }
        try {
            storage.delete(userId, objectKey);
        } catch (RuntimeException ex) {
            orphanLog.record(userId, objectKey, "delete failed");
        }
    }

    private String currentHeadUrl(long userId) {
        try {
            SysUserDTO dto = sysUserService.get(userId);
            return dto == null ? null : dto.getHeadUrl();
        } catch (RuntimeException ex) {
            return null;
        }
    }
}
