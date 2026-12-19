# Spec Delta

> **历史档案说明（2026-12-18，用户单一最终版本指令）**：本规格是历史消息主链规格档案；其中内部事件 v1/v2 双版本、旧请求指纹/旧数据兼容、旧版本切换与旧证据任务不再作为当前要求。当前唯一最终消息主链与测试以 `openim-im-parity` 的唯一最终契约原则为准，不保留兼容/双版本分支。

## Purpose

定义 Syncwave 新消息的 OpenIM 同构投递主链：发送只以 NATS JetStream 接受为确认，Redis 负责逐房间序号与即时缓存，`toRedis`、`toPush`、`toPersist` 三个持久阶段分别完成序号/缓存、在线推送与异步 PostgreSQL 持久化，并以分片、重试、幂等和可观测失败边界保证**历史/持久**消息最终落库。任务 3.7 及 openim-im-parity 扩展后，被服务端分类为仅在线/临时（包括 Typing、客户端 `is_online_only` 或服务端重算后非历史）的消息不分配序号、不写历史/搜索/未读/PostgreSQL，只到在线 `message.ephemeral` 终点。

> 任务 3.8 对齐修订（2026-12-18，openim-im-parity）：任务 3.3–3.7 扩展了消息 Options/处置、metadata 与请求指纹 v2、64 KiB 内容上限、非历史/ephemeral 路径和内部事件 schema v1/v2 双版本；任务 2.1–2.8 将客户端与同步契约升级为 v5。服务端接受、Redis 序号、JetStream 顺序和持久化断言保留，原“所有已接受消息最终持久化”收窄为“按处置到达各自终点”，未删除持久消息的既有承诺。取代映射见 [design](../../design.md)、[WS v5 协议契约](../../../../../docs/engineering/openim-ws-v5-protocol-contract.md) 与 [v4→v5 失效清单](../../../../../docs/engineering/evidence/openim-im-parity/phase0/20261217/EVIDENCE-INVALIDATION.md)。

## ADDED Requirements

### Requirement: 发送确认只代表消息进入持久队列
系统 SHALL 把新消息的发送确认定义为“消息命令已被持久消息队列接受”，而不是“PostgreSQL 已提交”。一次成功的发送接受 MUST 返回 `message_id`、`room_id`、`client_msg_id` 与 `created_at`，MUST NOT 返回 `room_seq`；发送接受 MUST NOT 等待 Redis 序号、在线推送或 PostgreSQL 持久化完成。发送热路径 MUST NOT 锁定房间行、写入消息/房间事件/消息 Outbox，或从 PostgreSQL 分配房间序号。

发送接受后的处置由服务端按 Options 与内容种类重新分类（见本 capability 的“服务端 Options 分类与持久/临时处置”）。对历史/持久消息，接受确认仍只承诺持久队列接受；对在线/临时消息，接受确认同样不表示已持久化、已进入历史/搜索/未读或已离线送达，后续终点是 `to_push` 的 `message.ephemeral`。两种分类都 MUST NOT 在确认中承诺尚未发生的下游事实，且都不得静默丢失已接受事件。

#### Scenario: 合法消息入队后返回接受确认
- **WHEN** 活跃成员向有效房间发送一条满足内容规则的普通消息，且消息队列接受该命令
- **THEN** 服务返回不含 `room_seq` 的发送接受确认，确认中的 `message_id`、`client_msg_id` 与 `room_id` 稳定对应本条消息
- **AND** 在该确认返回时，消息可以尚未出现在 PostgreSQL、尚未获得序号、也尚未推送给任何设备

#### Scenario: 消息队列不可用时不返回成功
- **WHEN** 发送接受阶段无法取得持久消息队列的接受确认
- **THEN** 服务返回可重试的依赖错误且不返回接受成功
- **AND** 客户端使用相同 `client_msg_id` 与相同内容重试不会因首次失败产生第二条消息

#### Scenario: 下游尚未完成不改变已返回的接受语义
- **WHEN** 发送方已收到接受确认，但序号/缓存、Push 或持久化阶段仍在重试
- **THEN** 发送方确认保持有效且不因下游延迟被再次发送
- **AND** 对历史/持久处置，下游恢复后该消息仍由同一 `message_id` 的序号与持久化记录消化
- **AND** 对在线/临时处置，下游恢复后仍只由同一 `message_id` 的 `to_push` `message.ephemeral` 路径消化，不产生序号、历史、搜索或持久化记录

#### Scenario: 临时/仅在线消息接受不产生持久承诺
- **WHEN** 一条合法用户消息被服务端 Options/内容规则分类为仅在线/临时并被消息队列接受
- **THEN** 发送方收到不含 `room_seq` 的接受确认
- **AND** 服务端后续只在 `to_push` 发布对应 `message.ephemeral`，不分配序号/写缓存、不发布 `to_persist`，不产生历史、搜索、未读或 PostgreSQL 消息行

### Requirement: 发送幂等与请求指纹
系统 SHALL 以 `(room_id, sender_id, client_msg_id)` 作为逻辑幂等键，并以不可变请求内容指纹区分重试与冲突。请求指纹带版本：旧 v1 记录/行继续以 `SHA-256(content_type NUL content)` 和旧 metadata 默认条件核对；任务 3.3 起的新发送使用 v2 指纹，覆盖内容及影响语义的客户端 metadata/选项，详细字段见 [请求指纹 v2 契约](../../../../../docs/engineering/openim-message-fingerprint-v2-contract.md)。对同一幂等键和相同指纹的重复请求，系统 MUST 最多产生一条被接受的消息，MUST 返回首次的 `message_id` 与 `created_at`，且后续重复 MUST 跳过文件预留、消息入队和序号分配；同一幂等键但不同指纹 MUST 返回 `message_conflict`。并发重复请求中至多一个请求可以把消息入队，其余请求 MUST 得到同一接受确认或可重试的进行中结果，不得产生两条消息。Redis 幂等状态缺失但 PostgreSQL 已存在同一键的持久消息时，系统 MUST 返回原接受身份并阻止重复入队；Redis 不可用而无法保证该幂等语义时，系统 MUST NOT 返回接受成功。

#### Scenario: 已接受消息的同内容重复请求
- **WHEN** 发送方用相同 `client_msg_id` 与相同内容重发一条已被接受的消息
- **THEN** 系统返回首次的 `message_id` 与 `created_at`
- **AND** 不再次调用 Files 预留、不再次写入消息队列、不分配第二个房间序号

#### Scenario: 同键不同内容
- **WHEN** 发送方对已接受的幂等键提交不同的内容或内容类型指纹
- **THEN** 系统返回 `message_conflict`，原消息保持不变且不产生新消息

#### Scenario: 同键不同选项或 metadata
- **WHEN** 发送方对已接受的幂等键提交不同且影响语义的 metadata/消息选项
- **THEN** v2 请求指纹不同，系统返回 `message_conflict`，不产生第二条消息、新序号或第二次文件预留

#### Scenario: 旧 v1 幂等兼容
- **WHEN** 发送方重试旧 v1 记录或旧 PostgreSQL 消息对应的原始请求，且 metadata 仍满足旧默认条件
- **THEN** 系统按 v1 指纹返回原接受身份；服务端不会把旧 v1 行误判为可重新入队的新消息

#### Scenario: 并发重复请求
- **WHEN** 两个或多个请求并发提交同一房间、发送者、`client_msg_id` 且内容指纹相同
- **THEN** 至多一个请求将消息写入持久队列，所有成功响应引用同一 `message_id`
- **AND** 尚未完成的重复请求得到可重试的进行中结果，而不是第二条消息或静默失败

#### Scenario: Redis 状态缺失后的永久幂等回查
- **WHEN** 消息已事实持久化到 PostgreSQL，但 Redis 中对应的临时幂等记录已缺失
- **THEN** 重复发送请求仍由 PostgreSQL 幂等事实识别并返回原接受身份，不重新入队

#### Scenario: Redis 不可用阻止无幂等保证的接受
- **WHEN** 发送阶段无法读取或建立幂等状态，因而无法保证同一键只有一个结果
- **THEN** 系统返回可重试依赖错误且不返回接受成功

### Requirement: 服务端 Options 分类与持久/临时处置
系统 SHALL 按 OpenIM 有效 Options 语义（缺失键按 true、服务端内容种类、允许的客户端声明、私聊或通知策略）重新计算完整 11 键 Options，客户端 MUST NOT 直接提交或覆盖服务端 Options 或服务端 metadata 字段。消息在分叉前 MUST 被分类为 `history_message`、`history_notification`、`online_only_message`、`online_only_notification` 四桶之一：前两桶进入历史/持久路径（序号/缓存、Push、Persist）；后两桶不分配 `room_seq`、不写缓存/历史/搜索/未读/PostgreSQL，只在 `to_push` 发布 `message.ephemeral`。当前允许的用户消息组合中 `is_history` 与 `is_persistent` MUST 同值；不一致、`Stream + is_online_only` 等非法组合 MUST 在入队前拒绝，已错误进入队列的事件 MUST fail-closed 进入 DLQ，绝不能被静默当作另一处置。四桶的精确 Input/Output 与 11 个 Options 键见 [Options/处置契约](../../../../../docs/engineering/openim-message-options-disposition-contract.md)。

原“所有已接受消息最终持久化”的断言在此明确扩展为“所有已接受消息按其处置到达终点”：历史/持久消息的最终持久化既有要求不变，临时/仅在线消息的终点是 `message.ephemeral` 在线路径；任何已接受事件都不得因分类而被静默丢弃。当前本 capability 的生产者生成用户消息；通知类桶的分类由同一 Options 契约固定，通知发送/副本的业务实现由 openim-im-parity 8.3/9.x 接入，不由本 change 声明已完成。

#### Scenario: 历史/持久消息进入完整主链
- **WHEN** 服务端把一条合法用户消息重算为历史/持久组合并接受入队
- **THEN** 消息进入序号/缓存阶段，获得唯一 `room_seq`，并分别向 `to_push` 与 `to_persist` 发布 `message.created`
- **AND** 客户端/服务端最终通过历史/同步与 PostgreSQL 看到同一消息事实

#### Scenario: 在线/临时消息只走在线终点
- **WHEN** 客户端声明 `is_online_only=true`、内容为 Typing，或服务端重算后确定为非历史/非持久组合
- **THEN** 消息不分配 `room_seq`、不写序号/prepare/cache、不发布 `to_persist`，不进入历史/搜索/未读/PostgreSQL
- **AND** 它在在线终点只产生 `message.ephemeral`，其字段不含 `room_seq`、`message_version`、`change_cursor`

#### Scenario: 非法 Options 组合被拒绝
- **WHEN** 输入声明 `is_history` 与 `is_persistent` 不一致、`Stream + is_online_only`，或试图由客户端提交服务端 Options 字段
- **THEN** 请求在入队前被拒绝；若该事件绕过接受进入 `to_redis`，消费者必须按毒事件进入持久 DLQ，不产生消息、序号或持久化记录

#### Scenario: 服务端重算优先于客户端声明
- **WHEN** Typing 或受服务端策略约束的消息带有客户端声明值
- **THEN** 服务端按内容种类和策略重算 Options，覆盖客户端试图改变的分类，不把非历史消息提升为历史/持久消息

### Requirement: 三阶段持久流水线与房间有序性
系统 SHALL 使用三个持久 JetStream 阶段承载消息创建：`toRedis` 等价阶段先执行处置分类并负责历史/持久消息的 Redis 序号与缓存，`toPush` 等价阶段负责在线路由（包括临时消息），`toPersist` 等价阶段负责历史/持久消息的 PostgreSQL 持久化。分类为历史/持久的消息获得唯一 `room_seq` 并在此后各阶段保持；临时/仅在线消息不进入序号与 `toPersist`，只在 `to_redis` 接受输入后发布 `message.ephemeral` 到 `to_push`。每个进入下一阶段的事件 MUST 已持久保存于当前阶段；同一房间的历史/持久消息 MUST 按序号分配顺序进入推送与持久化，且同一消息的 `message_id` 对应唯一、单调递增的 `room_seq`。不同房间 MUST 可以在不破坏各自顺序的前提下并行处理。系统 SHALL 以房间标识的确定性哈希进行分片，同一房间的所有阶段 MUST 落在同一分片；重复投递或重放同一 `message_id` MUST 复用已有序号，不得分配第二个序号或产生第二条可见消息。

#### Scenario: 并发发送保持房间内顺序
- **WHEN** 多个客户端并发向同一房间发送不同消息，且每条消息都已取得持久队列接受并分类为历史/持久
- **THEN** 每条消息获得唯一且按队列处理顺序递增的 `room_seq`
- **AND** 推送与持久化观测到同一房间的消息顺序一致，没有跳号、重号或两套序号

#### Scenario: 不同房间并行
- **WHEN** 大量消息同时进入同一分片内的不同房间
- **THEN** 系统仍然为每个房间维持独立顺序，且分片之间可以并行处理

#### Scenario: 同消息重复事件
- **WHEN** 同一 `message_id` 的事件因发布重试或消费者重放被再次处理
- **THEN** 序号阶段复用原 `room_seq`，推送与持久化按原消息身份幂等处理，不形成第二条消息

### Requirement: Redis 序号分配、播种与不倒退
系统 SHALL 在 Redis 中按房间原子分配 `room_seq`，分配结果 MUST 严格递增且不得回退。现有房间的序号 MUST 在切换前从 PostgreSQL 已持久化的最大 `room_seq` 播种；新房间 MUST 在创建完成前建立初始序号状态；从 Redis 序号键缺失的已有房间 MUST fail-closed，不得以滞后的 PostgreSQL 值或零值静默恢复。成员的 `join_seq` 与已读回执允许的最大序号 MUST 使用 Redis 当前序号，而不是滞后的 PostgreSQL 房间摘要。序号键的持久化、复制与恢复能力 MUST 作为部署前置条件被验证和记录。

本节仅约束历史/持久消息。临时/仅在线消息 MUST NOT 分配或读写房间序号/prepare/缓存，不改变成员 `join_seq` 或已读上界；不得为获得临时消息序号而伪造 Redis 状态。

#### Scenario: 现有房间切换时的序号播种
- **WHEN** 从旧发送路径切换到新流水线且旧路径已停止写入
- **THEN** 每个已有房间的 Redis 序号起点覆盖 PostgreSQL 现有最大 `room_seq`，后续新消息不重复使用旧序号

#### Scenario: 新房间的首条消息
- **WHEN** 新房间创建完成并发送第一条合法消息
- **THEN** 房间初始序号状态已存在，首条消息获得该房间的起始序号且可以正常持久化

#### Scenario: 同一房间并发分配
- **WHEN** 同一房间的多条已接受消息到达序号阶段
- **THEN** 每条消息取得的序号唯一且严格递增，序号写入与消息阶段映射是一致可重放的

#### Scenario: 序号键缺失
- **WHEN** 序号阶段或房间边界读取发现一个已有房间缺少序号键
- **THEN** 操作 fail-closed 并暴露可观测的一致性错误，不自动复用旧序号或不经过恢复建立新序列

### Requirement: 序号阶段的缓存写入与下游分叉
`toRedis` 等价消费者 SHALL 在确认输入事件前先校验事件版本/类型/分片并执行 Options 处置分类。对历史/持久消息，它 MUST 取得或复用该消息的唯一序号、写入可供消息历史与文件/表情读取的 Redis 缓存，并先向 `toPush`、再向 `toPersist` 发布带序号的同一消息事件；对临时/仅在线消息，它 MUST NOT 分配序号/写缓存，只向 `toPush` 发布 `message.ephemeral`（保留接受 event_id），成功后再清理 accepted 标记。历史/持久分支 MUST 只在两个下游发布都成功后才确认输入；临时分支 MUST 只在 `message.ephemeral` 发布成功后确认输入。任一下游/发布失败 MUST 保留输入以便重试；重试 MUST 复用已有状态，不得把同一消息变成两个序号或两条不同消息。

#### Scenario: 下游发布失败后的重试
- **WHEN** 序号已分配并写入缓存，但发布到 `toPush` 或 `toPersist` 失败
- **THEN** 输入事件不被确认，恢复重试时使用相同 `room_seq` 与相同 `message_id`
- **AND** 已成功到达的下游阶段按幂等方式处理重复事件

#### Scenario: 序号阶段在发布后、确认前崩溃
- **WHEN** 序号阶段完成了两个下游发布但未确认输入便崩溃重启
- **THEN** 重放输入事件复用已有序号，不重新分配序号；下游重复事件不造成重复消息或重复持久化记录

#### Scenario: 缓存与持久化分离
- **WHEN** 序号阶段成功而持久化阶段暂时不可用
- **THEN** 消息缓存与在线推送仍可使用该序号，PostgreSQL 恢复后由持久化阶段补齐同一消息记录

#### Scenario: 临时消息的分叉与确认
- **WHEN** `toRedis` 收到一条被服务端分类为临时/仅在线且允许的 accepted 事件
- **THEN** 它不分配 `room_seq`、不写序号/prepare/cache、不发布 `to_persist`，只向 `to_push` 发布 `message.ephemeral`
- **AND** 仅在该发布成功后确认输入；发布失败保留输入重试，且不产生历史/搜索/未读/PostgreSQL 记录

### Requirement: 内部消息事件格式版本与双版本解码
内部消息事件 `MessageEnvelope<T>` 的 `schema_version` SHALL 使用受控版本：`1` 为任务 3.3–3.6 旧生产者/切换前排队事件的兼容版本，`2` 为任务 3.7 后当前生产者版本；版本切换 MUST 按“消费者先升级为接受 v1/v2、生产者后切换”的顺序执行。`message.accepted`、`message.created`、`message.ephemeral`、`message.updated` 的当前生产者 MUST 写出 v2；`message_transfer`、`message_persist` 与 `realtime-push` 消费路径 MUST 同时接受 v1/v2，其他版本 MUST fail-closed（Collaboration 写入持久 DLQ，Push 按毒事件路径拒绝），不得静默当作 v1/v2。旧 v1 事件缺少 metadata/client_flags/request_fingerprint_version 时沿用既有 legacy 默认与 v1 指纹规则；`message.updated` 按其固定结构处理。不得通过该信封版本改变旧 Collaboration Outbox 信封或 DLQ 包装版本。切换/双版本细节见 [事件切换契约](../../../../../docs/engineering/openim-message-event-cutover-contract.md)。

#### Scenario: v1 积压由新消费者处理
- **WHEN** 新消费者启动时 `to_redis`/`to_persist` 中仍有任务 3.4–3.6 形态的 v1 accepted/created 旧事件（包括缺 metadata 的旧形状）
- **THEN** 新消费者接受 v1 并按其消息事实处理；历史/持久消息仍获得唯一序号并持久化，临时消息到达 `message.ephemeral` 终点，不因版本切换丢消息

#### Scenario: 新 v2 生产者与双版本消费者
- **WHEN** 任务 3.7 后的生产者发布 v2 accepted/created/ephemeral/updated 事件
- **THEN** 接受 v1/v2 的消费者按同一消息语义处理；v2 字段不因解析而丢失，生产/消费两侧的分片、幂等和终点规则保持一致

#### Scenario: 未知内部事件版本
- **WHEN** 输入事件的 `schema_version` 既不是 1 也不是 2
- **THEN** Collaboration 消费者在写任何业务状态前将其作为毒输入写入对应持久 DLQ 后再确认；Push 按毒事件路径拒绝，不降级为任一已知版本

### Requirement: Push 在线投递与成员版本约束
`toPush` 等价消费者 SHALL 只向当前有效房间成员中有在线连接的设备投递 v5 消息帧。对 `message.created`/`message.updated`，目标成员 MUST 为 active 且满足 `room_seq > join_seq`；对 `message.ephemeral`，目标成员 MUST 为当前 active 成员，但没有 `room_seq`/`join_seq` 过滤。它 MUST 使用带 `acl_version` 门槛的当前成员快照与在线租约；快照版本低于消息要求、快照不可取得、租约读取失败、metadata/Options 与事件类型不一致、内部事件 schema 未知或事件类型未知时 MUST fail-closed，不得发布给未验证的目标。`message.created`/`message.ephemeral` MUST 校验并转发服务端 metadata/Options（created 要求历史/持久，ephemeral 要求非历史/非持久且 `stream` 不得走 ephemeral），并按 `is_sender_sync` 过滤发送者自身目标；`message.created` 不含 `change_cursor`，`message.updated` 仅用于撤回并保留含 `change_cursor` 的既有字段。成员快照允许使用有界陈旧缓存，陈旧上限 MUST 被冻结并经过验证；成员移除、重入和新增成员 MUST 在缓存新鲜度与 `join_seq` 规则内得到正确过滤。Push 是加速路径，MUST NOT 承诺逐接收者持久确认：历史/持久消息可由同步/历史补回，临时消息没有历史/同步回退，漏帧不得被当作已持久。v5 帧字段以 [WS v5 协议契约](../../../../../docs/engineering/openim-ws-v5-protocol-contract.md) 为准。

#### Scenario: 在线成员收到消息
- **WHEN** 房间的有效成员拥有有效在线租约，且消息序号大于其 `join_seq`
- **THEN** Push 在 Gateway 的节点投递通道上发布一次包含正确事件标识、序号、内容与 server metadata 的 v5 `message.created` 帧，且帧不含 `change_cursor`

#### Scenario: 离线成员或无在线设备
- **WHEN** 历史/持久消息的部分或全部接收者没有有效在线连接
- **THEN** Push 不为离线用户调用 Gateway 投递，也不把“无在线目标”当成消息丢失
- **AND** 用户重连后可通过历史/同步取得该消息

#### Scenario: 新成员不收到加入前消息
- **WHEN** 新成员加入时的 `join_seq` 已经覆盖某条此前序号的消息，而该消息稍后才进入推送阶段
- **THEN** Push 不为该成员投递这条序号不大于其 `join_seq` 的消息

#### Scenario: 成员快照或租约不可用
- **WHEN** 成员版本校验失败、成员快照请求失败或在线租约读取失败
- **THEN** 受影响事件不向未验证目标发布，消费者按有界重试/失败边界处理；历史/持久消息可由同步恢复最终状态，临时消息不伪造历史/同步恢复

#### Scenario: 临时消息在线投递与过滤
- **WHEN** 一条合法 `message.ephemeral` 到达 `toPush`，房间有当前 active 成员及在线租约，且 metadata 表明历史/持久为 false
- **THEN** Push 只向当前 active 成员的在线连接投递 v5 `message.ephemeral` 帧，data 不含 `room_seq`、`message_version`、`change_cursor`
- **AND** 它不应用 `join_seq` 序号边界，不写历史/缓存/PostgreSQL；`is_sender_sync=false` 时从目标中移除发送者自身

### Requirement: 异步 PostgreSQL 持久化与同步状态
`toPersist` 等价消费者 SHALL 只持久化历史/持久处置的 `message.created`（内部事件接受 schema v1/v2，版本/字段由输入校验约束）。它在 PostgreSQL 本地事务中幂等写入新消息，并保持与既有发送路径等价的持久化事实：消息记录与内容、房间 `last_seq`、逐房间变更序号、`room_events`、发送者已读、文件引用确认或释放；同时持久化任务 3.1/3.3 扩展的 server metadata/11 Options/发送者平台/请求指纹版本等列，并按当前 64 KiB 内容上限验证。该事务还 MUST 写入 `message_search_tasks(message_id, message_version, operation='upsert')` 持久任务意图（任务 3.6）；搜索投影、查询和重建由 openim-im-parity 8.8/8.9 负责，不在本流水线内。非历史/非持久 Options 或 `is_history != is_persistent` 的事件即使被错误发布到 `to_persist`，也 MUST 在写任何消息/任务/房间行之前 fail-closed（持久 DLQ），不得产生持久事实。消费者 MUST 在该事务成功提交后才确认输入；MUST NOT 在事务内调用外部网络；MUST NOT 再把 `message.created` 写入 PostgreSQL Outbox 或等待推送阶段。相同序号、相同消息的身份重放 MUST 是幂等空操作；持久化顺序 MUST 保证房间变更日志连续，不产生跳号或漏事件。房间在持久化前失效时，消息仍可被保存为已接受历史，但文件引用 MUST 以释放而非新增确认处理；该消息不得再被在线推送。

#### Scenario: 正常异步落库
- **WHEN** 持久化阶段收到一条有效且尚未持久化的消息事件
- **THEN** 该事务写入消息及 server metadata/11 Options/请求指纹版本、`message_search_tasks` 任务意图、更新房间序号/活动与变更日志、更新发送者已读，并在文件消息存在时写入文件引用确认 Outbox 事件
- **AND** 事务提交后消息才可被 `/v1/sync` 的持久化变更流读取，且不再新增 `message.created` Outbox 事件；v1 缺 metadata 的旧事件按 legacy 默认通过同一校验

#### Scenario: 持久化重放
- **WHEN** 同一消息事件因确认丢失被再次消费
- **THEN** 已有消息与房间变更事实保持不变，消费者幂等确认，不重复写入消息、日志或文件确认事件

#### Scenario: PostgreSQL 暂时不可用
- **WHEN** 持久化事务因 PostgreSQL 依赖失败而无法提交
- **THEN** 输入事件不被确认并保持可重试，消息仍保留在持久队列中；恢复后以同一序号完成一次持久化

#### Scenario: 房间在落库前解散
- **WHEN** 消息已被接受，但房间在异步持久化前失效
- **THEN** 消息按已接受历史持久化，同时文件引用（若有）按释放处理而非泄漏为新引用
- **AND** 该消息不再通过 Push 投递给任何成员

#### Scenario: 错误路由的非历史消息
- **WHEN** 一条 Options 为非历史/非持久或 `is_history != is_persistent` 的事件被错误发布到 `to_persist`
- **THEN** 消费者在写任何数据库行之前将其作为毒输入写入持久 DLQ 并确认输入
- **AND** 不产生消息、搜索任务、房间事件或文件引用 Outbox

### Requirement: 持久可靠性、重试与毒消息边界
对于有效历史/持久消息，序号阶段与持久化阶段 MUST 只在要求的下游发布或 PostgreSQL 提交成功后确认输入，并 MUST 在依赖暂时失败时持续重试；不得以重试次数上限、超时或消费者重启为由静默丢弃已接受消息。对于有效临时/仅在线消息，`toRedis` 与 `toPush` MUST 在发布/在线终点失败时保留输入重试或进入既有有界 DLQ，不得把漏帧当作持久成功或静默丢弃已接受事件；这类消息没有 PostgreSQL 持久化终点。只有经过校验判定为不可处理的毒输入才允许在写入持久 DLQ 失败记录后确认原事件；DLQ 必须保留可重放载荷与原因，重放后系统 MUST 能继续完成原消息。Push 阶段可以按冻结上限重试并在确认无法在线投递后进入 DLQ，其最终状态由同步/历史恢复（临时消息不承诺历史恢复）。所有持久阶段 MUST 使用可观测的队列保留上限与告警，且消费者不得开启会静默丢弃消息的流策略。

#### Scenario: 序号消费者重启
- **WHEN** 序号消费者在取得序号后、确认输入前退出并重启
- **THEN** 未确认消息仍可重新取得，并复用已有序号或按无副作用路径重新处理
- **AND** 重启不造成序号缺口或重复消息

#### Scenario: 持久化消费者在提交后、确认前退出
- **WHEN** PostgreSQL 已提交消息但消费者未确认输入便退出
- **THEN** 重放输入幂等确认，不重复写入消息、日志或文件事件

#### Scenario: NATS/Redis/PostgreSQL 短暂中断
- **WHEN** 任一持久阶段依赖短暂不可用
- **THEN** 对应阶段不提前确认消息，发送已接受的 ACK 保持有效，恢复后由同一消息身份补齐下游阶段

#### Scenario: 临时消息在线终点短暂失败
- **WHEN** `toRedis` 已接受临时/仅在线输入，但 `to_push` 或在线节点暂时不可用
- **THEN** 输入保留重试或按 Push 既有有界上限记录 DLQ，不静默确认、不转向 `to_persist`、不分配房间序号
- **AND** 恢复后临时消息的同一 `message_id`/event 身份被沿用，不伪造历史/持久化事实

#### Scenario: 毒消息
- **WHEN** 一个输入事件被判定为结构不可处理或违反不可恢复约束
- **THEN** 系统先将带原因的失败记录与重放载荷写入持久 DLQ 再确认原事件，且不把该输入静默当作成功业务消息

### Requirement: 分片消费者的独占与扩容边界
系统 SHALL 为同一阶段、同一分片只允许一个有效处理者消费并维持顺序；多个工作进程可以分别拥有互不相交的分片集合，从而扩展总并发。增加 Worker 或分片不得改变同一房间到分片的映射，也不得改变同房间的序号、推送和持久化顺序。部署与运行状态 MUST 能发现分片消费者缺失、积压及吞吐不均衡；系统不得宣称在没有显式分片所有权时具备 Kafka 式自动分区再均衡。

#### Scenario: 多 Worker 拥有不相交分片
- **WHEN** 两个序号消费者分别处理互不相交的分片集合
- **THEN** 两个 Worker 可并行处理不同房间，任一分片仍保持独占顺序

#### Scenario: 同一分片出现重复处理者
- **WHEN** 部署错误地让两个活跃处理者消费同一个分片
- **THEN** 系统通过启动/运行检查或运维观测暴露该冲突，不能以正常扩展状态宣称顺序已保证

#### Scenario: 积压与保留边界
- **WHEN** 某阶段消费者落后并使待处理事件接近队列保留或容量边界
- **THEN** 系统暴露积压、最老未确认消息年龄与容量告警，而不是让新发送在无提示的情况下被流策略丢弃
