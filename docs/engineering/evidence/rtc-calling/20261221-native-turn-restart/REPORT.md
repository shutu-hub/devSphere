# Windows 独立 TURN/UDP 进程恢复

2026-12-21（Asia/Shanghai）。Windows Electron 目录包与受保护 Go LiveKit 通过真实 WSS、Collaboration、Identity、PostgreSQL、NATS 和 Gateway 进入原呼叫。Go 媒体节点发出指向独立 Pion TURN 的实际 ICE 配置，Windows 两端选择该中继并播放。夹具只终止自己的 TURN 进程，随后在同一 UDP 端口以原配置重启。媒体节点和身份、授权、通话进程在故障窗口保持运行。 打包 · 短窗环境 · 长窗环境

| 中继停机请求 | 旧 RTP 停止上界 | 重启命令至双向播放上界 | 从终止前到恢复上界 | 新中继分配 |
| --- | ---: | ---: | ---: | ---: |
| 2,400 ms | 468 ms | 5,250 ms | 7,658 ms | 2 |
| 5,000 ms | 468 ms | 2,515 ms | 7,517 ms | 2 |

旧 RTP 停止上界包含至少 400 ms 的接收静默观察。恢复判定同时要求原端口的新进程建立分配、两端选择 TURN/UDP，以及新的入站 RTP 和解码播放。产品重新授权产生新房间连接，PostgreSQL 确认原业务呼叫、原媒体节点和原房间代次保持。 短窗桌面 · 长窗桌面 · 短窗权威 · 长窗权威

首两轮重启后 12 秒内没有新分配，应用继续停留在旧选中候选对。第二轮通过 Chromium 统计确认在进程退出后 5,484 ms 和 5,790 ms 观察到两端 ICE 先后断开。RTP 包计数停止时，浏览器仍能增加播放侧样本计数。最终恢复逻辑通过公开轨道统计连续核对同一 relay 候选对的 ICE 状态，仅在 SDK 尚未重连时重新授权并重建当前代次的 Room，一代只触发一次。 首轮 · ICE 失败基线

同一最终目录包另跑了原 Go 节点退出的直连、单端静音回归。客户端在 2,499 ms 内接到新代次并恢复有权的音画，静音仍保持。三轮命令均退出 0。实际设备、可信 TURN/TLS 与独立受限网络各自沿用原验收矩阵。 直连桌面回归 · 直连权威 · 最终退出码

## 复现

沿用 [Windows 目录包](../20261221-windows-media-failover/REPORT.md) 及原生隔离工具链，将 `$native`、`$desktop`、`$protected` 和 `$evidence` 指向实际路径。运行脚本从固定上游模块编译真实 Pion TURN 测试进程，复用回环限制和分配计数。

```powershell
$fixture = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
foreach ($hold in 2400,5000) {
    pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected `
        -DesktopExecutable $desktop -DesktopScenario turn-udp-restart -TurnOutageMs $hold `
        -EvidencePath (Join-Path $evidence "hold-$hold")
}
```
