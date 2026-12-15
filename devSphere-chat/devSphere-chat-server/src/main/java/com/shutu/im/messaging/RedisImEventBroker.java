package com.shutu.im.messaging;

import com.shutu.im.persistence.ImEventRecord;
import com.shutu.im.protocol.ImProtocolCodec;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.boot.autoconfigure.condition.ConditionalOnBean;
import org.springframework.data.redis.connection.stream.MapRecord;
import org.springframework.data.redis.connection.stream.StreamRecords;
import org.springframework.data.redis.core.StringRedisTemplate;
import org.springframework.stereotype.Component;

import java.util.LinkedHashMap;
import java.util.Map;

@Slf4j
@Component
@RequiredArgsConstructor
@ConditionalOnBean(StringRedisTemplate.class)
public class RedisImEventBroker implements ImEventBroker {

    public static final String BROADCAST_TOPIC = "im:event:v2:broadcast";

    private final StringRedisTemplate redisTemplate;
    private final ImProtocolCodec codec;

    @Override
    public void publish(ImEventRecord event) {
        // 保留 referenceId/version，跨节点投影依赖它们
        Map<String, String> body = new LinkedHashMap<>();
        body.put("eventId", event.eventIdString());
        body.put("scopeType", event.scopeType());
        body.put("scopeId", event.scopeIdString());
        body.put("eventSeq", event.eventSeqString());
        body.put("eventType", event.eventType());
        body.put("referenceId", event.referenceId() == null ? "" : event.referenceId());
        body.put("referenceVersion",
                event.referenceVersion() == null ? "" : Integer.toString(event.referenceVersion()));
        body.put("payloadJson", event.payloadJson() == null ? "" : event.payloadJson());
        MapRecord<String, String, String> record = StreamRecords.mapBacked(body).withStreamKey(STREAM_KEY);
        redisTemplate.opsForStream().add(record);
        redisTemplate.convertAndSend(BROADCAST_TOPIC, codec.toJson(body));
    }
}
