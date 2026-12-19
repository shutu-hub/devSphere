# 分布式 IM 深度调研：Go、Java 与 Rust 生态

日期：2026-12-16；工作分支：`refactor`；性质：公开资料调研与架构映射，尚未修改业务代码。

关联：[生产级目标架构](production_architecture.md)、[高质量开源 IM 逐项深度分析](im_projects_deep_dive.md)、[P1 核心消息链路与骨架设计](core-message-skeleton-design.md)。

**源码级复核（2026-12-16）见 [IM 源码级复核报告](im_source_research.md)**；本文早期公开资料摘要在具体实现细节（尤其 goim、Openfire、Stoat、Synapse 仓库版本）上以源码复核报告为准。

> 说明：本调研依据公开源码、官方文档和公开架构文章；不同项目版本差异较大，特别是分布式存储架构可能随版本演进。本文用于提取架构模式，不把任何项目当作“必须照抄”的标准；涉及新版本的具体实现，实施前需按锁定版本再次核验源码。

## 1. Go 生态项目

### 1.1 OpenIM：微服务 + Kafka 消息管线

OpenIM 是 Go 的 IM 框架，公开模块包含 `openim-api`、`openim-msggateway`、`openim-msgtransfer`、`openim-push`、`openim-crontask`，以及 auth/user/friend/group/msg/conversation 等 RPC 服务；依赖 Kafka、Redis、MongoDB、MinIO、Etcd 等。消息链路公开描述为客户端接入网关/API，通过消息 RPC/Kafka，由 `msgtransfer` 消费并处理会话 seq、缓存、持久化和推送，离线推送与通知分开。OpenIM SDK 使用本地存储和会话 seq 与服务端增量同步，公开架构文章把按用户记录同步变化的做法称为 write-diffusion sync。

架构启示：业务接入和消息后处理分阶段，网关与消息处理/推送可独立扩容；seq 是客户端增量同步的核心；MQ 用于解耦持久化、缓存、推送和离线下发，但这不等于 MQ 可以作为业务事务真相。OpenIM 的公开链路把“消息进入 MQ”作为发送成功点之一，而 Syncwave 必须坚持 PostgreSQL 提交后才返回 `persisted` ACK。

资料：[OpenIM Go module README](https://pkg.go.dev/github.com/openimsdk/open-im-server/v3)、[OpenIM 架构公开文章](https://cloud.tencent.cn/developer/article/1853605)、[OpenIM Write Diffusion Sync](https://doc.rentsoft.cn/blog/golang/architectural/7)。

### 1.2 WuKongIM：Channel + Slot Raft + 内置消息日志

WuKongIM 是 Go 编写的分布式实时通信服务，业务概念以消息、频道（Channel）、用户、设备、会话为核心。它当前公开文档/README 描述：新版集群以 Controller、Slot、Channel 为核心；Slot Raft Group 对用户、频道、成员关系、会话、插件绑定和 Channel 运行时元数据进行分片，默认通过 256 个逻辑 Hash Slot 路由；Channel 维护有序消息日志、副本、提交进度和保留边界；存储使用 Pebble 作为本地持久化的一部分，Controller/Slot/Channel 使用多节点复制模型；Proxy Node 客户端接入与 Data Node 存储处理分离。

架构启示：把“频道/房间的消息日志和顺序”作为一等模型，而不是所有业务表都按某个全局数据库切分；用 slot/raft 管理元数据分片、用 channel 状态机维护每频道顺序和副本；客户端连接节点和持久数据节点可以分工。对本项目来说，不需要马上自研 Raft/自定义存储，但 Channel/房间作为顺序边界、按房间分片、独立消息日志和 Proxy/Data 角色分离的思想值得吸收。

资料：[WuKongIM GitHub](https://github.com/WuKongIM/WuKongIM)、[WuKongIM 核心概念](https://origin-docs.githubim.com/zh/guide/core-concepts/)、[WuKongIM 文档](https://origin-docs.githubim.com/zh/)。

### 1.3 goim：连接/推送集群与 Bucket（旧版本参考）

本次克隆的 `Terry-Mao/goim` HEAD 为 2022 年旧版本。源码实际只有 `cmd/comet`、`cmd/logic`、`cmd/job` 入口；README 提到的 Router 模块不在当前代码中。logic 在 Redis 中保存连接 `key/mid → comet` 映射（TTL 约 30 分钟），job 消费 Kafka 把推送分发给 comet；comet 按 cityhash 把连接分到 Bucket，Bucket 内有 channel map 与 room map，房间广播通过有界 routine channel 分片，连接信号队列满会丢消息。发送端 `Operate` 默认分支只记录日志，源码保留 `TODO ack ok&failed`；没有消息持久化、业务 seq、全局同步或业务 ACK。

架构启示仅限于：高并发连接层可按 bucket/shard 管理连接，房间 fanout 可分片，接入层与异步推送 worker 分离。**不能把 goim 当作完整 IM 消息架构或同步/ACK 模板**；它的在线映射/无持久化推送模型与 Syncwave 的 PG 事实源、Outbox、权限版本和持久 `/sync` 有本质区别。

资料：[goim GitHub](https://github.com/Terry-Mao/goim)；公开架构文章：[socket 长连接技术实践](https://cloud.tencent.com.cn/developer/article/2664975)、[bilibili goim 实践](https://cloud.tencent.cn/developer/article/1679213)。

### 1.4 Mattermost：同构节点 + PostgreSQL + HTTP/WSS

Mattermost 是 Go 的协作平台，官方架构以同构 Mattermost Server 节点、负载均衡、PostgreSQL 主从/副本、S3/NAS 文件存储和 WSS 为基础；它不是一个默认按业务域大量拆分的微服务系统。即时消息、频道、用户、文件等业务主要落在共享数据库模型；消息主要保存于 PostgreSQL 的关系表中，历史/未读/搜索等通过数据库查询和副本扩展。

消息存储启示：关系型数据库完全能承载成熟聊天产品；消息表与频道、用户、成员/已读等关系表结合，通过索引和查询设计支撑历史；但大型部署需要数据库读副本、搜索、归档和文件存储分离。多端同步主要依赖 REST 历史/未读补拉与在线 WebSocket 事件，官方架构没有声称单一用户级持久事件游标。

资料：[Mattermost architecture](https://docs.mattermost.com/deployment-guide/application-architecture)、[Mattermost HA](https://docs.mattermost.com/deployment-guide/server/high-availability-cluster-based-deployment)。

## 2. Java 生态项目与 Netty 模式

### 2.1 MPush：Netty 接入、网关/调度分离、背压水位

MPush 是 Java 的实时消息推送系统，公开配置/资料显示使用 Netty（`epoll-provider=netty` 或 JDK NIO）、Gateway 服务、连接/网关配置、写缓冲水位（write-buffer-water-mark）和流量整形；项目还包含 alloc 调度器和 mpns 推送中心等模块。它体现的典型 Java 高并发网络设计是：Netty EventLoop 管理连接，Channel/Pipeline 处理协议，读写缓冲有高/低水位做背压，网关/调度/推送按职责分离。

需要注意：MPush 类开源项目较多为历史项目，版本活跃度、依赖与安全基线需在使用时核查；其架构模式可参考，不宜不加评估直接作为现代生产底座。

资料：[MPush GitHub](https://github.com/narutoPro/mpush)、[MPush 配置/模块资料](https://github.com/mpusher/mpush/tree/faf10554ef45266aeada5a890c30683fc54c94d8)。

### 2.2 Openfire：XMPP、Netty、资源绑定与外部集群插件

Openfire 核心是 Java/XMPP 服务：使用 Netty NIO（boss/IO worker/阻塞业务线程组）处理 TCP 连接，核心提供多资源（resource）会话、路由、离线消息、Stream Management 和集群 SPI。**当前克隆的核心不包含完整 1:1 消息归档表或 Hazelcast 实现**；MAM/消息归档与 Hazelcast 集群由外部插件提供，需另行核查插件源码。核心 `ofOffline` 按 username 存储，用户 available 后一次读取并删除；没有 per-device ack 或持久同步游标。路由表节点路由通过外部集群插件任务转发，核心集群任务没有持久投递保证。

架构启示：多设备可建模为“用户 + 资源/设备 + 连接”；Netty 的 I/O 与阻塞业务线程隔离、pipeline 流量整形/超时/心跳、多资源在线选择值得参考。但 Openfire 的离线 delete-on-fetch、内核无完整消息归档、进程内 Stream Management 与外部集群插件不适合作为 Syncwave 的消息/多端同步模板；XMPP/XML 协议复杂度也不纳入首期。

资料：[Openfire GitHub](https://github.com/igniterealtime/Openfire)。

### 2.3 Netty 的职责到底对应 Rust 什么

Netty 不是一个“聊天框架”，它是 Java 的异步 NIO 网络框架，核心概念是 EventLoop（线程亲和事件循环）、Channel（连接）、ChannelPipeline/Handler（协议处理链）、ByteBuf（池化缓冲区）、ChannelGroup/连接表和读写水位。Java IM 项目中的 Netty 通常承担接入层：TCP/TLS/WebSocket 连接、帧编解码、心跳、连接关闭、发送缓冲区。

Rust 不要求寻找一个与 Netty 一一对应的单体框架；Rust 生态把这些职责拆成可组合组件：Tokio 提供运行时和异步 I/O，Hyper/Axum/Actix Web 提供 HTTP/WebSocket，Tower 提供中间件（超时、限流、负载均衡、缓冲），Tokio/Tungstenite/FastWebsockets 提供 WebSocket 协议，Tokio codec/Bytes 处理自定义帧，Tonic 提供 gRPC/HTTP2，Quinn 提供 QUIC，SQLx/async-nats/redis-rs 负责外部依赖。对应关系如下：

| Netty 概念 | Rust 对应 |
|---|---|
| EventLoop/异步 I/O | Tokio runtime、Tokio IO driver |
| Channel/连接 | `WebSocketStream`/`axum::extract::ws::WebSocket` + 连接状态 |
| ChannelPipeline/Handler | Tower `Layer`/`Service`（HTTP 中间件）或显式 inbound/outbound 处理器 |
| ByteBuf/池化缓冲 | `bytes::Bytes`/`BytesMut`、`tokio_util::codec` |
| 写队列/水位 | 每连接有界 `tokio::sync::mpsc` + writer task；有界队列产生背压 |
| ChannelGroup/连接表 | 节点内分片连接注册表（user/device/connection 索引） |
| IdleStateHandler/心跳 | `tokio::time` 定时器 + `select!`/心跳 task |
| 优雅关闭 | cancellation token + task join + 数据源关闭 |

Rust WebSocket 实现可选用 `axum::extract::ws`（与 Axum 集成，使用方便）、`tokio-tungstenite`（底层/独立网关常用）或 `fastwebsockets`（最小化、面向高性能的 RFC 6455 实现，支持 FragmentCollector 等）；选择应以集成成本、协议特性（压缩、扩展、消息大小）和压测为准。Tower 文档明确其定位是可组合 Service/Layer 中间件，而不是独立服务器。Tokio 的 `mpsc` 文档明确有界 channel 在满时会等待/阻塞，提供背压；不要用无边界的每连接发送队列。

资料：[Tokio mpsc](https://docs.rs/tokio/latest/tokio/sync/mpsc/index.html)、[Tower](https://docs.rs/tower/latest/tower/)、[Axum WebSocket](https://docs.rs/axum/latest/axum/extract/ws/index.html)、[tokio-tungstenite](https://docs.rs/tokio-tungstenite/latest/tokio_tungstenite/)、[fastwebsockets](https://docs.rs/fastwebsockets/latest/fastwebsockets/)、[Tonic](https://docs.rs/tonic/latest/tonic/)、[Quinn](https://docs.rs/quinn/latest/quinn/)。

## 3. 消息表与存储模型对比

成熟 IM 的存储大体有几类，不必拘泥于“所有消息都放一个格式”：

| 模型 | 代表 | 设计 | 优点 | 风险/成本 |
|---|---|---|---|---|
| 关系型消息表 + 按用户状态表 | Zulip、Mattermost | `message` 存消息；`user_message`/成员状态存每个用户的未读/已读/标星等；频道/房间作为关联 | 查询灵活、约束/事务强、适合关系业务 | 大群每成员行会膨胀；大表需要索引、分区、读写分离 |
| 关系型消息表 + 房间/用户序号 | Syncwave、部分现代系统 | `messages` 一行一条，`room_seq` 顺序，`room_members` 存 last_read/可见边界；大群不复制每成员消息 | 少写放大、强事务、易恢复、适合按房间分片 | 房间热点写入需锁/分片；跨房间列表需索引/目录 |
| 每频道消息日志/片段存储 | WuKongIM、部分专门 IM 引擎 | Channel 维护有序日志/副本/保留边界，独立于外置数据库 | 顺序和分区天然，扩展/复制模型清晰 | 引入自定义存储/复制能力，和关系业务/事务的集成成本高 |
| 文档/集合存储 | OpenIM、部分 Mongo IM | 会话/消息文档，seq、时间、会话索引；Redis 缓存 | 模型灵活、水平分片简单 | 约束/事务/复杂关系弱，应用需补一致性 |
| 内存连接 + 持久存储 | goim/网关系统 | 连接只在接入节点内存，路由/订阅按 bucket；消息靠 DB/MQ/历史 | 接入层轻、连接扩展直接 | 连接节点无业务真相；节点丢失、重连和同步要独立处理 |

### 3.1 Zulip 的 Message + UserMessage

Zulip 源码模型把消息本体放在 `Message`，并为每个接收用户建立 `UserMessage` 记录（含已读/标星等 per-user 状态）；`UserMessage` 是安装中最大的表之一。它能高效查询“某个用户最近消息/未读”，代价是消息接收者的写放大。这个模型适合需要每用户收件箱/每用户未读语义的产品，但在大群中写放大明显。

资料：[Zulip 模型公开源码](https://github.com/zulip/zulip/blob/08ed1b460524758be372ab040fbdbd1d29c14296/zerver/models.py)。

### 3.2 Syncwave 应采用的模型

P1 采用“消息本体 + 房间序号 + 成员/已读状态”而不是为每个接收者复制完整消息：

- `messages`：一行一条，带 `message_id`、`room_id`、`sender_id`、`client_msg_id`、`room_seq`、类型/内容、版本/状态、创建/更新时间。
- `rooms`：房间类型、名称、`last_seq`、`acl_version`。
- `room_members`：用户当前/历史成员、角色、`membership_epoch`、`joined_at`、`left_at`、`last_read_seq`。
- `room_mutation_log` / `user_control_log`：用于统一增量同步；同步游标按提交顺序分配，不能直接使用 identity 自增作为提交水位。
- `outbox_events`：消息和事件同事务写入，Worker 发布到 JetStream；后续有消费者时才增加对应 `inbox_events`。

这种模型事务边界简单、没有大群逐成员消息副本爆炸，并且 `room_seq` 天然作为房间分片/历史索引的一部分。未来如果消息量增长，以房间/时间分区、归档冷存储、按 `room_id` 分片为主要演进路径；需要公开搜索时通过异步索引投影，不阻塞写入。读已读/未读可按成员维度维护，但大型群尽量避免每次消息更新所有成员行的未读计数。

## 4. 连接管理与水平扩展

### 4.1 单节点连接管理

每条连接应有：稳定 `connection_id`、用户/设备/会话身份、认证状态、订阅/房间信息（如有）、最后活跃时间、心跳、心跳租约、出站有界队列、慢客户端计数和指标。读任务负责收帧、协议校验、认证后命令；写任务负责从队列取帧并写 socket，两者可拆成任务或使用 select。**禁止**在请求任务里直接无限阻塞写 socket，禁止无界队列；队列满时明确降级/断开/限速，随后依赖同步恢复。

Java/Netty 用 EventLoop 线程亲和、Pipeline、watermark、IdleStateHandler 处理这些问题；Go 常用每个连接 goroutine 或网络轮询，配 channel 和超时；Rust 用 Tokio task + 有界 mpsc + cancel token + `select!` + 定时器，连接表和 socket 归属明确。三者本质相同：**连接状态局部化、I/O 异步、写队列有界、关闭可清理。**

### 4.2 多节点与路由

连接节点本身不保存权威业务数据，连接位置作为派生态维护。Node 在启动时注册自身（如 `node_id`、地址、健康/租约），每条连接建立时更新 `(user_id, device_id, connection_id, node_id, expires_at)` 租约。Router 消费业务事件后聚合目标节点，通过 Core NATS 节点 subject 或内部 RPC 下发；Gateway 节点只处理本地连接。用户重连可以落到任意 Gateway 节点，客户端通过 `/sync` 恢复，不要求粘性 session 或跨节点锁。

扩展时不要先把连接放到一个全局 map 或每个节点广播所有消息：节点内使用分片/sharded registry，Router 批量查租约并按节点聚合；大群改为轻量通知 + 客户端拉取；节点故障由租约过期 + 客户端重连 + 同步补拉恢复。需要动态路由时，可用服务发现/注册中心/Redis 路由表，但路由表必须可重建，不能成为消息投递的唯一真相。

### 4.3 连接节点故障与同步

连接节点崩溃不是消息丢失事件：消息已由 PostgreSQL 持久化，节点租约过期后 Router 不再向它推送，客户端重连其他节点并走 `/sync`。只有“实时事件未到达”需要补拉，不能通过无限重发历史给离线设备来解决；服务端不为离线设备永久保存每设备副本。大群应限制一次性 fanout，按规模切换为信号拉取。

## 5. 多端同步与消息处理对比

| 项目/方案 | 同步依据 | 覆盖范围 | 多端 | 备注 |
|---|---|---|---|---|
| Matrix Synapse | `/sync?since=token` | 房间事件、状态、设备/账户数据增量 | 每设备独立 token | 初始同步昂贵，需隔离/分页 |
| Zulip | 事件队列 + `last_event_id` | 在线事件、消息/状态更新 | 客户端队列表 | RabbitMQ/Tornado 推送 |
| OpenIM | 会话 seq + 本地 SDK 游标 | 会话消息/离线同步 | 客户端本地存储 | 公开资料强调 write-diffusion sync |
| Tinode | topic seq + 历史拉取 | topic 消息/状态 | 多 session | 多端一致性需按版本核验 |
| WuKongIM | 频道消息 seq + 会话/设备模型 | 消息、离线同步 | 设备/会话概念 | 新版本自建 Pebble/Raft 存储 |
| Mattermost/Rocket.Chat/Stoat | 业务数据库 + 实时事件 + 历史接口 | 历史/未读/实时 | 多会话/多设备 | 公开架构不一定承诺统一持久用户游标 |

Syncwave 采用比“只保存 room_seq”更完整的同步模型：`room_seq` 负责房间新消息和历史；房间变更日志负责编辑/撤回/房间变化；用户控制日志负责新房间、成员移除、好友申请、会话隐藏/清除历史/已读变化；通知游标独立归 Notifications。对外只有一个不透明 `/sync` token，内部可组合多个服务游标；游标过期返回 `reset_required`。重连先缓冲实时事件，再按同步水位校准，合并时按 `message_id`/`room_seq`/实体版本去重排序，不能只相信 WebSocket 推送。

## 6. 协议选择

### 6.1 传输与应用层协议

- **客户端 ↔ 服务端**：首选 **WebSocket over TLS**（RFC 6455）；REST/查询使用 HTTP/JSON。WebSocket 是经过长期验证的双向长连接标准，浏览器、移动端和 Rust/TypeScript 生态支持完整。SSE 适合服务端单向事件流，但客户端发送命令、已读、心跳等仍需 HTTP，不适合作为主双向连接替代品。
- **应用层协议**：IM 没有必须采用的唯一应用层协议。OpenIM/WuKongIM 等通常定义自己的帧/消息格式；Mattermost 使用 JSON WSS；Stoat 使用 JSON（公开资料还提到 MessagePack）。Syncwave 可以采用版本化 envelope：`version`/`type`/`request_id`/`event_id` + 业务 payload。高并发/移动流量优先时用 **Protobuf 二进制 WebSocket 帧**（Rust `prost`/`tonic-build`、前端生成代码）；首期以快速落地为目标也可以用严格 schema 的 JSON，但必须版本化并预留向二进制兼容迁移的窗口。不要自创 TCP 二进制协议，除非有明确的移动网络/性能需求和长期协议团队。
- **内部服务**：同步命令/查询优先版本化 HTTP/JSON 或 gRPC/Tonic（有明确性能和 schema 收益时）；异步事件用 NATS JetStream；节点瞬时推送用 Core NATS；文件上传下载用 HTTPS 预签名/S3 协议。
- **其他成熟标准**：gRPC/HTTP2 适合内部 RPC，Tonic 是 Rust 的 gRPC over HTTP/2 实现；QUIC/Quinn 适合移动网络改善连接迁移/多路复用，但可采用性取决于客户端、网络中间盒和团队运维，不能因为它“新”就替换 WebSocket；MQTT 适合 IoT/推送受限设备，不是通用多人 IM 的首选；XMPP/Matrix 适合需要开放联邦互操作的产品，但协议/联邦/状态复杂度不属于 Syncwave 首期。

### 6.2 Rust WebSocket/协议实现选项

- `axum::extract::ws`：与 Axum 集成好，适合作为 P1 统一 HTTP/WS 服务入口；支持 split 读写并发。
- `tokio-tungstenite`：基于 Tungstenite 的 Tokio WebSocket，适合独立网关或需要底层控制；实现 Stream/Sink。
- `fastwebsockets`：最小化高性能 RFC 6455 实现，可选作压测后的网关优化候选；注意其默认不复用压缩/扩展行为，按需选择。
- `Tower`：HTTP 中间件组合，不负责 IM 业务；`tokio_util::codec` + `bytes` 用于自定义帧编解码。
- `tokio::sync::mpsc`：每连接有界写队列/背压；`CancellationToken`/`select!` 处理取消、心跳和优雅关闭。

## 7. 对 Syncwave 的落地结论

1. **保持现有核心选择**：Collaboration PostgreSQL 本地事务 + `room_seq` + 同步日志 + Outbox；JetStream 持久事件；Redis 租约；Core NATS 瞬时节点推送；Realtime Gateway/Router 分离。参考 WuKongIM 的房间/频道顺序与分片思想，但不自研 Raft 存储；参考 OpenIM 的网关/msgtransfer/push 分离，但不把 MQ 写入当作业务提交完成。
2. **消息表先收敛为关系模型**：`rooms` + `room_members` + `messages` + 同步日志 + `outbox_events`；不在首期为大群复制每成员消息行。后续按房间/时间分区、归档、分片，热点房间独立分片；具体容量由压测冻结。
3. **连接管理层采用 Rust 组合栈**：Tokio/Axum 或独立网关 + WebSocket 库 + 有界 mpsc + 连接注册表 + Redis 租约；不需要寻找 Netty 单体替代品，也不用引入复杂 actor 框架作为默认。若自定义帧/超高性能需求，评估 `tokio-tungstenite`、`fastwebsockets` 和 `tokio_util::codec` 的压测结果。
4. **多端同步以统一 `/sync` 为对外协议**：内部组合房间序号、变更日志、用户控制日志和通知游标；游标不透明、版本化、可过期重置；实时推送永远只是加速。
5. **协议建议**：P1 用 WebSocket over TLS + 版本化 envelope；HTTP REST JSON；内部按需 gRPC/Tonic；避免自研 TCP 协议。应用载荷可在 Protobuf 与严格 JSON 之间按移动端性能和开发成本冻结，不能在未定义版本/错误/重连语义前开始编码。
6. **下一步 P0 冻结项**：连接到节点的租约协议、成员投影刷新/撤销语义、Stream/subject/durable consumer、同步 token/过期规则、大群 fanout 阈值、WS 帧 schema 与背压/关闭码。

## 8. 参考链接

- [OpenIM Go module](https://pkg.go.dev/github.com/openimsdk/open-im-server/v3)
- [OpenIM GitHub](https://github.com/openimsdk/open-im-server)
- [OpenIM architecture article](https://cloud.tencent.cn/developer/article/1853605)
- [OpenIM Write Diffusion Sync](https://doc.rentsoft.cn/blog/golang/architectural/7)
- [WuKongIM GitHub](https://github.com/WuKongIM/WuKongIM)
- [WuKongIM 核心概念](https://origin-docs.githubim.com/zh/guide/core-concepts/)
- [WuKongIM 文档](https://origin-docs.githubim.com/zh/)
- [goim GitHub](https://github.com/Terry-Mao/goim)
- [goim/bilibili 文章](https://cloud.tencent.cn/developer/article/1679213)
- [Mattermost architecture](https://docs.mattermost.com/deployment-guide/application-architecture)
- [Mattermost HA](https://docs.mattermost.com/deployment-guide/server/high-availability-cluster-based-deployment)
- [Zulip 模型源码](https://github.com/zulip/zulip/blob/08ed1b460524758be372ab040fbdbd1d29c14296/zerver/models.py)
- [MPush GitHub](https://github.com/narutoPro/mpush)
- [Openfire GitHub](https://github.com/igniterealtime/Openfire)
- [Tower](https://docs.rs/tower/latest/tower/)
- [Tokio mpsc](https://docs.rs/tokio/latest/tokio/sync/mpsc/index.html)
- [Axum WebSocket](https://docs.rs/axum/latest/axum/extract/ws/index.html)
- [tokio-tungstenite](https://docs.rs/tokio-tungstenite/latest/tokio_tungstenite/)
- [fastwebsockets](https://docs.rs/fastwebsockets/latest/fastwebsockets/)
- [Tonic](https://docs.rs/tonic/latest/tonic/)
- [Quinn](https://docs.rs/quinn/latest/quinn/)
