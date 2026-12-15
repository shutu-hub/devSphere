package com.shutu.im.application;

import com.shutu.im.protocol.ImCallViews;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.stereotype.Service;

import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import java.nio.charset.StandardCharsets;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * ICE 配置下发：公共 STUN + coturn REST 临时凭证。
 * <p>
 * coturn 使用 {@code use-auth-secret} 模式：
 * username = {@code <expiryEpoch>:<userId>}，credential = Base64(HMAC-SHA1(secret, username))。
 * 未配置 secret 时自动降级为仅 STUN，不阻断 1v1 直连场景。
 */
@Service
public class ImCallIceService {

    private static final Logger log = LoggerFactory.getLogger(ImCallIceService.class);
    private static final String HMAC_ALGORITHM = "HmacSHA1";

    private final List<String> stunUrls;
    private final List<String> turnUrls;
    private final String turnSecret;
    private final int ttlSeconds;

    public ImCallIceService(@Value("${im.call.stun-servers:stun:stun.l.google.com:19302}") String stunServers,
                            @Value("${im.call.turn-urls:}") String turnUrls,
                            @Value("${im.call.turn-secret:}") String turnSecret,
                            @Value("${im.call.turn-ttl-seconds:600}") int ttlSeconds) {
        this.stunUrls = splitUrls(stunServers);
        this.turnUrls = splitUrls(turnUrls);
        this.turnSecret = turnSecret;
        this.ttlSeconds = ttlSeconds > 0 ? ttlSeconds : 600;
    }

    public ImCallViews.IceServerConfig iceServers(long userId) {
        List<Map<String, Object>> servers = new ArrayList<>();
        if (!stunUrls.isEmpty()) {
            Map<String, Object> stun = new LinkedHashMap<>();
            stun.put("urls", stunUrls);
            servers.add(stun);
        }
        String credential = turnCredential(userId);
        if (!turnUrls.isEmpty() && credential != null) {
            Map<String, Object> turn = new LinkedHashMap<>();
            turn.put("urls", turnUrls);
            turn.put("username", turnUsername(userId));
            turn.put("credential", credential);
            servers.add(turn);
        }
        return new ImCallViews.IceServerConfig(servers, ttlSeconds);
    }

    public String turnUsername(long userId) {
        long expiry = Instant.now().getEpochSecond() + ttlSeconds;
        return expiry + ":" + userId;
    }

    public String turnCredential(long userId) {
        if (turnSecret == null || turnSecret.isBlank()) {
            return null;
        }
        return hmacSha1Base64(turnSecret, turnUsername(userId));
    }

    static String hmacSha1Base64(String secret, String value) {
        try {
            Mac mac = Mac.getInstance(HMAC_ALGORITHM);
            mac.init(new SecretKeySpec(secret.getBytes(StandardCharsets.UTF_8), HMAC_ALGORITHM));
            return Base64.getEncoder().encodeToString(mac.doFinal(value.getBytes(StandardCharsets.UTF_8)));
        } catch (Exception ex) {
            log.warn("turn credential generation failed", ex);
            return null;
        }
    }

    private static List<String> splitUrls(String raw) {
        List<String> out = new ArrayList<>();
        if (raw == null || raw.isBlank()) {
            return out;
        }
        for (String part : raw.split(",")) {
            String trimmed = part.trim();
            if (!trimmed.isEmpty()) {
                out.add(trimmed);
            }
        }
        return out;
    }
}
