package com.shutu.im.persistence;

import java.sql.Timestamp;

/**
 * im_event 行。不作为对外 API 视图。
 */
public record ImEventRecord(
        long eventId,
        String scopeType,
        long scopeId,
        long eventSeq,
        String eventType,
        String referenceId,
        Integer referenceVersion,
        String audienceJson,
        String payloadJson,
        String publishStatus,
        int publishAttempts,
        Timestamp nextAttemptAt,
        String leaseOwner,
        Timestamp leaseUntil,
        Timestamp createdAt
) {
    public String eventIdString() {
        return Long.toString(eventId);
    }

    public String eventSeqString() {
        return Long.toString(eventSeq);
    }

    public String scopeIdString() {
        return Long.toString(scopeId);
    }
}
