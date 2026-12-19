# openim-im-parity Phase 4：跨服务最新资料/接收设置读取与无副本边界（任务 4.8）

日期：2026-12-18（Asia/Shanghai；命令日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.8。状态：**任务 4.8 内部读取接口与服务侧无副本边界实现及真实依赖自测完成**；无新增迁移，本地开发库仍为迁移 1/2/3；live Identity、Realtime、Collaboration 与 NATS 均未重启或切换；不是最终独立验收声明。

关联：[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[openim-identity spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-identity/spec.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md) §3.6/§3.7、[Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md) §4.7、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。前序证据：[4.1](../20261218-identity-contract/REPORT.md)、[4.2](../20261218-identity-migration/REPORT.md)、[4.3](../20261218-identity-sessions/REPORT.md)、[4.4](../20261218-identity-profile/REPORT.md)、[4.5](../20261218-identity-settings/REPORT.md)、[4.6](../20261218-identity-notification-accounts/REPORT.md)、[4.7](../20261218-identity-presence/REPORT.md)。

## 1. 本轮变更

### 1.1 范围与数据边界

- 任务 4.8 不新增迁移、不修改数据库结构、不改写 0001–0003；Identity 库仍为迁移 1/2/3。在线/资料/接收设置的权威仍归既有 owner：用户在 Identity `users`，在线状态在 Realtime Redis 租约，联系人/群/消息在 Collaboration。
- **新增内部接口**：`POST /internal/v1/users/receive-settings`，仅在 Identity 内部路由、由既有 service-auth 中间件保护：
  - 只允许 `ServiceCaller::Realtime`；Collaboration/Files 返回 `403 service_not_allowed`，普通 access token 或无 token 返回 `401 unauthorized`。
  - 请求精确 `{"user_ids":[...]}`（`deny_unknown_fields`）；唯一、1..1000 个 SnowflakeId。空、重复、超过 1000 返回 `400 invalid_request`。
  - 查询 Identity 自有 `users` 表，按输入顺序返回 `{"users":[{"user_id":...,"global_recv_msg_opt":...}]}`；任一目标不存在时整次 `404 user_not_found`，不返回任何部分设置；响应只含 `user_id` 与 `global_recv_msg_opt`。
  - 每次读取直接查询真实 PostgreSQL，不缓存 UserInfo 或接收设置；数据库错误映射内部错误，不返回伪造默认值。
- **既有公开资料内部读取**：`POST /internal/v1/users/batch` 继续只对 Collaboration/Realtime caller 提供，保持 ≤100、输入顺序、缺失省略和既有去重语义，返回完整最新 `UserInfo`（含 `display_name`/`avatar_url`/`bio`/`ex`/`global_recv_msg_opt`/`app_manager_level`）；4.8 未改变其输入/去重语义。Realtime caller 现在具备读取完整公开资料和 `receive-settings` 的作用域；Notifications caller/token 按契约仍留待任务 9.x。
- **无副本原则**：其他服务不保存 Identity 用户资料的可写副本，不直接读写 Identity 库；本轮未修改 Collaboration/Realtime 的表、响应或消息存储中的用户资料。当前联系人/群成员/消息展示代码只存稳定用户 ID，并通过 Identity 受权公开资料查询解析（例如 Web `useProfile`/`useProfiles` 调用 `GET /v1/users/{user_id}`）；本轮审计确认 Collaboration 库不存在用户资料 profile 副本列，Realtime 无 PostgreSQL 配置，两服务 runtime 角色无对方数据库 CONNECT 权限。

### 1.2 测试与文档

- Identity 新增真实集成测试 `internal_profile_and_receive_settings_reads_are_fresh_and_scoped`（`auth_integration` **27/27**）：
- 注册/登录真实用户，经 `PATCH /v1/users/me` 更新 `display_name`/`bio`/`avatar_url`/`ex`，经 `PUT /v1/users/{id}/global-recv-opt` 将 A 设为 2、B 设为 1，并验证非法 3 被拒绝，再以 Collaboration 与 Realtime service token 调用内部 `users/batch`，验证最新值、输入顺序和完整 UserInfo；以 Realtime token 调用 `receive-settings` 验证输入顺序与 `global_recv_msg_opt`，并断言响应只有两个字段、没有资料字段。
  - 验证公开 `POST /v1/users/batch` 与 `GET /v1/users/{id}`（客户端实际展示读取路径）在资料更新后返回新值；验证一次包含非法 `avatar_url` 的非原子 PATCH 和一次非法 `global_recv_msg_opt=3` PUT 被拒绝后，内部 batch 与 `receive-settings` 仍返回原值。
  - 验证空数组、重复 ID、未知字段、1001 个 ID 均为 400；任意缺失目标（单独或与存在目标混合）整次 404 且无 `users` 部分体；Realtime caller 成功，Collaboration/Files caller 403 service_not_allowed，普通 access token/无 token 401。
- 新增库交叉审计脚本 `check-cross-service-profile-audit.sh`；测试后另以 `check-live-db-state.sh`、`check-live-health.sh` 采集真实库/容器状态。
- 更新 Identity 契约 §3.7（内部 caller/请求响应/4.8 实现约束）、Identity/根 README、程序计划 §3.11、OpenSpec design/tasks 与证据索引。

## 2. 环境与测试方法

- WSL Ubuntu-22.04 + Docker；固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；真实 PostgreSQL 17、真实 Redis、真实 Identity/Realtime 测试环境。Identity 集成测试通过 `build_router_with_generator` 装配真实 Axum router、真实 PostgreSQL 池与 Redis 依赖（与部署入口相同路由/业务/校验代码），测试进程内发送真实 HTTP 请求；不使用 mock/内存替身。
- 测试环境使用忽略的 `.env`、`identity.local.env`、`identity.migrate.local.env`、`p1-tests.local.env`；不把密码、token 或 DSN 写入证据。`run-target-cargo.sh` 复用既有真实环境；Realtime 回归使用独立复制到本证据目录的 `run-realtime-integration.sh`（其 `/tmp/nats-server` 挂载来自 live NATS 二进制的私有真实 nats-server）。
- 跨库审计在 live PostgreSQL 容器上以 fixture admin 只读查询 `information_schema` / `has_database_privilege`，不修改业务数据；Realtime 无 PostgreSQL 配置的检查只读取 `realtime.local.env` 键名，不输出值。
- 真实 Identity 测试后按既有 `oracle_cleanup` 路径删除测试用户及其 sessions/devices/commands/configs/credentials；本轮未新增其他数据库 fixture，也未运行会留下 Push/群聊 fixture 的 Realtime Push E2E。

## 3. 验证结果

| 验证 | 命令/结果 | 原始日志 |
|---|---|---|
| Identity 真实 PostgreSQL/Redis 集成（新增 4.8 测试） | `cargo test -p syncwave-identity --features integration --test auth_integration --locked -- --test-threads=1`，**27 passed / 0 failed**，退出码 0（211.61s） | [cargo-test-identity-auth-integration.log](logs/cargo-test-identity-auth-integration.log) |
| Identity 库单测 | `cargo test -p syncwave-identity --lib --locked`，**17 passed / 0 failed** | [cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log) |
| Identity schema 回归 | `cargo test -p syncwave-identity --features integration --test schema_contract --locked -- --test-threads=1`，**1 passed** | [cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log) |
| Identity 迁移回归 | `cargo test -p syncwave-identity --features integration --test migration_contract --locked -- --test-threads=1`，**3 passed** | [cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log) |
| Realtime 回归 | `cargo test -p syncwave-realtime --lib --locked`，**79 passed**；presence E2E **1 passed / 0 failed**（24.66s） | [cargo-test-realtime-lib.log](logs/cargo-test-realtime-lib.log)、[cargo-test-presence-gateway-e2e-regression.log](logs/cargo-test-presence-gateway-e2e-regression.log) |
| 格式 | `cargo fmt --all -- --check`，退出码 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Clippy | `cargo clippy -p syncwave-identity --features integration --all-targets --locked -- -D warnings`，退出码 0 | [cargo-clippy-identity.log](logs/cargo-clippy-identity.log) |
| Workspace 检查 | `cargo check --workspace --locked`，退出码 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| 跨服务资料/数据库审计 | Collaboration 用户资料副本列 **0**；Collaboration runtime→Identity 库 CONNECT **false**；Identity runtime→Collaboration 库 CONNECT **false**；Realtime PostgreSQL env **0**；Identity 用户资料列为 `users.display_name`/`users.avatar_url` 共 2 列 | [cross-service-profile-audit.log](logs/cross-service-profile-audit.log) |
| 展示读取路径源码审计 | Web 联系人/群成员/消息组件使用 `useProfile`/`useProfiles` → `getUser` → Identity `/v1/users/{user_id}`；Electron chat policy 将该路径路由到 identity；Collaboration 源码无 `display_name`/`avatar_url`/`nickname`/`face_url` 用户资料副本字面量 | [display-read-path-audit.log](logs/display-read-path-audit.log) |
| 测试后数据库/残留 | `live_users=4728`、`live_user_credentials=4728`、`live_sessions=5004`、`live_devices=5004`、`manager_level_nonzero=0`、`user_commands=user_client_configs=0`；`leftover_task48_test_users=0`、`leftover_task47_test_users=0`、`leftover_presence_test_devices=0`、`leftover_known_test_users_excluding_historical_ccb=0`、`historical_ccb_test_users=12`；Round 22 Push E2E 残留 `round22_push_e2e_users=6`、`round22_push_e2e_rooms=2`；临时库 0 | [live-db-state.log](logs/live-db-state.log) |
| live 状态 | Identity `/health/ready` HTTP 200；Identity 启动时间仍 `2026-12-17T16:26:43Z`、running；NATS 启动时间仍 `2026-12-17T13:45:19Z`、未重启/未 reload | [live-health-after-task.log](logs/live-health-after-task.log) |
| OpenSpec strict（当前 change） | 详见 [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) | 同左 |
| OpenSpec strict（受影响旧 change） | 详见 [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) | 同左 |
| OpenSpec 进度 | 详见 [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) | 同左 |
| 相对链接/工作树/manifest | [links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 同左 |

OpenSpec 进度结果：任务 4.8 完成后 **26/126**（remaining 100），`task_id=32 done=true`。

## 4. 用例映射

### 4.1 IDN-CONV 用例

| 用例 | 本轮真实结果 | 边界 |
|---|---|---|
| IDN-CONV-01 | 真实 PostgreSQL/Redis 中更新用户的资料与全局接收设置后，Realtime 与 Collaboration caller 的 `/internal/v1/users/batch` 立刻返回新 `display_name`/`avatar_url`/`bio`/`ex`/`global_recv_msg_opt`；Realtime caller 的 `/internal/v1/users/receive-settings` 按输入顺序返回新设置；公开 `/v1/users/batch` 与 `/v1/users/{id}`（Web 联系人/群成员/消息展示使用的公开资料读取路径）返回相同新值；库审计证明其他服务没有用户资料副本，runtime 无跨库 CONNECT，Realtime 无 PostgreSQL 配置。 | 资料/设置 API 与读取路径已验证；**联系人/群成员/消息展示的 Electron 渲染、缓存刷新与断线重读窗口**仍由 4.9/11.x 的 UI/同步任务覆盖，本轮不声称真实 Electron UI 验证通过。 |
| IDN-CONV-02 | 非法 `avatar_url` 类型的 PATCH 与非法 `global_recv_msg_opt=3` 的 PUT 均被真实请求拒绝；拒绝后内部 batch 与 `receive-settings` 仍返回更新前值，没有半更新/混合字段暴露。4.4/4.5 的字段/事务原子拒绝证据继续有效。 | 数据库连接失败/事务中途故障的实际故障注入未在本轮执行；由 4.10/12.3 的故障验收补充，不能用本轮的输入拒绝替代。 |
| IDN-CONV-04 | 通知账号资料/等级、发送者资格由 4.6 真实测试覆盖；本轮验证 Realtime service token 读取的 `receive-settings` 与 Identity 当前权威值一致，非法输入与缺失目标 fail-closed（错误而非默认 0）。 | Realtime/Notifications 的实际业务发送/离线推送消费、Notifications 独立 service token 与真实发送资格负向仍由 8.3/9.x 覆盖；Notifications 服务尚不存在。 |

### 4.2 其他相关覆盖

- **内部 caller 作用域**：现有 Collaboration/Realtime `users/batch` 继续通过；4.8 新增的 `receive-settings` 只允许 Realtime，未扩大到 Collaboration/Files/普通用户；未知 caller/token 失败时关闭。Notifications 尚不发放 scope，以免提前扩大权限。
- **无直接跨库**：`collaboration_profile_copy_columns=0` 不是仅凭代码命名推断，而是对 live Collaboration `information_schema` 的只读查询；`has_database_privilege(...,'CONNECT')` 为 false，Realtime 本地 env 无 `SYNCWAVE_POSTGRES_URL`。这证明本任务所涉及的读取路径不使用跨服务数据库访问或可写资料副本。
- **回归**：Realtime presence E2E 重新运行通过，证明 Identity `/internal/v1/users/batch` 的 Realtime caller 资料/存在性路径没有回归；Realtime lib 79/79 与 workspace check 通过。
- **性能/故障**：未执行 `receive-settings`/`users/batch` 的 1/5/10 并发 1000 样本性能档，也未发送跨服务网络故障/Redis/PostgreSQL 停机注入；这些按 Identity 验收计划由 4.10/12.3/12.4 承担。本轮真实集成测试正常完成且无错误响应伪成功。

## 5. 未完成/边界

- **live 未切换**：live Identity 仍为旧二进制（不含 `receive-settings` 与 4.7/4.8 最新能力），live Realtime/Collaboration/NATS 未重启或切换；新增内部接口与扩展 caller 作用域尚未在 live 对外提供。后续 cutover 窗口需与 Identity/Realtime 配置和版本一起验证。
- **Notifications 服务/ caller**：任务 9.x 才建立 Notifications 身份与 token；本轮未增加 `SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN`，也未实现 Notifications 发送消费。Realtime 当前代码只将 `users/batch` 用于在线目标存在性，尚未在 Push/离线意图中消费 `global_recv_msg_opt` 或公开资料；相关消费者由 8.3/9.x 完成。
- **用户界面**：`syncwave-web` 当前通过 `useProfile`/`useProfiles` 调 Identity 公开资料查询，联系人/群成员/消息显示没有持久资料副本；但真实 Electron 渲染、TanStack Query 缓存刷新/重连窗口、无障碍和截屏验证仍是任务 11.x/12.x 范围，本轮未执行。
- **故障注入**：未做真实 PostgreSQL/Redis 停机、跨服务网络隔离或事务中途失败；4.10/12.3 需补充跨服务 fail-closed（特别是 `receive-settings` 读取失败不得当作 0）。
- **性能**：未做 1/5/10 并发档和 P50/P95/P99/吞吐采样；IDN-PERF-01 仍由 4.10/12.4。
- 无新迁移、无备份/恢复窗口、无新 SQL seed、无 UI 改动、无提交/推送/归档/生产部署；未改写 4.1–4.7 冻结证据与 manifest。任务 3.9 的 64 KiB 内容 + JSON 转义超过 256 KiB NATS 流上限仍 **blocked**，未在本轮修复或宣称通过。
- 历史数据：12 个 2026-12-16/17 `ccb` 测试前缀用户未触碰；Round 22 运行既有 Push E2E 留下的 6 个用户/2 个群聊仍单列保留，不与任务 4.8 测试混淆。

## 6. 结论

任务 4.8 已完成 Identity 侧其他服务资料/接收设置的内部读取接口与服务侧无副本约束：新增仅 Realtime 可用的 `users/receive-settings`，`users/batch` 的完整公开资料读取路径通过真实 PostgreSQL/Redis 测试验证，且资料/设置更新后的内部与公开读取均反映新值；无效更新不产生内部可见半写，跨库/资料副本审计通过。真实 Identity 集成 27/27、Identity lib 17/17、schema/migration 回归、Realtime lib 79/79 与 presence E2E 1/1、fmt/Clippy/workspace check 均通过。live 服务尚未切换；实际 Notifications/Push 消费、Electron 展示刷新、故障注入与性能验证按验收计划继续。

## 7. 证据文件

- 运行/检查脚本：[run-target-cargo.sh](logs/run-target-cargo.sh)、[run-logged-cargo.sh](logs/run-logged-cargo.sh)、[run-realtime-integration.sh](logs/run-realtime-integration.sh)、[run-realtime-logged.sh](logs/run-realtime-logged.sh)、[check-live-db-state.sh](logs/check-live-db-state.sh)、[check-live-health.sh](logs/check-live-health.sh)、[check-cross-service-profile-audit.sh](logs/check-cross-service-profile-audit.sh)、[check-display-read-path.sh](logs/check-display-read-path.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)。
- 测试/静态检查：[cargo-test-identity-auth-integration.log](logs/cargo-test-identity-auth-integration.log)、[cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log)、[cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log)、[cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log)、[cargo-test-realtime-lib.log](logs/cargo-test-realtime-lib.log)、[cargo-test-presence-gateway-e2e-regression.log](logs/cargo-test-presence-gateway-e2e-regression.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-identity.log](logs/cargo-clippy-identity.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)。
- 数据库/审计/运行状态：[live-db-state.log](logs/live-db-state.log)、[cross-service-profile-audit.log](logs/cross-service-profile-audit.log)、[display-read-path-audit.log](logs/display-read-path-audit.log)、[live-health-after-task.log](logs/live-health-after-task.log)。
- OpenSpec/环境：[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[links-check.log](logs/links-check.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
