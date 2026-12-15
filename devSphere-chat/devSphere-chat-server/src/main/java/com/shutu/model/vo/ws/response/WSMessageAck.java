package com.shutu.model.vo.ws.response;

import lombok.AllArgsConstructor;
import lombok.Data;
import lombok.NoArgsConstructor;

import java.time.format.DateTimeFormatter;
import java.util.Date;

/**
 * 消息发送确认 (Server ACK)。
 * 旧 WS 路径与 v2 一致：仅在 DB 提交成功后发出（PERSISTED）。
 */
@Data
@AllArgsConstructor
@NoArgsConstructor
public class WSMessageAck {
    /**
     * 前端生成的临时ID
     */
    private String tempId;

    private String serverMsgId;

    private Date serverTs;

    public WSMessageAck(String tempId, String serverMsgId, long serverTs) {
        this.tempId = tempId;
        this.serverMsgId = serverMsgId;
        this.serverTs = new Date(serverTs);
    }
}