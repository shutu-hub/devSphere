# Windows 打包客户端自动媒体接管

2026-12-21（Asia/Shanghai）。使用实际 Windows x64 Electron 目录包、同机的两个受保护 Go LiveKit 程序、真实 Identity、PostgreSQL、NATS Outbox、RTC Router 与 Gateway。两套独立 WSS 信令入口各自绑定媒体节点，使用隔离信令证书。媒体源为夹具的可重复麦克风和摄像头源，媒体采集、发布、传输、订阅、端上音频播放及视频渲染均由实际打包程序执行。 打包 · 主测试环境 · 静音环境

端上观察终止前的实际 UDP 候选对，用它确定当前所有者，并通过该节点的进程句柄终止。两个客户端都从实际 Gateway WebSocket 收到本设备第 2 代呼叫更新，关闭原 Room 的采集轨并自动走各自的授权。新节点通过实际选中 UDP 端口及接收 RTP 解码确认。计时从发起终止前开始，到两个端点均通过新路径的解码与播放断言、释放旧轨并确认收到第 2 代为止。

| 双端场景 | 观测恢复上界 | 实际结果 |
| --- | ---: | --- |
| 两端麦克风和摄像头开启 | 2,680 ms | 两侧重新采集，双向音频播放和双向视频呈现。 |
| 一端麦克风先开启后静音 | 2,576 ms | 静音端只重新采集摄像头，双向视频继续。原未静音端仍发布音频，远端播放。 |

两个场景均保留呼叫 ID、原接通时间和席位约束，PostgreSQL 确认代次为 2、同一呼叫保持 active、双方席位媒体恢复为 connected。离开后通话按原合同结束，旧媒体资源清理，测试与外层 PowerShell 均退出 0。 双端播放与选路 · 双端权威证据 · 静音证明 · 静音权威证据 · 退出码

## 早期失败与修正

最初打包测试的异步统计探针过早返回，权威端仍为第 1 代，整轮失败。改为等待每次实际 `getStats()` 返回，并逐端检查目标端口、旧轨、新轨与播放。后续轮次已通过真实媒体及权威断言，第一次收尾因重复等待已关闭的节点进程超时。将进程退出时的 `close` 结果从创建开始保留。最后在媒体断言之外，增加已验证的新代次 WebSocket 投递证据，按 IPC 帧包装和 JSON 字符串格式解析。 早期权威失败 · 媒体通过但收尾超时 · 初次通知探针

这里的两次恢复是目标设备路径的同机功能实测。独立受限网络、正式负载机容量、长期 Soak、完整故障轮与独立验收继续按 [验收计划](../../../rtc-acceptance-plan.md)。

## 复现

在项目根目录指定隔离工具链 `$native`、目录包输出 `$package`、受保护 Go 可执行文件 `$protected` 和新证据目录 `$evidence`。

```powershell
pnpm --dir syncwave-web pack:dir "--config.directories.output=$package"
$desktop = Join-Path $package 'win-unpacked/同频.exe'
foreach ($scenario in 'failover', 'failover-muted') {
    pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
        -ToolchainPath $native -ProtectedLiveKit $protected -DesktopExecutable $desktop `
        -DesktopScenario $scenario -EvidencePath (Join-Path $evidence $scenario)
}
```
