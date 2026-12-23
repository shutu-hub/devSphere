# R0 Windows 双 Chromium 发布与订阅

2026-12-20（Asia/Shanghai）。在同一台 Windows 主机，沿用固定候选 `str0m 0.26.0`、`webrtc-rs/rtc 0.21.4`、Chromium `159.0.8154.60`、Rust `1.93.0` 和 Pion TURN `v5.1.3`。用两份 Chromium 浏览器上下文、两条 Rust PeerConnection 和两个 IPv4 loopback UDP 端口建立独立的 DTLS/SRTP 会话。原生进程把发布端解密后的 Opus/VP8 RTP 写入订阅端独立的发送轨道，各出站连接使用各自协商得到的 payload type 和 SSRC。 环境与命令 · 锁定构建 · 文件哈希

先建立只有 `recvonly` 轨道的订阅端并检查无入站 RTP，再与只有 `sendonly` 的发布端协商。客户端渲染音频验证 440 Hz 原信号，解码和呈现 320×180 的运动视频。随后只重启订阅端 ICE。要求双方 ICE 凭据变化，选中成功探测的新代次候选对，并在新代次取基线后再计算解码增量。发布端在前后两个观测点沿用同一代次、候选对和音视频 SSRC，发包计数继续增加。最后由发布端卸下两条发送轨道，要求订阅端保持同一代次连接，并在三秒内出现至少 800 ms 的连续采样窗口，原生转发与浏览器接收的音视频包计数均不增加。

| 路径 | 双端用例通过 | 重启后最少非掩蔽音频样本 | 重启后最少视频解码 / 呈现帧 | 两种顺序原始数据 |
| --- | ---: | ---: | ---: | --- |
| UDP 直连 | 4/4 | 25,746 | 14 / 13 | 先 str0m · 先 rtc |
| TURN/UDP | 4/4 | 25,920 | 13 / 13 | 先 str0m · 先 rtc |
| TURN/TCP | 4/4 | 25,920 | 13 / 12 | 先 str0m · 先 rtc |

12 次双端运行均观测到订阅端选中新候选对。围绕重启的两个采样点之间，发布端至少新增 33 个音频包和 17 个视频包。停止发布后按约 100 ms 取样，最后一次计数变化的观测点在 251–522 ms，后续稳定窗口为 814–915 ms。TURN 模式的发布端与订阅端均使用 `relay` 候选，`relayProtocol` 分别为 `udp` 和 `tcp`。TCP 模式验证的是客户端到 TURN 的 TCP 连接，TURN 到 Rust 媒体节点仍为 UDP。两种中继各自的两轮均记录了 10 次 Pion TURN 分配。单连接回送的 UDP 直连和 TURN/UDP 共 4/4 回归通过。 退出码 · TCP 分配 · UDP 分配 · 直连回归 · 中继回归

## 历史失败与复测范围

开发首轮测试把排空点定在停止发布后 400 ms，`rtc` 在该点之后收到一个包。后续改用有界时间内连续观测两套包计数。第一组完整运行中，`rtc` 的一个 TURN/UDP 用例在已通过重启后音视频解码后，于发布停止阶段未满足订阅端传输断言。该轮为 7/8，退出 1。失败时缺少传输快照，无法从该次记录区分 ICE 状态、候选对状态和代次。加入状态及计数诊断后，同一 Rust 构建按两种顺序复验直连和 TURN/UDP，8/8 通过。扩展 TURN/TCP 后重跑三种传输，12/12 通过。 首轮失败原始输出 · 首轮退出码 · 诊断复测退出码

此证据覆盖一个发布端、一个订阅端、Windows 本机 IPv4 和 Opus/VP8。R0 选型继续验证丢包与 NACK/RTX/关键帧反馈、剩余编解码档、TURN/TLS 及剩余网络条件。 [R0 任务](../../../../../openspec/changes/rtc-rust-sfu/tasks.md)

## 复现

沿用 [Windows 编译环境](../20261220-r0-chromium-loopback/REPORT.md)。在项目根目录将 `$chrome` 和 `$peer` 指向固定 Chromium 和重新编译的 Rust 可执行文件，各命令交换 `str0m rtc` 顺序再执行一次。

```powershell
$browser = (Resolve-Path 'syncwave-web/tests/rtc-p0/rust-browser-peer.mjs').Path
$turn = (Resolve-Path 'syncwave-rust/tests/fixture/rtc-r0/browser_peer_turn.go').Path
$node = (Get-Command node.exe).Source
& $node $browser $chrome $peer --bridge str0m rtc
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
foreach ($transport in 'udp', 'tcp') {
    $env:SYNCWAVE_R0_TURN_TRANSPORT = $transport
    go.exe -C research/repos/livekit run -mod=readonly $turn $node $browser $chrome $peer --bridge str0m rtc
}
```
