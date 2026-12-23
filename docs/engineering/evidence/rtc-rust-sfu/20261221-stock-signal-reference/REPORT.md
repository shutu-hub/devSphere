# 原版 LiveKit 信令与恢复参考

2026-12-21（Asia/Shanghai）。Windows 运行实际源自固定 `v1.14.1` / `8a74bad9688b94282ffb8f511a1f6645738886d1` 的原版 LiveKit。Go 探针使用原版依赖的固定协议模块。浏览器为 Chromium `159.0.8154.60`，官方 `livekit-client 2.26.3` 显式走实际本机连接。两轮信令测试及单独的 RoomService 回归均退出 0。 环境与哈希 · 重复运行 · 退出码

| 参考用例 | 原版实测 |
| --- | --- |
| 验证与升级 | `/rtc/validate`、`/rtc/v1/validate` 对合法输入为 200 和 `success`。普通 GET 到升级路由返回 404。缺失、过期凭证和无加入权限返回 401，签发身份或房间为空返回 400。v1 缺包、无效 base64、无效内外层 protobuf 和无效 GZIP 也返回 400。验证与拒绝后 RoomService 确认未产生目标房间。 |
| 旧版 attributes | 无效输入在 `/rtc/validate` 返回 400；同一输入在 `/rtc` 允许 101，首帧 Join 保留签发者指定的属性。旧版 `publish` 后缀被拒绝。 |
| 首次 Join 与元数据 | v0、v1 NONE、v1 GZIP 三种输入的第一条二进制帧均为 Join。URL 中的其他房间值不改签发房间。v1 当前凭证许可时采用请求 metadata，空的属性覆盖值保留原属性；没有更新权限时预检和升级均 401。 |
| 两款 Ping | 首帧 Join 之后均收到旧版 `pong` 与结构化 `pong_resp`。结构化响应回显客户端时间戳，服务器时间戳在请求之后。 |
| 参加者缺失的恢复 | 两条信令路径均观察到 101，随后首帧 `Leave(STATE_MISMATCH, RECONNECT)`。 |

原始 API 与帧断言 · 第二轮

## 固定官方 SDK 的真实恢复

浏览器两端先发布与订阅真实 440 Hz Opus。接收端要求实际 RTP、非掩蔽的解码样本及音轨频谱出现源音。夹具只中断发布端的 WebSocket，媒体套接字继续使用回环网络。正常恢复实际走 `/rtc/v1`，先观察服务端字段 19，再观察客户端字段 12；发布者参与 SID 保持，接收端音频统计 ID 保持且解码继续。

独立的第二次信令故障中，通过真正的上游 RoomService 移除旧参与者，再放行恢复信令。先观察旧恢复连接的字段 8，随后在新连接的第一帧观察字段 1；SDK 自动取得新 SID，接收端以新的音频统计 ID 恢复可解码源音。帧探针只保留最外层字段号和方向。 软恢复及完整重连 · 官方 RoomService 回归

早期探针把浏览器的音频能量统计字段当作必要判定，未能通过初始媒体检查。改用接收轨道的频谱检测，并同时验原生入站 RTP 和非掩蔽样本。两轮正式结果都达到新的直接音频断言。 早期观察

## 机器可读字段

从固定生成模块的描述符递归导出 4 个信令根消息、152 个消息、44 个枚举和 14 个 RoomService 方法。文件包括原型字段号、类型、oneof、presence、基数及 RPC 的输入输出和默认 Twirp 路径。测试逐项验证和当前观测相关的 8 个固定 tag。 字段目录 · 第二份目录

已验证的行为是原版参考。受保护 Go 与 Rust 的差分及其权威权限范围仍按 [对齐矩阵](../../../../../openspec/changes/rtc-rust-sfu/parity-matrix.md) 执行。

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-r0/run-roomservice-reference-windows.ps1 `
    -StockBinary $stock -ChromiumExecutable $chrome -EvidencePath $evidence -Signaling
```
