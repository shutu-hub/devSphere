package com.shutu.im.protocol;

/**
 * WebSocket 协议 v2 帧。version 与 HTTP /im/v1 路径版本独立。
 */
public record ImWsFrame(
        int version,
        String requestId,
        String type,
        String eventId,
        String scope,
        String scopeId,
        String eventSeq,
        Object data,
        ImViews.ErrorBody error
) {
    public static ImWsFrame request(String requestId, ImEventType type, Object data) {
        return new ImWsFrame(ImIdRules.WS_PROTOCOL_VERSION, requestId, type.name(),
                null, null, null, null, data, null);
    }

    public static ImWsFrame ack(String requestId, Object data) {
        return new ImWsFrame(ImIdRules.WS_PROTOCOL_VERSION, requestId, ImEventType.MESSAGE_ACK.name(),
                null, null, null, null, data, null);
    }

    public static ImWsFrame event(ImEventType type, String eventId, String scope, String scopeId,
                                  String eventSeq, Object data) {
        return new ImWsFrame(ImIdRules.WS_PROTOCOL_VERSION, null, type.name(),
                eventId, scope, scopeId, eventSeq, data, null);
    }

    public static ImWsFrame error(String requestId, ImViews.ErrorBody error) {
        return new ImWsFrame(ImIdRules.WS_PROTOCOL_VERSION, requestId, ImEventType.ERROR.name(),
                null, null, null, null, null, error);
    }
}
