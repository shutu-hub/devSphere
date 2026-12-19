# openim-im-parity Phase 8：消息搜索投影、持久任务 Worker 与重建（任务 8.8）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.8（task_id=70）。状态：**消息搜索派生投影、durable task Worker、重试状态、重建工具和迁移 0012 回填已实现，并通过真实隔离栈验证**。OpenSpec 进度 **69/126**（remaining 57，task_id=70 done=true）。该证据是实现者自测，不替代未参与实现的最终独立验收；无新 workspace 依赖、无 mock、无 live 切换、未提交/推送/归档/部署。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- **迁移 0012**：[0012_openim_message_search_worker.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0012_openim_message_search_worker.sql) 为 `message_search_tasks` 增加 `attempts`、`available_at`、`last_error_code`、`updated_at` 四列，2 个 CHECK 与 `message_search_tasks_available_idx`，并在同一前向迁移内为全部当前最终 `messages` 写入当前版本任务（`recalled_at IS NULL` → `upsert`，否则 → `delete`）；已有同键任务由 `ON CONFLICT` 保留。迁移不新增表、外键、UUID、触发器，也没有旧版本兼容分支。
- **Worker**：[message_search.rs](../../../../../../syncwave-rust/services/collaboration/src/message_search.rs) 与 [search_worker.rs](../../../../../../syncwave-rust/services/collaboration/src/bin/search_worker.rs) 新增真实 `collaboration-search-worker`。Worker 以 `FOR UPDATE SKIP LOCKED` 按 `available_at/created_at` 顺序消费 durable task，在单事务内更新投影并删除任务；失败回滚任务事务后记录 `attempts/last_error_code` 与有界指数退避。Worker 只连接 Collaboration PostgreSQL runtime 角色，不依赖 Redis/NATS/Identity/Files，不修改权威 `messages`。
- **投影语义**：`message_search_documents.content` 保存提取后的可搜索文本而非原 JSON：普通文本原样；JSON 递归提取字符串值（键和数字不索引）；文件/媒体类仅取 `file_id` 等受控字符串，不读取对象字节；`stream` 只在规范 `end=true` 终态版本后提取 `type`/`content`/拼接后的 `packets`，`end=false` 初始流消息不投影。文档写入使用 `message_version` 守卫，旧版本任务不会覆盖新版本；`operation=delete`、`recalled_at` 已置位或消息缺失会删除投影；任务版本领先于消息版本的暂态状态记录 `message_search_version_pending` 后重试。
- **重建**：[search_rebuild.rs](../../../../../../syncwave-rust/services/collaboration/src/bin/search_rebuild.rs) 新增真实 `collaboration-search-rebuild`。它在单事务内删除无对应消息的孤儿任务/投影，按当前最终 `messages` 重新入队，并在 `ON CONFLICT` 时重置 attempts/available_at/last_error_code；不新增 HTTP 管理端点，不改消息表。
- **配置**：[message-search.env.example](../../../../../../syncwave-rust/deploy/config/message-search.env.example) 记录 runtime PostgreSQL URL、poll 与 retry base；[Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml) 注册两个二进制与真实 ignored E2E 测试。
- **范围边界（实现时明确）**：8.8 只交付投影/队列/Worker/重建/迁移回填；搜索查询 API、权限/分页/错误映射仍为 8.9，查询性能/EXPLAIN/重建时限仍为 8.10。当前既有撤回路径尚未写入删除任务（用户删除/物理删除亦未实现）；Worker 已支持 `delete` 任务，迁移 0012 会为既有 recalled 行生成删除任务，未来撤回/删除/清除生产端接线与读穿仍由 8.6/8.7 完成。

## 2. 真实环境

- 隔离网络 `syncwave-jw-isolated`；基座为隔离 MinIO、Redis 7.4.11、Identity；任务开始时重建隔离 PostgreSQL 17.11 容器 `syncwave-jw-regression-113-postgres`（全新 `syncwave_files`/`syncwave_collaboration`、runtime/migrator 角色、Files 3 个与 Collaboration **12 个**迁移）、NATS 2.11.17 容器/卷（16 个消息分片/48 个 consumers）和真实 Files server，初始 `files_rows=0`、`file_references=0`、`outbox_pending=0`。最终启动日志见 [start-stack.log](logs/start-stack.log)（`collaboration_migrations=12`，exit 0）。
- 最终验证在重建后的 113 栈上执行；真实 `collaboration-search-worker`、`collaboration-search-rebuild` 为测试子进程，使用真实 runtime PostgreSQL 角色；`message_search_worker_e2e` 用 runtime SQL 播种当前最终消息和 durable task（8.11/8.13/8.14 已独立覆盖真实发送→接受→worker 持久化→搜索任务写入），再启动真实 Worker/重建进程。没有 Redis/NATS/内存替身替代投影事务。
- 环境版本与二进制哈希见 [environment.log](logs/environment.log)：PostgreSQL 17.11、NATS 2.11.17、Redis 7.4.11、MinIO RELEASE.2025-07-23T15-54-02Z；记录 identity/files-server/`collaboration-search-worker`/`collaboration-search-rebuild`/`collaboration-migrate` SHA-256。`social-it`/`syncwave-social-it` 保持运行未触碰，live `syncwave-s1-*` 保持 `Exited (255)`；验证后快照见 [environment-posttest.log](logs/environment-posttest.log)，停止记录见 [stop-isolated-message-search-stack.log](logs/stop-isolated-message-search-stack.log)（113 与基座隔离容器均 `Exited (0)`，exit 0）。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 搜索 Worker/重建真实 E2E | `message_search_worker_e2e`（ignored 显式运行）：**1 passed / 0 failed**，0.69s；marker：`search_worker_e2e=ok room_id=651108012441738576 projected=5 stream_final=true recall_delete=true recall_upsert=true stale_skipped=true retry_attempts=1 retry_after_restart=true rebuild_enqueued=7 tasks=0 orphan_removed=true document_count=5` | [cargo-search-worker-e2e.log](logs/cargo-search-worker-e2e.log) |
| 真实 PostgreSQL 迁移契约 | `migration_contract`：**5 passed / 0 failed**（含新增 `message_search_0012_backfills_current_messages_and_adds_retry_state`，真实临时库 0001→0012 迁移回填/保留既有任务/新列与约束/索引/runtime 更新） | [cargo-migration-contract.log](logs/cargo-migration-contract.log) |
| Schema 契约 | `schema_contract`：**1 passed / 0 failed** | [cargo-schema-contract.log](logs/cargo-schema-contract.log) |
| Collaboration unit | `cargo test -p syncwave-collaboration --lib --locked`：**65 passed / 0 failed**，含新增普通文本/递归 JSON/文件身份/stream 终态与重试退避测试 | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| 8.14 终态回归 | `message_stream_terminal_e2e`：**1 passed / 0 failed**，7.93s；真实 server/terminal Worker 在 12 迁移上继续写入搜索任务并终态收敛 | [regression-8.14-terminal-e2e.log](logs/regression-8.14-terminal-e2e.log) |
| 静态检查 | Collaboration 二进制构建、`cargo check --workspace --locked`、5 个实现/测试文件 Rustfmt、Collaboration `clippy --features integration --tests --locked` 均 exit 0；clippy 保持既有 Collaboration lib 19 个及其他既有测试警告，本任务搜索/Worker/测试代码无新增警告 | [build-collaboration-bins.log](logs/build-collaboration-bins.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[task-files-rustfmt-check.log](logs/task-files-rustfmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| OpenSpec | 进度 **69/126**（remaining 57，task_id=70 done=true）；`openim-im-parity` 与 `im-openim-message-pipeline` strict validate exit 0 | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |

- 包级 `cargo fmt -p syncwave-collaboration -- --check` 观察值见 [cargo-fmt-packages-observed.log](logs/cargo-fmt-packages-observed.log)：exit 1，差异仅来自未由本任务修改的 `syncwave-rust/services/collaboration/src/stickers.rs` 与 `syncwave-rust/services/collaboration/tests/message_pipeline_v5_e2e.rs`；任务触及的 5 个实现/测试 Rust 文件单独 Rustfmt exit 0（`lib.rs` 只增加一行 `pub mod message_search;`，未出现在包级 fmt 差异中）。本任务不修改这两个无关文件，也不把观察差异写成通过。
- 相对链接/秘密扫描/证据一致性检查见 [links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[message-search-evidence-check.log](logs/message-search-evidence-check.log)；证据清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。

## 4. 真实验证覆盖细节

- **迁移回填**：在临时 PostgreSQL 库依次应用 0001→0011，播种 active 消息（其中一条已有同版本 `upsert` 任务）、另一条 active 消息和一条 current version 的 recalled 消息，再应用 0012；断言所有任务分别为现有 upsert、回填 upsert、回填 delete，attempts=0、last_error_code=NULL、时间字段非空，迁移重复应用不篡改既有任务；新列/2 CHECK/可用索引存在，runtime 角色能更新重试字段。测试不修改主验证库。
- **Worker E2E**：在 113 主库播种 7 条当前最终消息和 durable tasks，覆盖：`text/plain`（含中文）、canonical `file` JSON（只提取身份字符串）、open stream（不投影）、final stream（提取 type/content/拼接 packets）、active→recalled 的 delete 任务与 recalled 状态下的 upsert 任务、message.version 大于任务版本的陈旧任务、message.version 小于任务版本的版本待定重试。真实 Worker 进程处理后校验：5 个投影文档及精确内容、未完成/已撤回/陈旧版本无投影、真实版本待定重试 attempts=1 与 `message_search_version_pending`；随后杀死 Worker、修复消息版本、断言任务仍在、重启 Worker 并完成投影；再清除派生文档、播种孤儿文档/任务，运行真实 `collaboration-search-rebuild`（`search_rebuild_enqueued=7`），重启 Worker 后 7 个任务全部消费、5 个 active current 文档恢复、孤儿移除、目标房间文档计数=5，权威 `messages` 内容/version 未被 Worker 修改。
- **8.14 回归**：真实 server + `collaboration-stream-terminal` 在 12 迁移数据库上执行结束/超时/worker 重启/真实版本冲突重试/Redis 状态键丢失恢复；终态事务的 `message_search_tasks` upsert/delete 与新列默认值工作正常，Collaboration unit 65/65 同步通过。
- 所有数据库断言为真实 PostgreSQL SQL；Worker 与重建工具为真实二进制进程；未使用 mock、内存队列、SQLite 或固定成功返回。

## 5. 证据入口

- 代码：[message_search.rs](../../../../../../syncwave-rust/services/collaboration/src/message_search.rs)、[search_worker.rs](../../../../../../syncwave-rust/services/collaboration/src/bin/search_worker.rs)、[search_rebuild.rs](../../../../../../syncwave-rust/services/collaboration/src/bin/search_rebuild.rs)、[0012 迁移](../../../../../../syncwave-rust/services/collaboration/migrations/0012_openim_message_search_worker.sql)、[lib.rs](../../../../../../syncwave-rust/services/collaboration/src/lib.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml)。
- 测试：[message_search_worker_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_search_worker_e2e.rs)、[migration_contract.rs](../../../../../../syncwave-rust/services/collaboration/tests/migration_contract.rs)（新增 0012 helper/回填测试）；新增单元测试位于 `message_search.rs::tests`。
- 配置：[message-search.env.example](../../../../../../syncwave-rust/deploy/config/message-search.env.example)。
- 环境/验证脚本：[start-isolated-message-search-stack.sh](scripts/start-isolated-message-search-stack.sh)、[stop-isolated-message-search-stack.sh](scripts/stop-isolated-message-search-stack.sh)、[run-search-worker-tests.sh](scripts/run-search-worker-tests.sh)、[run-search-migration-tests.sh](scripts/run-search-migration-tests.sh)、[run-search-server-regression.sh](scripts/run-search-server-regression.sh)、[check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[probe-environment.sh](scripts/probe-environment.sh)、[run-with-log.sh](scripts/run-with-log.sh)。
- 原始日志：见上表；另有 [final-validation-driver.log](logs/final-validation-driver.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)、[start-stack.log](logs/start-stack.log)、[stop-isolated-message-search-stack.log](logs/stop-isolated-message-search-stack.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
- 校验工具：[check-links.js](logs/check-links.js)、[check-secrets.js](logs/check-secrets.js)、[validate-openspec.js](logs/validate-openspec.js)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-git.js](logs/collect-git.js)、[collect-worktree.js](logs/collect-worktree.js)。

## 6. 边界与残余

- 搜索 API、真实权限/分页/错误映射与 `search_unavailable` 仍属 8.9；真实语料查询/重建性能、EXPLAIN、索引大小和延迟预算仍属 8.10。本任务只验证投影与 Worker，不声称搜索端到端完成。
- `recalled_at`/delete 任务在当前 Worker 中已正确清除投影，且迁移 0012 为既有 recalled 行生成删除任务；但现有撤回接口、未来用户删除/物理删除/清除路径的**生产端任务写入**尚未接线，留待 8.6/8.7；因此本任务不声称删除/撤回的完整搜索读穿已通过。
- Worker 失败按有界指数退避持续重试（无独立搜索 DLQ、最大尝试次数或人工终止）；索引丢失通过 `collaboration-search-rebuild` 重建。重建当前为整库工具，无 8.10 性能门槛或新的 HTTP 管理入口。
- 搜索文本提取采用“普通文本原样、JSON 字符串值递归、stream 仅终态 content+拼接 packets”的最终实现语义；`message_search_documents.content` 因而是投影检索文本，不是原始 message content；查询 API 8.9 必须按此读取并使用消息表返回真实 MessageView。8.9 仍必须证明大小写折叠/子串匹配和权限过滤的对外语义。
- 未在 500 成员/50 发送者/长语料上运行搜索性能/容量测试，未新增客户端 UI，未执行最终独立验收；无数据库数据清理、无旧版本兼容、无 live 重启/切换。

## 7. 结论

任务 8.8 规定的消息搜索投影、持久索引任务队列/Worker、重试状态、重建工具和迁移 0012 回填已实现，并通过真实隔离栈的迁移、Worker/重建 E2E、schema/unit 与 8.14 回归验证。结论仅限 8.8 范围；8.9 搜索 API/权限/分页、8.10 性能预算、8.6/8.7 删除/撤回完整搜索联动及最终独立验收仍未完成。
