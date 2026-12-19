# LiveKit 上游基线（Windows）

2026-12-19。研究 checkout 为原版自托管 LiveKit `v1.14.1`、`8a74bad9688b94282ffb8f511a1f6645738886d1`，工作树干净。协议模块为 `v1.56.1-0.20261215180639-74479d5d92ba`。上游测试复查，未调用同频产品入口。

## 结果

| 执行 | 结论 | 证据 |
|---|---|---|
| 原生 Windows Go 1.26.9 两次 `go test ./pkg/sfu/...`，第二次使用 `-count=1` | 两次退出 1。两次共有 Buffer FEC、FlexFEC stale、RTPStats FEC 失败；第二次另遇 downtrack FlexFEC 子用例空指针。 | [环境和退出码](environment.txt)、[第二次完整输出](sfu-suite.log.gz) |
| Go 1.26.9 对 4 个上游 FEC 相关断言各独立复跑 3 次 | 10/12 次失败。DroppedPacket 失败 1/3，其余三项分别失败 3/3。 | [逐次日志](fec-recheck.log) |
| Go 1.27.4（上游 Dockerfile 选择的工具链）对相关 SFU 测试重跑 | 退出 1。DownTrack 测试本轮通过，Buffer/FlexFEC/RTPStats 相关失败仍复现。 | [环境和退出码](go1.27.4-environment.txt)、[复跑输出](go1.27.4-fec.log) |
| 原生 Windows 单节点真实连线、发布订阅、原生 token 撤销 | 3 组上游集成测试通过，覆盖 18 个叶子子用例、三个信令路径。 | [运行器](run-loopback.ps1)、[环境和退出码](loopback-environment.txt)、[逐项结果](loopback-test-results.jsonl) |

第二次全量日志解压后 SHA-256 为 `7b38fa1ea1b88b6e1516f28cdb88e2af47c3d6a3875d89737409dcaffe045e40`。没有修改上游源码或放宽失败断言。

## 撤销行为

源码 `pkg/config/config.go` 定义了默认关闭的 `token_revocation.enabled`。`pkg/service/auth.go` 读取房间和参与者的撤销记录，默认时间边界带一分钟余量。启用原生撤销并调用普通踢人后，近期 token 在本次真实单节点用例中仍可重新入会。给 `RemoveParticipant` 设置显式 `revoke_token_ts` 后，旧 token 在测试路径被拒；无活动参与者时同样可记录撤销。时间越界的请求返回无效参数。`rtc-calling` 的独立门槛是所有新准入复验同频当前资格，以及在媒体/控制面分区时，已有流量于权威撤销后三秒内停止转发。

本地连线使用真实 LiveKit 和两个以上上游 Pion 客户端。Go overlay 仅改夹具监听地址和端口、候选地址与传输配置，避开现有服务，未改变测试用例或产品代码。测试检查 Opus/VP8 轨道与订阅，也检查真实信令连接。该结果不证明 Electron 实际解码、双物理终端、TURN/TLS、跨节点撤权、网络隔离、质量预算或生产性能。

## 后续复验

候选原因之一是零时间间隔：`pkg/sfu/rtpstats/rtpstats_base_lite.go::toProto` 在耗时为 0 时返回 nil，相关测试紧接第一批包构造读取统计；`pkg/sfu/flexfec/encoder.go` 的 stale 判断使用严格大于阈值。平台计时是否导致全部失败仍需目标 Linux 环境实测。将 Go 1.27.4 与对应 Linux 镜像固定后复跑完整上游基准，保留失败；再按 [RTC 验收计划](../../../rtc-acceptance-plan.md) 做 3 秒撤权、真实 TURN/TLS 和打包 Electron。当前 `rtc-calling` 产品门禁和 `rtc-rust-sfu` 替换门禁均未验收。
