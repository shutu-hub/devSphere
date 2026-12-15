package com.shutu.im.application;

import com.shutu.im.domain.ImActor;
import com.shutu.im.protocol.ImIdRules;
import com.shutu.im.protocol.ImMessageKind;
import com.shutu.im.protocol.ImRequests;
import com.shutu.im.protocol.ImViews;
import org.springframework.stereotype.Component;

import java.nio.charset.StandardCharsets;
import java.util.UUID;

/**
 * 旧私聊/群聊落库入口适配到 {@link ImMessageCommandService}。
 * 非 UUID 的 tempId 映射为稳定 UUID，保证同 temp 重试仍幂等。
 */
@Component
public class ImLegacySendAdapter {

    private final ImMessageCommandService commandService;

    public ImLegacySendAdapter(ImMessageCommandService commandService) {
        this.commandService = commandService;
    }

    public ImViews.MessageView sendText(long fromUserId, long roomId, String tempId, String content) {
        return send(fromUserId, roomId, tempId, ImMessageKind.TEXT, content);
    }

    public ImViews.MessageView sendImage(long fromUserId, long roomId, String tempId, String content) {
        return send(fromUserId, roomId, tempId, ImMessageKind.IMAGE, content);
    }

    public ImViews.MessageView sendFile(long fromUserId, long roomId, String tempId, String content) {
        return send(fromUserId, roomId, tempId, ImMessageKind.FILE, content);
    }

    private ImViews.MessageView send(long fromUserId, long roomId, String tempId,
                                     ImMessageKind kind, String content) {
        String clientMessageId = toClientMessageId(tempId);
        ImRequests.SendMessage req = new ImRequests.SendMessage(
                Long.toString(roomId),
                clientMessageId,
                kind.name(),
                new ImRequests.MessageBody(content == null ? "" : content, null, null, null),
                null
        );
        return commandService.send(ImActor.ofUser(fromUserId), req);
    }

    /**
     * 通话记录卡片。由服务端在通话结束时写入，客户端发送入口会拒绝该 kind。
     * content 承载前端已解析的令牌：DURATION:MM:SS / CANCELLED / REJECTED / MISSED / BUSY。
     */
    public ImViews.MessageView sendCallRecord(long fromUserId, long roomId, ImMessageKind kind,
                                              String token, String callId) {
        String clientMessageId = callRecordClientMessageId(callId);
        ImRequests.SendMessage req = new ImRequests.SendMessage(
                Long.toString(roomId),
                clientMessageId,
                kind.name(),
                new ImRequests.MessageBody(token == null ? "" : token, null, null, null),
                null
        );
        return commandService.sendServerMessage(ImActor.ofUser(fromUserId), req);
    }

    /** 同一通话只产生一条记录卡片：由 callId 派生稳定 UUID，重放不会生成新气泡。 */
    public static String callRecordClientMessageId(String callId) {
        return UUID.nameUUIDFromBytes(("call:" + callId).getBytes(StandardCharsets.UTF_8)).toString();
    }

    public static String toClientMessageId(String tempId) {
        if (tempId == null || tempId.isBlank()) {
            return ImIdRules.newClientMessageId();
        }
        String trimmed = tempId.trim();
        try {
            return ImIdRules.requireClientMessageId(trimmed);
        } catch (IllegalArgumentException ex) {
            return UUID.nameUUIDFromBytes(("legacy:" + trimmed).getBytes(StandardCharsets.UTF_8)).toString();
        }
    }
}
