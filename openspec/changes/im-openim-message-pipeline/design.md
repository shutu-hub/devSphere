# Design

> **历史档案说明（2026-12-18，用户单一最终版本指令）**：本文件是历史消息主链设计档案；其中 v3/v4/v5 多版本、旧协议拒绝/兼容、旧 token reset、内部事件 v1/v2 双版本、请求指纹 v1/v2 和旧数据回填要求不再作为当前要求。当前唯一最终契约与实现要求以 `openim-im-parity` 为准；旧版本代码/测试在对应最终化任务中直接替换或删除，不保留两套并存。

## Context

本设计落实 proposal.md 的 OpenIM 同构消息主链，动机与范围以 proposal.md、三个 capability spec 为准。本设计原稿冻结时的消息热路径事实是：Gateway/HTTP 调用 Collaboration 的 `send_message`，在单个 PostgreSQL 事务中锁定房间、分配 `room_seq`、写 `messages`、`room_events`、发送者已读和 `message.created` Outbox，提交后才返回带 `room_seq` 的 ACK；Outbox Worker 固定频率轮询，经 `SYNCWAVE_COLLABORATION_EVENTS`、单 `realtime-router`、Core NATS 节点投递和 Redis 租约完成在线推送。该时点前端通过 HTTP 接受入口发送，WS 主要用于接收 v3 事件；NATS setup 工具已创建旧事件流和 `realtime-router` durable consumer。此后由 openim-im-parity 任务 2.x/3.1–3.7 引入的 v5 客户端、消息 Options/处置、metadata/请求指纹 v2、64 KiB 内容和内部事件 schema 2 见下一节“扩展对齐”，不要将原稿 v3/v4 事实当成当前客户端的最终契约。

已有实现约束：消息表以 `(room_id, room_seq)` 与 `(room_id, sender_id, client_msg_id)` 唯一，`request_hash` 为既有请求指纹，无外键；现有 Files 引用、Sticker 收藏、群成员 `join_seq`、`/v1/sync` 的 `room_events` 和 `room.last_change_seq` 都依赖当前发送事务产生的事实；Rust 服务使用 SQLx/runtime role，禁止跨服务数据库访问。当前 OpenSpec config context 中的“PostgreSQL 提交后才能 persisted ACK、Redis 仅派生状态、消息事件由 Outbox/Router 推送”等旧消息主链硬约束由本变更按用户明确指示取代；Apply 必须同时更新受影响的权威文档与主规格，不能只在代码里偏离文档。

本变更的对象是**新消息创建**及其消费者、发送确认、在线推送和异步持久化；撤回、已读、成员边界、历史/文件读取等只做与消息序号和可见性直接相关的适配。旧消息和旧验收证据保留为历史，但不再证明新主链。

## 扩展对齐（openim-im-parity 任务 3.8，2026-12-18）

本设计原稿冻结时只有 v4 客户端、单一 content 请求指纹和“所有已接受消息最终持久化”的断言。任务 3.1–3.7 及 openim-im-parity 2.x/3.8 在保持本设计服务端接受、Redis 序号、JetStream 分阶段和异步 PostgreSQL 语义的前提下扩展了消息主链。下面的取代映射与更新后的 Decisions、三个 capability spec、[旧验收计划](../../../docs/engineering/openim-message-pipeline-acceptance-plan.md) 共同构成当前对齐版本；旧 `proposal.md`/`tasks.md` 中的 v4 条目保留为历史，不标记为 v5 通过，失效清单见 [EVIDENCE-INVALIDATION](../../../docs/engineering/evidence/openim-im-parity/phase0/20261217/EVIDENCE-INVALIDATION.md)。

### 已实现、受测的扩展（截至任务 3.7）

- 任务 3.1/0008：Collaboration `messages` 增加 sender metadata、11 键 Options、请求指纹版本、8 KiB→当前 64 KiB 内容上限及搜索任务/流式终态表；以显式迁移应用。
- 任务 3.2/3.3：冻结 11 个 OpenIM Options 的缺失键语义、服务端重算、24 个用户消息组合与 8 个通知策略矩阵；客户端只允许提供少量 metadata 声明；新请求使用 v2 请求指纹，旧 v1 行/记录继续兼容。
- 任务 3.4：`to_redis` 在分叉前按 OpenIM 四桶处置分类；无历史/仅在线/Typing 消息不分配 `room_seq`、不写缓存、不发布 `to_persist`，只向 `to_push` 发布 `message.ephemeral` 并清理 accepted marker。
- 任务 3.5：真实 `realtime-push` 消费 `message.ephemeral`、校验 server metadata/Options 和 `is_sender_sync`，按当前 active 成员过滤；真实双 Gateway v5 E2E 验证 created/ephemeral 与成员过滤。
- 任务 3.6：`collaboration-msgpersist` 只持久化历史/持久 `message.created`，在事务内写入扩展 metadata/Options/指纹、`message_search_tasks` 意图、房间摘要、`room_events`、发送者已读和文件引用 Outbox；错误路由的非历史 Options 进入 DLQ。
- 任务 3.7：当前内部消息事件生产者使用信封 `schema_version=2`，`message_transfer`、`message_persist` 与 `realtime-push` 同时接受 v1/v2；隔离真实 NATS 的 broker 停止/重启、重投、切换与数据对账通过。
- 任务 2.1/2.2：WS v5 子协议/帧契约已冻结，真实 Gateway v5 握手和 v4 拒绝已验证；任务 2.3 的完整发送 metadata/客户端路径、任务 2.4/2.5 的 `/v1/sync` v5 与任务 2.6–2.8/11.x 的完整客户端仍由 openim-im-parity 继续完成。

### 旧断言到当前合同的取代映射

| 旧设计/规格断言 | 当前对齐合同 |
|---|---|
| WS v4、v3 拒绝、`message.persisted` 缺席、发送 ACK 无 `room_seq` | 保留队列接受/无序号/无 persisted 语义；版本升级为 v5，v4/v3 均拒绝；完整 v5 客户端/同步任务归 openim-im-parity 2.3–2.8/11.x。 |
| “所有已接受消息最终持久化” | 按处置到达终点：历史/持久消息最终持久化；临时/仅在线消息只到 `to_push` 的 `message.ephemeral`，不进入历史/搜索/未读/PostgreSQL；不得静默丢失已接受事件。持久消息原断言保留。 |
| 请求指纹 `SHA-256(content_type NUL content)` | v1 旧公式和旧行兼容保留；新发送使用覆盖 metadata/语义的 v2 指纹（v1/v2 双版本核对）。 |
| 内部事件信封 `schema_version=1` | 当前生产者输出 v2，消费者接受 v1/v2、其他版本 fail-closed；旧 Outbox 信封与 DLQ 包装版本独立不变。 |
| D10“不改业务表结构”、消息 8 KiB 上限 | 任务 3.1/0008 以显式前向迁移增加 metadata/Options/指纹列、64 KiB 内容约束和搜索/流式表；后续表结构变化仍须显式迁移。搜索/流式 worker/内容类型由 openim-im-parity 8.x 后续完成。 |
| v4 `message.created`/`message.updated` 帧字段 | v5 `message.created` 含 `metadata`、无 `change_cursor`；新增无序号/无版本的 `message.ephemeral`；`message.updated` 保持撤回字段。客户端/帧契约由 2.1/2.2 冻结且仍需 2.3/2.8/11.x 完整接入。 |
| 所有 accepted 消息可经读穿/历史/同步恢复 | 读穿、`after_seq`、同步和历史只适用于历史/持久的已接受消息；临时消息无历史/同步恢复路径。`/v1/sync` 目标为 v5（2.4/2.5）。 |
| 所有文件/Sticker 消息在 accepted 后都有读穿/确认/释放 | 历史/持久文件/Sticker 消息保留该断言；临时文件/Sticker 的完整预留/确认/释放与读穿生命周期仍由 openim-im-parity 8.1/8.2/10.5 后续定义和验收。 |
| Push 只接受 created/updated 并按 `room_seq > join_seq` 过滤 | v5 Push 增加 `message.ephemeral`（只按当前 active 成员过滤，无序号/version/change_cursor）、server metadata/Options/`is_sender_sync` 校验；历史/持久 created/updated 仍按既有成员版本/join_seq 过滤。 |
| 搜索、离线推送、编辑、流式属于本 change 非目标 | 本 change 仍不交付这些能力；`openim-im-parity` 8.3/8.8/8.9/8.11–8.15/9.x 后续扩展；任务 3.6 只写入搜索任务意图。 |

### 所有权与验收边界

- 本 change 的服务端 pipeline 语义任务（接受、Redis 幂等/序号、JetStream 顺序、Push、异步 PG、读穿、同步边界）仍由本 change 剩余任务和最终验收承担；但依赖 v4 的客户端/同步任务被 openim-im-parity 2.x/11.x 取代，原任务保持历史且不标记为完成。
- openim-im-parity 2.x/3.x/11.x 拥有 v5 客户端/同步实现、消息 Options/metadata 扩展、搜索/流式/新内容类型和完整 v5 证据；本文件不把其任务或组件级证据当作本 change 的最终验收。
- 详细请求/契约证据见 [WS v5 契约](../../../docs/engineering/openim-ws-v5-protocol-contract.md)、[Options/处置契约](../../../docs/engineering/openim-message-options-disposition-contract.md)、[指纹 v2 契约](../../../docs/engineering/openim-message-fingerprint-v2-contract.md)、[分发契约](../../../docs/engineering/openim-message-dispatch-contract.md)、[Push 契约](../../../docs/engineering/openim-realtime-ephemeral-push-contract.md)、[持久化契约](../../../docs/engineering/openim-message-persist-contract.md) 和 [事件切换契约](../../../docs/engineering/openim-message-event-cutover-contract.md)。

## Goals / Non-Goals

**Goals:**

- 建立 `toRedis`、`toPush`、`toPersist` 三个持久、可重试、按房间有序的消息阶段；发送确认只等待 JetStream 接受。
- 保留房间内序号、发送幂等、权限/文件/表情资格和推送可见性，明确新的并发线性化点和可见性边界。
- 在 Redis 暂失步、下游 Worker 重启、重复投递、NATS/Redis/PostgreSQL 中断时，以可观测、可恢复失败边界处理，不静默丢消息或重号。
- 用真实 NATS JetStream、Redis、PostgreSQL、Files、Gateway、Web/Electron 完成端到端、故障、迁移与性能验收，并明确旧证据失效。

**Non-Goals:**

- 不引入离线推送（APNs/FCM/厂商通道）、通知中心、消息编辑、Social、搜索、RTC 或生产级多地域部署。
- 不在本变更交付生产 HA 拓扑；但本地/验收必须使用真实 NATS、Redis（启用 AOF 的现状）与 PostgreSQL，并验证明确的单节点恢复边界。
- 不复刻 Kafka 的自动 keyed partition 再均衡；以显式房间分片和部署分片所有权代替，并记录差异。
- 不改变参考 Web 客户端的既有 HTTP 接受传输；Gateway 的 v5 WS 发送路径由 openim-im-parity 2.3/11.x 在新的 v5 契约中继续实现和验证。若产品要求参考 Web 改为 WS 发送，另立变更并补 Electron IPC 请求关联与客户端测试。
- 不以脚本旁路改变消息、房间、文件等业务表结构；必须新增的索引/约束走显式 SQL 迁移、runtime/migrator 分权和无外键基线。任务 3.1/0008 的 metadata/Options/指纹/搜索与流式表由 openim-im-parity 以显式迁移应用；本 change 未完成时点的“原设计预计无需新增表/列”不再作为当前事实，见 D10 和扩展对齐。

## Decisions

### D1：发送只以 JetStream 接受为确认，阶段以独立持久流承载

采用三个 JetStream stream：`SYNCWAVE_MESSAGE_TO_REDIS`、`SYNCWAVE_MESSAGE_TO_PUSH`、`SYNCWAVE_MESSAGE_TO_PERSIST`，subject 为 `events.message.to_redis.<shard>`、`events.message.to_push.<shard>`、`events.message.to_persist.<shard>`。发送接受在 Collaboration 服务内完成鉴权、权限快照、文件预留、Redis 幂等，然后以 await PubAck 的 JetStream publish 写入 `to_redis`；只有 PubAck 成功才向发送方返回 `message.accepted`（HTTP 等价响应不含 `room_seq`）。

- 理由：直接对应 OpenIM 的 Kafka 入队即成功，且把 500ms 轮询延迟移出热链。
- 替代方案：继续在发送事务内分配序号、提交后 ACK；这会让发送继续依赖房间行锁和 PostgreSQL 可用性，不能满足用户已确认的方向。
- 流使用 WorkQueue retention、`DiscardPolicy::New`、文件存储和持久 durable consumer；容量满时拒绝新写入而不是静默淘汰。旧 Limits 流和固定 500ms 轮询保留用于非消息事件（Files 引用、房间/成员事件）。

### D2：房间序号由 `toRedis` 等价阶段在 Redis 分配

API 接受时不分配 `room_seq`；`collaboration-msgtransfer` 在消费 `to_redis` 时先按服务端 Options 做处置分类，再对历史/持久消息按房间原子分配 Redis 单调序号、写入 Redis 消息缓存，并以同一 `room_seq` 发布到 `to_push` 与 `to_persist`。发送方通过后续 `message.created` 推送或同步得到序号。临时/仅在线消息不进入该序号线性化点：不分配序号、不写缓存、不发布 `to_persist`，只在 `to_push` 发布 `message.ephemeral`。对历史/持久消息，`join_seq`、已读上界、当前房间序号以 Redis 序号为准，PG `rooms.last_seq` 是持久化投影而不是实时上界；临时消息不适用这些序号边界。

- 理由：对应用户指定的 OpenIM `toRedis`/Redis seq 路径；现有房间在切换时从 PG 已持久化最大值播种，新房间在创建时初始化。
- 替代方案：API 接受时在 Redis 预分配序号。这样会让 ACK 可带序号，但偏离用户确认的 Redis 阶段边界；本设计不接受该替代。
- 结果：历史/持久消息的 `room_seq` 线性化点是 `toRedis` 消费顺序；不要求房间锁在 API 接受时串行化。队列顺序、序号唯一性与不倒退是跨阶段合同（见 spec `message-delivery-pipeline`）。临时消息只共享分类/在线发布阶段，没有序号线性化。

### D3：幂等由 Redis 快路径加 PostgreSQL 永久事实共同保证

发送幂等键仍是 `(room_id, sender_id, client_msg_id)`，请求指纹带版本：旧 v1 记录/行继续以 `SHA-256(content_type NUL content)` 和旧 metadata 默认条件核对；任务 3.3 后新发送使用覆盖 content 及影响语义客户端 metadata/选项的 v2 指纹（见 [请求指纹 v2 契约](../../../docs/engineering/openim-message-fingerprint-v2-contract.md)）。Redis 保存 pending/accepted 及领取租约，用于并发重复抑制、快速重放、进行中检测和下游事件去重；只有 Redis 未命中时回查 PostgreSQL 已持久化消息（唯一索引），保证 Redis 状态清理/过期后仍返回原接受身份。PostgreSQL 现有唯一约束是最终冲突防线。

- 理由：保留现有产品幂等能力，同时不把每个新消息写成 PG 事务；Redis 只承担快路径与在途状态，PG 是已落库消息的永久事实。
- 替代方案：仅 Redis TTL 幂等会在长重试窗口产生重复消息；仅 PG 幂等会把每次新发送都变成数据库原子竞争。二者都不选。
- 幂等状态在持久化完成后由持久化 Worker 清理/缩短 TTL；API 在领取记录消失时必须回查 PG，否则会破坏已持久化消息的重放语义。
- 幂等记录/表行携带 `request_fingerprint_version`。重试按版本重算并比较：旧 v1 行只在旧 metadata 默认且 v1 hash 一致时返回原身份，新发送不同 metadata/语义选项产生 v2 指纹冲突；不能把升级后的元数据变化当成同一请求。

### D4：v5 协议、发送 ACK 与消息 Options/metadata 合同

WS 升级到 `syncwave.ws.v5`，v4/v3 被拒绝。保留原 v4 设计新增的队列确认语义：`message.accepted` 只带 `message_id`、`room_id`、`client_msg_id`、`created_at`，不带 `room_seq`；不发送 `message.persisted`；`message.created` 不含 `change_cursor`，`message.updated` 仍带变更游标；HTTP 接受响应保持同等字段。v5 扩展 `message.send` 的可选客户端 metadata、服务端重算的 11 个 Options 与 server metadata、无序号/无版本的 `message.ephemeral`；创建/ephemeral 帧的 data 必须包含 metadata，完整字段以 [WS v5 协议契约](../../../docs/engineering/openim-ws-v5-protocol-contract.md) 和 [Options/处置契约](../../../docs/engineering/openim-message-options-disposition-contract.md) 为准。`/v1/sync` v5 的目标契约与 token 重置由 openim-im-parity 2.4/2.5 负责，本 change 不自行定义第二套同步协议。

- 理由：发送端不能等待序号阶段；确认必须表达队列接受而不是 PG 提交。创建帧的 change cursor 在异步持久化前不存在，伪造/占位会误导客户端。新增消息类型/选项、临时消息和 presence/stream 扩展需要与严格 v4 帧明确分离，因此采用有意 BREAKING 的 v5。
- 替代方案：保留 v4 或 v3 和 `message.persisted`；它会向旧客户端承诺不存在的事实，也承载不了新 Options/ephemeral 语义，排除。
- 完整 v5 `message.send` metadata/接受路径、客户端/Web/Electron 升级、节点投递和 v5 证据仍由 openim-im-parity 2.3–2.8/11.x 完成；参考 Web 的发送传输是否从 HTTP 切换到 WS 仍按 v5 客户端的后续设计决定。旧的 v4 客户端/同步证据不得作为 v5 通过证据。

### D5：Push 服务独立于旧 Outbox/Router 事件链

新增 `realtime-push` 消费 `to_push`，替换旧 `realtime-router`。它不读取业务数据库，使用 Collaboration `membership-snapshot` 内部接口的带版本成员快照、现有 Redis 在线租约与 `delivery.node.<node>` Core NATS 投递边界；成员快照采用有界陈旧缓存（默认/冻结上限沿用 5 秒），版本必须不低于消息事件的 `room_acl_version`。对 `message.created`/`message.updated`，成员必须为当前 active 且满足 `room_seq > join_seq`；对 `message.ephemeral`，只要求当前 active，不应用 `join_seq` 序号边界。旧 `room.member.changed`/`room.created` Outbox 事件不再被该服务消费；Push 不以事件驱动失效，而以 TTL + 版本门槛限制陈旧窗口。

- 理由：解耦消息流水线与旧事件流，使推送消费者按房间分片独立扩展；成员变更事件与消息事件分属不同流时，跨流顺序不可依赖，有界快照比伪精确事件更容易验证。
- 替代方案：继续让单 Router 消费旧 Outbox；仍有热链延迟和串行 fanout，排除。
- 替代方案：每次消息都回源 `membership-snapshot`；成本过高且引入 HTTP 雪崩，排除。5 秒最大陈旧是显式取舍，验收要覆盖移除、重入与新增成员。
- 任务 3.5/3.7 后，Push 消费内部事件 schema v1/v2（当前 producer 输出 v2）；对 `message.created`/`message.ephemeral` 必须校验 server metadata/11 Options 与事件类型一致、按 `is_sender_sync` 过滤发送者，并输出 v5 帧（created/ephemeral 含 metadata；created 无 change_cursor，ephemeral 无 room_seq/message_version/change_cursor）；`typing` 只能走 ephemeral，`stream` 不得走 ephemeral。未知 schema/版本/事件或 Options 不一致进入毒事件/DLQ。
- Push 不写业务库、不建立 Inbox；对在线投递失败采用有界重试和持久 DLQ；历史/持久消息最终可由客户端同步/历史补齐，临时消息没有历史/同步回退。JetStream 的 Push 输入保留 fail-closed 的版本与租约校验。

### D6：`toPersist` 等价 Worker 是异步 PostgreSQL 写入者

新增 `collaboration-msgpersist` 消费 `to_persist`，在 Collaboration 数据库 runtime role 下按分片/房间顺序提交本地事务。它只持久化历史/持久的 `message.created`（内部事件 schema v1/v2 输入，当前 producer 输出 v2）；事务保持与旧发送提交等价的持久事实，并写入任务 3.1/3.3 的 sender metadata、11 Options、请求指纹版本、内容上限校验等扩展字段：`messages`、`rooms.last_seq/last_change_seq/last_activity_at`、`room_events`、发送者已读、文件引用确认/释放 Outbox，以及任务 3.6 的 `message_search_tasks` upsert 意图。它不再写 `message.created`/`message.updated` Outbox；错误路由的非历史/非持久 Options 事件在写任何数据库行前进入 DLQ。它只在提交成功后确认输入，重复事件幂等，事务内无外部网络调用；内容按当前 64 KiB 全局上限验证。

- 对历史/持久消息，`toRedis` Worker 必须先成功发布 `to_push`、再发布 `to_persist` 并均等待 PubAck，然后确认 `to_redis`。这保证“消息已落 PG”蕴含“其 `message.created` 已在 `to_push` 流中”，从而撤回通知不可能早于创建通知进入同一分片；推送失败时不应先发布持久化事件。临时消息只发布 `to_push` 的 `message.ephemeral`，不经过该持久化顺序。
- 持久化 Worker 在事务内锁定房间行并验证 `event.room_seq == rooms.last_seq + 1`；序号不连续时不得跳过、覆盖或推进游标，而是保留事件重试/等待。PG 行锁只用于异步持久化顺序和其他房间写事务的一致性，不再位于发送 ACK 路径。
- 房间在异步持久化前失效时仍保存已接受历史，但文件引用事件改为释放（Files Worker 对已释放/不存在的引用必须幂等 no-op），不再向任何成员推送。
- 持久化提交后尽力删除 Redis 的 prepare/cache/id 映射，并将幂等记录 TTL 缩短到持久化后宽限期；清理失败不改变已提交事实，TTL 兜底。`prepare` 必须覆盖“输入已在处理但未持久化”的崩溃窗口，不能无限期保存全部已落库消息。
- 搜索投影/worker/API 与流式/新增内容类型不在本设计当前已实现范围：本阶段只持久化 `message_search_tasks` 意图，后续由 openim-im-parity 8.8/8.9/8.11–8.15/8.18 扩展并验收。

### D7：撤回保持既有同步状态语义，通知走新 Push

撤回继续由 Collaboration 在 PostgreSQL 本地事务中完成：成员/发送者/可见性检查、消息版本更新、房间变更日志、文件引用释放 Outbox。旧 `message.updated` Outbox 行不再产生。提交后生成新的 `event_id`，直接向 `to_push` 的房间分片发布 `message.updated` 通知（事件带 `room_seq`、版本、`change_cursor`、`room_acl_version`、撤回者/时间）；任务 3.7 后新的内部 `message.updated` 事件使用信封 schema 2，Push 同时接受 v1/v2 并生成 v5 `message.updated` 帧。通知发布失败不回滚已提交状态；客户端由 `/v1/sync` v5 收敛。撤回目标必须已在 PG；若只在 Redis/send 在途，则返回稳定的可重试 `message_pending_persistence`，不得提前声称撤回成功。临时/仅在线消息没有持久事实，不走该撤回路径。该同步命令不经过 `to_redis`/`to_persist`，对应 OpenIM 中撤回状态同步更新、通知通过消息队列/推送异步传播的形态。

### D8：历史、读取和同步边界

- `GET /v1/rooms/{id}/messages`（`before_seq`/`after_seq` 与最新页）对未持久化的历史/持久消息使用 Redis 缓存读穿，对已持久化消息使用 PostgreSQL；两者按 `room_seq` 合并、按 `join_seq` 和成员权限过滤，去重后保持原响应形状。临时/仅在线消息没有房间序号，MUST NOT 出现在历史、`after_seq`、同步或搜索中。`/v1/sync` v5（openim-im-parity 2.4/2.5 负责实现/token 重置；旧 v4 token 失效）的 `after_change`、控制/目录页从 PG 持久化状态读取，消息在该路径可见的时间可以晚于发送接受/在线推送。
- 文件授权/来源表情/文件引用 verify 等按消息 ID 的授权读取采用同一读穿与安全拒绝规则，且当前仅对历史/持久消息承诺完整读穿/确认/释放：PG 命中即用 PG；仅 Redis 命中时使用缓存事实；若无法确认已接受消息是否存在，不得把“PG 没有行”判成不存在而拒绝合法授权或释放文件引用。临时文件/Sticker 消息的完整 Files 生命周期仍由 openim-im-parity 8.1/8.2/10.5 后续定义与验收。
- 客户端在 v5 下对历史/持久消息按 `room_seq` 检测缺口并用 `after_seq` 读穿补齐；临时消息无序号、不进入缺口检测。`/v1/sync` v5 的校准、连接/同步重置和代际清理由新增能力任务保持；本 change 不将 v4 客户端/同步证据当作 v5 证据。

### D9：分片采用显式房间哈希与静态所有权

消息事件、seq 阶段、Push、持久化统一使用稳定的房间哈希分片（建议 FNV-1a 64 对十进制房间 ID，模 `SYNCWAVE_MESSAGE_SHARDS`，默认 16，部署统一配置）；同一房间全部阶段沿用同一分片。每个阶段每个分片有一个 durable pull consumer，同一分片同时只允许一个活跃 Worker；一个 Worker 可并发拥有多个分片，扩容通过为新增 Worker 分配互不相交的分片集合或提高分片数实现。为避免误配置产生两个并行消费者，Worker 启动与心跳必须用 Redis `syncwave:message:owner:{stage}:{shard}`（值为 worker/instance、TTL + 心跳续租）登记分片所有权；发现已有不同活跃所有者时必须拒绝处理该分片并报错，失去续租/所有权时停止拉取。NATS JetStream 没有 Kafka 式 key partition/自动 consumer-group 再均衡；本变更不宣称自动接管/自动再均衡，扩容靠显式分片集合配置和部署编排，静态所有权 + 登记冲突防护是此组件差异下的顺序保障。

### D10：业务表结构扩展走显式迁移，序号播种与旧链切换分离

本设计原稿预计此 change 不需要新增 PostgreSQL 表或列；但 openim-im-parity 任务 3.1/0008 已在受控窗口以显式前向迁移增加消息 metadata/Options/请求指纹列、64 KiB 内容上限、`message_search_tasks` 以及搜索/流式相关表，并在所有权下由任务 3.3 应用。该扩展不改变本设计“不得在消息热路径创建隐藏表、不得跨服务库访问、不得用脚本旁路 schema”的原则；后续搜索文档/投影、流式终态、会话/群和对象存储字段由 openim-im-parity 各自任务用新迁移、runtime/migrator 分权和无外键基线实现。当前本 change 尚未完成的服务端任务仍负责 Redis 序号播种、旧消息 Outbox/Router 退役和切换验证；v5 客户端/同步的升级验证由 openim-im-parity 2.x/11.x 接管。

## 组件与拓扑

| 组件 | 归属 | 输入 | 输出/副作用 |
|---|---|---|---|
| `realtime-gateway` | Realtime | WS v5 客户端帧 | 调用 Collaboration 内部接受 RPC；发送 `message.accepted`/v5 推送帧（含 `message.created`/`message.updated`/`message.ephemeral`）；Core NATS 订阅 `delivery.node.<node>` |
| Collaboration server（现有 `collaboration-server`） | Collaboration | HTTP 消息接受/撤回/已读、Gateway 内部 RPC | 权限快照、Files 预留、Redis 幂等、JetStream 发布；撤回/已读的 PG 事务；同步/历史读取 |
| `collaboration-msgtransfer` | Collaboration Worker | `SYNCWAVE_MESSAGE_TO_REDIS` 分片 consumer（internal event schema v1/v2） | 先做 Options 分类；临时消息只发布 `message.ephemeral` 到 `to_push`；历史/持久消息写 Redis 序号/prepare/cache 并向 `to_push`、`to_persist` 发布带序号 `message.created` |
| `realtime-push` | Realtime Worker | `SYNCWAVE_MESSAGE_TO_PUSH` 分片 consumer（schema v1/v2） | active 成员快照/ACL/join_seq 过滤（临时消息只按当前 active 成员）；metadata/Options/`is_sender_sync` 校验；发送 v5 帧到 `delivery.node.<node>` |
| `collaboration-msgpersist` | Collaboration Worker | `SYNCWAVE_MESSAGE_TO_PERSIST` 分片 consumer（只接受历史/持久 `message.created`） | PostgreSQL 本地事务（metadata/Options/搜索任务/`room_events`/摘要/已读/文件引用 Outbox）、Redis 清理；拒绝非历史 Options |
| `collaboration-outbox` | Collaboration Worker | PG `outbox_events` | 继续发布 Files 引用及非消息房间/成员事件；不再发布消息推送事件 |
| `collaboration-message-seq-init` | Collaboration 一次性命令 | PostgreSQL 房间/消息 | 切换时 Redis 序号播种与验证 |
| `realtime-router` | Realtime Worker | 旧 `SYNCWAVE_COLLABORATION_EVENTS` | 切换后退役；不再投递消息 |
| Web/Electron | 客户端 | HTTP 接受响应、v5 WS 推送、`/v1/sync` v5（目标契约） | 待发核对、v5 解析、ephemeral 边界、已读/撤回、缺口补齐；完整 v5 接入由 openim-im-parity 2.3–2.8/11.x 完成 |

所有持久 Worker 使用各自角色凭据；Collaboration 服务/Worker 只访问 Collaboration PostgreSQL、共享 Redis 和授权的 NATS stream；Realtime Push 只访问 Collaboration 内部快照、Redis 在线租约与分片所有权键、Core NATS 和授权的 toPush stream，不访问业务数据库。NATS Core 仅用于 `delivery.node` 瞬时投递；`$JS.ACK`、业务流量和 stream/consumer 管理均使用 JetStream。

## NATS JetStream 资源

下表是初版冻结拓扑；所有业务组件共享同一 shard 数配置，部署脚本和 setup 工具使用同一公式：

| Stream | Subjects | 起始消费者（每 shard） | 保留/丢弃 | 关键消费参数 |
|---|---|---|---|---|
| `SYNCWAVE_MESSAGE_TO_REDIS` | `events.message.to_redis.>` | `message-seq-<shard>` pull durable | WorkQueue；`DiscardPolicy::New`；7d/容量受限；文件存储 | explicit ack；`ack_wait=30s`；`max_ack_pending=1`；有效消息不因重试耗尽丢弃；首次创建可 `DeliverPolicy::All` |
| `SYNCWAVE_MESSAGE_TO_PUSH` | `events.message.to_push.>` | `message-push-<shard>` pull durable | WorkQueue；New；7d/容量受限 | explicit ack；`ack_wait=30s`；`max_ack_pending=1`；有界重试后 DLQ |
| `SYNCWAVE_MESSAGE_TO_PERSIST` | `events.message.to_persist.>` | `message-persist-<shard>` pull durable | WorkQueue；New；7d/容量受限 | explicit ack；`ack_wait=30s`；`max_ack_pending=1`；有效消息不因重试耗尽丢弃 |
| `SYNCWAVE_MESSAGE_DLQ` | `events.message.dlq.>` | 无业务消费（运维重放工具读取） | 容量受限；保留失败原因与可重放载荷 | DLQ 必须先写入再确认原事件 |

- `Nats-Msg-Id`：`message.accepted`/`message.created`/`message.ephemeral` 使用 `message_id`；`message.updated` 使用新 `event_id`。JetStream duplicate window 先沿用 120s；跨更长时间窗口的一致性靠 Redis prepare/幂等与 PG 唯一约束，而不是宣称无限去重。
- 任务 3.4–3.7 后，`to_redis` 同时承载随后按 Options 分类为历史/持久或临时的 `message.accepted`；`to_push` 承载 `message.created`/`message.ephemeral`/`message.updated`；`to_persist` 只承载历史/持久 `message.created`。当前内部信封 producer 写 schema 2，消费者同时接受 v1/v2；`message.ephemeral` 没有 `room_seq`/`message_version`/`change_cursor`。流名、分片 key、WorkQueue 保留与容量策略保持不变。
- 初版流限制建议 256 MiB/消息阶段、128 MiB/DLQ、单消息 256 KiB、7 天 max age；验收前必须确认部署的 `nats.conf` `max_file_store` 能容纳所有流（当前 compose 全局值不足时上调），并在验收计划冻结实际值。容量/保留参数不是生产容量承诺；超出保留或消费者长期缺失导致的消息老化必须被监控并作为运维失败处理。
- Worker 启动时必须验证其目标分片 consumer 已存在；业务服务绝不隐式创建 stream/consumer。`max_ack_pending=1` 与一次只处理一条（或有序批且确认前沿一致）是顺序保证的组成，不因追求吞吐而改成可能乱序的并发确认。
- `to_push` 最大重试/确认失败由冻结配置限定，超限并在确认无法投递时先 DLQ 再 ack；`to_redis`/`to_persist` 对有效消息不设“重试耗尽即成功/丢弃”，只在结构/约束判定为毒输入时先写 DLQ。
- 队列保留上限与容量、旧消息年龄、consumer absent/积压须有可观测指标与告警；新发送在流满时失败并返回可重试依赖错误是正确的背压，不是静默丢消息。

### NATS 凭据与 ACL

不能复用 Gateway/Outbox 的宽权限凭据；建议新增以下逻辑用户，各凭据只拥有最小范围（stream/consumer API 权限必须覆盖固定 stream 和 consumer 名，禁止任意 stream 创建/删除）：

| NATS 用户 | 发布 | 消费/订阅 |
|---|---|---|
| `message-api`（Collaboration server） | `events.message.to_redis.>`；撤回通知 `events.message.to_push.>` | `_INBOX.>`（JS PubAck）；所需固定 stream info |
| `message-seq` | `events.message.to_push.>`、`events.message.to_persist.>`、`events.message.dlq.>` | `SYNCWAVE_MESSAGE_TO_REDIS` 下固定 `message-seq-<shard>` consumer 的 pull/ack 权限；固定 stream info |
| `message-persist` | `events.message.dlq.>` | `SYNCWAVE_MESSAGE_TO_PERSIST` 下固定 `message-persist-<shard>` consumer 的 pull/ack 权限；固定 stream info |
| `realtime-push` | `delivery.node.>`、`events.message.dlq.>` | `_INBOX.>`；`SYNCWAVE_MESSAGE_TO_PUSH` 下固定 `message-push-<shard>` consumer 的 pull/ack 权限；固定 stream info |

Gateway 保持现有 `realtime` 用户的 `delivery.node.>` 订阅；Outbox 继续使用独立 `outbox` 用户。上面的消费者 API 权限和实际 async-nats JS publish 所需的 `$JS.API.*` 权限必须在实现时用真实 NATS 验证，不能仅据猜测放通 `events.>`。

## Redis 键族与状态

采用以下键族（均为字符串/哈希/JSON，具体值在实现冻结；所有键归属 Collaboration 服务）：

| 键 | 内容 | TTL/清理 |
|---|---|---|
| `syncwave:message:room:{room_id}:seq` | 当前已分配的最大房间序号（单调整数） | 无 TTL；缺失即 fail-closed；只有播种或受控初始化可建立 |
| `syncwave:message:room:{room_id}:msg:{room_seq}` | 已接受/近期消息缓存（完整序号、消息事实、内容、版本、文件引用） | 默认安全 TTL 24h；持久化提交后由持久化 Worker 尽力删除 |
| `syncwave:message:id:{message_id}` | `{room_id, room_seq}` 索引 | 与缓存同生命周期/安全 TTL |
| `syncwave:message:prepare:{message_id}` | 序号阶段幂等记录（room_id、room_seq、event_id、状态） | 默认安全 TTL 7d；持久化提交后尽力删除 |
| `syncwave:message:idem:{room_id}:{sender_id}:{client_msg_id}` | 幂等状态、请求指纹、message_id/event_id/created_at、领取 token/领取到期、持久化标记 | 未持久化安全 TTL 7d；持久化后缩短为宽限 TTL（如 5m），并由 PG 永久回查接管 |
| `syncwave:message:owner:{stage}:{shard}` | 分片所有者登记（worker/instance + 过期时间） | TTL + 心跳续租；冲突启动/失去所有权必须暴露并停止拉取；不用于自动再均衡 |
| `syncwave:realtime:*` | 既有在线租约/用户/节点索引 | 由 Realtime 现有机制管理 |

- 序号分配用 Lua 原子完成“检查 prepare → 若缺失则 `INCR room seq` 并写 prepare”；在写缓存后才允许发布下游。`prepare` 存在时重试复用序号，绝不重复 INCR。序列键缺失、类型错误或房间键与请求不一致必须报一致性错误，不能 fallback 到 PG 值。Redis 需启用 AOF/复制/备份；若序列数据丢失且无法恢复，系统 fail-closed，由恢复流程从备份/受控重建取得序号，绝不自动重用旧序号。
- 新房间创建在生成 `room_id` 后、提交 PG 房间事务前初始化其序号键为 0（Redis 失败则房间创建失败；PG 失败留下无害空键）；所有创建路径（直接/群聊）都要覆盖。现有房间在切换前运行 `collaboration-message-seq-init`：停止旧发送后，以 `max(rooms.last_seq, max(messages.room_seq))` 播种，缺失键建立、已有键低于该值时报告错误。运行时缺失序号键不自动播种。
- 被服务端 Options 分类为临时/仅在线的消息可以使用接受时的幂等/领取与 accepted 标记，但 MUST NOT 分配 `room_seq`、写序号键/prepare/消息缓存/message_id 索引，也不创建序号或进入 `toPersist` 清理。临时路径只依赖 `to_push` 发布与 accepted 标记清理（见任务 3.4/3.7 契约与证据）。
- API 幂等记录状态：
  - 读取：accepted + 指纹一致 → 返回原接受确认；accepted + 指纹不同 → `message_conflict`。除此之外（claimed/ready/领取已过期/记录不存在）都以 PostgreSQL 唯一索引回查：命中同指纹返回原接受身份，命中异指纹冲突，未命中才继续。这样 Redis 状态清理或被丢失时，已持久化消息仍永久幂等，且处于进行中的原请求一旦已落 PG 不会被误判为可重新发布。
  - 记录有 `claimed`（只取得 message_id/event_id/created_at，未完成准入/文件预留）与 `ready`（权限快照与文件预留已完成、等待入队）两个未接受阶段；领取有效时重复请求得到可重试 `message_in_progress`；领取过期时，`claimed` 允许重新校验后接管，`ready` 允许直接复用已验证意图继续发布。`ready` 接管不因后续权限变化撤销原已验证的接受意图；文件引用仍按同一 message_id 幂等语义处理。接管、重试与原始请求并发发布同一 message_id 时，由 JetStream Nats-Msg-Id、序号 prepare 与下游幂等吸收重复。
  - 新请求用 Lua `SET NX` 建立 `claimed` + 领取 token；`claimed` 阶段权限/文件预留失败时按 token 删除/释放，不发布；成功后写 `ready`；NATS 发布失败保留 `ready` 且不返回成功；PubAck 成功后以 token CAS 写 accepted。原始请求不能在失去 token 后覆盖接管者状态。
  - 持久化提交后清理/缩短 Redis 状态的竞态：API 最终 CAS 时必须能处理“记录已被清理但 PG 已有行”，回查 PG 后返回接受身份；PG 回查优先级高于重新入队。
- 值容量：缓存只保存必要消息事实，不存文件字节；缓存/幂等清理不应发生在 PG 事务内。Redis 命令与键模式必须由新 Redis 用户（如 `collaboration-message`）最小授权；`EVAL`/`EVALSHA` 仍需键模式权限，验收要验证不能读写其他服务前缀。
- 分片所有权键同时被 seq/persist/push 三类 Worker 读写。Push 的专用 Worker 凭据需要 `syncwave:message:owner:*` 与 `syncwave:realtime:*`，Gateway 既有 `realtime` 用户不得被开放 message 前缀；领取/续租使用 token CAS，TTL 和心跳须覆盖 GC/重启窗口。

## 消息事件契约

任务 3.7 后，新流水线使用独立于旧 Outbox schema v2 的事件信封 `MessageEnvelope`，当前生产者写 `schema_version=2`，任务 3.3–3.6 旧生产者/切换前排队事件为 `schema_version=1`；消费路径接受 v1/v2，其他版本 fail-closed。旧 v1 缺少 metadata/client_flags/request_fingerprint_version 时按既有 legacy 默认处理。旧 Collaboration Outbox 信封（schema 2）与 DLQ 包装（message_worker `schema_version=1` / Push `dlq_version=1`）是独立格式，不随本信封切换；详见 [事件切换契约](../../../docs/engineering/openim-message-event-cutover-contract.md)。

```
{
  "schema_version": 2,
  "event_id": "<Snowflake>",
  "event_type": "message.accepted | message.created | message.ephemeral | message.updated",
  "occurred_at": "<RFC3339>",
  "trace_id": "<opaque trace>",
  "data": { ... }
}
```

- `message.accepted`（`to_redis` 输入，发送接受时生成）：`message_id`、`room_id`、`sender_id`、`client_msg_id`、`request_hash`、`content_type`、`content`、`created_at`、`room_acl_version`、`sender_membership_epoch`、`request_fingerprint_version`、`client_flags`、`metadata`。`metadata` 含 server `sender_platform`、规范化 11 键 `options` 以及协议字段。
- `message.created`（历史/持久消息的 `to_push`/`to_persist` 输出）：同 `message.accepted` 扩展字段，再加入 `room_seq`、`message_version=1`。`toPush` 与 `toPersist` 使用同一个 `message_id`、`event_id`、`room_seq`、`created_at`；`message.created` 只由已决定持久/历史处置的消息产生。
- `message.ephemeral`（临时/仅在线消息的 `to_push` 输出）：保留 accepted 的 `message_id`、`room_id`、`sender_id`、`client_msg_id`、`request_hash`、`content_type`、`content`、`created_at`、`room_acl_version`、`sender_membership_epoch`、`request_fingerprint_version`、`client_flags`、`metadata`，以及同一 `event_id`；不包含 `room_seq`、`message_version`、`change_cursor`，不发布到 `to_persist`。
- `message.updated`（撤回通知，直接到 `to_push`）：`message_id`、`room_id`、`room_seq`、`message_version`、`change_cursor`、`room_acl_version`、`recalled_at`、`recalled_by`；同样由当前 producer 写 schema 2。
- 事件正文只包含消息内容/文件 ID、必要的 server metadata/Options 和审计字段，不得加入文件字节、跨服务元数据副本或其他事实。当前内容上限为 64 KiB（任务 3.1/0008）；消息内容加上 metadata/JSON 编码后仍须满足内部事件/流消息大小预算，NATS 256 KiB `max_message_size` 下的最大内容+metadata 组合是任务 3.9 必须复核的边界。NATS header 只携带发送者身份/追迹所需的低基数信息与 `Nats-Msg-Id`；禁止把正文/敏感信息放 header 或日志。
- `message.created` 的 WS 推送 data **不包含** `change_cursor`；该游标由 PG `room_events` 持久化产生并只经同步查询返回。`message.updated` 的撤回状态同步写 PG，因此保留该字段；`message.ephemeral` 不包含序号、版本和 `change_cursor`。

## 发送接受详细流程

入口：`POST /internal/v1/rooms/{room_id}/messages`（Gateway 内部调用）、public HTTP 消息接受入口，均进入同一个 Collaboration 接受操作；HTTP 与 WS 的确认字段只在传输包装上不同。`message.send` 发送帧的 version 为 5；客户端 metadata 和 server Options 合同见 [WS v5 契约](../../../docs/engineering/openim-ws-v5-protocol-contract.md)/[Options 契约](../../../docs/engineering/openim-message-options-disposition-contract.md)。

1. 校验 `client_msg_id`、内容类型/内容格式、metadata/@ 形状及当前 64 KiB 内容上限；冻结并校验客户端允许的 metadata 声明，按服务端内容种类/私聊与通知策略重算 11 个 Options；计算带版本的不可变请求指纹（v2；旧记录按 v1 兼容）；拒绝未知类型/超限内容/非法 metadata、@ 或选项组合；生成/复用 `message_id`、`event_id` 与服务器 `created_at`。
2. Redis 幂等快路径：已 accepted 且指纹一致 → 返回原接受确认（无 Files/入队）；指纹不同 → `message_conflict`；其余状态先做 PostgreSQL 唯一键回查：同指纹返回原接受身份，异指纹冲突。
3. 若 PG 未命中：记录不存在则建立 `claimed` 领取；记录领取有效则返回可重试 `message_in_progress`；领取过期则 `claimed` 重新校验、`ready` 直接复用已完成的准入/文件预留意图继续发布（接管使用新 token，保留原 message_id/event_id/created_at）。原始请求失去 token 后不得覆盖接管者状态。并发领取者按同一规则处理。
4. 对需要校验的请求，在只读 PostgreSQL 快照中检查：房间 active、发送者在该 epoch 活跃、未被单独禁言/群全体禁言、单聊好友门禁、Sticker 发送资格；捕获 `room_acl_version`、`sender_membership_epoch`。不获取房间写锁，不使用发送事务写表。校验失败且本请求仍持有 token 时释放 `claimed`，不发布。
5. 文件类消息在通过前置资格检查后调用 Files reserve（使用同一 `message_id`、owner/ready/用途规则）；reserve 失败返回既有依赖/资格错误，不发布消息队列，并按 token 释放 `claimed` 领取。校验与文件预留均成功后将记录写为 `ready`。
6. 以 JetStream publish 向房间分片 `events.message.to_redis.<shard>` 发布 schema 2 `message.accepted`（含 metadata/client_flags/请求指纹版本），`Nats-Msg-Id=message_id`，等待 PubAck；禁止 Core NATS fallback。失败/超时保持 `ready`、返回可重试错误，不返回接受成功。
7. 取得 PubAck 后以领取 token CAS 写 accepted；若记录已被持久化清理，则回查 PG，存在即返回接受身份。返回接受确认。

幂等失败、权限失败、文件失败、NATS 失败都不得留下“被接受”状态。已经被接受到队列的消息不因后续权限/群变化取消；Push 侧按当前成员快照/版本过滤（历史/持久消息还按 `room_seq > join_seq`；临时消息只按当前 active 成员，见 spec `message-feature-integration`）。发送接受不在 PG 事务中成功写入任何消息/房间/Outbox 事实；PG 只发生只读幂等/权限查询。服务端重算的 11 个 Options 决定后续是历史/持久还是临时/仅在线终点；本流程的发送接受本身不返回 disposition/`room_seq`。文件类消息的 Files reserve 当前对所有文件类型发生；若随后按 Options 进入临时路径，其完整预留/确认/释放生命周期仍按 openim-im-parity 8.1/8.2/10.5 后续补齐。

## `toRedis` 等价阶段

`collaboration-msgtransfer` 每个分片一个有序任务：

1. 校验内部事件信封 `schema_version` 为 1/2、`event_type`、subject/分片哈希及字段；未知信封版本、类型、错误 metadata/Options 等毒事件先持久 DLQ 后 ack。有效事件依赖暂时失败不按毒输入处理。
2. 按服务端 Options 做四桶处置分类（见 `message-delivery-pipeline` spec 与 [Options/处置契约](../../../docs/engineering/openim-message-options-disposition-contract.md)）。分类为临时/仅在线的有效 accepted：
   - 不分配 `room_seq`、不写序号/prepare/消息缓存/message_id 索引、不发布 `to_persist`；
   - 使用输入 `event_id` 组装 `message.ephemeral`（保留 `message_id`/`room_id`/`sender_id`/`client_msg_id`/请求指纹/内容/metadata/server Options），发布到 `to_push` 并等待 PubAck；
   - 该 PubAck 成功后清理 accepted 读穿标记并确认输入；任何失败保留输入重试。不得伪造序号、历史、搜索、未读或持久化记录。
3. 对历史/持久有效 accepted：若 `prepare` 存在，复用 `room_seq`；否则执行 Redis Lua：检查序号键存在 → 缺失 fail-closed → `INCR` → 写 prepare（复用/生成 `event_id`）。`event_id` 使用 `message.accepted` 输入已带的值，不重新生成。
4. 组装 schema 2 `message.created`（含 `room_seq`/`message_version=1`/metadata/Options/请求指纹）；写房间消息缓存与 message_id 索引，TTL 安全上限。写缓存失败不发布下游；重试时补写。
5. 向 `to_push` **先**发布并等待 PubAck，再向 `to_persist` 发布并等待 PubAck；`Nats-Msg-Id=message_id`。先推后持久化是撤回通知顺序的前提：只要历史/持久消息已落 PG，它的创建事件必然已进入 toPush。临时消息跳过此持久化顺序。
6. 历史/持久分支的两个 PubAck 成功后确认输入（建议 double-ack，至少确保 ack 发出且失败不错误推进）；临时分支在 `message.ephemeral` PubAck 后确认。任一路径失败则 NAK/重试；不重新分配序号、不清理错误状态。
7. 重复输入/重复输出：已有序号不变；下游按 message_id/room_seq 幂等。命令不删除 prepare/cache；由 `toPersist` 在提交后清理。若下游发布成功但输入未确认，重试只会重复幂等下游事件。

Redis/依赖失败、序号键缺失（仅历史/持久分支读取序号时）不是“毒消息”；消费者保持输入/重试并暴露告警。临时/仅在线分支不得读取或要求房间序号键。顺序模式下不得在处理 N 失败时提前消费并确认同房间/同分片的 N+1；`max_ack_pending=1` 和串行处理是硬要求。若准备记录因清理/TTL 不存在而收到同一 message_id 的迟到重投，系统依赖事件去重/PG 幂等与幂等回查识别，不能在任何情况下重新分配并推送第二个房间序号。

## Push 服务（`realtime-push`）

1. 每分片按顺序拉取 `toPush` 事件，校验事件信封 schema v1/v2、`message.created`/`message.updated`/`message.ephemeral`、subject/shard 与字段、server metadata/11 Options 与事件类型一致性；未知版本/类型、`typing` 走 created、`stream` 走 ephemeral、created/ephemeral metadata/Options 不一致等毒事件进入 DLQ。
2. 解析成员：按 room_id 读本地带 TTL 的 `membership-snapshot`；快照版本必须满足 `acl_version >= event.data.room_acl_version`。版本不足时刷新一次；仍不满足或请求失败则 fail-closed（不向任何未通过版本门槛的目标发布）。成员集合仅取 active 成员。缓存最大陈旧 5 秒（设计冻结基线；实现可配置，但不能增大用于验收）。对 `message.ephemeral` 只要求当前 active 成员，不应用 `room_seq > join_seq`；对历史/持久 created/updated 保留 active + 序号边界。
3. 对历史/持久 created/updated 过滤 `event.data.room_seq > member.join_seq`；新的成员不收到早于/等于其 join 边界的内容；重入按新 epoch 的 join_seq。临时消息没有序号，不参与该过滤。
4. 按成员读取 Redis 在线设备租约（按用户批量/并行以减少 N+1，单次事件内失败时不能部分发布尚未确认权限的目标；对失败目标启用一致的重试决策），得到 `(node_id, connection_id, user_id, device_id, session_id)` 目标组。
5. 构造 v5 帧：`message.created` data 为 message_id/room_id/room_seq/sender_id/client_msg_id/message_version/content_type/content/created_at/room_acl_version/metadata（不含 change_cursor）；`message.ephemeral` data 为 message_id/room_id/sender_id/client_msg_id/content_type/content/created_at/room_acl_version/metadata（不含 room_seq/message_version/change_cursor）；`message.updated` data 按现有字段含 change_cursor，event_id 取输入事件。按 server metadata 的 `is_sender_sync=false` 从 created/ephemeral 目标中移除发送者；按 node 分组，以 Core NATS `delivery.node.<node_id>` 投递 NodeDelivery 结构；Gateway 校验 node/session/version 后才写入客户端队列。
6. 无在线目标时确认事件；有目标时在 Core NATS publish 后按冻结尝试上限确认。Core NATS 发布失败/成员或租约读取暂时失败可 NAK/重试；超限后写持久 DLQ 再 ACK。Push 不等待设备 ACK；在线轨迹可能是 at-most-once，历史/持久消息漏投由客户端同步/历史补齐，临时消息没有历史/同步回退，不得伪造持久消息。
7. Push 不写业务库/Redis 消息键，不消费旧 Collaboration 事件流。旧 `realtime-router` 和旧消息事件消费者退役。

## 持久化 Worker（`collaboration-msgpersist`）

按分片顺序消费 `to_persist`，每次处理一条有效历史/持久 `message.created`（内部事件 schema v1/v2；当前 producer v2）：

1. 校验事件版本/类型/分片及 Options；对非历史/非持久或 `is_history != is_persistent` 的错误路由事件先进入持久 DLQ，不写任何数据库行。准备 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 唯一的工作进程 ID（只用于生成文件引用 Outbox event ID，不能与 Collaboration server/其他 Worker 冲突）。
2. `BEGIN`，按既有锁顺序锁定房间行；检查房间存在。检查同 message_id、同 `(room_id,sender_id,client_msg_id)` 和同 `(room_id,room_seq)` 的幂等事实；已有相同消息/指纹时幂等提交/确认。冲突（同键不同指纹、同序号不同消息）不得覆盖，走 poison/告警路径。
3. 断言 `room_seq == rooms.last_seq + 1`；收到更早重复消息按幂等处理，收到未来序号则保持输入等待/重试，不跳过当前房间的缺号。
4. 插入 `messages`（复用阶段 `created_at`、`request_hash`、request/版本 1 等既有列，并写入 sender_platform、11 Options、at_user_id_list/at_all/attached_info/ex/offline_push_info/client_format_version、request_fingerprint_version 等 0008 扩展列；内容按 64 KiB 上限校验），更新房间 `last_seq`、`last_change_seq = last_change_seq + 1`、`last_activity_at = GREATEST(last_activity_at, created_at)`；插入对应 `room_events`（`message.created`、message_id、version=1），并在同一事务写入 `message_search_tasks(message_id, message_version=1, operation='upsert')`（任务 3.6，主键冲突幂等）。更新发送者 `last_read_seq`（仅当该成员仍是事件携带的 active `membership_epoch`）。
5. 若历史/持久消息含文件引用：房间 active 时写 `file.reference.confirmed` Outbox，房间已失效时写 `file.reference.released` Outbox；无需再写 `message.created`/`message.updated` Outbox。事务内不调用 Files/NATS/Redis。
6. 提交。提交后尽力执行 Redis 清理：删除 prepare、缓存、message_id 索引；把已持久化幂等记录缩短到宽限期（或按实现清理）。清理失败仅记录指标，TTL 和 PG 永久回查兜底。
7. double-ack 输入；若提交已成功而 ack 丢失，重放走幂等检查。

持久化提交后 `/v1/sync` v5 才把该历史/持久消息作为持久化变化提供；推送已经在更早阶段发生。`rooms.last_seq` 仍是 PG 摘要，不代表 Redis 当前最大序号；读取/已读/新成员边界用 Redis 当前序号。持久化 Worker 可批处理但必须维持每房间确认前沿/事务顺序，不引入乱序；临时/仅在线消息不进入此 worker。

## 撤回、已读与成员边界适配

- **撤回**：保留现有 HTTP 入口与返回 `MessageView` 合同；在房间/成员权限、可见性与发送者校验下锁定房间和消息，写消息版本、`room_events`、文件引用释放 Outbox，提交后向 `to_push` 发布 schema 2 `message.updated`，Push 输出 v5 `message.updated` 帧。不再写 `message.updated` Outbox。通知发布失败不回滚事务；客户端经 `/v1/sync` v5 恢复。消息不在 PG 但 Redis 显示已接受时返回可重试 `message_pending_persistence`；不得从缓存路径绕过持久化而声称撤回成功。临时/仅在线消息没有持久事实，不能通过此撤回路径取得成功。撤回通知必须在创建通知之后进入同分片（历史/持久路径先发布 toPush 再发布 toPersist 的规则保证）。
- **已读**：`update_read` 从 Redis 读取房间当前序号作为上界；校验成员 epoch、单调性、不越界后按原 PG 锁路径写 `room_members.last_read_seq`。Redis 缺失/不可用 fail-closed。发送者持久化时的已读推进与旧事务等价。临时/仅在线消息无房间序号，不参与已读上界或推进。
- **房间创建**：所有创建路径在提交 PG 前以 `room_id` 初始化 Redis 序号为 0；Redis 失败则该次创建失败（空 seq 键无害）。创建时的 owner/初始成员 `join_seq=0`。
- **加入/重入**：成员插入/重入时以其执行期间的 Redis 当前序号作为 `join_seq`（建议在进入 PG 写事务前读取，事务内仍复验权限与成员状态；不在 PG 事务中调用网络）；Redis 不可用/键缺失则 fail-closed。历史/持久消息可见性由 `room_seq > join_seq` 决定；接受顺序不等于序号顺序时按本新线性化点处理；临时消息不参与该序号可见性。
- **成员事件**：`room.member.changed` 等非消息 Outbox 可继续生成，但旧 Router 退居不再消费；Push 的成员版本新鲜度由快照 TTL 约束。若后续需要事件驱动失效，另立变更，不在当前任务中隐式添加。

## 读穿、同步与性能边界

**历史（`list_messages`）**：在一个读取快照中取活跃成员/join_seq、房间持久化 `last_seq`/`last_change_seq` 与 Redis 当前序号；PG 返回 `seq <= rooms.last_seq` 的已持久化行，Redis 缓存补入 `rooms.last_seq < seq <= redis_current` 的已接受历史/持久行；按查询边界（before/after）与 `join_seq` 过滤，按 `room_seq` 合并、截断/计算 `has_more`。响应形状、变更 token 语义保持。临时/仅在线消息没有房间序号，不进入历史/读穿。缓存高于持久化前缀的行不进入同步 `room_events`，只能经历史/推送读穿。Redis 不可用或序号键缺失时该读取路径 fail-closed（可重试依赖错误），不能返回可能漏掉在途消息的“完整”历史页。

**按消息 ID 读取**（文件 grant、Sticker 来源、Files verify、内部授权）：先查询 PostgreSQL 持久化事实；未命中再按 message_id 查 Redis 索引/缓存，并用 PG 的当前 room active/member/join_seq 和缓存消息事实校验。当前本设计的完整读穿/确认承诺适用于历史/持久消息：已持久化消息不依赖 Redis 读穿；未持久化的授权/可见性结论必须与持久化后一致。若需要判断是否在途而 Redis 不可用，不得以“PG 无行”判定不可见/不存在；撤回/授权路径返回可重试或安全拒绝，Files verify 不得释放可能属于在途消息的引用。文件类临时消息的完整预留/确认/释放与读穿生命周期由 openim-im-parity 8.1/8.2/10.5 后续定义，本设计不将其记为已完成。

**同步**：`/v1/sync` v5（任务 2.4/2.5 的目标契约；v4 token 必须被 reset/失效）继续以 PostgreSQL 的 `room_events/rooms/members` 为源，持久化 Worker 的提交与既有变更序号保证续扫/不透明游标有效。历史/持久消息在 PG 提交前不会进入该路径，临时消息永远不进入该路径。客户端必须在推送缺失时依赖 v5 同步/历史补齐；缺口检测只在可确认的连续上界上触发 `after_seq` 补齐，不能以一次同步结果宣布在途消息永久不存在。房间摘要/`last_seq`、未读计数等持久化视图允许最终一致；实时 UI 可用推送的序号更新本地摘要。

**读穿性能**：新增/改变的读取 SQL 需对代表性数据做 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；Redis 读取按批量/管道方式限制往返，不对每个消息串行发一条命令。正常单用户读写不得自动触发全量同步或补偿；仅持久/明确恢复动作使用重试/补齐。

## WebSocket v5 与客户端 v5

任务 3.8 后本设计以 [WS v5 协议契约](../../../docs/engineering/openim-ws-v5-protocol-contract.md) 为准；v4/v3 子协议与帧被拒绝。服务端消息帧版本 5：

| 帧 | 关键字段 |
|---|---|
| `connection.ready` | `version=5`、connection_id、user_id、server_time |
| `message.accepted`（仅 WS 发送） | `request_id`、`message_id`、`room_id`、`client_msg_id`、`created_at`、`server_time`；**无** `room_seq` |
| `message.created` | `event_id`；data：message_id、room_id、room_seq、sender_id、client_msg_id、message_version、content_type、content、created_at、room_acl_version、metadata；**无** `change_cursor` |
| `message.ephemeral` | `event_id`；data：message_id、room_id、sender_id、client_msg_id、content_type、content、created_at、room_acl_version、metadata；**无** `room_seq`/`message_version`/`change_cursor` |
| `message.updated` | event_id；data：message_id、room_id、room_seq、message_version、change_cursor、room_acl_version、recalled_at、recalled_by |
| `read.updated` / `error` / `pong` | version=5；error 保持 code/message/retryable/request_id |

HTTP 接受成功响应仍为 `message_id`、`room_id`、`client_msg_id`、`created_at`，不含 `room_seq`；v4/v3 子协议/帧和 `message.persisted` 拒绝。错误码沿用 v5 契约中的 `message_in_progress`、`message_queue_unavailable`、`message_state_unavailable`、`message_pending_persistence`、`invalid_option`、`invalid_mention` 等低基数重试/永久分类；retryable=true 的发送结果不得被客户端当成最终失败，永久拒绝也不得被当成可重试。`message.ephemeral`/presence/stream 的完整客户端语义见 v5 契约与 openim-im-parity 2.3/4.7/8.x/11.x，本设计只更新本消息链路涉及的 message 帧。

客户端（历史/持久与临时消息的边界见 spec `message-client-contract`）：

- `PendingAck` 去掉 `room_seq`，保留 `messageId`、`createdAt`；对历史/持久消息，待发记录仅在官方消息（`message.created` 或 v5 同步/历史同 `client_msg_id` 的结果）到达时按 `client_msg_id` 核对删除。接受确认只把状态改为“已入队/已接受”，不直接产生正式有序消息。临时/仅在线消息没有持久官方结果，按 `message.ephemeral` 与接受确认的客户端边界处理，不得等待 `message.created` 作为永久待发。
- HTTP 接受发送和 Gateway `message.send` v5 走同一接受操作；错误重试使用相同 `client_msg_id`/指纹，事务未知结果保持可重试。Web/Electron 的协议解析器、子协议握手和真实入口升级到 v5 由 openim-im-parity 2.3/2.6–2.8/11.x 完成；旧 v3/v4 本地待发记录迁移到可核对/可安全清理状态，不静默丢弃已入队结果。
- 客户端解析 v5 `message.created` 时不得要求 `change_cursor`；`message.ephemeral` 不被写入历史/搜索/未读/连续序号。解析器对 version/帧/metadata 字段严格校验，v3/v4 混合版本 fail-closed。
- 历史/持久消息遇到乱序/缺口时按 `room_seq` 调用 `after_seq` 读穿；`after_seq` 可返回尚未持久化的历史/持久消息。临时消息不参与缺口补齐；同步目标为 `/v1/sync` v5 重置/分页/代际语义（2.4/2.5）。
- 已读帧 v5 使用 Redis 当前序号上界（仅历史/持久消息）；撤回 HTTP 响应继续先行返回已撤回实体，其他设备以 v5 `message.updated` 或 v5 同步收敛。服务端可能返回撤回可重试的 `message_pending_persistence`，客户端不得显示为已撤回；临时消息不适用。

## 权限、一致性与并发规则

- **准入线性化**：发送准入以接受操作中的只读快照校验权限、metadata/@/Options/请求指纹与内容上限；撤销在快照读取前提交则拒绝，之后提交则不撤销已接受消息。Push 另以当前有效成员快照、`acl_version` 门槛和 `join_seq` 过滤（临时消息只按当前 active 成员，不应用 join_seq），快照缓存最多陈旧 5 秒。房间行锁不再定义发送顺序。服务端重算的 Options 决定消息进入历史/持久还是临时终点，客户端不能自行改写。
- **序号线性化**：历史/持久消息在同一房间的顺序由 Redis `toRedis` 消费者分配序号的顺序决定；`join_seq` 也由该序号边界定义。临时/仅在线消息没有序号、缓存和 PostgreSQL 终点，只到达 `message.ephemeral` 在线终点；两类消息都不得因分类被静默丢失。跨层顺序与幂等由事件/唯一约束保证。
- **可见性**：成员 epoch/join_seq、房间 active、ACL version 继续在历史、文件授权、Sticker 来源、Push、同步查询中执行；新年龄（join_seq 之前）消息不泄漏给新成员；成员移除/重入依新边界和快照 TTL 生效；临时消息不进入历史/同步/搜索。撤回和删除引用不放宽可见性。
- **无跨服务库访问**：消息/房间/Outbox/同步表只由 Collaboration 访问；Push 通过内部接口取得快照，不读 Collaboration DB。Gateway 不写业务表。Redis 只保存消息主链所需的实时序号/缓存/幂等及 Realtime 租约。
- **无隐式双写**：切换后发送只走新队列；旧发送事务/Outbox 消息事件/路由器不再与新路径并行。旧的 Files 引用和房间/成员 Outbox 仍由既有消费者处理，保持既有业务。

## 失败与恢复矩阵

| 故障点 | 预期行为 | 恢复/终态 |
|---|---|---|
| 发送时 NATS/stream 不可用或满 | 不返回接受成功；返回可重试依赖错误；pending 保留 | NATS 恢复后同请求重试，PubAck 成功后 accepted；不写 PG 消息 |
| PubAck 丢失/重复发布 | 客户端以同幂等键重试；确定 Nats-Msg-Id 与 prepare 复用 | 至多一个消息身份/序号；时间远超去重窗时由 PG 回查/幂等记录约束 |
| 接受时 Redis 不可用 | 无幂等保证，拒绝接受；不产生消息 | 恢复后重试；不静默允许重复 |
| 接受阶段 Files 失败 | 不发布队列；未确认预留由 Files 对账 | 修复后同键重试；不产生消息 |
| toRedis 历史/持久分支在序号分配后/下游发布前后崩溃 | 输入未确认或已确认但下游部分完成；prepare 复用序号；下游重复幂等 | 重启继续；不重号不丢历史/持久消息；无序号键/Redis 一致性错误则 fail-closed 告警 |
| toRedis 临时分支在发布 `message.ephemeral` 前/后崩溃 | 输入未确认或已确认但重复发布；不分配序号/缓存、不发布 `to_persist` | 重启继续重试；同 message_id 幂等；不伪造历史/持久化记录 |
| Redis 序号键丢失/数据丢失 | 不静默重置/回退；相关房间 fail-closed | 恢复 Redis 备份/受控重建；不得清空 Redis 后继续接受 |
| toPush 在 Push 前崩溃或积压 | 历史/持久消息在线推送暂时缺失，toPersist 仍独立推进；临时消息在线终点缺失 | 历史/持久消息由客户端重连/同步/历史补齐；临时消息没有历史回退，不伪造 |
| Push 成员/租约依赖失败、发布失败 | fail-closed，不向未验证目标发布；有界 NAK/DLQ | 历史/持久消息可由同步；临时消息不承诺历史；DLQ 记录不被当作持久事实 |
| toPersist 收到非历史/非法 Options 或未知事件版本 | 在写任何数据库行前 fail-closed（或经版本检查后毒输入） | Collaboration 先持久 DLQ 后确认；无消息/搜索任务/房间事件/文件 Outbox |
| toPersist 在 PG 提交前崩溃/DB 不可用 | 输入不确认；同序号继续重试 | PG 恢复后恰好一次持久化；同步延后但数据补齐 |
| toPersist 提交后 ack 丢失 | 重放幂等不重复写消息/日志/文件事件 | 输入可确认；Redis 清理/TTL 兜底 |
| 房间在异步持久化前解散/失效 | 消息历史保留；文件引用释放；不推送 | 同步/历史不向非成员泄漏；文件回收 |
| Redis 读穿不可用 | 历史/授权/verify 返回可重试或安全拒绝，不把 PG 缺失误判不存在 | 恢复后读取；Files 对账不提前释放 |
| 流容量/保留越界 | `DiscardPolicy::New` 使新发送失败，积压被监控告警；消费者不静默确认 | 缩容/清理/停发修复；不将已接受消息当作成功丢弃 |
| 消息保留过期、未知内部 schema 或 Poison | 仅结构/版本/约束毒输入先 DLQ 后 ack；有效历史/持久消息消费不因重试上限丢失；有效临时消息不得静默丢弃 | 运维用保留载荷重放；保留上限告警；整体容量/64 KiB+metadata 边界验证需在验收计划明确 |

## 可观测性与运维

- 指标：接受成功率/重试错误码/幂等命中（Redis/PG）/NATS PubAck 延迟；每阶段消费者 pending、ack pending、redelivery、最老未确认年龄、DLQ 数；Options 分类桶计数、`message.ephemeral` 发布与失败、内部事件 schema 版本/未知版本毒事件；Redis 序号分配/缺失键、缓存读写失败、prepare 清理失败；Push 成员快照版本/新鲜度、在线目标数、按节点发布失败、重试/DLQ；持久化事务延迟/锁等待/序号不连续/冲突/重复、room_events 延迟、文件引用 Outbox 生成失败；同步与读穿请求延迟、未持久化读命中、缺口补齐失败。端到端延迟以 `message_id`/`trace_id` 关联。
- 日志使用固定低基数 reason code，不记录消息正文、文件敏感信息、令牌或密码；可记录 message_id/trace_id（按项目现有可接受方式）。新服务启动/健康检查明确报告 stream/consumer/Redis/PG 依赖缺失。
- NATS/Redis 容量、流保留、consumer 缺失、序号键缺失、PG 写延迟/复制/备份、DLQ 增长、Node 投递错误和 `delivery.node` 队列有告警；指标不含高基数标识。
- 变更计划必须提供旧路径关闭、序号播种、验证和回退的操作步骤及证据目录；不得只凭代码部署推断切换安全。

## Risks / Trade-offs

- **Redis 序号成为实时顺序权威**：Redis 丢失/污染可能导致序号回退或漏用。→ 启用 AOF/复制/备份，键缺失/异常 fail-closed，切换时播种并校验；Redis 恢复属于运维故障流程，不自动清零。
- **异步持久化带来可见性窗口**：已接受的历史/持久消息可能尚未出现在 PG、`/v1/sync` 或房间摘要中。→ 历史/授权读穿、Push、客户端缺口补齐与同步校准；以持久化延迟指标和验收窗口验证，不宣称 ACK 等于持久化。临时消息没有持久化终点，不得被当作最终会出现在历史中的消息。
- **历史/授权读取在 Redis 不可用时 fail-closed**：读穿用于避免把在途消息误判为不存在，Redis 故障会令这些读取返回可重试错误而不是不完整结果。→ Redis AOF/高可用与告警、客户端重试，持久化的 `/v1/sync` 仍可用；降级行为必须写入验收与运行手册。
- **NATS 没有 keyed partition 自动再均衡**：显式分片和静态所有权可能产生热分片、手工扩容失败或重复消费者错误部署。→ 稳定哈希、分片范围配置、启动/运维检查、容量压测与告警；不宣称 Kafka 自动再均衡能力。
- **成员快照最多陈旧 5 秒**：旧 Router 的事件驱动缓存失效不再存在，权限撤销/新成员可在窗口内依旧快照处理。→ 版本门槛、TTL、fail-closed、验收按冻结窗口覆盖；新的准入快照承担发送时授权。
- **幂等状态与 Redis 内存/清理竞态**：长领取或丢失状态可能重复预留/发布，清理后 API 需要 PG 回查。→ PG 唯一键永久回查、清理后 TTL、prepare 只在持久化后删除；Redis 持久化和内存容量纳入验收。
- **撤回通知不是持久 Outbox**：PG 撤回状态已成功但 NATS 发布失败时在线推送会缺失。→ 撤回事务仍写 `room_events`，同步最终收敛；通知发布指标与重试只在有界范围内，不把推送成功当撤回成功的必要条件。
- **文件消息推送早于引用确认**：历史/持久文件消息的接收者可能在 `file.reference.confirmed` 前获取文件授权/预览。→ Files grant/verify/消息读取走读穿与既有授权，Files 对账不提前释放；验证实际文件访问时序。临时文件/Sticker 消息的完整 Files 预留/确认/释放生命周期仍需 openim-im-parity 8.1/8.2/10.5 补齐，本 change 不宣称该边界已解决。
- **旧证据不再适用**：旧的成功报告与性能数据包含旧 ACK/Outbox/Router 语义。→ 本变更另立验收计划与独立验收；旧证据仅标为历史。
- **v5 客户端/同步依赖尚未完整交付**：v5 子协议/握手/消息帧的契约与部分真实 Gateway/Push 路径已实现，但完整发送 metadata、`/v1/sync` v5、Web/Electron 仍由 openim-im-parity 2.3–2.8/11.x 承担；离线通知、presence 与 stream 分别由 9.x、4.7、8.x 承担。→ 不得把旧 v4 客户端/同步证据当 v5 通过；最终 v5 验收由本程序的后续任务和独立验收完成。
- **临时消息无历史/同步恢复**：ephemeral 丢失只能重新发送/不承诺送达；不得用历史补齐或伪造持久事实。→ Push/客户端按 v5 错误/漏帧边界展示；验收必须覆盖 accept→ephemeral、sender_sync、成员过滤与 DLQ。
- **64 KiB 内容加 metadata 的内部事件/NATS 边界**：当前内容上限与 NATS 256 KiB `max_message_size` 之间的最大 JSON 编码组合尚未完成性能/容量验收；任务 3.9 必须实测并修复或标 blocked。→ 不在本设计把它宣称为已测容量。
- **临时文件/Sticker 消息生命周期缺口**：Options 允许临时文件消息被接受，但没有完成预留→释放/确认的读穿闭环；该缺口由 openim-im-parity 8.1/8.2/10.5 明确并验收。→ 当前规格与报告不得把临时文件消息当作已确认或已持久化。
- **参考 Web 发送传输**：当前设计保留参考 Web 的 HTTP 接受入口；v5 Gateway WS 发送和客户端是否切换由 openim-im-parity 2.3/2.6–2.8/11.x 决定；在 v5 完整客户端的验收中，HTTP 与 WS 入口都须按 v5 合同验证。
- **Poison/合法消息共用 DLQ 边界**：合法消息的依赖故障若被错误归为 poison 会丢数据；DLQ 载荷可能含正文。→ 校验规则严格区分结构与依赖错误，DLQ 权限/保留受控，先持久失败记录再 ack，重放有审计。
- **服务增加、运维面变化**：三个新 Worker、NATS/Redis 新 ACL、序号播种与旧路径清理增加部署复杂度。→ 独立配置示例、启动校验、验收脚本与切换清单；不新增第二套消息队列。

## Migration Plan

当前对齐状态（2026-12-18，任务 3.8）：任务 3.1–3.7 的消息选项/metadata/事件扩展已在源码与测试 shard/隔离 NATS 上实现并自测，0008 已在任务 3.3 的受控窗口应用；live 服务、live NATS、v5 客户端/同步及旧消息 Outbox/Router 的最终切换未由本设计声明为已完成。下面步骤保留为原迁移/回退计划，不能当作已执行证据；v5/事件切换的当前约束见扩展对齐与各契约。

1. **冻结与预检**：在本 change Apply 前完成详细验收计划（阶段/故障/性能/容量/证据、独立验收预算），确认 `openspec/config.yaml`、AGENTS 与旧规格中需要被本变更取代的消息主链事实；本设计列出旧最终验收失效范围。为当前消息/房间/Outbox 数据做只读清点和备份。
2. **准备新基础设施**：在旧路径仍运行时，添加 NATS 新 streams/consumers/用户/ACL、Redis 新用户/键族与容量、compose/env 示例、镜像/Worker 启动入口和 `collaboration-message-seq-init`；不要启用新发送入口或新 Worker 对旧数据的双写。
3. **停止旧消息写入**：部署维护窗口/停写，使 Gateway WS 与 HTTP 发送入口不再接受新消息；等待旧发送事务和在途 Outbox 处理完或明确冻结。新 v5 客户端不能与旧 v4/v3 服务端或旧 v4 同步 token 混跑；升级窗口需协调。
4. **处理旧消息 Outbox/Router**：停止旧 `realtime-router` 及旧消息事件消费者；清除/归档/标记未投递的旧 `message.created`/`message.updated` 事件并记录结果（消息本体仍在 PG，可由同步恢复）。移除新发送和召回路径的旧消息 Outbox 写入与映射；保留 Files/非消息事件。
5. **播种序号**：以 `collaboration-message-seq-init` 对所有房间播种 `max(rooms.last_seq, max(messages.room_seq))`；检查缺失/低位键并报告。验证新房间创建路径的序号初始化；此步骤期间旧发送和旧的 Sequence 写入必须保持停止。
6. **启用新流水线**：启动 `collaboration-msgtransfer`、`realtime-push`、`collaboration-msgpersist`，检查消费者绑定、Redis/ACL/NATS/日志；启用新接受入口与 Gateway/Web v5（v5 客户端/同步的完整实现仍由 openim-im-parity 2.x/11.x 完成，本计划不将其当作已执行）。先做受控验证消息：接受→seq→push→persist→读穿/同步（含Options 分类、临时消息终点和事件 schema 双版本）；再看门禁权限、文件、已读、撤回与既有功能回归。
7. **切换后清理与验证**：确认旧 `message.*` Outbox 不再产生、旧 Router 不再消费、双写关闭；保留旧历史/消息行；更新 README/执行计划/验收计划/配置文档中的旧 ACK、Outbox/Router、PG 事务约束；执行本 change 的验收计划并绑定 revision、环境与证据。

**回退边界**：若新路径已接受历史/持久消息但尚未全部持久化，直接恢复旧代码会丢失这些已接受消息的可见/持久化保证；不得作为回退。需要先停新接受、等待/排空 toPersist 并确认 PG 补齐和序号一致，或回到本变更前的受控快照。Redis 序号/派生态可保留；旧路径使用 PG `rooms.last_seq`。回退后再切换必须重新播种/核验。v4→v5 的客户端/服务端必须成对升级或整体回退，不能混跑；内部事件 schema v1→v2 的回退按 [事件切换契约](../../../docs/engineering/openim-message-event-cutover-contract.md) 的消费者/生产者顺序和排空要求执行。任何回退均需记录证据并遵守用户不提交/不推送/不生产部署的当前授权。

## Acceptance Baseline

本变更必须在 Apply 前将下列基线写入独立验收计划，验收计划只能提高不能降低；结果必须绑定新 revision、真实依赖、fixture、命令/退出码和观察窗口，旧消息链证据不得复用。任务 3.8 将其对齐到 v5、消息 Options/metadata、临时/ephemeral 路径和内部事件 schema v2；当前组件级证据（3.1–3.7）不能替代最终独立验收，完整 v5 客户端/同步证据仍由 openim-im-parity 2.x/11.x/3.9/12.10 完成。

- **功能与真实依赖**：真实 NATS JetStream、Redis（AOF）、PostgreSQL、MinIO/Files、Identity、双 Gateway、Web/Electron（打包加载）覆盖发送/幂等/权限/options 与 metadata/64 KiB 内容边界/v1-v2 请求指纹/v1-v2 内部事件/临时 ephemeral 路径/持久消息/文件/Sticker/已读/撤回/历史读穿/v5 同步/成员 join/旧路径退役。核心场景每项功能复验至少 100 次；失败注入至少 10 次；并发竞态至少覆盖 1/5/10 档；Options 使用 24 个用户组合 + 8 个通知策略矩阵且端到端通过。禁止以 mock/内存替身替代真实依赖或用固定结果通过。
- **性能档位**：性能采样至少 1/5/10 个持续工作者，每档每核心操作至少 1000 个有效样本，混合持续负载按既有标准 ≥10 分钟；报告 P50/P95/P99、成功率/错误/超时/取消分母、吞吐、CPU/RSS、PG 连接/锁/等待、JetStream consumer pending/ack pending/重投递、Redis 内存/命令、队列最老年龄、Resource 回收。A 类独立房间、B 类单热房间/500 成员群分别报告，不得用 A 代替 B。
- **硬预算基线**：
  - 发送接受（HTTP 或 WS，文本；A/B 类，1/5/10）：P99 <100ms，核心目标 ≤50ms；文件类消息单独测量（含 Files 预留在入队前），同样以 P99 <100ms 为硬上限、以 ≤50ms 为目标，不得用文本数据替代。
  - 在线接收（接受成功→接收者 WS，A 类，1/5/10）：P99 ≤500ms，目标 ≤200ms；B 类 500 成员群在冻结的真实在线目标/节点组合上执行，P99 ≤2s 为硬上限、≤1s 为目标，不得用 A 类替代或模拟帧替代真实 WS。
  - 持久化完成（接受→PG 提交，A/B，1/5/10）：P99 ≤2s。
  - 规模层：50 个持续并发发送者、500 成员群、多个 Worker/分片与旧版本对照；必须验证不丢、不重、房间有序、无 ACK 假成功；报告实际吞吐/延迟/资源，容量结论只来自实测。不以未测规模宣称生产容量。
- **故障/恢复**：至少覆盖接受阶段 NATS/PubAck 失败与丢失、Redis 不可用/序号键缺失（fail-closed）、`toRedis`/Push/`toPersist` Worker 在各边界崩溃/重启、临时消息 to_push 失败/重投、NATS/Redis/PostgreSQL 重启、流容量/背压、未知事件版本/Options 毒输入 DLQ/重放、成员移除/新入/重入与快速发送竞态、房间解散在途、Files 对账、ACK 丢失/重复。定义的成功标准是已接受历史/持久消息在保留范围内最终持久化；已接受临时消息不静默丢失且到达其在线终点/有界 DLQ；无重复可见消息/序号、顺序合法、权限 fail-closed，历史/持久消息可从同步/历史恢复。
- **迁移与回归**：保留现有消息/房间/同步数据；种子序号与旧路径停写验证；旧 Router/Outbox 消息事件清理；v4→v5 客户端/同步拒绝与 v4→v5 整体升级边界；内部事件 schema v1/v2 双版本切换；既有 G2、Files、Stickers、置顶、群管理、Sync v5、真实 Electron 回归；确认无新外键/隐藏迁移。新增/改变的 SQL（幂等回查、房间锁/消息写入、`room_events`、搜索任务写入、读穿 SQL 若有）在代表性数据上有 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 与 P99 证据。
- **最终验收**：由未参与实现的新独立 Agent 执行；结论只能 `passed`/`failed`/`blocked`，不得用其他项抵消失败；旧最终验收报告只作为历史证据引用。

## Open Questions

以下问题不改变本变更的规格、API 或任务清单，留待本变更之后的生产/扩容阶段回答：

- 生产部署采用何种 NATS 复制拓扑（如 R3/cluster）与 Redis 高可用（副本/Sentinel/Cluster）、具体 stream/Redis 容量与保留时长；当前只冻结单套真实依赖和 AOF 重启验收。
- 后续是否增加 Kafka 式动态分片再均衡/Worker 自动接管，以及是否将参考 Web 的发送传输从 HTTP 切换到 Gateway WS。
- 后续是否把撤回/编辑等状态变更也纳入同一队列命令确认模型；本变更保持撤回的同步 PG 状态语义与异步通知。
