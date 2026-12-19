# Proposal

## Why

同频需要用可复现的协议、媒体质量、恢复和性能证据来决定是否替换 Go/Pion SFU。替换应保留 Windows 通话行为和已验证的撤权边界，提供独立部署、长期运维和可回退路径。

## What Changes

- 固定 LiveKit Server v1.14.1、协议源码、JS SDK、实际 Go 基准镜像与编解码/网络矩阵，建立按功能与包级行为追溯的差分测试。
- 候选底座 str0m、webrtc-rs/rtc 同场实测，选择一个实现媒体传输。用 Rust 完成信令、会话生命周期、SFU 转发、反馈/拥塞控制、节点放置、权限、运营和恢复。
- 以未经修改的冻结服务端作为上游兼容对照，以通过撤权验证的现有部署作为同频安全和等质量性能对照。客户端用同一固定官方 JS SDK。
- 上游兼容目标为同频使用的完整协议与其公开声明支持的接口集合。逐端点、功能和字段列清单，SDK 与 RoomService 覆盖分支由实测确认。额外 SDK、Egress、Ingress、SIP、Agent、跨区级联和端到端密钥管理单独确定范围。
- 前置为 [rtc-calling](../rtc-calling/proposal.md) 的安全、产品和压测基准。配对 A/B 分别验收 CPU 至少下降 20%、稳态内存至少下降 15% 且峰值不升高、可持续并发至少提高 20%、弱网中断和节点退出恢复 P95 各改善至少 20%。只有质量、安全、差分、故障、负载、回退与独立验收全部通过才进入替换决策。

## Capabilities

### New Capabilities

- `rtc-rust-sfu`：Rust 媒体信令、转发、服务集群与 LiveKit 对照门槛。

### Modified Capabilities

目前无已归档能力 deltas。同频业务 API、同步、用户标识与会议语义沿用 RTC 产品契约。

## Impact

涉及独立 Rust 媒体进程、受控 WSS/UDP/TURN、SDK 与 protobuf 锁定、媒体节点路由、测试/可观测性、升级与回退验收。遵循 [RTC 主变更](../rtc-calling/proposal.md) 与 [验收标准](../../../docs/engineering/acceptance-standard.md)。
