# RTC P0 权威租约与双向停流自测

2026-12-19。隔离的 PostgreSQL、Redis、JetStream，以及实际 HTTP Identity 和 Collaboration。使用固定 LiveKit v1.14.1、Go 1.27.4 overlay 和真正 Pion 双端 RTP。Collaboration 席位由隔离测试事务放置，P0 覆盖权限查询和实际出站停流。

| 场景 | 结果 |
|---|---|
| 实现前 | 两个业务服务和数据库迁移成功，预期存在的租约接口返回 404，失败码 101。环境 · 日志 |
| 权威接口 | 最新独立集群验证通过。真实用户登录、允许的两个席位、过期、退出后新成员 epoch、媒体节点换代、旧节点/旧四元组、忙线槽不存在、双向拉黑、注销、过大及重复请求和 Identity 503。无关服务和用户令牌被拒，健康席位保持允许。环境 · 日志 |
| Go 校验和本地期限 | 真实 Go 工具链单测通过。拒绝 nonce 不一致、旧代次、缺项、未知字段、尾随数据；晚到允许不能恢复已拒绝租约。原本地期限和实际双向 RTP 拦截回归通过。单测 · 双向媒体日志 |
| 健康链路注销 | 实际 Identity 默认注销提交完成，真实 Collaboration 查询返回拒绝，Go 从已续期状态转为双向停止。两次保守上界为 545 和 543 毫秒。首轮 · 复跑 |
| 控制连接切断后注销 | 实际媒体已经成功传输后，关闭测试透明 TCP 路径及存活 HTTP 连接，让节点无法收到 Collaboration 新授权；随后提交真实 Identity 注销。Go 记录到续期失败，最后本地授权过期，双向 RTP 计数停止。保守上界 2288 毫秒，测试退出 0。环境 · 日志 |

计时从发出注销 HTTP 前开始，到 Go 观察到出站拒绝且两个真实接收端 RTP 计数稳定 350 毫秒后结束。注销 204 只在权威提交成功后返回，故测量覆盖并长于提交到观测停流的区间。结果是这组单节点实验的具体上界，未作为跨节点生产容量或长期 SLO。

当前 Go 包装器和 HTTP 续期客户端只由固定上游的测试 overlay 注入。测试席位建立不经过生产用户入口。首次入会/恢复/完整重连仍需检查真实签发与准入绑定，生产集群需加入多节点、进程长暂停、RTX/FEC 与异常时钟的重复验证。打包 Windows 下的实际声音输出、物理设备与 TURN/TLS 尚未通过产品验收。

复现命令是 `pwsh -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -MediaProbe -EvidencePath <output>`。追加 `-MediaPartition` 运行真实 TCP 切断场景。使用同一测试并省略 `-MediaProbe` 可独立验证权威接口及 Identity 依赖失效。
