# RTC P1 漏回调对账自测

2026-12-19。使用固定 Go LiveKit v1.14.1 受保护候选、实际 Pion 双端、真实 Collaboration/Identity HTTP、PostgreSQL、Redis 与 NATS 在隔离网络中运行。呼叫及凭证由产品接口产生。测试持有原始 LiveKit 回调，独立私网监听使用实际 `RoomManager.ListParticipants` 获取媒体连接状态。

| 验证 | 实测结果 |
|---|---|
| 失败基线 | 两端已交换 RTP，真实的两条 `participant_joined` 均未转发。呼叫状态在 6 秒内没有恢复，退出码 101。环境 · 日志 |
| 私网边界 | 同一路径在信令监听返回 404，租约令牌在独立监听返回 401，专用令牌可读，重复房间请求返回 400。实际媒体连接后，当前房间返回与真实回调一致的两个 SID，另一房间代次为空。响应仅包含约定字段、原顺序及 nonce。日志 |
| 去掉回调后的状态恢复 | 从扣住接通回调到单聊 `active` 为 871 毫秒，群聊为 1711 毫秒。单聊另外扣住实际退出和再次接通回调，分别在 2197 毫秒和 2195 毫秒后观察到 `reconnecting` 和新的 `connected`，并确认双向 RTP 恢复。群聊扣住退出后的席位回收为 17437 毫秒，包含轮询等待及 15 秒宽限。环境 · 日志 |
| 真实旧快照与新业务版本竞争 | 延迟转交来自 Go 节点的实际群聊快照。快照捕获后，第三个受邀账号通过业务入口拒接并提交新版本，随后在请求预算内转交旧快照。旧快照未改变席位或业务版本，下一轮读取使缺少的席位进入 `reconnecting` 并到期回收。两次独立运行均通过。运行 D · 运行 F · 最终环境 |
| 回调与撤权分区回归 | 关闭对账配置，真实签名回调与旧 SID 边界仍通过。双节点换代并切断旧节点权威路径后，旧节点停流上界 **2153 毫秒**，新节点持续提供双向媒体，旧节点凭证拒绝。回调回归 · 分区回归 |

真实候选构建使用固定上游 `8a74bad9688b94282ffb8f511a1f6645738886d1`，源码和二进制摘要见 构建记录。测试不依赖抽样偶发的 webhook 到达，RTP 证明媒体已实际连通。计时来自隔离环境有限次数观测，负载、节点退出换代、Windows 产品包与独立验收继续按 [完整验收计划](../../../rtc-acceptance-plan.md) 执行。

首个实现运行中，私网启动检查早于上游 `IsRunning` 置位，正确返回 503。夹具等待私网就绪后通过。完整竞争验证前后分别遇到同工作树的 `message_transfer.rs` 和 `message_accept.rs` 中间态编译失败，运行 E 遇到 WSL 服务超时。均保留失败记录。启动检查 · 传输编译记录 · 接收编译记录 · 探针构建记录

```powershell
pwsh -NoProfile -File syncwave-rust/deploy/rtc-livekit/build.ps1 -EvidencePath <candidate-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -MediaCallbacks -MediaReconcile -CandidateFlavor protected -EvidencePath <reconcile-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -MediaCallbacks -CandidateFlavor protected -EvidencePath <callback-regression>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -MediaPartition -CandidateFlavor protected -EvidencePath <partition-regression>
```
