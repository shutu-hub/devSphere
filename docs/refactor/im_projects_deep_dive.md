# 同频（Syncwave）高质量开源 IM 项目逐项深度分析

日期：2026-12-16；工作分支：`refactor`；性质：公开资料调研与架构对比，不修改被调研项目。

2026-12-16 的本地仓库源码级复核见 [IM 源码级复核报告](im_source_research.md)；涉及 goim、Synapse 仓库版本、Openfire 插件边界、Stoat 可靠性与 Centrifugo 恢复语义的结论以源码复核报告和原始仓库为准。

调研范围与筛选标准：

- 有公开源码或官方架构文档，能够说明服务/模块边界、核心消息链路或同步模型；
- 覆盖不同形态：模块化单体、内部 Worker 拆分、完整微服务、轻量单进程、日志驱动架构；
- 选择对 同频 有参考价值的项目：Mattermost、Rocket.Chat、Zulip、Matrix Synapse/Dendrite、OpenIM、Stoat、VoceChat、Tinode。
- 飞书、微信等闭源产品不纳入可核验的内部架构事实；只在通用原则层面借鉴，不把外部推测当成其实现。
- 资料可能随项目版本变化；标注“公开文档”或“此前源码阅读”的结论有证据边界，最终裁剪到我们自己的设计前必须再次核对版本。

## 0. 横向速览

| 项目 | 语言/默认形态 | 核心模块/服务 | 持久化与事件 | 多端同步关键机制 |
|---|---|---|---|---|
| Mattermost | Go；模块化单体 + 同构节点 | REST API、WSS、认证/通知、数据管理 | PostgreSQL、S3/NAS；应用内在线通知 + 推送/邮件 | REST 历史/未读 + WSS 在线事件；官方架构未见单一用户级事件游标 |
| Rocket.Chat | Node.js/Meteor；单体 + 可选微服务 | 应用单体、stream-hub、ddp-streamer | MongoDB；实时变更流 | DDP 会话/订阅 + REST 历史；重连需要补拉 |
| Zulip | Python；单一逻辑服务器的内部组件拆分 | Django 业务、Tornado 推送、RabbitMQ、PG、Redis/memcached | PostgreSQL；RabbitMQ 事件队列 | 每客户端事件队列 + `queue_id` + `last_event_id` |
| Matrix Synapse | Python；单体 + Worker | API/sync、event persister、pusher、background、media、Redis replication | PostgreSQL 事件流；Redis 用于 worker 通信/缓存 | `/sync?since=<token>` 增量同步；事件流/房间事件图 |
| OpenIM | Go；完整微服务 | gateway、msgtransfer、push、cron、多个 RPC 服务 | MongoDB、Redis、Kafka、MinIO | 会话 seq/增量同步、离线推送、客户端本地存储 |
| Stoat | Rust；按运行职责拆服务 | delta REST、bonfire WS、autumn 文件、pushd、crond、core crates | MongoDB、Redis/KeyDB、RabbitMQ、S3、LiveKit | Bonfire Ready + WebSocket 事件；历史补拉；是否具备完整用户级持久同步游标需按版本核实 |
| VoceChat | Rust；轻量单进程 | 单服务 HTTP/API、SSE、本地存储 | SQLite/本地文件（公开资料/此前审查） | SSE 在线事件 + API；不以完整多节点同步目标见长 |
| Tinode | Go；IM router + store，可集群 | session、user、topic、storage adapter | MySQL/PostgreSQL/MongoDB 等可插拔适配器；topic seq | topic seq、会话/订阅、拉取历史；支持多客户端会话 |

## 1. Mattermost

### 1.1 边界与模块

Mattermost 官方架构将其划分为访问层、应用层和后端基础设施。应用层是一个具备模块化能力的 Mattermost Server：REST JSON API、认证/身份提供商、通知服务、数据管理服务和集群通信；HA 时部署多个同构 Mattermost 节点，配负载均衡、数据库副本、共享文件存储和代理。它不是按每个业务域拆成独立微服务的默认形态。

- 官方架构：[Application architecture](https://docs.mattermost.com/deployment-guide/application-architecture)
- HA：[High availability cluster-based deployment](https://docs.mattermost.com/deployment-guide/server/high-availability-cluster-based-deployment)

### 1.2 核心链路

1. 客户端通过 HTTPS 调用 REST API，通过 WSS 维持在线事件和通知。
2. 应用节点处理认证、频道/消息/文件等业务并读写 PostgreSQL；文件进入 S3/NAS 等共享对象存储。
3. 服务端通过 WSS 向在线客户端发送更新；离线或提醒场景走邮件/推送通知。
4. HA 节点共享数据库和文件存储；代理负责健康检查和连接转发；集群通信依赖同步时间和内部配置。

### 1.3 多端同步与消息处理

官方架构文档描述多端通过同一服务 API/WSS 工作，但未在应用架构层定义类似 Matrix `/sync` 或 Zulip 事件队列的统一用户级持久游标。客户端重连后的历史/未读补拉依赖 REST 查询和业务数据；WSS 是实时加速路径，不能代替持久历史。

### 1.4 借鉴与限制

**借鉴**：成熟 IM 不必先按业务域拆成大量微服务；模块化单体 + 同构节点 + 数据库副本 + 共享对象存储就能支撑生产 HA。数据库/文件/实时连接/通知分层清楚。

**限制**：单进程内模块化不等于跨域事务隔离；官方架构不直接解决高规模每用户增量游标、大规模群 fanout 或跨服务一致性。对 同频 而言，可借鉴其部署和模块边界，不照搬其业务模型。

## 2. Rocket.Chat

### 2.1 边界与模块

Rocket.Chat 主服务基于 Node.js/Meteor，使用 MongoDB；可选用微服务部署。官方 Microservices 文档中：

- `stream-hub`：接收来自 MongoDB 的实时变化/数据，并将事件流发送给各服务；服务按需要消费。
- `ddp-streamer`：处理所有 WebSocket/DDP 连接，客户端 WebSocket 连接应转发到该服务。
- 其余部署组件/网关/服务按官方部署文档装配；默认部署仍是单体，微服务是扩展选项。

资料：[Rocket.Chat microservices docs](https://github.com/rocketchat/docs/blob/22db3da53e494fd5b89e0278047256f8de6f6f3c/deploy/deploy-rocket.chat/scaling-rocket.chat/microservices.md)

### 2.2 核心链路

```text
客户端 REST / DDP
  → 应用服务业务处理
  → MongoDB 持久化
  → stream-hub 获取实时变更/数据
  → 相关业务服务 / ddp-streamer
  → 客户端 DDP/WebSocket
```

历史消息和业务查询通过 REST API；实时订阅通过 DDP。stream-hub 是“实时变化广播/解耦”层，不是独立的消息事实存储。

### 2.3 多端同步与消息处理

- 多端通过各自 DDP 连接/会话连接到 ddp-streamer；重连后需要恢复订阅、补拉历史并同步未读/状态。
- 官方架构文档重点在连接和变更流拆分，没有承诺单一用户级持久同步游标；因此不能把 stream-hub 消费成功等同于客户端已同步。
- 消息权威状态在 MongoDB；实时变更流是派生/加速层，需要处理重复、断开和旧连接订阅恢复。

### 2.4 借鉴与限制

**借鉴**：把 WebSocket 接入（ddp-streamer）和业务单体分离，连接数高时可以单独扩容；用变更流解耦多个消费者。

**限制**：MongoDB 文档模型与我们的强关系/事务模型不同；change stream/stream-hub 的方案必须另补持久游标、重放和客户端同步契约。若无独立 durable log，不能仅靠实时变更流实现生产级恢复。

## 3. Zulip

### 3.1 边界与模块

Zulip 是典型的“单一逻辑服务器 + 内部角色拆分”：

- **Django**：应用服务器，处理 REST API、业务逻辑和业务数据库写入。
- **Tornado**：异步服务器，专门承载大量长连接/长轮询和实时事件推送。
- **RabbitMQ**：应用服务器与 Tornado 推送系统之间的事件队列，也承载邮件、推送、分析等昂贵异步工作。
- **PostgreSQL**：业务事实数据库。
- **Redis/memcached/nginx**：缓存、协调和反向代理。

资料：[Zulip architecture overview](https://zulip.readthedocs.io/en/latest/overview/architecture-overview.html)

### 3.2 核心链路

```text
客户端注册事件队列 → 获取 queue_id + last_event_id
客户端调用 Django REST API（例如发送消息）
  → Django 业务校验 + PostgreSQL 事务写入
  → 事件进入 RabbitMQ
  → Tornado 长连接/长轮询推送事件
  → 客户端按 last_event_id 消费/恢复
```

- Tornado 不强求 WebSocket；其模型适合大量长-lived 的事件流或长轮询连接。
- 邮件、推送和分析等异步任务通过 RabbitMQ 与主请求线程解耦。
- `last_event_id`/事件队列使断线、重试和消息缺失可恢复；事件队列不是数据库永久消息历史的替代品。

资料：[Real-time push and events](https://zulip.readthedocs.io/en/latest/subsystems/events-system.html)

### 3.3 多端同步与消息处理

- 每个客户端连接/队列由服务端跟踪，使用 `queue_id` 和 `last_event_id` 接收增量事件；多端可分别维护队列和事件位置。
- 消息写入 PostgreSQL 是业务结果，Tornado 事件投递是异步加速；连接失败后客户端依赖事件位置和历史查询恢复。
- 事件顺序/重复由事件队列和客户端游标处理；实际业务仍需去重和状态校准。

### 3.4 借鉴与限制

**借鉴**：业务应用与长连接推送彻底分层；持久事件位置（`last_event_id`）是一等契约；昂贵副作用走队列和 Worker；单逻辑服务器也能支撑生产 IM。

**限制**：Zulip 的业务模型以 Stream/Topic 和长轮询为主，不是我们的群/好友关系模型；RabbitMQ 事件队列也不是客户端历史数据库。我们要实现 unified `/sync` 和房间变更日志，不应只复制一个事件队列。

## 4. Matrix Synapse 与 Dendrite

### 4.1 边界与模块

Matrix Synapse 是 Python/Twisted homeserver。小规模推荐单体；大规模可拆成 worker，多个进程共享同一个 PostgreSQL，通过 replication/Redis pub/sub 或 HTTP 协作。官方 workers 文档列出的角色包括：

- generic worker：可处理 `/sync`、部分客户端/联邦 API；
- event persister/stream writer：接收事件、写入数据库并更新事件流；events stream 实验性支持按 room ID 分片到多个 writer；
- pusher：处理推送通知；
- background worker：后台任务；
- media repository：媒体存储；
- federation sender 等联邦角色。

资料：[Synapse Workers](https://matrix-org.github.io/synapse/v1.88/workers.html)

Dendrite 是 Go 的 Matrix homeserver 实现，其 README 描述 append-only event logs，以及 writers 向日志追加、readers 从日志读取的解耦模型；可用于思考“日志驱动同步”，但其协议复杂度和联邦语义不适合直接移植到 同频。

资料：[Dendrite](https://github.com/matrix-org/dendrite)

### 4.2 核心链路

1. 客户端通过 Matrix Client API 向 homeserver 提交 room event/消息；event creator 校验并转交 event persister。
2. Event persister 按房间处理事件顺序/关联，持久化到 PostgreSQL 并更新事件流。
3. 客户端调用 `/sync?since=<token>` 获取自上次 token 以来的增量状态；首次/初始 sync 计算量大，官方建议优先路由并在负载高时隔离。
4. 推送 worker 负责推送通知；同步流和事件流是客户端恢复依据；联邦事件走独立的 federation workers。

### 4.3 多端同步与消息处理

- **核心参考**：`/sync?since=<token>` 是用户视角的统一增量协议；每个设备/客户端可独立保存 token，服务端返回房间、事件、状态和 limit 信息。
- `stream_ordering`/事件流用于在数据库中维护同步顺序；房间 DAG/状态解析属于 Matrix 联邦语义，不适用于普通 IM，但“事件先持久化，再从持久流同步”的原则适用。
- 初始同步（无 `since`）非常昂贵，官方建议单独 worker/路由，防止新设备登录拖垮现有用户同步。这提醒我们：大账号/大群初始同步必须限量、分页、快照或隔离。
- Redis pub/sub 用于 worker 间复制/缓存，不是持久业务事件真相；持久事实仍在 PostgreSQL。

### 4.4 借鉴与限制

**借鉴**：单一逻辑业务域可以拆成多个 worker 共享权威数据库，而不是为了扩容就把房间、成员、消息拆成多个服务数据库；`/sync` 作为客户端一等契约；事件流/room 分片；初始同步隔离；事件持久化与推送分离。

**限制**：Matrix 的房间 DAG、联邦、状态解析和加密复杂度高；worker 共享一个 PostgreSQL 的收益伴随单库容量与运维集中，不能直接宣扬为无限扩展。我们的 Collaboration 先保持本地事务，未来按 room 分片/分 Cell 时才改变数据布局。

## 5. OpenIM

### 5.1 边界与模块

OpenIM 是 Go 微服务化 IM 框架，open-im-server 模块/目录可见：

- 接入/业务入口：`openim-api`、`openim-msggateway`；
- 消息处理：`openim-msgtransfer`；
- 推送：`openim-push`；
- 定时任务：`openim-crontask`；
- RPC 域服务：auth、user、friend、group、msg、conversation、third 等；
- 依赖基础设施：Kafka、Redis、MongoDB、MinIO、Etcd 等。

资料：[OpenIM Go module README](https://pkg.go.dev/github.com/openimsdk/open-im-server/v3)、[OpenIM GitHub](https://github.com/openimsdk/open-im-server)

### 5.2 核心链路（公开资料描述）

```text
客户端 WebSocket / REST
  → openim-msggateway / openim-api
  → 消息 RPC / Kafka
  → openim-msgtransfer 消费
  → 分配/关联会话 seq、缓存、持久化到 MongoDB、触发推送
  → Redis / openim-push / 离线推送
  → 在线客户端或移动推送
```

公开架构文章描述了消息网关通过 MQ 解耦业务模块、消息写入 MQ 后返回成功，`msgtransfer` 消费后完成 seq、缓存、持久化和推送。部署资料中 Kafka 主题包括 `toRedis`、`toMongo`、`toPush`、`toOfflinePush` 等。

资料：[OpenIM 架构公开文章](https://cloud.tencent.cn/developer/article/1853605)、[OpenIM 部署文档（Kafka 主题）](https://docs.openim.io/docs/guides/deployment/source)

### 5.3 多端同步与消息处理

- OpenIM 的消息模型使用会话/消息序号（seq）和增量同步；客户端 SDK 有本地存储、会话、消息拉取和离线处理能力，适合客户端拉取增量。
- Kafka 承担消息处理/持久化/推送的阶段解耦，支持多消费者和异步处理；这提高了吞吐和松耦合，但也意味着“写入 MQ = 成功”的语义需要额外验证。
- 离线推送/多端同步与在线推送分开处理；客户端重连/登录/切换设备时以本地状态和服务器 seq 对齐。

### 5.4 借鉴与限制

**借鉴**：Gateway 与消息处理/推送分离；MQ 解耦多个后台消费者；会话 seq、离线消息、推送分阶段；面向开发者的开放 API/回调思路。

**限制**：其公开流程中的成功点（MQ 写入）早于最终持久化，不能直接满足 同频 的“PostgreSQL commit 后 `persisted` ACK”；我们的方案要把 MQ/Outbox 放在 PostgreSQL 事务之后。Kafka 的运维和消费语义也需独立验证，而不是因为功能齐全就引入。

## 6. Stoat

### 6.1 边界与模块

Stoat 的 Rust 后端仓库公开结构/此前提交检查显示，主要按运行职责拆分：

- `delta`：REST API 服务；
- `bonfire`：WebSocket 事件服务；
- `autumn`：文件服务；
- `pushd`：推送通知守护进程；
- `crond`：定时清理任务；
- 其他外部内容/代理角色及共享核心 crate；
- `crates/core/` 包含配置、数据库、权限、在线状态、文件等公共库（共享代码不代表共享服务数据库）。

基础设施包括 MongoDB、Redis/KeyDB、RabbitMQ、S3 兼容存储、LiveKit 等。资料：[Stoat GitHub](https://github.com/stoatchat/stoatchat)。

### 6.2 核心链路（此前源码阅读结论）

根据此前对公开仓库某提交（`a091f12`）的源码阅读：

1. 客户端通过 HTTP API `delta` 提交消息，做认证、频道权限校验、消息构造和数据库写入。
2. 消息写入数据库后，通过事件层发布到 Redis、并向 RabbitMQ 发布事件副本/通知。
3. `bonfire` 接收实时事件，并结合每条连接的状态/订阅推送给 WebSocket 客户端。
4. `pushd` 消费通知任务，处理未读提及/移动推送；`crond` 执行清理和 ACK 等后台任务。

这不是本轮重新审计的当前版本结论；具体提交行为以仓库代码再次核对为准。

### 6.3 多端同步与消息处理

- 建立连接后 `bonfire` 发送认证/Ready，维护每组连接状态、订阅和会话；断线由客户端重连。
- 实时事件通过 Redis/RabbitMQ 转发；MongoDB 存业务数据。实时事件和数据库不共享事务，因此部署/实现需要处理事件丢失或重复。
- 公开分析中没有足够证据证明它具备完整的跨服务用户级持久同步游标；不能把 Bonfire 的在线推送当作离线恢复协议。客户端历史补拉与重连策略需要按版本核实。

### 6.4 借鉴与限制

**借鉴**：Rust workspace + 服务按 REST/WebSocket/文件/推送/定时任务拆分；共享 core 库但不把所有表暴露给所有服务；媒体用 LiveKit；后台 Worker 独立部署。

**限制**：Stoat 的 Redis/RabbitMQ/Mongo 组合与我们的 PostgreSQL/Outbox/NATS 取舍不同；事件可靠性边界取决于其代码实现，不能仅按服务名称判断。我们应保留服务边界，但用 Outbox、持久同步日志、明确 ACK 语义补强。

## 7. VoceChat

### 7.1 边界与模块

VoceChat 是 Rust 编写的轻量私有化聊天服务；公开资料显示单程序、低资源占用，适合自部署。此前源码审查中，公开源码以 HTTP API + SSE 事件流 + SQLite/本地消息存储为主，模块集中在单个服务进程。

资料：[VoceChat 官网](https://voce.chat/)、[VoceChat Rust 仓库](https://github.com/Privoce/vocechat-server-rust)。

### 7.2 核心链路与同步

- HTTP API 负责认证、会话/消息/文件等业务；
- SSE（Server-Sent Events）负责向在线客户端推送事件；
- 本地数据库/文件存储保存消息和元数据；适合单机单实例部署。
- 多端同步以在线 SSE 事件 + API 历史为主；没有面向大规模多节点/分布式游标的设计目标。公开源码版本与新版二进制的关系使用前需核对。

### 7.3 借鉴与限制

**借鉴**：Rust 可以做出小而完整的 IM；轻量服务在小规模/私有部署时可降低组件数量；SSE 对低复杂度实时通知足够。

**限制**：单进程本地存储无法直接满足我们的多节点、高并发、可水平扩展和完整离线同步目标；SSE 无法替代持久可靠同步协议。

## 8. Tinode

### 8.1 边界与模块

Tinode 是 Go 编写的 IM 服务器，官方描述为 IM router + store，核心概念是：

- **Session**：客户端到服务器的网络连接（WebSocket/长轮询等）；
- **User**：用户；
- **Topic**：命名通信通道，负责在 sessions 之间路由内容；可一对一、群组等；
- **Storage adapter**：MySQL/MariaDB、PostgreSQL、MongoDB、RethinkDB 等多数据库适配；
- 支持集群/分片和 failover（具体版本能力按项目文档）。

资料：[Tinode GitHub](https://github.com/tinode/chat)、[Tinode Server API](https://github.com/tinode/chat/blob/fd8801cdea3f2984008b0cdf38a253060515ce04/docs/API.md)。

### 8.2 核心链路与多端同步

- 客户端连接建立 session，再通过 `{sub}` 创建/订阅/附加到 topic；
- topic 有服务端分配的递增 `seq`，消息通过 `{data}` 路由给附加 sessions；
- 客户端用 `{get what="data"}` 按 seq/条件拉取历史，支持 `before_id` 等游标字段；多设备/多 session 可附加到同一 topic；
- 客户端也可使用本地缓存/会话状态配合 seq 拉取增量；具体多端一致性需按当前版本服务端/客户端实现核验。

### 8.3 借鉴与限制

**借鉴**：topic/seq 模型简单直接；session/topic router 与存储 adapter 分离；可插拔数据库和集群思想适合研究；多客户端订阅同一 topic 是轻量多端路线。

**限制**：需要核对 Tinode 是否满足我们生产级的持久同步日志、精确幂等/事务、权限版本、NATS/Outbox 等要求；公开 API 文档不等于生产级故障恢复证明。我们保留房间/群组模型，不照搬 topic 抽象到所有业务。

## 9. 共同规律与对 同频 的直接结论

### 9.1 所有项目都体现的规律

1. **消息持久化是事实，实时推送只是加速。** Zulip 的 `last_event_id`、Matrix 的 `/sync` token、OpenIM 的 seq、Tinode 的 topic seq 都说明必须存在增量恢复协议；Stoat/VoceChat 的在线 WS/SSE 不能单独证明离线同步完整。
2. **连接接入层应独立于业务核心。** Rocket.Chat 的 ddp-streamer、Zulip 的 Tornado、Stoat 的 bonfire、Synapse 的 sync/workers 都支持这一点；Mattermost 则用同构节点同时承载 API/WSS，是另一种成本权衡。
3. **服务数量要服从业务与运维收益。** Mattermost/Zulip/Synapse 先保持逻辑核心，再拆 worker；OpenIM/Stoat 拆得更细。同频 的六类服务是长期边界，但首期应允许每个服务作为单进程实现 API/Worker，再按瓶颈扩容。
4. **事件队列不是永久消息历史。** Zulip 的 RabbitMQ、Rocket.Chat 的 stream-hub、OpenIM 的 Kafka、Stoat 的事件通道都承担分发/处理；客户端历史恢复依赖数据库或持久同步日志。我们的 JetStream 也是分发层，不是消息权威存储。
5. **多端同步必须区分消息创建、消息变更、成员/房间变化和通知。** 单一 `room_seq` 不够；需要用户控制游标、房间变更游标、通知游标，并通过统一不透明同步接口对客户端隐藏服务边界。
6. **初始同步和大群 fanout 需要隔离。** Matrix 明确把 initial sync 与增量 sync 分开、按用户路由以提高效率；我们的统一 `/sync` 也必须区分初始快照与增量、限制每次返回量，且大群采用轻量通知 + 拉取。
7. **权限和身份必须由业务 owner 决定。** 不能让 Realtime 按握手时身份永久放行；Stoat 的 bonfire 连接状态、Matrix 的 room state、OpenIM 的 RPC 域服务都提示权限检查要覆盖实时路径与资源访问；我们的成员/权限版本应贯穿发送、路由、Gateway 和同步。

### 9.2 我们保留什么、修正什么

| 主题 | 我们的决定 | 对开源实践的取舍 |
|---|---|---|
| 服务拆分 | Identity、Collaboration、Social、Files、Notifications、Realtime（Gateway + Router） | 借鉴 Stoat/OpenIM 的职责拆分，也借鉴 Mattermost/Zulip/Synapse 的“先核心后 worker”部署节奏 |
| 消息写入 | PostgreSQL 事务 + Outbox，提交后返回 persisted ACK | 不照搬 OpenIM“写 MQ 即成功”；保留我们更强的提交语义 |
| 事件总线 | NATS JetStream 业务事件 + Core NATS 节点瞬时投递 | Zulip/OpenIM/Stoat 证明事件总线应独立；NATS 是当前确定选型，Stream/consumer 细节要冻结 |
| 同步 | room_seq + 变更日志 + 用户控制日志 + 通知游标，对外统一 `/sync` 不透明 token | 借鉴 Matrix `/sync`、Zulip `last_event_id`、OpenIM/Tinode seq；不把内部服务游标暴露给 React |
| 在线路由 | Realtime Router Worker，成员/权限投影 + Redis 租约 + Core NATS | 借鉴 Stoat bonfire/OpenIM gateway 与 push 分离；避免 Collaboration 感知 socket 细节 |
| 大群 | 小群全量推送；大群轻量信号 + 增量拉取 | 防止 Stoat/OpenIM 式全量/阶段 fanout 在热点群放大；阈值实测 |
| 文件/通知/RTC | Files/Notifications 独立；媒体使用外部 SFU/TURN；RTC 信令归 Realtime | 与 Stoat 的 autumn/pushd/LiveKit 思路一致；媒体不自研编码基础设施 |
| 数据存储 | 每业务服务独立 PostgreSQL database；规模后按房间/时间分区、分片 | 不同于 Mattermost/Zulip/Synapse 的单共享库，也不同于 OpenIM/Stoat 的 Mongo 主模型；满足强关系/事务和未来独立扩展 |
| 搜索/治理/开放平台 | 独立投影/可演进模块，不阻塞消息主链路 | 借鉴各项目强实时与后台任务分离；作为完整 IM 系统的后续扩展边界 |

## 10. 对 同频 的目标结论

1. **生产级 IM 的核心不是服务数量，而是消息不变量和恢复能力。** 必须先冻结持久化/ACK、幂等、房间顺序、统一同步、权限版本和故障恢复，再实现功能。
2. **我们可以对标大型生产级项目，但不应未经实证照抄其内部实现。** 选择 Mattermost/Zulip/Synapse 的可运维拆分经验，结合 OpenIM/Stoat 的服务职责和 NATS JetStream 选型，保留我们自己的 PostgreSQL 事务边界。
3. **完整系统还需要搜索、治理、开放平台、管理与灾备。** 这些能力作为可演进模块/服务边界纳入目标，但不能破坏核心服务和消息链路。
4. **下一步应把这些结论转成 OpenSpec 规格与验收计划：** 先冻结核心协议和失败矩阵，再建设 P1 聊天闭环，最后扩展完整系统能力。

## 11. 参考链接

- [Mattermost Application architecture](https://docs.mattermost.com/deployment-guide/application-architecture)
- [Mattermost HA cluster deployment](https://docs.mattermost.com/deployment-guide/server/high-availability-cluster-based-deployment)
- [Rocket.Chat microservices overview](https://github.com/rocketchat/docs/blob/22db3da53e494fd5b89e0278047256f8de6f6f3c/deploy/deploy-rocket.chat/scaling-rocket.chat/microservices.md)
- [Zulip architecture overview](https://zulip.readthedocs.io/en/latest/overview/architecture-overview.html)
- [Zulip events system](https://zulip.readthedocs.io/en/latest/subsystems/events-system.html)
- [Synapse workers](https://matrix-org.github.io/synapse/v1.88/workers.html)
- [Dendrite](https://github.com/matrix-org/dendrite)
- [OpenIM Go module README](https://pkg.go.dev/github.com/openimsdk/open-im-server/v3)
- [OpenIM GitHub](https://github.com/openimsdk/open-im-server)
- [OpenIM architecture article](https://cloud.tencent.cn/developer/article/1853605)
- [OpenIM deployment docs](https://docs.openim.io/docs/guides/deployment/source)
- [Stoat GitHub](https://github.com/stoatchat/stoatchat)
- [VoceChat](https://voce.chat/)
- [VoceChat Rust GitHub](https://github.com/Privoce/vocechat-server-rust)
- [Tinode GitHub](https://github.com/tinode/chat)
- [Tinode Server API](https://github.com/tinode/chat/blob/fd8801cdea3f2984008b0cdf38a253060515ce04/docs/API.md)
