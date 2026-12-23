# R0 底座选择与锁定构建

2026-12-21（Asia/Shanghai）。R1 Rust SFU 使用 **`webrtc-rs/rtc 0.21.4`**，源提交 `1414099b968376e7547b5cf56240e6c06df054df`，显式启用 `crypto-ring`。R0 可复验环境为 Rust `1.93.0`、`x86_64-pc-windows-gnu` 与 Chromium `159.0.8154.60`。RTC crate 未声明最低 Rust 版本，本项目记录已实测工具链。直接依赖声明为 `MIT/Apache-2.0`，所用协议与加密依赖版本由解析结果和锁文件固定。`str0m` 保留在 R0 对照夹具中。

| 选择依据 | 实际观察 |
| --- | --- |
| 媒体和连接 | 两候选均完成两客户端 Opus/VP8、UDP 直连、TURN/UDP、TURN/TCP，可信 TURN/TLS 加补了两轮成功和清理后的拒绝。 [UDP/TCP](../20261220-r0-two-chromium-peers/REPORT.md) · [TLS](../20261221-r0-turn-tls-profile/REPORT.md) |
| 弱网呈现 | 同一个双向订阅弱网矩阵的 12 个候选用例中，`rtc` 6/6，`str0m` 5/6。`str0m` 失败窗口已解码 21 帧，呈现 5 帧并丢弃 16 帧；复验通过。选择记录保留这次间歇性结果。 [弱网矩阵](../20261221-r0-weak-network/REPORT.md) |
| 媒体反馈 | `rtc` 的 RTX 和关键帧反馈需要真实适配。显式配置 RTX 和 PLI/FIR、下行 TWCC 标记后，锁定候选通过真实包级反馈、解码和重连，实测统计报告拥塞目标变化。 [NACK/RTX 与 PLI](../20261220-r0-video-feedback/REPORT.md) · [FIR](../20261220-r0-fir/REPORT.md) · [TWCC](../20261220-r0-twcc/REPORT.md) |
| H.264 已知缺口 | 受限基线、Main 和 High 的实际码流互通已验证。`rtc` 在发布侧 WebRTC offer 为 `64001f` 的严格非对称档回答沿用 `64001f`，`str0m` 在该用例回答 `640033`。R1 仍须对照正式 Go 服务验证相应 profile/level 规则和真实码流。 [H.264 对照](../20261220-r0-h264/REPORT.md) |

## 单底座编译与复验

原生夹具用 `--offline --locked --release --no-default-features --features rtc-engine` 构建。实际目标依赖解析有 167 个组件，包含夹具自身，`rtc` 启用 `crypto-ring`，已解析图无 `str0m` 或 `aws-lc-rs`。双候选调试构建保留用于重跑既有对照。 目标解析 · 锁文件 · 编译日志 · 哈希

- Release 夹具使用真实 TURN/TLS。官方 Chromium 测试证书验证成功，订阅端 ICE 重启后仍使用 TLS 中继，并新增 **26,400 个非掩蔽样本和 14 个解码帧**。 TLS 路径 · 实际中继日志
- Release 夹具再次使用真实 TURN/UDP，跑完 8 个双向扰动窗口。最少有效音频样本 **44,594**，最少呈现帧 **16**，恢复时保留原候选对。 弱网结果
- 双候选默认构建及 UDP 双端流程 2/2。Release TLS 的首次启动把单候选配置当成标量展开，Chromium 启动前参数校验失败；更正 PowerShell 数组后用原二进制复验通过。 双候选回归 · 首次参数错误 · 退出码

## R1 接续约束

R1 实现按 [信令与媒体矩阵](../../../../../openspec/changes/rtc-rust-sfu/parity-matrix.md) 使用锁定官方 SDK，完成房间权威、席位撤权、媒体映射、反馈、受限网络及完整协议验证。验证媒体集群构建、运行镜像、镜像级 SBOM、独立负载和两引擎等质量配对性能需要各自的门禁证据。

## 复现

沿用 [Windows 原生工具链](../20261220-native-fixture-preflight/REPORT.md) 的 UCRT 编译器代理和含两份候选锁定依赖的离线缓存。`$stage` 为新的 ASCII 路径。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-r0/build-browser-peer-windows.ps1 `
    -Stage $stage -Cargo $cargo -Str0mSource research/repos/str0m `
    -RtcSource research/repos/webrtc-rs-rtc -RtcOnly -Release
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-r0/run-browser-turn-tls-windows.ps1 `
    -ChromiumExecutable $chrome -PeerExecutable $releasePeer -CertificateDirectory $cert `
    -Thumbprint $thumb -Mode profile-trusted -RtcOnly -EvidencePath $evidence
```
