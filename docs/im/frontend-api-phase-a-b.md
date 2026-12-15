# 前端前两个阶段后端接口联调文档

- 更新时间：2026-11-28。
- 对应前端方案：阶段 A「外壳和基础契约」、阶段 B「IM 闭环与第 01 页」。
- 同时覆盖后端方案阶段一「协议与迁移准备」、阶段二「单节点基础闭环」中已有源码的接口。
- 检查目录：`D:/GitHub/devSphere-im`，包含当前工作区未提交实现；部署环境未必包含这些代码。
- 验证级别：**源码与契约核对，未启动服务、未调用真实业务接口，不代表部署或双账号联调已通过。**

本文供前端接接口使用。请求、响应示例均为结构示例，用户、房间、消息、附件必须替换为联调环境真实数据。阶段 A 中窗口、托盘、凭证落盘和 IPC 属于 Electron 本地能力，没有对应 Java HTTP 接口。

## 1. 先确定使用哪套接口

桌面消息主链采用 **HTTP `/im/v1` + WebSocket `version=2`**。认证采用桌面设备会话接口，附件采用 IM 私有附件接口。联系人、好友申请、群资料和群管理目前仍需旧接口适配。

| 前端需求 | 当前接入方式 | 源码状态与限制 |
| --- | --- | --- |
| 登录、刷新、注销、设备列表与撤销 | `/auth/desktop/v1/sessions...` | 已有 Controller/Service；网关地址待确认 |
| 当前用户资料 | 旧 `GET /user/info` | 返回旧 Result 封装，需认证服务地址 |
| 会话、偏好、历史、显式已读、发送、搜索、撤回 | `/im/v1/...` | 已有 Controller/Service |
| 图片、文件上传 | `/oss/im/v1/attachments` | 已有私有附件实现，返回 attachmentId，无公开 URL |
| 会话文件列表、附件下载 | `/im/v1/rooms/{roomId}/...` | 已有实现；文件列表目前最多取 100 条，无翻页 |
| 消息实时接收与发送 ACK | `/ws`，v2 帧 | 已有实现；当前主要是本节点在线推送 |
| 联系人、搜索用户、好友申请、群管理 | 旧 `/chat`、`/friend`、`/notice`、`/group` | 旧入口存在；未全部收敛到新业务服务，需单独验证 |
| `/im/v1/contacts`、`/im/v1/groups` 等新接口 | 暂不调用 | OpenAPI 标为 CONTRACT_ONLY，未发现对应 Controller |
| Bootstrap、用户事件、房间事件增量同步 | 暂不调用 | 契约存在，未发现实现 |
| 公开 AI、私人 Agent、活动与时间协调 | 不属于这两阶段 | 不接模拟成功响应充当真实业务 |

`docs/im/frontend-integration.md`、`contracts/ws-protocol.md` 和 `phase-1-report.md` 保留了阶段一当时“尚无实现”的说明；当前工作区已有后续实现。本文按现有 Controller/Service 描述实际行为，契约目标与实现限制分开列出。

## 2. 地址、前缀与鉴权

### 2.1 Controller 路径不等于最终 URL

下面接口表的路径均为 **Controller 路径**。服务直连还需要拼接 `server.servlet.context-path`；网关则取决于 Nacos 动态路由与重写规则。不要直接拿 OpenAPI 路径拼接网关主机后就认定可访问。

按仓库本地配置推导的地址如下，**尚未运行验证，Nacos/环境配置可覆盖它们**：

| 服务 | 本地端口 | servlet context-path | Controller 前缀 | 直连完整示例 |
| --- | --- | --- | --- | --- |
| 认证 | 8071 | `/auth` | `/auth/desktop/v1/sessions` | `http://127.0.0.1:8071/auth/auth/desktop/v1/sessions/login` |
| 认证资料 | 8071 | `/auth` | `/user` | `http://127.0.0.1:8071/auth/user/info` |
| 聊天，instance1 | 8088 | `/devSphere` | `/im/v1` | `http://127.0.0.1:8088/devSphere/im/v1/conversations` |
| 旧聊天 | 8088 | `/devSphere` | `/chat` 等 | `http://127.0.0.1:8088/devSphere/chat/friend/list/vo` |
| OSS | 8083 | `/oss` | `/oss/im/v1/attachments` | `http://127.0.0.1:8083/oss/oss/im/v1/attachments` |
| Netty WS | 9000 | 不适用 | `/ws` | `ws://127.0.0.1:9000/ws` |
| 网关 | 8081 | 由路由决定 | 需确认转发/重写 | 不预设 `/im/v1` 或重复前缀已映射 |

认证的 `/auth/auth/...`、上传的 `/oss/oss/...` 是当前 context-path 与 Controller 叠加结果，并非推荐的长期公网路径。若后端或网关已统一前缀，应改用实际确认后的地址。遇到 404，先检查完整 URL、context-path、路由重写和部署版本。

建议按功能配置完整根地址，避免重复追加前缀：

```ts
// 本地直连候选；实际联调时由主进程运行配置提供。
const endpoints = {
  desktopSessions: 'http://127.0.0.1:8071/auth/auth/desktop/v1/sessions',
  authUser: 'http://127.0.0.1:8071/auth/user',
  im: 'http://127.0.0.1:8088/devSphere/im/v1',
  legacyChatService: 'http://127.0.0.1:8088/devSphere',
  attachmentUpload: 'http://127.0.0.1:8083/oss/oss/im/v1/attachments',
  ws: 'ws://127.0.0.1:9000/ws',
}
```

### 2.2 请求头

除桌面登录、刷新外，受保护 HTTP 接口携带：

```http
Authorization: Bearer <accessToken>
X-Request-Id: <本次请求的 UUID>
Content-Type: application/json
```

`TokenUtils` 也兼容无 Bearer 前缀的 Authorization，但新客户端统一使用 Bearer。上传由 FormData/HTTP 库生成 multipart boundary，不手填 `Content-Type: multipart/form-data`。下载按二进制处理。

Electron 中 HTTP、WS、刷新和凭证保存放在主进程，renderer 只调用具名的类型化 IPC。下面的凭证字段是服务器给主进程的响应，不是传给 Vue 的 SessionSnapshot。Web 预览不得复用桌面持久化凭证。

## 3. 返回格式与基础类型

### 3.1 新旧响应必须分开处理

新桌面认证、`/im/v1`、IM 私有附件成功响应：直接返回对象或数组，**没有 `{code,msg,data}` 外壳**。`204 No Content` 无响应体，不执行 `response.json()`。

旧接口成功响应：

```json
{
  "code": 200,
  "msg": "success",
  "data": {}
}
```

旧 `Result` 的默认成功码是数字 **200**，不要按 `code === 0` 判成功。源码中的 `Result.success()` 与默认码不一致，客户端应按实际响应处理。

新业务异常通常直接返回：

```json
{
  "code": "ROOM_ACCESS_DENIED",
  "message": "当前无法访问该会话",
  "requestId": "a7b4c6fa-3b44-4f30-a801-c799dbe04d43",
  "retryable": false
}
```

**认证过滤器可能在进入 Controller 前返回旧 Result**，例如 `{ "code": 401, "msg": "...", "data": null }`，且当前 `SecurityAuthenticationEntryPoint` 未显式设置 HTTP 401，可能仍是 HTTP 200。传输层必须同时识别 HTTP 状态、新字符串错误码、旧数字错误码；不能仅依赖 HTTP 401，也不能把新业务对象当旧 Result 解包。

### 3.2 ID、时间、分页

| 数据 | 约定 |
| --- | --- |
| 用户/房间/规范消息 ID、messageSeq、readSeq、minVisibleSeq、eventSeq | 字符串；不要 Number/parseInt 后存储或排序 |
| sessionId / attachmentId | 不透明字符串，例如 `ds_...`、`att_...`；不要强制十进制 |
| clientMessageId | 客户端生成的标准 UUID；创建消息时生成，重试保持原值 |
| clientMutationId | 非发送写操作的幂等标识，建议 UUID；不同操作使用不同值 |
| requestId | 关联单次请求；与消息幂等键分开使用 |
| 新接口时间 | ISO-8601 UTC，例如 `2026-11-28T02:00:00Z`；展示时转 Asia/Shanghai |
| 旧接口 Date 字段 | 不保证同一格式；在旧适配器按实际响应统一转换 |
| 空值 | 可为 null 或省略；不要传空字符串代替不存在的 ID |

新消息发送已支持 `CODE`，与前端旧规划“代码先走 TEXT 围栏”不同。接入这套新接口时优先使用下面的 kind/body，数字消息类型仅留在旧协议适配器。

公共 MVC 配置将 Java `Long/long` 输出为字符串，可能影响 **membershipVersion、sizeBytes** 等非 ID 字段；WS 的独立 codec 则可能输出数字。建议原始 DTO 对这两类字段接受 `number | string`，在边界验证非负、安全整数后再转数值。`messageVersion`、`unreadCount` 是 int，正常为数字。任何 ID/序号都不参与这种数值转换。

```ts
type DecimalString = string
type SafeNumericWire = number | string

interface CursorPage<T> {
  items: T[]
  nextCursor?: string | null
  hasMore: boolean
  upperBound?: DecimalString | null
}

interface AttachmentRef {
  attachmentId: string
  name?: string | null
  mimeType?: string | null
  sizeBytes?: SafeNumericWire | null
  sha256?: string | null
}

interface MessageBody {
  text?: string | null
  language?: string | null
  code?: string | null
  attachments?: AttachmentRef[] | null
}

interface SendMessage {
  roomId: DecimalString
  clientMessageId: string
  kind: 'TEXT' | 'CODE' | 'IMAGE' | 'FILE'
  body: MessageBody
  replyToMessageId?: DecimalString
}

interface MessageView {
  roomId: DecimalString
  messageId: DecimalString
  messageSeq: DecimalString
  messageVersion: number
  clientMessageId?: string | null
  fromUserId: DecimalString
  kind: string // 包含 SYSTEM 与旧消息兼容类型；未知类型显示占位
  status: 'NORMAL' | 'RECALLED' | string
  body: MessageBody
  replyToMessageId?: DecimalString | null
  createdAt?: string | null
  recalledAt?: string | null
}

interface ConversationView {
  roomId: DecimalString
  roomType: 'PRIVATE' | 'GROUP'
  membershipStatus: string
  membershipVersion: SafeNumericWire
  latestMessageSeq: DecimalString
  roomEventWatermark: DecimalString
  readSeq: DecimalString
  minVisibleSeq: DecimalString
  pinned: boolean
  muted: boolean
  hidden: boolean
  lastMessage?: MessageView | null
  unreadCount: number
}

interface AttachmentView {
  attachmentId: string
  name: string
  mimeType?: string | null
  sizeBytes: SafeNumericWire
  sha256: string
  status: string
}
```

`ConversationView` **没有会话名称、头像和对方用户 ID**。消息列表显示所需资料暂从旧联系人/房间详情/群详情补齐，再由一个桌面 adapter 合并成前端模型，不要假定新接口会返回这些字段。

分页游标不透明，原样保存、URL 编码后传回；首屏不传 cursor。历史默认 limit=20，最小 1，最大 100，查询结果按 messageSeq 倒序。时间线展示可以按序号升序重排。`upperBound` 当前是该页首条序号，不是已经实现的全局同步快照令牌。游标过期或无效是错误，不能改成 `hasMore=false`；切换房间、筛选或关键词时重置游标。

## 4. 阶段 A：桌面身份与会话

### 4.0 登录相关接口总览

本节同时列出桌面登录和原 Web 登录。**桌面主链使用设备会话接口；原 LoginForm.vue 目前调用的是旧 `/login`，两套凭证、刷新和退出接口不能混用。** 下表均为 Controller 路径，认证服务直连需加 `/auth` context-path。

| 场景 | 方法与 Controller 路径 | 认证/参数方式 | 详见 |
| --- | --- | --- | --- |
| 桌面账号密码登录 | `POST /auth/desktop/v1/sessions/login` | 无已有 Token，JSON | §4.1 |
| 桌面刷新/会话恢复 | `POST /auth/desktop/v1/sessions/refresh` | refreshToken + deviceId，JSON | §4.2 |
| 当前登录用户信息 | `GET /user/info` | Authorization | §4.3 |
| 桌面退出、设备列表、撤销 | `/auth/desktop/v1/sessions...` | Authorization | §4.4 |
| 原 Web 图片验证码 | `GET /captcha` | 无已有 Token，query uuid | §4.5.1 |
| 原 Web 账号密码登录 | `POST /login` | 无已有 Token，JSON，含 uuid/captcha | §4.5.2 |
| 原 Web 刷新 | `POST /access-token` | refreshToken 表单参数 | §4.5.3 |
| 原 Web 退出 | `POST /logout` | Authorization | §4.5.4 |
| 原账号注册入口 | `POST /user/save` | JSON，返回旧 Result | §4.6 |
| 登录后修改密码 | `PUT /user/password` | Authorization，JSON | §4.6 |
| 第三方授权/回调/票据换 Token | `/oauth2/...` | 旧 OAuth 流程，部署条件待确认 | §4.7 |

没有在本次认证源码中找到独立的对外 `/verify/access-token` Controller、手机短信登录、发送登录短信、忘记密码或短信重置密码接口。安全白名单出现某个路径、或存在一个 LoginRequest DTO，不代表对应 HTTP 接口已经实现。accessToken 是否有效可用携带认证的本人资料查询确认，但必须校验返回 code/data，不能仅凭 HTTP 200；没有单独的前端 Token 解码校验流程。

### 4.1 桌面登录

`POST /auth/desktop/v1/sessions/login`，不要求已有 Token。

```json
{
  "username": "<测试账号>",
  "password": "<测试密码>",
  "deviceId": "<本安装实例持久化的 UUID>",
  "deviceName": "Windows Desktop"
}
```

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| username | 是 | 服务会按账号/手机号相关查询查找用户 |
| password | 是 | 明文密码经 HTTPS 传输；不得写日志 |
| deviceId | 是 | 主进程生成并持久化，启动和刷新不重新生成 |
| deviceName | 否 | 设备展示名称 |
| captcha | 否 | DTO 预留，当前 Service 未校验；不据此宣称验证码流程已完成 |

成功 HTTP 200，直接返回：

```json
{
  "accessToken": "<access-token>",
  "refreshToken": "<refresh-token>",
  "accessExpiresAt": "2026-11-28T04:00:00Z",
  "refreshExpiresAt": "2026-12-28T02:00:00Z",
  "sessionId": "ds_1990000000000000001",
  "userId": "10001",
  "deviceId": "<本安装实例持久化的 UUID>"
}
```

当前 Service 的 access TTL 为 2 小时、refresh TTL 为 30 天；以返回过期时间安排刷新。相同用户与 deviceId 再登录会撤销该设备原活跃会话；不同设备会话独立。

### 4.2 刷新与重启恢复

`POST /auth/desktop/v1/sessions/refresh`，不依赖未过期 accessToken。

```json
{
  "refreshToken": "<当前保存的 refreshToken>",
  "deviceId": "<登录使用的 deviceId>",
  "refreshAttemptId": "659d4a23-534c-4f74-bac5-3cba7d683136"
}
```

成功返回与登录相同结构，access/refresh 都轮换。前端应串行刷新，同一次刷新网络重试保持旧 refreshToken、deviceId 和 refreshAttemptId 一致；成功后保存新凭证，下一轮生成新 attemptId。

当前回放窗口为 **60 秒、单认证进程内存**，不保证跨实例或重启后回放。不能将其描述成无限次或分布式刷新幂等。refreshAttemptId 虽非当前校验必填，客户端应始终传。

没有独立 `restore` HTTP 接口。Electron `session.restore()` 建议：读取本地凭证 → 检查 access 到期情况 → 必要时刷新 → 查询当前用户资料 → 加载会话列表 → 建立 WS。刷新失败进入明确失效状态，禁止无限刷新循环；成功轮换 access 后重建 WS。

### 4.3 查询本人资料

`GET /user/info`，走认证服务，携带 Authorization。

成功是旧封装 `Result<SysUserDTO>`，前端必要字段：

```json
{
  "code": 200,
  "msg": "success",
  "data": {
    "id": "10001",
    "username": "alice",
    "realName": "示例用户",
    "headUrl": "<头像地址>",
    "gender": 2,
    "email": null,
    "mobile": null,
    "status": 1
  }
}
```

返回可能包含部门、角色等其他字段。renderer 只接收桌面需要的用户资料，勿把管理后台字段扩展成桌面新业务。

### 4.4 退出、设备列表与撤销

| 方法与路径 | 请求 | 成功响应 | 前端行为 |
| --- | --- | --- | --- |
| `POST /auth/desktop/v1/sessions/logout` | Authorization，无 body | 204 | 清本地凭证、停止 WS/SSE、清内存、取消旧账号异步任务 |
| `GET /auth/desktop/v1/sessions` | Authorization | 200，SessionView 数组 | 展示设备与 current 标识 |
| `POST /auth/desktop/v1/sessions/{sessionId}/revoke` | Authorization，无 body | 204 | 撤销指定设备；撤销当前设备后进入失效流程 |

SessionView：`sessionId`、`userId`、`deviceId`、`deviceName`、`createdAt`、`lastSeenAt`、`current:boolean`。列表排除已撤销会话，但不应仅凭“列在列表”就认定当前在线或 access 尚未过期。

当前 Controller 撤销接口不接收 `clientMutationId`；重复撤销可能返回 `SESSION_NOT_FOUND`。不要把未使用的 RevokeRequest DTO 当成接口必填 body。服务端注销失败时仍需处理本地退出，并明确服务端撤销未确认。

### 4.5 原 Web 登录：验证码、登录、刷新和退出

本节适用于现有 Web 登录组件的适配。认证服务本地直连基址为 `http://127.0.0.1:8071/auth`，例如 `/login` 的完整 URL 是 `http://127.0.0.1:8071/auth/login`，与桌面接口的重复 `/auth/auth/...` 路径不同。

#### 4.5.1 获取图片验证码

`GET /captcha?uuid=<本次验证码UUID>&t=<可选缓存戳>`，不要求登录。

| 参数 | 必填 | 说明 |
| --- | --- | --- |
| uuid | 是 | 客户端生成并保存，之后登录提交同一 uuid；建议标准 UUID |
| t | 否 | 前端缓存戳，当前 Controller 不消费 |

返回图片二进制，**没有 JSON 外壳**。当前 Service 设置 Content-Type 为 `image/gif`，使用 SpecCaptcha 输出 150×40、5 位字符验证码；客户端按二进制图片展示，不依赖 MIME 判断实际图片编码。

服务在 Redis 保存验证码 5 分钟，校验忽略大小写。**校验时读取后立即删除，输错或后续密码认证失败也需要重新获取验证码**。刷新图片建议生成新 uuid，同时清空已输入 captcha，避免并发图片与请求错配。

原页面通过 Vite `/api/auth/captcha` 代理展示图片；`/api` 是开发代理前缀，不能直接当成 Electron 或服务直连路径。Electron 如需复用旧登录，主进程获取验证码后向 renderer 返回可展示图片数据，不要求 renderer 访问开发代理。

#### 4.5.2 原账号密码登录

`POST /login`，Content-Type: application/json，不要求已有 Token。

```json
{
  "username": "<已注册测试账号>",
  "password": "<测试密码>",
  "uuid": "f01af4c8-9ae9-4d8e-8a90-1ad128448ea1",
  "captcha": "<图片中5位字符>"
}
```

四项均应提交非空值，uuid 必须对应刚获取的验证码。服务依次校验验证码、检查用户名存在、执行用户名密码认证，再签发原用户 Token。

成功返回 `Result<UserTokenDTO>`，字段名如下：

```json
{
  "code": 200,
  "msg": "success",
  "data": {
    "userId": "10001",
    "access_token": "<原Web accessToken>",
    "refresh_token": "<原Web refreshToken>",
    "access_token_expire": 1795874400000,
    "refresh_token_expire": 1797040800000
  }
}
```

这里过期时间仅为格式示例：Java 字段为 Date，公共 MVC 当前未设置统一日期字符串格式，默认可能输出毫秒时间戳；部署配置也可能输出字符串。旧适配器应按实际响应兼容 `number | string`，不要假定其与桌面的 ISO `accessExpiresAt` 相同。默认旧 access TTL 为 12 小时、refresh TTL 为 14 天，实际受 `shutu.security` 配置影响，以响应为准。

```ts
interface LegacyLoginInput {
  username: string
  password: string
  uuid: string
  captcha: string
}

interface LegacyUserTokenView {
  userId: string
  access_token: string
  refresh_token: string
  access_token_expire: number | string
  refresh_token_expire: number | string
}
```

原前端 authService.ts 将 userId 声明为 number，不应复制到桌面模型。登录得到 access_token 后再调用本人资料接口，并统一建立连接，避免登录组件与 App 各自连接 WS。

#### 4.5.3 原 Token 刷新

`POST /access-token`，参数名 **refreshToken**，不是 JSON body，也不是 `refresh_token`。

```http
POST /auth/access-token
Content-Type: application/x-www-form-urlencoded

refreshToken=<URL编码后的原Web refresh_token>
```

Controller 使用简单参数 `String refreshToken`，支持表单或 query 绑定；建议表单，避免凭证进入 URL。成功返回与 §4.5.2 相同的旧 Result/UserTokenDTO。

当前旧刷新实现替换 access_token 并使旧 access 缓存失效，**不轮换 refresh_token**，也没有桌面的 deviceId、sessionId、refreshAttemptId。旧 refresh_token 不能传给桌面 `/sessions/refresh`；桌面 refreshToken 同样不能交给旧 `/access-token`。

#### 4.5.4 原退出

`POST /logout`，Authorization: Bearer <原Web access_token>，无需 body。

成功返回旧 Result，通常 data=null；与桌面退出的 HTTP 204 不同。该实现使原用户 Token 记录过期并清除缓存，不是按设备撤销。不要使用旧 logout 退出桌面设备会话。

旧链整体调用顺序：获取验证码 → POST /login → 保存原凭证 → GET /user/info → 加载会话与连接；认证过期时串行调用旧刷新；失败返回登录并重新获取验证码。

### 4.6 注册与登录后的改密

#### 注册入口

当前现有注册页面调用 **`POST /user/save`**；没有确认独立 `/user/register` 或 `/register` Controller。该入口复用 SysUserController 的保存用户逻辑，不是独立的桌面注册服务。

请求 Content-Type: application/json，无已有 Token（当前服务白名单含 `/user/save`）：

```json
{
  "username": "<待注册账号>",
  "password": "<用户输入密码>",
  "realName": "<用户填写的昵称>",
  "gender": 2,
  "status": 1
}
```

| 字段 | 当前 DTO/Service 行为 |
| --- | --- |
| id | 新增校验要求为 null，应省略 |
| username | DefaultGroup 非空 |
| password | DTO 未标非空，但 Service 直接编码保存；客户端必须要求非空，实际密码策略待后端确认 |
| realName / headUrl | 可选资料；不要由前端伪造随机用户信息 |
| gender | 可选，0 男、1 女、2 保密 |
| email / mobile / deptId | 可选；email 提交时需合法，deptId 如用到须来自真实环境 |
| status | DTO 为 0/1 范围校验，未标 NotNull；注册应确认部署默认启用策略，示例传 1 |

成功返回旧 Result，通常 data=null，**不会直接返回登录凭证或新用户 ID**。注册后回到选定的登录流程；旧登录需新验证码，桌面登录仍需 deviceId。用户名重复、手机号唯一性及密码复杂度以实际服务约束为准，不把该保存入口描述为已经完成全部注册校验。

服务还会写入默认角色及关联信息，联调环境须有有效的默认角色/数据库配置。原前端注册函数填充了固定手机号、随机邮箱和部门 ID，这些是旧代码的临时值，不是接口要求，不应复制到新客户端。

#### 修改密码

`PUT /user/password`，需要当前有效 Authorization。

```json
{
  "password": "<当前密码>",
  "newPassword": "<新密码>"
}
```

两项均非空，password 是原密码。成功为旧 Result；原密码错误可返回旧数字业务码 `10009`。当前该方法更新密码，未看到统一撤销所有原/桌面会话的操作，不能假定改密会自动踢掉其他设备。

这是登录后的改密接口，不是忘记密码重置流程；未找到可直接交给登录页的短信找回或邮箱重置接口。

### 4.7 第三方登录相关入口（现有能力，桌面接入待确认）

若登录页需要第三方入口，现有 OAuthController 提供下列接口；均在认证服务 `/auth` context-path 下：

| 接口 | 请求与响应 |
| --- | --- |
| `GET /oauth2/authorize/{platform}` | 返回旧 Result，data 为 `{authorizeUrl:string}`，由系统浏览器打开该 URL |
| `GET /oauth2/callback/{platform}?code=...&state=...` | 第三方服务器配置的浏览器回调，前端不要自行编造 code/state 调用；成功重定向配置的前端地址并携带 ticket，失败携带 `error=login_failed` |
| `POST /oauth2/token` | 表单参数 `ticket`，也支持 query；返回旧 Result<UserTokenDTO>，不是桌面 TokenPairView |

授权 state 有效期 5 分钟，回调校验并删除；ticket 有效期 2 分钟，换 Token 使用 Redis Lua 原子读取并删除，一次有效。不要打印票据或在客户端重复兑换。

仓库存在 github、gitee、qq、wechat 等 OAuth Service，实际可用平台取决于启用的 Bean、第三方配置和回调域名，不能仅看 Controller 注释就全部开放。当前已检查的服务/公共白名单没有明确列出 `/oauth2/**`，匿名授权/回调能否放行需核对实际部署，暂不标记已验证可用。

现有 OAuth 签发的是原用户 Token，未接入桌面 deviceId 会话、系统浏览器回跳或桌面凭证交换流程。两个阶段若只做桌面账号密码登录，此项可暂不接；如确需桌面第三方登录，应先明确回跳与设备会话契约，不直接把旧 Token 当成桌面会话。

### 4.8 登录联调易错项与失败处理

| 场景 | 当前结果/原因 | 前端动作 |
| --- | --- | --- |
| 原验证码错误、过期或已消费 | 旧 CommonException，消息通常为“验证码错误” | 保留用户名、重新获取图片并清 captcha；不无限重放同验证码 |
| 原用户名未注册 | 旧错误消息“当前用户名暂未注册！” | 显示服务端可公开的说明，提供已确认可用的注册入口 |
| 原密码错误 | 旧错误消息“用户名或密码错误” | 停止自动重试，刷新验证码 |
| 原 refresh_token 无效/过期 | 旧业务码 400（REFRESH_TOKEN_INVALID） | 停止连接和刷新，进入登录 |
| 桌面凭证错误、账号禁用 | AUTH_REQUIRED | 按桌面会话错误处理；不跳到旧刷新链 |
| 本人资料响应 code=401 或无有效用户数据 | Token 无效或未建立认证上下文 | 即使 HTTP 200 也不能恢复为已登录 |
| 同时出现下划线和驼峰 Token 字段假设 | 旧/新登录响应解析混用 | 两套 adapter 显式映射，禁止使用“随便取一个字段”的隐式兼容 |

建议优先验收桌面主链：登录 → 本人资料 → 会话列表 → WS → 刷新 → 重新连接 → 重启恢复 → 注销。若还需保留原登录页，则另验验证码消费、旧刷新与旧退出；两套测试分别记录。

## 5. 阶段 B：会话和消息

### 5.1 会话列表与详情

| 方法与路径 | 参数 | 返回 |
| --- | --- | --- |
| `GET /im/v1/conversations` | query：cursor?、limit?、filter? | `CursorPage<ConversationView>` |
| `GET /im/v1/conversations/{roomId}` | path：roomId | `ConversationView` |

列表示例：`GET /im/v1/conversations?limit=20&filter=ALL`。

filter 契约有 `ALL / UNREAD / AWAITING_REPLY`，但当前 Service 仅特殊处理 UNREAD；**AWAITING_REPLY 没有独立筛选实现**。列表置顶优先、活跃时间倒序。当前没有在 SQL 排除 hidden，会返回隐藏会话；客户端按 hidden 处理显示。

```json
{
  "items": [{
    "roomId": "20001",
    "roomType": "PRIVATE",
    "membershipStatus": "ACTIVE",
    "membershipVersion": "1",
    "latestMessageSeq": "42",
    "roomEventWatermark": "45",
    "readSeq": "40",
    "minVisibleSeq": "0",
    "pinned": false,
    "muted": false,
    "hidden": false,
    "lastMessage": null,
    "unreadCount": 2
  }],
  "nextCursor": null,
  "hasMore": false,
  "upperBound": null
}
```

lastMessage 实际可返回 MessageView；此处省去正文。当前 unreadCount 按 `latestMessageSeq - max(readSeq,minVisibleSeq)` 计算，不代表精细的逐消息接收/已读回执。

### 5.2 置顶、免打扰、隐藏

`PATCH /im/v1/conversations/{roomId}/preferences`。

```json
{
  "pinned": true,
  "muted": false,
  "hidden": false,
  "clientMutationId": "41d715a0-de20-4ccd-815b-6adfe22c21a3"
}
```

三项布尔字段可按需提交，未提交或 null 的项保留原值；clientMutationId 必填。成功 HTTP 200，返回更新后的 ConversationView。相同 mutationId 的同一请求可重试，改变请求内容时使用新 mutationId。

### 5.3 个人清空历史

`POST /im/v1/conversations/{roomId}/clear`。

```json
{ "clientMutationId": "8396175d-c132-45da-a86d-d2d050b4c065" }
```

成功 204。仅推进本人 minVisibleSeq，不删除其他人的消息；空房间边界为 `"0"`。成功后重取会话详情/历史，清除当前本地可见历史，保留后续新消息；不要调用旧物理删除/清空入口代替。

### 5.4 显式已读

`POST /im/v1/conversations/{roomId}/read`。

```json
{ "messageSeq": "42" }
```

成功 204，不要求 clientMutationId，readSeq 单调推进。只在窗口有效、当前房间且消息真实可见时节流提交，不能上报未来序号或用 messageId 代替 messageSeq。

历史/搜索/单条查询不更新已读。新发送链会推进发送者自身 readSeq。当前未看到该 read 接口主动广播 MESSAGE_READ，不能把本地已读成功解释为对方已收到回执。

### 5.5 历史与单条定位

| 方法与路径 | 参数 | 返回 |
| --- | --- | --- |
| `GET /im/v1/rooms/{roomId}/messages` | query：cursor?、limit? | `CursorPage<MessageView>`，倒序 |
| `GET /im/v1/rooms/{roomId}/messages/{messageId}` | path：roomId、规范 messageId | `MessageView` |

首屏不传 cursor，下一页传 nextCursor。失败保留当前游标和已加载消息。单条定位仅返回一条消息，没有 around-message 上下文接口；搜索跳转可在已加载消息定位，未加载时做有限加载或展示单条详情，不伪造完整上下文。

### 5.6 HTTP 发送文本

`POST /im/v1/messages`。

```json
{
  "roomId": "20001",
  "clientMessageId": "be032ccd-2031-4500-b0fb-1185dddfbf65",
  "kind": "TEXT",
  "body": { "text": "你好，这是一条联调消息。" }
}
```

成功 HTTP 200，**直接返回 MessageView，不是 AckPersisted**：

```json
{
  "roomId": "20001",
  "messageId": "1990000000000000101",
  "messageSeq": "43",
  "messageVersion": 1,
  "clientMessageId": "be032ccd-2031-4500-b0fb-1185dddfbf65",
  "fromUserId": "10001",
  "kind": "TEXT",
  "status": "NORMAL",
  "body": { "text": "你好，这是一条联调消息。" },
  "replyToMessageId": null,
  "createdAt": "2026-11-28T02:10:00Z",
  "recalledAt": null
}
```

服务从认证上下文确定 fromUserId，不传 userId/fromUserId 冒充发送人。新发送按 roomId 寻址，私聊也传房间 ID，不沿用旧 WS 的“对方用户 ID”。

发送幂等范围为 `(roomId, fromUserId, clientMessageId)`；同一逻辑消息重试保持 body/kind/replyToMessageId 不变，重复请求回放同一消息。同键不同正文返回 IDEMPOTENCY_CONFLICT。UI 编辑后重新发送属于新消息，应生成新 clientMessageId。

### 5.7 代码、附件和引用

代码消息替换 kind/body：

```json
{
  "roomId": "20001",
  "clientMessageId": "72ab635a-69b4-4082-9a15-237c9009cc9f",
  "kind": "CODE",
  "body": { "language": "typescript", "code": "const ready = true" }
}
```

图片/文件消息先上传，再引用响应中的 attachmentId：

```json
{
  "roomId": "20001",
  "clientMessageId": "a10aa68f-e8e7-4ee1-b085-c5382a2190aa",
  "kind": "FILE",
  "body": {
    "attachments": [{
      "attachmentId": "att_1990000000000000201",
      "name": "联调说明.pdf",
      "mimeType": "application/pdf",
      "sizeBytes": 1024,
      "sha256": "<上传响应中的 sha256>"
    }]
  }
}
```

IMAGE 使用同样附件结构，kind 改为 IMAGE。正文元数据以服务端上传结果为准；附件必须 READY 且属于当前发送者。不要传 objectKey、本机文件路径或任意公开 URL。

| kind | 当前校验/使用约定 |
| --- | --- |
| TEXT | text 非空，最多 1024 个 Java UTF-16 单元 |
| CODE | code 非空，最多 20000 个 Java UTF-16 单元；language 可选 |
| IMAGE / FILE | 新客户端使用 attachments，最多 9 项；每项 attachmentId 非空 |
| SYSTEM | 当前 codec 可接受，但仅服务端组合使用；客户端不要主动发送 |
| RECALL_LEGACY / VOICE_LEGACY / VIDEO_LEGACY | 可出现在兼容历史中，新发送入口禁止使用 |

服务为兼容旧客户端允许 IMAGE/FILE 使用 body.text，但桌面新链不使用该分支。

引用时在 SendMessage 顶层传 `replyToMessageId`，值为规范 messageId。**当前历史/单条查询及幂等回放的 MessageView 构造会把该字段设为 null**，引用闭环尚需补齐；不把“发送参数被接受”视为引用持久化展示验收完成。

### 5.8 搜索

`GET /im/v1/rooms/{roomId}/search?q=<URL编码关键词>&cursor=<可选>`。

返回 CursorPage<MessageView>，固定每页 20 条，当前不接收 limit。关键词不能为空。换关键词重置 cursor；当前搜索仅针对该房间可见消息，不是全局搜索。

### 5.9 撤回

`POST /im/v1/rooms/{roomId}/messages/{messageId}/recall`。

```json
{ "clientMutationId": "15b346dc-9c90-4cab-9645-c311fe38aff5" }
```

仅本人发送且 2 分钟内可撤回，成功 200 返回 MessageView，status=RECALLED、kind=RECALL_LEGACY、正文清空、messageVersion 增加并带 recalledAt。已撤回消息再次调用返回现状。clientMutationId 当前要求非空，但没有完整接入通用 im_command 回放，不假定所有撤回幂等冲突行为已实现。

前端按 messageVersion 合并，同版本允许补充字段，旧版本不能覆盖更高版本撤回。当前撤回写入 im_event，但 HTTP 撤回路径没有直接实时广播，跨端何时可见需重新查询验证。

## 6. 私有附件上传、文件列表与下载

### 6.1 上传

`POST /oss/im/v1/attachments`，Authorization，multipart/form-data，唯一文件字段名 **file**。

```text
file: <二进制文件>
```

成功 200 返回 AttachmentView：

```json
{
  "attachmentId": "att_1990000000000000201",
  "name": "联调说明.pdf",
  "mimeType": "application/pdf",
  "sizeBytes": "1024",
  "sha256": "<服务端计算的 SHA-256>",
  "status": "READY"
}
```

应用层默认上限 50 MiB（52428800 字节），部署可修改；实际还受 Spring multipart、网关和代理限制，不能仅按默认值认定大文件可用。空文件被拒绝。成功后没有公开下载 URL；先发送附件消息，其他房间成员才通过聊天侧鉴权入口下载。

目前没有对外分片/续传/服务端取消接口。客户端可中止请求，但不能因此宣称服务端已清理附件。上传进度不等于消息已发送。

### 6.2 会话文件列表

`GET /im/v1/rooms/{roomId}/files` → CursorPage<AttachmentView>。

当前最多读取最近 100 条引用再做可见性过滤，nextCursor=null、hasMore=false，无 cursor/limit 参数。条数可能少于 100，不能宣称全历史群文件分页已经支持。

### 6.3 下载与图片预览

`GET /im/v1/rooms/{roomId}/attachments/{attachmentId}/content`。

携带 Authorization。成功 200 返回二进制，Content-Type 为文件 MIME，并设置 Content-Disposition/Content-Length。校验房间成员、消息附件引用、个人可见范围及未撤回状态，不能通过只知道 attachmentId 绕过授权。

浏览器预览可经 fetch/Axios 带认证获取 Blob，再用 object URL 展示，销毁时 revokeObjectURL。Electron 由主进程下载/桥接，不把 Token 拼到 renderer 的 img URL。

后端需配置共享目录或 OSS 内部内容代理与内部鉴权。当前远程代理分支会整段读取到 byte[]，没有在此处看到 Range/续传实现；大文件性能不能据文档视为已验收。`/internal/im/v1/...` 仅服务间使用，前端不直调。

## 7. WebSocket v2 接入

### 7.1 握手与心跳

当前 Netty 路径：

```text
ws://127.0.0.1:9000/ws?accessToken=<URL编码Token>&sessionId=<URL编码sessionId>&deviceId=<URL编码deviceId>
```

accessToken 必须在查询参数中，当前 AuthHandler 未实现通过 Authorization header 取 WS Token；sessionId/deviceId 当前为可选绑定字段，客户端应传真实值。生产用 WSS，日志屏蔽完整鉴权 URL。握手未授权返回 HTTP 401 并关闭，不会返回 v2 ERROR 帧。

握手成功后不需要旧 LOGIN/AUTHORIZE 业务帧；收到 socket open 即可发送 v2 帧。服务端 50 秒读空闲关闭连接，客户端建议每 20 秒发送 PING，并配置 PONG 超时与退避重连；20 秒是客户端建议，不是服务端硬编码要求。

```json
{
  "version": 2,
  "requestId": "46fa3cba-95ba-47d7-a540-4c1ab58de15e",
  "type": "PING",
  "data": {}
}
```

服务返回同 requestId、type=PONG、data.ts=ISO 时间。PONG 不能作为凭证仍有效的证明：当前发送 MESSAGE_SEND 时重新校验令牌缓存，PING 没有执行同样的凭证复查。

### 7.2 发送与持久化确认

```json
{
  "version": 2,
  "requestId": "79a7fe48-73ca-4f73-8916-6a6bb8319d0b",
  "type": "MESSAGE_SEND",
  "data": {
    "roomId": "20001",
    "clientMessageId": "be032ccd-2031-4500-b0fb-1185dddfbf65",
    "kind": "TEXT",
    "body": { "text": "你好，这是一条联调消息。" }
  }
}
```

data 必须是对象，不要 JSON.stringify 成旧协议字符串。HTTP 和 WS 共用发送命令服务及消息幂等键，但正常发送选一个通道，不能无条件双发。

```json
{
  "version": 2,
  "requestId": "79a7fe48-73ca-4f73-8916-6a6bb8319d0b",
  "type": "MESSAGE_ACK",
  "data": {
    "stage": "PERSISTED",
    "roomId": "20001",
    "clientMessageId": "be032ccd-2031-4500-b0fb-1185dddfbf65",
    "messageId": "1990000000000000101",
    "messageSeq": "43",
    "createdAt": "2026-11-28T02:10:00Z"
  }
}
```

PERSISTED 表示数据库提交；**不表示接收方在线、已投递或已读**。此语义与旧前端方案中的“仅入队 ACK”不同，不能混用。

### 7.3 实时消息事件

```json
{
  "version": 2,
  "type": "MESSAGE_CREATED",
  "scope": "ROOM",
  "scopeId": "20001",
  "data": {
    "roomId": "20001",
    "messageId": "1990000000000000101",
    "messageSeq": "43",
    "messageVersion": 1,
    "clientMessageId": "be032ccd-2031-4500-b0fb-1185dddfbf65",
    "fromUserId": "10001",
    "kind": "TEXT",
    "status": "NORMAL",
    "body": { "text": "你好，这是一条联调消息。" },
    "createdAt": "2026-11-28T02:10:00Z"
  }
}
```

当前广播给本节点在线房间 ACTIVE 成员，包括发送者连接。ACK、HTTP 响应、MESSAGE_CREATED、历史均可能包含同一消息，应按规范 messageId 和发送幂等关联去重，不按正文去重；消息 Vue localKey 保持稳定。

**当前发送事件的 eventId/eventSeq 传入 null，codec 通常省略它们**。虽然完整契约定义了持久化事件标识，前端不能依赖当前帧完成事件游标同步。暂以 messageId/messageVersion 合并，重连重新查询会话与当前房间历史。

### 7.4 错误帧

```json
{
  "version": 2,
  "requestId": "79a7fe48-73ca-4f73-8916-6a6bb8319d0b",
  "type": "ERROR",
  "error": {
    "code": "FRIENDSHIP_REQUIRED",
    "message": "private room inactive",
    "requestId": "79a7fe48-73ca-4f73-8916-6a6bb8319d0b",
    "retryable": false
  }
}
```

客户端保留 requestId → 待发送消息的映射；解析失败时 requestId 可能缺失。AUTH_REQUIRED/SESSION_EXPIRED 等进入统一会话失效流程。

Outbox 建议：queued → sending → persisted；HTTP MessageView 或 PERSISTED ACK 到达均可确认落库。超时先标 unknown，禁止用新 clientMessageId 盲目重发；恢复后可用原 clientMessageId 和完全相同内容重试，由服务端幂等防重。不要把旧 accepted=仅入队状态直接套到新 ACK。

### 7.5 当前实时能力边界

- 已看到 PING/PONG、MESSAGE_SEND/MESSAGE_ACK/ERROR、MESSAGE_CREATED 本节点在线推送。
- 未看到完整事件发件箱发布器、跨节点 v2 投递和 Bootstrap/增量 HTTP 实现。
- 撤回虽然持久化事件，但当前接口未直接广播；read/preferences/clear 也未看到对应实时广播。
- SESSION_REVOKED 不应假定会立即推送；主动发送时会复查 Token，PING 仍可能成功。
- 旧 WS 仍共用端口，好友申请处理等旧链可能推送数字 type 帧。按 version/type 分流，旧事件只进入明确适配器，不能当 v2 MessageView 合并。

## 8. 联系人、好友申请和群管理的旧接口适配

本节路径均需要聊天服务 context-path `/devSphere`，统一 Authorization；成功为 `{code:200,msg,data}`。这些旧接口存在，不等于已经满足新接口的权限、幂等、messageSeq 和事件约束。

### 8.1 联系人与好友

| 功能 | 方法与 Controller 路径 | 请求 | data |
| --- | --- | --- | --- |
| 联系人列表 | `POST /chat/friend/list/vo` | 无必填 body | FriendContentVo[] |
| 搜索可添加对象 | `POST /chat/search/addable` | JSON `{query:string}` | AddFriendVo，单个对象 |
| 申请好友 | `POST /notice/add/friend` | JSON `{userId:string,remark?:string}` | boolean |
| 修改备注 | `PUT /friend/remark` | JSON `{friendId:string,remark:string}` | 通常 null |
| 删除好友 | `DELETE /friend/delete` | **JSON body** `{friendId:string}` | 通常 null |
| 旧房间展示资料 | `GET /chat/room/detail` | query roomId | RoomVo |

联系人列表结构：

```json
{
  "code": 200,
  "msg": "success",
  "data": [{
    "type": 2,
    "typeName": "好友",
    "content": [{
      "roomId": "20001",
      "uid": "10002",
      "avatar": "<头像地址>",
      "name": "示例联系人"
    }]
  }]
}
```

type=1 群聊、2 好友；显示分组名取服务返回。uid 不能跨群聊/好友无条件解释为用户 ID。FriendVo 没有独立 remark 字段。

AddFriendVo：`roomId?`、`uid?`、`avatar`、`name`、`friendTarget`、`type`。friendTarget=1 已加入、2 未加入；type=1 群聊、2 用户。搜索返回群时不能拿群 roomId 调“添加好友”接口。备注最大 50 字符。

RoomVo：`id`（房间 ID，**不是 roomId 字段**）、`type`、`activeTime`、`content`、`roomName`、`avatar`、`userId`、`unreadNum`、`memberCount`。私聊 userId 为对方用户，群聊为群主。该接口用于补齐标题/头像；新消息/未读状态以新会话链统一管理，避免双 Store。

### 8.2 申请通知

| 功能 | 方法与 Controller 路径 | 请求 | data |
| --- | --- | --- | --- |
| 通知列表 | `GET /notice/messageNotice/list` | 无 | NoticeMessageVo[]，当前无分页 |
| 通知数量 | `GET /notice/messageNum` | 无 | `{noticeNum:number|string}` |
| 通知已读 | `GET /notice/messageNotice/read` | query `id` | boolean；虽是 GET，**会修改状态** |
| 接受/拒绝 | `POST /notice/messageNotice/handle` | 见下方 JSON | string，例如“已同意” |

```json
{ "id": "30001", "noticeType": 3, "processResult": 1 }
```

noticeType=1 系统、2 群、3 好友；processResult 请求为 1 同意、2 拒绝。NoticeMessageVo 包括 `id/userId/noticeType/title/readTarget/processResult/noticeContent/avatar/name/createTime`。readTarget=0 未读、1 已读。

**响应 processResult 是字符串**，Service 新申请存 `"0"`，处理后存“已同意/已拒绝”文本，不能强制当数字枚举。处理成功后刷新通知、联系人、会话并获取新 roomId；服务可能创建旧欢迎消息及推送旧 WS 帧，不能依赖其具备新 messageSeq。

必要时连接旧 `GET /notice/userConnect` SSE 作为刷新通知列表的提示，Token 仅由主进程处理。旧 SSE 没有本次新 v2 事件游标保障，不能当可靠增量消息通道；实现应集中启停和清定时器，避免多处重复连接。若暂不接 SSE，可明确采用通知列表刷新，勿虚构实时申请推送完成。

### 8.3 群管理

| 功能 | 方法与 Controller 路径 | 请求 | data |
| --- | --- | --- | --- |
| 建群 | `POST /chat/group/create` | `{name:string,userIds:string[]}` | RoomVo，取 data.id 作为新 roomId |
| 建群备用入口 | `POST /group/create` | 同上 | 同一旧服务，不要两个入口同时调用 |
| 群资料 | `GET /group/detail` | query roomId | `{roomId,name,avatar,ownerId,memberCount}` |
| 群成员 | `GET /group/members` | query roomId | `[{uid,username,avatar,isOwner}]` |
| 修改群名 | `PUT /group/update` | `{roomId:string,name:string}` | 通常 null |
| 邀请成员 | `POST /group/invite` | `{roomId:string,userIds:string[]}` | 通常 null |
| 移出成员 | `POST /group/kick` | `{roomId:string,uid:string}` | 通常 null |
| 退出群 | `POST /group/quit` | **query roomId** | 通常 null |

群名非空、最大 16 字符；建群 userIds 至少两位其他用户，服务追加本人。当前 DTO 没有创建头像、群公告等字段。isOwner=0/1，最终权限按服务端结果处理。

旧 Controller 的 Java Long 参数在前端仍传十进制字符串，避免 JS 精度损失；当前 Jackson 一般可转换，最终用真实请求核实，不能为了迎合 DTO 而在前端 Number(id)。

**混用限制：** 当前建群、关系变更和群欢迎消息仍直接走旧持久化路径，未全部写入新 server_msg_id/room_seq/事件链。新群与新成员能否立即用于 `/im/v1` 的完整操作，应列为双账号联调必测；不能把旧接口 HTTP 成功视为新状态链已完全一致。旧删除好友涉及共享关系/房间处理，应使用专门测试账号验证其影响。

## 9. 错误处理速查

下表 HTTP 状态来自新业务异常处理器；认证过滤器返回旧封装的例外见 §3.1。

| code | 常见 HTTP 状态 | 前端处理 |
| --- | --- | --- |
| AUTH_REQUIRED / SESSION_EXPIRED / SESSION_REVOKED | 401 | 统一认证恢复；无法恢复则停止连接、清账号内存、进入登录 |
| SESSION_NOT_FOUND | 404，桌面认证 | 设备会话不存在/已撤销，刷新列表；不假定重复撤销必成功 |
| ROOM_ACCESS_DENIED / FRIENDSHIP_REQUIRED | 403 | 终止发送，更新关系或成员状态，不盲目自动重试 |
| MESSAGE_NOT_FOUND | 404 | 消息不存在或对当前用户不可见 |
| MESSAGE_RECALL_EXPIRED | 400 | 关闭当前撤回动作，说明窗口已过 |
| ATTACHMENT_NOT_FOUND | 404 | 附件不存在 |
| ATTACHMENT_ACCESS_DENIED | 403 | 无权限下载/引用，不换公开 URL 绕过 |
| ATTACHMENT_NOT_READY | 400 | 等待或重新上传，不标已发送 |
| IDEMPOTENCY_CONFLICT | 消息域 400；桌面刷新域 409 | 消息冲突不重试；刷新冲突按当前 retryable 和会话状态处理 |
| INVALID_CURSOR | 400 | 保留已展示数据，明确重置/重新加载，不伪装无更多 |
| SYNC_RESET_REQUIRED | 400 | 游标失效需重建该查询；当前没有已实现的同步 reset 接口 |
| VALIDATION_FAILED | 400 | 检查必填、UUID、长度、kind/body |
| RATE_LIMITED | 429 | 根据 retryable 退避；不假定一定有 Retry-After |
| SERVICE_UNAVAILABLE | 503；未捕获异常可能 500 | 保留待处理状态，带 requestId 定位，幂等写入受控重试 |
| UNKNOWN_FRAME_TYPE / UNSUPPORTED_PROTOCOL_VERSION | WS ERROR | 检查 version/type，当前入口分流规则下并非所有错误版本都必返该帧 |

错误枚举存在不等于所有分支都已按契约实现。例如部分 ID 非法参数或框架解析异常可能进入通用 500/其他响应。边界层应兼容未知错误，并保留 HTTP 状态与脱敏后的 requestId；不要将服务端 SQL、堆栈或原始内部错误直接显示给用户。

## 10. 推荐联调顺序与操作示例

先在联调环境确认网关/直连地址、服务部署版本、两个测试账号及已存在的私聊房间。以下 PowerShell 使用 `curl.exe`，避免 Windows PowerShell 的 curl 别名；环境变量仅为示例，Token 不提交仓库。

```powershell
$imBase = 'http://127.0.0.1:8088/devSphere/im/v1'
$sessionBase = 'http://127.0.0.1:8071/auth/auth/desktop/v1/sessions'
$uploadUrl = 'http://127.0.0.1:8083/oss/oss/im/v1/attachments'

# 登录 JSON 使用自己的测试账号生成；不要提交此本地文件。
# {"username":"...","password":"...","deviceId":"...","deviceName":"Windows Desktop"}
curl.exe --request POST "$sessionBase/login" `
  --header 'Content-Type: application/json' `
  --data-binary '@desktop-login.local.json'

# 将返回凭证保存在本地安全位置；以下读取已由你设置的临时环境变量。
$imToken = $env:IM_ACCESS_TOKEN
curl.exe --get "$imBase/conversations" `
  --header "Authorization: Bearer $imToken" `
  --data-urlencode 'limit=20' --data-urlencode 'filter=ALL'

# JSON 发送文件内容使用 §5.6 示例，替换为真实 roomId 并生成新的 clientMessageId。
curl.exe --request POST "$imBase/messages" `
  --header "Authorization: Bearer $imToken" `
  --header 'Content-Type: application/json' `
  --data-binary '@im-send.local.json'

# 用真实文件；不要把整个安装/上传/下载链误认为只读检查。
curl.exe --request POST "$uploadUrl" `
  --header "Authorization: Bearer $imToken" `
  --form 'file=@D:/test/im-sample.pdf'
```

推荐按以下顺序记录真实结果，不在文档示例中填入真实密码或 Token：

1. A 账号桌面登录 → 本人资料 → 重启恢复 → access/refresh 轮换 → 旧 access 失效后的 WS 重连。
2. 设备列表与单设备撤销，确认另一设备独立有效；记录当前没有即时撤销事件的边界。
3. 获取会话及标题/头像资料 → 历史 → 确认单纯查询不会改 readSeq → 可见后显式已读。
4. A 发 HTTP 文本，B 用 v2 WS 接收；A/B 查询同一 messageId/messageSeq。
5. A 改用 WS 发文本，检查 PERSISTED ACK；同 clientMessageId 重试不新增消息，改正文同键应冲突。
6. CODE、图片、文件：上传 READY → 消息引用 → B 鉴权预览/下载 → 文件列表。测试无权限下载失败。
7. 搜索、单条定位、本人 2 分钟内撤回、超时撤回、对方撤回失败；分别记录本机更新与跨端刷新结果。
8. 置顶/免打扰/隐藏/个人清空，刷新验证持久化，确认个人清空不影响 B。
9. 好友申请/接受/拒绝、建群、成员管理，核对旧接口产生的数据在新会话与消息链中是否一致。
10. 断线、ACK 丢失、历史请求失败、换号；保留 Outbox 和游标，验证旧账号异步响应不污染新账号。

没有增量 API 时，重连只重取会话和必要的当前房间历史；不要无界扫描所有房间或宣称离线撤回、权限变化都已可靠补偿。

## 11. 前两个阶段的待确认与阻塞清单

| 项目 | 当前证据/限制 | 前端处理/后端接入条件 |
| --- | --- | --- |
| 实际网关根地址 | 动态路由未在本次运行核对；认证/OSS 直连存在重复前缀 | 联调前确认完整 URL，不把静态推导标为验证成功 |
| 服务版本与迁移 | 实现包含未提交工作区文件；迁移脚本存在不等于目标库已执行 | 确认部署包含新 Controller 与必要 schema/回填 |
| 新旧联系人/群链一致性 | 新 `/contacts`、`/groups` 未实现；旧关系及系统消息未全面适配新序号 | adapter 隔离，双账号检查数据一致性；完整阶段 B 验收受此限制 |
| 会话展示字段 | 新 ConversationView 无 name/avatar/peerUserId | 旧资料补充；后续可由服务端扩展稳定展示视图 |
| 待回复筛选 | AWAITING_REPLY 尚无独立实现 | 禁用或标记未支持，不能显示 ALL 冒充待回复 |
| 会话分页 | 当前以置顶/活跃时间作为边界，未看到相同时间下 roomId 的稳定补充边界 | 测试同时间多会话翻页，必要时后端补稳定排序，不能宣称绝不漏项 |
| 引用回复 | 查询与回放 view 未恢复 replyToMessageId | 保留发送模型，但引用显示闭环待修复 |
| 撤回/已读/偏好实时事件 | 写入和广播链不完整 | 本机响应更新与跨端重查分开记录 |
| 可靠事件同步 | eventId/eventSeq 为空；Bootstrap/增量 Controller 缺失 | 不据当前 WS 宣称可靠离线补偿或多节点完成 |
| 设备撤销 | 撤销缓存已实现，主动推送失效未见完整闭环 | 401/发送失败统一处理；PONG 不证明会话有效 |
| 附件链部署 | 依赖私有存储、元数据与内部鉴权配置 | 前端不接内部接口，后端确认服务间连通及大文件限制 |
| 文件分页/下载续传 | 列表最多 100 条，未见完整 Range/续传 | 明确产品限制，不伪造无限分页和断点续传 |
| 真实联调 | 本次仅文档编写与静态核对 | 上述检查清单执行后才记录真实通过项 |

## 12. 源码与契约索引

以下路径相对仓库根目录，便于后端查证；前端接入以本次部署的真实响应为最终运行证据。

| 来源 | 路径 |
| --- | --- |
| 前端阶段 A/B | `frontend-electron-im-refactor-plan.md` §16 |
| 后端阶段一/二 | `backend-electron-im-refactor-plan.md` §17 |
| OpenAPI（含实现状态） | `docs/im/contracts/http-api.yaml` |
| 早期 WS 契约 | `docs/im/contracts/ws-protocol.md` |
| 桌面认证 Controller/Service/DTO | `shutu-auth/shutu-auth-server/src/main/java/com/shutu/im/desktop/`；`.../model/dto/DesktopSessionDTO.java` |
| 当前用户资料 | `shutu-auth/shutu-auth-server/src/main/java/com/shutu/controller/SysUserController.java` |
| 原验证码/账号登录/刷新/退出 | `shutu-auth/shutu-auth-server/src/main/java/com/shutu/controller/LoginController.java`；`.../model/dto/LoginDTO.java`；`.../model/dto/UserTokenDTO.java` |
| 原验证码消费/旧 Token 生命周期 | `shutu-auth/shutu-auth-server/src/main/java/com/shutu/service/Impl/CaptchaServiceImpl.java`；`.../service/Impl/SysUserTokenServiceImpl.java` |
| 注册/修改密码 | `shutu-auth/shutu-auth-server/src/main/java/com/shutu/controller/SysUserController.java`；`.../model/dto/SysUserDTO.java`；`.../model/dto/PasswordDTO.java` |
| 第三方登录/票据兑换 | `shutu-auth/shutu-auth-server/src/main/java/com/shutu/oauth/controller/OAuthController.java` |
| 原前端登录调用 | `dev-sphere-frontend-main/src/services/authService.ts`；`.../src/components/auth/LoginForm.vue` |
| 新 HTTP Controller/异常 | `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/im/web/` |
| 新消息/会话/附件业务 | `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/im/application/` |
| 请求/视图/校验/错误/游标 | `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/im/protocol/` |
| WS v2 处理与广播 | `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/im/ws/ImWsV2Service.java` |
| WS 握手/分流/端口/空闲 | `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/websocket/Handler/`；`.../websocket/NettyServer.java` |
| 旧联系人/群/通知接口 | `devSphere-chat/devSphere-chat-server/src/main/java/com/shutu/controller/{Chat,Friend,GroupChat,NoticeMessage}Controller.java` |
| 私有附件上传 | `shutu-module/shutu-oss/shutu-oss-server/src/main/java/com/shutu/im/attachment/` |
| Token 提取/过滤/认证失败 | `shutu-commons/shutu-commons-security/src/main/java/com/shutu/commons/security/{utils,filter,exception}/` |
| 旧 Result 与 Long 序列化 | `shutu-commons/shutu-commons-tools/src/main/java/com/shutu/commons/tools/utils/Result.java`；`.../config/WebMvcConfig.java` |
| 本地 context-path/端口 | 各服务 `src/main/resources/bootstrap.yml`；聊天 `application-instance1.yml` |

交付联调结果时，应分别列出真实通过接口、旧链兼容通过项、未实现契约、服务配置缺口和复现步骤。本文示例不构成这些项目已通过的证明。
