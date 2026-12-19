# S7 paused — old UUID baseline superseded

Date: 2026-12-16 (Asia/Shanghai).

While S7 seed work was running, the workspace gained and started implementing the user-directed change `bigint-snowflake-ids`. That change rewrites Identity/Collaboration/Realtime/Outbox/Web entity IDs and protocols from UUID to BIGINT Snowflake IDs, invalidates old UUID data, and explicitly requires S1/S2/S6 and S7 to be rerun on the new BIGINT baseline.

After observing the concurrent product-code changes, the user selected:

> 暂停 S7，等 ID 基线完成再重做 S7

Consequences for this S7 attempt:

- The S7 baseline recorded in `baseline/` (HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`, product fingerprint `d303ff96…`) is no longer the frozen final baseline. Product files changed after the baseline and the ID baseline change is still in progress.
- The baseline/growth seed runs `20261216-s7b` (200/100/10,000 and 400/200/20,000) were created on the old UUID schema through real APIs and passed their DB audits at the time. They and the failed-concurrency attempt `20261216-s7a` are historical only and must not be used as final S7 evidence. The ID baseline change is expected to rebuild/clear the project-owned dev/test databases, Redis namespaces and JetStream state.
- The earlier observed HTTP 500 on concurrent seed owner logins was likewise on the old UUID baseline; it is retained as historical setup evidence and is not an S7 verdict. Concurrent auth/message behavior must be retested on the new baseline.
- No S7 load tier (1/5/10, 600 seconds), fault matrix, desktop regression, or independent acceptance was executed before the pause. There is no S7 `passed/failed/blocked` verdict.
- This session did not edit the concurrent ID-baseline product changes; S7 must wait for `bigint-snowflake-ids` to be completed and independently accepted, then rebuild P1/S6/S7 evidence and freeze a new S7 baseline.

Resume condition: `bigint-snowflake-ids` complete on the BIGINT baseline, its required real regressions and independent acceptance recorded, then a new S7 baseline/seed run from the final revision and evidence.
