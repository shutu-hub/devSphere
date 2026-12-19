# Tasks

## 1. 真实配置、Redis 与平台边界

- [x] 1.1 在 `deploy/compose/docker-compose.dev.yml` 增加最小权限 Redis ACL 用户 `identity`（只允许 `syncwave:identity:*` 与所需票据命令）、`REDIS_IDENTITY_PASSWORD`、业务 Redis/服务 token 环境示例与已忽略本地 env；用本项目真实 Compose 重启 Redis 并核对旧数据卷保留、health 用户仍只能 PING、identity 用户可用且越界 key/命令被拒绝。
- [x] 1.2 扩展 platform 配置/Dependencies 管理独立业务 Redis 连接与通用业务 Router 生命周期入口（不改变 health 探针/退出/S1 路由语义），保持 S1 测试；验证真实 health 与业务 Redis 连接分离、关闭清理、错误不泄露连接串。
- [x] 1.3 在 Identity 服务配置中校验必填业务 Redis 与两个内部 caller token（长度/唯一/无空白、固定角色/URL），配置缺失或非法时安全非零失败；补配置规则测试，禁止打印真实 token/凭据。

## 2. Identity 真实业务与内部合同

- [x] 2.1 实现 Argon2id 密码哈希/校验、opaque access/refresh/ticket 生成解析、SHA-256/constant-time 比较与 UUIDv7；补非法格式/类型/密码边界/格式互斥单元测试。
- [x] 2.2 实现 `POST /v1/auth/register` 与资料 GET/PATCH/读取，真实 PostgreSQL 事务写 `users/user_credentials`；验证唯一/规范化/约束/密码非明文/无秘密响应/未知用户 404。
- [x] 2.3 实现 `POST /v1/auth/login` 与 `POST /v1/auth/logout`：每次登录新设备/会话、15m access/30d 绝对 refresh、只存哈希、统一错误凭据、真实撤销；用真实 PG 与独立连接核对会话/设备行。
- [x] 2.4 实现 `POST /v1/auth/refresh`：行锁事务轮换 token、保留 previous 哈希、generation 增加、旧 access 失效、旧/不匹配 refresh 撤销会话，并补并发刷新/响应丢失重放的真实 PG 测试。
- [x] 2.5 实现 WS 票据签发与内部 `ws-tickets/verify`，使用真实 Redis TTL/`GETDEL` 原子消费、会话/绑定校验与 Redis 故障 503；验证并发 ticket 至多一次成功、撤销后拒绝、无明文票据日志。
- [x] 2.6 实现内部 `sessions/verify`、`ws-tickets/verify`、`users/batch` 与 caller 允许列表/服务凭据校验；测试允许矩阵、普通 access/伪造 uid/伪造 caller 头拒绝、batch 上限/去重/无秘密。
- [x] 2.7 实现统一 error envelope、JSON/体大小/404/405 错误映射与真实 HTTP 路由装配；补真实服务入口健康/业务/错误/404 测试，确认 S1 health/metrics/退出合同不退化。

## 3. 真实失败基线、并发与桌面认证

- [x] 3.1 在目标实现前或缺陷 fixture 上记录关键失败 baseline：无服务凭据访问内部接口被放行、票据重复/并发消费、refresh 重用未撤销、密码/会话秘密泄漏断言；保留非零退出输出，修复后同场景通过。
- [x] 3.2 在 Electron Main 实现窄 auth IPC（固定方法/路径、可信 frame/参数校验、超时/响应上限、不跟随重定向、不记录秘密）；preload 只暴露固定 auth 方法，token 仅存在于 Main 内存，补 IPC/安全策略测试。
- [x] 3.3 实现 renderer 真实 auth 页面：注册、登录、当前用户、loading/错误/会话过期（一次真实 refresh 恢复或重新登录）、退出与账号隔离清理；使用既有 shadcn 组件与语义主题，验证焦点/键盘/对比度/按钮可达尺寸，不使用 mock 用户或假会话。
- [x] 3.4 使用真实打包 Electron 应用连接真实 Identity/PostgreSQL/Redis 跑通注册→登录→me→refresh/过期→退出、错误凭据、依赖失败与 renderer 无原始 token/任意网络；保存真实 E2E 证据。

## 4. 预算、文档与阶段证据

- [x] 4.1 执行并保存真实接口预算：每个公开接口至少 20 次成功/适用失败调用，密码操作至少 100 次安全场景，refresh/WS 票据按 1/5/10 并发档记录全部尝试、成功/失败分类、延迟/错误与独立 PG/Redis 终态；保留失败/超时/取消分母，不用 mock green。
- [x] 4.2 更新 Rust/Web README、Compose/config 示例、service/环境变量说明、S1 健康回归命令与 S2 验证入口；明确新必填配置、token 安全边界、内部 caller 矩阵和真实依赖前置；不修改 S1 历史证据。
- [x] 4.3 生成 S2 证据报告（`docs/engineering/evidence/p1/S2/<attempt>/`）：绑定 revision/未跟踪哈希/环境/端口/fixture/命令/退出码/权威 DB/Redis 行/窗口/失败分母/限制；复核 OpenSpec 与文档链接、秘密扫描、任务勾选，所有未完成项不得标 `passed`。
