# P1 S7 整链验收运行手册

日期：2026-12-16；适用变更：[p1-core-acceptance](../../openspec/changes/p1-core-acceptance/proposal.md)；状态：S7 执行前冻结草案；本手册不授权提交、推送、归档、发布或 G2 Apply。

依据：[P1 核心验收计划](p1-core-acceptance-plan.md) §5–§9、[P1 执行计划](../refactor/p1-execution-plan.md) S7-01–S7-07、[S7 design](../../openspec/changes/p1-core-acceptance/design.md)、[S7 tasks](../../openspec/changes/p1-core-acceptance/tasks.md)、[S6 证据](evidence/p1/S6/20261216-s1/REPORT.md)。

## 1. 冻结范围与门禁

- 本阶段只执行 P1 S7 验收、S7 测试夹具和证据；不实现 G2 `contacts/group` 产品功能，不修改既有 P1 业务合同。
- 用户已选择先完成 S7，再讨论 G2 Apply。S7 的最终结论只能由未参与实现的新独立 Agent 按本手册和 P1 计划签署；实现者自测不能代替结论。
- 当前 S7 期间冻结产品代码。只允许新增/修订 S7 夹具、运行手册、证据和 P1 范围内的缺陷修复；修复必须重跑受影响证据。任何行为扩展另立变更并取得授权。
- 不提交、不推送、不归档、不切分支、不做生产部署；不删除卷或清理未授权数据。

## 2. 拓扑、版本与基线指纹

- 本机：Windows 主机 + WSL Ubuntu-22.04.5 LTS；主机 Node v24.24.0、pnpm 10.10.0；WSL Docker 29.8.1、Compose v5.5.1。
- 服务：WSL Compose 项目 `syncwave-s1-20261215`，真实 Identity `17001`、Collaboration `17002`、Outbox Worker、单 Router、Gateway A `17003`、Gateway B `17004`、PostgreSQL、Redis、NATS/JetStream。
- Rust 固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；服务容器为对应真实服务，不是 mock。
- 当前代码：分支 `refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；基线 `git status --porcelain --untracked-files=all` 的逐文件指纹、HEAD、服务健康、容器状态和 `git status` 原文由 task 1.2 写入 `docs/engineering/evidence/p1/S7/20261216-s1/baseline/`，并在最终独立证据中重新计算。
- 指纹方法：以 HEAD + `git diff --name-only HEAD` + 未跟踪未忽略文件为集合，逐文件 SHA-256 排序后形成 manifest，再对 manifest 计算聚合 SHA-256；`.env` 等秘密文件不输出内容/哈希。最终验收使用最终工作区指纹，并核对产品代码路径与基线一致（S7 夹具/文档除外）。
- 基线健康检查：`/health/live`、`/health/ready` 对 Identity/Collaboration/Gateway A/Gateway B 全部真实 HTTP 200；Docker 容器和数据库真实存在。详细文件见同 attempt 目录。

## 3. 数据档与种子

### 3.1 冻结数据档

| 数据档 | 用户 | 房间 | 历史消息 | 必需结构 |
| --- | ---: | ---: | ---: | --- |
| baseline | ≥200 | ≥100 | ≥10,000 | 至少一个 100 active 成员热点群、至少一个 direct |
| growth | ≥400（累计） | ≥200（累计） | ≥20,000（累计） | 在 baseline 之上新增至少一个 200 active 成员热点群；保留基线热点/direct |

### 3.2 种子与核对

- 使用 `syncwave-rust/tests/fixture/s7_seed.mjs`，通过真实 Identity/Collaboration HTTP 注册、登录、创建群聊/私聊、发送消息；唯一运行前缀如 `s7b-<run-id>` / `s7g-<run-id>`。不通过 SQL 插入业务行。
- 先建 baseline，再在 baseline 上累计 growth；每个种子输出 `seed.json`（用户 ID、房间 ID、热点群、direct、消息 ID 抽样、操作计数、失败/重试、时间窗口）和 `seed-summary.json`。
- 独立 PostgreSQL 查询在 `seed-db-check.txt`：按前缀核对用户数、房间数、active 成员数、消息数、`room_seq`、`room_events`/Outbox 数量、热点群/直聊存在性；不以 API 响应代替权威计数。
- 种子只增加本 attempt 前缀数据；不删除既有数据、不重置卷。负载期间的注册/成员操作会新增带 S7 前缀的数据，前后差异必须记录。

## 4. 持续混合负载与样本预算

### 4.1 负载拓扑

- 负载使用 `syncwave-rust/tests/fixture/s7_sustained.mjs` 和 `s7_workload.mjs`（Node v24 真实 `fetch`/`WebSocket`）；每档 1/5/10 个真实独立工作者进程/线程，每个工作者串行执行混合操作，不能用一个进程内的人为并发冒充高并发档。
- 每个数据档分别运行 1/5/10 档；每档官方窗口至少 600 秒。各核心操作每档每项至少 1,000 个有效样本；未达配额时同一档继续运行直到配额满足，并分别报告官方 600 秒窗口和延长后的完整窗口。
- 每档每操作记录：尝试数、成功/失败/超时/取消/重试、错误码、P50/P95/P99、吞吐和是否满足配额。失败保持分母，不计为有效样本；禁止把多个请求/多次重试拆成虚假独立样本。
- 每个档使用独立/重置的负载房间、成员目标、认证账号和消息前缀；不允许用基线数据或旧尝试结果充当当前档样本。

### 4.2 核心操作与最低配额（每数据档、每并发档聚合）

| 操作 | 每档最低有效样本 | 说明 |
| --- | ---: | --- |
| 注册 / 登录 / refresh / 退出 | 100 / 100 / 100 / 100 | 密码操作按验收标准；使用独立认证测试账号 |
| ws-ticket 签发与一次性消费 | ≥1,000 / ≥1,000 | 每个票据只消费一次；记录异常、过期、重放 |
| 房间历史 | ≥1,000 | 真实消息分页、`limit` 合法 |
| HTTP 发送消息 | ≥1,000 | 真实请求指纹、幂等键、`room_seq`/ACK 核对 |
| WS 发送 / 接收消息 | ≥1,000 / ≥1,000 | 匹配真实 `message.persisted`/`message.created` |
| `/v1/sync` 分页 | ≥1,000 | 真实 token，不解析 token；失败保持进度 |
| after_change | ≥1,000 | 真实 change_token/固定上界；包含正常与过滤空页 |
| 已读 | ≥1,000 | 单调、不越界 |
| 成员查询 / 添加 / 移除 / 禁言 | ≥1,000 / ≥1,000 / ≥1,000 / ≥1,000 | 真实 epoch/权限；成员数量有界 |
| 撤回 | ≥1,000 | 原发送者；不破坏原 ACK 语义 |
| 重连 | ≥1,000 | 真实 WS 关闭/重开/票据消费，记录恢复 |
| Outbox 领取/发布、Router 路由 | ≥1,000 / ≥1,000 | 通过真实 Outbox/Stream/Router 终态与计数派生，不以客户端 ACK 替代 |

### 4.3 命令

```text
node syncwave-rust/tests/fixture/s7_seed.mjs --run <run-id> --tier baseline
node syncwave-rust/tests/fixture/s7_seed.mjs --run <run-id> --tier growth --from-baseline
node syncwave-rust/tests/fixture/s7_sustained.mjs --run <run-id> --data baseline --workers 1 --seconds 600 --extend-until-quota
node syncwave-rust/tests/fixture/s7_sustained.mjs --run <run-id> --data baseline --workers 5 --seconds 600 --extend-until-quota
node syncwave-rust/tests/fixture/s7_sustained.mjs --run <run-id> --data baseline --workers 10 --seconds 600 --extend-until-quota
node syncwave-rust/tests/fixture/s7_sustained.mjs --run <run-id> --data growth --workers 1 --seconds 600 --extend-until-quota
node syncwave-rust/tests/fixture/s7_sustained.mjs --run <run-id> --data growth --workers 5 --seconds 600 --extend-until-quota
node syncwave-rust/tests/fixture/s7_sustained.mjs --run <run-id> --data growth --workers 10 --seconds 600 --extend-until-quota
```

每个 tier 运行前后由 `s7_metrics.mjs` 或负载编排器采样资源；实际调用参数、退出码、stdout/stderr 和原始 JSON 均保存，不以摘要代替原日志。

## 5. 资源、队列和数据库观测

- 每至少 5 秒采样：所有服务/依赖容器 CPU、内存/限额、重启次数；4 个服务 `/metrics` 的 HTTP 延迟/计数/PG 连接指标；PostgreSQL `pg_stat_activity`/`pg_locks`/连接数/数据库大小；Redis `INFO`；NATS/JetStream `/jsz` consumer lag/ack pending/redeliveries；Outbox pending/failed/published/claim 年龄；Gateway 连接/租约/队列关闭计数（来自真实日志/Redis/指标）；Router 错误/重试/DLQ/路由计数。 
- 采样原日志写入 `metrics/`；相同窗口的负载结果和资源时间序列以时间对齐。命令/凭据只通过受控环境读取，不打印密码、token 或票据。
- 负载前、负载中、负载停止后各保留样本；停止后检查 Outbox/JetStream/Redis/NATS/PG/容器/WS 队列和连接是否回落或解释原因。缺指标的项如实记录 `blocked/缺项`，不编造。

## 6. 故障与恢复矩阵

优先复用现有真实夹具，并记录复用/新增/重跑边界；所有新编排必须真实停启进程/容器或改变真实依赖状态，代理只做真实转发/延迟/丢弃，不返回伪造成功。

| P1 §6 场景 | 命令/夹具 | 证据 |
| --- | --- | --- |
| 同键同内容并发发送、同键异内容、同房间不同键热点 | `collaboration_budget.mjs`、S3 Rust 集成测试、`s7_sustained.mjs` | 每档分位/全部分母、独立 PG 终态 |
| 发送 vs 移除/禁言/退出 | `collaboration_budget.mjs`、S3/S4 Rust 集成测试 | 1/5/10 竞态日志、ACL/epoch 终态 |
| 会话/票据并发 | `auth_budget.mjs`、`realtime_budget.mjs`、`realtime_ticket_expiry.mjs`、`realtime_security.mjs` | 1/5/10 成功/失败分母、真实 Redis 消费 |
| 已读并发/回退、早期撤回/重入/可见性 | S3/S4/S5 Rust 集成测试、`sync_ack_recall.mjs`、`sync_recall_realtime.mjs`、`sync_epoch_filter.mjs` | 权威行、成员 epoch、过滤空页 |
| Outbox 崩溃/接管/fencing | `s4_outbox_faults.sh`、`s4_dlq_faults.sh`、S4 Rust 集成测试 | 真实崩溃/接管前后、claim generation、DLQ/failed |
| JetStream/NATS/Core/Redis/PG 重启 | `s4_outbox_faults.sh`、`s4_dlq_faults.sh`、`realtime_redis_outage.mjs`、`realtime_core_loss.mjs`、新增 `s7_pg_restart.sh`、`s7_router_restart.sh` | 真实停启输出、恢复窗口、DB/Stream 终态 |
| Gateway/Router 故障、慢客户端/队列/背压 | `realtime_core_loss.mjs`、`realtime_limits.mjs`、`realtime_dependencies.mjs`、`s4_*`、新增 `s7_slow_client.mjs` | 关闭码/队列/租约/DLQ、恢复与无泄漏 |
| 同步/游标/重置 | `sync_budget.mjs`、`sync_pagination.mjs`、`sync_reset_trim.mjs`、`sync_low_id_late.mjs`、`sync_smoke.mjs`、S6 `chat-sync-reset.e2e.mjs` | 真实 token/floor、reset scope、失败保留 |
| 正常 WS `sync=0` 与独立校准分账 | S6 `chat-sync-recovery.e2e.mjs`、`chat-stale-state.e2e.mjs` | 真实代理计数、校准窗口、90 s stale |

每项按 P1 §6 的 1/5/10、100 次或 10 次真实尝试执行并保留失败分母；故障前后保存资源/队列/连接样本。故障后验证已提交消息/事件保留、权限撤销 fail-closed、无重复业务消息、失败/重试/DLQ 可观察、消费者/租约恢复。

## 7. 桌面回归与安全

- 先构建真实打包目录并取得可执行文件；在 `syncwave-web` 中设置 `SYNCWAVE_TEST_EXECUTABLE` 运行 S6 套件：

```text
pnpm --dir syncwave-web typecheck
pnpm --dir syncwave-web lint
pnpm --dir syncwave-web test
pnpm --dir syncwave-web pack:dir
cd syncwave-web
$env:SYNCWAVE_TEST_EXECUTABLE = '<stage>/win-unpacked/同频.exe'
pnpm test:e2e:chat
node --test tests/electron.e2e.mjs
node --test tests/auth.e2e.mjs
```

- S6 套件覆盖真实注册/登录、direct/group、成员、消息、长历史、布局/对比度、并发 401/refresh 失败、取消、实时连接幂等、账号切换、待发/故障、重连、sync reset、恢复缓冲、双房间、stale 和成员 409；S1 覆盖 CSP/sandbox/contextIsolation/导航/健康边界，S2 覆盖真实 auth。
- 记录真实打包入口、所有命令/退出码、截图、失败项；不得用浏览器预览、fixture 或 mock 页面替代。保留 S1 安全断言和 S6 既有断言，不弱化。

## 8. 场景映射与证据

| 依据 | 所有者 | 执行/证据位置 |
| --- | --- | --- |
| P1 §5.1 公开接口≥20、密码≥100、1/5/10 并发、失败分母 | S7 harness/ops | 既有 `auth_budget.mjs`/`collaboration_budget.mjs`/`realtime_budget.mjs`/`sync_budget.mjs` + S7 负载；`evidence/p1/S7/<attempt>/budgets/` |
| P1 §5.2 S2–S6 阶段功能 | S7 regression | 既有 S2–S6 报告及命令；S7 重跑 S1/S2/S6 + Rust 真实集成；`evidence/p1/S7/<attempt>/regression/` |
| P1 §6 并发/幂等/故障矩阵 | S7 ops | 上表真实夹具；`evidence/p1/S7/<attempt>/faults/` |
| P1 §7 数据/1/5/10/持续负载/增长档/资源回落 | S7 harness | `s7_seed.mjs`、`s7_sustained.mjs`、`s7_metrics.mjs`；`evidence/p1/S7/<attempt>/load/` 与 `metrics/` |
| P1 §8 前端/桌面/安全 | S7 desktop | S6 `test:e2e:chat`、S1/S2 test；`evidence/p1/S7/<attempt>/desktop/` |
| P1 §9 证据/独立验收/范围 | Lead + Independent | `evidence/p1/S7/<attempt>/REPORT.md`、清单/扫描、独立报告 |
| S7-01 两 Gateway/单 Router/多设备/真实入口 | S7 harness | 拓扑/指纹/健康基线，S7 负载/桌面；独立 Agent 重跑关键入口 |
| S7-02 故障矩阵 | S7 ops | 第 6 节命令/证据 |
| S7-03 Outbox/DLQ/乱序/游标/漏尾部/慢客户端 | S7 ops | 第 6 节及 `realtime_limits.mjs`、`s4_*`、S6 reset/stale |
| S7-04 独立 PG 权威终态/Redis/NATS 恢复 | S7 ops | 每个故障/负载后的独立 DB/Stream 查询 |
| S7-05 WS 自身 HTTP sync=0、校准分账、查询/发送/已读/错误分母 | S7 harness | S6 真实代理用例 + S7 负载/错误矩阵 |
| S7-06 1/5/10 热点/扇出/资源/队列 | S7 harness | `s7_sustained.mjs` + `s7_metrics.mjs` |
| S7-07 EXPLAIN/增长档/权限撤销/脱敏/清理/UI/范围缺口 | S7 harness/ops/desktop | `load/growth/explain/`、secret scan、资源清理检查、S6 回归、REPORT 缺口 |

## 9. 执行顺序与停止条件

1. 写入 baseline/ runbook 指纹与健康基线（task 1.2）。
2. 实现并 smoke 种子/负载/指标/故障夹具；验证至少一个负向注入能失败，并保留记录。
3. 依次执行 baseline 1/5/10、growth 1/5/10；每档保存原始 JSON/日志与资源；任何配额/数据档/时长不足必须记录，不能改门槛。
4. 执行故障矩阵与桌面/S1/S2/S6 回归；执行负载后回收/泄漏检查。
5. 汇总 S7 自测证据；独立 Agent 按 P1 §5–§9 重跑/复核并签署唯一 `passed/failed/blocked`。
6. 只有独立 `passed` 才能解除 G2 Apply 门禁；`failed/blocked` 保留原因，不以其他通过项抵消。更新 P1/AGENTS/README 只在结论成立后执行；仍不提交/推送/归档/发布。

## 10. 失败与未测项规则

- 环境/依赖不可用或无法达到冻结资源/时限时，记录具体证据与 `blocked`；不得用降配、删项、缩小数据档、用旧证据或 mock 达成通过。
- 自测发现 P1 缺陷时先定位并保留失败证据；修复后重跑受影响种子/负载/故障/回归；修复范围不超出 P1 已批准合同。 
- 任何未执行/失败/阻塞项在 S7 报告逐项列出，不能用已通过项的均值或总结抵消。
