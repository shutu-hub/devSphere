-- Remove application-level foreign keys per im-no-foreign-keys.
-- Forward-only; preserve all primary/unique/check constraints and indexes.

ALTER TABLE room_pairs DROP CONSTRAINT room_pairs_room_id_fkey;
ALTER TABLE room_members DROP CONSTRAINT room_members_room_id_fkey;
ALTER TABLE messages DROP CONSTRAINT messages_room_id_fkey;
ALTER TABLE room_events DROP CONSTRAINT room_events_room_id_fkey;
ALTER TABLE room_events DROP CONSTRAINT room_events_message_id_fkey;
ALTER TABLE user_control_events DROP CONSTRAINT user_control_events_room_id_fkey;
