-- Files service baseline: file metadata and reference lifecycle protection.
-- Forward-only; no foreign keys, no UUID, no triggers.
-- runtime role receives DML on both tables only; migrator owns this schema.

CREATE TABLE files (
    id            bigint PRIMARY KEY,
    owner_id      bigint NOT NULL,
    purpose       text NOT NULL,
    state         text NOT NULL,
    name          text NOT NULL,
    content_type  text,
    size          bigint NOT NULL DEFAULT 0,
    width         integer,
    height        integer,
    has_thumbnail boolean NOT NULL DEFAULT false,
    bound_at      timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT files_owner_positive CHECK (owner_id > 0),
    CONSTRAINT files_purpose_valid CHECK (purpose IN ('message', 'sticker', 'room_avatar')),
    CONSTRAINT files_state_valid CHECK (state IN ('uploading', 'ready', 'deleting')),
    CONSTRAINT files_size_nonnegative CHECK (size >= 0),
    CONSTRAINT files_ready_positive_size CHECK (state <> 'ready' OR size > 0),
    CONSTRAINT files_ready_has_type CHECK (state <> 'ready' OR content_type IS NOT NULL),
    CONSTRAINT files_dimensions_pair CHECK ((width IS NULL) = (height IS NULL)),
    CONSTRAINT files_dimensions_positive CHECK (width IS NULL OR (width > 0 AND height > 0)),
    CONSTRAINT files_ready_image_dims CHECK (
        state <> 'ready'
        OR content_type NOT IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')
        OR (width IS NOT NULL AND height IS NOT NULL)
    ),
    CONSTRAINT files_name_len CHECK (char_length(name) BETWEEN 1 AND 200)
);

CREATE INDEX files_gc_idx ON files (state, updated_at, id);

CREATE TABLE file_references (
    file_id       bigint NOT NULL,
    ref_type      text NOT NULL,
    ref_id        bigint NOT NULL,
    scope_id      bigint,
    ref_version   bigint NOT NULL,
    confirmed_at  timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (file_id, ref_type, ref_id),
    CONSTRAINT file_references_type_valid CHECK (ref_type IN ('message', 'room_avatar', 'sticker_favorite')),
    CONSTRAINT file_references_ids_positive CHECK (file_id > 0 AND ref_id > 0),
    CONSTRAINT file_references_version_positive CHECK (ref_version > 0),
    CONSTRAINT file_references_scope_rule CHECK (
        (ref_type IN ('message', 'room_avatar') AND scope_id IS NOT NULL AND scope_id > 0)
        OR (ref_type = 'sticker_favorite' AND scope_id IS NULL)
    )
);

-- Lifecycle locator indexes only; neither index grants read authorization.
CREATE INDEX file_references_scope_idx ON file_references (scope_id, file_id)
    WHERE scope_id IS NOT NULL;
CREATE INDEX file_references_reserved_idx ON file_references (created_at, file_id)
    WHERE confirmed_at IS NULL;

GRANT SELECT, INSERT, UPDATE, DELETE ON files, file_references TO syncwave_files_runtime;
