package com.shutu.im.avatar;

import com.shutu.cloud.CloudStorageConfig;
import com.shutu.dto.AvatarStoredDTO;
import org.junit.jupiter.api.Test;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicReference;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

class AvatarObjectStorageTest {

    @Test
    void storesValidatedImageAndBuildsPublicUrl() {
        FakeClient client = new FakeClient();
        AvatarStorageProperties properties = new AvatarStorageProperties();
        properties.setPublicBaseUrl("https://cdn.example.com/devsphere");
        properties.setApplyPublicPrefixPolicy(true);
        AvatarObjectStorage storage = new AvatarObjectStorage(properties, new OssFactoryMinioAvatarClient());

        byte[] png = tinyPng();
        AvatarStoredDTO dto = storage.store(client, 7L, png, "png");

        assertTrue(dto.getObjectKey().startsWith("upload/avatars/7/"));
        assertTrue(dto.getPublicUrl().startsWith("https://cdn.example.com/devsphere/"));
        assertEquals("image/png", dto.getContentType());
        assertEquals(1, client.puts.size());
        assertTrue(client.policyValue.contains(AvatarBucketPolicy.SID));
    }

    @Test
    void rejectsNonImageAndForeignDeletes() {
        FakeClient client = new FakeClient();
        AvatarStorageProperties properties = new AvatarStorageProperties();
        properties.setPublicBaseUrl("https://cdn.example.com/devsphere");
        AvatarObjectStorage storage = new AvatarObjectStorage(properties, new OssFactoryMinioAvatarClient());

        assertEquals("UNSUPPORTED_MEDIA_TYPE", assertThrows(AvatarStorageException.class,
                () -> storage.store(client, 7L, "not-image".getBytes(StandardCharsets.UTF_8), "png")).getCode());
        assertEquals("VALIDATION_FAILED", assertThrows(AvatarStorageException.class,
                () -> storage.delete(client, 7L, "upload/avatars/8/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png")).getCode());
    }

    @Test
    void storageUnavailableDoesNotClaimSuccess() {
        FakeClient client = new FakeClient();
        client.failPut = true;
        AvatarStorageProperties properties = new AvatarStorageProperties();
        properties.setPublicBaseUrl("https://cdn.example.com/devsphere");
        properties.setApplyPublicPrefixPolicy(false);
        AvatarObjectStorage storage = new AvatarObjectStorage(properties, new OssFactoryMinioAvatarClient());

        assertEquals("STORAGE_UNAVAILABLE", assertThrows(AvatarStorageException.class,
                () -> storage.store(client, 7L, tinyPng(), "png")).getCode());
        assertTrue(client.puts.isEmpty());
    }

    private static byte[] tinyPng() {
        return new byte[] {
                (byte) 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
                0, 0, 0, 13, 'I', 'H', 'D', 'R',
                0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0, 0, 0, 0
        };
    }

    private static final class FakeClient implements MinioAvatarClient {
        final CloudStorageConfig config = new CloudStorageConfig();
        final List<String> puts = new ArrayList<>();
        final AtomicReference<String> policy = new AtomicReference<>("");
        String policyValue = "";
        boolean failPut;

        FakeClient() {
            config.setType(6);
            config.setMinioEndPoint("http://127.0.0.1:19000");
            config.setMinioBucketName("devsphere");
            config.setMinioPrefix("upload");
        }

        @Override
        public CloudStorageConfig config() {
            return config;
        }

        @Override
        public void ensureBucket() {
        }

        @Override
        public String getBucketPolicy() {
            return policyValue;
        }

        @Override
        public void setBucketPolicy(String policy) {
            this.policyValue = policy;
            this.policy.set(policy);
        }

        @Override
        public void put(String objectKey, byte[] body, String contentType) {
            if (failPut) {
                throw AvatarStorageException.unavailable("avatar storage unavailable");
            }
            puts.add(objectKey);
        }

        @Override
        public void remove(String objectKey) {
            puts.remove(objectKey);
        }
    }
}
