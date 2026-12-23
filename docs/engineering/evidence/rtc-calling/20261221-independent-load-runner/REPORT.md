# RTC 独立负载夹具与本机复测

2026-12-21（Asia/Shanghai）。基于固定 Go LiveKit `v1.14.1`、Go `1.27.4`、原 Opus/VP8 素材、真实 PostgreSQL、Redis、JetStream、Identity、Collaboration 和两个受保护的媒体节点。通过实际 Collaboration HTTP 签发负载席位凭证，使用 Pion 完成媒体连接。 驱动构建 · 固定素材 · 源码哈希

## 负载协调

每个负载进程从标准输入读取自己的短期签发凭证。各进程的所有房间准备好后，通过标准输出报告就绪。控制端通过现有管道下发同一个 UTC 开始时刻，保持管道打开直到观测结束，管道中断会使正在观测的工作进程失败退出。去除进程间共享目录。观察前后对实际已选 ICE 路径核对预期节点 IP 和直连 UDP。 两房日志

独立负载模式为每个 SSH 会话保留两条反向环回转发，媒体节点的 HTTP 信令仍只绑定控制机环回地址。实际媒体经指定的媒体机网卡走 UDP。远端入口验证环回端口监听、控制机与负载机标识不同，以及启动脚本、Pion 驱动与素材的 SHA-256。Windows 启动器在本机复验同机拒绝、受检脚本通过标准输入交给真实 Go 进程，以及 Go 拒绝空凭证批次。OpenSSH 配置检查只解析参数。用户确认没有第二台可用机器，同意余下实验在当前 Windows 主机上运行。记录共用 CPU、内存与系统网络栈的环境边界。 SSH 配置解析 · 同机拒绝 · 启动器管道负例

## 本机复测

| 规模与观测窗 | 通过房间 | 订阅数 | RTP 总数 | 最少语音包 / 摄像头帧结束标记 / 共享帧结束标记 |
| --- | ---: | ---: | ---: | ---: |
| 2 满房，8 秒 | 2/2 | 750 | 315,608 | 400 / 200 / 80 |
| 20 满房，120 秒 | 20/20 | 7,500 | 40,031,650 | 4,975 / 2,557 / 1,037 |
| 100 视频直聊，120 秒 | 100/100 | 400 | 2,592,017 | 6,000 / 2,999 / 不适用 |

20 满房轮使用四个负载进程、每节点 16 个 UDP 端口，保持原逐轨门槛 4,000 / 1,600 / 720。四个进程记录的实际启动时间相同。2,597 次真实租约 HTTP 有 1 次非 200，P99 49.607 ms，最大 1,381.716 ms。100 视频直聊轮的四个进程实际开始时间最大相差 0.5242 ms，1,387 次租约 HTTP 均返回 200，P99 135.096 ms。三轮全部使用实际 HTTP 结束，PostgreSQL 核对账号槽清零。 两房环境 · 满房环境 · 满房逐轨 · 群组采样汇总 · 直聊环境 · 直聊逐轨 · 直聊汇总

拆分此前三轮 20 满房的 7,500 条逐轨观测。16 端口失败轮的 4,800 条语音订阅全部低于 4,000 RTP。330 条对应的源写入低于 4,000 个样本，另外 4,470 条的源写入达到该检查线。该轮语音源写入中位数为 4,363，接收中位数为 982。相同端口的旧通过轮分别为 5,267 和 4,377。源采样与接收窗口下的分段计数不足以计算严格的逐包丢失率或确定写入之后的损失位置。 [旧逐轨日志](../20261221-go-udp-mux-capacity/REPORT.md) · 复算

夹具首轮在 Go 并行子测试启动前提前清理父上下文，造成视频源停止。修正清理顺序后，路径检查又尝试读取 v1 单连接模式没有创建的第二个 PeerConnection，两次失败均保留。当前用例检查实际存在的传输。 上下文失败 · 单连接检查失败

## 复现

按 固定 Go 驱动 overlay 重新构建当前驱动。使用 Go `1.27.4`、`CGO_ENABLED=0`、`GOOS=windows`、`GOARCH=amd64`。

```powershell
$argsForCapacity = @{
  ToolchainPath = $native
  ProtectedLiveKit = $protected
  CandidateDriver = $driver
  MediaLoadSources = $media
  MediaLoadRooms = 20
  MediaLoadWorkers = 4
  MediaLoadSeconds = 120
  MediaUdpSockets = 16
  MediaNodeGoProcs = 6
  MediaWorkerGoProcs = 3
  EvidencePath = $evidence
}
& syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 @argsForCapacity
```

复测 100 视频直聊时，将 `MediaLoadRooms` 设为 100、`MediaLoadProfile` 设为 `direct-video`，并换用新的证据目录。

用独立 Windows x64 负载机时，先在隔离网核对时钟、可用 UDP 路径、OpenSSH 公钥登录、SSH 主机密钥和两条每进程的反向环回端口。将当前 `run-capacity-worker-windows.ps1`、驱动和素材原样放入负载机测试目录，指定既有的可信主机密钥文件。下例在上述参数中加入远端配置。

```powershell
$argsForCapacity.MediaLoadSshTarget = $loadHost
$argsForCapacity.MediaLoadKnownHosts = $pinnedKnownHosts
$argsForCapacity.MediaLoadRemoteLauncher = $remoteLauncher
$argsForCapacity.MediaLoadRemoteDriver = $remoteDriver
$argsForCapacity.MediaLoadRemoteSources = $remoteSources
$argsForCapacity.MediaLoadRemoteFirstPort = 43000
$argsForCapacity.MediaLoadNodeIPv4 = $isolatedMediaIPv4
& syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 @argsForCapacity
```

本机结果为开发自测，使用编码样本与 RTP 帧结束标记。原计划的独立主机证据仍缺，依用户决定在当前主机继续运行并保留此差异。P2 还需实际解码输出与 QoE、受限网、混合负载和跨故障的 24 小时 Soak，以及新执行者独立复验。
