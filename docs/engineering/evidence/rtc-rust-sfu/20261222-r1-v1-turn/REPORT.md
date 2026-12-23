# Rust SFU 的 v1 TURN 传输对照

## 当前可核验的复采

原始输出目录在复核时已无测试文件。复采覆盖当前候选三种稳定 TURN 传输及两个弱网种子，见 [稳定 TURN 和视频反馈复采](../20261222-r1-video-feedback-recovery/REPORT.md)。下方保留历史观察。

固定 Chromium 159.0.8154.112、官方 `livekit-client@2.26.3`、加固 Go 和 Rust SFU。两席媒体授权来自真实 Identity、Collaboration、PostgreSQL、Redis 和 JetStream。复用固定 Pion TURN 夹具和 Chromium 临时信任库，浏览器以 `iceTransportPolicy=relay` 接入。每轮都在实际解码和重订阅后检查双方当前选中的 ICE pair、`relayProtocol` 与双向传输字节，校验 TURN 服务器实际分配。 运行记录

| 传输 | Go/Rust 的实际路径和结果 | Pion 分配 |
| --- | --- | --- |
| TURN/UDP | 四端均选中 UDP 中继，双向 Opus、VP8 呈现和同 SID 局部信令恢复通过。日志 | 6 |
| TURN/TCP | 四端均选中 TCP 中继，双向 Opus、VP8 呈现和同 SID 恢复通过。日志 | 6 |
| TURN/TLS | 四端均选中 TLS 中继，双向 Opus、VP8 呈现和同 SID 恢复通过。日志 | 12，实际提交证书 7 次 |

三轮均退出 0，验证真实注销后源 RTP 停止和权威链路切断后原 WSS 关闭。Rust 对权威链路切断的关闭观察值依序为 1,583、1,536 和 1,721 ms。真实浏览器清理临时证书配置。隔离负载与独立硬件、打包产品、首音首帧预算、节点端最后一包围栏和异网继续依照 S04 与产品验收范围分别测量。 UDP 环境 · TCP 环境 · TLS 环境

## 弱网和 RTCP Reports

沿用产品侧 TURN/UDP 链路整形，独立两端，RTT 150 ms、抖动 30 ms、随机丢包 3%、每端 2 Mbps。先核对实际中继和播放，再记录两秒真实音频、视频和冻结。在订阅者下行施加 600 ms 突发丢包，确认原音视频轨取得新解码与呈现。参与者与 ICE 状态使用有界等待，等待发生在本通话协议试验内部。首轮的 Go 名册就绪超时、Rust 的 `in-progress` 观测及原 Rust 只呈现一帧的失败都保留。 首轮 · 名册复跑 · 原视频卡顿

单独启用固定 `rtc` 的 RTCP Sender/Receiver Reports 后，两种子均通过，实际收发数据验证了双方 SR 与 RR。四轮观测中的画面皆为 320×240。 复算 · 构建

| 种子 | Go 两秒呈现 / 去掩蔽音频样本 | Rust 两秒呈现 / 去掩蔽音频样本 | Go / Rust 突发后恢复上界 |
| --- | ---: | ---: | ---: |
| `92473` | 27 / 93,558 | 30 / 90,764 | 909 / 831 ms |
| `41347` | 24 / 91,199 | 28 / 93,542 | 904 / 980 ms |

两种子均分别核对实际 52–56 个突发丢弃、持续 RTP 和源撤权。每轮仍是双席单视频，完整 QoE、分层和资源比较继续按 R1、R2。 92473 · 41347

## TWCC 联合启用试验

旧版 Rust 无协商的 TWCC 扩展。联合启用 `configure_twcc(configure_rtcp_reports(interceptors), &mut engine)` 的构建在真实链路上发出带序号的 RTP，收到反馈，并发出 SR/RR。弱网视频却无法持续，诊断轮 Rust 侧发布浏览器在呈现等待窗内仅 5 个视频 RTP，订阅者仅呈现一帧。保留此失败构建哈希、线上反馈和冻结样本。当前构建保留通过复测的 RTCP Reports，TWCC 与完整拥塞、分层矩阵继续验证。Go 观察轮在其配置下收到了上行编号 RTP 和节点反馈，下行样本没有观测到这些计数。 旧 Rust · 诊断 · 另一种子

保留 Reports 的构建重新通过三种实际 TURN 传输。同一 Rust 二进制在线上通过直连上下行 RTX、重订阅、源撤权和权威链路失联。该 RTX 轮注销请求启动后 63 ms 观察到最后一个视频包。 重跑退出码 · 当前 UDP · 当前 TCP · 当前 TLS · RTX 回归

复现本机 SDK 试验使用 `run-group-http-windows.ps1` 的 `-RustSfuTurn udp|tcp|tls -RustSfuOpus -RustSfuVp8 -RustSfuResume`，传入固定的 Go、Rust、Chromium、工具链路径、临时 WSS 证书目录和独立证据路径。弱网使用 `-RustSfuTurn udp -RustSfuWeakTurnSeed 92473 -RustSfuRtcpReports`，第二轮把种子改为 `41347`。 [夹具](../../../../../syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1)
