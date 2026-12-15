package com.shutu.im.messaging;

import com.shutu.im.persistence.ImEventRecord;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.function.Consumer;

/**
 * 测试与无 Redis 降级：发布成功后同步回调消费者。可注入失败以模拟 Redis 中断。
 */
public class InMemoryImEventBroker implements ImEventBroker {

    private final List<ImEventRecord> published = new CopyOnWriteArrayList<>();
    private final List<Consumer<ImEventRecord>> consumers = new CopyOnWriteArrayList<>();
    private volatile boolean failNext;
    private volatile boolean paused;

    public void addConsumer(Consumer<ImEventRecord> consumer) {
        consumers.add(consumer);
    }

    public void setPaused(boolean paused) {
        this.paused = paused;
    }

    public void failNext() {
        this.failNext = true;
    }

    public List<ImEventRecord> published() {
        return new ArrayList<>(published);
    }

    @Override
    public void publish(ImEventRecord event) throws Exception {
        if (paused) {
            throw new IllegalStateException("broker paused");
        }
        if (failNext) {
            failNext = false;
            throw new IllegalStateException("broker forced failure");
        }
        published.add(event);
        for (Consumer<ImEventRecord> c : consumers) {
            c.accept(event);
        }
    }
}
