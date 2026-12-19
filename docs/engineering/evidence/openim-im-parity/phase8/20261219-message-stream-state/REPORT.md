# openim-im-parity Phase 8：Stream 片段状态与 HTTP 追加/读取（任务 8.12）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.12。状态：**Stream HTTP 追加/读取、连续位置/批次幂等、ended/expired、10 分钟活动 deadline 与 Redis 状态机已实现，并通过真实 PostgreSQL/Redis/Identity、真实 HTTP 路由、真实并发与真实 Collaboration server 重启验证**。该证据是实现者自测，不替代未参与实现的最终独立验收；无迁移/依赖变化；未提交/推送/归档/部署；未重启或切换 live。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- 新增 [message_stream.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream.rs) 与 HTTP 端点：
  - `POST /v1/messages/{message_id}/stream/append`（`start_index`、`packets`、`end`，未知字段拒绝，成功返回 200 `{}`）；
  - `GET /v1/messages/{message_id}/stream?start_index=&limit=`（`limit` 1..256，非 active 成员/不可见消息拒绝）。
- 持久化 Stream 消息首次操作时从真实 PostgreSQL 初始消息惰性建立 Redis 状态（key `syncwave:message:stream:{message_id}`）：保存初始 type/content、已提交 packets、批次历史、next_index、end_received、deadline（10 分钟）和 base message version。状态 TTL 使用现有 message idempotency TTL。
- 追加先校验 active 成员、消息可见性（`room_seq > max(join_seq,min_seq)`）和原发送者，再通过乐观 CAS 提交：
  - 连续 `start_index` 正常追加快照；
  - `start_index < next_index` 且 (start,len,end,packets) 与历史批次完全一致时为幂等 no-op；
  - 同位不同内容/长度/end、越位或跳号返回 409 `stream_position_conflict`；
  - 结束后的新追加返回 409 `stream_ended`，超过 deadline 后返回 409 `stream_expired`；
  - 每批最多 256 项、批次 UTF-8 字节和 ≤64 KiB、最终规范信封（含 type/content/packets 和 JSON 开销）≤64 KiB，超限 413 `payload_too_large`；`end=false` 空包 400 `invalid_request`。
  - 成功追加把活动 deadline 刷新为当前时间 +10 分钟；幂等 no-op 不刷新。
- 读取返回真实 `message_id/room_id/room_seq/sender_id/client_msg_id`、请求的 `start_index`、真实 `next_index`、请求范围 packets、`end_received`、`completed=false`、真实 `deadline_at` 和当前 `room_acl_version`；非 completed 时省略 `message_version/change_cursor`。
- 未持久化但 accepted marker 存在的 Stream 消息：读取/追加返回 503 `message_pending_persistence`，不会伪造 room_seq 或在本任务中写持久化状态。非成员/越权/不存在/非 Stream/已撤回按当前边界返回稳定错误。
- [content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs) 的规范 Stream 初始解析现返回可复用信封结构，供状态初始化与后续终态实现使用；新增 `StreamForbidden`/`StreamPositionConflict`/`StreamEnded`/`StreamExpired` 服务与 HTTP 错误映射。无数据库迁移、无依赖变更、无 live 变更。

## 2. 真实环境

- 隔离网络 `syncwave-jw-isolated`。基座为隔离 MinIO/Redis/Identity；新建隔离 PostgreSQL 17.11 容器 `syncwave-jw-regression-110-postgres`，使用全新 `syncwave_files`/`syncwave_collaboration` 数据库、runtime/migrator 角色和当前迁移（Files 3、Collaboration 11）；开始时 `files_rows=0`、`file_references=0`、pending outbox=0。
- 新建隔离 NATS 2.11.17 容器/卷，从空重建项目 stream、16 个消息分片/48 个 consumers 和其他项目 stream。真实 E2E 启动当前 `collaboration-server` 子进程两次（第二次为新端口上的真实重启），使用真实 PostgreSQL/Redis/Identity；任务没有启动 message worker，因为 8.11 已单独完成真实发送→接受→worker 持久化验证，8.12 重点覆盖状态机与 HTTP 读写。任务验证后 110 栈与 base 容器停止；live 保持 `Exited (255)`，并行 social-it 栈未被触碰。
- 真实持久 Stream fixture：测试通过真实 runtime PostgreSQL role 插入 3 条真实行（两条 Stream、一条 text）；其中一条 Stream 的 `created_at` 为 11 分钟前，用于从真实创建时间推导到期；另通过公开 HTTP 发送一条 Stream（无 worker）得到 accepted marker，验证 pending 路径。环境版本、最终 DB 计数和说明见 [environment-posttest.log](logs/environment-posttest.log)、[environment.log](logs/environment.log)。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 真实 server + 并发/重启 HTTP E2E | `message_stream_state_e2e`（ignored 显式运行）：**1 passed / 0 failed**，8.38s；marker：`stream_state_e2e=ok message_id=651096236916481357 fixture=seeded_real_pg next_index=5 end_received=true restarted=true concurrent=ok conflict_code=stream_position_conflict ended_code=stream_ended expired_code=stream_expired` | [cargo-stream-state-e2e.log](logs/cargo-stream-state-e2e.log) |
| Collaboration unit | `cargo test -p syncwave-collaboration --lib --locked`：**60 passed / 0 failed**；新增 5 个状态转换/边界/损坏 fail-closed 测试 | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt --all -- --check`、Collaboration `clippy --features integration --tests --locked` 均 exit 0；既有 lib 19 个警告，新文件/新测试无警告 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| 环境与隔离 | 110 栈开始时 Files/outbox 空；测试后 `files_rows=0`、`rooms=1`、`messages=3`、`outbox_pending=1`（测试 fixture）；base 和任务容器停止 | [environment-posttest.log](logs/environment-posttest.log)、[stop-isolated-message-stream-state-stack.log](logs/stop-isolated-message-stream-state-stack.log) |

## 4. E2E 覆盖细节

- **权限/可见性**：成员 B 可读，非成员 C 读取/追加均 403 `not_room_member`，非 sender B 追加 403 `stream_forbidden`；合法 Stream fixture 的文本/不存在消息目标返回 404 `message_not_found`。无认证读取返回 401。
- **请求校验**：未知 query 参数、`limit=0/257`、`start_index > next_index` 返回 400 `invalid_request`；未知 body 字段/缺少必填字段/`end=false` 空 packets 返回 400；越位追加返回 409 `stream_position_conflict`。
- **顺序与幂等**：首次追加 `Hel` 后 `next_index=1`；同请求重试返回 200 且不改变 `next_index=1`/deadline；同位不同内容返回 409；两次并发不同内容在同一起点提交时真实 CAS 产生一成功一 409，读取结果只含获胜 packet；重启后同请求并发两次都返回 200，只提交一个 packet，`next_index` 仅增加一次。
- **超限**：257 个 packets、单个 65,537 字节 packet、以及使规范终态信封超过 64 KiB 的 packet 均返回 413 `payload_too_large`，后续读取 `next_index` 不变。
- **结束/超时**：通过正常追加后 `end=true` 设置 `end_received=true`，`completed` 保持 false；随后追加 409 `stream_ended`。11 分钟前创建的 Stream fixture 通过真实 PostgreSQL `created_at` 推导截止，读取返回 `end_received=true`，追加 409 `stream_expired`。
- **重启恢复**：在已提交 2 个 packets 后停止真实 server，并在新端口启动真实 server；读取得到相同 next_index/packets，继续追加、同请求并发幂等、结束和结束后拒绝均通过，证明 packet 状态不是进程内存态而来自真实 Redis。
- **pending**：无 worker 时通过公开 HTTP 接受的 Stream 尚未持久化；读取/追加返回 503 `message_pending_persistence`，未创建 fake state 或 room_seq。

## 5. 证据入口

- 代码：[message_stream.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream.rs)、[content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[lib.rs](../../../../../../syncwave-rust/services/collaboration/src/lib.rs)。
- 测试：[message_stream_state_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_stream_state_e2e.rs)；单元测试位于 `message_stream.rs::tests`。
- 环境脚本：[start-isolated-message-stream-state-stack.sh](scripts/start-isolated-message-stream-state-stack.sh)、[stop-isolated-message-stream-state-stack.sh](scripts/stop-isolated-message-stream-state-stack.sh)、[run-stream-state-tests.sh](scripts/run-stream-state-tests.sh)、[probe-environment.sh](scripts/probe-environment.sh)。
- 原始日志：[cargo-stream-state-e2e.log](logs/cargo-stream-state-e2e.log)、[cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)。
- 校验：[message-stream-state-evidence-check.log](logs/message-stream-state-evidence-check.log)、[links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)、OpenSpec 严格校验与进度日志。

## 6. 边界

- 本轮不实现 `end=true` 或超时后写入 `message_stream_terminal_tasks`，不实现 PostgreSQL 终态内容/版本/change_cursor/search 任务更新，也不报告 `completed=true`；这些仍是 8.14 的范围。GET 在未 completed 时省略 `message_version/change_cursor`。因此本轮结束时 `end=true`/超时只反映为 Redis `end_received`，不会生成终态消息事实。
- 未实现 WS `stream.chunk`/`stream.completed`、订阅/恢复、真实双 Gateway/多客户端流式 E2E（8.13/8.15）；未执行 Gateway v5 Stream 发送/回放、完整 3.9/8.17 矩阵、并发性能/容量或最终独立验收。
- 未实现 8.2 其他内容类型、8.3 批量/业务通知、8.6-8.10 删除/搜索和 8.16-8.18 等其余范围。未测试真实 Redis 数据丢失/过期后未终态 packets 的恢复；状态 TTL 使用现有 idempotency TTL，未设置独立容量/保留策略。
- 状态测试使用真实 PostgreSQL fixture 行（8.11 已有真实发送/接受/持久化证据），未在 8.12 内重复启动消息 worker；未执行真实 Redis/PostgreSQL 容器停止的 HTTP 503 故障矩阵。未新增迁移/依赖；未提交/推送/归档/部署；未启动/重启 live。没有 mock、内存替身或固定成功响应。
