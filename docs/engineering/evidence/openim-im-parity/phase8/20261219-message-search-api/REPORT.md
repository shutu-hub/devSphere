# openim-im-parity Phase 8：消息搜索查询 API 与权限分页（任务 8.9）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.9（task_id=71）。状态：**`POST /v1/messages/search` 查询 API、字段校验、权威消息权限过滤、黑名单过滤、稳定游标分页和 `search_unavailable` 错误映射已实现，并通过真实隔离栈验证**。OpenSpec 进度 **70/126**（remaining 56，task_id=71 done=true）。该证据是实现者自测，不替代未参与实现的最终独立验收；无新迁移、无新依赖、无 mock、无 live 切换、未提交/推送/归档/部署。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与实现

- **路由与输入**：新增 [message_search_query.rs](../../../../../../syncwave-rust/services/collaboration/src/message_search_query.rs)，在 [http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs) 挂载外部认证路由 `POST /v1/messages/search`。请求使用 `deny_unknown_fields`：`query` 必填 1..512 UTF-8 字节且拒绝 NUL；`room_ids` 可选 1..100 个唯一 SnowflakeId（请求 JSON 为十进制字符串）；`content_types` 可选 1..50 个唯一当前搜索 token（`text/plain/image/voice/video/file/sticker/custom/stream`）；`from`/`to` 为 RFC3339 且 from inclusive/to exclusive、`from < to`；`limit` 1..100 默认 50；`cursor` 为不透明游标。空列表、重复、未知字段/类型、越界、非法时间整体 400；非法/跨用户游标 `invalid_cursor` 400；无/无效 Bearer 为 401。
- **结果与版本/类型守卫**：只从 `message_search_documents` 连接权威 `messages`，要求 `m.version = d.message_version`、`d.content_type = m.content_type`、`m.recalled_at IS NULL`；不使用旧版本投影或搜索内部文本作为响应，响应仅为 `{messages:[MessageView], next_cursor?}`，末页省略 `next_cursor`，无 `total`。
- **匹配**：以 PostgreSQL `lower()` 加常见 Unicode casefold 展开（如 `ß/ẞ→ss`、终态 `ς→σ`、`µ`、`ſ`、兼容 ligature 及常见希腊符号变体）对投影文本和查询做子串 `strpos` 匹配；查询参数绑定，不使用 LIKE 通配符、词干化或语言猜测。JSON 键/数字不进入投影，文件/媒体只索引受控身份字符串，stream 只索引终态正文和拼接 packets（由 8.8 Worker 写入）。
- **权限/可见性**：只连接 `r.status='active'` 且 `rm.left_at IS NULL` 的当前 active 成员，并强制 `m.room_seq > GREATEST(rm.join_seq, rm.min_seq)`。调用者自己的黑名单会从自己的结果中排除其拉黑发送者的消息；不反向过滤/暴露被拉黑方，后者既有历史可见性不变。无权/不存在/已解散 `room_ids` 不返回行也不构成存在性 oracle；隐藏会话不删除历史；搜索仍按当前消息可见性执行。用户删除/物理删除/销毁/保留过期尚未实现，须由 8.6/8.7 扩展查询谓词。
- **分页与错误**：结果按 `(created_at DESC, message_id DESC)` 稳定排序，`ms1` 游标绑定调用者并保存末行时间/ID，不使用 OFFSET。所有搜索 SQL/连接/解码错误在 [message_search_query.rs](../../../../../../syncwave-rust/services/collaboration/src/message_search_query.rs) 内映射 `SearchUnavailable`，经 [error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs) 和 [http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs) 返回 503 `search_unavailable`，不伪装空成功；内部仅记录 `message_search_query_unavailable`。

## 2. 真实环境

- 隔离网络 `syncwave-jw-isolated`；全新 `syncwave-jw-regression-114-postgres`（PostgreSQL 17.11，Collaboration **12 个迁移**、真实 Files/Collaboration 数据库与 runtime/migrator 角色）、NATS 2.11.17（16 消息分片/48 consumers）、真实 Files server、既有隔离 Redis 7.4.11、MinIO RELEASE.2025-07-23T15-54-02Z 和 Identity；启动状态见 [start-stack.log](logs/start-stack.log)（`collaboration_migrations=12`，exit 0）。
- 测试使用真实 `collaboration-server` 与 `collaboration-search-worker` 子进程、真实 Identity 注册/登录、真实 PostgreSQL runtime role 播种权威消息/durable task；未用 mock、内存搜索替身或固定成功结果。时间/实例/数据库均为该隔离栈，测试结束停止子进程。
- 环境与二进制哈希见 [environment.log](logs/environment.log)：记录 identity/files-server/collaboration-server/search-worker/search-rebuild/migrate 的 SHA-256、12 迁移、`search_task_columns=4`、`search_tasks=0`，以及 `rust_image_ref=rust:1.93.0-slim-bookworm` 和 `rust_image_repo_digest=rust@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`。工具注记：本轮 Docker Desktop 对 `rust@sha256:...` 的本地 digest 解析在本任务 runner 中曾间歇性报 `not found`；8.9 栈/测试 wrapper 使用同一本地镜像的 tag `rust:1.93.0-slim-bookworm`，其 RepoDigest 已在环境中记录为固定 digest，未更换镜像内容。
- `social-it`/`syncwave-social-it` 保持运行未触碰；live `syncwave-s1-*` 保持 `Exited (255)`；验证后快照见 [environment-posttest.log](logs/environment-posttest.log)，停止记录见 [stop-isolated-message-search-api-stack.log](logs/stop-isolated-message-search-api-stack.log)（114 与基座隔离容器均 `Exited (0)`，exit 0）。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 搜索 API 真实 HTTP E2E | [message_search_api_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_search_api_e2e.rs)（ignored 显式运行）：**1 passed / 0 failed**，11.44s；marker：`message_search_api_e2e=ok initial_docs=21 final_docs=22 page_messages=5 content_types=8 file_types=5 room_scope=true blacklist=true blacklist_privacy=true join_boundary=true left_member=true disbanded_room=true clear=true recalled=true index_delay=true search_unavailable=true invalid_requests=true` | [cargo-search-api-e2e.log](logs/cargo-search-api-e2e.log) |
| 8.8 搜索 Worker/重建回归 | `message_search_worker_e2e`：**1/1**，0.67s；`projected=5 retry_after_restart=true rebuild_enqueued=7 tasks=0 orphan_removed=true` | [cargo-worker-regression.log](logs/cargo-worker-regression.log) |
| 8.14 终态回归 | `message_stream_terminal_e2e`：**1/1**，7.96s；在 12 迁移和新增路由下继续通过 | [regression-8.14-terminal-e2e.log](logs/regression-8.14-terminal-e2e.log) |
| 真实 PostgreSQL 迁移/schema | `migration_contract`：**5/5**（0.50s，仍为 12 迁移，无 8.9 新迁移）；`schema_contract`：**1/1**（0.16s） | [cargo-migration-contract.log](logs/cargo-migration-contract.log)、[cargo-schema-contract.log](logs/cargo-schema-contract.log) |
| Collaboration unit | **70/70**；新增 4 个搜索输入/游标/casefold 测试与 1 个 `search_unavailable` 映射测试 | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| 静态检查 | 构建、`cargo check --workspace --locked`、任务文件 Rustfmt、Collaboration `clippy --features integration --tests --locked` 均 exit 0；既有 lib 19 个警告保留，本任务代码无新增警告 | [build-collaboration-bins.log](logs/build-collaboration-bins.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[task-files-rustfmt-check.log](logs/task-files-rustfmt-check.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| OpenSpec | **70/126**（remaining 56，task_id=71 done=true）；两个消息 change strict validate exit 0 | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |

- 包级 `cargo fmt -p syncwave-collaboration -- --check` 观察值见 [cargo-fmt-packages-observed.log](logs/cargo-fmt-packages-observed.log)：exit 1，差异来自未由本任务修改的 `syncwave-rust/services/collaboration/src/stickers.rs` 与 `syncwave-rust/services/collaboration/tests/message_pipeline_v5_e2e.rs`；本任务 6 个 Rust 文件由 [check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh) 单独检查 exit 0。本任务不修改这两个无关文件，也不把观察差异写成通过。
- 相对链接/秘密扫描/证据一致性检查见 [links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[message-search-api-evidence-check.log](logs/message-search-api-evidence-check.log)；证据清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。

## 4. 真实验证覆盖细节

- **认证与范围**：真实 Identity 注册 4 个用户；Alice 在 main/second/disbanded 有 active membership，Bob 在 main 的 `join_seq=3`，Dave 的 main membership 已 `left_at`，Carol 只有自己的房间。无 Bearer 返回 401；Alice 查 main 得 5 条、Bob 仅 seq 4/5 两条、Dave 0 条、Carol 只得自己 1 条；Alice 带 `room_ids=[main, carol]` 仍仅得 main 5 条，带 `[carol]`/`[disbanded]` 得 0；disbanded 房间的 active 成员行不返回。
- **类型/文本**：同一房间包含 text/plain、image/voice/video/file/sticker、custom JSON、终态 stream、开放 stream、recalled 目标；全部 8 个当前搜索 token 被接受，5 个文件类型分别以 file_id 搜索并按其 content_type 过滤得到唯一消息；JSON 字符串值可搜、键 `title` 不可搜；开放 stream 的 type 文本不可搜、终态 stream 的 `markdown`/正文可搜；中文、`Straße`/`STRASSE`、希腊 `ΣΟΦΙΑ` 大小写折叠通过。
- **黑名单**：Alice 通过真实 `PUT /v1/contacts/blocks/{bob}` 拉黑 Bob 后，Alice 的 main 搜索从 5 降到 4（去掉 Bob 的 seq 4）；Bob 的搜索仍为 2（不被反向暴露/不被清除历史）；真实 unblock 后恢复 5。
- **清除/撤回/索引延迟**：查询时把 Alice 的 `min_seq` 设为 3 后 main 结果从 5 降到 2；目标消息仅写 `recalled_at`、保持旧版本投影时搜索立即不返回但投影文档仍在（查询时过滤而非等 Worker）。停止真实 Worker 后插入 `lateindex` 持久消息和任务，搜索先回 0；重启真实 Worker 并等待任务消费后，搜索回 1，最终文档从 21 到 22。
- **分页/时间**：5 条受控 `created_at` 消息（两条同时间）按 `(created_at DESC,message_id DESC)` 稳定排序；`limit=2` 的 3 页无重复并逐页截断；跨用户使用 Alice 游标返回 `invalid_cursor`；`from` inclusive / `to` exclusive 窗口、单边 from/to 与边界时间断言通过。
- **非法请求**：18 组字段/类型/空列表/重复/未知 content type/非法时间/反向时间/limit 越界/游标非法/超限 room_ids/content_types 请求全部 400（含游标错误码）；另有无效认证 401 与越权 room_ids 空结果验证。
- **依赖失败**：用真实 migrator 角色 `REVOKE SELECT ON message_search_documents FROM syncwave_collaboration_runtime` 后，真实 HTTP 查询返回 **503** 且错误码 `search_unavailable`，随后恢复 `GRANT` 并再次搜索得到 `lateindex` 结果；服务端只记录 `message_search_query_unavailable`，不回显 SQL/连接信息。
- 所有数据库断言均在真实 PostgreSQL 17.11 执行；API/Worker 为真实子进程；未使用内存替身或固定成功返回。

## 5. 证据入口

- 代码：[message_search_query.rs](../../../../../../syncwave-rust/services/collaboration/src/message_search_query.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[error.rs](../../../../../../syncwave-rust/services/collaboration/src/error.rs)、[lib.rs](../../../../../../syncwave-rust/services/collaboration/src/lib.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml)。
- 测试：[message_search_api_e2e.rs](../../../../../../syncwave-rust/services/collaboration/tests/message_search_api_e2e.rs) 与 `message_search_query.rs::tests`、`http.rs::tests::search_unavailable_maps_to_the_contract_error`。
- 环境/验证脚本：[start-isolated-message-search-api-stack.sh](scripts/start-isolated-message-search-api-stack.sh)、[stop-isolated-message-search-api-stack.sh](scripts/stop-isolated-message-search-api-stack.sh)、[run-search-api-tests.sh](scripts/run-search-api-tests.sh)、[run-search-migration-tests.sh](scripts/run-search-migration-tests.sh)、[run-search-worker-tests.sh](scripts/run-search-worker-tests.sh)、[run-terminal-regression.sh](scripts/run-terminal-regression.sh)、[check-rustfmt-task-files.sh](scripts/check-rustfmt-task-files.sh)、[run-cargo.sh](scripts/run-cargo.sh)、[run-final-validation.sh](scripts/run-final-validation.sh)、[run-final-validation-driver.sh](scripts/run-final-validation-driver.sh)、[probe-environment.sh](scripts/probe-environment.sh)、[run-with-log.sh](scripts/run-with-log.sh)。
- 原始日志：见上表；另有 [final-validation-driver.log](logs/final-validation-driver.log)、[prestart-build.log](logs/prestart-build.log)、[environment.log](logs/environment.log)、[environment-posttest.log](logs/environment-posttest.log)、[start-stack.log](logs/start-stack.log)、[stop-isolated-message-search-api-stack.log](logs/stop-isolated-message-search-api-stack.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
- 校验工具：[check-links.js](logs/check-links.js)、[check-secrets.js](logs/check-secrets.js)、[check-message-search-api-evidence.js](logs/check-message-search-api-evidence.js)、[validate-openspec.js](logs/validate-openspec.js)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-git.js](logs/collect-git.js)、[collect-worktree.js](logs/collect-worktree.js)。

## 6. 边界与残余

- 搜索性能/容量、EXPLAIN、索引选择、重建时限与真实语料 P50/P95/P99 属于 8.10；当前查询在 SQL 中做 lower/替换表达式并连接权限表，尚未建立可索引的 casefold 列、全文或 trigram 索引，不能作为性能验收。
- Unicode 匹配实现了 PostgreSQL `lower` 与常见 full-fold 展开，测试覆盖 ASCII/中文/德语 `ß/ẞ`/希腊大小写、JSON 值和常见 ligature 单元测试；未逐码点审计完整 Unicode casefold 表，极端码点（部分希腊附标、切罗基/其他特殊折叠等）未单独验证。
- 用户删除、物理删除、销毁和保留过期尚未有持久化模型/接口；本查询未伪造这些过滤，未来 8.6/8.7 实现时必须在同一权限谓词中扩展。隐藏会话没有专门 E2E，但实现不按 hidden 删历史；当前搜索只按成员/可见性/清除/撤回/黑名单过滤。已接受未持久化消息没有权威 `messages` 行或投影，构造其专项主链 E2E 不在本任务范围；本任务通过“持久但任务未消费不可见”验证索引延迟。
- 黑名单按调用者自身黑名单过滤发送者，不反向隐藏/暴露被拉黑方历史；这是保持关系链隐私与既有历史可读性的当前实现语义。`room_ids` 中无权限/不存在/已解散房间不返回结果（不返回 403），避免存在性泄露。
- 未新增迁移/依赖、未改变既有消息写入/撤销/清理生产端、未新增 HTTP 管理端点、未新增客户端搜索 UI；未执行最终独立验收。搜索 UI 归 11.x，当前 plan 中的 8.6/8.7 删除/清穿、8.10、8.15/8.16-8.18 仍开放。

## 7. 结论

任务 8.9 规定的 `POST /v1/messages/search` 查询 API、输入校验、混合类型/时间/范围过滤、游标分页、权限/黑名单可见性、索引延迟和 `search_unavailable` 错误路径已实现并通过真实隔离栈验证。结论仅限 8.9 范围；8.10 性能/EXPLAIN、用户删除/物理删除/销毁等 8.6/8.7 能力、客户端搜索 UI 及最终独立验收仍未完成。
