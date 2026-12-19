-- Phase 4 Identity settings/profile schema for openim-im-parity task 4.2.
-- Forward-only; no foreign keys. Existing users keep their identity rows and
-- receive safe defaults for the new profile/settings fields.

ALTER TABLE users
    ADD COLUMN ex text NOT NULL DEFAULT '',
    ADD COLUMN global_recv_msg_opt smallint NOT NULL DEFAULT 0,
    ADD COLUMN app_manager_level smallint NOT NULL DEFAULT 0;

ALTER TABLE users
    ADD CONSTRAINT users_ex_len CHECK (octet_length(ex) <= 4096),
    ADD CONSTRAINT users_global_recv_msg_opt_check
        CHECK (global_recv_msg_opt BETWEEN 0 AND 2),
    ADD CONSTRAINT users_app_manager_level_check
        CHECK (app_manager_level BETWEEN 0 AND 4);

CREATE INDEX users_display_name_prefix_idx
    ON users (lower(display_name) text_pattern_ops);
CREATE INDEX users_app_manager_level_idx
    ON users (app_manager_level, id);

CREATE TABLE user_commands (
    user_id bigint NOT NULL,
    command_type integer NOT NULL,
    command_uuid text NOT NULL,
    value text NOT NULL DEFAULT '',
    ex text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, command_type, command_uuid),
    CONSTRAINT user_commands_type_nonnegative CHECK (command_type >= 0),
    CONSTRAINT user_commands_uuid_format
        CHECK (command_uuid ~ '^[A-Za-z0-9_.:-]{1,64}$'),
    CONSTRAINT user_commands_value_len CHECK (octet_length(value) <= 4096),
    CONSTRAINT user_commands_ex_len CHECK (octet_length(ex) <= 4096)
);

CREATE TABLE user_client_configs (
    user_id bigint NOT NULL,
    config_key text NOT NULL,
    config_value text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, config_key),
    CONSTRAINT user_client_configs_key_format
        CHECK (config_key ~ '^[A-Za-z0-9_.:-]{1,128}$'),
    CONSTRAINT user_client_configs_value_len
        CHECK (octet_length(config_value) <= 4096)
);

GRANT SELECT, INSERT, UPDATE, DELETE
    ON user_commands, user_client_configs
    TO syncwave_identity_runtime;
