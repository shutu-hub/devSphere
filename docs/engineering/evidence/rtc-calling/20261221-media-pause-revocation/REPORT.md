# Windows 媒体进程长停顿与撤权

2026-12-21（Asia/Shanghai）。在 Windows 回环隔离拓扑中运行实际 Collaboration、真实 Identity/PG、受保护 Go LiveKit 和 Pion 双端。先确认两个授权席位通过当前节点收发 RTP，再用夹具自己持有的 Windows 进程句柄暂停该 Go 进程。暂停时其 HTTP 就绪探针无法访问，随后通过实际 Identity HTTP 注销一端。Collaboration 的内部权威响应确认被注销席位不允许、另一席位仍允许。暂停超过撤权后 3.25 秒，再恢复同一 PID 并确认它重新响应就绪探针。 构建 · 双端环境

| 最终复测 | 次数 | 暂停后旧媒体停止上界 | 恢复后的结果 |
| --- | ---: | ---: | --- |
| 权威链路保持连接 | 3 | 359–364 ms | 恢复后双方 RTP 总字节、有效负载字节和有效负载包数增量为零。实际首次和恢复连接拒绝被注销席位。 |
| 暂停期间切断节点与 Collaboration 的双向 TCP | 2 | 360 ms | 恢复后计数同样为零。旧凭证的实际首次和恢复信令因权威不可用返回 503。 |

各轮保持暂停至注销确认后 3,262–3,273 ms。恢复后以 1,300 ms 接收窗口核对 RTP，随后执行两套信令路径的首次及恢复负向请求，并再次核对收包计数。Collaboration 的实际签发对注销设备返回 401，对另一席位返回 200，原房间代次保持 1。 首次当前构建 · 重复结果 · 直连计数 · 分区计数

## 首轮异常和复测范围

旧检件 `8E3939…` 的首轮保持权威可达时，健康订阅端的 RTP 总字节断言失败。该版探针只留下总字节断言，无法从那次结果区分网络原始包与后续解包，原因未确定。分区对照首轮通过。随后以当前源码重新构建 `94BDA3…` 并加入实际授权及入站负载计数，五轮通过。旧检件用诊断探针再跑一次也通过；两种二进制分别用最初无负载探针的原始客户端再次测试，均通过。初次失败仍作为冻结前需要复核的记录。 初次异常 · 旧检件诊断 · 原始探针对照

本轮验证两个单故障条件，完整两轮和独立产品验收仍按 [原计划](../../../rtc-acceptance-plan.md) 执行。

## 复现

在项目根目录使用现有 Windows 原生工具链和干净上游源码。将 `$build` 指向独立探针构建目录，`$native`、`$protected` 和 `$evidence` 分别指向已验证工具链、受保护 Go 可执行文件和新证据目录。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/build-identity-restart-probe-windows.ps1 -BuildPath $build
$driver = Join-Path $build 'rtc-identity-restart.exe'
$fixture = 'syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1'
pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected `
    -CandidateDriver $driver -AuthorityMediaPause -EvidencePath (Join-Path $evidence 'pause')
pwsh -NoProfile -File $fixture -ToolchainPath $native -ProtectedLiveKit $protected `
    -CandidateDriver $driver -AuthorityMediaPause -PausedAuthorityPartition `
    -EvidencePath (Join-Path $evidence 'pause-partition')
```
