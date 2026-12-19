# Collaboration im-files SQL manifest (self-test input for Verification)

All new/affected runtime SQL below is exercised with `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`
in `scripts/explain_queries.sql`; raw plans are stored in `logs/explain-files.json`.
Comprehensive representative seed, per-query P99 and independent verification remain
Verification tasks 7.8 (see `openspec/changes/im-files/tasks.md`); this file records the
implementation-side query list and source locations.

| ID | Source | Trigger | SQL shape | Plan expectation / notes |
| --- | --- | --- | --- | --- |
| C-F1 | `src/file_refs.rs::load_message_grant_facts` | `POST /v1/file-grants` message items (≤50) | `messages` PK `= ANY(bigint[])` + `rooms` PK join + `room_members_active_pair` left join (`user_id=$2 AND left_at IS NULL`) | PK/index lookups, bounded 50; membership shows `join_seq` NULL for non-members; plan in `explain-files.json` Q1 |
| C-F2 | `src/file_refs.rs::load_room_avatar_facts` | `POST /v1/file-grants` room_avatar items (≤50) | `rooms` PK `= ANY(bigint[])` + `room_members_active_pair` left join | PK lookups, bounded 50; Q2 |
| C-F3 | `src/file_refs.rs::load_verify_messages` | `POST /internal/v1/file-references/verify` message items (≤50) | `messages` PK `= ANY(bigint[])` join `rooms` PK | PK lookups; Q3 |
| C-F4 | `src/file_refs.rs::load_verify_rooms` | verify room_avatar items (≤50) | `rooms` PK `= ANY(bigint[])` | PK lookups; Q4 |
| C-M1 | `src/service.rs::find_existing_message` | file-class message fast idempotency pre-check (outside tx) | `messages` by unique `(room_id, sender_id, client_msg_id)` | `messages_sender_client_unique`; Q5 |
| C-M2 | `src/service.rs::send_message` (inside tx) | existing lock-in idempotency lookup + room lock + member/friend/mute + seq/update/insert message/room_event/outbox | unchanged P1 statements plus one `file.reference.confirmed` Outbox INSERT for file messages | Existing P1 query budget; extra Outbox INSERT; Q9/Q10 cover Outbox insert shape |
| C-M3 | `src/service.rs::recall_message` | file-class recall | existing `messages FOR UPDATE` + `messages UPDATE` + `room_events` + `message.updated` + extra `file.reference.released` Outbox INSERT | existing P1 recall plan + one Outbox INSERT; no new SELECT |
| C-A1 | `src/service.rs::load_profile_precheck` | `PATCH /v1/rooms/{id}` avatar/profile pre-read (outside room lock, before optional Files reserve) | `rooms` PK + `room_members_active_pair` left join | PK lookups; Q6 |
| C-A2 | `src/service.rs::update_room_profile` | avatar/profile write under room lock | existing `rooms FOR UPDATE` + `rooms UPDATE` + 0..2 file reference Outbox INSERTs; no message/room event/control writes | `rooms_pkey`; Outbox insert Q9 |
| C-D1 | `src/service.rs::disband_room` | group disband | existing disband statements + one `file.scope.released` Outbox INSERT | existing disband plan + one Outbox INSERT; no message enumeration |
| C-O1 | `src/outbox.rs` | Outbox Worker claim/publish | unchanged claim SQL; new `subject_for` mapping `file.*` → `events.files.file_reference.*`; startup `get_stream(SYNCWAVE_FILES_REF_EVENTS)` | no new DB query; Files stream check at startup (visible failure) |
| C-S1 | `src/service.rs::ROOM_SUMMARY_SELECT` | `GET /v1/rooms`, `GET /v1/rooms/{id}`, room `after_change` tokens, `GET /internal/v1/sync` rooms page | added `r.avatar_file_id` column to existing summary select; existing lateral last-message subquery unchanged | one extra column, no join amplification; sync page plan Q7 (existing directory Seq Scan/Sort risk remains documented in design D11) |

Index/DDL notes:
- `0006_room_avatar.sql` adds only a nullable column and two CHECK constraints; no index,
  no FK, no table, no trigger. `rooms.avatar_file_id` is read by PK/directory queries and
  written by PK update, so no new index is introduced (design D11).
- Message content types add no column/table/index; message reads/writes reuse existing
  `MESSAGE_COLUMNS` and indexes.
- Outbox indices unchanged; file reference events reuse the existing pending/lease claim.
