# openim-im-parity Phase 4：Identity 系统通知账号、管理等级与发送者资格（任务 4.6）

日期：2026-12-18（Asia/Shanghai；命令日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.6。状态：**任务 4.6 的实现与真实 PostgreSQL/Redis 集成自测完成**；未新增迁移，本地开发库仍为迁移版本 1/2/3；live Identity 未重启或切换；不是最终独立验收声明。

关联：[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[openim-identity spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-identity/spec.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md) §3.5/§3.7、[Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md) §4.6、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[任务 4.1 证据](../20261218-identity-contract/REPORT.md)、[任务 4.2 证据](../20261218-identity-migration/REPORT.md)、[任务 4.3 证据](../20261218-identity-sessions/REPORT.md)、[任务 4.4 证据](../20261218-identity-profile/REPORT.md)、[任务 4.5 证据](../20261218-identity-settings/REPORT.md)。

## 1. 本轮变更

### 1.1 数据范围与受控初始化

- 任务 4.6 只使用既有 0003 的 `users.app_manager_level` 与真实 `users` 行；**本轮不新增迁移、不执行 DDL、不改写 0001/0002/0003**，没有新的备份/恢复窗口。本地开发库当前迁移版本为 1/2/3，live Identity 仍运行旧二进制，未重启或切换。
- 受控初始化路径为既有环境 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` allowlist（平台管理员身份）加仅平台管理员可用的管理 API（通知账号创建与 `PUT /v1/admin/users/{user_id}/app-manager-level`）；本轮未新增独立 SQL 种子脚本。迁移与注册只产生默认等级 0，不把既有/普通用户自动提升为 2/3/4；任务 4.1 验收计划 IDN-NOTIFY-04 明确允许“受管 API”作为初始化路径。
- 测试后真实业务库：`users=4722`、`user_credentials=4722`、`sessions=devices=4992`、`app_manager_level` 全部为 0（等级 1/2/3/4 均为 0）、等级 3/4 用户的凭据或活跃会话为 0、`user_commands=user_client_configs=0`、任务 4.6 测试用户/通知账号残留 0、自本轮开始新增用户为 0；12 个 2026-12-16/17 已存在的 `ccb` 测试前缀用户保持未触碰（见 §5）。

### 1.2 实现范围

- **系统通知账号创建**：`POST /v1/admin/notification-accounts`，仅 allowlist 平台管理员。body 精确包含 `display_name`（1..60 Unicode 字符）、可选 `bio`（≤280 字符）、可选 `avatar_url`（字符串 ≤512 字符或 `null`）、可选 `ex`（≤4096 UTF-8 字节）、`app_manager_level`（仅 3 或 4）；拒绝 `id`/`username`/`password`/`user_credentials`/未知字段、重复 JSON key、非字符串/null 误用等。服务端生成 Snowflake ID 与合成唯一用户名 `notify_<24 hex>`，只插入真实 `users` 行，不插入 `user_credentials`、device 或 session；成功 `201` 返回完整 UserInfo。后续资料通过既有管理员 `PATCH /v1/users/{user_id}` 更新；等级仍只能走专门接口。
- **通知账号查询**：`GET /v1/admin/notification-accounts`（仅平台管理员）支持 `user_id` 精确、`display_name_prefix`（1..60 字符、大小写不敏感、LIKE 元字符转义）、`app_manager_level`（仅 3/4）、`limit`（1..100，默认 50，按 `id ASC`）、`cursor`；只返回等级 ≥3 且不在平台管理员 allowlist 的用户，响应 `{"total","accounts","next_cursor"}`；游标为 HMAC-SHA256 签名，使用独立域并绑定调用者与完整过滤条件（含 allowlist 集合）。`GET /v1/admin/notification-accounts/{user_id}` 仅允许平台管理员，等级 ≥2 返回 UserInfo，不存在或等级 <2 返回 `404 notification_account_not_found`。
- **管理等级**：`PUT /v1/admin/users/{user_id}/app-manager-level`，仅平台管理员；body 精确 `{"app_manager_level":0..4}`，返回更新后的 UserInfo；目标不存在 `404 user_not_found`。写 3/4 时在事务内锁目标 `users` 行并检查 `user_credentials` 与活跃会话（`revoked_at IS NULL AND refresh_expires_at > now()`）；任一存在返回 `409 interactive_state_present`，不修改等级；降级到 0/1/2 允许且不创建凭据。普通用户自升或改他人等级一律拒绝。
- **内部发送者资格**：`POST /internal/v1/users/notification-senders/verify`，仅 Collaboration service token 可调用；body `user_ids` 唯一且 1..100；按输入顺序返回 `{"results":[{"user_id","eligible","app_manager_level"}]}`，`eligible` 为当前等级 ≥2；任一 ID 不存在或读取失败不返回部分结果，缺失目标整次 `404 user_not_found`。无 token/普通 access token `401`；Realtime/Files service token `403 service_not_allowed`。
- **登录与权限边界**：登录流程修正为等级 3/4 或缺少交互凭据时统一 `401 invalid_credentials`，并使用 dummy Argon2 校验；不会创建 device/session（原实现把缺失凭据映射为内部错误）。普通用户仍只能在本人路径维护自己的资料/设置；平台管理员判断继续使用 allowlist，与 `app_manager_level` 独立；所有新端点拒绝未知查询参数。
- **实现文件**：[store.rs](../../../../../../syncwave-rust/services/identity/src/store.rs) 增加通知账号输入、插入、过滤查询/分页、管理等级事务判断和发送者等级查询；[http.rs](../../../../../../syncwave-rust/services/identity/src/http.rs) 增加路由、请求/响应结构、账号搜索 HMAC 游标、通知账号处理器、等级更新处理器、内部验证处理器及登录修正；[error.rs](../../../../../../syncwave-rust/services/identity/src/error.rs) 增加 `interactive_state_present` 与 `notification_account_not_found`。未新增/修改 Cargo 依赖。
- **测试**：[auth_integration.rs](../../../../../../syncwave-rust/services/identity/tests/auth_integration.rs) 新增 4 个真实 PostgreSQL/Redis 用例，测试总数 21→25：
  - `notification_account_creation_permissions_and_login_are_real`
  - `notification_account_search_get_filters_and_pagination_are_real`
  - `app_manager_level_updates_guard_interactive_state_are_real`
  - `internal_notification_sender_verification_is_real`
- **文档**：[Identity README](../../../../../../syncwave-rust/services/identity/README.md)、[syncwave-rust README](../../../../../../syncwave-rust/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md) 状态行、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.6 勾选、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。
- 未提交、推送、归档、切换分支或生产部署；未重启/切换 live 容器、NATS、Redis；未修改任务 4.1-4.5 的证据目录与 manifest。

## 2. 环境与测试方法

- WSL Ubuntu-22.04 + Docker；固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；网络 `syncwave-s1-20261215_default`；真实 PostgreSQL 17 容器 `syncwave-s1-20261215-postgres-1`、真实 Identity 业务 Redis、真实运行时数据库 `syncwave_identity`。
- Cargo 命令通过 [run-target-cargo.sh](logs/run-target-cargo.sh) 挂载 `/workspace` 及 cargo/rustup/target 卷运行，读取 `.env`、`identity.local.env`、`identity.migrate.local.env`、`p1-tests.local.env` 的键；秘密值不输出或写入日志。
- 4 个新用例通过同一 Identity Axum router、真实 `Config`/`Dependencies::start` 和真实 PostgreSQL/Redis 运行（tower `oneshot` 发送真实 HTTP 请求）；没有 mock 数据库/Redis、内存替身或固定成功。该测试不是在 live 监听端口上发出的 TCP HTTP，也不是最终 CLI/E2E。
- 测试创建方式：以真实 HTTP 在管理员 allowlist 下创建通知账号；为搜索分页通过真实 HTTP 创建 55 个通知账号；为 allowlist 排除通过真实 runtime 角色插入 1 个等级 3 的辅助通知账号 fixture；为活跃会话冲突通过真实 PG 插入 `devices` 与 `sessions` 夹具（32 字节密钥哈希、未来 refresh 期限）；全部测试用户/辅助记录在结束时按 ID 清理。
- 管理员 allowlist 通过测试专用组装入口注入真实注册用户 ID；service token 来自现有三个测试环境密钥，不打印值；内部端点普通 access token 与错误 scope 的负向调用由真实服务 token 鉴权逻辑验证。

## 3. 验证结果

| 验证 | 命令/结果 | 原始日志 |
|---|---|---|
| Identity 真实 PostgreSQL/Redis 集成（核心） | `cargo test -p syncwave-identity --features integration --test auth_integration --locked -- --test-threads=1`，**25 passed / 0 failed / 0 ignored**，退出码 0（200.02s） | [cargo-test-auth-integration.log](logs/cargo-test-auth-integration.log) |
| Identity 库单测 | `cargo test -p syncwave-identity --lib --locked`，**15 passed / 0 failed**（3.89s） | [cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log) |
| Schema 回归 | `cargo test -p syncwave-identity --features integration --test schema_contract --locked -- --test-threads=1`，**1 passed / 0 failed** | [cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log) |
| 0003 迁移回归（隔离临时库） | `cargo test -p syncwave-identity --features integration --test migration_contract --locked -- --test-threads=1`，**3 passed / 0 failed** | [cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log) |
| 格式 | `cargo fmt --all -- --check`，退出码 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Clippy | `cargo clippy -p syncwave-identity --features integration --all-targets --locked -- -D warnings`，退出码 0 | [cargo-clippy-identity.log](logs/cargo-clippy-identity.log) |
| 迁移/服务状态 | 迁移版本 1/2/3；live Identity 启动时间仍为 `2026-12-17T16:26:43Z`、running=true、`/health/ready` 200；本轮未重启/切换 | [live-health-after-task.log](logs/live-health-after-task.log) |
| 测试后数据库与残留 | `users=4722`、本轮新增用户 0、`user_credentials=4722`、`sessions=devices=4992`；等级 0=4722、1/2/3/4=0；等级 3/4 凭据/活跃会话=0；`user_commands=user_client_configs=0`；任务 4.6 残留 0、通知账号残留 0、已知测试前缀（除 12 个历史 `ccb`）残留 0、临时库 0 | [live-db-state.log](logs/live-db-state.log) |
| OpenSpec strict（当前 change） | 退出码 0，`Change 'openim-im-parity' is valid` | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) |
| OpenSpec strict（受影响旧 change） | 退出码 0，`Change 'im-openim-message-pipeline' is valid` | [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 进度 | 退出码 0；`progress=24/126`、`remaining=102`、任务 4.6 `task_id=30 done=true` | [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) |
| 相对链接 | 退出码 0，`all_relative_links_exist=true`（计数见日志） | [links-check.log](logs/links-check.log) |
| 工作树/证据 manifest | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 同左 |

## 4. 用例映射与断言

### 4.1 IDN-NOTIFY 用例

| 用例 | 本轮真实断言 | 状态 |
|---|---|---|
| IDN-NOTIFY-01 | 普通用户/未认证者/service token 调用通知账号创建、搜索、按 ID 查询、等级变更均 401/403；普通用户对通知账号的管理员资料 PATCH 也 403 且无变更；普通用户通过 `/v1/users/me` PATCH 无法写 `app_manager_level`；等级 2 的非 allowlist 用户仍不能访问管理员接口 | 自测通过 |
| IDN-NOTIFY-02 | 平台管理员真实创建等级 3/4 通知账号（服务端 Snowflake ID/唯一 `notify_` 用户名），`users` 行存在且 `user_credentials`/device/session 均为 0；不可登录（401 且无 session/device）；管理员 PATCH 资料后在查询中返回新值；搜索只含等级 ≥3、排除 allowlist，支持 `user_id`/前缀大小写不敏感/等级 3/4/limit/cursor/total/next_cursor/id 排序，非法 query/cursor 400；按 ID 查询等级 ≥2 可见、等级 0/不存在 404；全部创建字段/长度/重复 JSON/未知字段负向不产生用户 | 自测通过 |
| IDN-NOTIFY-03 | 内部发送者资格真实调用：Collaboration service token 返回按输入顺序的结果，等级 0/1 不合格、2/3/4 合格并返回当前等级；等级变更后下一次读取立即反映；任一目标不存在整次 404；空/重复/超量/非法 ID/未知字段 400；Realtime/Files caller 403、普通 access token/无认证 401 | 已自测资格与权限；真实业务通知发送/身份冒用的消息路径留待 8.3 |
| IDN-NOTIFY-04 | 受控路径为 allowlist 环境配置 + 管理员专用等级/通知账号 API（无自动迁移提升）；等级 0/1/2/3/4 写入成功，5/-1/字符串/null/缺失/未知字段 400；带交互凭据的普通用户升 3/4 409，注销全部会话后仍因凭据 409，无凭据但插入活跃会话的通知账号升 3/4 409，撤销该会话后降级/恢复边界正确；降级后通知账号搜索/get 按等级排除且资格为 false；3/4 或无凭据登录继续 401 且不建 session/device；普通用户自升 403 | 自测通过；受控种子脚本未新增，使用受管 API 初始化路径 |

### 4.2 其他相关覆盖

- **IDN-MIG-03（相关部分）**：0003 迁移测试在当前工作树复跑 3/3，既有迁移不自动提升普通用户；平台管理员 allowlist 由环境配置、等级由受管 API 初始化；测试后真实库等级 1/2/3/4 均为 0，通知账号全部无凭据且清理后无残留。未新增独立种子脚本，按 4.1 验收计划允许的“受管 API”路径验收。
- **IDN-SEC-01/03（本任务相关部分）**：创建/等级/查询的管理员路径、普通用户不能自升、service token 与应用层权限分离、未认证、未知字段、重复字段、非法长度/等级、非法 query/cursor、错误 Content-Type/非法 JSON 均覆盖或由既有回归覆盖；响应无密码/凭据/token 字段，生成通知账号凭据表为 0。
- **IDN-CONV-04**：内部发送者资格审查直接读取当前 `users.app_manager_level`，动态变更后立即生效，不缓存；真实 Notifications 离线消费与实际供应商发送仍属 9.x，业务通知发送路径属 8.3。
- **性能/并发**：本任务完成 55 个通知账号真实创建、分页和等级状态转换正确性；未执行 1/5/10 并发档或 P50/P95/P99 采样，管理写入性能预算由 4.10/12.4 补证。

## 5. 修复与清理记录

- 开发过程中 Clippy 检出 `insert_notification_account` 参数过多（8/7）；已改为 `NewNotificationAccount` 输入结构（7 字段）后再编译，最终 Clippy 通过；未改变 API 行为。
- 登录缺陷修复：原实现对“用户存在但无 `user_credentials`”返回内部错误；现对等级 3/4 和无凭据账号统一执行 dummy Argon2 后返回 `401 invalid_credentials`，且不创建 device/session；针对等级 3/4 账号、等级 2 无凭据账号分别验证，Session 数不增加。
- 最终 25/25 测试通过，无跳过；测试后任务 4.6 测试用户、通知账号、会话/设备夹具均无残留；本轮登记中的 12 个历史 `ccb` 前缀用户测试前已存在，本轮未创建、未删除、未用于测试。
- 未修改任务 4.1-4.5 的证据和 manifest；无新迁移。 

## 6. 边界与后续

- **运行期**：任务 4.6 通过真实依赖的进程内 Axum 路由自测；live Identity 仍是旧二进制，未重启/切换，因此尚未在 live 监听端口执行真实 TCP HTTP/CLI 或最终 Electron E2E。最终运行期验证由 4.10/12.4/12.10 承接。
- **业务通知**：本任务只验证 Identity 的真实账号事实与内部资格；真实业务通知发送、冒用身份负向、消息/NATS/推送副作用由 8.3 承接，Notifications 服务与独立 token/caller scope 由 9.x 承接。
- **受控初始化与种子**：平台管理员身份来自环境 allowlist，等级与通知账号通过管理员 API 初始化；没有额外 SQL seed script。若最终运维要求独立可重放种子命令，应在 12.9 或新的受控运维任务中冻结，不在本轮私自增加未冻结接口。
- **UI**：通知账号创建/等级管理不加入渲染层 allowlist，仍由平台管理员通过受权 HTTP/CLI 执行；端用户通知偏好/设置 UI 与在线状态 UI 属后续 11.11/11.12/11.15。
- **故障与性能**：数据库/服务故障注入、1/5/10 并发管理写入和 P50/P95/P99 基线未在本任务执行，按 4.10/12.3/12.4 验收。
- **历史数据**：12 个 2026-12-16/17 已存在的 `ccb` 测试前缀用户仍保留，本轮未触碰；本轮未新增同前缀残留。
- 任务 3.9 的 64 KiB 内容 + JSON 转义超过 256 KiB NATS 流上限仍保持 **blocked**，本轮未修改；不提交、推送、归档、部署或切换 live 服务。

## 7. 结论

任务 4.6 已实现系统通知账号真实 `users` 记录、受权创建/搜索/按 ID 查询、管理等级 0..4 及凭据/活跃会话冲突保护、内部发送者资格验证与登录拒绝修复；在真实 PostgreSQL/Redis 上 `auth_integration` 25/25、库单测 15/15、schema/migration 回归与 fmt/clippy 通过。测试后真实库无通知账号、等级提升或任务夹具残留，live Identity 未重启且健康。真实业务通知发送、故障注入、性能、UI 与最终独立验收仍按后续任务执行。

## 8. 证据文件

- 运行/检查脚本：[run-target-cargo.sh](logs/run-target-cargo.sh)、[run-logged-cargo.sh](logs/run-logged-cargo.sh)、[check-live-db-state.sh](logs/check-live-db-state.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)。
- 测试/静态检查：[cargo-test-auth-integration.log](logs/cargo-test-auth-integration.log)、[cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log)、[cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log)、[cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-identity.log](logs/cargo-clippy-identity.log)。
- 数据库/运行状态：[live-db-state.log](logs/live-db-state.log)、[live-health-after-task.log](logs/live-health-after-task.log)。
- OpenSpec/环境：[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[links-check.log](logs/links-check.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
