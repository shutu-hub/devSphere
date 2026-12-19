# G2 核心性能 miss 干净窗口复现与诊断（Verification 临时结果）

日期：2026-12-17（UTC）；验证 owner：`verify-performance`；状态：**实现者/验证 owner 的阶段性证据，不是最终独立验收，不签发 passed/failed/blocked**。

被测 live 栈：branch `refactor` @ `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交工作树）；Collaboration DB migration 1–6（im-files 版本，sync v3，**不是 v4**；本次运行以 live `_sqlx_migrations`=1–6、`/health/ready` 200、v3 token/页段断言和 07:59Z 基线绑定）；Files migration 1；WS v3。Live 容器未重启/停止，PostgreSQL 配置未改（`log_min_duration_statement=-1` 等均为 default，见 `../20261217-live-baseline/live-baseline.txt`）。

**运行进程绑定注意**：共享 `/target/debug` 卷在 cutover 前已放入 v3/v4 新构建；`07:59Z` 基线中按路径计算的 `collaboration-server`/`outbox` sha256（`74e8938a…`/`0f6ab47c…`）可能已是磁盘上的新文件，**不能证明当时运行中的旧进程**。cutover 后只读检查显示多个容器 `/proc/1/exe` 为 `(deleted)`，当前运行 exe hash（v4）已另存于 `../20261217-live-baseline/post-cutover-v4-state.txt`。因此本报告的历史数据绑定以“live migration 0006 + sync v3 行为 + 运行窗口”证据为准，不声称旧进程二进制 hash；最终窗口必须用 `/proc/1/exe` 冻结运行中二进制并禁止窗口期间共享 target 重建。该缺陷已纳入 gap matrix/runbook。

执行窗口：2026-12-17T08:02Z–08:19Z。期间 **没有 electron.exe / Playwright 测试进程**；但共享宿主上同时存在其它项目（family-office 等）的 Node/vitest/tsc 进程，WSL load average 约 0.15–1.9、Windows CPU 瞬时约 1%–26%。因此本轮只能称“无本 Web live 测试干扰的干净窗口”，不能称独占主机窗口。

## 1. 方法

- 使用既有 owner 脚本 `docs/engineering/evidence/wechat-im-parity/g2/collaboration/scripts/g2_perf.mjs`（未修改），`G2_PERF_ONLY` 选择场景、1/5/10 档、每档 1000 样本、`G2_PERF_ENFORCE=1`、`G2_PERF_DRAIN=1`；超时/失败分母原样保留。
- 新增验证专用 wrapper `scripts/run_clean_perf.ps1`：运行前/中检查 Web/Electron 测试进程（electron.exe 或 syncwave-web 测试 runner）；记录 HEAD、时间、WSL/host 负载、实际退出码（通过 cmd 延迟展开写入 `*.exit.txt`），并同步启动只读采样器。
- 新增只读采样器 `scripts/lock_sampler_detail.sh`：约 0.25s 间隔采集 `pg_stat_activity` active/等待数、`pg_locks` 未授予锁、等待事件分布、`outbox_events status='pending'`、WSL load、容器 CPU/内存；等待 `Lock` 的 backend 记录 pid/wait_event/xact 年龄/查询文本（只读 SQL 文本，不含绑定参数或业务数据）。不修改任何 live 配置/服务。
- 原始 JSON/stderr/sampler/waiter 日志全部保留在 `logs/`。`clean1`、`clean2` 使用早期 wrapper，实际退出码未写入 meta（JSON summary 与 stderr 已包含 enforce failures；按脚本语义应为 1，但未采到实际值）；`clean3`、`invite1/2`、`send1` 用修正后 wrapper，退出码写入 `*.exit.txt`。

命令（工作区根，Node v24.24.0）：

```text
powershell.exe -NoProfile -ExecutionPolicy Bypass -File docs/engineering/evidence/wechat-im-parity/verification/20261217-g2-p99/scripts/run_clean_perf.ps1 -Label <label> -Scenario "<comma list>"
```

## 2. 复现结果（全部为真实 HTTP → 真实 Identity/Collaboration/PostgreSQL 17001/17002）

每格为 `1 / 5 / 10` 并发档的 P99（ms，1000 有效样本/档；全部运行 `valid=1000`，无 HTTP 失败/超时，状态码全部为预期 200/201/204；除注明外）。阈值冻结不变：JSON 硬门槛 <100ms，核心目标 ≤50ms。

| 运行 | 场景组合 | messages.send.direct_friend_gate P99 | rooms.members.invite_friend P99 | rooms.list P99 | 退出码 / 失败项 |
| --- | --- | --- | --- | --- | --- |
| clean1 | 3 场景合并，3 档 | 7.678 / 42.725 / 44.232 | 9.137 / 34.051 / **54.580** | 4.587 / 6.892 / 12.851 | 未采到（enforce failure 已写入 JSON/stderr；expect 1）→ invite@10 |
| clean2 | 3 场景合并，3 档 | 12.845 / **50.898** / 45.707 | 12.532 / 24.641 / **70.030** | 4.100 / 8.017 / 10.926 | 未采到（expect 1）→ send@5、invite@10 |
| clean3 | 3 场景合并，3 档 | 9.102 / 49.535 / 36.073 | 9.277 / 25.378 / **64.664** | 4.211 / 5.652 / 11.781 | **1** → invite@10 |
| invite1 | 仅 invite | – | 9.598 / 41.105 / 48.297 | – | **0**（该次运行中检测到其他 DSH agent 的 node 进程，但无 electron；见 §4） |
| invite2 | 仅 invite | – | 9.630 / 26.690 / 42.176 | – | **0** |
| send1 | 仅 send | 7.197 / **72.343** / 37.011 | – | – | **1** → send@5 |

结论性统计：

- 原始 48k 完整运行的 4 项 miss：`messages.send@5`、`invite@5`、`invite@10`、`rooms.list@10`。
- 本轮合并场景 clean1–3：`rooms.list@10` **3/3 达标**（10.9–12.9ms）；`invite@5` **3/3 达标**（24.6–34.1ms）；`messages.send@10` **3/3 达标**（36.1–45.7ms）；`messages.send@5` 2/3 达标（42.7 / 49.5 达标，50.9/72.3 超标，孤立重复也超标）；`invite@10` **3/3 超标**（54.6 / 70.0 / 64.7ms）。
- 仅 invite 的孤立运行 invite1–2：`invite@10` **2/2 达标**（48.3 / 42.2ms，但贴近阈值）；`invite@5` 达标（41.1 / 26.7ms）；`invite@1` 9.6 / 9.6ms。
- 仅 send 的孤立运行 send1：`send@1` p50 4.53ms、`@5` p50 13.10ms / p99 72.34ms（p95 39.80ms，长尾明显）、`@10` p50 28.03ms / p99 37.01ms；`@10` 吞吐 347.5 rps，`@5` 294.5 rps。
- 每档有效样本：合并场景每 run 9000 样本，全部有效；send/invite 孤立每 run 3000 样本，全部有效。失败样本为 0；失败的是 P99 目标超阈值，不是 HTTP 错误。

原始文件：`logs/g2-perf-clean{1,2,3}.json|stderr.log|meta.txt`、`logs/g2-perf-invite{1,2}.*`、`logs/g2-perf-send1.*`、`logs/g2-perf-*.exit.txt`。

## 3. 锁 / 队列 / Outbox 观测

采样合计：clean1 313、clean2 286、clean3 289、invite1 196、invite2 201、send1 149 个有效样本（0.25s 间隔）。

| 运行 | 有锁等待样本占比 | 最大 Lock waiter | 最大 pending outbox | 等待 backend 查询归属 |
| --- | --- | --- | --- | --- |
| clean1 | 12.5% | 4 | 1260 | 未记录查询文本（首版 sampler） |
| clean2 | 12.6% | 4 | 1424 | `lock_room`（rooms FOR UPDATE）105 行；Router membership snapshot `rooms FOR SHARE` 12 行 |
| clean3 | 未单独统计（同上量级） | 4 | 1306 | 未逐行归属 |
| invite1 | 11.2% | 4 | 1350 | `lock_room` 57 行；`FOR SHARE` 14 行 |
| invite2 | 12.9% | 4 | 1421 | `lock_room` 79 行；`FOR SHARE` 18 行 |
| send1 | 6.7% | 4 | 723 | `lock_room` 31 行（无 FOR SHARE） |

关键事实：

1. **所有采到的锁等待都发生在同一房间行的写锁上**：`lock_room`（`SELECT ... FROM rooms WHERE id=$1 FOR UPDATE`，发送/邀请/移除共用）以及 Outbox→Router 为成员变更解析快照时的 `SELECT acl_version,status FROM rooms WHERE id=$1 FOR SHARE`。未观察到旧 P1 SQL 计划/索引类等待（如 Seq Scan 或排序溢出）作为主导；既有 EXPLAIN（S1–S52、F01–F20）也无此类计划。
2. **最大 Lock waiter 恒为 4**，与平台连接池 `PG_POOL_MAX=5` 一致（`crates/platform/src/config.rs`）：10 个客户端工作者最多 5 个 DB 连接，1 个持有房间行锁，其余最多 4 个在锁上等待；另 5 个请求在池队列/Identity verify 阶段。因此 10 并发热房间场景的 P99 受“5 连接池 + 单房间行锁串行 + 事务服务时间”共同约束；单条 SQL 不是瓶颈。
3. **Outbox 积压与 worker 并发**：写场景期间 pending outbox 峰值 723–1424，drain 由脚本在每个场景前等待，但 worker 处理/wal/autovacuum 与前一场景的余波可在下一场景叠加。invite 的 `member.changed` 事件还会触发 Router 的 FOR SHARE 成员快照请求，这些请求也在同一房间锁上排队（invite1/2/clean2 共采到 44 行），属于真实系统路径，不应从证据中剔除。
4. **1 档基线服务时间**：send p50 4.5–5.8ms、invite p50 6.0–7.3ms（P99 7.2–12.8ms / 9.3–12.5ms）。在单房间串行下，10 并发理论队列等待约为 `(并发持锁等待数)×服务时间`；服务时间不改时，P99 天然落在约 45–70ms 区间，与观测一致。
5. **`rooms.list` 全程无锁等待贡献**：读路径不取房间写锁；clean1–3 及既有 followup 独立 `create+list` 运行中 P99 均远低于 50ms。原始完整运行的 74.6ms 与 3000+ 房间/outbox backlog/共享主机负载窗口一致，本轮无法复现为稳定失败。

## 4. 干扰与限制

- 共享宿主机并非独占：Windows 侧仍有 family-office vitest/tsc 等其它项目进程，WSL load 最大约 1.9；host CPU 瞬时 1%–26%。本轮 clean1–3 已排除 Web/Electron 测试进程，但不能把残余波动全归为产品或全归为噪声；最终窗口需 lead 协调完全静默 + 明确记录。
- `invite1` 的旧版 busy 检测匹配到了 DSH agent 的 `dsh-subprocess-local` node wrapper（其命令行包含工具命令文本），并非 Electron/Web E2E；误报已在新版检测中移除，`invite2`/`send1`/`clean3` 未再误报。保留该记录以保证透明。
- 本轮没有停止 Outbox Worker/Router，不能做“停 worker 对照实验”；也没有改产品代码、连接池、阈值或 live PG 配置。因此无法把锁队列中的 outbox worker 贡献与服务时间贡献完全分离，只能通过锁 waiter 归属与 1 档服务时间作定性/半定量归因。
- 证据绑定的是当前未提交工作树与 live 二进制；Web v4/Stickers 上线、任何产品代码或配置变化后必须重跑，不能作为最终 revision 性能结论。

## 5. 分类建议（供 lead 决策；本文件不裁决最终通过/失败）

lead 2026-12-17 已确定最终性能窗口的负载分类（本轮遵循）：**(A) 接口级容量：独立房间/群，每个工作者不共享同一热房间，核心接口 ≤50ms 目标适用于此类**；**(B) 单热房间竞争压力：多个工作者并发写同一房间，报告 P99/吞吐/锁等待作为独立容量限制，不宣称满足核心目标**。两类证据都必须保留并如实命名。本轮 clean1–3、invite1–2、send1 全部是 **(B) 单热房间**（同一 direct/pool group 房间），不能拿来宣告类 A 通过；本轮结果用于解释原 4 项 miss 与热房间容量，不改变阈值。

依据当前真实数据，原 4 项 miss 应分为三类而不是同一结论：

1. **`rooms.list@10`（原 74.586ms）→ 主要是 (a) 主机/Outbox backlog 噪声，非产品 SQL 路径问题**。干净窗口 3/3 达标（10.9–12.9ms）；既有 SQL 计划/E2E 复核通过。建议最终验收在干净窗口保留该场景，不据旧数据判失败，也不得删场景。
2. **`messages.send.direct_friend_gate@5`（原 66.325ms）→ 噪声 + 热房间串行 borderline**。干净合并 2/3 达标（42.7、49.5、50.9），孤立 1 次 72.3；`@10` 稳定达标，但吞吐被单房间锁限制在约 280–350 rps。单条 SQL/索引不是原因；剩余是单房间串行队列与共享主机尾部。建议不在本轮直接判通过或失败，在最终隔离窗口按冻结 workload 复验；若要降低单房间 P99，须产品决策（减少事务服务时间/写入件数，或调整并发/容量目标），不能靠改阈值。
3. **`rooms.members.invite_friend@10`（原 71.273ms）→ 热房间串行是主因，叠加连续组合场景/Outbox+Router 快照竞争（b + a 的混合）**。合并场景 3/3 超标（54.6–70.0），仅 invite 孤立 2/2 达标但贴近阈值（42.2–48.3）；`@5` 全部达标。该场景的“每轮 invite+remove 同一房间”把写事务数翻倍；10 并发下锁队列与 5 连接池使目标天然难稳定满足。仍应保留为真实容量限制证据，不能在最终报告中隐去。

仍然需要的 lead 决策/后续：

- **类 A 独立房间证据**：现有 followup 的 `invite.distinct_groups`（每 worker 独立群）1/5/10 档 P99 13.793/17.684/24.735ms 可作类 A 的邀请参考；但 `messages.send` 的独立 direct 房间、`rooms.list` 的类 A 口径与最终 revision 运行脚本尚未冻结/补跑，须在最终窗口补齐（阈值不变）。
- **是否要求产品优化**：若要求同热房间@10 稳定 ≤50ms，需要缩短房间锁持有时间/事务内 SQL 与外部 Identity 会话校验开销、或调整连接池/事件路径；验证侧可提供锁等待与服务时间分解基线。当前不自行改产品代码。
- **最终隔离窗口**：v4 cutover/Stickers live 后、Web live 测试停止、其它重负载协调后，用同一脚本 + sampler 重跑；同时冻结是否允许停 Outbox Worker/Router 的对照实验。

## 6. 证据索引

- 脚本：`scripts/run_clean_perf.ps1`、`scripts/lock_sampler.sh`、`scripts/lock_sampler_detail.sh`
- 原始结果：`logs/g2-perf-{clean1,clean2,clean3,invite1,invite2,send1}.{json,stderr.log,meta.txt,exit.txt}`、`logs/lock-sampler-*.log`、`logs/lock-waiters-*.log`、`logs/g2-perf-invite1.busy-during.txt`
- 关联既有证据：`../../g2/collaboration/followup-20261216/REPORT.md`（历史 48k 全量运行与 diag）、`../../g2/collaboration/SQL-INVENTORY.md`、`../../g2/collaboration/logs/explain-summary.md`
