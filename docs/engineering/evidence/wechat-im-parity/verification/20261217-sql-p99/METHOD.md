# 运行时 SQL 查询级 P99 证据方法（Verification）

日期：2026-12-17（UTC）；owner：`verify-performance`；状态：**方法说明 + v4 后临时库 provisional 证据，不是最终独立验收结论**。本目录用于回答最终验收计划 §3.6 / 各 change 验收计划中的“运行时 SQL 在代表性种子下的查询 P99”，与 HTTP 接口级 P99（类 A/类 B 负载）互补，不互相替代。

## 1. 目标与边界

- 目标：对 G2、pin、im-files 以及 v4 新增收藏/同步页的高价值运行时 SQL，在**代表性真实 PostgreSQL 种子**（5 万用户、2 万 base 房间 + 3000 热 owner 房间 + 1 个 500 成员群、30 万+ 成员、251k friendship、10 万备注、10 万+ 申请、10 万+ blocks、100 万消息、20k room_pairs、75k 收藏含墓碑；Files：100k files + 195k file_references）上采集**逐查询重复执行的 server-side 延迟分布**，报告样本数、失败/缺失分母、P50/P95/P99/Max。
- 预算分类（lead 2026-12-17）：在线 SQL 点查/唯一键/索引范围 ≤5ms、多表列表/同步页 ≤10ms 保持冻结；**类 C 后台维护查询**（Files GC 候选/未确认 reconcile 扫描）使用独立 P99 ≤50ms 预算，必须与在线 SQL 分列，不混用门槛。本报告/结果按此解释 GC 两分支。
- 范围：查询级（单语句、单会话、无并发）；不包含 SQLx 客户端/连接池等待、外部 Identity 调用、JSON 序列化、HTTP/WS、多请求房间锁队列。接口级 1/5/10 并发 ≥1000 样本与锁/连接观测见 `../20261217-g2-p99/REPORT.md` 与最终性能 runbook。
- 被测 schema 版本：Collaboration **0007**（v4，2026-12-17 cutover 后 live 应用；schema 来源 `reference/schema-collaboration-0007.sql`）与 Files **0001**（`reference/schema-files-0001.sql`）。当前 live DB 已 0007；Files 仍 0001。任何 SQL/索引/迁移变化后必须重跑并在结果中记录 revision/hash。
- 所有测量发生在**验证专用临时数据库**（名称 `syncwave_verify_p99c_*` / `syncwave_verify_p99f_*`）上；不读写 live 业务库内容、不改 live PG 配置、不重启/停止服务、不调用 live HTTP。临时库在采集完成后 DROP（`--keep` 可保留供审计）。本次 harness 运行期间 live Web/Electron E2E 仍由 lead 暂停/协调，未向 live 服务发压测请求。

## 2. 候选方案对比（为何采用会话级 statement duration 日志）

| 方案 | 能拿到 P99 吗 | 开销 | 应用到 live app 的可行性 | 结论 |
| --- | --- | --- | --- | --- |
| **会话级 `SET log_min_duration_statement=0` + 解析 PG 日志**（本 harness） | 能：每条语句一条 `duration: X ms statement: ...`，按标记/语句分组计算任意分位 | 每条语句一次计时+日志写入；本次做了 A/B 量化（见 §5） | 仅对执行测量语句的会话生效；不需要改 live 配置/重启。要抓 live app 需 session/role 级设置+新连接，未做 | **采用**：无侵入、可精确分组、可覆盖读写语句（写用 BEGIN…ROLLBACK） |
| `auto_explain`（`LOAD 'auto_explain'`，`session_preload_libraries`） | 采样率<1 时不足以估计 P99；`sample_rate=1`+analyze 可但开销大 | 每语句额外 EXPLAIN 计划构造/计时/日志，开销显著高于 statement duration | 仅会话级加载；对所有 app 连接需 role/db 级 `session_preload_libraries` 并回收连接（或重启），当前不允许；live app 参数值可能落日志（需 `log_parameter_max_length=0`） | 作为**计划捕获/final window 可选**；本 harness 已用 owner EXPLAIN 计划 + 本方法 P99，不重复 |
| 全局 `log_min_duration_statement=0` / `ALTER SYSTEM` + reload | 能，直接抓真实 app 查询含锁等待 | 全实例所有 DB 日志写入量大；需要可逆配置变更与窗口；参数值需禁用/脱敏 | 需 lead 批准窗口，PG 日志包含其它项目 DB 噪音且不能触碰其它项目 | 不用于本 provisional；可作为最终窗口对“真实 app SQL+锁等待”补证的选项，需 lead 明确批准后执行并恢复配置 |
| `pg_stat_statements` / `pg_stat_monitor` | pg_stat_statements 只有 mean/min/max（无 P99）；本实例未预加载且 pg_stat_monitor 未安装 | 需 `shared_preload_libraries` + 重启（本实例 shared_preload_libraries 为空） | 当前禁止重启 | **排除**（无法给 P99、需重启） |
| SQLx `tracing` spans / 应用层计时 | 需要开启/新增 tracing 或日志字段；只有已记录 span 的 SQL 可分组 | 运行时日志/追踪开销，量级更大；含敏感参数风险 | 需改产品配置/构建/重启；本轮不得改产品代码/重启 live | **排除**（不符合“不改产品代码、当前不重启”）；最终隔离实例可另行评估 |
| 重复 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` | 可得到每次 server execution+planning；但计划器 instrumentation、每次计划开销、写语句需 rollback | 计划/执行 instrumentation 开销，尤其对 <1ms 点查不成比例；不能反映真实 prepared statement 计划缓存 | owner 已用于单次计划证据；可对单条语句重复但不适合作为 P99 主方法 | 作为**计划/索引形状证据**输入（G2 51 条、Files 24 条、pin 2 条），P99 另用本方法 |

## 3. Harness 实现

- 脚本：`scripts/run_sql_p99.py`；查询目录：`scripts/queries_collaboration.json`（37 条）、`scripts/queries_files.json`（26 条）；种子：`scripts/seed_collaboration.sql`、`scripts/seed_files.sql`；schema 参考：`reference/schema-collaboration-0007.sql`、`reference/schema-files-0001.sql`。
- 执行流程（单命令，WSL Ubuntu-22.04，Python 3.10）：
  1. `CREATE DATABASE syncwave_verify_p99{c,f}_<hex>`；用 `pg_dump --schema-only --no-owner --no-privileges` 的 schema dump 恢复；灌入种子并 `ANALYZE`；记录每表行数。
  2. 生成单会话 psql 输入：会话内 `SET log_min_duration_statement = 0`、`SET log_parameter_max_length = 0`、`SET application_name='verify_sql_p99'`；对每个查询生成 N 条语句，每条前加唯一注释 `/*vsqlp99:<run>:<query>:<iteration>*/`。读语句直接执行；写语句包在 `BEGIN; <statement>; ROLLBACK;` 中（如 UPDATE 返回值/约束要求，仍逐条回滚）。
  3. 通过 `docker exec -i ... psql -X -q -v ON_ERROR_STOP=1 -f -` 执行；任何错误使 psql 非零退出并保留 `logs/psql-*.stderr.log`。
  4. 采集 `docker logs --since <start>` 中带本次 run 标记的 `duration: X ms (statement|execute ...)` 行；按查询 id 与 iteration 去重计数，**要求 observed==expected**，缺失/重复即写入 `failures` 并使 `complete=false`（不伪造 P99）。
  5. 分位数：nearest-rank（排序后 `ceil(p*n)-1`），与 G2/owner 脚本口径兼容；输出每查询 count/min/p50/p95/p99/max/mean。
  6. 写 `results/{collaboration,files}-p99-<run>.json|md`、`logs/generated-*.sql`（生成脚本；已采集的 v4b 以 `.sql.gz` 存档以控制体积）、`logs/psql-*.stderr.log`、`logs/pg-duration-log-*.log.gz`（带标记的原始 PG 日志行）；全部完成后 DROP 临时库。
- 复跑命令（v4 live 后；预期 2–5 分钟，视并发负载）：

```bash
wsl -d Ubuntu-22.04 -- python3 \
  /mnt/c/Project/开发项目/devSphere/docs/engineering/evidence/wechat-im-parity/verification/20261217-sql-p99/scripts/run_sql_p99.py \
  --iterations 1000 --run-id <unique-run-id>
```

不能从其他项目/其他目录执行；脚本以 `__file__` 定位仓库根。仅写本证据目录与项目 PG 临时库。

### 3.1 查询目录映射（高价值查询）

- **Collaboration（0007）**：contacts 同步页（首/游标）、friend_requests 页、blocks 页、`ROOM_SUMMARY_SELECT`（目录/详情，当前含 `avatar_file_id`/`pinned`/`preferences_version`）、成员列表（500 成员群）、membership snapshot（成员 + rooms FOR SHARE）、`lock_room` FOR UPDATE、active member、friendship/block 点查、room_pairs by room、send 的 rooms seq 更新/messages INSERT/room_events INSERT/last_read UPDATE/outbox INSERT、invite 的 max epoch/member INSERT/rooms acl bump、contacts pending-pair FOR UPDATE/remark upsert/block insert/friend_request insert、pin 条件 UPDATE、file-grants message/room_avatar facts（50 项）、stickers 的 favorite read/active check/upsert/remove/verify batch/sync page/grant filter/source message visibility。
- **Files（0001）**：计划/索引证据中的 F01/F02/F03/F04/F05/F06/F07/F08/F09/F10/F11a/F11b/F12a/F12b/F13a/F14/F15/F16a–d/F17a–c/F18/F20（26 条 SQL 形状）。
- 查询文本来自当前源码/owner EXPLAIN 清单的等价字面量参数版本（参数为同类型常量；写语句值在事务内回滚）。每个查询的 source 字段注明来源函数/清单 id；完整 SQL 保存在结果 JSON 与 `queries_*.json`。

## 4. 种子与代表性

- Collaboration 种子：50k 逻辑用户 id、20k base rooms、3k 热 owner（10001）房间（最近活动）、1 个 500 成员群（2000001）、300,019 room_members（20k owner + 280k 成员 + 3k 热 owner + 500 群成员）、251k friendships、100k contact_remarks、100,120 friend_requests（10,120 pending）、100,100 user_blocks、1,000,000 messages、20,000 room_pairs、75,001 user_sticker_favorites（热用户 25k 含 5k 墓碑；分布用户 50k 含 12.5k 墓碑；冷用户 1 行）。所有表 `ANALYZE`。
- Files 种子：100,000 files（ready/uploading/deleting、图片/通用文件分布）、150k confirmed message refs、10k room_avatar refs、5k sticker_favorite refs、30k 旧未确认 reservation；`ANALYZE`。
- 种子通过纯 SQL 生成，ID 不按雪花时间分布（仅用于计划/查询延迟，不用于 ID 生成/权限测试）；**不是** 100k 真实 MinIO 对象种子（后者属 Files 字节/GC 验收，未在本 harness 范围）。
- 种子与 schema 文件 SHA-256 写入结果 JSON；被测 live 未写入（temp DB DROP 后验证）。`live_revision_note` 记录“Collaboration 0007 / sync v4 / Files 0001”。当前结果属于 v4 live、最终工作树未冻结；任何 v4 后 SQL 变更仍需重跑。

## 5. 日志计时开销与验证

- 已执行 A/B 开销探针（同库、同 1000 次 `SELECT ... FROM messages WHERE id=6000001`，客户端 `\timing`，logging off vs session `log_min_duration_statement=0`）：结果见结果 JSON 的 `overhead_probe` 与 `results/*.md`。本次 provisional 运行结果 P50 0.121→0.142ms（+0.021ms）、P99 0.226→0.243ms（+0.017ms）；该次探针 `\timing` 样本数含 `\timing on` 后 1/5 条 setup SET 语句（1001/1005），主测量 63,000 条均精确 1000/1000。脚本已把未来探针改为仅统计 1000 条测量语句。**结论以实测为准**：会话级日志带来的客户端耗时差只用于解释“日志层是否显著扭曲毫秒级点查”，不能把客户端 RTT 当 SQL 延迟；报告同时给出 logged server-side 的 P50/P99。
- 日志计时口径：PostgreSQL 的 `duration` 为 server 端该语句的 parse/plan/execute 时间（包括锁等待、WAL/写入执行、结果发送影响），不包括客户端网络、psql 解析输出、BEGIN/COMMIT 语句、JSON 序列化。写语句每次在事务中回滚，因此不含真实提交/持久化与后续 autovacuum/bloat 效应（偏乐观）。
- 日志写入本身不在 `duration` 内（PG 在计时后输出日志），但日志 I/O 可能间接影响系统；A/B 实测用于量化。

## 6. 局限（必须与结果一起阅读）

1. **协议/计划差异**：psql 默认 simple query protocol + 字面量常量，每条语句重新 parse/plan，通常得到 custom plan；SQLx 运行时使用 extended protocol/绑定参数并可能缓存 prepared statement（`plan_cache_mode=auto` 下可能转 generic plan）。本结果验证 SQL 形状/索引/数据分布下的执行成本，不等于每条线上 prepared 语句的精确计划；需要时可用 `PREPARE`/强制 generic 变体重跑，并在最终窗口对真实 app 连接做全局采样。
2. **无并发**：单会话逐条执行，不含连接池、请求并发、房间行锁队列、Identity 会话校验、Outbox Worker/Router 竞争。并发下的尾延迟见 `../20261217-g2-p99/REPORT.md` 与最终 API 1/5/10 采样；不能用本 SQL P99 代替接口 P99。
3. **固定参数**：每个查询重复同一组参数（同类型、边界合法）；未覆盖所有参数分布（冷/热、满页、空页）。种子覆盖了典型冷热/大页数据，但参数级最坏情况（如所有页满、500 成员群）+ 计划缓存下的行为仍需最终独立验收引用/补充。
4. **角色/权限**：以 `syncwave_fixture_admin`（fixture 管理员）在临时库执行，不是 runtime 角色；没有 row-level security/角色依赖计划。运行时角色的 GRANT/角色 GUC 在迁移/权限验收中另证；GUC 差异可能影响计划/耗时。`log_min_duration_statement` 需要超级用户，故未切换 runtime 角色。
5. **schema 还原方式**：用 live schema dump（no owner/privileges）而非迁移重新执行；表/索引/约束与 live 一致，但临时库无 `_sqlx_migrations` 历史/角色授权，且 `pg_dump` 生成的 `\restrict` 由同版本 psql 处理；最终迁移验收另证。
6. **写查询**：回滚导致没有持久化写入放大、索引膨胀/autovacuum；写 P99 仅代表语句执行计划/锁内成本（无提交）。
7. **样本量**：每查询 1000 次；若某查询 observed != expected，结果 JSON 保留 failures 且 complete=false，不截断/不补样。日志提取来自同一 PG 实例的 docker logs；run 标记唯一，避免混入; 但同一容器上的其他 DB 日志不影响 marker 过滤。
8. **v4 后重跑**：当前结果绑定 0007/0001 与当前查询目录；不能替代最终 revision 的 SQL P99。Stickers v4 收藏页已纳入；若最终源码/索引/迁移再变，需重跑并比对。

## 7. 结果（运行后自动填写）

见 `results/collaboration-p99-<run>.md`、`results/files-p99-<run>.md` 与 `../20261217-sql-p99/REPORT.md`（阶段汇总）。本 METHOD 文件不复制易失效的数字。
