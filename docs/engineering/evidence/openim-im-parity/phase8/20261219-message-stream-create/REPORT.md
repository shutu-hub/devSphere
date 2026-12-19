# openim-im-parity Phase 8：Stream 初始创建与主链持久化（任务 8.11）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.11。状态：**Stream 初始规范信封已进入正常消息创建、接受、序号和持久化主链，普通幂等/权限/成员读取均经过真实依赖验证**。该证据是实现者自测，不替代未参与实现的最终独立验收；无迁移/依赖变化；未提交/推送/归档/部署；未重启或切换 live。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- `stream` 初始内容校验位于 [content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs)：必须是紧凑、规范字段顺序的 JSON Initial Stream 信封 `{"type":"...","content":"...","packets":[],"end":false}`。`type` 为 1..64 字节内容 token，`packets` 初始必须为空、`end` 初始必须为 false，拒绝未知字段（含客户端 `deadline`）、非规范 JSON、重复键、错误类型和缺少字段。超过 64 KiB 的初始内容返回 `ServiceError::PayloadTooLarge`，HTTP 映射为 413 `payload_too_large`；结构/语义错误为 400 `invalid_content`。
- Options 分类继续由 [message_options.rs](../../../../../../syncwave-rust/services/collaboration/src/message_options.rs) 强制 Stream 为 history/persistent，并在入队前拒绝 `stream+is_online_only` 为 `invalid_option`；`typing` 仍为 `invalid_content_type`。校验由消息接受、`message_transfer` 和 `message_persist` 共用，没有另造 Stream 专用主链或旁路。
- 初始消息复用普通消息的 Idempotency 指纹、同键内容冲突和 active 成员权限路径；成功接受后取得真实 `room_seq`，真实 worker 写入 `messages`（`content_type=stream`、`content` 原规范信封、persistent Options、`version=1`）和 `message_search_tasks` upsert，并可由成员通过 history 读取。无新数据库迁移、无新依赖、无 live 变更。
- 新增测试：[message_stream_create_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_stream_create_e2e.rs)（真实进程 E2E、默认 `#[ignore]`）；[content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs) 与 [message_accept.rs](../../../../../../syncwave-rust/services/collaboration/src/message_accept.rs) 单元测试覆盖规范/负向信封和 Stream 选项分类。

## 2. 真实环境

- 隔离网络 `syncwave-jw-isolated`。基座为隔离 MinIO/Redis/Identity；新建隔离 PostgreSQL 17.11 容器 `syncwave-jw-regression-109-postgres`，使用全新 `syncwave_files`/`syncwave_collaboration` 数据库、runtime/migrator 角色和当前迁移（Files 3、Collaboration 11）；开始时 `files_rows=0`、`file_references=0`、pending outbox=0。
- 新建隔离 NATS 2.11.17 容器/卷，从空状态重建项目 stream、16 个消息分片的 48 个 durable consumers 和其他项目 stream。真实 E2E 启动当前 `collaboration-server`、`collaboration-msgtransfer`、`collaboration-msgpersist` 子进程，使用真实 PostgreSQL/Redis/NATS/Identity；测试前后台没有其他 message workers，测试结束停止真实子进程（进程日志在 E2E 日志中）。
- 验证后 109 任务栈与 base 容器停止；live `syncwave-s1-*` 保持 `Exited (255)`，并行 social-it 栈未被触碰。环境版本、数据库终态和 worker 子进程说明见 [environment-posttest.log](logs/environment-posttest.log) 与 [environment.log](logs/environment.log)。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 真实 server + msgtransfer + msgpersist 进程 E2E | `cargo test -p syncwave-collaboration --features integration --locked --test message_stream_create_e2e -- --ignored --test-threads=1 --nocapture`：**1 passed / 0 failed**，12.36s；日志 marker：`stream_create_e2e=ok message_id=651094581307398511 room_seq=1 version=1 content_type=stream history_items=1 search_tasks=1 duplicate_accepts=2` | [cargo-stream-create-e2e.log](logs/cargo-stream-create-e2e.log) |
| Collaboration unit | `cargo test -p syncwave-collaboration --lib --locked`：**55 passed / 0 failed**；新增 `content::tests::stream_initial_envelope_is_canonical_open_and_packetless` 并更新 Stream 接受/typing 测试 | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt --all -- --check`、Collaboration `clippy --features integration --tests --locked` 均 exit 0；既有 lib 19 个警告；新增文件/测试无警告 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| 环境与隔离 | 109 栈开始时 Files/outbox 空；测试后 `files_rows=0`、`rooms=1`、`messages=1`、`outbox_pending=1`（仅任务 fixture）；任务/base 容器停止 | [environment-posttest.log](logs/environment-posttest.log)、[stop-isolated-message-stream-stack.log](logs/stop-isolated-message-stream-stack.log) |

## 4. E2E 覆盖细节

- **非法内容**：`content_type=stream, content="{}"` 返回 400 `invalid_content`，没有消息、序号或搜索任务副作用。
- **64 KiB 边界**：合法外壳中包含 >65,536 字节内容返回 413 `payload_too_large`，没有消息副作用。
- **Options 约束**：合法 Stream 初始信封带 `is_online_only=true` 返回 400 `invalid_option`，和普通消息一样在入队前拒绝。
- **权限一致性**：非成员 C 发送合法 Stream 和非 Stream 的 `text/plain` 都返回 403 `not_room_member`，且没有消息副作用。
- **真实接受**：成员 A 通过公开 HTTP 发送规范 Stream 初始信封，返回 `AcceptedAck` 且不含 `room_seq`；同键重试返回同一 `message_id`。worker 启动前数据库消息数为 0，说明 accepted 未被伪装为 persisted。
- **真实持久化**：启动当前 msgtransfer/msgpersist 子进程后，通过真实 worker 得到 `room_seq=1/version=1`、`content_type=stream`、规范初始 content，并验证 `options.is_history/is_persistent/is_not_notification=true`。`message_search_tasks` 有一条 upsert；成员 B 通过 history HTTP 读取到该消息且字段一致。
- **幂等冲突**：同键不同规范 Stream 内容返回 409 `message_conflict`，没有产生第二条消息；worker 前、持久化后两次同键重试均返回同一 `message_id`，最终消息数仍为 1。

## 5. 证据入口

- 代码：[content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs)、[message_accept.rs](../../../../../../syncwave-rust/services/collaboration/src/message_accept.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)；测试：[message_stream_create_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_stream_create_e2e.rs)。
- 环境脚本：[start-isolated-message-stream-stack.sh](scripts/start-isolated-message-stream-stack.sh)、[stop-isolated-message-stream-stack.sh](scripts/stop-isolated-message-stream-stack.sh)、[run-stream-tests.sh](scripts/run-stream-tests.sh)、[probe-environment.sh](scripts/probe-environment.sh)。
- 原始日志：[cargo-stream-create-e2e.log](logs/cargo-stream-create-e2e.log)、[cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)。
- 校验：[message-stream-evidence-check.log](logs/message-stream-evidence-check.log)、[links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)、OpenSpec 严格校验与进度日志。

## 6. 边界

- 本任务只覆盖 Stream 初始消息规范校验、主链创建、真实序号/持久化、幂等/权限一致性与初始搜索任务/历史读取。未实现 8.12 的追加/读取/Redis stream 状态/起始位置幂等/位置冲突/10 分钟活动 deadline，未实现 8.13 的 WS `stream.chunk`/`stream.completed` 在线帧和订阅/恢复，未实现 8.14/8.15 的终态持久任务、最终正文更新、重试和真实多客户端流式 E2E。
- 未实现 8.2 的其他内容类型与完整内容规则、8.3 的批量/业务通知、8.6-8.10 的删除/清除/搜索、8.16-8.18 的其他选项联动/完整矩阵/规格收口。未执行完整 3.9/8.17 消息矩阵、并发/性能/EXPLAIN 或最终独立验收。
- 本任务通过 HTTP 发送验证主链；Gateway v5 的 `message.send` 复用接受路径且已有 Stream 帧协议向量，但本轮未启动真实 Gateway 做 WS Stream 发送/回放；WS `stream.chunk`/`stream.completed` 仍归 8.13。
- 未新增数据库迁移/依赖；初始 Stream 内容目前不创建 Redis stream 身份或服务端 `deadline`（这些是 8.12 的持久状态）；测试 fixture 的 room/message/outbox pending 仅留在隔离 109 库。没有 mock、内存替身或 live 操作。
