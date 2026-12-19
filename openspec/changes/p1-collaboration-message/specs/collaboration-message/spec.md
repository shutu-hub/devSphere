# Spec Delta

## Purpose

为 P1 核心聊天提供真实 Collaboration 权威源：用户以 Identity 会话认证后创建/读取私聊与群聊、管理群成员、在真实 PostgreSQL 事务中发送并按房间序号持久化消息、读取当前成员可见的历史、单调推进已读，并把成员控制事件与 Outbox 源事件与业务写入原子提交。它为 S4 的 Worker/Realtime 和 S5 的恢复提供可靠输入，不使用 mock 房间/消息或内存序号。

## ADDED Requirements

### Requirement: 外部认证与内部服务 caller
所有外部房间/消息/已读接口 MUST 使用真实 Identity `POST /internal/v1/auth/sessions/verify` 验证 `Authorization: Bearer <access_token>`；验证失败/缺失 MUST 返回 HTTP 401 `unauthorized`，Identity 不可达/超时/异常 MUST 返回 HTTP 503 `dependency_unavailable`，不得信任客户端提供的 user/uid/caller 头或用本地内存身份替代。内部发送/已读入口 MUST 只接受 `SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN` 对应的服务 caller，使用固定 Bearer 服务凭据；普通 access token、缺失/错误服务凭据和伪造 caller 头 MUST 被拒绝（HTTP 401 `unauthorized` 或 403 `service_not_allowed`），内部入口的 `user_id` 只能来自通过服务认证的 caller 请求体。

#### Scenario: 伪造身份头无效
- **WHEN** 外部请求无有效 access token，但携带 `X-User-Id`、`X-Actor`、`X-Syncwave-Service` 等头
- **THEN** 请求返回 HTTP 401 `unauthorized`，不得以伪造头身份读写房间/消息

#### Scenario: 身份服务不可用时失败关闭
- **WHEN** 真实 Identity 服务停止或超时，客户端携带此前有效的 access token 访问 Collaboration
- **THEN** 请求返回 HTTP 503 `dependency_unavailable`，不返回伪造成用户或房间的结果

#### Scenario: 内部入口拒绝用户 token
- **WHEN** 普通 access token 或缺失/错误服务 token 调用内部发送/已读入口
- **THEN** 请求被拒绝，不写入消息/已读，也不把 access token 解析成内部 caller

### Requirement: 房间创建与 direct 唯一性
`POST /v1/rooms` SHALL 创建私聊或群聊。请求 MUST 包含 `type=direct|group` 与 `member_ids`（创建者之外的成员 UUID 列表）。`direct` MUST 仅有一个非本人、唯一且已存在的对方用户，名称 MUST 为空；相同无序用户对 MUST 返回同一房间（新创建 HTTP 201，已有房间 HTTP 200），不得创建第二个 direct 房间；direct 的两个成员角色 MUST 为 `member`，成员集 MUST 不可变。`group` 名称 MUST 为 1–60 个字符，创建者为 `owner`，其他初始成员为 `member`，初始 active 成员总数 MUST 不超过 500；成员 IDs MUST 不重复、不含创建者且经真实 Identity `users/batch` 确认存在，否则 MUST 返回 HTTP 400 `invalid_member`。新房间 MUST 原子写入 `rooms`（`acl_version=1`、`last_seq=0`、`last_change_seq=0`）、成员行（epoch=1、`join_seq=0`、`last_read_seq=0`）、每个初始成员的 `room.added` 控制事件与递增的 `user_sync_counters`、以及 `room.created` Outbox 行；失败回滚不得留下半成品。

#### Scenario: 群聊创建的真实初始状态
- **WHEN** 已认证用户用合法群名和已存在成员创建 group
- **THEN** 返回 HTTP 201，数据库中存在角色为 owner 的创建者、member 的初始成员、初始 epoch 1/join_seq 0、每个初始成员一条 room.added 控制事件和一条 room.created Outbox；房间版本/序号初始值符合合同

#### Scenario: direct 重复创建返回同一房间
- **WHEN** 同一用户对先后或并发创建 direct，且顺序/参数相反
- **THEN** 数据库中恰有一个 direct 房间和一条 `room_pairs` 行，第二次请求返回该房间，不写重复成员/控制/Outbox 副作用

#### Scenario: 非法成员集合
- **WHEN** 创建请求包含未知用户、重复 user_id、包含创建者、空/超长群名、direct 多/少成员或 direct 携带名称
- **THEN** 请求以 HTTP 400 稳定错误拒绝，房间/成员/事件/计数器均不产生新行

### Requirement: 房间列表与详情
`GET /v1/rooms` SHALL 只返回当前认证用户 `left_at IS NULL` 的 active 房间，按 `last_activity_at DESC, id DESC` 稳定排序，使用不透明游标分页，默认 50、最大 100；`GET /v1/rooms/{room_id}` MUST 返回房间详情和 active 成员数。列表项 MUST 包含房间 `id/type/name/created_by/last_seq/last_change_seq/acl_version/last_activity_at/created_at`、当前用户 membership 的 `membership_epoch/role/join_seq/last_read_seq`、`has_unread`（按当前 `last_seq > last_read_seq`）和最近可见消息摘要。最近消息 MUST 按当前 active membership 的 `room_seq > join_seq` 可见性过滤；不存在可见消息时 MUST 为 null，不能返回加入前消息。非 active 成员访问详情 MUST 返回 HTTP 403 `not_room_member`；无效游标/limit MUST 返回 HTTP 400 `invalid_cursor`/`invalid_request`。

#### Scenario: 移除后房间不再列出
- **WHEN** 用户被移除或退出后调用房间列表和详情
- **THEN** 该房间不再出现在列表，详情返回 HTTP 403 `not_room_member`，其历史/成员/发送接口同样拒绝

#### Scenario: 加入前消息不进入摘要或列表
- **WHEN** 房间已有消息后新成员加入/重入并读取列表详情
- **THEN** 该成员看到的最近可见消息为 null 或仅 `room_seq > join_seq` 的消息，`has_unread` 按新 membership 的 `last_read_seq` 计算

#### Scenario: 稳定分页
- **WHEN** 用户拥有超过一页房间，并以第一页 `next_cursor` 请求后续页
- **THEN** 各页无重复/遗漏、顺序稳定，`has_more`/`next_cursor` 与最后一页一致；篡改游标被拒绝

### Requirement: 成员分页与群成员管理
`GET /v1/rooms/{room_id}/members` SHALL 仅返回指定房间当前 active 成员分页（稳定按 user_id 排序、不透明游标、默认 50/最大 100），非当前成员 MUST 返回 HTTP 403 `not_room_member`。只有 active group owner SHALL 能添加、移除、禁言其他成员；普通成员只能移除自己（退出）；owner MUST 不能退出或被移除；direct MUST 不支持任何成员变更。添加成员 MUST 校验目标用户存在、目标当前非 active、group active 成员数不超过 500，并分配 `membership_epoch = 历史最大 epoch + 1`、`join_seq = 房间当前 last_seq`、`last_read_seq = join_seq`。移除/退出/禁言 MUST 校验当前 active membership 与请求的 `expected_epoch`，陈旧 epoch MUST 返回 HTTP 409 `membership_epoch_conflict`，不得作用于重入后的新关系。所有成员变更 MUST 在房间锁内原子递增 `acl_version` 并写 `room.member.changed` Outbox；添加/移除/退出 MUST 额外给目标写带递增控制序号的 `room.added`/`room.removed` 控制事件（room.removed 使用被移除的旧 epoch）；禁言 MUST 只更新 `muted_until`、不删除历史。成功添加 MUST 返回 HTTP 201，移除/退出返回 HTTP 204，禁言返回当前成员视图 HTTP 200；跨用户、非 owner、直接房变更、目标不存在/已非成员、超上限 MUST 使用稳定 4xx 错误且不产生部分写入。

#### Scenario: epoch 陈旧请求不能删除重入成员
- **WHEN** 成员被移除后以新 epoch 重入，旧客户端随后用旧 epoch 调用移除/禁言
- **THEN** 请求返回 HTTP 409 `membership_epoch_conflict`，新 active 关系与历史不变

#### Scenario: owner 边界与 direct 不可变
- **WHEN** owner 尝试退出/移除自己、普通成员尝试移除别人、任何一方尝试变更 direct 成员或禁言 direct 成员
- **THEN** 请求按合同被拒绝（owner 操作返回 409 `owner_cannot_leave` 等稳定码），成员集/版本/事件不改变

#### Scenario: 禁言只影响新发送
- **WHEN** owner 在正确 epoch 下将成员 `muted_until` 设为未来时间，该成员随后发送新消息
- **THEN** 已存在历史仍可读取，新消息返回 HTTP 403 `muted`；清除禁言或到期后新 key 可发送，已存在同 key 的原 ACK 不可被新发送绕过

#### Scenario: 成员上限与重复添加
- **WHEN** group 已有 500 个 active 成员或目标已经 active 时添加成员
- **THEN** 返回稳定 409 错误（`room_member_limit`/`member_exists`），不产生成员或事件

### Requirement: 消息发送、锁与幂等 ACK
`POST /v1/rooms/{room_id}/messages` SHALL 只接受 `text/plain` 和 UTF-8 内容（≤8192 字节）、安全 `client_msg_id`（1–64 字符 `[A-Za-z0-9_.:-]+`）。同一 `(room_id,sender_id,client_msg_id)` 的请求指纹 MUST 由 `content_type` 与内容规范化计算（`SHA-256(content_type bytes || 0x00 || content bytes)`）；相同指纹 MUST 返回原最小 ACK（`message_id,room_id,room_seq,client_msg_id,created_at`，HTTP 200），不得重复写消息/事件/Outbox；不同指纹 MUST 返回 HTTP 409 `message_conflict` 且保留原消息。只有新 key MUST 重新检查当前 active 成员关系与 `muted_until > now()`（否则 403 `not_room_member`/`muted`）；已认证原发送者的同 key 重试不因之后被移除/禁言而丢失原 ACK，也不能因此获得新发送权限。新消息 MUST 在单个 PostgreSQL 事务内锁定房间行、递增 `last_seq` 与 `last_change_seq`、分配连续 `room_seq`、写 `messages`（version=1、请求指纹）、写 `room_events`（change_seq 与 message.created）、写 `outbox_events`（message.created）、把发送者当前 active membership 的 `last_read_seq` 推进到新 `room_seq`、更新 `last_activity_at`，提交成功后才返回 ACK；事务内不得调用 Identity/Redis/NATS 等外部服务，失败回滚不得留下消息、日志、Outbox 或序号增量。并发同 key/同房间发送 MUST 由房间锁串行化，只产生一条消息和一致 ACK；不同 key 并发 MUST 得到不重复/不跳号的 room_seq。内部发送入口 MUST 复用同一业务事务并只信任通过服务认证的 `user_id` 上下文；非成员/被禁言/冲突/内部调用者错误 MUST 使用相同稳定语义，不写部分结果。

#### Scenario: 同 key 并发只产生一条消息
- **WHEN** 1/5/10 档工作者同时对同一房间同一 sender/client_msg_id 发送相同内容
- **THEN** 数据库只有一条消息/一条 room_events/一条 message.created Outbox，全部成功请求得到相同 message_id/room_seq 的最小 ACK，无第二条副作用

#### Scenario: 同 key 不同内容冲突
- **WHEN** 已持久化 client_msg_id 被用于发送不同 content 或 content_type
- **THEN** 返回 HTTP 409 `message_conflict`，原 message、request_hash、room_seq、事件和 Outbox 保持不变

#### Scenario: 发送与移除/禁言竞争
- **WHEN** 发送新 key 与 owner 移除/禁言同一成员并发执行
- **THEN** 房间锁决定明确顺序：先提交发送则消息可见且随后移除/禁言生效；先提交移除/禁言则发送被 403 拒绝且无 message/room_events/Outbox/序号增量；不允许半成品或陈旧 epoch 绕过

#### Scenario: 发送成功 ACK 与发送者已读推进
- **WHEN** 当前成员发送新消息
- **THEN** 返回 HTTP 200 最小 ACK，提交后的房间 `last_seq`/`last_change_seq` 各加一，消息 version 1、房间日志 change_seq 与 Outbox payload/版本一致，发送者 membership 的 last_read_seq 等于新 room_seq，其他成员 last_read_seq 不变

#### Scenario: 失败回滚与事务外依赖
- **WHEN** 事务中任一步失败，或 Identity/Redis/NATS 不可用
- **THEN** 消息/日志/Outbox/计数器/序号均原子回滚，不返回 persisted ACK；Identity 不可用时在事务前返回 503，不在事务中发起外部调用

### Requirement: 可见历史、after_seq 与 before_seq 分页
`GET /v1/rooms/{room_id}/messages` SHALL 只对当前 active 成员开放，并只返回 `room_seq > 当前 membership.join_seq` 的消息；`before_seq`（取更早）和 `after_seq`（取更新）MUST 互斥，二者同时出现/非法值 MUST 返回 HTTP 400 `invalid_request`。未指定游标 MUST 返回当前可见的最近一页；默认 50、最大 100；`before_seq` 模式返回按 room_seq 升序的页并提供 `next_before_seq`，`after_seq` 模式按升序返回并提供 `next_after_seq`；`has_more` MUST 准确表示是否还有更多可见消息。响应项 MUST 含消息身份、房间序号、sender、client_msg_id、content_type/content、version、撤回字段（S3 为 null）、created_at/updated_at，不得返回 request_hash、密码、token 或 SQL。非成员 MUST 返回 403 `not_room_member`；被移除后重入只读新 `room_seq > 新 join_seq`，旧历史不能因旧 epoch/旧摘要复活；S3 不实现 `after_change`/编辑/撤回，传入未支持的 `after_change` MUST 明确拒绝而不是静默忽略。

#### Scenario: 成员可见性边界
- **WHEN** A/B 在房间已有消息后 C 加入并读取历史，随后 C 被移除后重入
- **THEN** C 首次/重入只能看到 join_seq 之后的新消息；被移除后读取返回 403，旧消息不会在重入后出现

#### Scenario: 历史分页与排序
- **WHEN** 客户端用 before_seq 从最新页向前或 after_seq 从已知序号向后取多页
- **THEN** 结果升序、无重复/遗漏、limit 边界正确（默认 50、最大 100），next cursor 方向正确且不被未提交/不可见消息污染

#### Scenario: 禁用 after_change 伪成功
- **WHEN** 客户端向 S3 消息接口传入 `after_change`
- **THEN** 请求以 HTTP 400 拒绝，不返回伪恢复结果

### Requirement: 已读位置单调推进与范围
`PUT /v1/rooms/{room_id}/read`（及内部已读入口）SHALL 验证当前 active membership 和 `last_read_seq` 为整数；请求值 MUST 位于 `[当前 last_read_seq, rooms.last_seq]`，小于当前值 MUST 返回 HTTP 409 `read_seq_regression`，大于房间 `last_seq` MUST 返回 HTTP 409 `read_seq_out_of_range`；相等 MUST 为无副作用成功。实际推进只能在单个事务中更新当前 active membership 的 `last_read_seq`，不得跨越 join_seq（当前成员已有约束保证 ≥ join_seq），不得更新房间活动时间或伪造用户控制/Outbox 事件。已读推进不得越过尚未提交的消息；事务失败保留旧值。返回 MUST 包含 `room_id` 与最终 `last_read_seq`。

#### Scenario: 单调与非越界
- **WHEN** 成员先推进到某个已提交序号，再尝试更小值或大于当前房间 last_seq 的值
- **THEN** 前者 409 `read_seq_regression`、后者 409 `read_seq_out_of_range`，数据库值不变；相同值的重复请求成功但不产生额外更新

#### Scenario: 已读与发送并发
- **WHEN** 成员在发送者写入新消息的同时提交不超过当前已提交上界的已读
- **THEN** 不会把 last_read_seq 写到尚未提交的消息序号，提交后发送者的自动推进保留更大值，其他成员值不被覆盖

### Requirement: 原子控制事件与源 Outbox 合同
所有 S3 业务写入 MUST 在同一 PostgreSQL 事务中维护 P1-F 的 `room_events`、`user_control_events`、`user_sync_counters`（仅需要时）与 `outbox_events`；禁止先 ACK 后补写、外部调用参与事务或靠测试脚本补副作用。房间创建 MUST 写 `room.created` Outbox（aggregate_type=room, aggregate_id=room_id, aggregate_version=1）含初始成员/角色/epoch/join_seq 与房间类型/名称；成员添加/移除/禁言 MUST 写 `room.member.changed`（aggregate_type=room, aggregate_version=变更后 acl_version）含目标 user、operation、membership_epoch、acl_version、join_seq、role、muted_until；新消息 MUST 写 `message.created`（aggregate_type=room, aggregate_version=room_seq）含核心消息数据、change_cursor、message_version、room_acl_version、created_at/必要内容。`room.added`/`room.removed` 控制事件 MUST 使用目标 membership 对应的 epoch 与变更后 acl_version/递增控制序号；同一事务内多个用户控制事件 MUST 使用一致锁顺序避免死锁。S3 只写源行，不发布 JetStream、不消费、不调用 Router；幂等/失败请求 MUST 不产生重复 Outbox 或控制事件。

#### Scenario: 写入副作用原子且可核对
- **WHEN** 成功创建房间、变更成员或发送新消息
- **THEN** 独立 PostgreSQL 连接可核对业务行、room_events、控制事件/计数器、Outbox 各恰一次且字段/版本/序号与提交结果一致；失败/重放不产生额外行

#### Scenario: 源事件与 S4 边界
- **WHEN** S3 完成真实房间/消息写入但未启动 Worker/Realtime
- **THEN** Outbox 行处于未发布状态、JetStream 无伪造业务事件；S3 不声称 S4 发布/路由/WS 完成

### Requirement: 真实依赖、错误与边界
S3 实现 MUST 使用真实 PostgreSQL runtime/migrator 角色和真实 Identity 服务完成 POSIX/业务验证，不得用 SQLite/内存 store/mock Identity 伪造事务、会话或用户存在性。所有业务错误 MUST 使用与 S2 一致的 `{"error":{"code","message","request_id"}}` envelope，映射到稳定 400/401/403/404/409/413/415/500/503，message 不含 SQL/DSN/token/内容；未知/未实现业务路由 404、方法不匹配 405、体超 64 KiB 413、非 JSON 415；请求体/日志不得记录原始 token、密码、成员隐私或完整消息正文（错误路径也不泄漏）。S3 不改变 S1 `/health/live`、`/health/ready`、`/metrics` 合同；Collaboration 仍为 PostgreSQL 必需、NATS 可降级；Identity 依赖仅用于业务请求，不作为 S1 health 的必需项；配置缺失/非法必须安全非零失败。

#### Scenario: S1 健康与未实现边界不退化
- **WHEN** 以新必填 Identity 配置启动真实 Collaboration，并调用 health/live/ready/metrics 与未实现业务路由
- **THEN** 健康/指标语义保持 P1-F 合同，新增业务路由正常工作，未实现路由仍为安全 404，退出行为不退化

#### Scenario: 输入/错误安全
- **WHEN** 发送畸形 JSON、过大请求体、错误 Content-Type、无效游标、未知错误或跨房间/跨用户请求
- **THEN** 返回稳定错误 envelope 与正确状态；无 SQL/秘密/正文泄露，无越权写入或隐藏数据返回
