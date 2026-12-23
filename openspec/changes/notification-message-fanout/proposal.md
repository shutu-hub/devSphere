## Why

默认通知开启的 500 在线热群实测中，Realtime Push 在在线发布之后逐用户等待通知 PubAck。B1 仅 504/1000 条消息完成全量在线投递，B5/B10 在窗口内均未完成，相应通知队列接近字节上限。通知 Worker 落下约 100 万条 `no_target`，没有可用设备目标。

## What Changes

- Collaboration 提交适用消息时写入一条通知扇出 Outbox，并由独立的 Outbox 发布循环送往 Notifications。
- Notifications 接收持久扇出源，读取当前允许的消息候选，按有效设备和启用供应商派生任务。
- Realtime Push ACK 只依赖在线投递。默认通知容量、故障、重放和权限验证纳入两个聊天工作台验收门槛。

## Capabilities

### New Capabilities

- `notification-message-fanout`：可恢复的消息级通知扇出。

### Modified Capabilities

## Impact

调整 Collaboration 消息事务与内部接口、Notifications 迁移及 Worker、Realtime Push、JetStream 初始化与 ACL。继续沿用现有下游通知投递策略。本变更依附 [ 9.x](../im-core-capabilities/tasks.md) 和 [聊天工作台验收](../im-chat-workbench-quality/acceptance.md)，仅操作本地隔离环境。
