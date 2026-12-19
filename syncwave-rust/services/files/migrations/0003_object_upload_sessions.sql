-- Forward-only OpenIM-compatible object upload sessions.
-- Files owns upload identity, state and authorization; MinIO owns the multipart
-- upload handle, parts, ETags and object bytes. No foreign keys, UUIDs, client
-- URLs, object keys or triggers are stored here.

CREATE TABLE file_upload_sessions (
    upload_id            bigint PRIMARY KEY,
    file_id              bigint NOT NULL,
    owner_id             bigint NOT NULL,
    purpose              text NOT NULL,
    mode                 text NOT NULL,
    idempotency_key      text NOT NULL,
    request_fingerprint  text NOT NULL,
    storage_upload_id    text,
    declared_size        bigint NOT NULL,
    part_size            bigint,
    part_count           integer,
    state                text NOT NULL,
    expires_at           timestamptz NOT NULL,
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT file_upload_sessions_ids_positive CHECK (
        upload_id > 0 AND file_id > 0 AND owner_id > 0
    ),
    CONSTRAINT file_upload_sessions_purpose_valid CHECK (
        purpose IN ('message', 'moment', 'sticker', 'room_avatar')
    ),
    CONSTRAINT file_upload_sessions_mode_valid CHECK (
        mode IN ('multipart', 'form')
    ),
    CONSTRAINT file_upload_sessions_state_valid CHECK (
        state IN ('open', 'completed', 'aborted', 'expired', 'failed')
    ),
    CONSTRAINT file_upload_sessions_idempotency_len CHECK (
        octet_length(idempotency_key) BETWEEN 1 AND 64
    ),
    CONSTRAINT file_upload_sessions_request_fingerprint_format CHECK (
        request_fingerprint ~ '^[0-9a-f]{64}$'
    ),
    CONSTRAINT file_upload_sessions_size_positive CHECK (declared_size > 0),
    CONSTRAINT file_upload_sessions_storage_mode CHECK (
        (mode = 'multipart' AND storage_upload_id IS NOT NULL
         AND octet_length(storage_upload_id) > 0)
        OR (mode = 'form' AND storage_upload_id IS NULL)
    ),
    CONSTRAINT file_upload_sessions_part_mode CHECK (
        (mode = 'multipart' AND part_size IS NOT NULL AND part_size > 0
         AND part_count IS NOT NULL AND part_count > 0)
        OR (mode = 'form' AND part_size IS NULL AND part_count IS NULL)
    ),
    CONSTRAINT file_upload_sessions_owner_key UNIQUE (owner_id, idempotency_key),
    CONSTRAINT file_upload_sessions_file_unique UNIQUE (file_id)
);

-- Expiry/GC scans only; this index grants no read authorization.
CREATE INDEX file_upload_sessions_gc_idx
    ON file_upload_sessions (state, expires_at, upload_id);

GRANT SELECT, INSERT, UPDATE, DELETE ON file_upload_sessions TO syncwave_files_runtime;
