package com.shutu.im.protocol;

import com.fasterxml.jackson.databind.ObjectMapper;
import org.junit.jupiter.api.Test;

import java.util.LinkedHashMap;
import java.util.Map;

import static org.junit.jupiter.api.Assertions.*;

/**
 * 旧 WS 通话信令解析：身份防伪造、类型白名单、超大报文、callId 注入。
 */
class ImCallSignalCodecTest {

    private final ObjectMapper mapper = new ImProtocolCodec().mapper();

    @Test
    void parsesOfferAndKeepsSenderIdentity() {
        String json = """
                {"type":"offer","payload":{"type":"offer","sdp":"v=0"},"senderId":7,
                 "senderUserInfo":{"id":7,"name":"A","callType":"video","callMode":"p2p"}}
                """;
        ImCallSignal signal = ImCallSignal.parse(mapper, json, 7L);

        assertEquals(ImCallSignalType.OFFER, signal.type());
        assertEquals(7L, signal.senderId());
        assertEquals("video", signal.callType());
        assertEquals("p2p", signal.callMode());
        assertNull(signal.callId());
    }

    @Test
    void rejectsForgedSenderId() {
        String json = """
                {"type":"offer","payload":{},"senderId":99,"senderUserInfo":{"id":99}}
                """;
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> ImCallSignal.parse(mapper, json, 7L));
        assertEquals(ImErrorCode.CALL_ACCESS_DENIED, ex.getCode());
    }

    @Test
    void rejectsUnknownSignalType() {
        String json = """
                {"type":"tick","payload":{},"senderId":7}
                """;
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> ImCallSignal.parse(mapper, json, 7L));
        assertEquals(ImErrorCode.VALIDATION_FAILED, ex.getCode());
    }

    @Test
    void acceptsWireVariantWithDash() {
        String json = """
                {"type":"NEW-MEMBER","payload":{},"senderId":7}
                """;
        assertEquals(ImCallSignalType.NEW_MEMBER, ImCallSignal.parse(mapper, json, 7L).type());
    }

    @Test
    void rejectsOversizedPayload() {
        String big = "x".repeat(ImCallSignal.MAX_PAYLOAD_BYTES + 10);
        String json = "{\"type\":\"candidate\",\"payload\":{\"candidate\":\"" + big + "\"},\"senderId\":7}";
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> ImCallSignal.parse(mapper, json, 7L));
        assertEquals(ImErrorCode.VALIDATION_FAILED, ex.getCode());
    }

    @Test
    void acceptsMapDataAndInjectsCallId() {
        Map<String, Object> data = new LinkedHashMap<>();
        data.put("type", "answer");
        data.put("payload", Map.of("sdp", "v=0"));
        data.put("senderId", 7);
        data.put("senderUserInfo", Map.of("callType", "audio"));

        ImCallSignal signal = ImCallSignal.parse(mapper, data, 7L);
        String forwarded = signal.jsonWithCallId(123456789L);

        assertTrue(forwarded.contains("\"callId\":\"123456789\""));
        assertEquals("123456789", readTree(forwarded).path("callId").asText());
    }

    private com.fasterxml.jackson.databind.JsonNode readTree(String json) {
        try {
            return mapper.readTree(json);
        } catch (Exception ex) {
            throw new IllegalStateException(ex);
        }
    }

    @Test
    void rejectsNonNumericCallId() {
        String json = """
                {"type":"hangup","payload":{},"senderId":7,"callId":"abc"}
                """;
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> ImCallSignal.parse(mapper, json, 7L));
        assertEquals(ImErrorCode.VALIDATION_FAILED, ex.getCode());
    }
}
