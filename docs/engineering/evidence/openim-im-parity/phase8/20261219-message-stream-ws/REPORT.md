# openim-im-parity Phase 8：v5 流式在线帧与双 Gateway 断线恢复（任务 8.13）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.13（task_id=75）。状态：**v5 `stream.chunk`/`stream.completed` 在线帧、Realtime Push/Gateway 严格校验、双 Gateway 多客户端与断线 HTTP 恢复已实现，并通过真实隔离栈验证**。该证据是实现者自测，不替代未参与实现的最终独立验收；无数据库迁移、无新依赖；未提交/推送/归档/部署；未重启或切换 live。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[WS v5 契约](../../../../../../docs/engineering/openim-ws-v5-protocol-contract.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[Realtime 服务说明](../../../../../../syncwave-rust/services/realtime/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- **Collaboration 在线事件**
  - [message_pipeline.rs](../../../../../../syncwave-rust/services/collaboration/src/message_pipeline.rs) 增加 `EVENT_STREAM_CHUNK`、`EVENT_STREAM_COMPLETED` 与 `MessageStreamChunkData`/`MessageStreamCompletedData`；完成数据携带提交后的 `message_version`、真实 `change_cursor`、`room_acl_version`、最终规范信封、`created_at`、server metadata 与 `completed_at`。
  - [message_publisher.rs](../../../../../../syncwave-rust/services/collaboration/src/message_publisher.rs) 增加通用 `publish_push`（Push stage），发布失败返回受控错误；[message_stream.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream.rs) 在真实 Redis CAS 成功后发布 `stream.chunk`，幂等 no-op 不发布；[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs) 将现有 server Publisher/IdGenerator 传入追加路径。
  - [message_stream_terminal.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream_terminal.rs) 在 PostgreSQL 终态事务提交后、删除终态任务并释放事务后发布 `stream.completed`；事件内容全部来自整次本地事务的提交结果。NATS/发布失败只记录固定 code，不回滚、不阻塞、不重试持久化终态。Terminal Worker 启动时校验 NATS publisher 配置（NATS URL、message-api 凭据、分片数、Sonyflake 实例），但不在启动时要求 NATS 在线。
  - [message-stream-terminal.env.example](../../../../../../syncwave-rust/deploy/config/message-stream-terminal.env.example) 增加 completion 发布所需 NATS/分片/Sonyflake 配置，并说明 NATS 仅用于提交后的在线加速路径。
- **Realtime 帧与路由**
  - [protocol.rs](../../../../../../syncwave-rust/services/realtime/src/protocol.rs) 新增 `StreamChunkFrameData`/`StreamCompletedFrameData` 与 `stream_chunk_frame`/`stream_completed_frame`；`deny_unknown_fields` 精确字段，chunk 校验包数、总字节和 end 语义，completed 校验最终规范信封、`content_type=stream`、历史/持久 metadata、版本/游标/时间顺序。构造器拒绝非法数据。
  - [push.rs](../../../../../../syncwave-rust/services/realtime/src/push.rs) 接受并严格解码 `stream.chunk`/`stream.completed` 内部事件，新增独立指标；chunk 按 `room_seq` 可见成员（含发送者、无 metadata）投递，completed 按 `room_seq` 可见成员并在 server metadata 上应用 `is_sender_sync`；事件类型、metadata、字段、分片归属非法时进入既有毒事件/DLQ 分类。
  - [gateway.rs](../../../../../../syncwave-rust/services/realtime/src/gateway.rs) 将两种事件加入 `NodeDelivery` allowlist 并逐帧严格校验；`protocol_v5.rs` 的冻结协议向量测试新增两种帧的解码/校验覆盖。
- **订阅与恢复语义**：没有新增客户端 stream append 命令、room subscription 或订阅帧；在线帧沿现有 active 成员/可见性路径广播。终态前客户端只可把 `stream.chunk.end=true` 当作发送方结束；`stream.completed` 才是 PG 终态后的最终快照。新 WebSocket 连接不重放离线 chunk，客户端以真实 HTTP `GET /v1/messages/{id}/stream` 补齐缺口后继续接收在线帧；NATS 瞬时丢失的在线帧同样由该 HTTP 状态及既有历史/同步路径恢复。
- 无新数据库迁移、无新 workspace 依赖；`syncwave-rust/services/collaboration/Cargo.toml` 仅登记真实 ignored test target。

## 2. 真实环境

- 隔离网络 `syncwave-jw-isolated`；基座为隔离 MinIO、Redis 7.4.11、Identity；任务开始时重建隔离 PostgreSQL 17.11 容器 `syncwave-jw-regression-112-postgres`（全新 `syncwave_files`/`syncwave_collaboration` 数据库、runtime/migrator 角色、Files 3 个与 Collaboration 11 个迁移）、NATS 2.11.17 容器/卷（16 个消息分片/48 个 consumers）以及真实 Files server；初始 `files_rows=0`、`file_references=0`、`outbox_pending=0`。最终启动日志见 [start-stack.log](logs/start-stack.log)（`start_stack_exit_code=0`）。
- 最终验证前重建 112 栈，并在同一隔离 PG/Redis/NATS/Identity/Files 上运行真实 `collaboration-server`、`collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-stream-terminal`、`realtime-push` 与两个 `realtime-gateway` 子进程；全部业务请求使用真实 HTTP/WS、真实运行时 PostgreSQL 角色、真实 Redis 用户和真实 NATS。测试进程不持有 Docker 权限；8.14 故障回归由既有宿主机协调器停止/启动真实容器，测试进程只通过同步文件协调。
- 最终环境快照见 [environment.log](logs/environment.log)：PostgreSQL 17.11、NATS 2.11.17、Redis 7.4.11、MinIO RELEASE.2025-07-23T15-54-02Z；`social-it`/`syncwave-social-it` 保持运行且未被触碰，live `syncwave-s1-*` 保持 `Exited (255)`。最终验证后先记录 [environment-posttest.log](logs/environment-posttest.log)，再停止 112 栈与基座隔离容器（[stop-isolated-message-stream-ws-stack.log](logs/stop-isolated-message-stream-ws-stack.log)）；停止后 live `syncwave-s1-*` 仍为 `Exited (255)`，`social-it`/`syncwave-social-it` 保持运行。
- 早期 harness 试跑因测试宿主缺少 Social caller token、token 长度不符合生产校验、以及真实群创建要求好友关系而失败；这些是测试装配缺失，修正为使用合法 token 长度和真实好友申请后通过。试跑日志保存在 [trials](logs/trials/) 供追溯，不作为最终验证结果。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 8.13 双 Gateway/多客户端真实 E2E | `message_stream_ws_e2e`（ignored 显式运行）：**1 passed / 0 failed**，9.14s；marker：`stream_ws_e2e=ok message_id=651104777005980044 room_id=651104776955648396 room_seq=1 clients=4 gateways=2 reconnect=ok offline_chunk_not_replayed=true no_completed_before_worker=true completed_after_worker=true message_version=2 change_cursor=2 final_content_match=true metadata_match=true` | [cargo-stream-ws-e2e.log](logs/cargo-stream-ws-e2e.log) |
| Collaboration unit | `cargo test -p syncwave-collaboration --lib --locked`：**62 passed / 0 failed** | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| Realtime unit | `cargo test -p syncwave-realtime --lib --locked`：**85 passed / 0 failed**，包含新增 stream frame protocol/push/Gateway/冻结向量测试 | [cargo-unit-realtime.log](logs/cargo-unit-realtime.log) |
| 8.14 终态正常回归 | `message_stream_terminal_e2e`：**1 passed / 0 failed**，7.76s | [regression-8.14-terminal-e2e.log](logs/regression-8.14-terminal-e2e.log) |
| 8.14 真实依赖故障回归 | `message_stream_terminal_fault_e2e`：**1 passed / 0 failed**，46.29s；真实停止/重启 112 PostgreSQL、基座 Redis、112 NATS，宿主日志含 `postgres_restarted=true`、`redis_restarted=true`、`nats_restarted=true`、`test_exit_code=0` | [regression-8.14-terminal-faults.log](logs/regression-8.14-terminal-faults.log) |
| 8.12 Stream 状态回归 | `message_stream_state_e2e`：**1 passed / 0 failed**，8.15s；含真实并发 CAS、重启恢复、ended/expired 与 pending | [regression-8.12-stream-state-e2e.log](logs/regression-8.12-stream-state-e2e.log) |
| 静态检查 | Realtime 二进制构建、`cargo check --workspace --locked`、任务 10 个 Rust 文件 Rustfmt、Collaboration+Realtime `clippy --features integration --tests --locked` 均 exit 0；clippy 保留既有 Collaboration lib 19 个及其他既有测试警告，来自本任务的帧/Push/Gateway/E2E 代码无新增警告 | [build-realtime-bins.log](logs/build-realtime-bins.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[task-files-rustfmt-check.log](logs/task-files-rustfmt-check.log)、[cargo-clippy-collaboration-realtime.log](logs/cargo-clippy-collaboration-realtime.log) |
| Post-test PG 状态 | `messages.version=2`、最终规范信封 `["Hel","lo ","world"]`、`room_events(stream.completed)` `change_seq=2`、目标消息终态任务=0 | [posttest-stream-ws-state.log](logs/posttest-stream-ws-state.log) |

- 包级/全仓 `cargo fmt` 观察值见 [cargo-fmt-packages-observed.log](logs/cargo-fmt-packages-observed.log)：exit 1，唯一差异来自未由本任务改动的 `syncwave-rust/services/collaboration/tests/message_pipeline_v5_e2e.rs`；任务文件 Rustfmt 已单独 exit 0。本任务不修改该文件，也不把观察差异写入通过项。
- OpenSpec 进度见 [openspec-progress.log](logs/openspec-progress.log)：**68/126**（remaining 58，task_id=75 done=true）；两个消息相关 change strict validate exit 0，见 [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) 与 [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)。
- 相对链接检查、秘密扫描与证据一致性检查日志见 [links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[message-stream-ws-evidence-check.log](logs/message-stream-ws-evidence-check.log)。

## 4. 真实验证覆盖细节

- 真实用户 A/B 各建立两个独立登录会话，共 4 个真实 WS v5 客户端：A1/B1 连 Gateway A，A2/B2 连 Gateway B；真实创建好友关系与群房间（A 为 owner，B 为成员）。初始 Stream 通过真实 HTTP 消息发送 API 创建，经真实 `msgtransfer`/`msgpersist` 完成 PostgreSQL 持久化（`room_seq=1`）和 metadata 写入。
- 三个真实 HTTP append 批次 `start_index=0/1/2`、`packets=["Hel"]/["lo "]/["world"]`，经真实 `collaboration-server` → NATS `to_push` → 真实 `realtime-push` → 两个真实 Gateway 在线投递。测试逐帧严格核对 `stream.chunk` 顶层/data 字段集、`message_id/room_id/room_seq/sender_id/start_index/packets/end/room_acl_version`，并确认无 metadata/`message_version`。
- A2 在收到 chunk 0 后断开 Gateway B；chunk 1 只由仍在线客户端接收。A2 随后沿用原真实登录会话重新签发一次性票据，在 Gateway A 重新连接，直接验证新连接没有收到离线 chunk 1（没有从 NATS/Redis 重放），再通过真实 `GET /v1/messages/{id}/stream` 读取到 `next_index=2`、`packets=["Hel","lo "]`、`end_received=false`、`completed=false`；恢复完成后继续接收 chunk 2 与最终完成帧。
- `end=true` 后先不启动终态 Worker（真实 server/msgtransfer/msgpersist/push/双 Gateway 都在运行），3 个在线 chunk 均到达且无 `stream.completed`；真实 Redis 状态结束，但真实 PostgreSQL `messages.version` 仍为 1、`message_stream_terminal_tasks` 该消息任务数为 1、HTTP `completed=false`。启动真实 `collaboration-stream-terminal` 后，终态事务提交，4 个客户端（包括重连后的 A2）均收到 `stream.completed`；测试核对最终规范信封、`message_version=2`、`change_cursor`、真实 server metadata（与 PostgreSQL 持久行包含 11 键 options 的 metadata 一致）、`room_acl_version`、`room_seq`、`created_at`/`completed_at`，并检查 PG 最终内容、`room_events` 与 HTTP completed/version/cursor 一致、目标终态任务删除。
- `stream.completed` 数据字段集逐项严格核对，且测试验证了“PG 提交前无完成帧、提交后才出现”这一协议不变量；`stream.chunk.end=true` 本身没有触发客户端完成状态。
- Realtime 单测覆盖 chunk/completed frame 字段拒绝、Push 对 sender_sync/成员可见性的既有语义（chunk 不因 metadata 排除发送者；completed 可按 server metadata 排除发送者）、Gateway 非法帧 fail-closed、冻结协议向量解码；真实 E2E 覆盖跨节点多客户端。
- 所有验证使用真实 PostgreSQL/Redis/NATS/Identity/Files 进程和真实 HTTP/WS，不使用 mock、内存库、SQLite 或固定成功返回。

## 5. 证据入口

- 代码：[message_pipeline.rs](../../../../../../syncwave-rust/services/collaboration/src/message_pipeline.rs)、[message_publisher.rs](../../../../../../syncwave-rust/services/collaboration/src/message_publisher.rs)、[message_stream.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream.rs)、[message_stream_terminal.rs](../../../../../../syncwave-rust/services/collaboration/src/message_stream_terminal.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[protocol.rs](../../../../../../syncwave-rust/services/realtime/src/protocol.rs)、[push.rs](../../../../../../syncwave-rust/services/realtime/src/push.rs)、[gateway.rs](../../../../../../syncwave-rust/services/realtime/src/gateway.rs)、[protocol_v5.rs](../../../../../../syncwave-rust/services/realtime/src/protocol_v5.rs)。
- 测试：[message_stream_ws_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_stream_ws_e2e.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml)；新增/扩展的单元测试位于 Realtime `protocol.rs::tests`、`push.rs::tests`、`gateway.rs::tests`、`protocol_v5.rs::tests`。
- 配置：[message-stream-terminal.env.example](../../../../../../syncwave-rust/deploy/config/message-stream-terminal.env.example)。
- 环境与验证脚本：[start-isolated-message-stream-ws-stack.sh](scripts/start-isolated-message-stream-ws-stack.sh)、[stop-isolated-message-stream-ws-stack.sh](scripts/stop-isolated-message-stream-ws-stack.sh)、[run-stream-ws-tests.sh](scripts/run-stream-ws-tests.sh)、[run-stream-terminal-faults-112.sh](scripts/run-stream-terminal-faults-112.sh)、[check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[probe-environment.sh](scripts/probe-environment.sh)、[collect-posttest-stream-state.sh](scripts/collect-posttest-stream-state.sh)、[run-with-log.sh](scripts/run-with-log.sh)。
- 原始日志：见上表；另有 [final-validation-driver.log](logs/final-validation-driver.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)、[start-stack.log](logs/start-stack.log)、[stop-isolated-message-stream-ws-stack.log](logs/stop-isolated-message-stream-ws-stack.log) 与 [artifact-sha256.txt](logs/artifact-sha256.txt)。
- 校验工具与日志：[check-links.js](logs/check-links.js)、[check-secrets.js](logs/check-secrets.js)、[validate-openspec.js](logs/validate-openspec.js)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-git.js](logs/collect-git.js)、[collect-worktree.js](logs/collect-worktree.js)、[check-message-stream-ws-evidence.js](logs/check-message-stream-ws-evidence.js)。

## 6. 边界与残余

- 任务 8.15 仍负责完整多客户端历史/同步/搜索/重复丢失矩阵及最终独立验收；本任务未实现客户端流式 UI（11.10）或任何新客户端订阅协议。
- 在线帧是提交后的加速路径：Collaboration 端 NATS 发布失败只记录，不写独立 outbox，不重试；丢失的 chunk/completed 由 HTTP stream、历史或同步恢复。终态 Worker 已要求 NATS 发布配置，但启动时不要求 NATS 在线；NATS 不可用不会阻塞 PostgreSQL 终态提交（8.14 故障回归仍通过）。
- 共享隔离基座 Redis 保留了此前测试栈的 stream 活动索引；最终验证中终态 Worker 对一个已不存在历史消息（`651104050720349517`）报 `message_not_found` 并保留一个非目标终态任务（posttest `all_terminal_tasks=1`），目标消息本身终态任务为 0。这是未清理测试 Redis 的历史状态，不是 8.13 目标消息路径；按用户数据约束未清理既有 Redis。下一次全新 Redis/测试栈不会出现该条目。
- 同包 `cargo fmt -p syncwave-collaboration -p syncwave-realtime -- --check` 仍因未由本任务改动的 `syncwave-rust/services/collaboration/tests/message_pipeline_v5_e2e.rs` 报告格式差异（exit 1）；任务触及的 Rust 文件单独 Rustfmt exit 0。未修改该无关文件。
- 未执行 500 成员/长流/并发性能、真实客户端 UI、完整搜索投影 worker/API、8.2/8.3/8.6-8.10 或最终独立验收；本报告不构成整体消息能力或 8.15 通过声明。无迁移、无 mock、无 live 切换；未提交、推送、归档或部署。

## 7. 结论

任务 8.13 规定的 v5 流式 `stream.chunk`/`stream.completed` 在线帧、订阅/恢复语义与真实双 Gateway 多客户端断线重连验证已实现，并通过最终隔离栈验证与 8.12/8.14 回归。结论仅限 8.13 范围；8.15 完整多客户端/历史/同步/搜索矩阵、客户端 UI 与最终独立验收仍未完成。
