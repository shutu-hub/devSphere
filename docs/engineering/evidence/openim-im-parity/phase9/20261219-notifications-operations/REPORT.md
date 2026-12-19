# openim-im-parity Phase 9：Notifications 配置/密钥模板、NATS setup、健康/运维手册与重启恢复验证（任务 9.11）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 9.11（task_id=91）。状态：**任务 9.11 的 Notifications 范围完成：配置/密钥模板、NATS setup 幂等与真实依赖、健康/运维手册、worker 重启/所有权恢复和 DLQ/task 恢复验证通过；真实隔离 126 栈上的目标测试与 Notifications 范围静态检查通过。共享工作树中并发的 `syncwave-realtime` 变更导致 workspace-wide check 失败，该文件不属于本任务；该外部失败日志保留，详见 §5**。OpenSpec 进度 **82/126**（remaining 44，task_id=91 done=true）。本证据是实现者自测，不替代 9.11 之后的最终独立验收；未提交/推送/归档/部署，未重启或切换 live，未触碰 `social-it` 或用户数据。

关联：[Notifications 契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[Notifications 健康/运维手册](../../../../../../docs/engineering/openim-notifications-runbook.md)。

## 1. 本任务改动

- **健康/运维手册**：新增 [openim-notifications-runbook.md](../../../../../../docs/engineering/openim-notifications-runbook.md)，覆盖组件与数据归属、配置/密钥清单与轮换、NATS setup 与启动顺序、`/health/ready` 必需探针、worker 无 HTTP 健康时的观察方式、`notifications-ops` stats/replay/discard、SIGTERM/SIGKILL 重启与 ownership 接管、依赖故障/provider 故障/DLQ 处理、迁移/备份/回滚边界和验证入口。
- **配置/密钥模板**：更新 [notifications.env.example](../../../../../../syncwave-rust/deploy/config/notifications.env.example)、[notifications.worker.env.example](../../../../../../syncwave-rust/deploy/config/notifications.worker.env.example)、[notifications.ops.env.example](../../../../../../syncwave-rust/deploy/config/notifications.ops.env.example)、[notifications.migrate.env.example](../../../../../../syncwave-rust/deploy/config/notifications.migrate.env.example) 与 [development.env.example](../../../../../../syncwave-rust/deploy/config/development.env.example)，补充任务范围、secret 注入要求、占位符不可作为真实凭据和 runbook 指针；没有新增真实凭据、密码或 token。
- **NATS setup/依赖测试**：新增 [nats_setup_idempotency_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/nats_setup_idempotency_e2e.rs)（[Cargo.toml](../../../../../../syncwave-rust/services/notifications/Cargo.toml) 的 `nats_setup_idempotency_e2e` target）。测试真实执行 `nats_p1_setup` 两次，验证第二次更新已有 stream 而非重建、通知 stream/16 个 `notification-intent-<shard>` consumer 的 ack/retry/filter 配置和 `notifications` 用户 ACL 读取结果保持。NATS setup 生产代码和 ACL 未改动；这是对既有 setup 路径的幂等性与依赖验证。
- **未改动**：没有修改 Notifications/其他服务的 production Rust 源码、schema、迁移、运行端口、NATS setup 代码或 ACL；没有修改 provider 配置语义。真实 FCM/GeTui/JPush 凭据与真机目标仍按 [任务 9.10 REPORT](../20261219-notifications-real-delivery/REPORT.md) 记录为 blocked。
- **文档同步**：Tasks、design、Notifications contract/acceptance plan、总体验收计划、服务/根 README 和证据索引已更新；本任务不把本地 JPUSH stub/未监听端口/占位配置写成真实供应商成功。

## 2. 真实环境与验证结果

全新隔离 **126** 栈（[start-stack.log](logs/start-stack.log)）：PostgreSQL **17.11**、NATS **2.11.17**、Redis **7.4.11**；Identity/Collaboration/Notifications 迁移 **3/13/2**；真实 Identity/Collaboration/Realtime Gateway 容器，production Notifications server/worker 及 `collaboration-msgtransfer`/`msgpersist` 由测试进程按真实二进制启动。

| 验证 | 结果 | 日志 |
|---|---|---|
| Notifications 单元 | **34 passed / 0 failed**（0.02s） | [notifications-unit.log](logs/notifications-unit.log) |
| 迁移契约 | **2 passed / 0 failed**（0.26s） | [migration-contract.log](logs/migration-contract.log) |
| 启动/就绪 | **5 passed / 0 failed**（1.01s）；真实 PG/NATS/schema/Redis/setup，缺失依赖和启用 provider 配置失败 | [startup-integration.log](logs/startup-integration.log) |
| NATS 基础设施 | **1 passed / 0 failed**（23.02s）；真实 stream/consumer/ACL/越权检查 | [nats-infrastructure-e2e.log](logs/nats-infrastructure-e2e.log) |
| **NATS setup 幂等/依赖** | **1 passed / 0 failed**（0.16s）；真实 `nats_p1_setup` 两次，16 个 consumer 保留 | [nats-setup-idempotency-e2e.log](logs/nats-setup-idempotency-e2e.log) |
| worker ownership/重启 | **1 passed / 0 failed**（3.51s）；SIGTERM 释放、重获，SIGKILL 后 TTL 接管 | [worker-ownership-e2e.log](logs/worker-ownership-e2e.log) |
| 9.5 intent/consumer 重启 | **1 passed / 0 failed**（40.33s）；真实 worker 停/重启后 received/pending 继续处理 | [intent-processing-e2e.log](logs/intent-processing-e2e.log) |
| 9.6 token/badge 回归 | **1 passed / 0 failed**（25.08s） | [push-token-badge-e2e.log](logs/push-token-badge-e2e.log) |
| 9.8 task lease/恢复 | **1 passed / 0 failed**（39.92s）；硬杀 worker、lease 过期/unknown/新 worker 重领、DLQ/replay/stats | [task-delivery-e2e.log](logs/task-delivery-e2e.log) |
| 运维统计 | exit 0；真实 `notifications-ops stats` JSON（14 attempts、20 skipped/6 succeeded/1 failed_terminal、open DLQ 3 等） | [ops-stats.log](logs/ops-stats.log) |
| Notifications 范围静态检查 | `cargo check -p syncwave-notifications --all-targets --features integration`、Clippy（integration tests）、新测试文件 Rustfmt 均 exit 0 | [scoped-static-checks.log](logs/scoped-static-checks.log)、[notifications-target-check.log](logs/notifications-target-check.log)、[notifications-clippy.log](logs/notifications-clippy.log)、[task-rustfmt.log](logs/task-rustfmt.log) |
| 相对链接 / secret scan | 4724 条相对链接 / 132 个 Markdown 文件全部存在；secret scan 19 个 env 文件 / 81 个疑似秘密值 / 44 个证据文件 + 15 个文档模板文件，matches=0 | [link-check.log](logs/link-check.log)、[secret-scan.log](logs/secret-scan.log) |
| OpenSpec validate / progress | change valid；**82/126**，remaining 44，task_id=91 done=true | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log) |

- 首次全量 driver 的 Notifications 测试、ops stats 均 PASS；见 [validation-summary.log](logs/validation-summary.log)。其末尾的 `workspace-check` FAIL 与本任务的 Notifications 改动无关，原因和共享工作树说明见 §5。
- `nats_setup_idempotency_e2e` 的原始输出保存在 [nats-setup-idempotency-e2e.log](logs/nats-setup-idempotency-e2e.log)：两次运行均输出 `updated stream SYNCWAVE_NOTIFICATION_INTENTS`、`ready: notification streams`、`ready: notification shard consumers 16 ... ack_wait 30s, max_ack_pending=1, max_deliver=10`，并通过通知用户读取 stream/consumer 校验。
- 本次任务不新增或修改真实 provider 请求；真实 FCM/GeTui/JPush 凭据与目标设备仍 blocked（9.10）。

## 3. 重启与消费者恢复证据

- **NATS setup**：真实 `nats_p1_setup` 在已 provisioning 的 126 栈上重复运行；第二次仍更新现有 stream、保持 16 个 durable consumer/ack/retry/filter 配置，未重置为缺失；`nats_infrastructure_e2e` 随后以通知用户检查 stream/consumer/ACL 及越权拒绝。
- **worker 优雅重启**：`worker_ownership_e2e` 验证 SIGTERM 释放真实 Redis `syncwave:notification:owner:<shard>`、重启 worker 重新获取；`intent_processing_e2e` 在真实栈停/启 worker，保留 received/pending 状态并继续处理真实 intent/task。
- **worker 崩溃恢复**：`worker_ownership_e2e` 验证 SIGKILL 后 owner keys 在 TTL 内保留、新 worker 等待 TTL 才能接管且冲突不覆盖；`task_delivery_e2e` 验证被杀 worker 的 leased task 过期后记录 unknown attempt 并由新 worker 完成，达最大尝试的失败进入 DLQ/replay。
- **依赖就绪/fail-closed**：`startup_integration` 验证服务器在真实 PostgreSQL/NATS/Redis/schema/setup 可用时 ready，NATS、PostgreSQL、intent setup 或启用 provider 配置缺失时启动失败；`/health/ready` required checks 包含 `postgres`、`nats`、`notifications_schema`、`notifications_nats_setup`、`notifications_redis`。
- **边界**：本轮没有重启 NATS broker 并让已运行 worker 跨 broker 停机重连；真实环境验证覆盖的是 Notifications worker consumer/owner 的重启和恢复，以及真实 NATS setup 的幂等/持久 stream/consumer 配置。broker 停机操作步骤在 runbook 中给出，但不宣称未测试的 live reconnect 结果。

## 4. 配置/密钥与运维手册要点

- 模板明确区分：数据库 URL（runtime/migrator）、NATS health/notifications/setup 凭据、Notifications Redis URL、Identity/Collaboration/Realtime caller tokens、FCM/GeTui/JPush provider 凭据和 FCM credentials file/auth URL；占位符不可用作真实部署值。`SYNCWAVE_MESSAGE_SHARDS`、enabled provider 集合、server/worker `SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、owner TTL/heartbeat、task lease/timeout/backoff 的一致性和边界在 runbook 与配置代码中一致。
- 运维手册给出启动顺序（DB 迁移 → `nats_p1_setup` → 上游服务 → server → worker）、`/health/live` `/health/ready` 判读、worker 日志/owner 检查、`notifications-ops stats` 字段、SIGTERM/SIGKILL 重启、NATS/PG/Redis/上游依赖故障处置、provider 不可用/积压、DLQ 查询/replay/discard、迁移/备份/回滚和 secret 轮换流程；操作前需明确授权，不提供清库或 live 切换操作。
- secret 扫描覆盖 9.11 证据目录及本次更新的 runbook、契约/计划、README 和环境模板；结果见 [secret-scan.log](logs/secret-scan.log)。本地 worker 测试使用 `.env`/126 test env 的真实角色凭据，不写入文档或证据。

## 5. 共享工作树说明（非 9.11 范围失败）

- 在本轮验证期间，另一并发工作修改了 `syncwave-rust/services/realtime/src/push_redis.rs`（未跟踪文件，mtime 2026-12-19T03:25:23Z）。本任务未修改 `syncwave-realtime` 任何文件；该修改之后的 `cargo check --workspace --all-targets` 在该文件的 `LeaseRead for PushRedis::user_members` 闭包遇到 `implementation of FnOnce is not general enough` 编译错误，第一次 driver 在 Notifications 测试与 ops stats 已 PASS 后于 `workspace-check` 步骤失败（[workspace-check-concurrent-realtime-failure.log](logs/workspace-check-concurrent-realtime-failure.log)）。第二次尝试在 `build-service-bins` 编译 `syncwave-realtime` 时因同一外部错误提前失败（[build-service-bins.log](logs/build-service-bins.log)）。
- 因此本报告的任务范围结论来自 Notifications 范围测试和 [scoped-static-checks.log](logs/scoped-static-checks.log)，**不声称全 workspace 编译检查通过**。该失败文件由其他工作修改，按“不修改无关文件、不覆盖并发编辑”的约束未在本任务中回退或修复；需要在共享工作树收敛后重跑全仓检查，并纳入最终验收范围。
- 这一外部问题不涉及 9.11 的文档、环境模板或新的 Notifications 测试；本任务对其改动均已限定在 Notifications/evidence/文档范围。

## 6. 边界与后续

- 真实 FCM/GeTui/JPush 凭据、目标设备与真机结果仍按任务 9.10 blocked；9.11 不改变该结论，runbook 中的本地测试入口不能替代真实送达。
- 未修改 production 代码、schema、迁移、NATS setup 代码/ACL 或 provider 行为；任务 9.11 的产出是配置模板、运维手册、NATS setup 幂等测试和真实依赖验证。
- 全 workspace 的编译检查受 §5 并发文件影响未完成；最终独立验收、故障/性能矩阵（12.x）与真实供应商验收仍未执行。9.11 不替代 9.10、12.x 或最终独立验收。

## 7. 证据入口

- 文档：[Notifications 健康/运维手册](../../../../../../docs/engineering/openim-notifications-runbook.md)、[Notifications 契约](../../../../../../docs/engineering/openim-notifications-contract.md)、[通知验收计划](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)。
- 模板：[notifications.env.example](../../../../../../syncwave-rust/deploy/config/notifications.env.example)、[notifications.worker.env.example](../../../../../../syncwave-rust/deploy/config/notifications.worker.env.example)、[notifications.ops.env.example](../../../../../../syncwave-rust/deploy/config/notifications.ops.env.example)、[notifications.migrate.env.example](../../../../../../syncwave-rust/deploy/config/notifications.migrate.env.example)、[development.env.example](../../../../../../syncwave-rust/deploy/config/development.env.example)。
- 测试：[nats_setup_idempotency_e2e.rs](../../../../../../syncwave-rust/services/notifications/tests/nats_setup_idempotency_e2e.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/notifications/Cargo.toml)。
- 脚本：[start-isolated-notifications-operations-stack.sh](scripts/start-isolated-notifications-operations-stack.sh)、[stop-isolated-notifications-operations-stack.sh](scripts/stop-isolated-notifications-operations-stack.sh)、[build-cargo.sh](scripts/build-cargo.sh)、[run-cargo.sh](scripts/run-cargo.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[run-scoped-static-checks.sh](scripts/run-scoped-static-checks.sh)、[collect-ops-stats.sh](scripts/collect-ops-stats.sh)、[collect-final-runtime-state.sh](scripts/collect-final-runtime-state.sh)、[collect-final-cleanup-state.sh](scripts/collect-final-cleanup-state.sh)、[collect-openspec-progress.js](scripts/collect-openspec-progress.js)、[check-links.js](scripts/check-links.js)、[check-secrets.js](scripts/check-secrets.js)。
- 原始日志：[start-stack.log](logs/start-stack.log)、[notifications-unit.log](logs/notifications-unit.log)、[migration-contract.log](logs/migration-contract.log)、[startup-integration.log](logs/startup-integration.log)、[nats-infrastructure-e2e.log](logs/nats-infrastructure-e2e.log)、[nats-setup-idempotency-e2e.log](logs/nats-setup-idempotency-e2e.log)、[worker-ownership-e2e.log](logs/worker-ownership-e2e.log)、[intent-processing-e2e.log](logs/intent-processing-e2e.log)、[push-token-badge-e2e.log](logs/push-token-badge-e2e.log)、[task-delivery-e2e.log](logs/task-delivery-e2e.log)、[ops-stats.log](logs/ops-stats.log)、[validation-summary.log](logs/validation-summary.log)、[scoped-static-checks.log](logs/scoped-static-checks.log)、[workspace-check-concurrent-realtime-failure.log](logs/workspace-check-concurrent-realtime-failure.log)、[build-service-bins.log](logs/build-service-bins.log)、[final-validation-driver.log](logs/final-validation-driver.log)。
- 证据检查与 OpenSpec：[link-check.log](logs/link-check.log)、[secret-scan.log](logs/secret-scan.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[git-revision.log](logs/git-revision.log)、[final-cleanup-state.log](logs/final-cleanup-state.log)。

## 8. 结论

任务 9.11 在 Notifications 范围内完成真实依赖验证与运维收口：全新隔离 126 栈上 Notifications unit **34/34**、启动/就绪 **5/5**、NATS 基础设施 **1/1**、NATS setup 幂等 **1/1**、worker ownership **1/1**、9.5/9.6/9.8 真实 E2E 各 **1/1**，scoped 静态检查通过，OpenSpec **82/126**（task_id=91）。这覆盖 config/key 模板、NATS setup、健康/运维 runbook、触发消费者重启/恢复和依赖测试的 9.11 目标。真实 FCM/GeTui/JPush 凭据与真机结果仍按 9.10 **blocked**；全 workspace 编译检查因 §5 的并发无关 realtime 文件失败而未完成，需在共享工作树收敛后重跑，本结论不替代 12.x 或最终独立验收。
