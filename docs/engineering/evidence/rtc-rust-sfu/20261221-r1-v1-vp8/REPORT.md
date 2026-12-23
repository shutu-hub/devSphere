# R1 v1 VP8 摄像头发布、重订阅与回收

2026-12-21（Asia/Shanghai）。在 Windows 隔离夹具使用固定受保护 Go LiveKit、Rust SFU、Chromium `159.0.8154.60` 和官方 `livekit-client@2.26.3`。真实 PostgreSQL、Redis、NATS JetStream、Identity 和 Collaboration 参与授权，夹具在视频通话范围下领取两席签名令牌。两席经真实 WSS 入会，并在单 PeerConnection 上发送真实 SRTP。摄像头源为浏览器的 320×240、15 fps 变化画布。接收端通过 WebRTC 统计和实际播放元素分别验证 VP8 解码、关键帧、像素变化及分辨率。 锁定构建 · 源码哈希

每个引擎先验证双向 Opus 发布和订阅，再保留两条音频流验证 VP8。视频在手动订阅前无入站 RTP，订阅后收到至少六个展示帧且包含两种画面，经取消订阅后接收计数停止，同时发送端继续发包。重新订阅恢复图像。SDK 取消发布后，对端名册移除原轨，随后同一席重新发布取得新 SID 并恢复实际播放。Rust 发布者的浏览器统计记录到实际入站 RTCP PLI。

| 同配置复跑 | Go 展示帧（首次 / 再订阅 / 重新发布） | Rust 展示帧（首次 / 再订阅 / 重新发布） | Rust 发布端入站 PLI | 登出 / 权威链路断开至 WSS 关闭 |
| --- | ---: | ---: | ---: | ---: |
| 第一轮 | 6 / 6 / 6 | 6 / 7 / 6 | 2 | 246 ms / 1,536 ms |
| 第二轮 | 6 / 6 / 7 | 6 / 6 / 7 | 2 | 9 ms / 2 ms |

两轮均通过。登出后接收端观察到音视频停流、名册移除源，存活席心跳正常。权威链路断开后存量 WSS 关闭，仍在有效期的凭证向 Go 和 Rust 新准入均返回 `503`。 第一轮 · 第二轮 · 环境一 · 环境二 · 退出码

首轮使用底座默认编解码器集合，Chromium 拒绝 Rust Answer。媒体段记录显示同一段中重复声明 VP9 payload type 98。Rust 改为显式注册已实现的 Opus 和 VP8。另一复跑的画面、音频与存量 WSS 失联断言通过，最后一次新准入 HTTP 检查遇到起始令牌自然过期并收到 `401`。夹具改为在 SDK 入会与注销/失联阶段分别向 Collaboration 领证，让最后的 HTTP `503` 断言实际测量权威链路断开。 默认编解码器失败 · 令牌过期的失败记录

两轮的 Chromium 临时配置目录由夹具删除，Windows 用户和机器根存储均未安装夹具根证书，签名私钥均已清理。最早外层超时的试验留下一个无运行进程的临时配置目录，运行策略拒绝递归删除该目录，已单独删除其中的证书信任数据库。 信任清理

本轮为作者自测，只覆盖 v1 在环回 UDP 的单向 VP8 摄像头、双向 Opus 与显式订阅生命周期。真实摄像头和 Electron、弱网/TURN、H.264、共享、分层、RTX/NACK、故意丢帧触发的下行 PLI 转发，以及 M05 的满额并发和首包前取消继续按原计划取证。存量 WSS 关闭时间和客户端停流观察不能替代 SFU 最后一包的独立撤权计时。

## 复现

```powershell
cargo build --manifest-path syncwave-rust/Cargo.toml --locked --offline -p syncwave-sfu
$cert = & syncwave-rust/tests/fixture/rtc-p0/new-turn-test-certificate-windows.ps1 `
    -EvidencePath $certificateEvidence
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -ProtectedLiveKit $protected -RustSfuBinary $rustSfu `
    -RustSdkChromium $chrome -RustSfuWssCertificate $cert -RustSfuOpus -RustSfuVp8 `
    -EvidencePath $evidence
```
