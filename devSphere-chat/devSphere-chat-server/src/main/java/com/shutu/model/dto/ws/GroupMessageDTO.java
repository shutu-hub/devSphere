package com.shutu.model.dto.ws;

import lombok.AllArgsConstructor;
import lombok.Builder;
import lombok.Data;
import lombok.NoArgsConstructor;

import java.io.Serializable;

/**
 * 群聊 DTO
 */
@Data
@Builder
@AllArgsConstructor
@NoArgsConstructor
public class GroupMessageDTO implements Serializable {

    private Long fromUserId;

    private Long toRoomId;

    private String content;

    /** 客户端临时 ID；新路径映射为 clientMessageId */
    private String tempId;

    private static final long serialVersionUID = 1L;
}
