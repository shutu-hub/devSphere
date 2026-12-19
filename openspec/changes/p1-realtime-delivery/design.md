# Design

## Context

参见 [proposal](proposal.md) 与 [realtime-delivery spec](specs/realtime-delivery/spec.md)。S3 已在 `outbox_events` 原子写入 `room.created`、`room.member.changed`、`message.created` 源行，S2 已提供一次性 WS 票据和内部 caller 合同，P1-F 已提供真实 Redis/NATS 与 `outbox_events` 字段/索引。S4 在不新增 PostgreSQL 表/迁移、不跨库、不在业务事务内访问网络的前提下，补齐 Outbox Worker、JetStream 事件、单 Router、Gateway WebSocket、租约与本阶段可观察的 ACK/失败边界；`/v1/sync`、`after_change`、消息 `message.updated` 与 React 聊天页仍由 S5/S6 实现。

## Goals / Non-Goals

**Goals:** 真实 PG Outbox→JetStream→单 Router→Gateway→WebSocket 的正常/失败/并发链路；租约/fencing/有界重试/DLQ；成员/ACL/可见性路由；Gateway 票据、连接租约、心跳、会话撤销（≤30s）、有界队列与协议；真实两 Gateway + 单 Router 拓扑；S1 health/身份/Collaboration 回归。

**Non-Goals:** 多 Router 投影/CAS、跨系统 exactly-once、每帧远程鉴权、S5 `/v1/sync`/after_change/完整撤回恢复、S6 React 聊天页、生产 TLS/HA/容量/部署、Files/Notifications/Social、归档/提交。

## Decisions

### 1. 进程与模块边界

- Collaboration 新增 `collaboration-outbox` binary（`services/collaboration/src/bin/outbox.rs`）：真实 PG runtime、Outbox claim/publish、NATS/JetStream；不提供 HTTP 业务，不改变 collaboration-server 的业务路由。
- Realtime 新增 `realtime-router` binary（`services/realtime/src/bin/router.rs`）：真实 JetStream durable consumer、Redis 租约读取、Collaboration 快照回源、Core NATS 节点发布、DLQ；Realtime 仍无 PostgreSQL 凭据。
- `realtime-gateway` 继续服务 HTTP `/health/*`、`/metrics`，新增真实 `/ws`；不复制 Collaboration 消息/已读事务，调用其内部入口。Router/Gateway 同源但独立进程、独立配置。
- 新增 `syncwave-platform` example `nats_p1_setup`（显式 setup 入口，不是服务启动副作用），使用专用 setup NATS 用户幂等创建/更新 Streams/DLQ/consumer；服务只用最小权限业务用户，且不隐式创建/改写 Stream。Worker/Router 无 HTTP health；启动失败安全非零退出，退出在 5s 内取消领取/发布/消费/连接并清理本地资源。
- platform `Config`/`Dependencies` 扩展：允许并管理 Realtime 业务 Redis（用户 `realtime`），保持 identity 业务 Redis、health Redis 与 health NATS 分离；Realtime 业务 NATS 客户端由 Realtime 服务持有共享实例，不放在 health Dependencies 的 health 连接里。Realtime 仍禁止 PostgreSQL；S1 health/metrics/退出合同不变。

### 2. NATS Stream、Subject 与权限

Setup 入口创建/更新以下持久拓扑（设计冻结）：

- Stream `SYNCWAVE_COLLABORATION_EVENTS`：subjects `events.collaboration.>`；file storage；`max_age=7d`；`max_bytes=64MiB`；`max_msg_size=256KiB`；`duplicate_window=120s`；discard old；JetStream 保留源事件，不用 Core NATS 代替。
- Stream `SYNCWAVE_REALTIME_DLQ`：subject `events.realtime.dlq`；file storage；`max_age=7d`；`max_bytes=32MiB`；`max_msg_size=256KiB`。毒/失败转移记录先 durable 发布到该 stream 再 ACK 原事件。
- Durable pull consumer `realtime-router` on `SYNCWAVE_COLLABORATION_EVENTS`：filter `events.collaboration.>`；deliver policy `new`；ack explicit；ack wait 30s；max deliver 10；P1 单 Router 独占消费。Stream/DLQ/consumer 的 max 值不超过 NATS 账户 256MB file 限额的预算；S4 不实现多 Router 共享消费者/CAS。
- Subject 映射：`room.created→events.collaboration.room.created`、`room.member.changed→events.collaboration.room.member.changed`、`message.created→events.collaboration.message.created`；S5 预留 `message.updated→events.collaboration.message.updated`。`delivery.node.<node_id>` 和 `events.realtime.dlq` 不在业务 stream subjects 内。
- Envelope（JSON）：`event_id`（outbox id）、`event_type`、`schema_version=1`、`aggregate_id`、`aggregate_version`、`occurred_at`（outbox `created_at` UTC）、`trace_id`、`data`（S3 源 payload）；Worker 另加 NATS header `Nats-Msg-Id=<event_id>`。不给 body 添加 client token/密码。
- NATS 用户（账户 `SYNCWAVE_P1`）：
  - `outbox`：publish `events.collaboration.>`、`$JS.API.INFO`、`$JS.API.STREAM.INFO.SYNCWAVE_COLLABORATION_EVENTS`；subscribe `_INBOX.>`。
  - `realtime`（Gateway/Router 共用）：publish `delivery.node.>`、`events.realtime.dlq`、`$JS.API.INFO`、`$JS.API.STREAM.INFO.SYNCWAVE_COLLABORATION_EVENTS`、`$JS.API.CONSUMER.INFO.SYNCWAVE_COLLABORATION_EVENTS.realtime-router`、`$JS.API.CONSUMER.MSG.NEXT.SYNCWAVE_COLLABORATION_EVENTS.realtime-router`、`$JS.ACK.>`；subscribe `_INBOX.>`、`delivery.node.>`。
  - `setup`（仅 setup example）：publish `$JS.API.>`；subscribe `_INBOX.>`。
  - health 仍只 `$JS.API.INFO` publish/`_INBOX.>` subscribe；fixture 用户保持原隔离测试权限。Compose/nats.conf 新增 `NATS_OUTBOX_PASSWORD`、`NATS_REALTIME_PASSWORD`、`NATS_SETUP_PASSWORD`（示例占位、本地忽略）。

### 3. 事件/DLQ 处理与 ACK

- Outbox Worker：领取事务使用 `SELECT ... FROM outbox_events WHERE status='pending' AND available_at <= now() AND attempts < max_attempts AND (claim_expires_at IS NULL OR claim_expires_at <= now()) ORDER BY available_at,id LIMIT batch FOR UPDATE SKIP LOCKED`；更新 `claimed_by`, `claim_generation=claim_generation+1`, `claim_expires_at=now()+lease`, `attempts=attempts+1`；提交后才发布。完成更新必须满足 `id + claimed_by + claim_generation + status='pending'`；fencing 失败影响 0 行并记录但不覆盖。启动/周期检查只处理过期租约；P1 默认：lease 30s、poll 500ms、batch 50、publish timeout 5s、max attempts 5、退避 1/2/4/8s（上限 30s）。`attempts>=max` 的过期 claim 由 worker 置 `failed`（固定 code），不删除行。`Nats-Msg-Id=event_id`；只有真实 publish ack 才 `published`。未知事件类型保留失败记录（`outbox_unknown_event_type`），不发布伪造 subject。上述值可由受控服务 env 覆盖用于故障注入，但必须校验上限且默认值冻结。
- Router：消费到事件后先解析/校验 envelope 与 `event_type`；对 `room.created`/`room.member.changed` 回源/刷新成员缓存（或按安全版本规则更新），对 `message.created` 路由，未知/损坏事件按毒消息处理。路由尝试最多 5 次；可重试的成员快照/Redis/依赖错误使用 JetStream NAK（短延迟，不再造无限重试），第 5 次仍失败则向 DLQ 发布失败记录并与原事件 event_id 关联。malformed/不支持的毒事件直接进入 DLQ。DLQ 发布必须等待 JetStream publish ack 后才 ACK 原事件；DLQ 发布失败/无 ack 时 NAK，不 ACK 原事件。若消费 max deliver（10）耗尽仍未成功，原事件仍留在 stream/未 ACK 可审计，不作为成功。路由 ACK 只代表本轮路由尝试处理完成；不等 Gateway/客户端送达。Core NATS node publish 失败记录固定指标/日志并视为本轮尝试的明确失败（恢复由 S5 sync），不重试到无限，也不伪报 delivered。
- DLQ record：`dlq_version=1`、`failed_at`、`reason`（固定 code，不含 SQL/秘密/完整正文）、`attempts`、`original_subject`、`original`（原 envelope）；`Nats-Msg-Id=dlq:<event_id>`。DLQ stream 的 subject 仅路由/运维可访问。

### 4. Router 成员/ACL、租约与节点投递

- Router 本地缓存 per room：`acl_version`、active members（含 join_seq/membership_epoch/role）、fetched_at。最大陈旧 5s；缓存缺失、超时或 `event.acl_version > cached.acl_version` 时真实调用 Collaboration `GET /internal/v1/rooms/{room_id}/membership-snapshot`（service caller Realtime）；`room.member.changed`/`room.created` 触发刷新。快照版本仍小于事件要求、404、非法响应或调用失败时 fail-closed，不按旧成员发布；可重试错误进入上述 NAK/DLQ 路径。
- `message.created` 只能投递给当前 active 且 `room_seq > membership.join_seq` 的成员连接；S5 的 `message.updated` 同样使用原 `data.room_seq`，S4 不伪造该事件。Redis 读取租约失败按 fail-closed/可重试；没有目标租约是正常无投递，不制造空 node 发布。 
- Redis 租约模型（ACL 用户 `realtime`，namespace `syncwave:realtime:*`）：
  - `syncwave:realtime:lease:<connection_id>`：字符串 JSON，含 `user_id/device_id/session_id/node_id/node_generation/connection_id`，TTL 默认 60s。
  - `syncwave:realtime:user:<user_id>:connections`：连接 ID 集合（TTL 由心跳续期，建议 2×lease）；`syncwave:realtime:node:<node_id>:connections`：本节点索引，用于启动清理。 
  - 收件人解析：Router `SMEMBERS` 用户集合 → 读取每个 lease key → 过滤缺失/过期/不匹配 → 按 `node_id` 聚合 target；对不存在 lease 清理脏集合项（SREM）。Redis ACL 只授予 `PING/GET/SET/DEL/EXPIRE/TTL/SADD/SREM/SMEMBERS` 与 `syncwave:realtime:*`。 
  - Gateway 启动只清理其 `node_id` 中 generation 不匹配的旧租约/节点索引，不按 region 清空其他节点；退出/断开 DEL/SREM 清理；崩溃靠 TTL 失效。Router 对 lease TTL 到期者不投递。
- Node 投递：Router 对每个目标节点发布 Core NATS `delivery.node.<node_id>`，载荷：
  `{"node_id","event_id","event_type","targets":[{"connection_id","user_id","device_id","session_id"}],"frame":<WS message.created 帧>}`。
  Router 不直接写给客户端；Gateway 只接受本节点且本地存在的 target，校验绑定/连接代次，忽略不匹配。节点 subject 不进入 JetStream stream；Router 不声称 Core 丢失可恢复（S5）。 
- 撤销/在途窗口：P1 缓存最大陈旧 5s，且 Router 每次路由必须验证缓存 `acl_version` 至少满足事件版本要求；成员事件后刷新。Router 发现版本落后/Redis 失败即拒绝路由目标。已经发布到 node subject 或进入 Gateway 队列/网络的字节不撤回；新 ACL 的后续消息不得投给已移除成员，`join_seq` 规则防止新加入/重入收到旧正文。S4 不承诺零窗口、不引入每帧远程鉴权/跨节点同步撤销屏障。

### 5. Gateway WebSocket、票据、租约与协议

- 启动/配置：`SYNCWAVE_NODE_ID` 必填且安全 token（`[A-Za-z0-9_-]{1,64}`）；`SYNCWAVE_NODE_GENERATION` 可选（缺省 UUIDv7）；`SYNCWAVE_BUSINESS_REDIS_URL` 必须 user `realtime`；`SYNCWAVE_REALTIME_NATS_USER=realtime`/密码；`SYNCWAVE_IDENTITY_INTERNAL_URL`/`SYNCWAVE_IDENTITY_SERVICE_TOKEN`（值为 Identity 的 realtime caller token）；`SYNCWAVE_COLLABORATION_INTERNAL_URL`/`SYNCWAVE_COLLABORATION_SERVICE_TOKEN`（值为 Collaboration 的 Realtime caller token）。WS 默认：lease 60s、heartbeat/续租 20s、session revalidate 20s、idle 90s、write timeout 5s、input frame max 64KiB、queue 256 帧/1MiB；测试可设置合法范围内的短值（配置上限校验）。 
- 握手：`GET /ws?ticket=`；缺失/格式错误/已消费/已过期/会话撤销 → 升级前 HTTP 401；Identity 不可用 → 503；Redis 租约不可用 → 503；非 loopback/未配置 Origin → 403。Origin 策略：P1 仅允许无 Origin（本地 native/Electron Main）或显式配置的 loopback 白名单（默认空），不接受通配；不打印 ticket/query。票据通过 Identity `/internal/v1/auth/ws-tickets/verify` 真实消费并绑定 user/device/session；成功后生成 UUIDv7 connection_id，写入 lease/user/node 索引，再升级 WebSocket 并发送 `connection.ready`。  
- 每连接：reader task 解析严格版本 1 JSON 帧；writer task 独占 socket；心跳/会话校验任务共享进程级 Redis/NATS/HTTP 客户端，不每连接创建 broker 订阅。续租、心跳、会话状态查询失败按冻结关闭码（见下）清理；进程关闭关闭本地连接、删除本节点租约并退出 ≤5s。 
- 会话撤销：握手票据已校验；此后每 20s 调 Identity `POST /internal/v1/auth/sessions/status`（Realtime caller，仅返回 active）。active=false → 关闭 4401 并清理；依赖失败/超时 → 在 30s 窗口内关闭 1013/1011（retryable）并让客户端重新连接，不继续使用无法验证的会话。P1 不每帧调用 Identity，不宣称零窗口；最大发现窗口 ≤30s。
- WS 帧（JSON，`type`/`version` 必填，version 仅 1；字段严格校验/未知字段拒绝输入）：
  - C→S：`message.send{request_id,room_id,client_msg_id,content_type,content}`；`message.read{request_id,room_id,last_read_seq}`；`ping{request_id?}`。`request_id` 与 `client_msg_id` 按安全标识 1–64 字符；对安全长度/类型校验，业务内容限制由 Collaboration 最终判定。
  - S→C：`connection.ready{connection_id,user_id,server_time}`；`message.persisted{request_id,client_msg_id,message_id,room_id,room_seq,server_time}`；`message.created{event_id,data}`（`data` 为 S3 message.created payload）；`read.updated{request_id,room_id,user_id,last_read_seq,server_time}`；`pong{request_id?}`；`error{code,message,retryable,request_id?}`。`message.updated`/`sync.required` 是 S5 预留，S4 不伪造发送；客户端若请求 S5 能力，返回明确 error/协议拒绝，不返回假成功。
  - 业务调用：`message.send`/`message.read` 只真实调用 Collaboration `POST /internal/v1/rooms/{id}/messages` / `PUT .../read`，使用共享 Realtime token；成功 `message.persisted`/`read.updated`，失败 `error` 带稳定 code/retryable；网络/503 不假报成功。Gateway 不重新实现房间权限、幂等、已读单调或消息可见性。发送方也会作为成员收到 Router 的 `message.created`（ACK 与事件是不同语义，客户端按 event_id/message_version 合并）；`read.updated` 只回请求连接，不作为全房间已读广播。
  - 关闭/错误码冻结：HTTP 升级前 401/403/503/400；WS 关闭 1000 正常、1001 服务退出、1008 协议/schema/版本错误、1009 帧过大、1011 内部/未分类失败、1013 背压/写超时/可重试依赖失败、4401 会话撤销/认证失效、4408 空闲超时。可纠正的业务错误（message_conflict/muted/not_room_member/read_seq_regression/read_seq_out_of_range 等）发 `error` 帧并保持连接；不可解析/不支持版本/超额帧按关闭码结束。 
- 队列/背压：每连接有界 mpsc/队列；writer 独占 socket；达到帧数或字节数上限、写超时、空闲超时、慢客户端 → 按 1013/4408（或协议 1008/1009）关闭并清理租约/任务，不阻塞其他连接。节点 NATS 订阅将帧分发到各连接队列，队满即断开对应慢连接，不无限缓冲。
- 内部会话状态：Identity 新增 `POST /internal/v1/auth/sessions/status`，只接受 Realtime caller，请求 `{session_id}`，返回 `{active:bool}`（会话未撤销且 refresh 未过期）；不返回 token/资料，错误 envelope 安全。Collaboration 的 membership-snapshot 只接受 Realtime caller，响应按 design 第 4 节；两接口都不使用管理员/health 凭据。

### 6. 失败基线、真实验证与观测

- 失败基线（实现前/缺陷 fixture）：提前标 published、发布无 ack、丢失 claim fencing、ACK 前吞原事件、Router 用陈旧 ACL/未回源、DLQ 失败仍 ACK、Gateway 接受重放票据/不检会话撤销、无限队列/每连接 broker 订阅等断言必须非零失败，修复后同场景通过。
- 真实集成：Outbox Worker 使用真实 PG runtime/NATS JetStream 验证 claim/SKIP LOCKED、双 Worker、租约过期接管/旧 generation fencing、publish 前后崩溃、重试/失败记录、Nats-Msg-Id 去重；Router 使用真实 JetStream/Redis/Collaboration 快照验证成员/ACL/join_seq、缺失/陈旧回源 fail-closed、重投/乱序/毒消息/DLQ/ACK；Gateway 使用真实 WebSocket 客户端、两 Gateway + 单 Router（不同 node_id/端口）验证 ticket 重放/撤销、租约/TTL、节点清理、会话撤销 ≤30s、队列/慢客户端、两 Gateway 路由和真实发送/已读。S4 E2E 必须用独立 PG 连接核对 ACK 对应已提交行，区分 persisted/delivered/read；Core NATS 丢失场景只证明数据库事实保留和失败可观察，完整恢复由 S5/S7 验证。
- 预算：每个公开/真实入口至少 20 次；Outbox 发布、Router 路由、WS send/read/心跳等核心场景按百次级/1/5/10 并发档复验；故障注入至少 10 次独立尝试；记录 P50/P95/P99、成功率/失败分类、Outbox 年龄/失败、JetStream lag/ack pending/重投递、连接/队列/断开/恢复与 RT 资源。没有 mock Worker/Router/Gateway/身份/业务库；不把旧证据冒领为新 revision。
- 范围：S4 不实现 `/v1/sync`、after_change、消息编辑/撤回恢复、message.updated 的完整路由/恢复、React 聊天页、多 Router/CAS、生产 TLS/HA/签名/部署；S4 自测不替代 S7 独立验收。

## Risks / Trade-offs

- [P1 业务 NATS Gateway/Router 共用一个 realtime 用户] → 局部最小权限按 subject 限制且不共享 admin/health；多节点 NATS 用户在 P1 本地网络受控，后续可拆分节点凭据，不在本阶段引入生产密钥系统。
- [Core NATS 无送达确认、可能丢失] → S4 明确 ACK 只代表路由尝试，Node 发布成功不等于客户端收到；S5 统一 sync 恢复，不能用 ACK 假报 delivered。
- [Router 本地成员缓存陈旧/版本竞争] → 5s 最大陈旧、事件 ACL version 检查、member.changed/room.created 回源；无法确认即 fail-closed。P1 不承诺零窗口，不隐藏已发布/已入队字节。
- [Outbox 发布 at-least-once 与 DB 完成崩溃窗口] → 可能重复发布；JetStream 120s `Nats-Msg-Id` 去重、消费/业务版本幂等和源保留共同约束；不声称 exactly-once。
- [WebSocket 慢客户端/回压] → 256 帧/1MiB 硬上限、写/空闲超时、断开清理走同步；牺牲慢客户端即时性换取节点稳定。
- [Identity 会话状态检查增加内部请求] → 每连接 20s 检查而非每帧，撤销窗口 ≤30s；Identity 不可用 fail-closed 并记录，不能把未验证连接继续当可信。
- [S4 无 S5 sync 作为兜底] → 本阶段严格记录 Core/连接丢失为已知边界；E2E 只验证数据库事实保留和失败可观察，不伪称恢复完成。

## Migration Plan

不新增 PostgreSQL 迁移/业务表。实施顺序：NATS/Redis ACL 与 setup/配置 → Outbox Worker claim/publish/失败路径 → Collaboration membership-snapshot 与 Identity session status → Realtime Router（快照/租约/路由/DLQ）→ Gateway WS/租约/协议/队列 → 真实两 Gateway+单 Router E2E、故障/吞吐预算 → 文档与 S4 证据。必须更新已忽略的本地 `collaboration.local.env`、`identity.local.env`、`realtime.local.env` 与 Compose `.env`（新密码/凭据），不打印秘密；不修改 S1/P1-F/S2/S3 历史证据。回退只回退本 change 代码/配置并停止新二进制，保留数据库/stream/测试证据。
