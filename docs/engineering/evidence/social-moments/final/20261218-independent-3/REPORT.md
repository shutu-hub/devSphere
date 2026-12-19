# Social Moments 独立验收报告（第 3 轮 / final attempt 3）

- 验收日期：2026-12-18（Asia/Shanghai，验收窗口约 19:33–19:48）
- 被验收工作树：`C:\Project\开发项目\devSphere`（WSL `/mnt/c/Project/开发项目/devSphere`），分支 `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；Social Moments 及工作区中的其他变更均处于未提交状态。
- 验收人：未参与 Social Moments 实现的新独立 Subagent。
- 结论：**failed**。

> 本次尝试的工作树与证据**没有冻结**：验收期间有并发进程修改了工作树和 `20261218-apply` 证据（详见 §2），因此本报告不是“冻结 revision 的最终通过证据”。本报告结论为 `failed`，同时建议在并发变更结束后对冻结工作树重新执行最终独立验收。
>
> 本报告不预写通过。所有失败/未验证项单独列出，不以其他通过项抵消。

## 1. 验收范围

严格依据 [Social Moments 验收计划](../../../../social-moments-acceptance-plan.md)、[Social Moments 契约](../../../../social-moments-contract.md)、[UI 设计合同](../../../../social-moments-ui-design-contract.md)、[OpenSpec change tasks](../../../../../../openspec/changes/social-moments/tasks.md) 与根 `AGENTS.md`。

范围：Social 服务朋友圈核心闭环（`services/social`、`syncwave_social` 数据库/角色/迁移/Outbox）、Identity/Collaboration/Files 的窄扩展、Electron/React 客户端、真实依赖集成、SQL/索引/性能、故障恢复、迁移、UI/无障碍、观测/秘密，以及证据绑定和任务勾选状态。非范围（不作缺陷）：通知/推送、WS 朋友圈帧、统一 `/v1/sync` Social 片段、公共时间线、好友标签可见性、位置、@提醒、编辑/审核/举报/搜索/转发、生产部署/签名/归档。

约束执行情况：验收期间未提交、未推送、未归档、未切换分支、未部署、未执行 `down -v`、未清理其他项目数据、未修改实现代码/OpenSpec/冻结合同；仅在本验收目录 `docs/engineering/evidence/social-moments/final/20261218-independent-3/` 写入报告、日志与验证脚本。真实测试在隔离 Compose project `syncwave-social-it`（loopback 17001/17002/17003/17005/17006）上执行，未操作其他项目 live 栈。测试在隔离库中产生真实用户/动态等行（行数见 §3.7）；本轮无障碍 E2E 只暂停/停止并恢复了 `social-it-social` 一个容器。

## 2. Revision / 工作树状态（关键问题）

### 2.1 工作树指纹

- 验收开始快照：382 个相关源码/测试/部署/OpenSpec/合同/构建清单文件，清单指纹 `52a992a8d95a6e241b4d65e88ca75cfca0cec4eaf630bbf7e94cc53828304a08`（[work/worktree-manifest-113538.txt](work/worktree-manifest-113538.txt)）。
- 验收结束快照（19:46:38）：382 个文件，指纹 `bf5c82064dd1a91f3840b1eacba26ab60e6b5e9ae16233d8bab1b04b3defb8ec`（[work/worktree-manifest-final.txt](work/worktree-manifest-final.txt)）；期间变化文件：`syncwave-rust/services/collaboration/tests/conversation_read_integration.rs`、`syncwave-rust/services/collaboration/README.md`。相关 mtime/哈希见 [work/final-state.txt](work/final-state.txt)。
- 起始 HEAD/分支与快照范围见 [logs/git-state-113526.txt](logs/git-state-113526.txt)。

### 2.2 验收期间的并发修改 / 证据非冻结

验收由 lead 于 19:33:24 启动；随后观察到（不在本验收目录内）：

| 时间（+08） | 变化 | 影响 |
|---|---|---|
| 19:34:30 | `syncwave-web/tests/moments.e2e.mjs`（13,559B）与 `syncwave-web/src/features/moments/comment-thread.tsx`（13,901B）被修改 | 当前 Moments E2E 测试与 UI 源码晚于 `20261218-apply` 的 E2E 日志 |
| 19:35:12–13 | `syncwave-web/dist/index.html`、`dist-electron/main.cjs` 重新构建 | 当前构建产物晚于 apply 的 UI/构建证据 |
| 19:35:55 | 另一并发变更生成新的打包运行时 `%TEMP%\syncwave-moments-wechat-*\win-unpacked\resources\app.asar`（sha256 `7535CD50…`） | 当前打包产物晚于 apply E2E 证据；另有并发变更的证据目录 `desktop-chat-reference-parity/20261218-moments-wechat/` |
| 19:36:03–19:36:34 | 并发进程向 `20261218-apply/e2e-a11y/`、`e2e-interactions/` 写入新截图/证据 | apply 证据在验收期间仍被修改 |
| 19:36:05 | `20261218-apply/RULE-BASELINE.md` 被修改 | 关键任务 1.4 的证据在验收期间又变化 |
| 19:36:44 / 19:42:43 | `collaboration/tests/conversation_read_integration.rs`、`collaboration/README.md` 被修改 | 工作树在验收期间持续变化 |
| 19:38–19:43 | 另一并发进程（`openim-im-parity`）在共享隔离栈上运行 cargo 测试并写其证据 | 环境/数据库非独占 |

此外，`desktop-chat-reference-parity/20261218-moments-wechat/validated-e2e.log`（19:37）显示该并发变更在最新打包运行时上运行了 7 个 Moments E2E（a11y 4 个、interactions、pagination、主 E2E）并全部通过；这属于**另一个变更的证据**，不能替代 Social Moments 的冻结证据，只作为当前工作树 UI 测试可工作的旁证。

结论：本尝试不满足验收计划 §7“所有受影响代码、OpenSpec、契约、UI 合同、迁移、环境/脚本和证据绑定同一被测 revision/工作树指纹”的硬要求。证据日志与当前源码/测试的 mtime 对应关系也直接显示绑定失效：

- `syncwave-rust/services/social/tests/moments_integration.rs` mtime `19:27:44`，而 `20261218-apply/logs/social-moments-integration.log` mtime `19:26:11`；
- `performance_separation_integration.rs` mtime `19:27:44`，而 `performance-a-class.log` `19:01:10`、`performance-b-class.log` `19:02:04`；
- `syncwave-web/tests/moments.e2e.mjs` / `comment-thread.tsx` mtime `19:34:30`，而 apply 的 `e2e-moments*.log` 为 `19:29:41–19:31:02`；
- `RULE-BASELINE.md` mtime `19:36:05`（验收开始后）。

本报告的独立复跑（§3）均针对上述当前源码状态执行；其中 Social/Web 相关文件在本验收核心复跑期间未再变化（最终指纹变化仅为两个 collaboration 文件）。

## 3. 独立执行的命令与结果

全部日志位于 [logs/](logs/)，验证脚本位于 [work/](work/)。

### 3.1 静态/契约/前端

| 检查 | 命令 | 退出码 | 结果 | 日志 |
|---|---|---:|---|---|
| OpenSpec strict | `openspec validate social-moments --strict` | 0 | `Change 'social-moments' is valid` | [logs/openspec-validate.log](logs/openspec-validate.log) |
| Web 类型检查 | `pnpm --dir syncwave-web typecheck` | 0 | 通过 | [logs/web-typecheck.log](logs/web-typecheck.log) |
| Web lint | `pnpm --dir syncwave-web lint` | 0 | 通过（0 warning/error） | [logs/web-lint.log](logs/web-lint.log) |
| Web 单元/合同 | `pnpm --dir syncwave-web test` | 0 | **118/118** 通过 | [logs/web-unit.log](logs/web-unit.log) |
| 本地 env 忽略 | `git check-ignore -v`（`social.social-it.env`、`social.it.infra.env`、`files.social-it.tests.env`、`social.tests.social-it.env`） | 0 | 全部命中 `.gitignore` 第 7/8 行 | [logs/env-ignore-check.log](logs/env-ignore-check.log) |

### 3.2 Social 真实依赖 Rust 测试（WSL Docker，`run-cargo-social-it.sh`）

| 测试 | 结果 | 日志 |
|---|---|---|
| `cargo test -p syncwave-social --lib --locked` | **4/4**，0 failed，EXIT=0 | [logs/social-unit.log](logs/social-unit.log) |
| `... --features integration --test moments_integration -- --test-threads=1` | **7/7**，53.60s，EXIT=0（发布/Feed/点赞/评论/回复/删除/隐私/selected/excluded/重新加好友/九图/视频/cover/grant/内部好友接口/并发幂等/Files Worker verify） | [logs/social-moments-integration.log](logs/social-moments-integration.log) |
| `... --test moments_transaction_integration -- --test-threads=1` | **2/2**，44.32s，EXIT=0（错误 purpose 无动态；20 条批量 preview；并发点赞/评论计数收敛；删除根评论计数） | [logs/social-transaction-integration.log](logs/social-transaction-integration.log) |
| `... --test schema_contract` | **2/2**，EXIT=0（8 表、FK=0、runtime DML、约束负向） | [logs/social-schema.log](logs/social-schema.log) |
| `... --test migration_contract` | **3/3**，EXIT=0（重复迁移、fresh 迁移、失败回滚/重试、runtime 不能 DDL） | [logs/social-migration.log](logs/social-migration.log) |
| 性能 A 类（干净复跑）`... --ignored --exact a_class_independent_users_and_moments_under_1_5_10` | 1/1 通过；1/5/10 并发各 **1,154** HTTP 样本，0 failed；总 P99 `17.56 / 24.00 / 31.39ms`；`a_feed` P99 `19.53 / 26.47 / 39.85ms`；**P99@10 ≤50ms 目标满足** | [logs/social-performance-a-clean.log](logs/social-performance-a-clean.log) |
| 性能 B 类 `... --ignored --exact b_class_single_hot_moment_under_1_5_10` | 1/1 通过；1/5/10 各 **1,500** 样本，0 failed；总 P99 `8.32 / 14.14 / 32.47ms`（硬门槛 <100ms 满足） | [logs/social-performance-b.log](logs/social-performance-b.log) |
| 性能 A 类（首次，与本次 E2E 并发） | 1/1 通过，样本数与失败数同上；P99@10 总 `54.13ms`、`a_feed` `68.42ms` | [logs/social-performance-a.log](logs/social-performance-a.log) |

说明：性能 A 首次运行与本次独立 Electron E2E 同时进行，读数受本次自造并发负载影响，**不作为容量结论**；在其后无并发测试时重跑的干净结果（`social-performance-a-clean.log`）复现了实现者报告的目标区间（实现者 A 总 P99@10 30.30ms、Feed 36.34ms）。本报告以干净复跑为独立性能证据，但单次运行仍不能支撑长期容量结论。

### 3.3 真实打包 Electron E2E

- 使用另一并发变更刚生成的打包运行时复制到本验收自有普通 ACL 临时路径 `C:\Users\殊途\AppData\Local\Temp\syncwave-indep3-e2e`；`同频.exe` sha256 `8485115B9AE1938D40939F363313828462097F8A65DDC97DB1E9C60F98057173`、`resources/app.asar` sha256 `7535CD505D54674E01292D73FF90A44C2723887E76EE56D03F8CF199AD88D23C`（与 `dist` 19:35:12-13、`comment-thread.tsx` 19:34:30 的当前源码状态对应）。
- 主 E2E：`node --test --test-concurrency=1 tests/moments.e2e.mjs`（cwd `syncwave-web`，环境 `SYNCWAVE_TEST_EXECUTABLE=<打包 exe>`、`SYNCWAVE_MOMENTS_EVIDENCE=<本验收 e2e 目录>`）→ **1/1 通过**，18.0s，EXIT=0。覆盖好友 Feed、文本发布、点赞/取消、详情评论、单图/多图发布与查看、视频发布与播放、封面设置与 Feed 读取、作者删除、全文展开/收起、头像解析和滚动约束；截图见 [e2e/](e2e/)，日志 [logs/e2e-moments.log](logs/e2e-moments.log)。
- 无障碍 E2E：使用仅替换 import 与本验收证据输出路径的 `moments-a11y` 副本（[work/moments-a11y.independent3.mjs](work/moments-a11y.independent3.mjs)）→ **4/4 通过**，25.0s，EXIT=0：空态/发布器、1280/960/760/390 四档无横向溢出、1280/390 对比度与 44px 目标、焦点约束、reduced-motion、非好友权限拒绝、Social 慢时真实加载、Social 停服错误与恢复重试；截图见 [e2e-a11y/](e2e-a11y/)，日志 [logs/e2e-moments-a11y.log](logs/e2e-moments-a11y.log)。该测试期间只停止/暂停/恢复 `social-it-social`，结束后 5 个服务 `/health/ready` 均为 200（[logs/live-health-metrics.txt](logs/live-health-metrics.txt)）。
- 未使用假数据/固定成功响应；`--no-sandbox` 未使用；sandbox/CSP 未关闭。

### 3.4 独立的只读数据库核对（[work/db-check.sh](work/db-check.sh)，EXIT=0，[logs/db-check.log](logs/db-check.log)）

- `syncwave_social`：8 张业务表、FK=0、UUID 列=0；当前（含本轮/并发测试新增行）`moments=116,890`、`moment_media=300,332`、`moment_targets=50,022`、`moment_privacy=20,034`、`moment_likes=1,005,086`、`moment_comments=1,123,040`、`moment_covers=1,044`。
- 代表性样本：9 媒体动态 **22** 条、视频媒体 **31** 条；热点动态 `1001000200` 的存储 counts 与行数均为 5,000/5,000；样本区间计数不一致 **0**、孤立 media **0**。
- Identity 用户 11,007（其中既有 seed 零动态用户 100 个）；Collaboration 好友对 77,729；seed 用户 `2000000000` 的好友数 559（500 seed + 测试新增）。
- Files 当前 `files=102,291`、`file_references=300,224`（其中 `moment=300,188`、`moment_cover=35`、`room_avatar=1`）。
- 本报告不把测试新增行当作生产容量；验收计划最低规模门槛均已超过。

### 3.5 未在本轮独立重跑的项目（明确列出，不假设成功）

由于隔离栈与其他活跃进程共享、部分脚本会停止 Identity/Collaboration/Files/PostgreSQL/NATS，本轮为“有意义的关键子集”未执行以下项目；它们仅作为被验收实现者/上一轮验收的证据被审阅，**不视为本轮通过**：

- 故障/恢复脚本（未运行，未产生本轮退出码）：`bash docs/engineering/evidence/social-moments/20261218-apply/scripts/run-failure-matrix-social-it.sh`、`run-nats-outage-social-it.sh`、`run-postgres-restart-social-it.sh`。它们会停止/重启 Identity、Collaboration、Files、PostgreSQL、NATS 或 Worker，本轮环境有并发测试在共享栈上运行，故未执行。
- 其他 crate 测试（未运行）：`cargo test -p syncwave-files --features integration --test migration_contract|schema_contract|upload_download_integration|reference_lifecycle_integration|nats_events_integration ...`、`cargo test -p syncwave-identity --lib --locked`、`cargo test -p syncwave-identity --features integration --test auth_integration -- --exact internal_session_verify_and_batch_allowlist_are_real`、`cargo test -p syncwave-collaboration --lib --locked`、`cargo test -p syncwave-collaboration --features integration --test contacts_integration -- --exact friend_queries_ids_detail_and_privacy_are_real`。
- 其余打包 Electron E2E（未运行）：`node --test --test-concurrency=1 tests/moments-privacy.e2e.mjs`、`tests/moments-interactions.e2e.mjs`、`tests/moments-pagination.e2e.mjs`、`tests/moments-resilience.e2e.mjs`、`tests/moments-session.e2e.mjs`。当前 apply 日志均已审阅且显示通过，但运行时间早于 19:34:30 的 UI 源码修改。
- 媒体/soak 性能（未运行）：`cargo test -p syncwave-social --features integration --test performance_media_integration --locked -- --ignored ...`、`bash .../scripts/run-soak-social-it.sh`。
- 完整打包（未运行）：`pnpm --dir syncwave-web pack:dir`（实现者记录 electron-builder 下载阶段网络超时，本轮未重试）。
- 全量秘密扫描（未重跑）：实现者 `logs/secret-scan.log` 与证据脚本存在，本轮只独立复核了 env 忽略与证据内容。
- 全工作区 `cargo fmt --check`、`cargo check --workspace --locked`、全工作区/指定 crate `cargo clippy` 本轮未重跑（实现者日志显示通过/既有 warning）；本轮实际编译了 Social 测试所需的 workspace 依赖。

## 4. 审阅的证据

- 冻结合同/计划/任务：[验收计划](../../../../social-moments-acceptance-plan.md)、[契约](../../../../social-moments-contract.md)、[UI 合同](../../../../social-moments-ui-design-contract.md)、[tasks.md](../../../../../../openspec/changes/social-moments/tasks.md)、`AGENTS.md`。
- 实现者证据：[REPORT.md](../../20261218-apply/REPORT.md)（sha256 `ecb23557…`，mtime 19:26:23）、[RULE-BASELINE.md](../../20261218-apply/RULE-BASELINE.md)（mtime 19:36:05，验收期间修改）、[ACCEPTANCE-MATRIX.md](../../20261218-apply/ACCEPTANCE-MATRIX.md)（mtime 19:25:41）、[BASELINE.md](../../20261218-apply/BASELINE.md)。
- 证据日志：`openspec-validate.log`、`ui-typecheck/lint/test/build.log`、`social-unit.log`、`social-moments-integration.log`、`social-schema.log`、`social-migration.log`、`seed-perf/analyze-perf/seed-counts/seed-*-representative.log`、`explain-social.log`、`explain-files.log`、`sql-p99-social.{md,json}`、`sql-p99-files.{md,json}`、`performance-a-class.log`、`performance-b-class.log`、`performance-media.log`、`performance-social-it.log`、`soak-social-it.log`、`soak-resources.log`、`failure-matrix-social-it.log`、`nats-outage-social-it.log`、`postgres-restart-social-it.log`、`observability-dependency.log`、`backup-restore.log`、`preapply-migration-rehearsal.log`、`moments-transaction-integration.log`、`e2e-moments*.log`、`electron-fixture-e2e.log`、`files-nats-integration.log`、`gitignore-env-check.log` 等。
- 前两轮独立验收报告：[第 1 轮](../20261218-independent/REPORT.md)、[第 2 轮](../20261218-independent-2/REPORT.md)。
- 并发变更证据（仅作状态/旁证）：`desktop-chat-reference-parity/20261218-moments-wechat/`（REPORT、validated-e2e.log、package sha256）。
- 代码/脚本审阅：`syncwave-rust/services/social/src/{moments,outbox,http,lib,state}.rs`、`services/social/migrations/0001_social_moments_init.sql`、相关 tests、`crates/platform/src/telemetry.rs`、`deploy/compose`、evidence 脚本（`run-*.sh`、`preapply-migration-rehearsal-social-it.sh`、`backup-restore-check-social-it.sh`）、Web `PROTOCOL_VERSION=4` 与 Realtime `protocol_v5` 的当前状态。

## 5. 高风险领域逐项判定

| 领域 | 判定 | 依据与说明 |
|---|---|---|
| 服务边界/数据所有权/迁移/角色 | **通过（独立复验部分）** | Social schema/migration 真实测试 2/2、3/3 独立通过；DB 8 表、FK=0、UUID=0；Files 0002 与旧行升级由实现者测试和独立第 2 轮覆盖，本轮未重跑。 |
| 身份/权限/可见性/双向隐私/受众 | **通过（本轮集成复验）** | `moments_integration` 7/7 独立通过，覆盖本人/好友/非好友/隐私/selected/excluded/解除后重加/越权；未发现 Social 把空好友集当成功或客户端伪造回复对象的问题。此前两轮的真实探针结论仅作参考，本轮未重跑权限探针。 |
| 幂等/事务/并发/计数 | **通过（独立复验）** | `moments_transaction_integration` 2/2 独立通过：错误 purpose 无动态行、20 条批量 preview、并发点赞/评论计数收敛、删除根评论计数；`moments_integration` 含并发同键/删除/重放。 |
| Files 上传/引用/Outbox 全链 | **通过（独立集成路径）** | 本轮 `moments_integration` 中的 cover/grant/九图/视频/Outbox Worker/Files Worker verify 通过；Files 专项套件与 NATS 毒消息/重放本轮未重跑（其日志见实现者证据）。 |
| SQL/索引/P99/性能 | **通过，有明确限制** | 25 个 SQL 形状 ×1000 次（`sql-p99-social.md`）：24 个满足预算；`feed_500_friends` P99=35.070ms 超 10ms，实现者已按要求记录为容量限制（契约允许“优化或记录容量限制”）。干净重跑 A 类 1/5/10 每档 1,154 样本、0 失败，P99@10 目标满足；B 类 1,500/档、P99@10=32.47ms。**限制**：性能矩阵未单独覆盖 `PUT /v1/moments/cover` 与“回复创建”，soak 未采样 JetStream 积压及压力后回落（见 §7）。 |
| 故障/恢复矩阵 | **部分（证据存在，本轮未独立重跑；实现者自认有缺口）** | 已审阅 failure matrix（4/4）、NATS outage/recovery（2 phase）、PostgreSQL 重启（3 phase）与 Files poison/DLQ/重放测试日志；但实现者 REPORT §4 自认“Outbox 长时间故障/毒消息/重放”矩阵仍未执行，Social outbox 的长故障 poison/failed 记录本轮无独立运行证据。 |
| UI/E2E/无障碍/响应式 | **通过（主路径与无障碍独立复跑），但存在阻塞项与绑定失败** | 主 E2E 1/1、a11y 4/4 独立通过（真实打包、真实服务）。暗色主题未在应用激活（无 `.dark` 切换/系统媒体查询），按计划“如已支持”视为不适用。**阻塞**：联系人资料内“解除好友/拉黑”写入路径仍受 Web `PROTOCOL_VERSION=4` 与工作树 Realtime `protocol_v5` 不一致影响（`relation-actions.ts` 调用 `isProtocolBlocked` 保护），关系变更后的 Moments UI 缓存失效只有单测，未完成真实 UI E2E；apply 的 privacy/interactions/pagination/resilience/session 日志早于 19:34:30 的 UI 源码变更。 |
| 观测/秘密/文档 | **基本通过，有限制** | env 文件已纳入 `.gitignore`（`git check-ignore` 确认）；`/metrics` 当前有请求/健康/连接池/Outbox pending/failed/age，依赖失败与 5xx 计数器为首次自增后才出现（实现者 `observability-dependency.log` 已证明停服后出现）；本轮未重跑全量秘密扫描。文档/门禁见 §6。 |
| 证据绑定/工作树冻结 | **失败** | §2：验收期间有并发修改（Moments UI/测试/打包产物、collaboration 文件、apply 证据、RULE-BASELINE），apply 日志早于当前源码/测试；不满足同一 revision/指纹绑定。 |
| 任务 1.4 | **失败（未满足）** | 见 §6.1，实现者自认且 lead 确认无更早证据。 |

## 6. 任务清单状态（`openspec/changes/social-moments/tasks.md`）

验收结束时 `tasks.md`（sha256 `ddb66ac9…`，mtime 19:26:18）仅 **1.4** 与 **6.6** 未勾选；其余任务均为 `[x]`。但“勾选”不等于独立验收通过：

### 6.1 任务 1.4（未勾选，本报告认定不满足）

- 任务要求：**先写**每个核心规则的规则断言/真实失败基线的计划记录，后续实现替换为真实依赖通过证据，且不得删除断言。
- 当前仅有的 [RULE-BASELINE.md](../../20261218-apply/RULE-BASELINE.md)（mtime 19:26:02，验收期间 19:36:05 又修改）是**最终补录**，其自身明确写明：
  - “实现前的完整失败运行时间序列未在本证据目录留存”；
  - “本文件无法证明‘失败基线运行早于实现’的时间顺序”。
- 未发现任何实现前失败运行日志或时间序列；实现者 [REPORT.md](../../20261218-apply/REPORT.md) §4/§5 也承认“1.4 的预实现失败基线记录……无法证明实现前时间顺序”。
- 结论：当前测试保留了大量负向/规则断言（通过项），但 **1.4 的“先写失败基线”过程门禁没有被当前任何 artifact 满足**，且该缺口无法通过事后补录追溯修复。lead 也已确认没有更早证据。若需正式通过，必须明确豁免/修订该任务（经用户授权）或按流程重做并保留可验证时间顺序；不能用当前通过结果改写。

### 6.2 任务 6.6（未勾选）

本报告即第 3 次独立验收输出；但由于工作树/证据未冻结、结论为 `failed`，6.6 的最终验收门禁仍未完成，需要在冻结 revision 上重新执行。

### 6.3 已勾选但证据/矩阵仍为部分或阻塞的任务（与“全部完成”不一致）

- **4.12 / 6.4（本地开发库应用前备份/恢复与迁移）**：[preapply-migration-rehearsal-social-it.sh](../../20261218-apply/scripts/preapply-migration-rehearsal-social-it.sh) 实际是在**新建临时 PostgreSQL 容器**内创建空库、执行迁移并 dump/restore 验证；实现者 REPORT §4.5 明确“原隔离测试栈此前已迁移，未切换 live/开发库”，`backup-restore.log` 是应用后的 dump/restore。因此验收计划 §2/§7 要求的“本地开发库应用前备份/恢复校验”未被证据满足。
- **5.9 / 5.10（关系资料/隐私/封面 UI 与缓存生命周期）**：当前 Web 仍为协议 v4，关系写入被 `isProtocolBlocked` 阻止；解除好友/拉黑后的真实 UI 路径与缓存失效 E2E 未完成（`ACCEPTANCE-MATRIX.md` 同项为 partial）。隐私双向开关的 UI 已由 `moments-privacy.e2e.mjs` 覆盖（含反向隐藏的 API 断言），但 apply 日志早于 19:34:30 的 UI 源码修改。
- **6.2 / 6.3（性能与完整矩阵）**：`ACCEPTANCE-MATRIX.md` 仍有 `partial`（CPU/内存/连接/锁/Outbox/JetStream 积压与回落、关系变更 UI、seed 被拉黑/解除好友样本）；实现者 REPORT §4 也列出未执行项。6.3 虽勾选但验收计划 §7 的“完整矩阵”并未全部落在当前证据中。
- **6.1**：SQL P99 的 Feed 500 好友超 10ms（35.070ms）已按允许方式记录为容量限制；此项本身不是伪造，但容量限制必须在最终结论中保留（本报告已列）。
- **4.11 / 6.3 的故障恢复**：实现者自认“Outbox 长时间故障/毒消息/重放矩阵仍未执行”（REPORT §4.4/§4.7）；因此“完整故障/恢复矩阵”的勾选缺乏支持。
- **6.5**：实现者日志显示 OpenSpec/Web/Rust 门禁执行；全工作区 clippy 存在既有 Collaboration warnings，本轮未重跑；本轮独立通过了 OpenSpec/Web 类型/lint/单测与本轮 Social 测试编译。

## 7. 明确未解决/阻塞项（不被其他通过项抵消）

1. **任务 1.4 未满足**（过程门禁；实现者自认，lead 确认无更早证据）。
2. **工作树/证据未冻结**：验收期间 Moments UI/测试/打包产物与 other-change 文件被修改，apply E2E/测试日志早于当前源码/测试，且 `RULE-BASELINE.md`/apply 截图在验收中被写入；不满足同一 revision/指纹绑定。
3. **本地开发库应用前备份/恢复/迁移未执行**：只有临时空库演练与应用后 dump/restore，未对实际本地开发/隔离库做应用前备份恢复校验；这是验收计划 §2/§7 的明确门禁。
4. **关系写入 UI 路径阻塞**：Web 协议 v4 与 Realtime 协议 v5 不一致，联系人资料内解除好友/拉黑无法完成；解除好友/拉黑后的 Moments 缓存失效缺少真实 UI E2E（仅有单测）。
5. **seed 样本缺失**：验收计划要求的“被拉黑/解除好友样本”未在 seed 中建立（仅测试用户覆盖），`ACCEPTANCE-MATRIX.md` 自认 partial。
6. **性能矩阵覆盖不完整**：A/B/媒体性能未单独覆盖 `PUT /v1/moments/cover` 与回复创建；soak 未采样 JetStream 积压/压力后回落（计划 §4 明确要求 Outbox/JetStream 积压与回落）。
7. **故障恢复部分未独立重跑**：故障矩阵、NATS 中断、PostgreSQL 重启、Files poison/DLQ/重放本轮未重跑；Social Outbox 长故障/毒消息/失败记录重放无独立执行证据（实现者自认）。
8. **完整打包 `pack:dir` 未重跑**：实现者记录 electron-builder 下载网络超时；本轮使用并发变更新生成的打包运行时副本验证（普通 ACL、sandbox 保留），未验证新完整 portable/目录包。
9. **多套 E2E 未独立重跑**：privacy/interactions/pagination/resilience/session 仅审阅 apply 日志，其运行时间早于当前 UI 源码修改；当前最新打包上由另一变更运行的 7 个 E2E 不能替代 Social 的独立冻结证据。
10. **Feed 500 好友 SQL P99 > 10ms**：35.070ms，已记录为容量限制（允许记录，但必须保留）。

## 8. 最终结论

**failed。**

本轮独立复跑证实了当前工作树上相当一部分真实功能可工作：OpenSpec strict 通过；Web 类型/lint/118 项单测通过；Social 4/4 单测、7/7 真实集成、2/2 事务、2/2 schema、3/3 迁移、干净 A/B 性能复跑均通过；真实打包 Electron 主 E2E 1/1、无障碍 E2E 4/4 通过；DB 结构/规模/代表性样本与 env 忽略修复均已核对通过。

但以下硬要求不能通过这些结果抵消：

- **任务 1.4 没有满足**：没有实现前失败基线/断言计划的可验证时间序列，当前 `RULE-BASELINE.md` 是事后补录且自认无法证明时间顺序；`tasks.md` 仍将其留空。
- **证据与工作树没有冻结/绑定同一 revision**：验收期间有并发修改，apply 日志早于当前源码/测试，证据仍在被写入；本尝试因此不是冻结版本的最终验收。
- **本地开发库应用前备份/恢复/迁移门禁未满足**：仅有临时空库演练。
- 关系写入 UI 路径被协议 v4/v5 不一致阻塞；seed 被拉黑/解除好友样本缺失；性能矩阵与故障恢复矩阵仍有明确未覆盖/自认未执行项。

因此本尝试结论为 `failed`，且 `passed` 若将来给出也不自动授权提交、合并、推送、归档或生产部署；本轮未执行这些操作。建议先解决/明确决策 1.4 与本地开发库备份恢复门禁、修复协议对齐并补齐性能/故障矩阵与证据绑定，然后在**冻结工作树**上重新执行最终独立验收。

## 9. 本验收证据索引

- 本报告：[REPORT.md](REPORT.md)
- 日志目录：[logs/](logs/)（包含所有本轮独立命令日志）
- 验证脚本/指纹：[work/](work/)（`snapshot.sh`、`final-snapshot.sh`、`run-key-tests.sh`、`db-check.sh`、`moments-a11y.independent3.mjs`、`worktree-manifest-*.txt`、`final-state.txt`）
- 主 E2E 截图：[e2e/](e2e/)；无障碍截图：[e2e-a11y/](e2e-a11y/)
- 被验收实现者证据：[../../20261218-apply/REPORT.md](../../20261218-apply/REPORT.md)、[ACCEPTANCE-MATRIX.md](../../20261218-apply/ACCEPTANCE-MATRIX.md)、[RULE-BASELINE.md](../../20261218-apply/RULE-BASELINE.md)
- 冻结合同/任务：[验收计划](../../../../social-moments-acceptance-plan.md)、[契约](../../../../social-moments-contract.md)、[UI 合同](../../../../social-moments-ui-design-contract.md)、[tasks.md](../../../../../../openspec/changes/social-moments/tasks.md)
- 前两轮独立验收：[第 1 轮](../20261218-independent/REPORT.md)、[第 2 轮](../20261218-independent-2/REPORT.md)
