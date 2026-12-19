# Change: p1-sync-recovery

## Why

S4 已经打通真实 Outbox → JetStream → 单 Router → 双 Gateway 的在线链路，但离线、重连、首次初始化、Core NATS 漏掉最后事件以及游标过期时仍没有权威恢复合同；`message.updated` 与早期撤回也尚未进入真实写入/路由闭环。S5 必须补齐恢复路径，否则 S6 只能展示在线事件，不能证明历史、成员变化、晚加入可见性和撤回可以收敛。

## What Changes

- 在 Realtime Gateway 增加外部 `GET /v1/sync` BFF：通过真实 Identity `sessions/verify` 认证，再以受控内部调用转接 Collaboration `/internal/v1/sync`。opaque、版本化、HMAC 校验的 token 绑定用户/设备/会话/协议，只携带控制水位和本页控制/目录位置，不含每房间消息 cursor。
- Collaboration 实现用户控制上界 `H` 捕获、`user_control_events` 的 `(old,H]` 分页、全部 active 房间摘要的稳定 `room_id` keyset 分页、每页 token 推进、日志 floor/版本/身份校验与 `reset_required/reset_scope`；不持有跨 HTTP 页事务，也不维护服务端 per-device 投影。
- 复用既有消息读取入口增加 `after_change` 模式：history 模式返回同一 PostgreSQL 快照下的 `change_token` baseline；`after_change` 固定上界 `U`、按 `room_events.change_seq` 扫描 `(L,U]`，返回最新实体/tombstone，过滤空页仍推进，按原 `room_seq` 过滤加入前历史。历史分页本身不跳高 mutation cursor。
- 启用 P1 早期撤回 `POST /v1/rooms/{room_id}/messages/{message_id}/recall`：仅原发送者在当前成员关系有效且消息可见时发起；版本递增、正文清除为 tombstone，原 `room_seq`、`request_hash`、`client_msg_id` 与原最小 ACK 不变；不实现编辑。
- 撤回在同事务写 `room_events` 与 `message.updated` Outbox；扩展 Outbox subject 映射、Router 成员/ACL/原 `room_seq` 筛选和 Gateway 帧，使撤回事件按真实可见成员投递，不向加入前成员泄露旧正文。
- 冻结独立校准窗口：不因正常 WS 事件触发逐条 HTTP sync；周期校准以带抖动分批同步摘要与按需 `after_change` 收敛，覆盖健康 WS 静默漏尾部。
- 不新增业务表或迁移；复用 P1 既有表/约束。新增 `SYNCWAVE_SYNC_TOKEN_SECRET` 令牌密钥配置及文档/测试入口。

## Capabilities

### New Capabilities

- `sync-recovery`: 统一同步 BFF/内部同步分页、用户控制水位与房间摘要、history baseline、`after_change` 恢复、早期撤回与 `message.updated` 路由、reset/floor/epoch 合同、独立校准窗口。

### Modified Capabilities

无。本 change 在既有权隔离点扩展实现与事件合同，不修改既有 capability 的名称或当前 P1 业务边界。

## Impact

- Realtime Gateway：HTTP `/v1/sync`、Identity access-session 验证、Collaboration 内部同步调用、`message.updated` 节点帧转发与错误 `reset_scope`。
- Collaboration：内部 sync 读取、history baseline、`after_change`、recall 事务/Outbox、`message.updated` 源事件与配置。
- Outbox/Router：`message.updated` subject 映射、按原 `room_seq`/epoch/ACL 的撤回路由。
- Identity：复用既有 `internal/v1/auth/sessions/verify`，不新增用户/设备表。
- 配置/文档：`SYNCWAVE_SYNC_TOKEN_SECRET`、Realtime/Collaboration README、开发与验收说明。
- 测试/证据：真实 PostgreSQL/Identity/NATS/Outbox/Router/Gateway 协议级恢复、撤回、并发、故障注入、校准与预算证据；无 mock 业务替身。
- 非范围：编辑、S6 React 聊天页、Files/Notifications/Social、自动日志清理 Worker、生产部署/HA、提交/推送/归档。
