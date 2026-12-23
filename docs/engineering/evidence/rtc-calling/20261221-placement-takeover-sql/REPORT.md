# 摘流放置与自动换代的 PostgreSQL 执行证据

2026-12-21（Asia/Shanghai）。同一 Windows 主机上的两个隔离 PostgreSQL 17.12 夹具使用真实运行时角色。收集语句耗时和 `auto_explain` 的实际执行计划、行数及缓冲区字段，限制记录的参数内容。采样执行计划的计时和 release HTTP 容量证据分别留存。 控制环境 · 故障轮环境 · 退出码

## 放置 SQL

Release 控制轮执行四档各 1,000 个真实单聊，29,000 次 HTTP 均匹配。收集到 28 个 SQL 形状、149,050 次执行、7,439 个实际计划。每次成功创建均获得共享事务放置锁并读取正式摘流表。这批配置保留全部节点可放置，摘流表读取为空。

| 新增语句 | 执行次数 | 计划数 | SQL P99 |
| --- | ---: | ---: | ---: |
| 取事务共享放置锁 | 4,000 | 230 | 0.013 ms |
| 读取被摘流节点 | 4,000 | 198 | 0.027 ms |

控制断言 · SQL 分位数 · 计划与缓冲区

## 实际进程退出后的换代

使用当前源码构建的受保护 Go 节点与同库的两个 Collaboration 进程，实际终止当前媒体所有者。PostgreSQL 跟踪本轮全部计划。应用写事务只推进到第 2 代并产生一条对应 Outbox，旧节点重启后拒绝旧归属。在该带跟踪的诊断轮中，从进程终止前到双向 RTP 恢复上界为 4,731 ms。

| SQL 环节 | 实测 |
| --- | --- |
| 周期领取探测 | 67 次执行，样本 P99 1.631 ms |
| 清理旧 provider SID 与重连期限 | 1 次，0.201 ms；实际计划经 Bitmap Heap Scan 定位 2 个席位 |
| 更新节点、代次与版本 | 1 次，0.150 ms；使用 `rtc_calls_pkey` 定位 1 行 |

共收集 22 个 SQL 形状和 281 份实际计划。单次换代的执行时间用于确认访问形状和当前实测成本。正式热点、多房并行媒体环境及独立复验仍按 [验收计划](../../../rtc-acceptance-plan.md)。 故障业务结果 · 换代 SQL · 实际计划

## 复现

在项目根目录使用现有原生工具链 `$native`、受保护 Go 节点 `$protected`、已有 [双节点探针](../20261221-media-node-automatic-takeover/REPORT.md) `$driver` 和新目录 `$evidence`。

```powershell
$fixture = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
pwsh -NoProfile -File $fixture -ToolchainPath $native -ControlBudgetRounds 1000 `
    -ControlBudgetSqlTrace -EvidencePath (Join-Path $evidence 'placement-control')
pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected -CandidateDriver $driver `
    -MediaNodeExit -ConcurrentMediaTakeover -TakeoverSqlTrace -EvidencePath (Join-Path $evidence 'automatic-takeover')
```
