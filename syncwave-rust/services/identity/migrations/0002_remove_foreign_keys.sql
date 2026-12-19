-- Remove application-level foreign keys per im-no-foreign-keys.
-- Forward-only; preserve all primary/unique/check constraints and indexes.

ALTER TABLE user_credentials DROP CONSTRAINT user_credentials_user_id_fkey;
ALTER TABLE devices DROP CONSTRAINT devices_user_id_fkey;
ALTER TABLE sessions DROP CONSTRAINT sessions_user_id_fkey;
ALTER TABLE sessions DROP CONSTRAINT sessions_device_id_fkey;
