package com.shutu.im.protocol;

/**
 * 通话 HTTP 请求体。clientMutationId 用于幂等重放。
 */
public final class ImCallRequests {

    private ImCallRequests() {
    }

    public record CreateCall(
            String scope,
            String calleeUserId,
            String groupId,
            String callType,
            String clientMutationId
    ) {
    }

    public record CallAction(
            String reason,
            String clientMutationId
    ) {
    }
}
