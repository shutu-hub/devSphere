# LiveKit 原版 RoomService 参考行为

2026-12-20（Asia/Shanghai）。Windows PowerShell 和 Go 1.27.4 在本机环回地址启动一套隔离原版 LiveKit。源码为 `v1.14.1` 的固定提交 `8a74bad9688b94282ffb8f511a1f6645738886d1`，官方生成客户端来自其锁定的 `github.com/livekit/protocol v1.56.1-0.20261215180639-74479d5d92ba`。构建与用例均退出 0。 构建记录 · 运行记录

- 同一房间的有效参会凭证逐项调用 14 个 RoomService 方法。14 个请求均返回 Twirp `unauthenticated`。
- 具备创建、列出及当前房间管理权限的凭证实际创建房间，按名列出并匹配同一房间 SID，查询到空参与者列表，删除后按名列出为空。
- 在第二套新节点先创建目标房间后运行同样的参会凭证矩阵，然后以另一个房间的管理凭证请求目标房间参与者。观察到全部权限拒绝，目标房间 SID 保持一致，授权读取和删除仍成功。第一轮 15 个子场景，第二轮 16 个子场景通过。后续差分继续补入已接通参与者的管理、错误与并发用例、加固 Go 管理边界和 Rust 实现。 第一轮 · 第二轮 · 第二轮环境

复现入口为 [PowerShell 夹具](../../../../../syncwave-rust/tests/fixture/rtc-r0/run-roomservice-reference-windows.ps1)。固定源码的信令端点、protobuf 字段和 14 个 RPC 已录入 [协议对齐矩阵](../../../../../openspec/changes/rtc-rust-sfu/parity-matrix.md)。

## 已接通参与者与浏览器 RPC

两套独立运行使用同一固定原版节点、生成的 RoomService 客户端、两个 LiveKit 上游 Pion 测试客户端及 Chromium 159.0.8154.60 的 `livekit-client@2.26.3`。相同版本记录在 正式运行 和 清理与凭证隔离调整后复验，两轮均退出 0。

| 用例 | 原版观测 |
| --- | --- |
| 查询与元数据 | `ListParticipants` 列出两个活跃参与者。`GetParticipant` 返回实际麦克风轨和与信令一致的参与 SID。更新参与者名称、备注和属性，订阅者收到变更事件。房间元数据写入后从房间列表读回。 |
| 订阅、静音与移除 | 接收侧已有 Opus RTP。撤销订阅和管理静音均停止收包，恢复订阅或发布者自行解除静音后继续收包。默认配置下管理解除静音为 `failed_precondition`。移除后停止收包，列表仅保留剩余参与者，查已移除参与者和重复移除均为 `not_found`。每次停流须连续静默 300 ms。 |
| `SendData` | `RELIABLE` 数据抵达指定参与者，另一个参与者在 300 ms 窗口内未收到。 |
| `ForwardParticipant` / `MoveParticipant` | 缺目标房权限为 `unauthenticated`，有匹配权限但同源同目标为 `invalid_argument`。合法跨房请求到达原版 OSS 实现后返回 `unknown`，正文为 `not implemented`。原参与者 SID 保持一致。 |
| `PerformRpc` | 使用真实浏览器 SDK 注册处理器，RoomService 请求进入浏览器并返回匹配载荷。无目标身份为 `invalid_argument`，不存在目标为 `unavailable` 和 `no response from servers`，未注册方法为 `invalid_argument` 和 SDK `RpcError 1400`。 |

正式输出 · Prometheus 初始化失败 · 跨房错误码初轮 · RPC HTTP 超时初轮 · RPC 无目标路由 · 浏览器错误码初轮

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-r0/run-roomservice-reference-windows.ps1 -StockBinary <固定原版节点> -ChromiumExecutable <本机 Chromium 路径> -EvidencePath <证据目录>
```

以上为原版对照。受保护 Go 管理边界、Rust 差分、其他并发与恢复矩阵继续按 OpenSpec 执行。
