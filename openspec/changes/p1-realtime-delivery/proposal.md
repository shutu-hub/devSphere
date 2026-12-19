# Proposal

## Why

S3 已经提供真实房间/成员/消息/已读事务、控制事件和 Outbox 源行，S2 提供真实会话与一次性 WS ticket；但目前没有真实进程把 Outbox 发布到 JetStream，没有 Router 按成员/ACL/租约路由，也没有 Gateway WebSocket 数据面。S4 必须使用真实 PostgreSQL/Redis/NATS 打通在线链路，不能用假 Worker、假 Router、假连接或内存广播替代，否则 S5 恢复、S6 桌面聊天和 S7 整链验收没有真实事件源与连接面。

## What Changes

- 新增 Collaboration Outbox Worker 入口：真实 PostgreSQL lease、`FOR UPDATE SKIP LOCKED`、`claim_generation` fencing、JetStream publish ack 后标记 published、有界退避/最大尝试/失败记录；不在业务事务内发布、不提前 ACK/标记。
- 冻结真实 JetStream 持久事件：stream/DLQ stream、subject、版本化 envelope、schema、`Nats-Msg-Id` 去重、保留/大小/消息/consumer/ack/重投/最大投递和 DLQ 转移语义；Core NATS `delivery.node.<node_id>` 与 JetStream 严格分离。
- 新增 Realtime Router 入口：单 Router durable consumer；版本化成员/ACL 缓存与 Collaboration 真实内部成员快照回源；按原消息 `room_seq`/`join_seq`/ACL version 和 Redis 连接租约解析目标，按节点聚合；缺失/陈旧/Redis 失败 fail-closed；本轮路由尝试完成或毒消息 DLQ 持久确认后才 ACK，不等客户端送达。
- 扩展 Collaboration 内部 `membership-snapshot` 接口供 Router 回源；扩展 Identity 内部 `sessions/status` 供 Gateway 心跳校验会话撤销；不新增业务表/迁移。
- 将 Realtime Gateway 接入真实 WebSocket 数据面：`GET /ws?ticket=` 一次性票据握手、连接租约/心跳/TTL/节点清理、固定版本 JSON 帧、`message.send`/`message.read`/`ping`、`connection.ready`/`message.persisted`/`message.created`/`read.updated`/`error`；发送/已读调用真实 Collaboration 内部业务入口；writer 独占 socket、消息数/字节双限队列、写/空闲超时和慢客户端关闭。
- 新增实时业务配置/权限：Realtime 业务 Redis ACL（租约/存在性）、业务 NATS 用户（Outbox/Router/Gateway）、NATS stream/DLQ 初始化入口、Identity/Collaboration 内部 URL/token；保留 S1 health/metrics/退出合同，身份/Collaboration 数据库归属不变。
- S4 只提供在线投递；`/v1/sync`、`after_change`、消息 `message.updated` 的完整恢复与 React 聊天页仍在 S5/S6；Core NATS 丢失后的恢复不冒充 S5 已实现。

## Capabilities

### New Capabilities
- `realtime-delivery`: Outbox Worker、JetStream 事件、单 Router、Gateway WebSocket、连接租约、背压和路由确认语义。

### Modified Capabilities

无（Identity 的会话状态内部查询作为 `realtime-delivery` 的在线连接合同新增）。

## Impact

- 代码：`syncwave-rust/services/collaboration/`（outbox bin、membership-snapshot）、`syncwave-rust/services/realtime/`（gateway/router、WS/租约/事件/路由）、`syncwave-rust/services/identity/`（session status）、`syncwave-rust/crates/platform/`（Realtime 业务 Redis/关闭/公共客户端边界）、`syncwave-rust/deploy/`（NATS ACL/stream 初始化、Redis ACL、env 示例）与真实 E2E/故障 fixture。
- 数据：不新增 PostgreSQL 表/迁移；Outbox 使用 P1-F 现有字段；NATS 新增持久 stream/DLQ stream 和 durable consumer；Redis 新增只用于连接租约/节点与用户索引的命名空间。
- 运行/安全：新增 Realtime 业务 NATS/Redis 凭据、Identity/Collaboration 内部 token；health 用户仍最小权限、NATS 业务与 health 分离；Gateway/ Router/Worker 不读取跨库事实；不开放 renderer 任意网络、不改变 Electron CSP。
- 依赖：Realtime 需要 Axum WebSocket、共享 NATS/Redis 客户端与内部 HTTP 客户端；不引入 Centrifugo、Actor 框架、多 Router CAS 或新 UI 组件库。
- 非目标：多 Router 共享投影/CAS、跨系统 exactly-once、每帧远程鉴权、`/v1/sync`/after_change、React 聊天页、生产 HA/容量/部署、Files/Notifications/Social、提交/推送/归档。
