# Tasks

## 1. 设计与实施

- [x] 1.1 取得实际双 Gateway 500 个在线连接的租约输入，以原生 Redis 与 Rust 比较三轮响应量、耗时和字段匹配，保留畸形记录断言与完整退出码。[证据](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#原生二进制租约对照)
- [x] 1.2 按已确认的设计接入单一编解码，覆盖 Gateway 写入和续租、节点清理、Push、Router 与 Presence。Windows release 三个角色构建成功，Realtime 92 项库测试通过。
- [ ] 1.3 对当前活动夹具完成二进制读取对齐；真实 Redis 验证写入 TTL、过期、前后台、多设备、错用户与故障关闭。真实双 Gateway 验证撤销、退群、重连、路由与历史。当前候选的真实双节点多设备、退役索引清理和重连已通过，继续核对其余分母。[复核](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#同房间独立发送与多设备租约复核)

## 2. 隔离切换与验收

- [x] 2.1 保存相同源范围和产物哈希，完成具名隔离夹具成套切换和回切。正反两向确认 Redis 租约和索引自然到期、双 Gateway 新连接、接收者读取已有历史与后续持久投递。[证据](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#2026-12-21-二进制租约候选)
- [x] 2.2 在同一实际入流、默认通知和同一 500 在线双 Gateway 条件下执行旧候选与新候选成对对照。最接近的 JSON／二进制实际受理 422.55／422.59 条/秒，在线尾 P99 2,271.69／1,357.45 ms，保存端点分母、队列年龄、进程资源和所有入流不匹配样本。正式 B10 与混合 S 继续按 2.3 验收。[配对证据](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#独立发送线程的-425s-二进制租约配对)
- [ ] 2.3 对达到硬门槛的候选复跑 A/F/B、混合 S 以及受影响的故障与权限场景，绑定最终产物及原始指标。最新原正式闭环 B5 三项超限，B10 受理超限，已回切。提交未参与实现的独立验收，按结论记录通过、失败或阻塞。[正式复验](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#二进制候选正式闭环复跑)
