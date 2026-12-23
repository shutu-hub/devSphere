# R1 v1 双向 Opus 发布、订阅与转发

2026-12-21（Asia/Shanghai）。固定受保护 Go LiveKit、独立 Rust SFU、Chromium `159.0.8154.60` 和官方 `livekit-client@2.26.3`，实际 PostgreSQL、Redis、NATS JetStream、Identity 和 Collaboration 发放两席凭证。两个浏览器席位均经真实 WSS 连接，并在同一房间同时发布、订阅和取消订阅。测试音源为 Chromium 生成的 440 Hz 麦克风轨，RTP、SRTP 解密、浏览器解码和音频播放均执行实际路径。 第一轮环境 · 第二轮环境 · 锁定构建 · 源码哈希

| Rust 双向媒体 | 初次订阅新增有效样本 | 再订阅新增有效样本 |
| --- | ---: | ---: |
| 第一轮 A→B | 26,880 | 26,229 |
| 第一轮 B→A | 25,440 | 24,000 |
| 第二轮 A→B | 24,000 | 27,188 |
| 第二轮 B→A | 26,880 | 27,669 |

两轮 Go 与 Rust 均通过双方发布和订阅。真实 SDK 收到 440 Hz 音调，浏览器报告 Opus，并在每次订阅后新增至少 24,000 个非掩蔽样本。`autoSubscribe=false` 时订阅端在手动订阅前无入站音频。两个方向取消订阅后均观察到 RTP 计数稳定，同时对应发布端持续发包；重新订阅后恢复实际播放。 第一轮 · 第二轮 · 退出码

源席位真实登出后，Rust 两轮分别在 247 ms 和 227 ms 内观察到源 WSS 关闭，另一席名册移除源、入站 RTP 停止且心跳仍可用。随后切断权威 TCP 路径，剩余信令会话分别在 1,505 ms 和 1,553 ms 内关闭。这些是信令关闭与接收计数观察，最后一包转发的独立撤权时限仍按 O02 测量。 信任和私钥清理

实现按授权的 `AddTrack` 预留稳定 SID，在实际收到匹配 CID 的 Opus 后进入房间名册。双向订阅各自使用实际 RTP sender、独立输出 SSRC、序号与时间戳偏移。发布席位和订阅状态在消费队列以及最终 UDP 写入前核对。首轮实现从服务端发送 SDP offer，Go 已解码而 Rust 的 SDK 接收轨超时。固定 SDK 的单 PeerConnection 收取 `MediaSectionsRequirement` 后发起 offer，Rust 改用这一顺序和实际 Answer 中的 `mid_to_track_id`，再跑单向和两轮并行双向用例。 失败记录 · 初次恢复

当前结果覆盖 v1 Opus 麦克风转发。视频、分层、完整 RTCP/RTX/NACK、legacy 和同 SID 软恢复继续按原矩阵验证。

## 复现

```powershell
cargo build --manifest-path syncwave-rust/Cargo.toml --locked -p syncwave-sfu
$cert = & syncwave-rust/tests/fixture/rtc-p0/new-turn-test-certificate-windows.ps1 `
    -EvidencePath $certificateEvidence
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -ProtectedLiveKit $protected -RustSfuBinary $rustSfu `
    -RustSdkChromium $chrome -RustSfuWssCertificate $cert -RustSfuOpus -EvidencePath $evidence
```
