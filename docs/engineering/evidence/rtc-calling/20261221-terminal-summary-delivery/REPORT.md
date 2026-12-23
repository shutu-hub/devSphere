# 通话终态摘要的持久投递与 Windows 验证

2026-12-21（Asia/Shanghai）。本轮使用两个各自独立的后台故障环境和一个 Windows 桌面环境。依赖为实际 PostgreSQL、Redis、NATS JetStream、Identity、Collaboration、消息序列及持久化 Worker。桌面轮额外使用真实 Realtime Push、RTC Router、Gateway、受保护 Go LiveKit 和 Electron 45.7.0 Windows x64 目录包。桌面音频源为 Chromium 合成麦克风，实际 WSS 和 UDP 媒体走本机回环。 桌面环境 · 打包日志 · 源码哈希

| 用例 | 结果 |
| --- | --- |
| Collaboration 到 JetStream 的 TCP 通道中断 | 真实 `/end` 提交成功，SQL 保存稳定消息和事件 ID，至少一次重试，JetStream 在断连期间保持零摘要事件。重新启动 Collaboration 后，消息流以原 ID 接受事件。 后台日志 · 环境 |
| Collaboration 到消息 Redis 的 TCP 通道中断 | 呼叫终止与待送源提交，重启 Collaboration 并恢复连接后沿用已登记 ID。 后台日志 · 环境 |
| JetStream 接受后、持久化前替换进程 | 两轮均从真实 JetStream 读取并重放同一接受事件，再启动消息序列与持久化 Worker。重复终止返回原回执，摘要仅持久化一条。等待实际目标消息写入 PostgreSQL 后，待送记录才成为 `delivered`。 两轮退出码 |
| 历史、权限和伪造拒绝 | 房间历史和 `after_change` 返回同一条系统摘要。当前群成员只能看到通用摘要，非受邀成员无法读取个人通话详情。外部账号、已移除的成员和解散房间无法读到摘要。普通、批量、业务通知请求与真实 Gateway 的 v5 `message.send` 都无法构造该系统类型。 权限与恢复断言 · Gateway 拒绝 |
| 两套已打包 Windows 客户端 | 双向音频实际解码后结束通话，两端均收到同 ID 的 v5 `message.created`。时间线各显示一条无头像、无用户操作的系统摘要，时长与 PostgreSQL 一致，会话预览同步，重载后仍可读到同一条。实际文字对比度为 **16.54:1**。 桌面断言 · 权威断言 · 退出码 |

早期轮次发现夹具先创建了非好友群、把内部元数据当成历史响应字段，以及对 `204` 尝试解 JSON。改为真实好友流程、在消息事件和数据库核验元数据，以及正确处理空响应后复跑。首次断连后重启的观察上限短于 20 秒领取租约，已按租约留出观察窗口。 创建失败 · 历史响应断言失败 · 空响应失败 · 租约观察超时

当前闭合摘要功能及恢复用例。完整 RTC 的独立网络、容量、24 小时 Soak、故障轮与独立验收仍按 [原计划](../../../rtc-acceptance-plan.md) 执行。摘要领取与确认语句的代表性 SQL 性能归入 4.1。

## 复现

```powershell
$fixture = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
foreach ($fault in 'JetStream', 'Redis') {
    pwsh -NoProfile -File $fixture -ToolchainPath $native -SummaryDelivery -SummaryFault $fault `
        -EvidencePath (Join-Path $evidence $fault)
}
pnpm --dir syncwave-web pack:dir "--config.directories.output=$package"
$desktop = Join-Path $package 'win-unpacked/同频.exe'
pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected `
    -DesktopExecutable $desktop -DesktopScenario summary -EvidencePath (Join-Path $evidence 'desktop')
```
