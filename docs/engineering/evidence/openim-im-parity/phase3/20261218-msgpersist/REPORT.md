# openim-im-parity Phase 3：消息持久化阶段（任务 3.6）

日期：2026-12-18（Asia/Shanghai；原始日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.6。状态：**任务 3.6 实现与本轮真实依赖自测完成**。本报告不构成 live 切换、最终独立验收或生产部署声明。

## 1. 本轮实现

- [message_persist.rs](../../../../../../syncwave-rust/services/collaboration/src/message_persist.rs)：
  - `message.created` 的 server Options 在进入 PostgreSQL 事务前再次校验 `is_history`/`is_persistent`；非历史/非持久 Options 即使错误地发布到 `to_persist`，也以 `invalid_metadata` 进入持久 DLQ，不产生任何数据库行。
  - 在消息、房间摘要、`room_events`、发送者已读和文件引用 Outbox 的同一本地事务中插入 `message_search_tasks(message_id, message_version, operation='upsert')`，以 `(message_id, message_version, operation)` 主键 `ON CONFLICT DO NOTHING` 保持幂等。该任务行是任务 8.8 搜索投影/worker 的持久输入；本阶段不执行搜索投影。
  - 保留既有的 metadata/Options/请求指纹落库、房间摘要（`last_seq`/`last_change_seq`/`last_activity_at`）、房间事件、发送者 `last_read_seq`、active/non-active 房间的文件引用 Outbox，以及不写旧 `message.created`/`message.updated` Outbox 的规则。
  - 更新 worker 模块说明，明确搜索任务意图与事务边界。事务内仍不进行任何外部网络调用。
- 新增真实集成测试 [message_persist_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_persist_integration.rs)，并在 [Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml) 增加 `integration` feature 测试入口。测试在测试专用 shard 16/17（配置 18 个 shard；生产 worker 消费 0..15）启动生产 `message_persist::run()`，使用真实 PostgreSQL、Redis、NATS JetStream、Identity、Files、真实 Collaboration 解散端点和 live outbox/Files worker。
- 本轮无数据库迁移，未修改 Identity/Files 服务、NATS 流或消费者权限、live 服务容器。没有重启或切换 live `collaboration-msgpersist`；验证的是测试进程中的新版本 worker。
- 文档：新增 [消息持久化阶段契约](../../../../openim-message-persist-contract.md)；更新 [Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、[程序协调文档](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../README.md)、[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.6，以及 [任务 3.4 分发契约](../../../../openim-message-dispatch-contract.md) 中仍指向 3.6 的文件类仅在线消息边界说明（改为后续 8.1/8.2/10.5）。
- 本轮对触及的 Rust 文件执行了 rustfmt；`message_persist.rs` 中有既有的 rustfmt 差异随本次格式化一并消除，不改变运行时逻辑。

## 2. 验证

环境：WSL Ubuntu-22.04 内 Docker；固定 Rust 镜像是 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`。真实依赖为当前 live Identity、Files、Collaboration、PostgreSQL、Redis、NATS JetStream，以及正在运行的 outbox/Files worker。测试使用测试专用 NATS shard 16/17，测试 worker 启动日志为 `shard_start=16 shard_end=18 shards=18`；live worker 的 0..15 分片未进入测试。测试输入是直接发布到 `to_persist` 的真实内部事件（由真实 metadata/请求指纹代码构造），不是 mock；从接受、`to_redis` 到分发的完整链路由任务 3.3/3.4 的既有证据覆盖。

测试环境文件顺序（键值来自本地 env 文件，不写入本报告或日志）：`.env`、`p1-tests.local.env`、`nats-setup.local.env`、`message-seq.local.env`、`files.tests.local.env`、`collaboration.local.env`、`message-persist.local.env`；最后一个文件提供 worker 使用的 Collaboration PostgreSQL、Redis 和 persist NATS 凭据。setup NATS 用户只负责 consumer 创建/删除和测试 shard purge；由于该用户没有 `$JS.ACK.>` 权限，测试消费和 ACK 使用 fixture 凭据。测试 consumer 使用显式 ACK、`ack_wait=2s`、`max_ack_pending=2` 来观察真实 JetStream 重投；生产 durable consumer 配置未修改。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-collaboration --lib --locked` | **53/53** 通过；退出码 0；0.01s | [unit-tests.log](logs/unit-tests.log) |
| `cargo test -p syncwave-collaboration --features integration --test message_persist_integration --locked -- --test-threads=1 --nocapture` | **1/1** 通过；真实 worker/PG/Redis/NATS/Identity/Files/live worker；退出码 0；12.83s | [message-persist-integration.log](logs/message-persist-integration.log) |
| 任务 3.4 分发回归 `message_dispatch_integration` | **1/1** 通过；退出码 0；9.90s | [regression-message-dispatch.log](logs/regression-message-dispatch.log) |
| 任务 3.3 metadata 集成回归 `message_metadata_integration` | **4/4** 通过；退出码 0；26.28s | [regression-message-metadata.log](logs/regression-message-metadata.log) |
| `cargo clippy -p syncwave-collaboration --lib --locked -- -D warnings -A clippy::too_many_arguments -A clippy::question_mark -A clippy::never_loop -A clippy::needless_borrows_for_generic_args` | 通过；退出码 0（沿用任务 3.4 的既有 lint allow 列表） | [clippy-lib-with-existing-allows.log](logs/clippy-lib-with-existing-allows.log) |
| `cargo clippy -p syncwave-collaboration --features integration --test message_persist_integration --locked -- -D warnings`（同上既有 lint allow） | 通过；退出码 0 | [clippy-integration-test.log](logs/clippy-integration-test.log) |
| `cargo clippy -p syncwave-collaboration --lib --locked -- -D warnings` | 失败（退出码 101）：16 个既有 lib lint 错误，类别为 `too_many_arguments`/`question_mark`/`never_loop`/`needless_borrows_for_generic_args`；本轮未新增错误类别 | [clippy-strict-existing.log](logs/clippy-strict-existing.log) |
| `cargo check --workspace --locked` | 通过；退出码 0 | [workspace-check.log](logs/workspace-check.log) |
| `rustfmt --edition 2021 --check`（本轮两个 Rust 文件） | 通过；退出码 0 | [rustfmt-check.log](logs/rustfmt-check.log) |
| `openspec validate openim-im-parity --strict` 与 apply 进度 | 通过；退出码 0；进度 **15/126**（剩余 111，state=ready）；任务 3.6 已勾选 | [openspec-validate.log](logs/openspec-validate.log)、[apply 指令 JSON](logs/openspec-instructions-apply.json)、[进度摘要](logs/openspec-progress.log) |
| Markdown 相对链接检查（35 个相关文档范围） | **通过**；368/368 条相对链接存在；35 个 Markdown 文档；脚本退出码 0 | [links-check.log](logs/links-check.log)（脚本：[check-links.js](logs/check-links.js)） |

真实持久化测试的具体结果（同一次成功运行）：

- 真实启动 `message_persist::run()`，日志显示 `message_persist_worker_started`；结束时断言测试 durable consumer（`message-persist-16/17` 与测试 DLQ consumer）删除、shard owner 键释放。测试开始仅对私有 shard 16/17 执行 WorkQueue 残留输入/DLQ purge 和 consumer drain，输出均为 0，不影响 live shard 0..15。
- 真实 JetStream 重投：测试 consumer 先无确认取得一个 `message.created`，确认首次 delivery=1；等待 `ack_wait` 后从真实 broker 观察到 delivery≥2，再由已启动的 worker 持久化；最后 `messages`、`message_search_tasks`、`room_events` 各只有一份，房间 `last_seq=1`。
- 正常文本消息的全部扩展 metadata/Options、请求指纹、发送者 `last_read_seq`、房间摘要和 `room_events` 均落库；缺少整个 metadata 字段的旧内部 `message.created` 按旧默认 metadata 兼容持久化。
- 幂等重投：同一正常消息和 active 图片消息分别用新的 `Nats-Msg-Id` 重放，worker 返回 Duplicate 并 ACK，不新增消息、搜索任务、房间事件或文件引用 Outbox。
- 约束冲突：同一消息 ID 异内容、同一 client key 异消息 ID、同一房间序号异消息 ID、缺失房间分别产生 `message_identity_conflict`、`client_msg_id_conflict`、`room_seq_conflict`、`room_missing` 的持久 DLQ 记录；非历史/非持久 Options 产生 `invalid_metadata`。这些输入均未留下消息、搜索任务或文件引用 Outbox。
- 6 条有效持久消息（正常文本、无 metadata 旧事件、冲突基线、active 图片、inactive 房间图片、真实重投文本）各有一条 `(message_id, 1, upsert)` 搜索任务；normal/conflict/files/release/redelivery 的 `room_events` 与房间摘要断言通过；测试输出汇总为 `message persist real test: persisted=6 search_tasks=6 room_events=6 dlq=5 files=active_confirmed+disband_scope_cleanup shards=16/17`。
- 文件引用：真实上传 1x1 PNG、真实 Files reserve 两条消息引用；active 图片消息持久化后由真实 outbox worker 发布并由真实 Files worker 确认（`file_references.confirmed_at` 非空），重放不增加第二个 confirmed 事件。对另一条消息，预留后调用真实 Collaboration 解散端点：房间变为 `disbanded`、`acl_version` 从 1 增至 2，事务产生 `file.scope.released`。该消息之后落入 inactive 房间并写消息级 `file.reference.released`；Files worker 通过房间 scope release 删除预留，active 房间的 confirmed 引用保持有效。
- 文件引用的版本边界：Files 的 release SQL 只删除 `ref_version < event_version` 的引用；任务 3.6 消息级 release 使用 version 1，与预留同版本，因此它本身不删除预留。真实解散事务产生的房间级 `file.scope.released` 才是权威清理路径；本任务没有放宽 Files 的版本守卫。这一行为已写入持久化契约并纳入真实测试。

## 3. 未完成/限制

- **live 切换未执行**：本轮没有重启或切换 live `collaboration-msgpersist`；测试以测试专用 shard 运行新 worker。live 切换需要与 2.3/2.6/3.7 的统一 v5 cutover 或单独受控窗口协调，不能把本报告当作 live 已使用搜索任务写入/Options 拒绝的声明。
- **搜索投影和任务生命周期**：本任务只保证消息与 `message_search_tasks` 同事务提交；搜索文档/投影 worker、索引重建与迁移回填属于任务 8.8。撤回、删除、清除及编辑路径的搜索任务删除/更新联动属于任务 8.6/8.8。任务 3.6 不声称搜索 API 已完成。
- **文件引用更广范围**：Files 对已接受未持久化消息的对账保护、撤回/删除/清除、文件授权和扩展内容（图片/语音/视频/文件/Sticker 等）的完整生命周期分属任务 8.6/8.7/8.1/8.2/10.5；本轮只验证普通图片消息在 active/real-disband 情形下的 confirm 与 room-scope cleanup，未改变 Files 的严格版本守卫。文件类仅在线消息的预留/确认生命周期仍待 8.1/8.2/10.5。
- **消息类型与流式**：全量 OpenIM 内容类型、Typing/Stream 发送接受与存储、流式终态任务/worker 仍属任务 8.2/8.11–8.14；任务 3.6 的 msgpersist 只接受已有内容注册表中的可持久内容。
- **测试入口范围**：本轮从测试专用 `to_persist` 注入等价内部 `message.created`，没有在该测试里重新覆盖接受、Redis 序号、缓存和 `to_redis` 分发；这些由任务 3.3/3.4 的已有真实证据覆盖，但本报告不将其算作本测试的独立结果。测试也使用测试进程内 worker 与 live outbox/Files worker 的组合，而非多主机故障测试。
- **测试数据**：成功的真实运行保留 1 个真实 Identity 测试用户、1 个真实上传 PNG、5 个 Collaboration 房间（4 个 active，`room_release` 经真实解散后为 disbanded；`room_missing` 未插入）、6 条消息、6 条搜索任务/房间事件、相关 Outbox 事件以及 active 文件的 confirmed Files 引用。调试阶段早期失败尝试也留下过同前缀测试用户/房间/上传文件和 Files 测试引用（含未确认预留，失败运行也可能存在已确认引用），本轮未手工删除这些业务/跨服务表记录；Files 对账会按其既有阈值处理未确认预留。测试 consumer、DLQ consumer 和 owner 键已清理。
- **既有 clippy 债**：Collaboration lib 的 strict clippy 基线仍有 16 个既有 lint 错误（与任务 3.4 记录一致）；本轮使用同样的既有 allow 列表验证 lib，测试目标无新增 warning。本轮不把该既有技术债计为任务 3.6 完成的一项。
- **独立验收**：本轮为任务自测；未执行最终独立验收、提交、推送、归档、生产部署或其他项目的容器操作。

## 4. 结论

任务 3.6 的规定范围——在 `collaboration-msgpersist` 的本地事务中补齐 durable 搜索任务意图、在持久化入口拒绝非历史/非持久 Options，并验证扩展 metadata/选项、消息事件、房间摘要、幂等重投、约束冲突与真实文件引用——已实现并在真实 PostgreSQL/Redis/NATS JetStream/Identity/Files/live worker 上自测通过。当前不构成搜索功能、扩展文件生命周期、live 切换或最终 IM 验收的完成声明；下一相接任务包括 3.7、8.8、8.1/8.2、8.6 与 10.5。

本轮源码、测试、契约、文档、脚本和日志的 SHA-256 清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。
