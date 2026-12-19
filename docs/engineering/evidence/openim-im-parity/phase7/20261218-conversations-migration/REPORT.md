# openim-im-parity Phase 7：会话 0011 前向迁移与真实 PostgreSQL 回填验证（任务 7.2）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 7.2。状态：**7.2 迁移已实现并通过真实 PostgreSQL 迁移/回填/约束/无外键/备份恢复验证；会话读写端点、同步与 UI 仍属 7.3-7.9，未实现**。本轮未修改 0001-0010，无新表/索引/FK/UUID/触发器；无 mock；未应用或重启 live；未提交/推送/归档/部署。

关联：[会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- 新增 [0011_openim_conversations.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0011_openim_conversations.sql)：`room_members` 增加 `recv_msg_opt,attached_info,is_private_chat,ex,is_msg_destruct,msg_destruct_time,latest_msg_destruct_time,min_seq,hidden,hidden_through_seq` 10 列；新增 8 个 CHECK（0..2 接收选项、4096 字节附加/扩展、0..2592000 秒保留窗口、开启窗口约束、非负边界、`last_read_seq >= min_seq`）；扩展 `user_control_events` 的事件类型 CHECK 允许 `conversation.changed`。既有行取列默认值，不重写 `join_seq/last_read_seq/pinned/preferences_version` 及房间/消息/关系/文件数据。
- 更新真实 PostgreSQL 测试：[migration_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/migration_contract.rs) 增加 `MIGRATION_0011`、0011 新列/默认值/约束/runtime 列权限/active pair 唯一索引检查、fresh 11 个迁移、legacy 0001→0011 默认回填与重复 active 成员拒绝、重复迁移前瞻错误、无外键断言；[schema_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/schema_contract.rs) 增加 0011 默认值、8 个约束、约束负向、active pair 唯一索引与事件类型检查。测试名 `fresh_database_migrates_all_eleven_migrations_with_runtime_and_migrator_roles` 更新为 11 个迁移。
- 同步更新契约/验收/设计/README/程序计划的 7.2 状态与证据链接；不实现会话设置、已读、清除、隐藏、保留清理、内部 owner/推送候选或 `/v1/sync` v5 会话片段。

## 2. 环境与备份

- 使用隔离栈 `syncwave-jw-isolated` 的 `syncwave-jw-postgres`（真实 PostgreSQL 17）；该容器在任务前为 `Exited (0)`，仅为本轮启动，结束后恢复停止；未操作/重启/切换 live（live `syncwave-s1-*` 仍为 `Exited (255)`），未使用 mock/内存替身/SQLite。证据见 [environment.log](logs/environment.log)。
- 迁移前逻辑备份：`/root/syncwave-backups/20261218-collaboration-0011-pre/syncwave_collaboration-0011-pre.dump`，SHA-256 `d1748ee6993919de1e82cc27ec06d60715a97e28d98685fad0eb59b43c57b424`。使用 `syncwave_fixture_admin` 在临时库恢复并比对：19 张业务表行数全部一致，备份迁移版本为 1..10；见 [backup-restore-verify.log](logs/backup-restore-verify.log)。恢复验证在迁移应用前进行，备份保留用于恢复；不覆盖 live。
- 测试运行于固定 Rust 镜像，真实 `migration_contract`（fresh/重复/升级/回填）与 `schema_contract`（runtime 角色）；凭据从忽略的本地 env 文件读取，未写入证据。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| `migration_contract`（真实 PostgreSQL） | **4 passed / 0 failed**：开发/隔离库重复迁移、fresh 11 个迁移、0001→0011 升级默认值、active pair 唯一、约束/权限/无外键 | [cargo-migration-contract.log](logs/cargo-migration-contract.log) |
| `schema_contract`（真实 PostgreSQL/runtime） | **1 passed / 0 failed**：新列默认值、8 个 CHECK、负向约束、active pair 唯一索引、事件类型、runtime 权限 | [cargo-schema-contract.log](logs/cargo-schema-contract.log) |
| 迁移后隔离库 | 已应用到隔离 `syncwave_collaboration`：`_sqlx_migrations` 1..10→1..11、列 174→184、索引 53 不变、19 张业务表行数保持、FK=0、90993 个成员行默认值、active_pair_unique=1 | [db-after-migration.log](logs/db-after-migration.log) |
| 备份/恢复 | 迁移前备份可恢复到临时库，19 张业务表计数与当前一致；恢复库迁移版本 1..10，当前 1..11 | [backup-restore-verify.log](logs/backup-restore-verify.log) |
| 格式/静态检查 | `cargo fmt --all -- --check`、`cargo check --workspace --locked` 均 exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| 证据一致性检查 | **13/13** | [conversation-migration-evidence-check.log](logs/conversation-migration-evidence-check.log) |
| OpenSpec | 两个 change strict valid；进度 **48/126**（remaining 78，task_id=55 done=true，7.2 已勾选，7.3-7.9 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| Markdown 相对链接 | 2128 条全部存在（84 个文件） | [links-check.log](logs/links-check.log) |
| Git / 工作树 / 证据清单 | 分支/HEAD、目标文件状态与 SHA-256 清单 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 限制与边界

- 本轮只完成 7.2 的前向迁移与真实 PG 验证。7.3-7.9 的会话读面/列表/排序/全量/增量/owner/批量、设置、已读、清除、隐藏、保留清理、内部推送候选、`/v1/sync` v5 会话片段和 UI 均未实现；例如 `update-all`、`conversation.changed` 的实际写入路径、保留清理任务均仅冻结在契约中，不能从本次迁移推断完成。
- 本轮没有在 live 应用 0011、没有重启/切换 live；未在 live 数据库执行迁移/备份恢复。隔离库只完成迁移与 schema 验证，未启动 7.3+ 的 HTTP/sync/worker 或 UI 端到端。
- 测试用真实 PostgreSQL 的 `syncwave_fixture_admin`/migrator/runtime 角色和真实迁移器；备份/恢复验证是临时库恢复比对，不是生产回滚演练。7.2 的最终验收仍需由未参与实现的新独立 Agent 基于新 revision 复核；通过不授权提交/推送/归档/部署。
- 迁移前状态：版本 10、列 174、索引 53、FK=0；迁移后列 184、索引 53、FK=0。列增量与契约一致（+10），未新增索引/表；既有 90993 个成员行默认值均满足契约。当前隔离 PG 已停止，未留下测试使用的运行中服务（测试临时库由测试清理；备份文件保留在 `/root/syncwave-backups`）。

## 5. 主要文件

- [0011_openim_conversations.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0011_openim_conversations.sql)、[migration_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/migration_contract.rs)、[schema_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/schema_contract.rs)
- [会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮脚本与原始日志见本目录 `scripts/`、`logs/`。
