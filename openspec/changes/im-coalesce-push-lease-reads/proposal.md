# Proposal

## Why

真实 500 在线热群的 B10 两轮在线尾延迟 P99 分别为 2.41 和 3.33 秒，高于冻结的 2 秒上限。第二轮覆盖 2,972 个事件的 Push 阶段计数里，现有双 MGET 配对读取平均约 3.48 ms，是最值得先做对照的单项耗时。[实测证据](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#候选-afbs-与附件回归)

## What Changes

- 在真实 Redis 和双 Gateway 的同一合成热群中，对照已部署的两次 MGET pipeline 与一次按键组顺序合并的 MGET，记录 RTT、响应字节、解析、排队与端到端结果。
- 用对照证据决定是否采用单次 MGET。两种读取皆保留用户索引、连接租约、实时成员与会话约束，沿用[聊天工作台的冻结验收](../im-chat-workbench-quality/acceptance.md)。
- 范围限定为 Push 配对读取。队列调度、Redis 写入、JetStream 确认和对外协议沿用现有合同。更改租约格式、成员投影或 Redis 访问权限需要各自的设计与证据。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

无。现有租约、权限、重投和送达要求继续适用。

## Impact

涉及 Realtime Push 的 Redis 配对预读、性能探针与故障验证。按现有测试命令运行隔离候选，保留旧二进制和实测记录。
