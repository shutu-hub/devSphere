package com.shutu.cloud;

import com.shutu.commons.tools.exception.CommonException;
import com.shutu.exception.ModuleErrorCode;
import io.minio.BucketExistsArgs;
import io.minio.GetBucketPolicyArgs;
import io.minio.MakeBucketArgs;
import io.minio.MinioClient;
import io.minio.PutObjectArgs;
import io.minio.RemoveObjectArgs;
import io.minio.SetBucketPolicyArgs;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;

/**
 * MinIO 存储。对象长度使用已读字节数，不用 InputStream.available()。
 */
public class MinioCloudStorageService extends AbstractCloudStorageService {
    private final MinioClient minioClient;

    public MinioCloudStorageService(CloudStorageConfig config) {
        this(config, buildClient(config));
    }

    MinioCloudStorageService(CloudStorageConfig config, MinioClient minioClient) {
        this.config = config;
        this.minioClient = minioClient;
    }

    private static MinioClient buildClient(CloudStorageConfig config) {
        return MinioClient.builder().endpoint(config.getMinioEndPoint())
                .credentials(config.getMinioAccessKey(), config.getMinioSecretKey()).build();
    }

    @Override
    public String upload(byte[] data, String path) {
        putObject(path, data, null);
        return objectUrl(path);
    }

    @Override
    public String upload(InputStream inputStream, String path) {
        try {
            return upload(MinioUploadIO.readFully(inputStream), path);
        } catch (IOException e) {
            throw new CommonException("", e, ModuleErrorCode.OSS_UPLOAD_FILE_ERROR);
        }
    }

    @Override
    public String uploadSuffix(byte[] data, String suffix) {
        return upload(data, getPath(config.getMinioPrefix(), suffix));
    }

    @Override
    public String uploadSuffix(InputStream inputStream, String suffix) {
        return upload(inputStream, getPath(config.getMinioPrefix(), suffix));
    }

    public void putObject(String path, byte[] data, String contentType) {
        if (data == null) {
            throw new CommonException("empty object", ModuleErrorCode.OSS_UPLOAD_FILE_ERROR);
        }
        try {
            ensureBucket();
            try (InputStream stream = new ByteArrayInputStream(data)) {
                PutObjectArgs.Builder builder = PutObjectArgs.builder()
                        .bucket(config.getMinioBucketName())
                        .object(path)
                        .stream(stream, data.length, -1);
                if (contentType != null && !contentType.isBlank()) {
                    builder.contentType(contentType);
                }
                minioClient.putObject(builder.build());
            }
        } catch (MinioOperationException ex) {
            throw ex;
        } catch (Exception e) {
            throw new CommonException("", e, ModuleErrorCode.OSS_UPLOAD_FILE_ERROR);
        }
    }

    public void ensureBucket() {
        try {
            MinioBucketInit.ensure(config.getMinioBucketName(), new MinioBucketInit.BucketOps() {
                @Override
                public boolean exists(String bucket) throws Exception {
                    return minioClient.bucketExists(BucketExistsArgs.builder().bucket(bucket).build());
                }

                @Override
                public void make(String bucket) throws Exception {
                    minioClient.makeBucket(MakeBucketArgs.builder().bucket(bucket).build());
                }
            });
        } catch (MinioOperationException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new MinioOperationException(MinioOperationException.Kind.UNAVAILABLE, "minio bucket init failed", ex);
        }
    }

    public String readBucketPolicy() {
        try {
            String policy = minioClient.getBucketPolicy(
                    GetBucketPolicyArgs.builder().bucket(config.getMinioBucketName()).build());
            return policy == null ? "" : policy;
        } catch (Exception ex) {
            if (MinioBucketInit.isNoSuchPolicy(ex)) {
                return "";
            }
            throw new MinioOperationException(MinioOperationException.Kind.UNAVAILABLE, "minio bucket policy read failed", ex);
        }
    }

    public void writeBucketPolicy(String policy) {
        try {
            minioClient.setBucketPolicy(SetBucketPolicyArgs.builder()
                    .bucket(config.getMinioBucketName())
                    .config(policy)
                    .build());
        } catch (Exception ex) {
            if (MinioBucketInit.isAccessDenied(ex)) {
                throw new MinioOperationException(MinioOperationException.Kind.DENIED, "minio bucket permission denied", ex);
            }
            throw new MinioOperationException(MinioOperationException.Kind.UNAVAILABLE, "minio bucket policy write failed", ex);
        }
    }

    public void removeObject(String objectKey) {
        try {
            minioClient.removeObject(RemoveObjectArgs.builder()
                    .bucket(config.getMinioBucketName())
                    .object(objectKey)
                    .build());
        } catch (Exception ex) {
            if (MinioBucketInit.isNotFound(ex)) {
                return;
            }
            throw new MinioOperationException(MinioOperationException.Kind.UNAVAILABLE, "minio object delete failed", ex);
        }
    }

    private String objectUrl(String path) {
        return config.getMinioEndPoint() + "/" + config.getMinioBucketName() + "/" + path;
    }
}
