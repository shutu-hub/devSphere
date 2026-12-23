# Rust SFU 视频发送节拍与突发恢复

2026-12-22（Asia/Shanghai）。沿用 [R1 的官方 SDK、受保护 Go 参考和真实 Pion TURN](../20261222-r1-v1-turn/REPORT.md)。弱网试验使用固定种子、150 ms RTT、30 ms 抖动、3% 随机丢包、每方向 2 Mbps，以及 600 ms 下行突发。浏览器走真实 TURN/UDP，用 WebRTC stats 和呈现回调分别核对解码与显示。每轮的环境文件绑定 Git 基线、二进制、SDK 夹具和网络配置。运行使用隔离的 Windows 环回环境。

## 已有构建和复现失败

每个接收连接的 GCC 使用实际 TWCC 反馈调整视频发送预算。协商 TWCC 的视频和 RTX 共享预算。视频队列最多 96 包，每包最多等待 160 ms。音频和 RTCP 直接输出，当前订阅和双方租约仍在 SRTP 写入前复验。

| 构建 | 种子 | Rust 同轨恢复观察上界 | 结果 |
| --- | --- | ---: | --- |
| pacing 前基线 | `92473` | 12,015 ms 内未恢复 | 失败 |
| pacing 初版 | `92473` | 981 ms | 通过 |
| pacing 初版 | `41347` | 985 ms | 通过 |
| 加音频先行观测 | `92473` | 12,007 ms 内未恢复 | 失败 |
| 加音频先行观测 | `41347` | 982 ms | 通过 |

两轮新增观测都确认了实际 Opus 包先于发送预算不足的视频包输出，当时分别积压 7 和 6 个视频包。每个连接最多记录一次，触发条件使用已绑定的音频 SSRC 与令牌预算。首轮之后累计丢弃了 7 个未及时发出的视频包。该轮受扰端音频样本继续增长，收到的视频 RTP 从 56 增至 356，呈现仍停在 31 帧。发布端共编码 224 帧，接收端报告 3 次 PLI，发布端累计观察到 1 次。两轮直连 RTX 加同 SID 恢复的组合试验均先在 Go 参考的同 SID 恢复断言退出。 音频观测构建源码哈希 · VP8 组合失败 · H.264 组合失败

## 交错的 NACK

旧逻辑只保留一个缺号。相邻 NACK 指向不同缺号时会覆盖计时，原缺号随后再出现也可能达不到 400 ms 关键帧恢复条件。现在每订阅最多保存 8 个缺号的首次观测，并在 800 ms 后清除。仍要求同一序号在至少 400 ms 后再次被请求，复用原有 PLI 合并和许可校验。单元回归覆盖交错缺号、容量上限和到期后重新计时。 编译 · 单元测试 · 相关源码哈希

这一构建的 `92473` 在 906 ms 内恢复并通过撤权。 `41347` 在 12,013 ms 内只有音频恢复，视频 RTP 从 58 增至 333，仍无新增画面。仅运行直连 RTX 专项时，VP8 和 H.264 受限基线上下行实测与撤权均通过。 92473 · 41347 · 直连 VP8 · 直连 H.264

## RTCP 复合包路由

固定 `rtc` 的应用入口按复合 RTCP 首段的第一个目标 SSRC 路由。前置空 Receiver Report 时没有目标，后随 PLI 或 NACK 会与整条消息一起被忽略。旧逻辑只标记整条复合 RTCP，单元回归以 RR、PLI 和 NACK 三段为输入，按此情形失败。修复把各条 PLI/NACK 分别提交应用层，保留原传输上下文和时间。解密后的原复合包仍先经过报告、拥塞控制和 RTX 拦截器，内部属性随剩余消息保留。 修复前单元失败 · 修复后单元 · 构建 · 相关源码哈希

| Rust 构建试次 | 实际突发丢包数 | Go / Rust 原轨恢复上界 | Rust 稳态有效音频样本 / 实际呈现帧 | 音频先行时的视频积压 |
| --- | ---: | ---: | ---: | ---: |
| 92473 | 60 | 906 / 984 ms | 90,436 / 27 | 5 |
| 41347 | 49 | 833 / 907 ms | 90,366 / 12 | 5 |
| 92473 重复轮 | 53 | 907 / 830 ms | 88,266 / 28 | 1 |
| 41347 重复轮 | 50 | 906 / 829 ms | 94,057 / 27 | 未触发观测 |

四轮退出 0，都走真实 TURN/UDP、实际 TWCC 与 Sender/Receiver Reports，并通过同 SID 恢复和真实注销后的音视频停流。Rust 目标速率日志在四轮内共覆盖 304,653–432,809 bps，每轮都取得多个反馈驱动的目标。发送调度确实受反馈和预算约束，三轮在预算不足时有实际音频越过等待的视频包。弱网窗口仍是双席、同机、单视频层，波动和既往失败均保留。 退出码 · 首轮环境

同一构建的 VP8、H.264 受限基线 mode 1 也通过直连 RTX 专项。上下行分别故意丢弃真实 SRTP 包，观察真实 NACK、RTX 和新增呈现帧。暂扣 RTX 的撤权用例以权威注销时刻为起点，最后一个主流或 RTX 包的观察时间分别为 152 ms 和 56 ms，两轮均在 3 秒门槛内。组合直连的 Go 同 SID 失败仍保留为独立结果。 VP8 · H.264

任务 2.4 的分层仍待验证。当前 Rust 对每个发布轨只接收一个媒体 SSRC，SDK 夹具也关闭 simulcast。M03 的下一用例需要一路分层源与两个接收端，只限制其中一端的下行，核对该端降层及关键帧后上切、另一端画质不变、双方音频持续，再对照共享画质。 [M03 验收断言](../../../../../openspec/changes/rtc-rust-sfu/parity-matrix.md)

## 复现

使用 [Windows 原生工具链](../20261220-native-fixture-preflight/REPORT.md) 执行 `cargo build --locked --offline --manifest-path syncwave-rust/Cargo.toml -p syncwave-sfu` 和同参数的 `cargo test`。从仓库根目录以 PowerShell 7 调用同一真实依赖夹具。`$base` 为夹具所需的 `ToolchainPath`、`ProtectedLiveKit`、`RustSfuBinary`、`RustSdkChromium`、`RustSfuWssCertificate`，对应各轮环境文件记录的构建。测试证书用同目录的 `new-turn-test-certificate-windows.ps1` 生成，运行结束清理测试私钥。

```powershell
$runner = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
& $runner @base -RustSfuOpus -RustSfuVp8 -RustSfuResume -RustSfuTurn udp `
    -RustSfuWeakTurnSeed 92473 -RustSfuTwcc -RustSfuPacingTrace -EvidencePath $weakEvidence
& $runner @base -RustSfuOpus -RustSfuVp8 -RustSfuRtx -EvidencePath $vp8Evidence
& $runner @base -RustSfuOpus -RustSfuH264 -RustSfuRtx -EvidencePath $h264Evidence
```

以单独证据目录将弱网种子替换为 `41347` 后复跑。弱网同时覆盖同 SID 恢复。直连 RTX 专项使用数据面代理定点丢包并暂扣真实 RTX，在独立轮次内验证撤权。
