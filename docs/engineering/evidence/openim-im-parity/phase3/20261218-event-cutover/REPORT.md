# openim-im-parity Phase 3：内部消息事件格式切换与本地切换演练（任务 3.7）

日期：2026-12-18（Asia/Shanghai；原始日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.7。状态：**任务 3.7 源码实现与隔离真实 NATS 的本地切换演练完成**。本报告不构成 live 切换、最终独立验收或生产部署声明。

## 1. 本轮实现

- [message_pipeline.rs](../../../../../../syncwave-rust/services/collaboration/src/message_pipeline.rs)：
  - 固定 `MESSAGE_SCHEMA_VERSION_V1=1`、`MESSAGE_SCHEMA_VERSION=2`；`supported_message_schema_version` 只接受 1/2。
  - 现有 `message_accept` 接受生产者、`message_transfer` 的 `message.created`/`message.ephemeral` 生产者、以及 [service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs) 的 `message.updated`（撤回）生产者继续使用该版本常量，因此新事件输出 schema 2；未知 schema 不降级。
- [message_transfer.rs](../../../../../../syncwave-rust/services/collaboration/src/message_transfer.rs) 与 [message_persist.rs](../../../../../../syncwave-rust/services/collaboration/src/message_persist.rs)：`decode_accepted`/`decode_created` 改为接受 v1 或 v2；版本错误继续进入既有 DLQ 和错误码路径。
- Realtime：[shard.rs](../../../../../../syncwave-rust/services/realtime/src/shard.rs) 增加同样的 v1/v2 常量与检查；[push.rs](../../../../../../syncwave-rust/services/realtime/src/push.rs) 的 `parse_push_event` 接受 v1/v2，仍拒绝其他版本。Realtime 不共享 Collaboration crate 的分片/版本定义，因此保留原有的两端同步测试约束。
- 新增 [message_event_cutover_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_event_cutover_integration.rs) 并在 [Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml) 注册 `integration` 测试入口。测试是 `#[ignore]`，启动自己的真实 `nats-server` 子进程（使用仓库 `deploy/compose/nats.conf` 的账户/ACL，只改写临时端口与 JetStream store），使用真实 PostgreSQL/Redis 和真实 `message_transfer::run()`/`message_persist::run()`，覆盖 v1 积压、broker 停止/重启、未确认重投、v2 切换事件与数据对账。测试 consumer/owner 清理只作用于测试专用 shard 16；live worker 的 0..15 分片没有触碰。
- [push_ephemeral_gateway_e2e.rs](../../../../../../syncwave-rust/services/realtime/tests/push_ephemeral_gateway_e2e.rs)：3.5 的真实双 Gateway E2E 注入事件改为当前生产者 schema 2，并加上 schema 2 断言；v1 解码仍由 push 单元测试覆盖。
- 文档：新增 [内部消息事件切换契约](../../../../openim-message-event-cutover-contract.md)；更新 [消息分发契约](../../../../openim-message-dispatch-contract.md)、[消息持久化契约](../../../../openim-message-persist-contract.md)、[Realtime Push 契约](../../../../openim-realtime-ephemeral-push-contract.md)、[指纹 v2 契约](../../../../openim-message-fingerprint-v2-contract.md)、[Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、[Realtime README](../../../../../../syncwave-rust/services/realtime/README.md)、[程序协调文档](../../../../../../docs/refactor/openim-im-parity-program.md) 和 [证据索引](../../README.md)。
- 本轮无数据库迁移，无新增依赖，未修改 NATS 流/consumer 拓扑或权限，未重启/切换 live 服务，未重启 live NATS；完整规格/设计更新留给任务 3.8，完整 v5/HTTP 端到端留给任务 3.9。

## 2. 验证

环境：WSL Ubuntu-22.04 内 Docker；固定 Rust 镜像为 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`。PostgreSQL、Redis、Identity、Collaboration、NATS live 依赖均可用；本轮没有对这些 live 容器执行重启。

本地切换演练的 NATS 是真实 `nats-server: v2.11.17` 二进制（从 live NATS 容器复制二进制到测试容器，未停止/重启 live NATS 进程），在测试容器内以临时端口 44509 和临时 JetStream store 启动。测试验证 shard 16（配置 18 个 shard，live workers 为 0..15），使用真实 PostgreSQL/Redis 和测试进程内的真实 worker。NATS setup 凭据只用于创建 stream/consumer 与不确认预取；worker 使用各自 message-seq/message-persist 凭据，`to_push` 检查用 fixture 凭据 ACK。

环境文件顺序（凭据值不写入报告或日志）：

- 本地切换演练：`.env`、`p1-tests.local.env`、`nats-setup.local.env`、`message-seq.local.env`、`message-persist.local.env`、`collaboration.local.env`。
- 3.4 dispatch 回归：`.env`、`p1-tests.local.env`、`nats-setup.local.env`、`message-seq.local.env`、`message-push.local.env`、`message-persist.local.env`、`collaboration.local.env`。
- 3.6 persist 回归：`.env`、`p1-tests.local.env`、`nats-setup.local.env`、`message-seq.local.env`、`files.tests.local.env`、`collaboration.local.env`、`message-persist.local.env`。
- Realtime Gateway E2E 复跑：`.env`、`nats-setup.local.env`、`collaboration.local.env`、`message-push.local.env`、`realtime.local.env`。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-collaboration --lib --locked` | **53/53** 通过；退出码 0；0.00s | [collaboration-unit-tests.log](logs/collaboration-unit-tests.log) |
| `cargo test -p syncwave-realtime --lib --locked` | **76/76** 通过；退出码 0；0.11s | [realtime-unit-tests.log](logs/realtime-unit-tests.log) |
| 新增 `message_event_cutover_integration`（`--ignored`） | **1/1** 通过；退出码 0；4.57s；真实隔离 NATS broker stop/restart | [message-event-cutover-integration.log](logs/message-event-cutover-integration.log) |
| 任务 3.4 `message_dispatch_integration` 回归 | **1/1** 通过；退出码 0；9.90s | [regression-message-dispatch.log](logs/regression-message-dispatch.log) |
| 任务 3.6 `message_persist_integration` 回归 | **1/1** 通过；退出码 0；12.71s | [regression-message-persist.log](logs/regression-message-persist.log) |
| Realtime Gateway E2E（schema 2 输入复跑） | **1/1** 通过；退出码 0；14.21s；真实双 Gateway/真实依赖 | [realtime-push-v2-e2e.log](logs/realtime-push-v2-e2e.log) |
| Collaboration clippy（lib，沿用既有 allow 列表） | 通过；退出码 0 | [clippy-collaboration-lib-with-existing-allows.log](logs/clippy-collaboration-lib-with-existing-allows.log) |
| Collaboration clippy（新增切换测试，沿用既有 allow 列表） | 通过；退出码 0 | [clippy-collaboration-cutover-test.log](logs/clippy-collaboration-cutover-test.log) |
| Collaboration clippy strict（lib） | 失败（退出码 101）：**16 个既有** lint 错误，类别仍为 `too_many_arguments`/`question_mark`/`never_loop`/`needless_borrows_for_generic_args`；本轮未新增 | [clippy-collaboration-strict-existing.log](logs/clippy-collaboration-strict-existing.log) |
| Realtime clippy（lib 与 E2E 测试） | 通过；退出码 0 | [clippy-realtime-lib.log](logs/clippy-realtime-lib.log)、[clippy-realtime-e2e.log](logs/clippy-realtime-e2e.log) |
| `cargo check --workspace --locked` | 通过；退出码 0 | [workspace-check.log](logs/workspace-check.log) |
| `cargo fmt --all -- --check` | 通过；退出码 0 | [rustfmt-check.log](logs/rustfmt-check.log) |
| `openspec validate openim-im-parity --strict` 与 apply 进度 | 通过；退出码 0；进度 **16/126**（剩余 110，state=ready）；任务 3.7 已勾选 | [openspec-validate.log](logs/openspec-validate.log)、[apply JSON](logs/openspec-instructions-apply.json)、[进度摘要](logs/openspec-progress.log) |
| Markdown 相对链接检查（含本轮契约、证据与两个服务 README） | 通过；**440/440** 条相对链接存在，检查 **38** 个 Markdown 文档；退出码 0 | [links-check.log](logs/links-check.log)（脚本：[check-links.js](logs/check-links.js)） |

### 2.1 隔离真实 NATS 切换演练的具体结果

- 真实 `nats-server: v2.11.17` 启动后，测试创建生产同名四个 WorkQueue 流和 shard 16 的 durable consumer。测试在同一真实 PostgreSQL/Redis 中写入四个 active 房间和成员，初始化 Redis 房间序号，并为旧 `message.created` 预置 prepare。
- 切换前发布两个 `message.accepted` v1 信封：一个带完整 metadata/`request_fingerprint_version=2`，一个缺少 metadata/client_flags/request_fingerprint_version 并按旧默认 metadata/指纹 v1 兼容；另向 `to_persist` 发布一个旧 transfer 的 v1 `message.created`。两个 accepted 事件先被真实 consumer 无 ACK 取走，确认首次 `delivered=1`。
- 真实停止并重启隔离 NATS 进程，使用同一配置和 JetStream store；重连后同一 durable consumer 再次取得两个 accepted 事件，确认 `delivered>=2`。这次重启只作用于测试进程启动的 NATS，不是 live NATS。
- 重启后启动真实 `message_transfer::run()` 和 `message_persist::run()`，日志显示 `message_seq_worker_started`/`message_persist_worker_started`，范围 `shard_start=16, shard_end=17, shards=18`。它们消费旧 v1 积压，并发布 v2 的 created 输出。
- 新消费者运行后，再发布一个 v2 `message.accepted`；`to_push` 检查 3 条 `message.created` 输出全部为 `schema_version=2`，且 3 条消息 ID 与 accepted 输入对应。
- PostgreSQL 对账（4 条测试消息）：
  - v1 完整 accepted：`room_seq=1`、`version=1`、`request_fingerprint_version=2`、`sender_platform=test`；
  - v1 缺 metadata accepted：`room_seq=1`、`request_fingerprint_version=1`、`sender_platform=unknown`；
  - v1 created 旧积压：`room_seq=1`、`request_fingerprint_version=2`；
  - v2 accepted：`room_seq=1`、`version=1`、`request_fingerprint_version=2`。
  每个房间只有 1 条消息，每个消息只有一条 `(message_version=1, operation=upsert)` 搜索任务、一条 `room_events(message.created)`，房间 `last_seq=1`；Redis 房间序号均为 1。
- 结束时四个流（`to_redis`、`to_push`、`to_persist`、DLQ）均无残留消息；shard owner 键释放；测试自身删除其房间、成员、消息、搜索任务和 `room_events`，并删除 Redis 序号键。额外回查显示 `cutover-room-%` 房间数为 0、两个测试阶段 owner 键不存在。
- 测试输出汇总：`message event cutover real test: nats_broker_restarts=1, v1_accepted=2, v2_accepted=1, v1_created_backlog=1, persisted=4, to_push_v2=3, dlq=0, brokers=nats-server: v2.11.17`。

### 2.2 Realtime Gateway E2E

- 原任务 3.5 的真实双 Gateway E2E 在本轮将注入的 `message.created`/`message.ephemeral` 内部事件改为 schema 2 后重跑通过；真实 Identity、Collaboration、Redis、NATS、PostgreSQL 和两个真实 `realtime-gateway` 子进程均进入该次运行。日志中的输出字符串仍沿用原测试标识 `task 3.5 real E2E passed`，但日志头标记了 `schema_version=2`，测试代码中的事件 builder 也使用 `TEST_MESSAGE_SCHEMA_VERSION=2`。
- 该次运行使用测试专用 shard（日志显示 shard 836、consumer `message-push-836`，不在 live 0..15 范围），验证 v2 输入下 Typing/仅在线 ephemeral、持久 created 和成员过滤的 v5 帧路径；具体字段级断言见 [realtime-push-v2-e2e.log](logs/realtime-push-v2-e2e.log)。v1 事件兼容由本任务新增的 push 单元测试和本地流水线演练覆盖。

### 2.3 数据清理与回归影响

- 任务 3.7 自身切换测试的成功运行清理了自己的 4 个测试房间/消息/搜索任务/房间事件/成员和 4 个 Redis 序号键；调试阶段的一次失败迭代留下的 4 个测试房间（名称前缀 `cutover-room-`）、4 条消息/任务/事件/成员与 4 个 Redis 序号键也已在最终运行前删除；该失败迭代不涉及 Files 引用。
- 重新运行的 3.4/3.6 回归按各自既有测试语义保留或清理它们自己的 fixture（3.6 会保留其 Identity/Files/Collaboration 测试数据与 live outbox/Files 引用）；本轮没有手工删除这些跨服务测试数据。
- Realtime E2E 复跑按 3.5 既有测试语义保留其 3 个真实 Identity 测试用户、群房间和好友关系；本轮没有手工删除。
- 3.6 的旧测试文件和本轮运行都经过真实身份、文件与连接服务路径；本次回归通过说明双版本解码没有破坏 3.4 的分发与 3.6 的持久化边界。3.3 的 metadata 集成测试会从当前源码 producer 向 live 旧消费者投递 schema 2；在 live 切换前它不能通过，因此本轮不重跑，将在统一 v5/消息切换窗口重新验证。

## 3. 未完成/限制

- **live 切换未执行**：本轮没有升级/重启 `collaboration-server`、`collaboration-msgtransfer`、`collaboration-msgpersist`、`realtime-push` 或其他 live 容器，也没有重启 live NATS；当前 live 服务版本与 schema 状态不能由本报告推断为已切换。完整 v5 客户端/Gateway 前置、`/v1/sync` v5 和 live 端到端仍属于任务 2.3/2.6/2.8/3.9。
- **生产式演练的接受边界**：本地演练在真实 JetStream 的 `message.accepted` 事件边界注入 v1/v2 事件，并运行真实 transfer/persist worker；没有通过真实 HTTP 发送入口创建测试用户/房间或重跑完整 HTTP 接受→WebSocket/Gateway→PG 链路。接受/撤回生产者的版本使用通过统一常量与源码路径检查，完整客户端/服务端端到端由 3.9 验收。
- **`message.updated` 与其他 producer 的真实路径**：Realtime 单元测试覆盖 v2 `message.created`/`message.updated`/`message.ephemeral` 解码；Realtime E2E 覆盖 v2 created/ephemeral；本轮没有专门启动 HTTP 撤回并核对 v2 updated 的真实端到端测试。
- **NATS 故障范围**：演练是隔离单节点真实 NATS 的受控进程停止/重启（SIGTERM 后重新启动相同 store），不是断电式崩溃、集群故障转移或 live NATS 重启；这些属于后续故障验收范围（任务 12.3）。没有跨节点确认全部 live stream 的真实切换。
- **规格与最终验收**：任务 3.8 要更新 `im-openim-message-pipeline` 的旧规格/设计和验收断言；本轮不声称该旧 change 的规格已更新。任务 3.9 的真实全链路矩阵/性能基线尚未执行。独立验收、提交、推送、归档和生产部署均未执行。
- **既有 clippy 债**：Collaboration lib strict clippy 仍有 16 个既有 lint 错误（与 3.4/3.6 记录一致），新增测试目标使用同一既有 allow 列表通过，本轮不把该技术债计为任务 3.7 的完成项。

## 4. 结论

任务 3.7 的规定范围——内部消息事件的 schema 2 生产者切换、v1/v2 双版本解码、未知版本 fail-closed、生产式本地切换演练与数据对账——已实现并在真实 PostgreSQL/Redis、真实隔离 NATS 和真实 worker 上自测通过。当前不构成 live 切换、完整 v5 客户端或最终 IM 验收的完成声明；下一相接任务为 3.8、3.9 以及统一 v5/live 切换。

本轮源码、测试、契约、文档、脚本和日志的 SHA-256 清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。
