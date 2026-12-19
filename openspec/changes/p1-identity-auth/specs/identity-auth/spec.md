# Spec Delta

## Purpose

为 P1 核心聊天链路提供真实、可撤销、可持久化恢复的 Identity 认证能力：用户能以用户名/密码注册登录，获得受会话绑定的 opaque access/refresh 令牌和一次性 WS 票据，服务间能通过受控 caller 凭据验证这些身份，桌面端通过真实 auth 页面完成登录、会话过期处理和退出。

## ADDED Requirements

### Requirement: 用户注册
用户 SHALL 能通过 `POST /v1/auth/register` 注册账号。用户名 MUST 规范化为 ASCII 小写并满足 `[a-z0-9_]{3,32}`；密码 MUST 为 8–128 个 Unicode 字符并使用 Argon2id（64 MiB 内存、t=3、p=1、16 字节 salt、32 字节输出）保存；显示名 MUST 非空且 1–60 字符，省略时默认为规范化用户名；`bio` 不超过 280 字符，`avatar_url` 不超过 512 字符。注册 MUST 在同一个本地 PostgreSQL 事务中写入 `users` 与 `user_credentials`，不得返回密码、密码哈希或任何秘密；重复用户名 MUST 以 HTTP 409 和稳定错误码 `username_taken` 拒绝。

#### Scenario: 合法注册
- **WHEN** 客户端提交合法用户名、密码、显示名和资料
- **THEN** 服务返回 HTTP 201 和用户基础资料，PostgreSQL 中存在用户与 Argon2id 凭据行，响应与日志不含密码或密码哈希

#### Scenario: 用户名唯一与规范化
- **WHEN** 已注册用户名 `Alice_01`（规范化为 `alice_01`）后再次注册 `alice_01`
- **THEN** 第二次注册返回 HTTP 409 `username_taken`，数据库仍只有一条用户记录

#### Scenario: 非法输入拒绝
- **WHEN** 客户端提交大写/超长用户名、空显示名、超长 bio/avatar 或 7/129 字符密码
- **THEN** 请求以 HTTP 400 `invalid_request` 拒绝且不产生用户或凭据行；错误不包含 SQL、路径或秘密

### Requirement: 登录与设备/会话创建
`POST /v1/auth/login` SHALL 校验用户名和密码。每次成功登录 MUST 创建新的 `devices` 行和新的 `sessions` 行，返回 access token、refresh token、`token_type`、`expires_in`、到期时间和当前用户资料；access token 有效期 MUST 为 15 分钟，refresh token MUST 使用不可滑动的绝对 30 天有效期。令牌 MUST 为高熵 opaque 字符串，服务端只存秘密的 SHA-256 哈希；设备名称最多 80 字符、平台最多 32 字符。错误凭据、未知用户和错误密码 MUST 返回相同的 HTTP 401 `invalid_credentials`，不得泄露账号是否存在。多设备登录 MUST 产生独立设备和独立会话。

#### Scenario: 登录返回令牌并持久化会话
- **WHEN** 已注册用户用正确密码与设备信息登录
- **THEN** 返回 HTTP 200 的两个 opaque 令牌及到期信息，`devices` 与 `sessions` 各新增一行，`sessions` 只保存两个 32 字节 token 哈希，原始令牌不落库

#### Scenario: 未知用户与错误密码不可区分
- **WHEN** 分别用未知用户名和已知用户的错误密码登录
- **THEN** 两者均返回 HTTP 401 `invalid_credentials`，响应正文和可观察错误语义一致

#### Scenario: 多设备独立会话
- **WHEN** 同一用户连续两次登录
- **THEN** 生成两个不同的设备/会话和四份不同的原始令牌

### Requirement: 访问令牌验证与资料接口
受保护外部接口 MUST 验证 `Authorization: Bearer <access_token>` 的格式、会话归属、未撤销状态、access token 哈希与 access 过期时间；验证 MUST 直接以真实 PostgreSQL 会话状态为准，不得信任浏览器提供的 `uid`/用户头或仅凭未验证的 token 声明。`GET /v1/users/me`、`PATCH /v1/users/me`、`GET /v1/users/{user_id}` MUST 返回用户资料（`id`、`username`、`display_name`、`bio`、`avatar_url`、`created_at`、`updated_at`）；`PATCH` 只允许当前用户修改 `display_name`、`bio`、`avatar_url`（null/空可清除头像），不得修改密码或用户名。未知用户 MUST 返回 HTTP 404 `user_not_found`。会话被撤销或过期后，后续请求 MUST 返回 HTTP 401 `unauthorized`。

#### Scenario: 登录后读取与更新自己的资料
- **WHEN** 客户端携带刚登录的 access token 读取 `/v1/users/me`，随后更新显示名和 bio
- **THEN** 两次请求返回 HTTP 200 且资料更新持久化到 PostgreSQL；响应不包含任何 token 或密码字段

#### Scenario: 跨用户与撤销后访问拒绝
- **WHEN** 用户 A 的 access token 被用于读取用户 B，或该会话已退出/被撤销
- **THEN** 跨用户读取按资料可见性返回已存在用户资料（不得返回用户 B 的秘密），撤销后的任何受保护请求返回 HTTP 401 `unauthorized`

#### Scenario: 伪造浏览器身份头无效
- **WHEN** 未带有效 access token 的请求携带 `X-User-Id`、`X-Actor` 或类似用户头
- **THEN** 请求 MUST 被 HTTP 401 `unauthorized` 拒绝，不得把任何头当作可信身份

### Requirement: Refresh 轮换、重放撤销与退出
`POST /v1/auth/refresh` SHALL 校验 refresh token 类型、会话未撤销、绝对 refresh 过期时间和当前/上一代哈希。每次成功刷新 MUST 在 PostgreSQL 事务内轮换 access 与 refresh 秘密、把上一代 refresh 哈希保存到 `previous_refresh_token_hash`、将 `refresh_generation` 加一并保持原 refresh 绝对到期时间；旧 access token MUST 因当前哈希被替换而失效。对同一已存在会话提交不匹配当前/上一代秘密的 refresh token MUST 撤销该会话并返回 HTTP 401 `invalid_refresh_token`，不得提供旧 token 宽限期。refresh 响应丢失后客户端下次使用旧 refresh token MUST 触发重放撤销并要求重新登录。`POST /v1/auth/logout` MUST 验证 access token 并撤销当前会话，成功返回 HTTP 204；重放或过期 refresh 后会话终态必须可在独立 PostgreSQL 连接上验证。

#### Scenario: 正常刷新轮换
- **WHEN** 客户端用当前 refresh token 刷新
- **THEN** 返回 HTTP 200 的新 access/refresh token，数据库 refresh generation 增加、上一代哈希等于旧 refresh 哈希、绝对 refresh 到期时间不变，旧 access token 随即失效

#### Scenario: 旧 refresh 重放撤销会话
- **WHEN** 已成功刷新后再次提交同一旧 refresh token
- **THEN** 返回 HTTP 401 `invalid_refresh_token`，独立连接查询到该会话 `revoked_at` 非空且撤销原因为重放

#### Scenario: 并发刷新只产生一个成功轮换
- **WHEN** 多个并发请求同时提交同一个当前 refresh token
- **THEN** PostgreSQL 行锁序列化后恰有至多一个请求成功轮换，其余请求触发重放保护并使会话撤销，不出现两个有效新 refresh token

#### Scenario: 退出撤销当前会话
- **WHEN** 已登录客户端调用 logout
- **THEN** 返回 HTTP 204，该会话立即撤销，后续 access、refresh 和内部会话验证均失败

### Requirement: 一次性 WS 票据
`POST /v1/auth/ws-ticket` SHALL 只对有效 access 会话签发一次性 ticket，TTL MUST 为 60 秒，票据 MUST 绑定 user/device/session 且 Redis 只保存哈希 key/必要上下文；签发响应是唯一返回原始票据的位置。内部 `POST /internal/v1/auth/ws-tickets/verify` MUST 原子消费票据，同一票并发验证 MUST 至多一次成功；票据不存在、已消费、过期、绑定不匹配或对应会话已撤销 MUST 返回 HTTP 401，不得回退为可重放票。Redis 不可用 MUST 返回 HTTP 503 `dependency_unavailable`，不得返回假票据或成功。

#### Scenario: 票据仅在首次验证成功
- **WHEN** 客户端持有效 access token 获取票据后并发或先后两次调用内部验证
- **THEN** 至多第一次返回可信 `user_id/device_id/session_id`，其余返回 HTTP 401，Redis 中票据 key 被原子删除且 60 秒 TTL 已设置

#### Scenario: 撤销后票据拒绝
- **WHEN** 已签发票据后会话被 logout 或撤销，再消费该票据
- **THEN** 票据仍按一次消费处理，验证返回 HTTP 401，不建立可信身份

#### Scenario: Redis 故障不返回假成功
- **WHEN** 真实 Redis 不可用或票据存储返回错误
- **THEN** 签发/验证返回 HTTP 503 `dependency_unavailable`，响应不含 Redis 凭据、票据或驱动栈

### Requirement: 内部服务认证与 caller 允许列表
内部接口 MUST 只接受配置的高熵服务凭据，并通过 `Authorization: Bearer <service-token>` 将凭据映射到明确 caller；普通用户 access token、浏览器伪造的 caller/uid 头、缺失/错误凭据 MUST 被 HTTP 401 拒绝。caller 权限 MUST 为：`sessions/verify` 仅允许 Collaboration 与 Realtime；`ws-tickets/verify` 仅允许 Realtime；`users/batch` 仅允许 Collaboration。已认证 caller 调用未授权内部接口 MUST 返回 HTTP 403 `service_not_allowed`。`sessions/verify` 返回可信 user/device/session 上下文和 access 到期时间；`users/batch` 最多接受 100 个 UUID、去重并返回受控公开资料，不返回秘密。

#### Scenario: caller 权限矩阵
- **WHEN** 使用 Realtime 服务凭据调用 `users/batch` 或使用 Collaboration 服务凭据调用 `ws-tickets/verify`
- **THEN** 返回 HTTP 403 `service_not_allowed`，不产生业务副作用

#### Scenario: 普通令牌与伪造头不可进入内部接口
- **WHEN** 请求携带普通用户 access token、空 token 或 `X-Syncwave-Service`/`X-User-Id` 伪造头调用内部接口
- **THEN** 返回 HTTP 401，内部接口不信任任何浏览器可设置的身份/caller 头

#### Scenario: 真实会话与批量资料验证
- **WHEN** 合法 caller 验证有效 access token 并用不超过 100 个用户 ID 请求批量资料
- **THEN** 返回对应当前资料列表（去重、可复现顺序）且不包含密码、token 哈希或内部错误

### Requirement: 统一错误与秘密脱敏
所有 Identity 业务错误 MUST 使用稳定 JSON envelope `{"error":{"code","message","request_id"}}`，包含稳定错误码、可读且不含内部路径/SQL/token/密码的 message 和 request_id；HTTP 状态 MUST 符合语义（400/401/403/404/409/413/415/500/503）。响应、日志、trace、Redis 值和数据库错误 MUST 不泄露密码、原始 access/refresh/WS ticket、服务 token、PostgreSQL/Redis 连接串或驱动栈。健康/指标路由及既有 S1 状态字段 MUST 保持兼容。

#### Scenario: 输入与内部错误安全
- **WHEN** 提交畸形 JSON、超大请求体或触发数据库/Redis 内部错误
- **THEN** 返回对应 HTTP 状态的标准 error envelope，响应不含秘密、SQL、连接串或堆栈，`request_id` 存在

#### Scenario: 健康合同不退化
- **WHEN** 在新增业务路由后访问 `/health/live`、`/health/ready` 和 `/metrics`
- **THEN** S1 的字段、必需/可降级语义和真实依赖探测行为保持兼容

### Requirement: 真实桌面 auth 页面与窄 IPC
Electron renderer SHALL 提供真实注册、登录、会话检查、会话过期处理、退出页面；所有认证 HTTP 必须通过受控 Main 进程传输到身份服务，renderer MUST NOT 直接访问任意网络地址，也不得把原始 access/refresh token 暴露给页面脚本或写入浏览器存储。Main MUST 校验可信 frame、参数数量和固定方法/路径，不转发任意 URL/方法；退出/过期 MUST 清理本地会话状态并在必要时清除认证查询缓存。页面 MUST 使用既有 shadcn 组件和语义主题，提供加载、错误、禁用/焦点、键盘可用和可读对比度；不得用 mock 用户/假登录/假会话充当实现。真实 Electron 流程 MUST 能完成注册→登录→me→refresh/重新认证→退出，并显示未知凭据、依赖错误和会话过期状态。

#### Scenario: 真实注册登录与退出
- **WHEN** 用户在真实 Electron auth 页面注册、登录、访问当前用户并退出
- **THEN** 请求真实到达 Rust Identity 与 PostgreSQL/Redis，页面显示真实用户/错误状态，退出后 Main 清除本地令牌且后续页面需要重新登录

#### Scenario: 会话过期与刷新
- **WHEN** access token 过期但 refresh 仍有效，页面重新检查会话
- **THEN** Main 通过真实 refresh 轮换一次后完成当前用户检查；refresh 失败或被重放撤销时清除本地会话并展示重新登录状态

#### Scenario: 真实失败态与安全边界
- **WHEN** 身份服务不可达、凭据错误或会话已撤销
- **THEN** 页面显示与真实服务结果一致的可读错误，不显示假用户或假成功；renderer 无任意网络访问，原始 token 不可从页面全局读取

### Requirement: 真实依赖与可验证验收
注册/登录/refresh/logout/资料/内部验证/WS 票据 MUST 在真实 PostgreSQL 17 与 Redis 7 上运行；本阶段不得以内存仓库、SQLite、mock HTTP 或固定返回替代真实依赖语义。MUST 提供可执行失败 baseline（至少覆盖未认证访问内部接口、旧 refresh 重用撤销、并发票据重复消费、缺失真实依赖），并保留所有失败/超时/取消分母与权威数据库/Redis 终态证据。公开接口至少 20 次真实调用、密码操作至少 100 次安全场景复验、并发 refresh/WS 票据按 1/5/10 档验证一次消费/撤销语义；真实 Electron E2E 使用本地打包应用连接真实后端。

#### Scenario: 失败 baseline 可失败且修复后通过
- **WHEN** 在实现前或用例故意破坏关键断言/缺失约束时运行认证测试
- **THEN** 测试非零失败，不以 skip、mock 或吞错变绿；实现完成后相同场景真实通过

#### Scenario: 并发与恢复终态
- **WHEN** 以 1/5/10 并发提交 refresh 与 WS 票据验证
- **THEN** 每档报告全部尝试、成功/失败分类和终态；refresh 重放使会话撤销，票据最多一次消费，结果用独立 PostgreSQL/Redis 连接核验

#### Scenario: 真实桌面端到端
- **WHEN** 使用真实打包 Electron 应用连接真实 Identity/Collaboration/Realtime 依赖运行 auth 流程
- **THEN** 注册、登录、me、refresh/过期、退出和错误状态通过真实 HTTP/IPC/PG/Redis 完成并留有可复现证据
