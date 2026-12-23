ALTER TABLE outbox_events DROP CONSTRAINT outbox_aggregate_type;
ALTER TABLE outbox_events
    ADD CONSTRAINT outbox_aggregate_type
        CHECK (aggregate_type IN ('room', 'message', 'user', 'rtc_call')),
    ADD CONSTRAINT outbox_rtc_event_aggregate_type
        CHECK ((event_type = 'call.changed') = (aggregate_type = 'rtc_call'));

CREATE UNIQUE INDEX outbox_rtc_call_version
    ON outbox_events (aggregate_id, aggregate_version)
    WHERE aggregate_type = 'rtc_call';
