# G2 Web/Electron 实现与自测报告（impl-web）

日期：2026-12-17（Asia/Shanghai）；owner：impl-web；分支：`refactor`；状态：**实现自测报告，非独立验收结论**。范围仅 G2 联系人/群聊/同步与 Electron 桌面壳；不包含 pin、Files/图片/表情、群头像、DND、通知、消息编辑/搜索、生产部署、提交/推送/归档。

## 1. 结论摘要

- 最终工作树代码冻结：typecheck、lint、68 项 Node 单测、`pnpm build`、Electron unpacked 打包均通过（exit 0）。
- 最终真实打包 Electron E2E：**23/23 文件 exit 0**（含 G2 新增 contacts/groups/sync-limit/a11y、既有回归、真实后端与安全/认证回归）；执行结果见 `e2e-final-suite-results.txt` 与 `final-*.log`。
- 真实依赖：Identity(17001)/Collaboration(17002)/Realtime A(17003)/Realtime B(17004)/PostgreSQL/Redis/NATS/JetStream/Outbox/Router 全部真实运行；Collaboration 迁移 version=4、FK=0（`environment.txt`）。
- 实现范围：sync v3 完整枚举页段与写后确认轮、联系人/备注/黑名单/好友门禁、新会话好友选择、群信息 Sheet/群管理、单聊只读/群禁言状态、Main 受控路由白名单扩展、真实无障碍/响应式自测。
- 后端依赖：impl-collaboration 的 G2 后端与 impl-realtime 的同步/路由实现已交付并运行；本 Web 自测**未发现后端契约缺陷**。
- 无 pin/files/stickers/群头像/DND UI 或字段；无第二套 UI/缓存/状态框架；未修改 CSP/sandbox/contextIsolation/nodeIntegration/webSecurity；未提交/推送/归档/部署。

## 2. Revision、环境与打包

| 项 | 值 |
|---|---|
| branch / HEAD | `refactor` / `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a` |
| worktree 源文件指纹 | `source_files=122`，`tree_sha256=44A215975CBE7AF6D54359529C1DB81316F076C1C6796656E806E431048FD464`（`source-file-hashes.txt` / `revision.txt`） |
| OS / Node / pnpm | Windows NT 10.0.26300.0 / v24.24.0 / 10.10.0 |
| Electron / Chromium | 45.7.0 / 156.0.8078.129（真实打包 app metadata） |
| 打包方式 | `pnpm --dir syncwave-web build` + `electron-builder --win --x64 --dir --config.electronDist=<官方缓存 electron-v45.7.0-win32-x64.zip>` |
| 打包路径/哈希 | `%TEMP%\syncwave-packaged-test\同频.exe`，exe sha256 `3B22EED22F76FA36395859BF456AF0F8C445AD56C0B0030EB8FE2E7F510F57D6`；`resources\app.asar` sha256 `3A797433A57F7916D178F46109F80537F8363D55E0ADBA8C24E13CD3406A51A9` |
| 运行安全边界 | 保持 Chromium sandbox、`contextIsolation=true`、`nodeIntegration=false`、`webSecurity=true`、CSP 未放宽；使用普通 ACL 临时路径运行，**未使用 `--no-sandbox`**；未改产品安全配置 |

打包说明：`electron-builder` 首次从网络下载 Electron 时报 `ECONNRESET`/超时；改用本机官方 Electron 45.7.0 缓存 zip（`electronDist`）完成真实打包。最终包使用当前构建产物，所有 E2E 均指向该包；不存在旧包证据。

## 3. 实现改动（`syncwave-web/**`）

### 3.1 共享协议、校验与 API

- `src/shared/api/chat-types.ts`、`chat-validation.ts`、`chat.ts`：
  - `/v1/sync` v3 严格校验：`v3.` token、`control/rooms/contacts/friend_requests/blocks` 页段；contacts `{user_id, remark|null, created_at}`，pending friend_requests `{id, requester_id, target_id, message, status:"pending", created_at}`，blocks `{user_id, created_at}`。
  - `RoomSummary` 校验 `status(active|disbanded)`、`mute_all`、`profile_version`、membership `muted_until`；`RoomDetail` 校验 `announcement`（0–500）与 `member_count`；成员页顶层 `acl_version`（正安全整数）；历史/after_change token 同样要求 `v3.`。
  - 新增联系人/黑名单/群管理写 API 客户端（备注、解除好友、拉黑/解禁、申请发送/接受/拒绝/取消、群资料、任免管理员、全员禁言、群主转让、解散、房间详情）及严格响应校验。

### 3.2 同步运行时与版本合并

- `src/features/chat/model/sync.ts`：新增集合页段缓冲 reducer（仅 `has_more=false` 才完成整段）、轮次 `roundDone`、写后确认 requirement 判定、`nextSyncLimit/syncLimitFallbacks` 有界降页限。
- `src/features/chat/session-runtime.ts`：
  - 集合页段失败/未完成不发布、不删除旧集合；完整段完成才原子替换 TanStack Query；`reset_required` 保留旧集合并真实重建采集；v3 旧 token reset 路径保留。
  - `confirmAuthoritative(segments)` 写成功后驱动并等待一个**首个请求发生在提交之后**的新完整同步轮次；写期间用 Zustand guard 禁用冲突动作；同步失败保留 guard 失败态并要求“重试刷新”（不重发写请求）。
  - `sync_response_too_large`（BFF HTTP 502）只触发同 cursor 有界降 limit 重试（50→25→12→6→3→1）；不推进游标、不写部分页、不截断；limit=1 仍失败抛出真实错误；其他 5xx/权限错误不走该回退。
  - `RoomDetail` 与成员列表写入只通过版本守卫合并；成员分页发现 `acl_version` 变化丢弃已收集页并重取详情/首页；群资料、成员、角色、禁言、转让、解散写后读当前版本；自身退出/解散等待真实控制事件同步轮次移除，不本地删房间、不误删 pending。
- `src/features/chat/model/rooms.ts`：`membership_epoch`、`acl_version`、`profile_version` 分守卫合并；未知角色 fail-closed 为 member；新成员周期重置成员字段但房间级版本仍守卫；`RoomInfo` 按 profile_version 守卫；成员页 aclVersion 一致性。
- `src/features/chat/queries.ts` / `query-keys.ts`：联系人/申请/黑名单/房间 info 查询；写响应不覆盖权威集合。

### 3.3 Electron Main 受控路由（未改 Preload/CSP）

- `electron/chat-policy.mjs`：路由白名单扩展至 G2 联系人/黑名单/群管理/sync v3；新增精确 body/query 白名单（字段、类型、长度、RFC3339、Snowflake ID、未知字段拒绝、必需 query），拒绝任意/内部/file-grant/files/pin 路径；保留 64KiB 请求、2MiB 响应、15s 时限、不跟随重定向、仅 401 单飞 refresh 一次。
- `electron/main.ts`、`electron/preload.ts`、`index.html` 未改安全边界；renderer 仍不接触 token；无任意 URL/IPC。

### 3.4 UI（官方 shadcn 组件 + 既有主题 token）

- 新增官方生成并实际使用的 `src/shared/ui/sheet.tsx`、`dropdown-menu.tsx`（shadcn CLI 从官方 registry 生成后适配项目 `@/shared/lib/utils`、`closeLabel`、44px 关闭/菜单项；移除 CLI 意外加入的 `cn` 依赖；继续使用已有 `radix-ui`，**无新增运行时依赖**）。
- 新增 `src/features/contacts/`：通讯录工作区（虚拟化好友列表、真实加载/空/错误/保留旧集合）、新的朋友（真实 incoming/outgoing、接受/拒绝/取消）、添加朋友（仅精确用户名查找）、联系人资料（公开资料按需缓存、备注、解除好友、拉黑/解禁）、黑名单、`AddFriendDialog`、`DirectInfoSheet`；不显示假名/假头像/外链 `avatar_url`。
- 新增 `src/features/groups/group-info-sheet.tsx`：群名/公告编辑（版本冲突/载入最新内容）、真实成员分页与 acl_version、角色徽标、按矩阵显示/禁用操作（移除、禁言 24h/解除、admin 任免、转让、全员禁言、退出、解散）、邀请自己的好友、确认 Dialog、403/409 真实错误与刷新、焦点归还、不显示群头像/假系统消息。
- 改写 `new-room-dialog.tsx`：仅从真实好友选择；单聊限 1 名好友，群聊需 1–60 字群名与至少 1 名好友；精确用户名只保留在添加朋友。
- `chat-panel.tsx`：单聊关系门禁只读态（非好友/被自己拉黑/申请中/状态加载/guard 失败）与可操作入口（添加朋友、移出黑名单、重试、刷新状态）；群聊个人禁言/全禁状态，owner/admin 全员禁言豁免，历史仍可读；保留 IME/Enter/Shift+Enter、待发与重试语义；头按钮升级为“群信息/资料”。
- `desktop-shell.tsx`：启用“通讯录”导航与工作区切换；`chat-workspace.tsx` 房间移除后的焦点回退；`chat-parts.tsx` 私聊标题优先备注；`format.ts` G2 错误码中文映射（不显示原始服务错误）。
- 删除旧 `members-dialog.tsx`（由 Sheet 替代）。

### 3.5 测试

- 更新：`tests/sync.test.mjs`、`rooms.test.mjs`、`chat-validation.test.mjs`、`chat-policy.test.mjs`、`security.test.mjs`、`chat-helpers.mjs`、`chat.e2e.mjs`、`chat-two-node.e2e.mjs`、`chat-member-conflict.e2e.mjs`、`chat-layout.e2e.mjs`、`chat-history.e2e.mjs`、`chat-pending.e2e.mjs`、`chat-reconnect.e2e.mjs`、`chat-recovery-buffer.e2e.mjs`、`chat-sync-recovery.e2e.mjs`、`chat-sync-reset.e2e.mjs`、`chat-stale-state.e2e.mjs`、`chat-two-room-recovery.e2e.mjs`、`chat-account-switch.e2e.mjs`（真实好友前置、新 UI 可访问名称/Sheet/dropdown、scoped 断言）。
- 新增：`tests/contacts.test.mjs`、`tests/chat-contacts.e2e.mjs`、`tests/chat-groups.e2e.mjs`、`tests/chat-sync-limit.e2e.mjs`、`tests/chat-g2-a11y.e2e.mjs`。
- 保留并增强 CSP/sandbox/contextIsolation/未暴露 token/任意 URL 拒绝/preload 表面/pending 安全/长历史/重连/同步 reset 断言；`security.test.mjs` 增加 G2 Main policy/Preload/CSP 与 Sheet/DropdownMenu 源码断言。

## 4. 测试命令、结果与证据

### 4.1 静态/单测/构建（最终工作树）

| 命令 | 结果 | 日志 |
|---|---|---|
| `pnpm --dir syncwave-web typecheck` | exit 0 | `typecheck.log` |
| `pnpm --dir syncwave-web lint` | exit 0（首次因临时 debug 脚本未使用变量失败，删除临时脚本后通过） | `lint.log` |
| `pnpm --dir syncwave-web test` | exit 0；**68 tests / 68 pass / 0 fail** | `unit-tests.log` |
| `pnpm --dir syncwave-web build` | exit 0 | `build.log` |
| `pnpm --dir syncwave-web exec electron-builder --win --x64 --dir --config.electronDist=<cache zip>` | exit 0 | `pack-dir.log` |

汇总：`static-results-final.txt`。

### 4.2 真实打包 Electron E2E（最终全量）

命令模式（每个文件单独 `node --test <file>`，在 `syncwave-web` 下设置 `SYNCWAVE_TEST_EXECUTABLE=%TEMP%\syncwave-packaged-test\同频.exe`；文件间等待 17001–17004 health 200；顺序执行以避免服务停/起竞争）：

```text
node --test tests/electron.e2e.mjs
node --test tests/real-backend.e2e.mjs
node --test tests/chat.e2e.mjs
node --test tests/chat-contacts.e2e.mjs
node --test tests/chat-groups.e2e.mjs
node --test tests/chat-sync-limit.e2e.mjs
node --test tests/chat-g2-a11y.e2e.mjs
node --test tests/chat-two-node.e2e.mjs
node --test tests/chat-member-conflict.e2e.mjs
node --test tests/chat-history.e2e.mjs
node --test tests/chat-layout.e2e.mjs
node --test tests/chat-auth-refresh.e2e.mjs
node --test tests/chat-realtime-idempotent.e2e.mjs
node --test tests/chat-account-switch.e2e.mjs
node --test tests/chat-request-cancel.e2e.mjs
node --test tests/chat-recovery-buffer.e2e.mjs
node --test tests/chat-stale-state.e2e.mjs
node --test tests/chat-two-room-recovery.e2e.mjs
node --test tests/chat-sync-reset.e2e.mjs
node --test tests/chat-sync-recovery.e2e.mjs
node --test tests/chat-pending.e2e.mjs
node --test tests/chat-reconnect.e2e.mjs
node --test tests/auth.e2e.mjs
```

**最终结果：23/23 文件 exit=0**；逐文件耗时见 `e2e-final-suite-results.txt`，原始输出见 `final-<test>.log`。各文件实际断言：既有测试已验证真实好友前置、直接/群建房、群信息 Sheet、待发/长历史/重连/同步 reset/账号切换/请求取消/身份刷新等回归。未修改测试断言的宽松化；`chat-two-node` 的等待由未 scoped `getByText` 改为断言整页群名消失，属测试竞态修正，断言强度不降低。

新增 G2 场景覆盖：

- `chat-contacts`：真实双 Electron 账号；精确用户名发送申请、B 窗口接受、A 重新登录/同步收敛；备注仅 A 可见；解除好友后旧单聊历史可读、composer 只读与“添加朋友”；重新加好友恢复发送；拉黑原子解除好友/黑名单可见；被拉黑方仅得到通用失败（不出现“拉黑/黑名单”）；解除拉黑不恢复好友；B 二次同步收敛。
- `chat-groups`：三真实账号；从好友建群；群名/公告编辑；邀请好友；owner 设置 admin；admin 权限 UI（无 owner 专属动作/无越权菜单）；禁言/解除；全员禁言下 member composer 禁用、owner/admin 可发、关闭后真实刷新；群主转让后原 owner 失权；新 owner 解散；群聊从会话列表/列表真实移除；全程超时/焦点/确认断言。
- `chat-sync-limit`：真实 50 个 group rooms，每个最后消息为 8192 字节 U+0001（JSON 约 49 KiB）；真实 BFF 在 `limit=50` 返回 HTTP 502 `sync_response_too_large`，Web 客户端以**同一 opaque cursor**重试 `limit=25` 得到 200；旧 Base 房间保持、50 个最坏房间最终收敛；日志脱敏只记录 status/limit/has_cursor/same_cursor（`final-chat-sync-limit.e2e.log`）。
- `chat-g2-a11y`：通讯录列表/新的朋友/添加朋友/黑名单/联系人资料、群信息 Sheet、成员操作菜单、私聊资料 Sheet、390px Sheet 全宽单栏、960×640/1280×800/1440×900 无横向溢出、contrast ≥4.5:1、44px 交互目标、Escape 关闭菜单/Sheet 并焦点归还、成员菜单项高度。证据截图见 `artifacts/`。

### 4.3 失败/重试与环境注入记录（不掩盖）

1. `electron-builder` 首次/再次网络下载 Electron 45.7.0 出现 `ECONNRESET`/600s 等待超时；未放宽任何安全设置，改用本机官方 Electron 45.7.0 缓存 zip 打包，最终 E2E 全部在该最终包上执行。更早的旧 `release/win-unpacked` 证据已作废，未使用。
2. 早期批量 `chat-account-switch`/`chat-layout` 在 `auth.e2e` 刚 stop/start Identity（容器重启约数秒）时出现 `ECONNRESET`；随后单独与最终套件（每文件前等健康）均 exit 0。属测试服务重启竞争，不是产品失败。
3. 早期 `chat-sync-recovery` 一次在并发批中 `Target closed`（约 40s）失败；单独重跑与最终套件均 exit 0（实际校准 24–30s）。记录在旧 `e2e-history-sync.log`，最终以 `final-chat-sync-recovery.e2e.log` 为准。
4. `chat-two-node` 原等待群名 detach 在退出动画期间匹配多元素触发 Playwright strict-mode；已改为等待整页文本消失（断言群名在所有位置消失），最终通过，未降低断言。
5. 新增 `chat-g2-a11y` 首跑发现群成员“查看资料”按钮宽度仅 22/36px（高度 44px），修复为 `min-w-11`；重新打包并重跑最终 23 文件。随后发现菜单高度测量发生在动画缩放期间与对比度过渡采样，测试改为等待动画稳定后测量；最终通过。属产品 44px 目标修复 + 测试时序修正。
6. 服务故障注入全部来自既有测试：`auth.e2e` 短暂 stop/start `syncwave-s1-identity-app`；`chat-pending` 短暂 stop/start `collaboration`；`chat-reconnect` 短暂 stop/start `realtime-b`。三者在最终套件末段（约 12:34 本地时间）按序执行并在 finally 恢复；套件结束后（12:35 快照）17001–17004 均 200、9 个本项目容器均 Up（`environment.txt`）。未操作其他项目容器/卷/数据。最终套件期间 impl-collaboration 按要求暂停真实重负载；套件结束后已发 ALL CLEAR。

## 5. `sync_response_too_large` 有界降 limit 证据

- 实现：`model/sync.ts::nextSyncLimit` 每步严格向下取半，序列 50→25→12→6→3→1，最小 1，不产生 0；`session-runtime.ts` 仅对 code=`sync_response_too_large` 的 502 触发，失败时不调用 `acceptSyncPage`、不 `applySyncPage`、不推进 `syncProgress.token`、不替换 Query；同一运行次内有界循环（最多 8 次尝试）；limit=1 仍失败则抛出真实错误。其他 5xx/权限错误不走回退。
- 单测：`tests/sync.test.mjs` 覆盖 `nextSyncLimit` 50→25→12→6→3→1、1→null、非法值、序列；`tests/chat-policy.test.mjs` 覆盖 502 `sync_response_too_large` 稳定 code/status 及其他 5xx 不映射为该回退。
- 真实 Electron E2E 观测（`final-chat-sync-limit.e2e.log`）：

```json
{"scenario":"sync_response_too_large_same_cursor_fallback","failed":{"status":502,"limit":50,"has_cursor":true},"retry":{"status":200,"limit":25,"has_cursor":true},"same_cursor":true,"relevant_requests":[{"status":502,"limit":50,"has_cursor":true},{"status":200,"limit":25,"has_cursor":true},{"status":200,"limit":25,"has_cursor":true},{"status":200,"limit":25,"has_cursor":true}],"base_room_preserved":true,"worst_room_converged":true}
```

- 限制：在当前冻结消息上限（8192B）下，合法页在 limit≤25 时单页内容不可能超过 2MiB（25×约 49KiB < 2MiB），因此真实数据只能触发 50→25 这一步；50→25→…→1 的完整递减链与 limit=1 失败路径由 Node 单测与 Main policy 测试覆盖，未用 mock 后端冒充真实 BFF 证据。

## 6. 未完成项/限制与依赖

- 未实现（按 G2 范围与 lead 指示）：pin、Files/图片/文件/表情、群头像、DND、系统消息、通知、搜索；无相关字段/页面/请求白名单。
- 独立验收尚未执行；本报告为 impl-web 自测，最终结论必须由未参与实现的新独立 Agent 按 G2 验收计划复核。
- 联系人/角色/禁言/资料无新 WS 帧；第二设备通过下一次完整 `/sync` 轮次或重连/刷新收敛。E2E 使用了真实的重新登录/重载触发完整同步 v3 收敛；自身写操作通过真实写后确认轮立即收敛。
- 未提交/推送/归档；未修改后端/数据库迁移/OpenSpec/tasks/根构建/compose/AGENTS/产品 docs；仅新增本证据目录。
- 后端缺口：无（impl-collaboration G2 后端与 impl-realtime 真实服务已交付且通过本 Web 真实链路）；若后续服务端契约变更，需同步更新 Web validator/白名单并重跑本证据。

## 7. 证据索引

见同目录 `EVIDENCE-INDEX.md`；关键文件：`REPORT.md`、`source-file-hashes.txt`、`revision.txt`、`environment.txt`、`static-results-final.txt`、`e2e-final-suite-results.txt`、`final-*.log`、`artifacts/`。
