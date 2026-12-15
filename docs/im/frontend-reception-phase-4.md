# 前端联调说明：公开接待（阶段四）

## 认证与 ID

- 所有接口需桌面会话 Bearer Token；**不做匿名访客**。
- `sessionId` / `roomId` / `receptionPointId` / `stateVersion` / `eventSeq` 一律当**字符串**，禁止 `Number`。

## 建议调用顺序

1. `GET /im/v1/reception-points` → 选点  
2. `POST /im/v1/reception-sessions`（`clientMutationId`）→ 得 `sessionId`+`roomId`  
3. 订阅 WS v2；同时可 `GET /im/v1/sync/user-events` / room events 补偿  
4. 坐席：`PATCH /im/v1/reception-agents/me/status` → `AVAILABLE`  
5. `POST .../claim`（带 `expectedVersion`）  
6. 用既有 `POST /im/v1/messages` 在 `roomId` 收发  
7. `pause` / `resume` / `release` / `assign` / `close` / `reopen`

## 事件合并

- 去重：`eventId`  
- 缺口：`(scope, scopeId, eventSeq)`  
- 接待状态：只接受更高 `stateVersion`  
- `MESSAGE_ACK stage=PERSISTED` ≠ 坐席已读/已接待  

## 错误处理

| code | 前端动作 |
|---|---|
| `RECEPTION_CLOSED` / `QUEUE_FULL` | 提示不可进入 |
| `SESSION_VERSION_CONFLICT` | 拉详情后重试 |
| `IDEMPOTENCY_CONFLICT` | 换新 `clientMutationId` |
| `AGENT_CAPACITY_EXCEEDED` | 提示容量满 |
| `ROOM_ACCESS_DENIED` | 停止读历史/附件 |

## 示例：创建会话

请求：

```json
{
  "receptionPointId": "1234567890123456789",
  "subject": "无法登录",
  "clientMutationId": "7c9e6679-7425-40de-944b-e07fc1f90ae7"
}
```

成功响应关键字段：`sessionId`、`roomId`、`status=WAITING`、`stateVersion`、`queuePosition`。

关闭/排队满示例错误：

```json
{ "code": "QUEUE_FULL", "message": "queue full", "retryable": false }
```

## 已知限制

- 无匿名；无营业时段日历（仅点状态 OPEN/CLOSED/PAUSED）。  
- 真实双节点 / Redis 真故障以服务端报告「未验证」为准，客户端仍须支持增量补偿。  
