# im-stickers Collaboration SQL manifest (implementation self-test input)

`scripts/explain_queries.sql` runs `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` for
these queries against the live DB after the coordinated 0007 window (raw plans:
`logs/explain-stickers.json`). Representative scale seed (large tombstone
distribution, hot/cold users), P99 and independent verification remain
Verification tasks (design D9 / acceptance plan 4.1, 4.2, 4.5).

| ID | Source | Trigger | SQL shape | Index/plan note |
| --- | --- | --- | --- | --- |
| F1 | `src/stickers.rs::read_favorite` | add/remove pre-read point lookup | `user_sticker_favorites` by PK `(user_id, file_id)` | PK lookup; S1 |
| F2 | `src/stickers.rs::add_sticker_favorite` | add inactive->active conditional upsert | `INSERT ... ON CONFLICT (user_id,file_id) DO UPDATE ... WHERE favorite_version < EXCLUDED.favorite_version RETURNING` | PK conflict + guarded update; S2 (rolled back) |
| F3 | `src/stickers.rs::remove_sticker_favorite` | cancel conditional update | `UPDATE ... WHERE user_id=$1 AND file_id=$2 AND removed_at IS NULL AND favorite_version < $3` | PK lookup + guarded update; S3 (rolled back) |
| F4 | `src/stickers.rs::read_favorite_in_tx` | target-state conflict re-read in tx | PK lookup | PK; same shape as F1 |
| F5 | `src/stickers.rs::next_favorite_version` | every active/inactive transition / cancel | `SELECT nextval('user_sticker_favorite_version_seq')` | sequence; concurrency/lock wait is an acceptance measurement (not EXPLAIN) |
| M1 | `src/stickers.rs::source_message_visible` | add with `source_message_id` | `messages` PK + `rooms` PK join + `room_members_active_pair` left join | PK/index lookups; S7 |
| G1 | `src/file_refs.rs::issue_file_grants` | `POST /v1/file-grants` sticker_favorite items (<=50) | `SELECT file_id FROM user_sticker_favorites WHERE user_id=$1 AND removed_at IS NULL AND file_id = ANY($2)` | PK range on `(user_id,file_id)`; S5 |
| V1 | `src/file_refs.rs::verify_file_references` + `stickers::load_favorite_verify_rows` | Files worker favorite reconcile batch (<=50) | `JOIN unnest($1::bigint[], $2::bigint[])` on PK `(user_id,file_id)` | PK lookups; S6 |
| Y1 | `src/sync.rs::sync` | `/internal/v1/sync` v4 `sticker_favorites` page | `WHERE user_id=$1 AND removed_at IS NULL AND file_id > COALESCE($2,0) ORDER BY file_id ASC LIMIT $3` | PK `(user_id,file_id)` keyset range; `removed_at IS NULL` residual filter; initial DDL intentionally adds no extra index (design D3/D9); S4 |
| Y2 | `src/sync.rs::sync` | room page / contacts / requests / blocks | unchanged existing queries | im-files evidence + regression |
| O1 | `src/stickers.rs::add_sticker_favorite` | add success tx | `INSERT INTO outbox_events ... aggregate_type='user'` | existing outbox PK/indexes; S8 (rolled back) |
| O2 | `src/stickers.rs::remove_sticker_favorite` | cancel success tx | `INSERT INTO outbox_events ... aggregate_type='user'` | S9 (rolled back) |
| T1 | `src/service.rs::send_message` | sticker favorite-basis send | existing message send tx + `SELECT EXISTS user_sticker_favorites WHERE user_id=$1 AND file_id=$2 AND removed_at IS NULL` outside/inside tx | PK lookup; existing message/outbox queries unchanged |
| DDL | `migrations/0007_sticker_favorites.sql` | migration | sequence + table + composite PK + 2 CHECKs + outbox CHECK rebuild + table/sequence grants | no FK/UUID/trigger/reverse index/file metadata; table 13, FK 0, UUID 0 |

Schema/constraint notes:
- `outbox_events.aggregate_type` now allows `room|message|user`;
  `outbox_user_aggregate_file_events` limits `user` to
  `file.reference.confirmed`/`file.reference.released`.
- Tombstones are kept indefinitely (no cleanup this change); growth/scan
  performance is measured by Verification with representative tombstone data;
  if the budget is missed, a design update + separate migration is required
  (no silent index addition in 0007).
