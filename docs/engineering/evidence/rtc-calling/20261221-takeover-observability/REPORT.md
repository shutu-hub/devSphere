# Go 媒体自动接管监控验证

2026-12-21（Asia/Shanghai）。隔离 Windows 上运行实际 Collaboration、Identity、PostgreSQL、NATS 和两个受保护 Go LiveKit 节点。Pion 实际收发 RTP 后终止当前所有者。夹具从 Collaboration HTTP `/metrics` 读取进程计数。在双副本轮汇总两个真实进程，未替换指标源。 环境 · 退出码

| 场景 | 故障前 | 观察与恢复 |
| --- | --- | --- |
| 健康备用已摘流，随后撤销摘流；两个 Collaboration 进程 | 受阻 0、已提交 0 | 旧归属保持时受阻计数升至 1，提交继续为 0。本地以窗口内增量大于 0 判断触发。撤销摘流后复验双向 RTP，累计受阻 1、提交 1。 |
| 健康备用可接管；一个 Collaboration 进程 | 受阻 0、已提交 0 | 自动恢复双向 RTP，受阻保持 0、提交升至 1。 |

两个场景均恢复至第 2 代、仅一条对应 Outbox，并在旧节点重启后仍拒绝旧归属。摘流场景从撤销标记前至媒体恢复为 1,557 ms；对照从实际终止当前节点前至恢复为 4,928 ms。两个时间起点分别记录。 受阻及恢复 · 备用健康对照

采集使用现有 HTTP 路由，两个指标只在服务器控制面递增。计数在进程开始时初始化为零；完成计数只随实际提交增加。当前报告覆盖实际采集值、本地规则判断及回归。采集器和通知接收使用正式运维部署环境，并按 [运维规则](../../../../../syncwave-rust/deploy/rtc-livekit/README.md) 配置。

复用 [摘流](../20261221-media-node-drain/REPORT.md) 和 [自动接管](../20261221-media-node-automatic-takeover/REPORT.md) 的环境。受阻轮使用 `-MediaNodeExit -StandbyDrained -ConcurrentMediaTakeover`，对照轮使用 `-MediaNodeExit`。
