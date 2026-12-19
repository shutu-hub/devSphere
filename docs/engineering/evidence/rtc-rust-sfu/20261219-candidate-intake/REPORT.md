# Rust SFU 底座候选初检

2026-12-19。两份源码均放在忽略的 `research/repos/`，研究 checkout 干净。容器基线为项目当前 Rust 1.93.0，编译和测试容器禁止联网，依赖预下载后使用锁定缓存。

| 候选 | 源码锁定 / 运行方式 | 实测 |
|---|---|---|
| `str0m` 0.26.0 | `ad51d55da3497b179d89d308fd29343eb84d2e00`，MIT 或 Apache-2.0，manifest MSRV 1.89。沿用上游锁文件，`cargo test --locked --offline -p str0m --lib --no-default-features --features rust-crypto`。 | 1004 通过、0 失败、0 忽略。[运行环境](str0m-env.txt) · [测试记录](str0m-test.log) |
| `webrtc-rs/rtc` 0.21.4 | `1414099b968376e7547b5cf56240e6c06df054df`，MIT/Apache-2.0，默认 crypto-ring。上游 checkout 无锁文件，在单独构建副本生成锁文件，`cargo test --locked --offline -p rtc --lib`。 | 343 通过、0 失败、0 忽略。[运行环境](webrtc-rs-rtc-env.txt) · [依赖锁](webrtc-rs-rtc-generated-lock.toml) · [测试记录](webrtc-rs-rtc-test.log) |

候选库测试覆盖范围不同，两组数量不能作质量比较。选型须继续使用同一 Chromium、同一网络与相同 RTP/RTCP 负载，比对 SDP、ICE/DTLS/SRTP、NACK/RTX、分层和 ICE 重启。当前没有冻结选型，也没有 LiveKit 服务对齐或 Rust SFU 替换结论。
