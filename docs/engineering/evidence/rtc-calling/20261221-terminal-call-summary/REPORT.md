# 通话终态与摘要待送源

2026-12-21（Asia/Shanghai）。使用全新隔离的 Windows PostgreSQL 17.12、Redis、JetStream、Identity 和 Collaboration 实际 HTTP 接口。收到真实 API 成功响应后读 PostgreSQL，超时场景等待 Collaboration 的到期任务执行。 失败轮环境 · 复验环境 · 实现与夹具源文件哈希

| 轮次 | 观察 |
| --- | --- |
| 修改前 | 实际终态 `finished`、`missed`、`all_left`、`media_timeout` 都出现，后续待送源断言收到 PostgreSQL `42P01`。Cargo 退出 101。 失败日志 |
| 待送源复验 | 四种终态均只有一条待送源。夹具并执行 12 次交叉拨号和 12 次接听与取消竞争，回查全库时没有活跃呼叫占用待送源，也没有终态漏源或孤儿行。 复验日志 |
| 事务回滚与重放 | 人为占用同一通话版本的 `call.changed` Outbox 唯一键，使实际 `/end` 返回 500。业务状态、席位和账号槽保留，命令回执与待送源均未提交。清除夹具冲突并按同一命令重试，终止成功。再次重放返回同一回执，仍只有一条 Outbox 和一条待送源。 同轮证据 |

Release 控制轮以并发 1、5、10 和并发 10 的双端抢接分别执行 1,000 通，合计 **29,000 次真实 HTTP 请求全部符合预期**。合并终止和摘要源的 DML 执行 4,000 次，采集 187 份含缓冲区的实际计划。该语句 P50 为 0.237 ms，P95 为 0.385 ms，P99 为 **0.629 ms**。SQL 计划用 `rtc_calls_pkey` 定位一行，事务写入一个终态和一条源记录。功能复验与 Release 跟踪轮均退出 0。 控制日志 · 耗时分位数 · 执行计划

本轮实现持久待送源。摘要领取、持久聊天消息、权限回归和桌面显示继续按任务 2.6.5 验证。

## 复现

```powershell
$env:SYNCWAVE_RTC_FIXTURE_CALL_SUMMARIES = 'true'
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -EvidencePath $evidence
Remove-Item Env:\SYNCWAVE_RTC_FIXTURE_CALL_SUMMARIES
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -EvidencePath $sqlEvidence -ControlBudgetRounds 1000 -ControlBudgetSqlTrace
```
