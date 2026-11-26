package com.shutu.im.protocol;

import com.fasterxml.jackson.annotation.JsonInclude;
import com.fasterxml.jackson.core.JsonProcessingException;
import com.fasterxml.jackson.databind.DeserializationFeature;
import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.SerializationFeature;
import java.time.Instant;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * 统一 JSON / 时间 / 帧校验。HTTP 与 WS 必须使用同一序列化规则。
 */
public final class ImProtocolCodec {

    private final ObjectMapper mapper;

    public ImProtocolCodec() {
        this.mapper = new ObjectMapper()
                .configure(DeserializationFeature.FAIL_ON_UNKNOWN_PROPERTIES, false)
                .configure(SerializationFeature.WRITE_DATES_AS_TIMESTAMPS, false)
                .setSerializationInclusion(JsonInclude.Include.NON_NULL);
    }

    public ObjectMapper mapper() {
        return mapper;
    }

    public String formatInstant(Instant instant) {
        return instant == null ? null : instant.toString();
    }

    public Instant parseInstant(String value) {
        if (value == null || value.isBlank()) {
            return null;
        }
        return Instant.parse(value);
    }

    public String toJson(Object value) {
        try {
            return mapper.writeValueAsString(value);
        } catch (JsonProcessingException e) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "json encode failed: " + e.getOriginalMessage());
        }
    }

    public <T> T fromJson(String json, Class<T> type) {
        try {
            return mapper.readValue(json, type);
        } catch (JsonProcessingException e) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "json decode failed: " + e.getOriginalMessage());
        }
    }

    public ImWsFrame parseFrame(String json) {
        JsonNode root;
        try {
            root = mapper.readTree(json);
        } catch (JsonProcessingException e) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "invalid json frame");
        }
        if (root == null || !root.isObject()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "frame must be object");
        }
        int version = root.path("version").asInt(-1);
        if (version != ImIdRules.WS_PROTOCOL_VERSION) {
            throw new ImProtocolException(ImErrorCode.UNSUPPORTED_PROTOCOL_VERSION,
                    "expected WS version " + ImIdRules.WS_PROTOCOL_VERSION);
        }
        String type = textOrNull(root.get("type"));
        if (type == null || type.isBlank()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "type is required");
        }
        try {
            ImEventType.valueOf(type);
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.UNKNOWN_FRAME_TYPE, "unknown type: " + type);
        }
        return new ImWsFrame(
                version,
                textOrNull(root.get("requestId")),
                type,
                textOrNull(root.get("eventId")),
                textOrNull(root.get("scope")),
                textOrNull(root.get("scopeId")),
                textOrNull(root.get("eventSeq")),
                root.get("data"),
                root.hasNonNull("error") ? mapper.convertValue(root.get("error"), ImViews.ErrorBody.class) : null
        );
    }

    public ImRequests.SendMessage parseSendMessage(Object dataNode) {
        ImRequests.SendMessage req = mapper.convertValue(dataNode, ImRequests.SendMessage.class);
        try {
            ImIdRules.requireDecimalId("roomId", req.roomId());
            ImIdRules.requireClientMessageId(req.clientMessageId());
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
        }
        ImMessageKind kind;
        try {
            kind = ImMessageKind.valueOf(ImIdRules.requireNonBlank("kind", req.kind()));
        } catch (IllegalArgumentException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "unknown kind: " + req.kind());
        }
        if (kind == ImMessageKind.RECALL_LEGACY || kind == ImMessageKind.VOICE_LEGACY || kind == ImMessageKind.VIDEO_LEGACY) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "kind not allowed for send: " + kind);
        }
        if (req.replyToMessageId() != null) {
            try {
                ImIdRules.requireDecimalId("replyToMessageId", req.replyToMessageId());
            } catch (IllegalArgumentException ex) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, ex.getMessage());
            }
        }
        validateBody(kind, req.body());
        return req;
    }

    public void validateBody(ImMessageKind kind, ImRequests.MessageBody body) {
        if (body == null) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "body is required");
        }
        switch (kind) {
            case TEXT -> {
                if (body.text() == null || body.text().isBlank()) {
                    throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "text required");
                }
                if (body.text().length() > 4000) {
                    throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "text too long");
                }
            }
            case CODE -> {
                if (body.code() == null || body.code().isBlank()) {
                    throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "code required");
                }
                if (body.code().length() > 20000) {
                    throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "code too long");
                }
            }
            case IMAGE, FILE -> {
                if (body.attachments() == null || body.attachments().isEmpty()) {
                    throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "attachments required");
                }
                if (body.attachments().size() > 9) {
                    throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "too many attachments");
                }
                for (ImRequests.AttachmentRef ref : body.attachments()) {
                    ImIdRules.requireNonBlank("attachmentId", ref.attachmentId());
                }
            }
            case SYSTEM -> {
                // system body validated by server composers, not client send
            }
            default -> throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "unsupported kind");
        }
    }

    /**
     * 旧 WS data 可能是字符串；新协议必须是对象。适配层只用于兼容读取。
     */
    public Map<String, Object> adaptLegacyData(Object data) {
        if (data == null) {
            return Map.of();
        }
        if (data instanceof String s) {
            Map<String, Object> map = new LinkedHashMap<>();
            map.put("text", s);
            map.put("legacyDataEncoding", "string");
            return map;
        }
        return mapper.convertValue(data, Map.class);
    }

    public ImViews.AckPersisted buildPersistedAck(String roomId, String clientMessageId,
                                                  String messageId, String messageSeq, Instant createdAt) {
        return ImViews.AckPersisted.of(roomId, clientMessageId, messageId, messageSeq, formatInstant(createdAt));
    }

    private static String textOrNull(JsonNode node) {
        return node == null || node.isNull() ? null : node.asText();
    }
}
