# Proposal

## Why

冻结 500 在线双 Gateway 的热房 B10 全量送达，在线尾延迟仍超过 2 秒。原生 Rust 探针在三轮实际租约上将 Redis 响应由 140,512 降至 51,012 字节，三轮读取和解码 P99 均下降，值得用实际消息链路验证。

## What Changes

- **BREAKING**：Realtime 的 Redis 连接租约采用单一的定长字段与有界字符串二进制记录。Gateway 的写入、续租、节点清理及 Push、Presence、Router 的读取使用同一编解码。
- 保持连接、节点代次、设备、会话、平台和后台标志的原有信息。保留现有租约期限、用户连接索引、节点索引、路由权限和消费者顺序。
- 在具名的 Windows 隔离夹具演练全量切换和回切。拿同一实际入流做旧候选对照，并复跑冻结 A/F/B/S、受影响故障和独立验收。

## Capabilities

### New Capabilities

- `realtime-lease-record`：Realtime 连接租约的唯一 Redis 记录、无效记录处理及隔离切换合同。

### Modified Capabilities

## Impact

影响 Realtime 及其 Redis 字节读写适配和现行协议验收夹具。客户端 v5、服务间消息事件、JetStream、PostgreSQL 及通知扇出接口沿用当前合同。实施和验证范围限于具名隔离环境。容量结果以[工作台冻结验收](../im-chat-workbench-quality/acceptance.md)和[容量证据](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md)为准。
