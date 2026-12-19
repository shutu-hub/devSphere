-- Syncwave Collaboration BIGINT/Snowflake baseline. Forward-only; do not edit after release.

CREATE TABLE rooms (
    id bigint PRIMARY KEY,
    type text NOT NULL,
    name text,
    created_by bigint NOT NULL,
    last_seq bigint NOT NULL DEFAULT 0,
    last_change_seq bigint NOT NULL DEFAULT 0,
    acl_version bigint NOT NULL DEFAULT 1,
    last_activity_at timestamptz NOT NULL DEFAULT now(),
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT rooms_type CHECK (type IN ('direct', 'group')),
    CONSTRAINT rooms_name_shape CHECK (
        (type = 'direct' AND name IS NULL)
        OR (type = 'group' AND name IS NOT NULL AND char_length(name) BETWEEN 1 AND 60)
    ),
    CONSTRAINT rooms_last_seq_nonnegative CHECK (last_seq >= 0),
    CONSTRAINT rooms_last_change_seq_nonnegative CHECK (last_change_seq >= 0),
    CONSTRAINT rooms_acl_version_positive CHECK (acl_version >= 1)
);

CREATE INDEX rooms_activity_idx ON rooms (last_activity_at DESC, id);

CREATE TABLE room_pairs (
    room_id bigint PRIMARY KEY REFERENCES rooms (id) ON DELETE RESTRICT,
    user_low bigint NOT NULL,
    user_high bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT room_pairs_user_order CHECK (user_low < user_high),
    CONSTRAINT room_pairs_pair_unique UNIQUE (user_low, user_high)
);

CREATE TABLE room_members (
    room_id bigint NOT NULL REFERENCES rooms (id) ON DELETE RESTRICT,
    user_id bigint NOT NULL,
    membership_epoch bigint NOT NULL,
    role text NOT NULL,
    join_seq bigint NOT NULL,
    last_read_seq bigint NOT NULL,
    muted_until timestamptz,
    joined_at timestamptz NOT NULL DEFAULT now(),
    left_at timestamptz,
    PRIMARY KEY (room_id, user_id, membership_epoch),
    CONSTRAINT room_members_epoch_positive CHECK (membership_epoch > 0),
    CONSTRAINT room_members_role CHECK (role IN ('owner', 'member')),
    CONSTRAINT room_members_join_seq_nonnegative CHECK (join_seq >= 0),
    CONSTRAINT room_members_read_seq_visible CHECK (
        last_read_seq >= join_seq
    ),
    CONSTRAINT room_members_left_after_join CHECK (
        left_at IS NULL OR left_at >= joined_at
    )
);

CREATE UNIQUE INDEX room_members_active_pair
    ON room_members (room_id, user_id) WHERE left_at IS NULL;
CREATE INDEX room_members_active_user_idx
    ON room_members (user_id) WHERE left_at IS NULL;
CREATE INDEX room_members_room_idx ON room_members (room_id);

CREATE TABLE messages (
    id bigint PRIMARY KEY,
    room_id bigint NOT NULL REFERENCES rooms (id) ON DELETE RESTRICT,
    room_seq bigint NOT NULL,
    sender_id bigint NOT NULL,
    client_msg_id text NOT NULL,
    request_hash bytea NOT NULL,
    content_type text NOT NULL,
    content text NOT NULL,
    version integer NOT NULL DEFAULT 1,
    recalled_at timestamptz,
    recalled_by bigint,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT messages_room_seq_positive CHECK (room_seq > 0),
    CONSTRAINT messages_room_seq_unique UNIQUE (room_id, room_seq),
    CONSTRAINT messages_sender_client_unique UNIQUE (room_id, sender_id, client_msg_id),
    CONSTRAINT messages_client_msg_id_shape CHECK (
        client_msg_id ~ '^[A-Za-z0-9_.:-]{1,64}$'
    ),
    CONSTRAINT messages_request_hash_len CHECK (octet_length(request_hash) = 32),
    CONSTRAINT messages_content_type_len CHECK (
        char_length(content_type) BETWEEN 1 AND 64
    ),
    CONSTRAINT messages_content_size CHECK (octet_length(content) <= 8192),
    CONSTRAINT messages_version_positive CHECK (version > 0),
    CONSTRAINT messages_recall_actor CHECK (
        recalled_at IS NULL OR recalled_by IS NOT NULL
    )
);

CREATE TABLE room_events (
    room_id bigint NOT NULL REFERENCES rooms (id) ON DELETE RESTRICT,
    change_seq bigint NOT NULL,
    event_type text NOT NULL,
    message_id bigint NOT NULL REFERENCES messages (id) ON DELETE RESTRICT,
    message_version integer NOT NULL,
    occurred_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (room_id, change_seq),
    CONSTRAINT room_events_change_seq_positive CHECK (change_seq > 0),
    CONSTRAINT room_events_event_type_len CHECK (
        char_length(event_type) BETWEEN 1 AND 64
    ),
    CONSTRAINT room_events_message_version_positive CHECK (message_version > 0)
);

CREATE INDEX room_events_message_idx
    ON room_events (room_id, message_id, change_seq DESC);

CREATE TABLE user_control_events (
    user_id bigint NOT NULL,
    control_seq bigint NOT NULL,
    room_id bigint NOT NULL REFERENCES rooms (id) ON DELETE RESTRICT,
    event_type text NOT NULL,
    membership_epoch bigint NOT NULL,
    acl_version bigint NOT NULL,
    occurred_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, control_seq),
    CONSTRAINT user_control_events_control_seq_positive CHECK (control_seq > 0),
    CONSTRAINT user_control_events_type CHECK (
        event_type IN ('room.added', 'room.removed')
    ),
    CONSTRAINT user_control_events_epoch_positive CHECK (membership_epoch > 0),
    CONSTRAINT user_control_events_acl_positive CHECK (acl_version >= 1)
);

CREATE INDEX user_control_events_room_idx ON user_control_events (room_id);

CREATE TABLE user_sync_counters (
    user_id bigint PRIMARY KEY,
    last_control_seq bigint NOT NULL DEFAULT 0,
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT user_sync_counters_nonnegative CHECK (last_control_seq >= 0)
);

CREATE TABLE outbox_events (
    id bigint PRIMARY KEY,
    event_type text NOT NULL,
    schema_version integer NOT NULL DEFAULT 2,
    aggregate_type text NOT NULL,
    aggregate_id bigint NOT NULL,
    aggregate_version bigint NOT NULL,
    trace_id text NOT NULL,
    payload jsonb NOT NULL,
    status text NOT NULL DEFAULT 'pending',
    attempts integer NOT NULL DEFAULT 0,
    available_at timestamptz NOT NULL DEFAULT now(),
    claimed_by text,
    claim_generation bigint NOT NULL DEFAULT 0,
    claim_expires_at timestamptz,
    last_error text,
    published_at timestamptz,
    failed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT outbox_event_type_len CHECK (char_length(event_type) BETWEEN 1 AND 64),
    CONSTRAINT outbox_schema_version_positive CHECK (schema_version > 0),
    CONSTRAINT outbox_aggregate_type CHECK (aggregate_type IN ('room', 'message')),
    CONSTRAINT outbox_aggregate_version_positive CHECK (aggregate_version > 0),
    CONSTRAINT outbox_trace_id_len CHECK (char_length(trace_id) BETWEEN 1 AND 64),
    CONSTRAINT outbox_status CHECK (status IN ('pending', 'published', 'failed')),
    CONSTRAINT outbox_attempts_nonnegative CHECK (attempts >= 0),
    CONSTRAINT outbox_claim_generation_nonnegative CHECK (claim_generation >= 0),
    CONSTRAINT outbox_published_at_required CHECK (
        status <> 'published' OR published_at IS NOT NULL
    ),
    CONSTRAINT outbox_failed_at_required CHECK (
        status <> 'failed' OR failed_at IS NOT NULL
    )
);

CREATE INDEX outbox_pending_idx
    ON outbox_events (available_at, id) WHERE status = 'pending';
CREATE INDEX outbox_aggregate_idx ON outbox_events (aggregate_id, event_type);

GRANT SELECT, INSERT, UPDATE, DELETE
    ON rooms, room_pairs, room_members, messages, room_events,
       user_control_events, user_sync_counters, outbox_events
    TO syncwave_collaboration_runtime;
