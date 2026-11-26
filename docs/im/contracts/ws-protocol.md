# IM WebSocket Protocol v2

**状态：已冻结契约，待业务实现（阶段一）。** 当前仓库无对外可调用的 v2 路由处理器。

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
