# Proposal

> **历史档案说明（2026-12-18，用户单一最终版本指令）**：本 change 属于历史消息主链设计/实现档案；其中 v3/v4 多协议、旧客户端拒绝、旧 token 重置、v1/v2 双版本、旧数据回填/兼容和旧证据迁移要求不再作为当前实现或验收要求。当前唯一最终契约以 `openim-im-parity` 为准；旧版本代码/测试在对应最终化任务中直接替换或删除，不保留两套并存。

## Why

用户 2026-12-17 明确选择把消息投递主链按 OpenIM 的机制整体重构，只替换技术组件：Kafka → **NATS JetStream**、MongoDB → **PostgreSQL**、Redis 保持；发送先进入消息队列，队列确认后返回发送确认，下游消费者分配 Redis 会话序号/缓存并通过 `toPush` 在线推送、通过 `toMongo` 等价的持久化消费者异步写 PostgreSQL。当前实现是“PostgreSQL 事务内同步分配 `room_seq` + 事务 Outbox + 固定 500ms 轮询 Outbox Worker + 单 Router”，2026-12-17 的性能/源码复核证明它不能支撑大规模消息并发热路径：500ms 延迟与 100 events/s 量级的上限来自我们的轮询实现，单 Router 与串行 Redis fanout 会在群消息场景成为瓶颈。用户已审阅 OpenIM 架构对照并授权按此方向修改，详见 [OpenIM 消息链路源码复核](../../../docs/refactor/message-delivery-oss-source-review.md) 与 [消息链路复核记录](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md)。

本变更是**消息存储/顺序/投递语义的 BREAKING 变更**：发送成功不再等于 PostgreSQL 已提交，而是 NATS JetStream 已接收；`room_seq` 由下游 Redis 序号阶段分配，不再在发送事务中生成；PostgreSQL 由发送同步事务变为异步持久化终点；旧 `message.created`/`message.updated` PostgreSQL Outbox 推送链和单 Router 被新流水线取代。它不改变联系人与群业务的归属/权限模型、文件所有权、置顶和表情收藏等非消息状态语义；这些规则继续生效，并在入队前执行必要校验。

## What Changes

- **BREAKING：发送 ACK 语义与协议**：WebSocket 协议升级为 v4。`message.send` 入队成功后返回 `message.accepted`（`message_id`、`client_msg_id`、`room_id`、服务器时间；**不含** `room_seq`），不再返回“数据库已提交”的 `message.persisted`；`room_seq` 由下游序号阶段分配后通过 `message.created` 推送/同步到达。旧 v3 客户端在同一窗口被拒绝。
- **消息接受入口**：Gateway/HTTP 消息命令进入 Collaboration 的消息接受 RPC；先执行鉴权与当前权限/好友/群/禁言/表情收藏/文件资格校验、文件预留（如需）和 Redis 幂等占位；Redis 幂等未命中时还要以 PostgreSQL 只读回查永久幂等键，再发布到 NATS JetStream `to_redis` 等价阶段；只有 JetStream PubAck 成功才返回接受 ACK。发送热路径不再锁房间、不再写消息/房间日志/Outbox，事务内无成功写入。
- **三阶段消息流水线**：按房间哈希分片、每分片按房间有序消费，分别对应 OpenIM 的 `toRedis`、`toPush`、`toMongo`：
  1. 序号/缓存阶段：从 Redis 原子分配会话 `room_seq`，写 Redis 消息缓存与阶段状态，向 `to_push`、`to_persist` 发布带序号的消息；
  2. 推送阶段：新 Push 服务消费 `to_push`，以当前成员快照、ACL 版本、在线租约把 `message.created`/`message.updated` 投给 Gateway（Core NATS 仅用于节点瞬时投递）；
  3. 持久化阶段：新持久化 Worker 消费 `to_persist`，幂等异步写 PostgreSQL `messages`、房间日志/摘要、发送者已读状态；文件引用确认/释放继续通过 Files 引用事件（非消息推送 Outbox）完成。
- **Redis 机制**：按房间原子分配 `room_seq`（Redis 序列/阶段状态）、缓存近期消息、保存发送幂等记录；在线租约继续使用现有 Redis。现有房间的 Redis 序列在部署切换前从 PostgreSQL 现有最大 `room_seq` 播种；新房间创建时初始化序号键；加群/重入的 `join_seq` 与已读回执的合法上界必须取 Redis 当前序号，不能用滞后的 PG `room_seq`。序号键缺失时 fail-closed，不得静默回退或重置；Redis 的持久化/高可用成为生产前置条件。
- **接收方推送与持久化拆分**：新增 JetStream 输入/输出与 `toPush` 消费者；发送 ACK 不等待 Redis 序号、推送或 PostgreSQL。在线推送最多一次，离线/丢帧由客户端同步/补齐恢复；已接受消息不得因下游 Worker 崩溃而永久丢失，必须由 JetStream 保留、重试、DLQ 与幂等处理保证。
- **新 Push 服务**：替换当前单 `realtime-router` 的消息创建推送路径与成员事件缓存更新方式；Push 服务按房间分片、批量解析在线目标，保留 `room_seq > join_seq`、当前 ACL/版本、租约和 fail-closed 语义；保留 Gateway `delivery.node` 传输边界。
- **异步 PostgreSQL 持久化**：持久化 Worker 以房间有序消费者消费 `to_persist`，幂等写消息与房间事件/摘要，将 `messages.room_seq` 作为审计/历史序号；同步游标、`/v1/sync` 的非消息段、已读/群管理、文件引用和现有客户端功能保持可用，但消息在 PG 可见为最终一致。消息历史、文件授予/表情来源等读取必须支持 Redis/PG 读穿，避免在落库前误判消息不存在。
- **消息命令与已读兼容**：撤回的既有用户语义和同步状态维护保留（状态写入同步 PostgreSQL，通知走新 Push 的 `message.updated`）；撤回要求目标消息已经落入 PostgreSQL（仅 Redis 可见的刚接受消息需等待持久化或返回可重试结果），旧 `message.created`/`message.updated` Outbox 行不再产生。已读回执仍由现有读写路径处理，但其合法 `last_read_seq` 上界须取 Redis 当前序号而非滞后的 PG `last_seq`。
- **删除/停用旧消息热链**：停用发送事务中的房间锁、`room_seq` 分配、`message.created` Outbox 写、Outbox Worker 消息发布、Router 消息路由；`collaboration-outbox` 保留用于 Files 引用及非消息房间事件。旧客户端协议和旧 ACK 证据失效。
- **NATS/Redis/部署与迁移**：新增 NATS JetStream 流、按分片 durable consumer、DLQ/ACL 与发布者/消费者身份；新增序号/持久化 Worker 与 Push 服务的镜像/容器、配置和环境变量；提供可重复的序列初始化、切换、旧 Outbox 消息事件清理、旧 Router 退役与回退边界。
- **客户端/同步/兼容**：Web/Electron 适配 v4 的 `message.accepted`、无序号待发态、消息推送/同步后的待发核对、序号缺口检测与快速读取补齐；保留 `message.created`/`message.updated` 帧类型与既有业务字段、`/v1/sync` v4 和群/文件/表情等现有 UI 行为，但创建推送不再提前提供 `change_cursor`（它属于持久化后的 `room_events`，由同步返回）。消息被接受但在 PG 尚未落库期间的发送者/接收者可见性由 Redis 读穿与推送覆盖，最终由持久化补齐；不允许永久静默丢消息。
- **权限与并发线性化**：消息准入权限在入队前对当前只读快照校验，发送不再占用房间行锁；已被接受到队列的消息不会因随后发生的禁言/踢人/退群/好友解除而撤销。Push 以当前有效成员快照和 `join_seq` 过滤并保留版本门槛；未入队请求若在撤销提交后才校验则拒绝。并发下的合法结果由“准入快照 + Redis 序号顺序”定义，验收必须覆盖这一新线性化点，而不再断言 PG 房间锁下的旧时序。
- **验证与验收重做**：上述消息路径的旧验收（PG 提交后 persisted ACK、Outbox/Router 推送、单房间锁顺序）不再适用；本变更须另行冻结并执行真实 NATS JetStream/Redis/PostgreSQL/Gateway/Web 的端到端、并发、故障、重启、顺序、幂等、迁移与性能预算，最终由未参与实现的新独立 Agent 复核。

### 非目标

- 不把离线推送/APNs/FCM/DND/通知中心作为本变更交付；OpenIM 的 `toOfflinePush` 路径不新增到本范围。
- 不重写好友/联系人、群资料/成员权限模型、会话置顶、Files 授权模型或表情收藏语义；只做与消息新顺序/缓存/持久化模型直接相关的适配。
- 不实现消息编辑；消息撤回保留既有产品语义，但通知走新 Push 服务。
- 不实现生产级多地域/多集群部署；本变更冻结并验证单套项目内的真实组件、分片与故障恢复，生产 HA 拓扑需后续容量/部署验收。
- 不引入 Kafka、MongoDB 或第二套消息队列；NATS JetStream 是唯一消息队列组件。

## Capabilities

### New Capabilities

- `message-delivery-pipeline`: NATS JetStream 三阶段 OpenIM 同构消息投递、Redis 序号/缓存/幂等、在线 Push、异步 PostgreSQL 持久化、分片顺序、重试/DLQ、故障语义与扩展性。
- `message-client-contract`: WebSocket v4 `message.accepted` 发送确认、无序号待发态、发送/撤回/已读帧协议、客户端待发核对、序号缺口读取与同步兼容。
- `message-feature-integration`: 入队前权限/好友/群/禁言/表情/文件资格校验、文件引用生命周期、撤回/已读兼容、Redis/PG 读穿、`join_seq`/房间序号边界、旧 Outbox/Router 退役与迁移。

### Modified Capabilities

无（本仓库没有 `openspec/specs/` 主规格；本变更的规格是新的消息链路事实来源，并明确取代既有 `p1-collaboration-message`、`p1-realtime-delivery`、`p1-sync-recovery` 以及 Files/Stickers/G2 中关于“发送事务内生成 room_seq、PG 提交后 persisted ACK、message.created Outbox/Router 推送”的旧要求。旧变更的其它业务要求继续有效）。

## Impact

- **服务/二进制**：`collaboration-server` 新增消息接受入口与 NATS 发布/Redis 幂等；新增 `collaboration-msgtransfer`（toRedis 等价：序号/缓存/分叉）、`collaboration-msgpersist`（toMongo 等价：异步 PostgreSQL）、`realtime-push`（toPush 消费者，替换 `realtime-router`）、`collaboration-message-seq-init`（一次性序号播种）；`collaboration-outbox` 保留但不能发布消息推送事件；`realtime-gateway` 与协议 v4；Web/Electron 客户端/测试大量更新。
- **外部/基础设施**：NATS JetStream 新 streams、subjects、durable consumers、DLQ、ACL、凭据与部署脚本；Redis 新键族、序列初始化、持久化/高可用要求；PostgreSQL 异步写入/约简同步事务；文件引用事件与既有 Outbox 兼容。
- **契约/证据**：`message.persisted`、发送 ACK 含 `room_seq`、WS v3、PG 事务内房间锁/Outbox 消息、Router 消费消息、`message.created` Outbox 等旧合同被取代；既有性能/最终验收证据对本消息主链不再有效，需要新变更的验收计划、测试、预算与最终独立验收。既有非消息功能回归仍需保持并重新跑真实 Electron/服务测试。
- **兼容风险**：无外部生产部署；本项目 dev 数据/旧消息需要序列初始化与切换。接受 ACK 后 Redis/NATS/PG 任一阶段故障可能导致“已确认但暂不可见”，必须以 JetStream 保留、重试、读穿、同步、DLQ 和对账消化；Redis 序列丧失可能造成序号回退/重复，需在设计和验收中给出明确恢复边界。
