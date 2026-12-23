# R0 Windows Chromium 单连接互通

2026-12-20（Asia/Shanghai）。同一台 Windows 主机运行固定 Chromium `159.0.8154.60`、Playwright `1.66.0`、Rust `1.93.0` 原生候选。`str0m 0.26.0` 启用 `rust-crypto,sctp-rand`，`webrtc-rs/rtc 0.21.4` 启用默认 `crypto-ring`。TURN 使用固定 LiveKit 模块中已锁定的 Pion TURN `v5.1.3`。 环境和命令 · 构建日志 · 源码、锁文件与二进制哈希

两份适配器执行相同的浏览器入站与回送 RTP 序列。Chromium 产生 440 Hz 音频和 320×180、25 FPS 的运动画面，完成真实 Opus/VP8 编码、UDP、DTLS/SRTP、回送和解码。Chromium 的音频元素拉动解码，Web Audio 在接收轨道上核对 440 Hz，视频元素用 `requestVideoFrameCallback` 核对实际呈现。音频分析信号在系统输出前静音。两种路径分别执行 `str0m → rtc` 和 `rtc → str0m`，每个候选每轮使用新浏览器页面、新 Rust 进程和新的 UDP 端点。

每次成功都要求选中预期路径，DTLS 已连接且报告 SRTP 配置，至少新增 24,000 个非掩蔽音频样本、12 个解码视频帧、8 个呈现回调，且音频频谱与分辨率符合断言。重启要求双方 SDP 的 ICE 用户名片段都变化、选中传输使用新片段，且在选中已成功探测的候选对后重新取基线，再计算解码增量。八次重启均选中新候选对。TURN 轮浏览器只允许中继，实际选中的本地候选为 `relay` 且 `relayProtocol=udp`，两轮各记录 6 次真实 TURN 分配。

| 路径 | 两候选成功数 | 重启后的最少非掩蔽音频样本 | 最少解码 / 呈现增量 | 原始输出 |
| --- | ---: | ---: | ---: | --- |
| UDP 直连 | 4/4 | 25,419 | 13 / 11 | 先 str0m · 先 rtc |
| TURN/UDP | 4/4 | 25,920 | 13 / 12 | 先 str0m · 先 rtc · TURN 分配 A · TURN 分配 B |

`str0m` 协商出 `SRTP_AEAD_AES_256_GCM`，`rtc` 协商出 `SRTP_AES128_CM_HMAC_SHA1_80`。四个命令均退出 0。此序列使用调试构建和相同 IPv4 loopback，不比较耗时、资源或加密配置的性能。 退出状态与时间

## 首轮问题

- Windows GNU 工具链在用户名含非 ASCII 字符的临时目录里无法打开 `dlltool` 输入。将本次编译的 `TEMP` / `TMP` 指向 ASCII 暂存目录后离线锁定构建成功。
- 测试程序先后碰到未启动浏览器音频输出拉取、频谱测量点没有采样、以及 IPv4 loopback 套接字探测浏览器的非 loopback 候选。固定为音频元素启动解码、接收轨道连接分析节点、只向 Rust 传递 IPv4 loopback 候选后复验。
- 首轮 TURN/UDP 中 `str0m` 进程因 Winsock 在接收时报告 `10054` 提前退出，同轮 `rtc` 完成。Rust 测试驱动继续处理后续 ICE 探测，仍要求通过选中路径和实际媒体断言。按两种顺序复验均通过。

## 复现

用 [Windows 构建脚本](../../../../../syncwave-rust/tests/fixture/rtc-r0/build-browser-peer-windows.ps1) 指向两份固定提交的干净源码、ASCII 暂存目录和已缓存依赖的 Rust 1.93.0 Cargo。编译器代理和 UCRT 环境见 [Windows 原生预检](../20261220-native-fixture-preflight/REPORT.md)。在项目根目录运行以下命令，`$chrome` 和 `$peer` 分别指向固定 Chromium 和生成的 `syncwave-rtc-browser-peer.exe`。

```powershell
$browser = (Resolve-Path 'syncwave-web/tests/rtc-p0/rust-browser-peer.mjs').Path
$turn = (Resolve-Path 'syncwave-rust/tests/fixture/rtc-r0/browser_peer_turn.go').Path
$node = (Get-Command node.exe).Source
& $node $browser $chrome $peer str0m rtc
& $node $browser $chrome $peer rtc str0m
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
go.exe -C research/repos/livekit run -mod=readonly $turn $node $browser $chrome $peer str0m rtc
go.exe -C research/repos/livekit run -mod=readonly $turn $node $browser $chrome $peer rtc str0m
```

后续在同一夹具补双客户端独立发布与订阅、受控丢包反馈、可信 TURN/TLS 和余下 R0 矩阵后定选型。此处仅覆盖同一连接的 RTP 回送与 ICE 重启，不提交 Go/Rust 协议或替换结论。
