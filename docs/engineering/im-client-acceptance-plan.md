# 同频客户端能力验收计划（任务 11.1）

日期：2026-12-18（Asia/Shanghai）；对应 [tasks](../../openspec/changes/im-core-capabilities/tasks.md) 11.1（计划冻结）；配套 [客户端契约](im-client-contract.md)、[OpenSpec client](../../openspec/changes/im-core-capabilities/specs/im-client/spec.md)、[桌面 UI 合同](desktop-ui-design-contract.md)、[S6 Chat Design Freeze](chat-ui-design-contract.md)、[消息契约](im-messages-contract.md)、[通知契约](im-notifications-contract.md)、[验收标准](acceptance-standard.md) 和 [总体验收计划](im-core-capabilities-acceptance-plan.md)。

状态：**11.1 客户端计划冻结**；**11.2 的 WS v5、`/v1/sync` v5、消息结果与正式缓存合并已执行并通过真实依赖/打包 Electron 自测**——11.5 联系人/申请/指定查询/计数/备注/黑名单/批量备注 UI 已通过真实打包 Electron E2E；11.9 已读/未读、多端已读、会话最大序号与待发阶段已通过真实打包 Electron 双设备/重连/ACK 丢失 E2E；11.12 在线状态订阅/多设备、联系人资料卡与群成员 UI 已通过真实打包 Electron + 双 Gateway E2E；11.16 最终协议入口/旧版本测试夹具清理已通过真实打包 Electron 协议 E2E 与真实后端 E2E；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 剩余的页面与组件、媒体权限、搜索/流式/通知、可访问性、性能和最终独立验收尚未实现/执行。本计划不是全量 UI 或最终验收通过声明。

## 1. 范围与证据规则

- 验证对象是 Electron/React/TypeScript/Vite 单 SPA + 现有 Electron Main/Preload，真实服务端（PostgreSQL/Redis/NATS/MinIO/Gateway/Identity/Collaboration/Files/Notifications，按当前已实现范围），以及真实系统权限/设备；禁止 mock 页面、假数据、固定成功、浏览器开发页面冒充打包 Electron。Notifier 供应商/真实设备不可用时对应场景记录 `blocked`，不得用 mock/固定结果替代。
- 证据绑定 revision、构建产物、Electron 打包版本/运行路径、真实后端容器/端口、账号/房间/成员/fixture、权限/设备路径、命令/退出码、截图/原始日志/网络和 IPC 断言；不得记录 token、密码、DSN、对象 URL/凭据、完整消息正文或用户隐私。
- 自动验证与人工检查结合：类型检查/单元/协议/同步/组件测试、真实 API/WS/DOM、真实打包 Electron 交互、无障碍/对比度/键盘/屏幕阅读器、性能/内存/网络采样；不能用截图或单测替代真实功能/权限/恢复验证。
- 关键场景必须在 960×640、1280×800、1440×900 验证；390px 仅 renderer 响应式检查。Windows 预览是最终打包范围，不宣称其他平台/正式签名发布。
- 最终独立验收由未参与实现的新 Agent 执行；实现者自测、现有 S6/G2/Files/Stickers/Moments 证据与旧 v4 证据不能替代本契约的 11.x 最终验收。

## 2. 需求映射

| OpenSpec Requirement | 验收场景 |
|---|---|
| 全部用户可见能力的真实界面入口 | CLI-AUTH-01、CLI-ID-01、CLI-REL-01、CLI-GROUP-01、CLI-CONV-01、CLI-ONLINE-01 |
| 扩展消息类型、媒体和流式消息收发 | CLI-MSG-01/02/03、CLI-MEDIA-01/02、CLI-STREAM-01/02 |
| 消息操作、搜索和通知设置 | CLI-OP-01、CLI-SEARCH-01、CLI-NOTIFY-01、CLI-NOTIFY-02 |
| 多端状态、同步与大型数据性能 | CLI-SYNC-01、CLI-SEND-01、CLI-PERF-01 |
| 桌面 UI 合同、无障碍与真实打包验证 | CLI-A11Y-01、CLI-PACK-01、CLI-PACK-02 |

## 3. 可执行场景

### 3.1 导航、页面与真实能力入口

- **CLI-AUTH-01**：真实注册/登录/刷新/登出/会话撤销后，AuthGate 只显示对应真实状态；切换账号清空旧 Query/IndexedDB/草稿/选择/实时任务，旧账号数据不闪现；未认证/未知路由不渲染业务数据、不发任意代理请求。
- **CLI-ID-01**：`/settings` 读取/修改真实本人资料（昵称/头像/bio/允许字段）、全局 receive 设置、设备会话列表/登出；`/v1/sync` v5/多设备收敛；失败保留当前真实值，不伪造已保存，不显示虚假的通知账号/平台管理员控制台入口。
- **CLI-REL-01**：`/contacts` 真实好友搜索/申请/审批/备注/黑名单流程；待处理计数、好友状态、黑名单/解除和另一设备收敛；空/错误/无权限/加载不假成功，不展示假示例用户。
- **CLI-GROUP-01**：`/contacts`/聊天内真实群创建、入群申请/审批、群资料/成员搜索分页/角色/禁言/公告/邀请/踢出/转让/退出/解散；角色/权限/epoch 冲突/移除/重入收敛/加载更多真实可用；管理员/普通成员/非成员可见操作符合服务端。
- **CLI-CONV-01**：会话列表真实排序/分页/未读/置顶/免打扰/清除/隐藏/删除/设置（含版本冲突/多端同步）；`/` 选中会话/隐藏恢复/清除边界正确；刷新/重启/重连后从真实服务恢复，不恢复假旧状态。
- **CLI-ONLINE-01**：联系人/群成员资料显示真实在线平台订阅/快照，不显示 device/session/connection/token/background；断线/重连/撤销后按 WS v5 收敛；未知/依赖失败显示状态不可用而非假在线/离线。
- **CLI-NAV-01**：路由/导航 `/`、`/contacts`、`/moments`、`/search`、`/settings` 及查询深链中真实可用；无权限 room/message 深链稳定拒绝、不跨账号残留、不制造第二客户端/第二 QueryClient；现有 moments/stickers/files 页面保留。

### 3.2 消息类型、媒体、流式与操作

- **CLI-MSG-01**：真实发送/接收/历史/刷新覆盖契约全部注册 token（text/image/voice/video/file/@/merge/card/location/custom/typing/quote/advanced/markdown/不触发/仅在线/回应/stream/business notification/未知降级），composer/renderer 与最终注册表一致；未知/custom 保留可读身份不误删，形态错误/无权限不显示成功。
- **CLI-MSG-02**：消息合并/去重：历史/WS v5/`/v1/sync`/操作响应按 `message_id`/`client_msg_id`/`room_seq`/version 合并，重复/重连/分页/乱序不出重复气泡或回滚撤回/删除/清除；并发发送/发送失败/未知 ACK/接受后未持久化/重连边界均真实显示。
- **CLI-MSG-03**：复杂类型与回应/引用/合并/位置/卡片/自定义/业务通知安全渲染，引用/合并无权上下文不泄露；撤回/删除/清除/多选/复制/转发/引用按权限和最终消息 API 生效；搜索/历史/同步不复活；真实错误/禁用状态可操作。
- **CLI-MEDIA-01**：真实 Electron 文件选择、麦克风录音、摄像头/视频选择与上传（单请求/分片/表单按最终 Files 对象契约），真实进度/取消/失败重试/成功状态；权限拒绝/无设备/取消/网络失败显示真实错误，不生成假进度/假音频/假视频/假文件。
- **CLI-MEDIA-02**：图片预览/缩略图、语音播放、视频播放、文件下载/保存、群头像/Sticker/Moments 媒体真实显示/播放/保存；未授权/文件撤回/清除/删除/对象失效后拒绝并移除/不可用；CSP/IPC 不暴露长期 URL/key/凭据，不把假媒体当真实。
- **CLI-STREAM-01**：真实 Stream 创建→`stream.chunk` 增量→`stream.completed`/HTTP 终态；`start_index` 幂等合并/缺口 HTTP 补齐/结束与终态区分；重连/页面刷新/服务重启后同一 message_id 继续恢复已确认片段和终态；不重复全文、不丢片段、不把 end 当持久化完成。
- **CLI-STREAM-02**：流式终态失败/重试/超时/服务不可用显示真实未完成/错误/重试，不显示假完成；同时有普通消息/未持久化消息/临时消息时 UI 阶段与真实事件一致，最终历史/搜索与客户端显示一致。
- **CLI-OP-01**：撤回/删除/清除/已读/未读/置顶/会话设置/多选/转发/定位在真实 UI+后端应用；错误/越权/冲突稳定提示，另一设备/历史/同步收敛；已撤回/删除/清除内容在列表/搜索/历史/通知中不复活。

### 3.3 搜索、通知与系统设置

- **CLI-SEARCH-01**：真实 `/search` 输入关键字/类型/时间/会话范围，加载/分页/取消/失败状态；结果只显示权限内真实消息，无 mock/空成功；点击结果打开 `/` 对应会话/消息上下文，未加载窗口按序号/历史加载，不可见/已删除显示不可用；跨会话/越权不泄露。
- **CLI-SEARCH-02**：索引延迟/失败/worker 不可用/无结果/关键字超限/筛选非法时 UI 显示真实错误/空态并允许重试；搜索历史和详情与消息/会话事实一致；不能因过期结果展示已删/已撤回/已清除消息。
- **CLI-NOTIFY-01**：`/settings` 全局接收设置、会话 `recv_msg_opt`、设备推送 token 注册/更新/删除、角标与 provider 状态真实读取/写入；无权限/未登录/Notifications 未实现/供应商不可用时显示真实不可用/具体错误，不能伪造已启用/已送达。
- **CLI-NOTIFY-02**：真实 Electron 系统通知权限允许/拒绝/撤销；前台/后台、会话免打扰/不通知、全局设置和真实消息/未读/角标共同决定是否展示；多设备/多平台独立，某设备失败不覆盖其他设备，通知重复/重连/重试不显示假送达，不绕过设置。
- **CLI-NOTIFY-03**：通知设置/角标/系统权限改变经同步/重连在另一设备收敛；provider/token 失效后 UI 显示真实状态并可重新注册；敏感 token/凭据不进 DOM/日志/证据。

### 3.4 多端同步、发送阶段、性能与安全

- **CLI-SYNC-01**：真实双设备/断线/节点切换：A 设备修改已读/置顶/资料/群设置/清除/隐藏，B 设备错过 WS 后重连经 `/v1/sync` v5/增量/历史收敛；同步失败/分页失败/`reset_required` 按最终协议恢复，不丢确认数据、不清成假空、不保留旧账号旧数据。
- **CLI-SEND-01**：真实发送完整阶段：本地待发→发送中→accepted（无 room_seq）→服务端消息/序号/持久化（真实 seq 可校对）→历史/同步确认；ACK 丢失/未知结果重试同一 client_msg_id，不重复消息/气泡/序号；取消仅未接受时有效，不接受未知结果伪造取消成功。
- **CLI-PERF-01**：真实大群（≥500 成员）、长历史、搜索、流式、联系人/群/会话批量、媒体懒加载在 1/5/10 并发或真实窗口下测量渲染/内存/网络/首屏/滚动/输入延迟/P50/P95/P99；虚拟化/取消/有界缓存有效，长历史不全量加载、网络不风暴、主线程不冻结；阈值由 11.14/总体验收冻结，未测 blocked。
- **CLI-PACK-01**：真实打包 Electron（Windows 预览、普通 ACL 临时路径验证）加载生产构建，连接真实后端/Gateway/Notifications/Files/MinIO；认证、资料、联系人、群、会话、消息类型、媒体权限/拒绝、搜索、流式、通知、重连/多端、设置和错误态真实运行；刷新/重启窗口/重开应用状态从真实服务恢复，不依赖 dev server/proxy。
- **CLI-PACK-02**：打包应用安全边界：Main 持有 token/服务请求；renderer 无 token/长期对象 URL/MinIO/内部 URL；Preload 窄方法/参数/body/响应校验；`nodeIntegration=false`/`contextIsolation=true`/`sandbox=true`/`webSecurity=true` 保持；CSP 无任意脚本/外部网络放宽；导航/新窗/权限/文件路径受控；跨账号/错误 frame/IPC 注入/恶意 URL 拒绝。
- **CLI-A11Y-01**：桌面 UI 合同验证：light/dark 语义主题中可读文字对有效背景 ≥4.5:1；键盘/焦点/滚动/对话框/组合框/菜单/Sheet 可用；屏幕阅读器名称/角色/状态/错误/当前项正确；触控目标约44px、禁用/加载/错误状态可辨；reduced-motion 生效；960×640/1280×800/1440×900 布局和 390 dev 响应式检查；无第二 UI 框架/主题/缓存。

## 4. 执行任务映射与退出条件

| 任务 | 对应场景 |
|---|---|
| 11.2 WS v5/`/v1/sync` v5/合并 | CLI-AUTH-01、CLI-SEND-01、CLI-SYNC-01、CLI-MSG-02 |
| 11.3 消息类型/渲染/降级 | CLI-MSG-01/02/03、CLI-STREAM-01 |
| 11.4 媒体权限/上传/播放 | CLI-MEDIA-01/02、CLI-NOTIFY-02 |
| 11.5 联系人/申请/备注/黑名单 | CLI-REL-01、CLI-ONLINE-01 |
| 11.6 群管理与申请/角色 | CLI-GROUP-01、CLI-CONV-01 |
| 11.7 会话 UI/设置/删除恢复 | CLI-CONV-01、CLI-OP-01、CLI-SYNC-01 |
| 11.8 撤回/删除/清除/搜索/定位 | CLI-OP-01、CLI-SEARCH-01/02 |
| 11.9 已读/待发/多端 | CLI-SEND-01、CLI-MSG-02、CLI-CONV-01 |
| 11.10 流式/重连/失败 | CLI-STREAM-01/02 |
| 11.11 通知设置/令牌/系统通知 | CLI-NOTIFY-01/02/03 |
| 11.12 在线状态 UI | CLI-ONLINE-01、CLI-REL-01 |
| 11.13 桌面 UI/无障碍 | CLI-A11Y-01、CLI-NAV-01 |
| 11.14 大群/长历史/虚拟化性能 | CLI-PERF-01 |
| 11.15 真实打包 Electron E2E/安全 | CLI-PACK-01/02、CLI-A11Y-01 |

- 11.1 只要求契约/验收计划/来源/OpenSpec/链接检查；11.2 已完成协议/同步/消息结果/缓存合并的真实依赖/打包自测；11.5 已通过真实打包 Electron 联系人/批量备注 UI 自测（见 §9）；11.9 已通过真实打包 Electron 双设备/重连/ACK 丢失自测（见 §6）；11.12 已通过真实打包 Electron + 双 Gateway 在线状态/订阅 UI 自测（见 §8）；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 逐项实现并保存真实依赖/打包证据。任何旧 v4/Sync token/S6 mock 证据不能替代；现有 Stickers/Moments/Files/G2 证据只作回归基线。
- 最终独立验收由未参与实现的 Agent 重跑关键真实子集；结论只能是 `passed/failed/blocked`，未执行/环境不可用项不被其他通过项抵消。通过不授权提交/推送/归档/部署/清库/切 live。

## 5. 任务 11.2 执行状态（2026-12-19）

- 当前实现通过 19 个打包 Electron E2E 文件/25 个测试（18 个文件/24 个测试连接真实后端；1 个本地协议 fixture），类型检查通过、Web 单测 123/123；覆盖 CLI-AUTH-01/SEND-01/SYNC-01/MSG-02 的协议/同步/消息结果/缓存合并路径，重点为同游标同步回退、`reset_required` 与恢复、真实丢失 ACK 的同键重试、双 Gateway 多设备、账号缓存隔离。
- 证据与边界见 任务 11.2 报告。完整场景的其余页面/能力操作、无障碍、性能与最终独立验收仍由 11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 完成；旧版本客户端入口/UI 清理已于任务 11.16 完成（2.6/2.7 的协议解析器与测试清理见 §7）。

## 6. 任务 11.9 执行状态（2026-12-19）

- 隔离 143 栈（Identity/Collaboration/双 Gateway/消息 Worker；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；端口 40301-40304）上，当前工作树重新打包的 Electron 运行 5 个 E2E 文件、8 个测试全部通过（0 failed）；Web typecheck exit 0、单元 123/123。
- 新 [chat-multidevice-read.e2e.mjs](../../syncwave-web/tests/chat-multidevice-read.e2e.mjs) 覆盖同一用户两台打包 Electron 分别连接两个真实 Gateway：双端显示未读、A1 已读后 A1 未读消失、A2 不刷新/不重载通过真实 `/v1/sync` 校准收敛；真实 read-state 的 `max_seq`/`last_read_seq`/`unread_count` 与持久消息 `room_seq` 校对。
- 既有 `chat-two-node`（1/1）、`chat-pending`（3/3）、`chat-reconnect`（1/1）、`chat-send-status`（2/2）覆盖双节点已读、待发/延迟 ACK/IndexedDB/协作中断、断线重连和 100 次真实丢 ACK 同键恢复；测试断言了真实 `待确认`/`已接受`/检查发送结果等阶段。
- 证据见 任务 11.9 报告。本轮无生产源码/迁移/package.json 变更，仅新增 E2E 与 evidence；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 其余 UI/无障碍/性能/最终打包全链路验收仍未完成。

## 7. 任务 11.16 执行状态（2026-12-19）

- 参考 Web/Electron 当前协议入口清理：`syncwave-web/tests/realtime-v3.e2e.mjs` 重命名为 `realtime-v5.e2e.mjs`；`package.json` 的脚本改为 `test:e2e:realtime-v5`；README 当前命令和任务 2.6 历史报告链接同步更新。
- 删除 4 个无当前引用的旧协议 v3 夹具文件（`realtime_ws_v3.mjs`、`realtime_sync_v3.mjs`、`realtime_sync_v3_size.mjs`、`realtime_v3_frames.mjs`）；当前代码/测试/package 搜索旧协议版本、旧 token、旧入口、旧夹具名称为 0 匹配。
- 当前工作树重新打包 Electron 通过 `pnpm --dir syncwave-web pack:dir`；Web typecheck exit 0、Web 单测 123/123、协议测试 8/8；真实打包 Electron Main 协议 E2E `realtime-v5.e2e.mjs` **1/1**，真实隔离 144 栈上的真实后端 E2E `chat-multidevice-read.e2e.mjs` **1/1**。
- 证据见 任务 11.16 报告。无生产运行时/协议逻辑变化；`legacyUuid` 最终 Snowflake ID 负向断言和文档化的 preview avatar 行为按当前契约保留。11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 的其余 UI/无障碍/性能/最终打包全链路验收仍未完成。

## 8. 任务 11.12 执行状态（2026-12-20）

- 隔离 `syncwave-presence-ui` 栈（Identity/Collaboration/双 Gateway/消息 Worker；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；端口 41501-41504；Identity 3/Collaboration 21/Notifications 3 迁移）上，当前工作树打包的 Electron 45.7.0（普通 ACL 副本）运行 `chat-presence.e2e.mjs` **1/1** 通过。
- 覆盖 CLI-ONLINE-01：B 的 iOS/Android 分别连接 Gateway A/B 时联系人资料卡显示 `在线 · Android、iOS`；真实定向会话撤销后仅显示 Android，设备全部关闭后显示离线；群信息 Sheet 中 B 在线、C 离线；A 的 Gateway A 断线期间显示 `状态不可用`，恢复后重新订阅，B iOS 重连后恢复双平台。UI 页面与 presence 文本不包含 B 的 token/session/device ID、background 或 device 名。
- 实现为 WS v5 严格 presence 帧解析、Main 窄 IPC、连接级瞬态状态和联系人/群成员 UI；Web typecheck exit 0、Web 单测 **132/132**。证据见 任务 11.12 报告。本次未启动 Files/MinIO/Social/Notifications server；群信息宽屏侧栏分支未单独重跑；其他 UI/无障碍/性能/最终全链路仍归 11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15。

## 9. 任务 11.5 执行状态（2026-12-20）

- 隔离 `syncwave-contacts-ui` 栈（Identity/Collaboration/双 Gateway/消息 Worker；PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17；端口 41601-41604；Identity 3/Collaboration 21/Notifications 3 迁移）上，当前工作树打包 Electron 45.7.0（普通 ACL 副本，exe/asar 哈希与工作区一致）通过两套真实 E2E：既有 `chat-contacts.e2e.mjs` **1/1**（35.4s，发送/接受申请、单条备注、解除好友/恢复、拉黑隐私与黑名单、1280/390 页面）和新 `chat-contacts-batch.e2e.mjs` **1/1**（23.6s）。
- 新套件覆盖 CLI-REL-01 的批量联系人路径并真实观察：无好友空态、实际“新的朋友，1 条待处理申请”、精确用户名查询/真实未找到错误、键盘打开/选择/提交/关闭与焦点恢复、加载态（真实 Collaboration 转发的响应短暂驻留，无假响应）、两行更新成功、部分成功与真实好友关系变化行错误、390px 无横向溢出；对话框对比度检查通过。
- 实现包含 Main 精确 `PATCH /v1/contacts` allowlist/body 校验（1..100 唯一 SnowflakeId、0..60 Unicode 字符）、renderer 批量备注 API/结果校验、联系人标题栏批量备注 Dialog 与逐行结果；写后等待新的完整 v5 `contacts` 轮次确认，不写第二关系缓存。精确用户名查询、公开资料按 ID、待处理计数、单条备注和黑名单继续走既有 v5/Identity 权威路径；`POST /v1/contacts/import` 仍未进入 renderer allowlist。
- Web typecheck exit 0、Web 单测 **135/135**、定向 ESLint exit 0、Rust 构建通过、`pnpm pack:dir` exit 0。证据见 任务 11.5 报告。本轮结束后 OpenSpec 进度 **104/126**（remaining 22，task_id=103 done=true）。
- 本任务仅完成关系链 UI/批量备注切片；11.3-11.4、11.6-11.8、11.10-11.11、11.13-11.15 及其余 UI/无障碍/性能/最终独立验收仍未完成。当前主题默认 `primary` 按钮的全局对比度仍由 11.13 审计。
