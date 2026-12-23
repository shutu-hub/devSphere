# Windows 直聊视频自测

2026-12-20（Asia/Shanghai）。两个本轮打包的 Electron Windows x64 应用连接按固定上游和新额度 overlay 构建的受保护 Go 媒体节点。业务和授权使用独立的真实 Identity、Collaboration、PostgreSQL、Outbox、Redis、JetStream 与双 Gateway。测试使用 Chromium 合成设备与隔离信令证书，采用实际 WSS 和本机 UDP。

- 两端由真实 UI 发起和接听视频呼叫。摄像头默认关闭，直接采集请求被拒。用户动作经 Main 对新签发 JWT 来源复核后开启摄像头。音频呼叫的真实授权拒绝相机。端到端
- 两端取得真实远端视频，观察实际 `framesDecoded`、视频尺寸和播放进度。关闭一端摄像头后该采集轨道结束，对端视频撤下，重新开启后视频再次解码。结束通话后摄像头轨道和播放元素清理。端到端 · 权威状态
- 同轮复验实际音频、信令、实时授权、限权、离开及轨道清理。32 项定向 Node 测试、部署包构建和变更文件 lint 通过。构建 · Node 测试 · Lint

Windows 包和 Go 节点哈希见 运行环境 和 固定构建。物理设备、群聊满载、可信 TURN/TLS 和独立验收继续按 [RTC 验收计划](../../../rtc-acceptance-plan.md) 执行。

```powershell
pnpm --dir syncwave-web pack:dir "--config.directories.output=<isolated-package-directory>"
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -CallDelivery -CallRealtime -DesktopRtcExecutable <packaged-executable> -DesktopRtcAudio -DesktopRtcVideo -EvidencePath <video-evidence>
```
