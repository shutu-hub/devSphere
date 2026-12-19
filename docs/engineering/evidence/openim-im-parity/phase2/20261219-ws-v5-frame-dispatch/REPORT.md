# 任务 2.3 真实依赖自测：WS v5 客户端发送与消息/流式/在线状态帧接入唯一最终 Gateway

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；任务：[tasks.md 2.3](../../../../../../openspec/changes/openim-im-parity/tasks.md)（task_id=10）；状态：**实现自测通过**（不是最终独立验收）；未提交、未推送、未归档、未部署、未重启/切换 live。

## 1. 结论

- 任务 2.3 补齐了一个真实协议缺口：Realtime Gateway 的客户端 `message.send` 此前没有解析/转发 v5 客户端 `metadata`，且传给 Collaboration 内部接受入口的 `sender_platform` 固定为 `unknown`；现在 Gateway 严格解析并转发完整 client metadata，并把已认证连接租约的平台传入 Collaboration 接受链，默认 `client_format_version=1`。
- 在全新隔离 129 栈（真实 PostgreSQL/Redis/NATS/Identity/Collaboration/双 Realtime Gateway/消息 worker）上，用真实 WebSocket 客户端进程连接两个 Gateway，完成 3/3 最终运行通过；覆盖：
  - `message.send` 完整 metadata：`message.accepted`（无 `room_seq`）→ 三个在线连接（A1@Gateway A、A2@Gateway B、B1@Gateway B）收到 `message.created`，`room_seq=1`，`sender_platform=win32`，客户端 `at_user_id_list`/`attached_info`/`ex`/`offline_push_info` 与 server `options` 字段完整回传；
  - 省略 metadata 的最小 `message.send`：默认 metadata/version=1，`message.created` 的 `room_seq=2`，仍由认证设备平台提供 `sender_platform=win32`；
  - `is_online_only=true`：`message.accepted`（无序号）→ 接收端 B1 收到 `message.ephemeral`（无 `room_seq`/`message_version`/`change_cursor`，server `options` 为 ephemeral），该消息不在历史中；
  - 真实撤回：`message.updated` 到达 A1/A2/B1，`room_seq` 保持 1，`message_version=2`、带 `change_cursor` 和 `recalled_by`；
  - 协议级错误：客户端 metadata 中出现服务端字段（`sender_platform`）→ 连接以 **1008** 关闭；语义级错误（重复 @ ID）→ 返回 `error` 帧 `invalid_request` 且连接保持可用。
- 非功能结果：Realtime lib **98/98**、Collaboration lib **70/70**、`cargo check --all-targets` exit 0、Rustfmt exit 0、真实服务构建 exit 0、最终 E2E **3/3** 通过。初始 E2E 暴露并修复了我们新增 client metadata 镜像的默认值缺陷（省略 metadata 时 `client_format_version` 原为 0，导致最小发送被 Collaboration 拒绝）；修复后连续 3 次通过，见 §5。
- 本轮只改协议发送/平台转发与对应测试；参考 Web/Electron 的 HTTP 接受路径没有变动（该路径由任务 11.2 的真实打包 Electron 测试覆盖）。流式帧与 presence 帧的实现未被本轮修改，分别复用任务 8.13/8.15 与 4.7 的真实双 Gateway 证据；Rust lib 测试同时复验这些帧的当前传输校验。未完成的 2.4-2.7、11.3-11.16、12.x 等任务不被本报告视为完成。
- OpenSpec 进度在本任务后为 **85/126**（remaining 41，task_id=10 done=true）。

## 2. 实现范围

### 2.1 本轮 production 变更

- [services/realtime/src/message_metadata.rs](../../../../../../syncwave-rust/services/realtime/src/message_metadata.rs)：新增与 Collaboration 客户端 metadata 线形一致的 `MessageSendMetadata` / `SendOfflinePushInfo`；手动 `Default` 保证 `client_format_version=1`；`deny_unknown_fields`、可省略字段默认值、`offline_push_info` 非对象/null 拒绝；线形只含客户端字段，不含 `options`/`sender_platform` 等服务端字段。
- [services/realtime/src/protocol.rs](../../../../../../syncwave-rust/services/realtime/src/protocol.rs)：`message.send` 客户端帧新增 `metadata` 默认字段；新增契约向量回归测试，验证 29 个向量中的全部 10 个客户端向量可由真实 Gateway parser 接受，并拒绝 metadata 中的服务端/未知字段和 null `offline_push_info`。
- [services/realtime/src/gateway.rs](../../../../../../syncwave-rust/services/realtime/src/gateway.rs)：`ClientFrame::MessageSend` 现在同时传入解析出的 metadata 与认证连接租约的 `platform`。
- [services/realtime/src/internal.rs](../../../../../../syncwave-rust/services/realtime/src/internal.rs)：Gateway 内部发送请求包含 metadata 与 `sender_platform`；序列化测试覆盖 Snowflake ID、metadata 与平台转发。
- [services/collaboration/src/http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)：内部接受入口接受可选 `sender_platform`（旧内部调用未提供时保持 `unknown`），并把该值作为 `MessageSender.platform` 进入真实 `message_accept`；客户端 metadata 继续由 Collaboration 的权威校验/Options 重算处理。
- [services/realtime/src/protocol_v5.rs](../../../../../../syncwave-rust/services/realtime/src/protocol_v5.rs)：仅更新模块注释，说明逐帧传输分发位于 `protocol.rs`，不再把 client metadata 留作后续任务。

### 2.2 语义边界

- Gateway 拒绝的是 JSON 结构/未知字段/字段类型/Id 语法错误（1008）；metadata 的数量、重复 @、长度、版本范围等语义错误由 Collaboration 权威校验并以 `invalid_request` 等 `error` 帧返回，连接保留——与 WS 契约 §6 的“帧解析错误 vs 语义错误”边界一致。
- `is_online_only`、`not_offline_push` 仍是客户端声明，server 重新分类 Options；`message.ephemeral` 只在线推送、无序号/版本/游标、不写入历史/搜索；`message.created` 只用于历史/持久消息。E2E 直接验证了在线唯一消息不进入历史。
- 本任务不改 `/v1/sync` v5 token/片段、消息内容类型注册表、删除/清除、流式 HTTP 状态机、presence 租约算法或 Web/Electron UI。

## 3. 环境与产物

- 隔离栈 namespace 129，网络 `syncwave-web-129-isolated`，host loopback：Identity `38501`、Collaboration `38502`、Gateway A `38503`、Gateway B `38504`。
- 版本：PostgreSQL **17.11**、Redis **7.4.11**、NATS **v2.11.17**；Identity 迁移 **3**、Collaboration 迁移 **13**、Notifications 迁移 **2**。
- 启动的真实 worker：`collaboration-msgtransfer`（`message_seq_worker_started`）、`collaboration-msgpersist`（`message_persist_worker_started`）、`collaboration-outbox`（`outbox_started`）、`realtime-push`（`message_push_started`）。两个 Realtime Gateway 均启动；已退役的 `realtime-router` 未启动。
- 测试客户端：Windows PowerShell **7.7.0**、Node **v24.24.0** 的标准 `WebSocket`（真实 `syncwave.ws.v5` 子协议）与真实 HTTP API；未使用浏览器 mock、fake Identity 或内存代发。
- 真实服务二进制由共享 target 卷中的当前源码版本构建，SHA-256 见 [service-binary-hashes.log](logs/service-binary-hashes.log)；构建日志 [build-services.log](logs/build-services.log)。
- 任务 2.3 没有产生新的 Electron 打包产物；参考 Web/Electron 打包与 E2E 证据仍以任务 11.2 为准。
- 完整环境、版本与工具记录见 [environment.log](logs/environment.log)。

## 4. 验证结果

### 4.1 真实双 Gateway E2E

执行：[ws_v5_send_dispatch_e2e.mjs](scripts/ws_v5_send_dispatch_e2e.mjs)（真实 HTTP/WS、双 Gateway、A 用户两个设备会话、B 用户一个会话；真实好友/群创建）。

最终通过日志：[ws-send-dispatch-e2e.log](logs/ws-send-dispatch-e2e.log)；稳定性复跑：[run2](logs/ws-send-dispatch-e2e-run2.log)、[run3](logs/ws-send-dispatch-e2e-run3.log)，均 `exit 0`。关键输出：

```
send_full_metadata: request_id=req23-send-full-... accepted_no_room_seq=true room_seq=1 sender_platform=win32 created_on=A1,A2,B1
send_minimal: request_id=req23-send-min-... room_seq=2 metadata_defaults=true sender_platform=win32
online_only: accepted_no_room_seq=true ephemeral_received=true ephemeral_no_seq=true options_ephemeral=true
updated: message_id=... room_seq=1 message_version=2 recalled_by=...
history: normal_present=true online_only_absent=true
error_protocol: sender_platform_in_client_metadata close_code=1008
error_semantic: duplicate_mention code=invalid_request connection_still_open=true
result: task_2_3_ws_send_dispatch=ok
```

E2E 断言的字段集与顺序：

- `message.accepted` 严格字段集（无 `room_seq`）与 request/client_msg/message/room 关联；
- `message.created` 外帧、data 字段集、server metadata 精确键集及 11 个 Options 键；正常消息 room_seq 从 1 到 2 递增，三设备一致；
- `message.ephemeral` 严格字段集、无序号/版本/游标、ephemeral Options、历史缺失；
- `message.updated` 严格字段集、同 room_seq、版本递增、change_cursor、recalled_by；
- 协议级非法字段 close 1008；语义级重复 @ 返回 `invalid_request` 且随后 ping/pong 证明连接仍可用。

### 4.2 协议回归与构建验证

| 检查 | 结果 | 日志 |
|---|---|---|
| 契约向量与 parser 单测（含新增 full/minimal metadata 及非法 metadata 用例） | Realtime lib **98/98** | [rust-unit-tests.log](logs/rust-unit-tests.log) |
| 共享 client metadata 默认/服务端字段模型 | Collaboration lib **70/70** | [rust-unit-tests.log](logs/rust-unit-tests.log) |
| `cargo check -p syncwave-realtime -p syncwave-collaboration --all-targets --locked --offline` | **exit 0** | [rust-check.log](logs/rust-check.log) |
| `rustfmt --check`（本轮变更文件） | **exit 0** | [rustfmt-check.log](logs/rustfmt-check.log) |
| 真实服务二进制构建（identity/collaboration/realtime/notifications bins + platform examples） | **exit 0** | [build-services.log](logs/build-services.log) |
| Node v24 标准 WS 客户端真实双 Gateway E2E | **3/3 通过** | [ws-send-dispatch-e2e.log](logs/ws-send-dispatch-e2e.log)、[run2](logs/ws-send-dispatch-e2e-run2.log)、[run3](logs/ws-send-dispatch-e2e-run3.log) |
| 启动/停止真实 129 栈（最终启动） | **exit 0** | [start-stack.log](logs/start-stack.log)、[stop-stack.log](logs/stop-stack.log) |

最终健康检查（停止前）：四个服务就绪探针均为 200，见 [final-health.log](logs/final-health.log)；停止后无 129 容器/卷/网络/临时测试 env 残留，共享 target 卷保留，见 [final-cleanup.log](logs/final-cleanup.log)。

### 4.3 覆盖映射（含本轮未重跑的既有真实证据）

| 2.3 要求的路径 | 本任务新证据 | 既有真实双 Gateway/协议证据 |
|---|---|---|
| `message.send` 接受与客户端 metadata/平台 | 本 E2E、realtime parser/internal 单测 | 3.9 HTTP 接受/主链证据（[REPORT](../../phase3/20261218-v5-e2e/REPORT.md)）；4.8/11.2 的发送/同步回归 |
| `message.accepted` / `message.created` | 本 E2E（三连接、双 Gateway、双正常消息） | 2.8 双 Gateway 跨进程重连/历史恢复（[REPORT](../20261218-ws-v5-cross-process/REPORT.md)） |
| `message.updated` | 本 E2E（真实撤回、三连接） | 11.2 真实打包 Electron 回归（[REPORT](../../phase11/20261219-ws5-sync-cache/REPORT.md)） |
| `message.ephemeral` | 本 E2E（仅在线消息、无序号、无历史） | 3.5 双 Gateway/临时消息 E2E（[REPORT](../../phase3/20261218-push-ephemeral/REPORT.md)） |
| `stream.chunk` / `stream.completed` | 本轮未改流式实现；Realtime lib 的 stream 帧严格校验通过 | 8.13 双 Gateway 多客户端在线帧与断线 HTTP 恢复（[REPORT](../../phase8/20261219-message-stream-ws/REPORT.md)）；8.15 多客户端/重放/搜索全矩阵（[REPORT](../../phase8/20261219-message-stream-e2e/REPORT.md)） |
| `presence` 快照/更新/后台状态 | 本轮未改 presence 实现；协议单测通过 | 4.7 真实双 Gateway/Identity 路由器/断线/订阅/后台状态（[REPORT](../../phase4/20261218-identity-presence/REPORT.md)） |
| 连接恢复/回放 | 本轮未改连接恢复实现 | 2.8 真实移除 Gateway A、A1 重连与历史恢复；8.15 流式中断后 HTTP 补齐 |
| 字段、排序、协议错误 | 本 E2E 的严格字段集、room_seq 顺序、close 1008、semantic error/error frame | 上述 2.8/3.5/4.7/8.13/8.15 报告中各自覆盖 |

没有把上述既有证据伪称为本轮重跑；本轮新增测试专门覆盖此前缺失的 WS client `message.send` metadata/platform 路径。

## 5. 失败与修复记录

- **首次真实 E2E 发现默认 metadata 缺陷**：`MessageSendMetadata` 初版使用 `#[derive(Default)]`，导致省略 `metadata` 时 `client_format_version` 为 `0`（协议/ Collaboration 只接受 ≥1）；第一个完整 metadata 消息成功后，第二个最小发送被 Collaboration 以 `invalid_request` 拒绝，测试在等待 `message.accepted` 时超时。日志保留：[ws-send-dispatch-e2e-initial-default-version-failure.log](logs/ws-send-dispatch-e2e-initial-default-version-failure.log)。修复为显式 `Default` 并加入单测后，3 次连续 E2E 通过。
- **首次启动脚本换行问题**：复制后的 bash 脚本被 PowerShell 写成 CRLF，首次执行末尾产生 `$'\r': command not found`（exit 127，但服务本身已启动）。已将两个 shell 脚本规范化为 LF，最终启动 exit 0；失败日志保留：[start-stack-initial-crlf-error.log](logs/start-stack-initial-crlf-error.log)。
- 初始任务构建、启动、E2E 的最终结果均通过；未修改无关服务、live、用户数据或任何迁移。并发工作树仍有其它任务的未提交改动，本轮证据绑定当前 HEAD + 服务二进制哈希。

## 6. 复现与证据

- 启动/停止：`bash scripts/start-isolated-stack.sh` / `bash scripts/stop-isolated-stack.sh`（WSL Ubuntu-22.04；namespace 129）。
- 构建与测试：`bash scripts/build-cargo.sh check -p syncwave-realtime -p syncwave-collaboration --all-targets --locked --offline`；`bash scripts/build-cargo.sh test -p syncwave-realtime -p syncwave-collaboration --lib --locked --offline`；真实 E2E：`node scripts/ws_v5_send_dispatch_e2e.mjs`（使用默认 38501-38504 或 `E2E_*_URL` 环境覆盖）。
- 证据辅助：[collect-openspec-progress.js](scripts/collect-openspec-progress.js)；OpenSpec 进度日志 [openspec-progress.log](logs/openspec-progress.log) 与 [openspec-instructions-apply.json](logs/openspec-instructions-apply.json)。
- 校验结果（2026-12-19）：`openspec validate openim-im-parity` 输出 `Change 'openim-im-parity' is valid`（[日志](logs/openspec-validate-openim-im-parity.log)）；相对链接检查全部存在（[日志](logs/link-check.log)）；本地凭据/凭据 URL 扫描 `matches=0`（[日志](logs/secret-scan.log)）。
- 相关文档：[WS v5 协议契约](../../../../openim-ws-v5-protocol-contract.md)、[总体验收计划](../../../../openim-im-parity-acceptance-plan.md)、[程序进展](../../../../../refactor/openim-im-parity-program.md)、[证据索引](../../README.md)、[Realtime 服务说明](../../../../../../syncwave-rust/services/realtime/README.md)。
- 全部原始日志、脚本与环境信息在本目录；未包含密码、token、DSN 或供应商秘密。

## 7. 结论边界

本报告完成的是任务 2.3 的协议接入及其真实双 Gateway 自测，不替代任务 2.4-2.7 的最终 `/v1/sync`/旧版本清理、11.x 的完整客户端 UI/真实打包验收、8.x 的内容类型/删除/搜索/流式剩余矩阵、12.x 的故障/性能/最终独立验收。任务 2.3 当前通过的是 Gateway 与真实标准 WS 客户端的协议行为；参考 Web/Electron 仍按最终设计通过 HTTP 接受入口发送，其既有打包验证属于任务 11.2。
