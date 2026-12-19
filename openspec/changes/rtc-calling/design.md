# Design

## Context

2026-12-19。方案已按用户指令进入执行准备。本文列出当前设计和门禁，撤权实现、协议和验收环境须在对应 Apply 前冻结合入。基线为实际 `syncwave-rust/`、`syncwave-web/` 和 [生产架构](../../../docs/refactor/production_architecture.md#47-rtc)。旧 Vue 的 P2P 代码作为交互参考。先完成真实验收所依赖的媒体实验，再推进完整桌面交付。

## Goals / Non-Goals

**Goals:** Windows 打包应用中完整的单聊和群聊通话、真实媒体、恢复和通话记录。单区 16 人群通话、最多 8 路相机与 1 路屏幕共享。单聊和群聊使用同一 SFU/TURN 路径。

**Non-Goals:** 应用完全退出后的平台唤醒、移动端、会议预约、录制、SIP、跨区级联和端到端密钥体系。可运营的传输加密和授权撤销属于本变更。

## Decisions

### 数据、状态与原子操作

| Owner | 数据和操作 |
|---|---|
| Collaboration | `rtc_calls` 保存 `call_id/room_id/kind/initiator/state/version`、呼叫和接通/终止时间、终止原因、媒体房间代次及期限。活跃呼叫按 room 部分唯一，终态按时间和 ID 稳定分页。 |
| Collaboration | `rtc_call_members` 主键 `(call_id,user_id)`，记录邀请和参与状态、成员 epoch、获胜的会话/设备、媒体连接代次和期限。按用户过滤活跃邀请和参与状态，按截止时间对账。 |
| Collaboration | `rtc_user_slots(user_id PK,call_id,...)` 序列化账号在途拨号或媒体席位。邀请接收者在接听前不占此槽。媒体席位和相机/共享发布额度以原子分配或等价的 SFU 内可验证检查实现。 |
| Collaboration | 重用现有 Outbox 和必要的用户控制恢复设施。为 RTC 提供有作用域的命令幂等记录，唯一 `(actor,command_id)`，请求指纹决定重放或冲突。持久化 ACK 只返回当前授权范围内的最小结果。 |
| Identity | 通过窄内部批量验证读取真实 `user/session/device` 状态。撤销后新检查拒绝。Media admission 和 Collaboration 通过授权接口验证，禁止跨服务读库。 |
| Realtime | JetStream 收到经版本化的呼叫事件，向明确的用户设备投递。在线租约属于 Redis，授权回查/失败关闭沿用当前投影规则。 |
| SFU | 持有媒体房间、会话、RTP 转发与短期媒体授权状态。每房间单媒体节点，TURN 负责中继。 |

业务状态为 `ringing -> joining -> active -> ended`。群通话创建后发起人获得 joining 席位，被邀请者各自响铃。参与状态区分 `invited/joining/joined/left/declined/missed/revoked`；媒体观察独立记录 `connecting/connected/reconnecting/disconnected`。单聊双方媒体路径建立后记录接通时间，群通话在首个媒体连接建立后 active。发起人取消与对方首次接听互斥；忙线、拒绝、取消、未接、权限撤销、媒体失败和正常结束均有可观测终因。群主持权限由当前群角色及呼叫发起人资格判定，发起人离开时其他席位可继续。聊天禁言的媒体效果由独立的通话管理权限决定。受邀群成员断线可在授权有效期内恢复，群内晚加入按当期成员资格和明确的呼叫邀请处理。

候选期限为响铃 30 秒、首次媒体入会 15 秒、已加入连接重连宽限 15 秒，超时按数据库时间及版本事务处理。单聊双方占槽处于同一成功接听事务。群席位达到上限返回容量冲突。房间、关系对、呼叫行和用户 slot 锁次序须与部分重叠的好友/黑名单/群成员操作一并画出并实测；关系对或用户需要多键时按数值排序。跨会话抢占只在当前房间范围尝试占槽，冲突退出，避免反向锁住另一个呼叫。应用重启后从按截止时间索引扫描的有界任务恢复，同一状态变更按条件更新和幂等事件提交。

### 契约与恢复

- HTTP 资源 `POST /v1/rooms/{room_id}/calls`、`GET /v1/calls/active`、`GET /v1/calls/{call_id}`、`GET /v1/rooms/{room_id}/calls`，`POST /v1/calls/{call_id}/{invite,accept,decline,cancel,leave,end,remove,media-authorization}`。冻结请求/响应、分页游标、决策表和授权错误后定稿。命令都复用同一 use case，输入约束、负向权限和错误码有对应契约测试。
- 普通调用由 Main 持有现有会话，命令以 `command_id` 去重。持久事件候选 `call.changed` 挂现行最终 WS 版本，带 `event_id/call_id/call_version` 和按收件人裁剪的视图。非收件人、已退群、受限成员不收到该状态。现有聊天消息 payload 禁止承载 SDP/ICE、token、响铃状态与媒体质量采样。
- RTC 活动列表是有界权威快照。Main 建立 WS 时并行取得快照后以版本合并，重连/显式缺口/独立有界校准复验，事件本身无需回源。通话终态摘要在现有消息流水线有明确唯一源键后写入，禁止伪造用户发送；历史权限跟真实房间可见性。摘要发送失败可独立恢复，避免阻塞通话结束。
- LiveKit webhook 验签校验原始字节哈希，限制大小和时间，事件 ID 去重，映射媒体房间、独立参与身份与连接代次，越代回调丢弃。漏回调使用有界 RoomService 校准。检查体验时客户端首个远端音轨实际播放和视频帧实际渲染分别计时。

### 媒体安全

凭证绑定 `call_id + room_generation + participant identity + active seat generation + device session`。SFU 可见身份使用可映射的不透明 ID；严禁把 Identity token、TURN 密码、凭证或私网 ICE 信息写入日志、Outbox 和遥测。权限显式声明音源、视频源、共享、订阅、data 权限。SFU 管理凭证仅内部使用。

媒体 WSS 准入覆盖 LiveKit v1.14.1 的 `/rtc`、`/rtc/validate`、`/rtc/v1`、`/rtc/v1/validate` 及 SDK 实际使用的恢复路径。管理面与原站信令隔离，未批准的 WHIP、WebTransport 和其他媒体接入口不暴露，媒体/中继公开端口无法绕过准入。每次准入复验当前权威，包含 SDK 提供的自动刷新凭证。现有参与者在媒体节点持有可过期授权，续期批量读取当前权威，只允许仍然当前的身份、房间和参与代次；外部踢人用于加快撤权。短期媒体授权不能只靠控制面事件触发：

1. 节点在发出请求前记录本地单调起点，以请求关联的短截止时间限制返回授权。迟到、越代、乱序、失败或过期响应不能延长已有许可。租约申请或续期每项都检查 Identity 会话和 Collaboration 当前事实，无缓存许可兜底。
2. 候选节点预算为授权最长 2 秒，保留 1 秒给调度、转发队列处置和测量误差。收发路径在许可过期后停止，处理停顿恢复和已入出站队列。撤销和分区后的上限从权威事务提交到 SFU 最后一个受限媒体包转发，目标最大 3 秒。
3. 固定源码的 `TokenRevocationConfig.Enabled` 默认为 false。开启后，普通移除存在一分钟时钟余量，可能允许近期 token 重进；`RemoveParticipant.revoke_token_ts` 支持显式边界。参见上游 `pkg/service/auth.go`、`pkg/service/roomservice.go` 和 `test/tokenrevocation_test.go`。P0 比较默认配置、原生撤销（含显式边界）、权威准入和节点内短授权。原生撤销检查依赖提供方的撤销记录和 RPC，单 WSS 准入也无法独立满足分区期间存量媒体上限；两者是不同的实验项。
4. 门禁覆盖并发握手、短分区、控制面长分区、旧 token/SDK 刷新 token、挂起恢复和旧节点晚到。通过实际结果决定准入层及最小节点改动；不能证明撤出上限时阻止该架构进入产品验收。

[Linux P0 证据](../../../docs/engineering/evidence/rtc-calling/20261219-linux-baseline/REPORT.md) 验证了显式撤销在双节点的凭证拒绝，并复现了原生撤销期间控制面失联后媒体仍能转发。建议将发布者和订阅者授权同时检查放在 paced RTP 最终 writer，保证重传和排队路径同样经过检查。初版 overlay 只验证受控单次本地租约，尚需接入真实权威授权与批量续期，并单测过期、漏续、越代、晚到响应及暂停恢复。测量需分别覆盖首次写入、RTX/FEC、双向流与受影响房间其他正常成员。

候选生产接口为仅对授权媒体节点开放的 `POST /internal/v1/rtc/lease-checks`。请求含节点身份、批次 nonce，及最多 100 个 `(call_id,room_generation,participant_id,seat_generation)` 检查项。Collaboration 使用自身的权威房间和席位信息，窄调用 Identity 批量确认真实会话与设备的当前状态；媒体节点的客户端声明不作为事实。授权结果必须绑定请求随机值与精确代次，依赖失败、未知状态、条目遗漏或超时均不续期。签发/续期资源预算先基于目标人数实测。

P0 首个 Identity 契约使用独立的内部 `POST /internal/v1/auth/sessions/rtc-status-batch`，只接受现有 Collaboration 服务凭证。请求 `{"sessions":[{"user_id":"…","device_id":"…","session_id":"…","platform":"win32"}]}` 接受 1–100 个不重复的会话 ID；Snowflake ID 使用十进制字符串。响应按请求序返回 `{"sessions":[{"session_id":"…","active":true}]}`。只有真实账号、归属于该账号的设备、平台和会话一致，且会话未被撤销、刷新生命周期尚有效，才返回 active。首次用户动作继续使用当前有效的 access token，短期 access token 的轮换不独自终止现有合法席位的授权。缺失或冲突项返回 false，依赖查询失败返回依赖不可用。重用 Identity 会话快照查询与批量输入规则，保留 Notifications 批量接口既有的调用权限及上限。Collaboration 必须从已绑定的席位读取输入并验证响应完整；返回 true 只供后续权限合取，不能直接授权媒体。

发送路径拟持有发布者、接收者各一份本地期限引用。只读单调时间和当前原子状态，避免每包查表或远程调用。续期只更新当前席位的原子期限，旧会话的引用保持吊销。队列出站需再次检查这两个期限，后台定时清理传输和轨道。限制是同频通话的应用数据通道须显式关闭，直到其独立的鉴权和队列行为另有对应证据。该候选设计须经真实 Identity/PostgreSQL、分区和端到端恢复测试后才冻结。

### 桌面、部署与运维

Main 控制可信 frame、当前账号、动作和窄权限，renderer 使用固定 `livekit-client` 进行采集和传输；关闭、导航、换号、撤权和退出时清资源。媒体 permission check/request 和 screen capture handler 都做来源、活动许可和用户触发检查。CSP 只放行配置的媒体 WSS 和实际所需资源。产品 Surface 与按键、权限错误、焦点恢复、最小/缩窄视口、reduced motion 和对比度按现有 [桌面 UI 合同](../../../docs/engineering/desktop-ui-design-contract.md) 冻结。

上游定位为 LiveKit `v1.14.1` / `8a74bad9688b94282ffb8f511a1f6645738886d1`，配置/镜像 digest/包版本在 P0 固定。媒体有独立网络、外部可达地址、UDP 和 TURN/TLS、密钥轮换、耗尽监控、进程管理和摘流。已有业务栈与媒体 Redis 键空间、资源和权限隔离。迁移只新增所需表/权限和索引，应用前备份/恢复演练；回退前停止新呼叫并摘流，保全已写的通话事实。

测量按阶段记录响铃、接听、信令、ICE、远端音视频、断线恢复、鉴权和撤权区间，以及 SFU CPU/内存/队列、码率、丢包、RTT、冻结、TURN 比例、端口、Outbox 年龄和连接池。维度只用低基数；trace 上传事件不附原始 token、SDP 或逐包用户标签。验收见 [RTC 验收计划](../../../docs/engineering/rtc-acceptance-plan.md)。

## Risks / Trade-offs

- 1∶1 走 SFU 的带宽成本由目标网络和实测 QoE 一起决定。16 人房间基准独立于全站负载，记录摄像头的实际发布、订阅和共享分布。
- 权限续期失联时媒体短时中断是明确的失败关闭行为；租约和正常抖动的成本在 P0/P2 共同测量。
- 现有同频分支同时有其他变更。实施前固定被测 revision、未跟踪文件哈希、配置和最终协议，不从旧证据推断当前实现。
