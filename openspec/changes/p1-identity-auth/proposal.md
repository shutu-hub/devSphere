# Proposal

## Why

S1 技术骨架和 P1-F 核心表已完成，但 Identity 目前只有健康/指标与迁移入口，用户无法真实注册、登录、维持或撤销会话，S3/S4 也没有可信身份与一次性 WS 票据可依赖。P1 目标要求真实 PostgreSQL/Redis 业务闭环，不能用假登录、假会话或内存替身补齐；现在需要冻结并实现 S2 的认证切片。

## What Changes

- 在 Identity 服务实现真实注册、登录、refresh、logout、一次性 WS 票据、当前用户资料读取/更新和其他用户资料读取。
- 实现内部 `sessions/verify`、`ws-tickets/verify`、`users/batch`，使用服务 caller 允许列表和高熵服务凭据；浏览器/普通 access token 不得调用内部接口，服务凭据不能声明任意 actor。
- 使用既有 `users/user_credentials/devices/sessions` 表；新增真实 PostgreSQL/Redis 配置：`SYNCWAVE_BUSINESS_REDIS_URL`（Identity 业务票据，独立 Redis ACL 用户）、`SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN`、`SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN`。不修改已发布 P1-F 迁移。
- 扩展 platform 的业务路由生命周期入口和 Redis 业务连接所有权，同时保持 S1 健康/指标/退出合同；Identity 服务自测及全部真实依赖验证必须使用真实 PG/Redis。
- 在 Electron 内 React renderer 增加真实 auth 页面和窄 IPC 传输：注册、登录、当前用户、会话过期刷新/重新登录、退出；token 由 Main 进程内存保存，renderer 不直接访问网络、不持有原始 token；保留 CSP/Node 隔离和 shadcn/极简/无障碍合同。
- 冻结 Argon2id、opaque access/refresh/ws-ticket 格式、TTL、错误 envelope、撤销/重放语义和内部 caller 权限矩阵；按要求提供真实集成、并发重放、失败 baseline、真实服务入口和真实桌面 E2E 证据。

## Capabilities

### New Capabilities
- `identity-auth`: Identity 注册/登录/会话/refresh/退出/资料/WS 一次性票据、内部可信身份验证与桌面 auth 页面。

### Modified Capabilities

无。

## Impact

- 代码：`syncwave-rust/services/identity/`、`syncwave-rust/crates/platform/`、`syncwave-rust/deploy/compose/`、`syncwave-rust/deploy/config/`、`syncwave-web/electron/`、`syncwave-web/src/` 及相关真实测试/README。
- 数据：复用 P1-F Identity 四张表；不新增业务表或迁移；Redis 新增 Identity 业务 ACL 用户和票据 key 空间，不改变 PostgreSQL 所有权。
- 安全/运行：Identity 启动配置新增必填业务 Redis 与内部服务 token；服务健康合同不变；浏览器仍只能通过受控 Electron IPC 访问 Identity，renderer CSP 不放宽。
- 依赖：Rust 增加 Argon2id、SHA-256/hex/constant-time 比较和 UUIDv7/chrono 相关能力；不引入新 UI 组件体系或第二正式缓存。
- 非目标：OAuth/SSO/MFA、密码修改/找回、组织/租户/角色、设备列表/远程踢设备、Identity Outbox/Worker、聊天/房间接口、Files/Notifications/Social、生产部署和归档。
