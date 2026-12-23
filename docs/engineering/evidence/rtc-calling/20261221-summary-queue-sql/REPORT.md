# 通话摘要后台 SQL 与控制面负载

2026-12-21（Asia/Shanghai）。两个隔离 Windows 运行环境各有实际 PostgreSQL 17.12、Redis 7.4.7、NATS JetStream 2.11.8、Identity、单 Collaboration 实例和消息序列、持久化 Worker。每次先写入 20,000 条属于解散房间的终态历史及已处理摘要源，再在 10 个实际创建的活动房间执行 4 个档位，每档 1,000 通。测试观察到每个待送源引用其唯一已持久化消息后才启动下一档。 单聊环境 · 群聊环境

单聊 29,000 次和群聊 57,000 次真实 HTTP 请求全部符合各自状态和权限断言。两个环境共 8,000 条摘要送达，无失败或遗漏，结束后所有账号槽释放。 单聊请求与连接采样 · 群聊请求与连接采样

| 路径 | 并发 | 双设备抢接 | 结束接口 P99（ms） | 结束至后台确认送达 P50 / P95 / P99（s） |
| --- | ---: | --- | ---: | ---: |
| 单聊 | 1 | 无 | 5.636 | 2.515 / 2.782 / 2.824 |
| 单聊 | 5 | 无 | 107.479 | 7.641 / 9.605 / 9.700 |
| 单聊 | 10 | 无 | 92.338 | 8.246 / 10.101 / 10.197 |
| 单聊 | 10 | 有 | 83.113 | 8.073 / 11.203 / 11.294 |
| 群聊 | 1 | 无 | 6.040 | 2.611 / 2.856 / 2.896 |
| 群聊 | 5 | 无 | 53.461 | 2.720 / 3.227 / 3.704 |
| 群聊 | 10 | 无 | 83.511 | 10.655 / 15.040 / 15.331 |
| 群聊 | 10 | 有 | 80.403 | 13.187 / 17.227 / 17.313 |

后台确认按 PostgreSQL 的 `ended_at` 到待送记录变为 `delivered` 的时间计算，含待送排队和持久化后的再次核对。单聊和群聊轮分别观察到最多 9 和 11 个运行时 PostgreSQL 连接，两个环境的活跃连接峰值均为 6，同一采样时点锁等待峰值均为 2。SQL 跟踪全程开启。媒体、Realtime Push 消费与客户端显示时延使用其他验收场景。

## 实际 DML

| 语句 | 单聊执行数 / 计划数 / P99（ms） | 群聊执行数 / 计划数 / P99（ms） |
| --- | ---: | ---: |
| 原子终止并插入摘要源 | 4,000 / 177 / 0.629 | 4,000 / 199 / 0.615 |
| 领取一个到期待送源 | 8,044 / 413 / 0.335 | 8,090 / 405 / 0.376 |
| 登记稳定消息和事件 ID | 4,000 / 203 / 0.273 | 4,000 / 189 / 0.220 |
| 更新重领时间或确认送达 | 8,000 / 404 / 0.330 | 8,000 / 443 / 0.251 |

领取计划使用 `rtc_call_summaries_due` 过滤到期记录和 `LockRows` 领取，锁住至多一行，再用主键更新。登记与确认在实际样本采用 `rtc_call_summaries_due` 或 `rtc_call_summaries_pkey`。含行数和缓冲区的计划取自在真实事务中观察到的 `auto_explain` 输出。 选定语句与行数 · 单聊计划 · 群聊计划

首次烟测因局部变量遮蔽已有统计函数在编译阶段退出。修正夹具命名后，40 通烟测、4,000 通单聊和 4,000 通群聊均退出 0。此证据覆盖 4.1 的摘要写入与后台 SQL，其他接口、独立负载和最终门禁继续遵循 [RTC 验收计划](../../../rtc-acceptance-plan.md)。 编译失败 · 成功烟测 · 单聊运行 · 群聊运行

## 复现

```powershell
$runner = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
pwsh -NoProfile -File $runner -ToolchainPath $native -EvidencePath $directEvidence `
    -ControlBudgetRounds 1000 -ControlBudgetSummary -ControlBudgetSqlTrace
pwsh -NoProfile -File $runner -ToolchainPath $native -EvidencePath $groupEvidence `
    -ControlBudgetRounds 1000 -ControlBudgetSummary -ControlBudgetSqlTrace -ControlBudgetGroup
```
