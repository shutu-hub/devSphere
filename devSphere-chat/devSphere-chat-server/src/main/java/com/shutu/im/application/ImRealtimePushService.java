package com.shutu.im.application;

import com.shutu.im.messaging.ImOutboxPublisher;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImViews;
import com.shutu.im.protocol.ImWsFrame;
import com.shutu.im.ws.ImWsV2Service;
import lombok.RequiredArgsConstructor;
import org.springframework.beans.factory.ObjectProvider;
import org.springframework.stereotype.Service;

/**
 * HTTP / WS 共用的实时推送出口。本机直推是加速路径；可靠投递依赖发件箱。
 * 直推必须带上与 im_event 一致的 eventId/eventSeq，便于客户端去重。
 */
@Service
@RequiredArgsConstructor
public class ImRealtimePushService {

    private final ImWsV2Service wsV2Service;
    private final ObjectProvider<ImOutboxPublisher> outboxPublisher;

    public void notifyMessageCreated(ImViews.MessageView view, long senderUserId) {
        if (view == null || view.roomId() == null) {
            return;
        }
        long roomId = Long.parseLong(view.roomId());
        wsV2Service.broadcastRoomEvent(roomId, senderUserId,
                ImWsFrame.event(ImEventType.MESSAGE_CREATED, view.eventId(), "ROOM", view.roomId(),
                        view.eventSeq(), view));
        ImOutboxPublisher publisher = outboxPublisher.getIfAvailable();
        if (publisher != null) {
            publisher.kick();
        }
    }
}
