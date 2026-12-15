# 音视频通话前端对接文档

- 面向读者：前端 / Electron 客户端开发。
- 后端实现：`devSphere-chat-server` 的 `com.shutu.im`（设计与运维见 `call-backend-design.md`）。
- 媒体方案：浏览器原生 WebRTC **P2P**，可选 **coturn** 中继；群聊为 mesh，上限 4 人。
- 状态：后端已实现并通过单元测试与 Testcontainers 集成测试。

---

## 0. 一句话说明

> 信令仍走**旧 WS `type=10`**（不需要 v2 客户端），但服务端现在会**校验身份、管会话状态、落通话记录**；
> 前端需要额外做三件事：**拉 ICE 配置、带 `callId`、结束时调 HTTP 上报**。

---

## 1. 前置约定

| 项 | 值 |
| --- | --- |
| HTTP 前缀 | `/im/v1`（前端经 Vite 代理 `/api` → 网关，最终 `/api/im/v1/...`） |
| WS 连接 | 既有 `/ws`（`WSReqType.RTC_SIGNAL = 10`），路径不变 |
| 鉴权头 | `Authorization: <token>` 与 `access_token: <token>`（与既有 `request.ts` 一致） |
| 响应体 | **裸业务对象**，不套 `{code,msg,data}`，因此不能复用旧 `request` 拦截器 |
| ID 类型 | 全部字符串（`callId`、`userId`、`roomId`、`groupId`） |
| 时间 | ISO-8601 UTC 字符串 |

> 已提供 `src/services/callService.ts`（独立 axios 实例），直接使用即可，无需改旧 request 封装。

---

## 2. 快速接入（5 步）

### 步骤 1：通话前拉 ICE 配置并缓存

```ts
import { callService } from '@/services/callService'

let iceConfig: RTCConfiguration = { iceServers: [{ urls: 'stun:stun.l.google.com:19302' }] }
let iceExpiresAt = 0

async function ensureIceServers() {
  if (Date.now() < iceExpiresAt) return
  try {
    const cfg = await callService.iceServers()
    if (cfg?.iceServers?.length) {
      iceConfig = { ...iceConfig, iceServers: cfg.iceServers }
      // 提前 60s 过期，避免临时凭证临界失效
      iceExpiresAt = Date.now() + Math.max((cfg.ttlSeconds ?? 600) - 60, 30) * 1000
    }
  } catch (e) {
    console.warn('[call] ICE 拉取失败，降级公共 STUN', e)
    iceExpiresAt = Date.now() + 60_000
  }
}
```

### 步骤 2：发起通话（先建会话，再发 offer）

```ts
const call = await callService.create({
  scope: 'P2P',                       // P2P | GROUP
  calleeUserId: String(targetUserId), // P2P 必填
  callType: 'VIDEO',                  // AUDIO | VIDEO
  clientMutationId: newClientMutationId() // 重试幂等，相同值返回同一 callId
})
callStore.setCurrentCallId(call.callId)
// 然后正常 createOffer / setLocalDescription / 发 WS offer（信令里带 callId）
```

> 群聊：`{ scope: 'GROUP', groupId: String(roomId), callType }`，不传 `calleeUserId`。

### 步骤 3：来电时接听（HTTP + 信令都要做）

```ts
// 1) 从收到的 WS 信令里取 callId（服务端会注入）
const callId = String(signal.callId)

// 2) 先上报接听（RINGING → ACTIVE），再回 answer
await callService.accept(callId)
await pc.setRemoteDescription(offer)
const answer = await pc.createAnswer()
await pc.setLocalDescription(answer)
ws.send({ type: WSReqType.RTC_SIGNAL, userId: callerId, data: JSON.stringify({ type: 'answer', payload: answer, callId }) })
```

> 只发 WS `answer` 也能激活会话（服务端兜底），但显式 `accept` 能更早拿到确定状态、更早落 `CALL_ACCEPTED`。

### 步骤 4：挂断 / 拒接（HTTP 决定结束原因）

```ts
// 挂断
await callService.hangup(callId)      // ACTIVE → COMPLETED；RINGING 主叫 → CANCELLED
// 拒接
await callService.reject(callId)      // → REJECTED
// 同时仍要发 WS hangup/reject，让对端立刻停画面
```

> **只发 WS 也能结束**（服务端会处理），但 HTTP 上报能保证结束原因、时长与未接来电准确，并立即返回最终 `CallView`。

### 步骤 5：渲染通话记录卡片

服务端在会话结束时写入一条消息：

| 消息 `type` | 含义 |
| --- | --- |
| `8` | 语音通话记录 |
| `9` | 视频通话记录 |

`content` 是固定令牌，直接映射文案：

| content | 文案（本人视角 / 对方视角） |
| --- | --- |
| `DURATION:MM:SS` | `通话时长 02:13` |
| `CANCELLED` | `已取消` / `对方已取消` |
| `REJECTED` | `已拒绝` / `对方已拒绝` |
| `MISSED` | `未接来电` / `对方未接听` |
| `BUSY` | `对方忙线` / `忙线未接` |
| `FAILED` | `通话失败` |
| `LOST` | `连接已中断` |

---

## 3. HTTP 接口

### 3.1 获取 ICE 配置

`GET /im/v1/calls/ice-servers`

```json
{
  "iceServers": [
    { "urls": ["stun:stun.l.google.com:19302"] },
    {
      "urls": ["turn:turn.example.com:3478?transport=udp", "turns:turn.example.com:5349"],
      "username": "1765432100:1001",
      "credential": "Base64(HMAC-SHA1)"
    }
  ],
  "ttlSeconds": 600
}
```

- 未配置 coturn 时只返回 STUN 项，可直接使用。
- `credential` 是**临时**凭证，过期后需重新拉取；建议按 `ttlSeconds - 60` 缓存。
- 同一份配置可给多个 `RTCPeerConnection` 复用。

### 3.2 创建通话

`POST /im/v1/calls`

```json
{ "scope": "P2P", "calleeUserId": "1002", "callType": "AUDIO", "clientMutationId": "uuid" }
```

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `scope` | 是 | `P2P` / `GROUP` |
| `calleeUserId` | P2P 必填 | 被叫用户 ID |
| `groupId` | GROUP 必填 | 群会话 ID（= roomId） |
| `callType` | 是 | `AUDIO` / `VIDEO` |
| `clientMutationId` | 建议 | UUID；相同值重放返回同一 `callId`，不会重复建会话 |

**幂等**：同 `clientMutationId` 重复调用返回同一 `callId`，参与者不会重复插入。

### 3.3 查询通话详情

`GET /im/v1/calls/{callId}` → `CallView`（见 §3.7）。仅参与者可读，否则 `CALL_ACCESS_DENIED`。

### 3.4 接听 / 拒接 / 挂断

| 方法 | 路径 | 幂等行为 |
| --- | --- | --- |
| POST | `/im/v1/calls/{callId}/accept` | 重复调用返回当前视图，不重复写事件 |
| POST | `/im/v1/calls/{callId}/reject` | body 可选 `{ "reason": "REJECTED" }` |
| POST | `/im/v1/calls/{callId}/hangup` | 已结束时直接返回当前视图 |

`accept` 请求体可为空 `{}`；三个接口都返回最新 `CallView`。

### 3.5 通话历史

`GET /im/v1/calls/history?cursor=&limit=30`

```json
{
  "items": [ { "callId": "...", "callType": "VIDEO", "status": "ENDED", "endReason": "COMPLETED", "durationSeconds": 133, "...": "..." } ],
  "nextCursor": "xxx",
  "hasMore": true,
  "upperBound": null
}
```

- 只能查**本人参与**且**已结束**的通话。
- `nextCursor` 为 `null` 表示到底；游标 7 天有效，过期返回 `INVALID_CURSOR`（需重新从第一页拉）。
- 游标与 `userId` 绑定，换账号必须丢弃旧游标。

### 3.6 错误响应

```json
{ "code": "CALL_BUSY", "message": "user is in another call", "requestId": "xxx", "retryable": false }
```

| code | HTTP | 前端处理建议 |
| --- | --- | --- |
| `CALL_BUSY` | 409 | 提示「对方正在通话中」，回到 idle |
| `CALL_NOT_FOUND` | 404 | 会话已不存在，清理本地状态 |
| `CALL_ACCESS_DENIED` | 403 | 非参与者，直接退出通话 UI |
| `CALL_STATE_CONFLICT` | 409 | 状态已变化，重新 `GET` 详情后刷新 UI |
| `CALL_SELF_INVITE` | 400 | 不允许呼叫自己（前端提前拦截更好） |
| `CALL_PARTICIPANT_LIMIT` | 400 | 群聊已满（默认 4 人） |
| `CALL_DISABLED` | 503 | 后端关闭了通话（`retryable=true`，可稍后重试） |
| `RATE_LIMITED` | 429 | 信令过密，退避后重试 |
| `AUTH_REQUIRED` | 401 | 跳登录 |

### 3.7 CallView 结构

```ts
interface CallView {
  callId: string
  scope: 'P2P' | 'GROUP'
  roomId: string
  groupId?: string
  callType: 'AUDIO' | 'VIDEO'
  status: 'RINGING' | 'ACTIVE' | 'ENDED'
  endReason?: 'COMPLETED' | 'CANCELLED' | 'REJECTED' | 'MISSED' | 'BUSY' | 'FAILED' | 'LOST'
  initiatorUserId: string
  calleeUserId?: string
  durationSeconds?: number      // 仅 COMPLETED 有意义
  startedAt: string
  answeredAt?: string
  endedAt?: string
  participants: Array<{
    userId: string
    role: 'CALLER' | 'CALLEE' | 'MEMBER'
    state: 'INVITED' | 'JOINED' | 'LEFT' | 'REJECTED' | 'MISSED'
    joinedAt?: string
    leftAt?: string
  }>
}
```

---

## 4. WS 信令协议（type = 10）

### 4.1 帧结构

```json
{
  "type": 10,
  "userId": "1002",
  "data": "{\"type\":\"offer\",\"payload\":{...},\"callId\":\"1234567890\",\"senderId\":1001,\"senderUserInfo\":{\"id\":1001,\"name\":\"张三\",\"avatar\":\"...\",\"callType\":\"video\",\"callMode\":\"p2p\"}}"
}
```

- `data` 是 **JSON 字符串**（保持现状，不要改成对象）。
- `userId` 是**目标用户**，不能是自己。
- `callId` 可省略：首次 `offer` 不带时，服务端会按「用户对 / 群 ID」找到或新建会话，并**注入回传**。

### 4.2 信令类型白名单

| `data.type` | 用途 | 服务端是否落库 |
| --- | --- | --- |
| `offer` | 主叫发起 / 群成员加入 | 是（首次会建会话） |
| `answer` | 被叫接听 | 是（RINGING → ACTIVE） |
| `candidate` | ICE 候选 | 否（内存快路径 + 节流） |
| `hangup` | 挂断 | 是（1v1 任一方即结束） |
| `reject` | 拒接 | 是 |
| `busy` | 忙线 | 是 |
| `new_member` | 群聊新成员广播 | 否 |

> 未列入的类型会被丢弃（`VALIDATION_FAILED`）。

### 4.3 服务端强校验（前端需知）

| 规则 | 后果 |
| --- | --- |
| `data.senderId` 必须等于连接认证身份 | 不符 → 丢弃 + 告警 |
| `data` ≤ 64KB | 超限 → 丢弃 |
| 只允许参与者收发 | 非参与者发 `answer/hangup/reject/busy/candidate` → `CALL_ACCESS_DENIED`（群聊 `offer` 例外，用于加入） |
| 限流 10 秒 30 条 / 1 分钟 300 条 | 超出 → 丢弃 |
| 一人同时一通 | 第二通 → `CALL_BUSY` |

> 被丢弃的信令**不会回错误帧**（旧通道无错误通道），前端需依赖 45 秒超时兜底。

### 4.4 群聊加入流程

```ts
// 成员加入：offer 带 action = JOIN_GROUP_CALL
const senderUserInfo = { id, name, avatar, callType, callMode: 'group', groupId: roomId, action: 'JOIN_GROUP_CALL' }
```

- 发起者已建会话（`scope=GROUP`, `groupId=roomId`）。
- 成员加入时服务端校验人数上限（默认 4），超限立即拒绝，不会转发。
- 群聊中任一人 `hangup` 只把自己置为 `LEFT`；**所有人离开**才结束会话并落卡片。

---

## 5. 消息类型与卡片渲染

### 5.1 当前编号（与后端一致）

```ts
export const MessageContentType = {
  TEXT: 1,
  IMAGE: 3,
  FILE: 6,                 // 注意：不是 4
  GROUP_CALL_INVITE: 7,
  VOICE_CALL: 8,           // 仅服务端写入
  VIDEO_CALL: 9            // 仅服务端写入
} as const
```

### 5.2 渲染建议

```ts
const isCallRecord = (msg) =>
  msg.messageType === 8 || msg.messageType === 9 ||
  ['CANCELLED', 'REJECTED', 'MISSED', 'BUSY', 'FAILED', 'LOST'].includes(msg.content) ||
  (typeof msg.content === 'string' && msg.content.startsWith('DURATION:'))

const formatCallText = (msg, currentUserId) => {
  const isSelf = String(msg.senderId) === String(currentUserId)
  if (msg.content === 'CANCELLED') return isSelf ? '已取消' : '对方已取消'
  if (msg.content === 'REJECTED') return isSelf ? '已拒绝' : '对方已拒绝'
  if (msg.content === 'MISSED') return isSelf ? '未接来电' : '对方未接听'
  if (msg.content === 'BUSY') return isSelf ? '对方忙线' : '忙线未接'
  if (msg.content === 'FAILED') return '通话失败'
  if (msg.content === 'LOST') return '连接已中断'
  if (msg.content.startsWith('DURATION:')) {
    const parts = msg.content.split(':')          // 3 段 = MM:SS，4 段 = HH:MM:SS
    return '通话时长 ' + (parts.length >= 4 ? `${parts[1]}:${parts[2]}:${parts[3]}` : `${parts[1]}:${parts[2]}`)
  }
  return msg.content
}
```

### 5.3 三条硬性约定

1. **不要**再用 `type=5/6` 发通话消息——`5` 是视频消息、`6` 是文件，会把数据写坏。
2. **不要**在发起通话时自己插一条「发起视频通话」气泡——服务端结束时会写唯一一条记录卡片，否则会出现「发起 + 结束」双气泡。
3. **不要**尝试发送 `type=8/9`——客户端发送会被拒绝并回错误帧。

### 5.4 群聊邀请卡片的历史兼容（重要）

群邀请消息（`type=7`）落库时会退化为文本类型，从服务端拉回历史时 `messageType` 可能是 `1`，但 `content` 仍是 JSON。判断时两者都要兼容：

```ts
const isGroupCallInvite = (msg) =>
  msg.messageType === 7 ||
  (typeof msg.content === 'string' && msg.content.includes('"GROUP_CALL_INVITE"'))
```

---

## 6. 状态与超时

### 6.1 服务端权威状态

```
RINGING ──accept/answer──▶ ACTIVE ──hangup──▶ ENDED
   │
   └──reject/busy/主叫取消/45s 超时──▶ ENDED
```

| 触发 | 结果 |
| --- | --- |
| 响铃超过 45 秒无人接听 | `MISSED`，落「未接来电」卡片 |
| ACTIVE 状态 120 秒无任何信令 | `LOST` |
| 客户端 WS 断开且无其他连接 | `LOST`（1v1）/ 仅自己 `LEFT`（群聊） |

### 6.2 前端本地超时

现有 `callStore` 是 60 秒，**比后端 45 秒长**。建议改为 45 秒，超时后主动调 `callService.hangup(callId)` 再 `reset()`，避免 UI 显示「呼叫中」而服务端已判 `MISSED`。

### 6.3 状态同步建议

- 以 HTTP 返回的 `CallView` 为准，本地只做乐观渲染。
- 收到 WS `reject/busy/hangup` 后，可再 `GET /calls/{callId}` 校准结束原因。
- 断线重连后若本地仍在 `calling/connected`，先 `GET /calls/{callId}`：`ENDED` 则直接清理 UI。

---

## 7. 降级与容错

| 场景 | 行为 |
| --- | --- |
| `ice-servers` 拉取失败 | 用公共 STUN 继续，不影响 1v1 同网段 |
| `POST /calls` 失败 | 仍可直接发 WS `offer`，服务端会隐式建会话并落卡片（`callId` 由服务端生成） |
| `accept/hangup` HTTP 失败 | 仍发 WS 信令，服务端会兜底处理；卡片与原因可能延后 |
| 后端 `im.call.enabled=false` | 信令回退为原透传，HTTP 返回 `CALL_DISABLED` |

---

## 8. 本次已改动的前端文件（对接落点）

| 文件 | 改动 |
| --- | --- |
| `src/services/callService.ts` | **新增**：独立 axios 实例 + 7 个接口封装 + `newClientMutationId()` |
| `src/services/WebRTCService.ts` | 新增 `ensureIceServers()` / `createServerCall()`；`sendSignal` 带 `callId`；`handleSignal` 提取 `callId`；accept/reject/hangup 上报 HTTP；删除发起时的重复气泡 |
| `src/stores/callStore.ts` | 新增 `currentCallId`、`endReason` 与 setter，`reset()` 一并清理 |
| `src/services/chatService.ts` | `MessageContentType` 修正为 `1/3/6/7/8/9` |
| `src/components/chat/ChatBox.vue` | 通话气泡支持 `8/9` 与 `MISSED/BUSY/FAILED/LOST`；修正 `DURATION:HH:MM:SS` 解析 |

---

## 9. 联调步骤

### 9.1 环境

1. 执行 `deploy/sql/im/V010__call_tables.sql`（聊天库）。
2. 启动 Redis / Nacos / 网关(8081) / Auth / chat(8088)。
3. **coturn 可不起**：未配 `im.call.turn-secret` 时自动只下发 STUN，本地同网段可直连。
4. 前端 `npm install && npm run dev`（5174）。

### 9.2 连通性自检

```bash
# 期望返回 {"iceServers":[{"urls":["stun:..."]}],"ttlSeconds":600}
curl -k "https://localhost:5174/api/im/v1/calls/ice-servers" -H "Authorization: <token>"
```

- `404`：网关未放行 `/im/v1/**`
- `503`：表未建 或 chat 服务未起
- `401`：token 无效

### 9.3 验收清单

| 项 | 通过标准 |
| --- | --- |
| 1v1 语音 | 双方能听见；`GET /calls/{id}` 为 `ACTIVE` |
| 1v1 视频 | 双方能看见；本地画中画与全屏正常 |
| 挂断 | 会话 `ENDED` + `COMPLETED`；聊天窗出现一条 `type=8/9` 卡片，含时长 |
| 拒接 | 主叫收到 `reject`，卡片文案为「对方已拒绝」 |
| 取消 | 主叫在接听前挂断，卡片为「已取消」 |
| 未接 | 45 秒不接，卡片为「未接来电」 |
| 忙线 | 丙呼叫通话中的乙 → `CALL_BUSY`，无新会话 |
| 群聊 | 3 人可互相看到；第 5 人被拒（`CALL_PARTICIPANT_LIMIT`） |
| 断线 | 强杀一端，另一端数秒内结束并落卡片 |
| 历史 | `GET /calls/history` 能拉到上述记录，分页可继续 |

---

## 10. FAQ

**Q：能不能只发 WS 信令、完全不调 HTTP？**
可以跑通通话（服务端会隐式建会话并落卡片），但拿不到 `callId` 的即时反馈、无法提前拦截 `CALL_BUSY`、结束原因与时长依赖服务端推断。建议至少接 `create` 与 `hangup`。

**Q：`callId` 谁生成？**
后端生成（雪花 ID，十进制字符串）。前端只需从 `POST /calls` 响应或收到的 WS 信令中读取，不要自造。

**Q：为什么不能复用 `request.ts`？**
旧封装要求响应体 `{ code: 200, data }` 并返回 `res.data`，而 `/im/v1` 直接返回业务对象，复用会把整个对象判为错误。

**Q：需要监听 `CALL_INVITED` 等 v2 事件吗？**
当前前端只连旧 WS，**不需要**。这些事件是给 v2 客户端的，同时会被 `im_event` 记录，供 `/im/v1/sync` 增量补偿。

**Q：群聊人数上限能改吗？**
能，后端配置 `im.call.max-group-participants`（默认 4）。超过后 mesh 的 O(n²) 连接会明显卡顿，不建议在 P2P 方案下调高。

**Q：视频通话卡片为什么有时显示成文件？**
历史数据遗留（旧前端 `VIDEO_CALL=6`）。本次已统一为 `9`，存量数据不回刷，渲染时按 `content` 令牌兜底判断即可。
