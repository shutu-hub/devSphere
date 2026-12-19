# 任务 2.7 真实依赖自测：协议/同步测试与验收计划的唯一最终契约清理

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；任务：[tasks.md 2.7](../../../../../../openspec/changes/openim-im-parity/tasks.md)（task_id=14）；状态：**实现自测通过**（不是最终独立验收）；未提交、未推送、未归档、未部署、未重启/切换 live。

## 1. 结论

- 任务 2.7 完成：Web 同步/协议/聊天/Sticker E2E 中残留的旧 v2/v3/v4 token、旧 ACK、旧同步轮次和旧迁移断言已清理；Realtime BFF 的同步测试改为当前 v5 token 与当前全部页段；相关验收计划中的旧版本成功/拒绝/迁移测试要求已删除或改写为当前最终契约下的统一校验。
- 真实双 Gateway/发送/同步链路验证通过：全新隔离 **131** 栈上的标准 WebSocket/HTTP E2E **2/2**，覆盖发送接受（无 `room_seq`）、`room_seq` 1→2、完整/最小 metadata、online-only ephemeral、真实撤回 `message.updated`、历史与在线消息区分、在线推送/跨节点投递、`/v1/sync` v5 完整页段与两轮同步；PostgreSQL 直接核对 **2 条消息，seq 1..2，1 条已撤回，`rooms.last_seq=2`**。
- Web typecheck exit 0、Web 单元测试 **123/123**、Realtime lib **98/98**、Rustfmt exit 0；被修改的 7 个 JS 测试/驱动文件 `node --check` 全部 exit 0。
- 本轮没有修改 production Rust/TS 代码、迁移或接口；服务二进制与任务 2.6 构建产物逐行哈希比对一致（11/11 项，`hashes_identical=True`）。没有重建当前 Web 打包应用。
- OpenSpec 进度变为 **87/126**，remaining **39**，task_id=14 done=true（见 [openspec-progress.log](logs/openspec-progress.log)）。

## 2. 测试与验收清理

### 2.1 Web 协议/同步测试

- [tests/sync.test.mjs](../../../../../../syncwave-web/tests/sync.test.mjs)：同步分页测试的 fixture token 从 `v4.token` 更新为当前 `v5.token`。
- [tests/chat-validation.test.mjs](../../../../../../syncwave-web/tests/chat-validation.test.mjs)：移除测试名中的 v4/v3 标签；旧 token 拒绝输入改用非当前 `v6.token`，当前 v5 token 校验与当前队列接受形状（无 `room_seq`、拒绝额外字段）保留；空集合页/同步页测试改用当前契约措辞。
- [tests/chat-policy.test.mjs](../../../../../../syncwave-web/tests/chat-policy.test.mjs)：sync HTTP fixture 与断言 token 从 `v4.t` 更新为 `v5.t`。
- [tests/chat-stickers.e2e.mjs](../../../../../../syncwave-web/tests/chat-stickers.e2e.mjs)：Sticker 同步 token 期望由 `v4.` 改为 `v5.`，测试名改为 v5 favorites（见 §5 未运行说明）。
- [tests/chat-contacts.e2e.mjs](../../../../../../syncwave-web/tests/chat-contacts.e2e.mjs) 与 [tests/chat.e2e.mjs](../../../../../../syncwave-web/tests/chat.e2e.mjs)：`sync v3` 轮次注释改为当前 v5。

### 2.2 Realtime BFF 同步测试

- [services/realtime/src/internal.rs](../../../../../../syncwave-rust/services/realtime/src/internal.rs)：
  - `sync_passes_current_segments_through_without_parsing_business_fields` 使用当前 v5 token/cursor，并包含当前全部页段（`control`/`rooms`/`groups`/`group_members`/`group_join_requests`/`contacts`/`friend_requests`/`blocks`/`sticker_favorites`），断言 BFF 原样透传当前最终响应；
  - `sync_preserves_reset_required_error_scope` 的输入从旧 `v2.old.token` 改为通用 `v5.stale.token`，仍验证 409 `reset_required` 与 `reset_scope=sync` 原样传递；
  - 未删除 Snowflake ID/旧 UUID 内部响应的当前契约负向测试（这些是当前 ID 基线断言，不是旧协议版本断言）。

### 2.3 验收计划

- [openim-identity-acceptance-plan.md](../../../../openim-identity-acceptance-plan.md) 的 `IDN-CONV-03`：旧 v4 token 按新契约重置 → 非当前/非法 token 按统一恢复语义返回 `reset_required`，不读取旧格式。
- [openim-conversations-acceptance-plan.md](../../../../openim-conversations-acceptance-plan.md) 的 `CONV-SYNC-01`：旧 v4/旧 token 不参与 → 只接受当前 v5 token；非当前/非法 token 按统一恢复语义处理，不读取旧格式。
- [openim-message-pipeline-acceptance-plan.md](../../../../openim-message-pipeline-acceptance-plan.md)：
  - `CLIENT-01` 的 v3/v4/混合版本拒绝 → 非当前版本与混合版本的统一输入拒绝（不保留旧版本专用向量）；
  - `CLIENT-04` 的旧本地 v3/v4 待发记录迁移/处理 → 当前本地待发 ACK 与非法/缺失 `contentType` 记录的 fail-closed 恢复；
  - `PERSIST-03` 的 v1 缺 metadata 旧事件 legacy 默认 → 非当前事件按同一校验 fail-closed；
  - `MIG-02` 的 v4→v5/v1→v2 升级与旧 token 失效迁移 → 当前最终版本整体启用/停用的切换与回退演练，不保留旧版本混跑；
  - `CLIENT-05` 的旧 v1 记录兼容 → 当前 v2 指纹与当前最终消息记录一致。
- 协议契约与总体验收计划、客户端契约/验收计划的当前状态已同步；文档中的历史档案说明继续保留。旧文档中仅作为档案的 v1/v2/v3/v4 历史段落没有被当作当前测试或验收要求。

## 3. 真实环境与直接数据库核对

- 隔离栈 namespace **131**，网络 `syncwave-web-131-isolated`；host loopback：Identity `38701`、Collaboration `38702`、Gateway A `38703`（含 `/v1/sync` BFF）、Gateway B `38704`。
- 版本：PostgreSQL **17.11**、Redis **7.4.11**、NATS **v2.11.17**；Identity 迁移 **3**、Collaboration 迁移 **13**、Notifications 迁移 **2**。
- 栈内真实 worker：`collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-outbox`、`realtime-push`；已退役的 `realtime-router` 未启动。
- 当前生产代码与任务 2.6 相同，服务二进制未重建；任务 2.7 的 11 项 SHA-256 与任务 2.6 完全一致，见 [service-binary-hashes.log](logs/service-binary-hashes.log) 与 [binary-hash-comparison.log](logs/binary-hash-comparison.log)。
- 主要启动/健康/清理日志：[start-stack.log](logs/start-stack.log)、[final-health.log](logs/final-health.log)（四个端口 `/health/ready` 均 200）、[stop-stack.log](logs/stop-stack.log)、[final-cleanup.log](logs/final-cleanup.log)。
- 直接 PostgreSQL 核对（BFF/推送以外的事实源，隔离库）：对第一次成功运行的测试群（日志 room_id 可追溯）执行只读计数，结果 `message_count=2`、`min_seq=1`、`max_seq=2`、`recalled_count=1`，`rooms.last_seq=2`；online-only 消息不在 `messages` 中。见 [postgres-persistence.log](logs/postgres-persistence.log)。

## 4. 真实 E2E 与验证结果

真实 E2E 驱动：[ws_v5_send_sync_e2e.mjs](scripts/ws_v5_send_sync_e2e.mjs)（由任务 2.3 当前协议驱动扩展，在既有发送流程后加入经 Gateway A BFF 的 `/v1/sync` 校验）。它使用 Node 标准 WebSocket/HTTP、真实 Identity/Collaboration/双 Gateway/真实 worker/PG/Redis/NATS，无 mock、无浏览器假连接：

- A 用户两设备 A1@Gateway A、A2@Gateway B，B 用户 B1@Gateway B；真实好友申请/接受、建群、发送与撤回；
- `message.send` 完整 metadata：`message.accepted`（无 `room_seq`）→ 三连接收到 `message.created`（room_seq=1、metadata/options/platform 正确）；
- 最小 metadata 发送：room_seq=2；online-only：accepted→真实 `message.ephemeral`（无序号/版本/游标、无历史）；撤回：三连接收到 `message.updated`（version=2）；
- `/v1/sync`：经 Gateway A BFF 返回 `token` 前缀 `v5.`，包含当前 9 个页段；已创建群出现在 `rooms`/`groups`，`rooms.last_seq=2`、`last_message.id` 为当前持久化正常消息；使用返回 token 发起下一轮成功，并按当前实现重新枚举目录；读取的是真实 PostgreSQL 权威状态；
- 仍保留协议级服务端字段注入 close 1008、语义级重复 @ 返回 `invalid_request` 且连接可继续的校验；
- 两次独立成功运行日志：[ws-v5-send-sync-e2e.log](logs/ws-v5-send-sync-e2e.log)、[run2](logs/ws-v5-send-sync-e2e-run2.log)（各 exit 0，均输出 `result: task_2_7_ws_send_sync=ok`）。

| 验证 | 结果 | 证据 |
|---|---|---|
| Web TypeScript 类型检查 | **exit 0** | [web-typecheck.log](logs/web-typecheck.log) |
| Web 单元/协议测试 | **123/123** 通过 | [web-unit-tests.log](logs/web-unit-tests.log) |
| Realtime lib 测试 | **98/98** 通过 | [rust-realtime-lib-tests.log](logs/rust-realtime-lib-tests.log) |
| `cargo fmt --check -p syncwave-realtime` | exit 0 | [rustfmt-check.log](logs/rustfmt-check.log) |
| 7 个被改 JS 测试/E2E 驱动 `node --check` | **7/7 exit 0** | [node-syntax-check.log](logs/node-syntax-check.log) |
| 真实隔离 131 栈发送/序号/持久化/推送/同步 E2E | **2/2** 通过 | [run1](logs/ws-v5-send-sync-e2e.log)、[run2](logs/ws-v5-send-sync-e2e-run2.log) |
| PostgreSQL 直接消息/房间核对 | **2 messages / seq 1..2 / 1 recalled / last_seq=2** | [postgres-persistence.log](logs/postgres-persistence.log) |
| 旧 token/ACK 标识搜索（当前 OpenIM 协议/同步活动测试范围） | 0 匹配 | [current-sync-test-search.log](logs/current-sync-test-search.log) |
| 服务二进制哈希与任务 2.6 比对 | **11/11 identical** | [binary-hash-comparison.log](logs/binary-hash-comparison.log) |

## 5. 过程、失败与边界

- **初次 E2E 的测试假设失败**：第一次运行在发送、序号、在线推送、撤回和历史检查均通过后，断言“下一轮 sync 返回空 rooms”失败（实际返回 1 个 room）。这是测试预期错误：服务器在 completed round 后的新同步轮次会重新枚举当前目录；已按当前实现改为断言下一轮仍返回当前已创建群并重新开始轮次，随后 2 次运行通过。失败日志保留：[ws-v5-send-sync-e2e-initial-continuation-assertion.log](logs/ws-v5-send-sync-e2e-initial-continuation-assertion.log)。
- **未运行项**：`chat-stickers.e2e.mjs` 的 v5 token 断言已更新并做语法检查，但本轮未启动 Files/完整打包 Electron 栈重跑该 UI 用例；完整打包 UI 回归仍归 11.15/11.16。`chat-contacts.e2e.mjs`/`chat.e2e.mjs` 仅更新注释。
- **范围边界**：2.4/2.5 的最终 `/v1/sync` 组合 token/本人资料/设置/会话等其余权威片段仍未实现；本轮只验证当前已实现页段的 v5 token 与同步/发送链。 
- **项目级既有遗留**：历史 v3 归档 fixture 脚本（`syncwave-rust/tests/fixture/realtime_ws_v3.mjs` 等）保留为旧证据档案、不属于当前测试入口；旧消息主链集成套件（`room_message_integration.rs`、`files_integration.rs` 等）中仍存在异步切换前 ACK/`room_seq` 断言，按任务 3.8/3.9 既有报告继续挂账，本轮未删除或将其作为当前通过证据。它们不属于本任务已清理的协议/同步活动测试范围。
- 未改生产代码/迁移；未重建当前 Web 打包应用；未提交、未推送、未归档、未部署、未重启或切换 live；未清理或覆盖用户数据。131 栈容器/卷/网络/临时 env 已清理，共享 `syncwave-s1-target` 保留。

## 6. 校验与证据索引

- 校验结果（2026-12-19）：`openspec validate openim-im-parity` 输出 `Change 'openim-im-parity' is valid`（[日志](logs/openspec-validate-openim-im-parity.log)，exit 0）；相对链接检查全部存在（[日志](logs/link-check.log)，exit 0）；本地凭据/凭据 URL 扫描命中 `matches=0`（[日志](logs/secret-scan.log)，exit 0）。
- 复现命令（在 WSL Ubuntu-22.04 中从仓库根目录运行）：
  - `bash docs/engineering/evidence/openim-im-parity/phase2/20261219-sync-final-contract/scripts/start-isolated-stack.sh`
  - `node docs/engineering/evidence/openim-im-parity/phase2/20261219-sync-final-contract/scripts/ws_v5_send_sync_e2e.mjs`
  - `bash docs/engineering/evidence/openim-im-parity/phase2/20261219-sync-final-contract/scripts/stop-isolated-stack.sh`
  - Web：`pnpm --dir syncwave-web typecheck`、`pnpm --dir syncwave-web test`；
  - Realtime：`bash scripts/build-cargo.sh test -p syncwave-realtime --lib --locked --offline`、`bash scripts/build-cargo.sh fmt --check -p syncwave-realtime`；
  - 静态检查：`node --check` 被改 JS 测试/驱动；证据脚本见 `scripts/`。
- 证据工具：[collect-openspec-progress.js](scripts/collect-openspec-progress.js)、[check-links.js](scripts/check-links.js)、[check-secrets.js](scripts/check-secrets.js)。
- 相关文档：[WS v5 协议契约](../../../../openim-ws-v5-protocol-contract.md)、[总体验收计划](../../../../openim-im-parity-acceptance-plan.md)、[客户端验收计划](../../../../openim-client-acceptance-plan.md)、[Identity 验收计划](../../../../openim-identity-acceptance-plan.md)、[Conversations 验收计划](../../../../openim-conversations-acceptance-plan.md)、[Message pipeline 验收计划](../../../../openim-message-pipeline-acceptance-plan.md)、[程序进展](../../../../../refactor/openim-im-parity-program.md)、[证据索引](../../README.md)、[Realtime 服务说明](../../../../../../syncwave-rust/services/realtime/README.md)、[Web 参考端说明](../../../../../../syncwave-web/README.md)。
- 本地证据：[environment.log](logs/environment.log)、[OpenSpec 进度](logs/openspec-progress.log)、[OpenSpec apply JSON](logs/openspec-instructions-apply.json)、[节点语法检查](logs/node-syntax-check.log)、[旧标识搜索](logs/current-sync-test-search.log)、[二进制哈希比对](logs/binary-hash-comparison.log)、[最终健康](logs/final-health.log)、[清理核对](logs/final-cleanup.log)。
