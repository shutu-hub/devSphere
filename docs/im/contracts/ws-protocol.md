# IM WebSocket Protocol v2

**状态：契约 version=2 冻结；阶段三已实现 v2 帧分流、PERSISTED ACK、多连接租约与事件投递。**
`PING/PONG` 不得单独证明 Token/会话有效。

- 传输路径（规划）：`/ws`（Netty），外部前缀以网关为准。
- 帧版本字段：`version=2`（与 HTTP `/im/v1` 路径版本独立）。
- 时间：ISO-8601 UTC（`Instant.toString()`）。
- 空值：省略或 `null`；不要用 `""` 表示缺失 ID。
- 全部 ID：字符串。

## 帧结构

```json
{
  "version": 2,
  "requestId": "req-uuid",
  "type": "MESSAGE_SEND",
  "eventId": null,
  "scope": null,
  "scopeId": null,
  "eventSeq": null,
  "data": {},
  "error": null
}
```

事件帧带 `eventId/scope/scopeId/eventSeq`；错误帧 `type=ERROR` 且填充 `error`。

## 标识

| 字段 | 用途 |
| --- | --- |
| clientMessageId | 发送重试幂等；范围 `(roomId, fromUserId, clientMessageId)` |
| messageId | 规范消息 ID（十进制字符串，对应 `server_msg_id`） |
| messageSeq | 房间内顺序 |
| eventId | 事件去重 |
| eventSeq | 范围（ROOM/USER）内同步顺序 |
| clientMutationId | 非发送写操作幂等；范围 `(actorUserId, clientMutationId)`，默认 30 天 |

正文冲突：同幂等键不同 payload → `IDEMPOTENCY_CONFLICT`。

## MESSAGE_SEND → MESSAGE_ACK

`stage=PERSISTED` **只表示数据库提交成功**，不表示对方在线、已接收或已读。

见 `examples/ws-message-send-ack.json`。

## 事件

至少：`MESSAGE_CREATED`、`MESSAGE_RECALLED`、`MESSAGE_READ`、`CONVERSATION_UPDATED`、`MEMBERSHIP_CHANGED`、`GROUP_PROFILE_CHANGED`、`CONTACT_REQUEST_*`、`RELATIONSHIP_CHANGED`、`SESSION_REVOKED`。

阶段四接待事件（仍走 WS v2 / `im_event`，可用 USER/ROOM 增量补偿）：

- `RECEPTION_SESSION_CREATED` / `QUEUED` / `ASSIGNED` / `RELEASED` / `TRANSFERRED` / `PAUSED` / `RESUMED` / `CLOSED` / `REOPENED`
- `RECEPTION_AGENT_STATUS_CHANGED` / `RECEPTION_QUEUE_UPDATED` / `RECEPTION_POINT_UPDATED`
- `RECEPTION_AUDIT_RECORDED`（可选；审计默认以 HTTP 为准）

接待事件 `data` 至少含：`sessionId`、`roomId`（已绑定）、`status`、`stateVersion`、`actorUserId`、`occurredAt`。以 `eventId` 去重，以 `stateVersion` 合并状态（旧事件不得覆盖新状态）。`REOPENED` 动作结果持久化为 `WAITING`。

客户端按 `messageVersion` 合并；旧创建事件不能覆盖更高版本撤回。

## 错误

```json
{
  "code": "ROOM_ACCESS_DENIED",
  "message": "当前无法访问该会话",
  "requestId": "req-uuid",
  "retryable": false
}
```

完整枚举见 Java `ImErrorCode`。

## 与旧 WS 关系

| 旧 | 新 |
| --- | --- |
| 数字 messageType / data 字符串 | `kind` 字符串 + 对象 body |
| XADD 后即 ACK | 仅 DB 提交后 `PERSISTED` |
| 单连接位置 | 多设备租约（阶段三） |

切换期：旧入口可适配到新命令服务；阶段一不切换生产入口。

## 旧 WS RTC_SIGNAL 通话信令（type=10）

音视频通话的信令仍走**旧 WS 通道**（`type=10`），媒体走浏览器原生 WebRTC P2P，服务端不中转媒体。
后端把它从"纯透传"升级为"身份校验 + 会话状态机 + 落库"，帧结构保持不变，前端无感。

### 请求 / 转发帧

```json
{
  "type": 10,
  "userId": "2002",
  "data": "{\"type\":\"offer\",\"payload\":{...},\"callId\":\"1234567890\",\"senderId\":2001,\"senderUserInfo\":{\"id\":2001,\"name\":\"A\",\"avatar\":\"...\",\"callType\":\"video\",\"callMode\":\"p2p\",\"groupId\":null,\"action\":null}}"
}
```

| 字段 | 说明 |
| --- | --- |
| `type` | 固定 `10`（`WSReqTypeEnum.RTC_SIGNAL`） |
| `userId` | 目标用户；必须非空且不等于发送者 |
| `data` | JSON **字符串**；服务端解析后原样（附加 `callId`）转发给目标 |
| `data.type` | 白名单：`offer` / `answer` / `candidate` / `hangup` / `reject` / `busy` / `new_member` |
| `data.senderId` | 必须与连接认证身份一致，否则丢弃并告警（防伪造） |
| `data.callId` | 十进制字符串；缺省时服务端按用户对/群 ID 解析活跃会话或新建，并注入回传 |
| `data.senderUserInfo` | 仅作展示用途；后端事件以服务端资料为准 |
| `data.senderUserInfo.callMode` | `p2p` / `group` |
| `data.senderUserInfo.groupId` | 群聊通话必填，值为会话 ID（= roomId） |
| `data.senderUserInfo.action` | `JOIN_GROUP_CALL` 表示群成员请求加入 |

### 服务端处理规则

1. 报文 ≤ 64KB；按用户 10 秒 30 条、1 分钟 300 条限流（Redis 故障时放行）。
2. `candidate` 走内存快路径，只做成员校验与节流 `last_signal_at`，不落库。
3. `offer/answer/hangup/reject/busy` 进入状态机：`RINGING → ACTIVE → ENDED`，条件更新保证幂等。
4. 一人同时只能有一通活跃通话（`im_call_active` 主键），冲突返回 `CALL_BUSY`。
5. 1v1 中任一方 `hangup` 即结束；群聊需无人留下才结束。
6. 会话结束时服务端写一条 `type=8/9` 的通话记录卡片消息（`content` 见 `examples/message-kinds.json` 的 `callRecordTokens`）。
7. 处理不得阻塞 Netty event loop，统一投递到 `websocketExecutor`。

### 通话事件（WS v2 / im_event，USER scope）

`CALL_INVITED`、`CALL_ACCEPTED`、`CALL_REJECTED`、`CALL_ENDED`、`CALL_PARTICIPANT_JOINED`、`CALL_PARTICIPANT_LEFT`。

`data` 至少含：`callId`、`scope`、`roomId`、`groupId`、`callType`、`status`、`initiatorUserId`、`calleeUserId`、`endReason`、`durationSeconds`。
以 `reference_id=callId` + `event_type` 幂等，候选信令不产生事件。

### 通话相关错误码

| code | HTTP | 含义 |
| --- | --- | --- |
| `CALL_NOT_FOUND` | 404 | 会话不存在 |
| `CALL_ACCESS_DENIED` | 403 | 非参与者或身份伪造 |
| `CALL_STATE_CONFLICT` | 409 | 状态迁移非法 |
| `CALL_BUSY` | 409 | 任一方已在通话中 |
| `CALL_SELF_INVITE` | 400 | 呼叫自己 |
| `CALL_PARTICIPANT_LIMIT` | 400 | 群聊 mesh 人数超限 |
| `CALL_DISABLED` | 503 | `im.call.enabled=false` |
