# Social Moments UI 设计合同

> 2026-12-18 桌面视觉更新。本文件的聊天工作台、联系人、朋友圈首页和右侧群信息视觉以 [同频参考图还原合同](../../openspec/changes/desktop-chat-reference-parity/design.md) 中对应页面为准。当前业务权限、数据及 Electron 约束仍按各自合同执行。

日期：2026-12-18；状态：**冻结前草案**；关联变更：`openspec/changes/social-moments/`。实现前必须保持本文件、OpenSpec 规格、设计、API 契约与代码一致。

## 1. 设计目标与边界

- 朋友圈（Moments）是现有单 SPA/三栏桌面壳中的一个真实业务页面，不是第二套应用。只使用现有 shadcn/ui 组件、Tailwind 语义 token、TanStack Query、Zustand 和 Electron Main/Preload 边界。
- 视觉保持微信/WhatsApp 式克制：主导航只用真实入口、当前用户封面/头像、动态内容、真实空态/错误/加载状态和必要操作；不放置阶段徽标、技术预览免责声明、营销文案、假通知或假动态。
- 颜色只使用 `background/foreground/card/primary/secondary/muted/accent/destructive/border/input/ring` 等语义 token，不在页面/组件另造 hex 色板、渐变皮肤或大段自维护 CSS。布局间距使用 Tailwind 结构工具类；必要时仅最小化维护 44px、可读对比度、reduced-motion 规则。
- 目标平台为 Windows 打包 Electron 预览；窄屏/小窗口响应式行为必须可用，不宣称移动原生应用或生产发布。

## 2. 信息架构与路由

| Surface | 路由/入口 | 说明 |
|---|---|---|
| 朋友圈 Feed | `/moments`（主导航“朋友圈”图标/文字入口） | 顶部本人封面、发布按钮、好友动态分页；真实空态 |
| 动态详情 | `/moments/:momentId` 或等价的 Router 详情视图 | 单条动态、媒体、完整点赞/评论；返回保留 Feed 位置 |
| 用户朋友圈 | `/moments/users/:userId` | 头像/昵称、封面、该用户可见动态分页；本人页有封面编辑/清除 |
| 发布器 | Dialog/Sheet（不离开当前页） | 文本、媒体选择/顺序、可见性、受众、上传进度、发布/取消 |
| 朋友圈隐私 | 现有好友资料页的“朋友圈权限”区，或 Settings 内的同一表单 | “不看他（她）的朋友圈”“不让他（她）看我的朋友圈”两个独立开关 |
| 封面设置 | 本人朋友圈页/用户朋友圈页入口 | 选择图片、预览、保存/清除、上传失败重试 |
| 媒体查看 | 对话框/全屏查看器 | 图片原图/缩略图切换、视频播放、关闭后焦点返回触发元素 |
| 评论线程 | 动态卡片内嵌或详情页内展开 | 一级评论、回复数、展开全部回复、回复编辑框、删除 |
| 点赞列表 | Dialog/Sheet | 分页真实用户列表；按 Identity 解析资料 |

导航入口只在本 UI 范围内新增；“发现/朋友圈”不放在聊天会话列表中伪造为会话。

## 3. 组件与信息呈现

必须使用现有 shadcn/ui 源码：`Button`、`IconButton`（如已有）、`Dialog`、`Sheet`、`Input`、`Textarea`、`Badge`、`Avatar`、`Select`、`Tooltip`、`DropdownMenu`、`ScrollArea`、`Separator`、`Progress`、`Alert`、`Empty`、`Skeleton`（如已有）。媒体网格/卡片布局允许原创 Tailwind CSS；不得引入第二个组件/主题/表单库。

### 3.1 朋友圈卡片（真实数据）

- 作者头像/名称（Identity 资料；显示备注的逻辑可复用现有联系人模型，但不把备注复制进 Social 数据）、发布时间、正文（可复制/保留换行，链接按现有安全策略显示纯文本或受控链接）、媒体网格、点赞/评论摘要、更多操作（仅作者可见删除）、`viewer_liked` 状态。
- 图片最多 9 张（1 张全宽、2 张并排、3 张一列/两列、4+ 网格，移动窄屏自适应）；超过显示数量时仍必须让用户能查看其余真实媒体（详情/查看器），不得裁剪成假数据。视频单卡片显示播放控件和真实时长/加载状态（若 Files 未提供时长则显示可用信息，不计算/伪造）。
- 点赞/评论摘要只使用 `likes_preview`/`comments_preview`，完整列表/线程从接口按游标加载；加载更多失败保留当前内容并可重试。
- 媒体通过 Main 的受控读取/授权路径加载；加载中显示占位，失败显示不可用状态和重试，不显示损坏假图或错误凭据。
- 删除动态/评论、取消点赞等操作有确认（删除类）与 pending/禁用态，避免重复提交。

### 3.2 发布器

- 文本 `Textarea` 0..2000 字符，显示剩余字符但不以红色/假校验替代真实规则；空白正文 + 空媒体禁止提交并给出本地校验；服务端错误原样以可理解错误展示。
- 媒体选择：最多 9 图片或 1 视频，二选一。使用 Main 的文件选择/上传；上传中显示文件名、大小、进度/取消/失败重试；上传完成后才能提交。图片可拖动/按钮调整顺序；视频不能与图片同时加入。
- 可见性：`朋友可见`（friends，默认）、`仅自己`（private）、`部分可见`（selected）、`不给谁看`（excluded）。选中后两者时打开好友选择器（现有联系人/好友查询），仅可选择当前好友，显示已选数量、移除、清空；不得接受非好友/本人选择。
- 发布按钮有 pending 状态，失败保留草稿和媒体，支持显式重试；响应未知时复用 `client_moment_id` 而不是生成新动态。成功后关闭发布器、清空本地草稿/上传状态并刷新 Feed。
- 关闭/丢弃未发布草稿需确认（有内容/上传时）；关闭后清理定时器、上传任务和对象 URL。

### 3.3 详情、点赞与评论

- 详情复用卡片展示并显示完整媒体/正文、完整点赞/评论区；返回 Feed 时保留分页、滚动位置与已加载缓存（TanStack Query）。
- 点赞按钮有 `viewer_liked`/计数，点击调用 PUT/DELETE；乐观更新必须有失败回滚；并发/重复点击不得产生错误本地状态。
- 评论线程：一级评论显示作者/正文/时间/回复数；`latest_replies` 预览 + “查看全部回复”；回复输入明确“回复 @目标”并提交 `reply_to_comment_id`；只有评论作者/动态作者显示删除入口。删除根评论后本地移除线程和其回复，或按服务端新计数重新获取。
- 评论/点赞列表分页使用真实游标；空列表显示真实空态；错误显示可重试，不用假“暂无评论”掩盖请求失败。

### 3.4 隐私与封面

- 好友资料页“朋友圈权限”区域：两个独立开关/复选项，读取 Social 当前值；保存后服务端确认再更新显示；失败回滚并提示；仅当前好友显示。不要在其他用户资料页显示不相关菜单。
- 封面：本人朋友圈页/资料页显示当前封面（真实 file ID grant）；“更换封面”走 Main 文件选择、上传、PUT；失败恢复旧状态；清除封面需确认。其他用户页只读；不可见目标不显示/不泄露。
- 封面图片加载失败显示近真实占位/重试，不显示固定图片。

## 4. 状态、缓存与数据流

- TanStack Query 是 Feed、动态详情、评论线程、点赞/点赞列表、用户朋友圈、隐私设置、封面的唯一正式服务器状态缓存；query key 至少区分 `feed(viewer, cursor)`、`userMoments(userId, cursor)`、`moment(momentId)`、`comments(momentId, root, cursor)`、`likes(momentId, cursor)`、`privacy(targetId)`、`cover(userId)`；分页使用 `useInfiniteQuery` 或等价稳定游标合并，禁止把分页结果放进 Zustand。
- 发布/替换/删除/点赞/评论/隐私/封面成功时按影响范围更新或失效对应 query；不得因旧缓存继续显示已被拒绝/隐藏的内容。退出登录/切换账号时清空所有查询缓存和本地草稿；不同用户不共享 draft/upload 状态。
- Zustand 仅存放当前发布器草稿（文本、本地受众、可见性、媒体上传句柄/顺序、pending 操作提示）、弹窗/查看器 UI 状态、上传取消句柄；不存正式动态/用户/评论实体。组件卸载/路由离开清理定时器、上传、监听器和 Blob URL。
- 服务端返回的用户只有 ID；客户端通过 Identity 资料查询（批量/缓存）解析作者/点赞/评论用户；资料缺失显示明确占位文字/默认头像而非凭空编造名字或重复写副本。

## 5. Electron Main/Preload 与安全边界

- 新增 Social endpoint 必须使用进程环境 `SYNCWAVE_SOCIAL_ENDPOINT`（默认 loopback 17006），沿用 Main 的 loopback 校验；renderer 不得传入任意 endpoint/path/Authorization。
- 现有 `chat.request` 策略扩展 Social 路由时，必须精确登记方法、路径模式、query 白名单、body 大小/字段、ID/limit/cursor 校验；禁止让渲染层访问内部 `/internal/...`、任意 Files 地址或 `/v1/moments/file-grants` 之外的未登记路径。`ServiceId`/健康检查增加 `social`，不把 Social 依赖伪装成健康成功；无数据库/依赖时显示真实不可用。
- `files-policy` 新增上传目标（日志/图片/视频/封面）及用途 `moment`、大小上限、MIME 过滤与预览；新增文件上下文 `moment(momentId)`、`moment_cover(userId)`。Main 按上下文调用 Social `/v1/moments/file-grants`，再调用 Files；grant 只保存在受控 Main 内存，不暴露给 renderer/日志。
- 视频播放：通过 Main 受控读取/播放路径，限制 25 MiB、允许的 MIME 与授权上下文；renderer 不得直接访问 Files URL。若使用 Blob URL，CSP 只增加必要的 `media-src blob:`（或等价最小权限），不得关闭 CSP/沙箱/contextIsolation。
- 文件上传使用 Main 的文件对话框/文件读取；图片/视频预览和所有文件名/大小/错误文本做显示转义与长度限制；不把本地绝对路径、token、grant 或 DSN 写入日志/界面。
- 权限/授权失效时（会话过期、文件 grant 过期、服务不可用）Main 返回稳定错误给 renderer；UI 必须显示可恢复错误/重新登录，不缓存陈旧成功结果。

## 6. 可访问性、响应式与文案

- 所有可操作元素可键盘到达，焦点顺序符合页面结构，Modal/Dialog/Sheet 关闭后焦点回到触发控件；对话框标题/描述/关闭按钮有可读名称。
- 可点击目标至少 44px；图标按钮有 aria-label；图片有 alt（用户未提供 alt 时使用“朋友圈图片”等可理解文本，不编造描述）；视频有可读控件/名称；状态变化（上传进度、保存成功/失败、点赞计数）通过合适语义/aria-live 告知。
- 所有可读文字与背景对比度至少 4.5:1；焦点环可见；禁用/错误状态有文字说明而不只靠颜色。颜色只用语义 token；不新增自定义皮肤。
- 尊重 `prefers-reduced-motion`：不强制播放循环动画；媒体预览/打开详情不依赖动画完成；关闭时可完成同样操作。
- 视口：桌面窗口 1280×720 起、窄窗口 960/720/390 CSS px 下验证三栏/侧栏折叠和内容不截断；图片网格/视频/操作按钮不溢出；键盘导航在窄屏仍可达。
- 文案：短、具体、中文与现有 UI 一致；空态只说明“还没有朋友圈”并给发布按钮；错误写“朋友圈加载失败，请重试”等真实状态；不写“技术预览”“阶段 1”“范围说明”或页脚口号。

## 7. 必须验证的状态矩阵

| Surface | 加载 | 真实空态 | 失败/重试 | 成功/已提交 | 权限/离线 |
|---|---|---|---|---|---|
| Feed | 骨架/加载指示 | 无可见动态 | 依赖/网络失败可重试，不假空 | 分页追加/刷新去重 | 会话过期/服务不可用真实错误；被隐藏/删除项消失 |
| 发布器 | 上传/提交中 | 无媒体时文本发布 | 文件上传/发布失败保留草稿可重试 | 关闭并刷新 Feed | 受众选择非好友/本人被阻止；重复提交受控 |
| 详情/评论/点赞 | 详情/评论/点赞加载中 | 无点赞/无评论 | 操作失败回滚/可重试 | 计数与状态更新 | 无权限隐藏操作/服务端拒绝显示 |
| 隐私 | 读取中 | 无记录显示 false | 保存失败回滚 | 两开关真实保存 | 好友解除后不可设置/不可见 |
| 封面 | 读取中 | 无封面真实占位 | 上传/保存失败保持旧值 | 新封面显示、旧封面失效 | 非本人/非可见不显示 |
| 媒体/视频 | 字节/元数据加载 | 无媒体不显示网格 | 不可用/过期显示重试 | 图片原图/视频可播放 | renderer 不接触 token/grant/裸 URL |

## 8. 受影响 Surface 与验证入口

- `syncwave-web/electron/{chat-policy,health-policy,files-policy,files-runtime,main,preload}.mjs/ts`：服务/路径/上下文/上传/grant 路由、策略测试与 CSP 验证。
- `syncwave-web/src/shared/api/{moments,moments-types,moments-validation}.ts`、`src/shared/lib/snowflake-id.ts` 复用；`src/features/moments/**`；现有 `contacts` 资料页/好友选择器复用与“朋友圈权限”入口。
- Electron 真实打包 E2E：用真实 Identity/Social/Collaboration/Files/PostgreSQL/Redis/NATS/MinIO 启动隔离栈，测试发布（文本、多图、视频、失败重试/取消）、Feed 分页、详情、点赞/评论/回复/删除、可见性/隐私/封面、媒体读取和权限拒绝；不得使用假消息/假数据或固定成功响应。
- 每个 Surface 的截图、录屏、视口、焦点/键盘/ARIA/对比度/reduced-motion 记录、错误/空态/加载态证据随验收计划保存。
