# Social Moments 独立验收报告

- 验收日期：2026-12-18（Asia/Shanghai）
- 被验收工作树：分支 `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；Social Moments 变更全部处于未提交工作树中。
- 工作树指纹：`a8a9938a21d292dc169890a0bab1763897e0703ed4dfe8301559a005386df318`（263 个相关源码/测试/部署/OpenSpec/合同文件；清单见 [worktree-manifest.txt](work/worktree-manifest.txt)）。
- 结论：**failed**。

> 本报告由未参与 Social Moments 实现的独立 Subagent 编写。验收期间未修改实现源码、OpenSpec、冻结合同或实现者证据；未提交、推送、归档或生产部署。仅在隔离测试栈上执行/构建/测试；临时构建与测试文件已清理，仅保留本报告目录证据。
>
> 验收期间观察到的并发事实：实现者证据目录的 `REPORT.md` 与 UI 日志在 2026-12-18 17:00–17:02 被其他进程更新（验收开始时已存在 16:38–16:43 的结果，随后 UI/静态日志在 17:00–17:02 被补充）。验收对象源码在 17:14 复核时未再变化（相关源码最新 mtime 为 `openspec/changes/social-moments/tasks.md` 16:58:39、Rust 源码 16:42:40、Web 测试 16:39:40）；但**实现者证据未在验收开始前冻结**，以下结论同时针对工作树代码与验收时可见的实现者报告。

## 1. 验收范围

严格按 [Social Moments 验收计划](../../../../social-moments-acceptance-plan.md)、[Social Moments 契约](../../../../social-moments-contract.md)、[UI 设计合同](../../../../social-moments-ui-design-contract.md)、[OpenSpec change](../../../../../../openspec/changes/social-moments/tasks.md) 与根 `AGENTS.md` 执行。范围包括 Social 服务、Identity/Collaboration/Files 的窄扩展、Electron/React 客户端、迁移/角色、真实依赖集成、SQL/性能、故障恢复、UI/无障碍与证据可信度；未把非范围（通知、统一 `/v1/sync` Social 片段、公共时间线、好友标签等）作为缺陷。

## 2. 环境与栈

- 宿主机：Windows；验证在 WSL Ubuntu-22.04 + Docker 内执行。
- 隔离 Compose project：`syncwave-social-it`，网络 `syncwave-social-it_default`；基础设施端口 `45432/46379/44222/49000/49001`；应用 loopback 端口 `17001/17002/17005/17006`。
- 基础设施：PostgreSQL 17、Redis 7、NATS 2.11、MinIO `RELEASE.2025-07-23T15-54-02Z`（与实现者报告一致）。
- 服务：Identity、Collaboration、Files、Files Worker、Social、Social Outbox。验收开始时基础设施容器为 `Exited`，独立执行 Compose `up -d` 与现有 `start-services-social-it.sh` 启动；服务二进制 mtime 均晚于对应源码（例如 `social-server`/`social-outbox` 2026-12-18 16:43、`files-server` 16:41，均晚于最后源码修改），未重建/替换实现二进制。
- 测试数据：Social 侧已有性能 seed 数据（100,315 moments、300,080 media、50,012 targets、20,001 privacy、1,000,013 likes、1,000,448 comments、1,011 covers，17:05 检查）；Identity/Collaboration 实际用户与好友数据见 §4.1。验收测试又创建了真实用户、好友、动态、文件与引用。
- 本报告与日志未输出密码、token、DSN、grant 或游标密钥。

## 3. 独立执行的门禁与结果

下表均为在隔离栈上实际执行；命令日志位于本目录 `logs/`。

| 检查 | 命令/入口 | 退出码 | 关键结果 | 日志 |
|---|---|---:|---|---|
| OpenSpec 严格校验 | `openspec validate social-moments --strict` | 0 | `Change 'social-moments' is valid` | [openspec-validate.log](logs/openspec-validate.log) |
| Web 类型检查 | `pnpm --dir syncwave-web typecheck` | 0 | 通过 | [web-typecheck.log](logs/web-typecheck.log) |
| Web lint | `pnpm --dir syncwave-web lint` | 0 | 0 warning/error | [web-lint.log](logs/web-lint.log) |
| Web 单元测试 | `pnpm --dir syncwave-web test` | 0 | 117/117 通过 | [web-unit.log](logs/web-unit.log) |
| Web 构建 | `pnpm --dir syncwave-web build` | 0 | Vite 与 Electron bundle 构建成功（bundle 体积 warning） | [web-build.log](logs/web-build.log) |
| Social 单元 | `run-cargo-social-it.sh test -p syncwave-social --lib --locked` | 0 | 4/4 | [social-unit.log](logs/social-unit.log) |
| Social 真实集成 | `... --features integration --test moments_integration -- --test-threads=1` | 0 | 7/7 | [social-moments-integration.log](logs/social-moments-integration.log) |
| Social schema | `... --test schema_contract` | 0 | 2/2；8 表、FK=0、runtime DML、约束负向 | [social-schema.log](logs/social-schema.log) |
| Social 迁移 | `... --test migration_contract` | 0 | 3/3；fresh/重复/失败回滚/runtime 不能 DDL | [social-migration.log](logs/social-migration.log) |
| Files 单元 | `run-cargo-social-it.sh test -p syncwave-files --lib --locked` | 0 | 21/21 | [files-unit.log](logs/files-unit.log) |
| Files 迁移 | `... --features integration --test migration_contract` | 0 | 2/2 | [files-migration.log](logs/files-migration.log) |
| Files schema | `... --test schema_contract` | 0 | 1/1 | [files-schema.log](logs/files-schema.log) |
| Files 上传/下载 | `... --test upload_download_integration` | 0 | 2/2 | [files-upload.log](logs/files-upload.log) |
| Files 引用生命周期 | `... --test reference_lifecycle_integration` | 0 | 2/2 | [files-reference.log](logs/files-reference.log) |
| Files NATS 集成 | `... --test nats_events_integration -- --test-threads=1` | **101** | **2 passed, 1 failed**：`nats_acl_isolates_files_collaboration_and_realtime_users` 在 `nats_events_integration.rs:253` 断言 realtime 可读 `SYNCWAVE_COLLABORATION_EVENTS` stream info 失败 | [files-nats.log](logs/files-nats.log) |
| Identity 单元 | `run-cargo-social-it.sh test -p syncwave-identity --lib --locked` | 0 | 18/18 | [identity-unit.log](logs/identity-unit.log) |
| Identity 真实会话验证路径 | `... --features integration --test auth_integration -- --exact internal_session_verify_and_batch_allowlist_are_real` | 0 | 1/1（对运行中真实 PostgreSQL/Redis 的隔离服务执行） | [identity-session-verify.log](logs/identity-session-verify.log) |
| Collaboration 单元 | `run-cargo-social-it.sh test -p syncwave-collaboration --lib --locked` | 0 | 54/54 | [collaboration-unit.log](logs/collaboration-unit.log) |
| Collaboration 联系人回归 | `... --features integration --test contacts_integration -- --exact friend_queries_ids_detail_and_privacy_are_real` | 0 | 1/1 | [collaboration-contacts.log](logs/collaboration-contacts.log) |
| 依赖故障矩阵 | `run-failure-matrix-social-it.sh` | 0 | 4/4：Identity/Collaboration/Files 停服均 503；Files 停服不创建动态；PostgreSQL 停服 ready=503；容器恢复后 health 200 | [failure-matrix-independent.log](logs/failure-matrix-independent.log) |
| NATS 中断/恢复 | `run-nats-outage-social-it.sh` | 0 | outage/recovery 两个 phase 均通过；恢复后 Outbox published、Files 引用 confirmed | [nats-outage-independent.log](logs/nats-outage-independent.log) |
| 工作区 check | `cargo check --workspace --locked` | 0 | 通过 | [workspace-check.log](logs/workspace-check.log) |
| 指定 crate clippy | `cargo clippy -p syncwave-social -p syncwave-files -p syncwave-identity --all-targets --locked -- -D warnings` | 0 | 通过（不含 Collaboration 全工作区 clippy） | [clippy-social-files-identity.log](logs/clippy-social-files-identity.log) |
| 秘密扫描 | 独立扫描 84 个本地凭据值，范围含 Rust/Web 源码与 Social 证据 | 0 | 未发现 token/password/secret key/DSN 凭据值泄漏；命中仅为 MinIO 测试 access key/bucket 测试值及测试文件中的明确伪 Bearer 字符串（详见 §4.3） | [secret-scan-independent.log](logs/secret-scan-independent.log)、[secret-match-detail.log](logs/secret-match-detail.log) |
| 性能矩阵 | `... --test performance_integration -- --ignored --exact core_moments_api_latency_under_1_5_10_concurrency` | 0 | 本轮独立执行：1/5/10 档各 1,142 有效样本、0 失败；Feed P99@10=49.43ms；最长单接口 P99 为 Feed 53.40ms@5 | [performance-independent.log](logs/performance-independent.log) |
| 真实打包 Electron E2E（原测试副本） | 独立构建 `dist`/`dist-electron` 后打包进普通 ACL 临时 `app.asar`，`SYNCWAVE_TEST_EXECUTABLE` 指向打包 `同频.exe`，运行仅调整 import/证据输出路径的 `tests/moments.e2e.mjs` 副本（测试步骤未改） | **1**（两次均失败） | 两次都在“我的朋友圈”→“更换封面”点击处超时；说明见 §4.1 | [e2e-moments-independent.log](logs/e2e-moments-independent.log)、[e2e-moments-independent-retry.log](logs/e2e-moments-independent-retry.log)、[e2e-packaging.log](logs/e2e-packaging.log) |
| 真实打包 Electron E2E（增加稳定等待的独立副本） | 同上，仅在我的朋友圈点击后增加 1.5s 让路由稳定 | 0 | 1/1；文本发布、点赞、详情评论、图片发布/查看、封面设置/读取、作者删除完整流程通过 | [e2e-debug-full.log](logs/e2e-debug-full.log)、[work/e2e/moments.e2e.debug-full.mjs](work/e2e/moments.e2e.debug-full.mjs) |
| 打包 Electron 导航探针 | 真实打包进程，Feed→我的朋友圈，读取 URL/正文/按钮 | 0 | 1/1；页面与“更换封面”按钮真实可见 | [e2e-debug-navigation.log](logs/e2e-debug-navigation.log) |

说明：Identity/Collaboration 的 integration 测试首次调用缺少 `--features integration` 而退出 101，随后使用正确 feature 参数重跑并通过；该次调用错误不计入产品失败。`files-nats.log` 的失败是真实测试失败。

## 4. 发现

### 4.1 阻断性缺口（结论为 failed 的直接原因）

1. **OpenSpec 任务/验收计划多项硬门槛未执行或未完成，且实现者报告明确承认。**
   - `openspec/changes/social-moments/tasks.md` 中以下任务仍未勾选：1.4（实现前失败基线）、4.10（批量 SQL/锁顺序/无 N+1 可执行规则测试）、4.11（全依赖矩阵与 Worker/NATS/PG 重启、文件确认/释放重放）、4.12/6.4（备份/恢复与迁移执行验证）、5.11（UI 对比度/44px/键盘/ARIA/reduced-motion/四档响应式证据）、5.12（完整真实打包 E2E 矩阵）、6.1（完整种子/SQL P99/锁等待）、6.2（完整性能与资源/Outbox 指标）、6.3（完整验收矩阵）、6.5（文档/全工作区门禁）、6.6（独立验收）。
   - [实现者 REPORT.md](../../20261218-apply/REPORT.md) 明确列出未完成项：应用前备份/恢复、10 分钟资源窗口与 CPU/RSS、Files/媒体字节性能、Outbox 长时间故障/毒消息/重放、PostgreSQL 重启后 API 恢复（只验 readiness）、UI 响应式/亮暗色/键盘/无障碍、隐私 UI/视频/取消重试/依赖失败/会话过期等 E2E、完整 `pack:dir`。这些是验收计划 §3–§7 的组成部分，不能由其他通过项抵消。
2. **性能验收数据与要求不完整。**
   - 性能 seed 要求 `≥5,000 用户 / ≥50,000 好友对`；独立检查 Identity 实际用户 162、Collaboration 好友行 1,050（验收结束时，包含本轮测试新增），远低于目标。`performance_integration.rs` 以 `2_000_000_000 + i` 合成作者 ID，并把真实测试用户与 501 个**不存在的合成 ID** 直接插入 `friendships`；不是计划要求的真实用户/真实好友对规模。
   - seed 缺少验收计划要求的若干样本（如 9 图/1 视频性能 fixture、大点赞/大评论动态、0 动态/0 互动用户集合）；性能实现只覆盖有限操作（16 个 op 标签），未覆盖 `file-grants`、`PUT /cover`、图片/视频上传与 Files 字节链路、Outbox 积压/恢复；未记录运行期 CPU/RSS、SQL/锁/连接/Outbox/JetStream 积压与回落、A/B 类拆分及 B 类热点锁等待。
   - 实现者原性能记录 `Feed P99@10=76.93ms` 未达 50ms 目标，且 c=5 `comments_list P99=103.20ms`（报告未讨论该 >100ms 离群值）；**本轮独立复跑**得到 `Feed P99@10=49.43ms`、所有操作均低于 100ms。两轮差异表明当前性能证据不稳定，且单次运行不能支撑容量结论；不把独立复跑结果当作完整性能矩阵通过。
   - `EXPLAIN` 只有单次计划/单次执行时间，没有计划要求的 SQL P99；实现者 `explain-social.log` 的 Feed 单次 Execution Time 34.744ms、存在 `moment_targets` 50k 行 Seq Scan 和逐行隐私 pkey 探针，且报告承认未优化。SQL P99 ≤5/10ms 没有可验证证据。
3. **实现者使用的打包 Electron E2E 原测试在当前工作树上不可复现。**
   - 仅调整 import/证据输出路径、测试步骤未改的 `tests/moments.e2e.mjs` 副本在本轮独立构建的打包 `app.asar` 上连续两次失败，位置都是点击“我的朋友圈”后等待/点击“更换封面”超时（`locator.click` 30s timeout，先 not stable 后 not visible）。日志见 [e2e-moments-independent.log](logs/e2e-moments-independent.log)、[e2e-moments-independent-retry.log](logs/e2e-moments-independent-retry.log)。
   - 通过增加 1.5s 路由稳定等待的独立副本，同一测试完整流程 1/1 通过；说明功能主路径可工作，但原测试存在可复现竞态（“更换封面”同时存在于隐藏 Feed 与用户页；等待条件可能在路由切换前匹配 Feed 按钮），实现者单次通过日志不足以证明 E2E 门禁可靠。
   - 无论按原测试失败还是按已修正副本，完整 E2E 矩阵（视频/隐私/失败/会话过期/取消重试/权限/窄屏/无障碍）均未完成。
4. **受影响的 Files NATS 集成测试当前失败。**
   - `nats_acl_isolates_files_collaboration_and_realtime_users` 在 [nats_events_integration.rs](../../../../../../syncwave-rust/services/files/tests/nats_events_integration.rs#L253) 断言 realtime 用户可读取 `SYNCWAVE_COLLABORATION_EVENTS` stream info，但 [nats.conf](../../../../../../syncwave-rust/deploy/compose/nats.conf#L21) 的 realtime 用户没有 JetStream stream-info 权限，测试稳定失败。该断言可能属于既有 realtime ACL/测试漂移、并非 Social 主体逻辑，但当前工作树的受影响测试门禁为红；实现者 REPORT 的 Files 回归清单没有包含该测试。不能声称受影响门禁全绿。
5. **观测/日志契约未完整实现。**
   - 验收时 `GET http://127.0.0.1:17006/metrics` 只返回 `syncwave_http_requests_total`、`syncwave_health_requests_total{...}`、`syncwave_pg_pool_*`，没有请求错误、依赖失败、Outbox pending/failed/age 等低基数指标；验收计划 §6 要求请求/错误/依赖失败与 Outbox 观测。
   - 契约 §9 要求的结构化日志 code（如 `social_identity_unavailable`、`social_relationship_unavailable`、`social_files_reserve_rejected`、`social_files_reserve_unavailable`、`social_file_verify_*`）在 Social 源码中检索不到；Identity/Collaboration/Files 依赖失败路径未写这些结构化日志，只有 Outbox worker 有部分 code（`social_outbox_*`）。
6. **UI 关系/隐私变更后的旧缓存不失效（隐私契约边界缺陷，代码复核）。**
   - Moments 查询使用 `staleTime: 30_000`（[queries.ts](../../../../../../syncwave-web/src/features/moments/queries.ts#L24)）。联系人移除好友/拉黑动作只通过 `refreshSegments([...])` 走 Chats 的 `confirmAuthoritative`，只刷新/确认 chat 集合（`contacts/blocks/friend_requests/rooms` 等），不触碰 `['moments', ...]` 查询；`useSetPrivacy` 失效 feed/userMoments/moment，但**不失效** `momentsKeys.cover(userId)`。
   - 后果：用户查看过某好友的 Moments/Feed 后，在 30 秒 stale window 内解除好友/拉黑并返回 Moments，客户端仍可能用缓存展示该好友的动态正文、计数与封面 ID（媒体字节仍需新 grant，服务端会拒绝，但文本/元数据与封面状态已经展示）；这不满足 UI 合同“关系/隐私变化后旧内容不再显示”和验收计划“解除好友后旧缓存不继续当新内容”。本轮未做该路径的独立 UI 复现（依据源码与查询失效路径复核），但应按阻断问题修复并补真实 E2E。

### 4.2 已由独立命令确认的其他契约/证据偏差

1. **发布幂等重放（200）响应与契约不一致。**
   - 契约 §5.1 要求 201/200 的 `MomentView` 中 `likes_preview=[]`、`comments_preview=[]`。独立 live probe 在创建并点赞后以相同 `client_moment_id` 重放，返回 200 且 `likes_preview` 长度为 1；冲突 409、删除后重放 410 正确。见 [probe-replay.log](logs/probe-replay.log)。属于响应契约偏差（非安全性问题，但冻结契约测试应捕获）。
2. **严格 JSON/错误行为正向确认。**
   - 独立 live probe：重复 JSON key → 400 `invalid_request` 且不创建动态；未知字段 → 400；未知路径 → 404。见 [probe-social.log](logs/probe-social.log)。未发现“跳过断言/固定成功”的问题。
3. **实现者性能证据文件本身矛盾/缺失。**
   - `docs/engineering/evidence/social-moments/20261218-apply/logs/seed-perf.log` 内容是一次失败（`function sha256(text) does not exist`），但 REPORT 声称它证明 seed/ANALYZE；REPORT 引用的 `logs/analyze-perf.log` 在目录中不存在。独立重新执行当前 seed 脚本退出 0（[seed-rerun.log](logs/seed-rerun.log)），数据库确实已有 seed 行，说明脚本当前可执行，但该证据文件没有更新，不能作为该次 seed 成功记录。
4. **README 文档仍与实现矛盾。**
   - `syncwave-rust/README.md` 第 102 行仍写 `services/social` 只有边界 README、不在 workspace/无 Cargo/迁移/表，与新增 Social 章节（第 361 行起）以及实际实现矛盾；第 1 行二进制数量也未更新。任务 6.5（文档一致性）未完成。
5. **证据未冻结。**
   - 实现者 `REPORT.md` 和 UI 日志在验收期间 17:00–17:02 被并发补充；验收开始时（16:59）的 REPORT 版本与结束前读取的版本不同。工作树源码指纹复核未变化，但“证据绑定被测 revision”的冻结要求在流程上没有满足。

### 4.3 通过项与安全性/隐私检查结论

- **真实依赖通过的部分**：Social 4 个单元测试、7 个真实集成测试（覆盖发布/幂等/Feed/点赞/评论/回复/删除/隐私/selected/excluded/重新加好友/9 图分块/视频/封面/grant/内部 verify/9 图确认分块/并发同键/文件 worker 校验）、schema/migration、Files 上传/下载/迁移/schema/引用生命周期、Identity 会话验证真实路径、Collaboration 联系人回归、依赖故障矩阵、NATS 中断恢复、Web 类型/lint/117 单测/构建、OpenSpec 严格校验、独立构建的打包 Electron 主路径（增加稳定等待后）。
- **权限/隐私服务端路径**：源码复核与真实集成测试显示会话每次校验、好友/拉黑/双向隐私重新判定、不可见资源 404/403、media grant 绑定 user/session/file/TTL 30 秒、issuer/purpose 正确、Files 对 `purpose=moment` 的 grant 只接受 `iss=social`、Files 引用预留 owner/purpose/scope/use 校验、Files worker 将 moment/moment_cover verify 路由到 Social。**未发现 Social 服务端直接把空好友集当作成功、客户端可伪造回复目标作者或未授权 grant 的漏洞。**
- **秘密扫描**：对 84 个本地忽略 env 凭据值扫描 Rust/Web 源码、部署配置与 Social 证据，未发现实际 token/密码/secret key/DSN 凭据泄漏。命中为 MinIO 测试 access key/bucket 测试值（出现在 `development.env.example`、`provision-files-minio.sh`、`files/README.md`；同实现者报告所述 bucket 名称问题）以及测试中的明确伪 Bearer 字符串；未泄漏配套 secret key。该点不构成阻断，但建议把示例文件中的 test access key 改为占位符以免后续误判。

### 4.4 未验证/环境阻塞项（均不能由通过项抵消）

- 未重新执行完整 `pnpm --dir syncwave-web pack:dir`（electron-builder 下载阶段网络超时，沿用既有 Electron runtime + 独立重建 `app.asar`；完整 portable/目录包未验证）。
- 未执行 10 分钟持续资源窗口/CPU/RSS/连接/锁；未做 Files/媒体字节性能、媒体取消与上传链路性能；未验证 Outbox 长时间故障、毒消息/失败记录/DLQ、重复/乱序事件重放、Worker 重启与 PostgreSQL 重启后的 API 恢复（本轮 PostgreSQL 只验 readiness；NATS 中断恢复通过）。
- 未完成 UI 四档响应式（1280/960/760/390）、亮/暗对比度、44px 全量、键盘/焦点/ARIA、reduced-motion；未执行隐私 UI、视频发布/播放、上传取消/重试、依赖失败/会话过期、双账号越权、无障碍截图 E2E。
- 未执行本地开发库应用前备份/恢复校验；未修改其他项目容器/卷，也未清空隔离库。测试栈本轮结束后保持运行，应用与基础设施均恢复健康。
- 未独立重跑全工作区 clippy；实现者报告称 Collaboration crate 既有 clippy 告警导致全工作区门禁失败，本报告未把该既有告警归因于 Social，但任务 6.5 的全门禁仍未达成。

## 5. 结论

**failed。**

通过的真实依赖测试、OpenSpec 校验、Web 单测/构建与故障/NATS 恢复测试证明 Social Moments 的核心服务端路径和部分客户端路径真实可运行；但验收计划要求的多项硬门禁（完整 UI/无障碍/响应式与完整 E2E、完整故障/重放/重启矩阵、备份恢复、完整性能与 SQL P99/资源观测、完整种子规模）未完成，实现者 E2E 原测试不可复现，当前受影响的 Files NATS ACL 测试为红，且存在上述已确认的契约/可观测性/UI 缓存缺陷。因此不能给出 `passed`；未验证项也不能改写为通过。

`passed` 不自动授权提交、合并、推送、归档或生产部署；本次未执行这些操作。建议按本报告 §4.1、§4.2 修复并重跑全部受影响门禁后重新独立验收，且先冻结证据与工作树。

## 6. 独立证据索引

- 独立日志目录：[logs/](logs/)
- 独立脚本目录：[work/](work/)
- 工作树指纹清单：[work/worktree-manifest.txt](work/worktree-manifest.txt)
- 独立构建/打包/E2E 记录：[logs/e2e-packaging.log](logs/e2e-packaging.log)、[logs/e2e-moments-independent.log](logs/e2e-moments-independent.log)、[logs/e2e-debug-full.log](logs/e2e-debug-full.log)
- 性能独立复跑：[logs/performance-independent.log](logs/performance-independent.log)
- 数据库计数检查：[logs/db-inspect-final.log](logs/db-inspect-final.log)
- 被验收的实现者报告：[../../20261218-apply/REPORT.md](../../20261218-apply/REPORT.md)
- 被冻结的规格/合同：[验收计划](../../../../social-moments-acceptance-plan.md)、[契约](../../../../social-moments-contract.md)、[UI 合同](../../../../social-moments-ui-design-contract.md)、[OpenSpec](../../../../../../openspec/changes/social-moments/tasks.md)
