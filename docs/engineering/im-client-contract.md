# 同频客户端能力契约（任务 11.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。对应 [tasks](../../openspec/changes/im-core-capabilities/tasks.md) 11.1；配套 [客户端验收计划](im-client-acceptance-plan.md)、[OpenSpec client](../../openspec/changes/im-core-capabilities/specs/im-client/spec.md)、[桌面 UI 合同](desktop-ui-design-contract.md)、[S6 Chat Design Freeze](chat-ui-design-contract.md)、[WS v5](im-ws-v5-protocol-contract.md)、[消息契约](im-messages-contract.md)、[通知契约](im-notifications-contract.md)、[对象契约](im-object-files-contract.md)。

状态：**任务 11.1 客户端状态/路由/页面/消息注册表/媒体/可访问性/通知设置/同步契约冻结**；**任务 11.2 的参考 Web/Electron WS v5、`/v1/sync` v5、消息结果与正式缓存合并已通过真实依赖与打包 Electron 自测**；**11.5 的联系人/申请/指定查询/计数/备注/黑名单/批量备注 UI 与真实状态已通过真实打包 Electron E2E**；**11.9 的已读/未读、多端已读、会话最大序号与待发阶段已通过真实打包 Electron 双设备/重连/ACK 丢失 E2E**；**11.12 的在线状态订阅、多平台/联系人资料/群成员 UI 与断线重连校准已通过真实打包 Electron + 真实双 Gateway E2E**；**11.16 的最终协议入口/旧版本测试夹具清理已通过真实打包 Electron 协议 E2E 与真实后端 E2E**；**11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 尚未实现**。本文件不是全量 UI 已迁移或最终 Electron 验收声明。现有 Web/Electron 的已验证功能保留为回归基线；11.x 按本契约在同一个单 SPA/桌面壳内扩展，不新建第二套客户端。

## 1. 不变边界

- **同一客户端/同一事实视图**：继续使用现有 Electron + React/TypeScript/Vite 单 SPA、HashRouter、TanStack Query + Zustand、shadcn/ui + Tailwind、现有 `window.syncwave` 窄 IPC。禁止引入第二套 UI 框架、组件库、路由、表单库或第二套正式实体缓存；Zustand 只放本地交互/待发/弹窗/连接/草稿等状态，正式服务端实体由 TanStack Query 唯一持有。
- **真实数据**：页面只能读取/写入真实 Identity/Relationships/Groups/Conversations/Messages/Files/Notifications/Realtime 接口和 `/v1/sync` v5/WS v5；禁止假用户、假会话、假申请、假消息、静态 fixture 或固定成功。加载、空态、错误、权限拒绝、冲突、离线、重连和恢复必须展示真实状态；没有数据的空态不得用示例填充。
- **Electron 安全边界**：Main/Preload 仍只负责必要桌面边界；`nodeIntegration=false`、`contextIsolation=true`、`sandbox=true`、`webSecurity=true` 保持；renderer 不持有长期 token、服务凭据、文件对象 URL、MinIO/DB/内部 URL，不能任意导航/新窗/申请权限。新增 API 必须通过固定路径/方法/请求体/响应 schema 的窄 IPC（或现有 `chat:request`/`files` 桥）扩展，并同步 Main/Preload 校验与测试；不得新增通用 URL 代理、关闭安全选项或绕过 CSP。
- **唯一最终协议**：客户端只实现 `syncwave.ws.v5`、唯一最终 `/v1/sync` v5 token/片段和本契约的最终 HTTP/内部桥接口；不保留 v4/旧消息字段/旧 token 重置/旧路由兼容分支。旧 UI/旧证据只作回归/档案。
- **设计系统**：基础控件使用 shadcn 官方源码与 theme-blue 语义 token；不新增 hex 色板/第二主题/自维护大段 CSS。桌面 UI 合同的所有状态、焦点、禁用对比度、键盘、屏幕阅读器、44px 触控目标、reduced-motion 和 960×640 最小窗口要求继续适用；视觉参考以同频参考图合同为准。
- **现有非消息能力**：联系人/好友申请/黑名单、群管理、会话置顶、Files/图片/文件、群头像、Stickers 收藏/最近使用和 Social Moments 现有页面继续保留并经 11.x 回归；它们不使用本契约新增协议作为第二套缓存/权限来源。通知账号管理控制台、平台管理员控制台、RTC/语音视频通话和第三方登录不在本客户端任务范围。

## 2. 最终路由与页面清单

HashRouter 仍用于 Electron 本地加载；所有路由先经过 AuthGate/会话校验，未认证时不渲染业务数据。最终业务路由如下（实现可在同一壳中增加局部对话框/Sheet，不得改变下列路由语义或增加第二个客户端）：

| 路由 | 页面/工作区 | 必须覆盖的真实能力 | 主要来源 |
|---|---|---|---|
| `/` | 消息工作区（无选中或恢复上次合法选择） | 会话列表、选中会话、聊天历史、composer、发送/持久化/未读/重试、连接状态；查询参数可用 `room_id`/`message_id` 定位 | 6/7/8/11.7/11.9/11.10 |
| `/contacts` | 通讯录工作区 | 好友列表/搜索、新的朋友/申请审批、黑名单、好友资料/备注、添加朋友、群创建/群列表入口；请求状态与另一设备一致 | 4/5/6/11.5/11.6 |
| `/moments` | 朋友圈工作区 | 既有 Social Moments 真实信息流/发布/隐私/评论/点赞/媒体；保留现有非消息能力，不改成假社交数据 | 既有 Social |
| `/search` | 消息搜索工作区 | 关键字/类型/时间/会话过滤、权限结果、游标分页、失败/加载态；结果可定位到 `/` 的会话/消息上下文 | 8.9/8.10/11.8 |
| `/settings` | 设置覆盖层（可由导航/深链打开） | 本人资料、全局消息接收设置、登录设备/注销/受控强制下线状态、通知关闭/后台/角标/供应商状态、版本与诊断；权限拒绝/真实错误 | 4/9/11.11 |
| 无权限/未知路径 | 真实未找到/无权限界面 | 不渲染旧用户数据、不重定向到伪造页面；登录后按当前账号重新加载；未知路由不发任意代理请求 | 11.2/11.15 |

- 路由/选中状态的权威：URL 只表达导航/深链意图；服务端成员、房间、可读消息必须由真实接口/同步校验。`room_id` 不存在/非 active 成员/无权限显示稳定拒绝并刷新会话，不用本地旧缓存冒充可访问。`message_id` 不在当前窗口时通过历史/按序号读取定位，不可见时显示不可用而不是伪造消息。
- 现有导航：顶部/侧边导航轨保留同频标识、消息、通讯录、朋友圈、搜索与设置入口（11.x 可用真实空态/禁用态表达尚未接入的后续功能，但不得假成功）；导航切换不重建第二客户端/第二 QueryClient。设置可为 Dialog/Sheet 覆盖，但其 `/settings` 深链与返回行为必须可用。
- 11.2/11.3/11.5/11.6/11.7/11.8/11.10/11.11/11.12/11.15 必须在各自实现中让实际页面符合本路由/页面表，并保持既有 `auth`、chat workspace/contacts/moments/files/stickers 的安全/无障碍/真实数据语义；本文件不以路由名替代真实测试。

## 3. 客户端状态与缓存契约

- **正式实体唯一缓存**：服务器返回的 User/Profile、Contact/FriendRequest/Block、Group/GroupMember/GroupJoinRequest、Conversation/ReadState、Message、File/Sticker、NotificationToken/Badge、搜索结果页、同步页等由 TanStack Query 管理；WS 事件、HTTP 历史、`/v1/sync` v5 和操作成功响应合并到同一 query 数据（按稳定 ID/版本），不复制成第二份 store。不同账号切换时取消/隔离旧请求并按账号清理缓存/索引，禁止旧账号数据短暂可见。
- **Zustand 仅本地**：当前路由/工作区布局、选中会话/消息、草稿（按账号/room/设备隔离）、待发条目、上传队列/进度、弹窗/Sheet、连接/重连 UI 状态、通知权限提示、虚拟列表滚动位置等可在 Zustand；待发条目不是第二份已发送消息事实，收到服务端消息/确认后以 `client_msg_id`/`message_id` 关联并合并到 Query。
- **IndexedDB 仅本地耐久**：草稿、发送待发/未知结果队列、最近使用表情、设备本地 UI 偏好可持久化在按账号隔离的 IndexedDB；不得作为消息历史、会话、关系、群、文件授权或通知状态的权威来源。账号注销/切换/清除本地数据必须有明确行为；同步/重连后以服务端事实校正，不能因本地旧条目复活已撤回/删除/清除消息。
- **连接与同步**：AuthGate 获取当前账号后建立 Main 持有的 WS v5 与 `/v1/sync` v5；连接状态（连接中/已连接/重连/离线/会话过期）与恢复状态可见。重连后按最终协议执行有界同步/缺口恢复；`reset_required` 按指定 scope 重建 baseline，不能静默丢失。同步分页/历史分页/搜索分页/WS 事件失败都保留最后确认数据并显示真实错误；不把加载失败当空集合，不把旧 token 当新 token。
- **在线状态与订阅（11.12）**：只解析 WS v5 `presence.snapshot`/`presence.updated` 的当前最终帧；联系人/群成员资料只展示服务端平台集合，不显示 device/session/connection/token/background。renderer 通过现有窄 IPC 新增的 `chat.realtime.presenceSubscriptions` 提交固定目标数组，Main 严格校验后只发送固定 `presence.subscriptions` 帧，不提供通用 WS send。在线状态为连接级瞬态 Zustand 状态，不进入 TanStack Query 正式实体缓存、IndexedDB 或磁盘；连接断开/错误显示“状态不可用”，初次连接、重连和目标变化后重新订阅并读取快照。实现与证据见 任务 11.12 报告。
- **合并与去重**：消息以 `(message_id, client_msg_id, room_seq)` 与版本合并；接受后先出现 accepted/pending 阶段，推送 `message.created`/`message.ephemeral`/`stream.completed` 到达后以同一身份更新，历史/同步权威结果最终覆盖。重复 WS/重连/分页不能产生重复气泡、重复通知或把撤回/删除/清除的状态回滚。跨账号/跨会话的 ID 不得互相污染。
- **待发**：待发条目必须有稳定 `client_msg_id` 和不可变的原始内容/选项指纹；状态只反映真实阶段：本地待发 → 发送中 → 已接受（无 `room_seq`）→ 已收到服务端消息/历史确认（可带真实 `room_seq`）→ 持久/失败/未知。接受不宣告持久化；ACK 丢失/未知结果不自动生成新的 `client_msg_id`；不因重连/重试重复发送或永久转圈。用户取消仅在尚未被接受/仍可安全取消时生效；已进入队列的未知结果走恢复，不伪装取消成功。
- **分页/虚拟化**：消息/关系/群成员/会话/通知列表使用有界分页和真实虚拟化（消息/长历史），不构造假页、全量后台重拉或无限网络风暴；旧页失败不清空新页；取消/卸载不写回已确认数据。大群/长历史的性能预算由 11.14/验收计划冻结。

## 4. 消息注册表与交互

- **输入/展示**：客户端必须按 [消息契约](im-messages-contract.md) 的内容 token 实现 composer/renderer/操作，基线覆盖 `text/plain`、`image`、`voice`、`video`、`file`、`at_text`、`merge`、`card`、`location`、`custom`、`typing`、`quote`、`advanced_text`、`markdown`、`custom_not_trigger_conversation`、`custom_online_only`、`reaction_modifier`、`reaction_deleter`、`stream`、`business_notification`、现有 `sticker` 及未知 token 的保留/安全降级；类型映射/校验/历史/同步/推送以该契约为准，不能用本地猜类型或静默转文本。
- **内容与安全**：Markdown/高级文本、自定义、卡片、位置等必须安全解析/转义/降级，不执行未受信脚本/HTML/URL；图片/音视频等媒体通过 Main/Files 受控路径读取，不信任消息中的任意 URL/存储地址。撤回/删除/清除后界面及时移除或标记，搜索/历史/同步不得复活。
- **媒体选择/录制**：真实文件选择、麦克风录音、摄像头/视频选择使用浏览器/Electron 真实权限与设备；用户手势触发、权限拒绝/无设备/录制失败必须展示真实错误与可重试/取消，不得生成假进度/假成功/假语音视频。上传采用 Files/对象能力（单请求/分片/表单按 10.x 最终接口），上传会话/进度/取消/重试/失败可观察；取消/账号切换不泄漏其他账号对象，成功仅在真实 Files ready/消息接受后进入对应阶段。
- **媒体展示**：图片预览、缩略图、语音播放、视频播放、文件下载/保存使用真实文件状态、受控 Blob/流和权限；未就绪/已失效/无权限显示不可用，不显示伪造时长/大小/封面或假下载成功。CSP 只允许既有受控 `blob:`/本地源，不在 renderer 放宽到任意远程对象/网络源。
- **引用/合并/位置/卡片/自定义**：按真实内容格式和消息身份展示，保留操作/上下文；无权限收到的引用/合并/附件信息不能泄露内嵌无权正文/URL。回应修饰/删除按消息/回应状态展示，不把修饰消息当作普通未读气泡或重复计入未读。业务/系统通知类型按最终通知/消息合同显示真实身份与内容，不伪造为普通用户消息。
- **流式**：stream 初始/增量/结束/终态分别展示；按 `message_id`/`start_index` 幂等合并 fragment，缺口通过 HTTP 流读取补齐；`stream.chunk.end`/结束不显示“已完成”，只有真实 `stream.completed`/终态持久化才显示完成；重连/重试/重启页面后从 HTTP 状态恢复相同消息身份/片段，不重复全文或丢失已确认片段。流式创建/显示和上游不可用都必须有真实错误/重试，不伪造完成。
- **消息操作**：撤回、删除/清除、复制/转发/引用（产品已有能力）、多选、已读/未读、定位、搜索和通知设置入口按用户权限可达；未知/无权/已删除项显示稳定不可用；菜单、键盘快捷键、焦点和屏幕阅读器操作可用。不得显示无权/未实现操作的假成功按钮。

## 5. 用户可见 capability 与全部页面入口

| capability | 用户可见入口/状态 | 必须读取/写入的真实来源 |
|---|---|---|
| Identity | `/settings` 本人资料/昵称/头像/bio/全局接收设置、设备登录状态/登出/受控管理员状态、认证会话 | Identity 公开/本人 API、`/v1/sync` v5；不在客户端伪造管理员控制台 |
| Relationships | `/contacts` 好友/申请/黑名单/备注/添加朋友/批量备注/群入口，联系人资料/在线平台 | Relationships API（仅 `PATCH /v1/contacts` 批量备注写端点新增到 renderer allowlist）、Identity 公开资料、Realtime 在线查询/WS，sync v5 |
| Groups | `/contacts` 群创建/申请，聊天内群信息/成员/角色/禁言/公告/邀请/踢出/转让/退出/解散/加入申请 | Groups 端点、群/成员/申请/sync v5（唯一最终字段/状态） |
| Conversations | 会话列表排序/分页/未读/置顶/免打扰/清除/隐藏/删除/settings、批量更新、会话最大序号/清除/投递状态 | 会话/已读/清除 API、内部 owner/离线候选仅用于受权路径，sync v5 |
| Messages | 聊天历史/composer/媒体/全部内容类型/引用/回应/Typing/Stream/撤回/删除/清除/搜索/多选/待发/重试 | 消息 HTTP/WS v5/历史/by-seq/read/标记/清除 API、sync/after_change；不信任客户端自报写入 |
| Object/Files | 附件/媒体上传进度/取消/重试、图片预览、语音/视频播放、文件下载、群头像/Sticker 既有来源 | Files 上传/对象 API、file grants、Files 受权读取；renderer 不直连 MinIO |
| Notifications | `/settings` 全局接收设置、会话级通知、系统通知权限/后台/角标/设备推送令牌状态 | Identity 接收设置、会话 `recv_msg_opt`、Notifications token/badge API、Realtime background；通知发送按 9.x 真实路径 |
| Client | 路由/导航/认证/同步/缓存/离线/重连/搜索/流式/无障碍/错误态/安全 IPC | 唯一最终 WS v5、`/v1/sync` v5、所有 capability 的公开 API；无 mock/替身 |

既有 Social Moments、Stickers 收藏/最近使用、Files 图片/文件/群头像页面必须保留其现有真实链路和索引/权限边界；它们不能因新增客户端能力被删除或改成示例数据。通知账号管理/平台管理员控制台不在 UI 范围内（由受权 HTTP/CLI 执行），页面不展示虚假管理入口。

## 6. 通知、媒体与桌面系统边界

- **通知设置**：`global_recv_msg_opt` 和会话 `recv_msg_opt` 只显示服务端真实值；更新后以服务端确认/同步为准，不能在请求失败后显示已保存。免打扰/不通知仍不改变消息可见性/未读；无权限、失败、加载中与未接入 provider 的状态不得显示为“已启用/已送达”。
- **设备推送与后台**：renderer 通过窄 IPC 请求 Notifications 的 token 注册/删除/角标/状态；Push token、provider 凭据、内部 API 不能进入 renderer/日志。应用前后台用真实 WS `presence.background`/设备状态上报；多设备独立，某设备后台/供应商失败不影响其他设备。Electron 系统通知只能在真实权限和真实前台/后台、会话通知设置允许时展示；无权限/通知服务未实现时显示真实不可用，不伪造送达。
- **媒体/系统权限**：摄像头、麦克风、通知、文件读写路径等由 Electron Permission Handler/用户手势真实控制；不关闭 sandbox/webSecurity/CSP，不把任意目录/URL 暴露给 renderer。权限撤销/设备断开后停止使用设备/清理流；错误可重试或取消，不生成假媒体消息。
- **文件/对象安全**：媒体上传/保存/预览/下载沿用 Main/Files 窄桥；对象 API 的分片/表单/签名/访问 URL 由 Main 按真实权限/短 TTL 获取，renderer 不接触长期凭据/对象 key/URL。File 状态/引用/撤回/删除/清除后按 Files 合同失效。

## 7. 可访问性、主题、性能与真实打包

- 继续执行 [桌面 UI 合同](desktop-ui-design-contract.md) 和 [S6 Chat Design Freeze](chat-ui-design-contract.md)：所有可读文字对有效背景 ≥4.5:1；键盘可达、焦点可见、屏幕阅读器标签/状态/顺序完整、触控目标约44px、禁用/加载/错误态真实；尊重 `prefers-reduced-motion`，不靠颜色单独表达状态，窗口最小 960×640，验证 960×640/1280×800/1440×900；390px 仅开发响应式检查。
- 使用既有 shadcn 官方组件源码/theme-blue token；新增官方组件必须先按 UI 合同登记，不引入第二套 UI/主题/表单。主界面文案保持社交应用式克制；技术/范围说明放置在设置/诊断/可访问名称，不堆叠免责声明/阶段徽标/假功能提示。
- 性能：真实大群（≥500 成员）、长历史、搜索、流式、批量联系人/群/会话集合和媒体加载使用虚拟化/懒加载/有界缓存/取消；不得阻塞主线程、无限重拉或构造重复网络风暴。具体 P50/P95/P99、内存/网络/渲染预算由 11.14/独立验收冻结并记录；未测项 blocked，不以浏览器 mock 替代。
- 真实打包验证（11.15）：Windows 预览真实打包 Electron 连接真实 PostgreSQL/Redis/NATS/MinIO/Gateway/Notifications/Identity/Files/Collaboration，覆盖认证、资料、联系人、群、会话、全部消息类型、媒体权限拒绝/重试、搜索/定位、流式重连、通知设置/真实通知权限、多端同步/重连、安全/IPC 边界；不得只运行 dev server/mock 页面。Windows 预览之外不宣称多平台/正式签名发布。

## 8. 错误、空态与验收约束

- 每个页面/操作至少区分 loading、empty、error、forbidden/removed、conflict、offline/reconnecting、stale/reset_required 和真实成功；失败保留最后确认数据并提供重试/返回，不假空、假成功、假已读/假送达或假删除。
- 错误码/兼容只按当前最终协议；客户端显示低基数真实错误，不把 token/DSN/内部响应/用户隐私写进 DOM/日志/错误。401/会话撤销回 AuthGate；409 版本/epoch 冲突刷新真实对象，不自动覆盖旧值；429/依赖错误按可重试语义提示，不自动重发未知消息。
- 11.1 只完成客户端契约/验收计划/来源/OpenSpec/链接检查；11.2 的 WS v5、`/v1/sync` v5、消息结果与正式缓存合并已通过真实依赖和打包 Electron 自测；11.5 联系人/申请/黑名单/备注/批量备注 UI、11.9 已读/多端已读/待发阶段、11.12 在线状态 UI 与 11.16 最终协议入口/旧版本夹具清理已通过真实打包 Electron E2E；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 剩余的页面/组件、媒体权限、搜索/流式/通知 UI、无障碍、性能和最终独立验收仍未执行。不得用本文件的覆盖检查冒充实现或最终验收；2.6/2.7/11.16 的旧版本协议解析器、测试向量、入口和夹具清理已完成。

## 9. 任务 11.2 执行状态（2026-12-19）

- 在全新隔离 128 栈上，当前打包 Electron 45.7.0 的参考 Web/Electron 通过 19 个 E2E 文件/25 个测试（18 个文件/24 个测试为真实后端；1 个协议 fixture）；`pnpm typecheck` 与 `pnpm test` 123/123 通过。覆盖 WS v5、`/v1/sync` v5 的同游标回退/复位/恢复、`message.accepted`/`message.created`/`send-status`、双 Gateway 多设备、重连、账号缓存隔离与 TanStack Query/Zustand/IndexedDB 边界。
- 验证记录、失败时间、并发来源和边界见 任务 11.2 报告；本轮未改 production 源码，测试 harness/断言的最终契约对齐见该报告 §5.2。OpenSpec 进度 84/126（task_id=100 done=true）。
- 11.2 的通过只覆盖协议/同步/消息结果/缓存机制；完整 `CLI-*` 场景和 11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 的 UI/无障碍/性能/最终验收仍未完成。全量 lint 受并发无关文件阻塞的说明见报告 §5.3。

## 10. 任务 11.12 执行状态（2026-12-20）

- 当前工作树打包 Electron（普通 ACL 副本，Electron 45.7.0）在真实隔离 `syncwave-presence-ui` 栈（Identity/Collaboration/双 Gateway/消息 Worker；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；端口 41501-41504；Identity 3/Collaboration 21/Notifications 3 迁移）通过 `chat-presence.e2e.mjs` **1/1**：B 的 iOS/Android 分别连接两个 Gateway 后 UI 显示真实平台集合，定向会话撤销后移除 iOS，关闭剩余连接后离线，群信息 Sheet 中 B 在线/C 离线，Gateway A 断线期间显示状态不可用、重连后重新订阅并随 iOS 重连恢复。
- Main/Preload 新增固定窄 IPC；协议/策略/安全测试涵盖严格快照解析、重复/交集/超量数组、不可信 IPC 和状态字段剥离；Web typecheck exit 0、Web 单测 **132/132**。证据见 任务 11.12 报告。
- 本轮只完成在线状态 UI 切片；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 的其他 UI/媒体/通知/无障碍/性能和最终全链路验收仍未完成。

## 11. 任务 11.5 执行状态（2026-12-20）

- 当前工作树打包 Electron 45.7.0（普通 ACL 副本，exe `9230f449eb2f74c84f5f7647bf224fb173b43e52186646a999f0ffd7aec4f858`，asar `e381af43da4f4b8145c9207c4130cc85b2f4c5e614f31d348a6acfc764fea271`，与工作区一致）在隔离 `syncwave-contacts-ui` 栈（Identity/Collaboration/双 Gateway/消息 Worker；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；端口 41601-41604；Identity 3/Collaboration 21/Notifications 3 迁移）上通过既有 `chat-contacts.e2e.mjs` **1/1**（35.4s）和新 `chat-contacts-batch.e2e.mjs` **1/1**（23.6s）。既有套件覆盖申请、单条备注、解除好友/恢复、拉黑隐私和黑名单；新套件覆盖空态、实际待处理计数、精确用户名指定查询/未找到错误、键盘打开/选择/提交/关闭与焦点恢复、真实加载态、两行成功、真实部分行错误、390px 无横向溢出。
- 新增 Main 精确 `PATCH /v1/contacts` allowlist 与 `contactBatchRemark` body 校验（1..100 唯一 SnowflakeId、0..60 Unicode 字符）；renderer 新增批量备注 API/结果校验与通讯录标题栏 Dialog，选择当前好友并逐行显示 `updated`/`unchanged`/`error`，写后等待新的完整 v5 `contacts` 轮次确认，不直接修改关系集合。精确用户名查询、公开资料按 ID 读取、未处理计数、单条备注和黑名单继续使用既有 v5/Identity 权威路径；管理批量导入仍未加入 renderer allowlist。
- Web typecheck exit 0、Web 单测 **135/135**、定向 ESLint exit 0、Rust 构建通过、`pnpm pack:dir` exit 0。证据见 任务 11.5 报告。任务 11.5 完成后 OpenSpec 进度 **104/126**（remaining 22，task_id=103 done=true）。
- 本轮只完成关系链 UI/批量备注切片；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 及其余 UI/媒体/通知/无障碍/性能/最终独立验收仍未完成。当前主题默认 `primary` 按钮的全局对比度未在本任务审计，仍由 11.13 处理；本任务新增批量 Apply 使用 secondary variant 通过当前对话框 4.5:1 检查。
