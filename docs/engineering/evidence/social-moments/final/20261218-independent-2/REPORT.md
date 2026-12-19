# Social Moments 独立验收报告（第 2 轮）

- 验收日期：2026-12-18（Asia/Shanghai）
- 被验收工作树：分支 `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；Social Moments 全部处于未提交工作树中。
- 工作树指纹：`2cd6742efd6a7810c98b59b86aa07d51a037dd74aabf7e5b32c7f2d0ac9edecd`（263 个相关源码/测试/部署/OpenSpec/合同文件，清单见 [work/worktree-manifest.txt](work/worktree-manifest.txt)）。验收开始与结束时重复计算一致，验收期间未修改实现源码。
- 与上一轮独立验收指纹 `a8a9938a...` 不同，说明本轮实现者确实修改了工作树；本报告所有结论均基于当前工作树重新执行，不复述上一轮结果。
- 结论：**failed**。

> 本报告由未参与 Social Moments 实现的独立 Subagent 编写。验收期间未修改实现源码、OpenSpec、冻结合同；未提交、推送、归档或生产部署；未操作隔离栈以外的项目容器/卷。
>
> **流程注记**：执行实现者提供的 `scripts/run-performance-social-it.sh` 时，该脚本硬编码 `tee` 到 `20261218-apply/logs/performance-social-it.log`，因此本次验收运行覆盖了该实现者性能日志（脚本副作用，源码与其它证据未改；独立结果另存 [logs/performance.log](logs/performance.log)）。实现者 `REPORT.md` 与其余日志在验收期间未再变化；实现者性能日志原 17:25 内容已不可恢复，本报告不以该覆盖文件作为实现者原证据。

## 1. 验收范围

严格按 [Social Moments 验收计划](../../../../social-moments-acceptance-plan.md)、[Social Moments 契约](../../../../social-moments-contract.md)、[UI 设计合同](../../../../social-moments-ui-design-contract.md)、[OpenSpec change](../../../../../../openspec/changes/social-moments/tasks.md) 与根 `AGENTS.md` 执行。范围包括 Social 服务、Identity/Collaboration/Files 窄扩展、Electron/React 客户端、迁移/角色、真实依赖集成、SQL/性能、故障恢复、UI/无障碍与证据可信度；通知、统一 `/v1/sync` Social 片段、公共时间线、好友标签等非范围内容未作为缺陷。

## 2. 环境与栈

- 宿主机 Windows；验证在 WSL Ubuntu-22.04 + Docker 内执行；隔离 Compose project `syncwave-social-it`，未操作其它项目容器/卷。
- 基础设施：PostgreSQL 17、Redis 7、NATS 2.11、MinIO；应用 loopback 端口 `17001/17002/17005/17006`。
- 服务：Identity、Collaboration、Files、Files Worker、Social、Social Outbox；验收结束全部 `Up`，四服务 `/health/ready` 均 HTTP 200（见 [logs/live-health-metrics.txt](logs/live-health-metrics.txt)）。
- 数据：实现者 `seed-counts.log` 记录 Identity 用户 10,212、好友 51,566、moments 100,794、media 300,115、targets 50,016、privacy 20,003、likes 1,000,026、comments 1,001,317、covers 1,020；本轮独立查询（含测试新增）为 moments 101,035、media 300,132、likes 1,000,032、comments 1,001,751、privacy 20,004、covers 1,025、targets 50,018，见 [logs/seed-counts-check.log](logs/seed-counts-check.log) 与 §5.5。
- Electron：使用普通 ACL 临时路径中的打包 `同频.exe`（`Resources/app.asar` mtime 2026-12-18 17:37:47，与当前源码/构建一致），通过 `SYNCWAVE_TEST_EXECUTABLE` 指定，未修改安全设置、保持 sandbox。

## 3. 独立执行的命令与结果

全部命令日志位于 [logs/](logs/)。表中退出码为本次独立执行结果。

| 检查 | 执行方式 | 退出码 | 关键结果 | 日志 |
|---|---|---:|---|---|
| OpenSpec 严格校验 | `openspec validate social-moments --strict` | 0 | `Change 'social-moments' is valid` | [openspec-validate.log](logs/openspec-validate.log) |
| Web 类型检查 | `pnpm --dir syncwave-web typecheck` | 0 | 通过 | [web-typecheck.log](logs/web-typecheck.log) |
| Web lint | `pnpm --dir syncwave-web lint` | 0 | 0 warning/error | [web-lint.log](logs/web-lint.log) |
| Web 单元测试 | `pnpm --dir syncwave-web test` | 0 | **118/118** 通过（含新增关系缓存失效断言） | [web-unit.log](logs/web-unit.log) |
| Web 构建 | `pnpm --dir syncwave-web build` | 0 | typecheck + Vite + Electron bundle 通过（bundle 体积 warning） | [web-build.log](logs/web-build.log) |
| Social 单元 | `cargo test -p syncwave-social --lib --locked` | 0 | 4/4 | [social-unit.log](logs/social-unit.log) |
| Social 真实集成 | `cargo test -p syncwave-social --features integration --test moments_integration -- --test-threads=1` | 0 | **7/7**；含互动后幂等重放 preview 为空、9 图分块、视频、并发同键、Files Worker verify | [social-moments-integration.log](logs/social-moments-integration.log) |
| Social schema | `... --test schema_contract` | 0 | 2/2；8 表、FK=0、runtime DML、约束负向 | [social-schema.log](logs/social-schema.log) |
| Social 迁移 | `... --test migration_contract` | 0 | 3/3；fresh/重复/失败回滚/runtime 不能 DDL | [social-migration.log](logs/social-migration.log) |
| Files 单元 | `cargo test -p syncwave-files --lib --locked` | 0 | 21/21 | [files-unit.log](logs/files-unit.log) |
| Files 迁移 | `... --features integration --test migration_contract` | 0 | 2/2 | [files-migration.log](logs/files-migration.log) |
| Files schema | `... --test schema_contract` | 0 | 1/1 | [files-schema.log](logs/files-schema.log) |
| Files 上传/下载 | `... --test upload_download_integration` | 0 | 2/2 | [files-upload.log](logs/files-upload.log) |
| Files 引用生命周期 | `... --test reference_lifecycle_integration` | 0 | 2/2 | [files-reference.log](logs/files-reference.log) |
| Files NATS ACL/事件 | `... --test nats_events_integration -- --test-threads=1` | 0 | **3/3**；上一轮失败的 realtime stream-info 断言已按当前 ACL 更正并通过 | [files-nats.log](logs/files-nats.log) |
| Identity 单元 | `cargo test -p syncwave-identity --lib --locked` | 0 | 18/18 | [identity-unit.log](logs/identity-unit.log) |
| Identity 真实会话验证 | `... --features integration --test auth_integration -- --exact internal_session_verify_and_batch_allowlist_are_real` | 0 | 1/1 | [identity-session-verify.log](logs/identity-session-verify.log) |
| Collaboration 单元 | `cargo test -p syncwave-collaboration --lib --locked` | 0 | 54/54 | [collaboration-unit.log](logs/collaboration-unit.log) |
| Collaboration 联系人回归 | `... --features integration --test contacts_integration -- --exact friend_queries_ids_detail_and_privacy_are_real` | 0 | 1/1 | [collaboration-contacts.log](logs/collaboration-contacts.log) |
| 依赖故障矩阵 | `run-failure-matrix-social-it.sh` | 0 | 4/4：Identity/Collaboration/Files 停服均 503；Files 停服不创建动态；PostgreSQL 停服 ready=503 | [failure-matrix.log](logs/failure-matrix.log) |
| NATS 中断/恢复 | `run-nats-outage-social-it.sh` | 0 | outage/recovery 两阶段均通过；恢复后 Outbox published、Files 引用 confirmed | [nats-outage.log](logs/nats-outage.log) |
| 工作区 check | `cargo check --workspace --locked` | 0 | 通过 | [workspace-check.log](logs/workspace-check.log) |
| 指定 crate clippy | `cargo clippy -p syncwave-social -p syncwave-files -p syncwave-identity --all-targets --locked -- -D warnings` | 0 | 通过 | [clippy-social-files-identity.log](logs/clippy-social-files-identity.log) |
| 性能矩阵 | `run-performance-social-it.sh`（1/5/10 并发） | 0 | 每档 1,142 样本、0 失败；总 P99 28.48/26.20/33.81ms；Feed P99 分档 81.26/55.13/36.22ms（**读数与前两轮明显不一致**） | [performance.log](logs/performance.log) |
| 备份/恢复校验 | `backup-restore-check-social-it.sh` | 0 | Social 与 Files 隔离库 dump→临时库恢复→行数一致→清理 | [backup-restore.log](logs/backup-restore.log) |
| 真实打包 Electron E2E | 仅替换 import 与证据输出路径的 `moments.e2e.mjs` 副本，`SYNCWAVE_TEST_EXECUTABLE` 指向打包 `同频.exe` | 0 | 连续 **2/2** 通过（文本发布、点赞、评论、图片发布/查看、封面、作者删除） | [e2e-moments.log](logs/e2e-moments.log)、[e2e/](e2e/) |
| 实时契约探针 | 上一轮独立 `probe-replay.mjs` / `probe-social.mjs` | 0 | 重放 200 且 `likes_preview/comments_preview` 为空、冲突 409、删除后 410；重复 JSON key/未知字段 400、未知路径 404 | [probe-replay.log](logs/probe-replay.log)、[probe-social.log](logs/probe-social.log) |
| 观测实时检查 | `GET /health/ready`、`GET /metrics` | 0 | ready 含 postgres；metrics 含请求/错误/依赖失败/Outbox pending/failed/oldest_age | [live-health-metrics.txt](logs/live-health-metrics.txt) |

调用错误说明（非产品失败）：第一次 Social 集成误把 `--locked` 放在 `--` 之后导致测试二进制报 `Unrecognized option: 'locked'`（退出 101），改用正确参数后通过；Identity/Collaboration 第一次集成缺少 `--features integration`（退出 101），补上后通过。

## 4. 上一轮阻断项的复核结果

| 上一轮问题 | 本轮独立复核 | 判定 |
|---|---|---|
| 发布幂等重放 200 返回 preview | 源码清除 preview；集成测试含互动后重放断言；实时探针 200 且两项 preview 长度 0 | **已修复** |
| 打包 E2E “我的朋友圈→更换封面”路由竞态 | 测试改为等待 URL 与 `用户资料` region；独立打包 E2E 连续 2 次通过 | **已修复** |
| Files NATS ACL 集成测试为红 | 断言按当前“realtime stream-info 已退役”ACL 更正；独立执行 3/3 通过；`nats.conf` 中 realtime 无 stream-info、Social 仅发布 `events.files.file_reference.>` | **已修复（断言更正合理，未削弱 Social 最小权限）** |
| seed 规模不足 | Identity 用户 10,212、好友 51,566；Social 各表行数均达验收计划下限 | **规模已补齐**（代表性样本仍不足，见 §5.5） |
| `/metrics` 与结构化日志缺失 | metrics 已含 `syncwave_social_http_errors_5xx_total`、`syncwave_social_dependency_failures_total`、Outbox pending/failed/oldest_age；源码含契约要求的 code 日志；实时 metrics 验证存在 | **已补齐** |
| 关系/隐私变更后 Moments 缓存不失效 | `clearMomentsForRelationSegments` 已接入 `session-runtime.ts`（contacts/blocks/friend_requests 确认时移除 `['moments']`）；隐私 mutation 失效 `cover`；Web 单元 118 项含该断言 | **已修复（代码/单测级）** |
| seed/ANALYZE 失败日志 | `seed-perf.log`、`analyze-perf.log` 现为成功退出，但**仅含 `EXIT=0`，无命令输出/行数/ANALYZE 结果**；数据库实际行数与独立查询一致 | 部分修复（证据仍薄弱） |
| 备份/恢复 | 隔离 Social/Files 库备份恢复脚本通过；**不是**验收计划要求的“本地开发库应用前备份/恢复校验” | 部分 |

## 5. 发现

### 5.1 阻断项：验收计划/OpenSpec 多项硬门槛仍未完成（结论 failed 的直接原因）

`openspec/changes/social-moments/tasks.md` 仍有 11 项未勾选：**1.4、4.10、4.11、4.12、5.11、5.12、6.1、6.2、6.3、6.4、6.6**（6.6 为本次独立验收）。实现者 [REPORT.md](../../20261218-apply/REPORT.md) §4 也明确承认下列未完成。逐项对照验收计划：

1. **性能/SQL 硬预算（6.1/6.2）未达要求。**
   - `explain-social.log` 只有每条 SQL 一次 `EXPLAIN (ANALYZE, BUFFERS)` 的单次 Execution Time（Feed 34.744ms），**没有验收计划要求的 SQL P99 ≤5/10ms**；Feed 计划仍含 `moment_targets` Seq Scan（约 50k 行）与逐行隐私 pkey 探针，实现者报告亦承认未优化。
   - 性能测试使用**同一用户、同一热点动态**跑全部 14 个操作，未按计划区分 A 类（独立用户/动态）与 B 类（单热点），也未单独报告 B 类行锁等待/冲突率；A/B 结果混在总 P99 中。
   - 缺少 Files/媒体字节链路的性能与授权延迟矩阵；缺少 `file-grants`、`PUT /cover`、视频等接口的性能样本；缺少 10 分钟持续资源窗口、CPU/RSS 趋势、连接/锁、Outbox/JetStream 积压与压力后回落。脚本仅采集运行前后一次 `docker stats`。
   - 性能读数不稳定：Feed P99@10 三轮分别为 68.80ms（实现者）、49.43ms（上一轮独立）、36.22ms（本轮）；本轮 Feed P99@1=81.26ms、@5=55.13ms、@10=36.22ms（同一构建）。单次运行不能支撑容量或 A 类 50ms 目标结论。
2. **UI/无障碍/响应式证据完全缺失（5.11）。**
   - 证据目录只有桌面宽度三张截图（feed/detail/cover）与 2 次 E2E 运行；**没有** 1280/960/760/390 四档视口、对比度 ≥4.5:1、44px 触控、键盘/焦点返回、ARIA、reduced-motion、加载/空/错/成功/禁用/权限状态矩阵的截图/录屏/截图对比记录。实现者报告 §3.4/§4 明确承认。
3. **真实打包 E2E 矩阵仅为子集（5.12）。**
   - 唯一 Moments E2E 只覆盖：好友 Feed 可见、文本发布、点赞、详情评论、单图发布/查看、封面设置/读取、作者删除。**未覆盖**：多图/9 图、视频发布/播放、上传取消/失败重试、Feed 分页/刷新、回复与回复删除、隐私双向开关 UI、好友资料页入口、依赖失败、会话过期、双账号越权/安全边界、媒体字节与 grant 过期场景。
4. **故障/恢复矩阵不完整（4.11）。**
   - 本轮与实现者证据只覆盖 Identity/Collaboration/Files 停服 503、PostgreSQL 停服 readiness、NATS 中断后 Outbox 恢复。
   - **未覆盖**：PostgreSQL 重启后的 API 恢复与已提交数据/Outbox 续投；Social Outbox Worker 重启/长时间故障/毒消息/失败记录/DLQ/重放；重复/乱序 `file.reference.confirmed/released` 事件与错误 ref/scope/version；Files Worker 重启与引用对账；文件确认/释放事件重放。Social 侧 `outbox_fault_integration.rs` 仅 1 个 NATS 场景。
5. **本地开发库应用前备份/恢复与迁移未执行（4.12/6.4）。**
   - 仅有隔离栈 Social/Files 库的 dump→临时库恢复验证（本轮已重跑通过），未做验收计划 §2 要求的“本地开发库应用前备份/恢复校验”及相应迁移执行验证；实现者报告承认。
6. **规则/失败基线未留证（1.4/4.10）。**
   - 未发现“先写规则断言/真实失败基线并记录”的证据；未发现专门验证批量 SQL 无 N+1、事务内无外部调用、锁顺序、失败无半写的可执行规则测试（功能集成测试部分覆盖，但任务未完成、无对应证据）。

### 5.2 新增发现：含真实凭据的隔离环境文件未被 git 忽略

- `syncwave-rust/.gitignore` 仅忽略 `/target/`、`.env`、`*.local.env`、`*.log`；而本次 Apply 生成的 13 个 `*.social-it.env` / `social.it.infra.env` 文件**未被忽略**。`git check-ignore` 对 `social.it.infra.env`、`social.social-it.env` 退出 1（不忽略），`git status --untracked-files=all` 会把它们列为待添加文件。
- 这些文件包含真实本地凭据（`PG_ADMIN_PASSWORD`、各库/服务 token、`SYNCWAVE_FILES_READ_GRANT_SECRET`、`SYNCWAVE_SOCIAL_CURSOR_SECRET`、MinIO/S3 key 等；仅核对键名，见 [logs/env-files.txt](logs/env-files.txt)，未输出值）。若按常规执行 `git add syncwave-rust` 将会把凭据加入暂存/提交，与实现者报告“秘密只保存在本地忽略 env”不一致，也与验收计划的秘密处理要求不符。
- 未发现凭据已被提交（当前全部为 untracked）；提交前必须补充忽略规则或移出工作树。本次未修改 `.gitignore`/环境文件。

### 5.3 证据可信度与一致性

- 工作树指纹与上一轮不同（`a8a9938a...` → `2cd6742e...`），源码 mtime 最新为 2026-12-18 17:36，独立执行均针对当前工作树；未发现测试跳过/固定成功/删断言求绿。上一轮指出的 `syncwave-rust/README.md` 第 102 行矛盾已修正（第 1 行与 workspace members 现包含 `services/social`）。
- `seed-perf.log`、`analyze-perf.log` 仅被替换为 `EXIT=0`（见 [../../20261218-apply/logs/seed-perf.log](../../20261218-apply/logs/seed-perf.log)），缺少可核对的命令输出；数据库确实存在达标行数（独立查询见 §5.5）。
- 实现者 `REPORT.md` 未记录工作树指纹，证据目录在本轮验收开始前仍在变化（最后修改 17:41）；本轮开始后未再变化（除 §流程注记所述被脚本覆盖的性能日志）。

### 5.4 通过的安全/权限检查

- 真实集成与实时探针未发现 Social 把空好友集当成功、客户端伪造回复目标作者、未授权 grant、错误 caller 通过内部接口等问题；Identity/Collaboration/Files/Runtime 权限与迁移契约测试通过。
- Files 对 `moment`/`moment_cover` 的 reserve、grant issuer/purpose、Worker→Social verify 路由由真实测试覆盖；本轮 Files 全量受影响测试通过。
- NATS ACL 检查确认 Social 仅发布 `events.files.file_reference.>`，realtime 不能读取 collaboration/files stream；未发现越权。

### 5.5 Seed 代表性样本仍不完整（非规模问题）

独立查询当前隔离库（受测试数据影响）：`media` 中 video 仅 9 条、9 媒体动态仅 9 条（均来自测试而非 seed）；`moment_likes` 单动态最大 10 条；seed 的 100k 动态各约 3 张图片。验收计划 §2 还要求 seed 包含 500 好友用户、若干 0 动态/0 点赞/0 评论用户、大点赞/大评论动态、被拉黑/解除好友/隐私隐藏样本、9 图与 1 视频样本。当前：500 好友用户由性能测试运行时临时写入；大评论动态（427 条）来自测试热点；seed 无 9 图/视频/大点赞动态；0 动态用户仅有测试新注册用户。行数门槛已满足，但代表性样本集合未按计划冻结。

## 6. 未验证/阻塞项

- 完整 `pnpm --dir syncwave-web pack:dir`（electron-builder 下载阶段网络超时）；本轮沿用普通 ACL 路径下的现有打包运行时 + 当前 `app.asar` 验证，已通过 2 次（与 lead 提示的 `SYNCWAVE_TEST_EXECUTABLE` 方式一致）。
- 10 分钟持续资源窗口、CPU/RSS/连接/锁、Files/媒体字节性能、Outbox/JetStream 长时间积压与回落。
- PostgreSQL 重启后 API 恢复、Social Outbox Worker 重启/毒消息/DLQ/重放、重复/乱序事件、Files Worker 重启对账。
- UI 四档响应式、亮/暗对比度、键盘/焦点/ARIA、reduced-motion、完整 E2E 矩阵。
- 本地开发库应用前备份/恢复与迁移（按授权范围）。

以上未验证项均不能被已通过项抵消。

## 7. 结论

**failed。**

本轮确实修复了上一轮多项具体缺陷：幂等重放 preview、打包 E2E 路由竞态、Files NATS 测试、seed 行数规模、观测 metrics/日志、UI 关系缓存失效、隔离库备份恢复，独立重跑均得到验证；OpenSpec、Web 与受影响 Rust 真实依赖测试、故障基础矩阵、NATS 恢复、打包 E2E 主路径均通过。但验收计划与 `tasks.md` 要求的多项硬门槛仍未执行或未完成：完整 UI/无障碍/响应式证据、完整 E2E 矩阵、PostgreSQL/Worker/毒消息/重放故障矩阵、SQL P99 与 A/B 分类性能及资源观测、完整代表性 seed 样本、规则/失败基线、本地开发库备份恢复迁移。另发现含真实凭据的 13 个环境文件未被 git 忽略，存在误提交泄漏风险。因此不能给出 `passed`，上述未完成项也不能改写成通过。

`passed` 不自动授权提交、合并、推送、归档或生产部署；本次未执行这些操作。建议先补齐上述门禁、修复 env 忽略规则、冻结证据与工作树，再重新独立验收。

## 8. 独立证据索引

- 独立日志目录：[logs/](logs/)
- 工作树指纹清单：[work/worktree-manifest.txt](work/worktree-manifest.txt)
- 独立脚本：[work/run-social-tests.sh](work/run-social-tests.sh)、[work/run-matrix.sh](work/run-matrix.sh)、[work/run-files-identity-collab.sh](work/run-files-identity-collab.sh)、[work/run-identity-collab-integration.sh](work/run-identity-collab-integration.sh)、[work/moments.e2e.independent2.mjs](work/moments.e2e.independent2.mjs)
- 打包 E2E 截图：[e2e/](e2e/)
- 环境/凭据风险核对：[logs/env-files.txt](logs/env-files.txt)
- 实时健康/指标：[logs/live-health-metrics.txt](logs/live-health-metrics.txt)
- 被验收实现者报告：[../../20261218-apply/REPORT.md](../../20261218-apply/REPORT.md)
- 冻结规格/合同：[验收计划](../../../../social-moments-acceptance-plan.md)、[契约](../../../../social-moments-contract.md)、[UI 合同](../../../../social-moments-ui-design-contract.md)、[OpenSpec tasks](../../../../../../openspec/changes/social-moments/tasks.md)
