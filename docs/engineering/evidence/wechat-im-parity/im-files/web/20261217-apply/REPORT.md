# im-files / Web + Electron 实现自测证据

日期：2026-12-17；负责人：impl-web；分支：`refactor`；基线 HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（全部 Web/合同/证据改动尚未提交，工作区为未提交状态）。

状态：**Files/Protocol v3 自测通过（覆盖项见下）；Stickers/v4 尚未实现，不是 v4 Ready。** 独立验收尚未执行；未覆盖项在 §7 明确列出，不能用本报告代替独立验收或完整合同 pass。

## 1. 环境与构建绑定

- Windows `10.0.26300.0`，Node `v24.24.0`，pnpm `10.10.0`，Electron `45.7.0`，TypeScript `tsc --noEmit`。
- 最终应用从 `syncwave-web` 构建并打包到临时普通 ACL 路径：`%TEMP%\syncwave-im-files-web-e2e`；不使用 `--no-sandbox`，不关闭 Electron 安全选项。
- 最终包哈希（详见 [environment.txt](logs/environment.txt)）：
  - `同频.exe` SHA256：`E4BAD8195BAAE13CDBDA49ED4021511B35E59872A0CC82B88BAA14708582491B`
  - `resources/app.asar` SHA256：`E88C2ECE5FCAEF1D954A9C1A66F6E111A4A4E31421D9B7379672050B979AA7E4`
- 最终源码哈希清单：[file-manifest-sha256.txt](file-manifest-sha256.txt)（55 个关键合同、源码、测试文件）。
- 最终构建/打包日志：[logs/build-pack.log](logs/build-pack.log)。

### 实时服务观察窗口（2026-12-17 15:50 本地，打包后）

| 端口 | 服务 | `/health/ready` | 说明 |
|---|---|---|---|
| 17001 | Identity | 200 | live |
| 17002 | Collaboration | 200 | live im-files/0006 + sync v3 版本 |
| 17003 | Realtime A | 200 | 已由 lead/impl-realtime-files 切到 v3；本 Web 未重启任何服务 |
| 17004 | Realtime B | 200 | 同上 |
| 17005 | Files | 200 | live Files/worker |

原始响应见 [logs/live-services.txt](logs/live-services.txt)。Realtime 的 v3 cutover 由 lead/impl-realtime-files 执行，证据见 [im-files/realtime/20261217-cutover/REPORT.md](../../realtime/20261217-cutover/REPORT.md)。

## 2. 本轮交付摘要

合同：

- 新增冻结合同 [im-files-ui-design-contract.md](../../../../../im-files-ui-design-contract.md)。
- 更新既有合同头注/扩展说明：[desktop-ui-design-contract.md](../../../../../desktop-ui-design-contract.md)、[contacts-groups-ui-design-contract.md](../../../../../contacts-groups-ui-design-contract.md)、[chat-ui-design-contract.md](../../../../../chat-ui-design-contract.md)。

共享/消息模型：

- 新增 `src/shared/lib/file-content.ts`：四种 `content_type`、规范 `{"file_id":"..."}` 单文件 JSON 严格解析、兼容安全占位、预览文案、安全位图 MIME 集合。
- 更新消息/查询校验与模型：`RoomSummary/RoomDetail` 新增必填 `avatar_file_id`；`PATCH /v1/rooms/{id}` 支持 `avatar_file_id`；`sendMessage` 支持 `image|file|sticker`；pending 持久化 `contentType`，旧/畸形记录在新版本加载时安全失败；撤回/ reset/房间移除清理文件读取 Query。
- 新增官方 shadcn 源码 `src/shared/ui/progress.tsx`、`src/shared/ui/popover.tsx`（用户要求官方 registry 组件；没有引入第二 UI 体系）。

Electron Main/Preload：

- 新增 `electron/files-policy.mjs`、`electron/files-http.mjs`、`electron/files-runtime.mjs`，实现原生单文件选择、单请求流式上传、进度/取消/显式重试、按上下文批量元数据读取、安全位图读取、系统保存对话框流式保存、operation 取消、账号/窗口/导航生命周期取消。
- 新增窄 IPC：`files:pickUpload`、`files:retryUpload`、`files:cancelUpload`、`files:readMetadata`、`files:readImage`、`files:saveFile`、`files:cancelOperation` 与 `files:upload` 事件；Preload 精确暴露 `window.syncwave.files`，不暴露 token/grant/endpoint/本机路径。
- `AppInfo`/renderer 路由白名单仍不含 Files endpoint、`/v1/file-grants`、`/v1/files*`；CSP 仅在 `img-src` 加入 `blob:`，`connect-src` 未放宽；无 `shell.openExternal`。
- 新增运行时依赖 `ws@8.23.3`（MIT）与开发依赖 `@types/ws@8.18.2`。原因：Node 的 WHATWG/global WebSocket 无法暴露升级前 HTTP 400 `unsupported_protocol`，也无法在其拒绝 101 子协议回显时区分协议不兼容与网络错误；`ws` 仅在 `electron/main.ts` 使用，用于精确查看非 101 响应/升级子协议并读取帧。该依赖不进入 renderer，不改变 CSP/sandbox；最终 `app.asar` 包含 `ws`（见 `environment.txt`）。
- Main WS v3：发送精确 `Sec-WebSocket-Protocol: syncwave.ws.v3`，校验 101 回显、`connection.ready.version=3`、每个帧 version=3；HTTP 400 `unsupported_protocol`、101 缺失 v3 回显、ready/帧 version 错都进入终止协议错误（`protocol_mismatch`/1008），不无限重连；renderer 的 1008 终态不自动/手动重连；协议不兼容时 composer/群/联系人/上传写入口按终态门禁处理。测试侧 `tests/chat-realtime-proxy.mjs` 已改为要求/回显 v3 并以 v3 连接上游。

Renderer：

- 附件 composer：官方 Popover + Progress；单附件状态 `选择中→上传中（百分比/已发送字节/可取消）→处理中→已就绪/失败（仅可重试错误显示重试）/取消`；图片 target ready 后复核安全位图；独立发送按钮；不接文本草稿；不携带 caption；不跨房发送。
- 消息：`image` 安全缩略图/原图 + 图片预览 Dialog + 保存；`file` 始终文件卡（真实名称/大小/类型 + 保存）；`sticker` 紧凑安全位图 + 预览（无保存/收藏）；未知/畸形 JSON 显示安全占位；recalled 不读 Files、关闭已打开预览、取消在途读取。
- 图片/表情预览 Dialog：文件名/尺寸/原图、loading/失败/权限/不可用文本、转圈 reduced-motion、Escape/关闭后焦点归还触发按钮、图片保存、sticker 无保存。
- 群头像：会话列表群项、聊天顶部、群信息显示 `avatar_file_id` 真实安全位图；owner/admin 设置/更换/移除，普通成员只读；失败/409 显示真实错误并刷新群资料，不自动用旧版本重试；移除经确认 Dialog。
- 消息 metadata 批读：每批 ≤50、批内 fileId 去重、最多 2 批在途；只读取可见消息；Query 只读，不写回消息/pending；错误可手动重试，不循环自动重试。
- 渲染层未接触 WebSocket/票据/token/grant/本机路径；无收藏/“我的表情”/最近使用/Unicode emoji 入口。

## 3. 最终执行与结果

所有命令均由本人在最终打包之后执行；原始退出码与日志如下（命令列表见 [commands-executed.txt](commands-executed.txt)）：

| 命令 | 退出码 | 结果 | 日志 |
|---|---:|---|---|
| `pnpm.cmd typecheck` | 0 | 通过 | [logs/typecheck.log](logs/typecheck.log) |
| `pnpm.cmd lint` | 0 | 通过（0 warnings） | [logs/lint.log](logs/lint.log) |
| `pnpm.cmd test` | 0 | **82/82** 单元测试通过 | [logs/unit-tests.log](logs/unit-tests.log) |
| `node --test tests/files-runtime.e2e.mjs` | 0 | **1/1** 真实 Main FilesRuntime 集成通过 | [logs/files-runtime-integration.log](logs/files-runtime-integration.log) |
| `node --test tests/realtime-v3.e2e.mjs` | 0 | **1/1** 打包 Electron WS v3 正反例通过 | [logs/realtime-v3-fixture.log](logs/realtime-v3-fixture.log) |
| `node --test tests/electron.e2e.mjs` | 0 | **2/2** 打包 Electron 安全/Preload/窗口 fixture 通过 | [logs/electron-fixture.log](logs/electron-fixture.log) |
| `node --test tests/chat.e2e.mjs` | 0 | **1/1** 真实 v3 Realtime 下聊天界面 smoke 通过 | [logs/chat-smoke-v3.log](logs/chat-smoke-v3.log) |
| `node --test tests/chat-stale-state.e2e.mjs` | 0 | **1/1** 经 v3 测试代理的真实聊天 smoke 通过 | [logs/chat-stale-state-proxy-v3.log](logs/chat-stale-state-proxy-v3.log) |
| `node --test --test-concurrency=1 tests/chat-files.e2e.mjs tests/chat-files-faults.e2e.mjs` | 0 | **2/2** 打包 Electron Files UI E2E 通过（30.1s） | [logs/files-electron-e2e.log](logs/files-electron-e2e.log) |

说明：`tests/files-runtime.e2e.mjs`、`tests/chat.e2e.mjs`、`tests/chat-stale-state.e2e.mjs` 使用 live Identity/Collaboration/Files 或 live v3 Realtime；测试创建了临时用户、群、文件与消息。Fault E2E 使用本地 loopback 的测试侧 Files 故障注入代理做取消/503/重试控制，成功重试和正常路径的字节都转发到真实 Files 17005；生产代码没有故障代理开关。测试侧只替换 Main 的 `dialog` API；生产应用仍使用系统原生对话框，没有测试环境变量绕过。

## 4. 真实 Electron Files E2E 覆盖

`chat-files.e2e.mjs`（真实 live 服务 + 最终打包 Electron）：

- 图片 target 选择非图片文件：ready 后复核显示“所选文件不是可用图片。”，不出现发送按钮，可移除。
- 图片上传→发送图片消息→图片预览→经系统保存对话框保存原图，磁盘字节与源 PNG 一致；预览打开时从 API 撤回该消息，Dialog 立即关闭、消息行变为“消息已撤回”、图片预览入口消失。
- 文件上传→发送文件消息→文件卡显示 Files 名称并保存，磁盘字节与源文本一致；撤回后卡片/保存入口消失。
- 自制图片作为 sticker 上传→发送表情→紧凑显示→打开预览（标题“表情预览”、无保存入口）→Escape 关闭并归还焦点到预览按钮。
- 群信息打开后通过真实 Collaboration API 提升群 `profile_version`：头像上传得到 409 真实错误并刷新群资料；手动重新上传成功；随后验证头像显示、移除确认、移除后占位、再次设置。
- 普通成员（另一真实账号登录）查看群头像但只读：无设置/移除按钮，显示“仅群主和管理员可以修改群头像。”；成员头像位图可见。
- 390px 宽度下无整页横向溢出；`screenshots/files-room.png`、`files-group-avatar.png`、`files-member.png` 已保存。
- 打包后收集 pageerror/console error 为空。

`chat-files-faults.e2e.mjs`（真实 live 服务 + 测试侧 Files 故障代理）：

- `hold` 上传：出现真实取消按钮；点击取消后附件卡消失、不可发送、Main upload 任务取消；不会产生消息。
- `fail` 503：显示“文件服务暂时不可用。”和显式“重试”，不是假成功；期间发送普通文本消息成功，证明 Files 故障不阻断文本聊天路径。
- 点击重试：代理 `pass` 转发到真实 Files 17005，成功 ready 后可发送图片消息并显示图片预览。

`files-runtime.e2e.mjs`（live Identity/Collaboration/Files，直接调用真实 `FilesRuntime`）：

- 真实上传/ready FileView、owned_upload 预览字节、message 上下文元数据/原图/保存、room_avatar 上下文元数据/原图、保存取消、非成员读取被拒、群成员读取头像成功。

`realtime-v3.e2e.mjs`（最终打包 Electron + 本地真实 WebSocket 协议 fixture）：

- 校验发送 `syncwave.ws.v3`、101 回显、ready v3；v2 帧/ready 进入 `protocol_mismatch`/1008；升级前 HTTP 400 `unsupported_protocol` 进入 `protocol_mismatch`/1008；101 缺失 v3 回显进入 `protocol_mismatch`/1008；v2 in-band mismatch 不再触发无效 close code 异常。

## 5. 验证中修复的真实缺陷

- `readFileBuffer` / `readFileToPath` 未调用 `request.end()`，导致真实 Files 内容读取/预览/保存在 120s 或 10min 后超时；真实集成测试首先暴露，已修复并复验通过（这是本轮最重要的真实缺陷）。
- 图片/表情预览 Escape 关闭后未把焦点归还到预览触发按钮；增加关闭后的确定性焦点归还。
- 上传事件可能早于 `pickUpload` IPC 结果到达，旧 hook 会把 ready 状态回退到 uploading；已改为保留已到达的状态。
- 群头像选择非安全位图时未拒绝；已加入 ready 后安全位图复核与“重新选择/移除”状态。
- WHATWG WebSocket 客户端 `close(1008)` 在 Node/Electron 抛无效 close code，导致协议终态无法清理；改用 `ws` 后先发出/返回 `protocol_mismatch`/1008 终态，再用允许的 close code 释放连接。

## 6. 边界与证据实拍

- 最终截图：[screenshots/files-room.png](screenshots/files-room.png)（图片/文件/表情消息与附件界面）、[files-group-avatar.png](screenshots/files-group-avatar.png)（群头像设置/冲突恢复后）、[files-member.png](screenshots/files-member.png)（普通成员只读）、[files-faults.png](screenshots/files-faults.png)（故障重试后）。
- 测试仅在打包 Electron 的测试进程内替换了 `dialog.showOpenDialog/showSaveDialog` 以返回临时路径；生产 Main/Preload 代码不包含路径、环境变量或故障开关，测试也未关闭 sandbox/CSP。用例中保存文件为临时目录普通文件，随后按字节比对。
- 真实升级窗口：Gateway A/B + Router 由 lead/impl-realtime-files 协调切到 v3；Web 只消费 17003/17004，不重启共享服务。Files 所有者曾在窗口内短重启 Files 容器，之后保持健康；Web 未重启任何容器。
- Live API 观察：本轮没有发现阻塞性的 API gap；`POST /v1/rooms/{id}/messages` 返回既有 `PersistedAck`（`message_id`），不是完整 MessageView，客户端沿用既有 pending/ACK 路径。

## 7. 尚未覆盖/未完成（不得被本报告掩盖）

以下项仍未在本轮 Web 自测中逐项验证，独立验收必须补跑或明确接受：

1. **Stickers/v4 未实现**：同步 token v4、`sticker_favorites` 页段、收藏 API/Main 路由、Sticker picker/My Stickers/recent UI 不是本报告范围；本轮只到 sync v3。Web 当前不支持 v4 cutover。
2. 上传 **timeout**、上传中窗口关闭/账号切换、下载取消/失败的 Electron E2E 未覆盖；已覆盖取消、503 失败/重试与保存取消。
3. 群头像的 direct/disbanded 无编辑、成员移除/解散后不可用、移除时 409 版本冲突未分别在 Electron E2E 覆盖；普通成员只读与设置冲突已覆盖。
4. 既有整套 chat E2E（含所有代理/恢复/并发用例）未在 v3 cutover 后全量重跑；本轮只跑了 `chat.e2e`、`chat-stale-state.e2e` 及 Realtime owner 的 v3 真实 fixture。
5. 960×640/1280×800/1440×900 的 Files 专用截图与对比度矩阵、长文件名截断/全名、reduced-motion 专项、44px 逐控件测量、Blob 泄漏探针未逐项完成；已做 390px 溢出、5 个 Files 状态对比度（图片预览、房间、群头像 Sheet、上传失败、成员 Sheet）、焦点归还和现有 Electron 安全 fixture。
6. 未使用新的独立 Subagent 执行最终验收；本文件是实现者自测证据，不是独立验收结论。
7. 全部改动仍未提交、未推送、未归档；OpenSpec tasks 未标记。

