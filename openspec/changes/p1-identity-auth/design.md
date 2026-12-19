# Design

## Context

参见 [proposal](proposal.md) 与 [identity-auth spec](specs/identity-auth/spec.md)。P1-F 已创建 `users/user_credentials/devices/sessions` 及 runtime/migrator 分权；当前 Identity 只有 `serve()`/`migrate()`、平台健康路由和 `syncwave_identity_runtime` 的 DML 权限。S1 的 Identity 健康合同为 PG 必需、Redis 可降级，健康用户只能 PING；桌面 renderer 当前 CSP `connect-src 'none'` 且仅通过窄 IPC 读取健康/窗口信息。S2 必须在不伪造业务、不破坏 S1 健康合同的前提下提供真实认证、内部调用和 auth 页面。

## Goals / Non-Goals

**Goals:** 真实注册/登录/refresh/logout/资料/WS 票据和内部 caller 认证；冻结安全语义、错误 envelope、并发/撤销行为；真实 PG/Redis 和真实 Electron auth 流程；为 S3/S4 提供可信 AuthContext 与一次性票据合同。

**Non-Goals:** 不新增表/迁移、不实现 OAuth/SSO/MFA/密码找回/组织权限、设备管理、编辑/撤回聊天或 Identity Outbox；不启动 S3/S4 业务、不写假端点、不改变 renderer CSP 去开放网络，也不把 P1 认证称为生产安全/HA 完成。

## Decisions

### 1. 服务内模块与共享平台边界

- Identity 新增真实模块：`config`（校验业务 Redis/service token）、`security`（Argon2id、UUIDv7、opaque token/ticket 生成解析与哈希）、`store`（PostgreSQL 会话/资料事务与 Redis 票据）、`http`（DTO、路由、内部 caller 中间件与统一错误）。不建空 `domain/application/adapters` 目录；纯函数与真实 SQL 直接落在这些职责模块。
- `crates/platform` 只增加通用技术能力：`server::run_with`/组合业务 Router 的 `Router` 能力（供服务装配）、Redis 业务连接（独立于 health 连接）与无 secret 错误；不放 Identity DTO、token 规则或业务 SQL。业务 Router 的状态仍由服务拥有，健康路由与指标/退出保持原合同。
- 服务入口 `identity-server` 继续由 `serve()` 装配；新增测试可用的真实装配入口读取同一环境并返回 Router + Dependencies，不另建 mock state。

### 2. 配置与真实 Redis 权限

- Identity 新增必填 `SYNCWAVE_BUSINESS_REDIS_URL`（`redis://identity:<password>@host:port/`；无 query，用户必须为 `identity`）用于票据；S1 的 `SYNCWAVE_REDIS_URL`（health 用户）仍只做 health PING。`Dependencies` 持有两套有界连接（health/business），业务 Redis 与 health 客户端分开；失败只影响票据接口并返回 503，不伪造健康或票据结果。
- Redis ACL 新增 `identity` 用户，仅允许 `syncwave:identity:*` key 空间及所需最小命令（`PING`、`SET`、`GETDEL`、`TTL`，不授予通配管理命令）；Compose 以新环境变量 `REDIS_IDENTITY_PASSWORD` 生成 ACL。已有 Redis 卷不被删除；仅更新 Compose 配置并重启本项目容器以应用 ACL，票据本来就是可重建状态。
- Identity 新增必填 `SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN`、`SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN`；各 ≥32 个非空可见字符、不得相同/含空白；缺失或非法配置在启动时安全失败。只记录固定配置 error code，不打印 token。测试/local env 文件（已忽略）同步加值，示例文件只放占位值。
- 不新增业务迁移：P1-F 的四表足够；S2 不通过改历史迁移解决配置/权限。其他服务在 S3/S4 需要 caller token 时使用同一服务凭据合同，但本阶段不实现其出站客户端。

### 3. 令牌、密码与会话语义

- 密码使用 Argon2id，参数固定为 `m=65536 KiB, t=3, p=1, salt=16 bytes, output=32 bytes`，PHC 字符串存入 `user_credentials`；密码按 Unicode 字符 8–128 校验。注册/登录都不记录密码；未知用户的登录执行同成本 dummy Argon2 校验后返回统一错误，避免明显存在性/耗时差异。
- opaque 令牌格式冻结：access `swa1.<session_uuid>.<64-hex-secret>`，refresh `swr1.<session_uuid>.<64-hex-secret>`；服务端只存 secret（ASCII）的 SHA-256 32 字节到对应列，比较使用 constant-time。拒绝把 access 当 refresh（类型前缀不匹配）且客户端无法用 session UUID 伪造身份。
- 登录创建新设备（名称/平台默认空，长度约束）+ 新会话；access TTL 900 秒，refresh 绝对 TTL 30 天。refresh 成功在同一 `SELECT ... FOR UPDATE` 事务中轮换 access/refresh、保存 `previous_refresh_token_hash`、`refresh_generation+1`，不延长 refresh 绝对到期；更新当前 access 哈希意味着旧 access 立即失效。旧 refresh 匹配 previous 或不匹配当前/上一代均撤销会话（`revoked_reason=refresh_replay`）；并发刷新由行锁串行化，第二个请求看到上一代后触发重放撤销。响应丢失后重用旧 token 即撤销，客户端需重新登录。
- 撤销可见性 P1 **不做验证缓存**：每次 access/内部 verify 直接读 PostgreSQL；HTTP 撤销窗口实际为数据库可用时的即时（满足 ≤5 秒合同），不引入 Redis/内存身份缓存，更不依赖 JWT claim。健康/业务 Redis 故障不使已撤销会话重新有效；PG 不可用时认证返回安全 503/500，不返回假身份。
- 错误码冻结：`invalid_request`/`invalid_json`/`invalid_credentials`/`invalid_refresh_token`/`unauthorized`/`service_not_allowed`/`username_taken`/`user_not_found`/`not_found`/`payload_too_large`/`unsupported_media_type`/`dependency_unavailable`/`internal_error`。错误 envelope `{"error":{"code","message","request_id"}}`；不把 SQL/驱动错误、token 或请求体放入 message/log。

### 4. 外部与内部 HTTP 合同

- 外部：`POST /v1/auth/register`（201 `{user}`）、`POST /v1/auth/login`（200 tokens + expires + user）、`POST /v1/auth/refresh`（200 新 tokens + expires）、`POST /v1/auth/logout`（204）、`POST /v1/auth/ws-ticket`（200 `{ticket,expires_at,expires_in:60}`）、`GET/PATCH /v1/users/me`、`GET /v1/users/{user_id}`。
- 资料 DTO 统一 `id, username, display_name, bio, avatar_url, created_at, updated_at`，时间为 UTC RFC3339（`Z`）；`PATCH` 使用可选字段，`avatar_url:null` 清除为 NULL，只更新当前 access 对应用户。用户资料对已认证用户可见，但不含密码/哈希/token。
- 内部：`POST /internal/v1/auth/sessions/verify`（Collaboration+Realtime）、`POST /internal/v1/auth/ws-tickets/verify`（仅 Realtime）、`POST /internal/v1/users/batch`（仅 Collaboration）。服务认证使用 `Authorization: Bearer <service-token>` 映射 caller；不读取 `X-Syncwave-Service`/`X-User-Id` 等可信头。sessions verify 只返回 `user_id/device_id/session_id/access_expires_at`；batch 最多 100 个 UUID、去重并按请求首次出现顺序返回存在资料。
- WS 票据：`wst1.<64-hex>`；Redis key 为 `syncwave:identity:ws_ticket:<sha256(full ticket) hex>`，value 仅含 `user_id/device_id/session_id/expires_at_unix`；签发使用带 TTL 的 SET NX（重试随机生成极少数冲突），验证用 `GETDEL` 原子消费后再校验绑定/会话未撤销（消费后即使拒绝也不可重放）。Redis 故障返回 `dependency_unavailable`；票据不在 query/日志/trace 打印。S2 实现签发/内部消费；Gateway 接入和撤销窗口在 S4。
- HTTP 请求体上限 16 KiB（batch/资料需可容纳 100 个 UUID），JSON/Content-Type 拒绝映射统一 envelope；统一 404/405 业务 fallback 只作用于 Identity 业务 Router，健康/指标路径仍按 S1 返回。

### 5. Electron auth 传输与页面

- `preload.ts` 只新增固定 `auth` 方法（register/login/me/logout；按实现需要暴露显式 refresh 或由 me 处理一次过期恢复），不新增通用 fetch/proxy。Main 校验可信 frame/参数数量、固定路径和方法、进程配置的 Identity endpoint；使用 Node `http` 类似 health 的 deadline/大小上限/不跟随重定向，不记录请求体/响应 token/密码。renderer CSP 与 Node 隔离保持不放宽。
- token 只存在 Main 进程内存；renderer 只得到用户资料/认证状态/错误码。`auth.me` 在 access 过期或 401 时只用已保存 refresh 尝试一次真实 refresh，成功后重试 me 一次；refresh 失败/被撤销则清除 Main 本地令牌并返回过期状态。logout 在需要时做同样的单次认证恢复后调用真实 logout，网络失败不假报已撤销；成功后清空本地令牌与认证查询缓存。应用重启不持久化 token，需重新登录（P1 范围，S6 再冻结正式会话持久化）。
- renderer 新增 auth feature：未认证时显示登录/注册表单（shadcn Card/Input/Label/Button/Alert/Empty 等既有组件），注册成功后自动用真实登录接口建立会话；认证后保留 S1 极简三栏壳并增加当前用户与退出入口。提供 loading/disabled/错误/会话过期/依赖不可用状态，焦点与 aria-live、44px 可触控操作、语义 token 对比度；不使用 mock 用户、不显示假聊天，所有业务错误与 Rust 结果一致。

### 6. 真实测试与失败基线

- 单元/规则测试：token 解析/类型/哈希、密码参数/校验、caller 矩阵、错误 envelope、配置校验；不得以内存 store 替代集成。
- 真实 PG/Redis 集成测试：注册唯一/规范化/密码非明文、登录设备会话、资料更新/跨用户、logout、refresh 轮换/旧 access 失效/旧 refresh 撤销、并发 refresh、票据签发与并发一次消费/撤销后拒绝/Redis 故障、内部 caller 允许/拒绝/伪造头、batch 上限/去重、TTL/过期（真实 DB 时间与 Redis TTL）。测试用真实 runtime 角色/业务 Redis 与独立连接核对权威行/副作用，不跳过。
- 失败 baseline：实现前/缺陷 fixture 上至少覆盖“无服务凭据访问内部接口被放行”“重复/并发票据可重复消费”“refresh 重用不撤销会话”等关键断言必须非零失败；保留输出与退出码，修复后同场景通过。
- 真实入口/桌面：真实 identity-server 启动健康/业务与 404 边界；真实 Electron 打包应用通过 Main IPC 完成注册→登录→me→refresh/过期→退出、错误凭据、依赖失败；验证 renderer 无 token/无任意网络。公开接口 ≥20 次，密码操作 ≥100 次安全场景，并发 refresh/WS 票据按 1/5/10 档记录成功/失败分母与独立终态。证据目录使用 `docs/engineering/evidence/p1/S2/<attempt>/`，绑定 revision/环境/fixture/命令/退出码/窗口与限制。
- 更新 truth 文档（README/env 示例/Compose/所有权/命令）并补 S2 专项验收切片；不修改 S1 历史证据、不提交/归档/推送。

## Risks / Trade-offs

- [每次请求都查 PostgreSQL，较缓存方案多一次查询] → P1 以正确撤销与简单性为先；通过连接池/索引支持并发，保留 S6/后续缓存优化为独立变更，不放宽撤销窗口。
- [旧 refresh 重用即撤销会话可能造成合法客户端/响应丢失用户需重新登录] → 这是冻结的安全合同；UI 明确会话过期，客户端不自动重放旧 refresh，后端测试覆盖响应丢失/并发。
- [Main 持有 token 增加 Main 职责] → 仅做固定路径传输与内存会话生命周期，业务规则/密码/令牌格式全部留在 Rust；窄 IPC 与 CSP 不放宽，renderer 获得的安全收益大于少量传输代码。
- [Argon2id 64 MiB 在高并发测试会消耗内存/CPU] → 测试控制并发样本并记录耗时/失败；不降低密码参数，不用假校验换速度。
- [新增必填配置使旧本地 env 不能直接启动] → 更新已忽略的本地 env、示例与 README，再重跑 S1 健康回归；不接受静默降级/空 token。

## Migration Plan

无数据库迁移。实施顺序：先更新 Redis ACL/业务 Redis 与平台生命周期/配置（不改变旧健康合同），再实现 Identity 业务与内部 caller、补真实测试/失败基线，最后实现 Electron 窄 IPC/auth 页面与真实 E2E。已有 Redis 容器通过本项目 Compose 重启应用 ACL，保留数据卷；若配置缺失/非法，服务启动安全失败，不删除任何卷、不修改历史迁移。回退仅回退本 change 代码/配置并移除新 Redis 用户；不触碰 P1-F 表和数据。
