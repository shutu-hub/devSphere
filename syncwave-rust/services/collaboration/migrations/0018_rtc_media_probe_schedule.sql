ALTER TABLE rtc_calls
    ADD COLUMN next_media_probe_at timestamptz NOT NULL DEFAULT statement_timestamp();

CREATE INDEX rtc_calls_media_probe_due
    ON rtc_calls (next_media_probe_at, id)
    WHERE state IN ('joining', 'active');
