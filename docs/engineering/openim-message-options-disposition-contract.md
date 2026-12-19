# OpenIM 消息 Options 与处置分类契约（任务 3.2）

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。对应 [tasks](../../openspec/changes/openim-im-parity/tasks.md) 3.2；配套的 v5 帧/字段/错误形状见 [WS v5 协议契约](openim-ws-v5-protocol-contract.md)（本文件只固定 11 个 Options 的取值规则与消息处置分类，不改变帧形状）。

状态：**任务 3.2 完成**——Options/处置定义、服务端重算函数、分类单元测试和从实际 OpenIM 客户端/服务端行为推导的组合矩阵已完成。任务 3.9 已通过真实 HTTP 接受→Redis/JetStream→PostgreSQL/v5 WS 链路验证 normal-group 的四个客户端 flags 组合与服务端 Options/metadata 传递（[任务 3.9 证据](evidence/openim-im-parity/phase3/20261218-v5-e2e/REPORT.md)）；真实 v5 客户端 `message.send`、private/typing/stream 组合与完整矩阵仍由任务 8.17/2.3/2.8 在接线后执行；本文件不把分类单元矩阵冒称为完整真实网络端到端结果。

## 1. 来源、版本与关键规则

- OpenIM 服务端基准：`openimsdk/open-im-server` 提交 `a101d85ec16cc21bec60005169725adc1ae5649a`；协议合同 `openimsdk/protocol` `v0.0.73-alpha.20`。
- 真实客户端发送组合参考：`openimsdk/openim-sdk-core` 提交 `5c9670c7fe9a2d5993f5ef6964852d391470f40f`（`internal/conversation_msg/api.go` 的 `sendMessage`/`sendMessageToServer`、`entering.go` 的 typing 发送）。
- 服务端默认/调整依据：[pkg/msgprocessor/options.go](https://github.com/openimsdk/open-im-server/blob/a101d85ec16cc21bec60005169725adc1ae5649a/pkg/msgprocessor/options.go#L24-L41)、[internal/api/msg.go](https://github.com/openimsdk/open-im-server/blob/a101d85ec16cc21bec60005169725adc1ae5649a/internal/api/msg.go#L91-L146)、[internal/rpc/msg/verify.go](https://github.com/openimsdk/open-im-server/blob/a101d85ec16cc21bec60005169725adc1ae5649a/internal/rpc/msg/verify.go#L148-L168)、[internal/msgtransfer/online_history_msg_handler.go](https://github.com/openimsdk/open-im-server/blob/a101d85ec16cc21bec60005169725adc1ae5649a/internal/msgtransfer/online_history_msg_handler.go#L211-L252)、[pkg/common/config/parse.go](https://github.com/openimsdk/open-im-server/blob/a101d85ec16cc21bec60005169725adc1ae5649a/pkg/common/config/parse.go#L60-L80)。
- 客户端组合依据：[openim-sdk-core api.go](https://github.com/openimsdk/openim-sdk-core/blob/5c9670c7fe9a2d5993f5ef6964852d391470f40f/internal/conversation_msg/api.go#L654-L664)、[private chat option](https://github.com/openimsdk/openim-sdk-core/blob/5c9670c7fe9a2d5993f5ef6964852d391470f40f/internal/conversation_msg/api.go#L226-L236)、[typing options](https://github.com/openimsdk/openim-sdk-core/blob/5c9670c7fe9a2d5993f5ef6964852d391470f40f/internal/conversation_msg/entering.go#L119-L126)、[datautil.GetSwitchFromOptions](https://github.com/openimsdk/tools/blob/v0.0.50-alpha.126/utils/datautil/datautil.go)。

**关键规则：缺失键等价于 true。** OpenIM 的 Options 是 `map[string]bool`；`Options.Is(key)` 在键不存在或值为 true 时返回 true，`datautil.GetSwitchFromOptions` 同样如此。常规 SDK 发送从空 map 开始，因此普通消息的“有效值”是所有 11 个键均为 true；只有客户端/服务端显式写 false 的键才为 false。Syncwave v5 必须把这 11 个有效值显式写入 metadata，不能因为省略键而把普通消息误判为无历史、无持久化或无推送。

## 2. 11 个有效 Options 键

键名与 v5 协议合同一致。客户端不能提交这个对象；它只由消息接受服务按本文件重算并写入服务端事件 metadata。

| v5 键 | OpenIM 键 | 普通用户消息有效默认值 | 消费/含义 |
|---|---|---|---|
| `is_not_notification` | `isNotNotification` | true | false 表示通知消息；true 表示普通消息 |
| `is_send_msg` | `sendMsg` | true | 通知路径是否产生一条普通消息副本（OpenIM `categorizeMessageLists`） |
| `is_history` | `history` | true | 写入历史/进入房间序号与历史恢复路径 |
| `is_persistent` | `persistent` | true | 最终持久化到 PostgreSQL；当前所有允许组合都应与 `is_history` 同值 |
| `is_offline_push` | `offlinePush` | true | 允许离线推送；仍受接收设置、在线覆盖和权限复核约束 |
| `is_unread_count` | `unreadCount` | true | 计入会话未读 |
| `is_conversation_update` | `conversationUpdate` | true | 接收方会话更新 |
| `is_sender_sync` | `senderSync` | true | 同步给发送方其他在线设备（Push 目标选择） |
| `is_not_private` | `notPrivate` | true | 非私聊模式消息；私聊会话由服务端依据会话设置置 false |
| `is_sender_conversation_update` | `senderConversationUpdate` | true | 发送方会话更新 |
| `is_reaction_from_cache` | `reactionFromCache` | true | OpenIM 兼容键；仅反应缓存相关路径消费，普通消息按缺失键语义为 true |

`openimsdk/protocol v0.0.73-alpha.20` 另声明 `senderNotificationPush`，但固定服务端 `msgprocessor/options.go` 没有该键的生产/消费分支；Syncwave 最终 v5 不接收也不发出第 12 个键；任务 8.1 的 [消息能力契约](openim-messages-contract.md) 已再次冻结这一点。

## 3. 客户端允许输入与服务端重算

v5 `message.send` 的客户端 metadata 只允许提交以下与 Options 有关的声明（其他 metadata 字段为 @ 列表、attached_info/ex、offline_push_info、格式版本）：

- `is_online_only`（bool，默认 false）
- `not_offline_push`（bool，默认 false）

11 个 Options 键、`sender_platform`、`options` 等服务端字段不得作为客户端输入；出现即按 v5 协议的未知字段规则拒绝。`grep`/解析/业务层都不存在客户端直写 Options 的入口。

服务端重算输入是：(a) 服务端内容类型注册表确定的 `UserMessageKind`（普通、Typing、Stream），(b) 上述两个客户端声明，(c) 服务端会话私有模式 `private_chat`（不来自客户端），或 (d) 服务端通知策略（只由受权通知账号/服务端配置产生）。规则来自 OpenIM SDK/Server 组合：

1. 以普通用户消息的 OpenIM 有效值（全 true）为基线；Typing/Stream 是保留内容类，不能被客户端自行扩展成普通消息处理。 
2. 客户端 `is_online_only=true` 或服务端判定为 `Typing` 时，将 `is_history`、`is_persistent`、`is_offline_push`、`is_unread_count`、`is_conversation_update`、`is_sender_sync`、`is_sender_conversation_update` 全部置 false。这七项与 OpenIM SDK `sendMessageToServer` 的 isOnlineOnly 分支及 typing 发送、服务端 `encapsulateMsgData` 的 Typing 分支一致；Syncwave 对客户端声明采用 SDK 的七个 false（比 HTTP API 只置四个更严格），客户端不能借此关闭其他安全字段。 
3. 客户端 `not_offline_push=true` 时，`is_offline_push=false`（OpenIM `NotOfflinePush` 路径）。该字段不能影响历史/持久化等服务器管理项。 
4. 服务端 `private_chat=true` 时，`is_not_private=false`（OpenIM SDK 在私聊会话中对 `IsNotPrivate` 置 false；Syncwave 由会话设置派生，不信任客户端声明）。当前尚未实现会话私聊设置的阶段默认 false（即 `is_not_private=true`）；任务 7.4 接入后必须使用同一规则。 
5. Stream 消息的流式身份和终态必须有持久消息身份，故 `Stream + is_online_only=true` 被拒绝为 `invalid_option`（reason `stream_requires_persistence`）；`not_offline_push`/私有会话仍可应用。该限制是 Syncwave 服务端安全规则，保证流式创建不会被声明成无序号/无持久化；后续若产品要支持在线流式，必须显式更新本契约。 
6. 对普通消息，OpenIM 有效值中的其余标志保持 true；由 receiver/session 的接收设置、在线状态、推送令牌和权限做后置过滤，而不是改写消息级 Options。 
7. 通知消息不使用用户发送类路径，而使用服务端 [NotificationPolicy](#5-通知策略矩阵)；客户端不能声明自己为通知类。

重算发生在内容类型/权限校验之后、消息入队/序号/推送之前。`invalid_option` 是不可重试的输入错误；不得产生消息、序号、缓存、推送或 Search 任务。

## 4. 用户消息组合矩阵

[message_options_matrix.json](../../syncwave-rust/tests/fixture/message_options_matrix.json) 是机器可读矩阵，包含 **24 个用户消息用例**（normal/typing/stream × 4 种客户端标志组合 × private_chat 两种服务端上下文）和 **8 个通知策略用例**。每条有效用例给出完整 11 布尔值及四类 OpenIM 队列桶；4 个 `stream + is_online_only` 用例固定断言 `invalid_option`。

简化规则（完整 11 键结果以 fixture 为准）：

| 消息类 | `is_online_only` | `not_offline_push` | private_chat | 结果 |
|---|---:|---:|---:|---|
| normal | false | false | false | 11 键全 true |
| normal | false | true | 任意 | 除 `is_offline_push=false` 外全 true；private_chat=true 时另将 `is_not_private=false` |
| normal | true | 任意 | 任意 | §3 七项 false；`is_not_private` 按 private_chat；其余（`is_not_notification/is_send_msg/is_reaction_from_cache`）保持 true |
| typing | 任意 | 任意 | 任意 | §3 七项 false；`is_not_private` 按 private_chat；其余保持 true |
| stream | true | 任意 | 任意 | 拒绝：`invalid_option` |
| stream | false | 任意 | 任意 | §3 七项保持 true；`is_offline_push` 按 not_offline_push；`is_not_private` 按 private_chat |

输入形状由 v5 协议解析层负责（未知键、类型错误等按 v5 错误/关闭规则处理）；本分类器只处理语义声明。客户端组合的来源：SDK 的 `is_online_only` 分支、typing 分支、私聊 `isNotPrivate` 分支，以及服务端 `verify.go` 的七项 Typing 覆盖和 `internal/api/msg.go` 的 `NotOfflinePush`。本任务冻结这 24 个实际组合并让分类单元测试覆盖它们；真实 v5 客户端通过 Gateway/接受链路执行同一矩阵的端到端验证由任务 3.9/8.17 完成。

## 5. 通知策略矩阵

服务端通知的基线是 OpenIM `msgprocessor.NewOptions()`（11 键中仅 `is_sender_sync=true`，其余 false），再按通知策略应用：

- `send_message=true`：`is_send_msg=true`、`is_unread_count=true`（OpenIM `GetOptionsByNotification` 仅在 `IsSendMsg` 时设置 unreadCount）。
- `offline_push=true`：`is_offline_push=true`。
- `reliability=reliable_no_message`：`is_history=true`、`is_persistent=true`；`unreliable` 保持 false。
- 其余基值固定：`is_not_notification=false`、`is_conversation_update=false`、`is_not_private=false`、`is_sender_conversation_update=false`、`is_reaction_from_cache=false`、`is_sender_sync=true`。

[矩阵](../../syncwave-rust/tests/fixture/message_options_matrix.json) 枚举 `send_message × reliability × offline_push` 全部 **8** 组合并给出完整 11 键结果。OpenIM 通知路径还有一条额外语义：`is_not_notification=false && is_send_msg=true` 时，`categorizeMessageLists` 会克隆一条普通消息副本进入 storage message 列表，并把原通知的 `offlinePush`/`unreadCount` 清 false；该副本选项按 `NewMsgOptions`（有效全 true）再叠加原通知的 offline/unread 值。Syncwave 的通知业务实现（任务 8.3/9.x）必须显式遵循或经规格变更确认这一行为；本分类器固定原通知的 Options，不生成该副本。

## 6. 处置分类（四桶）

`MessageOptions::bucket()` 按 OpenIM `categorizeMessageLists` 的 (is_notification, is_history) 映射四类持久/在线处置：

| Bucket | 条件 | OpenIM 分类 | Syncwave 期望 |
|---|---|---|---|
| `history_message` | `is_not_notification=true, is_history=true` | storageMsgList | 普通历史/持久；进入序号、缓存、Push、Persist |
| `online_only_message` | `is_not_notification=true, is_history=false` | notStorageMsgList | 无房间序号、不写历史/PG；仅在线/临时事件 |
| `history_notification` | `is_not_notification=false, is_history=true` | storageNotificationList | 可持久通知；`is_send_msg` 另触发普通消息副本规则 |
| `online_only_notification` | `is_not_notification=false, is_history=false` | notStorageNotificationList | 通知本身不存储/历史；`is_send_msg` 副本仍需按 OpenIM 规则处理 |

在本契约所有允许组合中 `is_history` 与 `is_persistent` 同值；任务 3.4/3.5 若需要区分“有历史”和“最终持久化”，必须先扩展矩阵并更新本契约，不得在代码里单独改写其中一个标志。

## 7. 内容类型与内部操作边界

- 普通（normal）、`typing`、`stream` 是分类器冻结的三类用户消息语义。其余具体内容类型字符串及自定义/特殊 token 已在任务 8.1 的 [消息能力契约](openim-messages-contract.md) §2-§3 冻结映射（含 `CustomNotTriggerConversation`、`CustomOnlineOnly`、reaction 修饰/删除的强制覆盖）；8.2/8.17 在使用前必须把新类别补入真实组合矩阵与测试，不能靠客户端自报类绕过。
- OpenIM 内部操作消息（`Revoke`、`HasReadReceipt`）在服务端 `verify.go` 另有 Options 覆盖：Revoke 清 `is_unread_count/is_offline_push`，HasReadReceipt 清 `is_conversation_update/is_sender_conversation_update/is_unread_count/is_offline_push`。v5 协议把撤回和已读表示为 `message.updated`/`read.updated` 事件而非用户发送消息，因此它们不属于本文件的客户端组合；若 8.1 将其引入消息主链，必须复用同一覆盖表并补测试。
- 每个接收者的全局/会话接收设置、免打扰、推送令牌和前后台状态在 Push/Notifications 阶段按既有权限/版本规则过滤；不能反向改写消息级 Options 或把它作为跨用户事实。 

## 8. 接入与验证

- 任务 3.2 的 [实现](../../syncwave-rust/services/collaboration/src/message_options.rs) 提供 `MessageOptions`（严格 11 键 serde 对象）、`ClientMessageFlags`（仅两个允许的客户端字段）、`UserMessageKind`、`NotificationPolicy`、`MessageBucket`、`MessageOptionRejection`；分类器输出显式 11 键有效值。 
- 单元测试覆盖：键集合精确性、客户端字段拒绝服务端选项、OpenIM 缺失键语义、24 个客户端组合、8 个通知策略、Typing 强制 ephemeral、Stream 拒绝 online-only。运行命令与结果见任务 3.2 证据。 
- 任务 3.3 必须把分类器接入消息接受与请求指纹 v2，持久化 `options`（数据库列已由任务 3.1 建立），并把结果写入内部接受事件；任务 3.4 在序号/分发阶段按桶和 11 个字段处置；任务 3.5 按 is_history/is_persistent/is_sender_sync/is_offline_push/is_unread_count 等过滤/生成帧；任务 2.3 负责 v5 metadata 帧与客户端 flags 的解析/拒绝。
- 当前限制：任务 3.9 已覆盖真实 HTTP 接受入口上的 normal-group 四组合、metadata、持久/临时处置和 v5 推送，但真实 v5 客户端发送（Gateway `message.send`）及 private/typing/stream 等 24+8 完整组合仍未执行；任务 8.17/2.3/2.8 必须用真实依赖补齐并保存端到端结果。本文件的单元矩阵与任务 3.9 的部分矩阵均不替代完整 v5 客户端验证。
