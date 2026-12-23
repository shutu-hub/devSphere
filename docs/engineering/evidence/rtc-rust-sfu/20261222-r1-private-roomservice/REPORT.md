# Rust SFU 私有 RoomService 首批只读验证

2026-12-22，固定 Go 1.27.4、上游 LiveKit 依赖、Chromium 159.0.8154.112 和 `livekit-client@2.26.3`。两套隔离拓扑均有真实 PostgreSQL、Redis、JetStream、Identity 和 Collaboration。官方生成的 Go Protobuf Twirp 客户端访问 Rust 媒体进程的环回管理监听，媒体用户通过独立 WSS 和真实 ICE/DTLS/SRTP 入会。两用例单独绑定实际构建哈希。 Rust 构建 · 客户端构建 · Opus 环境 · Opus/VP8 环境

| 场景 | 实测 |
| --- | --- |
| 真实读取 | `ListRooms` 按真实房间名读到有效 SID 和 2 人，按其他名称返回空。`ListParticipants` 读到 2 个真实 `ACTIVE` 参与者，`GetParticipant` 的 SID 与列表一致并包含实际发布轨。缺参与者返回 Twirp `not_found`。 |
| 权限隔离 | 错房管理、仅列表角色查询参与者、仅房间管理角色读取全节点房间，以及真实参会凭证访问三条路由都返回 `unauthenticated`。公开信令监听的 Twirp 路径返回 404。 |
| 停流与回收 | 真实注销后，官方客户端查原参与者返回 `not_found`，同房列表仅剩另一人。旧 SID 的重新升级得到 403。原有双向 Opus、VP8 场景及权威链路失联检查同时通过。 |

首批两轮退出码均为 0。 Opus 原始日志 · Opus/VP8 原始日志

后续在同一固定描述符上实现 ProtoJSON。锁定增加 `prost-reflect 0.16.3` 及其两项传递依赖。使用同一入口的官方 Protobuf 和 JSON 客户端分别重跑完整只读案例。Opus 与 Opus/VP8 两轮均通过，包括实际发布轨、权限拒绝和真实注销后的列表变化。RoomService 写入、完整 S03 差分及独立验收继续执行。 构建 · 锁定变更 · 双编码 Opus · 双编码 Opus/VP8
