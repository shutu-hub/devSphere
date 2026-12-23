# RTC P1 呼叫事务 Outbox 与 JetStream 自测

2026-12-19。隔离环境运行实际 `collaboration-server`、`collaboration-outbox`、Identity、PostgreSQL、Redis、NATS 和受保护的 Go LiveKit。使用真实呼叫命令、签发和 Pion 双向 Opus RTP，分别用媒体回调和主动对账推进 RTC 状态。生成中的事件与回执均在对应运行角色的权威数据库核验。

| 场景 | 结果 |
|---|---|
| 失败基线 | 真实创建成功并得到版本 1 回执，数据库对应 `call.changed` 条数为 0，退出码 101。环境 · 日志 |
| 事件来源与边界 | 复用 schema 2 信封，业务负载仅 `room_id`。验证初始创建、接听、结束、响铃到期、单个和最后一个群席位到期，以及实际媒体接通、断开和重连。参与测试的每个呼叫都存在与最终版本一致的事件。回调模式 · 主动对账模式 |
| 同事务原子性 | 隔离库在下一版本注入冲突事件，真实结束命令收到 500。呼叫/席位原状态、账号槽继续存在，命令回执未写入。移除夹具冲突后，同命令键成功结束；再次重放返回原回执，版本 2 保持一条事件。回调模式 · 主动对账模式 |
| 真实 JetStream 恢复 | 使用独立 Outbox NATS 权限启动实际进程。暂时从实际 Collaboration 数据流移除 RTC 发布主题，观察生产进程记录失败并保留待发布事件。恢复主题后，全部 RTC 事件收到 PubAck 并转为 `published`。回调模式 · 主动对账模式 |
| 重投和回放 | 真实拉取消费者 NAK 后收到相同信封，投递次数至少二次。夹具重新挂起一条已发布 Outbox 记录，复验相同 `Nats-Msg-Id` 被保留并收到新的 PubAck，两轮流内条数各自保持 88、89 条。回放在配置的 120 秒 JetStream 去重窗口内。回调模式 · 主动对账模式 |
| Collaboration 单元回归 | 固定 Rust 镜像执行 `cargo test --offline --locked -p syncwave-collaboration --lib`，75 通过，0 失败。日志 |

运行环境与 RTC 源码摘要见 回调模式环境 和 主动对账模式环境。使用同一构建链的 Go 候选。RTC 读取索引顺延为 `0020_rtc_call_reads.sql`，呼叫事件迁移为 `0022_rtc_call_outbox.sql`，两轮均在新建隔离数据库应用完整迁移并重跑活动快照与历史。

初轮实现中，数据库原子性与发布恢复已通过，测试按字符串读取标准 NATS 消息 ID 头失败。夹具改用锁定版本客户端的标准头类型后，后续两轮通过。首轮记录

此证据到达 JetStream 消费端。Realtime 的当前权限、按设备投递、WebSocket 与桌面响铃以及通话摘要继续按 [验收计划](../../../rtc-acceptance-plan.md) 实施。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -MediaCallbacks -CandidateFlavor protected -EvidencePath <webhook-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -MediaCallbacks -MediaReconcile -CandidateFlavor protected -EvidencePath <reconcile-evidence>
```
