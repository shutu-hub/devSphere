-- G2 contacts, friend requests, private remarks and blocks.
-- Forward-only; no foreign keys, no UUIDs, BIGINT snowflake identifiers.
-- Authority for these sets is the /v1/sync complete enumeration; writes are service transactions.

CREATE TABLE friend_requests (
    id bigint PRIMARY KEY,
    requester_id bigint NOT NULL,
    target_id bigint NOT NULL,
    message text NOT NULL DEFAULT '',
    status text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    resolved_at timestamptz,
    CONSTRAINT friend_requests_status
        CHECK (status IN ('pending', 'accepted', 'rejected', 'cancelled')),
    CONSTRAINT friend_requests_no_self CHECK (requester_id <> target_id),
    CONSTRAINT friend_requests_message_len CHECK (char_length(message) <= 200),
    CONSTRAINT friend_requests_resolved_shape
        CHECK ((status = 'pending') = (resolved_at IS NULL))
);

-- At most one pending request per unordered pair; terminal history does not participate.
CREATE UNIQUE INDEX friend_requests_pending_pair
    ON friend_requests (LEAST(requester_id, target_id), GREATEST(requester_id, target_id))
    WHERE status = 'pending';
CREATE INDEX friend_requests_pending_incoming
    ON friend_requests (target_id, id) WHERE status = 'pending';
CREATE INDEX friend_requests_pending_outgoing
    ON friend_requests (requester_id, id) WHERE status = 'pending';

CREATE TABLE friendships (
    user_low bigint NOT NULL,
    user_high bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_low, user_high),
    CONSTRAINT friendships_order CHECK (user_low < user_high)
);

-- Reverse direction of the contact page; the primary key only serves user_low.
CREATE INDEX friendships_high_low ON friendships (user_high, user_low);

CREATE TABLE contact_remarks (
    owner_id bigint NOT NULL,
    friend_id bigint NOT NULL,
    remark text NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, friend_id),
    CONSTRAINT contact_remarks_no_self CHECK (owner_id <> friend_id),
    CONSTRAINT contact_remarks_len CHECK (char_length(remark) BETWEEN 1 AND 60)
);

CREATE TABLE user_blocks (
    owner_id bigint NOT NULL,
    blocked_id bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, blocked_id),
    CONSTRAINT user_blocks_no_self CHECK (owner_id <> blocked_id)
);

-- Backfill only active direct P1 pairs (both members still active). Existing groups are not
-- retroactively checked and historical direct pairs with a closed membership are not revived.
INSERT INTO friendships (user_low, user_high, created_at)
SELECT p.user_low, p.user_high, p.created_at
FROM room_pairs p
JOIN rooms r ON r.id = p.room_id AND r.type = 'direct'
WHERE EXISTS (
          SELECT 1 FROM room_members ml
          WHERE ml.room_id = p.room_id AND ml.user_id = p.user_low AND ml.left_at IS NULL
      )
  AND EXISTS (
          SELECT 1 FROM room_members mh
          WHERE mh.room_id = p.room_id AND mh.user_id = p.user_high AND mh.left_at IS NULL
      )
ON CONFLICT (user_low, user_high) DO NOTHING;

GRANT SELECT, INSERT, UPDATE, DELETE
    ON friend_requests, friendships, contact_remarks, user_blocks
    TO syncwave_collaboration_runtime;
