# R0 双 Chromium 的 VP8 丢包与反馈

2026-12-20（Asia/Shanghai）。沿用 Windows 原生 `str0m 0.26.0`、`webrtc-rs/rtc 0.21.4`、Chromium `159.0.8154.60` 和 Pion TURN `v5.1.3` 的双连接夹具。浏览器生成并解码真实 Opus/VP8。丢包发生在订阅端出口，Rust 底座已经生成 SRTP 数据报后，夹具按 SDP 协商的 VP8/RTX payload type 处理对应 UDP 数据报。它记录丢包序号、时间戳、SSRC、重发与浏览器收发统计。发布端上行、音频、DTLS、STUN 和 RTCP 路径保持正常运行。 环境 · 锁定构建 · 哈希

| 场景 | 用例结果 | 观察 |
| --- | ---: | --- |
| 建立媒体后丢一个 VP8 主流包，UDP 直连，交换两候选顺序 | 4/4 | 每次一个 NACK、一个同时间戳且不同 SSRC 的出站 RTX，Chromium 收到一个 RTX。主 SSRC 未重发原包，新增 13–17 个解码帧，音频至少新增 24,000 个非掩蔽样本。 |
| 发布开始时停发订阅端 VP8 主流和 RTX 1,600 ms，UDP 直连，交换两候选顺序 | 4/4 | 共覆盖每次丢弃 36–43 个主流包，逐次核对浏览器发送、Rust 收到并向发布端转发、发布端收到的 PLI。发布端生成新关键帧，订阅端实际解码并在恢复出站后新增至少 8 个呈现帧。 |
| 同一启动丢包，TURN/UDP | 2/2 | 两候选的发布端分别收到 3 次和 2 次 PLI，订阅端新增 9 和 11 帧。Pion 记录 10 次中继分配。 |
| 播放稳定后停发订阅端视频 1,600 ms，UDP 直连 | 2/2 | 两套底座共观测到 1,205–1,574 ms 的呈现空窗，音频继续解码。恢复出站后新增 9–10 个呈现帧。该刺激未触发 PLI。 |
| TURN/TCP 双客户端无丢包回归 | 2/2 | 重新验证中继选路、订阅端 ICE 重启和发布停止后的排空。 |

七个命令本轮均退出 0，共 14 个候选用例。模式执行顺序、路由、丢包与传播计数、解码和音频采样保存在逐次 JSON。 退出码 · 单包 A · 单包 B · 启动 A · 启动 B · 中继启动 · 稳态突发 · 回归

## 失败基线与适配差异

- `str0m` 通过底座配置开启 VP8 的 RTX，发送时标记视频为可重传。`rtc` 夹具初版有 NACK 响应和主 SSRC 重发，但 SDP 缺少 RTX。为 VP8 注册 `apt` 并给测试发送轨分配独立 RTX SSRC 后，真实浏览器收到了 RTX。 旧配置的单包证据 · 显式启用 RTX 的首轮证据
- `rtc` 原始 RTCP 链末端按设计消费未标记的反馈。首次启动丢包中，Chromium 发出 28 次 PLI，`poll_read` 未交付，首帧未恢复。适配器在现有拦截链靠应用端的位置筛选目标视频 SSRC，将匹配的 PLI 标为 `DeliverToApplication`。回复上游时通过原生 `write_rtcp` 指向发布轨的真实 SSRC。`str0m` 则直接消费其 `KeyframeRequest` 事件并调用入站流 `request_keyframe`。复验核对两端浏览器与原生转发计数。 启动失败基线
- 历史单包轮的 `rtc` 用例通过重传和解码，但发布端采样时选中候选对暂报 `in-progress`。同一候选对、ICE 与连接状态保持，音视频出站计数继续增加。夹具复验要求同一候选对和代次在观察期内保持连接，重启后再次核验 `succeeded`。 历史快照
- 首次稳态突发的 PLI 假设也被实际结果否定。已建立的两个解码器均可在该输入下自行恢复，启动缺失关键帧使用独立用例检验 PLI。 稳态首轮

这批结果用于 Windows 本机 R0 的 NACK/RTX 和 PLI 选型证据。其余编解码、FIR 与传输反馈、真实 TURN/TLS 和弱网档仍按 R0 矩阵继续取证。毫秒数是夹具采样值，正式等质量 A/B 和容量结论使用冻结环境。

## 复现

沿用 [Windows 构建环境](../20261220-r0-chromium-loopback/REPORT.md)。在项目根目录令 `$chrome` 和 `$peer` 指向 Chromium 和新编译的 Rust 原生程序，按以下方式运行。直连单包和启动丢包另用 `rtc str0m` 顺序复跑。

```powershell
$browser = (Resolve-Path 'syncwave-web/tests/rtc-p0/rust-browser-peer.mjs').Path
$turn = (Resolve-Path 'syncwave-rust/tests/fixture/rtc-r0/browser_peer_turn.go').Path
$node = (Get-Command node.exe).Source
& $node $browser $chrome $peer --bridge --loss str0m rtc
& $node $browser $chrome $peer --bridge --startup-loss str0m rtc
& $node $browser $chrome $peer --bridge --burst str0m rtc
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
$env:SYNCWAVE_R0_TURN_TRANSPORT = 'udp'
go.exe -C research/repos/livekit run -mod=readonly $turn $node $browser $chrome $peer --bridge --startup-loss rtc str0m
$env:SYNCWAVE_R0_TURN_TRANSPORT = 'tcp'
go.exe -C research/repos/livekit run -mod=readonly $turn $node $browser $chrome $peer --bridge str0m rtc
```
