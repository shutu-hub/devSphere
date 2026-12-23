CREATE TABLE notification_fanouts (
    message_id bigint PRIMARY KEY CHECK (message_id > 0),
    event_id bigint NOT NULL UNIQUE CHECK (event_id > 0),
    source_fingerprint bytea NOT NULL CHECK (octet_length(source_fingerprint) = 32),
    room_id bigint NOT NULL CHECK (room_id > 0),
    room_seq bigint NOT NULL CHECK (room_seq > 0),
    sender_id bigint NOT NULL CHECK (sender_id > 0),
    room_acl_version bigint NOT NULL CHECK (room_acl_version > 0),
    shard integer NOT NULL CHECK (shard BETWEEN 0 AND 1023),
    created_at timestamptz NOT NULL,
    started_at timestamptz NOT NULL,
    available_at timestamptz NOT NULL DEFAULT now(),
    after_user_id bigint CHECK (after_user_id > 0),
    generation bigint NOT NULL DEFAULT 0 CHECK (generation >= 0),
    failures integer NOT NULL DEFAULT 0 CHECK (failures >= 0),
    targets integer NOT NULL DEFAULT 0 CHECK (targets >= 0),
    state text NOT NULL CHECK (state IN ('pending', 'no_target', 'expanded', 'failed')),
    offline_push jsonb,
    last_error_code text,
    CHECK (
        (state IN ('pending', 'failed') AND jsonb_typeof(offline_push) = 'object' AND offline_push IS NOT NULL)
        OR (state IN ('no_target', 'expanded') AND offline_push IS NULL)
    )
);

CREATE INDEX notification_fanouts_pending_idx
    ON notification_fanouts (shard, available_at, message_id) WHERE state = 'pending';

GRANT SELECT, INSERT, UPDATE ON notification_fanouts TO syncwave_notifications_runtime;

ALTER TABLE notification_dead_letters
    DROP CONSTRAINT notification_dead_letters_source_type_check,
    ADD CONSTRAINT notification_dead_letters_source_type_check
        CHECK (source_type IN ('fanout', 'intent', 'task'));
