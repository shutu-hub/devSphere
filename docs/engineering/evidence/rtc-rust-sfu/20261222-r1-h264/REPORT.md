# Rust SFU 的 v1 H.264 SDK 对照

两席使用真实 Identity、Collaboration 和 PostgreSQL 签发媒体权威。固定 Chromium 159.0.8154.112 与官方 `livekit-client@2.26.3` 经 WSS、ICE、DTLS、SRTP，把动态画布交给浏览器 H.264 编码和接收端实际呈现。同一 CLI 也核对实际发布源、采样帧、两个阶段的订阅、轨道重发和当前权威状态。 Rust 构建 · 分包边界单测 · 构建和真实拓扑

旧 Rust 未协商 H.264，Go 在同一夹具真实呈现，保留失败基线。修复版显式登记独立 payload type，按协商 profile 和 mode 匹配收发，在授权轨上等待 IDR 起始并允许先发送解码参数集。 基线

| SDP profile-level-id | mode 0 | mode 1 |
| --- | --- | --- |
| `42e01f` | 通过 | 通过 |
| `42001f` | 通过 | 通过 |
| `4d001f` | 通过 | 通过 |
| `64001f` | 该组合未纳入固定矩阵 | 通过 |

七个对照调用均退出 0，远端逐项核对 SDP 对应 codec stats 与实际画面。Rust 发布端收到 PLI，解除订阅和注销均观察到视频停流。另以同一 Rust 二进制复验 VP8 摄像头和共享，同房双向 Opus 继续实际播放。矩阵末尾两条回归命令先在 PowerShell 参数绑定失败，分开传递参数后均完成实测。 矩阵退出码 · 摄像头回归 · 共享回归

本轮记录浏览器实际协商的 SDP 档位和解码画面。逐档 SPS、不同 level 的不对称组合、真实掉包后的 RTX/NACK、TURN 与生产拓扑继续按 R1 的独立用例验证。
