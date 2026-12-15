package com.shutu.im.messaging;

import com.fasterxml.jackson.databind.JsonNode;
import com.shutu.im.application.ImEventWriter;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.ws.ImWsV2Service;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.data.redis.connection.Message;
import org.springframework.data.redis.connection.MessageListener;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Component;
import org.springframework.transaction.support.TransactionTemplate;

import javax.sql.DataSource;
import java.nio.charset.StandardCharsets;
import java.sql.Connection;
import java.util.Map;

/**
 * 认证服务撤销会话后的实时失效传播。PING 不作为有效性证明。
 * 多节点订阅同一 Pub/Sub：本机关闭连接；USER 事件在行锁 + 唯一键下按 sessionId 只落一次。
 */
@Slf4j
@Component
@RequiredArgsConstructor
public class ImSessionRevokeListener implements MessageListener {

    public static final String TOPIC = "im:session:revoked";

    private final ImProtocolCodec codec;
    private final ImWsV2Service wsV2Service;
    private final DataSource dataSource;
    private final TransactionTemplate transactionTemplate;

    @Override
    public void onMessage(Message message, byte[] pattern) {
        try {
            String json = new String(message.getBody(), StandardCharsets.UTF_8);
            JsonNode node = codec.mapper().readTree(json);
            String sessionId = node.path("sessionId").asText(null);
            long userId = node.path("userId").asLong(0L);
            String deviceId = node.path("deviceId").asText("");
            log.info("session revoked signal sessionId={} userId={}", sessionId, userId);
            if (sessionId != null) {
                wsV2Service.closeSession(sessionId);
            }
            if (userId > 0 && sessionId != null && !sessionId.isBlank()) {
                recordSessionRevokedOnce(userId, sessionId, deviceId);
            }
        } catch (Exception ex) {
            log.warn("session revoke consume failed: {}", ex.getMessage());
        }
    }

    private void recordSessionRevokedOnce(long userId, String sessionId, String deviceId) {
        transactionTemplate.executeWithoutResult(status -> {
            Connection conn = DataSourceUtils.getConnection(dataSource);
            try {
                ImEventWriter.writeUserOnceByReference(conn, codec, userId, ImEventType.SESSION_REVOKED,
                        sessionId, null, Map.of(
                                "sessionId", sessionId,
                                "deviceId", deviceId == null ? "" : deviceId));
            } catch (Exception ex) {
                throw new IllegalStateException("record SESSION_REVOKED failed: " + ex.getMessage(), ex);
            }
        });
    }
}
