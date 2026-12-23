CREATE TABLE rtc_call_summaries (
    call_id bigint PRIMARY KEY CHECK (call_id > 0)
);

GRANT SELECT, INSERT ON rtc_call_summaries TO syncwave_collaboration_runtime;
