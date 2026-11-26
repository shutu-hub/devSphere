package com.shutu.im.protocol;

import org.junit.jupiter.api.Test;

import java.time.Instant;
import java.util.List;
import java.util.Map;

import static org.junit.jupiter.api.Assertions.*;

class ImProtocolCodecTest {

    private final ImProtocolCodec codec = new ImProtocolCodec();

    @Test
    void stringIdsRejectBlankAndAcceptLargeDecimal() {
        String big = "9223372036854775807";
        assertEquals(big, ImIdRules.requireDecimalId("messageId", big));
        assertThrows(IllegalArgumentException.class, () -> ImIdRules.requireDecimalId("messageId", "12.3"));
        assertThrows(IllegalArgumentException.class, () -> ImIdRules.toLongOrNull("not-a-number"));
    }

    @Test
    void clientMessageIdRequiresUuid() {
        String uuid = "11111111-1111-1111-1111-111111111111";
        assertEquals(uuid, ImIdRules.requireClientMessageId(uuid));
        assertThrows(IllegalArgumentException.class, () -> ImIdRules.requireClientMessageId("not-a-uuid"));
        assertThrows(IllegalArgumentException.class, () -> ImIdRules.requireClientMessageId("legacy:table:1"));
    }

    @Test
    void legacyTypeMappingAndFrontendFileConflictNote() {
        assertEquals(ImMessageKind.TEXT, ImMessageKind.fromLegacyType(1));
        assertEquals(ImMessageKind.IMAGE, ImMessageKind.fromLegacyType(3));
        assertEquals(ImMessageKind.VOICE_LEGACY, ImMessageKind.fromLegacyType(4)); // backend 4=voice; frontend FILE=4 conflict
        assertEquals(ImMessageKind.FILE, ImMessageKind.fromLegacyType(6)); // backend 6=file; frontend video=6 conflict
        assertEquals(6, ImMessageKind.FILE.toLegacyTypeOrNull());
        assertNull(ImMessageKind.CODE.toLegacyTypeOrNull());
    }

    @Test
    void ackPersistedMeansDatabaseOnly() {
        ImViews.AckPersisted ack = codec.buildPersistedAck(
                "10001", "11111111-1111-1111-1111-111111111111",
                "205000000000000001", "83", Instant.parse("2026-11-25T08:30:00.123Z"));
        assertEquals("PERSISTED", ack.stage());
        assertEquals("205000000000000001", ack.messageId());
        String json = codec.toJson(ack);
        assertTrue(json.contains("\"stage\":\"PERSISTED\""));
        assertFalse(json.contains("DELIVERED"));
        assertFalse(json.contains("READ"));
    }

    @Test
    void parseFrameRejectsWrongVersionAndUnknownType() {
        assertThrows(ImProtocolException.class, () -> codec.parseFrame(
                "{\"version\":1,\"type\":\"MESSAGE_SEND\",\"data\":{}}"));
        ImProtocolException unknown = assertThrows(ImProtocolException.class, () -> codec.parseFrame(
                "{\"version\":2,\"type\":\"NOT_A_REAL_TYPE\",\"data\":{}}"));
        assertEquals(ImErrorCode.UNKNOWN_FRAME_TYPE, unknown.getCode());
    }

    @Test
    void parseSendMessageValidatesBodyAndKind() {
        Map<String, Object> data = Map.of(
                "roomId", "10001",
                "clientMessageId", "11111111-1111-1111-1111-111111111111",
                "kind", "TEXT",
                "body", Map.of("text", "hello")
        );
        ImRequests.SendMessage req = codec.parseSendMessage(data);
        assertEquals("10001", req.roomId());

        Map<String, Object> bad = Map.of(
                "roomId", "10001",
                "clientMessageId", "11111111-1111-1111-1111-111111111111",
                "kind", "VOICE_LEGACY",
                "body", Map.of("text", "x")
        );
        assertThrows(ImProtocolException.class, () -> codec.parseSendMessage(bad));

        Map<String, Object> unknownKind = Map.of(
                "roomId", "10001",
                "clientMessageId", "11111111-1111-1111-1111-111111111111",
                "kind", "NOT_A_KIND",
                "body", Map.of("text", "x")
        );
        ImProtocolException kindEx = assertThrows(ImProtocolException.class,
                () -> codec.parseSendMessage(unknownKind));
        assertEquals(ImErrorCode.VALIDATION_FAILED, kindEx.getCode());
    }

    @Test
    void idempotencyConflictOnDifferentPayload() {
        String h1 = ImIdempotencyRules.payloadHash("{\"text\":\"a\"}");
        String h2 = ImIdempotencyRules.payloadHash("{\"text\":\"b\"}");
        ImProtocolException ex = assertThrows(ImProtocolException.class,
                () -> ImIdempotencyRules.assertSamePayloadOrConflict(h1, h2));
        assertEquals(ImErrorCode.IDEMPOTENCY_CONFLICT, ex.getCode());
        ImIdempotencyRules.assertSamePayloadOrConflict(h1, h1);
    }

    @Test
    void cursorRoundTripAndTamperDetection() {
        ImCursorCodec cursors = new ImCursorCodec("phase1-test-secret-key");
        String encoded = cursors.encode(new ImCursorCodec.CursorPayload(
                ImCursorCodec.CURSOR_VERSION, "ROOM_HISTORY", "10001", "83", "none",
                Instant.now().getEpochSecond()));
        ImCursorCodec.CursorPayload decoded = cursors.decode(encoded);
        assertEquals("10001", decoded.roomId());
        cursors.assertRoomContext(decoded, "10001", "ROOM_HISTORY");
        assertThrows(ImProtocolException.class, () -> cursors.decode(encoded + "x"));
        assertThrows(ImProtocolException.class,
                () -> cursors.assertRoomContext(decoded, "999", "ROOM_HISTORY"));
    }

    @Test
    void errorBodyIncludesRetryableFlag() {
        ImViews.ErrorBody body = new ImProtocolException(ImErrorCode.RATE_LIMITED, "slow down")
                .toErrorBody("req-1");
        assertEquals("RATE_LIMITED", body.code());
        assertTrue(body.retryable());
        assertEquals("req-1", body.requestId());
    }

    @Test
    void legacyStringDataAdaptation() {
        Map<String, Object> adapted = codec.adaptLegacyData("plain text");
        assertEquals("plain text", adapted.get("text"));
        assertEquals("string", adapted.get("legacyDataEncoding"));
    }

    @Test
    void attachmentBodyRequiresIds() {
        assertThrows(ImProtocolException.class, () -> codec.validateBody(
                ImMessageKind.FILE,
                new ImRequests.MessageBody(null, null, null, List.of())));
        codec.validateBody(ImMessageKind.FILE, new ImRequests.MessageBody(
                null, null, null,
                List.of(new ImRequests.AttachmentRef("att-1", "a.png", "image/png", 10L, "abc"))));
    }
}
