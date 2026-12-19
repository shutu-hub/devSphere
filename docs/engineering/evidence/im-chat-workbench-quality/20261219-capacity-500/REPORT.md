# 500 在线成员双 Gateway 容量复测

2026-12-19（Asia/Shanghai）。实现者容量自测，工作树基点 `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。环境为 [Windows 原生隔离栈](../20261219-native-stack/REPORT.md)，两轮均为 Rust debug 产物。每轮 500 个真实 Identity 账号完成好友建立和同一热群入群；Gateway A/B 分别接入 250 个实际 WebSocket，覆盖每个发送者自己的回显。没有复用适配器返回固定结果，也没有触碰默认 live 服务端口。

测试入口为 `syncwave-web` 下 `node tests/chat-capacity-v5.mjs`，使用 `SYNCWAVE_CAPACITY_MODE=hot`。通过 `SYNCWAVE_TEST_IDENTITY_ENDPOINT`、`SYNCWAVE_TEST_COLLABORATION_ENDPOINT`、`SYNCWAVE_TEST_REALTIME_ENDPOINT`、`SYNCWAVE_TEST_REALTIME_B_ENDPOINT`、`SYNCWAVE_TEST_FILES_ENDPOINT` 使用隔离 38101–38105，`SYNCWAVE_CAPACITY_PSQL` 指向真实 PostgreSQL 自带 `psql`，其只读连接由隔离角色提供。凭据在测试目录存放，报告只有服务端口、夹具分母与聚合数据。A/F 独立房间场景使用 `SYNCWAVE_CAPACITY_MODE=independent`。

每个 B 档 1,000 次实际 HTTP，按已知发送请求键对账、不重试数据，从真实 `message.created` 核对逐端及每房消息序号。从提交请求到读取 HTTP ACK 记接受延迟。按收到 ACK 后逐端及最后一端 WS 到达计在线尾延迟，早于 ACK 的接收计为 0。PostgreSQL 只读旁观连接每 45 ms 读取已提交序号，落库延迟为首次观察到提交的上界。测试基线和复测均按 50 个发送者、每人每秒 1 条文本、连续十分钟的同一注入计划运行 S 场景，另发 30 秒间隔的真实图片并读取历史/写已读。Agent 混合流量单独待验。

## 单热群 B 档

两轮各档均 1,000/1,000 接受、落库与完整送达，每档实际 500,000 次逐端接收。硬预算是接受 P99 <100 ms、每条消息尾接收 P99 ≤2,000 ms、落库 P99 ≤2,000 ms。

| 并发发送者 | 基线接受/在线尾/落库 P99，ms | 批量租约读取与共享帧后 P99，ms | 结论 |
| ---: | ---: | ---: | --- |
| 1 | 11.50 / 17,290.06 / 53.69 | 15.87 / 5,481.94 / 66.75 | 在线尾超预算 |
| 5 | 13.08 / 21,276.95 / 2,341.00 | 17.06 / 11,346.67 / 2,928.20 | 在线尾及落库超预算 |
| 10 | 14.43 / 22,662.66 / 2,650.57 | 20.32 / 11,701.76 / 3,043.31 | 在线尾及落库超预算 |

Push 原路径按用户集合和连接租约发起独立 Redis 查询。候选保留按实时 Redis 数据验证用户/连接 ID、清理无效索引和查找失败时拒绝整批，使用最多 512 个命令一批的 `SMEMBERS`/`GET` pipeline。Gateway 仍验证发往自己的节点帧和目标身份，使用共享 UTF-8 字节减少向各连接排队时的分配。两轮序列化和权限合同相同，未调整发送数、受端数或预算。

## 基线 S 场景

退出码 1。30,000 次发送尝试，26,902 次接受和落库，25,293 条在观察窗和 30 秒收尾内完整送达，共观察 12,646,500 / 13,451,000 次接收。已接受且完整送达样本的在线尾 P99 是 123.34 秒。最后阶段 3,098 个 HTTP 401 来自负载夹具未更新十分钟级访问令牌；分母及失败保留。候选夹具使用实际 refresh 提前更新令牌，继续复用同一会话和发送语义，没有对失败发送做无声重放。[原始 JSON](baseline-hot.json) · [运行日志](baseline-hot.log) · [受测二进制哈希](baseline-binaries.json)

## 批量化后的 S 场景

固定注入 50 条文本/秒、600 秒，50 个发送者、500 个在线连接。30,000/30,000 文本真实接受、落库、完整送达，对账 15,000,000/15,000,000 次实际接收，顺序或身份错误 0。51 次通过真实 Identity 刷新访问令牌，401 和意外断线均为 0。21/21 条真实图片消息落库并完整送达，10,500/10,500 次实际接收。另做 121 次历史请求和 121 次写已读，无失败。全命令退出码仍为 1，因为 B 档超预算。[原始 JSON](batched-hot.json) · [运行日志](batched-hot.log) · [受测二进制哈希](batched-binaries.json)

| 样本 | 接受 P99 | 在线尾 P99 | 逐端 P99 | 落库观察上界 P99 |
| --- | ---: | ---: | ---: | ---: |
| 持续文本 | 11.81 ms | 29.51 ms | 28 ms | 59.95 ms |
| 混入图片 | 22.74 ms | 49.75 ms | 49 ms | 54.78 ms |

21 个 JetStream/PG 观测样本覆盖 S 的后段和收尾。Seq、Push、Persist 三流流内消息峰值各为 1，最终为 0；DLQ 始终为 0，样本内未观察到重投。35 个原生进程资源快照中，Push 工作集峰值 26.3 MiB，Gateway 单进程工作集峰值 63.3 MiB。Node 观察器在内存保留每条消息的逐端计时数组，其增长与后端资源分别记录。未做 Redis 命令统计、独立验收或生产 SLA 判断。[队列与 PG 状态](batched-native-queue-samples.jsonl) · [进程资源](batched-native-process-samples.jsonl)

## 首轮 Release 复跑

同一个原生隔离环境，轮换为 `cargo build --release --locked` 产生的服务和 Worker，应用隔离 Collaboration 0013。复用 500 名合成账号的真实登录，创建新热群，仍是两 Gateway 各 250 个在线设备。三个档位实测均 1,000/1,000 接受、落库和完整送达，每档 500,000 次真实接收。[B 窗口原始日志](release-B-window.log) · [Release 产物哈希](release-binaries.json)

| 并发发送者 | 接受 P99 | 在线尾 P99 | 落库观察 P99 | 硬预算 |
| ---: | ---: | ---: | ---: | --- |
| 1 | 12.08 ms | 20.31 ms | 51.80 ms | 通过 |
| 5 | 23.92 ms | 1,884.20 ms | 1,102.03 ms | 通过 |
| 10 | 30.90 ms | 4,514.64 ms | 2,854.01 ms | 在线尾及落库超预算 |

同一轮 Release 的 S 也已结束。固定速率 50 条文本/秒，全程两节点 500 端在线，30,000/30,000 文本落库且完整送达，共 15,000,000 次接收。文本的接受、在线尾、落库观察 P99 为 12.31 / 16.18 / 58.70 ms。21 条真实图片、121 次历史读取和 121 次写已读均成功。独立私聊 A1/A5/A10 和文件 F1/F5/F10 各 1,000 条，六档全部落库、完整送达且符合硬预算。热群整轮退出 1，独立负载退出 0。[S 和 B 原始数据](release-hot.json) · [A/F 原始数据](release-independent.json) · [退出码](release-exit-codes.json)

针对 B10 的下一候选将租约值合并为有界 `MGET`，并在持久化事务内合并冲突检测查询与室内游标、搜索任务、作者已读的写入。新 SQL 已在原生 PostgreSQL 进行只读 `EXPLAIN`，三个冲突分支各使用对应唯一索引，房间更新和已读写入分别使用房间主键和活动成员索引。只解释执行计划，实际优化需重新构建与跑负载。[候选执行计划](persist-candidate-explain.log)

跨 Worker、真实 Agent 混合流量、故障和独立验收仍按原计划执行。Release B10 缺口保留为失败项。

## Redis AOF 回放发现与隔离恢复

更新隔离 Push ACL 的 `MGET` 权限后进行 Redis 重启。Redis 7.4.7 原生移植的启动日志中出现 AOF 内部 `EXEC` 的 `NOPERM`。Redis 已监听不代表数据就绪：Release 压测群在 PostgreSQL 的持久序号为 33,021，Redis 只返回 28,589。Redis 7.4.7 的 `src/aof.c` 用 `createClient(NULL)` 初始化回放客户端，`src/networking.c` 为其带入默认账号权限，`src/multi.c` 执行积累的事务时重验 ACL。

修正使默认账号继续 `off` 且 `resetpass`，为内部 AOF 回放保留命令、键和频道规则。使用原数据再次启动，未观察到 `CRITICAL`，未认证 `PING` 返回 `NOAUTH`，尝试通过默认账号认证返回 `WRONGPASS`。检查 40 个隔离房间时，仅发现一个更早夹具的 Redis 序号仍落后（0 对应持久序号 2），其余通过持久下界对账。确认三条消息流及 DLQ 都无残留后，对该隔离键按实际持久序号做单键 compare-and-set，从 0 恢复到 2。全程保留原 AOF、PostgreSQL 和消息，不操作 live 环境。此记录不等同于完成 Redis 10 轮故障验收。

## MGET 和合并落库 SQL 后的 B 档诊断

在同一隔离栈替换 `realtime-push` 与 `collaboration-msgpersist`，原 Gateway 和 Collaboration HTTP 产物保留。第一轮启动失败于 Redis 重启后的 Gateway 握手，未采集负载样本。先用两个实测连接确认两节点协议就绪，再严格创建 500 个正式连接复跑。`SYNCWAVE_CAPACITY_MODE=bursts` 用于诊断，保留 B1/B5/B10 各 1,000 次真实发送，S 和 A/F 不在该诊断命令中。

| 发送者 | 接受 P99 | 在线尾 P99 | 落库观察 P99 | 硬预算 |
| ---: | ---: | ---: | ---: | --- |
| 1 | 11.30 ms | 24.58 ms | 51.28 ms | 通过 |
| 5 | 27.65 ms | 1,309.82 ms | 862.50 ms | 通过 |
| 10 | 30.41 ms | 2,498.08 ms | 2,158.97 ms | 在线尾及落库仍超 2 秒 |

每档 1,000 条均完整落库与逐端送达，500,000/500,000 次真实接收。命令退出 1。[初始握手失败](merged-bursts.log) · [复跑原始数据](merged-bursts-rerun.json) · [受测二进制哈希](merged-binaries.json)

后续对照把初始消息 INSERT 也移入投影 CTE，并只对完全相同的 Redis 租约原文字节复用解码结果。B5 在线尾／落库 P99 为 2,310.70／2,115.44 ms，B10 为 3,563.27／3,476.47 ms。三档依然全部落库与送达。两项变更均已撤回，保留 MGET 和前一轮的 SQL。[原始数据](combined-bursts.json) · [运行日志](combined-bursts.log) · [受测二进制哈希](combined-binaries.json)

## 已完成的定向故障与桌面结果查询子场景

- `node --test tests/chat-send-status.e2e.mjs` 退出 0。打包版经真实 Collaboration 发送十条消息，控制代理只在上游返回 HTTP 200 后断开响应；五条用原键及同一 `message_id` 重试，另五条直接检查发送结果。均从权威状态取回正式消息，接收者历史顺序为 1–10，无重复。[执行日志](merged-ack-loss-e2e-final.log)
- `SYNCWAVE_TEST_NATIVE_FAULT_ROLE=gateway-b node --test tests/chat-native-fault-matrix.e2e.mjs` 复跑退出 0。十次实际关闭并重启隔离 Gateway B，接收侧真实 WebSocket 断开和重新连接，停机期间接受的消息均按相同键核对，并最终通过当前授权历史读到连续序号。一次夹具启动失败保留；修改夹具子进程的进程生命周期后重跑。[首轮失败](merged-gateway-restart-10.log) · [十轮通过](merged-gateway-restart-10-rerun.log)
- Redis 首轮失败于等待持久终态。Redis 成功回放 AOF，Seq 和 Push 在监听恢复后才退出，夹具仅按进程存在判就绪。候选夹具改为对实际退出的进程启动恢复流程，开始消费前等待 Redis 中完整分片租约。保留首轮故障作为失败证据。[首轮日志](combined-redis-restart-10.log)

## 通知意图与在线投递的耦合

当前工作树的 Push 已集成 OpenIM 离线意图。隔离 NATS 使用当前 `nats_p1_setup` 补齐通知流和 Consumer，Push 使用单独 Snowflake 实例 ID。同一 Release 对照让 Seq、Persist、Push 通过一次拉取请求串行处理至多 16 条，三个 Consumer 的 `max_ack_pending=1` 与显式确认保持不变。旧的全量持续压测在接入离线意图前完成。

默认选项下，500 个真实桌面端都在线，Push 仍为每条消息产生 499 个用户的其他支持平台离线候选。每个候选单独等待 PubAck，成功后才确认原始 `to_push`。B1/B5/B10 共接受、落库 3,000/3,000 条，完整送达分别只观测到 481/1,000、0/1,000、0/1,000。采样时通知流 239,045 条待消费，已用 134,217,542 / 134,217,728 字节；`to_push` 剩 2,506 条，消息 DLQ 15 条。通知处理尚在 `openim-im-parity` 9.x 实施。默认候选判 `failed`。[默认参数原始数据](batch-pull-bursts.json) · [运行日志](batch-pull-bursts.log) · [真实流快照](batch-pull-default-stream-snapshot.jsonl) · [Push 计数与失败](batch-pull-offline-push-log.jsonl) · [产物哈希](batch-pull-binaries.json)

同一候选和发送量，以最终协议 `metadata.not_offline_push=true` 做对照。三档全部落库、完整送达，每档 500,000 次逐端真实接收。B1 接受／在线尾／落库 P99 为 12.10／16.79／51.33 ms，B5 为 24.71／1,588.37／806.83 ms，B10 为 32.37／2,782.37／2,064.70 ms。两轮命令都退出 1。此对照帮助定位通知积压的影响，B10 在线和落库仍需改善。[对照原始数据](batch-pull-online-only-bursts.json) · [运行日志](batch-pull-online-only-bursts.log)

按 50 条文本/秒计算，以每条 499 个候选跑 600 秒会产生 14,970,000 条离线意图。即使供应商完全健康，当前在线推送分片也要同步承担这部分发布开销。下一次设计复核应把按消息的持久通知事实与在线分片分开，由 Notifications 分页扩展用户/设备和复验权限，目标仍按现有消息、用户和设备身份去重。候选方案是在消息落库事务内写最小通知 Outbox，由独立发布者服务通知流；在线 Push 保持当前成员、租约与节点投递。该方案会改变 OpenIM 9.x 的意图信封、发布端、故障与顺序合同，须在其 OpenSpec 中修订和重新验收。当前工作树继续采用冻结的原合同。

## 落库快路径与慢接收端复验

保留 Seq、Persist 的有界拉取和逐条确认，恢复 Push 的单条拉取。Persist 在持有房间行锁后，对严格下一序号用现有三个唯一索引处理首次插入。重放、缺口或碰撞再读既有行，原冲突优先级及事务内投影不变。关闭离线通知的容量对照中，B1/B5/B10 每档 1,000/1,000 条持久且完整投递，接受／在线尾／落库 P99 分别为 10.71／24.91／57.21 ms、23.09／1,325.99／483.38 ms、27.08／2,759.91／1,948.18 ms。B10 落库在 2 秒以内，在线尾仍超预算。退出 1。[原始数据](persist-index-online-only-bursts.json) · [运行日志](persist-index-online-only-bursts.log) · [产物哈希](persist-index-binaries.json)

`node --test tests/chat-slow-receiver.e2e.mjs` 退出 0。单独合成群中 10 轮暂停 Gateway B 实际 TCP 读取，每轮 10 条合法最坏转义大小的持久文本。Gateway A 健康客户端按序接收 100/100，Gateway B 慢连接每轮都由服务关闭，重新建立连接后按序从历史恢复 100/100。源与接收账号非真实用户，使用 `metadata.not_offline_push=true` 隔离通知子链。当前故障证据不覆盖快照中的默认通知积压。[测试日志](persist-index-slow-receiver-10.log)

真实 `message_persist_integration` 以 Release 产物在隔离 PostgreSQL、Redis、JetStream 和 Files 上复验，退出 0，覆盖持久消息、重投、三个唯一键冲突、非法 metadata、缺失房间以及文件引用。Web 单测 123/123 通过。[Rust 实测](persist-index-persist-integration.log) · [Web 单测](persist-index-web-unit-rerun.log)

Redis、Seq、Persist、Gateway B、Push、NATS、PostgreSQL 进程故障各 10 轮最终通过，恢复后核对同键、真实持久终态及连续序号。Redis 停机期间 10 次提交均为 HTTP 503，恢复窗口约 6.6–36.4 秒，包含实际回放和 Worker 租约接管。PostgreSQL 十轮停机提交均为 HTTP 503，从注入到核对历史约 55 秒一轮。Seq/Persist 停机时仍能获得健康输入流的接受回执，Push 十轮均收到恢复后的实际 v5 `message.created`。NATS 断开时观察到传输超时与 `message_in_progress`，受控同键复验跨越现有 30 秒占用期。七项均使用 `metadata.not_offline_push=true`。[Redis](persist-index-redis-restart-10.log) · [Seq](persist-index-seq-restart-10.log) · [Persist](persist-index-persist-restart-10.log) · [Gateway B](persist-index-gateway-b-final-10.log) · [Push](persist-index-push-rerun-10.log) · [NATS](persist-index-nats-rerun-10.log) · [PostgreSQL](persist-index-postgres-restart-10.log)

保留之前的夹具失败：Redis 恢复后的首个取票 503 或 Gateway 的首个握手无 ready、Push 预检进程缺失、NATS 首轮同键等候短于现有占用期。进程测试的子启动器退出后，需由常驻夹具启动器重新拉起 Push 并检查分片租约，再运行后续业务用例。[Gateway B 初测](persist-index-gateway-b-restart-10.log) · [Gateway B 二测](persist-index-gateway-b-rerun-10.log) · [Push 初测](persist-index-push-restart-10.log) · [NATS 初测](persist-index-nats-restart-10.log)

真实在线权限测试完成 10 轮移除／重新加入，49 次与移除并发的请求中 42 次在授权时点被接受、7 次被拒；移除确认后 100/100 新请求被拒，接收端无移除后消息，仍有权限端 10/10 实际收到对应帧及持久历史。使用 `metadata.not_offline_push=true`。另以默认协议复验合法 64 KiB 全转义正文、附加字段和离线描述，真实 Gateway B 和持久历史均可见；多一个字节返回 `400 invalid_request`，历史只保留合法条目。本用例的 @ 对象是一个成员。[失权复验](persist-index-membership-removal-rerun-10.log) · [格式边界复验](persist-index-wire-boundary-rerun.log) · [夹具未就绪时失权首测](persist-index-membership-removal-10.log) · [夹具未就绪时边界首测](persist-index-wire-boundary-final.log)

以上均为实现者定向自测。默认消息的 `CHAT-A/B` 仍有已知失败，当前候选的 `CHAT-S` 含真实模型混合负载、其余核心场景的样本与排列、完整桌面回归及独立结论仍需取得。

## 在线 Push 分段复核

2026-12-19 复查发现成员快照随新房间持续写入分片缓存，只有同房间再次访问时才剔除过期条目。Push 现在每分片至多保留 64 个已验证的快照，以共享引用读取，达到上限清过期快照并按取回时间逐出。TTL 与所需 ACL 版本继续校验，记录回收和三个在线步骤的累积耗时、样本数。事件 ID 的辅助 JSON 解析只在失败时运行。18 项 Release Push 单测通过，包括缓存上限、版本提升、房间不匹配、过期和读取失败。[构建](lease-profile-profile-build.log) · [单测](lease-profile-profile-unit.log)

三个阶段分别复跑双 Gateway 500 在线、B1/B5/B10 每档 1,000 条实际消息，使用 `metadata.not_offline_push=true` 隔离已知默认通知故障。每轮均 3,000/3,000 落库和完整送达。B10 结果如下。

| 候选 | 接受 P99 | 在线尾 P99 | 落库观察 P99 |
| --- | ---: | ---: | ---: |
| 当日复跑基线 | 30.62 ms | 2,265.03 ms | 1,587.14 ms |
| 有界快照与分段计时 | 35.93 ms | 2,595.96 ms | 1,746.73 ms |
| 再将 `SMEMBERS` pipeline 改为有界 Lua | 26.59 ms | 3,263.74 ms | 3,191.41 ms |

保留有界快照及计时，已撤回 Lua 试验并恢复受测的 pipeline 二进制。保留版本在压测结束的累计样本中，Redis 租约阶段每次平均约 3.56 ms，构建节点帧约 0.18 ms，Core NATS 发布和 flush 约 0.15 ms。采样混有原隔离流的少量通知重试，且三轮接受速率不同，应用阶段耗时用于定位，三次 B10 均未达在线门槛。下一轮应针对连接索引、租约读和解码分别测量，保留逐事件授权和租约失效的真实性。[基线](lease-profile-current-baseline.json) · [保留候选](lease-profile-bounded-profile.json) · [保留候选计数](lease-profile-bounded-profile-stage-metrics.jsonl) · [Lua 候选](lease-profile-redis-batch.json) · [Lua 候选计数](lease-profile-redis-batch-stage-metrics.jsonl)

## 500 人群编码极限与原生打包回归

`SYNCWAVE_TEST_WIRE_ACTORS` 指向实际 500 人合成账号夹具，登录后创建 500 成员群。通过最终 HTTP 提交 65,536 字节全转义正文、500 个合法 @ 对象、`@所有人`、最大客户端格式号和已定义长度上限的扩展字段。Gateway B 实际收到 492,924 字节的 v5 帧，正文、提及和元数据对账成功，正式历史和 `send-status` 确认同一已持久消息。正文或附加字段超一字节各返回 `400 invalid_request`，历史只保留一条。500 人边界采样显式使用 `not_offline_push`，两人默认路径另有独立证据。[500 人用例](lease-profile-wire-max-group.log) · [默认小群](persist-index-wire-boundary-rerun.log)

较早 Windows 解包候选在隔离服务上完成 4 个桌面用例、1 个 Gateway B 进程重启及 3 个待发用例。附件失败用例保留真实 Files/MinIO，仅故障请求经局部代理产生 503 或阻塞。`SYNCWAVE_TEST_NATIVE_FIXTURE` 让两个重启用例使用现有原生进程控制，只操作受检的 38102/38104，服务停止后实际等待不可用，重启后验证健康和 UI 行为。测试进程退出后，由常驻启动器重新启动两个隔离进程并复核 HTTP，再运行下一组。联系人、双 Gateway 权限和两套贴图分别通过。[桌面 4/4](lease-profile-packaged-chat-steady.log) · [网关重启](lease-profile-packaged-gateway-native.log) · [待发 3/3](lease-profile-packaged-pending-native.log) · [权限与贴图组日志](lease-profile-packaged-chat-permissions.log) · [受测包](lease-profile-tested-package-sha.json)

对比度检查只采样实际可见字形，撤回复验用键盘把焦点移到操作，确认操作出现且颜色达标。长历史测试放行真实历史响应前采样可见消息的实际位置，中文组字事件断言 Enter 未发送，提交后读回正式消息。原生对照保留了滚动位置抖动和桌面默认路径的在线投递缺口，不用布局断言代替大群尾延迟验收。[960 px](lease-profile-chat-960.png) · [1440 px](lease-profile-chat-1440.png) · [390 px](lease-profile-chat-390-chat.png) · [重连后](lease-profile-chat-reconnect.png)

补充受控回归覆盖读取旧页期间继续滚动。真实旧页响应暂留在测试代理，renderer 向下滚动 120 px 后采样当前可见的消息，再放行响应。同一条消息从视口内 8 px 变为 −48 px，重复走到失败。诊断确认分组重渲染可以在滚动命令完成前清理当前恢复过程。尝试保留稳定分组、手动恢复、通过虚拟列表命令完成定位及标准末端锚点等调整，候选未稳定通过这条回归，相关产品试验已撤回。恢复原代码后再次复现 56 px 偏移。回归测试和失败证据保留，`CHAT-UI` 不能据上述较早的普通滚动通过判定整体达标。[诊断](lease-profile-anchor-debug.log) · [库内锚点试验](lease-profile-anchor-library-1.log) · [原包严格复现](lease-profile-anchor-kept-baseline.log)

## 独立测量消息行后的打包复验

消息和时间分隔改用独立虚拟行，消息身份直接作为键，发送分组继续决定头像和间距。分页可插入或移除单独的时间分隔，消息行由现有虚拟列表按身份保留。首次按消息拆分的候选连续通过 120 px 场景和桌面回归。增加严格顶端场景后发现，只要部分历史首屏仍渲染临时日期标题，顶端会锚定这个随后消失的项目。最终候选在确认可见历史起点前以首条消息为头部项目，等前一条消息可用再判断时间分隔。[顶端失败与移动通过的对照](row-anchor-top-and-moving.log) · [构建](row-anchor-final-build.log) · [打包](row-anchor-final-pack.log) · [包及运行时哈希](row-anchor-final-package-sha256.json)

同一 Windows 最终包中，停在已加载页顶端、等待期间向下滚动各跑三轮。所有轮次在真实旧页合并及接收者翻阅旧历史时收到真实新消息后，同一可见消息的位置保持在 3 px 内，跳到最近、中文组字与提交均验证。另验证加载到最早可见页时仍保持锚点。对端探针显式关闭通知，UI 中提交的消息使用正常发送，并按实际投递情况通过确认入口核对。日志保留确认入口回退记录。[第 1 轮](row-anchor-final-history-1.log) · [第 2 轮](row-anchor-final-history-2.log) · [第 3 轮](row-anchor-final-history-3.log) · [历史最早页](row-anchor-final-history-earliest.log) · [聊天截图](row-anchor-final-chat-history.png)

最终包的联系人、Files 故障、四档布局、丢确认、贴图及双 Gateway 权限全部通过。组合脚本未设置 `SYNCWAVE_TEST_AGENT_RUNTIME_READY=1`，Agent 局部用例第一次按缺少运行时断言而超时。同一个带固定运行时的包按实际配置单独复跑通过，覆盖本地密钥保护和房间来源 UI，无供应商推理。待发和 Collaboration 进程重启也在最终包通过。Gateway B 首次重启回归恢复了此前消息和目录，随后新消息在 20 秒窗口未出现。该消息已在隔离 PostgreSQL 查到序号 3，所在分片是 8，位于已有通知积压的 Push 分片。[组合日志](row-anchor-final-desktop.log) · [正确配置后 Agent](row-anchor-final-agent-local.log) · [首轮重启日志](row-anchor-final-restart.log) · [现场流量积压](row-anchor-post-ui-stream-state.jsonl)

四项真实同步恢复回归均通过同一最终包，包括延迟历史的 WebSocket 缓冲、截断单房间变更后恢复、截断新建测试账号的控制事件后重建目录，以及同时恢复两个房间的预算。PostgreSQL 操作由 Windows 原生夹具连接到隔离 Collaboration 库，范围限于当次测试新建的帐号或房间。断言保留同步依赖、正式消息和目录结果。此证据补足 `CHAT-STATE` 的部分恢复顺序，四种事件顺序的全组合仍未覆盖。[四项同步恢复](row-anchor-native-sync.log) · [目录重建截图](row-anchor-final-chat-sync-reset.png)

Gateway B 的功能复跑仍实际停止并恢复进程，随后先等客户端收到该连接的新 `connection.ready` 再从对端发送。最初对 `onState` 的等待不适用，Main 在实际 ready 帧到来时通过 connect 结果完成连接并继续转发该帧。通过实际 ready 帧确认后，断线期间遗漏的消息和目录均恢复，重连后的新消息也收到，退出 0。[错误等待通道的对照](row-anchor-final-reconnect-ready.log) · [验证](row-anchor-wire-final-reconnect.log)

## 打包版最大帧与跨页读取

早期最大帧用例观察原始 Gateway 收件端，打包 Electron Main 虽已向 WebSocket 库配置 512 KiB，却在收到正文后仍按 64 KiB 二次拒绝。将实际打包 renderer 加入接收方，在同次发送利用真实独立 WebSocket 对照后，旧包在 IPC 收件处超时。Main 统一使用协议 `MAX_MESSAGE_WIRE_BYTES` 后，500 人群中 492,924 字节、默认两人群中 482,444 字节的合法帧均以同一消息身份完整通过 IPC 并出现在聊天列表。两个测试均验证真实持久状态、剩余历史一致和超一字节拒绝。[旧包超时](row-anchor-packaged-wire-baseline.log) · [500 人打包用例](row-anchor-packaged-wire-final-500.log) · [默认打包用例](row-anchor-packaged-wire-final-default.log) · [新包哈希](row-anchor-wire-package-sha256.json)

进一步实测，累计六条合法最大正文的原历史响应为 2,361,668 字节，超出桌面 HTTP 层的 2 MiB 上限。重开房间时界面报告消息不可用。Collaboration 按原请求计数和响应字节限制保留有序前缀，按序号前后读和变更同步都只推进已纳入的游标范围，预留 4 KiB 给封套和游标。[修复前重新打开房间](row-anchor-packaged-large-history-probe.log)

以原生 Release Collaboration、同一打包版和 `SYNCWAVE_TEST_WIRE_REOPEN=1` 复测。默认两人群和 500 人群各持久化七条最大正文，使用三种游标各读两页。`before_seq`、`after_seq` 和 `after_change` 的最大响应分别为 1,968,115、1,968,115、1,968,065 字节，检查完整有序序列，重开房间后桌面读到正式消息。500 人群 492,924 字节 IPC 首帧依然通过。第一次 500 人复验的原始投递排入已积压的分片 8；一次复跑用重复使用的接收账号时，重开后目录中未显示测试房间。最终改用本次新注册、加入同一 500 人群的接收账号进行受控历史复验。两次失败证据保留，目录问题和默认通知压力不由这条边界测试覆盖。分页改动后同一隔离栈的四项真实同步恢复复验再次通过。[Collaboration 构建](row-anchor-page-budget-build.log) · [二进制哈希](row-anchor-page-budget-collaboration-sha.json) · [两人群](row-anchor-page-budget-final-default.log) · [500 人首轮投递](row-anchor-page-budget-final-max.log) · [复用账号目录](row-anchor-page-budget-max-reopen.log) · [500 人最终复验](row-anchor-page-budget-max-fresh-recipient.log) · [同步复验](row-anchor-page-budget-native-sync.log)

## 四类事件的打包版顺序矩阵

Windows 打包 Electron 同时运行发送和接收两端，分别连接真实 Gateway A/B。`node --test tests/chat-packaged-reconciliation.e2e.mjs` 使用隔离栈 38101–38105。每回合先从正常输入框发送目标消息，局部代理扣留该条真实 HTTP ACK 和两端的真实 `message.created`。通过后一条合法标记消息触发两端的 `after_seq` 缺口读；只快进 renderer 的定时器以触发现有校准，`/v1/sync` 与两端随后发起的 `after_change` 访问真实服务。历史和变更响应实际包含同一目标消息。按 24 种排列放行已捕获的响应，所有回合两端均出现同 ID 的一条正式消息，发送侧待发归零。接收方历史逐 ID 及序号对账到 49 条。HTTP 和 WebSocket 保持真实传输，主进程请求超时仍使用实际时钟。矩阵退出 0，用时约 222 秒。[矩阵日志](reconciliation-packaged-four-source-full.log) · [产物哈希](reconciliation-artifacts-sha256.json)

另从真实双 Gateway 取两端的 v5 创建帧，取真实历史、发送确认与撤回后的变更页，在生产消息和待发模型中重放全部顺序及重复输入。发送侧 24 种、接收侧 6 种在每个前缀检查唯一正式消息、连续进度和待发状态，晚到的旧正文无法复活撤回。这项模型测试补充了逐回调对账。在打包版中也独立验证真实确认先到和真实创建先到。[生产模型复验](reconciliation-orders.log) · [打包版复验](reconciliation-regression.log)

丢确认场景扩大到 100 次。在上游真实返回接受成功后断开回应，同时暂时隔离独立校准，让待发走测试指定的用户入口。50 条用原键重试并收到相同消息身份，50 条直接查询发送状态，100 条均核对持久终态并恢复为正式消息。对端用真实分页历史去重、对账序号 1–100。组合脚本各阶段退出 0。[100 次确认丢失及其他回归](reconciliation-regression.log) · [退出码](reconciliation-exits.json)

## Redis 租约查询的分段容量复测

Push 在真实 Windows Release 产物中分开记录用户连接索引 pipeline 和连接租约 MGET 的次数及累计微秒。复测仍为既有双 Gateway 隔离栈、500 真实用户和 B1/B5/B10 每档 1,000 条，使用 `SYNCWAVE_CAPACITY_NOT_OFFLINE_PUSH=1` 测量在线路线。首次新建的测试群被分到有通知积压的分片 12。三档均有 1,000 条真实接受和落库，窗口内收端未观测到该群的推送。指标返回的全是背景事件，不能用于估计 500 在线路径。[失败首轮](reconciliation-lease-query-capacity.json) · [当轮采样](reconciliation-lease-query-metrics.jsonl)

保留原队列和夹具，用新群复跑。三档分别完成 1,000/1,000 条持久和全量投递，实际逐端收件分母各为 500,000。B1、B5、B10 的在线尾 P99 为 12.53、1,730.22、2,392.58 ms，B10 落库观察 P99 为 1,713.29 ms，整轮因在线尾上限仍为退出 1。采样区间累计 3,133 次租约目标读取，涵盖本轮 3,000 条测量事件和 133 条通知故障路径。平均总读取 3.620 ms，其中查询用户连接索引的 pipeline 为 2.492 ms，租约值 MGET 为 0.803 ms。其余约 0.325 ms 包含准备、解析、目标校验与逻辑开销。后续性能改动优先针对已定位的索引读，并复验跨 Gateway、成员失权和默认通知链路。原计划容量门槛继续适用。[复跑结果](reconciliation-lease-query-rerun.json) · [采样前](reconciliation-lease-rerun-before.jsonl) · [采样后](reconciliation-lease-rerun-after.jsonl) · [Release 构建](reconciliation-push-metrics-build.log) · [Push 产物哈希](reconciliation-push-metrics-sha256.json)

此轮结束时复核 OpenIM 任务 9.9。该任务使用现有生产 Push 流程，自测覆盖三条消息和进入数据库 `retry_wait` 的通知任务，真实通知意图流已被 worker 读空。报告确认消息及在线投递在供应商连接失败时仍成功。默认热群压测仍须覆盖真实通知意图流的吞吐与饱和时的在线投递。[OpenIM 9.9 的三条消息实测](../../openim-im-parity/phase9/20261219-notifications-decoupling/REPORT.md)

## 用户连接索引的同房间容量对照

`SYNCWAVE_CAPACITY_DIAGNOSTIC_ROOM` 仅用于关闭离线通知的突发诊断。压测复用该隔离栈原先已跑通的 500 人测试群，从真实 PostgreSQL 对账 500 个活跃成员，从授权历史查询对照持久序号起点，再连接双 Gateway。每轮起点和产物哈希均写入证据；正常基准仍创建新群并走原参数。四轮各有 1,000 条 B1/B5/B10，全部持久且全量逐端对账。[基线](index-pair-baseline.json) · [双连接方案](index-pair-parallel.json) · [用户索引第一轮](index-pair-string-index-rerun.json) · [确认轮](index-pair-string-index-confirm.json)

| 诊断样本 | Redis 用户索引平均 | B10 在线尾 P99 | B10 落库 P99 | B10 接受 P99 | B10 每秒实际接受 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 原 512 键 pipeline | 2.83 ms | 2,845.76 ms | 1,626.73 ms | 44.44 ms | 371.59 |
| 两连接并行拆批 | 3.09 ms | 2,672.64 ms | 1,554.81 ms | 40.89 ms | 379.41 |
| 用户字符串索引第一轮 | 1.81 ms | 891.29 ms | 677.07 ms | 88.77 ms | 199.60 |
| 用户字符串索引确认轮 | 1.83 ms | 722.02 ms | 449.74 ms | 61.37 ms | 241.77 |

并行拆批的整个 Redis 读取由平均 4.33 ms 升到 4.61 ms，B5 在线尾也从 821.02 ms 升到 1,543.25 ms，已撤回。保留用户连接列表的字符串索引和有界 MGET；两次 B10 在线诊断均通过 2 秒尾延迟、2 秒落库和 100 ms 接受的硬预算，接受 P99 的 50 ms 目标仍未达到。两轮接受速率比旧实现低，索引分段采样只用于定位读开销，不能把端到端降幅全部归因于索引。全计划的默认通知和混合 `CHAT-S` 未由此覆盖。[基线采样](index-pair-baseline-before.jsonl) · [基线结束](index-pair-baseline-after.jsonl) · [确认轮起始](index-pair-string-index-confirm-before.jsonl) · [确认轮结束](index-pair-string-index-confirm-after.jsonl)

隔离 Redis 为 Gateway 增加现有键范围内的 `MGET`、`EVAL`，保持原 AOF。原生 Redis 重启后，第一次已知房间历史前置查询返回 503，压测没有发消息。随后真实 Redis 房间序号和 PostgreSQL 的已持久序号均查到 9,000，未写入序号或清库，重新前置读取通过。新产物的 5 项租约单测和真实双设备、慢端、失权回归通过。双设备分属两个 Gateway，关闭其一保留另一个，实际 Push 清除已关闭连接的残项，关闭最后一个连接后索引删除。慢端首次回归按旧假设只查一页，字节分页返回了五条。复验跟随 `next_after_seq`，10 轮共恢复 100 条。失权回归以授权实体对端观测并验证 100 次移除后拒绝。[Redis 后首轮探针](index-pair-string-index.log) · [Release 构建](index-pair-string-index-build.log) · [单测](index-pair-string-index-unit.log) · [首次故障复验](index-pair-string-index-realtime-regression.log) · [通过的真实故障复验](index-pair-string-index-realtime-regression-rerun.log)

## Windows 原生通知消费与默认容量

使用 `tests/chat-native-notifications.ps1` 只在现有隔离 Windows fixture 增配 Notifications。脚本在 38132 的隔离 PostgreSQL 建独立库和 runtime/migrator 角色，执行真实迁移；Redis/NATS 增加各自的最小 `notifications` 权限，继续使用各自的原目录。`-Action worker` 启动原生 Release `notifications-worker` 消费真实持久通知意图。供应商启用列表为空，测试账号没有登记推送令牌。本轮采样的 Notifications 数据库有 1,002,654 条 `no_target`，包含旧积压和本轮事件，实际 provider tasks/attempts 均为 0。[原生构建](native-notifications-notifications-build.log) · [组件哈希](native-notifications-default-capacity-binaries.json) · [通知库统计](native-notifications-post-hot-notifications-stats.json)

默认消息热群 B 从实际通知流为空、消息 Push 消费者 pending/ack_pending 都为 0 起步，500 端在线分布在双 Gateway，真实通知 worker 在跑。三档共 3,000 条接受、持久化。B1 至观察窗末仅 504/1,000 条完整送达，已完整送达样本的在线尾 P99 为 32,064.64 ms。B5、B10 各有 1,000 条落库，观察窗内完整到达均为 0。B10 接受 P99 12.39 ms、落库观察 P99 1,556.4 ms。测后采样中通知流达到 134,186,931 / 134,217,728 字节，同期在线 Push pending 超过 2,000。验证结论为失败。[空队列起点](native-notifications-default-hot-preflight.jsonl) · [默认热群](native-notifications-default-hot.json) · [退出摘要](native-notifications-default-capacity-exits.json) · [队列采样](native-notifications-drain-state.jsonl)

默认独立房间首次在真实创建接口遇到 503，停在建房阶段。复跑用同一合成账号夹具，在上述热群的隔离通知积压仍存在时执行。六档各 1,000 条接受并落库；A1、A5 全量到达但在线尾为 2,245.74、1,471.00 ms，A10 只完整到达 800/1,000；F1 全量到达，F5 超在线预算，F10 只完整到达 800/1,000。该压力复跑同时记录了不同房间与热群共享通知流时的影响。安静条件下的独立容量仍需按冻结拓扑复验。[建房失败](native-notifications-default-independent.log) · [真实压力复跑](native-notifications-default-independent-rerun.json)
