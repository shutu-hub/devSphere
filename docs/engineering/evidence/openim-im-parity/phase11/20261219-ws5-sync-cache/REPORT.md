# 任务 11.2 真实依赖自测：参考 Web/Electron WS v5、`/v1/sync` v5、消息结果与正式缓存合并

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；任务：[tasks.md 11.2](../../../../../../openspec/changes/openim-im-parity/tasks.md)（task_id=100）；状态：**实现自测通过**（不是最终独立验收）；未提交、未推送、未归档、未部署、未重启/切换 live。

## 1. 结论

- 当前参考 Web/Electron 的 WS v5、`/v1/sync` v5（最终 v5 opaque token 与当前已实现片段）、`message.accepted`/`message.created`/`send-status` 消息结果阶段、TanStack Query 正式缓存合并与 Zustand 本地状态/IndexedDB 待发边界，已在真实隔离 128 栈和当前打包 Electron 应用上完成回归验证。
- 最终一次性回归使用**全新 128 隔离栈**：**19 个 E2E 文件、25 个测试用例全部通过（0 failed）**。其中 18 个文件/24 个用例连接真实后端（身份、好友/群/消息、同步、双 Gateway、worker、PostgreSQL/Redis/NATS）；另有 1 个 `realtime-v3.e2e.mjs` 测试使用本地真实 WebSocket/HTTP 协议 fixture 验证打包 Electron Main 的 v5 子协议与帧校验（不计入真实后端 E2E）。
- 上述 18 个真实后端文件中，与 `package.json` 的 `test:e2e:chat` 相同的 **16 个官方聊天 E2E 文件、21 个测试**全部通过；另 2 个补充真实后端文件（`chat-send-status.e2e.mjs` 2 个测试、`chat-sync-limit.e2e.mjs` 1 个测试）通过。
- 静态验证：`pnpm --dir syncwave-web typecheck` 通过；`pnpm --dir syncwave-web test` **123/123** 通过。全量 lint 当前受并发新增的无关文件 `syncwave-web/tests/rtc-p0/electron-main.cjs` 阻塞；ESLint 的唯一报错在该文件，本任务相关文件没有 lint 报错（详见 §5.3）。
- 本轮未修改 production 源码；现有 v5 实现被本次真实依赖回归验证。为保证测试只验证当前最终契约，做了必要的测试 harness 可移植性和两处测试断言对齐，见 §5.2。OpenSpec 进度在本任务后为 **84/126**（remaining 42，task_id=100 done=true）。
- 本报告只能说明任务 11.2 的协议/同步/消息结果/缓存合并机制。完整 `CLI-*` 场景中剩余的资料/设置/群/会话/通知等页面与操作、全部消息类型/媒体/流式/通知、无障碍、性能与最终独立验收仍由 11.3-11.15 等后续任务完成；旧版本分支/测试清理仍属 2.6/2.7/11.16。

## 2. 验证范围与实现边界

### 2.1 被测实现（本轮未改 production 代码）

| 范围 | 当前工作树实现 |
|---|---|
| WS v5 与 Main 持有连接 | `syncwave-web/src/shared/realtime/protocol.ts`（`syncwave.ws.v5`、严格帧/版本/ready 校验）；`syncwave-web/electron/main.ts`（一次性 ws ticket、Main 持有 WebSocket、子协议协商、连接状态与重连/失败分类、窄 IPC，不向 renderer 返回 ticket） |
| `/v1/sync` v5 与消息结果校验 | `syncwave-web/src/shared/api/chat-validation.ts`（最终 v5 token/分页/字段/错误校验、HTTP 接受与发送结果形状） |
| 同步恢复、消息合并与缓存 | `syncwave-web/src/features/chat/session-runtime.ts`（v5 同步轮次、reset_required/游标恢复、重连校准、HTTP 历史/WS 帧/同步结果合并、pending 与官方消息关联）；`syncwave-web/src/features/chat/model/sync.ts`（分页失败同游标减半回退，下限 1） |
| 正式缓存边界 | 正式房间/消息/成员/资料由 TanStack Query 唯一持有；Zustand 仅本地交互/连接展示/草稿；pending 按账号/房间/`client_msg_id` 本地持久化；见 `syncwave-web/README.md` 的 v5 基线与聊天页说明 |

上述行为由本报告的静态检查和真实打包 Electron E2E 验证；没有发现本任务范围内需要新增或修改的 production 代码。

### 2.2 本轮实际修改的文件

- production 源码：**无**。
- 测试文件（仅测试可移植性/断言对齐，详见 §5.2）：
  - `syncwave-web/tests/chat-sync-fixture.mjs`
  - `syncwave-web/tests/chat-request-cancel.e2e.mjs`
  - `syncwave-web/tests/chat.e2e.mjs`
  - `syncwave-web/tests/chat-sync-limit.e2e.mjs`
- 证据脚本/日志/本报告，以及同步更新的任务、契约、验收计划、证据索引、程序进展和 Web README。

### 2.3 明确不在本任务范围

- 11.3-11.15 的完整消息类型/媒体/流式/通知/联系人/群/会话 UI、无障碍、性能、最终真实打包验收和独立验收。
- 2.6/2.7/11.16 的旧版本解析器/旧入口/旧断言清理。当前测试仍可能包含历史 v3/v4 token/ACK 归一化或旧版本拒绝覆盖；本轮没有删除、改写或把这些历史分支当成本轮 v5 通过的依据。
- 2.4/2.5/4.9/7.7-7.9 等后续同步片段与能力实现；本任务验证当前 Web 已接通的最终 v5 同步/缓存路径，不把所有 `CLI-*` 场景标记为全部通过。
- 后端接口、数据库 schema/迁移、Notifications/Files/Social 能力实现、真实供应商/设备验收（9.10 仍按原状态 blocked）。

## 3. 环境、产物与来源

- 目标 revision：分支 `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。工作树包含大量未提交的并发改动；本证据绑定到下方记录的**打包产物/SHA-256 与服务 bin 哈希**，不是对干净 commit 的声明。
- 隔离栈（namespace 128）在全新启动后运行，网络 `syncwave-web-128-isolated`；Windows loopback 发布端口：
  - Identity `http://127.0.0.1:38401`
  - Collaboration `http://127.0.0.1:38402`
  - Realtime Gateway A `http://127.0.0.1:38403`
  - Realtime Gateway B `http://127.0.0.1:38404`
- 真实依赖版本：PostgreSQL **17.11**、Redis **7.4.11**、NATS **v2.11.17**。迁移计数：Identity **3**、Collaboration **13**、Notifications **2**。
- 启动的真实 worker：`collaboration-msgtransfer`（`message_seq_worker_started`）、`collaboration-msgpersist`（`message_persist_worker_started`）、`collaboration-outbox`（`outbox_started`）、`realtime-push`（`message_push_started`）。`realtime-router` 已按当前 `nats_p1_setup` 退役，不启动；见 §5.3。
- 测试工具链：Windows PowerShell **7.7.0**、Node **v24.24.0**、pnpm **10.10.0**；真实打包应用通过 Windows 普通 ACL 临时目录运行（直接位于工作区会触发宿主 ACL 限制）。
- Web 打包：`pnpm --dir syncwave-web pack:dir` 通过（日志 [package-electron.log](logs/package-electron.log)）。当前打包 `同频.exe`：
  - SHA-256 `6c08338c2eb54c06aadb23abc63b92c51c136d3da4aba24f5ab338f715eec7de`，250801664 bytes，mtime `2026-12-19T04:11:37Z`
  - `resources/app.asar` SHA-256 `cf403ce6cc82ed787bd9c56f50b4aea100b8e153a2934f1c02ea715d348b5b41`，72890964 bytes，mtime `2026-12-19T04:11:36Z`
  - 见 [package-hashes.log](logs/package-hashes.log)。用于真实 E2E 的临时 ACL 副本哈希与上述值一致，见 [temp-package-hashes.log](logs/temp-package-hashes.log)。应用版本 `0.1.0`，Electron `45.7.0`，Chromium `156.0.8078.129`（见 [environment.log](logs/environment.log)）。
- 服务二进制 SHA-256（共享 target 卷中的实际运行版本）：见 [service-binary-hashes.log](logs/service-binary-hashes.log)；成功构建日志见 [build-rust-services.log](logs/build-rust-services.log)。
- 初始构建曾因并发 Realtime 源码编辑失败；该日志保留在 [build-rust-services-concurrent-realtime-failure.log](logs/build-rust-services-concurrent-realtime-failure.log)，未修改无关源码，待并发修复后重试成功。复现性细节见 §5.3。

## 4. 验证结果

### 4.1 静态验证

| 检查 | 结果 | 日志 |
|---|---|---|
| `pnpm --dir syncwave-web typecheck` | **PASS** | [web-typecheck.log](logs/web-typecheck.log) |
| `pnpm --dir syncwave-web test` | **PASS，123/123，0 failed** | [web-unit-tests.log](logs/web-unit-tests.log) |
| `pnpm --dir syncwave-web lint` | **FAIL（仅并发无关文件）** | [web-lint.log](logs/web-lint.log) |

静态检查运行器日志见 [web-unit-summary.log](logs/web-unit-summary.log)。lint 为 `exit 1`，唯一问题是其它会话后来加入的 `syncwave-web/tests/rtc-p0/electron-main.cjs:1:32`（`@typescript-eslint/no-require-imports`）；本任务涉及的 Web 文件没有 lint 报错。本任务规定的静态门槛是类型检查，已通过；不把失败的全量 lint 冒充为通过。

### 4.2 真实打包 Electron E2E

- 最终一次运行来自**全新启动的 128 隔离栈**，执行脚本为 [run-web-e2e.ps1](scripts/run-web-e2e.ps1)，从 `2026-12-19T04:46:45Z` 到 `2026-12-19T04:53:21Z`；19 个文件全部 `exit=0`，见 [web-e2e-summary.log](logs/web-e2e-summary.log)、[web-e2e-console.log](logs/web-e2e-console.log)。
- 统计：**19 文件 / 25 测试全部通过**，见 [test-case-summary.log](logs/test-case-summary.log)；逐文件测试标题见 [test-titles.log](logs/test-titles.log)。
- 真实后端覆盖：
  - 官方聊天套件 16 文件 / 21 测试全部通过；
  - 补充真实后端：`chat-send-status.e2e.mjs`（2 测试）、`chat-sync-limit.e2e.mjs`（1 测试）；
  - 协议 fixture：`realtime-v3.e2e.mjs`（1 测试，真实打包 Electron Main + 本地协议 fixture，非真实后端 E2E）。
- 与任务 11.2 验证目标的对应：

| 目标 | 真实测试要点 |
|---|---|
| WS v5 / 连接边界 | 所有真实聊天 E2E 均由打包 Electron Main 通过真实 Gateway 使用 v5 连接；`chat-realtime-idempotent` 覆盖重复 connect 的幂等性且不向渲染层返回 ticket；`realtime-v3` 补充子协议/ready/帧版本/拒绝行为的协议 fixture 校验 |
| `/v1/sync` v5 | `chat-sync-reset`（控制日志裁剪后同轮 token 复位并重建目录、保留房间内容）、`chat-sync-recovery`（WS 到达不逐事件 sync，丢失尾部经 room reset 恢复）、`chat-two-room-recovery`（双房间 after_change 恢复受房间/页预算约束）、`chat-sync-limit`（限流页的 v5 恢复）、`chat-two-node`（双 Gateway 收敛）、`chat-stale-state`（校准失败 90s 后 stale、成功后清除） |
| 消息结果阶段 | `chat-pending`（真实 Collaboration 停机/重启、reload 恢复、同 ID 重试；IndexedDB 失败阻止发送且保留草稿）、`chat-send-status`（打包发送端对 100 次真实丢失 ACK 以同键重试并读取权威状态；HTTP 接受与 WS 创建两种顺序的发送/接收端对账） |
| 缓存合并与账号隔离 | `chat.e2e`（真实 UI 登录/直聊/群/消息/登出与焦点/ARIA）、`chat-account-switch`（切换账号清空旧 Query/IndexedDB/草稿状态并加载新账号）、`chat-auth-refresh`（并发 401 共享一次真实刷新；会话撤销后回到登录）、`chat-realtime-idempotent` |
| 重连/故障恢复 | `chat-reconnect`（真实 Gateway B 停机后重连恢复漏掉的房间消息与目录）、`chat-sync-recovery`、`chat-recovery-buffer`（历史延迟期间 WS 帧保留在有界恢复缓冲）、`chat-stale-state` |
| 多设备/双节点 | `chat-two-node`（真实双 Gateway：未读/已读、撤回、禁言、成员离开、跨节点投递）、`chat-two-room-recovery` |
| 官方聊天回归 | 16 个文件 / 21 个测试全通过；另 `chat-history` 锚点、`chat-layout` 桌面/390px、对比度/触达/reduced-motion、`chat-member-conflict` 成员 epoch 冲突刷新、`chat-request-cancel` 取消/账号隔离（真实 DB）、`chat-auth-refresh` 会话 fixture 等 |

**验收映射：** 11.2 对应客户端验收计划的 CLI-AUTH-01、CLI-SEND-01、CLI-SYNC-01、CLI-MSG-02。本轮验证的是这些场景中的认证刷新/账号切换、同步 v5 分页/复位/恢复与重连、消息接受/持久化/发送结果和缓存合并路径；完整场景中的资料/设置/群/会话 UI、全部消息类型、媒体/流式/通知、无障碍与性能由 11.3-11.15 继续，不视为本任务全部场景通过。

- 关键日志：
  - 同步限流（同游标回退）：[e2e-chat-sync-limit.e2e.log](logs/e2e-chat-sync-limit.e2e.log)。观测到的实际序列为 `limit=50 -> 502`、`limit=25 -> 502`、`limit=12 -> 200`；所有 502 保持相同 `since` 游标，回退有界，最坏的 50 个房间全部收敛。测试还验证旧权威房间仍可保留。
  - 消息结果/发送状态：[e2e-chat-send-status.e2e.log](logs/e2e-chat-send-status.e2e.log)、[e2e-chat-pending.e2e.log](logs/e2e-chat-pending.e2e.log)。
  - 双节点与重连：[e2e-chat-two-node.e2e.log](logs/e2e-chat-two-node.e2e.log)、[e2e-chat-reconnect.e2e.log](logs/e2e-chat-reconnect.e2e.log)。
  - 视觉记录（最终运行生成的打包 Electron 窗口）：[chat-ui.png](logs/visual/chat-ui.png)、[chat-two-node-a.png](logs/visual/chat-two-node-a.png)、[chat-two-node-b.png](logs/visual/chat-two-node-b.png)、[chat-sync-reset.png](logs/visual/chat-sync-reset.png)、[chat-sync-recovery.png](logs/visual/chat-sync-recovery.png)、[chat-reconnect.png](logs/visual/chat-reconnect.png)、[chat-two-room-recovery.png](logs/visual/chat-two-room-recovery.png)。
- 最终运行结束后四个服务就绪探针仍为 200，见 [final-health.log](logs/final-health.log)。运行环境清理由 `stop-isolated-web-e2e-stack.sh` 完成；隔离容器/卷/网络和临时测试 env 已清除，共享 target 卷保留，见 [final-cleanup.log](logs/final-cleanup.log)（停止脚本日志 [stop-stack.log](logs/stop-stack.log)）。

### 4.3 未纳入本任务验证的检查

- 全量 lint（当前失败原因见 §3/§5.3，不属本任务规定的静态门槛）。
- 全量浏览器 dev server/mock 页面、无障碍矩阵、性能/大群/长历史（11.13/11.14/11.15 等）。
- 真实 FCM/GeTui/JPush 供应商和目标设备（9.10 原 blocked 状态不变）。

## 5. 验证过程中的测试对齐、共享工作树与限制

### 5.1 测试 harness 可移植性（仅测试）

为了让真实 E2E 能在 namespace 128 的隔离 PostgreSQL/容器命名下运行，且不修改默认行为，新增/使用环境覆盖：

| 文件 | 变更 |
|---|---|
| `syncwave-web/tests/chat-sync-fixture.mjs` | 支持 `SYNCWAVE_SYNC_PG_CONTAINER`、`SYNCWAVE_SYNC_PG_ADMIN_USER`、`SYNCWAVE_WSL_DISTRO`；未设置时保持原默认容器/用户/WSL 发行版 |
| `syncwave-web/tests/chat-request-cancel.e2e.mjs` | 同样支持上述 DB 容器/管理员/WSL 覆盖；默认行为不变 |

测试运行器 [run-web-e2e.ps1](scripts/run-web-e2e.ps1) 默认执行本报告列出的 19 个文件；[run-web-unit.ps1](scripts/run-web-unit.ps1) 执行 typecheck/unit/lint；[start-isolated-web-e2e-stack.sh](scripts/start-isolated-web-e2e-stack.sh) 和 [stop-isolated-web-e2e-stack.sh](scripts/stop-isolated-web-e2e-stack.sh) 仅管理 namespace 128 资源。Web 测试环境变量（无凭据）见 [web-test-env.env](logs/web-test-env.env)。

### 5.2 两处测试断言的最终契约对齐（仅测试；未削弱断言）

| 文件 | 触发问题 | 本轮测试修正 |
|---|---|---|
| `syncwave-web/tests/chat.e2e.mjs` | 联系人资料的关闭/焦点检查使用了 `document.activeElement.textContent` 包含“资料”；当前触发器是 icon-only Button，可访问名称是 `aria-label="资料"`，该旧检查必然失败，且与同文件其他触发器的 `aria-label` 检查不一致 | 改为检查焦点回到 `aria-label="资料"` 的触发器；焦点归还行为本身继续被断言，未修改产品 UI |
| `syncwave-web/tests/chat-sync-limit.e2e.mjs` | 最终 v5 同步 payload 包含更多当前片段后，最坏 50 房间页从 limit=50 回退到 25 时仍超过 BFF 2 MiB；旧测试假定第一次减半即成功且 fake clock 在“Worst 00”出现时就停止，无法覆盖后续页 | 测试改为验证同游标、严格递减、受限次数的回退链最终成功（实测 50→25→12，全部 502 保持同一游标）；fake clock 最多推进有界 8 个 tick，直到最后一个最坏房间可见。未修改生产同步代码或回退行为 |

修正后最终一次全量运行的失败项为 0。旧版本 token/ACK 测试分支未在本轮清理（属于 2.6/2.7/11.16）。

### 5.3 共享工作树与隔离 harness 记录

- 并发 Realtime 编辑导致首次服务构建失败；未修改无关文件，等并发修复后重试成功。日志：[build-rust-services-concurrent-realtime-failure.log](logs/build-rust-services-concurrent-realtime-failure.log)、[build-rust-services.log](logs/build-rust-services.log)。
- 初始隔离 harness 曾尝试启动一个已退役的 `realtime-router`（当前 `nats_p1_setup` 删除其 consumer）；失败尝试日志保留，最终脚本不启动它：[start-stack-initial-router-config-failure.log](logs/start-stack-initial-router-config-failure.log)、[start-stack-initial-router-events-unavailable.log](logs/start-stack-initial-router-events-unavailable.log)。
- 初始隔离 Redis ACL 缺少生产 compose 中 Realtime 用户的 `mget`/`eval`，导致真实 WS upgrade 返回 503；将隔离 ACL 对齐 `docker-compose.dev.yml` 后，ConnectionLease 建立、真实 WS 打开并通过最终 E2E。保留日志：[start-stack-initial-realtime-acl-limited.log](logs/start-stack-initial-realtime-acl-limited.log)。该问题属于与 9.11 栈复用的 harness 配置，不是 production 代码变更。
- 全量 lint 当前唯一失败是并发新增的 `syncwave-web/tests/rtc-p0/electron-main.cjs`；日志保留在 [web-lint.log](logs/web-lint.log)。本任务没有修改该文件。
- 证据来源为当前未提交工作树；其他会话可能继续修改无关代码。最终应用包与运行的服务二进制哈希已记录在 [package-hashes.log](logs/package-hashes.log)、[temp-package-hashes.log](logs/temp-package-hashes.log) 与 [service-binary-hashes.log](logs/service-binary-hashes.log)，后续工作应以此为当前证据版本。

## 6. 复现与证据索引

- 启动全新隔离栈：`bash scripts/start-isolated-web-e2e-stack.sh`（WSL Ubuntu-22.04；namespace 128；最终启动结果见 [start-stack.log](logs/start-stack.log)）。
- Web 静态检查：`pwsh -NoProfile -File scripts/run-web-unit.ps1`（typecheck 与 123/123 单测通过；lint 受上述并发文件阻塞）。
- 真实打包 Electron E2E：`pwsh -NoProfile -File scripts/run-web-e2e.ps1 -Executable '<普通 ACL 的临时打包副本>\同频.exe'`（默认 19 个文件；输出见 [web-e2e-summary.log](logs/web-e2e-summary.log)）。
- 清理：`bash scripts/stop-isolated-web-e2e-stack.sh`（清理结果见 [final-cleanup.log](logs/final-cleanup.log)）；不删除共享 `syncwave-s1-target`/cargo 卷，不触碰其它 namespace 或 live。
- 证据校验辅助：[check-links.js](scripts/check-links.js)、[check-secrets.js](scripts/check-secrets.js)、[collect-openspec-progress.js](scripts/collect-openspec-progress.js)。OpenSpec 进度记录见 [openspec-progress.log](logs/openspec-progress.log) 与 [openspec-instructions-apply.json](logs/openspec-instructions-apply.json)。
- 校验结果（2026-12-19）：`openspec validate openim-im-parity` 输出 `Change 'openim-im-parity' is valid`（exit 0，[日志](logs/openspec-validate-openim-im-parity.log)）；相对链接检查 134 个 Markdown 文件、4885 个链接全部存在（[日志](logs/link-check.log)）；本地凭据/凭据 URL 扫描命中 0（81 个环境凭据值、62 个证据文件、12 个额外文件，[日志](logs/secret-scan.log)）。
- 相关文档：[客户端契约](../../../../openim-client-contract.md)、[客户端验收计划](../../../../openim-client-acceptance-plan.md)、[总体验收计划](../../../../openim-im-parity-acceptance-plan.md)、[程序进展](../../../../../refactor/openim-im-parity-program.md)、[证据索引](../../README.md)、[Web README](../../../../../../syncwave-web/README.md)。
- 正式测试路径（示例）：
  - 协议 fixture：`node --test --test-concurrency=1 syncwave-web/tests/realtime-v3.e2e.mjs`
  - 真实同步限流：`node --test --test-concurrency=1 syncwave-web/tests/chat-sync-limit.e2e.mjs`
  - 真实双节点：`node --test --test-concurrency=1 syncwave-web/tests/chat-two-node.e2e.mjs`
  - 真实发送结果：`node --test --test-concurrency=1 syncwave-web/tests/chat-send-status.e2e.mjs`

## 7. 结论边界

任务 11.2 的协议/同步/消息结果/缓存合并验证已通过本轮真实依赖自测，OpenSpec 任务已勾选。该结论不替代 11.3-11.15 的完整页面/能力实现、无障碍/性能/真实打包最终验收或独立 Agent 验收；也不表示 2.6/2.7/11.16 的旧版本清理或 9.10 的真实供应商/设备 blocked 项已完成。
