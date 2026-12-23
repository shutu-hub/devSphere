# RTC 长窗口媒体观测

原验收要求在目标混合负载下持续验证至少 24 小时，并定期轮换房间、回收、切网。已有 Windows 容量入口可指定长时间，但原驱动只比较窗口首尾的累计量。本次加入逐房间、逐固定窗口的观测，并保留每个窗口原始采样。房间轮换、切网与全量连续观测仍按原计划。 [原验收计划](../../../rtc-acceptance-plan.md)

原真实 Go SDK 发流与订阅仍按同一条链路。可选窗口记录每类实际发布源数及发送样本、订阅数、RTP 包数、VP8 帧结束标记、接收载荷字节、轨道或路由变化、原阈值未达数以及发送异常。按预定绝对时刻采样，同时保存起点、实到时刻、每段实际时长和迟到量。采集到失败窗后仍记录其余窗。每个 worker 的 JSONL 由控制器在读到样本时马上写入，原标准输出继续保存准备、完整窗口与收尾记录。控制器对照 worker 所获授权房间和预定窗口数核对分母。

签名入会回执在共同窗口开启时核对，避免 15 分钟保留期之后才查首次回执。收尾前用真实 Identity 刷新原设备会话的访问令牌，然后发起原授权结束请求；通话终态、账号槽清零和节点资源回落检查继续保留。摘要按各房的实际观测区间求同轮重叠范围，各轮单列。资源摘要从原 Windows 进程采样计算独立 SFU PID 的 CPU、RSS 峰值、时间趋势及试后采样。验证脚本分别记录缺失窗和不达标窗。 分析器回归

## 真实短窗口复验

Windows 上使用真实 PostgreSQL、Redis、JetStream、Identity、Collaboration、两个加固 Go SFU 和两个 Pion worker。一个音频房、一个视频房和一个 16 席群房的 20 席全部应用真实签名回执。每房计划 12 秒，每 4 秒一窗。两个持续写入的文件分别记录 6 和 3 个有效窗口，最大迟到量按毫秒取整为 0，所有窗口没有缺轨或写入异常，共同观测 11.9994931 秒。 驱动构建 · 工作进程 A · 工作进程 B · 窗口与进程资源

461 次真实租约权威请求全部返回 200。收尾前 20 个原设备会话均真实刷新，3 通结束均返回 200，账号槽清零。两节点约 19.607 秒后返回零房间和零参与者。短窗口媒体与收尾自测 `passed`。采样验证了进程资源字段，短窗 RSS 变化不足以判定长期趋势。完整 24 小时和周期切网／轮换仍需按原计划执行。 环境 · 实际结果 · 退出码

## 复现

新的 Windows 驱动构建命令复用固定 LiveKit `8a74bad9688b94282ffb8f511a1f6645738886d1` 和此前实际 Pion 探针 overlay。原二进制和源均作为对照保留。`86460` 秒包含 60 秒额外窗，使各 worker 实际起点略有不同仍能验证同轮共同观测满 24 小时。额外窗继续记录和判定。下列命令对应持续窗口采集，周期性换网及房间轮换由其后各自的实际证据核对。

```powershell
$fixture = 'syncwave-rust/tests/fixture/rtc-p0'
pwsh -NoProfile -File "$fixture/build-capacity-driver-windows.ps1" -BuildPath $driverBuild
pwsh -NoProfile -File "$fixture/run-group-http-windows.ps1" -ToolchainPath $native `
    -ProtectedLiveKit $protected -CandidateDriver (Join-Path $driverBuild 'rtc-capacity-worker.exe') `
    -MediaLoadSources $sources -MediaLoadMix '50,50,20' -MediaChurnRounds 1 -MediaLoadWorkers 4 `
    -MediaLoadSeconds 86460 -MediaSoakSampleSeconds 60 -MediaDeferPublish -MediaGracefulLeave `
    -MediaRoomSourceClock -MediaSourceClockSeats 4 -EvidencePath $run
pwsh -NoProfile -File "$fixture/summarize-media-soak-windows.ps1" -EvidencePath $run
```
