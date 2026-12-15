package com.shutu.im.desktop;

public interface AvatarOrphanLog {

    void record(long userId, String objectKey, String reason);
}
