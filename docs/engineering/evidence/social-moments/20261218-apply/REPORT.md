# Social Moments Apply 证据报告（第 4 轮独立验收 passed）

- 日期：2026-12-18
- 分支/HEAD：`refactor` / `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`
- 范围：`openspec/changes/social-moments/` 的 Apply 实现；未提交、未推送、未归档、未生产部署。
- 结论：实现者自测在已执行范围内通过；前 3 轮独立验收为 failed，**第 4 轮独立验收为 passed**（按用户豁免/接受与当前非冻结工作树约定，见 [final/20261218-independent-4/REPORT.md](../final/20261218-independent-4/REPORT.md)）。范围为报告与用户决定披露的准则，不包含生产容量/长期稳定性承诺；不授权提交、推送、归档或生产部署。

## 0. 用户决定

- 2026-12-18 用户确认：1.4 接受补录的 `RULE-BASELINE.md`（豁免实现前时间顺序）；4.12/6.4 接受临时 PostgreSQL 集群的备份/恢复/迁移演练，数据库不做隔离重建。用户同时授权将 Web WebSocket 协议从 v4 对齐到工作树 Realtime v5。原文与解释见 [USER-DECISIONS.md](USER-DECISIONS.md)。

## 1. 隔离环境

- 使用独立 Compose project `syncwave-social-it`（网络 `syncwave-social-it_default`、独立数据卷与 `45432/46379/44222/49000/49001` 端口），未操作其他项目容器/卷/live。
- 基础设施固定镜像：PostgreSQL 17、Redis 7、NATS 2.11、MinIO `RELEASE.2025-07-23T15-54-02Z`。
- 服务从同一工作树构建后运行：Identity、Collaboration、Files、Files Worker、Social、Social Outbox；应用端口在 E2E 时绑定 loopback `17001/17002/17005/17006`。
- 数据：迁移后由 `seed-social-perf.sql` 与代表性样本脚本生成当前 101,209 moments、300,271 media、50,020 targets、20,004 privacy、1,005,045 likes、1,006,976 comments、1,038 covers；测试另创建真实用户、好友、动态和文件。
- 秘密只保存在本地忽略 env；本报告与日志不包含密码、token、DSN 或 grant。服务 token 由脚本分别生成，未复用。

## 2. 代码交付摘要

- 新 crate：`syncwave-rust/services/social/`（`social-server`/`social-migrate`/`social-outbox`、配置、Identity/Collaboration/Files 客户端、签名游标、strict JSON/统一错误、完整 /v1/moments* API、内部 verify、Outbox Worker、迁移与 README）。
- Workspace：`syncwave-rust/Cargo.toml` 增加 Social；`Cargo.lock` 随构建更新。
- Identity：`SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN`、Social caller、`sessions/verify` 许可；配置单测。
- Collaboration：仅 Social caller 可用的 `friend-snapshot`、`friend-status`，复用好友事实；真实 PG/Token 测试。
- Files：`0002_moment_purposes.sql`、`purpose=moment` 上传（位图重新编码为无元数据 PNG、MP4/WebM、活动内容拒绝、25MiB）、`moment`/`moment_cover` reserve、Social issuer grant、Files Worker 按 ref 类型路由 verify、Social 同版本 release 语义；既有 message/room_avatar/sticker 行为与回归保留。
- 部署配置：`deploy/config/social*.env.example`、Identity/Collaboration/Files env 示例、Postgres init/provision、Compose、NATS `social` ACL；`deploy/compose` 已包含 Social 数据库/角色/NATS 配置。
- 客户端：`syncwave-web/src/shared/api/moments*`、`src/features/moments/**`、Electron Social endpoint/health、chat-policy Social 路由、Files 上传目标与 `moment`/`moment_cover` grant 路由、视频受控读取、CSP `media-src blob:`；TanStack Query 单正式缓存与 Zustand 草稿。

## 3. 已执行验证与结果

### 3.1 静态/契约

| 命令 | 结果 | 日志 |
|---|---|---|
| `openspec validate social-moments --strict` | `Change 'social-moments' is valid` | `logs/openspec-validate.log` |
| `cargo check --workspace --locked` | 通过 | 终端记录 |
| `cargo fmt -p ... -- --check`（修改过的 crate） | 通过 | 终端记录 |
| `cargo clippy -p syncwave-social -p syncwave-files -p syncwave-identity --all-targets --locked -- -D warnings` | Social/Files/Identity 通过 | 终端记录 |
| `cargo clippy --workspace --all-targets --locked` | 通过（Collaboration 仍有 15 条既有 warning，未以 `-D warnings` 全清零；已修复两个 never_loop error 崩溃门禁） | `logs/clippy-workspace.log` |
| 本地 secret 值扫描（最新一轮 56 个当前集成凭据值、357 个源码/证据文件，排除 .env/二进制/日志） | 0 命中；无 token/password/DSN/grant/cursor 泄漏 | `logs/secret-scan.log` |
| `pnpm --dir syncwave-web typecheck` | 通过 | 终端记录 |
| `pnpm --dir syncwave-web lint` | 通过（0 warning/error） | 终端记录 |
| `pnpm --dir syncwave-web test` | 118/118 通过 | `logs/ui-test.log` |
| `pnpm --dir syncwave-web build` | Vite 与 Electron 构建通过；bundle 体积 warning | 终端记录 |
| `pnpm --dir syncwave-web pack:dir` | 通过（electron-builder 下载并生成 `release/win-unpacked`）；随后将该完整打包应用复制到普通 ACL 临时路径运行真实 UI E2E | `logs/pack-dir.log`、`logs/final-package-sha256.log` |

### 3.2 Rust 真实依赖测试

| 测试 | 结果 |
|---|---|
| Social `moments_integration`（7 tests：发布/Feed/点赞/评论/回复/删除/隐私/selected/excluded/重新加好友/9 图分块/视频/cover/grant/内部好友接口/并发幂等/文件确认） | 7 passed |
| Social `schema_contract`（8 表、FK=0、runtime DML、约束负向） | 2 passed |
| Social `migration_contract`（重复迁移、fresh、失败回滚可重入、runtime 不能 DDL） | 3 passed |
| Social 依赖故障矩阵：Identity/Collaboration/Files 停服 → 503（Files 停服不留动态）、PostgreSQL 停服 → ready 503 | 4 passed；`logs/failure-matrix-social-it.log` |
| NATS 停服 → Social Outbox 事件保持 pending 且有界 claim；恢复 NATS/Worker 后 published 且 Files Worker 确认引用 | 2 phases passed；`logs/nats-outage-social-it.log` |
| PostgreSQL 重启：先提交动态，停库期间 `/health/ready` 503，重启后 Identity 登录与 Social Feed 可恢复并读到已提交动态 | 3 phase tests passed；`logs/postgres-restart-social-it.log` |
| Social unit tests（配置/游标/Outbox 配置） | 4 passed |
| Files migration/schema/upload/reference/sticker 回归（含 Social ref 确认/释放/Worker→Social verify） | 2+1+2+2+3 passed；首次并行 upload 运行曾因测试并发冲突失败，串行重跑通过 |
| Files NATS ACL/事件/毒消息回归（realtime 旧 stream-info 权限断言已按当前 ACL 更正） | 3 passed；`logs/files-nats-integration.log` |
| Identity unit tests（含 Social token 必填/唯一） | 18 passed |
| Social outbox 毒消息/失败记录 | `unsupported_schema_outbox_event_is_marked_failed_without_publishing` 通过：unsupported schema 被标记 failed 且无 published_at；`logs/outbox-poison-integration.log` |

### 3.3 SQL、索引与性能

- `logs/seed-perf.log` / `logs/analyze-perf.log` / `logs/seed-counts.log`：真实 PostgreSQL seed、管理员 ANALYZE 与行数核对。当前规模：Identity 用户 10,677，Collaboration 好友对 52,630，Social moments 101,209、media 300,271、targets 50,020、privacy 20,004、likes 1,005,045、comments 1,006,976、covers 1,038；另补 10 条 9 图动态、10 条视频动态、5000 赞/5000 评论热点动态、200 条回复、固定 500 好友用户与 100 个零动态 Identity 用户（`seed-social-representative.sql`、`seed-collaboration-representative.sql`、`seed-identity-representative.sql`）。
- `logs/explain-social.log` / `logs/explain-files.log`：对 Social Feed、用户页、详情、点赞/评论、Feed 批量预览、隐私/cover、内部 verify、Outbox 与 Files 点查/批量/锁/引用确认释放/Worker reconcile 执行 `EXPLAIN (ANALYZE, BUFFERS)`。
- 观察：Feed 500 好友计划以 moments 位图堆扫描 + top-N 排序为主，实际执行约 20–35ms；用户页/详情/列表/批量预览多走目标索引或部分索引；Feed 的隐私/受众子计划仍有每行 pkey 探针与一次 50k `moment_targets` 扫描，属于已记录容量限制。
- `logs/sql-p99-social.md` / `.json`（25 个查询形状 ×1000 次，`run_sql_p99_social.py`）：除 `feed_500_friends` 外全部满足 5/10ms 预算；该 Feed 读取 P99=35.070ms（P50=20.529ms、P95=24.648ms），超过 10ms SQL 预算，记录为 500 好友 Feed 的容量限制；其余最慢为 Outbox claim P99=0.929ms。样本 25,000/25,000，无缺失。
- `logs/sql-p99-files.md` / `.json`（10 个 Files 查询形状 ×1000 次，100,217 files/302,069 references）：全部满足预算（点查 P99=0.103ms、引用插入/确认/释放 P99≤0.155ms、Worker 未确认列表 P99=0.207ms）。
- 方法：会话级 `log_min_duration_statement=0`，每查询 1000 次，写查询每条 `BEGIN…ROLLBACK`，从 PostgreSQL 容器日志按唯一 marker 解析；单会话样本不含并发锁等待，热点行锁等待在 6.2 B 类单独报告。未产生持久写入。
- `logs/moments-transaction-integration.log`：2/2 通过。错误 purpose 的媒体发布返回 400 且 `moments` 无对应行（失败无副作用）；20 条动态批量 Feed 一次返回全部 preview；6 个并发用户对同一动态点赞/评论后 `like_count`/`comment_count` 与 PostgreSQL 行数一致，删除根评论后计数收敛。代码审阅确认 `moments.rs` 的朋友状态与 Files reserve 在 `pool.begin()` 之前，事务 168–248 仅包含本地 SQL 与 outbox insert；批量 preview 使用 `moment_id = ANY($1::bigint[])`（`moments.rs` 329–369），没有按 item 的查询循环。
- `logs/performance-social-it.log`：历史混合负载（代表性 seed 之前），1/5/10 并发，每档 1,142 个有效 HTTP 样本（每操作 ≥71），0 失败；仅保留作参考，不作为 6.2 A/B 分离结论。

| 并发 | 总 P50 | 总 P95 | 总 P99 | Feed P99 | 备注 |
|---:|---:|---:|---:|---:|---|
| 1 | 2.84ms | 15.92ms | 17.25ms | 22.00ms | 总计 1,142 样本，0 failed |
| 5 | 4.00ms | 19.86ms | 22.47ms | 29.79ms | 总计 1,142 样本，0 failed |
| 10 | 6.72ms | 25.12ms | 29.63ms | 68.80ms | 总计 1,142 样本，0 failed |

- **6.2 A 类（10 个独立用户/独立目标动态）**：`performance_separation_integration.rs`，1/5/10 并发每档 1,000 个操作、1,198 个 HTTP 样本，0 失败；总 P99 分别为 23.57/30.98/40.87ms；`a_feed` P99@10=52.10ms（比 50ms 目标高 2.10ms，独立干净复跑曾为 39.85ms，保留波动/限制），覆盖 cover PUT/clear 与回复创建/删除。日志 `logs/performance-a-class.log`。
- **6.2 B 类（单一热点动态）**：同文件 `b_class_single_hot_moment_under_1_5_10`，1/5/10 并发每档 1,500 个样本，0 失败；总 P99 分别为 12.80/23.73/45.69ms，P99@10 最慢操作 46.79ms；热点点赞/评论单独报告，硬门槛 <100ms 通过。日志 `logs/performance-b-class.log`。
- **文件引用锁序修复**：加入 cover PUT/clear 并发压测后，Files 日志出现 `deadlock detected`（reserve 锁 file→reference，Worker 确认/释放锁 reference→file）；已将 Worker 事件处理改为按 file id 升序先锁 file 再处理引用，并让 reserve 按 file id 升序锁引用、保持响应顺序。修复后 Files `reference_lifecycle`/`nats_events`/`upload_download`/`sticker_favorites` 回归与 60s/600s soak 均通过（`logs/files-*.log`、`logs/soak-social-it.log`）。
- **6.2 Files/媒体链路**：`performance_media_integration.rs`，1000 个样本/档，0 失败；4985-byte PNG 上传 P99@1/5/10 为 192.25/328.48/563.10ms（10 并发上传 P99=568.15ms），grant P99=11.43ms@10，content P99=8.63ms@10；预置 9 图/视频动态纳入 grant/content 轮转。媒体上传单独报告且明显慢于 JSON，不混入 A/B。日志 `logs/performance-media.log`。
- **6.2 10 分钟持续压力与恢复**：`soak_a_and_b_under_concurrency_10` 运行 600.0s，525,655/525,655 样本成功、0 失败，总 P99=30.24ms；A-feed P99=49.88ms、B 热点操作 P99≤27.39ms；停止后 `/v1/moments/feed` 200，全部服务 health 200。日志 `logs/soak-social-it.log`。此前的 Files 引用锁序 deadlock 已修复并复验。
- **6.2 资源采样**：`logs/soak-resources.log` 2 秒级容器采样，最大 CPU=225.49%（容器级）、最大内存=507.7MiB、最大 Social 连接=9、最大未授予锁=4；outbox pending 最大 26、failed=0、oldest_age 最大 2s；压力后 outbox pending/failed=0。NATS 采样：`SYNCWAVE_FILES_REF_EVENTS` messages 48,637→66,581、DLQ=5；压力后 consumer `num_ack_pending=0`、`num_pending=0`、ack_floor=74,591（`logs/nats-consumer-after-soak.log`）。采样期间主机有其他验证负载。
- 限制记录：未运行 24 小时 soak 与独立客户端帧率/规模测量；媒体上传（P99@10=549.75ms）明显慢于 JSON API，已单独记录未优化；soak 不包含 JetStream 积压采样（已有 NATS 断连/恢复证据）。旧混合表不作为 A/B 结论。

### 3.4 客户端与真实打包 Electron E2E

- 真实打包 Electron 进程（普通 ACL 临时目录中的打包 `同频.exe`，当前工作树 `dist`/`dist-electron` 的 app.asar）：
  - `tests/moments.e2e.mjs`：真实 Identity/Collaboration/Files/Social/MinIO/NATS 栈；好友动态可见、发布文本、点赞、详情评论、发布带图动态、图片查看器读取、封面设置/读取、作者删除动态；修正测试路由竞态后连续 2 次通过。日志 `logs/e2e-moments.log`，截图 `e2e/`（覆盖 feed/detail/cover；历史失败重跑截图也保留在目录中）。
  - `tests/moments-a11y.e2e.mjs`：真实打包 Electron 下覆盖空 Feed、1280/960/760/390 四档无横向溢出、1280/390 实际计算对比度与 44px 触控、发布器禁用/焦点约束/reduced-motion、非好友用户页权限拒绝、Social 暂停时真实加载态、Social 停服后的真实错误页和恢复重试；4/4 通过。日志 `logs/e2e-moments-a11y.log`，截图 `e2e-a11y/`。
- `tests/moments-privacy.e2e.mjs`：接入隔离 Realtime Gateway（17003）后，从真实联系人资料页切换“不看他（她）的朋友圈”，Feed 立即隐藏/恢复好友动态；1/1 通过。日志 `logs/e2e-moments-privacy.log`，截图 `e2e-privacy/`。
- `tests/moments-interactions.e2e.mjs`：动态详情、根评论、回复、展开回复、删除回复与删除根评论；1/1 通过。
- `tests/moments-pagination.e2e.mjs`：21 条动态的真实分页、加载更早页、renderer 重载刷新；1/1 通过。
- `tests/moments-resilience.e2e.mjs`：Files 停服时上传失败可见并可重试、Files 暂停时上传可取消且不产生动态；2/2 通过。
- `tests/moments-session.e2e.mjs`：access 过期后刷新恢复、session 撤销后回到登录且旧动态不再显示；1/1 通过。
  - `tests/electron.e2e.mjs`（HTTP fixture，非 Rust 验收）：2/2 通过，用于确认既有 desktop bridge/安全合同未回归。
- Moments 已补四档响应式、对比度/44px/焦点/reduced-motion、空态/加载/错误/恢复/禁用/权限拒绝等状态，并有真实截图；未覆盖亮/暗双主题（如产品支持）与完整键盘全流程截图对比。
- 发布器/多图/视频/上传取消与重试、分页/刷新、评论回复/删除、隐私双向、封面、依赖失败、会话过期、权限拒绝、媒体/视频读取均已由真实打包 Electron E2E 覆盖。
- Web 协议已按用户授权对齐到 `syncwave.ws.v5` / `version=5`；`tests/realtime-v3.e2e.mjs`（1/1，v5 协议 fixture）、`tests/chat-contacts.e2e.mjs`（1/1，真实解除好友/拉黑/重加/黑名单）与 `tests/moments-relations.e2e.mjs`（1/1，解除好友/拉黑后 Moments 缓存立即隐藏）均在完整打包 Electron 上通过。日志：`logs/e2e-realtime-protocol.log`、`logs/e2e-chat-contacts.log`、`logs/e2e-moments-relations.log`；测试关联的布局/空态文案适配已同步到当前 UI。

### 3.5 独立验收反馈后的修复/补测

- 发布幂等重放（200）响应已清除 `likes_preview`/`comments_preview`；`moments_integration` 增加有互动后的同键重放断言并 7/7 通过。
- UI 关系变化清理 Social 缓存：`clearMomentsForRelationSegments` 在 contacts/blocks/friend_requests 确认时立即移除 `['moments']` 查询；`momentsKeys.cover` 随隐私变更失效。新增 1 项 Web 单元断言（总数由 117 增至 118）。
- Files NATS 测试按当前“legacy realtime stream-info 权限已退役”的 ACL 更正断言；`nats_events_integration` 3/3 通过。
- Seed 规模补齐：新增并执行 `seed-identity-perf.sql`、`seed-collaboration-perf.sql` 与代表性样本脚本；当前 Identity 用户 10,677、Collaboration 好友对 52,630（取证 `logs/seed-identity-perf.log`、`logs/seed-collaboration-perf.log`、`logs/seed-counts.log`）。
- 隔离库备份/恢复校验：`backup-restore-check-social-it.sh` 对 Social 与 Files 数据库各做 pg_dump→临时库恢复→行数核对→清理临时库；两项退出 0、行数一致（`logs/backup-restore.log`）。
- 应用前迁移演练：`preapply-migration-rehearsal-social-it.sh` 在独立临时 PostgreSQL 容器中先为 Social/Files 空库建立迁移前标记并做 dump→临时库恢复校验，再用真实 migrator 二进制应用正式迁移，验证 9/3 张表（含 `_sqlx_migrations`）及 runtime 角色读取；原隔离测试栈此前已迁移，未切换 live/开发库（`logs/preapply-migration-rehearsal.log`）。
- Social 观测补齐：`/metrics` 增加低基数 `syncwave_social_http_errors_5xx_total`、`syncwave_social_dependency_failures_total` 与 Outbox `pending/failed/oldest_age_seconds` gauge；依赖/文件/verify/Outbox 路径补充契约要求的结构化 `code` 日志（不输出正文/文件名/凭据）。真实 Identity 停服验证：Feed 返回 503，指标计数增加，日志出现 `code="social_identity_unavailable"`，恢复后 Identity live 200；证据 `logs/observability-dependency.log`。
- 发现并修复视频 UI 读取失败：Files 内容响应曾把非位图文件统一降为 `application/octet-stream`，导致 Main 的受控视频读取拒绝；现仅对 `purpose=moment` 的 MP4/WebM 保留 `video/mp4|webm`，并在 Social 集成测试断言 MIME。真实 MP4 视频发布与 `<video>` 读取随后通过。
- 「我的朋友圈」→「更换封面」的 E2E 竞态改为等待用户资料区域渲染；修正后 Moments 真实打包 E2E 连续 2 次通过。
- seed 与 ANALYZE 日志已用真实成功执行替换旧失败日志（`seed-perf.log`、`analyze-perf.log`），并保存行数核对。
- 第二轮独立验收新增发现“含真实凭据的 13 个本地 Social/Files 集成 env 未被忽略”已修复：`syncwave-rust/.gitignore` 增加 `*.social-it*.env` 与 `social.it.infra.env`；`git check-ignore` 确认全部 13 个文件被忽略而非 `.env.example`（`logs/gitignore-env-check.log`）。

## 4. 未完成、阻塞与能力限制

- **独立验收历史与最终结论**：前三轮 failed（[第 1 轮](../final/20261218-independent/REPORT.md)、[第 2 轮](../final/20261218-independent-2/REPORT.md)、[第 3 轮](../final/20261218-independent-3/REPORT.md)）；第 4 轮最终验收 **passed**（[第 4 轮](../final/20261218-independent-4/REPORT.md)）。第 4 轮在用户明确选择接受的非冻结工作树上完成，独立复跑涵盖 v5 协议、真实打包 UI、联系关系写入与 Moments 缓存、Files 锁序修复、Outbox 毒消息、故障矩阵与 A/B 性能；报告 §7 保留了 SQL 500 好友 Feed 容量限制、A P99 波动、媒体上传时延、24h/客户端/长时间 Outbox 未测及宿主 PostgreSQL 端口 45432→45433 等限制。
2. 完整 `pack:dir` 已成功并生成 `release/win-unpacked`；当前证据使用该完整打包应用副本在普通 ACL 路径验证。
3. Feed 500 好友 SQL P99 35.070ms 超过 10ms SQL 预算，已记录为容量限制；6.2 最新 A 类 Feed P99@10=52.10ms（独立干净复跑曾为 39.85ms），50ms 目标存在波动/未持续满足；历史混合读数不再作为 A/B 结论。
4. 验收计划扩展矩阵：Files/媒体字节与授权延迟、1/5/10 A/B、10 分钟 soak 已完成；Outbox 毒消息已由 `outbox-poison-integration.log` 覆盖，长时间故障/重放仍由 NATS 中断/恢复与 Files poison/DLQ 回归局部覆盖；UI 功能/响应式/无障碍与视频/取消重试/会话过期已覆盖，关系写入 UI 已通过 v5 对齐后的真实 E2E。PostgreSQL 重启后的 API 恢复已由 `postgres_restart_integration` 覆盖。
5. 应用前备份/恢复与迁移仅在新建临时 PostgreSQL 集群演练，未对本轮已运行的隔离测试栈做“回退到迁移前再重放”；用户已接受该演练（`USER-DECISIONS.md`），未清理或合并其他项目数据，未切换 live。
6. 全工作区默认 clippy 门禁已通过，但 Collaboration crate 仍有 15 条既有 warning（too_many_arguments/question_mark/needless_borrow 等），尚未以 `-D warnings` 全清零；本轮修复了其两个 never_loop error 以使门禁可执行。
7. 10 分钟资源窗口与 Files/媒体字节性能已完成，Outbox unsupported-schema 毒消息失败记录已覆盖；其余未覆盖项为 24 小时/客户端帧率/规模容量、Outbox 长时间重放全矩阵。UI 四档/无障碍/视频/取消重试/依赖失败/会话过期、comment/reply/delete、分页刷新、隐私、关系写入与 Moments 缓存 E2E 已执行，但不能用其抵消上述剩余缺口。
8. Moments 隐私开关 UI 已在真实 Realtime Gateway 下通过；解除好友/拉黑写入已通过 Web v5 对齐完成，真实 `chat-contacts.e2e.mjs` 与 `moments-relations.e2e.mjs` 均通过，关系变更后的 Moments 缓存失效已由真实 UI E2E 覆盖。

## 5. 任务与证据映射（摘要）

- 已完成并有真实证据：1.1–1.4（1.4 按用户确认接受补录基线）、2.1–2.7、3.1–3.7（3.5 的 metadata/缩略图/video 读取本轮补测）、4.1–4.12（4.12 按用户确认接受临时集群演练）、5.1–5.12、6.1–6.5；矩阵见 [ACCEPTANCE-MATRIX.md](ACCEPTANCE-MATRIX.md)、用户决定见 [USER-DECISIONS.md](USER-DECISIONS.md)。
- 6.6 已由第 4 轮独立验收完成并给出 passed；当前无未勾选任务，但限制项仍以独立报告 §7 与本报告 §4 为准。
- OpenSpec `tasks.md` 不把上述未验证项勾为完成；最终状态以未勾选项与本报告为准。
