# Go 满载发生器接收循环对照

沿用原 120 房、520 席、120 秒和 7,800 条逐轨门槛。前次本机满载采样中，发生进程调度等待 P99 桶上界最高达 1,879 ms，群语音发送与接收皆不足。 [原基线](../20261222-load-runtime-latency/REPORT.md)

固定的 Go 测试客户端通过真实 SRTP 接收缓冲入口的 `SubscriberRTPFilter` 对实际 RTP 计数。上游接收循环随后还调用 `ReadRTP`，再进行一次 RTP 解包、字节计算和 participant 缓存写入。试验驱动通过 Go overlay 让已安装接收过滤器的客户端复用一个 2 KiB 接收缓冲调用 `TrackRemote.Read`。鉴权、发布、订阅图、SRTP 入口计数及每条轨道的接收门槛由原链路执行。默认测试驱动、Go SFU 和媒体素材沿用既有版本。

第一次构建把 Go 模块目录指向原生工具链目录，离线缓存缺少固定 Go 1.27.4。使用原生 Windows 用户已有缓存后构建通过。首对烟测误配四个 worker 和三个房间，启动器拒绝，媒体未运行。后续烟测统一为四房 22 席，再根据烟测结果进入满载。 驱动构建及哈希 · 初次参数失败 · 退出码

四房默认烟测通过，四通清理且两节点清空。首版接收循环试验已应用 22/22 个签名入会回执，原有就绪检查仍读 `BytesReceived()`，但新循环省去了对该字段的更新。四个 worker 均在准备阶段判为无媒体，未打开共同计量窗口。修正版在每条轨的第一次成功读取后更新原就绪信号，稳态收包仍在实际 RTP 入站计数。 默认对照 · 初版试验

## 实际满载结果

修正版四房烟测通过，22 席实际入会、逐轨和回收均符合断言。三轮满载均采用同一媒体素材和同一 Go SFU 二进制，完成 120 房、520 席、120 秒。每轮取得 7,800 条唯一的房间、接收席、媒体类型及 SSRC 记录，按原门槛复算。 修正版构建 · 修正版烟测

| 运行 | 低于接收门槛 | 群语音最低发送 / 接收 | 发生进程调度 P99 桶上界 | 终态 |
| --- | ---: | ---: | ---: | --- |
| 修正版首轮 | 0 / 7,800 | 4,825 / 4,154 | 3.67–6.29 ms | 120 通结束，槽清零，17.14 秒两节点清空，退出 0 |
| 默认配对轮 | 7,259 / 7,800 | 2,900 / 2,718 | 12.58–33.55 ms | 120 通结束，槽清零，最后一次回收检查仍有一个空房，退出 1 |
| 修正版重复轮 | 7,800 / 7,800 | 1,713 / 1,652 | 50.33–83.89 ms | 120 通结束，槽清零，17.50 秒两节点清空，退出 1 |

修正版为 1/2，整项容量仍为 `failed`。重复失败时群语音和直聊发送端也不足。首轮、默认轮和重复轮的 Go SFU 两进程平均 CPU 核当量为 10.73、11.76、12.24，实际房间分布首轮和重复轮为 58/62，默认轮为 65/55。三轮的租约请求非 200 分别为 0/5,381、0/5,377、3/5,115。受同机负载、动态放置及发送不足影响，现有对照尚不足以确认稳定吞吐增益。 修正版首轮原始日志 · 默认轮原始日志 · 修正版重复原始日志

## 复现

使用原 Go 模块离线缓存，以 `build-capacity-driver-windows.ps1 -BuildPath $build -DrainFilteredRtp` 构建试验驱动。满载沿用上次同主机的约束。先将 mix 改为 `2,1,1`、观察窗改为 8 秒，验证同样的真实链路和四个 worker。

```powershell
$runner = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
& $runner -ToolchainPath $native -ProtectedLiveKit $goSfu -CandidateDriver $worker -MediaLoadSources $sources `
    -MediaLoadMix '50,50,20' -MediaChurnRounds 1 -MediaLoadSeconds 120 -MediaLoadWorkers 4 `
    -MediaPrepareBatchDelayMs 1500 -MediaDeferPublish -MediaGracefulLeave -MediaRoomSourceClock `
    -MediaSourceClockSeats 4 -MediaPublishSpreadMs 1600 -MediaSeatJoinParallel 4 -MediaSeatPublishParallel 2 `
    -MediaControlThreads 4 -MediaUdpSockets 16 -MediaNodeGoProcs 6 -MediaWorkerGoProcs 2 `
    -MediaNodeCpuMasks 'FF,FF00' -MediaWorkerCpuMasks '30000,C0000,300000,C00000' `
    -MediaControlCpuMask 'F000000' -EvidencePath $evidence
```
