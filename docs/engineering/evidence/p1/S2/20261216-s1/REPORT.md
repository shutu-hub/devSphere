# S2 Identity 认证阶段执行证据

- 日期：2026-12-16（Asia/Shanghai）；change：`p1-identity-auth`；范围：S2 Identity 真实后端、内部 caller/一次性 WS 票据合同与真实 Electron auth 页面。
- 状态：**实现自测完成；未执行阶段独立验收，最终 P1 独立验收仍在 S7。** 本报告不把它写成最终 `passed`。
- 分支/HEAD：`refactor` / `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；多数实现/文档为未跟踪工作区文件，绑定见本目录 `file-manifest.sha256`。
- 环境：WSL2、Docker 29.8.1、Compose v5.5.1、Rust/Cargo 1.93.0、Node 24.24.0、pnpm 10.10.0；真实 PG/Redis/NATS/Rust 镜像 RepoDigest 见 `environment.txt`。项目 `syncwave-s1-20261215` 使用真实 PG/Redis/NATS 卷；未删除其他项目资源。

## 1. 已实现范围

- Identity 真实 HTTP 业务：`POST /v1/auth/register`、`login`、`refresh`、`logout`、`ws-ticket`；`GET/PATCH /v1/users/me`；`GET /v1/users/{user_id}`。
- 内部接口：`POST /internal/v1/auth/sessions/verify`（Collaboration+Realtime）、`POST /internal/v1/auth/ws-tickets/verify`（仅 Realtime）、`POST /internal/v1/users/batch`（仅 Collaboration），服务 token 映射 caller，拒绝普通访问 token/伪造用户头/伪造服务头。
- 真实密码与令牌：Argon2id `65536 KiB/t=3/p=1/salt16/out32`；opaque access `swa1.<session_uuid>.<secret>`（15m）、refresh `swr1.<session_uuid>.<secret>`（绝对 30d）；只存 secret SHA-256；refresh 行锁轮换、旧 token 重用撤销、并发只允许一个成功；logout 撤销会话。
- 一次性 WS 票据：`wst1.<secret>`，60 秒，Redis `SET NX`/`GETDEL`，只存哈希 key 与必要用户/设备/会话上下文；Redis 故障返回 503；撤销后的票据消费拒绝。
- 真实依赖/配置：Identity 必填业务 Redis（`identity` ACL 用户）、health Redis（只 PING）、两个高熵服务 token；平台 Dependencies 管理独立业务 Redis 连接与业务 Router 生命周期，不修改 S1 health/退出合同；Compose/Redis ACL 新增 `REDIS_IDENTITY_PASSWORD`，已有卷不删除；recreate 后 marker 数据仍在。
- Electron：Main 内存 token、固定 auth IPC（register/login/me/logout），自动一次真实 refresh 恢复过期 access；renderer 真实注册/登录/会话过期/退出页面，使用已有 shadcn 组件、语义 token、中文错误映射；renderer 没有 token/localStorage 暴露，CSP/Node 隔离/导航拒绝不变。新双人握手品牌图标已接入应用图标和桌面壳/登录页。
- 没有新增数据库迁移，复用 P1-F 四张 Identity 表；没有实现聊天/房间/WS 握手/Outbox/Router，也未实现 Files/Notifications/Social。

## 2. 执行证据

| 检查 | 证据文件 | 结果 |
|---|---|---|
| Rust 格式、锁定构建、clippy、默认 workspace 测试 | `rust-final-format-build-clippy-tests.txt` | fmt/build/clippy/test 均 rc=0；Identity 7 个单元测试（含密码/令牌/配置规则）通过 |
| 真实 Identity 集成 | `identity-auth-integration.txt` | 5/5 通过：注册/资料/登录/退出、refresh 轮换与并发重放、Redis 一次性票据并发/撤销、内部 caller 矩阵、错误/体限/404/405 |
| 迁移与表约束回归 | `identity-collaboration-schema-migration.txt` | Identity/Collaboration schema 与 migration 4 个真实 PG 测试全部通过 |
| S1 真实依赖回归 | `s1-real-dependencies.txt` | 真实 PG/Redis/NATS/JetStream 5/5 通过 |
| S1 优雅退出回归 | `s1-graceful-exit-regression.txt` | 3 轮 × 3 服务真实 SIGTERM：`stop_rc=0`、`exited|0|false`、每轮 20 在途响应 |
| 真实服务健康与未实现路由 | `service-health-and-404.txt` | 三服务 ready 200/ok；`/v1/rooms` 均 404 |
| 配置缺失安全失败 | `config-startup-failures.txt` | 缺服务 token / 缺业务 Redis 均安全错误（`config_missing_service_token`/`config_missing_business_redis`）rc=1，无 DSN/秘密 |
| Redis ACL 与既有卷保留 | `redis-acl-and-volume.txt` | marker 经 Compose recreate 仍在；health 只能 PING；identity 可 SET/TTL/GETDEL 但越界 key 拒绝 |
| 真实 Redis 故障与恢复 | `auth-redis-failure.txt` | 停 Redis 时 WS ticket 503 `dependency_unavailable`；恢复后 200 |
| S2 公开接口预算 | `auth-budget.json` | 126 次密码操作（register 20、login 106）；register/login/me/patch/get-user/ws-ticket/internal verify/session verify/batch/refresh/logout 每组均 ≥20 次；refresh 与 WS ticket 1/5/10 档各 100 次，均 1 成功/99 401 |
| 安全缺陷失败基线 | `auth-negative-baseline.txt` | 故意断言缺失服务凭据可访问、票据可重用、refresh 重用不撤销、密码泄漏；4/4 失败、exit=1，证明断言可失败 |
| 独立 DB 会话终态 | `identity-db-inspection.txt` | 最近 auth 用户 1 凭据/1 设备/1 会话，1 撤销、0 active、generation=1、previous hash 已设置、Argon2id、hash 长度 32 |
| Web 类型/lint/单元 | `web-typecheck.txt`、`web-lint.txt`、`web-unit-tests.txt` | 均通过；9/9 单元通过 |
| Windows 打包 | `web-pack-win.txt`、`final-artifacts.txt` | typecheck/vite/Electron 构建、unpacked、portable 成功；产物哈希记录 |
| Electron 受控合同 | `electron-controlled-fixture-e2e.txt` | 2/2 通过；包含新 auth 入口、窗口/安全/CSP/导航合同；fixture 不是真实认证验收 |
| 真实后端 Electron 健康 | `electron-real-backend-e2e.txt` | 真实 Identity 注册/登录/me 后回归三服务健康，1/1 通过 |
| 真实认证 Electron E2E | `electron-auth-e2e.txt` | 2/2 通过：真实注册/登录/me、access 过期后一次 refresh、退出、错误凭据；Identity 停止时显示不可用错误；renderer 无 token/本地存储泄漏 |
| 环境/产物哈希 | `environment.txt`、`final-artifacts.txt` | 版本、镜像 digest、HEAD、图标与 unpacked/portable 哈希记录 |
| OpenSpec 校验 | `validation-summary.txt` | `p1-identity-auth` strict 校验通过，4/4 artifacts、17/17 tasks |

## 3. 并发/失败/安全结果

- refresh 并发 1/5/10 档：每档 100 次同一 refresh token 竞争，均恰好 1 个 200、99 个 401，会话最终被重放保护撤销；详情见 `auth-budget.json`。
- WS ticket 并发 1/5/10 档：每档 100 次同一 ticket 验证，均恰好 1 个 200、99 个 401；真实 Redis GETDEL 生效。
- 真实登录 Argon2id 在本地容器约 1.4s P50（`auth-budget.json` 记录实际数字）；没有降低参数，也未以 mock 计时替代。
- 观测到一次 Redis 重建后的首次业务连接失败（`dependency_unavailable`）随后重连成功；这是传输生命周期而非业务成功假象。最终独立验收会重新采样并区分环境波动与实现缺陷。
- 安全负向 fixture 明确不纳入 `pnpm test`；它故意失败，只用于证明断言能检测漏洞，不作为通过证据。真实通过证据是同一实现下的 `auth_integration`、`electron-auth-e2e` 与预算脚本。

## 4. 限制与未完成

- S3 Collaboration、S4 Outbox/Router/WS、S5 同步恢复、S6 React 真实聊天、S7 整链并发/故障/容量独立验收均未实现；本报告不声明 P1 完整完成。
- 未实现聊天 WS 握手/连接租约；S2 只签发/内部消费一次性票据。S4 才接入 Gateway。
- token 仅存于 Main 进程内存，应用重启需重新登录；未持久化到 renderer/localStorage。P1/S2 不做 HTTP 验证缓存，撤销读取直接查询 PG。
- 没有生产签名、安装器、HA、备份恢复、容量/SLO、正式独立阶段验收；portable 为未签名开发预览；测试只覆盖当前本地隔离服务。
- Electron 认证 E2E 使用 `release/win-unpacked` 打包应用；portable 包装器构建成功（见 `web-pack-win.txt`），但本阶段未单独重跑 portable 的首次窗口/CDP 启动探测，S1 的旧 revision portable 证据不代替本阶段结论。
- 真实后端健康 E2E 曾在组合执行时出现一次 5s 首探超时；单独复跑通过，最终 `service-health-and-404.txt` 也全为 200/ok。该波动保留在此说明，不将其包装成零失败历史。
- 未修改历史 S1/P1-F 证据；旧证据绑定旧 revision，不代替本阶段新证据。

## 5. 相关入口

- [Change proposal](../../../../../../openspec/changes/p1-identity-auth/proposal.md)
- [Design](../../../../../../openspec/changes/p1-identity-auth/design.md)
- [Spec](../../../../../../openspec/changes/p1-identity-auth/specs/identity-auth/spec.md)
- [Tasks](../../../../../../openspec/changes/p1-identity-auth/tasks.md)
- [Rust README](../../../../../../syncwave-rust/README.md)
- [Web README](../../../../../../syncwave-web/README.md)
