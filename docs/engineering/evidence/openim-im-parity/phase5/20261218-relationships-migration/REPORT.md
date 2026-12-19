# openim-im-parity Phase 5：关系链 0009 前向迁移（任务 5.2）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 5.2。状态：**前向迁移 0009 已实现、真实 PostgreSQL 验证通过并应用到本地开发库；未重启/切换 live 服务，5.3-5.8 与相关 UI 尚未实现，不是关系功能或最终独立验收通过声明**。

关联：[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[迁移文件](../../../../../../syncwave-rust/services/collaboration/migrations/0009_relationship_changes.sql)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[任务 5.1 证据](../20261218-relationships-contract/REPORT.md)。

## 1. 范围与变更

- 新增 [`0009_relationship_changes.sql`](../../../../../../syncwave-rust/services/collaboration/migrations/0009_relationship_changes.sql)：前向创建 `relationship_versions`、`relationship_changes`、7 个 CHECK、6 个关系查询索引与 runtime 精确授权；不修改 0001-0008，不新增业务字段，不做历史回填，不新增外键/UUID/触发器。
- 更新 `services/collaboration/tests/migration_contract.rs`：从 8 个迁移预期更新为 9 个；新库全量迁移验证关系表/列/约束/索引/runtime 权限并执行脏数据负向；旧库升级路径加入既有好友申请、私有备注、黑名单行（以及房间/成员/消息门禁数据），在 0008→0009 后逐行核对保留。
- 更新 `services/collaboration/tests/schema_contract.rs`：表清单/ID 列覆盖 0009；runtime 下验证 0009 的合法写入、约束失败和 `UPDATE/DELETE` 权限拒绝。
- 同步更新 [关系链契约 §7](../../../../../../docs/engineering/openim-relationships-contract.md)（固定实际迁移文件名/状态）、[Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、[OpenSpec design 索引](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划 §3.14](../../../../../../docs/refactor/openim-im-parity-program.md) 与证据索引。
- 按任务 5.2 的“按需”边界，5.1 已确认现有 `friend_requests`、`friendships`、`contact_remarks`、`user_blocks` 字段足以承接契约；本任务**没有**添加申请元数据或批量导入/更新字段，也没有修改既有表结构。

## 2. 迁移内容（0009）

- `relationship_versions(owner_id PK, change_seq >= 0, updated_at)`：每个关系的 owner 版本游标，`change_seq` 默认 0。
- `relationship_changes(owner_id, change_seq, target_id, relation, change, remark, subject_created_at, changed_at)`：`(owner_id, change_seq)` 主键、不可变事件日志；`relation` 限定 `friend|block`，动作限定 friend `insert|update|delete` 与 block `insert|delete`，owner/target 不得相同，block 备注必须为空，备注 ≤60 字符，`change_seq > 0`。
- 6 个查询索引：owner+relation 的变更序、申请按 target/requester 的 created_at+id、好友按 user_low/user_high 的 created_at+对端、拉黑按 owner 的 created_at+blocked；只加速 5.3-5.5 的 keyset/增量查询，不改变已有数据。
- 权限：`syncwave_collaboration_runtime` 对 `relationship_versions` 可 `SELECT/INSERT/UPDATE`，对 `relationship_changes` 仅 `SELECT/INSERT`；不授予 `DELETE/TRUNCATE` 或 DDL。`relationship_changes` 的不可变语义由数据库权限和约束共同保证。
- 无新的 owner 写入实现：5.3-5.5 必须在同一事务内更新版本/追加日志后才允许增量接口；0009 先建表，禁止在本轮对外启用 `/changes` 或 v5 关系 fragment。
- 无回填：两张新表初始为空；既有好友/申请/备注/黑名单继续由当前表和完整快照提供，历史关系不从旧数据伪造变更事件。

## 3. 备份、恢复校验与本地应用

**应用前逻辑备份与隔离恢复**：

- 备份路径：`/root/syncwave-backups/20261218-collaboration-0009-pre/syncwave_collaboration.dump`（目录 700、文件 600）；`pg_dump` exit 0，21,660,147 bytes，SHA-256 `2e8a4966c4ef51c2240b5a9b90793b8f9cf683ae77ccb30b4bef3b4b7098e429`，`sha256sum -c` exit 0；未将 dump/密码写入工作区。
- 恢复到隔离库 `syncwave_collaboration_pre0009_*`：`pg_restore` exit 0；恢复库与原库的迁移清单（0001–0008）、137 个列、37 个索引和全部表行数 COMPARE=MATCH；隔离库已删除，无残留。
- 数据计数在备份前后未变化；原始日志见 [backup-and-restore.log](logs/backup-and-restore.log) 与 [backup-manifest.txt](logs/backup-manifest.txt)。

**应用与部署边界**：

- 以独立 migrator 运行 `cargo run -p syncwave-collaboration --bin collaboration-migrate --locked`，exit 0；本地开发库 `_sqlx_migrations` 从 1..8 变为 1..9（[migrate-0009.log](logs/migrate-0009.log)）。
- 应用后查询：迁移 `1..9`、无外键；新增关系表 2、列 `3,8`、计数 `0,0`、CHECK 7、查询索引 6；runtime 授权检查 `t`；16 张既有表行数与备份前一致，总计索引 37→45；Identity/Collaboration `/health/ready` 和 `/health/live` 均 200（[live-db-state.log](logs/live-db-state.log)、[preserved-counts-check.log](logs/preserved-counts-check.log)、[live-health-after-task.log](logs/live-health-after-task.log)）。
- live Identity、Collaboration、NATS/Redis/PostgreSQL 容器均未重启或切换；本轮只做前向 schema 应用，不部署关系端点代码。

## 4. 真实 PostgreSQL 验证

| 验证 | 结果 | 原始日志 |
|---|---|---|
| `migration_contract`（真实 PG） | **4/4 passed**：当前开发库迁移/重复迁移、隔离新库 0001–0009 全量、0002 旧库升级、0008→0009 关系/房间数据保留与约束/索引/权限、群管理失败回滚 | [cargo-test-collaboration-migration-contract.log](logs/cargo-test-collaboration-migration-contract.log) |
| `schema_contract`（真实 PG） | **1/1 passed**：runtime 约束/角色隔离、0009 合法/非法数据与表权限 | [cargo-test-collaboration-schema-contract.log](logs/cargo-test-collaboration-schema-contract.log) |
| `cargo fmt --all -- --check` | exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| `cargo check --workspace --locked` | exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| `cargo clippy -p syncwave-collaboration --features integration --all-targets --locked -- -D warnings` | **exit 101（既有 lint 失败，不列为通过）**：lib 16 项、lib test 18 项 lint 位于本轮未改动的 `message_accept.rs`/`message_persist.rs`/`message_transfer.rs`/`message_config.rs`/`message_worker.rs`/`service.rs`（too_many_arguments、question_mark、never_loop、needless_borrows 等） | [cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| 测试覆盖点 | `migration_contract` 4 个测试、`schema_contract` 1 个测试；覆盖 0001–0009 全量、写入约束、runtime 表权限、无外键、旧数据保留 | 见上表日志 |
| 数据保留对照 | 16 张既有表行数全部相同；`friend_requests=4048`、`friendships=3645`、`contact_remarks=227`、`user_blocks=270`、`rooms=9367`、`room_pairs=307`、`room_members=68758`、`messages=89523` 等在迁移前后不变 | [preserved-counts-check.log](logs/preserved-counts-check.log) |
| OpenSpec strict/进度 | `openim-im-parity --strict` 与 `im-openim-message-pipeline --strict` 均 valid；任务 5.2 完成后进度 **28/126**（remaining 98），`task_id=36 done=true` | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log) |

说明：这些迁移测试验证 schema/事务/权限和旧数据保留，不等于关系端点业务验收；没有运行关系 API 验收，因为 5.3-5.8 尚未实现。

验收计划用例映射：[REL-MIG-01](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md) 由 `migration_contract` 的当前库重复迁移、隔离新库 0001–0009 全量、0002 旧升级、0008→0009 关系/房间数据保留及备份/恢复/计数比对覆盖；[REL-MIG-02](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md) 由 `schema_contract` 与迁移测试的 owner 负值、双用户、关系/动作、block 备注、备注长度、重复键、缺列、错误类型、runtime `UPDATE/DELETE`/DDL 权限拒绝和 migrator 执行 DDL 覆盖。

## 5. 边界、依赖与未完成事项

- **5.3-5.8 未实现**：申请/好友/黑名单查询、`changes`/`ids` 增量、批量导入/备注更新、同事务 owner 版本写入、事务/并发/隐私/性能和真实 Electron UI 均待后续；新增表为空且无写入者，禁止把 0009 的存在当作增量功能可用。
- **`/v1/sync` 仍为 v4**：任务 2.4/2.5 未完成，关系 `/v1/sync` v5 片段（5.7）及任务 4.9 保持未完成/blocked；本轮未修改同步协议。
- **批量导入**：5.1 冻结的 `POST /v1/contacts/import` 仍要求 Identity 平台管理员内部校验（5.5 前置），当前未实现，端点必须保持不可用。
- **环境**：任务 5.1 的冻结证据与 manifest、4.1-4.8 冻结证据与 manifest 未被改写；本轮未触碰历史 12 个 `ccb` 用户或 Round 22 Push fixture；未提交/推送/归档/部署。任务 3.9 的 64 KiB 内容 + NATS 256 KiB 流上限问题仍 blocked，不在本任务范围。
- **live**：迁移已应用到本地开发库，但 live Collaboration 仍是旧运行二进制；新表/索引不在旧请求路径使用，故本轮不宣称 live 业务行为已切换或通过。后续实现 5.3+ 后需按验收计划集成。

## 6. 结论

任务 5.2 完成：0009 前向迁移已按 5.1 契约实现；先备份/恢复校验后应用到本地开发库，无重启/切换 live。真实 PG 的 migration_contract 4/4、schema_contract 1/1 通过，16 张既有表计数保持、无外键、7 个 CHECK、6 个查询索引和 runtime 最小授权均已验证。本轮结束时 OpenSpec 进度 **28/126**（remaining 98）。5.3-5.8、相关 UI、4.9/4.10 与 `sync v5` 前置仍待后续。

## 7. 证据文件

- 迁移与测试：[0009_relationship_changes.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0009_relationship_changes.sql)、[migration_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/migration_contract.rs)、[schema_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/schema_contract.rs)。
- 备份/应用/查询：[backup-and-restore.sh](logs/backup-and-restore.sh)、[backup-and-restore.log](logs/backup-and-restore.log)、[backup-manifest.txt](logs/backup-manifest.txt)、[check-live-db-state.sh](logs/check-live-db-state.sh)、[live-db-state.log](logs/live-db-state.log)、[compare-preserved-counts.js](logs/compare-preserved-counts.js)、[preserved-counts-check.log](logs/preserved-counts-check.log)、[migrate-0009.log](logs/migrate-0009.log)、[live-health-after-task.log](logs/live-health-after-task.log)。
- 构建/验证：[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[cargo-test-collaboration-migration-contract.log](logs/cargo-test-collaboration-migration-contract.log)、[cargo-test-collaboration-schema-contract.log](logs/cargo-test-collaboration-schema-contract.log)。
- 运行脚本：[run-collaboration-cargo.sh](logs/run-collaboration-cargo.sh)、[run-collaboration-logged.sh](logs/run-collaboration-logged.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[capture.js](logs/capture.js)、[check-links.js](logs/check-links.js)。
- 收口校验：[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
