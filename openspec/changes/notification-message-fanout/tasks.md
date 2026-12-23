## 1. 设计

- [x] 1.1 记录默认通知真实失败并冻结事件、数据归属、候选接口、重放和验收。

## 2. 实现

- [x] 2.1 原子 Outbox、隔离发布与实时 Push 解耦。Worker 停机实测
- [x] 2.2 有界来源、权限分页、幂等派生、死信、恢复与部署 ACL。[在线与通知证据](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#消息级通知扇出后的默认容量复测)

## 3. 验收

- [ ] 3.1 真实 PostgreSQL/Redis/JetStream 复验通知停机、流满、重投、权限变化及正常派发。
- [ ] 3.2 重跑默认通知的 CHAT-A/B/S、资源与故障预算，提交独立验收。
