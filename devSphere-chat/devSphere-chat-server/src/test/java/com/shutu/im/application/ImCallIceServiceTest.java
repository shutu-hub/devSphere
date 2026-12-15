package com.shutu.im.application;

import com.shutu.im.protocol.ImCallViews;
import org.junit.jupiter.api.Test;

import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import java.nio.charset.StandardCharsets;
import java.util.Base64;

import static org.junit.jupiter.api.Assertions.*;

/**
 * coturn REST 临时凭证：用户名格式、HMAC 与 secret 缺失时的降级。
 */
class ImCallIceServiceTest {

    @Test
    void issuesSignedTurnCredential() throws Exception {
        ImCallIceService service = new ImCallIceService(
                "stun:stun.example.org:3478",
                "turn:turn.example.org:3478?transport=udp,turns:turn.example.org:5349",
                "test-secret", 600);

        ImCallViews.IceServerConfig config = service.iceServers(42L);

        assertEquals(2, config.iceServers().size());
        assertEquals(600, config.ttlSeconds());

        String username = String.valueOf(config.iceServers().get(1).get("username"));
        assertTrue(username.endsWith(":42"));
        long expiry = Long.parseLong(username.split(":")[0]);
        assertTrue(expiry > System.currentTimeMillis() / 1000);

        // credential 必须与该次下发的 username 配对，客户端才能通过 coturn 校验
        assertEquals(expectedHmac("test-secret", username),
                String.valueOf(config.iceServers().get(1).get("credential")));
    }

    @Test
    void degradesToStunOnlyWithoutSecret() {
        ImCallIceService service = new ImCallIceService("stun:stun.example.org:3478", "turn:turn.example.org", "", 600);

        ImCallViews.IceServerConfig config = service.iceServers(1L);

        assertEquals(1, config.iceServers().size());
        assertNull(config.iceServers().get(0).get("credential"));
        assertNull(service.turnCredential(1L));
    }

    @Test
    void emptyStunListProducesEmptyConfig() {
        ImCallIceService service = new ImCallIceService("", "", "", 600);
        assertTrue(service.iceServers(1L).iceServers().isEmpty());
    }

    private static String expectedHmac(String secret, String value) throws Exception {
        Mac mac = Mac.getInstance("HmacSHA1");
        mac.init(new SecretKeySpec(secret.getBytes(StandardCharsets.UTF_8), "HmacSHA1"));
        return Base64.getEncoder().encodeToString(mac.doFinal(value.getBytes(StandardCharsets.UTF_8)));
    }
}
