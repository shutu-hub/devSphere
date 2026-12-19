# Syncwave 微信式 IM 最终验证覆盖审计（Gap Matrix）

日期：2026-12-17（UTC）；owner：`verify-performance`（Verification / Performance）；性质：**最终独立验收前的覆盖审计与缺口清单，不是最终 passed/failed/blocked 结论**。范围：微信式基础 IM 最终验收计划（`docs/engineering/wechat-im-parity-acceptance-plan.md`）与 G2/pin/im-files/im-stickers/bigint 验收计划，对照当前工作区、live 状态与各 owner 证据目录。

审计时 live 状态（`../20261217-live-baseline/live-baseline.txt`，2026-12-17T07:59Z）：branch `refactor` @ `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交）；Collaboration migration 1–6（im-files 构建，sync v3，**当时尚无 0007/v4**）；Files migration 1；Identity migration 1–2；三库 FK=0/UUID 列=0；17001–17005 ready=200；全部 `syncwave-s1-*` 容器运行（restart=no）。path binary hashes 见该文件（注意共享 target 覆盖缺陷，见 A1）。**随后 2026-12-17T08:2xZ lead 窗口完成 v4 cutover：live Collaboration/DB 0007（sync v4），outbox 重建；lead 随后确认 v4 live 功能测试完成、后端 final（0007/v4/WS v3），并正在冻结最终 Rust binaries/重建 app 容器以使 `/proc/1/exe` 绑定真实最终文件；冻结完成前所有 live 测试/负载暂停。** SQL 临时库 final-window 复跑已完成（v4final）。

状态图例：`COVERED-PROV`＝当前 revision 的自测/owner 证据存在且可作输入，但未独立验收、最终 revision 变更后需重跑；`PARTIAL`＝部分覆盖；`MISSING`＝必需证据未做；`BLOCKED`＝被未上线切片/窗口阻塞；`LEAD-DECISION`＝需 lead 裁决语义或预算；`INVALID-RISK`＝旧证据在新变更后确定失效或不能绑定最终 revision。

## 最终窗口更新（freeze 后，08:42–08:54Z；真实结果覆盖本矩阵下列未决状态）

- **A1 已改善**：lead 冻结最终 Rust binaries 并重启 app 容器；最终 baseline `../20261217-final-window/live-baseline-final.txt` 记录 `/proc/1/exe` hash（identity/collaboration/outbox/realtime/router/files/files-worker，无 `(deleted)`），并与路径一致。最终窗口期间未 build/未写共享 target。最终独立验收仍需绑定尝试目录/指纹。
- **B4 已补最终窗口**：类 A（独立房间/群 + pin）exit 0，12000 样本，P99@10 = send 16.455 / invite 21.633 / rooms.list 15.216 / pin 10.194ms；类 B exit 1，send@5 53.874、send@10 76.261、invite@10 92.480ms 超标（rooms.list@10 12.805ms 达标），锁等待 150 行均 lock_room(134)+Router FOR SHARE(16)，max lw=4。原 4 miss 的 final-window 结果与 0006 provisional 分开保存（`../20261217-final-window/REPORT.md`）。
- **C2 / D5 / Stickers E1–E4 部分关闭**：Pin PUT 1/5/10×1000（类 A 内）；Files metadata single/batch10 与 file-grants message10 1/5/10×1000（exit 0，9000 样本）；Stickers favorite add/remove 与 sync v4 BFF 1/5/10×1000（exit 0，9000 操作样本）；v4 功能 E2E 已由 owner 完成、后端已 freeze。
- **仍未关闭（不得由以上通过项抵消）**：100k 真实 MinIO 对象/GC worker 吞吐与资源影响；1KiB/1MiB/10MiB 字节预算及 25MiB/5MiB 边界/Range/取消；文件消息/撤回/头像等其余接口 JSON 压测；Pin 其它端点独立压测；Stickers Files worker verify/收藏发送/favorite grant context 的接口级压测；两轮故障/重启与队列回落；v4 2MiB 最坏页；S7/旧 ID 遗留；最终独立验收。详见 final-window REPORT §4。GC 类 C 已由 lead 裁定≤50ms，freeze SQL P99 20.916/8.795ms 在内。
- **Phase 2 进度/范围裁决（lead）**：剩余缺口的验证脚本已准备（`../phase2-20261217/`），live 执行等待 Web layout E2E all-clear + lead 单独 START；100k MinIO 对象/GC worker、字节预算、文件/收藏/Pin 延伸、v4 2MiB、两轮故障矩阵已获批准但未执行；5MiB 合法 PNG fixture 已离线生成。**旧 UUID DB-rejection waived/unverified；S7/P1 旧最终验收不执行/不宣称；ID generator 预算/负向基线 blocked（无现成脚本且不能写共享 target，另见 `ID-BUDGET-NOTE.md`）。** 不单方面 waive 其它项。

## A. 基线、迁移与最终绑定

| ID | 验收要求 | 现有证据 | 状态 | 缺口/失效风险与待办 |
| --- | --- | --- | --- | --- |
| A1 | 最终 revision/工作树指纹/环境/服务/迁移基线绑定 | 各 owner 证据多绑定 HEAD `ea69b4c…` + 未跟踪工作树；本次新增 `../20261217-live-baseline/live-baseline.txt`（迁移、FK/UUID、行数、镜像 digest、路径 SHA、健康）与 `post-cutover-v4-state.txt`（live 0007、v4 运行 exe hash）。**发现**：共享 `/target/debug` 在旧容器运行期间被新构建覆盖，路径 SHA 不能绑定运行进程；cutover 后多个 `/proc/1/exe` 为 `(deleted)`；identity/realtime/router 的运行 exe 可按 `/proc/1/exe` 取 hash | INVALID-RISK | 现工作树仍非最终 revision（测试数据变更）；最终须冻结构建/禁止共享 target 重建，用 `/proc/1/exe`（或不可变镜像 digest/构建 ID）+ 迁移/行为时间窗绑定运行进程，并重跑关键子集。G2 历史 provisional 数据只以 0006/v3 行为+时间窗绑定，不能引用旧路径 SHA 作为进程证明。 |
| A2 | Identity 0001–0002、Collaboration 0001–0006（+0007）、Files 0001 的 fresh/升级/重复/失败回滚/权限 | `../../pin/20261217-apply/REPORT.md`（1–5 fresh/legacy/重复）、`../../im-files/collaboration/20261217-apply/REPORT.md`（1–6）、`../../im-files/files/REPORT.md`（Files 1 fresh/重复/权限）、`../../g2/collaboration/REPORT.md`（0003/0004/legacy）；临时库 0007 验证见 `../../im-stickers/collaboration/20261217-apply/REPORT.md`；**live 已 0007**；live 迁移验证日志待 owner/cutover 记录确认 | PARTIAL | 0007 已 live 应用（lead 窗口），但仍需最终 migration evidence（live/临时 fresh 1→7、升级/重复/失败回滚、权限）在最终 revision 上绑定；当前 cutover/验证报告尚未见 final 更新。 |
| A3 | 无外键/无 UUID/runtime 与 migrator 分权 | live 三库 FK=0/UUID=0（本次基线）；G2/pin/im-files/files 迁移/契约测试与 0006/0007 负向 | COVERED-PROV | 0007 后重查 FK/UUID/授权（`file_references`、`user_sticker_favorites`、outbox CHECK）；无外键独立复核（`../../no-foreign-keys/20261216-apply/REPORT.md`）尚未见独立结论（AGENTS 称待最终统一复核）。 |
| A4 | 旧 ID 基线遗留（`bigint-snowflake-ids`） | `../../../bigint-snowflake-ids/20261216-apply/INDEPENDENT-ACCEPTANCE.md`：独立复核结论 **blocked**。已澄清/解决：Electron 启动问题已通过复制打包应用到普通 ACL 临时路径完成 E2E；G2/pin/Files E2E 均在该方式下运行。未解决：旧 UUID 库拒绝无真实日志（旧库已授权销毁，仅快照）、生成器 1/5/10×10 万预算与 ID 负向基线在本审计中未见证据、S7 未执行 | LEAD-DECISION | 不能宣称 S7 passed；旧 UUID 拒绝只能替代验证并在最终报告列 waived/未验证，需 lead 明确接受方式；S7 至少须在 BIGINT 基线上重做或由 lead 决定最终验收合并范围；补 ID 预算/负向基线或记录 waived。 |
| A5 | S7 / P1 核心最终验收 | `../../../p1/S7/20261216-s1/PAUSED.md`；S7 种子仅有 `docs/engineering/evidence/p1/S7/20261217-g2-followup/seed/`（G2 follow-up 自测输入，非 S7 验收） | MISSING | S7 未执行；旧 UUID S1–S6/S7 证据仅历史；最终独立 Agent 须在最终 revision 判断是否合并执行 S7 要求（含 1/5/10 每档 ≥10 分钟混合负载），或由 lead 正式裁决最终验收范围。 |
| A6 | 迁移顺序/前置数据保持（0003/0004 owner preflight、0005、0006、0007） | G2/pin/im-files 报告含升级/旧数据保留/重复执行；live 版本顺序 1–6 | COVERED-PROV | 0007 live 未做；v4 后重跑最终迁移链；0007 回滚/失败 preflight 不得自动修复。 |

## B. G2 联系人与群聊

| ID | 验收要求 | 现有证据 | 状态 | 缺口/失效风险与待办 |
| --- | --- | --- | --- | --- |
| B1 | 17 个 G2 写接口/场景各 ≥20 次真实调用、核心 1/5/10×100 次功能复验、负向基线 | `../../g2/collaboration/followup-20261216/REPORT.md` §4.1/4.2/4.3：coverage exit 0（各 endpoint 40–180 次）、negative baseline 8/8 故意失败 exit 1、collaboration_budget exit 0（1/5/10 各 100）；`../../g2/collaboration/REPORT.md` | COVERED-PROV | 需在 v4/最终 revision 重跑；根夹具/脚本中 v3 token/sync 断言（如 `collaboration_budget`、`g2_coverage`、`g2_perf` 的 `token.startsWith('v3.')`/页段形状）在 sync v4 后会失效——owner/lead 须更新 v3→v4 夹具；不从验证侧放宽断言。 |
| B2 | G2 Web/Electron（通讯录、新朋友、群管理、只读/禁言、无障碍、同步恢复） | `../../g2/web/20261217-apply/REPORT.md`：真实打包 Electron 23/23 文件 exit 0（含 chat E2E 回归）；pin web 回归 23/23 也复跑 | COVERED-PROV | 23/23 是 Files/pin 之后、Stickers 之前版本；v4 后必须重跑最终包；2MiB 真实数据只触发 50→25，完整递减链仅 Node/Main policy 单测（报告已声明）；旧 HTTP 客户端无版本 gate 残余风险须在最终报告明示。 |
| B3 | G2 全部运行时 SQL 代表性种子 EXPLAIN（5 万用户/2 万房间/100 万消息/30 万成员/25.1 万 friendship/10 万备注/10 万 blocks+requests/500 成员群） | `../../g2/collaboration/SQL-INVENTORY.md`：S1–S50+S8b 共 51 条 EXPLAIN；种子 50k/20k/300k/251k/100k/100k+/1M；无大表 Seq Scan/无界排序；`../../g2/collaboration/logs/explain-summary.md` | PARTIAL | 计划证据可复用为输入；**缺少逐查询重复执行 P99 分布**（本 owner 临时 harness 见 `../20261217-sql-p99/`，v4 后须重跑）；S52 pin 读取冷缓存 33.445ms 需干净/暖缓存复测；G2 500 成员群解散/共享成员同时解散锁等待未单独预算。 |
| B4 | 核心 JSON 接口 1/5/10×≥1000 有效样本 P99、失败分母、资源/锁/连接 | 原始 48k 全量运行 `../../g2/collaboration/followup-20261216/logs/g2-perf.json`（4 项核心目标 miss）；本 owner 干净窗口 6 次运行 `../20261217-g2-p99/REPORT.md`（clean1–3 合并、invite1–2、send1）；lead 已定义最终窗口二类负载：A 独立房间/群接口容量（≤50ms 适用）、B 单热房间竞争压力（报告 P99/吞吐/锁等待，不宣称满足核心目标） | LEAD-DECISION（分类已定，类 A 证据待补） | 当前干净窗口结果均为 **B 类单热房间**：`rooms.list@10` 3/3 达标（10.9–12.9ms，原 miss 未复现）；`messages.send@5` 42.7–72.3ms 波动（borderline）；`invite@10` 合并场景 3/3 超标（54.6–70.0ms）、仅 invite 孤立 2/2 达标（42.2–48.3ms）；`invite@5` 与 `send@10` 已达标。锁等待仅见 `rooms FOR UPDATE` 与 Router `FOR SHARE` 快照，最大 waiter=4 ↔ `PG_POOL_MAX=5`。**类 A 需补**：独立 direct 房间 send、独立群 invite（现有 `invite.distinct_groups` 参考：13.8/17.7/24.7ms）、`rooms.list` 口径的最终 1/5/10×1000 运行；最终窗口在 v4 后重跑，阈值不得下调；B 类结果必须保留；是否产品优化由 lead 后续决定。 |
| B5 | G2 故障/重启矩阵（Identity/PG/Redis/NATS/Collab/Realtime 重启、响应丢失、版本竞争、fail-closed、Worker/Router 重放） | `../../g2/realtime/20261216-apply/REPORT.md` 有 router_restart/fail_closed/poison→DLQ 等；`../../im-files/realtime/20261217-cutover/REPORT.md` §5 明确未跑 `realtime_dependencies`、`realtime_redis_outage`、`realtime_router_fail_closed`、`realtime_router_restart`；`s4_outbox_faults/s4_dlq_faults` 自 G2 起未在 v3 后复跑 | MISSING | 至少两轮真实停机/恢复 + 观察窗口在最终 revision 未做；不能以 G2 旧自测或 Realtime 单点 fixture 代替完整矩阵。 |
| B6 | `/sync` 2MiB 最坏页、BFF 502、客户端有界降 limit、旧 token reset | G2 与 cutover：真实最坏页 1,002,950 bytes；真实 502 `sync_response_too_large` 不截断/不推进 cursor/同 cursor 小页成功；Electron 真实 50→25；`../../g2/web/20261217-apply/REPORT.md` §5；sync v3 reset 由 Realtime 证据覆盖 | PARTIAL | v4 新增 `sticker_favorites` 页后须重做最坏页/超限/旧 v3 token reset 的真实 BFF 证据；完整 limit 递减链真实数据不可达（仅单测）；最终 Electron 行为与旧 HTTP 客户端风险记录。 |
| B7 | G2 任务 7.2–7.7、最终独立验收 | `openspec/changes/g2-contacts-groups/tasks.md` 7.2–7.7 仍 `[ ]` | MISSING | 本矩阵/本 owner 证据不替代 7.7 由未参与实现的新独立 Agent 签结论；tasks 标记由授权方在证据成立后处理，不由验证 owner 改。 |

## C. Pin（会话置顶）

| ID | 验收要求 | 现有证据 | 状态 | 缺口/失效风险与待办 |
| --- | --- | --- | --- | --- |
| C1 | 0005 迁移/API/同步/权限/版本/并发/无副作用、真实集成与 smoke | `../../pin/20261217-apply/REPORT.md`：live 0005 应用成功；33 tests（含 pin_integration 3/3 并发/重入/无事件）；smoke exit 0；Web pin E2E 3/3 | COVERED-PROV | 需在 v4/最终 revision 重跑（pin token 断言已因 v4 更新于 stickers 分支，但 live v4 未上）；`../../pin/web/20261217-apply/REPORT.md` 自测，不等于独立验收。 |
| C2 | pin 点更新/房间摘要 EXPLAIN 与 P99 | pin 报告 §4.1：S51 pin UPDATE 0.410ms（索引正确）；S52 冷缓存 33.445ms（暖缓存 0.778ms 引自 G2 followup） | PARTIAL | S52 受 Docker/WSL 重启后冷缓存影响，未形成干净/暖缓存最终结论；pin API 1/5/10×1000 P99 报告 §6 明确未做；需最终窗口补 JSON P99 与 SQL P99。 |
| C3 | pin 故障/边界（Collab 重启/响应丢失、BFF 不可用、Redis/NATS 故障、sync reset、与移除/解散竞争） | pin 集成/并发测试与 Web E2E 覆盖版本竞争/重入/失败显示；pin web 报告记录测试自身重启 Collaboration/RealtimeB 等；无集中两轮故障矩阵 | PARTIAL/MISSING | 需按验收计划 §5 在最终 revision 补真实两轮故障/恢复与观测；与 Files/Stickers 的最终 UI 回归一起跑。 |
| C4 | pin 任务 3.4/3.5、独立验收 | `openspec/changes/im-conversation-pin/tasks.md` 3.4/3.5 `[ ]` | MISSING | 需补 P99 证据并由新独立 Agent 复核；不自行勾任务。 |

## D. im-files

| ID | 验收要求 | 现有证据 | 状态 | 缺口/失效风险与待办 |
| --- | --- | --- | --- | --- |
| D1 | Files 服务/DB/角色/MinIO bucket/stream/consumer/DLQ/ACL/Identity caller/platform 健康与真实资源 | `../../im-files/files/REPORT.md`（30 tests、28/28 HTTP smoke、31/31 E2E、7/7 reconcile、fault/startup 检查、秘密扫描）、`../../im-files/identity/20261217-apply/REPORT.md`（live Identity caller 23/23）、`../../im-files/collaboration/20261217-apply/REPORT.md`；live 17005 ready=200、Files DB 1 | COVERED-PROV | 实测试验数据在项目库/桶保留（无删除 API）；最终 revision 变化后重跑 provisioning 核对/健康/ACL/秘密扫描；sticker_favorite 的 live 链路待 0007。 |
| D2 | 上传/读取/grant/撤回/引用事件/GC/对账/群头像/安全负向 | Files/Identity/Collaboration/Realtime 报告与真实 E2E；`outbox_files_e2e` ignored 实跑通过；GC/对象一致/30s grant 窗口测试 | COVERED-PROV | 自测级证据；缩略图 best-effort 失败分支未端到端注入；live worker 默认 1h horizon 未等待（用临时 worker 验证）；最终 revision 重跑。 |
| D3 | Files 全部运行时 SQL 代表性种子 EXPLAIN（100k Files/195k refs）与查询延迟 | `../../im-files/files/REPORT.md` §4 + `../../im-files/files/logs/explain/`（24 形状；GC 从 372.7ms Seq Scan 改为四分支后 0.1–19.5ms）；本 owner SQL P99 `../20261217-sql-p99/REPORT.md`（26 查询×1000，v4b + v4final）：点查/核对/GC 其余分支 P99 ≤0.467ms（v4b）/≤0.25ms非GC（v4final），**GC ready_unbound P99 37.974ms(v4b)/16.932ms(v4final)、ready_released 21.340ms(v4b)/22.553ms(v4final)**；lead 已将 GC/对账后台查询定为**类 C 独立 P99≤50ms** | COVERED-PROV（类 C 内；最终窗口复核） | 类 C 两次结果均 ≤50ms；必须单列类 C、不得混用在线 ≤10ms 门槛，线上门槛保持冻结。最终窗口/最终独立验收需复核并记录 GC 与上传/reserve/聊天的连接/锁/吞吐影响。写查询为回滚下测量。 |
| D4 | 规模种子：≥100k Files + **真实 MinIO 对象** + G2/pin 规模分布、GC/worker 吞吐/连接/锁 | Files 报告 §5 明确未做 100k 真实对象、GC/worker 吞吐与连接/锁预算 | MISSING | live Files 仅 138 行；需要在验证专用/最终环境生成 100k 真实对象或明确测试边界（不得小数据估算），并记录耗时/磁盘/桶用量/GC/worker 行为。 |
| D5 | Files 元数据/授权/grant/群头像 JSON API 1/5/10×≥1000 有效样本 P99；字节传输 1KiB/1MiB/10MiB×1/5/10 与 25MiB/5MiB 边界/取消/Range 分开预算 | 仅 owner 单次 smoke/测试；无 1/5/10×1000 P99/字节预算证据 | MISSING | 必须新脚本/新 attempt 实测（JSON 与字节分开，失败分母、首字节/总时长/吞吐、对象 SHA、取消/断连/416、25MiB 20+ 边界）；不要覆盖 owner 测量。 |
| D6 | 故障/恢复两轮：Files server/worker/consumer、MinIO、PG、NATS、Outbox Worker、Collaboration、Realtime、Identity | `../../im-files/files/REPORT.md` §5：临时 Files server MinIO 权限撤销 200→503→200、缺 bucket/worker 依赖失败、GC/reserve 竞态；`../../im-files/files/scripts/fault_tests.sh`；**未做真实 MinIO/PostgreSQL 容器停止-恢复两轮**；cutover 明确跳过部分 realtime 故障 | MISSING | 需最终窗口真实停止/恢复容器（协调、不触其它项目），保留观察窗口与恢复后 DB/MinIO/Outbox/引用/健康状态；Service Worker 重启/对账重放两轮。 |
| D7 | Files/群头像 Web/Electron E2E、无障碍/响应式/安全边界 | `../../im-files/web/20261217-apply/REPORT.md`（自测通过，真实打包 Electron ACL 临时路径、sandbox） | PARTIAL | 报告 §7 自列未覆盖：上传 timeout/窗口关闭/账号切换/下载取消失败 E2E；群头像 direct/disbanded/移除/409 未分别 E2E；v3 cutover 后未全量重跑旧 chat E2E；960×640/1280×800/1440×900 专用截图/对比度/44px 逐控件/reduced-motion/Blob 泄漏未逐项完成。最终 revision 必须补跑/记录。 |
| D8 | WS v3 live / sync 透传 / 文件消息经 Router 端到端 / Router 不消费 Files 流 | `../../im-files/realtime/20261217-cutover/REPORT.md`：17003/17004 v3、18 项 fixture（含 v3 gate/帧/Router/预算/sync v3 size/2MiB/lease/limits/core_loss）通过/负向 3/3；`../../im-files/realtime/20261217-apply/REPORT.md` 为切前证据 | PARTIAL | cutover 后未跑 `realtime_dependencies/redis_outage/router_restart/router_fail_closed`；真实文件消息经 v3 Gateway→Collab→Files reserve→Outbox→v3 Router→客户端完整链路与外部 NATS 流隔离需要最终真实验证（部分由 owner E2E 覆盖，需独立复核）；最终 revision/Electron 全量回归。 |
| D9 | Files 任务 7.x、独立验收 | `openspec/changes/im-files/tasks.md` 7.2–7.11 等仍 `[ ]` | MISSING | 独立验收由新 Agent 在最终 revision 执行；不把实现者自测写成通过。 |

## E. im-stickers（未 live，全部 live 验收 blocked）

| ID | 验收要求 | 现有证据 | 状态 | 缺口/失效风险与待办 |
| --- | --- | --- | --- | --- |
| E1 | 0007 迁移、收藏 API/发送资格/grant/verify/Outbox user 聚合、sync v4 | `../../im-stickers/collaboration/20261217-apply/REPORT.md`：临时 PG 1→7 + 真实 Identity/Files 的 migration_contract、stickers_integration 4、sync_v3_integration 2、isolated check 通过；**lead 2026-12-17T08:2xZ 窗口已 live 应用 0007 并重建 Collaboration/outbox**（本 owner 只读确认 live `_sqlx_migrations`=1–7 并 dump schema）；`CUTOVER-SEQUENCE.md`、`SQL-MANIFEST.md` | PARTIAL | live v4 已生效，但 cutover report/verify 0007/live smoke/favorites_outbox_e2e 与 runs 尚未见 all-clear 证据；Web/Files v4 E2E 正在进行；最终 revision 验证待补。 |
| E2 | Files favorite reserve/verify/worker/事件/GC 真实 live 链路 | `../../im-stickers/files/REPORT.md`：Files 侧接口/worker 分批/真实测试覆盖；§4.1 明确 full Collaboration favorite E2E **blocked**（等待 0007） | BLOCKED | 需窗口后执行 impl-files `full_favorite_e2e.py`、worker favorite verify active/inactive、outbox→NATS→Files 事件链路，并记录实时 DB/引用/对象。 |
| E3 | `/sync` v4 页段/旧 v3 token reset/Realtime BFF 透传/2MiB/WS v3 无新帧 | live 已 0007/sync v4；代码/临时库 sync_v3_integration 通过；live smoke/E2E 与 Realtime BFF 实测待 all-clear | PARTIAL | cutover 后须重跑 sync v4 真实验证、2MiB 最坏页（含收藏页）与旧 token reset；Web v4 尚未完成；旧 HTTP 客户端风险；最终 revision 重跑。 |
| E4 | Web/Electron v4：我的表情/收藏/来源添加/自上传/最近使用账号隔离/Main CSP/IPC/无障碍 | 尚无 Web v4 证据；`../../im-files/web/20261217-apply/REPORT.md` §7 明确 Web 当前不支持 v4；impl-web 正在实现 | BLOCKED | 待 Web v4 实现后重新打包并在普通 ACL 临时路径保持 sandbox 跑真实 Electron；最终 revision 须补全部验收矩阵。 |
| E5 | 代表性 5 万收藏/大量墓碑/冷热用户 SQL EXPLAIN/P99；两轮真实故障/恢复 | `SQL-MANIFEST.md` 的 F1–T1 查询清单、离线 `explain_queries.sql` 未 live；无大种子 P99、无收藏链路故障两轮 | BLOCKED | 窗口后跑 0007 迁移+种子+EXPLAIN/P99（需按 v4 local 代码重新收集）；故障矩阵两轮（Files/MinIO/PG/NATS/Identity/Collab/Outbox/worker）；不能以离线单元测试代替。 |
| E6 | 任务 0–7 全部 OpenSpec 验收、独立验收 | `openspec/changes/im-stickers/tasks.md` 全部未勾 | BLOCKED | 待 cutover 后由各 owner 执行、最终独立 Agent 复核；验证侧只准备脚本/缺口。 |

## F. 跨切片：性能、故障、安全、证据与最终验收

| ID | 验收要求 | 现有证据 | 状态 | 缺口/失效风险与待办 |
| --- | --- | --- | --- | --- |
| F1 | 全量最终性能：核心 JSON 1/5/10 各 ≥1000 有效样本、P50/P95/P99、吞吐、失败分母、错误/超时、资源/锁/连接、压力后回落；G2/Pin/Files/Stickers 各接口 | G2：原始 48k + 本 owner 6 次干净复现；G2 realtime budget（100 次/档，非 1000）与 S7 seed 自测；Pin/Files/Stickers 无 1/5/10×1000 JSON 预算 | MISSING | 需最终隔离窗口统一运行：G2/新建 pin/files/stickers 验证脚本（或复用 owner 脚本并补充），确保停机/负载后回落；v4 后必须重跑 G2 sync 相关场景。 |
| F2 | 运行时 SQL 查询级 P99（代表性种子）用于 G2/Pin/Files（v4 后含 Stickers） | 既有各 owner 的 EXPLAIN 单次计划（G2 51、pin 2、Files 24）；本 owner 在 0007/0001 临时库完成 v4b 与 v4final 两次 63 查询×1000（37 Collab + 26 Files，均 complete、failures=0）：`../20261217-sql-p99/REPORT.md`、`METHOD.md`。v4final（后端 final、freeze 前临时库）：Collab 最大 P99 1.521ms；Files 非 GC ≤0.25ms；GC 类 C 22.553/16.932ms | COVERED-PROV（需最终窗口/独立验收复核） | 在线 SQL 全部满足 ≤5/10ms（provisional）；GC 类 C ≤50ms 由 lead 裁定并两次均满足；最终 revision/SQL/索引变化需重跑；结果不能代替真实 app/并发 SQL 等待证据，需最终窗口按计划补接口/锁观测与运行 exe 绑定。 |
| F3 | 真实故障/重启矩阵至少两轮：Identity/Collaboration/Files/Realtime/Router/Outbox/Redis/NATS/PostgreSQL/MinIO；观察窗口与恢复后状态 | 分散于 G2/Realtime/Files 自测；多数为单轮/单点或临时实例；cutover 明确跳过多项；`s4_*` 脚本未在 v3 后重跑；Windows/WSL Docker 曾两次非计划重启（容器 restart=no 全部退出） | MISSING | 最终 window 拟由 lead 协调执行可逆的 stop/start 轮次；必须包含契约/租约/游标/重放/GC/事件/队列恢复与 DB/对象/健康终态；不得碰其它项目容器/端口/卷；记录 Windows/WSL Docker 重启窗口风险。 |
| F4 | 组服务/资源/队列观测与降载恢复 | G2 `perf_sampler.sh`/`perf_db_snapshot.sql`；本 owner `lock_sampler.sh`/`lock_sampler_detail.sh`；S4/S7 资源采样 | PARTIAL | 需要最终性能/故障窗口统一采样 CPU/内存、PG 连接/活跃/锁等待/未授予锁、Outbox pending/failed、JetStream consumer、Redis/对象存储；验证压力停止后回落到基线；当前仅 G2 锁采样完成，S7 未跑。 |
| F5 | 安全/负向基线、2MiB 上限、旧版本/旧 token 拒绝、秘密扫描 | G2 8/8 故意失败；Realtime negative 3/3；Files 安全负向/上传类型/权限矩阵测试；各报告秘密扫描；本次 live baseline 无秘密；新验证日志待扫 | PARTIAL | 最终 revision 合并复核：`v4` 后旧 v3/v2 token reset、旧协议、2MiB、Favorites grant 撤销/旧 grant 30s、upload 取消/失败、renderer token/grant/URL、日志脱敏；最终证据秘密扫描与链接检查。 |
| F6 | 最终独立验收（新 Agent，未参与实现） | 无；本文件是验证 owner 的阶段审计，不是最终结论 | MISSING | 由 lead 安排未参与实现的新 Agent 按最终计划执行/复核并唯一签署 `passed/failed/blocked`；旧 S1–S6 UUID 证据不可复用；最终报告需列复用边界/waived/未测。 |
| F7 | 证据绑定/篡改与复用规则 | 各 owner 证据含 revision/哈希；本次 live baseline 绑定 HEAD+二进制；G2 clean 证据绑定当前 live 0006 与未提交工作树 | PARTIAL | 最终必须更新工作树指纹；本 owner 的 G2/SQL P99 结果明确标 provisional（0006/v3），v4 后重跑；不得用旧 revision 数字代替最终性能。 |

## G. 可复用、须重跑与需 lead 决策（交接摘要）

**现可作为输入复用（非最终结论）**

- 各 change 验收/设计/调研/计划文档与 owner 自测报告（各自 revision 绑定）。
- G2 真实 17 接口覆盖、负向基线与功能集成证据；G2/G2 Web 23/23 E2E 历史结果；pin 0005/API/测试；Files 30 tests/HTTP smoke/E2E；Realtime v3 cutover 的 18 项 fixture；Identity caller 23/23；no-FK/FK=0 schema 证据。
- 既有代表性 EXPLAIN 计划与种子 SQL（G2 51 条、Files 24 条、pin 2 条）。
- 本 owner 的 G2 干净窗口复现与锁采样（`../20261217-g2-p99/`）、live 基线（`../20261217-live-baseline/`）、采样/验证脚本。

**必须在最终 revision/环境重跑或补齐（不能直接复用为最终通过）**

1. 全部功能/安全/迁移/API/UI 关键子集：G2、pin、Files、Stickers（v4 后）与 P1/S2–S6 回归；最终 Electron 包（普通 ACL 临时路径、sandbox）。
2. 所有性能数字：G2/Pin/Files/Stickers HTTP JSON 1/5/10×≥1000；2MiB 最坏页 v4；G2 4 项 miss 的最终隔离窗口结论；100k Files 真实 MinIO 对象/字节传输；SQL 查询级 P99（最终 revision；v4/0007 的 provisional 结果已产出于 `../20261217-sql-p99/`）。
3. 所有故障/重启两轮矩阵与恢复后 DB/NATS/Redis/MinIO/健康观测；WSL/Docker 重启窗口测试。
4. 旧 ID 基线遗留的替代验证/waiver 与 S7 范围；独立验收结论与 OpenSpec tasks 标记。

**需 lead 决策（2026-12-17 已明确负载分类 A/B；以下为其余事项）**

1. G2 性能类 A/B 的最终证据补齐与解释：lead 已确定二类负载（A 独立房间/群 ≤50ms 适用；B 单热房间容量限制、不宣称满足核心目标）。验证侧已新增类 A 脚本 `../20261217-class-a-perf/scripts/class_a_perf.mjs` + wrapper（独立 direct 房间 send、独立群 invite、独立用户 rooms.list，每档 1000，**尚未执行**，需窗口运行）；B 类原样保留；是否要求产品优化另行决定。详见 `../20261217-g2-p99/REPORT.md` §5。
2. 最终隔离性能/故障窗口条件与时间表：v4 cutover 后、Web live 测试停止、其它重负载协调、是否允许停 Outbox/Router/各服务做对照与两轮故障。
3. 旧 UUID 库拒绝无法重演的处理方式（替代验证/waived）与 S7 是否必须在最终独立验收前单独执行。
4. ~~Files GC 候选查询目标~~ **已由 lead 决策（2026-12-17）**：GC 候选/未确认 reconcile 扫描属类 C 后台维护，独立 P99≤50ms；当前两次结果均在类 C 内，最终报告单列类 C，在线 SQL/API ≤5/10/50ms 门槛不变。最终窗口仍需复核并记录资源/锁影响。
5. 证据/计划中明确残留风险（旧 HTTP 客户端无版本 gate、EXIF/GPS、无收藏上限/限流、墓碑不自动清理、Files/Identity 配置轮换双密钥）的最终接受方式。

## H. 引用

- 最终计划：`../../../../wechat-im-parity-acceptance-plan.md`；G2：`../../../../g2-contacts-groups-acceptance-plan.md`；pin：`../../../../im-conversation-pin-acceptance-plan.md`；Files：`../../../../im-files-acceptance-plan.md`；Stickers：`../../../../im-stickers-acceptance-plan.md`；ID：`../../../../bigint-snowflake-ids-acceptance-plan.md`。
- live 基线：`../20261217-live-baseline/live-baseline.txt`；G2 性能诊断：`../20261217-g2-p99/REPORT.md`。
- 证据索引与复用/重跑矩阵另见 `../README.md` 与 `../runbooks/`。
