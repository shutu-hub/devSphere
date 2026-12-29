# 同频 Rust SFU

同频媒体节点通过 `/rtc/validate`、`/rtc/v1/validate` 和 `/rtc/v1` 提供客户端预检与会话信令。TLS 入口转发 HTTP 和 WebSocket 请求。预检和升级各自向 Collaboration 验证媒体凭证与权威席位，节点在转发时检查当前租约。

## 节点配置

- `SYNCWAVE_SFU_BIND` 为 HTTP 上游监听地址。
- `SYNCWAVE_SFU_MEDIA_IP` 为节点 UDP 绑定与 host candidate 地址，省略时使用 HTTP 监听的具体 IP。
- `SYNCWAVE_SFU_MAX_SESSIONS` 设置节点进程的媒体会话上限，取值 1–4096，默认 512。满额新入会返回 503，同 SID 恢复沿用原会话位。配置值作为资源边界，实际可持续容量由负载验收决定。
- `SYNCWAVE_SFU_TURN_URLS` 与 `SYNCWAVE_SFU_TURN_SHARED_SECRET` 一起启用外部中继。例如 `turn:relay.example.test:3478?transport=udp,turns:relay.example.test:5349?transport=tcp`。共享密钥由部署方与中继配置同步，区别于权威和媒体签发密钥。有效入会或同 SID 恢复会获得 1 小时中继凭证。每次媒体转发继续校验当前席位授权。
- `SYNCWAVE_RTC_AUTHORITY_URL` 为 Collaboration 内部 HTTP 或 HTTPS 根地址。
- `SYNCWAVE_RTC_AUTHORITY_TOKEN` 为当前节点在 Collaboration 登记的独立凭证。
- `SYNCWAVE_RTC_OBSERVATION_BIND` 与 `SYNCWAVE_RTC_OBSERVATION_TOKEN` 一起启用私有房间观察监听。绑定私有地址或环回地址，使用独立凭证。Collaboration 读取当前活跃席位与入会时间用于对账和节点接管。
- `SYNCWAVE_RTC_LIVEKIT_API_KEY` 和 `SYNCWAVE_RTC_LIVEKIT_API_SECRET` 为同频媒体凭证签发配置。签发密钥与节点凭证独立。
- `SYNCWAVE_SFU_WEBHOOK_API_KEY` 与 `SYNCWAVE_SFU_WEBHOOK_API_SECRET` 启用向 Collaboration 发送签名入媒、离场事件。两项须一同配置，使用 Collaboration 为当前节点登记的独立回调凭证。
- `SYNCWAVE_SFU_ROOM_SERVICE_BIND`、`SYNCWAVE_SFU_ROOM_SERVICE_API_KEY` 和 `SYNCWAVE_SFU_ROOM_SERVICE_API_SECRET` 一起启用环回管理监听。使用独立管理凭证。操作和权限见 [房间管理契约](../../../openspec/changes/rtc-rust-sfu/design.md#s03-私有-roomservice)。

## 构建

```powershell
cargo build --manifest-path syncwave-rust/Cargo.toml --locked -p syncwave-sfu
```

构建时从固定协议描述符生成 Rust 类型。重新生成描述符见 [协议依赖](protocol/README.md)。

计划摘流与双引擎回退使用 Collaboration 的节点放置规则，见 [媒体节点运维步骤](../../deploy/rtc-livekit/README.md#隔离环境双引擎接流与回退)。
