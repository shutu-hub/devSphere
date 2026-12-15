package com.shutu.im.avatar;

import com.shutu.cloud.CloudStorageConfig;

public interface MinioAvatarClient {

    CloudStorageConfig config();

    void ensureBucket();

    String getBucketPolicy();

    void setBucketPolicy(String policy);

    void put(String objectKey, byte[] body, String contentType);

    void remove(String objectKey);
}
