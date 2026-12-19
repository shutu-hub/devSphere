# Spec Delta

## Purpose

在 S1 Electron 安全壳与 S2 真实认证之上，交付 S6 的 React 桌面聊天页：用真实房间/成员/消息/实时/同步后端完成建房、私聊/群聊、历史、发送待发、实时接收、已读、撤回、重连恢复和退出。该能力必须把一个账号的正式实体收敛到 TanStack Query 单一缓存、把待发持久化到 IndexedDB、把长期 token 留在 Electron Main，并保留 S1 的安全/打包边界。它不把 S7 的整链容量/故障验收或 Files/Notifications/Social/生产发布提前带入。

## ADDED Requirements

### Requirement: 真实房间与聊天工作面

Renderer SHALL 只展示真实后端返回的认证用户、房间、成员、资料和消息，不得填充样例会话、样例头像、样例消息或固定的成功状态。登录后主界面 MUST 以真实的用户房间集合为会话来源，显示房间名称（群聊）或按真实成员资料解析出的私聊对象、未读状态和最近可见消息摘要；没有房间时 MUST 显示可操作的真实空态，不伪造会话。

主聊天面 MUST 支持选择房间、加载最新历史、加载更早历史、发送文本、接收实时消息、已读、撤回自己当前可见的消息、查看/管理成员以及退出登录。每条消息 MUST 区分对方/自己、显示随真实资料解析的发送者、真实时间、pending/已确认/失败/未知状态与撤回 tombstone；不得用本地内容冒充服务器已确认内容，也不得凭空生成其他成员的已读回执（P1 后端没有逐成员已读接口，界面只表达当前用户的已读位置/未读状态）。

所有页面状态 MUST 由真实请求/事件驱动：默认、加载、空、错误、权限拒绝、离线/重连、同步 reset、pending/ACK/失败/未知和成员角色/禁言状态均须有明确 UI；失败 MUST 保持真实失败状态，不得以空列表、假成功或旧数据冒充满足。主界面文案 MUST 沿用既有 shadcn 中性语义主题和微信式克制，技术诊断只放在设置/可访问名称或明确的真实空态中。

#### Scenario: 真实注册后看到真实房间集合
- **WHEN** 用户通过 S2 的真实注册/登录会话进入桌面壳
- **THEN** 会话栏只显示该用户当前 active membership 对应的房间及其真实摘要；没有房间时显示空态和建房入口，不显示样例数据

#### Scenario: 没有选择房间或房间没有历史
- **WHEN** 用户尚未选择房间，或所选房间的最新历史页确实为空
- **THEN** 聊天区分别显示选择会话/空房间的真实状态，不伪造欢迎消息或假历史

#### Scenario: 实时消息进入已加载或未打开房间
- **WHEN** WS 收到 `message.created`/`message.updated`，目标房间已加载或尚未打开
- **THEN** 已加载房间按实体版本合并并更新可见 UI；未打开房间只更新其真实目录摘要/脏标记，不得伪造已读或假消息；正常 WS 事件不触发逐条 HTTP sync

#### Scenario: 服务或权限失败不伪装成功
- **WHEN** 房间历史、成员、资料、发送、已读、撤回或建房请求返回依赖失败、权限错误或冲突
- **THEN** 界面显示对应真实错误/权限状态，保留可重试或可关闭动作；不得显示成功消息、假空列表或固定结果

### Requirement: 真实建房、成员管理与用户名解析入口

新建会话 MUST 区分 `direct` 与 `group`：私聊 MUST 通过精确用户名解析选出一个真实用户后调用现有 `POST /v1/rooms`（`member_ids` 只包含对端）；群聊 MUST 收集 1–60 字符名称和真实成员集合后调用同一接口。相同用户对的 direct 建房 MUST 接受后端返回的既有房间并打开它；群聊所有者 MUST 是当前用户，成员变更、角色和房间类型规则 MUST 服从真实 Collaboration API，不在 UI 复制或放宽后端权限。

成员界面 MUST 显示真实成员资料、角色、成员 epoch、禁言状态和分页入口；只有当前 active group owner MAY 添加/移除/禁言其他成员，普通 group member 只能退出自己，owner 不能退出/被移除，direct 不允许成员变更。写操作 MUST 携带当前真实 `expected_epoch`；409 `membership_epoch_conflict` MUST 重新读取成员并在 UI 提示，不得自动重试陈旧请求或把旧成员关系套到重入后的新 epoch。添加成员 MUST 先经精确用户名解析获得真实 user_id，再调用真实 add-member 接口；解除禁言 MUST 发送真实空 `muted_until`，不得只改本地显示。

用户解析 MUST 只调用本 change 新增的精确用户名接口；UI MUST NOT 伪造联系人选择器、模糊搜索、用户列表、好友关系或未经后端提供的资料字段。RoomDetail 创建响应 MAY 作为真实缓存种子立即打开新房间，但后续目录/摘要仍由同步恢复校正。

#### Scenario: 新建私聊与已有私聊
- **WHEN** 用户按精确用户名找到真实用户并创建私聊，或再次选择同一用户
- **THEN** 后端分别返回创建/既有 direct 房间，UI 打开同一个真实房间；不创建重复成员关系或假本地房间

#### Scenario: 新建群聊并添加成员
- **WHEN** owner 创建指定名称的群聊，随后按用户名查找并添加真实用户
- **THEN** 服务端成为唯一 owner 与成员事实源，UI 只展示成员接口返回的真实角色/epoch/禁言状态；添加成功后成员列表和房间控制摘要收敛

#### Scenario: 陈旧 epoch 或非法角色操作
- **WHEN** 成员被移除后重入，旧 UI 使用旧 epoch 执行移除/禁言，或非 owner 尝试管理成员
- **THEN** 后端返回对应稳定 4xx，UI 不把失败显示为成功，不用旧 epoch 覆盖新关系，并按权限隐藏不可用动作

#### Scenario: direct 不可变
- **WHEN** 用户在 direct 房间尝试成员变更或看到 owner 专属动作
- **THEN** 界面不提供可执行的非法成员动作，后端仍独立拒绝绕过 UI 的请求

### Requirement: 正式实体单一 TanStack Query 缓存与版本合并

房间摘要、消息、成员和用户资料等正式实体 MUST 只保存在一份 TanStack QueryClient 缓存中；Zustand MUST 只保存草稿、待发展示、选中房间、弹窗、连接展示等本地交互状态，不得建立第二份正式消息/房间/成员 store，也不得把 IndexedDB pending 当成服务器消息。Query 缓存 MUST 使用明确的房间/实体 query key，并在账号切换或会话结束时清除，避免跨账号展示或回写。

消息合并 MUST 以真实 id 和版本为准：同 id 的较高 version SHALL 覆盖较低 version；较低 version 的历史 REST/迟到响应 MUST NOT 覆盖已由 WS 或其他响应合并的较高 version；同一 version 的重复 MUST 幂等；撤回 tombstone 必须保留其真实 id/room_seq/version 与无正文事实；ACK 的最小字段 MUST NOT 被合成为含正文的新消息。房间摘要合并 MUST 以当前 active membership 的 `membership_epoch`/`acl_version` 为准：旧 epoch 摘要不得复活已经移除的关系或覆盖重入后的新 epoch；旧 epoch 的最近消息/未读不得覆盖新关系；成员、已读位置和摘要的合并规则 MUST 可被纯函数测试。单个目录页未出现某房间 MUST NOT 直接删除本地房间；目录/房间控制事件和完整收敛规则按 S5 合同处理。

WS 事件 MAY 直接合并消息/可展示摘要，但 MUST NOT 用事件里的 version/change_cursor 代替 after_change 扫描去推进 mutation cursor 或把未扫描区间标为已对齐；正常 WS 合并不得触发逐条后台 HTTP sync。聊天 Query/Mutation MUST 关闭默认自动重试、窗口焦点/重连自动 refetch 和可能覆盖恢复任务的自动失效，恢复由显式同步/重连流程负责。

#### Scenario: 迟到历史不覆盖新 WS 版本
- **WHEN** 页面先收到版本 2 的撤回/更新 WS 事件，随后较慢的历史 REST 返回同一消息的版本 1
- **THEN** 缓存保留版本 2 tombstone，历史响应不会把正文或旧状态写回；版本 1 的重复也不会产生第二实体

#### Scenario: 旧 epoch 摘要与房间移除
- **WHEN** 用户被移除后以更高 epoch 重入，或先前摘要/控制的旧 epoch 延迟到达
- **THEN** 旧 epoch 的成员/角色/最近消息/未读不会覆盖新 epoch；旧移除不清除新关系，也不把已移除房间凭旧摘要复活

#### Scenario: 目录单页缺席
- **WHEN** 一个目录分页没有包含某房间
- **THEN** 客户端不据此删除该房间；只有明确控制/完整收敛与 epoch 规则才改变关系，迟到页不破坏已合并的新状态

#### Scenario: ACK 不制造新版消息
- **WHEN** HTTP 发送返回最小 ACK（message_id/room_id/room_seq/client_msg_id/created_at，无正文）
- **THEN** 该 ACK 只更新原 pending 的确认状态并进行 ID 对账；正式消息正文 MUST 继续来自 WS/history/after_change 的真实实体，不从 ACK 伪造

### Requirement: 待发持久化、ACK、未知结果与账号隔离

用户在 composer 确认发送后，客户端 MUST 先生成安全 `client_msg_id` 并将 pending 记录以当前账号、房间和 `client_msg_id` 为身份写入 IndexedDB，再发起至多一次 HTTP 发送；写入失败 MUST 明确提示且不得发送网络请求。Pending MUST 保存原始内容、房间、账号、状态和必要的真实 ACK 字段；刷新后同一账号/房间/键 MUST 恢复同一 pending，不得更换 ID。显式退出或切换账号 MUST 停止旧请求/回调并阻止旧 generation 写回，其他账号 MUST NOT 展示或发送该账号的 pending；退出后的 pending 清除/保留规则按冻结合同执行且不能造成跨账号泄露。

HTTP 成功 ACK MUST 只确认原 pending，MUST NOT 覆盖已合并的新版正式消息；正式消息出现（WS 或历史/after_change）且与 pending 的 `client_msg_id` 对上时，客户端 MUST 清理该 pending 并用真实实体展示。网络超时/传输失败/无法判定服务是否提交 MUST 显示为结果未知/待确认，不得假定未提交；用户可显式重试且 MUST 复用原 `client_msg_id` 与内容，服务端幂等返回原最小 ACK。4xx 权限/冲突/无效请求 MUST 显示失败并禁止自动重发；401 MUST 走真实会话刷新/登录失效处理，而不是伪装 pending 成功。不得默认堆叠多层 HTTP/WS 自动重发、后台重试或新建 pending 身份。

接收会话的 sync/目录 reset、房间移除或成员变化 MUST NOT 误删该账号 IndexedDB 中尚未确认的 pending；pending 仅可由真实正式消息对账、显式本地清理或冻结的退出清理规则移除。账号/会话切换 MUST 递增本地 generation 并使旧异步回调失效，防止旧账号请求完成后写入新账号缓存/待发。

#### Scenario: 先持久化后发送
- **WHEN** 用户发送文本且 IndexedDB 可用
- **THEN** UI 在网络上发送前已写入账号/房间/client_msg_id 对应的 pending；网络请求最多一次，UI 显示 pending 而非伪造已确认实体

#### Scenario: 刷新恢复同一 pending
- **WHEN** 发送后、正式消息尚未合并前 reload renderer，且账号会话仍有效
- **THEN** 同一 pending 从 IndexedDB 恢复并保持原 ID；未完成结果以真实 unknown/待确认展示，不自动换 ID 重发

#### Scenario: 未知后显式重试
- **WHEN** 发送响应丢失或网络失败，随后用户显式重试
- **THEN** 重试使用原 client_msg_id/内容；若服务端已提交，返回原 ACK/实体而非第二条消息，UI 只保留一条正式结果

#### Scenario: 存储失败与权限失败
- **WHEN** IndexedDB 写入失败，或发送返回 403/409 等明确 4xx
- **THEN** 写入失败不发出网络请求；权限/冲突失败明确展示、不回退为成功、不自动重试，保留用户可理解的本地动作

#### Scenario: 跨账号隔离与 reset
- **WHEN** A 退出后 B 登录，或 A 的 sync 收到 reset/房间被移除
- **THEN** B 不显示/发送 A 的 pending；旧 A 回调不能修改 B 的缓存；reset/移除不删除 A 未确认的本地待发

### Requirement: Electron Main 受控 HTTP/WS 边界与 token 保密

Access/refresh token 和一次性 WS 票据 MUST 只保存在 Electron Main 进程内存中；renderer MUST NOT 通过任何 API、事件、日志、localStorage 或 IndexedDB 获得长期 token/原始 refresh token。Renderer MUST 继续使用既有严格 CSP、sandbox、contextIsolation、nodeIntegration=false、导航/新窗/权限拒绝；S6 不得以放宽 `connect-src`、禁用 webSecurity 或暴露原始 `ipcRenderer` 来换取聊天功能。HTTP 与 WebSocket 的实际网络连接 MUST 由 Main 进程执行；renderer 通过窄 IPC 获得经校验的 API 结果和实时帧/状态。

Main 的聊天 HTTP 桥 MUST 只接受固定的外部 API 路由、方法与查询白名单，拒绝任意 host/URL、`/internal` 路径、路径穿越、未知查询参数和越界请求/响应体；它 MUST 为受控路由注入当前 Bearer token，支持一次单飞会话刷新（并发 401 不重复轮换 refresh token），刷新失败时清除会话并向 renderer 发出过期事件；它 MUST 不把原始 token、refresh token、WS 票据或未验证的原始服务错误暴露给 renderer。身份服务/协作服务/实时服务不可用 MUST 返回结构化错误，不得返回固定成功或缓存伪造结果。WS 票据 MUST 由 Main 通过真实 Identity 接口获取并用于 Main 的 WebSocket 握手，Gateway 的 Origin/认证边界不得放宽；现有 S1 健康检查、窗口控制与认证 IPC 的行为不得退化。

IPC MUST 验证可信本窗口主 frame、调用方与参数数量/形状；Main MUST 在 renderer 主 frame 导航/刷新、退出、窗口关闭、会话撤销/过期时取消在途聊天请求、关闭实时连接并清理回调，不能用旧请求晚到的结果回写新账号。每个受控桥的响应/错误 MUST 使用冻结的结构化类型，失败保持失败。

#### Scenario: renderer 不能用长期 token 或直接外连
- **WHEN** renderer 尝试读取 token、读取原始 IPC、访问任意 URL/内部路由或打开非受控窗口
- **THEN** 安全边界拒绝该操作；打包 CSP/导航/第二窗口/权限检查保持，未放行任意网络源或 Node 能力

#### Scenario: 并发 401 只刷新一次
- **WHEN** 多个受控 HTTP 请求同时因 access token 过期收到 401
- **THEN** Main 只执行一次 refresh 单飞，成功后重试原请求一次；失败时清理会话并发出真实过期事件，不产生 refresh token 轮换竞争

#### Scenario: WS 票据不进入 renderer
- **WHEN** 用户登录后建立实时连接
- **THEN** Main 用真实 Identity 签发/消费一次性票据并在 Main 握手，renderer 只收到帧/状态；刷新、退出和主 frame reload 关闭连接并取消旧任务

### Requirement: 连接管理独立生命周期与账号 generation

实时连接 MUST 以认证账号/会话为生命周期，而不是以房间选择或 React 组件挂载为生命周期；用户切换房间 MUST NOT 重连、重签票据或重建会话。Renderer 的实时客户端/会话运行时 MUST 在 StrictMode 双挂载、组件重渲染和仅订阅变化时不创建第二个连接；退出、会话过期、账号切换、Main frame 刷新和窗口关闭 MUST 取消旧请求、timer、订阅并关闭旧 generation 的回调，旧连接事件 MUST 被 generation/connection 标识隔离。

主 frame 刷新后 Main MUST 关闭旧实时连接并取消聊天请求，保留会话 token（仍可按 `auth/me` 恢复认证），新 renderer 只建立一个新连接并执行首次/重连恢复；不得自动重连到已失效票据或泄露旧帧。连接失败/异常关闭时，客户端 MUST 按有界退避（1s 起、指数到 30s 上限、带抖动、单次握手有超时）重连，认证失败/4401/协议终止等不可恢复错误 MUST 停止自动重连并回真实登录/错误状态；不得形成热循环或无限重复连接。重连成功后 MUST 触发目录与已有房间的恢复，不把切房当重连理由，也不依赖逐条 WS 补拉。

#### Scenario: StrictMode 与切换房间
- **WHEN** React 19 StrictMode 挂载双调用，或用户在多个已加载房间之间切换
- **THEN** 实时会话只存在一个连接；切换房间不新建连接、不重签票据；旧房间的订阅/计时器不泄漏

#### Scenario: 断线后有限退避与恢复
- **WHEN** Gateway 短暂关闭后恢复，或网络连接中断
- **THEN** 客户端按冻结退避重连，成功后执行 `/v1/sync` 与受影响房间的 after_change 恢复；不把每小时/每条 WS 重连变成消息重发

#### Scenario: 不可恢复关闭与退出
- **WHEN** 服务返回会话撤销/认证终止或协议错误，或用户退出
- **THEN** 客户端停止自动重连并进入真实会话失效/错误状态；退出取消订阅、pending 请求、计时器并隔离旧 generation，不向新账号回写

### Requirement: S5 客户端同步与有界恢复

客户端 MUST 复用 S5 的 `/v1/sync` 与房间 history/after_change 合同，保持用户控制/目录进度与每个房间内容进度独立：控制/目录可用 opaque token 继续分页；房间内容使用 history baseline 或 after_change token；不得用历史响应、WS version、room_seq、last_read_seq 或目录摘要跳高已有 mutation cursor。首次/重连/缺口时 MUST 先建立 WS 观察并运行目录与必要房间初始化；对已加载房间和目录独立记录进度。S5 token MUST 视为 opaque，不在客户端解析/构造；token 只保存在当前认证会话的内存中，账号/会话变更后清除。

`/v1/sync` 的固定轮次、过滤空页推进、拒绝假空以及 `reset_required` 分域处理 MUST 按真实服务响应执行。目录页 MUST 按 key/epoch 合并，单页缺席不删除；房间 after_change MUST 固定上界、逐页合并、正确结束；空 items 但 `has_more`/扫描位置推进不得误判完成。请求/响应丢失 MUST 保留旧 token 重放，重复可接受但不跳未扫描区间。`reset_scope=sync` MUST 清目录/控制进度并重建目录；`reset_scope=room` MUST 丢弃该房间内容进度并重新读取 history baseline；任何 reset MUST NOT 删除未确认 pending，且不得把 reset 转成假空或成功。

校准 MUST 独立于正常 WS 事件：基础 30 秒、±20% 抖动、最大陈旧 90 秒；每轮最多 4 个 `limit=50` 的 `/v1/sync` 页、单会话最多 1 个同步请求在途、最多 2 个房间补拉并行；正常 WS 合并 MUST 产生 0 个逐条 HTTP sync。客户端帧/恢复缓冲 MUST 有界（最多 256 帧、1 MiB、30 秒），补拉并发与 page budget MUST 有界；超限 MUST 取消受影响恢复/tick、保留旧 token/旧进度、丢弃不完整缓冲，并在后续显式/独立校准中恢复，不得保留无界内存或用部分结果推进进度。失败/取消 MUST 保留可恢复进度，不制造成功完成。

#### Scenario: 目录与房间进度独立
- **WHEN** 目录已分页完成而某房间尚需 after_change，或房间已扫描而其目录摘要尚未完成
- **THEN** 两个进度互不覆盖；客户端分别继续对应 token，未完成轮次不通过另一类响应或 WS 事件跳步

#### Scenario: 过滤空页和响应丢失
- **WHEN** after_change 页因可见性/当前实体过滤为空，或客户端丢弃一页响应
- **THEN** 正常空页仍按真实扫描位置推进；丢失响应保留旧 token 重放，客户端只在真正合并完整页后推进，绝不跳过区间

#### Scenario: reset 分域
- **WHEN** `/v1/sync` 返回 `reset_required/reset_scope=sync`，或房间 after_change 返回 `reset_scope=room`
- **THEN** 分别重建目录或该房间 history baseline；UI 不显示假空，pending 保留，跨域的 cursor 不被误重置/复用

#### Scenario: 正常 WS 与校准
- **WHEN** 健康 WS 连续接收消息，另有静默漏尾部或连接恢复
- **THEN** 正常事件不触发逐条 sync；独立校准在 30s±20%/最大 90s 窗口内按预算发现并补拉；达到 page/frame 上限时取消本轮并保留旧进度

### Requirement: 聊天 UI 的虚拟列表、中文输入、无障碍与响应式

长历史 MUST 使用真实虚拟化列表并保持滚动锚点：加载更早消息时 MUST 保持当前视口消息位置，不把用户跳回顶部/底部；新消息只在用户位于底部时跟随，否则保持阅读位置并提供可访问的跳转控制。列表 MUST 对动态消息高度、撤回状态和 pending/ACK 状态稳定测量，房间切换 MUST 重置/清理旧列表的滚动与测量状态。

Composer MUST 支持中文 IME 组合输入：组合期间 Enter MUST NOT 发送；非组合 Enter 发送，Shift+Enter 换行；发送按钮/键盘必须可达。新建会话、成员管理、设置和错误/确认对话框 MUST 使用既有 shadcn Dialog/Button/Input/Label/Empty/Badge/Textarea 等官方组件语义，焦点进入/陷阱/关闭后归还触发元素；所有主要操作目标约 44px，focus ring 可见。界面 MUST 尊重 reduced motion，动态效果不得成为唯一反馈。

主界面 MUST 在真实 Electron 960×640、1280×800、1440×900 尺寸及 390px renderer 开发宽度下无整页横向溢出；窄模式 MUST 至少提供真实可用的单栏导航/返回路径，不把桌面最小窗口承诺伪装成移动端。所有可读文本（含 muted/disabled/placeholder/错误）对有效背景对比度 MUST ≥4.5:1；错误/状态变更 MUST 通过可访问名称/区域反馈，不得只靠颜色。UI 不显示伪造的逐成员已读回执、未来功能假按钮或不可用业务假成功。

#### Scenario: 长历史前插锚点
- **WHEN** 用户在较长的虚拟消息列表中向上滚动并加载更早历史
- **THEN** 先前视口消息保持在近似相同滚动位置，不因虚拟化测量/前插跳到未读位置；底部跟随仅在底部阅读状态生效

#### Scenario: 中文 IME 与键盘
- **WHEN** 用户在 composer 中以中文输入法组合文字并按 Enter，或使用 Shift+Enter
- **THEN** 组合期间不发送、不丢失组合文本；组合结束后 Enter 发送、Shift+Enter 换行；发送后焦点/滚动符合冻结交互

#### Scenario: 可访问性与窄视口
- **WHEN** 在三个桌面尺寸和 390px 渲染层宽度检查聊天、对话/成员弹窗和错误状态
- **THEN** 无整页横向溢出，主要目标约 44px、焦点清晰且可归还，对比度≥4.5:1，reduced-motion 生效，状态有可访问反馈

### Requirement: 真实 E2E、失败基线与证据

聊天验收 MUST 使用真实 Electron 应用连接真实 Identity/Collaboration/Realtime（真实 PostgreSQL/Redis/NATS），不得使用 mock 业务页面、假数据、内存消息替身或固定成功结果。E2E MUST 覆盖真实注册/登录→经精确用户名建房（至少 direct 与 group）→跨节点收发（两个真实 Gateway、两个用户/实例）→已读→撤回→成员/禁言→断线/重连→刷新恢复同一 pending→退出；至少验证长历史前插/底部跟随、中文 IME、390px 响应式、焦点归还与账号隔离。需要模拟纯客户端协议/持久化失败时 MAY 在浏览器边界注入故障，但不得替代真实服务/数据库/事件链的验证，且测试注入 MUST 明确标记、不可被误读为产品行为。

客户端 HTTP/WS 合并、pending 状态、目录/房间进度、epoch/ACL、reset 和连接策略 MUST 有可执行的纯状态测试与**故意错误预期**的失败基线（至少覆盖重复/迟到 REST/tombstone、ACK 误覆盖/未知结果、账号切换、缓冲溢出、存储失败和无权限 noRetry），失败基线不得被测试脚本当作通过；真实 E2E 必须以真实入口验证待发刷新恢复、同 ID 未知确认/幂等、权限错误和重入 epoch。S1 窗口/导航/CSP/IPC/健康/打包回归、S2 auth 真实刷新/撤销/退出回归 MUST 在 S6 新 UI 下继续执行并通过，安全断言不得削弱。

证据 MUST 绑定最终 revision、环境/依赖版本、具体命令与真实输出，包含真实桌面/后端服务健康/打包入口/截图、真实并发与恢复观察；实现/环境变更后旧证据失效。P1 结论由后续 S7 独立验收给出，S6 自测不得宣称整链生产可发布。

#### Scenario: 真实跨节点双用户闭环
- **WHEN** 两个真实 Electron 实例分别连接两个真实 Gateway，注册真实用户并建房后在同一房间收发
- **THEN** 双方通过真实身份、房间、消息、Outbox/JetStream/Router/Gateway 收到实时结果；跨节点不依赖 renderer 直连或测试替身

#### Scenario: 刷新与故障窗口
- **WHEN** 发送处于未知/待确认时刷新 renderer，或断开/重启 Gateway 后恢复
- **THEN** pending 以同账号/同房间/同 client_msg_id 恢复，恢复后按真实 ACK/正式消息对账；重连执行目录/房间恢复，不丢失已提交事实，也不重新生成消息身份

#### Scenario: 失败基线与真实故障不可混用
- **WHEN** 运行故意错误预期的失败基线或客户端边界故障注入
- **THEN** 基线按约定失败并不计入通过；真实 E2E 仍必须在真实后端上验证，任何仅由注入得到的 UI 结果不得冒充真实依赖成功

#### Scenario: S1/S2 边界回归
- **WHEN** S6 改动完成后运行 S1 Electron 安全/打包与 S2 auth 回归
- **THEN** 窗口/导航/第二窗口/权限/CSP/IPC 可信 frame、token 不进 renderer、真实刷新/撤销/退出均保持通过；新聊天能力不以削弱安全选项换取
