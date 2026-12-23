# Windows RTC 直聊语音接入自测

2026-12-20（Asia/Shanghai）。使用 Electron 45.7.0 Windows x64 目录包，以及 P0 固定 `livekit-client` 2.26.3。两个打包应用登录各自真实的隔离账号，从产品 UI 发起、接听、申请麦克风与离开。同一固定 LiveKit 源码和受保护 overlay 构建 Windows 本机测试节点，实际控制面仍由隔离的 Identity、Collaboration、PostgreSQL、Outbox、Redis、NATS 与双 Gateway 提供。Windows 麦克风测试使用 Chromium 合成源，WSS 使用夹具证书的精确 SPKI 信任，正式证书链和 TURN/TLS 在原计划中独立验证。

| 项目 | 证据 |
|---|---|
| 权限和 IPC 策略 | 真实签发 URL 必须命中 Main 进程配置的 WSS origin。普通聊天请求拒绝私有媒体凭证路径。RTC 权限检查拒绝错误 origin、子 frame、视频和混合媒体。26 项命令/协议/状态测试及 7 项安全策略测试通过。命令与协议 · 安全 |
| 建连故障定位 | 打包 HTML 的固定 CSP 与 Main 白名单叠加，第一轮没有实际信令请求。对齐后两端实际完成 WSS 101，随后 WSL 容器转发的 UDP 候选配对一直停在 checking。最终换用同源的受保护 Go Windows 夹具验证本机 UDP。CSP 失败 · UDP 隔离故障 |
| 双端实播与清理 | 两端的真实 WSS、UDP 候选、入站音频采样/能量与播放进度均通过。通话权威状态从 `active` 变为 `ended`，终因为 `left`。离开后音轨结束、播放元素清空及麦克风权限撤出。非配置目标触发 CSP 拒绝。桌面 · 后端 |
| 实际权限与关闭麦克风 | 未授权时拒绝音频采集。通话期间拒绝摄像头和混合音视频请求，用户开启麦克风后产生真实采集音轨。关闭后原音轨进入 `ended`，重新通过授权再开启后产生新的活动采集音轨。桌面 |

最终 Windows 包构建 与 Go 构建 记录产物对象和哈希，端到端运行环境 绑定两类程序。变更文件 lint 通过。Lint

此阶段覆盖直聊语音的控制、建连、双向解码播放和许可生命周期。真实实体麦克风与扬声器、来电提示音、双向视频、共享、TURN/TLS、容量及独立验收继续按 [RTC 验收计划](../../../rtc-acceptance-plan.md) 执行。

```powershell
pnpm --dir syncwave-web pack:dir "--config.directories.output=<isolated-package-directory>"
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -CallDelivery -CallRealtime -DesktopRtcExecutable <packaged-executable> -DesktopRtcAudio -EvidencePath <evidence>
```
