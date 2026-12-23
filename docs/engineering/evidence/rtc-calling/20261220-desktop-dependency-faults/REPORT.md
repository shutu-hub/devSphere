# Windows 通话进行中依赖重启验证

2026-12-20（Asia/Shanghai）。Windows 原生隔离环境，受保护 Go LiveKit `v1.14.1`、实际 Windows 目录包、JetStream 和 Redis。两端经实际权限与 PostgreSQL 回调进入同一通已接通语音，确认播放后停止属于夹具的原进程。Electron 的音频接收端在两个租约期限以上持续取样。重启沿用原端口，JetStream 沿用原数据目录，Redis 重新建立无持久化缓存。 Redis 环境 · JetStream 环境

| 场景 | 实际停机时间 | 观测结果 |
| --- | ---: | --- |
| Redis | 5.166 s | 两端在停机的每个采样窗持续解码音频，同一条用户通话保持 `active`。重启后真实 Identity 签发新 WebSocket 票据，Gateway 发出 `connection.ready`，活动呼叫快照保持原状态。 |
| JetStream | 4.647 s | 两端在停机的每个采样窗持续解码音频。停机时经真实 HTTP 创建另一房间呼叫，PostgreSQL 确认新事件持久化且发生至少一次发布失败。用同一存储重启后，既有 JetStream 序号与载荷匹配，待重试事件收到 PubAck，按事件 ID 核验流中只有一份。真实 WebSocket 及原活动快照均恢复。 |
| Gateway | 四个约 1 s 采样窗 | 实际终止原 Gateway 并复用原节点 ID 与监听端口重启。同一对订阅音频继续解码。重启后实际票据和 WebSocket 成功，已接通呼叫快照保持原记录。之后用同一桌面重新发起视频并验证双端解码。 |
| RTC Router | 四个约 1 s 采样窗 | 实际终止 RTC Router，停机期间新呼叫事件已持久发布，JetStream durable 显示积压。重启原角色后 durable 排空，原有序号和载荷保留，停机内事件按 ID 找到一份。实际桌面在各停机窗持续解码。 |

四个场景的音频接收端 RTP stats ID 保持一致，断开和会话清理通过。原始失败轮的本机进程重启与音频采样均已执行。恢复检查曾对直接挂载的 Identity Router 请求只由服务外层挂载的健康端点。修正后同时验证 Gateway `/health/ready` 和实际 Identity WebSocket 票据。 Redis 首轮 · JetStream 首轮

- Redis 生命周期 · Redis 实际桌面音频 · Redis 权威状态
- JetStream 生命周期 · JetStream 实际桌面音频 · JetStream 权威状态与发布
- Gateway 实际桌面音频 · Gateway 进程与恢复
- RTC Router 实际桌面音频 · RTC Router 进程、积压与恢复

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 -ToolchainPath <工具链> -DesktopExecutable <Windows包> -ProtectedLiveKit <Go节点> -DesktopScenario direct -DependencyRestart Redis -EvidencePath <证据目录>
```

将参数值换为 `JetStream`、`Gateway` 或 `RtcRouter` 复现对应场景。其他故障场景和完整独立验收继续按 RTC 验收计划执行。
