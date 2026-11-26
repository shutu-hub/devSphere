# 前端接入说明（阶段一）

**可据此开发客户端模型与 UI；服务端 `/im/v1` 与 WS v2 业务路由尚未实现。**

## 必读契约

| 文件 | 内容 |
| --- | --- |
| `docs/im/contracts/http-api.yaml` | OpenAPI；每条标 `CONTRACT_ONLY` |
| `docs/im/contracts/ws-protocol.md` | WS v2 帧与 ACK |
| `docs/im/contracts/examples/` | JSON 示例 |
| Java `com.shutu.im.protocol.*` | 同源规则（字符串 ID、kind、错误、游标） |

## 稳定字段（勿用 Number 存 ID）

- `roomId` / `messageId` / `messageSeq` / `eventId` / `eventSeq` / `userId` / `attachmentId` / `sessionId`：**string**
- `clientMessageId`：必须是 UUID 字符串（发送重试幂等）；历史回填的 `legacy:...` 仅存库，客户端不要使用
- `clientMutationId`：其它写操作幂等
- `kind`：`TEXT|IMAGE|FILE|CODE|SYSTEM`（不要再用数字）

### 与旧前端数字类型冲突

| 场景 | 旧问题 | 新约定 |
| --- | --- | --- |
| FILE | 前端曾用 4，后端 4=语音 | `kind=FILE` |
| 视频信令 | 前端曾用 6，后端 6=文件 | 首期不扩展完整音视频；勿占用 FILE |

## ACK

收到 `MESSAGE_ACK` 且 `stage=PERSISTED`：本地可标记“已保存”。  
**不要**据此清除对方未读或假定对方已读。

## 历史与已读

- `GET .../messages` **不会**更新已读
- 必须 `POST .../read` 显式上报
- 个人清空用 `minVisibleSeq`；空房间边界是 `"0"`，不是 `Long.MAX_VALUE`

## 游标

- 服务端签名；篡改/过期 → `INVALID_CURSOR` 或 `SYNC_RESET_REQUIRED`
- 无效游标不是“没有更多历史”

## 附件

1. `POST /oss/im/v1/attachments` 上传至 `READY`
2. 发送消息引用 `attachmentId`
3. 下载走聊天鉴权代理，不信任公开 URL

## 认证

- 新桌面会话按 `deviceId` 独立；刷新带 `refreshAttemptId` 以支持短窗口回放
- 撤销单设备不影响其它设备（契约如此；实现阶段二）

## 旧 API

旧 ChatController / 旧 WS 仍存在。阶段一不切换。适配层在阶段二把旧入口委托到新命令服务。
