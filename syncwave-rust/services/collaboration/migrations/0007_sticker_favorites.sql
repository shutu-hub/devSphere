-- im-stickers: personal sticker favorites, version sequence, tombstones and
-- user-aggregate file reference events. Forward-only; no foreign keys, no
-- UUIDs, no triggers, no file metadata columns. Does not modify 0001-0006.

CREATE SEQUENCE user_sticker_favorite_version_seq AS bigint;

CREATE TABLE user_sticker_favorites (
    user_id bigint NOT NULL,
    file_id bigint NOT NULL,
    favorite_version bigint NOT NULL,
    saved_at timestamptz NOT NULL DEFAULT now(),
    removed_at timestamptz,
    PRIMARY KEY (user_id, file_id),
    CONSTRAINT user_sticker_favorites_version_positive CHECK (favorite_version > 0),
    CONSTRAINT user_sticker_favorites_removed_shape
        CHECK (removed_at IS NULL OR removed_at >= saved_at)
);

ALTER TABLE outbox_events DROP CONSTRAINT outbox_aggregate_type;
ALTER TABLE outbox_events
    ADD CONSTRAINT outbox_aggregate_type
        CHECK (aggregate_type IN ('room', 'message', 'user')),
    ADD CONSTRAINT outbox_user_aggregate_file_events
        CHECK (
            aggregate_type <> 'user'
            OR event_type IN ('file.reference.confirmed', 'file.reference.released')
        );

GRANT SELECT, INSERT, UPDATE, DELETE
    ON user_sticker_favorites
    TO syncwave_collaboration_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_sticker_favorite_version_seq
    TO syncwave_collaboration_runtime;
