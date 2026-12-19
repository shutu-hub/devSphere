# openim-im-parity Phase 4：Identity 全局接收设置、用户命令与客户端配置（任务 4.5）

日期：2026-12-18（Asia/Shanghai；命令日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.5。状态：**任务 4.5 的实现与真实 PostgreSQL/Redis 集成自测完成**；未新增迁移，本地开发库仍为迁移版本 1/2/3，live Identity 未重启或切换；不是最终独立验收声明。

关联：[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[openim-identity spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-identity/spec.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md) §3.4、[Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md) §4.4、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[任务 4.1 证据](../20261218-identity-contract/REPORT.md)、[任务 4.2 证据](../20261218-identity-migration/REPORT.md)、[任务 4.3 证据](../20261218-identity-sessions/REPORT.md)、[任务 4.4 证据](../20261218-identity-profile/REPORT.md)。

## 1. 本轮变更

### 1.1 数据范围与迁移

- 任务 4.5 只使用任务 4.2 已创建的 0003 结构：`users.global_recv_msg_opt`、`user_commands`（主键 `user_id, command_type, command_uuid`）、`user_client_configs`（主键 `user_id, config_key`）。**本轮不新增迁移、不执行 DDL、不改写 0001/0002/0003**，因此没有新的备份/恢复窗口；0003 的备份/恢复证据仍见 [任务 4.4 证据](../20261218-identity-profile/REPORT.md)。本地开发库当前迁移版本为 1/2/3，live Identity 仍运行旧二进制，未重启或切换。
- 测试结束后真实业务表计数：`users=4722`、`user_commands=0`、`user_client_configs=0`、`live_users_since_round20_start=0`，任务 4.5 测试用户残留 0，临时库 0。综合扫描同时发现 12 个 2026-12-16/17 已存在的 `ccb` 测试前缀用户；本轮新增的 `ccb` 用户为 0，历史用户未清理也未用于测试，详见 §5。

### 1.2 实现范围

- **全局接收设置**：`PUT /v1/users/{user_id}/global-recv-opt`，body 精确 `{"global_recv_msg_opt":0|1|2}`；本人或 allowlist 平台管理员可写，成功返回更新后的完整 `UserInfo`，更新 `updated_at` 并保留 `id`/`username`/`app_manager_level` 等其他字段。普通用户对他人（含非法 body）在读取/解析前返回 `403 forbidden`；管理员目标不存在返回 `404 user_not_found`。读取通过既有 `GET /v1/users/me`、公开 UserInfo、再次登录和管理员读取验证。
- **用户命令**：
  - `POST /v1/users/{user_id}/commands`：新 key 返回 `201 CommandInfo`；同 key 同 `value`/`ex` 幂等返回 `200` 且不改写已有时间；同 key 不同内容返回 `409 user_command_conflict`；每用户 100 条上限返回 `409 user_command_limit_exceeded`。
  - `GET /v1/users/{user_id}/commands`：返回 `{"commands":[CommandInfo]}`，按 `type ASC, uuid ASC`，可选 `type`（0..2147483647）精确过滤；无匹配返回成功空数组。
  - `PUT /v1/users/{user_id}/commands/{type}/{uuid}`：body 精确 `{"value":str,"ex":str}`（空串合法），完整替换；不存在返回 `404 user_command_not_found`；同值重放幂等返回 `200`。
  - `DELETE /v1/users/{user_id}/commands/{type}/{uuid}`：成功或目标本不存在均 `204`；不得删除他人或其他 key 的数据。
  - 字段约束：`type` 0..2147483647，`uuid` 1..64 位 `[A-Za-z0-9_.:-]`，`value`/`ex` 各 0..4096 UTF-8 字节；`CommandInfo` 精确返回 `type`/`uuid`/`value`/`ex`/`created_at`/`updated_at`。
- **客户端配置**：
  - `GET /v1/users/{user_id}/client-config`：返回 `{"configs":{key:value}}`；无数据返回成功空对象。
  - `PUT /v1/users/{user_id}/client-config`：body 精确 `{"configs":{...}}`，1..64 个 key，全部 upsert 在同一事务；成功 `204`。key 1..128 位 `[A-Za-z0-9_.:-]`、value 0..4096 UTF-8 字节。
  - `DELETE /v1/users/{user_id}/client-config`：body 精确 `{"keys":[...]}`，1..64 个唯一 key，成功 `204`；不存在 key 忽略，不影响其他 key/用户。
  - `GET /v1/users/{user_id}/client-config/page`：查询 `key` 精确可选、`limit` 1..100 默认 50、`cursor`；按 `config_key ASC`；响应 `{"total","configs":[{"key","value","created_at","updated_at"}],"next_cursor"}`。游标为 HMAC-SHA256 签名，绑定调用者、目标用户和 key 过滤条件（domain `syncwave.identity.client-config-cursor.v1`），篡改、跨目标/跨调用者、过滤不匹配或非法游标返回 `400 invalid_request`。
- **权限与隔离**：以上所有端点只允许有效 access 会话；本人可访问自己的设置/命令/配置，allowlist 平台管理员可维护任意目标；普通用户对他人稳定 `403 forbidden`（先于目标读取/存在性/查询/body 校验），管理员目标不存在 `404 user_not_found`。未认证 `401`；新端点拒绝未知查询参数。
- **并发与原子性**：命令和配置写入在事务内对目标 `users` 行执行 `FOR UPDATE`，按用户串行化，确保创建/更新/删除、100 条上限和多 key upsert 在 1/5/10 并发下没有部分结果或超限；配置 upsert 只在值实际变化时更新 `updated_at`。配置分页在 `REPEATABLE READ` 事务内同时计算 `total` 和页结果。
- **实现文件**：[store.rs](../../../../../../syncwave-rust/services/identity/src/store.rs) 增加设置更新、命令/配置存储结果与事务、行锁和游标分页查询；[http.rs](../../../../../../syncwave-rust/services/identity/src/http.rs) 增加路由、请求/响应结构、严格校验、自定义配置 map 重复 key 检测、HMAC 游标和处理器；[error.rs](../../../../../../syncwave-rust/services/identity/src/error.rs) 增加三个命令错误码。未新增/修改 Cargo 依赖。
- **测试**：[auth_integration.rs](../../../../../../syncwave-rust/services/identity/tests/auth_integration.rs) 新增 5 个真实 PostgreSQL/Redis 用例，测试总数 16→21：
  - `global_recv_opt_updates_are_persisted_and_authorized_are_real`
  - `user_commands_crud_listing_isolation_and_validation_are_real`
  - `client_config_crud_isolation_and_validation_are_real`
  - `client_config_page_key_filter_cursor_and_permissions_are_real`
  - `settings_commands_and_configs_concurrency_and_limits_are_real`
- **文档**：[Identity README](../../../../../../syncwave-rust/services/identity/README.md)、[syncwave-rust README](../../../../../../syncwave-rust/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md) 状态行、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.5 勾选、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。
- 未提交、推送、归档、切换分支或生产部署；未修改任务 4.1-4.4 的证据目录与 manifest。

## 2. 环境与测试方法

- WSL Ubuntu-22.04 + Docker；固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；网络 `syncwave-s1-20261215_default`；真实 PostgreSQL 17 容器 `syncwave-s1-20261215-postgres-1`、真实 Identity 业务 Redis、真实运行时数据库 `syncwave_identity`。
- Cargo 命令通过 [run-target-cargo.sh](logs/run-target-cargo.sh) 挂载 `/workspace` 及 cargo/rustup/target 卷运行，读取 `.env`、`identity.local.env`、`identity.migrate.local.env`、`p1-tests.local.env` 的键；秘密值不输出。
- 5 个新用例通过同一 Identity Axum router、真实 `Config`/`Dependencies::start` 和真实 PostgreSQL/Redis 运行（tower `oneshot` 发送真实 HTTP 请求）；没有 mock 数据库/Redis、内存替身或固定成功。该测试不是在 live 监听端口上发出的 TCP HTTP，也不是最终 CLI/E2E。
- 页面 fixture：在真实 PostgreSQL 中为任务用户写入 125 条 `user_client_configs` 行（`generate_series`），验证默认 50 分页 3 页、limit 100 分页 2 页、精确 key 过滤和游标。命令上限 fixture：在真实 PostgreSQL 中写入 95 条 `user_commands` 行，然后 10 个并发创建请求竞争剩余 5 个名额。两者均通过真实 runtime 角色 DML 生成，测试结束按用户 ID 清理。
- 管理员权限通过测试专用组装入口注入真实注册用户 ID 的 allowlist；普通用户和目标用户通过真实 HTTP 注册/登录创建。

## 3. 验证结果

| 验证 | 命令/结果 | 原始日志 |
|---|---|---|
| Identity 真实 PostgreSQL/Redis 集成（核心） | `cargo test -p syncwave-identity --features integration --test auth_integration --locked -- --test-threads=1`，**21 passed / 0 failed / 0 ignored**，退出码 0（149.69s） | [cargo-test-auth-integration.log](logs/cargo-test-auth-integration.log) |
| Identity 库单测 | `cargo test -p syncwave-identity --lib --locked`，**15 passed / 0 failed**（4.21s） | [cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log) |
| Schema 回归 | `cargo test -p syncwave-identity --features integration --test schema_contract --locked -- --test-threads=1`，**1 passed / 0 failed** | [cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log) |
| 0003 迁移回归（隔离临时库） | `cargo test -p syncwave-identity --features integration --test migration_contract --locked -- --test-threads=1`，**3 passed / 0 failed** | [cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log) |
| 格式 | `cargo fmt --all -- --check`，退出码 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Clippy | `cargo clippy -p syncwave-identity --features integration --all-targets --locked -- -D warnings`，退出码 0 | [cargo-clippy-identity.log](logs/cargo-clippy-identity.log) |
| 迁移/服务状态 | 迁移版本 1/2/3；live Identity 启动时间仍为 `2026-12-17T16:26:43Z`、running=true、`/health/ready` 200；本轮未重启/切换 | [live-health-after-task.log](logs/live-health-after-task.log) |
| 测试后数据库与残留 | `users=4722`、`users_since_round20_start=0`、`user_commands=0`、`user_client_configs=0`、任务 4.5 测试用户残留 0、新增 `ccb` 残留 0、已知测试前缀（除 12 个历史 `ccb`）残留 0、临时库 0；另记录 12 个历史 `ccb` 测试前缀用户 | [live-db-state.log](logs/live-db-state.log) |
| OpenSpec strict（当前 change） | 退出码 0，`Change 'openim-im-parity' is valid` | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) |
| OpenSpec strict（受影响旧 change） | 退出码 0，`Change 'im-openim-message-pipeline' is valid` | [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 进度 | 退出码 0；`progress=23/126`、`remaining=103`、任务 4.5 `task_id=29 done=true` | [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) |
| 相对链接 | 退出码 0，`all_relative_links_exist=true`（计数见日志） | [links-check.log](logs/links-check.log) |
| 工作树/证据 manifest | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 同左 |

## 4. 用例映射与断言

### 4.1 IDN-SET 用例

| 用例 | 本轮真实断言 | 状态 |
|---|---|---|
| IDN-SET-01 | 依次持久化 `global_recv_msg_opt` 1/0/2；更新响应、`GET /users/{id}`、第二次登录响应与 `/me` 均读到当前值，数据库行一致；`updated_at` 改变；普通用户对他人（含非法值 body）稳定 403，目标/管理员目标不存在 404，未认证 401；非法值/类型/null/缺失/未知字段/未知查询/错误 Content-Type 均 400/415 且旧值不变 | 自测通过；内部 receive-settings 消费留待 4.8/9.x |
| IDN-SET-02 | 用户 A 写入/读取/更新/删除/分页自己的配置；B 对 A 的读取/PUT/DELETE（含非法 body）403 且 A 数据不变；A 对 B 403；管理员可读写删 A 的配置；空/缺失/超 64 键/非法或超长 key/超长或非字符串 value/未知字段/重复 JSON config key/混合合法非法 body 全部拒绝且无部分写入；删除缺失 key 忽略，DELETE 重复、非法 key、重复 key、空/超量 body 拒绝；未知查询参数 400；正确错误内容类型/非法 JSON/无认证分别 415/400 invalid_json/401 | 自测通过 |
| IDN-SET-03 | 命令 add/update/delete/get/list 全流程；同 key 同内容幂等 200/201，同 key 不同 value/ex 409 `user_command_conflict`；更新不存在 404；删除不存在/重复 204；`type`/`uuid`/value/ex 边界（0、2147483647、uuid 1/64 字符、4096 字节 value/ex）及非法类型/越界/路径/未知字段/重复 JSON 键/null/缺失字段负向；每用户 100 条上限 409；1/5/10 并发同 key 冲突只留一条；10 并发同内容只创建一次；普通用户访问他人全部 403、管理员维护可读写删、管理员目标不存在 404；列表按 type/uuid 排序与 type 过滤 | 自测通过 |
| IDN-SET-04 | 125 条配置夹具；默认 50 三页和 limit 100 两页无重复/跳过、`total` 一致、最后 `next_cursor` 为空；按 `config_key` 排序；精确 key 过滤命中/不存在/非法；游标篡改、过滤不匹配、跨目标、跨调用者均 400；limit 0/101/non-int、非法/未知 query 400；管理员可读他人分页、普通用户 403、未认证 401；命令列表按 type/uuid 排序；1/5/10 并发配置 upsert 与并发 upsert/delete 无半写并保留无关 key；100 条上限在 10 并发下恰好 5 成功且后续新 key 409、同 key 幂等仍 200；删除后释放名额可再次创建 | 自测通过；数据库写入/读取故障注入留待 4.10 |

### 4.2 其他相关覆盖

- **IDN-SEC-03（本任务相关部分）**：未知字段、类型错、重复 JSON 字段/嵌套 config key、非法路径/ID、空/超长字段、非法 cursor、非 JSON、Content-Type 错误、无部分写入已覆盖；其他命令/配置的错误类型、服务 caller 和全局 64 KiB 超限由既有 Identity 回归（如 `routing_validation_and_limits_use_safe_error_envelopes`）及 4.4 证据覆盖。
- **IDN-PERF-03（本任务写入/并发覆盖）**：设置写入、命令/配置读写、分页和 1/5/10 并发档均有真实 PG/HTTP 正确性断言；本报告不是延迟/吞吐性能报告，未采集 P50/P95/P99 或 1000 样本基线。
- **IDN-CONV-01/IDN-CONV-04**：本任务验证外部读取（UserInfo/再次登录）看到当前值与内部批量的新 UserInfo 字段；`/internal/v1/users/receive-settings`、`/internal/v1/users/notification-senders/verify` 及跨服务消费/发送资格由 4.8/4.6/9.x 继续。
- **IDN-MIG-01/02**：任务 4.2 的隔离库迁移测试 3/3 在当前工作树复跑通过；本轮没有 schema 变更。

## 5. 修复与清理记录

- 测试代码开发期间一次编译错误（某个新测试缺少 `let pool = db().await;`）已修复后重跑；最终 21 个测试全部通过，无跳过，失败分母为 0。
- 测试后整体残留扫描把历史前缀也纳入，发现 12 个 `ccb` 前缀用户，创建时间集中在 2026-12-16/17，早于本轮；本轮创建的 `ccb` 用户为 0（`new_ccb_test_users_since_round20_start=0`），`ccb` 仅在测试用户 B 的隔离场景使用且已按 ID 清理。未删除这 12 个来源不明的历史用户；它们不属于任务 4.5 夹具，也不在本次“本轮残留 0”的断言内。该发现意味着此前仅检查特定前缀的 4.4 残留断言并不能覆盖所有历史测试前缀；4.4 证据保持冻结不改写。
- 本任务未删除/修改既有 `user_commands`、`user_client_configs` 或用户数据；测试只创建并清理自己生成的唯一用户及其关联数据，最终两张表整体计数为 0。未重启 live Identity，`started_at` 未变化。

## 6. 边界与后续

- **运行期与 live 服务**：任务 4.5 的端点通过真实依赖的进程内 Axum 路由自测；live Identity 仍是旧二进制，未重启/切换，因此未在 live 监听端口执行真实 TCP HTTP、CLI 或最终 Electron E2E。最终运行期验证由 4.10/12.4/12.10 承接。
- **内部接口与消费者**：契约 §3.7 的 `/internal/v1/users/receive-settings`、`/internal/v1/users/notification-senders/verify` 及 Realtime/Notifications/Collaboration 的真实消费仍在 4.8/4.6/9.x；本任务只提供外部 HTTP 写入和 UserInfo 读取。
- **故障注入**：真实 PostgreSQL 写入/读取故障、事务中断、Not Found 假空防护的故障场景未执行；错误会走统一内部错误信封、SQLx 事务在失败时回滚，但具体故障矩阵按 4.10/12.3 验证。
- **性能**：分页和配置写入使用既有主键/索引与真实事务，但未提交 `EXPLAIN (ANALYZE, BUFFERS)` 或长窗口 1/5/10 性能采样；由 4.10/12.4 补足。
- **UI**：资料/通知设置与设备列表 UI 由 11.11/11.13/11.15 实施，当前只验证后端端点；Electron 渲染层未获得管理员/内部端点的通用代理。
- **历史残留**：12 个历史 `ccb` 测试前缀用户仍在库中，本轮未触碰；是否需要清理应由后续明确的测试数据清理窗口决定，不作为已清理标记。
- 任务 3.9 的 64 KiB 内容 + JSON 转义超过 256 KiB NATS 流上限仍保持原 **blocked** 结论，本轮未修改。

## 7. 结论

任务 4.5 已实现全局消息接收设置、用户命令增删改查、客户端配置读写删与分页、本人/管理员隔离、幂等/冲突/每用户 100 条上限、严格输入校验、事务原子写入和 HMAC 过滤绑定游标；在真实 PostgreSQL/Redis 上 `auth_integration` 21/21、库单测 15/15、schema/migration 回归与 fmt/clippy 通过。无新迁移，live Identity 未重启且健康；内部设置读取、故障注入、性能证据、UI 与最终独立验收仍按后续任务执行。

## 8. 证据文件

- 运行/检查脚本：[run-target-cargo.sh](logs/run-target-cargo.sh)、[run-logged-cargo.sh](logs/run-logged-cargo.sh)、[check-live-db-state.sh](logs/check-live-db-state.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)。
- 测试/静态检查：[cargo-test-auth-integration.log](logs/cargo-test-auth-integration.log)、[cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log)、[cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log)、[cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-identity.log](logs/cargo-clippy-identity.log)。
- 数据库/运行状态：[live-db-state.log](logs/live-db-state.log)、[live-health-after-task.log](logs/live-health-after-task.log)。
- OpenSpec/环境：[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[links-check.log](logs/links-check.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
