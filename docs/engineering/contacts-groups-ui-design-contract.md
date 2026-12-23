# 同频 G2 联系人与群聊 UI Design Freeze

> 2026-12-18 桌面视觉更新。本文件的聊天工作台、联系人、朋友圈首页和右侧群信息视觉以 [同频参考图还原合同](../../openspec/changes/desktop-chat-reference-parity/design.md) 中对应页面为准。当前业务权限、数据及 Electron 约束仍按各自合同执行。

日期：2026-12-16；适用：`g2-contacts-groups`；状态：**设计冻结**。依据：[G2 设计](../../openspec/changes/g2-contacts-groups/design.md)、[G2 规格](../../openspec/changes/g2-contacts-groups/specs/)、[联系人/群/客户端调研](../refactor/wechat-im-parity/research/)、[Lead 裁决](../refactor/wechat-im-parity/phase-1-decisions.md)、[Web 设计草案](../refactor/wechat-im-parity/design-drafts/web-design.md) 与既有 [桌面 UI 合同](desktop-ui-design-contract.md)/[Chat Design Freeze](chat-ui-design-contract.md)。本文件只冻结 G2 范围；文件、图片、表情收藏、会话置顶、群头像、DND、通知等由后续切片另行冻结。

> **关系链扩展说明（2026-12-18）**：任务 5.1 已冻结 [关系链契约](im-relationships-contract.md) 与 [关系链验收计划](im-relationships-acceptance-plan.md)。G2-B/C/D/E/F/H 仍是对应关系操作的前端入口；本任务不新增普通用户 UI Surface，管理员批量导入不进入 renderer allowlist，批量备注更新本阶段无新增 UI。新增查询/分页/增量端点只有在更新本 UI 合同并登记精确 Electron method+path(+query) 白名单后才可由客户端使用；权威关系集合继续使用既有同步路径，`/v1/sync` v5 与 UI 正式迁移由 11.2/11.5 完成。下文 G2 历史描述中的 sync 版本已由任务 6.9 升级为 v5；当前 renderer 的同步 token 校验更新为 v5，关系/群 UI 的完整 v5 消费与迁移仍由 11.2/11.5/11.6 完成。
>
> **关系链前端数据契约（2026-12-18，任务 5.8）**：新增 [关系链前端数据契约](im-relationships-frontend-data-contract.md)，冻结关系实体权威来源、TanStack Query 缓存、全量/增量/分页合并、写后收敛、错误/隐私和 11.5/11.15 验收边界。当前运行中的 G2 UI 以 `/v1/sync` v5 的 `contacts`/`friend_requests`/`blocks` 完整枚举为权威；5.3-5.6 的 HTTP 查询/批量端点尚未加入 Electron allowlist，不能作为 renderer 的第二权威缓存。关系 v5 片段自身验收与 UI 迁移仍待 5.7/11.2/11.5。
>
> **11.5 批量备注 UI 扩展（2026-12-20）**：任务 11.5 在 G2-B 通讯录登记“批量备注”动作：标题栏新增图标按钮（可访问名称“批量备注”），打开既有 Dialog；使用现有 FriendPicker（Button 行的 `aria-pressed` 选择态，不引入新 shadcn 组件）选择 1..100 位当前好友，应用 0..60 字符的统一备注（留空清除）。响应逐行展示 `updated`/`unchanged`/`error`，部分行失败不得冒充整体成功或整体失败；有成功行后等待提交之后的完整 v5 关系同步确认，期间保留旧集合与真实进度，不直接回写第二关系集合。Main/Preload 仅新增 `PATCH /v1/contacts` 的精确 method+path+body allowlist（1..100 个唯一 SnowflakeId + 0..60 字符 remark），`POST /v1/contacts/import` 仍不进入 renderer/Preload。既有“批量备注更新本阶段无新增 UI”描述在本任务范围由本段取代。指定用户查询继续使用既有精确用户名查找和按 ID 读取公开资料，未处理计数继续按完整 v5 pending 集合计算；本任务不新增 HTTP 关系查询/ID/增量/批量导入 allowlist，保持 v5 单一权威。实现与真实打包 Electron 证据见 任务 11.5 报告。
>
> **群组扩展契约（2026-12-18，任务 6.1）**：新增 [群组契约](im-groups-contract.md) 与 [群组验收计划](im-groups-acceptance-plan.md)。G2 群信息/成员/角色/禁言/转让/退出/解散仍是 11.6 的 UI 入口；需扩展群资料/策略、入群申请审批、成员全量/增量/摘要、成员群内资料等 Surface。当前 G2 UI 继续使用现有 G2 端点和 `/v1/sync` v5；新群组端点尚未加入 Electron allowlist，唯一最终同步的群/成员/申请片段由 6.9 完成，UI 迁移由 11.2/11.6/11.13/11.15 完成；本任务不改 UI。6.3 已实现群创建/资料/策略及真实群头像的 HTTP 支持，6.4 已实现入群申请/审批/查询的 HTTP 支持，6.5 已实现成员读面/增量/资料/群摘要的 HTTP 支持，6.6 已实现邀请模式/角色与生命周期的 HTTP 支持，6.7 已实现禁言/公告/策略与群内成员加好友的 HTTP 支持；仍不加入 renderer allowlist，UI/11.6 尚未实现。
>
> **Files/群头像 supersession（2026-12-17）**：`im-files` 已将群头像纳入正式 Apply。本文件中“群头像后置/无字段”“群头像未进入 G2 不展示按钮”的历史边界由 [Files/图片/表情与群头像 UI Design Freeze](im-files-ui-design-contract.md) 取代；G2-G 群信息 Surface 增加群头像显示及 owner/admin 设置/替换/移除、普通成员只读、direct/disbanded 无编辑；G2 的 WS v2 描述在 Files 发布窗口由协议 v3 取代（`/sync` 仍 v3、无收藏 v4）。本文件其它 G2 Surface/权限/版本语义继续有效。
>
> **群聊布局 supersession（2026-12-17）**：用户提供群聊/群信息参考布局并要求对齐。桌面群聊主区与群基本信息侧栏的布局、成员网格/搜索/添加/移出与群资料分区由 [群聊消息与群基本信息布局 Design Freeze](group-chat-layout-ui-design-contract.md) 冻结；本文件中 G2-G 的桌面 Sheet 默认、成员对话框布局和群聊头部描述在该布局范围由新合同取代（960–1279px/390px 仍可用 Sheet/可收起侧栏），G2 的真实权限/资料/角色/禁言/转让/退出/解散/头像/版本语义全部保留。参考图中的群二维码、聊天搜索、入群审批、群备注/群昵称、语音视频等范围外能力不实现、不伪造。

## 1. Surface 与布局

| 代号 | Surface | 内容与边界 |
|---|---|---|
| G2-A | 导航/壳层 | 保留现有标题栏、导航轨、消息主区；启用原 disabled 的“通讯录”入口；不新增路由运行时、窗口或第二套 UI/状态体系 |
| G2-B | 通讯录工作区 | 通讯录标题、真实好友列表、真实新朋友入口/数量（只按已完整同步的 pending 集合计数）、添加朋友入口、黑名单入口；空/加载/错误/选中态；不对未完成/失败页显示 0 或假空 |
| G2-C | 好友申请 | “新的朋友”真实待处理 incoming/outgoing 列表与接受/拒绝/取消操作；操作中/冲突/权限错误真实反馈；不展示已处理历史；不提供他人申请越权读 |
| G2-D | 添加朋友 | 仅精确用户名查找真实资料、发送真实申请；显示 pending/already_friends/通用不可用/错误；不提供全站目录、模糊搜索、通讯录上传 |
| G2-E | 联系人资料 | 真实公开资料、好友私有备注编辑/清除、解除好友、拉黑/解除拉黑、真实“发消息”入口；非好友只提供添加申请/适用解除拉黑；黑名单列表可解禁 |
| G2-F | 新会话/建群 | 现有新建会话 Dialog 改为从真实联系人选择好友：单聊仅好友、群聊需至少一名好友与合法群名（1–60）；精确用户名只留在添加朋友；打开已有 direct 返回真实房间 |
| G2-G | 群信息/群管理 | Sheet 保留为窄屏及完整管理回退：群名/公告、真实成员分页与角色、邀请自己的好友、移除、个人禁言/解除、admin 任免、全员禁言、群主转让、退出、解散；按服务端矩阵展示/禁用；确认与 403/409 刷新。宽桌面（≥1280px）按 [群聊布局合同](group-chat-layout-ui-design-contract.md) 由常驻右侧群信息侧栏提供真实成员搜索/头像网格/添加/移出与群资料/管理；行为/权限/版本语义与 Sheet 相同。 |
| G2-H | 聊天只读/禁言态 | 好友解除/拉黑后的既有单聊历史仍可读、composer 真实只读并显示原因与“添加朋友/解除黑名单”入口；群个人禁言/全员禁言真实禁用（owner/admin 不受全员禁言）；系统消息/假状态禁止 |

- 桌面窗口：960×640 最小、1280×800、1440×900 验证；390px 只作为 renderer 单栏响应式路径。通讯录桌面为列表+详情；窄屏列表/详情单栏切换并保留滚动/焦点。不得整页横向溢出。
- 群信息 Sheet 桌面右侧约 400px、390px 全屏；独立滚动，长成员列表可滚动/虚拟化；关闭 Sheet 把焦点还给触发控件；确认 Dialog 可叠加，危险确认默认焦点在取消/安全动作。
- 主界面文案保持微信式克制，不显示阶段徽标/技术术语/假系统消息/假头像/假计数。G2 当时未进入的群头像/文件入口现按 Files UI 合同接入，不展示假按钮或假头像；免打扰/通知等仍未进入范围。
- 既有 S6-C 消息/草稿/待发/已读/撤回/重连行为保持；G2 本身不改变消息内容协议（当时 WS 仍 v2）；`im-files` 发布窗口统一升级 WS v3 并新增文件/图片/表情消息与群头像，详见 Files UI 合同。

## 2. 数据、状态与权限合同

- 权威联系人、好友申请、黑名单集合**只来自 `/v1/sync` 完整枚举页段**（当前代码 v5；仍使用完整枚举页段，关系 v5 片段自身验收与 UI 迁移见前述关系链前端数据契约）；TanStack Query 是唯一正式实体缓存。Zustand 只放本地选择、表单/弹窗、待确认与同步提示状态，不建第二联系人/群 store。
- 客户端在某页段完成（`has_more=false`）前不得把已收集页当最终集合，也不得删除未出现项；页失败、取消或非法响应保留旧集合与真实进度。`reset_required` 时保留旧权威展示并进入真实重建；重建完成前不假空、不假删除。收到 Realtime BFF 的 502 `sync_response_too_large`（2MiB 上限真实最坏页，无 token/无页段）时保留旧集合与同一 cursor，可在同一 cursor 上有界递减页 `limit` 重试（最小 1，不得无限重试/推进 cursor/截断）；最小 limit 仍失败则显示真实错误，不把它当成空集合或成功；不得用重试掩盖其他 5xx/权限错误。
- 写成功不得用无版本 HTTP 响应直接补丁联系人/申请/黑名单权威列表。写后如需立即更新，必须触发并等待一个从提交之后开始的新完整同步轮次；等待期间保留旧集合、显示局部“正在更新…”，禁用同一目的地冲突动作。若当前实现不能立即触发同步，必须显示真实“操作已提交，列表待同步”，不得假成功；具体触发机制由 Web/Realtime 实现并测试。
- 联系人资料按公开资料接口按需读取、按用户 ID 缓存于 TanStack Query；只为可见/overscan 行请求，不在客户端全量预取或写入 sync。联系人按服务端 `created_at DESC` 稳定排序（没有批量/排序资料 API 前不做显示名字母排序）；资料缺失/待加载显示可访问占位，不用 user ID 拼假名；不显示 `avatar_url` 外链，头像采用受控本地占位直至后续头像切片。
- 房间摘要/详情/成员：`profile_version`/`acl_version`/`membership_epoch` 分别守卫；迟到的旧 HTTP/sync 响应不得覆盖新资料、新角色或旧 epoch。成员列表使用顶层 `acl_version`；分页中发现版本变化丢弃已收集页并重取，不混合不同版本页。
- 好友门禁：已有 direct 历史保持可读；非好友新键、新建 direct、群创建/邀请按服务端 403/错误展示真实只读/原因，不自动重试、不在客户端绕过。解除好友/拉黑、解除拉黑后的发送能力仍以服务端真实结果为准，不乐观恢复。
- 群权限：UI 按真实当前角色展示但服务端是唯一权限事实；操作失败（403/409/404/版本冲突/移除）显示真实错误并刷新摘要/成员/资料，不用旧角色继续、不自动重试、不本地构造成功系统消息。用户可从操作响应/下一完整同步轮看到角色/资料/禁言变化；没有联系人/群/角色 WebSocket 帧。
- 拉黑隐私：仅显示自己的黑名单与解除操作；被拉黑方不得到显式状态或专用错误，只显示通用失败/关系缺失。拉黑确认说明将解除好友关系；解除拉黑不恢复好友/备注，不显示假恢复。
- 成功/失败/加载/空必须区分；空态只能在完整权威集合确认没有数据时出现。错误使用稳定错误到中文文案映射，暴露 retry/刷新/返回路径，不暴露内部错误/堆栈/令牌/其他用户资料。

## 3. Electron Main/Preload 与安全边界

- 沿用现有桌面壳：token/refresh/WS 票据只在 Main；renderer 不接触 access/refresh token、原始 IPC、fs/shell 或任意网络 URL。G2 不增加文件字节通道、不改变 CSP 为文件预览放宽。
- Main 受控聊天路由/方法/query/body 白名单扩展至 G2 联系人写、黑名单、群管理端点及 sync v3 路径；拒绝任意 host、路径穿越、内部路由、未知/超限参数；保持 401 单飞 refresh（一次原请求重试）、取消、错误投影和账号切换清理。
- Preload 只暴露经类型化的联系人/群/同步窄 API；不暴露原始请求、token 或任意 `ipcRenderer`。禁止把用户资料/备注/黑名单跨账号写入全局状态；切换账号/退出清理 Query、同步缓冲、本地选择与表单、旧连接/定时器。
- G2 不新增 WS 协议版本或帧；sync token v3 由 session runtime 消费，旧 v2 token 按 reset 路径处理；不得把 sync 页失败当成空/删除，不得新增独立轮询/第二同步。2MiB 上限/超限按真实错误呈现，不截断。
- 沿用既有 `Message`/`Bubble`/`Avatar` 与 shadcn/Tailwind 语义 token；基础控件继续官方 shadcn 源码，不引第二 UI/表单/图标体系。G2 需新增登记的官方组件仅 **Sheet**（群信息/资料侧面板）与 **DropdownMenu**（成员/资料操作）；沿用现有 Button/Input/Textarea/Label/Dialog/Badge/Card/Alert/Separator/Empty/ScrollArea/Avatar。若实现确需其他组件，先登记 UI 合同/OpenSpec，不以临时手写控件绕过。

## 4. 可用性、无障碍与文案

- 可读文字（含 placeholder、错误、禁用原因、badge）对有效背景对比度 ≥4.5:1；主要操作目标约 44px；焦点可见；Dialog/Sheet 关闭后焦点归还触发点；Escape 只关闭最上层；危险群操作确认默认焦点在取消/安全动作。
- 所有操作可键盘完成；列表行/菜单支持方向键、Enter/Space；IME 组合期间不误触发发送；成员移除/资料消失后焦点转列表/标题；错误使用 `role=alert`，操作结果/更新使用 `role=status`，不自动消失；状态不只靠颜色。
- 焦点/键盘/ARIA 名称覆盖：新朋友待处理、黑名单、角色（owner/admin/member）、禁言、全禁、群状态、发送只读原因、资料占位、同步等待/冲突；不可用操作有可执行原因和路径（重试/刷新/添加朋友/解除拉黑）。
- 支持 reduced-motion；不新增自写动画；使用既有组件过渡。390px/窄屏与桌面尺寸不得溢出；长备注/群名/公告/用户名正确换行或可访问截断。
- 文案克制（参考 Web 设计 §5.4）：例如“正在加载通讯录…”“无法加载通讯录。”“暂无好友”“群资料已更新，请刷新后重试。”；不出现 Phase、sync token、ACL、grant、internal 等技术术语；不堆免责声明/阶段徽标。

## 5. 验收与证据

- 真实 Electron（普通 ACL 临时路径中的真实打包应用，保持 sandbox/contextIsolation/nodeIntegration=false/CSP）连接真实 Identity/Collaboration/Realtime/PostgreSQL/Redis/NATS；至少双/三真实账号：申请/接受/拒绝/取消/并发终态、备注/拉黑隔离、解除好友只读、群建/邀请/角色/禁言/转让/退出/解散、跨设备 sync v3/旧 token reset/重连；不使用浏览器/mock/假账号代替。
- UI 必须覆盖加载、空、错误/重试、权限拒绝、409/版本冲突、离线/重连、同步等待、数据缺失资料占位、被拉黑通用失败、历史单聊只读；记录截图/对比度/键盘焦点/390px 与桌面检查/控制台 CSP 错误。
- 主进程路由/IPC 负向测试、renderer 无 token/无任意 URL、账号切换清理、pending 不丢、未实现类型不误显示通过；真实身份/同步/群最终状态由独立 DB/接口核对。
- 完成前不得声称 G2 UI 通过；最终结论由未参与实现的新独立 Agent 按 G2 验收计划签署，`passed/failed/blocked` 不被其他通过项抵消；不自动提交/推送/归档/部署。
