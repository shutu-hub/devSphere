# Windows Identity 实际进程停机与恢复

2026-12-21（Asia/Shanghai）。两个受保护 Go LiveKit 节点连接实际 Collaboration 进程，该进程将身份核对指向隔离的 `identity-server.exe`。真实 PostgreSQL 保存席位及会话，Identity 使用配置的独立 Redis 权限。原 Identity 进程实际终止，使用同一数据、端口和密钥启动新进程。两轮媒体客户端使用固定上游 Pion 探针，只允许 IPv4 loopback UDP，入会时禁用额外 ICE 服务器。 构建与依赖 · 环境 · 退出码

| 场景 | 媒体停止保守上界 | 停机期间 | 恢复 |
| --- | ---: | --- | --- |
| 两个会话均保留资格 | 2,285 ms | 两端实际签发返回 503；当前节点的首次与恢复信令均 503；错误归属仍被拒绝 | Identity 启动至原节点、原房间第 1 代双向 RTP 恢复 2,276 ms |
| 服务启动后先注销其中一个会话 | 2,330 ms | 同样拒绝停机期间的真实签发、首次及恢复准入 | Identity 启动至仍合资格的一席实际入会 1,706 ms，被注销方无法签发，旧凭证在两种信令的首次及恢复请求被拒绝 |

首个场景在双向媒体恢复后再通过实际 Identity HTTP 注销一端。从发起注销请求到双向媒体停止的保守上界为 **484 ms**。被注销席位的签发返回 401，停机前后两份凭证均无法首次加入或恢复；另一个会话依旧能获准。所有媒体停止上界均计入接收端 350 ms 的静默观察。 两个席位与后续注销 · 重入前撤权

首轮串行遍历握手失败路径时，外层等候信令验证标记超时。将该断言矩阵改为四个组并发，媒体停止的 3 秒门槛保持。随后去掉额外 ICE 服务器的首轮在初始化无法收发媒体。最终探针 overlay 显式开启 loopback 候选并限制到 loopback 接口，两轮均通过。首轮日志移除了 SDP 行，失败结果保留。 串行首轮 · 日志收敛信息 · 隔离调整首轮

本次覆盖实际 Identity 进程的一类故障与两个恢复条件，媒体故障矩阵、独立负载机、Soak 与最终验收继续按 [正式计划](../../../rtc-acceptance-plan.md) 执行。实际恢复客户端是 Pion。桌面的节点换代结果见 [Windows 应用验证](../20261221-windows-media-failover/REPORT.md)。

## 复现

在项目根目录指定独立 ASCII 构建目录 `$build`、原生工具链 `$native`、受保护 Go 节点 `$protected`、新证据目录 `$evidence`。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/build-identity-restart-probe-windows.ps1 -BuildPath $build
$driver = Join-Path $build 'rtc-identity-restart.exe'
$fixture = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected `
    -CandidateDriver $driver -AuthorityIdentityRestart -EvidencePath (Join-Path $evidence 'both')
pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected `
    -CandidateDriver $driver -AuthorityIdentityRestart -RevokeBeforeIdentityRecovery `
    -EvidencePath (Join-Path $evidence 'before-reconnect')
```
