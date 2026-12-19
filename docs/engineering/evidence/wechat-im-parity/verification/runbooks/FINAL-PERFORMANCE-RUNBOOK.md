# 最终性能验证运行手册（Verification 准备；未作为最终结论）

日期：2026-12-17（UTC）；owner：`verify-performance`；适用：最终独立验收前的隔离性能窗口与后续新独立 Agent 复核。本文件是**准备/运行手册**，不是最终报告；所有数字必须由最终 revision 的窗口运行产生并保存原始日志。

**当前状态（2026-12-17 后半）**：lead 已完成最终 Rust binaries 冻结与 8 个 app 容器重启；**最终窗口已执行完成**（08:42–08:54Z：类 A exit 0、类 B exit 1 保留失败、Files/Stickers JSON exit 0、SQL P99 freeze 完成；见 `../20261217-final-window/REPORT.md`），Web layout E2E 可由 lead 恢复。本手册保留为复跑/最终独立复核/后续窗口指南。**仍未执行**：100k 真实 MinIO 对象/GC 吞吐、字节预算、其余接口 JSON 压测、两轮故障/重启与队列回落、v4 2MiB 最坏页。GC 类 C（≤50ms）已由 lead 裁定并被 freeze SQL P99 满足（20.916/8.795ms），在线 SQL/API 门槛不变。

## 1. 窗口前置（全部满足才执行）

1. lead 明确宣布：所有 change 实现/迁移/Web v4/Stickers UI 已完成，Web/Electron/Files v4 测试已 all-clear，live 进入性能窗口；确认窗口起止时间与允许操作（只读压测 / 故障重启另见 `FAULT-RESTART-RUNBOOK.md`）。
2. v4 已 live：live Collaboration migration **0007**、Files **0001**、WS 协议 **v3**、sync **v4**、Realtime 17003/17004 healthy；记录 17001–17005 `/health/ready`。
3. Web/Electron/Playwright 测试进程已停止；其它高负载项目/代理已协调；**禁止**在运行中启动 Web E2E；wrapper 会在 electron.exe/Web 测试 runner 出现时记录并拒绝样本。
4. 最终 revision/工作树冻结：`git rev-parse HEAD`、branch、未跟踪/修改文件完整指纹、工具链、镜像 digest、**运行进程 exe hash via `/proc/1/exe`**、迁移版本、端口/网络/卷归属。使用 `../20261217-live-baseline/capture_baseline.sh`（先复制成最终 attempt 目录的脚本；已补 `/proc/1/exe` 读取；当前脚本仅读）。**注意**：共享 `/target/debug` 可被新构建覆盖；按路径 SHA 不可靠（见 `../20261217-live-baseline/post-cutover-v4-state.txt`、gap matrix A1）。窗口期间禁止任何 build/target 写入，否则证据失效。
5. 所有性能运行使用**新的 attempt 目录**（如 `docs/engineering/evidence/wechat-im-parity/final/<attempt>/performance/`），不覆盖 owner 证据与本目录 provisional 结果。
6. 所有服务 healthy；Outbox pending=0；先保留基线快照（DB 行数、outbox 状态、JetStream consumer、Redis、MinIO、容器 CPU/内存）。

## 2. 冻结负载分类（lead 2026-12-17 裁定）

- **类 A — 接口级容量（独立房间/群）**：核心接口 ≤50ms 适用于此类。每个工作者操作自己的房间/群/对象，不共享同一热房间；1/5/10 档各 ≥1000 有效样本；报告 P50/P95/P99、吞吐、失败/超时/取消分母、资源/锁/连接；不得用单热房间结果代替类 A。
- **类 B — 单热房间竞争压力**：同一房间并发写（如统一直聊/统一群），报告 P50/P95/P99、吞吐、失败分母、锁等待/连接；作为**独立容量限制**保存，**不**宣称满足核心 ≤50ms。不得删去或替换 B 类证据。
- 阈值冻结不变：JSON 硬门槛 P99 <100ms，核心接口目标 ≤50ms；SQL 点查/唯一键/索引范围目标 ≤5ms，多表列表/同步页 ≤10ms；**禁止**在最终窗口降低阈值、缩小样本或剔除失败。
- 类 B 的已有 provisional 结果（`../20261217-g2-p99/REPORT.md`）：当前 0006/v3 + 未提交工作树，**不是最终**；最终 revision 后重跑。

## 3. 待运行场景与脚本清单

| 类别 | 接口/场景 | 脚本/命令（当前路径） | 状态/备注 |
| --- | --- | --- | --- |
| 环境 | live 基线/健康/迁移/容器/二进制/行数 | `../20261217-live-baseline/capture_baseline.sh` | 可复用；每次窗口起止各一次 |
| G2 B | messages.send.direct_friend_gate、rooms.members.invite_friend、rooms.list 等（同热房间） | `powershell.exe -NoProfile -ExecutionPolicy Bypass -File ../20261217-g2-p99/scripts/run_clean_perf.ps1 -Label final-b-<n> -Scenario "<列表>"` | 已用；需更新脚本内预期（v4 后 `G2_PERF_ONLY` 场景 `internal.sync.v3` 已 v4，`g2_perf` 的 v3 token 断言会失败——**不要**改断言；v4 sync 相关场景由单独最终脚本/owner 更新后重跑，本轮性能窗口前需先冻结合同） |
| G2 B | 现有 owner `g2_perf` 全 16 场景（如仍用于最终验收） | `node --env-file=syncwave-rust/collaboration.local.env docs/.../g2/collaboration/scripts/g2_perf.mjs` | v4 后 `internal.sync.v3` 断言与 sync 字段需 owner 更新；不要将脚本失败当产品失败或自行放宽 |
| G2 A | 独立 direct 房间 send、独立群 invite（每 worker 自己房间）、独立用户 rooms.list（50 项满页） | 已新增 **未执行** 脚本：`powershell.exe -NoProfile -ExecutionPolicy Bypass -File ../20261217-class-a-perf/scripts/run_class_a_perf.ps1 -Label final-a-<n> -Samples 1000 -Tiers 1,5,10`（Node `class_a_perf.mjs`，真实 HTTP，含 wrapper 守卫/采样/metadata）；独立群 invite 历史参考 followup `diag_invite.mjs` distinct_groups（13.8/17.7/24.7ms） | 脚本需在最终窗口执行并复核/评审；不得在 Web E2E/未授权窗口运行 |
| G2 SQL | 查询级 SQL P99（0007） | `wsl -d Ubuntu-22.04 -- python3 .../20261217-sql-p99/scripts/run_sql_p99.py --iterations 1000 --run-id <final>` | 本 owner 已建；v4 后已纳入收藏查询；schema dump/迁移变化后重跑；结果 provisional |
| Pin JSON | pin API 1/5/10×1000（设置/取消/读 detail/list/sync） | **待建**（pin 报告 §6 明确未做；参考 g2_perf 结构，注意 v4 sync token） | 需 owner/验证补脚本与真实运行 |
| Files JSON | 元数据/批量/授权签发/文件消息/群头像/引用事件路径 1/5/10×1000 | **待建**（无现成 P99 脚本；Files 报告 §5 明确未做） | 需与 Files owner 对齐 endpoint、真实种子（100k 对象） |
| Files 字节 | 1KiB/1MiB/10MiB × 1/5/10 上传下载；25MiB/5MiB 边界；Range/取消/失败分母/对象 SHA | **待建**；现有 smoke 只证明功能 | 必须与 JSON 分开测量；每尺寸/档 ≥100 有效样本，边界 20+ 并记录拒绝 |
| Files 规模 | 100k 真实 MinIO 对象 + 100k Files DB 行＋GC/worker 吞吐 | **待建**（现有 100k DB 种子是临时库，无真实对象） | 必须真实 MinIO；记录桶用量、GC/worker 锁/连接/耗时、对聊天影响 |
| Stickers JSON/同步 | 收藏 add/remove/send/grant/sync v4 page、Files favorite reserve/verify/事件 | live 0007 刚上线，owner smoke 仍进行；**待跑** | 见 `CUTOVER-SEQUENCE.md` 与 `im-stickers/*/REPORT.md`；性能 1/5/10×1000 尚无 |
| Stickers/全量 UI | 真实打包 Electron v4 表情/收藏 UI 与全量回归 | Web owner 测试脚本（`syncwave-web/tests/chat-stickers.e2e.mjs` 等） | 性能窗口不跑 Web 测试；功能 all-clear 后由独立 Agent 复核 |
| 2MiB 最坏页 | v4/sync 真实最坏页（含 `sticker_favorites`）BFF 502/不推进 cursor/小页成功 | 复用/更新 `realtime_sync_v3_size.mjs` 同类真实夹具（v4 版待 owner） | 现有 2MiB 证据是 v3/0006；v4 后必须重做 |
| 观测 | 资源/锁/连接/队列/回落 | `../20261217-g2-p99/scripts/lock_sampler_detail.sh`（0.25s，只读）；G2 `perf_sampler.sh`；owner DB 快照脚本 | 窗口期间持续采样；结束后等待并记录回落（见 §5） |
| SQL 变更影响 | v4 收藏页/Outbox user 聚合/0007 新查询 | 本 owner `queries_collaboration.json` 已含 0007 收藏查询；Files 当前查询形 | 结果 provisional；最终 revision 若代码/索引改动需更新目录并重跑 |
| SQL 发现 | Files GC `ready_unbound` P99 v4b 37.974ms / v4final 16.932ms、`ready_released` v4b 21.340ms / v4final 22.553ms（1000 samples，100k/195k 种子） | `../20261217-sql-p99/REPORT.md` §3.2 | lead 已裁定 GC/对账属**类 C P99≤50ms**；结果均在类 C 内，最终报告单列类 C（不混在线 ≤10ms）。窗口需复测并带连接/锁影响 |

## 4. 运行流程（按顺序）

1. **冻结/基线**：记录 revision/指纹/环境/迁移/健康/容器/端口/卷与二进制 SHA；保存到最终 attempt；确认 Outbox pending=0、服务健康、Web 测试进程不存在（wrapper 会再次检查）。
2. **SQL P99（不接触 live 数据）**：先用只读 `pg_dump --schema-only` 取最终 schema（若最终已是 0007/0001，可复用/更新 `reference/schema-collaboration-0007.sql` 与 `schema-files-0001.sql`）；运行 `run_sql_p99.py --iterations 1000 --run-id <final>`；保存结果/日志；确认临时库已 DROP、live 行数未变。
3. **G2 类 B 复跑**（如最终验收要求）：启动 `lock_sampler_detail.sh` 采样，使用 wrapper 运行 3 个同热房间场景（或按最终冻结的 B 类场景列表），独立标签如 `final-b-<n>`；保留 JSON/stderr/sampler/waiters；每个场景前脚本 drain Outbox。建议至少 2 次独立重复观察波动；至少一次在无其它重负载下。
4. **类 A 容量**：运行独立房间/群脚本（待建），对每个核心接口按 1/5/10 各 ≥1000 有效样本；同一脚本/窗口内采样锁/连接/CPU；记录网络/客户端错误与超时；≥2 次重复（或按最终验收计划）。
5. **Pin/Files/Stickers JSON + Files 字节/100k 对象**：按最终 script（待建/owner 交接）各档采样；JSON 与字节分开；保存失败分母/错误码/超时/取消；字节保存对象 SHA/首字节/总时长/吞吐/Range/416/25MiB 边界；GC/worker 后台采样。
6. **2MiB v4 最坏页**：用真实数据（已有 g2_sync_worst_page_seed 类似种子 + 真实收藏页/房间组合）对 BFF 实测 502 `sync_response_too_large` 无 token/不推进 cursor；同 cursor 小页成功；Electron 行为由功能窗口另证（性能窗口不启动 UI）。
7. **结束与回落**：停止压测后等待/持续采样：Outbox pending/failed→0/failed 不增、PG active/锁等待回落到基线、连接池指标正常、NATS/JetStream consumer 无积压、容器 CPU/内存恢复；保存 5 分钟（或最终计划要求）恢复窗口观测；停止采样器。
8. **汇总**：每个接口/场景/类/档保存 attempts/valid/failures/状态码/错误码/P50/P95/P99/max/吞吐/耗时/失败分母/资源峰谷/脚本退出码/原始日志路径/限制/失效条件；不达标项保留并标明 failed，不以其他通过项抵消；不自行签最终结论（由新独立 Agent 签署）。

## 5. 观测与回落采样

- 采样器（只读）：每 0.25s 记录 PG `pg_stat_activity` active、`wait_event_type='Lock'`、未授予锁、等待事件分布、Outbox pending、WSL load、容器 CPU/内存每 2s（`lock_sampler_detail.sh` 还记录等待 backend 查询文本）；运行期间在最终 attempt 保存原始文件。
- 端到端观察：PostgreSQL 连接/活跃/锁/连接池 `/metrics`（若服务暴露）、Identity/Collaboration/Files/Realtime 进程 CPU/RSS、Outbox pending/failed/published、JetStream consumer ack/pending（用项目 NATS 只读检查脚本/`nats` 工具，勿读取其它项目）、Redis 租约/索引、MinIO 桶对象数/用量。
- 基线对照：窗口前、窗口后分别记录；异常（连接泄漏、锁残留、Outbox pending 不回落）要保留证据并判失败/阻塞，不能只报告峰值。
- 采样器本身不得改变生产配置；结束时确认无残留采样进程/临时容器/临时库；临时容器只能项目自有名称/端口，测试后删除。

## 6. 已执行/未执行状态与阻塞

- 已执行（provisional，0006/v3 与当前未提交工作树）：G2 类 B 6 次运行（见 `../20261217-g2-p99/`）、0007/v4 的 SQL P99 临时库 harness（见 `../20261217-sql-p99/`，以实际结果为准）。
- 阻塞/未执行：类 A 脚本与运行；Pin/Files/Stickers JSON 1/5/10×1000；Files 100k 真实对象/字节预算；Stickers live 功能/性能/1007 种子（需窗口后）；v4 2MiB 最坏页 BFF；两轮故障/重启矩阵；最终独立验收。
- 依赖 lead：窗口时间、Web/Electron 测试停止、其它重负载协调、是否允许停机/重启对照；v4/Stickers 功能 all-clear；最终负载场景清单（特别类 A 的接口/参数/并发定义）。
- 不在本窗口：Web 功能 E2E（all-clear 前完成）、代码/产品配置修改、提交/推送/归档、生产部署。

## 7. 复跑与失效条件

- 任何产品代码、迁移、连接池、查询/索引、环境或超时配置变更后，性能证据失效并重跑；v4 后当前 provisional 结果仅作输入。
- 最终窗口必须记录窗口期间是否有 Web/E2E/其它重负载插入；若插入则按噪声窗口标注并重跑关键项。
- 证据不得包含 token/grant/密码/DSN/文件内容/对象 key/本机路径；结束时执行秘密扫描与文件清单 SHA-256。
