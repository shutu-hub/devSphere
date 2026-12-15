package com.shutu.common.listener;

import com.baomidou.mybatisplus.core.conditions.query.LambdaQueryWrapper;
import com.shutu.common.event.PrivateMessageEvent;
import com.shutu.im.application.ImLegacySendAdapter;
import com.shutu.model.dto.ws.PrivateMessageDTO;
import com.shutu.model.entity.RoomFriend;
import com.shutu.service.RoomFriendService;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.context.event.EventListener;
import org.springframework.scheduling.annotation.Async;
import org.springframework.stereotype.Component;

/**
 * 私聊落库：委托 {@link ImLegacySendAdapter} → {@link com.shutu.im.application.ImMessageCommandService}。
 */
@Slf4j
@Component
@RequiredArgsConstructor
public class PrivateMessageListener {

    private final RoomFriendService roomFriendService;
    private final ImLegacySendAdapter legacySendAdapter;

    @Async
    @EventListener(classes = PrivateMessageEvent.class)
    public void handlePrivateMessage(PrivateMessageEvent event) {
        PrivateMessageDTO privateMessageDTO = event.getPrivateMessageDTO();
        if (privateMessageDTO == null) {
            return;
        }

        try {
            Long uid1 = privateMessageDTO.getFromUserId();
            Long uid2 = privateMessageDTO.getToUserId();
            Long smallerUid = Math.min(uid1, uid2);
            Long largerUid = Math.max(uid1, uid2);

            RoomFriend roomFriend = roomFriendService.getOne(
                    new LambdaQueryWrapper<RoomFriend>()
                            .eq(RoomFriend::getUid1, smallerUid)
                            .eq(RoomFriend::getUid2, largerUid)
            );

            if (roomFriend == null) {
                log.error("严重错误：找不到私聊房间, From: {}, To: {}", uid1, uid2);
                return;
            }

            legacySendAdapter.sendText(
                    privateMessageDTO.getFromUserId(),
                    roomFriend.getRoomId(),
                    privateMessageDTO.getTempId(),
                    privateMessageDTO.getContent()
            );
        } catch (Exception e) {
            log.error("私聊消息保存失败: {}, 异常: {}", privateMessageDTO, e.getMessage(), e);
        }
    }
}
