# openim-im-parity 消息持久化阶段契约（任务 3.6）

> **单一最终版本说明（2026-12-18 用户指令）**：按用户要求，只保留当前唯一最终版本。本文件中关于 v1/v2/v3/v4 多协议/多版本、旧客户端拒绝或迁移、旧 token 重置、旧数据/旧消息兼容、双版本解码、回填和旧证据兼容的段落只作历史档案，不再作为实现或验收要求；相关旧版本代码/测试须在对应最终化任务中直接替换或删除。

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`。适用：[openim-im-parity tasks](../../openspec/changes/openim-im-parity/tasks.md) 3.6、design D5、[openim-messages](../../openspec/changes/openim-im-parity/specs/openim-messages/spec.md) 与 [openim-object-files](../../openspec/changes/openim-im-parity/specs/openim-object-files/spec.md)。实现：[collaboration-msgpersist](../../syncwave-rust/services/collaboration/src/message_persist.rs)；真实测试：[message_persist_integration.rs](../../syncwave-rust/services/collaboration/tests/message_persist_integration.rs)；本轮证据：[REPORT.md](evidence/openim-im-parity/phase3/20261218-msgpersist/REPORT.md)。

## 1. 范围

`collaboration-msgpersist` 消费真实 JetStream WorkQueue 流 `SYNCWAVE_MESSAGE_TO_PERSIST` 的 `events.message.to_persist.<shard>`，使用持久 consumer `message-persist-<shard>`。本阶段只接受 `message.created`，并且消息 Options MUST 为历史/持久（`is_history=true` 且 `is_persistent=true`）。仅在线/Typing/Stream 等非历史消息不得进入持久化阶段；即使被错误发布到 `to_persist`，也按毒事件进入 DLQ。

持久化事务内 MUST NOT 调用 Identity、Files、Realtime 或其他网络服务。跨服务文件引用变化只写本库 Outbox；搜索投影只写本库任务行。消息持久化的提交以 PostgreSQL 本地事务为唯一事实边界。

## 2. 输入校验与失败分类

`message.created` 输入依次校验：

- `schema_version ∈ {1, 2}`（任务 3.7 的 [内部消息事件切换契约](openim-message-event-cutover-contract.md)；其他版本 fail-closed）、`event_type == "message.created"`、subject 与 `events.message.to_persist.<shard>` 一致，且房间按 FNV-1a 64 位分片公式映射到该 shard；
- `message_version == 1`、`room_seq > 0`、`room_acl_version > 0`、`sender_membership_epoch > 0`；
- `client_msg_id` 合法，请求指纹版本受支持（v1/v2），metadata 通过字段校验；
- Options 必须同时为历史/持久；仅在线/Typing/Stream 等非历史消息不得进入本阶段，即使错误写入也按毒事件处理；
- 内容通过内容注册校验（当前为 `text/plain`、`image`、`file`、`sticker` 等既有已接入类型）；
- 按版本重算请求指纹并与输入一致。缺少 metadata 块的旧 v1 内部 `message.created` 按旧默认 metadata 补齐后再执行同一校验；补齐后仍必须是历史/持久。

`decode_created` 失败（`invalid_envelope`、`unsupported_schema`、`unexpected_event_type`、`subject_mismatch`、`shard_mismatch`、`invalid_message_version`、`invalid_acl_version`、`invalid_client_msg_id`、`unsupported_request_fingerprint_version`、`invalid_metadata`、`invalid_content`、`invalid_request_hash`）MUST 在任何数据库写入之前发布到 `events.message.dlq.persist.<shard>`；只有持久 DLQ 写入成功后才 ACK 输入。DLQ 仍不可用时 MUST 保持输入未确认并重试。

## 3. 事务内持久化事实

对同一 `message.created`，持久化 worker MUST 在一个 PostgreSQL 本地事务内完成：

1. 锁定 `rooms` 行；房间不存在返回冲突 `room_missing`。
2. 按消息 ID 检查已有行：同房间、序号、发送者、client key、请求指纹、content_type/content、版本与指纹版本完全一致时返回 `Duplicate`；同一 ID 不同内容/身份返回 `message_identity_conflict`。
3. 检查 `(room_id, sender_id, client_msg_id)` 唯一键；命中返回 `client_msg_id_conflict`。
4. 检查 `(room_id, room_seq)` 唯一键；命中返回 `room_seq_conflict`；序号大于当前最大序号且存在缺号时走可重试路径；序号小于当前最大序号且不落在已有行时返回 `room_seq_regression`。
5. 插入 `messages`，保存 `sender_platform`、11 个有效 `options`、`at_user_id_list`、`at_all`、`attached_info`、`ex`、`offline_push_info`、`client_format_version`、`request_fingerprint_version`、`request_hash` 和 `content`。
6. 插入 `message_search_tasks(message_id, message_version, operation='upsert')`。主键为 `(message_id, message_version, operation)`；显式以该主键做 `ON CONFLICT DO NOTHING`，让索引意图在同一消息版本上保持幂等。搜索投影、搜索文档/索引 worker、重建工具和迁移回填由任务 8.8 消费该任务表，不在本阶段执行。
7. 更新 `rooms.last_seq`、`rooms.last_change_seq` 与 `rooms.last_activity_at`（`GREATEST`），形成房间摘要。
8. 插入 `room_events(room_id, change_seq, event_type='message.created', message_id, message_version)`。
9. 更新发送者在 `room_members` 的 `last_read_seq`（仅匹配当前 active 成员、`membership_epoch` 且未离开的成员行）。
10. 对已注册内容中的消息文件引用写 `outbox_events`：房间 active 写 `file.reference.confirmed`，房间非 active（解散）写 `file.reference.released`；`aggregate_type=message`、`aggregate_id=message_id`、`aggregate_version=1`，payload 只含 `ref_type=message`、`ref_id`、`scope_id`、`ref_version=1`、`file_ids`。本阶段 MUST NOT 写旧 `message.created`/`message.updated` Outbox 事件。

事务提交后才对输入 double ACK，并执行既有 Redis 幂等/缓存清理；清理失败记录告警但不把已提交消息回滚或用新副作用重写。

## 4. 幂等、重投与冲突

- 同一消息已提交后的重投（包括 JetStream 因 ACK 丢失产生的真实重投）只允许进入 `Duplicate` 结果：不新增消息、`room_events`、搜索任务、房间摘要变化或文件引用 Outbox。
- 客户端同键异消息 ID、同序号异消息 ID、同 ID 异内容/指纹、缺少房间分别进入 `client_msg_id_conflict`、`room_seq_conflict`、`message_identity_conflict`、`room_missing`，并只产生 DLQ 记录，不留下部分数据库行。
- 缺号输入保持未确认并可重试；本阶段不得用跳过序号或先写未来序号的方式绕过缺号。
- 搜索任务插入与消息行同事务；已提交消息不会永久丢失搜索任务意图。任务行的重复输入以主键幂等。

## 5. 文件引用边界

活跃房间的消息在持久化事务中写 `file.reference.confirmed`；真实 Files worker 收到后确认预留并绑定文件，Files 对账在确认前校验已接受消息读穿。

已接受消息在房间解散后才持久化时，worker 仍写消息级 `file.reference.released`，但 Files 的版本守卫只删除 `stored ref_version < event_version` 的引用，因此与预留同版本的该消息级事件不会单独删除 `ref_version=1` 预留。真实解散事务另行写房间级 `file.scope.released`（Collaboration 既有解散路径），Files worker 用它删除该房间的 message/room_avatar 引用。任务 3.6 的真实测试按“先预留、再真实解散、后持久化消息”的顺序验证该组合；不修改 Files 版本守卫。完整扩展内容类型、仅在线文件语义、撤回/删除和更长生命周期的对象引用仍由任务 8.1/8.2/8.6/8.11–8.14/10.5 承接。

## 6. 真实测试与边界

真实集成测试 `message_persist_integration` 在测试专用 shard 16/17（配置 18 个 shard；生产 worker 只消费 0..15）启动生产 `message_persist::run()`，并使用真实 Identity、Files 上传/预留、PostgreSQL、Redis、NATS JetStream、真实 Collaboration 解散端点和 live outbox/Files worker：

- 正常文本消息的扩展 metadata/Options、请求指纹、房间摘要、`room_events`、发送者已读、搜索任务全部同事务持久化；
- 缺 metadata 的旧 `message.created` 兼容；
- JetStream `ack_wait` 后观察到的真实重投（`delivered >= 2`）只产生一行消息；
- 同消息 ID/client key/room_seq 的重复或新 `Nats-Msg-Id` 重放不产生第二次搜索任务/Outbox；
- 约束冲突与非法 Options 进入 DLQ，数据库无部分行；
- active 图片消息经真实 Files worker 确认；真实解散后持久化的图片消息写消息级 release，并由真实解散生成的 room scope release 清理预留；active 引用不受该 scope 清理影响；
- 测试 consumer、DLQ consumer 与 owner 键在结束时删除/释放并断言。

测试 consumer 使用显式 ACK、`ack_wait=2s`、`max_ack_pending=2` 以构造真实重投；生产 worker 的 durable consumer 配置不因此修改。测试开始前只清理测试专用 shard 16/17 上遗留的未确认输入/DLQ 记录。测试用户、测试房间/消息/搜索任务、上传文件和 confirmed 的测试引用属于真实测试数据，不通过删除其他服务业务表来清理。

任务 3.6 不包含搜索投影 worker/重建回填（8.8）、撤回/删除/清除的搜索任务联动（8.6/8.8）、全部消息类型（8.2）、流式终态任务与 worker（8.11–8.14）、通知意图（8.3）或 live 服务切换。本轮没有数据库迁移。
