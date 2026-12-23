# 同频消息 Options 与处置分类契约（任务 3.2）

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。对应 [tasks](../../openspec/changes/im-core-capabilities/tasks.md) 3.2；配套的 v5 帧/字段/错误形状见 [WS v5 协议契约](im-ws-v5-protocol-contract.md)（本文件只固定 11 个 Options 的取值规则与消息处置分类，不改变帧形状）。

状态：**任务 3.2 完成**——Options/处置定义、服务端重算函数、分类单元测试和从实际客户端/服务端行为推导的组合矩阵已完成。任务 3.9 已通过真实 HTTP 接受→Redis/JetStream→PostgreSQL/v5 WS 链路验证 normal-group 的四个客户端 flags 组合与服务端 Options/metadata 传递（任务 3.9 证据）；真实 v5 客户端 `message.send`、private/typing/stream 组合与完整矩阵仍由任务 8.17/2.3/2.8 在接线后执行；本文件不把分类单元矩阵冒称为完整真实网络端到端结果。

## 1. 默认选项

普通用户消息的 11 项选项默认为 true。消息接受服务根据内容种类、允许的客户端声明和会话设置重新计算，并在 v5 服务端事件的 metadata 中显式写入全部有效值。通知默认值和分类规则见第 5、6 节。

## 2. 11 个有效 Options 键

键名与 v5 协议合同一致。客户端不能提交这个对象；它只由消息接受服务按本文件重算并写入服务端事件 metadata。

| v5 键 | 普通用户消息有效默认值 | 消费/含义 |
|---|---|---|
| `is_not_notification` | true | false 表示通知消息；true 表示普通消息 |
| `is_send_msg` | true | 通知路径是否产生一条普通消息副本 |
| `is_history` | true | 写入历史/进入房间序号与历史恢复路径 |
| `is_persistent` | true | 最终持久化到 PostgreSQL；当前所有允许组合都应与 `is_history` 同值 |
| `is_offline_push` | true | 允许离线推送；仍受接收设置、在线覆盖和权限复核约束 |
| `is_unread_count` | true | 计入会话未读 |
| `is_conversation_update` | true | 接收方会话更新 |
| `is_sender_sync` | true | 同步给发送方其他在线设备（Push 目标选择） |
| `is_not_private` | true | 非私聊模式消息；私聊会话由服务端依据会话设置置 false |
| `is_sender_conversation_update` | true | 发送方会话更新 |
| `is_reaction_from_cache` | true | 键；仅反应缓存相关路径消费，普通消息按缺失键语义为 true |

Syncwave 最终 v5 不接收也不发出第 12 个键；任务 8.1 的 [消息能力契约](im-messages-contract.md) 已再次冻结这一点。

## 3. 客户端允许输入与服务端重算

v5 `message.send` 的客户端 metadata 只允许提交以下与 Options 有关的声明（其他 metadata 字段为 @ 列表、attached_info/ex、offline_push_info、格式版本）：

- `is_online_only`（bool，默认 false）
- `not_offline_push`（bool，默认 false）

11 个 Options 键、`sender_platform`、`options` 等服务端字段不得作为客户端输入；出现即按 v5 协议的未知字段规则拒绝。`grep`/解析/业务层都不存在客户端直写 Options 的入口。

服务端重算输入是：(a) 服务端内容类型注册表确定的 `UserMessageKind`（普通、Typing、Stream），(b) 上述两个客户端声明，(c) 服务端会话私有模式 `private_chat`（不来自客户端），或 (d) 服务端通知策略（只由受权通知账号/服务端配置产生）。规则来自  SDK/Server 组合：

1. 以普通用户消息的有效值（全 true）为基线；Typing/Stream 是保留内容类，不能被客户端自行扩展成普通消息处理。
2. 客户端 `is_online_only=true` 或服务端判定为 `Typing` 时，将 `is_history`、`is_persistent`、`is_offline_push`、`is_unread_count`、`is_conversation_update`、`is_sender_sync`、`is_sender_conversation_update` 全部置 false。这七项与  SDK `sendMessageToServer` 的 isOnlineOnly 分支及 typing 发送、服务端 `encapsulateMsgData` 的 Typing 分支一致；Syncwave 对客户端声明采用 SDK 的七个 false（比 HTTP API 只置四个更严格），客户端不能借此关闭其他安全字段。
3. 客户端 `not_offline_push=true` 时，`is_offline_push=false`（ `NotOfflinePush` 路径）。该字段不能影响历史/持久化等服务器管理项。
4. 服务端 `private_chat=true` 时，`is_not_private=false`（ SDK 在私聊会话中对 `IsNotPrivate` 置 false；Syncwave 由发送者 `room_members.is_private_chat` 会话设置派生，不信任客户端声明）。任务 8.2 已在权限快照事务内读取该设置并写入接收事件/持久 Options；Ready 重试使用已保存的派生值，不重新信任或接受客户端字段。7.4 已实现该设置的 PATCH/读面。
5. Stream 消息的流式身份和终态必须有持久消息身份，故 `Stream + is_online_only=true` 被拒绝为 `invalid_option`（reason `stream_requires_persistence`）；`not_offline_push`/私有会话仍可应用。该限制是 Syncwave 服务端安全规则，保证流式创建不会被声明成无序号/无持久化；后续若产品要支持在线流式，必须显式更新本契约。
6. 对普通消息， 有效值中的其余标志保持 true；由 receiver/session 的接收设置、在线状态、推送令牌和权限做后置过滤，而不是改写消息级 Options。
7. 通知消息不使用用户发送类路径，而使用服务端 [NotificationPolicy](#5-通知策略矩阵)；客户端不能声明自己为通知类。

重算发生在内容类型/权限校验之后、消息入队/序号/推送之前。`invalid_option` 是不可重试的输入错误；不得产生消息、序号、缓存、推送或 Search 任务。

## 4. 用户消息组合矩阵

[message_options_matrix.json](../../syncwave-rust/tests/fixture/message_options_matrix.json) 是机器可读矩阵，包含 **56 个用户消息用例**：任务 3.2 冻结的 24 个 normal/typing/stream 基线（3 类 × 4 种客户端标志组合 × private_chat 两种服务端上下文），以及任务 8.2 新增的 32 个类别组合（`custom_not_trigger_conversation`、`custom_online_only`、`reaction_modifier`、`reaction_deleter` 各 8 组合）；另有 **8 个通知策略用例**。每条有效用例给出完整 11 布尔值及四类队列桶；4 个 `stream + is_online_only` 用例固定断言 `invalid_option`。

简化规则（完整 11 键结果以 fixture 为准）：

| 消息类 | `is_online_only` | `not_offline_push` | private_chat | 结果 |
|---|---:|---:|---:|---|
| normal | false | false | false | 11 键全 true |
| normal | false | true | 任意 | 除 `is_offline_push=false` 外全 true；private_chat=true 时另将 `is_not_private=false` |
| normal | true | 任意 | 任意 | §3 七项 false；`is_not_private` 按 private_chat；其余（`is_not_notification/is_send_msg/is_reaction_from_cache`）保持 true |
| typing | 任意 | 任意 | 任意 | §3 七项 false；`is_not_private` 按 private_chat；其余保持 true |
| stream | true | 任意 | 任意 | 拒绝：`invalid_option` |
| stream | false | 任意 | 任意 | §3 七项保持 true；`is_offline_push` 按 not_offline_push；`is_not_private` 按 private_chat |
| `custom_not_trigger_conversation` / `reaction_modifier` / `reaction_deleter` | 任意 | 任意 | 任意 | 持久身份不受 `is_online_only` 降级；`is_offline_push/is_unread_count/is_conversation_update/is_sender_conversation_update=false`；其余保持 true；`is_not_private` 按 private_chat |
| `custom_online_only` | 任意 | 任意 | 任意 | §3 七项 false；`is_not_private` 按 private_chat；其余保持 true；无论客户端 flag 都按临时处置 |

输入形状由 v5 协议解析层负责（未知键、类型错误等按 v5 错误/关闭规则处理）；本分类器只处理语义声明。任务 3.2 冻结 24 个基线组合，任务 8.2 把 4 个新内容类别的 32 个组合加入同一矩阵；分类单元测试覆盖全部 56 个。真实 v5 客户端通过 Gateway/接受链路执行完整组合矩阵的验证仍由任务 8.17 完成。

## 5. 通知策略矩阵

服务端通知默认仅 `is_sender_sync=true`，其余 10 项为 false。随后应用通知策略。

- `send_message=true`：`is_send_msg=true`、`is_unread_count=true`。
- `offline_push=true`：`is_offline_push=true`。
- `reliability=reliable_no_message`：`is_history=true`、`is_persistent=true`；`unreliable` 保持 false。
- 其余基值固定：`is_not_notification=false`、`is_conversation_update=false`、`is_not_private=false`、`is_sender_conversation_update=false`、`is_reaction_from_cache=false`、`is_sender_sync=true`。

[矩阵](../../syncwave-rust/tests/fixture/message_options_matrix.json) 枚举 `send_message × reliability × offline_push` 全部 **8** 组合并给出完整 11 键结果。 通知路径还有一条额外语义：`is_not_notification=false && is_send_msg=true` 时，服务端会克隆一条普通消息副本进入 storage message 列表，并把原通知的 `offlinePush`/`unreadCount` 清 false；该副本选项按 普通消息默认选项（有效全 true）再叠加原通知的 offline/unread 值。Syncwave 的业务通知实现（任务 8.3）已显式遵循这一行为，系统通知/9.x 仍需遵循或经规格变更确认；本分类器固定原通知的 Options，不生成该副本。

## 6. 处置分类（四桶）

`MessageOptions::bucket()` 根据通知标记与历史标记决定四类持久或在线处置。

| Bucket | 条件 | Syncwave 期望 |
|---|---|---|
| `history_message` | `is_not_notification=true, is_history=true` | 普通历史/持久；进入序号、缓存、Push、Persist |
| `online_only_message` | `is_not_notification=true, is_history=false` | 无房间序号、不写历史/PG；仅在线/临时事件 |
| `history_notification` | `is_not_notification=false, is_history=true` | 可持久通知；`is_send_msg` 另触发普通消息副本规则 |
| `online_only_notification` | `is_not_notification=false, is_history=false` | 通知本身不存储/历史；`is_send_msg` 副本仍需按规则处理 |

在本契约所有允许组合中 `is_history` 与 `is_persistent` 同值；任务 3.4/3.5 若需要区分“有历史”和“最终持久化”，必须先扩展矩阵并更新本契约，不得在代码里单独改写其中一个标志。

## 7. 内容类型与内部操作边界

- 普通（normal）、`typing`、`stream` 是分类器冻结的三类用户消息语义；任务 8.2 增加 `custom_not_trigger_conversation`、`custom_online_only`、`reaction_modifier`、`reaction_deleter` 四类，并把对应 32 个组合补入机器矩阵。具体内容类型字符串映射见任务 8.1 的 [消息能力契约](im-messages-contract.md) §2-§3；真实客户端发送的完整选项矩阵仍由 8.17 验证。
- 撤回和已读由服务端通过 `message.updated` 和 `read.updated` 表达，两者不进入客户端消息选项组合。
- 每个接收者的全局/会话接收设置、免打扰、推送令牌和前后台状态在 Push/Notifications 阶段按既有权限/版本规则过滤；不能反向改写消息级 Options 或把它作为跨用户事实。

## 8. 接入与验证

- 任务 3.2 的 [实现](../../syncwave-rust/services/collaboration/src/message_options.rs) 提供 `MessageOptions`（严格 11 键 serde 对象）、`ClientMessageFlags`（仅两个允许的客户端字段）、`UserMessageKind`、`NotificationPolicy`、`MessageBucket`、`MessageOptionRejection`；分类器输出显式 11 键有效值。
- 单元测试覆盖：键集合精确性、客户端字段拒绝服务端选项、 缺失键语义、56 个客户端组合、8 个通知策略、Typing/仅在线强制 ephemeral、Stream 拒绝 online-only。运行命令与结果见任务 3.2 及任务 8.2 证据/工作记录。
- 任务 3.3 必须把分类器接入消息接受与请求指纹 v2，持久化 `options`（数据库列已由任务 3.1 建立），并把结果写入内部接受事件；任务 3.4 在序号/分发阶段按桶和 11 个字段处置；任务 3.5 按 is_history/is_persistent/is_sender_sync/is_offline_push/is_unread_count 等过滤/生成帧；任务 2.3 负责 v5 metadata 帧与客户端 flags 的解析/拒绝。
- 当前限制：任务 3.9 已覆盖真实 HTTP 接受入口上的 normal-group 四组合、metadata、持久/临时处置和 v5 推送；任务 8.2 已在真实 HTTP/主链上验证 24 个 normal/typing/stream × 客户端标记 × `private_chat` 组合（含 4 个 `invalid_option`），8.16 验证了选项到 Push/Notifications 的传播；真实 v5 客户端发送（Gateway `message.send`）及 56+8 完整矩阵仍由任务 8.17/2.3/2.8 补齐。本文件的单元矩阵与任务 3.9/8.2 的部分矩阵均不替代完整 v5 客户端验证。
