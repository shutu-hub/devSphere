# R0 Windows 双端 TWCC 与订阅退出

2026-12-20（Asia/Shanghai）。使用固定的 Windows 原生候选 `str0m 0.26.0`、`webrtc-rs/rtc 0.21.4`、Chromium `159.0.8154.60` 和 Pion TURN `v5.1.3`。双客户端夹具继续检查真实 Opus/VP8 解码、ICE 重启后重新选路与新增解码、停止发布时的接收与转发计数。 环境 · 构建 · 哈希 · 退出码

在同一连接的 UDP 数据报记录协商的传输序号，在候选底座已解密的 RTCP 层读取 TWCC 状态。将发布端的浏览器→Rust 数据报与 Rust→浏览器反馈对齐，将订阅端的 Rust→浏览器数据报与浏览器→Rust 反馈对齐。统计不同的已匹配序号，包括测试期间的 RTP 探测。单包丢失时同时核对被丢弃的传输序号、对端报告的丢失、NACK/RTX 和解码恢复。ICE 重启用例继续要求反馈进度与新增解码。

| 场景 | 结果 | 观察 |
| --- | ---: | --- |
| 默认配置观察，UDP 直连 | 2/2 完成 | `str0m` 双向有匹配序号。`rtc` 默认拦截链核对到 190 个已反馈的浏览器上行序号，Rust 下行的 TWCC 标记与浏览器返回报告均为 0。两套底座保留真实媒体播放与重启。 |
| 启用原生拥塞控制，UDP 直连、TURN/UDP、TURN/TCP | 6/6 | 两套底座均出现双向匹配反馈，重启后继续推进。TURN 两种传输各记录 10 次分配。 |
| 同一 VP8 单包丢失，UDP 直连，交换候选顺序 | 4/4 | 实际丢弃的传输序号 `63`、`47`、`44`、`60` 分别出现在浏览器 TWCC 的未收到状态，相应 RTP 均通过 NACK/RTX 恢复并继续解码。 |
| 原有 VP8 PLI 和 H.264 Main mode `0` 回归 | 4/4 | 继续核对实际媒体与之前记录的反馈、重启和排空行为。 |

启用的 10 个用例在第一次观察中至少匹配 56 个发布上行序号和 37 个订阅下行序号，在重启阶段至少又匹配 47 个上行和 39 个下行序号。`str0m` 本轮事件报告配置的 400,000 bps 起始值，采样点保持该值。`rtc` 的原生统计在最终矩阵的各采样点出现约 156–331 kbit/s 的目标值变化。等质量弱网和容量测试仍使用既定 R2 条件。 默认配置 · 直连 · 丢包 A · 丢包 B · TURN/UDP · TURN/TCP · VP8 回归 · H.264 回归

## 生命周期边界

拥塞控制首轮，`str0m` 已通过双向反馈及 ICE 重启。发布端仅停止采集时，Rust 转发计数停在 60 音频包、30 视频包，订阅端仍持续收到视频 RTX 类探测，未达到三秒内出现 800 ms 无新增 RTP 的门槛。`rtc` 在同一首轮通过停止发布用例。 首轮失败及计数 · 首轮退出码

复验保留原接收计数断言。停止发布后，夹具显式移除两条订阅者发送轨，释放候选内的发送与探测状态，并停止继续转发该订阅。`str0m` 移除相应媒体与流，`rtc` 通过 `remove_track` 停止对应 sender。10 个启用用例的连接仍保持同一选路，且各得到 870–894 ms 的零新增接收和转发包窗口。正式产品的撤权、在途流量上界、节点失联及安全回退由产品验收独立验证。

## 复现

沿用 [Windows 构建环境](../20261220-r0-chromium-loopback/REPORT.md)。在项目根目录令 `$chrome` 和 `$peer` 指向固定 Chromium 和编译产物。

```powershell
$browser = (Resolve-Path 'syncwave-web/tests/rtc-p0/rust-browser-peer.mjs').Path
$turn = (Resolve-Path 'syncwave-rust/tests/fixture/rtc-r0/browser_peer_turn.go').Path
$node = (Get-Command node.exe).Source
& $node $browser $chrome $peer --bridge --twcc-default str0m rtc
& $node $browser $chrome $peer --bridge --twcc str0m rtc
& $node $browser $chrome $peer --bridge --twcc --loss rtc str0m
& $node $browser $chrome $peer --bridge --twcc --loss str0m rtc
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
foreach ($transport in 'udp', 'tcp') {
    $env:SYNCWAVE_R0_TURN_TRANSPORT = $transport
    go.exe -C research/repos/livekit run -mod=readonly $turn $node $browser $chrome $peer --bridge --twcc rtc str0m
}
```
