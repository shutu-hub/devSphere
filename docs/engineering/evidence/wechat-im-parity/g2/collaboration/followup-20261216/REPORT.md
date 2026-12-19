# G2 Collaboration Follow-up 验证与夹具清理（2026-12-17）

状态：进行中（离线部分已完成；真实 HTTP fixture/性能/s7_seed 等待 impl-web E2E 窗口后执行，结果将在本文件补充）。范围仅 G2 验证/夹具；不实现 pin/files/stickers；不改产品代码（除非另报 lead）；不提交/推送/归档。

## 1. 根测试夹具更新（离线完成）

### 1.1 `syncwave-rust/tests/fixture/collaboration_budget.mjs`

- G2 真实性：通过 `/v1/contacts/requests` + accept 建立 owner→baseMember 及 owner→10 个 target 的真实好友（target 现在登录以获得 accept token）；不再存在无好友前置的 direct/group/invite。
- 负向门禁探针：建房前直接创建 non-friend direct 必须 403 `friendship_required`；建群后 owner 邀请非好友 `outsider` 必须 403 `friendship_required`。
- 断言加强（保留全部原断言与数值）：group/direct 响应新增字段校验（`status=active`、owner/member role、`acl_version=1`、`profile_version=1`、`announcement=''`）；concurrent/终态校验继续要求 `member_count=2`、`last_seq=343`、9 个并发 tier 全部成功；终态新增成员列表顶层 `acl_version` 与详情一致、detail `status/profile_version/announcement` 校验；原每接口 ≥20、每档 100 次同键/唯一键/成员增删禁言保留。

### 1.2 `syncwave-rust/tests/fixture/collaboration_negative_baseline.test.mjs`

- 前置改为真实好友（owner 与 member 先经 contact API 成为好友再建群）。
- 保留原有 4 个故意失败基线（陈旧 epoch 禁言、同 client_msg_id 异内容、被禁言新键发送、已读倒退），**新增 4 个 G2 故意失败基线**：
  1. 非好友创建 direct 房间被错误接受（期望 vulnerable 201；真实应 403）
  2. 非好友被邀请进群（期望 201；真实应 403）
  3. 解除好友后 direct 新消息键仍被写入（期望 200；真实应 403）
  4. 被拉黑用户仍能发送好友申请（期望 200；真实应 403 `friend_request_unavailable`）
- 目标为 8/8 故意失败、exit 1；任何一项意外通过即 G2 安全回归失败。

### 1.3 `syncwave-rust/tests/fixture/s7_seed.mjs`

- 从房间计划推导 owner 与每个初始成员的无序好友对（唯一去重），通过真实 `/v1/contacts/requests` +（必要时）accept 建立全部好友；处理 `pending/accepted/already_friends` 结果；记录 `friendshipsRequested/Accepted/AutoAccepted/AlreadyFriends` 到 `state.operations`。
- 保留原有 200/400 用户、100/200 房间、10,000/20,000 消息、直聊 pair、active 成员、消息/room_seq/last_seq/room_events 与 Outbox（仅 `room.created`/`message.created`）等全部审计检查。
- 新增按 tier 的权威 SQL 好友计数检查：baseline 统计 tier 内两端点均为本 run baseline 用户的好友数 = 计划唯一对数；growth 统计任一 endpoint 为 growth 用户的好友数 = 计划唯一对数（baseline/growth 好友对按构造不相交）。
- 仍只通过真实 HTTP 创建用户/房间/消息/好友，SQL 仅只读审计；未使用 SQL 绕过门禁。

### 1.4 根 fixture 扫描

- 扫描 `syncwave-rust/tests/fixture` 下非 `realtime_*`/`sync_*` 文件：仅 `collaboration_budget`、`collaboration_negative_baseline`、`s7_seed`（及 `s7_seed` 引用的 `s7_common` helper）创建 Collaboration 房间/直聊；三者均已更新。`g2_friend.mjs` 已由 Realtime owner 按真实联系人 API 实现，未修改。`s4_outbox_faults.sh`/`s4_dlq_faults.sh` 仅直接注入既有 `message.created`/未知 event 源行做 Worker/DLQ 故障测试，不建房间、不依赖旧角色/事件语义，G2 下无需修改。其余 auth/health/k06/k12/graceful_exit/identity_session 等不创建房间。`realtime_*`/`sync_*` 与 `syncwave-web/tests` 未触碰。

## 2. SQL EXPLAIN 补齐（离线完成）

- 在 `g2_explain` 临时 schema 重新执行 0001–0004 + 代表性种子（50k 用户 ID、20k rooms、300k 成员、251k friendships、100k remarks、100k+ requests、100k+ blocks、1M messages；补充 20,000 条 room_pairs 代表性数据），额外执行 **S31–S50 共 20 条** `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，完成后 `DROP SCHEMA CASCADE`。
- 结果：G5 最大 epoch（`room_members_pkey`）、G14 解散 active 成员升序 FOR UPDATE（`room_members_room_idx`）、G1 lock_room FOR UPDATE（`rooms_pkey`）、G2 room status、G7 acl 递增、G8 控制事件插入、G9 Outbox 插入、G13 成员视图（`room_members_active_pair`）、G21/G22 room_pairs（`room_pairs_pair_unique`/`room_pairs_pkey`，在 20k 行下为 Index Scan）、R1 snapshot FOR SHARE（`rooms_pkey`）、C8–C11/C14 联系人请求/备注/删除（PK）、room exists/acl/last_change、friend_request new insert 均为预期索引计划；无大表 Seq Scan、无无界排序。
- 证据：`../logs/explain-gap-raw.txt`、`../logs/explain-gap-summary.{json,md}`、`../scripts/explain_queries_gap.sql`；清单已更新 `../SQL-INVENTORY.md`（共 51 条 EXPLAIN）。

## 3. G2 覆盖与性能脚本（离线完成，待真实运行）

- `../scripts/g2_coverage.mjs`：17 个 G2 写接口/场景各 ≥20 次真实 HTTP 调用，覆盖正常、输入拒绝、权限、冲突、重复、not found 与 direct 非法操作；`G2_COVERAGE_MIN_ATTEMPTS` 可调；任何不匹配/低于 20 次则 exit 1。
- `../scripts/g2_perf.mjs`：16 个核心场景 × 并发档 1/5/10 × 每档 1000 次真实 HTTP 调用；记录 attempts/valid/failures、状态码与错误码分母、P50/P95/P99、max、吞吐、耗时；硬门槛 P99<100ms 与核心目标 P99≤50ms 同时报告并作为失败条件（`G2_PERF_ENFORCE=0` 仅用于小样本 dry-run）。
- `../scripts/perf_sampler.sh` + `../scripts/perf_db_snapshot.sql` + `followup-20261216/scripts/summarize_perf.py`：采样 PG 连接/active/lock waiters/未授予锁、容器 CPU/内存峰值，以及 DB 前后 `pg_stat_database`/`pg_stat_user_tables`/连接与设置快照。

## 4. 真实运行结果（2026-12-17，impl-web ALL CLEAR 后）

所有命令在 Windows Node 对项目真实 `17001/17002` 服务执行；日志位于 `logs/`。执行期间未重启/停止任何服务。

### 4.1 负向安全基线（故意失败）

- 命令（cwd `syncwave-rust`）：`node --test tests/fixture/collaboration_negative_baseline.test.mjs`
- 退出码：**1（预期）**；结果 `tests 8 / pass 0 / fail 8`（`logs/negative-baseline.log`）。8 项全部按“VULNERABLE”断言失败：陈旧 epoch 禁言、同 key 异内容、被禁言新键、已读倒退、非好友建直接房间、非好友被邀请、解除好友后 direct 新键、被拉黑用户发好友申请。无一项意外通过。

### 4.2 G2 coverage（真实 HTTP，17 个 G2 写接口/场景各 ≥20 次）

- 命令：`node docs/engineering/evidence/wechat-im-parity/g2/collaboration/scripts/g2_coverage.mjs`
- 退出码：**0**；`failures=[]`；日志 `logs/g2-coverage.json`。各 endpoint 尝试次数（全部通过）：

| Endpoint | attempts |
| --- | --- |
| POST /v1/contacts/requests | 180 |
| POST /v1/contacts/requests/{id}/accept | 80 |
| POST /v1/contacts/requests/{id}/reject | 100 |
| POST /v1/contacts/requests/{id}/cancel | 80 |
| PATCH /v1/contacts/{user_id} | 100 |
| DELETE /v1/contacts/{user_id} | 40 |
| PUT /v1/contacts/blocks/{user_id} | 60 |
| DELETE /v1/contacts/blocks/{user_id} | 40 |
| POST /v1/rooms | 160 |
| POST /v1/rooms/{room_id}/members | 140 |
| DELETE /v1/rooms/{room_id}/members/{user_id} | 120 |
| PATCH /v1/rooms/{room_id}/members/{user_id} | 120 |
| PATCH /v1/rooms/{room_id}/members/{user_id}/role | 140 |
| PATCH /v1/rooms/{room_id} | 120 |
| PUT /v1/rooms/{room_id}/mute-all | 100 |
| POST /v1/rooms/{room_id}/owner-transfer | 140 |
| DELETE /v1/rooms/{room_id} | 100 |

覆盖正常、输入拒绝、权限、冲突、重复、not found、direct 非法操作等路径。

### 4.3 collaboration_budget（更新后的根夹具）

- 命令（cwd `syncwave-rust`）：`node --env-file=collaboration.local.env tests/fixture/collaboration_budget.mjs`
- 退出码：**0**；`logs/collaboration-budget.log`。13 个 endpoint 每项 attempts ≥20、rejected=0；1/5/10 并发档全部 `ok=true`；终态 `member_count=2`、`active_members_visible=2`、`members_acl_version=963 == detail.acl_version`、`last_seq=343=expected_last_seq`、`status=active`、`profile_version=1`、`announcement=''`。好友门禁探针（非好友 direct、非好友邀请）均返回 403 `friendship_required`。

### 4.4 G2 核心性能采样（原始完整运行，保留失败）

- 命令：`node --env-file=syncwave-rust/collaboration.local.env docs/engineering/evidence/wechat-im-parity/g2/collaboration/scripts/g2_perf.mjs`（该次运行**未启用** outbox drain；当前脚本默认已加 drain，可用 `G2_PERF_DRAIN=0` 复现原始模式）。
- 退出码：**1**（因核心目标 P99 >50ms）；`logs/g2-perf.json`、`logs/g2-perf-summary.md`、`logs/g2-perf.stderr.log`。
- 总量：16 场景 × 1/5/10 × 1000 = **48,000 次尝试，48,000 有效，0 失败**（状态码全部 200/201/204）；硬门槛 P99<100ms 在本次运行全部满足；**核心目标 P99≤50ms 未全部满足，4 项失败**：

| 失败场景 | 并发 | P99（ms） | 门槛 |
| --- | --- | --- | --- |
| messages.send.direct_friend_gate | 5 | 66.325 | 50 |
| rooms.members.invite_friend | 5 | 51.58 | 50 |
| rooms.members.invite_friend | 10 | 71.273 | 50 |
| rooms.list | 10 | 74.586 | 50 |

完整逐场景/档位原始表：

```text
Scenario                         Workers Attempts Valid Failures P50    P95    P99     Max     Throughput Elapsed
contacts.request.send            1       1000     1000  0        5.595  7.738  9.412   21.681  172.9      5.783
contacts.request.send            5       1000     1000  0        7.136  8.668  11.238  20.166  682.9      1.464
contacts.request.send            10      1000     1000  0        15.596 19.217 20.334  25.168  624.7      1.601
contacts.request.accept_replay   1       1000     1000  0        3.92   5.343  6.158   12.109  246.8      4.052
contacts.request.accept_replay   5       1000     1000  0        4.586  5.628  7.512   14.241  1053.2     0.949
contacts.request.accept_replay   10      1000     1000  0        9.738  12.436 14.049  17.968  995.8      1.004
contacts.remark.set              1       1000     1000  0        3.932  5.372  6.336   15.02   246.2      4.062
contacts.remark.set              5       1000     1000  0        6.475  7.918  9.375   12.765  753.9      1.326
contacts.remark.set              10      1000     1000  0        13.524 15.69  17.2    19.033  729.7      1.37
contacts.block.put               1       1000     1000  0        3.851  4.929  5.66    7.932   255.1      3.921
contacts.block.put               5       1000     1000  0        5.941  7.944  10.774  14.153  815.6      1.226
contacts.block.put               10      1000     1000  0        11.234 14.641 16.339  17.198  861.1      1.161
contacts.block.delete            1       1000     1000  0        2.331  3.44   4.226   39.082  401.2      2.492
contacts.block.delete            5       1000     1000  0        2.64   3.364  3.85    5.118   1845.7     0.542
contacts.block.delete            10      1000     1000  0        4.775  6.72   9.435   13.033  1995.6     0.501
rooms.create.group               1       1000     1000  0        7.409  10.283 13.54   28.121  131.2      7.622
rooms.create.group               5       1000     1000  0        9.427  14.047 18.772  57.215  498.1      2.008
rooms.create.group               10      1000     1000  0        17.33  34.916 47.043  70.278  504.2      1.983
messages.send.direct_friend_gate 1       1000     1000  0        6.817  9.015  11.06   18.164  142.1      7.035
messages.send.direct_friend_gate 5       1000     1000  0        11.146 43.168 66.325  121.337 297.6      3.36
messages.send.direct_friend_gate 10      1000     1000  0        31.228 38.834 41.697  43.519  317.3      3.151
rooms.members.invite_friend      1       1000     1000  0        7.486  10.063 12.126  32.968  74.6       13.401
rooms.members.invite_friend      5       1000     1000  0        18.555 38.304 51.58   69.095  144.6      6.916
rooms.members.invite_friend      10      1000     1000  0        38.243 62.622 71.273  105.189 123.5      8.1
rooms.profile.noop               1       1000     1000  0        4.739  6.507  7.322   9.307   207.3      4.824
rooms.profile.noop               5       1000     1000  0        11.087 13.668 15.931  20.335  446        2.242
rooms.profile.noop               10      1000     1000  0        22.497 27.18  29.255  31.41   437.9      2.284
rooms.role.noop                  1       1000     1000  0        4.788  6.606  7.588   33.863  201.8      4.955
rooms.role.noop                  5       1000     1000  0        11.145 15.188 17.057  18.47   433        2.31
rooms.role.noop                  10      1000     1000  0        22.568 30.481 32.62   34.958  429.3      2.329
rooms.mute_member.noop           1       1000     1000  0        5.265  7.275  8.717   25.575  185.6      5.388
rooms.mute_member.noop           5       1000     1000  0        13.408 17.981 21.284  50.003  361.5      2.766
rooms.mute_member.noop           10      1000     1000  0        23.255 35.065 37.643  43.332  404.8      2.47
rooms.mute_all.noop               1       1000     1000  0        5.228  11.64  19.952  41.014  153.7      6.507
rooms.mute_all.noop               5       1000     1000  0        11.623 16.568 20.354  27.026  411.5      2.43
rooms.mute_all.noop               10      1000     1000  0        20.006 31.913 40.483  45.912  452.6      2.21
rooms.list                       1       1000     1000  0        5.899  6.946  7.459   9.939   169        5.917
rooms.list                       5       1000     1000  0        10.864 13.746 17.122  20.378  445.2      2.246
rooms.list                       10      1000     1000  0        24.571 41.491 74.586  107.587 367.4      2.722
rooms.members.list               1       1000     1000  0        3.391  4.705  5.585   7.439   286        3.497
rooms.members.list               5       1000     1000  0        3.865  4.985  5.542   6.367   1266.8     0.789
rooms.members.list               10      1000     1000  0        5.412  8.06   9.334   13.304  1780.3     0.562
internal.membership_snapshot     1       1000     1000  0        2.217  3.769  4.281   25.308  414.6      2.412
internal.membership_snapshot     5       1000     1000  0        2.428  4.252  23.651  26.058  1470.4     0.68
internal.membership_snapshot     10      1000     1000  0        4.867  6.507  8.909   11.623  1969.6     0.508
internal.sync.v3                 1       1000     1000  0        9.412  13.208 15.482  19.985  102        9.806
internal.sync.v3                 5       1000     1000  0        15.599 19.564 21.563  23.699  313.6      3.189
internal.sync.v3                 10      1000     1000  0        33.929 40.502 44.528  47.317  290.7      3.44
```

- 采样器资源（`logs/perf-sampler.log` / `perf-sampler-summary.txt`，351 个样本）：PG 连接峰值 9、active 峰值 7、lock waiters 峰值 5、未授予锁峰值 4；容器 CPU 峰值：postgres 242.86%、collaboration 229.11%、identity 99.57%；内存峰值：postgres 106.2MiB、collaboration 17.7MiB、identity 72.5MiB。DB 前后快照：`logs/perf-db-before.txt`、`logs/perf-db-after.txt`。
- 该结果**不得表述为 G2 性能通过**：4 项核心目标未达标，留待最终集成性能重跑/修复复验。

### 4.5 性能诊断与隔离重复（保留原始失败）

诊断脚本：`scripts/diag_http.mjs`、`scripts/diag_send.mjs`、`scripts/diag_invite.mjs`（均在本 followup 目录），日志 `logs/diag-*`。

1. **Node/HTTP 客户端基线**（`logs/diag-http.json`，无 auth/DB 的 `/health/live`）：10 并发下 collaboration p99 **3.837ms**、identity p99 **2.714ms**；说明 Node 客户端/loopback/HTTP 层不是 50–250ms 延迟来源。
2. **单聊好友门禁发送的隔离重复**（仅该场景、每档 1000、drain outbox；`G2_PERF_ONLY=messages.send.direct_friend_gate`）：
   - 第一次（`logs/diag2-messages.json`）：5 档 p99 **60.043ms**、10 档 p99 **54.661ms**（仍 >50；1 档 8.588ms）。
   - 第二次（`logs/diag3-msg5.json` / `diag3-msg10.json`）：5 档 p99 **62.722ms**、10 档 p99 **102.563ms**。
   - 在仍有 s7_seed outbox 积压时的一次诊断（`logs/diag-messages.json`，非干净窗口）：5 档 p99 116.26ms、10 档 152.393ms，说明 outbox/drain 与主机负载显著放大尾部。
   - 7 次隔离测量的 p99 范围约 54.7–152.4ms（含噪声窗口），未稳定满足 ≤50ms；10 档在部分窗口还越过硬门槛 100ms。该路径在同一个 direct room 上由 `rooms FOR UPDATE` 串行化，事务内还有现有发送 SQL + 新增 `room_pairs`/`friendships` 点查（EXPLAIN 均 <1ms），并叠加外部 Identity session verify 与 outbox worker 处理本场景产生的 1000 条事件。**判断：不是单条 SQL 计划问题；是单房间行锁串行 + 本场景写放大/outbox worker 并发 + 共享主机负载的可复现尾部放大。未做产品代码改动。**
3. **邀请同一房间 vs 每 worker 独立房间**（`logs/diag-invite.json`，1000/档，drain）：
   - 同房间 invite+remove：1/5/10 档 p99 = **14.913 / 39.369 / 86.859ms**（10 档 >50）；另有隔离重复 10 档 p99 56.8ms（`logs/diag3-invite10.json`）与 173.547ms（`logs/diag2-invite.json`，干净窗口下仍出现大幅噪声）。
   - 每 worker 独立房间：1/5/10 档 p99 = **13.793 / 17.684 / 24.735ms**，全部达标；5/10 档吞吐 399.7/566.3 rps。
   - 说明：同房间 10 并发邀请（每轮还包含一次未计入但真实占用房间锁的 remove）由单房间 `FOR UPDATE` 队列串行化；独立房间可满足目标。**原始场景的 `rooms.members.invite_friend` 是 hot-room 场景，故保留为目标未达标；未弱化场景也不下探门槛。**
4. **rooms.list 与 SQL 计划**：
   - 对 3002 个活跃房间的 owner 直接 EXPLAIN `ROOM_SUMMARY_SELECT`（LIMIT 51）：实际执行 **0.778ms**，`rooms_activity_idx` + `room_members_active_pair` + `messages_room_seq_unique`，无 Seq Scan/无无界排序；见本节命令记录（该 owner 为主机内 `room_members` 最高行用户，只读查询）。
   - 干净窗口过滤运行 `rooms.create.group,rooms.list`（`logs/diag3-list.json`）：`rooms.list` 1/5/10 档 p99 = **8.088 / 13.983 / 23.272ms**，全部达标；`rooms.create.group` 10 档 p99 = **51.71ms**（边界，略超 50ms；1/5 档 8.33/19.94ms）。原始完整运行的 `rooms.list@10=74.586ms` 出现在连续 16 场景未 drain、前序 group create/invite 生成大量 outbox 积压的窗口，判断为 outbox backlog/共享主机噪声，非查询计划或索引问题。
5. **发送路径对照**（`logs/diag-send.json`，外部/内部、direct/group、1/5/10，drain）：Identity `sessions/verify` 单独 10 并发 p50 6.819ms、p99 26.842ms；内部发送（无外部 auth）与外部发送同样出现高方差（如 direct.internal@10 p99 95.043ms、group.internal@10 p99 41.297ms、group.external@10 p99 105.824ms）；该次诊断期间宿主同时存在其他项目/代理的 Node/E2E 负载（观察到 `calendar-load.cjs` 等其他项目进程与 WSL load average 2.5–4.7，且 DSH/其他会话进程活跃），compose 容器 CPU 峰值见 sampler。**结论：尾部波动主要由共享主机负载、outbox worker 与同房间锁队列共同造成；现有证据不足以把单条 G2 SQL/索引定为瓶颈，也不能宣称性能达标。**
6. **原始 4 项目标失败均保留**，并按 lead 指示留待最终集成性能（干净窗口、独立复验）处理；本轮未修改任何产品 SQL/索引/连接池/事务代码，未下调门槛，未把失败改为通过。

### 4.6 s7_seed（真实好友链 + 权威检查）

- 命令（cwd `syncwave-rust`，`S7_ATTEMPT=20261217-g2-followup`）：
  - `node tests/fixture/s7_seed.mjs --run g2follow1 --tier baseline` → exit **0**；写入 users=200/rooms=100/messages=10000；检查 214 项全部通过（`logs/s7-seed-baseline.log`）。
  - `node tests/fixture/s7_seed.mjs --run g2follow1 --tier growth --from-baseline` → exit **0**；写入 users=400/rooms=200/messages=20000；检查 426 项全部通过（`logs/s7-seed-growth.log`）。
- 证据目录：`docs/engineering/evidence/p1/S7/20261217-g2-followup/seed/g2follow1/{baseline,growth}/`（`seed.json`、`seed-summary.json`、`seed-config.json`、`seed-db-check.txt`），未污染/覆盖既有 `20261216-s1` 证据。原始日志中可见真实好友统计与 214/426 checks；`friendships baseline/growth` 权威 DB 计数检查通过。

### 4.7 证据文件索引（followup）

- 根夹具更新：`syncwave-rust/tests/fixture/collaboration_budget.mjs`、`collaboration_negative_baseline.test.mjs`、`s7_seed.mjs`
- 脚本：`../scripts/g2_coverage.mjs`、`../scripts/g2_perf.mjs`、`../scripts/perf_sampler.sh`、`../scripts/perf_db_snapshot.sql`、`../scripts/explain_queries_gap.sql`；`scripts/{diag_http.mjs,diag_send.mjs,diag_invite.mjs,summarize_perf.py}`
- 日志：`logs/negative-baseline.log`、`logs/g2-coverage.json`、`logs/collaboration-budget.log`、`logs/g2-perf.json`、`logs/g2-perf-summary.md`、`logs/g2-perf.stderr.log`、`logs/g2-perf-dryrun.log`、`logs/perf-sampler.log`、`logs/perf-sampler-summary.txt`、`logs/perf-db-before.txt`、`logs/perf-db-after.txt`、`logs/s7-seed-baseline.log`、`logs/s7-seed-growth.log`、`logs/diag-*`

## 5. 环境说明与未完成项

- 2026-12-17 空闲后项目全部容器 Exited；已仅对项目自有 `syncwave-s1-*` 执行 `docker start` 恢复 9 个容器；重启后 `_sqlx_migrations` 仍为 1–4、FK=0、12 业务表；Identity 17001 / Collaboration 17002 / Realtime 17003 / Gateway B 17004 ready 200。后续真实测试期间未重启/停止服务；impl-web E2E 自身执行的 stop/start 未由我触碰。测试结束时各服务健康（见最终报告/health记录）。
- **G2 性能未全部达标**：4 项核心目标（messages.send@5、invite hot-room@5/@10、rooms.list@10）在原始 48k 样本中 >50ms；后续隔离显示单房间锁/outbox/共享主机噪声为主要因素，distinct-group invite 与干净窗口 rooms.list 达标，但单聊门禁发送与 hot-room invite 仍不稳定超标。未做产品代码修复，按 lead 决定留待最终集成性能复验；不得将本轮写成全部通过。
- 未提交/推送/归档；未改 OpenSpec/tasks/AGENTS/其他 docs；未改 Web 测试、realtime_*/sync_* 夹具；未开始 pin/files/stickers（lead 后续另派 pin）。
