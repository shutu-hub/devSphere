CREATE INDEX rtc_call_members_active_user
    ON rtc_call_members (user_id, call_id)
    WHERE state IN ('invited', 'joining', 'joined');

CREATE INDEX rtc_calls_room_history
    ON rtc_calls (room_id, ended_at DESC, id DESC)
    WHERE state = 'ended';
