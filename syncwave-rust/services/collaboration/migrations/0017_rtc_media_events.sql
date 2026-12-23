ALTER TABLE rtc_call_members
    ADD COLUMN provider_sid text CHECK (provider_sid ~ '^PA_[A-Za-z0-9]{1,61}$'),
    ADD COLUMN provider_joined_at_ms bigint CHECK (provider_joined_at_ms > 0),
    ADD CHECK ((provider_sid IS NULL) = (provider_joined_at_ms IS NULL));

CREATE TABLE rtc_media_event_receipts (
    node_id text NOT NULL CHECK (node_id ~ '^[A-Za-z0-9_-]{1,64}$'),
    event_id text NOT NULL CHECK (event_id ~ '^EV_[A-Za-z0-9]{1,61}$'),
    payload_digest bytea NOT NULL CHECK (octet_length(payload_digest) = 32),
    call_id bigint NOT NULL CHECK (call_id > 0),
    room_generation bigint NOT NULL CHECK (room_generation > 0),
    participant_id bigint NOT NULL CHECK (participant_id > 0),
    seat_generation bigint NOT NULL CHECK (seat_generation > 0),
    provider_sid text NOT NULL CHECK (provider_sid ~ '^PA_[A-Za-z0-9]{1,61}$'),
    joined boolean NOT NULL,
    received_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    PRIMARY KEY (node_id, event_id)
);

CREATE INDEX rtc_media_event_receipts_age ON rtc_media_event_receipts (received_at);
CREATE INDEX rtc_media_event_receipts_closed_sid
    ON rtc_media_event_receipts (call_id, room_generation, participant_id, seat_generation, provider_sid, node_id)
    WHERE NOT joined;

GRANT SELECT, INSERT, DELETE ON rtc_media_event_receipts TO syncwave_collaboration_runtime;
