# R0 Windows 双 Chromium 的 H.264 互通

2026-12-20（Asia/Shanghai）。继续使用相同的独立发布端与订阅端、两条 Rust PeerConnection、Windows 原生 `str0m 0.26.0` 与 `webrtc-rs/rtc 0.21.4`、固定 Chromium `159.0.8154.60` 和真实 Pion TURN。夹具分别核对 SDP、发布与订阅浏览器的实际 codec stats、画面呈现、Opus 解码和原生入站 RTP。H.264 码流类型另外用实际解密负载里的 SPS 记录。最终构建的 14 个命令均退出 0，共通过 28 个候选用例，含 2 个 VP8 回归。 固定环境 · 构建 · 哈希 · 退出状态

| 组别 | 复测结果 | 实际观察 |
| --- | --- | --- |
| `42001f`、`42e01f`、`4d001f` 各自搭配 packetization mode `0` 和 `1` | 12/12 | 两套底座均按指定档位和模式协商，Windows Chromium 实际解码 320×180 画面，ICE 重启后继续解码。Mode `0` 仅观测到单 NAL。Mode `1` 观测到 STAP-A。三组实际编码样本的 SPS 均为 `42c015`。 |
| `42e01f/1` 纹理源、直连单包丢失 | 2/2 | 两套底座在有实际 FU-A 分片的流上完成 NACK、发出匹配时间戳的 RTX、浏览器收到 RTX 及画面恢复。 |
| `42e01f/1` 启动关键帧丢失，UDP 直连 | 2/2 | 丢弃 37–49 个封包，浏览器、Rust 和发布端 PLI 计数分别闭环匹配，每次收到新的关键帧，恢复后至少新增 8 个呈现帧。 |
| `42e01f/1` 单包丢失，TURN/UDP | 2/2 | 发布与订阅均选中真实 relay/UDP，两套底座均以 RTX 恢复并继续 ICE 重启与排空验证。 |
| VP8 启动关键帧丢失回归 | 2/2 | 两套底座仍通过 PLI、重编码、恢复、ICE 重启和停止发布。 |
| High `64001f` 订阅，发布侧可采用 `640033` 或 `64001f` | 2/2 | 两套底座均转发实际 `64000d` 码流，订阅端在 ICE 重启后继续解码。 |
| 实际 Main `4d400d` 码流，直连 mode `0`/`1`、TURN/UDP mode `1` | 6/6 | 两套底座均通过实际 Main 解码、ICE 重启和排空。Mode `0` 仅单 NAL，mode `1` 有 STAP-A。 |

六档的逐次输出和退出码 · 纹理、FU-A 与 RTX · H.264 的 PLI · TURN/UDP · VP8 回归

### High Profile 与 level 处理差异

高档测试请求发布侧 `640033/1`、订阅侧 `64001f/1`。虽然浏览器发布能力声明 `640033`，实际 offer 为 `64001f` 并声明允许 level 非对称。`str0m` 发布侧回答为 `640033`，订阅侧保持 `64001f`。`rtc` 回答沿用 offer 的 `64001f`，因此精确要求发布侧回答 `640033` 的验证为 1/2。保留该退出结果。 High 严格验证

在单列的 High 互通用例允许发布侧回答这两个已知 level，仍强制双方使用 High profile 和 mode `1`，并核对实际 SPS 为 High 后才通过。两套底座均实际转发 `64000d`，远端成功解码并跨订阅端 ICE 重启继续呈现。该结果建立真正的 High 码流互通证据，发布侧 level 选取差异独立保留。 High 互通 · 本轮退出码 · 本轮哈希

### 首轮解码停滞

六档首轮为 10/12。`rtc` 的 `42e01f/1` 在重启后、`str0m` 的 `4d001f/1` 在初始发布时，Chromium 都仍在接收媒体包，但视频解码停滞，并各发出 50 次 PLI。夹具当时仅在主动丢包条件下转发 PLI。改为对目标视频轨的真实 PLI 在普通发布和重启全程转发，两个失败档与其余档次复测全部通过。 首轮退出码 · 首次停滞 42e01f · 首次停滞 4d001f

### 实际 Main 编码流与排空

普通 WebRTC 采集源在 `4d001f` 下发出 `42c015`。对同一 Chromium 探查 WebCodecs 的 Annex B 输出后，选用产生 `4d400d` 的 320×180 Main 源。发布端用 `VideoEncoder` 生成 24 个确定性 IDR 帧，再由 `RTCRtpScriptTransform` 将它们交给 Chrome 原有的 H.264 RTP 分包、SRTP、ICE 和真实媒体发送链。原生候选从真实入站 RTP 核对 SPS，接收浏览器用实时视频元素观察初始与重启后的解码、呈现。 WebCodecs 编码器探查

Main mode `0` 第一次全链路中，`rtc` 已解码并通过 ICE 重启后才在排空阶段失败。复测记录显示停止发布后音频和视频原生转发计数仍增长，订阅端 NACK 与 RTX 计数保持不变。原生驱动两个套接字各阻塞读取一个数据报，视频数据从队列持续送出。改为非阻塞有界批量收包后，第一轮又触发了 `str0m` 的视频序号缺口。固定提交的驱动合同要求每次状态修改后排空 `poll_output`。最终驱动每次最多接收 32 个数据报，在每个输入和转发写入后分别排空，再处理下一次修改。 第一次排空失败 · 停止阶段逐次计数 · 批量读取首轮

最终 Main 样本六个用例均证实 `4d400d`，mode `0` 失败档的两套底座均通过既有三秒排空预算。最终实现也复验此前在批量读取首轮出现序号缺口的受限基线用例和两个候选的 RTX。 Main 直连 mode 0 · Main 直连 mode 1 · Main TURN/UDP

R0 继续验证 FIR、传输反馈与 TURN/TLS。当前样本用于确定底座语义，性能使用冻结负载与环境另测。

## 复现

沿用 [Windows 构建环境](../20261220-r0-chromium-loopback/REPORT.md)，将 `$chrome` 和 `$peer` 指向 Chromium 和新编译的 Rust 原生程序。

```powershell
$browser = (Resolve-Path 'syncwave-web/tests/rtc-p0/rust-browser-peer.mjs').Path
$node = (Get-Command node.exe).Source
foreach ($profile in '42001f', '42e01f', '4d001f') {
    foreach ($mode in '0', '1') {
        & $node $browser $chrome $peer --bridge "--h264=$profile/$mode" rtc str0m
    }
}
& $node $browser $chrome $peer --bridge --h264=42e01f/1 --h264-texture --loss rtc str0m
& $node $browser $chrome $peer --bridge --h264=42e01f/1 --startup-loss rtc str0m
& $node $browser $chrome $peer --bridge --h264=4d001f/0 --h264-webcodecs-source rtc str0m
& $node $browser $chrome $peer --bridge --h264=4d001f/1 --h264-webcodecs-source rtc str0m
& $node $browser $chrome $peer --bridge --h264=64001f/1 --h264-send=640033/1 str0m rtc
& $node $browser $chrome $peer --bridge --h264=64001f/1 --h264-send=640033/1 --h264-allow-lower-send-level str0m rtc
$turn = (Resolve-Path 'syncwave-rust/tests/fixture/rtc-r0/browser_peer_turn.go').Path
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
$env:SYNCWAVE_R0_TURN_TRANSPORT = 'udp'
go.exe -C research/repos/livekit run -mod=readonly $turn $node $browser $chrome $peer --bridge --h264=4d001f/1 --h264-webcodecs-source str0m rtc
```
