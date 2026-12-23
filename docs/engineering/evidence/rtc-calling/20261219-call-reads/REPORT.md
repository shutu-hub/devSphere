# RTC P1 活动快照与通话历史自测

2026-12-19。使用实际 `collaboration-server`、Identity HTTP、PostgreSQL、Redis 和 JetStream 的隔离环境。真实用户登录、呼叫控制和拉黑均走业务入口。夹具建立房间、成员与好友事实，并在权威数据库调整结束时刻、响铃期限、成员 epoch 与占用槽，覆盖确定的分页边界及撤权时序。

| 验证 | 证据 |
|---|---|
| 失败基线 | 认证用户读取 `/v1/calls/active` 返回 400，断言需要 200，退出码 101。环境 · 日志 |
| 两类列表正式入口 | 空列表和真实呼叫均通过。直接呼叫显示发起与受邀视图，同账号的竞争设备读取相同呼叫，席位设备标记不同。匿名请求、越界页大小、过期响铃及已离开、已拒绝、已结束记录的活动可见性通过。环境 · 日志 |
| 历史分页与权限 | 真实结束记录制造同一结束时间，按呼叫 ID 继续分页。跨设备、跨房间、跨视图和篡改签名均拒绝。群历史按本人曾受邀或参与过滤，离群及新成员 epoch 不能使用原游标恢复旧记录。真实拉黑后，双方的呼叫快照、详情和历史按当前权限收敛。日志 |
| 翻页竞争及媒体回归 | 第一页后用产品命令创建并结束新呼叫，原游标继续返回原边界之后的记录。同一轮使用受保护的 Go 候选发送真实 Opus RTP，漏回调时对账修复。断开和真实重连后，活动列表与单笔详情对同一席位分别给出相同的 `reconnecting` 和 `connected`。删除唯一占用槽后，发起人和受邀者活动列表均移除该通话。环境 · 日志 |
| Collaboration 单元回归 | 固定 Rust 镜像执行 `cargo test --offline --locked -p syncwave-collaboration --lib`，75 通过，0 失败。日志 |

Collaboration 共用当前成员、直聊关系及本人的呼叫席位条件，无新服务或数据库依赖。新增部分索引覆盖活动席位按账号查找和房间已结束呼叫排序。读取测试覆盖权威数据和接口行为，容量和数据量压测继续按 [RTC 验收计划](../../../rtc-acceptance-plan.md) 执行。[变更设计](../../../../../openspec/changes/rtc-calling/design.md)

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -EvidencePath <read-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -MediaCallbacks -MediaReconcile -CandidateFlavor protected -EvidencePath <combined-evidence>
```
