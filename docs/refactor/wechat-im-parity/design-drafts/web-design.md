# Syncwave Phase 1 Web/Electron 服务设计草案

日期：2026-12-16；分支：`refactor`；角色：Web/Electron 服务 owner（设计阶段）；状态：**Phase 1 设计草案，供 lead 整合、修订并冻结；不是已冻结契约，不是实现，也不是验收结论。**

输入：[Phase 1 设计指令](../phase-1-directives.md)、[微信式基础 IM 执行计划](../../wechat-im-parity-plan.md)、[桌面 UI 合同](../../../engineering/desktop-ui-design-contract.md)、[Chat UI Design Freeze](../../../engineering/chat-ui-design-contract.md)、[研究 06 客户端交互](../research/06-client-ux.md)、[研究 04 文件/媒体](../research/04-files-media.md)、[研究 05 表情](../research/05-stickers-emoji.md)、[研究 08 环境注记](../research/08-environment-notes.md)、并行草案 [collaboration-design.md](collaboration-design.md)/[files-design.md](files-design.md)（未冻结，冲突由 lead 裁决）、G2 [联系人/群 UI 规格](../../../../openspec/changes/g2-contacts-groups/specs/contacts-groups-ui/spec.md)，以及当前 `syncwave-web` 的 Main/Preload/CSP/chat policy、TanStack Query/Zustand 约定、待发与协议实现和真实 Electron 测试现状。

**本文只写设计。** 没有修改业务代码、依赖、配置、OpenSpec、任务或其它设计草案；没有执行构建、测试、迁移或容器操作；没有运行任何新的 UI/安全/性能测试。文中的版本号、字段、API 形状、限额和阈值均为候选或对其它 owner 的要求，须进入 OpenSpec 并由 lead 冻结；文中“必须/将”是待实现义务，不是既成事实。界面截图、对比度和 E2E 结论均留给后续实现后的真实证据。

---

## 0. 结论摘要

1. **不换壳。** 现有标题栏、导航轨、消息工作区与聊天三栏保留；启用导航轨上已存在但 disabled 的“通讯录”，新增通讯录工作区（左联系人列表 + 右详情；390px 为单栏）。不新增路由运行时、不新开窗口、不引入第二套 UI/状态框架。
2. **权限与 UI 分工。** 联系人/申请/黑名单/群/置顶/收藏的业务规则全部在服务端；Web 只做请求、版本守卫、真实展示和窄 IPC。UI 不根据旧缓存预测权限，不伪造姓名、头像、在线状态、系统消息或成功结果。
3. **同步是集合的唯一入口。** 联系人、新朋友申请、黑名单、我的表情只读 `/sync` 页段。写操作成功后**不**用响应补丁权威列表；客户端在成功写入后触发并等待一个“从写入提交之后开始的完整枚举轮次”，仅在相关页段 `has_more=false` 后原子替换 Query 集合。失败、取消、非法页保留旧集合和旧进度；`reset_required` 也保留旧集合直到新轮次对应页段完整。这是本设计最重要的数据规则。
4. **版本显式、不静默。** 联系人/群/黑名单/置顶/收藏上 token v3/v4，共享 room after_change codec 会随之 reset；文件/图片/表情消息启用时 WebSocket 协议升 v3，服务端必须显式拒绝 v2 客户端，客户端也拒绝旧服务端。new client 不把缺少页段/字段的旧响应当空或当成功。实现按切片编译期望版本，最终目标为同步 token v4、WS v3（若收藏与文件同窗口交付则由 lead 冻结最终组合）。
5. **新消息类型。** 文本、图片、文件、表情内容类型沿用消息容器；图片/文件/表情的消息正文只含 `file_id` 的可校验规范 JSON，不含名称、大小、MIME、URL。待发记录扩展 `content_type`，重试沿用原 `client_msg_id` 和原内容，不自动续传。
6. **文件字节只走 Main 受控通道。** renderer 不持 access/refresh token、Files 读 grant、bucket/key/endpoint、对象 URL 或本机路径；Main 用用户会话向 Collaboration 取 30s 读 grant，再访问 Files。上传由 Main 用原生选择器选文件、流式、已知长度单请求上传；下载由 Main 保存对话框写盘；图片预览是 Main 返回的**有界安全位图字节**→renderer 内存 Blob URL。通用文件不在 renderer 内联预览。
7. **CSP 最小变更。** 只为图片预览把 `img-src` 从 `'self' data:` 扩为 `'self' data: blob:`；`connect-src`/导航/新窗/权限/CSP 其它指令、`sandbox`、`contextIsolation`、`nodeIntegration:false`、`webSecurity` 均不降级。Blob/自定义协议/临时文件三种方案的比较见 §4.6；临时文件路径方案否决。
8. **设计决定 UI 的“真实等待”。** 没有持久乐观更新；pin、群资料等有版本 HTTP 响应可直接按版本合并；联系人等无版本完整集合必须等待后续同步确认。期间用局部待确认状态禁用冲突动作并显示“正在更新…”，不把旧集合写成新事实；同步失败保留旧集合并给出真实重试。
9. **联系人/群/置顶/黑名单/收藏 UI 完整落地。** 通讯录、新的朋友、添加朋友、资料/备注/拉黑、黑名单管理；群信息/成员/管理员/禁言/转让/退出/解散/邀请；会话置顶排序。群资料只做名称与公告，群头像不做但保留 `Avatar` 槽位和后续受控文件通道接缝；不做免打扰。
10. **无批次资料 API 下的联系人呈现。** 公开资料仍通过现有 Identity 公开接口按需读取、按 user ID 缓存在 TanStack Query；只为可见/overscan 行读取，不在客户端把联系人全量资料拉到本地。联系人按服务端 `created_at` 倒序稳定显示，**不做**依赖所有显示名的字母排序（没有 Identity 批量/排序前不可做）。缺失资料显示“资料暂不可用”，不用 ID 拼假名。
11. **图片/文件/表情 UI。** 输入区增加附件与表情入口；上传进度/取消/手选重试；一条消息恰好一个文件，文件/图片/表情消息不带文字说明（协议没有 caption 字段），所以附件与文本分别发送，避免一次点击产生语义不明的多条消息。这是一个待 lead 确认的 UX 取舍（§9）。
12. **表情最小集。** 内置 Unicode emoji（客户端本地数据，无远端资源）、服务端个人收藏“我的表情”、仅本地的最近使用（按账号隔离，不写服务端）。M1 支持上传自己的图片成为表情、保存收到的 sticker 消息和取消收藏；不建 pack/商店/命名 custom emoji/iframe/GIF 搜索；是否允许保存普通 image 消息为表情待 lead 冻结。
13. **真实 E2E 前置固定。** 测试必须从普通 ACL 临时路径运行真实打包 Electron（保持 Chromium sandbox，绝不 `--no-sandbox`），连接真实 Identity/Collaboration/Realtime/Files/MinIO/PostgreSQL/Redis/NATS，双账号、同账号双设备、真实字节与撤销/过期。现有浏览器 mock/release 旧包不能作为证据。系统中当前没有 Web 实现或通过证据；详见 §6、§10。

---

## 1. 范围与非目标

### 1.1 本设计覆盖

| 域 | Web/Electron 范围 |
| --- | --- |
| 通讯录 | 导航/工作区、好友列表、新的朋友、添加朋友、联系人资料、私有备注、解除好友、加入/移出黑名单、黑名单列表 |
| 群 | 新建群时的好友选择、群信息面板、群名/公告、群成员分页、owner/admin/member、邀请、移除、禁言/解禁、全员禁言、转让、退出、解散 |
| 会话 | 置顶/取消置顶、置顶会话排序、真实只读/禁言/全员禁言原因、既有聊天与重连行为 |
| 消息 | `text/plain`、`image`、`file`、`sticker` 的历史/同步/WS/待发/气泡；消息操作；撤回；文件读取视图不可用时占位 |
| 文件 | 原生选择、流式上传、进度/取消/失败/显式重试、图片与文件消息发送、图片预览、通用文件下载、授权/撤销后的真实错误 |
| 表情 | Unicode emoji、我的表情（v4 `/sync`）、本地最近使用、上传图片成为表情、保存/移除收藏、从收藏发送 sticker |
| Electron | Main 路由白名单、Files 受控通道、grant 生命周期、账号切换/窗口生命周期清理、CSP、IPC 验证与测试 |
| 回归 | 登录/注册/过期、草稿/待发、空态、错误、重连、账号切换、置顶/已读/未读现有语义、已有 E2E 全量回归 |

### 1.2 明确不在本轮

- 通知/免打扰/本地通知/推送、消息搜索、语音视频与通话、回复/转发/@提及/群昵称/自定义角色、公开群/二维码/邀请链接、消息编辑、硬删除/仅我删除、消息转发。
- 群头像上传/读取、用户头像改为文件通道；不做群头像字段、假 URL 或不可用菜单。
- 打包/签名/自动更新/多平台发布、生产部署、提交/推送/归档。
- 不做新 UI 框架、新表单体系、新网络库、新正式实体缓存或通用执行引擎；不做第二套同步。
- 不在 renderer 实现 Files 服务逻辑、对象存储访问、授权签名、token 管理或任意 URL 代理。
- 不设计消息搜索、全站用户目录、模糊搜索、通讯录上传、从用户名直接建单聊/群（精确用户名只保留在“添加朋友”）。

### 1.3 遵循的 lead 冻结边界

- 好友/拉黑门禁、反向 pending 自动接受、拉黑原子解除好友/清备注/终结 pending 等均为产品策略，不在 UI 二次猜测；被拉黑方不获得“谁拉黑了我”。
- `/sync` 完整枚举联系人/申请/黑名单及其后的收藏；不新增 HTTP 列表权威读。群目录/摘要沿用现有同步与版本合并。
- 拉黑/解除好友不影响既有单聊历史与共享群；只阻止新消息/申请/新邀请。UI 不删除历史、不伪造系统消息。
- 群规则以服务端权限矩阵为准；群资料只 name/announcement；群头像后置；免打扰后置；撤回保留 P1 语义（发送者、可见且 active、幂等、无服务端时限、无管理员代撤、无物理删除）。
- 文件内容归 Files；消息只存 file_id 与必要业务引用；不向消息、同步或待发复制文件元数据。下载/预览授权由 Collaboration 签发 30s grant，Files 验签+Identity，不回调 Collaboration。
- `content_type` 固定为 `text/plain|image|file|sticker`，每条消息一个 file_id，规范 JSON；WS 协议 v3；token v3（收藏 v4）。
- Web/Electron 不改写服务规则、不降低安全边界、不把 token/grant 泄漏给 renderer。

### 1.4 当前 Web 基线（只读事实，不是新结论）

| 基线 | 当前事实 | 本设计影响 |
| --- | --- | --- |
| 壳/导航 | `desktop-shell.tsx` 已有“消息/联系人”导航，联系人 disabled；`ChatWorkspace` 使用 rail + 会话栏 + 主区 | 启用通讯录并增加第二工作区，不加窗口/SPA |
| 缓存 | 正式实体在 TanStack Query；Zustand 持有会话/房间选择/草稿/待发/连接 | 新实体继续只用 Query；只新增局部 UI/上传状态 |
| HTTP/WS | Main 代理 JSON 请求（64KiB 请求/2MiB 响应/15s），SSE 不适用；WS 由 Main 持有并转发有界字符串帧；协议 v2 且只认 `text/plain` | 新课程扩展白名单与 protocol v3；文件字节另设窄 IPC |
| CSP | Main 与 `index.html` 均为严格策略，`img-src 'self' data:`、打包 `connect-src 'none'` | 仅计划 `img-src ... blob:`；须安全审核和回归 |
| 待发 | `pending.ts` 固定 `contentType:'text/plain'`；IndexedDB `syncwave-chat` v1 存账号/房间/client_msg_id | 记录结构加性扩展，旧记录兼容；元数据不入 pending |
| 群 UI | `members-dialog.tsx` 是 owner 管理成员的 Dialog；无 admin/公告/转让/解散 | 升级为群信息 Sheet；旧测试按新入口更新，不删安全断言 |
| 文件 | 没有 Files 服务/通道、没有文件控件；当前只有头像首字母 fallback | 新增独立 `files` IPC 命名空间，见 §4 |
| 测试 | 有真实 Electron/真实后端 E2E 与 policy/security/protocol/pending/sync 测试；工作区 ACL 需从普通 ACL 临时路径运行打包包 | 所有新测试沿用同一严格环境与现有优先回归 |

---

## 2. Surface、导航与流程

### 2.1 壳层与工作区

- 导航轨保留“消息”“通讯录”；启用通讯录。工作区切换是本地 UI 状态，不重建 WS/Query/会话，不卸载连接。建议放在 account/generation 隔离的局部 UI store；不把工作区写进正式 Query。
- 消息工作区仍为 current ChatWorkspace。通讯录工作区沿用三栏视觉：导航轨 + 约 280px 联系人/入口列表 + 弹性详情区。390px 为单栏：列表 → 详情，提供返回；保持列表滚动位置和键盘焦点语义。窗口最小仍为 960×640，390px 只是 renderer 响应式检查。
- 连接状态/手动重连目前只在 ChatPanel 顶部。通讯录工作区不能让离线用户失去“重新连接”，因此将现有 ConnectionStatus 演示逻辑抽成同一组件，在两个工作区头部复用（不自造第二套连接状态机）；WAV 重连、终态 4401/1008 的现有语义不回归。
- 会话/通讯录切换时选择状态合理保留或按组件卸载清理均可，但必须满足：退出登录/切换账号时全部清空；不把旧账号的查询、弹窗、选中项、上传任务带入新账号。
- 设置 Dialog 继续提供退出登录；不做新设置页、不做阶段/范围徽标。

### 2.2 Surface 清单

| ID | Surface/入口 | 内容与主要动作 | 关键约束 |
| --- | --- | --- | --- |
| U01 | 主导航/工作区 | 消息 ↔ 通讯录；连接状态与手动重连 | 不重建会话；不伪造在线状态；不新增第三工作区 |
| U02 | 通讯录 | “新的朋友”“添加朋友”“黑名单”入口 + 好友列表（按添加时间倒序） | 入口始终可达；好友列表和申请数只在完整 `/sync` 页段后显示；空态只在完整确认后出现 |
| U03 | 新的朋友 | 收到/发出待处理申请；接受/拒绝/取消申请；附言、公开资料、时间 | 只显示服务端返回的 pending；无历史记录/无过期倒计时；操作后等待同步确认 |
| U04 | 添加朋友 | 精确用户名输入 → 查找 → 受控公开资料 → 可选附言 → 发送；显示服务端 outcome | 只走现有 Identity 精确查找；不提供用户目录/模糊搜索/通讯录上传；查找失败不造假用户 |
| U05 | 联系人资料 | 显示名/备注优先、用户名、公开资料；备注编辑；发消息；添加朋友；解除好友；加入/移出黑名单 | 关系相关动作只在联系人/申请/黑名单集合已完整时按真实状态呈现；当前好友才可“发消息”/备注；资料缺失不拼假名 |
| U06 | 黑名单 | 当前用户的黑名单列表；移出黑名单；行内公开资料 | 只有 owner 可见；解除不恢复好友/备注/pending；“可重新添加好友”的文案如实说明 |
| U07 | 新建会话（改） | 从完整好友集合选择：单聊选一人，群聊选多人+群名；不再按用户名任意建会话 | 只允许真实好友；列表加载/失败/空态；创建使用服务端 RoomDetail；失败不造假会话 |
| U08 | 会话列表/置顶 | 会话行主按钮 + 独立菜单按钮；菜单“置顶聊天/取消置顶”；置顶图标与排序 | 服务端成功后按版本更新；不改未读/已读事实；无免打扰/无第二分组 |
| U09 | 会话信息/群信息 | 群聊打开群信息 Sheet；单聊打开联系人资料 Sheet；显示名称、公告、成员、实际可执行操作 | 权限矩阵服务端裁决；无假头像/假系统消息；成员列表按 acl_version 一致性加载 |
| U10 | 群管理 | 群名/公告编辑、邀请好友、成员分页、管理员任免、禁言/解禁、全员禁言、转让、退出、解散 | 危险动作确认；版本冲突刷新后再由用户决定，不自动旧版本重试；owner 约束真实呈现 |
| U11 | 消息气泡 | 文本、图片、文件、表情的客户端安全呈现；撤回墓碑；文件不可用/加载失败占位 | 文件元数据来自 Files 读取视图，不写入消息；未知/畸形内容安全占位；不显示原始 JSON |
| U12 | 消息操作菜单 | 自己的已确认未撤回消息：“撤回”；表情消息：“添加到我的表情”（已收藏/不可用时按真实状态） | 操作菜单常驻可聚焦触发（不仅 hover）；pending 不提供撤回；Menu 通过 Portal 渲染 |
| U13 | 图片预览 | 图片消息/表情图片的 Dialog 预览；保存图片（图片消息）；关闭/Escape/焦点返回 | 只对 Files 确认为安全位图的 image/sticker 预览；不内联 PDF/HTML/SVG；原图仅用户打开时加载 |
| U14 | 输入区与附件 | 原生选择图片/文件、上传进度、取消、失败重试、就绪后“发送图片/文件消息”；文本发送保持不变 | 一消息一 file_id；附件消息无 caption；上传未就绪不能发送；不自动重试/续传；房间切换和账号切换清理 |
| U15 | 表情选择器 | 最近使用、我的表情、Unicode emoji 分类/搜索、添加表情（上传）、移除收藏 | 仅本地数据 + 服务端收藏；不显示不存在的 pack/商店 tab；焦点、IME、账号隔离 |
| U16 | 状态与确认 | 加载/空/错误/权限/冲突/离线/文件不可用；破坏性操作的 Dialog 确认 | 真实状态优先；不用颜色作为唯一表达；危险操作有确认和真实结果；无 toast 库 |

### 2.3 通讯录流程

**入口与列表**

- 通讯录列表顶部固定三个入口：“新的朋友”“添加朋友”“黑名单”，下方为“好友”。入口不是好友列表项，不占用好友空态判定。
- 好友列表读取 `/sync` 的 `contacts` 页段完成后的完整集合。首次加载在页段完成前显示“正在加载通讯录…”，不显示部分页，也不显示空态。已有完整集合后再次枚举期间保留旧列表；页段完成才替换。
- 排序固定为 `created_at DESC`，`created_at` 相同用 user_id 倒序；不按显示名排序（Identity 无批量/排序 API，用户资料按需读取）。同一排序用于联系人列表；列表是虚拟化的，仅可见行和少量 overscan 行发起 Identity 公开资料查询，不让全量联系人资料集中进内存。行上资料异步加载/失败占位；点击行不必等待资料即可打开资料页。
- 列表行：头像 fallback + `remark || display_name || username`；若仅有备注而公开资料尚未加载/失败，仍可显示备注，详情区显示资料加载/失败。显示名缺失时绝不显示雪花 ID 伪装成名字；用“资料暂不可用”/“加载中…”等真实占位。用户头像不使用 `avatar_url` 外链（CSP 不允许任意 URL，且没有受控用户头像通道）；当前使用首字母 fallback。
- “新的朋友”未处理数量只在申请页段完整且没有待确认的申请集合写入时显示；材料不足时不展示数字，只显示入口文字。数字以可访问名称表达（如“新的朋友，2 条待处理申请”），不只靠颜色。

**新的朋友**

- 数据仅来自 `friend_requests` 页段当前待处理记录；按方向分队：目标为当前用户显示“接受”“拒绝”，发起者为当前用户显示“取消申请”；附言为普通文本，按文本渲染。
- 资料按需从 Identity 公开接口读取，失败显示“资料暂不可用”但按钮可按申请 ID 操作，不伪造头名或状态。请求上没有“已过期/已读/倒计时”。
- 操作 UI：点击后按钮 disabled/aria-busy，显示进行中；服务端成功后进入“等待同步确认”待确认态，相关按钮保持 disabled，触发并等待申请/联系人页段的新轮次。确认后行以完整集合为准消失/变为好友；失败保留旧集合，显示映射后的真实错误；409 不自动重试旧动作，触发同样同步刷新。
- 分组和排序按 `created_at DESC`、id 倒序。空态“暂无新的朋友”只在完整页段后出现；加载失败不显示空列表。

**添加朋友**

- 表单：用户名（与现有相同字符集约束）+“查找”。不展示“用户列表”“推荐”“联系人上传”“模糊搜索”。查找通过现有 `GET /v1/users/by-username/{username}`；未找到、非法输入、服务不可用分开映射；不能把自己作为目标。
- 查找到后显示公开资料、可选附言（服务端上限 200 字符；空串可省略），按钮“发送好友申请”。不把备注/黑名单信息写入对方资料；如果当前用户自己的黑名单里已有目标，则禁用发送并显示“你已将对方加入黑名单”，解除后再申请。无法判断对方是否拉黑了你时，失败只显示通用错误。
- 发送结果以服务端 `outcome`（`pending`/`accepted`/`already_friends` 等冻结字段）呈现，不用本地关系状态替代；随后等待申请和联系人页段完整刷新。重复点击/并发操作禁用；pending 中显示真实进度。成功后不在本地创建“假好友/假申请”。
- 精确用户名只保留在添加朋友，不再作为新建单聊/群的入口。

**联系人资料**

- 可从通讯录列表、消息气泡/会话信息（单聊）、群成员资料打开；通讯录中打开的桌面形式为右侧详情，窄屏/会话 Sheet 中为同一内容组件。显示公开资料、备注编辑、发消息、解除好友、加入/移出黑名单、添加朋友；不自动加载或展示非公开字段。
- 关系动作的状态来源是完整的 `contacts`/`friend_requests`/`blocks` 集合：
  - 已拉黑（我的黑名单）：显示“已加入黑名单” + “移出黑名单”；不显示添加/发消息。
  - 好友：显示“发消息”“备注”“解除好友”“加入黑名单”。
  - 有发出 pending：显示“好友申请已发送”（可引导去新的朋友取消）；有收到 pending：显示“对方已发送好友申请”并可去处理；不显示假计数。
  - 其他：显示“添加朋友”“加入黑名单”。
  - 关系集合尚未完成：显示“正在确认联系人状态…”而不是猜测某个关系；失败显示“无法确认联系人状态”+重试。资料的字段加载与关系加载是独立状态；资料失败不妨碍按 user_id 操作。
- 备注 Dialog：输入上限 60 字符，空字符串清除。保存禁用重复点击；服务端成功后不直接覆盖 Query 的备注/TanStack 数据，进入待确认并等待 `contacts` 页段完成；失败保留输入并显示错误。成功确认后联系人列表和所有显示处按备注优先规则更新。备注仅当前用户可见，不写 Identity，也不显示在对方资料。
- 解除好友：危险确认文案（§5.6），服务端成功后等待 `contacts` 页段完整轮次；待确认期间此人的资料/单聊 composer 不可继续发送或再执行关系动作；确认后从通讯录消失，历史保留，单聊只读。失败不显示成功，不删除历史。单聊历史读取、群成员关系、共享群不受影响。
- 加入黑名单：可对好友或非好友执行；危险确认说明“会从通讯录移除、不能发好友申请/新单聊；已有群聊与聊天记录保留”。成功后等待 `contacts`+`friend_requests`+`blocks`（按实际影响）完整轮次；解除好友/清备注/终结申请由服务端完成。待确认期间禁用新的关系动作和单聊发送；确认后黑名单列表出现目标、旧单聊变只读。被拉黑方不会收到显式“被拉黑”提示，也不显示“谁拉黑了我”。
- 解除黑名单：只删除自己的 block，不恢复好友/备注/pending。成功后在 `blocks` 完整轮次确认前保持待确认；确认后从黑名单移除；资料页可按真实关系显示添加/已是好友状态。解除后仍需重新申请好友。
- 发消息：仅真实好友可用。已有 direct 房间则打开；没有则用现有 `POST /v1/rooms` 创建真实 direct 并打开服务端返回的房间。若服务端返回已存在房间，使用该真实房间；失败不创建本地假会话。旧直接会话的好友关系按服务端迁移语义处理。

**黑名单管理**

- 入口“黑名单”只列当前用户的 `blocks` 完整集合；行显示按公开资料解析的名字、可选身份信息、加入时间，以及“移出黑名单”。资料失败显示占位但保留移出操作。
- 被 block 的用户不会出现在别人的黑名单列表；客户端不调用或展示 block 状态给对方。黑名单列表加载/空/错误/重试与好友列表同规则；计数不作为新入口要求。
- 被拉黑对象的群成员身份、群聊和历史不因 block 改变；UI 不隐藏其在共享群中的真实存在。

### 2.4 群与新会话

**新建会话**

- 将 `new-room-dialog` 从“按用户名查找用户”改为联系人选择器：只读完整好友集合，好友选择列表与通讯录同虚拟化/资料策略；单聊模式必须且只能选 1 个好友；群聊模式必须填 1–60 字符群名并至少选 1 名、最多 499 名好友。未选或集合未完成时禁用创建。好友集合加载/失败/空态真实显示，不提供任意用户名输入。
- 创建后使用服务端返回的 RoomDetail，按现有房间摘要版本规则合并并进入会话；失败保留 Dialog 错误，不添加本地假房间。群创建允许的初始成员由服务端再次核对当前好友关系；客户端选择只是入口，不是授权。
- “精确用户名添加”仍留在 U04，不做 `POST /v1/rooms` 的用户名直建路径。

**群信息（Sheet）**

- 群聊头部使用现有“成员”入口升级后的“群信息”；打开右侧 Sheet（390px 全屏）并同时/次序加载：
  - `GET /v1/rooms/{id}` 的真实 RoomDetail（名称、公告、member_count、profile_version、acl_version、自身角色/禁言/关闭状态等）。
  - `GET /v1/rooms/{id}/members` 第一页（带顶层 `acl_version`），后续按 cursor 加载。
- Sheet 分节（不新增 Tabs）：群资料、成员、邀请、管理（全员禁言/退出/解散），不做假头像、假系统提示或阶段说明。名称/公告以服务端为准；加载失败显示错误+重试，不显示假空公告。群头像槽位只使用 `Avatar` fallback（群名首字或 `Users` 图标）；不提供上传/修改头像。
- 群资料编辑（owner/admin）：
  - 名称 1–60 字符、公告 0–500 字符；至少修改一项；只提交实际改变的字段和当前 `expected_profile_version`；字段以文本保存，不做 HTML。
  - 成功响应 RoomDetail 按 §3.4 版本守卫合并；不生成消息、不推进未读/最近活动、不改群成员。失败保留用户输入与错误；409/版本冲突后必须由用户选择载入最新内容/重试刷新，不能自动以旧版本再次提交。若编辑期间同步推进了 `profile_version`，标记冲突并禁用保存，不直接覆盖草稿。
  - direct 房间不显示群资料编辑/群管理入口；群专用错误码不暴露给普通用户。
- 成员列表/角色：
  - 每行显示按公开资料解析的名字、`群主`/`管理员` 文本 Badge、当前禁言状态/到期时间（只用服务端 `muted_until`，不做本地倒计时）。自己的行显示“你”。
  - 服务端角色为准：owner/admin/member；未知/异常 role 按最低权限展示，不自行提权。操作菜单按权限矩阵显示，服务端始终最终裁决。
  - 翻页期间若响应顶层 `acl_version` 与已收集页或当前房间不一致：丢弃本地已收集页、禁止基于旧列表的管理动作、刷新房间摘要+成员第一页；不混合不同 acl 版本的成员。成员列表失败/重试/加载更多/满 500 人状态真实显示。
  - 邀请：任意 active 成员可邀请自己的好友。邀请器只从完整好友集合选择（每次一个目标），好友集合未完成/失败不能伪装为空；目标已在群、满员、非好友等由服务端返回并展示映射后的真实错误，不本地插入假成员。成功后刷新成员第一页/房间详情并显示待确认状态。
  - 任免管理员：owner only；对非 owner 成员“设为管理员/取消管理员”。使用成员 `expected_epoch`，等待服务端结果/刷新；不自动提升自己、不提供 owner 通过此接口授予。
  - 禁言/解禁：owner 可对 admin/member，admin 仅可对 member，owner 不可被禁言；使用成员 `expected_epoch`。M1 保留现有“禁言 24 小时/解除禁言”的固定预设（若要提供多档时长，须显式设计并验证服务端时长语义）。成功后显示服务端结果。被禁言者只禁止新消息键，已发消息 ACK 不受影响。
  - 全员禁言：owner only；使用 `expected_acl_version`，确认后提交 `mute_all`；普通成员 composer 禁用并显示“全员禁言中”，owner/admin 发送权按服务端矩阵。它是群级设置，不与免打扰/个人禁言混用；UI 不提供免打扰。
  - 转让群主：owner only，目标为 active 非 owner 成员；确认 Dialog 写清“你将成为普通成员，对方成为群主”；用 `expected_acl_version`。成功后以 RoomDetail 刷新自身权限和成员操作；目标旧禁言按服务端语义清理。失败/冲突不自动重试。
  - 移除成员：owner/admin 按矩阵；自移除视为退出但 UI 在他人行上不提供“移除自己”，owner 的退出入口单独禁用。确认 Dialog 写明后果；成功后刷新成员/详情。
  - 退出/解散：非 owner 可退出，owner 无“退出”可执行路径，提示“需先转让群主或解散群聊”；owner 可解散。两者成功后都需等待一次 post-mutation `/sync` 轮次，以 `room.removed` 控制事件/目录完整收敛；期间关闭 Sheet 可回到列表但会话被禁用、显示“正在更新…”。解散对成员不可恢复，文案明确。不得凭客户端预测删房间；同步失败保留旧数据/显式错误，不伪造成功。
- 成员资料：点击成员行打开同一 Sheet 内的资料子视图（不叠加第二个大 Dialog）；返回后焦点回到成员行。资料子视图仅在用户有当前可见权限时显示；可发起添加好友/拉黑等真实动作（不存在于非好友时只显示“添加朋友”/黑名单路径），不在群成员列表里暴露别人拉黑状态。

**群只读/禁言状态**

- 单聊：只有关系集合完整且真实好友时允许新消息；当前用户自己 block 了对方则显示“你已将对方加入黑名单，无法发送消息。”；不是好友时显示“你们当前不是好友，无法发送消息。”并提供“添加朋友”路径。关系集合未完成/同步失败时显示“正在确认联系人状态…”并禁用发送，宁可等待也不假装可发送。关系为其他设备的真实变化时，在下一次同步后收敛。
- 群聊：群解散/被移除/退出后不得继续显示可发送状态；已被移除/无成员关系时以同步控制事件/`room.removed` 为准；个人禁言、全员禁言分别显示真实原因；owner/admin 不受全员禁言限制仅由服务端角色矩阵决定。UI 不把免打扰当禁言，不本地倒计时禁言。发送接口返回 `room_not_member`、`muted`、`mute_all_active`、`friendship_required` 等时显示稳定真实错误，触发同步/刷新，不自动重试旧请求。

### 2.5 会话列表、置顶与现有聊天

- 会话行拆成“主选择按钮 + 独立菜单触发按钮”，避免嵌套按钮；菜单触发始终可聚焦/可点击（hover 可出现，但不能 hover-only），使用 DropdownMenu + Portal。菜单仅提供“置顶聊天/取消置顶”；已置顶项切换为“取消置顶”。不移入免打扰、不新增分组/标签页/通知设置。
- 排序：`pinned DESC`，然后 `last_activity_at DESC`，再按 ID 稳定倒序。置顶/取消只在服务端响应且版本守卫通过后反映；pending 时禁用重复操作；失败保留旧状态并就地显示错误。不改变未读/已读/`last_activity_at`/消息序列。再次加入群的新 `membership_epoch` 默认未置顶，不能拿旧 epoch 的置顶覆盖。
- 行内 Pin 图标有可访问文本/名称；未读点保留现有语义，不只靠颜色。选择会话在重排后保持，键盘焦点不因重排丢失。
- 现有 Login/注册/错误/草稿/待发/长历史虚拟列表/已读/撤回/重连/同步 reset 全部回归。现有 composer 的 Enter/Shift+Enter/IME 组合逻辑保留；新增按钮有明确 `type="button"`，不触发隐式发送。
- 撤回入口：现有“自己的每条消息旁常驻撤回按钮”改为消息操作菜单中的“撤回”，以匹配更多操作与减少拥挤。仅 own、已确认、未撤回、服务端允许时出现；pending/他人消息不出现。不显示本地时限/倒计时；资格由服务端最终决定，失败保留原文并显示错误；成功由响应/`message.updated` 的版本合并为“消息已撤回”。不弹本地确认（按现有 P1 与调研建议）；若 lead 后续把撤回纳入必须确认的破坏性动作，仅需在菜单动作后加同一 Dialog，不改变数据规则。撤回沿用无服务端时限，不为 UI 制造“窗口”。
- 未读/已读、消息与房间的 WS 合并、after_change/恢复、重连保持现有合并规则，不改新语义。

### 2.6 消息、附件与输入区

**消息渲染与类型**

- 消息列表仍使用官方 Message/Bubble/Avatar 组合和虚拟列表；新类型不另造一套消息组件。
- 渲染前必须先判 `recalled_at`：撤回的消息只显示“消息已撤回”，不解析/不请求其文件元数据/不显示图片/文件卡/下载/菜单；收到撤回更新时关闭该消息的预览、取消在途读取并清除该消息的文件读取视图。`content_type` 保留只用于事实展示/校验，不泄漏旧内容。
- 已知类型处理：
  - `text/plain`：保持现有文本渲染；不解析 JSON、不解释 HTML/URL。
  - `image`：气泡内是受控缩略图/占位，不直接加载原图；点击打开预览 Dialog；文件元数据异步从 Files 读取视图获取，不在消息内保存。没有安全位图元数据或读取失败时显示不可用占位，不显示假缩略图。
  - `file`：文件卡（名称、大小、类型/来源由 Files 元数据；不自己推断扩展名/MIME），显示真实下载动作；不内联/不自动打开；仅安全位图可在预览中查看，`file` 消息不因元数据是图片就自动改为图片消息。
  - `sticker`：紧凑图片表情；使用安全位图缩略图/占位；点击后可预览；菜单提供“添加到我的表情”（已确认收藏/不可用按真实状态显示）。
  - 未知/畸形内容：若 HTTP 历史/同步返回无法识别的 `content_type` 或畸形文件 JSON，保留消息行但显示“暂不支持的消息/消息内容无法显示”安全占位，不把 content 当文本、不输出原始 JSON/HTML，不请求 Files；WS 解析仍严格，不静默忽略帧（见 §3.7）。
- 文件元数据加载中/网络错误/权限不可用要分开：加载中显示真实占位，不显示假名称；网络/依赖错误可手动“重试”；文件不可用/无权限只显示“文件不可用”，不诱导无意义重试。具体错误码映射见 §5.4。
- 消息菜单：own 已确认未撤回显示“撤回”；sticker 消息显示“添加到我的表情”（不可用/进行中如实禁用）；菜单触发不只在 hover 出现，Portal 渲染避免被虚拟列表裁切，关闭后焦点回到触发点。pending 消息只显示其现有重试/移除状态，不提供服务端动作。
- 消息发送仍走现有 `client_msg_id` 幂等 + pending（HTTP）路径；WS 仍用于行内事件/持久 ACK 等既有流程，renderer 不需要发起 WS 业务帧。重试必须发送完全相同的 `content_type` 与 `content` 字节；`message_conflict`/server 拒绝失败保留真实错误，不自动构造新键/新内容重发。

**输入区与附件**

- 现有文本输入、草稿、发送、Enter/Shift+Enter/IME 保持不变。新增两个入口：“添加图片/文件”（原生文件选择）和“表情”（Popover）。输入框不接收任意路径/URL；文件选择与上传由 Main 执行。
- 一次只允许一个在输入区等待/上传的附件，避免多附件与“一消息一 file_id”造成不明发送语义；不同消息一条一个附件。附件状态：
  - `上传中`（进度百分比/字节，可取消）→ `处理中`（字节发完但 Files 未返回 ready；不得提前显示可发送）→ `已就绪`（Files 201 的 FileView，可发送/移除）或 `失败`（可重试/移除）或 `已取消`（移除，不发送）。
  - `目标`：图片（发送为 `image`）、文件（发送为 `file`）、表情上传（仅用于加入我的表情，不直接发送）。图片目标仅当 Files 返回确认的安全位图类型才允许发送；否则显示真实“所选文件不是可用图片”并移除/重选。文件名/大小来自由 Main 从 Files 返回的 FileView；未就绪前不得用猜测值。
  - “发送图片消息/发送文件消息”按钮属于附件卡，不把输入框文字一并发送：M1 消息内容类型没有 caption，附件消息不带文字。输入框文字仍由原发送按钮单独发送，避免一次点击产生两条语义混合消息。此 UX 取舍列入 §9 待确认。
  - 上传中/未就绪时不能发送附件；附件成功创建 pending 后，该附件卡从输入区移除（pending 行只按 file_id 显示，不携带元数据）。pending 仍在本地 IndexedDB；发送失败/待确认按现有行内重试/移除，不自动重发；文件不可用或冲突的服务端错误直接显示。
  - 取消/失败/重试：取消终止 Main 上传，移除附件卡；失败显示稳定错误；重试是用户显式动作，由 Main 重新上传并得到**新 file_id**，不续传、不自动重试、不把旧客户端结果拼进新尝试。上传已成功但未发送的 file 在 Files 侧按未绑定宽限处理，UI 不声称服务端已清理。
  - 房间切换：取消该房间在途上传并清理未发送附件卡（不跨房间发送）；账号切换/退出/窗口关闭/主 frame 重建：Main 取消所有上传/下载/读取，renderer 清空任务、附件卡与文件视图。失败不静默跳到另一房间。
  - 只读/禁言/无权限/全员禁言状态：与文本发送共用同一 composer 约束；被禁用的入口用文本说明真实原因，服务端仍最终裁决。排队/拖拽/粘贴文件 M1 不做（避免泄露本机路径和扩大输入面）。

**图片预览与下载**

- 图片预览使用现有 Dialog；打开时只加载该消息图片的授权原图（或已授权缩略图→用户操作再取原图）。预览 loading/失败/权限不可用分开；Escape 关闭、焦点陷阱、关闭后焦点返回缩略图触发点。预览不内联 HTML/PDF/XML/SVG，不执行外部导航。
- 图片消息预览提供“保存”动作（用户点击→Main 打开系统保存对话框→Main 经授权写出字节）；成功/取消/失败真实显示，不伪造“已保存”，不显示路径给 renderer。sticker 默认不提供文件保存（通过“我的表情”管理）；如 lead 要求再加，须先冻结文件保存语义。
- 通用 `file` 卡片提供“下载/保存”；点击后 Main 弹出保存对话框并写入用户选择路径。下载使用一次 Main 授权读取、不把字节/URL 交给 renderer、不自动打开文件、不启动默认程序、不信任元数据/标题里的路径。取消/失败不成功；不覆盖用户未确认的路径。
- 图片/文件视图失效、撤回、退出账号或群成员周期变化后，取消该视图在途读取；已显示在 renderer 内存/Blob 中的内容只能由 UI 移除（不是服务端擦除证明）。服务端新请求拒绝由 Main 每次重新取 grant 保证；30s grant 窗口和已开始字节流的边界不向用户承诺为“即时撤销”。

**表情**

- 输入区“表情”打开 Popover：含“我的表情”（仅 v4 页段完整时作为真实集合显示；“添加表情”入口）、“最近使用”（本地）和内置 Unicode emoji（分类/中文搜索/网格）。不存在的 pack/商店/自定义命名目录不显示空 tab；不加载外部 CDN/GIF 服务/iframe。
- Unicode emoji 数据随应用静态提供（构建期生成或经批准的数据文件），不运行时网络获取。最近使用对 emoji 记录选中/插入值，对图片表情记录 file_id；最多约 27 条、去重、最新在前、按账号隔离、不同步；本地存储不保存文件元数据/字节/路径。当前账号退出/切换后不显示其他账号最近；持久数据按账号键保留与否由实现按本节边界处理（建议持久但按账号隔离，详见 §3.10）。
- 我的表情：来自 v4 `sticker_favorites` 完整集合；缩略图/元数据按可见项从 Files 读取（授权上下文 `sticker_favorite`）。支持“添加表情”（本地图片→Main 上传 purpose=sticker→成功后调用收藏 API→等待 v4 页段确认）和从已收藏项发送 sticker；移除收藏需确认并等待 v4 页段确认。上传/收藏/同步失败分开显示，不能把“上传成功”当作“已收藏成功”，也不能在收藏未确认前显示为可发送的新收藏。
- 保存收到的 sticker：在 sticker 消息菜单“添加到我的表情”调用 Collaboration 收藏 API（带 source_message_id + file_id）；成功后等待 v4 页段确认，在“我的表情”出现前不显示假收藏。已收藏由完整集合判断；未加载/集合陈旧时显示操作执行中/刷新，不伪造“已收藏”。已收藏表情在原消息撤回/离群/退群/解散后仍按服务端收藏关系可读；取消收藏后新读取拒绝。
- 最近使用中的图片表情不在我的表情时：发送仅按服务端当前事实（owner 或活跃收藏）决定；服务端拒绝时显示真实错误，不从最近列表偷偷转成图片消息。失效项可在最近列表中表现为不可用并由用户移除；UI 不保留假缩略图。
- “上传自己的图片成为表情”流程不创建消息；若 Files 上传成功而收藏 API/同步失败，不显示假收藏，保留下来的临时 file_id 并不自动发送。上传目的只能是 `sticker`，由 Files 做位图/大小校验。是否允许从普通 image 消息保存为表情不在默认范围（§9）。
- 群头像只在后续切片通过同一 `Avatar` 槽位和 Files `room_avatar` 契约接入；本切片无上传菜单、无占位字段、无假头像。

### 2.7 既有行为回归清单

- 登录/注册/刷新/过期、设置、退出登录、账号切换仍按现路径；AuthGate 卸载整个工作区时新的局部 UI store 必须清空。
- 房间创建从用户名搜索改为好友选择是**预期变更**，不是放宽安全：旧路径的任意用户建单聊/群 UI 必须移除；相关测试改为先建立真实好友关系，再验证同样断言。不得通过删除安全断言让旧测试变绿。
- 消息文本、草稿、待发、已读/未读、撤回、WS 实时、重连、同步 reset/恢复、长历史虚拟列表、健康检查/设置、窗口控制、无假消息/无假空态全部覆盖。现有 ConnectionStatus 的重连按钮在通讯录可见；4401/1008 等终态语义不回归。
- 全局内存/连接/Blob URL/计时器必须在 logout、会话过期、窗口关闭、navigation/reload 时清理；Query 清理规则沿用现有 `chatSession.stop()` 并扩展新 key。
- 会话/联系人切换不清空另一个工作区的 Query；不重建连接；不增加新 SPA、新窗口、新路由管理器。

---

## 3. 数据与状态合同

### 3.1 归属总表

| 数据 | 归属/唯一权威缓存 | 规则 |
| --- | --- | --- |
| 联系人、申请、黑名单、收藏集合 | TanStack Query（`/sync` 完整页段发布） | 不能用无版本 HTTP 列表/写响应补丁覆盖；失败保留；完成页段后原子替换 |
| 用户公开资料 | TanStack Query `chatKeys.profile(id)`，服务端 Identity | 按需读取、按需缓存；只读可见行；失败不假名；不是关系事实 |
| 房间摘要/目录 | TanStack Query `chatKeys.rooms` | 版本字段逐项守卫；WS/HTTP/sync 合入同一缓存 |
| 消息与历史 | TanStack Query `chatKeys.messages(roomId)` | 按 room_seq/version 合并；WS 与 HTTP 历史同一缓存；保留 pending 对账 |
| 群详情/公告 | TanStack Query `chatKeys.roomInfo(roomId)` | 服务端读取视图，版本守卫；公告只来自该视图；不单独做第二房间目录 |
| 群成员页 | TanStack Query `chatKeys.members(roomId)` | `acl_version` 守卫；不同版本不混页 |
| 文件元数据读取视图 | TanStack Query，以消息/favorite 上下文为键 | 非正式消息实体、不可写回消息/待发/本地库；无授权就不可读；清除规则见 §3.8 |
| 文件字节/Blob URL | Main 传输 + renderer 组件内存 | 不入 Query、不持久化、不跨账号；用完 revoke |
| 待发记录 | Zustand（展示）+ IndexedDB（持久）；不是服务端权威实体 | 加性扩展 content_type，不存文件元数据/路径/字节 |
| 当前工作区/选中项/弹窗/菜单/守卫 | account/generation 隔离的局部 UI 状态 | 不是正式实体缓存；退出/切换清理 |
| 上传任务 | Zustand 局部任务 + Main 状态 | 不持久化、不进入 Query；账号/房间生命周期清理 |
| 最近使用 | 本地按账号存储 | 不与服务端同步，不存元数据/字节/路径 |
| access/refresh token、service credentials、Files read grant | 仅 Main 内存 | renderer、本机日志、DOM、URL、普通 IPC 均不得获得 |
| `/sync` token、after_change cursor | renderer 持有的会话内不透明值（现状） | 非 bearer 凭据、绑定身份/设备/会话；不写本地库；失败/切换即丢弃；不赋予文件读取能力 |

### 3.2 Query key 与数据类型（候选冻结）

以下 key 以现有 `chatKeys` 命名空间扩展；所有 key 仍受 `chatSession.start/stop` 的 `removeQueries({queryKey:['chat']})` 管理。最终字段名由 lead/Collaboration 冻结。

```ts
// 现有保留
chatKeys.rooms                               // Record<roomId, RoomSummary>
chatKeys.messages(roomId)                    // RoomMessagesData
chatKeys.members(roomId)                     // MembersData（扩展 aclVersion）
chatKeys.profile(userId)                     // UserProfile

// 新增/扩展
chatKeys.contacts                            // ContactView[]（完成页段后）
chatKeys.friendRequests                      // FriendRequestView[]
chatKeys.blocks                              // UserBlockView[]
chatKeys.roomInfo(roomId)                    // RoomInfoData（公告/member_count/版本）
chatKeys.stickerFavorites                    // StickerFavoriteView[]（v4）
chatKeys.fileViewMessage(roomId, messageId, fileId) // FileViewData
chatKeys.fileViewFavorite(fileId)            // FileViewData
```

候选视图：

```ts
type ContactView = { user_id: string; remark: string | null; created_at: string };
type FriendRequestView = {
  id: string; requester_id: string; target_id: string; message: string;
  status?: string; created_at: string; // 仅 pending 进入同步集合
};
type UserBlockView = { user_id: string; created_at: string };
type StickerFavoriteView = { file_id: string; saved_at: string }; // favorite_version/removed_at 不上界面

type RoomSummary = {
  id: string; type: string; name: string | null; created_by: string;
  last_seq: number; last_change_seq: number; acl_version: number;
  last_activity_at: string; created_at: string;
  status: 'active' | 'disbanded'; mute_all: boolean; profile_version: number;
  membership: {
    membership_epoch: number; role: string; join_seq: number; last_read_seq: number;
    pinned: boolean; preferences_version: number; muted_until: string | null;
  };
  has_unread: boolean; last_message: MessageView | null;
};

type MembershipMemberView = { /* 既有 + admin 可能值 */ };
type MembersData = {
  items: RoomMemberView[]; nextCursor: string | null; hasMore: boolean;
  initialized: boolean; aclVersion: number | null;
};
type RoomInfoData = {
  announcement: string; memberCount: number;
  profileVersion: number; aclVersion?: number;
};
```

- 以上均为候选字段，最终以 OpenSpec 冻结为准。`status`/`mute_all`/`profile_version`/`pinned`/`preferences_version`/`muted_until` 是加性字段；Web 的 validator 必须显式校验它们。旧服务端响应缺少字段时，new client 应判为不兼容，而不是以默认值假装兼容（见 §3.7）。
- 采集的 `messages`/`last_message` 内容类型要由 validator 按 §3.7 处理；`MessageView` 不得增加从 Files 抄来的字段。
- 每个 Query 的 options 延续 `retry:false`、`staleTime`/`refetchOnWindowFocus:false`、`refetchOnReconnect:false` 合同；不靠窗口聚焦/断线自动 refetch 当同步。

### 3.3 `/sync` 完整集合与轮次

**页段与版本**

- v3 新增 `contacts`、`friend_requests`、`blocks` 页段（最终字段名以服务端为准）；v4 再加 `sticker_favorites`。每段 `{items, has_more}`。`rooms` 摘要带上述新摘要字段；`control` 仍只承载既有房间控制；联系人/申请/拉黑/收藏不写控制/房间/消息事件。
- 服务端在新轮次开始时每段完整枚举（`has_more` 表示本轮尚未完成）。Web 不新增页段游标/时间排序；只使用不透明 token、`has_more`、`limit`。
- 服务端 token 仍绑定 user/device/session；共享 codec 的 v3/v4 版本后缀使旧 token reset。token 不写本地存储，按现有会话内存保存。

**客户端轮次状态机（扩展 `model/sync.ts`）**

1. 维护当前轮的 token、inFlight、页预算（现有每 tick 上限）和 `RoundBuffer`：
   ```ts
   type SegmentName = 'contacts' | 'friend_requests' | 'blocks' | 'sticker_favorites';
   type SegmentBuffer<T> = { items: T[]; done: boolean };
   ```
   `RoundBuffer` 是会话运行时私有内存，不进入 Query；它不属于第二正式缓存，只暂存本轮未证实页。
2. 每个响应先完整验证（版本、所需页段、RoomSummary/Message 字段），再接受。验证失败：不应用该页、不推进 token、保留已有 Query 旧集合和本轮已收到的部分 buffer（`failSyncRequest` 现有语义），随后重试同一 token。
3. 对每个新集合页段：把本页放入 buffer；`has_more=false` 时视为该段本轮完成，**此时才**把 buffer 一次性写入对应 Query key（完整替换）。在完成前不向 UI 发布部分页、不更新可信计数。
4. 新轮次：上一轮所有必需段完成后，下一次 `/sync` 开启新一轮；清除 `RoundBuffer`，但不清 Query 旧集合。若新轮次开始时旧集合为空/未初始化，UI 保持 loading 到该段完成，不显示假空。
5. 轮次失败/取消/非法页不改变已完成的 Query；保留 token 与已收到进度，后续同 token 重试。取消（会话停止）丢弃所有 buffer/进度但不伪造空。
6. `reset_required`（sync scope）：丢弃当前轮 token/buffer，标记正在重建；保留 Query 旧集合继续显示，立即从无 token 开始新轮次。每个新段完成后按上述规则替换；房间目录沿用现有“保留旧目录直到重建轮完成”策略。v2 token 重置/新版本发布即走此路径；若重建期间 UI 需要提示，用真实“正在重新同步…”状态，不清空旧列表。
7. `reset_required(room scope)`：沿用现有 after_change 基线恢复；同时清除该房间的消息文件读取视图并取消对应读取；在途 after_change 失败时不把旧消息当新版本。
8. 联系人文具/新朋友/黑名单/收藏的写操作一律不直接写 Query（详见 §3.5）。写成功后的确认使用下一小节。
9. 大集合时允许页段跨多个 tick/page；这是全局轮次成本，UI 不截断、不提前 done、不把“未返回完”当空。请求/响应 2 MiB 上限用真实大数据验证，不提高客户端截断阈值。

**写后确认轮（等待完整集合）**

新增会话能力（实现名待定，语义必须）：

```
chatSession.confirmAuthoritative({
  segments: SegmentName[]   // 变更影响到的完整集合
}): Promise<void>
```

- 调用时必须在对应写请求**已成功提交**之后。若当前有一轮尚未完成，先等待它结束（新轮次不会覆盖未结束轮次），再开启/驱动一个**第一个请求发生在提交之后**的新轮次。仅当该新轮次中所有指定页段都 `has_more=false` 并已写入 Query 后，Promise 才 resolve。期间继续现有同步页预算与单飞限制，但允许在用户等待确认时连续驱动页请求（不等待下一个 30 秒校准计时器）；不得并发多个 sync 请求或跳过页段。
- 并发确认需求合并为单飞刷新；若某个写发生在已经启动的确认轮之后，它不能复用该轮结果，必须等待下一个提交后的新轮次（实现需要用轮次编号/开始时刻记录需求，不能用“一般会刷新”代替）。
- 同步不改变受影响页段时仍 resolve（按完整集合验证结果）；例如旧 pending 已被另一设备处理，以服务端集合为准。同步失败/取消 reject；旧 Query 保留。UI 用局部待确认状态显示“正在更新…”；失败显示“操作已提交，列表尚未更新”+“重试刷新”，绝不重新提交写请求，除非用户另行显式操作并满足该动作的幂等语义。
- 影响范围：好友/申请/黑名单/收藏写分别等待对应集合页段；解除好友/拉黑也等联系人的备注清理；拉黑终止 pending 还要等申请；收藏写等 favorites。加入/退出/解散对自身可见性的影响使用 post-mutation 同步的房间/控制页段；不靠本地删除房间。
- 此机制让“响应用作成功提示、完整同步用作权威集合”同时成立；所有结果最终以 Query 中的完整集合为准。

### 3.4 RoomSummary/RoomDetail 合并守卫（新字段）

现有 `mergeRoomSummary` 会在同一 epoch 下 acl_version 较低时丢弃整个摘要、epoch 增大时接受整个 incoming。新设计需要逐字段版本守卫，避免旧 ACL 快照撤掉新的 profile/preferences，或反之。实现为纯 reducer 并配单测；以下规则为候选冻结：

| 字段组 | 守卫/合并 |
| --- | --- |
| `membership_epoch` | incoming < existing：**整份摘要丢弃**（旧 epoch 的迟到响应/页不能混入）；incoming > existing：接受新成员周期，成员的 role/pin/muted/join_seq/last_read 以 incoming 为准；房间级字段仍按下表版本守卫，不整包回退。相等：继续 |
| 同 epoch 的成员字段 | `join_seq` 不可变，保持已有；`last_read_seq` 取 max；`role`、`muted_until`、`mute_all`、`status` 由 `acl_version` 守卫：incoming.acl_version 低于当前时保留现有 ACL 字段，否则接受 incoming ACL 字段；`acl_version` 取 max。`role` 未知值不可获得客户端提权 |
| `profile_version`（name） | 独立版本：incoming.profile_version >= 当前才接受 `name`；profile_version 取 max。名称更新不能改变 acl/pin/seq |
| `preferences_version`（pinned） | 独立版本：incoming.preferences_version >= 当前才接受 `pinned`；preferences_version 取 max。新 epoch 按 incoming 重置默认，旧 epoch 的旧 pin 不得写回 |
| `status` | fail-closed：unknown/非 active 不当作可发送；incoming ACL 更新可能带来 disbanded；由房间控制/同步删除收敛。`acl_version` 守卫 |
| `last_seq` / `last_change_seq` | 取 max；不因 profile/ACL/preferences 写回退 |
| `last_message` | 按 `room_seq` 比较，相同话按 `version` 取高；null 不能清掉已有非空 last_message（除非权威 reset/删除流程处理）；新 content_type 的预览由 §2.6/format 处理 |
| `last_activity_at` | 取两者较晚者（不规范时间戳的输入视为无效响应）；置顶/群资料更新不推进该值 |
| `has_unread` | 由合并后的 `last_seq > membership.last_read_seq` 计算，不直接信 incoming |
| `RoomDetail.announcement` | 作为 `roomInfo` 的 profile 版本字段；仅 `profile_version >= 当前` 接受，不发进 `RoomSummary`；`member_count` 从真实 RoomDetail 接受，不本地估算 |
| `RoomInfo` 失配 | 若摘要 `profile_version` 高于已缓存 `roomInfo` 的 profileVersion，先标记公告为待刷新（打开信息面板时读取/刷新）；编辑时禁用保存并提示载入最新内容，不拿旧版本写请求 |

- incoming epoch/version 非法、时间/数值类型异常、未知必需字段缺失 → 该页/响应整体拒绝；不部分合并。重复相等版本时字段值应相同，相等可接受（不改其他版本组）。
- 新字段合并规则必须配纯 reducer 测试：旧 epoch、跨 epoch、acl/profile/preferences 独立乱序、相等版本、null last_message、disbanded、未知 role、HTTP 与 sync 交错。
- pin 的 HTTP 响应必须能安全合并。**要求** Collaboration 的 `PUT /v1/rooms/{id}/pin` 响应至少包含 `room_id`、`roomId` 对应的当前 `membership_epoch`、`pinned`、`preferences_version`（或等价的完整 RoomSummary）；若只返回 `pinned/preferences_version`，客户端无法判断跨 epoch 重入，必须改为等待同步或补齐字段（§9）。

### 3.5 有版本 HTTP 写入 vs 完整集合

| 操作 | 结果如何成为 UI 事实 | 期间 UI |
| --- | --- | --- |
| 置顶/取消置顶 | `PUT pin` 的版本化响应按 §3.4（epoch + preferences_version）合并；旧 sync/HTTP 页由守卫拒绝 | 菜单禁用重复提交；成功前不改排序；失败保留并就地报错 |
| 群资料/全员禁言/转让 | `PATCH room`/`PUT mute-all`/`POST owner-transfer` 返回 RoomDetail；按 §3.4 合并；成员/角色由响应和重新读取协调 | 表单/操作 disabled + aria-busy；403/409 显示真实错误并刷新详情；不自动旧版本重试 |
| 成员邀请/移除/禁言/角色 | 以服务端写响应为成功提示，随后读取 `GET /members` 首页 + `GET /rooms/{id}` 的当前版本；跨页期间以 `acl_version` 丢弃混合页 | 操作用 `expected_epoch`/acl；失败后刷新；不乐观插入/删除成员 |
| 自身退出/解散 | 写成功后进入 post-mutation `/sync` 等待（control+rooms），以服务端控制事件移除；期间房间入口禁用 | 显示“正在更新…”；同步失败保留旧数据/错误；不本地删除权威房间 |
| 联系人/申请/黑名单/收藏写 | 写成功仅作提示；按 §3.3 等待完整枚举页段后替换 Query | 局部待确认态；失败保留旧图表，不重发写请求；不可用数字/集合伪装成最新 |
| 文本/文件消息发送 | 现有 pending + persisted ACK + Query/WS/同步合并；不把 ACK 当成完整房间/集合刷新 | pending 状态真实；失败/未知不自动重发；人工重试复用原 `client_msg_id` |

- 写响应里的单实体视图（例如申请 outcome、收藏返回）可用于即时反馈，但不得把其当作未版本集合的最新全集；只有字段级有版本的对象可按上述规则合并。
- 所有失败保持旧 Query；不因一个操作失败清空父对话框/列表。409 后刷新权威状态；不自动用旧版本重试。
- `isMutating` 状态在组件/局部 UI store，请求进行中禁用同一对象的并发操作并设置 `aria-busy`。

### 3.6 成员/群信息版本一致性与读取

- `GET /v1/rooms/{id}/members` 响应顶层必须有 `acl_version`；`GET /v1/rooms/{id}` 返回带 `announcement`、`member_count` 及新摘要字段的 RoomDetail。UI 读取后分别以 `acl_version`/`profile_version` 守卫并入 Query/摘要；不要把成员响应里未包含的自身角色凭空写入摘要。
- 成员首次/刷新读取的规则：新的首页带版本 V；本地累计页必须全部为 V。若任何页返回不同 V 或当前摘要已知版本更高，丢弃累计页并重取房间摘要和首页，不能把不同版本的成员页混为一个完整列表；首次列表完成前/重取中旧列表可显示但所有管理动作禁用并标“正在更新…”。成员列表最多 500，重取成本有界。
- 若成员响应的 acl_version 高于当前 RoomSummary，说明摘要或当前角色过期：先刷新 RoomDetail/摘要，再按最新 acl 决定操作可见性；操作期间服务端仍最终裁决并可用当前 `expected_acl_version` 拒绝。
- 群资料 Sheet 每次打开时读取最新 RoomDetail + 成员首页；已打开期间若同步摘要的 `profile_version` 推进，刷新已加载公告/资料并处理草稿冲突。`GET /v1/rooms/{id}` 失败时不能显示可编辑的虚假最新公告。
- 操作中的成员版本参数来自当前已确认的成员 `membership_epoch` 或摘要 `acl_version`；旧数据/未知版本时不提交，先刷新。
- 成员的 profile fetch 依然走 Identity Query；关系（好友/申请/黑名单）只在完整集合上计算，不用群成员信息推断好友。

### 3.7 协议、同步版本与内容校验

**版本矩阵（候选，由 lead 冻结）**

| 切片/可观察能力 | `/sync` token | WS protocol | 旧客户端/旧服务端 |
| --- | --- | --- | --- |
| 联系人/申请/黑名单/Chat UI 扩展；群字段/pin | **v3**（`contacts`/`friend_requests`/`blocks` + 房间新字段） | 仍 v2（此切片没有新消息内容类型；不以联系人功能为由升级 WS） | v2 token → `reset_required`；旧客户端提示/协调升级；不静默当空 |
| 文件/图片消息（内容 `image`/`file`，新 grant/Files） | 仍 v3 | **v3**（全部帧 version=3；消息内容类型扩展） | v2 WS 客户端被服务端显式拒绝；new client 拒绝 v2 服务端；v2 token 继续 reset |
| sticker 收藏“我的表情”/保存（若与 v3 同窗口交付由 lead 决定） | **v4**（加 `sticker_favorites` 页段；所有段形状完整） | v3 | v3 token → reset；客户端编译目标 v4，v3 服务端判不兼容（不是当空） |
| 后续任何改变帧/页段语义 | 递增 | 递增 | 不允许静默丢帧/字段 |

- 各版本常量集中在协议/同步模块（服务端 `protocol.rs`/`sync.rs`、客户端 `shared/realtime/protocol.ts`/同步层）；Web 不运行时协商。当前 `syncwave-web` 只认 protocol v2 且只接受 `text/plain`，实现时必须同时更新解析、待发、页面和其他 owner 的旧客户端策略。
- **同步 gate**：new client 验证服务端 token 的版本前缀（v3/v4）等于编译目标；验证响应包含该版本所有必需页段和字段。缺少页段/新摘要字段/未知更高版本 → 专门的不兼容状态（不显示假空、不继续部分同步、不回退默认值）。正常 `reset_required` 不等于不兼容，按 §3.3 重建后接受 new version；不兼容不循环重建。 
- **WebSocket gate**：Main 在 WS URL 显式声明期望 protocol 版本（候选 query `protocol=3`，由 Realtime 冻结），Gateway 在发送任何业务帧之前拒绝缺失/不匹配版本并以明确 close code（候选 1008）结束；不能只依赖旧客户端解析到 v3 帧后静默丢掉。new client 验证 `connection.ready.version` 与每帧 version；握手拒绝或 1008 映射为协议不兼容终态，显示简短不兼容文案并停止自动重连循环（普通网络断开/4401/4408 仍按现有重连/鉴权逻辑）。此能力是 Realtime 的显式交付项；只有客户端升级不够。
- **帧内容**：`message.send`/入站 `message.created` 的 `content_type` 接受四种冻结值；`content` 仍为字符串，文件类做规范 JSON 校验（见下）。未知类型/错误 version/非法内容在 WS 解析中不得被 `parseServerFrame` 当作普通 null 静默丢弃：应分类为协议错误，记录并触发显式恢复/断开；重复/持续协议错误进入“服务版本不兼容/无法解析实时消息”状态，依靠 HTTP 历史/同步保持旧数据，不臆造新消息。HTTP 历史/同步对个别未知内容执行安全占位（§3.7 末），避免一条异常导致整页空白。
- **规范文件内容**：`image|file|sticker` 的 content 必须恰为 `{"file_id":"<正雪花字符串>"}`，单键、无未知字段、无空白、非 URL/base64/元数据、总字节 ≤8192。客户端发送/待发创建前进行规范校验；HTTP 历史/WS 收到畸形 file content 时安全占位/协议错误处理，不将其当文本/多个文件/内联元数据。每条消息恰一个 file_id。
- **撤回**：`message.updated` 保持无 content；客户端先判 `recalled_at`，清空 content，保留 content_type/版本/位置，清文件视图/关闭预览/取消读取；不改变 ACK 身份或待发重试身份。 
- **HTTP 历史/同步 fail-safe**：已知但畸形内容/未知 content_type 行仍保留在消息集合中（不解析为文件、不请求 Files、不显示原始 JSON），显示“消息内容无法显示”/“暂不支持的消息”；预览文本同理。WS 严格；HTTP 容错显示。两者都不静默丢弃可见消息行。 
- **老客户端 HTTP 风险**：旧 Web 客户端可能只按字符串解析 `content_type`，若服务端已能发送新文件消息而旧客户端仍能通过 HTTP 读历史，旧客户端可能把文件 JSON 显示为文本。WS v2 拒绝不能单独阻止这一点。建议 Collaboration/Realtime 对所有返回/接受消息内容的 HTTP 路由和 `/sync` 强制要求客户端协议版本头或等价显式版本（Web/Main 可发送头），与 token v3/v4 同窗口；若 lead 不采纳，需在验收中记录“旧 HTTP 客户端”为已知风险，不能宣称旧客户端被完全拒绝（§9 U-W01）。 
- **本地保存/待发**：`PendingRecord` 增加 `contentType: 'text/plain'|'image'|'file'|'sticker'`；不存文件名/大小/MIME/路径/字节/grant/file 元数据。旧记录缺字段/当前旧记录的 `text/plain` 归一化为 text/plain；未知 contentType 或畸形 file content 标记为不可发送错误，不自动发送；用户可移除。`sendMessage` 请求发送 `record.contentType` 与原始 content；重试原样。待发展示对文件类型用通用“图片消息/文件消息/表情”占位，直到官方消息通过现有 client_msg_id 对账出现，才读取 Files 元数据。 
- **消息历史与 WS 一致性**：HTTP 历史、after_change、WS created/updated 与 `/sync` last_message 仍合入同一 TanStack Query 消息缓存，按 room_seq/version 合并；撤回/版本更高的更新优先；不因文件视图加载改变消息版本。 
- 版本/内容测试见 §6。

### 3.8 文件读取视图与读取协调

- 文件元数据读取视图只做读取/展示：不写回 `MessageView`/`last_message`/pending/IndexedDB。消息只保留 file_id；若 renderer 缓存了 FileView，只存在 Query 的临时读取视图和组件生命周期内。
- Query 读取视图键：`fileViewMessage(roomId,messageId,fileId)` 和 `fileViewFavorite(fileId)`。须同时校验模型文件类型：只有 `image`/`sticker` 消息可渲染预览；`file` 不因类型像图片而自动变为图片。数据来源只能是 Main 的 `files.readMetadata`（带上下文），不直连 Files。
- 为避免 N+1：可见消息先挂载元数据 Query，由数据层的小型**请求合并器**在同一 tick 内最多合并 50 个读取到一次 `files.readMetadata`，每账号最多 2 个在途元数据批次；结果按项回填 Query。合并器不是缓存层（不保存结果/不跨会话），没有持久状态；失败逐项 Query 报错/整体依赖错误，不自动重试。
- 只在消息可见/overscan 且未撤回时发请求；不预取整段历史/全部收藏。文件读取在消息/收藏上下文移除后，`removeQueries` 对应键，并取消在途调用（renderer 通过 Query 生命周期/代次校验忽略迟到结果；Main 每个读取用独立 operation/grant）。
- 文件元数据/字节的 grant 由 Main 生命周期管理（§4）。renderer 不持有 grant，不显示授权倒计时；UI 只呈现文件加载中/不可用/重试状态与已知授权失败。权限撤销后**新**读取由 Main 重新取 grant，服务端拒绝；已显示字节/已开始流按 30s TTL 边界说明，UI 不宣称即时擦除。
- 账号/会话代次捕获：Query 的 fetcher 在调用和完成时都校验当前账号/会话；迟到结果不得写入新账号 Query。QueryClient 清理与组件卸载/Blob revoke 同步进行。 

### 3.9 局部状态、待确认守卫与账号隔离

- 新增的导航/通讯录选择/弹窗/局部待确认状态，以及上传任务，都只放在按 `accountId` + session generation 隔离的 Zustand/组件局部状态；不建第二正式实体 store。实现可合并为一个局部 UI store，但必须有选择器避免上传进度高频更新引起无关重渲染。
- **待确认守卫（mutation guard）**：集合写入成功后，记录 `{域, 目标ID, 必须等待的页段, 状态, 请求幂等提示}`，只用于：禁用冲突动作/按钮、显示“正在更新…”、在同步失败时显示“状态尚未确认，重试刷新”。它不存实体值、不覆盖 Query、不入 IndexedDB、不参与判断其他用户/其他对象的权限，不是第二缓存。确认轮成功后清除；失败保留并允许重试确认轮（不重发写入）；注销/切换账号/新会话丢弃。守卫只是 UX 安全锁，服务端始终权威。
- 队列：同一对象/同一域的确认请求合并；写请求本身不因 guard 自动重发。guard 的等待集合见 §3.3。
- 上传任务基于 `accountId+roomId+uploadId`；切房/登出/账号切换/窗口关闭清理。文件元数据/字节视图不进入上传任务。进度事件用 selector 订阅；不写入 Query。
- 最近使用按 §2.6/§3.10 持久；账号切换时只加载新账号最近；其他账号的 Query/上传/Blob/选择项必须清空。 
- 退出登录时现有 `chatSession.stop()` 清 `['chat']` Query；新增局部 store 和 Main 文件通道也必须被同一会话生命周期/`endSession`/`cancelRendererOperations` 清理，不能仅靠组件卸载。 

### 3.10 本地数据与迁移

| 数据 | 位置 | 兼容/迁移 |
| --- | --- | --- |
| 待发消息 | 现有 IndexedDB `syncwave-chat` v1 store（加性字段） | 不需要升 DB version 也可存新字段；旧记录按 contentType 缺省 text/plain 归一化；未知/畸形不可发送，保留供用户移除；新字段只在内存校验，不改旧记录语义。不存文件元数据/路径/字节 |
| 最近使用 | 本地按账号（建议独立 IndexedDB 小 store 或等价本地持久） | 新数据无旧迁移；每条只存 emoji 值或 file_id，含 schema 版本；未知项忽略/修剪；不读另一个账号。退出是否删除当前账号最近未由 lead 冻结；建议保留但严格按账号隔离（§9 U-W12） |
| 同步 token/after_change | 会话内存（现状） | 不落盘；版本升级后旧 token 只可能存在于运行中的旧会话，遇 reset 重建；无二进制迁移 |
| 草稿/选择/上传/文件视图 | 内存/组件/局部 store | 不跨会话迁移；文件视图在会话结束清除；账户切换清理 |
| 消息/群/联系人 | 服务端 PostgreSQL/`/sync` | Web 不做数据库迁移；仅消费新字段/新页段 |
| 身份 token | Main 内存 | 现有主进程认证流程；新账号切换取消任务，access/refresh token 永久不进入 renderer/本地存储 |
| 应用待发降级 | 旧客户端无新字段理解能力 | 不支持新旧客户端混用；服务端/发布需显式拒绝旧版本（WS 硬拒绝；HTTP 老客户端问题见 U-W01）。新客户端不自动发送未知/更高版本创建的待发 |

### 3.11 乐观/回滚边界与失败语义

- **没有持久乐观更新**：联系人/申请/黑名单/收藏、pin、群成员/资料/角色/禁言/转让/解散/退出、消息文件元数据及消息撤回均不使用可回滚的权威乐观状态。只使用待发（本地 pending）与局部待确认/进度态；UI 仅在服务端结果/完整页段后改变权威显示。
- 回滚只适用于纯本地 UI（关闭弹窗、清除输入、取消上传、未提交附件卡、Blob revoke、错误提示）；不编造服务端数据。发起请求失败时保留现有 Query/Dialog 输入，不显示成功。
- 幂等：消息依赖既有 `client_msg_id`；pin/解除好友/拉黑/群资料等按服务端幂等/版本规则；UI 不自动重发非幂等/未知结果的请求。手动刷新与手动重试区分：刷新只读，重试写入需用户重新发起且满足该动作的错误/幂等语义。
- 409/403 不重试旧请求，显示错误/刷新真实数据；存储失败/未知网络结果按现有 pending 语义保留为待确认而不是伪装成功。离线/超时/依赖故障显示稳定错误；失败不伪造空态。

---

## 4. Electron Main/Preload、CSP 与 IPC 合同

### 4.1 Main 结构与不变量

- 继续现有 Main 持有 access/refresh token 与 WS；renderer 只通过 `chat.request` 访问 JSON 路由、通过新的 `files` 命名空间访问文件能力。不把文件加入 `chat.request`，不暴露文件 endpoint、Files 响应头、grant、对象 key、bucket、路径给 renderer。
- 建议新增 Main 内部模块（名称待实现冻结）：`electron/files-policy.mjs`（纯参数/响应验证/限额/错误映射）和 `electron/files-runtime.mjs` 或等价实现（读授权、上下文中转、流式上传/下载、operation 生命周期），避免把这些逻辑塞进 preload 或 renderer。Main 复用现有 `identityCall`/token refresh/HTTP 约束，但**File 任务的生命周期绑定账号会话，不绑定每次 token refresh**。
- 关键 Main 变量需要拆分：当前 `authEpoch` 在 `setTokens`（含 refresh）时增加，只适合 token 请求竞态；新增独立 `sessionEpoch`（login/logout/expiry/logout/clearAuth/window reset 时增加）用于文件任务、renderer 会话事件隔离。token refresh 不得取消同一账号的在途文件任务。账号切换、窗口关闭、主 frame 重导航、logout、session expired、renderer crash 必须中止所有 file operations、清空任务/句柄/定时器。
- 启动/配置：新增 `SYNCWAVE_FILES_ENDPOINT`（默认候选 `http://127.0.0.1:17005`），用与现有服务相同的 loopback/端口校验；**不**放入暴露给 renderer 的 `AppInfo.endpoints`，除非 lead 另行决定显示 Files 诊断。若 lead 要把 Files 加入设置诊断，必须同时扩展 `ServiceId`/健康解析/测试，不能显示虚假的 Files 健康。
- 不读取/修改业务库、不调用 MinIO、不做 Files 规则；Files/Identity/Collaboration 的数据/授权规则仍在服务端。Main 只做窄参数校验、授权请求编排、字节搬运和安全边界。
- 所有文件外部请求只到配置的 Files/Collaboration 服务；不跟随重定向、不接受 renderer 的 endpoint/URL/path/headers/method。明文仅限当前本地 loopback 预览（现有契约）；本设计不引入 HTTPS/生产部署承诺。

### 4.2 Collaboration/Identity 路由白名单增量

`chat:request` 仍只做已审核 JSON 路由、64KiB 请求/2MiB 响应/15s 截止、无重定向/无自动重试（除一次 401 刷新外）。下表是候选最终白名单；所有路径/字段在 OpenSpec 冻结时与客户端/服务端同步；任何新增、改名、query 键或 body 字段都必须同时改 policy + 负向测试。**`/v1/file-grants` 与 Files `/v1/files*`、内部路径永不加入该白名单。**

| 方法 | 服务 | 路径 | 允许 query | 允许 body（精确字段） | 说明 |
| --- | --- | --- | --- | --- | --- |
| GET | identity | `/v1/users/by-username/{username}` | 无 | 无 | 既有精确查找；仍拒收 `%`/路径遍历（username 用合法字符集） |
| GET | identity | `/v1/users/{id}` | 无 | 无 | 既有公开资料 |
| POST | collaboration | `/v1/rooms` | 无 | direct：`type=direct`,`member_ids[1]`；group：`type=group`,`name`(1–60 字符),`member_ids[1..499]` | 字段收紧；仅好友由服务端裁决；未知字段拒绝 |
| GET | collaboration | `/v1/rooms/{id}` | 无 | 无 | 新增；RoomDetail 含 announcement/版本字段 |
| GET | collaboration | `/v1/rooms/{id}/members` | `cursor?`(opaque),`limit?`(1..100) | 无 | 响应需顶层 acl_version |
| POST | collaboration | `/v1/rooms/{id}/members` | 无 | `user_id` | 邀请；服务端好友/容量/角色校验 |
| DELETE | collaboration | `/v1/rooms/{id}/members/{user_id}` | `expected_epoch` | 无 | 移除/退出 |
| PATCH | collaboration | `/v1/rooms/{id}/members/{user_id}` | 无 | `expected_epoch`,`muted_until`(ISO-8601 或 null) | 个人禁言 |
| PATCH | collaboration | `/v1/rooms/{id}/members/{user_id}/role` | 无 | `expected_epoch`,`role`∈{admin,member} | 任免管理员 |
| PATCH | collaboration | `/v1/rooms/{id}` | 无 | `expected_profile_version`,`name?`(1–60),`announcement?`(0–500)，二者至少一项 | 群资料；不允许未知字段 |
| POST | collaboration | `/v1/rooms/{id}/owner-transfer` | 无 | `target_user_id`,`expected_acl_version` | 转让 |
| PUT | collaboration | `/v1/rooms/{id}/mute-all` | 无 | `mute_all:boolean`,`expected_acl_version` | 全员禁言 |
| DELETE | collaboration | `/v1/rooms/{id}` | `expected_acl_version` | 无 | 解散 |
| PUT | collaboration | `/v1/rooms/{id}/pin` | 无 | `pinned:boolean` | 响应需带 membership_epoch（§3.4） |
| POST | collaboration | `/v1/contacts/requests` | 无 | `target_id`,`message?`(≤200 字符) | 发申请；返回 outcome |
| POST | collaboration | `/v1/contacts/requests/{id}/accept`、`/reject`、`/cancel` | 无 | 无 | 申请动作；终态幂等/冲突 |
| PATCH | collaboration | `/v1/contacts/{user_id}` | 无 | `remark`(0–60 字符；空串清除) | 私有备注 |
| DELETE | collaboration | `/v1/contacts/{user_id}` | 无 | 无 | 解除好友 |
| PUT | collaboration | `/v1/contacts/blocks/{user_id}` | 无 | 无 | 拉黑 |
| DELETE | collaboration | `/v1/contacts/blocks/{user_id}` | 无 | 无 | 解除拉黑 |
| GET | collaboration | `/v1/rooms/{id}/messages` | `before_seq?`,`after_seq?`,`after_change?`,`limit?` | 无 | 既有；模式互斥不变；只收 v3+ 消息形状 |
| POST | collaboration | `/v1/rooms/{id}/messages` | 无 | `client_msg_id`,`content_type`∈四类,`content`(UTF-8≤8192；文件类规范 JSON) | 既有路径扩展；不传文件名/MIME/尺寸/URL |
| PUT | collaboration | `/v1/rooms/{id}/read` | 无 | `last_read_seq` | 既有 |
| POST | collaboration | `/v1/rooms/{id}/messages/{message_id}/recall` | 无 | 无 | 既有 |
| POST | collaboration | `/v1/stickers/favorites` | 无 | `file_id`；可选 `source_message_id`（二者互斥/按冻结形状校验） | 收藏/保存 sticker；不暴露 grant |
| DELETE | collaboration | `/v1/stickers/favorites/{file_id}` | 无 | 无 | 取消收藏 |
| GET | realtime | `/v1/sync` | `since?`(opaque),`limit?`(1..100) | 无 | v3/v4 响应校验在 renderer/会话层；旧 token reset |

- 对表中所有路径模板中的 ID 使用严格正雪花十进制字符串（无前导零/符号/超范围）；`client_msg_id` 等 opaque 继续现有字符集/长度；路径禁止 `%`、`?`、`#`、`\`、`//`、空段、绝对 URL、Control 字符、编码混淆。数字 query 仅白名单允许，范围校验（`limit` 1..100、`expected_epoch`/`expected_acl_version` 正整数且在安全范围内；大整数用字符串但校验范围）。
- **body 统一规则**：必须是纯对象、精确允许字段、拒绝未知字段/数组/spurious；字符串长度按字符/UTF-8 以服务端约束为准，Main 先做宽度/类型/上限保守校验，不解析 HTML/markdown。`muted_until` 必须是 null 或可解析的 RFC3339 字符串；Main 不依赖本地时钟判断真实到期。`POST /v1/rooms` 的 member_ids 去重/数量/形状在 Main 校验，好友关系/群容量/角色仍由服务端。消息文件 content 由共享规范校验函数验证（与服务端一致）；Main 只守卫边界，不复制业务规则。
- JSON body ≤64KiB、响应 ≤2MiB、单请求 15s 时限继续；normal/sync 仍只通过既有 401 refresh 重试一次（新路由也沿用），其他错误不自动重试。`chatError`/transport 错误继续只挑稳定 code/message/request_id/reset_scope，不回传任意 HTTP 正文或内部错误。
- 不新增 `GET /v1/contacts*`、`GET /v1/rooms` 列表、`GET /v1/stickers/favorites` 列表；不新增 `/v1/file-grants`、`/v1/files`、`/internal/*`、`/health/*` 的 renderer 路由。
- 任何受信任 frame/URL、参数个数检查沿用 `assertTrusted`；新路由不得通过 `chat:request` 接受 URL/路径编码绕过。测试须逐条覆盖允许/拒绝/未知字段/错 query/ID/超大 body。

### 4.3 文件读授权（Main 内部，不是 IPC）

- Main 按一次具体操作（metadata 批、图片读、保存）向 Collaboration `POST /v1/file-grants` 发固定 JSON（用户当前 token；不经 renderer、不列入 chat 白名单）：

```json
{"items":[
  {"file_id":"<id>","context":{"kind":"message","message_id":"<id>"}},
  {"file_id":"<id>","context":{"kind":"sticker_favorite"}}
]}
```

- grant 仅对当前持久事实允许的项返回；被拒项省略，Main 不把拒绝项发给 Files 探测。候选响应形状（需 lead/Collaboration/Files 冻结）：`{"items":[{"file_id":"...","grant":"v1.<...>","expires_at":"..."}]}`。Main 验证每个返回项的 `file_id` 在当前请求集合内、grant 为有界字符串、`expires_at` 有效；不把 grant 返回给 renderer、不写入日志/DOM/磁盘。
- Main 按每次操作请求新 grant；不在跨操作缓存，以便权限撤销后下一次操作能立即被服务端拒绝。文件读请求的 30s TTL 是上限；grant 仅放在 Files 请求头 `X-Syncwave-File-Grant`，不进 URL/query。Files 同时验证 Identity 当前会话与 grant。已开始流或同一操作内已发 grant 的 TTL 窗口边界不可由 UI 消除；UI 不显示倒计时，不声称即时撤销。
- Files 返回的元数据 FileView、Content-Type 与字节由 Main 校验；Files 不返回对象 URL。Main 不回调任何内部 authorize 路由（lead 已冻结不回调）。
- 鉴权组合：metadata/read/save 如果 Files 返回 401 `file_grant_expired` 且尚未交付字节，可在同一账号会话中重取一次 grant 重试（不发生 user 可见的自动重试循环）；未知/部分传输失败不自动重试。若 token/session 401，沿用现有 refresh 一次；账号会话变化则取消不重放。上传不自动重放（尤其已发送字节后）。
- `owned_upload` 上下文不向 Collaboration 取 grant：Main 只对**当前会话成功上传且尚未绑定/未发送**的 uploadId 使用 Files 的 owner-unbound 路径（Files 自己根据 owner+bound_at 决定）；它只用于选择后预览，一经验证/发送后不可再借此绕过授权。调用 Files metadata/content 时仍带 Identity token；不发送伪造用户头。该路径依赖 Files 对 owner-unbound 的既有规则（§9 U-W04）。
- 读 grant 的 30s TTL 由 lead 已定；Main 不跨操作缓存；若后续性能要求缓存，必须在 OpenSpec 重新冻结并接受撤销窗口增大。 

### 4.4 Files Preload/IPC API（窄命名空间）

`preload` 增加 `window.syncwave.files`，方法固定、参数窄、无任意 URL/路径/headers/endpoint/method/字节输入；接口类型放在 `shared/api/desktop.ts`，新增 `files` 类型和事件订阅。所有句柄/ID 由 renderer 生成时必须符合 opaque 字符集且在 Main 当前会话内唯一；冲突/过期返回稳定错误。

候选 API（名字可冻结调整，语义不变）：

```ts
type FileContext = { kind: 'message'; messageId: string } | { kind: 'sticker_favorite' };
type ImageContext = FileContext | { kind: 'owned_upload'; uploadId: string };
type UploadTarget = 'image' | 'file' | 'sticker';
type SafeImageMime = 'image/png' | 'image/jpeg' | 'image/gif' | 'image/webp';

type FileView = {
  id: string; name: string; content_type: string; size: number;
  width: number | null; height: number | null; has_thumbnail: boolean;
};
type FileError = {
  code: 'invalid_request' | 'cancelled' | 'timeout' | 'network_error' |
        'dependency_unavailable' | 'file_unavailable' | 'file_too_large' |
        'unsupported_media_type' | 'image_invalid' | 'image_limit_exceeded' |
        'file_empty' | 'invalid_response' | 'unauthorized';
  message: string; // 稳定、本地化、无内部信息
};

window.syncwave.files = {
  pickUpload(input: { uploadId: string; target: UploadTarget }):
    Promise<{ status: 'started'; uploadId: string; local: { name: string; size: number } }
          | { status: 'cancelled' } | { status: 'error'; error: FileError }>;
  cancelUpload(uploadId: string): Promise<{ ok: true }>;
  retryUpload(uploadId: string): Promise<{ ok: true } | { ok: false; error: FileError }>;
  onUpload(listener: (event: UploadEvent) => void): () => void;

  readMetadata(input: { items: Array<{ fileId: string; context: FileContext }> }):
    Promise<{ items: Array<{ fileId: string; status: 'ok'; view: FileView }
                        | { fileId: string; status: 'unavailable' }> }>;
  readImage(input: { operationId: string; fileId: string; context: ImageContext;
                     variant: 'thumbnail' | 'original' }):
    Promise<{ ok: true; mime: SafeImageMime; bytes: ArrayBuffer; size: number }
          | { ok: false; error: FileError }>;
  saveFile(input: { operationId: string; fileId: string; context: FileContext }):
    Promise<{ status: 'saved' | 'cancelled' | 'failed'; error?: FileError }>;
  cancelOperation(operationId: string): Promise<{ ok: true }>;
};
```

Upload 事件（Main → renderer，窄 payload，无路径/token）：

```ts
type UploadEvent =
  | { uploadId: string; type: 'progress'; sent: number; total: number }
  | { uploadId: string; type: 'ready'; file: FileView }
  | { uploadId: string; type: 'failed'; error: FileError; retryable: boolean }
  | { uploadId: string; type: 'cancelled' };
```

约束：

- `pickUpload` 只能打开 Main 的原生选择器（`dialog.showOpenDialog` 的受控 property 集）；target 映射为图片/文件/表情，不允许 renderer 传入路径/bytes/文件名/Content-Type；选择器结果/取消只由 Main 处理。返回的 `local.name/size` 仅用于上传中显示（来自 Main stat 的安全 basename/size），不是授权元数据；成功以 Files 201 FileView 为准。`pickUpload` 的 uploadId 在 Main 活动任务中唯一，重名拒绝，不能覆盖他人任务。
- `retryUpload` 只对 Main 仍持有可重试路径且失败可重试的 uploadId 有效；取消/内容拒绝/删除后不可用。每次重试是新的 Files 上传请求并产生新 file_id；不自动重试，不续传，不沿用旧 ready FileView。`cancelUpload` 清理 Main 任务、请求流、定时器和路径；取消/成功不提供旧任务重试。
- 上传：Main 以 Node HTTP 对配置 Files 发单请求原始字节，必带 `Content-Length`（`fs.stat`）、purpose（image/file→message；sticker→sticker）、percent-encoded basename 的 `X-Syncwave-Filename`；忽略客户端 Content-Type；Files 201 响应在完整且 ready 后才发出 `ready`；字节发送完成等待 201 时 UI 仍处于“处理中”，不能提前可发送。进度事件由 Main 合并/节流，最多约 10 次/秒/任务，仅含 sent/total；不同时传输全文件。
- 上传/下载均流式并背压：文件读流→HTTP 请求（上传）与 Files 响应→fs 写流（下载）必须按背压暂停/继续，不把通用文件/大图读入内存；最大 chunk 合理有界。图片 IPC 读取会返回字节，但受下方限额约束并使用一次缓冲；元数据/响应体有界。
- `readMetadata` 最多 50 项；每项仅接受严格 `fileId`+`FileContext`；Main 先取 grant（只对允许项），再调用 Files `/v1/files/metadata`（授权的 `grant` 放 JSON item；owned_upload 不走此 API），只回传允许项和统一 unavailable；整批网络/依赖错误以失败处理（preload 可 reject 或返回整体错误，必须稳定可区分）。FileView 字段/类型/安全图像白名单/大小边界由 Main 校验；未知字段不进入 renderer。空批/超 50/重复项可拒绝或按冻结规则去重，禁止无界请求。
- `readImage` 仅当 Files 元数据/响应确认安全位图且文件类型为 image/sticker（或 owned_upload 预览）时返回字节；variant thumbnail 要求 `has_thumbnail` 为真（FileView 由调用方预先获得；Main 仍可复核 Files 元数据的最新可读性，若 lead 要求最小往返可让 Files 响应类型作为权威并校验大小/类型），variant original 仅在用户打开预览时请求。generic 文件绝不通过此 API 变成图片 Blob。`operationId` 由 renderer 传入以便随时取消；Main 用独立请求与 grant；返回前若取消/账号变化则返回 cancelled，不返回旧结果。图片字节上限按 variant/文件类型由 Main 硬限制（候选原图 25MiB、缩略图 2MiB；待冻结），实现前以 Files 实际限制为准。
- `saveFile` 仅接受 FileContext（message 或 sticker_favorite；是否允许 sticker 保存由 lead 定）；Main 先校验授权并取得元数据以提供安全默认文件名，再弹系统保存对话框；取得用户选择路径后**重新取得/确认尚未过期的 grant**，流式读取 Files content，按用户路径写入；返回 saved/cancelled/failed，不返回路径、对象 key，不自动打开文件。保存路径只能由对话框产生，renderer 不传路径；失败/取消不声称成功，临时/部分文件清理由 Main 负责（先写临时文件再完成/或等价不留下谎报成功）。下载中的取消经 operationId；`cancelOperation` 同时适用于 readImage/saveFile，账号变化/窗口关闭取消所有。
- 不提供 `files.fetch(url)`、`openExternal`、任意保存路径、任意原生文件打开（除选择器）/任意响应头/原始 IPC。renderer 不能直接读取本地文件字节上传；只有 Main 原生选择+流式上传。无需支持拖拽/粘贴。
- Preload 只暴露上述函数和事件订阅（回调函数校验、返回 unsubscribe），不暴露 `ipcRenderer`、文件系统、token/grant、任意通道。事件 payload 仅含 uploadId/计数/FileView/稳定错误；不含 Files URL、Content-Disposition、Storage key、grant、文件系统路径。所有 `ipcMain.handle` 用现有 `assertTrusted`（sender 为主窗口主 frame 且可信 URL、参数个数精确）并做 schema/长度/类型校验。

### 4.5 生命周期、边界与失败

- **账号/会话切换**：新增 `sessionEpoch`；`clearAuth/endSession/authLogin` 的会话变化、`logout`、`window closed`、`before-quit`、主 frame 非原地导航，都会取消全部上传/读取/保存（AbortController/销毁流/清理定时器/删除临时文件）、清空任务/操作表；旧任务回调不得再发事件或写 renderer 状态。现有 `cancelRendererOperations` 需扩展这些清理。一次普通 token refresh 不取消任务；上传/读取的 401 只按 §4.3 限制处理，不重放已发字节。
- **取消**：上传按 uploadId、读取/保存按 operationId；取消后请求/响应立即销毁，文件流/临时文件释放；取消是终态（上传不可再重试，需重新选择）；结果以真实 cancelled 返回。保存/下载不再自动续传。
- **大小/时限预算**：所有边界由服务端强制，Main 做保守提前拒绝：purpose=message 最高 25MiB、sticker 5MiB（Files 候选，冻结以 Files 为准）；上传前 stat 必须为正普通文件、大小在范围；超出/空/非普通文件立即错误，不读 body。JSON 响应≤64KiB、metadata batch ≤512KiB、单文件读原始≤25MiB、缩略图≤2MiB（候选）。文件 JSON/请求有独立截止：现有 JSON 15s；metadata/read 约 15–30s；上传/下载有连接/首响应超时、无数据空闲超时、总上限（候选：首响应 30s、空闲 30s、单上传/下载总 10 分钟；需与 Files 超时/大文件验收一起冻结）；超时/取消不自动重试。
- **背压/内存**：HTTP 上传/下载使用流 + backpressure；不要在 Main 把 25MiB 文件整块拼接（图片读取除外，且受 25MiB 上限、单操作）。同一账号同时上传最多 2 个任务、metadata 在途最多 2 批、图片原始读取最多 1 个、保存最多 1 个的 Main 上限（候选）；超过返回稳定 busy；renderer UI 更严格只允许单附件。上传进度事件节流/合并。
- **错误面**：Main 将 Files/Collaboration/Identity 的错误映射为稳定本地 code/message；不把内部 URL、stack、SQL、对象 key、Files 原始 header、grant、token、服务器任意 message 直接交给 renderer。401 会话过期沿用现有 auth expired 流程并清理文件任务；401 grant expired 在未传字节前可重取一次；404/不存在的授权统一 `file_unavailable`；503 为 `dependency_unavailable`；timeout/network 可重试提示；4xx 内容拒绝不自动重试。
- **日志/遥测**：不得记录 token/grant/Authorization/文件名中的敏感值/完整路径/对象 key；可记录稳定 code、操作类型、耗时、字节数、账号内部 ID（若现行日志策略允许）和 request_id。 
- **失败安全**：不因 Main 找不到 endpoint、Files 不可用、身份不可用而显示假成功/假文件；文本聊天与其它数据保持可用（若 Files 不可用，图像/文件显示不可用/错误，上传失败）。Files 服务上线前不启用新内容类型/收藏 UI（构建/特性开关由 lead 冻结，不用空数据模拟）。

### 4.6 CSP 与本地受控图片预览方案比较

当前：`default-src 'none'; ...; img-src 'self' data:; ...; connect-src 'none'（打包）/'self'（开发）；base-uri/form-action/frame-src/object-src 'none'`。`style-src` 的受限 hash 不变。

| 备选 | 做法 | 优点 | 代价/风险 | 结论 |
| --- | --- | --- | --- | --- |
| A. Main IPC 返回有界字节 → renderer Blob URL | 推荐；仅对已确认为安全位图的图片来源（thumbnail/original）；CSP `img-src 'self' data: blob:` | CSP 只加 `blob:`；无新协议/scheme；renderer 拿不到 token/grant/URL；`readImage` 可取消/限额/按账号清理；实现审计面小；缩略图优先、原图按需 | 大图经结构化克隆，一次性内存有界（≤25MiB）；renderer 内存持有可显示字节；需要 operationId 取消与组件 revoke；Blob URL 可能被页面脚本 fetch，但仅限已授权图片字节，不构成新网络权限 | **M1 默认**。需安全审核并验证 Blob 生命周期/账号切换/IPC 上限 |
| B. 受控自定义 protocol/scheme | Main 注册专属 scheme/handle；CSP 允许该 scheme；handler 每次以内部句柄取 grant 并流式 Files 字节给 Chromium；renderer 只持不透明 URL | 流式/Range、不需把大图字节放 JS；可避免大 ArrayBuffer | 新特权 scheme 与 CSP 源；handler 每请求必须验句柄/会话/撤销/取消/大小；错误/生命周期/重定向面更大；仍要给 renderer 一个可引用的 URL（虽非 Files URL），存在被复用/探测的句柄管理问题 | **性能备选**。若 M1 测量显示 25MiB IPC/内存不达标、且 lead 批准专门设计与测试，再做；不现在引入 |
| C. 只读临时文件路径交给 renderer（`file://` 等） | Main 写临时文件，renderer 用路径/文件 URL 显示 | Main 不传大字节；可复用原图 | renderer 得到本机路径/文件 URL；撤销后旧路径仍可读，清理/崩溃/权限困难；CSP 若允许 `file:`/同源可被滥用，削弱导航/任意 URL 边界；证据难以证明“只读不可越界” | **否决**。系统保存对话框写用户选择文件是唯一写盘场景，不能作为预览 |
| D. 修改 CSP 允许 Files/任意 localhost 或 http 图源 | renderer `<img src=Files URL>` | 实现看似简单 | 直接暴露文件 endpoint/对象 URL，renderer 可 fetch，CSP/授权边界破坏；Files 不提供对象 URL，且不应把 token/grant 交给 renderer | **否决** |

- 推荐 A：不新增 scheme，`img-src` 仅加 `blob:`，`connect-src` 保持打包为 `none`；所有 blob 只能由 Main 返回的安全位图 ArrayBuffer 创建，且只在组件内存中，不能从任意字符串构造。必须同时修改 `index.html` meta 分发与 Main 的 `onHeadersReceived` CSP 并更新 hash/verification 测试；其它指令不动。 
- 禁止 `dangerouslySetInnerHTML`、外部 URL 图片/字体、`shell.openExternal`、内联 PDF/HTML/SVG、任意 navigation/new window/permission；`nodeIntegration:false`、`contextIsolation:true`、`sandbox:true`、`webSecurity:true` 不变。图片读响应 Content-Type 必须属于安全位图白名单；Blob 类型来自校验后的 mime，不采用服务器未经验证的任意类型。
- 现有 `style-src` hash 与官方 Radix 样式不变；不引入 inline style/自定义视觉 CSS 新体系。CSP 变更需在 OpenSpec/UI 合同/安全测试中登记为唯一允许的扩宽，未获批准不能实现（§9 U-W09）。

### 4.7 导航、权限与下载安全

- 保持 `setWindowOpenHandler` 拒绝、`will-navigate`/`will-redirect`/`will-attach-webview` 拒绝、权限请求/检查全拒绝、`webPreferences` 四项安全设置；不为文件浏览/预览修改这些入口。图片 Blob URL 不导航；预览只用 Dialog。
- 保存必须经用户手势→Main 系统保存对话框；renderer 不传路径、不用 `<a download href=远程/Blob>` 让浏览器保存（文件下载走 Main），不自动打开。 
- 文件路径/object key/token/grant 不出现于窗口标题、URL、DOM 属性、错误文本和日志；不把 Files endpoint 暴露到 `desktop:info`。 
- 主要媒体在原生文件对话框里由用户选择；没有任意本机路径 IPC。 
- 原生文件对话框的自动化测试边界见 §6；不允许在生产 Main 加测试专用路径参数/环境变量绕过。 

### 4.8 Main/Preload IPC 测试矩阵（设计输入，尚未执行）

| 区域 | 必须用例 | 通过条件 |
| --- | --- | --- |
| 路由白名单 | 表 §4.2 每个新/旧 route 正例；未知路径/方法、内部路径、`/v1/file-grants`、`/v1/files*`、编码/遍历/双斜杠/URL/query 注入、非法 ID、超长路径、非法 query 键/值、错 body 键/类型/长度/数量 | 允许项正确转发；任何不在白名单或不合 schema 的输入拒绝；Files/grant 永不通过 `chat:request` |
| 参数边界 | 空/超长/控制字符用户名、负数/前导零/超出 63-bit ID、`limit` 0/101、`expected_epoch` 非数、`muted_until` 非时间、文件 content 非规范 JSON/含元数据/重复 key、超过 64KiB body、超过 2MiB response | 稳定错误、无转发/无副作用；响应上限/超时/取消不重试 |
| Preload 表面 | `window.syncwave.files` 暴露方法集合精确；无 `ipcRenderer`/原始 channel/token/grant/路径/任意 URL/`fetch`；事件可订阅/取消；参数非函数/未知事件忽略 | 静态与实际运行时检查通过；不出现 token 字段名 |
| 可信 frame/IPC | 非主 frame、非可信 URL、不存在的 sender、错误参数个数调用所有新 handler；新窗口/导航尝试；`contextIsolation`/sandbox/node 禁用实证 | 拒绝且无业务调用；不降低安全选项 |
| 上传 | `pickUpload` 只通过原生选择器；取消选择不建任务；非普通/空/超大/不存在文件拒绝；Content-Length 准确、文件名编码、purpose 正确；201 FileView 才 ready；`fs.stat` 变化/网络中断/服务 error 的真实失败；进度节流；背压；超时；取消立即终止；重试新 file_id；重复 uploadId 拒绝 | 真实字节核对、无整文件缓冲、无自动重试/续传、无成功误报；路径不泄漏 |
| Metadata/授权 | 1–50 项批量、超出/重复/空项拒绝；每项 message/favorite/owned 上下文；只向 Collaboration 取允许项；Files 404/401/503；malformed FileView；不支持类型 | 不允许项不返回/不探测；只给稳定错误；无 grant 输出/日志 |
| 图片读取 | thumbnail/original、非安全位图拒绝、畸形/超大/空响应、取消在途、关闭预览、撤回后/账号切换后取消、request 限流、`operationId` 重用/跨会话 | 只返回完整且有界安全位图；旧会话结果不交付；Blob 由 renderer 可 revoke |
| 保存 | 取消系统对话框、无权限/过期、用户取消、写入失败、中途取消、账号切换、目标覆盖行为、默认安全文件名 | 无路径泄漏、无假 saved、无临时文件泄漏、失败/取消清理 |
| 生命周期 | 登录/登出/账号切换、普通 token refresh、auth expired、窗口关闭、navigation/reload、主 frame 新导航；每个时点检查任务/句柄/定时器/侦听器释放 | 刷新不取消同账号任务；会话变化立即取消并隔离旧结果；无泄漏/串号 |
| CSP | 源码/生成 index.html/真实响应中 `img-src` 仅新增 `blob:`；`connect-src` 保持 none/self；无 `unsafe-inline/eval`；Blob 图片可显示、远程 URL/任意 scheme/导航/新窗/权限/iframe/object 被拒 | 仅受控图片源可用；非安全类型不可渲染；安全设置回归通过 |
| 错误/日志 | Files/Collab/Identity 故障、无 endpoint、错误 body、无 token；检查 renderer 可见状态与日志 | 稳定状态、无原始内部错误/凭据/路径泄漏；文本聊天不因文件失败而崩 |

---

## 5. 组件、可用性与界面文案

### 5.1 shadcn 组件清单与新增登记

- 直接复用现有官方 shadcn 源码：`Button`、`Input`、`Label`、`Textarea`、`Dialog`（及 parts）、`Alert`、`Badge`、`Card`、`Empty`、`Separator`、`ScrollArea`、`Avatar`、`Message`、`Bubble`、`MessageGroup`、`MessageHeader/Footer`，以及已安装的 `lucide-react` 图标。不新造基础控件替代它们，不引入第二 UI/表单/图标体系。
- **计划新增（实现前必须在桌面 UI 合同/OpenSpec 登记并验证受控依赖，不能直接当已可用）**：
  - `Sheet`：群信息/单聊资料侧面板，390px 全屏；确认对话框仍用 Dialog。
  - `DropdownMenu`：会话行、消息行、成员行、收藏项、附件操作；不用 hover-only 菜单。
  - `Popover`：emoji/sticker 选择器。
  - `Progress`：上传进度（需加可访问标签/值）。
- 不新增 `AlertDialog`（危险确认沿用现有 Dialog）；不新增 `Tabs`（使用标题分节，避免额外组件）；不引入 `Switch`/`Checkbox`/`ContextMenu`/Toast/日期库/图标库。若实现确需，应另行登记和评审。`radix-ui` 统一包已存在，仍以 shadcn 生成结果所需的最低依赖为准；不改依赖库类型和颜色体系。
- 组件源码放 `src/shared/ui`，业务在 `features/contacts`、`features/groups`、`features/files`、`features/stickers` 等 feature-first 目录中复用现有 `chatSession`/Query 规则；不把联系人/群/收藏写进 chat-store 作为正式实体，不建文件专用全局缓存。
- 不允许在页面自写大段视觉 CSS/hex 色板；只使用现有 shadcn/Tailwind 语义 token（`background/foreground/card/primary/secondary/muted/accent/destructive/border/input/ring` 等）和必要无障碍 utility。

### 5.2 信息架构与响应式

- 960×640 为桌面最小窗口；1280×800、1440×900 为桌面检查尺寸；390px 仅 renderer 响应式路径。不得出现整页横向滚动。
- 通讯录桌面：列表 280px + 详情弹性；窄屏：列表/详情单栏切换，返回保留滚动位置与可见焦点。右侧详情打开新的朋友/添加朋友/黑名单/联系人资料；窄屏进入后隐藏列表。
- Sheet：桌面右侧约 400px；390px 全屏；内部浮动区域独立滚动，长成员/收藏列表可滚动并虚拟化。成员资料子视图在同一 Sheet 内切换（不叠加第二个大 Dialog；确认 Dialog 可叠加在 Sheet 上）。关闭 Sheet 焦点回到头部触发控件；资料子视图返回焦点回到原成员行。
- 图片预览 Dialog 内容在视口内 object-contain，避免撑破；长文件名、群名、公告、用户名在卡片/行内换行或 `truncate` + 可访问完整名称；不因长文本改变布局导致横向溢出。
- Chat 消息气泡、附件卡、文件卡、表情网格在窄屏同样可达；菜单/选择器 Portal 定位并做碰撞翻转，不能被虚拟列表/容器裁切；选择器宽度不得超过视口。
- 旧消息列表加载更多、自动滚动到最新、草稿/发送焦点行为保持现有测试合同；新增图片高度变化须由虚拟列表测量更新，不能在滚动时跳动旧视口；缩略图加载后才占最终比例，避免假高度/假内容。

### 5.3 键盘、焦点、IME、辅助技术

- **菜单/行**：每个菜单触发是真实 `Button` 或 shadcn 触发，具备可访问名称；打开后按 Radix roving focus/方向键；Escape 关闭并把焦点还给触发点；在虚拟列表行重排/移除时，若焦点节点消失，把焦点移到列表容器/相邻行/标题，不丢到 body。菜单项 44px 目标。
- **Sheet/Dialog**：Radix 焦点陷阱、`role=dialog`、`aria-modal`、标题/说明（说明可 sr-only）；打开后焦点入内容，Escape 只关最上层，关闭后返回触发控件。危险确认默认焦点放在取消/安全动作（避免误 Enter），确认按钮用 destructive 变体且可用键盘操作。
- **撤回/群管理**：确认后焦点不得丢失；成员被移除后行消失，焦点转到成员列表/标题；群解散/退出后返回会话列表/主区标题；失败保留对话框，焦点留在错误/重试控件。打开 Sheet/确认前记录触发点；若触发点已被移除，有 fallback。
- **输入区/选择器**：原 textarea 的 IME composition 逻辑（`isComposing`/composition events）不能被新按钮或 Enter 逻辑打断；选择 emoji 时保存当前 selection，插入后恢复焦点和光标位置，不破坏已有文本/选区。Emoji Popover 打开时焦点进入面板/搜索，方向键在网格移动，Enter/空格插入，Escape 关闭并把焦点还给表情按钮；Popover 搜索/网格不在聊天 form 提交路径内，Enter 不会误发送消息。点击表情/插入后 Draft 通过 store 更新，文本发送仍只在 composer 中按原逻辑触发。表情按钮/附件按钮为 `type="button"`。
- **上传/附件**：附件卡进度条有 `role=progressbar` 或带可读文本的状态（“上传中 42%”，`aria-busy`）；取消/重试/发送按钮有文本/可访问名称；发送按钮只在就绪后可用；失败/取消状态用 `role=alert`/status 文本，不只红点/图标。原生文件对话框无法由页面焦点管理，关闭后焦点回到附件按钮/输入区。
- **图片预览**：Dialog 标题（“图片预览”或文件名）、关闭按钮、图片 alt（安全文件名或“图片”），加载错误文本；焦点陷阱/返回；不用颜色/闪烁表达不可用。 
- **禁用/只读**：composer 禁用时有可见文本原因（非好友/已被拉黑/本人被禁言/全员禁言/已离开群等）和可执行路径（添加好友/解除黑名单/等待/重试），并保留原有历史可读。不要用 `title` 唯一承载信息。
- **屏幕阅读器**：导航 `aria-current`；Pin/角色/禁言/未读有文本或 aria-label；计数只在完整数据上出现并有文本；`role=status` 礼貌播报更新中/成功，错误 `role=alert` 不自动消失；不堆叠重复 live 区域。 
- **对比度**：所有可读文字（含 placeholder、禁用原因、错误、进度、badge、文件卡）对有效背景 ≥4.5:1；只用主题 token/组件原生变体。禁止自造透明/低对比 disabled 文本（现有 Button 的 `disabled:opacity-50` 等会被对比度/测试审查；必要处改 token/组件原生方式并登记）。 
- **触控与窄屏**：新增交互目标（菜单项、收藏移除、附件卡按钮、文件保存、Sheet/Dialog 底部按钮、图标按钮）约 44px；hover 只作增强，触控/键盘必须可达；390px 无横向滚动、关键动作可达、长按不依赖。 
- **reduced motion**：spinner/加载用 `motion-reduce:animate-none`；Sheet/Popover/Dialog/Progress 动画使用 shadcn/Radix 原生过渡并尊重 `prefers-reduced-motion`；不新增自写动画，不依赖动画表达状态。

### 5.4 状态/错误/文案表

文案克制、短句；不出现“Phase 1”“sync token v3”“grant”“ACL”“Files 服务/对象存储”“30 秒授权窗口”“测试”等内部术语。版本不兼容显示真实必要状态，不是阶段徽标。

| 状态 | 呈现与建议文案 |
| --- | --- |
| 首次集合加载 | “正在加载通信录…” / “正在加载…”；按钮/计数不先显示 0；不显示空态 |
| 集合已有数据但同步中 | 保留数据，必要时行级/全局“正在更新…”；不显示假 spinner 成功 |
| 初次加载失败 | `role=alert`：“无法加载通讯录。”/“无法加载申请。”+“重试”；不显示“暂无好友/暂无新的朋友” |
| 完整空态 | “暂无好友”；“暂无新的朋友”；“黑名单为空”；同时保留真实“添加朋友/新的朋友”入口 |
| 查找/发送申请 | “未找到该用户。”；“暂时无法发送好友申请。”；“已是好友。”；“好友申请已发送。”——以服务端 outcome/错误为准 |
| 操作待同步确认 | “正在更新…”；“操作已提交，列表尚未更新。”+“重试刷新”；按钮 disabled，旧数据保留 |
| 版本冲突 | “群资料已更新，请刷新后重试。”/“群状态已变化，请刷新后重试。”；“载入最新内容”只在用户主动确认后替换草稿 |
| 非好友单聊 composer | “你们当前不是好友，无法发送消息。”+“添加朋友”路径；历史仍可读 |
| 被当前用户拉黑 | “你已将对方加入黑名单，无法发送消息。”；资料/黑名单提供解除路径（解除后仍需重新加好友） |
| 我/对方被禁言、全员禁言 | “你已被禁言，暂时无法发送消息。”（可显示服务端到期时间）；“全员禁言中，暂时无法发送消息。”；owner/admin 不误禁用 |
| 群已退出/被移除/解散 | 同步确认后移除群聊/关闭 Sheet；不保留可发送的假群聊；失败“无法更新群聊状态，请重试。” |
| 消息撤回 | “消息已撤回”；不残留文件/图片/下载/菜单，不出现假系统消息 |
| 文件元数据/内容 | “正在加载文件…”；“无法加载文件。”+“重试”仅网络/依赖错误；“文件不可用。”；“图片不可用。”；“表情不可用。” |
| 上传状态 | “上传中 42%”；“处理中…”；取消/失败时显示稳定原因；“重试”仅可重试失败可用 |
| 图片/大文件限制 | “文件过大。”；“不支持该文件类型。”；“图片无法使用。”；“文件为空。” |
| 协议/服务不兼容 | “当前客户端与服务版本不兼容，请更新后重试。”；阻断新的发送/上传/群/联系人写操作，不显示假空/假成功；不进入重连死循环 |
| 网络/服务异常 | “无法连接服务，请重试。”/“服务暂时不可用，请稍后重试。”；不自动重试未知写结果；文本聊天不受文件服务故障影响 |
| 文件过期/无权限 | 统一“文件不可用。”，不区分对象存在性；不把旧 Blob 当新授权 |

错误码映射（实现可放入 `.ts` 映射函数；未知 code 用通用文案，不显示原始服务 message）：

| code 组 | UI 文案 | 行为 |
| --- | --- | --- |
| `friendship_required` / `friend_request_unavailable` | “你们当前不是好友，无法发送消息。”/“暂时无法发送好友申请。” | 不泄露被谁拉黑；刷新真实关系 |
| `contact_request_conflict` / `contact_request_not_found` | “该申请已处理或不存在。” | 刷新申请集合，不自动重试动作 |
| `profile_version_conflict` / `acl_version_conflict` / `membership_epoch_conflict` | “群资料/群状态/成员状态已变化，请刷新后重试。” | 读取最新状态；不自动旧版本重试 |
| `muted` / `mute_all_active` / `owner_cannot_leave` / `owner_cannot_be_removed` / `owner_cannot_be_muted` | 与 §2.4/§5.4 对应的真实原因 | 保留原消息/输入；不伪造成功 |
| `member_exists` / `room_member_limit` / `not_group_room` / `direct_members_immutable` | “对方已在群聊中。”/“群成员已达上限。”/“仅群聊支持此操作。”/“该会话不支持此操作。” | 刷新后按真实状态 |
| `user_not_found` / `not_room_member` / `room_not_found` | “用户不存在。”/“你已不在该群聊中。”/“群聊不可用。” | 不改写/不删除未确认的历史 |
| `invalid_content_type` / `invalid_content` | “消息内容格式不正确。” | 不发送畸形内容；待发失败/移除 |
| `file_unavailable`/`file_not_found` | “文件不可用。” | 不重试、不泄露；清空视图 |
| `file_too_large` / `payload_too_large` / `unsupported_media_type` / `image_invalid` / `image_limit_exceeded` / `file_empty` | 对应 §5.4 限制文案 | 需用户另选文件，不自动重试 |
| `unauthorized` / `invalid_refresh_token` | 沿用现有登录过期流程 | Main 清理文件任务；AuthGate 处理 |
| `timeout` / `network_error` / `dependency_unavailable` / `invalid_response` | 网络/服务错误提示+手动重试 | 不自动重试未知写；读取可手动重试 |
| `protocol_mismatch`（客户端合成） | 版本不兼容提示 | 终止自动重连；阻止新写/传输 |
| 未知 code | “操作失败，请重试。”/“服务暂时不可用。” | 不显示技术细节 |

### 5.5 虚拟列表、性能与加载

- 长历史继续使用现有 `@tanstack/react-virtual` 消息虚拟化；新图片/文件行必须可测量，DOM 行数与总消息数无关。新图片/文件元数据只在行可见/overscan 时发起；不给所有历史消息预取元数据。滚动加载旧历史按现有 cursor/after_change 机制。
- 联系人/申请/成员/好友选择器/收藏/最近可超过一屏：使用现有虚拟化（@tanstack/react-virtual 已在依赖），固定/可测行高；固定列表约 44px 以上触控目标。不要渲染全部好友；不因 profile 查询加载回填造成每个列表项的 O(N) 重渲染。
- 资料未加载时列表不显示假名称；占位文本可用。资料请求并发上限（建议 4）和可见范围控制，避免打开 5,000 联系人触发数千请求；无全量资料预取/排序。
- 文件元数据请求合并（一次最多 50 项）；不因每条历史请求一次 IPC。图片只加载当前/overscan 行的缩略图；原图仅在用户打开预览时请求。
- 大集合 `/sync` 可能需要多页，UI 显示真实加载/等待；不通过增大单页响应超过 2 MiB 或截断页段解决。触发写后确认可能延长，仍按完整页段规则，不提前显示部分结果。
- 上传/下载不阻塞 UI 主线程；大文件读写在 Main 流式异步；renderer 不用 base64 与大 JSON 传字节。进度事件节流，防止每 chunk 重渲染。
- 不自动发起全量 profile/HTTP 列表刷新；客户端仅依赖 `/sync` 与用户操作/版本化读取。

### 5.6 危险/需要确认的操作

使用现有 Dialog + destructive 按钮，明确后果、取消可安全退出、进行中禁用重复提交；确认后服务端失败保留对话框和输入，显示真实错误。至少包括：

- 解除好友；加入黑名单（若影响好友/申请）；退出群聊；移除群成员；转让群主；解散群聊；开启全员禁言（影响所有普通成员）；移除我的表情/取消收藏；保存对话框覆盖确认由系统对话框负责（不重复自造）。
- 移除单个表情是否需要二次确认：建议需要（跨端消失、误触成本低但可恢复），文案说明从所有设备移除；如 lead 认为过重，可只使用菜单项 + 即时结果，但不能伪造成功。
- 撤回不弹确认（菜单动作 + 现有 P1 墓碑语义）；pending 不提供撤回。若 UI 合同要求确认，补 Dialog，不改服务端行为。
- 删除好友/拉黑/退出/解散等 owner 限制不满足时，不显示可点击的禁用按钮或显示带真实原因的禁用项；服务端仍校验。

---

## 6. 测试、证据与预算

### 6.1 真实测试环境前置（必须满足，不能用浏览器/mock 代替）

- **打包 Electron 运行路径**：必须在工作树重建当前包（`pnpm --dir syncwave-web pack:dir` 或固定等价命令），复制 `syncwave-web/release/win-unpacked` 到具有普通 ACL 的临时目录（如 `%TEMP%\syncwave-packaged-test`），通过 `SYNCWAVE_TEST_EXECUTABLE` 指向该目录中的真实可执行文件运行 Electron；每次测试使用新的临时 `--user-data-dir`。禁止使用旧包；禁止 `--no-sandbox`/`--disable-gpu`/关闭 sandbox 之类的绕过；工作区 ACL 导致的启动问题按[环境注记](../research/08-environment-notes.md)处理，不改产品安全配置。测试报告记录打包路径、构建 revision、Electron/Chromium 版本、命令、退出码和最终服务状态。
- **真实依赖**：真实 Identity、Collaboration、Realtime（Gateway，必要时双 Gateway）、Files、PostgreSQL、Redis、NATS/JetStream、MinIO；使用项目自有容器/卷/库/桶，不触碰其他项目资源。健康就绪检查（包括 Files 的 MinIO 依赖）必须先通过；不得用内存替身/固定成功/临时假 Files HTTP 服务替代最终验收（局部传输单元测试可用受控本地 HTTP 服务器验证纯传输逻辑，但不能作为真实 Files/授权/业务证据）。测试数据使用唯一后缀、真实账号、真实登录；清理只针对本轮测试归属的资源。
- **配置**：`SYNCWAVE_IDENTITY/COLLABORATION/REALTIME_ENDPOINT` 及 `SYNCWAVE_FILES_ENDPOINT`（默认/候选 17005）指向真实服务；任何 endpoint 只能由测试环境/Main 配置，renderer 不可选择。新环境配置和 platform/README 由 lead/platform 更新；本设计不修改配置。
- **真实文件对话框自动化**：原生选择器/保存对话框在 Electron 测试中不可由页面 DOM 直接驱动。首选操作系统级自动化驱动真实系统对话框；若不可稳定执行，唯一可接受的折中是在测试启动的真实 Main 进程内由 harness 替换 Electron `dialog.showOpenDialog/showSaveDialog` 的返回值，仅替换 OS UI 输入，不改变产品路径校验/流式上传/下载/授权实现，且产品代码不含测试路径/环境变量旁路。该边界必须在测试计划/证据中披露，不能把替换后的上传/下载当成真实系统对话框已验收；如不可接受，最终报告保留对应 `blocked`。不能用 renderer 传入本机路径/字节的测试钩子绕过。
- **取消/超时/背压确定性**：本机 loopback 传输快，取消测试需要可控慢速/延迟。允许在真实 Files 前放透明 loopback 限速/延迟代理作为故障注入边界（不替换 Files 逻辑、不伪造响应），或用真实大文件/其它验收标准允许的注入；具体手段必须由 lead/验收计划批准并记录，不能用 mock 上传结果。真实 Files/MinIO/PG 链路的成功/失败/字节校验不可省。
- **前序**：Files 服务/DB/角色/MinIO/NATS 引用事件流/Identity Files caller 等由 Files/platform 按设计完成并通过自身真实测试；Web 不先于这些前置启用文件/收藏 UI。旧 S1-S6 UUID 证据仅历史；当前/新 Feature 必须在新基线上重跑受影响既有测试。

### 6.2 测试层次

- 纯函数/单测（不需替代外部业务）：sync 页段 accumulator、版本合并、成员页版本、protocol v3 解析/拒绝、pending 迁移/规范内容、file view 合并/错误映射、chat-policy 白名单/body 校验、files-policy 参数/大小/错误、preload 表面静态检查、显示名优先级/预览文本。 
- Main 本地传输测试：使用受控本地 HTTP 服务器只验证流式/背压/超时/取消/大小/IPC 边界的传输逻辑；不能替代真实 Files 集成证明。仍须对真实 Files 运行下列 E2E。
- 真实集成/E2E：真实打包 Electron + 真实服务、真实双账号/双设备；涉及授权、对象存储、同步 reset、群/联系人/文件/表情的所有业务结论只能由真实链路证明。 
- 既有回归：`tests/electron.e2e.mjs`、`auth.e2e.mjs`、`chat.e2e.mjs`、`chat-two-node.e2e.mjs`、`chat-member-conflict.e2e.mjs`、`chat-history.e2e.mjs`、`chat-layout.e2e.mjs`、`chat-auth-refresh.e2e.mjs`、`chat-realtime-idempotent.e2e.mjs`、`chat-account-switch.e2e.mjs`、`chat-request-cancel.e2e.mjs`、`chat-pending.e2e.mjs`、`chat-reconnect.e2e.mjs`、`chat-sync-reset.e2e.mjs`、`chat-sync-recovery.e2e.mjs`、`chat-recovery-buffer.e2e.mjs`、`chat-stale-state.e2e.mjs`、`chat-two-room-recovery.e2e.mjs`、`real-backend.e2e.mjs`，以及 `chat-policy/security/protocol/pending/rooms/sync/validation/messages/health-policy` 等单元测试。流程变更（好友选择建房、召回菜单、群信息 Sheet）须更新这些测试的路径/可访问名称，但不删安全断言、不跳过。 
- 现有测试用固定用户名直接创建群/单聊的方式不再适用：测试前置须通过真实好友申请/接受建立好友，再建群/私聊；不得为了绕过门禁用假好友/绕过路径。 

### 6.3 E2E 场景矩阵（全部待真实执行，不声称通过）

**A. 联系人/申请/备注/黑名单**

1. A 用中文环境真实注册/登录；在添加朋友按精确用户名查找到 B，发送带附言申请；A 的新的朋友出发分组出现待处理（完整页段后），未处理数为真实值；A/B 第二设备同步后状态一致。B 接受：请求从待处理消失、联系人在双方/多设备出现（等待同步确认）；并发在另一设备再接受/拒绝同一申请显示冲突并刷新，不重复加好友。
2. 重复发送、反向 pending（B 已有对 A 的 pending 时 A 发送，按服务端 outcome 自动接受）、拒绝/取消/自我查找/不存在/非法输入/Identity 故障；UI 显示真实结果，不造假好友。重复 pending 不修改附言。
3. A 设置备注（含清空）并等待同步；B/其他用户/群资料都看不到 A 的备注；备注优先显示于单聊标题、消息发送者、群成员列表、资料卡；Identity 公开资料暂时不可用时显示占位但操作可用。
4. 解除好友：确认→待确认→同步完成从通讯录消失；双方关系/备注清理；旧单聊历史可读、composer 只读且说明真实原因；群成员/群聊不受影响；重新申请/接受后恢复可发送。另一个设备看到关系消失；失败（Identity 服务停等）保留旧数据并显示错误，不伪造成功。
5. 黑名单：对好友拉黑→从通讯录/申请移除/备注清理、单聊只读（历史保留）；对非好友拉黑→仅黑名单出现；被拉黑方无法新申请/新单聊/新邀请（群邀请需是好友），B 看不到谁拉黑了自己，也无显式“blocked”泄漏；A 黑名单管理可见 B；解除后不恢复好友/备注/pending，重新申请成功前提；不同设备/重连后同步一致。用户资料/群成员中的 block 入口可用；黑名单空/错误/重试。
6. 旧直接房间迁移：既有直接房间服务端有好友回填；新客户端单聊只读判断正确；旧群中非好友成员仍在且可正常发群消息；新群邀请仍只允许邀请人好友，不能邀请非好友。
7. 网络/同步失败：写入成功后阻止新同步，旧集合保留、待确认守卫保持、不能重复发动作，重试仅刷新；无服务端时初次加载不显示空。

**B. 群与置顶**

8. 新建会话：只显示真实好友；非好友不能通过 UI 选中/输入创建群/单聊；新建群初始成员全为好友；群名 0/1/60/61 字符边界；失败（成员同时解除好友/满员）返回真实错误，不添加假房间；成功使用服务端 RoomDetail 打开真实群，成员与标题来自服务端。
9. 三角色（owner/admin/member）：owner 可改资料/管理员任免/全员禁言/转让/解散；admin 可改资料/移除 member/禁言 member、不可操作 admin/owner；member 可邀请自己好友/退出、不可管理。权限 UI 按服务端角色变化，未知角色不提权，服务端始终拒绝越权。
10. 群资料并发：两个设备/两个管理员分别提交名称/公告，使用相同/过期 profile_version；成功者生效，另一设备收到 409 后刷新、保留输入/提示载入最新内容、不自动用旧版本重试；其他设备下一轮同步显示资料变化；不生成系统消息/不改变会话顺序/最近活动。公告 0/500 与名称 1/60 边界、HTML/文本安全渲染。
11. 成员列表：默认 50/下一页/加载更多/失败/版本不一致（并发角色改变/移除/邀请）重取，不混合 ac l 版本；管理员邀请好友/非好友/重复/满 500；成员移除、个人禁言/解禁、管理员任免、自身退出/转移/解散按矩阵。被禁言者新键拒绝、旧消息 ACK/历史不变；全员禁言普通成员 composer 禁用、owner/admin 可发；解除后恢复。新邀请入群用户的 `join_seq` 隐藏旧历史，离开后重入旧历史不可见；原群成员关系/历史不变。
12. 退出/解散：owner 无退出路径并看到真实限制；member 退出后经 post-mutation 同步从自己列表消失；owner 解散后所有成员在下一次同步/重连/打开时移除，文件消息新读取被拒（收藏另测），不显示可发送假会话；解散后不可再加入；被移除者后端的 403/404 与 UI 收敛真实。
13. 置顶：菜单/键盘切换置顶，服务端成功后排序（置顶优先、其余 last_activity/ID）、行内 Pin 可访问标识；重启/同账号设备/重连后同步保留；取消置顶恢复；置顶不改变未读/已读/最近活动、不产生消息/WS 帧；移除后重入默认未置顶，旧 pin 不覆盖新 epoch；失败保留原状态并可重试；无免打扰入口。

**C. 文件/图片消息**

14. 上传边界：真实选择 1KiB、1MiB、10MiB 文件上传；进度百分比与 Main 真实 sent/total，完成前不可发送，Files 201 ready 后出现可发送；发送 image/file 时 POST body 只含 `file_id`（检查不发文件名/大小/MIME/URL）；SHA-256 与 Files 下载/保存字节一致。文件 25MiB 上限/零字节/非法类型/空文件/伪装图片/压缩炸弹等由 Files/服务端拒绝时 UI 显示真实限制错误，不假成功。
15. 取消/失败/重试：用受控慢速传输取消在途上传，Main 真实中止请求且 UI 不生成消息/不显示假进度；失败可手工重试（新 file_id）；文件上传成功后取消/移除不建消息；测试中不自动续传/重试，UI 刷新后不恢复已取消任务；网络/依赖故障不影响文本聊天。
16. 发送/接收：A 发送真实图片/文件消息，B 通过 WS/历史/`/sync` 看到同一消息，气泡只先有 file_id；B 的可见文件元数据/缩略图/原图经 Main 授权读取；无权限/未登录/跨账号 file_id 读取被拒，renderer 不出现 token/grant/对象 URL；B 下载保存后字节一致；渲染服务端返回非法/非安全类型/畸形 content 时安全占位，不内联 HTML/SVG/PDF、不显示原 JSON。
17. 撤回/成员/解散：A 撤回文件消息后 tombstone 清空内容/预览/下载/菜单，B 的新读取授权被拒（grant 过期窗口按 Files 验证）；成员被移除/重入后旧文件读取被拒；群解散后文件新读取被拒；被移除者历史不可见；解除好友/拉黑不使既有单聊历史（含文件）不可读；收藏引用另有测试。已有旧 grant 在 TTL 内/已开始流按 Files 设计边界单独验证，不通过 renderer 读取。
18. 重复/幂等：同 `client_msg_id` + 同 content 重试返回原 ACK、不产生重复消息/重复文件引用/重复 UI 行；同键不同 file_id 冲突提示；上传响应丢失后重试得到新 file_id，不自动复用旧失败任务；调用侧去掉旧“自动 retry”假设。
19. 文件权限/可用性：Files/Collaboration/Identity 停服/恢复、过期与撤销（同账号退出/会话撤销）显示稳定不可用/重试；文件 404 统一无存在性泄漏；保存失败/取消不假 saved、不留下可误认为成功的文件；图片预览错误/加载状态真实。 

**D. 表情收藏**

20. 上传自己的图片为表情：正确 size/位图通过，非法类型/过大/损坏失败；上传成功后保存收藏（owner 路径）→ 等待 v4 完整页段 → 我的表情出现并可发送 sticker；另一设备同步出现；上传成功但收藏/同步失败时不显示假收藏、不自动发送。图片上传成功前不产生消息；不建 pack/命名目录/商店。
21. 收到 sticker 保存：菜单动作→等待 v4 同步→我的表情出现；另一设备可见；已撤回/离群/解散后收藏仍可读（active favorite 授权）；取消收藏→跨端从集合消失、新读取被拒（旧 grant TTL 按冻结边界）；重新收藏得到新版本/新授权；自身与对方设备互不影响原消息；普通 image 消息保存是否允许按 lead 冻结（若不允许，菜单不出现）。
22. 发送收藏/最近使用：从我的表情/最近使用发送 sticker，正文只含 file_id；服务端校验当前活跃收藏/owner；离开原房间/原消息撤回仍能发送有权限的收藏；取消收藏后最近中旧项发送失败显示真实错误/不可用占位，不偷偷降级为文本/文件。最近使用本地、不跨端同步、两账号隔离、最多上限/去重/最新在前；重启本地保留、退出/切换按 §3.10 规则；群头像无入口。
23. 表情不可用：Files 故障、元数据 404、缩略图失败、同步页段失败；我的表情/最近不闪假图、不显示假名称，真实错误/重试；无权限不泄漏 fileID 状态。

**E. 同步/协议/重连/账号**

24. v2 token → v3/v4 reset：使用真实旧 token（测试 fixture/真实服务版本策略）触发 `reset_required`；旧集合/目录在重建期间保持，完整新轮次后替换；v3 token 在 v4 客户端被判不兼容（不假空）；共享 room after_change v2 token 触发 reset 后历史基线/文件视图清理正确。旧 token 不写本地库。
25. 页段失败/取消/非法响应：部分页失败、响应缺字段、超 2MiB、错误段形状、`limit`/游标异常；不应用非法页、不推进、不丢旧集合；用户重试/恢复后完整替换。部分页不提前显示“完整”列表/计数。
26. 写后确认：联系人/黑名单/收藏写成功后必须由写后新轮次确认；当前同步轮期间并发写/慢页/失败/重试不误用旧轮结果、不重复写、不丢旧集合；确认完成后 UI 原子变化；失败保留旧数据并显示真实待确认。
27. WS 协议/重连：真实 Gateway 停止/恢复/重启下，新内容类型/撤回/已读/目录控制延迟、重连/校准恢复与现有测试一致；不再静默丢帧；非法/未知帧/版本错误进入明确错误/协议不兼容状态，不无限重连；旧 v2 WS 客户端（无版本声明/不支持版本）被真实 Gateway 1008/明确拒绝；服务端握手参数与 close code 必须由 Realtime 实现并测试。 
28. 账号切换/会话过期：上传/下载/预览在途时 logout/login 另一账号、auth expired、窗口 reload/关闭；Main 取消旧任务且旧事件/旧字节/旧 Blob 不归新账号；Query 清空、草稿/选择/弹窗/连接重建符合现有行为；待发按账号隔离仍不丢；最近使用按账号隔离。

**F. 安全/CSP/Main**

29. 在真实打包 Electron 下验证：无 Node/require/process 原生能力、不可任意导航/新窗、权限全拒、无 token/grant/路径在 renderer/日志/DOM/locals；任意 URL/外部文件协议/远程图片加载被 CSP 拒绝；Blob 只来自受控图片读取；原始 IPC 不存在；route 白名单负向全部通过；文件通道越界/路径遍历/size/内容类型/取消/账号清理矩阵（§4.8）全部通过；CSP 只新增 blob: 的静态与运行时证据。
30. 安全回归：`security.test.mjs`、`chat-policy.test.mjs` 新增断言；所有原安全断言保留；不得用放宽 CSP、关闭 sandbox、忽略失败/错误、写测试专用旁路换取通过。

**G. 可访问性/响应式/性能**

31. 键盘-only 完成：添加朋友→接受申请→设备注→拉黑/解除→新建群→群资料编辑→成员禁言/禁言解除→转让确认→解散确认→置顶→撤回→图片上传取消/发送→打开预览/关闭→保存下载→表情搜索/插入/收藏/移除；检查焦点陷阱/返还、Escape 层级、`aria-busy`/status/alert、菜单 roving focus、虚拟列表内 Portal 菜单。
32. 中文 IME 组合期间 Enter 不误发、emoji 插入不破坏组合/选区、Shift+Enter 换行；按钮 `type=button` 不提交聊天表单；390px 无横向滚动、Sheet/Dialog/Popover 不出界；长群名/公告/文件名/用户名、空/错/权限/冲突/文件不可用状态截图。
33. 对比度（含 disabled/placeholder/错误/progress/badge/文件卡）使用现有 `contrast.mjs` 或扩展对真实渲染元素测量，全部 ≥4.5:1；44px 目标、reduced-motion 仿真、屏幕阅读器可访问名称/角色；960×640、1280×800、1440×900、390px 检查并保留截图。 
34. 长/大性能：真实种子/数据下至少验证（规模由验收计划冻结）长历史（例如 100k 消息）、大会话/长联系人列表（例如 5,000 好友输入）、500 成员群、多个大文件消息；记录虚拟 DOM 行数、资料/元数据 IPC 数、批次大小、图片原图加载次数、主线程长任务、内存/Blob 清理、上传/下载排空/取消时间与错误分母；不得出现 O(N) 资料请求、全历史图片预取、无界响应/缓冲。墙钟硬阈值应在基线后由 lead/验收计划冻结，本设计不以未测数字声称达标。

### 6.4 安全、权限与证据预算

- 每个新增权限/路由/文件场景必须有正例与负例（越权、伪造 ID、旧版本、错误作用域、重复/乱序/取消/账号切换）。Web 不能通过只测成功路径或 renderer 自身状态证明权限；服务端真实拒绝必须由真实链路出现。
- 证据目录沿用 `docs/engineering/evidence/wechat-im-parity/<wave>/<attempt>/`；每次报告必须绑定最终 revision/工作树指纹、打包路径与构建时间、Electron/Chromium 版本、服务/镜像、镜像/依赖/环境、fixture/种子标识、真实账号/数据范围、命令、退出码、原始日志、截图/对比度结果、文件哈希（如测试字节）、清理结果和限制。任何实现/环境变化后旧证据失效，需重跑。
- 至少：双账号窗口 + 同账号双设备窗口分别的完整流程证据；失败/离线/重连/账号切换的真实证据；真实 Files/MinIO 字节与授权/撤销证据；UI 对比度/键盘/390px 截图；协议拒绝/旧 token reset 的原始服务日志或客户端/server 结果；没有 `--no-sandbox` 的运行命令和进程环境；不写秘密到证据。
- 性能/接口 P99 的硬门槛由后端/验收计划承担；Web 不宣称服务端 P99 达标。UI/客户端预算目标（待最终冻结）：可见/overscan 资料请求并发有小上限，单次 metadata ≤50 项、≤2 在途批；只加载缩略图、按需原图；每会话上传任务极限由 Main 限制，长文件流背压；同步响应不截断超过 2MiB；无全量资料/文件元数据预取。 
- 不声称已实现/已通过。当前没有 Files 服务、Web 新 UI/IPC、真实测试结果或新独立验收；旧 S6/旧同步 v2 证据不能替代本设计；最终由未参与实现的新独立 Agent 验收。

---

## 7. 需要其它 owner 提供的 API/依赖（输入清单）

以下均为“须提供/须冻结”，不是已存在事实。未冻结前 Web 不按这些草案开工；字段/方法名称变化时必须同步 Web/服务端/测试。

### 7.1 Collaboration

1. `/sync` v3 页段 `contacts`（`user_id`,`remark`,`created_at`）、`friend_requests`（pending，含方向、附言、时间）、`blocks`（`user_id`,`created_at`）；v4 `sticker_favorites`（`file_id`,`saved_at`）；完整枚举/版本/重置语义按 §3.3；sync/room after_change 共享 token codec 的 v3/v4 reset 行为；`/sync` 响应保留 2MiB 内真实数据。房间摘要新字段 `status`,`mute_all`,`profile_version` 与 membership `pinned`,`preferences_version`,`muted_until`；RoomDetail `announcement`,`member_count`；成员页顶层 `acl_version`。
2. 联系人/黑名单 API 按 §4.2 路径/方法/错误形状；不提供权威 HTTP 列表；写操作响应与幂等/终态冲突语义；拉黑/备注/移除对房间历史/群/成员的无影响行为；私密性错误码。`FriendRequestView` 返回方向和 pending 状态；接受/拒绝/取消不返回对方资料。
3. 群 API：全部按 §4.2；`PUT pin` 返回至少 membership_epoch + pinned + preferences_version（或等价 RoomSummary）；成员操作响应能支持版本化刷新；群资料/全员禁言/转让返回 RoomDetail；角色/成员边界（owner 唯一、owner 不能退出、500 上限、`join_seq`、`membership_epoch`、admin 语义）；`expected_*` 冲突稳定；错误码稳定映射（§5.4）。没有新 WS 通知帧；客户端靠操作响应/同步收敛。
4. 消息内容类型扩展：服务端接受 `text/plain|image|file|sticker` 的 `POST messages` 与 WS 内部发送共用校验；文件类 content 严格规范 JSON 单 file_id；消息历史/after_change/sync 返回同形状；撤回清空内容/保留 content_type 并接入 Files 释放；ACK 幂等/同键重试不重新校验文件安全；服务端验证 image/sticker 位图类是否由 Files 保证由 lead 冻结（§9）。
5. 读 grant 端点 `POST /v1/file-grants`（用户认证）：固定 item/context 请求、只返回允许项、响应形状/grant 字段/TTL 30s/签名；绝不把该路由列给 renderer 直接调用；不回调 Files 授权接口；Files/Identity 验证依赖。 
6. Files 引用事件/消息确认/撤回/解散/收藏释放按 Files 设计不进入 Web 客户端；Web 不消费这些 Outbox 事件、不建文件引用缓存；`file.grant`/token 不进入消息/同步/WS。
7. 服务端版本头（若 §9 U-W01 被批准）需和 Realtime 一起对所有相关 HTTP 路由强制校验；否则记录旧客户端风险。 
8. 收藏 API `POST /v1/stickers/favorites`（`file_id`, 可选 `source_message_id`）、`DELETE`，幂等/并发版本/来源可见性/文件可用性/权限失败；收藏跨端同步采用 v4 完整页段。 
9. 群/联系人/申请/黑名单/收藏的写响应要能在不污染完整集合的前提下验证；任何“写成功但响应丢失/409”行为需与 Web 待确认规则对齐。

### 7.2 Realtime

1. `/v1/sync` 透传 v3/v4（不解析新页段），Token/响应大小 2MiB 上限和错误 reset_scope 保持；对旧 token/token 版本不匹配输出 `reset_required`；对新客户端不支持版本需明确结果，不得截断页段/拼假数据。 
2. WS protocol v3：所有帧 version=3；`message.created` 等包含新 content 类型；服务端显式拒绝 v2/缺版本客户端。需提供可由 Main 声明的握手版本（候选 URL `protocol=3`）和稳定的协议拒绝 close code（候选 1008），在发送业务帧前执行；旧客户端无版本声明必须明确失败；客户端断开/重连不能绕过。不能用只替换服务端帧 version 而客户端仍可静默丢帧的方式。 
3. 正常断线/重连/路由/租约/会话撤销/4401/4408/1013 等既有语义不变；Web 增加新终态分类只针对协议不兼容，不把所有 close 当终态。 
4. 发布协调：Realtime Gateway/协议 v3 与 Collaboration 新消息校验同一发布窗口；旧 v2 客户端/服务端不得混用；token v3/V4 的 `/sync` BFF 行为和 Realtime 的旧客户端拒绝需一起验收。 
5. 若 HTTP 协议头方案获批，BFF 必须透传/校验（具体归 Realtime/Collaboration 协议），并在 `reset`/错误响应中不泄漏内部信息。 
6. 新内容类型不应产生新 WS 事件类型或对 Router 的路由语义；Web 不期待联系人/群/置顶/收藏的 WS 帧；不得用假消息或额外帧补 UI 即时性。

### 7.3 Files

1. 真实服务/独立 DB/迁移/角色/MinIO/桶/依赖 readiness/健康；`SYNCWAVE_FILES_ENDPOINT` 契约与本地端口/参数；仅项目资源。 
2. 外部 API：`POST /v1/files`（原生代理流式、单请求、必需 Content-Length；purpose/service；X-Syncwave-Purpose/Filename；201 FileView；错误码）、`POST /v1/files/metadata`（≤50 项，grant 规则）、`GET /v1/files/{id}/content`、`/thumbnail`、安全响应头/no-store/字节流/Range 等按 Files 设计；不返回对象 URL/key。 
3. FileView 的精确字段/大小/宽度、`has_thumbnail`、内容类型；仅安全位图 inline；通用文件 octet-stream/attachment；不做用户文件删除等。 
4. Identity 会话 + Collaboration 30s grant 验证：`X-Syncwave-File-Grant` 头、`iss/aud/sub/sid/fid/ctx`、`exp`、当前会话绑定；不回调 Collaboration；TTL 过期/未授权统一错误语义与 Files 设计对齐；grant 校验失败不读 MinIO；`owned_upload`（owner 未绑定）路径提供预览/内容授权。 
5. 内部 reserve 与消息确认/撤回/收藏引用按 Files 设计；确保读取 grant 的签发不依赖引用的“授权”语义；收藏/撤回/解散的读事实按约定。 
6. 稳定错误码映射（`file_invalid`等）与大小/类型/像素/帧限制；上传取消/失败/未绑定宽限/清理；支持 Web E2E 所需测试环境（真实 MinIO、可验证字节、测试桶/账号）和版本/健康状态。 
7. Files 端对 401/file_grant_expired/file_not_found 的响应头和错误正文不泄露内部细节；允许 Main 对一次性 grant 重取后重试（新请求）但不自动重放字节流。 
8. 群头像后置，不在本切片提供 UI/字段；为后续 `room_avatar` 上下文/引用保留接口但不提前启用。

### 7.4 Identity

1. 保持精确用户名查找 `GET /v1/users/by-username/{username}` 与公开资料 `GET /v1/users/{id}` 的语义/字段/权限；不为本轮新增用户目录/昵称或把联系人备注写入 Identity；短时间不提供批量 API（若后续提供，Web 可作为排序/资料加载优化，不改变同步权威集合）。 
2. 多设备/同账号多会话登录/刷新/logout/session revoke 继续支持；ws-ticket 机制与 Realtime 的 protocol 变更协调；Identity/上层的错误/状态码能被 Main/Web 稳定映射。 
3. Files 需要内部 caller/session verify（Files owner 设计）及与 Files/Realtime 的协作；Web 不直接调用内部接口。 
4. 公开资料缺失/服务不可用不影响联系人集合事实，Web 显示占位；Identity 返回的 `avatar_url` 不在本轮使用（无受控头像通道/CSP 不允许外链），不得要求 Web 渲染任意 URL。 
5. 明确 versioning/资料字段变更的接口兼容策略；本设计的数据读取不依赖 Identity 实时推送。

### 7.5 Platform/lead

1. 冻结协议/版本/数据契约：sync token v3/v4、WS v3 握手和拒绝方式、消息内容四种类型/单文件、30s grant、错误码；OpenSpec/方案字段/产品 UI 合同登记 Sheet/DropdownMenu/Popover/Progress 与 blob CSP；不把此草案当冻结规格。 
2. Electron Files endpoint/配置/测试环境（真实 Files/MinIO/DB/NATS/Identity caller）由 platform 集成；本设计不修改根配置/容器/依赖。若需 Files 健康/设置诊断，需显式 UI 范围与测试，不由 Web 假造。 
3. 接受或否决 §9 的未决项，特别是 HTTP 旧客户端拒绝、Files grant 响应形状、owned_upload 预览、联系人排序、一条消息单文件/无 caption 的输入区 UX、保存/撤回确认、图片 content 类型校验、grant 响应/群成员 API 字段。 
4. 验收预算/环境：真实打包 Electron 临时 ACL 路径、保留 sandbox；真实服务/最小种子规模；OS 对话框自动化边界与可控慢速传输注入方案；独立验收覆盖旧客户端拒绝/新协议/文件撤销窗口；任何无法执行的项如实留 `blocked`。 
5. 若需要旧客户端被 HTTP 层完全拒绝，与 Collaboration/Realtime 一起批准 HTTP 协议版本头/等价方案；否则在最终报告中记录残余风险，不以 WS 拒绝代替全部旧客户端拒绝。 
6. 批准新增 shadcn 组件/必要依赖与 CSP `blob:` 扩展的安全审核；不批准则采用备选或保留 blocked，不能降低安全设置求通过。

---

## 8. 迁移与实现顺序（仅设计，不执行）

1. **冻结前置**：lead 整合本草案与 Collaboration/Files/Realtime 设计；冻结 §9 未决项、页段/字段/API/错误/版本/文件 grant 契约；登记 UI 组件和 CSP 变更；更新 OpenSpec（含 G2 联系人/群 UI 从草案到修订规格）、任务和验收计划。实现前不写业务代码。 
2. **同步与页面基础**：扩展现有 token codec 客户端版本 gate、页段 accumulator/写后确认轮、RoomSummary 新字段合并、members acl_version、Query keys；Main 白名单新增 U03-U10/U06 路由并加严格 body/query 校验；保持 WS 当前版本直到文件消息内容类型切片。先以纯函数/真实服务集成测试证明失败保留/reset 等；用户界面可在好友/群 API 就绪后垂直推进。 
3. **联系人/群/置顶 UI**：启用通讯录工作区、联系人/申请/资料/备注/黑名单、群信息 Sheet/成员/角色/禁言/转让/退出/解散、新建会话好友选择、pin 菜单/排序；更新既有测试以真实好友前置；验证同步确认/守卫/未知权限/无假资料。 
4. **文件/图片消息**：服务端/Realtime/Files 就绪并通过前置测试后，发布 WS v3/JSON 校验/读 grant；Web 同窗口实现 protocol v3、main 文件通道/Preload、CSP blob、图片/文件消息渲染、输入区上传/取消/重试/发送、文件元数据读取视图、撤回/移除清理、错误占位；不在文件服务未就绪时提前显示入口。 
5. **表情/收藏**：启用 v4 favorites 页段，实现 sticker 消息/保存/我的表情/上传成为表情/最近使用/移除；若消息 sticker 内容类型已在 v3 端点启用，UI 仍不得在收藏能力未就绪时显示假“我的表情”；用户操作按对应页段版本门控。 
6. **整体回归/证据/独立验收**：按 §6 在最终工作树上重建打包 Electron 并跑真实服务、全量旧回归 + 新 E2E/安全/可访问性/性能；证据绑定 revision/环境；由未参与实现的新独立 Agent 审核；`passed/failed/blocked` 不得相互抵消；不自动提交/推送/归档/发布。 
7. **回滚策略**：旧/new 客户端不兼容混用；服务端回滚到不支持新消息内容类型/页段的版本时，new 客户端必须显示不兼容并禁用相关写/文件操作，不能静默降级为文本/假数据；已写入的文件消息不会在旧版本中正确显示，故不在有数据后单边回滚协议。旧本地数据迁移仅加性；不删除旧 pending/旧消息。 
8. **清理**：测试/开发资源仅清理本轮归属的项目数据；不删除用户未提交改动，不碰其它项目容器/卷/数据；真实用户文件/账号清理不在本轮。

---

## 9. 未决项、备选与需 lead 冻结点

| # | 未决/备选 | 本设计建议/影响 |
| --- | --- | --- |
| U-W01 | 旧客户端 HTTP 读写新消息语义如何显式拒绝？WS v2 拒绝不能阻止旧客户端通过 HTTP `/sync`/历史把文件 JSON 当文本 | **建议** Collaboration/Realtime 对所有消息内容/同步 HTTP 路由强制客户端协议版本头或等价方案，Web/Main 发送固定版本；与 token v3/v4 同窗口。若不做，旧 HTTP 客户端是已知风险，报告不能声称旧客户端被完全拒绝。需要新旧客户端/服务端协调测试。 |
| U-W02 | Realtime 的 WS v3 握手版本声明/拒绝参数与 close code | 建议 Main 在连接 URL 带 `protocol=3`（或 header/subprotocol 由 Realtime 冻结）；Gateway 在升级/发业务帧前校验，缺失/不支持时明确 close（候选 1008）；客户端将 1008 当协议不兼容终态并停止自动重连；需真实 Gateway 测试与旧客户端被拒证据。 |
| U-W03 | `/sync` 最终字段名/响应形状（`friend_requests` vs `contact_requests` 等）、v4 收藏页段是否与联系人在同窗口、收藏 API 响应/错误码 | 按 collaboration-design 当前草案命名并以 OpenSpec 冻结；Web 客户端编译目标版本与 UI 特性要一致。收藏与联系人同窗口可减少一次 reset，但 v4 页段仍会失效 v3 token；需 lead 排期。 |
| U-W04 | Files grant 端点响应具体形状/字段、Main `owned_upload` 预览路径、Files metadata 无 grant 的 owner-unbound 规则、上传返回 FileView、Files 对消息文件内容类型的校验强度（尤其 `image` 是否必须安全位图） | Web/Main 假设 grant 返回可按 file_id 对应的签名字符串；`owned_upload` 只用 Files 既有 owner 未绑定规则。若 Files 不提供 FileView/所有者预览或要求额外参数，Main/Preload API 与 §4.3 需修订。`image` 若不是位图，Web 只能安全占位；服务端/Files 应冻结是否强制类别，不能两边都不校验。 |
| U-W05 | `PUT /pin` 响应是否包含 `membership_epoch`；RoomDetail/members 响应的新字段/顶层 `acl_version` 是否落地 | 建议包含 epoch/pinned/preferences_version（或完整摘要），否则 pin 操作只能等下一完整 sync 轮，不能即时排序；members 顶层 acl_version 是跨页一致性的必要条件。若服务端不提供，Web 必须等待同步/重读，功能会变慢但不可伪造。 |
| U-W06 | 联系人排序与无批量资料 API | 本设计选择 `created_at DESC` 稳定倒序 + 按需资料；不做字母排序。若产品要求按显示名排序，需要 Identity 有界批量/排序接口或其它服务投影，属于额外 API/性能设计，不能在全量资料上 N 次请求后假装可扩展。需 lead 确认接受添加时间排序或另立实现。 |
| U-W07 | 一条消息一个 file_id 且无 caption 时的输入区发送模型：附件独立发送；一次只一个等待附件；文本和附件是否允许一次点击发送两条消息 | 本设计按消息契约（file_id only）选择附件卡独立“发送图片/文件消息”，文本 Send 只发文本；避免多消息一次点击与部分失败。若 lead 希望“文本+附件”一次操作，需冻结顺序/部分失败/幂等语义并重设计 UI/协议（可能需在服务端存储 caption 或发送多条）。一次一个附件是 M1 精简；多附件队列可后续扩展。 |
| U-W08 | 是否允许保存普通 `image` 消息为表情；上传自己图片作为表情是否要求先收藏再发；收藏数量上限/限流 | 默认仅保存 `sticker` 消息为表情 + 自己的图片上传（owner 路径）；不上传 PNG/图片消息的自动收藏。若 lead 纳入 image 收藏，菜单/API 可复用收藏接口，但必须验证来源可见性与 Files 安全位图；无数量上限/反滥用限流仍是风险，需独立设计。 |
| U-W09 | CSP `img-src blob:` 与新增 shadcn Sheet/DropdownMenu/Popover/Progress 的批准 | 需要安全/设计合同审批，登记到桌面 UI 合同和 OpenSpec；否则采用受控协议备选或保留 blocked。不能未批准先实现后再补文档。当前 UI 合同未登记这些组件；现有 `radix-ui` 统一包是否满足生成组件依赖须实现前核对。 |
| U-W10 | 原生文件选择/保存对话框的自动化边界，以及上传取消/慢速/超时/背压的确定性真实 E2E 注入 | 建议只替换 OS 对话框 UI，不改变 Main 文件流/服务端/授权；慢速用透明 loopback 限速代理或批准的等价故障注入，不能 mock Files 业务。若不能接受/无法稳定执行，相关 E2E 保留 `blocked`，不用浏览器/固定成功替代。 |
| U-W11 | 旧客户端被拒绝的证据方式（旧打包客户端构建/服务版本）与协议版本发布窗口 | 当前只有一个工作树，无法假设存在旧 v2 可执行包；至少用真实 Gateway 的原始 v2/缺失版本连接测试 + new client 对旧 token/服务端的测试。若要求真实旧打包客户端被拒绝的证据，需 lead 提供归档旧构建/环境，否则报告注明未覆盖。 |
| U-W12 | 最近使用的持久/清理：退出登录是否清除本账号最近项；最近图片失效项自动修剪还是显示不可用 | 本设计按账号隔离、默认不展示他账号；建议本地保留当前账号最近（重启保留），只清除内存和上传/文件视图；失效项不静默删除收藏，显示不可用/允许移除。若产品要求退出即清空或更多隐私，需冻结。 |
| U-W13 | 被 block 的错误码与隐私：被拉黑方是否得到显式提示；自己拉黑/对方拉黑的 UI 区别；非好友 block 入口 | 本设计只展示自己的黑名单与被拉黑后的通用错误；不显示“谁拉黑了我”。是否显式 blocked code 由 lead 隐私决策冻结；UI 不提前声称。拉黑确认文案假设不通知对方。 |
| U-W14 | 群管理细节：禁言时长预设（当前 24h vs 多档/自定义）、全员禁言/解除是否需二次确认、owner 角色变更/管理员取消是否需确认 | 本设计保留 24h + 解除；危险/大范围动作有确认；如需多档时长，应明确 UI/服务端时长/时钟语义并测试。不自动推断新权限。 |
| U-W15 | 群成员/资料/收藏的 HTTP 直接读与 `/sync` 的混合权威关系、版本重复/相等时的确定性；`RoomInfo` 的存储位置（独立 key vs 扩展摘要） | 本设计为减少重复权威把公告放读取视图、名称合并进摘要；若实现团队更愿意扩展摘要字段，必须保持同一版本守卫/单 Query 事实，不能让两个名称来源互相覆盖。最终 key/字段以 lead/实现评审冻结。 |
| U-W16 | Files 服务在桌面设置诊断中的显示、Files 健康（含 MinIO）与 endpoint 暴露 | 本设计默认 Files endpoint 只在 Main；不暴露 AppInfo。是否把 Files 加入设置诊断/健康卡增加工作量与信息面，需 lead 决定；不假装 Files ready。 |
| U-W17 | 账号 refresh 与文件任务生命周期：当前 Main 每次 `setTokens` 都增 `authEpoch`，需要新增独立 session epoch；是否允许文件任务在 token refresh 下继续 | 建议拆分 sessionEpoch/tokenEpoch；普通 refresh 不取消上传/下载，账号/退出/窗口关闭才取消。如果实现不拆分，刷新可能取消文件任务，违反“结果未知/进行中不中断”的 UX 和测试预算。 |
| U-W18 | 自动保存/打开通用文件/协议 CLI/系统“打开方式” | 本设计不做自动打开、外部 URL/程序调用；仅保存。若用户要求“预览/打开” PDF/Office 等，需独立安全设计（隔离预览服务/策略）；当前用户任务只要求文件/图片/表情渲染与预览，安全位图以外不内联。 |
| U-W19 | 同步确认造成最长集合刷新延迟/写后等待的 UX 取舍与性能成本 | 完整枚举是 lead 硬边界；本设计用写后立即驱动页轮次而非等 30s。若大联系人/收藏集合使写后等待过长，需要 lead 评估页预算/段独立轮次/Identity 批量或接受等待，不可用无版本 HTTP 列表/部分页偷偷替代。 |
| U-W20 | 群头像后置的实现接缝与未来字段/上下文 | 当前只保留 Avatar 槽位，不加 `avatar_file_id`、不显示上传入口、不发假图。后续切片需要 Files `room_avatar` 授权/上下文与 profile_version 晋级；本设计不提前承诺日期/字段。 |

---

## 10. 当前证据状态与不可声称项

- **没有实现**：当前工作树没有以上联系人/群/置顶/黑名单/文件/表情 Web UI，没有 Files 服务与 Main 文件通道，没有新的协议 v3/v4、消息内容类型、待发扩展、CSP `blob:` 或新的 shadcn 组件。不要引用本文任何“设计合同”当作已实现的 API/UI 契约。
- **没有新测试证据**：本文没有运行构建、单元、集成、Electron、安全、可访问性、性能或 EXPLAIN 测试；没有截图/对比度报告；没有真实 Electron 新版文件/群/联系人验证。§6 是**待执行的测试/证据计划**。
- 旧 S6、旧 token v2、旧聊天证据只能证明历史基线，不能覆盖本设计；旧工作树中的 Electron 启动限制仍需按环境注记在普通 ACL 临时路径重建打包运行，不能把 ACL 限制当产品失败/成功证据。 
- 服务端/接口性能 P99、数据库 EXPLAIN、Files 字节吞吐、MinIO/授权/撤销、WS 协议 v3 拒绝、旧客户端拒绝等证据分别属于 Collaboration/Files/Realtime/Verification 的后续实现；Web 只定义客户端依赖与测试需求，未声称这些通过。
- 最终验收由未参与实现的新独立 Agent 在最终 revision/环境执行；结论只能是 `passed / failed / blocked`；任何失败/阻塞不得被其他通过项抵消；`passed` 不自动授权提交、推送、合并、归档、发布或生产部署。
