package com.shutu.im.messaging;

import com.shutu.im.persistence.ImEventRecord;

/**
 * 事务提交后的事件传输。成功只表示“已发布到 Redis/内存总线”，不表示设备已收到或已读。
 */
public interface ImEventBroker {

    String STREAM_KEY = "im:event:v2";
    String GROUP = "im-event-v2";
    String NODE_TOPIC_PREFIX = "im:event:v2:node:";

    void publish(ImEventRecord event) throws Exception;
}
