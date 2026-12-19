-- OpenIM group extensions: profile/policy fields, member metadata and join requests.
-- Forward-only; no foreign keys, no UUIDs, BIGINT snowflake identifiers.
-- Existing groups, members, roles, mutes, owner state and history are preserved.

ALTER TABLE rooms
    ADD COLUMN introduction text NOT NULL DEFAULT '',
    ADD COLUMN ex text NOT NULL DEFAULT '',
    ADD COLUMN group_type smallint NOT NULL DEFAULT 2,
    ADD COLUMN need_verification smallint NOT NULL DEFAULT 0,
    ADD COLUMN look_member_info smallint NOT NULL DEFAULT 0,
    ADD COLUMN apply_member_friend smallint NOT NULL DEFAULT 0,
    ADD COLUMN announcement_updated_at timestamptz,
    ADD COLUMN announcement_updated_by bigint;

ALTER TABLE rooms
    ADD CONSTRAINT rooms_introduction_len CHECK (char_length(introduction) <= 500),
    ADD CONSTRAINT rooms_ex_len CHECK (char_length(ex) <= 4096),
    ADD CONSTRAINT rooms_group_type CHECK (group_type = 2),
    ADD CONSTRAINT rooms_need_verification CHECK (need_verification IN (0, 1, 2)),
    ADD CONSTRAINT rooms_look_member_info CHECK (look_member_info IN (0, 1)),
    ADD CONSTRAINT rooms_apply_member_friend CHECK (apply_member_friend IN (0, 1)),
    ADD CONSTRAINT rooms_announcement_metadata_pair CHECK (
        (announcement_updated_at IS NULL) = (announcement_updated_by IS NULL)
    ),
    ADD CONSTRAINT rooms_announcement_updated_by_positive CHECK (
        announcement_updated_by IS NULL OR announcement_updated_by > 0
    ),
    ADD CONSTRAINT rooms_direct_openim_fields CHECK (
        type = 'group'
        OR (
            introduction = ''
            AND ex = ''
            AND group_type = 2
            AND need_verification = 0
            AND look_member_info = 0
            AND apply_member_friend = 0
            AND announcement_updated_at IS NULL
            AND announcement_updated_by IS NULL
        )
    );

ALTER TABLE room_members
    ADD COLUMN join_source text NOT NULL DEFAULT 'legacy',
    ADD COLUMN inviter_user_id bigint,
    ADD COLUMN operator_user_id bigint,
    ADD COLUMN group_nickname text NOT NULL DEFAULT '',
    ADD COLUMN member_ex text NOT NULL DEFAULT '',
    ADD COLUMN member_acl_version bigint NOT NULL DEFAULT 1;

UPDATE room_members AS m
SET member_acl_version = r.acl_version
FROM rooms AS r
WHERE r.id = m.room_id;

ALTER TABLE room_members
    ADD CONSTRAINT room_members_join_source CHECK (
        join_source IN ('legacy', 'create', 'invite', 'request', 'direct')
    ),
    ADD CONSTRAINT room_members_group_nickname_len CHECK (
        char_length(group_nickname) <= 60
    ),
    ADD CONSTRAINT room_members_member_ex_len CHECK (char_length(member_ex) <= 4096),
    ADD CONSTRAINT room_members_member_acl_version_positive CHECK (member_acl_version > 0),
    ADD CONSTRAINT room_members_invite_requires_inviter CHECK (
        join_source <> 'invite' OR inviter_user_id IS NOT NULL
    ),
    ADD CONSTRAINT room_members_inviter_source CHECK (
        inviter_user_id IS NULL OR join_source IN ('create', 'invite')
    ),
    ADD CONSTRAINT room_members_inviter_positive CHECK (
        inviter_user_id IS NULL OR inviter_user_id > 0
    ),
    ADD CONSTRAINT room_members_operator_positive CHECK (
        operator_user_id IS NULL OR operator_user_id > 0
    );

CREATE TABLE group_join_requests (
    id bigint PRIMARY KEY,
    room_id bigint NOT NULL,
    user_id bigint NOT NULL,
    status text NOT NULL DEFAULT 'pending',
    message text NOT NULL DEFAULT '',
    handle_message text NOT NULL DEFAULT '',
    join_source text NOT NULL,
    inviter_user_id bigint,
    handled_by bigint,
    created_at timestamptz NOT NULL DEFAULT now(),
    resolved_at timestamptz,
    ex text NOT NULL DEFAULT '',
    CONSTRAINT group_join_requests_status CHECK (
        status IN ('pending', 'accepted', 'rejected', 'cancelled')
    ),
    CONSTRAINT group_join_requests_source CHECK (
        join_source IN ('request', 'invite')
    ),
    CONSTRAINT group_join_requests_message_len CHECK (char_length(message) <= 200),
    CONSTRAINT group_join_requests_handle_message_len CHECK (
        char_length(handle_message) <= 200
    ),
    CONSTRAINT group_join_requests_ex_len CHECK (char_length(ex) <= 4096),
    CONSTRAINT group_join_requests_inviter_shape CHECK (
        (join_source = 'invite' AND inviter_user_id IS NOT NULL)
        OR (join_source = 'request' AND inviter_user_id IS NULL)
    ),
    CONSTRAINT group_join_requests_inviter_positive CHECK (
        inviter_user_id IS NULL OR inviter_user_id > 0
    ),
    CONSTRAINT group_join_requests_handler_positive CHECK (
        handled_by IS NULL OR handled_by > 0
    ),
    CONSTRAINT group_join_requests_resolved_shape CHECK (
        (status = 'pending') = (resolved_at IS NULL)
    ),
    CONSTRAINT group_join_requests_handled_shape CHECK (
        (status <> 'pending' OR handled_by IS NULL)
        AND (status NOT IN ('accepted', 'rejected') OR handled_by IS NOT NULL)
    )
);

CREATE UNIQUE INDEX group_join_requests_pending_user
    ON group_join_requests (room_id, user_id) WHERE status = 'pending';
CREATE INDEX group_join_requests_room_status_created_idx
    ON group_join_requests (room_id, status, created_at DESC, id DESC);
CREATE INDEX group_join_requests_user_created_idx
    ON group_join_requests (user_id, created_at DESC, id DESC);
CREATE INDEX group_join_requests_room_user_created_idx
    ON group_join_requests (room_id, user_id, created_at DESC, id DESC);
CREATE INDEX group_join_requests_room_pending_idx
    ON group_join_requests (room_id) WHERE status = 'pending';

CREATE INDEX rooms_type_activity_idx
    ON rooms (type, last_activity_at DESC, id DESC);
CREATE INDEX room_members_member_acl_version_idx
    ON room_members (room_id, member_acl_version, user_id, membership_epoch);

GRANT SELECT, INSERT, UPDATE
    ON group_join_requests
    TO syncwave_collaboration_runtime;
