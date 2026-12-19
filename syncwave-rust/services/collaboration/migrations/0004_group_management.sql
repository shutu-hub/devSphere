-- G2 group management: rooms profile/status fields, admin role and single active owner.
-- Forward-only; no new tables, no foreign keys.

-- Preflight: every active group must have exactly one active owner; direct rooms must have none.
-- Any violation aborts the migration and rolls back every statement in this file.
DO $$
DECLARE
    invalid_rooms bigint;
BEGIN
    SELECT count(*) INTO invalid_rooms
    FROM (
        SELECT r.id,
               r.type,
               count(*) FILTER (WHERE m.role = 'owner') AS active_owners
        FROM rooms r
        LEFT JOIN room_members m ON m.room_id = r.id AND m.left_at IS NULL
        GROUP BY r.id, r.type
    ) rooms_with_owners
    WHERE (type = 'group' AND active_owners <> 1)
       OR (type = 'direct' AND active_owners <> 0);

    IF invalid_rooms > 0 THEN
        RAISE EXCEPTION 'group_management_preflight_failed: % room(s) violate the active owner invariant', invalid_rooms;
    END IF;
END
$$;

ALTER TABLE rooms
    ADD COLUMN status text NOT NULL DEFAULT 'active',
    ADD COLUMN announcement text NOT NULL DEFAULT '',
    ADD COLUMN profile_version bigint NOT NULL DEFAULT 1,
    ADD COLUMN mute_all boolean NOT NULL DEFAULT false;

ALTER TABLE rooms
    ADD CONSTRAINT rooms_status CHECK (status IN ('active', 'disbanded')),
    ADD CONSTRAINT rooms_announcement_len CHECK (char_length(announcement) <= 500),
    ADD CONSTRAINT rooms_profile_version_positive CHECK (profile_version >= 1),
    ADD CONSTRAINT rooms_direct_group_fields CHECK (
        type = 'group'
        OR (status = 'active' AND announcement = '' AND profile_version = 1 AND mute_all = false)
    );

ALTER TABLE room_members DROP CONSTRAINT room_members_role;
ALTER TABLE room_members
    ADD CONSTRAINT room_members_role CHECK (role IN ('owner', 'admin', 'member'));

-- At most one active owner per room; "at least one" is enforced by the service transactions.
CREATE UNIQUE INDEX room_members_active_owner
    ON room_members (room_id) WHERE role = 'owner' AND left_at IS NULL;
