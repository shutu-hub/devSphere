-- P1 Identity core schema with BIGINT Snowflake IDs. Forward-only; do not edit after release.

CREATE TABLE users (
    id bigint PRIMARY KEY,
    username text NOT NULL,
    display_name text NOT NULL,
    bio text NOT NULL DEFAULT '',
    avatar_url text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT users_username_format CHECK (
        username = lower(username) AND username ~ '^[a-z0-9_]{3,32}$'
    ),
    CONSTRAINT users_display_name_len CHECK (
        char_length(display_name) BETWEEN 1 AND 60
    ),
    CONSTRAINT users_bio_len CHECK (char_length(bio) <= 280),
    CONSTRAINT users_avatar_url_len CHECK (
        avatar_url IS NULL OR char_length(avatar_url) <= 512
    )
);

CREATE UNIQUE INDEX users_username_key ON users (username);

CREATE TABLE user_credentials (
    user_id bigint PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    password_hash text NOT NULL,
    password_algorithm text NOT NULL DEFAULT 'argon2id',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT user_credentials_hash_len CHECK (
        char_length(password_hash) BETWEEN 20 AND 1024
    ),
    CONSTRAINT user_credentials_algorithm CHECK (
        password_algorithm IN ('argon2id')
    )
);

CREATE TABLE devices (
    id bigint PRIMARY KEY,
    user_id bigint NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name text NOT NULL DEFAULT '',
    platform text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT devices_name_len CHECK (char_length(name) <= 80),
    CONSTRAINT devices_platform_len CHECK (char_length(platform) <= 32)
);

CREATE INDEX devices_user_id_idx ON devices (user_id);

CREATE TABLE sessions (
    id bigint PRIMARY KEY,
    user_id bigint NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    device_id bigint NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    access_token_hash bytea NOT NULL,
    refresh_token_hash bytea NOT NULL,
    previous_refresh_token_hash bytea,
    refresh_generation bigint NOT NULL DEFAULT 0,
    access_expires_at timestamptz NOT NULL,
    refresh_expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    revoked_at timestamptz,
    revoked_reason text,
    CONSTRAINT sessions_access_hash_len CHECK (octet_length(access_token_hash) = 32),
    CONSTRAINT sessions_refresh_hash_len CHECK (octet_length(refresh_token_hash) = 32),
    CONSTRAINT sessions_previous_refresh_hash_len CHECK (
        previous_refresh_token_hash IS NULL
        OR octet_length(previous_refresh_token_hash) = 32
    ),
    CONSTRAINT sessions_generation_nonnegative CHECK (refresh_generation >= 0),
    CONSTRAINT sessions_access_after_create CHECK (access_expires_at > created_at),
    CONSTRAINT sessions_refresh_after_create CHECK (refresh_expires_at > created_at),
    CONSTRAINT sessions_access_not_after_refresh CHECK (
        access_expires_at <= refresh_expires_at
    ),
    CONSTRAINT sessions_revoked_reason_len CHECK (
        revoked_reason IS NULL OR char_length(revoked_reason) BETWEEN 1 AND 64
    )
);

CREATE INDEX sessions_active_user_idx ON sessions (user_id) WHERE revoked_at IS NULL;
CREATE INDEX sessions_device_id_idx ON sessions (device_id);

GRANT SELECT, INSERT, UPDATE, DELETE
    ON users, user_credentials, devices, sessions
    TO syncwave_identity_runtime;
