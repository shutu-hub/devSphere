# 06 客户端交互与状态模式调研（好友/群/会话状态/撤回/文件图片/表情）

日期：2026-12-16；阶段：Phase 0 只读调研；范围：微信式基础 IM 在 Electron/React 客户端上的交互、状态与边界，不冻结表结构/API/协议，不修改业务代码、OpenSpec、tasks、AGENTS、README 或配置。

关联：[执行计划](../../wechat-im-parity-plan.md)、[桌面 UI 合同](../../../engineering/desktop-ui-design-contract.md)、[Chat Design Freeze](../../../engineering/chat-ui-design-contract.md)、[02 群调研](02-groups.md)、[04 文件/媒体调研](04-files-media.md)、[05 表情调研](05-stickers-emoji.md)、[G2 UI 规格](../../../../openspec/changes/g2-contacts-groups/specs/contacts-groups-ui/spec.md)。

## 0. 结论摘要

1. **入口最小化，不重建聊天壳。** 现有“消息 / 会话栏 / 主区”三栏保持不变；导航轨启用当前 disabled 的“通讯录”，新增一个通讯录工作区；好友申请、添加朋友、备注编辑、图片预览用 Dialog；“成员”Dialog 升级为“群信息/群管理”；置顶/免打扰进入会话行菜单，撤回进入消息操作菜单；文件、图片、表情入口都放在现有 composer 工具栏内。不新增独立好友页路由、第三缓存或独立文件管理器。
2. **权威数据仍在 TanStack Query。** 联系人、好友申请、房间成员上的置顶/免打扰、群资料、成员分页、文件元数据、文件消息的读取时视图、表情类文件消息都进入 Query；Zustand 只放通讯录选中项/区块、表单与菜单、弹窗、上传任务的进度/取消句柄、输入框草稿、待发展示。现有 IndexedDB pending 仍是唯一待发记录；不可把联系人/文件/置顶写进第二 store。
3. **“置顶/免打扰”是每用户、跨设备的会话设置，且与群禁言语义隔离。** UI 只保存一个“消息免打扰”布尔状态并显示 `BellOff` 标识；不改现有已读/未读语义，不承诺 OS 通知效果（本轮无 Notifications/推送消费者）。群“全员禁言”和成员“禁言”分别由 `rooms.mute_all`、`room_members.muted_until` 驱动，与“消息免打扰”在文案、位置和图标上区分。02 已明确本切片不为免打扰加列，具体字段/API 由 Wave 2 冻结。
4. **置顶采用“扁平会话列表内置顶”的最小模型。** 借鉴 Tinode 的按用户 `pinTopic` 排序与置顶标记；不采用 Mattermost/Rocket.Chat/Element 的 Favorites 分组或标签页，避免新增列表层级。排序派生自服务端权威字段（置顶优先，再沿用现有 `last_activity_at`/ID 稳定排序），不做只存在于前端的置顶，不在服务端成功前把排序写成既定事实。
5. **撤回保留现有 tombstone 语义，不照搬开源客户端的硬删除。** 开源项目确认弹窗针对的是“删除消息”，Syncwave 的撤回是保留 `room_seq`、清空正文的墓碑；仍借鉴它们：菜单可用性先由服务端权限/时限决定、确认和危险动作聚焦、失败不清正文、完成后更新版本。当前客户端“每条自己的消息都常驻撤回按钮”应改为消息菜单动作；删除/撤回资格不硬编码秒数，不入本地倒计时。
6. **文件/图片必须新增受控文件通道，不能走现有 `chat:request`。** `chat:request` 只允许白名单 JSON 路由、64 KiB 请求和 2 MiB 响应，且 renderer 没有 token；CSP `img-src 'self' data:` 也不允许加载远程或 blob 图片。04 建议方向为服务端代理流式上传、无预签名直传、元数据归 Files、下载每次按消息/房间上下文授权；UI 需要新的窄文件 IPC（或受控 BFF 网络层）、进度/取消、下载保存和鉴权图片字节显示。**禁止**在 renderer 放 token、对象 URL、预签名 URL 或任意地址的 IPC。图片表情同理。
7. **“表情包”按 05 的最小结论实现，不先造贴纸目录/商店。** 本轮 UI 为：内置 Unicode emoji 选择器（客户端自带数据）+ 账号本地“最近使用”+ 通过 Files 上传图片并作为文件/图片消息（可呈现为表情）；不做命名自定义 emoji 服务端目录、不做 pack/store、不做收藏同步、不做第三方 GIF 服务。05 已确认本地无任何贴纸包实现、命名目录证据不是本轮必需；UI 不得把 Element 的 iframe/widget 贴纸选择器当作现成方案。
8. **新内容类型必须同时升级协议/校验/待发，不能只改 HTTP。** 当前 `message.created` 解析把 `content_type` 硬编码为 `text/plain`；待发记录和发送 API 也硬编码。图片/文件/图片表情需要可校验的固定内容信封（只含文件 ID 等最小引用，不含文件元数据/URL），并同步更新客户端解析、MessageView 渲染回退、pending 可重试指纹和旧协议 reset 策略。
9. **群 UI 按服务端角色与版本收敛，不造假系统消息。** owner/admin/member 权限展示以冻结权限矩阵为准，未知角色按最小权限处理；资料修改用 `profile_version`、成员操作用 `membership_epoch/acl_version`，403/409 后读取真实状态，不自动用旧版本重试。群名字/公告/角色/禁言变化由操作响应或下一轮 `/sync` 进入 Query，不新增 WS 帧、不写伪造系统消息、不改 `last_activity_at`；无头像文件前不显示假头像。
10. **真实 E2E 必须覆盖新 IPC 安全边界、双用户/双设备状态与真实 Files/MinIO。** 当前 Electron host-level E2E 阻塞项仍未闭合；最终验收不得用浏览器或 mock 代替真实 Electron，主机级限制未解决时保留 `blocked`。新 UI 至少覆盖 960×640、1280×800、1440×900、390px renderer 路径、对比度、键盘/焦点、IME、reduced motion、权限/冲突/断线/重连与真实文件上传/取消/下载/预览。

### 0.1 与并行 briefs 的对齐

- 群：采用 [02-groups.md](02-groups.md) 的结论——固定 owner/admin/member；`profile_version`、`acl_version`、`membership_epoch` 守卫；资料/角色/禁言不新增 WS 帧，跨设备由操作响应和下一轮 `/sync` 收敛；无假头像、无假系统消息。本 brief 不重新设计这些后端语义，只给客户端交互/状态。
- 文件：采用 [04-files-media.md](04-files-media.md) 的结论——服务端代理流式上传、不预签名直传；消息正文只存文件 ID，不复制元数据；下载每次带消息/房间上下文授权、不暴露对象存储 URL；图片表情复用文件/图片消息。本 brief 只补充 UI 状态、Electron 窄 IPC 和可访问性要求。
- 表情：采用 [05-stickers-emoji.md](05-stickers-emoji.md) 的结论——内置 Unicode emoji + Files 图片表情消息 + 本地最近；服务端命名自定义 emoji/收藏/贴纸包不在本轮冻结。本 brief 只补充选择器、插入/键盘、最近列表和不可用回退的 UI 约束。

## 1. 证据约定与版本

本地 `research/repos/` 的克隆仅用只读源码；`mattermost`、`Rocket.Chat`、`zulip` 含真实客户端，`stoatchat`、`element-synapse` 只有服务端/规格代码，**不含 Stoat/Element Web 客户端**。因此 Stoat 客户端、Element Web、Tinode Web、OpenIM Flutter Demo 采用外部仓库的固定 commit 只读核对，行号对应下表 commit；不是把文档当证据。若 Lead 要求全部证据本地可复现，需要另行授权把客户端仓库纳入 `research/repos/`。

| 简称 | 仓库与 commit | 用途 |
| --- | --- | --- |
| MM | `research/repos/mattermost` @ `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` | Mattermost webapp |
| RC | `research/repos/Rocket.Chat` @ `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9` | Rocket.Chat Meteor client / ui-* packages |
| ZL | `research/repos/zulip` @ `03386f8f584a1008ac816459200108138d2b923c` | Zulip web client |
| SW | `https://github.com/stoatchat/for-web` @ `b3fabdeda07a844dd8ee00abcd9f3301634b9cf0` | Stoat for Web 客户端（SolidJS） |
| EW | `https://github.com/element-hq/element-web` @ `c54240c40b00f614408cab6c748c66c43f9cb39b` | Element Web 客户端 |
| TW | `https://github.com/tinode/webapp` @ `36ac427915dadcd576ef72c1b1414260fa3ae5bd` | Tinode web app（WhatsApp 风格） |
| OI | `https://github.com/openimsdk/openim-flutter-demo` @ `06480b8539224c80374e6c1fb4b8e529b9a4ba7a` | OpenIM Flutter 参考客户端（移动端） |

当前 Syncwave 代码证据以工作区文件路径:行号引用，路径前缀为 `syncwave-web/` 或 `research/repos/`。本 brief 只给界面与状态建议；性能/SQL/迁移由其他 brief 负责。

## 2. 现有 Syncwave 客户端事实与约束

### 2.1 当前可直接复用/必须改动的点

| 现状 | 代码位置 | 对 UI/状态的影响 |
| --- | --- | --- |
| 导航轨“联系人”按钮存在但 disabled | `syncwave-web/src/app/desktop-shell.tsx:143-150` | 启用入口后需要主区切换；不另开窗口/第二 SPA |
| 会话行仅显示标题、预览、时间、未读点；排序只看 `last_activity_at` 后 ID | `syncwave-web/src/features/chat/chat-workspace.tsx:17-60,84-153` | 需要行级菜单（置顶/免打扰）和置顶字段；行本体是 `<Button>`，加菜单后要拆成“主按钮 + 同级菜单触发”，避免嵌套按钮 |
| 私聊标题靠成员查询/用户资料推导，不包含备注 | `syncwave-web/src/features/chat/chat-parts.tsx:17-44` | 备注显示优先级（备注 > 资料名 > 用户名）需要在同一处实现；不要为备注另造 store |
| 成员 Dialog 仅 owner 可管理；角色标签只区分“群主/已禁言”；所有写操作带 `expected_epoch`，409 会 refetch | `syncwave-web/src/features/chat/members-dialog.tsx:23-101,124-208,222-310` | 可复用为“群信息”主体；需补 admin 角色、群资料/公告/全员禁言、权限矩阵、owner 转让/解散入口与危险操作确认；不能只在客户端判定权限 |
| 自己的每条未撤回消息都常驻“撤回”按钮；无确认/时限 UI；失败就地显示 | `syncwave-web/src/features/chat/message-list.tsx:60-108`；`format.ts:14,45-50` | 改为消息菜单动作；增加服务端资格/时限依据、pending 不可撤回、成功 tombstone；保持失败可见 |
| 正式查询只有 rooms/messages/members/profile；Query 默认 `retry:false`、不 focus/reconnect 自动 refetch | `syncwave-web/src/features/chat/queries.ts:6-47`；`query-keys.ts:1-6` | 新实体加入同一约定；联系人/申请/群资料/文件元数据不要建第二缓存 |
| Zustand 仅 selectedRoom/drafts/pending/connection/storageError；pending 持久化在 IndexedDB | `syncwave-web/src/features/chat/chat-store.ts:5-66`；`model/pending.ts:1-120` | 置顶/免打扰/联系人必须由 Query 持有；新增 UI 状态才放 Zustand；上传任务可作本地交互态 |
| renderer 只校验 `content_type: 'text/plain'`，待发/发送也硬编码文本；未知 content_type 的实时帧会被丢弃 | `syncwave-web/src/shared/realtime/protocol.ts:17,104-165`；`shared/api/chat-validation.ts:38-48`；`model/pending.ts:9-20`；`shared/api/chat.ts:139-146` | 文件/图片/表情发送是协议级改动，不能只做发送按钮 |
| 聊天 HTTP 走 Main 白名单路由：JSON-only、请求 64 KiB、响应 2 MiB、15 s 截止、无任意路径 | `syncwave-web/electron/chat-policy.mjs:4-5,17-35,95-174`；`electron/main.ts:482-484` | 文件上传/下载/预览不能复用 `chat:request`；需要单独受控文件 IPC/路由与进度/取消/字节边界 |
| 严格 CSP：`connect-src` 开发时仅 `'self'`/打包时 `'none'`，`img-src 'self' data:`；新窗/导航/权限全部拒绝；sandbox/contextIsolation 开启 | `syncwave-web/electron/main.ts:509-535`；`electron/preload.ts:1-40` | renderer 不能直接 fetch 文件或外链图片；若用 blob 预览须最小化修改 `img-src` 并补安全测试，不能放开 `connect-src`/导航 |
| 已有真实 Electron E2E、布局/对比度/焦点测试工具 | `syncwave-web/tests/chat-layout.e2e.mjs:6-79`；`tests/electron.e2e.mjs:185-214`；`tests/contrast.mjs` | 新 Surface 必须复用同一真实 Electron 验证框架，覆盖 44px/焦点/对比度/reduced-motion；不能只截图 |

### 2.2 硬约束

- 只用 shadcn/ui 官方组件源码 + 主题语义 token；不引入第二 UI/表单/缓存框架、不新增 hex 色板。现有 `Empty/Alert/Badge/Dialog/Button/Input/Label/Textarea/ScrollArea/Message/Bubble/Avatar` 直接复用；新增组件必须先登记、从官方 registry 生成。界面文案保持微信式克制，不塞阶段徽标/范围说明；未实现能力用真实空态/错误态。
- 正式实体只在 TanStack Query；HTTP/WS/sync 合并保持现有规则（`syncwave-web/src/features/chat/model/*`），不在 UI 里本地构造或持久化权威实体。`pending` 继续用现有 IndexedDB + 对账流程。
- renderer 不拿 token、不拿文件 URL、不做任意网络请求；Main/Preload 不暴露原始 IPC/任意 URL。新文件能力必须是窄方法、白名单参数、可取消、有字节/时限边界，并在退出/切换账号/关闭窗口时清理。
- 本轮无 Notifications/推送、消息搜索、消息编辑、语音视频、Social/RTC、公开群/二维码。不得把 Mattermost/RC/Stoat 的桌面通知、声音、设备、push 设置、GIF 搜索或贴纸商店搬进 Syncwave。
- 可访问性：可读文案对有效背景 ≥4.5:1、主要触控目标约 44px、焦点环清晰、Dialog/Menu 关闭焦点归还、键盘可达、状态不只靠颜色、尊重 reduced motion、390px 不整页横向溢出。只读/禁用必须给真实原因。

## 3. 代码证据（按功能分组）

> 表中“项目@commit”均来自第 1 节；路径相对各自仓库根。语义与 Syncwave 不一致之处已在“观察”和后续章节标明，不能直接当后端结论。

### 3.1 好友申请 / 通讯录 / 备注

| 项目 | 路径:行号 | 观察（可借鉴/不可照搬） |
| --- | --- | --- |
| OI | `lib/pages/contacts/contacts_view.dart:17-50` | 通讯录首页把“新的朋友/新的群”放最前，用真实计数决定是否显示未读；下面是“我的好友/我的群”。入口极简、无目录搜索。 |
| OI | `lib/pages/contacts/friend_requests/friend_requests_view.dart:28-85` | 申请列表按方向区分：自己发出的显示“等待验证/已拒绝/已同意”，收到的待处理项给出“查看”入口；显示申请附言；由真实 `FriendApplicationInfo` 驱动。 |
| OI | `lib/pages/contacts/friend_requests/process_friend_requests/process_friend_requests_view.dart:38-99` | 申请详情展示申请人、附言，底部并排“拒绝/接受”；拒绝按钮 `height: 44.h`；操作直接触发真实 SDK。 |
| OI | `lib/pages/contacts/send_verification_application/send_verification_application_view.dart:17-48`；`lib/pages/contacts/user_profile_panel/set_remark/set_remark_view.dart:17-45` | 发送验证页顶部“发送”+自聚焦输入；备注页顶部“保存”+自聚焦输入+长度限制（16）。说明微信式“单字段编辑页 + 顶栏保存”的模式，不等于必须做独立路由。 |
| SW | `packages/client/src/interface/Friends.tsx:76-101,121-166,186-204,228-232,283-308` | 按 friend/online/incoming/outgoing/blocked 分类；左侧导航有 Pending 数量徽标、Blocked 分组；空列表有真实占位；行可聚焦并打开资料/上下文菜单。 |
| SW | `packages/client/components/modal/modals/AddFriend.tsx:21-62,66-131` | 用户名 + 4 位 tag 精确输入；粘贴自动拆分；校验错误在 Supporting 文案；提交调用 `POST /users/friend`，失败用 `showError`；按钮受表单校验禁用。没有模糊搜索。 |
| TW | `src/widgets/contact-list.jsx:74-84,96-141`；`src/views/contacts-view.jsx:32-59` | 联系人可按私有 `comment`/公开名过滤；行显示私有评论/备注、在线/未读/置顶；contacts view 排除 blocked/archived 并用 `pinned` 优先排序。 |
| TW | `src/widgets/tag-manager.jsx:43-89,99-124,146-160` | 私有 tag 编辑的增删、长度校验、空态、保存/取消；属于 owner 私有数据，和公开 profile 区分——最接近 WeChat 备注的数据边界。 |
| TW | `src/widgets/invitation.jsx:19-36` | 会话邀请提供 Accept/Ignore/Block 三动作；是邀请而非好友申请，只能作为“接受/拒绝/阻断”交互参照。 |
| RC | `apps/meteor/client/views/contacts/ContactsTab.tsx:35-36,51-66,110-145`；`packages/ui-contacts/src/ContactEdit.tsx:57-115,121-125` | 真实联系人列表/搜索/加载/错误/空态，错误与空态分开；资料编辑表单保存后 invalidate 查询并用 toast 展示成功/错误。RC 的联系人是工作区/omnichannel 通讯录，不是社交好友关系。 |
| RC | `packages/ui-contacts/src/ContactMenu.tsx:35-68,99-133` | 收藏/编辑/删除菜单；删除用 danger 确认弹窗并显示联系人名；并非好友申请。 |
| MM | `webapp/channels/src/components/more_direct_channels/more_direct_channels.tsx:147-161,314-344` | “Direct Messages”弹窗用 debounce 搜全目录（`searchProfiles`），列表有 loading；与 Syncwave“仅精确用户名、无目录”相反，作为**反例**。 |
| MM | `webapp/channels/src/components/user_settings/general/user_settings_general.tsx:98-100` | nickname 是用户自己的全局资料字段，其他人可见并可搜；不是私有联系人备注，不能照搬。 |
| EW | `apps/web/src/components/views/rooms/RoomPreviewBar.tsx:489-541` | 房间邀请显示邀请人/邀请理由，操作是 Accept / Decline / Decline and block；是邀请而非好友申请，但接受/拒绝/阻断三动作与好友申请相似。 |

**门禁与缺口（必须保留）：** 直接实现“好友申请”客户端的本地/公开样本只有 **OI、SW** 两个；EW 是房间邀请、TW 是会话邀请，RC/MM 是通讯录/目录/直接消息，不是好友关系。**直接实现“私有关系备注”的只有 OI**；TW 的私有 tag 是近似，MM nickname/RC contacts edit 均不是“用户私有、只对自己可见的关系备注”。因此本类的“好友申请/私有备注”不满足“3 个客户端直接实现”的严格门禁；本 brief 可以给出交互与状态模式，但不能据此声称表/接口已获三开源验证，Lead 需补充证据（例如 OpenIM 其他客户端仓库）或记录例外并交最终审核。

### 3.2 群资料 / 群成员 / 角色管理

| 项目 | 路径:行号 | 观察（可借鉴/不可照搬） |
| --- | --- | --- |
| OI | `lib/pages/chat/group_setup/group_setup_view.dart:25-47,78-111,124-236` | 群设置：owner/admin 可改组头像/群名（有编辑图标），成员宫格显示群主标记、加/减成员入口、查看全部；owner 有“群管理/解散群聊”，普通成员只有“退出群聊”；owner 才能进管理页。展示按角色隐藏，不假成功。 |
| OI | `lib/pages/chat/group_setup/group_member_list/group_member_list_view.dart:20-32,117-120,242-269`；`lib/pages/chat/group_setup/group_manage/group_manage_view.dart:24-25`；`lib/pages/chat/group_setup/group_manage/group_manage_logic.dart:14-27` | 成员列表顶部提供添加/删除成员，列表区分 owner/admin 文案，成员详情可移出；管理页有“转让群主”并调用真实 SDK。角色管理能力分层干净，但移动端弹层模式不能直接搬成桌面设置页。 |
| MM | `webapp/channels/src/components/channel_settings_info_tab.tsx:112-120,155,209-229` | 修改群名/header/purpose 需 `haveIChannelPermission`；header 上限 1024；有显式未保存变更状态，保存/放弃而非自动保存。 |
| MM | `webapp/channels/src/components/channel_settings_modal/channel_settings_modal.tsx:173-183,352-389,538-541` | 设置页签按权限显隐/只读；有未保存变更时切换页签提示，关闭会 `preventClose`；可作为“群资料有未保存编辑”的对照，但 Syncwave 不需要多页签设置中心。 |
| MM | `webapp/channels/src/components/channel_members_dropdown/channel_members_dropdown.tsx:98-149,161-192,203-216` | 成员角色通过菜单变更，根据 `canChangeMemberRoles/canRemoveMember` 显示“Make Channel Member/Admin/Remove from Channel”；移除是危险的菜单项；菜单有 ariaLabel。Mattermost 是 channel admin/member + scheme，不是 owner/admin/member 三角色。 |
| MM | `webapp/channels/src/components/channel_members_modal/channel_members_modal.tsx:57-62,79-103` | 成员弹窗提供“Add Members”入口并复用邀请弹窗；简洁的可访问弹窗结构可借鉴。 |
| RC | `apps/meteor/client/views/room/contextualBar/RoomMembers/RoomMembers.tsx:105-137`；`apps/meteor/client/views/room/contextualBar/RoomMembers/RoomMembersItem.tsx:44-88` | 成员按 Owners/Leaders/Moderators 分组；行内操作 hover 时挂载、键盘 focus 先挂载菜单，避免每次渲染全部菜单；条目带 `role=listitem`。 |
| RC | `apps/meteor/client/views/room/hooks/useUserInfoActions/useUserInfoActions.ts:84-108`；`apps/meteor/client/views/room/hooks/useUserInfoActions/actions/useChangeOwnerAction.tsx:45-60`；`apps/meteor/client/views/room/hooks/useUserInfoActions/actions/useRemoveUserAction.tsx:46-150`；`apps/meteor/client/views/room/hooks/useUserInfoActions/actions/useMuteUserAction.tsx:46-129` | 用户资料动作分 communication/management/privileges/moderation；角色/移除/禁言分别检查服务端权限（`set-owner`、`remove-user`、`mute-user`），移除/禁言有确认弹窗，成功后 invalidate/刷新；可借鉴“菜单分组 + 服务端权限 + 确认”。 |
| RC | `apps/meteor/client/views/room/contextualBar/Info/RoomInfoRouter.tsx:23-35`；`apps/meteor/client/views/room/contextualBar/Info/hooks/useCanEditRoom.ts:8-18`；`apps/meteor/client/views/room/contextualBar/Info/EditRoomInfo/EditRoomInfo.tsx:292-303,324-341,633-637` | 房间信息编辑入口由 `edit-room` 权限开关；名称/主题/公告字段有 label、hint、`aria-invalid`/`aria-describedby`、禁用状态；底部 Save/Reset 表单按钮。 |
| ZL | `web/src/stream_edit.ts:345-357,554-557,1111-1120` | 频道权限设置按服务端 schema 展示；mute 是独立复选框；修改访问权限前确认；不提供 owner/admin/member 固定三角色，不能照搬权限模型。 |
| ZL | `web/src/stream_edit_subscribers.ts:181-186,423-491,503-570` | 订阅者列表由权限决定能否查看/移除；移除他人通常不确认，但私有频道最后成员/特定场景有确认，避免数据不可达；说明“不是所有移除都无脑确认”，但 Syncwave 破坏性群操作仍需确认。 |
| EW | `apps/web/src/components/views/settings/tabs/room/PeopleRoomSettingsTab.tsx:130-155`；`apps/web/src/components/views/right_panel/user_info/UserInfoAdminToolsContainer.tsx:145-218` | 按 power level 决定 kick/ban 按钮禁用与工具显隐；禁用的操作仍显示但明确不可用（服务端仍最终裁决）。 |
| EW | `apps/web/src/components/views/settings/tabs/room/RolesRoomSettingsTab.tsx:257-262,373-390,397-475` | 权限等级编辑器依据当前用户等级禁用控件；有 privileged/banned 用户分组；不是简单三角色，但“权限驱动禁用 + 解释”的模式可借鉴。 |
| EW | `apps/web/src/components/views/rooms/MemberList/MemberListView.tsx:94-128` | 成员列表虚拟化、键盘可聚焦项、`role=listbox` 与 aria-label；支持成员和邀请两类条目。 |
| TW | `src/widgets/permissions-editor.jsx:92-125,139-146`；`group-manager.jsx:154-200`；`contact-list.jsx:95-102` | 权限以 J/R/W/P/A/S/D/O 复选矩阵编辑，群主有 badge；不是三角色模型；群成员管理是 chip 输入 + 提交/取消。可借鉴“权限编辑器明确矩阵”，但 Syncwave 按冻结矩阵实现简单角色界面。 |

**观察摘要：** 所有客户端都以服务端权限为准，客户端仅隐藏/禁用；成员/角色/资料操作有真实失败与确认。Syncwave 的 owner/admin/member + `profile_version` 是本项目约束，不等于这些客户端的角色模型；UI 不引入 channel admin、power level 多级编辑、多页签设置中心。

### 3.3 会话置顶

| 项目 | 路径:行号 | 观察（可借鉴/不可照搬） |
| --- | --- | --- |
| TW | `src/widgets/contacts-view.jsx:34,56-59`；`src/widgets/contact-list.jsx:124-141`；`src/widgets/contact.jsx:115-120`；`src/widgets/context-menu.jsx:129-137,339-364` | Tinode 有按用户的 `me.pinTopic(topicName, true/false)`；contacts view 先按 `pinned` 排名再按活动时间；行上传 `pinned` 加 `tpinned` class；菜单文案 Pin/Unpin。**这是最接近“会话置顶”的直接实现。** |
| MM | `webapp/channels/src/components/channel_header/channel_header_title_favorite.tsx:32-54,60-64,96-104` | 收藏频道是星标切换，派发真实 `favoriteChannel/unfavoriteChannel`，切换后用 `A11yFocusEvent` 把焦点还给按钮；有 aria-label 和 managed-category 禁用。属于 Favorites 分组，不是扁平置顶。 |
| RC | `apps/meteor/client/views/room/Header/icons/Favorite.tsx:12-39`；`apps/meteor/client/views/room/hooks/useToggleFavoriteMutation.ts:18-37`；`apps/meteor/client/sidebar/hooks/useCategoryList.ts:129-130` | 收藏房间是 star 图标按钮，调用 `rooms.favorite`；mutation 做乐观更新并 toast；侧栏把收藏归到 Favorites 分组。可借鉴图标按钮 aria/title 与反馈，但 Syncwave 本轮不做乐观持久化与 Favorites 分类。 |
| EW | `apps/web/src/components/views/context_menus/RoomGeneralContextMenu.tsx:147-164` | 收藏/低优先级是房间 tag 的互斥切换；仅“Favourite” tag 的菜单项。Element 用 tag 分组，不是置顶排序。 |
| SW | 本 brief 检查的客户端代码中没有“会话置顶到顶部”的直接实现，只有消息 Pin、服务器/频道通知等。 | 不硬凑；SW 仅证明好友/频道列表的 Pin 图标行为不通用。 |

**门禁：** 直接实现“会话置顶到列表顶部”的样本只有 **TW**；MM/RC/EW 提供的是 Favorites/tag 分组，可印证“服务端持久化 + 图标/菜单切换 + 可访问名称”的模式，但不是同一种排序语义。若按严格 3 项目直接实现核对，本项也需 Lead 记录缺口/扩展证据；本 brief 推荐复用 Tinode 语义 + 3 项目的按钮/标识模式。

### 3.4 消息免打扰

| 项目 | 路径:行号 | 观察（可借鉴/不可照搬） |
| --- | --- | --- |
| MM | `webapp/channels/src/components/channel_notifications_modal/channel_notifications_modal.tsx:217-235,416-417`；`webapp/channels/src/components/channel_notifications_modal/utils.tsx:14-17,49-105` | 频道通知有独立“mute channel”复选框、忽略 @ 提及、Desktop/Mobile 通知级别（All/Mentions/Nothing）；头部有 muted banner；是完整通知偏好中心。Syncwave 本轮只取“一个会话免打扰开关 + 图标”，不搬通知级别、声音、设备、邮件、push。 |
| MM | `webapp/channels/src/components/channel_header/channel_header.tsx:345-362` | 已静音频道在头部显示 Unmute 按钮；表明“免打扰状态可见 + 可一键解除”。Syncwave 放在会话菜单和行内标识。 |
| RC | `apps/meteor/client/views/room/contextualBar/NotificationPreferences/NotificationPreferencesWithData.tsx:47-67`；`NotificationPreferencesForm.tsx:25-45` | 房间通知偏好 `turnOn`、`muteGroupMentions`、隐藏未读计数/提及计数、Desktop/Mobile/Email 设置；`turnOn:false` 写入 `disableNotifications`。证明“通知静音”与“未读显示/计数器”是不同设置；本轮不应把免打扰等同于隐藏未读。 |
| ZL | `web/src/stream_popover.ts:246-247`；`web/src/settings_notifications.ts:612-642`；`web/src/user_card_popover.ts:58-69,328-353`；`web/templates/popovers/user_card/user_card_popover.hbs:226-247` | 频道静音/取消由 `is_muted` 属性（订阅级）驱动；设置页有 unmute 控件；用户卡片也支持 Mute this user（先确认）；多处入口但数据是同一偏好。可借鉴“菜单与设置入口共用状态”，不采用其多层通知设置。 |
| SW | `packages/client/components/app/menus/shared/NotificationContextMenu.tsx:17-81,83-173` | 频道静音支持 15 分钟/1 小时/3 小时/8 小时/24 小时/直到手动解除；通知级别有 All Messages/Mentions Only/None；未静音时有多级子菜单。Syncwave 本轮只做持久二态，不做定时静音/多级通知（无 Notifications 服务）。 |
| EW | `apps/web/src/components/views/context_menus/RoomNotificationContextMenu.tsx:29-73` | 房间通知级别 Default/All messages/Mentions/Mute；Mute 是单选项且有 active 状态；同样是通知偏好，不是群禁言。 |
| TW | `src/widgets/contact.jsx:89-90`；`src/widgets/context-menu.jsx:250-259` | 已静音会话显示 muted 徽标；会话菜单有 Mute/Unmute。徽标与菜单状态一致，适合 Syncwave 的“图标 + 菜单勾选”模式。 |

**观察摘要：** DND/通知静音在各客户端普遍是**个人偏好/订阅级**，与“禁言”（发送权限）完全分离；RC/MM/EW 还把“是否显示未读数”另列设置。Syncwave 当前 `has_unread` 是既有真实读状态，本轮不新增通知服务，因此免打扰只落一个个人二态字段并显示图标；是否影响计数/徽标须 Lead 明确，不能默认改读语义。

### 3.5 撤回 / 消息删除

| 项目 | 路径:行号 | 观察（可借鉴/不可照搬） |
| --- | --- | --- |
| RC | `apps/meteor/client/lib/chats/data.ts:72-86,195-227`；`apps/meteor/client/views/room/modals/DeleteMessageConfirmModal/DeleteMessageConfirmModal.tsx:9-68`；`apps/meteor/client/lib/chats/flows/requestMessageDeletion.ts:9-42` | 编辑/删除是否可用由服务端设置与经过时间、权限判定；不可删除时先 toast 再返回，不打开确认框；可删除时打开确认 Modal；取消后焦点回 composer。服务端设置 `Message_AllowDeleting` / `BlockDeleteInMinutes` 见 `apps/meteor/server/settings/message.ts:126-133`，授权见 `apps/meteor/server/lib/authorization/canDeleteMessage.ts:45-66`。 |
| MM | `webapp/channels/src/components/delete_post_modal/delete_post_modal.tsx:47-56,82-84,104-125,159-196` | 删除确认文案“Are you sure you want to delete this message?”，Modal 有 `aria-labelledby`，打开后聚焦确认按钮；删除是硬删除、无时间窗客户端显示。不能说成“撤回”。 |
| ZL | `web/src/message_delete.ts:33-89,91-130`；`web/src/message_edit.ts:781-816`；`web/src/message_actions_popover.ts:246-250,319-321` | 删除权限和内容删除时限由 realm 设置+时间计算，先校验后弹确认框；确认标题“Delete message?”、按钮 Delete、帮助链接；消息菜单提供编辑/删除入口。编辑时限会用倒计时并在到期禁用保存（“Time's up!”）——本轮**不实现编辑**，只借鉴“服务端时限驱动 UI”。 |
| SW | `packages/client/components/modal/modals/DeleteMessage.tsx:19-43` | 删除确认弹窗：标题 Delete message、消息预览、Cancel/Delete、pending 禁用，失败走全局 showError。是硬删除，非 tombstone。 |
| EW | `apps/web/src/components/views/context_menus/MessageContextMenu.tsx:227-237,475-481,785`；`components/views/dialogs/ConfirmRedactDialog.tsx:28-42,47-83` | “Remove”（redact）仅对已发送且具备权限的消息显示；菜单 `focusLock`；确认 Dialog 可填原因，失败时区分网络错误（不弹错误，由房间状态条重试）；本客户端 redaction 是移除事件而非“消息已撤回”，不照搬原因输入/异步队列。 |
| TW | `src/widgets/context-menu.jsx:73-76,188-207,282-288`；`src/widgets/chat-message.jsx:145-160` | 区分“Delete for me / Delete for All”，后者有不可撤销警告；消息菜单也可能 pin。与 Syncwave 的“双方可见的撤回墓碑”不同，不能照搬双向删除语义。 |

**观察摘要：**

- 开源客户端对撤回/删除的核心可借鉴点是**动作资格由服务端判定 + 失败不假成功 + 危险动作确认 + 焦点回到触发处**。
- 它们的确认框针对硬删除/redaction；Syncwave 的“撤回”是清空正文的墓碑且可恢复阅读链路（对方看到“消息已撤回”），是否弹确认不能由源码门禁直接决定。Syncwave 现有 `message_recall_forbidden` 错误码、`message.updated` 路由、tombstone 版本合并均可复用。
- 当前 Syncwave 消息操作没有菜单/资格判断；撤回入口常驻。这与 WeChat 的“长按/悬浮菜单里撤回”差距明显，建议改造。

### 3.6 文件 / 图片上传、下载、预览

| 项目 | 路径:行号 | 观察（可借鉴/不可照搬） |
| --- | --- | --- |
| MM | `webapp/channels/src/components/file_upload/file_upload.tsx:302-364,617-627,668-690` | 上传前检查文件数量/大小/0 字节并给出具体错误；每个上传有独立 clientId，取消时 `request.abort()`；隐藏 input 带 `aria-label`、`tabIndex=-1`、`aria-hidden`；可拖拽/粘贴/快捷键入口。 |
| MM | `webapp/channels/src/components/file_preview/file_preview.tsx:93-96,135-144,192-208`；`webapp/channels/src/components/file_preview/file_progress_preview.tsx:67-69,94-100` | 组合器内附件预览有缩略图、真实进度条、移除按钮（上传中可取消/完成后可移除），缩略图有可访问名；HTML `img` alt 使用通用文案。 |
| MM | `webapp/channels/src/components/file_preview_modal/file_preview_modal_main_actions/file_preview_modal_main_actions.tsx:123-160,182-189` | 预览工具栏按 `canDownloadFiles`/`canCopyContent`/`enablePublicLink` 显隐；下载按钮是链接带 `download`，aria-label 明确；**公开链接**是 Mattermost 能力，Syncwave 必须拒绝（04 明确无公开对象 URL）。 |
| RC | `apps/meteor/client/lib/chats/uploads.ts:174-194,220-255,529-590` | 上传记录按用户/房间持久化在本地存储、带 TTL；有 beforeunload 离开提示；上传 XHR 报进度（0–99 后完成 100）、abort、错误；上传状态和取消是明确状态机。这是浏览器客户端方案，Syncwave 不能照搬其网络与本地 URL 持久化。 |
| RC | `apps/meteor/client/views/room/composer/messageBox/MessageComposerGenericFile.tsx:34-65,68-78,80-97` | 附件 chip：loading 时显示 spinner/取消按钮，完成后显示移除；错误有专用 Error 组件；`aria-busy`；点击预览只在完成且无错误时可用；图像文件有本地/恢复 URL 的降级预览。 |
| ZL | `web/src/upload.ts:68-70,273-355,530-536,622-695,729-743` | 逐文件上传 banner、进度条、取消/隐藏按钮；取消从输入框移除状态文本并移出文件；成功后插入附件语法；错误时删除上传文件、移除进度并显示独立错误 banner；使用 tus 支持续传（Syncwave 本轮不做预签名/分片，详见 04）。 |
| ZL | `web/src/lightbox.ts:99-113,377-398,628-646` | 图片/视频灯箱：键盘缩放/导航、前后切换显隐、下载链接策略（区分 S3 签名/相对路径）；是桌面预览交互的完整参照。 |
| EW | `apps/web/src/components/structures/UploadBar.tsx:92-126` | 顶部上传进度条显示当前文件名/大小、多个文件计数、取消按钮（AccessibleButton）、ProgressBar；进度事件由上传状态驱动。 |
| EW | `apps/web/src/components/views/rooms/MessageComposerButtons.tsx:70-123,167-189` | 上传按钮通过 view-model 管理（支持多种上传选项），Emoji 按钮和 Sticker 按钮分开；没有文件选择器直接内嵌在按钮里。 |
| EW | `apps/web/src/components/views/elements/ImageView.tsx:357-366,590-617,691-704` | 灯箱 `role=dialog`+aria-label，键盘操作（包括 Escape）、图片加载错误回退、下载按钮 `loading` 文案、关闭/缩放/旋转工具栏。权限/媒体加载由 Matrix 客户端封装，不照搬其媒体 URL 形式。 |
| TW | `src/widgets/attachment.jsx:21-38,63-91`；`src/widgets/file-progress.jsx:8-18`；`src/widgets/image-preview.jsx:24-37,76-92` | 附件下载显示进度并允许 cancel；已完成显示“save”链接；上传中显示进度；图片预览 Escape 关闭、标题/下载/关闭、`alt` 文件名。 |
| SW | `packages/client/src/interface/channels/text/Composition.tsx:56-59,90-97,246-283,288-313,343-356,456-464,486-489` | 上传权限要求 `SendMessage`+`UploadFiles` 且非只读；超时/慢速模式禁用发送；文件大小超限提示具体文件名/大小；文件输入、附件 carousel、粘贴/拖拽收集器；附件可移除；这是客户端权限/状态门控的完整参照。 |

**观察摘要：**

- 所有客户端都区分“上传中/成功/失败/取消/移除”，且有进度和 aria 状态；部分客户端本地持久化上传 URL，或直接由浏览器用 token 访问媒体——**这两点不符合 Syncwave 的 Main/安全边界**，不采用。
- 04 建议服务端代理上传与受权下载，因此 UI 应显示真实进度（来自 Main 上传流）与取消；取消后文件可能由 Files 走宽限清理，UI 不能宣称已删除服务端文件。上传成功后只拿到 file ID，不作为可长期使用的 URL 缓存。
- 下载/预览需按消息/房间上下文鉴权；每次读取都要认识到自己被撤权/撤回/移出的可能性。UI 不把旧 blob/旧 URL 当作授权凭证。

### 3.7 表情 / 自定义表情 / 贴纸选择器

| 项目 | 路径:行号 | 观察（可借鉴/不可照搬） |
| --- | --- | --- |
| MM | `webapp/channels/src/components/emoji_picker/emoji_picker.tsx:56-76,86-120,340,385-394`；`webapp/channels/src/components/emoji_picker/components/emoji_picker_categories.tsx:34-68` | 有 Recent 分类/最近表情、搜索框自动聚焦、分类列表、aria-activedescendant；分类区支持方向键切换并回到搜索框。自定义 emoji 按钮可跳转管理页；不是贴纸包。 |
| RC | `packages/ui-emoji-picker/src/components/EmojiPicker.tsx:54-68,140-160,203-235` | 有搜索、最近、自定义项、分类 tablist；`role=dialog`、`role=tablist`、`role=tabpanel`；Escape 关闭并把焦点还给打开者；滚动定位分类。 |
| RC | `apps/meteor/client/providers/EmojiPickerProvider/EmojiPickerProvider.tsx:10-21,41-79,101-103` | 最近表情在浏览器 localStorage，上限 27；选择器打开时带 reference 和回调；这是“本地最近使用”的可靠参照。 |
| ZL | `web/src/emoji_picker.ts:296-358,430-470,717-743`；`web/src/settings_emoji.ts:30-38,44-54,159-311,325-346` | 分类包含 Frequently used/Custom/Unicode；搜索按别名匹配并排序；键盘上下/左右移动与 Enter；realm 自定义 emoji 可加/停用（权限与重名检查有明确错误）；这是完整团队自定义表情管理，但本轮按 05 不纳入服务端目录。 |
| SW | `packages/client/components/ui/components/features/messaging/composition/picker/EmojiPicker.tsx:93-109,126-170,172-201,204-250,296-360,341-343` | 搜索/自动聚焦（仅非移动端）、最喜爱/Frequently Used/服务器自定义 emoji 分组、跨服务器使用需权限、虚拟化网格和预览；有 fav 状态。与 Syncwave 的最小“本地最近 + Unicode”方向不同，不能照搬服务端目录/跨服权限。 |
| EW | `apps/web/src/components/views/rooms/Stickerpicker.tsx:204-209,235-306`；`apps/web/src/components/views/messages/MStickerBody.tsx:19-70` | 贴纸选择器依赖用户安装的 integration widget（iframe/postMessage）并显示空态；贴纸本身作为带描述信息的图片消息体显示。其 UI 依赖 `frame-src`/第三方 widget，与 Syncwave `frame-src 'none'`/CSP 直接冲突；**只能借鉴“贴纸是图片消息”的渲染，不能照搬选择器架构**。 |
| EW | `apps/web/src/emojipicker/EmojiPickerWithRecents.tsx:14-36`；`apps/web/src/components/views/rooms/EmojiButton.tsx:26-57` | 最近 emoji 来自本地存储；按钮有 `aria-haspopup`、`aria-expanded`。与 05 的“本地最近”一致。 |

**门禁与采用范围：** 内置 Unicode 选择器在 MM/RC/ZL/SW 有真实代码，Element 有外层封装；最近使用在 MM/RC/ZL/SW/EW 都有行为。**命名自定义 emoji 目录**在 MM/RC/ZL/SW 有服务端实现，但 05 按“本轮最小范围”拒绝；**贴纸包/商店**本地无客户端代码实现，Element 的 widget 方案引入 iframe 与第三方服务，不采用。UI 本轮按 05：只做 Unicode emoji 选择器 + 本地最近 + 通过 Files 的图片表情消息，不展示不存在的自定义目录/贴纸包 tab。

### 3.8 键盘、焦点、可访问性、窄屏与桌面差异

| 项目 | 路径:行号 | 观察 |
| --- | --- | --- |
| MM | `webapp/channels/src/components/channel_header/channel_header_title_favorite.tsx:42-53,60-64,95-104`；`webapp/channels/src/components/delete_post_modal/delete_post_modal.tsx:82-84,159-196`；`webapp/channels/src/components/file_upload/file_upload.tsx:676-687`；`webapp/channels/src/components/emoji_picker/components/emoji_picker_categories.tsx:34-68` | 切换收藏后主动把焦点还给按钮（含 A11yFocusEvent）；删除确认弹窗打开聚焦、关闭可返回；隐藏文件 input 有可访问名；emoji 分类方向键。 |
| RC | `packages/ui-emoji-picker/src/components/EmojiPicker.tsx:157-162,203-235`；`apps/meteor/client/views/room/contextualBar/RoomMembers/RoomMembersItem.tsx:51-88`；`apps/meteor/client/lib/chats/flows/requestMessageDeletion.ts:20-27` | Escape 关闭并把焦点还给 reference；dialog/tablist/tabpanel 角色完整；成员列表 hover/focus 处理、`aria-hidden` 处理不必要操作；删除弹窗关闭后 `chat.composer?.focus()` 把焦点送回。 |
| RC | `apps/meteor/client/views/room/composer/messageBox/MessageComposerGenericFile.tsx:57-66,80-97` | 用 `useButtonPattern` 处理可点击容器，loading/取消/移除有 aria-label，`aria-busy` 表达上传中。 |
| ZL | `web/src/emoji_picker.ts:541-575,613-684,717-743`；`web/src/lightbox.ts:99-113,628-646` | 键盘在 emoji 网格/搜索框之间切换、滚动定位、Enter 选择；灯箱键盘缩放和前后导航。Zulip 使用 jQuery/手写焦点管理，Syncwave 用 shadcn/Radix 原生焦点管理即可，不照搬 DOM 操作。 |
| SW | `packages/client/src/interface/Friends.tsx:251-254`；`packages/client/components/modal/modals/AddFriend.tsx:101-112`；`packages/client/src/interface/channels/text/Composition.tsx:54-59,82-88,90-97,456-464`；`packages/client/components/ui/components/features/messaging/composition/picker/EmojiPicker.tsx:341-343` | 列表项 tabIndex 由虚拟列表提供；AddFriend 的数字键盘/4 位 pattern 输入；手机布局强制显示发送按钮（桌面可选显示）；超时/只读禁用发送；EmojiPicker 仅桌面自动聚焦搜索。说明“桌面鼠标快捷键/手机触控”行为不同，不能把桌面 hover 作为唯一入口。 |
| EW | `apps/web/src/components/views/elements/ImageView.tsx:357-366,590-617,691-704`；`apps/web/src/components/views/context_menus/MessageContextMenu.tsx:785`；`apps/web/src/components/views/dialogs/ConfirmRedactDialog.tsx:35-42` | 图片灯箱有 dialog 语义、Escape/键盘操作、加载错误占位、下载 loading；右键菜单有 focusLock；确认 redact 表单设置 `focus`。 |
| TW | `src/widgets/image-preview.jsx:24-37`；`src/widgets/in-place-edit.jsx:56-59` | 图片预览 Escape 关闭；内联编辑 Enter 保存/Escape 取消。 |
| OI | `lib/pages/contacts/friend_requests/process_friend_requests/process_friend_requests_view.dart:80-99` 等 | 移动端操作按钮 `height: 44.h`，底部固定卡片显式操作；说明 44px 目标与“短路径接受/拒绝”在窄屏上的交互成本。 |

**差异结论：** 桌面端的主要入口是右键/菜单/工具栏按钮和 hover，但 Stoat/OpenIM 表明触控设备不能只依赖 hover，必须保留始终可键盘/触控访问的按钮入口；桌面端可用 hover 增强，移动/390px 用点击/菜单，不能把快捷动作变成不可发现操作。Syncwave 的 390px 仅作 renderer 开发检查，不是原生移动端承诺，但仍要满足“关键动作可达、无横向溢出”。

## 4. 交互模式对照

| 模式 | 代码证据（第 3 节） | 对 Syncwave 的选择 | 理由 |
| --- | --- | --- | --- |
| 只通过精确用户名添加好友 | OI 发送验证；SW username#tag；MM/RC/TW 目录/搜索为反例 | **采用**：精确用户名 + 查找 + 可选申请附言；不提供目录、模糊搜索、推荐用户 | 计划与 G2 UI 规格明确；避免用户枚举；MM/RC/TW 的目录模式不适用 |
| 好友申请列表分方向 + 每项状态动作 | OI 收/发方向与状态；SW incoming/outgoing + pending 数 | **采用**：收到/发出分组或无歧义的状态/动作；只显示真实数据；只在完整数据上显示计数 | 失败/半页不得伪装成空/0；双向申请并发由服务端处理 |
| 私有备注 | OI 独立备注页；TW private tag；MM nickname/RC contact edit 为反例 | **采用**：关系内编辑私备注；显示优先级“备注 > 资料名 > 用户名”；其他用户/资料接口不参与；无本地乐观持久化 | 备注是 owner 私有事实；G2 规格已经按此定义；UI 不能写 Identity |
| 邀请/申请的接受/拒绝/阻断 | OI 收到申请动作；SW Pending；EW 房间邀请三动作；TW 会话邀请三动作 | **采用**：接受/拒绝/取消；阻断仅在 Lead 本轮冻结拉黑范围后提供，UI 不提前造“拉黑”菜单 | 好友申请不具备直接三项目证据，只在交互模式上借鉴邀请的接受/拒绝/阻断 |
| 基于角色的操作显隐 | OI 群设置 owner/admin；MM/RC/EW 权限；TW ACL | **采用**：按冻结权限矩阵隐藏或解释禁用；未知 role 按最低权限、服务端仍裁决；不复制多级权限/全局管理员绕过 | 服务端必须最终裁决；Syncwave 固定三角色/版本冲突 |
| 破坏性操作确认 + 焦点返回 | RC 移除/禁言确认、Zulip 私有频道移除确认、SW/EW 删除确认、MM 删除确认 | **采用**：群移除/退出/转让/解散/解除好友等有明确后果的确认；确认后保留/归还焦点；**撤回单独决策**（见 3.5/5.3） | 开源确认模式针对不可逆操作；Syncwave 的撤回是 tombstone，不能机械套用删除确认 |
| 时限由服务端声明/驱动 UI | RC 删除时限、Zulip 删除/编辑时限与倒计时 | **采用**：撤回资格/时限由服务端事实驱动；UI 不硬编码秒数、不做本地倒计时；无资格时不显示或显示真实禁用原因 | 避免客户端时钟/配置漂移；编辑本轮不做，仅借用原则 |
| 置顶/收藏入口与标识 | TW pin + 排序；MM/RC/EW favorites/tags | **采用**：扁平列表置顶 + 小图标 + 菜单勾选；**不采用** Favorites 分组/多标签页/乐观持久化 | 最少 UI 层级；服务端结果决定排序，避免“本地已置顶”假象 |
| 个人免打扰 vs 群禁言 | RC 通知偏好 vs mute-user 管理动作；MM mute channel vs 成员角色；ZL stream mute | **采用**：单一“消息免打扰”二态；与“全员禁言/成员禁言/发送只读”分离；不搬通知声音/设备/定时静音 | 通知服务不在本轮；语义混用会产生权限/产品错误 |
| 文件上传/附件/进度/取消 | MM 上传/取消/预览；RC 上传状态机；ZL 逐文件 banner；EW UploadBar；TW 文件进度 | **采用**：上传任务状态、进度、取消、移除、失败原因；**不采用** renderer XHR/token、持久化远端 URL、预签名/分片（04 已否决） | 04 已冻结服务端代理；Main 边界不能放松 |
| 图片放大/下载 | EW ImageView；ZL lightbox；TW image preview；MM preview modal | **采用**：Dialog/灯箱 + 图片错误占位 + 下载 loading + 焦点返回；下载用 Main 保存对话框；不嵌入 PDF/HTML | 安全边界；图片可通过受控字节显示 |
| 表情选择器 | MM/RC/ZL/SW/EW；自定义目录/贴纸包证据见 05 | **采用**：内置 emoji + 搜索/分类/最近；图片表情用 Files 文件消息；**不采用** iframe widget、服务端命名目录、GIF 服务、贴纸商店 | 05 最小范围；CSP/无新框架/无新目录 |
| 菜单/弹窗焦点管理 | MM 焦点归还；RC Escape 返回；EW focusLock；SW/EW Dialog | **采用**：关闭后焦点返回触发控件；Escape 关闭；避免 nested buttons；使用 Portal 防止虚拟列表裁切 | 现有 shadcn Dialog 已支持；新菜单/浮层需要同等测试 |

## 5. 适配到 Syncwave 的最小 UI 与状态方案

### 5.1 Surface 与布局

| 代号 | Surface | 最小呈现 | 状态/边界 |
| --- | --- | --- | --- |
| U01 | 导航 + 通讯录工作区 | 启用“通讯录”导航按钮；主区切换为“通讯录列表 + 详情”两栏；窄屏单栏切换 | 切换不重建连接；不新增窗口/路由运行时；选中项在 Zustand；通讯录空/错/加载真实呈现 |
| U02 | 通讯录列表 | 顶部始终保留“新的朋友”“添加朋友”入口 + 好友列表（头像、显示名、可选备注、无假计数）；“新的朋友”的未处理数量徽标只在服务端完整数据上显示，否则不显示数字 | loading 时显示加载；空态只由服务端完整结果确认；错误保留旧数据 + 重试；分页/加载更多；不显示全站目录 |
| U03 | 新的朋友 | 收到/发出申请分组；每项显示资料、附言、真实状态；收到项“接受/拒绝”，发出项“取消申请”；终态/并发状态以服务端刷新 | 操作中 disable；4xx/409 显示真实错误并刷新；成功后从待处理移除并刷新联系人；失败不伪造成功 |
| U04 | 添加朋友 | 精确用户名输入 + 查找；找到后显示受控公开资料 + 可选申请附言；发送后显示真实结果（已发送/已是好友/已存在请求/错误） | 不显示目录/模糊搜索；查找按钮只在输入非空可用；自我/不存在/错误分离；不自动重试 |
| U05 | 联系人资料 / 备注 / 解除好友 | 资料卡（头像、显示名、用户名、真实公开资料）；好友时含“发消息/备注/解除好友”；非好友仅“添加朋友”；备注用 Dialog 编辑；解除好友用危险确认 | 备注保存失败留在 Dialog；解除后从通讯录移除、聊天历史仍可读但 composer 只读给出原因；发消息只对好友 |
| U06 | 群信息/群管理 | 群聊头部现有成员入口升级为“群信息”Dialog（或保持“成员”+菜单入口，由设计冻结）；内含群名/公告（owner/admin）、成员分页/角色、邀请好友、全员禁言、转让群主、退出/解散 | owner/admin/member/未知角色按矩阵显隐/禁用；403/409 真实错误 + 刷新；资料修改使用 Save/Cancel，未保存关闭提示为可选后续增强；解散后由服务端 `room.removed`/目录移除；无假头像/假系统消息 |
| U07 | 会话行菜单 | 会话行 hover/focus 出现 kebab（键盘可达），菜单项“置顶聊天/取消置顶”“消息免打扰/取消免打扰”带勾选；置顶/免打扰标识在行内；排序置顶优先 | 服务端成功后才改状态/排序；pending disable/显示进度；错误保留旧状态并提示；不新增 Favorites 分组 |
| U08 | 消息操作菜单 + 撤回 | 自己的、已确认、未撤回、服务端允许的消息在 hover/focus 时出现操作菜单；“撤回”为 danger；pending 不提供；成功后气泡变“消息已撤回”且不残留附件/图片/表情 | 失败就地显示；tombstone 从服务端/WS 合并；撤回资格不硬编码/不本地倒计时；不产生系统消息 |
| U09 | Composer 附件/上传 | 附件按钮（通过受控 Main 文件选择或受控字节通道）；附件 chip 展示名称/大小/进度/取消/移除/重试（手动作）；发送按钮受上传状态/权限/只读/禁言约束 | 上传中不能发送未就绪文件；失败/取消可移除/手动重试；不自动续传/重试；错误真实显示；关闭/切换账号/房间时取消并清理本地对象 |
| U10 | 文件消息 / 图片预览 / 下载 | 图片消息缩略图（不填充伪造图）；点击打开 Dialog/灯箱；文件消息卡片（名称/大小/类型/状态）+ 下载按钮；文件元数据只能通过授权读取取得 | 加载/无权限/文件已失效/已撤回分开；不展示公开链接；只在图片类型内联预览；下载走 Main 保存对话框并提示真实结果；图片加载失败有回退 |
| U11 | Emoji / 图片表情选择器 | composer 按钮打开 Popover；内置 Unicode 分类/搜索 + 本地最近使用；图片表情通过选择图片 → Files 上传 → 发送为图片/文件消息（不新增 pack 目录） | 打开时焦点入搜索、Escape 返回触发控件；最近按账号本地保存、上限约 27（参照 05）；离线/无权限/文件失效有占位；不显示不存在的自定义/贴纸包 tab |
| U12 | 只读/禁用解释 | 单聊非好友、群全员禁言、单个成员禁言、群已解散/被移除等，composer 禁用并显示真实原因与可执行路径 | 文本/aria 表达原因，不只颜色；权限来自服务端；恢复后可发送；不把“免打扰”当作禁言 |

### 5.2 状态归属

| 数据/状态 | 归属 | 建议 key/存储 | 规则 |
| --- | --- | --- | --- |
| 好友列表、待处理申请 | TanStack Query | `['chat','contacts']` / `['chat','contact-requests']`（名称以 Lead/现有约定的最终冻结为准） | 由真实 API + `/sync` 页段完整枚举合并；失败/半页保留旧数据；UI 不插入假联系人 |
| 用户资料 | TanStack Query | 已有 `chatKeys.profile(userId)` | 复用现有 `GET /v1/users/{id}`；备注从联系人查询派生，不写回资料 |
| 房间目录 + membership 的置顶/免打扰 | TanStack Query | 现有 `chatKeys.rooms` | 服务端字段进入 `RoomSummary.membership`；合并按既有 epoch/acl/version 守卫；排序派生在渲染层 |
| 群详情/成员/角色 | TanStack Query | 新 room info key（如 `['chat','rooms',roomId,'info']`）+ 现有 `chatKeys.members(roomId)` | `profile_version`、`acl_version`、`membership_epoch` 守卫；响应后更新/失效，不本地构造系统消息 |
| 消息 | TanStack Query | 已有 `chatKeys.messages(roomId)` | 图片/文件/图片表情消息只加入 content 校验后的实体；读取时文件视图另行缓存，不回写到消息正文 |
| 文件元数据 / 读取时视图 | TanStack Query | 建议按 file ID + 上下文去重（或使用服务端读取时视图经现有消息读取入口返回） | 不复制到消息、不同步到 pending；批量化避免每消息一次请求（04 已指出 N+1 风险）；按权限失败显示不可用 |
| 当前通讯录区块/选中联系人/表单/菜单/Popover 状态 | Zustand 或组件本地状态 | 最小状态；不用正式 Query key 存 UI 开关 | 账号切换/登出清理；不长期持有敏感内容 |
| 待发消息 | 现有 IndexedDB pending + Zustand 展示 | 现有模型扩展最小：`content_type`/最小引用 | 先写 pending 再发；断言同 client_msg_id/同指纹；文件上传完成前不生成可发送消息；不绕过 pending 可靠性 |
| 上传任务（未完成文件） | Zustand 本地交互态（含进度/取消句柄/本地名称大小） | 账号+房间作用域；不写 Query 正式文件实体 | 取消/失败/离开/切换账号时清理；进度只来自 Main 事件；成功后只将 file ID 交给发送流程；不持久化远端 URL/本地路径 |
| 本地最近表情 | 本地存储（按账号作用域，如 localStorage/IndexedDB 的 bounded 列表） | 参照 RC 本地 `recent`，上限约 27（05 结论） | 不属于正式实体、不跨设备；登出/换账号隔离；失效/删除项清理 |
| 已下载图片字节 / blob URL | 组件本地内存 | 仅当前视图使用，`URL.revokeObjectURL` on unmount | 不持久化、不跨账号复用；切换房间/权限变化后丢弃；授权失败不显示旧图（除非产品明确离线缓存规则，见 04 未决） |

**不变量：**

- 新查询沿用现有 `retry:false`、非窗口焦点/重连自动 refetch 的合同；由现有 `/sync`/重连恢复驱动；联系人与群资料变化只从服务端响应或同步进入，UI 不发明事件。
- 所有写操作先从服务端返回/冲突结果确认；**不做持久化的乐观更新**。置顶/免打扰/备注/申请/群操作在服务端失败时显示真实错误并保留旧 Query 值；不自动重试未知结果或旧版本。
- 好友申请/群资料/权限/文件不可用分别有真实错误态；不把错误/加载当空列表；`reset_required` 重建中保留旧集合与进度，完成整个段后才原子替换。
- 账号切换、登出、会话过期、窗口关闭时：取消上传/下载、释放 blob、清理上传任务和 UI 选择；pending 按现有账号隔离规则保留/停止任务；不把新账号的 Query 数据混入。

### 5.3 各功能的最小交互与微文案

**通讯录 / 好友申请 / 备注**

- 通讯录空态：“暂无好友”，并保留“添加朋友”真实入口；请求失败显示“无法加载通讯录”+ 重试，不显示“暂无好友”。`新的朋友`入口仅在真实数据存在时展示数量徽标；数量不完整时不显示数字，只显示入口。
- 添加朋友：输入精确用户名 →“查找”→ 显示公开资料；按钮“发送好友申请”。已是好友/已有待处理申请/用户不存在/输入非法/服务不可用分别给真实结果；不在本页提供用户列表或模糊搜索。成功后页面显示已发送并禁用重复发送，直至服务端状态变化。
- 新的朋友：收到的待处理项提供“接受”“拒绝”；发出的待处理项提供“取消申请”。操作进行中按钮 disabled；成功后“接受”的条目从待处理移出并刷新联系人；失败/409 读取真实列表并告知状态已变化。确认接受前无需额外弹窗（非破坏性）；拒绝/取消是否确认可由设计合同冻结，默认直接执行并显示真实结果。
- 联系人资料：好友才显示“发消息/备注/解除好友”；非好友只显示“添加朋友”。“解除好友”确认文案明确：联系人将从你的通讯录移除，聊天记录仍保留，但不能再发送新消息，直到重新成为好友。成功后联系人查询刷新；对应单聊 composer 变为只读并显示真实原因/重新添加路径；不删除历史消息。
- 备注：在资料卡内“备注”行打开 Dialog；输入受服务端上限约束（上限由 Lead/接口冻结，不在 UI 自定 16）；保存按钮只发一次请求，pending 禁用；成功关闭并更新联系人查询；失败保留输入并显示错误。显示优先级统一：`remark || display_name || username`；备注只在当前用户界面生效，不传给对方或群资料接口；解除好友后清理由服务端负责，UI 只按响应刷新。
- 服务端未知/400/403/404 映射到 `format.ts` 风格的中文稳定文案，不在 UI 里猜成功后写入本地。请求不得自动 retry 或离线排队。

**群信息 / 成员 / 角色**

- 入口：群聊头部现有成员入口改为“群信息”或保留“成员”并增加群信息入口（设计冻结）；Dialog 标题“群信息”；私聊仍只读资料/成员。普通成员看不到无权限写操作；未知角色按 member；服务端拒绝优先级最高。
- 展示：群名、公告（若存在）、成员数；群主/管理员/已禁言用文本 Badge + 可访问名称。成员列表行显示资料、角色、禁言到期文案；加载更多沿用现有分页。无头像时显示真实 fallback 字母/默认图案，不显示假 URL/假图。
- 编辑群资料：owner/admin 可进入“编辑群资料”Dialog（名称/公告）；有 Save/Cancel，保存中禁用；`profile_version` 冲突（409）时读取真实资料并提示，不自动用旧值重发；不把资料修改伪装成系统消息或改变会话最近活动时间。未保存变更的关闭提示可作为后续增强，不作为最小门槛（MM 有，但这会增加 UI 复杂度）。
- 成员操作：管理员变更/禁言/移除/转让群主/全员禁言按服务端权限与冻结矩阵展示。破坏性动作（移除、退出、解散、转让、解除好友、清空类）使用统一危险确认 Dialog，写明后果。owner 不能退出，显示“需先转让群主或解散群聊”；群主转让必须选择真实其他成员；解散确认后由服务端响应/`room.removed`/同步移除，UI 不在服务端成功前移除。
- 邀请：只从真实联系人/好友选择，不在此处开放用户名搜索；普通成员邀请遵循冻结规则（02 建议“任何 active 成员可邀请自己的好友”）。群被解散/成员被移除后的后续操作以服务端结果为准；被移除者不继续看到可发送的 composer。
- 全员禁言：owner 专属开关（G2 约束；admin 是否可切换以 Lead 最终冻结为准），开关状态来自服务端；普通成员 composer 禁用并显示“全员禁言中”真实原因，owner/admin 的发送权按冻结矩阵；与个人消息免打扰完全分开。
- 角色展示变化：owner/admin 的操作项按当前角色和版本渲染；每行菜单提供“设为管理员/取消管理员”（若矩阵允许）、“移出群聊”等；不要客户端用旧角色预测后移除用户。409/403 后重新读取成员/群资料并保留 Dialog；403 不加“自动重试”。

**置顶 / 免打扰**

- 会话行：保留主选择按钮；增加独立可聚焦的菜单按钮（或右键菜单 + 始终可见的键盘触发）。菜单项带 `menuitemcheckbox` 语义/勾选图标和文本；置顶后行内显示 Pin 图标及可访问名称；静音后行内显示 BellOff 图标及可访问名称。不能只靠位置/颜色表达状态。
- 排序：置顶的会话整体在前；同组内保持现有 `last_activity_at` 降序 + ID 稳定 tie-break。选择状态在排序变化后保持当前会话；只有服务端响应成功后才更新成员字段并派生排序。菜单操作期间 disable，重复点击不产生并发请求；失败保留旧状态并就地显示错误。
- 免打扰：只一个二态开关/菜单项，不显示通知声音、桌面通知级别、静音时长等。当前不修改 `has_unread`/`last_read_seq`/未读点；如产品要“免打扰且不显示未读”，必须另行冻结计数/标记语义，不能由一个 UI 开关偷偷改变读状态。`aria-live` 文本可报告“已开启消息免打扰”/失败，但不要用彩色图标替代状态。
- 服务端字段：需在房间目录、成员信息或同步段中暴露（具体字段/API 由 Wave 2 冻结）。跨设备通过同步/重连/校准收敛；当前不新增 WS 帧时，另一设备在下一次同步后看到状态是允许的真实延迟，UI 不假成立即同步。

**撤回**

- 入口：消息行（自己的、已确认、未撤回、服务端允许）在 hover/focus 时显示可聚焦操作菜单；pending/failed/他人消息不显示。菜单项文本“撤回”。确认：**建议不弹确认**（WeChat 风格，且 tombstone 不等同硬删除），但以菜单选择降低误触；若 Lead 将 UI 合同的“破坏性操作确认”扩展至撤回，则补一个简短 Dialog。两种实现都必须支持焦点返回和禁用态。
- 资格：优先由服务端提供每消息/每房间的可撤回状态/时限；不在客户端硬编码 2 分钟或创建本地倒计时。若本轮不新增资格字段，UI 只能显示动作并处理服务端稳定拒绝，但这会留下“点了才知道不行”的体验缺口；建议 Lead 至少在原型阶段决定是否返回 `can_recall`/策略。
- 执行：发送一次真实撤回请求；成功后由响应/WS `message.updated` 以更高 version 合并为 tombstone；清空正文、图片/文件元数据引用展示（不残留 alt/缩略图/下载按钮），保留 `room_seq` 与消息位置；`last_message` 展示“消息已撤回”由现有预览逻辑收敛。失败保留原消息与内容并显示真实错误；不自动重试/不本地伪装撤回成功。重复点击/并发撤回由 pending+服务端幂等收敛。
- 不做编辑、不做“只对我删除”/“清空聊天记录”、不生成系统提示；不改变未读/已读规则（除非撤回的是当前未读消息，现有语义由服务端处理）。

**文件 / 图片**

- 选择：最小先做“点击附件按钮 → 受控文件选择”，文件由 Main 上传到 Files（04 的服务端代理）；若后续批准拖拽/粘贴，仍需经过同一授权/大小校验通道。renderer 不读取本机路径、不保存 token；不展示预签名/对象 URL。
- 上传状态机（每文件）：`选择中/待上传 → 上传中(进度) → 已就绪 → 发送中(消息 pending) → 已发送`；旁路 `已取消/失败/已移除`。进度来自 Main 事件（0–100），取消调用真实 abort；取消后从附件区移除且不允许发送；重试是用户显式动作，服务端可能创建新 file ID（04 未决），UI 不默认为可续传；消息发送与上传是两个独立步骤，失败不互相吞错。
- 发送：上传成功后，消息内容只带 `file_id`（与 05 的图片表情信封一致的最低引用）；图片表情和图片/文件消息共用该信封/校验，不携带文件名/大小/MIME/URL。发送必须走现有 pending/幂等：待发记录保存 content_type 与最小 content 引用，重试复用相同 `client_msg_id` 与同指纹；未就绪文件不能进入发送。composer 附件区在上传全部就绪后发送成功才清空对应附件；失败留在附件区提示。
- 消息展示：图片消息显示受控缩略图/原图占位；文件消息显示文件卡片（名称、大小、类型）与“下载”。元数据来自授权读取结果（04 建议读取时视图或 02/Files 受权查询）；未加载时不显示假大小/假图标，只显示加载；不可用/无权限/已撤回分别有真实占位。所有文件名按文本渲染，禁止 innerHTML/HTML 预览；不内联 PDF/HTML/XML/SVG。
- 预览：图片点击打开 Dialog/灯箱；`role=dialog`、aria 标题、Escape 关闭、焦点 trap 与关闭归还触发缩略图；加载中/加载失败（文件不可用）/无权限分开；大图按容器缩放，不产生横向溢出；`img` 用受控字节生成的 blob URL（或经安全评审的受控协议），卸载/切换会话/权限变化时 revoke；退出/重置时清理。
- 下载：文件卡片/灯箱“下载”经 Main 保存对话框写入受权获取的字节；保存取消不改动消息；保存成功/失败显示真实结果，不显示伪造“已下载”；不在消息中嵌入外部链接/open external。下载每次需消息/房间上下文授权（04）；撤权/撤回后旧 blob 不继续充当授权；UI 不做长期授权缓存。
- 权限/只读：无 `UploadFiles`/send 权限或房间只读/禁言时禁用附件入口并给出文本原因；不靠隐藏按钮后仍允许调用；服务端 403 展示真实错误。文件读取 403/404 不泄露存在性语义由 04/接口冻结；UI 只显示“无法访问或文件已失效”。
- Electron 变更（研究建议，需设计冻结）：新增窄 `files` IPC/Preload 方法（选择上传、上传进度/取消、按消息/房间上下文的图片/文件读取、下载保存），全部以 file ID/上下文消息 ID/房间 ID 为参数，不接受任意 URL/路径；`chat:request` 白名单仍只用于 JSON 元数据；Main 持 token、处理单飞鉴权/401 刷新/取消；新增 `img-src 'self' data: blob:`（仅在采用 blob 方案时）并保留 `connect-src`/导航/权限限制；更新 CSP/策略负向测试。
- 错误/恢复：离线时上传/下载/预览显示真实失败，不闪假成功；重连后用户显式重试；不自动重传未知结果文件。文件上传失败/取消不生成消息；已发送但文件后续失效，消息仍保留并显示不可用。切换账号/登出/窗口关闭时取消所有在途文件操作、清空任务与 blob；释放 MinIO/服务器侧由 Files 的宽限清理负责，UI 不宣称服务端已清理。

**表情 / 图片表情**

- 选择器：composer 的 emoji 按钮打开 Popover；顶部搜索（桌面自动聚焦），分类含“最近使用”“表情”（以及按 Unicode 分类）；只呈现实际存在的数据，不显示“自定义/表情包”空 tab 作为假功能。点击 emoji 插入当前光标位置并保持现有 IME 组合逻辑（现有 composer 已有 composition 判断；插入不破坏组合/选区）；Escape 关闭并返回触发按钮；键盘方向/Enter/空格/退格满足可访问性。
- 最近：按账号本地保存最近使用，上限约 27（05 结论，参照 RC）；去重、最新在前；登出/切换账号隔离，不显示另一个账号的数据；不跨设备、不作为正式实体。删除/失效的图片表情 ID 从最近移除（若有保留策略由后续设计）。
- 图片表情：本轮不提供“我的表情”服务端列表/贴纸包目录。用户从本地选择图片 → 经 Files 后作为图片/文件消息发送；UI 可将其展示为表情（较小/无文字气泡）或图片消息（需 Lead/05/设计冻结决定呈现；05 推荐复用图片消息并“在 UI 层呈现表情”）；仍须走受权文件预览/下载，不复制元数据。图片失效/撤回/无权限显示占位。
- 发送后：消息 pending/发送/失败与普通图片消息同一套幂等/恢复；表情图片不单独建协议内容类型除非 Lead 明确接受 Matrix 证据例外（05 的门禁结论）；未知 `content_type` 不得被实时解析丢弃整帧，客户端应更新解析/校验并走协议版本策略。
- 选取器/数据：Unicode emoji 数据需客户端自带（05 已确认）；若需新增仅数据用途的依赖，必须说明无第二 UI 框架并获授权；不从旧 Vue 的 DiceBear 外链或任何外部 CDN 取表情资源。图片表情只经 Files。

**可访问性/响应式**

- 键盘/焦点：菜单触发、Dialog 打开/关闭、灯箱关闭、Toast/Inline 状态均需焦点可见与归还；stale focus 不在被移除的申请/成员节点上丢失，必要时把焦点移到列表容器或下一个条目；Escape 在 Popover/Dialog 中只关闭最上层。
- 虚拟列表兼容：消息/成员等虚拟列表中的操作菜单通过 Portal 渲染，避免被虚拟行裁切或改变行高；关闭后焦点回到触发点。不要给行内按钮套可点击父节点导致的嵌套交互。
- 44px/对比度：新菜单项、图标按钮、附件 chip 操作、Dialog 底部按钮、文件下载等目标约 44px；只使用现有主题 token（`primary/secondary/muted/destructive/border/ring` 等），`muted-foreground` 已在 `theme-blue` 中调到 AA；icon-only 操作必须有 `aria-label`；状态/错误用文本，不只靠颜色。
- loading/进度：保留 `role=status`、`aria-live`、`aria-busy`；spinner 使用 `motion-reduce:animate-none`；上传进度可读为百分比文本；错误用 `role=alert`，不要自动消失。全局不引入 toast 库，优先内联 Alert/状态文本。
- 窄屏：390px 时通讯录单栏显示，进入联系人/群信息/灯箱用全高 Dialog，返回时保留列表滚动位置；长文件名/群名/公告换行或 `truncate` + 可访问完整文本；不产生横向滚动。960×640 仍是桌面最小窗口；不把移动布局当成原生移动端承诺。
- 屏幕阅读器：图片 alt 用有限/受控的文件名或描述（服务端若无可控 alt，避免泄露本地路径）；文件名/用户名不注入 HTML；Badge/图标状态有文本或 aria；菜单 `aria-checked`/`aria-expanded` 由 Radix 组件提供后仍需实际验证。

### 5.4 组件增量与 UI 合同（建议，待 Lead 冻结）

- 复用现有：`Button/Input/Label/Textarea/Dialog/Alert/Badge/Card/Empty/Separator/ScrollArea/Avatar/Message/Bubble/MessageGroup`。消息图片/文件仍在官方 Message/Bubble 组合内呈现，不能另造聊天消息组件。
- 最小新增 shadcn 官方组件源码（需登记到桌面 UI 合同并验证）：
  - `DropdownMenu`：消息/会话/成员行操作菜单（也可与 `ContextMenu` 二选一；首版优先 kebab，保证键盘/触控可达；若设计合同要求右键，再加 ContextMenu）。
  - `Popover`：emoji 选择器（或内联面板加焦点管理，但优先官方 Popover 以复用焦点/Escape/定位）。
  - `Progress`：上传进度。
  - 可选 `Tabs`：仅当群信息/表情选择器需要稳定分区时；否则用标题+滚动分区，减少组件数量。
  - 破坏性确认沿用现有 Dialog + 明确按钮，不引入 AlertDialog 也可；若官方 AlertDialog 更贴合，须登记。不要为 toast/日期/图标等引入新库；lucide-react 已存在。
- 附件选择、上传、下载、图片读取的 Preload/主进程方法必须新增独立命名空间（如 `files`），不能扩展出通用 `request`/任意 URL 能力；新路由/方法加入白名单与负向测试；CSP 的最小修改（仅在 blob 预览方案下）也需要记录到设计合同/安全证据。
- 组件/页面仍是 feature-first：建议新 feature 目录承载 contacts/group/files 的 UI 与状态，复用 chat 的 session-runtime 与 query/merge 规则；不把联系人写进 chat store，不建文件专用全局 store。

### 5.5 被否决的方案与理由

1. **照搬目录搜索/用户列表**（MM Direct Messages、RC contacts、TW 联系人搜索）：违反精确用户名+无目录的产品约束，增加用户枚举面；不采用。
2. **Favorites 分组/标签页/多级分类**（MM/RC/EW）：增加列表层级和额外命名；本轮只做置顶排序。
3. **多级通知设置/声音/设备/邮件/定时静音**（MM/RC/SW/EW）：Notifications/推送不在本轮，且会使“免打扰”语义膨胀；只保留二态持久化字段。
4. **乐观持久化置顶/收藏**（RC 的 `onMutate` 乐观更新）：在真实后端/离线场景容易产生假状态，且需要回滚与版本合并；本轮先等服务端响应成功后更新，失败保留旧值。
5. **iframe/第三方 widget 贴纸选择器**（EW Stickerpicker）：与 `frame-src 'none'`/CSP、无外部导航和最小依赖冲突；图片表情走 Files/消息。
6. **GIF 搜索/第三方内容服务**（MM/Stoat）：新增外部服务、隐私与内容审核；不在范围。
7. **公开文件链接/对象签名 URL/浏览器 XHR 取文件**（MM 公共链接、OpenIM 直链、RC 上传 URL 持久化）：绕过 Files 授权/撤权与 Main token 边界；04 已拒绝。
8. **消息内复制文件元数据**（RC/Stoat 的文件消息模型）：与 Syncwave 的 Files owner、无冗余约束冲突；消息只保留文件 ID/最小引用。
9. **使用硬删除/“Delete for All”实现撤回**（MM/RC/ZL/SW/TW）：破坏墓碑/room_seq 语义；Syncwave 已实现基于引用/可见性的撤回语义，保留。
10. **客户端硬编码撤回时限或本地倒计时**：与服务端策略漂移；仅由服务端资格驱动，编辑功能本身不做。
11. **把“免打扰”当作隐藏未读数或禁止发送**：与群禁言/未读语义混淆；分别处理。
12. **为备注/文件/联系人新建第二 Zustand 正式 store 或第二查询缓存**：违反单一权威缓存；只在 Query 保存正式实体。
13. **旧 Vue 的 `<img>` 外链/HTML content 注入**：存在 XSS/外链失效；新 renderer 只用校验后的结构化内容 + 受控文件。
14. **文件上传走 `chat:request` 或 renderer fetch**：违反白名单/大小/CSP/Main-token 边界；新窄 IPC。

## 6. 依赖：现有能力覆盖 vs 需要新增的后端/API/Main

| 需求 | 现有可覆盖 | 需要新增/冻结（owner 方向） | UI 约束 |
| --- | --- | --- | --- |
| 精确用户名查找 | `GET /v1/users/by-username/{username}` 已有 | 无 | 仅添加朋友流程；不扩展模糊搜索 |
| 联系人/好友申请/备注 | 无（G2 规划未实现） | Collaboration 好友/申请/备注 API + 查询/操作类型 + `/sync` 页段（按联系人/群规划与 Lead 冻结）；不写 Identity 备注 | Query 权威；失败/并发冲突刷新；无伪造成功 |
| 群资料/公告/角色/禁言 | 现有人成员/房间/禁言；owner/member 角色 | Collaboration 加 admin 角色、`announcement/profile_version/mute_all/status` 等及权限矩阵（02 方案）；`profile_version` 冲突；owner 转让/解散 | 按权限显隐/禁用；409 重载；无新 WS 帧；无假系统消息/头像 |
| 会话置顶/免打扰 | 现有 `room_members` 可作为每用户事实载体，但无字段 | Wave 2 冻结每用户置顶/免打扰字段、操作 API 与同步暴露；具体命名不作为本 brief 结论 | 仅服务端成功后改状态；扁平列表排序；跨设备同步；不改未读语义 |
| 撤回 | 现有 `POST .../recall`、`message.updated`、tombstone/version 合并、错误码 | 建议增加服务端判定/返回可撤回资格或房间策略（是否必须新增字段由 Lead 冻结）；现有接口在资格失败时需稳定错误 | 菜单动作；无本地时限/倒计时；pending 不可撤回；成功清正文/附件视图 |
| 文件元数据/上传/下载/预览 | 无 Files 服务 | Files API（04 方案）：代理上传、状态/宽限清理、元数据读取时视图、按消息/房间上下文下载/缩略图；Collaboration 消息引用校验；协议内容类型扩展 | renderer 无 token/URL；上传/取消/失败/重试真实；图片走授权字节；不嵌入 HTML/PDF |
| 文件/图片/图片表情消息 | 现有 `messages` 的 `content_type/content` 字段和发送/幂等/同步/撤回链路 | 固定最小内容信封（只含 file ID 等引用）；服务端校验；客户端 `protocol.ts`/validation/pending/content 渲染扩展；协议版本/旧客户端 reset 策略（05 已指出） | 不携带文件元数据/URL；未知 content_type 有安全回退；不能出现实时帧被丢而历史可见的半套状态 |
| 表情选择器/最近 | 无 emoji 数据/组件 | 客户端内置 Unicode 数据与选择器 UI；最近使用本地存储（无服务端表） | 账号隔离；不引 UI 框架/外部 CDN；不展示未接通的目录 |
| 群头像（后续） | 无 Files | 02/04 方向：只存 `avatar_file_id`/引用，Files 校验；不复制元数据、不公开桶 | 无文件能力前不显示假头像；读取也受权 |
| Electron 文件/图片能力 | `chat:request` 仅 JSON；CSP `img-src 'self' data:`；preload 窄 | 独立受控 file IPC（上传/取消/进度/读取图片/下载保存）、Main 持会话与取消、CSP 最小变更、白名单/负向测试 | 不暴露原始 IPC/URL/路径/对象 key；不关闭 sandbox/webSecurity；状态/账号切换清理 |

## 7. 未决问题（交 Lead / Phase 1 冻结）

1. **好友申请/私有备注的客户端证据缺口**：直接实现仅 OI（申请、备注）与 SW（申请）；EW/TW 只是邀请。需要 Lead 决定补充 OpenIM 其他客户端/外部证据，或记录例外后冻结 UI/API；本 brief 的交互方案是模式性建议，不能单独作为后端字段/API 的门禁。
2. **拉黑/阻断是否在本轮 UI 范围**：整体计划提到拉黑与解除，本任务清单未列；SW blocked 分组、EW decline-and-block、TW block 确认有代码。需明确是否本轮 UI 纳入；本 brief 不提前设计“拉黑”菜单。
3. **撤回确认与资格字段**：是否显示 `can_recall`/撤回时限/房间策略、是否必须弹确认、过期菜单如何消失；不新增字段时的体验缺口是否接受。建议服务端给资格，UI 不硬编码/不倒计时。
4. **置顶/免打扰的字段与语义**：布尔置顶还是 rank；是否同一成员行读写；免打扰是否影响未读点/计数（建议不影响）；免打扰二态字段名避免与群 `mute_all`/`muted_until` 混淆；具体由 Wave 2 冻结。当前无 Notifications 服务，不承诺实际通知动作。
5. **通讯录工作区形态与旧行为**：通讯录是第二工作区还是侧栏 Dialog；原“新建会话”按用户名建单聊/群是否完全改为联系人选择；P1 已存在非好友单聊、旧群中非好友成员的 UI 表现；“重新加好友”入口如何显示；均需 Lead 与 contacts/chat 设计共同冻结（G2 规格已给方向）。
6. **备注长度/显示优先级/清空语义**：长度上限（OI 16 只是参照，不应直接固定）、空备注是否等于清除、解除好友后的清理（G2 说清理），以及单聊标题/群成员列表/搜索（本轮无搜索）中的显示优先级。UI 统一封装一处解析。
7. **群权限矩阵与危险操作范围**：owner/admin 能否设管理员、移除/禁言其他 admin、admin 是否可切换全员禁言、owner 转让的候选、解散/退出的确认文案；02 已列部分未决，UI 只按冻结矩阵显示；客户端不复制 Mattermost/Rocket.Chat 的全局管理员绕过。
8. **群资料编辑的未保存变更/跨设备延迟**：是否需要未保存关闭提示（MM 有）、资料修改后其他设备何时可见（由下一轮 `/sync`/操作响应的冻结时延决定）、打开群信息时是否强制刷新；不新增 WS 帧。
9. **上传传输与取消语义**：UI 是否先通过 Main 原生文件选择（避免 renderer 读取本地路径/大字节传输），还是受控 renderer 字节通道；取消后服务端上传状态/清理的可见反馈；上传完成但未发送文件的宽限/GC；重试创建新 file ID 与 UI/幂等如何配合；拖拽/粘贴是否本轮支持（当前建议先点击选择）。
10. **图片预览字节通道**：采用 blob URL 时需要 `img-src 'self' data: blob:` 的最小 CSP 变更（推荐评估）还是受控自定义协议；两者的安全/测试/缓存取舍要冻结。下载/打开外部的产品范围（本轮建议只下载，不自动打开/不嵌 PDF/HTML）；缩略图/原件大小上限与错误码。
11. **文件元数据读取路径**：由消息读取 API 返回读取时视图还是客户端二次批量查 Files；影响消息渲染 query、离线/缓存、N+1/延迟；04 尚未冻结。UI 不应把元数据写回消息/pending。
12. **协议/旧客户端策略**：新的图片/文件内容信封与 `content_type` 对现有客户端的实时解析、pending 指纹、撤回/同步版本的影响；05 已指出未知 content 丢帧风险。需要 Lead 与 Realtime/Web 共同冻结，不能做 HTTP-only 半套。
13. **新 shadcn 组件登记**：DropdownMenu/Popover/Progress（及可选 Tabs/ContextMenu）需要补桌面 UI 合同与依赖登记；当前 `radix-ui` 统一包是否覆盖所有所需 parts 需实现前核对；不新增第二 UI/图标库。
14. **最近使用/收藏的账号与清理**：本地最近使用的上限/存储、登出/切换账号清理；收藏/自定义目录如后续纳入，按 05 需另行补证据/变更；本轮不展示空功能。
15. **Electron E2E 主机阻塞**：AGENTS 记录的 Playwright/Electron host-level 启动失败需在最终验收前解决或保留 `blocked`；文件对话框自动化、真实 MinIO、多账号窗口、对比度/焦点测试需提前验证可行性。

## 8. 真实 Electron E2E 与证据关注点

1. **真实依赖与两账号/双设备**：使用真实 Identity/Collaboration/Realtime/Files/MinIO/PostgreSQL/Redis/NATS；至少两个真实账号验证好友申请发送/接受/拒绝/取消/并发过期、备注隔离、解除后 composer 只读、群角色/公告/禁言/转让/解散、置顶/免打扰跨设备/重连收敛、撤回窗口边界、文件上传/下载/预览授权/撤权。不能用固定成功 fixture 或浏览器替代 Electron。
2. **文件链路（真实字节与取消）**：1 KiB/1 MiB/10 MiB 等边界上传；进度显示、取消在途上传、可移除/重试、上传失败不清空消息历史；下载保存/取消/失败、图片授权加载/缩略图、允许/拒绝类型（含 SVG/HTML/伪装扩展名）、越权/已撤回/被移出后的读取拒绝；确认 renderer 不出现 token/对象 URL，Main 不转发任意 URL/路径；CSP/导航/新窗/权限策略不退化。Blob URL 创建/释放与账号切换清理要有证据。
3. **IPC/CSP 安全回归**：更新 `tests/chat-policy.test.mjs` 和/或新增文件 IPC 策略测试，覆盖未授权路径/方法/URL、超大请求/响应、非法 file ID、跨上下文读取、任意保存路径、取消/账号切换；CSP 只允许必要的 `img-src blob:`（若采用）；`connect-src` 保持关闭；sandbox/contextIsolation/webSecurity 不得关闭。新增 Preload 方法必须是窄语义并有可信 frame 校验。
4. **协议/待发/同步回归**：图片/文件/图片表情内容类型走真实发送、persisted ACK、WS created/updated、history/after_change、`/sync`、pending IndexedDB 重试与同指纹幂等；未知 content_type 回退；撤回清正文但保留位置；client_msg_id 重试不重复；附件未就绪不能发送；旧协议 reset 策略与现有 `chat-sync-reset/chat-sync-recovery/chat-reconnect` 测试兼容。
5. **权限/冲突/离线**：好友申请已在另一设备处理、群资料版本冲突、成员/角色并发、被移除后操作、全员禁言与我方 composer、文件撤权、离线错误不自动重试、重连后用户显式刷新；所有失败显示真实错误且不自动用旧版本；无假成功/假空/假成员/假头像/假撤回。
6. **可访问性与响应式**：新 surfaces 跑现有 `contrast` 帮助函数（含 disabled/placeholder/错误/进度文案）；Tab/Shift+Tab/Escape/Enter/方向键操作菜单、Popover、Dialog、灯箱；焦点陷阱与返还、虚拟列表内菜单不被裁切；屏幕阅读器角色/aria-live/progressbar；中文 IME 输入时 Enter 不误发送、emoji 插入不破坏组合；reduced motion；960×640、1280×800、1440×900 和 390px renderer 路径无横向滚动、无不可达动作；菜单/附件 44px 目标。
7. **布局/内容边界**：长群名/公告、长文件名、无权限/文件失效/已撤回消息、空通讯录、空申请、加载失败、部分页、reset 重建中；不从旧 Vue 外链/假资源加载图片；不以颜色单独表达置顶/免打扰/角色。
8. **证据绑定与现状阻塞**：新 E2E 绑定最终 revision、环境、数据库/Files fixture、命令/退出码、截图/对比度报告；既有 `chat-layout`、`electron`、`chat-policy`、`security`、`chat-request-cancel`、`chat-sync-*` 等回归必须全跑。当前 Electron host-level 启动/最终 S7 等未闭合项按 AGENTS 保留真实阻塞，不能用 UI 单页测试或功能通过抵消。

## 9. 关键文件快速索引

- 现有 Syncwave 客户端：`syncwave-web/src/app/desktop-shell.tsx`、`src/features/chat/{chat-workspace,chat-panel,members-dialog,message-list,queries,chat-store}.tsx/ts`、`src/features/chat/format.ts`、`src/features/chat/model/{pending,messages,rooms}.ts`、`src/shared/realtime/protocol.ts`、`src/shared/api/{chat,chat-types,chat-validation}.ts`、`electron/{main,preload}.ts`、`electron/chat-policy.mjs`、`src/shared/ui/*`。
- 现有测试：`syncwave-web/tests/chat-layout.e2e.mjs`、`tests/electron.e2e.mjs`、`tests/contrast.mjs`、`tests/chat-policy.test.mjs`、`tests/security.test.mjs`、`tests/protocol.test.mjs`、`tests/pending.test.mjs`、`tests/chat-*.e2e.mjs`。
- 代码证据：第 3 节表格按模块列出 MM/RC/ZL/SW/EW/TW/OI 的路径与行号；本 brief 未复制任何外部源码到产品代码。
- 并行结论：`docs/refactor/wechat-im-parity/research/02-groups.md`、`04-files-media.md`、`05-stickers-emoji.md`；最终字段/API/协议以 Lead 的 Phase 0 汇总与 Phase 1 设计中冻结内容为准。

**本 brief 的结论仅为客户端交互/状态研究，不是最终设计或验收；第 7 节未决项在第 1 节所列服务/契约冻结前不得开始实现。**
