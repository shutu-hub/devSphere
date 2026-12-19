# openim-im-parity Phase 10：Files 全量回归与房间头像/Sticker 来源/文件消息回归（任务 10.6）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 10.6。状态：**任务 10.6 已在当前最终 schema/数据上完成 Files 全量真实回归及当前 Collaboration 房间头像、Sticker 来源和文件消息回归**；本轮未新增生产 Rust 代码、迁移或运行时依赖。10.7 的 MinIO 故障/重启矩阵、8.2 剩余内容能力、8.6/8.18/7.7 消息删除/清除/物理销毁接口、性能/并发档与最终独立验收仍未完成，不能被本轮通过项抵消。未提交/推送/归档/部署；未重启或切换 live。

关联：[对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[消息主链验收计划](../../../../../../docs/engineering/openim-message-pipeline-acceptance-plan.md)、[Files 服务说明](../../../../../../syncwave-rust/services/files/README.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮范围

- **不新增生产逻辑**：任务 10.6 是回归验证任务。本轮未修改 Rust 生产代码、测试代码、数据库迁移、NATS 配置、身份/文件/消息协议或运行时依赖。新增/修改的是可复现的隔离回归环境脚本、证据日志和文档。
- **全新隔离测试数据**：新建 PostgreSQL 17.11 容器和全新 `syncwave_files`/`syncwave_collaboration` 数据库；运行当前 Files 3 个迁移和 Collaboration 11 个迁移；初始 Files 文件行=0、引用=0、Collaboration pending outbox=0。新建专用 NATS 2.11.17 容器/卷并从空流创建全部项目 stream 和消费者（16 shard × seq/push/persist = 48 个 message consumers，文件 reference consumer/DLQ）。
- **为什么重建数据**：任务 10.2-10.5 的共享隔离库存在旧测试行，零宽限 GC/对账/NATS worker 测试会扫描这些无关行；10.6 需要验证“当前最终 schema/数据”，因此用完整迁移后的空库、空流和当前二进制重新运行，而不是依赖历史数据。
- **Files 全量回归**：`cargo test -p syncwave-files --features integration --locked -- --test-threads=1` 覆盖 Files unit 与全部 13 个 integration test target。
- **当前 Collaboration 回归**：选取不依赖旧同步消息写入假设的当前房间头像/Files verify 用例、跨服务 object-grant 用例，以及由真实 worker 驱动、显式运行的 Outbox E2E：文件消息引用与房间头像、Sticker 来源收藏与撤回/scope。另保留 [任务 10.5 E2E](../20261218-message-attachments/REPORT.md) 作为当前文件消息读穿/确认/释放链路的真实并发证据。

## 2. 环境

- 隔离网络 `syncwave-jw-isolated`。真实 MinIO `RELEASE.2025-07-23T15-54-02Z`、Redis 7.4.11 ACL、真实 `identity-server` 复用既有隔离任务容器（Identity 的旧隔离库只用于真实注册/登录，不承载 Files/Collaboration 业务事实）。
- 全新 PostgreSQL 17.11 容器 `syncwave-jw-regression-106-postgres`：runtime/migrator 角色、fixture admin、当前 Files/Collaboration 迁移；`files_migrations=3`、`collaboration_migrations=11`，初始文件/引用/pending outbox 均为 0（见 [start-files-regression-stack.log](logs/start-files-regression-stack.log) 与 [start-collaboration-e2e-stack.log](logs/start-collaboration-e2e-stack.log)）。
- 全新 NATS 2.11.17 容器/卷 `syncwave-jw-regression-106-nats`，空流启动后由真实 `nats_p1_setup` 重建项目 stream、Files durable consumer 与 48 个消息 shard consumer。
- 当前 Files server（sha256 `49dc15c54abbd6cac990a2fb8fd9a2a8244df77845df3f390cc3c2871697dee1`）与真实 Collaboration in-process router；当前 `collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-outbox`、`files-worker` 二进制作为真实 worker 进程运行。环境汇总见 [environment.log](logs/environment.log)，版本/二进制哈希与 DB 计数见 [environment-posttest.log](logs/environment-posttest.log)。
- 四个真实 worker 由 [start-regression-workers.sh](scripts/start-regression-workers.sh) 启动并等待各自 `*_worker_started` / `outbox_started` / `files_worker_started` 日志，再由 [stop-regression-workers.sh](scripts/stop-regression-workers.sh) 移除；worker 日志见 `logs/worker-*.log`。
- live `syncwave-s1-*` 全部保持历史 `Exited (255)`；并行 `social-it-*`/`syncwave-social-it-*` 栈未被本任务触碰。验证后 base、回归及 worker 容器均已停止/移除；未清 live/生产数据。

## 3. 真实验证结果

| 验证 | 命令/结果 | 日志 |
|---|---|---|
| Files unit | `cargo test -p syncwave-files --lib --locked`：**30 passed / 0 failed** | [cargo-unit-files.log](logs/cargo-unit-files.log) |
| Files 全量 integration（在空 Files DB + 空 NATS 上） | `cargo test -p syncwave-files --features integration --locked -- --test-threads=1`：**integration 32 passed / 0 failed**，各 target：gc_worker 4、message_attachment_reservation 1、migration_contract 3、nats_events 3、object_api_http 1、object_authorization_http 1、object_authorization 2、object_upload 7、reference_lifecycle 2、schema_contract 1、session_cleanup 2、sticker_favorites 3、upload_download 2；unit 30 同时通过 | [cargo-files-regression.log](logs/cargo-files-regression.log) |
| Collaboration unit | `cargo test -p syncwave-collaboration --lib --locked`：**54 passed / 0 failed** | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| Collaboration 当前房间头像/Files verify | `--test files_integration avatar`：**2 passed / 0 failed / 5 filtered**（群创建头像与扩展资料策略；房间头像设置/替换/清空、grant 与真实 Files verify） | [cargo-collaboration-avatar.log](logs/cargo-collaboration-avatar.log) |
| 跨服务对象授权/成员与撤回拒绝 | `--test object_grant_integration`：**1 passed / 0 failed**（真实 file-grants、Files access-url/redirect，成员移除/撤回后拒绝） | [cargo-collaboration-object-grant.log](logs/cargo-collaboration-object-grant.log) |
| 真实 worker 文件消息/房间头像/scope E2E（显式 `--ignored`） | `--test outbox_files_e2e -- --ignored`：**1 passed / 0 failed**（消息引用确认/撤回、头像 confirm/replace/clear、解散 scope；真实 msgtransfer/msgpersist/outbox/Files worker） | [cargo-collaboration-outbox-files-e2e.log](logs/cargo-collaboration-outbox-files-e2e.log) |
| 真实 worker Sticker 来源 E2E（显式 `--ignored`） | `--test favorites_outbox_e2e -- --ignored`：**1 passed / 0 failed**（来源 Sticker 消息→收藏 user outbox→Files worker 确认/取消/重加/来源撤回/scope 保留） | [cargo-collaboration-favorites-e2e.log](logs/cargo-collaboration-favorites-e2e.log) |
| 静态检查 | `cargo check --workspace --locked` exit 0；Files/Collaboration scoped `fmt --check` exit 0；Files clippy exit 0 无警告；Collaboration 回归 target clippy exit 0（既有 lib 19 个警告，与本任务无关） | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-files.log](logs/cargo-clippy-files.log)、[cargo-clippy-collaboration-regression.log](logs/cargo-clippy-collaboration-regression.log) |
| 当前 worker 证据 | 四个 worker 均真实启动；outbox 日志显示真实 batch；Files worker 日志显示 `files_reference_event_applied`（confirmed/released）与 `files_scope_event_applied`；测试后 pending outbox=0、published=32，消息=4、房间=6 | [worker-msgtransfer.log](logs/worker-msgtransfer.log)、[worker-msgpersist.log](logs/worker-msgpersist.log)、[worker-outbox.log](logs/worker-outbox.log)、[worker-files-worker.log](logs/worker-files-worker.log)、[environment-posttest.log](logs/environment-posttest.log) |
| OpenSpec 校验与进度 | 实施后 strict validate 两个 change；进度见 [openspec-progress.log](logs/openspec-progress.log) | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| 证据一致性与秘密扫描 | 见 [files-regression-evidence-check.log](logs/files-regression-evidence-check.log) / [secret-scan.log](logs/secret-scan.log) | 同左 |
| Markdown 链接、构建与清单 | [links-check.log](logs/links-check.log)、[cargo-build-workspace-bins.log](logs/cargo-build-workspace-bins.log)、[cargo-build-nats-setup.log](logs/cargo-build-nats-setup.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 同左 |

**关键观察**：

- Files 全量 integration 在全新空 Files DB 上通过，之前 10.3/10.4 报告中“共享隔离库里既有大量 eligible 行、GC worker 用例失败、reference/NATS worker 用例未跑”的障碍已由 10.6 的干净数据库/空 NATS 环境消除；本轮没有放宽断言。
- 真实 worker E2E 测试日志中，`outbox_batch` 处理数累计到 32 个 published 事件；Files worker 逐条应用 `file.reference.confirmed`/`file.reference.released` 与 `file.scope.released`，与测试中对 Files 引用的断言一致。
- 当前最终 Files 全量 suite 中的 NATS 事件/ACL/DLQ、零宽限 GC 与孤儿清理、Files verify/引用对账、Sticker 收藏与头像/文件消息路径都在真实 PostgreSQL/Redis/NATS/MinIO/Identity 上执行，无 mock。

## 4. 旧同步测试的边界（必须披露）

- `services/collaboration/tests/files_integration.rs` 与 `stickers_integration.rs` 中仍有部分用例断言已退役的同步消息行为（例如发送 ACK 立即带 `room_seq`、返回后立即从 PostgreSQL `messages` 读取新行、依赖没有异步 msgtransfer/msgpersist 才能成立的消息计数）。当前消息主链要求接受 ACK 不暴露 `room_seq`、消息由 `collaboration-msgtransfer`/`collaboration-msgpersist` 异步持久化；[消息主链验收计划](../../../../../../docs/engineering/openim-message-pipeline-acceptance-plan.md) 已明确记录这些旧测试不得作为当前异步/v5 规格通过证据，必须显式改写而不是删除求绿。
- 因此本轮 **没有** 把这两个旧文件的完整运行结果当作当前最终能力通过证据；本轮从 `files_integration` 选取不依赖同步消息写入的当前房间头像/Files verify 用例 2/2，并通过当前真实 worker E2E（`outbox_files_e2e`、`favorites_outbox_e2e`）、`object_grant_integration`、Files 全量 suite 和任务 10.5 文件消息 E2E覆盖文件消息、房间头像、Sticker 来源和 Files verify。
- 这些旧同步测试仍未改写，属于既有的测试债务，不计入本轮回归通过分母；不能把它们的历史失败解释为当前能力回退，也不能用本轮通过项掩盖其仍未改写。后续若要求完整异步化旧套件，应单独执行并更新该计划/证据。

## 5. 限制与未完成

- **未执行 10.7**：MinIO 故障/重启、取消、过期清理与访问控制故障矩阵仍待 10.7；不是本轮通过声明的一部分。10.6 的 GC/session cleanup/NATS fail/retry 测试覆盖的是正常服务语义，不是 MinIO 故障矩阵。
- **未执行完整性能/并发/ EXPLAIN 矩阵**：每端点 20 次真实调用、1/5/10 并发、P50/P95/P99、资源/锁/连接/EXPLAIN 与最终独立验收均未执行。
- **未实现**：8.2 的剩余消息内容类型与 voice/video 媒体专用校验、8.6/8.18/7.7 消息删除/清除/物理删除/销毁 API、客户端附件/媒体 UI；消息用户删除/销毁后的 Files 拒绝场景仍未验证。
- **worker E2E 配置边界**：event 驱动的 worker E2E 中 Files worker 的 Collaboration/Social verify URL 使用未调用的占位配置（reconcile horizon 7 天，无 Social 引用）；该 E2E 验证 files worker 的事件消费与 Files 引用/scope 效果。真实 Files verify 由当前 Collaboration 房间头像测试、Files reference lifecycle/NATS 测试与 10.5 分阶段管线覆盖。
- **测试数据与测试桶**：新回归 DB 在测试后保留隔离 test rows（files=15、refs=3、unconfirmed=1、rooms=6、messages=4、outbox pending=0）；这不是用户数据。Files integration 使用既有隔离 `syncwave-files-test` bucket，零宽限 orphan/GC 测试可能清理只有其它隔离测试库行对应的旧测试对象；不涉及 live/用户对象。
- **无生产变更**：本轮没有修复/新增生产代码，因此“当前最终能力无回退”依据是上述真实测试全部通过；任务 10.5 的完整 [REPORT](../20261218-message-attachments/REPORT.md) 仍是 voice/video 文件附件与预持久化保护的直接证据。

## 6. 主要文件与复现入口

- 环境/复现脚本：[start-isolated-files-regression-stack.sh](scripts/start-isolated-files-regression-stack.sh)、[stop-isolated-files-regression-stack.sh](scripts/stop-isolated-files-regression-stack.sh)、[run-cargo-files-regression.sh](scripts/run-cargo-files-regression.sh)、[run-cargo-collaboration-regression.sh](scripts/run-cargo-collaboration-regression.sh)、[start-regression-workers.sh](scripts/start-regression-workers.sh)、[stop-regression-workers.sh](scripts/stop-regression-workers.sh)、[probe-environment.sh](scripts/probe-environment.sh)
- 日志目录：[logs/](logs/) 包含原始命令/退出码、版本/DB 状态、worker 日志、OpenSpec、安全扫描、链接检查和证据检查器输出。
- 代码入口：[Files service](../../../../../../syncwave-rust/services/files/src/service.rs)、[Files worker](../../../../../../syncwave-rust/services/files/src/worker.rs)、[Collaboration message/file paths](../../../../../../syncwave-rust/services/collaboration/src)、相关 [Files integration tests](../../../../../../syncwave-rust/services/files/tests) 与 [Collaboration regression tests](../../../../../../syncwave-rust/services/collaboration/tests)。
- 同步更新的 OpenSpec/文档：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[Files README](../../../../../../syncwave-rust/services/files/README.md)、[Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。
