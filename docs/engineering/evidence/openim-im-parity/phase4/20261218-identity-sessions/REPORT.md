# openim-im-parity Phase 4：Identity 多端会话、受控登出与强制下线（任务 4.3）

日期：2026-12-18（Asia/Shanghai；命令日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.3。状态：**任务 4.3 的实现、真实 PostgreSQL/Redis 集成自测与文档更新完成**；当前本地业务库仍为 0001/0002，未重启或切换 live 服务；不是最终独立验收声明。

关联：[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[openim-identity spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-identity/spec.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md)、[Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[任务 4.1 证据](../20261218-identity-contract/REPORT.md)、[任务 4.2 证据](../20261218-identity-migration/REPORT.md)。

## 1. 本轮变更

- [Identity HTTP 路由与处理器](../../../../../../syncwave-rust/services/identity/src/http.rs)：
  - 新增 `GET /v1/auth/sessions`：要求有效访问会话，只返回本人活动会话（`revoked_at IS NULL AND refresh_expires_at > now()`），按 `created_at DESC, session_id DESC` 排序，`limit` 1..100、默认 50，返回 `current_session_id`、`sessions` 与 `next_cursor`；会话对象字段精确为 `session_id`、`device_id`、`device_name`、`platform`、`created_at`、`last_seen_at`、`access_expires_at`、`refresh_expires_at`、`is_current`，不含 token/hash/撤销内部字段。`cursor` 使用 HMAC-SHA256 签名并绑定用户，非法、篡改或跨用户游标返回 `400 invalid_request`。
  - `POST /v1/auth/logout` 接受空 body 或 `{"session_id":"..."}`（目标可为当前会话或本人其他会话）；成功/幂等返回 `204`；跨用户或不存在目标统一 `404 session_not_found`；跨用户请求不能借当前会话越权。当前会话重复登出使用已撤销会话的匹配访问令牌仍返回 `204`，但该令牌不能用于其他端点；指定会话重复登出幂等且只撤销目标会话。
  - 新增 `POST /v1/auth/force-logout`：仅平台管理员 allowlist 成员可调用；body `{"user_id":"...","platform"?: "..."}`；省略 `platform` 撤销该用户全部活跃会话，存在时按规范化平台匹配活跃会话；成功/无匹配/重复均 `204`；目标用户不存在 `404 user_not_found`；非管理员 `403 forbidden`；非法/超限平台 `400 invalid_request`。
  - 会话列表、强制下线匹配和内部会话响应统一使用 v5 `sender_platform` 规范化规则（空、>32 Unicode 字符或 UTF-8 >128 字节 → `unknown`）；`force-logout` 输入必须是已规范化合法值（1..32 Unicode 字符、UTF-8 ≤128 字节）。
  - 注册/登录的 Argon2id 哈希与校验改为在 `tokio::task::spawn_blocking` 上执行，避免并发密码操作阻塞 Tokio worker 导致 PostgreSQL 连接池等待超时；密码/令牌/错误语义不变。这是 1/5/10 并发登录验证中发现并修复的必要实现问题。
- [Identity store](../../../../../../syncwave-rust/services/identity/src/store.rs)：新增活动会话 keyset 分页查询、当前/指定会话登出、幂等撤销和带平台规范化匹配的强制下线 SQL；内部 `verify_access_session` 的平台改为规范化输出。
- [Identity config](../../../../../../syncwave-rust/services/identity/src/config.rs)：新增可选 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` 解析（逗号分隔十进制 Snowflake 用户 ID、去空白；非法、非正、前导零、重复或空项启动失败；空/未设置 = 无管理员），存入 `AppState`；不热加载、无运行时修改 API，与 `app_manager_level` 独立。
- [Identity security](../../../../../../syncwave-rust/services/identity/src/security.rs)：新增 v5 平台规范化/合法值判断与 HMAC-SHA256 helper（含 RFC 4231 向量单测）。游标签名密钥由 Identity 三个内部服务 token 按域分离派生，不写入响应或日志。
- [Identity error](../../../../../../syncwave-rust/services/identity/src/error.rs)：新增 `forbidden`（403）与 `session_not_found`（404）稳定错误码；沿用统一 `{"error":{"code","message","request_id"}}` 形状。
- [Identity library assembly](../../../../../../syncwave-rust/services/identity/src/lib.rs)：新增仅用于测试的 `build_router_with_generator_and_admin_ids` 装配入口（显式注入真实用户 ID 的 allowlist）；生产入口仍通过环境变量解析管理员 allowlist。
- [auth_integration.rs](../../../../../../syncwave-rust/services/identity/tests/auth_integration.rs)：新增 4 个真实 PostgreSQL/Redis 集成测试，覆盖多设备会话列表/受控登出/幂等与跨用户隔离、管理员强制下线与票据/会话状态失效、1/5/10 并发登录与登出、101 条直接 PostgreSQL fixture 会话的活跃过滤、默认 50/limit 100 分页与签名游标篡改/跨用户负向。
- [Cargo.toml](../../../../../../syncwave-rust/services/identity/Cargo.toml) 与 [Cargo.lock](../../../../../../syncwave-rust/Cargo.lock)：增加 Identity 对 workspace 已锁定 `hmac` 的依赖，用于签名游标。
- [Identity env example](../../../../../../syncwave-rust/deploy/config/identity.env.example)：记录可选管理员 allowlist 环境变量及“无管理员/不得放秘密”说明。
- 文档与进度更新：[Identity README](../../../../../../syncwave-rust/services/identity/README.md)、[syncwave-rust README](../../../../../../syncwave-rust/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md) 状态行、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.3 勾选、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。
- 未新增或修改数据库迁移，不应用 0003 到当前业务库；未重启/切换任何 live 容器、NATS 或 Redis；未提交、推送、归档或部署。任务 4.1/4.2 的冻结证据目录与 manifest 不改写。

## 2. 环境与执行方式

- WSL Ubuntu-22.04 中 Docker；固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；网络 `syncwave-s1-20261215_default`；真实 PostgreSQL 17 容器 `syncwave-s1-20261215-postgres-1`；真实 Identity 运行时数据库 `syncwave_identity`（migrations 1/2）与业务 Redis。
- Cargo 测试使用 [run-target-cargo.sh](logs/run-target-cargo.sh)，挂载 `syncwave-rust:/workspace`、`syncwave-s1-cargo-cache:/usr/local/cargo`、`syncwave-s1-rustup:/usr/local/rustup`、`syncwave-s1-target:/workspace/target`，并加载 `.env`、`identity.local.env` 与 `p1-tests.local.env` 提供 PostgreSQL/Redis 地址、服务 token 与测试 URL；秘密值不写入本报告或日志。
- `auth_integration` 在测试进程内用真实 `Config::from_env`、`Dependencies::start` 和 Identity Axum router 装配（tower `oneshot` 发送真实 HTTP 请求），连接真实 PostgreSQL 与 Redis；没有 mock DB/Redis、内存替身或固定成功结果。该测试不是 live TCP 监听，也不是真实 Gateway 跨服务进程测试。
- 除现有回归用例外，测试用户均通过真实 HTTP 注册/登录创建，并在每个测试结束时按用户 ID 清理 sessions/devices/credentials/users；101 条会话分页 fixture 通过 runtime 角色直接写入真实 `syncwave_identity` 的 `sessions/devices`（包含合法的 32 字节 token hash；未给这些 fixture 创建可用 token），用户本身仍是真实注册/登录用户。管理员 allowlist 在测试中通过显式测试装配注入真实注册用户的 Snowflake ID；环境变量解析路径由 Identity config 单测覆盖。
- 多端测试使用两个真实登录设备（`win32` 与空平台→`unknown`）；强制下线测试使用一个真实平台管理员与一个目标用户的 `win32`/空平台/`linux` 三个真实会话；并发测试对同一真实用户、同一真实身份路由执行 1/5/10 档登录与登出。101 fixture 会话测试制造 101 条活跃 fixture + 当前真实会话，再将 1 条撤销、1 条过期，共 100 条活动会话，验证默认 50 和 limit 100 分页。
- 所有测试在 `--test-threads=1` 下运行，避免多个真实集成测试之间共享测试数据库造成的并发干扰；每个测试自身仍有真实并发请求（1/5/10 档）。

## 3. 验证结果

| 验证 | 命令/结果 | 原始日志 |
|---|---|---|
| Identity 真实 HTTP/PG/Redis 集成（本次核心） | `cargo test -p syncwave-identity --features integration --test auth_integration --locked -- --test-threads=1`，**12 passed / 0 failed**，退出码 0（最终重跑耗时 75.11s） | [cargo-test-auth-integration.log](logs/cargo-test-auth-integration.log) |
| Identity 库单测 | `cargo test -p syncwave-identity --lib --locked`，**15 passed / 0 failed**（含管理员 allowlist 解析、HMAC-SHA256 RFC 4231 向量与平台规范化） | [cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log) |
| 格式 | `cargo fmt --all -- --check`，退出码 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Clippy | `cargo clippy -p syncwave-identity --features integration --all-targets --locked -- -D warnings`，退出码 0 | [cargo-clippy-identity.log](logs/cargo-clippy-identity.log) |
| 既有 schema 回归（业务库仍为 0001/0002） | `cargo test -p syncwave-identity --features integration --test schema_contract --locked -- --test-threads=1`，**1 passed / 0 failed** | [cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log) |
| 既有 0003 迁移回归（隔离临时库） | `cargo test -p syncwave-identity --features integration --test migration_contract --locked -- --test-threads=1`，**3 passed / 0 failed** | [cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log) |
| 当前业务库/临时库收尾 | `live_migrations:1:true,2:true`；`live_new_tables:0`；`live_new_columns:0`；`live_foreign_keys:0`；`leftover_task43_test_users:0`；`leftover_temp_dbs:` 空；退出码 0 | [live-db-state.log](logs/live-db-state.log) |
| OpenSpec strict（当前 change） | 退出码 0，`Change 'openim-im-parity' is valid` | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) |
| OpenSpec strict（受影响旧 change） | 退出码 0，`Change 'im-openim-message-pipeline' is valid` | [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 进度 | 退出码 0；`progress=21/126`、`remaining=105`、`state=ready`、任务 4.3 `done=true` | [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) |
| 相对链接（复用任务 4.1 的扫描范围/脚本） | `checked_relative_links=718`；`all_relative_links_exist=true`；`checked_markdown_files=50`；退出码 0 | [links-check.log](logs/links-check.log) |
| 当前工作树/证据 manifest | 见 [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 同左 |

## 4. 断言明细与用例映射

### 4.1 本轮测试断言

- `multi_device_sessions_controlled_logout_and_idempotence_are_real`：真实注册/登录两平台设备；`GET /v1/auth/sessions` 校验 `current_session_id`、排序、`is_current`、`device_name`、平台 `win32`/`unknown`、字段完整、无 token/hash/撤销字段；默认 limit 与 `limit=1` 分页无重复/跳过、非法游标/查询/limit 400、篡改签名游标 400、跨用户游标 400、业务/空平台在内部 `sessions/verify` 均规范化；A 指定登出 B 后 B 的 access/refresh/WS 票据均 401、A 可用、DB 只撤销 B；B 已撤销 token 重复登出 204 且不能借其登出 A；A 重复指定登出 B 204；指定他人/不存在 session 404 `session_not_found`；登出 body 的错误 Content-Type 415、非法 JSON `invalid_json`、重复 JSON key `invalid_request`；当前会话登出、访问/refresh/WS 票据重复登出幂等均 204；只撤销当前目标。
- `admin_force_logout_platforms_permissions_and_ticket_effects_are_real`：真实管理员 allowlist 用户与普通用户；目标用户 `win32`/空平台/`linux` 三个真实会话；非管理员 403、未认证 401、非法平台 400、不存在目标 404 `user_not_found`；平台 `win32` 只撤销目标平台，重复 204；无匹配 `macos` 204 且 `linux` 保持；`unknown` 正确匹配空平台会话；省略 platform 撤销剩余全部目标会话并可重复 204；管理员会话保持；被撤销会话的 access、refresh、内部 `sessions/verify`、`sessions/status` 和撤销前已签发 WS 票据均失效；DB 中目标会话 `revoked_reason` 全为 `force_logout`。
- `concurrent_login_and_logout_tiers_are_real`：1/5/10 并发档登录（每档 session ID 唯一、活动会话计数等于档位）后随即并发登出（每档全部 204、活动计数归零），覆盖真实 Tokio 多线程运行时、真实 PG 连接池与并发 session/device ID 生成。测试使用 `worker_threads=4`。
- `session_list_large_fixture_pagination_and_active_filter_are_real`：真实 PostgreSQL 中 101 条活跃会话 fixture + 当前真实会话，再设置 1 条 `revoked_at` 与 1 条 refresh 过期（同时合法设置 access 过期与 created_at，满足数据库 CHECK）；结果为 100 条活动会话。默认 limit 50 两页、limit 100 一页与数据库期望排序完全一致且当前会话恰好出现一次；撤销/过期行不出现；所有分页请求由真实 access token 认证。
- 既有 `auth_integration` 的 refresh 轮换/重放撤销、WS ticket 一次性消费与并发、内部 caller allowlist、错误/体限/404/405、Files caller、legacy token 等 8 个回归测试全部通过。

### 4.2 验收计划用例映射（任务 4.3 范围）

| 用例 | 本轮证据 | 状态 |
|---|---|---|
| IDN-SESSION-01（双设备建立、活跃列表、当前会话、无 token 泄露） | 多设备测试；列表/内部 verify 均不返回 token/hash；`sessions` 返回精确字段 | Identity 侧已自测通过 |
| IDN-SESSION-02（单设备登出不影响其他设备、重复登出幂等、跨用户/不存在 404、DB 仅目标撤销） | 多设备测试 + DB `revoked_at/revoked_reason` 断言；WS 票据撤销与内部 `sessions/verify`/`sessions/status` 断言分列在两组测试 | Identity 侧已自测通过 |
| IDN-SESSION-03（管理员按平台/全部强制下线、幂等、目标不存在/无匹配、非管理员 403、非法平台 400、`unknown` 规范化） | 管理员测试；allowlist 由真实注册用户 ID 注入；平台规范化与 DB 计数 | Identity 侧已自测通过 |
| IDN-SESSION-04（撤销后 access/refresh/一次性票据失败、新 WS 建连被拒绝；真实 Gateway 活动连接窗口关闭） | Identity 侧 access/refresh/票据/`sessions/status` 已自测；真实 Gateway A/B 的活动连接 `SYNCWAVE_WS_SESSION_CHECK_MS` 窗口与跨服务复核未在本切片执行，按验收计划归任务 4.7/4.10；既有 S4 证据已记录真实 logout→4401 发现约 20.57s，见 [S4 REPORT](../../../p1/S4/20261216-s1/REPORT.md) 与 [realtime_security.mjs](../../../../../../syncwave-rust/tests/fixture/realtime_security.mjs) | Identity 撤销事实与票据拒绝已自测；真实 Gateway 窗口留待 4.7/4.10 |
| IDN-SESSION-05（活动过滤、limit/默认值、排序、游标无重复/跳过、篡改/不匹配 400、跨用户不可见、非法查询 400、无 token） | 101 fixture 分页测试 + 多设备列表/负向测试；HMAC 签名游标；默认 50、limit 100、limit 1、limit 0/101/abc、未知 query/跨用户/篡改游标 | 已自测通过 |
| IDN-SESSION-06（1/5/10 并发登录/登出/强制下线/刷新/票据消费保持合法终态） | 本轮 1/5/10 并发登录与登出自测通过；refresh 与一次性票据并发沿用既有 Identity 测试；强制下线并发和 100+ 安全调用预算归任务 4.10/12.4 | 登录/登出档位已自测；其余操作按计划后续补全 |

### 4.3 发现、修复与重跑记录

- 首次 `concurrent_login_and_logout_tiers_are_real` 在 4 worker 线程运行的 tier 5 与 10 worker 线程运行的 tier 10 出现 `500 internal_error`。临时调试（随后移除）确认 `find_user_by_username` 等待 PostgreSQL 连接池超时（`pool timed out while waiting for an open connection`）；根因是 Argon2id 哈希/校验在 async handler 中同步阻塞 Tokio worker，导致高并发下载入登录请求无法及时释放/获取连接。将注册/登录 Argon2id 移至 `tokio::task::spawn_blocking`（保留相同参数、校验与错误语义）后，1/5/10 档并发登录/登出测试通过。该问题与修复在最终 12/12 测试中包含，无跳过来源。
- 101 fixture 分页测试首次因 fixture 构造未满足既有数据库 CHECK（`sessions_access_not_after_refresh`、`sessions_access_after_create`）失败；修正 fixture 的 created_at/access/refresh 时间关系后，活动过滤与分页测试通过。失败运行产生的临时测试用户已从 `syncwave_identity` 清理，最终 [live-db-state.log](logs/live-db-state.log) 显示无残留（`leftover_task43_test_users:0`）。
- 最终 `auth_integration` 12/12 通过；库单测 15/15、schema 1/1、migration 3/3、fmt/clippy 和 OpenSpec strict 均退出码 0。

## 5. 边界与后续

- **未执行 live 切换**：本轮没有重启或切换 Identity、Realtime Gateway 等 live 容器，也没有修改 NATS/Redis；live 服务继续运行原二进制。当前 `syncwave_identity` 仍是 migrations 1/2，未应用 0003；任务 4.3 所需表结构不依赖 0003。
- **真实 Gateway 活动连接**：本报告证明 Identity 撤销事实（access/refresh/WS 票据失败、`sessions/status` false）以及 Gateway 会消费的 `ws-tickets/verify` 失败；真实 Gateway A/B 进程上已建立连接在检查窗口内关闭、以及跨服务 4401 证据，按验收计划在任务 4.7/4.10 复核。本切片不将其声称为已执行的新跨服务测试；S4 的历史真实 logout→4401 证据作为既有基线引用。
- **请求体上限**：Identity 契约要求从 16 KiB 提升到 64 KiB，该实现项仍在任务 4.2-4.4 范围内，本任务未实施；本任务新增的 `logout` body 通过 `BytesRejection` 将超限映射为安全 `payload_too_large`，`force-logout` 使用既有 JSON extractor 安全错误映射。下个实现任务（4.4）需要在实现较大用户字段时一并提升并更新体限回归。
- **测试性质**：本轮为功能/权限/并发正确性集成自测，不替代 4.10/12.4 的性能预算（1/5/10 各 ≥1000 样本、长时间混合负载）、故障注入或最终独立验收；1/5/10 并发测试每档请求数按功能测试规模（1/5/10 个登录与登出），未声称性能门槛。
- **通知账号/等级 3/4**：等级 3/4 账号无凭据/无会话后的强制下线 204 no-op 需要任务 4.6 的真实通知账号数据支撑，本轮只保留按用户存在性/活跃会话的通用语义。
- **状态**：任务 3.9 的 64 KiB 内容 + JSON 转义超过 256 KiB NATS 流上限边界仍按原证据保持 blocked；本轮未触碰。没有提交、推送、归档、生产部署或最终独立验收授权。

## 6. 结论

任务 4.3 已实现多端会话列表/分页、受控单设备登出、平台管理员强制下线和撤销后的令牌/WS 票据失效；真实 PostgreSQL/Redis 的 Identity 集成测试 12/12 通过（含 1/5/10 并发登录与登出、101 fixture 会话分页和 100 条活动过滤），库单测 15/15 与格式/Clippy/迁移/schema 回归通过。真实 Gateway 活动连接检查窗口按计划由 4.7/4.10 复核，本轮不将其冒称已执行；当前未重启 live 服务、未应用 0003，等待后续任务与最终独立验收。

## 7. 证据文件与复现

- 运行脚本：[run-target-cargo.sh](logs/run-target-cargo.sh)、[run-logged-cargo.sh](logs/run-logged-cargo.sh)、[check-live-db-state.sh](logs/check-live-db-state.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)。
- 测试/格式/静态检查：[cargo-test-auth-integration.log](logs/cargo-test-auth-integration.log)、[cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log)、[cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log)、[cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-identity.log](logs/cargo-clippy-identity.log)。
- 环境与 DB 状态：[live-db-state.log](logs/live-db-state.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)。
- OpenSpec/链接：[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[links-check.log](logs/links-check.log)。
- 当前工作树文件绑定：[artifact-sha256.txt](logs/artifact-sha256.txt)。
