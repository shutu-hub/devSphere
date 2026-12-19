# Social Moments 独立验收报告（第 4 轮 / final attempt 4）

- 验收日期：2026-12-18（Asia/Shanghai，主要验收窗口约 23:03–23:20；WSL UTC 15:03–15:20）
- 被验收工作树：`C:\Project\开发项目\devSphere`（WSL `/mnt/c/Project/开发项目/devSphere`），分支 `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；Social Moments 内容仍为未提交/未跟踪工作树。
- 开始指纹（2026-12-18 23:03:52 +08，清单 [work/source-manifest-150352.txt](work/source-manifest-150352.txt)）：517 个源码/测试/部署/OpenSpec/合同文件，清单 SHA-256 `85cdfdeb40bb19e1e09973ec7380a9adc889142dd0f3cf9e849f96a51f9360b0`。
- 结束指纹（2026-12-18 23:20:14 +08，清单 [work/source-manifest-152014.txt](work/source-manifest-152014.txt)）：517 个文件，清单 SHA-256 `5d5a5ba283aee55e60844d642e4837e0c5cf367417d6161f6f86161cff534aa2`。两次指纹差异**仅**为并发进程在 23:04:24 修改的 `syncwave-web/tests/desktop-workspaces.e2e.mjs`（非 Social 验收测试）；Social/Contacts UI、协议、Rust 与 OpenSpec 源文件在验收窗口内未再变化。
- 被测打包应用（普通 ACL 临时目录中的当前 `release/win-unpacked`，已用于独立 E2E；临时副本已删除）：`同频.exe` SHA-256 `43E641E6CF2B40998E0D542F387E64604D1A3F3FD06151C5B5BE72F4E6C3D175`，`resources/app.asar` SHA-256 `0C4BC9116C00C84E062AE0237F4EA47A4490F9648FC9F691387D98C08707164B`，构建时间 2026-12-18 23:03:18 +08。
- 验收证据清单：起始 359 文件 SHA-256 `4abc5a557efd692b9cd92ab44deec1440403dd599b542326bdb8cc633196453e`，结束 360 文件 SHA-256 `fe91b24b9831acc5ec2db5bb4b4ce23b4fbe48a504975e87248c31d66ccf818d`（期间另一进程新增一张 apply 截图）。
- **结论：passed**

> 本报告由未参与 Social Moments 实现的独立 Subagent 编写。按用户明确选择，本报告在**当前非冻结工作树**上执行并记录所有并发变化，而不是假装冻结。验收期间未提交、推送、归档、切换分支、生产部署、执行 `down -v`、清理其他项目数据或修改实现/OpenSpec/冻结合同；验收证据写入本次 attempt 目录。例外披露：未修改的 `tests/chat-contacts.e2e.mjs` 会写 `syncwave-web/test-results/contacts-1280.png` 与 `contacts-390.png`，本轮直接运行该原始测试时刷新了这两个既有生成截图；不涉及源码/合同/实现。打包应用的普通 ACL 临时副本在测试结束后删除。真实依赖测试只操作隔离栈 `syncwave-social-it`。

## 1. 范围与依据

按 [Social Moments 验收计划](../../../../social-moments-acceptance-plan.md)、[Social Moments 契约](../../../../social-moments-contract.md)、[UI 设计合同](../../../../social-moments-ui-design-contract.md)、[OpenSpec tasks](../../../../../../openspec/changes/social-moments/tasks.md)、根 `AGENTS.md` 与本轮 [USER-DECISIONS.md](../../20261218-apply/USER-DECISIONS.md) 执行。范围包括 Social 服务/数据库/角色/迁移/Outbox、Identity/Collaboration/Files 的窄扩展、Electron/React 客户端、真实依赖集成、SQL/性能、故障恢复、UI/无障碍、安全/观测/证据绑定。非范围（通知、WS 朋友圈帧、统一 `/v1/sync` Social 片段、公共时间线、好友标签、位置、@提醒、编辑/审核/举报/搜索/转发、生产部署/签名/归档）未作为缺陷。

## 2. 快照、并发与证据状态（重要）

1. **验收窗口内的工作树变化**：23:04:24 仅 `syncwave-web/tests/desktop-workspaces.e2e.mjs` 被并发进程修改（非 Social 验收）；当前 Social/Contacts UI 最新 mtime 为 23:02:32，打包产物构建于 23:03:18，早于本次 E2E 复跑。最终源码指纹已按此披露。
2. **验收开始前/期间的失败与修复**：`20261218-apply/logs/e2e-moments-privacy.log`、`e2e-moments-relations.log`、`e2e-chat-contacts.log` 在 22:58–23:01 记录过失败（等待“更多联系人操作”超时）；随后 22:57/23:02 的 UI 源码修改和 23:03:18 的重新打包进入当前工作树。实施者 `REPORT.md` 仍为 21:40:59 版本，未记录这些中间失败，仍声称关系 E2E 通过；**该报告相对于当前证据已过时**。本轮独立复跑（23:06 以后）在 23:03:18 打包产物上使 privacy、relations、chat-contacts 全部通过（见 §5.3）。这是证据卫生/一致性限制，不是当前功能失败；归档前应刷新 apply 报告与矩阵。
3. 用户明确选择的“当前非冻结工作树继续验收”已执行；本报告不把任何并发变化静默冻结。最终证据以本轮独立日志、当前源码指纹和 23:03:18 打包产物为准。

## 3. 环境、数据与约束

- WSL Ubuntu-22.04 + Docker；隔离 Compose project `syncwave-social-it`、网络 `syncwave-social-it_default`；基础设施 PostgreSQL 17、Redis 7、NATS 2.11、MinIO `RELEASE.2025-07-23T15-54-02Z`；应用 loopback `17001/17002/17003/17005/17006`，验收结束时五个 `/health/ready` 均 200（[logs/live-health-metrics.txt](logs/live-health-metrics.txt)）。
- **环境偏差（已由 lead 确认保留披露）**：运行故障脚本时，宿主 loopback 端口 `45432` 被另一项目（`family-office-test` 的 OpenFGA 客户端，非本验收所有）占用，导致隔离 PostgreSQL 容器无法在 `45432` 重启。为恢复隔离栈，使用其原 Compose 定义在空闲 loopback `45433` 重建 `syncwave-social-it-postgres-1`，保留数据卷 `syncwave-social-it_postgres_data`；应用和测试通过 Docker 网络别名 `postgres` 连接，业务端口 `17001/17002/17003/17005/17006` 不变。未触碰另一项目；未在 `45432` 可用前强行恢复。因此当前栈的宿主 PostgreSQL 端口为 `45433`，不是基线的 `45432`。
- 数据为隔离栈当前数据（含实现者/历史/本轮和并发测试的真实新增行，不是生产容量）：Identity 用户 11,502；Collaboration 好友对 153,028、黑名单 59；Social moments 155,594、media 300,429、targets 50,028、privacy 20,154、likes 1,005,217、comments 1,479,611、covers 1,155；Files 100,379、引用 300,363。独立查询确认 Social 8 张业务表、FK=0、UUID 列=0；9 媒体动态 26 条、视频 media 44 条；热点动态 `1001000200` 存储计数与行数均为 5,000/5,000；样本区间计数不一致 0、孤立 media 0；Outbox 当时只有 published=75,786、pending/failed=0（[logs/db-check.log](logs/db-check.log)）。验收计划最低 seed 规模均已超过。
- 未运行 `down -v`、未清空/重建隔离库、未操作其他项目容器/卷、未提交/推送/归档/部署。未修改实现代码、OpenSpec、冻结合同或实现者证据；`20261218-apply` 中新增截图来自并发实现进程，不是本验收写入。验收中只停止/启动/重启隔离栈服务，符合故障测试需要。

## 4. 用户决定执行情况

| 决定 | 执行核对 |
|---|---|
| 1.4 时间要求豁免，接受补录的 [RULE-BASELINE.md](../../20261218-apply/RULE-BASELINE.md) | 已遵守；未把“实现前失败基线时间顺序不可追溯”作为当前失败项；tasks 1.4 检查状态与 USER-DECISIONS 一致。保留该文件关于时间顺序的说明。 |
| 4.12/6.4 接受全新临时 PostgreSQL 集群的备份/恢复/迁移演练，不重建/隔离当前库 | 已遵守；审阅 [preapply-migration-rehearsal.log](../../20261218-apply/logs/preapply-migration-rehearsal.log)（备份恢复标记一致、Social 9 表/Files 3 表迁移、runtime 读取、EXIT=0），本轮未要求重放实际开发库。 |
| 授权将 Web 协议对齐工作树 Realtime v5 | 已遵守并独立验证：Web `PROTOCOL_VERSION=5`、`WS_SUBPROTOCOL='syncwave.ws.v5'`；`tests/protocol.test.mjs` 属于 Web 单测；`tests/realtime-v3.e2e.mjs` 在真实打包 Electron 上 1/1 通过。 |
| 当前非冻结工作树继续验收，记录并发修改而非静默冻结 | 已遵守；见 §2 的指纹/变化/失败修复记录。 |

## 5. 独立执行的命令与结果

所有日志位于 [logs/](logs/)，脚本位于 [work/](work/)。以下为本轮实际执行的命令与退出码；未在表中列出的实现者旧日志不作为本轮独立通过依据。

### 5.1 静态、契约与质量门禁

| 检查 | 命令 | 退出码 | 结果 | 日志 |
|---|---|---:|---|---|
| OpenSpec strict | `openspec validate social-moments --strict` | 0 | `Change 'social-moments' is valid` | [logs/openspec-validate.log](logs/openspec-validate.log) |
| Web 类型检查 | `pnpm --dir syncwave-web typecheck` | 0 | 通过 | [logs/web-typecheck.log](logs/web-typecheck.log) |
| Web lint | `pnpm --dir syncwave-web lint` | 0 | 0 warnings/errors | [logs/web-lint.log](logs/web-lint.log) |
| Web 单元/合同 | `pnpm --dir syncwave-web test` | 0 | **118/118** 通过 | [logs/web-unit.log](logs/web-unit.log) |
| Rust 格式 | `run-cargo-social-it.sh fmt --all -- --check` | 0 | 通过（当前树；旧 apply `fmt-check.log` 的差异已修复） | [logs/fmt-check.log](logs/fmt-check.log) |
| Rust 工作区检查 | `run-cargo-social-it.sh check --workspace --locked` | 0 | 通过 | [logs/workspace-check.log](logs/workspace-check.log) |
| Rust 全工作区 clippy | `run-cargo-social-it.sh clippy --workspace --all-targets --locked` | 0 | 通过；Collaboration crate 仍有既存 warning（不作为 error） | [logs/clippy-workspace.log](logs/clippy-workspace.log) |
| 受影响 crate clippy | `run-cargo-social-it.sh clippy -p syncwave-social -p syncwave-files -p syncwave-identity --all-targets --locked -- -D warnings` | 0 | 通过（`-D warnings`） | [logs/clippy-social-files-identity.log](logs/clippy-social-files-identity.log) |

`run-cargo-social-it.sh` 是 [20261218-apply/scripts/run-cargo-social-it.sh](../../20261218-apply/scripts/run-cargo-social-it.sh) 的现有隔离栈测试入口；本轮未修改它。

### 5.2 Social / Files 真实依赖 Rust 测试

| 测试 | 结果 | 退出码 | 日志 |
|---|---|---:|---|
| Social 单元 | **4/4** 通过 | 0 | [logs/social-unit.log](logs/social-unit.log) |
| Social `moments_integration`（真实 PG/Identity/Collaboration/Files/MinIO/NATS；发布/幂等/Feed/点赞/评论/回复/删除/隐私/受众/重加/9 图/视频/cover/grant/并发幂等/Files Worker verify） | **7/7** 通过，46.19s | 0 | [logs/social-moments-integration.log](logs/social-moments-integration.log) |
| Social `moments_transaction_integration`（错误 purpose 无副作用、批量 preview、并发点赞/评论/删除根评论计数） | **2/2** 通过，25.76s | 0 | [logs/social-transaction-integration.log](logs/social-transaction-integration.log) |
| Social `schema_contract`（8 表、FK=0、runtime DML、约束负向） | **2/2** 通过 | 0 | [logs/social-schema.log](logs/social-schema.log) |
| Social `migration_contract`（fresh/重复/失败回滚/runtime 不能 DDL） | **3/3** 通过 | 0 | [logs/social-migration.log](logs/social-migration.log) |
| Social outbox 毒消息（unsupported schema 标记 failed、不发布） | **1/1** 通过 | 0 | [logs/social-outbox-poison.log](logs/social-outbox-poison.log) |
| Files `reference_lifecycle_integration`（确认/释放、版本/scope、毒消息、GC 宽限、对账） | **2/2** 通过 | 0 | [logs/files-reference-lifecycle.log](logs/files-reference-lifecycle.log) |
| Files `nats_events_integration`（真实 NATS 消费者、DLQ、ACL、收藏/scope） | **3/3** 通过，24.24s | 0 | [logs/files-nats-events.log](logs/files-nats-events.log) |
| Files `sticker_favorites_integration`（既有引用回归） | **3/3** 通过 | 0 | [logs/files-sticker-favorites.log](logs/files-sticker-favorites.log) |

并发死锁修复的代码复核：`services/files/src/worker.rs` 事件处理与 `services/files/src/service.rs` reserve 均先按文件 ID 升序锁 `files`，再处理引用，响应仍保持请求顺序；对应 Files reference/NATS/sticker/upload 回归与 60s/600s soak 在实现者日志和本轮 reference/NATS/sticker 测试中通过。详见 [worker.rs](../../../../../../syncwave-rust/services/files/src/worker.rs) 与 [service.rs](../../../../../../syncwave-rust/services/files/src/service.rs)。

### 5.3 真实打包 Electron E2E（普通 ACL、sandbox、真实服务）

打包产物指纹见报告头部。主 E2E 使用当前原始测试并仅设置 `SYNCWAVE_TEST_EXECUTABLE` 与 `SYNCWAVE_MOMENTS_EVIDENCE`；其余 E2E 使用仅替换 import 与证据输出路径的副本（断言/步骤未删减），证据写入本轮 `e2e/`，避免覆盖 apply 证据。

| 测试（均为 `node --test --test-concurrency=1`） | 结果 | 退出码 | 日志 |
|---|---|---:|---|
| `tests/moments.e2e.mjs`（好友 Feed、发布、点赞、评论、图片、视频、封面、作者删除） | **1/1** | 0 | [logs/e2e-moments.log](logs/e2e-moments.log) |
| `moments-a11y.e2e.mjs`（空态/发布器、1280/960/760/390、对比度/44px、焦点、reduced-motion、权限、加载、错误/恢复） | **4/4** | 0 | [logs/e2e-moments-a11y.log](logs/e2e-moments-a11y.log) |
| `moments-privacy.e2e.mjs`（好友资料“朋友圈权限”开关，真实 Feed 隐藏/恢复） | **1/1** | 0 | [logs/e2e-moments-privacy.log](logs/e2e-moments-privacy.log) |
| `moments-relations.e2e.mjs`（真实解除好友/拉黑后 Moments 缓存立即清除） | **1/1** | 0 | [logs/e2e-moments-relations.log](logs/e2e-moments-relations.log) |
| `moments-interactions.e2e.mjs`（根评论/回复/展开/删除） | **1/1** | 0 | [logs/e2e-moments-interactions.log](logs/e2e-moments-interactions.log) |
| `moments-pagination.e2e.mjs`（真实 21 条分页/加载更早页/刷新） | **1/1** | 0 | [logs/e2e-moments-pagination.log](logs/e2e-moments-pagination.log) |
| `moments-resilience.e2e.mjs`（Files 停服失败重试、暂停上传取消且不产生动态） | **2/2** | 0 | [logs/e2e-moments-resilience.log](logs/e2e-moments-resilience.log) |
| `moments-session.e2e.mjs`（access 过期刷新、session 撤销回登录） | **1/1** | 0 | [logs/e2e-moments-session.log](logs/e2e-moments-session.log) |
| `tests/realtime-v3.e2e.mjs`（当前真实打包应用 v5 协议协商/帧/错误关闭 fixture） | **1/1** | 0 | [logs/e2e-realtime-protocol.log](logs/e2e-realtime-protocol.log) |
| `tests/chat-contacts.e2e.mjs`（真实解除好友/拉黑/重加/黑名单及联系人回归） | **1/1** | 0 | [logs/e2e-chat-contacts.log](logs/e2e-chat-contacts.log) |

E2E 截图保存在 [e2e/main/](e2e/main/)、[e2e/a11y/](e2e/a11y/)、[e2e/privacy/](e2e/privacy/)、[e2e/relations/](e2e/relations/) 等目录。未使用 `--no-sandbox`，未关闭 sandbox/CSP/contextIsolation。

### 5.4 性能与恢复

| 检查 | 结果 | 退出码 | 日志 |
|---|---|---:|---|
| A 类性能（独立用户/动态，1/5/10 并发，每档 1,198 HTTP 样本，含 cover/reply） | **每档 1,198/1,198，0 failed**；总 P99@10=26.39ms、`a_feed` P99@10=29.97ms；P99@10 满足 ≤50ms 目标。**观察**：本干净复跑 `a_feed` P99@1=104.81ms（另两次独立 A 运行分别为 145.60ms/42.84ms，P99@10 分别为 30.04/40.87ms）；实现者最新 A 日志 `a_feed` P99@10=52.10ms。波动与 @1 离群值见 §7。 | 0 | [logs/social-performance-a-clean.log](logs/social-performance-a-clean.log) |
| B 类性能（单一热点动态点赞/评论，1/5/10，每档 1,500 样本） | **每档 1,500/1,500，0 failed**；总 P99@10=26.83ms，最慢 B 操作 P99=28.72ms，硬门槛 <100ms 满足。 | 0 | [logs/social-performance-b-clean.log](logs/social-performance-b-clean.log) |
| 依赖故障矩阵（真停 Identity/Collaboration/Files，真查 PostgreSQL readiness） | **4/4**：Identity/Collaboration/Files 停服返回 503；Files 停服不创建动态；PostgreSQL 停服 `/health/ready` 非 ready。 | 0 | [logs/failure-matrix.log](logs/failure-matrix.log) |
| NATS 中断/恢复 + Worker 重启 | 两阶段均通过：中断时 Social Outbox 保持 pending、恢复后 Outbox published、Files Worker 确认引用；脚本重启 `social-outbox` 与 `files-worker`。 | 0 | [logs/nats-outage.log](logs/nats-outage.log) |
| PostgreSQL 重启恢复 | 三阶段均通过：提交动态、停库期间 readiness 失败、重启后 API 恢复并读到已提交动态。 | 0 | [logs/postgres-restart.log](logs/postgres-restart.log) |
| 数据库只读核对 | EXIT=0；结构、规模、计数一致性、Outbox 状态见 §3 与日志。 | 0 | [logs/db-check.log](logs/db-check.log) |
| 独立秘密扫描 | EXIT=0；加载 84 个本地凭据值；6 个命中均为测试/示例 S3 **access key ID**（非 secret key/token/password），DSN 形状命中为测试/示例/源码 fixture，Bearer 形状命中为测试伪值；未发现真实 secret 泄漏。 | 0 | [logs/secret-scan-independent.log](logs/secret-scan-independent.log)、[logs/secret-match-keys.log](logs/secret-match-keys.log) |

**故障脚本首次尝试的环境失败（不隐瞒）**：首次运行故障脚本时，故障矩阵 4 个测试均通过，但脚本最后重新启动 PostgreSQL 因宿主端口 `45432` 被外部项目占用而退出 1；随后 NATS 中断和 PostgreSQL 重启脚本因数据库未恢复分别退出 101。按 §3 在 `45433` 恢复隔离 PostgreSQL 后，三个脚本重跑全部退出 0（上表为最终日志）。首次失败日志被重跑覆盖，事件记录于本报告；不属于产品失败。

### 5.5 未独立重跑、但已审阅的证据

- 完整 `pack:dir`：审阅 apply `pack-dir.log`（22:57:33，EXIT=0）与当前 23:03:18 打包产物；未在本轮重新执行 electron-builder（避免在验收目录外重写构建产物）。当前产物已实际用于上述 10 个 E2E。
- 10 分钟 soak 与资源采样：审阅 apply `soak-social-it.log`（600s，525,655/525,655，0 failed）与 `soak-resources.log`/`nats-consumer-after-soak.log`；未在本轮重跑 600s。
- 迁移/备份演练：按用户决定审阅 `preapply-migration-rehearsal.log`；未重跑。
- 完整 SQL P99 与 EXPLAIN：审阅 apply `sql-p99-social.md`（25 形状×1000）、`sql-p99-files.md` 与 `explain-social.log`；未在本轮重跑 SQL P99。`feed_500_friends` P99=35.07ms > 10ms，已按验收计划记录为容量限制；其余 24 个形状满足预算。
- 媒体/Files 字节性能与完整 1/5/10 样本：审阅 apply 证据；本轮未重跑媒体字节性能。

## 6. 高风险领域逐项判定

| 领域 | 判定 | 依据 |
|---|---|---|
| 服务边界/数据所有权/迁移/角色 | **通过** | Social 独立 DB/角色/迁移；schema 2/2、migration 3/3；8 表、FK=0、UUID=0；无跨服务业务库访问；本轮独立通过。 |
| 身份/权限/可见性/双向隐私/受众 | **通过** | `moments_integration` 7/7 覆盖本人/好友/非好友/private/selected/excluded/拉黑/隐私/解除后重加；Privacy 与 Relations 真实打包 E2E 通过。未发现空好友集假成功或客户端伪造身份/回复对象。 |
| 幂等/事务/并发/计数 | **通过** | `moments_transaction_integration` 2/2、7/7 集成及 A/B 并发测试；失败无动态半写、计数与行数一致、并发同键只一条。 |
| Files 上传/引用/Outbox 全链 | **通过** | Files reference 2/2、NATS 3/3、sticker 3/3、Social outbox poison 1/1；死锁修复按文件 ID 顺序锁定并通过回归；NATS 中断及 Worker 重启恢复通过。长时间故障全矩阵仍为限制（见 §7）。 |
| SQL/索引/P99/性能 | **通过（有记录容量限制）** | 25 个 SQL 形状中 24 个满足预算；`feed_500_friends` 35.07ms 已记录；A/B 独立复跑满足 P99@10 目标及 <100ms 硬门槛；媒体链路单独记录。不能据此声明长期/无限容量。 |
| 故障/恢复矩阵 | **通过（范围见限制）** | 依赖停服 4/4、NATS 中断/恢复 2 phase、PostgreSQL 重启 3 phase 均独立通过；Outbox 毒消息/失败记录通过；未做多小时全矩阵。 |
| UI/E2E/无障碍/响应式 | **通过** | 真实打包应用：主流程、9 图/视频、分页、回复/删除、隐私、关系缓存、失败/取消重试、会话过期、权限拒绝；a11y 4/4 覆盖四档宽度、对比度、44px、焦点、ARIA、reduced-motion。暗色主题未启用（合同为“如已支持”）。 |
| 协议 v5/联系关系写入 | **通过** | Web 协议版本/子协议为 v5；协议单元 fixture 与真实打包 `realtime-v3.e2e` 通过；真实 `chat-contacts.e2e` 与 `moments-relations.e2e` 通过。 |
| 观测/秘密/运行文档 | **通过（有证据卫生限制）** | `/health/ready` 五个服务 200；`/metrics` 含请求/错误/依赖失败/Outbox pending/failed/age；env 文件已被 `.gitignore` 忽略；独立秘密扫描无真实 secret。apply 报告未刷新问题见 §7。 |
| 任务状态/证据绑定 | **通过（按用户豁免与非冻结接受）** | tasks 1.1–6.5 均为已完成状态；1.4/4.12/6.4 按 USER-DECISIONS 豁免；6.6 是本报告。验收期间并发变更已记录，最终指纹与测试日志已绑定。 |

## 7. 任务清单与未解决限制（均不构成本轮阻断）

`openspec/changes/social-moments/tasks.md` 的 1.1–6.5 均为 `[x]`，6.6 为 `[ ]`。本报告是 6.6 的独立验收输出；未修改 OpenSpec 或任务勾选。按用户决定，1.4 的补录记录与 4.12/6.4 的临时集群演练有效；其余任务在本轮范围内有真实证据。

| 限制/未验证项 | 判定与说明 |
|---|---|
| `feed_500_friends` SQL P99=35.07ms > 10ms 预算 | 验收计划明确允许优化或“记录为容量限制”；实现者已记录，未宣称达标。不是阻断，但容量结论只能限当前实测环境。 |
| A 类 P99@1 离群值与 1 次实现者 P99@10=52.10ms | 冻结目标/硬门槛按 `P99@10 ≤50ms`、`<100ms`；本轮三次独立 A 运行 `a_feed` P99@10 为 30.04/40.87/29.97ms，干净复跑满足目标；但 P99@1 出现过 145.60/104.81ms 离群，且实现者一次 @10 未达 50ms。**记录为波动/容量限制，不据此推断长期稳定性**；不以平均值替代 P99。 |
| 媒体上传 P99@10≈568ms | 媒体/Files 链路单独报告、未按 JSON 门槛；计划未给媒体时延硬门槛。已披露，不混入 A/B JSON 指标。 |
| 24 小时 soak、客户端帧率、规模外推 | 不在冻结 Social Moments 验收计划的必需项中；本轮只覆盖 10 分钟 soak（未重跑，审阅实现者 600s 证据）和本地容量，**不宣称 24h 稳定性、客户端帧率或生产容量**。 |
| Outbox 长时间故障/完整重放矩阵 | 计划要求的 NATS 中断、Worker 重启、PostgreSQL 重启、重复/陈旧/错误 scope/version/未知事件语义与毒消息已有证据；未做多小时持续中断/全量重放 soak。记录为限制，不伪造长时结论。 |
| seed“解除好友”持久样本 | seed 有 59 条黑名单、20k+ 隐私行及非好友/零动态样本；解除好友在真实集成/E2E 中以运行时转换覆盖，schema 不保留历史好友行，因此没有单独“former friend”静态 seed。apply 矩阵该项标为 partial；不阻断当前行为证据，但不能声称拥有静态前好友样本。 |
| apply `REPORT.md`/`ACCEPTANCE-MATRIX.md` 过时 | 报告 21:40 早于 22:58–23:01 的失败日志和 23:02 的修复；当前代码和独立复跑通过。属于证据/文档一致性问题，归档前应刷新，不作为本轮功能失败。 |
| 宿主 PostgreSQL 端口 45432→45433 | 因另一项目占用导致的环境偏差；保留同一容器/卷/网络/应用端口，业务测试通过 `postgres` 网络别名。需要在 45432 释放后恢复，或在文档中明确当前端口；不改变产品结论。 |
| 非冻结工作树 | 用户明确接受；已记录 23:04 的并发测试文件变化和 apply 截图新增。最终 Social 生产源码在 23:02 后未再变化，打包协议/E2E 均绑定 23:03:18 产物。 |

## 8. 最终结论

**passed。**

在用户明确豁免 1.4、接受临时集群备份/恢复/迁移演练、授权 v5 对齐并接受当前非冻结工作树的前提下，本轮独立复跑确认：

- OpenSpec strict、Web 类型/lint/118 单测、Rust fmt/check/clippy、Social 与 Files 关键真实依赖测试全部通过；
- 真实打包 Electron 的 Moments 主流程、a11y 4 项、隐私、关系缓存、联系关系写入、评论/分页/恢复/会话与 WS v5 全部通过；
- 依赖故障、NATS 中断/Worker 重启、PostgreSQL 重启/API 恢复均通过独立复跑；
- A/B 性能在冻结的 `P99@10` 目标与硬门槛下通过；SQL 500 好友 Feed 等容量限制、P99@1 离群值、24h/客户端未测项均已在 §7 明确保留，不能据此声明生产容量或无限规模。

本结论不授权提交、合并、推送、归档、生产部署或容量承诺。归档前应刷新 apply 报告/矩阵以反映当前修复，并在外部端口释放后恢复隔离栈的原始 PostgreSQL 宿主端口；本轮未修改这些文件或环境基线。

## 9. 本轮独立证据索引

- 报告：[REPORT.md](REPORT.md)
- 日志：[logs/](logs/)（所有独立执行日志、退出码、数据库/健康/metrics 检查）
- 脚本与 E2E 副本：[work/](work/)（`snapshot.sh`、`run-rust-key.sh`、`run-failure-scripts.sh`、`run-quality.sh`、`run-performance-a.sh`、`run-performance-b.sh`、`run-performance-a-clean` 对应日志、`db-check.sh`、`secret-scan` 诊断）
- 源码/证据清单：[work/source-manifest-150352.txt](work/source-manifest-150352.txt)、[work/source-manifest-152014.txt](work/source-manifest-152014.txt)、[work/evidence-manifest-150352.txt](work/evidence-manifest-150352.txt)、[work/evidence-manifest-152014.txt](work/evidence-manifest-152014.txt)
- 独立 E2E 截图：[e2e/](e2e/)
- 打包运行时指纹：[logs/package-copied.txt](logs/package-copied.txt)（临时副本已删除，见 [logs/cleanup.txt](logs/cleanup.txt)）
- 实现者证据（仅作参考，报告已过时）：[REPORT.md](../../20261218-apply/REPORT.md)、[ACCEPTANCE-MATRIX.md](../../20261218-apply/ACCEPTANCE-MATRIX.md)、[USER-DECISIONS.md](../../20261218-apply/USER-DECISIONS.md)
- 冻结合同/计划：[验收计划](../../../../social-moments-acceptance-plan.md)、[契约](../../../../social-moments-contract.md)、[UI 合同](../../../../social-moments-ui-design-contract.md)、[tasks](../../../../../../openspec/changes/social-moments/tasks.md)
- 前序独立报告：[第 1 轮](../20261218-independent/REPORT.md)、[第 2 轮](../20261218-independent-2/REPORT.md)、[第 3 轮](../20261218-independent-3/REPORT.md)
