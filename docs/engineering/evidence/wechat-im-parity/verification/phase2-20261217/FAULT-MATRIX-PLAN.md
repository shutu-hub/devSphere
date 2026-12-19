# Phase 2 Fault/Restart Matrix 计划（未执行；等待 lead 窗口与 Web all-clear）

依据 `../runbooks/FAULT-RESTART-RUNBOOK.md`；本文件仅补充两轮执行顺序/前置/证据目录，不替代其全部细节。**当前未执行任何 stop/restart/故障注入**；不得触碰其它项目容器/端口/卷。

## 前置

1. lead 明确：Web layout E2E all-clear、允许停止/重启的**项目自有**容器清单/顺序、故障窗口起止、是否允许 NATS/Redis/PG/MinIO 全栈重启与第二轮回。Web/Electron 测试必须停止；性能窗口与故障窗口不重叠。
2. 记录 final revision/`/proc/1/exe` hashes（`../20261217-final-window/live-baseline-final.txt` 可作起点，窗口前重采集）、迁移版本（Collab 7/Files 1/Identity 1–2）、FK/UUID=0、健康、行数/Outbox/pending/failed、容器状态、NATS/Redis/MinIO 只读状态。确认没有未完成的数据库迁移/构建；窗口内禁止 shared target build。
3. 证据目录：`../phase2-20261217/fault/round-{1,2}/<item>/`（每项保存命令/退出码/原始日志/观察窗口/独立 DB/MinIO/NATS/Redis 查询/恢复后健康）。每轮重复同一项，使用独立时间窗/日志。

## 两轮执行顺序（每项 2 轮；项目自有容器）

| 顺序 | 操作 | 前置/允许条件 | 观察与终态（每轮） | 可复用真实夹具（v4 后先确认断言/未运行状态） |
| --- | --- | --- | --- | --- |
| F1 | 停/启 Identity（`syncwave-s1-identity-app`） | lead 允许停 Identity；Identity 为其他服务依赖 | 登录/session verify fail-closed；Collaboration/Realtime 错误不假成功；恢复后健康/会话/旧 token；DB 终态 | `realtime_dependencies`/`sync_dependencies`；Identity 集成；需要 owner/lead 确认 v4 副本周 |
| F2 | 停/启 Collaboration + Outbox（`collaboration-app`, `outbox-app`） | 允许；已保存迁移 7 状态 | 已提交消息/文件/收藏不丢；未知发送同键重试不重复；恢复 Outbox pending→0；幂等重放；健康/DB 核对 | `collaboration_budget`、`outbox_files_e2e`（ignored）、`favorites_outbox_e2e`（ignored）、`sync_ack_recall` |
| F3 | 仅停/启 Outbox Worker（保留 Collab 写入） | 允许；NATS/stream 正常 | 写入期间 Outbox pending 累积；不丢；恢复发布一次/幂等；毒事件 DLQ 不回退；Files 事件不入 collab 流 | `s4_outbox_faults.sh`、`s4_dlq_faults.sh`（**会停 NATS/重建 DLQ，需单独批准**）、`outbox_files_e2e` |
| F4 | 停/启 Router（`syncwave-s1-router-app`） | 允许 | 期间消息持久但不路由；durable consumer 恢复重投；旧事件不投递；v3 帧 | `realtime_router_restart.mjs`、`realtime_router_fail_closed.mjs`、`realtime_router_g2.mjs` |
| F5 | 停/启 Gateway A 再 B | 允许 | 断连/重连、ticket 一次性、租约清理/重建、会话撤销、ready/frame v3、慢客户端/队列回落 | `realtime_ws_v3/v3_frames/security/limits/core_loss/ticket_expiry/lease_probe`（临时 17015 脚本） |
| F6 | 停/启 Redis | 允许；需理解 Identity/Collab 依赖 | 票据/租约/路由 fail-closed；不假成功；恢复连接/租约；Outbox/DB 数据保持 | `realtime_redis_outage.mjs`、`auth_redis_failure.mjs`、S4 证据 |
| F7 | 停/启 NATS/JetStream | 允许；全实时链可能中断 | Outbox 发布失败/重试不丢；stream/consumer 恢复；Core NATS 丢失只丢瞬时投递；事件终态一致 | `sync_dependencies.mjs`、`s4_outbox_faults.sh`（慎用）、NATS 集成测试 |
| F8 | 停/启 PostgreSQL | **高风险，需 lead 明确全栈窗口** | 服务 fail-closed；已提交数据/迁移保留；恢复连接/健康/队列；不得误触其它库 | DB 故障集成测试；独立 DB 检查；PG 容器 `docker stop/start` |
| F9 | 停/启 Files server 再 Files worker | 允许 | 上传/元数据/grant 失败分层；文件消息 reserve fail-closed、文本/旧 ACK 可用；worker 停止时预留不丢、恢复对账不误删；健康 503→200 | Files 集成/GC/reference 测试、`outbox_files_e2e` |
| F10 | 停/启 MinIO | 允许；不做其它项目 MinIO | Files ready object_storage 503→200；上传失败不产生 ready；下载失败；恢复对象 SHA；GC 不删未知/有引用对象 | Files 集成/GC、MinIO 探针/健康脚本 |
| F11 | Stickers v4 故障/对账（favorite add/cancel、Files worker favorite verify、Outbox user 事件、GC/reserve 竞争） | v4 已 live；允许 Files/worker/NATS/PG 故障 | 不丢已提交收藏；取消后新 grant/发送拒绝、旧 grant ≤30s；最终 active/inactive/引用/对象一致 | `favorites_outbox_e2e`（ignored）、`full_favorite_e2e.py`、`favorite_http_e2e.py`、`run_stickers_live_tests.sh` |
| F12 | v4 同步/reset/2MiB/慢客户端/会话撤销/取消 | 允许；Web 不跑 live | 旧 token reset、2MiB 最坏页 502 不推进 token、慢客户端、上传取消/断连、队列回落 | `sync_*`、v4 worst-page runner（`v4_worst_page_probe.mjs`）、Web 功能测试不在此窗口 |

## 每项统一流程

1. 采样前基线（`capture_baseline.sh` 只读 + `lock_sampler_detail.sh` 30–60s）；记录容器/健康/迁移/行数/Outbox/队列。
2. 仅停目标项目容器或运行 owner 故障脚本；记录 UTC 开始、命令、退出码；不修改 env/restart policy/镜像/卷。
3. 故障窗口观察 30–120s（按路径可延长）；记录客户端预期错误/失败分母/待发状态；不自动重试/不伪装成功；持续采样。
4. `docker start`/owner 恢复；等待 health 200、Outbox pending=0/failed 不增、consumer 追上、连接/锁/pool 回落；记录实际恢复窗口。
5. 独立核对：DB 行/引用/迁移/FK/UUID、Outbox 状态、NATS stream/consumer、Redis 租约/索引、MinIO 对象/字节/桶、服务错误日志/健康；不删除/伪造数据。
6. 按 lead 批准范围重复第二轮（新时间窗/新证据目录）；失败保留并调查；不允许用通过项抵消失败/阻塞。
7. 结束：确认所有项目容器健康、无残留临时容器/采样器/临时库；Web 测试可按 lead 通知恢复。

## 当前阻塞

- 尚未收到 Web layout E2E all-clear 与 lead 故障窗口确认；未执行任何故障/重启。
- 部分既有 fixture 在 v4 后可能需要 owner 更新（例如 sync v3 token 断言、旧 realtime 脚本）；验证侧不改 owner 脚本，只按可用夹具执行并记录 skipped/blocked。
- S4 scripts 会停止 NATS/重建 DLQ；PG/Redis/NATS/Identity 全栈重启需单独授权；5MiB 图像边界/100k MinIO GC worker 需额外窗口（见 phase2 README）。
