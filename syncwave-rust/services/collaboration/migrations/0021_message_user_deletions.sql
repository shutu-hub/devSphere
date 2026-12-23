-- Task 8.6: per-user message deletion facts. A user delete hides only that
-- user's view; the shared message row, room sequence and other members remain
-- unchanged. Physical deletion continues to use the message tombstone fields
-- and room_events; this migration adds no foreign keys, UUIDs or triggers.

CREATE TABLE message_user_deletions (
    user_id bigint NOT NULL,
    room_id bigint NOT NULL,
    message_id bigint NOT NULL,
    deleted_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    PRIMARY KEY (user_id, message_id),
    CONSTRAINT message_user_deletions_ids_positive CHECK (
        user_id > 0 AND room_id > 0 AND message_id > 0
    )
);

CREATE INDEX message_user_deletions_room_idx
    ON message_user_deletions (room_id, user_id, message_id);

GRANT SELECT, INSERT, UPDATE, DELETE ON message_user_deletions
    TO syncwave_collaboration_runtime;
