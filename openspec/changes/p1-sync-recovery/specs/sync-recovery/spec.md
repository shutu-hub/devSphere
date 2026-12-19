# Spec Delta

## Purpose

为 P1 建立权威、可恢复、可分页的统一同步路径：客户端从 Collaboration 的控制日志、房间摘要和房间变更日志收敛；早期撤回进入真实事务与实时事件链；健康 WebSocket 的静默漏尾部由独立有界校准发现。该能力为 S6 真实聊天页和 S7 整链验收提供恢复合同，不预建 S6 UI 或生产 HA。

## ADDED Requirements

### Requirement: 统一同步 BFF 与身份绑定

Realtime Gateway SHALL 提供外部 `GET /v1/sync?since=<opaque_token>&limit=<n>`，并 MUST 先通过真实 Identity 内部 `sessions/verify` 验证 Bearer access token；验证失败返回 401，Identity 不可用返回 503，不得以客户端提供的用户/设备/session 头代替认证。认证成功后 MAY 以 Realtime 服务身份调用 Collaboration 内部同步入口，并 MUST 只传递已验证的 user/device/session。BFF MUST NOT 直接读取业务数据库或复制 Collaboration 的控制/目录规则；Collaboration MUST NOT 接受非 Realtime caller 的内部同步请求。

同步 token MUST 为版本化、完整性和篡改可验证的 opaque 值，绑定协议版本、用户、设备、会话；P1 token 只携带用户控制水位、目录 keyset 位置和本轮的 done 状态，MUST NOT 携带全部房间消息 cursor，也不得依赖服务端 per-device 消息副本。令牌密钥 MUST 来自配置、不得硬编码或写入日志。token 格式/签名无效、kind 错误、用户/设备/会话或房间绑定不匹配 MUST 返回 400 `invalid_cursor`；不支持的协议版本、已裁剪日志或回退的高水位 MUST 返回 409 `reset_required`，并带 `reset_scope`，不得静默当作空结果。

#### Scenario: BFF 只接受真实身份
- **WHEN** 客户端不带/使用无效 access token 调用 `GET /v1/sync`，或伪造 `X-Syncwave-*` 身份头
- **THEN** 请求返回 401，不读取任何控制/目录/房间数据；只有通过真实 Identity `sessions/verify` 的 user/device/session 才会进入 Collaboration 内部同步

#### Scenario: token 绑定用户/设备/会话
- **WHEN** 用户 A/设备 1/会话 1 获得的 token 被用户 A 的另一设备/会话或另一用户提交
- **THEN** 请求返回 400 `invalid_cursor`，不替换或忽略 token 的身份绑定，也不返回任何页面数据

#### Scenario: 依赖失败不冒充空同步
- **WHEN** Identity 或 Collaboration 关闭、超时或返回非法响应
- **THEN** BFF 返回 503/对应结构化错误，不返回空控制页、空目录或伪造的成功 token；客户端不得据此推进进度

### Requirement: 用户控制水位 H、控制分页与完整目录

Collaboration 内部同步 MUST 从主库已提交的用户控制日志读取：无 `since` 时捕获当前 `H=user_sync_counters.last_control_seq`，从当前保留控制日志的 floor 起点枚举至 H；有 token 时 MUST 保持 token 中的固定 `H`，控制日志只读取 `(control_old,H]`。`H` MUST NOT 来自序列当前值、Identity 自增 ID 或未提交事务；控制日志、房间摘要和 token 位置 MUST 在分页过程中按固定上界/keyset 规则推进。每页 MUST 返回可用于继续请求的 next token；控制已完成但目录仍有页时，后续请求 MUST 继续目录且不重新扫描已完成控制。

目录 MUST 对当前 active membership 的全部可见房间按稳定 `room_id` ASC keyset 分页，不能按 `last_activity_at` 或第一页充当全列表。摘要 MUST 包含房间当前 `last_seq`、`last_change_seq`、`acl_version`、当前成员 `membership_epoch/role/join_seq/last_read_seq`、`has_unread` 及遵循可见性边界的最近可见消息摘要；不得因某房间未出现在当前单页而推断删除，也不得用旧 epoch 摘要复活已移除关系。当前摘要 MAY 看到 H 后已提交状态，跨页新增/移除/重入 MUST 由后续页或后续控制轮收敛。

`limit` 默认 50、最大 100，作用于控制页和目录页各自；非法值返回 400 `invalid_request`。控制页或目录页的过滤/空结果 MUST 仍按扫描位置推进并返回 `has_more`/next token，不得以 `items` 数量判完成。控制日志的有效 floor、`H` 回退或身份绑定不满足时 MUST 返回 409 `reset_required`，`reset_scope` 为 `sync`；不得假装从空日志重新开始。

#### Scenario: H 固定跨页且新事件留到下一轮
- **WHEN** 首轮捕获 H 后、客户端继续读取控制/目录页期间发生新的控制事件
- **THEN** 当前轮控制输出只包含 `(control_old,H]`，新事件不属于当前轮；当前轮完成后的下一次调用才捕获新 H 并扫描该区间；目录摘要允许展示当前状态但不得被当作控制 H 已提交

#### Scenario: 目录稳定 keyset 覆盖全部可见房间
- **WHEN** 用户有多于 `limit` 的 active 房间，分页期间创建/移除/重入房间
- **THEN** 目录按 `room_id` keyset 连续读取，所有当前可见房间最终出现在本页游标序列中；单页/单轮未出现不直接删除本地房间，重入/移除按 epoch 与明确控制事件合并

#### Scenario: 空页与响应丢失
- **WHEN** 一页的控制或目录记录均被可见性过滤，或客户端在合并响应前丢失该页
- **THEN** 正常返回的过滤空页仍推进实际扫描位置；响应丢失时客户端保留旧 token 重放，接受重复且不跳过未扫描区间

#### Scenario: 控制 floor/裁剪导致 reset
- **WHEN** 客户端 token 的控制起点低于当前保留控制日志 floor，且 `(position,H]` 存在不可扫描缺口
- **THEN** 服务实际查询返回 409 `reset_required` 且 `reset_scope=sync`，不返回空页或新 H 冒充已恢复

### Requirement: History baseline 与房间 after_change 恢复

消息读取入口 `GET /v1/rooms/{room_id}/messages` SHALL 保留 `before_seq`/`after_seq` 历史模式，并支持互斥的 `after_change` 恢复模式。历史模式 MUST 在查询消息的同一 PostgreSQL 快照返回 `change_token` baseline，绑定当前用户/设备/会话、房间、当前 `membership_epoch`、协议和该快照的 `last_change_seq`；客户端可用于初始空缓存，但后续历史页 MUST NOT 仅凭历史响应跳高已有 mutation cursor。

`after_change` 模式 MUST 只扫描 `room_events.change_seq`，不得用消息最大 `version`、`room_seq` 或 `last_read_seq` 代替扫描位置。首轮（空 `after_change`）MUST 建立当前上界 baseline；有 token 时 MUST 保持 token 的固定上界 `U`，按 `(scan_position,U]` 顺序分页，直到扫描到 U。每页 MUST 返回 `items`、`has_more` 和 next token；`items` MUST 返回扫描区间内涉及的每个消息的当前最新实体或 tombstone，去重但仍允许跨页重复，并按当前权限与原消息 `room_seq > current join_seq` 过滤。即使在扫描区间内所有变更都被可见性过滤/实体已被后续版本合并，next 也必须由实际 scan log position 推进。

每页 MUST 重新验证 room 存在、当前 active membership、当前 epoch、token 绑定和日志 floor；member 被移除返回 403 `not_room_member`，room 不存在返回 404，token 绑定/格式错误返回 400 `invalid_cursor`；epoch 改变、日志 floor 缺口或上界回退返回 409 `reset_required` 且 `reset_scope=room`。不得用较新的更新位置向加入前成员泄露旧正文，也不得不返回 tombstone 而以空页隐藏旧变更。

#### Scenario: history 快照给出初始 baseline
- **WHEN** 空缓存客户端读取第一页可见历史并得到 `change_token`，随后发生新消息、成员变化或撤回
- **THEN** token 绑定该历史快照的成员 epoch 和 change 水位；客户端完成历史页合并后，再用 `after_change` 从该 baseline 补齐快照后的日志，后续历史分页不跳高已有 mutation cursor

#### Scenario: 过滤空页仍推进扫描位置
- **WHEN** `(scan_position,U]` 内的记录对应的消息因当前 `join_seq`/可见性/最新实体过滤而不产生新 item
- **THEN** `after_change` 仍推进 next 的扫描位置并正确返回 `has_more`；不因空 `items` 卡死或提前宣称已扫描到 U

#### Scenario: 原 room_seq 控制撤回可见性
- **WHEN** 新成员在原消息之后加入，原消息随后被撤回并产生较新 change 位置的 `message.updated`
- **THEN** 该成员的 `after_change` 不返回不可见的旧消息正文/tombstone，也不因更新事件较新而穿越加入前历史边界

#### Scenario: epoch/floor 变化结构化 reset
- **WHEN** 恢复分页期间用户被移除后重入（epoch 改变）、房间日志 floor 前进造成缺口，或 token 的 `upper/scan_position` 不再可证明连续
- **THEN** 请求返回 409 `reset_required`，`reset_scope=room`；不转换为新 epoch 的静默继续，也不返回假空页

### Requirement: 早期撤回的真实写入与幂等

Collaboration SHALL 提供 `POST /v1/rooms/{room_id}/messages/{message_id}/recall`，使用真实 Identity Bearer access 认证。只有原发送者在当前 active membership 有效且消息按其 `room_seq` 当前可见时 MAY 撤回；非 sender 返回 403 `message_recall_forbidden`，非成员返回 403 `not_room_member`，当前成员但看不到该消息返回 403 `message_not_visible`，房间/消息不存在分别返回 404；mute 仅限制新消息内容，不阻止原发送者撤回已可见消息。P1 只实现撤回，不实现编辑。

撤回 MUST 与同房间发送/成员操作使用同一房间锁顺序，在本地事务内重新验证成员 epoch/可见性、锁定消息并执行：消息 `version` 递增、正文清除为 tombstone、写入 `recalled_at/recalled_by`；`room_seq`、`client_msg_id`、`request_hash`、`created_at` 与最小 ACK 身份 MUST 保持不变；不增加 `rooms.last_seq`，不伪造新消息，不写消息正文到 outbox/日志。事务内 MUST 递增 `rooms.last_change_seq`、写 `room_events` 的 `message.updated` 与 `outbox_events` 的 `message.updated`（aggregate 为消息、版本为新实体版本），并提交后才返回。重复撤回由同一 sender MUST 幂等返回当前 tombstone，不递增 version、不重复写日志/Outbox；并发撤回 MUST 由房间/消息锁串行化且只有一个产生变更副作用。

撤回 MUST NOT 改变原 `request_hash`、原 `client_msg_id` 或原最小 ACK。发送同键相同原请求 MUST 仍按原 hash 返回原最小 ACK，即使消息已撤回或被踢出/移除；不同指纹 MUST 冲突；新键 MUST 按当前成员/禁言/可见规则复验，被移除 sender 的新键拒绝，重入使用新 epoch/join_seq。不得通过清理正文、删除原消息或生成新身份来隐藏这些区别。

#### Scenario: 原作者撤回成功
- **WHEN** 当前 active 成员的原发送者撤回一条在其可见范围内的消息
- **THEN** 返回 tombstone，version 递增，正文清除，`recalled_at/recalled_by` 设置，原 `room_seq/client_msg_id/request_hash/created_at` 不变；同一事务生成 room change 与 `message.updated` Outbox，提交后才返回

#### Scenario: 撤回权限与不存在
- **WHEN** 非 sender、非成员、已移除/重入后看不到原消息的成员或不存在消息的调用者发起撤回
- **THEN** 分别返回冻结的 403/404 错误；不创建 change/outbox、不泄露正文或 tombstone

#### Scenario: 重复/并发撤回幂等
- **WHEN** 同一 sender 重复撤回，或两个并发撤回请求作用于同一消息
- **THEN** 只有一个事务改变 version/写入一条日志和一条 Outbox；其余请求返回同一当前 tombstone，无重复副作用

#### Scenario: 撤回后原键与新键
- **WHEN** 原消息已撤回或被移除后，原发送者以相同 `client_msg_id` 重试原内容，或以新键重新发送，或用户被移除/重入后再次发送
- **THEN** 原键相同指纹返回原最小 ACK、不复活消息；异指纹冲突；新键按当前成员/禁言/join_seq 复验，被移除时拒绝，重入不能看到旧 `room_seq` 之前内容

### Requirement: 撤回事件经 Outbox、Router 与 Gateway 真实投递

`message.updated` SHALL 作为真实 JetStream 持久事件由 S4 Outbox Worker 发布，subject 为 `events.collaboration.message.updated`，信封 aggregate 为 `message_id`、版本为新实体版本，payload MUST 含 `message_id`、`room_id`、原 `room_seq`、`message_version`、`change_cursor`、`room_acl_version`、`recalled_at`、`recalled_by`，MUST NOT 包含被清除的正文或凭据。Router MUST 按事件中的 `room_id` 回源/使用带版本成员快照，并按**原消息 `room_seq`**（`room_seq > current join_seq`）、当前 active 成员和 ACL 版本筛选收件人；不得因 `message.updated` 的较新 change 位置把旧消息 tombstone 发给加入前成员或已移除成员。Gateway SHALL 接受并转发类型/版本匹配的 `message.updated` 节点帧，不伪造 delivered。

#### Scenario: 撤回事件按原消息可见性投递
- **WHEN** 真实房间发生撤回，成员 A 在原 `room_seq` 之前加入、B 在原消息之后加入、C 已被移除
- **THEN** 真实 Outbox/JetStream 收到无正文的 `message.updated`；Router 只向 A 等当前可见成员发布节点帧，B 不因较新 change 位置收到，C 不在当前快照中；Gateway 转发 `message.updated` 帧

#### Scenario: 撤回事件异常 fail-closed
- **WHEN** `message.updated` 缺字段、aggregate/room/message 不一致、成员快照或路由依赖失败
- **THEN** Router 不向未经确认的成员发布，按 S4 的有界重试/毒消息 DLQ/原事件保留规则处理，不先 ACK 或伪造成功

### Requirement: reset、部分失败与日志保留边界

系统 MUST 在任何无法证明扫描连续性的情况下返回结构化 `reset_required`，而不是空页、静默丢变化或推进到新水位。`reset_scope` 在 `/v1/sync` 为 `sync`，在房间 `after_change` 为 `room`；错误响应 MUST 保留稳定 code/message 与 `reset_scope`，不得把失败当成空数据。响应丢失、服务依赖失败或客户端合并失败 MUST 保留旧 token/旧 cursor；成功返回但客户端未合并的页不得被视为已恢复（客户端合同）。S5 MUST 使用现有 P1 控制/房间日志的当前保留 floor 检测裁剪缺口；本阶段不新增自动日志清理 Worker，物理清理由后续已授权阶段/受控运维按安全顺序执行并在 S7 验证，本阶段用真实受控裁剪验证 reset。

#### Scenario: reset 不掩盖失败
- **WHEN** 控制或房间日志已被裁剪、token 上界回退、epoch 不再匹配或身份绑定变化
- **THEN** 对应同步/恢复请求返回 409 `reset_required` 及正确 `reset_scope`，不返回空 items 让客户端误以为已收敛

#### Scenario: 依赖部分失败不产生假空
- **WHEN** BFF 到 Identity/Collaboration 之间有一个依赖超时/失败
- **THEN** 响应为明确错误，客户端保留原 token；不会因单侧空响应推进 H 或删除房间/消息

### Requirement: 健康 WS 的独立校准与有界恢复预算

正常 WS 正式事件 MUST 直接合并展示，MUST NOT 自动为每条事件触发 HTTP `/v1/sync` 或全量房间补拉。协议级客户端 SHALL 运行独立校准任务：以基础间隔 **30s**、抖动 **±20%** 周期检查控制/目录摘要；对每个已知房间，最近一次成功摘要校验超过 **90s** 的最大陈旧窗口时不得宣称在线视图已校准；每轮校准最多读取 **4 个** `limit=50` 的 `/v1/sync` 页、最多并发 **2 个**房间 `after_change`，单设备同时最多 **1 个**正常同步轮；未完成预算时保留 token，下一轮继续，不无限热重试。客户端待合并 WS 缓冲 MUST 有界：最多 **256 帧或 1 MiB**（先到者），最长保留 **30s**；超限/超时 MUST 取消本轮校准并保留旧 cursor，不依赖服务器队列代替客户端内存限制。

校准 MUST 独立于正常 WS 事件计数；测试/运行时 MUST 记录“正常 WS 事件触发的 HTTP sync 次数”和“独立校准请求数”，前者 MUST 为 0。校准发现摘要 `last_seq/last_change_seq`、成员 `(epoch,acl_version)` 或目录变化时，MUST 按范围触发房间 `after_change`/受控重新读取并在有界窗口内恢复；不能以 WS 健康或收到后一条事件作为最后事件已送达的证明。

#### Scenario: 健康 WS 静默漏掉最后事件
- **WHEN** WS 连接持续健康但客户端视图漏掉一条已提交事件的最后变化，且独立校准按抖动间隔运行
- **THEN** 校准在 90s 最大陈旧窗口内通过当前摘要发现该房间变化，按预算触发真实 `after_change` 补齐；正常 WS 事件没有触发逐条 HTTP sync

#### Scenario: 校准缓冲/并发超限
- **WHEN** 校准/补拉期间 WS 缓冲超过 256 帧、1 MiB 或 30s，或同时超过 1 个 sync/2 个房间补拉
- **THEN** 客户端取消本轮、保留旧 cursor 并明确 stale，不丢弃旧进度、不无限重试或把部分结果伪造成已完成

#### Scenario: 正常 WS 不触发同步
- **WHEN** 连续收到正常 `message.created`/`message.updated` 事件
- **THEN** 客户端直接合并，不新增 HTTP `/v1/sync` 请求；校准请求单独计数，测试可分别断言
