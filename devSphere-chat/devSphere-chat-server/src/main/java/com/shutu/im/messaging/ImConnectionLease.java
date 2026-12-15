package com.shutu.im.messaging;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;

/**
 * 连接级租约。删除必须带 version，避免旧回调杀掉新连接。
 */
public class ImConnectionLease {

    public record Lease(
            String connectionId,
            long userId,
            String deviceId,
            String sessionId,
            String nodeId,
            long version,
            long lastHeartbeatAt,
            long expiresAt
    ) {
        public String encode() {
            return version + "|" + nullToEmpty(nodeId) + "|" + nullToEmpty(deviceId) + "|"
                    + nullToEmpty(sessionId) + "|" + expiresAt + "|" + lastHeartbeatAt + "|" + userId;
        }

        public static Lease parse(String connectionId, String raw) {
            if (raw == null) {
                return null;
            }
            String[] p = raw.split("\\|", -1);
            if (p.length < 7) {
                return null;
            }
            return new Lease(connectionId, Long.parseLong(p[6]), emptyToNull(p[2]), emptyToNull(p[3]),
                    emptyToNull(p[1]), Long.parseLong(p[0]), Long.parseLong(p[5]), Long.parseLong(p[4]));
        }
    }

    private final ConcurrentHashMap<Long, ConcurrentHashMap<String, String>> store = new ConcurrentHashMap<>();

    public Lease register(long userId, String connectionId, String deviceId, String sessionId, String nodeId,
                          long ttlMs) {
        long now = System.currentTimeMillis();
        ConcurrentHashMap<String, String> map = store.computeIfAbsent(userId, k -> new ConcurrentHashMap<>());
        String existing = map.get(connectionId);
        long version = 1L;
        if (existing != null) {
            Lease prev = Lease.parse(connectionId, existing);
            version = prev == null ? 1L : prev.version() + 1;
        }
        Lease lease = new Lease(connectionId, userId, deviceId, sessionId, nodeId, version, now, now + ttlMs);
        map.put(connectionId, lease.encode());
        return lease;
    }

    public boolean heartbeat(long userId, String connectionId, long version, long ttlMs) {
        ConcurrentHashMap<String, String> map = store.get(userId);
        if (map == null) {
            return false;
        }
        String existing = map.get(connectionId);
        Lease prev = Lease.parse(connectionId, existing);
        if (prev == null || prev.version() != version) {
            return false;
        }
        long now = System.currentTimeMillis();
        Lease next = new Lease(connectionId, userId, prev.deviceId(), prev.sessionId(), prev.nodeId(),
                version, now, now + ttlMs);
        return map.replace(connectionId, existing, next.encode());
    }

    public boolean removeIfVersion(long userId, String connectionId, long version) {
        ConcurrentHashMap<String, String> map = store.get(userId);
        if (map == null) {
            return false;
        }
        String existing = map.get(connectionId);
        Lease prev = Lease.parse(connectionId, existing);
        if (prev == null || prev.version() != version) {
            return false;
        }
        boolean removed = map.remove(connectionId, existing);
        if (map.isEmpty()) {
            store.remove(userId, map);
        }
        return removed;
    }

    public List<Lease> list(long userId) {
        ConcurrentHashMap<String, String> map = store.get(userId);
        List<Lease> out = new ArrayList<>();
        if (map == null) {
            return out;
        }
        long now = System.currentTimeMillis();
        for (Map.Entry<String, String> e : map.entrySet()) {
            Lease lease = Lease.parse(e.getKey(), e.getValue());
            if (lease != null && lease.expiresAt() >= now) {
                out.add(lease);
            }
        }
        return out;
    }

    public List<String> nodeIds(long userId) {
        return list(userId).stream().map(Lease::nodeId).filter(Objects::nonNull).distinct().toList();
    }

    private static String nullToEmpty(String s) {
        return s == null ? "" : s;
    }

    private static String emptyToNull(String s) {
        return s == null || s.isEmpty() ? null : s;
    }
}
