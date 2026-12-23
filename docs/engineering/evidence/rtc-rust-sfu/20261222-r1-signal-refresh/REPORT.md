# Rust SFU 信令续签和过期后的 SDK 恢复

2026-12-22。在真实 Identity、Collaboration、PostgreSQL、Redis、JetStream、受保护 Go、Rust 及 Chromium 159.0.8154.112 上，使用固定的 `livekit-client@2.26.3` 和实际媒体凭证。两个 SDK 先建立 WSS、ICE、DTLS、SRTP 并解码双向音频。完整手机或桌面网络切换继续按原矩阵。 构建 · 最终环境

旧构建在初次签发自然过期后没有可用的刷新授权，退出码 1，保留 失败基线。候选在租约有效时通过实际 `RefreshToken` 帧续签，最多 30 秒，刷新后的房间、席位身份及媒体授权与真实原始凭证一致。中断原 WSS 后，官方 SDK 保留同一参与 SID 和入站音频统计 ID，并继续收到可解码 Opus。

两轮分别在纯 Opus 和 Opus/VP8 下收到真实续签，验证过期后的 SDK 恢复、原席位权限、真实注销和失联，端侧继续取得实际媒体。最后一轮直接重放捕获到且仍在有效期的 Rust 刷新凭证，真实注销后在旧 SID 的 WSS 升级收到 403。官方 JSON 与 Protobuf RoomService 客户端的实际权限和撤权回归同时通过。总共三轮修复后测试退出码均为 0。 Opus · Opus/VP8 · 有效期内刷新凭证被拒
