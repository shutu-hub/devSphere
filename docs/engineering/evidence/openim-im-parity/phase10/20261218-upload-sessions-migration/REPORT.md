# openim-im-parity Phase 10：Files 上传会话 0003 前向迁移与真实 PostgreSQL 验证（任务 10.2）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 10.2。状态：**10.2 迁移与真实 PostgreSQL 验证已完成；10.3-10.7 对象 API、真实 MinIO 与后续验收未实现**。本轮未改 0001/0002、未应用或重启 live、无 mock；未提交/推送/归档/部署。

关联：[对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[Files 服务说明](../../../../../../syncwave-rust/services/files/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- 新增 [0003_object_upload_sessions.sql](../../../../../../syncwave-rust/services/files/migrations/0003_object_upload_sessions.sql)：
  - 新增 `file_upload_sessions` 表：`upload_id` 主键、`file_id`、`owner_id`、`purpose`、`mode`、`idempotency_key`、`request_fingerprint`、`storage_upload_id`、`declared_size`、`part_size`、`part_count`、`state`、`expires_at`、`created_at`、`updated_at` 共 15 列；`created_at/updated_at` 默认 `now()`，`storage_upload_id/part_size/part_count` 可空。
  - 9 个 CHECK：正数 ID、四种 purpose、`multipart|form`、`open|completed|aborted|expired|failed`、`idempotency_key` 1..64 字节、64 位小写 hex 请求指纹、`declared_size > 0`、multipart 必须带非空 MinIO upload ID 且 form 必须为空、multipart 必须带正 `part_size` 与 `part_count` 且 form 两者必须为 NULL。
  - 唯一约束 `(owner_id, idempotency_key)` 与 `(file_id)`；`(state, expires_at, upload_id)` GC/过期扫描索引；runtime 角色仅获得 `SELECT/INSERT/UPDATE/DELETE`，无 TRUNCATE/REFERENCES/TRIGGER；无外键、无 UUID、无触发器，未修改已应用的 0001/0002，也未改写 `files`/`file_references` 行。
  - 契约 10.1 的建议字段没有请求指纹；10.2 落地时补充 `request_fingerprint`，由 10.3 对 mode/purpose/name/size/content_type 的规范化请求计算 SHA-256 hex。这样在 multipart 完成后仍能判别同一 `(owner_id, idempotency_key)` 的 payload 冲突，且不在会话表复制 name/MIME/URL/object key。已同步修订契约 §5 与新增 §8 状态，不改变契约其他语义。
- 更新真实 PostgreSQL 测试：
  - [migration_contract.rs](../../../../../../syncwave-rust/services/files/tests/migration_contract.rs) 增加 0003 常量/schema 验证 helper 与升级用例：
    - 开发/隔离库对 migrator 重复迁移（`_sqlx_migrations` 1,2,3、3 张业务表、3 个 runtime DML grant、索引与 CHECK/UNIQUE/PK/runtime 权限断言）；
    - fresh 临时库应用 3 个迁移、重复执行 no-op、runtime 在 files 与 upload sessions 上 DML 成功、runtime 不能 DDL；
    - `files_0003_upgrade_preserves_uploading_ready_rows_and_references`：只应用 0001/0002 并写入旧 uploading/ready 文件与 message/moment 引用，再应用 0003，逐字段比较 `files` 与 `file_references` 前后内容一致、`file_upload_sessions` 为 0、无外键、重复 0003 被拒绝、runtime 可新写入会话且无 FK 阻塞孤儿会话。
  - [schema_contract.rs](../../../../../../syncwave-rust/services/files/tests/schema_contract.rs) 扩展为 3 张表、15 个上传会话列、9 个 CHECK 名称与断言、`(owner_id, idempotency_key)`/`file_id` 唯一索引、`file_upload_sessions_gc_idx`、runtime 3 表 DML 授权、无 FK/UUID/触发器；并覆盖 multipart/form 正例、重复 owner-key/file_id、非法 purpose/mode/state、size 0、空/超长幂等键、非法指纹、multipart/form 句柄与分片字段互斥、0 ID、孤儿会话、runtime 不能 TRUNCATE。

## 2. 环境与备份

- 使用隔离栈 `syncwave-jw-isolated` 的 `syncwave-jw-postgres`（真实 PostgreSQL 17）；该容器在任务前为 `Exited (0)`，仅为本轮启动，结束后恢复停止；live `syncwave-s1-*` 容器全为 `Exited (255)`，未重启/切换；并行运行中的 `social-it-*`/`syncwave-social-it-*` 栈未操作。证据见 [environment.log](logs/environment.log)。
- 迁移前逻辑备份：`/root/syncwave-backups/20261218-files-0003-pre/syncwave_files-0003-pre.dump`，SHA-256 `0a7385aa6c7e5d770daecf2a15814e7389c923b480ee37798df9cc6db9c05265`；用 `syncwave_fixture_admin` 恢复到临时库并比对，`files=104140`、`file_references=3426` 与当前一致，备份迁移版本为 1；见 [backup-pre-migration.log](logs/backup-pre-migration.log) 与 [backup-restore-verify.log](logs/backup-restore-verify.log)。
- 测试运行于固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:7768...`，使用真实 migrator/runtime/fixture_admin 角色与真实 PostgreSQL 库；凭据从被忽略的本地 env 文件读取，未写入证据。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| `migration_contract`（真实 PostgreSQL） | **3 passed / 0 failed**：隔离库重复迁移/fresh 3 迁移/0001→0003 升级保留既有行与引用/重复 0003 拒绝/约束与 runtime 权限 | [cargo-migration-contract.log](logs/cargo-migration-contract.log) |
| `schema_contract`（真实 PostgreSQL/runtime） | **1 passed / 0 failed**：3 表、15 列、CHECK 负向、唯一/GC 索引、runtime DML 与无 TRUNCATE、无 FK/UUID/触发器 | [cargo-schema-contract.log](logs/cargo-schema-contract.log) |
| 迁移后隔离库 | `_sqlx_migrations` 1,2,3；列 26→41；索引 6→10；FK=0；upload sessions 15 列/9 CHECK/2 UNIQUE/GC 索引=1/runtime DML=true；`files=104140`、`file_references=3426` 保持不变、`file_upload_sessions=0` | [db-after-migration.log](logs/db-after-migration.log) |
| 迁移前备份/恢复 | 备份 SHA-256 记录、临时库恢复计数与当前一致、备份版本 1 | [backup-pre-migration.log](logs/backup-pre-migration.log)、[backup-restore-verify.log](logs/backup-restore-verify.log) |
| 格式/静态检查 | Files scoped `cargo fmt --check`、`cargo check --workspace --locked` 均 exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| 证据一致性检查 | **12/12** | [upload-sessions-evidence-check.log](logs/upload-sessions-evidence-check.log)、checker 脚本 [check-upload-sessions-evidence.js](logs/check-upload-sessions-evidence.js) |
| OpenSpec | 两个 change strict valid；进度 **58/126**（remaining 68，task_id=93 done=true，10.2 已勾选，10.3-10.7 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| Markdown 相对链接 | 全部存在（含本轮新增/修改文档与证据） | [links-check.log](logs/links-check.log) |
| Git / 工作树 / 证据清单 | 分支/HEAD、目标文件状态与 SHA-256 清单 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 限制与边界

- 本轮只完成 10.2 的数据库迁移、schema 与真实 PostgreSQL 验证。**10.3-10.7 未实现**：对象 HTTP API、Files store 的上传会话写入/读取/状态迁移路径、真实 MinIO multipart/form/sign/complete、access URL/redirect、对象授权与 GC、消息附件引用绑定、既有 Files 回归、MinIO 故障/重启/取消/过期验收都不在本轮结果内；当前 Files server/worker 尚未消费 `file_upload_sessions`，不能从本轮迁移推断对象能力可用。
- 本轮未运行完整 `syncwave-files --features integration` 套件（MinIO/Identity/NATS 等用例需要对应运行栈；当前只启动了隔离 PostgreSQL，并行运行的其他栈未操作），也未运行 clippy/性能/EXPLAIN/独立验收；10.2 不以既有 Files 证据替代最终 10.x 验收。
- 10.2 的 `request_fingerprint` 是相对 10.1 建议字段的补充，已同步契约与程序/任务/证据文档；其具体客户端请求规范化算法与服务端实现由 10.3 落地并验证。
- 工作区存在其他并发会话的未提交改动（例如 Web/Social 相关文件）；本证据只绑定本轮 Files 迁移、测试与文档范围，不声明这些并行改动已通过验证。隔离 `syncwave_files` 已从迁移前版本 1 应用 0002/0003 到版本 3（仅隔离开发/测试库，不是 live；迁移前备份已保留用于恢复）。
- 10.2 是真实依赖实现者自测，不是最终独立验收；通过不授权提交、推送、归档、部署、切 live 或清理数据。

## 5. 主要文件

- [0003_object_upload_sessions.sql](../../../../../../syncwave-rust/services/files/migrations/0003_object_upload_sessions.sql)、[migration_contract.rs](../../../../../../syncwave-rust/services/files/tests/migration_contract.rs)、[schema_contract.rs](../../../../../../syncwave-rust/services/files/tests/schema_contract.rs)
- [对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[Files README](../../../../../../syncwave-rust/services/files/README.md)
- 本轮脚本与原始日志见本目录 `scripts/`、`logs/`。
