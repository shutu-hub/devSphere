# Spec Delta

## Purpose

定义 Electron/React 中个人表情收藏 M1 的用户可观察行为：输入区表情入口、本地 Unicode emoji、来自同步 v4 的“我的表情”、从 sticker 消息保存与上传自己的图片、从收藏发送、仅本地的按账号最近使用，以及受控 Files/Main 读取与真实失败状态。renderer 不持有 token/grant/任意 URL，UI 不创建第二份收藏权威集合或假数据。

## ADDED Requirements

### Requirement: 输入区表情入口、本地 Unicode 数据与不存在的功能入口
composer SHALL 提供可键盘访问的表情入口，在同一 Popover/面板中提供“我的表情”“最近使用”、内置 Unicode emoji（分类/中文搜索）与“添加表情”；Unicode emoji 数据 SHALL 随应用静态提供，不运行时请求 CDN/远端服务/后端。首次打开入口 SHALL NOT 自动发送消息、插入未选择内容或请求不存在的数据。UI SHALL NOT 显示不存在的 pack/多 pack/商店/命名 custom emoji/shortcode/iframe/外部 GIF 搜索/reaction 入口或空 tab；仅内置 Unicode、服务端个人收藏和本地最近使用。表情入口/按钮 SHALL 有可访问名称、键盘可达且不触发表单隐式发送。

#### Scenario: 打开表情入口
- **WHEN** 用户用键盘或指针打开 composer 表情入口
- **THEN** 面板可访问地展示 Unicode emoji、我的表情、最近使用和添加表情；静态 emoji 数据无需后端/网络即可加载；不出现 pack/商店/shortcode/iframe/GIF 搜索入口，不自动发送消息

#### Scenario: Unicode 选择与插入
- **WHEN** 用户搜索/选择内置 Unicode emoji
- **THEN** 该 emoji 按既有文本输入语义插入 composer（不新增消息类型/后端请求），可按既有发送流程作为 `text/plain` 发送；IME/焦点/键盘行为不破坏

### Requirement: “我的表情”以 `/sync` v4 完整页段为唯一权威集合
“我的表情” SHALL 只从当前账号的 `/v1/sync` v4 `sticker_favorites` 页段读取；SHALL NOT 建立第二 HTTP 列表、Zustand/Query 第二权威集合或本地假收藏。仅当该页段在完整轮次中完成（`has_more=false`）后才能把结果作为当前收藏集合原子替换；加载中、错误、取消、非法页或 reset 后未完成时 SHALL 显示真实加载/错误/旧完整集合边界，不得把未完成页当空或把局部项当完整集合。已取消收藏通过完整集合缺失消失；写成功后 SHALL 等待新完整收藏页段确认后才显示为已收藏/可发送，写响应仅作即时反馈。移除收藏 SHALL 经用户确认的危险操作 Dialog，并在确认后显示真实进行中/失败/同步状态。列表加载、空（真实无收藏）、错误、权限拒绝、文件不可用 SHALL 可区分且带可访问文本；不伪造缩略图/文件元数据。

#### Scenario: 完整同步后展示真实收藏
- **WHEN** 当前账号完成 v4 收藏页段 `has_more=false` 的完整轮次
- **THEN** “我的表情”按服务端集合原子展示，缩略图/可用性经 Main/Files 按当前账号会话读取；每项显示真实 loading/不可用状态；不显示墓碑、`favorite_version`、文件名/MIME/URL 或假收藏

#### Scenario: 写成功但同步未确认
- **WHEN** 用户添加或移除收藏的写请求成功，但新的完整 `sticker_favorites` 页尚未到达
- **THEN** 界面显示进行中/待确认，不把写响应直接当作权威全集，不在“我的表情”中假显示/假删除；完整页确认后才更新；失败保留旧完整集合并显示真实错误，409 触发同步刷新而非自动重试旧动作

#### Scenario: 加载/空/错误/权限/文件不可用
- **WHEN** 收藏页段加载中、用户确实无收藏、同步失败、权限被撤销、或某个文件不可用
- **THEN** 分别显示真实可访问的加载、空、错误、不可用状态与适当重试/刷新；未完成同步不显示空成功；不从本地最近/缓存推测服务端收藏；不把没有条目误报为已取消

### Requirement: 从 sticker 消息保存与上传自己的图片成为收藏
已确认且未撤回的 `sticker` 消息 SHALL 在消息操作中提供“添加到我的表情”；SHALL NOT 对普通 `image`/`file`/`text/plain` 消息提供该入口。保存请求 SHALL 发送当前消息的 `file_id` 与 `source_message_id`，按钮在请求中禁用并显示进行中；只有完整 v4 收藏页确认后才显示“已收藏/新收藏”。上传自己的图片 SHALL 经 Main 原生选择单文件、Files 上传 `purpose='sticker'`、ready 后再调用收藏 API（不带来源），该流程 SHALL NOT 自动发送消息；上传成功、收藏 API 成功、v4 同步确认 SHALL 是可视化的不同状态，上传成功但收藏/同步失败不得显示为已收藏。普通 `image` 消息文件、错误 purpose、非安全位图、超限/离线/权限失败 SHALL 被真实拒绝；上传失败/取消/返回未知时不得假 ready、不得自动重试或复用旧文件 ID，用户明确重试时由 Main 生成新上传 ID/文件 ID（沿用 Files 不续传规则）。已收藏项从来源消息撤回/离开房间/群解散后仍须按服务端收藏集合可读；本次请求的待确认/失败不能删除旧收藏。

#### Scenario: 从收到的 sticker 消息保存
- **WHEN** 用户在可见、未撤回的 sticker 消息菜单点击“添加到我的表情”
- **THEN** 客户端带 `source_message_id`+`file_id` 请求；显示真实进行中；成功后等待完整 v4 收藏页确认才在“我的表情”显示；失败显示稳定错误、不假收藏；来源之后撤回/离群不撤销已确认收藏

#### Scenario: 上传自己的图片
- **WHEN** 用户通过“添加表情”选择自己的安全位图并上传
- **THEN** Main 以 `purpose='sticker'` 上传并在 Files ready 后才调用收藏 API；上传与收藏/同步状态分开显示；不创建/发送消息；失败/取消不显示假收藏，重试得到新文件 ID 而非续传或沿用旧 ID

#### Scenario: 普通 image 消息与无效上传
- **WHEN** 普通 image/file/text 消息被检查，或上传文件为普通 message purpose、活动内容/非安全位图/超限/离线/取消，或用户尝试从 image 消息菜单收藏
- **THEN** 不出现可用的“添加到我的表情”动作或请求返回稳定拒绝；UI 不把图片消息自动转成贴纸/收藏，不显示假 ready/假收藏，不自动重试未知结果

### Requirement: 从收藏发送与按账号本地最近使用
用户 SHALL 能从“我的表情”完整集合中的项或本地最近使用中的图片表情发送 `sticker` 消息；发送使用既有消息 API 与规范 `{"file_id":"..."}`，不复制文件元数据，不把图片表情偷偷转成 `image`/`file` 或 `text/plain`。最近使用 SHALL 仅保存在当前账号隔离的 IndexedDB 本地数据中：Unicode emoji 记录选中/插入值，图片表情记录 `file_id`；去重、最新在前、约 27 条上限、不同步、无服务端最近表/接口；不保存文件元数据、字节、对象 URL 或本机路径。退出/切换账号 SHALL 清空/停止当前内存任务与文件句柄并只显示当前账号本地记录，不跨账号泄漏；当前账号的最近记录可留在本地但仅按该账号键读取。最近项不再为活跃收藏/owner/文件不可用时，服务端拒绝发送时 SHALL 显示真实错误，不伪造成功；用户可显式移除失效最近项，UI 不保留假缩略图。

#### Scenario: 从收藏发送
- **WHEN** 用户从完整收藏集合选择图片表情发送
- **THEN** 消息走既有 `sticker` 发送路径与幂等/ACK/失败语义，content 只含 `file_id`；成功/失败以服务端为准；不从最近/缓存构造第二文件或元数据

#### Scenario: 最近使用只在本机且按账号隔离
- **WHEN** 用户插入 emoji、发送图片表情、重启应用或切换账号
- **THEN** 本账号最近记录按约 27 条/去重/最新在前本地保存，不产生服务端请求/同步/WS 帧；切换账号不显示另一账号记录或临时句柄；最近不含文件字节/元数据/路径

#### Scenario: 最近中的失效项与发送错误
- **WHEN** 最近使用的图片表情文件已不可用、收藏已取消且用户不是 owner，或服务端权限/依赖拒绝
- **THEN** 界面显示真实不可用/错误状态，发送被拒绝；不自动回退为 image/file、不伪造缩略图/成功，用户可显式移除该最近项

### Requirement: Main/Preload 持有授权与受控文件通道
Electron Main SHALL 独占 access/refresh token、Files endpoint、file grant、bucket/对象 key/本机路径与文件字节；renderer SHALL 只通过窄预加载 `window.syncwave.files` 发起受限文件操作。本变更 SHALL 扩展现有 Files 通道支持 `context.kind='sticker_favorite'` 的每次操作授权读取与“我的表情”缩略图/元数据/预览，以及 `purpose='sticker'` 上传递交收藏流程；Main SHALL 每次具体操作按当前账号会话向 `/v1/file-grants` 请求 grant，按 `im-files` 契约只把 grant 放入受控请求头/请求体，不放入 URL/query，不缓存跨操作，不把 token/grant/对象 URL/key/本机路径/原始 Files 错误交给 renderer。收藏添加/取消 SHALL 经既有受控 Main 用户会话 JSON 路由调用（renderer 不持 Bearer token）；Main 的 renderer JSON 路由白名单 SHALL 只新增固定 `POST /v1/stickers/favorites` 与 `DELETE /v1/stickers/favorites/{file_id}`，严格校验方法/路径/body/query/长度，SHALL NOT 新增 GET 收藏列表或把 `/v1/file-grants`、`/v1/files*`、`/internal/*`、MinIO 或任意本地路径加入 renderer 可调用白名单。Main SHALL 验证可信 frame、当前账号会话、合法上下文/操作参数；拒绝未知方法、任意 URL/headers/路径、跨账号句柄、越权 uploadId/file 句柄。CSP SHALL 只按 im-files 已批准使用 `blob:` 安全位图预览，不新增外部源/放宽 `connect-src`/脚本或导航策略；sticker 仅安全位图可预览，普通文件不自动 inline/打开。认证/会话/账号生命周期 SHALL 取消未完成收藏/文件任务并清理内存/Blob URL；token refresh 不取消同账号任务。

#### Scenario: renderer 不接触授权与对象位置
- **WHEN** 检查 renderer 状态、DOM、日志、IPC/IPC 白名单与主进程响应
- **THEN** 不存在 access/refresh token、file grant、Files endpoint、对象 URL/key、MinIO 地址或本机路径；renderer 不能直接调用 `/v1/file-grants`、Files API/MinIO，也不能提交任意 URL/headers/路径

#### Scenario: 收藏缩略图/预览/上传的受控通道
- **WHEN** 用户打开我的表情、预览 sticker、上传自己的图片或从消息保存
- **THEN** Main 按当前账号会话为具体操作获取 `sticker_favorite` 或对应 Files 上下文 grant 并读取/上传；只把受控安全位图字节/真实 FileView 所需字段交给 renderer；grant 不入 URL/renderer/日志；CSP 只用已批准 blob 图片；不可用/过期/会话撤销时返回稳定 FileError 并取消任务

#### Scenario: 账号切换、会话撤销与安全回归
- **WHEN** 用户退出登录/切换账号/会话被撤销，或攻击性 renderer 发送未知 files 方法/任意路径/伪造句柄
- **THEN** 未完成任务与旧账号句柄/内存图/Blob URL 被取消/清理，新账号不复用；未知/越权请求被 Main 拒绝且无网络/文件副作用；真实打包 Electron 保持 sandbox/contextIsolation/webSecurity，不用 `--no-sandbox` 或开发模式替代

#### Scenario: 收藏写请求的 Main 路由白名单
- **WHEN** renderer 通过既有受控 Main 用户会话 JSON 路由提交收藏添加/取消，或尝试读取收藏列表/调用 file-grants/Files/internal/任意 URL
- **THEN** 仅固定 `POST /v1/stickers/favorites` 与 `DELETE /v1/stickers/favorites/{file_id}` 获得窄转发和严格参数校验，Bearer token 始终只在 Main；GET 收藏列表与 file-grants/Files/internal/任意 URL 被拒绝且无网络副作用；不产生第二列表接口

### Requirement: 真实 UI 状态、无障碍与合同增补
表情相关 Surface SHALL 覆盖真实加载、空、错误、权限拒绝、版本冲突、离线/上传失败与文件不可用状态；错误以稳定可读文本或可访问名称表达，不能只靠颜色/图标；破坏性移除需 Dialog 确认；上传/收藏/同步/发送操作不得先填假收藏、假缩略图、假成功、假空态或技术阶段说明。UI SHALL 使用既有 shadcn/ui、Tailwind 语义主题、TanStack Query 与 Zustand 的本地交互最小用法，不引入新 UI/缓存/网络框架；可沿用 im-files 已登记组件，新增组件须按官方 registry/合同登记。可读文字与有效背景对比度 ≥4.5:1、主要操作约 44px、键盘可达/焦点可见且 Dialog 关闭归还焦点、支持 IME/reduced-motion；桌面窗口与 390px renderer 路径无整页横向溢出。Web owner SHALL 在实现前增补 `desktop-ui-design-contract.md` 与聊天/表情相关 UI 合同，记录新 Surface、Files Context/IPC、CSP、错误/状态、无障碍和测试；未增补前不得进入 Apply。收藏变化 SHALL NOT 依赖新的收藏 WS 帧或通知；无收藏通知入口，WS 保持 v3。

#### Scenario: 真实状态与失败恢复
- **WHEN** 网络/同步/Files 失败、无权限、409 版本冲突、离线或上传失败时使用表情/收藏
- **THEN** UI 显示对应真实错误/不可用状态和可用的重试/刷新路径，保留服务端已确认的旧集合，不显示假收藏/假缩略图/成功；409 后同步重读，不自动重发旧动作

#### Scenario: 键盘、辅助技术与响应式
- **WHEN** 用户仅用键盘/辅助技术打开表情入口、搜索 emoji、添加/移除/发送收藏、关闭 Dialog，或在 390px/reduced-motion 下使用
- **THEN** 所有主要操作可达、焦点顺序合理、关闭后焦点归还、状态有可访问名称；无整页横向溢出，状态不因仅颜色/动画差异丢失；不引入新 UI 框架

#### Scenario: UI 合同与范围一致
- **WHEN** Web owner 增补并实现 UI 合同后复核
- **THEN** 合同中的表情 Surface、Files grant/Main/CSP、错误/加载/空/权限/离线状态与实现/规格一致；不出现 pack/shortcode/商店/iframe/GIF 搜索/reaction/收藏通知入口或假数据；未完成 UI 合同时本变更保持 blocked
