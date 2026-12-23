# Tasks

## 1. 上游范围、对照与候选底座

- [ ] 1.1 复核 Go 上游、SDK、协议及相关许可证和 SBOM，冻结允许的代码复用。锁定原版和通过 rtc-calling 安全门槛的两份 Go 对照。
  - [x] 1.1.1 提取本机固定原版和受保护 Go 二进制组件图，核对替代模块、校验和、许可文件及已安装 JS SDK 的依赖闭包。见 [组件清单](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-reference-components/REPORT.md)。
- [ ] 1.2 扩展对齐矩阵为精确端点、公开 RPC、protobuf 字段、状态和异常清单，记录可接受事件偏序与输入/结果，形成可执行失败基线。
  - [x] 1.2.1 对固定原版 Go 建立 S01–S02 的可执行准入、首帧和官方 SDK 恢复参考，导出实际 protobuf 字段和 RoomService 路径目录，保留原版偏序。见 [信令参考](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-stock-signal-reference/REPORT.md)。
  - [x] 1.2.2 用固定 SDK 对照原版与受保护 Go 的 `/rtc`、`/rtc/v1` 初连、软恢复及完整重连。在受保护节点使用真实权威的两席授权并重启节点，核对准入结果、信令偏序、双席重入和接收端解码。见 [对照证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-protected-signal-reference/REPORT.md)。
- [x] 1.3 用独立原生 Rust/真实 Chromium 和 TURN 夹具并排验证 str0m 与 webrtc-rs/rtc 的 ICE/DTLS/SRTP、协商、发布订阅、反馈与重连，冻结选型和编译、许可及运行环境。见 [R0 选型证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r0-rtc-selection/REPORT.md)。
  - [x] 1.3.1 在 Windows 1.93 原生工具链编译固定的两候选并执行完整原生库测试，保留 C 编译器和 SCTP 随机源失败样本。见 [原生预检](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-native-fixture-preflight/REPORT.md)。
  - [x] 1.3.2 用同一 Chromium 夹具在真实 IPv4 UDP 直连与 Pion TURN/UDP 比较两候选单连接 RTP 回送，核验 DTLS/SRTP、Opus/VP8 解码、ICE 重启选路和重启后新增解码。见 [四轮互通](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-r0-chromium-loopback/REPORT.md)。
  - [x] 1.3.3 用两个独立 Chromium 会话通过两候选实际转发 Opus/VP8，覆盖 UDP 直连与 TURN/UDP、TURN/TCP、订阅端 ICE 重启、发布端持续发包及停止后排空，保留失败轮。见 [双端原生夹具](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-r0-two-chromium-peers/REPORT.md)。
  - [x] 1.3.4 在生产候选底座的 Windows 双端夹具验证 VP8 单包 NACK/RTX、启动关键帧丢失的端到端 PLI、真实解码恢复和音频继续，保留 `rtc` 未配 RTX 与未交付 PLI 的失败基线。见 [视频反馈](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-r0-video-feedback/REPORT.md)。
  - [x] 1.3.5 在 Windows 双端夹具记录 H.264 六组 SDP 档位和封包模式、受限基线/Main/High 的实际 SPS 与解码、受限基线 RTX/PLI 恢复，以及 High 非对称 level 的候选差异。见 [H.264 证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-r0-h264/REPORT.md)。
  - [x] 1.3.6 在 Windows 双端夹具核对实际 TWCC 传输序号、上下行反馈、丢包与重启后反馈进度，覆盖 UDP 直连、TURN/UDP、TURN/TCP，保留默认配置差异与 BWE 订阅退出。见 [TWCC 证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-r0-twcc/REPORT.md)。
  - [x] 1.3.7 用独立 Pion 订阅端发出真实 SRTCP FIR，核对两候选转发至 Chromium、编码新关键帧及实际解码，验证错误目标和旧订阅 FIR 围栏。见 [FIR 证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-r0-fir/REPORT.md)。
  - [x] 1.3.8 在固定 Chromium 和真实 Pion TURN/TLS 上验证两候选的默认信任链拒绝，核对四个端点无候选对、无 RTP、中继零分配及 Windows 根存储未变。可信链正例继续按 1.3 整体验证。见 [TURN/TLS 负例](../../../docs/engineering/evidence/rtc-rust-sfu/20261220-r0-turn-tls/REPORT.md)。
  - [x] 1.3.9 对两个候选在 UDP 和真实 TURN/UDP 执行订阅侧双向弱网和恢复对照，记录逐窗口的真实非掩蔽音频、视频解码与呈现、连接代次及排空证据，保留未达到呈现门槛的失败轮。见 [弱网对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r0-weak-network/REPORT.md)。
  - [x] 1.3.10 对两个候选执行 Chromium 临时配置目录的真实可信 TURN/TLS，交换执行顺序，并验证清理后的证书拒绝、零分配和 Windows 根存储范围。见 [TLS 双轮正反例](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r0-turn-tls-profile/REPORT.md)。
- [ ] 1.4 冻结音视频负载、网络轨迹、A→B / B→A 配对、预热与稳态、成对 95% 区间算法、各种失败分母、QoE 最小分辨率/帧率、音频间断和统计非劣边界。

## 2. Rust 信令、会话与媒体

- [ ] 2.1 实现独立媒体进程、固定协议、WSS 鉴权/校验、RoomService、会话建立、订阅同步与断线恢复。用官方客户端跑 S01–S03 的差分规则。
  - [x] 2.1.1 接入独立 Rust 进程的 S01 预检，锁定生成 Protobuf，以真实 Identity、Collaboration 和受保护 Go 双节点验证席位、代次、注销、失联和 SDK 拒绝路径，记录 JWT 时钟边界差异。见 [预检差分](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r1-preflight/REPORT.md)。
  - [x] 2.1.2 接入 v1 初次 WSS 入会与真实媒体传输建立。用官方 SDK 对照双席 Join/Answer、ICE/DTLS/SRTP 协商、在房状态和缺失 SID 回退，验证真实登出、权威链路切断和存量信令会话关闭。见 [v1 首次入会](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r1-v1-join/REPORT.md)。
  - [x] 2.1.3 同节点同 SID 软恢复。双端真实音频在单侧 WSS 中断后继续，官方 SDK 先处理 `ReconnectResponse` 再发送 `SyncState`。复验 VP8 和真实撤权。见 [软恢复差分](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-v1-soft-resume/REPORT.md)。
  - [x] 2.1.4 私有 RoomService 的三个首批只读方法以官方 Protobuf 和 JSON Twirp 客户端复验实际房间、活跃参与者、轨道、越权和撤权后移除。见 [RoomService 实测](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-private-roomservice/REPORT.md)。
  - [x] 2.1.5 用实际续签帧验证首张准入凭证过期后的 SDK 恢复、期限和权限边界，以及撤权后对仍在有效期内的刷新凭证和旧 SID 的拒绝。见 [信令续签实测](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-signal-refresh/REPORT.md)。
- [ ] 2.2 实现并测 ICE/DTLS/SRTP、SDP、所选音视频 codec、TCP/TLS 回退与 TURN，交付 S04 的真实媒体和网络证据。
  - [x] 2.2.1 两端固定官方 SDK 强制实际 TURN/UDP、TURN/TCP 与 TURN/TLS，验证所选中继、双向 Opus、VP8、同 SID 恢复、真实注销及权威链路失联。见 [中继对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-v1-turn/REPORT.md)。
- [ ] 2.3 实现 RTP/RTCP 分发、序列与时间戳映射、RTX/NACK、反馈、缓存和代次规则，跑包级回放和 Electron 解码，完成 M01–M02。
  - [x] 2.3.1 完成 v1 双向 Opus 麦克风发布、订阅、独立 RTP 发送和许可围栏，用固定 SDK 对照真实解码、取消订阅、重新订阅与源撤权。见 [双向 Opus 证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r1-v1-opus/REPORT.md)。
  - [x] 2.3.2 用固定 SDK 对照 v1 单向 VP8 摄像头、手动订阅与停流、重订阅、取消发布后重新领取席位额度、真实 PLI 到达上行端以及源撤权，保留同房双向 Opus 并复跑两轮。见 [VP8 证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261221-r1-v1-vp8/REPORT.md)。
  - [x] 2.3.3 v1 VP8 实际共享画面、房间内第二路拒绝、释放后重新发布及实际注销停流。独立复验原摄像头路径。见 [共享对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-screen-share/REPORT.md)。
  - [x] 2.3.4 固定 SDK 对照七组 v1 H.264 SDP 档位和封包模式的实际解码、呈现、重订阅、PLI 与撤权。含 VP8 摄像头、VP8 共享和双向 Opus 回归。见 [H.264 对照](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-h264/REPORT.md)。
  - [x] 2.3.5 实际下行掉包后的 NACK、协商 RTX 和画面继续呈现。用 VP8、H.264 受限基线及 High 对照，实际注销后验证原主流和 RTX 停止。见 [掉包及撤权](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-v1-rtx/REPORT.md)。
  - [x] 2.3.6 用真实上行 SRTP 单包丢失对照 VP8、H.264 受限基线及 High。核对发布端收到 NACK、在线上返送 RTX 及远端继续呈现，同轮复验下行和撤权。见 [上下行验证](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-v1-rtx/REPORT.md#上下行复验)。
  - [x] 2.3.7 通过真实 TURN 封装中的 SR/RR 验证固定 SDK 在两种子弱网下的 Sender/Receiver Reports 与播放。联合 TWCC 后的弱网失败仍保留。见 [Reports 验证](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-v1-turn/REPORT.md#弱网和-rtcp-reports)。
  - [x] 2.3.8 视频 RTX 解封装后的有限重排、实际 PLI 和重复缺包后的关键帧恢复、主动序号缺口衔接。验证回绕、到期和晚到，并通过两种子弱网、VP8/H.264 RTX 与撤权回归。见 [视频恢复复采](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-video-feedback-recovery/REPORT.md)。
- [ ] 2.4 实现调度与带宽分配、抖动适应、音频优先、关键帧及分层/屏幕共享，按相同质量跑 M03 和 M04。
  - [x] 2.4.1 真实 TURN/UDP 弱网双席两种子，测持续非掩蔽音频、真实视频呈现及 600 ms 突发后同轨恢复。保留原失败及联合 TWCC 的卡顿证据，完整拥塞和媒体适配继续按 2.4。见 [双种子弱网](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-v1-turn/REPORT.md#弱网和-rtcp-reports)。
  - [x] 2.4.2 视频 TWCC 双向协商，核对实际编号和反馈及双种子原轨突发恢复。音频优先、拥塞目标和分层继续按 2.4。见 [视频反馈复采](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-video-feedback-recovery/REPORT.md)。
  - [x] 2.4.3 以实际 TWCC/GCC 驱动有界下行视频和 RTX 队列，验证预算不足时音频先行。修复复合 RTCP 的逐目标交付及交错 NACK 的计时，复跑两种子各两轮的原轨恢复和撤权。见 [发送节拍与突发恢复](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-video-pacing/REPORT.md)。
  - [x] 2.4.4 官方 SDK 双席 VP8 显式 LOW/HIGH 切层实际呈现并保持原下行 SSRC。保留 RID 协商和选层的失败基线，复跑两轮并验证 VP8/H.264 单层 RTX 及撤权。见 [分层转发证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261222-r1-simulcast/REPORT.md)。
  - [x] 2.4.5 Rust 官方 SDK 三端 VP8 中定向改变一个接收端的 TURN 下行，使用真实 TWCC 回执闭环验证有界探测、原 SSRC 降层和回切、健康端及音频持续。两种子连续六帧断言通过，冻结量及旧失败保留。见 [真实关键帧探测](../../../docs/engineering/evidence/rtc-rust-sfu/20261223-r1-adaptive/REPORT.md#真实关键帧探测)。
  - [x] 2.4.6 Rust 官方 SDK 同时发布并呈现 360p 摄像头、720p 屏幕内容及 Opus，在直连和固定弱网两种子验证独立 SSRC、实际呈现帧、共享条纹对比与撤权。Go 配对 2/3，低带宽共享优先和完整 M03/M04 继续保留。见 [同屏证据](../../../docs/engineering/evidence/rtc-rust-sfu/20261223-r1-share-coexist/REPORT.md)。
- [ ] 2.5 完成所有声明的公开信令、API 与轨道、data 权限、回调、状态和资源负向场景，覆盖每个冻结差分矩阵条目。
  - [x] 2.5.1 Rust 节点通过既有签名接口发送真实入媒及离场事件，三端确认入媒 204，真实接听的第三席在 Collaboration 为 joined/connected，复验注销及权威断链。丢回调、代次及重放矩阵继续按 2.5。见 [三端实测](../../../docs/engineering/evidence/rtc-rust-sfu/20261223-r1-adaptive/REPORT.md#实际容量变化观测)。

## 3. 路由、运行安全和运维

- [ ] 3.1 完成节点选择、房间归属代次、过载、排空、旧归属拒绝、可见回收及重启恢复，验证 O01。
- [ ] 3.2 实现完整同频授权与失联失败关闭，验证 O02 和 rtc-calling P0 的全部验收场景。
- [ ] 3.3 提供安全配置、真实拓扑、日志、告警、镜像、SBOM、容量及运维手册，验证 O03。

## 4. 等质量比较与替换验收

- [ ] 4.1 完成 R1 全矩阵与产品回归，确认 Go/Rust 在同数据、硬件和 SDK 下的真实 QoE、有效 RTP 与安全等价后，开始 R2 成对 A/B。逐项验收 CPU -20%、稳态内存 -15% 且峰值不升、可持续并发 +20%、弱网中断和节点退出恢复 P95 各 -20%，留完整分母与 95% 区间。
- [ ] 4.2 原样执行 R2 两个引擎各 24 小时 Soak、至少两轮真实故障。执行 R3 隔离环境的房间级切换、摘流和回退，留下存量、新呼叫和权威业务语义证据。
- [ ] 4.3 由未参与实现的独立执行者依据冻结规格和真实依赖复验 R2/R3，报告替换结论；仅在验证完成并获得具体部署授权后切换。
