package com.shutu.im.messaging;

import com.fasterxml.jackson.databind.JsonNode;
import com.shutu.im.persistence.ImEventRecord;
import com.shutu.im.protocol.ImProtocolCodec;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.data.redis.connection.Message;
import org.springframework.data.redis.connection.MessageListener;
import org.springframework.stereotype.Component;

import java.nio.charset.StandardCharsets;

/**
 * 订阅已发布事件并投递本机连接。ACK/消费确认发生在发件箱 PUBLISHED 之后，这里只做投递。
 */
@Slf4j
@Component
@RequiredArgsConstructor
public class ImEventBroadcastListener implements MessageListener {

    private final ImProtocolCodec codec;
    private final ImEventFanoutService fanoutService;

    @Override
    public void onMessage(Message message, byte[] pattern) {
        try {
            String json = new String(message.getBody(), StandardCharsets.UTF_8);
            JsonNode node = codec.mapper().readTree(json);
            String refId = node.path("referenceId").asText(null);
            if (refId != null && refId.isEmpty()) {
                refId = null;
            }
            Integer refVer = null;
            String refVerRaw = node.path("referenceVersion").asText(null);
            if (refVerRaw != null && !refVerRaw.isEmpty()) {
                try {
                    refVer = Integer.parseInt(refVerRaw);
                } catch (NumberFormatException ignored) {
                    refVer = null;
                }
            }
            ImEventRecord event = new ImEventRecord(
                    Long.parseLong(node.path("eventId").asText()),
                    node.path("scopeType").asText(),
                    Long.parseLong(node.path("scopeId").asText()),
                    Long.parseLong(node.path("eventSeq").asText()),
                    node.path("eventType").asText(),
                    refId,
                    refVer,
                    null,
                    node.path("payloadJson").asText(null),
                    "PUBLISHED",
                    0,
                    null,
                    null,
                    null,
                    null
            );
            fanoutService.deliver(event);
        } catch (Exception ex) {
            log.warn("broadcast consume failed: {}", ex.getMessage());
        }
    }
}
