# openim-im-parity Phase 8：Stream 终态持久任务与完成收敛（任务 8.14）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.14。状态：**Stream 终态持久任务、PostgreSQL 最终信封/版本/变更日志/搜索任务、`completed` 读取、Redis 状态丢失恢复及真实 PostgreSQL/Redis/NATS 容器故障重试已实现，并通过真实隔离栈验证**。该证据是实现者自测，不替代未参与实现的最终独立验收；无数据库迁移、无新依赖；未提交/推送/归档/部署；未重启或切换 live。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- 新增 [message_stream_terminal.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream_terminal.rs) 与真实 Worker 二进制 `collaboration-stream-terminal`（[stream_terminal.rs](../../../../../../syncwave-rust/services/collaboration/src/bin/stream_terminal.rs)）：
  - **终态调度**：`end=true` 追加在 Redis CAS 成功、返回 200 前，把规范最终信封、基础版本与完成时间写入 PostgreSQL `message_stream_terminal_tasks`，并在 Redis Stream 状态中写入 `terminal_scheduled`；活动状态 Hash `syncwave:message:stream:active` 由初始化和每次追加的 Lua CAS 原子维护，Worker 按 deadline 发现超时流并写入同一任务。任务写入失败时结束请求返回可重试错误；幂等重放会在幂等路径补写任务。
  - **终态事务**：Worker 在单个 PostgreSQL 事务中更新 `messages.content` 与 `version+1`、推进 `rooms.last_change_seq` 并更新 `last_activity_at`、插入 `room_events(event_type=stream.completed, message_version=新版本)`、删除低版本搜索任务并写入新版本 `message_search_tasks(upsert)`，成功后删除终态任务；事务内没有网络调用。
  - **失败/超时**：Worker 在 PostgreSQL 事务失败时回滚并保留任务，记录 `attempts/last_error_code/available_at`，按有界指数退避重试；Worker 重启后从 PostgreSQL 继续。PG 故障期间任务不会丢失；Redis 停机期间，独立的 PostgreSQL 处理循环仍可提交已经持久化的终态任务。
  - **完成读取**：`GET /v1/messages/{id}/stream` 仅在 PostgreSQL 消息版本高于 Redis 状态基础版本且最终内容是规范 `end=true` 信封时返回 `completed=true`、真实 `message_version` 与真实 `room_events` `change_cursor`。`end_received` 只表示结束/超时已冻结，不等于持久完成。
  - **Redis 状态丢失**：若 Redis 状态键丢失但 PostgreSQL 终态任务存在，读取从终态任务恢复 packets/end 视图并保持 `completed=false`，Worker 仍能提交；若 Redis 状态和任务都缺失但消息已由此前事务更新为最终消息，读取回退到 PostgreSQL 最终信封重建只读状态。
- [message_store.rs](../../../../../../syncwave-rust/services/collaboration/src/message_store.rs) 新增 `set_if_absent_stream_state`、`cas_replace_stream_state`、`stream_schedule_entries`、`delete_stream_schedule_if_value`，使用真实 Redis Hash 和 Lua 脚本；[message_stream.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream.rs) 增加 `ended_at_ms`、`terminal_scheduled`、终态恢复、完成判定、终态任务写入与调度逻辑；[content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs) 复用规范信封解析并提供最终信封校验。
- `rooms.last_change_seq`、`last_activity_at`、最终消息内容/版本、搜索任务和终态任务删除都在同一 PostgreSQL 事务内完成。Stream 最终信封不是文件类内容，因此不产生 Files 引用或 File Outbox 事件；房间摘要仍由真实 `messages` 最终行派生，`room_events` 提供同步变更日志。
- HTTP 路由与 `/v1/messages/{id}/stream` 读取形状未新增字段；未实现 WS `stream.chunk`/`stream.completed`（任务 8.13/8.15）。

## 2. 真实环境

- 隔离网络 `syncwave-jw-isolated`；基座为隔离 MinIO、Redis 7.4.11、Identity；新建隔离 PostgreSQL 17.11 容器 `syncwave-jw-regression-111-postgres`（全新 `syncwave_files`/`syncwave_collaboration` 数据库、runtime/migrator 角色、当前 Files 3 个与 Collaboration 11 个迁移）、新建 NATS 2.11.17 容器/卷（16 个消息分片/48 个 consumers）以及真实 Files server。
- 初始 `files_rows=0`、`file_references=0`、`outbox_pending=0`；启动日志见 [start-isolated-message-stream-terminal-stack.log](logs/start-isolated-message-stream-terminal-stack.log)。真实 E2E 启动当前 `collaboration-server` 与 `collaboration-stream-terminal` 子进程；普通终态测试、故障协调测试与 8.12 回归测试结束均停止测试子进程。测试使用真实持久 Stream fixture（8.11 已独立验证真实发送→接受→worker 持久化），不启动 message worker，因为本任务聚焦终态任务与终态事务。
- 111 栈、基座隔离容器在验证后停止（[stop-isolated-message-stream-terminal-stack.log](logs/stop-isolated-message-stream-terminal-stack.log)）；live `syncwave-s1-*` 保持 `Exited (255)`，并行 social-it 栈保持运行且未被触碰。最终环境快照见 [environment.log](logs/environment.log) 与 [environment-posttest.log](logs/environment-posttest.log)。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 真实 server/worker + PostgreSQL/Redis/Identity 终态 E2E | `message_stream_terminal_e2e`（ignored 显式运行）：**1 passed / 0 failed**，7.77s；marker：`stream_terminal_e2e=ok ended_message_id=651100293261434190 timeout_message_id=651100293261499726 restart_message_id=651100293261565262 worker_restart_message_id=651100293479537998 retry_message_id=651100293596978510 retry_attempts=1 retry_code=message_version_conflict redis_lost_message_id=651100297153748302 final_versions=2 completion_events=6` | [cargo-stream-terminal-e2e.log](logs/cargo-stream-terminal-e2e.log) |
| 真实 PG/Redis/NATS 容器故障与重启 | `message_stream_terminal_fault_e2e`（ignored 显式运行，宿主机协调器停止/启动真实 111 PostgreSQL、基座 Redis、111 NATS）：**1 passed / 0 failed**，34.38s；marker：`stream_terminal_fault_e2e=ok pg_message_id=651100323745635663 redis_message_id=651100349498662223 timeout_message_id=651100371174825295 nats_message_id=651100371376151887 postgres_outage_converged=true redis_outage_converged=true postgres_redis_timeout_scheduler_converged=true nats_outage_converged=true completion_events=4`；宿主协调日志含 `postgres_restarted=true`、`redis_restarted=true`、`nats_restarted=true`、`test_exit_code=0` | [run-stream-terminal-faults.log](logs/run-stream-terminal-faults.log) |
| 8.12 Stream 片段状态回归 | `message_stream_state_e2e`（ignored 显式运行）：**1 passed / 0 failed**，8.24s；含真实并发 CAS、重启恢复、ended/expired 与 pending 路径 | [cargo-stream-state-regression-e2e.log](logs/cargo-stream-state-regression-e2e.log) |
| Collaboration unit | `cargo test -p syncwave-collaboration --lib --locked`：**62 passed / 0 failed**；新增重试退避与最终信封规范测试 | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt -p syncwave-collaboration -- --check`、Collaboration `clippy --features integration --tests --locked` 均 exit 0；Collaboration lib 保留既有 19 个 Clippy 警告，新增实现/测试无新增警告。workspace-wide `cargo fmt --all -- --check` 当时报告了未由本任务改动的其他文件格式差异，未作为本任务门禁（[cargo-fmt-all-check.log](logs/cargo-fmt-all-check.log)） | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-collaboration-check.log](logs/cargo-fmt-collaboration-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |

## 4. 真实验证覆盖细节

- **结束即持久**：`end=true` 追加成功时，真实 `message_stream_terminal_tasks` 已存在；测试在 Worker 停止的情况下断言任务数为 1，再启动真实 Worker。任务可用时间被测试延后用于故障协调，但仍由生产结束路径生成。
- **正常终态事务**：断言最终消息内容为规范 `{"type":"markdown","content":"","packets":[...],"end":true}`、`version=2`、历史读取返回最终版本、搜索任务只剩新版本 upsert、终态任务被删除、`room_events` 有真实 `stream.completed`、`rooms.last_change_seq` 随终态推进。状态机还验证超时流会由 Worker 通过 Schedule Hash 自动写入任务并完成。
- **Worker 停止/重启**：Worker 停止时结束状态不会伪造完成，`completed=false` 且不返回 `message_version/change_cursor`；重启后收敛并删除终态任务。
- **真实 PG 冲突重试**：制造真实 PostgreSQL `messages.version` 与任务 `base_message_version` 冲突，Worker 事务回滚并写入 `last_error_code=message_version_conflict` 与真实 attempt；冲突解除后下一次退避重试提交最终内容，期间没有把冲突版本改写成假终点。
- **真实 Redis/NATS 故障**：宿主机协调器停止 `syncwave-jw-regression-111-postgres`、`syncwave-jw-object-redis`、`syncwave-jw-regression-111-nats`，在原 Worker/Server 进程保持运行的情况下等待并重启；PG 故障期间任务不能被提交，重启后任务收敛；Redis 停机期间已写入 PostgreSQL 的任务仍由独立处理循环提交，重启后超时调度恢复；NATS 停机期间 `end=true` 与 PG 终态仍完成。NATS 故障测试只验证持久化不依赖 NATS，不代表 WS `stream.completed` 在线投递已完成。
- **Redis 状态键丢失**：测试删除真实 Redis Stream 状态键后，读取从持久终态任务恢复 packets/end 且 `completed=false`，Worker 仍能提交；提交后请求最终消息视图完成。没有使用内存状态代替真实 Redis。
- **权限/隔离**：终态测试使用真实 Identity 注册/登录、好友关系与直接会话；Worker 使用真实 Collaboration runtime PostgreSQL 角色与 Redis `collaboration` 用户；所有 SQL、Redis 命令和测试子进程均在隔离网络/隔离库上执行。
- **无 mock/固定成功**：没有 mock、内存数据库、SQLite 或固定返回；测试对真实 PostgreSQL 行、Redis 状态、HTTP 响应和服务进程日志进行断言。测试由真实 runtime 角色持久化 fixture，真实消息初始创建/接受路径已由任务 8.11 单独覆盖。

## 5. 证据入口

- 代码：[message_stream.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream.rs)、[message_stream_terminal.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream_terminal.rs)、[message_store.rs](../../../../../../syncwave-rust/services/collaboration/src/message_store.rs)、[content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs)、[stream_terminal.rs](../../../../../../syncwave-rust/services/collaboration/src/bin/stream_terminal.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml)。
- 测试：[message_stream_terminal_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_stream_terminal_e2e.rs)、[message_stream_terminal_fault_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_stream_terminal_fault_e2e.rs)；单元测试位于 `message_stream.rs::tests`、`message_stream_terminal.rs::tests` 与 `content.rs::tests`。
- 配置示例：[message-stream-terminal.env.example](../../../../../../syncwave-rust/deploy/config/message-stream-terminal.env.example)。
- 环境脚本：[start-isolated-message-stream-terminal-stack.sh](scripts/start-isolated-message-stream-terminal-stack.sh)、[stop-isolated-message-stream-terminal-stack.sh](scripts/stop-isolated-message-stream-terminal-stack.sh)、[run-stream-terminal-tests.sh](scripts/run-stream-terminal-tests.sh)、[run-stream-terminal-faults.sh](scripts/run-stream-terminal-faults.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[probe-environment.sh](scripts/probe-environment.sh)。
- 原始日志：见上表；另有 [environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)、[start-isolated-message-stream-terminal-stack.log](logs/start-isolated-message-stream-terminal-stack.log)、[stop-isolated-message-stream-terminal-stack.log](logs/stop-isolated-message-stream-terminal-stack.log)。
- 校验：证据一致性、Markdown 相对链接、秘密扫描、OpenSpec 严格校验/进度、工作树与 revision、artifact SHA-256 日志与清单。

## 6. 边界与未完成项

- 未实现 WS `stream.chunk`/`stream.completed`、订阅/恢复、双 Gateway 多客户端流式 E2E、在线结束帧或客户端流式 UI（任务 8.13/8.15/11.10）。本任务的结束帧持久化、`completed` API 读取和故障收敛不等于 WS 完成帧已交付。
- NATS 在本任务仅作为真实基础设施故障项；终态 Worker 不在 PostgreSQL 事务内调用 NATS，目前也不发布 `stream.completed` 内部广播。8.13 需要在不破坏持久化提交边界的前提下接入完成事件与 Push/Gateway。
- 未实现 8.8/8.9 的搜索投影 Worker/API；本任务只保证真实搜索任务意图与最终版本被原子写入，不能把搜索任务存在当成搜索功能已完成。Stream 内容不是文件类，未产生 Files 引用/Outbox 事件。
- 终态失败没有独立 DLQ/人工终止状态：任务保留在 `message_stream_terminal_tasks` 并按有界退避重试，毒任务仍需后续 12.3/12.5 的运维处理/告警机制。Redis 状态完全丢失时，已经落入 PostgreSQL 终态任务的结束流可以收敛，但丢失前尚未结束的实时 packets 不能从 PostgreSQL 恢复；丢失前批次级幂等历史也不重建。
- 未测试真实 Redis 数据丢失后未结束长流的恢复、长时间性能/容量、500 成员/多客户端并发或最终独立验收；8.11 的真实发送→消息 worker 持久化路径未在本轮重复启动 msgtransfer/msgpersist，终态测试使用真实 PostgreSQL 持久 Stream fixture（任务 8.11 证据已覆盖主链创建/持久化）。8.12 状态回归通过。
- 无数据库迁移、无新依赖、无 live 切换；未提交、推送、归档或部署，未清理用户数据。旁路工作树存在与本任务无关的未提交/未格式化文件时，本任务只对 `syncwave-collaboration` 范围做格式门禁，并在静态检查行记录 workspace-wide fmt 观察结果。

## 7. 结论

任务 8.14 规定了终态持久任务、PostgreSQL 内容/版本/变更日志/搜索任务、超时/失败重试以及真实依赖故障收敛；上述实现和真实隔离验证全部完成。该结论仅覆盖 8.14 范围，不构成最终独立验收、8.13/8.15 在线流式帧或整体消息能力完成声明。
