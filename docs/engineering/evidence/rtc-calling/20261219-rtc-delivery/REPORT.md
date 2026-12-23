# RTC P1 Realtime 按设备授权投递自测

2026-12-19。使用实际 Collaboration、Outbox、Identity、PostgreSQL、NATS JetStream/Core、Redis、RTC Router 与双 Gateway，在隔离网络中连接四个真实 WS v5 客户端。真实账号登录并领取一次性票据，呼叫、接听、登出和移除成员通过产品接口。

| 场景 | 结果 |
|---|---|
| 失败基线 | 已建立真实呼叫，已验证调用方访问 RTC 受众入口返回 404，断言需要 200。环境 · 日志 |
| 实际授权读取 | 当前受众只含参与账号。内部调用令牌返回各设备视图，用户 access token 拒绝。错误设备、非收件人和错误版本得不到对应视图，重复连接身份拒绝。真实拉黑后双方退出直聊受众。日志 |
| 双 Gateway 到达 | 发起人和被叫两台设备收到真实邀请帧。同账号抢接设备收到 `on_this_device=true`，另一设备收到 `false`，未受邀群成员无事件。环境 · 日志 |
| 旧提示、漏投及 DLQ | 捕获两节点实际 Core 提示，分别在真实登出和管理员移除成员提交后重放。仍在测试窗口内的原连接未收到呼叫数据。发起方离线期间提交终态，重新连接后由活动列表与详情恢复。实际非法信封写入 JetStream DLQ 后原 durable 清空。日志 |
| 媒体联合回归 | 同一轮完成真实双向 RTP、漏回调对账、活动快照和 Outbox 发布恢复，再完成两节点 WS 授权验收。环境 · 日志 |
| Electron 协议入口 | 原解析器对 `call.changed` 返回 `null`。加入 v5 控制帧后，协议测试 9/9，真实 Gateway 抓取的帧通过 Electron Main 使用的同一解析器。`pnpm typecheck` 通过。当前命令行 Node 为 24.21.0，工程声明版本为 24.24.0。失败基线 · 协议测试 · 真实帧 · 类型检查 |
| 现有功能和部署配置 | Collaboration 与 Realtime 单元测试分别 76/76、92/92，JetStream 预配置程序编译通过。固定 NATS 镜像校验实际 Compose 使用的配置语法通过。Rust 回归 · NATS 配置检查 |

RTC Router 在 Realtime 中独立运行，使用过滤的 `rtc-call-delivery` durable 和专用 NATS 凭据。Gateway 据 Core 提示在入队前读取 Collaboration 权威视图，WS 数据保持按设备裁剪。重连验证由实际 WS 客户端读取 HTTP 快照。桌面响铃、renderer 版本合并和自动校准、打包产品端到端、正式容量与独立验收继续按 [验收计划](../../../rtc-acceptance-plan.md) 执行。[部署说明](../../../../../syncwave-rust/deploy/rtc-livekit/README.md)

首轮 WS 联调通过邀请及设备绑定，在测试夹具解析真实 `204 No Content` 移除响应时失败。改为校验 HTTP 状态后，后续回归通过。首轮

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -CallDelivery -CallRealtime -EvidencePath <ws-evidence>
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -CallDelivery -CallRealtime -MediaCallbacks -MediaReconcile -CandidateFlavor protected -EvidencePath <media-ws-evidence>
```
