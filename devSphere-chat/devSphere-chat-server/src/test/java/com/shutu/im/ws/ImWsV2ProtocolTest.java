package com.shutu.im.ws;

import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImViews;
import com.shutu.im.protocol.ImWsFrame;
import org.junit.jupiter.api.Test;

import java.util.Map;

import static org.junit.jupiter.api.Assertions.*;

/**
 * WS v2 帧与 ACK 语义单测（不启 Netty）。
 */
class ImWsV2ProtocolTest {

    private final ImProtocolCodec codec = new ImProtocolCodec();

    @Test
    void parseV2SendFrame() {
        String json = """
                {"version":2,"requestId":"req-1","type":"MESSAGE_SEND","data":{
                  "roomId":"10001",
                  "clientMessageId":"11111111-1111-1111-1111-111111111111",
                  "kind":"TEXT",
                  "body":{"text":"hi"}
                }}
                """;
        ImWsFrame frame = codec.parseFrame(json);
        assertEquals(2, frame.version());
        assertEquals(ImEventType.MESSAGE_SEND.name(), frame.type());
        assertEquals("req-1", frame.requestId());
    }

    @Test
    void ackPersistedOnlyMeansDbCommit() {
        ImViews.AckPersisted ack = ImViews.AckPersisted.of(
                "10001", "11111111-1111-1111-1111-111111111111",
                "9001", "3", "2026-11-26T12:00:00Z");
        ImWsFrame frame = ImWsFrame.ack("req-1", ack);
        String json = codec.toJson(frame);
        assertTrue(json.contains("\"type\":\"MESSAGE_ACK\""));
        assertTrue(json.contains("\"stage\":\"PERSISTED\""));
        assertFalse(json.contains("DELIVERED"));
        assertFalse(json.contains("\"stage\":\"READ\""));
    }

    @Test
    void errorFrameCarriesCode() {
        ImProtocolException ex = new ImProtocolException(ImErrorCode.SESSION_EXPIRED, "gone");
        ImWsFrame err = ImWsFrame.error("req-9", ex.toErrorBody("req-9"));
        assertEquals(ImEventType.ERROR.name(), err.type());
        assertEquals("SESSION_EXPIRED", err.error().code());
        assertFalse(err.error().retryable());
    }

    @Test
    void pingPongTypesExist() {
        ImWsFrame ping = ImWsFrame.request("r", ImEventType.PING, Map.of());
        assertEquals("PING", ping.type());
        ImWsFrame pong = new ImWsFrame(2, "r", ImEventType.PONG.name(), null, null, null, null, Map.of(), null);
        assertEquals("PONG", pong.type());
    }
}
