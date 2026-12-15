# 音视频通话后端设计与实现说明

- 编写日期：2026-12-11。
- 范围：仅音视频通话后端（会话、信令加固、通话记录、TURN、历史查询），不改动认证、联系人、文件等既有域。
- 媒体方案：浏览器原生 WebRTC **P2P + 自建 coturn**；群聊为 mesh，服务端限 4 人；不引入 SFU 与云 RTC。
- 技术栈：Java 17 / Spring Boot / Netty 旧 WS 通道 / MySQL / Redis / Spring JDBC（手写 SQL）/ `@Scheduled`。
- 当前状态：代码已落地并通过单元测试与 Testcontainers 集成测试。

---

## 1. 背景与问题

改造前的事实：

| 事实 | 位置 |
| --- | --- |
| 前端已有可用的原生 WebRTC 客户端（offer/answer/ICE/网格群聊） | `dev-sphere-frontend-main/src/services/WebRTCService.ts` |
| 后端 `RTC_SIGNAL` 仅 12 行纯透传：不解析、不鉴权、不落库 | `WebSocketServiceImpl#handleRtcSignal` |
| 无通话会话表、无通话记录、无未接来电 | `dev_sphere.sql` 全表 |
| 信令处理运行在 Netty event loop 上 | `WebSocketServerHandler#channelRead` |
| 前后端消息类型编号冲突：前端 `VOICE_CALL=5/VIDEO_CALL=6`，后端 `5=VIDEO/6=FILE` | `chatService.ts` vs `MessageTypeEnum` |

由此产生的实际后果：

1. 任意已登录用户可向任意 `uid` 推送任意 RTC 报文（无成员校验）。
2. 视频通话记录被落库成"文件消息"，语音通话被落成"文本消息"。
3. 无通话时长、无结束原因、无未接来电，离线用户无感知。
4. 对称 NAT / 企业网无法建立连接（缺 TURN）。

---

## 2. 设计目标与非目标

**目标**

- 1v1 语音/视频可通话，且服务端可回答"谁、何时、和谁、通了多久、为什么结束"。
- 信令具备身份校验、成员校验、类型白名单、大小上限与限流。
- 通话记录成为会话内可见卡片，冲突的编号被统一。
- 对称 NAT 可通过 coturn 中继建立连接。
- 状态迁移并发安全、幂等可重放。

**非目标**

- 不做 SFU / 多人混流 / 服务端录制。
- 不做通话中转（媒体只走 P2P 或 TURN）。
- 不改造 v2 WS 客户端（前端仍用旧 `/ws`）。
- 不回刷历史错标消息（另附可选修复 SQL）。

---

## 3. 架构分层

```mermaid
flowchart LR
    C[客户端 Vue3] -->|WS type=10 信令| N[Netty 旧通道]
    C -->|HTTP /im/v1/calls| W[ImCallController]
    N -->|投递 websocketExecutor| G[ImCallSignalRouter]
    G --> S[ImCallCommandService]
    W --> S
    W --> Q[ImCallQueryService]
    W --> I[ImCallIceService]
    S --> DB[(im_call_session / participant / active)]
    S --> MSG[ImMessageCommandService]
    MSG --> M[(dev_sphere_message)]
    S --> EV[ImEventWriter]
    EV --> E[(im_event)]
    E --> OB[ImOutboxPublisher]
    OB -->|v2 推送| V2[WS v2 客户端]
    S -.发布事件.-> L[WebSocketServiceImpl 监听]
    L -->|CHAT 帧| C
    T[ImCallReaperTask] --> S
    I --> TURN[coturn]
    N -.连接关闭.-> S
```

### 模块职责

| 类 | 职责 | 关键约束 |
| --- | --- | --- |
| `ImCallSignalRouter` | 旧 WS 信令入口：大小校验、身份比对、白名单、限流、注入 `callId`、产出投递目标 | 不直接推送（避免与 `WebSocketServiceImpl` 循环依赖）；不得阻塞 event loop |
| `ImCallCommandService` | 会话生命周期唯一写入口：create / accept / reject / hangup / signal / 断线 / 超时 | 所有状态变更走条件更新；事件与卡片同事务 |
| `ImCallQueryService` | 详情与历史游标分页 | 只读，不隐式改状态；游标绑定本人 |
| `ImCallIceService` | 组装 STUN + coturn REST 临时凭证 | secret 缺失时降级为仅 STUN |
| `ImCallRuntimeRegistry` | 节点内参与者快照 + 候选节流 | 仅性能优化，缓存缺失时回落数据库校验 |
| `ImCallReaperTask` | 响铃超时记 `MISSED`、活跃静默记 `LOST` | 多节点并发安全 |
| `ImCallController` | HTTP 契约层 | 只做参数绑定 + `ImActors.requireCurrent()` |

### 与既有能力的关系

- **消息写入**：通话卡片复用 `ImMessageCommandService.sendServerMessage`，自动继承房间序号、幂等键、`im_event`、分片路由与已读推进。
- **事件推送**：`CALL_*` 事件经 `ImEventWriter.writeUser` 落 `im_event`，由既有 `ImOutboxPublisher` fanout，离线与多端同步复用 `ImSyncService`。
- **旧通道兼容**：前端只消费 CHAT 帧，因此通话卡片落库后额外由 `WebSocketServiceImpl` 监听 `CallRecordCreatedEvent` 广播一次 CHAT 帧。

---

## 4. 数据模型

迁移脚本：`deploy/sql/im/V010__call_tables.sql`；测试与演练入口：`ImSchemaMigrator#applyV010`。
三张表不进入 ShardingSphere 分片规则，由 `sharding-config.yml` 的 `ds0.*` 兜底为单表。

### im_call_session

| 字段 | 说明 |
| --- | --- |
| `call_id` | 雪花 ID，十进制字符串对外 |
| `scope_type` | `P2P` / `GROUP` |
| `room_id` | 通话记录落入的会话（P2P 好友房 / GROUP 群会话） |
| `group_id` | 仅 GROUP 填，值等于 `room_id` |
| `initiator_user_id` / `callee_user_id` | 主叫 / 被叫（群聊 callee 为 NULL） |
| `call_type` | `AUDIO` / `VIDEO` |
| `status` | `RINGING` / `ACTIVE` / `ENDED` |
| `end_reason` | `COMPLETED/CANCELLED/REJECTED/MISSED/BUSY/FAILED/LOST` |
| `started_at` / `answered_at` / `ended_at` | 均为 `DATETIME(3)` |
| `duration_seconds` | 仅 `COMPLETED` 有意义 |
| `last_signal_at` | 收尾任务判据 |
| `state_version` | 事件 `reference_version` |

索引：`idx_pair_live(scope_type,callee_user_id,status)`、`idx_group_live(group_id,status)`、`idx_initiator(initiator_user_id,started_at)`、`idx_reap(status,last_signal_at)`。

### im_call_participant

主键 `(call_id, user_id)`；`role ∈ {CALLER,CALLEE,MEMBER}`，`state ∈ {INVITED,JOINED,LEFT,REJECTED,MISSED}`；二级索引 `idx_participant_user(user_id, call_id)` 支撑历史查询。

### im_call_active

主键 `user_id`，用于"一人一通"：创建会话时为所有参与者插入，主键冲突即 `CALL_BUSY`。
1v1 创建时同时锁主叫与被叫，天然阻止双向同时呼叫；群聊只锁发起者，成员加入时再尝试插锁。

### 存储分工

| 数据 | 位置 | 理由 |
| --- | --- | --- |
| 会话、参与者、结果 | MySQL | 需要事务与条件更新 |
| 限流计数、在线路由 | Redis | 高频、可丢 |
| 参与者快照 | 节点内存 | 候选信令热路径 |

---

## 5. 状态机

```mermaid
stateDiagram-v2
    [*] --> RINGING: 创建 / 首个 offer
    RINGING --> ACTIVE: answer / accept
    RINGING --> ENDED: reject / busy / 主叫挂断 / 45s 超时
    ACTIVE --> ENDED: 挂断 / 1v1 对方挂断 / 120s 静默
    ENDED --> [*]
```

`ImCallStatus#canTransitionTo` 是唯一合法性判定；写库时再叠加条件更新：

```sql
UPDATE im_call_session
SET status='ACTIVE', answered_at=COALESCE(answered_at, ?), state_version=state_version+1
WHERE call_id=? AND status='RINGING';
-- 受影响行数为 0：并发下已被接听或已结束，读取当前视图返回，不重复写事件与卡片
```

### 结束原因判定

| 场景 | reason |
| --- | --- |
| ACTIVE 状态下任一方挂断 | `COMPLETED` |
| RINGING 下主叫挂断 | `CANCELLED` |
| RINGING 下被叫拒接 | `REJECTED` |
| 响铃超过 `im.call.ringing-timeout-seconds` | `MISSED` |
| 目标已在别的通话 | `BUSY`（创建阶段直接拒绝） |
| 连接断开且无其他连接 | `LOST` |
| ACTIVE 静默超过 `im.call.active-silence-seconds` | `LOST` |

### 幂等

| 操作 | 幂等手段 |
| --- | --- |
| 创建 | `clientMutationId` 派生确定性 `callId`，重放返回同一会话 |
| 接听 | `WHERE status='RINGING'`；重复调用返回当前视图 |
| 挂断 | `WHERE status IN ('RINGING','ACTIVE')`；已 ENDED 直接返回 |
| 通话卡片 | `clientMessageId = UUID("call:{callId}")`，同通话只会有一条 |
| 事件 | `reference_id=callId`，候选信令不产生事件 |

---

## 6. 关键时序

### 6.1 1v1 视频通话

```mermaid
sequenceDiagram
    participant A as 主叫
    participant W as 后端
    participant B as 被叫
    A->>W: POST /im/v1/calls (P2P, VIDEO)
    W->>W: 好友校验 + 双人活跃锁
    W-->>A: CallView(RINGING, callId)
    W->>B: im_event CALL_INVITED（v2）/ 旧 WS offer 注入 callId
    A->>W: WS offer (callId)
    W->>B: WS offer（校验成员后转发）
    B->>W: POST /calls/{id}/accept
    W->>W: RINGING→ACTIVE
    B->>W: WS answer
    W->>A: WS answer
    A->>B: ICE candidate 直连（服务端只转发，节流不落库）
    B->>W: POST /calls/{id}/hangup
    W->>W: ACTIVE→ENDED, COMPLETED, duration
    W->>W: 写 type=9 卡片 + CALL_ENDED 事件
    W-->>A: CHAT 帧（旧 WS）+ CALL_ENDED（v2）
    W-->>B: 同上
```

### 6.2 群聊 mesh

```mermaid
sequenceDiagram
    participant H as 发起者
    participant W as 后端
    participant M as 群成员
    H->>W: POST /im/v1/calls (GROUP, groupId=roomId)
    W->>W: 群成员校验 + 仅锁发起者
    H->>W: WS offer（callMode=group）
    W->>W: 人数上限校验（默认 4）
    M->>W: WS offer + action=JOIN_GROUP_CALL
    W->>W: 加入参与者 + 尝试活跃锁
    Note over W: 群聊任一人挂断只 leave；无人留下才 ENDED
```

---

## 7. HTTP 接口

统一挂 `/im/v1/calls`，鉴权 `ImActors.requireCurrent()`，错误由 `ImExceptionHandler` 映射。

| 方法 | 路径 | 说明 | 授权 |
| --- | --- | --- | --- |
| GET | `/ice-servers` | STUN + 临时 TURN 凭证 | 登录 |
| POST | `/calls` | 创建（`scope/calleeUserId/groupId/callType/clientMutationId`） | 好友 / 群成员 |
| GET | `/calls/{callId}` | 详情 | 参与者 |
| POST | `/calls/{callId}/accept` | 接听 | 被叫 / 成员 |
| POST | `/calls/{callId}/reject` | 拒接 | 被叫 / 成员 |
| POST | `/calls/{callId}/hangup` | 挂断 | 参与者 |
| GET | `/calls/history?cursor=&limit=` | 本人历史（仅 ENDED） | 本人 |

> 注意：`/im/v1` 的响应体是**业务对象本身**，不套 `{code,msg,data}`。前端为此使用独立的 axios 实例（`src/services/callService.ts`），不复用旧 `request` 拦截器。
>
> 网关前置：前端 `API_ABSOLUTE_URL=/api`，因此浏览器请求为 `/api/im/v1/calls/*`。上线前需确认 Nacos 中 chat 服务的路由已放行 `/im/v1/**` 且不重写路径；若网关只暴露 `/devSphere/**`，需补一条 `/api/im/**` 路由。

### 错误码

| code | HTTP | retryable |
| --- | --- | --- |
| `CALL_NOT_FOUND` | 404 | false |
| `CALL_ACCESS_DENIED` | 403 | false |
| `CALL_STATE_CONFLICT` | 409 | false |
| `CALL_BUSY` | 409 | false |
| `CALL_SELF_INVITE` | 400 | false |
| `CALL_PARTICIPANT_LIMIT` | 400 | false |
| `CALL_DISABLED` | 503 | true |

---

## 8. 认证与授权

| 层 | 手段 |
| --- | --- |
| HTTP 身份 | `SecurityUser` → `ImActors.requireCurrent()` |
| WS 身份 | `channel.attr(USER_ID_KEY)`；报文 `senderId` 必须一致，否则丢弃并告警 |
| 会话级 | P2P 校验 `dev_sphere_room_friend.status=0` 且 `relationship_status=ACTIVE`；GROUP 走 `ImAccessPolicy.requireSendableRoom` |
| 信令级 | 类型白名单；非参与者只能发 `offer`/`new_member`（群聊加入）；其余一律 `CALL_ACCESS_DENIED` |
| 报文级 | `data` ≤ 64KB；`callId` 必须为十进制 |
| 频率 | 10 秒 30 条 / 1 分钟 300 条；Redis 故障 fail-open |
| 展示信息 | 事件载荷以服务端用户资料为准，前端 `senderUserInfo` 仅作即时渲染兜底 |

---

## 9. 消息类型编号统一

| type | 语义 | 谁可写 |
| --- | --- | --- |
| 1 | 文本 | 客户端 |
| 2 | 撤回（历史） | 服务端 |
| 3 | 图片 | 客户端 |
| 4 | 语音（历史，未上线） | — |
| 5 | 视频（历史，未上线） | — |
| 6 | 文件 | 客户端 |
| 7 | 群通话邀请（content 为 JSON） | 客户端 |
| 8 | 语音通话记录卡片 | **仅服务端** |
| 9 | 视频通话记录卡片 | **仅服务端** |

- `ImProtocolCodec#parseSendMessage` 拒绝客户端发送 `CALL_AUDIO/CALL_VIDEO`；服务端走 `parseServerSendMessage`。
- 旧 WS `sendMessage` 对 `messageType ∈ {8,9}` 直接回错误，防止伪造通话记录。
- 前端 `MessageContentType` 已修正为 `FILE=6 / GROUP_CALL_INVITE=7 / VOICE_CALL=8 / VIDEO_CALL=9`。
- 历史错标消息不回刷；如需修复，见 §13 的可选脚本。

---

## 10. 一致性、并发与性能

**一致性**

- 会话结束、参与者状态、活跃锁清理、事件写入在同一事务内完成。
- 通话卡片写入失败只记告警，不阻断会话收尾（卡片可由 `callId` 重放补齐）。
- 事件写入失败按用户隔离，单用户失败不影响整体迁移。

**并发**

| 场景 | 处理 |
| --- | --- |
| 双向同时呼叫 | `im_call_active` 主键冲突 → `CALL_BUSY` |
| 重复接听 | 条件更新，第二个请求读当前视图返回 |
| 重复挂断 | 已 ENDED 直接返回，不重复写卡片 |
| 多节点同时收尾 | `WHERE status IN (...)` 抢占，受影响行数为 0 即放弃 |
| 同一通话重复建卡 | 派生固定 `clientMessageId` + 唯一约束 |

**性能**

- 候选信令：O(1) 内存校验 + 一次定向投递，节流 5 秒最多一次 `last_signal_at` 更新。
- 落库信令：O(1) 主键条件更新。
- 历史查询：`(user_id, call_id)` 索引取本人记录，按 `ended_at` 排序，代价与个人通话条数线性相关。
- 瓶颈在群聊 mesh 的 O(n²) 连接；以 `im.call.max-group-participants=4` 硬性拒绝超员。

---

## 11. 配置项

全部走 `@Value` 默认值，无需改 yml 即可运行；生产建议写入 Nacos `specialConfiguration.yaml`。

| 配置 | 默认 | 说明 |
| --- | --- | --- |
| `im.call.enabled` | `true` | 关闭后信令回退为原透传，HTTP 返回 `CALL_DISABLED` |
| `im.call.max-group-participants` | `4` | 群聊 mesh 上限 |
| `im.call.ringing-timeout-seconds` | `45` | 响铃超时 |
| `im.call.active-silence-seconds` | `120` | 活跃静默超时 |
| `im.call.reap-ms` | `5000` | 收尾任务周期 |
| `im.call.reap-initial-ms` | `15000` | 收尾任务首次延迟 |
| `im.call.stun-servers` | `stun:stun.l.google.com:19302` | 逗号分隔 |
| `im.call.turn-urls` | 空 | 逗号分隔；为空则不下发 TURN |
| `im.call.turn-secret` | 空 | coturn `static-auth-secret`；为空则降级仅 STUN |
| `im.call.turn-ttl-seconds` | `600` | 临时凭证有效期 |

---

## 12. 部署与运维

### 12.1 coturn

```bash
cd deploy/call
cp coturn.conf.example coturn.conf   # 替换 static-auth-secret
docker compose -f docker-compose.coturn.yml up -d
```

必需放行端口：

| 端口 | 协议 | 用途 |
| --- | --- | --- |
| 3478 | UDP + TCP | STUN / TURN |
| 5349 | TCP | TURN over TLS |
| 49160-49200 | UDP | 中继端口段（与 `min-port/max-port` 一致） |

NAT 部署必须设置 `external-ip=公网IP/私网IP`，否则返回私网候选导致连不通。

### 12.2 上线顺序

1. 执行 `V010__call_tables.sql`（新增表，无停写要求）。
2. 部署后端（`im.call.enabled=false` 可先关闭，验证其余功能无回归）。
3. 部署 coturn，配置 `im.call.turn-*`，重启后端。
4. 打开 `im.call.enabled=true`，灰度验证 1v1。
5. 放开群聊使用（≤4 人）。

### 12.3 排障清单

| 现象 | 排查点 |
| --- | --- |
| 完全无法接通 | `GET /ice-servers` 是否返回 TURN；`external-ip`、中继端口、安全组 |
| 只在企业网失败 | 5349/TCP 是否放行；是否强制 `iceTransportPolicy=relay` |
| 通话结束无卡片 | 看 `call record card write failed` 告警；确认 `dev_sphere_message_*` 可写 |
| 会话长期 RINGING | 收尾任务是否启用；`im_call_session.last_signal_at` 是否仍更新 |
| 误判掉线 | 多节点在线检查 `userLocationService.getNode(uid)` |
| 大量 `CALL_BUSY` | `im_call_active` 残留行（异常退出且未收尾） |

**监控建议**：`RINGING` 滞留数、`ACTIVE` 超 1 小时数、`im_call_active` 行数、`im_event` 中 `CALL_*` 的 PENDING 堆积、`websocketExecutor` 队列深度。

---

## 13. 存量数据修复（可选，不自动执行）

先 dry-run 确认范围，再分批执行：

```sql
-- 1) 视频通话被落成"文件消息"（旧前端 VIDEO_CALL=6）
SELECT room_id, id, content, create_time
FROM dev_sphere_message_2
WHERE type = 6 AND content LIKE '%发起视频通话%';

-- 2) 语音通话被落成"文本消息"
SELECT room_id, id, content, create_time
FROM dev_sphere_message_2
WHERE type = 1 AND content LIKE '%发起语音通话%';
```

确认后再按时间窗与房间范围批量改为 8/9 并同步 `body_json.kind`；不要无条件全表更新（会误改真实文件/语音消息）。

---

## 14. 开发优先级（已完成顺序）

1. **P0 数据与协议**：V010 迁移、领域枚举、`8/9` 类型号、错误码与 `CALL_*` 事件。
2. **P0 会话与信令闭环**：状态机 + 旧 WS 接线 + 通话卡片。
3. **P1 可靠性**：超时收尾、断线收尾、多端推送、历史分页、错误码映射。
4. **P1 连通性**：coturn 模板与 ICE 凭证。
5. **P2 前端收敛**：类型号、callId 上报、ICE 拉取、气泡渲染。
6. **P2 文档与验收**：契约同步、设计文档。

---

## 15. 关键技术约束

- 不引入 SFU / 云 RTC；群聊上限默认 4 人，超限服务端拒绝。
- 不新增 Java 依赖、不新起独立服务；业务代码限定在 `devSphere-chat-server` 的 `com.shutu.im`。
- 新表不进入分片规则，使用默认数据源。
- SDP/ICE 含 IP 信息，**禁止**写入日志或审计表；只记录类型、大小、耗时。
- 信令处理不得阻塞 Netty event loop。
- 历史错标消息不做自动回刷。

---

## 16. 风险与缓解

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 通话风暴挤占聊天线程池 | 聊天延迟上升 | 候选内存快路径、按用户限流、`websocketExecutor` 队列监控 |
| coturn 端口/证书配置错误 | 对称 NAT 建立失败 | `/ice-servers` 健康检查、`relay` 兜底开关、端口矩阵文档 |
| 群聊 mesh O(n²) | 4 人以上卡顿 | 服务端人数上限 + 前端提示；后续切 SFU 只需替换媒体层 |
| 多节点并发建会话 | 双振铃 | 活跃锁主键 + 条件更新 |
| `senderUserInfo` 伪造 | 来电显示被冒充 | 后端以服务端资料下发事件；报文身份必须与连接一致 |
| 通话卡片写失败 | 无记录 | 与结束同事务、失败告警、按 `callId` 可重放 |
| `im_event` 序号膨胀 | 同步压力 | 仅关键状态写事件，候选不写 |

---

## 17. 验收清单

| 项 | 判定 |
| --- | --- |
| 1v1 语音/视频可接通 | 双方 `CallModal` 显示远程画面/声音，`im_call_session.status=ACTIVE` |
| 历史可查 | `GET /calls/history` 返回该通记录，`endReason/durationSeconds` 正确 |
| 卡片只一条 | 同一通话在消息表只有一条 `type=8/9` |
| 未接来电 | 主叫 45 秒不接，会话 `MISSED` 且出现卡片 |
| 忙线 | 被叫通话中，另一次创建返回 `CALL_BUSY` |
| 越权 | 非参与者接听/挂断/查询 → `CALL_ACCESS_DENIED` |
| 伪造信令 | 报文 `senderId` 与连接身份不符 → 丢弃并告警 |
| 断线收尾 | 强杀客户端，另一侧在数秒内结束并落卡片 |
| TURN | 强制 `iceTransportPolicy=relay` 仍可接通 |
| 群聊上限 | 第 5 人加入返回 `CALL_PARTICIPANT_LIMIT` |

自动化覆盖：

- `ImCallSignalCodecTest`（7 项）：解析、伪造、白名单、超大报文、callId 注入。
- `ImCallIceServiceTest`（3 项）：凭证签名、降级、空配置。
- `ImCallStateMachineTest`（8 项）：迁移合法性、结束令牌、作用域解析。
- `ImCallServiceIT`（9 项，Testcontainers MySQL）：生命周期、幂等、拒接、忙线、越权、历史分页、信令链路、超时收尾、单卡片。
