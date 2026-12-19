# Design

## Context

参见 [proposal](proposal.md) 与 [collaboration-message spec](specs/collaboration-message/spec.md)。P1-F 已在 `syncwave_collaboration` 创建 `rooms/room_pairs/room_members/messages/room_events/user_control_events/user_sync_counters/outbox_events` 和 `syncwave_collaboration_runtime` DML 权限；S2 已提供真实 Identity 认证、`POST /internal/v1/auth/sessions/verify` 与 `POST /internal/v1/users/batch`（仅 Collaboration caller 允许）。S3 需要在不修改既有表/迁移、不跨库、不在事务中调用外部服务的前提下，实现真实房间/成员/消息/已读业务，并为 S4/S5 留下可核对的控制事件与源 Outbox。

## Goals / Non-Goals

**Goals:** 真实 PostgreSQL 事务/房间锁/room_seq/幂等 ACK/可见历史/成员 epoch/控制事件/Outbox；真实 Identity 认证与用户存在性校验；S1 健康合同不退化；真实集成与预算证据。

**Non-Goals:** 不新增表/迁移、不实现 Outbox Worker/JetStream 发布、不实现 WebSocket、`/v1/sync`、`after_change`、消息编辑/撤回（S4/S5）、不实现 React/Electron 聊天页（S6）、不做群改名/转让/解散/管理员角色、不实现 Files/Notifications/Social、不部署生产、不提交/归档。

## Decisions

### 1. 模块、服务边界与配置

- Collaboration 新增 `config`（Identity 出站 URL/自身服务 token/Realtime 入站 token）、`identity`（真实 HTTP 客户端）、`error`（统一错误 envelope）、`http`（DTO、认证中间件、handler/路由）与 `service`（真实 PostgreSQL 业务操作/SQL）。不建空 `domain/application/adapters` 目录；纯校验、SQL 和事务直接放在这些职责模块中。
- `serve()` 改用 `platform::server::run_with` 装配业务 Router 与 `Dependencies`；保留 `migrate()`；增加仅供真实集成测试读取同一环境的装配入口（不引入 mock state）。
- Collaboration 新增必填配置：
  - `SYNCWAVE_IDENTITY_INTERNAL_URL`：http/https 根 URL，不允许 userinfo/query/fragment，用于调用真实 Identity 内部接口；
  - `SYNCWAVE_IDENTITY_SERVICE_TOKEN`：Collaboration 自己的 Identity 服务 caller 凭据（值与 Identity 的 `SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN` 相同）；
  - `SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN`：Collaboration 内部入口允许的 Realtime caller 凭据。
  服务 token MUST ≥32 个可见 ASCII 字符且本服务这两个 token 不相等；缺失/非法时安全非零失败，错误只给固定 code，不打印 URL 凭据/token。示例文件放占位值，已忽略本地 env 同步更新；不改变 Identity 的配置合同。
- 真实 Identity 客户端：使用已有 `reqwest`（无自动重试、无重定向、连接/请求 deadline、响应大小上限）；服务 token 只放 Authorization 头，不记录日志。`sessions/verify` 的 401 映射为外部 `unauthorized`，网络/超时/5xx/非法响应映射为 `dependency_unavailable`；`users/batch` 的任何非 200/不可用同样映射为 503。`users/batch` 按最多 100 个 UUID 分块调用（group 初始成员最多 499 个），任何缺失/不存在 ID 返回 400 `invalid_member`。不读取 Identity 表、不缓存用户/会话、不把普通 access token 当服务凭据。
- 平台边界：Collaboration 仍通过 platform 的 `Dependencies` 使用 PostgreSQL（必需）与 NATS（可降级）；S3 不新增 Redis 业务连接。S1 `/health/live`、`/health/ready`、`/metrics` 和退出语义保持原合同，Identity 依赖不加入该 health 矩阵。

### 2. 真实外部/内部 HTTP 合同

- 外部认证中间件：读取固定 `Authorization: Bearer`，调用 Identity `sessions/verify` 得到 `user_id`，写入请求上下文；不信任 `X-User-Id`/`X-Actor` 等头。外部业务路由：
  - `POST /v1/rooms`
  - `GET /v1/rooms?cursor=&limit=`
  - `GET /v1/rooms/{room_id}`
  - `GET /v1/rooms/{room_id}/members?cursor=&limit=`
  - `POST /v1/rooms/{room_id}/members`
  - `DELETE /v1/rooms/{room_id}/members/{user_id}?expected_epoch=`
  - `PATCH /v1/rooms/{room_id}/members/{user_id}`
  - `POST /v1/rooms/{room_id}/messages`
  - `GET /v1/rooms/{room_id}/messages?before_seq=&after_seq=&limit=`
  - `PUT /v1/rooms/{room_id}/read`
- 内部入口：`POST /internal/v1/rooms/{room_id}/messages`、`PUT /internal/v1/rooms/{room_id}/read`；内部认证只接受 Realtime token，请求体显式 `user_id` 来自可信 caller；外部 access token/伪造 caller 头不得通过。S3 不实现 `/internal/v1/sync`、`membership-snapshot` 或未列出的内部路由。
- DTO：
  - 创建：`{"type":"direct"|"group","name":string|null,"member_ids":[uuid,...]}`。direct 必须 `member_ids` 恰 1 个非本人 UUID、`name` 缺省/null；group 必须 `name` 1–60 字符，`member_ids` 默认 `[]`，不得含创建者或重复。创建响应 HTTP 201（direct 已存在时 HTTP 200）为 `RoomDetail`。
  - 房间 summary（列表/详情共享字段）：`id,type,name,created_by,last_seq,last_change_seq,acl_version,last_activity_at,created_at,membership{membership_epoch,role,join_seq,last_read_seq},has_unread,last_message`；`last_message` 为最近可见 `MessageView` 或 null；详情额外 `member_count`。列表 `{items,has_more,next_cursor}`。
  - 成员：`{"user_id":uuid}` 添加（HTTP 201 `RoomMemberView`）；`RoomMemberView` 含 `user_id,role,membership_epoch,join_seq,muted_until,joined_at`；列表 `{items,has_more,next_cursor}`，只严格 active 成员按 user_id 升序，默认 50/最大 100。删除/退出 HTTP 204；禁言请求 `{"muted_until": RFC3339|null, "expected_epoch": int}`（字段必须存在，null 清除禁言）返回 `RoomMemberView` HTTP 200。
  - 消息发送：请求 `{"client_msg_id":string,"content_type":"text/plain","content":string}`；内部请求多 `user_id`。成功（含同 key 重试）HTTP 200 最小 ACK `{"message_id","room_id","room_seq","client_msg_id","created_at"}`；不返回正文/请求指纹。不同指纹 HTTP 409 `message_conflict`。
  - 历史：`MessageView` 含 `id,room_id,room_seq,sender_id,client_msg_id,content_type,content,version,recalled_at,recalled_by,created_at,updated_at`；`before_seq` 与 `after_seq` 互斥，默认最近一页；默认 50/最大 100；response `{items,has_more,next_before_seq,next_after_seq}`；无游标时 next_before_seq 用于向更早。`after_change` 必须解析并显式 400，未知 query 参数也拒绝（严格 query）；S3 不返回恢复结果。
  - 已读：`{"last_read_seq":int}`（内部多 `user_id`）；返回 HTTP 200 `{room_id,last_read_seq}`；相等为无副作用成功。
- 游标：房间列表按 `last_activity_at DESC,id DESC`，成员列表按 `user_id ASC`；使用不透明 hex 编码（房间：`unix_micros:room_uuid`；成员：user_uuid 的 16 字节），解析严格，非法游标 400 `invalid_cursor`。所有列表默认 50、最大 100，越界/0/非法 limit 400 `invalid_request`。所有时间 UTC RFC3339。
- 输入边界：JSON Content-Type，体上限 64 KiB（500 成员 ID 的 group 创建可容纳；超出 413），4xx 安全映射；未实现业务路径 404、方法不匹配 405。错误 envelope 与 S2 一致；错误码至少包含 `invalid_request,invalid_json,invalid_cursor,unauthorized,service_not_allowed,forbidden,not_room_member,room_not_found,member_not_found,invalid_member,member_exists,owner_cannot_leave,owner_cannot_be_removed,owner_cannot_be_muted,direct_members_immutable,room_member_limit,membership_epoch_conflict,message_conflict,muted,read_seq_regression,read_seq_out_of_range,payload_too_large,unsupported_media_type,dependency_unavailable,internal_error`。

### 3. 房间与成员事务

- 创建 direct：先校验 peer 存在（Identity batch）与非本人；事务内用 `pg_advisory_xact_lock(hashtextextended('direct:<uid_low>:<uid_high>', 0))` 串行化同一无序用户对，查询 `room_pairs`：存在则返回该房间（HTTP 200，不写任何新副作用）；否则新建 room（`acl_version=1,last_seq=0,last_change_seq=0`）、`room_pairs`、两名 epoch=1 的 `member` 成员（`join_seq=last_read_seq=0`）、两个排序后的 `room.added` 控制事件和 `room.created` Outbox，返回 201。direct 角色均为 `member`，成员集不可变且永不退出/加人/禁言。
- 创建 group：校验名称、成员集合与 Identity 存在性；创建者为 `owner`，其余为 `member`，全部 epoch=1/join_seq=last_read_seq=0；active 总数 ≤500；写所有成员 `room.added`、递增 `user_sync_counters`（按 user_id 排序）与一个包含初始成员的 `room.created` Outbox。
- 所有成员变更先锁房间行（`SELECT ... FOR UPDATE`），再按稳定顺序操作 `room_members`；成员添加/重入新 epoch = `COALESCE(MAX(membership_epoch),0)+1`，`join_seq = rooms.last_seq`，`last_read_seq = join_seq`。移除/退出设置 `left_at=now()`，保留旧行；不删除历史。每次成功变更递增 `acl_version` 并写一个 `room.member.changed`。
- 权限/边界：只有 active owner 可添加/移除/禁言群成员；普通成员只能 `DELETE` 自己（退出）；owner 不能退出/被移除/被禁言；direct 的成员操作一律 409 `direct_members_immutable`。移除/退出的目标必须是 active 成员且 `expected_epoch` 等于其当前 epoch；不匹配 409 `membership_epoch_conflict`，无 active 目标 404 `member_not_found`（owner 自退出先判定 409 `owner_cannot_leave`）。添加已有 active 目标 409 `member_exists`；有效成员总数达到 500 时 409 `room_member_limit`。禁言组外/非 owner 403 `forbidden`，禁言 owner 409 `owner_cannot_be_muted`；禁言只写 `muted_until`，清除时 null，不改历史。
- 控制事件：`room.added`/`room.removed` 都使用目标 membership 的 epoch 和变更后 `acl_version`，并在同一事务用 `user_sync_counters` 原子递增后的 `control_seq` 写入；room.created 初始成员的 `room.added` 使用 epoch=1、acl_version=1。多个用户时按 user_id 升序更新计数器/插入事件，避免锁序死锁；禁言与消息发送不写控制事件。Outbox 写入使用同一事务，不调用外部网络。
- 房间活动时间仅在创建和新消息时更新；成员变更不改变排序时间。`has_unread = rooms.last_seq > membership.last_read_seq`；列表/详情的 recent message 以当前 membership 的 `room_seq > join_seq` 过滤，无可见消息为 null。房间列表只查当前用户 active 成员关系。

### 4. 消息事务、幂等与历史

- 验证 `client_msg_id` 正则 `[A-Za-z0-9_.:-]{1,64}`、`content_type == "text/plain"`、`content` UTF-8 字节长度 ≤8192；内容可为空（合同未设最小值），不合法分别 400 `invalid_request`/`invalid_content_type`。请求指纹固定为 `SHA-256(content_type 的 UTF-8 字节 || 0x00 || content 的 UTF-8 字节)` 32 字节，存 `request_hash`；不得包含 client_msg_id、sender、room 或时间。
- 发送新 key 事务顺序：`SELECT rooms ... FOR UPDATE`（无房间 404）→ 查询 `(room_id,sender_id,client_msg_id)`：已存在则比较指纹；相同返回原最小 ACK（即使发送者之后被移除/禁言，只要外部/内部调用者认证成立），不同 409；不存在才加载当前 active membership（无则 403 `not_room_member`；`muted_until > now()` 则 403 `muted`）→ 新 room_seq = last_seq+1、新 change_seq = last_change_seq+1 → 更新房间 counters 与 `last_activity_at=now()` → 插入 messages（UUIDv7、version=1、request_hash、content）→ 插入 room_events（change_seq、event_type=`message.created`、message_id、message_version=1）→ 更新发送者当前 epoch 的 last_read_seq 为 room_seq（保持其他成员不变）→ 插入 `message.created` Outbox → 提交后返回 ACK。token/用户存在性/成员校验等外部网络调用必须在进入该事务前完成；事务内不调用任何外部服务。
- 并发由房间行锁串行化：同 key 并发只有首个新键写入，后续命中同指纹返回相同 ACK；不同 key 获得连续不重复 room_seq。数据库唯一约束 `(room_id,room_seq)` 与 `(room_id,sender_id,client_msg_id)` 作为最终兜底；任何约束/写失败整体回滚，不留 message/room_events/outbox/序号增量。不自动重试业务事务或客户端请求。
- 内部发送共享同一事务函数，只把认证得到的 `user_id` 作为可信 sender；不伪造身份头。S3 没有消息编辑/撤回/after_change；`room_events` 只为 message.created 写入，S5 再扩展 after_change/撤回。
- 历史查询：先验证 active 成员（房间不存在 404，非 active 403），SQL 固定 `room_seq > join_seq`；before 模式取小于 before_seq 的最新 limit+1 后按升序返回，after 模式取大于 after_seq 的最早 limit+1 后升序返回；响应仅含 MessageView（无 request_hash）；`has_more` 基于是否多取 1，`next_before_seq` 为该页最小 room_seq（has_more 时），`next_after_seq` 为该页最大 room_seq（has_more 时）；默认/无游标为最新一页。移除/重入只由新 active membership 的 join_seq 决定可见性。
- 已读：锁房间行以保证与发送/成员变更的明确顺序；验证 active membership；`req < current` 409 `read_seq_regression`，`req > rooms.last_seq` 409 `read_seq_out_of_range`；`req == current` 返回 200 不更新；`req > current` 只更新当前 epoch membership 的 last_read_seq。不会推进到未提交消息，不改活动时间/控制事件/Outbox。

### 5. 控制事件与 Outbox 源 payload

所有写入均在业务事务中完成；Outbox 初始 `status=pending`、`attempts=0`，S3 不发布。字段：

- `room.created`：`aggregate_type='room'`，`aggregate_id=room_id`，`aggregate_version=1`，`schema_version=1`；payload 含 `room_id,type,name,created_by,acl_version,created_at,members:[{user_id,membership_epoch,role,join_seq}]`（members 按 user_id 升序）。direct/group 都写一次。
- `room.member.changed`：`aggregate_type='room'`，`aggregate_id=room_id`，`aggregate_version=变更后的 acl_version`；payload 含 `room_id,user_id,operation("added"|"removed"|"muted"|"unmuted"),membership_epoch,acl_version,join_seq,role,muted_until`；每次成功只写一条。
- `message.created`：`aggregate_type='room'`（与核心设计的 `aggregate_id=room_id, aggregate_version=room_seq` 一致），`aggregate_id=room_id`，`aggregate_version=room_seq`；payload 含 `message_id,room_id,room_seq,sender_id,client_msg_id,message_version=1,change_cursor,content_type,content,created_at,room_acl_version`。S5 的 `message.updated` 才使用 `aggregate_type='message'`/message_id/实体版本。
- 每条写入使用新 UUIDv7 `id` 与一次业务变更生成的 UUID `trace_id`；不把 token/密码写入 payload；message payload 只含必要受控小正文。后续 S4 负责 JetStream subject/Worker，S3 不创建 stream/consumer。

### 6. 错误、真实依赖与测试策略

- 复用 S2 envelope `{"error":{"code","message","request_id"}}`；提交/校验错误返回固定 code，不吞错误求绿。404/405 仅作用于 Collaboration 业务 Router，不改变 S1 健康/指标路由。
- 使用真实 `syncwave_collaboration_runtime` 连接执行业务 SQL；测试用独立连接核对房间/成员/消息/日志/控制/计数器/Outbox 权威终态，不能只信 HTTP。真实 Identity 服务必须可达，测试 token 通过真实注册/登录取得；禁止 mock Identity/内存 store。必须覆盖：direct 并发/重复、group 初始成员、成员添加/移除/退出/禁言与 epoch 重入、500 上限、direct 不可变、同 key 同/异指纹、房间锁并发 1/5/10、同 key 100 次、发送与移除/禁言竞争、历史可见性与分页、已读单调/越界/并发、非成员/伪造头、Identity 503、Outbox/控制事件原子性与回滚、S1 health/退出回归。
- 真实入口预算：每个公开接口至少 20 次正式调用；消息发送/历史/已读/成员操作的场景按验收计划做百次级复验；并发档至少 1/5/10；记录 P50/P95/P99、失败分母、数据库终态与恢复；另保留故意失败 baseline（例如 epoch 未校验/失败时仍写 Outbox/同 key 重复写）非零输出。S3 只声明本阶段自测，最终独立验收在 S7。

## Risks / Trade-offs

- [每次外部业务请求都调用 Identity sessions/verify] → 与 S2 不做身份缓存的冻结合同一致；P1 以正确撤销/简单性为先，记录延迟/失败分母，不引入不安全缓存。
- [群创建/成员校验依赖 users/batch] → 事务外真实网络调用可能导致身份服务不可用时业务不可用；返回 503 并 fail-closed，不接受未验证用户 ID，也不跨库绕过。
- [房间行锁可能成为热房间瓶颈] → P1 用房间锁保证消息/序号/成员的线性顺序；记录并发指标，后续性能优化作为单独变更，不在本阶段重试或放宽。
- [direct 匿名角色均为 member] → direct 没有 owner 操作；群 owner 规则才需要 owner 角色，减少不对称权限。
- [64 KiB 请求体上限与 500 成员] → 500 个 UUID 约 20 KiB，64 KiB 足够；消息内容单独限制 8 KiB；上限有明确测试和 413 错误。
- [S3 只有源 Outbox，无 Worker] → 不声称事件已发布；S4 必须使用同一行/版本/lease 合同实现 Worker/Realtime 并补发布/重试测试。

## Migration Plan

无需新增迁移；使用 P1-F 的 8 张 Collaboration 表及已有索引。实施顺序：配置/Identity 真实客户端与认证中间件 → 房间/成员业务与真实集成测试 → 消息/历史/已读事务与并发/失败测试 → Outbox/控制事件字段核对与预算 → 文档/证据。不修改 P1-F 历史迁移/证据，不发布 JetStream、不实现 S4–S6。
