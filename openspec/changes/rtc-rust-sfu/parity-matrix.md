# LiveKit 源码对齐矩阵

Rust 差分仍待逐项验证。对齐锚点为 LiveKit `v1.14.1` / `8a74bad9688b94282ffb8f511a1f6645738886d1`，协议模块 `v1.56.1-0.20261215180639-74479d5d92ba`。原版参考实测和字段目录见下文。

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
| M05 | `ParticipantImpl.addPendingTrack`、`addMediaTrack`、同频 `protected_publications.go` 与 `protected_visual_sdp.go` | 16 席位、8 摄像头、1 共享。并发最后一席、`LIMIT_EXCEEDED`、同源重复、待发布超时、迟到轨道、取消发布回收及房间代次隔离。已协商停止接收的 MID 在发布端应答前释出对应额度。 | 同一真实授权与 SDK/探针重复执行发布和重新领取，分别覆盖已发送媒体及首包前取消。比较接收端的新轨 ID、解码和其他轨持续传输。 |

[Rust v1 H.264 SDK 对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-h264/REPORT.md) 覆盖七组实际协商 SDP、有效帧、PLI、释放重发和注销停流。[VP8 屏幕共享对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-screen-share/REPORT.md) 覆盖两席竞争一条共享的 `LIMIT_EXCEEDED`、释放和真实画面。[R1 RTX/NACK](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-v1-rtx/REPORT.md) 经隔离的环回数据面分别丢弃实际的上行与下行 SRTP 包，验证 VP8、H.264 受限基线和 High 的 NACK、实际 RTX 及继续呈现。撤权时观察主流、RTX 停止。满房、首包前竞态、分层、不同 SPS 实际码流、连续丢包和缓存窗口继续独立验证。
| O01 | `pkg/routing/redisrouter.go::GetNodeForRoom`、节点选择、摘流路径 | 放置、启动并发、容量拒绝、摘流、重启、房间和参与者回收 | 多媒体节点、独立 Redis、接管、分区和控制面缺失 |
| O02 | `RoomService.RemoveParticipant`、`APIKeyAuthMiddleware`、`RoomManager.refreshToken`、`test/tokenrevocation_test.go` | 原生撤销关闭、开启且默认余量、开启且显式时间边界分别对照。遵守同频最终授权，并验证存量媒体限时停止、失联失败关闭 | 平台撤权和包时间戳、回放既有及 SDK 刷新 token、两轮真实分区 |
| O03 | LiveKit telemetry、部署配置、健康和事件路径 | 监控、告警、排空、补偿、容量、资源回落、升级回退 | 拓扑、命令、值班手册、24 小时 Soak、受控切换 |

S04、M01、M02、M04、M05 首批媒体证据已覆盖 v1 UDP 直连的双向 Opus、单向 VP8、PLI 到达发布者、显式订阅、停流及摄像头释放重领。整项判定继续执行表中各自的完整断言。 [真实 SDK 双轮差分](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r1-v1-vp8/REPORT.md)

固定 SDK 对加固 Go 和 Rust 的 v1 TURN/UDP、TURN/TCP、TURN/TLS 对照均验证了双方实际选中的中继传输、Pion 分配、Opus 播放、VP8 呈现、同 SID 恢复与真实撤权。继续补齐 S04 的产品拓扑、受限网和超时矩阵。 [R1 中继证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-v1-turn/REPORT.md)

## S01–S02 信令输入和断言

以固定提交的 `pkg/service/rtcservice.go:102`、`:143` 和协议模块的 `protobufs/livekit_rtc.proto:26`、`:73`、`:694` 为锚点。`字段#编号` 表示 protobuf wire tag。浏览器使用产品锁定的 `livekit-client@2.26.3`。相同的请求由上游原版、受保护 Go 和 Rust 分别执行。表中给出了待执行的判定，验收结果继续按用例追加。

| 路径或帧 | 字段与输入 | 对比证据 |
|---|---|---|
| GET `/rtc` / `/rtc/v1` | WebSocket 升级。前者可用 `reconnect`、`sid`、`reconnect_reason`、`auto_subscribe`、`adaptive_stream`、`disable_ice_lite`、`candidate_protocol` 和 `last_pong_timestamp`。后者要求 URL 中的 `join_request`。 | 同凭证和同房间核对 101 与首帧类型，另测普通 GET、无权限、过期、错误归属和新授权。两条路径分别测首次、恢复与完整重连。 |
| GET `/rtc/validate` / `/rtc/v1/validate` | 合法请求返回 200 和 `success`。受保护候选先核对当前席位及节点，空凭证 401、权威拒绝 403、权威不可用 503。 | 使用相同合法和拒绝夹具验证升级接口和预检的相同准入结果。对已恢复合法授权复验。 |
| `WrappedJoinRequest` / `JoinRequest` | 外层 `compression#1`（NONE=0/GZIP=1）、`join_request#2`。内层 `client_info#1`、`connection_settings#2`、`metadata#3`、`participant_attributes#4`、`add_track_requests#5`、`publisher_offer#6`、`reconnect#7`、`reconnect_reason#8`、`participant_sid#9`、`sync_state#10`、`last_pong_timestamp#11`。 | 正常未压缩与 GZIP、空、无效 base64、无效 protobuf、截断与超限分别比对。拒绝的请求不创建房间席位或媒体传输。 |
| `SignalResponse.join#1` | `room#1`、`participant#2`、`other_participants#3`、`ice_servers#5`、`subscriber_primary#6`、`alternative_url#7`、`client_configuration#8`、`ping_timeout#10`、`ping_interval#11`、`server_info#12`、`enabled_publish_codecs#14`、`fast_publish#15`。 | 首次入会按房间、参与者和授权归一化，另外核验实际协商方向、ICE 选中路径和可发布编解码。随机 SID 可以归一化，已有参与者和轨道关系须保持。 |
| SDP / ICE | 客户端 `offer#1`、`answer#2`、`trickle#3`，服务器 `answer#2`、`offer#3`、`trickle#4`。SDP 为 `type#1`、`sdp#2`、`id#3`、`mid_to_track_id#4`。ICE 为 `candidateInit#1`、`target#2`、`final#3`。 | 记录 offer/answer 关联、publisher/subscriber 目标、乱序 candidate、候选终结、重新协商以及 ICE restart。比较客户端的连接结果、轨道绑定和实际解码，独立候选和参与者事件允许交错。 |
| 轨道和订阅 | 客户端 `add_track#4`、`mute#5`、`subscription#6`、`track_setting#7`、`subscription_permission#11`。服务器 `track_published#6`、`mute#9`、`track_unpublished#17`、`subscription_response#21`、`request_response#22`、`track_subscribed#23`。 | 用 `AddTrackRequest.cid#1`、`type#3`、`source#8`、`layers#9`、`simulcast_codecs#10` 对应 `TrackPublishedResponse.cid#1` 和真实 Track SID。覆盖成功、来源拒绝、重复、取消发布、订阅撤销和额度超限（`LIMIT_EXCEEDED=3`）。 |
| `SignalResponse.reconnect#19` / `SignalRequest.sync_state#12` | 恢复返回 `ice_servers#1`、`client_configuration#2`、`server_info#3`、`last_message_seq#4`。同步使用 `answer#1`、`subscription#2`、`publish_tracks#3`、`data_channels#4`、`offer#5`、`track_sids_disabled#6`。 | 恢复用同一有效参与 SID 和原归属，先观察恢复首帧再比较有效订阅。完整重连重新执行 Join，并验证席位替换、晚到旧信令、已撤权凭证和原发布清理。 |
| 结束、心跳与权限变化 | 双向 `leave#8` 的 `reason#2`、`action#3`（DISCONNECT=0、RESUME=1、RECONNECT=2）。客户端 `ping#14`、`ping_req#16`，服务器 `pong#18`、`pong_resp#20`、`refresh_token#16`、`subscription_permission_update#15`。 | 核对固定 SDK 真正执行的操作、连接和发流结果。验证刷新凭证在权威撤销后的新准入拒绝及存量停流。凭证和私网 ICE 内容不进入结果。 |

原版的两种验证/升级路径已按 [实际结果](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-stock-signal-reference/REPORT.md) 建立参考。保留以下可观察差异用于与候选对照。

- 旧版 `/rtc/validate` 启用严格属性解析，`/rtc` 升级路径允许无效属性编码并继续使用签发属性。普通 GET 到实际升级路径为 404。签发房间优先，验证和拒绝的请求未加入或创建房间。
- `v1` 的 NONE/GZIP 首次连接先收到 Join，再处理两类 Ping。结构化 `pong_resp` 回显 `Ping.timestamp#1` 为 `Pong.last_ping_timestamp#1`，并附带服务器 `timestamp#2`。
- 官方 SDK 的实际软恢复先观察服务端 `reconnect#19`，再发送客户端 `sync_state#12`，原参与 SID 和音频统计 ID 保持。旧参与者实际被移除的恢复先出现 `leave#8`，随后新连接以 `join#1` 开始，参与 SID 和接收音频统计 ID 被替换。

[原版与受保护 Go 对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-protected-signal-reference/REPORT.md) 在固定 Chromium SDK 的 `/rtc` 和 `/rtc/v1` 路径各复验一次。两种路径的受保护节点均通过双席预检，备用节点的预检和升级均返回 `403`，缺凭证均返回 `401`。软恢复保持 `reconnect#19` → `sync_state#12`、发布席 SID 和接收音频统计 ID。原版移除参与者、受保护节点进程重启后，旧 SID 的 `leave#8` 均为 `STATE_MISMATCH / RECONNECT`，新连接以 `join#1` 开始并恢复实际音频解码。受保护场景两席均生成新 SID，权威房间绑定保持同一节点和代次。

机器可读 Proto 描述目录 包含输入输出字段号、类型、oneof、presence、枚举值及 14 条 RoomService Twirp 路径，用于固定各条差分输入。目录中的声明由各条支持范围和运行结果共同判定。

[Rust 预检实测](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r1-preflight/REPORT.md) 记录两种路径的权威席位检查和 SDK 拒绝，保留 Go JWT 时钟余量与 Rust 严格有效期的四组差异。WSS 的 Join 和恢复继续按上述帧清单验收。

[真实 v1 WSS 入会对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r1-v1-join/REPORT.md) 已在固定 Chromium SDK 上验证 Go/Rust 双席、`JoinResponse` 先于 `Answer`、ICE/DTLS/SRTP 协商、名册与缺失 SID 的完整重连动作。legacy 入会、同 SID 软恢复、媒体订阅同步和转发仍待逐项验证。

v1 同 SID 软恢复独立核对信令与实际 Opus。两席双向解码后终止单侧 WSS，观察官方 SDK 重连的 `ReconnectResponse` 与 `SyncState` 偏序，远端入站音轨统计 ID 保持且可解码样本继续增长。候选需保持同一权威房间、节点、参与者与席位代次。新 WSS 重走准入，信令失联期间的 RTP 仍受活动节点租约约束。旧 SID 或撤权拒绝仍按原矩阵。 2026-12-22 差分基线

[信令刷新实测](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-signal-refresh/REPORT.md) 进一步等初始凭证过期，再通过官方 SDK 的真实 `RefreshToken` 处理和 v1 软恢复取得原 SID 及持续解码。使用仍在签发期限内的实际刷新凭证重放旧 SID，真实撤权后 WSS 返回 403。

[v1 双向 Opus 对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r1-v1-opus/REPORT.md) 已验证双席麦克风发布、显式订阅和取消、重新订阅后恢复解码以及源撤权后的入站 RTP 停止。单连接订阅用 `MediaSectionsRequirement` 触发客户端 offer，Answer 带有 `mid_to_track_id`。M01 全媒体以及 M02 的 RTCP 和重传仍依原矩阵执行。

## S03 RoomService 方法及权限

固定协议 `protobufs/livekit_room.proto:30` 定义 14 个方法。参考上游的 Twirp `POST /twirp/livekit.RoomService/<方法>`，服务位置见 `pkg/service/server.go:118`，权限位置见 `pkg/service/roomservice.go`。受保护 Go 的公开信令监听只接受根路径及四个信令路径，所有管理请求都须在单独的管理边界验证。下表区分业务需要的管理行为与上游有定义的可选行为，供下一阶段冻结支持清单。

| 方法 | 请求定位 | 原版权限与差分断言 |
|---|---|---|
| CreateRoom / DeleteRoom | `CreateRoomRequest.name`、房间配置 / `DeleteRoomRequest.room#1` | `EnsureCreatePermission`，分别观察创建、同名、删除、删除重复和参与者退出。 |
| ListRooms | `ListRoomsRequest.names#1` | `EnsureListPermission`，全量与按名称筛选、空结果、普通参与凭证拒绝。 |
| ListParticipants / GetParticipant | `room#1`，单人读取还接收 `identity#2` | `EnsureAdminPermission` 绑定房间，测试当前参与者、缺失身份、错房权限和跨房夹具。 |
| RemoveParticipant | `room#1`、`identity#2`、`revoke_token_ts#3` | 管理房间授权后分别观察原凭证、刷新凭证、显式撤销截止和重复移除的效果。加固 Go/Rust 的存量媒体续租及停流按 O02 额外验证。 |
| MutePublishedTrack | `room#1`、`identity#2`、`track_sid#3`、`muted#4` | 房间管理授权，核对告知发布者、接收端停流、取消静音、缺席和权限不足。原版默认管理解除静音为 `failed_precondition`，发布者主动解除静音恢复 RTP。 |
| UpdateParticipant | `room#1`、`identity#2`、`metadata#3`、`permission#4`、`name#5`、`attributes#6` | 房间管理授权，核对权限变更前后的实际发布、订阅和参与者字段。使用合法、超限及错房输入。 |
| UpdateSubscriptions | `room#1`、`identity#2`、`track_sids#3`、`subscribe#4`、`participant_tracks#5` | 房间管理授权，验证名单、撤销、已经取消或不存在的轨道与 RTP 收敛。 |
| UpdateRoomMetadata | `room#1`、`metadata#2` | 房间管理授权，比较 `Room` 返回与房间更新事件，验证空、超限和错房。 |
| SendData / PerformRpc | `SendDataRequest` 的收件身份、topic 和 nonce，或 RPC 的目标、method、payload 与时限 | 上游要求房间管理授权。原版已向指定参与者投递可靠数据，并用浏览器 SDK 完成 RPC 往返。无目标身份为 `invalid_argument`，目标无路由为 `unavailable`，未注册方法为 `invalid_argument` / SDK 错误 `1400`。同频产品当前禁止用户数据发布，公开路径用拒绝夹具验证。 |
| ForwardParticipant / MoveParticipant | `room#1`、`identity#2`、`destination_room#3` | `EnsureDestRoomPermission`。原版对缺跨房授权、同源目标和合法跨房分别返回 `unauthenticated`、`invalid_argument` 和 `unknown`（`not implemented`）。同频当前跨房媒体由呼叫归属和代次控制，范围冻结前单列这两项。 |

双方的成功结果和拒绝结果分别记录真实 RPC 状态码、结构化错误、最终房间与媒体状态。保留网络断开后同一操作的重复执行结果。公开信令口的管理拒绝测试与私有管理面的能力验证分别取证。

[原版 Go RoomService 参考行为](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-roomservice-baseline/REPORT.md) 已记录参会凭证对 14 项管理方法的拒绝、跨房管理边界、房间生命周期、实际 Opus 的订阅及撤销、管理静音和移除、定向数据及浏览器 RPC。后续补齐并发和可恢复错误，再执行加固 Go / Rust 差分。

[Rust RoomService 首批只读实测](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-private-roomservice/REPORT.md) 记录官方 Protobuf 和 JSON Twirp 客户端经环回监听访问 `ListRooms`、`ListParticipants`、`GetParticipant`，覆盖真实 Active 参与者、已发布轨、命名过滤、错房管理与参会凭证拒绝、撤权后的移除及信令口 404。写入操作与权限的行为边界见 [房间管理设计](design.md#s03-私有-roomservice)。
