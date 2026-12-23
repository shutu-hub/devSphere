ALTER TABLE rtc_call_summaries
    ADD COLUMN attempts bigint NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    ADD COLUMN next_attempt_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ADD COLUMN message_id bigint CHECK (message_id > 0),
    ADD COLUMN event_id bigint CHECK (event_id > 0),
    ADD COLUMN outcome text CHECK (outcome IN ('delivered', 'room_closed', 'failed')),
    ADD COLUMN last_error text CHECK (last_error IN ('source_invalid', 'message_conflict', 'pipeline_terminal')),
    ADD CONSTRAINT rtc_call_summary_message_identity CHECK ((message_id IS NULL) = (event_id IS NULL)),
    ADD CONSTRAINT rtc_call_summary_delivery_state CHECK (
        (outcome IS DISTINCT FROM 'delivered' OR message_id IS NOT NULL)
        AND ((outcome IS NOT DISTINCT FROM 'failed') = (last_error IS NOT NULL))
    );

CREATE INDEX rtc_call_summaries_due ON rtc_call_summaries (next_attempt_at, call_id)
    WHERE outcome IS NULL;

GRANT UPDATE (attempts, next_attempt_at, message_id, event_id, outcome, last_error)
    ON rtc_call_summaries TO syncwave_collaboration_runtime;
