package com.shutu.im.desktop;

/**
 * 缓存中已经没有 access token 时，用会话表区分未登录、过期和撤销。不重建缓存。
 */
public interface DesktopAccessClassifier {

    DesktopSessionException classify(String accessToken);
}
