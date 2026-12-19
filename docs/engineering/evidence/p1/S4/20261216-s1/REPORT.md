# S4 Realtime/Outbox 真实实现与自测报告

日期：2026-12-16；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。工作区包含未提交的 S4 源码、文档和测试夹具（环境快照记录 697 行 porcelain 状态）；未执行提交、推送、归档或分支切换。

**结论边界**：本报告是 S4 实现者自测证据，不是最终独立验收。S4 的真实 Outbox、JetStream、Router、双 Gateway、租约、会话撤销、故障注入与预算已执行；最终独立验收仍在 S7。`/v1/sync`、`after_change`、撤回完整恢复、React 聊天页和生产部署未在本阶段实现。

## 1. 环境与拓扑

- WSL Ubuntu-22.04、Docker 29.8.1、Compose v5.5.1；固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`。
- 项目网络 `syncwave-s1-20261215_default`；PostgreSQL/Redis/NATS 容器与本项目 app 容器均保留真实卷/数据，不使用 mock 或内存总线。
- 端口：Identity `17001`、Collaboration `17002`、Gateway A `17003`、Gateway B `17004`；Router 与 Outbox 无 HTTP 端口。临时 Gateway 端口 `17005` 只在受控测试中使用并已移除。
- Windows Node v24.24.0 运行真实 `fetch`/WebSocket 客户端；WSL 内运行 Rust、Docker、PostgreSQL/Redis/NATS 检查。Windows 侧长测试期间保持 WSL 会话存活，避免 WSL 空闲关闭导致本项目容器被一起停止。一次早期批量运行因该环境行为失效，最终证据全部重新采集；这不是业务接口 mock。
- 代码收敛：Redis TTL 是租约过期唯一权威，移除了重复的 JSON `expires_at`；Gateway 使用平台 shutdown 令牌，不再额外监听 OS 信号；`run_with` 复用异步生命周期装配；Outbox 达到最大尝试次数时复用统一 `mark_failed`。这些变更减少了重复状态和重复路径，避免“TTL 续租但 JSON 过期”类的漂移。

## 2. 已实现能力

- **Outbox Worker**：`collaboration-outbox` 真实 PG runtime claim、`FOR UPDATE SKIP LOCKED`、lease、`claim_generation` fencing、JetStream publish ack 后才 `published`、有界退避。未知事件类型/编码永久失败保留 `failed` 行。
- **NATS/JetStream**：显式 `nats_p1_setup` 入口创建/更新 `SYNCWAVE_COLLABORATION_EVENTS`、`SYNCWAVE_REALTIME_DLQ` 与 durable consumer；业务用户为 `outbox`/`realtime`/`setup`，health/fixture 原权限未扩张。
- **Router**：真实 durable consumer，成员快照回源/5s 缓存、`room_seq > join_seq`、active membership、Redis 租约解析、按节点 Core NATS 发布、毒消息/重试耗尽 DLQ、DLQ 失败不 ACK 原事件；Realtime 无 PostgreSQL 配置。
- **Gateway**：真实一次性票据握手、connection/user/node 租约、心跳、定期 Identity sessions/status、严格版本 1 WS 帧、真实 Collaboration 内部发送/已读、每连接 writer/有界队列、1013/1001/1008/1009/4401/4408 等关闭语义。
- **内部契约**：Identity `POST /internal/v1/auth/sessions/status`；Collaboration `GET /internal/v1/rooms/{id}/membership-snapshot`；只接受 Realtime caller，不返回 token/业务库外数据。

## 3. 真实测试与证据

| 证据文件 | 实测结果 |
|---|---|
| [realtime-smoke.txt](realtime-smoke.txt) | 两 Gateway + 单 Router + 真实 Identity/Collaboration：发送收到 `message.persisted`，owner/member 均收到 `message.created`；非成员不收；同 key 同内容原 ACK；异内容 `message_conflict`；ping/pong、read.updated 正常。 |
| [realtime-membership.txt](realtime-membership.txt) | 加入/移除/重入：初始成员收到；晚加入者加入前不收、加入后收；移除后不收；重入后只收新消息（晚加入连接最终 `room_seq=[2,4]`）。 |
| [realtime-security.txt](realtime-security.txt) | 缺票/坏格式 401、未知 query 400、非法 Origin 403 且不消费票据、票据重放 401、未知版本/类型关闭 1008、真实 logout 后 4401（发现约 20.57s）。 |
| [realtime-ticket-expiry.txt](realtime-ticket-expiry.txt) | 新票据可升级（101）；等待 62s 后过期票据被拒（401）。 |
| [realtime-dependencies.txt](realtime-dependencies.txt) | Identity 停机握手 503；Collaboration 停机返回 `dependency_unavailable/retryable=true` 且连接保持；恢复后真实发送与事件路由成功。 |
| [realtime-redis-outage.txt](realtime-redis-outage.txt) | Redis 停机时 WS 升级返回 503，不允许 101。 |
| [realtime-lease-probe.txt](realtime-lease-probe.txt)、[realtime-limits.txt](realtime-limits.txt) | 短租约 3s/心跳 1s：4s 后租约仍存在且消息可路由；2KiB 出站队列超限关闭 1013；带连接 SIGTERM 关闭 1001、进程 exit 0、停止约 0.6s。 |
| [realtime-core-loss.txt](realtime-core-loss.txt) | 真实 Gateway 进程被 SIGKILL：成员连接异常关闭 1006；另一节点 owner 仍收到后续 2 条 `message.created`；被杀死节点的消息不恢复（S5 责任）。 |
| [outbox-faults.txt](outbox-faults.txt) | 两真实 Worker/NATS 停机：旧 claim_generation=1 完成更新被 fencing 拒绝（`outbox_fenced`），租约被另一 Worker 接管；NATS 恢复后发布成功。`max_attempts=1` 行进入 `failed`；未知事件类型立即 `failed` 且不伪造发布。 |
| [dlq-faults.txt](dlq-faults.txt) | 删除真实 DLQ Stream 后毒事件反复重试且不 ACK；恢复 provisioning 后落到 DLQ。记录含 `dlq_version=1/reason/attempts/original_subject/original`，`Nats-Msg-Id=dlq:<event_id>`；最终 attempts=10。 |
| [router-redis-fault.txt](router-redis-fault.txt) | Redis 停机时 Router 读取租约失败：`lease_lookup_failed` 5 次后 `router_retry_exhausted`，不向旧目标发布并转入 DLQ；恢复 Redis 后事件进入 DLQ（attempts=5）。 |
| [realtime-budget.txt](realtime-budget.txt) | 100 次真实票据消费成功 100/100；1/5/10 档各 100 次 WS send 与 100 次 WS read 全部成功、无错误；每个 owner 连接每档观察到全部 100 个 `message.created`；最终 `room_seq=300`。 |
| [realtime-budget-after-fault-injection.txt](realtime-budget-after-fault-injection.txt) | Redis 故障注入后的首次预算运行保留失败分母：票据消费 98/100，2 个 WebSocket 错误来自陈旧业务 Redis transport 的 fail-closed；后续干净重启运行达到 [realtime-budget.txt](realtime-budget.txt) 的 100/100。 |
| [realtime-budget-db.txt](realtime-budget-db.txt)、[terminal-db.txt](terminal-db.txt)、[stream-state-events.txt](stream-state-events.txt)、[stream-state-dlq.txt](stream-state-dlq.txt) | 独立 PostgreSQL：预算房间 last_seq/last_change_seq=300/300、messages=300、Outbox=301 且 301 全部 published；最终 Outbox 为 published=6742、failed=5（2 个发布失败、3 个未知类型）、pending=0（测试故意留下的失败记录）；业务 Stream 6743 条，DLQ 2 条。 |
| [realtime-negative-baseline.txt](realtime-negative-baseline.txt) | 故意断言“消费后票据可重放/未知版本不关闭”的 2 项基线全部失败，退出码 1；真实服务未放宽协议。 |
| [nats-setup.txt](nats-setup.txt) | 最终版本重复运行 setup 幂等：更新两个 Stream 并保留 durable consumer，ready 输出正常。 |
| [redis-acl-state.txt](redis-acl-state.txt) | realtime ACL 可做租约所需命令且跨 namespace 拒绝；health 的 SET 被拒；fixture 原操作仍可用；Gateway 节点索引在无连接时为空。 |
| [s1-graceful-exit.txt](s1-graceful-exit.txt) | S1 真实 SIGTERM 夹具 3 轮 × 3 服务全部 exit 0、OOM=false、每服务 20 个在途 ready 响应，约 460–600ms。 |
| [s1-platform-real-dependencies.txt](s1-platform-real-dependencies.txt)、[s2-auth-regression.txt](s2-auth-regression.txt)、[s3-collaboration-room-regression.txt](s3-collaboration-room-regression.txt)、[s3-collaboration-identity-failure-regression.txt](s3-collaboration-identity-failure-regression.txt) | 最终代码回归：S1 5/5；S2 6/6；S3 room 6/6；S3 Identity 故障 1/1。 |
| [static-checks.txt](static-checks.txt) | `cargo fmt --check`、`cargo build --workspace --locked`、含 integration feature 的全 workspace clippy `-D warnings`、默认 workspace 测试全部 exit 0；新增 Realtime 配置/协议单元测试 7 项、Collaboration Outbox 配置单元测试 2 项通过。 |
| [service-health.txt](service-health.txt)、[resources.txt](resources.txt)、[terminal-containers.txt](terminal-containers.txt) | 四个 HTTP 入口 live/ready 均 200；采集时应用容器 RSS 约 3–10MiB，PG/Redis/NATS 运行健康；测试数据未清空、卷保留。 |

### 真实预算摘要（干净运行）

| 阶段 | 样本 | 成功 | P50 | P95 | P99 |
|---|---:|---:|---:|---:|---:|
| 票据消费握手 | 100 | 100 | 29.602ms | 33.800ms | 35.125ms |
| WS send tier 1 | 100 | 100 | 15.862ms | 31.700ms | 51.720ms |
| WS send tier 5 | 100 | 100 | 14.663ms | 39.091ms | 51.397ms |
| WS send tier 10 | 100 | 100 | 31.202ms | 42.504ms | 52.126ms |
| WS read tier 1 | 100 | 100 | 16.349ms | 20.043ms | 23.125ms |
| WS read tier 5 | 100 | 100 | 16.904ms | 32.393ms | 32.905ms |
| WS read tier 10 | 100 | 100 | 15.616ms | 43.353ms | 44.581ms |

预算中的 `message.created` 计数：每个 owner 连接在 1/5/10 档均观察到 100/100；即测试总发送 300 条消息，Routers 将每条消息投递给该房间当前连接，非成员不收到。独立 PostgreSQL 显示预算房间 300 条消息、301 条 Outbox（1 条 room.created + 300 条 message.created）全部 published。

## 4. 失败分母、环境事件与限制

- 故障/竞态/租约/依赖注入覆盖：Identity 停机、Collaboration 停机、Redis 停机（握手与 Router 租约路径）、NATS 停机、Gateway SIGKILL、Outbox 租约接管、Outbox 最大尝试、DLQ Stream 缺失、票据重放/过期、会话撤销、非法 Origin、未知协议版本、未知事件类型；均保留真实失败或恢复结果。
- 环境事件：一次 Windows 侧长测试批次期间 WSL 空闲自动停止导致本项目容器一起退出，那次输出被丢弃；所有最终文件来自带 WSL 会话保活的重新运行。失败注入后的预算运行有 2/100 握手失败（陈旧 Redis transport 的 fail-closed），已保留为 [realtime-budget-after-fault-injection.txt](realtime-budget-after-fault-injection.txt)，干净重启后 100/100。
- 未发现 mock、内存替身、固定成功结果或伪造 delivered 的路径。Outbox 的 5 条 `failed` 是故意注入的最大尝试/未知事件记录；DLQ 的 2 条是故意注入的毒事件记录（毒事件与 Redis 租约失败重试耗尽）。
- 本阶段不实现 S5 的同步恢复、消息撤回/编辑、`message.updated` 完整路由和 `/v1/sync`，因此 Core NATS 丢失只证明 S4 事实保留/可观察边界，不宣称客户端恢复。慢客户端用受控小队列的字节溢出与 1013 关闭验证；未做超出该边界的长期内核背压容量测试。
- 最终独立验收（未参与实现的新 Subagent）仍在 S7；本报告不把它写成 S4 `passed`。

## 5. 关键入口

- [S4 tasks](../../../../../../openspec/changes/p1-realtime-delivery/tasks.md)、[design](../../../../../../openspec/changes/p1-realtime-delivery/design.md)、[spec](../../../../../../openspec/changes/p1-realtime-delivery/specs/realtime-delivery/spec.md)。
- [服务运行/配置/测试说明](../../../../../../syncwave-rust/README.md)、[Realtime README](../../../../../../syncwave-rust/services/realtime/README.md)、[Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、[Identity README](../../../../../../syncwave-rust/services/identity/README.md)。
- 真实故障夹具：[s4_outbox_faults.sh](../../../../../../syncwave-rust/tests/fixture/s4_outbox_faults.sh)、[s4_dlq_faults.sh](../../../../../../syncwave-rust/tests/fixture/s4_dlq_faults.sh)；真实 WS 脚本见 `syncwave-rust/tests/fixture/realtime_*.mjs`。
