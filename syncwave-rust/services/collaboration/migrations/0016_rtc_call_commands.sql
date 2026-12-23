-- Successful RTC command receipts and indexes used by call-slot release and timeout scanning.
CREATE TABLE rtc_call_commands (
    user_id bigint NOT NULL CHECK (user_id > 0),
    command_id text NOT NULL CHECK (command_id ~ '^[0-9a-f]{32}$'),
    session_id bigint NOT NULL CHECK (session_id > 0),
    request_fingerprint bytea NOT NULL CHECK (octet_length(request_fingerprint) = 32),
    call_id bigint NOT NULL CHECK (call_id > 0),
    call_version bigint NOT NULL CHECK (call_version > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, command_id)
);

CREATE INDEX rtc_user_slots_by_call ON rtc_user_slots (call_id);
CREATE INDEX rtc_calls_expiring ON rtc_calls (created_at, id)
    WHERE state <> 'ended';

GRANT SELECT, INSERT ON rtc_call_commands TO syncwave_collaboration_runtime;
