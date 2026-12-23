# Rust SFU 的 v1 VP8 屏幕共享对照

固定受保护 Go、Rust、Chromium 159.0.8154.112 和 `livekit-client@2.26.3`。两条 WSS 使用实际签发席位及真实 PostgreSQL、Redis、JetStream、Identity 和 Collaboration。用动态画布经官方 SDK 发布 `screen_share`，接收端以实际 RTP、解码、呈现和像素变化核对。 环境与哈希 · 构建

旧 Rust 未确认共享发布，SDK 超时。Go 同轮完成。修复后两引擎都拒绝另一席的第二路共享，返回 `LIMIT_EXCEEDED`。取消订阅后远端 RTP 停止，源端持续发送。重新订阅取得实际播放，取消发布释放额度，重新发布取得新的轨道 SID 和新画面。Rust 接收的实际 PLI 抵达发布端，真实注销后接收端无新视频 RTP。 失败基线 · 修复复验

摄像头独立额度的原有发布、重订阅、撤权和音频对照另行通过。该份证据覆盖媒体节点的共享轨，Windows 原生来源选择继续使用产品侧打包测试。尚需补齐 M05 的待发布和停止前首包竞态专项、满房以及弱网共享质量。 摄像头回归
