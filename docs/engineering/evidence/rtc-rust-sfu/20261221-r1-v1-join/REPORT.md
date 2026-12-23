# R1 v1 真实 WSS 入会与会话续租

2026-12-21（Asia/Shanghai）。每轮使用真实 PostgreSQL、Redis、NATS JetStream、Identity 与 Collaboration，两席通过真实媒体授权接口获得令牌。固定 SDK `livekit-client@2.26.3` 在 Chromium `159.0.8154.60` 经真实 WSS 先连接受保护 Go，再连接独立 Rust SFU。Rust 从固定 `webrtc-rs/rtc` 提交构建，使用 `crypto-ring`。TLS 信任使用一次性 Chromium 配置目录。 第一轮环境 · 第二轮环境 · 锁定编译 · 源码哈希

| 取证 | 第一轮 | 第二轮 |
| --- | --- | --- |
| 两席 Go / 两席 Rust | 各 2/2 | 各 2/2 |
| 浏览器可观察行为 | 真实 TLS WebSocket，`JoinResponse` 先于 SDP `Answer`，单 PeerConnection 完成 ICE/DTLS 并协商 SRTP，两端看到彼此的参与状态 | 同样通过 |
| 缺失 SID | Go 与 Rust 均实际回复 `Leave(STATE_MISMATCH, RECONNECT)` | 同样通过 |
| 真实登出到浏览器观察原 WSS 关闭 | 94 ms | 107 ms |
| 登出后另一席 | 仍连接，名册收敛，实际收到 SDK 心跳的 protobuf `pongResp` | 同样通过 |
| 切断权威 TCP 路径到浏览器观察原 WSS 关闭 | 1,530 ms | 1,591 ms |

登出计时从提交 HTTP 请求开始，覆盖整个权威处理及浏览器关闭观察。链路故障计时从夹具切断真实 TCP 通道前开始。两轮完成实际 HTTP 预检回归并保留 Go JWT 时钟余量的差异。节点和房间代次在预检与会话操作后保持原值。 第一轮断言 · 第二轮断言 · 记录的退出码

首轮读取 Go 建连后的 ICE 统计时，选中候选对还标记 `in-progress`。夹具改用有界轮询，仍要求实际 `succeeded` 和 DTLS 已连接。Rust 首轮发送 SDP 后在某个 ICE 探测目标遇到 Winsock `10051`。后续保留实际 OS 诊断，改为只丢弃不可达候选的该次 UDP 数据报，并忽略不匹配的地址族。随后双席建连成功。缺失 SID 的首轮测试省略 `client_info.protocol`，导致 Go 使用早期 action；复跑使用原参考用例的协议号 20。 ICE 采样失败 · Winsock 诊断 · 缺失协议号失败

本轮验证 v1 传输协商、在房可见性以及活跃信令租约的失效和清理。后续 2.1–2.5 继续按原计划验证 legacy 入会、活跃 SID 的真正软恢复、轨道发布订阅与实际 RTP/RTCP。浏览器临时目录及测试证书私钥有单独清理证据。 证书清理

## 复现

先构建固定 Git 依赖的 Rust SFU，再生成专用隔离证书。证书生成脚本删除根签发私钥。

```powershell
cargo build --manifest-path syncwave-rust/Cargo.toml --locked -p syncwave-sfu
$cert = & syncwave-rust/tests/fixture/rtc-p0/new-turn-test-certificate-windows.ps1 `
    -EvidencePath $certificateEvidence
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -ProtectedLiveKit $protected -RustSfuBinary $rustSfu `
    -RustSdkChromium $chrome -RustSfuWssCertificate $cert -EvidencePath $evidence
```
