# 同频桌面端 Design Freeze v1（S1）+ S6 聊天扩展

> 2026-12-18 桌面视觉更新。本文件的聊天工作台、联系人、朋友圈首页、右侧群信息、认证品牌和 Windows 图标视觉以 [同频参考图还原合同](../../openspec/changes/desktop-chat-reference-parity/design.md) 中对应页面为准。当前业务权限、数据及 Electron 约束仍按各自合同执行。

> G2 扩展（2026-12-16）：导航“通讯录”启用、通讯录工作区、联系人/黑名单、群信息/群管理等 G2 Surface 由 [G2 联系人与群聊 UI Design Freeze](contacts-groups-ui-design-contract.md) 冻结；本文件中“联系人入口不可用”等历史 S1/S6 描述在 G2 范围以该扩展合同为准，其余安全/桌面边界继续有效。G2 新登记的官方 shadcn 组件：**Sheet**（群信息/资料侧面板）与 **DropdownMenu**（实体操作菜单）；由 G2 合同约束使用，不改变 CSP/sandbox/contextIsolation 边界。
>
> Files 扩展（2026-12-17）：`im-files` 的 Main/Preload 文件 IPC（`window.syncwave.files`）、原生选择/保存对话框、安全位图 Blob 预览、附件 composer、图片/文件/表情消息、群头像设置/替换/移除与协议 v3 状态由 [Files/图片/表情与群头像 UI Design Freeze](im-files-ui-design-contract.md) 冻结。CSP 仅在 `img-src` 增加受控 `blob:`；`connect-src` 保持打包 `none`/开发 `self`，不加入 Files/MinIO/任意网络源。Files 新登记的官方 shadcn 组件：**Progress**（上传进度）与 **Popover**（附件/选择器入口）；不提供收藏/“我的表情”/最近使用/Unicode emoji 选择器（属于后续 `im-stickers`）。其余安全/桌面边界继续有效。

> Stickers 扩展（2026-12-17）：`im-stickers` 在既有 Files 通道上增加 `FileContext.kind='sticker_favorite'`、收藏 API 窄转发（仅 `POST/DELETE /v1/stickers/favorites...`）、composer 表情入口、静态 Unicode emoji、我的表情、来源 sticker 添加与按账号 IndexedDB 最近使用；详见 [im-stickers UI Design Freeze](im-stickers-ui-design-contract.md)。CSP/Preload 边界不另行放宽，WS 保持 v3，sync/room codec 升 v4。

> Identity 扩展（2026-12-18）：任务 4.1 冻结了设置对话框内的身份资料、全局消息通知、登录设备，以及联系人/群成员资料卡的在线状态展示；详见 [Identity 契约](im-identity-contract.md) 与 [Identity 验收计划](im-identity-acceptance-plan.md)。本文件中 D05“设置只显示当前版本/健康信息”等历史范围在该扩展内以 Identity 合同为准；不新增导航，不新增官方 shadcn 控件或 UI 框架，不改变 Electron 安全边界；在线状态是连接级瞬态，不进入正式持久缓存。

> RTC 扩展的通话入口、许可与播放以 [RTC 产品设计](../../openspec/changes/rtc-calling/design.md) 为准。群会话从现有标题栏发起语音或视频，成员选择、参与状态和通话管理沿用已有的 shadcn Dialog、Button 与主题 token。实测范围遵循 [RTC 验收计划](rtc-acceptance-plan.md)。
> 2026-12-22 通话界面冻结。导航右侧的通话区域将媒体画面和操作区分开；收起后，当前工作区上方保留通话状态、展开和离开入口。来电不抢焦点，设备、共享和成员操作沿用本合同的键盘、尺寸和主题规则。[通话界面冻结](../../openspec/changes/rtc-calling/design.md#windows-通话界面设计冻结2026-12-22)
> 通话终态在消息时间线中显示为居中的只读系统行，显示通话类别、结果或接通时长，并沿用会话预览和消息锚点。系统行使用现有 `muted` 背景和 `foreground` 文字，无头像、额外操作或动效。

日期：2026-12-15（S1）；S6 扩展：2026-12-16。适用：`p1-project-skeleton` S0/S1 以及后续真实 auth/chat 能力；S6 的 Surface、状态、交互、消息合并、待发和恢复以 [Chat Design Freeze](chat-ui-design-contract.md) 为冻结合同。产品方向：Electron Windows 桌面壳 + React 单 SPA；布局借鉴微信桌面版，但使用原创同频标识、轻盈现代的颜色/留白，不复制素材或宣称微信兼容。

## 1. 当前 Surface 与非目标

- D01 桌面窗口/标题栏：真实最小化、最大化/还原、关闭和拖动区；可访问名称与键盘操作。
- D02 导航轨：同频原创标识、消息主入口、明确不可用的后续联系人等入口、真实设置入口。不可用动作不得假成功。
- D03 会话栏：S1 为真实空态，不填样例头像/会话/消息；**S6 起**展示该账号真实 active 房间/对端/未读/最近可见摘要，提供真实新建会话；未实现搜索等业务明确不可用，不假成功。
- D04 主内容：S1 的技术阶段/三服务检查；**S6 起**主内容为真实房间/聊天/成员/待发/同步状态，健康检查迁入设置诊断并保持真实按钮/失败语义。
- D05 设置：当前版本、开发后端地址及技术阶段说明；只提供已实现动作，不添加假的账号登录/业务设置。

S1是桌面技术骨架，不实现登录、消息发送、联系人、RTC、托盘常驻、自动更新、文件访问或系统自启动。后续S2/S6在同一壳中接入真实auth/chat，不重建第二套前端。

## 2. 布局与视觉（shadcn 组件原生主题）

- 初始窗口1280×800 DIP，最小960×640；验证960×640、1280×800、1440×900。390px只保留渲染层开发响应式检查，不作为本次原生窗口承诺。
- 微信式三栏仅作为布局结构：约64–72px导航轨、240–300px会话栏、弹性主区；标题栏约40–44px，内容区使用官方 `ScrollArea`/布局流，无整窗口横向溢出。
- **颜色只使用 shadcn/ui 主题语义 token**（`background/foreground/card/card-foreground/primary/secondary/muted/accent/destructive/border/input/ring` 及其组件变体）。S6 起按用户要求采用 shadcn `theme-blue` 的蓝色语义 token 体系（`primary: oklch(0.546 0.245 262.881)`，蓝灰色 secondary/muted/border）；不在页面或基础组件里另造 hex 色板、渐变皮肤或第二套配色。对比度需要时调整 token 的亮度/使用组件原生前景类，不换成自写视觉体系。
- 基础控件必须来自 shadcn 官方 registry/CLI 生成并实际使用：`Button`、`Dialog`、`Input`、`Badge`、`Label`、`Card`、`Alert`、`Separator`、`Empty`；`Message`、`Bubble`、`Avatar` 按 [message 文档](https://ui.shadcn.com/docs/components/base/message) 安装，供后续真实消息阶段使用，S1 不填任何样例/假消息。不得在每个页面手写同名伪组件或另引 UI 框架。
- 常规界面按 Family Office 的字体顺序使用 Outfit Variable（拉丁字符）与 MiSans（中文），当前带四套 MiSans 字重；系统字体按顺序回退。等宽内容使用 IBM Plex Mono。字体随打包资源提供，正文14px/约21px行高；间距、尺寸、圆角尽量使用 Tailwind/shadcn 工具类和 `--radius` 派生 token；卡片使用 `Card` 原生结构，轻边界/小阴影。年轻现代来自留白和层次，不用大面积炫彩、厚玻璃或过量动画。除 Electron 标题栏拖动等平台行为和官方主题变量外，不写大段自维护的视觉覆盖 CSS。
- 可见文案保持社交应用式克制：只保留导航名称、搜索、真实空态、技术状态和必要操作。不要把技术预览免责声明、范围说明、提示徽标、页脚口号或逐项解释堆进主界面；真实/未实现边界在文档、设置和可访问名称中表达，不用碎片化说明塞满画面。
- hover/focus/disabled/loading状态遵循 shadcn 组件与 token；所有可读文字包括空态/帮助/禁用/placeholder对有效背景≥4.5:1，焦点环清晰，主要触控/按钮目标约44px；为无障碍对组件源码做的尺寸/禁用对比度微调属于本地维护，不改变组件原生色板。动效使用组件的过渡并尊重 reduced motion。

## 3. Electron边界

- Main 管理窗口、固定服务健康请求和必要元信息；**S6 起**Main 也作为 token/WS 票据的唯一持有者，提供白名单路由、受控请求体/响应、单飞 refresh、取消与 realtime 传输；Preload 仅暴露窄方法（窗口控制、app info、按服务ID健康检查、受控 auth/chat/realtime 订阅），不暴露 Node/fs/shell/原始 ipcRenderer 或长期 token。
- `nodeIntegration=false`、`contextIsolation=true`、`sandbox=true`、`webSecurity=true`；渲染层仅加载本地构建产物或明确开发server，严格CSP（无任意脚本/unsafe-eval）、禁止任意导航/新窗口/权限申请。
- IPC验证本窗口可信主frame，参数仅声明的服务ID/窗口动作。Main映射受控地址与`/health/ready`，拒绝任意URL/路径/跨源，不跟随重定向，响应读取有界，同service并发有界且无无限等待队列；无自动重试。
- 开发和打包使用同一IPC健康路径，打包运行不依赖Vite proxy/server。无登录token或秘密进入renderer构建；未来身份保存策略另在S2冻结，不提前做万能IPC/文件权限平台。
- S6 的聊天 HTTP/WS 仍由 Main 发起，renderer CSP `connect-src` 不放宽；聊天路由/方法/query/size 白名单、可信 frame、renderer 主 frame reload/退出清理必须有负向测试。S6 不以关闭 `webSecurity` 或暴露原始 IPC 换取功能。
- Windows首版输出unpacked运行目录及可生成的portable预览包；不安装系统自启动。未签名包明确为开发预览，正式签名/多平台/自动更新不在本阶段冒领。

## 4. 验收

- 在真实Electron窗口验证D01–D05，截图、窗口控制、设置关闭/焦点、布局/对比度、控制台、退出资源。
- 每目标服务检查一次IPC→一次HTTP；真实后端不可用明确错误，不用fixture/mock证明后端就绪。可控HTTP fixture只用于独立IPC/渲染合同测试并单独标注。
- S6 真实聊天验收必须使用真实 Electron 与真实 Rust/PostgreSQL/Redis/NATS；控制 HTTP fixture 只验证 S1 IPC/安全壳，不冒充真实聊天业务。S6 Surface/状态/无头输入/虚拟列表/可访问性/恢复证据以 [Chat Design Freeze](chat-ui-design-contract.md) 和 `p1-react-chat` 为准。
- 验证非法服务ID/URL、非可信frame、Node不可见、任意导航/新窗口拒绝、CSP与打包离线加载。
- 执行typecheck/lint/tests/build、Electron smoke、Windows unpacked/portable打包与启动；命令/版本/产物哈希绑定证据。无Rust/Docker/真实依赖时对应K01/K04–K09仍blocked，不以桌面通过抵消。

依据：[精炼提示词](lean-design-prompt.md)、[骨架验收计划](p1-skeleton-acceptance-plan.md)、[开发规范](development-standards.md)。本合同允许先实现安全桌面壳与技术空态，不允许伪造聊天业务。
