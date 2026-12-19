# OpenIM 内部消息事件格式切换与本地切换演练契约（任务 3.7）

> **单一最终版本说明（2026-12-18 用户指令）**：按用户要求，只保留当前唯一最终版本。本文件中关于 v1/v2/v3/v4 多协议/多版本、旧客户端拒绝或迁移、旧 token 重置、旧数据/旧消息兼容、双版本解码、回填和旧证据兼容的段落只作历史档案，不再作为实现或验收要求；相关旧版本代码/测试须在对应最终化任务中直接替换或删除。

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应 [tasks](../../openspec/changes/openim-im-parity/tasks.md) 3.7。

状态：**任务 3.7 的内部版本切换与隔离真实 NATS 本地演练完成**。当前源码中的内部消息事件生产者使用 `schema_version=2`，消费路径同时接受 `schema_version=1` 与 `2`。本轮没有切换 live 服务，没有重启 live NATS，没有数据库迁移，也没有完成最终独立验收。

- 实现：[message_pipeline.rs](../../syncwave-rust/services/collaboration/src/message_pipeline.rs)、[message_transfer.rs](../../syncwave-rust/services/collaboration/src/message_transfer.rs)、[message_persist.rs](../../syncwave-rust/services/collaboration/src/message_persist.rs)、[push.rs](../../syncwave-rust/services/realtime/src/push.rs)、[shard.rs](../../syncwave-rust/services/realtime/src/shard.rs)。
- 本地演练测试：[message_event_cutover_integration.rs](../../syncwave-rust/services/collaboration/tests/message_event_cutover_integration.rs)。
- 验证证据：[REPORT.md](evidence/openim-im-parity/phase3/20261218-event-cutover/REPORT.md)。

## 1. 版本语义与兼容边界

这里只给内部消息流水线 `MessageEnvelope<T>` 的 `schema_version` 加版本，不改旧 Collaboration Outbox 信封（独立 `schema_version=2`）、消息 DLQ 记录（`message_worker` 的 `schema_version=1` / Push 的 `dlq_version=1`）或客户端 WS 协议版本。请求指纹版本也是独立字段：`request_fingerprint_version` 的 v1/v2 与信封 `schema_version` 的 v1/v2 不是同一套编号。

| 内部消息信封 | 生产者 | 消费路径 | 本轮行为 |
|---|---|---|---|
| `schema_version=1` | 任务 3.3–3.6 已部署的旧生产者、以及升级窗口前排队的旧事件 | `message_transfer`、`message_persist`、`realtime-push` | 继续解码；旧 v1 在含这些字段的 accepted/created/ephemeral 事件中缺少 metadata/client_flags/request_fingerprint_version 时沿用既有默认与 v1 指纹公式；`message.updated` 按其固定结构处理 |
| `schema_version=2` | 本轮源码中的 `message_accept`、`message_transfer`、`message.updated`（撤回）生产者 | 同上 | 当前唯一生产版本；数据字段、Options、metadata、请求指纹语义与 3.3–3.6 的扩展字段一致，不新增未验证字段 |
| 其他版本 | — | 同上 | Collaboration 消费者 fail-closed 进入对应持久 DLQ；Push 按既有毒事件路径拒绝，不静默降级 |

实现方式：

- Collaboration 的 [`supported_message_schema_version`](../../syncwave-rust/services/collaboration/src/message_pipeline.rs) 和 Realtime Push 的 [同名常量/检查](../../syncwave-rust/services/realtime/src/shard.rs) 只接受 `1` 与 `2`。
- `decode_accepted`、`decode_created`、`parse_push_event` 都通过该检查处理版本，不再硬编码 `!= 1` 或 `== 1`。
- 3.3–3.6 已经把扩展字段作为 v1 内的向后可解码增量；本轮只切换信封版本，不改变这些字段的形状或校验。对承载这些扩展字段的 accepted/created/ephemeral 事件，新生产者显式写出 metadata、client_flags、request_fingerprint_version；`message.updated` 按其固定结构不携带这些字段。旧 v1 的缺省解码保留，避免升级窗口中的消息因缺新字段而丢失。版本检查之外，指纹、Options、内容和事件类型校验仍按原规则执行。
- 本轮没有新增运行时 schema 降级开关；切换依靠“消费者先具备双版本解码，再切生产者”的部署顺序。未知 schema 版本绝不降级处理。

## 2. 生产切换与回退顺序

**前置条件**：所有消费 `SYNCWAVE_MESSAGE_TO_REDIS`、`TO_PUSH`、`TO_PERSIST` 的新旧消息处理路径都要可观测，且发布/回退窗口内能检查各 stream 的 pending、consumer ack pending 与 DLQ。内部消息事件没有新的 PostgreSQL 迁移或 stream/consumer 拓扑变更。

### 2.1 切换顺序（先消费者，后生产者）

1. 先升级叶子消费者：`collaboration-msgpersist`（消费 `to_persist`）与 `realtime-push`（消费 `to_push`）。它们必须处于接受 v1/v2 的版本；不要先把消费者换成只接受 v2 的版本时继续保留只接受 v1 的旧事件来源。实际 live 升级还要满足 `realtime-push` 新帧的 Gateway/Web v5 前置（见 §4）。
2. 再升级 `collaboration-msgtransfer`：它接受 v1/v2 的 `message.accepted`，并开始发布 v2 的 `message.created`/`message.ephemeral`。叶子消费者已在步骤 1 可接住 v2。
3. 最后升级 `collaboration-server`：接受和撤回入口开始发布 v2 的 `message.accepted` 与 `message.updated`。此时 `collaboration-msgtransfer` 与 `realtime-push` 已能接住 v2。
4. 升级完成后，旧 v1 事件可以继续由新消费者处理；确认各 stream/consumer 无积压、DLQ 为空后再进入后续阶段。双版本解码生效时不要求先排空旧事件。

### 2.2 回退顺序（先生产者，后消费者）

回退不是简单逆序重启：旧 `msgtransfer` 只接受 v1，旧 `realtime-push`/`msgpersist` 只接受 v1，因此必须按下面的顺序逐段排空，且不能把仍会收到 v2 的路径提前降级。

1. 先降级 `collaboration-server`：停止产生新的 v2 `message.accepted` 与 `message.updated`。仍运行的新 `msgtransfer`/`realtime-push` 继续处理队列中的 v2。
2. 在 `to_redis` 的已接受事件排空、DLQ 无 v2 进入后，再降级 `collaboration-msgtransfer`；此后不再产生新的 v2 `message.created`/`message.ephemeral`。
3. 在 `to_push`/`to_persist` 的 v2 事件排空且 consumer ack pending 为零后，才可降级 `realtime-push`/`collaboration-msgpersist` 到只接受 v1 的旧版本。
4. 任何时刻只要旧消费者仍会拿到 v2 事件就不得降级；如果 v2 事件意外进入旧消费者，按该消费者的毒事件/DLQ 语义处理，不能当作 v1 成功。

上述顺序是部署/回滚契约；本轮只在隔离 NATS 和测试 shard 上演练，没有对 live 容器执行任何升级或回退。

## 3. 本地真实 NATS 切换演练

[message_event_cutover_integration.rs](../../syncwave-rust/services/collaboration/tests/message_event_cutover_integration.rs) 是 `integration` feature 下的 `#[ignore]` 测试，需要测试镜像中挂载真实 `nats-server` 二进制（本地证据使用从 live NATS 容器复制的 `nats-server: v2.11.17`，仅复制二进制，不停止/重启 live NATS）。测试启动自己的 `nats-server` 子进程，读取仓库 [nats.conf](../../syncwave-rust/deploy/compose/nats.conf) 并只改写监听端口与临时 JetStream `store_dir`；NATS 账户、用户、ACL 与 stream/consumer 名称沿用生产契约。数据库和 Redis 使用真实 live 依赖，测试只写入带唯一前缀的测试 room/message 并在结束后清理。

演练按阶段执行：

1. **旧队列积压（切换前）**：在真实 JetStream 中发布两个 `message.accepted` 的 v1 信封（一个带完整 metadata/指纹 v2，一个刻意缺少 metadata/client_flags/request_fingerprint_version 的旧形状），并在 `to_persist` 发布一个旧 transfer 的 v1 `message.created`；对应房间、成员、Redis 序号/预置 prepare 均为真实数据。
2. **真实 broker 中断与重启**：先以真实消费者取走两个 accepted 事件但不 ACK，确认首次 `delivered=1`；随后对隔离的 `nats-server` 进程执行真实停止与重启，重新连接后同一 durable consumer 取得相同两个事件，并断言重投 `delivered>=2`。
3. **新消费者接管旧积压**：在重启后的同一 broker 上启动真实 `message_transfer::run()` 与 `message_persist::run()`（测试进程内、测试专用 shard 16，配置 18 个 shard），它们接受 v1/v2 并把 v1 积压推进到 `to_push`/`to_persist` 和 PostgreSQL。
4. **切换后新事件**：在上述新消费者已运行后，向真实 `to_redis` 发布一个 v2 `message.accepted`；新 transfer 将其持久化为 v2 `message.created` 输出，新 persist 写入消息事实。
5. **数据对账**：核对 4 条测试消息（2 条旧 v1 accepted、1 条旧 v1 created、1 条新 v2 accepted）在 PostgreSQL、`message_search_tasks`、`room_events`、房间 `last_seq` 与 Redis 房间序号上各只有一份；检查 `to_push` 的 3 条 created 输出事件都是 v2，确认 `to_redis`、`to_push`、`to_persist`、DLQ 均无残留消息；结束断言 shard owner 释放、并清理测试 PostgreSQL/Redis 数据。

该演练的真实输入是 JetStream 中已接受的事件和真实 worker 生产输出；没有 mock、内存替身或固定成功结果。它不通过 HTTP 发送入口创建用户/房间，也不覆盖 `message.updated` 的 live 撤回生产与完整 HTTP 接受到持久化路径；3.8 负责旧规格/设计更新，3.9 负责完整的 v5 端到端矩阵。Push 消费侧另以 [push_ephemeral_gateway_e2e.rs](../../syncwave-rust/services/realtime/tests/push_ephemeral_gateway_e2e.rs) 在真实双 Gateway、真实 Redis/NATS/Identity/Collaboration 下使用 schema 2 内部事件重新验证（3.5 的旧 v1 E2E 证据保留为历史）。

## 4. 与 live 窗口和 v5 的关系

- 3.5 已经让 `realtime-push` 生成带 server metadata 的 v5 帧并让 Gateway 严格校验这些帧；旧 live Gateway/Web 尚不是这一新帧路径。因此本轮的内部 schema 2 源码不能在未完成 2.3/2.6 的 v5 客户端/Gateway 切换前直接部署到 live `realtime-push`。
- 同理，完整 v5 客户端、`/v1/sync` v5 和 live 消息窗口的端到端验收属于任务 2.3/2.6/2.8/3.9，不属于本任务。本任务只完成内部事件版本切换、双版本解码和隔离 NATS 演练。
- 3.8 负责更新 `im-openim-message-pipeline` 中被本任务及 3.3–3.6 扩展的规格/设计/验收；3.9 负责真实端到端与性能基线。本轮不改动这些旧规格文件，避免在 3.8 前偷偷改变旧验收口径。

## 5. 验证摘要

真实 NATS 重启演练、v1/v2 兼容、数据对账，以及相关单元/回归/真实 Gateway E2E 的命令、退出码与日志见 [任务 3.7 证据报告](evidence/openim-im-parity/phase3/20261218-event-cutover/REPORT.md)：

- 隔离的真实 `nats-server`：broker 重启 1 次，未确认消息重投 `delivered>=2`，4 条测试消息全部持久化且搜索任务/房间事件/房间序号/Redis 序号各一份，3 条 v2 created 输出，DLQ 为空。
- Collaboration 单元测试 53/53；Realtime 单元测试 76/76；3.4/3.6 真实回归各 1/1；Realtime v2 Gateway E2E 1/1。

## 6. 未完成/限制

- live 服务与 live NATS 未切换/未重启；本轮没有验证真实 live 上 `collaboration-msgtransfer`、`collaboration-msgpersist`、`realtime-push`、`collaboration-server` 的滚动升级和回退。
- 旧 live 消息处理路径在切换前只接受 schema 1；依赖 live 旧消费者的历史集成测试（例如任务 3.3 的 metadata 集成测试）不得在 live 切换前按“当前生产者已 v2”重跑。已切换为本地真实 worker 或测试 shard 的测试在本轮报告中列出。
- 真实 HTTP 接受/撤回生产入口与完整“HTTP 发送→to_redis→to_push/to_persist→PG”到客户端 v5 的端到端矩阵属于任务 3.9/8.17；本任务由源码常量与 consumer 测试验证版本切换，并通过真实 JetStream 接受边界演练覆盖格式切换。
- broker 演练采用真实进程的受控停止/重启（SIGTERM），没有覆盖断电式崩溃、NATS 集群故障转移或跨节点一致性；这些属于后续生产级故障验收范围。
- 本任务不新增数据库迁移，也不修改 Files、Notifications 或客户端帧字段。

## 7. 任务 3.9 补记

- 任务 3.9 已通过真实 `collaboration-server`/`collaboration-msgtransfer`/`collaboration-msgpersist`/`realtime-push`/双 `realtime-gateway` 与 live PostgreSQL/Redis/NATS/Identity/Files，覆盖 HTTP 接受→Redis 序号→JetStream（schema 2）→PostgreSQL→v5 WS `message.created`/`message.ephemeral` 的端到端路径，并保存 1/5/10 档 P50/P95/P99 基线（[任务 3.9 证据](evidence/openim-im-parity/phase3/20261218-v5-e2e/REPORT.md)）。这不改变本文件关于 live 未切换、完整 v5 客户端/同步仍待 2.3/2.6/2.8/8.17 的边界；任务 3.9 也记录了 64 KiB 控制字符内容超过 256 KiB NATS 流上限的 **blocked** 极端边界。
