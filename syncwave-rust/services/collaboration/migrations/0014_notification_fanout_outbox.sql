CREATE UNIQUE INDEX outbox_notification_message_key
    ON outbox_events (aggregate_id)
    WHERE event_type = 'notification.message_fanout';

CREATE INDEX outbox_notification_pending_idx
    ON outbox_events (available_at, id)
    WHERE status = 'pending' AND event_type = 'notification.message_fanout';

CREATE INDEX outbox_other_pending_idx
    ON outbox_events (available_at, id)
    WHERE status = 'pending' AND event_type <> 'notification.message_fanout';
