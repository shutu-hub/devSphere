package com.shutu.im.avatar;

import com.shutu.cloud.AbstractCloudStorageService;
import com.shutu.cloud.CloudStorageConfig;
import com.shutu.cloud.MinioCloudStorageService;
import com.shutu.cloud.MinioOperationException;
import com.shutu.cloud.OssFactory;
import org.springframework.stereotype.Component;

@Component
public class OssFactoryMinioAvatarClient {

    public MinioAvatarClient open() {
        AbstractCloudStorageService storage = OssFactory.build();
        if (!(storage instanceof MinioCloudStorageService minio)) {
            throw AvatarStorageException.unavailable("avatar storage requires minio");
        }
        return new Live(minio);
    }

    private static final class Live implements MinioAvatarClient {
        private final MinioCloudStorageService minio;

        private Live(MinioCloudStorageService minio) {
            this.minio = minio;
        }

        @Override
        public CloudStorageConfig config() {
            return minio.getConfig();
        }

        @Override
        public void ensureBucket() {
            try {
                minio.ensureBucket();
            } catch (MinioOperationException ex) {
                throw map(ex);
            }
        }

        @Override
        public String getBucketPolicy() {
            try {
                return minio.readBucketPolicy();
            } catch (MinioOperationException ex) {
                throw map(ex);
            }
        }

        @Override
        public void setBucketPolicy(String policy) {
            try {
                minio.writeBucketPolicy(policy);
            } catch (MinioOperationException ex) {
                throw map(ex);
            }
        }

        @Override
        public void put(String objectKey, byte[] body, String contentType) {
            try {
                minio.putObject(objectKey, body, contentType);
            } catch (MinioOperationException ex) {
                throw map(ex);
            }
        }

        @Override
        public void remove(String objectKey) {
            try {
                minio.removeObject(objectKey);
            } catch (MinioOperationException ex) {
                throw map(ex);
            }
        }

        private static AvatarStorageException map(MinioOperationException ex) {
            if (ex.getKind() == MinioOperationException.Kind.DENIED) {
                return AvatarStorageException.unavailable("object storage permission denied");
            }
            return AvatarStorageException.unavailable("avatar storage unavailable");
        }
    }
}
