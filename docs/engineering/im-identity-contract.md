# Identity 用户、资料、设置、多端与在线状态契约

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；对应任务：[im-core-capabilities tasks](../../openspec/changes/im-core-capabilities/tasks.md) 4.1。状态：**任务 4.1 契约冻结；4.2-4.10 已按后续任务实现并有阶段证据（4.9 已将本人资料/设置/权限接入 `/v1/sync` v5；4.10 已通过真实依赖端到端、身份撤销、跨用户访问与资料泄漏检查），5.5 新增批量导入所需的平台管理员窄内部校验；9.5 增加 Notifications caller 并仅允许其读取现有 receive-settings 接口；9.6 再允许 Notifications 调用 sessions/verify 并新增 Notifications-only sessions/status-batch；11.12 已按 §7 实现参考 Web/Electron 在线状态订阅与展示 UI 并经真实打包 Electron + 双 Gateway E2E；IDN-PERF/IDN-FAIL 完整矩阵仍归 12.3/12.4；整体独立验收尚未执行、未宣称通过**。

关联：[proposal](../../openspec/changes/im-core-capabilities/proposal.md)、[design](../../openspec/changes/im-core-capabilities/design.md)、[im-identity spec](../../openspec/changes/im-core-capabilities/specs/im-identity/spec.md)、[Identity 验收计划](im-identity-acceptance-plan.md)、[IM 核心设计](../../openspec/changes/im-core-capabilities/design.md)、[验收计划骨架](im-core-capabilities-acceptance-plan.md)、[验收标准](acceptance-standard.md)、[WS v5 协议契约](im-ws-v5-protocol-contract.md)、[桌面 UI 合同](desktop-ui-design-contract.md)。

**4.9 实现状态（2026-12-19）**：`/v1/sync` v5 响应新增 `profile`、`user_commands`、`client_configs` 三个本人权威页段（均 `{items,has_more}`）：`profile` 每个完整轮次只返回一次当前 UserInfo（含 `global_recv_msg_opt`、`app_manager_level` 等资料/设置/权限字段）；`user_commands` 按 `(type,uuid)`、`client_configs` 按 `config_key` keyset 升序分页，分别返回与公开本人读取同源的 CommandInfo 和客户端配置字段。token 继续唯一 v5，仅新增本人页段游标/完成位，不读取旧格式或新增同步版本。Collaboration 通过受权服务调用读取权威数据：profile 复用 `/internal/v1/users/batch`，命令/配置使用 4.9 新增的 Collaboration-only 内部只读接口；不跨库读 Identity，也不修改公开命令/配置 API 的权限或形状。真实隔离 136 栈上：新增 Identity 内部接口与权限边界用例 **1/1**、Collaboration `sync_v5_integration` **7/7**（含本任务的双设备收敛、profile/命令/配置与 HTTP 完全一致、limit=1 分页、旧 token 重连更新、跨设备 token 绑定拒绝、非同步 token 拒绝、缺失用户 fail-closed）、真实 TCP 不可达 Identity 的分页失败/不签发 token/同 token 恢复用例 **1/1**、双真实 Gateway 多设备 E2E 通过；Collaboration/Identity unit 分别 **70/70**、**19/19**，既有命令/客户端配置回归通过。边界：4.10 真实依赖端到端/最终负向未执行；Web/Electron 设置 UI 消费此页段归 11.11/11.15；2.4/2.5 已收口最终唯一组合 token 与全部权威页段（见 任务 2.4/2.5 REPORT）；报告与原始日志见 任务 4.9 REPORT。无新迁移。

**4.10 实现状态（2026-12-19）**：真实隔离 142 栈（Identity/Collaboration/两个真实 Realtime Gateway/消息 Worker，PostgreSQL 17.11、Redis 7.4.11、NATS 2.11.17，宿主端口 40201-40204）上完成真实 E2E/负向/泄漏/撤销收口。完整 `auth_integration` **31/31**、Identity lib **19/19**，新增真实 Gateway 安全 E2E 通过：A 对 B 的 commands/client-config/global-recv-opt/admin/PATCH/force-logout 7 条路径全部 403，B 的命令/配置/资料/全局接收设置不变，A 的响应与 B 的公开资料不含 B 的私密标记或 token 字段；B 登出后 access token 为 401、其独立 Gateway WebSocket 以 4401 关闭，A 的 HTTP 会话和另一 Gateway 连接保持；11 个容器日志中测试密码与私密 marker 均 0 命中（任务 4.10 REPORT）。边界：IDN-PERF/IDN-FAIL 完整性能/故障矩阵仍与 12.3/12.4 共担、未在本轮宣称通过；相关 UI/Electron 最终验收仍待；无生产代码/迁移变化。

本文件只冻结 Syncwave 自身契约，不复制 Go 源码、MongoDB 模型或线协议。

## 1. 范围、所有权与对齐决定

Identity 只拥有身份、会话、用户资料、用户设置、客户端配置、用户命令、通知账号事实和管理等级事实；在线状态的权威在 Realtime 租约，Identity 只提供受权查询入口。其他服务不得直接读写 Identity 业务表，只能调用本文件的内部接口或后续 v5 版本化同步/事件路径。

本阶段覆盖：

- 现有多端真实登录/刷新/登出/WS 票据，新增活跃会话查询、本人受控单会话登出和管理员强制下线。
- 用户公开资料与本人/管理员更新、ID 集合公开查询、管理员账户存在性检查和分页检索。
- 全局消息接收选项、按用户隔离的客户端配置、用户命令记录，以及本人/管理员读写边界。
- 真实在线状态的查询与 Gateway presence 订阅/取消/更新；状态来自 Realtime 的有效连接租约。
- 系统通知账号（真实用户记录）的创建、查询、资料更新、管理等级变更和业务通知发送者资格。
- 本人资料/设置/权限接入 `/v1/sync` v5 的权威来源约定（4.9 已实现，见 §3.7.1）。

明确不做或本阶段不提供：

- 不实现 共享 `get_admin_token`/`get_user_token` 协议：平台管理员使用普通登录会话，服务之间使用独立 service token；不新增共享管理员密钥接口。
- 不保留管理员 `user_register` 公共入口：保留现有真实自注册；通知账号使用受权的专用创建接口；不提供批量管理员建号。
- 不提供全站用户目录给普通用户，不提供 `get_all_users_uid`、注册统计、排序导出、全站在线目录或在线 token/connection detail。
- 不允许客户端指定或修改 `id`、`username`、`app_manager_level`；不允许客户端修改凭据或伪造管理身份。
- 不在本阶段实现独立的系统通知账号管理控制台 UI；管理操作通过受权 HTTP/CLI 执行并保留证据。端用户 UI 只扩展设置、资料、会话和在线状态展示。
- 不在本阶段实现删除用户、离线推送供应商、设备推送令牌或好友/群成员关系；这些由后续 capability 负责。

对齐决定：

1. **身份与管理员分离。**  `authverify.CheckAdmin` 以配置的 IM 管理员 allowlist 判定；Syncwave 采用 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` 配置 allowlist。`app_manager_level` 是应用/系统账号等级，不等于平台管理员权限。两者不得互相推导。
2. **保留 Syncwave 既有接口形状。** 用户对象继续使用现有 `id` 字段（十进制 Snowflake 字符串）而不是重命名为 `user_id`；该值即  `userID` 的同等稳定 ID。跨服务新合同若使用 `user_id` 指同一值；文档中出现的 `id`/`user_id` 语义一致，禁止在同一响应中重复两个字段。
3. **资料字段采用现有可读名并与语义映射。** `display_name` 映射 `nickname`，`avatar_url` 映射 `faceURL`，`app_manager_level` 映射拼写为 `appMangerLevel` 的字段（Syncwave 使用正确拼写）。`global_recv_msg_opt` 保留  0/1/2 值域。
4. **通知账号是真实用户记录。** 使用 Snowflake 用户 ID、真实 `users` 行、合成且唯一的用户名，不保存密码/交互凭据；等级 3/4 账号不允许交互登录。系统通知账号与业务通知发送者均以该真实记录为准，不允许请求体冒充。
5. **服务 caller 只做内部接口。** 现有 service token 的常量时间比较；新增调用范围见 §3.7。普通用户 token 不能访问 `/internal`，service token 不能访问外部用户 API 或平台管理员 API。
6. **管理等级与访问范围分离。** `app_manager_level >= 2` 只赋予真实身份事实上的“业务通知发送者资格”，不授予平台管理员、用户检索、强制下线或管理等级变更权限；这些操作只由 allowlist 平台管理员执行。
7. **在线状态权限是粗粒度存在性可见。** 任意有效已认证会话可按用户 ID 查询/订阅已存在用户的在线平台集合；不提供全站在线枚举、不返回 device/session/token/connection ID、不返回 background 标记。该权限选择与 按 ID 查询行为一致，属于公开用户 ID 的存在性信息；若后续要求好友/群关系门禁，必须另立变更。
8. **既有 Redis/PG 边界不变。** 不在 `users` 表存在线状态，不把 Realtime 租约写入 Identity；Identity 不得直接读 Realtime 的 Redis key。公开在线状态 HTTP 入口使用受权 Realtime 内部查询（任务 4.7 已冻结并实现：Identity `SYNCWAVE_REALTIME_INTERNAL_URL`/`SYNCWAVE_REALTIME_SERVICE_TOKEN` 调用 Gateway `POST /internal/v1/presence/query`；Gateway 以 `SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN` 校验）。
9. **迁移前向、无外键。** 新表/列不添加外键；跨表完整性由 Identity 事务与显式存在性检查保证。运行时角色只能 DML，迁移角色负责 DDL。

### 1.1 身份入口与权限

| Syncwave 合同 | 处理 |
|---|---|
| 保留现有 `POST /v1/auth/register` 自注册 | 不提供管理端批量建号；自注册忽略/拒绝管理等级字段 |
| `PATCH /v1/users/me`、`PATCH /v1/users/{user_id}` | 本人或平台管理员；`id`/`username`/`app_manager_level` 不可写 |
| `PUT /v1/users/{user_id}/global-recv-opt`；UserInfo 中返回字段 | 专用设置接口；不提供客户端自授权 |
| `POST /v1/users/batch`、`POST /v1/admin/users/account-check`、`GET /v1/admin/users` | 公开资料按认证读取；账户检查/分页检索仅平台管理员 |
| 不提供 | 非本 capability 规格需求；不泄露全站目录/统计 |
| `POST /v1/users/online-status` + WS v5 presence 帧 | 仅返回在线平台集合；不提供 token/detail；订阅改为连接级 WS |
| `/v1/users/{user_id}/commands` | 受控 CRUD、幂等/冲突、按用户隔离 |
| `/v1/users/{user_id}/client-config`、`/page` | 仅本人或平台管理员可维护配置 |
| `POST /v1/admin/notification-accounts`、`GET /v1/admin/notification-accounts`（搜索/按 ID 查询）、管理员 `PATCH /v1/users/{user_id}`、`PUT /v1/admin/users/{user_id}/app-manager-level` | 创建只允许等级 3/4 且无交互凭据；更新通过受权资料接口；等级变更受控；查询按等级过滤 |
| `POST /v1/auth/force-logout` | 平台管理员；可按平台或全部活跃会话强制下线，支持幂等 |
| 不提供 | Syncwave 使用现有会话令牌与 service token；禁止共享管理员密钥接口 |
| 由消息 capability 实现；Identity 提供内部发送者资格校验 | 本阶段只冻结身份事实与资格；真实发送在 8.3 承接 |
| 不提供 | 敏感连接/令牌细节与全站目录超范围 |

同频管理等级取 0–4，普通用户默认为 0。各等级的权限和用途见第 4 节。

## 2. HTTP/JSON 通用约定

- 外部接口前缀 `/v1`，服务间接口前缀 `/internal/v1`；JSON 使用 `snake_case`。
- 所有 ID 在 JSON 中必须是十进制字符串（SnowflakeId），禁止 JSON number；时间戳使用 RFC3339 UTC 字符串；未明确说可空的字段不得为 `null`。
- 认证：外部用户接口使用 `Authorization: Bearer <access_token>`；`/internal/v1` 使用独立 service token，不接受普通用户 token。所有外部接口（注册、登录、刷新除外）需要有效、未撤销、未过期的访问会话；会话接口还必须满足刷新有效期活跃规则。
- 请求体必须是 `application/json`（`204`/无体的 `POST` 可无 Content-Type）；未知字段、重复 JSON 键、非法类型、超出语义上限、非法游标和未知查询参数返回 `400 invalid_request`（JSON 解析层错误可为 `invalid_json`）。必须先校验整个请求再写数据库，不得产生部分更新。
- 请求体上限：Identity 需要从当前 16 KiB 提升到 **64 KiB**（与 Electron `CHAT_MAX_REQUEST_BYTES` 一致）；超限返回 `413 payload_too_large`。这是任务 4.2-4.4 的实现项，不改变其字段语义上限。
- 分页使用不透明 `cursor` 和 `limit`（默认 50，最大 100）；客户端不得解析游标；游标只用于同端点、同过滤条件，非法/被篡改/不匹配的游标返回 `400 invalid_request`。列表响应带 `next_cursor`（无更多为 `null`）和 `total`（适用时）。排序和过滤条件在对应端点冻结。
- 稳定错误形状沿用 `{"error":{"code","message","request_id"}}`，并带 `X-Request-Id`；错误文本是低基数安全文本，不包含密码、token、ticket、DSN、内部 URL、用户私密内容。拒绝权限的统一 HTTP code 用 `forbidden`（403）；服务调用范围错误沿用/新增见 §3.7。
- 会话/用户/配置 ID 等主键由服务端生成；客户端不得传 `id` 作为写值。会话 token 只在认证接口返回，绝不出现在任何用户/会话查询响应或日志。

## 3. 外部端点与字段

### 3.1 认证与会话

| 方法/路径 | 权限 | 请求/响应要点 |
|---|---|---|
| `POST /v1/auth/register` | 未认证 | 现有注册保留：`username`、`password`、可选 `display_name`/`bio`/`avatar_url`；成功返回扩展后的 UserInfo。新用户 `app_manager_level=0`、`global_recv_msg_opt=0`、`ex=""`；不允许客户端设置这些字段。 |
| `POST /v1/auth/login` | 未认证（凭据） | 现有字段 + 可选 `device.name`/`device.platform`；每次成功登录创建一条 device 和一条 session。等级 3/4 或无交互凭据账号返回 `401 invalid_credentials`，不创建会话。 |
| `POST /v1/auth/refresh` | 持 refresh token | 现有轮换/重放撤销/TTL 语义不变。 |
| `POST /v1/auth/ws-ticket` | 有效访问会话 | 现有一次性票据语义不变；撤销/过期会话不得签发或消费票据。 |
| `POST /v1/auth/logout` | 有效访问会话（重复登出例外见下） | 可空 body 或 `{"session_id":"<Snowflake>"}`；无目标=当前会话，有目标=当前用户自己的指定会话。成功/幂等均 `204`。不得影响其他用户会话。 |
| `GET /v1/auth/sessions` | 有效访问会话，只能读取自己 | 活跃会话分页：`limit`（1..100，默认 50）、`cursor`（不透明）；响应 `{"current_session_id":..., "sessions":[...], "next_cursor":...}`；按 `created_at DESC, session_id DESC`。 |
| `POST /v1/auth/force-logout` | 平台管理员 | body `{"user_id":..., "platform"?:...}`；`platform` 省略=该用户所有活跃会话，存在=按规范化平台匹配的该平台全部活跃会话。成功 `204`；目标用户不存在 `404 user_not_found`；不存在匹配会话重复调用仍 `204`。 |

会话对象（`GET /v1/auth/sessions` 元素）字段精确为：

- `session_id`、`device_id`：SnowflakeId 字符串。
- `device_name`：登录时设备名（≤80 字符），缺失为空串。
- `platform`：v5 规范化平台字符串（见下），不得有任意未约束格式。
- `created_at`、`last_seen_at`、`access_expires_at`、`refresh_expires_at`：RFC3339 UTC。
- `is_current`：布尔值，仅当前请求的会话为 true。

活跃定义统一为 `revoked_at IS NULL AND refresh_expires_at > now()`；撤销/过期的会话不在列表中。列表只读，不受访问令牌到期影响其现有 WebSocket 会话活性；访问认证仍按现有访问令牌规则。

平台字符串规范化与 v5 `sender_platform` 同源：空串、超过 32 个 Unicode 字符或 UTF-8 超过 128 字节 → `unknown`；否则原样保留。登录存储的原始值在会话列表、强制下线匹配和内部会话响应中必须以规范化结果出现。`force-logout` 的 `platform` 必须是规范化后的合法值（1..32 个 Unicode 字符、UTF-8 ≤128 字节）；`unknown` 可用于匹配空/非法存储平台，其他会因规范化而变成 `unknown` 的非法输入返回 `400 invalid_request`。

登出幂等与撤销规则：

- 当前会话登出：用同一会话的有效签名访问令牌重复调用返回 `204`，不得产生任何其他授权；已撤销会话的访问令牌不能用于其他端点。
- 指定 `session_id`：若该会话属于调用者且已撤销，重复调用 `204`；不存在或属于他人的会话统一 `404 session_not_found`（不泄露归属）。
- 指定会话登出只撤销该会话；`force-logout` 只撤销指定目标匹配的活跃会话；二者均不撤销其他会话、不删除 device 行。
- 撤销必须让访问令牌、refresh（含当前/旧秘密）、已签发一次性 WS 票据和后续 WS 建连失败；已建立的 Gateway 连接按既有 `SYNCWAVE_WS_SESSION_CHECK_MS` 会话检查窗口（默认 20s、最大 30s）关闭/失效。在线租约和 presence 在该连接的租约清理后收敛。
- 等级 3/4 账号无交互凭据且无会话；对其强制下线是合法的 204 no-op（用户存在时）。

管理员强制下线只通过 allowlist 平台管理员调用；普通用户即使知道目标 `user_id`/`platform` 也只能调用 `/v1/auth/logout` 处理自己的会话。`POST /v1/auth/logout` 不接受目标 `user_id`；试图登出他人的会话由指定 session ID 范围校验拒绝。

### 3.2 用户资料与用户查询

| 方法/路径 | 权限 | 请求/响应要点 |
|---|---|---|
| `GET /v1/users/me` | 本人会话 | 返回本人完整 UserInfo；字段见 §3.3。 |
| `PATCH /v1/users/me` | 本人会话 | 可选部分字段：`display_name`、`bio`、`avatar_url`（`null` 清除）、`ex`；至少一个有值字段。成功返回更新后的 UserInfo。 |
| `GET /v1/users/{user_id}` | 任意有效已认证会话 | 返回 UserInfo；不存在 `404 user_not_found`。 |
| `GET /v1/users/by-username/{username}` | 任意有效已认证会话 | 用户名按现有规范化（小写，3..32 `[a-z0-9_]`）；不存在 `404 user_not_found`。 |
| `POST /v1/users/batch` | 任意有效已认证会话 | body `{"user_ids":[...]}`，唯一、1..100 个；按请求顺序返回找到的 UserInfo，缺失 ID 省略；非法/重复/超量 `400 invalid_request`。 |
| `PATCH /v1/users/{user_id}` | 本人或平台管理员 | 字段/校验同 `PATCH /v1/users/me`；普通用户对他人稳定返回 `403 forbidden`；目标不存在（管理员）返回 `404 user_not_found`。 |
| `GET /v1/admin/users` | 平台管理员 | 查询参数：`user_id`（精确）、`username`（规范化精确）、`display_name_prefix`（大小写不敏感前缀，1..60 字符）、`app_manager_level`（0..4）、`cursor`、`limit`。全部 AND；可按 `id ASC` 分页；返回 `{"total","users","next_cursor"}`。 |
| `POST /v1/admin/users/account-check` | 平台管理员 | body `{"user_ids":[...]}`，唯一、1..100 个；按输入顺序返回 `{"results":[{"user_id":...,"status":"registered"|"unregistered"}]}`。 |
| `PUT /v1/admin/users/{user_id}/app-manager-level` | 平台管理员 | body 精确 `{"app_manager_level":0..4}`；成功返回更新后的 UserInfo；对等级 3/4 的写入若目标有交互凭据或活跃会话则 `409 interactive_state_present`；目标不存在 `404 user_not_found`。 |

`PATCH /v1/users/me` 与 `PATCH /v1/users/{user_id}` 的更新是单字段值的原子 SQL 更新：不修改未提交字段；不同字段并发更新不得互相覆盖丢失；同一字段并发按一个合法提交顺序的最终值；任一非法字段/未知字段在写前拒绝，不产生任何部分更新。`app_manager_level`、`id`、`username`、密码/凭据、`global_recv_msg_opt` 不在此接口可写字段中（后者使用 §3.4 的专用接口）。

公开查询不得返回凭据、密码哈希、联系方式、token、session 内部字段或管理员 allowlist 信息。`GET /v1/users/me` 与公开查询均为 UserInfo；当前不另设脱敏投影，但 `users` 表本来不保存邮箱/手机号等联系方式。

### 3.3 UserInfo 字段

| 字段 | 类型 | 可见性/写入 | 约束与语义 |
|---|---|---|---|
| `id` | SnowflakeId 字符串 | 所有公开查询返回；永不接受客户端写入 | 即  `userID`；服务端生成；不可变 |
| `username` | 字符串 | 公开查询返回（保留现有 Syncwave 行为）；不可变 | 3..32 位小写 `[a-z0-9_]`，唯一；不是密码 |
| `display_name` | 字符串 | 公开；本人/管理员可写 | 1..60 个 Unicode 字符；缺省为 username（注册时既有行为） |
| `bio` | 字符串 | 公开；本人/管理员可写 | 0..280 个 Unicode 字符 |
| `avatar_url` | 字符串或 `null` | 公开；本人/管理员可写 | 长度 ≤512 个 Unicode 字符；`null` 清除 |
| `ex` | 字符串 | 公开；本人/管理员可写 | 0..4096 UTF-8 字节；默认空串；不解释/不执行其内容 |
| `global_recv_msg_opt` | 0/1/2 整数 | 公开返回；本人/管理员通过 §3.4 专用接口写 | 0=ReceiveMessage、1=NotReceiveMessage、2=ReceiveNotNotifyMessage；默认 0；仅作为通知/推送目标选择输入，不改变消息接受、序号、持久化、历史/未读事实 |
| `app_manager_level` | 0..4 整数 | 公开返回；只读，仅 §3.5/§3.6 受权操作可写 | 见 §4；默认 0；不得由客户端资料更新或注册请求写入 |
| `created_at` | RFC3339 UTC | 公开 | 创建时间；不可变 |
| `updated_at` | RFC3339 UTC | 公开 | 最近资料/等级/设置更新提交时间；服务端维护 |

`global_recv_msg_opt` 的消费规则在 `im-notifications` 与消息/推送任务中冻结；Identity 的职责是持久化、按用户隔离、授权读写并提供真实当前值。客户端不得通过该字段绕过会話级接收设置、权限、黑名单、成员关系或服务端 Options 重算；读取失败不得用 0 或空成功冒充。

### 3.4 设置、用户命令和客户端配置

| 方法/路径 | 权限 | 请求/响应要点 |
|---|---|---|
| `PUT /v1/users/{user_id}/global-recv-opt` | 本人或平台管理员 | body 精确 `{"global_recv_msg_opt":0|1|2}`；返回更新后的 UserInfo。 |
| `GET /v1/users/{user_id}/commands` | 本人或平台管理员 | 可选查询参数 `type`（0..2147483647）；返回 `{"commands":[CommandInfo]}`，按 `type ASC, uuid ASC`；无匹配返回成功空数组。 |
| `POST /v1/users/{user_id}/commands` | 本人或平台管理员 | body `{"type":int,"uuid":str,"value":str,"ex"?:str}`；新 key `201` 返回 CommandInfo；同 key 同 value/ex 幂等 `200`；同 key 不同内容 `409 user_command_conflict`；超过每用户 100 条 `409 user_command_limit_exceeded`。 |
| `PUT /v1/users/{user_id}/commands/{type}/{uuid}` | 本人或平台管理员 | body 精确 `{"value":str,"ex":str}`（完整替换；均可为空串）；成功 `200` CommandInfo；不存在 `404 user_command_not_found`；同值重放幂等。 |
| `DELETE /v1/users/{user_id}/commands/{type}/{uuid}` | 本人或平台管理员 | 成功 `204`；不存在也返回 `204`（按目标终态的幂等删除）；不得删他人/其他 key 的数据。 |
| `GET /v1/users/{user_id}/client-config` | 本人或平台管理员 | 返回 `{"configs":{key:value}}`；无配置返回空对象（成功语义明确，不是读取失败）。 |
| `PUT /v1/users/{user_id}/client-config` | 本人或平台管理员 | body 精确 `{"configs":{key:value}}`，1..64 个 key；全部 upsert 在同一事务；成功 `204`；同 key 同值为幂等，不同值为最后一次合法提交值。 |
| `DELETE /v1/users/{user_id}/client-config` | 本人或平台管理员 | body 精确 `{"keys":[...]}`，1..64 个唯一 key；成功 `204`；不存在的 key 忽略；不得删他人或其他 key。 |
| `GET /v1/users/{user_id}/client-config/page` | 本人或平台管理员 | 查询参数 `key`（精确可选）、`cursor`、`limit`（1..100，默认 50）；按 `config_key ASC`；返回 `{"total","configs":[{"key","value","created_at","updated_at"}],"next_cursor"}`。 |

CommandInfo 字段：`type`、`uuid`、`value`、`ex`、`created_at`、`updated_at`；`uuid` 为 1..64 个 `[A-Za-z0-9_.:-]`，`type` 为 0..2147483647，`value`/`ex` 各 0..4096 UTF-8 字节。对命令/配置接口的用户路径，普通用户只能使用自己的 `user_id`；他人目标在目标读取/存在性检查之前返回 `403 forbidden`。管理员可对任意存在用户执行，目标不存在返回 `404 user_not_found`。`PUT`/`DELETE` 对配置和命令写入都在数据库事务中提交；任何输入校验失败、数据库错误或唯一约束冲突不产生部分结果。

 当前 `SetUserClientConfig`/`DelUserClientConfig`/`PageUserClientConfig` 的 RPC 权限是 admin-only，而 `GetUserClientConfig` 是本人或 admin。Syncwave 的 `im-identity` 规格明确要求“用户 A 写入自己的客户端配置”，所以这里允许本人写/删/分页，同时保留管理员对他人配置的维护；这是有意的权限扩展，写入仍严格限定于该用户。

### 3.5 系统通知账号、管理等级与管理查询

通知账号/等级通过真实 `users` 行表达，不设第二张可写账户表。通知账号没有 `user_credentials`；创建使用受权专门接口，不能由客户端自注册生成等级 3/4。

| 方法/路径 | 权限 | 请求/响应要点 |
|---|---|---|
| `POST /v1/admin/notification-accounts` | 平台管理员 | body `{"display_name":str,"avatar_url"?:str|null,"bio"?:str,"ex"?:str,"app_manager_level":3|4}`；`id`/`username` 由服务端生成，不接受客户端指定；不允许 `password`/凭据/任意额外字段。成功 `201` 返回 UserInfo。 |
| `GET /v1/admin/notification-accounts` | 平台管理员 | 查询参数 `user_id`（精确）、`display_name_prefix`（大小写不敏感前缀）、`app_manager_level`（3 或 4）、`cursor`、`limit`；只返回等级 ≥3 且不在平台管理员 allowlist 的用户；按 `id ASC` 分页，响应 `{"total","accounts":[UserInfo],"next_cursor"}`。 |
| `GET /v1/admin/notification-accounts/{user_id}` | 平台管理员 | 仅等级 ≥2 的真实用户可读；返回 UserInfo；不存在或等级 <2 返回 `404 notification_account_not_found`。 |
| `PATCH /v1/users/{user_id}`（管理员） | 平台管理员 | 用于更新通知账号的可编辑资料（`display_name`/`bio`/`avatar_url`/`ex`）；不能改等级、ID、用户名、凭据。 |
| `PUT /v1/admin/users/{user_id}/app-manager-level` | 平台管理员 | 见 §3.2；用于受控初始化和变更/撤销管理等级。 |

等级 3/4 的账号：

- 必须没有 `user_credentials` 行；创建接口不插入凭据。对该目标写等级 3/4 时如有交互凭据或活跃会话，拒绝 `409 interactive_state_present`。
- 不可通过 `POST /v1/auth/login` 登录；登录以通用 `401 invalid_credentials` 失败，不创建 session/device，不泄露账号是否存在/是否系统账号。其 `app_manager_level` 写入不授予平台管理员权限。
- 真实身份记录用于展示/发送者资格；业务通知发送在任何出口都必须读取最新等级与资料，不得长期缓存或信任请求体自报身份。
- 等级 3/4 的撤销/降级通过 `PUT /v1/admin/users/{user_id}/app-manager-level` 执行；降级后 `GET /v1/admin/notification-accounts/{user_id}` 在等级 <2 时返回 404，搜索结果排除等级 <3，发送者资格在下一次真实校验中失败。降级不会创建凭据，也不会让账号可登录。

管理等级 2/3/4 业务资格：只有存在、真实 `app_manager_level >= 2` 的用户才可作为业务通知发送者；平台管理员在变更等级时必须遵守上面的凭据/会话约束。`app_manager_level` 只通过受控种子/迁移、通知账号创建接口或受权等级变更接口初始化/修正；不允许普通用户自升或自降。

### 3.6 在线状态

| 方法/路径 | 权限 | 请求/响应要点 |
|---|---|---|
| `POST /v1/users/online-status` | 任意有效已认证会话 | body `{"user_ids":[...]}`，唯一、1..1000 个；所有目标必须存在且调用者会话有效；响应 `{"statuses":[{"user_id":...,"online_platforms":[str,...]},...]}`，按 `user_id` 数值升序。 |

在线状态响应与 [WS v5 presence](im-ws-v5-protocol-contract.md) 保持相同字段语义：`online_platforms` 去重、按 UTF-8 码点升序、每用户最多 64 个；空数组=当前离线；平台字符串用上述规范化规则；不得有 device/session/connection/token/background 信息。HTTP 查询与 WS 订阅一样，任一目标不存在或无权返回 `403 presence_not_allowed` 且整个请求无部分结果；**不得用成功空数组冒充依赖/租约失败**。超过 1000 个目标 `400 presence_limit_exceeded`（或按错误表对应状态），空列表/非法 ID/重复 ID 为 `400 invalid_request`。认证/字段/存在性校验先于查询；Realtime 依赖不可用返回 `503 presence_state_unavailable`，不得伪造离线。

WS 订阅/取消/快照/更新由 [WS v5 协议契约](im-ws-v5-protocol-contract.md) 的 `presence.subscriptions`、`presence.snapshot`、`presence.updated`、`presence.background` 定义；本阶段在本契约冻结权限（任意已认证用户可订阅已存在用户）、每连接最多 1000 个订阅、任一目标失败整次请求失败、连接级清理、失去权限/连接停止推送和重连需重新订阅/重读。具体内部 NATS/租约查询和 HTTP 代理的 service token 已由任务 4.7 实现，但必须保持“Realtime 是租约权威、Identity 不直读 Realtime Redis、不持久化在线状态表”。

任务 4.7 的实现约束：Realtime Gateway 的 `POST /internal/v1/presence/query` 仅接受 Identity 的 `SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN`（与 Identity 的 `SYNCWAVE_REALTIME_SERVICE_TOKEN` 同值、独立于 Identity 全部入站 caller token 和 Realtime 其它 caller token），body 为唯一 1..1000 个 `user_ids`，重读 Redis 连接租约后返回 `{"statuses":[...]}`；Identity 校验目标存在性后代理该接口。Gateway 租约记录 Identity 规范化 `platform` 与每连接 `background`；Gateway 连接建立/断开发布 Core NATS `presence.user.<user_id>` 提示并重读租约驱动订阅更新，是否订阅/后台状态为连接级派生状态。客户端或调用者不得通过这些入口获得 device/session/connection/token/background 信息，HTTP/WS 失败不得伪装成“全部离线”。部署配置必须同步新增的 Identity/Realtime 环境变量与 NATS realtime 用户对 `presence.user.>` 的 publish/subscribe 权限。

任务 4.8/9.5 的读取约束：其他服务读取最新公开资料只能通过受权的 `/internal/v1/users/batch`（现有 Collaboration/Realtime caller；返回新 UserInfo，缺失省略）和 `/internal/v1/users/receive-settings`（4.8 起 Realtime caller，9.5 起再增加 Notifications caller；`{"user_ids":[唯一 1..1000]}`，按输入顺序返回 `{"users":[{"user_id","global_recv_msg_opt"}]}`，任一目标不存在整次 `404 user_not_found`，不得返回部分设置）。9.5 时 `SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN` 只获得该读取接口；9.6 再仅增加本文件 §3.7 列出的 `sessions/verify` 与 `sessions/status-batch`，不扩大 `users/batch`、会话状态、资料/管理/WS 等其它内部作用域。Identity 不向其他服务推送可写资料副本，其他服务也不得直接读取 Identity 库；联系人、群成员、消息等展示只能以稳定用户 ID 结合受权公开资料查询解析，消息中的发送者身份如作为展示快照不得回写或替代当前用户资料。Realtime/Notifications 全局接收设置读取失败必须 fail-closed，不得把失败当作 `0` 或默认接收。本阶段未改变既有公开资料、内部 batch 去重/100 上限或通知发送者资格接口的语义。

任务 5.5 的实现约束：关系链批量导入的前置平台管理员校验使用 `POST /internal/v1/auth/platform-admin/verify`，仅允许 Collaboration service caller，精确 body 为 `{"user_id":<snowflake id>}`，响应仅 `{"is_platform_admin":bool}`。判定只读取 Identity 启动时加载的 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` allowlist；不查用户表、不推导 `app_manager_level`、不接受客户端自报角色，也不返回 allowlist 或管理员列表。该内部接口没有用户范围扩展能力，调用者只能查询一个用户 ID 是否在 allowlist 中；无效/未知字段 400，非 Collaboration service caller 403，缺失或错误 caller token 401。Collaboration 仍必须先验证调用者 access session，再以该会话的真实 `user_id` 调用本接口；Identity 不保存关系数据。

### 3.7 内部接口与调用范围

现有 service token：`SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN`、`SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN`、`SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`、`SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN` 与 `SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN`（均为必需、独立高熵、常量时间比较、日志不输出，且必须彼此不同）。Notifications caller 由任务 9.5 落地并使用独立 token，不能与其它服务 token 复用。

| 方法/路径 | 请求/响应 | 现有/计划 caller |
|---|---|---|
| `POST /internal/v1/auth/sessions/verify` | `{access_token}` → `{user_id,device_id,session_id,access_expires_at,platform}`；platform 规范化；无效/撤销/过期 `401` | Collaboration、Realtime、Files（现有）；Notifications（9.6 起，仅用于 Notifications 公开 push API 校验当前 access token） |
| `POST /internal/v1/auth/ws-tickets/verify` | 一次性票据消费 → `{user_id,device_id,session_id,platform}`（platform 规范化）；无效/已消费/撤销 `401` | Realtime（现有） |
| `POST /internal/v1/auth/sessions/status` | `{session_id}` → `{"active":bool}`；与 Gateway 会话活性同一规则 | Realtime（现有） |
| `POST /internal/v1/auth/sessions/status-batch` | `{"sessions":[{user_id,device_id,session_id,platform}]}`（1..1000 项、`session_id` 唯一、platform 非空、未知字段拒绝；该路由 body 上限 256KiB）→ 按输入顺序 `{"sessions":[{session_id,active}]}`；`active=true` 仅在 DB session 存在、未撤销、refresh 未过期且 user/device/normalized platform 全部匹配时成立；依赖/DB 失败 503 | Notifications（9.6 增加，仅此批量接口） |
| `POST /internal/v1/auth/platform-admin/verify` | 精确 `{user_id}` → `{"is_platform_admin":bool}`；只读 allowlist，不返回列表/资料；未知字段/非法 ID 400 | Collaboration（5.5 起，仅用于关系批量导入前置校验） |
| `POST /internal/v1/users/batch` | `{user_ids}`（≤100，现有去重语义）→ `{"users":[UserInfo]}`，缺失省略；扩展返回新 UserInfo 字段 | Collaboration（现有；存在性/资料读取）；Realtime（4.7 起用于在线目标存在性，4.8 起可读取完整公开资料） |
| `GET /internal/v1/users/{user_id}/commands` | 查询 `after_type`/`after_uuid`（必须成对出现，`after_type>=0`、uuid 合法）、`limit`（1..200，默认 50）→ `{"commands":[CommandInfo],"has_more":bool,"next_after_type":int|null,"next_after_uuid":str|null}`；按 `(type,uuid)` keyset 升序；用户缺失 404，非法/未知 query 400，数据库失败 503 | Collaboration（4.9 起，仅用于 `/v1/sync` 本人命令页） |
| `GET /internal/v1/users/{user_id}/client-configs` | 查询 `after_key`（合法配置 key 可选）、`limit`（1..200，默认 50）→ `{"configs":[ClientConfigInfo],"has_more":bool,"next_after_key":str|null}`；按 `config_key` keyset 升序；用户缺失 404，非法/未知 query 400，数据库失败 503 | Collaboration（4.9 起，仅用于 `/v1/sync` 本人客户端配置页） |
| `POST /internal/v1/users/receive-settings` | `{user_ids}`（唯一、1..1000）→ `{"users":[{"user_id","global_recv_msg_opt"}]}`，按输入顺序；任一 ID 不存在时整次 `404 user_not_found`，不得返回部分设置 | Realtime（4.8 起）；Notifications（9.5 增加；9.6 起另有 `sessions/verify` 与 `sessions/status-batch`） |
| `POST /internal/v1/users/notification-senders/verify` | `{user_ids}`（唯一、1..100）→ `{"results":[{"user_id","eligible":bool,"app_manager_level":int}]}`；等级 ≥2 为 eligible；不存在整次 `404 user_not_found` | Collaboration（计划 4.6）；Notifications 若以后需要单独发送授权再显式增加 |

内部 caller 只能按上表范围访问；服务 token 在外部 `/v1` 路由和平台管理员操作上无效，普通用户 token 在 `/internal` 无效。任何新 caller 或扩权必须更新本表、部署配置和权限负向验收；禁止通配 caller 或直接跨库读 Identity 表。内部接口同样执行输入校验、授权和低基数错误响应，并不得返回凭据/token。

任务 9.6 的扩权边界：Identity 只把 Notifications 加入既有 `sessions/verify` 和新增 `sessions/status-batch` 的 caller 集合；不会让 Notifications token 读取 `users/batch`、单会话 `sessions/status`、`platform-admin/verify`、`ws-tickets/verify`、资料/设置写入或通知发送者资格审查。`sessions/status-batch` 只返回 `session_id` 与布尔 `active`，不返回设备、用户、凭据或过期时间；非 Notifications caller 403，缺失/错误 token 401，数据库失败 503。响应与输入同序，输入项内的 user/device/session/platform 完全来自 Notifications 已知绑定，不接受调用者查询任意单会话状态。

### 3.7.1 `/v1/sync` v5 中的本人资料、设置与权限页段（4.9）

- 唯一最终 `/v1/sync` v5 的响应在既有片段之外增加 `profile`、`user_commands`、`client_configs`；每个片段仍为 `{items,has_more}`。`profile` 是当前用户本人的 UserInfo（公开资料字段、`global_recv_msg_opt`、`app_manager_level` 等），每轮（一次完整枚举）只在第一页返回一次且 `has_more=false`；`user_commands` 返回 CommandInfo，`client_configs` 返回含 `key`/`value`/`created_at`/`updated_at` 的客户端配置项。
- Collaboration 使用自己的 service token 读取 Identity：profile 复用 `/internal/v1/users/batch` 的当前 UserInfo，命令和配置分别使用本节新增的两条 Collaboration-only 内部只读接口；不直接访问 Identity 数据库。Identity 资料或接口读取失败使整个同步页失败，返回依赖不可用且不签发 token，不得以旧快照、0 或空集合冒充成功。
- token 继续是唯一 `v5` 组合游标；4.9 增加 profile 完成位、命令的 `(type,uuid)` 游标/完成位和配置的 `config_key` 游标/完成位。所有片段完成后下一次调用才按新快照开启下一轮；分页中每页按调用 `limit` 继续，某个页段完成前不能把它当成收敛。旧 v5 载荷（没有这些字段）按当前最终版本校验失败，不读取旧 token、不做迁移。
- 页段字段与公开本人读取同源：`profile` 与 `GET /v1/users/me` 的 UserInfo 相同，`user_commands` 与 `GET /v1/users/{user_id}/commands` 的 CommandInfo 相同，`client_configs` 与 `GET /v1/users/{user_id}/client-config/page` 的配置项相同；权限仍归 Identity 本人/管理员规则，同步只对当前已验证用户返回这些私有设置。2.4/2.5 已收口最终完整组合（见 任务 2.4/2.5 REPORT），4.9 只增加并验证本人页段，不改变其他 capability 的游标语义。

### 3.8 稳定错误码

沿用现有：`invalid_request`（400）、`invalid_json`（400）、`unauthorized`（401）、`invalid_credentials`（401）、`invalid_refresh_token`（401）、`service_not_allowed`（403）、`username_taken`（409）、`user_not_found`（404）、`not_found`（404）、`method_not_allowed`（405）、`payload_too_large`（413）、`unsupported_media_type`（415）、`dependency_unavailable`（503）、`internal_error`（500）。本阶段新增：

| code | HTTP | 含义 |
|---|---|---|
| `forbidden` | 403 | 已认证用户越权（如普通用户修改他人资料/设置、非平台管理员调用管理接口） |
| `session_not_found` | 404 | 指定个人会话不存在或不属于调用者 |
| `user_command_conflict` | 409 | 用户命令同 key 不同 value/ex |
| `user_command_not_found` | 404 | 更新不存在的用户命令 |
| `user_command_limit_exceeded` | 409 | 用户命令超过每用户 100 条上限 |
| `interactive_state_present` | 409 | 尝试把带交互凭据/活跃会话的账号设为等级 3/4 |
| `notification_account_not_found` | 404 | 通知账号不存在或等级 <2 |
| `presence_not_allowed` | 403 | 在线查询/订阅目标不存在或不被允许（整个请求失败） |
| `presence_limit_exceeded` | 400 | 在线请求目标/订阅集合超过上限 |
| `presence_state_unavailable` | 503 | Realtime 租约/在线状态依赖不可用；不得伪造离线 |

错误响应永远是错误，不是空成功；数据库/Realtime 错误不得被转换为 `users: []`、`configs: {}` 或“全部离线”。

## 4. 权限矩阵

### 4.1 角色、管理等级与本人/他人边界

| 主体 | 定义 |
|---|---|
| 本人 | 持有当前有效会话的用户访问自己的资源 |
| 他人 | 已认证但不是目标资源 owner/授权管理员；公开资料/在线状态除外，不能修改或枚举他人 |
| 服务调用者 | 使用独立 service token 的内部服务，范围严格按 §3.7 |
| 平台管理员 | 当前 `user_id` 在 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` allowlist 且持有有效会话；不因 `app_manager_level` 自动获得 |
| 管理等级 0 | IM 普通用户；默认新注册；无业务通知发送资格 |
| 管理等级 1 | 应用普通用户；无业务通知发送资格；可如常交互登录（有凭据） |
| 管理等级 2 | AppAdmin；可作业务通知发送者；仍不是平台管理员；可交互登录（有凭据） |
| 管理等级 3 | 系统通知账号；无交互凭据/不能登录；可作业务通知发送者 |
| 管理等级 4 | 系统通知账号；无交互凭据/不能登录；可作业务通知发送者 |

| 操作 | 本人 | 他人 | 服务调用者 | 平台管理员 | 管理等级 2 | 管理等级 3/4 | 未认证 |
|---|---|---|---|---|---|---|---|
| 自注册、登录、刷新、票据、登出自己的会话 | ✓ | ✗（不适用） | ✗（仅内部认证验证） | ✓（本人会话） | ✓（有凭据时） | ✗（无交互凭据，登录 401） | 仅注册/登录 |
| 查看公开 UserInfo、按用户 ID 批量查询 | ✓ | ✓ | 仅 `/internal/users/batch`（scoped） | ✓ | ✓（公开字段） | ✗（无登录，公开查询可由他人读取） | ✗ |
| 修改本人资料/设置（含全局接收、用户命令、客户端配置） | ✓ | ✗ | ✗ | ✓（对任意目标） | ✓（仅本人） | ✗ | ✗ |
| 查看他人或他人会话、修改他人资料/设置/命令/配置 | ✗ | ✗；显式管理操作除外 | ✗ | ✓（通过管理员路径） | ✗ | ✗ | ✗ |
| 会话列表、指定会话/本人登出 | 仅本人 | ✗ | ✗ | 可强制下线，不能读取他人的会话列表 | 仅本人 | ✗ | ✗ |
| 管理员用户检索、账户存在性检查 | ✗ | ✗ | 仅受权内部批量接口不等于管理查询 | ✓ | ✗ | ✗ | ✗ |
| 系统通知账号创建、搜索、等级/资格变更 | ✗ | ✗ | ✗（仅内部资格校验/资料读取） | ✓ | ✗ | ✗ | ✗ |
| 在线状态查询/WS 订阅 | 任意已存在用户（含自己） | 任意已存在用户（仅公开平台集合） | ✗（公开 HTTP/WS 外部端点不向 service token 开放） | 任意已存在用户（同普通认证规则） | 任意已存在用户（有会话时） | ✗ | ✗ |
| `/internal` 身份接口 | ✗ | ✗ | 仅 §3.7 授权端点 | ✗ | ✗ | ✗ | ✗ |

`管理等级 2` 单元格中的“可交互登录”取决于是否存在凭据；所有等级在本人资料/会话范围内仍遵守普通用户规则，但不得获得平台管理员权限。管理等级 3/4 无交互会话，因此不能用外部端点“本人操作”；它们被读取/校验时仅作为真实用户记录。服务调用者不因能读取资料而获得修改或管理员行为能力。

平台管理员与 Syncwave 的“本人”权限叠加：管理员对他人资料/设置/通知账号/会话管理仅通过受权管理员路径；对公开资料和在线状态的读取仍遵循存在性规则。管理员 allowlist 不通过 API 下发，不能由普通用户修改或推断。

### 4.2 管理等级与发送资格

| 等级 | 平台管理员权限 | 可交互登录 | 系统通知账号搜索 | 业务通知发送者资格 | 写入约束 |
|---:|---|---|---|---|---|
| 0 | 否（除非在 allowlist） | 是（有凭据） | 否 | 否 | 默认；资料更新不改变等级 |
| 1 | 否（除非在 allowlist） | 是（有凭据） | 否 | 否 | 受权初始化/管理员等级接口 |
| 2 | 否（除非在 allowlist） | 是（有凭据） | 否 | 是 | 受权种子/管理员等级接口 |
| 3 | 否（除非在 allowlist） | 否（无凭据） | 是 | 是 | 通知账号创建（无凭据）或管理员等级接口；写入时目标不得有交互凭据/会话 |
| 4 | 否（除非在 allowlist） | 否（无凭据） | 是 | 是 | 同等级 3 |

内部资格校验：只有存在、当前等级 ≥2 的用户返回 eligible；等级变化后的下一次校验立即使用最新值；不缓存长期结果；不存在用户整次校验失败或由调用者拒绝，不得默认合格。

## 5. DDL、迁移与持久化边界

任务 4.2 的前向迁移（建议文件名 `0003_identity_settings.sql`，不得修改 0001/0002）必须包含以下冻结模型；本任务只冻结，不应用 DDL：

```sql
ALTER TABLE users
  ADD COLUMN ex text NOT NULL DEFAULT '',
  ADD COLUMN global_recv_msg_opt smallint NOT NULL DEFAULT 0,
  ADD COLUMN app_manager_level smallint NOT NULL DEFAULT 0,
  ADD CONSTRAINT users_ex_len CHECK (octet_length(ex) <= 4096),
  ADD CONSTRAINT users_global_recv_msg_opt_check
    CHECK (global_recv_msg_opt BETWEEN 0 AND 2),
  ADD CONSTRAINT users_app_manager_level_check
    CHECK (app_manager_level BETWEEN 0 AND 4);

CREATE INDEX users_display_name_prefix_idx
  ON users (lower(display_name) text_pattern_ops);
CREATE INDEX users_app_manager_level_idx
  ON users (app_manager_level, id);

CREATE TABLE user_commands (
  user_id bigint NOT NULL,
  command_type integer NOT NULL,
  command_uuid text NOT NULL,
  value text NOT NULL DEFAULT '',
  ex text NOT NULL DEFAULT '',
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, command_type, command_uuid),
  CONSTRAINT user_commands_type_nonnegative CHECK (command_type >= 0),
  CONSTRAINT user_commands_uuid_format
    CHECK (command_uuid ~ '^[A-Za-z0-9_.:-]{1,64}$'),
  CONSTRAINT user_commands_value_len CHECK (octet_length(value) <= 4096),
  CONSTRAINT user_commands_ex_len CHECK (octet_length(ex) <= 4096)
);

CREATE TABLE user_client_configs (
  user_id bigint NOT NULL,
  config_key text NOT NULL,
  config_value text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, config_key),
  CONSTRAINT user_client_configs_key_format
    CHECK (config_key ~ '^[A-Za-z0-9_.:-]{1,128}$'),
  CONSTRAINT user_client_configs_value_len
    CHECK (octet_length(config_value) <= 4096)
);

GRANT SELECT, INSERT, UPDATE, DELETE
  ON user_commands, user_client_configs
  TO syncwave_identity_runtime;
```

DDL 说明：

- 不使用外键；`user_id` 的逻辑引用由 Identity 事务/存在性检查保证。新表无自增 ID 序列，复合主键直接承载命令/配置身份。
- `updated_at` 由 Identity 写语句维护（包括 update/upsert），不依赖触发器；新建行与更新使用同一事务。
- `sessions`/`devices` 不新增列；会话列表使用现有 `sessions` 行与 device 元数据，活跃/撤销由既有字段判定。在线状态没有 Identity 表。
- 迁移对已有 `users` 的行不重写业务内容，新列有安全默认值；不得把已有用户升级为等级 2/3/4。平台管理员由 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` 配置；初始应用管理等级如需预置，只能通过受控迁移/种子/受权接口并有证据。任务 4.6 必须验证这一点。
- 回填/迁移验证：从空库到最新、从当前 0002 到 0003 的真实 PostgreSQL 迁移，现有用户计数保持不变，新列/约束/索引正确，旧会话/设备/凭据可用，无外键计数为 0，runtime 可 DML 但不能 DDL；不得修改已应用的历史迁移。

## 6. 配置与运行边界

| 配置 | 来源/格式 | 规则 |
|---|---|---|
| `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` | Identity 环境变量（新增；可选/空串表示无平台管理员） | 逗号分隔的十进制 Snowflake 用户 ID；去空白；非法/非正/重复项启动失败；每次请求按会话 `user_id` 检查；不热更新，变更需重启；不得从客户端请求或用户表字段推导平台管理员 |
| 现有 `SYNCWAVE_IDENTITY_SERVICE_*_TOKEN` | 部署 secret | 继续必需、独立、常量时间比较；新增 Notifications token 在 9.x 落地 |
| `SYNCWAVE_WS_SESSION_CHECK_MS` | Realtime 既有配置 | 会话撤销/强制下线对既有 WebSocket 的关闭窗口；默认 20s、最大 30s；测试 Gateway 可使用合法的小值 |

管理员 allowlist 仅授权平台管理员操作；客户端不能读写该列表。任何调用者权限检查失败必须返回 403/401 的稳定错误，不得用空数据、默认允许或降级成功替代。证据/日志不得打印配置值、service token、访问/刷新 token、ticket 或密码。

## 7. UI 合同（本轮只冻结）

端用户界面沿用现有 Electron/React 单 SPA、主题 token、shadcn/ui 组件、TanStack Query 正式实体缓存和现有 Main/Preload 安全边界；不引入第二套 UI/表单/缓存/状态库。身份 UI 通过现有 Main token 边界调用：当前会话登出继续走现有 Main auth IPC；会话列表/其他会话撤销使用窄身份 IPC（不接受渲染层原始 token 或通用任意端点代理）；本人资料/通知偏好等自服务端点只能加入精确 method+path(+query/body) allowlist。平台管理员/内部端点、对他人资料的写入和通知账号管理不加入渲染层 allowlist。

| Surface/入口 | 变更与真实行为 | 状态/验收 |
|---|---|---|
| 现有“设置”对话框（导航轨底部设置入口） | 保留诊断/版本信息，增加“资料”“消息通知”“登录设备”分区，使用现有 Dialog/Card/Input/Textarea/Label/Button/Badge/Separator/ScrollArea/Empty/Alert/Avatar；不新增导航或第二套页面 | 每个分区有加载、读取失败、空/无配置、保存中、保存成功、保存失败和校验错误；失败不能显示伪成功/伪空 |
| 资料 | 只读显示稳定用户 ID/用户名（不可编辑），可编辑昵称、头像 URL、简介，可选扩展资料 `ex`；头像使用现有 Avatar 预览；用户 ID/用户名/管理等级无编辑控件 | 成功后更新 Main auth 查询/可见资料并刷新公共资料缓存；校验失败/服务端错误不改变表单基线；不承诺上传头像文件管道（本 capability 不新增对象上传） |
| 消息通知 | 读取并修改 `global_recv_msg_opt` 的 0/1/2 三选项；使用现有 Button 组合/可访问文字/选中态，不另造基础控件；保存前展示当前真实值，保存失败保持原值 | 重新登录/另一设备读到相同值；不把失败或加载状态渲染为“正常接收”；不把接收选项用于绕过会话/推送规则 |
| 登录设备 | 调用 `GET /v1/auth/sessions`（分页、当前设备标识），列出设备名、规范化平台、最近活动/创建时间，提供退出指定其他会话与当前会话退出；当前会话退出走 Main auth 清理本地 token/连接，其他会话退出成功后重新读取列表 | 不显示 token/session secret；目标已撤销重复请求 204 幂等；其他设备不受影响；列表读取失败显示错误而非空列表；分页/加载更多可到达 |
| 联系人、群成员、资料卡 | 展示来自真实 v5 presence 订阅/快照的在线平台；用文本+状态标记，不用颜色单独承载；多平台显示去重平台集合；不显示 device/session/connection/token 或 background | 连接断开/会话撤销/强制下线后在协议窗口内收敛；状态未知/加载中/依赖失败显示“状态不可用/未知”，不得显示在线或离线假值；重连后重新订阅和刷新快照 |
| 管理等级/通知账号 | 不在端用户主界面提供创建/修改等级或管理查询入口；平台管理员通过受权 HTTP/CLI 管理；公共资料可展示真实 UserInfo（包括允许公开的等级字段），但不把等级变成可写控件 | 管理 API 的 UI/IPC 隔离见验收负向用例；端用户不能通过隐藏表单/请求体自升 |
| 会话/资料跨设备收敛 | 资料、全局通知设置等变化在本人多设备/其他服务视图按 4.9/4.8 的 v5 同步与受权读取收敛；重连后重新读取权威数据 | 不永久显示旧昵称/旧头像；更新失败不发布成功；不以本地缓存/乐观结果替代最新真实值 |

该 UI 扩展在 [desktop-ui-design-contract.md](desktop-ui-design-contract.md) 中登记为 Identity 扩展；本阶段不新增官方 shadcn 控件或框架，若实现确需新增官方组件，须先更新该 UI 合同并说明必要性/影响，不能另引组件库。在线状态作为连接级瞬态由现有 WS 状态轨道承载，不写正式实体/持久缓存，不写入磁盘，断线清空。

**UI 实现状态（2026-12-20）**：任务 11.12 已在同一单 SPA/Electron 中实现上述联系人资料卡与群成员在线状态展示：renderer 只解析当前最终 WS v5 `presence.snapshot`/`presence.updated`，通过固定 Main IPC 发送订阅；状态仅保存在连接级内存，不写 Query/IndexedDB/磁盘，只展示去重平台名，不展示 device/session/connection/token/background；断线显示“状态不可用”、重连后重新订阅并校准。真实打包 Electron + 真实 Identity/Collaboration/双 Gateway 的 1/1 E2E 证据见 任务 11.12 报告。

## 8. 待验收与实现分工

完整用例、真实依赖、fixture、并发/故障、性能门槛和证据路径见 [Identity 验收计划](im-identity-acceptance-plan.md)。实现落点：

- 4.2：§5 迁移、真实 PG 迁移/约束/无外键/回填测试。
- 4.3：§3.1 会话查询/登出/强制下线、令牌与票据失效、会话并发。
- 4.4：§3.2 用户资料/批量/账户检查/管理员查询/并发更新。
- 4.5：§3.4 设置/命令/客户端配置及隔离/分页。
- 4.6：§3.5 通知账号、等级控制、真实身份/凭据规则与内部发送者资格。
- 4.7：§3.6 真实在线状态查询/订阅/取消/更新与撤销收敛。
- 4.8：§3.7 其他服务读取最新公开资料的内部接口及跨服务收敛。
- 4.9 已完成：本人资料/设置/权限接入 `/v1/sync` v5 `profile`/`user_commands`/`client_configs` 页段与多端收敛（见 任务 4.9 REPORT）。
- 4.10：真实依赖端到端、负向权限、敏感信息检查。
- 11.11/11.13/11.15：§7 设置/通知、无障碍与真实打包 Electron 验收；11.12 在线状态 UI 已完成（见 任务 11.12 REPORT）。

当前 4.2-4.10 已按各自任务实现并有阶段证据；相关 UI/Electron 任务中 11.12 已完成，其余尚未完成，IDN-PERF/IDN-FAIL 完整矩阵仍与 12.3/12.4 共担。上述任务任一未完成时不得把对应能力写成已实现或通过。4.10 不能替代最终独立验收（12.11）；缺少真实 PostgreSQL/Realtime/双 Gateway/Electron 等条件时按验收计划登记 `blocked`，禁止 mock。
