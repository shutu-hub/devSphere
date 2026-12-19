-- openim-im-parity conversations: per-active-membership conversation settings,
-- visibility bounds and the user change-log event type. Forward-only; no new
-- table, no foreign key, no UUID and no trigger. Existing members receive the
-- declared defaults; existing room/message/relation data is not rewritten.

ALTER TABLE room_members
    ADD COLUMN recv_msg_opt smallint NOT NULL DEFAULT 0,
    ADD COLUMN attached_info text NOT NULL DEFAULT '',
    ADD COLUMN is_private_chat boolean NOT NULL DEFAULT false,
    ADD COLUMN ex text NOT NULL DEFAULT '',
    ADD COLUMN is_msg_destruct boolean NOT NULL DEFAULT false,
    ADD COLUMN msg_destruct_time integer NOT NULL DEFAULT 0,
    ADD COLUMN latest_msg_destruct_time timestamptz,
    ADD COLUMN min_seq bigint NOT NULL DEFAULT 0,
    ADD COLUMN hidden boolean NOT NULL DEFAULT false,
    ADD COLUMN hidden_through_seq bigint NOT NULL DEFAULT 0;

ALTER TABLE room_members
    ADD CONSTRAINT room_members_recv_msg_opt_range
        CHECK (recv_msg_opt BETWEEN 0 AND 2),
    ADD CONSTRAINT room_members_attached_info_size
        CHECK (octet_length(attached_info) <= 4096),
    ADD CONSTRAINT room_members_ex_size
        CHECK (octet_length(ex) <= 4096),
    ADD CONSTRAINT room_members_msg_destruct_time_range
        CHECK (msg_destruct_time BETWEEN 0 AND 2592000),
    ADD CONSTRAINT room_members_msg_destruct_enabled_window
        CHECK (NOT is_msg_destruct OR msg_destruct_time BETWEEN 1 AND 2592000),
    ADD CONSTRAINT room_members_min_seq_nonnegative
        CHECK (min_seq >= 0),
    ADD CONSTRAINT room_members_hidden_through_seq_nonnegative
        CHECK (hidden_through_seq >= 0),
    ADD CONSTRAINT room_members_last_read_seq_at_least_min_seq
        CHECK (last_read_seq >= min_seq);

ALTER TABLE user_control_events
    DROP CONSTRAINT user_control_events_type;

ALTER TABLE user_control_events
    ADD CONSTRAINT user_control_events_type
    CHECK (event_type IN ('room.added', 'room.removed', 'conversation.changed'));
