# R0 Rust 底座弱网对照

2026-12-21（Asia/Shanghai）。固定 Windows Chromium `159.0.8154.60`、Rust `1.93.0`、`str0m 0.26.0`、`webrtc-rs/rtc 0.21.4`。两个实际浏览器经独立 DTLS/SRTP 会话发布和订阅 Opus、VP8。原生夹具只对订阅端的 UDP socket 双向施加每方向 75 ms 基础延迟、均匀 ±30 ms 抖动、独立种子的 3% 随机丢包和每方向 2 Mbps 串行化。IPv4 和 UDP 头计入串行化，队列以时长和数据报数量限制。TURN/UDP 轮使用真实 Pion TURN，扰动作用于 TURN 中继到 Rust 节点的一段，Chrome 选择的候选对为 `relay`，`relayProtocol=udp`。 环境 · 原生锁定构建 · 输入哈希

每轮先检查健康 3 个约一秒窗口，再保持弱网 8 个窗口，恢复正常路径后复查 3 个窗口。每个窗口要求至少 24,000 个非掩蔽音频样本、6 个解码帧和 6 个呈现帧，并持续收到正确音调和 320×180 画面。弱网与恢复期间检查订阅端沿用原 ICE 代次、候选对和 DTLS/SRTP，发布端前后 SSRC 与传输一致且持续发包。恢复后要求双向队列都排空并逐项核对数据报数。随后先重启订阅端 ICE，再跑已存在的正常重连与停止发布回归。带宽排队及丢弃记账有单独的确定性饱和用例。 队列验证 · 逐轮数据

| 场景 | `str0m` | `webrtc-rs/rtc` | 证据 |
| --- | ---: | ---: | --- |
| UDP 直连，两种种子 | 2/2 | 2/2 | 513 · 997 |
| TURN/UDP，种子 513，交换执行顺序 | 1/2 | 2/2 | 首轮 · 反序复验 |
| TURN/UDP，种子 997，同序复验 | 2/2 | 2/2 | 首轮 · 同序复验 |
| 无弱网的双端直连回归 | 1/1 | 1/1 | 回归 |

正式弱网矩阵 **11/12**。通过样本的每窗口最少非掩蔽音频为 42,650、最少呈现帧为 14。有 35 个窗口观测到所选候选对响应计数增长，Chromium 报告的 RTT 为 105–198 ms。`str0m` 的 TURN/UDP 513 失败窗口长约 1,010 ms，收到 47,507 个有效音频样本，解码 21 帧、呈现 5 帧，播放器报告丢弃 16 帧。交换执行顺序后该用例通过，呈现不足的条件仍待定位。 正式退出码 · 实际 TURN 分配

最初矩阵使用帧回调执行次数记录呈现，完成 7/8。失败窗口解码 25 帧，记录到 3 次回调。正式复跑使用 Chromium 元数据的 `presentedFrames`，另外保存回调数和播放器丢弃帧数。两轮原始失败均保留。 初始退出码 · 初始失败 · 正式失败

首次构建使用项目通用离线缓存，因未缓存 `sansio` 退出。复跑切回之前验证过的 R0 离线缓存，保留原 Cargo 锁文件。 首次构建 · 锁定依赖构建

此项覆盖 R0 同机订阅链路受控弱网。可信 TURN/TLS、独立受限网络和正式 Go/Rust 等质量对照依原门槛继续验收。

## 复现

用仓库的 `build-browser-peer-windows.ps1` 按 `environment.txt` 的提交与本机锁定工具链构建，随后运行两种种子并交换两个引擎的顺序。

```powershell
$browser = (Resolve-Path 'syncwave-web/tests/rtc-p0/rust-browser-peer.mjs').Path
$turn = (Resolve-Path 'syncwave-rust/tests/fixture/rtc-r0/browser_peer_turn.go').Path
& $node $browser $chrome $peer --bridge --weak-subscriber=513 str0m rtc
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
$env:SYNCWAVE_R0_TURN_TRANSPORT = 'udp'
go.exe -C research/repos/livekit run -mod=readonly $turn $node $browser $chrome $peer `
    --bridge --weak-subscriber=513 rtc str0m
```
