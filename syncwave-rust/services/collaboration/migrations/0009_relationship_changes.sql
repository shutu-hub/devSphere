-- Add relationship queries and incremental sync.
-- Forward-only; no foreign keys, no UUIDs, BIGINT snowflake identifiers.
-- Existing friends, requests, remarks, blocks and direct-room data are preserved.

CREATE TABLE relationship_versions (
    owner_id bigint PRIMARY KEY,
    change_seq bigint NOT NULL DEFAULT 0,
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT relationship_versions_nonnegative CHECK (change_seq >= 0)
);

CREATE TABLE relationship_changes (
    owner_id bigint NOT NULL,
    change_seq bigint NOT NULL,
    target_id bigint NOT NULL,
    relation text NOT NULL,
    change text NOT NULL,
    remark text,
    subject_created_at timestamptz NOT NULL,
    changed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, change_seq),
    CONSTRAINT relationship_changes_seq_positive CHECK (change_seq > 0),
    CONSTRAINT relationship_changes_distinct_users CHECK (owner_id <> target_id),
    CONSTRAINT relationship_changes_relation CHECK (relation IN ('friend', 'block')),
    CONSTRAINT relationship_changes_action CHECK (
        (relation = 'friend' AND change IN ('insert', 'update', 'delete'))
        OR (relation = 'block' AND change IN ('insert', 'delete'))
    ),
    CONSTRAINT relationship_changes_block_remark CHECK (relation = 'friend' OR remark IS NULL),
    CONSTRAINT relationship_changes_remark_len CHECK (remark IS NULL OR char_length(remark) <= 60)
);

CREATE INDEX relationship_changes_owner_relation_seq
    ON relationship_changes (owner_id, relation, change_seq);
CREATE INDEX friend_requests_target_created_idx
    ON friend_requests (target_id, created_at DESC, id DESC);
CREATE INDEX friend_requests_requester_created_idx
    ON friend_requests (requester_id, created_at DESC, id DESC);
CREATE INDEX friendships_low_created_idx
    ON friendships (user_low, created_at DESC, user_high DESC);
CREATE INDEX friendships_high_created_idx
    ON friendships (user_high, created_at DESC, user_low DESC);
CREATE INDEX user_blocks_owner_created_idx
    ON user_blocks (owner_id, created_at DESC, blocked_id DESC);

GRANT SELECT, INSERT, UPDATE
    ON relationship_versions
    TO syncwave_collaboration_runtime;
GRANT SELECT, INSERT
    ON relationship_changes
    TO syncwave_collaboration_runtime;
