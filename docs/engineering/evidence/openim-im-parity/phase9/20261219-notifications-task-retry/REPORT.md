# openim-im-parity Phase 9：通知任务重试、终态、DLQ/重放与可观察统计（任务 9.8）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 9.8（task_id=88）。状态：**`notifications-worker` 的 provider 任务派发、attempt/lease、完整调用前复核、退避重试/终态、task DLQ、受信 `notifications-ops` 统计/重放/丢弃和可观察性已实现并通过真实隔离栈自测；真实供应商凭据/真机结果仍记录为 blocked**。OpenSpec 进度 **79/126**（remaining 47，task_id=88 done=true）。本证据是实现者自测，不替代未参与实现的最终独立验收；未提交/推送/归档/部署，未重启或切换 live，未触碰 `social-it` 或用户数据。

关联：[通知契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- **worker 配置**：新增 `SYNCWAVE_NOTIFICATIONS_TASK_MAX_ATTEMPTS`（默认 6，1..20）、`SYNCWAVE_NOTIFICATIONS_TASK_INITIAL_BACKOFF_MS`（默认 5000，50..600000）、`SYNCWAVE_NOTIFICATIONS_TASK_MAX_BACKOFF_MS`（默认 3600000，50..3600000 且不小于初始值）、`SYNCWAVE_NOTIFICATIONS_TASK_LEASE_MS`（默认 30000，1000..600000 且大于 HTTP timeout）和 `SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS`（默认 500，50..3600000）；配置边界均有 `--lib` 单测。未新增迁移，Notifications 仍为 0001/0002。
- **provider task dispatcher**：每个 owned shard 在既有 intent consumer 之外启动独立 dispatcher。`tokio::time::interval` 的首个立即 tick 被消耗，首个实际派发等待配置 interval，避免旧回归被意外派发；9.5/9.6/ownership 回归明确把 interval 设为 3600000ms。dispatcher 只扫描 `notification_intents.state='processed'` 下 due 的 `pending`/`retry_wait`（`attempts < max`）或 lease 过期 `leased` task，有界批次按 `available_at, task_id` 排序。
- **完整调用前复核**：每个 task 在 provider 调用前重新执行现有复核链：本地 token 绑定、Identity `sessions/status-batch`、global receive-settings、Collaboration `push-eligibility`、Realtime `notification-targets`。token/会话失效落 `skipped(push_token_invalid)`，权限/在线前台落 `skipped(permission_recheck_failed|foreground_online)`；collaboration `pending`/依赖不可用时按 sweep 重排为 `retry_wait`，不消耗 provider attempt，窗口到期落 `skipped(provider_precheck_timeout)` 并写 task DLQ + NATS DLQ。已持久化但 provider 当前禁用/未配置的旧 task 落 `skipped(provider_not_configured)`，不写 provider attempt。
- **状态机与退避**：条件 claim 把 task 从 pending/retry_wait 置为 leased，校验 intent processed/token active/max attempts，写 lease_owner/lease_until、递增 task attempts，并以 `MAX(attempt_number)+1` 插入 `notification_attempts`。provider 结果在事务内校验 lease owner 后更新 attempt 与 task：success 清 last_error；invalid_token 同时将 token 置 invalid；permanent 直接终态；retryable/unknown 未到上限写 `retry_wait` 与退避 available_at，到达上限写 `failed_terminal`；终态先持久化 task DLQ。退避为初始值按尝试次数指数翻倍、受 max 封顶，再加基于 task_id/尝试次数的确定性 0..20% jitter。lease 过期恢复会把未完成 attempt 标为 `unknown/provider_unknown_outcome`，未达上限重排回 `pending`（保留 attempts 计数），达到上限则 `failed_terminal` 并写 task DLQ。
- **task DLQ/NATS**：task DLQ 的 `source_type=task`、`source_id=task_id`，`payload_snapshot` 只含 `dlq_version/failed_at/source_type/source_id/reason/task_id/intent_id/provider/platform/message_id/room_id/target_user_id/attempts/max_attempts/retry_exhausted/result_class/provider_code/cause`，不含 token、标题、desc、ex、完整消息或 URL。DB 插入是事实源；事务提交后发布 NATS DLQ，header 为 `X-Syncwave-Source-Type=task`、`X-Syncwave-Dlq-Reason`、`Nats-Msg-Id=notifications-dlq:task:<dlq_id>`。NATS 发布失败记录错误日志，不回滚 DB；同一 task/reason 的 open DLQ 不重复插入。DB 与 NATS 不宣称跨系统原子。
- **受信 `notifications-ops`**：新增二进制与 `ops` 模块，无 HTTP、无普通用户入口；只要求 `SYNCWAVE_POSTGRES_URL` 的 Notifications runtime 角色并校验当前 schema。`stats` 输出 JSON，覆盖 intents/tasks 状态与 provider 分布、attempts 按 provider/result 和 provider/platform/result、终态/跳过原因、pending/retry_wait/leased/expired lease/backlog、received intents、open DLQ、oldest inflight task age、provider latency（排除 lease 恢复补写 `finished_at` 且无 provider_code 的 unknown attempt）和 task-age P50/P95/max、DLQ 按 source/reason/state、replay 计数。`replay --dead-letter-id` 只接受 open DLQ：task 原位重置为 pending、attempts=0、available_at=now、清 lease/error/finished，保留 attempt 历史；intent 仅接受 failed 且有 skipped(provider_precheck_timeout) task 的情况，重置这些 task 并置 intent processed；重复调用返回 `already_replayed=true` 且无副作用。`discard` 幂等丢弃 open DLQ；畸形 intent DLQ 无 intent 行，不能重放但可丢弃。
- **可观察性**：`crates/platform/src/telemetry.rs` 固定 filter 增加 `syncwave_notifications=info`，使 worker 的结构化 info/warn 日志可见；worker 记录 intent received/duplicate/malformed、task attempt、retry scheduled、terminal、lease reclaimed/exhausted、precheck skip/pending、DLQ 发布结果。ops stats 汇总数据库派生计数。所有日志/快照均不记录 token、完整消息、文件 URL、供应商密钥或完整 provider 响应。
- **现有回归隔离**：9.5/9.6/worker-ownership 的 worker 环境新增 3600000ms dispatch interval，使这些以 precheck 断言为核心的回归继续保持 `notification_attempts=0`；9.5 的最终断言文案改为说明 provider dispatch 已暂停。9.8 新 E2E 使用自己的真实 worker 环境和短 interval。

## 2. 真实环境、fixture 与清理

- 全新隔离 124 栈（[start-stack.log](logs/start-stack.log)）：PostgreSQL **17.11**、NATS **2.11.17**、Redis **7.4.11**；Identity 迁移 **3**、Collaboration **13**、Notifications **2**；真实 Identity/Collaboration/Realtime Gateway 和 production `notifications-worker` 均以真实二进制运行。9.5/9.6 回归同时使用真实 `collaboration-msgtransfer`/`msgpersist`、worker 和 server。
- `task_delivery_e2e` 使用本地 `127.0.0.1` **JPush 协议 stub**（真实 worker 的 9.7 HTTP 适配器请求该 endpoint），按 registration_id 注入 success/500/400/permanent/invalid_token/无效 JSON/延迟响应，并捕获实际 HTTP 请求供断言。**该 stub 不是真实 JPush/FCM/GeTui，也不是真实供应商调用**；真实供应商凭据/真机结果见 [provider-real-state.log](logs/provider-real-state.log) 的 blocked 结论。
- 9.8 E2E 的真实数据：真实 Identity 注册/登录用户与 session；真实 Collaboration 房间/成员/消息 SQL fixture；真实 Notifications `push_tokens`/`push_device_states` SQL fixture；真实 NATS intent 发布；真实 PostgreSQL 任务/attempt/DLQ；真实 Redis ownership。两个专用 fixture（provider-disabled 旧 task、intent DLQ 重放场景）通过真实 Notifications SQL 插入以构造原本由前序状态产生的边界，其余成功/重试/终态/lease 恢复/DLQ 均由真实 worker 产生并断言。
- provider 真实输入检查：[provider-real-state.log](logs/provider-real-state.log) 记录 `fcm_credentials_configured=false`、`getui_credentials_configured=false`、`jpush_credentials_configured=false`、`provider_real_inputs_configured=false`、`real_device_targets_supplied=false`。
- 驱动结束由 stop 脚本删除 124 容器、卷和两个 `/tmp` 测试 env；[final-cleanup-state.log](logs/final-cleanup-state.log) 记录 `containers=`、`volumes=`、两个 env `present=false`、`stray_processes=`。共享网络未删除，本任务未触碰其他容器/用户数据。

## 3. 验证结果

全新 124 栈上全量通过；最终 driver exit 0，[validation-summary.log](logs/validation-summary.log) 为全部 PASS。完整 driver 输出见 [final-validation-driver.log](logs/final-validation-driver.log)。

| 验证 | 结果 | 日志 |
|---|---|---|
| Notifications 单元 | `--lib` **34 passed / 0 failed**（0.01s；含 task 退避确定性/上限单测与 9.7 provider 单测） | [notifications-unit.log](logs/notifications-unit.log) |
| Identity 真实认证集成 | **29 passed / 0 failed**（54.03s） | [identity-auth-integration.log](logs/identity-auth-integration.log) |
| 9.5 意图/复核回归 | **1 passed / 0 failed**（40.64s） | [intent-processing-e2e.log](logs/intent-processing-e2e.log) |
| 迁移契约 | **2 passed / 0 failed**（0.32s） | [migration-contract.log](logs/migration-contract.log) |
| 启动/就绪 | **5 passed / 0 failed**（1.12s） | [startup-integration.log](logs/startup-integration.log) |
| NATS 基础设施 | **1 passed / 0 failed**（23.02s） | [nats-infrastructure-e2e.log](logs/nats-infrastructure-e2e.log) |
| worker ownership | **1 passed / 0 failed**（3.60s） | [worker-ownership-e2e.log](logs/worker-ownership-e2e.log) |
| 9.6 token/badge 回归 | **1 passed / 0 failed**（24.96s） | [push-token-badge-e2e.log](logs/push-token-badge-e2e.log) |
| **9.8 任务递送/重试/DLQ/replay/stats** | **1 passed / 0 failed**（39.11s） | [task-delivery-e2e.log](logs/task-delivery-e2e.log) |
| Identity/Collaboration/Realtime 单元 | **19 / 70 / 93 passed**，0 failed | [identity-collaboration-realtime-unit.log](logs/identity-collaboration-realtime-unit.log) |
| workspace check | exit 0 | [workspace-check.log](logs/workspace-check.log) |
| changed-crates Clippy | exit 0；Notifications 无 warning，仅保留未修改 Collaboration 的既有 warning | [changed-crates-clippy.log](logs/changed-crates-clippy.log) |
| 任务文件 Rustfmt | exit 0 | [task-rustfmt.log](logs/task-rustfmt.log) |
| ops stats 快照 | exit 0；14 attempts、39 tasks、7 DLQ | [ops-stats.log](logs/ops-stats.log) |
| 最终运行态采集 | exit 0；NATS intent stream `messages=0` | [runtime-state.log](logs/runtime-state.log) |
| 真实 provider 输入检查 | blocked：无真实凭据/设备 | [provider-real-state.log](logs/provider-real-state.log) |

## 4. `task_delivery_e2e` 场景与断言

测试文件：[task_delivery_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/task_delivery_e2e.rs)。

1. **disabled provider 旧 task**：SQL 插入 processed intent + getui/android pending task，worker 只启用 jpush；断言 task 变 `skipped/provider_not_configured`、`attempts` 表为空、无 provider 调用。
2. **成功 payload/badge**：jpush happy path；断言 Basic auth、registration_id、title/body/ex/sound、badge=7、task/intent extras、无完整消息正文 sentinel。验证 task success/attempt success，且 provider 只收到 1 次请求。
3. **重复 intent 幂等**：同 intent/同 message/target 再次发布，NATS stream 消费后仍只有 1 个 task、1 条 attempt、1 次 provider 请求。
4. **retryable 重试**：首次 500（provider_unavailable），观察 task `retry_wait`（attempts=1、last_error 明确），随后 1s 级退避后第二次成功；断言 2 条 attempt（retryable→success）。
5. **调用前权限重检**：首次 500 后在 retry_wait 窗口内把目标用户 `global_recv_msg_opt=1`；下一次不调用 provider，task 变 `skipped`、`last_error_code=permission_recheck_failed`，attempts 表仍只有 1 条失败，provider 请求数未增加。
6. **permanent + DLQ + 重放权限**：首次 400 永久拒绝产生 `failed_terminal`、task DLQ open、NATS DLQ 消息、snapshot 无敏感字段；对 task DLQ 调用 `notifications-ops replay`（当前用户已被禁用）后 task 重置并被当前权限复核再次 `skipped`，attempt 历史保留、provider 无新调用；重复 replay 无副作用。
7. **invalid_token 只影响自身设备**：同 intent 的 iOS 返回 400/1011，Android 成功；断言 iOS task failed_terminal、token invalid、Android task succeeded/token active，后续 iOS intent 落 `no_target` 且无新任务；task DLQ 无敏感字段并发布 NATS。
8. **unknown + 耗尽 + replay**：no-JSON 响应映射 unknown、两次 5xx 映射 retryable；三次 attempt 后 `failed_terminal`、`retry_exhausted=true`、DLQ reason/provider_code、NATS DLQ；replay 后第二次成功且 attempt_number 从 4 继续，重复 replay 返回 already_replayed 且无新请求。
9. **killed worker 的 lease 恢复/Worker 重启**：stub 延迟响应使 worker 杀死时处于 provider 请求中；等待 owner key 释放与 lease 过期后启动第二个 worker，任务重领并成功；断言 attempt 1 为 unknown/provider_unknown_outcome、attempt 2 success、仅两次 provider 请求、无 DLQ。
10. **intent DLQ replay**：构造 failed intent + skipped(provider_precheck_timeout) task + open intent DLQ，运行 `notifications-ops replay`；断言 intent 变 processed、task 重置并被真实 worker 成功递送，DLQ replayed/replay_count=1；重复 replay 无新 attempt/请求。
11. **ops stats**：断言 jpush tasks succeeded=6/skipped=2/failed_terminal=1、attempts success=6/retryable=4/unknown=2/permanent=1/invalid=1、iOS/Android 结果分布、task DLQ 状态、total_replays=3、leased=0，并校验 provider latency/task-age key 存在。
12. **discard**：对 open task DLQ 调用 `notifications-ops discard` 两次，断言第一次 `discarded=true/already_discarded=false`、第二次 `discarded=true/already_discarded=true`；随后再次确认 DLQ state 为 discarded 且对应 task 仍 failed_terminal、token 仍 invalid。

## 5. 运行态、统计与失败口径

- 最终运行态（[runtime-state.log](logs/runtime-state.log)）：29 intents（processed 23/no_target 3/failed 2/received 1）、39 tasks（pending 12/skipped 20/succeeded 6/failed_terminal 1）、14 attempts（success 6/retryable 4/unknown 2/permanent 1/invalid_token 1，全部 jpush）、7 DLQ（open 3/replayed 3/discarded 1）、replay_count_sum=3、32 push_tokens（active 22/invalid 3/revoked 7）、5 badge 状态且 badge_out_of_range=0、NATS intent stream `messages=0`。
- 39 tasks 中的 29 条与 12 pending/17 skipped 来自前序 9.5/9.6 的 FCM token 回归数据；本 9.8 worker 只启用 jpush 且只持有 shard 0，其他分片的 fcm 旧任务保持 pending，不进入 9.8 jpush 计数。9.8 新增 9 条 jpush task 和 1 条 getui disabled task。`due_tasks=11`、12 pending、1 received 以及 oldest inflight age 是这些前序隔离场景的遗留积压，不是 9.8 新任务未收敛。
- ops stats（[ops-stats.log](logs/ops-stats.log)）显示 provider latency P50/P95/max 为 4.021/10.0344/11.421 ms；lease 恢复补写 `finished_at` 的 unknown attempt 不纳入 provider latency，避免把 worker 停机时间误报为供应商延迟。task-age P50/P95/max 与 124s 的 oldest inflight 包含前序 pending task 年龄。
- DLQ 明细：intent 3 条 open（1 invalid + 2 provider_precheck_timeout）、1 条 intent replay provider_precheck_timeout replayed；task `provider_rejected`/`provider_unavailable` 各 1 条 replayed、`push_token_invalid` 1 条 discarded。task DLQ 的 DB 行与 NATS DLQ 头部/载荷均由 E2E 分别核对；最终运行态 DB DLQ 行数和 NATS DLQ stream 消息数均为 7，其中混合了前序 intent 故障记录与本任务的 task/intent fixture，不声明逐行一一对应。
- 失败口径：本地 JPush stub 的故意错误属于协议级 fixture，不能用它宣称 FCM/GeTui/JPush 真实供应商错误已验收；真实供应商错误和真机结果由 [provider-real-state.log](logs/provider-real-state.log) 记录为 blocked，未用 dummy/mock 冒充。成功/失败分母、worker 退出/重启、lease 回收、attempt 编号和 replay 幂等均由测试断言与运行态日志保存。

## 6. 边界、未覆盖与后续

- **真实供应商 blocked**：FCM/GeTui/JPush 真实凭据和真机目标未提供；真实供应商 HTTP 成功、真实错误分类、真实设备结果不在本任务通过范围，留给 9.10（须在凭据/设备可用时重新执行）。
- **provider-disabled 配置跳过**：已排队 disabled provider task 会被 fail-closed 标记 `skipped(provider_not_configured)` 且不产生 attempt，也不产生 task DLQ；当前 `notifications-ops replay` 只处理 open task/intent DLQ，不自动重新排队这类配置跳过。若未来需要“重新启用 provider 后恢复历史配置跳过”，需另立受信操作/设计，本轮不伪称覆盖。
- **provider 故障解耦**（9.9）和真实故障矩阵/最终 runbook/独立验收（9.10/9.11）不在本任务。消息主链与在线 Push 未在本轮重新做 9.9 范围的故障注入；既有 9.5/9.6 回归通过。
- **重放审计**：没有新增独立审计表/迁移；重放通过受信 CLI 的 JSON 输出和 `notification_dead_letters.state/replay_count` 可核对。普通用户无 HTTP 重放/清 DLQ 入口，ops 只以 DB runtime 角色运行。
- 7.7 保留销毁、8.6 用户消息删除、7.8 候选读取等上游未实现项仍未被 9.8 伪称覆盖；现有 9.5/9.6 的权限/状态边界保持。
- 本证据是实现者自测，不是 9.11 最终独立验收；未提交/推送/归档/部署，未切换 live。

## 7. 证据入口

- 代码：[config.rs](../../../../../../syncwave-rust/services/notifications/src/config.rs)、[store.rs](../../../../../../syncwave-rust/services/notifications/src/store.rs)、[worker.rs](../../../../../../syncwave-rust/services/notifications/src/worker.rs)、[ops.rs](../../../../../../syncwave-rust/services/notifications/src/ops.rs)、[notification-ops binary](../../../../../../syncwave-rust/services/notifications/src/bin/ops.rs)、[lib.rs](../../../../../../syncwave-rust/services/notifications/src/lib.rs)、[telemetry.rs](../../../../../../syncwave-rust/crates/platform/src/telemetry.rs)。
- 测试与 fixture：[task_delivery_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/task_delivery_e2e.rs)、[intent_processing_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/intent_processing_e2e.rs)、[push_token_badge_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/push_token_badge_e2e.rs)、[worker_ownership_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/worker_ownership_e2e.rs)。
- 配置与文档：[notifications.worker.env.example](../../../../../../syncwave-rust/deploy/config/notifications.worker.env.example)、[notifications.ops.env.example](../../../../../../syncwave-rust/deploy/config/notifications.ops.env.example)、[Notifications README](../../../../../../syncwave-rust/services/notifications/README.md)、[Notification 契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[Notification 验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)。
- 脚本：[start-isolated-notifications-task-stack.sh](scripts/start-isolated-notifications-task-stack.sh)、[stop-isolated-notifications-task-stack.sh](scripts/stop-isolated-notifications-task-stack.sh)、[build-cargo.sh](scripts/build-cargo.sh)、[run-cargo.sh](scripts/run-cargo.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[collect-ops-stats.sh](scripts/collect-ops-stats.sh)、[collect-final-runtime-state.sh](scripts/collect-final-runtime-state.sh)、[collect-final-cleanup-state.sh](scripts/collect-final-cleanup-state.sh)、[collect-provider-real-state.sh](scripts/collect-provider-real-state.sh)、[collect-openspec-progress.js](scripts/collect-openspec-progress.js)、[check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh)、[check-links.js](scripts/check-links.js)、[check-secrets.js](scripts/check-secrets.js)。
- 原始日志：[start-stack.log](logs/start-stack.log)、[notifications-unit.log](logs/notifications-unit.log)、[identity-auth-integration.log](logs/identity-auth-integration.log)、[intent-processing-e2e.log](logs/intent-processing-e2e.log)、[migration-contract.log](logs/migration-contract.log)、[startup-integration.log](logs/startup-integration.log)、[nats-infrastructure-e2e.log](logs/nats-infrastructure-e2e.log)、[worker-ownership-e2e.log](logs/worker-ownership-e2e.log)、[push-token-badge-e2e.log](logs/push-token-badge-e2e.log)、[task-delivery-e2e.log](logs/task-delivery-e2e.log)、[ops-stats.log](logs/ops-stats.log)、[identity-collaboration-realtime-unit.log](logs/identity-collaboration-realtime-unit.log)、[workspace-check.log](logs/workspace-check.log)、[changed-crates-clippy.log](logs/changed-crates-clippy.log)、[task-rustfmt.log](logs/task-rustfmt.log)、[runtime-state.log](logs/runtime-state.log)、[provider-real-state.log](logs/provider-real-state.log)、[final-validation-driver.log](logs/final-validation-driver.log)、[validation-summary.log](logs/validation-summary.log)、[git-revision.log](logs/git-revision.log)、[final-cleanup-state.log](logs/final-cleanup-state.log)。
- 证据检查与 OpenSpec：[link-check.log](logs/link-check.log)、[secret-scan.log](logs/secret-scan.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)。

## 8. 结论

任务 9.8 的任务状态机、退避、终态、DLQ/重放、受信 ops 工具、可观察性和 worker 重启/恢复自测通过：真实隔离 124 栈上 `task_delivery_e2e` **1/1**（39.11s），Notifications unit **34/34**、9.5 E2E **1/1**、9.6 E2E **1/1**、Identity auth **29/29** 及其余回归/静态检查全部成功，driver exit 0。真实 FCM/GeTui/JPush 调用、真实供应商错误分类与真机结果因缺少凭据/设备为 **blocked**，本结论不替代 9.9/9.10/9.11 或最终独立验收。
