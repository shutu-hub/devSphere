# Design

## Context

参见 [proposal](proposal.md)、[react-chat spec](specs/react-chat/spec.md) 与 [identity-user-lookup spec](specs/identity-user-lookup/spec.md)。S1 已建立无框 Electron 窗口、严格 CSP/CSP 哈希、sandbox/contextIsolation、窄 preload 和安全/导航拒绝；S2 已把 Identity access/refresh token 保存于 Main 内存并提供真实 auth IPC；S3–S5 已实现真实房间/成员/消息/恢复后端和双 Gateway/单 Router。当前 renderer 只有 auth 页面和技术空态，Main 仅允许固定健康/认证请求；renderer 在打包模式下 `connect-src 'none'`，不能直接访问业务 HTTP/WS。P1 的 S6 需要在不放宽该安全边界的前提下完成真实聊天页，并补齐 S1 shell 的产品面与 S1/S2 回归。

现有 Identity 只提供按 UUID 读取资料和内部批量接口，没有给客户端按用户名选择会话对象的路径；现有 `GET /v1/rooms` 也不是为“全量恢复目录”设计的稳定 keyset 来源。S6 以 `/v1/sync` 的目录/控制合同作为房间可见集合来源，以单个精确用户名接口解决建房/加成员的身份解析，不实现联系人、模糊搜索或 Social。

## Goals / Non-Goals

**Goals:**

- 在真实 Electron 应用内实现 S6 的房间/成员/聊天/待发/同步/重连/退出闭环，所有网络仍由 Main 持有，renderer 不接触长期 token。
- 让正式实体只存在于一个 TanStack QueryClient 中；Zustand 只承载本地交互与待发展示；IndexedDB 只持久化账号隔离的待发记录。
- 落地 S5 客户端合同：opaque sync token 不解析、控制/目录与房间内容进度独立、history baseline/after_change、分域 reset、独立校准和有界缓冲/预算。
- 以真实 Rust/PostgreSQL/Redis/NATS、真实 Electron 和真实打包入口验证 S6，不用 mock 业务页面。
- S1 的 CSP/导航/新窗/权限/IPC 可信 frame/窗口和 S2 的认证刷新/撤销/退出边界保持不退化。

**Non-Goals:**

- 不实现消息编辑、文件/图片/语音、通知、Social/好友/联系人搜索、RTC、生产部署、签名或归档。
- 不把 `/v1/sync` 变成 Universal Sync 引擎；不新增业务表、迁移、Realtime 业务库或第二份正式实体缓存。
- 不增加用户列表/模糊搜索；精确用户名解析只供真实建房/成员选择使用。
- 不在 S6 宣称 S7 的 1/5/10 持续负载、整链故障矩阵或最终独立验收完成。
- 不实现服务端逐成员已读回执 UI；P1 后端没有该事实，界面只表达当前用户真实已读位置/未读状态。

## Decisions

### D1. Main 持有网络；renderer 仍通过窄 IPC

**选择**：保留 renderer 的 CSP、sandbox、contextIsolation 和导航/新窗/权限拒绝不动。聊天 HTTP 和 WebSocket 实际连接都由 Main 发起；preload 只暴露受控 `chat.request`、`chat.realtime` 和 `auth.onExpired`（具体方法见下）。不把 access/refresh token 或 WS 票据交给 renderer，也不暴露通用 `ipcRenderer`。

**理由**：S1 的打包 CSP 是 `connect-src 'none'`，开发 CSP 也只允许 Vite 自身；若 renderer 直连业务端口，既要放宽 CSP，又要处理 Gateway 对 `file://` Origin 的边界。Main 是已经持有 token 的进程，天然是唯一网络边界。替代方案（renderer 直连 + 每次从 Main 取 ws-ticket）会扩大可直连源和浏览器 Origin 攻击面，未采用。

**HTTP 传输**：

- 将现有 `auth-policy.mjs` 的低层有界 JSON HTTP 传输抽成内部 helper，保留 auth 固定路径/64 KiB 响应/10 s deadline/无重定向/无重试契约；聊天包装层使用 2 MiB 响应、64 KiB 请求体、15 s deadline、无重定向/无自动重试。`identityRequest` 的固定路径安全语义不得改变。
- `chat.request({ method, path, query, body? })` 只允许以下外部真实路由；`query` 只允许对应参数白名单，拒绝未知参数、重复参数、路径穿越、编码斜杠/点段和任意 host：

| 服务 | 方法与路径 | 允许 query |
|---|---|---|
| Identity | `GET /v1/users/by-username/{username}` | 无 |
| Identity | `GET /v1/users/{user_id}` | 无 |
| Collaboration | `POST /v1/rooms` | 无 |
| Collaboration | `GET /v1/rooms/{room_id}/members`、`POST /v1/rooms/{room_id}/members` | GET 允许 `cursor`、`limit` |
| Collaboration | `DELETE /v1/rooms/{room_id}/members/{user_id}` | `expected_epoch` |
| Collaboration | `PATCH /v1/rooms/{room_id}/members/{user_id}` | 无（`expected_epoch` 在 body） |
| Collaboration | `GET /v1/rooms/{room_id}/messages`、`POST /v1/rooms/{room_id}/messages` | GET 允许 `before_seq`、`after_seq`、`after_change`、`limit` |
| Collaboration | `PUT /v1/rooms/{room_id}/read` | 无 |
| Collaboration | `POST /v1/rooms/{room_id}/messages/{message_id}/recall` | 无 |
| Realtime | `GET /v1/sync` | `since`、`limit` |

`POST`/`PATCH`/`PUT` 只接受 JSON 对象并按白名单大小/形状做基本校验；`DELETE` 不带 body。响应解析为 JSON（204 为 null）。不开放 `GET /v1/rooms`、`/internal`、`GET /v1/users/me` 或健康接口到聊天桥；健康仍走 S1 固定 IPC。Main 不解析消息/成员业务规则，只做路由、认证、大小/类型和错误投影。

- 错误统一为 `{code, message, status, request_id?}` 的稳定投影；传输/超时分别映射 `timeout`/`network_error`/`invalid_response`。renderer 不获得原始 header、DSN、堆栈或未校验响应。
- Chat 请求发现 401 时，Main 调用**单飞** refresh（与 `auth.me`/logout/WS 共用同一个 in-flight promise）并只重试原请求一次；refresh 失败且是 401/`invalid_refresh_token` 时才清除 token、关闭实时连接并向 renderer 发 `auth:expired`。依赖不可用不能当作会话过期。
- 所有聊天 HTTP/WS 连接由 Main 追踪；在 renderer 主 frame reload/导航、退出、窗口关闭和会话过期时 abort 在途请求并关闭连接；不得让旧请求晚到结果回写新账号。Main frame reload 保留仍可用的认证 token，由新 renderer 重新 `auth.me` 和恢复。
- 保留 S1 `checkHealth` 的固定服务/路径/并发/2 s/16 KiB 语义；S6 不把它并进聊天桥。

**Main/Preload API 冻结**：

- `window.syncwave.chat.request(input): Promise<ChatResult>`。
- `window.syncwave.chat.realtime.connect(): Promise<{connectionId, state}>`、`disconnect(): Promise<void>`、`onState(listener): () => void`、`onFrame(listener): () => void`。
- `window.syncwave.auth.onExpired(listener): () => void`。
- 事件含 Main 生成的 `connectionId`；状态事件是 `connecting/open/closed/error` 加可选 close code/reason，帧事件是原始文本文本帧（由 renderer 协议解析器校验）。不提供 WS send；S6 的发送/已读/撤回使用真实 HTTP，实时连接只负责接收 `message.created`/`message.updated` 等服务端帧。
- 主 frame 重载时 Main 关闭连接；renderer 不缓存旧 token/旧票据；StrictMode 的重复订阅只移除自己的 listener。

### D2. Main 的 WebSocket 传输与 renderer 连接生命周期

**选择**：Main 使用 Electron 当前内置 Node 24 的 WebSocket 客户端（已验证该运行时 `typeof WebSocket === 'function'`），从真实 Identity `POST /v1/auth/ws-ticket` 取得一次性票据，连接 `ws://<realtime-loopback>/ws?ticket=...`。Node WebSocket 不发送浏览器 Origin，Gateway 既有 loopback Origin 校验/无 Origin 语义保持不变；不新增 Gateway Origin 白名单。Main 最多保持一个当前账号连接，不自动重连；重连策略由 renderer 的独立会话运行时执行，从而保持主进程只做传输、业务策略留在 renderer。

**Renderer 会话运行时**：

- 模块级单例（不是 React 组件状态），以认证用户/会话生命周期启动和停止；`start` 对同一已运行账号幂等。React 的 effect 只订阅展示状态，不做连接的 mount/unmount 开关；StrictMode 双挂载不会产生第二个连接或第二个 timer。
- 用户选择/切换房间只改本地选中状态，不调用 connect/disconnect、不重连、不重签票据。
- 会话开始后先订阅 Main 的状态/帧并调用一次 connect，随后启动目录/房间协调器和独立校准 timer。正常 WS 帧立即按实体版本合并；在房间 history baseline 未建立或 after_change recovery 进行中，进入有界恢复缓冲（总上限 256 帧、1 MiB、30 秒），基线完成后按序 drain。溢出/超时取消受影响的恢复并保留旧 content token/旧可见缓存，不能部分推进；后续 sync/校准再补。正常已加载房间的 WS 帧不进入恢复缓冲。
- 异常关闭按 1s、2s、4s、8s、16s、30s（±20% 抖动、单次握手 10s 超时）最多 6 次自动重连；耗尽后进入真实离线状态并提供显式“重新连接”动作。认证终止（4401/会话过期）、不可恢复协议关闭不自动重摇；手动重连重置计数。重连成功立即触发 `/v1/sync` 和已加载房间恢复，不把重连变成消息重发。
- 退出、会话过期、账号切换、Main frame 重载、窗口关闭：递增 generation，清理 timer/request/订阅/连接并停止旧回调；旧 HTTP/promise 即使稍后返回也不能写新账号缓存或 IndexedDB。
- `auth:expired` 使 AuthGate 回到真实未认证/过期状态，停止会话并清空聊天 Query；不会伪造仍然登录。

**连接标识**：Main 每次 create 生成新的 `connectionId`，状态/帧事件携带该 id；renderer 忽略不属于当前 id/generation 的事件。Main 重复 connect 在同一打开/连接中状态下返回现有快照；关闭后重连才新建。Main 没有读取/解析消息内容来生成 UI 成功状态。

### D3. 单一 Query 缓存与数据模型

**选择**：正式实体全部放在 TanStack QueryClient；Zustand 只保留 `selectedRoomId`、草稿、弹窗/菜单本地状态、待发 UI 映射、连接/离线展示和会话 generation。Query 不使用默认窗口焦点/重连 refetch，所有聊天 query/mutation 均 `retry: false`；WS 合并不会触发逐条 sync。账号退出/切换时删除所有 `['chat', ...]` Query 数据和内存 pending，不能保留上一个账号的实体。

**Query 形状**：

- `['chat','rooms']`：`RoomSummary` 的规范化目录（按 id 保留实体，UI 按 `last_activity_at DESC, id` 展示）。由真实 `/v1/sync` 目录、真实 create 响应和纯合并函数更新；不把目录状态放到 Zustand。
- `['chat','rooms', roomId, 'messages']`：`{ byId, orderedIds, hasMoreOlder, nextBeforeSeq }`。`byId` 按消息 id 保存当前最高版本实体；`orderedIds` 只保存当前连续历史窗口显示顺序。history 负责扩展连续窗口；after_change 更新 `byId` 并只把高于当前窗口尾部的新消息加入有序窗口；对于窗口以下、尚未加载的旧消息更新保留在 `byId`，在历史页真正加载到它时由 version 守卫合并，避免把未加载中间历史挖空显示。UI 订阅 Query，不维护第二份消息数组。
- `['chat','rooms', roomId, 'members']`：真实成员分页（cursor/limit、nextCursor），按成员接口合并。
- `['chat','users', userId]`：真实公开资料；当前用户资料来自 auth 响应。按需为可见消息发送者、direct 房间对端和成员对话框取资料。`GET /v1/users/by-username/{username}` 只是解析入口，命中后写入对应 user profile query；不建立第二份用户实体。
- 房间摘要的 membership epoch/ACL、房间内容内容和用户资料分别由纯 reducer 归并；Zustand 中不出现可被当作服务端事实的对象。创建房间时 RoomDetail 作为真实响应种子，随后目录/控制/房间内容继续校正。
- direct 房间的对端名称从真实成员接口解析：active 成员中取非当前用户，再取 user profile；失败/加载/资料不可用显示真实状态，不伪造名字。房间列表不显示未由成员接口确认的伪成员。

**文件/模块边界**：

- `src/shared/api/chat.ts`：类型与 preload API 包装；
- `src/shared/realtime/protocol.ts`：严格帧 schema 校验；
- `src/features/chat/model/*.ts`：消息/房间/成员/待发/连接/同步纯状态函数，可被 Node 直接 type-strip 测试；
- `src/features/chat/session-runtime.ts`：连接、sync、恢复、缓存写入和 generation；
- `src/features/{rooms,chat}/`：React 页面与组件；
- `electron/chat-policy.mjs`、`electron/http-policy.mjs`：Main 传输与路由白名单。

### D4. 消息/房间合并与 epoch 规则

**消息合并**：同 id 仅接受更高 `version`；同版本幂等，不以迟到 history 覆盖更高版本。Tombstone 保留真实 id/room_seq/version/recalled_at 与无正文事实；较小版本不得把正文写回。最小 ACK 没有正文，不能被构造成 MessageView。`orderedIds` 仅通过 history 或 after_change 的连续新消息推进，不因任意旧版本更新制造空洞。

**房间摘要合并**：按当前 active membership 的 `membership_epoch` 和 `acl_version` 守卫：

- `epoch` 更高的摘要可替换成员/角色/最近可见摘要与自身状态；更高 epoch 重入必须清空该房间旧内容/token/Query 消息，重新读 history，旧 epoch 的迟到消息/摘要不能复活旧成员/旧房间关系。
- 同 epoch 下较旧 `acl_version` 不覆盖；`last_read_seq` 单调向前；`has_unread` 可由当前 `last_seq`/`last_read_seq` 和真实可见区间派生，不能由旧响应或本地待发伪造。
- 单个目录页缺席不删除房间；显式 `room.removed` 控制（其 epoch 不小于当前关系时）删除房间摘要和内容，保留该账号的未确认 pending。`room.added` 只标记/等待真实目录摘要，不从事件自造完整摘要。
- 正常目录轮不能因单页/单轮缺席直接删除；**仅** `reset_required/sync` 的明确重建路径在完整目录重建成功后移除当前不在目录中的旧房间（并保留 pending）。这是一条单独的 reset 语义，不能推广到普通缺页。
- `message.created`/`message.updated` WS 帧可更新 Query 中可展示的 `last_seq/last_message/last_activity_at` 和消息实体，但不更新 runtime 的目录摘要水位/after_change 对齐值；WS version/change_cursor 永远不能代替 S5 扫描位置。

上述纯 reducer 必须有正常/失败基线测试；消息迟到、tombstone、旧 epoch、重入、控制移除、单页缺席和目录 reset 是不同分支。

### D5. 目录/房间独立进度、opaque token 与校准

**Token 处理**：S5 token 是 opaque 值，客户端不 base64 解码、不读 payload、不构造；只保存在当前认证会话内存和对应请求结果中。token 进度推进仅发生在页面成功合并后；请求丢失/取消/非法响应保留旧 token。账号/会话变更清掉所有内存进度；renderer reload 从无 token 的首次同步重建，pending 不清。

**`/v1/sync` 协调器**：

- 单会话最多一个在途 sync；初始/重连/校准触发合并。首轮无 token；后续用最后成功 token。每轮最多 4 个 `limit=50` 页，读完一页合并控制/目录后才推进 token；`control.has_more` 与 `rooms.has_more` 同时 false 表示本轮页完成；下一轮由服务端 token 语义开启。页面预算用尽保留 token，后续 tick 继续，不重复控制/目录规则。
- 控制 `room.added`/`room.removed` 按 epoch 处理；目录摘要按 D4 合并。服务端完整目录重建只在 reset_sync 路径替换旧集合，不把普通缺页当删除。
- 搜索/目录失败不返回假空；UI 保留已有真实房间并显示错误/同步状态，除非成功 reset 重建确认集合。
- `reset_required/sync`：清 sync token/页进度，保留旧数据作真实 stale 显示，重新完整枚举目录；重建成功后用当前完整集合替换旧集合（移除不可见房间及其内容，pending 保留）。`reset_required/room`：仅清该房间 content token、Query 消息缓存和本地恢复状态，重新取 history baseline；其他房间和 sync token 不动，pending 保留。

**房间内容协调器**：

- 打开未加载房间：先设置 recovery 标记并记录当前目录 `summaryChangeSeq`，读取最新 history 页并在同一快照获得 `change_token` baseline；合并消息，清 recovery 标记，设置 `contentToken` 和 `contentLoaded=true`，把该轮开始时的 `summaryChangeSeq` 记为已对齐。加载更早历史使用 `before_seq`，不得用其 `change_token` 覆盖已有 mutation cursor。
- 已加载房间在重连或校准摘要出现 `summaryChangeSeq > 已对齐摘要` 时，发起 after_change。一个房间同时只能有一个恢复轮；启动新轮前上一轮必须已 `has_more=false`；记录本轮触发摘要 `triggerSeq`，只在最后一页 `has_more=false` 合并后把 `triggerSeq` 记为已对齐；中途摘要继续增长时不提前对齐，下一轮再补。若上一轮尚未完成，继续同一 token/trigger，不开始新轮。
- 每 tick 最多 2 个房间补拉并发；每房间单页 in-flight；所有 after_change 页面采用服务端 `has_more`，不以 items 数量判完成。过滤空页仍推进 token；新成员旧消息由服务端按原 room_seq 过滤，客户端不为窗口以下旧消息造内容。
- epoch 变化清空房间内容并重读；after_change reset_room 清该房间 token/内容并重读 baseline；sync reset_sync 不误删其他房间的 content token，直到目录重建确认房间不可见。
- after_change 对当前窗口的更新按 version 合并；对窗口以下旧消息只保留当前实体于 byId/或推进恢复进度，不插入有序窗口；当其历史页实际加载时用最新/tombstone 合并，避免空洞或假正文。

**独立校准**：正常 WS 合并不触发 `/v1/sync`；独立 timer 基础 30 秒、±20% 抖动、最大陈旧 90 秒。每次校准最多一个 sync 在途和上述页/房间预算；正常 WS 不重置/触发它。重连立即请求一次目录/恢复。预算超限取消本次 tick 并保留旧 token/进度，不丢已有成功页。失败保持真实离线/过期状态，不生成成功结果。

**WS 恢复缓冲**：仅针对 history baseline/after_change 恢复中的房间，帧以全局 256 帧/1 MiB/30 秒边界收集，基线完成后按版本合并；每页/每轮进度只在成功合并后推进。正常 loaded 房间的帧直接合并；未打开房间的目录摘要只由 sync 更新（WS 可为展示更新但不建立内容缓存）。溢出/超时取消受影响恢复，保留旧 token/可见缓存并清理缓冲；后续恢复/校准可重试，不能继续用不完整内容推进。

### D6. 待发、IndexedDB 与 ACK/未知语义

**存储**：使用原生 IndexedDB（不新增持久化库），数据库版本化，store 以 `[accountId, roomId, clientMsgId]`（或等价复合键）为身份并建立 account 查询路径。pending 记录至少包含账号、房间、client_msg_id、内容、本地创建时间、状态、ACK 的最小字段、最后一次错误码。写入失败必须显式失败且不发送；ACK 更新/清理也必须走持久化路径并在失败时有真实错误，不把内存状态当唯一事实。这里“唯一正式实体缓存”是 Query；pending 是明确的本地待发队列，不是第二份服务器消息 store。

**状态机**（由纯 reducer 和存储适配器共同实现）：

`sending` → `acked`（HTTP 2xx 最小 ACK）或 `unknown`（网络/传输/5xx/无法判定）或 `failed`（明确 4xx，权限/冲突/无效）。

- 发送前持久化 `sending`；发送 AT MOST ONE HTTP 请求。请求期间 UI 显示 pending，不伪造正式消息。
- ACK 只更新同一 pending 的确认字段；不写正式 `MessageView` 内容。pending 在 WS/history/after_change 中出现相同 `client_msg_id` 的正式消息后清理；如果官方消息先到，后续 ACK 不能再制造一条 pending/消息。
- `unknown`/超时显示待确认；用户显式重试复用同一账号/房间/client_msg_id/内容，服务端返回原 ACK（若已提交）或正常发送（若未提交）。UI 不能自行换 ID 或自动叠加 HTTP/WS 重试。`failed` 显示明确错误并禁止自动重发；401 走真实刷新/过期，不伪装成功。
- 加载 IndexedDB 时 `sending` 视为结果未知（转为 unknown 并持久化）；`acked` 继续等待正式实体对账。`reset`/房间移除不删除未确认 pending；只有正式对账、显式本地移除或冻结清理动作能删。
- 退出/切换账号停止旧请求、订阅和 timer；旧 generation 回调不得写入新账号 Query/IndexedDB。**冻结合同：pending 记录按账号保留在 IndexedDB，跨 reload/重新登录同账号可恢复；另一账号永远不可见/不可写；显式退出清空内存状态与 Query，但不批量删除账号 pending；UI 提供显式移除 failed/unknown pending 的动作。** 这与“退出清理旧任务/订阅”分开，不能将退出误实现为自动删除历史待发。

**读取与写入**：发送、读取已读、撤回和成员写操作走真实 HTTP；不通过 WS send 以避免在本阶段引入第二套 ACK 语义。WS 只作为接收加速路径。发送者自身发送时服务端会推进其 last_read_seq；客户端可在自己消息进入缓存时按真实房间关系镜像该已读位置，其他成员的未读只在下次 sync 目录摘要/读取成功后收敛（不伪造逐成员回执）。

**UI pending**：pending 在消息列表尾部按本地创建顺序展示；同 `client_msg_id` 的官方实体出现时隐藏/清理该 pending。每条显示发送中/已发送/待确认/失败、真实错误和加载状态；未知/失败提供显式重试或移除操作，禁止自动轮询重发。

### D7. 精确用户名解析

Identity 新增 `GET /v1/users/by-username/{username}`。Handler 只做 `authenticate`、复用 `normalize_username`、`store::find_user_by_username`，命中返回与现有用户读取相同语义的公开 `UserRow`；缺失返回 `user_not_found`，非法格式按现有 `invalid_request`，真实 DB/依赖失败走现有内部错误/503，不伪空。路由放在外部 `/v1/users/...` 静态 `by-username` 段，必须覆盖测试它不会误匹配 `/v1/users/{user_id}` 或 `/v1/users/me`；统一用小写规范，不新增表、索引或内部接口。它只按精确用户名查找，不提供列表/模糊/批量/联系人/在线状态。UI 的“新建会话/添加成员”只有在用户按下查找后调用，结果用于真实 user_id；不把用户名解析做成隐式轮询或前端猜测。

### D8. Chat Design Freeze（Surface / 状态 / 交互）

**Surfaces**：

| 代号 | 位置 | 内容 | 关键状态 |
|---|---|---|---|
| S6-A | 标题栏/导航轨 | 现有窗口控制、同频标识、消息/设置；联系人保留为明确不可用的后续入口，不伪造可用业务 | 正常窗口控制、设置焦点归还、窄屏 |
| S6-B | 会话栏 | “消息”标题、真实“新建会话”、房间列表、每行对端/群名、最近可见消息摘要、时间、未读点和选中态；无搜索输入、无假会话 | 加载/空/错误/重试/离线残留/选中 |
| S6-C | 主聊天区 | 房间头（标题、成员入口、连接状态）、虚拟消息列表、撤回 tombstone、pending/ACK/未知/失败、composer | 无选择/加载历史/空/错误/权限/加载更早/重连/reset |
| S6-D | 新建会话 Dialog | 私聊/群聊模式、精确用户名查找、真实结果资料、选中成员、群名 1–60、创建/加载/错误 | 初始/查找中/找到/未找到/创建中/已有 direct 打开 |
| S6-E | 成员 Dialog | 成员真实资料/角色/epoch/禁言状态、加载更多、owner 管理、普通成员退出；direct 只读 | 加载/错误/权限/epoch 冲突/操作中 |
| S6-F | 设置 Dialog | 当前账号资料、版本/开发端点、退出登录、S1 健康检查诊断（真实按钮/状态） | 认证/错误/加载/退出 |

S1 的主内容健康卡片在 S6 中移入设置诊断，聊天主界面不再堆技术信息；健康动作和 S1 IPC 安全边界保留。

**状态矩阵**：

- 会话目录：加载中；空（无 active 房间，显示“还没有会话”与新会话入口）；错误（保留可用真实旧状态 + 重试）；正常/部分页；离线/重连；reset 重建中。
- 房间历史：加载中；空房间；错误（可重试）；有更多旧消息加载中；正常；权限/移除；reset_room/重读 baseline。加载旧页时保留当前真实消息，不能用假空替代。
- 发送：可发送/超过 8 KiB 或空内容禁用；发送中；已发送等待对账；待确认；失败；存储失败（不发送）。
- 连接：连接中/已连接/重连中/离线（自动重连耗尽后可手动）；会话过期回 AuthGate。
- 新建会话：初始/查找/选中/创建/错误/已有 direct。
- 成员：加载/空加载更多/角色/禁言/操作中/409 刷新/无权限。
- 设置：真实资料/诊断/退出中/退出失败。

**交互冻结**：

- 私聊/群聊都通过 `/v1/users/by-username/{username}` 精确查找可获得真实用户，再走真实 `POST /v1/rooms`；direct 已有房间由服务端返回并打开，不造本地房间。群聊创建者由服务端成为 owner；创建后会话列表以真实 RoomDetail/后续目录收敛。
- 发送 Enter（非 IME 组合、非 Shift）提交；Shift+Enter 换行；组合输入期间的 Enter 不发送。发送成功后 pending 交给真实官方实体对账；不自动滚到底部除非用户本来处于底部。
- 加载更早历史：向上滚动到顶部附近触发一次真实 history 请求，当前视口锚点保持；错误时显示可访问重试，不重复自动请求。虚拟列表位置在 prepend、撤回/ACK 高度变化和房间切换时稳定。
- 已读：房间选中且 renderer 可见时，对最新可见位置调用真实 `PUT /v1/rooms/{room_id}/read`；失败/离线不伪造已读；未读点由 Query 的真实摘要派生，不显示不存在的逐成员回执。
- 撤回：自己的可见、非 tombstone 消息显示“撤回”动作；成功后通过真实 updated 响应/WS 合并版本与 tombstone；失败显示真实错误。不能撤回 pending 或伪造成功。
- 成员：owner 可添加（精确用户名查找 + 真实 add）、移除、禁言 24 小时/解除禁言，使用真实成员 epoch；普通成员只可退出自己；direct 无变更动作。409 重新读取成员并在 UI 提示，不能自动用旧 epoch 重试。分页“加载更多”是真实请求。
- 会话删除/改名、转让 owner、好友/联系人、文件等不显示可成功的假控件；S1 保留的后续入口明确不可用。
- 设置退出登录只在真实 logout 成功后回 AuthGate；失败保持真实错误。退出/账号切换停止实时与恢复，但按 D6 的冻结合同保留账号 pending；另一个账号看不到。
- 连接状态以简洁的可见状态/可访问名称呈现；自动重连耗尽后出现显式“重新连接”，离线期间配置 composer 的真实失败行为，不假成功。

**视觉/布局**：

- 沿用 shadcn 语义 token 体系，并采用用户指定 Message 预览的 shadcn `theme-blue` 蓝色主题（不新增 hex 色板/视觉 CSS）；使用 Button/Dialog/Input/Label/Badge/Card/Alert/Separator/Empty/Textarea/Message/Bubble/Avatar/ScrollArea 的官方源码。消息区使用原生滚动容器 + 虚拟化，不把虚拟列表塞进 Radix ScrollArea 制造双重滚动；消息展示按官方 Message 文档组合，连续同发送者用 `MessageGroup`，组末显示头像。
- 初始桌面最小 960×640；S6 验证 960×640、1280×800、1440×900。390px 仅 renderer 开发检查；在窄宽度使用单栏路径（会话列表/聊天切换、返回、设置入口），不承诺原生移动端；无整页横向溢出为硬要求。
- 所有可读状态使用真实文本/aria-live；不依赖颜色单独传意；主要操作 44px、焦点环可见、Dialog 焦点陷入并在关闭后归还触发；reduced-motion 生效。

### D9. 虚拟列表、中文 IME 与依赖

- 使用 `@tanstack/react-virtual@3.15.1` 做真实消息虚拟化；依赖用于长历史 DOM/测量而非视觉框架。消息行用 `measureElement` 动态测量，初始打开定位底部，prepend 时以原顶部消息为锚点恢复位置，新消息只在底部跟随，否则保持阅读位置并提供跳转底部控制。房间切换清理该房间滚动/测量状态。
- composer 使用新增官方 shadcn `Textarea` 源码；用 composition 事件和 `KeyboardEvent.isComposing` 双守卫中文 IME；发送/重试/失败错误有可访问反馈。不引入第二套表单/控件库。
- 新增 `zustand@5.1.0`（仅本地交互/待发/连接展示）和 `@tanstack/react-virtual@3.15.1`（虚拟化）；包版本固定到 `package.json`/`pnpm-lock.yaml`。不新增测试框架：Node 24 的 native TypeScript strip 已验证可导入纯 `.ts` 模块，`tests/*.test.mjs` 可用 `node --test` 跑纯 reducer；`tsconfig` 允许相对 `.ts` 扩展导入且保持 `noEmit`。UI/Electron 测试继续使用现有 Playwright/Electron 与 node:test。
- 纯 reducer 不依赖 DOM/React，避免 enum/namespace 等不可 strip 语法；真实 IndexedDB/浏览器交互由 Electron E2E 验证，不用 fake-indexeddb 代替。

### D10. 验证与证据

- Identity：真实 PostgreSQL 集成测试覆盖新路由认证/命中/大小写规范化/不存在/非法/依赖失败与现有 auth 回归；`cargo fmt --check`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --features integration --locked -- -D warnings`。
- Web：`pnpm typecheck`、`pnpm lint`、`pnpm test`、`pnpm build`、`pnpm pack:dir`/可执行打包入口；`tests/chat-state.test.mjs` 导入纯 reducer 覆盖合并/epoch/ACK/pending/协议/退避/sync 状态；单独的负向基线文件故意失败并被约定期望 exit 1，绝不能并入普通 green 测试。
- 真实 E2E：两个真实 Electron 实例连接两个真实 Gateway/A、B 和同一真实 Identity/Collaboration/PostgreSQL/Redis/NATS，两个真实用户经精确用户名建房（direct/group）、跨节点收发、已读、撤回、成员/禁言、断线/恢复、待发刷新同 ID、退出/账号隔离。真实故障用实际服务/进程停启或真实网络边界故障代理；客户端边界仅用于标注的确定性注入，不能冒充真实成功。完成 S1 security/打包与 S2 auth 回归。
- 可访问性：复用 S1 contrast 检查，在三个桌面尺寸 + 390px 检查聊天/弹窗/加载/错误/离线/pending；检查焦点/键盘/IME/44px/reduced-motion/无横向溢出，并保存真实截图与命令输出。
- 证据绑定最终 revision、环境/依赖版本、真实服务健康和最终打包可执行文件；S6 自测不替代 S7 独立验收。不得在证据/日志中写 token、票据、密码或环境秘密值。

## Risks / Trade-offs

- **Main 成为网络与认证的集中安全面** → 路由/方法/query/body 白名单、单飞 refresh、可信 frame、取消旧请求和 2 MiB/64 KiB 上限都必须有负向测试；不开放通用 URL/内部路由。`requestHealth` 与聊天桥隔离。
- **Main WS 无浏览器 Origin** → Gateway 既有无 Origin 路径保持且不以放宽 Origin 作为替代；真实 Electron 打包连接必须实测。若未来 Gateway 要求浏览器 Origin，需单独立项，不在 S6 偷改安全边界。
- **同步/恢复状态机复杂** → 把 epoch、目录/内容进度、pending、连接退避拆成可 Node 直接测试的纯状态模块；真实 E2E 只验证接线和真实依赖。每个 body 只在一个成功合并点推进；reset 域不混用。
- **消息窗口与 after_change 旧实体** → byId 保留当前版本但 UI 只展示连续有序窗口；对未加载旧消息不造中间历史；历史页加载时按 version 合并 tombstone。
- **用户资料 N+1** → 只为已渲染发送者、direct 对端和成员/查找结果取资料并缓存；P1 接受有限请求，未来需要批量接口时单独 change，不在此预建。
- **虚拟列表 prepend/动态高度** → 锚点恢复、measureElement 和底部跟随作为独立 E2E/单元行为验证；房间切换清理测量状态；如果实现无法稳定，不放宽验收并用真实长历史故障 baseline 定位。
- **本地 IndexedDB 非加密且可能残留 pending** → 按账号隔离、禁止跨账号展示/写入、只保存必要的内容和最小 ACK 字段；显式提供移除 failed/unknown 的动作；不宣称本地加密或生产数据保护。
- **精确用户名查询的枚举/隐私** → 只允许已认证精确匹配、同一公开资料语义、无列表/模糊/批量；限流/审计不在 P1，不能扩成 Social 搜索。
- **S1 测试夹具与新 shell 差异** → 更新 S1 fixture/settings 诊断测试，但明确它只验证 S1 IPC/安全 shell，S6 业务必须由真实后端 E2E 证明；不撤掉 S1 CSP/安全断言。
- **profile/room 成员超过 100 的分页** → 成员和目录均使用真实分页/加载更多；P1 不对未加载成员预取全部；room list/direct 标记只在真实 member API 确认后显示。

## Migration Plan

- **数据库/服务**：无新迁移、无新表/索引、无 Realtime/Outbox 改变。Identity 仅增加一个外部只读路由并复用现有 store 查询；通过现有真实 PG 集成测试后重建/重启 Identity 进程。Collaboration/Realtime 代码和数据保持；S6 不改变已冻结 S3–S5 事件/字段。
- **Web**：更新 `package.json`/lock 添加两个精确版本依赖，添加官方 shadcn Textarea，逐步落地 chat feature/路由/主界面的渲染。Main/Preload 先添加受控桥和安全测试，再接入 UI；期间保留 auth 和健康 IPC。
- **兼容/回滚**：旧 auth API/窗口/健康 IPC 保持。若 Web 回滚，新增 Identity 只读路由无副作用；IndexedDB 的 S6 pending 数据库不被旧 renderer 读取。回滚不清理/迁移用户真实服务数据；不把旧 S6 证据继续当有效。
- **部署边界**：只更新本地 Windows Electron 预览和本地真实服务；不生产部署、不推远程。证据与环境绑定；任何实现/环境改变后重跑相关测试并重建证据。

## Open Questions

无未决设计问题。以下为明确延后、不改变本 change 的边界：逐成员已读回执、批量用户资料接口、用户目录搜索/联系人、消息编辑、文件消息、通知及生产 HA/多端同步策略，均不属于 P1 S6。
