# Verification / Performance 最终验收前交接索引

日期：2026-12-17（UTC）；owner：`verify-performance`；分支/基线：`refactor` @ `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交工作树）。**本目录是验证/性能 owner 的阶段成果与交接，不是最终独立验收，不签发 passed/failed/blocked，不更新 OpenSpec tasks。**

当前状态：lead 已完成最终 Rust binaries 冻结与 8 个 app 容器重启，`/proc/1/exe` hash 已绑定真实最终文件；**最终隔离性能窗口已由 `verify-performance` 执行完成**（08:42–08:54Z，见 [`20261217-final-window/REPORT.md`](20261217-final-window/REPORT.md)）。本窗口期间未 build/未写共享 target、未重启容器；Web live 测试被 lead 保持 hold，窗口结束后可由 lead 恢复 Web layout E2E。lead 已裁定 Files GC 候选/对账扫描为**类 C 后台维护，独立 P99≤50ms**，在线 SQL/API 门槛保持不变；最终报告须单列类 C。

## 交付物

| 文件 | 内容 |
| --- | --- |
| [`20261217-final-window/REPORT.md`](20261217-final-window/REPORT.md) | **freeze 后最终窗口真实结果**：类 A（send/invite/list/pin PUT）、类 B（热房间失败保留）、Files JSON（metadata/grant）、Stickers JSON（favorite add/remove + sync v4 BFF）、post-freeze SQL P99、`/proc/1/exe` hashes、退出码/采样/失败分母、精确阻塞范围 |
| [`20261217-gap-audit/GAP-MATRIX.md`](20261217-gap-audit/GAP-MATRIX.md) | 对照最终验收计划与 G2/pin/Files/Stickers/ID 计划的覆盖/缺口/失效风险矩阵、可复用/须重跑/lead 决策摘要 |
| [`20261217-g2-p99/REPORT.md`](20261217-g2-p99/REPORT.md) | G2 4 项核心 P99 miss 的干净窗口复现（6 次运行，0006/v3 历史 provisional）、锁等待/Outbox 诊断、类 B 结论与 lead 裁定分类 |
| [`20261217-sql-p99/METHOD.md`](20261217-sql-p99/METHOD.md) / [`REPORT.md`](20261217-sql-p99/REPORT.md) | SQL 查询级 P99 方法（会话级 statement duration 日志；auto_explain/log_min_duration/pg_stat_statements/SQLx spans 对比与限制）、临时库 0007/0001 seed、63 查询×1000 结果（v4b、v4final、freeze 后三 run）、Files GC 类 C |
| [`20261217-class-a-perf/REPORT.md`](20261217-class-a-perf/REPORT.md) | 类 A 脚本说明与执行结果索引（最终窗口已跑；4 场景 1/5/10×1000，exit 0） |
| [`20261217-files-perf/`](20261217-files-perf/scripts/files_json_perf.mjs)、[`20261217-stickers-perf/`](20261217-stickers-perf/scripts/stickers_perf.mjs) | 新增验证专用 Files JSON（metadata single/batch10、file-grants message10）与 Stickers JSON（favorite add/remove、sync v4 BFF）脚本及最终窗口日志 |
| [`runbooks/FINAL-PERFORMANCE-RUNBOOK.md`](runbooks/FINAL-PERFORMANCE-RUNBOOK.md) | 最终隔离性能窗口运行手册（类 A/B/C、脚本清单、采样、失败分母、回落、阻塞） |
| [`runbooks/FAULT-RESTART-RUNBOOK.md`](runbooks/FAULT-RESTART-RUNBOOK.md) | 两轮真实故障/重启矩阵、项目容器边界、队列回落观测、Windows/WSL Docker 重启风险、Stickers/v4 待补命令 |
| [`phase2-20261217/README.md`](phase2-20261217/README.md) | **Phase 2 准备（live 执行等待 Web all-clear + lead 窗口）**：新增 byte transfer、Files extra（文件消息/撤回/群头像）、Stickers extra（发送/favorite grant context）、Pin 其它端点、v4 2MiB 最坏页、100k 对象 seeder 脚本与状态/阻塞、Fault 矩阵两轮计划 |
| [`phase2-20261217/PHASE2-REPORT.md`](phase2-20261217/PHASE2-REPORT.md) | **Phase 2 真实执行结果（Web layout ALL-CLEAR 后，09:12–09:51Z）**：Files/Stickers/Pin 额外 JSON、v4 2MiB 最坏页、字节预算（含失败尝试保留/修复）、100k 真实 Files/MinIO 对象、两轮 11 服务组 fault/restart 矩阵（恢复 probe 22/22）、GC worker/ID budget 精确 blocker、数据/资源/失败分母 |
| [`20261217-live-baseline/live-baseline.txt`](20261217-live-baseline/live-baseline.txt) | 07:59Z 早期只读基线（0006 当时）；`live-baseline-pre-cutover-0006.txt` 保留；`post-cutover-v4-state.txt` 记录 v4 cutover 后状态与 `/proc/1/exe` 为 deleted 的证据绑定缺陷 |
| [`20261217-final-window/live-baseline-final.txt`](20261217-final-window/live-baseline-final.txt) | freeze 后最终基线（含 `/proc/1/exe` hash、迁移 1–7/1/1–2、FK/UUID、行数、容器与健康） |
| [`secret-scan.txt`](secret-scan.txt) | 本 verification 目录秘密扫描结果（不输出值；最近一次见文件内容） |

**运行进程绑定缺陷（本阶段发现并已由 lead 修复）**：共享 `/target/debug` 在旧容器运行期间可被新构建覆盖；按路径计算的 SHA-256 不代表运行中二进制。v4 cutover 后检查发现 collaboration/outbox/files/files-worker 的 `/proc/1/exe` 为 `(deleted)`；lead 随后冻结最终 Rust binaries 并重建/重启容器，最终 baseline 中 `/proc/1/exe` 已等于 `/target/debug/*`。G2 类 B 历史 0006 数据的进程绑定以“live migration 0006 + v3 行为 + 时间窗”为准；最终窗口以 `/proc/1/exe` hash 绑定。`capture_baseline.sh` 已补 `/proc/1/exe` 采集。

## 最终窗口真实结果（freeze 后，非最终独立验收结论）

1. **类 A（独立房间/群 + pin PUT）**：exit 0；12,000/12,000 有效样本、0 失败；P99@10 = send 16.455ms、invite 21.633ms、rooms.list 15.216ms、pin 10.194ms（全部 ≤50ms 核心目标）；lock waiters 0。
2. **类 B（单热房间）**：exit 1；9,000/9,000 有效样本、0 HTTP 失败；enforce failures：send@5 53.874ms、send@10 76.261ms、invite@10 92.480ms（>50ms；<100ms 硬门槛）；rooms.list@10 12.805ms 达标；lock waiters 150 行全部为 `lock_room`(134) 与 Router `FOR SHARE`(16)，max waiter=4，max pending outbox=4186。**保留为容量限制，不宣称满足核心目标。**
3. **Files JSON**：exit 0；9,000/9,000 有效；P99@10：metadata single 10.449ms、batch10 14.237ms、file-grants message10 10.878ms；setup 100 真实上传/100 真实图片消息/100 grants。
4. **Stickers JSON**：exit 0；9,000 操作样本（add/remove 各 3000、sync v4 页 3000）；P99@10：add 20.538ms、remove 14.329ms、sync v4 页 14.529ms；真实 Files reserve/Outbox 与 BFF v4 同步探针。
5. **SQL P99（freeze 后临时库 run 20261217-freeze）**：63,000/63,000 样本 exact、failures=[]；Collab 37 查询最大 P99 2.018ms；Files 非 GC 最大 P99 0.406ms；类 C GC `ready_unbound` 20.916ms / `ready_released` 8.795ms（≤50ms）；临时库已 DROP。
6. **未执行/精确阻塞**：100k 真实 MinIO 对象与 GC/worker 吞吐、1KiB/1MiB/10MiB 字节预算与边界、文件消息/头像等其余接口 JSON 压测、Pin 其它端点独立压测、Stickers Files worker verify/发送/grant context 接口级压测、两轮故障/重启与队列回落、v4 2MiB 最坏页、S7/旧 ID 遗留、最终独立验收。详见 final-window REPORT §4 与 GAP-MATRIX。

## 较早 provisional 证据（0006/v3，历史输入）

- G2 4 miss 干净窗口复现：clean1–3 合并 + invite1–2 + send1；`rooms.list@10` 3/3 达标；`invite@5`、`send@10` 达标；`send@5` 2/3 达标 42.7–50.9ms、孤立 72.3ms；`invite@10` 合并 3/3 超标 54.6–70.0ms、孤立 2/2 达标 42.2–48.3ms；全部锁等待为 lock_room/Router FOR SHARE；分类：rooms.list 噪声、send@5 噪声+热房间 borderline、invite@10 热房间串行+Outbox/Router 竞争；非 SQL 计划问题。
- SQL P99 v4b/v4final：Collab 全部 ≤1.790/1.521ms；Files 非 GC ≤0.467/0.25ms；GC 均 ≤50ms（类 C）；方法限制见 METHOD/REPORT。

## 可复用 / 必须重跑 / 需 lead 决策

- **可复用输入（非最终结论）**：各 change 计划/设计/owner 自测报告；G2/Pin/Files/Realtime/Identity 已有真实功能/安全/负向证据；既有 EXPLAIN 种子/计划（G2 51、Files 24、pin 2）；本目录最终窗口真实 HTTP/SQL 结果、锁/Outbox 采样、运行 exe hash 与脚本；具体复用边界见 GAP-MATRIX。
- **必须由最终独立 Agent 复核/重跑或补齐**：最终尝试目录/证据绑定；全部功能/安全/UI/Electron 关键子集（含 v4 收藏与 Web layout）；上述未执行性能/字节/规模/故障项；两轮故障重启；2MiB v4 最坏页；S7/旧 ID waiver；最终结论与 OpenSpec tasks。
- **需 lead 决策**：最终性能/故障窗口后续安排（100k MinIO 对象/字节预算/其余接口压测是否另排）；旧 UUID 库拒绝无法重演的处理与 S7 范围；残余风险（旧 HTTP 客户端、EXIF/GPS、无收藏上限/限流、墓碑不清理、GC 类 C 资源影响等）的接受方式。**已解决**：GC 类 C P99≤50ms（lead 决定）；G2 类 A/B 口径（lead 决定）；运行 exe 绑定缺陷（lead 冻结并重启后已修复）。

## 纪律与限制

- 未修改产品服务/Web/共享平台/OpenSpec/tasks/AGENTS/其他 owner 证据；仅新增本 verification 目录与验证专用脚本。未提交/推送/归档；未重启/停止任何容器（live 容器全程由 lead/owner 操作）；未触碰其它项目资源/端口/卷；未打印密码/token/DSN/grant。
- 最终窗口期间本 owner 未执行 build、未写共享 target；仅真实 HTTP 与临时库 SQL。共享宿主非独占（load/CPU 记录在各 meta），不是独占主机；限制与噪声证据在报告中明示。
- 所有结果由验证 owner 采集，最终签名仍由未参与实现的新独立 Agent 给出；本目录不签 passed/failed/blocked。
