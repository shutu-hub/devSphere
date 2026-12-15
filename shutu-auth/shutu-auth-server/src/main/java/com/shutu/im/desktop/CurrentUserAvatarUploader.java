package com.shutu.im.desktop;

public interface CurrentUserAvatarUploader {

    DesktopAvatarView upload(long userId, byte[] data);
}
