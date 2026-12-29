# 同频桌面端 · S1 技术骨架至 S6 真实聊天

这是安全 Electron Windows 桌面壳 + React/TypeScript/Vite 单 SPA。当前已有真实注册/登录/会话过期刷新/退出 auth 页面，以及真实房间/成员/消息/已读/撤回、`/v1/sync` 恢复、Main 持有的实时 WebSocket、IndexedDB 待发、长历史虚拟列表和成员管理。按钮、表单、卡片、提示和消息展示统一使用 shadcn/ui 官方组件；消息按官方 Message 文档用 `Message/Bubble/Avatar/MessageGroup` 组合，并采用用户指定的 shadcn `theme-blue` 蓝色语义主题。无假登录、样例头像/消息或 mock 用户。健康“正常”仅表示本次技术依赖探测通过。

**2026-12-18 v5 协议基线：** 共享协议/API 中的实体 ID 按十进制 Snowflake 字符串严格校验；WebSocket 子协议/帧为 `syncwave.ws.v5` / `version=5`，发送接受帧为 `message.accepted`（无 `room_seq`，不含持久化语义），非当前版本帧、已移除帧类型与未知帧类型被解析器拒绝；HTTP 消息接受响应为 `{message_id, room_id, client_msg_id, created_at}`，`message.created` 的 data 不再包含 `change_cursor`，`message.updated` 继续携带。`client_msg_id` 与本地关联值由非 UUID 的 CSPRNG 生成。参考 Web 仍通过 HTTP 接受入口发送，WS 只接收推送。

**2026-12-19 任务 2.7 验证：** 同步/协议单测、聊天/Sticker E2E 断言与 Realtime BFF sync 测试已清除旧 v2/v3/v4 token 与旧 ACK/待发迁移断言，验收计划同步更新。Web typecheck exit 0、Web 单测 123/123、Realtime lib 98/98、Rustfmt 通过；真实隔离 131 双 Gateway E2E 2/2 覆盖发送接受、序号、持久化、在线推送与 `/v1/sync` v5 两轮，PostgreSQL 实测 2 条消息、1 条撤回、`rooms.last_seq=2`。详见 任务 2.7 报告。
**2026-12-19 任务 2.6 验证：** 参考 Web/Electron 协议解析器只接受 `syncwave.ws.v5`；已删除旧版本握手/帧专用拒绝向量、旧 `message.persisted`/旧版本解析器测试分支及旧本地 ACK/缺失 `contentType` 迁移，保留非当前版本/非法帧的通用拒绝。`pnpm typecheck` exit 0、Web 单测 123/123、Node v5 契约 3/3、Realtime lib 98/98、真实隔离 130 双 Gateway 集成 2/2；既有 11.2 打包 Electron Main 协议 fixture 1/1 为补充回归（Main 未改，非当前包最终验收）。详见 任务 2.6 报告。
**2026-12-19 任务 11.2 验证：** 真实隔离 128 栈与普通 ACL 临时目录中的当前打包 Electron 通过 19 个 E2E 文件/25 个测试（官方聊天 16 文件 + `chat-send-status`/`chat-sync-limit` 补充真实后端 + 1 个协议 fixture）；WS v5、`/v1/sync` v5、消息结果与正式缓存合并回归通过。类型检查通过、单测 123/123；全量 lint 当前受并发无关 `tests/rtc-p0/electron-main.cjs` 阻塞。详见 任务 11.2 报告。11.3-11.15 仍未实现。

**2026-12-19 任务 11.16 验证：** 参考 Web/Electron 最终协议入口清理完成：旧 `realtime-v3` 测试入口已改为 `tests/realtime-v5.e2e.mjs`（脚本 `test:e2e:realtime-v5`），4 个无当前引用的 v3 协议夹具删除；代码搜索旧协议/token/旧入口/旧夹具为 0 匹配，`legacyUuid` 最终 Snowflake ID 负向断言和文档化的 preview avatar 行为保留。当前工作树重新打包 Electron 后：Web 单测 123/123、协议测试 8/8、真实打包 Electron 协议 E2E 1/1；隔离 144 真实后端双设备 E2E 1/1。详见 任务 11.16 报告。

**2026-12-20 任务 11.12 验证：** 参考 Web/Electron 已接入真实 WS v5 `presence.snapshot`/`presence.updated`、Main 固定窄 IPC 和连接级瞬态状态；联系人资料卡与群信息成员列表显示真实去重平台集合，断线显示“状态不可用”、重连后重新订阅校准。真实打包 Electron 45.7.0（普通 ACL 副本）在唯一命名隔离栈（Identity/Collaboration/双 Gateway；端口 41501-41504）运行 `chat-presence.e2e.mjs` **1/1** 通过（多平台、定向会话撤销、设备断开、群成员在线/离线、Gateway 停机重连）；Web typecheck exit 0、Web 单测 **132/132**。详见 任务 11.12 报告。11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 仍未实现。

**2026-12-20 任务 11.5 验证：** 参考 Web/Electron 的联系人/好友申请/精确用户名指定查询/待处理计数/单条备注/黑名单入口继续使用 v5/Identity 权威路径；新增 Main 精确 `PATCH /v1/contacts` allowlist/body 校验、批量备注 API/结果校验与通讯录标题栏 Dialog。真实打包 Electron 45.7.0（普通 ACL 副本）在隔离 `syncwave-contacts-ui` 栈（Identity/Collaboration/双 Gateway；端口 41601-41604）运行既有 `chat-contacts.e2e.mjs` **1/1**（35.4s）和新增 `chat-contacts-batch.e2e.mjs` **1/1**（23.6s）；覆盖空态、实际待处理计数、精确查询/未找到错误、键盘与焦点恢复、真实加载态、两行成功、部分成功/真实好友关系变化行错误、390px 无横向溢出与对话框对比度。Web typecheck exit 0、Web 单测 **135/135**、定向 ESLint exit 0。详见 任务 11.5 报告。11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 仍未实现。

范围依据：[桌面 Design Freeze](../docs/engineering/desktop-ui-design-contract.md)、[聊天 Design Freeze](../docs/engineering/chat-ui-design-contract.md)、[S6 规格](../openspec/changes/p1-react-chat/specs/react-chat/spec.md)、[工程骨架规格](../openspec/changes/p1-project-skeleton/specs/project-skeleton/spec.md)、[专项验收计划](../docs/engineering/p1-skeleton-acceptance-plan.md)。不修改遗留 Vue/Java，不提交/发布/归档。

## 工具与复现

当前验证工具：Windows 11、Node **24.24.0**、pnpm **10.10.0**；依赖全部 exact + `pnpm-lock.yaml`，Electron **45.7.0**、React **19.3.1**、Vite **8.4.3**、TypeScript **6.0.3**、electron-builder **26.18.0**、Playwright **1.66.0**。TypeScript 7.0 与当前 typescript-eslint 不兼容，选择其声明范围内的 6.0.3，不隐藏 peer 错误。只在项目内允许 `electron`/`esbuild` 必要安装脚本；没有改全局 profile，没有下载 Playwright browser（使用 Electron 自带 Chromium）。`electron-winstaller` 是未启用的安装器传递依赖，其脚本未授权/未执行；本阶段不构建 NSIS/MSI 系统安装包（portable使用临时解包启动器，不安装系统）。

在仓库根执行：

```powershell
pnpm --dir syncwave-web install --frozen-lockfile
pnpm --dir syncwave-web typecheck
pnpm --dir syncwave-web lint
pnpm --dir syncwave-web test
pnpm --dir syncwave-web build
pnpm --dir syncwave-web test:e2e
pnpm --dir syncwave-web test:e2e:chat
pnpm --dir syncwave-web dev
```

`dev` 使用 Node 持有 Vite server 和 Electron 子进程，`stdio: inherit`、非 detached、无 shell；Electron 正常关闭时关闭 server，Ctrl+C/终止时收尾。严格 CSP 下禁用 Vite HMR/React inline refresh preamble，CSS 使用外部 stylesheet；编辑后关闭并重启 `dev` 以应用最新 Main/Preload/renderer。不启动第二套前端或依赖 proxy。浏览器直开 Vite 能做 renderer 响应式预览，但健康动作明确报告缺少 Electron IPC，不模拟成功。

若工作区 Electron 运行文件被宿主环境（例如完整性标签）阻止且普通用户目录的同等版本运行副本可用，可仅在该开发进程设置 `SYNCWAVE_DEV_ELECTRON_BINARY=<部署副本的 electron.exe>`；这是开发进程配置，不改变 Main 安全选项或 renderer 能力。

## 安全边界与状态

| 操作 | owner / 规则 | 结果与资源 | 验证 |
|---|---|---|---|
| 窗口 / 设置 | Main 创建 1280×800、最小960×640无框窗口；拖动区与最小/最大/关闭是真实原生动作；shadcn/Radix DialogTrigger asChild 归还设置焦点 | 无托盘/自启动/自动更新；退出取消在途检查 | 真实 Electron 三尺寸、键盘、焦点与退出 |
| app info | 可信本窗口主 frame、零参数 | app.getVersion / process.versions、只读受控端点；无秘密 | IPC 正/负与设置 |
| checkHealth(serviceId) | 仅 identity/collaboration/realtime；可信本窗口主 frame；固定 loopback URL 的 `/health/ready` | 每服务并发≤1，总≤3；busy不排队；一次GET；2秒总deadline；≤16KiB响应；取消/错误关闭socket；不跟随30x、不retry | 单元真实HTTP + Electron fixture计数 |
| 认证 | Main 进程内存保存 opaque access/refresh token；窄 auth IPC 固定 register/login/me/logout 方法和路径；renderer 只拿到用户资料/状态/错误 | 原始 token 不进入 renderer/localStorage；超时/响应上限/不跟随重定向；退出、会话撤销或窗口关闭清理；网络/依赖错误不假报成功 | 真实 Electron auth E2E（真实 Identity/PG/Redis）、过期刷新、退出和不可用错误 |
| renderer 权限 | nodeIntegration=false / contextIsolation=true / sandbox=true / webSecurity=true；preload 仅窄方法（app info、health、auth、窗口） | 无raw IPC、Node/fs/shell；拒绝导航/重定向/新窗口/webview/权限；script self / style self + 唯一固定官方CSS hash，无unsafe-eval/unsafe-inline；打包connect none | 原生webPreferences / 第二窗口非法sender / 非法ID / CSP / 导航 |
| chat.request | Main 固定路由/方法/query/body 白名单，注入 Bearer；401 单飞 refresh 后仅重试一次；退出、失效、导航/关闭取消在途请求；错误只投影受控 code/status | HTTP/WS 均不进入 renderer；无任意 URL、无 token/WS 票据泄露；请求/响应有界 | chat-policy/http-policy 单测、真实聊天 E2E、并发 401 单飞刷新 E2E |
| chat.realtime | Main 调用真实 Identity `ws-ticket`，用内置 Node WebSocket 连接 Gateway；重复 connect 幂等；转发带 `connectionId` 的有界帧/状态；关闭/终态/清理 | renderer 只见状态与帧，票据不出 Main；Gateway Origin/CSP 不放宽 | 双 Gateway 跨节点、断线重连、离线漏消息 after_change 恢复 E2E |
| 聊天页面 | 正式房间/消息/成员/资料只在 TanStack Query；Zustand 只放本地交互/待发/连接展示；pending 按账号/房间/client_msg_id 持久化，接受确认只标记“待官方消息核对”，官方 `message.created`/历史/同步按 `client_msg_id`+`message_id` 删除记录；可重试入队错误保持 unknown 并用原键/原内容重试，永久 4xx/冲突才 failed；无法解释的本地 ACK 以通用待确认状态恢复；序号缺口经 `after_seq` 读穿补齐且不逐帧触发同步；分页/前插/虚拟列表有界 | 新会话/成员 Dialog、真实未读/已读/撤回/禁言/退出；S1 健康卡片在设置；`theme-blue` + 官方 Message 组件 | `test:e2e:chat` 套件、S1/S2 回归、真实 Identity/Collaboration/Realtime/PG/Redis/NATS |

Main 仅投影冻结的 `{service,status,checks}` schema 与必需矩阵：Identity postgres必需/redis可降级；Collaboration postgres必需/nats可降级；Realtime redis+nats必需。S1 当前严格校验该依赖字段集合与 `required` 布尔值，不转发未知原始字段；不回传原始body、headers、request_id、DSN、堆栈或任意字段。200/ok→正常，200/degraded→已降级并列检查失败，503/unavailable→不可用，网络/超时/非法响应→明确原因；默认未检查、在途检查中。Query 只在点击后执行，retry/refocus/reconnect/mount refetch均禁用。

默认端点：`http://127.0.0.1:17001` / `17002` / `17003`。仅进程环境可覆盖，供受控开发/测试使用；必须 `http://127.0.0.1:<1024以上端口>` 根路径、无认证/query/hash。renderer不能修改地址。例如：

```powershell
$env:SYNCWAVE_IDENTITY_ENDPOINT='http://127.0.0.1:17001'
$env:SYNCWAVE_COLLABORATION_ENDPOINT='http://127.0.0.1:17002'
$env:SYNCWAVE_REALTIME_ENDPOINT='http://127.0.0.1:17003'
pnpm --dir syncwave-web dev
```

`SYNCWAVE_DEV_URL` 仅脚本设置为明确 `http://127.0.0.1:5173`，packaged拒绝它。S2 token 只保存在 Main 内存中，应用重启需重新登录；正式持久化、签名和发布策略不在 S2。

## 真实 shadcn/ui 组件与严格样式 CSP

基础控件不是手写“类似shadcn”配方：用官方 CLI **4.24.1** 从 [Button](https://ui.shadcn.com/r/styles/new-york/button.json)、[Dialog](https://ui.shadcn.com/r/styles/new-york/dialog.json)、[Input](https://ui.shadcn.com/r/styles/new-york/input.json)、[Badge](https://ui.shadcn.com/r/styles/new-york/badge.json) 等 registry 实际生成源码到 `src/shared/ui/`；另按用户指定的 [Message](https://ui.shadcn.com/docs/components/base/message) 文档安装并使用 `Message/Bubble/Avatar/Card/Alert/Separator/ScrollArea/Empty/Label/Textarea`。`components.json` 固定 new-york（Radix）与 `@/shared` alias。可复现生成命令（会覆盖这些组件，主题调整后不要无审查执行）：

```powershell
pnpm dlx shadcn@4.24.1 add https://ui.shadcn.com/r/styles/new-york/button.json https://ui.shadcn.com/r/styles/new-york/dialog.json https://ui.shadcn.com/r/styles/new-york/input.json https://ui.shadcn.com/r/styles/new-york/badge.json --yes --overwrite
```

真实用途：Button用于检查/窗口/导航/设置/聊天操作；Dialog/DialogTrigger/Content/Title/Description/Close/Footer用于受控设置、新建会话与成员管理，自动focus trap与来源焦点恢复；Input用于认证、只读端点、新建会话和成员查找；Badge用于服务、连接与角色状态；Card/Alert/Empty/Label/Separator用于页面结构与状态。`Message/Bubble/Avatar/MessageGroup` 已按官方 Message 文档接入真实消息：连续同发送者分组、组末头像，长历史使用原生滚动容器 + `@tanstack/react-virtual`，不嵌套 Radix ScrollArea。Radix dialog **1.3.4** / slot **1.5.3** 及官方聚合包 `radix-ui` **1.8.4**（官方 Bubbles/ScrollArea 等组件所需）是shadcn底层，不是第二UI体系；组件导入统一使用 `@/shared/lib/utils` 的 `cn`，不安装外部 `cn` npm 包。生成源码仅按无障碍 44px 目标、中文可访问名称与 disabled 不降低对比度微调；颜色使用 `src/styles.css` 中 shadcn `theme-blue` 语义 token（按 AA 加深 muted-foreground、保留对比安全 destructive），不自造 hex 色板。Tailwind CSS **4.3.5** 与 tw-animate-css **1.5.0** 尊重 reduced motion。主界面保留导航、真实会话/消息、真实空态和必要状态；S1 健康诊断迁入设置，不堆技术说明/提示徽标/页脚文案。

Radix内置 `react-remove-scroll-bar` **2.3.9** 注入官方scroll-lock CSS。只白名单已核对的 [775字节原文](tests/fixtures/radix-scroll-lock-2.3.9.css)，SHA256(base64) `nzTgYzXYDNe6BAHiiI7NNlfK8n/auuOAhh2t92YvuXo=`，Main CSP与本地meta一致；不加unsafe-inline，不暴露nonce/原始IPC。成立条件：S1全窗布局无body scrollbar，body margin/padding均0，gap0。单元严格验证依赖版本与官方getStyles源码指纹 `0a7278dcd27804055f735e94c7f60d8b82275f6343962045a453b90fbfa94d17`；Electron测试在三个尺寸验证实际注入CSS同hash、scroll锁/恢复与控制台无CSP错误。依赖源码/布局变化必须失败并重新审查，不动态信任任意style。

## Windows 未签名开发预览

```powershell
pnpm --dir syncwave-web pack:dir
pnpm --dir syncwave-web pack:win
# 无Vite server时打开 release/win-unpacked/同频.exe 或 portable预览exe
```

appId `com.syncwave.desktop`、productName `同频`、Windows x64；产物在 `release/`，不进入git。portable文件名 `Syncwave-0.1.0-win-x64-preview.exe`。只输出 unpacked + portable，不安装系统服务/自启动。`signExecutable: false` 跳过开发预览的代码签名但保留图标/元数据资源编辑；不代表正式签名发布，Windows 可显示未签名警告。Windows 图标、桌面壳和认证页均使用用户指定的同频波形。由 `assets/workspace-brand-symbol.png` 生成的图标随包提供，更新图形后可在仓库根目录运行 `python syncwave-web/scripts/create-icon.py`（需要 Pillow）重建 PNG 和多尺寸 ICO。

可对 unpacked 使用相同真实 Electron 合同测试：

```powershell
Push-Location syncwave-web
$env:SYNCWAVE_TEST_EXECUTABLE=(Resolve-Path 'release/win-unpacked/同频.exe').Path
pnpm test:e2e
Remove-Item Env:SYNCWAVE_TEST_EXECUTABLE
Pop-Location
```

## Windows 语音输入

设置 `SYNCWAVE_DICTATION_URL` 为获准的 `/v1/dictation/live` WebSocket 地址。开发夹具可用 `ws://127.0.0.1:17011/v1/dictation/live`，远端使用 WSS。服务配置见 [Rust 后端说明](../syncwave-rust/README.md#windows-桌面语音输入)。

从 `syncwave-rust` 构建 `cargo build --release -p syncwave-dictation-native`，设置 `SYNCWAVE_DICTATION_NATIVE` 为生成的原生助手 EXE 绝对路径，再运行 `pnpm --dir syncwave-web pack:win`。原生助手随包放在 asar 外。安装包内的快捷键与托盘功能需要该文件。

Windows 全局语音输入在桌面设置中启用。默认快捷键为 `Ctrl+Shift+Space`，支持更改、按住说话和按键开始与结束。外部控件的原选区经验证后才执行写入，其他可听写控件可通过浮层显式复制。通过 `node --test tests/dictation-live.e2e.mjs` 对已启动的真实 Identity、Redis 和 Qwen 栈复验，提供 `SYNCWAVE_TEST_IDENTITY_URL`、`SYNCWAVE_TEST_DICTATION_URL` 和 `SYNCWAVE_TEST_DICTATION_WAV`。

## 测试与证据边界

- `test`：真实本机HTTP fixture验证正常/degraded/503、无retry/redirect、大小上限、timeout/cancel/network、非法端点/ID、静态边界；不是Rust/PG/Redis/NATS集成证明。
- `test` 中的 `protocol.test.mjs`/`pending.test.mjs`/`messages.test.mjs`/`chat-validation.test.mjs` 当前覆盖 WS v5 帧与 `syncwave.ws.v5` 子协议、`message.accepted`、非当前版本与非法帧拒绝、接受确认与官方消息的两种到达顺序、可重试/永久失败分类、无法解释的本地 ACK/malformed 记录恢复、乱序/缺口检测与 `after_seq` 合并；不替代真实后端/打包 Electron 验收。
- `node --test tests/realtime-v5.e2e.mjs`：真实打包 Electron + 本地真实 WebSocket 协议 fixture，校验 Main 只提供 `syncwave.ws.v5`、101 回显、ready/帧 version=5、非当前版本帧/ready 与缺失回显进入 `protocol_mismatch`/1008；升级前 400 `unsupported_protocol` 不自动重连。需要已构建应用可执行文件。
- `test:e2e:moments-relations`：真实打包 Electron 下从联系人页解除好友、重新加好友、加入黑名单，验证 Moments 缓存即时隐藏；需真实关系服务与 v5 协议。
- `test:e2e`：真实 Electron `_electron`、动态loopback HTTP fixture；三个尺寸、状态3轮、HTTP计数、非法ID、并发busy、Node不可见、第二窗口sender拒绝、导航/新窗拒绝、窗口控制/设置焦点、reduced motion、逐可读文本实际计算对比度≥4.5:1、截图。输出 `test-results/`（独立标注fixture性质）。
- `node --test tests/real-backend.e2e.mjs`：在三个真实Rust服务已运行于默认loopback端口时使用，先通过真实 Identity 注册/登录/me，再通过同一Electron窄IPC读取真实健康状态；与HTTP fixture测试分开记录，不替代后者。
- `node --test tests/auth.e2e.mjs`：真实打包 Electron 连接真实 Identity/PostgreSQL/Redis 的 auth 流程；覆盖注册、登录、me、access 过期后一次真实 refresh、退出、错误凭据、Identity 服务不可达错误，以及 renderer 无 token/localStorage 泄露。测试用 `tests/fixture` 的 WSL PostgreSQL 会话 fixture 过期真实会话，并临时停止/恢复自己的 Identity 容器；无 mock 用户或假会话。运行示例：`$env:SYNCWAVE_TEST_EXECUTABLE=(Resolve-Path 'release/win-unpacked/同频.exe').Path; node --test tests/auth.e2e.mjs`。
- `pnpm --dir syncwave-web test:e2e:chat`：真实打包 Electron + 真实 Identity/Collaboration/Realtime/PostgreSQL/Redis/NATS 的 S6 聊天套件，使用 `--test-concurrency=1`（pending/reconnect 用例会真实停机并重启 collaboration/realtime-b 容器，不能与其他服务故障用例并行）。覆盖真实注册/登录、精确用户名私聊/群聊、成员添加/移除/禁言/解除/主动退出与 409 epoch 刷新、消息发送与 ACK/正式对账、未读/已读、撤回、双 Gateway 跨节点收发、250 条真实长历史虚拟列表与前插锚点、中文 IME、960/1280/1440 与 390px 布局/对比度/44px/reduced-motion、并发 401 单飞刷新与 refresh 失败、阻塞请求取消、realtime 重复 connect 幂等、账号切换隔离、IndexedDB 存储失败与协作停机后的待发刷新恢复、Gateway B 断线后 after_change 漏消息恢复、真实控制日志裁剪后的 `/v1/sync` reset 重建、真实房日志裁剪后的 room reset、正常 WS 零逐条 sync、静默丢帧/延迟历史恢复缓冲、双房间 after_change 补拉，以及测试边界注入下的 90s stale 状态。测试代理只统计/丢弃/延迟真实服务流量，不伪造成功数据；stale 用例用受控时钟推进 90s 并在真实失败后恢复。必须先启动真实服务并设置 `SYNCWAVE_TEST_EXECUTABLE`，Web 工作目录执行；不能用 fixture 或浏览器预览替代。S6 自测日志和截图落在 `docs/engineering/evidence/p1/S6/20261216-s1/`，最终 S7 独立验收仍须另跑。
- `pnpm --dir syncwave-web test:e2e:presence`（或 `node --test tests/chat-presence.e2e.mjs`）：真实打包 Electron + 真实 Identity/Collaboration/双 Gateway 的在线状态 E2E；需要隔离栈的 `SYNCWAVE_TEST_*` 端点与 `SYNCWAVE_TEST_EXECUTABLE`，并设置 `SYNCWAVE_TEST_REALTIME_CONTAINER` 为隔离的 Gateway A 容器（用于真实停/启和重连校准）。覆盖多平台（iOS/Android 分别连接双 Gateway）、定向会话撤销、设备断开离线、群信息成员在线/离线、Gateway 停机期间状态不可用与恢复后重新订阅；不证明 11.13/11.15 的全面 UI/性能/最终打包验收。
- `pnpm --dir syncwave-web test:e2e:contacts-batch`（或 `node --test tests/chat-contacts-batch.e2e.mjs`）：真实打包 Electron 批量备注与联系人状态 E2E；需要隔离栈的 `SYNCWAVE_TEST_*` 端点和 `SYNCWAVE_TEST_EXECUTABLE`。测试启动一个只转发真实服务的本地 Collaboration 代理，短暂保留一个已由真实 Collaboration 处理完成的批量响应以观察 UI 的加载态；不伪造响应或数据。覆盖空态、实际待处理申请计数、精确用户名指定查询及未找到错误、键盘打开/选择/提交/关闭并恢复焦点、批次结果、部分成功与真实好友关系变化行错误、390px 无横向溢出；现有 `chat-contacts.e2e.mjs` 覆盖发送/接受申请、单条备注、解除好友、拉黑/解除及黑名单。该套件不替代 11.13/11.15 的全面 UI/无障碍/最终打包验收。
- `node --test tests/fixtures/negative-baseline.test.mjs`：保留的故意失败规则基线，仅用于证明安全/CSP断言可以真实失败；不加入正常 `pnpm test` glob，勿在发布判定中把它当通过。
- `node --test tests/fixtures/auth-negative-baseline.test.mjs`：S2 安全失败基线，故意断言缺失服务凭据被放行、票据可重用、refresh 重用不撤销会话、密码泄漏；对安全实现应 4/4 失败，不加入正常 `pnpm test`。
- `node tests/fixture/portable-cdp-check.cjs <portable.exe> <证据目录>`：默认启动后另起一个仅测试用的 portable 进程，带临时远程调试端口和指向关闭端口的 `SYNCWAVE_*_ENDPOINT` 环境变量；验证实际本地窗口加载、三服务 unavailable/错误文案、`window.require` 隔离和窄 bridge，保存截图后关闭进程。不会启用默认调试端口或修改打包安全设置；它不是正常启动路径的替代。
- K01/K02：build/typecheck/lint/注册单元；K10/K11/D01–D05：Electron合同；K14：打包+离线启动；K13：本README。Desktop自测不等于最终独立验收，不能抵消K04–K09/K12真实后端与资源门禁。
- 所有环境/命令/退出和失败保持在 `test-results` 与最终报告。若原生 Electron 启动失败，则截图、原生控制与离线启动必须保留 failed/blocked，不能用静态HTML或fixture冒领。
- Windows 未签名 portable 预览可能触发系统安全/扫描提示；本项目不降低 Electron 安全设置或绕过系统提示。实际启动结论必须保留真实结果，不能以 unpacked 通过替代 portable 的启动证据。

清理仅本工程生成目录/自己的测试进程，先核对绝对路径；不要删除根或其他服务依赖/卷，不安装系统工具、不终止遗留进程。

## Social Moments（2026-12-18）

- 新增 `src/shared/api/moments*`、`src/features/moments/**`，以及 Electron `social` endpoint/health、`chat-policy` 的精确 Social 路由、Files `moment_image`/`moment_video`/`moment_cover` 上传目标与 `moment`/`moment_cover` 上下文。媒体读取由 Main 向 Social 申请短时 grant 后再读 Files，renderer 不接触 grant/服务地址。
- `pnpm test` 覆盖 Moments 校验模型、policy、Files Runtime 的 Social grant/视频/上传目标等规则测试；`pnpm typecheck`、`pnpm lint`、`pnpm build` 必须通过。
- 真实打包 Electron E2E：`node --test tests/moments.e2e.mjs`（或 `pnpm --dir syncwave-web test:e2e:moments`）。需真实运行 Identity(17001)/Collaboration(17002)/Files(17005)/Social(17006) 以及 MinIO/PostgreSQL/NATS；使用 `SYNCWAVE_TEST_EXECUTABLE` 指向普通 ACL 可执行路径的真实打包应用。测试覆盖文本发布、点赞、详情评论、带图动态与图片查看、Files 链接、封面设置、作者删除；当前不覆盖全部验收矩阵（隐私 UI、视频 UI、取消/重试、依赖失败/会话过期、窄屏对比度等），以 `docs/engineering/evidence/social-moments/` 的报告为准。
- `test:e2e:moments-a11y` 覆盖 Moments 空/加载/错误/恢复/权限拒绝、四档响应式、实际对比度、44px、焦点与 reduced-motion；`test:e2e:moments-privacy` 需真实 Realtime Gateway(17003) 与已连接的联系人目录，验证朋友圈隐私开关隐藏/恢复好友动态。Realtime 测试 env 不提交；当前 Web 与工作树 Realtime 均为 v5；该专项测试仍需真实关系目录环境，本轮未将其作为证据，不能用它替代隐私开关测试。
- `test:e2e:moments-interactions` 覆盖详情/根评论/回复/删除，`test:e2e:moments-pagination` 覆盖 Feed 分页与刷新，`test:e2e:moments-resilience` 覆盖真实 Files 失败重试与上传取消，`test:e2e:moments-session` 覆盖 access 过期刷新与会话撤销。它们均需真实服务运行；视频用例使用本地 `research/repos/mattermost/docs/site/static/images/dm-display.mp4` 作为真实 MP4 fixture，仅复制到 `test-results/`，不提交。
- im-core-capabilities 客户端契约（任务 11.1）：冻结最终 HashRouter 路由/页面、TanStack Query 唯一正式缓存/Zustand 本地状态/IndexedDB 本地耐久、8 capability 用户可见入口、消息注册表/媒体/流式/搜索/通知设置/同步/待发阶段、无障碍、Electron 安全/窄 IPC 与真实打包 E2E；任务 11.2 的 WS v5、`/v1/sync` v5、消息结果与正式缓存合并、11.5 的联系人/批量备注 UI、11.9 的已读/待发/多端和 11.12 的在线状态 UI 已完成真实打包回归；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 仍未实现。
