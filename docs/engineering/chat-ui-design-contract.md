# 同频 S6 Chat Design Freeze

> 2026-12-18 桌面视觉更新。本文件的聊天工作台、联系人、朋友圈首页和右侧群信息视觉以 [同频参考图还原合同](../../openspec/changes/desktop-chat-reference-parity/design.md) 中对应页面为准。当前业务权限、数据及 Electron 约束仍按各自合同执行。

> G2 扩展（2026-12-16）：S6-D 新建会话改为从**真实联系人**选择好友；精确用户名查找只保留在“添加朋友”流程；好友门禁、群创建/管理、黑名单与单聊/群只读状态以 [G2 联系人与群聊 UI Design Freeze](contacts-groups-ui-design-contract.md) 与 G2 规格为准。S6 其它聊天/待发/已读/撤回/合并/连接合同继续有效。

> 会话置顶扩展（2026-12-16）：会话行置顶/取消置顶、排序和版本合并 UI 由 [会话置顶 UI Design Freeze](conversation-pin-ui-design-contract.md) 冻结；不改变本文件其它聊天合同。
>
> Files/协议扩展（2026-12-17）：`im-files` 的图片/文件/表情消息、附件上传/取消/重试、图片预览/保存、群头像和 WS protocol v3（`syncwave.ws.v3` 子协议/帧 version=3、协议不兼容终态）由 [Files/图片/表情与群头像 UI Design Freeze](im-files-ui-design-contract.md) 冻结。消息内容新增 `image|file|sticker`（单 file_id 规范 JSON）；S6-C 主聊天区增加附件卡与群头像显示，S6-B 会话栏群项显示真实群头像；发送结果未知时仍沿用本文件 pending/幂等/不自动重发语义。本切片不提供收藏/“我的表情”/最近使用/Unicode emoji 选择器（后续 `im-stickers`）；[S6 spec](../../openspec/changes/p1-react-chat/specs/react-chat/spec.md) 中“仅 text/plain”的内容类型限制由 im-files 规格取代，其它合同继续有效。

> Stickers/sync v4 扩展（2026-12-17）：`im-stickers` 增加 composer 表情入口、静态 Unicode emoji、我的表情（唯一来源 `/sync` v4 `sticker_favorites` 完整页段）、来源 sticker 消息添加、自上传成为表情、收藏移除/发送与按账号 IndexedDB 最近使用，详见 [im-stickers UI Design Freeze](im-stickers-ui-design-contract.md)。本切片不新增消息类型、不新增 WS 帧，WS 保持 protocol v3；写操作等待完整 sync v4 确认，409 不自动重试。

> Group-chat-layout 扩展（2026-12-17）：≥1280px 的 active 群聊主区采用“聊天主区 + 常驻群信息侧栏”（真实群名/成员数、成员搜索/头像网格/添加/移出、群资料/头像、角色/禁言/转让/退出/解散），960–1279px 与 390px 继续用现有 Sheet 回退，详见 [群聊消息与群基本信息布局 Design Freeze](group-chat-layout-ui-design-contract.md)。S6 的消息待发/ACK/已读/撤回/同步/重连与 composer 语义不变；本变更不新增后端/协议能力，不复制参考图中范围外入口。

日期：2026-12-16；适用：`p1-react-chat`（S6）。依据：[S6 design](../../openspec/changes/p1-react-chat/design.md)、[react-chat spec](../../openspec/changes/p1-react-chat/specs/react-chat/spec.md)、[桌面 UI 合同](desktop-ui-design-contract.md)。本文件是 S6 的 Surface/状态/交互/消息合并/待发/恢复冻结；后续实现不得以“示例方便”伪造业务、替换 UI 体系或绕过真实后端。

## 1. Surface 与布局

| 代号 | Surface | 内容与边界 |
|---|---|---|
| S6-A | 标题栏/导航轨 | 保留 S1 窗口控制、拖动区、同频标识、消息与设置入口；联系人等未实现入口明确不可用，不假成功 |
| S6-B | 会话栏 | “消息”标题、真实“新建会话”、真实 active 房间列表、对端/群名、最近可见消息、时间、未读点、选中态；无搜索框、无假会话 |
| S6-C | 主聊天区 | 房间头（标题、成员入口、连接/重连状态）、虚拟消息列表、连续同发送者 MessageGroup 分组（组末头像）、tombston、pending/ACK/未知/失败、composer |
| S6-D | 新建会话 Dialog | 私聊/群聊、精确用户名查找、真实资料、成员选择、群名 1–60、创建调用；已有 direct 由服务端返回并打开 |
| S6-E | 成员 Dialog | 真实成员资料/角色/epoch/禁言、加载更多；owner 添加/移除/禁言/解除；普通成员退出自己；direct 只读 |
| S6-F | 设置 Dialog | 真实账号资料、退出登录、版本/开发端点、S1 健康诊断（健康 IPC 仍真实可用） |

- 初始窗口最小 960×640；验证 960×640、1280×800、1440×900。390px 仅 renderer 开发响应式检查；采用单栏路径（会话列表/聊天切换、返回、设置入口），不作为原生移动端承诺。
- 微信式三栏仅作结构：约 64–72px 导航轨、240–300px 会话栏、弹性主区；无整页横向溢出。消息区使用原生滚动容器 + `@tanstack/react-virtual`，不把虚拟列表嵌入 Radix ScrollArea 造成双重滚动。
- 仅使用 shadcn 官方组件源码与 shadcn `theme-blue` 语义 token（蓝色 primary，蓝灰 secondary/muted/border）：Button/Dialog/Input/Label/Badge/Card/Alert/Separator/Empty/Textarea/Message/Bubble/Avatar/ScrollArea。S6 新增官方 `Textarea`；不引入第二套 UI/主题/表单库，不新增 hex 色板或大段覆盖 CSS。消息展示按官方 Message 文档组合，连续同发送者用 `MessageGroup`，组末显示头像。
- 主界面文案保持克制；范围/技术说明留在设置/可访问名称；不堆叠免责声明、阶段徽标或重复解释。不显示逐成员已读回执（P1 无该事实）、假未读数字或不可用业务假按钮。

## 2. 状态矩阵

- **会话目录**：加载；空（“还没有会话” + 真实新建入口）；错误（保留真实旧状态 + 重试）；正常/部分页；离线/重连；`reset_required` 重建中。
- **房间历史**：加载；空房间；错误 + 重试；加载更早中；正常；权限/移除；`reset_scope=room` 重读 baseline。加载旧页/失败都不能显示假空。
- **发送**：空/超过 8 KiB 禁用；发送中（pending）；已发送等待正式实体对账；待确认；失败；IndexedDB 写入失败（明确提示且不发送）。
- **连接**：连接中/已连接/重连中/离线（自动重连耗尽后显示显式“重新连接”）/会话过期回 AuthGate；不把旧 token 或假成功带入 UI。
- **新建会话**：初始/查找中/找到/未找到/创建中/创建失败/已有 direct。
- **成员**：加载/加载更多/角色/禁言/操作中/409 epoch 冲突刷新/无权限。
- **设置**：资料/版本/开发端点/健康诊断（真实检查）/退出中/退出失败。

## 3. 交互冻结

- **建房/加成员**：仅通过 `GET /v1/users/by-username/{username}` 精确查找真实用户，再调用真实 `POST /v1/rooms` 或 add-member。不提供模糊搜索、用户列表、好友/联系人；不伪造本地用户或成员。群聊 owner 由服务端决定；direct 由服务端返回既有房间。
- **消息**：Enter 发送（非 IME 组合、非 Shift）；Shift+Enter 换行；组合期间 Enter 不发送。发送先写 IndexedDB pending，再发至多一次 HTTP；ACK 只确认原 pending；正式消息出现后按 `client_msg_id` 对账清理。未知/失败可显式重试（同 ID/同内容）或移除；4xx 不自动重发；不叠加 HTTP/WS 自动重发。
- **历史/滚动**：向上滚动到顶部附近触发一次 history；虚拟化 prepend 以原顶部消息为锚点，不跳位置。初始定位底部；仅当用户本在底部时跟随新消息，否则保持阅读位置并提供可访问的跳转底部动作。房间切换清空该房间滚动/测量状态。
- **已读/撤回**：房间选中且页面可见时调用真实 `PUT /v1/conversations/{id}/read`（`target=sequence`，保持单调），不伪造逐成员已读；自己的可见非 tombstone 消息可撤回，真实 updated 响应/WS 合并版本与 tombstone；pending 不可撤回。
- **成员**：所有写操作携带当前真实 `expected_epoch`；owner 的禁言为 24 小时或解除（真实 `muted_until`），409 重新读取并提示，不能用旧 epoch 自动重试。普通成员只可退出自己，direct 无变更动作。
- **设置/退出**：退出登录仅真实成功（或服务端已 401）后返回 AuthGate；网络失败显示真实错误并保持当前会话。退出/过期/切换立即停止连接、订阅、timer 与旧 generation 回调；pending 按账号保留在 IndexedDB（另一账号不可见/不可写），清空内存与 Query。
- **连接**：切换房间不重连；StrictMode 不产生第二个连接/timer；异常关闭按 1→2→4→8→16→30s（±20% 抖动、10s 握手超时）最多 6 次自动重连，随后显式重连；认证/协议终态停止。重连立即触发目录/房间恢复，不重发消息。

## 4. 缓存、待发与恢复合同

- 房间、消息、成员、资料正式实体只在 TanStack QueryClient；Zustand 仅本地交互/草稿/待发展示/连接展示；不建第二份消息/房间/成员 store。聊天 Query/Mutation 禁用默认自动 retry、窗口焦点/重连自动 refetch。
- 消息 Query 形状 `{byId, orderedIds, hasMoreOlder, nextBeforeSeq}`：同 id 以真实较高 version 合并；迟到 REST 不覆盖更高 WS version；tombstone 保留无正文事实；ACK 不制造 MessageView；连续窗口由 history/after_change 扩展，窗口以下旧更新保留在 byId，历史实际加载后再按 version 合并。
- 房间摘要按 `membership_epoch`/`acl_version` 守卫；旧 epoch/ACL 不复活或覆盖新关系；重入清空旧房间内容/token 并重读 history；`room.removed` 控制移除房间摘要/内容，保留 pending；单页/普通轮缺席不删；仅 `reset_required/sync` 完整重建后替换当前不可见集合。
- S5 token 是 opaque，不解析/构造；控制/目录与房间内容进度独立；history 快照 `change_token` baseline 不被较旧历史页跳高；after_change 固定上界/过滤空页推进/分域 reset；正常 WS 合并触发 HTTP sync=0；独立校准 30s±20%、最大陈旧 90s；每 tick 1 个 sync 在途、4 个 `limit=50` 页、2 个房间补拉并发；恢复缓冲 256 帧/1MiB/30s，超限取消受影响恢复并保留旧 token/旧缓存；reset 不误删 pending。
- Pending 记录以账号/房间/`client_msg_id` 为身份；先持久化至 IndexedDB 再发送；`sending` 在 reload 视为 `unknown`；`acked` 等正式实体对账；明确 4xx failed；403/409 noRetry；存储失败不发送。退出停任务但不批量删账号 pending。

## 5. 无障碍、内容与验证

- 可读文字（含 muted/disabled/placeholder/错误）对有效背景 ≥4.5:1；主要目标约 44px；焦点环清晰；Dialog 焦点进入/关闭归还触发；reduced-motion 生效；状态用文本/aria-live，不只靠颜色。
- S1 的 CSP、sandbox、contextIsolation、导航/新窗/权限/可信 frame 不得退化；S6 网络连接由 Main 持有，长期 token/WS 票据不进入 renderer；Preload 只增加受控聊天/实时/过期订阅窄 API，不暴露原始 IPC。
- S6 真实验收使用真实 Electron + 真实 Identity/Collaboration/Realtime/PostgreSQL/Redis/NATS；S1 控制 HTTP fixture 只用于 S1 IPC/安全回归并单独标注。真实 UI 必须覆盖加载/空/错误/权限/pending/ACK/未知/已读/成员/禁言/撤回/断线重连/同步 reset/校准/刷新恢复和中文 IME。
- P1 最终结论由 S7 独立验收；S6 自测不得宣称整链生产可发布。
