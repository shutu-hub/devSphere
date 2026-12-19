# 同频 Files/图片/表情与群头像 UI Design Freeze

日期：2026-12-17；适用：`im-files`（tasks group 6 与 `files-ui` 规格）；状态：**设计冻结，Apply 进行中**。依据：[im-files design](../../openspec/changes/im-files/design.md)、[files-ui spec](../../openspec/changes/im-files/specs/files-ui/spec.md)、[file-messages spec](../../openspec/changes/im-files/specs/file-messages/spec.md)、[room-avatar spec](../../openspec/changes/im-files/specs/room-avatar/spec.md)、[Lead 裁决 §8](../refactor/wechat-im-parity/phase-1-decisions.md)、[Web 设计草案](../refactor/wechat-im-parity/design-drafts/web-design.md)、[桌面 UI 合同](desktop-ui-design-contract.md)、[Chat Design Freeze](chat-ui-design-contract.md)、[G2 联系人与群聊 UI 合同](contacts-groups-ui-design-contract.md)。本文件冻结 Files 切片新增/替换的 Web/Electron 合同，并**取代 G2 合同中“群头像后置/无字段”、以及 Web 草案中表情收藏 UI/最近使用/emoji 选择器等属于后续 `im-stickers` 的候选内容**；本切片不提供收藏 UI、v4 同步页段、Unicode emoji 选择器或“我的表情/最近使用”页面。

## 1. Surface 与范围

| 代号 | Surface | 内容与边界 |
|---|---|---|
| F-Main | Main/Preload Files 边界 | 窄 `window.syncwave.files`：原生选择单个文件、单请求流式上传/进度/取消/显式重试、按上下文批量读取元数据、受控安全位图字节读取、系统保存对话框流式保存、取消 operation；token/grant/Files endpoint/本机路径/对象位置只在 Main |
| F-Input | composer 附件区 | 一次仅一个未完成附件；“图片 / 文件 / 表情”三个 target；进度/处理中/已就绪/失败/取消真实状态；就绪前不可发送；无 caption、无多附件、无拖拽/粘贴/断点续传/预览预生成假数据 |
| F-Msg | 消息气泡 | `text/plain` 原样；`image` 受控缩略图/占位，点击 Dialog 预览原图并可保存；`file` 文件卡（真实元数据 + 保存），不因是图片而变成图片气泡；`sticker` 紧凑安全位图，可预览但无收藏/保存入口；仅一个 `file_id`，不从消息客户端复制元数据 |
| F-Preview | 图片/表情预览 Dialog | 用户手势打开，显示文件名/尺寸与安全原图；图片标题“图片预览”、表情标题“表情预览”；显式“保存”经系统对话框（sticker 无保存）；loading/失败/不可用/权限状态；Escape/焦点归还；recalled 立即关闭并停止请求 |
| F-Avatar | 群头像 | 会话列表群项、聊天顶部、群信息显示真实 `avatar_file_id`；无头像/不可用/无权限用主题+文本占位；群 info 中 owner/admin 设置/更换/移除，普通成员只读，direct/disbanded 不提供编辑 |
| F-State | 全局状态 | 文件服务不可用/网络失败/会话过期/协议 v3 不兼容/账号切换清理；不阻断既有文本聊天、历史与同步，不用假文件/假成功填充 |

- 不新增页面、窗口、导航项或第二套 SPA；复用现有三栏/Sheet/Dialog/虚拟列表。
- 新建会话/群、联系人、置顶 UI 不因本切片改变；群头像只接入既有群列表/聊天顶部/群信息槽位。
- 不显示“收藏/我的表情/最近使用/保存收到的表情/emoji 网格”入口；`sticker` 仅展示与自有图片上传后发送，不上传收藏关系。

## 2. Main/Preload 窄 IPC 合同（`window.syncwave.files`）

```ts
type FileContext =
  | { kind: 'message'; messageId: string }
  | { kind: 'room_avatar'; roomId: string };
type ImageContext =
  | FileContext
  | { kind: 'owned_upload'; uploadId: string };
type UploadTarget = 'image' | 'file' | 'sticker' | 'room_avatar';
type SafeImageMime = 'image/png' | 'image/jpeg' | 'image/gif' | 'image/webp';
type FileView = {
  id: string; name: string; content_type: string; size: number;
  width: number | null; height: number | null; has_thumbnail: boolean;
};
type FileError = {
  code: 'invalid_request' | 'cancelled' | 'timeout' | 'network_error' | 'dependency_unavailable' |
        'file_unavailable' | 'file_too_large' | 'unsupported_media_type' | 'image_invalid' |
        'image_limit_exceeded' | 'file_empty' | 'invalid_response' | 'unauthorized' | 'busy' | 'save_failed';
  message: string; // 稳定中文，无内部路径/服务/对象信息
};
type UploadEvent =
  | { uploadId: string; type: 'progress'; sent: number; total: number }
  | { uploadId: string; type: 'ready'; file: FileView }
  | { uploadId: string; type: 'failed'; error: FileError; retryable: boolean }
  | { uploadId: string; type: 'cancelled' };

window.syncwave.files = {
  pickUpload(input: { uploadId: string; target: UploadTarget }):
    Promise<{ status: 'started'; uploadId: string; local: { name: string; size: number } }
          | { status: 'cancelled' } | { status: 'error'; error: FileError }>;
  // 重试是显式动作，使用新的 uploadId 并得到新的 Files file_id；Main 只复用当前会话中可重试失败任务的本机路径。
  retryUpload(input: { uploadId: string; retryOf: string }):
    Promise<{ status: 'started'; uploadId: string; local: { name: string; size: number } }
          | { status: 'error'; error: FileError }>;
  cancelUpload(uploadId: string): Promise<{ ok: true }>;
  onUpload(listener: (event: UploadEvent) => void): () => void;

  readMetadata(input: { items: Array<{ fileId: string; context: FileContext }> }):
    Promise<{ ok: true; items: Array<{ fileId: string; status: 'ok'; view: FileView }
                                    | { fileId: string; status: 'unavailable' }> }
           | { ok: false; error: FileError }>;
  readImage(input: { operationId: string; fileId: string; context: ImageContext;
                     variant: 'thumbnail' | 'original' }):
    Promise<{ ok: true; mime: SafeImageMime; bytes: ArrayBuffer; size: number }
           | { ok: false; error: FileError }>;
  saveFile(input: { operationId: string; fileId: string; context: FileContext }):
    Promise<{ status: 'saved' | 'cancelled' | 'failed'; error?: FileError }>;
  cancelOperation(operationId: string): Promise<{ ok: true }>;
};
```

- 所有参数为纯对象、精确字段、有界字符串/数组（metadata 1–50 项且 fileId 不重复）；ID 使用严格正雪花字符串；uploadId/operationId 使用固定 opaque 字符集并在当前账号会话内唯一；未知字段/未知方法/非当前会话句柄/非主 frame 一律拒绝。
- Main 独占并只在本机内存中持有 access/refresh token、30s file grant、Files endpoint、MinIO 信息、本机选择路径与对象位置；renderer 及 `desktop:info.endpoints` 不包含 Files endpoint、token、grant、路径或对象 URL。
- `pickUpload` 只通过 `dialog.showOpenDialog`（单文件、普通文件）；target 映射 purpose：image/file→`message`，sticker→`sticker`，room_avatar→`room_avatar`。Main 以 Node HTTP 单请求 `POST /v1/files`，带 `Authorization`、`X-Syncwave-Purpose`、percent-encoded `X-Syncwave-Filename` 与已知 `Content-Length`；不发送/采信客户端 MIME，不 multipart/分片/预签名/续传/去重/自动重试。
- 上传状态：progress 节流；Files 201 且 FileView 校验通过才发 `ready`；失败发稳定错误与 retryable（仅网络/超时/依赖类为可重试；类型/大小/图像内容拒绝不可重试）。`cancelUpload` 中止流、清理任务与路径；取消是终态；`retryUpload` 对旧 uploadId 一次性消费并创建新 uploadId/新 Files 文件 ID，不自动重放字节。
- `readMetadata`：Main 每次操作向 Collaboration 取当前用户会话的 file grants（≤50）；只把获准项发给 Files `/v1/files/metadata`（grant 放 JSON item，不放 URL/header）；Files 只返回允许/ready 项；拒绝项省略后 Main 映射为 `unavailable`。`owned_upload` 不进入 metadata 批量上下文；上传 owner 未绑定预览只用于本会话固定 uploadId 的 `readImage`。
- `readImage`：每次 operation 独立授权与请求；message/room_avatar 先取 grant，grant 放 `X-Syncwave-File-Grant` 头；owned_upload 只允许当前会话 ready 任务且由 Files 校验未绑定 owner。仅 `image/png|jpeg|gif|webp` 可通过；有界读取（缩略图 ≤2MiB、原图 ≤25MiB）并返回 ArrayBuffer；不返回对象/头/路径；部分传输失败不重放。401 `file_grant_expired` 且尚未交付字节时最多重取一次 grant；`unauthorized` 可按 Main token refresh 一次，账号会话变化则取消。
- `saveFile`：先获取元数据/安全默认文件名，再显示 `dialog.showSaveDialog`；用户选择路径后重新获取/确认 grant，流式写临时文件后完成到用户路径；返回 saved/cancelled/failed；不向 renderer 返回路径，不自动打开文件/外部程序，不把原始响应头或内部错误外泄。保存取消/失败清理临时文件，不谎报成功。
- `cancelOperation` 中止 readImage/saveFile；operationId 一次性且在该账号会话内唯一。账号登录/登出/会话过期/窗口关闭/主 frame 非原地导航立即取消全部文件任务与操作并清理临时文件/Blob；普通 token refresh 不取消同账号任务。
- 文件路由不进入 `chat.request` 白名单；`/v1/file-grants`、`/v1/files*`、`/internal/*` 不可由 renderer 直接请求。引用事件、Files 内部 API 与对象存储永不暴露。

## 3. CSP 与 Electron 安全

- CSP 唯一的 Files 扩宽：`img-src 'self' data: blob:`（`index.html` 与 Main `onHeadersReceived` 同步）。`connect-src` 打包保持 `'none'`、开发保持 `'self'`；`script-src`/`style-src` hash/`object-src`/`frame-src`/`form-action`/`base-uri` 不放宽，不加入 Files/MinIO/任意 HTTP(S) 源。
- 保持 `nodeIntegration=false`、`contextIsolation=true`、`sandbox=true`、`webSecurity=true`；拒绝导航/重定向/新窗口/webview/权限；不使用 `shell.openExternal`、`dangerouslySetInnerHTML`、任意 `<a download>` 或本地文件 URL。
- 组件只从 Main 校验后的 ArrayBuffer 创建 Blob URL，mime 仅安全位图白名单；Blob 在组件卸载/账号切换/会话结束 revoke；不放入 Query/IndexedDB/持久缓存。
- 沿用作法：所有 `ipcMain` handler 使用现有可信 frame/主 frame/URL/参数个数校验；Preload 只暴露本节 API 与事件订阅，不暴露 ipcRenderer/fs/path/token/grant。

## 4. 呈现与交互

### 4.1 消息
- 先判 `recalled_at`：撤回消息不解析文件、不取元数据/字节、不显示图片/文件卡/保存/预览；撤回更新关闭已打开预览、取消在途读取并清除该消息的文件读取视图。
- `image`：只读规范 content 的 `file_id`；元数据仅经 Main 获取；有安全位图且加载成功显示缩略图（或原图），点击明确按钮打开预览 Dialog；加载/失败/不可用状态显示真实占位文本，绝不显示假图/内容 JSON/HTML。
- `file`：始终文件卡；显示 Files 返回的名称/大小/类型（不自行推断扩展名/MIME）、真实保存操作；不内联图片/HTML/SVG，不因元数据像图片而改为 `image` 气泡。
- `sticker`：以安全位图紧凑显示，点击可预览；不提供“保存到我的表情/收藏/最近使用”入口，不创建收藏状态。
- 未知 `content_type` 或畸形 file JSON：保留消息行，显示安全的“暂不支持的消息/消息内容无法显示”占位，不读取 Files、不输出原始 JSON/HTML；HTTP/同步容错，WS 严格解析并进入协议错误处理。
- 文件 metadata 批读：可见消息按 tick 合并，每批 ≤50 且 fileId 不重复，最多 2 批在途；同一 fileId 不同上下文不得在一个响应中混淆；不预取整段历史；失败可为整体可重试错误（元数据）或安全不可用；不循环自动重试。
- 文件 metadata 是 Query 的只读视图，不写回消息/last_message/pending/IndexedDB；消息本身只存 `file_id`。消息撤回/删除/房间移除/账号结束清理对应读取视图并取消在途操作。
- 文件大小/按钮状态/错误文案用稳定中文（如“文件不可用。”“无法加载文件。”+重试）；不显示技术术语/原始服务消息。

### 4.2 composer 与上传
- composer 保留既有文本、草稿、Enter/Shift+Enter/IME；新增“添加图片/文件/表情”入口（官方 Popover + 三个 `type="button"` 选项或等价可访问按钮），仅触发原生选择器；不接收任意路径/URL，不做拖拽/粘贴/多文件/caption。
- 单附件状态：选择中 → 上传中（真实 `Progress`/百分比/已发送字节，可取消）→ 处理中（字节完成等待 Files ready，可取消）→ 已就绪（显示真实 FileView，可发送/移除）或失败（稳定原因 + 仅可重试错误显示“重试”，失败重试生成新 uploadId/新 file ID）或取消（移除）。未 ready 不显示可发送；图片 target 还必须在 ready 后复核为安全位图，否则显示“所选文件不是可用图片”并不发送。
- 附件“发送图片/发送文件/发送表情”按钮为独立 `type="button"`，不携带输入框文字；成功后移除附件并创建既有 ATS pending（content_type=image/file/sticker，content 仅规范 file_id JSON），pending 只显示“图片消息/文件消息/表情”占位，不存元数据/字节/路径。发送结果未知重试沿用同一 `client_msg_id`/content/file_id；不通过换 file_id 绕过幂等。
- 上传失败/取消/房间切换/账号切换/窗口关闭清理 Main 任务与附件卡；切换房间期间不跨房发送；只读/禁言/非好友等 gate 与文本发送共用，入口禁用并有文本原因。
- 发送结果、服务端拒绝（chat 错误）仍以既有 pending/错误状态真实显示；文本发送与附件发送互不吞并错误。

### 4.3 图片预览与保存
- 预览使用现有官方 Dialog；图片标题为“图片预览”，sticker 标题为“表情预览”，包含安全文件名、名称/尺寸、安全原图与关闭；图片消息提供显式“保存”，sticker 无保存；通用文件不进入图片预览。Dialog 焦点陷阱、Escape/关闭后焦点归还触发按钮；loading/失败/不可用/权限状态分别显示文本，不自动重试。
- `file` 卡与图片预览保存均经用户手势→Main 系统保存对话框；saved/cancelled/failed 真实反馈；不返回/显示本机路径，不自动打开文件、不替换为浏览器 `<a download>`。
- 预览关闭/消息撤回/账号切换取消在途原图读取并 revoke Blob；不为已撤回/不可用消息保留旧图。

### 4.4 群头像
- 会话列表群项、聊天顶部、群信息以 `avatar_file_id` 经 Main `readImage({context:{kind:'room_avatar',roomId},variant:'original'})` 显示真实安全位图；无 `avatar_file_id`、加载中、不可用/无权限显示确定性主题/文本占位（不吃 user/群 ID 拼假图，不显示外部 URL）。
- 群信息 owner/admin（active group）可“设置头像/更换头像/移除头像”；普通成员只读；direct/disbanded 无编辑入口。选择走 room_avatar target→Files 上传→ready 后以当前 `expected_profile_version` 调 `PATCH /v1/rooms/{id}` 携带 `avatar_file_id`；替换成功才更新三处展示，失败保留真实旧头像。移除经确认 Dialog，成功后占位+新版本；不显示旧缓存图。
- 上传中/失败/取消/权限/409 版本冲突：真实状态/文本与手动刷新；不自动用旧版本重试、不本地伪造成功；其他设备通过 sync/详情按 `profile_version` 收敛，旧版本摘要不覆盖新头像（`avatar_file_id` 与 name 同 profile_version 守卫）。
- 群头像显示与编辑不产生消息/WS 新帧/假系统消息；无公开 URL/图片元数据缓存；`avatar_file_id` 只是 file_id，不把 Files 元数据写入房间事实。

### 4.5 WS protocol v3 与协议不兼容
- Main 连接必须发送 `Sec-WebSocket-Protocol: syncwave.ws.v3`；验证 101 回显子协议、`connection.ready.version=3` 与每个已接收帧 version=3；不满足时进入终止的协议错误（不无限重连、不静默丢帧）。升级前 Gateway 400 `unsupported_protocol` 的错误不可触发自动重连循环。
- renderer 不接触 WebSocket/票据；协议不兼容时连接状态以文本“当前客户端与服务版本不兼容，请更新后重试。”表达，区分于网络断开/会话过期；HTTP 历史/同步仍可按真实错误处理，不伪造空/通过。
- `/sync` 保持 v3，不新增 v4 页段/收藏集合；消息校验新增四种类型，WS 严格、HTTP/同步对未知/畸形行保留安全占位。
- 本文件不冻结/实现 Unicode emoji、收藏、最近使用、v4；这些属于后续 `im-stickers`，本切片界面不得出现或伪造。

## 5. 组件与无障碍

- 官方 shadcn 组件新增登记：**Progress**（上传进度，带可读百分比/状态）与 **Popover**（附件入口/后续选择器承载）；复用既有 Button/Dialog/DropdownMenu/Sheet/Alert/Badge/Empty/Textarea/Message/Bubble/Avatar/Input/Label/ScrollArea。不引入第二 UI/图标/表单/状态库；不引入 AntD/MUI 等。
- 所有可读文字（含 disabled 原因、错误、进度、文件名、文件名过长截断的 aria）对有效背景 ≥4.5:1；主要操作（附件入口、取消/重试/发送/保存、Dialog 按钮、群头像按钮）约 44px；焦点可见、Dialog/Sheet 关闭归还、Escape 只关最上层。
- 键盘可完成：打开附件 Popover→选择 target→系统选择器→取消/重试/发送；预览 Dialog 打开/关闭/保存；群头像设置/更换/移除确认。错误 `role=alert`、上传/保存/更新状态 `role=status`，不只颜色。
- 390px renderer 单栏及 960×640/1280×800/1440×900 无整页横向溢出；图片/Dialog 用 object-contain，长文件名换行/截断且可读全名；reduced-motion 下 spinner/Progress/过渡不依赖动画；不使用 hover-only 操作。
- 新 Surface 不堆叠阶段/技术免责声明；空/加载/错误/权限/不可用状态真实。文件服务故障不阻断文本聊天/历史/同步。

## 6. 自动化边界与验收

- 系统原生文件选择/保存对话框由 OS 拥有，不能通过 renderer 伪造路径或生产测试开关绕过；真实 Electron E2E 通过 Main 可信边界驱动/自动化（测试侧受控对话框替身仅在测试 harness 内替换 `dialog` API，不进入产物/环境变量开关），并记录真实文件路径安全、取消、失败、超时、跨账号与权限负向。上传/下载字节必须经过真实 Files/Identity/Collaboration/MinIO；不使用内存 Files/mock 对象存储/浏览器替代。
- 真实打包 Electron 从普通 ACL 临时路径运行并保持 sandbox；验证 CSP 仅 `blob:` 图片、远程/任意 scheme/导航/新窗/注入拒绝、renderer 无 token/grant/path/URL、Preload 表面精确、账号切换/refresh 生命周期、无 Blob 泄漏。
- 必须覆盖真实文件/图片/表情消息（自制图片 sticker）、上传成功/失败/取消/重试（新 file ID）、保存对话框、图片预览、群头像设置/替换/移除/成员只读/版本冲突/失败占位、撤回/移除/解散后不可用、Files 故障文本聊天不受影响、WS v3 正反例与旧 v2 拒绝。无收藏 UI/v4/假数据。
- 证据：`docs/engineering/evidence/wechat-im-parity/im-files/web/<attempt>/`；记录 revision/环境/包哈希/Main 对话框自动化边界/命令/退出码/原始日志/截图/对比度/键盘焦点/失败分母/未完成项；独立验收由未参与实现的新 Agent 执行。未通过前不宣称 Files UI 通过；未授权不提交/推送/归档。
