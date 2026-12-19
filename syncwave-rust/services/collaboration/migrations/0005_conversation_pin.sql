-- im-conversation-pin: per-active-membership conversation pin target and version.
-- Forward-only; no new table, no foreign key, no UUID, no new index.
-- Rows of closed memberships keep the defaults but are never read by active queries.

ALTER TABLE room_members
    ADD COLUMN pinned boolean NOT NULL DEFAULT false,
    ADD COLUMN preferences_version bigint NOT NULL DEFAULT 1;

ALTER TABLE room_members
    ADD CONSTRAINT room_members_preferences_version_positive
    CHECK (preferences_version >= 1);
