# 同频 Rust SFU

独立媒体进程提供 `/rtc/validate`、`/rtc/v1/validate` 和 `/rtc/v1`。HTTP 监听作为 TLS 接入侧的上游。预检和升级各自验证凭证与权威席位。v1 流程提供真实 SDP 媒体传输建立、节点内在房状态、连接续租、Opus 麦克风与 VP8 摄像头的发布订阅和 RTP 转发。固定 SDK 已对照验证双向 Opus、单向 VP8 及同 SID 软恢复。完整视频和其余信令及媒体矩阵继续按 R1 验证。

- `SYNCWAVE_SFU_BIND` 为 HTTP 上游监听地址。
- `SYNCWAVE_SFU_MEDIA_IP` 为节点 UDP 绑定与 host candidate 地址，省略时使用 HTTP 监听的具体 IP。
- `SYNCWAVE_RTC_AUTHORITY_URL` 为 Collaboration 内部 HTTP 或 HTTPS 根地址。
- `SYNCWAVE_RTC_AUTHORITY_TOKEN` 为当前节点在 Collaboration 登记的独立凭证。
- `SYNCWAVE_RTC_LIVEKIT_API_KEY` 和 `SYNCWAVE_RTC_LIVEKIT_API_SECRET` 为同频媒体凭证签发配置。签发密钥与节点凭证独立。
- `SYNCWAVE_SFU_WEBHOOK_API_KEY` 与 `SYNCWAVE_SFU_WEBHOOK_API_SECRET` 启用向 Collaboration 发送签名入媒、离场事件。两项须一同配置，使用 Collaboration 为当前节点登记的独立回调凭证。
- `SYNCWAVE_SFU_ROOM_SERVICE_BIND`、`SYNCWAVE_SFU_ROOM_SERVICE_API_KEY` 和 `SYNCWAVE_SFU_ROOM_SERVICE_API_SECRET` 一起启用环回 RoomService 监听。当前通过官方 Protobuf 和 JSON Twirp 客户端验证 `ListRooms`、`ListParticipants`、`GetParticipant`。使用独立管理凭证，`roomList` 可列房间，`roomAdmin` 仅访问令牌指定房间。

```powershell
cargo build --manifest-path syncwave-rust/Cargo.toml --locked -p syncwave-sfu
```

Prost 从仓库中的固定描述符生成构建用 Rust 类型。[协议来源与重新导出](protocol/README.md) · [R1 验收任务](../../../openspec/changes/rtc-rust-sfu/tasks.md)
