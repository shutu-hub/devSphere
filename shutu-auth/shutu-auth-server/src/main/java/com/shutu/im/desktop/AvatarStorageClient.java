package com.shutu.im.desktop;

public interface AvatarStorageClient {

    AvatarStored store(long userId, byte[] data, String extension, String contentType);

    void delete(long userId, String objectKey);
}
