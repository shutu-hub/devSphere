# RTC 写语句证据覆盖核对

在同机弱网长跑期间只核对源码与已保存的 PostgreSQL 结果。扫描 Collaboration 五个 RTC 模块中直接声明的写语句，保留源文件、行号、哈希、涉及表和完整 SQL。和已有语句时长汇总按同一文本匹配，每个匹配要求同一轮具有正数执行记录、计划记录及对应的原始产物文件。一次 CTE 可能包含多条实际写操作，清单按源码调用点计数。共享 Outbox、Identity、查询和场景数据代表性由对应验收项另行核对。 首次覆盖核对

初次在 31 个源码调用点中找到 24 个已有执行与计划匹配，7 个没有匹配。原采集过滤范围遗漏 `rtc_media_event_receipts`。通过原自动接管轮的 PostgreSQL 端口和开始／结束时间定位仍留存的 JSON 日志，用补齐后的采集器重新提取。回执清理在该轮实际执行两次，两个计划都是 `Delete` 且输入为空，最近秩 P99 为 0.318 ms。当前有 25 个调用点匹配已有执行与计划，回执清理仍需有实质命中及代表性数据的证据。 增加回执后的核对 · 原自动接管环境 · 原始日志来源及哈希 · 回收轮计划 · 回收轮时长

| 缺执行或计划匹配的调用点 | 后续应命中的真实路径 |
| --- | --- |
| `rtc_commands.rs` 的单席账号槽删除、显式席位状态更新 | 群接听后主动离开、语音邀请拒接 |
| `rtc_commands.rs` 的过期席位批量状态更新、过期账号槽批量删除 | 同群一席超期，另有合法席位继续；随后最后合法席位超期 |
| `rtc_media_events.rs` 的签名回执写入、断连期限与版本联动 | 真 Go 节点发出已验证签名的入会及离线回调，原席位超期或重接 |

## 真实媒体补测

弱网隔离长跑受控结束后，在同一 Windows 主机执行了 `-MediaCallbackSqlTrace`。复用真实加固 Go、实际 Pion 双端客户端、真实签名回调、现有命令和隔离 PostgreSQL 17.12。20,000 条分层回执由 fixture 写入并以 migrator 更新统计。实际守护任务清理 2,048 条过期记录，runtime 验证其余 17,952 条仍留存。实际回调离线、换会话重新接通、旧回调围栏和群席位过期通过。 运行环境 · 业务及 PostgreSQL 断言

| 此前缺证据的写入 | 本轮执行／计划数 | 本轮 P99（ms） |
| --- | ---: | ---: |
| 群单席槽删除 | 2／2 | 0.928 |
| 显式席位状态更新 | 4／4 | 1.869 |
| 过期席位更新 | 2／2 | 0.417 |
| 过期账号槽批量删除 | 2／2 | 0.560 |
| 签名媒体回执写入 | 13／13 | 0.813 |
| 断连期限和版本联动 | 3／3 | 0.418 |
| 回执清理 | 3／3 | 4.049 |

31 个目标 RTC 写入调用点现均关联到实际执行和计划文件。表中是短功能负载下的最近秩观测，单条分支样本为 2–13 次。高样本和热点性能预算、其余查询与共享路径继续按 4.1。 本轮关联 · 31 处源语句复核 · 执行分布 · 原始计划

## 复现

`$native` 指向隔离工具链，`$protected` 指向常规加固 Go，`$driver` 为原 P0／P1 固定 Win64 媒体驱动，`$run` 指向新的证据目录。原驱动与构建路径见 双节点媒体授权。

```powershell
$tools = 'syncwave-rust/tests/fixture/rtc-p0'
pwsh -NoProfile -File "$tools/run-group-http-windows.ps1" -ToolchainPath $native `
    -ProtectedLiveKit $protected -CandidateDriver $driver -MediaCallbackSqlTrace -EvidencePath $run
pwsh -NoProfile -File "$tools/compare-rtc-dml-evidence-windows.ps1" `
    -EvidenceRoot 'docs/engineering/evidence/rtc-calling' -OutputPath $inventory
```
