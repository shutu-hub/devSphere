# Go 媒体节点摘流与恢复接流

2026-12-21（Asia/Shanghai）。使用同台 Windows 的两个受保护 Go LiveKit 节点、两个实际打包 Electron 客户端及真实 Identity、Collaboration、PostgreSQL、NATS 和 Gateway。运维标记只由夹具的 Collaboration migrator 身份写入。实际应用运行身份通过 PostgreSQL 核对没有该表的写入权限。两次成功执行均对比真实 UDP 选中端口、解码计数和对应的权威房间代次。 最终桌面环境

| 场景 | 实际观察 |
| --- | --- |
| 对正在承载双向语音的节点摘流 | 两端选中的 UDP 端口与 RTP 统计 ID 保持，650 ms 观测区间各新增超过 31,000 个解码样本。PostgreSQL 确认原呼叫仍 active，节点和代次未变。 |
| 两个节点都被标记 | 实际创建入口返回 503，目标房间未创建新活动呼叫。 |
| 恢复备用节点可分配 | 同一聊天房间中新建的视频呼叫选中备用节点，双端继续解码。 |
| 原节点重新接流 | 撤销标记后，备用节点上的视频呼叫继续使用同一归属和 RTP 统计 ID。该通话结束后的下一个真实语音呼叫由原节点承载并双端播放。 |

一次重跑在媒体观察后先由客户端挂断，后端因此读到已结束状态。增加权威状态确认的夹具握手后复跑通过，失败记录保留。 首轮通过 · 失败原始日志 · 最终桌面 · 最终权威状态

另在实际终止当前所有者的两节点夹具，把仍就绪的备用节点保持在摘流状态。5 秒观察内对账继续运行，归属和第 1 代保持。撤销备用节点的摘流标记后，自动在 904 ms 内提交第 2 代与一条 Outbox，2,008 ms 内恢复双向 RTP。未摘流的双 Collaboration 进程对照从实际进程退出到恢复为 4,509 ms。两轮均核验原节点恢复后的代次围栏。 摘流备用验证 · 双进程接管回归

新放置查询的同机控制面回归采用 release 服务，四档各 1,000 个真实单聊、共 29,000 个匹配 HTTP 请求。最终 4,000 个呼叫终止，忙线槽为零。创建请求样本 P99 分别为 2.685 ms（1 并发）、3.709 ms（5 并发）、5.713 ms（10 并发）和 8.031 ms（10 并发与双设备抢接）。这些结果覆盖本次放置变更的控制路径，正式独立媒体容量和余下故障按原验收计划执行。 控制日志 · 完整样本 · 最终退出码

## 复现

沿用 [同机双节点目录包](../20261221-windows-media-failover/REPORT.md) 的 Windows 构建和隔离依赖。将 `$native`、`$desktop`、`$protected`、`$driver` 和 `$evidence` 分别指向原生工具链、已打包 Electron、受保护 Go、已构建的 [双节点探针](../20261220-media-node-exit-baseline/REPORT.md) 和新证据目录。

```powershell
$fixture = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected `
    -DesktopExecutable $desktop -DesktopScenario drain -EvidencePath (Join-Path $evidence 'desktop')
pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected `
    -CandidateDriver $driver -MediaNodeExit -StandbyDrained -EvidencePath (Join-Path $evidence 'standby-drained')
pwsh -NoProfile -File $fixture -ToolchainPath $native -ControlBudgetRounds 1000 `
    -EvidencePath (Join-Path $evidence 'control-placement-budget')
```
