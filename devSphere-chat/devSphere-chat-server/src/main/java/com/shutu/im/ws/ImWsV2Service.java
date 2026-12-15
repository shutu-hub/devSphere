package com.shutu.im.ws;

import com.shutu.commons.security.cache.TokenStoreCache;
import com.shutu.commons.security.user.UserDetail;
import com.shutu.config.ThreadPoolConfig;
import com.shutu.config.NodeConfig;
import com.shutu.im.application.ImMessageCommandService;
import com.shutu.im.domain.ImActor;
import com.shutu.im.messaging.ImConnectionLease;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImProtocolCodec;
import com.shutu.im.protocol.ImProtocolException;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import com.shutu.im.protocol.ImWsFrame;
import com.shutu.service.UserRoomRelateService;
import com.baomidou.mybatisplus.core.conditions.query.LambdaQueryWrapper;
import com.shutu.model.entity.UserRoomRelate;
import io.netty.channel.Channel;
import io.netty.channel.ChannelFutureListener;
import io.netty.handler.codec.http.websocketx.TextWebSocketFrame;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.beans.factory.annotation.Qualifier;
import org.springframework.scheduling.concurrent.ThreadPoolTaskExecutor;
import org.springframework.stereotype.Service;

import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;

/**
 * WebSocket v2：帧解析与发送在业务线程池执行，禁止阻塞 Netty event loop。
 * ACK 仅表示 DB 提交成功（PERSISTED）。
 */
@Slf4j
@Service
@RequiredArgsConstructor
public class ImWsV2Service {

    private static final long LEASE_TTL_MS = 60_000L;

    private final ImProtocolCodec codec;
    private final ImMessageCommandService commandService;
    private final TokenStoreCache tokenStoreCache;
    private final UserRoomRelateService userRoomRelateService;
    private final ImConnectionLease connectionLease;
    private final NodeConfig nodeConfig;
    @Qualifier(ThreadPoolConfig.WS_EXECUTOR)
    private final ThreadPoolTaskExecutor wsExecutor;

    /** userId -> channels（本机 v2 连接） */
    private final ConcurrentHashMap<Long, CopyOnWriteArrayList<Channel>> online = new ConcurrentHashMap<>();

    public void register(Channel channel) {
        Long userId = channel.attr(ImWsAttributes.USER_ID).get();
        if (userId == null) {
            return;
        }
        String connectionId = channel.attr(ImWsAttributes.CONNECTION_ID).get();
        if (connectionId == null || connectionId.isBlank()) {
            connectionId = "c_" + UUID.randomUUID();
            channel.attr(ImWsAttributes.CONNECTION_ID).set(connectionId);
        }
        ImConnectionLease.Lease lease = connectionLease.register(
                userId,
                connectionId,
                channel.attr(ImWsAttributes.DEVICE_ID).get(),
                channel.attr(ImWsAttributes.SESSION_ID).get(),
                nodeConfig.getNodeId(),
                LEASE_TTL_MS
        );
        channel.attr(ImWsAttributes.LEASE_VERSION).set(lease.version());
        online.computeIfAbsent(userId, k -> new CopyOnWriteArrayList<>()).add(channel);
        channel.attr(ImWsAttributes.PROTOCOL_VERSION).set(ImIdRules.WS_PROTOCOL_VERSION);
    }

    public void unregister(Channel channel) {
        Long userId = channel.attr(ImWsAttributes.USER_ID).get();
        if (userId == null) {
            return;
        }
        String connectionId = channel.attr(ImWsAttributes.CONNECTION_ID).get();
        Long version = channel.attr(ImWsAttributes.LEASE_VERSION).get();
        if (connectionId != null && version != null) {
            connectionLease.removeIfVersion(userId, connectionId, version);
        }
        CopyOnWriteArrayList<Channel> list = online.get(userId);
        if (list != null) {
            list.remove(channel);
            if (list.isEmpty()) {
                online.remove(userId);
            }
        }
    }

    /** 按 session 关闭本机连接（设备撤销传播）。 */
    public void closeSession(String sessionId) {
        if (sessionId == null || sessionId.isBlank()) {
            return;
        }
        for (CopyOnWriteArrayList<Channel> channels : online.values()) {
            for (Channel ch : channels) {
                if (sessionId.equals(ch.attr(ImWsAttributes.SESSION_ID).get())) {
                    writeError(ch, null, new ImProtocolException(ImErrorCode.SESSION_REVOKED, "session revoked"));
                    ch.close();
                }
            }
        }
    }

    /**
     * 在 event loop 上只做投递；解析/DB/推送均在业务池。
     */
    public void handleTextAsync(Channel channel, String text) {
        wsExecutor.execute(() -> {
            try {
                handleText(channel, text);
            } catch (Exception e) {
                log.error("WS v2 handle failed", e);
                writeError(channel, null, new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "internal error"));
            }
        });
    }

    void handleText(Channel channel, String text) {
        ImWsFrame frame;
        try {
            frame = codec.parseFrame(text);
        } catch (ImProtocolException ex) {
            writeError(channel, null, ex);
            return;
        }

        ImEventType type;
        try {
            type = ImEventType.valueOf(frame.type());
        } catch (Exception e) {
            writeError(channel, frame.requestId(),
                    new ImProtocolException(ImErrorCode.UNKNOWN_FRAME_TYPE, "unknown type"));
            return;
        }

        switch (type) {
            case PING -> writeFrame(channel, new ImWsFrame(
                    ImIdRules.WS_PROTOCOL_VERSION, frame.requestId(), ImEventType.PONG.name(),
                    null, null, null, null, Map.of("ts", codec.formatInstant(java.time.Instant.now())), null));
            case MESSAGE_SEND -> handleSend(channel, frame);
            case PONG -> {
                // ignore
            }
            default -> writeError(channel, frame.requestId(),
                    new ImProtocolException(ImErrorCode.VALIDATION_FAILED, "unsupported type for client: " + type));
        }
    }

    private void handleSend(Channel channel, ImWsFrame frame) {
        ImActor actor = requireActor(channel, frame.requestId());
        if (actor == null) {
            return;
        }
        try {
            ImRequests.SendMessage req = codec.parseSendMessage(frame.data());
            ImViews.MessageView view = commandService.send(actor, req);
            ImViews.AckPersisted ack = commandService.toAck(view);
            writeFrame(channel, ImWsFrame.ack(frame.requestId(), ack));

            // 推送由 ImRealtimePushService / 本方法共用 broadcastRoomEvent
            broadcastRoomEvent(Long.parseLong(view.roomId()), actor.userId(),
                    ImWsFrame.event(ImEventType.MESSAGE_CREATED, view.eventId(), "ROOM", view.roomId(),
                            view.eventSeq(), view));
        } catch (ImProtocolException ex) {
            writeError(channel, frame.requestId(), ex);
        } catch (Exception ex) {
            log.error("MESSAGE_SEND failed", ex);
            writeError(channel, frame.requestId(),
                    new ImProtocolException(ImErrorCode.SERVICE_UNAVAILABLE, "send failed"));
        }
    }

    private ImActor requireActor(Channel channel, String requestId) {
        Long userId = channel.attr(ImWsAttributes.USER_ID).get();
        if (userId == null || userId <= 0) {
            writeError(channel, requestId, new ImProtocolException(ImErrorCode.AUTH_REQUIRED, "not authenticated"));
            channel.close();
            return null;
        }
        String token = channel.attr(ImWsAttributes.ACCESS_TOKEN).get();
        if (token != null) {
            UserDetail user = tokenStoreCache.getUser(token);
            if (user == null) {
                writeError(channel, requestId,
                        new ImProtocolException(ImErrorCode.SESSION_EXPIRED, "session expired or revoked"));
                channel.close();
                return null;
            }
            if (!userId.equals(user.getId())) {
                writeError(channel, requestId, new ImProtocolException(ImErrorCode.AUTH_REQUIRED, "token user mismatch"));
                channel.close();
                return null;
            }
        }
        String sessionId = channel.attr(ImWsAttributes.SESSION_ID).get();
        String deviceId = channel.attr(ImWsAttributes.DEVICE_ID).get();
        return ImActor.of(userId, sessionId, deviceId);
    }

    /** 供 HTTP 发送路径复用：仅推给 ACTIVE 成员（含发送者其它设备）。 */
    public void broadcastRoomEvent(long roomId, long skipUserId, ImWsFrame event) {
        List<UserRoomRelate> members = userRoomRelateService.list(new LambdaQueryWrapper<UserRoomRelate>()
                .eq(UserRoomRelate::getRoomId, roomId)
                .and(w -> w.eq(UserRoomRelate::getMembershipStatus, "ACTIVE")
                        .or()
                        .isNull(UserRoomRelate::getMembershipStatus))
                .select(UserRoomRelate::getUserId, UserRoomRelate::getMembershipStatus));
        for (UserRoomRelate m : members) {
            if (m.getUserId() == null || m.getUserId() == skipUserId) {
                continue;
            }
            pushToUser(m.getUserId(), event);
        }
        // 也推给发送者其它设备
        pushToUser(skipUserId, event);
    }

    private void pushToUser(long userId, ImWsFrame event) {
        pushToUserNonBlocking(userId, event);
    }

    /**
     * 慢连接/不可写则跳过，不阻塞调用方。重复到达由客户端按 eventId 去重。
     */
    public void pushToUserNonBlocking(long userId, ImWsFrame event) {
        CopyOnWriteArrayList<Channel> channels = online.get(userId);
        if (channels == null) {
            return;
        }
        for (Channel ch : channels) {
            if (!ch.isActive()) {
                continue;
            }
            if (!ch.isWritable()) {
                log.warn("skip slow ws connection userId={} channel={}", userId, ch.id());
                continue;
            }
            writeFrame(ch, event);
        }
    }

    private void writeError(Channel channel, String requestId, ImProtocolException ex) {
        writeFrame(channel, ImWsFrame.error(requestId, ex.toErrorBody(requestId)));
    }

    private void writeFrame(Channel channel, ImWsFrame frame) {
        if (channel == null || !channel.isActive()) {
            return;
        }
        String json = codec.toJson(frame);
        channel.eventLoop().execute(() ->
                channel.writeAndFlush(new TextWebSocketFrame(json)).addListener((ChannelFutureListener) f -> {
                    if (!f.isSuccess()) {
                        log.warn("ws write failed channel={}: {}", channel.id(),
                                f.cause() == null ? "unknown" : f.cause().getMessage());
                    }
                }));
    }
}
