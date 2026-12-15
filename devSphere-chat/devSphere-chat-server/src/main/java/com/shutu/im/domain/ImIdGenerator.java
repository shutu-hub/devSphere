package com.shutu.im.domain;

import com.baomidou.mybatisplus.core.toolkit.IdWorker;

/**
 * 规范消息/事件 ID。不使用分表自增 id 作为对外全局消息 ID。
 */
public final class ImIdGenerator {

    private ImIdGenerator() {
    }

    public static long nextMessageId() {
        return IdWorker.getId();
    }

    public static long nextEventId() {
        return IdWorker.getId();
    }

    public static long nextCallId() {
        return IdWorker.getId();
    }
}
