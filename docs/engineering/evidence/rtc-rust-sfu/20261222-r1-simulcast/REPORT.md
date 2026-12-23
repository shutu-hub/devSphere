# Rust SFU 官方 SDK 分层转发基线

使用固定官方 SDK、Windows Chromium、真实 Identity/Collaboration 及受保护 Go 对照。摄像头用合成画布产生可验证的动态内容，实际经 VP8、DTLS/SRTP 和节点转发。用同一订阅先呈现 640×360，再由 SDK 请求 LOW（320×180）和 HIGH（640×360）。每次变更至少新增 6 帧实际呈现并保持原下行 SSRC，同时核对发布端实际编码 RID `q` 与 `h`。这组双席直连先验证显式选择层，双接收端弱网按 M03 后续验证。

| 轮次 | 结果 |
| --- | --- |
| 初次夹具运行 | 参数没有进入隔离的 Node 进程，实际走原单层路径。作为单层回归通过，分层缺证。 日志 |
| 原 Rust 构建，分层开关生效 | Go 实际降层 463 ms、回切 362 ms，保持同一 SSRC。Rust 在摄像头发布时被 Chromium 拒绝，SDP 的 simulcast 媒体段未协商 RID 头扩展。退出 1。 日志 · 环境及哈希 |
| Rust 注册底座的 MID、RID 与修复 RID 扩展后 | 发布端实际编码 `q`、`h` 各 106 帧，Rust 订阅端有 99 帧高层实际呈现。发出 LOW 后 6,519 ms 仍为 640×360，断言失败，退出 1。对照 Go 降层 452 ms、回切 380 ms。 日志 · 环境 · 构建 · 单元 8/8 · 源码哈希 |

此时仅协商通过。旧发布状态仍只接受首个媒体 SSRC，信令分派未消费 `UpdateTrackSettings`。

## Rust 显式切层复验

Rust 以真实 SDP 协商的 VP8 RID 集为边界，按 RID 绑定主 SSRC、重排和请求关键帧。收到显式质量后，订阅保持当前编码直至目标层独立画面到达。切层维持同一 SSRC，衔接下行 RTP 序号、时间戳及 VP8 PictureID、TL0 和 KEYIDX。单元覆盖时钟空间切换、序号与 PictureID 回绕、同帧分片和损失造成的序号间隔。 构建 · 单元 10/10 · 源码哈希

| 轮次 | Go LOW / HIGH | Rust LOW / HIGH | Rust 注销到原 WSS 关闭 |
| --- | ---: | ---: | ---: |
| 首轮 | 789 / 457 ms | 463 / 368 ms | 129 ms |
| 重复轮 | 840 / 1,240 ms | 470 / 361 ms | 202 ms |

两轮都通过。每次实际呈现目标尺寸且新增至少 6 帧，保持原下行 SSRC，同时确认发布端实际编码两个 RID。Rust 两轮均通过退订、重订阅、重新发布和注销后的音视频停流。时延为 SDK 发请求至观察到目标和帧数条件的上界。当前仍需执行按带宽独立退化、尺寸约束、共享画质和群组负载用例。 首轮环境 · 重复轮环境 · 子进程退出码

同一构建还通过单层 VP8 和 H.264 受限基线的上、下行实际 RTX。暂扣实际重传的注销测试在权威注销后分别于 212 ms、138 ms 观察到最后一个主流或 RTX 包，两轮均满足 3 秒门槛。 VP8 · H.264

## 复现

沿用 [R1 Windows 原生夹具](../20261222-r1-video-pacing/REPORT.md#复现) 的固定工具链、Chromium、受保护 Go 二进制及临时测试证书。为每次运行指定独立目录。夹具要求实际取得每引擎两条切层记录才判为通过。

```powershell
$runner = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
& $runner @base -RustSfuOpus -RustSfuVp8 -RustSfuSimulcast -EvidencePath $evidence
```
