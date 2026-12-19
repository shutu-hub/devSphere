-- openim-im-parity message search: retry state for the durable projection
-- task queue and one-time projection backfill for current final messages.
-- Forward-only; no new table, no foreign key, no UUID and no trigger. Retried
-- tasks keep their original message/version/operation identity; the search
-- worker derives message_search_documents from authoritative messages.

ALTER TABLE message_search_tasks
    ADD COLUMN attempts integer NOT NULL DEFAULT 0,
    ADD COLUMN available_at timestamptz NOT NULL DEFAULT now(),
    ADD COLUMN last_error_code text,
    ADD COLUMN updated_at timestamptz NOT NULL DEFAULT now(),
    ADD CONSTRAINT message_search_tasks_attempts_nonnegative CHECK (attempts >= 0),
    ADD CONSTRAINT message_search_tasks_error_code_len CHECK (
        last_error_code IS NULL OR char_length(last_error_code) BETWEEN 1 AND 64
    );

CREATE INDEX message_search_tasks_available_idx
    ON message_search_tasks (available_at, created_at, message_id);

-- Only current final message rows are backfilled; this is not an old-version
-- compatibility migration. Recalled rows enqueue removal, open stream rows
-- are intentionally handled by the worker (which keeps unfinished streams out
-- of search until a terminal version enqueues an upsert).
INSERT INTO message_search_tasks (message_id, message_version, operation)
SELECT m.id,
       m.version,
       CASE WHEN m.recalled_at IS NULL THEN 'upsert' ELSE 'delete' END
FROM messages m
ON CONFLICT (message_id, message_version, operation) DO NOTHING;
