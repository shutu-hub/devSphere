package com.shutu.im.avatar;

import com.shutu.cloud.CloudStorageConfig;
import com.shutu.dto.AvatarStoredDTO;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.stereotype.Service;
import org.springframework.web.multipart.MultipartFile;

import java.io.IOException;

@Slf4j
@Service
@RequiredArgsConstructor
public class AvatarObjectStorage {

    private final AvatarStorageProperties properties;
    private final OssFactoryMinioAvatarClient clients;

    public AvatarStoredDTO store(long userId, MultipartFile file, String extension) {
        byte[] data;
        try {
            data = file == null ? null : file.getBytes();
        } catch (IOException ex) {
            throw AvatarStorageException.invalid("file required");
        }
        return store(clients.open(), userId, data, extension);
    }

    public void delete(long userId, String objectKey) {
        delete(clients.open(), userId, objectKey);
    }

    AvatarStoredDTO store(MinioAvatarClient client, long userId, byte[] data, String extension) {
        if (userId <= 0) {
            throw AvatarStorageException.auth("user required");
        }
        String detected = AvatarPayloads.requireImage(data, extension, properties.getMaxBytes());
        String contentType = AvatarPayloads.contentType(detected);
        CloudStorageConfig config = client.config();
        String base;
        try {
            base = AvatarObjectKeys.publicBase(
                    properties.getPublicBaseUrl(),
                    config.getMinioPublicEndPoint(),
                    config.getMinioEndPoint(),
                    config.getMinioBucketName());
        } catch (IllegalArgumentException ex) {
            log.warn("avatar public url rejected");
            throw AvatarStorageException.unavailable("avatar public base url is not configured");
        }
        try {
            client.ensureBucket();
            if (properties.isApplyPublicPrefixPolicy()) {
                applyPolicy(client, config);
            }
            String objectKey = AvatarObjectKeys.objectKey(config.getMinioPrefix(), userId, detected);
            client.put(objectKey, data, contentType);
            AvatarStoredDTO dto = new AvatarStoredDTO();
            dto.setObjectKey(objectKey);
            dto.setPublicUrl(AvatarObjectKeys.publicUrl(base, objectKey));
            dto.setContentType(contentType);
            dto.setSizeBytes((long) data.length);
            return dto;
        } catch (AvatarStorageException ex) {
            throw ex;
        } catch (RuntimeException ex) {
            log.warn("avatar object store failed type={}", ex.getClass().getSimpleName());
            throw AvatarStorageException.unavailable("avatar storage unavailable");
        }
    }

    void delete(MinioAvatarClient client, long userId, String objectKey) {
        CloudStorageConfig config = client.config();
        if (!AvatarObjectKeys.deletable(config.getMinioPrefix(), userId, objectKey)) {
            throw AvatarStorageException.invalid("object is not an avatar owned by this user");
        }
        try {
            client.remove(objectKey);
        } catch (RuntimeException ex) {
            log.warn("avatar object delete failed userId={}", userId);
            throw AvatarStorageException.unavailable("avatar storage unavailable");
        }
    }

    private void applyPolicy(MinioAvatarClient client, CloudStorageConfig config) {
        String avatarPrefix = AvatarObjectKeys.avatarPrefix(config.getMinioPrefix());
        String existing = client.getBucketPolicy();
        String merged;
        try {
            merged = AvatarBucketPolicy.merge(existing, config.getMinioBucketName(), avatarPrefix);
        } catch (IllegalArgumentException ex) {
            throw AvatarStorageException.unavailable("avatar read policy was not applied");
        }
        if (existing == null) {
            existing = "";
        }
        if (!merged.equals(existing)) {
            client.setBucketPolicy(merged);
        }
    }
}
