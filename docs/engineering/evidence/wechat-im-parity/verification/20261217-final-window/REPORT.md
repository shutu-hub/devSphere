# 最终隔离性能窗口（freeze-complete 后）真实结果

日期：2026-12-17（UTC）；owner：`verify-performance`；窗口：约 08:42–08:54Z（见各 meta）。**这是验证 owner 的性能窗口真实结果，不是最终独立验收结论；不签发 passed/failed/blocked。**

## 1. 运行进程/环境绑定（lead freeze 后）

- HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交工作树）；lead 已冻结最终 Rust binaries 并重启 8 个 app 容器；baseline 采集见 `live-baseline-final.txt`（`../20261217-live-baseline/capture_baseline.sh` 读取）；迁移：Collaboration 1–7、Files 1、Identity 1–2；FK=0/UUID 列=0（baseline）；17001–17005 health=200。
- 运行时 exe hash（`/proc/1/exe`，capture 时 link 等于 `/target/debug/*`，无 `(deleted)`；详见 baseline `live_running_exe_sha256` 段）：

| 容器 | `/proc/1/exe` SHA-256 |
| --- | --- |
| identity | `e00d96db39f6a4d03c1a2a1cd7daa5c0ad10e2ea0aea8c7cc576e435c8526e2b` |
| collaboration | `e9c333e4dc69561b32be6a284ad98193cf8f5abe2ef969d0683f6c299bc421fd` |
| outbox | `19be24179e14b2505448c7fdd13951c2b8144bc6e7bdb28094e858c763f8a957` |
| realtime gateway A/B | `2b5514681b63033fe39b741bf5b4702cdc1303a4c59985d4d6faf9b9d091035e`（各） |
| router | `eef73d5808374507f52d250a07f68a928e4c8081eb8899ba364bfa22722a2b47` |
| files | `55d4b8b4335ab4b028d789470afe97828aed66d59a73df9c3320781e36464c16` |
| files-worker | `a350fc9482e8d14a8e251accd7f3fab6796a78172fc9fea2d060f7cc29cda204` |

- 窗口期间本 owner 未执行任何 build、未写共享 `/target`、未重启/停止容器、未改 live 配置/迁移；仅真实 HTTP 压测（class A/B、Files、Stickers）与临时库 SQL P99（不写 live 业务库）。各 wrapper meta 的 `web_test_process_seen_during=False`（无 electron.exe/Web 测试 runner 被检测；Web layout 实现被 lead 要求不跑 live 测试）。
- 共享宿主非独占：窗口 WSL load 约 1.3–2.2，Windows 瞬时 CPU 负载 6%–28%；记录在各 meta，不能把尾部全部归因于产品或全部归因于噪声。

## 2. 结果汇总（真实运行；负数/失败保留）

### 2.1 G2 类 A（独立房间/群 + Pin PUT）— **全部达标**

命令：`powershell.exe -NoProfile -ExecutionPolicy Bypass -File docs/.../verification/20261217-class-a-perf/scripts/run_class_a_perf.ps1 -Label final-a-1 -Samples 1000 -Tiers 1,5,10`；**实际退出码 0**；12000/12000 有效样本、0 失败（setup：21 用户、530 房间、20 好友对；真实 HTTP）；lock sampler 0 行 waiter（max_lw=1，来自 setup 过渡；outbox 峰值 6180）。结果文件 `logs/class-a-final-a-1.json`（copy 自 `../../20261217-class-a-perf/logs/`）。

| 场景（每 worker 独立对象） | P99 @1 | P99 @5 | P99 @10 | @10 吞吐 rps |
| --- | ---: | ---: | ---: | ---: |
| A.messages.send.direct_independent_rooms | 11.416 | 10.770 | **16.455** | 998.7 |
| A.rooms.members.invite_friend_independent_groups | 11.848 | 16.540 | **21.633** | 432.0 |
| A.rooms.list.independent_users（50 项满页） | 9.916 | 10.595 | **15.216** | 1149.5 |
| A.rooms.pin.set（PUT pin，交替/幂等） | 7.352 | 7.286 | **10.194** | 1687.5 |

全部 P99 ≤21.633ms（核心目标 ≤50ms）；硬门槛 <100ms。类 A 下 `messages.send` 的 P99 与热房间类 B 的差距是本窗口的关键对照。

### 2.2 G2 类 B（单热房间竞争压力）— **真实超标，保留为容量限制，不宣称满足核心目标**

命令：`run_clean_perf.ps1 -Label final-b-1 -Scenario 'messages.send.direct_friend_gate,rooms.members.invite_friend,rooms.list' -Samples 1000 -Tiers 1,5,10`；**实际退出码 1**；9000/9000 有效样本、0 HTTP 失败；enforce failures：`messages.send@5 P99=53.874ms`、`messages.send@10 P99=76.261ms`、`invite@10 P99=92.480ms`（均 >50ms 核心目标，但 <100ms 硬门槛）。结果 `logs/g2-perf-final-b-1.json`。

| 场景（同一热房间） | P99 @1 | P99 @5 | P99 @10 |
| --- | ---: | ---: | ---: |
| messages.send.direct_friend_gate | 14.053 | **53.874** | **76.261** |
| rooms.members.invite_friend | 12.071 | 31.536 | **92.480** |
| rooms.list（同一 owner） | 5.166 | 10.506 | 12.805 |

采样：`lock-sampler-final-b-1.log` 297 样本，max lock waiters=4，max pending outbox=4186；`lock-waiters-final-b-1.log` 150 行全部为 `lock_room`（rooms FOR UPDATE）134 行 + Router membership snapshot `FOR SHARE` 16 行。与 `PG_POOL_MAX=5` 和同房间行锁串行一致；不是单条 SQL 计划问题（SQL P99 见 §2.4）。

### 2.3 Pin / Files / Stickers HTTP JSON（类 A 独立用户/对象）— **全部达标**

- **Pin**：`rooms.pin.set`（PUT /v1/rooms/{id}/pin）已包含在类 A 运行中，P99 @1/5/10 = 7.352 / 7.286 / 10.194ms，有效 3000 样本；读取字段由类 A rooms.list/detail 功能与 SQL P99 覆盖；其他 pin 端点未单独建立 1/5/10×1000 脚本（见 §4）。
- **Files JSON**：命令 `run_files_perf.ps1 -Label final-f-1 -Samples 1000 -Tiers 1,5,10`；**exit 0**；9000/9000 有效样本；setup 真实上传 100 个 PNG（45KB 级）并发送 100 条真实 image 消息、签发 100 个真实 message grant；lock waiters=0；max outbox=4。同一 run 中每个 tier/scenario 前重新签发 grants，不记录 grant/token。

| 场景 | P99 @1 | P99 @5 | P99 @10 |
| --- | ---: | ---: | ---: |
| A.files.metadata.single（GET /v1/files/{id}） | 4.950 | 4.284 | 10.449 |
| A.files.metadata.batch10（POST /v1/files/metadata） | 5.006 | 5.517 | 14.237 |
| A.collaboration.file_grants.message10（POST /v1/file-grants 10 项） | 5.576 | 9.422 | 10.878 |

结果 `logs/files-perf-final-f-1.json`；wrapper/meta `logs/files-perf-final-f-1.meta.txt`。

- **Stickers JSON**：命令 `run_stickers_perf.ps1 -Label final-s-1 -Samples 1000 -Tiers 1,5,10`；**exit 0**；9000 操作样本（add 3000、remove 3000、sync_v4 3000）；setup 10 个真实用户、10 个真实上传 sticker、真实 v4 同步探针通过（BFF `/v1/sync` 返回 `v4.` token 且含 active favorite）；favorite add 真实调用 Files reserve/版本/Outbox，remove 真实写墓碑/Outbox；lock waiters=0；max outbox=3812（add/remove 循环产生）。

| 场景 | P99 @1 | P99 @5 | P99 @10 |
| --- | ---: | ---: | ---: |
| A.stickers.favorite.add | 13.127 | 14.471 | 20.538 |
| A.stickers.favorite.remove | 8.695 | 9.305 | 14.329 |
| A.stickers.sync_v4.page（Realtime BFF，1 active favorite） | 8.651 | 9.339 | 14.529 |

全部 HTTP 状态符合预期（add=200×3000、remove=204×3000、sync=200×3000），无失败/超时；结果 `logs/stickers-perf-final-s-1.json`。

### 2.4 SQL 查询级 P99（post-freeze 临时库，run `20261217-freeze`）

命令：`wsl -d Ubuntu-22.04 -- python3 docs/.../verification/20261217-sql-p99/scripts/run_sql_p99.py --iterations 1000 --run-id 20261217-freeze`；exit 0；schema：`schema-collaboration-0007-final-window.sql` / `schema-files-0001-final-window.sql`（由 live 只读 dump，与 v4 内容一致）；63,000/63,000 样本 exact、failures=[]；临时库已 DROP（`syncwave_verify_p99c_b93921b0`、`syncwave_verify_p99f_1c29647a`）；不接触 live 数据/服务。

- Collaboration 37 条查询：最大 P99 **2.018ms**（`rooms.list.heavy_owner`；P50 0.815ms），其余 ≤0.906ms；在线 SQL ≤5/10ms 目标全部满足（provisional SQL 级，不代表接口级）。
- Files 26 条查询：非 GC 最大 P99 **0.406ms**（`select_unconfirmed`）；**类 C** GC 候选 `gc_ready_unbound` P99 **20.916ms**（P50 12.767ms）、`gc_ready_released` P99 **8.795ms**（P50 7.410ms），均在 lead 裁定的类 C 后台维护 P99≤50ms 内，不混入在线门槛。结果 `logs/{collaboration,files}-p99-20261217-freeze.json|md`。
- 日志开销 A/B（n=1000/1000）：P50 0.130→0.146ms（+0.016ms）、P99 0.254→0.333ms（+0.079ms）；主结果使用 server-side duration。
- 结果绑定 freeze 后 live schema 与当前查询目录（源码快照）；写查询为回滚下语句时间；最终独立验收仍需复核，详见 `../20261217-sql-p99/REPORT.md` / `METHOD.md`。

## 3. 窗口后状态

所有 wrapper 已完成、无采样器/压测 Job 残留；仅临时库被创建并 DROP；live 容器未由本 owner 重启/停止；本窗口结束，可按 lead 安排恢复 Web layout E2E（Web live tests 可解除 hold）。未在窗口内执行 build/共享 target 写入。

## 4. 已记录但本轮窗口未执行的精确阻塞范围（不静默跳过）

1. **100k 真实 MinIO 对象 + GC/worker 吞吐/资源影响**：未运行。本轮仅 Files JSON setup 真实上传 100 个 PNG（约 45KB/个）与 Stickers setup 10 个真实上传，**不是 100k 对象/容量种子**；未测 bucket 对象总数/用量、worker GC 扫描/删除吞吐、与聊天并发的连接/锁影响。属 Files 验收计划 D4/D6/F1 缺口，需另行窗口/owner 脚本。
2. **字节传输预算**：1KiB/1MiB/10MiB × 1/5/10 上传/下载、25MiB/5MiB 边界、Range/416、首字节/总时长/吞吐/取消/对象 SHA **未构建/未测**（本轮只有真实功能上传 setup，不是字节预算证据）。精确缺口：所有尺寸/并发档样本数=0，无 attempt 日志；不得用元数据 P99 或 setup 上传冒充。
3. **Pin**：仅完成 PUT pin（1/5/10×1000）性能；GET detail/同步 full pin 字段的独立接口级 1/5/10×1000 未单独测得（由 rooms.list 类 A 与 SQL P99/owner 功能测试部分覆盖）。
4. **Files**：metadata single/batch10 与 file-grants message10 已测；**文件消息发送/撤回/群头像 PATCH/内部 reserve/verify、Files/Pin 的其它接口** 未建立独立 1/5/10×1000 JSON 压测；不是本轮通过项。100k Files DB 种子仅用于 SQL P99 临时库（26 查询），非 live Files 规模。
5. **Stickers**：favorites add/remove（真实 Files reserve/版本/Outbox）与 sync v4 BFF 页已测；Files worker favorite verify 延迟、收藏消息发送、favorite grant context 的接口级 1/5/10×1000 未单独测；以及 5 万收藏/大量墓碑的 HTTP 页性能（SQL 层已用 75k 收藏种子验证）。
6. **类 C GC worker 资源/并发影响**：SQL 候选查询 P99 已测在类 C 内，但 GC worker 真实 MinIO 删除/对账吞吐与对聊天/上传的资源影响未测。
7. **故障/重启/队列回落两轮矩阵**与 **2MiB v4 最坏页真实 BFF**：本性能窗口未执行（见 `../runbooks/FAULT-RESTART-RUNBOOK.md`；由 lead 分开调度；本轮 Stickers sync 探针只用小页）。
8. **S7 / 旧 ID 遗留 / 最终独立验收**：仍未裁决/未执行；本 owner 只提交真实窗口结果，不签最终结论。

## 5. 证据索引

- 本窗口日志复制：`logs/class-a-final-a-1.*`、`logs/g2-perf-final-b-1.*`、`logs/files-perf-final-f-1.*`、`logs/stickers-perf-final-s-1.*`、`logs/lock-sampler-final-*.log`、`logs/lock-waiters-final-*.log`、`logs/*-p99-20261217-freeze.*`（sampler 原文分别位于对应验证目录）。
- 基线：`live-baseline-final.txt`（含 `/proc/1/exe` 与路径 hash 对比、健康、迁移、行数）；`baseline-capture.txt` 为脚本输出。
- 脚本：`../20261217-class-a-perf/`（含 pin 场景）、`../20261217-g2-p99/`（类 B）、`../20261217-files-perf/`（Files JSON）、`../20261217-stickers-perf/`（Stickers JSON）、`../20261217-sql-p99/`。
- 运行手册/缺口：`../runbooks/FINAL-PERFORMANCE-RUNBOOK.md`、`../runbooks/FAULT-RESTART-RUNBOOK.md`、`../20261217-gap-audit/GAP-MATRIX.md`、`../README.md`。
