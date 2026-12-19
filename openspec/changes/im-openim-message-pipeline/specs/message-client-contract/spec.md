# Spec Delta

> **历史档案说明（2026-12-18，用户单一最终版本指令）**：本规格是历史客户端契约档案；其中 v3/v4/v5 兼容/拒绝、旧客户端迁移、旧本地待发记录兼容等要求不再作为当前要求。当前唯一最终客户端协议与测试以 `openim-im-parity` 的唯一最终契约原则为准，协议/同步/事件/指纹直接实现最终形态，不保留双版本/旧版本分支。

## Purpose

定义 Syncwave 客户端与 v5 Realtime 协议在“队列确认而非数据库确认”语义下的行为：发送确认、待发核对、消息推送、序号缺口补齐、历史与同步恢复，以及撤回、已读和临时/仅在线消息的客户端边界。历史/持久消息沿用待发核对、`room_seq` 缺口检测和持久化恢复；临时/仅在线消息只走 v5 `message.ephemeral` 在线路径，不进入历史、搜索、未读、连续序号或同步。

> 任务 3.8 对齐修订（2026-12-18，openim-im-parity）：原 v4 子协议、v4 帧和 `/v1/sync` v4 断言由 v5 取代；队列接受、无 `room_seq`、无 `message.persisted`、待发核对、缺口恢复等断言保留，并扩展为 metadata/服务端 Options、`message.ephemeral` 和持久/临时消息区分。v5 客户端/同步的完整接入由 openim-im-parity 2.3–2.8/11.x 负责，本文件不把 v4 证据当作 v5 通过。旧 v4 断言的失效映射见 [EVIDENCE-INVALIDATION](../../../../../docs/engineering/evidence/openim-im-parity/phase0/20261217/EVIDENCE-INVALIDATION.md)、[design](../../design.md) 与 [WS v5 协议契约](../../../../../docs/engineering/openim-ws-v5-protocol-contract.md)。

## ADDED Requirements

### Requirement: WebSocket 协议 v5 与消息接受入口
Realtime WebSocket SHALL 只协商 `syncwave.ws.v5` 子协议，所有客户端与服务端帧的 `version` MUST 为 5；v4、v3 子协议/帧和混合版本 MUST 被拒绝，不得降级连接。新消息可以通过 WebSocket `message.send` 帧或 HTTP 消息接受入口发送，两者 MUST 进入同一消息接受流水线并拥有相同的幂等与接受语义。服务端 MUST NOT 发送 `message.persisted` 帧，也 MUST NOT 在任何发送确认中返回 `room_seq`。HTTP 成功响应的字段契约 MUST 为 `message_id`、`room_id`、`client_msg_id`、`created_at`；WebSocket 成功帧 MUST 为 `message.accepted`，包含 `type`、`version=5`、`request_id`、`message_id`、`room_id`、`client_msg_id`、`created_at`、`server_time`。接受确认只表示持久队列已接受命令，不表示 PostgreSQL 已提交、已进入历史或已离线送达；后续处置由服务端 Options 分类决定（持久消息产生 `message.created`，临时/仅在线消息产生 `message.ephemeral`）。

#### Scenario: v5 子协议握手
- **WHEN** 客户端在升级请求中只提供一个 `syncwave.ws.v5` 子协议
- **THEN** Gateway 以 v5 完成连接，之后所有帧都声明 version=5
- **AND** 客户端提供的 v4/v3 子协议、重复子协议、列表/大小写变体或混合版本被拒绝，不建立降级连接

#### Scenario: WebSocket 发送成功
- **WHEN** 客户端通过 v5 `message.send` 提交一条合法消息且消息队列接受成功
- **THEN** 客户端收到 `message.accepted`，其 `request_id` 与发送请求对应，包含 `message_id` 与 `created_at` 但不包含 `room_seq`

#### Scenario: HTTP 发送成功
- **WHEN** 客户端通过 HTTP 消息接受入口提交一条合法消息且消息队列接受成功
- **THEN** 客户端收到包含 `message_id`、`room_id`、`client_msg_id`、`created_at` 的成功响应且不含 `room_seq`

#### Scenario: 旧帧不再出现
- **WHEN** 任一发送入口完成接受或后续阶段失败
- **THEN** 服务端不发送 `message.persisted`，客户端也不得以等待该帧作为发送成功条件

### Requirement: v5 发送 metadata、服务端 Options 与幂等
v5 `message.send` SHALL 允许可选的客户端 `metadata`，且只允许 `is_online_only`、`not_offline_push`、`at_user_id_list`、`at_all`、`attached_info`、`ex`、`offline_push_info`、`client_format_version`；未知字段、`metadata: null`、把 `sender_platform`/`options` 等服务端字段放入客户端 metadata MUST 被拒绝。服务端 MUST 按内容种类、允许的客户端声明、私聊与通知策略重新计算完整 11 个 Options，并在 `message.created`/`message.ephemeral` 的 server metadata 中返回规范值；客户端 MUST NOT 直接提交或覆盖 Options。同一 `(room_id, sender_id, client_msg_id)` 的重试 MUST 继续使用带版本的请求指纹：v2 覆盖内容与影响语义的客户端 metadata，旧 v1 记录/行按旧公式和旧 metadata 默认条件兼容；同键不同内容、不同 metadata 或不同有效选项 MUST 返回 `message_conflict`，不重新入队、不分配第二个序号、不再次预留文件。非法 metadata、@、选项或权限 MUST 在入队前拒绝且无序号/缓存/推送副作用。精确字段与 Options 规则见 [WS v5 协议契约](../../../../../docs/engineering/openim-ws-v5-protocol-contract.md)、[Options/处置契约](../../../../../docs/engineering/openim-message-options-disposition-contract.md) 与 [指纹 v2 契约](../../../../../docs/engineering/openim-message-fingerprint-v2-contract.md)。

#### Scenario: 合法 metadata 被规范化
- **WHEN** 客户端发送带合法 `at_user_id_list`、`ex`、`offline_push_info`、`is_online_only`/`not_offline_push` 声明的消息并获队列接受
- **THEN** 服务端事件 metadata 包含规范化字段和完整 11 键有效 Options，客户端可据其呈现/更新消息
- **AND** 客户端提交的声明不能绕过服务端对 Options 的重算与权限校验

#### Scenario: 客户端伪造服务端 metadata
- **WHEN** 客户端在 `message.send` metadata 中提交 `sender_platform`、`options` 或其他服务端字段
- **THEN** 协议/接受校验拒绝该请求，不产生消息、序号、缓存或推送

#### Scenario: 同键不同 metadata
- **WHEN** 发送方对已接受的幂等键提交不同且影响语义的 metadata 或选项声明
- **THEN** v2 请求指纹不同，系统返回 `message_conflict`，原消息保持不变且不产生新消息
- **AND** 旧 v1 记录在旧 metadata 默认条件成立时仍按 v1 指纹返回原接受身份

### Requirement: 待发记录、核对与重试
对历史/持久消息，客户端 MUST 在发送前建立本地待发记录，并在收到接受确认后记录 `message_id` 与 `created_at`，但 MUST NOT 仅凭接受确认创建已确认顺序的正式消息、删除待发记录或显示为已完成推送。待发记录 MUST 保持到官方 `message.created`（或包含同一 `client_msg_id` 的同步/历史结果）到达后按 `client_msg_id` 核对删除；若官方消息先于接受确认到达，客户端 MUST 能够直接完成核对且不重复显示。发送结果未知或服务端返回可重试错误时，客户端 MUST 保持待重试/未知状态并用相同 `client_msg_id`、相同内容指纹重试；收到永久拒绝错误时 MUST 标记失败且不得用同一幂等键自动产生新内容。客户端 MUST NOT 因撤回、重连或同步竞争而删除仍可能已被接受且尚未核对的待发记录。临时/仅在线消息没有持久官方结果，其发送/展示/清理边界见“临时/仅在线消息的客户端边界”。

#### Scenario: 接受后等待官方消息
- **WHEN** 客户端收到持久消息的合法接受确认，但官方 `message.created` 尚未到达
- **THEN** 待发记录保留为等待核对状态，不因缺少 `room_seq` 被判为协议错误
- **AND** 官方消息到达后按 `client_msg_id` 与 `message_id` 核对并只移除对应待发记录

#### Scenario: 官方消息先于接受确认
- **WHEN** 由于并发/恢复原因，官方 `message.created` 先于发送接受确认到达客户端
- **THEN** 客户端先按官方消息核对并移除相应待发记录，随后到达的接受确认不会重新创建待发记录或显示第二条消息

#### Scenario: 结果未知的同键重试
- **WHEN** 接受确认丢失或服务端返回可重试的进行中/依赖错误
- **THEN** 客户端把记录保持为可重试/未知状态，并用原 `client_msg_id` 与相同内容重试
- **AND** 重试最终收到原接受确认或官方消息时不会显示重复消息

#### Scenario: 永久拒绝
- **WHEN** 服务端永久拒绝该发送（例如权限、内容或冲突错误）
- **THEN** 客户端将该记录标记失败并保留明确的错误原因，不自动以该幂等键创建不同内容的新消息

### Requirement: v5 消息帧、幂等合并与顺序
`message.created` 与 `message.updated` 帧 MUST 使用 v5 `event_id` 与 `data` 结构。`message.created` 的 data MUST 包含 `message_id`、`room_id`、`room_seq`、`sender_id`、`client_msg_id`、`message_version`、`content_type`、`content`、`created_at`、`room_acl_version`、`metadata`，MUST NOT 包含 `change_cursor`；持久化变更游标由同步结果提供。`message.ephemeral` 的 data MUST 包含 `message_id`、`room_id`、`sender_id`、`client_msg_id`、`content_type`、`content`、`created_at`、`room_acl_version`、`metadata`，MUST NOT 包含 `room_seq`、`message_version`、`change_cursor`；它是无历史、无连续序号的在线事件。`message.updated` MUST 继续包含 `message_id`、`room_id`、`room_seq`、`message_version`、`change_cursor`、`room_acl_version`、`recalled_at`、`recalled_by`，不包含正文，且仅表示撤回。客户端 MUST 以 `message_id`（及必要的消息版本）幂等合并重复或迟到帧，以 `room_seq` 判断历史/持久消息的房间内先后；重复帧、乱序帧和同一版本重复更新 MUST NOT 形成重复消息、回退版本或重复撤回提示。客户端 MUST 校验服务端 metadata/Options 与事件类型一致性，未知字段/未知帧类型按 v5 协议 fail-closed。

#### Scenario: 重复创建帧
- **WHEN** 同一 `message_id` 的 `message.created` 因队列重试到达多次
- **THEN** 客户端只保留一条结果，其序号、内容与版本一致

#### Scenario: 乱序创建帧
- **WHEN** 同一房间的较新 `room_seq` 帧先于较旧帧到达
- **THEN** 客户端按 `room_seq` 排序/插入，不把较旧消息显示在较新消息之后，也不永久丢弃较旧消息

#### Scenario: 撤回帧与创建帧竞争
- **WHEN** `message.updated` 在同一消息的 `message.created` 之前或之后到达
- **THEN** 客户端按消息版本/`room_seq` 合并，最终保留撤回状态或触发缺口补齐，不把已撤回内容重新显示为正常正文

#### Scenario: 创建帧不含游标
- **WHEN** 客户端解析 v5 `message.created` 帧
- **THEN** 缺少 `change_cursor` 不构成协议错误，客户端不要求创建帧携带持久化变更游标

#### Scenario: 临时事件没有序号
- **WHEN** 客户端解析 v5 `message.ephemeral` 帧
- **THEN** 帧中不出现 `room_seq`、`message_version` 或 `change_cursor`，客户端不得将其插入房间连续序号或等待这些字段

### Requirement: 序号缺口检测与恢复
客户端 MUST 为历史/持久消息在已进入稳定处理状态的房间中检测 `room_seq` 缺口；发现缺口或无法确定连续性时 MUST 通过房间历史/`after_seq` 读取（可包含已接受但尚未持久化的历史/持久消息）补齐，并按 `room_seq` 合并。临时/仅在线消息不在该序号空间中，不得触发/填补持久序号缺口。客户端 MUST NOT 仅因收到一条较新序号的消息就永久跳过其前面的已接受持久消息。补齐可因依赖暂时不可用而重试，最终 MUST 通过推送、历史或 `/v1/sync` v5 收敛；客户端 MUST NOT 把一次临时失败当作永久空洞。同步、历史与实时帧的合并 MUST 以正式消息身份和序号去重；v4 同步 token 的处理按 openim-im-parity 2.4/2.5 的 v5 同步契约执行。

#### Scenario: 检测到序号缺口
- **WHEN** 客户端已经对某房间建立了连续的已知持久序号，随后收到的 `message.created` 的 `room_seq` 大于已知连续上界加一
- **THEN** 客户端请求缺失区间并在合并后才把该房间连续上界推进到新的最高序号

#### Scenario: 已接受但尚未落库的缺口补齐
- **WHEN** 缺口消息是历史/持久消息，已被接受、可在读取路径中取得，但尚未在持久化同步日志中出现
- **THEN** 客户端仍能补齐该区间，而不会等待它再次被推送后才消除空洞

#### Scenario: 补齐暂时失败
- **WHEN** 历史读取因依赖错误暂时失败
- **THEN** 客户端保留缺口与待补状态并重试；后续同步/推送到达时仍按同一序号规则合并，不把失败区间标为已完整

### Requirement: 同步与历史中的待发核对
`/v1/sync` v5 的组合游标与持久化房间变更语义 SHALL 继续作为历史/持久消息的恢复路径；客户端 MUST 继续处理其重置/过期和分页语义。新持久消息可以在 `/v1/sync` 的持久化内容中出现之前先通过接受确认与实时推送被客户端看到；客户端 MUST 能把这几种来源按 `message_id`、`client_msg_id` 与 `room_seq` 合并。客户端 MUST 在重连、校准或历史加载后对已接受但尚未核对的持久待发记录进行有限核对，最终用官方消息删除待发记录；不能依赖仅一次实时帧到达来保证核对。临时/仅在线消息 MUST NOT 被等待从同步或历史中恢复，也不得由这些路径写入历史/未读/序号。

#### Scenario: 推送丢失后经同步恢复
- **WHEN** 一条历史/持久已接受消息的实时推送到达前连接断开，重连后的 `/v1/sync` v5 或历史恢复返回该消息
- **THEN** 客户端将消息以正式状态合并，并按同一 `client_msg_id`/`message_id` 清理对应待发记录

#### Scenario: 同步先于消息持久化完成
- **WHEN** 客户端在一次同步时尚未看到仍在待持久化的历史/持久已接受消息
- **THEN** 客户端不把它误判为永久不存在；后续推送、历史补齐或下一次同步到达后仍建立正式消息

#### Scenario: 成员可见边界
- **WHEN** 历史、同步或实时帧返回的消息不属于当前成员的可见范围（例如序号不大于其 `join_seq`）
- **THEN** 客户端不展示该消息，且保持其对当前房间/成员会话的正确重置或刷新语义

### Requirement: 已读回执与撤回兼容
客户端的 `message.read` 帧 MUST 使用 v5，并只提交不高于服务端当前房间序号的已读值；服务端返回的 `read.updated` MUST 使用 v5 且保持 `last_read_seq` 单调。临时/仅在线消息没有房间序号，不参与已读回执或缺口补齐。消息撤回成功响应 MUST 继续返回已更新的消息实体，其他在线设备通过新的 v5 `message.updated` 推送或同步更新；撤回失败，包括目标消息已被接受但尚未持久化而服务端返回可重试结果时，客户端 MUST NOT 将本地消息显示为已撤回。客户端 MUST 正确处理撤回推送到达时本地尚无该消息的情况，并由历史/同步补齐后收敛。目标只存在临时/仅在线路径时不被本撤回合同当作可撤回的持久消息。

#### Scenario: 已读值超过当前序号
- **WHEN** 客户端提交的 `last_read_seq` 大于服务端 Redis 当前房间序号
- **THEN** 服务端拒绝越界请求，客户端保持原已读状态并在刷新后重新读取上界

#### Scenario: 撤回由 HTTP 响应先行确认
- **WHEN** 发起撤回的客户端收到同步调用返回的已撤回消息实体
- **THEN** 客户端立即按消息实体/版本更新本地消息，且后续推送/同步重复帧不产生重复撤回或版本回退

#### Scenario: 其他设备的撤回推送
- **WHEN** 发起撤回的设备以外的在线设备收到 v5 `message.updated` 撤回帧
- **THEN** 设备按消息版本与序号应用撤回，不显示撤回前正文

#### Scenario: 撤回推送早于本地拥有该消息
- **WHEN** 在线设备尚未缓存某消息就收到其撤回帧
- **THEN** 客户端不把撤回帧当作普通消息正文显示，并在后续历史/同步补齐后保持撤回状态

### Requirement: 协议升级与本地待发状态兼容
客户端在升级到 v5 后 MUST 不再接受 v3/v4 服务端帧，并 MUST 迁移或丢弃无法安全解释的旧本地待发记录，不得静默丢弃可能已被消息队列接受的发送。旧 v3 的 `message.persisted` 确认和 v4 的 accepted 记录不能再用于决定 v5 发送的持久化成功；本地保存的旧 ACK 形状 MUST 被识别为不再具有 v5 顺序/持久化含义，并转入可核对/可重试状态或经用户确认清理。升级不得让同一 `client_msg_id` 在重试时产生不同内容指纹。

#### Scenario: 旧本地待发记录
- **WHEN** 客户端启动时发现本地存在带 v3 `message.persisted` 或 v4 accepted ACK 的待发记录
- **THEN** 客户端不把它当作 v5 已确认消息显示，也不自动重复发送不同内容
- **AND** 客户端通过 v5 官方消息/同步核对或明确的恢复流程处理该记录

#### Scenario: 混合版本服务端帧
- **WHEN** 客户端在 v5 连接上收到 version=3/4 或 `message.persisted` 帧
- **THEN** 客户端将其视为协议错误，不使用其中字段更新待发或消息状态

### Requirement: 临时/仅在线消息的客户端边界
客户端 SHALL 将服务端 `message.ephemeral` 视为无历史的在线事件：MUST NOT 将其加入消息历史、搜索、未读计数、房间连续序号或持久化缓存，不得等待 `room_seq`/`change_cursor` 或后续 `message.created`。`message.ephemeral` MUST 包含 `message_id`、`room_id`、`sender_id`、`client_msg_id`、`content_type`、`content`、`created_at`、`room_acl_version`、`metadata`，并 MUST NOT 包含 `room_seq`、`message_version`、`change_cursor`；客户端 MUST 校验 metadata 与事件类型/Options 一致性。客户端不得假设发送者自身一定收到该事件；`is_sender_sync=false` 时发送者仍以 `message.accepted` 作为在线/临时接受结果。临时消息没有历史/同步恢复路径，断线或漏帧不得被补造成历史消息。对 Typing、客户端声明 `is_online_only` 或已收到 `message.ephemeral` 的发送，客户端 MUST NOT 保留为等待持久官方结果的永久待发记录；具体本地展示与清理状态机由 openim-im-parity 2.3/11.x 实现。

#### Scenario: 临时事件不改变历史与未读
- **WHEN** 客户端收到一条合法的 `message.ephemeral` 帧
- **THEN** 该消息不出现在历史、搜索、未读计数、房间连续序号或持久化缓存中
- **AND** 客户端不得因为没有 `room_seq`/`change_cursor` 而等待或伪造 `message.created`

#### Scenario: 发送者不假设收到临时事件
- **WHEN** 消息为临时/仅在线且 `is_sender_sync=false`
- **THEN** 发送者仍以接受确认作为队列接受结果，不要求收到 `message.ephemeral`，也不得据此显示为历史/持久消息
- **AND** 客户端不得等待 `message.created`、历史或 `/v1/sync` v5 来核销该临时发送

#### Scenario: 临时消息漏帧不能由历史恢复
- **WHEN** 在线连接断开或临时消息在线推送未被接收
- **THEN** 客户端不得在重连后从历史/同步或本地待发中重建该临时消息为历史
- **AND** 已接受确认本身不被当作持久成功或未读事实
