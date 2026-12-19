-- Social Moments baseline. Forward-only; no foreign keys, no UUID, no triggers.
-- Runtime role gets DML only; migrator owns this schema.

CREATE TABLE moments (
    id                bigint PRIMARY KEY,
    author_id         bigint NOT NULL,
    client_moment_id  text NOT NULL,
    request_hash      bytea NOT NULL,
    content           text NOT NULL DEFAULT '',
    visibility        text NOT NULL,
    like_count        bigint NOT NULL DEFAULT 0,
    comment_count     bigint NOT NULL DEFAULT 0,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    deleted_at        timestamptz,
    CONSTRAINT moments_author_positive CHECK (author_id > 0),
    CONSTRAINT moments_client_id_shape CHECK (client_moment_id ~ '^[A-Za-z0-9_.:-]{1,64}$'),
    CONSTRAINT moments_request_hash_len CHECK (octet_length(request_hash) = 32),
    CONSTRAINT moments_content_len CHECK (char_length(content) <= 2000),
    CONSTRAINT moments_visibility_valid CHECK (visibility IN ('friends', 'private', 'selected', 'excluded')),
    CONSTRAINT moments_counts_nonnegative CHECK (like_count >= 0 AND comment_count >= 0),
    CONSTRAINT moments_deleted_after_created CHECK (deleted_at IS NULL OR deleted_at >= created_at),
    CONSTRAINT moments_author_client_unique UNIQUE (author_id, client_moment_id)
);

CREATE INDEX moments_author_timeline_idx
    ON moments (author_id, created_at DESC, id DESC)
    WHERE deleted_at IS NULL;

CREATE TABLE moment_media (
    moment_id  bigint NOT NULL,
    position   smallint NOT NULL,
    file_id    bigint NOT NULL,
    kind       text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (moment_id, position),
    CONSTRAINT moment_media_position_range CHECK (position BETWEEN 0 AND 8),
    CONSTRAINT moment_media_positive CHECK (moment_id > 0 AND file_id > 0),
    CONSTRAINT moment_media_kind_valid CHECK (kind IN ('image', 'video')),
    CONSTRAINT moment_media_file_unique UNIQUE (moment_id, file_id)
);

CREATE TABLE moment_targets (
    moment_id      bigint NOT NULL,
    target_user_id bigint NOT NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (moment_id, target_user_id),
    CONSTRAINT moment_targets_positive CHECK (moment_id > 0 AND target_user_id > 0)
);

CREATE TABLE moment_privacy (
    owner_id           bigint NOT NULL,
    target_id          bigint NOT NULL,
    hide_their_moments boolean NOT NULL DEFAULT false,
    hide_my_moments    boolean NOT NULL DEFAULT false,
    updated_at         timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, target_id),
    CONSTRAINT moment_privacy_positive CHECK (owner_id > 0 AND target_id > 0),
    CONSTRAINT moment_privacy_distinct CHECK (owner_id <> target_id),
    CONSTRAINT moment_privacy_not_all_false CHECK (hide_their_moments OR hide_my_moments)
);

CREATE TABLE moment_likes (
    moment_id  bigint NOT NULL,
    user_id    bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (moment_id, user_id),
    CONSTRAINT moment_likes_positive CHECK (moment_id > 0 AND user_id > 0)
);

CREATE INDEX moment_likes_moment_timeline_idx
    ON moment_likes (moment_id, created_at DESC, user_id DESC);

CREATE TABLE moment_comments (
    id                  bigint PRIMARY KEY,
    moment_id           bigint NOT NULL,
    author_id           bigint NOT NULL,
    root_comment_id     bigint,
    reply_to_comment_id bigint,
    reply_to_user_id    bigint,
    content             text NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    deleted_at          timestamptz,
    CONSTRAINT moment_comments_ids_positive CHECK (
        moment_id > 0 AND author_id > 0
        AND (root_comment_id IS NULL OR root_comment_id > 0)
        AND (reply_to_comment_id IS NULL OR reply_to_comment_id > 0)
        AND (reply_to_user_id IS NULL OR reply_to_user_id > 0)
    ),
    CONSTRAINT moment_comments_content_len CHECK (char_length(content) BETWEEN 1 AND 500),
    CONSTRAINT moment_comments_thread_shape CHECK (
        (root_comment_id IS NULL AND reply_to_comment_id IS NULL AND reply_to_user_id IS NULL)
        OR (
            root_comment_id IS NOT NULL AND reply_to_comment_id IS NOT NULL
            AND reply_to_user_id IS NOT NULL
            AND root_comment_id <> id AND reply_to_comment_id <> id
        )
    ),
    CONSTRAINT moment_comments_deleted_after_created CHECK (deleted_at IS NULL OR deleted_at >= created_at)
);

CREATE INDEX moment_comments_roots_idx
    ON moment_comments (moment_id, created_at ASC, id ASC)
    WHERE root_comment_id IS NULL AND deleted_at IS NULL;
CREATE INDEX moment_comments_replies_idx
    ON moment_comments (root_comment_id, created_at ASC, id ASC)
    WHERE root_comment_id IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX moment_comments_recent_idx
    ON moment_comments (moment_id, created_at DESC, id DESC)
    WHERE deleted_at IS NULL;

CREATE TABLE moment_covers (
    user_id    bigint PRIMARY KEY,
    file_id    bigint,
    revision   bigint NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT moment_covers_user_positive CHECK (user_id > 0),
    CONSTRAINT moment_covers_file_positive CHECK (file_id IS NULL OR file_id > 0),
    CONSTRAINT moment_covers_revision_positive CHECK (revision > 0)
);

CREATE TABLE outbox_events (
    id                bigint PRIMARY KEY,
    event_type        text NOT NULL,
    schema_version    integer NOT NULL DEFAULT 2,
    aggregate_type    text NOT NULL,
    aggregate_id      bigint NOT NULL,
    aggregate_version bigint NOT NULL,
    trace_id          text NOT NULL,
    payload           jsonb NOT NULL,
    status            text NOT NULL DEFAULT 'pending',
    attempts          integer NOT NULL DEFAULT 0,
    available_at      timestamptz NOT NULL DEFAULT now(),
    claimed_by        text,
    claim_generation  bigint NOT NULL DEFAULT 0,
    claim_expires_at  timestamptz,
    last_error        text,
    published_at      timestamptz,
    failed_at         timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT outbox_event_type_len CHECK (char_length(event_type) BETWEEN 1 AND 64),
    CONSTRAINT outbox_schema_version_positive CHECK (schema_version > 0),
    CONSTRAINT outbox_aggregate_type_valid CHECK (aggregate_type IN ('moment', 'user')),
    CONSTRAINT outbox_aggregate_version_positive CHECK (aggregate_version > 0),
    CONSTRAINT outbox_trace_id_len CHECK (char_length(trace_id) BETWEEN 1 AND 64),
    CONSTRAINT outbox_status_valid CHECK (status IN ('pending', 'published', 'failed')),
    CONSTRAINT outbox_attempts_nonnegative CHECK (attempts >= 0),
    CONSTRAINT outbox_claim_generation_nonnegative CHECK (claim_generation >= 0),
    CONSTRAINT outbox_published_at_required CHECK (status <> 'published' OR published_at IS NOT NULL),
    CONSTRAINT outbox_failed_at_required CHECK (status <> 'failed' OR failed_at IS NOT NULL),
    CONSTRAINT outbox_event_type_valid CHECK (event_type IN ('file.reference.confirmed', 'file.reference.released'))
);

CREATE INDEX outbox_social_pending_idx
    ON outbox_events (available_at, id)
    WHERE status = 'pending';
CREATE INDEX outbox_social_aggregate_idx
    ON outbox_events (aggregate_id, event_type);

GRANT SELECT, INSERT, UPDATE, DELETE ON
    moments, moment_media, moment_targets, moment_privacy,
    moment_likes, moment_comments, moment_covers, outbox_events
    TO syncwave_social_runtime;
