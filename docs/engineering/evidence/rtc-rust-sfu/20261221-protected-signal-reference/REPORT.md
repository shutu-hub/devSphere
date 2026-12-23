# 原版与受保护 Go 信令恢复对照

2026-12-21（Asia/Shanghai）。两份 Go 对照都固定在 LiveKit `8a74bad9688b94282ffb8f511a1f6645738886d1`，浏览器使用 Chromium `159.0.8154.60` 和产品锁定的 `livekit-client@2.26.3`。受保护二进制由当前工作树的覆盖层重新原生构建。受保护用例使用独立 PostgreSQL、Redis、NATS JetStream、Identity 和实际 Collaboration HTTP，准备同一活动呼叫的两个席位并调用 `/v1/calls/{id}/media-authorization` 签发媒体凭证。信令和媒体位于 Windows 本机回环，浏览器用 440 Hz 音源在接收端验证实际音频解码。 受保护构建 · 环境与输入哈希 · 原版环境

| 用例 | `/rtc/v1` | `/rtc` |
| --- | --- | --- |
| 原版 Go | 通过 | 通过 |
| 受保护 Go | 通过 | 通过 |

- 受保护 Go 的两种路径分别验证两席在正确节点预检得到 `200`，在备用节点预检和真实 WebSocket 升级都得到 `403`。正确节点对缺失凭证的预检与升级均返回 `401`。两席用 SDK 在正确节点实际入会，发布明确标记为 `Microphone` 的 Opus 音轨。
- 四组 SDK 用例均观察到 `ReconnectResponse#19` 在客户端 `SyncState#12` 之前。软恢复保留发布席 SID，接收端在原音频统计 ID 上收到新增可解码样本。
- 原版通过管理 API 移除发布参与者，受保护用例通过终止并替换实际媒体进程清除两席状态。受保护进程保持原信令端口，接管对账未启用。四组用例均观察到过期恢复的 `Leave#8` 带 `STATE_MISMATCH / RECONNECT`，随后新连接先收到 `Join#1`，发布席以新 SID 恢复，接收端在新的音频统计 ID 上实际解码。受保护用例额外核实接收席也更新了 SID，PostgreSQL 中通话仍保持原节点和房间代次。

首次启动时 PowerShell 解析到两个 `node.exe`，导致子进程启动失败。修正可执行路径后，未声明来源的测试音轨被音频席位的麦克风限定拒绝。共用夹具显式声明麦克风来源后完成四组正式复跑。 启动失败记录 · 发布拒绝记录 · 原版退出码 · 受保护退出码

本轮范围为 S01–S02 的 Go 回环信令和音频对照。Rust SFU 差分、受限网络、产品自动切换与独立验收继续使用各自的验收场景。

## 复现

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-r0/run-roomservice-reference-windows.ps1 `
    -StockBinary $stock -ChromiumExecutable $chrome -EvidencePath $stockEvidence -Signaling
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -ProtectedLiveKit $protected -SignalRecoveryChromium $chrome `
    -EvidencePath $protectedEvidence
```

为两条命令分别使用新的证据目录并添加 `-LegacySignaling` 可重跑 `/rtc`。默认 SDK 路径为 `/rtc/v1`。
