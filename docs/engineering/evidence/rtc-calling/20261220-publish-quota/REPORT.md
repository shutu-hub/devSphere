# Go 候选媒体发布额度自测

2026-12-20（Asia/Shanghai）。在真实 Identity、Collaboration、PostgreSQL、Redis、NATS 上注册并登录 16 个夹具账号。夹具写入一个视频房间及实际席位，每个媒体 JWT 由真实 Collaboration 接口签发，受保护 Go 节点从该权威接口取得在线租约。Go 客户端使用实际 LiveKit 信令和 Pion 媒体传输。发布样本用于核对额度、轨道和 RTP 生命周期。

| 场景 | 证据 |
|---|---|
| 失败基线 | 配额实现前，16 个席位完成签发与入会，第九路摄像头仍获发布确认。测试按预期失败。构建 · 实测 |
| 两类独立上限 | 七路摄像头活跃加一路待发布时，第九路被 `LIMIT_EXCEEDED` 拒绝。同席位重复摄像头被拒。已有一路共享时拒绝第二路。实测 |
| 超时与迟到 | 让第八路摄像头只协商轨道，在实际 10 秒窗口后用另一设备拿到额度。早期轨道随后送出 RTP，观察端保持八个合法摄像头，没有新增旧轨道。实测 |
| 回收与争抢 | 通过实际 SDP 在保持连接时取消摄像头和共享，观察端确认撤下，两个来源分别重新发布。再释放最后一个摄像头额度，两位实际客户端并发请求，恰有一个获批。实测 |
| 代次与撤权回归 | 单元测试确认同一呼叫不同代次互不占用，非所属席位不能释放或激活额度。双节点分区换代实际停流上界 **2143 毫秒**，新节点继续提供媒体。单元 · 分区 |

该实现复用媒体节点的会话锁，按房间代次和轨道登记，RTP 热路径继续使用既有原子租约。摄像头和共享各按逻辑轨道计数，Simulcast 编码层共用同一额度。有效活跃轨道在瞬时权限链路故障中保有额度，防止恢复期间超额。等待协商的轨道过期后不能使用新额度。

最终 Linux 产物及 overlay 摘要见 构建，完整源码与运行环境见 最终运行。此处验证 16 席位场景的功能上限，16 人全量媒体质量、屏幕采集、满载压测和独立验收继续按 [RTC 验收计划](../../../rtc-acceptance-plan.md) 执行。

```powershell
pwsh -NoProfile -File syncwave-rust/deploy/rtc-livekit/build.ps1 -EvidencePath <build-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -PublishQuota -CandidateFlavor protected -EvidencePath <quota-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -MediaPartition -CandidateFlavor protected -EvidencePath <partition-evidence>
```
