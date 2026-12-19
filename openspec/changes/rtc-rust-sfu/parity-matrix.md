# LiveKit 源码对齐矩阵

所有行当前为未验证。对齐锚点为 LiveKit `v1.14.1` / `8a74bad9688b94282ffb8f511a1f6645738886d1`，协议模块 `v1.56.1-0.20261215180639-74479d5d92ba`。实现前展开到端点、protobuf 字段和条件分支，并补准确行号、SDK 版本、输入与完整证据路径。

[底座候选初检](../../../docs/engineering/evidence/rtc-rust-sfu/20261219-candidate-intake/REPORT.md) 已包含两套依赖版本与上游库测试，不能用于替代以下协议和媒体差分。

| ID | 关键源码 | 可观察断言 | 输入及证据 |
|---|---|---|---|
| S01 | `pkg/service/rtcservice.go`，`livekit_rtc.proto` | `/rtc`、`/rtc/v1`、validate、升级、鉴权、JoinResponse、重复/越序信令与断开原因 | 相同 SDK 记录帧、规范化状态、错误和事件偏序 |
| S02 | `RoomManager.StartSession`、`Room.Join`、`Room.ResumeParticipant` | 新参与者与恢复语义、重复身份、ICE restart、全重连、替代连接与状态同步 | 双客户端和自动切网，捕获 `SyncState`、真实收发与越代事件 |
| S03 | `pkg/service/roomservice.go`、`livekit_room.proto` | 房间和参与者管理、权限更新、移除、静音、订阅、通知与错误 | 官方客户端逐 RPC 成功、空目标、重复、无权限、并发和失败结果 |
| S04 | `pkg/rtc/transportmanager.go`、`pkg/service/turn.go` | SDP/codec、ICE/DTLS/SRTP、连接角色、UDP/TCP/TLS 中继、重协商、失效状态 | Electron、Go 负载客户端、双向包、实际选中候选类型、超时 |
| M01 | `pkg/sfu/downtrack.go::WriteRTP`、`pkg/sfu/forwarder.go::GetTranslationParams` | SSRC 与序号/时间戳映射、切层、重协商、暂停恢复、扩展头、AV 同步 | 确定性 RTP fixture 和视频标记帧，校验包级语义与解码 |
| M02 | `pkg/sfu/buffer/`、`pkg/sfu/rtpstats/` | 缓存和显式界限、RTX/NACK、PLI/FIR、重复/乱序/回绕、RTCP SR/RR | 受控序列、丢包、重复 NACK、计时与内存上限 |
| M03 | `pkg/sfu/streamallocator/`、`pkg/sfu/forwarder.go` | 带宽估计与反馈、音频优先、弱网订阅者独立降级、恢复上切与共享质量 | 负载端网络轨迹一致，记录分辨率、帧率、冻结、音频缺口、恢复 |
| M04 | `pkg/rtc/` 数据、轨道和房间生命周期路径 | 音频/相机/屏幕来源、静音、停轨、订阅重放、数据通道契约与权限配置 | 相同 SDK 通过已有产品路径及每个声明的公开接口端到端取证 |
| O01 | `pkg/routing/redisrouter.go::GetNodeForRoom`、节点选择、摘流路径 | 放置、启动并发、容量拒绝、摘流、重启、房间和参与者回收 | 多媒体节点、独立 Redis、接管、分区和控制面缺失 |
| O02 | `RoomService.RemoveParticipant`、`APIKeyAuthMiddleware`、`RoomManager.refreshToken`、`test/tokenrevocation_test.go` | 原生撤销关闭、开启且默认余量、开启且显式时间边界分别对照。遵守同频最终授权，并验证存量媒体限时停止、失联失败关闭 | 平台撤权和包时间戳、回放既有及 SDK 刷新 token、两轮真实分区 |
| O03 | LiveKit telemetry、部署配置、健康和事件路径 | 监控、告警、排空、补偿、容量、资源回落、升级回退 | 拓扑、命令、值班手册、24 小时 Soak、受控切换 |
