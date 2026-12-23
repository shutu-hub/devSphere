-- File-owned audio/video duration metadata. Existing rows keep NULL; no
-- backfill or object rewrite is performed. The duration is derived by the
-- Files upload probe and is exposed through the same FileView/API as size.

ALTER TABLE files ADD COLUMN duration_ms bigint;
ALTER TABLE files ADD CONSTRAINT files_duration_positive
    CHECK (duration_ms IS NULL OR duration_ms > 0);
