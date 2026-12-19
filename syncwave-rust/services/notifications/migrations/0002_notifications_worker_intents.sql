-- openim-im-parity task 9.5: durable worker input metadata.
-- Forward-only, additive and safe for already-migrated 9.2 databases. Existing
-- intent rows from the scaffold era predate any worker and remain readable;
-- every intent consumed by the 9.5 worker writes both columns.

ALTER TABLE notification_intents
    ADD COLUMN shard integer,
    ADD COLUMN offline_push jsonb;

ALTER TABLE notification_intents
    ADD CONSTRAINT notification_intents_shard_range
        CHECK (shard IS NULL OR shard BETWEEN 0 AND 1023),
    ADD CONSTRAINT notification_intents_offline_push_object
        CHECK (offline_push IS NULL OR jsonb_typeof(offline_push) = 'object');

CREATE INDEX notification_intents_received_shard_idx
    ON notification_intents (shard, received_at, intent_id)
    WHERE state = 'received';
