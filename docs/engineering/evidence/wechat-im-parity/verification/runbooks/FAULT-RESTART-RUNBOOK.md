# 最终故障/重启与恢复验证运行手册（Verification 准备；本轮未执行）

日期：2026-12-17（UTC）；owner：`verify-performance`；状态：**运行手册/缺口清单，未在 cutover/Web E2E 期间执行故障注入**。最终独立验收需要的真实两轮 stop/start、故障注入、队列回落与恢复证据，须由 lead 协调窗口后按本清单执行；不得触碰其它项目容器/端口/卷，不得伪造故障/恢复。

## 1. 前置与授权

1. lead 明确批准故障窗口与允许停止/重启的**项目自有**容器清单/顺序；Web/Electron E2E、性能窗口与故障窗口不重叠；最终 revision/环境已冻结；记录起止时间、revision、迁移版本（Collab 0007、Files 0001）、容器镜像 digest/二进制 hash（见 `../20261217-live-baseline/capture_baseline.sh` 可复用为基线采集，只读）。
2. 仅操作 `syncwave-s1-*` 容器、项目网络/卷/端口（17001–17005、24222、26379、25432、29000/29001）。其它项目容器（family-office 等）、19000/19001 等禁止触碰。当前项目容器 `restart=no`（继承既有配置），**不得**修改 restart policy/env/端口/卷来绕过故障。
3. 每轮故障前后保存：容器状态、17001–17005 `/health/ready` 与关键 `/metrics`、PG 连接/活跃/锁等待/未授予锁与业务库 schema/迁移/关键行数、Outbox pending/failed/published、NATS/JetStream stream/consumer 状态、Redis 租约/索引/会话键、MinIO bucket 对象/用量、服务日志关键错误码、失败/超时/重试分母。
4. 证据写入新的 `docs/engineering/evidence/wechat-im-parity/final/<attempt>/fault/<round>/`（或 lead 指定）；每项含命令/退出码/原始日志/观察窗口/独立连接核对/恢复后健康与队列回落。
5. 不得使用 mock/固定响应替代真实依赖；注入只能真实停止/启动依赖或真实网络转发故障；不得伪造成功。

## 2. 两轮矩阵（每项至少 2 轮真实停止/恢复；记录预期失败与恢复，不以“失败样本”为通过）

| ID | 真实操作（项目自有） | 必须观察的失败/恢复与终态 | 可复用真实夹具/脚本 | 当前缺口 |
| --- | --- | --- | --- | --- |
| R1 | 停止/启动 Identity (`syncwave-s1-identity-app`) | 现有会话 verify 失败 fail-closed；Collaboration 外部请求 503/不伪装成功；Realtime ticket/verify 拒绝；恢复后登录/会话/旧 token 语义正确 | `realtime_dependencies.mjs`、`sync_dependencies.mjs`、Identity/Collab 集成测试（按当前 v4 更新）；需 lead 允许停 Identity | 未在 v3/v4 后执行；需新轮次 |
| R2 | 停止/启动 Collaboration (`syncwave-s1-collaboration-app`) + Outbox Worker (`syncwave-s1-outbox-app`) | 已提交消息/文件/收藏事件不丢；未知发送结果同键重试不重复；sync token/游标仍有效；恢复后排空 Outbox；WS/Router 重连收敛 | `pin`/`files`/`outbox` 集成测试、`sync_ack_recall.mjs`、`realtime_router_restart.mjs`、`outbox_files_e2e`、`favorites_outbox_e2e`、Web 重连 E2E | 仅 G2/pin/Files 自测阶段局部重启；Stickers 收藏/Outbox user 生命周期 live 故障未跑 |
| R3 | 停止/启动 Outbox Worker（保留 Collab 写入） | 事件在 `outbox_events` pending 累积，不丢；重启/租约接管后发布一次/幂等；毒事件 DLQ 不回退；Files 事件不进入 `events.collaboration.>`；恢复后 pending/failed 回落 | `s4_outbox_faults.sh`、`s4_dlq_faults.sh`（会停 NATS/重建 DLQ；需 lead 窗口）、`outbox_files_e2e`、Files NATS 测试 | 自 v3/v4 后未跑 `s4_*`；Outbox Worker 目前为 v4 版本 |
| R4 | 停止/启动 Router (`syncwave-s1-router-app`) | 期间消息持久化但不路由；durable consumer 恢复后重投递；旧事件不投递新成员；v3 版本；重放/毒事件可观察 | `realtime_router_restart.mjs`、`realtime_router_fail_closed.mjs`（当前 v3 cutover 后未跑） | 未在 v4 后跑 |
| R5 | 停止/启动 Gateway A/B（17003/17004） | 客户端断连/重连、ticket 一次性、租约清理/恢复、ready/frame v3、会话撤销 4401、慢客户端/限额、队列回落 | `realtime_smoke/membership/budget/limits/core_loss/security/ws_v3/v3_frames/ticket_expiry/lease_probe`；临时 Gateway 17015 脚本 | v3 cutover 证据存在；v4 后需回归；未与故障轮次合并 |
| R6 | 停止/启动 Redis (`syncwave-s1-20261215-redis-1`) | 路由/租约/票据依赖 fail-closed；Identity/Collab 不返回假成功；恢复后连接/租约重建、无旧 UUID/旧路由复用；Outbox/DB 数据不受影响 | `realtime_redis_outage.mjs`（未在 v3 cutover 后跑）、`auth_redis_failure.mjs`、S4 证据 | cutover 后明确未跑；需 lead 窗口 |
| R7 | 停止/启动 NATS/JetStream (`syncwave-s1-20261215-nats-1`) | Collab/Outbox/Realtime 的 Nats-JetStream 持久性与故障错误；Outbox 重试/不丢；stream/consumer 恢复；Core NATS 丢失只丢瞬时投递不丢事实 | `sync_dependencies.mjs`、`s4_outbox_faults.sh`、Outbox/Files NATS 集成测试 | v3/v4 后未运行；NATS 容器重启影响实时链 |
| R8 | 停止/启动 PostgreSQL (`syncwave-s1-20261215-postgres-1`) | 所有服务数据库操作 fail-closed；停止期间已提交数据/迁移保留；恢复后连接重建/健康/队列回落；不能在项目 PG 上误触其它库 | DB 故障集成测试/Collab/Files 集成；需直接 `docker stop/start` 项目 PG | 自测阶段未做真实 PG 容器停止-恢复两轮；**高风险，先 lead 协调全栈停止/恢复** |
| R9 | 停止/启动 Files server (`syncwave-s1-files-app`) 与 Files worker (`syncwave-s1-files-worker-app`) | 上传/元数据/grant/读取失败分层；Collaboration 文件消息 reserve 失败 fail-closed、文本/清空/旧 ACK/grant 仍可用；worker 停止时未确认预留保留、恢复对账不误删/不误确认、GC 不删有引用对象；ready 503→200 | Files `fault_tests.sh`、Files 集成/GC/reference 测试、`outbox_files_e2e`、Stickers 收藏/对账测试 | 只有临时 server/worker 测试与权限撤销；**无 live 容器两轮停止恢复** |
| R10 | 停止/启动 MinIO (`syncwave-s1-20261215-minio-1`) | Files `/health/ready` object_storage 503→200；上传失败不产生 ready/不泄露对象；读取失败；恢复后对象字节 SHA 核对；GC 不删除未知/有引用对象 | Files 集成测试、MinIO 验证/health 探针、GC 竞态测试 | 真实对象存储故障两轮未做；不可用其它项目 MinIO/19000/19001 |
| R11 | Stickers 收藏链路故障/恢复（v4 live 后） | favorite add/cancel 与 Files reserve/verify/Outbox user 聚合真实两轮：Files/worker/NATS/PG 停机、事件丢失/重复/乱序、GC 与 reserve/confirm/release 竞争；离开/撤回/解散保留收藏；取消后新 grant/发送拒绝、旧 grant ≤30s；无假 ready/假收藏 | `im-stickers` 报告/Files `full_favorite_e2e.py`、`favorite_http_e2e.py`、`favorites_outbox_e2e` `--ignored`、`run_stickers_live_tests.sh`；全部需窗口后实跑并记录 | **全部 live 故障/两轮未跑**；仅离线临时库自测和 cutover 前 blocked 证据 |
| R12 | 同步/reset/最坏页/会话撤销/上传取消/队列回落 | v4 旧 token reset、2MiB 最坏页（含 `sticker_favorites`）、会话撤销、慢客户端/背压、Outbox 队列回落、上传取消/断连/超时、GC/对账 | `sync_*`、`realtime_sync_v3_size`（v4 更新）、Web sync 测试、Files 取消/故障测试；需要 v4 版真实夹具 | v4 版 2MiB/最坏页/故障未跑；Web E2E 功能先 all-clear |

## 3. 执行协议（每项/每轮统一）

1. **采样前基线**：`capture_baseline.sh` 或等价只读查询；`lock_sampler_detail.sh` 观察 30–60s；记录服务和队列基线。
2. **注入/停止**：仅停止目标项目容器（`docker stop -t <timeout> <name>`）或启动 owner 提供的真实故障脚本；记录时间、命令、退出码、容器状态；不修改 env/restart policy/镜像。
3. **故障窗口观察**：保持目标停止/故障 30–120s（按验收计划/失败路径可更长）；记录客户端预期错误/失败分母、未提交/待发状态；不强制自动重试/不伪装成功；同时采样 PG/队列/连接。
4. **恢复**：`docker start <name>` 或 owner 恢复脚本；等待 `/health/ready` 200；等待 Outbox pending=0、consumer 追上、连接/锁回落（按服务合理上限，记录实际窗口）；不得强制重放/清理非授权数据。
5. **独立核对终态**：数据库行/引用/迁移/FK=0、Outbox 状态、NATS stream/consumer、Redis 租约/索引、MinIO 对象/桶、服务日志关键错误；对照基线解释差值（测试数据不计丢失）。
6. **重复第二轮回**：使用新观察窗口/新时间戳/新证据子目录；不得复制第一轮结果；如果首次失败，保留失败并调查，不能删除。
7. **汇总**：每项含开始/结束 UTC、执行人、命令、退出码、原始日志、观察/恢复窗口、失败分母、独立查询结果、限制；未执行/失败/阻塞如实列出。

## 4. 当前可复用夹具与已知命令（v4 后先核对兼容性）

工作目录通常为仓库根或 `syncwave-rust`；以下为路径/脚本名，必须按当前 v4/0007 断言更新由 owner 完成，**验证 owner 不修改既有 owner 脚本**：

- Realtime/同步：`syncwave-rust/tests/fixture/realtime_dependencies.mjs`、`realtime_redis_outage.mjs`、`realtime_router_restart.mjs`、`realtime_router_fail_closed.mjs`、`realtime_router_g2.mjs`、`realtime_ws_v3.mjs`、`realtime_v3_frames.mjs`、`realtime_sync_v3.mjs`、`realtime_sync_v3_size.mjs`、`sync_dependencies.mjs`、`sync_ack_recall.mjs`、`sync_calibration.mjs`、`s4_outbox_faults.sh`、`s4_dlq_faults.sh`、`realtime_negative_baseline.test.mjs`。
- Collaboration/Files：`cargo test -p syncwave-collaboration --features integration --tests --locked -- --test-threads=1`（含 `files_integration`、`outbox_files_e2e` ignored、`favorites_outbox_e2e` ignored 等；按固定 Rust 镜像/项目网络/真实 env 运行）；`cargo test -p syncwave-files --features integration --locked -- --test-threads=1`；`docs/engineering/evidence/wechat-im-parity/im-files/files/scripts/fault_tests.sh`；`im-files/collaboration/20261217-apply/scripts/` 与 `im-stickers/collaboration/20261217-apply/scripts/run_stickers_live_tests.sh`。
- Files/收藏：`im-stickers/files/scripts/full_favorite_e2e.py`、`favorite_http_e2e.py`、`explain_favorites.py`、`secret_scan_stickers.py`；`im-stickers/collaboration/20261217-apply/scripts/live_smoke_stickers.py`、`apply_0007.sh`（**已由 lead 窗口执行，不得重跑迁移**）、`recreate_services.sh`（仅在授权窗口用）。
- Web/Electron：`syncwave-web/tests/*.e2e.mjs`（真实打包 Electron，普通 ACL 临时路径、sandbox；含 `chat-stickers.e2e.mjs`）由 Web owner 执行/最终独立 Agent 复核。
- 采样：`../20261217-g2-p99/scripts/lock_sampler_detail.sh <summary-out> <waiters-out> <stop-file>`（只读；0.25s）；`g2/collaboration/scripts/perf_sampler.sh`、`perf_db_snapshot.sql`；数据库/容器健康只读查询可从 `capture_baseline.sh` 复用。

## 5. 队列/连接回落观测 SQL（只读）

```sql
-- collaboration DB
SELECT status, count(*) FROM outbox_events GROUP BY status ORDER BY status;
SELECT count(*) FILTER (WHERE status='pending') AS pending,
       count(*) FILTER (WHERE status='failed')  AS failed,
       min(available_at) FILTER (WHERE status='pending') AS oldest_pending
FROM outbox_events;
SELECT state, count(*) FROM pg_stat_activity WHERE datname='syncwave_collaboration' GROUP BY state;
SELECT wait_event_type, wait_event, count(*) FROM pg_stat_activity
 WHERE datname='syncwave_collaboration' GROUP BY 1,2 ORDER BY 3 DESC;
SELECT count(*) FROM pg_locks WHERE NOT granted;
-- files DB
SELECT state, count(*) FROM files GROUP BY state;
SELECT ref_type, confirmed_at IS NULL AS unconfirmed, count(*) FROM file_references
 GROUP BY 1,2 ORDER BY 1,2;
```

（用项目自有 PostgreSQL 容器只读执行；不输出 DSN/密码/token；NATS/Redis/MinIO 的具体只读检查沿用已有 owner 脚本，不在输出中打印凭据。）

## 6. Windows/WSL Docker 重启窗口（环境事件，不冒充产品故障测试）

- 2026-12-17 当日已发生两次 WSL/Docker 重启（pin 报告 §5 记录）；项目容器 `restart=no` 会退出，需由 lead/授权操作者对项目自有 9 容器执行 `docker start`，随后核对迁移版本、FK/UUID、Outbox 状态/健康与数据保留。**本轮验证不自行触发/重启容器**；该事件只能作为环境风险记录，不能代替 R1–R11 的有意故障测试。
- 最终窗口如安排计划内 WSL/Docker 重启：必须先经 lead 同意，确认其它项目影响/恢复责任，记录所有项目容器状态；重启后仅启动项目自有容器（不改 restart policy），并保留恢复前后基线/健康/迁移/队列证据；不得删除卷/数据库或重建数据。
- 任何未获取授权/窗口的容器 stop/restart/rebuild 都不得由验证 owner 执行。

## 7. 未执行/阻塞（截至本手册日期）

- 上述所有 R1–R11 两轮 live 故障/恢复均**未在本阶段执行**；`realtime_dependencies/redis_outage/router_restart/router_fail_closed` 在 v3 cutover 后仍待窗口；`s4_*`、Files/MinIO/PG 容器级停止恢复、Stickers live 故障两轮均缺。
- 前置：v4 cutover 已 live（0007），但 Web/Electron/Files v4 功能 smoke/E2E 尚需 all-clear；本阶段只有临时库 SQL P99 与 cutover 前 G2 B 类证据。
- 最终独立验收由未参与实现的新 Agent 执行；本文件不签署 passed/failed/blocked。
