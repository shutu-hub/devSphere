# Go 满房原始 RTP 发送路径取证

2026-12-21（Asia/Shanghai）。Windows 本机隔离环境，固定 Go LiveKit 提交 `8a74bad9688b94282ffb8f511a1f6645738886d1`。容量诊断构建只在 `DownTrack.WriteRTP` 交给 pacer、`Base.SendPacket` 开始和写入返回处记录原始 RTP 计数。额外计数独立于现有写入探针的租约拒绝、全部正数写入和错误。真实 Pion 负载沿用原音视频素材和逐订阅门槛。 [诊断构建](build/environment.txt) · 常规构建哈希复核

两房 6 秒烟测通过。两个节点共观测到 196,125 次原始 RTP 交给 pacer、进入发送及正数写入，三段计数一致。 烟测媒体结果 · A 写入计数 · B 写入计数

## 20 满房诊断轮

固定每节点 16 个 UDP 端口、两个受保护节点、四个负载进程、20 个满房、7,500 个实际订阅、120 秒发流窗。写入探针的首尾快照覆盖约 119.2 秒。

| 约 119.2 秒快照差 | 节点 A | 节点 B |
| --- | ---: | ---: |
| 交给 pacer 的原始 RTP | 15,255,076 | 15,289,761 |
| 进入发送函数的原始 RTP | 15,255,076 | 15,289,761 |
| 原始 RTP 写入返回正数 | 15,217,053 | 15,289,525 |
| 原始 RTP 写入返回零 / 错误 | 37,793 / 0 | 0 / 0 |
| 全部写入探针的租约拒绝 | 37,793 | 0 |
| 最接近首尾快照的初始出站 Prometheus 计数增量 | 22,456,639 | 22,411,200 |

逐秒样本中，原始 RTP 已交付但尚未进入发送的最大差为 A 的 1 和 B 的 0，正在发送的最大观测值各为 250。节点使用默认关闭发送侧 BWE 的 `PassThrough`。上游 `connectionstats.go` 将 `deltaStats.Packets` 映射为 `PrimaryPackets`，`rtpstats_sender.go` 通过扩展序号跨度计算该字段，`telemetry/stats.go` 将 `PrimaryPackets` 与 `PaddingPackets` 汇总为初始包指标。该指标与逐包写入使用不同口径，容量统计使用实际写入及接收端结果。 节点指标 · A 写入计数 · B 写入计数 · 快照统计

20 房诊断轮失败。全部接收 RTP 为 30,592,208 个，最少单语音轨收到 3,790 个，低于 4,000；最少单摄像头和共享轨的帧标记为 1,934 和 784。每条语音轨最少写入 5,808 个输入样本。2,583 次租约请求均返回 200，所有通话正常结束且账号槽清零。观测将待追查的下降定位到送入 pacer 之前的有效媒体供给与转发路径，以及独立负载仍待验证的主机资源竞争。 逐轨原始结果 · 进程采样 · 测试退出码

## 复现

```powershell
pwsh -NoProfile -File syncwave-rust/deploy/rtc-livekit/build.ps1 -NativeWindows `
    -CapacityProfileFixture -WindowsBinaryDirectory $binaryDirectory -EvidencePath $buildEvidence
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -ProtectedLiveKit $profileBinary -CandidateDriver $driver `
    -MediaLoadSources $media -EvidencePath $evidence -MediaLoadRooms 20 -MediaLoadWorkers 4 `
    -MediaLoadSeconds 120 -MediaUdpSockets 16 -MediaNodeGoProcs 6 -MediaWorkerGoProcs 3 -MediaCapacityProfile
```
