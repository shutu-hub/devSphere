package com.shutu.im.protocol;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HexFormat;

/**
 * 幂等键范围与冲突规则（阶段一冻结）。
 */
public final class ImIdempotencyRules {

    /** 消息发送：范围 = (roomId, fromUserId, clientMessageId)，与消息同寿命；冲突正文 → IDEMPOTENCY_CONFLICT */
    public static final String MESSAGE_SEND_SCOPE = "ROOM_SENDER_CLIENT_MESSAGE";

    /** 其他写操作：范围 = (actorUserId, clientMutationId)，默认保留 30 天 */
    public static final String MUTATION_SCOPE = "ACTOR_CLIENT_MUTATION";
    public static final long MUTATION_TTL_DAYS = 30;

    private ImIdempotencyRules() {
    }

    public static String payloadHash(String canonicalJson) {
        try {
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            byte[] hash = digest.digest(canonicalJson.getBytes(StandardCharsets.UTF_8));
            return HexFormat.of().formatHex(hash);
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }

    public static void assertSamePayloadOrConflict(String existingHash, String newHash) {
        if (existingHash == null || newHash == null) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "payload hash required");
        }
        if (!existingHash.equalsIgnoreCase(newHash)) {
            throw new ImProtocolException(ImErrorCode.IDEMPOTENCY_CONFLICT,
                    "same idempotency key with different payload");
        }
    }
}
