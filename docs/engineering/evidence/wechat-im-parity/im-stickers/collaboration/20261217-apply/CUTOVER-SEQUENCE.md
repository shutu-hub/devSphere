# im-stickers Collaboration v4 cutover sequence (for lead-coordinated window)

Status: **EXECUTED** on 2026-12-17T08:24-08:26Z under the lead v4 window GO
(steps 1-9; before snapshot, apply 0007, verify, recreate, live smoke, core
tests, ignored Outbox->Files E2E, EXPLAIN and impl-files full_favorite_e2e
31/31 all passed; see `REPORT.md` section 3.1 and `logs/`). The historical
pre-window context below is kept for the record: before the cutover live ran
the im-files Collaboration build (sync v3, migration 0006) and the shared
`/target/debug` already held the newer 0007/v4 build.

## Preconditions (all must be confirmed by lead before step 1)

1. Web/Electron im-files E2E finished (all-clear); Web build that understands
   sync v4 + `sticker_favorites` page and tolerates `reset_required` is ready
   to deploy in the same window. Old v3 HTTP sync clients will receive
   `409 reset_required` (sync + room after_change) and must rebuild a full
   round; WS stays protocol v3 (unchanged).
2. Realtime BFF needs no code change for the page (it forwards the opaque token
   and JSON and keeps the 2 MiB cap / `sync_response_too_large`); Realtime/
   Web owners are aware that v4 tokens are incompatible with v3 clients.
3. Files service/worker live (confirmed); Files env values unchanged; no new
   env keys are required by im-stickers Collaboration.
4. No one else is building into the shared target or running live
   Collaboration/Files regression at the same time (brief coordination).

## Sequence (only after lead says go)

1. **Final binary build** (after the last source edit):
   `scripts/cargo_tool.sh build-final build -p syncwave-collaboration --bins --locked`
   in the pinned Rust image. Record exit code/log; do not restart live
   containers yet. (The last source edits were the `build_router_with_pool`
   test seam, a type alias and tests; the earlier `/target/debug` build is not
   final.)
2. **Before snapshot** (read-only):
   `scripts/run_snapshot_sql.sh <im-files snapshot SQL>` (versions 1..6, row
   counts, FK 0, tables 12) saved as `logs/snapshot-before-0007.log`.
3. **Apply 0007** with migrator role only:
   `scripts/apply_0007.sh` (uses `collaboration.migrate.local.env`; never prints
   DSN). Expect exit 0.
4. **Verify migration**:
   `scripts/run_snapshot_sql.sh docs/engineering/evidence/wechat-im-parity/im-stickers/collaboration/20261217-apply/scripts/verify_migration_0007.sql`
   Expect: versions 1..7 success; 5 favorite columns; PK + 2 CHECKs; outbox
   `aggregate_type` contains `'user'` and `outbox_user_aggregate_file_events`
   exists; FK 0; tables 13; UUID 0; runtime table/sequence grants true;
   `favorites_rows` 0; rooms/messages/outbox counts unchanged.
5. **Cutover announcement** to Web/Realtime/Files: v4 becomes live now; old v3
   sync tokens reset; WS v3 unchanged.
6. **Recreate (not restart) collaboration + outbox**:
   `scripts/recreate_services.sh` removes/starts
   `syncwave-s1-collaboration-app` (`127.0.0.1:17002`, same env file, target
   volume) and `syncwave-s1-outbox-app` (same env file/volume). Check health
   `/health/ready` 200, logs `http_started`/`health_ready`, outbox
   `outbox_started` (includes Files stream startup check).
7. **Live smoke** (no secrets printed):
   `scripts/live_smoke_stickers.py` — caller injects
   `SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN` from the untracked env via
   the process environment (`COLLAB_REALTIME_TOKEN=$(sed -n ... collaboration.local.env)`
   `SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN="$COLLAB_REALTIME_TOKEN" python3 ...`);
   the script never prints it. It covers: favorite add from source; v4 sync
   page; old v3 sync/room token reset; favorite grant accepted by real Files
   metadata; non-owner favorite sticker send; cancel new-grant denial + old
   grant TTL + rejected new send + old ACK replay; no GET favorites list.
   Additional DB/worker checks: outbox user events become `published`, Files
   worker confirms/releases `sticker_favorite` refs, worker favorite verify
   batch returns active/inactive as frozen.
8. **Notify impl-files** to run its `full_favorite_e2e.py` (real
   `/v1/file-grants` favorite read, cancel/new grant denial/old-grant <=30s,
   scope release preserving favorites, worker favorite verify active/inactive,
   non-owner favorite sticker send).
9. **Run Collaboration live tests** with `scripts/run_stickers_live_tests.sh`:
   - `stickers_integration` (live DB now has 0007; 4 tests),
   - `files_integration` (regression; updated unknown verify type),
   - `schema_contract`, `migration_contract` (live migrator repeat + temp DBs),
   - `sync_v3_integration` (now v4), `pin_integration` (v4 token assert),
     `group_management_integration`, `contacts_integration`,
     `room_message_integration`, `identity_failure_integration`,
   - `outbox_files_e2e --ignored` and `favorites_outbox_e2e --ignored`
     (live outbox -> NATS Files stream -> Files worker; favorite
     confirm/release/readd/recall/scope-preserve),
   - EXPLAIN: `scripts/run_explain.sh` (`scripts/explain_queries.sql`).
10. Record final state/hashes, update `REPORT.md`, notify lead/Web/Files.

## Abort / incident notes

- Do not drop 0007 or delete tombstones to roll back; if the cutover fails after
  0007, stop new favorite writes and coordinate with lead. Rolling live back to
  the pre-0007 binary would also revert sync v3 and break v4 clients; no
  unilateral rollback.
- If `apply_0007.sh` fails, inspect the error and stop (old collaboration is
  still serving v3; the migration is one batch and rolls back).
- If the outbox container fails with `outbox_files_stream_unavailable`, stop and
  check NATS stream/ACL before continuing (do not reroute events).
- If Web v4 is not ready, do not cut over; live v3 tokens would otherwise reset
  all Web clients while Web cannot parse the new page.
