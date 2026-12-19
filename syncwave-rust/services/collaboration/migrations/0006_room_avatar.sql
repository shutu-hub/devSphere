-- im-files room avatar: a single nullable Files BIGINT id on rooms.
-- Forward-only; no new table, no foreign key, no index, no UUID, no trigger,
-- no default and no file metadata/URL columns. Existing rows stay NULL and
-- direct rooms can never hold an avatar. Runtime table DML grants already
-- cover the new column; migrator alone runs this explicit migration.

ALTER TABLE rooms
    ADD COLUMN avatar_file_id bigint;

ALTER TABLE rooms
    ADD CONSTRAINT rooms_avatar_positive
        CHECK (avatar_file_id IS NULL OR avatar_file_id > 0),
    ADD CONSTRAINT rooms_direct_no_avatar
        CHECK (type <> 'direct' OR avatar_file_id IS NULL);
