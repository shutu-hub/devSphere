# DevSphere 即时通讯桌面端实施方案（九张设计图范围）

- 版本：规划稿 v2（收紧为即时通讯与九张设计图范围）。
- 日期：2026-11-25。
- 项目根目录：`D:/GitHub/devSphere`。
- 实施目录：`D:/GitHub/devSphere/dev-sphere-frontend-main`。
- 范围：仅将原项目即时通讯部分及九张设计图所定义的页面做成桌面端，包含其必要的登录、联系人、设置、Electron 能力与前端验证。
- 设计入口：[当前主稿展示页](output/design-showcase/final-20261123/index.html)。
- 原始验证地址：`file:///D:/GitHub/devSphere/output/design-showcase/final-20261123/index.html`。
- 当前状态：实施规划，尚未执行代码重构、安装依赖、构建或运行验收。

> 本文依据前端源码、相关后端协议定义、设计汇总页与其中九张原图的只读检查编写。源码检查发现与实施建议分别说明，不代表功能已经运行验证。本轮仅修订本规划文件，不实施代码重构，不修改业务代码及仓库已有未提交变更。

## 1. 目标与范围

仅将原项目的即时通讯部分做成 Electron 桌面端，产品界面以九张设计图为边界。保留 Vue 3 技术栈，复用原有 IM、登录、好友、群聊、通知和上传能力；不把整个 DevSphere 平台搬进桌面端。

九图中的发现、公开主页、公开 AI 接待、共同体验、私人 Agent、活动空间、活动详情和时间协调，均属于本次桌面产品范围，不能因为原项目尚无对应模块而删减。原官网首页、朋友圈动态、面试、战情室、API 管理、监控等业务不进入本次桌面端。

目标：

1. 构建可安装的 Windows 桌面程序，具备窗口控制、托盘、系统通知、文件选择与下载能力。
2. 补齐基础 IM：登录、联系人、好友申请、私聊、群聊、文本、图片、文件、历史记录、未读、搜索、撤回与失败重试。
3. 将九张设计图实现为真实组件与可操作页面，不以整张截图代替应用页面。
4. 浏览器预览仅用于开发和九页视觉调试，不交付整个原 Web 平台的迁移、兼容入口或回归工程。

### 1.1 纳入与排除

| 类别 | 内容 | 处理 |
| --- | --- | --- |
| 九张主稿 | 消息、发现星图、公开主页、公开接待、共同体验、Agent 草案、活动空间、活动详情、时间协调 | 全部纳入页面与交互实施 |
| 必要支撑 | 登录与会话恢复、联系人与好友申请、群管理、本人资料和设置、附件上传下载 | 仅实现支撑九图主流程所需的部分 |
| 桌面基础 | 窗口、托盘、通知、IPC、凭证、缓存、安装包 | 纳入 |
| 原项目其他业务 | 首页、动态/朋友圈、面试、战情室、API 管理、监控、独立对象存储管理页 | 不迁入桌面、不新增入口、不重构，不作为本次业务回归对象 |
| 超出图稿的扩展 | 完整群音视频产品、多种通话布局、额外 Agent 产品后台、完整协作平台 | 不主动扩展；图中已有入口仅实现必要流程和真实能力状态 |

登录、联系人和设置虽无单独主稿，属于必要支撑页，不据此扩大为原平台全量迁移。发现页不能用原朋友圈改名代替，公开主页不能用原本人资料页直接代替。

区分两条验收线：

| 验收线 | 数据 | 证明的内容 |
| --- | --- | --- |
| 视觉与交互 | 固定设计样例 | 九页布局、样式、内容位置、控件状态与导航符合主稿 |
| 真实业务 | 现有后端和测试账号 | 消息、好友、群组、上传等功能真实完成 |

公开 AI、推荐、共同体验状态同步、私人 Agent、活动协作和跨用户时间协调需要相应服务契约。可先完成前端与演示流程，不能把模拟响应宣布为真实上线。

不包含 Java、数据库、网关配置修改。相关缺口列为依赖；本次也不包含生产部署、自动更新服务、完整多人音视频基础设施。

## 2. 现状与优先修复项

实际前端使用 Vue 3.5、TypeScript 5.9、Vite 7、Pinia 3、Vue Router 4、Axios、Tailwind CSS 3。当前 package.json 没有 Element Plus 或 Naive UI，规划以实际代码为准。

以下路径相对前端工程目录。

| 文件 | 检查结果 | 处理方式 |
| --- | --- | --- |
| `src/App.vue` | 承担连接、登录校验、通知、全局弹窗和外壳 | 连接生命周期迁入 bootstrap，保留全局 UI |
| `src/components/auth/LoginForm.vue` | 登录后主动连接 WS，App 也连接 | 唯一启动入口管理连接 |
| `src/services/WebSocketService.ts` | WS 导入 Chat Store，Store 又导入 WS | 传输层只发事件，业务层订阅 |
| 同上 | 缺少后端已有的 ERROR=5、ACK=6 分发 | 第一优先级补齐 |
| 同上 | 未连接时 send 只警告，调用者无法知道发送失败 | 返回类型化结果或抛出明确错误 |
| 同上 | 固定 5 秒重连，缺少心跳超时和连接代次隔离 | 退避、超时、手动断开标记和旧事件隔离 |
| `src/stores/chatStore.ts` | 会话、消息、ACK、联系人、群管理和 UI 状态混在一起 | 拆 Store 与业务服务 |
| 同上 | 房间 ID 被 Number 转换 | ID 全链路字符串化 |
| 同上 | 历史失败被置为 hasMore=false | 保留游标，错误可重试 |
| 同上 | 历史直接拼接，存在按内容匹配临时消息的处理 | 统一实体表与 ID 索引合并 |
| `src/components/chat/ChatBox.vue` | 编辑器、上传、滚动、通话、内容渲染集中 | 拆 Timeline、Composer、Attachment、InfoPanel |
| 同上 | 失败图标缺少完整重试动作 | Outbox + retry 闭环 |
| `src/services/chatService.ts` | 前端 FILE=4，后端 FILE=6 | 统一 wire 映射并兼容旧数据 |
| 同上 | 前端语音/视频通话类型 5/6 与后端内容类型冲突 | 通话信令、通话记录、消息类型分开 |
| 同上 | 调用 `/devSphere/chat/read`，本地 ChatController 未见映射 | 列为接口缺口，不伪造成功 |
| `src/components/chat/ChatDetailModal.vue` | 搜索仍为占位提示 | 搜索结果、错误、定位入口 |
| `src/components/chat/CreateGroupModal.vue` | 用户 ID 字符串/数字混用，建群响应假定 roomId | 使用字符串；适配实际 RoomVo.id |
| `src/stores/notificationStore.ts` | SSE 重连定时器没有集中销毁 | 服务集中启停，Store 仅保留状态 |
| `src/utils/config.ts` | HTTP、WS、SSE 依赖 Vite 相对代理 | 桌面实际服务地址与平台配置 |
| `src/utils/image.ts` | 图片依赖 /poap、/api/oss 代理 | 桌面媒体适配；保留已有本地 OSS 修复 |
| `src/router/index.ts` | 官网、面试、聊天混合，Web History | 原路由不接入桌面；独立桌面路由仅包含九图及必要支撑页 |
| `src/views/ProfileView.vue` | 本人资料页，紫色封面，与公开主页不同 | 本人设置与访客公开主页分离 |

额外发现：

- 后端历史查询会更新该会话已读，不能后台遍历所有房间历史补消息，否则改变未读。
- 本地撤回方法更新数据库，但未见其广播撤回事件；本机效果与跨客户端实时效果分别验收。
- 后端已有刷新 Token 入口，前端尚未形成完整刷新生命周期。
- 现有音视频原先只使用公共 STUN，不能由此推断任意网络均可通话。2026-12-11 已接入 coturn：前端启动通话前调用 `GET /im/v1/calls/ice-servers` 获取 STUN + 临时 TURN 凭证并缓存，未配置 turn-secret 时自动降级为仅 STUN。

上述为静态源码检查，尚未通过运行服务验证。

## 3. 设计基线与还原规则

以展示页当前引用版本为准，忽略同目录历史图。九张主稿均为 3840×2160 PNG。

| 编号 | 主稿 | 页面结构 |
| --- | --- | --- |
| 01 | [IM v5](output/design-showcase/final-20261123/01-im-chat-4k.png) | 窄图标导航、会话列表、中央消息、右侧群信息 |
| 02 | [发现星图 v9](output/design-showcase/final-20261123/02-social-discovery-starmap-v9-4k.png) | 宽导航、意图筛选、星图、人物详情、底部活动 |
| 03 | [公开主页 v7](output/design-showcase/final-20261123/03-personal-profile-v7-4k.png) | 人物身份区、故事区、照片和声音 |
| 04 | [公开接待 v7](output/design-showcase/final-20261123/04-ai-host-v7-4k.png) | 对象信息栏、AI 对话、来源和真人联系入口 |
| 05 | [共同体验 v6](output/design-showcase/final-20261123/04-shared-experience-4k.png) | 分步体验、双照片故事、右侧聊天 |
| 06 | [Agent v13](output/design-showcase/final-20261123/06-agent-workbench-polish-v13-4k.png) | 全局导航、会话栏、私人对话、右侧草案 |
| 07 | [活动空间 v10](output/design-showcase/final-20261123/07-activity-workspace-v10-4k.png) | 全局导航、活动子导航、五列表格和工具栏 |
| 08 | [活动详情 v10](output/design-showcase/final-20261123/08-activity-detail-v10-4k.png) | 子导航、活动属性和正文、右侧讨论 |
| 09 | [时间协调 v14](output/design-showcase/final-20261123/09-agent-scheduling-v14-4k.png) | 四栏工作台、右侧候选时间和邀请预览 |

### 3.1 设计自身差异

当前主稿存在 Logo、导航宽度、“我的分身/我的 Agent”文案、第 06/09 页分栏比例差异。默认逐页还原，用共享组件变体承载差异：

```ts
type ShellVariant =
  | 'im-v5'
  | 'discovery-v9'
  | 'profile-v7'
  | 'host-v7'
  | 'experience-v6'
  | 'agent-v13'
  | 'activity-v10'
  | 'schedule-v14'
```

变体控制布局、文案、Logo，不复制业务逻辑。统一品牌或导航属于后续独立设计变更，不在还原时自行改版。

### 3.2 尺寸、样式和素材

- 主要校准：1920×1080 CSS 像素，DPR=2 输出 3840×2160 截图。
- 适配验收：1600×900、1440×900、1280×800，Windows 125%/150% 缩放。
- 小窗口先收起辅助面板，再处理次级导航，不整体缩放页面。
- 消息、会话、草案、讨论分别滚动，底部输入与操作固定在各自区域。
- 白、冷灰、浅蓝为主；动作蓝以设计说明中的 #367BE8 为校准起点。
- 字号、间距、栏宽、颜色需量测，不把目视估计当最终 token。
- 固定字体与截图环境，提供明确的中文字体回退。
- 需要独立整理 Logo、图标、人物照片、故事照片、活动封面、音频；当前只有整张 PNG，不是完整素材包。
- 不把含文字、按钮的 UI 区域裁成图片替代组件；音频播放必须有真实音频。
- 登录、联系人、通知、设置无指定主稿，沿用同一设计系统，独立验收。

## 4. 架构与依赖

不切换框架，不在第一阶段引入 monorepo。

在现有前端工程内设置独立的桌面入口、根组件与路由。原 main.ts、App.vue、router/index.ts 不作为桌面启动链；它们仅供分析现有逻辑。避免为兼容无关业务引入 legacy 路由层。IM 内部复用或拆分以九图需求为限。

```text
Electron 主进程
  ├─ 窗口 / 托盘 / 通知 / 文件与下载
  ├─ 凭证 / 登录 / 刷新
  └─ HTTP / WS / SSE 传输
              │ 受限、类型化 IPC
           preload
              │
Vue renderer
  ├─ 页面 / Pinia 业务状态
  ├─ 消息状态机 / 去重 / Outbox / 同步
  ├─ 账号隔离缓存
  └─ PlatformAdapter
       ├─ ElectronAdapter
       ├─ WebAdapter
       └─ FixtureAdapter
```

桌面网络放主进程，避免依赖 Vite 代理，Token 不交给 renderer，后台心跳不依赖页面前台状态，大文件上传下载流式处理。主进程不导入 Pinia，不管理页面选择、排序、滚动；业务逻辑保留在 renderer。

| 依赖 | 用途 |
| --- | --- |
| electron、electron-vite | 桌面开发与三端构建 |
| electron-builder | Windows NSIS 安装包 |
| ws | 主进程 WS |
| eventsource-parser | 主进程 SSE 流解析 |
| zod | IPC 与响应边界校验 |
| json-bigint 及类型声明 | 原始 JSON 大整数解析 |
| dexie | IndexedDB 缓存与升级 |
| @tanstack/vue-virtual | 动态高度消息虚拟列表 |
| shiki、dompurify | 代码高亮与受控富文本清理 |
| vitest、@vue/test-utils | 状态、协议、关键组件测试 |
| @playwright/test | Web/Electron 端到端与视觉验收 |

实施时选择兼容的稳定版本并提交 lockfile；Node 使用所选 Vite/electron-vite 支持的 LTS，更新当前 Node 16 文档。暂不引入 SQLite 原生模块、自动更新服务和全功能富文本编辑器。

## 5. 核心类型与协议规范

### 5.1 ID、时间和消息

所有用户、房间、消息、通知、活动、Agent 会话 ID 都是字符串。JSON 在原始文本解析阶段保护大整数，不能 JSON.parse 后再补救。安全范围内旧数字可转字符串，不安全数字应报契约错误。cursor 为不透明字符串。

```ts
type UserId = string
type RoomId = string
type MessageId = string
type ClientMessageId = string

type MessageState =
  | 'queued' | 'sending' | 'accepted'
  | 'sent' | 'failed' | 'unknown'

type MessageContent =
  | { kind: 'text'; text: string }
  | { kind: 'code'; code: string; language?: string }
  | { kind: 'image'; url: string; width?: number; height?: number }
  | { kind: 'file'; url: string; name: string; size?: number; mime?: string }
  | { kind: 'recalled'; text: string }
  | { kind: 'call-record'; summary: string; callId?: string }
  | { kind: 'unsupported'; rawType: number; summary: string }

interface Message {
  localKey: string // ACK、最终消息到达时也不变，作为 Vue key
  clientMessageId?: ClientMessageId
  serverId?: MessageId
  roomId: RoomId
  senderId: UserId
  content: MessageContent
  state: MessageState
  createdAt: number
  serverTime?: number
  error?: { code: string; message: string; retryable: boolean }
}
```

时间统一存毫秒，展示层处理时区。消息内容不能用于去重，数组索引不能用作 key。

### 5.2 WS 外层类型

| 类型 | 值 | 动作 |
| --- | --- | --- |
| LOGIN | 1 | 按实际登录协议处理 |
| CHAT | 2 | 最终消息合并 |
| AUTHORIZE | 3 | 鉴权结果 |
| HEARTBEAT | 4 | 更新存活状态 |
| ERROR | 5 | 按 tempId 标记错误 |
| ACK | 6 | 标记服务器已接收 |
| RTC_SIGNAL | 10 | 分发通话信令 |
| AI_INTERVIEW | 11 | 原后端枚举信息；桌面不订阅、不实现面试入口，未知事件安全忽略 |

### 5.3 内容类型

| 后端类型 | 值 | 语义 |
| --- | --- | --- |
| TEXT | 1 | 文本/代码围栏 |
| RECALL | 2 | 撤回占位 |
| IMAGE | 3 | 图片 |
| VOICE | 4 | 语音内容 |
| VIDEO | 5 | 视频内容 |
| FILE | 6 | 文件 |
| GROUP_CALL_INVITE | 7 | 群通话邀请 |

外层 WS 类型、房间类型、消息内容类型必须分开。当前聊天请求仍使用：

```ts
const request = {
  type: 2,
  userId: targetId,
  data: JSON.stringify({
    type: roomType, // 群聊 1，私聊 2
    content: encodedContent,
    tempId: clientMessageId,
    messageType: wireType
  })
}
```

私聊 targetId 为对方用户，群聊为房间 ID。ACK.serverMsgId 不能假定为最终数据库消息 ID。ACK 仅代表写入队列，不代表接收方收到或已读。入站 data 的对象/字符串形式统一在协议层归一化。

代码第一阶段用 TEXT 的 Markdown 代码围栏传输，不新增后端类型。文件支持旧纯 URL 与新版本化 JSON 字符串：

```ts
interface FileMessagePayloadV1 {
  v: 1
  kind: 'file'
  url: string
  name: string
  size: number
  mime?: string
}
```

图片同样可携带宽高。新编码必须与旧客户端验证兼容；历史错误类型仅在有明确内容结构时识别，不能只靠 URL 后缀猜测。

### 5.4 IPC 与平台接口

```ts
interface DesktopBridge {
  window: {
    minimize(): Promise<void>
    toggleMaximize(): Promise<void>
    close(): Promise<void>
    onState(listener: (state: WindowState) => void): () => void
  }
  session: {
    restore(): Promise<SessionSnapshot>
    login(input: LoginInput): Promise<SessionSnapshot>
    logout(): Promise<void>
    onChanged(listener: (state: SessionSnapshot) => void): () => void
  }
  api: {
    invoke<K extends ApiOperation>(
      operation: K, input: ApiInput<K>
    ): Promise<ApiOutput<K>>
  }
  realtime: {
    start(): Promise<void>
    stop(): Promise<void>
    sendChat(input: SendChatInput): Promise<void>
    sendRtc(input: RtcSignalInput): Promise<void>
    onEvent(listener: (event: RealtimeEvent) => void): () => void
  }
  files: {
    choose(input: FileChooseOptions): Promise<SelectedFile[]>
    stage(input: StagedFileInput): Promise<SelectedFile>
    upload(fileToken: string): Promise<UploadedFile>
    download(input: DownloadInput): Promise<DownloadTask>
    cancel(taskId: string): Promise<void>
    onProgress(listener: (event: FileProgress) => void): () => void
  }
  preferences: {
    get(): Promise<Preferences>
    update(patch: PreferencesPatch): Promise<Preferences>
  }
}
```

该示例中的输入输出类型在 shared/contracts.ts 完整定义，不是可直接编译的单文件实现。

- SessionSnapshot 返回用户和状态，不返回 Token。
- operation 为预定义业务名，如 rooms.list、messages.history，由主进程映射方法和路径。
- SelectedFile 返回令牌、名称、大小、类型，不返回真实路径。
- 所有订阅返回取消函数；不向 renderer 传 IPC event。
- 粘贴、拖入、选择文件统一暂存；大文件分块暂存或系统选择后流式处理，不整文件 base64。
- 下载校验来源并经过保存对话框或既定下载目录。
- 原生通知、外链打开按同一规则增加具名方法，禁止通用 IPC、任意 URL 请求、任意文件读写或 shell 执行。

## 6. 工程与 Electron 逐文件清单

以下所有计划文件路径相对 `D:/GitHub/devSphere/dev-sphere-frontend-main/`。每行描述一个新增、修改或迁移文件；新增文件不代表当前已经存在。构建产物由工具生成，不手写。

### 6.1 配置文件

| 文件 | 动作与写法 |
| --- | --- |
| `package.json` | 增加桌面开发、九页预览、构建、打包、测试、类型检查；设置主进程产物入口；原有命令保留不代表迁移原平台 |
| `package-lock.json` | 安装时生成，锁定兼容依赖 |
| `electron.vite.config.ts` | main/preload/renderer 三入口；main 依赖外置；沙箱 preload 输出 CJS；renderer 以 desktop.html 为入口，仅构建桌面依赖图 |
| `electron-builder.yml` | appId、产品名、图标、NSIS、安装目录、产物白名单，排除原平台无关业务产物、源码、日志、测试 |
| `vite.desktop.config.ts` | 九页浏览器预览与视觉测试配置；入口 desktop.html，独立输出目录；仅开发预览需要的代理与 SSL |
| `vite.config.ts` | 原平台配置留存，不为迁移无关页面而改造；桌面使用独立配置 |
| `tsconfig.json` | 原平台引用配置留存；桌面命令使用独立类型检查入口 |
| `tsconfig.desktop.json` | 新增桌面类型检查引用入口，引用 renderer 和 electron 配置 |
| `tsconfig.desktop.renderer.json` | 纳入 main.desktop.ts、桌面声明和测试所需类型，通过依赖图检查桌面组件与 shared；不把无关页面纳入任务 |
| `tsconfig.app.json` | 原平台配置留存，不为无关页面修复类型错误 |
| `tsconfig.node.json` | 纳入构建和测试配置 |
| `tsconfig.electron.json` | 检查 main/preload，独立构建信息文件 |
| `.env.example` | 非敏感开发服务地址示例，不放 Token |
| `.gitignore` | 忽略安装包、输出、截图差异、本地运行数据 |
| `desktop.html` | 新增桌面 HTML：zh-CN、DevSphere 标题、品牌图标、CSP，加载 src/main.desktop.ts |
| `index.html` | 原平台 HTML 留存，不作为桌面入口 |
| `README.md` | 增补即时通讯桌面端与九页预览的启动、服务地址、打包、验证说明 |
| `resources/icon.ico` | 多尺寸 Windows 品牌图标 |
| `resources/tray.ico` | 深浅任务栏均可识别的托盘图标 |
| `resources/runtime.defaults.json` | 非敏感 HTTP/WS/媒体默认地址和允许来源，不固化当前内网 IP |

### 6.2 主进程和 preload

| 文件 | 具体写法 |
| --- | --- |
| `electron/main/index.ts` | 注册协议、单实例锁、配置、服务、窗口；统一退出、异常、二次启动唤起 |
| `electron/main/window.ts` | BrowserWindow 创建与恢复；开发加载 Vite，生产加载应用协议；窗口状态事件 |
| `electron/main/protocol.ts` | app:// 本地资源与受控媒体；路径限制在产物/缓存内，拒绝目录穿越和任意 URL 转发 |
| `electron/main/ipc.ts` | 白名单 operation，校验 sender、主 frame、输入；标准错误；退出注销 |
| `electron/main/network.ts` | HTTP/WS/SSE、真实地址、大整数、超时取消、鉴权注入、事件转发、连接状态 |
| `electron/main/session.ts` | 登录、资料、恢复、刷新单飞锁、注销；失败通知 renderer，不 reload |
| `electron/main/storage.ts` | userData 中保存偏好和窗口；safeStorage 凭证；原子写入；不可用则仅本次登录 |
| `electron/main/files.ts` | 选择/暂存令牌/上传下载/取消进度/临时文件清理；流式处理，不允许任意路径读取 |
| `electron/main/tray.ts` | 显示、未读、退出；托盘成功后才允许关闭到托盘；真退出停止连接 |
| `electron/main/notifications.ts` | 原生通知、去重、点击到会话、免打扰、当前活跃会话抑制、隐藏预览 |
| `electron/main/security.ts` | 外链和导航、权限来源、麦克风/摄像头的操作触发授权 |
| `electron/main/logger.ts` | 连接、重试、错误、任务日志，屏蔽凭证和默认消息正文 |
| `electron/preload/index.ts` | contextBridge 暴露 DesktopBridge，不暴露 ipcRenderer，不持有业务 Store |

窗口示例：

```ts
const win = new BrowserWindow({
  width: 1440, height: 900,
  minWidth: 1280, minHeight: 800,
  frame: false, show: false,
  webPreferences: {
    preload: preloadPath,
    nodeIntegration: false,
    contextIsolation: true,
    sandbox: true,
    webSecurity: true
  }
})
```

标题栏实现拖动、双击最大化、最小化/还原/关闭；按钮区域 no-drag。协议 scheme 在 app ready 前注册特权；开发 CSP 与生产分开，不通过关闭 webSecurity 解决跨域。

## 7. 平台、契约与启动逐文件清单

| 文件 | 具体写法 |
| --- | --- |
| `shared/contracts.ts` | Bridge、IPC 输入输出、窗口、会话、文件任务、错误；无 Vue/Node 实现依赖 |
| `shared/operations.ts` | 业务 operation、方法、路径、参数、响应；验证码二进制/JSON/上传分别处理 |
| `shared/protocol.ts` | WS/内容枚举、ACK/ERROR/RTC 结构和校验器 |
| `shared/codec.ts` | 大整数 JSON、ID、时间、消息版本编码和旧格式解码 |
| `src/platform/index.ts` | 选择 Desktop/Web/Fixture，输出单一实例 |
| `src/platform/desktop.ts` | 调 bridge 和订阅清理，不含 Token |
| `src/platform/web.ts` | Axios/WS/SSE 实现同一契约，保留开发代理，封装浏览器凭证策略 |
| `src/platform/fixture.ts` | 固定数据和成功/失败/断线场景，仅开发验收启用 |
| `src/types/desktop.d.ts` | window.devSphere 类型，Web 可不存在 |
| `src/app/bootstrap.ts` | 初始化、恢复会话、创建服务、绑定事件，返回 dispose |
| `src/app/providers.ts` | 注入 Platform/API/Realtime/DB/IM，支持测试替换 |
| `src/main.desktop.ts` | 新增桌面启动入口，创建 Vue/Pinia/桌面 Router，注入 provider，处理启动错误；不导入原 main.ts |
| `src/App.desktop.vue` | 新增桌面根组件：RouterView、全局 Dialog/Toast/图片和图稿所需通话浮层，不加载原平台 Header |
| `src/vite-env.d.ts` | 环境变量声明 |
| `src/utils/config.ts` | 平台配置兼容入口，不从 location.host 构造桌面 WS |
| `src/utils/request.ts` | 原平台留存；桌面服务走 Platform operation，不为无关旧业务改造请求链；IM 迁移逐个替换依赖 |
| `src/utils/image.ts` | 桌面媒体协议/Web 代理适配，保留现有本地 OSS 修复 |

启动：配置 → 平台 → 会话恢复 → 登录或主页面 → 账号缓存 → 会话/通知快照 → 唯一 WS/SSE → 增量合并。

退出/失效/换号：停止连接；取消心跳、重连、ACK、请求、上传；清内存；关闭账号 DB；用 session generation 使旧回调失效；回登录并保存允许恢复的目标路径。

## 8. 外壳、路由和视觉基础逐文件清单

| 文件 | 具体写法 |
| --- | --- |
| `src/router/index.ts` | 原平台路由留存，不被桌面入口导入，无关业务不迁移 |
| `src/router/desktop.ts` | 新建桌面 Router，Hash History，守卫等待 restore；仅九页、登录、联系人、通知、设置，meta 配 shell 变体/权限 |
| `src/layouts/MainLayout.vue` | 标题栏、全局导航、内容、连接状态，不含聊天业务 |
| `src/layouts/AgentLayout.vue` | 四栏插槽与 v13/v14 布局参数 |
| `src/layouts/ActivityLayout.vue` | 活动子导航与主内容，列表/详情共用 |
| `src/components/shell/TitleBar.vue` | 品牌、上下文标题、窗口控制 |
| `src/components/shell/ShellNav.vue` | 导航、选中态、未读、variant |
| `src/components/shell/ConnectionBanner.vue` | 连接/离线/重连/同步失败及重试 |
| `src/styles/desktop.css` | 新增桌面样式入口，导入 token/base，不引入原页面渐变和卡片统一上浮；由 main.desktop.ts 加载 |
| `src/style.css` | 原平台样式留存，不为桌面视觉重写 |
| `src/styles/tokens.css` | 颜色、字体、间距、圆角、描边、层级、变体栏宽 |
| `src/styles/base.css` | box-sizing、高度、输入、焦点、滚动、禁用、reduced-motion |
| `tailwind.config.js` | 如需扩展，仅添加桌面 token 和扫描范围；不为无关旧页建立兼容改造任务 |
| `src/components/ui/AppButton.vue` | variant/size/loading/disabled、图标和文字 |
| `src/components/ui/AppAvatar.vue` | 图片、缩写兜底、状态，加载失败稳定占位 |
| `src/components/ui/AppDialog.vue` | 标题/正文/底部，焦点锁定、Esc、返回焦点 |
| `src/components/ui/AppMenu.vue` | 下拉/右键，键盘、外部关闭、视口避让 |
| `src/components/ui/AppTabs.vue` | modelValue、计数、禁用、键盘 |
| `src/components/ui/AppState.vue` | loading/empty/error 与 retry |
| `src/components/ui/AppToast.vue` | 去重非阻塞反馈，不替代关键确认 |
| `src/components/ui/AppIcon.vue` | 统一名称、大小、线宽 |
| `src/stores/uiStore.ts` | 全局 UI 显隐，不存业务实体 |
| `src/stores/settingsStore.ts` | 发送键、预览、免打扰、关闭行为、下载偏好 |
| `src/assets/design-manifest.ts` | 页面素材、裁切、来源、演示用途映射 |
| `public/design-assets/manifest.json` | 实际素材清单、尺寸、对应页面，缺失项可追踪 |

路由：

| 路由 | 用途 |
| --- | --- |
| `/login` | 登录 |
| `/chat/:roomId?` | 消息 |
| `/contacts` | 联系人 |
| `/notifications` | 申请和系统通知 |
| `/discover` | 发现 |
| `/people/:userId` | 公开主页 |
| `/people/:userId/host` | 公开 AI 接待 |
| `/experiences/:experienceId` | 共同体验 |
| `/agent/:threadId?` | 私人 Agent/草案 |
| `/activities` | 活动空间 |
| `/activities/:activityId` | 详情 |
| `/agent/:threadId/schedule/:activityId` | 时间协调 |
| `/settings/:section?` | 本人设置 |

## 9. IM 领域与 Store 逐文件清单

### 9.1 领域和持久化

| 文件 | 具体写法 |
| --- | --- |
| `src/features/im/types.ts` | Conversation/Message/HistoryPage/OutboxItem/Draft/SearchResult，ID 全为字符串 |
| `src/features/im/mappers.ts` | DTO→领域，旧附件/通话兼容，未知类型保留诊断信息 |
| `src/features/im/messageReducer.ts` | 纯函数：本地发送、ACK、最终消息、ERROR、超时、撤回、历史合并 |
| `src/features/im/chatClient.ts` | send/retry/recall/loadHistory/search 业务入口，协调 API/Store/Outbox |
| `src/features/im/outbox.ts` | 持久化待发、相同客户端 ID 重试、并发、恢复、取消 |
| `src/features/im/sync.ts` | 快照、重连、去重；规避历史接口已读副作用，暴露同步不完整状态 |
| `src/features/im/readTracker.ts` | 焦点/可见/房间/阅读范围判断，区分本地与服务端确认 |
| `src/features/im/useMessageScroll.ts` | 底部吸附、历史锚点、图片/代码高度测量、新消息、切房间位置 |
| `src/features/im/useComposer.ts` | 文本、IME、附件、草稿、快捷键、代码；入队成功才清对应输入 |
| `src/db/index.ts` | 环境+服务来源+账号隔离 DB，升级/关闭，测试独立 |
| `src/db/repositories.ts` | 消息/偏好/草稿/Outbox CRUD；不缓存凭证和无界大文件 |

### 9.2 Store

| 文件 | 具体写法 |
| --- | --- |
| `src/stores/sessionStore.ts` | session 状态、用户、错误；restore/login/logout/updateProfile，无桌面 Token |
| `src/stores/conversationStore.ts` | 实体、排序、活跃房间、未读、置顶、免打扰、草稿摘要 |
| `src/stores/messageStore.ts` | localKey 实体表、房间 key 列表、serverId/clientId 索引；reducer 更新 |
| `src/stores/contactStore.ts` | 分组、搜索、备注、删除、申请处理后的刷新 |
| `src/stores/groupStore.ts` | 详情/成员/改名/邀请/踢人/退出，不放弹窗显隐 |
| `src/stores/notificationStore.ts` | 列表、未读、申请处理，移出 EventSource |
| `src/stores/userStore.ts` | 原逻辑作为资料字段参考；桌面使用 sessionStore，不为原平台全量迁移此 Store |
| `src/stores/chatStore.ts` | 原 IM 逻辑作为迁移来源；桌面消费者使用拆分后的 Store，未迁入的原业务保持原状；不要求删除仍有原平台消费者的文件 |

置顶、免打扰、草稿首期按本机账号保存，明确同步范围；跨设备需要服务契约。

### 9.3 服务迁移

| 文件 | 具体写法 |
| --- | --- |
| `src/services/chatService.ts` | 保留 HTTP 能力，内部调 operation；修 ID、枚举、建群返回类型 |
| `src/services/WebSocketService.ts` | 无 Pinia 依赖的 Realtime 门面，平台委托、事件和 dispose |
| `src/services/noticeService.ts` | 通知与申请 operation，统一 SSE 事件入口 |
| `src/services/ossService.ts` | 进度/取消/结果标准化，清理注释中的重复片段 |
| `src/services/authService.ts` | 会话快照、刷新流程、登录注册错误，桌面组件不操作凭证 |
| `src/services/userService.ts` | 保留当前 PUT /auth/user 修复；集中字段映射，保存后刷新用户 |
| `src/services/WebRTCService.ts` | 事件化 RTC，移除旧 Store 直连，释放媒体轨道/PC/订阅 |
| `src/stores/callStore.ts` | 复用图稿通话入口需要的权限、呼叫中、接通、拒绝、超时、结束状态，不扩展完整群视频产品 |

## 10. 聊天与联系人 UI 逐文件清单

| 文件 | 具体写法 |
| --- | --- |
| `src/views/ChatView.vue` | 组装列表/ChatBox/信息面板，路由驱动选房，不处理原始 WS |
| `src/components/chat/ChatList.vue` | 搜索、全部/未读、待回复、分页、右键菜单 |
| `src/components/chat/ConversationItem.vue` | 单会话 props，select/contextmenu，摘要/未读/时间/草稿 |
| `src/components/chat/ChatBox.vue` | 组合 Header/TopicBanner/Timeline/Composer，协调搜索与详情 |
| `src/components/chat/ChatHeader.vue` | 名称/人数/搜索/通话/更多，仅发动作事件 |
| `src/components/chat/ChatTopicBanner.vue` | 顶部主题与摘要入口；无 AI 时真实主题或明确演示 |
| `src/components/chat/MessageTimeline.vue` | 虚拟列表、时间分隔、分页/错误、新消息，稳定 key |
| `src/components/chat/MessageItem.vue` | 头像/方向/发送人/状态/重试/菜单 |
| `src/components/chat/MessageContent.vue` | 判别联合渲染各类内容，禁执行消息 HTML |
| `src/components/chat/CodeMessage.vue` | 语言/复制/高亮/折叠/AI 入口，无服务不伪造分析 |
| `src/components/chat/MessageComposer.vue` | 文本/表情/附件/图片/代码/发送，普通和紧凑变体 |
| `src/components/chat/AttachmentQueue.vue` | 暂存/上传/失败/取消/移除，成功才可发 |
| `src/components/chat/ChatInfoPanel.vue` | 概览/成员/文件 Tab，群和私聊变体，AI 与普通资料分开 |
| `src/components/chat/HistorySearchPanel.vue` | 关键词/结果/错误/定位，标明接口加载范围限制 |
| `src/components/chat/AddFriendModal.vue` | 搜索/申请/重复/错误，公共 Dialog |
| `src/components/chat/CreateGroupModal.vue` | 字符串选人、去重、不重复本人、用 RoomVo.id 跳转 |
| `src/components/chat/ContactList.vue` | 分组/搜索，点击明确路由跳转，修复未处理切聊天事件 |
| `src/components/chat/GroupDetailModal.vue` | 管理弹窗：改名/成员/退出，日常信息放侧栏，只挂一次 |
| `src/components/chat/ChatDetailModal.vue` | 私聊管理、真实搜索、清空删除后同步 Store |
| `src/components/chat/Sidebar.vue` | 临时委托 ShellNav，消费者迁完删除 |
| `src/components/ImageViewer.vue` | 缩放/切换/保存/Esc/焦点，媒体适配 |
| `src/views/ContactsView.vue` | 联系人、资料、申请入口 |
| `src/views/NotificationsView.vue` | 申请/系统通知、同意拒绝/已读/关联刷新 |
| `src/views/SettingsView.vue` | 本人资料/通知/发送/下载/关闭行为，与公开主页分开 |
| `src/views/AuthView.vue` | 桌面登录，表单、连接失败与重试 |
| `src/components/auth/LoginForm.vue` | 只提交和验证码，移除本地 Token 与主动 WS |
| `src/components/auth/RegisterForm.vue` | 真实注册契约，不伪造邮箱手机号绕过校验 |
| `src/components/profile/EditProfileModal.vue` | session 更新资料，不调用 login 刷资料 |
| `src/components/NotificationDropdown.vue` | 原下拉保留；桌面直接使用 NotificationsView，不迁入原 Header 下拉 |
| `src/components/AuthModal.vue` | 原弹窗保留；桌面使用 AuthView，不迁入官网弹窗流程 |
| `src/api/captcha.ts` | 区分图片/拼图契约，桌面受控二进制加载 |

### 10.1 消息可靠性

```text
queued → sending → accepted → sent
             ↘ failed
网络结果不确定 → unknown → 最终消息合并为 sent
```

- 每条新消息生成一次 crypto.randomUUID，重试保留 clientMessageId。
- ACK→accepted，最终消息→sent，迟到 ACK 不得降级已 sent 消息。
- 实时重复、历史重叠、最终消息先到、迟到 ERROR 均由 reducer 明确处理。
- ACK 超时与服务端明确拒绝分开；已 accepted 不持续自动重发。
- 后端虽有 tempId 幂等处理，仍需验证并发和约束，不承诺前端能保证 exactly-once。
- 历史独立 cursor/loading/error，失败不改 hasMore；同游标单请求；旧房间请求隔离。
- 上拉保持首个可见消息锚点，图片和代码展开重新测量，不强拉读旧消息的用户到底部。
- Enter/Shift+Enter 可配置；IME/isComposing 期间不发送。
- 粘贴去外来 HTML，附件有取消和重试，草稿按账号/服务/房间隔离。
- 活跃会话不等于已读；结合前台、可见、阅读范围；无协议不显示对方已读。

### 10.2 优先级

| 优先级 | 功能 | 完成定义 |
| --- | --- | --- |
| P0 | 会话/联系人/申请/建群 | 查询、切换、提交、失败、刷新闭环 |
| P0 | 文本/历史/未读 | 收发、ACK/ERROR、去重、分页、重连可解释 |
| P0 | 图片/文件 | 选择、粘贴、上传、取消、预览、下载闭环 |
| P0 | 桌面 | 窗口、登录恢复、托盘、通知、退出清理 |
| P1 | 代码/搜索/撤回 | 协议兼容，跨端限制明确 |
| P1 | 置顶/免打扰/草稿 | 本机持久化，明确同步范围 |
| P1 | 图稿通话入口 | 第 01 图已有入口的必要权限、呼叫、取消、挂断；不扩展全量群视频界面 |
| 后续 | 送达/已读回执/输入中/结构化引用转发 | 服务契约明确后接，不只加前端枚举 |

TURN 已落地（coturn，配置与端口矩阵见 `docs/im/call-backend-design.md` §12）；SFU 与 4 人以上群视频仍属外部服务条件，后续独立验证。

## 11. 发现、主页、公开接待和体验逐文件清单

| 文件 | 具体写法 |
| --- | --- |
| `src/features/social/types.ts` | 偏好/人物/公开资料/故事/AI 引用/体验，私人数据不混入 |
| `src/services/socialService.ts` | 发现/资料/认识/公开 AI/体验契约；缺服务返回 unsupported，Fixture 独立 |
| `src/stores/socialStore.ts` | 筛选/候选/选中/资料；星图和列表同数据 |
| `src/stores/experienceStore.ts` | 加入、阶段、照片、准备；服务端权威，不能单方推进双方状态 |
| `src/views/DiscoveryView.vue` | 第 02 页筛选/星图/人物/底部活动组装 |
| `src/components/social/DiscoveryFilters.vue` | 意图/计划/城市/时间/偏好，受控输入 |
| `src/components/social/PeopleStarMap.vue` | SVG viewBox、确定坐标、选中/缩放/重置/键盘；非地图非评分 |
| `src/components/social/PersonPreview.vue` | 照片/身份/兴趣/推荐理由/主页和体验入口 |
| `src/views/PublicProfileView.vue` | 第 03 页双栏，按 userId，自己资料有管理入口 |
| `src/components/social/ProfileIdentity.vue` | 人物/简介/兴趣/音频/认识/AI 入口 |
| `src/components/social/ProfileStories.vue` | 故事/问答/兴趣 Tab、照片、来源、更多 |
| `src/views/PublicHostView.vue` | 第 04 页对象栏+AI 对话，与真人 IM 分离 |
| `src/components/social/HostConversation.vue` | 流式回答/停止/错误/重试/来源/建议话题 |
| `src/views/ExperienceView.vue` | 第 05 页阶段/故事/双方状态/紧凑聊天；离开取消任务订阅 |
| `src/components/social/ExperienceStage.vue` | 选照片/讲故事/聊彼此，依据双方状态启用动作 |

路径：发现→人物→主页→公开接待；联系本人→好友权限/真人会话；共同体验须双方加入。结束后继续私聊须真实 roomId 和权限。复用 IM 渲染和输入，不能通过聊天文本本地猜测体验阶段。

公开 AI 仅使用授权公开资料，不读取私人 Agent 记忆、日历或草稿。少量星图节点用 SVG 足够，不引入力导向/WebGL，固定样例坐标保证视觉稳定。

## 12. 私人 Agent、活动和时间协调逐文件清单

| 文件 | 具体写法 |
| --- | --- |
| `src/features/agent/types.ts` | 私人会话/草案版本/结构化建议/授权/协调，与公开 AI 权限分离 |
| `src/features/activity/types.ts` | 活动/参与者/状态/字段/附件/讨论/候选/邀请 |
| `src/services/agentService.ts` | 会话/草案/版本/协调/取消/授权契约；副作用有任务和结果标识 |
| `src/services/activityService.ts` | CRUD/字段/视图/讨论/附件/邀请；无服务不返回伪成功 |
| `src/stores/agentStore.ts` | 会话、回复、草案、版本、保存、协调，取消与请求隔离 |
| `src/stores/activityStore.ts` | 实体/过滤/视图/字段/详情/讨论，同一数据源 |
| `src/views/AgentWorkbenchView.vue` | 第 06 页，AgentLayout 四栏 |
| `src/components/agent/AgentSidebar.vue` | 新对话/最近/草案/待确认/偏好/授权，计数真实 |
| `src/components/agent/AgentConversation.vue` | 气泡/结果行/复制重试/上下文输入，不重复右侧大表格 |
| `src/components/agent/DraftPanel.vue` | 属性/正文/版本/撤销/保存/创建，固定底部动作 |
| `src/components/agent/SchedulingPanel.vue` | 第 09 页属性/候选/反馈来源/选择/邀请预览 |
| `src/components/agent/InvitationPreviewDialog.vue` | 收件人/时间/内容/范围，确认才真实投递 |
| `src/components/agent/AgentSettingsPanel.vue` | 偏好记忆授权，单次/长期分开，无服务不显示已授权 |
| `src/views/ActivityWorkspaceView.vue` | 第 07 页工具栏与视图 |
| `src/views/ActivityDetailView.vue` | 第 08 页标题/属性/正文/材料/讨论 |
| `src/components/activity/ActivitySubnav.vue` | 全部/发起/参与/未排期/模板/回收站 |
| `src/components/activity/ActivityToolbar.vue` | 表格/看板/日历/搜索/筛选/分组/字段 |
| `src/components/activity/ActivityTable.vue` | 默认五列、排序、选择、成员、状态、空态 |
| `src/components/activity/ActivityBoard.vue` | 按状态分组，同一活动实体，首期可不做拖动 |
| `src/components/activity/ActivityCalendar.vue` | 只显示已排期，未排期独立列表 |
| `src/components/activity/ActivityPropertyGrid.vue` | 类型/成员/时间/形式/状态/自定义字段，权限服务端决定 |
| `src/components/activity/ActivityBodyEditor.vue` | 目的/议题/议程/材料/待决问题，安全 Markdown 子集 |
| `src/components/activity/ActivityDiscussion.vue` | 线程/回复/引用/附件/发送；复用可靠状态但保留活动权限 |
| `src/components/activity/MemberList.vue` | 角色/忙闲/参加确认分离 |
| `src/components/activity/MaterialList.vue` | 材料、上传任务、贡献者、下载 |
| `src/components/activity/ActivityCreateDialog.vue` | 最少标题+发起人，其他可后补 |
| `src/components/activity/InvitePreview.vue` | 邀请内容/范围，提交后展示真实投递状态 |
| `src/components/activity/StatusBadge.vue` | 草稿/筹备/待确认/已确定/结束/取消 |
| `src/components/activity/FieldEditor.vue` | 文本/日期/单多选/数字/成员/链接编辑 |
| `src/components/activity/ActivityVersionHistory.vue` | 版本/恢复/撤销/来源/时间 |

InvitationPreviewDialog 是弹窗容器，InvitePreview 是展示和审核内容，避免重复实现投递逻辑。

```text
draft → preparing → pending-confirmation → confirmed → finished
draft/preparing/pending-confirmation → cancelled
异步讨论允许单独 in-progress，不强制有时间。
```

前端发状态转换请求，服务端确认后更新，不能仅改 Store 宣布确定。

```ts
interface AvailabilityResult {
  participantId: string
  source: 'self' | 'authorized-agent' | 'manual'
  candidateId: string
  availability: 'available' | 'unavailable' | 'unknown'
  checkedAt: number
}
interface CandidateTime {
  id: string
  startAt: number
  endAt: number
  availableCount: number
  participantCount: number
  selected: boolean
}
```

5/5 可用仅代表忙闲，不代表确认参加；预览不发送；实际发送有独立动作。未授权/超时显示未知或等待本人，不视为同意。草稿保存不等于创建共享活动，创建活动不等于发送邀请。私人对话不进入共享讨论。

## 13. 原项目文件的复用与排除规则

本节说明范围边界，不是旧平台迁移清单。无关文件留在原项目，不进入桌面路由、菜单、安装包依赖图，也不增加兼容与业务回归任务。桌面需要的 IM 能力可以抽取或复用；共享实现若会牵连无关业务，优先以桌面 adapter 隔离。

| 文件或范围 | 处理 |
| --- | --- |
| `src/main.ts`、`src/App.vue`、`src/router/index.ts`、`index.html` | 原平台启动链留存；桌面独立入口，不复制全部路由 |
| `src/components/AppHeader.vue`、`src/components/HeroStats.vue` | 排除，不迁入桌面 |
| `src/views/DashboardView.vue` | 排除，桌面登录后直接进入消息 |
| `src/views/ProfileView.vue` | 仅参考本人资料相关接口和字段；桌面本人设置与九图公开主页独立实现 |
| `src/views/MomentView.vue`、`src/components/moments/*` | 排除原动态业务，无 legacy 入口，不改成发现星图 |
| `src/stores/momentStore.ts`、`src/services/momentService.ts` | 不迁移、不适配、不纳入本次回归 |
| `src/views/WarRoomView.vue`、`src/views/InterviewView.vue`、`src/views/interview/*` | 排除，不引入桌面路由和打包依赖 |
| `src/components/interview/*`、`src/api/interview.ts` | 不迁移、不新增适配，不处理面试事件 |
| `src/components/call/CallModal.vue` | 单聊通话 UI 接 callStore，移除旧连接依赖，统一全局挂载 |
| `src/components/call/GroupCallModal.vue` | 不默认迁移完整群视频界面；仅在九图入口实际需要且确认范围后复用必要能力 |
| `src/components/call/ContactPicker.vue` | 统一字符串 ID，可复用选人，保留通话与群管理语义 |
| `src/assets/vue.svg`、`public/vite.svg` | 桌面不引用，使用独立品牌素材；无需清理无关原文件 |
| `a.html` | 排除，不清理、不作为桌面入口 |
| `postcss.config.js` | 保留现有 Tailwind 管线，按依赖兼容性验证 |
| `LICENSE` | 保留，不改授权 |
| `output/design-showcase/**`、`output/product-design/**` | 只读设计依据，不覆盖主稿 |
| 后端所有模块及已有未提交修改 | 不在前端实施范围内 |

同一桌面业务不得同时使用新旧两套 Store。仅清理已经迁移且不存在其他消费者的冗余代码，不为完成桌面端而删除原项目其他业务。若采用兼容门面，消费者清单仅限本次桌面 IM 范围。

## 14. 现有 API 与缺口

下表为现有前端调用路径。控制器、网关/Nacos 前缀需联调确认；刷新路径依据本地 auth 控制器推导，尚未联调。

| 功能 | 路径 |
| --- | --- |
| 登录/资料/注销 | POST `/auth/login`；GET `/auth/user/info`；POST `/auth/logout` |
| 刷新 | POST `/auth/access-token`，按控制器参数传 refreshToken，不擅自改 JSON 格式 |
| 会话分页/详情 | POST `/devSphere/chat/list/page/vo`；GET `/devSphere/chat/room/detail` |
| 历史 | POST `/devSphere/chat/message/page/vo` |
| 好友/可添加搜索 | POST `/devSphere/chat/friend/list/vo`；POST `/devSphere/chat/search/addable` |
| 创建群 | POST `/devSphere/chat/group/create`，返回 RoomVo |
| 群详情/成员 | GET `/devSphere/group/detail`；GET `/devSphere/group/members` |
| 群管理 | PUT `/devSphere/group/update`；POST `/devSphere/group/invite`、`/devSphere/group/kick`、`/devSphere/group/quit` |
| 好友管理 | PUT `/devSphere/friend/remark`；DELETE `/devSphere/friend/delete` |
| 隐藏/删除会话 | PUT `/devSphere/chat/hide`；DELETE `/devSphere/chat/conversation` |
| 清空/搜索/撤回 | POST `/devSphere/chat/history/clear`；GET `/devSphere/chat/history/search`；POST `/devSphere/chat/message/recall` |
| 好友申请 | POST `/devSphere/notice/add/friend` |
| 通知 | GET `/devSphere/notice/messageNotice/list`、`/devSphere/notice/messageNotice/read` |
| 处理申请 | POST `/devSphere/notice/messageNotice/handle` |
| SSE | GET `/devSphere/notice/userConnect` |
| 上传 | POST `/oss/file/upload` |
| 用户资料更新 | PUT `/auth/user` |

| 缺口 | 当前限制 | 前端策略/接入条件 |
| --- | --- | --- |
| 独立已读接口 | `/chat/read` 未见映射；历史查询会更新已读 | 不后台查历史冒充无副作用同步；本地状态与服务端分开；补独立 read 接口 |
| 在线状态 | isOnline 默认 false，无完整 presence 协议 | 不随机在线，服务支持后订阅 |
| 撤回广播 | 当前方法只更新 DB | 本机成功；跨端实时需事件，否则刷新后生效 |
| 附件元数据 | 上传主要 url/size | 前端暂存保留 name/mime，宽高可读图片；服务扩展再接 |
| 断线增量同步 | 无统一用户事件游标 | 活跃房间恢复与快照合并有边界；补无已读副作用 sync 接口才能完善离线补偿 |
| 历史定位 | 当前搜索结果无上下文定位接口 | 可展示搜索结果；跳上下文需 around-message 能力或有限加载提示 |
| 推荐/公开 AI/体验 | 无完整契约 | Fixture 验视觉，正式能力显式未接入 |
| 私人 Agent/活动/协调 | 无完整契约 | 定义 service 接口，真实副作用需要任务、权限与结果 |

统一响应/错误：

```ts
interface ApiEnvelope<T> {
  code: number
  msg?: string
  data: T
  traceId?: string
}
interface AppError {
  code: string
  message: string
  retryable: boolean
  status?: number
  traceId?: string
  operation?: string
}
```

不把后端堆栈直接显示给用户。开发日志保留 operation/traceId，屏蔽敏感信息。HTTP/业务 401 统一收敛到 session；刷新单飞，写操作不盲目自动重放。

## 15. 安全、权限和账号隔离

- 禁用 Node integration，启用 contextIsolation、sandbox、webSecurity。
- renderer 不可使用 fs/net/child_process/remote，不暴露通用 IPC。
- 外链仅允许 http/https 并由系统浏览器打开，拦截未知导航和 window.open。
- operation、媒体源、文件令牌严格校验，不允许任意 URL 或本地路径。
- safeStorage 保护凭证，持久化失败时明确仅本次登录，不静默明文降级。
- 摄像头/麦克风在用户发起通话后请求，拒绝时可恢复。
- 上传大小/MIME/扩展名做前端校验，服务端仍须再验证。
- 日志屏蔽 Token、Cookie、密码、鉴权 URL 和默认消息正文。
- 托盘建立成功后才启用关闭到托盘；真正退出停止所有连接。
- 通知尊重免打扰、前台会话、隐藏预览和系统关闭通知状态。
- 大文件、资源缓存配置上限与清理，避免磁盘无限增长。

账号数据分区：服务环境 + 服务来源 + 用户 ID → 消息 DB、偏好、草稿、Outbox、私人 Agent 缓存。换号不得读到旧账号数据；注销是否删除磁盘缓存作为显式设置，不影响内存必须立即清空。

## 16. 实施与视觉还原顺序

### 阶段 A：外壳和基础契约

Electron 三入口、平台、会话、配置、标题栏、导航、token、公共控件。先用固定数据对齐栏宽、滚动和底部固定区域。

### 阶段 B：IM 闭环与第 01 页

先修 ID/ACK/ERROR/枚举，拆 Store；实现 Outbox、历史、未读、附件、搜索；再对齐会话、消息、代码、文件、输入、右侧信息。第 01 页成为后续复用基准。

### 阶段 C：第 02～05 页

发现→选人→主页→公开接待→真人联系→共同体验。SVG 星图、列表替代、真实权限与状态边界。

### 阶段 D：第 06/09 页

四栏工作台、草案编辑、版本、候选选择、邀请预览。Fixture 模式明确演示，服务接入后才能真实协调/投递。

### 阶段 E：第 07/08 页

表格和详情优先，随后看板/日历/字段；同一活动实体，讨论权限独立。

### 阶段 F：桌面集成和安装包

托盘、通知、文件、下载、窗口恢复、重连、账号隔离、安装包、视觉回归。

每阶段完成必须可审阅、可运行，不把所有页面做完后再统一视觉。后台缺口不阻止 Fixture 视觉进度，但会阻止对应真实能力验收。

## 17. 测试逐文件清单

以下路径仍相对前端目录。

| 文件 | 验证内容 |
| --- | --- |
| `vitest.config.ts` | Vue、alias、共享契约与平台 mock |
| `tests/unit/messageReducer.spec.ts` | ACK/最终消息乱序、重复、ERROR、超时、撤回、状态不降级 |
| `tests/unit/codec.spec.ts` | 大整数、ID、时间、旧附件/消息类型 |
| `tests/unit/outbox.spec.ts` | 重试 ID、断线、accepted 不乱重发、换号清理 |
| `tests/unit/historySync.spec.ts` | 游标、失败、重叠、旧请求隔离 |
| `tests/unit/readTracker.spec.ts` | 窗口/可见/房间/节流与缺接口边界 |
| `tests/unit/agentState.spec.ts` | 草案、版本、授权、候选、邀请预览 |
| `tests/unit/activityState.spec.ts` | 状态机、字段、忙闲/参加分离 |
| `tests/components/MessageComposer.spec.ts` | Enter/Shift/IME、粘贴、附件 |
| `tests/components/PeopleStarMap.spec.ts` | 选择、键盘、列表替代、缩放 |
| `tests/components/ChatInfoPanel.spec.ts` | 群/私聊、Tab、成员和文件 |
| `tests/e2e/auth.spec.ts` | 登录/刷新/恢复/注销/失效 |
| `tests/e2e/im.spec.ts` | 两账号私聊群聊、历史附件、断线重试、未读 |
| `tests/e2e/social.spec.ts` | 发现/主页/公开 AI/体验导航与状态 |
| `tests/e2e/agent.spec.ts` | 草案→活动→协调→预览，未发送断言 |
| `tests/e2e/electron.spec.ts` | 窗口/托盘/通知/文件/安全边界 |
| `tests/visual/pages.spec.ts` | 九页确定性截图，面板开关与尺寸 |
| `tests/fixtures/design-data.ts` | 固定用户、照片、消息、活动、草案、候选 |
| `tests/fixtures/ws-server.ts` | ACK/ERROR/重复/延迟/断线/重连模拟 |
| `playwright.config.ts` | Web/Electron 项目、固定 viewport/locale/时区/DPR |
| `scripts/check-reference.mjs` | 展示页主稿引用、图片尺寸和存在性 |
| `scripts/check-visual-diff.mjs` | 基线差异、空白、溢出、滚动条；输出差异图 |
| `scripts/check-desktop-package.mjs` | 包内白名单、版本、资源 |

真实服务测试与 Fixture 测试分开运行，不将模拟测试通过写成真实联调通过。

## 18. 视觉验收

展示页用于主稿索引与人工查看，实际运行通过 HTTP 构建页面或 Electron。不能把 Vite 应用直接 file:// 打开当生产验证。

未来实施后执行（本文创建时未执行）：

```powershell
cd D:\GitHub\devSphere\dev-sphere-frontend-main
npm run build:web
npm run preview:desktop -- --host 127.0.0.1
```

```powershell
npx playwright test tests/visual/pages.spec.ts
```

```ts
const visualContext = {
  viewport: { width: 1920, height: 1080 },
  deviceScaleFactor: 2,
  locale: 'zh-CN',
  timezoneId: 'Asia/Shanghai',
  colorScheme: 'light',
  reducedMotion: 'reduce'
}
```

固定数据、时间、头像、照片、字体；无随机位置，不依赖外部图片；等待字体和图像稳定。Web 页面截图负责 DPR 基线，Electron 捕获须另外记录实际窗口内容尺寸和显示缩放，不能假定与 Web 参数相同。

| 页 | 检查点 |
| --- | --- |
| 01 | 四区比例、会话选中、群标题、代码、文件、右侧 Tab、输入 |
| 02 | 顶部意图/搜索、星图节点、选中线、人物卡、底部入口 |
| 03 | 人物主图、故事 Tab、双照片、声音、认识/分身入口 |
| 04 | AI 身份、对象栏、来源、真人入口、输入 |
| 05 | 三阶段、双故事、参与者、聊天、下一步 |
| 06 | 四栏、会话层级、回复操作、字段控件、创建活动底栏 |
| 07 | 子导航、视图栏、五列、状态、头像、记录数 |
| 08 | 标题属性、正文、材料、讨论和固定输入 |
| 09 | 四栏、候选顺序/选中、来源、忙闲提示、尚未发送/预览 |

验收同时包含结构位置、文字层级、交互状态和图片裁切，像素差异辅助定位。原图是静态高保真图，字体栅格化可能不同，最终必须人工确认；不能通过隐藏文字、整页缩放、关闭滚动降低差异。

首轮建立明确的量测记录，再锁定栏宽与主要边界的容差；不在未测量时虚构精确像素指标。每次交付报告记录视口、DPR、系统缩放、字体、九页截图、差异与未解项。

## 19. 命令、安装包与运行验收

建议 scripts（需与最终构建输出和 TypeScript 引用配置一致）：

```json
{
  "scripts": {
    "dev": "vite --host",
    "build:web": "vue-tsc -b tsconfig.desktop.json && vite build --config vite.desktop.config.ts",
    "preview:desktop": "vite preview --config vite.desktop.config.ts",
    "dev:desktop": "electron-vite dev",
    "build:desktop": "vue-tsc -b tsconfig.desktop.json && electron-vite build",
    "dist:win": "npm run build:desktop && electron-builder --win",
    "typecheck:desktop": "vue-tsc -b tsconfig.desktop.json",
    "test": "vitest run",
    "test:e2e": "playwright test",
    "test:visual": "playwright test tests/visual"
  }
}
```

确保 typecheck 实际覆盖 renderer、shared、main、preload、构建配置，不只检查 Vue。

这里的 build:web 仅构建九页桌面 UI 的浏览器预览，不代表原平台 Web 版本迁移。实施时如原 package.json 已有同名命令，应使用独立名称（例如 build:desktop-preview），避免覆盖原平台工作流。

安装包验收：

1. 全新 Windows 用户目录安装并启动登录页。
2. 真实地址登录，重启恢复会话。
3. 最小化/最大化/拖动/关闭/托盘恢复/真正退出。
4. 后台消息与通知；点击通知进入正确房间；免打扰生效。
5. 断网恢复、休眠唤醒、服务异常、会话过期。
6. 图片/大文件上传下载、取消、错误、目录和名称。
7. 两账号换号缓存隔离，旧异步请求不污染新账号。
8. 覆盖安装后偏好和缓存迁移。
9. 无 Vite 品牌、无凭证日志、无源码/测试/Fixture/本地 env 泄漏。
10. 无开发服务时安装包依然启动，不依赖开发代理。

## 20. 提交拆分

```text
1. chore(frontend): establish desktop build skeleton
2. refactor(platform): introduce web and electron adapters
3. refactor(session): centralize credential lifecycle
4. refactor(realtime): remove websocket/store cycle
5. refactor(im): split conversation/message/contact/group state
6. feat(im): add reliable reducer and outbox
7. feat(im): complete history/search/attachment/retry
8. feat(shell): desktop titlebar and navigation variants
9. feat(chat-ui): reproduce chat v5
10. feat(social): discovery/profile/public host
11. feat(experience): shared experience room
12. feat(agent): personal workbench
13. feat(activity): workspace and detail
14. feat(schedule): scheduling preview
15. feat(desktop): tray/notifications/file bridge
16. test: unit/e2e/visual baselines
17. build: Windows installer and release checks
```

每个提交单一主题、可运行可审阅；不混后端，不把 Fixture 写入真实 service，不迁移原平台无关路由，不直接读取 Token，不提交安装包/运行日志。桌面迁完一类消费者立即清理桌面重复状态入口，原项目无关文件保持原状。

## 21. 完成标准与交付报告

第一阶段桌面与基础 IM 完成需满足：

- Electron 开发与安装包均能启动，三端类型检查通过。
- 仅类型化 IPC，renderer 和日志无桌面 Token。
- 登录、刷新、注销、重启恢复、换号清理闭环。
- 私聊/群聊文本、历史、去重、ACK/ERROR、重试真实验证。
- 断线恢复不无界重发 accepted 消息；已知离线同步边界明确。
- 图片文件上传/取消/预览/下载可用。
- 搜索无占位提示；撤回本机与跨端分别记录结果。
- 九页可按路由访问，Fixture 视觉验收完成。
- 无服务的 Agent/活动/公开 AI 显示演示或未接入，不伪造已发送。
- 桌面入口、导航、路由与安装包仅包含九图内容及必要支撑；不包含首页、朋友圈、面试、战情室、API 管理或监控入口。
- 浏览器预览仅验证同一套桌面页面；不将原平台无关业务回归作为本次交付条件。

正式交付报告必须分开列出：已实现文件、真实联调通过项、Fixture 通过项、视觉截图、安装包路径、后端缺口、未通过项和复现方式。

当前主要依赖仍是独立已读接口、无已读副作用的增量同步、presence、撤回广播、搜索上下文定位，以及社交/Agent/活动服务契约。它们不阻止前端规划和视觉实现，但会限制相应真实业务的验收结论。

本文为规划文件；其中代码、命令、接口和新增文件清单均供后续实施使用，不代表当前已执行。
