# Syncwave WS v5 协议契约

> **单一最终版本说明（2026-12-18 用户指令）**：按用户要求，只保留当前唯一最终版本。本文件中关于 v1/v2/v3/v4 多协议/多版本、旧客户端拒绝或迁移、旧 token 重置、旧数据/旧消息兼容、双版本解码、回填和旧证据兼容的段落只作历史档案，不再作为实现或验收要求；相关旧版本代码/测试须在对应最终化任务中直接替换或删除。

状态：**冻结**（2026-12-17）；交付任务：[openim-im-parity tasks](../../openspec/changes/openim-im-parity/tasks.md) 2.1。  
范围：Realtime Gateway 的客户端 WebSocket 帧、字段、错误和版本协商。消息主链服务端语义沿用现有设计；本文件只固定客户端协议，不复制 OpenIM 的 proto/Wire 结构。

关联：[design](../../openspec/changes/openim-im-parity/design.md)、[proposal](../../openspec/changes/openim-im-parity/proposal.md)、[程序基线](../refactor/openim-im-parity-program.md)、[验收计划](openim-im-parity-acceptance-plan.md)、[测试向量](../../syncwave-rust/tests/fixture/ws_v5_contract.json)、[能力矩阵（向量文件内）](../../syncwave-rust/tests/fixture/ws_v5_contract.json)。

基线：OpenIM `openimsdk/open-im-server` 提交 `a101d85ec16cc21bec60005169725adc1ae5649a`、protocol `v0.0.73-alpha.20`（`1a91e17bd182dd97e0229c0798f5428dfe2cd2ed`）。按 design D3，`syncwave.ws.v5` 是唯一最终客户端协议；不定义旧协议版本兼容、迁移或降级路径。

## 1. 版本协商与传输

- **入口**：Realtime Gateway 的 WS 路由 `/ws?ticket=<ticket>`；Origin 校验、ticket 格式、ticket 一次性消费和 Identity 会话校验沿用现有链路。票据前缀/格式不变（`wst2` 兼容）。
- **子协议**：客户端必须且只能通过单一的 `Sec-WebSocket-Protocol: syncwave.ws.v5` 提出 v5；服务端只接受完全等于该字节串的唯一 header。
  - 必须拒绝：缺失 header、空 header、重复 header、逗号分隔列表、大小写变体、首尾空格或任何非当前契约值；不设旧版本专用分支或历史版本测试向量。
  - 拒绝发生在 ticket 校验/消费与 Redis lease 写入之前，返回现有 HTTP 400 错误 envelope，`code=unsupported_protocol`；不得先消费 ticket 或写 lease。
  - 成功升级返回 101 并回显 `Sec-WebSocket-Protocol: syncwave.ws.v5`；服务端随后发送 `connection.ready`。
- **帧版本**：所有客户端请求帧和所有服务端响应/事件帧的 `version` 必须是 JSON 整数 `5`。任何非 5 值是协议违规；服务端关闭连接（1008）且不派发该帧；不接受旧版本或其他版本帧。
- **唯一协议**：只有当前最终握手和帧版本被接受，不保留旧版本兼容/降级入口；服务端内部节点投递到 Gateway 的帧也必须是 version 5，非当前版本 fail-closed。
- **传输形态**：文本帧，JSON UTF-8。二进制帧拒绝（1008）。WebSocket 控制帧另行按传输层处理；JSON 的 `ping`/`pong` 是应用层保活。
- **载荷上限**：单条文本帧（解码后的 UTF-8 JSON 字节数）**最大 524,288 字节（512 KiB）**，两个方向一致。超过上限客户端帧关闭 1009；超过上限的服务端帧由客户端按协议错误处理。原始帧未超过上限但内容字段超过长度限制等字段约束，按第 2 节和第 7 节处理。
- **连接生命周期**：`connection.ready` 是服务端在建立 lease 后发送的第一条帧；客户端帧必须在收到 ready 后处理。心跳、空闲关闭（4408）、会话撤销（4401）、依赖/背压关闭（1013）沿用现有语义。连接断开后所有 per-connection presence 订阅和 background 状态失效。

## 2. 通用字段与限制

| 类型 | 规则 |
|---|---|
| `SnowflakeId` | 十进制字符串，`^[1-9][0-9]{0,18}$`，值在 1..=9223372036854775807；所有实体 ID 均不得用 JSON number 传递 |
| `OpaqueId` | `request_id`/`client_msg_id`：1..64 字节，字符集 `[A-Za-z0-9_.:-]`，大小写敏感 |
| `Timestamp` | RFC3339  UTC 字符串，最大 64 字节；按 `created_at` 等字段语义使用 |
| `ContentType` | 1..64 字节可打印 token，字符集 `[A-Za-z0-9_.:/+-]`；`typing` 和 `stream` 为保留值（见第 5 节）；其余由 [消息能力契约](openim-messages-contract.md) 的最终注册表定义。本服务版本只接收注册 token（自定义业务载荷使用 `custom`）；客户端收到未来服务端未知 token 时必须保留原样/安全降级 |
| `Content` | JSON 字符串，解码后的 UTF-8 字节数 **最大 65,536**；内容本身可为任意受支持类型的 JSON/文本，协议层不解释内容 |
| 数值字段 | JSON 整数、不得为浮点/字符串；必须在 JavaScript 安全整数范围内；`room_seq`、`message_version`、`room_acl_version` 为正整数，`change_cursor` 为正整数（事件中出现时），`last_read_seq`/`start_index` 为非负整数 |
| 数组/对象 | 除特别注明外不得为 `null`；数组不得重复（除非注明）；对象和数组的未知键/未知字段拒绝 |
| 通用元数据限制 | `at_user_id_list` 最多 1000 个唯一 ID；`attached_info`/`ex` 各最多 4096 UTF-8 字节；`offline_push_info` 见下表；`client_format_version` 为 1..2147483647 的整数 |

第 2 节的数量/字符串/内容长度上限是消息语义校验边界：原始帧不超过 512 KiB 时，超过这些上限通过 `error` 帧返回（`payload_too_large` 或 `invalid_request`），不关闭连接；原始文本帧超过 524,288 字节才关闭 1009。字段类型、未知字段、缺失必填字段、ID 语法、版本/帧类型等形状错误仍按第 6 节关闭 1008。

`offline_push_info` 对象（所有字段可选；未知字段拒绝）：

| 字段 | 类型 | 限制 |
|---|---|---|
| `title` | string | ≤256 UTF-8 字节 |
| `desc` | string | ≤2048 UTF-8 字节 |
| `ex` | string | ≤4096 UTF-8 字节 |
| `ios_push_sound` | string | ≤128 UTF-8 字节 |
| `ios_badge_count` | integer | 0..1000000 |

`message.send` 的 `metadata`（可选）只允许以下客户端字段；任何服务端字段（包括 `sender_platform`、`options`）出现在客户端 metadata 中都是未知字段，拒绝：

| 字段 | 类型 | 默认值 | 说明 |
|---|---|---|---|
| `is_online_only` | bool | `false` | OpenIM SendMsg `isOnlineOnly` 语义的客户端声明；服务端可重新分类 |
| `not_offline_push` | bool | `false` | OpenIM SendMsg `notOfflinePush` 语义的客户端声明；不绕过接收方通知策略 |
| `at_user_id_list` | SnowflakeId[] | `[]` | 唯一、≤1000；服务端校验成员/权限 |
| `at_all` | bool | `false` | 群 @all；服务端校验群与角色；不得在私聊生效 |
| `attached_info` | string | `""` | 附加信息 |
| `ex` | string | `""` | 扩展信息 |
| `offline_push_info` | object | 省略 | 见上表 |
| `client_format_version` | integer | `1` | 客户端内容格式版本；服务端持久化并在事件 metadata 中回传规范化值 |

显式 `metadata` 省略与空对象等价；`metadata: null` 不是合法形状。服务端事件 metadata 始终存在，字段如下（未知字段拒绝）：

| 字段 | 类型 | 说明 |
|---|---|---|
| `sender_platform` | string | 从已认证设备记录派生的平台标识；1..32 个 Unicode 字符、UTF-8 ≤128 字节；未知/缺失时服务端使用 `unknown`；客户端不可提供 |
| `options` | object | 服务端计算的有效 OpenIM Options；见下表 |
| `at_user_id_list` | SnowflakeId[] | 规范化（唯一、≤1000） |
| `at_all` | bool | 同上 |
| `attached_info` | string | 同上 |
| `ex` | string | 同上 |
| `offline_push_info` | object \| null | 客户端未提供时为 `null`，否则为规范化对象 |
| `client_format_version` | integer | 服务端接受/规范化后的版本 |

有效 `options` 对象必须恰好包含下列 11 个布尔键（实际取值与消息分类由任务 3.2 的 Options/处置矩阵冻结；客户端只能读取，不能作为输入提交）。它们是 OpenIM 基线 `msgprocessor.NewOptions` 的兼容语义键：

| Syncwave v5 键 | OpenIM 基线 option |
|---|---|
| `is_not_notification` | `IsNotNotification` |
| `is_send_msg` | `IsSendMsg` |
| `is_history` | `IsHistory` |
| `is_persistent` | `IsPersistent` |
| `is_offline_push` | `IsOfflinePush` |
| `is_unread_count` | `IsUnreadCount` |
| `is_conversation_update` | `IsConversationUpdate` |
| `is_sender_sync` | `IsSenderSync` |
| `is_not_private` | `IsNotPrivate` |
| `is_sender_conversation_update` | `IsSenderConversationUpdate` |
| `is_reaction_from_cache` | `IsReactionFromCache` |

客户端 metadata 不包含有效的 `options` 对象；服务端重新计算并限制安全相关以及服务端管理的选项，不信任客户端直接关闭通知、绕过持久化或伪造标记。

## 3. 帧目录

| 方向 | `type` | 类型 |
|---|---|---|
| client | `ping` | 请求 |
| client | `message.send` | 请求 |
| client | `message.read` | 请求 |
| client | `presence.subscriptions` | 请求 |
| client | `presence.background` | 请求 |
| server | `connection.ready` | 连接就绪 |
| server | `pong` | `ping` 响应 |
| server | `error` | 请求错误响应 |
| server | `message.accepted` | `message.send` 响应 |
| server | `message.created` | 事件 |
| server | `message.updated` | 事件（仅撤回） |
| server | `message.ephemeral` | 事件（仅在线/临时消息） |
| server | `read.updated` | `message.read` 响应 |
| server | `stream.chunk` | 事件 |
| server | `stream.completed` | 事件 |
| server | `presence.snapshot` | `presence.subscriptions` 响应 |
| server | `presence.updated` | 事件 |
| server | `presence.background.updated` | `presence.background` 响应 |

事件帧统一为 `{ "type": ..., "version": 5, "event_id": <SnowflakeId>, "data": {...} }`；`event_id` 是服务端为该事件实例生成的 Snowflake ID，用于追踪/去重，不是同步游标，不能用它并列出增量。响应帧使用 `request_id` 回显请求，不包含 `event_id`。`connection.ready` 在握手后首先发送。

## 4. 服务端帧

### 4.1 connection.ready / ping / pong

- `connection.ready`：`type`、`version`、`connection_id`（SnowflakeId）、`user_id`（SnowflakeId）、`server_time`（Timestamp）。无 `request_id`、无 `event_id`。
- 客户端 `ping`：`type`、`version`、可选 `request_id`（存在时必须合法）。服务端 `pong`：`type`、`version`，存在请求 `request_id` 时必须原样回显，否则省略。`ping` 不触发业务副作用。

### 4.2 message.accepted

`message.send` 的唯一成功响应。字段与 v4 相同：`type`、`version`、`request_id`、`client_msg_id`、`message_id`、`room_id`、`created_at`、`server_time`。`client_msg_id`、`message_id` 回显/关联；**不包含 `room_seq`，不宣称已持久化、已进入历史或已离线送达**。`message.accepted` 与随后的 `message.created`/`message.ephemeral` 可能以任一顺序到达或跨连接到达；客户端必须按 `message_id`/`client_msg_id` 关联，不得把接受当持久化。

### 4.3 message.created

事件。`data` 必填字段：

`message_id`、`room_id`、`room_seq`、`sender_id`、`client_msg_id`、`message_version`、`content_type`、`content`、`created_at`、`room_acl_version`、`metadata`（服务端 metadata 规范）。不得包含 `change_cursor`（保持 v4 的 created 语义）。`message_version` 为正整数；`room_seq`/`room_acl_version` 为正整数。`content_type` 为 `typing` 时不得发送 `message.created`。

`message.created` 只用于已分配房间序号、进入持久化路径的消息；具体 Options 组合的分类由任务 3.2 冻结，非历史/在线唯一/Typing 等没有房间序号的消息使用 `message.ephemeral` 而不是 `message.created`。消息展示所需的新元数据一律在 `metadata` 中，不创建第二套字段副本。

### 4.4 message.ephemeral

事件。`data` 必填字段：`message_id`、`room_id`、`sender_id`、`client_msg_id`、`content_type`、`content`、`created_at`、`room_acl_version`、`metadata`。**不得包含 `room_seq`、`message_version`、`change_cursor`**。该帧是临时的在线投递，不是历史；客户端不得将其写入历史/搜索/未读。`content_type=typing` 永远进入此路径；仅在线/非历史自定义等由任务 3.2 分类。若该消息的 `is_sender_sync` 为假，不能假设发送者自身一定收到此事件（发送者仍以 `message.accepted` 为接受确认）。客户端断线或漏帧不能从该帧恢复缺失内容。

### 4.5 message.updated

事件，**仅表示撤回**（保持 v4 的字段，不承载通用编辑）。`data` 必填：`message_id`、`room_id`、`room_seq`、`message_version`、`change_cursor`、`room_acl_version`、`recalled_at`（Timestamp）、`recalled_by`（SnowflakeId）。不包含正文/发送者字段。普通删除、清除、隐藏和保留策略不通过本帧发送；其用户边界通过 HTTP/`/v1/sync` v5 及历史读取收敛。流式终态使用 `stream.completed`，不是 `message.updated`。

### 4.6 read.updated

`message.read` 的唯一成功响应：`type`、`version`、`request_id`、`room_id`、`user_id`、`last_read_seq`、`server_time`。回复只发给发起读取的连接；其他设备通过 `/v1/sync` v5 和 HTTP 读取收敛。读取失败使用 `error` 帧；不得返回伪造的 0 或成功。

### 4.7 stream.chunk / stream.completed

流式消息身份由 `content_type=stream` 的普通 `message.send`（经由接受/序号主链）建立；追加/读取/结束状态的操作端点在 HTTP 侧，已由 [消息能力契约](openim-messages-contract.md) §4.7 冻结并由任务 8.12 实现。WS v5 只负责在线推送，不新增客户端 `stream.append` 帧。

- `stream.chunk`（事件，瞬时在线推送；不是持久事实）：`data` 必填 `message_id`、`room_id`、`room_seq`、`sender_id`、`client_msg_id`、`start_index`、`packets`、`end`、`room_acl_version`。`start_index` 为该批首个 packet 的全局起始位置（非负整数）；`packets` 为字符串数组（≤256 项，元素 UTF-8 合计 ≤65536 字节）；`end=false` 时 `packets` 至少一项；`end=true` 时允许空数组，表示发送方已结束。服务端可以将一次较大的追加拆成多条 `stream.chunk`，`start_index` 连续；客户端以 `start_index` 幂等合并，发现缺口时通过 HTTP 流式读取补齐。`stream.chunk` 的重复/重放不得被当作新内容。
- `stream.completed`（事件，仅在最终内容已可靠提交到 PostgreSQL 后发送）：`data` 为最终消息快照，必填 `message_id`、`room_id`、`room_seq`、`sender_id`、`client_msg_id`、`message_version`、`change_cursor`、`room_acl_version`、`content_type`、`content`、`created_at`、`metadata`、`completed_at`（Timestamp）。`message_version`/`change_cursor` 为终态持久化后的版本和变更游标。未完成持久化时不得发送本帧；客户端在收到本帧前不得显示“已完成”。`stream.chunk.end=true` 仅表示发送方结束发送，不等于终态已持久化。
- 服务重启、终态持久化失败或连接中断后的恢复/超时由任务 8.12/8.14 负责；客户端可通过 HTTP 读取当前片段/结束状态，并在重连后以 `message.created`（初始流消息）、HTTP 状态及本帧最终快照收敛。

**任务 8.13 实现状态（2026-12-19）**：上述两种帧已接入唯一最终连接路径，未新增客户端命令、room subscription 或新的订阅帧。Collaboration 在成功追加 CAS 后发布 `stream.chunk`，终态 Worker 仅在 PostgreSQL 终态事务提交后发布 `stream.completed`（NATS 失败只记录、不改变持久事实）；Realtime Push 严格校验并路由，Gateway `NodeDelivery` fail-closed 校验两帧。真实双 Gateway/多客户端测试覆盖在线 chunk、断线后 HTTP 恢复和仅提交后出现完成帧，细节见 [任务 8.13 REPORT](evidence/openim-im-parity/phase8/20261219-message-stream-ws/REPORT.md)。

### 4.8 presence.snapshot / presence.updated

在线状态按连接租约聚合为按平台的在线集合；`online_platforms` 为去重、按 UTF-8 码点顺序升序的平台字符串数组。平台字符串来自 Identity 设备平台（与 `sender_platform` 同一来源，1..32 个 Unicode 字符、UTF-8 ≤128 字节）；空数组表示离线。在线平台只表达是否有有效连接；不暴露设备 ID、session ID、token、connection ID，也不公开后台/前台状态。

- 客户端 `presence.subscriptions` 的响应 `presence.snapshot`：`type`、`version`、`request_id`、`subscriptions`、`server_time`。`subscriptions` 为当前连接**全部**订阅的数组，元素为 `{ "user_id": <SnowflakeId>, "online_platforms": [string, ...] }`，按 `user_id` 数值升序排列，每用户最多 64 个在线平台。订阅命令可以是纯读取（两个变更数组都省略）或无变更重放；响应中的集合是命令应用后的完整当前集合。
- 客户端 `presence.subscriptions` 可同时给出 `subscribe_user_ids` 和 `unsubscribe_user_ids`，各为唯一 SnowflakeId 数组、各≤1000、两者不得有交集；一个 ID 在订阅集合中已存在或未存在时操作幂等，不产生错误。若两者都省略/为空，则只读取当前集合。服务端**先校验整个请求**：任一目标无权/不存在或数量超限则整个请求失败，不得部分修改订阅；权限规则由任务 4.7 冻结，错误为 `presence_not_allowed`/`presence_limit_exceeded`。连接断开时服务端清理该连接的订阅；重连后的新连接默认无订阅，客户端必须重新订阅并读取快照。
- 新订阅的初始状态由 `presence.snapshot` 返回；之后每次相关用户的平台集合改变时对仍授权且仍订阅的连接推送 `presence.updated` 事件。`presence.updated` 的 `data` 必填 `user_id`、`online_platforms`；只在平台集合实际变化时发送（同一平台的额外连接不改变平台集合）。失去权限或取消订阅后不得继续收到更新。在线推送只是加速，Core NATS 提示可能丢失；客户端重连后必须重新读取快照/受权查询，不能长期保留陈旧在线状态。
- 在线状态查询 HTTP/受权入口和在线推送的内部 Core NATS 实现由任务 4.7 提供；本契约冻结 WS 订阅/读取/推送帧，不把在线状态作为持久业务表。

### 4.9 presence.background / presence.background.updated

- 客户端 `presence.background`：`type`、`version`、`request_id`、`background`（bool）。它只上报当前已认证连接的设备前后台状态，不接受目标设备/用户 ID；新连接默认 `background=false`。断线/会话撤销/强制下线后该连接的 background 状态失效；重连后需重新上报。
- 服务端成功响应 `presence.background.updated`：`type`、`version`、`request_id`、`background`、`server_time`。后台状态改变不改变用户对外在线状态，也不自动产生 `presence.updated`；它供推送/通知路径选择在线/离线目标，服务端必须按权限、接收设置和会话级设置重新评估，不能仅凭客户端声明绕过。
- WebSocket 重连不保留 background 状态；客户端不得把一次 ack 当作跨连接/跨设备状态。

### 4.10 error

`error` 帧字段：`type`、`version`、`code`（1..64 字节、`^[a-z0-9_]+$`）、`message`（1..1024 UTF-8 字节、低基数人类可读文本）、`retryable`（bool）、`request_id`（命令错误必须回显；协议错误不通过此帧）。错误文本不得包含 token、ticket、DSN、内部 URL 或其他秘密。客户端以 `code` 与 `retryable` 决策，不以 message 文本决策。

当前协议认可的稳定错误码如下；`retryable=true` 表示临时/依赖/排队状态，可在同一幂等语义下安全重试，绝不表示可以生成新的 `client_msg_id` 或把未知结果当成功。后续能力任务可以**新增**低基数 code，但不得改变本帧字段、`request_id` 回显规则或 `retryable` 的含义；客户端遇到未知 code 必须按非成功、非自动重试处理。

| code | retryable | 适用/语义 |
|---|---|---|
| `invalid_request` | false | 请求参数或语义非法 |
| `invalid_content_type` | false | 内容类型 token 未注册、为内部/服务用途、或被注册表策略拒绝 |
| `invalid_content` | false | 内容格式/类型专属字段非法；Files 授权失败使用 `file_unavailable` |
| `invalid_option` | false | 发送选项不允许/组合非法 |
| `invalid_mention` | false | @ 目标非法/无权限 |
| `payload_too_large` | false | 语义载荷超限（原始帧超限按 1009 关闭） |
| `file_unavailable` | false | 文件授权/引用不可用 |
| `friendship_required` | false | 单聊好友门禁拒绝 |
| `muted` | false | 禁言/全员禁言拒绝 |
| `not_room_member` | false | 非会话成员 |
| `room_not_found` | false | 会话不存在或不可见 |
| `message_conflict` | false | 同一 `client_msg_id` 的内容/语义指纹冲突 |
| `message_in_progress` | true | 消息接受/状态仍在处理 |
| `message_queue_unavailable` | true | 消息队列暂时不可用 |
| `message_state_unavailable` | true | 消息状态暂时不可读 |
| `message_pending_persistence` | true | 已接受但尚未持久化，按主链语义可重试/稍后读 |
| `read_seq_regression` | false | 已读不能倒退 |
| `read_seq_out_of_range` | false | 已读超过当前可读上界 |
| `message_not_found` | false | 消息不存在 |
| `message_not_visible` | false | 当前不可见/无权 |
| `message_recall_forbidden` | false | 无权撤回 |
| `presence_not_allowed` | false | 订阅目标/在线状态权限不允许 |
| `presence_limit_exceeded` | false | 订阅集合或请求目标超过服务端上限 |
| `presence_state_unavailable` | true | 在线状态/租约状态暂时不可用 |
| `dependency_unavailable` | true | 必要依赖暂时不可用 |
| `internal_error` | true | 服务端内部临时失败（不代表业务成功） |

说明：本轮沿用已有消息主链的错误码语义（`invalid_request`、`message_conflict`、队列/状态错误等），并冻结新增发送选项/@/presence 错误的稳定形状；具体哪些内容类型/选项组合使用哪个 code 由任务 3.2/4.7/8.1 在矩阵中补全。HTTP 状态码不是 WS 协议的一部分。

## 5. 客户端帧

### 5.1 message.send

`type`、`version`、`request_id`、`room_id`、`client_msg_id`、`content_type`、`content` 必填；`metadata` 为第二节的客户端 metadata，可选。`room_id` 为 SnowflakeId；`client_msg_id`/`request_id` 为 OpaqueId；`content` 为 ≤64 KiB；`content_type` 见第 2 节。不得携带 `room_seq`、`message_id`、`message_version`、`sender_platform`、`options`、`change_cursor` 等服务端字段。

- 成功唯一响应为 `message.accepted`，随后按处置分类收到 `message.created` 或 `message.ephemeral`（以及可能的 stream 后续帧）。接受确认不代表历史/持久化/离线送达。
- 同一 `(room_id, sender_id, client_msg_id)` 的幂等冲突判定必须覆盖内容与影响语义的客户端 metadata（含 `is_online_only`、`not_offline_push`、`at_user_id_list`、`at_all`、`offline_push_info`、`ex`、`attached_info`、`client_format_version`）；同键不同内容/语义返回 `message_conflict`，不得产生第二个序号或第二条消息。内部请求指纹版本兼容旧行，不改变本协议帧形状。
- 非历史/仅在线/Typing 的语义必须由服务端重新分类并覆盖客户端声明；客户端不能通过 metadata 把 `typing` 变成历史消息、把未授权文件引用变成合法引用，或用 `not_offline_push`/选项绕过权限与接收设置。非法 @、缺文件授权、非法内容/选项在入队前拒绝，无 Redis 序号、无消息/推送副作用。
- `is_online_only=true` 等客户端声明被服务端接受或重新分类后，成功接受仍返回 `message.accepted`（无序号）；无序号的消息不得由 `message.created` 推送或写入历史/搜索，也不得伪造 `message_version`/`change_cursor`。

### 5.2 message.read

`type`、`version`、`request_id`、`room_id`、`last_read_seq`（非负整数）必填。成功响应 `read.updated`，否则 `error`。服务端校验成员/身份/当前可读上界；已读不得倒退（`read_seq_regression`）或越过当前合法最大序号（`read_seq_out_of_range`）；返回伪造 0/假清零不允许。其他设备通过 `/v1/sync` v5 收敛，本协议不发房间级已读广播事件。

### 5.3 presence.subscriptions

`type`、`version`、`request_id` 必填；`subscribe_user_ids`、`unsubscribe_user_ids` 可选，各为唯一 SnowflakeId 数组（≤1000，互不相交）。字段缺省视为空数组。成功响应 `presence.snapshot`，语义见 4.8；纯读取用两个数组均省略/为空。订阅状态是连接级，服务端断开清理。取消订阅只影响当前连接，不移除其他连接或其他用户状态。

### 5.4 presence.background

`type`、`version`、`request_id`、`background`（bool）必填。成功响应 `presence.background.updated`；语义见 4.9。只允许当前连接更新自己的设备状态。

### 5.5 ping

`type`、`version`、可选 `request_id`。响应为 `pong`（同版本，请求 id 原样回显）。客户端/服务端仍可使用 WebSocket control ping/pong；它不替代应用层 `ping` 的业务/连接活性合同。

## 6. 版本与不兼容边界

- **唯一最终契约**：服务端只在握手、升级、帧解析和内部节点投递所有层接受当前最终契约；非当前子协议返回 HTTP 400 `unsupported_protocol`（在 ticket 消费前终止），非当前帧关闭 1008；不保留旧版本兼容/降级或专项旧版本测试向量。
- **帧解析错误**：JSON 语法错误、非对象、缺失/错误 `version`（包括 `version` 字符串）、缺失/未知 `type`、错误方向帧、缺必填字段、未知字段、字段类型错误、ID 语法错误，关闭 1008；原始帧超过 524,288 字节关闭 1009。类型/结构正确但语义校验失败的内容（内容类型/格式、选项组合、@/权限、消息业务冲突，以及第 2 节的数量/字符串/内容长度上限）返回 `error` 帧并保留连接，除非实现无法建立请求身份。两类错误不得混淆为“空成功”。
- **版本演进**：v5 内新增可选字段/可选事件类型必须先更新本契约与测试向量；客户端遇到未知 `type`/未知字段必须 fail-closed（不静默忽略）。本文件中冻结的字段/帧/类型不能用一个非兼容的静默变更替代；必须更新 OpenSpec 与验收重新验证。
- **同步边界**：唯一最终 `/v1/sync`（2.4/2.5）是关系、联系人、群/成员、会话/设置、本人资料/设置、通知接收设置、搜索/历史恢复等非消息权威集合的恢复路径；本文件不定义其 token/页段。旧 token 兼容/reset 分支不是要求，由 2.4 直接删除并替换为最终 token。WS 事件是加速，不是这些权威集合的唯一来源；客户端断线重连后必须通过最终 `/v1/sync` 和 `after_change`/历史补拉恢复，不得把 WS 游标或 `event_id` 当同步游标。
- **HTTP 边界**：批量发送、业务通知发送、消息历史/搜索、撤回/删除/清除、会话设置/清除、关系/群/资料设置、在线状态授权查询、流式追加/读取/状态、对象上传/访问、推送令牌/角标/通知设置等由各自的 HTTP 合同和 `/v1/sync` v5 处理；WS v5 不新增这些能力的客户端命令。流式创建通过普通 `message.send` 的内容类型 `stream` 体现。

## 7. 消息处置、在线状态与错误语义摘要

- 历史/持久消息、非历史/仅在线消息、Typing 的分类由服务端按任务 3.2 的 Options/处置矩阵计算；客户端 metadata 只提供允许的声明，服务端可覆盖。`room_seq` 只在已分配序号的消息事件中出现；Typing 事件不得有 `room_seq`。
- 有效 metadata（含 `options` 的 11 个布尔键）必须在 `message.created`、`message.ephemeral`、`stream.completed` 中提供；客户端必须按当前成员/ACL 版本应用推送，对未知/不满足版本的数据 fail-closed，不把缺失的帧当作删除或成功。
- 在线状态是有效连接租约的按平台投影，不是客户端心跳声明；后台状态仅影响通知目标。订阅/取消/后台状态都不得泄露其他用户的设备/session/token/连接标识。
- 在线推送可以丢失，永久的用户事实只能通过历史/同步/HTTP 读取收敛；`message.accepted` 只代表队列接受，`stream.chunk.end=true` 只代表发送方结束，`stream.completed` 才代表流式终态已持久化。客户端必须以此区分“待发—接受—序号/推送—持久化/终态”。
- 错误码与重试语义见 4.10；不得以成功/空/伪造值掩盖权限、依赖或存储失败。

## 8. 能力规格对应

完整逐条矩阵在 [测试向量的 `capability_matrix`](../../syncwave-rust/tests/fixture/ws_v5_contract.json) 中：每条包含 `spec`、`requirement`（与 8 个 spec 的 `### Requirement:` 标题逐字一致）、`coverage`（`ws`/`sync`/`http`/`service`/`ui`）和引用的向量 ID。`ws` 条目必须至少引用一个测试向量；非 `ws` 条目明确由同步/HTTP/服务/客户端验收承担，不在本 WS 帧契约中重复定义。概述：

| spec | WS v5 中的主要覆盖 | 其余权威路径 |
|---|---|---|
| `openim-identity` | v5 连接/票据门禁、连接就绪、在线状态订阅/快照/更新、后台状态 | 账户/资料/设置/通知账号/多端 session 通过 HTTP 与 `/v1/sync` v5 |
| `openim-relationships` | 无新增 WS 帧；好友门禁/隐私由 HTTP 错误与在线层拒绝 | 关系查询/申请/黑名单/增量由 HTTP 与 `/v1/sync` v5 |
| `openim-groups` | 留言/推送的成员/ACL 版本、禁言/发送拒绝错误 | 群资料/申请/成员/角色/公告通过 HTTP 与 `/v1/sync` v5 |
| `openim-conversations` | 消息 `read`/`read.updated`、序号/已读边界、后台状态对推送候选的影响 | 会话设置/清除/隐藏/保留通过 HTTP 与 `/v1/sync` v5 |
| `openim-messages` | 扩展 metadata/options、created/accepted、ephemeral/Typing、撤回更新、stream 在线帧 | 历史/搜索/删除/清除/流式追加读取通过 HTTP、历史与 `/v1/sync` v5 |
| `openim-notifications` | 后台状态、消息 metadata/options 中的离线推送信息 | 令牌/供应商/角标/失败任务由 Notifications HTTP/服务实现 |
| `openim-object-files` | 附件消息经 `message.*` 携带 Files 引用与撤回更新；不复制对象内容 | 上传/签名/URL/清理/引用对账通过 Files HTTP 与真实 MinIO |
| `openim-client` | 全部 v5 帧使用、strict parser、版本拒绝、流式/在线状态/错误呈现 | 同步/HTTP 与 Electron UI/打包验收 |

## 9. 测试向量与验证

- 机器可读向量：[`syncwave-rust/tests/fixture/ws_v5_contract.json`](../../syncwave-rust/tests/fixture/ws_v5_contract.json)。包含：
  - `subprotocol_cases`：唯一当前握手与非法/缺失/重复/列表/大小写/空格拒绝；
  - `frame_types` 与 `frames`：每个客户端/服务端帧的 v5 有效样例（含 metadata/options、ephemeral、stream、presence、错误/心跳）；
  - `capability_matrix`：8 个 spec 的 44 条 Requirement 的逐条映射与向量引用。
- 可执行测试位于 `syncwave-rust/services/realtime/src/protocol_v5.rs` 的 `#[cfg(test)]` 模块：加载当前契约的向量与 8 个 spec 文件，执行当前子协议门禁、当前帧版本门禁、向量结构/帧类型/能力矩阵覆盖断言。真实 Gateway 升级、ticket 消费前拒绝和完整字段解析测试由任务 2.2/2.3/2.6 完成，不能用本节的单元测试替代最终真实 Gateway 验收；当前契约向量与可执行协议测试只保留当前最终版本，旧版本专用向量/测试已按最终化任务删除或替换，保留的拒绝用例只验证当前契约的统一输入校验。
- 测试向量与 OpenSpec 规格标题逐字比对；任何 cap 矩阵条目缺失、重复、引用不存在向量、`ws` 条目没有向量，或规范新增要求未映射，测试必须失败。任务 2.1 的执行证据见 [Phase 1 REPORT](evidence/openim-im-parity/phase1/20261217/REPORT.md)。
- 任务 2.8 真实跨进程协议验收（2026-12-18）：使用标准 WebSocket 客户端进程（Node v24，`ws28_e2e.mjs`）连接两个真实 Realtime Gateway，验证当前 v5 子协议协商、`connection.ready`、`ping`/`pong`、`message.created` 的完整 data 字段及事件信封；同一用户 A1/A2 分别经 Gateway A/B 同时收到消息；E2E 实际移除 Gateway A 后 A1 以真实关闭事件断开，经 Gateway B 重连并用历史恢复离线消息，再收到后续消息。真实消息链为 Collaboration/msgtransfer/msgpersist/realtime-push，PostgreSQL 核对 3 条消息序号 1..3。证据见 [任务 2.8 REPORT](evidence/openim-im-parity/phase2/20261218-ws-v5-cross-process/REPORT.md)。该客户端是标准 WebSocket 客户端而非参考 Web/Electron SPA；后者 v5 parser/UI 迁移与最终界面/入口清理仍归 11.x/11.16（2.6/2.7 已完成协议解析器与协议/同步测试），未在本轮声称完成。本轮未覆盖 ephemeral/updated/stream/presence 的跨进程客户端用例；它们分别归 2.3/4.7/8.x，不能由本报告替代。
- 任务 2.3 客户端发送/帧接入验收（2026-12-19）：补齐 Gateway 对 WS `message.send` 客户端 `metadata` 的严格解析与转发，并把已认证连接租约的 `sender_platform` 传入 Collaboration 内部接受入口；省略 metadata 时默认 `client_format_version=1`，客户端 metadata 中的服务端/未知字段按协议拒绝。真实双 Gateway 标准 WS 客户端 E2E 验证 full/minimal send、`message.accepted`（无 room_seq）→`message.created`（三连接跨节点、room_seq 递增）、真实撤回的 `message.updated`、`is_online_only` 的 `message.ephemeral`（无历史/无序号）以及协议 1008 与语义 `invalid_request` 连接保留；Realtime lib **98/98**、Collaboration lib **70/70**。流式帧与 presence 帧实现本轮未改，分别继续由任务 8.13/8.15 与 4.7 的真实双 Gateway 证据覆盖。证据见 [任务 2.3 REPORT](evidence/openim-im-parity/phase2/20261219-ws-v5-frame-dispatch/REPORT.md)。
- 任务 2.6 协议解析器最终化（2026-12-19）：参考 Web/Electron 与 Gateway 协议解析器只接受 `syncwave.ws.v5`；删除契约向量/解析器测试中的旧版本专用握手与帧拒绝、`message.persisted` 分支，以及参考客户端旧本地 ACK/缺失 `contentType` 兼容迁移；保留通用非当前版本/非法帧/非法 ID 的当前契约拒绝。Web typecheck、Web 单测 **123/123**、Node v5 契约 **3/3**、Realtime lib **98/98**、Rustfmt 与真实服务构建通过；真实隔离 130 栈双 Gateway 当前协议集成 **2/2**。既有 11.2 打包 Electron Main 协议 fixture 1/1 仅作补充回归，不是当前包最终验收。任务 2.7 的同步测试/验收清理见下一条；任务 2.6 证据见 [任务 2.6 REPORT](evidence/openim-im-parity/phase2/20261219-ws-v5-final-parser-cleanup/REPORT.md)。
- 任务 2.7 协议/同步测试与验收清理（2026-12-19）：Web 同步/协议/聊天/Sticker E2E 断言、Realtime BFF sync 测试及 Identity/Conversations/Message pipeline 验收计划删除旧 v2/v3/v4 token、旧 ACK/待发迁移和旧版本专项断言；当前 v5 token/页段/非当前统一拒绝测试保留。真实隔离 131 栈双 Gateway E2E **2/2** 覆盖发送接受、room_seq 1→2、在线推送、历史持久化与 `/v1/sync` v5 两轮；PostgreSQL 实测 2 条消息（seq 1..2、1 撤回）与 `rooms.last_seq=2`。Web typecheck、Web 单测 **123/123**、Realtime lib **98/98**、Rustfmt 通过；未改生产代码。证据见 [任务 2.7 REPORT](evidence/openim-im-parity/phase2/20261219-sync-final-contract/REPORT.md)。
- 本契约的有效期绑定当前 HEAD/证据；实现/环境变更后必须按项目标准重跑当前最终契约相关真实依赖验收。旧版本证据（旧 WS/同步/最终验收快照）只作档案，不因本文件存在而重新变为有效。

## 10. 后续任务边界

- 任务 2.2：Gateway 唯一最终子协议协商、非当前协议统一校验拒绝、票据校验、连接/心跳/断开和真实协议测试。
- 任务 2.3（2026-12-19 已完成）：message.send/accepted/created/updated、ephemeral、stream 帧接入 Gateway/客户端发送路径；presence 帧由任务 4.7 接入；字段形状保持不变，详见 [任务 2.3 REPORT](evidence/openim-im-parity/phase2/20261219-ws-v5-frame-dispatch/REPORT.md)。
- 任务 2.4/2.5：唯一最终 `/v1/sync` token/组合游标和权威集合页段；本文件不定义。
- 任务 2.6（2026-12-19 已完成）：参考 Web/Electron 与 Gateway 协议解析器收口到唯一最终 v5；旧版本专用握手/帧拒绝向量、旧解析器测试分支和旧本地 ACK/contentType 兼容迁移已删除，详见 [任务 2.6 REPORT](evidence/openim-im-parity/phase2/20261219-ws-v5-final-parser-cleanup/REPORT.md)。任务 2.7（2026-12-19 已完成）：同步/协议测试与验收计划中的旧版本断言已清理，当前最终契约真实发送/序号/持久化/推送/同步证据已重跑，详见 [任务 2.7 REPORT](evidence/openim-im-parity/phase2/20261219-sync-final-contract/REPORT.md)。任务 2.8 的真实 Gateway + WebSocket 客户端跨进程连接恢复/多设备测试已完成（见 [任务 2.8 REPORT](evidence/openim-im-parity/phase2/20261218-ws-v5-cross-process/REPORT.md)）；参考 Web/Electron parser 和 SPA/Electron UI 的迁移仍不等同于 2.8。
- 内容类型注册表、Options/处置矩阵、消息搜索/删除/清除接口、流式 HTTP 追加/读取、presence 授权/查询端点分别由任务 3.2、4.7、8.x 冻结；这些任务必须引用本文件，不能发明与这里冲突的 WS 帧/字段。
