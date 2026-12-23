# R0 Windows 端到端 RTCP FIR

2026-12-20（Asia/Shanghai）。用固定 Chromium `159.0.8154.60` 发布真实 Opus 与 VP8，独立 Pion 订阅端使用 LiveKit 固定模块中的 `github.com/livekit/webrtc-pion/v4` `v4.2.25-warp.5`。两个独立 DTLS/SRTP 连接由原生 `str0m 0.26.0` 或 `webrtc-rs/rtc 0.21.4` 桥接。Pion 在观察到真实 RTP SSRC 后，通过自己的 SRTCP 传输发送 Full Intra Request。两个方向的 SDP offer/answer 均明确协商 `ccm fir`。 环境 · Rust 构建 · 哈希

| 场景 | 结果 |
| --- | --- |
| 两种候选顺序、两次不同序号的发送请求 | 4/4 双端用例各通过两次请求。8 次 FIR 都由 Rust 接收并按 FIR 格式交付 Chromium 发布端。每次浏览器统计新增一次 FIR，新增编码关键帧，Pion 收到新关键帧后把真实 VP8 负载交给 Chromium `VideoDecoder` 解码为 320×180。两条传输保持连接，音频 RTP 继续接收。 |
| 请求音频 SSRC | 4/4。Pion 在已建真实传输上发送 FIR，候选的目标视频 FIR 接收和上游转发计数均未增加。 |
| 显式退订后请求原视频 SSRC | 4/4。Pion 在保持连接的条件下请求旧轨，Rust 向上游的 FIR 计数未增加。发布端保持原选路并继续发送，两类订阅 RTP 计数均无新增。 |
| VP8 PLI、TWCC/RTX、H.264 Main mode `0` | 6/6 回归通过。 |

最终矩阵五个命令均退出 0。新 FIR 的间隔实测为 605–619 ms。首轮未对两个独立请求设置间隔，`rtc` 的第二次请求在原生接收、转发、发布端 FIR 计数三个采样点均增加 1，编码与解码关键帧计数在观察窗口内保持不变。该轮保留退出 1。最终用例分别核验间隔内各次反馈和编码输出。密集反馈、重复序号和回绕仍可按后续协议差分展开。 首轮结果 · 退出码 · 先 str0m · 先 rtc · VP8 回归 · TWCC/RTX 回归 · H.264 回归

`str0m` 直接使用出站轨的 `KeyframeRequest` 事件和发布源流的 `request_keyframe(Fir)`。`rtc` 需显式注册 `ccm fir`，筛选针对当前视频 SSRC 的反馈并标记 `DeliverToApplication`，再用 `write_rtcp` 和发布源真实 SSRC 构建上游 FIR。本轮仅在隔离媒体夹具验证，产品撤权和媒体基准仍使用原验收计划判定。

## 复现

沿用 [Windows 构建环境](../20261220-r0-chromium-loopback/REPORT.md)。设 `$chrome`、`$peer`、`$fir` 分别为固定 Chromium、已构建 Rust 程序和隔离目录下的 Pion 探针产物路径。

```powershell
$browser = (Resolve-Path 'syncwave-web/tests/rtc-p0/rust-browser-peer.mjs').Path
$probe = (Resolve-Path 'syncwave-rust/tests/fixture/rtc-r0/browser_peer_fir.go').Path
$node = (Get-Command node.exe).Source
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
go.exe -C research/repos/livekit build -mod=readonly -o $fir $probe
& $node $browser $chrome $peer --bridge "--fir-subscriber=$fir" str0m rtc
& $node $browser $chrome $peer --bridge "--fir-subscriber=$fir" rtc str0m
```
