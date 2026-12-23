# Tasks

## 1. 上游基准与媒体安全

- [x] 1.1 在忽略的研究目录固定上游 LiveKit v1.14.1，核验提交、工作树、go.mod 协议版本、关键入口和许可证。
- [x] 1.2 复验原版 SFU 上游测试及已观察到的 FEC 失败。在隔离的目标 Linux 环境用同提交实测并给出基准取舍和可复现证据。
- [ ] 1.3 冻结 P0 环境。锁定基准镜像/SDK/digest、TLS/TURN 证书与 UDP/TCP 路径，准备真实打包 Electron、两个媒体节点和独立网络夹具。
  - [x] 1.3.1 通过隔离的真实 PostgreSQL/Redis 验证 Identity 的 Collaboration 专用批量会话核对接口，覆盖活跃、注销、过期、绑定错误和不允许的调用方。
  - [x] 1.3.2 在真实 Collaboration PostgreSQL 与真实网络 Identity 上验证媒体节点批量租约判断，覆盖节点归属、房间/席位代次、忙线槽、房间成员/直聊关系变化和 Identity 依赖失效。测试先用隔离事务放置符合契约的 P0 席位，完整用户操作由 P1 实现并复验。
- [ ] 1.4 建立 P0 的负向测试和实际媒体观测。对照原版与准入/节点内授权候选，覆盖初连、两类重连、旧凭证、绕过入口、撤出及依赖分区，在 SFU 端核验 3 秒上限。
  - [x] 1.4.1 在隔离 Go LiveKit overlay 下通过完整在线租约链验证已连接双向 RTP 在真实注销及切断节点到权威接口的 TCP 路径时停止。
  - [x] 1.4.2 实现和验证 Collaboration 的权威短期签发，覆盖账号、同账号不同设备、旧席位、注销、节点配置、作用域及失败，不允许用固定成功响应。
  - [x] 1.4.3 在固定 LiveKit overlay 验证真实签发与服务器刷新凭证的首次连接、恢复、完整重连及 validate；权威撤权和失联后一律拒绝。
  - [x] 1.4.4 启动两个独立的受保护 Go 候选进程，使用真实签发与房间权威验证归属错误、旧代次、换代后旧节点停流、新节点接通和信令面防绕过。
- [ ] 1.5 确认首音、首帧、UDP 和 TURN/TLS 真实互通。冻结通过验证的撤权机制、节点拓扑、协议与端口、完整测试预算和环境身份。
  - [x] 1.5.1 在打包的 Windows 隔离 Electron 夹具两轮验证 UDP 双端解码和按进程区分的实际 Windows 渲染会话播放，静音后信号消失。产品包、真实设备、受信任的 Windows TURN/TLS 仍按本任务整体验证。
  - [x] 1.5.2 在 Windows 产品包和受保护 Go 上验证默认信任链下的实际 TURN/TLS 双端音视频，以及同证书撤去根信任后的拒绝、通话终态和用户根清理。见 [证书和中继取证](../../../docs/engineering/evidence/rtc-calling/20261220-windows-turn-tls/REPORT.md)。独立受限网络及质量采样按 1.5 整体验证。

## 2. 呼叫、授权和持久化

- [ ] 2.1 冻结状态机与结果表、可见范围、超时、群主持规则、忙线与抢接、并发锁顺序、命令/API 字段、更新与恢复。同步受影响生产架构和桌面 UI 合同。
- [ ] 2.2 在真实 PostgreSQL 建立规则的失败基线，覆盖抢接、退出、命令重放/冲突、旧成员 epoch、容量、授权并发和恢复。
- [ ] 2.3 新增 Collaboration 迁移、索引、runtime grant、领域操作和事务。完成建表与备份恢复的隔离演练，核验旧业务回归和代表性 DML EXPLAIN。
  - [x] 2.3.1 在独立 PostgreSQL 数据目录和端口恢复真实群通话夹具的 Identity 与 Collaboration 备份，核对行摘要、runtime 权限，并用恢复后的服务登录和读取已结束通话。见 [隔离恢复演练](../../../docs/engineering/evidence/rtc-calling/20261220-native-backup-restore/REPORT.md)。
- [ ] 2.4 完成真实 HTTP 创建/查询/历史、接听/拒接/取消/离开/结束/邀请/群管理、媒体令牌和有界超时处理。接入实际 Identity 验证和音视频席位/发布限额。
  - [x] 2.4.1 实现并实测首批单聊和群聊创建、接听、拒绝、取消、离开、结束和按呼叫读取，覆盖实际会话抢接、权威超时、账号槽、幂等与媒体凭证边界。见 [首批呼叫命令自测](../../../docs/engineering/evidence/rtc-calling/20261219-call-commands/REPORT.md)。
  - [x] 2.4.2 实现并实测活动呼叫分页快照与房间通话历史，覆盖会话绑定的游标、多设备席位、过期、退出、权限撤销和成员 epoch。见 [活动快照与历史自测](../../../docs/engineering/evidence/rtc-calling/20261219-call-reads/REPORT.md)。
- [ ] 2.5 完成准入、存量媒体撤权、TURN、服务端回调验证与回放、状态对账、会话恢复与安全生命周期；执行 P0 负向原样回归。
  - 修复 JWT 秒精度下已无可签发时间时的状态分类，沿用客户端 401 有界刷新，合法权限拒绝仍为 403。签发边界单测通过，真实 HTTP 回归已补入。见 [签发边界证据](../../../docs/engineering/evidence/rtc-calling/20261222-media-access-expiry/REPORT.md)。
  - 真实 HTTP 复验已确认完整精度到期前 844 ms 返回 401，真实 Identity 刷新后原设备和席位恢复签发，错误设备仍返回 403。见 复跑日志。
  - [x] 2.5.1 建立固定 LiveKit 实际回调失败基线，实现并实测节点验签、接通、回放、SID 围栏及已观察断连的重连期限。见 [媒体回调自测](../../../docs/engineering/evidence/rtc-calling/20261219-media-callbacks/REPORT.md)。漏投对账继续按 2.5 整体验证。
  - [x] 2.5.2 在真实 Go 候选丢弃接通、退出回调，建立失败基线并验证独立私网快照和 Collaboration 有界对账，复验旧节点、旧房间和新 SID 状态边界。见 [主动对账自测](../../../docs/engineering/evidence/rtc-calling/20261219-media-reconcile/REPORT.md)。
  - [x] 2.5.3 实现现归属故障确认、备用观测及 Collaboration 同事务换代，用实际媒体节点进程退出验证新节点授权和旧归属围栏。见 [自动接管证据](../../../docs/engineering/evidence/rtc-calling/20261221-media-node-automatic-takeover/REPORT.md)。
  - [x] 2.5.4 将媒体归属变化接入绑定设备的呼叫更新与重新授权，在打包 Windows 下核对用户本地媒体状态、双向恢复和原预算。见 [Windows 自动恢复证据](../../../docs/engineering/evidence/rtc-calling/20261221-windows-media-failover/REPORT.md)。
- [ ] 2.6 完成 Outbox、Realtime 授权设备投递、版本合并、活动快照和独立校准。通话历史和摘要使用权威状态及唯一源键，验证回调、NATS/WS 漏投和重试。
  - [x] 2.6.1 呼叫业务状态与 `call.changed` 同事务提交，真实 Outbox Worker 发布到 JetStream，以事务冲突、席位到期、媒体来源和实际发布失败/重投复验。见 [呼叫事件自测](../../../docs/engineering/evidence/rtc-calling/20261219-call-outbox/REPORT.md)。
  - [x] 2.6.2 验证 RTC 专用 Realtime 调用身份与当前授权投影，通过实际 Router、双 Gateway、Redis/JetStream 与 WS v5 实测设备绑定、撤权后积压事件和漏投快照恢复。见 [按设备投递自测](../../../docs/engineering/evidence/rtc-calling/20261219-rtc-delivery/REPORT.md)。
  - [x] 2.6.3 接入桌面会话的 RTC 版本合并、活动快照校准、来电提示及真实拒绝。验证迟到或漏投、过期和会话清理。见 [打包 Windows 来电自测](../../../docs/engineering/evidence/rtc-calling/20261219-desktop-call-state/REPORT.md)。
  - [x] 2.6.4 在真实 PostgreSQL 对命令结束、邀请超时和最后席位退出建立摘要待送失败基线，实现唯一源与终止原子提交，覆盖事务回滚、重放和并发。见 [摘要源证据](../../../docs/engineering/evidence/rtc-calling/20261221-terminal-call-summary/REPORT.md)。
  - [x] 2.6.5 经真实 Redis、JetStream、持久化 Worker 和打包 Windows 验证摘要跨重启恢复，逐项核对历史、同步、授权、禁止伪造及重复投递。见 [摘要投递与恢复证据](../../../docs/engineering/evidence/rtc-calling/20261221-terminal-summary-delivery/REPORT.md)。

## 3. Windows 桌面体验

- [x] 3.1 冻结 desktop Surface、权限、CSP、IPC 媒体 allowlist、交互及视觉检查表，保留 shadcn、Main 和 renderer 边界。
  - 2026-12-22 冻结通话区域、收起与展开、来电和焦点、画面与操作的布局及窄窗行为。以 [设计](design.md#windows-通话界面设计冻结2026-12-22) 与 [验收矩阵](../../../docs/engineering/rtc-acceptance-plan.md#3-关键测试矩阵) 核对重构前后。
- [ ] 3.2 在真实登录设备完成单聊与群聊呼叫、邀请、接听、忙线、未接、拒接、主持管理、通话记录与多端同步，连接真实 SDK。
  - [x] 3.2.1 Windows 直聊音频接入固定的 LiveKit SDK，验证实际发起、接听和播放，覆盖麦克风授权边界、主动离开与资源清理。见 [Windows 双端音频自测](../../../docs/engineering/evidence/rtc-calling/20261220-desktop-rtc-audio/REPORT.md)。
  - [x] 3.2.2 完成群通话选择成员、追加邀请、主持移除、重新入会和当前席位视图。通过真实 HTTP、桌面包和媒体节点验证。见 [群通话事务与三端 Windows 媒体自测](../../../docs/engineering/evidence/rtc-calling/20261220-group-rtc/REPORT.md)。
- [ ] 3.3 完成设备选择/切换、屏幕选择、真实远端播放/渲染、静音与摄像头控制、设备拒绝、中断/重连、焦点和退出清理。
  - [x] 3.3.1 完成受保护 Go 候选的摄像头与共享额度，在 16 个真实授权媒体席位上验证 8 路摄像头、1 路共享、超限、待发布超时和取消发布后的额度重获。见 [Go 候选发布额度自测](../../../docs/engineering/evidence/rtc-calling/20261220-publish-quota/REPORT.md)。
  - [x] 3.3.2 Windows 直聊视频，通过真实权限与 SDK 启闭摄像头，在两个打包客户端验证远端解码、取消发布、重新发布及退出清理。见 [Windows 视频自测](../../../docs/engineering/evidence/rtc-calling/20261220-desktop-rtc-video/REPORT.md)。
  - [x] 3.3.3 Windows 视频通话接入实际共享来源选择、主 frame 单次许可和共享轨发布。在隔离包内验证选定窗口的远端画面、停止和资源清理。见 [Windows 共享自测](../../../docs/engineering/evidence/rtc-calling/20261220-desktop-rtc-share/REPORT.md)。
- [ ] 3.4 打包 Windows 运行双端、真实设备与自动化端到端，逐项复查窄窗口、键盘、触控、对比度、reduced motion、权限故障与关窗。
  - [x] 3.4.1 实现并复核通话界面重构。用重构前后的真实目录包取证，覆盖来电、展开／收起、键盘、媒体持续、各支持视口及真实错误反馈。
    - 最终目录包通过双端语音、视频及共享、三端群通话、设备、媒体节点实际退出接管和真实 TURN/TLS 拒绝。收起后保持同一权威呼叫、房间代次及连接，音频继续播放。保留 [前后截图和运行日志](../../../docs/engineering/evidence/rtc-calling/20261222-desktop-call-redesign/REPORT.md)。

## 4. 性能、运维和独立验收

- [ ] 4.1 选择性与热点数据完成接口预算、时延、吞吐、资源、池、索引、SQL/锁与内存证据，禁止用 mock 作为核心链路成功证明。
  - 对 31 处 RTC 专用写入逐条关联真实 SQL 证据。补测签名回调、群席位、断连和回执清理后，31 处均有执行时长与计划；本轮真实清理 2,048 条过期回执。稀有分支高样本及剩余共享路径按原预算继续。见 [写语句覆盖核对](../../../docs/engineering/evidence/rtc-calling/20261221-rtc-dml-coverage/REPORT.md)。
  - [x] 4.1.1 以真实控制负载采集新增放置 SQL 的分位数，终止媒体节点时采集实际换代执行计划与行数。见 [放置和换代 SQL 证据](../../../docs/engineering/evidence/rtc-calling/20261221-placement-takeover-sql/REPORT.md)。
  - [x] 4.1.2 在真实单聊、群聊控制负载和 20,000 条终态历史下采集摘要领取、登记与确认的实际 SQL 计划和分位数，分别核对全部持久化结果和结束接口。见 [摘要后台 SQL 证据](../../../docs/engineering/evidence/rtc-calling/20261221-summary-queue-sql/REPORT.md)。
- [ ] 4.2 实测独立媒体负载机、目标空载/满载、多并行房间、UDP/TURN/弱网下首帧和 QoE，运行 24 小时 Soak 并复查资源回落。
  - 本机 20 满房 120 秒的 8 端口轮失败，16 端口一轮通过、一轮失败。逐轨门槛、失败分母和独立负载要求保持不变。见 [UDP 多端口复测](../../../docs/engineering/evidence/rtc-calling/20261221-go-udp-mux-capacity/REPORT.md)。
  - 16 端口的满房诊断轮仍未通过语音逐轨门槛。实际原始 RTP 交付与 pacer 发送入口计数一致，保留正数写入、租约拒绝及接收端证据。见 [发送路径取证](../../../docs/engineering/evidence/rtc-calling/20261221-go-pacer-egress/REPORT.md)。
  - 用户确认在当前 Windows 主机继续负载验收。新版夹具以独立进程完成同机 20 满房与 100 并行视频直聊两档 120 秒复测，保留共享主机环境和逐轨分母。端上解码、受限网络和持续运行按 4.2 验证。见 [夹具与复测](../../../docs/engineering/evidence/rtc-calling/20261221-independent-load-runner/REPORT.md)。
  - 固定两节点并通过真实 HTTP 完成三轮混合通话创建、接听、签名入会、结束、会话刷新及节点回收。全量 120 通、520 席仍未进入稳态，保留实际 WebSocket `403`、入会回执和数据库终态。见 [周期夹具与全量失败](../../../docs/engineering/evidence/rtc-calling/20261221-go-mixed-churn/REPORT.md)。
  - 有界并发入会、发布和四线程控制夹具完成全量复跑及最终三轮小规模回归。最新版全量为 106/120 房间就绪、470/520 席应用，群聊传输未齐，120 通均已回收。见 [逐席超时与回收证据](../../../docs/engineering/evidence/rtc-calling/20261221-go-bounded-seat-join/REPORT.md)。
  - 批签发与传输、发布分阶段后，520 席实际入会并重复完成 120 房同窗 120 秒。4 进程、16 端口轮发送源达标且直聊逐轨通过，群聊仍有接收失败。诊断轮原始发送路径记录 4,322,399 次授权拦截。见 [全量窗口和路径诊断](../../../docs/engineering/evidence/rtc-calling/20261221-go-staged-admission/REPORT.md)。
  - 逐侧探针定位全量窗口的授权拦截为租约过期。Go 分片续期同规模诊断将拦截由 72.5% 降到 0.49%，常规版撤权停顿、分区回归通过，常规全量逐轨及房间回收仍失败。见 [分片诊断和回归](../../../docs/engineering/evidence/rtc-calling/20261221-go-lease-drop-diagnostics/REPORT.md)。
  - 节点探针定位原回收复跑中的晚离场。使用真实 Leave 确认后，诊断版和常规版均完成全量窗口并在 40 秒内回收，当前夹具要求两节点返回明确零值。全量逐轨仍失败。见 [回收时间线与复验](../../../docs/engineering/evidence/rtc-calling/20261221-go-room-reclamation/REPORT.md)。
  - 全量发送时钟对照表明，每时钟最多四席时全部发送源写入达标，直聊、群摄像头和共享共 3,000 条接收达标，4,800 条群语音接收仍未达标，节点回收通过。见 [发送节拍与逐轨对照](../../../docs/engineering/evidence/rtc-calling/20261221-go-source-pacing/REPORT.md)。
  - 同机满载诊断在逐订阅分发前记录 155,898 次音频缓存查找失败，其中 155,454 次为序号已超出窗口，100,928 个查找失败包已迟到超过 2 秒。诊断轮同时出现发送短缺和租约拒绝，逐轨结果为 `failed`。见 [音频路径与包龄](../../../docs/engineering/evidence/rtc-calling/20261221-go-audio-path/REPORT.md)。
  - 修复准备阶段失败后负载进程的有界退场。注入负载进程退出后，其他 18 个真实席位均收到 Leave 回执，两节点清零。常规版满载完成 7,800 条订阅取证与房间回收，7,728 条接收仍低于逐轨门槛。见 [常规对照与退场故障](../../../docs/engineering/evidence/rtc-calling/20261221-go-audio-path/REPORT.md#常规版对照)。
  - 单独构建有界发送队列对照。满载时未观测到音频缓存查找失败，发送队列记录逾 588 万次溢出及过龄丢包，7,800 条订阅均未达原接收门槛。保留 `failed` 结果和常规 Go 基线。见 [发送队列对照](../../../docs/engineering/evidence/rtc-calling/20261221-go-egress-queue/REPORT.md)。
  - 同机绑核满载轮完成 120 房、520 席、120 秒和 7,800 条订阅。发端均达标，但同一节点的 11 个群全部未达接收门槛，另一节点 9 个群全部通过。终态和双节点回收均通过，本轮容量 `failed`。见 [CPU 隔离对照](../../../docs/engineering/evidence/rtc-calling/20261222-media-cpu-affinity/REPORT.md)。
  - 绑核探针轮完成原规模窗口。两节点授权拦截均为零，扇出前共有 206,090 个音频包超出缓存窗口，发生端也有不足。两节点参与者及账号槽清零，40 秒时仍有一个空房。见 [缓存与写入对照](../../../docs/engineering/evidence/rtc-calling/20261222-media-pinned-profile/REPORT.md)。
  - 保持负载端绑核和 `GOMAXPROCS=3`，SFU 调为 8 的常规版跑完原规模。群语音的全部 4,800 条发送端和接收端均低于门槛，5 类逐轨不足及 13 次权威 503 保留，房间在约 18 秒回收。见 [调度并行度复测](../../../docs/engineering/evidence/rtc-calling/20261222-media-pinned-sfu8/REPORT.md)。
  - 同一驱动对照已编码 Opus 载荷复制。复制满载轮完成全部 7,800 条逐轨记录且均低于接收门槛。免复制烟测通过，两次满载分别在发布确认和准入准备阶段失败，均未取得可配对的稳态窗。保留试验补丁和失败分母。见 [发生端试验](../../../docs/engineering/evidence/rtc-calling/20261222-mixed-opus-payload/REPORT.md)。
  - 固定两节点和发生进程绑核，对照容量夹具控制进程独占四个 E 核。两边均完成 120 房、520 席、120 秒和全部逐轨分母。独立绑核组的群摄像头和共享低于门槛的订阅减少，但两边群语音 4,800 条均未达接收门槛。见 [控制进程对照](../../../docs/engineering/evidence/rtc-calling/20261222-media-control-affinity/REPORT.md)。
  - 容量发生器消除接收循环的重复 RTP 解包后，120 房、520 席、120 秒首轮 7,800/7,800 条订阅达标，默认驱动配对轮和试验驱动重复轮仍失败。保留分母、调度和回收证据，4.2 容量门槛继续未通过。见 [接收循环对照](../../../docs/engineering/evidence/rtc-calling/20261223-load-receiver-drain/REPORT.md)。
  - 原规模测到发生进程调度等待 P99 桶上界 134–201 ms，GC 暂停 P99 上界不超过 1.049 ms。全部群语音发送端及接收均未到逐轨门槛。每时钟 16 席试验在发布确认阶段失败，保留无稳态分母。见 [调度与 GC 观测](../../../docs/engineering/evidence/rtc-calling/20261222-load-runtime-latency/REPORT.md)。
  - Windows 打包双端通过真实 TURN/UDP 验证受限链路、音视频实际输出与短时断流后的原轨恢复。链路校准 RTT 中位数 150.4 ms，双向各约 2 Mbps。两个种子的分段计时共 4 个端点首音样本，2 个确认上界超过 3 秒，产品弱网预算继续取证。见 [弱网与分段计时](../../../docs/engineering/evidence/rtc-calling/20261221-windows-weak-turn/REPORT.md)。
  - 分段定位首次 Chromium PeerConnection 构造的约 1 秒等待，Windows 目录包实现沙箱内一次性初始化。两个种子的弱网实际双端从接听请求至首音确认上界为 1.675–1.819 秒，保留初始化耗时及原始计时。完整样本及规模预算仍按 4.2。见 [建连时序与新目录包](../../../docs/engineering/evidence/rtc-calling/20261221-weak-turn-setup/REPORT.md)。
  - 新增同机低负载弱网档的连续实测入口，逐通核对真实打包双端媒体、所选 TURN 路径、PostgreSQL 终态和账号槽，统计保留失败分母。首轮 6 通夹具自测通过，原规模证据继续采集。见 [顺序时延采样](../../../docs/engineering/evidence/rtc-calling/20261221-weak-latency-campaign/REPORT.md)。
  - 健康直连独立 Go 构建和打包短测均通过；6 通真实双端实际候选对 RTT 为 40–41 ms，逐次核对 PostgreSQL 终态及账号槽。完整样本与原健康档分位数仍按 4.2。见 [健康直连取证入口](../../../docs/engineering/evidence/rtc-calling/20261221-healthy-direct/REPORT.md)。
  - 重构后的最终目录包完成健康直连 6 通语音和 6 通视频的试跑，12 通都有端侧和权威实测。各 1,000 通全量继续采样。见 [健康直连全量运行](../../../docs/engineering/evidence/rtc-calling/20261222-healthy-direct-campaign/REPORT.md)。
  - 40 ms 夹具的健康直连全量轮发起 293 通后受控结束。44 通实际 RTT 超档，原 99.9% 已不可达。新 30 ms 夹具语音 59/60，视频 60/60，有一端实测 52 ms，保留失败。见 [取证与校准](../../../docs/engineering/evidence/rtc-calling/20261222-healthy-direct-campaign/REPORT.md)。
  - 原规模弱网轮保留 488 个已发起尝试与未发起分母。已观测失败确定首音 P95 和视频成功率无法达到原门槛，本轮 `failed`，受控结束并保留原始采样。见 [终态判定](../../../docs/engineering/evidence/rtc-calling/20261221-weak-latency-campaign/REPORT.md)。
  - 同机低负载、已登录的 TURN/UDP 弱网重跑完成 2,000 通。音频和视频成功率分别为 99.8%、99.9%，较慢端首音和首帧 P95 分别为 2.174、2.539 秒。三通失败留在完整分母中。见 [重跑报告与原始台账](../../../docs/engineering/evidence/rtc-calling/20261221-weak-latency-campaign/REPORT.md)。
  - 定向复现先取得同房间 250 次摄像头重开的双端媒体；夹具最后核验的离场竞态已修复并真实复验。6 通新视频房间的两次真实令牌刷新及回执核对通过，250 次新建视频房间也全部取得双端输出。原交替弱网完整规模仍需复验。见 [摄像头故障诊断](../../../docs/engineering/evidence/rtc-calling/20261221-camera-endurance/REPORT.md)。
  - 加入长窗口中逐房间实际媒体采样、持续落盘、早期签名入会核对及真实身份续令牌后的收尾。真实双节点短测的 9 个窗口全部通过，20 席刷新后回收 3 通及账号槽。24 小时运行和周期换网／轮换仍按原计划。见 [长窗口观测](../../../docs/engineering/evidence/rtc-calling/20261221-soak-observation/REPORT.md)。
  - 加入单房间计划退场，在指定真实观测窗后走原 Leave 并记录全部回执，其他房间保持原会话。完整 Windows 驱动构建和控制管道测试通过，双节点退场、替换交接与 24 小时全量仍待实测。见 [单房间退场控制](../../../docs/engineering/evidence/rtc-calling/20261222-soak-room-retirement/REPORT.md)。
  - 在原退场控制上接入同型替换房间，需真实签名入会和首个有效媒体窗，并在有效覆盖重叠后才退原房和核对账号槽。类型检查及覆盖分析控制用例通过。双节点交接、周期轮换和完整 24 小时仍待实测。见 [替换房间交接](../../../docs/engineering/evidence/rtc-calling/20261222-soak-room-handoff/REPORT.md)。
  - 双节点三房短测中的单次交接子项通过。替换房取得 7/7 有效媒体窗，原房与其覆盖重叠，原两席实际离场，呼叫和节点均回收。固定房组完整长窗、周期轮换和 24 小时验收继续。见 双节点实际日志。
- [ ] 4.3 执行至少两轮故障、权限及灾备演练。核验版本、恢复时限、失效边界、告警、摘流、备份和回退手册。
  - 同一打包视频通话中实际改变主叫和被叫的 TURN UDP 源端口映射，分别在 9.751 秒、8.527 秒内确认双向音视频及新 TURN 分配，权威仍为原节点和房间代次。物理网络切换继续按原计划。见 [TURN 映射切换](../../../docs/engineering/evidence/rtc-calling/20261222-weak-turn-nat-rebind/REPORT.md)。
  - [x] 4.3.1 在同一 Windows 目录包的已接通呼叫中独立重启 Redis、JetStream、Gateway 和 RTC Router，核对媒体连续、权威快照和实际 durable 事件恢复。见 [依赖重启证据](../../../docs/engineering/evidence/rtc-calling/20261220-desktop-dependency-faults/REPORT.md)。
  - [x] 4.3.2 在两个受保护 Go 节点的隔离夹具终止主节点，启用实际 Collaboration 对账进程核对 12 秒自动接管失败基线，并单独实测手工换代后的旧代次围栏和双向 RTP。自动接管继续按 4.3 门槛实现和验收。见 [进程退出证据](../../../docs/engineering/evidence/rtc-calling/20261220-media-node-exit-baseline/REPORT.md)。
  - [x] 4.3.3 实现运维节点摘流与撤销，实测存量媒体持续、新呼叫放置绕过和撤销后的新流量恢复。见 [计划摘流证据](../../../docs/engineering/evidence/rtc-calling/20261221-media-node-drain/REPORT.md)。
  - [x] 4.3.4 在两个受保护节点的真实媒体夹具终止并重启独立 Identity 进程，核对停流、授权拒绝、同代次恢复、恢复前后注销以及旧凭证围栏。见 [Identity 重启证据](../../../docs/engineering/evidence/rtc-calling/20261221-native-identity-restart/REPORT.md)。
  - [x] 4.3.5 在打包 Windows 上终止并重启独立 TURN/UDP 进程，观察断流和新分配，验证同房间代次的重新授权、双向播放恢复及权威状态不变。见 [TURN 重启证据](../../../docs/engineering/evidence/rtc-calling/20261221-native-turn-restart/REPORT.md)。
  - [x] 4.3.6 在实际 Go 节点暂停期间注销并越过租约期限，核对恢复后旧 RTP、首次与恢复准入，覆盖权威可达和双向切断，保留首轮异常及当前构建复测。见 [媒体长停顿证据](../../../docs/engineering/evidence/rtc-calling/20261221-media-pause-revocation/REPORT.md)。
  - [x] 4.3.7 在真实 Collaboration 的指标入口核对摘流导致的接管受阻、本地规则及恢复提交，验证双副本只记录一次成功换代。见 [接管监控证据](../../../docs/engineering/evidence/rtc-calling/20261221-takeover-observability/REPORT.md)。
- [ ] 4.4 按验收计划汇总原始证据，由未参与实现的新独立执行者复验并签署产品结论。需修复的项目重跑相应证据，保留原始失败记录。
