# OpenIM Realtime Push 临时消息与选项投递契约（任务 3.5）

> **单一最终版本说明（2026-12-18 用户指令）**：按用户要求，只保留当前唯一最终版本。本文件中关于 v1/v2/v3/v4 多协议/多版本、旧客户端拒绝或迁移、旧 token 重置、旧数据/旧消息兼容、双版本解码、回填和旧证据兼容的段落只作历史档案，不再作为实现或验收要求；相关旧版本代码/测试须在对应最终化任务中直接替换或删除。

状态：**任务 3.5 实现与自测完成；任务 6.8 已扩展最终成员快照校验与失效边界**。`realtime-push` 现在消费并校验 `message.ephemeral`，为 `message.created`/`message.ephemeral` 生成带 server metadata 的 v5 帧，按 `is_sender_sync` 与当前成员快照筛选在线目标，Gateway 也接受并校验这两类 v5 消息帧。任务 6.8 起快照必须含 `status/profile_version` 与成员 `membership_epoch`，Push/Router 对旧快照、版本不足、room 不匹配、active/disbanded 成员集合不一致和依赖失败 fail-closed；真实双 Gateway 的移除/重入/解散验证见 [任务 6.8 证据](evidence/openim-im-parity/phase6/20261218-groups-acl-push/REPORT.md)。任务 3.5 真实双 Gateway、真实 Redis/NATS/Identity/Collaboration 与测试专用 `to_push` shard 的验证见 [任务 3.5 证据](evidence/openim-im-parity/phase3/20261218-push-ephemeral/REPORT.md)。本任务没有切换 live 服务，也没有完成完整 v5 客户端或最终验收。

前置契约：[v5 WS 协议契约](openim-ws-v5-protocol-contract.md)、[消息 Options/处置矩阵](openim-message-options-disposition-contract.md)、[任务 3.4 内部 ephemeral 分发契约](openim-message-dispatch-contract.md)。

## 1. 输入事件

`realtime-push` 继续只消费 `SYNCWAVE_MESSAGE_TO_PUSH` 的分片 durable consumer。任务 3.7 之后事件信封接受 `schema_version=1` 与 `2`（当前生产者为 2）；这里只声明版本边界，字段契约见 [内部消息事件切换契约](openim-message-event-cutover-contract.md)。当前接受的内部事件：

| 事件 | 输入要求 | 输出 |
|---|---|---|
| `message.created` | 已分配 `room_seq`/`message_version`；metadata 若存在必须合法，`is_history` 与 `is_persistent` 必须为 true；`content_type` 不得为 `typing` | 带 `room_seq` 和 metadata 的 v5 `message.created` |
| `message.ephemeral` | metadata 必须存在且合法，`is_history` 与 `is_persistent` 必须为 false；`content_type` 不得为 `stream`；输入内部 data 不包含 `room_seq`/`message_version`/`change_cursor` | 无序号、无版本的 v5 `message.ephemeral` |
| `message.updated` | 保持既有撤回/更新字段，data 不得含 `content` | 保持既有 v5 `message.updated` |

- metadata 形状与 v5 契约一致：`sender_platform`、11 个布尔 options、`at_user_id_list`（最多 1000、不得重复）、`at_all`、`attached_info`/`ex`（各最多 4096 字节）、`offline_push_info`（标题/描述/扩展/声音上限与 badge 范围）、`client_format_version`（≥1）。未知字段、缺失字段或越界值 fail-closed 为毒事件。
- 为兼容升级期间仍在 `to_push` 中的旧内部事件，缺少整块 metadata 的 `message.created` 会按普通历史消息默认 options 补齐后再生成 v5 帧；缺 metadata 的 `message.ephemeral` 不补齐而是拒绝。任务 3.7 已实现信封 v1/v2 双版本解码，未知版本仍按毒事件拒绝。
- 内部额外字段（`request_hash`、`sender_membership_epoch`、`request_fingerprint_version`、`client_flags` 等）只在解析时忽略，不进入客户端帧。

## 2. 成员与选项过滤

所有事件先按 `room_id` 读取 Collaboration 成员快照。任务 6.8 起内部快照只接受最终形状 `{room_id,status,acl_version,profile_version,members:[{user_id,role,membership_epoch,join_seq,muted_until}]}`：`status=active|disbanded`、`acl_version`/`profile_version` 为正、active 快照成员非空、disbanded 快照成员为空、成员 epoch/join 边界合法；缺少 `status`/`profile_version`/成员 `membership_epoch` 的旧快照、room 不匹配、结构非法或依赖失败均 fail-closed，驱逐缓存后最多刷新一次、不回退旧成员。`acl_version >= event.room_acl_version` 控制消息/成员权限；`profile_version` 用于群资料/会话/离线通知版本，不得替代 ACL 门槛。

- 历史路径（`message.created`/`message.updated`）保持原语义：快照已只返回 active 成员，只取 `room_seq > join_seq` 的成员。
- 临时路径（`message.ephemeral`）没有序号和 join 边界，只取当前快照中的 active 成员；非成员、已移除/解散成员都不投递。移除/重入/解散后的旧连接不得继续使用旧快照接收消息。
- 对 `message.created` 和 `message.ephemeral`，读取 server metadata 的 `is_sender_sync`：为 false 时把发送者本人从目标集合中移除，为 true 时保留。该判断只看 metadata，不按事件类型推断；未来/通知类临时事件可以保留 sender sync。
- `message.updated` 不带 options，保持既有所有可见成员投递语义。
- `is_offline_push`、`is_unread_count`、`is_conversation_update`、`is_not_private`、`is_sender_conversation_update` 等字段随 metadata 原样转发给接收客户端；在线 Push 不因这些字段删除在线目标，也不在本任务生成离线推送意图。离线/通知副本和会话副作用分别由 8.3/8.16/9.4 等后续任务消费。
- 成员快照获取、在线租约读取、按节点分组 Core NATS 投递、节点发布失败/flush 失败重试与无目标 ACK 等既有持久消息在线投递语义保持不变。

## 3. 输出 v5 帧

`message.created` 的 data 字段为：`message_id`、`room_id`、`room_seq`、`sender_id`、`client_msg_id`、`message_version`、`content_type`、`content`、`created_at`、`room_acl_version`、`metadata`。不含 `change_cursor` 或内部额外字段。

`message.ephemeral` 的 data 字段为：`message_id`、`room_id`、`sender_id`、`client_msg_id`、`content_type`、`content`、`created_at`、`room_acl_version`、`metadata`。**不包含** `room_seq`、`message_version`、`change_cursor`。

`message.updated` 保持既有字段。

- 事件身份保留：输出帧的 `event_id` 来自输入事件；`message.created`/`message.ephemeral` 在临时路径重投时使用同一事件身份。
- Gateway 的 `NodeDelivery` 校验接受 `message.created`/`message.updated`/`message.ephemeral`，并要求 v5、event id/type 一致、data 字段集与 metadata/options 约束成立。缺 metadata 的旧 Router 帧、含序号的 `message.ephemeral`、显式历史 metadata 的临时帧、created 为 `typing` 等均 fail-closed 丢弃。
- 当前 Gateway 不新增 presence/stream 帧；这些帧由 2.3/4.7/8.13 接入。

## 4. 兼容与上线边界

- 新 Push 会把 server metadata 放入每个 `message.created`/`message.ephemeral`；旧 Gateway 的严格帧类型不认识 metadata，会拒绝新帧。反之，新 Gateway 会拒绝缺少 metadata 的旧 Push 帧。
- 因此 live `realtime-push`、Gateway、转播路由与客户端必须在同一 v5 cutover 窗口升级；本任务只在临时启动的真实 Gateway 和测试专用 shard 上验证，不承诺现有 live 已具备 v5 帧能力。live `msgtransfer`/`realtime-push`/Gateway 的切换仍由 2.3/2.6/3.7 等协调任务执行。
- 旧 `realtime-router` 仍是迁移期保留代码，不属于消息热链；它转发的旧 Outbox 消息事件没有 v5 metadata，会被新 Gateway 的节点投递校验拒绝。
- 任务 3.7 已将源码生产者切到信封 v2 并实现 v1/v2 双版本解码；隔离真实 NATS 的本地切换演练见 [任务 3.7 证据](evidence/openim-im-parity/phase3/20261218-event-cutover/REPORT.md)。live 服务仍未切换。

## 5. 验证与未完成

- 单元测试覆盖 v5 帧字段精确集、metadata/options 字段与边界、旧 `message.created` 缺 metadata 的默认补齐、`message.ephemeral` 无序号输出、Typing/online-only 解析、事件/options 一致性拒绝、持久/临时成员过滤、`is_sender_sync` 的两种取值、Gateway 对 metadata 与 ephemeral 的接受/拒绝；测试位于 `syncwave-realtime` 的 `protocol.rs`、`protocol_v5.rs`、`push.rs`、`gateway.rs`、`message_metadata.rs`。
- 真实 E2E 创建真实 Identity 用户与 Collaboration 群，建立真实 Redis 租约和 NATS JetStream 事件；同一测试进程运行生产 `serve_push()`，并启动两个真实 `realtime-gateway` 子进程。接收端在 Gateway A/B 各有一条会话，验证持久创建消息到发送者和接收者、Typing/仅在线 ephemeral 只到接收者（`is_sender_sync=false`）、非成员收不到、所有 ephemeral 无序号/版本/游标，且真实 Gateway 握手协商 `syncwave.ws.v5`。
- E2E 事件直接发布到测试专用 `to_push` shard；`to_redis` 产生 `message.ephemeral` 的路径已由任务 3.4 验证。Typing 的发送接受、内容注册和文件类仅在线生命周期仍属任务 8.1/8.2，不能把本测试解读为端到端发送接受通过。
- live 未切换；通知/离线意图、`is_offline_push`/未读等选项的下游消费、presence/stream 帧、完整 v5 客户端和最终独立验收不在任务 3.5 范围。
