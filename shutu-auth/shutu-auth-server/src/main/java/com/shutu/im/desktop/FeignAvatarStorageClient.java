package com.shutu.im.desktop;

import com.shutu.dto.AvatarStoredDTO;
import com.shutu.feign.AvatarStorageFeignClient;
import feign.FeignException;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.stereotype.Component;

@Slf4j
@Component
@RequiredArgsConstructor
public class FeignAvatarStorageClient implements AvatarStorageClient {

    private final AvatarStorageFeignClient feign;

    @Override
    public AvatarStored store(long userId, byte[] data, String extension, String contentType) {
        try {
            AvatarStoredDTO stored = feign.store(
                    new ByteArrayMultipartFile("avatar." + extension, contentType, data),
                    userId,
                    extension,
                    contentType);
            if (stored == null || stored.getPublicUrl() == null || stored.getPublicUrl().isBlank()
                    || stored.getObjectKey() == null || stored.getObjectKey().isBlank()) {
                throw DesktopSessionException.storage("avatar storage returned no object");
            }
            return new AvatarStored(stored.getObjectKey(), stored.getPublicUrl());
        } catch (DesktopSessionException ex) {
            throw ex;
        } catch (FeignException ex) {
            log.warn("avatar storage call failed status={}", ex.status());
            throw map(ex.status());
        } catch (RuntimeException ex) {
            log.warn("avatar storage call failed type={}", ex.getClass().getSimpleName());
            throw DesktopSessionException.storage("avatar storage unavailable");
        }
    }

    @Override
    public void delete(long userId, String objectKey) {
        try {
            feign.delete(userId, objectKey);
        } catch (RuntimeException ex) {
            log.warn("avatar compensation delete failed userId={} type={}", userId, ex.getClass().getSimpleName());
            throw new IllegalStateException("avatar delete failed");
        }
    }

    private static DesktopSessionException map(int status) {
        return switch (status) {
            case 413 -> DesktopSessionException.fileTooLarge("file exceeds max size");
            case 415 -> DesktopSessionException.unsupportedMedia("only jpeg, png and webp images are allowed");
            case 400 -> DesktopSessionException.imageDecode("image rejected by storage");
            default -> DesktopSessionException.storage("avatar storage unavailable");
        };
    }
}
