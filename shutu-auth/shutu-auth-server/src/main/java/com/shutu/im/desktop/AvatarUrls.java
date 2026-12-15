package com.shutu.im.desktop;

public final class AvatarUrls {

    private AvatarUrls() {
    }

    public static boolean pointsAt(String url, String objectKey) {
        if (url == null || objectKey == null || objectKey.isBlank()) {
            return false;
        }
        String path = url;
        int query = path.indexOf('?');
        if (query >= 0) {
            path = path.substring(0, query);
        }
        int hash = path.indexOf('#');
        if (hash >= 0) {
            path = path.substring(0, hash);
        }
        return path.endsWith("/" + objectKey);
    }
}
