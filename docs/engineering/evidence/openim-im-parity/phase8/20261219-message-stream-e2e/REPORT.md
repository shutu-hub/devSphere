# openim-im-parity Phase 8：流式消息真实多客户端端到端测试（任务 8.15）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.15（task_id=77）。状态：**真实双 Gateway/4 客户端的流式 E2E 已扩展并验证创建/追加/重连/结束/历史/同步/搜索/推送及无重复无丢失，真实依赖测试通过**。OpenSpec 进度 **72/126**（remaining 54，task_id=77 done=true）。该证据是实现者自测，不替代未参与实现的最终独立验收；本任务仅修改测试文件与证据/文档，无生产代码、迁移、依赖或 live 变更；未提交/推送/归档/部署。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[WS v5 契约](../../../../../../docs/engineering/openim-ws-v5-protocol-contract.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[Realtime 服务说明](../../../../../../syncwave-rust/services/realtime/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- **测试扩展**：在 [message_stream_ws_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_stream_ws_e2e.rs) 的原 8.13 真实双 Gateway 场景上加入任务 8.15 所需覆盖，而不新增生产代码、迁移或依赖：
  - 新增 `search_worker_env`，在终态 Worker 提交并收到 `stream.completed` 后启动真实 `collaboration-search-worker`；通过真实 `POST /v1/messages/search`（query=`world`、`room_ids=[room_id]`、`limit=10`）轮询，直到目标消息以最终信封出现，验证搜索索引、版本守卫与终端内容一致。
  - 新增真实活动成员历史检查：A、B 两个用户分别读取 `GET /v1/rooms/{room_id}/messages?limit=10`，核对目标消息 `id/content_type=stream/content/version=2`。
  - 新增公开同步检查：通过两个真实 `realtime-gateway` 的 `GET /v1/sync?limit=100`，分别以 A@Gateway A、A@Gateway B 与 B@Gateway A 读取 `rooms` 段，核对 `last_change_seq`、`last_message.id/content/version` 与终态一致。
  - 新增 `StreamWsClient::chunk_count`/`event_count`：对每个仍在线客户端断言 `stream.chunk` 的 `start_index=0/1/2` 与 `stream.completed` 恰一次；对重连后的 A2 断言未重放离线 chunk 0/1、恰收到 chunk 2 与一次 completed；以真实计数而非仅存在性检查证明无重复/无丢失。
  - 原 8.13 marker 保留，并新增 `stream_full_matrix_e2e=ok ...` marker；旧 [8.13 报告](../20261219-message-stream-ws/REPORT.md) 作为档案保留，当前测试仍是其严格超集。
- **语义不变量**：创建初始 Stream 通过真实消息发送/接受/持久化链路（version=1）并写入终态任务；3 个追加批次经真实 server→NATS to_push→realtime-push→双 Gateway 到达客户端；终态 Worker 启动前不得出现 `stream.completed` 或 `completed=true`；终态事务提交后才产生完成帧、最终信封、搜索任务与历史/同步更新；查询/同步/历史只在当前权限内返回。测试中没有新增客户端命令、订阅帧、生产端点或改动业务表。
- **证据边界**：8.15 是验证任务，目标是证明既有 8.11–8.14 的最终流式链路在真实多客户端、历史、同步、搜索与推送下收敛；不把本报告的通过解释为 8.17 完整消息矩阵、8.2/8.3/8.6/8.7 或 11.x 客户端完成。

## 2. 真实环境

- 隔离网络 `syncwave-jw-isolated`；全新 `syncwave-jw-regression-116-postgres`（PostgreSQL 17.11，Collaboration **13 个迁移**，Files 3 个迁移）、全新 116 NATS 2.11.17（16 个消息分片/48 个 consumers）、真实 Files server，以及既有隔离 Redis 7.4.11、MinIO RELEASE.2025-07-23T15-54-02Z 与 Identity。启动日志见 [start-stack.log](logs/start-stack.log)（`collaboration_migrations=13`，exit 0）。
- 最终验证在同一隔离 PG/Redis/NATS/Identity/Files 上启动真实 `collaboration-server`、`collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-stream-terminal`、`collaboration-search-worker`、`realtime-push` 与两个 `realtime-gateway` 子进程，并建立 4 个真实 WS v5 客户端（A/B 两用户各两设备，A1/B1 连 Gateway A，A2/B2 连 Gateway B）。测试进程不持有 Docker 权限；全部业务请求使用真实 HTTP/WS、真实运行时 PostgreSQL 角色、真实 Redis 与 NATS。
- 环境/二进制哈希见 [environment.log](logs/environment.log)：PostgreSQL 17.11、NATS 2.11.17、Redis 7.4.11、MinIO RELEASE.2025-07-23T15-54-02Z；`collaboration_server_binary_sha256=b55c1fca…`、`msgtransfer_binary_sha256=58377cf7…`、`msgpersist_binary_sha256=1c8385f3…`、`stream_terminal_binary_sha256=d6d5ce94…`、`search_worker_binary_sha256=a7fb29ad…`、`realtime_push_binary_sha256=5db1f159…`、`realtime_gateway_binary_sha256=9faf81c8…`，以及 `rust_image_ref=rust:1.93.0-slim-bookworm`/`rust_image_repo_digest=rust@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`。运行后快照：`collaboration_migrations=13`、`rooms=7`、`messages=33`、`search_documents=29`、`search_tasks=0`、`search_helpers=3`、`search_runtime_execute=3`、`search_gram_index=message_search_documents_grams_idx`、`outbox_pending=3`（包含回归夹具；目标消息细节见下）。真实目标消息为 `651118536957122956`，目标房间为 `651118536890014092`。
- 测试后先记录 [environment-posttest.log](logs/environment-posttest.log)，再停止 116 与基座隔离容器，见 [stop-isolated-message-stream-e2e-stack.log](logs/stop-isolated-message-stream-e2e-stack.log)。`social-it`/`syncwave-social-it` 保持运行且未被触碰；live `syncwave-s1-*` 保持 `Exited (255)`。未重启/切换 live，未清理共享 Redis 或既有数据。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 8.15 多客户端流式 E2E | `message_stream_ws_e2e`（ignored 显式运行）：**1 passed / 0 failed**，10.71s；marker: `stream_full_matrix_e2e=ok message_id=651118536957122956 room_id=651118536890014092 clients=4 gateways=2 initial_create_push=true reconnect_http_recovery=true active_chunk_counts_exact=true offline_chunk_not_replayed=true completed_count_exact=true history_a=true history_b=true sync_gateway_a=true sync_gateway_b=true sync_b_user=true search_worker=true search_after_terminal=true final_version=2 final_content_match=true` | [cargo-stream-ws-e2e.log](logs/cargo-stream-ws-e2e.log) |
| 8.14 终态正常回归 | `message_stream_terminal_e2e`：**1/1**，8.90s | [regression-8.14-terminal-e2e.log](logs/regression-8.14-terminal-e2e.log) |
| 8.12 Stream 状态回归 | `message_stream_state_e2e`：**1/1**，9.42s | [regression-8.12-stream-state-e2e.log](logs/regression-8.12-stream-state-e2e.log) |
| 8.9 搜索 API 回归 | `message_search_api_e2e`：**1/1**，12.89s；真实 13 迁移/PG/Identity/搜索 worker | [cargo-search-api-e2e.log](logs/cargo-search-api-e2e.log) |
| Collaboration unit | **69/69**，0.01s | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| Realtime unit | **85/85**，0.10s | [cargo-unit-realtime.log](logs/cargo-unit-realtime.log) |
| Post-test target state | 目标消息 version=2、`content_type=stream`、最终 packets=`["Hel","lo ","world"]`、`room_events` 含 `message.created`(change_seq=1)/`stream.completed`(change_seq=2)、目标终态任务 0、目标搜索文档 1、搜索任务 0；另有 1 个属于后续 8.12 回归夹具（`client_msg_id=state-one-…`）的非目标终态任务 | [posttest-stream-state.log](logs/posttest-stream-state.log)、[posttest-terminal-tasks.log](logs/posttest-terminal-tasks.log) |
| 静态检查 | Collaboration/Realtime 二进制构建、`cargo check --workspace --locked`、任务测试文件 Rustfmt、Collaboration+Realtime `clippy --features integration --tests --locked` 均 exit 0；既有 Collaboration lib 19 个警告保留，本任务测试无新增警告 | [build-collaboration-bins.log](logs/build-collaboration-bins.log)、[build-realtime-bins.log](logs/build-realtime-bins.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-collaboration-realtime.log](logs/cargo-clippy-collaboration-realtime.log)、[task-files-rustfmt-check.log](logs/task-files-rustfmt-check.log) |
| OpenSpec | **72/126**（remaining 54，task_id=77 done=true）；两个消息 change strict validate exit 0 | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |

- 最终验证由 [run-final-validation-driver.sh](scripts/run-final-validation-driver.sh) 驱动，[final-validation-driver.log](logs/final-validation-driver.log) 记录 `driver_exit_code=0`。包级 `cargo fmt -p syncwave-collaboration -p syncwave-realtime -- --check` 观察见 [cargo-fmt-packages-observed.log](logs/cargo-fmt-packages-observed.log)：exit 1，差异来自未由本任务修改的 `services/collaboration/src/stickers.rs`、`services/collaboration/tests/message_pipeline_v5_e2e.rs`、`services/realtime/src/push.rs`；本任务的 `message_stream_ws_e2e.rs` 由任务文件 Rustfmt 单独检查 exit 0。不把观察差异写成通过。
- 链接、秘密与证据一致性检查：[links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[message-stream-e2e-evidence-check.log](logs/message-stream-e2e-evidence-check.log)。
- 任务的真实测试入口、环境探测、日志与后续检查见 §5。测试没有使用 mock、内存库、SQLite 或固定成功返回。

## 4. 真实验证覆盖细节

- **四客户端/双 Gateway**：A、B 是两个真实 Identity 用户，各有两个独立登录会话；A1/B1 连接 Gateway A，A2/B2 连接 Gateway B。真实创建好友关系与群房间后，通过真实 HTTP 消息发送 API 创建初始 Stream，经真实 `msgtransfer`/`msgpersist` 持久化；4 个客户端都收到 `message.created`。
- **在线帧与重连**：真实追加 `start_index=0/1/2`、packets=`["Hel"]/["lo "]/["world"]`，每个在线客户端按顺序收到并经真实 NATS/Push/Gateway 投递；A2 在收到 chunk 0 后断开 Gateway B，chunk 1 只由仍在线客户端接收；A2 随后在 Gateway A 重新建立真实 WS 连接，确认新连接不重放离线 chunk，再通过真实 HTTP `GET /v1/messages/{id}/stream` 读取到 `next_index=2`、packets=`["Hel","lo "]`、`completed=false`，继续接收 chunk 2 与完成帧。
- **结束与终态门控**：`end=true` 后先不启动终态 Worker，3 个在线客户端均已收到全部 chunk，但 4 个客户端均无 `stream.completed`，HTTP stream 仍 `completed=false`；真实 PostgreSQL 中消息 version 仍为 1、目标终态任务存在。启动真实 `collaboration-stream-terminal` 后，终态事务提交，4 个客户端均收到实际 `stream.completed`，最终信封、version=2、change_cursor、metadata、room_acl_version 与 HTTP/PG 状态一致，目标终态任务归零。
- **无重复/丢失**：按客户端统计 `stream.chunk` 的每个 start_index 和 `stream.completed` 均恰好 1 次；A2 重连连接只收到其重连之后的 chunk 2 及一次完成帧，离线 chunk 0/1 未重放（已通过 HTTP 恢复）。这同时排除了重复推送和在线客户端漏帧。
- **历史/同步/搜索**：终态后 A/B 的 HTTP 历史都返回最终消息；Gateway A 上的 A、Gateway B 上的 A、以及 Gateway A 上的 B 三个 `/v1/sync` 读取都得到相同房间摘要（`last_change_seq=2`、`last_message` 最终 version=2 与最终信封内容）；启动真实 `collaboration-search-worker` 后，真实搜索 API 以 `world` + 房间范围查询得到目标消息的最终信封与 version=2，验证 terminal→search task→projection→API 的链路。Post-test 目标终态任务 0、目标搜索文档 1、全部搜索任务 0。
- **共享夹具说明**：post-test 的 `all_terminal_tasks=1` 来自随后运行的 8.12 状态回归所遗留的 `state-one-*` 夹具（[posttest-terminal-tasks.log](logs/posttest-terminal-tasks.log) 中列出其 message_id 与 client_msg_id），不是 8.15 目标消息；目标消息本身终态任务为 0。该既有夹具未清理。

## 5. 证据入口

- 测试：[message_stream_ws_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_stream_ws_e2e.rs)（同一真实流程同时输出 8.13 marker 与 8.15 marker；8.13 证据作为档案）。
- 环境/验证脚本：[start-isolated-message-stream-e2e-stack.sh](scripts/start-isolated-message-stream-e2e-stack.sh)、[stop-isolated-message-stream-e2e-stack.sh](scripts/stop-isolated-message-stream-e2e-stack.sh)、[run-stream-e2e-tests.sh](scripts/run-stream-e2e-tests.sh)、[run-cargo.sh](scripts/run-cargo.sh)、[check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh)、[probe-environment.sh](scripts/probe-environment.sh)、[collect-posttest-stream-state.sh](scripts/collect-posttest-stream-state.sh)、[collect-posttest-terminal-tasks.sh](scripts/collect-posttest-terminal-tasks.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[run-with-log.sh](scripts/run-with-log.sh)。
- 原始日志：见上表；另有 [start-stack.log](logs/start-stack.log)、[environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)、[stop-isolated-message-stream-e2e-stack.log](logs/stop-isolated-message-stream-e2e-stack.log)、[final-validation-driver.log](logs/final-validation-driver.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
- 校验工具：[check-links.js](logs/check-links.js)、[check-secrets.js](logs/check-secrets.js)、[check-message-stream-e2e-evidence.js](logs/check-message-stream-e2e-evidence.js)、[validate-openspec.js](logs/validate-openspec.js)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-git.js](logs/collect-git.js)、[collect-worktree.js](logs/collect-worktree.js)。

## 6. 边界与残余

- 本任务只完成 8.15 的流式多客户端/历史/同步/搜索/推送与不重复不丢失验证；8.2/8.3/8.6/8.7 的剩余消息能力、8.16-8.18 选项/完整矩阵/规格收口、8.17 的 1/5/10 分钟、500 成员/50 发送者持续矩阵以及 11.x 客户端 UI 均未包含。未执行最终独立验收。
- 本任务没有新增数据库迁移、生产代码、新依赖或客户端协议；只扩展真实测试并补充证据/文档。旧的 8.13 marker 仍在当前测试中，但 8.13 报告不包含 8.15 新增的历史/同步/搜索与计数断言，应作为档案而不是当前 8.15 证据。
- 测试后有一个非目标终态任务属于 8.12 回归夹具（`state-one-*`），已记录但未清理；目标消息终态任务为 0。共享 base Redis 中其他既有状态未清理。
- 未提交、推送、归档、部署、重启或切换 live；`social-it`/`syncwave-social-it` 保持运行，live `syncwave-s1-*` 保持 Exited；未修改用户数据。
- 包级 fmt 观察仍有未由本任务修改的 `stickers.rs`、`message_pipeline_v5_e2e.rs`、`services/realtime/src/push.rs` 格式差异（exit 1）；任务测试文件 Rustfmt 通过，未修改这些无关文件。

## 7. 结论

任务 8.15 规定的真实多客户端流式端到端测试（创建、追加、重连、结束、历史、同步、搜索、推送）已通过：4 个真实 WS 客户端跨两个真实 Gateway，最终历史、`/v1/sync`、终态后搜索与 PG 终态一致，逐客户端确认 chunk/completed 恰一次、无重复无丢失；相关 8.12/8.14/8.9 回归和单元测试通过。结论仅限 8.15 范围；8.17 完整矩阵、剩余消息能力、客户端 UI 与最终独立验收仍未完成。
