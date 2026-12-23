# RTC P1 首批呼叫命令自测

2026-12-19。通过 `collaboration-server` 实际 HTTP 入口执行单聊、群聊命令，Identity 使用真实 HTTP 注册、登录、会话验证及批量核对，Collaboration 持久化使用真实 PostgreSQL 运行角色。Redis 和 NATS JetStream 实际启动。夹具在隔离数据库中放置房间、成员和好友事实，呼叫、账号槽、席位、幂等记录及媒体凭证由产品命令创建。所有运行使用工作树源码，环境文件记录 Git 基线、源文件摘要及退出码。

| 场景 | 实测结果 |
|---|---|
| 功能失败基线 | 创建呼叫返回 404，断言要求 201，退出码 101。日志 |
| 正常 HTTP 入口 | 创建、读取、权限拒绝、拒接、取消、结束及群成员离开通过。忙线阻止跨房间占第二槽。双设备并发接听只允许一台绑定，原设备重放得到原回执，另一会话使用同一键收到冲突。日志 · 环境 |
| 权威超时 | 按 PostgreSQL 时钟让响铃过期时，接听拒绝并关闭呼叫。实际 Collaboration 进程扫描入会期限，先释放群内单个过期席位和账号槽，另一席位仍可签发，其后全体过期则结束。期限由夹具推进，4 秒为该测试的扫描观察上限。日志 |
| 真实媒体生命周期 | 经产品接口发起及接听后，双方用签发凭证在受保护的 Go LiveKit 连通并持续接收双向 Opus RTP。接听设备通过 `end` 结束呼叫。两次健康运行从发出命令到两端累计接收量停止增长的保守上界分别为 **510 毫秒和 505 毫秒**，包含 350 毫秒安静确认。两个旧凭证在 v0、v0 结构化及 v1 的预检、首连和恢复尝试均拒绝。运行 A · 运行 B · 运行 B 环境 · 探针构建 · 媒体候选构建 |
| 跨进程事务竞争 | 两个 Collaboration 进程共用真实 PostgreSQL，12 轮交叉拨号均只有一方创建成功。12 轮接听与取消并发均只有一方提交，接听先提交 1 次、取消先提交 11 次。取消后的被叫凭证签发均被拒绝。日志 |
| 原有租约边界 | 再跑 P0 权威租约用例，实际 Identity、房间/席位 epoch、节点及会话的回归通过。日志 · 环境 |

中间运行保留原始结果。命令路由初版测试 通过。运行 B 因 WSL 服务超时未创建隔离网络。运行 C 暴露测试使用了未启用的 Tokio 进程特性，改用标准库子进程及退出清理后，运行 D 和带媒体的运行通过。

这组结果覆盖首批控制面功能与两次健康链路结束停流。呼叫仍需接入可信媒体观察来确认 `joined` 和 `active`。为下一阶段复跑了固定 LiveKit 的 `TestWebhooks`，v0、v0 单 PeerConnection 和 v1 三个模式均通过，覆盖真正的参与接通、轨道发布、参与退出和房间关闭。第一次无可用媒体网络接口，三模式均停在 ICE 建连，改用隔离 bridge 后通过。上游回调复测 · ICE 失败记录

群聊追加邀请、群管理、历史、Outbox、桌面与 TURN/TLS、完整 SQL/容量/持续负载和独立验收继续按 [RTC 验收计划](../../../rtc-acceptance-plan.md) 执行。

从仓库根目录复现。受保护候选使用固定的 [构建入口](../../../../../syncwave-rust/deploy/rtc-livekit/README.md)。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -EvidencePath <http-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CandidateFlavor protected -EvidencePath <media-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -EvidencePath <regression-evidence>
```
