# openim-im-parity Phase 4：Identity 公开资料、检索与受控更新（任务 4.4）

日期：2026-12-18（Asia/Shanghai；命令日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.4。状态：**任务 4.4 的实现、受控 0003 迁移、真实 PostgreSQL/Redis 集成自测与文档更新完成**；本地开发库已应用到迁移版本 1/2/3，live Identity 未重启或切换；不是最终独立验收声明。

关联：[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[openim-identity spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-identity/spec.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md)、[Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[任务 4.1 证据](../20261218-identity-contract/REPORT.md)、[任务 4.2 证据](../20261218-identity-migration/REPORT.md)、[任务 4.3 证据](../20261218-identity-sessions/REPORT.md)。

## 1. 本轮变更

### 1.1 受控应用 Identity 0003

- 在迁移前为 `syncwave_identity` 生成逻辑备份：`pg_dump -Fc` 退出码 0，备份文件 `1,246,749` 字节，SHA-256 `a0b43c2664eccf9780a31d36b1f7e1b164a87042bac1f3da95424fb4d5608dde`，位于 WSL `/root/syncwave-backups/20261218-identity-0003-pre/syncwave_identity.dump`（目录 700、文件 600）。完整数据备份保留在该受限目录，不进仓库；本证据只记录大小、哈希和验证结果。
- 将备份恢复到临时库 `syncwave_identity_pre0003_1797544926`，`createdb`/`pg_restore --no-owner --no-privileges` 均退出码 0；临时库与源库的迁移版本（1,2）、全部 public 表行数（`devices=5014`、`sessions=5014`、`user_credentials=4733`、`users=4733`、`_sqlx_migrations=2`）、索引数（9）和列数（37）完全一致，源库计数在恢复后未变化；临时库随后删除。
- 使用 `cargo run --locked -p syncwave-identity --bin identity-migrate`（独立 migrator URL，退出码 0）应用 [0003_openim_identity_settings.sql](../../../../../../syncwave-rust/services/identity/migrations/0003_openim_identity_settings.sql)；当前迁移版本 `1,2,3`。迁移前后 `users/devices/sessions/user_credentials` 的旧列行摘要完全一致，存量用户没有被重写或提升等级；迁移时有 `users=4733`、`devices=5014`、`sessions=5014`、`user_credentials=4733`，新表 `user_commands`/`user_client_configs` 为空，4,733 个存量用户的 `app_manager_level=0`、`global_recv_msg_opt=0`、`ex=''`。public 列数 37→52、索引数 9→13，新增表 2、新增用户列 3、外键 0。
- **live 服务未重启、未切换二进制**：迁移后 `syncwave-s1-identity-app` 的启动时间仍为 `2026-12-17T16:26:43Z`，运行中，`/health/ready` 返回 200（旧 Identity 二进制继续读取 0001/0002 兼容列）。
- 测试夹具清理审计发现既有 `internal_session_status_requires_realtime_caller_and_reflects_revocation` 测试没有清理其专用 `sts` 用户；修复测试结束清理，并扩展 `oracle_cleanup`/`oracle_cleanup_many` 覆盖 0003 新表。清理 14 个可审计的 `^sts[0-9a-f]{18}$` 测试用户（11 个历史遗留 + 本轮迁移后产生的 3 个）及其 28 条 sessions、28 条 devices、14 条 credentials（新表无行）；最终 `users=4722`、`devices=4992`、`sessions=4992`，且所有 auth 测试前缀扫描残留为 0。该清理只针对测试前缀用户，不触碰非测试用户。

### 1.2 Identity 代码与接口

- [Identity store](../../../../../../syncwave-rust/services/identity/src/store.rs)：`UserRow`/`USER_COLUMNS` 扩展为完整 `UserInfo`（`id`、`username`、`display_name`、`bio`、`avatar_url`、`ex`、`global_recv_msg_opt`、`app_manager_level`、`created_at`、`updated_at`）；`update_profile` 支持原子 `ex` 更新；新增 `AdminUserFilters`、`existing_user_ids` 与 `list_users_for_admin`，后者使用 `QueryBuilder` 仅追加存在的 AND 过滤条件、在 `REPEATABLE READ` 只读快照中同时计算 `total` 和 `id ASC` keyset 页，`display_name_prefix` 做大小写不敏感匹配并转义 `\`/`%`/`_` 字面量。
- [Identity HTTP](../../../../../../syncwave-rust/services/identity/src/http.rs)：
  - 现有 `GET/PATCH /v1/users/me`、`GET /v1/users/{user_id}`、`GET /v1/users/by-username/{username}` 返回完整 `UserInfo`；新增 `PATCH /v1/users/{user_id}`（本人或 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` 平台管理员；普通用户对他人稳定 403，管理员目标不存在 404）。
  - `PATCH` 精确接受 `display_name`/`bio`/`avatar_url`（`null` 清除）/`ex`，至少一个字段；`ex` 限制 0..4096 UTF-8 字节；未知字段、不可写字段（`id`/`username`/`app_manager_level`/`global_recv_msg_opt`）、非可空字段的 `null` 和非法长度均在写库前拒绝，失败不产生部分更新。`display_name`/`bio`/`avatar_url` 的值必须是字符串；`avatar_url` 是唯一允许 `null` 的字段。
  - 注册体收紧为精确字段集合，拒绝未知/不可写字段和可选字段 `null`；新用户 `ex=""`、`global_recv_msg_opt=0`、`app_manager_level=0`。
  - 新增 `POST /v1/users/batch`：任意有效会话，`user_ids` 唯一且 1..100，按输入顺序返回找到的 UserInfo，缺失 ID 省略；空、重复、超量、非法 ID、未知字段拒绝。
  - 新增平台管理员 `GET /v1/admin/users`：支持 `user_id`、`username`（规范化精确）、`display_name_prefix`（1..60 Unicode 字符、大小写不敏感）、`app_manager_level`（0..4）全部 AND、`limit` 1..100（默认 50）、`id ASC`、`total` 与 `next_cursor`；游标为 HMAC-SHA256 签名，绑定平台管理员用户与过滤条件，篡改/不匹配/非法游标返回 `400 invalid_request`；`display_name_prefix` 中的 LIKE 元字符按字面量处理。
  - 新增平台管理员 `POST /v1/admin/users/account-check`：`user_ids` 唯一且 1..100，按输入顺序返回 `{"results":[{"user_id":...,"status":"registered"|"unregistered"}]}`；空/重复/超量/非法 ID/未知字段拒绝。
  - Identity 请求体上限从 16 KiB 提升到 **64 KiB**；超限映射为安全 `413 payload_too_large`。所有新请求体沿用 `application/json` 校验与统一错误信封。
- [Identity 集成测试](../../../../../../syncwave-rust/services/identity/tests/auth_integration.rs)：新增 4 个真实 PostgreSQL/Redis 测试：
  - `profile_fields_public_views_and_public_batch_are_real`：新注册默认字段、`PATCH /me` 四字段、`avatar_url:null` 清除、本人路径 PATCH、4096 字节 `ex` 边界、`updated_at`、`GET /me`/公开 GET/by-username/`POST /users/batch` 读取一致性、批量边界与负向。
  - `profile_permissions_forbidden_fields_and_atomic_rejection_are_real`：普通用户改他人始终 403（含非法类型与不存在目标）、管理员改他人允许字段、管理员目标不存在 404、未知/不可写字段、null/类型/长度/空字段/部分更新、重复 JSON 键、错误 Content-Type、非法 JSON、注册体不可写字段拦截及数据库行不变。
  - `admin_user_search_account_check_and_access_control_are_real`：直接 PostgreSQL 插入 205 条真实用户 fixture，覆盖管理员无过滤分页、前缀过滤（含默认 50 与 limit 100、3 页集合一致）、大小写不敏感、`user_id`/`username`/`app_manager_level`/组合 AND、`%`/`_` 字面量前缀、total/next_cursor、游标篡改与过滤不匹配、非法查询、普通用户 403/未认证 401；账户检查顺序与状态、100 条边界及空/重复/超量/非法/未知字段。
  - `concurrent_profile_patches_preserve_fields_are_real`：1/5/10 并发 PATCH（tier 1 安全基线；5/10 交错更新 `display_name` 与 `bio`），断言不同字段都保留、同字段最终值为某个合法提交、内存与数据库一致、id/username/等级/全局设置不变。
- 既有测试清理：`internal_session_status...` 增加用户清理；`oracle_cleanup`/`oracle_cleanup_many` 增加 `user_commands`/`user_client_configs` 清理；请求体上限测试改为 60,000 字节允许通过传输层（随后按语义 400）与 70,000 字节 413。
- 文档与进度更新：[Identity README](../../../../../../syncwave-rust/services/identity/README.md)、[syncwave-rust README](../../../../../../syncwave-rust/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md) 状态行、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.4 勾选、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。
- 未新增迁移文件、未新增/修改 Cargo 依赖、未修改 0001/0002/0003 迁移内容；未重启或切换 live 容器、NATS、Redis；未提交、推送、归档或部署。任务 4.1-4.3 冻结证据与 manifest 不改写。

## 2. 环境与测试方法

- WSL Ubuntu-22.04 + Docker；固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；网络 `syncwave-s1-20261215_default`；真实 PostgreSQL 17 容器 `syncwave-s1-20261215-postgres-1`、真实 Identity 业务 Redis、真实 Identity 运行时数据库 `syncwave_identity`。
- Cargo 测试与迁移通过 [run-target-cargo.sh](logs/run-target-cargo.sh) 挂载 `/workspace` 及 cargo/rustup/target 卷运行，加载 `.env`、`identity.local.env`、`identity.migrate.local.env`、`p1-tests.local.env`；秘密值不写入日志或报告。
- `auth_integration` 通过同一 Identity Axum router、真实 `Config`/`Dependencies::start` 和真实 PostgreSQL/Redis 运行（tower `oneshot` 发送真实 HTTP 请求）；没有 mock 数据库/Redis、内存替身或固定成功结果。该测试不是在 live 监听端口上发出的 TCP HTTP，也不是最终 CLI/E2E；最终运行期测试由任务 4.10/12.4 执行。
- 测试用户经真实 HTTP 注册/登录创建；205 条管理员检索 fixture 使用 runtime 角色直接写入真实 `users` 表（无凭据，属于测试 fixture），测试结束后按用户 ID 清理。管理员 allowlist 通过测试专用组装入口注入真实注册用户 ID；生产配置解析由 Identity config 单测覆盖。
- 迁移/备份证据：[backup-and-restore.sh](logs/backup-and-restore.sh)、[backup-and-restore.log](logs/backup-and-restore.log)、[backup-manifest.txt](logs/backup-manifest.txt)、[pre-migration-baseline.log](logs/pre-migration-baseline.log)、[post-migration-state.log](logs/post-migration-state.log)、[migration-apply.log](logs/migration-apply.log)、[live-health-after-migration.log](logs/live-health-after-migration.log)、[live-db-state.log](logs/live-db-state.log)、[cleanup-leaked-sts-test-users.log](logs/cleanup-leaked-sts-test-users.log)。

## 3. 验证结果

| 验证 | 命令/结果 | 原始日志 |
|---|---|---|
| 0003 前备份与恢复验证 | `wsl … backup-and-restore.sh`：`pg_dump_exit=0`、`pg_restore_exit=0`、临时库 `createdb_exit=0`、`drop_restore_temp_db_exit=0`；迁移版本/计数/列数 `MATCH`，`source_counts_unchanged=yes` | [backup-and-restore.log](logs/backup-and-restore.log)、[backup-manifest.txt](logs/backup-manifest.txt) |
| 受控应用 0003 | `run-logged-cargo.sh … run --locked -p syncwave-identity --bin identity-migrate`，退出码 0；迁移版本 1,2→1,2,3 | [migration-apply.log](logs/migration-apply.log)、[post-migration-state.log](logs/post-migration-state.log) |
| 迁移前后数据/结构 | 用户/设备/会话/凭据计数未变，旧列行摘要不变；4,733 存量用户 `app_manager_level=0`、`global_recv_msg_opt=0`、`ex=''`；新表 0 行；列 37→52、索引 9→13、新表 2、新列 3 | [pre-migration-baseline.log](logs/pre-migration-baseline.log)、[post-migration-state.log](logs/post-migration-state.log)、[live-db-state.log](logs/live-db-state.log) |
| live 服务未重启且健康 | `syncwave-s1-identity-app` 启动时间保持 `2026-12-17T16:26:43Z`，运行中；`/health/ready` 返回 200 | [live-health-after-migration.log](logs/live-health-after-migration.log) |
| Identity 真实 PostgreSQL/Redis 集成（本次核心） | `cargo test -p syncwave-identity --features integration --test auth_integration --locked -- --test-threads=1`，**16 passed / 0 failed**，退出码 0（104.14s） | [cargo-test-auth-integration.log](logs/cargo-test-auth-integration.log) |
| Identity 库单测 | `cargo test -p syncwave-identity --lib --locked`，**15 passed / 0 failed**（含 Argon2、HMAC、配置 allowlist 与平台规范化） | [cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log) |
| 格式 | `cargo fmt --all -- --check`，退出码 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Clippy | `cargo clippy -p syncwave-identity --features integration --all-targets --locked -- -D warnings`，退出码 0 | [cargo-clippy-identity.log](logs/cargo-clippy-identity.log) |
| 既有 schema 回归（业务库已迁移 0003） | `cargo test -p syncwave-identity --features integration --test schema_contract --locked -- --test-threads=1`，**1 passed / 0 failed** | [cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log) |
| 0003 迁移回归（隔离临时库） | `cargo test -p syncwave-identity --features integration --test migration_contract --locked -- --test-threads=1`，**3 passed / 0 failed** | [cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log) |
| 测试残留审计 | 14 个已审计 `sts` 测试用户及其 28 sessions/devices、14 credentials 删除；完整 auth 测试前缀扫描残留 0；临时库 0；最终 `users=4722`、`devices=4992`、`sessions=4992`；备份保留且哈希一致 | [cleanup-leaked-sts-test-users.log](logs/cleanup-leaked-sts-test-users.log)、[live-db-state.log](logs/live-db-state.log) |
| OpenSpec strict（当前 change） | 退出码 0，`Change 'openim-im-parity' is valid` | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) |
| OpenSpec strict（受影响旧 change） | 退出码 0，`Change 'im-openim-message-pipeline' is valid` | [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 进度 | 退出码 0；`progress=22/126`、`remaining=104`、任务 4.4 `task_id=28 done=true` | [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) |
| 相对链接 | 退出码 0，`all_relative_links_exist=true`（计数见日志） | [links-check.log](logs/links-check.log) |
| 工作树/证据 manifest | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 同左 |

## 4. 用例映射与断言

### 4.1 IDN-PROFILE 用例

| 用例 | 本轮真实断言 | 状态 |
|---|---|---|
| IDN-PROFILE-01 | 新注册 UserInfo 默认 `ex=""`/`global_recv_msg_opt=0`/`app_manager_level=0`；`PATCH /me` 修改昵称/简介/头像/`ex` 后 `GET /me`、公开 GET、公共批量、by-username 同步读到；`avatar_url:null` 清除；`ex` 4096 字节通过、4097 字节拒绝；`id`/`username`/等级不变；`updated_at` 改变；数据库行与响应一致 | 已自测通过 |
| IDN-PROFILE-02 | 普通用户 A 对 B 的 `PATCH /users/{id}`（含非法类型与不存在目标）稳定 403；管理员可改 B 的允许字段并读到；管理员目标不存在 404；PATCH/注册无法写入 `id`/`username`/`app_manager_level`/`global_recv_msg_opt` 或未知字段；非法长度、类型、`null`、空 body 全部 400；数据库行前后一致且无部分更新 | 已自测通过 |
| IDN-PROFILE-03 | 按 ID、by-username、`POST /v1/users/batch` 读取公开资料；批量 1..100 唯一、按输入顺序、缺失省略、重复/空/超量/非法/未知字段拒绝；完整 UserInfo 形状且不含密码/凭据/token；普通用户访问管理员检索 403；内部 `users/batch` 亦返回扩展 UserInfo 形状 | 已自测通过 |
| IDN-PROFILE-04 | 205 条 PostgreSQL 用户 fixture 下管理员无过滤/过滤分页、默认 50 与 limit 100、3 页无重复/跳过、`total`/`next_cursor`；`user_id`/`username`/`display_name_prefix`/`app_manager_level` 与 AND；前缀大小写不敏感和 `%`/`_` 字面量转义；游标篡改/过滤不匹配 400；普通用户 403/未认证 401；账户检查按输入顺序 registered/unregistered，100 条边界与重复/空/超量/非法/未知字段 | 已自测通过 |
| IDN-PROFILE-05 | 1/5/10 并发 PATCH：不同字段均保留、同字段最终为某合法提交、数据库与响应一致；非法/未知字段、类型/长度/null 与部分非法组合不产生部分更新；数据库行前后比对一致 | 已自测并发与原子性；真实数据库/读取故障注入留待 4.10 |

### 4.2 其他相关覆盖

- **IDN-SEC-03（本任务相关部分）**：资料/注册体的未知字段、重复 JSON 键、错误 Content-Type、非法 JSON、类型/长度/null、空字段、批量重复/空/超量与 64 KiB 请求体边界已有真实断言；命令/配置/通知相关部分继续由 4.5/4.6 覆盖。
- **IDN-MIG-01/02（回归）**：任务 4.2 的隔离库迁移测试 3/3 在本次 0003 已应用后的环境中重跑通过；任务 4.4 的备份恢复与迁移前后摘要证明本次业务库应用未丢失或改写既有数据。
- **IDN-CONV-01/02**：本任务验证了更新后的公开/内部读取在单次请求中读到新值；跨服务收敛、失败注入与同步副本链路由 4.8/4.9/4.10 继续。
- **IDN-PERF-01/03/04**：本任务为功能/权限/并发正确性自测，未执行 1/5/10 各 ≥1000 样本、混合负载长窗口、锁等待或 `EXPLAIN (ANALYZE, BUFFERS)` 性能/索引报告；留待 4.10/12.4。

## 5. 修复与清理记录

- 0003 前备份恢复验证和迁移均一次退出码 0；源库计数、迁移版本、列数在恢复演练前后匹配，临时库已删除。
- **测试清理缺陷**：迁移后一次完整测试后发现 Identity 用户数从 4,733 增至 4,736；按创建时间和用户名审计，3 个新增用户均为既有 `sts.<18 hex>` 测试用户。定位为 `internal_session_status_requires_realtime_caller_and_reflects_revocation` 测试结束未清理其专用用户。修复后该测试清理用户，清理助手同时兼容 0003 新子表；删除 14 个同模式测试用户（含历史遗留 11 个）及对应 sessions/devices/credentials，随后最终 16/16 测试重跑不再产生残留。完整 auth 测试前缀扫描与临时库扫描均为 0。该项不是业务数据迁移或权限变更。
- `auth_integration` 最终 16/16 通过，未跳过任何测试；`cargo clippy`、`cargo fmt --check`、库单测、schema/migration 回归均通过。

## 6. 边界与后续

- **受控迁移与 live 服务**：0003 已通过受控备份/恢复验证后应用到本地开发库，live Identity 仍运行旧二进制且未重启/切换；因此新 4.4 路由目前通过真实依赖的测试进程（真实 Axum 路由）验证，而不是 live TCP/CLI 或最终前端 E2E。本地开发库的后续服务切换与运行期证据由 4.10/最终阶段完成；未执行生产部署。
- **故障注入**：IDN-PROFILE-05 的真实 PostgreSQL 写入/读取故障、事务中断与恢复窗口未在本任务执行，按验收计划留待 4.10 的真实依赖故障测试；本任务验证了非法输入/并发原子性，并使用真实 SQLx 事务，但没有把真实数据库故障下的具体响应与恢复窗口记为已测结论。
- **检索性能**：管理员 `display_name_prefix` 查询已做字面量与 AND 语义验证，未在本任务提交 `EXPLAIN`/索引使用与 1/5/10 吞吐/延迟证据；由 4.10/12.4 的性能与 SQL/索引窗口补足。
- **后续 Identity 能力**：全局接收设置专用写入、用户命令、客户端配置、通知账号与 `app_manager_level` 写入/等级权限分别由任务 4.5/4.6 实现；本任务的 `PATCH` 明确拒绝这些不可写字段。
- **跨服务/同步**：4.8 的公开资料内部收敛、4.9 的 `/v1/sync` v5 片段与 4.10 的完整 Identity/Realtime 双 Gateway 测试尚未执行；本文不把它们记为通过。
- **敏感备份**：WSL 备份包含业务数据和凭据摘要，按敏感数据管理，只在受控目录保留；本仓库不保存备份内容、密码、token 或连接串。任务 3.9 的 64 KiB 内容 + JSON 转义 NATS 上限边界仍按原证据保持 **blocked**。

## 7. 结论

任务 4.4 已实现扩展 `UserInfo`、本人/管理员资料 PATCH、公开 profile/by-username/批量读取、平台管理员用户检索与账户检查、严格字段/类型/长度/null/未知字段校验，以及 64 KiB 请求体上限；在真实 PostgreSQL/Redis 上 `auth_integration` 16/16、库单测 15/15、schema/migration 回归与 fmt/clippy 通过。0003 已在受控备份/恢复验证后应用到本地开发库，旧数据计数/旧列摘要不变、未提升存量用户等级，live Identity 未重启且健康。真实故障注入、跨服务收敛、性能证据与最终独立验收仍按后续任务执行。

## 8. 证据文件

- 运行/迁移/快照/清理脚本：[run-target-cargo.sh](logs/run-target-cargo.sh)、[run-logged-cargo.sh](logs/run-logged-cargo.sh)、[backup-and-restore.sh](logs/backup-and-restore.sh)、[snapshot-identity-state.sh](logs/snapshot-identity-state.sh)、[check-live-db-state.sh](logs/check-live-db-state.sh)、[cleanup-leaked-sts-test-users.sh](logs/cleanup-leaked-sts-test-users.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)。
- 备份/迁移：[backup-and-restore.log](logs/backup-and-restore.log)、[backup-manifest.txt](logs/backup-manifest.txt)、[pre-migration-baseline.log](logs/pre-migration-baseline.log)、[post-migration-state.log](logs/post-migration-state.log)、[migration-apply.log](logs/migration-apply.log)、[live-health-after-migration.log](logs/live-health-after-migration.log)、[live-db-state.log](logs/live-db-state.log)、[cleanup-leaked-sts-test-users.log](logs/cleanup-leaked-sts-test-users.log)。
- 测试/静态检查：[cargo-test-auth-integration.log](logs/cargo-test-auth-integration.log)、[cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log)、[cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log)、[cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-identity.log](logs/cargo-clippy-identity.log)。
- OpenSpec/环境：[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[links-check.log](logs/links-check.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
