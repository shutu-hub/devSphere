package com.shutu.im.desktop;

public record ValidatedAvatarImage(byte[] bytes, String extension, String contentType, int width, int height) {
}
