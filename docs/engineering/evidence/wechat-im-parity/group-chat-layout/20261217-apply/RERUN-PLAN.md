# Post-Phase-2 layout rerun plan (prepared non-live, 2026-12-17)

Execution status: this plan was executed after lead's Phase 2 all-clear. See
the execution addendum at the end for actual outcomes. The existing layout
results remain bound to the package recorded in
[logs/environment.txt](logs/environment.txt). No Electron/live API command was
started while preparing this plan before the all-clear.

## 1. Pin trigger fix (expected 3/3)

Applied test-only change: `tests/chat-pin.e2e.mjs` measures the pin trigger
before opening its modal DropdownMenu (the trigger is intentionally
`aria-hidden` while the modal menu is open). See
[logs/pin-root-cause.txt](logs/pin-root-cause.txt).

After all-clear, on the final layout package:

```powershell
$env:SYNCWAVE_TEST_EXECUTABLE = "$env:TEMP\syncwave-im-group-layout-web\同频.exe"
node --test tests/chat-pin.e2e.mjs
```

Success criterion: **3/3 pass**, including the first pin/unpin/reentry test;
no application-code change is involved. Do not close the pin failure in the
layout report until this run passes.

## 2. Sidebar management E2E (admin/owner)

Prepared `tests/chat-group-layout-management.e2e.mjs` (subsequently run; 1/1 pass; see execution addendum):

- admin B (real `admin` role): asserts owner-only controls absent and admin
  cannot act on owner; member menu offers only mute/remove for a member;
  performs real mute/unmute, friend invite, and confirmed remove through the
  sidebar;
- owner A: edits group name/announcement via the sidebar profile section, sets
  a real Files group avatar through the Main dialog harness, toggles real
  mute-all on/off with confirmations, and transfers ownership to B;
- owner B: confirms the new owner controls and disbands the real group via the
  sidebar.

Run with:

```powershell
$env:SYNCWAVE_TEST_EXECUTABLE = "$env:TEMP\syncwave-im-group-layout-web\同频.exe"
node --test tests/chat-group-layout-management.e2e.mjs
```

Success criterion: 1/1 pass with no captured page/console errors.

## 3. 500-member real scale E2E (opt-in, heavy)

Prepared `tests/chat-group-layout-scale.e2e.mjs` (subsequently executed; see
the execution addendum). It uses only real Identity/Collaboration APIs;
no SQL, no fake members:

- registers 499 real member accounts via the public auth API, logs each in,
  creates 499 real friendships with the owner and creates a real 500-member
  group; seeds in 100-member chunks with owner token refresh (access TTL 900s);
- asserts the real group detail `member_count=500`;
- opens the packaged Electron sidebar, confirms the last (499th) member is not
  in the initially loaded page, then searches by its real display name and
  requires the sidebar to load all real member pages and real profiles and find
  that member.

This is intentionally **not** part of the default layout regression command
because it creates 499 live accounts/friendships and performs real Argon2
register/login work plus profile paging. It has a long per-test timeout
(25 minutes) and is run separately:

```powershell
$env:SYNCWAVE_TEST_EXECUTABLE = "$env:TEMP\syncwave-im-group-layout-web\同频.exe"
node --test tests/chat-group-layout-scale.e2e.mjs
```

Success criterion: 1/1 pass. If the live environment rejects the setup (for
example auth rate limiting, friendship/group limits, or 499-profile loading
timeout), record the exact failing stage and artifact as a blocker; do not
substitute fake data.

## 4. Existing layout rerun / report update

If any application code changes are made before these runs, rebuild and
repackage first, rerun the new layout E2E + management E2E and affected
regressions, and update package hashes. With no code changes, the existing
layout/regression evidence remains valid for package exe
`47343D12379E2496A0A25E50281154D907BBFD86F7BCE079BA2FD895CA36D0B4`.

Update `REPORT.md` §3/§6/§7 with actual exit codes, pin 3/3, management 1/1,
and scale result/blocker after execution. No commits/push/archive.

## Execution addendum (2026-12-17, after Phase 2 all-clear)

- Pin rerun: **3/3 pass** with the test-only trigger-before-menu fix; see
  `logs/chat-pin-rerun-final.log`. No application-code change.
- Sidebar management E2E: **1/1 pass**; see
  `logs/group-layout-management-e2e.log`. Covers admin add/remove/mute and
  permission boundaries, owner profile edit/avatar/mute-all/transfer, owner
  disband.
- 500-member scale E2E:
  - Attempt 1: failed during fixture seeding, Identity register 500 after 399
    target accounts (6 concurrent seed workers); Electron not launched. See
    `logs/group-layout-scale-e2e-attempt1.log` /
    `logs/group-layout-scale-attempt1.txt`.
  - Attempt 2 (lead-approved focused retry): 3 seed workers + bounded
    login/register 5xx retry; all 499 accounts/friendships created, then group
    creation failed because the test stored the register response wrapper and
    sent 499 undefined member IDs as JSON nulls. Collaboration correctly
    returned 400 invalid_request; Electron not launched. See
    `logs/group-layout-scale-e2e-attempt2.log` /
    `logs/group-layout-scale-attempt2.txt`.
  - Attempt 3 (lead-approved corrected fixture mapping, new suffix): **1/1
    pass**, 683.8s; real 500-member group (room 650912159701680128), Electron
    search found the 499th member after real paging/profile loading. See
    `logs/group-layout-scale-e2e-attempt3.log`. Seed retry log was empty.
- Per lead instruction, no additional attempts were made after each failure
  until the next approval; after attempt 3 no further attempts were made.
- All final results and remaining gaps are in `REPORT.md` §3/§6/§7/§8.
