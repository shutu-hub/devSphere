# Proposal

## Why

在 500 在线热群的真实读取中，每消息的索引及租约响应为 140,512 字节。合并 MGET 只减少 5 字节，最近 B10 的在线尾 P99 仍为 4.64 秒，高于冻结的 2 秒。[容量与 Redis 对照](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#真实-500-连接的-redis-配对读取)

## What Changes

- 用真实 Redis 对照带字段名的对象和紧凑的位置数组。数组包含现有租约的全部八个字段，保持身份、活动状态及 TTL 语义。
- 由对照决定是否冻结紧凑租约。随后仅在隔离拓扑使用单一最终 Redis 形态，运行 500 人群、双 Gateway、在线/落库容量及权限恢复回归。
- WS v5、room ACL、JetStream、PostgreSQL 和通知扇出遵循现有合同。采用[工作台冻结的容量及故障门槛](../im-chat-workbench-quality/acceptance.md)。

## Capabilities

### New Capabilities

- `realtime-connection-lease-storage`：规范 Realtime 私有 Redis 连接租约的紧凑格式、校验、时限和成套部署。

### Modified Capabilities

无。

## Impact

涉及 Realtime 的租约读写、Gateway、Push 及 Router 的租约消费者。采用候选需在专用夹具进行成套切换与重连。数据库和 API 无迁移。
