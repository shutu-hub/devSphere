# Syncwave Phase 1 Realtime 服务扩展设计草案（Gateway / Sync BFF / Router）

日期：2026-12-16；分支：`refactor`；状态：**设计草案，交 lead 整合后进入 OpenSpec/冻结；不是实现、不是验收证据，也不是已冻结规格。**

本文只新增本设计草案文件；没有修改业务代码、OpenSpec、迁移、测试、配置、依赖、容器或数据库，没有执行构建、测试、性能、故障注入或 Electron 验证，也没有提交/推送/归档。文中所有"必须/将/应"都是待 lead 冻结、待实现和待真实测试证明的义务；所有代码行号都是当前工作树只读证据；所有性能、容量、响应大小、关闭码、错误码、流/消费者/ACL 名称都是候选，不代表已实现或已通过。

输入：[AGENTS.md](../../../../AGENTS.md)、[微信式基础 IM 执行计划](../../wechat-im-parity-plan.md)、[Phase 1 指令](../phase-1-directives.md)、[研究 01](../research/01-contacts.md)/[02](../research/02-groups.md)/[03](../research/03-conversation-actions.md)/[04](../research/04-files-media.md)/[05](../research/05-stickers-emoji.md)/[06](../research/06-client-ux.md)/[07](../research/07-schema-perf.md)、[Collaboration 设计草案](collaboration-design.md)、[Files 设计草案](files-design.md)（后两份尚在按 lead 裁决更新；冲突时以 lead 的冻结决定为准）、lead 2026-12-16 给 Realtime owner 的冻结边界消息，以及当前 `syncwave-rust/services/realtime`、`syncwave-rust/crates/platform`、`syncwave-rust/deploy`、`syncwave-rust/services/collaboration` 与 `syncwave-web` 的协议/同步消费代码。

> **Lead 已冻结、本文遵循的边界（不得由本文改动）：**
> 1. 下载/预览：Collaboration 签发短时 HMAC file grant，Files 本地验证并由 Files 每请求经 Identity 验会话；不回调 Collaboration；TTL=30s；撤权窗口明确；Realtime 不参与文件字节/授权。
> 2. 文件类消息：新增 `content_type` `image`/`file`/`sticker`，每条恰一个 `file_id`，规范 JSON `{"file_id":"<id>"}`；WebSocket 协议升 **v3**，旧 v2 明确拒绝/重置；文件引用事件在独立 Files 引用 stream，不进 `events.collaboration.>`/Router 消费；Outbox envelope `schema_version` 暂保持 2，file-ref 走新 `event_type`/新 stream。
> 3. 联系人/群：`/v1/sync` 增加完整枚举 `contacts`/`friend_requests`/`blocks` 页段；共享 sync/room token codec 从 v2 升 **v3**（v2 token 明确 `reset_required`）；群资料/pin 是加性字段；群 `room.member.changed` 只对成员集合变化写（邀请/移除/退出/解散），角色/禁言/转让/全员禁言/资料/置顶不写；解散写一条 room-level changed + 逐成员控制事件；Router 对 disbanded 房间返回空成员并 fail-closed；收藏页段后续用 sync token v4。Realtime BFF 只透传/鉴权/版本处理，不复制业务规则。
> 4. no-FK 已实现：Identity/Collaboration 当前 migration version=2、FK=0；Realtime 无业务库。
> 5. 本阶段不做 Files 服务实现，但 Realtime 设计要为协议 v3、文件 message event payload、sync v3/v4、NATS stream 分隔、Router 误判防护、容量/响应上限做准备。

---

## 0. 结论摘要

### 0.1 主要结论

1. **Realtime 保持无业务库、无迁移、无业务 SQL。** Gateway 只做 WS 握手/会话/租约/有界队列/协议适配、把发送/已读转发给 Collaboration；Router 只消费既有 4 类 Collaboration Outbox 事件、读取成员快照/Redis 租约并做节点投递；`/v1/sync` BFF 只做 Identity 会话校验、把请求透传给 Collaboration 并返回 JSON。文件字节、文件授权、文件元数据、消息内容语义、同步 token、联系人与群规则都不属于 Realtime。
2. **三个版本空间相互独立，不能混用：**
   - **sync/room token codec**：Wave 1 升 v3（新增 contacts/friend_requests/blocks 完整枚举页段），v2 token 显式 `reset_required`；Wave 4 收藏页段升 v4，v3 token 显式 reset。sync 与 room `after_change` 共享 codec，因此房间 token 也会被 reset；Realtime 不解析 token。
   - **WebSocket protocol**：在启用新消息内容类型（`image`/`file`/`sticker`）的 Wave 3 由 v2 升 **v3**；v2 客户端必须在握手/升级前被明确拒绝，不能让其连上后静默丢弃 v3 帧。Router 与 Gateway 用同一协议常量，必须同一发版窗口升级。
   - **Outbox envelope**：所有事件（包括新的 Files 引用事件）`schema_version` 保持 **2**；Router 仍只接受 2。文件引用事件靠新 `event_type` + 新 subject + 独立 stream 隔离，而不靠 schema 版本隔离。
3. **WS v3 需要一个可验证的版本 gate。** 仅把帧里的 `version` 字段改成 3 不够：旧 v2 客户端仍能升级 WS，只是其 `parseServerFrame` 会把 version≠2 的帧静默丢弃。建议在升级前强制 `Sec-WebSocket-Protocol: syncwave.ws.v3`（或等价协商）：缺失/不匹配时升级前 HTTP 400 `unsupported_protocol`，且**不消费一次性票据、不写租约**；帧内版本字段仍逐帧校验作为纵深防御。新客户端必须同时校验 101 响应选中的协议和 `connection.ready.version=3`，否则明确失败而非"已连接但无帧"。
4. **Gateway 不复制内容白名单/JSON 校验。** `message.send` 帧形状不变，Gateway 原样转发 `content_type`/`content`（保持指纹身份）；`invalid_content_type`/`invalid_content`、Files 相关稳定错误由 Collaboration 返回，Gateway 以 `error` 帧带 `request_id` 透传并保持连接；只有帧结构/版本错误才按 1008 关闭。新内容类型在服务端写入端由 Collaboration 严格校验，在客户端由统一的 v3 解析器处理；任何未知 `content_type` 都不能被新客户端"静默丢弃"。
5. **Router 的消费面不变。** Router 仍只消费 `SYNCWAVE_COLLABORATION_EVENTS`＋durable `realtime-router`＋filter `events.collaboration.>` 上的 `room.created`、`room.member.changed`、`message.created`、`message.updated`；`expected_subject`、`schema_version=2`、DLQ、重试语义不变。Wave 3 唯一必须的变化是它和 Gateway 共用的帧版本常量由 2 变 3，以及对应单元/集成/混合版本测试。
6. **成员集合变化与 ACL 版本是 Router 正确性的全部依赖。** 邀请、移除/退出、解散各写一条 room-level `room.member.changed`（无逐成员 Outbox）；解散另有逐成员 `user_control_events.room.removed`（供 `/sync`，不进 NATS/Outbox）与一条 `file.scope.released`（Files stream）。角色/禁言/转让/全员禁言/群资料/置顶不写 Outbox；这些变化不改变 Router 可投递成员集合。角色/禁言/转让/全员禁言仍递增 `acl_version`，后续 `message.created`/`message.updated` 携带新 `room_acl_version`，Router 因此按需刷新快照；资料/置顶不改变权限或路由。若未来出现新的真实消费者，另立设计，不把这些事件塞给 Router。
7. **解散 fail-closed 的落点：** Collaboration 的 `membership-snapshot` 必须读取 `rooms.status`，房间非 active 时返回**空成员 + 当前 `acl_version`**（不能返回 404/500，否则 Router 会重试到 DLQ）；Router 现有"空成员→无目标"逻辑已可处理，不需要理解 `disbanded` 文案或角色/禁言字段。另建议 Router 在 `room.created`/`room.member.changed` 强制刷新，并在刷新失败/版本不足时驱逐房间缓存，避免旧缓存在后续低于旧 ACL 版本的消息事件上被继续使用。不宣称零窗口：解散前已提交的消息仍可能按当时成员投递。
8. **Files 引用事件隔离 scheme：** 新增 event type（`file.reference.confirmed`/`file.reference.released`/`file.scope.released`）映射到新的独立 Files 引用 stream（候选 `SYNCWAVE_FILES_REF_EVENTS`/`events.files.file_reference.>`），Files 有自己的 durable consumer 与 DLQ；平台/lead provisioning，Collaboration Outbox Worker 增加 subject 映射，Files 消费；Router 不订阅、不扩展 `expected_subject`、不把新事件放进 collaboration stream。由于 schema 仍是 2，**subject/stream 隔离是安全边界**，必须有真实 NATS/JetStream 的静态+动态证明。
9. **`/v1/sync` BFF 对 v3/v4 基本不需要业务代码改动。** 当前 Gateway 把 Collaboration 响应反序列化为 `serde_json::Value` 再返回（`services/realtime/src/internal.rs:362-393`、`gateway.rs:264-286`），新增顶层页段会原样保留；reset 错误已由 `map_collab_error` 透传 `reset_scope=sync`（`gateway.rs:253-262`）。需要的是契约/真实测试：v2 token 经 BFF 得到 409 `reset_required`、v2 `after_change` token 直接由 Collaboration 得到 `reset_required(room)`、v3 满页响应与 2 MiB 上限、错误/失败保持旧游标等。建议但不强制增加 transport 级硬化：流式响应读取上限、超限的稳定错误码；若是 lead 要 HTTP 客户端版本 gate，再另行加头/参数，不改业务规则。
10. **2 MiB 响应上限必须联合验证。** Realtime BFF `MAX_COLLAB_RESPONSE_BYTES` 与 Electron Main `CHAT_MAX_RESPONSE_BYTES` 都是 2 MiB；BFF 今天在超限时返回 `dependency_unavailable`（503），Electron Main 在超限时给出 `response_too_large`/`invalid_response`。按当前 schema 上限（limit≤100、content≤8192 字节、备注≤60 字符、附言≤200 字符）的**粗略估算**，v3/v4 满页最坏约 1 MiB 量级、应低于 2 MiB，但这是估算，不是实测；不得截断、不得把超限当空集或成功。必须在真实最坏数据上测出实际字节数；若超限必须稳定失败并保留旧游标，必要时由 lead 调整页预算或双端上限。
11. **不启用没有真实 Files 支持的新内容类型。** Wave 1 只有 sync token v3（联系人/群字段），WS 仍为 v2，避免提前破坏旧客户端；Wave 3 才在 Files、新 stream/consumer/DLQ、Outbox 映射、协议 v3 gate 和 Web/Electron 全部就绪的同一发布窗口启用 `image`/`file`/`sticker`；Wave 4 只升 sync token v4（收藏）并复用既有 sticker 协议语义。不得在没有真实 Files 时建假 file 消息、假 grant 或假 stream。
12. **所有测试/性能/SLO/容量/资源数据都是待执行计划。** 本文不声称任何测试、故障、P99、JetStream/Redis/PG 指标、Electron 验证已执行或通过；证据落点与受影响测试/预算见 §8/§9。

### 0.2 本文明确不做

- 不在 Realtime 新增业务表/迁移/SQL、Files 字节代理、file grant 签发/验证、聊天规则/联系人或群规则/文件元数据解析、第二套同步或 WS 通知帧。
- 不改变 P1/S4/S5 的会话撤销（≤20s 检查、4401）、租约、有界队列、Origin 白名单、DLQ/重试/outbox 事务内无外部调用、消息幂等/撤回/同步语义。
- 不实现 Files、不启用新内容类型、不创建新 NATS stream/ACL/setup、不修改 OpenSpec/tasks/配置/依赖/容器/DB（均属后续实现或 lead/platform owner）。

---

## 1. 服务边界、所有权与当前实现证据

### 1.1 职责边界（本阶段不变）

| 组件 | 拥有/负责 | 明确不做 | 现有证据 |
| --- | --- | --- | --- |
| `realtime-gateway` | `GET /ws` 握手（Origin、票据、协议协商）、Redis 连接/用户/节点租约、心跳/会话状态检查、每连接有界队列、节点投递校验、发送/已读到 Collaboration 的内部转发、错误/关闭码 | 不查房间成员/消息/内容/文件；不生成/解析 sync token；不写业务库；不向 Files 发请求 | `services/realtime/src/gateway.rs`、`config.rs`、`lease.rs` |
| `realtime-router` | durable 消费 `SYNCWAVE_COLLABORATION_EVENTS` 的 4 类事件；成员快照（带版本/5s 缓存）；Redis 租约目标解析；Core NATS `delivery.node.<node_id>` 发布；毒/重试耗尽事件写 Realtime DLQ | 不订阅 Files stream；不解析角色/禁言/资料/置顶/文件内容；不写业务库；不新增消费者 | `services/realtime/src/router.rs` |
| `/v1/sync` BFF（Gateway 内） | 校验用户 access token（Identity `sessions/verify`）；带 user/device/session 头调 Collaboration 内部 `/internal/v1/sync`；透传 JSON/错误；`reset_required` 透传 | 不解析/生成 token、不解析页段、不读 PG、不缓存、不重试业务查询、不做联系人/收藏规则 | `gateway.rs:264-286`、`internal.rs:362-393` |
| Identity | WS 一次性票据、会话 verify/status、access session verify；本设计不改其特征/接口 | Files 的 caller（除非 lead 决定新增 wst3，本设计默认不改） | `internal.rs:68-137`；Identity 现状由 S2/S4 冻结 |
| Collaboration | sync token codec v3/v4、`/v1/sync` 页段、成员快照（解散时为空）、消息内容校验、群成员事件策略、Outbox envelope 与新文件事件写入 | 不感知节点/socket；不消费 Files stream；不改变 Router 消费者契约 | `services/collaboration/src/{sync.rs,service.rs,outbox.rs,http.rs}` |
| Files（后续） | 文件/对象/引用/读 grant 校验、Files 引用事件消费、DLQ；不向 Realtime 发请求 | 不参与路由、不提供同步页段、不进入 WS payload | [files-design.md](files-design.md)、lead 冻结的 grant 边界 |
| Platform | NATS stream/consumer/DLQ/ACL/setup、compose、NATS 用户权限、Files 新服务的运行前置 | 不在 Realtime 内隐式创建/修改 stream | `crates/platform/examples/nats_p1_setup.rs`、`deploy/compose/nats.conf` |

- **文件读取授权的边界（Realtime 视角）**：lead 已冻结短时 HMAC file grant（TTL=30s）由 Collaboration 签发、Files 本地验证并每请求经 Identity 验证会话；Realtime 不签发/不验证/不存储/不转发 grant，不在 WS 帧或 `/v1/sync` 响应中返回 grant/文件字节/文件元数据/对象 URL，也不延长或缩短该 TTL 撤权窗口。WS 与 `/v1/sync` 只携带消息中的 `file_id` 字符串（与文本相同的不透明载荷）；客户端经 Main、Collaboration grant 端点与 Files 读取，属于 Web/Electron/Files 边界。`file_id` 在 Router/Gateway/BFF 中不是授权依据。

### 1.2 当前实现的只读证据（本文没有改动这些文件）

| 主题 | 证据（当前工作树） | 观察 |
| --- | --- | --- |
| WS 协议版本 | `services/realtime/src/protocol.rs:10` | `PROTOCOL_VERSION = 2`；`parse_client_frame` 在 `:71-76` 拒绝 version≠2；`message_event` 在 `:148-155` 组装服务端帧。 |
| 握手前检查 | `gateway.rs:288-292,294-353` | 只在 HTTP 升级前检查 Origin、票据格式（`wst2.` + 64 hex）、Identity 票据验证并写租约；**无客户端协议版本协商**；升级后立即发 `connection.ready`。 |
| 票据/Origin/会话/租约 | `gateway.rs:300-347,553-565` | Origin 缺省允许、显式 loopback 白名单；票据一次性；每 20s 调 `sessions/status`，active=false 关闭 4401；依赖错误 1013；租约/心跳/空闲见 `config.rs:217-283`。 |
| 业务错误转发 | `gateway.rs:435-467,469-502,513-524` | `message.send`/`message.read` 调 Collaboration 内部接口；返回的 `error.code/retryable` 原样写入 `error` 帧并保持连接；协议/版本/非法帧关闭 1008。 |
| 节点投递校验 | `gateway.rs:597-651` | 校验 `node_id`、事件类型仅 `message.created`/`message.updated`、frame 的 `version` 必须等于 `PROTOCOL_VERSION`、`event_id` 匹配；不匹配静默忽略（无日志/指标）。 |
| `/v1/sync` 透传 | `gateway.rs:253-286`；`internal.rs:362-393` | BFF 只把 `since`/`limit` 传给 Collaboration；响应是 `serde_json::Value`，新顶层字段会保留；`reset_required` 仅当 `reset_scope=="sync"` 映射为 409，否则落到 503。 |
| 2 MiB/响应与请求边界 | `internal.rs:7-8,224-239` | `MAX_COLLAB_RESPONSE_BYTES=2MiB`；先查 `content_length`，再整体 `bytes()` 后检查（chunked 大响应存在读完后才拒绝的内存风险）。 |
| Router 消费拓扑 | `router.rs:28-32,81-109,127-133` | Stream `SYNCWAVE_COLLABORATION_EVENTS`，consumer `realtime-router`，DLQ `events.realtime.dlq`；只认 4 个 `event_type`，`schema_version` 必须 2；未知类型/主体不匹配/解析失败为 Poison。 |
| Router 路由/快照 | `router.rs:144-236,238-300` | 快照缓存 5s + `acl_version >= required_acl`；`room.created`/`room.member.changed` 用 `aggregate_version.max(1)` 拉快照；`message.created` 校验 `room_id/room_seq/room_acl_version`；`message.updated` 禁止 `content`；按 `join_seq < room_seq` 过滤成员；lease 目标发布到节点。 |
| Router 失败/DLQ | `router.rs:302-447` | 毒消息/重试耗尽先 durable 发布 DLQ 再 ACK；DLQ 失败 NAK；`MAX_ROUTE_ATTEMPTS=5`；NAK 1s；不把 ACK 当客户端送达。 |
| Router 成员结构 | `internal.rs:179-190` | 只反序列化 `room_id/acl_version/members[user_id,join_seq]`（结构里带 `role`/`muted_until` 但 Router 不使用）；空 `members` 可用。 |
| 成员快照 SQL | `services/collaboration/src/service.rs:1709-1738` | 目前只读 `rooms.acl_version` 与 active `room_members`；**未读 `rooms.status`**；解散时由解散事务关闭全部 active 成员行，Router 拿到空成员的保证还依赖这一事务 + 新的状态检查。 |
| 消息内容校验现状 | `services/collaboration/src/service.rs:1256-1261` | 只接受 `text/plain`；`invalid_content_type` 已是稳定错误（`service.rs`/`http.rs:220`）。 |
| 消息事件 payload | `services/collaboration/src/service.rs:1339-1360,1647-1664` | `message.created` 当前 aggregate_type=`room`、aggregate_id=room_id、aggregate_version=room_seq；`message.updated` aggregate_type=`message`、aggregate_id=message_id、aggregate_version=message.version；`message.created` 含 `content_type/content`，`message.updated` 不含 `content`。 |
| 成员事件现状 | `services/collaboration/src/service.rs:1212-1247` | `room.member.changed` 当前 payload 含 `user_id/operation/membership_epoch/acl_version/join_seq/role/muted_until`；Router 只读 `room_id` 与 `aggregate_version`。 |
| 群/房间摘要 | `service.rs:103-149` | `RoomSummary` 当前字段；`RoomDetail` 仅多 `member_count`；`membership` 当前无 pin/preferences。 |
| Outbox subject/schema | `services/collaboration/src/outbox.rs:201-213,374-384,385-394` | `subject_for` 只映射 4 个 collaboration subject；`supported_schema_version` 仅 2；未知类型 mark_failed；envelope 字段 `event_id/event_type/schema_version/aggregate_id/aggregate_version/occurred_at/trace_id/data`；`Nats-Msg-Id=event_id`。 |
| sync token | `services/collaboration/src/sync.rs:13-14,106-137,280-285,323-452` | 当前 `TOKEN_VERSION=2`/prefix `v2`；版本前缀不匹配返回 `UnsupportedVersion`；sync→`ResetRequiredSync`；房间 token 由同一 codec 校验并在 `service.rs:1487-1493` 映射 `ResetRequiredRoom`；当前响应只有 `token/control/rooms`。 |
| NATS 拓扑/ACL | `crates/platform/examples/nats_p1_setup.rs:42-51,70-90`；`deploy/compose/nats.conf:2-15` | Collaboration stream subjects `events.collaboration.>`；DLQ `events.realtime.dlq`；Router consumer filter `events.collaboration.>`，`DeliverPolicy::New`；`outbox` 用户只能 publish `events.collaboration.>` + stream info；`realtime` 用户 publish `delivery.node.>`/`events.realtime.dlq` + collaboration consumer API，subscribe `delivery.node.>`/`_INBOX.>`；账号 256 MB file store、单消息 1 MiB、stream max_message 256 KiB。 |
| Web 协议现状 | `syncwave-web/src/shared/realtime/protocol.ts:4,17,148-165` | `PROTOCOL_VERSION=2`；`message.created` 只接受 `content_type==='text/plain'`；未知帧解析返回 null。 |
| Web 帧消费现状 | `syncwave-web/src/features/chat/session-runtime.ts:578-598,413-443` | `parseServerFrame` 返回 null 时静默 `return`；sync 只处理 token/control/rooms；`reset_required` 仅在 `resetScope==='sync'` 时重置同步进度；房间 `after_change` 对 `reset_required(room)` 会丢弃并重载房间。 |
| Web 同步校验 | `syncwave-web/src/shared/api/chat-validation.ts:126-135` | `isSyncResponse` 目前只要求 `token/control/rooms`；新顶层页段会被忽略；`isMessageView` 只要求 `content_type` 是 string。 |
| Electron Main 边界 | `syncwave-web/electron/chat-policy.mjs:4-5,14-15,17-35,162`；`electron/main.ts:293-299,363-401` | 聊天 JSON 请求 64 KiB、响应 2 MiB、15 s、query 值最大 4096；WS 由 Main 建立并由 renderer 只拿原始帧；Main 在 socket `open` 即报告 connected；没有 WS 子协议。 |
| 现有预算/夹具 | `tests/fixture/realtime_budget.mjs:13-15` 等；`syncwave-web/tests/protocol.test.mjs:4` | S4 真实预算每档 100 次且帧固定 version 2；真实 WS 夹具未带子协议；Web 协议测试固定 version 2。 |

### 1.3 当前与目标的差距（实现注意事项）

- 当前 v2 客户端即使服务端升到 v3，仍能连上并通过 `connection.ready` 前的旧逻辑被 Main 视为 connected；它随后静默丢弃 v3 帧。**不能用"只改版本号"作为拒绝旧客户端的手段**。
- 当前成员快照不读 `rooms.status`；解散后必须由新的快照契约返回空成员，而不是 404/500。
- 当前 Router 在某次刷新失败后会继续保留上一个房间快照（5s TTL）；角色/禁言不写 Outbox 后，解散事件刷新失败时旧快照可能被后续较低 `room_acl_version` 的消息复用（见 §3.4 的边界与加固）。
- 当前 `/v1/sync` 响应与 Web validator 只覆盖两个页段；v3 新段是加性字段，但 Web 必须升级才能消费；旧客户端忽略新段在 HTTP 侧不会被强制拦截（见 §4 与 §10 的 lead 决策）。
- 当前文件引用事件、Files stream/consumer/DLQ、outbox file subject 均不存在；协议 v3 和内容类型也未实现。

---

## 2. Gateway / WebSocket 协议 v3 设计

### 2.1 激活时点与版本空间

| 版本 | 何时启用 | 范围 | 旧值行为 |
| --- | --- | --- | --- |
| WS protocol **3** | **Wave 3**（Files 就绪，启用 `image`/`file`/`sticker` 的同一发布窗口） | 所有 C→S/S→C 帧的 `version`；Router 的 `protocol::message_event`；Gateway 的节点投递校验；Web/Electron 解析器 | 旧 v2 客户端在升级前由协议 gate 拒绝；旧 v2 Router/Gateway 混用由对端版本校验 fail-closed |
| sync/room token **3** | Wave 1（联系人/群页段） | Collaboration codec；`/v1/sync`、`after_change`；Realtime BFF 透传 | v2 token → `reset_required`（sync 经 BFF；room 由 Collaboration 直接返回） |
| sync/room token **4** | Wave 4（收藏页段） | 同上 + `sticker_favorites` | v3 token → `reset_required` |
| Outbox `schema_version` **2** | 不变（文件引用事件也使用 2） | Collaboration Outbox Worker、Router、Files consumer | 非 2 事件在 Router 为 Poison、在 Worker 为 failed；不得单边升级 |
| WS ticket 格式 `wst2` | 默认不变 | Identity 一次性票据、Gateway 格式校验 | 不是协议版本 gate；是否改 `wst3` 见 §10 |

**Wave 1 不升 WS 协议。** 联系人/群/置顶只是 sync/HTTP 的加性字段与 token 版本变化；WS 帧形状不变，旧 v2 客户端在此阶段仍能与文本消息互通，避免提前制造一次无必要的全量 WS 断连。内容类型（以及会改变可观察消息语义的扩展）才触发 WS 协议升级。

### 2.2 帧与字段矩阵（v3）

| 方向 | 帧 | v3 变化 | 不变/约束 |
| --- | --- | --- | --- |
| C→S | `message.send` | `version:3`；`content_type` 可为 `text/plain`/`image`/`file`/`sticker`；`content` 为对应字符串 | 帧字段仍为 `request_id/room_id/client_msg_id/content_type/content`；Gateway 不解析/不改写 `content`，保持 `request_hash` 与 `client_msg_id` 幂等身份；`request_id`/`client_msg_id` 仍 1–64 安全标识；未知字段仍拒绝（1008）。 |
| C→S | `message.read` | `version:3` | 形状不变；`last_read_seq` 语义由 Collaboration 判定。 |
| C→S | `ping` | `version:3` | `request_id` 可选，形状不变。 |
| S→C | `connection.ready` | `version:3` | 字段不变；**v3 客户端把 version=3 的 ready 作为握手完成信号**（见 §2.3）。 |
| S→C | `message.persisted` | `version:3` | 字段不变；不新增 content_type；ACK 是持久化确认，不等于已路由/已送达。 |
| S→C | `message.created` | `version:3`；`data.content_type` 可为本阶段新值；`data.content` 原样来自 Outbox 事件 | 帧字段 `event_id/data` 不变；Router 原样转发 `data`，不解析内容、不查 Files；消息内容仍 ≤8192 字节。 |
| S→C | `message.updated` | `version:3` | 仍只用于撤回/消息更新，**不得含 `content`**（Router 在 `router.rs:213-233` 拒绝带 content 的更新事件）；新文件消息撤回也走该帧，Files 引用释放走独立 stream，不入帧。 |
| S→C | `read.updated` | `version:3` | 形状不变。 |
| S→C | `pong` / `error` | `version:3` | 字段不变；业务错误码由 Collaboration 透传，`retryable` 保持其语义。 |
| 不新增 | `sync.required`、联系人/群/置顶/文件通知帧 | 无 | 新业务状态仍经 `/sync` 完整枚举/下轮轮次、操作响应或重连收敛；不伪造实时帧。 |

**新内容类型的规范形态（服务端写入契约，由 Collaboration 实现；Realtime 只透传）：**

- `text/plain`：保持原样。
- `image`/`file`/`sticker`：`content` 必须恰为紧凑 JSON 对象 `{"file_id":"<十进制雪花 ID>"}`，只有一个键、无重复键/空白/额外字段；每条消息恰一个文件；`content_type` 为消息显示语义，不是 MIME；文件名/大小/MIME/宽高/缩略图/URL/对象 key 一律不得出现在消息、事件、WS、sync、pending 中，归 Files。
- 请求指纹继续为 `SHA-256(content_type + 0x00 + content)`；重试必须发送完全相同的字节；同 `client_msg_id` 不同文件/语义为冲突。Gateway 不重新序列化/不规范化 content。
- 撤回清空 content 时保留 `content_type`；客户端先判断 `recalled_at` 再解析内容；`message.updated` 仍不带 content。
- **Realtime 不定义也不缓存上述内容白名单。** Gateway/Router 视 `content_type` 与 `content` 为不透明字符串；内容的严格校验、`invalid_content_type`/`invalid_content` 的稳定错误、Files reserve 及引用确认/释放都由 Collaboration/Files 负责。Realtime 只在以下位置负责版本/传输：WS 握手 gate、帧结构/版本校验、节点投递帧版本校验、错误透传、同步 JSON 透传。

### 2.3 版本协商与旧客户端拒绝（本设计的核心安全点）

#### 2.3.1 建议方案 A（默认）：升级前子协议协商

1. 新客户端/Electron Main 使用 `WebSocket(url, ['syncwave.ws.v3'])`（具体常量名待 lead 冻结；不得使用带大小写/空白变体的宽松匹配）。
2. Gateway 在升级前按固定顺序检查：
   - Origin：无 Origin（native/Electron Main）或已配置 loopback 白名单；否则 403（现状不变）。
   - `Sec-WebSocket-Protocol`：必须恰好提供 `syncwave.ws.v3`；缺失或错误 → HTTP **400 `unsupported_protocol`**（候选错误码；写进错误 envelope）。**在此步失败前不解析/不消费票据、不调用 Identity、不写 Redis 租约**，避免把一次性票据浪费在旧客户端上。
   - 查询参数/ticket 格式 `wst2.` 等现有校验（400/401）。
   - Identity `ws-tickets/verify`（401/503）。
   - Redis `establish`（503）。
3. 升级 101 响应必须回显 `Sec-WebSocket-Protocol: syncwave.ws.v3`；之后发送 version=3 的 `connection.ready`。
4. 帧内仍要求 `version==3`；不匹配、未知类型、未知字段、非法 JSON、binary 等按 1008 关闭（沿用现有语义，作为 gate 后的纵深防御）。
5. 新客户端检查 101 选中的子协议与 `connection.ready.version==3`；任一不满足必须将连接视为协议不兼容、不进入 ready 状态、不发送帧，并向上暴露固定的版本错误；必要时回退到 `/sync` 恢复当前已持久化状态（但不能把协议错误当正常连接）。

**效果：** 旧 v2 客户端没有 `Sec-WebSocket-Protocol`，在 HTTP 升级前收到 400；它永远不会看到 v3 帧，因此不存在"连上后静默丢弃"；新客户端连接旧 Gateway（未回显子协议）时会明确发现而不是把 v2 帧当成可用数据。旧客户端会反复重试/重新申请票据，这是破坏性升级的已知代价，需要监控票据签发量和连接失败量；不得因此放宽 gate。

#### 2.3.2 为什么不只依赖帧内 version 与 connection.ready

- 旧客户端 `parseServerFrame` 对 `version !== 2` 直接返回 null，但它的连接状态由 socket `open` 决定（Main 在 `open` 时报告 connected）；所以服务端即使发送 v3 `connection.ready`/`message.created`，旧客户端也会静默丢弃并保持"在线"，只能在下次 30s 校准的 `/sync` 中恢复，违反"不能静默丢帧"的目标。
- 帧内版本检查只在客户端主动发送帧时触发关闭；一个只读/等待事件的旧客户端可能很久不发送帧，期间持续丢帧。
- 因此必须有一个**在发送任何服务端帧之前**的协商检查；仅改变 `PROTOCOL_VERSION` 常量不够。

#### 2.3.3 混合版本与部署顺序

- Gateway 与 Router 同属 Realtime 服务且共用 `protocol::PROTOCOL_VERSION`；Wave 3 需要两者一起更新，否则新客户端的新 Gateway 可能收到旧 Router 的 v2 帧（Gateway 现有 `node_delivery_matches` 以 version 判定会丢弃），或旧 Gateway 丢弃新 Router 的 v3 帧。建议把 Router+全部 Gateway 作为同一发版单元整体重启；在混合窗口内节点投递按版本 fail-closed，不向客户端发送错版本帧，客户端只能靠 `/sync` 恢复。该窗口必须记录并纳入部署/回滚手册，不作为长期运行模式。
- 建议为 Gateway 的节点投递版本不匹配增加低基数日志/指标（当前 `gateway.rs:597-611` 是静默忽略）；错误原因只用固定码，不记录载荷/内容。这不是新协议能力，只是把静默降级变成可观察故障。
- `connection.ready` 不新增协议字段；所有现有 S→C 帧统一走 `PROTOCOL_VERSION` 常量。Router 发帧的 `message_event` 在 `protocol.rs:148-155`，同样用该常量。

#### 2.3.4 候选替代（供 lead 裁决，详见 §10）

- **B. 首帧 `connection.hello{version:3}`**：升级后先等待 hello，再发 ready；缺失/版本错在超时或收到错误帧后关闭 4400/1008。它给新客户端更结构化的失败原因，但旧客户端会先建立连接并占资源，且增加连接状态机。
- **C. 升级前查询参数 `?protocol=3`**：最简单，但把版本写入 URL/访问日志；与现有 ticket 机制同处 query，仍可与票并存；不如子协议标准。
- **D. 仅靠 `connection.ready`/帧版本**：**拒绝**，理由见 §2.3.2。

#### 2.3.5 票据前缀

默认保持 `wst2.` 不变，因为票据是身份一次性凭证格式，不是 WS 协议版本；将其升级到 `wst3` 需要 Identity、Gateway、旧 Gateway 与 Main 同步改造，且旧客户端仍会在 gate 被拒，不能替代 gate。是否随 Wave 3 一起升级为 `wst3` 由 lead 决定（§10）；若升级，必须同时保证旧 Gateway 不会接受/发行错配票据，并做重放/过期/跨版本负向测试。

### 2.4 错误与关闭码矩阵

**升级前 HTTP（错误体沿用 `{error:{code,message,request_id}}` 与 `x-request-id`）：**

| 状态 | 条件 | 新/变更 | 说明 |
| --- | --- | --- | --- |
| 400 | 查询参数非法 | 不变 | 现有 `invalid_request`。 |
| **400** | 缺失/不匹配/非法子协议 | **新增** `unsupported_protocol`（候选） | 必须在票据消费/租约前；旧 v2 客户端在此被拒。 |
| 401 | 缺票据、格式错、已消费/过期、会话撤销 | 不变 | `gateway.rs:316-330`。 |
| 403 | Origin 不在允许范围 | 不变 | `gateway.rs:300-312`。 |
| 503 | Identity 不可用或 Redis 租约失败 | 不变 | 不放开连接。 |

**WS 升级后关闭码（沿用 S4 冻结集合，本设计不新增）：**

| 关闭码 | 本设计触发 | 说明 |
| --- | --- | --- |
| 1000 | 客户端正常关闭/服务端正常结束 | 不变。 |
| 1001 | Gateway 进程关闭/重启；客户端需重新握手；v3 客户端按退避重连，v2 客户端在新 Gateway 的协议 gate 被拒 | 不变。 |
| 1008 | 帧 version≠3、未知/非法帧类型、未知字段、非法 JSON、binary、非法 `request_id`/`client_msg_id`/ID 格式 | 继承现有；v3 gate 后仍需逐帧校验。 |
| 1009 | 帧超过输入上限（默认 64 KiB）或 Main 收到 >64 KiB 服务端帧 | 不变；新内容类型不能突破该预算。 |
| 1011 | 未分类内部失败 | 不变；不泄露内部细节。 |
| 1013 | 队列/写超时/背压、租约续期失败、会话状态检查依赖失败 | 不变；可重试重连。 |
| 4401 | Identity 会话撤销/失效 | 不变；≤20s 检查窗口。 |
| 4408 | 空闲超时 | 不变。 |

**业务错误 vs 协议错误：**

- 业务/内容/权限/文件错误（例如 `invalid_content_type`、`invalid_content`、`message_conflict`、`muted`、`not_room_member`、Files reserve 映射码、依赖不可用）必须发 version=3 的 `error` 帧（带 `request_id`、`retryable` 按 Collaboration 语义），**连接保持**；客户端不得把未知 content_type 当作已发送/已持久化。
- 协议/帧结构性错误才按 1008 关闭；不得把业务错误升级为断连，也不得把未知 content_type 静默丢帧。
- 新内容类型不得新增 WS 关闭码；错误码清单以 Collaboration/File 契约为准，Gateway 透传，不自行造码。

### 2.5 内容类型的 fail-safe 与客户端契约

1. **服务端写入端（Collaboration，owner）**：对每个新 `message.send` 校验 `content_type` 白名单与规范 JSON、一个 `file_id`、大小上限；未知类型→`invalid_content_type`，结构/元数据/超长→`invalid_content`（候选）；不分配 `room_seq`、不写消息/事件/Outbox；原键幂等与撤回语义不变。Gateway 不改写内容，指纹不变。
2. **Gateway**：不解析 content；不把未知 content_type 当协议错误；不缓存/不降级为文本；业务错误原样透传；新 Files reserve 失败映射的 code 也原样透传（不把错误变成成功或关闭连接）。
3. **Router**：不解析 content；收到 `message.created` 后原样转发 data；不因新 content_type 做任何过滤（新类型属于同 v3 协议）；不读取 Files 元数据。若事件帧缺少必需字段/结构损坏，仍按现有 1008/DLQ 语义（Router Poison）。
4. **Web/Electron 客户端（owner）**：
   - 协议版本固定为 3，只接受 version=3 帧；必须校验 `connection.ready.version==3` 后才算连接可用（见 §2.3）；Main 需发送子协议并在 socket.protocol 不匹配时失败。
   - `parseServerFrame` 必须区分"版本不支持/未知帧/未知 content_type/非法内容"与正常解析；未知 content_type 或非法 file content **必须显示可见失败或触发协议不兼容恢复，不能静默丢弃帧**。解析出的内容类型只有 `text/plain`/`image`/`file`/`sticker`；新类型/结构变更必须伴随协议版本升级，不得在 v3 内偷偷增加。
   - 历史、`after_change`、`/sync` 的 `MessageView`/`last_message` validator 必须同样接受并校验四种类型；畸形/未知类型返回可见错误/占位，不把原始 JSON 文本当普通文本渲染；撤回先于内容解析。
   - `pending` 必须持久化 `contentType`/`content` 原样重试；旧 pending 视为 `text/plain`；不在 pending 里存文件元数据/字节；上传失败或文件不可用不应发送半条消息。
   - 旧 v2 客户端不提供兼容保证（Wave 3 起被 gate 拒绝）；不允许服务端为旧客户端保留"只接受文本"的半套实现。
5. **跨 owner 契约测试**：建议维护一份共享的 valid/invalid 内容样例（规范 JSON、额外字段、多文件、大小边界、Unicode、畸形 JSON、未知类型），由 Collaboration 写入校验测试与 Web 解析测试共用同一清单/期望；Realtime 仅测透传不改写。样例可放测试夹具/文档，不引入运行时共享业务 crate。

### 2.6 大小、队列、Origin、会话撤销、租约

| 项目 | 当前冻结值（证据） | v3 处理 | 说明 |
| --- | --- | --- | --- |
| 输入帧上限 | 65,536 字节（`config.rs:260-267`；`gateway.rs:431-433`） | 不变 | 新内容类型 content 上限 8192 字节，远低于上限；超限仍 1009（Main 也限制 64 KiB）。 |
| 出站队列 | 256 帧 / 1,048,576 字节（`config.rs:268-283`） | 不变 | 新文件内容信封很小，不会放大帧；广播到多连接仍按每连接字节计数；队满/写超时 1013。 |
| 心跳/租约/空闲/写超时 | 租约 60s、心跳/会话检查 20s、空闲 90s、写 5s（`config.rs:217-259`） | 不变 | 协议 gate 在升级前，不改变租约 payload/键；Redis 键不变（`lease.rs:28-38`）。 |
| Origin | 无 Origin 或显式 loopback 白名单（`config.rs:89-100,284-298`） | 不变 | 新增子协议检查在 Origin 之后；不要扩大白名单。 |
| 会话撤销 | 握手票据一次性验证 + 每 20s `sessions/status`；active=false 4401；依赖失败 1013（`gateway.rs:553-565`） | 不变 | v3 不新增每帧 Identity 调用；不宣称零窗口。 |
| 票据格式 | `wst2.` + 64 hex（`gateway.rs:288-292`） | 默认不变 | 票据格式不是协议 gate；候选升级 `wst3` 见 §10。 |
| 令牌/租约 IP | Realtime 仍无 PG；Redis 仅 `syncwave:realtime:*`（`config.rs`/`lease.rs`） | 不变 | 不在 Redis 存协议版本、业务内容或文件信息。 |

### 2.7 协议模块结构（避免业务规则泄漏）

- **Rust**：保留 `services/realtime/src/protocol.rs` 作为唯一的纯传输/版本模块（`PROTOCOL_VERSION`、`WS_SUBPROTOCOL`/协商判定、客户端帧解析、服务端帧构造函数、协议错误类型）。不新增业务 DTO 层、内容类型枚举或共享业务 crate；Gateway/Router 只依赖协议模块，不导入 Collaboration 的内容/群规则。`gateway.rs` 只负责连接适配，`router.rs` 只负责事件路由。
- **Web**：`syncwave-web/src/shared/realtime/protocol.ts` 是唯一的 v3 帧解析器；消息内容形状解析器（`text/plain` 原样、文件类只取 `file_id`）应作为同一共享模块/相邻纯模块复用给 protocol、history、sync validator、pending、渲染，避免多处各自硬编码 `'text/plain'`（现状见 `protocol.ts:148-165`、`chat.ts:139-146`、`pending.ts:14,60`）。具体文件名由 Web owner 定，本设计只冻结"单一解析来源 + fail-safe"。
- **BFF**：不引入同步页段 DTO/校验；保持 `serde_json::Value`/字节透传（可选优化）；不引入 token 解析。
- **Router**：不新增事件类型枚举；`expected_subject` 仍为 4 项；不 import 文件/内容语义。

### 2.8 受影响代码/测试（实现阶段）

- `services/realtime/src/protocol.rs`：v3 常量、子协议常量/协商辅助、帧版本、单元测试（v2 拒绝/非法帧/新帧版本）。
- `services/realtime/src/gateway.rs`：升级前协议检查顺序、101 子协议响应、`node_delivery_matches` 版本与日志/指标、旧 v2 gate；不动业务规则/内容解析。
- `services/realtime/src/error.rs`：新 `unsupported_protocol` 候选错误（若 lead 采纳）。
- `services/realtime/src/router.rs`：通过协议常量发 v3 帧；节点投递接收端由 Gateway 校验；不增加事件类型。
- 全部真实 WS 夹具改为 v3 + 子协议：`tests/fixture/realtime_budget.mjs`、`realtime_smoke/security/membership/limits/core_loss/redis_outage/dependencies/ticket_expiry/lease_probe`、`s4_*` 故障脚本；`syncwave-web/tests/chat-realtime-proxy.mjs` 需要转发 `Sec-WebSocket-Protocol` 请求/响应并升级上游；Web `protocol.test.mjs`、`connection.test.mjs`、`electron`/`chat-*.e2e.mjs` 的旧版本断言。
- 现有 pre-upgrade 401/403/503 安全用例在 Wave 3 必须携带合法子协议，否则会先命中新的协议 gate（400）；同时新增"无子协议→400、错误子协议→400、正确子协议+坏票据→401、正确子协议+Origin 拒绝→403、正确子协议+依赖故障→503"的分层断言。旧 v1/v2 帧 close 1008 的用例保持并更新帧版本组合。
- `syncwave-web/src/shared/realtime/protocol.ts`、`session-runtime.ts`、`chat-validation.ts`、`shared/api/chat.ts`、`model/pending.ts`、`electron/main.ts`、`electron/chat-policy.mjs`：客户端 v3 解析、握手确认、内容形状、子协议与限制；不替 Realtime 写业务校验（Web owner）。

---

## 3. Router 设计

### 3.1 角色与拓扑不变

- 继续由单 Router（P1）使用 durable pull consumer `realtime-router` 消费 `SYNCWAVE_COLLABORATION_EVENTS`（filter `events.collaboration.>`，`DeliverPolicy::New`，显式 ACK、`ack_wait=30s`、`max_deliver=10`）；启动时校验 stream/consumer 存在，不隐式创建（`router.rs:127-133`、`nats_p1_setup.rs:70-90`）。
- 继续只接受 `schema_version=2`，只识别 4 个 `event_type`；事件 subject 必须与类型映射一致（`router.rs:81-109`）；未知/损坏→Poison；可重试依赖失败→NAK；最多 5 次路由尝试后 DLQ；DLQ 发布失败不 ACK（`router.rs:382-447`）。
- 继续只从 Collaboration `membership-snapshot` 获取成员，使用 Redis 租约按节点发布 Core NATS `delivery.node.<node_id>`；不直接写客户端、不调用 Files、不写业务库。
- Wave 3 唯一协议变化是发出帧的 `version=3`（由 `protocol::message_event` 使用 `PROTOCOL_VERSION`），以及其接收端 Gateway 对 v3 的校验；事件 envelope 不变。

### 3.2 事件契约与字段边界

| `event_type` | subject | Envelope（当前/冻结） | Router 必须校验/使用 | Router 不读取/不负责 |
| --- | --- | --- | --- | --- |
| `room.created` | `events.collaboration.room.created` | aggregate_type `room`；aggregate_id=room_id；aggregate_version=1 | `data.room_id == aggregate_id`；拉取成员快照（required acl≥1） | 不发送客户端帧；不解析成员列表字段（`data.members` 仅作信息，成员以快照为准） |
| `room.member.changed` | `events.collaboration.room.member.changed` | aggregate_type `room`；aggregate_id=room_id；aggregate_version=acl_version | `data.room_id == aggregate_id`；用 `aggregate_version.max(1)` 拉/刷新成员快照；**仅成员集合变化触发** | 不读 `user_id/operation/membership_epoch/join_seq/role/muted_until`；解散不按逐成员事件处理 |
| `message.created` | `events.collaboration.message.created` | 当前 aggregate_type `room`；aggregate_id=room_id；aggregate_version=room_seq | `data.room_id==aggregate_id`；`room_seq>0`；`room_acl_version>0`；按 `room_acl_version` 取得成员快照；投递给 active 且 `join_seq < room_seq` 的用户连接；**完整原样转发 data**（含 `content_type/content`）；发 v3 帧 | 不解析 `content_type/content`；不查 Files；不判断文件；不因新类型过滤 |
| `message.updated` | `events.collaboration.message.updated` | aggregate_type `message`；aggregate_id=message_id；aggregate_version=message.version | `message_id==aggregate_id`；`message_version==aggregate_version`；`room_seq>0`、`room_acl_version>0`；**data 中不得有 `content`**；按 `room_acl_version` 取快照；投递 active 且 `join_seq < room_seq` 的用户；发 v3 帧 | 不解析内容（且本事件不含内容）；不因文件撤回而额外调用 Files |
| 其他 `file.*` | **不得**出现在 `events.collaboration.>` | 见 §5 | Router 不应见到；若误入则 Poison/DLQ（`unsupported_event_type`/`event_subject_mismatch`） | 不加入 `expected_subject`；不订阅 Files stream；不写 Router DLQ 之外的逻辑 |

补充：

- **Outbox envelope 字段**（由 Collaboration Outbox Worker 生成，Realtime 只消费）：`event_id`（Snowflake）、`event_type`、`schema_version=2`、`aggregate_id`、`aggregate_version`、`occurred_at`、`trace_id`、`data`；NATS header `Nats-Msg-Id=<event_id>`。Router 的 `Envelope` 结构在 `router.rs:34-42`，当前不 `deny_unknown_fields`；不得依赖信封新字段，新增字段若需 Router 使用必须先冻结 schema/契约。
- **`message.updated` 的 no-content 规则**必须保留；文件撤回只产生既有 `message.updated`（清空后）和独立 Files stream 的 `file.reference.released`，不得为了 Files 把 content/file_ids 塞进路由事件。
- 文件类消息的 `message.created` data 与文本消息结构相同，只是 `content_type`/`content` 取新值/规范 JSON；Router 不改变其 `room_id/room_seq/room_acl_version/join_seq` 路由规则。这是"新消息内容类型对 Router 透明"的基础。
- **不得改变既有的 envelope 聚合约定**：当前 `message.created` 的 `aggregate_type=room`、`aggregate_id=room_id`、`aggregate_version=room_seq`，Router 校验 `data.room_id==aggregate_id`；`message.updated` 的 `aggregate_type=message`、`aggregate_id=message_id`、`aggregate_version=message.version`。Wave 3 的 `file.reference.confirmed` 会使用 `aggregate_type=message`，但这不能反过来改变 `message.created` 的 aggregate 语义，否则 Router 会以 `aggregate_room_mismatch` Poison。
- **`user_control_events` 从不进入 NATS/Outbox**；解散逐成员 `room.removed` 只是 `/sync` 控制流，Router 只收到一条 room-level `room.member.changed` + 可能的 Files scope event（另流）。不要把这些控制事件误当作 Router 事件或新增 Outbox 类型。

### 3.3 成员集合变化、ACL 版本与"不写 Outbox"的正确性

**Lead 冻结的写入策略：** 群 `room.member.changed` 只对成员集合变化写（邀请/移除/退出/解散）；角色/禁言/转让/全员禁言/资料/置顶不写；解散一条 room-level changed + 逐成员控制事件（`user_control_events`，同步用）；`room.created` 仍为创建初始化一条。

| 操作 | 成员集合变化？ | `room_member.changed` Outbox | `acl_version` | Router 需要做什么 |
| --- | --- | --- | --- | --- |
| 创建 direct/group | 初始化成员 | 否（已有 `room.created` 含初始成员） | 初始化（1） | 用 `room.created` 拉快照 |
| 邀请/加入 | 是（active 集合增加） | 一条 room-level | +1 | 刷新快照；新成员 `join_seq` 过滤旧消息 |
| 移除/退出 | 是（active 集合减少） | 一条 room-level | +1 | 刷新快照；被移除者不再被投递；重入新 epoch/join_seq |
| 解散 | 是（全部 active 关闭） | 一条 room-level（operation=`disbanded`，候选） | +1 | 刷新快照；Collaboration 返回空成员；不再投递 |
| 角色任免 | 否 | **不写** | +1 | 无路由影响；后续消息事件携带新 `room_acl_version` 时按需刷新快照 |
| 个人禁言/解禁 | 否 | **不写** | 实际值变化时 +1 | 无路由影响；接收消息仍可投递；发送限制由 Collaboration 校验 |
| 全员禁言 | 否 | **不写** | 实际值变化时 +1 | 无路由影响；发送限制由 Collaboration 校验 |
| owner 转让 | 否 | **不写** | +1 | 无路由影响；事务内 owner 唯一性由 Collaboration 保证 |
| 群资料（名/公告/未来头像） | 否 | **不写**（头像文件引用事件另流） | 不变（`profile_version`） | 无路由影响；Router 不读 `name/announcement/profile_version` |
| 置顶/偏好 | 否 | **不写** | 不变（`preferences_version`） | 无路由影响；Router 不读 pin |
| 消息发送/撤回 | 否 | 既有 `message.created/updated` | 不变（`last_seq`/`last_change_seq` 等按消息语义） | 按规则路由；`message.updated` 无 content |

**为什么不会因此产生路由错误：**

- Router 的唯一投递判定依赖：房间当前 active 成员集合、每个成员的 `join_seq`、以及事件要求的 `room_acl_version`。`role`/`muted_until`/`mute_all`/owner 身份/群资料/pin 都不改变"谁可以接收消息"；发送权限由 Collaboration 在发送事务内用当前 DB 校验（被禁言/被降级者写操作被拒），不依赖 Router。
- 角色/禁言/转让/全员禁言递增 `acl_version` 但不写 Outbox：**它们之后的下一条消息事件会携带更高 `room_acl_version`**，Router 的 `membership()` 发现缓存 `acl_version < required_acl` 时回源刷新；即使刷新失败，Router 按 fail-closed 不按旧成员发布（见 §3.4）。如果没有任何消息事件，Router 不需要做路由决策，因此无需刷新。
- 资料/置顶不递增 `acl_version`，也不产生路由决策；它们的变化通过 `/sync` 房间摘要/操作响应/群详情在客户端收敛，不伪造系统消息/实时帧。
- 成员集合变化（邀请/移除/退出/解散）始终写一条 room-level `room.member.changed`；Router 只做一次快照刷新，不需要最多 500 条逐成员事件。逐成员 `room.removed` 只进入 `user_control_events` 供 `/sync`，不会到 NATS。
- 若 invite/remove 与发送并发，房间锁保证提交顺序；Router 的事件 ACL 版本与 `join_seq` 过滤继续生效（不承诺零窗口，沿用 P1/S4 约束；见 `p1-realtime-delivery/design.md` "风险与权衡"）。旧 epoch/重入者按快照的 `join_seq` 过滤旧消息。

### 3.4 解散：空快照、fail-closed 与缓存加固

**Collaboration 侧必须先满足的新契约（不是 Realtime 可以"猜"的）：**

- `GET /internal/v1/rooms/{room_id}/membership-snapshot` 必须读取 `rooms.status` 与 `acl_version`，在**同一快照**中返回：`room_id`、当前 `acl_version`、`members`（仅 `left_at IS NULL` 且房间 active）；若房间 `status != 'active'`（disbanded），`members=[]`，仍返回 200 与当前 `acl_version`。直到现实现 `service.rs:1711-1738` 只读 acl_version 与 active members，需要修改。
- 不返回 404/500/空对象：Router 会把未知/错误视为可重试，NAK 重试到 max deliver 后写 DLQ；而解散是终态，Router 应能成功 ACK 并缓存空成员。
- direct 房间仍 active；只有 group 可能 disbanded。解散事务同时关闭全部 active 成员行并递增 `acl_version`（Collaboration 设计），所以 snapshot 的 active 成员查询本身也会为空；`status` 检查是第二道 fail-closed 保障。
- 解散写一条 room-level `room.member.changed`（`aggregate_version=acl_version`，data `room_id` 必须存在）并给每个 active 成员写 `user_control_events.room.removed`（同步控制）；只有前者进入 Outbox/NATS。`file.scope.released` 走 Files stream（§5）。

**Router 现有行为与必须的测试：**

- `membership()` 用 `acl_version >= required_acl` 校验快照（`router.rs:144-173`）。解散事件 `aggregate_version` 为新 acl；Router 取出空成员（`members=[]`），`publish_message` 的 `visible` 为空，不发布 node 消息；`membership()` 只要求 `snapshot.acl_version >= required` 和 `room_id` 相等，空列表合法。Router 不需要识别 `operation:"disbanded"`。
- `message.created`/`message.updated` 以 `room_acl_version` 拉快照；若协作端解散后没有新的消息事件，Router 不会主动投递；若解散前提交的旧消息仍进入 Router，Router 的快照版本/缓存可能处于旧或新状态（见边界）。任何快照刷新失败或版本不足都必须 fail-closed，不得使用旧成员发布。
- **建议的小改动（Realtime owner，lead 待冻结）**：处理 `room.created`/`room.member.changed` 时强制刷新——忽略/移除该房间缓存后再拉快照；`membership()` 在请求失败或快照版本不足时也移除该房间缓存，避免旧缓存在 5s TTL 内被后续事件命中。这样即使解散/移除事件的刷新暂时失败，后续携带较低/任意 `room_acl_version` 的消息也不会复用解散前的旧成员。它不改变事件类型/路由规则，只加强 fail-closed；代价是重复/重投 room 事件可能多一次快照 HTTP 请求，需测预算。若 lead 不采纳，必须保留并说明"刷新失败后 5s 内旧快照仍可用于较低 acl 版本消息"的边界，不能口头声称即时撤销。
- **不承诺零窗口**：解散事务提交前已写入 Outbox/消息流的历史消息，可能仍被 Router 在缓存 TTL 内投递；这些消息在发送时发送者有权、接收者是当时 active 成员，不是解散后新增授权。解散后 Collaboration 拒绝任何新的发送/邀请/资料/让房间恢复的请求；Router 一旦拿到解散后的空快照就不再投递。客户端通过同步控制事件/房间移除收敛。验收必须按此真实边界写，不得伪造"解散后零字节".

### 3.5 `schema_version=2`、未知事件与 DLQ/毒消息语义

- **必须保持 `schema_version=2`**（Outbox Worker `services/collaboration/src/outbox.rs:211-213,374-384`；Router `router.rs:100-102`）。新 Files 引用事件也为 2；不得单边升到 3，否则 Router 需要同步升级并重放/兼容旧事件，Files consumer 也要一起冻结。若未来确需升版，必须作为跨 Collaboration/Realtime/Files 的独立契约变更。
- **Router 的允许集不变**：`expected_subject` 仍只映射 4 类。不得为了让 Router "忽略"文件事件而把 `file.*` 加入 expected_subject；那会让 Router 误以为应消费它们，隐藏误投。文件事件必须在独立 stream 上（§5）。
- **Poison 条件**（现有）：无效 JSON/缺字段、`schema_version != 2`、未知 event_type、subject 与 event_type 不匹配、`room.created`/`room.member.changed` 的 `data.room_id != aggregate_id`、`message.created` 的非法 room/seq/acl、`message.updated` 的非法 message/version/seq/acl 或包含 `content`，以及任何 `unsupported_event_type`。Poison → 先 durable 发布 DLQ（含 reason/attempts/original）再 ACK；DLQ 发布失败 NAK（`router.rs:351-380,402-410`）。
- **可重试条件**（现有）：成员快照不可用/版本不足/404/无效响应、Redis 租约读取失败；NAK 1s；`MAX_ROUTE_ATTEMPTS=5`，到上限仍失败 → DLQ reason `route_retry_exhausted`（`router.rs:411-445`）。成员快照 404 对未知房间是失败而非"空成员"；解散房间必须按 §3.4 返回 200 空成员。
- **新内容类型不会触发 Poison**：Router 不解析 `content_type/content`；`MessageCreatedData` 只抽 room_id/room_seq/room_acl_version（serde 忽略其他字段）。只要事件结构不变，新 JSON content 不影响 Router。`message.updated` 的 no-content 检查保持。
- **新文件事件误入 collaboration stream 的预期**：Router 的 `parse_envelope` 会看到 `schema_version=2`，但 event_type 不在允许集→`unsupported_event_type`（或 subject 不匹配）→DLQ；不会被转发，但会在 Realtime DLQ 留下错误记录。因此**不能**依靠 Router 丢弃新事件作为隔离方案；必须保证它们不被发布到该 stream（§5）。
- **Outbox Worker 的失败语义**：未知 event_type → `outbox_unknown_event_type` mark_failed（不发布）；不支持的 schema → failed；新文件事件在 subject map 扩展前写入 Outbox 会被 failed（可见，不会误发到 collaboration subject）。事件行保留供审计，不删除。

### 3.6 新内容类型的转发、安全与大小

- **转发**：Router 对 `message.created` 的 `data` 原样传给 `protocol::message_event`；对 `message.updated` 同样；`content_type`/`content` 不变。Wave 3 帧版本为 3；Wave 1/2 仍是 2（Router 与 Gateway 同步版本）。
- **安全**：
  - 内容校验/文件资格/撤回/成员权限由 Collaboration 在写入和读取事实中负责；Router 不读消息正文做规则判断、不调用 Files、不把 file_id 当授权。
  - 新内容只包含一个 file_id 的紧凑 JSON，无文件名/MIME/size/URL/对象 key；Router 的日志/指标不得输出 content（现有日志只输出事件/原因码，不打印 data，保持）。
  - `message.updated` 仍拒绝 content；`file.reference.released` 不出现在 Router stream。
  - Router 对未知 event_type fail-closed（DLQ），不静默跳过；对 `message.created` 仍要求 room/seq/acl 有效；不会因新类型绕过 `join_seq` 过滤。
- **大小**：消息 content ≤8192 字节（`service.rs:1256` / Web `MAX_CONTENT_BYTES`）；`image/file/sticker` 的规范 JSON 极小（约 30–50 字节）；`message.created` data 含 content，NATS stream `max_message_size=256KiB` 不变；node payload 含 frame，Gateway 队列按字节限制（1 MiB）、Main 对服务端帧 64 KiB 限制不变。不得把 Files 元数据/缩略图/URL 塞进消息事件；若未来提高 content 上限或增加 inline 元数据，必须重新评估 stream/queue/Main 上限并走版本变更。
- **Router 不解析/不重新序列化**内容；`serde_json::Value` 序列化保持字段值（正常 JSON 语义）；不新增字段。若实现中要做 payload 大小检查，应在 Gateway/协议契约层而不是靠内容类型特判；当前不需要新增限制。

### 3.7 文件引用事件的隔离证明（摘要；详见 §5）

- 静态：`SYNCWAVE_COLLABORATION_EVENTS.subjects = ["events.collaboration.>"]`；Router consumer filter 同上；`expected_subject` 仅 4 类；新 Files stream/filter subject 不以 `events.collaboration.` 开头；`outbox` 新映射只指向 `events.files.*`。
- 动态（真实 JetStream/Outbox Worker/Files consumer，Wave 3 起）：写真实文件消息 Outbox 行→Outbox Worker 发布→检查 collaboration stream / Router consumer 的 delivered/ack pending 不增长、无 node 投递、无 Realtime DLQ 记录；Files consumer 收到并处理各一条；用 NATS API/消费信息读取 piling。
- 负向：把 `file.reference.confirmed` 手工发布到 `events.collaboration.file.reference.confirmed`（或任何 collaboration subject）→ Router Poison 写入 Realtime DLQ，且不会转发给节点；证明 Router 没有文件名/类型特判，且映射错误不会被当作正常路径。
- 权限：`realtime` NATS 用户没有 Files stream/consumer/订阅权限，尝试访问应失败；`outbox` 用户不能发布到其他非授权 subject；`files` 用户不能消费 collaboration stream。
- 生命周期：Router 启动/重启不依赖 Files stream；未 provisioning Files stream 时 Wave 1/2 的 Realtime 仍正常运行；Wave 3 启用前必须完成 provisioning，缺失时 Outbox Worker 的 file 事件发布失败记录可见，不 silently drop/不回退到 collaboration subject。

### 3.8 Router 容量/性能关注点

- **大房间 fanout**：群上限 500 active 成员（Phase 1）。当前 `LeaseStore::load_targets` 对每个 user 先 `SMEMBERS` 再逐个 connection `GET`，且顺序 await（`lease.rs:138-173`）；一条消息事件在 500 人×多设备在线时可能产生数百到上千次 Redis RTT。Router 需要在代表性数据上测每事件路由 P50/P95/P99 和 Redis 命令数；若超预算，候选优化是 Redis pipeline 批量读取（不新增键结构、不改变正确性），由 lead 在实现/性能阶段决定。这是现有结构被群规模放大的真实风险，不得用"通常是小房间"当通过依据。
- **快照刷新放大**：角色/禁言/转让/全员禁言递增 `acl_version` 虽不写 Outbox，但之后的消息事件会强制 Router 刷新快照；若群管理频繁且消息密集，会增加 `membership-snapshot` 调用。需测刷新率/响应大小/延迟；成员上限 500、快照含 role/muted_until 但 Router 只用 user_id/join_seq；如协作端可在不改变响应契约的前提下减少不需要字段（需 lead/开发评审），不预设。当前不新增缓存/投影。
- **JetStream 堆积与重试**：Router 因快照/Redis 慢会 NAK/重试，`ack_wait=30s`、`max_deliver=10`、`MAX_ROUTE_ATTEMPTS=5`；要测 lag/ack_pending/redelivery、DLQ 率、Outbox pending 年龄，避免系统性慢依赖导致大量 DLQ；不得以去掉重试/放宽 DLQ 掩盖。
- **节点与连接**：Gateway 的每连接 writer/队列、节点投递的 Core NATS 发布次数/载荷、连接数/断开数；慢客户端队满断开；跨 node 只由 Router 发布到 `delivery.node.<node_id>`，不每连接订阅 broker。
- **跨服务发送路径（Wave 3）**：文件消息发送会在 Collaboration 事务外调用 Files reserve；Gateway 的 HTTP client 超时 5s（`internal.rs:140-147`）与连接 reader 内联 await 会影响该连接其他帧/心跳的调度；必须测文件消息端到端与超时/重试语义（幂等 `client_msg_id` 防重复），不得让 Gateway 静默丢帧/伪报 ACK。非文件消息路径不增加 Files 调用。

### 3.9 Router 受影响代码/测试

- `router.rs`：协议 v3 帧（Wave 3）；建议的 room 事件强制刷新/缓存驱逐；无新事件类型/消费者/filter/schema 变化。
- `internal.rs`：`MembershipSnapshot` 结构继续容错（Router 只读 user_id/join_seq）；快照 HTTP 错误/大小/超时语义不变。
- `protocol.rs`：v3 常量（与 Gateway 共用）。
- 测试/夹具：Router 单元测试（v3 帧、4 类事件、消息新内容原样转发、`message.updated` content 拒绝、未知/新 file 事件 Poison、空成员快照、缓存加固、schema=2）；真实 NATS/JetStream/Redis/Collaboration 集成：500 成员群、解散、角色/禁言不写 Outbox、邀请/移除/退出单事件、重放/乱序/重投、DLQ/ACK、Files stream 隔离、重启恢复。

---

## 4. `/v1/sync` BFF 设计

### 4.1 接口与透传契约

现状（`gateway.rs:264-286`、`internal.rs:362-393`）：`GET /v1/sync?since=...&limit=...`，Bearer 用户 access token；Gateway 先用 Identity `POST /internal/v1/auth/sessions/verify` 验证会话，再以服务 token 调 Collaboration `GET /internal/v1/sync`，并在请求头携带 `X-Syncwave-User-Id/Device-Id/Session-Id`（来自 Identity 验证结果，不信任客户端头），query 透传 `since`/`limit`，返回 JSON。BFF 不读 PG、不解析 token、不重试下游、不缓存。

| 方面 | 契约（v3） | Realtime 责任 | 旧 v2 行为 |
| --- | --- | --- | --- |
| 请求 | `GET /v1/sync?since=<opaque>&limit=1..100`；不新增 query 参数 | 保持现状；query 白名单拒绝未知字段 | 同 URL；旧客户端已有 token 可能为 v2 |
| 响应 v3 | `token`（opaque，v3）+ `control` + `rooms` + **`contacts` + `friend_requests` + `blocks`**（由 Collaboration 定义字段/完整枚举/`has_more`） | 原样透传；校验上限 2 MiB；不解析/裁剪 | v2 token 返回 `409 reset_required`, `reset_scope=sync`；客户端重建 |
| 响应 v4（后续） | 在 v3 基础上增加 `sticker_favorites`，token v4 | 原样透传；无需新代码（若未超过上限） | v3 token → `reset_required(sync)`；客户端重建 |
| 失败 | Identity 不可用→503；Collaboration 依赖错误/未知 4xx 映射见 §4.3；v2 token→409 reset；无效 cursor→400 | 保持现有映射；不把失败变成空集/成功 | 同左 |
| 认证 | 用户 access token 只到 Gateway；Base 服务 token 只到 Collaboration 内部；不记录 token/URL 值 | 不改变 | 同左 |
| 快照/顺序 | `control`/`rooms` 现为增量/目录；新段为完整枚举，客户端必须在一段 `has_more=false` 后原子替换该集合；中途失败保留旧集合与游标 | 不参与合并/替换逻辑；BFF 无状态，可重试 | 旧客户端忽略新段（若未 gate，见 §10） |

- **BFF 不需要新增页段 schema/校验**：`serde_json::Value` 会保留所有顶层新键；不要给 Collaboration 响应加 `deny_unknown_fields` 或本地结构体，否则新增段会被丢弃/报错。
- **不新增 Realtime 路由**：联系人/黑名单/收藏的写操作、群管理、`/v1/file-grants`、Files 上传/下载均由 Collaboration/Files 提供，Main 白名单由 Web owner 扩展；Realtime 只继续拥有 `/ws` 和 `/v1/sync`。
- **BFF 不参与 `after_change`**：房间级 token 由 Collaboration 直接验证并返回 `reset_required(room)`；Realtime 不代理它，也不因房间 token reset 改变 WS 连接（客户端在房间恢复流程中丢弃并重载内容，见 `session-runtime.ts:790-792`）。

### 4.2 共享 token codec v3/v4 与 reset 语义

- 当前 `SyncTokenCodec` (`services/collaboration/src/sync.rs:13-14,106-137`)：`TOKEN_VERSION=2`、前缀 `v2`；前缀为 `vN` 但不等于当前版本时返回 `UnsupportedVersion`。
- Wave 1：codec 升 **v3**。`/v1/sync` 的 v2 token → `TokenError::UnsupportedVersion` → `ServiceError::ResetRequiredSync` → HTTP 409 `reset_required`（`reset_scope=sync`）；BFF 现有 `map_collab_error` 只在 scope==sync 时透传 409（`gateway.rs:253-262`），其余路径不变。房间 `after_change` 的 v2 token 由 `verify_room` 触发 `UnsupportedVersion` → `ResetRequiredRoom`（`service.rs:1487-1493`），Collaboration 返回 `reset_required(room)`，客户端在恢复 pump 中 drop room content 并重取（现有 `session-runtime.ts:790-792`）。
- **共享版本代价**：虽然 v3 只为 sync 新段引入字段、room token 的 payload 形状不变，但两者共享同一版本常量/前缀；编辑该常量会使所有未过期 v2 room token 一起 reset。这是 lead/G2 已接受的共享 codec 代价（[collaboration-design.md](collaboration-design.md) §6.1/U4）。本设计不拆分 codec；若 lead 希望避免反复 room reset，需要独立设计按 kind 的版本/前缀与完整迁移测试（§10 备选）。
- Wave 4：收藏页段加入时升 **v4**；所有 v3 的 sync/room token 会再次 reset。Realtime BFF 仍无需解析/生成 token，只需继续透传 409 错误；但 reset 会导致客户端全量重取目录/房间历史，形成一次协作端读负载尖峰，必须在真实 concurrency 1/5/10 下测，不能以"只是重置"跳过。
- **错误透传边界**：BFF 现在对 Collaboration 返回的 `reset_required` 只在 `reset_scope=="sync"` 时返回 409；如果 `/v1/sync` 收到 `reset_required(room)` 或缺少 scope 会被映射为 503。这不是本设计要改的业务语义；v3 sync 只应返回 scope=sync；若 lead 要求泛化，属于错误契约变更需另行冻结。
- **不静默**：任何 v2 token 不得被当作当前 token 或当空集；必须 409 reset_required。BFF 不得自行把 token 前缀升级或把旧 token 丢掉。

### 4.3 失败/恢复与状态

- BFF 完全无状态：重启透明；不推进 token；不写库；不缓存用户数据。客户端在同一 token 上重试同一页是安全的只读请求；失败时冻结/保留旧游标（客户端 `acceptSyncPage`/`failSyncRequest`，`model/sync.ts`）。
- 错误矩阵（BFF 视角）：

| 情况 | BFF 结果 | 客户端应做的 | 禁止 |
| --- | --- | --- | --- |
| Identity 校验 401（会话撤销/过期） | 透传 401（Main 的 401 单飞刷新/结束会话沿用） | 走既有认证刷新/退出 | 不把 401 当空数据 |
| Identity 不可用/超时 | 503 `dependency_unavailable` | 保留 token，稍后/下次校准重试 | 不新建空游标覆盖 |
| Collaboration `reset_required` scope=sync | 409 `reset_required` + `reset_scope=sync` | 清 token、按 reset 重建；旧集合在完成前保留 | 不把 reset 当成功空集 |
| Collaboration `invalid_cursor`/`invalid_request` | 400 | 按既有契约处理错误/校正 | 不吞错误 |
| Collaboration 5xx 或未知错误码 | 503（当前映射） | 保留 token，稍后重试 | 不截断/不丢页 |
| 响应超过 2 MiB | 建议 502 稳定码（见 §4.4）；当前 503 | 保留 token 并显示错误；不得局部应用 | 不把超限响应当正常/空集 |
| 渲染/Validator 拒绝（新 v3 响应形状异常） | N/A（BFF 不解析） | 视为 invalid_response，保留旧集合并报警/重试 | 不把缺段当空页面 |
| 重连/重新校准 | BFF 不参与 | 按既有 30s±20% 校准/重连；v2 reset 后重建 | 不因一次失败丢旧集合 |

- 新页段的完整枚举语义（由 Collaboration/Web 实现）：客户端在段未完成前不得删除缺失项；段完成后原子替换；失败页保留已收集缓冲与旧权威集合；新轮次重开时重置缓冲；不能把半轮数据写回正式 Query 缓存。Realtime BFF 不改变这些语义。
- **同步与 room `after_change` 共享 v3 的 UI/恢复影响**：v2 sync token reset 会让目录全量重枚举；v2 room token reset 会让每个已载入房间在 `pumpAfterChange` 中 drop 并重新拉历史。两者共用同一版本导致同时发生；测试必须覆盖"发布会话中已有 v2 sync token + 多个 v2 room token"的场景，不能只测新会话。Realtime 的 WS 连接期间不会因 token reset 断开（V3 与 token 版本独立）；但客户端会因 30s 校准/reset 触发较多 HTTP 请求，Gateway BFF 需在 1/5/10 并发下测 P99。

### 4.4 2 MiB 响应上限与字节预算

**约束（当前）：**

- Realtime BFF `MAX_COLLAB_RESPONSE_BYTES = 2 MiB`（`internal.rs:8,224-239`）：所有 Collaboration 内部响应（sync、ACK、read、snapshot、send）共享此上限。超过 Content-Length 直接拒绝；无 Content-Length 的响应会先被完整读入再检查（实现需硬化，见下）。
- Electron Main `CHAT_MAX_RESPONSE_BYTES = 2 * 1024 * 1024`（`chat-policy.mjs:5`）；`sendChatRequest` 用该上限读取响应（`:162`）；超限映射 `response_too_large`→`invalid_response`（`:135-147`）；请求 64 KiB（`:4,95-103`）；目标 15s（`:6`）；query 值 4096 字符（`:12,48-63`）。
- 客户端 sync 读取：`getSync` 经同一 Main 路由（`shared/api/chat.ts:159-162`）；validator `isSyncResponse` 需升级为 v3 形状（当前 `chat-validation.ts:126-135` 只查 token/control/rooms）；Main 不会因新增顶层段而额外拦截，但 2 MiB 是双端共同的硬上限。

**候选字节预算（估算，不是实测；仅用于找风险/设计测试）：**

| 页段 | 每页上限 `limit` | 单条最大（估算） | 每页估算 | 来源/说明 |
| --- | --- | --- | --- | --- |
| `rooms` | 100 | `last_message.content` 8192 字节 + message 元数据/房间/成员字段约 400–700 字节 + UTF-8 键与转义 | 约 0.8–0.9 MiB | 现有 `RoomSummary` 字段（`service.rs:127-142`）；文本消息 content 上限 8192；最坏 100 个房间都有 8192 字节 last_message |
| `control` | 100 | 约 150–250 字节 | 约 20–25 KiB | 当前 `SyncControlEvent` 字段 |
| `contacts` | 100 | peer/user id + remark ≤60 字符（UTF-8 最多 240 字节）+ 时间；`created_at` 等 | 约 30–40 KiB | 新段；备注长度上限 60 字符 |
| `friend_requests` | 100 | id/requester/target + message ≤200 字符（UTF-8 最多 800 字节）+ 状态/时间 | 约 90–110 KiB | 新段；消息附言上限 200 字符；只 pending |
| `blocks` | 100 | user_id + created_at | 约 12–18 KiB | 新段 |
| `sticker_favorites`（v4） | 100 | file_id + saved_at | 约 8–12 KiB | 后续段；不进入本轮 |
| token + 顶层包装 | 1 | 数百字节到数 KiB | <10 KiB | v3 token 新增 cursor 字段；签名/编码开销 |
| **合计（估算）** | — | — | **约 1.0–1.15 MiB** | 尚未计入 JSON 转义/空白/服务器序列化差异；实测为准 |

**结论/义务：**

- 以当前限制粗算 2 MiB 有约 0.85 MiB 余量，**但必须在真实数据上验证**：`limit=100`、100 个房间都带最长 8192 字节内容、contacts/requests/remark 都取上限、UTF-8 多字节、包括 token 的响应，通过真实 Gateway BFF 与 Electron Main 测实际 `Content-Length`/字节数；v4 加入收藏后再复测；不得用空库/短内容证明。
- 不得静默截断：超过 2 MiB 时必须显式失败，客户端保留旧 cursor/旧集合，不能把部分页当完成。当前 BFF 的 `read_limited` 对超限返回 `CollabCallError::unavailable()` → 503 `dependency_unavailable`；建议（lead 可改）改为稳定且可区分的 `sync_response_too_large`/502（同时记录固定 code），以便监控和客户端停止无效重试；Electron Main 超限已有独立错误路径。两个上限必须一起冻结/调整；不要只提高 BFF 而让 Main 拒绝。
- **实现硬化（建议）**：`read_limited` 改为流式分块读取并在超过 2 MiB 时立即中止，避免 chunked 响应读入整块内存后才拒绝；保持错误不泄露上游内容；成功路径保持字节/JSON完整。若性能测量显示 `serde_json::Value` 二次解析/序列化对大页开销明显，可评估 BFF 对 `/v1/sync` 直接返回限长原始字节（仍做 Identity 认证、2 MiB 限制、错误映射），但这是实现优化候选，不得改变错误/认证/页语义或绕过 2 MiB。

### 4.5 Electron Main / Web 的边界与改动点

| 位置 | 当前/约束 | v3 需要 |
| --- | --- | --- |
| `electron/main.ts` WS | Main 建立 WS，socket `open` 即报告 connected；只把 ≤64 KiB 原始帧转 renderer（`:293-299,363-401`）；无子协议 | Wave 3：WS 连接带 `Sec-WebSocket-Protocol: syncwave.ws.v3`，校验 101 选中协议；连接状态应以协议就绪（renderer 验证 `connection.ready.version==3`）为准，或 Main 明确报告协议失败；不把协议错误当普通网络重试而无限静默重连；不解析/复制业务内容。 |
| `electron/main.ts` chat 请求 | `chatRequest` 白名单/64 KiB/2 MiB/15s/401 单飞刷新（`:405-434`）；renderer 无 token | `/v1/sync` 路由不变；新业务 HTTP（联系人/群/文件等）由 Web owner 增加窄白名单；不要暴露任意 URL/内部路由；文件 grant/Files 请求不经 Realtime BFF。 |
| `chat-policy.mjs` | JS 白名单只允许 `GET /v1/sync?since&limit`（`:17-35`）；`since`/`after_change` 为 opaque query（`:15,59-62`）；2 MiB/64 KiB/15s/4096 | 同步路由/参数/限制不变；v3 token 作为 opaque query 原样传递；需测 v3 token 长度 <4096；新增 Business 路由只按 owner 冻结的窄规则追加，不放开通配符。 |
| `shared/api/chat-types.ts` / `chat-validation.ts` | `SyncResponse` 仅 control/rooms；`isMessageView` 接受任意 string content_type | Wave 1：v3 `SyncResponse` 增加并校验 `contacts`/`friend_requests`/`blocks`（是否必选由 lead/Web 冻结；旧服务器响应应显式失败）；v4 增 `sticker_favorites`；`MessageView` 的 content_type/内容按 v3 统一解析器校验；首页段内容规则由 Collaboration/Web 冻结。 |
| `shared/realtime/protocol.ts` | `PROTOCOL_VERSION=2`；强制 `content_type==='text/plain'`；未知帧 null | Wave 3：v3；支持四种 content_type；严格内容形状；未知 content_type/版本 → 可见失败/协议不兼容，不静默丢；`parseServerFrame` 区分 unsupported 与 malformed；现有 `session-runtime.ts:578-598` 不能再对 null 静默 return。 |
| `features/chat/session-runtime.ts` | 同步进度只跟踪 control/rooms；`parseServerFrame` null 静默返回；`reset_required` sync 处理 | 新段完整枚举 accumulator（段未完成不能删除、替换仅段完成后）；响应校验失败保留旧状态；`reset_required(sync)` 清 token/缓冲并重建；room reset 保持；WS 协议版本不兼容时进入明确错误态并靠 sync 恢复，不是静默断线重连。 |
| `features/chat/model/pending.ts`、`shared/api/chat.ts` | pending 固定 `content_type: 'text/plain'`（`pending.ts:14,60`）；发送 API 固定类型（`chat.ts:139-146`） | 持久化 contentType/content（旧记录默认 text/plain）；重试原样；文件消息不复制元数据/字节；服务端返回 invalid_content_type 不自动重试；新类型 UI 共享解析器。 |
| 文件/联系人 UI | 不在本轮 Realtime 设计实现 | 由 Web owner 后续设计；Realtime 只要求 sync/HTTP 响应可用、2 MiB 不截断、WS 版本 gate 生效。 |

- **旧客户端跨 Wave 1 的 HTTP 兼容**：Wave 1 token v3 只改变 token 版本/新增段；旧 v2 客户端的 `isSyncResponse` 仍只要求 token/control/rooms，会接受 v3 token 并忽略新段。这个"半兼容"不是数据损坏，但会缺少联系人/群新功能。是否在 BFF 增加显式 HTTP 客户端版本 gate 是 lead 决策（§10）；本设计默认按 lead 冻结的 token 版本 reset + 同窗口发布 + Wave 3 WS gate 处理，不额外发明强制头。
- **同步响应的 2 MiB 计数**：BFF 与 Main 分别计数；测试必须从真实 Gateway 经 Main/真实 Electron 走一遍，不能只测 Collaboration 直连接口。Main 的 2 MiB 在 JSON 解析前计数；BFF 在转发前计数；两者误差会表现为不同错误层，需要统一错误语义/验收断言。

### 4.6 Realtime 代码改动 vs 仅契约/测试

| 事项 | 结论 |
| --- | --- |
| `/v1/sync` 增加 contacts/friend_requests/blocks 段；v4 收藏段 | **无需 Realtime 业务代码改动**；BFF 以 `Value` 透传。需集成测试覆盖真实 v3 响应和 2 MiB 字节。 |
| v2 token → reset_required（sync 经 BFF，room 直接 Collaboration） | **无需 Realtime 逻辑改动**（现有 `map_collab_error` 已处理 scope=sync、`reset_scope` 已透传）；需真实测试证明经 BFF 返回 409 + `reset_scope=sync`，且不会映射成 503；room reset 由 Collaboration 测试。 |
| 群资料/pin 加性字段；消息新内容类型语义 | 不加性解析；新内容类型由 Collaboration/Web 实现；Realtime 只需协议 v3 gate/转发（Wave 3）。 |
| 同步 BFF 超限响应/流式读取 | **建议的 Realtime 代码改动**（transport 级）：写入/读取上限硬化、明确超限错误码；是否新增错误码由 lead 冻结。 |
| 同步 BFF 依赖错误/未知错误映射 | 保持现状；不新增业务规则。可选把新 HTTP 客户端版本 gate 做在 BFF（仅当 lead 决定，默认不做）。 |
| 其余 sync/room token 实现、页段完整枚举、客户端 reducer | Collaboration/Web owner；Realtime 只做契约/测试。 |

---

## 5. 事件、NATS 与基础设施

### 5.1 当前拓扑（只读）

- Stream `SYNCWAVE_COLLABORATION_EVENTS`：subjects `events.collaboration.>`；file storage；`max_age=7d`、`max_bytes=64MiB`、`max_message_size=256KiB`、`duplicate_window=120s`、discard old（`nats_p1_setup.rs:11-23,42-46`）。
- Stream `SYNCWAVE_REALTIME_DLQ`：subject `events.realtime.dlq`；32 MiB、7d、256KiB（`:47-51`）。
- Durable pull consumer `realtime-router`：filter `events.collaboration.>`、DeliverPolicy::New、Explicit ACK、ack_wait 30s、max_deliver 10（`:74-90`）。
- Subject 映射：`room.created`/`room.member.changed`/`message.created`/`message.updated` → `events.collaboration.<type>`（`outbox.rs:201-209`）。
- NATS ACL（`nats.conf:12-17`）：`outbox` publish 仅 `events.collaboration.>`、`$JS.API.INFO`、`$JS.API.STREAM.INFO.SYNCWAVE_COLLABORATION_EVENTS`；`realtime` publish `delivery.node.>`/`events.realtime.dlq` 与 collaboration consumer API；`setup` 拥有 `$JS.API.>`；`health` 仅 info。账号 `max_payload=1MiB`、file store 256MB（`nats.conf:2-3`）。
- Realtime 服务只能使用 `realtime` 用户；Gateway/Router 共享该用户（P1 风险记录），不读取 PG、不创建 stream。

### 5.2 新 Files 引用事件流（候选，待 lead/platform/Files 冻结）

| 项 | 候选 | Owner | 说明 |
| --- | --- | --- | --- |
| Stream | `SYNCWAVE_FILES_REF_EVENTS`，subjects `events.files.file_reference.>` | Platform/lead provisioning；Files 不隐式创建 | 候选名；不得与 `events.collaboration.>`/`events.realtime.dlq` 重叠；Limits/File/7d/容量由 lead 冻结；事件极小，避免无谓放大。 |
| Event types | `file.reference.confirmed`、`file.reference.released`、`file.scope.released` | Collaboration 写 Outbox/Worker 发布；Files 消费 | 新 event_type；data 只含引用 ID/版本/可选 scope_id/file_ids；不含消息正文/文件名/MIME/大小/URL/内容。 |
| Durable consumer | 候选 `files-reference-reconciler`，filter `events.files.file_reference.>` | Files owner 配置/运行 | 建议 `DeliverPolicy::All`（不依赖首个 consumer 已存在）、Explicit ACK、ack_wait 30s、max_deliver 10（Files 草案候选）；详见 [files-design.md](files-design.md) §4.4/5.6。 |
| DLQ | 候选 `SYNCWAVE_FILES_REF_DLQ`/`events.files.dlq` | Platform 创建；Files 消费/发布 | 与 Realtime DLQ 分开；毒事件先 durable 发布 DLQ 再 ACK，失败 NAK；不被 Router 订阅。 |
| Retention/capacity | 候选 7d/`max_message_size=256KiB`；max_bytes 待冻结（参考 32–64 MiB） | Platform/lead + Files | NATS 账号 256 MB file store；新增两条 stream（Files stream+DLQ）需纳入容量预算并实测；不得照抄旧值导致超限。 |
| Schema | `schema_version=2`（lead 冻结）；envelope 字段与既有 Outbox 相同；`Nats-Msg-Id=event_id` | Collaboration Outbox Worker；Files consumer | 新 event_type 不改变 envelope schema；Files consumer 必须校验版本/类型，未知/不支持→DLQ，不静默忽略。 |
| 相关 aggregate_type | 消息/群解散已有 `message`/`room`；收藏事件需要 `user`（Wave 4 迁移） | Collaboration migration 0006（其他 owner） | Realtime 不关心；Outbox Worker 的 subject 映射仍需扩展；不得把 `user` 事件发到 collaboration stream。 |

> 具体名称、retention、consumer/DLQ、subject 与权限必须由 lead/platform 在 OpenSpec 冻结；本设计只规定隔离方向和所有权，不把候选当作承诺。

### 5.3 Outbox Worker ↔ Realtime 接口与事件字段边界

**Outbox envelope（所有 stream 相同版本 2）：**

```json
{
  "event_id": "<snowflake>",
  "event_type": "<type>",
  "schema_version": 2,
  "aggregate_id": "<id>",
  "aggregate_version": 123,
  "occurred_at": "<UTC timestamp>",
  "trace_id": "<non-entity correlation id>",
  "data": {}
}
```

- Outbox Worker 的 claim/fencing/重试/发布 timeout/`Nats-Msg-Id` 语义不变（`outbox.rs:222-428`）；只新增 subject 映射与（Wave 3）目标 stream 发布。
- **映射义务（Wave 3）**：`subject_for("file.reference.confirmed" | "file.reference.released" | "file.scope.released")` 只能返回 Files stream 下的 subject，**绝不能返回 `events.collaboration.*`**。`subject_for` 的未知类型保留 `mark_failed`。该映射与 Files stream/ACL 必须同时部署；Wave 1/2 不产生此类 Outbox 行。
- **启动校验**：当前 Outbox Worker 启动时 `js.get_stream(SYNCWAVE_COLLABORATION_EVENTS)`（`outbox.rs:464-466`）。若无条件再校验 Files stream，会迫使 Wave 1/2 在 Files stream 未建时失败；建议把 Files stream 校验放在启用文件事件/相应配置或首次发布路径，或确保 platform 在 Wave 3 前完成 provisioning。无论哪种，启用新内容类型前必须存在 stream/ACL；缺失时事件行进入重试/失败并可见，不得回退到 collaboration stream、不得静默丢事件。
- **文件事件 payload 边界**：仅引用身份/版本/`file_ids`/可选 scope；不包含消息 content、文件名/MIME/大小/宽高/URL/缩略图/对象 key、用户 token/会话凭证；`file.scope.released` 只带 scope_type/scope_id；具体字段由 Files/lead 冻结。若未来多文件消息，`file_ids` 形状仍属 Files/Collaboration 契约，Realtime 不假设。
- **Router 与 Outbox 的唯一接口**仍是上述 4 类 collaboration 事件 + schema 2；Router 不需要也不应知道 Files stream 的名称、consumer 或 DLQ。Outbox Worker 与 Router 不需要共享凭据：分别用 `outbox`/`realtime` NATS 用户。
- **Outbox 失败可见性**：新 event_type 未映射 → Outbox 行 failed，消息仍已在 Collaboration 提交；文件预留仍受保护，Files 对账可修正确认；不会变成越权。必须监控失败行/告警，不能把 outbox failed 当成功。

### 5.4 NATS ACL 矩阵（当前 → 需要）

| 用户 | 当前 publish（`nats.conf`） | 当前 subscribe | 本阶段需要 | 备注 |
| --- | --- | --- | --- | --- |
| `health` | `$JS.API.INFO` | `_INBOX.>` | 不变 | — |
| `fixture` | `syncwave.fixture.>`、`$JS.API.>`、`$JS.ACK.>` | `syncwave.fixture.>`、`_INBOX.>` | 不变（测试用户） | 不用于生产服务。 |
| `outbox` | `events.collaboration.>`、`$JS.API.INFO`、`$JS.API.STREAM.INFO.SYNCWAVE_COLLABORATION_EVENTS` | `_INBOX.>` | **新增** publish `events.files.file_reference.>`、`$JS.API.STREAM.INFO.SYNCWAVE_FILES_REF_EVENTS`（候选）；不授予 consumer/DLQ/创建权限 | Wave 3 前置；Wave 1/2 不需要。 |
| `realtime` | `delivery.node.>`、`events.realtime.dlq`、collaboration consumer API、`$JS.API.INFO`、`$JS.ACK.>` | `delivery.node.>`、`_INBOX.>` | **不变**；明确**不**授予 Files stream/consumer/subject/订阅权限 | Gateway/Router 共用；验证负向拒绝。 |
| `setup` | `$JS.API.>` | `_INBOX.>` | 不变；负责创建新 stream/consumer/DLQ（与 ACL 文件/环境变量一起更新） | 仅显式 setup，不进服务启动。 |
| `files`（新增） | 候选 `events.files.dlq`、consumer API（`$JS.API.CONSUMER.INFO...`、`CONSUMER.MSG.NEXT...`）、`$JS.ACK.>` | `_INBOX.>`（及 Files 所需） | 由 Files owner/platform 冻结并最小化；不得发布 `events.collaboration.>`/`delivery.node.>`/订阅 Router | 不能复用 `health`/`outbox`/`realtime` 凭据。 |
| 新服务 `files` 的连接配置 | — | — | 由 Files owner 配置；不进入 Realtime 配置 | — |

- ACL 与 stream subjects 必须**成对**修改；只改 setup 不改 ACL（或反之）会造成发布失败或权限过宽，属于未完成。必须有真实负向测试（`realtime` 不能订阅/拉取 Files stream；`outbox` 不能发布未授权 subject；`files` 不能消费 collaboration stream）。
- 现有 `outbox` 用户对 collaboration stream 的发布权限保持不变；在新映射上线前，不能通过放宽 ACL 到 `events.>` 之类通配来"临时解决"——必须精确到新 subject。
- 新 stream/DLQ 会让账号 file store（256MB）承压；按 §5.6 做容量预算/观测，不假设旧值足够。

### 5.5 Provisioning 责任与顺序

1. **Lead**：冻结 stream/consumer/DLQ/subject 名、retention/capacity、ACL、是否需要 wst3、Files stream 启用时点、Outbox 启动校验策略。
2. **Platform**：修改 `crates/platform/examples/nats_p1_setup.rs`（创建/更新 Files stream、Files durable consumer、Files DLQ；现有 collaboration stream/consumer/DLQ 不变）、`deploy/compose/nats.conf`（新增 `outbox` 权限、`files` 用户、新密码 env）、`deploy/config/*.example`（新增/更新变量名，不写秘密）；执行显式 setup。不得在服务启动时隐式创建 stream。
3. **Files owner**：提供 consumer 名/配置、Files NATS 用户的精确 subject 权限需求、consumer 启动/ACK/DLQ/重试/对账逻辑；在 Files 服务就绪前不实现引用事件消费。
4. **Collaboration owner**：Outbox Worker `subject_for` 扩展、启动/配置调整；在 Files stream/ACL 未就绪时**不得启用**发送 new content_type 的写入路径；写 `file.*` Outbox 行的事务与业务写入同事务（事务内无网络）。
5. **Realtime owner**：不做 provisioning；提交隔离测试、Router 无感/版本 gate/缓存加固/路由测试、BFF 测试、WS v3 夹具；确认 Router 启动/运行不依赖 Files stream。
6. **Evidence**：setup 前后 stream/consumer/ACL 快照；Outbox 发布与 Files 消费的真实链路；Router 未消费/未误判证明；负向权限测试结果；绑定 revision/环境。

### 5.6 如何证明 Router 不消费/误判新事件

必须同时有静态和动态证据（设计阶段未执行）：

| 证明 | 内容 | 通过标准（候选） |
| --- | --- | --- |
| 静态映射/过滤 | 读取 NATS stream config：collaboration stream subjects 仅 `events.collaboration.>`，Files stream subjects 仅 Files 前缀（候选 `events.files.file_reference.>`）；Router consumer filter=`events.collaboration.>`；Outbox `subject_for` 表将三类 file event 映射到 Files subject；Router `expected_subject` 对 file event 返回 None；`nats.conf` 权限矩阵符合 §5.4 | 任一项不符即失败；测试在真实 setup 后通过 NATS API 读取配置，不只看代码/文档。 |
| Outbox Worker 真实发布 | 在真实 PostgreSQL 写含 file event 的 Outbox 行，运行真实 Outbox Worker 与真实 NATS/JetStream；验证发布到 Files stream；collaboration stream 中无该 event；Files consumer 收到/ACK（Wave 3 真实 Files）；Router consumer pending/ack 不增加 | Router 的 delivered/ack 计数不因 file events 变化；Files 收到每条；无 Realtime DLQ 条目。 |
| Router 隔离运行 | Router 启动时 Files stream 可不存在；真实 Files events 流期间保持运行；检查 Router 健康/无错误；手动向 collaboration stream 注入 file event 时 Router Poison→Realtime DLQ（不是转发） | 验证 Router 只依赖 collaboration stream；误投被 DLQ 而非静默；无节点投递。 |
| NATS 权限负向 | `realtime` 用户尝试拉取/订阅 Files stream 或其 consumer、`outbox` 尝试发布未授权 subject、`files` 尝试消费 collaboration stream，均应被 NATS 拒绝 | 全部返回权限错误；不得通过放宽 ACL 避免失败。 |
| Schema/版本边界 | file events 使用 schema_version=2；Router 仍只接受 2；若误投到 collaboration stream，因 event_type 未知而 Poison；不把 file types 加入 Router 允许集 | 单元/集成测试断言；同时证明未通过 schema 版本升级"绕开"隔离要求。 |
| 日志/观测 | Router Poison/DLQ 原因码不包含 content；有 DLQ 数/consumer pending/jetstream lag/outbox failed 指标或日志；Setup 后记录配置快照 | 可审计；不输出秘密/正文/文件元数据。 |

### 5.7 失败语义与容量

- NATS/stream/ACL 未 provisioning：Outbox file event 发布失败→重试/最终 failed（可见）；消息仍已提交（reserve 保护文件）；不得回退到 collaboration subject/其他 stream；Wave 3 启用前必须阻断。
- NATS 不可用：Outbox 发布重试/失败；Router fetch 失败重试；Gateway 节点投递失败仅记录（Core NATS 本就不保证）；客户端靠 `/sync` 恢复—既有语义不变。
- Files stream 容量/保留：事件 tiny，但 stream+DLQ 增加账户占用；按真实事件量/保留时间预算；DLQ 增长告警。事件丢失/保留过期的影响由 Files 对账处理（Files owner）；Realtime 不参与。
- 审计/证据：NATS API 快照、`nats.conf` diff、setup 命令输出（不打印秘密）、Outbox 行/consumer 计数、负向权限错误、真实 Files 消费日志（Wave 3）。

---

## 6. 契约汇总：版本、状态/错误、限额

### 6.1 版本/兼容矩阵

| 可观察变化 | 版本/兼容动作 | 旧客户端/旧 token | Realtime 动作 | 时点 |
| --- | --- | --- | --- | --- |
| 联系人/申请/黑名单页段；token 带新游标 | sync/room token **v3**（共享 codec） | v2 token → `reset_required`（sync/room）；旧客户端同窗口升级；旧客户端若忽略新段则缺该功能（见 §10 HTTP gate 候选） | 无解析/生成；v2 reset 经 BFF 透传测试 | Wave 1 |
| 群资料/状态/全员禁言、成员角色、pin/preferences | 加性 JSON 字段；不单独升 token/协议（token 已是 v3） | 旧客户端忽略新字段但不能依赖；服务端权限即时生效 | Router 忽略 role/mute/profile/pin，不新增事件/帧；成员集合变化走既有 member.changed | Wave 1/2 |
| 群成员事件最小化/解散语义 | Outbox 事件类型/schema 不变；room-level changed | 旧客户端经 sync/控制事件收敛 | Router 已有空成员路径 + 新快照契约；建议缓存加固/测试 | Wave 1 |
| `image`/`file`/`sticker` 消息类型；规范 file_id JSON | WS protocol **v3**（握手 gate；帧 version=3）+ Collaboration 内容校验；sync token 不因内容类型单独升级；Outbox schema 仍 2 | v2 客户端被 gate 拒绝；新客户端只接受 v3；同窗口发布 | Gateway/Router v3 帧 + gate；Router 透传新 content；不解析 Files | Wave 3 |
| Files 引用生命周期事件 | 新 event_type + 新 Files stream/consumer/DLQ；schema 2；不进 collaboration stream | 客户端不可见（不入 WS/sync）；旧 Realtime 不感知 | Router 不订阅；隔离测试 | Wave 3/4 |
| 个人收藏页段 | sync/room token **v4** | v3 token → reset；旧客户端同步/房间恢复重建 | BFF 透传；无需业务代码；2MiB 复测 | Wave 4 |
| Outbox envelope 版本 | 保持 **2**（本轮所有事件） | — | Router 继续只接受 2 | 不变 |
| WS ticket 格式 | 默认保持 `wst2`（候选） | 旧 Gateway/新 Gateway 兼容由协议 gate 处理 | 无需更改格式校验 | 候选决定见 §10 |

### 6.2 状态/错误/关闭码汇总

**WS：**

| 状态/事件 | 服务端行为 | 客户端/验收断言 |
| --- | --- | --- |
| 无/错子协议（升级前） | HTTP 400 `unsupported_protocol`，不消费票据/不写租约 | 旧 v2 客户端无法收到 v3 帧；Identity 票据校验调用 0 次；Redis lease 0 个。 |
| 子协议正确但票据无效/被撤销/过期 | HTTP 401（Identity 不可用 503） | 不升级；无租约。 |
| 升级成功 | 101 回显子协议；发 version=3 `connection.ready` | 新客户端校验协议/ready 后才 ready；旧服务器无回显→新客户端明确失败。 |
| 帧 version≠3/未知类型/非法帧/未知字段/binary | 关闭 1008 | 不含业务 content 的错误不得发 1008；只有协议错误。 |
| 业务错误（含未知 content_type、非法内容、Files 预留错误、权限/冲突） | version=3 `error` 帧（request_id、code、retryable）并保持连接 | 客户端显示/保留真实状态；不静默丢帧、不把错误当 ACK/成功。 |
| 输入/服务端帧超限 | 1009（Gateway/Main 上限） | 不突破 64 KiB；新文件 content 很小。 |
| 会话撤销 | 4401（≤20s 检查窗口） | 关闭并清理租约；客户端走重认证。 |
| 慢客户端/队满/写超时/依赖暂时不可用 | 1013 | 其他连接不受影响；客户端退避重连+sync 恢复。 |
| 服务重启/正常关闭 | 1001 | 新客户端重新握手；v2 客户端被新 Gateway gate。 |

**Sync BFF HTTP：**

| 情况 | 状态/错误 | 是否保留/推进 token | 验收 |
| --- | --- | --- | --- |
| 成功 v3/v4 | 200 原样 JSON | 推进 | 新段完整枚举；v2 token reset 后重取；通过 BFF 才计成功。 |
| v2 token | 409 `reset_required` + `reset_scope=sync` | 不当作有效新 token；客户端重置 | 经真实 BFF+Identity+Collaboration；不得返回 200/空。 |
| Identity 401 / 503 | 401/503 | 不推进 | 不泄露上游；不重试成成功。 |
| Collaboration 400 `invalid_cursor`/`invalid_request` | 400（现有映射） | 不推进 | 不把错误当空。 |
| 下游不可用/未知错误 | 503（现有） | 不推进 | 客户端保留 cursor 并重试；不得截断。 |
| 响应 >2MiB | 建议 502 新码（或保持 503，见 §10） | 不推进 | 不截断、不部分应用；双端上限测试。 |
| 请求格式/Main 限制 | 400 invalid_request | 不推进 | query 白名单、since 长度等。 |

**Router/Outbox：**

| 情况 | 行为 | 验收 |
| --- | --- | --- |
| 未知 event_type/损坏 envelope/schema≠2/主体不匹配/非法数据/`message.updated` 含 content | Poison→Realtime DLQ→ACK（DLQ 失败 NAK） | 真实 NATS/JetStream；DLQ 内容/原因；不投递节点。 |
| 快照不可用/版本不足/Redis 失败 | NAK 重试，最多 5 次路由尝试后 DLQ；不按旧成员发布 | 真实依赖故障注入；不 ACK 假成功。 |
| 解散 | Collaboration 快照空成员；Router 不投递；Outbox 一条 member.changed；逐成员控制走 sync | 真实房间/成员/消息；Router 无新目标投递；快照 ACK。 |
| file event 进入 collaboration stream | 预期 Poison→Realtime DLQ（隔离失败告警）；正常路径不得发生 | 负向测试；正常链路 Router 无消费/DLQ。 |
| Outbox 未知类型/不支持 schema/发布失败 | mark_failed/重试；不发布伪造 subject | Outbox 行状态/失败码；`outbox_unknown_event_type`；新 file events 由 Files stream 处理。 |

### 6.3 限额/容量矩阵（候选/当前冻结）

| 项目 | 当前/候选值 | 证据/说明 |
| --- | --- | --- |
| WS 输入帧 | 64 KiB | `config.rs:260-267`；Main 也 64 KiB。 |
| WS 出站队列 | 256 帧 / 1 MiB | `config.rs:268-283`。 |
| 心跳/租约/会话/空闲/写超时 | 20s / 60s / 20s / 90s / 5s | `config.rs:217-259`。 |
| 消息 content | ≤8192 字节；`content_type` ≤64 字符 | `service.rs:1256`、DB CHECK；Web `protocol.ts:5`。新类型 JSON 必须很小。 |
| 新消息类型文件数 | 每条恰 1 个 file_id | lead 冻结；若 lead 后续允许多文件需协议/内容/合约重冻结。 |
| sync `limit` | 1–100（默认 50） | Collaboration `parse_limit`；Web `SYNC_LIMIT=50`（`session-runtime.ts:105`），每 tick 最多 4 页（`:108`）。 |
| sync 响应上限 | 2 MiB（BFF 与 Main） | `internal.rs:8`、`chat-policy.mjs:5`；估算见 §4.4，需实测。 |
| Main 请求/超时/query | 64 KiB / 15s / 4096 字符 | `chat-policy.mjs:4-6,12`。 |
| 服务端帧/Main 帧 | 64 KiB | `main.ts:393-401`、`gateway.rs`/`protocol.rs` 输入限制。 |
| Router 重试/缓存 | 5 次路由尝试/5s 缓存 | `router.rs:31,151-154`；`config.rs:355-362`。 |
| Router/NATS | ack_wait 30s、max_deliver 10、stream 7d/64MiB/256KiB | `nats_p1_setup.rs:11-23,74-90`。 |
| Files stream/DLQ | 候选 7d、256KiB、max_bytes 待冻结 | 平台/lead 冻结；账号 256MB file store 需预算。 |
| 群成员/解散 | ≤500 active；逐成员控制事件 | Research 02；解散写放大需测量。 |
| 群/联系人/收藏页 | 每页 ≤100；v3/v4 完整枚举 | Collaboration 设计；客户端需完成段后替换。 |

### 6.4 所有者/契约归属矩阵

| 契约 | Owner | Realtime 是否仅消费/透传 | 证据落点 |
| --- | --- | --- | --- |
| WS 协议帧/关闭码/子协议 gate | Realtime owner（协议模块） | 是（实现方） | Gateway + 真实 WS 夹具 |
| 消息内容类型/规范 JSON/指纹 | Collaboration owner（写）；Web owner（读渲染） | 完全透传，不解析 | Collaboration/Web 测试 |
| 同步页段/token v3/v4/reset | Collaboration owner | BFF 透传测试 | sync/room 夹具 |
| 群成员事件/解散快照 | Collaboration owner（写/快照）+ Realtime owner（路由/缓存加固） | Router 只读 user_id/join_seq/acl | 真实 PG/NATS/JetStream |
| Files 引用 stream/consumer/DLQ/ACL | Platform + Files owner + Collaboration Outbox | Router 不订阅；只测试隔离 | NATS setup/权限/事件 |
| File grant/字节/元数据 | Collaboration 签发，Files 验证/服务 | 完全不参与 | Files 测试/Web Main |
| Realtime 运行/降级/预算 | Realtime owner + Verification | — | §8 证据 |

---

## 7. 查询、性能与容量关注点

> 以下全部为待执行分析/测量，不声称任何数字已获得。

- **SQL/EXPLAIN**：Realtime 没有业务库、没有运行时 SQL；因此不产生 Realtime 的 EXPLAIN 清单。受影响 SQL 全部在 Collaboration（sync v3 页段、成员快照 status 过滤、解散/Outbox、消息发送内容校验等）与 Files；这些由其 owner 按计划提供查询清单和真实 EXPLAIN。Realtime 的验收必须使用真实 Collaboration/Files 全栈，但不能把 Collaboration 的 EXPLAIN 归为 Realtime 证据，也不能让 Realtime 的设计掩盖其缺失。
- **Realtime 自身操作清单**（实现前需登记/测试）：
  - Redis：Gateway `establish/renew/remove/cleanup_node`（lease 键、用户/节点集合键；`lease.rs:40-136`）；Router `load_targets` 每用户 `SMEMBERS` + 每连接 `GET`（`:138-173`）。无新键、无缓存事实。
  - NATS JetStream：Router fetch/ack/nak/DLQ publish；Gateway node subject subscribe；Outbox Worker publish（Collaboration）。无新 stream 消费者在 Realtime 内。
  - HTTP 内部：Gateway→Identity（ticket/status/session verify）、Gateway→Collaboration（send/read/snapshot/sync）、Router→Collaboration（snapshot）；各 client 超时 2s 连接/5s 总（`internal.rs:140-147`）；无重试。
- **重点风险**：
  1. **500 人房间 fanout 的 Redis RTT 串行放大**（§3.8）。必须在 500 active 成员 × 多在线设备的代表性数据上测每消息事件路由和 Redis 命令数；若 P99 不达标，先评估 pipeline 等不改变契约的优化，不能降低正确性/过滤条件。
  2. **ACL 版本递增导致快照刷新增多**：角色/禁言/转让/全员禁言虽不写 Outbox，但后续消息会刷新快照；测 `membership-snapshot` 调用率、500 人快照响应大小/延迟、Router cache 命中率；不新增跨服务缓存/投影，不用旧版本。
  3. **sync BFF 大页/JSON 转换**：BFF 当前对 2 MiB 响应做一次 `serde_json::Value` 解析再序列化（`internal.rs:362-393` + Axum `Json`）；大页时可能增加延迟/内存，2 MiB 读取也有上文风险。测 BFF 全链路 P99 和内存；若需要，评估限长原始字节透传/流式上限（§4.4/§10）。不要通过跳过校验/截断来提速。
  4. **Gateway 每连接串行 await 发送/已读**：一个慢内部调用（尤其 Wave 3 的文件消息附带 Files reserve）会延迟该连接后续帧处理；Gateway HTTP 超时 5s，可能让文件发送客户端得到可重试错误，但 Collaboration 事务若继续提交，客户端用 `client_msg_id` 重试必须只产生一条消息。文件消息端到端延迟需单列，不得把 Files reserve 时间藏进"JSON 接口"或当成 Realtime 已达标。
  5. **JetStream/Outbox 堆积**：Outbox Worker 发布吞吐/失败/重试、Router lag/ack pending/DLQ、Redis 故障时 NAK；Outbox 行/事件大小时延、DLQ 增长率必须观测；不以放宽重试/跳过 schema 求通过。
  6. **v2→v3/v4 reset 风暴**：多个客户端/房间同时 reset 造成 Collaboration 读负载突增、BFF 请求峰值；测 1/5/10 并发下 sync/after_change 的 P99、失败分母、连接池/锁；Realtime BFF 无状态但会被调用。房间 `after_change` 不在 Realtime，但共同影响体验；分别归属并单独报告。
  7. **2 MiB 上限**：必须测真实最大页（§4.4）；BFF/Main 两处上限必须一致；超限错误行为纳入失败场景，不得以"测试数据较小"证明。
- **测试数据/种子（至少按计划规模并补充 Realtime 场景）**：5 万用户、2 万房间、100 万消息、30 万 active 成员、25 万好友关系、10 万文件（Wave 3 Files owner 准备）；Realtime 额外：500 active 成员群（含在线多设备）、大量房间目录/联系人/请求/黑名单/收藏分布的用户、失败/重试/取消的故障注入数据；同步页最坏 `limit=100`/8192 字节 last_message/长附言/长备注；真实 Redis 连接/租约数量与 NATS JetStream 持久化数据量。所有表/索引/统计信息/清理/重建需记录；禁止在共享 dev 数据上灌百万级种子。
- **性能门槛口径**（照执行计划，未执行）：真实依赖、预热后、1/5/10 并发档、每档每接口 ≥1000 个有效样本，报告 P50/P95/P99、成功率/失败分类、吞吐、CPU/内存、PG 池/锁（协作端）、Redis/NATS 指标、JetStream lag/ack pending/重投递、Outbox 年龄/失败、WS 队列/连接/断开/恢复。任务要求核心接口 ≤50ms、硬门槛 <100ms；需由 lead 在本服务明确分类：建议 WS 发送→persisted、读取→updated 的核心链路按 ≤50ms 目标，`GET /v1/sync` 全链路至少满足硬门槛 <100ms（若 lead 将其列为核心/热点则 ≤50ms），Router 快照/端到端消息投递作为内部/非 JSON 场景单独冻结预算并如实报告（不得把未测的 "低于 100ms" 说成已满足）。每条接口/场景/档位单独报告，失败计入分母；不得用小样本/S4 的 100 次样本冒充。
- **WS/Electron 性能**：真实 WS 客户端（含子协议/真实票据/真实 Gateway/Router/Redis/NATS）测握手、发送→persisted、已读→read.updated、消息创建/更新路由与端到端客户端接收、多节点（双 Gateway）投递；真实 Electron 加载/重连/同步恢复/全量目录/大页的交互与内存；不能只测 HTTP/纯函数。

---

## 8. 测试与验收计划（全部待执行）

### 8.1 原则

- 真实 Gateway/Router/Outbox Worker/JetStream/NATS/Redis/PostgreSQL（由 Identity/Collaboration 真实提供服务），真实 Electron/Web；禁止以 mock、内存替身、固定成功结果代替业务/数据库/NATS/Redis/认证验证。受控故障注入/时钟只在验收允许边界使用，且不替代真实依赖。
- 真实 Electron 按 [研究 08 环境注记](../research/08-environment-notes.md) 的已确认方式：使用真实打包 Electron 复制到普通 ACL 临时路径运行并保持 Chromium sandbox；禁止 `--no-sandbox`。主机级阻塞若未闭合，记录 `blocked`，不得用浏览器 mock 抵消。
- 本文所有场景未运行；测试命令/证据在实现阶段固化并绑定 revision、环境、fixture、退出码、原始样本/日志；旧版本证据失效。
- 不得通过放宽安全断言（如允许静默丢帧/未知内容、允许旧 v2 无 gate 连接、允许截断同步响应、允许 Router 消费 Files 事件）使测试变绿。

### 8.2 测试矩阵（按主题；均为待执行）

**A. WS v3 协商与旧客户端**

1. 原始 WS 不带 `Sec-WebSocket-Protocol` → HTTP 400 `unsupported_protocol`；Identity `ws-tickets/verify` 调用 0 次、Redis 无租约（真实 Identity/Redis 检查）。
2. 带错误/多个/大小写错误子协议 → 同上；正确子协议 + 真实 `wst2` 票据 → 101 响应含正确协议，随后 `connection.ready.version=3`；租约/连接键真实写入。
3. 旧 v2 客户端（真实旧件或按旧协议发/收的客户端）连接新 Gateway → 在升级前被拒；不会收到任何 v3 帧；不会消耗票据（检查 Identity 票据仍可用于新客户端或状态计数）。
4. 新客户端（真实打包 Electron）对旧 Gateway/无回显协议 → 不会标记 connected；无静默丢帧；无无限"已连接"状态。
5. 合法 v3 连接后发送 version=1/2、未知类型、缺字段、额外字段、binary、超 64 KiB 帧 → 1008/1009，租约清理；连接内业务错误 → version=3 error 帧且连接保持。
6. Origin 缺失/允许白名单/非法 → 403/正常，保持不变；会话撤销 → 4401 ≤20s；Identity/Redis 故障 → 401/503/1013 fail-closed。以上均在 v3 重跑。

**B. 旧/新版本混合与部署**

1. 旧 Router（v2 帧）→ 新 Gateway：节点投递被拒绝，不向 v3 客户端发送错帧；有可观察日志/计数；客户端通过 `/sync` 恢复（若执行）。新 Router→旧 Gateway：旧 Gateway 忽略（真实旧二进制或可复现旧逻辑）；验证采用整体重启部署后无此窗口。
2. 旧 Web/旧 Electron 对 v3 Gateway 的握手拒绝；新 Web/Electron 对 v2 Gateway 的协议失败；没有"新客户端已连接却无事件"的假成功。
3. 混合版本期间租约/票据不损坏；Router/Gateway 重启后新版本可用。

**C. 内容类型与 fail-safe（Wave 3，依赖 Files 真实就绪）**

1. `text/plain` 全回归；`image`/`file`/`sticker` 发送→persisted ACK→WS `message.created` v3→history/after_change/`/sync`/last_message 全链；content 规范 JSON/file_id 字节一致；不存在文件元数据字段。
2. 未知 content_type、非法 JSON、额外字段、多文件/数组、URL/元数据字段、超 8192 字节 → Collaboration 稳定 `invalid_content_type`/`invalid_content`，Gateway v3 error 帧带 request_id、连接不断；不写消息/事件/Outbox/seq；原 key 幂等/冲突/撤回语义不回归。
3. 同 `client_msg_id` 同指纹重试只一条消息/ACK；不同 content_type/file_id 冲突；文件消息在文件失效/移除/解散后原 ACK 仍返回（协作端契约）；Gateway 不改写内容。
4. 新客户端收到未知 content_type 帧/历史内容时不得静默丢弃：显示可见失败/占位或进入明确协议不兼容；撤回优先于内容解析；pending contentType 原样重试、旧 pending 兼容。
5. Router 单元/真实集成：新内容 `message.created` 原样转发、不缺字段、不修改内容、不因内容类型失败；`message.updated` 仍无 content；文件撤回只发已有 `message.updated`（Router 转发）+ 独立 Files event（Router 不消费）。
6. 新旧协议帧/内容组合的负向基线（在实现前应为失败，实现后通过）。

**D. Router 成员/ACL/解散与事件最小化**

1. 邀请/移除/退出/解散各只产生一条 room-level `room.member.changed`（真实 PG Outbox 行数断言；无逐成员 Outbox），同时按契约产生 `user_control_events.room.added/removed`（同步用）；`room.created` 不变。
2. 角色/禁言/转让/全员禁言/资料/置顶真实操作后 Outbox 无新增 `room.member.changed`/无新事件；acl/profile/preferences 按设计递增/不变；Router 行为正确（成员集合不变、无投递变化；后续消息刷新到新 acl_version）；无需 Router 理解 role/mute。
3. 解散：真实群/成员/消息；解散事务后 `membership-snapshot` 返回空成员+新 acl_version（不是 404/500）；Router 消费 disband 的 room.member.changed 后不向任何人投递；Outbox 无逐成员事件；`file.scope.released` 在 Files stream；`/sync` 控制事件与客户端移除（Web）。
4. 解散与发送/邀请/移除/转让并发 + 失败回滚不产生半解散；Router 快照失败/版本不足按 NAK/DLQ 不按旧成员；解散后无新消息可发送。
5. Router 缓存加固：快照刷新失败时驱逐缓存；后续较低/任意 acl_version 的消息不会命中旧成员；重放/重复 member.changed 可重取并幂等 ACK。
6. Router 真实故障：快照/Redis 不可用、JetStream 重启、Router 重启（durable 恢复、未 ACK 重投）、Outbox Worker 重启/重复发布（Nats-Msg-Id/版本幂等）、DLQ 重试/毒消息；真实 JetStream 数据检查。
7. 群 ≥500 成员/多设备真实路由性能/正确性；join_seq 新成员不收到加群前消息、被移除者不再收到、重入新 epoch 不收到旧消息。

**E. Outbox/Files stream 隔离（Wave 3 起）**

1. 真实 Outbox Worker 将 `file.reference.confirmed/released/scope.released` 发布到 Files stream；collaboration stream 不含；Router consumer delivered/ack pending 不增长、无 DLQ、无 node 投递；Files consumer 收到并按 Files 契约处理/ACK（真实 Files/Redis?/NATS；Files worker 依赖见 Files 设计）。
2. 新 event type 加入前（或缺失映射）Outbox 行 `failed/outbox_unknown_event_type`，不发布到 collaboration；文件消息仍提交/预留保护；添加映射后新行发布成功。启动校验策略（是否检查 Files stream）按 lead 决策测试。
3. 误投负向：file event 手工发到 collaboration subject → Router Poison/DLQ、不转发；证明隔离不能依赖 Router 丢弃。
4. NATS ACL 负向：realtime 无权 Files stream/consumer；outbox 无权未授权 subject；files 无权 collaboration stream；setup 只创建/更新资源；配置快照/重启恢复。
5. Stream/DLQ 缺失/满/保留过期/断连后的行为与监控；Files 对账/补齐边界由 Files owner 另行验证；不在 Realtime 内假装完成。

**F. `/v1/sync` v3/v4 与 2 MiB**

1. 真实 Identity+Collaboration+Gateway BFF：v2 sync token → 409 reset_required(sync)（含 `reset_scope`，不能被映射为 503/200/空）；重置后新 token v3；v2 room `after_change` token → Collaboration `reset_required(room)`（不进 BFF）；后续 v4 升级同理（v3→v4）；两份 token 同时存在/多房间恢复场景。
2. v3 响应包含完整枚举 contacts/friend_requests/blocks（及 v4 收藏）；多页 `has_more`/页段独立进度/完整集合替换/中途失败保留旧集合/新轮次重置；客户端（真实 Web/Electron）跨页 reducer/版本合并/重连；旧客户端忽略新段的行为按 lead 决策（HTTP gate 或披露）测试。
3. BFF 透传：响应 JSON 字节/字段不丢失；不解析/不裁剪 token；不改写 reset_scope；BFF 重启透明；失败分类保留 cursor；不自动重试。
4. 2 MiB：真实最坏数据（limit=100、100 房间带 8192 字节 last_message、长联系人/请求/备注、UTF-8、v4 收藏）通过 BFF 和真实 Electron Main 测 Content-Length/字节数；确认 <2 MiB（留下原始大小证据）；BFF/Main 超 2 MiB 的受控传输边界测试（仅用于验证上限分支，不替代真实业务测试）返回稳定失败、不截断、不部分应用；两端上限一致性断言。
5. 同步/房间 reset 的负载与恢复：发布窗口内多客户端/多房间 reset 的请求峰值、P99、失败分母；客户端历史/目录重建正确、旧状态不复活、无静默空集。

**G. 真实依赖与服务重启/故障（含 v3）**

1. Identity 不可用/撤销/票据过期/重放；Redis 故障（连接初始/运行中/恢复）；Collaboration 不可用/超时/5xx；NATS/JetStream 不可用/重启；Outbox Worker 崩溃/租约过期/重复发布/失败行；Router 崩溃/重投/毒消息/DLQ；Gateway 崩溃/重启/租约清理/双 Gateway→单 Router。
2. NATS Core 瞬时丢失（S4 边界）：数据事实保留，WS 丢帧只能靠 `/sync` 恢复；不伪报送达。
3. 所有交互式请求含 v3 协议/新内容类型/新页段场景；故障注入至少 10 次独立重试/观察窗口，记录失败分母/资源/恢复。

**H. 慢客户端/重复/乱序/连接**

1. 慢客户端队列（256 帧/1 MiB）溢出→1013；写超时/空闲 4408；大队列不阻塞其他连接；内存/队列指标。
2. 重复/乱序事件：Outbox 重复发布、JetStream 重投、Router/客户端重复收到；客户端按 message_id/version/room_seq 幂等合并；`message.updated` 晚到/早到；sync 修正；不重复显示/不回退版本。
3. 重连/多设备/账号切换：租约清理与重建；多设备在线路由；旧连接不收到新成员消息；重连期间缓冲与校准恢复；新协议握手失败不假连接。

**I. Web/Electron 真实 E2E**

1. 真实打包 Electron（普通 ACL 临时路径、sandbox 保持）连接真实 Gateway v3（Wave 3）与真实 Identity/Collaboration/Redis/NATS/Postgres；真实文本/新内容类型（需 Files 就绪）/Sync v3（含联系人页段）场景；双账号/双设备/多窗口；renderer 无 token/grant/URL；IPC/CSP/sandbox 不降级。
2. v2→v3 迁移：旧打包客户端（若环境保留）被 gate 拒绝；新客户端对旧 Gateway 的行为；v2 token reset（sync 与 after_change）；发布窗口内重连/历史重建；2 MiB 大页真实加载；真实文件（Wave 3）上传/下载/授权/撤权由 Files/Web 测试，不在 Realtime 假装。
3. 原有 S4/S5/S6 E2E 回归（真实双 Gateway/单 Router、断线恢复、同步校准、stale、重连、长历史、安全）在 v3/新 token 下重跑；所有失败如实记录。
4. 真实 Electron 主机限制未闭合时保留 `blocked`；不得用 Web 浏览器/模拟消息替代。

**J. 性能/预算（未执行，方法见 §7）**

- 场景：BFF `/v1/sync`（v3/v4 满页/常态/失败）、WS 握手、WS send→persisted、WS read→updated、消息 created/updated 端到端（Router→Gateway→客户端）、Router membership-snapshot、Router 500 成员 fanout、Outbox Worker 发布（事件延迟/失败）、Gateway/Router/Outbox 重启恢复、2 MiB 大页、reset 风暴。
- 1/5/10 并发档，每档每接口 ≥1000 有效样本；JSON 硬门槛 P99<100ms、热点目标 ≤50ms；WS/Router/非 JSON 指标按冻结预算报告；记录成功率/失败分类/吞吐/资源/PG/Redis/NATS/JetStream/队列/恢复窗口。S4 fixture 现有 100 次/档的预算脚本必须升级，不能沿用为最终证据。

### 8.3 受影响的代码/测试/预算清单（实现前再细化）

- Realtime Rust：`protocol.rs`、`gateway.rs`、`router.rs`、`internal.rs`、`error.rs`、`config.rs`（如需新错误/无新 env）、`README.md`；单元测试与真实集成；`tests/fixture/realtime_*.mjs`、`sync_*.mjs`（经 BFF 的部分）、`s4_outbox_faults.sh`、`s4_dlq_faults.sh`。
- Collaboration（依赖，不是 Realtime owner 文件）：`sync.rs` token v3/v4、`service.rs` membership snapshot status/内容校验/事件最小化、`outbox.rs` subject 映射、迁移/测试/夹具；Files：stream/consumer/DLQ/事件消费者/真实 MinIO（Wave 3/4）。
- Platform/部署：`crates/platform/examples/nats_p1_setup.rs`、`deploy/compose/nats.conf`、`deploy/config/*.env.example`、compose/init（Files 资源由 Files/platform）；文档/README（实现时由对应 owner 更新，不在本设计阶段修改）。
- Web/Electron：`shared/realtime/protocol.ts`、`session-runtime.ts`、`shared/api/chat-validation.ts`、`chat.ts`、`chat-types.ts`、`model/pending.ts`、`chat-policy.mjs`、`electron/main.ts`、`chat-realtime-proxy.mjs`；测试 `protocol.test.mjs`、`chat-validation.test.mjs`、`sync.test.mjs`、`rooms.test.mjs`、`pending.test.mjs`、`connection.test.mjs`、`chat-policy.test.mjs`、`messages.test.mjs`、`security.test.mjs`、`electron.e2e.mjs`、`chat.e2e.mjs`、`chat-reconnect.e2e.mjs`、`chat-sync-*.e2e.mjs`、`chat-two-node.e2e.mjs`、`chat-real-*` 等，以及新增 v3/新段/协议 gate/文件内容（Wave 3）测试。
- 预算：S4 `realtime_budget.mjs` 等由 100/档升级为 ≥1000/档、补齐上述场景；不得以旧证据替代。证据目录计划：`docs/engineering/evidence/wechat-im-parity/<wave-or-phase>/<attempt>/`（含 `REPORT.md`、环境/revision、原始 JSONL/日志、命令退出码、失败分母、清理记录）——本次设计未创建任何证据。

---

## 9. 迁移、实现顺序、依赖与回滚

### 9.1 阶段划分（与执行计划 Wave 对齐）

- **Wave 1（联系人与群）**：
  1. Lead 冻结：sync token v3 字段/页段、群字段、成员事件最小化、`room.member.changed` 行为、解散快照空成员、Router 缓存加固是否采用、错误/关闭码语义。
  2. Collaboration：迁移/API/好友门禁/群管理/同步 v3/事件最小化/快照 status/测试（其他 owner）。
  3. Realtime：本设计 §3 的 Router 行为验证与缓存加固（如采纳）、BFF v2→v3 reset 测试、`realtime` 夹具升级到能消费 v3 消息（WS 仍 v2，文本）；不做 content type/WS v3/Files stream。
  4. Web/Electron：sync v3 解析/完整枚举/合并守卫/群/联系人 UI（其他 owner）；旧 v2 token reset、发布窗口；WS v2 仍可用。
  5. 验收：真实 PG/Redis/NATS/JetStream/Electron；无 Files 前置。
- **Wave 2（会话状态/撤回）**：`pinned/preferences_version` 等加性字段；无 Realtime 协议/事件改动；回归同步 v3/2 MiB；文件消息仍不启用。
- **Wave 3（Files + 图片/文件/消息）**：
  1. Files 服务/真实 MinIO/引用生命周期/consumer 就绪；平台 provisioning：Files stream/consumer/DLQ/ACL/setup、`outbox` 新权限、`realtime` 不变；Collaboration Outbox 映射 + 发送路径（预生成 message ID/reserve/确认/释放/群解散 scope）就绪；没有真实 Files 不得启用。
  2. Realtime 协议 v3：Gateway/Router 常量/握手 gate/节点版本校验/缓存（Wave 1 已做）；新内容类型透传测试；不解析 Files。
  3. Collaboration 内容类型校验/事件写入、Web/Electron v3 解析与界面就绪；同一发布窗口启用 `image`/`file`/`sticker`；旧 v2 客户端在 gate 被拒；v2/v3 Router/Gateway 不得长期混跑。
  4. 验收：真实 Files/MinIO/Electron、文件引用 stream 隔离、v3 协议/内容/路由、2 MiB/性能/故障。
- **Wave 4（收藏 v4）**：sync token v4、`sticker_favorites` 页段、收藏 Files 引用事件（独立 stream）；Realtime 只需 BFF 透传/重置测试、2 MiB 复测；WS v3 可复用（收藏若是已有 sticker 类型，不需要新协议版本；若新增类型必须重新评估协议升级）；Web 解析/完整集合。

### 9.2 部署与回滚注意

- **无 Realtime 数据迁移**：无 PG/迁移/Redis 键格式变化；token 版本变更是客户端状态失效，不是数据库迁移。不能回滚代码来恢复已失效的 v2 token；客户端 reset 后重建。
- **v3 协议是不可向后兼容的客户端变更**：必须在客户端/Electron 发布窗口内同步切换；服务端回滚到 v2 需要客户端一起回滚且重新验证，不能只回滚 Realtime 二进制而保留 v3 客户端。建议以 roll-forward/整体发布单元为准。
- **Router 与 Gateway 必须同版本**：Wave 3 整体重启 Router+所有 Gateway；混合窗口节点投递按版本 fail-closed 并可观察；验收记录部署步骤与窗口。
- **解散不可逆**：解散为业务终态，代码回滚不能把房间恢复为 active；迁移/回滚手册必须说明，禁止破坏性 downgrade。
- **Files event stream**：Wave 3 启用前完成 provisioning；若回滚 Files/新内容类型，必须停止产生新 file events/继续保留对象保护，不得让 Outbox 回退到 collaboration stream；Files 消费端/对账责任另行确保。
- **旧客户端**：Wave 1 的 v2 token reset 与 Wave 3 的 v2 WS 拒绝分别评估；旧 Electron 安装包不会自动升级时会有失败/重连，需要产品发布/更新策略（不在本轮代码范围），验收记录已知限制。

### 9.3 前置清单（不是本阶段可执行项）

- Lead 冻结 §10 的 WS gate 形式、错误/关闭码、stream/consumer/DLQ/ACL 命名与 retention、BFF 2MiB 错误码、是否 HTTP gate、Router 缓存加固、wst3、Outbox 启动校验策略。
- Platform：setup/ACL/compose/env 扩展（Files stream/consumer/DLQ 与 outbox ACL）。
- Files：真实服务/引用消费者/授权验证，作为 Wave 3 前置。
- Collaboration：sync v3/v4、membership snapshot status、内容校验、Outbox 映射、事件最小化、测试/迁移；Identity：除非 lead 选择 wst3，否则无接口变化。
- Web/Electron：v3 协议/子协议/ready、sync v3/v4 解析/完整枚举、内容类型解析/pending、2 MiB/Main 限制测试、新业务路由白名单；真实 Electron 路径。
- Verification：按 §8 提供真实环境、样本、原始证据、独立验收；Realtime owner 不代替独立验收。
- 依赖/迁移：Realtime 实现预计不新增 Cargo/npm 依赖、不新增业务表/迁移/Redis 键、不新增环境变量（WS 子协议使用现有 axum/ws 能力，具体以实现时锁定版本验证为准）；若 lead 采纳 HTTP gate/超限错误等候选，也只需协议/传输层代码，不需要新服务或数据库。

---

## 10. 未决项、默认建议与备选方案（交 lead 决策，无需要求用户决定）

| # | 未决项 | 默认建议 | 备选/影响 |
| --- | --- | --- | --- |
| D1 | WS v3 版本协商机制 | **默认 A**：升级前 `Sec-WebSocket-Protocol: syncwave.ws.v3`；缺失/错误 HTTP 400 `unsupported_protocol`，不消费票据/不写租约；帧内仍校验 version。 | B 首帧 `connection.hello`（更强结构化错误，但旧客户端先连上、状态机复杂）；C query `?protocol=3`（简单但版本入 URL/日志）；D 仅靠 connection.ready/帧版本（**拒绝**，导致旧客户端静默丢帧）。 |
| D2 | 升级前拒绝状态码/错误码 | 400 `unsupported_protocol`（沿用现有 400 语义）；写错误 envelope + request_id；不新增 WS 关闭码。 | 426 Upgrade Required；自定义 close 4400（只有升级后才可发，无法阻止旧客户端连接）；会影响测试/客户端分类，需冻结。 |
| D3 | `wst2` 是否升 `wst3` | **默认保持 wst2**（票据格式≠协议版本；避免 Identity/旧 Gateway 联动）。 | 升 wst3 可在票据层提示代际，但旧客户端仍会从 Identity 获取新票据并被 gate 拒；需 Identity/Gateway/Main/旧 Gateway 兼容与重放测试。 |
| D4 | `/v1/sync` 是否要求 HTTP 客户端版本 gate | **默认不加**：依赖 token v3 reset + 同窗口发布 + Wave 3 WS gate；Wave 1 旧客户端忽略新段（缺功能但无数据损坏），显式披露。 | 增加必需头/查询参数（如 `X-Syncwave-Protocol: 3`）使旧客户端 400，BFF/Identity 之后拦截；需 Main 改造/测试且旧客户端行为更强；会扩大 Wave 1 影响面。若 lead 要求"旧客户端不可用"，Wave 3 前就需此 gate。 |
| D5 | Realtime BFF 2 MiB 超限错误/读取 | 默认保留硬失败；**建议**改为流式上限读取 + 稳定 502 `sync_response_too_large`（或 lead 冻结的等价码），保留旧 cursor；测试真实最坏页大小。 | 保持现有 503 `dependency_unavailable` 语义（客户端可能无限重试/误判依赖）；提高上限需同时改 Electron Main 并重新验证；任何情况下不得截断。 |
| D6 | Router 缓存加固（room 事件强制刷新/失败驱逐） | **建议采用**（fail-closed，小改动，无协议变更）；重复事件可能增加快照请求，需测。 | 不加则保留 5s 旧缓存窗口，解散/移除事件刷新失败后较低 acl_version 的消息可能复用旧成员；必须写明限制，不能声称即时撤销。 |
| D7 | Files stream/consumer/DLQ 名称、subject、retention、ACL、setup 归属 | 候选 `SYNCWAVE_FILES_REF_EVENTS`/`events.files.file_reference.>`、独立 DLQ、7d/256KiB、outbox 仅 publish 新前缀；平台 provisioning，Files consumer，Collaboration 映射。 | 沿用 collaboration stream 并收窄 Router filter（不推荐：修改运行中的 Router/setup，需重放/迁移/回归）；其他命名需同步 setup/ACL/env/测试。 |
| D8 | Outbox Worker 是否无条件启动校验 Files stream | 默认不强制 Wave 1/2 依赖 Files stream；Wave 3 启用文件事件前必须 provisioning；可配置/首次发布失败可见，不得回退到 collaboration stream。 | 无条件校验会迫使 Wave 1/2 先建 Files stream/ACL；晚校验可能让首次文件事件 failed（有审计但需对账），启用前必须阻断。 |
| D9 | 是否允许 Wave 1 的 WS 继续 v2 | **建议是**：WS v3 与内容类型在 Wave 3 一起；避免无必要断连。若产品要求统一 v3 更早切换，可提前，但需全部客户端/Router 同窗并承担旧客户端拒绝。 | 提前升 v3 需更早的客户端更新/发布协调，且联系人功能不需要；无技术必要性。 |
| D10 | token v3 是否与 room `after_change` 共享版本 | 维持共享 v3/v4（lead 已冻结方向），接受房间历史重取；Realtime 不改 codec。 | 拆分 sync/room 版本可减少房间重取，但需改 codec/双版本测试/客户端恢复逻辑，另行设计。 |
| D11 | sync 页预算/2MiB 是否足够 | 按当前 limit/content/remark/request 上限估算足够（约 1 MiB）；**以真实最坏数据实测为准**；超限优先显式错误/冻结前调整页预算，不截断。 | 调整 limit 或响应上限（需双端同步）；全量枚举大列表/轮次延迟问题由 Collaboration design U12 处理，Realtime 不改变全局轮次。 |
| D12 | Router 500 成员 fanout Redis 优化 | 先按现有结构真实测量；若 P99/命令数不达标，采用 pipeline 批量读取（不改数据/授权语义）；不预建新投影/缓存。 | 保留顺序读取则可能延迟明显；新缓存/合并键会增加一致性和清理责任，需证据。 |
| D13 | 文件消息发送路径 Gateway 5s 超时/附带 Files reserve | 保持现有 HTTP client 超时；真实测量文件发送端到端，必要时由 lead 决定调整超时/调用边界；传 messages ACK 与文件预留失败语义按 Collaboration/Files 冻结；不自动重发/不假成功。 | 调大超时可能增加连接卡顿；把 reserve 移出/改异步会改变幂等和保护语义，跨服务另行设计。 |
| D14 | 共享内容解析 fixture/模块形态 | 建议在 Web 侧单一纯解析模块 + Collaboration/Web 共用 valid/invalid 样例（测试夹具/文档）；Rust 侧不建业务共享 crate。 | 多处解析会漂移；共享运行时业务包会增加耦合，非必要。 |
| D15 | 混合部署窗口的节点投递 | 建议整体重启 Router+Gateways；Gate 版本校验 fail-closed + 日志/指标；窗口内只靠 sync 恢复。 | 若要求零窗口滚动升级需设计双版本 Router/兼容桥，超出本轮；不能静默丢帧。 |
| D16 | 是否改变错误/日志/指标约定以观测混合版本 | 建议增加节点投递版本不匹配/旧客户端 gate 拒绝等低基数指标；仅固定码，不打印 payload/token；需 platform/观测 owner 同意。 | 不加则问题难发现；但不能记录敏感内容。 |

**主要备选比较**

- **版本 gate**：子协议协商（默认）> hello 帧 > query 参数 > 仅 frame version/ready（拒绝）。子协议是唯一在发送任何 v3 帧前、不消耗票据的轻量门禁。
- **文件事件通道**：独立 Files stream（lead 已冻结；Router 零改动且易证明隔离）vs 收窄 collaboration stream/共用（改动运行中 Router/setup，风险高，拒绝）vs Files 回查 Collaboration/解析 message 事件（不采用；Files 不应读取消息正文）。
- **群成员事件**：成员集合变化一条 room-level（冻结；Router 足够）vs 逐成员/角色禁言事件（无必要写放大，若未来真实消费者另立）。
- **同步透传**：BFF `Value` 透传（现状；无需业务代码）vs 原始字节透传（可选性能优化，需要保持 2 MiB/错误/认证契约）；都不解析业务页段。
- **token 版本**：共享 v3/v4（冻结方向）vs 拆分 kind 版本（减少房间 reset，但 codec/客户端复杂度增加）。
- **2 MiB**：维持双端 2 MiB + 真实最坏测试 + 显式失败 vs 提高上限（需双端发布与重测）；不截断是硬约束。

### 10.1 需要 lead 优先冻结的点

1. **D1/D2/D3**（WS v3 gate、状态/错误、wst2/wst3）——直接决定 Wave 3 的兼容性与客户端/Main 改造。
2. **D7/D8**（Files stream/consumer/DLQ/ACL 命名与 provisioning、Outbox 启动校验）——Files/Outbox/Platform 的前置。
3. **D5/D11**（BFF 2 MiB 超限错误、页预算/实测）——客户端错误处理与 BFF 代码改动。
4. **D6**（Router 缓存加固）与 **D4**（HTTP 客户端 gate）——确定本阶段 Realtime 代码改动范围。
5. **D12/D13**（500 成员 fanout、文件发送路径超时）——性能/正确性验收与可能的实现调整。

---

## 附：快速证据索引（只读引用，不代表本设计已执行）

- Realtime 现有实现：`syncwave-rust/services/realtime/src/{protocol.rs,gateway.rs,router.rs,internal.rs,lease.rs,config.rs,error.rs}`、`services/realtime/README.md`。
- Collaboration 现有同步/成员/Outbox：`services/collaboration/src/{sync.rs,service.rs,outbox.rs,http.rs}`、`migrations/0001_collaboration_init.sql`（历史证据）。
- Web 现有协议/同步/限制：`syncwave-web/src/shared/realtime/protocol.ts`、`src/features/chat/session-runtime.ts`、`src/features/chat/model/{sync.ts,pending.ts,rooms.ts}`、`src/shared/api/{chat-validation.ts,chat.ts}`、`electron/{main.ts,chat-policy.mjs}`。
- NATS/部署：`syncwave-rust/crates/platform/examples/nats_p1_setup.rs`、`syncwave-rust/deploy/compose/nats.conf`、`deploy/compose/docker-compose.dev.yml`、`deploy/config/realtime.env.example`。
- S4/S5 设计：`openspec/changes/p1-realtime-delivery/design.md`、`openspec/changes/p1-sync-recovery/design.md`；验收计划 `docs/engineering/p1-core-acceptance-plan.md`。
- 并行/上游设计：`docs/refactor/wechat-im-parity/design-drafts/collaboration-design.md`、`files-design.md`；研究 `docs/refactor/wechat-im-parity/research/01-contacts.md`…`07-schema-perf.md`、`08-environment-notes.md`。
- 无 FK 基线：`openspec/changes/im-no-foreign-keys/design.md`；证据 `docs/engineering/evidence/wechat-im-parity/no-foreign-keys/20261216-apply/REPORT.md`。

> 本文是 Phase 1 Realtime owner 设计草案；所有候选协议/错误码/流/ACL/限额/测试/性能/迁移步骤都必须由 lead 在 OpenSpec 中冻结，并由获得授权的实现/验证 Agent 在真实依赖上执行和证明。本文件没有产生任何实现、运行结果或验收结论。
