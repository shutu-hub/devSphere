package com.shutu.im.ws;

import io.netty.util.AttributeKey;

/**
 * WS Channel 属性键。
 */
public final class ImWsAttributes {

    public static final AttributeKey<Long> USER_ID = AttributeKey.valueOf("userId");
    public static final AttributeKey<String> ACCESS_TOKEN = AttributeKey.valueOf("accessToken");
    public static final AttributeKey<String> SESSION_ID = AttributeKey.valueOf("sessionId");
    public static final AttributeKey<String> DEVICE_ID = AttributeKey.valueOf("deviceId");
    public static final AttributeKey<String> CONNECTION_ID = AttributeKey.valueOf("connectionId");
    public static final AttributeKey<Long> LEASE_VERSION = AttributeKey.valueOf("leaseVersion");
    public static final AttributeKey<Integer> PROTOCOL_VERSION = AttributeKey.valueOf("imProtocolVersion");

    private ImWsAttributes() {
    }
}
