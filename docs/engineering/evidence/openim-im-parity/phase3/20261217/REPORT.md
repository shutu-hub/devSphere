# openim-im-parity Phase 3：消息元数据/选项迁移基础（任务 3.1）

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.1。状态：**任务 3.1 完成**（迁移文件与真实 PostgreSQL 临时/升级库测试通过）；**当前本地业务库尚未执行该迁移**，任务 2.3 也尚未完成。

## 1. 为什么先做 3.1

任务 2.3 要求把扩展消息元数据、`message.ephemeral`、流式帧和 presence 帧实际接入 v5 Gateway/发送路径；这些真实帧的生产与持久化分别依赖消息选项/元数据主链（3.1–3.6）、在线状态（4.7）和流式消息（8.11–8.13）。在这些生产者任务尚未完成时，直接把 2.3 标成完成会变成协议 facade，无法满足“真实双 Gateway 协议/回放”的真实性要求。因此本轮先实现直接阻断消息元数据帧的基础 schema（任务 3.1），任务 2.3 保持未完成；后续仍需完成相关 producer/interop 任务，再回到 2.3 做真实帧/回放验证。

## 2. 本轮变更

- 新增 [0008_openim_message_metadata.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0008_openim_message_metadata.sql)：前向、无外键、无 UUID、无触发器，不修改 0001–0007。
- `messages` 新增 9 列：`sender_platform`（默认 `unknown`）、`options jsonb`、`at_user_id_list bigint[]`、`at_all`、`attached_info`、`ex`、`offline_push_info jsonb`、`client_format_version`（默认 1）、`request_fingerprint_version`（默认 1）。旧行通过默认值兼容。
- 将 DB 级消息内容约束从 8,192 字节扩展到 **65,536 字节**（应用层 `content.rs` 仍保留旧 8,192 校验，留待任务 3.3/8.2 迁移）。
- 新增 `messages` 的 8 个 CHECK 约束，覆盖平台字符串形状、options 对象形状、@ 列表数量上限、附加/扩展字符串大小、offline push info 对象形状、客户端格式版本范围和指纹版本正数。
- 新增三张表：
  - `message_search_documents`：搜索投影（`message_id` 主键、房间/发送者/版本/类型/内容/时间），8 列；按 `(room_id, created_at)` 和 `(sender_id, created_at)` 建索引。
  - `message_search_tasks`：持久索引任务队列（`message_id, message_version, operation` 复合主键；`operation in ('upsert','delete')`），4 列；按 `(created_at, message_id)` 建索引。
  - `message_stream_terminal_tasks`：流式终态可重试任务（消息 ID、房间/发送者/客户端消息 ID、最终内容、基础版本、完成时间、尝试次数、可用时间、错误码等），12 列；按 `(available_at, created_at)` 建索引。
- 新表授予 `syncwave_collaboration_runtime` 的 `SELECT/INSERT/UPDATE/DELETE`，不授予 `TRUNCATE`。函数/检索/worker 逻辑留待任务 3.2–3.6、8.8、8.14；本迁移只建立持久 schema 和索引。
- 更新 [migration_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/migration_contract.rs) 与 [schema_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/schema_contract.rs)，覆盖 0008 迁移、约束、旧数据升级与索引；`schema_contract.rs` 直接向 DB 的旧 8,192 负向值同步改为 65,537（应用层仍在 3.3 前校验 8,192）。

## 3. 验证

环境：WSL `Ubuntu-22.04`、固定 Rust 镜像 digest、真实 PostgreSQL 服务；迁移测试通过 `syncwave_fixture_admin` 创建临时数据库并在测试结束后删除，使用的 DB 凭据只从本地 env 文件传入，未写入证据。本轮**未执行当前业务库的 migration**。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-collaboration --features integration --test migration_contract --locked -- --skip collaboration_migrations_apply_and_repeat_with_migrator_role --test-threads=1` | 3/3 运行测试通过（1 个针对现有业务库 URL 的测试被过滤）；退出码 0 | [migration-contract-tests.log](logs/migration-contract-tests.log) |
| `cargo test -p syncwave-collaboration --lib --locked` | 28/28 通过；退出码 0 | [collaboration-lib-tests.log](logs/collaboration-lib-tests.log) |
| `cargo test -p syncwave-collaboration --features integration --test schema_contract --locked -- --test-threads=1` | 1/1 通过（当前业务库仍是 0007；本次仅作 schema 回归） | [schema-contract-test.log](logs/schema-contract-test.log) |
| `rustfmt --edition 2021 --check`（本次修改的测试文件） | 通过；退出码 0 | [rustfmt-changed-files.log](logs/rustfmt-changed-files.log) |
| `cargo clippy -p syncwave-collaboration --all-targets --features integration --locked -- -D warnings` | **失败**：16 个既有 lib 侧 warning（`message_accept/persist/config/transfer/worker/service` 的 `too_many_arguments`、`needless_borrows_for_generic_args`、`question_mark`、`never_loop`），不在本轮修改文件中 | [cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| 同一 clippy 检查显式 `-A` 上述四个既有 lint 类别 | 通过；退出码 0（确认本轮测试变更没有新增 lint） | [cargo-clippy-collaboration-with-existing-allows.log](logs/cargo-clippy-collaboration-with-existing-allows.log) |

迁移测试实际证明：

- 全新临时库应用 **8/8** 迁移且重复运行是 no-op；`16` 张业务表；外键 `0`、UUID 列 `0`；3 张新表、9 个新 metadata 列、18 个新 CHECK 约束、4 个新索引、runtime DML 授权均存在。
- 实际用 runtime 角色插入 65,536 字节消息及完整 metadata，读回字段正确；只给出旧列时的消息仍可按默认值插入；65,537 字节内容、非法 options/字符串长度/版本/数组数量、非法搜索任务操作、非法流式终态字段均被真实 PG 约束拒绝。
- 搜索投影/任务表与流式终态任务表可插入并被 CHECK/主键约束保护。
- 从 0002-era 旧数据一路升级到 0007 再应用 0008，原有房间/成员/消息行数保持不变；旧消息得到 metadata 默认值；`messages_content_size` 约束改为 65,536；重复应用 0008 失败（forward-only）；无外键。
- `collaboration_migrations_apply_and_repeat_with_migrator_role`（直接指向现有业务库）被有意过滤，因为执行它会把 0008 应用到当前业务库；此外全新库测试已覆盖 migrator 重复运行 no-op。当前业务库仍是旧 schema。

## 4. 未完成/限制

- **业务库未迁移**：当前运行中的 Collaboration/其它服务仍使用 0007 schema 和 v4 代码；只读查询确认业务库 `_sqlx_migrations` 为 1..7、0008 尚未应用（[business-db-migrations.log](logs/business-db-migrations.log)）。0008 将在后续受控迁移窗口（配合代码接线/备份确认）应用；本轮不声称业务库已升级。
- **代码尚未使用新列**：消息接受/请求指纹/选项分类、消息查询字段回传、消息事件与 Push 帧、搜索 worker、流式终态 worker 均未在 3.1 实现；它们分别属于 3.2–3.6、8.8、8.11–8.14。应用内容上限仍为 8,192 字节，DB 上限已放宽到 64 KiB。
- **完整语义未冻结**：options 的 11 个键/合法组合与安全重算由 3.2 冻结；本迁移只保证 `options` 为 JSON object。搜索分词/FTS 索引和 worker claim/retry 字段由 8.1/8.8/8.14 细化；本迁移提供持久投影/队列/终态任务基表。
- **任务 2.3 仍未完成**：v5 message/ephemeral/stream/presence 帧的真实 producer、真实双 Gateway 回放与排序/错误验证仍需后续任务；不使用 mock/内存替身替代，也不把本轮迁移当作 v5 帧验证。
- clippy 既有 warning 保留，将在触碰对应消息主链文件的任务中处理；本轮未修改这些源文件。
- 未提交、未推送、未归档，未执行生产部署或当前业务库数据写入。

## 5. 校验与进度

- `openspec validate openim-im-parity --strict` 通过（`Change 'openim-im-parity' is valid`，退出码 0）；任务进度 10/126（剩余 116，state=ready），任务 3.1 已勾选。见 [openspec-validate.log](logs/openspec-validate.log)。
- 12 个相关文档（含本轮报告与更新后的 Collaboration README）的 Markdown 相对链接全部存在（最终数量见日志）。见 [links-check.log](logs/links-check.log)。
- 本轮工作树迁移、测试、文档和命令日志哈希见 [artifact-sha256.txt](logs/artifact-sha256.txt)。

## 6. 结论

任务 3.1 的 Collaboration 前向 schema 基础已实现并在真实 PostgreSQL 临时库/旧数据升级路径上验证：8 条迁移完整应用，消息 metadata/options/指纹/64 KiB 约束、搜索投影与任务队列、流式终态任务表均带必要约束/索引且无外键，旧数据保持。当前业务库迁移和上层消息代码接线留待后续任务；任务 2.3 及完整 v5 帧验证仍是未完成状态。
