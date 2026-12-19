-- Forward-only Social Moments purposes. Existing rows keep their constraints;
-- the new reference types never carry a scope id.

ALTER TABLE files DROP CONSTRAINT files_purpose_valid;
ALTER TABLE files ADD CONSTRAINT files_purpose_valid
    CHECK (purpose IN ('message', 'sticker', 'room_avatar', 'moment'));

ALTER TABLE file_references DROP CONSTRAINT file_references_type_valid;
ALTER TABLE file_references ADD CONSTRAINT file_references_type_valid
    CHECK (ref_type IN ('message', 'room_avatar', 'sticker_favorite', 'moment', 'moment_cover'));

ALTER TABLE file_references DROP CONSTRAINT file_references_scope_rule;
ALTER TABLE file_references ADD CONSTRAINT file_references_scope_rule CHECK (
    (ref_type IN ('message', 'room_avatar') AND scope_id IS NOT NULL AND scope_id > 0)
    OR (ref_type IN ('sticker_favorite', 'moment', 'moment_cover') AND scope_id IS NULL)
);
