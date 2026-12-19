# openim-im-parity Phase 6：群组 0010 前向迁移（任务 6.2）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.2。状态：**`0010_openim_groups.sql` 已实现，真实 PostgreSQL 迁移/回填/无外键/权限测试通过，并已应用到本地开发库；6.3-6.11 群组 API/成员增量/UI 未实现；未重启/切换 live，不是群组功能或最终独立验收通过声明。**

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[迁移文件](../../../../../../syncwave-rust/services/collaboration/migrations/0010_openim_groups.sql)、[任务 6.1 证据](../20261218-groups-contract/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 交付内容

- 新增 [0010_openim_groups.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0010_openim_groups.sql)，按 6.1 契约前向扩展：
  - `rooms` 增加 8 列（introduction/ex/group_type/need_verification/look_member_info/apply_member_friend/announcement_updated_at/announcement_updated_by），长度/策略/唯一类型/公告元数据成对/直属房间群字段为空/更新者正数等 9 个 CHECK。
  - `room_members` 增加 6 列（join_source/inviter_user_id/operator_user_id/group_nickname/member_ex/member_acl_version），旧成员 `member_acl_version` 回填为所属房间 `acl_version`，并增加来源/邀请人/正数/长度等 8 个 CHECK。
  - 新表 `group_join_requests`：12 列，status/来源/消息长度/inviter/handled_by/resolved 等 10 个 CHECK，pending 部分唯一索引 `(room_id,user_id)` 与 `(room_id)`，以及群/用户/指定用户查询索引。
  - 新索引 `rooms_type_activity_idx`、`room_members_member_acl_version_idx`；`0010` 总计新增 8 个索引（含 `group_join_requests` 主键）。
  - runtime 对新表仅 `SELECT/INSERT/UPDATE`，无 DELETE/TRUNCATE/DDL；无外键、无 UUID；不修改 0001-0009，不回填消息/关系/被解散群历史，不自动补 owner。
- 更新 [migration_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/migration_contract.rs)：当前开发库 1..10 迁移与重复、fresh 0001..0010 全量、legacy 0001→0010 升级回填、失败 preflight 回滚；新增 0010 列/约束/索引/授权与运行时合法/非法写入断言。
- 更新 [schema_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/schema_contract.rs)：表清单/ID 列覆盖 0010、runtime 下 group profile/member metadata/join request 合法和非法约束、无 DELETE 权限；既有 0001-0009 断言保留。
- 本轮**未改产品业务代码、未新增群组 HTTP API/成员增量实现**；只新增迁移、更新迁移/schema 契约测试与文档。相关端点在 6.3-6.9 实现。

## 2. 备份、恢复与本地库应用

- 应用前使用真实 PostgreSQL 容器对本地开发库生成 custom-format 备份并校验可恢复：
  - 备份路径：`/root/syncwave-backups/20261218-collaboration-0010-pre/syncwave_collaboration.dump`；目录 700/文件 600；21,708,712 bytes；SHA-256 `a43bd2a469ce496b711efcab37ef0c6a0c07037266004e4a00d128c17a4541b3`，`sha256sum -c` exit 0。
  - 恢复到隔离临时库 `syncwave_collaboration_pre0010_*`：`pg_restore` exit 0，迁移版本、行计数、列计数与源库 **COMPARE=MATCH**；临时库已删除，无残留；源库备份前后未变化（`source_counts_unchanged=yes`）。
  - 原始日志：[backup-and-restore.log](logs/backup-and-restore.log)、[backup-manifest.txt](logs/backup-manifest.txt)。
- 以独立 migrator 角色执行 `collaboration-migrate`，exit 0；本地开发库 `_sqlx_migrations` **9→10**（[migrate-0010.log](logs/migrate-0010.log)）。
- 迁移后真实库对账：
  - 18 张既有表行数全部保持：`rooms=9405`、`room_members=68841`、`messages=89523`、`friend_requests=4427`、`friendships=3776`、`contact_remarks=287`、`user_blocks=312`、`relationship_versions=298`、`relationship_changes=858` 等（完整计数见日志）；`group_join_requests=0`。
  - 迁移 **1..10**、FK=0；索引 **45→53**、列 **148→174**；新群字段 `rooms=8/room_members=6/group_join_requests=12` 列、10 个 join request CHECK、8 个新索引、runtime grants=`t`；无残留 `pre0010` 临时库。
  - 对账见 [live-db-state.log](logs/live-db-state.log) 与 [preserved-counts-check.log](logs/preserved-counts-check.log)（比较 `mismatches=0`）。
- Identity/Collaboration 的 `/health/ready`、`/health/live` 均 status 200（[live-health-after-task.log](logs/live-health-after-task.log)）；本轮只应用 schema，未重启/切换任何 live 容器，也未修改 live 数据文件。

## 3. 真实 PostgreSQL 验证

| 验证 | 结果 | 原始日志 |
|---|---|---|
| `migration_contract`（真实 PG，4 个用例） | **4/4 passed**：当前开发库 apply/repeat/1..10、fresh 0001..0010、legacy 0001→0010 升级/回填、0004 preflight 失败回滚 | [cargo-test-collaboration-migration-contract.log](logs/cargo-test-collaboration-migration-contract.log) |
| `schema_contract`（真实 PG，1 个用例） | **1/1 passed**：runtime 约束/角色隔离、0010 合法/非法数据与权限 | [cargo-test-collaboration-schema-contract.log](logs/cargo-test-collaboration-schema-contract.log) |
| 备份/恢复校验 | 生成备份、sha256 校验、隔离库恢复比对全部通过；临时库清理 | [backup-and-restore.log](logs/backup-and-restore.log) |
| 本地库应用 | migrator exit 0；数据库状态与保留计数对账通过 | [migrate-0010.log](logs/migrate-0010.log)、[live-db-state.log](logs/live-db-state.log)、[preserved-counts-check.log](logs/preserved-counts-check.log) |
| 证据一致性检查 | 17 项断言全部 true（迁移结构、日志计数、备份、测试、health、clippy 允许项） | [groups-migration-evidence-check.log](logs/groups-migration-evidence-check.log) |
| `cargo fmt --all -- --check` / `cargo check --workspace --locked` | exit 0 / exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| Clippy | 迁移/schema 测试目标在允许既有 lib lint 分类后 exit 0；未加允许项的 `cargo clippy -p syncwave-collaboration ... migration/schema tests` exit 101，仍是本轮未改动的 lib message_accept/persist/transfer/worker/service 既有 16 项 lint，未计为通过 | [cargo-clippy-migration-tests-allowed.log](logs/cargo-clippy-migration-tests-allowed.log)、[cargo-clippy-migration-tests.log](logs/cargo-clippy-migration-tests.log) |
| OpenSpec | 两个 change strict valid；进度 **35/126**，remaining 91，6.2 done=true（task_id=44），6.1 已勾选，5.7 仍未完成 | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log) |
| 链接/收口 | 见 links-check.log、git-revision.log、worktree-status.log、artifact-sha256.txt | [links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 验收映射与边界

- GRP-MIG-01/02/03 覆盖：0001..0010 全量、9→10 升级、旧成员 ACL 回填、默认值/公告元数据不伪造、旧群/成员/角色/禁言/owner 关系保留、0010 约束负向、0004 preflight 失败回滚、无外键/UUID、索引/列/权限；本地开发库备份/恢复/应用对账见 §2。
- `migration_contract` fresh 额外断言 0010 新表/列/CHECK/索引/授权及运行时合法/非法行；`schema_contract` 在 runtime 角色上覆盖同一约束面；不是仅 SQL/内存测试。
- 本轮**没有**执行 6.3-6.11 的群创建/资料/申请/成员/角色/禁言/审批/同步/推送/UI 验收，也没有新增群组端点。6.1 的 `group_management_integration` 基线未在本轮重跑；6.3-6.7 修改代码时必须按验收计划重跑并更新断言，不能把本迁移测试当作它们通过。
- 6.1 契约要求 6.5/6.6 在所有成员/角色/禁言/成员资料/转让/解散路径维护 `member_acl_version`；0010 只建列并回填旧行，旧代码路径当前仍按列默认值插入，6.5 完成前不得宣称成员增量接口可用。`member_acl_version` 与 `rooms.acl_version` 的后续同步由 6.5/6.6 实现。
- 没有新增 `/v1/sync` v5 群/成员/申请片段；任务 5.7 仍被 2.4/2.5 的 v5 前置阻塞，6.9 同样依赖这些前置。未用本轮 schema 迁移结果冒充 v5。

## 5. 结论与未完成项

任务 6.2 的独立范围已完成：`0010_openim_groups.sql` 已实现并通过真实 PostgreSQL 迁移/回填/约束/权限/无外键验证，备份可恢复，本地开发库已备份后应用且既有 18 张表计数保持；`migration_contract` **4/4**、`schema_contract` **1/1**、fmt/check 通过，新增测试目标 clippy 在允许既有 lib lint 分类后通过。群组功能实现（6.3-6.11）、成员增量读写、真实群 E2E、UI 与独立验收仍未完成；全量 clippy 既有失败继续保留。未提交/推送/归档/部署，未重启/切换 live，未触碰旧 5.x/6.1 证据目录和 manifest。

## 6. 证据文件

- 迁移/测试：[0010_openim_groups.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0010_openim_groups.sql)、[migration_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/migration_contract.rs)、[schema_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/schema_contract.rs)。
- 备份/应用/数据库：[backup-and-restore.sh](logs/backup-and-restore.sh)、[backup-and-restore.log](logs/backup-and-restore.log)、[backup-manifest.txt](logs/backup-manifest.txt)、[migrate-0010.log](logs/migrate-0010.log)、[live-db-state.log](logs/live-db-state.log)、[compare-preserved-counts.js](logs/compare-preserved-counts.js)、[preserved-counts-check.log](logs/preserved-counts-check.log)、[live-health-after-task.log](logs/live-health-after-task.log)。
- 测试/质量：[cargo-test-collaboration-migration-contract.log](logs/cargo-test-collaboration-migration-contract.log)、[cargo-test-collaboration-schema-contract.log](logs/cargo-test-collaboration-schema-contract.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-migration-tests-allowed.log](logs/cargo-clippy-migration-tests-allowed.log)、[cargo-clippy-migration-tests.log](logs/cargo-clippy-migration-tests.log)、[groups-migration-evidence-check.log](logs/groups-migration-evidence-check.log)。
- 运行/收口脚本与日志：[run-collaboration-cargo.sh](logs/run-collaboration-cargo.sh)、[run-collaboration-logged.sh](logs/run-collaboration-logged.sh)、[check-live-db-state.sh](logs/check-live-db-state.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-git.js](logs/collect-git.js)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
