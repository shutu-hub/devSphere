# 本机隔离 PostgreSQL 备份恢复演练

2026-12-20（Asia/Shanghai）。Windows 原生 PostgreSQL 17.12。源集群由 RTC Windows 夹具新建，真实 Identity 注册、登录及 Collaboration HTTP 群通话控制跑 80 通、1,140 次请求。源端账户、设备、会话、房间、席位、回执及 Outbox 来自真实服务操作。 源环境 · 源测试

使用 `pg_dump -Fc` 分别备份 Identity 与 Collaboration。用独立数据目录和环回端口启动隔离目标 PostgreSQL，重新建立 fixture migrator/runtime 角色并分别 `pg_restore --exit-on-error`。目标库逐表匹配源端计数与行摘要。Identity 有 30 个账户、40 个会话，Collaboration 有 80 个终态呼叫、240 个呼叫席位、640 条命令回执、650 条 Outbox 事件和 0 个遗留账号槽。受测运行角色保留允许的读，仍无 schema 创建权限和跨业务库连接权限，Collaboration runtime 仍无法删命令回执。 恢复记录及备份指纹 · Identity 行和权限结果 · Collaboration 行和权限结果

以恢复后的两个真实数据库启动实际 Identity 与 Collaboration。原账户重新登录成功，真实历史接口返回相同终态呼叫、成员权限和通话事实。新的会话按当前设备返回正确的席位绑定标记。备份、恢复、校验和 HTTP 复验共 **7.337 秒**，退出 0。最后停止目标夹具数据库、删除两份临时归档，报告保留文件哈希和摘要。 恢复后 HTTP · 目标数据库关闭

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 -ToolchainPath <原生工具链> -ControlBudgetRounds 20 -ControlBudgetGroup -ControlBudgetBackupRestore -EvidencePath <证据目录>
```

生产规模数据的恢复窗口、备份保留策略及故障演练由现有 RTC 验收计划继续取证。
