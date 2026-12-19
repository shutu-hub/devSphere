# Spec Delta

## Purpose

用真实 PostgreSQL/Redis/NATS 打通 S3 Outbox 到 S4 在线连接的完整投递链：Outbox Worker 领取/发布并确认 JetStream；单 Router 按权威成员/ACL/租约路由；Gateway 以一次性票据建立有界 WebSocket 连接并通过真实 Collaboration 内部入口发送/已读。该能力为 S5 恢复、S6 桌面聊天和 S7 整链提供真实事件源、连接与路由边界，不提供假事件/假连接/内存广播。

## ADDED Requirements

### Requirement: Outbox Worker 领取、租约与 fencing
`collaboration-outbox` SHALL 使用真实 `syncwave_collaboration` PostgreSQL runtime 角色处理 `outbox_events`。领取 MUST 使用数据库行锁/`FOR UPDATE SKIP LOCKED`/租约，只领取 `status='pending'`、`available_at <= now()` 且未租给其他有效 worker 的行；领取 MUST 递增 `claim_generation`、记录 `claimed_by`、设置 `claim_expires_at` 和递增 `attempts`，并提交领取事务后才发布。完成更新 MUST 以 `id + claimed_by + claim_generation + status='pending'` 为 fencing 条件；租约过期并被其他 worker 接管后，旧 worker MUST 不能把行改为 `published` 或 `failed`。Worker MUST 使用本进程唯一标识/安全 worker id，不在日志打印凭据或消息正文。未领取到可发布行、租约过期、重复领取和并发 Worker MUST 都保留明确失败分母/可观察日志。

#### Scenario: 并发 Worker 不会重复领取
- **WHEN** 两个或更多真实 outbox worker 同时对同一批 pending 行领取
- **THEN** `FOR UPDATE SKIP LOCKED`/租约使每个待发布行在任一时刻只租给一个有效 claim，其他 worker 不发布该行；最终该行在发布 ack 后只进入 published，且 `claim_generation` 单调递增

#### Scenario: 租约过期接管与旧 Worker fencing
- **WHEN** worker A 领取后暂停超过租约，worker B 接管并发布成功，随后 A 恢复并尝试完成
- **THEN** B 的完成把行标为 published；A 使用旧 claim_generation 的完成更新影响 0 行并被拒绝，不能覆盖 B 的状态/时间，也不能把已发布行改回失败

#### Scenario: Worker 标识/租约缺失安全失败
- **WHEN** 配置缺失/非法、数据库角色不符、无法领取或 worker id 不安全
- **THEN** worker 安全非零退出/不进入发布循环，不输出 DSN/密码/消息正文，也不伪造领取成功

### Requirement: Outbox 发布确认、重试与失败记录
Worker SHALL 以真实 NATS/JetStream 发布每个 Outbox 源行，并在收到真实 publish ack 后才把行标记 `published`（`published_at` 非空）。发布使用 `Nats-Msg-Id=<event_id>` 作为事件去重身份。发布失败/ack 超时 MUST 按有界退避重试；`attempts` 达到冻结上限后 MUST 保留源行并标记 `failed`（`failed_at` 非空、`last_error` 为固定安全 code），不得删除源事件、无限重试或先标记成功。发布成功但数据库完成失败/进程崩溃时，源行仍可被重新领取；允许重复发布但同一 `event_id` 的重复消息 MUST 由 JetStream 去重/消费者幂等语义处理，不得产生第二条业务消息/第二次业务副作用。Worker MUST 不在业务事务内发布，也不在发布失败时回滚已经提交的 S3 消息/日志。

#### Scenario: 只有真实 publish ack 才 published
- **WHEN** 真实 JetStream 返回 publish ack
- **THEN** Worker 才将 `status='published'`、`published_at` 写入，并保留 `attempts`/`claim_generation`；消费者可在真实 stream 中读取同一 event_id 的消息

#### Scenario: 发布前后崩溃与重复发布
- **WHEN** Worker 在 publish 前崩溃、publish ack 后数据库更新前崩溃，或发布 ack 丢失
- **THEN** 源 Outbox 行仍在/仍可领取；重试可能再次发布同一 `event_id`，但真实 JetStream 的 `Nats-Msg-Id` 去重与消费者幂等/版本检查阻止第二条业务事件/第二条消息

#### Scenario: 有界失败与失败记录可观察
- **WHEN** NATS 持续不可用、stream 不存在、消息无法投递或超过最大尝试次数
- **THEN** Worker 以有界退避停止重试，保留 Outbox 行并置为 `failed` 带固定 `last_error`/`failed_at`；不删除源、不伪报 published、不无限重试

### Requirement: JetStream 事件信封、Stream 与消费者合同
Worker MUST 发布与核心设计一致的版本化信封：`event_id`（Outbox id）、`event_type`、`schema_version=1`、`aggregate_id`、`aggregate_version`、`occurred_at`、`trace_id`、`data`；`data` 使用 S3 冻结源 payload。P1 subject 映射 MUST 至少包含：`room.created`→`events.collaboration.room.created`、`room.member.changed`→`events.collaboration.room.member.changed`、`message.created`→`events.collaboration.message.created`；`message.updated` 为 S5 预留 subject `events.collaboration.message.updated`。真实 JetStream 持久业务 stream MUST 与 Core NATS `delivery.node.<node_id>` 严格分离；`delivery.node`/节点瞬时投递 MUST 不进入业务事件 stream。Stream/consumer/DLQ 的 name/subject/存储、保留/大小/消息/重复窗口、deliver/ack 策略、ack wait、最大投递/重试和 DLQ 转移 MUST 使用设计冻结值（见 design.md），并由显式 provisioning 入口创建/核验；服务不得用管理员/health 凭据隐式创建任意 stream。

#### Scenario: 真实 envelope 与 subject
- **WHEN** 真实 Outbox Worker 发布 `message.created` 或成员事件
- **THEN** 真实 JetStream stream 中可按对应 subject 读到包含全部信封字段和源的 `data` 的消息，`event_id` 等于 Outbox id，`Nats-Msg-Id` 等于该 event_id；Core `delivery.node` 中不出现该消息

#### Scenario: Stream 去重窗口与重复发布
- **WHEN** 同一 `event_id` 在重复窗口内被真实重发
- **THEN** JetStream 以 `Nats-Msg-Id` 去重/消费者幂等处理该重复，至少不会形成第二条业务消息或第二次持久副作用；重复窗口外的保留/重放边界有文档与测试，不声称无限去重

#### Scenario: 消费者/Stream 缺失或权限错误
- **WHEN** Worker/Router 使用非 setup 凭据找不到约定 stream/consumer 或无权限发布/订阅
- **THEN** 进程安全报错/不伪造发布/消费成功，错误不含凭据；服务不自动以高权限改写 Stream 拓扑

### Requirement: Router 成员/ACL 投影与 fail-closed 路由
`realtime-router` SHALL 是 P1 单 Router durable consumer；它 MUST 只消费真实 JetStream 业务事件，不写业务表、不建立业务 Inbox。Router MUST 从真实 Collaboration 内部 `membership-snapshot` 回源或使用带版本的本地成员/ACL 缓存；缓存必须带 `acl_version`、最大陈旧时间（设计冻结 5 秒）和房间/成员 join_seq 信息。消息路由 MUST 按原消息 `room_seq`、接收者当前 active membership 的 `join_seq`（要求 `room_seq > join_seq`）、成员 epoch/ACL version 和连接租约筛选；新加入/重入者 MUST 不因最新快照而收到加入前正文；已移除者 MUST 不在当前 active 成员中。缓存缺失、版本落后、快照请求失败、Redis 读取失败、未知/不一致事件 MUST fail-closed（不发布给无权限目标）；临时依赖失败 MUST 通过 JetStream 有界 NAK 重试，达到冻结路由尝试上限后按毒消息 DLQ 处理，不得沉默丢弃或先确认成功。

#### Scenario: 成员可见性与重入
- **WHEN** 真实房间消息 event 到达 Router，A 是当前成员、B 加入在消息之后、C 已重入且新 epoch/join_seq 晚于旧消息
- **THEN** 只有满足 `room_seq > 当前 active membership.join_seq` 的当前成员被解析为目标；B 不收到加入前消息，C 不因旧 epoch 收到不可见旧正文，已移除成员不在目标中

#### Scenario: 投影缺失/陈旧回源
- **WHEN** Router 本地成员缓存缺失、`event.acl_version` 高于缓存或缓存超过 5 秒
- **THEN** Router 真实调用 Collaboration `membership-snapshot` 获取 `acl_version/members`；回源返回版本不足、404、非法/不完整响应或 Redis 失败时 fail-closed，不凭陈旧成员路由新 ACL 消息，并按重试/毒消息策略处理

#### Scenario: 目标按节点聚合与实际租约
- **WHEN** 某用户有多设备/多 Gateway 连接租约，Router 解析到多个 node_id
- **THEN** Router 按 node_id 聚合真实 Core NATS `delivery.node.<node_id>` 发布，载荷只含目标 connection/user/device/session 和已构造帧；过期/无 lease 的连接不作为目标；不向客户端直接暴露内部成员快照

#### Scenario: Redis/Collaboration 故障 fail-closed
- **WHEN** Redis 租约存储不可用或 Collaboration 快照服务不可用
- **THEN** Router 不把事件发给任何未经确认的目标，不声称路由成功；真实 JetStream 原始事件保留，按有界重试/失败记录路径可见，最终恢复由 S5/S7 验证

### Requirement: Router ACK、DLQ 与 Core NATS 丢失边界
Router MUST 在完成本轮路由发布尝试（含明确失败记录）后 ACK JetStream，不得等待 Gateway/客户端送达 ACK；对 malformed/unsupported/毒事件，Router MUST 先把持久失败/DLQ 记录真实发布到约定 DLQ stream 并收到 publish ack，然后才 ACK 原事件。若 DLQ 发布失败/无 ack，Router MUST 不 ACK 原事件，继续按 JetStream 重投/重试保留原消息；不得先吞原事件。Core NATS `delivery.node` 瞬时发布失败/丢失 MUST 作为本轮路由尝试的明确失败/可观察计数处理，不等同于业务事务失败，也不得谎称客户端已送达；后续恢复由 S5 `/v1/sync` 与 S7 验证。Router MUST 不无限重试每个节点，不把 JetStream `MaxDeliver` 当自动 DLQ。

#### Scenario: 路由 ACK 不等客户端送达
- **WHEN** Router 已将节点帧发布到 Core NATS，但 Gateway/客户端尚未接收或离线
- **THEN** Router 在路由尝试完成/记录后 ACK 事件；数据库事实/stream 状态不依赖客户端 ACK，离线/丢失客户端由 S5 恢复，不伪报 delivered

#### Scenario: 毒消息先持久 DLQ 再 ACK
- **WHEN** 事件无法解码、schema 不支持或路由失败达到上限
- **THEN** Router 将失败记录发布到真实 DLQ stream 并等待 ack，成功后才 ACK 原事件；DLQ 记录 durable 可查

#### Scenario: DLQ 转移失败保留原事件
- **WHEN** DLQ stream/发布不可用或发布无 ack
- **THEN** Router 不 ACK 原事件，原事件仍在 JetStream/保留可重投范围，不丢毒消息；重试/失败分母记录

### Requirement: Gateway 票据握手、连接租约与节点生命周期
Gateway `GET /ws?ticket=` SHALL 使用真实 Identity 一次性票据验证（`/internal/v1/auth/ws-tickets/verify`，服务 token）并消费票据；缺失/损坏/已用/已撤销票据 MUST 在升级前返回 HTTP 401，Identity 不可用返回 503，Redis 租约不可用返回 503，禁止把原始 ticket 或 query 字符串写入日志/错误/指标。成功握手 MUST 建立唯一 connection_id 租约：user/device/session、node_id/node_generation、connection_id、TTL，并维护用户与节点索引；租约 TTL/心跳续期（默认 60s/20s）和过期清理按设计冻结，节点启动只清理本 node_id/本 generation 的残余租约，不按 region 清空其他节点。Gateway MUST 通过真实 Identity 会话状态内部查询在每个连接上定期校验会话撤销（默认 20s 检查、最长 30s 发现窗口）；会话撤销后关闭连接（冻结关闭码）并清理租约。Gateway 的 Redis/NATS 客户端 MUST 按进程共享，禁止每连接创建 broker 订阅；节点退出/连接关闭/慢客户端断开 MUST 释放本连接租约与队列任务，崩溃残留靠 TTL/版本失效。

#### Scenario: 票据一次性与撤销
- **WHEN** 同一票据被再次握手、票据已过期或该 Identity 会话已撤销
- **THEN** Gateway 在升级前以 HTTP 401 拒绝，不建立连接/租约；票据并发消费至多一次成功，Identity 内部消费真实 Redis 原子语义

#### Scenario: 连接租约、心跳和撤销发现
- **WHEN** 客户端成功连接并持续 ping/心跳，随后 Identity 会话被撤销
- **THEN** 连接持有真实 Redis 租约/节点索引，心跳续期；在冻结检查间隔内 Gateway 查询真实 session status 并关闭连接、删除租约/索引，发现窗口 ≤30 秒，不伪称零窗口

#### Scenario: 崩溃节点残留 TTL 与节点清理
- **WHEN** Gateway 进程崩溃或重启，旧连接租约过期/新 generation 启动
- **THEN** 旧租约靠 TTL 失效；新进程只清理本节点/本 generation 的残留，不删除其他 node_id 的租约，Router 对失效租约不投递

### Requirement: WebSocket 版本化协议与业务复用
Gateway SHALL 使用冻结的版本 1 JSON 帧协议。客户端帧 MUST 至少支持 `message.send`（`request_id,room_id,client_msg_id,content_type,content`）、`message.read`（`request_id,room_id,last_read_seq`）与 `ping`；服务端帧 MUST 包含 `connection.ready`、`message.persisted`、`message.created`、`read.updated`、`pong`、`error`（`message.updated`/`sync.required` 为 S5 预留，不在 S4 伪造）。所有帧 MUST 带 `type`/`version=1`（及适用 request_id/event_id）；字段类型、长度和严格 schema 必须验证，未知版本/类型 MUST 返回稳定错误并按冻结关闭码处理。`message.send`/`message.read` MUST 真实调用 Collaboration 内部入口并使用同一业务事务/权限/幂等/可见性规则，不复制消息规则；成功发送返回 `message.persisted`（含 S3 最小 ACK 字段和 server_time），业务失败返回 `error`（稳定 code、message、retryable、request_id），不得在失败时伪造 persisted。`message.read` 成功向请求连接返回 `read.updated`（只回请求者，不作为全房间已读推送），不应改变 S3 的单调/范围规则。连接必须收到只属于自己的目标帧；Gateway MUST 校验目标的 connection/user/device/session 与本地连接代次，忽略不匹配/过期项。

#### Scenario: WS 发送持久化与幂等
- **WHEN** 客户端通过真实 Gateway 发送合法 `message.send` 或重试同一 `client_msg_id` 同内容
- **THEN** Gateway 调真实 Collaboration 内部发送，数据库只产生一次业务写入，返回同一最小 ACK 对应的 `message.persisted`；不同内容返回 `error` conflict，不返回假 ACK

#### Scenario: WS 已读与错误语义
- **WHEN** 客户端发送 `message.read` 推进/回退/越界，或发送非法 schema/未知版本/未实现类型
- **THEN** 合法推进返回 `read.updated` 且遵守单调范围；越界/回退返回稳定 `error`；版本/类型/字段错误返回协议错误并按冻结关闭码或错误帧处理，不静默改变状态

#### Scenario: S4 不伪实现 S5 帧
- **WHEN** S4 客户端发送不支持的消息事件/同步请求
- **THEN** Gateway 明确返回 `error`/协议拒绝，不伪造 `message.updated`、`sync.required` 或 `/v1/sync` 结果；S5 才实现恢复帧/接口

### Requirement: 有界队列、writer 独占与慢客户端
Gateway MUST 为每个连接使用独立 writer task/独占 socket，出站队列 MUST 同时限制帧数和字节（默认 256 帧/1 MiB），读/写/空闲/心跳超时与关闭码 MUST 使用设计冻结值；队列满、写入超时、空闲超时、消息过大或慢客户端 MUST 关闭连接并清理租约/队列，不能无限缓冲、跨 `await` 持有阻塞 writer 锁或让一个慢客户端阻塞其他连接/用户/节点。Gateway MUST 不因客户端慢而阻塞 NATS 订阅回调/Redis 操作；断开后由 S5 的同步恢复补偿，S4 不伪装已送达。

#### Scenario: 慢客户端被有界断开
- **WHEN** 真实慢/不读客户端堆积超过帧数或字节上限，或单次写超过超时
- **THEN** 该连接按冻结 1013/关闭语义断开、租约/任务清理、其他连接继续接收；不出现无限队列/内存增长或节点级阻塞

#### Scenario: 输入/输出上限
- **WHEN** 帧超过冻结输入大小限制、版本不合法或客户端持续背压
- **THEN** Gateway 使用 1009/1008/1013 等冻结关闭码或稳定错误，绝不无限缓冲或把任意字节转发给其他连接

### Requirement: 内部成员快照与会话状态合同
Collaboration SHALL 新增仅 Realtime 服务 caller 可调的 `GET /internal/v1/rooms/{room_id}/membership-snapshot`，返回 `room_id`、当前 `acl_version` 与当前 active 成员及 `user_id/role/membership_epoch/join_seq/muted_until`；不存在房间返回 404，缺失/错误 caller 返回 401/403，数据库不可用返回安全 503/500，不返回密码/token/跨库数据。Identity SHALL 新增仅 Realtime 服务 caller 可调的 `POST /internal/v1/auth/sessions/status`，请求 `session_id`，返回当前会话 `active` 布尔状态（撤销/refresh 过期不可用即 false）；不得返回 access/refresh token 或可被浏览器直接访问。两接口 MUST 使用已有真实服务 token 映射与安全错误 envelope，不能使用管理员或 health 凭据。

#### Scenario: Router 回源真实成员快照
- **WHEN** Router 调用真实 Collaboration membership-snapshot
- **THEN** 返回当前 active 成员与 `acl_version`，用于可见性/版本过滤；Room 不存在/非可信 caller/依赖失败按合同错误，Router fail-closed

#### Scenario: Gateway 心跳检查真实会话状态
- **WHEN** Gateway 使用 session_id 调用真实 Identity sessions/status
- **THEN** 活跃会话返回 active true，已撤销/refresh 过期返回 false；普通用户 token 或其他 caller 不能调用，错误不含 token/秘密

### Requirement: 真实配置、NATS/Redis 权限与 S1 合同
S4 增加的服务配置 MUST 经过启动校验，缺失/非法安全非零失败；NATS 使用独立 Outbox/Router/Gateway 业务用户和最小权限，Stream/DLQ 由显式 setup 入口（setup 凭据）创建/核验，health 用户仍只做 S1 探针；Redis 增加 Realtime 业务用户/命名空间，health 用户仍只 PING；Realtime 继续没有 PostgreSQL 凭据，不新增业务表/迁移。Gateway/Router/Outbox 的 S1 相关 health/metrics/生命周期行为和既有 Identity/Collaboration HTTP 合同不得退化；配置/依赖错误只给固定安全 code，不输出 URL 凭据/token/消息正文。S4 MUST 使用真实 PostgreSQL/Redis/NATS/JetStream 及真实 WebSocket 客户端验证，允许并保留故障/超时/失败分母，不用 mock worker/Router/Gateway 或假业务结果；S4 自测不替代 S7 独立验收，S4 不实现 `/v1/sync`、after_change、撤回完整恢复或 React 聊天页。

#### Scenario: 最小权限与错误
- **WHEN** health/fixture/普通 access token 尝试发布业务事件、创建 stream、读取 Realtime 租约、调用内部快照/状态或访问 PG
- **THEN** 真实 NATS/Redis/PostgreSQL 权限或 caller 校验拒绝，服务不绕过权限、不使用管理员 runtime；配置缺失/非法安全失败

#### Scenario: 真实依赖故障与范围边界
- **WHEN** NATS/Redis/PG/Identity/Collaboration 任一真实依赖停止、重启或返回错误
- **THEN** 真实链路按 fail-closed、有界重试/DLQ/租约失效处理并保留证据；不返回假 delivered/persisted/路由成功，S1 health/退出合同可回归，S5/S6 未实现部分明确保留
