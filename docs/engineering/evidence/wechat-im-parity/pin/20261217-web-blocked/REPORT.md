# im-conversation-pin Web/Electron 实现自测证据（pin 后端前置）

日期：2026-12-17（Asia/Shanghai）；owner：impl-web；状态：**Web 代码/类型/单测/策略测试完成；真实 Electron E2E 因 pin 后端尚未实现而 blocked（未运行）；非独立验收结论**。本目录只记录 pin Web/Electron 侧；未勾选 OpenSpec tasks，未提交/推送/归档；未改后端、OpenSpec、tasks、产品文档或其他服务。

## 1. 冻结契约（Lead 2026-12-17 确认）

- `PUT /v1/rooms/{room_id}/pin` 成功顶层返回 `{room_id, membership_epoch, pinned, preferences_version}`；`room_id` 为十进制雪字符串；`membership_epoch`/`preferences_version` 为 JSON 安全整数，`preferences_version >= 1`，`pinned` 布尔；body 精确 `{pinned:boolean}`。
- `/v1/sync`、房间目录/详情（当前用户 active membership）必须含 `membership.pinned:boolean` 与 `membership.preferences_version:positive safe int`；重入/新 epoch 默认 `false/1`；旧 epoch/旧 preferences_version 迟到不覆盖。
- G2 当前（无 pin）响应缺少两字段是预期；Web 严格校验**不放宽**缺失字段，pin 后端实现前真实 pin E2E 和既有真实 E2E 都不能通过（会得到 `invalid_response`），不得用默认值/本地假状态绕过。
- 不改变 sync token v3、WS v2、服务端 GET /v1/rooms 排序/游标；客户端只在完整目录上按 `pinned DESC, last_activity_at DESC, id DESC` 排序。

## 2. Revision / 环境 / 指纹

- branch：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交工作树）。
- 源文件指纹：`source_files=123`，`tree_sha256=4EF489C4014E287A59B20A994BE3006B05B8F10FC377EDDA4FC3C75D627EAECC`（`source-file-hashes.txt` / `revision.txt`）。
- OS Windows NT 10.0.26300.0；Node v24.24.0；pnpm 10.10.0。
- 后端基线：Collaboration 迁移仅 `0001..0004`；Collaboration 源码无 `pinned` / `preferences_version` / `/pin`（`environment.txt`）。
- 执行边界：**未启动/重启/停止任何服务，未跑真实 Electron/E2E，未操作 G2 验证窗口**；仅在 `syncwave-web/**` 与当前证据目录写入。G2 验证期间 impl-collaboration 正在运行真实负载，因此真实测试留待其 pin 后端与窗口。

## 3. 实现改动（仅 `syncwave-web/**`）

### 3.1 类型、严格校验、API

- `src/shared/api/chat-types.ts`：`MembershipView` 增加 `pinned: boolean`、`preferences_version: number`；新增 `RoomPinView`（顶层 `room_id/membership_epoch/pinned/preferences_version`）。
- `src/shared/api/chat-validation.ts`：`isMembershipView` 严格要求 `pinned` 为布尔、`preferences_version` 为正安全整数（缺字段/错误类型直接拒绝，不提供默认值）；新增 `isRoomPinView` 严格校验 pin 响应。
- `src/shared/api/chat.ts`：新增 `setRoomPin(roomId, pinned)`，调用 `PUT /v1/rooms/{id}/pin`，body `{pinned}`，响应经 `isRoomPinView` 校验；继续走现有受控请求层，renderer 不接触 token/grant/任意 URL。

### 3.2 版本守卫与排序（模型层）

- `src/features/chat/model/rooms.ts`：
  - `mergeRoomSummary` 新增独立 `preferences_version` 守卫（同 epoch 仅 incoming.preferences_version >= current 才接受 `pinned`/preferences_version；与 `acl_version`/`profile_version` 相互独立）；`membership_epoch` 递增时接受新 epoch 的 membership 默认/当前值，旧 epoch 整份摘要继续拒绝；`role/muted_until/status/mute_all` 仍按 ACL 守卫，`name/announcement` 仍按 profile 守卫。
  - `applyPinToRoomSummary(summary, pin)`：要求同一 `room_id`、同 `membership_epoch` 且 `preferences_version` 不旧；跨 epoch/旧版本响应拒绝合并并等待完整 sync；同版本/新版本按真实响应值更新。
  - `sortRoomDirectory(rooms, complete)`：仅当完整目录标记为真时按 `pinned DESC, last_activity_at DESC, id DESC`；目录未完整时保留活动时间/ID 顺序，不声称全局置顶排序；不修改输入集合。
- `src/features/chat/chat-store.ts`：新增本地 UI 状态 `directoryComplete` 与按房间的 `pinStates`（pending/failed + desiredPinned/message/canRetry）；account start/stop 清除；不建立第二份权威实体缓存。
- `src/features/chat/session-runtime.ts`：
  - sync 在房间页段完成/重建完成时置 `directoryComplete=true`（初始/重置重建完成前不按置顶截断或删除会话）；reset/重连/账号边界由既有逻辑处理。
  - `setRoomPin`：真实 PUT 成功后仅在版本守卫通过时更新目录 Query；随后始终等待一个**提交之后启动**的完整 rooms 同步轮次收敛；sync 失败返回真实 refreshError，不伪造成功。房间移除时清理 pin UI 状态。
- `ChatWorkspace` 排序改为完整目录 `sortRoomDirectory` 结果；未读/草稿/待发/选中仍按 roomId 保持，不随排序改变。

### 3.3 UI（复用官方 shadcn / lucide / 既有边界）

- `src/features/chat/chat-workspace.tsx`：
  - 会话行增加同行的独立 DropdownMenu 触发器（+ 官方 DropdownMenu 组件，无新依赖）；不嵌套按钮（主行仍为 Button，操作按钮为兄弟节点）。
  - 菜单项为真实“置顶会话/取消置顶”；仅 active 房间显示；pending 时菜单项禁用，不重复提交；触发按钮显示 `会话操作，已置顶/未置顶` 的 aria 名称并用标题作 aria-describedby；行内 Pin 图标 + `sr-only`“已置顶”，状态不只靠颜色；未读点、标题、摘要、时间、选中态保持。
  - pending 显示真实 `role=status`“正在更新置顶…”（spinner `motion-reduce:animate-none`）；API/权限/网络失败显示 `role=alert` 真实错误，保留权威旧状态，提供显式“重试”（手动重发同一目标）与“刷新”（只读 sync）；写成功但 sync 失败显示“已更新/操作已提交，但会话列表尚未同步”，仅允许刷新；不自动重发。
  - 菜单键盘可开、Escape 关闭、Radix 焦点归还；操作导致行重排时按 roomId key 保留节点；刷新后行被移除或焦点丢失时回退到会话标题；错误/刷新按钮均 `h-11`（44px）。未添加 DND/通知/置顶消息入口。
- `src/features/chat/chat-parts.tsx`：RoomTitle 支持 id，供 aria-describedby 引用。

### 3.4 Electron Main 受控边界

- `electron/chat-policy.mjs`：新增精确 `PUT /v1/rooms/{SNOWFLAKE_ID}/pin` 路由、无 query、body 仅 `{pinned:boolean}`（缺字段/未知字段/非布尔拒绝）；仅允许进入既有受控 Collaboration 请求。
- 未改 `electron/preload.ts`、CSP、sandbox、contextIsolation、nodeIntegration、webSecurity；未新增 IPC/文件/网络通道；token 仍只在 Main。

### 3.5 测试/夹具

- 更新严格夹具与断言：
  - `tests/chat-validation.test.mjs`：membership 增加 pin 字段；缺 `pinned`/`preferences_version`、错误类型、0/非整数拒绝；`isRoomPinView` 正负测试。
  - `tests/rooms.test.mjs`：pin 字段 ACL 独立守卫、旧 preferences_version 不覆盖、新 epoch 重置、旧 epoch 不复活、`applyPinToRoomSummary` 同 epoch/旧版本/异 epoch/错误 room_id、完整/不完整目录排序（含 ID DESC 与不 mutation）。
  - `tests/chat-policy.test.mjs`：pin 正例、方法/path/body/query/未知字段/非法 ID 负例；transport 校验拒绝非法 body。
  - `tests/security.test.mjs`：Main policy 包含 pin 路由片段。
  - `tests/chat-helpers.mjs`：新增真实 `pinRoom` API helper。
  - `tests/chat-realtime-proxy.mjs`：新增仅用于真实响应延迟的 `holdNextSyncResponse()`（不生成假响应），供旧同步摘要覆盖测试。
- 新增 `tests/chat-pin.e2e.mjs`（**尚未执行**；真实打包 Electron + 真实服务，禁止 mock/浏览器替代）：
  1. pin/unpin 菜单、完整目录排序、草稿/选中/未读保持、真实 API 状态与 no-op 版本不增；同账号第二个 Electron profile 在 reload 后看到 pin（跨设备/重连）；群主移除再邀请产生新 epoch 后 pin 重置 false/1；键盘打开菜单、Escape/焦点归还、菜单对比度、390/960/1280/1440 无横向溢出。
  2. 被移除成员在本地旧目录上置顶失败：显示真实“你已不在该会话中”错误、保留旧状态、重试/刷新按钮，刷新同步后行被真实移除。
  3. 通过真实代理延迟一个 pin 前已到达的 `/v1/sync` 响应，在 pin HTTP 响应已合并且 pending 时释放旧同步；验证旧摘要不覆盖新 `preferences_version`（真实 BFF 响应，不 mock）。
- `package.json` 增加 `test:e2e:pin` 脚本；无新增/升级运行依赖，`pnpm-lock.yaml` 未改。

## 4. 已执行命令与结果（最终工作树）

| 命令 | 结果 | 日志 |
|---|---|---|
| `pnpm --dir syncwave-web typecheck` | exit 0 | `typecheck.log` |
| `pnpm --dir syncwave-web lint` | exit 0 | `lint.log` |
| `pnpm --dir syncwave-web test` | exit 0；**71 tests / 71 pass / 0 fail**（G2 68 + pin 3 个新测试） | `unit-tests.log` |
| `pnpm --dir syncwave-web build` | exit 0（Vite 650.73 kB JS；仅既有 chunk size warning） | `build.log` |
| `node --check tests/chat-pin.e2e.mjs` | exit 0（语法检查；未执行 E2E） | `static-results.txt` |
| `node --check tests/chat-realtime-proxy.mjs` | exit 0 | `static-results.txt` |

汇总：`static-results.txt`。无真实 API/DB/Electron 测试执行结果可记录为通过。

## 5. 真实 E2E 状态：blocked（非 passed / 非 failed）

- **阻塞原因**：pin 后端尚未实现。当前 Collaboration 迁移仅 0001–0004，源码无 pin 字段/路由；Web 按冻结契约严格校验，G2 响应会被拒绝为 `invalid_response`。同时当前处于 impl-collaboration 的真实 G2 验证窗口，本切片按要求不重启服务、不运行破坏性/真实 E2E、不干扰验证。
- 因此 `tests/chat-pin.e2e.mjs` 未执行；没有截图、真实 UI 对比度/键盘/390 证据，没有真实 API/DB 的 pin 数据。**这些都属于 pin 后端完成后的未完成项**，不得用当前单元测试替代最终验收。
- pin 后端就绪后的建议执行顺序（等协调窗口；真实打包 Electron、普通 ACL 路径、保持 sandbox）：
  1. 先确认 pin 后端返回契约与迁移已就绪；
  2. 运行 `pnpm --dir syncwave-web exec electron-builder --win --x64 --dir --config.electronDist=<official cached electron-v45.7.0-win32-x64.zip>` 并复制最终包到 `%TEMP%\syncwave-packaged-test\同频.exe`；
  3. 在 `syncwave-web` 下按顺序运行现有 G2 全量回归（23 文件，严格 pin 字段会让旧后端失败，属预期），再运行 `SYNCWAVE_TEST_EXECUTABLE=... node --test tests/chat-pin.e2e.mjs`（或 `pnpm test:e2e:pin`）；
  4. 将退出码、原始日志、截图、服务健康/回归结果补入本目录的新 attempt 或更新本报告状态；不要用缺字段响应压测通过。
- 预计需要更新的现有 E2E：取决于 pin 后端落地后的真实行为/选择器，但当前已检查现有测试未使用静态 membership 夹具；其 UI 断言主要依赖真实 API，pin 字段由后端提供后应可运行，需在窗口内重跑确认。禁用的旧 G2 响应不会被默认字段兼容。

## 6. 未完成项 / 限制

- 真实 pin 后端（`0005`、API、摘要/同步字段）尚未由 impl-collaboration 交付；本 Web 切片真实 E2E/性能/独立验收全部 blocked。
- 真实 UI 无障碍（键盘/焦点/对比度/390px/桌面）只完成了实现与 E2E 代码准备，未获得真实执行证据；最终独立验收必须重跑/复核。
- 服务端 no-op 不递增版本、真实 DB 迁移/权限、旧同步摘要并发、成员移除/重入 epoch 行为需要真实后端 E2E/后端测试验证；Web 单测只证明客户端守卫/排序纯函数。
- 本切片不添加 DND/通知/置顶消息/Files/表情/群头像；未提交/推送/归档/部署；未勾选 OpenSpec tasks。
- 独立验收未执行；本报告不是最终通过结论。

## 7. 证据索引

- `REPORT.md`（本文件）
- `revision.txt` / `source-file-hashes.txt` / `environment.txt`
- `static-results.txt` / `typecheck.log` / `lint.log` / `unit-tests.log` / `build.log`
- 后端契约与前端预期：本报告 §1、§3.1；pin E2E 文件：`syncwave-web/tests/chat-pin.e2e.mjs`（尚未执行）
