-- Calls and the persisted seat bindings used by the media lease authority.
-- Cross-table invariants are verified by Collaboration within its own database.

CREATE TABLE rtc_calls (
    id bigint PRIMARY KEY CHECK (id > 0),
    room_id bigint NOT NULL CHECK (room_id > 0),
    initiator_user_id bigint NOT NULL CHECK (initiator_user_id > 0),
    media_kind text NOT NULL CHECK (media_kind IN ('audio', 'video')),
    state text NOT NULL CHECK (state IN ('ringing', 'joining', 'active', 'ended')),
    version bigint NOT NULL DEFAULT 1 CHECK (version > 0),
    media_node_id text CHECK (media_node_id ~ '^[A-Za-z0-9_-]{1,64}$'),
    room_generation bigint NOT NULL DEFAULT 0 CHECK (room_generation >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    ring_deadline timestamptz,
    connected_at timestamptz,
    ended_at timestamptz,
    end_reason text CHECK (char_length(end_reason) BETWEEN 1 AND 48),
    CHECK ((media_node_id IS NULL) = (room_generation = 0)),
    CHECK (state <> 'active' OR (connected_at IS NOT NULL AND media_node_id IS NOT NULL)),
    CHECK ((state = 'ended') = (ended_at IS NOT NULL)),
    CHECK ((ended_at IS NULL) = (end_reason IS NULL))
);

CREATE UNIQUE INDEX rtc_calls_one_active_room ON rtc_calls (room_id) WHERE state <> 'ended';

CREATE TABLE rtc_call_members (
    call_id bigint NOT NULL CHECK (call_id > 0),
    user_id bigint NOT NULL CHECK (user_id > 0),
    membership_epoch bigint NOT NULL CHECK (membership_epoch > 0),
    state text NOT NULL
        CHECK (state IN ('invited', 'joining', 'joined', 'left', 'declined', 'missed', 'revoked')),
    participant_id bigint UNIQUE CHECK (participant_id > 0),
    seat_generation bigint NOT NULL DEFAULT 0 CHECK (seat_generation >= 0),
    session_id bigint CHECK (session_id > 0),
    device_id bigint CHECK (device_id > 0),
    platform text CHECK (char_length(platform) BETWEEN 1 AND 32 AND octet_length(platform) <= 128),
    media_deadline timestamptz,
    PRIMARY KEY (call_id, user_id),
    CHECK (
        (participant_id IS NULL AND seat_generation = 0 AND session_id IS NULL AND device_id IS NULL AND platform IS NULL)
        OR
        (participant_id IS NOT NULL AND seat_generation > 0 AND session_id IS NOT NULL AND device_id IS NOT NULL AND platform IS NOT NULL)
    ),
    CHECK (state NOT IN ('joining', 'joined') OR participant_id IS NOT NULL),
    CHECK (state <> 'joining' OR media_deadline IS NOT NULL)
);

CREATE TABLE rtc_user_slots (
    user_id bigint PRIMARY KEY CHECK (user_id > 0),
    call_id bigint NOT NULL CHECK (call_id > 0)
);

GRANT SELECT, INSERT, UPDATE, DELETE ON rtc_calls, rtc_call_members, rtc_user_slots
    TO syncwave_collaboration_runtime;
