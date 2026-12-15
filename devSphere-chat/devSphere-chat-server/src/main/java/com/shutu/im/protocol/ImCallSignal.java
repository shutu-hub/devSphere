package com.shutu.im.protocol;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.node.ObjectNode;

/**
 * 旧 WS 通话信令载荷。data 为 JSON 字符串：
 * {@code {type, payload, senderId, senderUserInfo{id,name,avatar,callType,callMode,groupId,action}, callId?}}
 * <p>
 * 本类只做解析与安全校验，不做业务状态判断。senderId 必须来自认证身份，报文中的值仅用于比对。
 */
public final class ImCallSignal {

    /** 单条信令报文上限（含 SDP），超过一律拒绝。 */
    public static final int MAX_PAYLOAD_BYTES = 64 * 1024;

    private final ObjectNode root;
    private final ImCallSignalType type;
    private final JsonNode payload;
    private final long senderId;
    private final String callType;
    private final String callMode;
    private final String groupId;
    private final String action;
    private final Long callId;

    private ImCallSignal(ObjectNode root, ImCallSignalType type, JsonNode payload, long senderId,
                         String callType, String callMode, String groupId, String action, Long callId) {
        this.root = root;
        this.type = type;
        this.payload = payload;
        this.senderId = senderId;
        this.callType = callType;
        this.callMode = callMode;
        this.groupId = groupId;
        this.action = action;
        this.callId = callId;
    }

    public static ImCallSignal parse(ObjectMapper mapper, Object data, long authenticatedUserId) {
        ObjectNode root = toObjectNode(mapper, data);
        String rawType = text(root, "type");
        ImCallSignalType type = ImCallSignalType.fromWire(rawType);
        if (type == null) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "unsupported call signal type: " + rawType);
        }

        JsonNode senderNode = root.get("senderId");
        long senderId = authenticatedUserId;
        if (senderNode != null && !senderNode.isNull()) {
            try {
                senderId = Long.parseLong(senderNode.asText().trim());
            } catch (NumberFormatException ex) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "senderId must be numeric");
            }
            if (senderId != authenticatedUserId) {
                // 报文身份必须与连接身份一致，否则视为伪造
                throw new ImProtocolException(ImErrorCode.CALL_ACCESS_DENIED, "senderId mismatch");
            }
        }

        JsonNode info = root.get("senderUserInfo");
        String callType = text(info, "callType");
        String callMode = text(info, "callMode");
        String groupId = text(info, "groupId");
        if (groupId == null) {
            groupId = text(root, "groupId");
        }
        String action = text(info, "action");
        Long callId = decimalOrNull(root.get("callId"));

        JsonNode payload = root.get("payload");
        if (payload != null && !payload.isNull() && payload.toString().length() > MAX_PAYLOAD_BYTES) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "call payload too large");
        }
        return new ImCallSignal(root, type, payload, senderId, callType, callMode, groupId, action, callId);
    }

    public static int rawSize(Object data) {
        if (data == null) {
            return 0;
        }
        if (data instanceof String s) {
            return s.length();
        }
        return data.toString().length();
    }

    private static ObjectNode toObjectNode(ObjectMapper mapper, Object data) {
        JsonNode node;
        try {
            if (data == null) {
                throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "call signal data required");
            }
            if (data instanceof String s) {
                if (s.isBlank()) {
                    throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "call signal data required");
                }
                node = mapper.readTree(s);
            } else if (data instanceof JsonNode json) {
                node = json;
            } else {
                node = mapper.valueToTree(data);
            }
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "invalid call signal json");
        }
        if (node == null || !node.isObject()) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "call signal must be object");
        }
        return (ObjectNode) node;
    }

    /** 转发前注入服务端解析出的 callId，前端无需改造即可获得会话标识。 */
    public String jsonWithCallId(long resolvedCallId) {
        root.put("callId", Long.toString(resolvedCallId));
        return root.toString();
    }

    public String rawJson() {
        return root.toString();
    }

    private static String text(JsonNode node, String field) {
        if (node == null) {
            return null;
        }
        JsonNode v = node.get(field);
        if (v == null || v.isNull()) {
            return null;
        }
        String s = v.asText();
        return s == null || s.isBlank() ? null : s.trim();
    }

    private static Long decimalOrNull(JsonNode node) {
        if (node == null || node.isNull()) {
            return null;
        }
        String s = node.asText();
        if (s == null || s.isBlank()) {
            return null;
        }
        try {
            return Long.parseLong(s.trim());
        } catch (NumberFormatException ex) {
            throw new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "callId must be decimal");
        }
    }

    public ImCallSignalType type() {
        return type;
    }

    public JsonNode payload() {
        return payload;
    }

    public long senderId() {
        return senderId;
    }

    public String callType() {
        return callType;
    }

    public String callMode() {
        return callMode;
    }

    public String groupId() {
        return groupId;
    }

    public String action() {
        return action;
    }

    public Long callId() {
        return callId;
    }

    public boolean joinGroupRequest() {
        return "JOIN_GROUP_CALL".equalsIgnoreCase(action);
    }
}
