package com.shutu.im.protocol;

import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import java.nio.charset.StandardCharsets;
import java.time.Instant;
import java.util.Base64;
import java.util.Objects;

/**
 * 签名游标。Base64 不等于防篡改；无效游标必须返回 INVALID_CURSOR，不能伪装空页结束。
 */
public final class ImCursorCodec {

    public static final int CURSOR_VERSION = 1;
    public static final long DEFAULT_TTL_SECONDS = 7 * 24 * 3600L;

    private final byte[] hmacKey;
    private final long ttlSeconds;

    public ImCursorCodec(String hmacSecret) {
        this(hmacSecret, DEFAULT_TTL_SECONDS);
    }

    public ImCursorCodec(String hmacSecret, long ttlSeconds) {
        if (hmacSecret == null || hmacSecret.length() < 16) {
            throw new IllegalArgumentException("cursor hmac secret must be at least 16 chars");
        }
        this.hmacKey = hmacSecret.getBytes(StandardCharsets.UTF_8);
        this.ttlSeconds = ttlSeconds;
    }

    public record CursorPayload(
            int version,
            String scope,
            String roomId,
            String boundarySeq,
            String filterDigest,
            long issuedAtEpochSec
    ) {
    }

    public String encode(CursorPayload payload) {
        Objects.requireNonNull(payload, "payload");
        String body = payload.version() + "|" + nullToEmpty(payload.scope()) + "|" + nullToEmpty(payload.roomId())
                + "|" + nullToEmpty(payload.boundarySeq()) + "|" + nullToEmpty(payload.filterDigest())
                + "|" + payload.issuedAtEpochSec();
        String sig = hmac(body);
        return Base64.getUrlEncoder().withoutPadding()
                .encodeToString((body + "|" + sig).getBytes(StandardCharsets.UTF_8));
    }

    public CursorPayload decode(String cursor) {
        if (cursor == null || cursor.isBlank()) {
            throw invalid("cursor is blank");
        }
        String raw;
        try {
            raw = new String(Base64.getUrlDecoder().decode(cursor), StandardCharsets.UTF_8);
        } catch (IllegalArgumentException ex) {
            throw invalid("cursor is not valid base64");
        }
        String[] parts = raw.split("\\|", -1);
        if (parts.length != 7) {
            throw invalid("cursor field count mismatch");
        }
        String body = String.join("|", parts[0], parts[1], parts[2], parts[3], parts[4], parts[5]);
        if (!hmac(body).equals(parts[6])) {
            throw invalid("cursor signature mismatch");
        }
        int version;
        long issuedAt;
        try {
            version = Integer.parseInt(parts[0]);
            issuedAt = Long.parseLong(parts[5]);
        } catch (NumberFormatException ex) {
            throw invalid("cursor numeric fields invalid");
        }
        if (version != CURSOR_VERSION) {
            throw invalid("unsupported cursor version");
        }
        long age = Instant.now().getEpochSecond() - issuedAt;
        if (age < 0 || age > ttlSeconds) {
            throw new ImProtocolException(ImErrorCode.SYNC_RESET_REQUIRED, "cursor expired");
        }
        return new CursorPayload(version, emptyToNull(parts[1]), emptyToNull(parts[2]),
                emptyToNull(parts[3]), emptyToNull(parts[4]), issuedAt);
    }

    public void assertRoomContext(CursorPayload payload, String expectedRoomId, String expectedScope) {
        if (!Objects.equals(payload.roomId(), expectedRoomId) || !Objects.equals(payload.scope(), expectedScope)) {
            throw invalid("cursor context mismatch");
        }
    }

    private String hmac(String body) {
        try {
            Mac mac = Mac.getInstance("HmacSHA256");
            mac.init(new SecretKeySpec(hmacKey, "HmacSHA256"));
            byte[] dig = mac.doFinal(body.getBytes(StandardCharsets.UTF_8));
            return Base64.getUrlEncoder().withoutPadding().encodeToString(dig);
        } catch (Exception e) {
            throw new IllegalStateException("HMAC failure", e);
        }
    }

    private static ImProtocolException invalid(String message) {
        return new ImProtocolException(ImErrorCode.INVALID_CURSOR, message);
    }

    private static String nullToEmpty(String s) {
        return s == null ? "" : s;
    }

    private static String emptyToNull(String s) {
        return s == null || s.isEmpty() ? null : s;
    }
}
