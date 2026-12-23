# 高质量开源 IM 消息投递链路源码复核

日期：2026-12-17；工作区：`C:\Project\开发项目\devSphere`；分支：`refactor`。本文是源码调研与架构复核，没有修改产品代码。星数通过 GitHub API 于 2026-12-17 取得，只作为“千星以上”的筛选门槛，不代表质量/容量保证。源码来自本地已有克隆（`research/repos/`），下列提交为本次阅读的钉住版本。

## 0. 结论摘要

1. **我们把 Outbox Worker 设计成“每 500ms 轮询、取 50 条、逐条 PubAck、每轮后固定休眠”的热路径，是不符合这些项目的做法的。** 500ms 不是 JetStream/NATS 的要求，而是我们自己的 `outbox.rs` 的轮询默认值；它让“实时推送加速路径”在最好的情况下也有约 0.5s 的尾部延迟，单 Worker 理想吞吐上限约 100 events/s。
2. 但 **Outbox 本身不是错误**；它属于可靠事件中继模式。问题在于：这些高星 IM 项目**没有把“PG 事务写消息 + DB Outbox 轮询 + 单 Worker + 单 Router”当作唯一的实时投递主干**。它们大致分成三种模型：
   - **有序通道日志模型**：WuKongIM — 每个 Channel 有单写者/持久化追加日志，提交后做 best-effort 在线投递；无外部 MQ，无 DB Outbox 轮询。
   - **DB-first + 提交后立即发事件/同步恢复**：Mattermost、Zulip、Synapse — 消息先提交到 PostgreSQL，提交后立即在进程内/集群总线/RabbitMQ 触发通知；WS/长轮询丢事件由历史补齐、事件队列重新注册或 `/sync` 从 DB 恢复。没有 DB Outbox 轮询。
4. **因此不能把“LISTEN/NOTIFY/短轮询 + 分区 + 多 Worker + 多 Router”当作最终答案**。那只是把现有桥接层修到不荒谬，可作为迁移步骤，但不能解决“单 DB 写放大、单个 Router、单房间串行、O(N) 串行 Redis fanout、近 30s 的客户端补拉窗口”等根本问题。要支持大规模，需要先冻结目标语义，再在“有序通道日志”或“MQ-first”或“DB-first + 提交后事件 + 快速同步”三条路线中做架构选择。
5. 下一轮如果只允许一个小步，我建议先做“移除固定 500ms 休眠 + 事件驱动唤醒 + 按房间分区”的止血；但设计文档和验收不能把它写成最终架构完成。真正的投递架构应另立 OpenSpec 变更。

## 1. 样本与钉住版本

| 项目 | 类型 | Stars（2026-12-17） | 阅读提交 |
| --- | --- | ---: | --- |
| [WuKongIM/WuKongIM](https://github.com/WuKongIM/WuKongIM) | Go IM 引擎 | 5,058 | `1db90173645ebfb40b038370bf9f81a781072cd4` |
| [mattermost/mattermost](https://github.com/mattermost/mattermost) | Go/TS 团队聊天 | 39,873 | `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` |
| [zulip/zulip](https://github.com/zulip/zulip) | Python/Django 团队聊天 | 26,462 | `03386f8f584a1008ac816459200108138d2b923c` |
| [element-hq/synapse](https://github.com/element-hq/synapse) | Python Matrix homeserver | 4,886 | `6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619` |
| [matrix-org/dendrite](https://github.com/matrix-org/dendrite) | Go Matrix（已归档，NATS 旁证） | 5,606 | `084181332b5c364e2442d3c98522ad8848bc4d36` |

## 3. WuKongIM：每 Channel 单写者 + 持久通道日志，提交后在线投递

**消息写入与 ACK**：

- Gateway 的 `OnSendBatch` 将 SEND 交给消息 usecase 的 `SendBatchEach`，收到每个 item 的 result 后再写对应 SENDACK（`internal/access/gateway/batch.go:24-138`）；协议层不直接写库。
- `internal/usecase/message` 负责权限、会话目录准备和调用 `channelappend`；消息权限/目录/append 的所有权划分见 `internal/usecase/message/FLOW.md`。
- `internal/runtime/channelappend` 负责路由到 Channel authority、每 Channel 单 writer、按序 fenced durable append、item futures；**只有 fresh commit 才拿到 committed envelope**，提交后交给有界 best-effort 投递队列/副作用（`internal/runtime/channelappend/FLOW.md`）。因此 SENDACK 对应的是已提交的有序通道日志结果，而不是 DB 轮询或 MQ enqueue。
- `pkg/channel` 是“多 reactor Channel 日志运行时”：拥有每 Channel 顺序、leader append、durable-quorum commit、follower 拉取复制、committed progress、retention；没有外部 MQ（核心源码未使用 Kafka/Pulsar/RabbitMQ；`go.mod` 使用 `go.etcd.io/raft/v3`）。

**收件人投递**：

- `internal/runtime/channelappend` 在提交成功后生成不可变的 recipient delivery plan，并交给投递运行时；投递是 best-effort，不改变已提交的 SENDACK。
- `internal/runtime/delivery` 是唯一执行 recipient plans 的地方：按 Channel 有界 FIFO、固定 worker 池、按 presence 分组、按 owner 聚合、有界 owner push 和精确重试；Gateway 的 RECVACK 用于 owner-local ACK 跟踪（`internal/runtime/delivery/FLOW.md`）。这不是 MQ 轮询，而是进程内/集群的分区投递 runtime。

**语义结论**：WuKongIM 是这些样本中与“高并发 IM + 每房间顺序 + 可靠 ACK + 提交后快速投递”最接近的模型。它把“有序日志”本身作为消息提交/复制主干，省去 DB Outbox → MQ 的桥接，并用每 Channel 单写者天然保证顺序。代价是实现复杂度高（自研通道日志/复制/持有者迁移），不是简单改一段 Worker。

源码定位：[gateway/batch.go](https://github.com/WuKongIM/WuKongIM/blob/1db90173645ebfb40b038370bf9f81a781072cd4/internal/access/gateway/batch.go#L24-L138)、[channelappend FLOW](https://github.com/WuKongIM/WuKongIM/blob/1db90173645ebfb40b038370bf9f81a781072cd4/internal/runtime/channelappend/FLOW.md)、[delivery FLOW](https://github.com/WuKongIM/WuKongIM/blob/1db90173645ebfb40b038370bf9f81a781072cd4/internal/runtime/delivery/FLOW.md)、[pkg/channel FLOW](https://github.com/WuKongIM/WuKongIM/blob/1db90173645ebfb40b038370bf9f81a781072cd4/pkg/channel/FLOW.md)。

## 4. Mattermost：PostgreSQL 提交后立即广播，没有 Outbox/MQ

- 帖子创建路径先校验、填属性，然后 `Store().Post().Save(...)` 持久化（`server/channels/app/post.go:458`）。
- 成功后 `handlePostEvents`（`post.go:590, 812`）调用 `SendNotifications`；后者构造 `posted` WebSocket 事件（`server/channels/app/notification.go:717-719`）并调用 `a.Publish(message)`（`notification.go:927`）。
- `PlatformService.Publish` 先发本地 Hub，再向集群发送 ClusterMessage；`posted` 等事件被标记为 reliable cluster publish（`server/channels/app/platform/cluster.go:186-213`）。Hub 的 `Broadcast` 把事件投入 4096 槽的广播队列（`web_hub.go:543`），每个连接有发送队列，满时关闭该连接（`web_hub.go:668-687`）。
- 没有数据库 Outbox，也没有用于帖子实时投递的消息队列；数据库是消息事实，WebSocket/集群消息只是加速。离线/丢事件通过 REST 历史/重新连接获取。

源码定位：[post.go](https://github.com/mattermost/mattermost/blob/ce27e4da8945d784d206881b4c2b8a0807f8ec8b/server/channels/app/post.go#L458-L605)、[notification.go](https://github.com/mattermost/mattermost/blob/ce27e4da8945d784d206881b4c2b8a0807f8ec8b/server/channels/app/notification.go#L705-L927)、[cluster.go](https://github.com/mattermost/mattermost/blob/ce27e4da8945d784d206881b4c2b8a0807f8ec8b/server/channels/app/platform/cluster.go#L186-L213)。

## 5. Zulip：PostgreSQL 事务 + RabbitMQ on-commit 通知，Tornado 事件队列

- `do_send_messages` 用 `@transaction.atomic(savepoint=False)` 包裹（`zerver/actions/message_send.py:1209`），在事务内 `Message.objects.bulk_create` 并创建每收件人的 `UserMessage`；事务中的后续步骤通过 `send_event_on_commit` 注册事件（`message_send.py:1557`）。
- `send_event_on_commit` 把事件在事务提交后经 RabbitMQ 送入 Tornado 的通知队列（`zerver/tornado/django_api.py:256,273`），Tornado 侧为每个客户端维护事件队列；没有独立 Outbox 表。
- 客户端通过 `/events` 长轮询，带 `queue_id` 和 `last_event_id`；事件队列默认 10 分钟空闲回收（`zerver/tornado/event_queue.py:45`），之后返回 "BAD_EVENT_QUEUE_ID" 并要求客户端重新注册、重新同步初始状态（`event_queue.py:798` 的 `fetch_events`）。
- 消息事实是 PostgreSQL；RabbitMQ/Tornado 队列是在线/长轮询事件通道，事件丢失/过期由客户端重新注册和同步恢复，而不是由持久 Outbox 保证。

源码定位：[message_send.py](https://github.com/zulip/zulip/blob/03386f8f584a1008ac816459200108138d2b923c/zerver/actions/message_send.py#L1209-L1600)、[django_api.py](https://github.com/zulip/zulip/blob/03386f8f584a1008ac816459200108138d2b923c/zerver/tornado/django_api.py#L256-L290)、[event_queue.py](https://github.com/zulip/zulip/blob/03386f8f584a1008ac816459200108138d2b923c/zerver/tornado/event_queue.py#L45-L48)。

## 6. Synapse：数据库事实、notifier 唤醒 `/sync`、复制流用于 worker

- 消息事件最终通过 `EventPersistenceService.persist_events` 提交到 PostgreSQL；持久化服务按房间事务处理（`synapse/handlers/message.py:2187`，`synapse/storage/controllers/persist_events.py:202,405`）。
- 持久化成功后调用 `notifier.on_new_room_events`，但放在后台任务里执行（`message.py:2214-2220`），不阻塞事件写入结果。
- Notifier 唤醒等待中的 `/sync` 监听者，并通过 replication stream 通知 worker（`synapse/notifier.py:357-441`；`synapse/replication/tcp/streams/events.py:148`）。`/sync` 的数据本身从数据库按 stream token 读取；没有用于客户端实时消息投递的消息队列或 DB Outbox。
- 语义是“数据库事实 + pull/同步恢复”，客户端用 `/sync` 复合 stream token 续传；实时唤醒是加速，不是独立的消息传输真相。

源码定位：[message.py](https://github.com/element-hq/synapse/blob/6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619/synapse/handlers/message.py#L2187-L2220)、[persist_events.py](https://github.com/element-hq/synapse/blob/6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619/synapse/storage/controllers/persist_events.py#L405)、[notifier.py](https://github.com/element-hq/synapse/blob/6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619/synapse/notifier.py#L357-L441)。

## 7. 补充：Dendrite 的 NATS JetStream per-room durable consumer

Dendrite 已归档，但它的 NATS 用法正好回答了“NATS 生产消费是否需要等 500ms”：不需要。

- 源码注释明确：所有输入事件进入一个 NATS JetStream stream；一个 ephemeral headers-only consumer 发现待处理房间，并为活跃房间创建 **per-room durable consumer + room worker goroutine**；每个房间一个 durable consumer/worker，因此房间之间没有 head-of-line blocking（`roomserver/internal/input/input.go:51-68`）。
- 消费 loop 立即绑定/拉取消息，没有 500ms 固定休眠；非活跃房间的 durable consumer 在空闲阈值后可清理（`input.go:98-105`）。
- 该项目的 NATS 事件输出事务边界在早先源码复核中有不足（不能当作 Outbox 事务模板），但其“按房间有序分区 + durable consumer”思想值得参考。NATS JetStream 是本项目可用的分区/唤醒手段，不应把我们的 DB 轮询延迟归罪于 NATS。

源码定位：[dendrite roomserver input.go](https://github.com/matrix-org/dendrite/blob/084181332b5c364e2442d3c98522ad8848bc4d36/roomserver/internal/input/input.go#L45-L105)。

## 8. 横向对比

| 维度 | WuKongIM | Mattermost | Zulip | Synapse | 我们当前 |
| --- | --- | --- | --- | --- | --- |
| 消息事实/首落点 | 每 Channel 追加日志/复制 | PostgreSQL | PostgreSQL 事务 | PostgreSQL | PostgreSQL 事务 |
| 发送 ACK 时机 | durable append/提交后 | DB Save 后 | DB commit 后 | 持久化后 | DB commit 后（正确） |
| 实时加速主干 | Channel 提交后 delivery runtime | 本地 hub + 集群总线 | RabbitMQ on-commit → Tornado | notifier 唤醒 `/sync` | DB Outbox 轮询 500ms → JetStream → 单 Router → Core NATS |
| 收件方顺序 | Channel 单写者/通道日志 | 无 per-room 严格 seq（时间/ID） | 全局消息 ID，无 per-room seq | per-room stream 顺序；sync token | per-room `room_seq`（事务内） |
| 丢失/过期恢复 | 通道日志拉取/同步 | REST 历史/重连补拉 | 事件队列过期重注册 + 重新同步 | `/sync` 从 DB 计算 | 30s 校准/after_change + 重连 |
| 适合借鉴 | 有序通道日志、分区写者、提交后投递 | DB 后立即发布、每连接有界队列 | on-commit 事件、事件队列过期重置、快照+事件重叠 | DB 事实 + sync 恢复、notifier 唤醒 | 仅持久化与 ACK 语义正确 |

**关键观察：**

- 没有样本在消息主链上采用“数据库事务 Outbox + 单个 Worker 每 500ms 轮询 + 单 Router”的组合。
- 所有样本都把“实时通知”定义为加速/可恢复路径，不等待每个终端 ACK；差异在于谁是实时分发主干：MQ、通道日志、集群总线、RabbitMQ 或 sync notifier。
- JetStream/NATS 天然支持事件驱动消费（Dendrite 的 per-room durable consumers）。我们的 500ms 延迟来自 `collaboration::outbox` 的 DB 轮询/固定休眠，不来自 JetStream。

## 9. 对我们链路的判断与建议

### 9.1 明确的错误

- **500ms 固定轮询/休眠**：不是生产 IM 的合理热路径；即使保留 Outbox，也必须事件驱动（LISTEN/NOTIFY、逻辑复制/CDC 或低延迟空闲等待）并去掉每批后的固定 sleep。
- **单 Outbox Worker + 逐条 PubAck**：形成全局串行瓶颈和队列积压风险；在热房间里我们已观测到 outbox pending 峰值，而发送接口不等待它，导致高发送速率与投递积压脱节。
- **单 Router + 每成员串行 Redis 查询 + 每消息成员 HTTP 回源**：大群 fanout 的瓶颈不在 NATS，而在 Router 的串行查找/内存与 HTTP 调用；这会使“500 成员 + 高并发”不可行。
- **实时丢帧后的恢复窗口**：客户端只依赖约 30s 校准/重连/目录刷新触发 after-change；当前 WS `message.created` 的乱序/缺口没有即时检测。实时推送最多是 best-effort，恢复达不到“秒级稳定”。

### 9.2 不建议作为最终方案的“最小修复”

`LISTEN/NOTIFY + 分区 Outbox Worker + 多 Router` 能减轻延迟，但：
- 仍以 PG 行锁和 Outbox 写放大为消息序列化点；单热房间仍串行；
- Outbox 仍需处理与 JetStream 的跨系统提交窗口/重试/顺序；
- Router 的成员/在线查询、Gateway 的 WS 处理、客户端恢复都需要同步改造，否则只是把瓶颈后移；
- 它不改变“实时推送 at-most-once + 30s 补拉”的语义。

**因此我撤回上一轮把它称为“最小改动、最大收益的一项 + 最终方案”的表述**：它是临时止血，不是架构收敛方向。

### 9.3 建议的架构选择（必须先冻结语义与规模）

1. **WuKongIM 路线（最接近高并发 IM，改动最大）**：每房间/Channel 单写者、有序持久日志（可复制/分区），提交后生成 recipient plans，独立投递 runtime 做 fanout；放弃以 DB Outbox 轮询作为实时主干。适合“ PG/PG-like 事务 ACK + per-room 顺序 + 大群 fanout”作为硬要求，但需要新的存储/顺序模型。
3. **Mattermost/Zulip/Synapse 路线（改动最小，语义需接受）**：PostgreSQL 事实 + 提交后立即在进程/集群/RabbitMQ 发送事件，客户端通过历史/重新注册/`/sync` 补齐；没有持久 Outbox。它不保证每个实时事件跨崩溃存活，但主流团队聊天/联邦系统都这样做，且客户端恢复协议更强。若选择这条，必须保证“快照+事件重叠”、可检测缺口，并让客户端快速重新同步。
4. **过渡选项**：保留当前 Outbox 作为临时可靠性桥，但将其改为事件驱动/分区；同时启动第 1 或第 3 条路线的架构设计。不要把过渡选项当作最终方案。

### 9.4 需要产品先给的数字

大规模并发至少要冻结：并发 WebSocket 连接、消息/秒（总量与单热房间）、500 人群在线成员/设备数、发送 persisted ACK P99、接收端实时到达 P99、最大 Outbox/Router 积压、实时丢帧到补拉完成的时限、故障恢复 SLO。没有这些数字和明确的 ACK/实时语义，无法比较上述三条路线。

## 10. 结论

- **“500ms 等一等”肯定不是正确设计**，尤其不能出现在 1:1/群聊的实时投递热路径上。NATS/JetStream 的消费可以立即进行（Dendrite 的 per-room JetStream 实现是直接反例）。
- 高星项目里，没有哪个把“PG Outbox + 固定 500ms 轮询”当作核心投递方案；它们要么让 MQ/通道日志成为实时主干，要么在 DB 提交后立即发事件并依赖强同步恢复。
- 我们当前的强项是 PG 提交与 ACK 语义；弱项是提交后的异步分发和客户端快速收敛。下一步不应只优化 500ms 参数，而应先把投递语义/目标规模冻结，再据此做一次真正的消息投递架构变更。
