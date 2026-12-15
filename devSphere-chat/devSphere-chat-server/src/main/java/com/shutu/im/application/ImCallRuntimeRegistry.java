package com.shutu.im.application;

import org.springframework.stereotype.Component;

import java.util.Collections;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * 节点内通话参与者快照 + 候选信令节流。
 * <p>
 * 只做性能优化，不作为权限依据：缓存缺失时调用方必须回落到数据库校验。
 */
@Component
public class ImCallRuntimeRegistry {

    private static final long TOUCH_INTERVAL_MILLIS = 5_000L;

    private final Map<Long, Set<Long>> participants = new ConcurrentHashMap<>();
    private final Map<Long, Long> lastTouchAt = new ConcurrentHashMap<>();

    public void register(long callId, Set<Long> userIds) {
        if (userIds == null || userIds.isEmpty()) {
            return;
        }
        participants.put(callId, Collections.unmodifiableSet(Set.copyOf(userIds)));
    }

    public void unregister(long callId) {
        participants.remove(callId);
        lastTouchAt.remove(callId);
    }

    public boolean known(long callId) {
        return participants.containsKey(callId);
    }

    public boolean isParticipant(long callId, long userId) {
        Set<Long> ids = participants.get(callId);
        return ids != null && ids.contains(userId);
    }

    /**
     * 候选信令节流：同一会话最多每 5 秒触发一次 last_signal_at 更新。
     *
     * @return true 表示本次应当更新数据库
     */
    public boolean shouldTouch(long callId) {
        long now = System.currentTimeMillis();
        Long previous = lastTouchAt.get(callId);
        if (previous != null && now - previous < TOUCH_INTERVAL_MILLIS) {
            return false;
        }
        lastTouchAt.put(callId, now);
        return true;
    }
}
