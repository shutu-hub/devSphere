package com.shutu.websocket.service.serviceImpl;

import cn.hutool.core.collection.CollUtil;
import cn.hutool.json.JSONUtil;
import com.baomidou.mybatisplus.core.conditions.query.LambdaQueryWrapper;
import com.shutu.config.ThreadPoolConfig;
import com.shutu.constant.RedisKeyConstant;
import com.shutu.im.application.CallRecordCreatedEvent;
import com.shutu.im.application.ImCallCommandService;
import com.shutu.im.application.ImCallSignalRouter;
import com.shutu.im.application.ImLegacySendAdapter;
import com.shutu.im.protocol.ImViews;
import com.shutu.model.dto.chat.RouteMessageDTO;
import com.shutu.model.dto.ws.GroupMessageDTO;
import com.shutu.model.entity.Message;
import com.shutu.model.entity.RoomFriend;
import com.shutu.model.entity.UserRoomRelate;
import com.shutu.model.enums.chat.RoomTypeEnum;
import com.shutu.model.enums.ws.WSReqTypeEnum;
import com.shutu.model.vo.message.ChatMessageVo;
import com.shutu.model.vo.ws.request.WSBaseReq;
import com.shutu.model.vo.ws.response.ChatMessageResp;
import com.shutu.model.vo.ws.response.WSBaseResp;
import com.shutu.model.vo.ws.response.WSErrorResp;
import com.shutu.model.vo.ws.response.WSMessageAck;
import com.shutu.service.RoomFriendService;
import com.shutu.service.UserLocationService;
import com.shutu.service.UserRoomRelateService;
import com.shutu.websocket.service.WebSocketService;
import com.shutu.websocket.adapter.WSAdapter;
import io.netty.channel.Channel;
import io.netty.handler.codec.http.websocketx.TextWebSocketFrame;
import io.netty.util.AttributeKey;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.beans.factory.annotation.Qualifier;
import org.springframework.context.event.EventListener;
import org.springframework.data.redis.core.StringRedisTemplate;
import org.springframework.scheduling.concurrent.ThreadPoolTaskExecutor;
import org.springframework.stereotype.Component;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;

/**
 * websocket处理类
 * 管理连接、上线/下线、消息分发（私聊、群聊）、事件发布
 */
@Component
@Slf4j
@RequiredArgsConstructor
public class WebSocketServiceImpl implements WebSocketService {

    private final StringRedisTemplate redisTemplate;
    private final UserLocationService userLocationService;
    @Qualifier(ThreadPoolConfig.WS_EXECUTOR)
    private final ThreadPoolTaskExecutor threadPoolTaskExecutor;
    public static final AttributeKey<Long> USER_ID_KEY = AttributeKey.valueOf("userId");
    private final WSAdapter wsAdapter;
    private final UserRoomRelateService userRoomRelateService;
    private final RoomFriendService roomFriendService;
    private final ImLegacySendAdapter imLegacySendAdapter;
    private final ImCallSignalRouter imCallSignalRouter;
    private final ImCallCommandService imCallCommandService;

    /**
     * 所有已连接的websocket连接列表和用户 id
     */
    private static final ConcurrentHashMap<Channel, Long> ONLINE_WS_MAP = new ConcurrentHashMap<>();

    /**
     * 所有在线的用户和对应的socket(用户可以多端登录，对应了不同的socket)
     */
    private static final ConcurrentHashMap<Long, CopyOnWriteArrayList<Channel>> ONLINE_UID_MAP = new ConcurrentHashMap<>();

    public void connect(Channel channel) {
        Long userId = channel.attr(USER_ID_KEY).get();
        // 1. 维护 Channel -> UserId 映射
        ONLINE_WS_MAP.put(channel, userId);
        // 2. 维护 UserId -> Channel[] 映射
        ONLINE_UID_MAP.computeIfAbsent(userId, k -> new CopyOnWriteArrayList<>()).add(channel);
        // 3. 注册用户位置到 Redis (User -> NodeID)
        userLocationService.register(userId);

        log.info("用户上线: {}, 当前在线人数: {}", userId, ONLINE_UID_MAP.size());
    }

    public void removed(Channel channel) {
        Long userId = ONLINE_WS_MAP.get(channel);
        if (userId != null) {
            // 1. 移除 Channel -> UserId 映射
            ONLINE_WS_MAP.remove(channel);
            // 2. 移除 UserId -> Channel[] 映射
            CopyOnWriteArrayList<Channel> channels = ONLINE_UID_MAP.get(userId);
            if (channels != null) {
                channels.remove(channel);
                // 如果该用户没有其他本机连接了，才尝试按节点 fencing 删除位置
                if (channels.isEmpty()) {
                    ONLINE_UID_MAP.remove(userId);
                    userLocationService.remove(userId);
                    // 其他节点仍有连接时视为未离线，避免跨节点误判挂断
                    boolean onlineElsewhere = userLocationService.getNode(userId) != null;
                    if (!onlineElsewhere) {
                        threadPoolTaskExecutor.execute(() -> {
                            try {
                                imCallCommandService.onConnectionClosed(userId);
                            } catch (Exception ex) {
                                log.warn("通话断线收尾失败 userId={}", userId, ex);
                            }
                        });
                    }
                }
            }
            log.info("用户下线: {}", userId);
        }
    }

    /**
     * 在线发送给所有人
     *
     * @param wsBaseResp WS基础研究
     * @param skipUid    跳过 UID
     */
    @Override
    public void sendToAllOnline(WSBaseResp<?> wsBaseResp, Long skipUid) {
        ONLINE_WS_MAP.forEach((channel, uid) -> {
            if (skipUid != null && Objects.equals(uid, skipUid)) {
                return; // 跳过指定用户
            }
            threadPoolTaskExecutor.execute(() -> sendMsg(channel, wsBaseResp));
        });
    }

    @Override
    public void sendToAllOnline(WSBaseResp<?> wsBaseResp) {
        sendToAllOnline(wsBaseResp, null);
    }

    /**
     * 给某个用户发送信息 (核心路由逻辑)
     */
    @Override
    public void sendToUid(WSBaseResp<?> wsBaseResp, Long uid) {
        // 1. 优先检查本地是否在线
        if (ONLINE_UID_MAP.containsKey(uid)) {
            sendToLocalUid(wsBaseResp, uid);
            return;
        }

        // 2. 本地不在线，查询 Redis 路由信息
        String targetNodeId = userLocationService.getNode(uid);
        if (targetNodeId != null) {
            if (userLocationService.isLocal(targetNodeId)) {
                // 极端情况：Redis 说是本机，但刚才 Map 没查到 -> 说明刚下线或脏数据，忽略
                return;
            }

            // 3. 目标在远程节点，进行 Pub/Sub 广播
            // 封装路由消息
            RouteMessageDTO routeMsg = RouteMessageDTO.builder()
                    .targetUid(uid)
                    .messageJson(JSONUtil.toJsonStr(wsBaseResp))
                    .build();

            // 发送到目标节点的专属 Topic
            String topic = RedisKeyConstant.TOPIC_NODE_ROUTE_PREFIX + targetNodeId;
            redisTemplate.convertAndSend(topic, JSONUtil.toJsonStr(routeMsg));
            log.debug("消息路由转发: uid={}, targetNode={}", uid, targetNodeId);
        } else {
            // 用户彻底离线，离线消息已落库，无需处理
            log.debug("用户离线，无需推送: uid={}", uid);
        }
    }

    /**
     * 仅推送到本机用户
     */
    @Override
    public void sendToLocalUid(WSBaseResp<?> wsBaseResp, Long uid) {
        CopyOnWriteArrayList<Channel> channels = ONLINE_UID_MAP.get(uid);
        if (CollUtil.isEmpty(channels)) {
            return;
        }
        // 推送给该用户的所有在线设备
        channels.forEach(channel -> threadPoolTaskExecutor.execute(() -> sendMsg(channel, wsBaseResp)));
    }


    @Override
    public void sendMessage(Channel channel, WSBaseReq req) {
        // 解析在调用方线程；落库与 ACK 投递业务池，ACK 仅在 DB 提交后发出（PERSISTED）
        Long fromUserId = channel.attr(USER_ID_KEY).get();
        threadPoolTaskExecutor.execute(() -> persistLegacyChatAndAck(channel, req, fromUserId));
    }

    private void persistLegacyChatAndAck(Channel channel, WSBaseReq req, Long fromUserId) {
        String tempId = null;
        try {
            if (fromUserId == null) {
                return;
            }
            ChatMessageVo chatMessage = JSONUtil.toBean(req.getData(), ChatMessageVo.class);
            tempId = chatMessage.getTempId();
            if (tempId == null) {
                return;
            }
            RoomTypeEnum roomType = RoomTypeEnum.of(chatMessage.getType());
            Long targetId = req.getUserId();
            Long roomId = resolveLegacyRoomId(roomType, fromUserId, targetId);
            if (roomId == null) {
                sendError(channel, tempId, "房间不存在");
                return;
            }

            Integer messageType = chatMessage.getMessageType() != null ? chatMessage.getMessageType() : 1;
            if (messageType == 8 || messageType == 9) {
                // 通话记录卡片只能由服务端在通话结束时写入，禁止客户端伪造
                sendError(channel, tempId, "通话记录由服务端写入");
                return;
            }
            ImViews.MessageView view = switch (messageType) {
                case 3 -> imLegacySendAdapter.sendImage(
                        fromUserId, roomId, tempId, chatMessage.getContent());
                case 6 -> imLegacySendAdapter.sendFile(
                        fromUserId, roomId, tempId, chatMessage.getContent());
                default -> imLegacySendAdapter.sendText(
                        fromUserId, roomId, tempId, chatMessage.getContent());
            };

            WSMessageAck ackData = new WSMessageAck(tempId, view.messageId(), System.currentTimeMillis());
            sendAck(channel, ackData);

            Message message = new Message();
            message.setServerMsgId(Long.valueOf(view.messageId()));
            message.setRoomId(roomId);
            message.setFromUid(fromUserId);
            message.setContent(chatMessage.getContent());
            message.setTempId(view.clientMessageId());
            message.setRoomSeq(Long.valueOf(view.messageSeq()));
            message.setType(messageType);
            message.setCreateTime(new Date());
            message.setId(Long.valueOf(view.messageId()));

            ChatMessageResp resp = wsAdapter.buildMessageResp(message, tempId);
            WSBaseResp<ChatMessageResp> wsResp = new WSBaseResp<>();
            wsResp.setType(WSReqTypeEnum.CHAT.getType());
            wsResp.setData(resp);
            sendToUid(wsResp, fromUserId);

            List<UserRoomRelate> members = userRoomRelateService.list(new LambdaQueryWrapper<UserRoomRelate>()
                    .eq(UserRoomRelate::getRoomId, roomId)
                    .ne(UserRoomRelate::getUserId, fromUserId)
                    .and(w -> w.eq(UserRoomRelate::getMembershipStatus, "ACTIVE")
                            .or()
                            .isNull(UserRoomRelate::getMembershipStatus)));
            for (UserRoomRelate member : members) {
                sendToUid(wsResp, member.getUserId());
            }
        } catch (Exception e) {
            log.error("旧 WS 落库失败 tempId={}", tempId, e);
            if (tempId != null) {
                sendError(channel, tempId, "发送失败");
            }
        }
    }

    private Long resolveLegacyRoomId(RoomTypeEnum roomType, Long fromUserId, Long targetId) {
        if (targetId == null) {
            return null;
        }
        if (roomType == RoomTypeEnum.GROUP) {
            return targetId;
        }
        long minUid = Math.min(fromUserId, targetId);
        long maxUid = Math.max(fromUserId, targetId);
        RoomFriend rf = roomFriendService.getOne(new LambdaQueryWrapper<RoomFriend>()
                .eq(RoomFriend::getUid1, minUid)
                .eq(RoomFriend::getUid2, maxUid)
                .select(RoomFriend::getRoomId));
        return rf != null ? rf.getRoomId() : null;
    }

    @Override
    public void handleRtcSignal(Channel channel, WSBaseReq req) {
        if (req == null || req.getUserId() == null) {
            return;
        }
        Long fromUserId = channel.attr(USER_ID_KEY).get();
        if (fromUserId == null) {
            log.warn("RTC 信令缺少认证身份，丢弃");
            return;
        }
        // 严禁阻塞 Netty event loop：校验、状态机与落库全部投递到业务线程池
        threadPoolTaskExecutor.execute(() -> {
            try {
                ImCallSignalRouter.RouteResult result = imCallSignalRouter.route(fromUserId, req);
                if (result != null && result.frame() != null) {
                    sendToUid(result.frame(), result.targetUserId());
                }
            } catch (Exception ex) {
                log.warn("RTC 信令处理失败 from={} target={}", fromUserId, req.getUserId(), ex);
            }
        });
    }

    /**
     * 通话记录卡片已落库：旧 WS 客户端只订阅 CHAT 帧，这里补一次房间广播。
     */
    @EventListener
    public void onCallRecordCreated(CallRecordCreatedEvent event) {
        try {
            Message message = new Message();
            message.setServerMsgId(Long.valueOf(event.messageId()));
            message.setRoomId(event.roomId());
            message.setFromUid(event.fromUserId());
            message.setContent(event.content());
            message.setTempId(event.clientMessageId());
            message.setType(event.legacyType());
            message.setCreateTime(new Date());
            message.setId(Long.valueOf(event.messageId()));

            ChatMessageResp resp = wsAdapter.buildMessageResp(message, event.clientMessageId());
            WSBaseResp<ChatMessageResp> wsResp = new WSBaseResp<>();
            wsResp.setType(WSReqTypeEnum.CHAT.getType());
            wsResp.setData(resp);

            sendToUid(wsResp, event.fromUserId());
            List<UserRoomRelate> members = userRoomRelateService.list(new LambdaQueryWrapper<UserRoomRelate>()
                    .eq(UserRoomRelate::getRoomId, event.roomId())
                    .ne(UserRoomRelate::getUserId, event.fromUserId())
                    .and(w -> w.eq(UserRoomRelate::getMembershipStatus, "ACTIVE")
                            .or()
                            .isNull(UserRoomRelate::getMembershipStatus)));
            for (UserRoomRelate member : members) {
                sendToUid(wsResp, member.getUserId());
            }
        } catch (Exception ex) {
            log.warn("通话记录广播失败 roomId={} messageId={}", event.roomId(), event.messageId(), ex);
        }
    }

    /**
     * 发送快速 ACK (只确认服务器已接收)
     */
    private void sendAck(Channel channel, WSMessageAck ackData) {
        WSBaseResp<WSMessageAck> wsBaseResp = new WSBaseResp<>();
        wsBaseResp.setType(WSReqTypeEnum.ACK.getType());
        wsBaseResp.setData(ackData);

        sendMsg(channel, wsBaseResp);
    }

    /**
     * 发送群聊信息
     * 
     * @param groupMessageDTO
     */
    private void sendGroupMessage(GroupMessageDTO groupMessageDTO) {
        WSBaseResp<ChatMessageResp> baseResp = wsAdapter.buildGroupMessageResp(groupMessageDTO);
        // 获取房间人员id数组
        List<UserRoomRelate> list = userRoomRelateService.list(
                new LambdaQueryWrapper<UserRoomRelate>().eq(UserRoomRelate::getRoomId, groupMessageDTO.getToRoomId()));
        if (list.isEmpty()) {
            return;
        }
        list.forEach(userRoomRelate -> {
            Long uid = userRoomRelate.getUserId();
            if (uid.equals(groupMessageDTO.getFromUserId())) {
                return;
            }
            sendToUid(baseResp, uid);
        });
    }

    /**
     * 发送错误通知
     * 如果写入 Redis 失败，通知前端将消息状态置为失败
     *
     * @param channel Netty Channel
     * @param tempId  前端生成的临时ID
     * @param msg     错误描述
     */
    /**
     * 发送错误通知
     * 如果写入 Redis 失败，通知前端将消息状态置为失败
     *
     * @param channel Netty Channel
     * @param tempId  前端生成的临时ID
     * @param msg     错误描述
     */
    @SuppressWarnings("unused")
    private void sendError(Channel channel, String tempId, String msg) {
        log.warn("向客户端发送错误通知: tempId={}, msg={}", tempId, msg);

        // 1. 构建错误响应体
        WSErrorResp errorData = new WSErrorResp(tempId, msg);

        // 2. 封装 WS 协议包
        WSBaseResp<WSErrorResp> wsBaseResp = new WSBaseResp<>();
        wsBaseResp.setType(WSReqTypeEnum.ERROR.getType());
        wsBaseResp.setData(errorData);

        // 3. 发送
        sendMsg(channel, wsBaseResp);
    }

    /**
     * 用户上线
     */
    private void online(Channel channel, Long uid) {

    }

    /**
     * 发送消息
     *
     * @param channel    渠道
     * @param wsBaseResp WS基础研究
     */
    private void sendMsg(Channel channel, WSBaseResp<?> wsBaseResp) {
        channel.writeAndFlush(new TextWebSocketFrame(JSONUtil.toJsonStr(wsBaseResp)));
    }

    /**
     * 用户下线
     * return 是否全下线成功
     */
    private boolean offline(Channel channel, Optional<Long> uidOptional) {
        return true;
    }

    /**
     * 心跳检测
     *
     * @param channel
     */
    @Override
    public void heartbeat(Channel channel) {
        Long userId = channel.attr(USER_ID_KEY).get();
        if (userId != null) {
            log.debug("收到用户的心跳包: {}", userId);
            userLocationService.register(userId);
        }
    }
}
