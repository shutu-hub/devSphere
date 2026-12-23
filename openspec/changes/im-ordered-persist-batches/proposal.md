# Proposal

## Why

500 人热群的突发复跑仍出现落库和在线尾延迟超标。最新持续窗口在 50 条/秒下全量收敛，落库消费者仍一度积压 378 条，说明需要验证单房间连续消息的落库服务率。[原始证据](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md)

## What Changes

- 先在隔离 JetStream 中验证扩大落库待确认窗口后的重投顺序。可证明连续确认前沿后，再评估把同房间连续历史消息合并为一次 PostgreSQL 提交。
- 为批次提交、幂等重投、失败前缀、Worker 接管、资源与容量定义验收。沿用[聊天工作台的冻结门槛](../im-chat-workbench-quality/acceptance.md)。
- 本提案只评估 Collaboration 落库阶段。客户端协议、线上切换、实际外部推送和数据清理的授权范围见各自项目规范。

## Capabilities

### New Capabilities

- `ordered-persist-batching`：有界批量落库及其有序确认条件。

### Modified Capabilities

## Impact

涉及 Collaboration 持久化 Worker、JetStream 落库 consumer 初始化、落库故障与容量用例。顺序和接管原型已通过，隔离实施候选已冻结。部署按项目授权和独立验收流程执行。
