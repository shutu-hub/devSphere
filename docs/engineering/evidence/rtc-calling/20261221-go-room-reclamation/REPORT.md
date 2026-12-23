# Go 满载后的房间回收诊断

2026-12-21（Asia/Shanghai）。使用同一台 Windows、两个受保护的 Go LiveKit 节点、真实 Identity、Collaboration、PostgreSQL、Redis 与 JetStream。负载仍为 120 房、520 席，逐轨压力窗口 120 秒，节点回收观察窗 40 秒。诊断版聚合采样节点房间状态、清扫轮次以及关闭回调的 RPC、计量和状态删除阶段，不记录房间或参与者标识。普通 Go 构建与此前分片版的 SHA-256 一致。 [此前分片证据](../20261221-go-lease-drop-diagnostics/REPORT.md) · 诊断构建 · 常规二进制比对

## 原关闭流程

120 房、520 席完成稳态窗口，5,245 条权威请求均返回 HTTP 200。逐轨门槛仍有失败。120 条业务结束命令成功，账号槽清零，媒体节点回收检查超时。 全量日志 · 原流程时间线

| 节点 | 稳态结束后首次没有在册参与者 | 已完成关闭回调 | 清扫单轮最长 |
| --- | ---: | ---: | ---: |
| A，57 房 | 约 1.747 秒 | 57/57 | 8.538 ms |
| B，63 房 | 约 23.246 秒 | 58/63 | 8.538 ms |

A 在稳态结束后约 21.747 秒清零。B 在约 21 秒时还有 5 个房间保有参与者，随后逐一离场。约 41.246 秒的 B 快照还有两个房间已经达到关闭条件、三个房间正在等待默认的 20 秒离场计时。最后 Prometheus 快照记录 B 仍有三个空房。RPC、计量和状态删除计数在已完成的回调中相同，清扫轮次没有显示挂起。 A 状态 · B 状态 · 节点计量

## 等待实际离场确认

夹具增加可选的 `-MediaGracefulLeave`。它先发出真实信令 Leave，保持 WebSocket，等待节点的客户端主动离场确认，超时仍关闭本地连接。每房写入确认、发送失败、先关闭及超时的计数。40 秒回收窗以实际业务结束后的时间为起点，另可对照稳态窗口结束时刻。

首轮启用后，520 席均应用入会。群聊有摄像头发布确认超时，稳态窗没有打开。工作进程取消时有 69 房、222 席留下离场记录，其中 206 席确认、12 席先关闭、4 席等待超时。其余席位因准备阶段中止未取得离场记录。120 通均成功结束，账号槽清零。40 秒末仍有 26 房处于离场等待，保留此次失败作为准备中止证据。 首轮确认与中止 · A 状态 · B 状态

将每房同时发布席位数从 4 调到 2 后重新运行，120 房、520 席跑完 120 秒窗口。120 房的全部 520 席均收到明确 Leave 确认，无发送错误、先关闭或超时。120 个结束命令均返回 200，账号槽清零，约 17.935 秒从真实节点计量确认房间和参与者归零。最后的房间探针样本在最终清扫前仍看到到期房间，回收判定以随后测试夹具读取的两个独立节点为准。逐轨门槛仍失败。 全量确认复跑 · 时间线与确认计数

常规 Go 二进制的复验也完成 120 房、520 席的同窗 120 秒。514 席收到确认，6 席在确认前关闭，无发送错误或等待超时。120 个结束命令全部 200、账号槽清零，回收检查约 19.516 秒归零。按稳态窗口结束计，诊断与常规复跑分别约 20.600 秒和 21.467 秒归零。两轮各保留 7,800 条订阅记录，逐轨验收仍失败。常规轮有 6,344 条低于接收门槛，2,816 条对应发送源低于同类门槛，群摄像头和共享仍出现发送源达标而接收不足。各轮的节点分配、发布并发及部分环境采样不同，保留为回收诊断与同机复跑。 常规复跑 · 两轮离场聚合 · 常规逐轨聚合

当前夹具另外要求两个独立节点实际返回房间总数与参与者总数，两者都为 0 才通过。回归用例核对缺失样本和非法数值均不能作为 0。使用 3 房、20 席的真实本机回归确认两个节点都返回 `Some((0, 0))`，约 20.037 秒回收，整体退出 0。 真实零读数 · 源码哈希

## 复现

使用当前 `build.ps1 -NativeWindows -CapacityProfileFixture` 构建房间诊断版，或以 `build.ps1 -NativeWindows` 构建常规版。按 固定夹具构建步骤 重建当前 Go 驱动，使用既有媒体素材和独立证据路径。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -ProtectedLiveKit $go -CandidateDriver $driver `
    -MediaLoadSources $media -MediaLoadMix '50,50,20' -MediaChurnRounds 1 `
    -MediaCapacityProfile -MediaLoadWorkers 4 -MediaLoadSeconds 120 -MediaUdpSockets 16 `
    -MediaNodeGoProcs 6 -MediaWorkerGoProcs 3 -MediaSeatJoinParallel 4 `
    -MediaSeatPublishParallel 2 -MediaControlThreads 4 -MediaPrepareBatchDelayMs 1500 `
    -MediaDeferPublish -MediaPublishSpreadMs 1600 -MediaGracefulLeave -EvidencePath $evidence
```

原流程诊断去掉 `-MediaGracefulLeave` 并设 `-MediaSeatPublishParallel 4`。常规复跑使用普通 Go 二进制，不带 `-MediaCapacityProfile`，计划 `-MediaChurnRounds 2`。40 秒回收门槛、媒体逐轨门槛及撤权时限沿用原计划。
