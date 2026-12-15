package com.shutu.im.messaging;

import com.fasterxml.jackson.databind.JsonNode;
import com.shutu.im.application.ImEventWriter;
import com.shutu.im.application.ImMessageQueryService;
import com.shutu.im.domain.ImAccessPolicy;
import com.shutu.im.domain.ImActor;
import com.shutu.im.persistence.ImEventRecord;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImViews;
import org.springframework.stereotype.Component;

import java.sql.Connection;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * 按当前权限和消息状态投影事件。不盲发入库 payload 中的撤回正文。
 */
@Component
public class ImEventProjector {

    private final ImProtocolCodec codec;
    private final ImMessageQueryService queryService;

    public ImEventProjector(ImProtocolCodec codec, ImMessageQueryService queryService) {
        this.codec = codec;
        this.queryService = queryService;
    }

    public ImViews.SyncEventView project(Connection conn, ImActor viewer, ImEventRecord event) {
        if (viewer == null) {
            throw new ImProtocolException(ImErrorCode.AUTH_REQUIRED, "viewer required");
        }
        try {
            if (ImEventWriter.SCOPE_ROOM.equals(event.scopeType())) {
                ImAccessPolicy.requireReadableRoom(conn, event.scopeId(), viewer.userId());
            } else if (ImEventWriter.SCOPE_USER.equals(event.scopeType())
                    && event.scopeId() != viewer.userId()) {
                throw new ImProtocolException(ImErrorCode.ROOM_ACCESS_DENIED, "user event not owned");
            }
        } catch (ImProtocolException ex) {
            throw ex;
        } catch (Exception ex) {
            throw new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "project access failed");
        }
        return new ImViews.SyncEventView(
                event.eventIdString(),
                event.scopeType(),
                event.scopeIdString(),
                event.eventSeqString(),
                event.eventType(),
                event.referenceId(),
                event.referenceVersion(),
                projectData(viewer, event)
        );
    }

    public ImViews.SyncEventView projectOrNull(Connection conn, ImActor viewer, ImEventRecord event) {
        try {
            return project(conn, viewer, event);
        } catch (ImProtocolException ex) {
            return null;
        }
    }

    private Object projectData(ImActor viewer, ImEventRecord event) {
        ImEventType type;
        try {
            type = ImEventType.valueOf(event.eventType());
        } catch (Exception e) {
            return parsePayload(event.payloadJson());
        }
        return switch (type) {
            case MESSAGE_CREATED, MESSAGE_RECALLED -> projectMessage(viewer, event);
            default -> parsePayload(event.payloadJson());
        };
    }

    private Object projectMessage(ImActor viewer, ImEventRecord event) {
        if (event.referenceId() == null || queryService == null) {
            return redactPayload(event.payloadJson());
        }
        try {
            return queryService.getMessage(viewer, event.scopeIdString(), event.referenceId());
        } catch (ImProtocolException ex) {
            if (ex.getCode() == ImErrorCode.MESSAGE_NOT_FOUND || ex.getCode() == ImErrorCode.ROOM_ACCESS_DENIED) {
                return redactPayload(event.payloadJson());
            }
            throw ex;
        } catch (Exception ex) {
            return redactPayload(event.payloadJson());
        }
    }

    private Map<String, Object> redactPayload(String payloadJson) {
        Map<String, Object> map = new LinkedHashMap<>();
        JsonNode node = parseNode(payloadJson);
        if (node != null && node.isObject()) {
            node.fields().forEachRemaining(e -> {
                String k = e.getKey();
                if ("text".equals(k) || "code".equals(k) || "body".equals(k) || "content".equals(k)) {
                    return;
                }
                map.put(k, codec.mapper().convertValue(e.getValue(), Object.class));
            });
        }
        map.put("redacted", true);
        return map;
    }

    private Object parsePayload(String payloadJson) {
        JsonNode node = parseNode(payloadJson);
        if (node == null) {
            return Map.of();
        }
        return codec.mapper().convertValue(node, Object.class);
    }

    private JsonNode parseNode(String payloadJson) {
        if (payloadJson == null || payloadJson.isBlank()) {
            return null;
        }
        try {
            return codec.mapper().readTree(payloadJson);
        } catch (Exception e) {
            return null;
        }
    }
}
