# 20 满房的 Go UDP 多端口复测

2026-12-21（Asia/Shanghai）。在同一台 Windows 主机上按顺序跑三轮，每轮启用两套受保护 Go LiveKit、四个 Pion 负载子进程、20 个满房和 120 秒实际发流窗口。三轮复用同一 Go 二进制、驱动和 Opus、VP8 素材，固定节点 `GOMAXPROCS=6`、负载进程 `GOMAXPROCS=3`。第一轮每节点 8 个 UDP 端口，后两轮各 16 个。每轮均建立 7,500 个实际订阅。 8 端口环境 · 16 端口环境 · 复测环境

| 每节点端口与轮次 | 通过房间 | 接收 RTP 总数 | 单语音轨最少 RTP | 单摄像头 / 共享轨最少帧结束标记 | 租约 HTTP P99（ms） |
| --- | ---: | ---: | ---: | ---: | ---: |
| 8 | 0/20 | 20,565,617 | 2,375 | 1,165 / 552 | 89.439 |
| 16 首轮 | 20/20 | 34,786,937 | 4,277 | 2,161 / 903 | 67.107 |
| 16 复测 | 0/20 | 8,135,345 | 936 | 472 / 230 | 295.559 |

逐轨门槛沿用原测试的 4,000 个语音 RTP、1,600 个摄像头帧标记及 720 个共享帧标记。首次成功后使用相同 16 端口配置复测，语音源最少写入样本由 5,020 降到 3,789，接收最少值降到 936。三轮分别执行 2,820、2,631 和 2,454 次真实租约请求，非 200 个数为 0、0、1。每轮 20 通均完成真实 HTTP 结束，PostgreSQL 账号槽清零。 原始逐轨 8 端口 · 16 端口通过轮 · 16 端口失败轮 · 结构化汇总

16 端口通过轮和失败复测的 Windows IPv4 UDP 整机发送增量分别为 38,571,692 和 11,254,229，两轮系统接收错误计数均无新增。对应节点末次采样的初始出站指标合计约 4,255 万和 3,665 万。固定上游在包进入 pacer 前累计初始出站指标。两轮观察的计数范围不同，不能用直接相减估计精确丢包率。接收下降伴随整机发包下降，下一轮应在独立负载机上关联发送节点 pacer 入队、实际 socket 写入与接收端 RTP。 通过轮节点计数 · 失败轮节点计数 · 通过轮 UDP 统计 · 失败轮 UDP 统计

16 端口结果为 **1 次通过、1 次失败**。本机复测范围为环回 UDP 上的实际 RTP 和帧标记，20 满房稳定容量、独立负载机、实际端上解码质量以及 24 小时 Soak 依照原验收计划继续执行。 前两轮退出码 · 16 端口复测退出码

## 复现

```powershell
$runner = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
pwsh -NoProfile -File $runner -ToolchainPath $native -ProtectedLiveKit $protected `
    -CandidateDriver $driver -MediaLoadSources $media -EvidencePath $evidence `
    -MediaLoadRooms 20 -MediaLoadWorkers 4 -MediaLoadSeconds 120 -MediaUdpSockets 16 `
    -MediaNodeGoProcs 6 -MediaWorkerGoProcs 3
```
