package com.shutu.im.avatar;

import java.net.URI;
import java.util.Locale;
import java.util.UUID;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public final class AvatarObjectKeys {

    private static final Pattern OWNED = Pattern.compile("^avatars/(\\d+)/[a-f0-9]{32}\\.(jpg|png|webp)$");

    private AvatarObjectKeys() {
    }

    public static String normalizePrefix(String prefix) {
        if (prefix == null || prefix.isBlank()) {
            return "";
        }
        String value = prefix.trim();
        while (value.startsWith("/")) {
            value = value.substring(1);
        }
        while (value.endsWith("/")) {
            value = value.substring(0, value.length() - 1);
        }
        if (value.contains("..") || value.contains("\\") || value.contains("*") || value.contains("?")) {
            throw new IllegalArgumentException("storage prefix is invalid");
        }
        return value;
    }

    public static String objectKey(String prefix, long userId, String extension) {
        if (userId <= 0) {
            throw new IllegalArgumentException("user invalid");
        }
        if (!"jpg".equals(extension) && !"png".equals(extension) && !"webp".equals(extension)) {
            throw new IllegalArgumentException("extension invalid");
        }
        String normalized = normalizePrefix(prefix);
        String randomId = UUID.randomUUID().toString().replace("-", "");
        String rest = "avatars/" + userId + "/" + randomId + "." + extension;
        return normalized.isEmpty() ? rest : normalized + "/" + rest;
    }

    public static String avatarPrefix(String prefix) {
        String normalized = normalizePrefix(prefix);
        return normalized.isEmpty() ? "avatars" : normalized + "/avatars";
    }

    public static boolean isSafeBucket(String bucket) {
        return bucket != null && !bucket.isBlank()
                && !bucket.contains("/") && !bucket.contains("..")
                && !bucket.contains("*") && !bucket.contains("?");
    }

    public static boolean deletable(String prefix, long userId, String objectKey) {
        if (userId <= 0 || objectKey == null || objectKey.isBlank() || objectKey.contains("..")) {
            return false;
        }
        String normalized = normalizePrefix(prefix);
        String rest = objectKey;
        if (!normalized.isEmpty()) {
            String expected = normalized + "/";
            if (!objectKey.startsWith(expected)) {
                return false;
            }
            rest = objectKey.substring(expected.length());
        }
        Matcher matcher = OWNED.matcher(rest);
        return matcher.matches() && Long.parseLong(matcher.group(1)) == userId;
    }

    public static String publicBase(String configuredBase, String publicEndpoint, String internalEndpoint, String bucket) {
        if (!isSafeBucket(bucket)) {
            throw new IllegalArgumentException("bucket invalid");
        }
        if (configuredBase != null && !configuredBase.isBlank()) {
            assertClientReachable(configuredBase);
            return stripSlash(configuredBase);
        }
        String endpoint = firstNonBlank(publicEndpoint, internalEndpoint);
        if (endpoint == null) {
            throw new IllegalArgumentException("avatar public base url is not configured");
        }
        assertClientReachable(endpoint);
        return stripSlash(endpoint) + "/" + bucket;
    }

    public static void assertClientReachable(String url) {
        URI uri;
        try {
            uri = URI.create(url.trim());
        } catch (Exception ex) {
            throw new IllegalArgumentException("avatar public url is invalid");
        }
        String scheme = uri.getScheme();
        if (!"http".equalsIgnoreCase(scheme) && !"https".equalsIgnoreCase(scheme)) {
            throw new IllegalArgumentException("avatar public url is invalid");
        }
        String host = uri.getHost();
        if (host == null || host.isBlank()) {
            throw new IllegalArgumentException("avatar public url is invalid");
        }
        if (uri.getPort() == 9001) {
            throw new IllegalArgumentException(
                    "MinIO console port 9001 cannot be used as the avatar URL; use the S3 API port 9000");
        }
        String normalized = host.toLowerCase(Locale.ROOT);
        if ("minio".equals(normalized)
                || normalized.endsWith(".svc")
                || normalized.endsWith(".cluster.local")
                || normalized.endsWith(".internal")) {
            throw new IllegalArgumentException("avatar public url host is not reachable by clients");
        }
    }

    public static String publicUrl(String base, String objectKey) {
        return stripSlash(base) + "/" + objectKey;
    }

    private static String stripSlash(String value) {
        String result = value.trim();
        while (result.endsWith("/")) {
            result = result.substring(0, result.length() - 1);
        }
        return result;
    }

    private static String firstNonBlank(String first, String second) {
        if (first != null && !first.isBlank()) {
            return first;
        }
        if (second != null && !second.isBlank()) {
            return second;
        }
        return null;
    }
}
