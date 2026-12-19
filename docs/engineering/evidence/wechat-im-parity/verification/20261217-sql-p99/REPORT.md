# SQL 查询级 P99 临时库证据（v4/0007 后 provisional）

日期：2026-12-17（UTC）；owner：`verify-performance`；状态：**Verification 方法/阶段证据；非最终独立验收，不签发 passed/failed/blocked**。

被测 schema：Collaboration **0007**（live v4 cutover 已应用；`reference/schema-collaboration-0007.sql`，以及 lead 宣布后端 final 后的最终窗口 dump `reference/schema-collaboration-0007-final-window.sql`；二者按去除 `\restrict`/CR 后内容相同）与 Files **0001**（`reference/schema-files-0001.sql` 与 `schema-files-0001-final-window.sql` 同理内容相同）。live services 未参与本测量（未发 HTTP/WS 压测，未改 live DB/配置、未重启容器）。**本文件包含三次临时库运行**：`20261217-v4b`（08:31Z 左右，provisional）、`20261217-v4final`（后端 final 后）与 post-freeze `20261217-freeze`（lead 最终 binaries/容器冻结后；结果 `results/*-p99-20261217-freeze.*`，并复制到 `../20261217-final-window/logs/`）。三次各 63,000/63,000 样本 exact、failures=[]，临时库均已 DROP。freeze 结果：Collab 37 查询最大 P99 **2.018ms**（rooms.list.heavy_owner）；Files 非 GC 最大 P99 **0.406ms**（select_unconfirmed）；类 C GC `gc_ready_unbound` **20.916ms** / `gc_ready_released` **8.795ms**（≤50ms）；日志开销探针 P50 +0.016ms / P99 +0.079ms。HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交工作树；freeze 后运行 exe hash 见 `../20261217-final-window/live-baseline-final.txt`）。

**lead 2026-12-17 裁定**：Files GC 候选（`gc_ready_unbound`/`gc_ready_released`）与 unconfirmed reconcile 扫描属于**类 C（后台维护）**，使用独立 P99 ≤50ms 预算，不适用在线 SQL/API 的 ≤5/10ms 门槛；该裁定记录于最终验收计划/phase-1 decisions。按此，两次运行 GC 候选 P99（v4final：16.932ms / 22.553ms；v4b：37.974ms / 21.340ms）均在类 C ≤50ms 内；在线 SQL 门槛未放宽，最终报告须把类 C 单列。该结论仍需最终窗口/独立验收复核，不替代 pass/fail 结论。

方法与限制：`METHOD.md`。脚本/目录：`scripts/run_sql_p99.py`、`scripts/queries_collaboration.json`（37 查询）、`scripts/queries_files.json`（26 查询）、`scripts/seed_*.sql`。每查询 1000 次，共 63,000 语句样本；**complete=true，failures=[]，observed==expected**；psql exit 0；日志见 `logs/`，结果见 `results/collaboration-p99-20261217-v4b.{json,md}`、`results/files-p99-20261217-v4b.{json,md}`。

种子实际行数：

- Collaboration：messages 1,000,000；rooms 23,001（20k base + 3k 热 owner + 500 成员群）；room_members 303,500；friendships 251,000；contact_remarks 100,000；friend_requests 100,120；user_blocks 100,100；room_pairs 20,000；user_sticker_favorites 75,001（含活跃/墓碑/热冷用户）。outbox_events 0（写查询回滚不持久化）。
- Files：files 100,000；file_references 195,000（150k confirmed message + 10k room_avatar + 5k sticker_favorite + 30k 未确认）。

## 1. Collaboration（0007）结果（server-side statement duration，ms）

| Query | Kind | n | P50 | P95 | P99 | Max |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| collab.sync.contacts.page | read | 1000 | 0.307 | 0.358 | 0.405 | 3.534 |
| collab.sync.contacts.page_cursor | read | 1000 | 0.396 | 0.470 | 0.741 | 1.499 |
| collab.sync.friend_requests.page | read | 1000 | 0.457 | 0.525 | 0.637 | 2.463 |
| collab.sync.blocks.page | read | 1000 | 0.125 | 0.154 | 0.199 | 6.152 |
| collab.rooms.list.heavy_owner | read | 1000 | 0.774 | 1.046 | 1.739 | 10.205 |
| collab.rooms.detail | read | 1000 | 0.354 | 0.432 | 0.717 | 0.898 |
| collab.members.list.500_group | read | 1000 | 0.174 | 0.255 | 0.336 | 0.459 |
| collab.members.snapshot.members_500 | read | 1000 | 0.340 | 0.419 | 0.633 | 0.774 |
| collab.members.snapshot.room_for_share | write_rollback | 1000 | 0.088 | 0.116 | 0.160 | 0.208 |
| collab.send.lock_room_for_update | write_rollback | 1000 | 0.106 | 0.138 | 0.178 | 0.248 |
| collab.send.active_member | read | 1000 | 0.113 | 0.143 | 0.212 | 0.737 |
| collab.send.friendship_exists | read | 1000 | 0.108 | 0.144 | 0.194 | 0.377 |
| collab.send.block_exists_either_direction | read | 1000 | 0.151 | 0.241 | 0.281 | 0.420 |
| collab.send.room_pairs_by_room | read | 1000 | 0.079 | 0.117 | 0.156 | 0.621 |
| collab.send.rooms_seq_update | write_rollback | 1000 | 0.177 | 0.212 | 0.263 | 0.981 |
| collab.send.message_insert | write_rollback | 1000 | 0.132 | 0.177 | 0.236 | 5.134 |
| collab.send.room_event_insert | write_rollback | 1000 | 0.049 | 0.079 | 0.121 | 0.945 |
| collab.send.last_read_update | write_rollback | 1000 | 0.166 | 0.230 | 0.267 | 4.201 |
| collab.send.outbox_message_insert | write_rollback | 1000 | 0.160 | 0.292 | 0.349 | 0.643 |
| collab.invite.max_epoch | read | 1000 | 0.186 | 0.327 | 0.364 | 0.899 |
| collab.invite.member_insert | write_rollback | 1000 | 0.149 | 0.224 | 0.263 | 0.471 |
| collab.invite.rooms_acl_bump | write_rollback | 1000 | 0.230 | 0.385 | 0.485 | 1.020 |
| collab.contacts.pending_pair_for_update | write_rollback | 1000 | 0.143 | 0.223 | 0.259 | 0.472 |
| collab.contacts.remark_upsert | write_rollback | 1000 | 0.124 | 0.165 | 0.205 | 0.545 |
| collab.contacts.block_insert | write_rollback | 1000 | 0.093 | 0.141 | 0.169 | 0.380 |
| collab.contacts.friend_request_insert | write_rollback | 1000 | 0.161 | 0.264 | 0.306 | 0.904 |
| collab.pin.update | write_rollback | 1000 | 0.314 | 0.519 | 0.632 | 1.278 |
| collab.grants.message_facts | read | 1000 | 0.782 | 1.533 | 1.790 | 2.557 |
| collab.grants.room_avatar_facts | read | 1000 | 0.538 | 1.026 | 1.533 | 6.103 |
| collab.stickers.favorite_point_read | read | 1000 | 0.127 | 0.189 | 0.238 | 0.964 |
| collab.stickers.favorite_active_exists | read | 1000 | 0.136 | 0.204 | 0.244 | 0.366 |
| collab.stickers.favorite_upsert_higher_version | write_rollback | 1000 | 0.184 | 0.282 | 0.329 | 0.520 |
| collab.stickers.favorite_remove_update | write_rollback | 1000 | 0.181 | 0.228 | 0.262 | 0.476 |
| collab.stickers.favorite_verify_batch | read | 1000 | 0.372 | 0.533 | 0.653 | 1.349 |
| collab.stickers.sync.page_hot | read | 1000 | 0.163 | 0.206 | 0.239 | 0.273 |
| collab.stickers.grant_active_filter | read | 1000 | 0.182 | 0.221 | 0.248 | 0.368 |
| collab.stickers.source_message_visible | read | 1000 | 0.473 | 0.699 | 0.875 | 1.466 |

## 2. Files（0001）结果（server-side statement duration，ms）

| Query | Kind | n | P50 | P95 | P99 | Max |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| files.gc_ready_unbound | read | 1000 | **16.366** | **27.648** | **37.974** | 71.995 |
| files.gc_ready_released | read | 1000 | **10.401** | **17.824** | **21.340** | 49.777 |
| files.gc_uploading | read | 1000 | 0.243 | 0.367 | 0.467 | 1.644 |
| files.gc_deleting | read | 1000 | 0.156 | 0.202 | 0.250 | 0.371 |
| files.gc_lock_row | write_rollback | 1000 | 0.096 | 0.135 | 0.159 | 0.179 |
| files.gc_reference_exists | write_rollback | 1000 | 0.097 | 0.127 | 0.167 | 0.231 |
| files.gc_mark_deleting | write_rollback | 1000 | 0.163 | 0.223 | 0.307 | 0.427 |
| files.gc_delete_row | write_rollback | 1000 | 0.091 | 0.117 | 0.146 | 0.201 |
| files.point_read | read | 1000 | 0.119 | 0.159 | 0.192 | 1.556 |
| files.batch_read_10 | read | 1000 | 0.146 | 0.196 | 0.246 | 1.711 |
| files.file_state | read | 1000 | 0.116 | 0.169 | 0.216 | 0.799 |
| files.insert_uploading | write_rollback | 1000 | 0.181 | 0.271 | 0.339 | 0.786 |
| files.finalize_upload | write_rollback | 1000 | 0.250 | 0.342 | 0.435 | 0.691 |
| files.mark_upload_failed | write_rollback | 1000 | 0.231 | 0.305 | 0.345 | 0.732 |
| files.lock_file | write_rollback | 1000 | 0.144 | 0.193 | 0.231 | 0.632 |
| files.lock_reference | write_rollback | 1000 | 0.137 | 0.181 | 0.214 | 0.934 |
| files.insert_reference | write_rollback | 1000 | 0.148 | 0.210 | 0.257 | 0.980 |
| files.reset_reference_reservation | write_rollback | 1000 | 0.220 | 0.283 | 0.321 | 0.385 |
| files.confirm_reference | write_rollback | 1000 | 0.217 | 0.280 | 0.359 | 0.632 |
| files.confirm_touch_file | write_rollback | 1000 | 0.213 | 0.275 | 0.355 | 0.526 |
| files.release_reference | write_rollback | 1000 | 0.157 | 0.209 | 0.264 | 0.351 |
| files.release_scope | write_rollback | 1000 | 0.277 | 0.379 | 0.444 | 0.898 |
| files.release_touch_files | write_rollback | 1000 | 0.249 | 0.341 | 0.394 | 0.511 |
| files.release_unconfirmed | write_rollback | 1000 | 0.167 | 0.221 | 0.258 | 0.360 |
| files.select_unconfirmed | read | 1000 | 0.260 | 0.325 | 0.379 | 2.596 |
| files.startup_metadata | read | 1000 | 0.109 | 0.137 | 0.182 | 1.705 |

## 3. 发现与判断（provisional，需最终窗口/独立复核）

1. **Collaboration 高价值运行时 SQL 在代表性种子下均远低于 SQL 目标**：37 条查询 P99 全部 ≤1.790ms（最大为 grants.message_facts 的 50 项批量点查，1.790ms；`rooms.list.heavy_owner` 1.739ms；发送路径各语句 ≤0.349ms；pin 0.632ms；500 成员快照/成员列表 ≤0.633ms；0007 收藏查询 ≤0.875ms）。无 SQL 执行层面接近 5ms/10ms 门槛的查询。**这与 G2 4 项核心 P99 miss 不由单条 SQL/索引计划主导的判断一致**（G2 4 miss 的更详细锁/队列分析见 `../20261217-g2-p99/REPORT.md`）。
2. **Files GC 候选查询（现已由 lead 定为类 C 后台维护，P99≤50ms）**：在 100k files/195k refs 种子上，v4final 运行 `gc_ready_unbound` P99 **16.932ms**、`gc_ready_released` **22.553ms**；v4b 运行 P99 37.974ms / 21.340ms（P50 16.366/10.401ms）；既有 owner 单次 EXPLAIN 19.465/13.865ms。若按在线“索引范围 ≤10ms”衡量会超目标，但 lead 已明确类 C 独立预算，两次结果均 ≤50ms；**不得隐去该数据/不得混入在线门槛**。最终报告单列类 C，并保留 GC/worker 与上传/reserve/聊天共享 PG 资源时的连接/锁/吞吐影响观测要求。本 owner 未改产品代码/索引。
3. **其余 Files 查询**（点查/批量、reserve/confirm/release/scope/unconfirmed、GC 其他分支、startup）P99 0.146–0.467ms，均为点查/索引范围；写语句为事务内回滚测得的语句执行时间，不含提交/WAL 持久化/后续膨胀（偏乐观），最终窗口可用真实高并发 Files 压测补足。
4. **会话级 statement 日志开销 A/B**：v4b 探针（n 含 setup SET：1001/1005）P50 0.121→0.142ms（+0.021ms）、P99 0.226→0.243ms（+0.017ms）；修正后 v4final 探针（n=1000/1000）P50 0.092→0.127ms（+0.035ms）、P99 0.160→0.190ms（+0.030ms）。日志计时对毫秒级 SQL 的增量相对阈值很小。主结果使用 server-side duration，不含客户端/网络开销。
5. **v4 后限定**：结果绑定 0007/0001 schema 与当前未提交工作树（含 0007 收藏查询与当前 Files 源码选型）。live v4 cutover 已完成但 Web/Files v4 E2E/smoke 仍由 lead 协调；最终 frozen revision 或任何 SQL/索引/迁移变化后必须重跑。结果文件包含 schema/seed/query catalog SHA-256 与 git HEAD。
6. **限制**：单会话、无并发/锁等待、psql simple protocol 字面量（非 SQLx prepared/bind/generic plan）；以 fixture_admin 在临时库运行；写查询回滚；详见 `METHOD.md`。本结果不能代替接口级 1/5/10 P99、真实 Files 100k MinIO 对象/字节传输或最终两轮故障验收。

## 4. 产物

- 方法：`METHOD.md`；脚本：`scripts/run_sql_p99.py`、`scripts/queries_*.json`、`scripts/seed_*.sql`；schema 参考：`reference/schema-collaboration-0007.sql`、`reference/schema-collaboration-0006.sql`（历史输入）、`reference/schema-files-0001.sql`。
- 结果（本 run）：`results/collaboration-p99-20261217-v4b.json|md`、`results/files-p99-20261217-v4b.json|md`。
- 最终窗口复跑（后端 final、freeze 前临时库）：`results/collaboration-p99-20261217-v4final.json|md`、`results/files-p99-20261217-v4final.json|md`；schema 使用 `reference/schema-collaboration-0007-final-window.sql`、`reference/schema-files-0001-final-window.sql`；原样日志在 `logs/` 对应 run id。v4final 全部查询结果见该 md；关键值：Collab 最大 P99 1.521ms（rooms.list.heavy_owner）、1.026ms（friend_requests）、0.945ms（contacts cursor）；Files 非 GC 查询 P99 ≤0.25ms，GC ready_unbound 16.932ms、ready_released 22.553ms（类 C 内）。
- 日志：`logs/generated-{collaboration,files}-20261217-v4b.sql.gz`（排除 setup 的可重放生成脚本，压缩存档）、`logs/psql-*-20261217-v4b.stderr.log`、`logs/pg-duration-log-*-20261217-v4b.log.gz`（带标记原始 PG 日志行）。
- 临时库：v4b `syncwave_verify_p99c_a62ceb2b`、`syncwave_verify_p99f_76a015bf`；v4final `syncwave_verify_p99c_1cbc8e9d`、`syncwave_verify_p99f_3ed1c75b`；均采集完成并 DROP（脚本输出确认；无残留）。
