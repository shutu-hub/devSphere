# Spec Delta

## Purpose

定义 Electron Main/Preload 与 React renderer 的安全文件边界，以及文件/图片/表情消息上传、呈现、预览/下载和群头像显示/编辑的用户可观察行为。renderer 不接触 token、file grant 或任意 URL/路径，所有真实状态来自 Files/Collaboration/Identity；本能力不提供“我的表情”收藏页或收藏同步。

## ADDED Requirements

### Requirement: Main 持有文件授权与受控字节边界
Electron Main SHALL 独占 access/refresh token、file grant、Files endpoint、bucket、对象 key 与本机文件路径；renderer SHALL 只通过窄预加载命名空间 `window.syncwave.files` 发起受限的文件操作，不能直接调用 Collaboration `POST /v1/file-grants`、Files endpoint、MinIO 或读任意本地路径。Main SHALL 为每次具体操作按当前用户会话重新取得 grant（上传 owner 的未绑定上传预览除外，且只能对当前会话成功上传且未绑定的文件使用 owner-unbound 路径）；内容/缩略图/单文件读取只把 grant 放在 `X-Syncwave-File-Grant` 请求头，批量元数据只在受控 JSON 请求体中逐项放 grant，二者都不得放进 URL/query。Main SHALL NOT 把 grant、token、对象 URL、对象 key、本机路径、原始 Files 错误或任意响应头交给 renderer，不得把文件字节作为 JSON 字符串传递。Main 的 IPC 参数/返回 SHALL 有界且验证可信 frame、当前账号会话与合法上下文；未知方法、任意 URL/headers/method/body、越权 uploadId/operationId 与跨账号句柄 SHALL 被拒绝。文件路由不得加入 renderer 可调用的聊天 HTTP 白名单。每次操作按需获取授权，不跨操作缓存；在尚未交付字节时遇到 `file_grant_expired` 可在同一账号会话重取一次 grant，未知/已部分传输失败不得自动重放；身份会话过期或账号切换 SHALL 取消未完成任务，token refresh 本身不应取消文件操作。

#### Scenario: renderer 不接触授权和对象位置
- **WHEN** 检查 renderer 可访问的 app 状态、DOM、日志、IPC 与白名单
- **THEN** 不存在 access/refresh token、file grant、Files endpoint、对象 URL/key 或本机文件路径；renderer 无法直接请求 Files/MinIO，无法调用 `/v1/file-grants`

#### Scenario: 窄 IPC 拒绝任意操作
- **WHEN** 被篡改的 renderer 发送未知 files 方法、任意 URL/path/header、伪造 uploadId/operationId 或不受信 frame 的请求
- **THEN** Main 拒绝并返回稳定错误，不发出网络或文件系统副作用，不泄露内部信息

#### Scenario: 过期 grant 单次重取与部分传输不重放
- **WHEN** Files 在尚未交付字节时返回 `401 file_grant_expired`，或传输中途失败
- **THEN** 前者同一账号会话最多重取一次新 grant 再尝试；后者不自动重放已发字节，显示真实失败，允许用户以明确操作重新上传或按原消息幂等键重试发送

#### Scenario: 账号切换与会话撤销
- **WHEN** 用户登出/切换账号，或 Identity 会话被撤销
- **THEN** 所有未完成文件操作被取消，旧上传句柄/grant 不被新账号使用；不显示旧账号的文件内容或成功状态

### Requirement: 上传选择、进度、取消与重试
Main SHALL 仅通过原生文件选择器让用户选择单文件并读取本地大小/名称；上传 targets SHALL 覆盖 `image`、`file`、`sticker` 与本变更的群头像 `room_avatar`，每个 target SHALL 由 Main 映射到 Files 上传 purpose（`message`、`sticker` 或 `room_avatar`）且只能由服务端决定最终文件类型。上传 SHALL 是单请求流式代理并携带已知 `Content-Length`，不预签名、不分片/续传、不自动重放，不将字节写入消息 JSON 或 renderer 持久缓存。UI SHALL 在 Files 完成校验/存储并返回 ready `FileView` 前保持上传中，不显示假 ready；失败/取消后再次上传 SHALL 创建新 uploadId 并得到新文件 ID。上传进度/取消/错误/超时应真实，取消与账号/房间切换必须停止请求并清空本地临时状态；发送结果未知的普通重试仍遵循消息幂等（同 client_msg_id/content/file_id），不得通过新建文件 ID 绕开幂等。一次只允许一个未完成附件输入，界面不包含 caption 输入或伪造“已上传”状态；把文件作为消息发送时的 content_type 只表示 image/file/sticker 显示语义。

#### Scenario: 选择并上传图片或文件
- **WHEN** 用户在输入区选择“图片”或“文件”，原生选择器返回合法单文件
- **THEN** Main 以对应 target 上传并显示真实进度；Files 返回 201 ready 后 renderer 才能提交图片/文件消息，未完成前不能发送占位文件消息

#### Scenario: 取消上传
- **WHEN** 用户在上传中取消、切换房间/账号或关闭窗口
- **THEN** Main 中止当前请求并清理临时状态，不生成可用的已上传附件或自动重试；renderer 回到真实未选择状态

#### Scenario: 上传失败与重试
- **WHEN** 上传因网络、MinIO、Files、类型/大小校验失败或请求被取消
- **THEN** 界面显示稳定本地错误，不自动重试或复用旧文件 ID；用户明确重试同一本地文件时产生新的 uploadId 与新文件 ID

#### Scenario: 发送结果未知的重试
- **WHEN** 用户发送含已 ready 文件的消息后连接中断/ACK 丢失
- **THEN** 重试沿用 P1 的同一 client_msg_id 与原 content/file_id 幂等身份，不新建文件 ID、不重复显示已确认消息

#### Scenario: 发送消息前尚未上传完成
- **WHEN** 附件仍在上传、校验或失败状态
- **THEN** 发送动作被禁用或有明确阻止原因，不把本地/临时状态伪装成服务端 file_id 或已发送消息

### Requirement: 文件/图片/表情消息呈现与访问
renderer SHALL 只把经过严格解析的 `text/plain`/`image`/`file`/`sticker` 消息渲染为对应语义；文件类消息只读取 `file_id`，文件名/大小/类型/宽高/缩略图必须经 Main 从 Files 获取，不得把 content JSON 当文本/HTML，也不得从消息/同步/WS 中推断或填入元数据。读取顺序 SHALL 先判撤回：已撤回消息不显示原文件、不发起新的文件读取；加载中、文件不可用（权限撤销/GC/删除/已撤回）、未知/畸形内容与内容校验失败 SHALL 显示安全的加载/不可用/占位状态，不能显示假图片、错误元数据或破坏性重试循环。图片消息只有 Files 确认的安全位图可在 renderer 中内联显示；文件消息不得因本地内容看起来是图片就自动变成图片消息；sticker 仅显示为安全位图。用户可通过明确的预览 Dialog 查看原图/元数据，通过明确操作请求 Main 打开系统保存对话框并保存原文件；不得自动打开、外部 navigate、下载到任意路径、自动转换为可执行内容或后台无用户手势请求原文件。读取元数据应按批合并（单批至多 50 项、不产生 N+1 请求）；渲染器不持有授权，图片读取只获得经 Main 校验的受控字节。消息 pending/草稿不记住权威文件元数据；对无法读取/已删除文件的重试不循环请求。

#### Scenario: 图片消息
- **WHEN** renderer 收到未撤回的 image 消息并验证 content 仅含合法 file_id
- **THEN** 经 Main 取元数据和安全位图/缩略图后以图片呈现；不把 content JSON 直接输出，不在消息中填入服务端元数据，也不因无授权/不可用显示假图

#### Scenario: 文件消息
- **WHEN** renderer 收到 file 消息（即使该文件实际是图片或不可检测类型）
- **THEN** 以文件卡片（经 Files 元数据的名称/大小等）呈现并提供明确的保存操作；不自动按图片显示，不直接访问 URL，不把内容内联为 HTML/SVG

#### Scenario: 表情消息
- **WHEN** renderer 收到未撤回的 sticker 消息且 Files 确认文件为安全位图
- **THEN** 显示安全图片表情；本变更不显示“添加到我的表情/保存收藏”入口，不创建收藏状态

#### Scenario: 撤回、权限撤销与文件不可用
- **WHEN** 消息随后被撤回/用户失去读取资格/文件已被 GC，或页面加载既有文件消息时读取失败
- **THEN** 先判撤回并停止显示/读取原文件；不可用状态使用安全占位和文本原因，不解析 content 成 HTML，不循环重试或显示失败前的图片缓存

#### Scenario: 未知和畸形消息内容
- **WHEN** 服务端/历史中出现未知 content_type 或非法文件 JSON
- **THEN** 显示安全占位且不执行/渲染内容 HTML 或任意 URL；不因此请求 Files 读取任意 file_id

#### Scenario: 保存与预览需明确用户操作
- **WHEN** 用户点击文件卡片的保存/预览动作
- **THEN** Main 在用户手势后通过系统对话框保存或读取原文件，不自动打开外部程序、不自动导航、不把任意路径/URL 交给 renderer

### Requirement: 自有图片作为 sticker 发送且不实现收藏 UI
本变更 SHALL 允许用户将自己的合法图片通过 `sticker` target 上传（Files purpose=`sticker`，Files 验证安全位图且发送者为上传 owner），ready 后发送一条 `sticker` 消息；该路径是用户可观察的“上传自己的图片成为表情”行为，不是收藏关系。renderer SHALL NOT 在本变更显示“我的表情”收藏页、添加/移除收藏、保存收到的表情/最近使用入口，也不得用本地假收藏数据满足界面；收到 sticker 消息的显示仍可用。后续 `im-stickers` 的收藏关系/收藏 UI 与 `/sync` v4 未交付前，界面不得出现声称已保存或跨端同步的表情。

#### Scenario: 用自己的图片发送 sticker
- **WHEN** 用户选择自己的合法安全位图作为 sticker、上传成功且当前会话允许发送
- **THEN** renderer 以 Files purpose=sticker 的文件和 content_type=sticker 发送消息，成功后显示该 sticker；不写入任何收藏列表

#### Scenario: 非安全图片作为 sticker
- **WHEN** 用户选择的图片不能通过 Files 安全位图校验/大小限制
- **THEN** 上传被真实拒绝并显示稳定错误，不发送 sticker 消息，不使用本地预览伪造成功

#### Scenario: 收藏入口未交付
- **WHEN** 用户在消息、贴纸或输入区寻找“我的表情/添加到表情/最近使用”
- **THEN** 本变更没有这些界面或假数据；收到的 sticker 可显示但不可通过本变更保存为跨端收藏

### Requirement: 群头像界面
群聊列表项、聊天顶部/群信息 SHALL 使用真实 RoomSummary/RoomDetail 的 `avatar_file_id` 显示群头像；头像为空、不可读或无权限时 SHALL 显示确定性文本/主题占位，不显示假 URL/远程图片。群头像在 group info 中 SHALL 对 owner/admin 提供设置、替换与移除操作：经 Main 原生选择器选择自己的图片，以 Files purpose=`room_avatar` 上传，ready 后调用群资料 `PATCH /v1/rooms/{id}` 携带 `avatar_file_id` 与 `expected_profile_version`；成功以真实响应与 `profile_version` 更新，冲突/权限/文件/网络失败显示真实错误并刷新相应资料，不自动用旧版本重试。普通成员只读，direct 房间或 disbanded 群不提供编辑；上传中/失败/取消状态不显示假头像。其他设备经 `/v1/sync`/详情更新时按 profile_version 收敛并撤销旧图片读取；上传 owner 绑定后仍经 Files grant 读取。群头像 UI SHALL 使用既有 shadcn/Tailwind 主题与组件、支持键盘、焦点归还、约 44px 目标、可读文本对比度与 reduced-motion，并在 390px 与桌面窗口下不产生整页横向溢出。

#### Scenario: owner 设置群头像
- **WHEN** owner 在群信息选择自己的合法安全图片并上传成功
- **THEN** renderer 提交带 expected_profile_version 的群头像更新，成功后列表/顶部/群信息以真实 file_id 经 Files 读取显示新头像；失败不显示本地假成功

#### Scenario: 普通成员只读与版本冲突
- **WHEN** 普通成员打开群信息，或 owner/admin 使用过期 expected_profile_version 更新头像
- **THEN** 普通成员看不到编辑操作（即使伪造请求也被服务端拒绝）；冲突以真实错误显示并刷新群资料，不覆盖新版本、不自动重试

#### Scenario: 移除头像
- **WHEN** owner/admin 明确移除当前群头像并获服务端成功
- **THEN** 三个展示面回到真实占位状态，profile_version 更新；不显示旧缓存头像/URL，不把删除对象当作前端动作

#### Scenario: 群头像文件不可用
- **WHEN** 群头像因被替换、解散或 Files 授权失败而不可读取
- **THEN** 显示安全占位与必要文本原因，不请求任意 URL、不缓存旧头像、不显示假图片或播放失败循环

### Requirement: WebSocket v3 客户端与协议不兼容状态
Main SHALL 在连接时提供精确的 `Sec-WebSocket-Protocol: syncwave.ws.v3` 子协议，并在进入 ready 前验证 101 回显的子协议、`connection.ready.version=3` 及后续所有帧 version=3；renderer SHALL NOT 持有或直连 WebSocket。协议/子协议不匹配 SHALL 进入终止的协议不兼容状态，不静默丢弃文件消息、不进入无限重连或假装连接正常；网络断开才按既有重连策略处理。renderer 的校验/缓存 SHALL 支持四种消息类型并要求文件类 content 为规范形状；遇到未知/畸形帧/消息显示安全错误而不破坏已有真实历史。连接状态与错误来源 SHALL 可区分（网络 vs 协议不兼容 vs 认证过期）。

#### Scenario: v3 握手成功
- **WHEN** Main 连接 Realtime 并收到 v3 子协议与 ready version=3
- **THEN** 建立连接并按 v3 收发消息；renderer 不直接接触 WebSocket 或票据；文件消息类型在真实 Message/Bubble 组件中呈现

#### Scenario: 服务端协议不匹配
- **WHEN** 服务端未回显 v3 子协议、ready/帧 version 非 3 或服务端版本低于 v3
- **THEN** 客户端不进入/退出 ready，显示协议不兼容错误，不自动重连循环，不静默丢失文件消息或发送新类型消息

#### Scenario: 旧客户端与未知帧边界
- **WHEN** 旧 v2 客户端尝试连接，或 v3 客户端收到未知帧/畸形消息
- **THEN** 旧客户端在升级前被 400 拒绝；v3 客户端显示稳定协议/数据错误，不解析文件 content 为 HTML、不伪造文件元数据

### Requirement: Electron 安全边界、CSP 与真实打包验证
Electron SHALL 保持 `nodeIntegration=false`、`contextIsolation=true`、`sandbox=true`、`webSecurity=true`，启用受控导航/新窗口/权限与 IPC sender 校验；renderer SHALL NOT 使用 `dangerouslySetInnerHTML` 渲染消息、文件名或错误内容，不导航到外部/任意 URL，不通过 shell 自动打开下载或附件。CSP 只允许为经 Main 校验的安全位图预览增加受控来源（如 `blob:`/受限本地资源），不得把 Files/MinIO/任意 HTTPS 域名加入 `img-src`/`connect-src`、不得放宽 `script-src`/`object-src`/`frame-src`/`form-action`；具体 CSP 增补须经 Web/安全 owner 审核并进入桌面 UI 合同。文件保存只通过系统对话框的明确用户动作完成，renderer 无任意文件系统读写。验收 SHALL 使用真实打包 Electron 从普通 ACL 临时目录运行并保持 Chromium sandbox，禁止 `--no-sandbox`/关闭安全开关；不得以开发模式或 mock 文件 API 替代。

#### Scenario: CSP 只放行受控图片源
- **WHEN** 在真实打包 Electron 中检查 CSP 并尝试加载远程图片、Files/MinIO URL、任意脚本或 iframe
- **THEN** 只有经 Main IPC 校验的安全图片字节可显示；远程 URL/脚本/iframe 被 CSP 阻止，CSP 不包含任意网络源，`script-src` 等保持既有严格策略

#### Scenario: renderer 无法绕过 Main 访问文件系统或外部打开
- **WHEN** 被篡改的 renderer 尝试直接读本地路径、`shell.openExternal`、以任意 URL 请求 Files、或把附件内容写入 DOM
- **THEN** 相应操作不可用/被拒绝；无任意文件系统或外部程序副作用，错误不泄露路径/token/grant

#### Scenario: 真实打包与 sandbox
- **WHEN** 验收将真实打包应用复制到普通 ACL 的临时路径并启动，保持 sandbox 进行文件上传/预览/保存与群头像操作
- **THEN** 应用可运行并完成真实链路；证据记录打包产物、临时路径和 sandbox 状态，不以关闭 sandbox/安全开关或内存代理求通过

### Requirement: 新 Surface 的状态、无障碍与 UI 合同
文件/图片/表情输入、消息显示、预览/保存与群头像等新 Surface SHALL 使用既有 shadcn/ui、Tailwind 语义主题和项目组件合同，覆盖真实 loading、空、错误、权限拒绝、冲突、离线/重连状态，不预填假数据、不堆技术免责声明。可读文字与有效背景对比度至少 4.5:1，主要操作目标约 44px，键盘可达、焦点可见、Dialog 关闭后焦点归还，支持 reduced-motion；受影响桌面窗口与 390px renderer 路径不得整页横向溢出。无权限/不可用原因 SHALL 以文本或可访问名称表达，不能只靠颜色。Web owner SHALL 在实现前增补 G2 群资料 UI 合同和桌面 UI 合同中 Files/群头像相关 Surface 与本规格保持一致；UI 设计文档与测试必须覆盖真实错误/版本冲突/权限/不可用状态。

#### Scenario: 键盘与辅助技术使用
- **WHEN** 用户只用键盘完成选择上传、取消、预览、保存和 owner 编辑群头像
- **THEN** 所有主要动作可达，焦点顺序合理，Dialog 焦点受控并在关闭后归还；加载/错误/无权限通过文本或可访问名称表达

#### Scenario: 窄宽度与 reduced motion
- **WHEN** 在 390px renderer 视图和 reduced-motion 设置下打开文件卡片、预览 Dialog 与群信息头像区
- **THEN** 关键动作可达、无整页横向溢出；不因动画/仅颜色差异丢失状态信息

#### Scenario: UI 合同与实现一致
- **WHEN** Web owner 增补 G2/桌面 UI 合同并实现后复核
- **THEN** 合同中的 Files/群头像 Surface、权限、错误和 CSP/IPC 约束与实现/本规格一致，未新增收藏/我的表情 UI 或假数据
