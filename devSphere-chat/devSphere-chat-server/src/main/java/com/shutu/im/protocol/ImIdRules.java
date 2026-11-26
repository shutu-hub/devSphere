package com.shutu.im.protocol;

import java.math.BigInteger;
import java.util.Objects;
import java.util.UUID;
import java.util.regex.Pattern;

/**
 * 对外 ID 一律字符串，禁止用 Number/Double 传输 64 位值。
 */
public final class ImIdRules {

    public static final int WS_PROTOCOL_VERSION = 2;
    public static final String HTTP_NAMESPACE = "/im/v1";

    private static final Pattern DECIMAL = Pattern.compile("^-?[0-9]+$");
    private static final Pattern UUID_LIKE = Pattern.compile(
            "^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$");

    private ImIdRules() {
    }

    public static String requireNonBlank(String name, String value) {
        if (value == null || value.isBlank()) {
            throw new IllegalArgumentException(name + " must be a non-blank string");
        }
        return value.trim();
    }

    public static String requireDecimalId(String name, String value) {
        String v = requireNonBlank(name, value);
        if (!DECIMAL.matcher(v).matches()) {
            throw new IllegalArgumentException(name + " must be a decimal string id");
        }
        // 拒绝超出 long 精度却被前端当 Number 解析的歧义：仍允许任意长度十进制字符串
        return v;
    }

    /**
     * 协议层 clientMessageId 必须为 UUID。
     * 历史回填产生的 {@code legacy:...} 仅存库，不得经本方法进入新发送入口。
     */
    public static String requireClientMessageId(String value) {
        String v = requireNonBlank("clientMessageId", value);
        if (!UUID_LIKE.matcher(v).matches()) {
            throw new IllegalArgumentException("clientMessageId must be a UUID string");
        }
        return v;
    }

    public static String newClientMessageId() {
        return UUID.randomUUID().toString();
    }

    public static String fromLong(Long id) {
        return id == null ? null : Long.toString(id);
    }

    public static Long toLongOrNull(String id) {
        if (id == null || id.isBlank()) {
            return null;
        }
        return new BigInteger(requireDecimalId("id", id)).longValueExact();
    }

    public static boolean sameDecimal(String a, String b) {
        return Objects.equals(requireDecimalId("a", a), requireDecimalId("b", b));
    }
}
