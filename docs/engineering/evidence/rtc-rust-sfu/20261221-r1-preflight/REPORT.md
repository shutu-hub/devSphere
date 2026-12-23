# R1 Rust SFU 信令预检与受保护 Go 对照

2026-12-21（Asia/Shanghai）。在两套隔离 Windows 夹具中，使用真实 PostgreSQL、Redis、NATS JetStream、Identity 和 Collaboration。每轮运行两个受保护 Go 节点和两个 Rust SFU 进程，双方读同一权威席位。两席凭证通过真实媒体授权端点获取。Go 源固定在 `8a74bad9688b94282ffb8f511a1f6645738886d1`，客户端使用 `livekit-client@2.26.3` 与其 `@livekit/protocol` codec、Chromium `159.0.8154.60`、Node `24.24.0`。 第一轮环境 · 第二轮环境 · 构建日志

每轮完成 **112 次直接 HTTP 请求**，另由实际 Chromium 中的官方 SDK 执行 4 次拒绝路径。两轮原生测试均退出 0。 第一轮 · 第二轮 · 退出码

| 项目 | 可观察结果 |
| --- | --- |
| 正常预检 | 两席在正确节点均返回 `200 success`，错误节点均返回 `403`。Header 与 SDK query token 都可验签，query 房间名不能覆盖签发房间。 |
| 凭证与请求边界 | 缺失凭证、坏签名、明确过期和超出 Go 余量的未生效请求均返回 `401`。越代、错误节点和 Identity 登出后重放均返回 `403`。正常 NONE/GZIP 请求通过，损坏 Base64、截断的嵌套 Protobuf、无效 GZIP 和超过 1 MiB 的解包返回 `400`。 |
| 真实 SDK 拒绝 | 当前席位拿有效凭证尝试进入错误节点时，固定 Chromium 中的 SDK 经 legacy 和 v1 两条实际预检路径接收 `403`，返回 `NotAllowed`。第一轮确认 4 个拒绝事件，第二轮复验相同结果。 |
| 权威故障 | 实际登出一个席位后，该席被拒绝，另一席仍通过。随后切断节点至 Collaboration 的 TCP 通道，剩余席位的两个引擎均返回 `503`。房间节点、代次保持原值。 |

每轮记录 **4 个 Go/Rust 时钟边界差异**。固定 Go 库的 `auth/verifier.go` 使用 60 秒 JWT 容差。对仍有权威席位的临时测试凭证，提前 20 秒与过期 10 秒在两条路径上均出现 Go `200`、Rust `401`。Rust 按同频签发的 `nbf` 和 `exp` 检查，S01 完整对齐仍需明确该差异的最终边界。 首轮发现 · 已复验对照

首次 GNU 原生编译的临时路径含非 ASCII 字符，`dlltool` 无法读取导入定义。将临时路径放入原有原生夹具目录后，固定 Cargo.lock 离线编译成功。Go 描述符可从同一依赖确定性重导出。 首次构建失败 · 描述符复验

本轮交付 S01 两条真实预检路由。WSS 接入后实际 Join、恢复、RoomService 和 RTP/RTCP 对齐仍在 2.1–2.5 中接续。

## 复现

```powershell
cargo build --manifest-path syncwave-rust/Cargo.toml --locked -p syncwave-sfu
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -ProtectedLiveKit $protected -RustSfuBinary $rustSfu `
    -RustSdkChromium $chrome -EvidencePath $evidence
```
