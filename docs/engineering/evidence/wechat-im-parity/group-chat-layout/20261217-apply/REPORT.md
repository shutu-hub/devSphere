# im-group-chat-layout / Web + Electron 自测证据

日期：2026-12-17；负责人：impl-web；分支：`refactor`；基线 HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（改动全部未提交）。状态：**布局实现自测、完整回归及 approved supplemental live verification 已完成；pin 既有测试缺陷经测试-only 修复后 live 复验 3/3，admin/owner sidebar management E2E 1/1，500-member real scale E2E 经两次 fixture 失败/修正后第 3 次 1/1 通过（683.8s），Files/Stickers/G2/chat 回归全部通过；最终独立验收尚未执行**。本文件不替代独立验收，也不隐藏失败、失败尝试或剩余缺口。

## 1. 环境与构建绑定

- Windows 10.0.26300.0，Node `v24.24.0`，pnpm `10.10.0`，Electron `45.7.0`；live 服务为 v4 sync/WS v3 组合；Web 未重启任何共享服务。
- 最终布局包（所有下面 live 测试使用）在普通 ACL 临时路径 `%TEMP%\syncwave-im-group-layout-web`，保持 sandbox/contextIsolation/webSecurity，未使用 `--no-sandbox`：
  - `同频.exe` SHA256：`47343D12379E2496A0A25E50281154D907BBFD86F7BCE079BA2FD895CA36D0B4`
  - `resources/app.asar` SHA256：`2FEB00FA7F87D46F9BFD5D8A67D777E7F6C93A4C3064D7643BBE1D7BE46BD833`
- 环境/版本/哈希见 [logs/environment.txt](logs/environment.txt)；关键源码指纹见 [file-manifest-sha256.txt](file-manifest-sha256.txt)。
- 本轮没有新增运行时依赖；没有修改 `syncwave-rust/**`、后端 API/迁移/sync v4/WS v3/文件授权协议，也没有修改 OpenSpec 业务规格。布局只使用既有 shadcn/Tailwind/Lucide 与 `@tanstack/react-query`；CSP 未放宽（沿用 im-files/im-stickers 边界）。
- live 服务：v4 切流与性能窗口由 lead 协调；布局 live 测试在 final performance window 结束后执行。测试时 17001–17005 `/health/ready` 为 200（[logs/live-services.txt](logs/live-services.txt)）。Web 未触碰身份/协作文档或后端数据迁移。

## 2. 交付摘要（Web-only）

- **桌面宽布局**：active 群聊在 ≥1280px 视口显示主聊天区 + 常驻右侧 `<aside aria-label="群信息侧栏">`；现有三栏壳、消息列表、composer、文件/表情/发送/同步/只读状态未改。960–1279px 与 390px 继续使用既有“群信息”按钮打开的 G2 Sheet；390px 为全宽 Sheet。
- **群聊头部**：真实群名 heading 的名称保持原群名（不把人数拼进可访问名称）；独立文本显示真实成员数及加载/不可用状态。成员数来自既有 `useRoomInfo` Query；在成员 ACL 版本变化及侧栏自身添加/移除后刷新。
- **侧栏成员区**：真实成员搜索（中文输入）、头像网格；成员 tile 展示真实资料/角色/禁言状态并打开真实成员资料/操作菜单；真实“添加”打开内联 FriendPicker；真实“移出”进入按权限过滤的移出选择并通过既有确认 Dialog 执行。搜索触发真实成员分页加载和真实 profile 读取，呈现加载/总数/无匹配/资料错误状态；侧栏本身也有“加载更多/显示更多”真实成员分页入口。
- **群资料/头像/管理**：复用既有 G2 `GroupProfileSection`（名称/公告/版本冲突/权限/编辑）与 `GroupAvatarSection`（Files room_avatar 真实上传/替换/移除）；复用服务端权限矩阵的成员 menu 覆盖禁言/解除、管理员任免、转让、移除、self 退出；群主全员禁言/解散、非群主退出控件保留。确认 Dialog、真实错误、403/409 刷新、焦点归还沿用既有行为；危险确认默认安全动作由共用 `ConfirmDialog` 提供。
- **范围守卫**：没有实现或显示群二维码、查找聊天内容、入群需确认、群聊备注、我的群昵称、语音/视频、麦克风、截图等参考图范围外入口；没有假成员、假头像、假成员数、假成功。`tests/security.test.mjs` 增加静态守卫，实际 E2E 检查禁入标签为 0。
- **归属与复用**：仅新增侧栏组件/纯权限模型与相关样式结构；G2 `GroupInfoSheet` 原行为、DOM/测试属性保持，旧 Sheet 仍是窄屏回退和宽屏完整管理入口。新增 `groupMemberActionIds`/`canRemoveGroupMember` 纯规则供新侧栏使用，2 个规则测试；侧栏不复制第二套正式实体缓存。
- **测试**：新增 `tests/chat-group-layout.e2e.mjs` 与 `tests/group-member-model.test.mjs`；安全测试增加布局静态断言；为布局新增的侧栏成员按钮更新 `tests/chat-g2-a11y.e2e.mjs` 一处选择器，使其仍定位会话列表（行为/断言不变）。

## 3. 实际执行结果

| 命令/批次 | 退出码 | 结果 | 日志 |
|---|---:|---|---|
| `pnpm.cmd typecheck` | 0 | 通过 | [logs/typecheck.log](logs/typecheck.log) |
| `pnpm.cmd lint` | 0 | 通过（0 warnings） | [logs/lint.log](logs/lint.log) |
| `pnpm.cmd test` | 0 | **88/88** 单元测试通过（含新成员权限模型 2 项与布局安全守卫） | [logs/unit-tests.log](logs/unit-tests.log) |
| `pnpm.cmd build` | 0 | Vite + Electron Main 构建通过 | [logs/build.log](logs/build.log) |
| `node --test tests/chat-group-layout.e2e.mjs` | 0 | **1/1** 新布局真实 Electron E2E 通过（25.1s） | [logs/group-layout-e2e.log](logs/group-layout-e2e.log) |
| 完整聊天回归批次（16 文件，含 chat/two-node/history/layout/auth/realtime/account/pending/reconnect/sync*/stale/two-room 等） | 0 | **18/18** 通过（387.9s） | [logs/chat-full-regression.log](logs/chat-full-regression.log) |
| `chat.e2e.mjs` | 0 | 1/1 通过 | [logs/chat-layout-regression.log](logs/chat-layout-regression.log) |
| `chat-g2-a11y.e2e.mjs` | 0 | 1/1 通过（侧栏存在时 Sheet/390/对比度/44px 仍通过） | [logs/chat-layout-a11y.log](logs/chat-layout-a11y.log) |
| `chat-groups.e2e.mjs` | 0 | 1/1 通过（G2 群管理 + Sheet 在宽侧栏存在下通过） | [logs/chat-layout-groups.log](logs/chat-layout-groups.log) |
| `chat-member-conflict.e2e.mjs` | 0 | 1/1 通过 | [logs/chat-layout-member-conflict.log](logs/chat-layout-member-conflict.log) |
| `chat-contacts.e2e.mjs` | 0 | 1/1 通过 | [logs/chat-layout-contacts.log](logs/chat-layout-contacts.log) |
| `chat-layout.e2e.mjs` | 0 | 1/1 通过（桌面断点、390px、对比度、目标尺寸、reduced-motion） | [logs/chat-layout-responsive.log](logs/chat-layout-responsive.log) |
| `chat-files.e2e.mjs` + `chat-files-faults.e2e.mjs` | 0 | **2/2** 通过（真实附件/群头像/文件与故障回归） | [logs/chat-layout-files.log](logs/chat-layout-files.log) |
| `chat-stickers.e2e.mjs` | 0 | **1/1** 通过（真实收藏/表情回归在宽侧栏存在下通过） | [logs/chat-layout-stickers.log](logs/chat-layout-stickers.log) |
| `chat-two-node.e2e.mjs` | 0 | 1/1 通过 | [logs/chat-layout-two-node.log](logs/chat-layout-two-node.log) |
| `chat-sync-limit.e2e.mjs` | 0 | 1/1 通过 | [logs/chat-layout-sync-limit.log](logs/chat-layout-sync-limit.log) |
| `chat-pin.e2e.mjs` | **1** | **2 pass / 1 fail**；失败为既有测试缺陷（见 §6） | [logs/chat-layout-pin.log](logs/chat-layout-pin.log) |
| 单独重跑 pin 第一项 | **1** | 复现同一失败（非偶发） | [logs/chat-layout-pin-rerun.log](logs/chat-layout-pin-rerun.log) |
| `chat-pin.e2e.mjs`（Phase 2 all-clear 后，测试-only 修复已应用） | 0 | **3/3 pass**（33.4s） | [logs/chat-pin-rerun-final.log](logs/chat-pin-rerun-final.log) |
| `tests/chat-group-layout-management.e2e.mjs`（真实 admin/owner 侧栏流程） | 0 | **1/1 pass**（23.0s） | [logs/group-layout-management-e2e.log](logs/group-layout-management-e2e.log) |
| `tests/chat-group-layout-scale.e2e.mjs` 第 1 次 | **1** | **0/1**；fixture seeding 阶段 Identity register 500，Electron 未启动；已创建 399/499 目标账号 | [logs/group-layout-scale-e2e-attempt1.log](logs/group-layout-scale-e2e-attempt1.log) |
| `tests/chat-group-layout-scale.e2e.mjs` 第 2 次（approved：3 workers + seed auth bounded 5xx retry） | **1** | **0/1**；499 账号/好友创建全部成功、seed retry 日志为空，随后 fixture group creation `POST /v1/rooms` 400 `invalid_request`；Electron 未启动（见 §6.3） | [logs/group-layout-scale-e2e-attempt2.log](logs/group-layout-scale-e2e-attempt2.log) |
| `tests/chat-group-layout-scale.e2e.mjs` 第 3 次（lead 批准的修正 fixture：真实 500 成员群） | 0 | **1/1 pass**（683.8s）；真实 500 成员、真实分页/资料加载后搜索找到最后成员 | [logs/group-layout-scale-e2e-attempt3.log](logs/group-layout-scale-e2e-attempt3.log) |

说明：初始 `chat-pin` 第一项失败与两次 scale fixture 失败均保留在证据中，**不被其它通过项抵消**。pin 原有失败仅在测试-only 修复后重新运行为 3/3；500-member scale 的前两次失败均在 fixture 阶段（第 1 次服务端 register 500，第 2 次测试 fixture 的 null member IDs），第 3 次修正 fixture 后真实 UI 搜索通过。其余结果为上述最终包退出码 0。`commands-executed.txt` 保存了命令与退出码。

## 4. 新布局真实 Electron E2E 覆盖

`tests/chat-group-layout.e2e.mjs` 的通过运行（真实 Identity/Collaboration/Files/Realtime v4；无后端/成员/文件替身）：

- 真实账号 A(owner)、B(admin)、C(member)、D(A 的好友) 与真实群；B 通过真实角色 API 设为 admin；A 通过真实 Files 上传 room_avatar 并 PATCH 真实群头像/公告；B 发送真实种子消息。
- A 以 UI 登录 1280×800：真实群名 heading、头部成员数 `3 位成员`、真实群头像、公告；右侧常驻侧栏含搜索框、成员头像网格、添加/移出、成员真实资料与操作菜单、资料/公告、头像、群主管理控件。
- 成员搜索筛选真实数据：搜索 C 的显示名后 C tile 可见、B tile 消失；清空后恢复。
- 真实成员操作：A owner 打开 C 成员菜单，确认存在真实禁言/设为管理员/转让/移除菜单；执行 **设为管理员 → 取消管理员 → 禁言 24 小时 → 解除禁言**，每步都等待真实 Query/同步后的 UI 状态；菜单 Escape 焦点归还触发按钮。
- 真实添加/移除：A 打开 Add，FriendPicker 显示真实好友 D；点击邀请后 D 出现在真实成员列表且头部/侧栏成员数更新为 4；Remove 模式列出可移出真实成员，选择 D 经确认 Dialog 移除后 D tile 消失、计数回到 3。
- 真实 composer：发送文本消息，消息出现在真实消息列表；文件/表情回归另由 `chat-files`/`chat-stickers` 在同一构建通过。
- 窄屏回退：960×640 侧栏消失（侧栏 `<aside>` detached），头部成员数仍在；同一布局通过“群信息”打开真实 Sheet；390×844 Sheet 宽度实测为全宽；关闭 Sheet 后焦点回到“群信息”按钮；各断点无整页横向溢出。
- 权限：C 切回 UI 登录后，“移出”按钮为真实 disabled，无 owner 的全员禁言/解散控件；A/B 成员 tile 不出现 C 可执行的成员操作；C 自己 tile 只有 self 退出操作；C 通过侧栏 group management 的“退出群聊”确认后由真实服务端退出，群从目录消失。
- 无障碍/安全：1280 对比度、按钮 ≥44px；960/390 Sheet 对比度/目标尺寸；菜单 Escape 焦点；无假能力标签（群二维码/查找聊天内容/进群需群主/群聊备注/我在本群的昵称/语音通话/视频通话/截图）；console/page errors 为空。

### 4.1 补充 admin/owner sidebar management E2E（1/1 pass，23.0s）

`tests/chat-group-layout-management.e2e.mjs` 在最终布局包上通过：

- admin B（真实 admin 角色）：无 owner 的“解散群聊/开启全员禁言”控件，有“退出群聊”；不能操作 owner；对 member C 的菜单只有“禁言 24 小时/移除成员”（无任免管理员/转让）；执行真实禁言/解除、经 FriendPicker 邀请真实好友 E、经确认 Dialog 移除 E；成员数从 3→4→3。
- owner A：通过侧栏“编辑群资料”真实改名/写公告，保存后聊天头部与侧栏更新；通过侧栏“设置头像”+Main 原生选择（test harness 替换对话框）真实上传 Files room_avatar 并显示；执行“开启全员禁言/关闭全员禁言”确认；通过成员菜单“转让群主”确认把群真实转给 B，随后 A 侧栏 owner 控件消失、出现退出。
- owner B：退出并以 B 登录后侧栏显示 owner 控件；通过侧栏“解散群聊”确认，真实解散后群行从目录消失。
- 无产品代码修改；console/page errors 为空；截图见 §5。

### 4.2 500-member real scale E2E（1/1 pass，683.8s；第 3 次执行）

`tests/chat-group-layout-scale.e2e.mjs` 通过真实 Identity/Collaboration 公共 API 建立 500 成员群（owner + 499 目标），使用真实打包 Electron：

- 真实 fixture：499 个目标账号注册/登录、499 个好友关系建立后，真实 `POST /v1/rooms` 创建群成功；只读数据库核对 room `650912159701680128` 的 active member 数为 500。
- 真实 UI：打开群后头部与侧栏都显示 `500 位成员`；初始成员页不包含第 499 个目标成员；在侧栏搜索其真实显示名后，侧栏加载全部真实成员分页/profile，最终显示该成员 tile。截图见 §5。
- seed retry/error 日志为空（第 3 次无 5xx/网络重试）；Electron 未出现 console/page errors；无假成员、无 SQL 种子。
- 前两次 fixture 失败保留在 §6.3，不计入通过；其根因分别为服务端 register 500（未再复现）和测试 fixture 的 `undefined` member IDs（测试代码修正后通过）。

截图：[500-member search](screenshots/group-layout-500-search.png)（500 位成员、真实成员搜索找到最后成员；真实姓名等为测试数据）。

## 5. 截图与布局摘要

截图由真实打包 Electron 在真实群数据下生成（位于 [screenshots/](screenshots/)）：

- [1280×800 宽桌面：常驻群信息侧栏](screenshots/group-layout-1280.png)：群聊主区 + 320px 侧栏，真实群头像/群名/成员数、成员搜索与 3 人头像网格、成员角色/禁言/操作入口、添加/移出、群资料与资料编辑、群头像区。侧栏独立滚动。
- [1440×900](screenshots/group-layout-1440.png)：更宽聊天主区 + 同侧栏，布局稳定、无横向溢出。
- [搜索状态](screenshots/group-layout-search.png)：成员搜索即时过滤真实当前群成员。
- [admin B 侧栏状态](screenshots/group-layout-admin.png)：admin 侧栏、真实成员数、角色/禁言标签、Add/Remove、无 owner-only 控件。
- [owner A 编辑后侧栏](screenshots/group-layout-owner-edit.png)：真实改名、公告、Files 群头像与 owner 管理视图。
- [500-member real search](screenshots/group-layout-500-search.png)：真实 500 成员群的成员计数与搜索最后成员结果（真实公开 API 创建；截图中的测试用户名）。
- [960×640](screenshots/group-layout-960.png) 与 [960×640 Sheet](screenshots/group-layout-960-sheet.png)：窄桌面侧栏退出、真实 Sheet 回退，composer/消息仍可用。
- [390×844](screenshots/group-layout-390.png) 与 [390×844 全宽 Sheet](screenshots/group-layout-390-sheet.png)：单栏聊天与全宽群信息 Sheet。

布局映射参考图只采用信息架构：群聊消息 + 真实群信息侧栏、成员搜索/网格与添加/移出、真实群名/公告/头像和管理。参考图中的范围外能力未添加任何可点击入口、数据占位或假按钮。

## 6. 失败/缺陷与根因（不隐藏，含已修复项）

### 6.1 `chat-pin.e2e.mjs` 第一项失败（既有测试缺陷，非布局回归；测试-only 修复后 live 3/3）

- 失败位置：pin 菜单打开时通过 `getByRole('button', {name:'会话操作，未置顶'}).boundingBox()` 读取会话行 pin 触发控件，30s 超时。
- 复现：同一失败在**布局前包**（exe `6E58AB37…`）与布局包上均出现；`chat-pin.e2e.mjs` 其余两项通过。
- 根因（非 live 分析，详见 [logs/pin-root-cause.txt](logs/pin-root-cause.txt)）：
  - 该项目 DropdownMenu 使用 Radix 默认 `modal = true`；打开的 modal menu 通过 Radix `hideOthers` 将菜单外应用内容标记 `aria-hidden`。触发控件仍在 DOM 中，关闭菜单后重新可访问，但 Playwright `getByRole` 在菜单打开时不会匹配 aria-hidden 背景。
  - 非 live 探针（本地 Electron 45.7 + Playwright 1.66 临时页）：对 aria-hidden 容器内带 aria-label 的按钮，`getByRole` 计数 0，CSS 定位器计数 1，boundingBox 可测，兄弟菜单项可访问。证明是测试在菜单打开后使用角色定位器的时序问题。
  - 这是 WAI-ARIA modal menu 的预期行为；没有发现 pin 触发控件被移除、缩小或产品逻辑回归。
- **最小修复（仅测试代码，已 live 复验）**：在 `tests/chat-pin.e2e.mjs` 中先 focus 并读取/断言 pin 触发控件 boundingBox，再按 Enter 打开菜单；原有菜单项尺寸、焦点、Escape 与后续 pin 行为断言保持不变。应用代码零改动。
- Phase 2 all-clear 后在最终布局包 live 复验：**3/3 pass**（33.4s；日志 [logs/chat-pin-rerun-final.log](logs/chat-pin-rerun-final.log)），包括最初失败的第一项。原先的失败日志和根因分析继续保留；没有产品代码修复，因为根因不在产品逻辑。
- 过程披露：上述非 live Electron probe 于 2026-12-17 09:13:36–09:14:56Z 运行（本地临时 Electron 45.7 应用，无 live API/项目数据访问），verify-performance 同期检测到 `electron.exe` 进程；已立即向 lead 披露并确认停止。Phase 2 期间未再启动任何 Electron/打包应用/live API 测试；该事件与布局实现及 pin 根因判断无关，但可能影响该性能尝试，需由性能 owner 处理。

### 6.2 既有测试选择器适配（已修复，非产品失败）

- `tests/chat-g2-a11y.e2e.mjs` 在宽桌面查找备注为“老友”的会话行；新侧栏同时提供真实成员“老友”的资料/操作按钮，导致无作用域的 `/老友/` 按钮选择器有 3 个匹配。已将该处选择器限定到会话列表 `aside[aria-labelledby="conversation-title"]`，断言与行为不变；随后回归通过。

### 6.3 500-member scale E2E：两次 fixture 失败与第 3 次通过（不隐藏）

为验证 500 成员的真实分页/搜索，在 Phase 2 all-clear 后共执行三次真实 fixture 尝试；前两次失败保留，第 3 次在 lead 批准修正 fixture 后通过。全过程没有伪造成员、SQL 注入数据或绕过公开 API。

- **第 1 次**（6 并发 seed workers）：399 个目标账号（加 owner 共 400 个）创建成功后，Identity `POST /v1/auth/register` 返回 `500 internal_error`（request_id `61026b0ecb1f4b1e87cca3256291fead`）。测试在 242s 失败；Electron 未启动。日志 [logs/group-layout-scale-e2e-attempt1.log](logs/group-layout-scale-e2e-attempt1.log)，补充上下文 [logs/group-layout-scale-attempt1.txt](logs/group-layout-scale-attempt1.txt)。
- **第 2 次**（lead 批准的 focused retry；新 suffix；seed concurrency 3；仅 seed register/login 边界 5xx/网络重试，测试代码）：499 个目标账号及 499 个 owner-target 真实好友关系全部创建成功；seed error/retry 日志为空（第 2 次没有出现 5xx/网络重试）。随后通过真实公开 API 调用 Collaboration `POST /v1/rooms` 时返回 `HTTP 400 {"code":"invalid_request"}`（request_id `e6e4003104038cc4198c7f499ffae354`）。测试在 674s 失败；Electron 未启动。日志 [logs/group-layout-scale-e2e-attempt2.log](logs/group-layout-scale-e2e-attempt2.log)、[logs/group-layout-scale-seed-errors-attempt2.log](logs/group-layout-scale-seed-errors-attempt2.log)、[logs/group-layout-scale-attempt2.txt](logs/group-layout-scale-attempt2.txt)。
- 第 2 次失败后先做了只读诊断（499 个目标账号存在且 ID 为 18 位；499 个好友关系存在；owner ID 不在目标中；序列化 create-group JSON 为 10,543 bytes；DB 无对应 room），随后在非 live 代码审查中定位**根因在我的 scale fixture 测试代码，而非产品/后端**：register/seed register 的响应是 `{ user: UserRow }`，测试却把外层 payload 存为 `{ user: payload }`，随后 `target.user.id` 为 `undefined`，`JSON.stringify` 把 499 个 member ID 变成 `null`，Collaboration 正确返回 400 `invalid_request`。fixture 修正为保存真实 `user.user`；应用/后端代码零改动。按 lead 指示先停止，获得对修正后单次复跑的批准后才执行第 3 次。
- **第 3 次**（lead 批准的修正 fixture；新 suffix；3 seed workers；保留 seed auth bounded 5xx retry）：499 个目标账号及 499 个真实好友关系创建成功；seed retry/error 日志为空；真实 `POST /v1/rooms` 创建群成功（room `650912159701680128`，只读核对 500 active members）；随后真实打包 Electron 打开该群，头部/侧栏显示 `500 位成员`，初始页不含第 499 个目标，搜索其真实显示名后加载全部分页/profile 并找到该成员。**1/1 pass**（683.8s；无 Electron console/page error）。日志 [logs/group-layout-scale-e2e-attempt3.log](logs/group-layout-scale-e2e-attempt3.log)、上下文 [logs/group-layout-scale-attempt3.txt](logs/group-layout-scale-attempt3.txt)、[logs/group-layout-scale-seed-errors-attempt3.log](logs/group-layout-scale-seed-errors-attempt3.log)，截图 [screenshots/group-layout-500-search.png](screenshots/group-layout-500-search.png)。
- 第 1、2、3 次尝试均留下真实测试账号/好友/群数据（无删除 API，未清理），属于已批准的测试数据成本。500-member 侧栏加载/搜索现由第 3 次真实 UI E2E 验证；第 1 次 Identity register 500 的根因未进一步定位，但第 2、3 次在并发 3 下均未再出现 5xx。

## 7. 未覆盖/未完成与残余风险

以下项目未在本轮实现者自测中被逐项 live 执行，最终独立验收应补跑或明确接受（已由补充 E2E 覆盖的 pin/admin/owner 项不再列出）：

1. **Identity seed 观察项**：第 1 次 scale fixture 在 6 并发注册时遇到一次 Identity `register` 500（399 账号已成功）；根因未进一步定位。第 2、3 次在 seed 并发 3 下没有出现 5xx。该偶发服务端错误不是布局缺陷，也没有阻断最终 500-member UI 验证；若后续复现，应由身份服务 owner 调查。
2. **焦点/键盘/IME/reduced-motion 的全面矩阵**：已测侧栏成员菜单 Escape 焦点、Sheet 关闭焦点、搜索键盘可达、44px 与对比度；未逐项遍历侧栏全部 Tab 顺序、侧栏确认 Dialog 焦点归还、IME 组合与 reduced-motion 专项。既有无障碍/聊天回归批次（含 IME 历史/布局/reduced-motion）通过。
3. **外部成员变化刷新**：侧栏成员搜索会刷新首页并加载分页，头部成员数在 ACL 变化后刷新；但其他用户的跨端成员增删在侧栏网格中的实时可见性未专项 E2E（G2 成员冲突测试在 Sheet 路径通过）。
4. **侧栏群头像移除/冲突路径**：management E2E 已验证侧栏内群资料编辑与 Files 头像设置；通过侧栏执行“移除群头像”、以及侧栏编辑时的资料版本冲突重试未逐项执行（既有 Files/Sheet 回归覆盖底层实现）。
5. **测试数据成本**：三次 scale fixture 共创建约 1,397 个真实测试账号和好友关系/群（399 + 499 + 499 个目标账号，外加 owner 账号），无删除 API 未清理；已获 lead 批准。独立验收环境若要求干净数据，应知悉该成本。
6. 独立 Agent 最终验收未执行；不进行提交/推送/归档/部署。

## 8. Phase 2 后补充 live 执行结果

在 lead 的 Phase 2 all-clear 后按批准顺序执行：

- **pin 复验：3/3 pass**（test-only 修复；无应用代码改动；日志 [logs/chat-pin-rerun-final.log](logs/chat-pin-rerun-final.log)）。
- **admin/owner sidebar management E2E：1/1 pass**（日志 [logs/group-layout-management-e2e.log](logs/group-layout-management-e2e.log)；覆盖 §4.1）。
- **500-member scale E2E：第 3 次（修正 fixture 后）1/1 pass**（683.8s；真实 500 成员、真实分页/资料加载后搜索找到最后成员；日志 [logs/group-layout-scale-e2e-attempt3.log](logs/group-layout-scale-e2e-attempt3.log)）。前两次 fixture 失败及原因见 §6.3；未隐藏。该测试保留为 opt-in，不纳入默认回归命令。
- Phase 2 all-clear 后仅执行了 pin、management、scale 三个 approved supplemental 测试；无其它 live Electron/live API 测试。补跑阶段新增修改仅测试/证据/合同文档，无 backend/Rust/OpenSpec 业务规格/依赖变更。
- 原准备计划保留在 [RERUN-PLAN.md](RERUN-PLAN.md)（其末尾补充了执行状态）。第 3 次的成功基于 lead 批准的 fixture 修正（修正测试端 target user 映射，不是产品/后端改动）。

## 9. 证据清单与复现入口

- 报告/哈希/环境/命令：[REPORT.md](REPORT.md)、[file-manifest-sha256.txt](file-manifest-sha256.txt)、[logs/environment.txt](logs/environment.txt)、[commands-executed.txt](commands-executed.txt)。
- 静态与构建日志：`logs/typecheck.log`、`logs/lint.log`、`logs/unit-tests.log`、`logs/build.log`。
- 新布局 E2E：[logs/group-layout-e2e.log](logs/group-layout-e2e.log)。
- 补充 live：[logs/chat-pin-rerun-final.log](logs/chat-pin-rerun-final.log)、[logs/group-layout-management-e2e.log](logs/group-layout-management-e2e.log)、[logs/group-layout-scale-e2e-attempt1.log](logs/group-layout-scale-e2e-attempt1.log)、[logs/group-layout-scale-e2e-attempt2.log](logs/group-layout-scale-e2e-attempt2.log)、[logs/group-layout-scale-e2e-attempt3.log](logs/group-layout-scale-e2e-attempt3.log)、[logs/group-layout-scale-attempt1.txt](logs/group-layout-scale-attempt1.txt)、[logs/group-layout-scale-attempt2.txt](logs/group-layout-scale-attempt2.txt)、[logs/group-layout-scale-attempt3.txt](logs/group-layout-scale-attempt3.txt)、[logs/group-layout-scale-seed-errors-attempt2.log](logs/group-layout-scale-seed-errors-attempt2.log)、[logs/group-layout-scale-seed-errors-attempt3.log](logs/group-layout-scale-seed-errors-attempt3.log)。
- 回归：`logs/chat-layout-*.log`、`logs/chat-full-regression.log`。
- 截图：[screenshots/](screenshots/)（1280/1440/960/960-Sheet/390/390-Sheet/search/admin/owner-edit/500-search）。
- pin 根因：[logs/pin-root-cause.txt](logs/pin-root-cause.txt)。
- 后补计划：[RERUN-PLAN.md](RERUN-PLAN.md)。
- 设计/验收参考：[群聊消息与群基本信息布局 UI 合同](../../../../group-chat-layout-ui-design-contract.md)、[验收计划](../../../../group-chat-layout-acceptance-plan.md)、[OpenSpec change](../../../../../openspec/changes/im-group-chat-layout/design.md)、[参考图](../../../../reference/wechat-group-chat-layout-reference.png)。
- 本报告只覆盖 Web/Electron 布局自测；后端/性能/故障窗口的证据由相应 owner 提供。
