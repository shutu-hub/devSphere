# Identity 真实依赖验收计划（任务 4.1 冻结）

日期：2026-12-18（Asia/Shanghai）；更新：2026-12-19；分支：`refactor`；对应任务：[im-core-capabilities tasks](../../openspec/changes/im-core-capabilities/tasks.md) 4.1。状态：**验收计划冻结；4.2-4.10 已按各自任务实现并有阶段真实依赖自测证据（4.10 见 §3 执行状态），相关 UI 最终验收与 IDN-PERF/IDN-FAIL 最终矩阵尚未执行，本文件不是整体通过声明**。

关联：[Identity 契约](im-identity-contract.md)、[Identity 规格](../../openspec/changes/im-core-capabilities/specs/im-identity/spec.md)、[design](../../openspec/changes/im-core-capabilities/design.md)、[验收计划骨架](im-core-capabilities-acceptance-plan.md)、[IM 核心设计](../../openspec/changes/im-core-capabilities/design.md)、[项目验收标准](acceptance-standard.md)、[开发规范](development-standards.md)、[WS v5 协议契约](im-ws-v5-protocol-contract.md)、[桌面 UI 合同](desktop-ui-design-contract.md)、证据索引、任务 4.1 契约冻结证据。

## 1. 适用范围与执行门槛

本计划覆盖任务 4.2-4.10、相关 UI 任务（11.11/11.12/11.13/11.15）和最终复核中的 Identity 部分。每个实现任务在其 `REPORT.md` 中逐项映射本计划用例；用例通过只能证明被测版本/环境/时间窗口，不等于最终独立验收通过。

执行门槛：

- 4.2 必须先以真实 PostgreSQL 验证迁移、回填、约束、无外键和 runtime/migrator 权限；迁移未验证前不得进入依赖新列/表的功能验收。
- 4.3-4.7 必须用真实 Identity、PostgreSQL、Redis、Realtime 双 Gateway 与真实 v5 WS 测试；当前代码没有依赖时先完成前置任务，不能以单元测试/mock 代替。
- 4.8/4.9/4.10 已完成真实依赖自测；4.10 的端到端/负向/撤销/泄漏检查完成，但 IDN-PERF/IDN-FAIL 完整性能与故障矩阵仍与 12.3/12.4 共担、尚未执行；相关 UI 最终验收未执行；缺少某能力时对应用例标 `blocked` 或保持未完成，不能把 4.10 其他通过项写成全部通过。
- 任务要求 `业务通知不能冒用身份` 的实际发送越权断言还依赖任务 8.3 的业务通知发送路径；4.6 先验证 Identity 的真实身份/等级/发送者资格，最终验收必须叠加真实发送负向证据。依赖未完成时该场景不能单独宣称通过。
- 任何真实依赖不可用、权限/环境未授权或必要 fixture 无法生成，都按项目标准登记 `blocked`；禁止以 mock、内存替身、固定成功或跳过断言求绿。`blocked` 不能由其他通过项抵消。
- 所有证据绑定工作树/revision、镜像/二进制哈希、环境变量键名（值不输出）、fixture ID/计数、命令、退出码、观察窗口和失败分母；日志不得包含密码、访问/refresh token、WS 票据、service token、连接串或未脱敏个人数据。
- 不执行未获授权的提交、推送、归档、生产部署或 live 数据变更。测试使用测试专用数据库/用户/会话/分片/端口/服务身份，不复用或清理他人数据。

## 2. 真实依赖、fixture 与数据规模

### 2.1 真实依赖与本阶段拓扑

- 真实 PostgreSQL（Identity 独立库，迁移角色/runtime 角色分开）与 Redis（AOF/测试专用键空间或隔离库）。
- 真实 NATS（Core 提示和必要 JetStream/流配置按实际依赖使用）、至少两个真实 `realtime-gateway` 进程及真实 `realtime-push` 路径。
- 真实 Identity HTTP 服务、真实 v5 WebSocket 握手（`Sec-WebSocket-Protocol: syncwave.ws.v5`）和现有一次性票据消费；presence 使用 v5 契约，不使用 v4 帧冒充。
- 真实打包 Electron（Windows 预览）连接真实后端做 Identity UI；不得用普通浏览器页面或 fixture 替代最终 Electron 证据。若 UI 任务尚未实现，UI 用例保持未完成/blocked，不阻塞已独立的 Identity HTTP/WS 用例以虚假方式“通过”。
- 业务通知发送的端到端部分使用任务 8.3 的真实消息/队列/Identity；不自行复制发送实现。

### 2.2 阶段 fixture（最低）

由真实服务创建/控制，冻结 ID、用户名、等级、设备/会话、连接和计数：

- 至少 200 个普通注册用户，覆盖等级 0 和 1；至少 2 个 allowlist 平台管理员；至少各 1 个等级 2 的受控业务账号和等级 3/4 的通知账号；通知账号无凭据。
- 至少 20 个多设备用户，其中至少 2 个在两个受支持平台（如 `win32`、`linux`）各有一条有效连接；至少 100 个真实并发在线连接分布在 Gateway A/B；最终 12.4 在共享 fixture 上扩展为至少 500 个在线设备。
- 预置 5,000 条用户命令（遵守每用户 100 上限，覆盖多种 type/uuid）和 10,000 条用户客户端配置（至少一个用户有 500 个配置键，供分页/索引测试）。
- 至少 50 个撤销/过期会话、空白/超长/异常 platform 值的真实 device 记录（通过受控登录或测试 fixture 生成，用于规范化与列表/强制下线边界）；不得在日志中输出 token。
- 已存在用户、凭据、会话、device 的数据作为迁移前后基线；迁移测试验证计数不丢失。
- 测试账号/密码由夹具生成并通过受控文件/环境传递，不进日志；生产凭据/真实业务账号不使用。

### 2.3 token、allowlist 与安全配置

- 测试用两个独立 Identity 实例或重启后的测试实例配置测试专用 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS`；不在 live 服务上擅自改 allowlist。
- 现有 service token 使用测试配置；新增 Notifications caller 只在服务落地后按其测试配置使用。任何新增/扩大 scope 必须以权限负向用例证明。
- 测试服务不得指向 live 消息 worker 的分片；presence/WS 测试的 Gateway 使用测试节点/实例，避免影响 live 连接。

## 3. 规格需求、场景与端点覆盖

### 3.1 Requirement 覆盖

| Requirement（来自 [im-identity spec](../../openspec/changes/im-core-capabilities/specs/im-identity/spec.md)） | 主要用例 |
|---|---|
| 账户、会话与多端登录 | IDN-SESSION-01、IDN-SESSION-02、IDN-SESSION-03、IDN-SESSION-04、IDN-SESSION-05、IDN-SESSION-06、IDN-UI-01 |
| 用户公开资料与按权限查询 | IDN-PROFILE-01、IDN-PROFILE-02、IDN-PROFILE-03、IDN-PROFILE-04、IDN-PROFILE-05、IDN-UI-01 |
| 用户设置与客户端扩展数据 | IDN-SET-01、IDN-SET-02、IDN-SET-03、IDN-SET-04、IDN-UI-01 |
| 在线状态与状态订阅 | IDN-PRESENCE-01、IDN-PRESENCE-02、IDN-PRESENCE-03、IDN-PRESENCE-04、IDN-PRESENCE-05、IDN-UI-02 |
| 系统通知账号与通知发送权限 | IDN-NOTIFY-01、IDN-NOTIFY-02、IDN-NOTIFY-03、IDN-NOTIFY-04、任务 8.3 的真实业务通知发送负向用例 |
| 资料和设置变化的跨服务收敛 | IDN-CONV-01、IDN-CONV-02、IDN-CONV-03、IDN-CONV-04、IDN-UI-01、IDN-UI-02 |

### 3.2 规格场景覆盖

| 需求 | Scenario（精确名称） | 用例 |
|---|---|---|
| 账户、会话与多端登录 | 同一账户的两台设备 | IDN-SESSION-01 |
| 账户、会话与多端登录 | 单设备登出不影响其他设备 | IDN-SESSION-02 |
| 账户、会话与多端登录 | 强制下线 | IDN-SESSION-03 |
| 用户公开资料与按权限查询 | 更新本人资料 | IDN-PROFILE-01 |
| 用户公开资料与按权限查询 | 越权修改被拒绝 | IDN-PROFILE-02 |
| 用户公开资料与按权限查询 | 按授权查询用户 | IDN-PROFILE-03、IDN-PROFILE-04 |
| 用户设置与客户端扩展数据 | 全局接收设置持久化 | IDN-SET-01 |
| 用户设置与客户端扩展数据 | 客户端配置互不越权 | IDN-SET-02 |
| 用户设置与客户端扩展数据 | 用户命令增删改查 | IDN-SET-03 |
| 在线状态与状态订阅 | 多端在线状态 | IDN-PRESENCE-01 |
| 在线状态与状态订阅 | 订阅与断线清理 | IDN-PRESENCE-02 |
| 在线状态与状态订阅 | 撤销后不继续在线投递 | IDN-PRESENCE-03 |
| 系统通知账号与通知发送权限 | 创建通知账号需要管理权限 | IDN-NOTIFY-01 |
| 系统通知账号与通知发送权限 | 受权创建通知账号 | IDN-NOTIFY-02 |
| 系统通知账号与通知发送权限 | 业务通知不能冒用身份 | IDN-NOTIFY-03（Identity 资格）；真实发送负向依赖 8.3 |
| 资料和设置变化的跨服务收敛 | 客户端资料变化在多设备收敛 | IDN-CONV-01、IDN-CONV-03、IDN-UI-01 |
| 资料和设置变化的跨服务收敛 | 资料更新失败不发布 | IDN-CONV-02 |

### 3.3 端点覆盖（契约中的全部外部/内部方法与路径）

| 分组 | 方法/路径 | 主要用例 |
|---|---|---|
| Auth | `POST /v1/auth/register` | IDN-SESSION-01、IDN-PROFILE-01、IDN-SEC-01 |
| Auth | `POST /v1/auth/login` | IDN-SESSION-01、IDN-NOTIFY-02、IDN-SEC-01 |
| Auth | `POST /v1/auth/refresh` | IDN-SESSION-04、IDN-SESSION-06 |
| Auth | `POST /v1/auth/ws-ticket` | IDN-SESSION-01、IDN-SESSION-04、IDN-PRESENCE-01 |
| Auth | `POST /v1/auth/logout` | IDN-SESSION-02、IDN-SESSION-06 |
| Auth | `GET /v1/auth/sessions` | IDN-SESSION-01、IDN-SESSION-05、IDN-UI-01 |
| Auth | `POST /v1/auth/force-logout` | IDN-SESSION-03、IDN-SESSION-04 |
| User | `GET /v1/users/me` | IDN-PROFILE-01、IDN-UI-01 |
| User | `PATCH /v1/users/me` | IDN-PROFILE-01、IDN-PROFILE-02、IDN-PROFILE-05 |
| User | `GET /v1/users/{user_id}` | IDN-PROFILE-03、IDN-CONV-01 |
| User | `GET /v1/users/by-username/{username}` | IDN-PROFILE-03 |
| User | `POST /v1/users/batch` | IDN-PROFILE-03、IDN-PERF-01 |
| User | `PATCH /v1/users/{user_id}` | IDN-PROFILE-02、IDN-NOTIFY-02 |
| User | `GET /v1/admin/users` | IDN-PROFILE-04、IDN-SEC-01 |
| User | `POST /v1/admin/users/account-check` | IDN-PROFILE-04 |
| User | `PUT /v1/admin/users/{user_id}/app-manager-level` | IDN-NOTIFY-03、IDN-NOTIFY-04 |
| Settings | `PUT /v1/users/{user_id}/global-recv-opt` | IDN-SET-01、IDN-UI-01 |
| Settings | `GET /v1/users/{user_id}/commands` | IDN-SET-03、IDN-SET-04 |
| Settings | `POST /v1/users/{user_id}/commands` | IDN-SET-03 |
| Settings | `PUT /v1/users/{user_id}/commands/{type}/{uuid}` | IDN-SET-03 |
| Settings | `DELETE /v1/users/{user_id}/commands/{type}/{uuid}` | IDN-SET-03 |
| Settings | `GET /v1/users/{user_id}/client-config` | IDN-SET-02、IDN-SET-04 |
| Settings | `PUT /v1/users/{user_id}/client-config` | IDN-SET-02、IDN-SET-04 |
| Settings | `DELETE /v1/users/{user_id}/client-config` | IDN-SET-02、IDN-SET-04 |
| Settings | `GET /v1/users/{user_id}/client-config/page` | IDN-SET-04、IDN-PERF-01 |
| Presence | `POST /v1/users/online-status` | IDN-PRESENCE-01、IDN-PRESENCE-04、IDN-PERF-01 |
| Notification | `POST /v1/admin/notification-accounts` | IDN-NOTIFY-01、IDN-NOTIFY-02 |
| Notification | `GET /v1/admin/notification-accounts` | IDN-NOTIFY-02、IDN-NOTIFY-04 |
| Notification | `GET /v1/admin/notification-accounts/{user_id}` | IDN-NOTIFY-02、IDN-NOTIFY-04 |
| Internal | `POST /internal/v1/auth/sessions/verify` | IDN-SESSION-04、IDN-PERF-01、IDN-SEC-01 |
| Internal | `POST /internal/v1/auth/ws-tickets/verify` | IDN-SESSION-04、IDN-PRESENCE-01 |
| Internal | `POST /internal/v1/auth/sessions/status` | IDN-SESSION-04、IDN-PERF-01 |
| Internal | `POST /internal/v1/auth/sessions/status-batch` | IDN-SESSION-04、IDN-SEC-01（9.6 Notifications caller；1..1000、256KiB、撤销/过期/不匹配/force-logout） |
| Internal | `POST /internal/v1/users/batch` | IDN-CONV-01、IDN-PERF-01 |
| Internal | `GET /internal/v1/users/{user_id}/commands` | IDN-CONV-03（4.9 Collaboration-only 同步读取） |
| Internal | `GET /internal/v1/users/{user_id}/client-configs` | IDN-CONV-03（4.9 Collaboration-only 同步读取） |
| Internal | `POST /internal/v1/users/receive-settings` | IDN-CONV-01、IDN-PERF-01 |
| Internal | `POST /internal/v1/users/notification-senders/verify` | IDN-NOTIFY-03、IDN-CONV-04 |

WS presence 帧（`presence.subscriptions`、`presence.snapshot`、`presence.updated`、`presence.background`）按 [WS v5 契约](im-ws-v5-protocol-contract.md) 由 IDN-PRESENCE-02/03/04/05 和 IDN-UI-02 验证；其内部 Core NATS/租约重读由任务 4.7 补证。

任务 9.6 的跨服务扩展（Notifications caller 可调用 `sessions/verify`，以及仅 Notifications 的 `sessions/status-batch`）及其真实 PostgreSQL/Redis 结果见 任务 9.6 REPORT；本节新增行的真实集成结果（`auth_integration` 29/29）不改变本计划对 Identity 公开用户能力的冻结范围。

4.9 执行状态（2026-12-19）：`/v1/sync` v5 新增 `profile`、`user_commands`、`client_configs` 本人权威页段；identity 内部读取与 command/config 当前值经真实 Identity/PostgreSQL 验证。隔离 136 栈上：新增 Identity 内部接口/权限边界用例 **1/1**（真实 service caller、user token/缺 token、非法分页 query、缺失用户与真实命令/配置分页），Collaboration `sync_v5_integration` **7/7**（本任务用例覆盖双设备 profile/命令/配置与 HTTP 完全一致、limit=1 分页、旧 token 重连更新、跨设备/非同步 token 拒绝、缺失用户 503），真实 Identity TCP 不可达的分页失败用例 **1/1**（失败无 token，恢复后同一 token 续页成功），真实双 Gateway 多设备 E2E 通过（含登出后分页 401 无 token），既有命令/配置回归、unit **19/19 + 70/70** 通过。边界：4.10/11.11/11.15 的最终端到端与 UI 未执行；2.4/2.5 已收口最终唯一组合 token 与全部权威页段（见 任务 2.4/2.5 REPORT）；非当前/旧 token 的既有协议语义由当前 v5 codec 与既有 sync 回归覆盖，本任务不新增旧格式读取。详见 任务 4.9 REPORT。

4.10 执行状态（2026-12-19）：真实隔离 142 栈完成 Identity 端到端、负向、身份撤销和资料泄漏收口。完整 `auth_integration` **31/31**、lib **19/19**；真实 Gateway 安全 E2E 中 A 的 7 条跨用户/管理路径全部 403、B 私密数据不改且不出现在 A 响应/公开资料、B 登出后 access token 401 且独立 Gateway WS 关闭 4401、A HTTP/WebSocket 保持、11 个容器日志敏感值 0 命中（任务 4.10 REPORT）。边界：IDN-PERF-01..03、IDN-FAIL-01..04 完整性能/故障重复矩阵未在本轮执行，仍由共担的 12.3/12.4 负责；本轮不宣称相关行通过。

## 4. 测试用例

### 4.1 迁移、回填与权限

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-MIG-01 | 用真实 Identity migrator 分别从空库和当前 0001/0002 基线执行到 0003；查询新列、默认值、CHECK、主键、索引、FK=0、既有 users/credentials/sessions/devices 计数与哈希不变；runtime 能 DML 不能 DDL；重复执行/重启无破坏性副作用。 | 4.2；迁移命令、SQL 输出、版本信息、镜像/二进制哈希。 |
| IDN-MIG-02 | 对 ex/global_recv_msg_opt/app_manager_level、命令 type/uuid/value/ex、配置 key/value 的 CHECK 逐一写入非法值，断言全部失败且无部分行；重复复合主键失败；runtime DDL 权限拒绝。 | 4.2；约束负向断言、SQL 错误与行计数。 |
| IDN-MIG-03 | 按冻结的受控初始化路径（配置 allowlist 的平台管理员、迁移/种子/受管 API 设置的初始等级）创建初始事实；断言迁移本身不把既有用户变成 2/3/4；通知账号为真实 users 行且无 credentials；种子可重跑不重复。 | 4.2/4.6；种子/初始化脚本或受管接口调用、任务说明、前后计数。 |

### 4.2 账户、会话与多端

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-SESSION-01 | 真实注册/登录同一用户到两个受支持平台设备；每个登录创建独立 device/session；双方 token 可访问真实端点；`GET /v1/auth/sessions` 显示两条活跃会话、当前会话正确、分页/排序正确、不返回 token/哈希；数据库计数与响应一致。 | 4.3；双设备 HTTP/DB 断言、无 secret 字段检查。 |
| IDN-SESSION-02 | 设备 A 用 `POST /v1/auth/logout` 指定自身 session_id；A 的 access/refresh/未消费 WS 票据失败，B 仍可访问；A 对应会话重复登出仍 204 且不影响 B；指定他人/不存在 session 返回 404；数据库仅目标会话撤销。 | 4.3；真实双设备、票据消费、重复请求计数。 |
| IDN-SESSION-03 | 仅 allowlist 平台管理员调用 `POST /v1/auth/force-logout`：按 platform 精确撤销该平台所有活跃会话、省略 platform 撤销全部；重复调用 204、目标不存在 404、无匹配 204；其他用户/其他平台保持；非管理员 403；非法/超长 platform 400；`unknown` 规范化匹配。 | 4.3；真实管理员/普通用户、多平台会话、数据库计数。 |
| IDN-SESSION-04 | 撤销前为某会话签发 WS 票据；撤销后票据消费/访问令牌/刷新失败，新 WS 连接受拒绝；已建立连接在 `SYNCWAVE_WS_SESSION_CHECK_MS` 合法窗口内关闭，`sessions/status` 返回 false；其他会话继续。 | 4.3/4.7；真实 Gateway A/B、票据与时间窗口证据。 |
| IDN-SESSION-05 | 活跃会话列表只包含未撤销且 refresh 未过期行；limit 1..100、默认 50、cursor 分页无重复/跳过，篡改/不匹配 cursor 400；跨用户不可见；非法 query 400；不返回 device/session token 细节。 | 4.3；>100 个会话 fixture、分页边界。 |
| IDN-SESSION-06 | 1/5/10 并发登录/登出/强制下线/刷新/票据消费保持合法终态：每个成功登录有唯一 session，登出仅撤销目标，票据仍恰好一次有效，refresh 重用按既有语义撤销且不误伤无关用户；等级 3/4 登录 401 且无 session。 | 4.3/4.6；并发工作者、失败分母、NATS/Redis/PG 证据。 |

### 4.3 用户公开资料与检索

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-PROFILE-01 | 新注册用户的 `ex`/`global_recv_msg_opt`/`app_manager_level` 默认值正确；本人 PATCH 昵称/简介/头像/`ex`（含 `avatar_url:null` 清除），返回更新后的 UserInfo；`GET /me`、公开 GET、批量、by-username 均读到新值；`id`/`username`/等级不变；`updated_at` 反映提交。 | 4.4；真实 HTTP、PG 行/计数、前后版本值。 |
| IDN-PROFILE-02 | 用户 A 修改 B 的 `/v1/users/{user_id}` 一律 403；管理员可改 B 的允许字段；PATCH/注册体尝试写 `id`/`username`/`app_manager_level`/`global_recv_msg_opt`、未知字段或非法长度全部拒绝且 B 行不变；普通用户不能改自己等级。 | 4.4；跨用户/管理员负向、零部分更新断言。 |
| IDN-PROFILE-03 | 已认证用户按 ID、by-username、批量读取公开资料，批量 1..100、唯一、按输入顺序、缺失省略、重复/超量 400；返回字段完整含公开等级/全局接收选项；不存在单用户 404；普通用户无权访问全站检索；响应与日志无凭据/密码/联系方式。 | 4.4；真实 HTTP/DB 计数与泄露扫描。 |
| IDN-PROFILE-04 | 管理员调用 `GET /v1/admin/users`：`user_id`/`username`/`display_name_prefix`/`app_manager_level` 过滤、limit/cursor、total/next_cursor、排序与非法游标；`POST /v1/admin/users/account-check` 对已存在/不存在用户按输入顺序返回 registered/unregistered，重复/超量 400；普通用户请求管理员接口 403。 | 4.4；200+ 用户 fixture、分页/权限负向。 |
| IDN-PROFILE-05 | 并发 PATCH 不同字段同时提交，两个字段都保留；并发同字段最终值为某一合法提交；任一非法字段/未知字段/数据库失败不产生部分更新；更新读取失败返回稳定错误，不返回伪造空成功。 | 4.4；1/5/10 并发、真实 PG 事务/故障注入。 |

### 4.4 设置、用户命令与客户端配置

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-SET-01 | 用户把 `global_recv_msg_opt` 依次改为 0/1/2，重新登录、另一设备及管理员读取均返回真实持久值；非法值/未知字段拒绝且旧值不变；用户 A 修改 B 的设置 403；管理员按契约可维护并在后续资料读取/内部设置读取中生效。 | 4.5；真实 PG、双设备、权限负向。 |
| IDN-SET-02 | A 写入自己的客户端配置后，A 可读取/分页/删除；B 读取、修改、删除 A 的配置均 403 且 A 数据不变；管理员可维护；未知/空/超长 key、超长 value、空/非法 body 拒绝；全部删除只删除自己的键。 | 4.5；真实跨用户隔离、数据库键计数、错误码。 |
| IDN-SET-03 | 用户命令覆盖 add/update/delete/get/list：同 key 同 value/ex 幂等 200/201，同 key 不同值 409，更新不存在 404，删除不存在 204；同 key 冲突/并发只留一条；超过每用户 100 条 409；type/uuid/长度边界；他人目标 403。 | 4.5；真实 PG 唯一约束/并发、逐用户计数。 |
| IDN-SET-04 | 配置分页按 key 排序、key 精确过滤、limit/cursor/total/next_cursor 正确；命令列表按 type/uuid 排序；并发 upsert/delete 原子、无半写；底层读取故障/事务失败返回错误，不返回伪空 configs/commands；管理员可见他人分页但普通用户不可越权。 | 4.5；真实 PG 并发与故障、分页边界、游标完整性。 |

### 4.5 在线状态与 presence

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-PRESENCE-01 | 真实用户在两平台或两个 Gateway 建立连接后查询自己/他人的在线平台；只断开一个连接时仅对应平台变化，全部断开后为空；HTTP `online-status` 与 WS 快照/更新一致；响应不含 device/session/token/connection/background 字段。 | 4.7；双 Gateway、多平台连接、真实租约。 |
| IDN-PRESENCE-02 | 用户订阅另一批真实用户，收到 `presence.snapshot`；目标状态改变时收到 `presence.updated`；取消/全退订后不再收到；断开连接后服务端清理；重连需重新订阅并读快照；两个订阅者互不影响。 | 4.7；真实 WS 协议帧、订阅清理与重连证据。 |
| IDN-PRESENCE-03 | 撤销会话/强制下线后，已建立 Gateway 连接在合法检查窗口内关闭，HTTP 查询/其他订阅不再计入该连接，后续不再推送该目标为在线；其他会话/用户保持；在线状态最终收敛为离线且不会保留陈旧在线。 | 4.7/4.3；真实撤销、双 Gateway、时间窗口、PG/Redis 计数。 |
| IDN-PRESENCE-04 | HTTP 和 WS 输入的边界：空/重复/非法 ID、>1000 目标、订阅/取消交集、超过每连接 1000 个订阅、任一目标不存在/无权均整次失败且无部分状态；Realtime/租约依赖不可用时 HTTP 503 `presence_state_unavailable`、WS 失败关闭，不伪造“全部离线”；每用户最多 64 个平台。 | 4.7；负向输入、真实依赖故障、协议错误码。 |
| IDN-PRESENCE-05 | 双 Gateway 跨节点真实更新、同平台多连接去重、background 改变不改变对外在线平台；连接断开/重连后无旧订阅/旧后台状态；HTTP 查询/WS 快照排序、平台规范化与 v5 `sender_platform` 一致。 | 4.7；双 Gateway、多设备、重连和跨节点传播。 |

### 4.6 系统通知账号与管理等级

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-NOTIFY-01 | 普通用户、无会话调用者、service token 调用 `POST /v1/admin/notification-accounts`、等级接口、管理员资料 PATCH/搜索均被 401/403 拒绝，目标记录不变；注册/普通 PATCH/查询不能自升或设置等级；非 allowlist 的管理员样式请求无效果。 | 4.6；全负向权限、真实行不变、服务 token 隔离。 |
| IDN-NOTIFY-02 | 平台管理员创建等级 3/4 的通知账号：返回真实 Snowflake ID/合成唯一 username，users 行存在、无 credentials；不可交互登录；显示资料可经管理员 PATCH 更新；搜索默认只含等级 ≥3 且排除 allowlist 管理员，按 id/前缀/等级过滤与分页；get 对等级 ≥2 可见、低于 2 返回 404；字段/长度/未知字段校验。 | 4.6；真实 PG/HTTP、凭据表计数、登录拒绝、分页。 |
| IDN-NOTIFY-03 | 以真实 Collaboration service token 调用内部发送者资格校验：等级 0/1 不合格，2/3/4 合格，不存在用户整次失败，返回当前数据库记录而非可伪造输入；普通 user token/wrong scope 拒绝。任务 8.3 在真实业务通知发送路径使用该资格，发送越权/冒充请求无消息/推送副作用；完整场景在 8.3 补证。 | 4.6 + 8.3；内部 HTTP、service 权限、真实消息/队列负向。 |
| IDN-NOTIFY-04 | 受控初始化路径初始化平台管理员 allowlist 与初始等级（至少一种：受控种子/迁移/受管 API），验证迁移不自动提升普通用户；管理员把现有用户设为等级 2 成功；试图把有 credentials/活跃会话的账号设为 3/4 返回 409 `interactive_state_present`；对 3/4 降级后搜索/get/资格按边界变化、登录继续 401；等级变更不授予平台管理员权限。 | 4.6；受控初始化命令/接口、真实 PG、资格重读、前后权限。 |

### 4.7 跨服务收敛、同步与业务依赖

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-CONV-01 | 更新本人资料/头像/全局接收设置后，其他服务只能经 `POST /internal/v1/users/batch` 或 `POST /internal/v1/users/receive-settings` 读取最新权威资料，不直连 Identity 表；联系人/群成员/消息展示经真实受权路径在约定同步/重读窗口内看到新值；断言无长期陈旧副本、无跨库读写。 | 4.8；跨服务真实 HTTP、DB 访问审计/无直接跨库。 |
| IDN-CONV-02 | 资料/设置更新遭遇非法输入、数据库失败或事务回滚时，Identity 不返回成功、不发布成功事件/不改变内部批量读取结果；其他服务不会出现半更新或单字段混合旧值；恢复后重新提交才可见。 | 4.4/4.8；故障注入、跨服务读取前后对比。 |
| IDN-CONV-03 | 本人资料、全局接收设置、命令/配置/权限相关权威数据接入 `/v1/sync` v5 后，双设备/重连/分页中断/旧游标按 2.4/4.9 契约收敛；失败不假成功；在线 WS 游标不能冒充 sync token；非当前/非法 token 按最终 v5 校验拒绝；无法覆盖进度/需要重建返回 reset_required，不读取旧格式。 | 4.9（已完成，见 4.9 执行状态；2.4/2.5 已收口）；真实双设备、断线重连、游标边界。 |
| IDN-CONV-04 | 通知账号资料/等级、业务通知发送者资格变化在内部资格校验与后续真实发送路径按当前值生效；撤销/降级后不继续发送或展示为已授权；Realtime/Notifications 读取的全局接收设置与 Identity 当前值一致；失败 fail-closed。 | 4.6/4.8/9.x/8.3；真实跨服务读取与发送资格负向。 |

### 4.8 UI 与真实 Electron

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-UI-01 | 真实打包 Electron + 真实后端：设置中读取/编辑资料（昵称/简介/头像 URL/`ex`）、通知偏好 0/1/2、会话列表/指定会话退出/当前会话退出；成功后其他查询/设备读到真实值；失败不假成功、校验错误不清空用户输入；列表读取失败不显示为空；分页可到达。 | 11.11/11.15；真实 Electron 截屏/录屏、按钮、焦点、网络/数据库断言、IPC 记录。 |
| IDN-UI-02 | 真实双设备/双 Gateway：联系人、群成员、资料卡显示来自 v5 presence 的在线平台集合，加载/未知/失败不显示假在线或假离线；断开/强制下线/重连后按协议窗口收敛；不显示设备/会话/连接/token/background。 | 11.12/11.15；真实 Electron + 双 Gateway、协议时间线、可访问性证据。 |
| IDN-UI-03 | 覆盖加载、空、错误、权限拒绝、保存中、键盘/焦点归还、中文 IME、44px、≥4.5:1 对比度、reduced-motion、960×640/1280×800/1440×900 与 390px renderer 检查；渲染层不能获得原始访问/refresh token、不能直接访问 `/v1/admin`、`/internal` 或管理员 API（allowlist/IPC 负向）；无第二套 UI/缓存框架。 | 11.13/11.15/11.16；打包产物哈希、安全策略/IPC 负向、截屏/可访问性。 |

### 4.9 安全与负向权限

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-SEC-01 | 矩阵遍历：未认证端点 401；A 访问 B 的 PATCH/命令/配置/全局设置/管理员路径 403 且数据不变；A 指定 B 的 session 登出 404；非 allowlist 管理员接口 403；service token 调外部/管理接口无效，user token 调 `/internal` 无效，错误/越权 service scope 401/403；等级 3/4 登录 401 invalid_credentials；普通用户自升/自降全部拒绝。 | 4.10；真实身份、会话、token、allowlist、逐请求结果与 DB 计数。 |
| IDN-SEC-02 | 全响应/日志扫描：不出现密码/哈希、access/refresh token、ticket、service token、session secret、allowlist 配置、内部 URL/DSN；错误文本低基数；日志按 request_id 可关联且不记录凭据/私密值。 | 4.10；响应体/日志脱敏扫描、秘密出现次数=0。 |
| IDN-SEC-03 | 输入负向：未知字段、类型错、重复 JSON、非法 ID/URL path、重复 ID、超量、空/超长 value/ex/key、非法 cursor、非 JSON、Content-Type 错误、body >64 KiB；无部分更新；管理员允许的字段集合严格。 | 4.4/4.5/4.6；HTTP 负向矩阵与 PG 行不变断言。 |
| IDN-SEC-04 | 配置负向：非法/重复/负值 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` 启动失败；空列表无管理员、admin API 全部 403；配置变更必须重启后生效；没有运行时修改 allowlist 的 API；service token 配置缺失/重复/泄露检查。 | 4.6/部署配置；真实启动/重启与请求结果。 |

### 4.10 故障、恢复与幂等

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-FAIL-01 | 真实 PostgreSQL 不可用/重启/连接中断时，资料、设置、命令、配置、会话列表读取/写入返回稳定错误，不返回空成功；提交失败不产生半写；恢复后旧数据完整、重试/重复符合契约。 | 4.10/12.3；真实 PG 故障注入、前后 DB 计数、失败分母。 |
| IDN-FAIL-02 | Redis/NATS/Gateway/Realtime 依赖中断或重启时，WS 票据/会话状态、presence HTTP/WS 失败按契约拒绝或 fail-closed；不伪造在线/离线；恢复后重连/重订阅/状态校准正确，不残留旧订阅或旧后台状态。 | 4.10/12.3；真实依赖停启、双 Gateway、协议错误/恢复。 |
| IDN-FAIL-03 | 重启 Identity 与 Gateway A/B：已提交用户/资料/设置/等级/会话/撤销状态保持；allowlist/服务 token 在重启后按配置生效；断开客户端重连后重新订阅，presence 与数据库/租约一致；不存在永久在线或假离线。 | 4.3/4.7/4.10；重启前后数据、连接和窗口证据。 |
| IDN-FAIL-04 | 每类故障/竞态至少 10 次独立正式尝试（并发按 1/5/10 档）；保留失败/超时/取消在分母；记录随机种子/输入/故障点/恢复和最终副作用；禁止样例特判或重试掩盖失败。 | 4.10/12.3；原始日志、计数、故障清单与结果矩阵。 |

### 4.11 性能、并发与 SQL/索引

本计划的性能门槛是阶段风险基线，不是生产容量 SLO；只覆盖被测版本/窗口。所有档位保留失败、超时、取消的分母，禁止用成功率/样本数掩盖单个越权或错误。

| 用例 | 真实步骤与断言 | 执行/证据 |
|---|---|---|
| IDN-PERF-01 | 核心读取/验证端点（内部 `sessions/verify`、`sessions/status`、内部/公开 `users/batch`、`users/online-status`、`receive-settings`、`notification-senders/verify` 及真实 WS presence 状态更新）在 1/5/10 并发档各至少 1000 个有效样本；报告 P50/P95/P99、成功率/错误/超时、吞吐与真实 DB/Redis/Gateway 资源；有效请求错误/超时即失败。 | 4.10（阶段）与 12.4（最终复验）；真实依赖性能报告、原始样本与分母。 |
| IDN-PERF-02 | 注册/登录/refresh/ws-ticket/logout 至少 100 次安全场景真实调用（重复/重放/撤销/过期/错误凭据），1/5/10 并发正确性；记录 P50/P95/P99、失败分母；不得以纯单元测试或 mock 替代。 | 4.3/4.10；真实 Identity/PG/Redis 安全与性能日志。 |
| IDN-PERF-03 | 资料/全局设置/命令/客户端配置/通知账号/等级/强制下线等写入与管理/分页接口按 §3.3 的调用量至少 20 次正式真实调用；并发/幂等场景覆盖 1/5/10 档；报告写冲突、最终 DB 行、延迟与错误。 | 4.4-4.6/4.10；真实 HTTP/DB 证据。 |
| IDN-PERF-04 | 在真实数据规模下执行 §4.11 的 `EXPLAIN (ANALYZE, BUFFERS)`、索引/连接/锁检查；最终 12.4/12.11 在共享 fixture 上按 1/5/10 并发档各运行 ≥10 分钟 Identity 混合负载并输出 1/5/10 分钟累计窗口指标、恢复与资源释放。 | 12.4/12.11；EXPLAIN/原始日志/最终独立报告。 |

| 类别 | 最低调用量/并发 | 门槛与证据 |
|---|---|---|
| 核心身份读/验证（内部 `sessions/verify`、`sessions/status`、公开 `users/batch`、`users/online-status`、内部 `users/batch`、`receive-settings`、`notification-senders/verify`；用户单条读取与通知账号搜索作为补充） | 1/5/10 并发档；每核心端点每档 ≥1000 个有效样本；单条/验证类与批量/在线类分开报告 | 真实请求成功路径 P50/P95/P99、成功率、吞吐；1/5/10 并发均不得出现未解释的 5xx/超时；不得用空库/单用户数据。 |
| 会话/分页/管理读（`GET /v1/auth/sessions`、`GET /v1/users/{user_id}/client-config/page`、管理员用户/通知账号分页） | 每公开端点 ≥20 次正式调用；每分页端点 1/5/10 并发正确性；性能样本不少于普通基线，建议 ≥300/档 | cursor 无重复/跳过；分页延迟、DB 锁/连接、total 一致性；不把大表误报为常态。 |
| 认证/凭据安全操作（注册、登录、refresh、ws-ticket/logout） | 每安全场景 ≥100 次（并发重放、错误凭据、撤销/过期）；1/5/10 并发正确性；不作为核心 1000 样本替代 | P50/P95/P99、失败分母、无 token/票据泄漏；刷新/票据一次消费、撤销和并发冲突全部成立。 |
| 写入/设置/管理操作（资料、全局设置、命令、配置、通知账号、等级、强制下线） | 每操作 ≥20 次正式调用；并发/幂等场景 1/5/10 档；建议每档 ≥100 次以覆盖竞争 | 幂等/冲突、事务原子性、最终 DB 状态；失败不回滚成功；核对真实数据库行/计数。 |

冻结的基线延迟目标（本地隔离真实依赖，1/5/10 并发、有效请求）：

- 核心单条/会话验证：P50 ≤20ms、P95 ≤50ms、P99 ≤100ms；核心批量/在线查询（最多 100/1000 目标）：P50 ≤50ms、P95 ≤100ms、P99 ≤200ms。
- 设置/配置/资料/命令/管理写入：P50 ≤50ms、P95 ≤150ms、P99 ≤300ms。
- 认证：注册/登录（含 Argon2id）记录实际 P50/P95/P99，阶段门槛 P99 ≤5,000ms；refresh/ws-ticket/logout P99 ≤300ms；1/5/10 并发正确性不可省略。
- 任意一轮有效请求出现业务错误或非预期 5xx 即失败；目标只用实测记录，不以推测/旧版本替代。
- 最终 12.4/12.11 必须在共享 fixture（500 成员/500 在线设备目标及真实依赖）上对 Identity 端点按 1/5/10 并发档执行 **每个档位 ≥10 分钟混合负载**，分别输出 1/5/10 分钟累计窗口的 P50/P95/P99、成功率、吞吐、CPU/RSS、PG 池/锁/慢查询/连接、Redis 连接、Gateway/在线租约与恢复指标；4.10 的阶段样本不能代替该最终窗口证据。
- 存储/索引证据：对真实规模的用户查询、会话活跃列表、命令列表、客户端配置分页、用户批量、管理员检索、通知账号检索执行 `EXPLAIN (ANALYZE, BUFFERS)`；要求预期索引可用、无异常顺序扫描/锁等待，记录查询、计划、扫描行数、耗时；运行 1/5/10 压力后核对连接池/后台任务/锁释放且无持续增长。
- 并发/幂等场景的调用量和失败分母逐条记录；并发档至少 1/5/10，热点场景按 1/5/10 各自报告，不得只报合并值。

## 5. 证据、执行顺序与判定

1. 4.1 冻结证据见 20261218-identity-contract。
2. 4.2-4.10 各自生成 `本地验收证据>-<slice>/REPORT.md` 和原始日志；报告必须列出本计划用例、执行命令（含退出码）、被测版本、镜像/二进制、环境（地址/容器名/键名）、fixture、调用量/并发/延迟、数据库/日志/响应证据、失败分母、未测/blocked 和依赖边界。
3. 证据先后顺序：迁移与单元/集成 → 真实 HTTP → 真实双设备/双 Gateway/WS → 真实故障/并发 → 真实打包 Electron；任何阶段失败先修复并重跑受影响的后续证据，旧失败记录保留。
4. 只有任务对应用例全部通过、且没有未解决的必要 blocked/failed 时，才在 `tasks.md` 勾选该任务；实现者在报告中只写自测结论，不写最终 `passed`。
5. 最终由未参与实现的新独立 Agent 按 [验收标准](acceptance-standard.md) 和本计划复核全部真实依赖/负向/并发/UI 证据，给出 `passed/failed/blocked`；发现任一错误、越权、假空/假成功或未授权数据变更，不能被其他通过项抵消。
6. 本计划没有在 4.1 执行任何功能测试；当前只有契约/计划链接与覆盖校验证据（见 4.1 报告）。3.9 的 64 KiB/256 KiB 极端边界保持其历史 **blocked** 结论，本计划不宣称其已修复。
