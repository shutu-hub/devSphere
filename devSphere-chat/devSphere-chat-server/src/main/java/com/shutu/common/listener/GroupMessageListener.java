package com.shutu.common.listener;

import com.shutu.common.event.GroupMessageEvent;
import com.shutu.im.application.ImLegacySendAdapter;
import com.shutu.model.dto.ws.GroupMessageDTO;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.context.event.EventListener;
import org.springframework.scheduling.annotation.Async;
import org.springframework.stereotype.Component;

/**
 * 群聊落库：委托 {@link ImLegacySendAdapter} → {@link com.shutu.im.application.ImMessageCommandService}。
 */
@Slf4j
@Component
@RequiredArgsConstructor
public class GroupMessageListener {

    private final ImLegacySendAdapter legacySendAdapter;

    @Async
    @EventListener(classes = GroupMessageEvent.class)
    public void handleGroupMessage(GroupMessageEvent event) {
        GroupMessageDTO groupMessageDTO = event.getGroupMessageDTO();
        if (groupMessageDTO == null) {
            return;
        }

        try {
            legacySendAdapter.sendText(
                    groupMessageDTO.getFromUserId(),
                    groupMessageDTO.getToRoomId(),
                    groupMessageDTO.getTempId(),
                    groupMessageDTO.getContent()
            );
        } catch (Exception e) {
            log.error("群聊消息保存失败: {}, 异常: {}", groupMessageDTO, e.getMessage(), e);
        }
    }
}
