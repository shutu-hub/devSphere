package com.shutu.im.protocol;

import java.util.List;
import java.util.Map;

/**
 * 通话对外视图模型，不暴露内部表结构。
 */
public final class ImCallViews {

    private ImCallViews() {
    }

    public record CallParticipantView(
            String userId,
            String role,
            String state,
            String joinedAt,
            String leftAt
    ) {
    }

    public record CallView(
            String callId,
            String scope,
            String roomId,
            String groupId,
            String callType,
            String status,
            String endReason,
            String initiatorUserId,
            String calleeUserId,
            Integer durationSeconds,
            String startedAt,
            String answeredAt,
            String endedAt,
            List<CallParticipantView> participants
    ) {
    }

    public record IceServerConfig(
            List<Map<String, Object>> iceServers,
            int ttlSeconds
    ) {
    }
}
