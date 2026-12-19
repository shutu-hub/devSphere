# openim-im-parity Phase 8：发送结果与服务端时间（任务 8.4）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.4。状态：**任务 8.4 的发送结果查询与服务端时间已实现，并通过真实 PostgreSQL/Redis/NATS/Identity、真实 Collaboration 路由/服务和真实 msgtransfer/msgpersist 进程验证**。该证据是当前实现者的真实依赖自测，不替代未参与实现的最终独立验收；未新增迁移或依赖；未提交/推送/归档/部署；未重启或切换 live。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[消息主链验收计划](../../../../../../docs/engineering/openim-message-pipeline-acceptance-plan.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮范围与实现

- 新增 [message_status.rs](../../../../../../syncwave-rust/services/collaboration/src/message_status.rs)：`GET /v1/messages/send-status?room_id=&client_msg_id=` 与 `GET /v1/messages/server-time`。请求必须通过真实 Identity Bearer；发送结果只按当前认证发送者查询，其他用户对同一 `(room_id, client_msg_id)` 只能得到自己的 `not_found`。
- 查询只读，不创建幂等键、不触发重发：先读 PostgreSQL `messages`（`persisted`，返回真实 `message_id/room_seq/message_version`），再读 worker 终态失败记录（`failed`，返回真实 `failure_code`），再读 Redis `IdempotencyRecord.state=accepted`（`accepted`），否则 `not_found`；PG/Redis 状态读取错误返回 503 `message_state_unavailable`，不会用 `not_found` 掩盖依赖失败。
- `server-time` 从服务端同一 `Utc::now()` 输出 RFC3339Nano 与毫秒；不接受客户端时间 query，也不把客户端时间写入消息事实。
- 修改 [message_transfer.rs](../../../../../../syncwave-rust/services/collaboration/src/message_transfer.rs)、[message_persist.rs](../../../../../../syncwave-rust/services/collaboration/src/message_persist.rs) 与 [message_store.rs](../../../../../../syncwave-rust/services/collaboration/src/message_store.rs)：对**已解码**的终态失败，在既有 DLQ 发布/ACK 流程前通过真实 Redis 写入 `message_id/failure_code/failed_at` 失败状态（与幂等状态同 TTL），并用 Lua 原子删除该消息的 accepted 读穿标记。DLQ 持久失败载荷保留，不删除或改写既有幂等 accepted 记录，不改变成功发送路径。
- 路由与请求校验位于 [http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)；新增两个 Cargo 测试目标 [message_status_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_status_integration.rs) 和 [message_send_status_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_send_status_e2e.rs)。无数据库迁移、无生产表、无新依赖、无 Web/Electron/UI 修改。

## 2. 真实环境

- 隔离网络 `syncwave-jw-isolated`。复用隔离 MinIO/Redis/Identity 基座；Redis 7.4.11 ACL 的 `collaboration` 用户拥有 `syncwave:message:*` 状态键权限。
- 新建隔离 PostgreSQL 17.11 容器 `syncwave-jw-regression-108-postgres`，创建全新 `syncwave_files`/`syncwave_collaboration` 数据库、runtime/migrator 角色，执行 Files 3 个与 Collaboration 11 个当前迁移；开始时 `files_rows=0`、`file_references=0`、Collaboration pending outbox=0。
- 新建隔离 NATS 2.11.17 容器/卷 `syncwave-jw-regression-108-nats`，从空状态重建项目 stream、16 个消息分片的 48 个 durable consumers 及 Files/outbox 相关 stream。生命周期日志与容器状态见 [environment-posttest.log](logs/environment-posttest.log)、[start-isolated-message-status-stack.log](logs/start-isolated-message-status-stack.log)。
- 集成测试绑定真实 PostgreSQL/Redis/Identity 的 Collaboration router，直接使用真实 `MessageStore`/生产状态记录；没有 mock/in-memory 替身。真实 E2E 测试启动当前 `collaboration-server`、`collaboration-msgtransfer`、`collaboration-msgpersist` 子进程，使用真实数据库、Redis、NATS/Identity；真实 E2E 默认 `#[ignore]`，需要隔离栈串行显式运行。
- 任务栈与基座服务在验证后停止（[stop-isolated-message-status-stack.log](logs/stop-isolated-message-status-stack.log)）；live `syncwave-s1-*` 保持 `Exited (255)`，并行 social-it 栈未触碰。

## 3. 真实验证结果

| 验证 | 命令/结果 | 日志 |
|---|---|---|
| 真实 PG/Redis/Identity 读面与访问控制 | `cargo test -p syncwave-collaboration --features integration --locked --test message_status_integration -- --test-threads=1 --nocapture`：**2 passed / 0 failed**，5.33s；覆盖四态、server-time RFC3339Nano/毫秒一致、未认证/非法 query 400、跨用户 `not_found`、查询不创建幂等键、failed 覆盖 accepted、accepted marker 清理、损坏状态 503、不可达真实 Redis store fail-closed | [cargo-status-integration.log](logs/cargo-status-integration.log) |
| 真实 server + worker 进程状态机 E2E | `cargo test -p syncwave-collaboration --features integration --locked --test message_send_status_e2e -- --ignored --test-threads=1 --nocapture`：**1 passed / 0 failed**，12.56s；真实 accepted→persisted→`room_seq_conflict` failed、not_found、无认证 401、跨用户隔离、真实 server-time | [cargo-status-e2e.log](logs/cargo-status-e2e.log) |
| Collaboration unit | `cargo test -p syncwave-collaboration --lib --locked`：**54 passed / 0 failed** | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt --all -- --check`、Collaboration `clippy --features integration --tests --locked` 均 exit 0；clippy 保留既有 lib 19 个警告，新增文件与新增测试无警告 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| 环境与隔离 | PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17、MinIO RELEASE 可见；测试后 108 栈 `Exited (0)`，base 容器已停止；live 全部 `Exited (255)`、social-it 运行中未触碰 | [environment-posttest.log](logs/environment-posttest.log)、[stop-isolated-message-status-stack.log](logs/stop-isolated-message-status-stack.log) |

## 4. 状态与终态失败路径

- **accepted**：真实 E2E 在消息 worker 启动前通过公开 HTTP 发送 `text/plain`，得到 AcceptedAck（无 `room_seq`）；随后查询返回 `state=accepted`、真实 `message_id`，`room_seq/message_version/failure_code` 为 null。该状态来自真实 Redis accepted idempotency 事实，未启动 job 时不会伪造 persisted。
- **persisted**：启动真实 msgtransfer/msgpersist 子进程后，消息实际通过 JetStream 分发/持久化；查询返回 `state=persisted`、`room_seq=1`、`message_version=1`，与真实 PostgreSQL 行一致。E2E 日志打印 `message_persist_worker_started`、`message_seq_worker_started`。
- **failed**：在测试准备的独立隔离库中，测试停止 worker 后接受第二条消息，并插入一个使用下一 `room_seq` 的真实冲突消息行；重启真实 worker 后，persist worker 真实检测到冲突，日志记录 `message_persist_poison reason=room_seq_conflict`，发送结果查询返回 `state=failed`、`failure_code=room_seq_conflict`，真实 `message_id` 与发送 ACK 一致，未生成第二条已持久化消息。最终日志：`send_status_e2e=ok accepted_message=651092701269219685 persisted_seq=1 failed_message=651092707543898469 failure_code=room_seq_conflict`。
- **not_found**：不存在的合法 `client_msg_id` 返回 `not_found`，字段为 null；查询不创建 Redis 幂等/失败键、不触发重发。
- **访问控制**：无 Bearer 返回 401；无效 query/`client_msg_id` 返回 400；另一认证用户查询同一 `room_id/client_msg_id` 只得到自己的 `not_found`，不泄露原发送者 message_id。测试断言该行为。
- **失败记录写入**：`message_transfer`/`message_persist` 的终态 dead-letter 路径在 DLQ 成功发布/ACK 前调用 `record_terminal_failure`；失败状态以 `failure_code`、`message_id`、`failed_at` 保存在 Redis message 状态域，删除 accepted 读穿标记。持久 DLQ 载荷通过既有发布路径保留。查询按 PG persisted → Redis failed → Redis accepted → not_found 顺序读取；任一真实 PG/Redis 读取失败返回 503，不伪装 `not_found`。integration 测试中的损坏状态通过 HTTP 返回 `message_state_unavailable`，不可达真实 Redis store 在 `message_status` 服务层 fail-closed。
- **服务端时间**：`server_time` 由服务端 `Utc::now()` 生成；测试同时校验 RFC3339Nano 可解析、`server_time_ms` 与解析时间毫秒一致、结果位于真实请求前后时钟窗口内；客户端提供的 `client_time` query 返回 400。

## 5. 证据脚本与入口

- 当前代码：[message_status.rs](../../../../../../syncwave-rust/services/collaboration/src/message_status.rs)、[message_store.rs](../../../../../../syncwave-rust/services/collaboration/src/message_store.rs)、[message_transfer.rs](../../../../../../syncwave-rust/services/collaboration/src/message_transfer.rs)、[message_persist.rs](../../../../../../syncwave-rust/services/collaboration/src/message_persist.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)。
- 测试：[message_status_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_status_integration.rs)、[message_send_status_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_send_status_e2e.rs)。
- 环境脚本：[start-isolated-message-status-stack.sh](scripts/start-isolated-message-status-stack.sh)、[stop-isolated-message-status-stack.sh](scripts/stop-isolated-message-status-stack.sh)、[run-status-tests.sh](scripts/run-status-tests.sh)、[probe-environment.sh](scripts/probe-environment.sh)。
- 原始日志：[cargo-status-integration.log](logs/cargo-status-integration.log)、[cargo-status-e2e.log](logs/cargo-status-e2e.log)、[cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)。
- 证据校验/扫描/清单：[message-status-evidence-check.log](logs/message-status-evidence-check.log)、[links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。

## 6. 边界与未执行项

- 本轮只实现 8.4 的发送结果与服务端时间；8.2/8.3 的剩余内容类型、批量发送、业务通知，8.6-8.18 的删除/清除/搜索/流式/选项矩阵均未实现。8.5 的 max-seq/by-seq 不因本任务重复验证。
- 未新增数据库迁移或表；`failed` 查询状态是 Redis 运维状态（与 accepted 状态同域、受 TTL 和可用性约束），持久失败载荷由 JetStream DLQ 保存，未另行写入 PostgreSQL 表。解码失败、无法取得发送者键的 poison 事件不能映射为可查询失败状态；临时/仅在线消息按设计不会成为 persisted，其状态按当前事实保持 accepted 至 TTL。
- 真实 Redis/PostgreSQL 容器级停止/重启下的 HTTP 503 故障矩阵未在 8.4 执行；本轮验证了损坏状态 HTTP 503、不可达 Redis store 的 fail-closed 和真实正常依赖路径，该故障矩阵仍由 12.3 承接。
- 未执行完整 message dispatch/persist 3.9/8.17 矩阵、并发/性能/EXPLAIN、搜索结果、流式终态、Web/Electron 或最终独立验收；本测试的终态失败 fixture 是隔离库中的真实 DB 冲突行，真实 worker 据此产生真实冲突死信，不是 mock 或内存替身。E2E 中只启动 msgtransfer/msgpersist 的真实子进程，未启动 realtime-push/outbox worker；因此 persisted 测试不等于完整推送/通知链；实际触发的是 persist 阶段 `room_seq_conflict`，transfer 阶段 dead-letter 分支共用同一失败记录方法且通过编译/正常分发路径覆盖，但未单独触发。
- 未提交/推送/归档/部署/清库/切 live；任务容器已停止，测试数据只保留在隔离 108 数据库中。
