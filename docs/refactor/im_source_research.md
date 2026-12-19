# 同频（Syncwave）IM 源码级复核报告

日期：2026-12-16；工作分支：`refactor`；性质：本地源码复核，不修改参考项目、不运行其构建或测试。

## 1. 调研方法与范围

为避免只凭 README、Star 数或旧文章下结论，本次将代表项目浅克隆到 `research/repos/`（已加入 `.gitignore`，不纳入项目提交），按统一维度检查：服务/模块边界、表结构/迁移/集合/日志模型、写入与 ACK、实时投递、连接管理、分布式扩展、多端同步、已读/未读、幂等与故障恢复。随后由四个独立只读调研任务分工检查，并由主代理抽查核心源码片段交叉核实。

| 项目 | 类型/技术 | Stars（2026-12-15 本次读取） | 本地 HEAD |
|---|---|---:|---|
| mattermost/mattermost | Go 模块化单体 | 39,856 | `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` |
| RocketChat/Rocket.Chat | Node/Meteor、Monorepo | 46,580 | `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9` |
| zulip/zulip | Python/Django + Tornado | 26,449 | `03386f8f584a1008ac816459200108138d2b923c` |
| element-hq/synapse | Python/Twisted（当前维护） | —（由 matrix-org 迁移/延续，原仓库 12,085） | `6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619` |
| matrix-org/synapse（旧） | Python（2023 快照） | 12,085 | `be65a8ec0195955c15fdb179c9158b187638e39a` |
| matrix-org/dendrite | Go Monolith/组件 | 5,606 | `084181332b5c364e2442d3c98522ad8848bc4d36` |
| openimsdk/open-im-server | Go 微服务 | 16,814 | `a101d85ec16cc21bec60005169725adc1ae5649a` |
| WuKongIM/WuKongIM | Go 单二进制/集群 | 5,054 | `1db90173645ebfb40b038370bf9f81a781072cd4` |
| Terry-Mao/goim | Go 接入/推送集群 | 7,359 | `1800484a45334ace0bfa63a56ab9cbbbb4b22dca` |
| stoatchat/stoatchat | Rust workspace | 3,521 | `a44d87cb1a37a8ddcda1469e4c5cd953fff9e566` |
| igniterealtime/Openfire | Java XMPP 服务 | 3,073 | `8afc8f2566159b0a3afc148675fc7609c5b7a6a7` |
| tinode/chat | Go 单体/可集群 | 13,603 | `fd8801cdea3f2984008b0cdf38a253060515ce04` |
| centrifugal/centrifugo | Go 实时 PUB/SUB 服务 | 11,101 | `bbfd88b1a9f1fcb19e4666a7fea26659488cbeea` |
| netty/netty | Java NIO 网络框架 | 35,074 | `dc13ce61fad98f7975325da784ac50508eed4e1e` |

说明：

- Star 数为本次 GitHub 页面读取值，仅用于说明样本选择；不用于证明架构质量。
- `matrix-org/synapse` 已停在 2023-12-13 的旧版本，当前应参考 `element-hq/synapse` 的克隆；后续结论以当前仓库为准。
- 仅做静态源码阅读；没有构建、启动服务、连接数据库、运行故障注入或性能测试。因此“源码未见/存在某种写路径”不能推断为所有部署或所有版本都必然如此；行号/路径绑定上述 HEAD。
- 参考仓库中的 `AGENTS.md`、`FLOW.md` 仅作为定位和约束上下文；不修改这些仓库。

## 2. 关键发现与对先前认知的修正

### 2.1 没有任何成熟项目完整具备 Syncwave 的组合

本次样本中都找不到同时满足以下全部条件的项目：

1. 每个业务服务独立数据库、独立迁移；
2. 消息与房间序号/变更日志/Outbox 在同一本地 PostgreSQL 事务；
3. 事务提交后才返回 `persisted` ACK；
4. 业务事件持久化到独立消息总线并有可重放消费；
5. 实时连接、路由与业务事实分离；
6. 对客户端提供持久、可过期重置的统一 `/sync`。

因此，Syncwave 的目标不是“找出一个开源项目照抄”，而是吸收各项目已被验证的部分机制，再对我们的组合做严格验证。尤其是 **Outbox + 持久同步日志 + 统一 `/sync` + 本地事务 ACK**，是刻意弥补样本缺口的增强，而不是“开源项目都这么做”。

### 2.2 必须修正的旧结论

| 旧认知 | 源码复核结果 |
|---|---|
| goim 是完整 IM 消息架构，包含 Router/Logic/Comet/Job | 当前克隆是 2022 年旧版本，`cmd/` 只有 comet/logic/job，README 说的 router 模块不在代码中；logic 用 Redis 映射在线节点。客户端发送走 `Operate` 默认分支只打日志，源码明确有 `TODO ack ok&failed`；无消息持久化、无业务 seq/ACK。只适合作为连接/推送 worker 研究参考。 |
| OpenIM 的发送成功等于持久化成功 | 源码显示 `MsgToMQ` 成功即返回发送响应，消息尚未分配 seq/写入 Mongo；msgtransfer 在后续消费中分配 seq、缓存、发 toMongo/toPush。因此不能把 OpenIM 的 ACK 语义作为 Syncwave 的持久化 ACK。 |
| Stoat 是可靠的 Rust IM 参考模板 | Stoat 是很好的 Rust 服务边界参考，但源码显示消息 DB 写入后再发布事件、无事务 Outbox；幂等用进程内 LRU；每连接创建一个 Redis Pub/Sub subscriber；出站写 socket 持 `Mutex`；重连依赖全量 Ready 快照，未发现协议级 resume/seq。不能照搬其可靠性实现。 |
| Openfire 核心有完整消息表和 Hazelcast 集群实现 | Openfire 核心 schema 中只有 `ofOffline`、MUC 日志等，没有完整 1:1 消息归档表；MAM/归档与 Hazelcast 集群在外部插件中，当前克隆不含这些插件源码。核心离线消息按 `username` 存储、available 后取走并删除；不能当作设备级持久消息模型。 |
| Synapse 架构以当前 `matrix-org/synapse` 文档为准 | `matrix-org/synapse` 停在 2023 年（版本约 1.98，schema 83）；当前维护版本在 `element-hq/synapse`（约 1.167、schema 96，含 sliding sync、worker stream 扩展）。旧仓库不能代表当前架构。 |
| Centrifugo 的历史恢复可当业务同步 | Centrifugo 的历史/恢复是辅助能力，配置注释明确不能替代后端持久存储；NATS broker 不支持 history/recovery/idempotency；恢复窗口有 `recovery_max_publication_limit` 等限制。它是优秀的实时网关/PUB-SUB 参考，不是 IM 业务事实源。 |
| 只要用 WebSocket/长连接事件队列就能保证多端同步 | 样本中的 Mattermost/Rocket.Chat/Zulip/Stoat/Openfire 都采用不同方式补拉或临时重放；Zulip 事件队列也有过期重注册，Synapse/Dendrite 使用 `/sync` 但依赖旧 token 与数据保留；没有样本同时给出持久 Outbox + 显式游标过期重置。 |

## 3. 逐项目源码级结论

### 3.1 WuKongIM（Go）

**边界与架构**：`internal/access` 仅是协议入口，`internal/usecase` 是业务编排，`internal/runtime` 是节点本地运行时，`internal/infra` 是适配，`internal/app` 是组合根；`pkg/channel` 是复制的 Channel 日志运行时，`pkg/slot`/`controller`/`hashslot` 是 Multi-Raft 元数据分片，`pkg/db/message` 是基于 Pebble 的本地消息日志。当前仓库是 v3 新架构，且单节点也走完整集群语义。

**消息与存储**：消息日志按 Channel 分片，主键是 `message_seq`；有全局唯一 `message_id`、`(client_msg_no, from_uid)` 幂等索引、发送者/序号索引、retention/checkpoint/index 等。`AppendResult` 返回 BaseSeq/LastSeq/Count；消息日志和索引在同一 Pebble batch 中写入。消息 ID 使用绑定节点 ID 的 Snowflake；`IdempotencyKey=(from_uid, client_msg_no)`，重复可恢复原消息。

**写入与 ACK**：入口经权限/禁言/可见性检查后进入 `channelappend`；Channel leader 按 Channel 串行 append，持久化/quorum 提交后返回 `SendResult{MessageID, MessageSeq}`，Gateway 随后发 SENDACK。提交后投递是异步 best-effort；离线按 Channel log 补拉，没有发现每设备离线消息队列。Channel 使用 leader epoch、write fence、HW、fence 旧路由/旧写入，属于很强的排序与故障保护设计。

**同步与读取**：多个独立接口而非统一 `/sync`：`/channel/messagesync`（按 StartSeq/EndSeq/Limit 分页）、`/conversation/sync`、`/message/sync` 与 `/message/syncack`（SyncOnce/CMD 通道）。有 `visibility_floor=max(join_seq-1, deleted_to_seq, retention_through_seq)`，新成员/删除/保留参与可见性；`read_seq` 是未读角标下界，不等同于消息同步游标；有 per-user CMD AckSeq 的概念。

**连接/扩展**：Gateway 管理连接和协议，Presence 负责 UID/owner 路由与代际/fence；发送 admission、批量、Worker、扇出都有界；节点故障通过 fence/重试恢复。不是靠单体 Redis key 维护路由。

**吸收/不吸收**：吸收 ACK 字段语义、幂等结果、房间单写者 + fence、可见性 floor、读/未读与同步游标分离、控制事件 AckSeq、大群不写每设备队列。**不照搬** Pebble/Channel log/Multi-Raft 作为新的事实源；Syncwave 的 `room_seq`、幂等、消息、日志、Outbox 必须在 PG 事务内完成。当前设计未发现 `Outbox` 与跨服务事件体系，需要我们的 PG Outbox + JetStream 补足。

### 3.2 OpenIM（Go）

**模块**：`openim-api`、`openim-msggateway`、`openim-msgtransfer`、`openim-push`、`openim-crontask` 及 auth/user/friend/group/msg/conversation 等 RPC 服务；Kafka topic 包括 toRedis/toMongo/toPush/toOfflinePush，Mongo/Redis/Kafka/MinIO/Etcd 依赖。

**存储**：Mongo `msg` 按 `(conversationID, floor((seq-1)/100))` 组成文档桶，每文档 100 条消息，字段包含 client_msg_id、server_msg_id、seq、内容、选项、离线推送等；`seq` 集合按 conversation 保存 min/max seq，`seq_user` 保存每用户 min/max/read seq；`conversation` 按用户保存会话视图和 max/min/read sea；Redis 用 `MALLOC_SEQ:<conversationID>` Lua 分配 seq，并有消息缓存、在线平台 (`ONLINE:<uid>`) 等。

**写入/ACK/同步**：gateway 调 msg RPC，`MsgToMQ` 成功即返回发送响应（不含 seq），后续 msgtransfer 消费者分配 seq、写 Redis 缓存、发 toMongo/toPush；Mongo 消费者异步落库。多端通过按会话 seq 拉取、客户端保存游标、per-user read_seq；没有统一 `/sync`。状态/seq/缓存/落库是跨 Kafka 阶段的异步流水线，不是单 PG 事务。

**连接/扩展**：gateway 本地维护 user+platform 客户端集合，新登录会向所有 gateway 节点广播多端检查/踢线；push 会向所有 gateway 节点发送再本地过滤，不是按用户节点定向；在线状态在 Redis `ONLINE` 中 TTL 约 30min。

**吸收/不吸收**：吸收会话 seq、用户 read seq、消息分桶/历史拉取、MQ 解耦消费者和在线/离线分离。**不照搬**“入 MQ 即成功”、Redis 分配 seq 作事实、广播全 gateway 节点、无持久 Outbox 的多阶段异步链路。Syncwave 必须先 PG commit 再 ACK，Redis 不能成为事实源。

### 3.3 Mattermost（Go）

**架构**：单控制面 Go 模块化单体；`api4`/`wsapi`/`app`/`sqlstore`，`App.Publish` 先本地 Hub 再经 `ClusterInterface` 发其他节点（当前克隆只有接口/测试桩，未找到真实集群传输实现）。业务数据集中 PostgreSQL。

**消息 schema**：`posts` 主键 26 字符 UUID/zbase32；字段含 createat/updateat/deleteat/userid/channelid/rootid/parentid/originalid/message/type/props/hashtags/filenames/fileids/ispinned/等；索引包括 `(channelid, deleteat, createat)`、`(createat,id)`、full-text GIN。消息顺序按 `CreateAt`，不是房间序号。编辑保留原 ID，旧内容克隆成新行 `OriginalId`；删除为软删除 `DeleteAt`。频道成员的 `LastViewedAt/MsgCount` 等存 `channelmembers`，未读由 `TotalMsgCount - MsgCount` 算出；线程另有 `threadmemberships`。

**写入/投递**：HTTP 创建帖子，App 以 `PendingPostId` 缓存去重，校验/填属性/插件钩子后 `Store().Post().Save`；保存后更新文件/属性并触发通知。`handlePostEvents` 生成 WebSocket `posted` 事件；HTTP 201 在 `CreatePost` 返回后返回，通知/广播失败不回滚帖子。普通 HTTP 持久化 ACK 与 WebSocket 通知 ACK（`posted_ack`）不同。无 Outbox；频道 `LastPostAt/TotalMsgCount` 部分更新在消息事务提交后执行（代码有 warning 记录）。

**连接/同步**：HR 的 Hub 按用户哈希；每连接发送队列 256，满即断开；另有 128 条内存环形“死队列”用于短暂断线重放；连接序号不连续则重连；重连客户端只对当前频道用 `syncPostsInChannel(create_at)` 或重新取历史，并刷新资料/未读。没有全局用户级持久游标；集群实现不可核实。

**吸收/不吸收**：吸收每连接有界发送队列、慢客户端断开、连接级序号/缺口检测、编辑历史与当前消息分离的思考、频道/成员/未读模型。**不照搬**时间戳作为房间顺序、与消息提交分离的计数/事件更新、无 Outbox、只补当前频道的同步方式。

### 3.4 Rocket.Chat（Node/Meteor）

**架构**：`apps/meteor` 主应用，服务通过 core-services 代理，支持 LocalBroker/MoleculerBroker；所有模型使用同一个 MongoDB `db`，因此服务拆分不等于数据隔离。DDP/WebSocket 在 `packages/ddp-server`，流式通知在 `packages/streamer`；微服务模式由 `ddp-streamer` 处理 WebSocket。当前代码属于 2026 HEAD，部分 HTTP/DDP 正从 Meteor 外迁。

**存储/同步**：`message` 集合字段包含 `_id/rid/msg/ts/u/tmid/tshow/tcount/tlm/editedAt/_hidden/unread/files/attachments/reactions/mentions` 等；主要索引 `(rid,ts,_updatedAt)`、线程 `(rid,tlm)`、文本索引等。`_id` 默认客户端 `Random.id()`，服务端接受客户端 `_id` 并 upsert；对 `ts` 与服务器时间差 ±60 秒校验，基本按时间排序而非 room seq。`room`、`subscription`（唯一 rid+uid）、`users` 分集合；订阅保存 unread/ls/tunread/open/alert 等，`readMessages` 清 unread 并设置 ls；线程用 MessageReads；EE read_receipts，CE 为 dummy。编辑可保留历史克隆后原地更新；删除可分克隆/隐藏/删除/`t='rm'` 分支；无 Outbox。

**发送/ACK**：客户端先乐观生成 temp 消息（`temp:true`），调用 `POST /v1/chat.sendMessage`；服务端校验、插件钩子、`Message.beforeSave`、插入消息，再 `await afterSaveMessage`，异步 broadcast `watch.messages`；broker 文档明确 at-most-once、fire-and-forget、无确认/重试/重放。REST 在插入/afterSave 后返回消息，无独立 persisted 字段；实时冲突靠客户端比较 temp 状态（响应只移除仍 temp 的项）。

**历史/补拉**：`getChannelHistory` 按 ts 拉取；`getMessageHistory` 支持 lastUpdate/fromTs 和 updated/deleted；HTTP `chat.syncMessages` 暴露该协议。客户端重连仅对已打开房间调用 `syncMessages`，不覆盖窗口外更旧消息编辑；没有全局 `/sync`。

**连接/扩展**：DDP 会话在进程内，微服务可转 `ddp-streamer`；多实例需 EE scalability，InstanceService 通过 Moleculer broker（TCP/NATS 等）转发流事件，但投递仍 at-most-once、无重放；没有跨实例持久游标。

**吸收/不吸收**：吸收乐观消息合并守卫（迟到的 REST 响应不得覆盖 WS 新状态）、updated/deleted 增量补拉、连接/流抽象与部署模式。**不照搬**客户端生成业务 ID/时间作为权威顺序、无全局 sync、broker at-most-once 作为可靠投递、消息/订阅/广播分步无事务/Outbox。

### 3.5 Zulip（Python）

**架构**：Django 业务/API；Tornado 只负责长连接/长轮询事件投递，不做缓存/数据库查询；RabbitMQ 做 Django→Tornado 事件队列与邮件/推送后台；Redis 仅短期缓存/限流，memcached 缓存；PostgreSQL 单一业务库。`zerver/actions` 写业务，`views` 接 API，`worker` 消费 RabbitMQ；文档要求所有 `send_event_on_commit` 放在 actions。

**消息/未读 schema**：`Message` 是 `AutoField` 主键（Django/PostgreSQL 序列，推断为全局自增），含 sender/recipient/realm/subject(topic)/content/rendered_content/date_sent/edit_history 等；索引包括全文 GIN、`(realm_id,recipient_id,id)`、`(realm_id,recipient_id,date_sent)`、主题/编辑历史等。**`UserMessage`** 为每个接收者每消息一行，flags 位域含 read/starred/mentioned 等；`(user_profile,message)` 唯一，read 未设置即未读并有部分索引；它是很多部署中最大表，长时闲置用户可惰性跳过。没有独立 `Unread` 表；未读由 `UserMessage.where_unread()` 计算并过滤 muted/topic visibility，最多 50000 条并标记 `old_unreads_missing`。消息编辑原地更新 `edit_history` JSON；删除移至 `ArchivedMessage` 并按保留策略归档/清理。

**写入/事件/ACK**：`do_send_messages` 使用 `@transaction.atomic(savepoint=False)`，在**同一事务**批量写 Message + 每位接收者 UserMessage（以及附件等）；事件通过 `send_event_on_commit` 在提交后放入 RabbitMQ（`queue_json_publish_rollback_unsafe`），无持久 Outbox；HTTP 成功返回 message id 在事务提交之后；实时事件投递不阻塞 ACK。HTTP Idempotency-Key 有持久 `IdempotentRequest`（realm+user+key 唯一，24h，`NOWAIT` 行锁/409 并发），可用 local_id/local_message_id 关联本地回显。没有 Per-room seq，按全局 message id 锚点分页；历史查询在 REPEATABLE READ 只读事务中一致快照。

**连接/同步**：HTTP 长轮询 `/events`，每个客户端 `/register` 创建独立事件队列，返回 `queue_id` + 初始 `last_event_id`；每次 `/events` 更新 last_event_id 确认并裁剪；队列默认 10 分钟无活动回收（移动端可 12h），过期返回 BAD_EVENT_QUEUE_ID，需重新 register；队列优雅停止时 dump/load 磁盘，崩溃丢失可重注册。Tornado 按 realm/user 分片，RabbitMQ 按端口队列，nginx X-Accel-Redirect 路由错端口。`/register` 的快照/事件重叠处理：先创建队列，再读初始状态，再补读取期间事件，应用后返回最终 state+last_event_id；这是防止“先读状态、后订阅”漏事件的经典模式。

**吸收/不吸收**：吸收事务内 Message+UserMessage（结果语义可参考，但我们不复制每成员消息）、提交后事件、快照+事件重叠补齐、显式队列失效/重置、持久化 idempotency 结果缓存、local_id 合并守卫、按用户分片/事件确认。**不照搬**每消息每收件人 UserMessage（大群写放大）、临时事件队列当持久事实、无持久 Outbox、全局自增消息 ID 代替 room_seq。

### 3.6 Synapse（element-hq 当前版本）

**架构/worker**：默认单体；大规模拆 worker（generic worker + 专用 pusher/appservice/federation_sender/media_repository/user_dir 等），**所有 worker 共享同一个数据库**；通过 Redis pub/sub 复制 stream 唤醒进展、HTTP replication 做需要响应的调用；worker 仅支持 PostgreSQL。`stream_writers.events` 可多 writer，**按 room ID 分片**，多 writer 需要重启所有 worker 才能增减；typing/to_device/account_data/presence/push_rules 等单 writer，receipts/device_lists/thread_subscriptions 等可多 writer。`stream_ordering`/stream 是追加日志 + 序列；写入方预留区间再推进位置，读端按 stream 分工。

**存储 schema**：`events` 保存事件元数据（room_id/type/content/redacted/outlier/stream_ordering/instance_name/topological_ordering/depth/state_key 等），`event_json` 存完整 JSON；`current_state_events`/`state_events`/`room_memberships`/`local_current_membership`/state_groups 等保存房间状态与成员；`devices/access_tokens` 设备；`device_inbox` 是**设备级持久 to-device inbox**（按 user/device/stream_id）；`receipts_graph`/`receipts_linearized` 唯一 `(room, type, user)`，即已读回执用户级非设备级；`event_push_actions`/`event_push_summary` 推送/未读；有 sliding sync 连接状态/房间/成员快照表（当前版本新增）。事件幂等有 `(room_id,user_id,device_id,txn_id)` 唯一映射并有 24h 清理。

**写入/同步**：`EventCreationHandler` 构造事件（txn/device）后若本实例不是该 room 的 event persister，经 HTTP replication 给 writer；writer 按 room 进入持久化队列（同 room 串行批处理），先计算 state/extremities，再预留 stream id，在**单个 PostgreSQL 事务**写 events/event_json/state/current/membership/txn 映射等；提交后 `notifier.on_new_room_events` 唤醒 `/sync` 等待者/发布 replication；`/sync` 实际从 DB 重新计算数据，replication 只做唤醒。`/sync?since=` 使用 opaque `StreamToken`（多 stream 位置复合），客户端持有；没有发现 `reset_required` 游标过期协议，旧 token 的有效性受数据保留策略影响；`limited` 标记窗口但无强制重置。`/sync` 是 HTTP 长轮询而非持久 WebSocket。to-device 在收到 since token 后清理该设备此前记录。

**吸收/不吸收**：吸收同房间串行批处理 + 事务内事件持久化 + 提交后通知、真实 DB 重计算而非仅靠内存事件、按 room 分片 event persister、opaque 复合 token、设备级 inbox（仅用于 to-device）、持久幂等映射、sliding sync 的房间/成员快照/窗口。**不照搬**共享单 DB、Redis pub/sub 当业务事件总线、无显式 reset、已读用户级模型无法直接满足设备级需求、联邦/DAG/state resolution/E2EE 复杂度。

### 3.7 Dendrite（Go）

**定位/架构**：Matrix 的 Go 实现，当前 HEAD 2024-11，项目 README 明确无 HA/集群支持，处于维护/非主流阶段；`cmd/dendrite` 主程序组装 monolith，各组件 clientapi/roomserver/syncapi/federationapi/userapi/mediaapi；当前 PostgreSQL 即使 monolith 各组件也连接同一库（SQLite 模式才独立文件）。

**事件/NATS**：InputRoomEvent/OutputRoomEvent/OutputSendToDeviceEvent/OutputKeyChangeEvent/OutputReceiptEvent 等走 NATS JetStream；InputRoomEvent 24h MaxAge；roomserver 为每个 room 建 durable pull consumer，per-room worker 串行处理避免跨房间阻塞；JetStream consumer 使用 explicit ack、InProgress/AckSync/Nak。`roomserver_events` 元数据 + `roomserver_event_json` 文本 JSON + state snapshots/membership/rooms；syncapi 有 `syncapi_output_room_events`（id 为 sequence、event_id unique）、拓扑表、current_room_state、memberships、send_to_device、receipts、notification_data 等同步读模型。事件幂等用进程内 txn cache（30-60 分钟），不持久化。写入 `processRoomEvent` 后 `StoreEvent` 独立事务，再 `updateLatestEvents` 另一个事务，NATS 输出放在该事务中（源码注释承认事务失败可能重复发送），不是 Outbox。`/sync` 使用 9 个 stream 位置组合 token，客户端持有，未发现 reset_required；无 HA/共享 notifier 不同实例各自消费。

**吸收/不吸收**：吸收 per-room durable consumer/worker 隔离、事件 DB 权威 + 同步读模型投影、设备 send-to-device、复合客户端 token。**不照搬**无 HA、进程内 txn cache、NATS 输出非 Outbox、共享 DB、无 reset。

### 3.8 Openfire（Java/XMPP）

**架构/连接**：Java 17/Maven，核心 `xmppserver`；插件源码/构建不在当前克隆（README 说 plugins 目录仅是打包配置），Hazelcast 集群、Monitoring/MAM 插件均外置。Netty NIO：acceptor boss group + IO worker group + blockingHandlerExecutor；pipeline 包括 `ChannelTrafficShapingHandler`、`IdleStateHandler`、NettyIdleStateKeepAliveHandler、NettyXMPPDecoder、StringEncoder、WriteTimeoutHandler、TLS/autoRead、业务 handler；连接空闲默认 6 分钟，支持 idle ping、write timeout 30s；`autoRead` 初始关闭直到 stanza handler 就绪。会话/路由/多资源在节点内存；XMPP full JID/resource 映射用户多端；bare JID 消息优先最佳 resource（priority/show/last active），可配置 all resources；carbons 可复制在线消息；没有 `/sync`。

**存储/离线**：核心 schema 没有 1:1 消息历史表（MAM/归档由 Monitoring plugin），只有 MUC 会话日志等；`ofOffline(username,messageID,creationDate,messageSize,stanza)` 按 username 存离线消息，主键 `(username,messageID)`，默认 quota 100KB、static fields；用户 available 后 `getMessages(username,true)` 读取全部并 DELETE，无 per-device ack/游标；`ofPresence` 保存最后离线 presence；XEP-0198 stream management 的未确认 stanza 队列与 detached session 在节点内存，重启/跨节点恢复未证实；集群核心是 SPI，`ClusterPacketRouter` 经 cluster task 转发，节点离开路由缓存清理/广播 unavailable，真实 Hazelcast 插件未核实。

**吸收/不吸收**：吸收 Netty 线程分层（I/O 与阻塞业务线程隔离）、pipeline 超时/流量整形/心跳、多资源在线选择与 carbons 复制、连接级 stream management 思路、节点离开清理路由。**不照搬**核心无 1:1 历史、按 username delete-on-fetch 离线、集群任务无确认/无持久化、XML/XMPP 协议栈、进程内恢复状态。

### 3.9 Stoat（Rust）

**服务边界**：Cargo workspace：`delta`（Rocket REST API，启动时迁移/启动 AMQP/DB）、`bonfire`（WebSocket Gateway，独立端口，raw TCP + async_tungstenite）、`autumn`（文件，Axum）、`january`/`gifbox` 代理、`pushd`/`crond`/`voice-ingress` daemons、`core/*` 共享数据库/模型/权限/presence 等。共享 `revolt-database` 与多个 HTTP 框架并存。

**存储/事件**：MongoDB 是主存储（支持 Reference 测试实现）；模型按 collection 分目录，消息插入 `insert_one`，迁移为修订脚本（LATEST_REVISION=56），非 SQL migration；有 `messages` 索引等。消息发送路径：`delta` 校验 → `Message::create_from_api` → `send`/`send_without_notifications`：先 `db.insert_message`，再 `EventV1::p` 发布到 Redis + RabbitMQ events，再入内存 `last_message_id`/embed 任务队列，最后 AMQP `message_sent` 通知；没有 DB 事务 Outbox；幂等是进程级 `LruCache`（容量 1000），不是 DB 约束。Bonfire 连接认证后 `state` 含本地 Cache/订阅/active_servers，向每个连接创建独立 Redis subscriber，监听事件并做过滤后写 socket（`Mutex<WsWriter>` 直接 await send）；没有显式每连接有界队列/字节水位；断线重连无 resume/seq，靠全量 Ready 快照 + REST 历史。Presence 用 Redis sessions/online/region 集合，多端通过多个 connection；region 清理可影响共享 region 残留需注意。

**吸收/不吸收**：吸收 Rust workspace 服务边界、共享 core 基础而不共享运行服务、Gateway/业务/文件/推送/定时任务拆分、权限过滤、presence session 概念；**不照搬** MongoDB/无 Outbox/无 DB 幂等/每连接 Redis subscriber/全量 Ready 恢复/Mutex writer 阻塞写。

### 3.10 Tinode（Go）

**架构/存储**：单体 Go IM server（hub/topic/session/user），可集群：每 topic 由 ring hash 指定 master，其他节点 proxy，健康检查/类 Raft failover；WS/long-poll/gRPC；可插拔 MySQL/PostgreSQL/MongoDB/RethinkDB。PostgreSQL schema：`users`/`devices`/`topics(name unique, seqid, delid, subcnt...)`/`subscriptions(topic,userid unique, recvseqid, readseqid, ...)`/`messages(id 自增, topic, seqid, from, content, created/updated/deleted, UNIQUE(topic,seqid))`/`dellog`/`fileuploads`/`filemsglinks`。无 `client_msg_id` 列/唯一约束；无 Outbox。

**写入/ACK**：topic master 处理 `{pub}`，检查权限，分配 `SeqId=t.lastID+1`（内存），`store.Messages.Save` 分开执行：UPDATE topics.seqid/touchedat、INSERT messages、可选更新 sender recv/read；Save 返回后返回 accepted+seq（但各 SQL 非同一事务，失败可能留下 seq 空洞，重试可能重复）；随后广播在线 session，并对离线/其他设备做推送准备；集群 proxy→master 是内存 RPC/channel，失败可能丢转发。多端：每用户多 session；subscriptions 每用户/topic 唯一，recv/readseq 共享；历史按 `{get}`/since/before 分页；已读 `{note read/recv}` 单调推进并通知其他 session；未读由 `SUM(topic.seqid - subscription.readseqid)` 推导（FIXME 不支持 channels），无全局 `/sync`。

**吸收/不吸收**：吸收 `(topic,seqid)` 唯一约束、subscriptions 的 recv/readseq 分层、`{get}` 增量读取、删除区间 dellog、topic 单 master 写所有权。**不照搬**非事务 seq/消息写入、内存 lastID、无 client id 幂等、无 Outbox、inline 广播、按用户共享 readseq 而不定义设备语义、无统一 /sync。

### 3.11 Centrifugo（Go）

**定位/架构**：语言无关的实时 PUB/SUB 服务，支持 WebSocket/HTTP-streaming/SSE/gRPC/WebTransport，JWT/proxy 连接认证，channel 订阅、presence、history/recovery、HTTP/gRPC server API、PostgreSQL outbox/Kafka 消费、Redis/PostgreSQL/NATS broker；核心 Node/连接/订阅/恢复算法在外部依赖 `github.com/centrifugal/centrifuge`、`protocol`，当前仓库主要是应用层/配置/回调/传输/适配。

**连接/限制/恢复**：`OnConnect` 注册 refresh/RPC/subscribe/publish/track/presence/history 等回调，per-client 操作可并发/串行（默认串行）；connect token 可带订阅；subscribe 校验 token/proxy/private；有每节点/用户连接限制、channel_limit 128、每连接出站 `queue_max_size` 默认 1MiB、write timeout 1s、message_size_limit 64KiB、presence 更新 27s/TTL60s、过期关闭 10s/25s 等。History/recovery 用 `StreamPosition{Offset,Epoch}`，支持 `recover_since`、idempotency_key（默认 5min）、version/version_epoch；history 是辅助缓存（配置明示不能替代后端持久存储），超过 recovery max publication limit 不可恢复；NATS broker 不支持 history/recovery/idempotency；Redis broker 文档提示 Lists/无分页/无幂等/最多 64MB wait queue 等限制。Broker 可选 memory/redis/nats/postgres，v6 代码还有 pgstream/nats 实现、pgoutbox 提供分区/advisory lock/LISTEN/NOTIFY/轮询等 Outbox 范式。

**吸收/不吸收**：吸收连接级有界队列/字节限制、write timeout、连接/用户/频道限制、节点控制 topic 与数据 topic 分离、opaque stream position+epoch + 恢复窗口/强制重定位的思想、proxy 模式、pgoutbox 实现参考。**不照搬**作为业务 IM 核心/直接嵌入 P1（Go 服务、没有房间权限/成员/持久同步语料、history 是辅助短期缓存、NATS broker 无 history）；不要把每条 fanout 同步 proxy 回业务后端。

### 3.12 Netty（Java）

**核心证据**：`EventLoop`/`EventLoopGroup`（一个 EventLoop 处理多个 Channel）；`Channel` 是异步 I/O nexus，`ChannelPipeline` 每 Channel 一个管线，入站自底向上、出站自顶向下；`ByteBuf` 读写索引/引用计数/池化；`ChannelGroup` 线程安全 Set 自动移除关闭 Channel，可批量写/关；`WriteBufferWaterMark`/`ChannelOutboundBuffer` 维护高低水位与 `isWritable`；`FlowControlHandler`/autoRead 处理入站背压；4.2 支持 epoll/kqueue/io_uring native transport。

**Rust 映射**：不需“Rust Netty 单体”。Tokio runtime 替代 EventLoop；Axum/Tungstenite 替代 Channel/HTTP upgrade；Tower `Service`/`Layer` 替代基于中间件的 pipeline；`bytes::Bytes`/`BytesMut` 替代 ByteBuf；连接注册表 + 每连接有界 mpsc + writer task 替代 ChannelGroup/出站缓冲；`tokio::time`/`CancellationToken`/`TaskTracker` 替代 timeout/关闭；`tokio_util::codec` + bytes 用于自定义帧；Tokio 自动使用平台 I/O。P1 用 Axum WS 即可，fastwebsockets 仅在压测证明 WS 编解码是瓶颈后评估；不要复制 `Mutex<Writer>` 跨 await 写 socket，不要每连接创建一个 broker 订阅连接，不要用无界队列/broadcast 做 IM 投递。

## 4. 横向对照：哪些能借、哪些不能借

| 主题 | 样本事实 | Syncwave 定案 |
|---|---|---|
| ACK 时点 | WuKongIM 持久 append 后；OpenIM MQ 入队后；Tinode Save 分开写后；Mattermost HTTP 201 后；Zulip DB 事务后 on_commit 事件 | 坚持 PG 本地事务提交后返回 persisted；不等 JetStream、Router、Gateway 或客户端；不复刻 OpenIM MQ 先行 ACK |
| 消息顺序 | Mattermost 时间戳；Rocket.Chat 客户端 ts；Zulip 全局自增；WuKongIM/Tinode per-channel/topic seq；OpenIM per-conversation seq | 使用事务内 `room_seq`，不用时间戳/全局 ID/客户端时间；同房间锁；未来按 room 分片 |
| 消息存储 | PG `posts`、Mongo 100 条桶、Pebble Channel log、PG Message+UserMessage、SQL topic/seq | 首期 PG 一行一条消息 + member last_read_seq；不为每个成员复制消息；未来分区/归档/分片；编辑历史/变更日志独立于主消息行 |
| 幂等 | Synapse 持久 txn 映射 (room,user,device,txn)；Zulip 持久 IdempotencyRequest；Stoat LRU；Dendrite 进程内 cache；Tinode 无 | PG 唯一 `(room_id,sender_id,client_msg_id)` + 同键不同内容冲突；客户端重试返回原结果；不靠 Redis/内存 LRU |
| 事件/Outbox | 样本普遍无事务 Outbox；Zulip on_commit 后发 RabbitMQ、Dendrite NATS 发布在 DB tx 内、Stoat 先 DB 后发布、OpenIM MQ 流水线 | 坚持 PG 同事务 Outbox，Worker 发布 JetStream，消费者 Inbox 幂等；源事件保留可重放 |
| 同步 | Zulip 每客户端临时队列+last_event_id；Synapse/Dendrite opaque stream token+DB；Mattermost/Rocket.Chat/Stoat/Openfire 以实时+历史/当前房间补拉；无统一 /sync | 统一 `/sync` 不透明组合 token；初始快照/事件重叠处理；游标过期 `reset_required`；读状态/同步游标分离 |
| 读/未读 | Mattermost 计数差值；Rocket.Chat subscription unread；Zulip UserMessage.flags；OpenIM/WuKongIM/Tinode per-user read_seq；Synapse user-level receipts | `last_read_seq` 用户级共享、多设备同步；送达/连接 ACK 独立；不把 read_seq 当同步游标；大群不全量复制未读行 |
| 连接 | Mattermost Hub+256队列/128内存重放；Rocket.Chat DDP/Moleculer/NATS at-most-once；Zulip 长轮询每客户端队列；Synapse/Dendrite long-poll/worker；Openfire Netty/blocking/资源；Centrifugo 连接限制/1MiB队列；Stoat 每连接Redis订阅/Mutex writer | Axum WS + Tokio + 每连接有界队列（消息+字节）+ writer task；共享 NATS 客户端；连接租约/心跳/epoch；慢客户端断开；无每连接 Redis subscriber |
| 水平扩展 | Synapse 单库+按 room 分片 event persister；WuKongIM Proxy/Data + Channel/Slot Multi-Raft；OpenIM 多 gateway 广播；goim bucket；Openfire 集群插件内存转发；Centrifugo broker 节点控制 topic | 首期 PG + Gateway/Router/Worker 副本；房间锁单写者；未来按 room 分片；Router 按节点定向；不要广播所有 gateway 或自研 Raft |
| 多端/设备 | Synapse/Dendrite device_inbox 持久；Zulip 每客户端队列；Openfire ofOffline 按 username 取删；OpenIM/WuKongIM/Tinode 用户级 read | 设备级 delivery/连接租约；用户级 read 位置；可选未来 device inbox（to-device/呼叫等）不复制群消息；多端独立 token；游标过期重置 |
| 集群故障 | Stoat region clear presence；Openfire 集群插件无持久转发；goim 死节点 stale TTL；OpenIM 广播全节点；WuKongIM fence/epoch | 节点/连接租约 TTL+epoch；Router 只发当前授权节点；权限撤销/旧路由 fail-closed；节点故障由 sync 补齐；不依赖内存重放/广播 |

## 5. 对同频设计文档的具体修订建议

### 5.1 保留且已被证据加强的决定

1. PostgreSQL 本地事务提交后 `persisted` ACK；返回 `message_id`、`room_seq`、`client_msg_id`、`server_time`。不等待 MQ/推送；OpenIM 的反例说明不能在持久化前 ACK。
2. 消息、房间序号、必要会话状态、变更/控制日志、Outbox 同一本地事务；房间统一锁顺序 + 权限复验；`room_seq` 事务内分配，不用 Redis/Mongo/内存 lastID。
3. PG 唯一约束实现 `(room_id, sender_id, client_msg_id)` 幂等，同键不同内容冲突；不照搬 Stoat LRU、Dendrite 进程内 txn cache、Tinode 无幂等。
4. PG Outbox → JetStream durable consumer → 业务消费者 Inbox 幂等；不照搬样本中没有 Outbox 或把 NATS 发布放在 DB 事务内的实现。
5. Redis 连接租约/路由派生状态 + Core NATS 瞬时节点投递；Router 定向而非广播所有 gateway；节点/路由带版本/epoch；Redis 不是消息/seq/权限事实。
6. 统一 `/sync` 不透明复合 token；客户端先建立同步水位/缓冲事件，再读快照，再补水位后日志；游标过期返回 `reset_required`，不允许静默漏数据。
7. P1 保持 Identity、Collaboration、Realtime（Gateway+Router）和 React 单 SPA；不引入 Centrifugo/Pebble/自研 Raft；不引入 Centrifugo 或 Garfish。

### 5.2 需要补充到文档/Spec 的明确规则

1. **读状态与同步游标分离**：`room_members.last_read_seq` 是用户级聊天已读位置（同用户多设备共享，参考 OpenIM/Tinode/WuKongIM）；每设备/连接有独立的 delivered/connection 状态；两者都不能作为 `/sync` cursor；同步日志有独立 cursor。
2. **可见性 floor**：消息可见范围下界包括成员加入前边界 `join_seq`、清除历史/删除边界、保留/归档 floor（`max(join_seq-1, cleared_to_seq, retention_floor)`）；新成员默认不读取加入前历史，若产品允许历史需显式策略并纳入验收；成员退出/重入按 epoch 处理。
3. **初始同步重叠**：采用 Zulip 的“先注册/建立同步水位，再读初始快照，再补期间事件”模式，但用持久同步日志而非临时事件队列；用 SQL 快照/水位确保不漏事件；读取分页/复制和 UI 状态均要验证。
4. **Router 消费 ACK**：Router 在完成节点路由发布尝试后 ACK JetStream（不是等 Gateway/客户端 ACK）；允许 Core NATS 瞬时而失败，由 `/sync` 恢复；失败/毒消息有最大重试/失败记录；不得因单节点慢阻塞整个 consumer。
5. **Rust/连接栈定案**：P1 Gateway 使用 Axum `ws`（内部 Tungstenite）/Tokio/Tower/tower-http + `bytes` + `tokio_util::codec`（如需自定义帧）+ 每连接有界 mpsc + CancellationToken/TaskTracker；不引入 fastwebsockets P1、不引入 Centrifugo、不需要 Rust Netty clone。每连接 writer task 独占 socket；共享 NATS/Redis 客户端；禁止每连接开 Redis subscriber、禁止 Mutex 写 socket。基线配置按压测冻结（参考 Centrifugo 64KiB 单帧、1MiB 队列、1s write timeout、连接/频道限制；不是照抄定值）。
6. **协议**：WebSocket over TLS + 版本化应用层 envelope；HTTP REST 用 JSON；WS 应用层 P1 推荐严格 schema 的 JSON（便于快速落地/调试），把 proto/二进制作为后续版本评估（必须版本协商/兼容期）；内部可选 gRPC/Tonic；不自定义 TCP 二进制协议；事件 envelope 必须有 `event_id/type/schema_version/aggregate_version/occurred_at/trace_id`。
7. **连接级恢复**：可选短内存重放/连接序号用于快速检测缺口，但不能替代 `/sync`；客户端按 `message_id/room_seq/version` 去重排序，REST ACK 不能覆盖先到的 WS 更新（Rocket.Chat 合并守卫）；重连先缓冲 WS 事件再 `/sync`。
8. **Outbox 实现**：可参考 Centrifugo `pgoutbox` 的表分区、advisory lock/LISTEN/NOTIFY 唤醒、批量/租约思路，但必须保留 PG 事务同提交、publish ack 后标记、fencing、失败/重试/重放和业务 Inbox 幂等；不要把源事件只留在 JetStream。
9. **设备级事件**：如果后续需要 to-device（呼叫邀请、设备密钥/列表等），使用独立 per-device inbox 表，按设备确认游标清理（参考 Synapse/Dendrite）；群/房间消息仍走共享消息日志 + 多端 `/sync`，不复制每设备消息。
10. **禁止复制的方式**：不共享单 DB；不靠进程内 notifier/txn cache/内存 detached session 恢复；不作为每 username delete-on-fetch 的离线队列；不发布全局/客户端时间戳顺序；不为每个成员复制完整消息；不让消息事务提交后异步更新计数成为正确性依赖；不把 broker history/offset 当业务同步日志。

### 5.3 待继续验证（不应在未验证前宣称）

- 在目标硬件上对 Gateway 连接数、每连接队列字节/消息数、写超时、Router 扇出、同房间写入并发和 JetStream consumer lag 做压测，冻结具体阈值。
- PostgreSQL 负载下的房间锁竞争、Outbox 发布/回放吞吐、同步日志保留/裁剪和 `reset_required` 触发条件。
- 多节点 Router 成员投影的版本一致性/撤销窗口、节点崩溃/重启的租约/epoch 语义。
- 是否将房间按 hash/范围分片、是否为大群建立专门的房间兴趣/通知模式，需容量实验后决定。
- 协议 JSON vs Protobuf 的端侧大小/CPU/延迟与兼容成本，需原型测量后冻结。

## 6. 证据索引（按主题）

- 服务/模块边界：WuKongIM `internal/*`、`pkg/*`；Stoat `Cargo.toml`/`crates`；OpenIM `cmd/*`/`internal/*`；Mattermost `server/channels/{api4,app,store}`；Rocket.Chat `apps/meteor`、`packages/*`；Synapse `docs/workers.md`；Dendrite `cmd/dendrite`；Openfire `xmppserver/src/main/java/...`；Tinode `server/*`；Centrifugo `internal/*`。
- 消息/存储 schema：Mattermost `server/channels/db/migrations/postgres/000020_create_posts.up.sql`；Zulip `zerver/models/messages.py`；OpenIM `pkg/common/storage/model/msg.go`、`seq*.go`、`conversation.go`；WuKongIM `pkg/db/message/schema.go`、`append.go`、`idempotency.go`；Synapse `synapse/storage/schema/main/full_schemas/72/full.sql.postgres`；Dendrite `roomserver/storage/postgres/*_table.go`、`syncapi/storage/postgres/*_table.go`；Tinode `server/db/postgres/adapter.go`；Openfire `distribution/src/database/openfire_postgresql.sql`。
- 发送/ACK/事件：OpenIM `internal/rpc/msg/send.go`、`internal/msgtransfer/init.go`、`online_history_msg_handler.go`；WuKongIM `internal/usecase/message/FLOW.md`、`internal/runtime/channelappend/FLOW.md`、`internal/access/gateway/FLOW.md`；Mattermost `server/channels/app/post.go`；Rocket.Chat `apps/meteor/server/lib/messages/sendMessage.ts`、`packages/streamer`；Zulip `zerver/actions/message_send.py`、`zerver/tornado/django_api.py`；Synapse `synapse/handlers/message.py`、`synapse/storage/controllers/persist_events.py`；Dendrite `roomserver/internal/input/input_latest_events.go`；Stoat `crates/core/database/src/models/messages/model.rs`、`events/client.rs`。
- 连接/扩展/同步：Mattermost `server/channels/app/platform/web_hub.go`、`web_conn.go`、`webapp/.../websocket_actions.ts`；Rocket.Chat `docs/features/ddp-sessions.md`、`docs/service-brokers.md`；Zulip `zerver/lib/events.py`、`zerver/tornado/event_queue.py`；Synapse `docs/workers.md`、`synapse/handlers/sync.py`、`synapse/types/__init__.py`；WuKongIM `pkg/gateway/FLOW.md`、`internal/runtime/online/FLOW.md`；Centrifugo `internal/configtypes/types.go`、`internal/app/engine.go`、`internal/natsbroker/broker.go`；Stoat `crates/bonfire/src/websocket.rs`、`events/state.rs`；Netty `transport/src/main/java/io/netty/channel/*`。

## 7. 结论

源码级复核支持保留 Syncwave 的核心架构，但要求把以下事情做成不可协商的契约：**PG 事务提交后 ACK、房间内事务分配 `room_seq`、PG 唯一约束幂等、同事务 Outbox、持久同步日志和显式 `reset_required`、读状态与同步游标分离、可见性 floor、Router 带版本/租约和 fail-closed、连接有界队列与每连接独立写入、共享 broker 客户端而非每连接订阅、Rust 使用 Tokio/Axum/Tower/Bytes/有界 mpsc 而非复制 Netty 或 Stoat 的实现。**

没有任何样本项目完整具备这一组合；Syncwave 的价值正是把这些已验证的局部经验组合成一套更严谨、可验证的跨服务 IM 架构。下一步不应再增加架构名词，而应把上述规则写进 OpenSpec/P1 设计、契约测试和故障注入验收。
