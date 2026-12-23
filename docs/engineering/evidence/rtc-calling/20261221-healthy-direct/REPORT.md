# Windows 健康直连取证入口

原计划的健康直连档要求实测 RTT 30–50 ms、无诱发丢包、真实接听到首音／首帧。之前环回直连回归的 RTT 为本机基线。本档复用打包双端和逐通 PostgreSQL 权威核对，使用隔离 Go 构建在 SFU 的真实 IPv4 回环 UDP 入站加入固定 40 ms。源与目标 UDP 地址、原 UDP 拓扑、ICE 与 WSS 协议及权威授权仍走原路径。中继服务和 ICE TCP 均未启用。 [验收计划](../../../rtc-acceptance-plan.md)

包进入单一有界 FIFO 后按各自的绝对投递时刻释放。发送侧仍调用原始 socket；同一个突发包组共享传播窗口。队列饱和会关闭测试 mux 并输出失败标记。测试构建仅接受一个固定 IPv4 回环 UDP 监听地址，原常规 Go 默认构建入口继续使用原 mux。

客户端先保存每端首次真实 RTP、解码和媒体元素播放的时刻，再从同一轨道使用 Chromium 选中候选对核对直连 UDP、实际 SFU 端口及 RTT。缺失或超出 30–50 ms 的 RTT 观测留作失败记录，保存可见的原始值。采集与权威台账共享连续时延入口。健康档分开报告 99.9% 成功率门槛、来电 P95 300 ms、首音 P95 2 秒、首帧 P95 3 秒，保留超时和未核验分母。 [同一采集入口的已执行弱网证据](../20261221-weak-latency-campaign/REPORT.md)

## 已验证范围

Go 1.27.4 在 Windows 上使用固定上游依赖编译隔离源码，真实 IPv4 UDP 自测重复三轮。每轮 6 个连续实际 UDP 包，在固定延迟后按顺序完整交付，来源地址一致，未额外为每个包串行加延时。关闭测试同样三轮通过，正在等待的读取解除。 真实套接字与关闭测试

同机弱网长跑结束后，独立的 Windows Go 节点构建退出 0。在 POC 目录包上交替完成 3 通音频与 3 通视频，双方实际选中的直连候选对 RTT 为 40–41 ms，路径核对命中相同的真实 SFU UDP 端口。来电观测范围 43–152 ms，端点首音为 512–1,161 ms，端点首帧为 607–1,090 ms。数据库逐通核验曾接通、已结束及账号槽释放。该短测 `passed`，完整档样本与分位数继续按原计划。 [构建摘要](build/environment.txt) · 实际候选对与输出 · 权威状态 · 汇总

## 复现

`$native` 为原 Windows 工具链，`$bin` 是已存在的隔离 Go 输出目录，`$desktop` 为实际目录包，`$run` 为新证据目录。将试次数设为该档的计划值。

```powershell
pwsh -NoProfile -File syncwave-rust/deploy/rtc-livekit/build.ps1 -NativeWindows `
    -DirectDelayFixture -WindowsBinaryDirectory $bin -EvidencePath $build
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -ProtectedLiveKit (Join-Path $bin 'rtc-livekit-direct-delay.exe') `
    -DesktopExecutable $desktop -DesktopScenario healthy-direct -LatencyTrials 1000 -EvidencePath $run
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/summarize-weak-latency-windows.ps1 -EvidencePath $run
```
