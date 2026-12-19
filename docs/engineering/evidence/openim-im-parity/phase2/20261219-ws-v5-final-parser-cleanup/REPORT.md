# 任务 2.6 真实依赖自测：参考 Web/Electron 与 Gateway 协议解析器收口到唯一最终 v5 契约

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；任务：[tasks.md 2.6](../../../../../../openspec/changes/openim-im-parity/tasks.md)（task_id=13）；状态：**实现自测通过**（不是最终独立验收）；未提交、未推送、未归档、未部署、未重启/切换 live。

## 1. 结论

- 任务 2.6 的协议解析器收口完成。Gateway 与参考 Web/Electron 的协议路径此前已经只接受 `syncwave.ws.v5`；本轮确认没有待删除的旧版本成功分支，清理了残留的旧版本专用拒绝测试向量、旧持久化帧/旧握手测试分支，以及参考客户端本地待发记录的旧 ACK/缺失 `contentType` 兼容迁移，生产协议路径保持只接受当前最终 v5 契约。
- 清理后的当前契约验证全部通过：
  - `pnpm --dir syncwave-web typecheck`：exit 0；Web 单测 **123/123**；
  - Node v5 契约能力矩阵/向量测试 **3/3**；
  - Realtime lib 单测 **98/98**（覆盖 Gateway 当前协议解析、NodeDelivery v5 校验、presence/stream/推送协议）；
  - `rustfmt --check -p syncwave-realtime`：exit 0；真实服务二进制构建 exit 0；
  - 真实隔离 **130** 栈（PostgreSQL 17.11/Redis 7.4.11/NATS v2.11.17、Identity/Collaboration/双 Gateway/msgtransfer/msgpersist/outbox/realtime-push）上，使用当前 v5 协议驱动的真实双 Gateway 集成 **2/2** 通过，四个服务 `/health/ready` 均为 200；
  - 代码搜索（协议生产代码 + 当前协议/契约测试范围）中旧协议标识 `syncwave.ws.v1–v4`、`message.persisted`、`legacy_frames`、旧 ACK 迁移标识均为 0 匹配。
- 任务 2.6 没有扩大同步或客户端 UI 范围；任务 2.7 的同步测试/验收计划旧版本断言清理、任务 2.4/2.5 的最终 `/v1/sync` 片段、11.16 的参考 Web/Electron 旧入口和最终客户端清理仍未完成。
- OpenSpec 进度变为 **86/126**，remaining **40**，task_id=13 done=true（见 [openspec-progress.log](logs/openspec-progress.log)）。

## 2. 实现与清理

### 2.1 生产代码变化

协议解析器/传输生产的协议版本逻辑原先已经只接受 v5，本轮没有新增或保留双版本解码；同时删除了参考客户端中旧本地待发状态的兼容入口：

- [syncwave-web/src/features/chat/model/pending.ts](../../../../../../syncwave-web/src/features/chat/model/pending.ts)：删除 `legacyAckRecord`、`legacy_ack` 以及针对旧 ACK 形状（含 `roomSeq` 等）的字段归一化。当前 `PendingAck` 只接受精确的 `{messageId, createdAt}` 形状；无法解释的存储 ACK 以通用的 `unconfirmed`/`unknown` 状态恢复并将 `ack` 置空，不再把旧版本发送结果作为可选迁移路径。缺失或未知 `contentType` 的本地记录也改为当前最终契约下的 fail-closed：`failed/invalid_content_type`，不再默认迁移为 `text/plain` 的旧待发记录。
- [syncwave-web/src/features/chat/format.ts](../../../../../../syncwave-web/src/features/chat/format.ts)：删除仅旧的 `legacy_ack` 错误文案。
- [syncwave-web/src/features/chat/model/messages.ts](../../../../../../syncwave-web/src/features/chat/model/messages.ts) 与 [chat-validation.ts](../../../../../../syncwave-web/src/shared/api/chat-validation.ts)：只更新协议注释，移除“v4”旧版本标签；当前 created/after_seq/acceptance 行为不变。
- [syncwave-rust/services/realtime/src/protocol.rs](../../../../../../syncwave-rust/services/realtime/src/protocol.rs)、[protocol_v5.rs](../../../../../../syncwave-rust/services/realtime/src/protocol_v5.rs)、[gateway.rs](../../../../../../syncwave-rust/services/realtime/src/gateway.rs)：生产逻辑仍只接受 `PROTOCOL_VERSION=5`；注释从“retired v4”改为通用的“非当前版本”描述。Gateway/NodeDelivery 的生产拒绝逻辑未改变。

### 2.2 测试、向量和断言清理

- [ws_v5_contract.json](../../../../../../syncwave-rust/tests/fixture/ws_v5_contract.json)：
  - 删除旧版本专用握手向量 `H-V4`、`H-V3`；`H-LIST` 改为当前+非当前协议列表（`syncwave.ws.v5, syncwave.ws.v6`）；
  - 删除整个 `legacy_frames` 区（`L-V4-PING/SEND/READ/CREATED`）；
  - `openim-identity` 能力矩阵的向量引用从 `H-V4` 改为 `H-V6`；
  - 保留全部当前 v5 帧/能力矩阵向量和通用非当前版本拒绝向量。
- [protocol_v5.rs](../../../../../../syncwave-rust/services/realtime/src/protocol_v5.rs) 测试与 [ws_v5_contract.test.mjs](../../../../../../syncwave-rust/tests/fixture/ws_v5_contract.test.mjs)：删除 `legacy_frames` 必需断言、`H-V4` 断言和测试名中的 v4 标签；保留精确 v5 握手、通用拒绝和非当前版本 6 的版本拒绝断言。
- [protocol.rs](../../../../../../syncwave-rust/services/realtime/src/protocol.rs) 测试：删除 v1/v2/v3/v4 客户端帧循环和 `message.persisted` 客户端输入分支；改为通用非当前版本 6 的拒绝断言，并验证当前服务端帧类型（`message.updated`/`message.created`）仍不能作为客户端输入。
- [gateway.rs](../../../../../../syncwave-rust/services/realtime/src/gateway.rs) 测试：删除 NodeDelivery 的 v4/v3/v2 旧版本和旧 `message.persisted` 事件分支，用版本 6 覆盖非当前帧拒绝，保留未知事件/帧类型、缺失版本和当前协议校验。
- [syncwave-web/tests/protocol.test.mjs](../../../../../../syncwave-web/tests/protocol.test.mjs)：删除旧版本 1–4、`message.persisted` helper/用例和 v3/v4 专项输入；用 `PROTOCOL_VERSION + 1` 验证通用非当前版本拒绝，保留当前帧严格字段/未知字段/Snowflake ID 拒绝用例。
- [syncwave-web/tests/pending.test.mjs](../../../../../../syncwave-web/tests/pending.test.mjs)：删除旧 v3 ACK 迁移用例，改为当前 ACK 精确形状与非法存储 ACK 的通用 fail-closed 用例；缺失 `contentType` 记录按当前契约失败。
- [syncwave-web/tests/realtime-v3.e2e.mjs](../../../../../../syncwave-web/tests/realtime-v3.e2e.mjs)：Main 协议 fixture 的无效 ready/帧版本用例从旧版本 3 改为非当前版本 6；文件名和测试入口名保留，最终客户端入口清理仍归 11.16。
- 共同保持：非当前版本、未知帧类型、非法 ID、额外字段和非法 metadata 继续按当前契约 fail-closed 拒绝；这属于当前契约的统一输入校验，不再以旧版本专用成功/拒绝向量表达。

### 2.3 文档

- 参考客户端 [syncwave-web/README.md](../../../../../../syncwave-web/README.md) 与实时服务 [README.md](../../../../../../syncwave-rust/services/realtime/README.md) 更新了当前 v5 协议、BFF 透传 v5 token、`message.send` metadata/platform 转发的现有事实，并删除了旧 v3/v4 测试/旧 ACK 迁移的过时描述。
- 契约状态、能力验收计划、OpenSpec design/tasks 与程序进展更新见 §6 索引。

## 3. 环境与产物

- 真实隔离栈 namespace **130**，网络 `syncwave-web-130-isolated`；host loopback：Identity `38601`、Collaboration `38602`、Gateway A `38603`、Gateway B `38604`。
- 版本：PostgreSQL **17.11**、Redis **7.4.11**、NATS **v2.11.17**；Identity 迁移 **3**、Collaboration 迁移 **13**、Notifications 迁移 **2**。
- 栈内真实 worker：`collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-outbox`、`realtime-push`；已退役的 `realtime-router` 未启动。真实启动/就绪摘要见 [start-stack.log](logs/start-stack.log)，停止后清理见 [stop-stack.log](logs/stop-stack.log) 与 [final-cleanup.log](logs/final-cleanup.log)。
- 客户端单测环境：Windows、Node **v24.24.0**、pnpm **10.10.0**；Rust 构建镜像 `rust:1.93.0-slim-bookworm`；当前服务二进制 SHA-256 见 [service-binary-hashes.log](logs/service-binary-hashes.log)，构建日志见 [build-services.log](logs/build-services.log)。
- 协议 fixture 的 Electron 补充回归使用任务 11.2 的既有打包应用（`同频.exe`，文件信息/哈希见 [packaged-electron-used.log](logs/packaged-electron-used.log)）。该应用未在本轮重建，Main 协议解析路径在本轮生产代码中未改变；本轮生产 Web 变更只涉及本地待发存储兼容清理。因此该 1/1 仅作为协议 fixture 补充回归，不作为当前打包应用的最终验收；当前应用包重跑仍归 2.7/11.15。
- 完整环境/工具与结果摘要见 [environment.log](logs/environment.log)。

## 4. 验证结果

| 验证 | 结果 | 证据 |
|---|---|---|
| Web TypeScript 类型检查（`pnpm --dir syncwave-web typecheck`） | **exit 0** | [web-typecheck.log](logs/web-typecheck.log) |
| Web 单元/协议测试（`pnpm --dir syncwave-web test`） | **123/123** 通过 | [web-unit-tests.log](logs/web-unit-tests.log) |
| Node WS v5 契约矩阵/向量测试 | **3/3** 通过 | [node-ws-v5-contract.log](logs/node-ws-v5-contract.log) |
| Realtime lib 测试（含协议解析、Gateway NodeDelivery、presence/stream/push） | **98/98** 通过 | [rust-realtime-lib-tests.log](logs/rust-realtime-lib-tests.log) |
| `cargo fmt --check -p syncwave-realtime` | exit 0 | [rustfmt-check.log](logs/rustfmt-check.log) |
| 真实服务构建（identity/collaboration/realtime/notifications bins + platform examples） | exit 0 | [build-services.log](logs/build-services.log) |
| 真实 130 栈双 Gateway 当前 v5 协议集成（task 2.3 当前协议驱动复跑） | **2/2** 通过 | [ws-v5-parser-e2e.log](logs/ws-v5-parser-e2e.log)、[run2](logs/ws-v5-parser-e2e-run2.log) |
| 服务就绪检查（四个端口 `/health/ready`） | **200/200/200/200** | [final-health.log](logs/final-health.log) |
| 打包 Electron Main 协议 fixture（既有 11.2 包，补充回归） | **1/1** 通过 | [electron-main-protocol-fixture.log](logs/electron-main-protocol-fixture.log) |
| 当前协议生产/测试范围旧版本标识搜索 | 0 匹配 | [current-contract-code-search.log](logs/current-contract-code-search.log) |

真实 Gateway 集成驱动以标准 Node WebSocket 连接两个真实 Gateway，实际创建用户/好友/群并执行 `message.send` 的 full/minimal metadata、`message.accepted`、跨节点 `message.created`、ephemeral、撤回 `message.updated`、协议 1008 和语义错误连接保留流程；输出 `result: task_2_3_ws_send_dispatch=ok`，请求 ID 前缀 `req23` 为驱动沿用标识。全部服务、身份、PG/Redis/NATS 和消息 worker 均为真实进程，无 mock 或内存替身。

## 5. 过程与失败记录

- 首次 `cargo fmt --check -p syncwave-realtime` 发现两处格式差异（`gateway.rs` 的单项循环和 `protocol.rs` 的 `format!` 换行）；按 rustfmt 调整后复跑 exit 0，测试日志为最终通过版本。
- 代码搜索以 `rg` 执行；两种限定范围内“无匹配”返回 exit 1，这是预期的结果，已在日志中标记 `exit=1`，不代表命令故障。
- 未出现真实功能测试失败、服务启动失败或回滚性缺陷；最终所有功能/构建检查通过。

## 6. 边界与后续

- **不属于本任务完成范围**：任务 2.4/2.5 的最终 `/v1/sync` 组合 token/权威片段（本人资料/设置、会话片段等）；任务 2.7 的同步测试与验收计划清理/最终真实 E2E；8.2-8.18 消息类型/选项/搜索/删除；11.16 的参考客户端旧入口和最终状态清理；12.x。 
- 当前 Web 测试中仍保留同步契约的旧 token/旧 ACK 断言（例如 `chat-validation.test.mjs` 的 v3/v4 token 拒绝、`sync.test.mjs`/`chat-policy.test.mjs` 的 v4 token fixture、`chat-stickers.e2e.mjs` 的 v4 token 断言、Realtime `internal.rs` 的 sync v3 段测试）；这些是任务 2.7 的同步/验收测试清理范围，不改变当前 Gateway/协议解析器的 v5 生产实现。 
- `syncwave-rust/tests/fixture/realtime_ws_v3.mjs` 等历史 v3 fixture 脚本仍作为旧证据清单中的档案文件存在，未被当前测试入口加载；其删除涉及修订历史证据清单，归后续 2.7/11.16/12.8 文档清理，不在本任务伪装为已删除。
- 本轮未重建当前 Web 打包应用；最终当前包的真实 Electron 全链路验收仍由 2.7/11.15 完成。 
- 未提交、未推送、未归档、未部署、未重启或切换 live；未清理或覆盖用户数据。130 隔离栈容器/卷/网络和临时 env 已清理，共享 `syncwave-s1-target` 保留；其它 stack 未触碰。

## 7. 校验与证据索引

- 校验结果（2026-12-19）：`openspec validate openim-im-parity` 输出 `Change 'openim-im-parity' is valid`（[日志](logs/openspec-validate-openim-im-parity.log)，exit 0）；相对链接检查覆盖 137 个 Markdown 文件且全部存在（[日志](logs/link-check.log)，exit 0）；本地凭据/凭据 URL 扫描命中 `matches=0`（[日志](logs/secret-scan.log)，exit 0）。
- 复现命令：
  - 构建/单测：`bash scripts/build-cargo.sh test -p syncwave-realtime --lib --locked --offline`；`bash scripts/build-cargo.sh fmt --check -p syncwave-realtime`；
  - Web：`pnpm --dir syncwave-web typecheck`、`pnpm --dir syncwave-web test`；
  - 契约：`node --test syncwave-rust/tests/fixture/ws_v5_contract.test.mjs`；
  - 真实 Gateway：`bash scripts/start-isolated-stack.sh`，`node scripts/ws_v5_send_dispatch_e2e.mjs`，`bash scripts/stop-isolated-stack.sh`（WSL Ubuntu-22.04）；
  - Electron fixture（既有包）：设置 `SYNCWAVE_TEST_EXECUTABLE` 指向 11.2 打包应用，在 `syncwave-web` 下运行 `node --test tests/realtime-v3.e2e.mjs`。
- 相关文档：[WS v5 协议契约](../../../../openim-ws-v5-protocol-contract.md)、[总体验收计划](../../../../openim-im-parity-acceptance-plan.md)、[程序进展](../../../../../refactor/openim-im-parity-program.md)、[证据索引](../../README.md)、[任务 2.3 真实协议证据](../20261219-ws-v5-frame-dispatch/REPORT.md)、[任务 11.2 打包客户端证据](../../phase11/20261219-ws5-sync-cache/REPORT.md)、[Realtime 服务说明](../../../../../../syncwave-rust/services/realtime/README.md)、[Web 参考端说明](../../../../../../syncwave-web/README.md)。
- 本地证据：[OpenSpec 进度](logs/openspec-progress.log)、[OpenSpec apply JSON](logs/openspec-instructions-apply.json)、[环境记录](logs/environment.log)、[二进制哈希](logs/service-binary-hashes.log)、[最终健康](logs/final-health.log)、[清理核对](logs/final-cleanup.log)、[旧版本搜索](logs/current-contract-code-search.log)。
