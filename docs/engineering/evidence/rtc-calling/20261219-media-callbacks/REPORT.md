# RTC P1 可信媒体回调自测

2026-12-19。实际受保护的 LiveKit v1.14.1 候选、真实 Pion 双端及 `collaboration-server` 在隔离网络运行。用户走业务 HTTP 创建、接听和签发，Identity 使用真实 HTTP 与数据库。LiveKit 原始回调由测试闸门捕获后原样送至实际 Collaboration HTTP，以分别核对两次接通之间的状态。闸门只保留内存中的临时事件。负向用例基于实际事件生成篡改、过期、错误节点或错误代次变体，保留真实服务和数据库行为。

| 场景 | 实测结果 |
|---|---|
| 失败基线 | 已产生双向 RTP 并捕获 LiveKit `participant_joined`。同一请求送到 Collaboration 得 404，断言需要 204，退出码 101。运行日志 · 环境 |
| 真实接通、签名和重放 | 单聊首席接通保持 `joining`，第二席接通写 `active`。群聊首席接通即写 `active`。原样回放返回 204 且版本不变，异载荷同键 409，篡改字节和过期 JWT 401，其他节点和错误代次的合法签名回调 204 且业务状态保持。运行日志 |
| 真实断线和重连 | 单聊被叫实际断开，席位置 `reconnecting`。同一席位完整重连得到新的 LiveKit SID，双向 Opus RTP 恢复。重连前的旧加入和重连后的旧退出均不改变新连接，首次接通时间保持。结束命令到确认双向停流保守上界 **468 毫秒**，包含 350 毫秒安静确认。运行日志 |
| 真实群聊断线超时 | 被叫实际断开，收到回调后等待真实 15 秒宽限。从发出回调请求到观察席位 `left` 为 **15185 毫秒**。该席位凭证签发被拒绝，其他席位仍有媒体权限且呼叫保持 `active`。运行日志 |
| 回执清理和并发 | 首轮接通通过，但运行角色对回执行加更新锁产生清理警告。改为有界事务锁清理，保留 SELECT/INSERT/DELETE 权限，最终由实际服务清除测试注入的 16 分钟旧回执。双 Collaboration 进程交叉拨号及接听/取消竞态各 12 轮通过。首轮 · 最终 |
| 原有撤权分区回归 | 真实候选双进程切断旧节点权威 TCP 路径并提交房间换代，旧节点停流保守上界 **2112 毫秒**，新节点双向媒体恢复，缺少权威配置的节点无法启动。日志 · 环境 |
| Collaboration 单元回归 | 固定 Rust 镜像通过 `cargo test --offline --locked -p syncwave-collaboration --lib`，75 通过，0 失败。日志 |

源码和迁移摘要见 最终环境，Go 测试探针见 构建记录，媒体进程见 候选构建。回调重连数据为单设备实际断开后的信令完整重连。漏回调主动对账、节点退出后的业务换代、Windows 产品包、容量与独立验收仍由 [完整验收计划](../../../rtc-acceptance-plan.md) 覆盖。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -MediaCallbacks -CandidateFlavor protected -EvidencePath <callback-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -MediaPartition -CandidateFlavor protected -EvidencePath <partition-evidence>
```
