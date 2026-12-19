-- openim-im-parity: forward migration for v5 message metadata/options,
-- request fingerprint version, the 64 KiB content bound, search projection /
-- task queue and stream terminal tasks. Forward-only; no foreign keys, UUIDs
-- or triggers. Does not modify 0001-0007.

ALTER TABLE messages DROP CONSTRAINT messages_content_size;
ALTER TABLE messages
    ADD CONSTRAINT messages_content_size CHECK (octet_length(content) <= 65536);

ALTER TABLE messages
    ADD COLUMN sender_platform text NOT NULL DEFAULT 'unknown',
    ADD COLUMN options jsonb NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN at_user_id_list bigint[] NOT NULL DEFAULT '{}'::bigint[],
    ADD COLUMN at_all boolean NOT NULL DEFAULT false,
    ADD COLUMN attached_info text NOT NULL DEFAULT '',
    ADD COLUMN ex text NOT NULL DEFAULT '',
    ADD COLUMN offline_push_info jsonb,
    ADD COLUMN client_format_version integer NOT NULL DEFAULT 1,
    ADD COLUMN request_fingerprint_version integer NOT NULL DEFAULT 1;

ALTER TABLE messages
    ADD CONSTRAINT messages_sender_platform_shape CHECK (
        char_length(sender_platform) BETWEEN 1 AND 32
        AND octet_length(sender_platform) <= 128
    ),
    ADD CONSTRAINT messages_options_object CHECK (jsonb_typeof(options) = 'object'),
    ADD CONSTRAINT messages_at_user_id_list_limit CHECK (cardinality(at_user_id_list) <= 1000),
    ADD CONSTRAINT messages_attached_info_size CHECK (octet_length(attached_info) <= 4096),
    ADD CONSTRAINT messages_ex_size CHECK (octet_length(ex) <= 4096),
    ADD CONSTRAINT messages_offline_push_info_object CHECK (
        offline_push_info IS NULL OR jsonb_typeof(offline_push_info) = 'object'
    ),
    ADD CONSTRAINT messages_client_format_version_range CHECK (
        client_format_version BETWEEN 1 AND 2147483647
    ),
    ADD CONSTRAINT messages_request_fingerprint_version_positive CHECK (
        request_fingerprint_version > 0
    );

CREATE TABLE message_search_documents (
    message_id bigint PRIMARY KEY,
    room_id bigint NOT NULL,
    sender_id bigint NOT NULL,
    message_version integer NOT NULL,
    content_type text NOT NULL,
    content text NOT NULL,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT message_search_documents_version_positive CHECK (message_version > 0),
    CONSTRAINT message_search_documents_content_type_len CHECK (
        char_length(content_type) BETWEEN 1 AND 64
    ),
    CONSTRAINT message_search_documents_content_size CHECK (octet_length(content) <= 65536)
);
CREATE INDEX message_search_documents_room_created_idx
    ON message_search_documents (room_id, created_at DESC);
CREATE INDEX message_search_documents_sender_created_idx
    ON message_search_documents (sender_id, created_at DESC);

CREATE TABLE message_search_tasks (
    message_id bigint NOT NULL,
    message_version integer NOT NULL,
    operation text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (message_id, message_version, operation),
    CONSTRAINT message_search_tasks_version_positive CHECK (message_version > 0),
    CONSTRAINT message_search_tasks_operation CHECK (operation IN ('upsert', 'delete'))
);
CREATE INDEX message_search_tasks_created_idx
    ON message_search_tasks (created_at, message_id);

CREATE TABLE message_stream_terminal_tasks (
    message_id bigint PRIMARY KEY,
    room_id bigint NOT NULL,
    sender_id bigint NOT NULL,
    client_msg_id text NOT NULL,
    final_content text NOT NULL,
    base_message_version integer NOT NULL,
    stream_completed_at timestamptz NOT NULL,
    attempts integer NOT NULL DEFAULT 0,
    available_at timestamptz NOT NULL DEFAULT now(),
    last_error_code text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT message_stream_terminal_tasks_client_msg_id_shape CHECK (
        client_msg_id ~ '^[A-Za-z0-9_.:-]{1,64}$'
    ),
    CONSTRAINT message_stream_terminal_tasks_final_content_size CHECK (
        octet_length(final_content) <= 65536
    ),
    CONSTRAINT message_stream_terminal_tasks_base_version_positive CHECK (
        base_message_version > 0
    ),
    CONSTRAINT message_stream_terminal_tasks_attempts_nonnegative CHECK (attempts >= 0),
    CONSTRAINT message_stream_terminal_tasks_error_code_len CHECK (
        last_error_code IS NULL OR char_length(last_error_code) BETWEEN 1 AND 64
    )
);
CREATE INDEX message_stream_terminal_tasks_available_idx
    ON message_stream_terminal_tasks (available_at, created_at);

GRANT SELECT, INSERT, UPDATE, DELETE
    ON message_search_documents, message_search_tasks, message_stream_terminal_tasks
    TO syncwave_collaboration_runtime;
