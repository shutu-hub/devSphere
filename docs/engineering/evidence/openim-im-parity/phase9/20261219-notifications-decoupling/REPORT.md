# openim-im-parity Phase 9：离线通知与消息接受/序号/持久化/在线 Push 故障解耦验证（任务 9.9）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 9.9（task_id=89）。状态：**真实隔离 125 栈上的 provider 故障/积压解耦 E2E 通过：在真实 provider endpoint 不可用且离线任务进入 `retry_wait` 积压时，消息仍完成接受、room_seq 分配、PostgreSQL 持久化与真实 Gateway 在线 WebSocket Push；真实供应商凭据与真机结果仍为 blocked**。OpenSpec 进度 **80/126**（remaining 46，task_id=89 done=true）。本证据是实现者自测，不替代未参与实现的最终独立验收；未提交/推送/归档/部署，未重启或切换 live，未触碰 `social-it` 或用户数据。

关联：[通知契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与验证方法

- **任务性质**：任务 9.9 是验证任务，不新增 production 代码、HTTP/内部接口、数据库 schema 或迁移；本次只有 `syncwave-notifications` 的测试目标新增（[Cargo.toml](../../../../../../syncwave-rust/services/notifications/Cargo.toml) 的 `provider_outage_decoupling_e2e` target，`integration` feature）和测试实现 [provider_outage_decoupling_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/provider_outage_decoupling_e2e.rs)。没有修改消息接受/序号/持久化、在线 Push、Notifications provider 或任务状态机代码。
- **真实进程链路**：测试连接栈内真实 Identity、Collaboration、Realtime Gateway 与 PostgreSQL/Redis/NATS，并启动真实 `collaboration-msgtransfer`、`collaboration-msgpersist`、`realtime-push`、`notifications-worker` 子进程；真实 Gateway 容器承载在线 WebSocket。发送者、在线接收者和仅 iOS 的离线目标均通过真实 Identity 注册/登录；好友申请/接受、群创建和三条消息发送均走真实公开 API。
- **故障注入方式**：测试先绑定再释放一个本地临时端口，把 Notifications worker 的 `SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_URL` 指向 `http://127.0.0.1:<port>/v3/push`；测试未在该端口启动任何服务。真实 JPush HTTP 适配器发出请求后得到连接失败，worker 将其记录为 `result_class=retryable`、`error_code=provider_unavailable`、`provider_code=connect`，不使用返回固定成功/固定错误的本地协议 stub。JPush app key/master secret 是测试配置占位值，真实 FCM/GeTui/JPush 凭据和真实设备均未使用。
- **fixture 边界**：仅离线目标的一个 active `jpush` push token 通过真实 Notifications PostgreSQL SQL fixture 插入（用户、设备、会话均为真实 Identity 会话）。其余身份、会话、好友、群、房间成员、消息、消息任务、provider attempt、在线 presence 和 WebSocket 帧均由真实服务/真实 worker 产生。
- **验证重点**：消息发送的 accepted ACK（不暴露 `room_seq`）、Collaboration PostgreSQL 持久化与真实 `room_seq`、在线接收者经真实 Gateway 收到的 `message.created`，以及离线目标 provider 任务/attempt 的 `retry_wait` 积压；第二条/第三条消息在第一条 provider 失败任务已进入积压后发送。

## 2. 真实环境、fixture 与清理

- 全新隔离 125 栈（[start-stack.log](logs/start-stack.log)）：PostgreSQL **17.11**、NATS **2.11.17**、Redis **7.4.11**；Identity 迁移 **3**、Collaboration **13**、Notifications **2**；真实 Identity/Collaboration/Realtime Gateway 容器，`collaboration-msgtransfer`/`msgpersist`、`realtime-push` 和 `notifications-worker` 由 9.9 E2E 按真实二进制启动。
- 任务 9.9 使用任务专属测试 env（[start-isolated-notifications-decoupling-stack.sh](scripts/start-isolated-notifications-decoupling-stack.sh) 生成，停止时删除），并由 [run-cargo.sh](scripts/run-cargo.sh) 与 `.env` 一起传入测试容器。测试为四个真实 worker 子进程构造独立环境，复用测试 env 中的真实栈地址、角色和 token；未读取/修改 live 配置。
- **真实故障数据**：三条 `task-9.9` 消息由真实消息 API 发出，出现在 Collaboration `messages`（最终运行态 `task99_messages=3`、`room_seq=1,2,3`）；三条 9.9 离线目标 provider 任务为 jpush `retry_wait`，三条 provider attempt 为 `provider_unavailable`。测试未在 provider 端伪造 success。
- **真实 provider 输入检查**：[provider-real-state.log](logs/provider-real-state.log) 记录 FCM/GeTui/JPush 真实凭据未配置、`real_device_targets_supplied=false`，结论为 `blocked_missing_real_provider_credentials_and_device_targets`。
- 驱动结束由 [stop-isolated-notifications-decoupling-stack.sh](scripts/stop-isolated-notifications-decoupling-stack.sh) 删除 125 容器、卷和两个 `/tmp` 测试 env；[final-cleanup-state.log](logs/final-cleanup-state.log) 记录 `containers=`、`volumes=`、两个 env `present=false`、`stray_processes=`。共享 Docker 网络保留，本任务未触碰其他容器/用户数据。

## 3. 验证结果

全新 125 栈上全量通过；driver exit **0**，[validation-summary.log](logs/validation-summary.log) 全部 PASS，完整 driver 输出见 [final-validation-driver.log](logs/final-validation-driver.log)。

| 验证 | 结果 | 日志 |
|---|---|---|
| **9.9 provider 故障/积压与消息主链解耦** | **1 passed / 0 failed**（8.88s） | [provider-outage-decoupling-e2e.log](logs/provider-outage-decoupling-e2e.log) |
| Notifications 单元 | **34 passed / 0 failed**（0.01s） | [notifications-unit.log](logs/notifications-unit.log) |
| Identity 真实认证集成 | **29 passed / 0 failed**（49.70s） | [identity-auth-integration.log](logs/identity-auth-integration.log) |
| 9.5 意图/复核回归 | **1 passed / 0 failed**（40.67s） | [intent-processing-e2e.log](logs/intent-processing-e2e.log) |
| 迁移契约 | **2 passed / 0 failed**（0.29s） | [migration-contract.log](logs/migration-contract.log) |
| 启动/就绪 | **5 passed / 0 failed**（1.04s） | [startup-integration.log](logs/startup-integration.log) |
| NATS 基础设施 | **1 passed / 0 failed**（23.03s） | [nats-infrastructure-e2e.log](logs/nats-infrastructure-e2e.log) |
| worker ownership | **1 passed / 0 failed**（3.60s） | [worker-ownership-e2e.log](logs/worker-ownership-e2e.log) |
| 9.6 token/badge 回归 | **1 passed / 0 failed**（24.82s） | [push-token-badge-e2e.log](logs/push-token-badge-e2e.log) |
| 9.8 任务递送/重试/DLQ/replay/stats 回归 | **1 passed / 0 failed**（39.29s） | [task-delivery-e2e.log](logs/task-delivery-e2e.log) |
| Identity/Collaboration/Realtime 单元 | **19 / 70 / 93 passed**，0 failed | [identity-collaboration-realtime-unit.log](logs/identity-collaboration-realtime-unit.log) |
| workspace check | exit 0 | [workspace-check.log](logs/workspace-check.log) |
| changed-crates Clippy | exit 0；Notifications 无 warning，仅保留未修改 Collaboration 的既有 warning | [changed-crates-clippy.log](logs/changed-crates-clippy.log) |
| 任务文件 Rustfmt | exit 0 | [task-rustfmt.log](logs/task-rustfmt.log) |
| ops stats 快照 | exit 0；17 attempts（jpush retryable 7）、42 tasks（jpush retry_wait 3）、7 DLQ | [ops-stats.log](logs/ops-stats.log) |
| 最终运行态采集 | exit 0；messages=27、task-9.9 room_seq=1,2,3、35 intents、42 tasks、17 attempts；NATS intent stream `messages=0` | [runtime-state.log](logs/runtime-state.log) |
| 真实 provider 输入检查 | blocked：无真实凭据/真机 | [provider-real-state.log](logs/provider-real-state.log) |
| 相对链接检查 | 4518 个相对链接 / 129 个 Markdown 文件，全部存在 | [link-check.log](logs/link-check.log) |
| 证据 secret scan | 19 个 env 文件 / 81 个疑似秘密值 / 46 个证据文件，matches=0 | [secret-scan.log](logs/secret-scan.log) |
| OpenSpec validate / progress | change valid；**80/126**，remaining 46，task_id=89 done=true | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log) |

驱动命令为 `bash docs/engineering/evidence/openim-im-parity/phase9/20261219-notifications-decoupling/scripts/run-final-validation-driver.sh`；测试命令为该脚本经 [run-final-validation.sh](scripts/run-final-validation.sh) 执行的 `cargo test -p syncwave-notifications --features integration --test provider_outage_decoupling_e2e --locked --offline -- --nocapture`。

## 4. `provider_outage_decoupling_e2e` 场景与断言

测试文件：[provider_outage_decoupling_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/provider_outage_decoupling_e2e.rs)。真实运行使用 16 个 message/notification 分片，9.9 本次目标落在分片 12（以日志为准）；worker 启动后先取得真实 stage owner 键并确认子进程存活。

1. **建立真实链路与接收者**：真实 Identity 注册/登录发送者（web）、在线接收者（web）和仅 iOS 离线目标；发送者真实向两个目标发好友申请并被接受，随后创建真实群并加入两个目标。为离线目标插入一个真实 Notifications SQL `push_tokens` active jpush token。真实 Gateway WebSocket 以 v5 子协议连接在线接收者，内部 Realtime presence 查询确认其 `online=true`、`foreground=true`。
2. **provider endpoint 不可用**：移除本地临时监听端口；Notifications worker 只启用 jpush，其真实适配器连接该未监听端口，首次调用得到连接失败并记录 `provider_unavailable`，没有 `success` attempt，也没有返回固定成功结果的 stub 服务。
3. **第一条消息**：真实发送 API 返回 200 accepted，响应不存在 `room_seq`；msgpersist 之后在真实 Collaboration PostgreSQL 查到消息，`room_seq=1`；在线接收者从真实 Gateway WebSocket 收到对应 `message.created`。离线目标产生 jpush task，worker 记录 attempt 1：`retryable/provider_unavailable/connect`，task 进入 `retry_wait`、attempts=1。
4. **积压存在时继续发送**：第一条失败任务处于 30s 初始退避的 `retry_wait`；第二、第三条发送均返回 accepted 且无 `room_seq`，分别持久化为 `room_seq=2,3`，并在真实 Gateway WebSocket 各收到一次对应 `message.created` 帧；三条消息均在第一次 provider 失败之后或同一 provider 故障窗口内完成。
5. **积压与无成功断言**：最终离线目标三条 jpush task 均为 `retry_wait`，三条 provider attempt 的 `result_class` 均为 `retryable`、`error_code` 为 `provider_unavailable`、attempt 1 时长约为 0ms；离线目标范围内 `result_class='success'` 的 provider attempt 数为 0。测试未把 provider 失败伪报为成功，也未将消息接受与离线送达混淆。
6. **隔离与边界**：provider 不可用只影响离线任务与 DLQ 路径，不改变上述消息 accepted、序号、持久化与在线 Push 结果。在线帧由真实 `realtime-push` 经真实 NATS/Gateway 投递，不是测试直接写 Redis/NATS 构造。

## 5. 运行态、统计与失败口径

- 最终运行态（[runtime-state.log](logs/runtime-state.log)）：notifications intents **35**（processed 27/no_target 6/failed 2/received 0）、tasks **42**（failed_terminal 1/skipped 32/succeeded 6/retry_wait 3）、attempts **17**（invalid_token 1/permanent 1/retryable 7/success 6/unknown 2，全部 jpush）、DLQ **7**（open 3/replayed 3/discarded 1）、replay_count_sum=3、push_tokens **33**（active 23/invalid 3/revoked 7）、badge 状态 5 且越界 0、`messages=27`、`messages_without_positive_room_seq=0`、`task99_messages=3`、`task99_message_room_seqs=1,2,3`；NATS intent stream `messages=0`，NATS DLQ stream messages=7。
- 9.9 本次新增：3 条消息（room_seq=1,2,3）、3 条离线目标 jpush task（全部 `retry_wait`）、3 条对应的 `provider_unavailable` provider attempt，以及从第一条任务开始持续存在的重试积压；最后运行态中 jpush `retry_wait` 恰为 3 条。其他 24 条消息、`notification_attempts` 的其余历史结果、7 条 DLQ、32 条历史 push token 等来自同栈前序 9.5/9.6/9.8 回归数据；`push_tokens` 的 33 条含 9.9 新增的 1 条 jpush token。9.9 的目标级 successful provider attempt 为 0，且 3 条目标 attempt 的 `provider_unavailable` 结果与 worker 日志一致。
- ops stats（[ops-stats.log](logs/ops-stats.log)）：`retry_wait_tasks=3`、`pending_tasks=0`、`leased_tasks=0`、`due_tasks=0`、`expired_leases=0`，17 attempts 按结果 success 6/retryable 7/unknown 2/permanent 1/invalid_token 1；provider latency P50/P95/max 为 **2.966 / 36.06475 / 38.173 ms**。该聚合延迟包含前序 9.8 的本地 JPush stub 场景与本轮 9.9 的连接失败（0ms），**不是真实供应商延迟测量**。`oldest_inflight_task_age_seconds=1.15336` 是重试积压任务的年龄，不是消息主链延迟。
- 9.8 的报告在相同生产代码上已覆盖本地 JPush protocol stub 的确定性任务状态机；本轮 9.9 不重复 9.8 的 stub 协议场景，也不把 9.9 的连接失败当作真实 FCM/GeTui/JPush 响应分类。真实 FCM/GeTui/JPush 凭据和真机目标仍缺失，`NTF-PROV-01/03` 的真实请求/响应/设备结果仍为 **blocked**，由 `collect-provider-real-state.sh` 与 [provider-real-state.log](logs/provider-real-state.log) 记录。
- 最终 driver 以 exit 0 结束，所有堆栈资源已清理（[final-cleanup-state.log](logs/final-cleanup-state.log)）；[git-revision.log](logs/git-revision.log) 记录 branch/head/采集时间。

## 6. 边界、未覆盖与后续

- **真实供应商/真机 blocked**：没有真实 FCM/GeTui/JPush 凭据或真实设备；9.9 只验证真实服务边界在 provider endpoint 不可用与 retry_wait 积压时的消息主链解耦，不宣称真实供应商送达、真实错误分类或真机结果。真实凭据/设备下的验收留给 9.10。
- **故障片面的范围**：9.9 没有覆盖 Identity/Collaboration/Realtime 自身故障、PostgreSQL/NATS/Redis 停机、provider 恢复后的重试成功、进程重启或完整 runbook；这些既有场景由前序任务/9.8/9.11 分别覆盖，不能把 9.9 当作完整 `NTF-FAIL-01`。provider 失败以本地未监听端口的真实连接失败注入，属于服务边界故障，不是外部供应商网络故障的真实复现。
- **token 来源**：9.9 仅用 SQL fixture 写入离线目标 active jpush token；公开 token 注册/轮换/删除与角标由 9.6 真实 E2E 覆盖，消息发送、群/好友、在线 WebSocket 和 provider/task 均来自真实服务。
- **无生产代码变更**：9.9 不新增迁移、接口、schema、配置项或 runbook；没有修改 `syncwave-rust/services/notifications` 的生产源码。真实消息/在线 Push/Notifications 的既有实现未因本轮验证改动。
- 7.7 保留销毁、8.6 用户消息删除、7.8 候选读取等上游未实现项仍未被 9.9 伪称覆盖；9.9 也不替代 9.10 的真实设备验收或 9.11 最终独立验收。

## 7. 证据入口

- 测试与配置：[provider_outage_decoupling_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/provider_outage_decoupling_e2e.rs)、[notifications Cargo.toml](../../../../../../syncwave-rust/services/notifications/Cargo.toml)。
- 文档：[Notifications 契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[Notifications README](../../../../../../syncwave-rust/services/notifications/README.md)。
- 脚本：[start-isolated-notifications-decoupling-stack.sh](scripts/start-isolated-notifications-decoupling-stack.sh)、[stop-isolated-notifications-decoupling-stack.sh](scripts/stop-isolated-notifications-decoupling-stack.sh)、[build-cargo.sh](scripts/build-cargo.sh)、[run-cargo.sh](scripts/run-cargo.sh)、[run-identity-cargo.sh](scripts/run-identity-cargo.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[collect-ops-stats.sh](scripts/collect-ops-stats.sh)、[collect-final-runtime-state.sh](scripts/collect-final-runtime-state.sh)、[collect-final-cleanup-state.sh](scripts/collect-final-cleanup-state.sh)、[collect-provider-real-state.sh](scripts/collect-provider-real-state.sh)、[collect-openspec-progress.js](scripts/collect-openspec-progress.js)、[check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh)、[check-links.js](scripts/check-links.js)、[check-secrets.js](scripts/check-secrets.js)。
- 原始日志：[start-stack.log](logs/start-stack.log)、[provider-outage-decoupling-e2e.log](logs/provider-outage-decoupling-e2e.log)、[notifications-unit.log](logs/notifications-unit.log)、[identity-auth-integration.log](logs/identity-auth-integration.log)、[intent-processing-e2e.log](logs/intent-processing-e2e.log)、[migration-contract.log](logs/migration-contract.log)、[startup-integration.log](logs/startup-integration.log)、[nats-infrastructure-e2e.log](logs/nats-infrastructure-e2e.log)、[worker-ownership-e2e.log](logs/worker-ownership-e2e.log)、[push-token-badge-e2e.log](logs/push-token-badge-e2e.log)、[task-delivery-e2e.log](logs/task-delivery-e2e.log)、[ops-stats.log](logs/ops-stats.log)、[identity-collaboration-realtime-unit.log](logs/identity-collaboration-realtime-unit.log)、[workspace-check.log](logs/workspace-check.log)、[changed-crates-clippy.log](logs/changed-crates-clippy.log)、[task-rustfmt.log](logs/task-rustfmt.log)、[runtime-state.log](logs/runtime-state.log)、[provider-real-state.log](logs/provider-real-state.log)、[final-validation-driver.log](logs/final-validation-driver.log)、[validation-summary.log](logs/validation-summary.log)。
- 证据检查与 OpenSpec：[link-check.log](logs/link-check.log)、[secret-scan.log](logs/secret-scan.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[git-revision.log](logs/git-revision.log)、[final-cleanup-state.log](logs/final-cleanup-state.log)。

## 8. 结论

任务 9.9 的真实故障解耦自测通过：全新隔离 125 栈上 `provider_outage_decoupling_e2e` **1/1**（8.88s），三条真实消息全部 accepted、以 room_seq=1/2/3 持久化并经真实 Gateway WebSocket 在线推送；在 provider endpoint 连接失败与三条 retry_wait 积压存在的条件下，后续消息与在线 Push 未受阻。Notifications unit **34/34**、Identity auth **29/29**、9.5/9.6/9.8 E2E 及全部运行/静态回归通过，driver exit 0；OpenSpec **80/126**（task_id=89）。真实 FCM/GeTui/JPush 凭据、真实设备结果与 9.10 验收仍为 **blocked**，本结论不替代 9.10/9.11 或最终独立验收。
