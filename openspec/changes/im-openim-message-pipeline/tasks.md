# Tasks

> **历史档案说明（2026-12-18，用户单一最终版本指令）**：本任务清单是历史消息主链实现档案；其中 v3/v4 多协议、旧客户端拒绝、旧 token 重置、旧数据/旧消息兼容与旧证据任务不再作为当前要求。当前唯一最终版本以 `openim-im-parity` 为准；旧版本代码/测试在对应最终化任务中直接替换或删除，不保留两套并存。

## 1. 冻结、基线与验收计划

- [x] 1.1 按 design.md 的 Acceptance Baseline 编写 `docs/engineering/openim-message-pipeline-acceptance-plan.md`，为三个 capability spec 的每个 requirement 建立可执行验证映射，写明 A/B 分类、1/5/10 并发、50 并发/500 成员群、文件消息预算、真实依赖 fixture、故障矩阵、证据目录与未参与实现的独立验收人；验证：计划文件存在、预算不低于 design.md、每个 requirement 有对应场景/验收项。
- [x] 1.2 记录切换前基线：当前 revision、容器镜像/哈希、NATS stream/consumer 与存储上限、Redis ACL/AOF、PostgreSQL 消息/房间数据量、旧 Outbox 消息行与旧最终证据清单，并保存只读数据备份；验证：基线/备份记录写入证据目录且核对旧服务器未被修改、未触碰其它项目容器/数据。
- [ ] 1.3 冻结代表性验收 fixture：现有旧消息/房间、一个 500 成员群、真实 Files/Sticker 数据、旧 `message.created`/`message.updated` Outbox 待清理样例及可重建 seed 脚本；验证：fixture 计数/校验和/所有权归属固定，验收计划引用同一 seed。

## 2. NATS/Redis 基础设施与凭据

- [ ] 2.1 扩展 NATS setup 工具（`syncwave-rust/crates/platform/examples/nats_p1_setup.rs` 或新 setup 入口）创建 `SYNCWAVE_MESSAGE_TO_REDIS`、`SYNCWAVE_MESSAGE_TO_PUSH`、`SYNCWAVE_MESSAGE_TO_PERSIST`、`SYNCWAVE_MESSAGE_DLQ`，配置 WorkQueue/`DiscardPolicy::New`/容量、每个 shard 的 durable consumer（`message-seq-*`、`message-push-*`、`message-persist-*`）和 `ack_wait`/`max_ack_pending=1`；验证：对真实 NATS 运行 setup，查询实际 stream/consumer 配置与数量（3 × shards），重复运行幂等且缺依赖可见失败。
- [ ] 2.2 更新 `syncwave-rust/deploy/compose/nats.conf` 的账户/ACL 与部署配置，新增 `message-api`、`message-seq`、`message-persist`、`realtime-push` 最小权限用户、凭据环境变量和 `max_file_store` 容量；验证：真实 NATS 上正/负向连接探针证明各角色只能发布/消费授权 subject/consumer，禁止任意 stream 创建/删除，密码不落日志/文档。
- [ ] 2.3 更新 `syncwave-rust/deploy/compose/docker-compose.dev.yml` 的 Redis ACL（新增 message 用户与键模式，含 owner registry、prepare/cache/idem），为 Push 准备可访问 owner 与 realtime 租约的专用 worker 凭据且不把 message 前缀开放给 Gateway，保留 AOF 并配置容量/重启行为；验证：真实 Redis ACL 隔离测试通过、其他前缀不可读写、AOF 重启后序号键按预期存活，并记录单节点恢复边界。
- [ ] 2.4 为三个新 Worker、一次性序号播种命令及 Collaboration server 的新 NATS/Redis 配置添加 `.env.example`/开发 runbook，包含 shard 数、分片范围、Redis 状态 TTL、ownership TTL、Snowflake instance 与依赖启动要求；验证：在真实依赖缺失时服务/Worker 启动失败且错误可定位，配置不打印密钥。

## 3. 共享分片、所有权与 Redis 幂等原语

- [ ] 3.1 实现共享的房间哈希/分片 subject/consumer 命名与配置校验库（按 design.md 的统一算法），供 API、三个 Worker、setup/seed 命令复用；验证：同一房间在 API/Worker/setup 中映射一致，非法 shard/范围被拒绝，单元测试覆盖边界 ID。
- [ ] 3.2 实现 Redis `syncwave:message:owner:{stage}:{shard}` 分片所有权登记（SET NX PX、心跳续租、token CAS、丢失即停止拉取、冲突报错）并接入三个 Worker；验证：真实 Redis 下两个进程尝试同一 stage/shard 时只有一个处理，冲突被记录，租约丢失后停止拉取。
- [ ] 3.3 实现发送幂等的 Redis Lua/状态机（`claimed`/`ready`/`accepted`、领取 token/租约、指纹比较、TTL、清理后 PG 回查接口）及并发/CAS 单元测试；验证：并发领取只有一主、接管只发生在租约过期、不同指纹冲突、accepted 不重复入队、所有权丢失后不能覆盖。
- [ ] 3.4 实现 Redis 序号/prepare/消息缓存/按 ID 索引辅助库（原子序号分配、序号键缺失检测、安全 TTL、清理 API）并写入单元测试；验证：同一 message_id 重复调用只分配一次、序号键缺失不分配、缓存/索引与序号一致。

## 4. 消息接受、PostgreSQL 幂等与序号边界

- [ ] 4.1 重构 Collaboration 消息发送为接受流程：保留内容/ID 校验，接入 Redis 幂等与 PostgreSQL 唯一键回查、只读权限快照、Files 预留、JetStream 接受发布与 accepted ACK；删除发送事务内房间锁、消息/房间事件/Outbox 写和同步 `room_seq` 分配；验证：真实 PG/Redis/NATS/Files 集成测试证明 ACK 不含序号、ACK 时 PG 可无行、无发送行锁、无消息 Outbox。
- [ ] 4.2 在 Collaboration server 配置并启动消息 NATS JetStream publisher，验证固定 stream 存在后方可接受；所有发布 await PubAck，缺失 stream/ACL/连接时启动或发送失败且不返回成功；验证：真实 NATS 停止/缺 stream/无 ACL 的负向测试返回可重试错误且无 accepted 状态。
- [ ] 4.3 更新 public HTTP 与内部消息接受入口的请求/响应契约：返回 `message_id`、`room_id`、`client_msg_id`、`created_at`，移除 `room_seq`/`message.persisted` 语义并映射新的可重试错误码；验证：真实 HTTP/内部调用的成功、永久拒绝、可重试失败测试和现有文件/群/好友拒绝回归。
- [ ] 4.4 在所有房间创建路径（直接房/群聊）提交 PostgreSQL 前将 Redis 房间序号初始化为 0，失败则创建失败；实现运行期 `current_room_seq` fail-closed 读取；验证：真实 Redis 下新房间首条消息有序、Redis 不可用/键缺失路径失败且不暴露可用房间。
- [ ] 4.5 将添加成员/重入的 `join_seq` 改为执行时的 Redis 当前序号，并相应更新成员事件 payload；将 `update_read` 的合法上界改为 Redis 当前序号（保留 PG 锁内的成员 epoch 与单调检查）；验证：真实 PG/Redis 测试覆盖加入前消息隐藏、在途/边界交错、重入 epoch、越界/回归已读与 Redis 失败。
- [ ] 4.6 移除所有发送调用者对旧“锁房间+同步落库”发送函数的依赖，更新调用层/测试夹具为先接受再等待下游（只通过新官方消息/持久化事实判定）；验证：搜索/编译检查不存在生产代码绕过新接受入口，旧发送测试已改为新语义且不出现假 ACK。

## 5. v4 服务端协议与 Gateway 接受路径

- [ ] 5.1 将 `syncwave-rust/services/realtime/src/protocol.rs` 升级为 v4：子协议 `syncwave.ws.v4`、全部帧 version=4、`message.accepted`、移除 `message.persisted`、`message.created` data 移除 `change_cursor`（保留其余业务字段）；验证：解析/协议单元测试覆盖 v3 拒绝、字段严格校验、缺失/多余字段、版本不匹配与 v4 新帧。
- [ ] 5.2 更新 Gateway 内部 Collaboration 客户端与 WS 处理：接受响应使用 accepted ACK（无 room_seq），发送 `message.accepted`；更新 NodeDelivery 校验与转发为 v4（event_id/node/session/user 校验保持）；验证：真实 Gateway/协作者 RPC 的双 Gateway 测试覆盖 HTTP/WS 接受、发送接受顺序、v3 拒绝与节点投递。
- [ ] 5.3 更新 Gateway/Realtime 的公开协议测试、旧 `message.persisted` 夹具和 README 中的 v3 声明为 v4，并保留旧版本为拒绝用例；验证：真实 WS 握手与发送/推送测试通过，旧测试夹具不再被当作当前契约。

## 6. `collaboration-msgtransfer`（toRedis 等价 Worker）

- [ ] 6.1 添加 `collaboration-msgtransfer` 二进制、配置、NATS/Redis 依赖与启动校验，按分片范围绑定 `SYNCWAVE_MESSAGE_TO_REDIS` 的 durable consumer，并使用 3.2 所有权登记；验证：真实 NATS/Redis 下 Worker 启动、fanout 目标 consumer 发现、权限失败、缺少 stream/consumer 与所有权冲突路径。
- [ ] 6.2 实现 `message.accepted` 消费、Redis 序号/prepare/cache/ID 索引写入、`message.created` 事件组装与阶段幂等；复用 prepare 序号，序号键缺失 fail-closed，重复/并发输入不重号；验证：真实 Redis 单元/集成测试覆盖正常、重复、过期、缺失键与缓存失败。
- [ ] 6.3 实现下游分叉：先向 `to_push`、再向 `to_persist` 发布并等待 PubAck，`Nats-Msg-Id=message_id`，两者成功后才确认输入；失败 NAK/重试、重复下游事件幂等，串行消费/不提前确认后序同分片消息；验证：真实 NATS 故障注入（下游不可用、PubAck 丢失、Worker 崩溃/重启）与顺序/重号测试。
- [ ] 6.4 为序号阶段添加低基数延迟/重试/序号缺失/准备清理失败指标与无正文日志，并验证声明式健康/就绪要求；验证：真实运行采集指标/日志并证明没有消息正文/密钥泄漏。

## 7. `realtime-push`（toPush 等价 Worker）

- [ ] 7.1 在 Realtime 中新增 `realtime-push` 二进制，替换旧 Router 的消息投递代码路径；配置 NATS 新用户、Redis 业务租约、Collaboration 内部快照 URL/token、分片范围与 3.2 所有权；验证：真实 NATS/Redis/API 下启动、绑定 `SYNCWAVE_MESSAGE_TO_PUSH` consumer、缺依赖/权限失败可观测。
- [ ] 7.2 实现成员快照读取/有界缓存（ACL version 门槛、5 秒最大陈旧、失败 fail-closed）、active 成员与 `room_seq > join_seq` 过滤、在线用户/节点租约批量查询与目标去重；验证：真实成员快照+Redis 测试覆盖加入前隐藏、重入 epoch、移除/新增、版本落后、快照/租约失败、离线无目标。
- [ ] 7.3 实现 `message.created`/`message.updated` 到 v4 帧与按节点 Core NATS `delivery.node` 投递，完成 `change_cursor` 在 created 中缺席及 updated 中存在的契约、`event_id` 贯通，以及无业务库读写；验证：真实 Gateway 双节点/真实 WS 接收、帧 schema、created/updated 顺序与 sender/成员目标测试。
- [ ] 7.4 实现 Push 有界 NAK/重试、毒事件与超限事件的持久 DLQ（先 DLQ 后 ACK）、Core NATS 失败处理和优雅停机；验证：真实故障注入覆盖超限、毒事件、Gateway 不可达、成员依赖失败，最终由同步/历史恢复且无假成功。
- [ ] 7.5 为 Push 添加低基数快照新鲜度/目标数/节点发布失败/重试/DLQ 指标与日志，并验证不记录正文/密钥；验证：真实运行采集记录与断言。

## 8. `collaboration-msgpersist`（toPersist 等价 Worker）

- [ ] 8.1 添加 `collaboration-msgpersist` 二进制与配置（Collaboration runtime PostgreSQL、NATS 新用户、Redis 清理凭据、唯一 Snowflake instance ID、分片/所有权），绑定 `SYNCWAVE_MESSAGE_TO_PERSIST` consumer；验证：真实依赖启动、缺依赖失败、分片所有权冲突检测、无跨库连接。
- [ ] 8.2 实现事务持久化：房间锁、消息/幂等事实检查、`room_seq == rooms.last_seq + 1` 连续性检查、写入 `messages`、`rooms` 序号/活动/变更序列、`room_events`、发送者已读（匹配 active epoch）、文件引用确认/释放 Outbox；不写 `message.created`/`message.updated` Outbox、不在事务内调用 Files/NATS/Redis；验证：真实 PG 集成测试覆盖正常、重复、同键/同序号冲突、缺号、房间失效、文件消息和同步事件。
- [ ] 8.3 实现提交后的 Redis 清理与幂等记录 TTL 缩短（删除 prepare/cache/id 索引、缩短 accepted 记录，失败不阻塞提交），并验证并发清理与 API 最终 CAS/PG 回查竞态；验证：真实 Redis/PG 注入清理失败、清理与 API 并发、ACK 丢失重放后不重复持久化/不重复可见。
- [ ] 8.4 实现持久化阶段失败处理：PG 不可用重试不 ACK、PostgreSQL 提交后 ACK 丢失的幂等重放、房间已解散的晚到消息文件释放、毒/约束冲突的 DLQ 策略和无跨房间跳过；验证：真实故障注入与持久化数据断言的完整测试。
- [ ] 8.5 为持久化阶段添加事务延迟、房间锁等待、序号不连续、重复/冲突、文件 Outbox 失败指标与无正文日志；验证：真实运行采集并断言。

## 9. 读穿、撤回、已读与 Files/Sticker 兼容

- [ ] 9.1 实现消息历史/`after_seq` 的 Redis 未持久化叠加 + PostgreSQL 已持久化合并，保留原响应形状与变更 token，按成员 `join_seq`/房间权限过滤、去重并限制每页条数；验证：真实 PG/Redis 测试覆盖未持久化消息可读、持久化合并去重、陈旧/缺失序号 fail-closed、历史分页和同步 token 不变。
- [ ] 9.2 实现按消息 ID 的读穿共享路径并接入 file-grant、Sticker 来源可见性与 Files `/internal/v1/file-references/verify`：PG 优先、Redis 仅作已接受未持久化事实；无法确认在途消息时安全拒绝且不得提前释放文件引用；验证：真实 PG/Redis/Files Worker 测试覆盖尚未持久化文件/Sticker 消息、已撤回/不可见消息、依赖失败不误放行、Files 对账幂等。
- [ ] 9.3 改造撤回：移除 `message.updated` Outbox 写入，保留同步 PG 状态/room_events/文件引用释放；仅在目标已持久化时成功，未持久化时返回可重试 `message_pending_persistence`；提交后发布带新 event_id 的 `message.updated` 到 `to_push`，发布失败不回滚；验证：真实 PG/NATS/Push 测试覆盖撤回成功、未持久化、重复撤回、文件释放、通知顺序/失败、同步恢复。
- [ ] 9.4 为撤回/已读/成员加入边界和组/好友/禁言/文件/Sticker 权限补充真实跨服务回归；验证：新测试覆盖并发发送与权限撤销/移除/禁言/好友解除、新成员边界、重入、已读上界/回归、文件与 Sticker 生命周期，并保持既有非消息业务结果。
- [ ] 9.5 确保 `/v1/sync` v4 的持久化控制/目录/房间变更与现有客户端恢复继续工作，并记录“消息在 PG 提交前不在 after_change 中、客户端依赖推送/读穿/同步补齐”的时序；验证：真实同步测试覆盖持久化前/后的消息可见性、游标过期/重置、缺失推送恢复和读穿补齐。

## 10. Web/Electron v4 与客户端恢复

- [ ] 10.1 更新 `syncwave-web/src/shared/realtime/protocol.ts`：协议版本/子协议 v4、`message.accepted`、移除 `message.persisted`、`message.created` data 移除 change_cursor，严格字段校验与错误码分类；验证：协议单元/集成测试覆盖新帧、旧帧拒绝、字段边界和 push/HTTP 入口。
- [ ] 10.2 更新 Electron `main.ts` 的握手/帧转发和子协议常量到 v4，确认不同版本服务端被拒绝且 v4 真实打包应用可连接；验证：真实打包 Electron（非仅 dev server）连接/重连/推送测试。
- [ ] 10.3 更新 Web 的 HTTP 接受响应类型与待发模型（`PendingAck` 移除 `room_seq`，保留 message_id/created_at），实现接受状态与官方消息核对、发送失败可重试/永久错误分类；验证：前端测试覆盖接受无序号、重复 ACK、push 与 ACK 顺序、失败/未知重试与类型校验。
- [ ] 10.4 实现客户端 `message.created`/`message.updated` v4 幂等合并、返回/迟到帧排序和序号缺口检测，用 `after_seq` 读穿补齐；重连后以 `/v1/sync` v4、历史和待发记录核对收敛；验证：浏览器/Electron 真实测试覆盖缺口、重复、乱序、短暂失败、实时推送丢失和同步竞态，不永久跳过消息。
- [ ] 10.5 更新前端对撤回/已读/可重试撤回和本地旧 v3 待发记录的兼容处理，且不因旧本地记录静默丢弃已入队结果；验证：相关单元与真实 Electron 流程测试通过，旧 `message.persisted` 不再被接受。
- [ ] 10.6 更新 Web/Electron 的协议/待发/同步 README 与测试夹具到 v4，移除旧 v3 成功假设；验证：搜索/测试确认无当前代码依赖 `message.persisted` 或旧 ACK 形状。

## 11. 旧链退役、序号播种与切换

- [ ] 11.1 移除发送接受、持久化、撤回路径的 `message.created`/`message.updated` Outbox 插入及其 Outbox Worker subject 映射；保留并验证 Files 引用/房间/成员等非消息事件仍正常发布且不被误判为消息推送；验证：真实 Outbox 测试证明无新消息行、Files/room 事件路径不回归。
- [ ] 11.2 退役 `realtime-router`：停止其部署/容器入口，更新 setup/ACL 使旧消息 consumer 不再创建或消费，更新旧 Router 相关测试/文档；验证：真实 NATS 不再有活跃旧消息 consumer、Gateway 只收到 `realtime-push` v4 投递、旧消息事件不再由旧路径推送。
- [ ] 11.3 新增 `collaboration-message-seq-init` 一次性命令：在旧发送停写前提下，从 PostgreSQL 的 `max(rooms.last_seq, max(messages.room_seq))` 播种 Redis 房间序号，缺失键建立、已有低位键报错，重复运行幂等并输出校验报告；验证：在真实 PostgreSQL/Redis 旧数据副本上运行，抽样/全量核对序号与缺失键，验证不会自动覆盖高位键。
- [ ] 11.4 提供旧消息 Outbox 待处理行与切换前在途数据的显式处理脚本/步骤（归档或标记清理、核对旧消息仍可由同步恢复），以及 DLQ 检查/受控重放/修复 runbook（先持久失败记录再 ACK、重放不越过幂等）；验证：对预置旧 Outbox 行/毒事件实际执行，记录清理/重放前后数量与恢复结果，旧消息仍可从 PG 同步读取。
- [ ] 11.5 编写并演练切换/回退 runbook：停旧写、处理旧 Outbox/Router、播种序号、启动新 Worker/接受入口、切换 v4 客户端、验证门禁/文件/同步；回退只允许先排空新持久化队列/确认 PG一致后进行；验证：在真实环境按 runbook 执行一次切换与一次受控回退演练，留下命令/步骤/结果/未决风险记录。
- [ ] 11.6 更新权威文档与约束：`AGENTS.md`、`openspec/config.yaml` 的消息写入/ACK/Redis/PG 约束，旧规格/README/执行计划/验收计划中引用旧 ACK/Outbox/Router 的表述，明确本变更取代的范围；在新报告/计划中标明旧最终验收对本消息主链失效；验证：文档交叉检查无相互矛盾、`openspec validate` 通过、旧证据保留但不再被当作新主链证据。

## 12. 真实集成、故障、性能与独立验收

- [ ] 12.1 添加并运行新流水线的跨服务真实集成测试：HTTP/WS 接受、真实 JetStream 三阶段、Redis 序号/缓存、实时 Push、异步 PostgreSQL、读穿、撤回/已读/成员边界与双 Gateway；验证：测试使用真实 NATS/Redis/PG/Files/Identity/Mock-free 依赖并全部通过，证据绑定 revision。
- [ ] 12.2 执行故障注入矩阵（≥10 次/故障、并发按 1/5/10）：NATS/stream 不可用/满、PubAck 丢失、Redis 不可用/序号键缺失、三类 Worker 在受理/发布/提交/ACL 边界崩溃重启、PostgreSQL 重启、旧 Outbox/Router 不运行、房间解散/权限撤销并发、Files reserve/verify 失败；验证：每项记录失败分母与恢复结果，有效已接受消息在保留范围内最终持久化、无重复可见消息/序号，fail-closed 场景未越权/未静默丢。
- [ ] 12.3 执行性能与规模采样：A/B 类 1/5/10 档每核心操作 ≥1000 有效样本、混合持续负载 ≥10 分钟，按 design.md 固定发送接受、在线接收、持久化延迟与规模层 50 并发/500 成员群/多 Worker 分片预算执行，并单独测量文件消息；验证：P50/P95/P99、成功率/失败分母、吞吐与资源报告完整，达到预算或明确 blocked/failed（不得以 A 代替 B、不得宣称未测容量）。
- [ ] 12.4 为新增/改变的运行时 SQL 收集真实 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 与代表性数据下的 P50/P95/P99/锁/连接证据，特别是幂等唯一键回查、房间锁/消息持久化、`room_events`、历史读穿涉及的 SQL；验证：每个 SQL 有计划和测量，无未批准大表 Seq Scan/无界排序/OFFSET，证据绑定数据规模与环境。
- [ ] 12.5 执行受影响的既有能力回归（G2 联系人/群/权限/置顶、Files/图片/群头像、Stickers、sync v4、BIGINT/无外键）、真实打包 Electron（发送/待发/推送/缺口/文件/Sticker/撤回/已读）、双 Gateway 与旧消息历史恢复；验证：既有最终验收范围经新测试复验通过，旧消息与旧同步历史不被破坏。
- [ ] 12.6 执行迁移与切换验证：使用旧消息/房间/同步数据、预置旧消息 Outbox 行和真实旧最终证据清单，播种序号、清理旧消息事件、启动新流水线并验证新旧历史与 500 成员群；验证：无旧新双写/重复序号/重复消息，旧消息仍同步可见，文件引用与成员边界不回归。
- [ ] 12.7 验证观测/告警/低基数日志与 DLQ 事务边界，确认无正文/凭据泄漏；验证：真实运行采集各阶段 pending/最老年龄/延迟/重试/DLQ/序号缺失/所有权冲突指标，触发并观察告警。
- [ ] 12.8 由未参与实现的新独立 Agent 按 `docs/engineering/openim-message-pipeline-acceptance-plan.md` 执行最终验收，结论只能 passed/failed/blocked，发现的问题修复后重跑相关项并保留完整失败分母；验证：报告绑定最终 revision、环境、脚本/命令/退出码/观察窗口与未测项，不能以其它通过项抵消失败；实现者不得自签最终通过。
- [ ] 12.9 整理最终交付：变更后代码/迁移/脚本、所有 OpenSpec 工件、验收计划与证据、已知限制/未测项；确认未提交、未推送、未归档、未切换分支、未执行生产部署或触碰其他项目容器；验证：交付清单和最终状态可复核。
