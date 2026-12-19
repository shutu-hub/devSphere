# openim-im-parity Phase 4：Identity 0003 schema 迁移（任务 4.2）

日期：2026-12-18（Asia/Shanghai；命令日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.2。状态：**任务 4.2 的迁移、真实 PostgreSQL 临时库验证与文档更新完成**；当前本地业务库未应用 0003、未重启 live 服务；不是 API 实现或最终独立验收声明。

关联：[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[openim-identity spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-identity/spec.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md)、[Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮变更

- 新增 [0003_openim_identity_settings.sql](../../../../../../syncwave-rust/services/identity/migrations/0003_openim_identity_settings.sql)：
  - `users` 新增 `ex text NOT NULL DEFAULT ''`、`global_recv_msg_opt smallint NOT NULL DEFAULT 0`、`app_manager_level smallint NOT NULL DEFAULT 0`，并增加 `octet_length(ex) <= 4096`、全局接收 0..2、应用管理等级 0..4 的 CHECK。
  - 新增 `users_display_name_prefix_idx`（`lower(display_name) text_pattern_ops`）和 `users_app_manager_level_idx (app_manager_level, id)`。
  - 新增 `user_commands`（主键 `(user_id, command_type, command_uuid)`，type 非负、uuid 格式、value/ex ≤4096 字节 CHECK）和 `user_client_configs`（主键 `(user_id, config_key)`，key 格式、value ≤4096 字节 CHECK）。
  - 为 runtime 角色授予 `user_commands`/`user_client_configs` 的 SELECT/INSERT/UPDATE/DELETE；不添加外键、UUID 列、触发器或第二套通知账号事实表。通知账号按任务 4.1 契约由真实 `users` 行及 `app_manager_level` 表达。
- 重写 [migration_contract.rs](../../../../../../syncwave-rust/services/identity/tests/migration_contract.rs)：使用 `syncwave_fixture_admin` 创建/删除隔离 PostgreSQL 数据库，覆盖：
  - 0001–0003 全新迁移与 SQLx 重复运行 no-op、`_sqlx_migrations` 版本 1/2/3、6 张业务表。
  - 从 0001/0002 旧数据升级到 0003：旧用户/凭据/设备/会话行与时间戳保持，新列回填空串/0/0。
  - 新增 CHECK/复合主键逐项负向、无部分写入、runtime DML 可用且不能 DDL、migrator schema CREATE 权限、外键=0、UUID 列=0。
- `syncwave-rust/services/identity/Cargo.toml` 增加测试依赖 `url.workspace = true`（用来构造隔离数据库的管理员/角色 URL），`Cargo.lock` 同步 identity 包依赖列表。
- 更新 [Identity 服务 README](../../../../../../syncwave-rust/services/identity/README.md)、[syncwave-rust README](../../../../../../syncwave-rust/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md) 状态行与 [证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md) 的 4.2 记录；本轮不修改 4.1 的 Identity 契约/验收计划文档与 4.1 证据目录，OpenSpec design 状态行与 tasks 4.2 勾选属于进度更新。
- 未修改 Identity HTTP/store 业务实现，未新增 API，未应用 0003 到当前 `syncwave_identity` 业务库，未重启/切换任何 live 容器或 NATS；未提交、推送、归档或部署。

## 2. 环境与执行方式

- WSL Ubuntu-22.04 中 Docker；固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；网络 `syncwave-s1-20261215_default`；真实 PostgreSQL 17 容器 `syncwave-s1-20261215-postgres-1`。
- Cargo 测试在容器中挂载 `syncwave-rust:/workspace`、`syncwave-s1-cargo-cache:/usr/local/cargo`、`syncwave-s1-rustup:/usr/local/rustup`、`syncwave-s1-target:/workspace/target`；通过 `--env-file .env --env-file p1-tests.local.env` 提供 `PG_ADMIN_PASSWORD`、migrator/runtime 测试 URL；秘密值不写入日志。
- 本轮迁移测试均使用临时数据库 `syncwave_identity_fresh_*`、`syncwave_identity_upgrade_*`、`syncwave_identity_constraints_*`，测试结束以 `DROP DATABASE ... WITH (FORCE)` 清理。现有业务库 `syncwave_identity` 仅被 `schema_contract` 的 schema 检查及其结束前的回滚事务访问；未执行 DDL/迁移或提交业务数据。
- 运行命令通过本目录 [run-target-cargo.sh](logs/run-target-cargo.sh) 包装；该脚本自身按仓库结构定位 `syncwave-rust`，不包含秘密。

## 3. 验证结果

| 验证 | 命令/结果 | 原始日志 |
|---|---|---|
| Identity 迁移契约（本次核心） | `cargo test -p syncwave-identity --features integration --test migration_contract --locked -- --test-threads=1`，**3 passed / 0 failed**，退出码 0 | [cargo-test-migration-contract.log](logs/cargo-test-migration-contract.log) |
| 现有 Identity schema 回归（当前业务库仍为 0001/0002） | `cargo test -p syncwave-identity --features integration --test schema_contract --locked -- --test-threads=1`，**1 passed / 0 failed**，退出码 0 | [cargo-test-schema-contract.log](logs/cargo-test-schema-contract.log) |
| Identity 库单测 | `cargo test -p syncwave-identity --lib --locked`，**12 passed / 0 failed**，退出码 0 | [cargo-test-identity-lib.log](logs/cargo-test-identity-lib.log) |
| 格式 | `cargo fmt --all -- --check`，退出码 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Clippy | `cargo clippy -p syncwave-identity --features integration --all-targets --locked -- -D warnings`，退出码 0 | [cargo-clippy-identity.log](logs/cargo-clippy-identity.log) |
| 当前业务库/临时库收尾 | `migrations:1:true,2:true`；`live_new_tables:0`；`live_new_columns:0`；`live_foreign_keys:0`；`leftover_temp_dbs:` 空；退出码 0 | [live-db-state.log](logs/live-db-state.log) |
| OpenSpec strict（当前 change） | 退出码 0，`Change 'openim-im-parity' is valid` | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) |
| OpenSpec strict（受影响旧 change） | 退出码 0，`Change 'im-openim-message-pipeline' is valid` | [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 进度 | 退出码 0；progress=**20/126**、remaining=106、state=ready、任务 4.2 done=true | [openspec-progress.log](logs/openspec-progress.log) |
| 相对链接 | `checked_relative_links=653`；`all_relative_links_exist=true`；`checked_markdown_files=49`（复用任务 4.1 的 `check-links.js` 扫描 OpenSpec、证据、相关 engineering/程序文档） | [links-check.log](logs/links-check.log) |

### 3.1 迁移测试断言明细

- **新鲜库**：SQLx 应用 1、2、3 三条迁移后再次运行是 no-op；业务表精确为 `devices/sessions/user_client_configs/user_commands/user_credentials/users`；用户新列的 `data_type`/`is_nullable` 为 text/smallint/`NO`；9 条新增 CHECK、2 个新增索引存在；业务表无 UUID 列、无外键；runtime 对两张新表有四种 DML 且无 TRUNCATE（2/2），migrator 对 schema 有 CREATE，runtime 无 CREATE 且 `CREATE TABLE` 被拒绝；runtime 可插入 user/user_commands/user_client_configs 并读到新列默认值 `("", 0, 0)`。
- **旧数据升级**：临时库先应用 0001/0002 并插入 2 个旧用户、1 条凭据、1 个设备、1 个会话；计数、用户旧字段（含 created_at/updated_at 的文本快照）和 session 行哈希前后完全一致；应用 0003 后两用户新列均为 `("", 0, 0)`；表集合正确且外键为 0。
- **约束负向**：在 UTF8 临时库中验证 ex 超长（multibyte 4098 字节与 ASCII 4097 字节）、全局接收 -1/3、管理等级 -1/5、命令 type/uuid/value/ex 非法值、配置 key/value 非法值均被拒绝；合法边界（等级 2 + 4、命令 type 0/2147483647 与 64 字符 uuid、128 字符 key、4096 字节 value、multibyte 精确 4096 字节）成功；重复复合主键失败；失败点后事务计数仍为预期的 1 用户/2 命令/1 配置，未发生部分写入。`SHOW server_encoding` 断言为 `UTF8`。
- **为何保持 `url` dev-dependency**：临时库 URL 的数据库名/管理员角色需要正确保留百分号编码的密码和既有 host/port；使用 workspace 已锁定 `url` 版本避免手工拼 DSN。运行时依赖集未变化。

## 4. 验收计划用例映射

| 用例 | 本轮证据 | 状态 |
|---|---|---|
| IDN-MIG-01（真实 PostgreSQL 迁移、新列/索引/权限/无外键，回填与升级） | 本报告 `migration_contract` 3/3；fresh 与 upgrade 测试 | 已自测通过（临时库） |
| IDN-MIG-02（约束负向、无部分写入、runtime DDL 拒绝） | 本报告 `identity_0003_constraints_reject_invalid_rows_without_partial_writes` | 已自测通过（临时库） |
| IDN-MIG-03（受控初始化管理权限/通知账号） | 本迁移只提供 `app_manager_level` 等数据字段且不自动提升存量用户；初始等级/受权初始化属于任务 4.6 | 未执行，留待 4.6 |

本任务没有新增/执行 HTTP 端点、WebSocket、Electron UI 或业务通知发送测试；这些仍属 4.3–4.10/11.x。`schema_contract` 仅证明当前业务库 0001/0002 既有约束和 runtime 权限未回归，不代表 0003 已应用到该库。

## 5. 边界与后续

- **业务库尚未迁移**：`_sqlx_migrations` 仍为 `1,2`，`user_commands/user_client_configs` 与新用户列在当前 `syncwave_identity` 库中不存在；本轮未重放 0003 到业务库、未切换运行中的 Identity 服务，也未修改 NATS/Redis/容器。迁移在真实业务库应用前必须先完成该项的备份/恢复验证；后续任务（4.3/4.4）按受控窗口执行并保留证据。
- 本轮新增的 `migration_contract` 测试不连接现有业务库做迁移；后续若业务库已应用到 0003，仍可运行同样的隔离库测试作为 schema 证据。
- 4.1 的契约冻结报告与 manifest 未改写；其引用的共享文档（program/README/design/tasks）在本轮有受控更新，旧 manifest 的共享文档哈希是历史快照，本任务用本目录 [artifact-sha256.txt](logs/artifact-sha256.txt) 绑定当前文件。
- 3.9 的 64 KiB + JSON 转义超过 256 KiB NATS 流上限边界仍按原报告保持 **blocked**；本轮无关，不宣称修复。
- 当前仅完成任务 4.2 的真实 PostgreSQL 临时库迁移自测；未执行最终独立验收，也不授权生产部署、提交/推送/归档或 live 服务切换。

## 6. 结论

任务 4.2 已实现 Identity 前向迁移 0003，并在真实 PostgreSQL 隔离库上验证 fresh/repeat、0002 旧数据升级回填、全部新约束/复合主键、无外键、无 UUID、runtime DML/DDL 权限与迁移角色权限（3/3）。当前业务库仍保持 0001/0002，未应用迁移、未重启 live 服务。下一步按顺序推进 4.3；业务库受控应用 0003 需按验收计划在后续实现/迁移窗口完成备份与恢复验证。
