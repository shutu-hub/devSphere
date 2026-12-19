# 会话置顶、免打扰、未读/已读与消息撤回/删除调研

日期：2026-12-16；分支：`refactor`；范围：Phase 0 代码级调研（只读源码）；状态：研究输入，不是最终设计或验收。

本文件对应 [微信式基础 IM 执行计划](../../wechat-im-parity-plan.md) 的“会话状态”和“消息撤回/删除”功能族。源码路径均相对 `research/repos/`，行号绑定下方 commit；本文件只引用现有 P1/G2 规划与实现作为适配输入，不修改代码或 OpenSpec。

## 0. 结论摘要与采用/拒绝

### 0.1 一句话结论

**置顶/免打扰是“每个用户对当前会话的偏好”，不是房间全局字段、不是权限、也不是现有 `room_members.muted_until` 的复用；已读继续以 `room_members.last_read_seq` 为唯一事实，未读由序号差派生；撤回继续使用现有 `messages.recalled_at/recalled_by + version + room_events + outbox` 模型，不引入独立 tombstone 表或硬删除。**

### 0.2 推荐冻结的结论（供 lead 修订后冻结，不是本文自行冻结）

| 主题 | 采用 | 拒绝/不在本轮 |
| --- | --- | --- |
| 置顶存储 | 在 `room_members` 当前 active 行的偏好状态中增加 `pinned boolean`；不建新表，不放进 `rooms` | 客户端本地状态；房间全局置顶；把置顶做成通用 JSON tag（Synapse 式） |
| 免打扰存储 | 同一状态增加 `notifications_muted boolean`，与 `muted_until`（群禁言）分开 | 复用/重命名 `muted_until`；把免打扰当成不能发消息；在客户端本地静默丢弃消息 |
| 排序 | 置顶优先，其后按现有 `(last_activity_at DESC, id DESC)`；由持有完整目录的客户端排序 | 复制 `last_activity_at` 或维护 per-user 排序表；改变现有 `GET /v1/rooms` 游标语义 |
| 置顶上限 | 本轮不设产品上限；调研的四个实现均未发现 pin/favorite 数量上限或服务端计数校验 | 凭直觉加 10/20 之类的上限；为“上限”新增计数表/索引 |
| 已读/未读 | 保留 `last_read_seq` 单调、不可越过 `last_seq`、发送者同事务推进自己已读；`has_unread` 保持派生 | 新增 per-user unread 计数器；免打扰清零未读；置顶改变已读 |
| 未读数 | 如产品需要数字，按 `last_seq - last_read_seq` 派生返回（本轮可只保留 `has_unread`）；不存冗余计数 | 物化 unread_count；把“通知计数”和“未读消息计数”混为一谈 |
| 免打扰与通知 | 现在只保存状态与 UI 指示；Notifications 服务尚未进入本项目，不能宣称已经抑制离线推送 | 用 mock/前端定时器冒充通知抑制；在 Realtime/Collaboration 复制第二份通知规则 |
| 撤回 | 沿用现有 P1：仅原发送者、仅消息可见且发送者仍是 active 成员、幂等、读取后仍全局生效、原 `room_seq/client_msg_id/request_hash/最小ACK身份` 不变；无服务端时限；群主/管理员不能撤回他人 | 为“微信 2 分钟”直接改 P1 语义；新增管理员撤回；新增独立 tombstone 表；物理删除 |
| 消息删除/清理 | 本轮不做硬删除、不做仅我可见删除；撤回清正文但保留消息行 | 删除 message 行造成序号空洞；用 `recalled_at` 同时表示管理员删除和撤回；擅自裁剪 `room_events` |
| 跨设备/同步 | 置顶/免打扰随现有 `/sync` 房间摘要返回，不需要新页段、`v3` token 或新 WS 帧；建议增加 `preferences_version` 以拒绝迟到快照 | 建 per-device 投影；为两个偏好另开同步协议；直接把偏好变更写成 `room_events`/`user_control_events`/ACL 变更 |
| 消息删除的清理 | 记录为后续独立变更：若要硬删除/保留策略，必须先定义序号 floor、ACK 身份、after_change 覆盖与 reset 语义 | 在 Wave 2 顺手增加清理 Worker |

### 0.3 关键代码发现（会直接影响我们的边界）

1. **OpenIM 的置顶/免打扰确实是 per-user conversation 状态，但其“会话”与“消息读取序号”分离**：`Conversation` 文档有 `is_pinned`、`recv_msg_opt` 等字段（`open-im-server/pkg/common/storage/model/conversation.go:21-39`），已读序号则通过独立 seq store 存取（`pkg/common/storage/controller/msg.go:589-603`），未读数在读取时用 `maxSeq - hasReadSeq` 计算（`internal/rpc/conversation/conversation.go:173-184`）。这与我们“偏好放成员状态、已读放 `last_read_seq`、未读派生”的拆分一致。
2. **Mattermost 的免打扰会改变“返回给 UI 的未读数”，但不改变成员字段**：channel mute 使用 `notify_props.mark_unread=mention`；`GetChannelUnread` 在 muted 时把 `MsgCount`/`MsgCountRoot` 置 0，但 `MentionCount` 仍保留（`mattermost/server/channels/app/channel.go:2962-2979`）。说明成熟实现区分“服务端事实未读”和“UI 展示未读”。我们在没有 @提及 前，不建议用免打扰去隐藏未读。
3. **Rocket.Chat 的权限删除时间窗是服务端可配置的**：`Message_AllowDeleting_BlockDeleteInMinutes` 默认 0（不限），`canDeleteMessageAsync` 在非 force-delete、无 bypass 权限时按分钟判断（`apps/meteor/server/settings/message.ts:126-134`、`apps/meteor/server/lib/authorization/canDeleteMessage.ts:13-77`）。OpenIM、Mattermost、Synapse 的被检查路径都没有固定时限；因此“召回时限”目前不存在可照搬的统一共识，必须是产品决策。
4. **Synapse 把“撤回”实现为独立的 append-only redaction 事件，读取时投影脱敏；可选后台 censor 才物理覆盖原事件 JSON**（`synapse/handlers/message.py:1842-1901`、`synapse/storage/databases/main/events_worker.py:1510-1580`、`synapse/storage/databases/main/censor_events.py:52-120`）。我们已经用 `room_events` 作为变更日志、`messages.content='' + version` 作为读取投影；不新增 tombstone 表是合理的最小模型。
5. **Rocket.Chat 离开房间会删除订阅行**（`room.service.ts:309-318`），因此该行的 favorite、通知设置、未读/已读状态一并消失；而 Synapse 的房间 tag 存放在与成员关系分离的 account data 中，离开/重入本身不会清除，且房间升级会复制 tag。**重入是否保留偏好没有统一答案**；本轮建议偏好绑定 active membership epoch，重入重置，若产品要保留则改为独立 per-user 会话状态表（见 §4 备选方案）。
6. **消息删除在各项目差异很大**：OpenIM 支持 per-user `del_list` 和物理删除（`internal/rpc/msg/delete.go:67-92`、`pkg/common/storage/controller/msg.go:541-562`）；Mattermost 软删除并保留行内容、另有管理员永久删除（`post_store.go:1003-1088`）；Rocket.Chat 按 `Message_KeepHistory`/`Message_ShowDeletedStatus` 选择克隆历史、隐藏或删除，在不保留历史时同时清 read receipt 和文件（`deleteMessage.ts:30-110`）；Stoat 直接硬删除消息行并广播 `MessageDelete`（`messages/model.rs:1043-1100`）。我们的 `room_seq` 是连续序号、`/after_change` 依赖消息行与事件日志，**不应照搬物理删除或 per-user 删除**。
7. **`room_members.muted_until` 是管理员施加的“禁言”，当前发送路径会返回 `muted` 并阻止新消息；它还会递增 `acl_version`、触发 Router 成员变更事件**（`syncwave-rust/services/collaboration/src/service.rs:1138-1210, 1292-1294`）。免打扰是用户自己的通知偏好，不能进这个路径。这两者在新 UI、API 命名和测试中必须明确区分。

### 0.4 证据仓库与 commit

| 项目 | 检出目录 | commit | commit 日期 |
| --- | --- | --- | --- |
| OpenIM | `research/repos/open-im-server` | `a101d85ec16cc21bec60005169725adc1ae5649a` | 2026-11-10 |
| Mattermost | `research/repos/mattermost` | `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` | 2026-12-15 |
| Rocket.Chat | `research/repos/Rocket.Chat` | `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9` | 2026-12-15 |
| Synapse | `research/repos/synapse` | `be65a8ec0195955c15fdb179c9158b187638e39a` | 2023-12-13 |
| Stoat（Revolt 系） | `research/repos/stoatchat` | `a44d87cb1a37a8ddcda1469e4c5cd953fff9e566` | 2026-12-14 |
| WuKongIM | `research/repos/WuKongIM` | `1db90173645ebfb40b038370bf9f81a781072cd4` | 2026-12-15 |

## 1. 范围与验收问题

### 1.1 绑定范围

- 必做核心：会话置顶、会话免打扰、未读/已读与 `last_read_seq` 边界、消息撤回；并说明消息删除/清理为何不进入本轮。
- 对照必须回答：服务端保存还是客户端本地、跨设备同步、排序/上限、字段/表、免打扰与群禁言区别、撤回时限/权限/幂等/已读后的语义、原消息与变更日志/tombstone、通知/未读数与置顶/免打扰的交互。
- 适配必须回答：能否复用 `rooms/room_members/messages/room_events/user_control_events`；是否新增字段/表；无外键、雪花 ID、无冗余；是否需要物化（置顶排序）；必须补哪条查询/索引/EXPLAIN；同步 token/页增量；不能建 per-device 投影；与现有 Recall/Read/ACL/epoch 语义兼容；并发线性化和失败关闭。
- 不进入本轮：语音/视频、搜索、离线推送、Notifications 服务、消息编辑、群聊禁言权限矩阵的实施（G2 已规划，不属于本 brief）、会话删除/隐藏、消息硬删除/保留策略。

### 1.2 本 brief 的直接验收问题

1. 置顶和免打扰的**唯一可写 owner** 在哪里？能否不新增表？
2. 置顶排序是否必须服务端物化？如果要保证跨设备一致，客户端全目录排序与现有 `/sync` 是否足够？
3. 免打扰与未读、通知的关系是什么？现在没有 Notifications 服务，功能的真实边界是什么？
4. 已读是否继续使用 `last_read_seq`？撤回是否改变已读/未读？新成员重入如何收敛？
5. 撤回是否需要时限、群管理权限、删除 for-me、独立 tombstone 或硬删除？现有 P1 语义是否足够？
6. 两个偏好和已有的 `acl_version`/`membership_epoch`/读取版本如何保护迟到响应？

## 2. 代码证据表

> 行号均为对应 commit 的源码行；仓库目录前缀见 §0.4。每个机制至少三个直接实现，不足处单列为缺口。

### 2.1 会话置顶/收藏（per-user 会话标记）

| 项目@commit | 代码证据 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `pkg/common/storage/model/conversation.go:21-39` | `Conversation` 是 per-user 文档：`owner_user_id`、`conversation_id`、`recv_msg_opt`、`is_pinned`、`max_seq/min_seq` 等；置顶不是房间表字段。 |
| OpenIM `a101d85` | `internal/rpc/conversation/conversation.go:137-221, 540-560` | 读取时把未读写成 `maxSeq - hasReadSeq`；按 `is_pinned` 分入两个 map，各组按最新消息时间倒序后先全部追加 pinned 再 unpinned，最后才分页。排序是读取时组装，未物化 per-user 排序行。注意它用 `map[int64]string` 以时间作 key，同一毫秒会覆盖项（不能照搬）。 |
| OpenIM `a101d85` | `internal/rpc/conversation/conversation.go:647-695`；`internal/rpc/conversation/notification.go:53-60` | `UpdateConversation` 把 `is_pinned`、`recv_msg_opt` 等写入字段 map；置顶没有数量检查。发送 `ConversationChangeNotification` 的路径存在（`SetConversation`/`SetConversations` 等），但 `UpdateConversation` 路径本身未见发送；跨端一致性依赖调用方/其他同步入口。 |
| OpenIM `a101d85` | `pkg/common/storage/database/mgo/conversation.go:34-65, 271-273, 314-329` | 索引是 `(owner_user_id, conversation_id)` 唯一和 `user_id`、`conversation_id`；有 conversation version log 供增量同步，删除会话也记版本。没有 `is_pinned` 专用索引。 |
| Mattermost `ce27e4d` | `server/channels/db/migrations/postgres/000026_create_preferences.up.sql:1-10`；`server/public/model/preference.go:38-40` | favorite channel 存在通用 per-user `Preferences` 表，`category='favorite_channel'`，`name=channelID`，主键 `(userid, category, name)`；不是 `channelmembers` 列，也没有数量约束。 |
| Mattermost `ce27e4d` | `server/channels/app/preference.go:44-84` | 偏好更新持久化后调用 `UpdateSidebarChannelsByPreferences`，并向该用户的连接发布 `preferences_changed` WebSocket 事件，实现跨设备收敛。没有服务端排序或上限逻辑。 |
| Mattermost `ce27e4d` | `server/channels/store/sqlstore/channel_store_categories.go:147-198, 823-833` | sidebar 读取把 `favorite_channel` 偏好与 channel 关联；服务端只保存偏好，列表排序/分组主要在客户端按 category/sidebar 规则完成。 |
| Rocket.Chat `ba1d9c4` | `packages/core-typings/src/ISubscription.ts:11-85`（`f?: boolean` 在第 24 行） | 收藏标记 `f` 在 per-user `Subscriptions` 文档上，而不是 room 上；同一文档还承载 `open`、`alert`、`unread`、`ls`、通知偏好等，说明它把“每用户会话状态”聚合在一行。 |
| Rocket.Chat `ba1d9c4` | `packages/models/src/models/Subscriptions.ts:1330-1342`；`apps/meteor/server/api/v1/rooms.ts:1675-1701`；`apps/meteor/server/meteor-methods/rooms/toggleFavorite.ts:7-20` | `rooms.favorite` API 需已有 subscription；`setFavoriteByRoomIdAndUserId` 只设 `f`（收藏时清 `category`）；无上限；变更通过 subscription change 通道通知。 |
| Synapse `be65a8e` | `synapse/storage/schema/main/full_schemas/72/full.sql.postgres:772-783, 1110`；`synapse/storage/databases/main/tags.py:40-59, 155-235` | per-user room tags：`(user_id, room_id, tag, content)`，有 `(user_id, room_id, tag)` 唯一约束（full.sql:1110），`room_tags_revisions` 维护 per-user/room stream 版本。服务器不认识 favorite/pin 语义，只提供通用 JSON tag；`m.favourite` 是 Matrix 客户端的约定。 |
| Synapse `be65a8e` | `synapse/handlers/sync.py:2459-2476`；`synapse/handlers/account_data.py:328-340`；`synapse/rest/client/tags.py:47-97` | tags 随 `/sync` 的 room account data 下发；增量通过 account data stream 的 revisions 检测；PUT/DELETE tag 仅允许用户操作自己。没有服务端置顶排序或数量限制。 |
| Stoat / WuKongIM | 本次源码检索未找到 conversation pin/favorite 的实现 | 记为缺口；不把 message pin 或 channel unread 冒充会话置顶。 |

**结论（置顶）**：至少三个实现都把“置顶/收藏”保存为 per-user 状态并跨设备同步；但除 OpenIM 的读取时 pinned-first 排序外，其余实现把排序交给客户端/侧栏。被检查的四个项目都没有置顶数量上限。Synapse 的通用 tags 证明可行但缺乏类型/约束，不适合我们的显式字段、无外键、可验证模型。

### 2.2 免打扰（通知偏好）与群禁言（发送权限）的区别

| 项目@commit | 代码证据 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `pkg/common/storage/model/conversation.go:21-39`（`RecvMsgOpt` 第 27 行、`IsPinned` 第 28 行）；`internal/rpc/msg/verify.go:176-214` | `recv_msg_opt` 是会话级偏好：`ReceiveNotNotifyMessage` 只关闭离线推送；`NotReceiveMessage` 按内容类型决定是否不投递（特殊类型仍投递）。它不阻止发送。 |
| OpenIM `a101d85` | `internal/rpc/msg/verify.go:118-137`；`internal/rpc/group/group.go`（成员 `MuteEndTime` 模型在 `pkg/common/storage/model/group_member.go:31`）；`internal/api/group.go:105-118` | 群禁言是成员关系上的 `MuteEndTime`，发送者在群内且非 owner/admin 时若 mute 未过期直接 `ErrMutedInGroup`；全员禁言 `GroupStatusMuted` 只允许 owner/admin。它由管理员操作、阻断发送，与用户自己的 `recv_msg_opt` 完全不同。 |
| Mattermost `ce27e4d` | `server/public/model/channel_member.go:14-29, 55-72, 210-311`；`server/channels/db/migrations/postgres/000050_create_channelmembers.up.sql:1-11` | channel mute 存在 `channelmembers.notifyprops`（JSONB 升级见 `000058_upgrade_channelmembers_v6.0.up.sql:1-3`）：`mark_unread=mention`、desktop/push/email 通知级别等；没有单独的 channel mute 列。`muted` 只是其语义之一。 |
| Mattermost `ce27e4d` | `server/channels/app/notification_push.go:735-780`；`server/channels/app/notification.go:1779-1802`；`server/channels/api4/channel.go:2626-2661` | muted channel 的 push 直接被拒（`NotificationReasonChannelMuted`）；channel notify props 决定 desktop/push 通知；API 用 `SessionHasPermissionToUser` 校验目标用户（通常只能改自己的设置）。注意用户状态 DND 另有 `doesStatusAllowPushNotification`（`notification_push.go:782-789`），它连 push 都不发；这是用户全局状态，不是会话免打扰。 |
| Rocket.Chat `ba1d9c4` | `packages/core-typings/src/ISubscription.ts:48-75`；`apps/meteor/server/meteor-methods/users/saveNotificationSettings.ts:22-122` | per-subscription `desktopNotifications`/`mobilePushNotifications`/`emailNotifications`/`unreadAlert`/`disableNotifications`/`hideUnreadStatus`/`muteGroupMentions` 等；默认值可继承用户偏好。 |
| Rocket.Chat `ba1d9c4` | `apps/meteor/server/hooks/messages/sendNotificationsOnMessage.ts:118-123, 289-339` | `disableNotifications=true` 的订阅被通知查询排除；`muteGroupMentions` 只屏蔽 `@all/@here` 通知，不屏蔽直接 @ 或线程回复。免打扰只影响通知；未读计数/订阅状态另有路径。 |
| Rocket.Chat `ba1d9c4` | `apps/meteor/server/lib/authorization/canSendMessage.ts:45-54`；`apps/meteor/server/meteor-methods/rooms/muteUserInRoom.ts:11-68`；`apps/meteor/server/api/v1/rooms.ts:1128-1169` | `rooms.muteUser` 由有 `mute-user` 权限的成员调用，写入 room 的 `muted` 名单；发送时若用户名在 `room.muted` 中直接报 `You_have_been_muted`。这是管理员施加的发送限制，与订阅上的通知免打扰独立。 |
| Stoat `a44d87d` | `crates/core/database/src/models/notification_settings/model.rs:5-23, 44-70`；`crates/delta/src/routes/channels/notifications_set.rs:11-33` | per-user/channel（可无 channel 表示整个 server）`NotificationSettingPreference = AllMessages/Mentions/None`；`Mentions` 是默认，保存为 `Mentions` 会删除 override。与成员禁言/频道权限独立。 |
| Synapse `be65a8e` | `synapse/storage/schema/main/full_schemas/72/full.sql.postgres:572-586`；`synapse/storage/databases/main/push_rule.py:185-205, 397-437`；`synapse/handlers/sync.py:1803-1830` | 没有“mute”列；通知偏好由 per-user `push_rules`/`push_rules_enable` 保存并随 `/sync` 的 `m.push_rules` 下发。Matrix 客户端通过 push rule 表达静音（如 override rule + `dont_notify`），Synapse 负责保存与评估；不是房间成员权限。 |
| WuKongIM `1db9017` | 本次检索未找到会话级免打扰设置；`pkg/db/meta/table_user_channel_membership.go:35-64` 只有 read/delete/activation/tombstone 等字段 | 记为缺口；WuKongIM 的 send-ban 属于频道治理，不等同于通知 mute。 |

**结论（免打扰）**：至少 OpenIM、Mattermost、Rocket.Chat、Stoat 四个直接实现把免打扰做成 per-user 会话/频道通知偏好；它们均与“管理员禁止发送/群禁言”分离。**当前 Syncwave 没有 Notifications 服务，因此本轮只能保存偏好并在 UI 展示，不能把“无通知推送”宣称为已生效的通知能力**；未来 Notifications 服务必须从 Collaboration 读取该偏好或消费受控事件，不能跨库读。

### 2.3 未读/已读、读取位置边界与跨设备

| 项目@commit | 代码证据 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `internal/rpc/msg/as_read.go:88-103, 106-146, 148-219`；`pkg/common/storage/controller/msg.go:589-603`；`internal/rpc/conversation/conversation.go:173-184` | 已读位置是独立 seq store 的 `hasReadSeq`；`SetConversationHasReadSeq` 只校验 `hasReadSeq <= maxSeq`，没有单调检查；“MarkMsgsAsRead”/“MarkConversationAsRead” 仅在更大时推进。展示未读是 `maxSeq - hasReadSeq`，在读取时派生；pinned ID 可随 `GetConversationsHasReadAndMaxSeq` 下发（`as_read.go:68-84`）。 |
| OpenIM `a101d85` | `internal/rpc/msg/verify.go:148-168` | 撤回、已读回执、typing 等控制消息通过 options 关闭 unread/offline push 计数；说明“序号覆盖范围”不一定等于“应计未读的消息”。 |
| OpenIM `a101d85` | `internal/rpc/conversation/notification.go:53-75` | 会话变更/未读变化有用户级 WS 通知；结合 conversation version log 提供增量同步。 |
| Mattermost `ce27e4d` | `server/public/model/channel_member.go:31-72`；`server/channels/db/migrations/postgres/000050_create_channelmembers.up.sql:1-11` | 每条成员行有 `lastviewedat`、`msgcount`、`mentioncount`、`mentionscountroot`；channel 行有 `totalmsgcount`（`server/public/model/channel.go:92-101`）。未读是 `totalmsgcount - msgcount`，已读位置是时间戳而非 seq。 |
| Mattermost `ce27e4d` | `server/channels/store/sqlstore/channel_store.go:910-937, 2961-3017, 3161-3194` | `GetChannelUnread` 用 channel 总数减成员计数；标记已读用 `GREATEST` 推进 `msgcount`/`lastviewedat` 并清零 mention 计数；发消息时对提到的用户 `MentionCount + 1`。服务端物化计数而非每次对 posts 全表计数。 |
| Mattermost `ce27e4d` | `server/channels/app/channel.go:2962-2979`；`server/channels/api4/channel.go:2413-2467` | muted 时 `GetChannelUnread` 把消息计数置 0、保留 mention 计数（展示层语义）；channel view API 校验读权限后推进已读。没有 `last_read_seq`。 |
| Rocket.Chat `ba1d9c4` | `packages/core-typings/src/ISubscription.ts:15-38`；`packages/models/src/models/Subscriptions.ts:235-266`；`apps/meteor/server/lib/readMessages.ts:7-28`；`apps/meteor/server/api/v1/subscriptions.ts:130-175` | 订阅上保存 `unread`、`userMentions`、`groupMentions`、`ls`（last seen date）、`tunread*`；`subscriptions.read` 把 `unread/userMentions/groupMentions` 清零并设置 `ls=now`。已读不是 seq，而是时间戳 + 缓存在订阅的计数。 |
| Rocket.Chat `ba1d9c4` | `apps/meteor/server/hooks/messages/notifyUsersOnMessage.ts:48-85, 104-186` | 消息保存后按 room type 的 `Unread_Count_*` 设置决定是否增加未读（可直接配置为仅 mention）；发送者自己调用 `setAsRead`；被 `ignored` 的用户不增加未读。说明未读计数并非纯 `max-min`，含配置与过滤。 |
| Synapse `be65a8e` | `synapse/storage/schema/main/full_schemas/72/full.sql.postgres:626-644`；`synapse/rest/client/receipts.py:49-114`；`synapse/handlers/receipts.py:170-200`；`synapse/handlers/read_marker.py:34-70` | `m.read`/`m.read.private` receipt 与 `m.fully_read` 是不同机制：private receipt 不向联邦发送；`m.fully_read` 通过 account data 保存，写前通过线性化器比较流序并只前进。已读是事件位置，不是房间 seq。 |
| Synapse `be65a8e` | `synapse/storage/databases/main/event_push_actions.py:16-73, 496-556, 187-205`；`synapse/handlers/sync.py:2542-2587` | 通知/未读从读 receipt 之后的 push actions 统计；`event_push_summary` 物化历史计数，summary 过期时回退扫描；`unread_count`、`notification_count`、`highlight_count` 分开。读取位置缺失时从最新成员事件起算，而不是把全房间历史计为未读。 |
| Stoat `a44d87d` | `crates/core/database/src/models/channel_unreads/model.rs:3-23`；`crates/core/database/src/models/channel_unreads/ops/mongodb.rs:19-50`；`crates/delta/src/routes/channels/channel_ack.rs:15-36`；`crates/bonfire/src/events/impl.rs:267-284` | 每用户/频道 `channel_unreads` 文档只有 `last_id`（已读消息 id）和 `mentions` 数组；`PUT /channels/:id/ack/:message` 直接 upsert `last_id=message`，没有对旧/新消息 ID 做单调校验；服务端不下发未读数，只下发作为 reference 的 unread 文档；ready payload 可选下发。 |
| Stoat `a44d87d` | `crates/core/database/src/models/channels/ops/mongodb.rs:353-370` | 删除频道时级联删除 `channel_unreads`；这是“随会话生命周期清理 per-user 状态”的直接实现。 |
| WuKongIM `1db9017` | `pkg/db/meta/table_user_channel_membership.go:35-64`；`internal/usecase/conversation/app.go:265-297`；`internal/usecase/conversation/unread.go:10-94` | per-user membership 存 `read_seq`、`join_seq`、`deleted_to_seq`、`conversation_hidden_through_seq`、`activated_at`、`tombstone`；未读按 `ReadThroughSeq - max(visibilityFloor, ReadSeq, CurrentUserLastSendSeq, NonBusinessUnread)` 派生；ClearUnread/SetUnread 只推进 read seq，不直接写计数字段。 |
| WuKongIM `1db9017` | `internal/usecase/conversation/legacy_sync.go:401-413` | 旧协议兼容路径用 `effectiveRead = lastMessageSeq - unread` 反推；当前模型同时有“真实读 seq”和“有效读 floor”概念，说明仅靠 `max - hasReadSeq` 在稀疏/非业务消息场景会出错；我们的消息当前连续且全部为业务消息，但仍应为将来系统消息/控制消息留出明确规则。 |
| Syncwave 现状 | `syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql:34-60`；`.../src/service.rs:16-51, 1670-1707, 1711-1736`；`.../tests/room_message_integration.rs:834-886, 1661-1706` | 当前 `room_members.last_read_seq` 有 `>= join_seq` 约束；`has_unread = r.last_seq > rm.last_read_seq`；`PUT /read` 拒绝回退 (`read_seq_regression`) 和越界 (`read_seq_out_of_range`)；发送者同事务把 `last_read_seq` 推进到新 `room_seq`（`service.rs:1329-1338`）；重入生成新 epoch，`add_member` 用 `join_seq` 初始化 `last_read_seq`（`service.rs:1008-1018`）。保存式未读数字和 per-user 投影都未引入。 |

**结论（已读/未读）**：四类方案——派生差（OpenIM/WuKongIM）、物化计数（Mattermost/Rocket.Chat）、通知计数（Synapse）、仅客户端派生（Stoat）。Syncwave 已经有最接近 WuKongIM 的 `last_seq`/`last_read_seq`/`join_seq` 单调模型；本轮应延续它，不引入 per-user unread counter。需要产品决定的是“是否展示数字”（派生）以及未来系统/控制消息是否计入未读；这两项不影响本轮置顶/免打扰的不可变语义。

### 2.4 消息撤回/删除：时限、权限、幂等、读取后的语义、tombstone 与清理

| 项目@commit | 代码证据 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `internal/rpc/msg/revoke.go:35-132`；`pkg/common/storage/model/msg.go:39-44, 79-84`；`pkg/common/storage/controller/msg.go:240-245, 753-795` | 撤回把 `RevokeModel`（角色/用户/昵称/时间）写到消息文档内部的 `revoke` 子字段，原 `Msg` 内容保留；通知通过独立 `MsgRevokeNotification` 消息发送。读取投影 `handlerDeleteAndRevoked` 把被撤回消息的 content_type 改为撤回通知，返回合成 JSON。**没有时间检查**；发送者可撤回；群主/管理员可撤回成员消息（管理员不能撤回 owner/admin 的消息，群主分支没有该限制），全局管理员绕过；已撤回再调返回“already revoke”错误，不是幂等成功。请求没有事务包裹，Mongo 写与通知不在本地事务。 |
| OpenIM `a101d85` | `internal/rpc/msg/delete.go:67-92`；`pkg/common/storage/controller/msg.go:541-562` | 另有 DeleteMsgs：可物理删除所有端消息，也可 per-user `DeleteUserMsgsBySeqs` 写 `del_list`；读取时 `if contains(userID, DelList) { content=""; status=MsgDeleted }`（`controller/msg.go:753-767`）。这是 per-user 删除语义但无语义 tombstone 表；物理删除会造成读取时对缺失 seq 返回 `MsgStatusHasDeleted` 占位（`controller/msg.go:805-827`）。 |
| OpenIM `a101d85` | `internal/rpc/msg/verify.go:148-168` | 撤回通知/已读回执/typing 类型消息在 options 上关闭 unread/offline push；不会因系统通知制造未读。 |
| Rocket.Chat `ba1d9c4` | `apps/meteor/server/lib/authorization/canDeleteMessage.ts:13-77`；`apps/meteor/server/settings/message.ts:126-134`；`apps/meteor/server/lib/authorization/canDeleteMessage.test.ts:98-110` | 默认允许删除，时间窗 `Message_AllowDeleting_BlockDeleteInMinutes` 默认 0；有 `force-delete-message` 可绕过；`delete-message`/`delete-own-message` 控制普通删除；`bypass-time-limit-edit-and-delete` 可绕过时限；测试验证 10 分钟窗口内 5 分钟可删、15 分钟不可删。**没有读取后限制**。 |
| Rocket.Chat `ba1d9c4` | `apps/meteor/server/lib/messages/deleteMessage.ts:30-110`；`apps/meteor/server/api/v1/chat.ts:634-671` | `Message_KeepHistory`/`Message_ShowDeletedStatus` 控制：保留历史时克隆历史并隐藏/保留原消息，或 `setHidden`；不保留时删除消息并清 read receipts/archives 与文件；总是更新 room lastMessage/消息计数，更新线程计数，广播/通知。删除依据是 message id；第二次删除在 chat API 中查不到消息会失败，不是幂等。 |
| Mattermost `ce27e4d` | `server/channels/api4/post.go:827-888`；`server/channels/app/post.go:2376-2430`；`server/channels/store/sqlstore/post_store.go:1003-1057` | 普通删除先检查通道/受限 DM/作者或 `delete_others_posts` 权限，然后软删除：`UPDATE Posts SET DeleteAt, UpdateAt, Props.delete_by`；查询默认过滤 `DeleteAt=0`；异步删除 post 文件、草稿、flagged posts，更新线程；广播 sanitized `post_deleted`。**没有服务端时限**；内容仍在数据库，直到 retention/永久删除。 |
| Mattermost `ce27e4d` | `server/channels/app/post.go:3651-3694, 3696-3788`；`server/channels/store/sqlstore/post_store.go:1059-1088` | 管理员 `PermanentDeletePost` 会永久删除帖子及关联数据/文件；清理事件包含 `post_deleted`、插件、通知、draft 等。软删除与永久清理是两条不同语义路径。 |
| Synapse `be65a8e` | `synapse/storage/schema/main/full_schemas/72/full.sql.postgres:659-664`；`synapse/handlers/message.py:1842-1901`；`synapse/event_auth.py:784-819` | 撤回是 append-only redaction 事件，写入独立 `redactions(event_id, redacts, have_censored, received_ts)`；服务端校验：不得撤回 create/server ACL，事件必须在同房间；有 redact 权限（默认 power level 50，可由房间 power levels 覆盖）可撤任意，否则只能撤自己的事件。**没有时间检查**。 |
| Synapse `be65a8e` | `synapse/storage/databases/main/events_worker.py:1510-1580`；`synapse/storage/databases/main/censor_events.py:52-120`；`synapse/config/server.py:486-492` | 读取时按 redaction 事件把原事件 prune 并附 `redacted_by/redacted_because`；原始事件保留。可选 `redaction_retention_period`（默认 7d）后台把原事件 JSON 覆盖为 redacted 版本，实现物理清理；清理是异步、分批、可恢复路径。 |
| Stoat `a44d87d` | `crates/delta/src/routes/channels/message_delete.rs:17-63`；`crates/core/database/src/models/messages/model.rs:1043-1100` | 只有作者（需 ViewChannel）或有 `ManageMessages` 的其他成员可删；直接硬删除消息，标记附件删除，更新频道 `last_message_id`，广播 `MessageDelete`；无时限、无 tombstone、无 per-user 删除；第二次删除找不到消息。 |
| WuKongIM `1db9017` | 本次检索未找到消息撤回/删除 API；只有 `/message/update` 编辑（`internal/usecase/message/update.go:87-167`，带 expected version/epoch） | 记为缺口；不把 edit 当 recall。 |
| Syncwave 现状 | `syncwave-rust/services/collaboration/src/service.rs:1580-1668`；`.../migrations/0001_collaboration_init.sql:62-109`；`docs/engineering/evidence/p1/S5/20261216-s1/REPORT.md:14, 28-29` | 撤回时锁房间、检查 active 成员和可见性、要求发送者本人、已撤回则直接返回原消息（幂等）；同事务更新 content=''、version+1、recalled_at/by、`last_change_seq`、`room_events message.updated`、outbox；原 `room_seq/created_at/client_msg_id/request_hash` 和最小 ACK 身份不变；不改变已读。S5 自测覆盖并发只产生 version=2、撤回后同键同内容仍返回原最小 ACK。 |

**结论（撤回/删除）**：

- 时限：只有 Rocket.Chat 提供可配置时限；OpenIM、Mattermost、Synapse、Stoat 的检查路径均无固定服务端时限。没有“三家共同采用 2 分钟”的事实基础。Syncwave 现有 P1 没有时限；若产品需要微信 2 分钟，应单独冻结错误码和边界测试，并明确是对 P1 撤回语义的**行为变更**，不能悄悄改。
- 权限：各项目普遍允许作者撤回/删除自己的消息；OpenIM 和 Synapse 额外允许管理员/高权限角色撤回他人；Mattermost、Rocket.Chat 有明确的他人删除权限；Stoat 有 `ManageMessages`。Syncwave 当前仅作者可撤回，且 group owner/admin 尚未放开；这与微信“只能撤回自己的消息”的产品语义一致，本轮不建议借 G2 角色扩展顺手放开。
- 幂等：OpenIM/Rocket.Chat/Stoat 的重复删除通常返回 not found/conflict；Synapse 可以重复写 redaction 事件；Syncwave 现有重复撤回返回已撤回结果，是较严格的幂等实现，应保留。
- 已读后的语义：没有项目因消息已读而禁止撤回/删除；撤回/删除不改写用户的读位置（Rocket.Chat 在彻底删除时删除 read receipt）。Syncwave 继续不改 `last_read_seq`，撤回后未读事实不变；UI 显示“消息已撤回”，不伪造系统消息。
- 原消息/变更日志/tombstone：OpenIM 原内容保留 + `revoke` 子文档；Synapse 原事件保留 + redaction 日志 + 读取时投影 + 可选 censor；Mattermost 原行软删除 + DeleteAt；Rocket.Chat 可保留历史/显示删除状态/删除；Stoat 直接删。Syncwave 恰好已有 `messages` 源行 + `room_events` 变更日志 + `message.updated` Outbox，且源行内容被清空；**无需新增 tombstone 表**。若需要“读取后仍能看到原文给管理员审计”，当前模型不支持，应作为独立决策。
- 删除/清理：OpenIM 支持 per-user del_list 和物理删；Mattermost 软删+永久删；Rocket.Chat 有 keep history/delete 清理；Synapse 有后台 censor。Syncwave 的连续 `room_seq`、`/after_change` 依赖、ACK 身份保留和“跨设备迟到 tombstone 不泄露正文”都反对本轮物理删除或 per-user 隐藏。若未来要做 retention，必须同时定义 seq floor、event log floor、ACK 查询和 reset 语义（现有 `after_change` 已有日志覆盖检查，`sync.rs:1502-1514`；控制流也有覆盖检查 `sync.rs:310-321, 373-375`，可作为参考但不能替代消息保留设计）。

### 2.5 通知/未读与置顶/免打扰的交互汇总

| 项目 | 免打扰效果 | 未读/已读是否被免打扰改变 | 置顶/收藏是否影响未读或通知 | 证据 |
| --- | --- | --- | --- | --- |
| OpenIM | `recv_msg_opt` 关闭离线 push 或跳过投递（按类型） | 未读仍是 `maxSeq - hasReadSeq`（读取时算），未因 recv opt 清零 | 置顶只影响列表排序分组；未读计算独立 | `internal/rpc/msg/verify.go:176-214`；`internal/rpc/conversation/conversation.go:173-184` |
| Mattermost | muted 时不给非 mention 消息发 desktop/push；用户 DND 连 push 都不发 | API 层 muted 时把 total-minus-read 的 MsgCount 返回 0，但保留 MentionCount；已读存储未改 | favorite 是偏好，不改变 unread/notify；只影响侧栏 | `channel.go:2962-2979`；`notification_push.go:735-789` |
| Rocket.Chat | `disableNotifications` 排除通知；`muteGroupMentions` 只屏蔽组 mention；通知级别可设 none/mentions/all | 通知禁用与未读计数是独立字段；`subscriptions.read` 清未读 | favorite 不改变未读/通知，只设 `f` | `sendNotificationsOnMessage.ts:118-123, 289-339`；`Subscriptions.ts:235-266, 1330-1342` |
| Stoat | `NotificationSettingPreference` None/Mentions/All 只表示通知偏好 | `channel_unreads.last_id/mentions` 独立；ack 不读通知设置 | 无会话置顶实现 | `notification_settings/model.rs:5-23`；`channel_unreads/model.rs:3-23` |
| Synapse | push rules/actions 决定推送与 `notification_count` | `unread_count`/`notification_count` 分开；receipt 更新只影响计数计算 | room tag 不影响计数 | `event_push_actions.py:496-556`；`sync.py:2542-2587` |
| WuKongIM | 未检索到免打扰 | 未读从 read seq 与可见性/非业务 floor 派生 | 未检索到置顶 | `internal/usecase/conversation/app.go:265-297` |

**适配结论**：`pinned` 不应改变 `last_read_seq`、`has_unread`、未读数或通知；`notifications_muted` 也不应改变已读/未读事实或发送权限。本轮没有通知服务，因此 `notifications_muted` 是给未来 Notification consumer 的权威偏好状态，UI 只显示状态；不能把“消息免打扰”实现成客户端不接收 WS 消息或 Realtime 不投递。

## 3. 多项目对照

### 3.1 数据模型/表结构/索引与外键

| 项目 | 会话状态归属 | 表/集合与关键字段 | 索引/约束 | 生命周期与清理 |
| --- | --- | --- | --- | --- |
| OpenIM | 每用户 conversation 文档 + 独立 seq store | `Conversation(owner_user_id, conversation_id, recv_msg_opt, is_pinned, ...)`；已读在 seqUser；版本日志 | `(owner_user_id, conversation_id)` 唯一；`user_id`、`conversation_id` 普通索引；无 pin 专用索引 | 会话删除显式删文档并记 version；成员离开与会话是否删除未见强绑定 |
| Mattermost | channelmembers + preferences（两套） | channelmembers: lastviewedat/msgcount/mentioncount/notifyprops；preferences: favorite_channel；channels: totals | channelmembers PK `(channelid,userid)`；preferences PK `(userid,category,name)`；有 user/channel 查询索引 | 偏好独立于成员行；channelmembers 随成员删除；具体级联清理需按实际路径保守看待 |
| Rocket.Chat | 每用户 Subscriptions 文档聚合 | unread/userMentions/groupMentions/ls/f/notification prefs | MongoDB，业务上 `(rid,u._id)` 查找；无 pin 数量约束 | 离开/移除时 `removeSubscription` 删除订阅，偏好/未读/收藏一起丢失 |
| Synapse | room account data + receipts/push rules | room_tags 通用标签；room_tags_revisions；receipts_linearized；push_rules/push_rules_enable | `room_tags` 无显式主键，唯一性按 user/room/tag 语义；修订表按 user/room；receipts 按事件 | tags 独立于成员关系，升级复制；离开不自动删；redactions 独立表，可选 censor |
| Stoat | channel_unreads + notification_settings + user_settings | channel_unreads(last_id, mentions)；notification_settings(user/channel/server/preference)；messages 行含 mentions/replies/pinned | MongoDB，复合 key channel+user；频道删除级联删 channel_unreads | 删除频道清理 unread；notification settings 独立生命周期 |
| WuKongIM | user_channel_membership（每用户/频道） | join_seq/read_seq/deleted_to_seq/conversation_hidden_through_seq/activated_at/tombstone | 按 UID-owned membership 索引；Tombstone 保留 | 重入/删除以 tombstone/hidden cursor 表达；不把“读位置”做成通知计数 |

**外键观察**：Mongo 项目（OpenIM/Rocket.Chat/Stoat）没有 SQL FK；Mattermost/Synapse 是单体历史实现，不能作为本项目“无外键”新规则的依据。本项目目标已经明确无外键，因此新偏好复用 `room_members` 行比新建引用表更简单：不存在跨表孤儿，清理随成员行/会话生命周期完成。具体“房间删除/成员物理删除”仍由现有无外键清理任务或后续 schema 规范负责。

### 3.2 服务流程、并发与一致性

| 项目 | 偏好写入 | 已读推进 | 撤回 | 一致性与失败 |
| --- | --- | --- | --- | --- |
| OpenIM | 字段级 update；`SetConversations` 在部分路径写 version log/通知；`UpdateConversation` 路径未见 change 通知 | seq store 写入；`MarkConversationAsRead` 只在更大时推进，但低层 Set 可回退（未统一强制）；无本地事务跨 Mongo/Redis | 读消息后写 revoke 子字段，再发通知；无同一事务；已撤回报错 | 跨存储、非事务；UI/同步依赖 cache/version log 与通知；不能照搬其事务边界 |
| Mattermost | preference 保存后发 `preferences_changed`；channel notify props 按成员更新 | `GREATEST` 推进 msgcount/lastviewedat，事务内 CTE；计数在发消息时增量更新 | 先权限检查，再软删除事务、文件/线程清理、广播 | 共享事务数据库；删除与读状态有明确的单库事务；软删保留内容需额外 retain/清理策略 |
| Rocket.Chat | subscription update + change 通知；notification prefs 更新字段 | read 清计数并设 `ls=now`，可配置未读策略；没有 seq 单调 | 权限检查（含时间窗配置）、克隆/隐藏/删除、清文件与 read receipts、更新房间 lastMessage | 依赖 Mongo 多文档顺序写，非强事务；删除失败/重试不是天然幂等；通知与未读是两套字段 |
| Synapse | account data/tags/push rules 写入带 stream revision；push_rules 有线性化器 | receipt 按事件流；`m.fully_read` 用 linearizer 保证只前进 | redaction 事件写入；读取时校验并投影；后台 censor 异步覆盖 | 事件 DAG/持久事务；redaction 原始日志保留，censor 异步；receipt 计数与未读最终一致 |
| Stoat | notification prefs 保存覆盖；无会话置顶；ack 直接 upsert | ack 只写 last_id，无单调检查；已读/未读由客户端消费 unread 文档 | 权限检查后直接删除消息行；广播 remove | 无 tombstone；删除后消息无法恢复/回溯；不适合我们的连续 seq 模型 |
| WuKongIM | 未找到偏好写入；read/delete 通过成员状态推进 | ClearUnread/SetUnread 以 floor 推进 read_seq；读与删除 floor 分离 | 未找到消息撤回 | 幂等推进 read 但需 floor；有 reset/coverage 与 tombstone 语义，可借鉴但不引入它的存储引擎 |
| **建议（Syncwave）** | 单个 active `room_members` 行 `UPDATE ... SET pinned/notifications_muted, preferences_version+1 WHERE left_at IS NULL`；不锁房间行、不触碰 seq/版本/Outbox；非成员失败关闭 | 维持现有 P1：房间锁内校验、单调、不超过 `last_seq`；发送者事务内自动推进；不因偏好改变 | 维持现有 P1：房间锁 + 消息 FOR UPDATE + 发送者/可见性 + 事务内 version/event/outbox；幂等返回 | 偏好写入与成员移除由同一 active 行锁串行化；不提交偏好到 ACL/route；撤回与已读保持原语义 |

并发要点：

- 偏好设置是“设定目标态”的幂等操作，两个设备并发使用同一个布尔值时最终相同；不同值时按服务端最后提交者生效，客户端用 `preferences_version` 丢弃更旧快照。无需通用幂等表或客户端请求 ID。请求结果未知时可安全地再次发送“设为目标态”的请求；这不是新发送，不涉及 `client_msg_id`。
- 如果设制置顶数量上限，计数与更新必须在同一用户串行区间内完成（例如 per-user advisory lock）；由于没有 OSS 先例和产品数值，建议本轮不设上限，避免为未定义需求增加锁和索引。现有唯一键 `room_members_active_pair` 保证每个用户每房间只有一个 active 行，偏好更新最多影响一行。
- 偏好更新不递增 `acl_version`、不写 `room.member.changed` Outbox、不改变 Router 成员快照；否则会把 UI 偏好伪装成权限/路由变更，扩大 Realtime fail-closed 影响面。
- 撤回并发沿用现有房间锁；偏好与撤回不会形成交叉锁（偏好不获取房间锁；撤回不读取偏好）。若未来偏好更新需要房间锁（例如同时在事务中写房间字段），必须固定“房间行 → 成员行”顺序。

### 3.3 API/事件/同步

| 项目 | 对外 API | 事件/同步路径 | 经验 |
| --- | --- | --- | --- |
| OpenIM | `/conversation/set_conversations` 等字段更新；`get_sorted_conversation_list`；`get_conversations_has_read_and_max_seq` | conversation 变更通知 + version log 增量；已读通知 | 字段级更新 API 多、同步入口分散；我们应统一为一个偏好操作并复用现有摘要 |
| Mattermost | `PUT /users/{id}/preferences`（favorite_channel）；`PUT /channels/{id}/members/{user}/notify_props`；`POST /channels/{id}/members/{user}/view` 等 | `preferences_changed`、sidebar 更新；channel viewed WebSocket 可选 | 偏好有自己的用户级事件；我们的 `/sync` 已能带摘要，无需新增用户偏好事件 |
| Rocket.Chat | `rooms.favorite`；`subscriptions.read`；`channels.saveNotificationSettings`/`subscriptions` 更新 | subscription change、notify listener；read API 触发 `afterReadMessages` | 订阅字段集中；读取/偏好/通知在同一文档但 API 分多个 |
| Synapse | `/user/{uid}/rooms/{rid}/tags/{tag}`；`/rooms/{rid}/receipt/{type}/{event}`；`/pushrules` | `/sync` room account data（tags）、global account data（push_rules）、ephemeral receipts | 成熟实现用 stream revision 做增量；但我们的全目录分发足以承载两个偏好 |
| Stoat | `/channels/:id/notifications` PUT/GET；`/channels/:id/ack/:message` | ready payload 可选带 unread/notification settings；channel ack 事件 | 服务端只存状态，未读数由客户端推导；但我们的摘要必须自包含 |
| WuKongIM | conversation/list、conversation/sync（旧/新） | 目录分页 + coverage/reset；membership 行保存 hidden/read 状态 | 与大目录/重入 reset 模型接近，但不应引入新存储引擎或第二同步协议 |
| **建议（Syncwave）** | 在现有 `/v1/rooms/{id}` 摘要返回 `membership.pinned`、`membership.notifications_muted`、`membership.preferences_version`；增加幂等设置端点（名称在 freezing 时确定，见 §4.2） | 不新增 WS 帧、不新增 Outbox/事件类型；`/sync` 房间目录页随摘要携带；偏好端点结果直接更新发起端 TanStack 缓存；其他设备在下一次目录页段收敛 | 保持“一个 `/sync`、一个权威缓存、无 per-device 投影” |

### 3.4 客户端行为/状态

- **Syncwave 现状**：房间列表从 `/sync` 目录组装，客户端按 `last_activity_at` 倒序、id 次序排序（`syncwave-web/src/features/chat/chat-workspace.tsx:57-60`）；`mergeRoomSummary` 按成员 epoch 与 `acl_version` 守卫，合并 `last_read_seq` 取 max，`has_unread` 本地重算（`syncwave-web/src/features/chat/model/rooms.ts:39-83, 168-176`）；房间类型与校验见 `syncwave-web/src/shared/api/chat-types.ts:16-36`、`syncwave-web/src/shared/api/chat-validation.ts:50-65`。
- **置顶排序**在客户端新增比较键即可：先 `pinned`，再 `last_activity_at DESC`，再 `id DESC`；不修改服务器游标和现有 `GET /v1/rooms` 的分页顺序。客户端必须使用完整 `/sync` 目录（已有机制）计算该顺序，不能只基于当前页拼列表。
- **未读显示**：保留现有“有未读点”；若产品要数字，读取派生值。`notifications_muted` 只增加免打扰图标/状态，不改变红点或已读；若未来引入 @提及，再评估 Mattermost 式“muted 只展示 mention 计数”，不要在无提及模型时先隐藏未读。
- **迟到响应**：当前客户端对房间摘要已做 `membership_epoch`/`acl_version` 守卫；偏好不递增 ACL 版本，必须增加 `preferences_version` 守卫（同版本或更高才接受；若 epoch 变化则接受新 epoch 的默认偏好）。否则在同端刚切换后收到较早的 `/sync` 页可能把 pin/mute 回退。
- **UI 状态命名**：群成员面板的“禁言”从 `membership.muted_until` 读取（`muted_until` 存在且未过期）；会话菜单的“消息免打扰”从 `membership.notifications_muted` 读取；两者不共用图标语义、错误码或字段。现有成员 UI 里 `isMuted(member.muted_until)`（`syncwave-web/src/features/chat/members-dialog.tsx:43`）不能被新偏好覆盖。
- **跨设备**：其他设备没有新 WS 帧，但在下一次 `/sync` 目录页段/重连校准会得到新摘要；UI 不通过本地造第二条“偏好已读”状态。偏好变更不应触发全局消息恢复游标或校准时窗变更。

### 3.5 测试与边界（源码证据）

- OpenIM：`internal/rpc/msg/delete.go:67-92` 有 per-user/物理删除双路径；`as_read.go:88-103` 无单调检查；`internal/rpc/msg/revoke.go:59-61` 的重复撤回返回错误。其行为边界与 P1 已冻结语义不同，不应作为“必须照做”的测试口径。
- Mattermost：`canDeleteMessage.ts` 的时间窗测试（`canDeleteMessage.test.ts:98-110`）；`UpdateLastViewedAt` 的 `GREATEST` 语义；`GetChannelUnread` 的 muted 展示语义。
- Rocket.Chat：删除时限测试（同上）；`readMessages.ts:16-27` 中“有未读线程时不标已读”的边界；通知查询排除 `disableNotifications` 和 `ignored` 的过滤。
- Synapse：`redactions` 的读取投影与后台 censor（`events_worker.py:1510-1580`、`censor_events.py`）；`m.fully_read` 只前进（`read_marker.py`）；收款/恢复时 push summary 过期回退扫描的边界注释（`event_push_actions.py:55-68, 596-612`）。
- Stoat：`message_delete.rs:149-281` 测作者可删、非作者无权限、管理员 `ManageMessages` 可删（行号区间为测试模块；头部权限逻辑在 `:29-45`）；`channel_ack` 测试仅验证收到 `ChannelAck`，未验证单调。
- WuKongIM：`internal/usecase/conversation/unread_test.go` 覆盖 ClearUnread/SetUnread、空会话幂等、失败不隐藏；`sparse_badge_test.go` 覆盖非业务消息与 leader 选择 boundary；`legacy_sync.go:401-413` 的有效读 floor。
- Syncwave 现有真实测试：`room_message_integration.rs:834-886`（读回退/越界）、`:1661-1706`（读与发送并发不越 `last_seq`）、S5 报告 `REPORT.md:14, 28-29`（撤回幂等/并发/visibility/实时）。新增测试不能降低这些断言。

## 4. 适配方案（最小改动）

### 4.1 复用现有表与推荐 schema

**复用清单：**

- `rooms`：继续拥有 `last_seq`、`last_change_seq`、`acl_version`、`last_activity_at` 等房间级事实；**不**把 per-user 置顶/免打扰放进去。
- `room_members`：继续拥有 active membership、`last_read_seq`、`muted_until`、`join_seq`、`membership_epoch`；在其 active 行上增加 per-user 偏好。这保证 preference 与 active membership 同生共死，偏好写入和移除由同一行锁串行化。
- `messages`：撤回继续用 `recalled_at/recalled_by/version/content`；无需新列。
- `room_events`：只服务消息变更日志；偏好变更不进入。
- `user_control_events` / `user_sync_counters`：只服务 `room.added`/`room.removed` 控制流；偏好变更不进入，不引入新 control_seq。
- `outbox_events`：只服务需要 Router/消费者的消息与成员变更；偏好变更不写 Outbox。

**候选追加迁移（名称、编号由 lead 冻结；不得改 `0001`）：**

```sql
ALTER TABLE room_members
    ADD COLUMN pinned boolean NOT NULL DEFAULT false,
    ADD COLUMN notifications_muted boolean NOT NULL DEFAULT false,
    ADD COLUMN preferences_version bigint NOT NULL DEFAULT 1
        CHECK (preferences_version > 0);
```

字段理由：

- `pinned`：没有现有字段能满足“每用户每会话私有置顶”；`rooms` 是全局，`muted_until` 是群禁言，`last_read_seq` 是已读；不存成客户端本地状态（违反跨设备要求）。
- `notifications_muted`：同样是每用户偏好；与 `muted_until` 的 actor、生命周期、授权效果不同，绝不能复用。命名在 API/DB 上应避免缩写成 `muted`，防止与群禁言混淆。
- `preferences_version`：**不是查询物化字段，而是并发/迟到响应版本**。现有客户端合并用 `(membership_epoch, acl_version)` 守卫；偏好变更不递增 `acl_version`（否则触发 Router 成员快照等错误副作用），但没有版本时，较早发出的 `/sync` 摘要或 HTTP 响应可能覆盖刚成功的偏好写入。G2 已为群资料单独引入 `profile_version`，这里遵循同一“按变更种类拆分版本”的原则。若不接受该字段，必须提供等价的客户端串行化/丢弃旧快照证明，并注明该替代方案的风险。
- 无新表、无新外键、无新雪花 ID；存量行全部默认 false/1；重入/new epoch 的新行天然默认，符合“会话偏好随当前成员关系生命周期”的建议语义。

**为什么不建新表：** 对于本轮只有两个布尔值、且偏好只对 active 成员可见的场景，新表会复制 `(user_id, room_id)` 关系、需要额外 join/清理/孤儿检查，并且与 membership epoch 的生命周期关系要再设计一次。只有当我们承诺“离开/重入保留偏好”或“删除会话/隐藏会话”也在本轮范围时，独立 per-user 会话行才更合适（见替代方案 B）。

**为什么不复用现有字段：**

- `rooms.*` 是全局，所有成员同一值，放 per-user 偏好会产生写冲突并泄露给其他成员。
- `room_members.muted_until` 现有服务端会阻断发送（`service.rs:1292-1294`）并递增 `acl_version`、写成员变更事件（`:1182-1207`），与“免打扰不阻止发送”相反。
- `room_members.last_read_seq` 是单调已读事实；`pinned`/`notifications_muted` 不一定单调，不会被清零/被置顶重置。
- `room_events`、`user_control_events` 分别是消息变更与成员准入控制；偏好变更不需要 Router 或历史重放。

**备选方案比较：**

| 方案 | 优点 | 代价/风险 | 建议 |
| --- | --- | --- | --- |
| A. `room_members` 增加 3 列（推荐） | 零新表/外键；复用 active pair 唯一索引；与 epoch 生命周期一致；查询/摘要已 join 该行 | 历史 epoch 行携带旧偏好（查询必须过滤 `left_at IS NULL`）；重入重置；未来会话删除/保留偏好需另案 | 采用 |
| B. 新 `conversation_preferences(user_id, room_id, ... PK)` 表 | 偏好独立于成员 epoch；可承载未来删除/隐藏/保留策略；成员历史更干净 | 新表、额外 join/清理/孤儿责任；与现有 `room_members` 重复键；本轮收益不足 | 仅在产品确认跨重入保留或会话删除时采用 |
| C. 客户端本地（AsyncStorage/IndexedDB） | 实现快、无 schema | 无跨设备、无服务端权威、不能供通知/多端；违反执行计划 | 拒绝 |
| D. `rooms` 存 per-user JSON | 看似少表 | 并发写/查询/约束都差；无外键也不适合；破坏单事实 owner | 拒绝 |
| E. 通用 tag JSON（Synapse/Mattermost 风格） | 扩展灵活 | 无字段校验/类型/索引，偏好查询需解析 JSON；不符合我们最小显式模型 | 拒绝（只借鉴其 revision 同步思想） |

### 4.2 API、事件、同步与客户端草案

以下名称/路径是候选，需在 OpenSpec 冻结时确定；关键语义先固定：

- **读**：建议放在 `RoomSummary.membership`（而不是房间顶层，强调它属于当前用户/当前成员关系）新增 `pinned: boolean`、`notifications_muted: boolean`、`preferences_version: bigint`。保持 `has_unread`、`last_read_seq`、`membership_epoch` 不变。`GET /v1/rooms`、`GET /v1/rooms/{id}`、建房/成员操作返回的摘要都带同一字段（同一 `RoomSummaryRow` 映射）；`RoomDetail` 自然继承。Router 的 `MembershipSnapshotMember` 不带偏好字段；`room.member.changed` 事件不带偏好。
- **写**：建议两个幂等“设目标态”操作，路径候选：
  - `PUT /v1/rooms/{room_id}/pin`，body `{pinned: bool}`；
  - `PUT /v1/rooms/{room_id}/notifications`，body `{notifications_muted: bool}`（不要在 API 中缩写成 `muted`，避免和群禁言混淆）。
  - 两者都只对当前 active 成员；校验房间存在后如果非成员返回稳定 `403 not_room_member`（或既有等价错误），不存在房间返回 `404`；不要求 owner/admin，不要求 `expected_epoch`；不写其他字段。成功返回更新后的偏好/成员视图（含新 `preferences_version`），重复相同目标态成功。若有设置上限（本轮建议没有），需在事务内计数并在超限时返回稳定错误；不要靠客户端截断。
  - API 路径可用一个合并端点代替；选择时须确保请求是完整目标态、不会因为两字段合并把未修改字段的旧值写回（见未决问题）。在冻结前做 HTTP 契约测试。
- **事件**：无新 Outbox 事件、无 `room_events` 行、无 `user_control_events`、无新 WS 帧。偏好是用户私有状态，不触发 Router 路由；不递增 `acl_version`/`last_seq`/`last_change_seq`/`last_activity_at`。失败（非成员/房间不存在/DB 错误）不返回成功，不产生半状态；响应丢失时用户再次设定目标态是幂等的。
- **同步 token/页**：偏好字段随现有房间目录页段的 `RoomSummary` 返回；**不新增页段，不改变 token 进度格式，不因响应新增字段而升 token 版本**。若 G2 的联系人页段同一窗口把 token 升到 v3，由 lead 统一；本功能不单独升级。旧客户端忽略新增字段，新客户端要求字段存在（服务端/客户端同窗口发布）。完整目录完成后客户端用新摘要替换/按版本合并，跨设备生效；不建 per-device 投影、不加单独轮询器。
- **客户端合并**：`mergeRoomSummary` 先比较 `membership_epoch`（新 epoch 直接接受新摘要）；同 epoch 时仅当 `incoming.preferences_version >= existing.preferences_version` 接受 `pinned`/`notifications_muted`，并保留 `last_read_seq` 的 max 语义；`acl_version` 仍只守卫 ACL/成员相关字段。偏好变更的 HTTP 响应直接更新同一 TanStack Query 缓存；不能覆盖更新的 sync 快照，也不能被迟到 sync 覆盖。
- **排序**：客户端对完整目录排序 `pinned DESC, last_activity_at DESC, id DESC`；置顶状态变化不改变 `last_activity_at`。服务端 `GET /v1/rooms` 保持现有 `(last_activity_at DESC, id DESC)` 游标顺序和契约，只附带偏好字段；若产品要求服务端按置顶分页，另立 API/游标/EXPLAIN 方案。
- **UI**：会话列表需区分“置顶”“消息免打扰”“群内被禁言”；仅对 active 成员显示这些操作；失败回滚/显示真实错误；不新增假通知/假未读数。置顶/免打扰状态变化后不强行重新连接 WS、不改变已读游标、不触发消息恢复。
- **与 G2 的衔接**：G2 已计划 `room_members.role` 扩展和群禁言；本变更新增的偏好列不依赖角色扩展，迁移编号由 lead 排到 G2 之后，避免并行改同一迁移号。群禁言 `PATCH /v1/rooms/{room_id}/members/{user_id}` 继续使用 `expected_epoch`；偏好端点不调用该路径。

### 4.3 查询、索引、EXPLAIN 与 P99 证据

**需要进入查询清单的 SQL（实现后必须用 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 在代表性数据上留证）：**

1. **目录页（`/sync` 房间摘要）**：现有 `ROOM_SUMMARY_SELECT`，在 `SELECT` 中增加 `rm.pinned, rm.notifications_muted, rm.preferences_version`；`WHERE` 仍为 `r.id > $2 ORDER BY r.id ASC LIMIT $3`；`JOIN room_members rm ... left_at IS NULL`。预期使用 `room_members_active_pair`（唯一部分索引）与 rooms 主键/`rooms_activity_idx` 的某一驱动路径；必须分别用稀疏用户（少量房间、id 分布广）与高成员用户测量，确认无大表 Seq Scan/无界扫描，Buffer 命中合理。
2. **房间列表（`GET /v1/rooms`）**：现有 `rooms_activity_idx` 路径，`(r.last_activity_at, r.id) < (...)` + `ORDER BY ... LIMIT`；新增列不影响计划，但仍需重跑 EXPLAIN 并保存计划，证明索引仍有效。
3. **偏好写入**：

```sql
UPDATE room_members
   SET pinned = $3,
       notifications_muted = $4,
       preferences_version = preferences_version + 1
 WHERE room_id = $1
   AND user_id = $2
   AND left_at IS NULL
RETURNING membership_epoch, pinned, notifications_muted, preferences_version;
```

预期走 `room_members_active_pair`/主键，点更新；验证 0 行时返回 not-member 而非伪造成功；验证并发移除/重入下 `membership_epoch` 与偏好版本不被旧请求推进；测量锁等待与 P99（目标 DB 点更新 ≤5ms，接口热路径 ≤50ms）。
4. **旧读/摘要查询**：`list_rooms`、`sync`、`get_room`、`after_change` 中现有 SQL 均需在真实数据上确认计划没有因为多选两列/多一版本列退化；不新增连接。`/after_change` 与 `room_events` 不读取偏好列。
5. **可选未读数**：如果 API 增加 `unread_count`，只在摘要 SQL 中做 `CASE WHEN r.last_seq > rm.last_read_seq THEN r.last_seq - rm.last_read_seq ELSE 0 END`，无额外表/索引；需要补充 join/recall/sender 边界的真实查询测试。
6. **不应出现的查询**：不需要为偏好建立 per-user 排序表、pin 计数表、通知偏好表或 per-device 表；若后续有人提议按 pinned 在服务端做跨页排序，必须新增查询与游标设计并重新证明 EXPLAIN，本轮不批准无证据索引。

**代表性规模与门槛**：按执行计划最低规模（5 万用户、2 万房间、30 万成员关系、100 万消息、25 万好友关系；Files 100 万不在本 brief）准备真实 seed；在真实 PostgreSQL、真实事务边界下记录计划、扫描/循环/缓冲区/耗时；接口在真实 PostgreSQL/Redis/NATS 下按 1/5/10 并发、每档至少 1000 有效样本 measuring P50/P95/P99（热 JSON 接口 P99 ≤50ms，普通接口 P99 <100ms；DB 点查/索引范围 ≤5ms，复杂列表/同步页 ≤10ms）。不得用无数据/小数据或 mock 代替。

### 4.4 无外键完整性、清理、并发与失败关闭专项测试

- 迁移：空库→最新、已有库重复执行无副作用；runtime 角色无 DDL、可更新 active 行；新列默认值正确；无新 FK/无新雪花 ID；`room_members` 历史行不被误读为 active。`schema_contract` 需扩展检查新列/默认值（但不要在本轮研究阶段修改测试）。
- 权限/失败关闭：非成员、被移除后重入前、房间不存在、旧 membership_epoch/旧设备：偏好设置拒绝且无副作用；读/摘要对该成员仍按 membership epoch/join 语义过滤。偏好不改变发送许可，群禁言仍独立拒绝新消息（`send_message` 仍检查 `muted_now`）。
- 并发：1/5/10 并发置顶/取消置顶、免打扰/取消；与 `remove_member`、重入、发送、已读、撤回交叉运行；断言 `preferences_version` 单调、无丢失更新（按最后提交）、旧 epoch 行不被写、非成员请求不会写出幽灵状态、无 lock inversion/deadlock；偏好操作不增加 `acl_version`、`last_seq`、`last_change_seq`、`room_events`、Outbox 行数。
- 同步：写入后立即读 `/sync` 新页段/下一轮目录页可见；旧 token 仍可解析且不迫使 reset；服务端/客户端同窗口升级；迟到旧摘要不能覆盖新偏好（客户端 reducer 测试 + 真实跨设备 Electron 流程）；无 per-device 存储列或每设备重复写入。
- 客户端：置顶后排序位置正确但 `last_activity_at` 不变；免打扰不改变已读/未读点（若显示计数亦然）；群成员面板禁言状态与会话免打扰状态互不影响；重新加载/断线重连/冷启动后状态来自服务端；错误时保留旧值并展示原因；可访问性上两个图标都有文字标签且不依赖颜色单独传达。
- 撤回回归：保留 S5 现有 sender-only、可见性、幂等、并发 version=2、早期撤回不向加入前成员泄露正文、原 ACK 不变、`room_events`/Outbox 完整；新增偏好操作不改变这些。若 lead 决定加时限，额外验证服务端边界（`created_at`/DB 时间、临界秒、失败不写 version/event），并在 OpenSpec 中明确这是语义变更；未决定前不要写死“2 分钟”。
- 清理：偏好无独立表/无跨表孤儿；成员行/房间生命周期变化的行为需有明确测试；若未来加会话删除/隐藏，按 WuKongIM hidden-through-seq/OpenIM delete-conversation 模式先评审，不在本轮添加。

### 4.5 与现有 Recall/Read/ACL/epoch 语义的兼容性

| 现有语义 | 与置顶/免打扰的关系 | 证据 |
| --- | --- | --- |
| `last_read_seq` 单调且 ≤ `last_seq` | 偏好写入不触碰它；发送者自动读、重入初始化、读并发保持不变 | `service.rs:1329-1338, 1670-1707, 1008-1018`；测试 `room_message_integration.rs:834-886, 1661-1706` |
| 撤回仅 sender、幂等、正文清空、版本递增 | 不因偏好改变权限或可见性；不写偏好到 `room_events` | `service.rs:1580-1668`；`pinned/muted` 不进入 recall 路径 |
| ACL 版本仅随权限/路由变化 | 偏好不递增 `acl_version`、不写 `room.member.changed`/Outbox，不改变 Router 快照 | `service.rs:1182-1207` 对比 `send_message` 的 ACL 携带；`membership_snapshot` |
| membership 历史/epoch/旧移除不刷新重入 | 偏好绑定 active 行；重入新 epoch 默认关闭；旧 summary 不覆盖新 epoch；移除/重入不会把旧置顶/免打扰复活 | `service.rs:1054-1136` 关闭 active 行；`add_member` 新行；前端 `mergeRoomSummary` |
| 连续 `room_seq` 与 `room_events` 可见性 | 撤回保留 seq/事件，新加入按原 `room_seq` 不接收旧 tombstone；偏好不影响分页/日志 floor | `service.rs:1371-1465, 1467-1578`；`sync.rs` 的 room token membership_epoch 检查 |
| `/sync` token 是用户/设备/会话绑定、v2 | 偏好字段是摘要的加法，不改变进度；不建 per-device 投影；不因偏好新增 reset | `sync.rs:13-14, 139-194, 323-451`；若 G2 统一升 v3 由 G2/lead 负责 |

## 5. 未决问题、风险和不建议照搬

### 5.1 未决问题（需 lead/产品冻结）

1. **重入/删除会话是否保留置顶/免打扰**：本轮建议按 active membership epoch，重入重置，会话删除/隐藏不在本轮范围。若产品要求保留，采用备选 B 的独立 per-user 会话状态表；如果同时要做“删除会话”，应参考 WuKongIM `conversation_hidden_through_seq`（不可直接把隐藏字段塞进 `room_members` 历史行）。
2. **置顶上限**：四个实现都没有 pin/favorite 数量上限或服务端校验；本轮建议不设产品上限。若产品有硬性数字，需给出数值、错误码和并发实现并接受相应锁/索引证据。
3. **撤回时限**：OpenIM/Mattermost/Synapse/Stoat 无服务端固定时限；仅 Rocket.Chat 可配置且默认不限；当前 P1 无时限。若目标必须复刻“2 分钟”，请作为显式行为变更冻结，不要在本轮研究中暗改。
4. **群主/管理员撤回他人**：OpenIM/Synapse 等支持部分管理员权限；当前 P1 只允许发送者。建议保持仅发送者（更接近用户指定的微信语义）；如果 G2 角色矩阵希望扩展，需单列权限、审计、撤回通知展示和测试。
5. **未读数是否必须显示、是否纳入系统消息/控制消息**：当前 `has_unread` 足以表示；若显示数字，派生 `last_seq - last_read_seq`。未来若把系统提示、撤回通知、管理员操作写入 `messages`，需要定义哪些消息计入未读（OpenIM 用 options、WuKongIM 用 floor、Mattermost 有 mention 计数）；不能在系统消息进入后才临时改语义。
6. **免打扰在 UI 的展示语义**：Mattermost 在 muted 时隐藏非 mention 未读计数，Rocket.Chat 也有 `hideUnreadStatus`，但这是产品展示策略；我们建议先不隐藏任何未读，直到有 @提及/通知能力。未来 Notifications 服务需要的“偏好读取/事件”契约尚未设计，但不得跨库读 Collaboration。
7. **`preferences_version` 是否接受**：若不接受，必须用客户端串行化/丢弃迟到快照来证明不覆盖新偏好；这是一个可测试的并发语义，不能用“通常会刷新”代替。
8. **服务端置顶分页排序**：当前 UI 由客户端全目录排序；`GET /v1/rooms` 仍按活动时间分页。若未来要求服务端按置顶分页，需要两段查询/新游标和 EXPLAIN；本轮不建议改动既有 API 的游标契约。
9. **消息删除/清理**：本轮不做硬删除、仅我删除、保留策略。若未来做，必须连同 `room_seq` 空洞、ACK 身份、原消息/`room_events`/Outbox 引用、after_change floor 和 reset 一起设计；不能只删 `messages` 行。
10. **撤回后原文是否需要保留给审计**：当前 P1 立即清空正文；OpenIM/Mattermost/Synapse 保留原内容或历史。若未来需要管理员审计，独立设计保留/权限模型，不把原文留在普通消息读取路径。

### 5.2 风险

- 置顶/免打扰若误用 `acl_version` 或 `muted_until`，会同时影响发送权限、成员快照和 Router fail-closed，风险跨出 UI 偏好域。
- 偏好没有版本时，`/sync` 的旧摘要可能覆盖刚成功的设置；现有客户端对 `acl_version` 的守卫不能覆盖“偏好单独变更”。
- 没有 Notifications 服务期间把 `notifications_muted` 说成“通知已关闭”会造成产品虚假承诺；应明确这是已持久化的偏好状态，UI 只展示。
- 若迁移与 G2 的 `room_members.role` 扩展共用同一迁移号/并行改同一迁移，可能冲突；由 lead 排编号并避免并行改共享迁移。
- `room_members` 历史行会保留旧 epoch 的偏好值；任何新查询若忘记 `left_at IS NULL` 会误读旧偏好（现有 active 查询已统一过滤，新查询必须复用 active 语义）。

### 5.3 不建议照搬

- OpenIM 的 map 按时间戳排序/定位（同毫秒覆盖）、会话字段更新部分路径不通知、跨 Mongo/Redis 无本地事务、重复撤回报错。
- Mattermost 以时间戳计未读、软删除后保留正文、共享单体数据库和复杂侧栏 category；我们的 seq/无外键/独立服务边界不同。
- Rocket.Chat 以 `ls` 时间戳为读位置、把未读/收藏/通知全塞订阅、允许 per-user/force 删除和无时限历史保留；与我们单调 seq、不可回退读取、消息不可变身份不同。
- Synapse 的通用 tags 表达偏好，弱类型/弱约束；其 redaction 的 append-only 原内容保留 + 后台 censor 是有价值的日志模型，但我们的 P1 已经清空正文以满足最小数据保留，不应倒退成保留原内容。
- Stoat 直接硬删除消息、ack 不校验单调；我们的连续 seq/同步恢复不允许这样。
- WuKongIM 的存储引擎/分片/floor 机制很成熟，但本轮不引入新存储引擎或第二套目录协议；只借鉴“读/可见性 floor 和未读派生”的原则。

### 5.4 调研缺口

- 四个项目均未发现置顶/favorite 的**数量上限**实现；若产品必须设上限，没有代码先例，需要产品自行定义并用我们的并发测试验证。
- 仅 Rocket.Chat 提供可配置的删除/撤回时限；没有三家共同的固定时限实现。
- 仅 OpenIM 有明确的 per-user message delete (`del_list`)；其余项目没有我们需要的“仅我删除”先例，本轮不做。
- WuKongIM 没有消息 recall，Stoat 没有会话置顶；这些不作为缺失功能的硬凑。
- 本地候选 `research/repos/synapse` 的 HEAD 是 2023-12-13 快照（候选矩阵中的 synapse）；本 brief 的 Synapse 行号绑定该 commit。仓库另有 `research/repos/element-synapse` 2026-12-14 快照，本次未逐文件重跑其行号（唯一哈希一致的证据文件是 `full_schemas/72/full.sql.postgres`）。若 lead 要求使用最新 Synapse 基线，应把行号/行为复核作为独立重跑项。

## 6. 可选后续能力简述（回复/转发/@提及/消息置顶）

以下只作简短评估，不作为本轮必做结论；这些能力属于 [执行计划](../../wechat-im-parity-plan.md) §2.2 的可选能力。

- **回复/引用**：OpenIM 有 `Quote` 内容类型与引用消息存储处理（`open-im-server/pkg/common/storage/controller/msg.go:305-356`，消息模型有 `AtUserIDList`/`Content` 等字段）；Mattermost 用 `RootId`/`ReplyCount`（`server/public/model/post.go:153-176`）；Rocket.Chat 用 `tmid`/`replies` 与 quote attachment（`packages/core-typings/src/IMessage/IMessage.ts:149-181`）；Synapse 用 `m.relates_to`/`m.in_reply_to`；Stoat 消息模型有 `replies`（`crates/core/database/src/models/messages/model.rs:61-67`）。四个以上项目的基础实现都存在；若纳入，需要决定引用内容是否在消息 content JSON 中带快照（会带来原文复制/删除后的可见性/撤回后的引用语义）。这不是置顶/免打扰的必需条件，建议另切片。
- **@提及**：Mattermost 的 mention 结果与 `MentionCount` 是通知/免打扰的核心依赖（`server/channels/app/notification.go:186-190`）；Rocket.Chat 的 `mentions`/`userMentions` 与 `muteGroupMentions`（`IMessage.ts:152`、`sendNotificationsOnMessage.ts:118-123`）；OpenIM 消息模型有 `AtUserIDList`（`pkg/common/storage/model/msg.go:74`）；Synapse 用 `m.mentions` 条件和 push rules；Stoat 消息有 `mentions`/`role_mentions`。@提及是基础的群聊交互，也是“免打扰仍提醒 @我”语义的前提；若产品需要这一语义，应把 @提及和 Notice/Notifications 一起作为后续切片，而不是在无提及模型时添加“mentions-only”未读。
- **转发**：在所检查的四个服务端实现中未见第一等“转发”API/表（Mattermost、Rocket.Chat、Synapse 的检索到的是普通转发/消息复制或协议字段，非独立 forward 模型）；通常由客户端将内容重新发送/复制引用实现。不建议为本轮新增转发模型。
- **消息置顶（message pin）**：这是与“会话置顶”不同的能力；至少 Mattermost（`Posts.IsPinned`，`server/public/model/post.go:153`，pinned posts 查询）、Rocket.Chat（`messages.js`/`IMessage.pinned`，`server/lib/messaging/pins/pinMessage.ts`）、Stoat（`message_pin.rs`、消息 `pinned` 字段）是基础实现。若后续需要，建议单独评估权限（如 `pin-message`/`ManageMessages`）、置顶列表分页、取消置顶与消息撤回后的展示；不要复用会话的 `pinned` 字段或误导为同一功能。

## 7. 真实测试建议（供后续验收计划）

1. **真实依赖**：真实 PostgreSQL 迁移/查询、真实 Redis/NATS 链路和真实 Electron；禁止用内存/mock 数据库证明偏好迁移、行锁、`/sync` 合并或撤回可见性。客户端纯 reducer 测试可作为补充，但不能替代真实后端/桌面链路。
2. **迁移与权限**：验证新列默认值/约束、runtime 角色最小权限、无 FK、迁移重复执行；验证旧数据不被改变；同时执行 G2 角色 migration 后的组合迁移。
3. **偏好 API**：未认证、非成员、已移除、房间不存在、正常成员、直聊/群聊；重复设置相同值、取消、未知字段/非法类型；并发 1/5/10 档；写与成员移除/重入竞态；偏好写入不改变 `acl_version/last_seq/last_change_seq/room_events/outbox`；返回 `preferences_version` 递增。
4. **读/未读边界**：在 `join_seq`/`last_read_seq` 边界加入、重入、标记已读、回退/越界、发送者自动推进、并发发送与读；验证偏好不改变这些；若实现未读数字，覆盖追加、重入、撤回、发送者自己、空房间和通知设置不影响未读。
5. **同步/客户端**：真实 `/v1/sync` 增量页、旧 token、重置、完成页后再次枚举、跨设备可见延迟；客户端合并旧/新摘要、迟到 HTTP 响应、epoch 变化、偏好版本回退；真实 Electron 两设备（或两会话）切换置顶/免打扰并冷启动/断线重连；无新 WS 帧仍最终一致。
6. **撤回/删除边界**：现有 S5 撤回测试全量回归；已读后撤回、撤回后运行 after_change/新成员加入、发送者移除/重入、重复/并发撤回、撤回最后一条消息对摘要排序/未读的影响；决定时限后测边界和错误码；不得静默改现有断言。撤回不写偏好；偏好不写 `room_events`。
7. **性能/EXPLAIN**：按执行计划 §6.1 的代表规模（用户/房间/成员/消息）跑 §4.3 SQL 的 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，同时保留 1/5/10 并发 P99 原始样本和计算脚本；分布稀疏/密集用户分别验证；每次迁移或查询变化后重跑并绑定 revision。
8. **故障/恢复**：PostgreSQL/Redis/NATS/Worker 重启后偏好状态与已读/撤回一致；Outbox 故障与偏好无交互；`/sync` token 过期/日志裁剪按现有 reset/校准测试；Electron Main/preload 受控路由、CSP/sandbox 不得因新设置接口放宽。

