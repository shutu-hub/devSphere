# Tasks

## 1. NATS/Redis 权限、Stream 初始化与真实配置

- [x] 1.1 扩展 `deploy/compose/nats.conf`/Compose 与 env 示例，新增 `outbox`/`realtime`/`setup` NATS 最小权限用户密码；新增 Redis `realtime` ACL 用户/`syncwave:realtime:*` 命名空间与最小命令；更新被忽略本地 env（不打印秘密），验证 health/fixture 原权限不扩张。
- [x] 1.2 实现显式 `syncwave-platform` example `nats_p1_setup`：用 setup 用户幂等创建/核验 `SYNCWAVE_COLLABORATION_EVENTS`、`SYNCWAVE_REALTIME_DLQ` 与 durable consumer `realtime-router`（subject/limits/DLQ/consumer 值按 design）；业务服务只持有最小发布/消费权限，不隐式创建任意 stream。
- [x] 1.3 扩展 platform Realtime 业务 Redis 配置/生命周期与可复用关闭 helper；Realtime 仍无 PostgreSQL；health Redis/NATS 合同、Identity 业务 Redis 与 S1 行为保持；验证配置缺失/非法安全失败、业务与 health 连接分离、共享/关闭。

## 2. Collaboration Outbox Worker 与内部快照

- [x] 2.1 新增 `collaboration-outbox` binary 与配置/启动校验：PG runtime 角色、NATS outbox 用户、worker id、租约/批/退避/重试参数（冻结默认+受控测试覆盖）；缺失/非法安全非零失败，优雅退出在 5s 内不丢租约语义。
- [x] 2.2 实现真实 Outbox claim：`FOR UPDATE SKIP LOCKED`、pending/available/attempts、lease/claimed_by/claim_generation、提交领取后再发布；fencing 条件完成更新；实现过期租约接管/耗尽处理与 `failed` 固定错误记录。
- [x] 2.3 实现真实 JetStream 发布：信封/subject 映射、`Nats-Msg-Id=event_id`、publish ack 才 `published`、发布失败/ack 丢失的有界退避/最大 attempts；未知事件类型失败不伪造；发布成功但 DB 更新失败/进程崩溃的重复发布语义可验证。
- [x] 2.4 实现 Collaboration 内部 `GET /internal/v1/rooms/{room_id}/membership-snapshot`：仅 Realtime caller、真实 active 成员与 acl_version/epoch/join_seq/muted_until、404/401/403/503 安全 envelope；不跨库、不返回秘密；补真实测试。

## 3. Identity 会话状态与 Realtime 共享客户端

- [x] 3.1 实现 Identity 内部 `POST /internal/v1/auth/sessions/status`：仅 Realtime caller、按 session_id 查真实会话 active（撤销/refresh 过期 false）、不返回 token/资料、安全错误；补正/负 caller、撤销/过期和 S2 回归测试。
- [x] 3.2 实现 Realtime 服务配置与共享客户端：Gateway 的 Identity/Collaboration URL/token、node_id/generation、业务 Redis/NATS；Router 的 Collaboration URL/token、业务 Redis/NATS；共享 Redis/NATS/HTTP 客户端，不每连接建 broker 订阅；配置缺失/非法安全失败，复用真实内部接口。

## 4. Realtime Router：成员/ACL、租约与 DLQ

- [x] 4.1 新增 `realtime-router` durable consumer：真实 JetStream 消费 `SYNCWAVE_COLLABORATION_EVENTS`/`realtime-router`、解析版本化 envelope、Subject→event_type 严格校验；真实 PG 不参与。
- [x] 4.2 实现版本化成员/ACL 缓存与 Collaboration membership-snapshot 回源（5s 最大陈旧、room.created/room.member.changed 刷新、event acl_version 校验、快照失败/版本不足 fail-closed）；按原 message `room_seq > join_seq`、active 成员/epoch 过滤，新加入/重入不收到旧正文。
- [x] 4.3 实现 Redis 连接租约读取（用户集合→lease key→node 聚合/去重/清理脏项），按 node_id 发布 Core NATS `delivery.node.<node_id>` 目标载荷；目标只含合法 connection/user/device/session 与 message.created 帧；Redis/租约失败 fail-closed、无目标不制造投递。
- [x] 4.4 实现 Router ACK/重试/DLQ 语义：路由尝试/明确失败后 ACK（不等客户端）、成员/Redis/依赖失败 NAK 有界重试、达到上限或 malformed/未知/毒事件先真实 DLQ publish ack 再 ACK 原事件；DLQ 失败/无 ack 不 ACK 原事件；JetStream 重投/乱序/重复/最大投递和 Core NATS 丢失边界补真实测试。

## 5. Gateway WebSocket、租约与协议

- [x] 5.1 实现 `GET /ws?ticket=`：升级前真实 Identity `ws-tickets/verify` 消费票据、错误映射 401/503/403，不记录 ticket/query；建立 Redis connection lease/user/node 索引并发送 `connection.ready`；验证票据重放、过期、撤销、Redis 故障和节点/用户索引。
- [x] 5.2 实现节点启动仅清理本 node_id/generation 租约、心跳续租、断开/关闭清理、崩溃 TTL；实现定期真实 Identity `sessions/status` 检查（默认 20s，撤销发现 ≤30s），撤销/不可用按冻结关闭码处理。
- [x] 5.3 实现版本 1 WS 严格 JSON 帧：`message.send`/`message.read`/`ping`、`connection.ready`/`message.persisted`/`message.created`/`read.updated`/`pong`/`error`；未知版本/类型/非法 schema/业务错误与 S5 未实现帧的冻结关闭/错误语义；实时发送/已读只调用真实 Collaboration 内部入口并保持 S3 权限/幂等/已读规则。
- [x] 5.4 实现每连接 writer 独占 socket、有界帧数/字节队列、读/写/空闲/心跳超时与关闭码；共享 Redis/NATS/HTTP 客户端、节点 NATS 订阅本地 fanout；慢客户端满队列断开清理且不阻塞其他连接；验证慢客户端/不读/断开/恢复资源。

## 6. 失败基线、真实集成、并发与故障

- [x] 6.1 实现前/缺陷 fixture 真实失败基线：提前 published/无 publish ack/fencing 失效、ACK 前吞原事件、陈旧 ACL/缺失回源、DLQ 失败仍 ACK、重放票据/不检撤销/无限队列/每连接 broker 订阅等关键断言非零失败；修复后同场景通过。
- [x] 6.2 使用真实 PG runtime/NATS JetStream 验证 Outbox：两 Worker 并发/SKIP LOCKED、租约过期接管、旧 generation fencing、publish 前/后崩溃、有界退避/失败记录、Nats-Msg-Id 去重与源事件保留；独立 DB/stream 核对。
- [x] 6.3 使用真实 JetStream/Redis/Collaboration/Identity 验证 Router：双 Gateway 节点租约、成员加入/移除/重入 join_seq、5s 缓存/版本回源、Redis/快照停机 fail-closed、重投/乱序/重复/毒消息 DLQ 与 DLQ 转移失败保留，ACK 不等客户端。
- [x] 6.4 使用真实 WebSocket 客户端与真实 Gateway：票据重放/撤销、两 Gateway 不同 node_id、连接租约/TTL/节点清理、会话撤销 ≤30s、发送/已读/ACK/错误/未知版本、队列/慢客户端；真实两 Gateway + 单 Router + 真实 Outbox/Identity/Collaboration 链路用独立 PG 验证 ACK 已提交并区分 persisted/delivered/read；Core NATS 丢失仅证明事实保留与可观察失败。
- [x] 6.5 执行真实预算与故障注入：公开/真实入口各 ≥20 次；Outbox 领取/发布、Router 路由、WS send/read 等核心场景百次级与 1/5/10 并发档；至少 10 次故障/崩溃/租约/Redis/NATS 注入保留失败分母；记录 P50/P95/P99、Outbox/JetStream/连接/队列/资源、恢复窗口，不用 mock 替代。
- [x] 6.6 重跑 S1 health/退出、S2 auth、S3 collaboration 真实回归与 NATS/Redis 权限负向测试；确认 Realtime 无 PG、无新迁移、health 合同和错误脱敏不退化；真实两网关/单 Router 进程清理与端口/卷保留。

## 7. 文档与阶段证据

- [x] 7.1 更新 `syncwave-rust/README.md`、Realtime/Collaboration/Identity 服务 README、NATS/Redis Compose/env 示例、真实运行/设置/测试/预算命令与阶段计划；明确 S4 在线能力、S5 未实现恢复、S6 未实现聊天页以及新增 NATS/Redis 凭据边界。
- [x] 7.2 生成 `docs/engineering/evidence/p1/S4/<attempt>/` 报告与文件哈希清单：绑定 revision/未跟踪文件/环境/端口/fixture/命令/退出码、两 Gateway/单 Router/Outbox 拓扑、数据库/Stream/Redis 终态、失败分母/故障注入/资源与限制；运行 OpenSpec strict 校验、链接/秘密扫描，未完成项不得写成 passed；最终独立验收仍留 S7。
