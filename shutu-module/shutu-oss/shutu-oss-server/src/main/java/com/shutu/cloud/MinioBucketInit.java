package com.shutu.cloud;

public final class MinioBucketInit {

    private MinioBucketInit() {
    }

    public interface BucketOps {
        boolean exists(String bucket) throws Exception;

        void make(String bucket) throws Exception;
    }

    public static void ensure(String bucket, BucketOps ops) throws Exception {
        if (ops.exists(bucket)) {
            return;
        }
        try {
            ops.make(bucket);
        } catch (Exception ex) {
            if (isAlreadyExists(ex) || existsQuietly(ops, bucket)) {
                return;
            }
            if (isAccessDenied(ex)) {
                throw new MinioOperationException(MinioOperationException.Kind.DENIED, "minio bucket permission denied", ex);
            }
            throw new MinioOperationException(MinioOperationException.Kind.UNAVAILABLE, "minio bucket init failed", ex);
        }
    }

    public static boolean isAlreadyExists(Throwable ex) {
        String code = errorCode(ex);
        return code.contains("BucketAlreadyOwnedByYou") || code.contains("BucketAlreadyExists");
    }

    public static boolean isAccessDenied(Throwable ex) {
        return errorCode(ex).contains("AccessDenied");
    }

    public static boolean isNoSuchPolicy(Throwable ex) {
        String code = errorCode(ex);
        return code.contains("NoSuchBucketPolicy") || code.contains("NoSuchPolicy");
    }

    public static boolean isNotFound(Throwable ex) {
        String code = errorCode(ex);
        return code.contains("NoSuchKey") || code.contains("NoSuchObject");
    }

    public static String errorCode(Throwable ex) {
        if (ex == null) {
            return "";
        }
        try {
            Object response = ex.getClass().getMethod("errorResponse").invoke(ex);
            if (response != null) {
                Object code = response.getClass().getMethod("code").invoke(response);
                if (code != null) {
                    return code.toString();
                }
            }
        } catch (Exception ignored) {
            // Fall through to the message. Tests can use a plain exception message.
        }
        return ex.getMessage() == null ? "" : ex.getMessage();
    }

    private static boolean existsQuietly(BucketOps ops, String bucket) {
        try {
            return ops.exists(bucket);
        } catch (Exception ex) {
            return false;
        }
    }
}
