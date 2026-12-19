# OpenIM 同构消息流水线验收计划（im-openim-message-pipeline）

> **单一最终版本说明（2026-12-18 用户指令）**：按用户要求，只保留当前唯一最终版本。本文件中关于 v1/v2/v3/v4 多协议/多版本、旧客户端拒绝或迁移、旧 token 重置、旧数据/旧消息兼容、双版本解码、回填和旧证据兼容的段落只作历史档案，不再作为实现或验收要求；相关旧版本代码/测试须在对应最终化任务中直接替换或删除。

日期：2026-12-17；对齐修订：2026-12-18（openim-im-parity 任务 3.8）；状态：**原计划 Apply 前冻结；按 v5、消息 Options/处置与内部事件切换对齐后仍未执行、尚未通过**。适用：[im-openim-message-pipeline proposal](../../openspec/changes/im-openim-message-pipeline/proposal.md)、[design](../../openspec/changes/im-openim-message-pipeline/design.md)、[tasks](../../openspec/changes/im-openim-message-pipeline/tasks.md) 与三个 capability spec。本计划是最终独立验收的基准；结果、证据目录和未验证项在实现、自测与独立验收后填写，未执行前不得写成通过。

> 任务 3.8 对齐说明：任务 3.1–3.7 与 openim-im-parity 2.x 扩展了 v5 WebSocket、消息 Options/metadata、请求指纹 v2、64 KiB 内容、临时/仅在线 ephemeral 路径和内部事件 schema v1/v2 双版本。本计划保留原队列接受、Redis 序号、JetStream 分阶段、异步 PostgreSQL、读穿、故障/性能/独立验收预算，并将客户端/同步场景更新为 v5；历史/持久消息的原断言保留，临时/仅在线消息的终点限定为 `message.ephemeral`，不能静默丢失。旧 v4 客户端/同步证据失效并不得替代 v5；映射见 [EVIDENCE-INVALIDATION](evidence/openim-im-parity/phase0/20261217/EVIDENCE-INVALIDATION.md) 与 [旧 design 扩展对齐](../../openspec/changes/im-openim-message-pipeline/design.md)。任务 3.1–3.7 的组件级证据只能作为当前实现/规格一致性检查，不能当作本计划的最终独立验收；完整 v5 客户端/同步与用户界面证据仍由 openim-im-parity 2.x/11.x/3.9/12.10 承担。

依据：[验收标准](acceptance-standard.md)、[开发规范](development-standards.md)、[既有最终验收计划](wechat-im-parity-acceptance-plan.md)、[既有最终验收报告](evidence/wechat-im-parity/final/20261217-final/REPORT.md)、[环境注记](../refactor/wechat-im-parity/research/08-environment-notes.md)、[OpenIM 源码复核](../refactor/message-delivery-oss-source-review.md) 及当前冻结的 OpenSpec 规格。

## 1. 范围、非目标与前置

**验收范围**：新消息发送接受（HTTP/WS v5）、Redis 幂等与 PostgreSQL 永久幂等回查、只读权限快照与 metadata/@/Options 校验、请求指纹 v1/v2、Files/Sticker 前置校验、Redis 房间序号/缓存、NATS JetStream 三个持久阶段与按房间分片、独立 Push 在线投递（含 v5 `message.created`/`message.updated`/`message.ephemeral`）、异步 PostgreSQL 持久化与 metadata/11 Options/搜索任务意图、历史/`after_seq` 与文件/Sticker/Files 验证读穿、撤回/已读/成员 `join_seq` 适配、内部消息事件 schema v1/v2 双版本与切换、WS v5 与 Web/Electron 客户端恢复、旧消息 Outbox/Router 退役及切换、真实依赖下的故障/性能/迁移/安全/独立验收。临时/仅在线消息只验证其 `message.ephemeral` 在线终点、无序号/无持久化/无历史事实；历史/持久消息继续承担既有最终持久化与恢复要求。

**明确非目标**：离线推送/APNs/FCM（由 openim-im-parity 9.x 的 Notifications 任务扩展）、消息编辑、Social/RTC、生产级多地域或 HA 部署、Kafka 式自动分片再均衡、参考 Web 从 HTTP 接受入口改为 WebSocket 发送。新消息内容类型、搜索投影/URL、流式终态/UI 由 openim-im-parity 8.x/11.x 后续任务定义并验收；本计划不把这些尚未实现的能力当作已完成。若实现或验收需要扩展这些内容，先更新 OpenSpec 对应 change 并取得明确授权，不在报告中偷偷宣称已实现。

**前置**：

1. 实现、迁移/脚本、配置示例、OpenSpec 工件与文档完成并冻结；`openspec validate --strict` 通过（至少覆盖本 change 与 openim-im-parity 的受影响工件）；源码/二进制/运行容器 revision 绑定。任务 3.8 的旧 spec/design/acceptance 对齐需包含 v5、消息 Options/ephemeral、内部事件 schema v1/v2，且不删除旧断言。
2. 真实 PostgreSQL、Redis（AOF）、NATS JetStream、Identity、Collaboration、Files、MinIO、双 Gateway、`collaboration-msgtransfer`、`realtime-push`、`collaboration-msgpersist` 与（迁移验证时）旧 Outbox/Router 数据可运行；旧 Router 在最终验收运行态必须退役，旧消息 Outbox 不得继续产生；v5 Gateway/Web/客户端和 `/v1/sync` v5 的受影响实现完成并由 openim-im-parity 对应任务验证。
3. 冻结数据/环境基线：使用当前真实项目数据及本计划要求的 seed；基线采集时（2026-12-17）已有 Collaboration `messages=80,128`、`rooms=9,007`、`room_members=68,099`，Identity `users=4,624`。验收数据不得小于该基线；新增 seed 必须记录生成脚本、计数、校验和与原始数据归属。不得清理/覆盖用户旧数据。
4. 所有操作限定于当前项目 `syncwave-s1-*` 容器/卷/网络及本项目真实数据，不触碰 `family-office-*`、`ai-content-*`、DocServer、其它项目端口/卷/容器。严禁 `docker compose down -v`。
5. 最终验收前不提交、不推送、不归档、不切换分支、不进行生产/发布操作。

## 2. 真实依赖、证据与独立验收规则

- 真实依赖：所有核心验证使用真实 PostgreSQL 17、Redis 7（含项目 AOF 配置与 ACL）、NATS 2.11 JetStream、MinIO/Files、Identity、Collaboration、双 Gateway 与真实打包 Electron；禁止 SQLite、mock、内存替身、固定 HTTP 成功、只改断言求绿。单元/契约测试可以存在，但不能替代真实验收。
- 证据目录：`docs/engineering/evidence/im-openim-message-pipeline/<attempt>/`；每份报告列出 revision/工作树指纹、镜像 digest、容器及 `/proc/1/exe` 与 `/target/debug/<bin>` SHA-256、seed、命令、退出码、观察窗口、独立 PG/Redis/NATS 查询、失败/取消/超时分母、资源采样与限制。证据不得包含密码、token、DSN、文件正文或敏感内容。
- 当前组件级证据（openim-im-parity，不能替代本计划最终验收）：任务 3.1 schema/0008、3.2 Options 矩阵、3.3 metadata/指纹、3.4 dispatch、3.5 Push/E2E、3.6 persist、3.7 event cutover；v5 协议契约/握手证据见 phase1 与 [WS v5 契约](openim-ws-v5-protocol-contract.md)。这些证据的纳入范围以各报告的限制和本次对齐为准。
- 验证分层：`ACC/OPT/SEQ/EPHEM/EVT/PUSH/PERSIST/READ/CLIENT/MIG/OPS/FAIL/SQL/REG` 中每个代码至少对应可执行测试/脚本或真实运行步骤；`PERF-*` 和 `IND-01` 是独立验收层。每个失败项保留原始失败证据，不以其它通过项抵消。
- 最终独立验收由未参与实现、实现者自测组织或自测设计的新 Agent 执行，按本计划重跑关键真实子集/完成全量验证，结论只能是 `passed` / `failed` / `blocked`。实现者不得自签最终通过；通过不自动授权提交/推送/归档/发布。
- 本计划冻结后只能提高覆盖/预算；如需降低、替换或跳过任一必需项，必须先修改本计划并取得明确授权并记录原因。旧消息链的最终验收证据对本变更无效，旧非消息证据只能作历史/背景，不能作为本变更最终通过依据。

## 3. 需求验证映射

每行映射到第 4 节的可执行场景代码；所有代码必须至少执行一次，涉及的失败分母见第 5 节。表内 Requirement 标题与对齐后的三个 capability spec 的 `### Requirement:` 标题逐字对应；任务 3.8 的证据脚本会核对标题和场景代码映射，避免更新规格时遗漏。

### 3.1 message-delivery-pipeline

| Requirement | 验证场景 |
|---|---|
| 发送确认只代表消息进入持久队列 | ACC-01、ACC-02、ACC-06、EPHEM-01、PERF-A、PERF-B |
| 发送幂等与请求指纹 | ACC-03、OPT-01、FAIL-01 |
| 服务端 Options 分类与持久/临时处置 | OPT-01、EPHEM-01、SEQ-02、PERSIST-03、PUSH-04 |
| 三阶段持久流水线与房间有序性 | SEQ-01、SEQ-02、SEQ-03、EPHEM-01、FAIL-01、PERF-B |
| Redis 序号分配、播种与不倒退 | SEQ-01、OPS-01、MIG-01、FAIL-01 |
| 序号阶段的缓存写入与下游分叉 | SEQ-02、EPHEM-01、OPT-01、FAIL-01 |
| 内部消息事件格式版本与双版本解码 | EVT-01、FAIL-01、OPS-02 |
| Push 在线投递与成员版本约束 | PUSH-01、PUSH-02、PUSH-03、PUSH-04、OPT-01、PERF-B |
| 异步 PostgreSQL 持久化与同步状态 | PERSIST-01、PERSIST-02、PERSIST-03、READ-05 |
| 持久可靠性、重试与毒消息边界 | SEQ-02、PUSH-03、PERSIST-02、EPHEM-01、FAIL-01、OPS-02 |
| 分片消费者的独占与扩容边界 | SEQ-03、OPS-01、PERF-S、FAIL-01 |

### 3.2 message-client-contract

| Requirement | 验证场景 |
|---|---|
| WebSocket 协议 v5 与消息接受入口 | CLIENT-01、CLIENT-02、ACC-01 |
| v5 发送 metadata、服务端 Options 与幂等 | OPT-01、CLIENT-05、ACC-03、ACC-04 |
| 待发记录、核对与重试 | CLIENT-02、CLIENT-04、CLIENT-06 |
| v5 消息帧、幂等合并与顺序 | CLIENT-03、PUSH-02、PUSH-04、READ-01 |
| 序号缺口检测与恢复 | CLIENT-03、READ-01、READ-05 |
| 同步与历史中的待发核对 | CLIENT-03、CLIENT-04、READ-05 |
| 已读回执与撤回兼容 | READ-03、READ-04、CLIENT-04 |
| 协议升级与本地待发状态兼容 | CLIENT-04、CLIENT-01 |
| 临时/仅在线消息的客户端边界 | CLIENT-06、PUSH-04、EPHEM-01 |

### 3.3 message-feature-integration

| Requirement | 验证场景 |
|---|---|
| 入队前权限快照与并发线性化 | ACC-04、OPT-01、PUSH-01、FAIL-01 |
| 文件与表情消息的异步引用生命周期 | ACC-05、READ-02、PERF-F、REG-01 |
| 撤回的同步状态与通知兼容 | READ-03、READ-05 |
| 已读回执以 Redis 当前序号为合法上界 | READ-04、CLIENT-04 |
| 房间序号初始化与成员 join_seq 可见性 | SEQ-01、READ-04、MIG-01 |
| 消息读取的 Redis/PG 读穿与游标兼容 | READ-01、READ-05、FAIL-01 |
| 旧消息 Outbox/Router 退役与切换清理 | MIG-01、MIG-02、REG-01 |
| 既有非消息能力回归保持 | REG-01、SQL-01 |

文件、图片与 Sticker 消息在临时/仅在线处置下的完整 Files 预留→确认/释放与读穿生命周期不在本 change 当前已完成范围内；本计划的 ACC-05/READ-02 只覆盖历史/持久文件与表情消息，临时文件生命周期由 openim-im-parity 8.1/8.2/10.5 另行验收。

## 4. 可执行验收场景清单

### 4.1 接受、幂等、权限、Options 与内容

- `ACC-01` v5 HTTP 与 WS `message.send` 合法文本消息：真实 NATS 接受后返回 accepted；确认不含 `room_seq`、无 `message.persisted`；ACK 时 PG 可以还没有该消息；对历史/持久与临时/仅在线分类分别记录后续终点（created 或 ephemeral）。记录 HTTP/WS 两入口的同契约结果。
- `ACC-02` NATS/stream 缺失、不可用、满、无 ACL：不返回接受成功、不写 PG 消息/Outbox、不产生已接受状态；同键重试可恢复且不重复。
- `ACC-03` 幂等：同键同指纹重试、不同内容/metadata/有效选项冲突、v1 旧记录/旧行与 v2 新指纹兼容、`claimed/ready/accepted` 领取与接管、并发同键竞态、Redis accepted/idem 被清理或过期后的 PostgreSQL 唯一键回查；同键重试不再次 Files reserve、不产生第二消息/第二序号/重复推送。
- `ACC-04` 入队前权限与并发：非 active 房间/非成员/错误 epoch/个人禁言/全员禁言/好友门禁/Sticker 发送资格/文件资格/metadata/@/11 Options 非法/超过当前 64 KiB 内容上限在入队前拒绝；客户端伪造服务端 Options/sender_platform 被拒绝；发送请求在只读快照下不占用房间写锁；发送与移除/禁言/退群/好友解除并发按新线性化点得到合法结果；已接受消息不因后续撤销回滚；重复 accepted 请求不重新校验。
- `ACC-05` 历史/持久文件类消息：预生成 message_id、Files 预留、预留失败不发布、文件内容只含 file ID/无元数据复制；文件消息 push 早于 PG 确认时授权读穿；Files Worker 对账不提前释放已接受未持久化引用；临时文件消息生命周期不在此场景冒充完成，见上方边界。
- `ACC-06` 发送热路径：无房间行锁、无 PG 消息/房间事件/消息 Outbox 写入；只读权限与 PG 幂等查询存在；只有 JetStream PubAck 后才 accepted；trace/指标/日志不含正文/秘密。
- `OPT-01` Options/metadata/指纹矩阵：真实/可执行矩阵覆盖 24 个用户组合与 8 个通知策略；服务端按内容种类、允许客户端 metadata 与私聊/通知策略重算完整 11 键 Options；客户端只可提交允许字段、不能覆盖 Options；缺键语义、Typing/Stream 约束、非法组合与非法 @ 在入队前拒绝；v2 指纹覆盖 metadata/选项，v1 旧行仍兼容；`message.created`/`message.ephemeral` 的服务端 metadata 与分类一致。最终 v5 真实入口的下游联调由 3.9/8.17 补齐，单元矩阵不能替代。

### 4.2 序号、持久队列、分片、Push 与临时消息

- `SEQ-01` 历史/持久消息的 Redis 序号：旧房间播种、新房间初始化、并发分配唯一严格递增、序号键缺失/错误/Redis 不可用时 fail-closed 不重用/不清零；撤销与重放不倒退；临时消息不分配/不读写序号。
- `SEQ-02` 历史/持久序号阶段：prepare 复用、缓存与 message_id 索引、Redis 更新→toPush→toPersist→双 PubAck→输入 ACK；下游失败/Worker 在分配后或发布后崩溃/输入 ACK 丢失时的重试、幂等、无重号、无漏消息、不提前确认同分片后序；确认先推后持久化顺序。
- `EPHEM-01` 临时/仅在线调度：被服务端 Options 分类为 ephemeral 的 accepted 不分配 `room_seq`、不写序号/prepare/cache、不发布 `to_persist`，只向 `to_push` 发布 `message.ephemeral`；发布失败重试、同 message_id 幂等、accepted marker 清理后确认；不产生历史/搜索/未读/PostgreSQL 行。
- `EVT-01` 内部事件版本与切换：真实 NATS/WorkQueue 下同时处理任务 3.4–3.6 形态的 v1 accepted/created 与任务 3.7 后的 v2 accepted/created/ephemeral；未知版本 fail-closed 到 DLQ/毒事件；消费者先升级后生产者的切换及真实 broker 停止/重启、未确认重投和数据对账通过，无已接受历史/持久消息丢失。
- `SEQ-03` 分片与所有权：确定性房间 hash、每分片唯一 durable consumer、WorkQueue/Discard New、`max_ack_pending=1`、一个活跃所有者；多 Worker 不相交分片/所有权登记/租约丢失停止拉取/配置冲突可见；同房间跨分片/跨 Worker 顺序不破。
- `PUSH-01` 成员约束：历史/持久 active membership、ACL version 门槛、`room_seq > join_seq`、移除/退出/重入/新增成员、5 秒最大陈旧缓存、快照/版本/租约失败 fail-closed；临时消息只按当前 active 成员、无序号 join 过滤；不以数据库直读绕过版本。
- `PUSH-02` 历史/持久在线投递与帧：在线/离线、多设备、双 Gateway/节点、批量租约、targets 去重；v5 `message.created`/`message.updated`、event_id、created 含 metadata 且无 change_cursor、updated 含 change_cursor；Sender 也在合法目标；无业务库。
- `PUSH-04` 临时消息在线投递与帧：v5 `message.ephemeral` 只发给当前 active 成员的在线目标；data 含 message_id/room_id/sender_id/client_msg_id/content_type/content/created_at/room_acl_version/metadata，不含 `room_seq`/`message_version`/`change_cursor`；metadata/Options 与事件类型一致、`is_sender_sync=false` 排除发送者、Typing 强制 ephemeral、stream 不得 ephemeral；无历史/同步回退且不伪造持久事实。
- `PUSH-03` Push 失败边界：成员/租约依赖失败、Core NATS 发布失败、超限重试/毒事件/DLQ；确认/重试后不把推送成功当消息持久化成功；历史/持久消息同步/历史可恢复，临时消息不承诺历史恢复。
- `OPS-02` 观测与运维：接受/阶段/consumer pending、ack pending、重投/最老年龄、Options 分类/临时终点、内部事件版本/未知版本、Redis 失败、Push 失败、持久化延迟/锁/冲突、DLQ、所有权冲突指标；低基数日志；DLQ 有持久失败记录和受控重放流程。

### 4.3 PG 持久化、读穿与兼容

- `PERSIST-01` 历史/持久持久化：按分片有序、房间锁、消息与幂等身份、room_seq 连续、`messages` 扩展到 metadata/Options/指纹列、64 KiB 内容上限、`message_search_tasks` 意图、房间摘要、`room_events`、发送者已读、文件引用确认或释放；无 `message.created`/`message.updated` Outbox；事务内无外部网络；提交后才确认。
- `PERSIST-02` 持久化故障：PG 不可用、提交后 ACK 丢失、重放、缺号、同键/同序号冲突、房间解散/失效、Redis 清理竞态/CAS；无重复持久化、无跳号、无文件泄漏；toRedis/cache 在提交后清理。
- `PERSIST-03` 非历史/错误路由：非历史/非持久 Options、`is_history != is_persistent`、未知 schema/类型被错误路由到 `to_persist` 时在写任何消息/任务/房间/Outbox 行前写入持久 DLQ 并确认；缺少当前字段、未知 schema 或未知类型的非当前事件按同一校验 fail-closed，不保留旧事件兼容默认。
- `READ-01` 历史/持久历史读穿：未持久化 Redis 缓存与 PG 合并、分页/limit/has_more、join_seq/权限过滤、去重、`change_token` 形状；历史/持久已接受但未持久化可读；临时消息不进入；Redis 或序号键缺失时 fail-closed 不冒充完整。
- `READ-02` 按 ID 授权读穿：历史/持久文件授权、Sticker 来源、Files `/file-references/verify` 对已接受未持久化消息的一致结果；不可见/撤回/已释放不误放行；依赖不可用安全拒绝且不提前释放；临时文件生命周期不在此冒充完成。
- `READ-03` 撤回：同步 PG 状态/版本/`room_events`/文件释放，提交后直接发布 v5 `message.updated` 到 toPush（不写 message.updated Outbox）；未持久化时返回可重试错误；重复撤回幂等；发布失败不回滚、由 v5 同步恢复；临时消息不适用。
- `READ-04` 已读/成员边界：历史/持久 `update_read` 上界取 Redis 当前序号、单调/越界/成员 epoch 校验；新房间序号初始化、成员加入/重入 `join_seq` 取 Redis 当前值；临时消息不改变已读/join 边界；后补/在途历史消息的可见性按新线性化点。
- `READ-05` v5 同步：`/v1/sync` v5 控制/目录/`after_change` 形状、当前最终 token 与非当前/无效 token 的 fail-closed 行为、分页、PG 持久化后才出现在同步，推送/读穿/同步/历史合并与重试收敛；旧消息历史保持可读；临时消息不进入同步。
- `MIG-01` 序号播种与切换清理：旧发送停写、`collaboration-message-seq-init` 从 PG 最大值播种（幂等、缺失/低位键检测）、旧消息 Outbox 行显式清理/归档、旧消息仍可从 PG 同步恢复、旧 Router/consumer 退役、无新旧双写。
- `MIG-02` 当前最终版本切换/回退演练：当前 v5 客户端/服务端与最终事件链路整体启用或停用，不保留旧版本混跑；历史已归档数据只按当前 schema 读取，消息/群/同步/文件引用保持；回退须先排空当前持久化队列并确认 PG 后再恢复到当前最终 schema 的受控快照；操作/失败/未决项有记录。
- `CLIENT-01` v5 协议与入口：服务端 v5 子协议/帧/节点投递、`message.accepted`、移除 `message.persisted`、created 含 metadata 且不含 change_cursor、updated 含 change_cursor、ephemeral 帧形状、非当前版本与混合版本的统一输入拒绝（不保留旧版本专用向量）；真实 Gateway 与 HTTP 入口。
- `CLIENT-02` 客户端历史/持久发送与待发：HTTP/WS accepted 响应、无 room_seq 的待发 `acked`、官方 created 先到/ACK 先到、ACK 丢失/重复、未知/永久失败分类、同键重试、待发仅由官方历史/持久消息核对移除。
- `CLIENT-03` 客户端帧/恢复：v5 解析、幂等合并、乱序/迟到帧、`room_seq` 缺口检测（仅历史/持久）、`after_seq` 读穿补齐、范围/失败重试、v5 同步与历史/待发核对；不得永久跳过；ephemeral 无序号不参与。
- `CLIENT-04` 真实打包 Electron：v5 握手/重连、发送、待发核对、文件/Sticker/撤回/已读、消息缺口与历史恢复、当前本地待发 ACK/非法或缺失 contentType 记录的 fail-closed 恢复、临时/仅在线呈现边界；真实 UI/无障碍/安全边界回归。
- `CLIENT-05` v5 发送 metadata 与 Options：真实 `message.send` 的允许 metadata 字段、服务端重算/返回完整 11 键 options、客户端伪造服务端字段/非法 metadata/设置被拒绝、当前 v2 指纹冲突与当前最终消息记录一致；与 Gateway/接受入口和后续 events 一致。
- `CLIENT-06` 客户端临时/仅在线边界：`message.ephemeral` 不进入历史/搜索/未读/连续序号；`is_sender_sync=false` 不假设发送者收到；Typing/仅在线发送不等待 `message.created`/同步/历史作为持久结果；断线漏帧不补造成历史；不保留不可核对的永久待发。
- `REG-01` 既有能力回归：G2 联系人/好友/群/角色/禁言/置顶、Files/群头像、Stickers、sync v5、BIGINT/无外键、旧消息历史、真实 Electron；此变更不得破坏非消息能力。

### 4.4 运维、安全与独立性

- `OPS-01` NATS/Redis 基础设施：新 stream/consumer/用户/ACL、WorkQueue/Discard New、拒绝任意 stream 创建/消费、Redis 新用户/AOF/key 隔离与恢复、分片所有权、服务启动校验、旧 consumer 退役；凭据不打印、服务不得隐式创建 stream；不因 v5/Options 扩展改变 stream/consumer 拓扑。
- `FAIL-01` 故障矩阵：每类至少 10 次真实注入，并发按 1/5/10 档：NATS/stream 不可用/满、PubAck 丢失、Redis 不可用/序号键缺失/重启、三类 Worker 在受理/发布/提交/所有权及临时 ephemeral 分支的崩溃重启、PostgreSQL 停止/恢复、未知内部事件版本/Options 毒输入、成员/权限/房间解散竞态、Files reserve/verify 失败、旧 Outbox 清理/旧 Router 退役、DLQ/重放；有效历史/持久消息在保留范围内最终持久化，已接受临时消息到达在线终点或有界 DLQ，无重复可见消息/序号，权限/所有权 fail-closed。
- `PERF-A` A 类独立房间：1/5/10 持续并发，文本发送接受、在线接收与持久化完成延迟按第 5 节预算；文件消息发送接受单独测量；含当前最大 64 KiB 内容与 metadata 的编码/NATS 边界测量。
- `PERF-B` B 类单热房间：500 成员群、500 个不同真实成员各 1 台真实在线 WS 设备分布双 Gateway，1/5/10 发送者；按第 5 节预算；所有 500 目标真实接收，不以模拟帧/离线目标替代；含 Options 过滤与 ephemeral 目标场景。
- `PERF-F` 文件消息性能：单独测量历史/持久文件类消息在 1/5/10 档的发送接受（含 Files 预留）P50/P95/P99、成功/失败分母、吞吐与资源；文件发送接受预算按第 5 节，不得用文本数据替代，文件引用确认/读穿延迟单独报告；临时文件/Sticker 的完整生命周期不在此场景中冒充完成。
- `PERF-S` 规模层：50 个持续并发发送者、500 成员群/500 在线设备、多 Worker/分片，按冻结的持续注入速率运行并报告实际；不得以 A 类结果替代，不据未测结果宣称生产容量。
- `SQL-01` 运行时 SQL：对新/改 SQL（发送幂等唯一键回查、房间锁/消息插入/房间事件、metadata/Options/指纹列、`message_search_tasks` upsert、读穿所需的 SQL）在冻结代表性数据集上采集真实 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`、P50/P95/P99、锁/连接/慢查询；记录实际数据计数与无未批准 Seq Scan/无界排序/OFFSET。若实现无新 SQL，则记录受影响查询清单与不变依据。
- `IND-01` 最终独立验收：未参与实现的新 Agent 执行本计划，独立连接核对 DB/Redis/NATS/进程/浏览器/Electron，报告失败分母、复用边界、未验证项与结论。

## 5. 性能、并发与验收预算

**负载定义**：并发档为 1/5/10 个持续发送者（工具/真实 WS/HTTP 客户端）；每档核心场景 ≥1000 个有效样本并保留 10 分钟以上混合持续负载。A 类使用独立房间/发送者/接收者；B 类使用一个 500 成员群，500 个不同成员各 1 台真实在线 WS 设备，分布在两个 Gateway；PERF-S 的注入速率在首轮基线记录后固定在验收报告，不得静默降低并发数或在线目标数。文件消息发送接受单独成组（含 Files reserve），不混入文本数据；v5/Options/metadata/ephemeral 场景不得降低原有关键路径并发或目标数。

**硬预算（除非明确授权改为更高，不得降低）**：

| 指标 | A 类 | B 类 |
|---|---|---|
| 发送接受（HTTP/WS 文本）P99 | **<100ms**，目标 ≤50ms，1/5/10 档 | **<100ms**，目标 ≤50ms，1/5/10 档 |
| 发送接受（文件类）P99 | **<100ms**，目标 ≤50ms，单独报告；含 Files 预留 | 不强制 B 类，另记录；不得用文本替代 |
| 在线接收（接受成功→接收者真实 WS）P99 | **≤500ms**，目标 ≤200ms，1/5/10 档 | **≤2s**，目标 ≤1s；按每消息最后接收者及逐接收者分别报告，1/5/10 档 |
| 持久化完成（接受→PG 提交）P99 | **≤2s**，1/5/10 档 | **≤2s**，1/5/10 档 |

- 接受成功后的在线接收/持久化可能尚未完成；性能报告必须分别测量，不得把队列 ACK 当最终持久化/投递时间。所有延迟报告 P50/P95/P99、成功率、错误/超时/取消/失败分母、样本数与观察窗口；失败项不得仅以通过项平均值掩盖。
- 规模层 PERF-S 必须验证无丢失、无重复可见消息/序号、房间内与跨 Worker 顺序、无 ACK 假成功、所有 500 目标真实接收；报告实际吞吐/延迟/失败分母/资源。不得把 50 并发或 500 成员群的未测结果当生产容量。
- 功能复验：每个核心场景至少 100 次真实调用；故障注入每类至少 10 次、竞态按 1/5/10 档；所有数字包含失败/取消分母。竞态结果必须符合新冻结线性化点（入队前只读权限快照 + Redis 序号顺序）；v5/Options/ephemeral 扩展不降低上述预算。
- 边界测量：当前 64 KiB 内容加 server metadata/JSON 编码的最大内部事件/客户端帧必须单独测量，确认 256 KiB NATS `max_message_size`、512 KiB 客户端帧上限和推送/持久化路径不静默截断；不满足时按实际边界报告或 blocked，不得省略。
- 资源/恢复：记录 CPU/RSS、PG 连接/池/锁/等待、Redis 内存/命令、JetStream pending/ack pending/投递次数、队列最老年龄、Node/WS 队列与重连数、DLQ/重放计数；压力后记录回落/残留队列并解释。无内存/kv/stream 无界增长。
- 对先前旧最终验收的 A/B 结果只作历史对照，不作为新链通过依据；本变更不宣称生产级别容量或 SLA，容量结论只来自本次真实测量。

## 6. 执行顺序、证据与退出条件

1. 实现者完成本 change 的剩余服务端 tasks 与 openim-im-parity 中被 3.8 对齐的 v5/Options/客户端/同步任务；旧的纯 v4 任务保留历史，不标记为 v5 通过。lead 更新 OpenSpec tasks 状态，确认工件/文档/代码/测试一致。
2. 冻结最终工作树与运行态：记录 revision、未提交/未跟踪文件清单与 SHA-256、bin/revision、固定 Rust 镜像 digest、容器 `/proc/1/exe` 与二进制哈希、seed、版本/端口/网络、旧消息 Outbox/Router 退役状态；验收/性能期间不得继续改代码或覆盖被验收的 `/target` 二进制。
3. 新独立 Agent 按第 3–5 节重跑/验证，独立读取真实 PG/Redis/NATS/MinIO/HTTP/WS/Electron 终态；所有失败/未测项必须写明；不能用旧证据或实现者自测替代。
4. 最终报告必须列出：范围、版本/环境/seed、每项 requirement 的映射与结果（含 v5/Options/ephemeral/事件版本）、失败/取消分母、性能分布、故障恢复、SQL EXPLAIN、客户端/Electron 截图/自动化结果、已知限制/未测项、复用/失效证据说明、独立结论与签名。结论仅 `passed` / `failed` / `blocked`；任一必需项失败/阻塞不得被其他通过项抵消。
5. 通过后仍不自动授权提交/推送/归档/切换分支/生产部署；这些动作按用户后续明确授权执行。验收文档与最终证据更新后，由用户审核。

## 7. 任务 3.8 对齐记录与组件证据

- 原名称为 v4 的客户端/同步场景（CLIENT-01–04、ACC-01、PUSH-02、READ-05、MIG-02、REG-01 等）已按 v5 重写；原 v4 断言保留在旧 proposal/tasks、[EVIDENCE-INVALIDATION](evidence/openim-im-parity/phase0/20261217/EVIDENCE-INVALIDATION.md)、旧 design 扩展对齐与任务 3.8 的旧/新差异证据中，不是静默删除。旧 v4 通过结果不能用于 v5。
- 需求标题与验证场景的对应关系在 [任务 3.8 证据报告](evidence/openim-im-parity/phase3/20261218-spec-alignment/REPORT.md) 中校验；该报告同时包含旧版本差异和规格/实现测试一致性检查，但不代替本计划的最终独立验收。
- 组件级证据索引（仅表示截至任务 3.7 的已实现/自测）：3.1 [schema](evidence/openim-im-parity/phase3/20261217/REPORT.md)、3.2 [Options](evidence/openim-im-parity/phase3/20261217-options/REPORT.md)、3.3 [metadata/指纹](evidence/openim-im-parity/phase3/20261218-metadata-acceptance/REPORT.md)、3.4 [dispatch](evidence/openim-im-parity/phase3/20261218-dispatch/REPORT.md)、3.5 [Push/E2E](evidence/openim-im-parity/phase3/20261218-push-ephemeral/REPORT.md)、3.6 [persist](evidence/openim-im-parity/phase3/20261218-msgpersist/REPORT.md)、3.7 [event cutover](evidence/openim-im-parity/phase3/20261218-event-cutover/REPORT.md)、[WS v5 契约](openim-ws-v5-protocol-contract.md) 与 [phase1 Gateway v5](evidence/openim-im-parity/phase1/20261217-ws-v5-gateway/REPORT.md)。
- 仍未完成：完整 v5 客户端与 Web/Electron（openim-im-parity 2.4/2.5 的最终同步片段与 11.x；2.3/2.6/2.7 已完成发送/解析与协议/同步测试清理，2.8 的跨进程 WebSocket 协议测试已完成，但不等于完整客户端/UI）、完整 v5 端到端与性能（3.9/12.10）、搜索投影/API/流式/新内容类型（8.x/10.5）、live 服务/NATS 切换、本计划最终独立验收。文件类临时消息、离线通知、presence 与 stream 均有明确后续 owner，不能从本对齐报告推断为已完成。
- 既有 [room_message_integration.rs](../../syncwave-rust/services/collaboration/tests/room_message_integration.rs) 与 [files_integration.rs](../../syncwave-rust/services/collaboration/tests/files_integration.rs) 等旧 Rust 集成用例仍包含旧同步 ACK/`room_seq` 期望，本轮未修改测试代码，它们不得作为当前异步主链/v5 规格的通过证据；后续 3.9 与旧 change 对应任务必须显式改写这些断言并保留可追溯差异，不能删除测试求绿。任务 3.3 的 [message_metadata_integration.rs](../../syncwave-rust/services/collaboration/tests/message_metadata_integration.rs) 也依赖 live 旧消费者，不能按当前 producer v2 在 live 切换前重跑。
