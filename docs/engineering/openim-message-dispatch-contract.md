# OpenIM 消息处置分发与内部 ephemeral 事件契约（任务 3.4）

> **单一最终版本说明（2026-12-18 用户指令）**：按用户要求，只保留当前唯一最终版本。本文件中关于 v1/v2/v3/v4 多协议/多版本、旧客户端拒绝或迁移、旧 token 重置、旧数据/旧消息兼容、双版本解码、回填和旧证据兼容的段落只作历史档案，不再作为实现或验收要求；相关旧版本代码/测试须在对应最终化任务中直接替换或删除。

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应 [tasks](../../openspec/changes/openim-im-parity/tasks.md) 3.4。Options 定义与四桶分类以 [Options 契约](openim-message-options-disposition-contract.md) 为准；v5 客户端帧以 [WS v5 契约](openim-ws-v5-protocol-contract.md) 为准；请求指纹和 metadata 以 [指纹 v2 契约](openim-message-fingerprint-v2-contract.md) 为准。

状态：**任务 3.4 完成**。内部 `message.accepted` 的 Options 现在决定 `to_redis` 走历史/持久路径还是临时/仅在线路径；真实 JetStream、Redis、PostgreSQL 和真实 `message_transfer` worker 代码的测试见 [任务 3.4 证据](evidence/openim-im-parity/phase3/20261218-dispatch/REPORT.md)。`message.ephemeral` 的在线消费/帧生成由任务 3.5/2.3 接入；本任务没有把 live msgtransfer 切换到新代码，避免在旧 `realtime-push` 仍运行时把临时消息放入其 DLQ。

## 1. 分类与前置不变量

`to_redis` 在解码/验证 `message.accepted` 后读取服务端生成的 `data.metadata.options`（不是客户端输入）。当前允许的 OpenIM 组合保持 `is_history == is_persistent`；消费者必须拒绝不一致的值（写持久 DLQ，不分配序号、不创建缓存、不发布下游事件）。分类仍以 [Options 契约](openim-message-options-disposition-contract.md) 的四桶规则为唯一规则：

| 桶 | 处理器路径 | Redis 序号/缓存 | `to_push` | `to_persist` |
|---|---|---|---|---|
| `history_message` | 历史/持久 | 复用/分配序号，写 prepare/cache | `message.created` | `message.created` |
| `history_notification` | 历史/持久 | 同上 | `message.created` | `message.created` |
| `online_only_message` | ephemeral | 不分配、不写 | `message.ephemeral` | 无 |
| `online_only_notification` | ephemeral | 不分配、不写 | `message.ephemeral` | 无 |

`history_notification`/`online_only_notification` 的分发路径已经分类；OpenIM 的 `is_send_msg` 通知副本等通知业务语义仍由任务 8.3 实现。当前 `message.accepted` 生产者还未产生通知类事件。

## 2. 历史/持久路径（既有路径保留）

历史/持久消息保持原主链：`to_redis` 在 Redis 分配或复用房间序号、写消息缓存，先向 `to_push` 发布 `message.created` 并等待 PubAck，再向 `to_persist` 发布同一事件并等待 PubAck，最后确认输入。`message.created` 保留 `room_seq`、`message_version` 以及 metadata/Options、指纹版本等字段；它不携带 `change_cursor`（该游标由持久化后的同步路径产生），下游 `realtime-push`/`msgpersist` 行为不变。

崩溃/重投处理：

- `prepare` 存在时复用原序号，不重复递增；下游重复消息由 `message_id`/`room_seq` 和 PG 唯一约束幂等吸收。
- `delivered > 1` 时先查 PostgreSQL：同身份且同指纹版本/哈希的已持久化消息直接确认输入，避免重新分配序号；身份冲突写 DLQ。该边界也兼容 3.3 已持久化但输入被重投的旧消息。
- 消费确认只在两个下游 PubAck 后；任一下游失败或在发布后崩溃时保持输入可重投。

## 3. 临时/仅在线路径（任务 3.4 新增）

临时路径不调用 `prepare_sequence`、不写消息缓存、不发布 `to_persist`，也不创建搜索/持久化任务。它只向 `to_push` 发布一个 `message.ephemeral` 事件：

- 事件仍使用既有 `MessageEnvelope`，`event_type="message.ephemeral"`；`event_id` 直接继承对应 `message.accepted` 的 event_id，`occurred_at`/`trace_id` 也继承，便于重试/重投时保持同一事件身份。
- `data` 为内部 `MessageEphemeralData`：`message_id`、`room_id`、`sender_id`、`client_msg_id`、`request_hash`、`content_type`、`content`、`created_at`、`room_acl_version`、`sender_membership_epoch`、`request_fingerprint_version`、`client_flags`、`metadata`。它**不包含** `room_seq`、`message_version`、`change_cursor`。`request_hash`、成员 epoch、客户端 flags 等只为内部身份/审计保留，由任务 3.5 在构造 v5 帧时过滤；v5 `message.ephemeral.data` 只输出协议要求的字段。
- `Nats-Msg-Id` 使用 `message_id`，与持久创建事件身份一致；JetStream duplicate window 与客户端 `event_id` 去重共同抑制一定时间内的重复发布。
- `to_push` PubAck 成功后，尽力删除接受阶段写入的 accepted 读穿标记（`syncwave:message:accepted:{message_id}`）；删除失败时保持重试/不确认输入，标记 TTL 只作为最终兜底。接受幂等记录（`syncwave:message:idem:*`）保留其原 TTL，供同一幂等键的重试继续返回原接受身份；不写序号/prepare/cache。
- 输入只在 `to_push` PubAck 与 accepted marker 清理成功后确认。若在发布后/确认前崩溃，输入重投会以同一 `event_id` 再次发布；这是在线投递的 at-least-once 语义，下游/客户端按事件身份去重，临时消息不从历史恢复。
- 对 `delivered > 1` 临时输入仍先做 PostgreSQL 已持久化事实核对（兼容升级前已落库的消息）；不存在时继续临时路径。临时消息不进入 PostgreSQL、搜索或未读。
- `typing` 等无历史语义的内容类型在任务 8.1/8.2 接入内容注册表后直接使用该路径；`is_online_only` 与文件类内容组合的 Files 预留/确认生命周期不在本任务范围，须由任务 8.1/8.2/10.5 明确。

## 4. 事件结构版本说明

任务 3.4 扩展了内部消息事件结构和事件类型（`message.ephemeral`，并读取/验证 Options），当时**没有**把 `MessageEnvelope.schema_version` 从 1 切换到 2。任务 3.7 随后完成了该切换：当前生产者使用 schema 2，`message_transfer`、`message_persist` 与 `realtime-push` 同时接受 schema 1/2，其他版本 fail-closed；隔离真实 NATS 的重启/重投/本地切换演练见 [消息事件切换契约](openim-message-event-cutover-contract.md) 与 [任务 3.7 证据](evidence/openim-im-parity/phase3/20261218-event-cutover/REPORT.md)。本轮不把 live 服务已切换作为事实。

## 5. 验证

真实集成测试 [message_dispatch_integration.rs](../../syncwave-rust/services/collaboration/tests/message_dispatch_integration.rs) 在测试专用 shard 16/17（配置 18 个 shard，生产 worker 只消费 0..15）启动真实 `message_transfer::run()`（不是 mock），使用真实 JetStream/Redis/PostgreSQL 覆盖：

- 真实 JetStream 重投：输入先被无确认地取走一次，确认 broker delivery 计数从 1 增长到 >=2，再由真实 worker 消费。
- 崩溃后 prepared 状态恢复：预置真实 Redis `prepare` 记录和输入重投，worker 复用同一序号并向两路发布，序号不重复递增。
- 重投已持久化输入：真实 PostgreSQL 中已存在同身份消息时，worker 仅确认输入，不分配新序号、不发布下游事件。
- 历史/非历史选项：历史消息写序号/缓存并发布 `message.created` 到两路；仅在线消息只发布 `message.ephemeral` 到 `to_push`，序号、prepare/cache、`to_persist` 均无副作用，accepted marker 被清理。
- 验证结束后断言本测试的 durable consumer 与 shard ownership 均被删除/释放。

限制：真实 `realtime-push` 对 `message.ephemeral` 的处理和消息选项过滤已由任务 3.5 实现；本测试只验证到 `to_push` 的持久事件，不把旧 push worker 的拒绝当作成功。真实 v5 客户端帧、文件类仅在线消息和通知副本仍由任务 2.3、8.1/8.2/10.5、8.3 完成；正式 schema 切换已由任务 3.7 后续实现（见第 4 节链接）。
