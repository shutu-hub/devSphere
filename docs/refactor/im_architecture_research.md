# 同频（Syncwave）架构复盘与开源 IM 架构调研

日期：2026-12-15；工作分支：`refactor`；状态：调研与架构评审，未改业务代码。

关联文档：[技术架构与实施基线](technical_architecture.md)、[重构设计](../../rust_reconstruction_design.md)。

本文是总览与跨项目结论；每个项目的职责边界、核心链路、多端同步和消息处理逐项分析见 [高质量开源 IM 逐项深度分析](im_projects_deep_dive.md)。完整系统能力与目标见 [完整 IM 系统目标](complete-im-system-scope.md)。

2026-12-16 新增的本地仓库源码级复核与结论修正见 [IM 源码级复核报告](im_source_research.md)，后续以该复核报告中的证据与边界为准。

## 1. 结论摘要

当前 同频 的方向是合理的：以 PostgreSQL 为业务事实源，消息、房间序号、同步日志与 Outbox 同事务提交；实时连接独立，NATS JetStream 分发持久业务事件，Redis 管理在线租约，Core NATS 承载可丢失的节点瞬时投递。这一分层比“把 Redis 同时当缓存、在线状态和消息总线”更清晰。

需要重点补强的是：

1. **在线路由的归属和收件人来源还不够明确。** 在线路由依赖 Realtime 的连接租约和节点 subject，长期更适合作为 Realtime 的路由 Worker；路由不能只凭 Redis 连接位置就知道“房间消息应发给谁”，必须明确成员列表/权限版本从哪里获得，以及陈旧或被踢出成员如何处理。
2. **NATS 拓扑还没落到可实施的 Stream/subject/consumer 规格。** 当前只有原则，缺少事件域、消费者、保留、重试、失败记录和节点 subject 的明确划分。
3. **客户端同步协议暴露了服务边界。** 目前定义了多个内部游标，建议由服务端提供一个统一的增量同步入口和不透明组合游标，减少 React 对内部服务拆分的感知。
4. **群聊 fanout 需要分档。** 小群/私聊可全量推送；大群应优先只推送“有新消息”或按节点聚合的轻量事件，再由客户端按 `room_seq` 拉取，具体阈值实测后确定。
5. **权限撤销与在途消息的竞态需要显式规则。** 踢人、禁言、离群后，路由、Realtime 出站队列和历史同步必须有一致的版本/epoch 语义，不能仅靠握手时认证。
6. **服务数量和首期部署形态要区分。** 六个服务可以保留为长期职责边界，但不必在第一天把所有服务都做成独立的复杂集群；成熟开源项目多数先保持单一逻辑核心，再按连接、持久化、通知等负载拆 Worker。

调研样本显示，OpenIM 这类完整 IM 框架拆得较细；Mattermost、Zulip、Synapse、Rocket.Chat 则更强调“模块化核心 + 按需 Worker/服务”；Stoat 是较接近我们目标的 Rust 参考。它们的共同点是：**消息必须可持久恢复，实时推送只是加速路径，连接网关与后台任务独立伸缩**。

## 2. 当前 同频 架构复盘

### 2.1 已有设计的价值

| 设计 | 价值 |
| --- | --- |
| Identity / Collaboration / Social / Files / Notifications / Realtime 六类职责 | 业务所有权清楚；好友、群、成员和消息同在 Collaboration，减少跨服务事务 |
| 每个业务服务独立数据库 | 防止核心域退化成共享表大单体；后续可独立迁移和发布 |
| 消息 + room_seq + 变更日志 + Outbox 同事务 | 数据库提交成功后才返回 `persisted` ACK；避免先发事件后写库导致丢状态 |
| NATS JetStream 业务总线 + Core NATS 节点投递 | 持久事件与瞬时实时通信语义分开；Redis 回归缓存/在线租约职责 |
| Redis 多设备连接租约 | 支持多节点、多设备，不把一个 `uid -> node` 当成完整在线状态 |
| 客户端完整同步协议 | 实时通道失效时仍能从数据库恢复，不依赖 MQ 永久保存所有消息 |
| 前端 TanStack Query + Zustand 分层 | 正式实体与本地交互状态分离，避免多份消息列表 |

### 2.2 需要进一步设计的地方

#### 2.2.1 在线路由归属与成员解析

当前拓扑把“在线路由逻辑”放在 Collaboration Worker 中，并把 `route` 画成 JetStream 之后的统一消费者。这里有两个耦合问题：

- 在线路由依赖 Redis 连接租约、节点注册表和节点 subject，这些状态属于 Realtime 的职责，不属于聊天业务域。
- 一条房间消息要投给哪些用户、哪些设备，不能在 Collaboration 收到一条消息后只凭“在线设备集合”决定。路由需要知道房间当前成员或用户订阅关系，还要处理踢人、退群、禁言后的权限版本。

建议将在线路由作为 `syncwave-realtime` 的独立部署角色（例如 `src/bin/router.rs`），与 WebSocket 接入网关共享同一边界，但不要求同一进程。协作服务只发布业务事实，不负责知道节点的连接细节。

路由需要的成员信息建议采用以下之一，并在契约中冻结：

- 小房间：路由消费房间成员事件维护短生命周期投影（`room_id -> member_ids, membership_epoch`），并配合定期回源。
- 大房间：路由不携带全量成员列表；以房间订阅关系或轻量版本摘要判断是否推送，必要时向 Collaboration 查询权威快照。
- 权限变化：成员变更事件携带 `membership_epoch` 或 `room_acl_version`；路由/Realtime 只向版本匹配的连接投递。版本未知或过期时可以放弃实时推送，由客户端同步补回；但绝不能向已撤销权限的连接推送消息内容。同步端和 Realtime 出站过滤需要同样执行该规则。

#### 2.2.2 NATS 拓扑需要明确

建议首版采用如下语义（名称可实施时调整，但边界不要混）：

| 层次 | 建议 | 说明 |
| --- | --- | --- |
| 业务事件 Stream | `APP_EVENTS` 或按领域划分的 JetStream Stream | Limits 保留，持久化业务事件；不用于瞬时节点投递 |
| 业务事件 subject | 例如 `events.collaboration.>`, `events.identity.>`, `events.social.>`, `events.files.>`, `events.notifications.>` | 按领域和事件类型分层，消费者按 subject filter 订阅 |
| 业务消费者 | `notifications-svc`, `realtime-router`, `social-projector`, `files-reconciler` 等 durable consumer | 每个订阅服务独立进度；同服务多实例分担同一 consumer |
| 节点瞬时推送 | `delivery.node.<node_id>`（Core NATS） | 不进入 JetStream，不保存离线积压；节点只订阅自身 subject |
| 失败处理 | 应用层失败表/死信流 + 告警 + 重放命令 | JetStream 重投递不等于自动 DLQ；不可重试消息不能静默 ACK |
| 大 payload | 只放 ID、版本和必要摘要 | 文件、图片、音视频字节留在 MinIO；检查 JetStream 最大消息大小限制 |

Outbox Worker 发布到 JetStream 并等待发布确认后才更新 `published`。`Nats-Msg-Id` 等传输层去重只能作为优化，不能代替消费者 Inbox 的唯一 `event_id` 幂等。

#### 2.2.3 同步协议应提供一个客户端入口

当前内部定义了 `room_seq`、房间变更游标、用户控制游标、通知游标，以及跨服务组合游标。这个内部模型是合理的，但如果 React 需要理解每一个服务游标和分页规则，微服务边界会泄漏到前端。

建议增加一个轻量的统一同步协议入口（可以由 Realtime 的 API/BFF 角色承担，不必新增第七个业务服务）：

```text
GET /sync?since=<opaque_sync_token>&limit=...
GET /sync 返回：
  sync_token
  control_changes[]        # 房间、成员、好友申请等
  rooms[]                  # 有变化的房间摘要、last_seq、limited/reset 标记
  notifications[]          # 通知增量
  service_cursors          # 仅服务端解析，客户端不依赖具体格式
```

服务端内部可以并行调用 Collaboration/Notifications 等服务并组合结果。跨服务不能承诺同一个数据库快照；游标必须是不透明组合令牌，并明确部分失败、重试和 `reset_required` 行为。这样客户端只理解一个同步接口，而模块仍然独立拥有数据。

Matrix 的 `/sync?since=<token>` 和 Zulip 基于事件队列/`last_event_id` 的恢复方式，都说明“增量同步协议”应作为 IM 的一等契约，而不是实时推送的附属功能。

#### 2.2.4 群聊 fanout 分层

当前设计已经强调不要无限积压每设备副本，但仍需把策略写得更具体：

| 规模 | 建议策略 |
| --- | --- |
| 私聊 / 小群 | 可按在线成员/设备聚合并推送完整消息；仍以 room_seq 去重和同步兜底 |
| 中群 | 路由按 Realtime 节点聚合推送，避免逐成员访问 Redis；使用成员投影减少回源 |
| 大群 | 推送轻量“房间有新消息”或版本摘要，客户端按 `after_seq` 拉取；避免每条消息写放大和无限未读行更新 |
| 热点大群 | 对同房间写入行锁、路由扇出、Realtime 连接队列分别压测，再决定是否按房间 shard/事件分区；不在首版引入分布式 Actor |

阈值不能靠猜测，应在 P1/P5 用实际群规模、在线比例、消息大小、节点数量测得。

#### 2.2.5 服务数量与首期形态

六个服务是合理的长期职责划分，但并非六套必须从第一版就大规模独立运行的系统。Synapse 的 worker 模式、Mattermost 的同构节点和 Zulip 的多组件结构都表明：先保持一个逻辑核心，再按瓶颈拆出 Worker，通常更容易验证。

建议首期按以下顺序落地：

1. Identity、Collaboration、Realtime 形成最小聊天闭环；Realtime 内可先包含 WebSocket 网关和在线路由 Worker。
2. Notifications 独立运行自己的 Inbox/发送 Worker，但可以后迁移。
3. Files、Social 保持明确数据库和接口边界，按业务迁移节奏独立部署。
4. 每个服务保留一个可运行的 `server`，有后台任务时再加 `worker`；不要因为目录是微服务就提前把所有服务拆成大量小集群。

### 2.3 已确认的设计原则

- PostgreSQL 是业务事实源；NATS JetStream 是可重放的分发层，不是永久聊天历史。
- 实时通道负责低延迟，增量同步负责正确恢复。
- 连接路由和 presence 是派生状态，可重建，不能决定业务真相。
- 不以 MQ 顺序代替业务顺序；`room_seq`、聚合版本和 Inbox 去重仍由业务负责。
- 每个服务拥有自己的数据库和 Outbox/Worker；禁止中央 Worker 跨库操作。
- 线上失败、重试和恢复必须有可观察指标和演练。

## 3. 开源 IM 项目调研

> 说明：以下基于公开官方文档、README 和公开架构资料整理；不把“产品规模”当成“架构必然正确”。飞书、微信的服务端是闭源系统，本文不把外部推测当作已核实事实。

### 3.1 Mattermost

| 项目 | 结论 |
| --- | --- |
| 技术栈 | Go 服务端，Web/桌面/移动客户端，PostgreSQL，S3/MinIO 或 NAS，WebSocket，可选 Redis 高规模缓存 |
| 部署形态 | 模块化单体/同构应用节点；HA 使用多个 Mattermost Server 节点、负载均衡、数据库主从/副本、共享文件存储 |
| 核心链路 | 客户端 HTTP REST 写入消息和数据管理器；WSS 保持在线更新和通知；应用进程处理 API、认证、通知和业务数据流 |
| 值得借鉴 | 不急于业务微服务化；共享数据库/对象存储与同构节点能支撑 HA；连接和 API 可在应用层协同；文件与数据库生命周期分开 |
| 我们不应照搬 | Mattermost 的频道为中心的模型与我们的好友/群/朋友圈不同；其单进程内模块并不等于我们要把所有业务塞进一个库里 |

官方资料：[Application architecture](https://docs.mattermost.com/deployment-guide/application-architecture)、[HA cluster deployment](https://docs.mattermost.com/deployment-guide/server/high-availability-cluster-based-deployment)。

### 3.2 Rocket.Chat

| 项目 | 结论 |
| --- | --- |
| 技术栈 | Node.js/Meteor 服务端，MongoDB，DDP/WebSocket 实时协议；支持单体或可选微服务部署 |
| 拆分方式 | 核心单体 + 可选服务；`stream-hub` 作为接收 MongoDB 实时变化/数据并广播给服务的消息流；`ddp-streamer` 承担所有 WebSocket 连接 |
| 核心链路 | 客户端通过 REST/DDP 调用业务；消息落入 MongoDB；实时变化进入 stream-hub，由各服务消费；ddp-streamer 负责客户端实时连接 |
| 值得借鉴 | 把“业务写入”和“实时连接/广播”分开；用内容变更流驱动多个服务；WebSocket 网关可独立扩容；微服务是可选部署形态 |
| 风险 | MongoDB change stream/事件流是最终一致的候选方案，不能等同于“数据库事务内直接发送给客户端”；事件消费者仍需处理重放和去重 |

官方/官方文档来源：[Rocket.Chat microservices overview](https://github.com/rocketchat/docs/blob/22db3da53e494fd5b89e0278047256f8de6f6f3c/deploy/deploy-rocket.chat/scaling-rocket.chat/microservices.md)。

### 3.3 Zulip

| 项目 | 结论 |
| --- | --- |
| 技术栈 | Django 应用服务器，Tornado 长连接/长轮询推送服务，RabbitMQ，PostgreSQL，Redis 与 memcached，nginx |
| 拆分方式 | 单一逻辑服务器的内部角色拆分：Django 负责 API/业务；Tornado 负责大量长连接；RabbitMQ 负责应用服务器与 Tornado 推送系统之间的消息，以及邮件、推送等昂贵异步工作 |
| 核心链路 | 客户端通过 Django API 发送消息并写入业务数据库；事件进入 RabbitMQ 队列，由 Tornado 推送给在线客户端；客户端带事件队列标识/`last_event_id` 支持断线后继续接收或恢复 |
| 值得借鉴 | 持久业务数据/PG 与推送系统分离；事件队列要有可恢复 ID；等待和昂贵任务走异步队列；长连接尽可能与业务请求解耦 |
| 风险 | Zulip 以单个逻辑服务器为主，并未按每个业务域拆微服务；这种模式适合产品独立部署，不等于我们不能分服务 |

官方资料：[Architecture overview](https://zulip.readthedocs.io/en/latest/overview/architecture-overview.html)、[Real-time push and events](https://zulip.readthedocs.io/en/latest/subsystems/events-system.html)。

### 3.4 Matrix Synapse（以及 Dendrite 的思路）

| 项目 | 结论 |
| --- | --- |
| 技术栈 | Synapse 为 Python/Twisted homeserver，PostgreSQL，Redis，反向代理；Dendrite 为 Go 的 Matrix homeserver 实现 |
| 拆分方式 | 小规模默认单体；大规模拆 worker：generic worker、event persister、pusher、background、media 等，共享同一个数据库。Synapse 的事件流可实验性按 room ID 分片到多个 event persister |
| 核心链路 | 房间事件写入数据库和事件流；客户端 `/sync?since=...` 拉取增量；在线推送/长轮询只是加速；worker 通过 replication/Redis 保持内部同步 |
| 值得借鉴 | 业务逻辑和数据所有权仍在一个逻辑域内，但可以按角色扩容；同步 token 是客户端核心协议；事件持久化后可回放；应按用户/房间/节点区分负载 |
| 注意 | Matrix 有联邦、房间 DAG 和状态解析等特殊复杂度，不适用于我们；Redis Pub/Sub 的复制流不等于持久业务总线 |

官方资料：[Scaling Synapse via workers](https://matrix-org.github.io/synapse/v1.88/workers.html)。Dendrite 的 README 描述其“append-only event logs、writers/readers 解耦”，可作为“消息日志驱动同步”的参考：[Dendrite](https://github.com/matrix-org/dendrite)。

### 3.5 OpenIM

| 项目 | 结论 |
| --- | --- |
| 技术栈 | Go 微服务，支持集群；组件包括 `openim-api`、`openim-msggateway`、`openim-msgtransfer`、`openim-push`、`openim-crontask`，以及 auth/user/friend/group/msg/conversation/third RPC；依赖 Kafka、Redis、MongoDB、MinIO、Etcd 等 |
| 拆分方式 | 比 Mattermost/Zulip 更接近完整微服务：网关、消息处理、推送、业务 RPC、定时任务按进程拆分；通过 Kafka 主题和 RPC 协作 |
| 核心链路 | 公开架构资料描述的典型链路是：网关接收消息 → 消息 RPC/网关写入 Kafka → `msgtransfer` 消费，做 seq、缓存、MongoDB 持久化、推送和离线处理；离线/通知等通过独立消费者处理 |
| 值得借鉴 | 在线网关与消息内部处理分离；Kafka 用于解耦多消费者；消息 seq、离线消息、推送、持久化分阶段；大群/高并发下有分阶段处理思想 |
| 我们不应照搬 | 公开资料强调“消息写入 MQ 后返回成功”的异步语义，这与我们坚持的“PostgreSQL 提交后返回 persisted ACK”不同；我们应把 MQ 放在 Outbox 之后，而不是把 MQ 当消息事实源；微服务带来的运维成本也更高 |

参考资料：[OpenIM pkg.go.dev README](https://pkg.go.dev/github.com/openimsdk/open-im-server/v3)、[OpenIM GitHub](https://github.com/openimsdk/open-im-server)、公开架构文章[《开源 OpenIM：高性能、可伸缩、易扩展的即时通讯架构》](https://cloud.tencent.cn/developer/article/1853605)。

### 3.6 Stoat

| 项目 | 结论 |
| --- | --- |
| 技术栈 | Rust 后端；服务包括 `delta` REST API、`bonfire` WebSocket 事件、`autumn` 文件服务、`pushd` 推送守护进程、`crond` 定时清理等；共享 `crates/core/` 中的配置、数据库、权限、在线状态等库 |
| 拆分方式 | 按运行职责拆服务，同时共享核心 Rust 库；基础设施使用 MongoDB、Redis/KeyDB、RabbitMQ、S3 兼容存储和 LiveKit 等 |
| 核心链路 | 根据仓库结构和此前源码阅读：HTTP API 写入数据库后发布事件，事件进入 Redis/消息基础设施，由 WebSocket 服务 Bonfire 推送给在线连接；后台任务处理推送、清理等 |
| 值得借鉴 | 服务边界按“API、实时、文件、推送、后台任务”划分；核心业务库共享但不能共享数据库实体；Rust workspace + 独立部署；RTC 使用 LiveKit 而不是自己实现媒体服务器 |
| 注意 | Stoat 更偏社区聊天平台，使用 MongoDB 和 Redis/RabbitMQ 组合；我们的 PostgreSQL + Outbox + NATS JetStream 更强调聊天事务和可重放业务事件，不能只按服务数量判断优劣 |

参考资料：[Stoat GitHub](https://github.com/stoatchat/stoatchat)。

### 3.7 VoceChat

| 项目 | 结论 |
| --- | --- |
| 技术栈 | Rust 服务端，面向私有部署；公开资料显示轻量单程序，使用本地/SQLite 类存储和 SSE 事件流 |
| 拆分方式 | 主体集中在一个服务进程中，适合单机小型部署；不像 OpenIM/Stoat 那样拆成多个业务服务 |
| 核心链路 | HTTP API 处理聊天与文件；客户端通过 SSE 接收事件；文件和数据库本地化，部署简单 |
| 值得借鉴 | 小规模产品应优先减少组件数量；Rust 可以实现低资源 IM；SSE 足够支付部分场景的实时通知 |
| 注意 | 单机单进程更适合小规模/社区；与我们目标的多节点、多设备、完整断线同步和微服务边界不同；公开源码版本与发布版本的关系在使用前应再次核对 |

参考资料：[VoceChat 官网](https://voce.chat/)、[VoceChat Rust 仓库](https://github.com/Privoce/vocechat-server-rust)。

## 4. 横向对比

| 项目 | 默认形态 | 核心业务模块 | 实时/同步 | 消息存储 | 异步/事件 |
| --- | --- | --- | --- | --- | --- |
| Mattermost | 模块化单体 + 同构节点 | API、认证、通知、数据管理 | WSS + HTTP | PostgreSQL | 应用内/通知流程 |
| Rocket.Chat | 单体，可选微服务 | 聊天业务、stream-hub、ddp-streamer | DDP/WebSocket | MongoDB | MongoDB change/事件流 |
| Zulip | 单一逻辑服务器、内部组件 | Django 业务、Tornado 推送 | 长轮询 + 事件队列 | PostgreSQL | RabbitMQ |
| Synapse | 单体 + worker | API、事件持久化、同步、推送、后台、媒体 | `/sync` + 长轮询/推送 | PostgreSQL | replication stream/Redis（非持久业务事实） |
| OpenIM | Go 微服务 | gateway、msgtransfer、push、RPC 域服务 | WebSocket + 消息阶段 | MongoDB/Redis | Kafka |
| Stoat | 按职责拆 Rust 服务 | delta、bonfire、autumn、pushd、crond | REST + WebSocket | MongoDB | Redis/KeyDB、RabbitMQ |
| VoceChat | 单进程轻量 | HTTP API、文件、SSE | SSE | SQLite/本地 | 少组件 |
| Tinode | Go IM router + store，可集群 | session/topic/seq、可插拔存储 | WebSocket/长轮询 + seq 拉取 | MySQL/PostgreSQL/MongoDB 等 | 可插拔存储/集群 |
| **同频 目标** | **六类服务，可按角色部署** | Identity、Collaboration、Social、Files、Notifications、Realtime | REST + WSS + 增量同步 | PostgreSQL | **NATS JetStream** + Core NATS |

### 共同规律

1. **业务数据与实时分发分层。** 所有成熟项目都把消息持久化和实时连接分开；WebSocket/长轮询是客户端连接层，不是权威存储。
2. **消息接收必须有恢复协议。** Zulip 用 `last_event_id`/事件队列，Matrix 用 `/sync` token，OpenIM 用 seq/离线消息。仅依赖实时推送会丢状态。
3. **不强求所有组件都是微服务。** Mattermost/Zulip/Synapse 默认是逻辑单体或单体+worker；OpenIM/Stoat 才更接近全面拆服务。服务拆分应按连接、存储、后台任务、团队边界和负载驱动。
4. **异步队列不是永久历史库。** RabbitMQ/Kafka/Streams 负责传输和解耦，持久消息和历史恢复仍以数据库为主；我们的 PostgreSQL + Outbox + JetStream 也遵循这一点。
5. **热点群/大连接需要单独设计。** 应避免每条消息逐成员查数据库、逐设备发事件；大群更适合轻量通知 + 拉取或按节点聚合。
6. **外部 RTC 由专门系统承载。** Stoat 使用 LiveKit；多数组件不会把自研 SFU 当成 IM 主服务内置功能。我们的 Realtime 只转发信令、业务状态归 Collaboration 是合理的。

## 5. 对 同频 的具体改进建议

### P0：在实现前冻结

1. **把在线路由从 Collaboration 移到 Realtime 服务角色。**
   - Collaboration 负责：消息、成员、权限、会话状态、变更日志、Outbox。
   - Realtime 负责：WebSocket 连接、Redis 租约、节点路由、Core NATS 节点 subject、连接级过滤。
   - 路由 Worker 可以独立进程、独立扩容，但仍属于 `syncwave-realtime` 边界，不新增业务服务。
2. **定义路由收件人来源与权限版本。**
   - 路由消费业务事件后，通过成员投影或 Collaboration 权威接口解析房间成员。
   - 成员投影必须带 `membership_epoch`/`room_acl_version`；踢人/离群/禁言后立即失效或更新；版本不匹配时宁可放弃推送，交给同步恢复。
   - Realtime 写 socket 前检查连接订阅和权限版本，不能把入站认证当成永久授权。
3. **写出 NATS Stream/subject/consumer 配置规格。**
   - 持久业务事件与 Core NATS 节点 subject 明确隔离。
   - 每个业务订阅者使用独立 durable consumer；失败重试、重放、DLQ/失败表和保留期写进验收项。
   - 记录消息大小限制和事件脱敏规则；事件里只放 ID/版本，不放文件内容和敏感正文（若产品要求）。
4. **定义统一 `/sync` 合同。**
   - 客户端只持有不透明组合 token；内部可以组合 Collaboration/Notifications 的游标。
   - 明确 `limited`、`reset_required`、部分失败、重试、快照水位和保留期。
   - 本次可以先定义协议，不必立即新增统一同步服务；可由 Realtime/API BFF 组合。

### P1：聊天闭环验证

- 用 Identity + Collaboration + Realtime（含 router）实现最小链路。
- 重点验证：ACK 丢失、重复发送、Worker/NATS/Redis/节点重启、并发踢人/禁言、离线新群、撤回、旧消息补拉、房间序号缺口。
- 记录路由 fanout、Realtime 队列、PostgreSQL 房间锁等待、JetStream lag 和重连补拉指标。

### P2/P5：规模优化

- 群聊按规模分档：小群全量推送；大群只发轻量通知并由客户端 `after_seq` 拉取。
- 按 Realtime 节点聚合投递，避免每条消息逐成员查询 Redis；使用成员投影和批量连接查询。
- 实测热点群写入锁和 Outbox 发布延迟，再决定是否按房间分片或分区；不以增加 API 副本掩盖单房间锁瓶颈。
- 对 NATS JetStream 做集群副本、存储在离线/恢复、消费者积压、DLQ 重放演练。

## 6. 建议的更新后核心链路

```text
React
  │
  ├─ HTTP → 各业务服务（Identity / Collaboration / Social / Files / Notifications）
  └─ WSS  → Realtime Gateway
                │
                ├─ 认证后的聊天命令 → Collaboration
                ├─ Redis 连接租约 / presence
                ├─ JetStream 业务事件 → Realtime Router Worker
                └─ Core NATS 节点 subject → 当前节点 WebSocket 连接
                         │
                         ▼
                    Realtime 连接
                         │
                         ▼
                      客户端
```

消息写入路径：

```text
客户端生成 client_msg_id
  → Realtime Gateway 验证身份并提交 Collaboration
  → Collaboration 在 PostgreSQL 事务中：
      权限复验 + 幂等检查 + room_seq + 消息
      + 必要会话状态 + 变更日志 + Outbox
  → 提交成功后返回 persisted ACK
  → Collaboration Outbox Worker 发布 NATS JetStream
  → Realtime Router Worker 消费业务事件
  → 查询成员/权限版本 + Redis 节点租约
  → Core NATS 节点 subject → Realtime 连接 → 客户端
  → 客户端按 message_id/room_seq 合并；缺口/断线走统一同步
```

恢复路径：

```text
客户端重连或收到缺口
  → 订阅/缓冲实时事件
  → GET /sync?since=<opaque token>
  → 服务端组合 Collaboration/Notifications 增量
  → 客户端清空无权访问房间的缓存
  → 按 room_seq/version 合并消息与变更
```

## 7. 结论

当前 同频 不是“为了微服务而微服务”的架构：Collaboration 内部保留好友/群/消息事务边界，实时连接和后台任务按运行特性分离，PostgreSQL 作为恢复依据，NATS JetStream 与 Redis 职责分开，这些方向都有现实依据。

下一阶段最值得做的不是继续增加服务或基础设施，而是把以下协议落成可测试的规格：

- 在线路由归属、成员投影和权限版本；
- NATS Stream/subject/consumer 与失败/重放规则；
- 面向客户端的统一增量同步协议；
- 大群 fanout 分层；
- 以及从这些协议衍生出的故障注入和容量测试。

这样更能让架构从“职责看起来合理”推进到“在重复、乱序、重启和权限变更下可证明正确”。

## 8. 参考资料

- [Mattermost Application architecture](https://docs.mattermost.com/deployment-guide/application-architecture)
- [Mattermost High availability cluster-based deployment](https://docs.mattermost.com/deployment-guide/server/high-availability-cluster-based-deployment)
- [Rocket.Chat Microservices docs](https://github.com/rocketchat/docs/blob/22db3da53e494fd5b89e0278047256f8de6f6f3c/deploy/deploy-rocket.chat/scaling-rocket.chat/microservices.md)
- [Zulip Architectural overview](https://zulip.readthedocs.io/en/latest/overview/architecture-overview.html)
- [Zulip Real-time push and events](https://zulip.readthedocs.io/en/latest/subsystems/events-system.html)
- [Synapse Scaling via workers](https://matrix-org.github.io/synapse/v1.88/workers.html)
- [Dendrite GitHub](https://github.com/matrix-org/dendrite)
- [OpenIM Go module README](https://pkg.go.dev/github.com/openimsdk/open-im-server/v3)
- [OpenIM GitHub](https://github.com/openimsdk/open-im-server)
- [OpenIM 架构公开文章](https://cloud.tencent.cn/developer/article/1853605)
- [Stoat GitHub](https://github.com/stoatchat/stoatchat)
- [VoceChat 官网](https://voce.chat/)
- [VoceChat Rust GitHub](https://github.com/Privoce/vocechat-server-rust)
- [Tinode GitHub](https://github.com/tinode/chat)
- [Tinode Server API](https://github.com/tinode/chat/blob/fd8801cdea3f2984008b0cdf38a253060515ce04/docs/API.md)
- [NATS JetStream docs](https://docs.nats.io/concepts/jetstream)
