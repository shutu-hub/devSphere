# openim-im-parity Phase 8：消息搜索性能预算、GIN 索引与重建时延（任务 8.10）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.10（task_id=72）。状态：**搜索性能预算、折叠 gram GIN 索引、12 个真实 EXPLAIN、真实 1/5/10 并发查询、投影重建与索引重建时延已实现并在全新真实隔离栈上通过自测**。OpenSpec 进度 **71/126**（remaining 55，task_id=72 done=true）。该证据是实现者自测，不替代未参与实现的最终独立验收；未创建 `pg_trgm` 扩展、未新增表/外键/触发器/依赖、无 mock、无 live 切换、未提交/推送/归档/部署。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- **迁移 0013**：新增 [0013_openim_message_search_grams.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0013_openim_message_search_grams.sql)。`syncwave_search_fold(text)` 在 PostgreSQL `lower()` 后执行与 8.9 相同的 24 个常见 full-fold 展开；`syncwave_search_document_grams(text)` 返回折叠文本的去重 1/2/3-gram `text[]`；`syncwave_search_query_grams(text)` 对折叠后长度 ≤2 的查询返回整串，否则返回去重 trigram 数组。三函数为 `LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE`，撤销 PUBLIC EXECUTE 并仅授予 `syncwave_collaboration_runtime`。建立 `message_search_documents_grams_idx`：`USING GIN (public.syncwave_search_document_grams(content))`。迁移不创建扩展（不依赖 `pg_trgm`）、新表、外键、触发器或 UUID，不重写既有投影。
- **查询改写**：[message_search_query.rs](../../../../../../syncwave-rust/services/collaboration/src/message_search_query.rs) 的 `MESSAGE_SEARCH_SQL` 增加 `WITH matched AS MATERIALIZED` 候选 CTE，先按内容类型/可选房间、`syncwave_search_document_grams(d.content) @> syncwave_search_query_grams($8)` 与折叠 `strpos` 取精确候选，再连接权威 `messages`/`rooms`/`room_members` 执行版本/类型、active 房间/成员、`room_seq > GREATEST(join_seq,min_seq)`、撤回、黑名单过滤，继续按 `(created_at DESC,id DESC)` 排序、`limit+1` 和 `ms1` 游标返回。物化 CTE 是必要的：校准中真实查询在“调用者加入全部 9,007 房间”的 high-fanout 成员分布下，无 CTE 时 PostgreSQL 选择扫描 room_members/messages 并按主键逐条读取投影（校准计划实际约 200ms），未命中 grams GIN；物化候选 CTE 后 12 个形状均命中索引。最终语义、排序、分页和错误映射与 8.9 一致；没有 OFFSET。
- **测试结构**：[message_search_performance_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_search_performance_e2e.rs) 拆成两个显式 ignored 测试。第一个真实清理/播种基准语料，启动真实 `collaboration-search-rebuild` 与一个真实 `collaboration-search-worker`，等待 80,128 文档且任务归零，随后执行真实 `REINDEX INDEX CONCURRENTLY`；第二个注册真实 Identity 用户、以真实 runtime role 加入基准房间、执行 `ANALYZE room_members`，启动真实 `collaboration-server`，对 12 个形状做结果校验/预热/`EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，再在 1/5/10 并发下各执行 2,400 次真实 HTTP 查询并采资源。测试由 [run-final-validation.sh](scripts/run-final-validation.sh) 在真实 115 栈上执行；没有 mock、内存搜索替身或固定成功结果。
- **语料**：真实 PostgreSQL 中播种 **9,007 房间、80,128 消息**，其中 72,116 条 `text/plain`、8,012 条 `custom` JSON（每条消息唯一 ID/room_seq/client_msg_id，文本包含可控频率的 `rareterm`/`commonterm`/`同频`/`Straße`/`commonword`/`qz`/`Ω` 和 token；每个房间 1 个 owner + 7 个成员）。查询测试的真实用户加入全部基准房间后基准成员为 81,063；运行后整个栈为 9,013 房间/80,164 消息/81,071 成员（含 36 条来自既有正确性测试的夹具，它们在重建时同样入队）。语料是可复现的确定性生成数据，不是用户数据。
- **冻结预算**：查询 1/5/10 并发各 2,400 次（12 形状 ×每形状 200 次，合计 7,200 次），每层整体 P95 ≤80ms、P99 ≤100ms、成功率 100%、失败数 0；投影重建 `total_ms ≤600,000ms`、GIN `REINDEX INDEX CONCURRENTLY` ≤60,000ms、grams GIN 索引 ≤67,108,864 字节（64MiB）；12 个 EXPLAIN 必须保存，`message_search_documents`/`messages`/`rooms`/`room_members` 不得 Seq Scan，多房间查询必须用 grams GIN、单房间可用现有 room_created 索引。阈值由 [验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md) 的 8.10 冻结块固定；本报告为同次真实运行的门槛对照。完整 1/5/10 分钟、500 成员/50 发送者持续矩阵仍属 8.17。

## 2. 真实环境

- 全新隔离网络 `syncwave-jw-isolated`；全新 `syncwave-jw-regression-115-postgres`（PostgreSQL 17.11，Collaboration **13 个迁移**，真实 Files/Collaboration 数据库与 runtime/migrator 角色）、NATS 2.11.17（16 消息分片/48 consumers）、真实 Files server，既有隔离 Redis 7.4.11、MinIO RELEASE.2025-07-23T15-54-02Z 与 Identity。启动日志见 [start-stack.log](logs/start-stack.log)（`collaboration_migrations=13`，exit 0）。
- 真实测试子进程为 `collaboration-server`、`collaboration-search-worker`、`collaboration-search-rebuild`、真实 Identity 注册/登录与真实 PostgreSQL runtime/migrator 角色；没有 mock 或内存替身。测试结束后子进程停止，数据库保持基准语料与既有正确性夹具供证据检查。
- 环境/二进制哈希见 [environment.log](logs/environment.log)：`collaboration_migrations=13`、`search_helpers=3`、`search_runtime_execute=3`、`search_gram_index=message_search_documents_grams_idx`、`benchmark_rooms=9007`、`benchmark_messages=80128`、`benchmark_room_members=81063`、`benchmark_search_documents=80128`、`search_tasks=0`、`search_gram_index_bytes=10297344`、`search_documents_index_bytes=20627456`、`search_documents_table_bytes=31342592`；栈总计 `rooms=9013`、`messages=80164`、`room_members=81071`、`search_documents=80160`、`outbox_pending=1`（该 pending 是既有正确性夹具遗留，与搜索性能语料无关）。`rust_image_ref=rust:1.93.0-slim-bookworm`，其 RepoDigest 记录为 `rust@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；当前二进制哈希（collaboration server `b55c1fca…`、search worker `a7fb29ad…`、search rebuild `52bba155…`、migrate `0468d31f…` 等）见同一日志。
- 测试后快照见 [environment-posttest.log](logs/environment-posttest.log)，停止记录见 [stop-isolated-message-search-performance-stack.log](logs/stop-isolated-message-search-performance-stack.log)（115 与基座隔离容器停止，exit 0）。`social-it`/`syncwave-social-it` 保持运行未触碰；live `syncwave-s1-*` 保持 `Exited (255)`。未重启/切换 live，未触碰用户数据。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 搜索语料/投影/索引重建 | [message_search_performance_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_search_performance_e2e.rs) 第一个 ignored 测试 **1/1**，364.50s；真实 9,007 房间/80,128 消息/72,056 成员，真实 rebuild+worker 与 REINDEX | [performance-corpus-rebuild.log](logs/performance-corpus-rebuild.log) |
| 搜索查询预算 | 第二个 ignored 测试 **1/1**，39.21s；真实 server/Identity/PostgreSQL，1/5/10 各 2,400 次、共 7,200 次、0 失败 | [performance-query-budget.log](logs/performance-query-budget.log) |
| 真实 PostgreSQL 迁移/schema | `migration_contract` **6/6**（15.44s，含 `message_search_0013_adds_grams_index_and_fold_functions`）；`schema_contract` **1/1** | [cargo-migration-contract.log](logs/cargo-migration-contract.log)、[cargo-schema-contract.log](logs/cargo-schema-contract.log) |
| 8.8 Worker/重建回归 | `message_search_worker_e2e` **1/1**（0.78s）；`projected=5 ... rebuild_enqueued=7 tasks=0 ...` | [cargo-worker-regression.log](logs/cargo-worker-regression.log) |
| 8.14 终态回归 | `message_stream_terminal_e2e` **1/1**（10.45s） | [regression-8.14-terminal-e2e.log](logs/regression-8.14-terminal-e2e.log) |
| 8.9 搜索 API 回归 | `message_search_api_e2e` **1/1**（16.14s）；marker 的 initial/final、权限、黑名单、清除、撤回、索引延迟和 503 断言全部保持 | [cargo-search-api-e2e.log](logs/cargo-search-api-e2e.log) |
| Collaboration unit | **69/69**（删除已落到 SQL 的 casefold 单测后为 69） | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| 静态检查 | bins 构建、`cargo check --workspace --locked`、任务文件 Rustfmt、Collaboration `clippy --features integration --tests --locked` 均 exit 0；既有 19 个 lib 警告保留，本任务文件无新增警告 | [build-collaboration-bins.log](logs/build-collaboration-bins.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[task-files-rustfmt-check.log](logs/task-files-rustfmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| OpenSpec | **71/126**（remaining 55，task_id=72 done=true）；两个消息 change strict validate exit 0 | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| 证据检查 | 链接检查 exit 0；秘密扫描 `matches=0`；证据检查器通过（`check-message-search-performance-evidence.js`，详见日志） | [links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[message-search-performance-evidence-check.log](logs/message-search-performance-evidence-check.log) |

- 包级 `cargo fmt -p syncwave-collaboration -- --check` 观察值见 [cargo-fmt-packages-observed.log](logs/cargo-fmt-packages-observed.log)：exit 1，差异来自未由本任务修改的 `services/collaboration/src/stickers.rs` 与 `services/collaboration/tests/message_pipeline_v5_e2e.rs`；本任务 3 个 Rust 文件由 [check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh) 单独检查 exit 0。本任务不修改这两个无关文件，也不把观察差异写成通过。
- 完整验证由 [run-final-validation-driver.sh](scripts/run-final-validation-driver.sh) 驱动；[final-validation-driver.log](logs/final-validation-driver.log) 记录 `driver_exit_code=0`。

## 4. 性能、索引与 EXPLAIN 实测

### 4.1 语料、投影重建与索引

- 种子结果：`PERF_CORPUS rooms=9007 messages=80128 members=72056 custom_messages=8012 seed_ms=1464`。
- 真实投影重建：`PERF_REBUILD enqueued=80164 enqueue_ms=1666 worker_ms=340440 total_ms=342106 docs=80128 pending_tasks=0`。`enqueued=80164` 含 36 条既有正确性夹具；基准投影完整到 80,128 且所有 durable search task 归零。预算 600,000ms，实际 342,106ms。
- 索引重建：真实 `REINDEX INDEX CONCURRENTLY message_search_documents_grams_idx` `index_ms=12768`；预算 60,000ms。重建前 grams 索引 16,318,464 字节，重建后 10,297,344 字节；`message_search_documents` 索引合计 20,627,456 字节、表 31,342,592 字节、数据库 112,760,499 字节；预算 67,108,864 字节。`ANALYZE room_members` 在查询测试加入用户后执行，避免新查询用户的 9,007 条成员行未被统计导致错误估算（这不是生产代码改动；真实自动分析会在生产补齐）。
- 12 个 EXPLAIN 已保存为 `perf-output/perf-explain-*.json`，全部为真实 PostgreSQL `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 输出；实际查询时间范围 0.310–33.034ms（broad 最慢）。12 个形状的 `message_search_documents` 访问均使用索引：11 个使用 `message_search_documents_grams_idx`，`room-filter` 使用现有 `message_search_documents_room_created_idx`；没有任何大表（`message_search_documents`、`messages`、`rooms`、`room_members`）Seq Scan。空/很小且无该用户拉黑行的 `user_blocks` 在部分形状中 seq scan（有的形状由 `user_blocks_owner_created_idx` 访问），记录在 [performance-query-budget.log](logs/performance-query-budget.log)。基准期统计：`docs_seq_scan_delta=0`、`docs_idx_scan_delta=6950`、`grams_idx_scan_delta=6373`。

### 4.2 真实 HTTP 延迟与资源

真实 `POST /v1/messages/search` 在 1/5/10 并发各 2,400 次（每形状 200 次、合计 7,200 次）的结果：

| 并发 | 样本/失败 | 吞吐 | P50 | P95 | P99 | server CPU / RSS | PG max connections / active / lock waiters |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 2,400 / 0 | 104.9 rps | 7.031ms | 35.025ms | 40.415ms | 24.66% / 27,140KB | 5 / 2 / 0 |
| 5 | 2,400 / 0 | 369.9 rps | 9.818ms | 50.394ms | 57.122ms | 98.19% / 29,804KB | 8 / 6 / 0 |
| 10 | 2,400 / 0 | 467.9 rps | 17.713ms | 57.741ms | 67.462ms | 128.08% / 32,048KB | 8 / 6 / 0 |

- 每层整体均满足 P95 ≤80ms、P99 ≤100ms，成功率 100%、失败 0。最慢的 `broad`（`commonword`，3,815 命中）在 c=10 的 P50/P95/P99 为 59.243/70.822/77.432ms；完整逐形状/逐并发数字在 [performance-query-budget.log](logs/performance-query-budget.log) 的 `PERF_OP` 行。
- 栈内资源采样由测试内 200ms 采样器记录 server 因子进程 `/proc` CPU/RSS、`pg_stat_activity` 和锁等待；宿主机资源由 [performance-resources.log](logs/performance-resources.log) 记录：只在 `perf-benchmark.active` 标记窗口采样测试容器与 PostgreSQL 容器，共各 11 个样本；测试容器最大 CPU/内存 179.18% / 79.13MiB，PostgreSQL 最大 405.13% / 204.2MiB（Docker stats 多核百分比可超过 100%）。锁等待最大值为 0，连接/active 峰值与栈内日志一致。
- 查询和统计均为真实 HTTP/Identity/PostgreSQL 路径；没有以内存搜索、OFFSET、固定成功结果或跳过执行的 EXPLAIN 替代。

## 5. 证据入口

- 代码：[0013_openim_message_search_grams.sql](../../../../../../syncwave-rust/services/collaboration/migrations/0013_openim_message_search_grams.sql)、[message_search_query.rs](../../../../../../syncwave-rust/services/collaboration/src/message_search_query.rs)、[message_search_performance_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_search_performance_e2e.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml)。
- 验收/契约/程序/服务文档：[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)。
- 环境/验证脚本：[start-isolated-message-search-performance-stack.sh](scripts/start-isolated-message-search-performance-stack.sh)、[stop-isolated-message-search-performance-stack.sh](scripts/stop-isolated-message-search-performance-stack.sh)、[run-search-performance-tests.sh](scripts/run-search-performance-tests.sh)、[run-search-performance-query-with-resources.sh](scripts/run-search-performance-query-with-resources.sh)、[run-search-api-tests.sh](scripts/run-search-api-tests.sh)、[run-search-migration-tests.sh](scripts/run-search-migration-tests.sh)、[run-search-worker-tests.sh](scripts/run-search-worker-tests.sh)、[run-terminal-regression.sh](scripts/run-terminal-regression.sh)、[check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh)、[run-cargo.sh](scripts/run-cargo.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[probe-environment.sh](scripts/probe-environment.sh)、[run-with-log.sh](scripts/run-with-log.sh)。
- 原始日志：见上表；另有 [environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)、[start-stack.log](logs/start-stack.log)、[stop-isolated-message-search-performance-stack.log](logs/stop-isolated-message-search-performance-stack.log)、[performance-query-runner.log](logs/performance-query-runner.log)、[worktree-status.log](logs/worktree-status.log)、[git-revision.log](logs/git-revision.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)、[final-validation-driver.log](logs/final-validation-driver.log)。
- EXPLAIN JSON：[perf-output/perf-explain-rare.json](perf-output/perf-explain-rare.json)、[common](perf-output/perf-explain-common.json)、[unicode](perf-output/perf-explain-unicode.json)、[casefold](perf-output/perf-explain-casefold.json)、[broad](perf-output/perf-explain-broad.json)、[token](perf-output/perf-explain-token.json)、[short-two](perf-output/perf-explain-short-two.json)、[short-one](perf-output/perf-explain-short-one.json)、[type-filter](perf-output/perf-explain-type-filter.json)、[room-filter](perf-output/perf-explain-room-filter.json)、[time-filter](perf-output/perf-explain-time-filter.json)、[cursor](perf-output/perf-explain-cursor.json)。
- 校验工具：[check-links.js](logs/check-links.js)、[check-secrets.js](logs/check-secrets.js)、[check-message-search-performance-evidence.js](logs/check-message-search-performance-evidence.js)、[validate-openspec.js](logs/validate-openspec.js)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-git.js](logs/collect-git.js)、[collect-worktree.js](logs/collect-worktree.js)。

## 6. 边界与残余

- 本任务只实现 8.10 的搜索性能预算、索引/EXPLAIN、查询物化候选策略、投影/索引重建时延和资源证据；用户删除、物理删除、销毁、保留过期及未来撤回生产端对搜索谓词的扩展仍归 8.6/8.7，8.17 仍负责完整 1/5/10 分钟、500 成员/50 发送者持续矩阵，8.15 仍负责完整流式多客户端矩阵，客户端搜索 UI 归 11.x。
- 本任务未执行最终独立验收；`passed` 仅指实现者自测通过，不授权提交/推送/归档/部署/live 切换。未新增 `pg_trgm` 扩展/数据库表/外键/触发器/生产依赖；迁移 0013 为前向新迁移，不修改 0001–0012。
- 语料是隔离栈内确定性生成的可复现数据，不是用户数据；基准调用者被故意设置为全部 9,007 房间的成员以覆盖 high-fanout 场景，因此物化候选 CTE 与成员统计刷新是该场景的必要性能证据。完整中文/Unicode 分词与逐码点 casefold 审计不在本任务范围内；本任务沿用了 8.9 的 fold 列表，并通过真实 PG 验证代表性折叠/短查询/JSON/大小写场景（8.9 API 回归）。
- `outbox_pending=1` 是既有正确性夹具的运行后状态（与搜索性能语料无关），未在本任务中清理；隔离栈停止后不保留 live 或 social-it 的任何触碰。

## 7. 结论

任务 8.10 的搜索性能预算、折叠 gram GIN 索引、真实 80k 语料、12 个 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`、1/5/10 并发 7,200 次真实查询（0 失败，P95/P99 最高 57.741/67.462ms，门槛 80/100ms）、投影重建 342,106ms（门槛 600,000ms）、REINDEX 12,768ms（门槛 60,000ms）和 grams 索引 10,297,344 字节（门槛 67,108,864 字节）均已实测并达标；验收计划门槛与实测报告一致。结论仅限 8.10 范围，不替代最终独立验收和 8.15/8.17 的完整矩阵。
