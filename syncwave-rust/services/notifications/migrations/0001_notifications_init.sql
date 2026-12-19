-- Notifications service initial schema for openim-im-parity task 9.2.
-- Forward-only, no foreign keys, no UUIDs, no triggers. IDs are Snowflake
-- bigints. The service owns token bindings, offline intents, provider tasks,
-- attempts and dead letters; it never copies message bodies or file URLs.

CREATE TABLE push_tokens (
    token_id bigint PRIMARY KEY,
    user_id bigint NOT NULL,
    device_id bigint NOT NULL,
    session_id bigint NOT NULL,
    platform text NOT NULL,
    provider text NOT NULL,
    token text NOT NULL,
    token_hash bytea NOT NULL,
    state text NOT NULL DEFAULT 'active',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT push_tokens_ids_positive
        CHECK (token_id > 0 AND user_id > 0 AND device_id > 0 AND session_id > 0),
    CONSTRAINT push_tokens_platform_len
        CHECK (char_length(platform) BETWEEN 1 AND 32 AND octet_length(platform) <= 128),
    CONSTRAINT push_tokens_provider_check
        CHECK (provider IN ('fcm', 'getui', 'jpush')),
    CONSTRAINT push_tokens_provider_platform_check
        CHECK (
            (provider = 'fcm' AND platform IN ('ios', 'android', 'web'))
            OR (provider = 'jpush' AND platform IN ('ios', 'android'))
            OR (provider = 'getui' AND platform = 'android')
        ),
    CONSTRAINT push_tokens_token_len
        CHECK (octet_length(token) BETWEEN 1 AND 4096),
    CONSTRAINT push_tokens_token_no_control
        CHECK (token !~ '[[:cntrl:]]'),
    CONSTRAINT push_tokens_token_hash_len
        CHECK (octet_length(token_hash) = 32),
    CONSTRAINT push_tokens_state_check
        CHECK (state IN ('active', 'invalid', 'revoked'))
);

CREATE UNIQUE INDEX push_tokens_active_session_idx
    ON push_tokens (session_id) WHERE state = 'active';
CREATE UNIQUE INDEX push_tokens_active_token_idx
    ON push_tokens (provider, token_hash) WHERE state = 'active';
CREATE INDEX push_tokens_user_state_idx
    ON push_tokens (user_id, state);

CREATE TABLE push_device_states (
    user_id bigint NOT NULL,
    device_id bigint NOT NULL,
    session_id bigint NOT NULL,
    platform text NOT NULL,
    badge_count integer NOT NULL DEFAULT 0,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, device_id, session_id),
    CONSTRAINT push_device_states_ids_positive
        CHECK (user_id > 0 AND device_id > 0 AND session_id > 0),
    CONSTRAINT push_device_states_platform_len
        CHECK (char_length(platform) BETWEEN 1 AND 32 AND octet_length(platform) <= 128),
    CONSTRAINT push_device_states_badge_check
        CHECK (badge_count BETWEEN 0 AND 1000000)
);

CREATE TABLE notification_intents (
    intent_id bigint PRIMARY KEY,
    message_id bigint NOT NULL,
    room_id bigint NOT NULL,
    room_seq bigint NOT NULL,
    sender_id bigint NOT NULL,
    target_user_id bigint NOT NULL,
    target_platforms text[] NOT NULL,
    payload_version integer NOT NULL,
    received_at timestamptz NOT NULL,
    state text NOT NULL DEFAULT 'received',
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT notification_intents_ids_positive
        CHECK (
            intent_id > 0 AND message_id > 0 AND room_id > 0
            AND room_seq > 0 AND sender_id > 0 AND target_user_id > 0
        ),
    CONSTRAINT notification_intents_payload_version_positive
        CHECK (payload_version > 0),
    CONSTRAINT notification_intents_platforms_check
        CHECK (
            cardinality(target_platforms) BETWEEN 1 AND 64
            AND array_position(target_platforms, NULL) IS NULL
        ),
    CONSTRAINT notification_intents_state_check
        CHECK (state IN ('received', 'processed', 'no_target', 'failed')),
    CONSTRAINT notification_intents_message_target_key
        UNIQUE (message_id, target_user_id)
);

CREATE INDEX notification_intents_state_idx
    ON notification_intents (state, received_at, intent_id);

CREATE TABLE notification_tasks (
    task_id bigint PRIMARY KEY,
    intent_id bigint NOT NULL,
    token_id bigint NOT NULL,
    provider text NOT NULL,
    target_user_id bigint NOT NULL,
    session_id bigint NOT NULL,
    platform text NOT NULL,
    message_id bigint NOT NULL,
    room_id bigint NOT NULL,
    room_seq bigint NOT NULL,
    state text NOT NULL DEFAULT 'pending',
    attempts integer NOT NULL DEFAULT 0,
    available_at timestamptz NOT NULL DEFAULT now(),
    lease_until timestamptz,
    lease_owner text,
    last_error_code text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    CONSTRAINT notification_tasks_ids_positive
        CHECK (
            task_id > 0 AND intent_id > 0 AND token_id > 0
            AND target_user_id > 0 AND session_id > 0
            AND message_id > 0 AND room_id > 0 AND room_seq > 0
        ),
    CONSTRAINT notification_tasks_provider_check
        CHECK (provider IN ('fcm', 'getui', 'jpush')),
    CONSTRAINT notification_tasks_provider_platform_check
        CHECK (
            (provider = 'fcm' AND platform IN ('ios', 'android', 'web'))
            OR (provider = 'jpush' AND platform IN ('ios', 'android'))
            OR (provider = 'getui' AND platform = 'android')
        ),
    CONSTRAINT notification_tasks_state_check
        CHECK (
            state IN (
                'pending', 'leased', 'retry_wait', 'succeeded',
                'failed_terminal', 'skipped'
            )
        ),
    CONSTRAINT notification_tasks_attempts_nonnegative
        CHECK (attempts >= 0),
    CONSTRAINT notification_tasks_lease_owner_len
        CHECK (lease_owner IS NULL OR char_length(lease_owner) BETWEEN 1 AND 128),
    CONSTRAINT notification_tasks_last_error_code_len
        CHECK (last_error_code IS NULL OR char_length(last_error_code) BETWEEN 1 AND 64),
    CONSTRAINT notification_tasks_intent_token_key
        UNIQUE (intent_id, token_id)
);

CREATE INDEX notification_tasks_claim_idx
    ON notification_tasks (state, available_at, task_id);
CREATE INDEX notification_tasks_cleanup_idx
    ON notification_tasks (state, updated_at);
CREATE INDEX notification_tasks_lease_idx
    ON notification_tasks (lease_until) WHERE state = 'leased';

CREATE TABLE notification_attempts (
    attempt_id bigint PRIMARY KEY,
    task_id bigint NOT NULL,
    attempt_number integer NOT NULL,
    provider text NOT NULL,
    started_at timestamptz NOT NULL,
    finished_at timestamptz,
    result_class text,
    provider_code text,
    error_code text,
    provider_message_id text,
    CONSTRAINT notification_attempts_ids_positive
        CHECK (attempt_id > 0 AND task_id > 0),
    CONSTRAINT notification_attempts_number_positive
        CHECK (attempt_number > 0),
    CONSTRAINT notification_attempts_provider_check
        CHECK (provider IN ('fcm', 'getui', 'jpush')),
    CONSTRAINT notification_attempts_result_class_check
        CHECK (
            result_class IS NULL
            OR result_class IN ('success', 'retryable', 'permanent', 'invalid_token', 'unknown')
        ),
    CONSTRAINT notification_attempts_provider_code_len
        CHECK (provider_code IS NULL OR char_length(provider_code) BETWEEN 1 AND 128),
    CONSTRAINT notification_attempts_error_code_len
        CHECK (error_code IS NULL OR char_length(error_code) BETWEEN 1 AND 64),
    CONSTRAINT notification_attempts_provider_message_id_len
        CHECK (
            provider_message_id IS NULL
            OR char_length(provider_message_id) BETWEEN 1 AND 256
        ),
    CONSTRAINT notification_attempts_task_number_key
        UNIQUE (task_id, attempt_number)
);

CREATE TABLE notification_dead_letters (
    dlq_id bigint PRIMARY KEY,
    source_type text NOT NULL,
    source_id bigint NOT NULL,
    reason_code text NOT NULL,
    payload_snapshot jsonb NOT NULL,
    state text NOT NULL DEFAULT 'open',
    created_at timestamptz NOT NULL DEFAULT now(),
    replay_count integer NOT NULL DEFAULT 0,
    CONSTRAINT notification_dead_letters_ids_positive
        CHECK (dlq_id > 0 AND source_id > 0),
    CONSTRAINT notification_dead_letters_source_type_check
        CHECK (source_type IN ('intent', 'task')),
    CONSTRAINT notification_dead_letters_reason_code_len
        CHECK (char_length(reason_code) BETWEEN 1 AND 64),
    CONSTRAINT notification_dead_letters_payload_object
        CHECK (jsonb_typeof(payload_snapshot) = 'object'),
    CONSTRAINT notification_dead_letters_state_check
        CHECK (state IN ('open', 'replayed', 'discarded')),
    CONSTRAINT notification_dead_letters_replay_count_nonnegative
        CHECK (replay_count >= 0)
);

CREATE INDEX notification_dead_letters_state_idx
    ON notification_dead_letters (state, created_at, dlq_id);

GRANT SELECT, INSERT, UPDATE, DELETE
    ON push_tokens, push_device_states, notification_intents, notification_tasks,
       notification_attempts, notification_dead_letters
    TO syncwave_notifications_runtime;
