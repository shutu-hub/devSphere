# 群资料、成员、角色、禁言、群主转让、退出/解散与群头像调研

日期：2026-12-16。调研范围：微信式基础 IM 的群资料（群名、公告、头像）、固定角色与管理员边界、成员邀请/加入/退出/移除/重入、个人禁言与全员禁言、群主转让、解散、群头像文件引用，以及这些变化与现有 `/sync`、Outbox、Realtime 的边界。

本文件是 Phase 0 的只读源码调研与适配方案，不是最终设计；`openspec/changes/g2-contacts-groups/design.md` 只作为输入，其候选表结构没有直接冻结为本结论。本次没有改业务代码、OpenSpec、迁移、容器、数据库或 Git 历史；所有证据来自本地 `research/repos/` 克隆的实际代码，行号对应下文记录的 commit。

## 0. 结论摘要与采用/拒绝

- **持久模型可以完全复用现有房间事实表，不新增群表。** 继续使用 `rooms` 保存群名/公告/状态/全员禁言/资料版本，使用 `room_members` 保存当前和历史的 role、join_seq、muted_until、membership_epoch。OpenIM 把角色、禁言、加入时间直接放在成员记录；Mattermost 放在 `channelmembers`；Rocket.Chat 放在 `subscriptions.roles`；Synapse 放在 `m.room.power_levels` 状态事件；Stoat 放在 server/channel 文档与 member 记录。没有项目为固定三角色建独立角色事实表。
- **Wave 1 建议只追加 `rooms.status`、`rooms.announcement`、`rooms.profile_version`、`rooms.mute_all`；`room_members` 只扩展 role CHECK 并增加“每个房间最多一个 active owner”的部分唯一索引。** 不新增群资料表、群角色表、群禁言表或群成员表；不向 `room_events` 写非消息事件；不新增外键。
- **`join_seq` 已经是本项目比多数开源实现更严格的“加入前不可见”实现，必须保留。** Synapse、Dendrite、Zulip 有真实的加入前历史可见性实现；OpenIM、Mattermost、Rocket.Chat、Stoat 的成员加入没有等价的按加入点的消息可见性边界。新成员或重入成员取 `join_seq = rooms.last_seq`、`last_read_seq = join_seq`，不可复用旧 epoch 的未读/加入边界。
- **`profile_version` 与 `acl_version` 分开是对的，但这是本地增强，不是开源共识。** 所查项目普遍没有资料乐观版本：Mattermost `UpdateChannel` 是无条件更新；Rocket.Chat `saveRoomSettings` 是读后逐字段写；OpenIM/Stoat 也没有 expected-version 检查；Synapse 用状态事件/DAG 状态解析而不是客户端版本的 CAS。项目需要自己的版本冲突测试。
- **“每个 active 群有且仅有一个 owner”的数据库保证超过所有对照项目。** Rocket.Chat 用“最后一个 owner 不能移除”的应用层计数，存在并发 TOCTOU 风险；OpenIM 没有 owner 唯一约束；Stoat 的 owner 是单个字段，但退出群时会自动把 owner 转给第一个成员或删除群。Syncwave 应用“至多一个”的 partial unique index 加事务内顺序更新（先降旧 owner、再升新 owner），并补测试保证“至少一个”。
- **群主转让语义不要照抄 OpenIM 源码。** OpenIM 把旧 owner 的角色改成新 owner 转让前的角色（可能仍是 admin），G2 设计选择旧 owner 一律降为 member；本调研建议维持 G2 的产品选择，但把它明确标为产品规则而非行业默认。OpenIM 还在转让事务外先清除目标禁言，若转让失败会产生部分副作用。
- **邀请方式建议保持 G2 的“active 成员直接邀请自己的当前好友，无审批、无邀请链接/二维码”。** 对照中直接加入/添加存在于 OpenIM（非验证群）、Mattermost、Rocket.Chat、Stoat group；审批/邀请码/链接存在于 OpenIM 验证群、Rocket.Chat join code、Stoat invite code、Matrix invite/join rules。**“必须邀请人好友”只有 Stoat 有部分代码先例（且其 `is_friends_with` 把 `Friend` 和 `User` 都视为可邀请），OpenIM/Mattermost/Rocket.Chat/Matrix 都不按好友关系限制群邀请。** 这是本项目的产品策略，需在规格中明确，不能宣称照搬了成熟实现。
- **发送禁言与会话免打扰必须分开。** 发送禁言由 `room_members.muted_until`（个人）和 `rooms.mute_all`（全员）在发送事务内判定；通知免打扰是每个用户对某个会话的偏好（Mattermost 的 notify_props、OpenIM 的 conversation.recv_msg_opt、Stoat 的 NotificationSetting、Zulip 的 subscription.is_muted），不应写入 `muted_until`，且不属于本群管理切片的 schema。
- **头像只保存文件引用，不复制文件元数据，也不保存可变 URL。** 最可借鉴的是 Rocket.Chat 的“房间只存 avatarETag、字节与元数据在单独上传/文件集合”，以及 Synapse 的“房间状态事件只放 mxc URL、媒体元数据另存”；Stoat 把完整 `File` 嵌进 server/channel 文档属于应拒绝的反例；OpenIM 的裸 `face_url` 字符串虽不复制元数据，但没有引用校验/生命周期。
- **群头像不在 G2 设计的当前范围内；它与用户执行计划中“群头像”目标冲突。** 建议 Wave 3 在 Files 服务真实可用时再追加 `rooms.avatar_file_id bigint NULL`（无 FK、无元数据），并以独立迁移和 Files 访问控制完成；Wave 1 不伪造群头像 API/URL。字段的最终时点由 lead 在 Phase 1 的 holistic schema 冻结时决定。
- **同步/事件只扩展现有链路。** 成员增删继续写 `user_control_events(room.added/room.removed)` 和 `room.member.changed` Outbox；群资料、公告、角色、禁言、全员禁言、解散通过现有 `/sync` 房间目录/详情及 `acl_version`/`profile_version` 收敛，不新增第二步同步，不新增 WS 帧，不新增 Outbox 类型。解散必须至少写入一条能令 Router 重新读取权威成员快照的 `room.member.changed`（现有 Router 只看 `room_id` 与 `acl_version`）。G2 文案要求的逐成员 `room.member.changed` 会产生最多 500 条同义事件，建议重新评估，详见第 5、6 节。
- **证据缺口明确。** (1) “仅好友可邀请”没有 3 个代码先例（仅 Stoat 部分支持）；(2) “数据库级唯一 owner”没有开源先例，是本项目加固；(3) 加入前隐藏历史只有 Synapse、Dendrite、Zulip 的代码证据；(4) Mattermost 没有频道头像、没有单用户发送禁言、没有频道 owner；(5) Synapse/Matrix 没有群主转让/群解散语义，只有 power levels 与管理员房间 shutdown。以上均不得用名称相近的功能硬凑。

## 1. 范围与待验收问题

本 brief 回答以下问题：

1. 群资料/公告/头像应放在哪张表，是否需要版本；公告与群名并发修改如何避免丢失更新。
2. owner/admin/member 三角色是否足够；管理员能管理谁；是否允许全局管理员绕过。
3. 成员如何加入、邀请权限如何判定、邀请人是否必须好友；加入后是否可见加入前历史，重入如何分配 `join_seq`。
4. 退出、移除、重新加入的成员记录如何保留；owner 能否退出/被移除；目标 epoch 如何防止旧操作。
5. 个人禁言、全员禁言、会话/群通知免打扰的边界，以及各自对发送、路由和幂等重试的影响。
6. 群主转让和解散的事务边界、锁顺序、唯一性保证、事件与历史保留。
7. 群头像如何只引用文件 ID，如何与 Files 服务、权限、替换/删除和同步集成。
8. 现有 `rooms`、`room_members`、`room_events`、`user_control_events`、`outbox_events` 的复用程度，新增字段/索引的必要性和替代方案。
9. 现有查询/索引、EXPLAIN 与并发测试需要注意什么。

非本切片：公开群、二维码/邀请链接、入群申请/审批、群封禁列表、自定义角色/权限组、群系统消息时间线、群头像上传与 Files 服务实现（Wave 3）、会话置顶/免打扰 UI（Wave 2）。它们不能被用来作为本切片表结构的前置借口，也不能在本切片中伪造。

## 2. 项目、commit 与版本

所有引用都以本表的本地克隆为准；源码均只读检查。`synapse` 的本地克隆停在 2023-12-13，`element-synapse` 是更新的 Element 分支；本文涉及 Synapse 的行号主要使用 `element-synapse`，并同时保留两份记录的差异。Dendrite/Zulip 只用于补强“加入前可见性”；未查到的功能按缺口记录，不假装覆盖。

| 简称 | 仓库 | 分支 | HEAD commit | commit 日期 | 本地路径 |
| --- | --- | --- | --- | --- | --- |
| OpenIM | https://github.com/openimsdk/open-im-server.git | main | `a101d85ec16cc21bec60005169725adc1ae5649a` | 2026-11-10 | `research/repos/open-im-server` |
| Mattermost | https://github.com/mattermost/mattermost.git | master | `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` | 2026-12-15 | `research/repos/mattermost` |
| Element-Synapse | https://github.com/element-hq/synapse.git | develop | `6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619` | 2026-12-14 | `research/repos/element-synapse` |
| Synapse（旧克隆） | https://github.com/matrix-org/synapse.git | develop | `be65a8ec0195955c15fdb179c9158b187638e39a` | 2023-12-13 | `research/repos/synapse` |
| Rocket.Chat | https://github.com/RocketChat/Rocket.Chat.git | develop | `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9` | 2026-12-15 | `research/repos/Rocket.Chat` |
| Stoat | https://github.com/stoatchat/stoatchat.git | main | `a44d87cb1a37a8ddcda1469e4c5cd953fff9e566` | 2026-12-14 | `research/repos/stoatchat` |
| Zulip | https://github.com/zulip/zulip.git | main | `03386f8f584a1008ac816459200108138d2b923c` | 2026-12-15 | `research/repos/zulip` |
| Dendrite | https://github.com/matrix-org/dendrite.git | main | `084181332b5c364e2442d3c98522ad8848bc4d36` | 2024-11-25 | `research/repos/dendrite` |

本文同时引用当前工作树（未视为外部项目证据或最终设计）的现有实现：

- `syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql`
- `syncwave-rust/services/collaboration/src/service.rs`、`sync.rs`、`http.rs`、`outbox.rs`
- `syncwave-rust/services/realtime/src/router.rs`、`internal.rs`
- `openspec/changes/g2-contacts-groups/design.md`、`specs/group-management/spec.md`

## 3. 分机制代码证据

### 3.1 群资料（群名、公告、头像字段）的模型与写权限

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `pkg/common/storage/model/group.go:21-36` | 群文档直接持有 `group_name`、`notification`（公告）、`face_url`（头像 URL）、`status`、`need_verification` 等；没有资料版本字段。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1147-1204` | `SetGroupInfoEx` 只允许 owner/admin（或系统管理员）修改，`Notification/Name/FaceURL` 等直接写群文档；没有 expected version。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1054-1099` | 旧 `SetGroupInfo` 同样是 owner/admin 校验后 `UpdateGroup`；资料变化后通过通知发送，群字段更新没有乐观并发检查。 |
| Mattermost `ce27e4da` | `server/channels/db/migrations/postgres/000049_create_channels.up.sql:1-17`；`server/public/model/channel.go:81-128` | `channels` 直接持有 `displayname/name/header/purpose` 和 `deleteat/updateat`；没有频道头像字段（`BannerInfo` 是文本/颜色，不是图像文件）。 |
| Mattermost `ce27e4da` | `server/channels/api4/channel.go:362-440` | 修改公开/私有频道属性需要 `manage_*_channel_properties`；后续把请求字段合并进当前频道并调用 `UpdateChannel`，没有客户端版本参数。 |
| Mattermost `ce27e4da` | `server/channels/store/sqlstore/channel_store.go:833-908` | `Update` 只做事务性整行更新并刷新 `UpdateAt`；WHERE 仅为 Id，没有 compare-and-swap。 |
| Rocket.Chat `ba1d9c40` | `packages/core-typings/src/IRoom.ts:12-88` | 房间文档直接保存 `name/fname/topic/announcement/description/announcementDetails/avatarETag` 等；没有资料版本字段。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/saveRoomSettings.ts:435-524` | 读 `Rooms.findOneById` 后在多个独立写操作中保存字段；没有 expected version。字段保存前有“与当前值相同则不写”的优化（`:261-284`）。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/saveRoomSettings.ts:240-247` | 头像另外要求 `edit-room-avatar` 权限；资料变更不是所有登录成员都能做。 |
| Synapse `6ac8a08d` | `synapse/api/constants.py:148-168`；`synapse/handlers/room.py:1692-1708` | 名称、topic、avatar 是 `m.room.name`、`m.room.topic`、`m.room.avatar` 状态事件；默认要求 power level 50 的 RoomAvatar/Name，别名等更高。 |
| Synapse `6ac8a08d` | `synapse/handlers/stats.py:303-310`；`synapse/storage/schema/main/full_schemas/72/full.sql.postgres:759-771` | `room_stats_state` 把 name/topic/avatar 物化供查询；头像存的是事件中的 `url` 字符串，不是文件元数据。资料写用状态事件 DAG，而不是 expected version。 |
| Stoat `a44d87c` | `crates/core/database/src/models/servers/model.rs:17-69`；`crates/core/database/src/models/channels/model.rs:45-75` | server/group 文档直接持有 `name/description/icon`；owner 是单字段；没有资料版本。 |
| Stoat `a44d87c` | `crates/delta/src/routes/servers/server_edit.rs:54-68,155-189`；`crates/delta/src/routes/channels/channel_edit.rs:36-40,144-147` | 资料字段要求 `ManageServer`/`ManageChannel` 或 owner；先读后 `update`，没有版本冲突检测。 |

**对照结论：** 群名/公告放 `rooms`、头像只放引用是各家共同方向；版本字段是 Syncwave 自己的并发加固，不能用“3 个项目也这么做”来论证，但可以用 Mattermost/Rocket.Chat/OpenIM 的实际缺陷说明为什么需要本地 expected-version。

### 3.2 角色与管理员权限边界

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `internal/rpc/group/group.go:556-624` | owner 可移除任意非 owner；admin 只能移除普通成员，不能移除 owner 或其他 admin；普通成员不能移除（系统 admin 例外）。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1503-1535` | 禁言规则：owner 不可被禁言；admin 只能由 owner 禁言；普通成员可由 owner/admin 禁言。全员禁言由 `MuteGroup` 使用 `CheckGroupAdmin`，owner 和 admin 都可调用（`:1577-1596`）。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1261-1322` | 只有 owner 能转让；目标禁言在转让事务前被单独清除（`:1305-1311`）。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1599-1716` | 角色任免不能设置 owner（`:1612-1613`）；admin 不能改 owner/其他 admin，普通成员不能改他人；owner 不能改自己的角色；系统管理员可以绕过（`:1599-1608`）。 |
| Mattermost `ce27e4da` | `server/public/model/role.go:965-1025` | 内置 `channel_user` 与 `channel_admin` 角色权限由字符串权限集合组成；`channel_admin` 有 `manage_channel_roles`，但没有单一 owner 角色，权限可按 scheme 调整。 |
| Mattermost `ce27e4da` | `server/channels/app/channel.go:1564-1670`；`server/channels/api4/channel.go:423-425` | 修改成员角色需要 `manage_channel_roles`；角色集合以 scheme role 字段落库。 |
| Mattermost `ce27e4da` | `server/public/model/channel.go:81-128` | 频道只有 `creator_id`，没有 owner 字段；创建者不天然拥有管理权，管理来自权限。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/addRoomOwner.ts:13-27,55-75`；`removeRoomOwner.ts:11-52` | owner 是 subscription 上的角色；`set-owner` 权限授予 admin/owner；添加/移除 owner 是独立调用，移除前只做 `countUsersInRole('owner')` 应用层检查。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/authorization/constant/permissions.ts:10,44,63-68` | `set-owner`/`set-moderator` 默认授予 admin、owner；`mute-user`、`remove-user`、`edit-room-avatar` 默认授予 admin、owner、moderator；存在全局 `admin` 权限角色。 |
| Synapse `6ac8a08d` | `synapse/event_auth.py:701-809` | 邀请受 `invite` level 约束；踢人受 `kick` level 约束且必须高于目标；封禁受 `ban` level 约束且必须高于目标；公开/邀请/knock/restricted 的加入由 join rules 决定。 |
| Synapse `6ac8a08d` | `synapse/event_auth.py:973-1118` | `m.room.power_levels` 修改可以提升/降低用户级别，但不能操作高于自己的 level，不能移除等于自己 level 的其他用户；没有 owner/admin 的固定枚举。 |
| Stoat `a44d87c` | `crates/core/permissions/src/impl.rs:48-78` | server owner/privileged 直接得到全部安全权限；其他成员由默认权限和角色 override 计算，超时成员被限制为 `ViewChannel/ReadMessageHistory`。 |
| Stoat `a44d87c` | `crates/delta/src/routes/servers/member_edit.rs:167-198`；`crates/delta/src/routes/servers/member_remove.rs:31-53` | 角色和踢人都按“成员排名/角色排名必须更低”拒绝；owner 不能被踢（`member_id.id == server.owner`）。 |
| Stoat `a44d87c` | `crates/delta/src/routes/servers/server_edit.rs:65-80` | owner 变更要求当前 owner（或 privileged）并使用 MFA/validated ticket；角色不是固定 owner/admin/member 三角色，而是任意 rank 的角色集合。 |

**对照结论：** 所有成熟实现都把最终权限边界放在服务端；固定三角色是 Syncwave 的范围简化。多数实现（OpenIM、Rocket.Chat、Stoat、Mattermost 的 scheme、Synapse 的 server admin）存在“平台管理员/服务器管理员绕过房间权限”的路径；Syncwave 目前没有 G2 范围内的全局管理员契约，**不能在没有正式权限模型的情况下照搬这种绕过**，应由后续治理规格明确规定。

### 3.3 邀请方式与邀请权限

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `internal/rpc/group/group.go:364-438` | 任何群成员（或系统管理员）可通过 `InviteUserToGroup` 邀请；若非 owner/admin 且群设为 `AllNeedVerification`，则创建 `GroupRequest` 等待审批；否则直接写成员。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:441-478` | 直接加入时立即批量写成员，随后才 `setMemberJoinSeq`；本实现不对被邀请人做好友关系校验。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:931-1006` | 可申请加入：`NeedVerification == Directly` 时直接写成员，否则写 `GroupRequest`；同样没有好友门禁。 |
| Mattermost `ce27e4da` | `server/channels/api4/channel.go:2727-2856` | 添加成员：公开频道加自己需要 `join_public_channels`/读权限，添加他人需要 `manage_public_channel_members`；私有频道需要 `manage_private_channel_members`；不是好友关系。 |
| Mattermost `ce27e4da` | `server/public/model/role.go:965-998` | 默认 `channel_user` 权限集里包含 `manage_public_channel_members` 与 `manage_private_channel_members`，说明邀请是权限位而非固定 owner 特权。 |
| Mattermost `ce27e4da` | `server/channels/app/channel.go:2211-2268` | `AddChannelMember` 对已存在成员先返回已有成员（重复添加幂等），再写成员并产生 join 系统消息。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/addUsersToRoom.ts:20-48` | 邀请需要 `add-user-to-joined-room`（房间内成员），或房间类型的 `add-user-to-any-c-room`/`add-user-to-any-p-room`；不查好友。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/authorization/constant/permissions.ts:10` | 默认 `add-user-to-joined-room` 只属于 admin/owner/moderator，不是所有普通成员。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/services/room/service.ts:191-227` | 通过 `rooms.join` 加入时检查房间访问、join code；join code 是可选加入门槛，不是好友门槛。 |
| Synapse `6ac8a08d` | `synapse/event_auth.py:701-720,765-779` | 邀请是 `m.room.member` 状态事件，邀请者需在房且达到 invite power level，目标不能已加入/被封禁；目标接受后 join 还需满足 join rules（invite/public/knock/restricted）。 |
| Stoat `a44d87c` | `crates/delta/src/routes/channels/group_add_member.rs:28-45` | group 加成员需要 `InviteOthers`，并用 `is_friends_with` 拒绝非好友；这是最接近“成员只能邀请好友”的代码先例。 |
| Stoat `a44d87c` | `crates/core/database/src/models/users/model.rs:129-138,422-442` | `is_friends_with` 同时接受 `Friend` 与 `User` 两种关系状态，因此不能直接等同于“仅互为好友”。 |
| Stoat `a44d87c` | `crates/delta/src/routes/channels/group_create.rs:30-37` | 创建 group 时逐个检查目标与创建者的关系，仅接受 `Friend` 或 `User`；这是与 G2“初始成员必须都是创建者好友”最接近的代码，但同样不等同于严格好友。 |
| Stoat `a44d87c` | `crates/delta/src/routes/channels/invite_create.rs:45-62`；`crates/delta/src/routes/invites/invite_join.rs:23-36` | 另一种邀请是带 max_uses/expires 的邀请码，join 时消耗一次；这是邀请链接模式，不属于本切片。 |

**对照结论：** “群主/管理员邀请”“有权限的成员邀请”“任意成员邀请”“邀请码/审批”在各家有不同组合。Syncwave 选择“任何 active 成员可直接邀请自己的好友”，是 OpenIM 风格（普通成员可邀请）加 Stoat 式好友校验的产品组合；需要验收测试和明确文案，不能称为某个项目的默认行为。

### 3.4 加入前可见性与 `join_seq`

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| Synapse `6ac8a08d` | `synapse/visibility.py:526-598` | `history_visibility` 按事件时的成员关系判定：`joined` 仅成员可见，`invited` 允许邀请时可见，`shared`/`world_readable` 放宽；不是把新成员统一截断到加入 seq，而是按事件时状态检查。 |
| Synapse `6ac8a08d` | `synapse/visibility.py:379-510` | 客户端事件过滤在发送前再次按 `_check_membership` 检查；own membership event 特殊处理；新加入成员不能绕过 history visibility。 |
| Synapse `6ac8a08d` | `tests/test_visibility.py:673-719` | 明确测试：用户加入 `joined` 房间后只能看到自己的 join/leave 以及其间消息，看不到之前或之后的消息。 |
| Dendrite `08418173` | `syncapi/internal/history_visibility.go:55-101,107-189` | 实现同样的 `joined/invited/shared/world_readable` 判定（`allowed()`），对 `joined` 只允许事件时成员可见；并发/状态错位会用当前成员关系过滤。 |
| Zulip `03386f8f` | `zerver/lib/message.py:598-648` | `history_public_to_subscribers=false` 时，读取消息必须同时“有该消息的 UserMessage 行（加入前没有）”且“当前仍订阅”；不是 join_seq 截断，而是发送时为订阅者生成可见记录。 |
| Zulip `03386f8f` | `zerver/lib/streams.py:1209-1243`；`zerver/lib/stream_subscription.py:232-254` | `can_access_stream_history` 按 web-public、realm-public、protected 分类；protected 历史只有订阅者可访问，`UserMessage` 历史查询另行限制。 |
| Zulip `03386f8f` | `zerver/tests/test_subs.py:1330-1369` | 测试在 private、protected history 房间中，新订阅者看不到加入前上传的附件/消息。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1049-1052`；`internal/rpc/conversation/conversation.go:466-478` | 新成员加入时把会话 `max_seq` 置 0，移除时置为当前最大 seq；未见按加入时间过滤消息的成员可见性字段。与 Synapse/Zulip 的加入前隐藏不同。 |
| Mattermost `ce27e4da` | `server/channels/app/channel.go:2137`；`server/channels/store/sqlstore/channel_member_history_store.go:42-80` | 加入/离开只写 `channelmemberhistory` 审计表；频道消息访问没有按 join time 的可见性过滤（该表用于合规/统计）。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/rooms/addUserToRoom.ts:102-127`；`packages/core-typings/src/ISubscription.ts:11-85` | 加入时新建 subscription，带 `ts` 和通知偏好；subscription 没有 history-cutoff/join_seq 字段，读取路径以当前房间访问权限为准。 |
| Stoat `a44d87c` | `crates/core/database/src/models/channels/model.rs:339-390`；`crates/core/database/src/models/server_members/model.rs:20-54` | group 通过 recipients 加入，server member 记录 `joined_at`，但消息可见性没有加入时间/历史裁剪字段。 |
| 现有 Syncwave | `syncwave-rust/services/collaboration/src/service.rs:1404-1438,1602-1604`；`migrations/0001_collaboration_init.sql:39-49` | 现有读取已强制 `room_seq > join_seq`；新成员加入取当前 `last_seq`，重入取新的 epoch 与加入边界。不要为群管理另造可见性机制。 |

**对照结论：** 本项目已有 `join_seq` 是更强的持久化边界；Synapse/Dendrite/Zulip 是仅有的 3 个明确实现“加入前历史不可见”的代码来源，其中两个是 Matrix 实现。不要把它换成按时间戳/按成员状态事件查询的模型（会破坏现有无历史行扫描和稳定同步），也不要照 OpenIM/Mattermost/Rocket.Chat/Stoat 的“全历史可见”。

### 3.5 退出、移除、重新加入与历史成员记录

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1009-1038` | owner 不能直接退出；非 owner 退出调用硬删除成员后发通知，并把该用户的会话 `max_seq` 设为当前最大 seq。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:556-624` | 踢人入口包含 owner 不可被踢、操作者不能踢自己、admin 不能踢 owner/admin、普通成员不能踢；群成员集合从文档删除。 |
| OpenIM `a101d85` | `pkg/common/storage/database/mgo/group_member.go:33-44,94-115` | `(group_id,user_id)` 建唯一索引；移除是删除文档（不是历史 epoch），重新加入是重新插入。 |
| Mattermost `ce27e4da` | `server/channels/api4/channel.go:3163-3220`；`server/channels/app/channel.go:3393-3421` | 成员可自行退出；移除他人需要公开/私有频道管理权限；`RemoveUserFromChannel` 写离开历史并发布成员移除事件。 |
| Mattermost `ce27e4da` | `server/channels/app/channel.go:2981-3036` | 公开频道可自行 join；私有频道走邀请/管理路径；成员表以 `(channelid,userid)` 为主键，无 epoch 历史。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/leaveRoom.ts:10-47` | 非最后 owner 可退出；最后 owner 必须先转让；实际移除委托给 `removeUserFromRoom`。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/removeUserFromRoom.ts:16-115` | 踢人需要 `remove-user` 或房间类型权限；最后 owner 不能移除自己；移除时删除 subscription 并清理 owner/moderator 角色。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/rooms/addUserToRoom.ts:102-127` | subscription 存在则返回；被 banned 的 subscription 会被删除后重建；重入没有旧 epoch/历史边界。 |
| Stoat `a44d87c` | `crates/delta/src/routes/channels/group_remove_member.rs:31-52` | group 只有 owner 能移除成员，不能移除自己；`remove_user_from_group` 更新 recipients。 |
| Stoat `a44d87c` | `crates/core/database/src/models/channels/model.rs:777-819` | group owner 退出时自动把 owner 转给 recipients 中的第一个其他用户；只剩自己时直接删除 group（与该设计“owner 不能退出/只能解散”不同）。 |
| Stoat `a44d87c` | `crates/core/database/src/models/server_members/model.rs:292-339` | member 移除是 soft delete；如果仍在 timeout，记录保留到 timeout 过期；测试 `:349-409` 显示被踢后重入仍可能继承 timeout（生命周期缺陷，不要照搬）。 |
| Synapse `6ac8a08d` | `synapse/handlers/room_member.py:983-1053` | 已有状态会区分 ban/leave/kick；ban 成员不能再被普通 invite/join，取消 ban 才可重新加入；重复的同类 membership 事件会返回原 event（`:1022-1033`）。 |
| Synapse `6ac8a08d` | `synapse/event_auth.py:780-809` | kick 需要较高 power level，ban 需要 ban level 且高于目标；owner 等价物是最高 power level，可被更高/服务器管理员操作。 |

**对照结论：** OpenIM 使用硬删除+重新插入，Mattermost/Rocket.Chat 用当前成员行，Stoat 有历史成员/软删除但没有 epoch；Syncwave 的 `membership_epoch` 历史行更严格，能正确支持“旧移除不清新重入、旧 epoch 不可复活”。保留现有模型，不为群管理再建一张成员历史表。

### 3.6 单成员禁言、全员禁言、通知免打扰

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `pkg/common/storage/model/group_member.go:21-33` | 成员记录有 `mute_end_time`、`role_level`、`join_time`、`join_source`/`inviter`；禁言是成员字段，不是会话设置。 |
| OpenIM `a101d85` | `internal/rpc/msg/verify.go:120-137` | 发送群消息时：owner 豁免；普通成员若 `MuteEndTime >= now` 拒绝；群 `GroupStatusMuted` 时除 admin 外的成员拒绝；全员禁言存储在群 `status`，与解散状态共用同一字段。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1503-1596` | 个人禁言按 owner/admin 边界执行，可设置秒数；全员禁言通过 `UpdateGroupStatusMap` 设置群状态，是独立发送限制路径。 |
| OpenIM `a101d85` | `pkg/common/storage/model/conversation.go:21-34`；`internal/rpc/conversation/conversation.go:650-655` | `RecvMsgOpt` 属于每个用户会话（通知/接收偏好），与成员禁言不是同一事实；另外有 `is_pinned` 等会话状态。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/muteUserInRoom.ts:11-69`；`apps/meteor/server/lib/authorization/canSendMessage.ts:45-54` | 房间文档的 `muted` 用户名数组阻止发送，没有到期时间；只读房间另用 `ro`/`unmuted`。 |
| Rocket.Chat `ba1d9c40` | `packages/models/src/models/Rooms.ts:1738-1789` | `$addToSet/$pull` 修改 `muted`/`unmuted` 数组；与订阅通知偏好分开存储。 |
| Rocket.Chat `ba1d9c40` | `packages/core-typings/src/ISubscription.ts:55-65` | subscription 存 `desktopNotifications/mobilePushNotifications/emailNotifications/disableNotifications` 等通知偏好；这些是免打扰语义，不是禁止发送。 |
| Stoat `a44d87c` | `crates/core/database/src/models/server_members/model.rs:41-49` | member 有 `timeout`（时间戳）、`can_publish/can_receive`（语音权限）等；timeout 是服务器级成员限制。 |
| Stoat `a44d87c` | `crates/core/permissions/src/models/channel.rs:129-130`；`crates/core/permissions/src/impl.rs:73-75,146-148` | timeout 成员只保留 `ViewChannel/ReadMessageHistory`，不能发送；这是权限计算层统一处理，不依赖消息代码特判。 |
| Stoat `a44d87c` | `crates/delta/src/routes/channels/notifications_set.rs:7-30`；`crates/core/database/src/models/notification_settings/model.rs:5-24` | 频道通知偏好（AllMessages/Mentions/None）独立于 timeout，按 user/channel/server 保存；server 设置作为频道默认。 |
| Mattermost `ce27e4da` | `server/public/model/channel_member.go:267-277,302-310` | 频道“mute”实际是把 notify_props 的 `mark_unread` 改成 mention 级；它是通知/未读偏好，不是禁止发送。 |
| Mattermost `ce27e4da` | `server/channels/app/channel.go:4323-4348` | `ToggleMuteChannel` 只改当前用户成员通知设置；没有对某个成员设置发送禁言的接口。 |
| Mattermost `ce27e4da` | `server/public/model/permission.go:2730-2745`；`server/public/model/role.go:965-998` | 发送控制可通过频道 moderation 删除 `create_post` 权限，但这是角色级权限，不是按用户按时间的禁言。 |
| Zulip `03386f8f` | `zerver/models/streams.py:368-424` | subscription 有 `is_muted` 和通知开关；这是每人/频道的免打扰配置，不是全群禁言。 |

**对照结论：** “禁言”必须拆成三种不同事实：个人发送禁言（时间字段）、全员发送禁言（房间级开关）、每个用户的会话/群通知免打扰（Wave 2 的订阅或成员通知偏好）。Syncwave 继续使用 `room_members.muted_until` 表示个人发送禁言；新增 `rooms.mute_all` 表示全员发送禁言；不在本切片为免打扰加列。**OpenIM 的全员禁言复用了 group.status，不采用；Rocket.Chat 的永久 muted 数组缺少到期时间，也不采用。**

### 3.7 群主转让与唯一性

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1261-1322` | 校验 old owner 权限/目标成员后，若目标被禁言先调用 `CancelMuteGroupMember`（独立操作）；之后才调用 DB 转让。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1313`；`pkg/common/storage/controller/group.go:421-434`；`pkg/common/storage/database/mgo/group_member.go:125-139` | DB 事务内用两次 update 更新两人角色，旧 owner 的 new role 传入的是 `newOwner.RoleLevel`；没有唯一 owner 约束，也没有行锁防止并发双转让。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/addRoomOwner.ts:41-58`；`removeRoomOwner.ts:46-57` | 通过 subscription 角色增删实现多 owner；移除最后 owner 前先 `countUsersInRole('owner', rid)`，计数与写入不在同一个原子声明中，存在并发双移除风险。 |
| Rocket.Chat `ba1d9c40` | `packages/core-typings/src/IRoom.ts:12-88` | 房间文档没有 owner 单字段；`u` 是创建者，房间 owner 来自 subscription 的角色集合，因此没有“转让”这一单事务操作。 |
| Stoat `a44d87c` | `crates/delta/src/routes/channels/channel_edit.rs:70-108` | group owner 字段可由当前 owner 修改；目标必须在 recipients 中且不是 bot；更新后发 ownership system message；没有版本校验。 |
| Stoat `a44d87c` | `crates/delta/src/routes/servers/server_edit.rs:65-80,167-180` | server owner 字段只有当前 owner（或 privileged）可改，且要求 MFA validated ticket；目标必须是成员；读写没有乐观版本。 |
| Mattermost `ce27e4da` | `server/public/model/channel.go:81-128` | 频道模型只有 `CreatorId`，无 owner 字段；没有群主转让概念。 |
| Synapse `6ac8a08d` | `synapse/event_auth.py:973-1118` | 没有 owner 转让操作；可通过一次 `m.room.power_levels` 状态事件调整多个用户 power level，从状态事件层面是单一原子事件，但语义是权限级别而不是群主。 |

**对照结论：** 三个相对可比的实现（OpenIM、Rocket.Chat、Stoat）都不能提供 Syncwave 所需的“单事务把唯一 owner 从 A 转给 B，旧 owner 必为 member，同时清除禁言且无并发空窗”的完整保证。本项目应把 partial unique index、锁顺序和失败原子性作为本地验收重点；旧 owner→member 属于 G2 产品规则，需明确记录与 OpenIM 角色继承的差异。

### 3.8 解散/删除与历史保留

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1449-1500`；`pkg/common/storage/controller/group.go:273-308` | `DismissGroup` 在事务内把 group.status 置 dismissed，可选择删除成员；成员的版本日志也更新；通知在事务后发出。发送校验 `msg/verify.go:92-100` 拒绝 dismissed 群。 |
| OpenIM `a101d85` | `internal/rpc/group/group.go:1040-1047`；`internal/rpc/conversation/conversation.go:466-478` | 被移除成员的会话 seq 被设为当前最大；群消息/群文档未删除（可选择 `DeleteMember`），行为与硬删除不同。 |
| Mattermost `ce27e4da` | `server/channels/app/channel.go:1900-2049`；`server/channels/store/sqlstore/channel_store.go:1091-1101` | 删除频道是把 `DeleteAt` 软置位并更新 `UpdateAt`，频道消息保留；有 RestoreChannel（`app/channel.go:1116`）可以恢复；成员行不会被统一关闭。 |
| Mattermost `ce27e4da` | `server/channels/app/channel.go:1973-2048` | 软删除后发系统消息并广播删除事件；不是终态（可恢复），也没有 owner。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/eraseRoom.ts:25-49`；`apps/meteor/server/lib/rooms/deleteRoom.ts:8-28` | 删除房间权限通过 room directives，然后依次删除文件、消息、subscriptions、房间头像、房间文档；这些删除调用不在一个可见的数据库事务内，且是真正删除历史。 |
| Stoat `a44d87c` | `crates/delta/src/routes/servers/server_delete.rs:28-66`；`crates/core/database/src/models/servers/model.rs:228-237`；`crates/core/database/src/models/servers/ops/mongodb.rs:76-80` | owner 删除 server（非 owner 则是 leave）；发送 `ServerDelete` 事件早于数据库删除；`delete_server` 先删关联对象再删 server，属于硬删除。 |
| Synapse `6ac8a08d` | `synapse/handlers/room.py:2401-2534` | 只有房间 shutdown（管理员级别，可 block）才能批量踢本地用户；不是房主 disband，过程逐个用户踢出并以 result 记录失败，不是全或无。 |

**对照结论：** OpenIM 的“状态置 dismissed + 保留数据 + 可保留成员”最接近本项目的解散方向；Mattermost 是软删除可恢复，Rocket.Chat/Stoat 是硬删除，Synapse 是管理员 shutdown。Syncwave 的“status=disbanded 为终态、关闭所有 active 成员、保留房间/消息但对业务接口关闭”没有完全相同的开源实现，需要以 G2 语义为准并强化事务/事件。

### 3.9 版本、并发与幂等

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| Synapse `6ac8a08d` | `synapse/handlers/room_member.py:662-695` | 成员变更用 `member_linearizer.queue(room_id)` 按房间串行化；这是少数明确处理同房间并发成员变更的实现。 |
| Synapse `6ac8a08d` | `synapse/handlers/room_member.py:1022-1033` | 相同 sender、membership 和 content 的重复 membership 返回已有 event，不重复写；ban 状态下的转移有专门拒绝。 |
| OpenIM `a101d85` | `pkg/common/storage/controller/group.go:261-271,421-434`；`internal/rpc/group/group.go:1261-1315` | 群资料/成员角色更新在 Mongo 事务内写并维护版本日志；但权限校验在事务外读取，转让前清禁言也是独立事务；版本日志主要服务缓存/同步，不是 CAS。 |
| Mattermost `ce27e4da` | `server/channels/store/sqlstore/channel_store.go:833-908`；`server/channels/app/channel.go:2211-2218` | 频道更新无版本 CAS，但添加已有成员是幂等返回；成员当前行更新以主键定位。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/meteor-methods/rooms/saveRoomSettings.ts:458-524`；`removeRoomOwner.ts:46-57` | 资料保存是读后写；owner 计数是读后写；成员角色增减在 subscription 上独立执行；没有事务/版本封装。 |
| Stoat `a44d87c` | `crates/delta/src/routes/servers/server_edit.rs:167-189`；`crates/delta/src/routes/channels/channel_edit.rs:70-108` | 先计算/验证目标，再更新文档；没有 expected version；事件在数据库更新前后按路由代码发送，未与文档更新组成显式事务。 |

**对照结论：** 成熟实现主要通过“房间级串行化 + 唯一约束 + 重复检测”处理并发，很少提供资料乐观版本。Syncwave 应采用：`rooms` 行 `FOR UPDATE` 作为房间写入口统一锁、`room_members` 活跃唯一索引和 owner 唯一索引作为数据库兜底、`membership_epoch` / `expected_acl_version` / `expected_profile_version` 做客户端并发校验。OpenIM 的 Mongo 事务不能直接当成 PostgreSQL 行锁实现来复制。

### 3.10 群头像/文件引用

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| Rocket.Chat `ba1d9c40` | `packages/core-typings/src/IRoom.ts:49,63-64,407-425`；`packages/models/src/models/Rooms.ts:1097-1118` | 房间文档只保存 `avatarETag`（和 origin）；`setAvatarData` 只更新这两个元数据，不把文件名/size/owner 放进 room。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/rooms/setRoomAvatar.ts:9-52` | 真实字节和上传记录进入 `FileUpload` 的 `Avatars` 存储，按 roomId 查询/删除；房间的 avatarETag 更新是延迟回调（`:45-51`），不是一个原子事务。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/routes/avatar/room.ts:11-48` | 头像读取按 roomId 查询 `Avatars` 文件记录并服务文件；没有自己的头像时回退到父级 discussion 头像，再回退到生成头像。 |
| Synapse `6ac8a08d` | `synapse/api/constants.py:158-162`；`synapse/handlers/stats.py:303-310`；`synapse/storage/databases/main/stats.py:613-614` | `m.room.avatar` 是状态事件，content 中的 `url`（mxc）是引用；stats 只物化 URL 供查询；事件/room 表不嵌入媒体元数据。 |
| Stoat `a44d87c` | `crates/core/database/src/models/servers/model.rs:49-55,73-105`；`crates/core/database/src/models/channels/model.rs:60-62,90-92` | server/group/text channel 的 `icon: Option<File>` 把完整 File 元数据嵌入 server/channel 文档；这是反例，不应照搬到 Syncwave。 |
| Stoat `a44d87c` | `crates/core/database/src/models/files/model.rs:6-27,168-203`；`crates/delta/src/routes/servers/server_edit.rs:117-165` | File 记录有 tag/filename/hash/uploader/used_for 等元数据，`use_server_icon`/`use_channel_icon` 将文件绑定到父对象；移除图标时调用 `mark_attachment_as_deleted`。说明文件生命周期/引用应由文件 owner 管理。 |
| OpenIM `a101d85` | `pkg/common/storage/model/group.go:24-25` | 只保存 `face_url` 字符串，不复制元数据，但没有引用完整性/所有权校验，也无法知道文件何时被删除。 |
| Mattermost `ce27e4da` | `server/public/model/channel.go:49-55,81-128` | 频道没有头像字段；`BannerInfo` 只有 enabled/text/background_color/attribute 信息，不是图像引用。 |

**对照结论：** Rocket.Chat/Synapse 支持“引用而不复制元数据”的方向；Syncwave 应保存 `avatar_file_id`（Files 服务存在后），不保存 URL/文件名/size/mime，也不把 File 对象嵌进 room/outbox/sync。文件字节、上传者、MIME、大小、引用清理都归 Files；Collaboration 只验证当前用户可引用该文件并保存业务引用。

### 3.11 同步/事件实现对照（与本次边界相关）

| 项目 | 文件:行号 | 观察 |
| --- | --- | --- |
| Synapse `6ac8a08d` | `synapse/visibility.py:323-351`；`synapse/storage/schema/main/full_schemas/72/full.sql.postgres:106-112` | 成员/状态变化进入事件流；`current_state_events` 保存当前状态，`/sync` 通过流位置和状态过滤发送；历史可见性在发送给客户端时再次检查。 |
| Mattermost `ce27e4da` | `server/channels/app/channel.go:903-909`；`server/channels/app/channel.go:1888-1897` | 频道更新/成员更新分别发 WebSocket `channel_updated`/`channel_member_updated`；没有本地 Outbox，数据库写完再广播。 |
| OpenIM `a101d85` | `pkg/common/storage/controller/group.go:261-270,421-433`；`internal/rpc/group/notification.go:541` | 群资料更新后写 MongoDB 版本日志并在缓存失效后通知；群主转让后发转换通知；通知/同步与写事务分离。 |
| Rocket.Chat `ba1d9c40` | `apps/meteor/server/lib/rooms/setRoomAvatar.ts:22,50`；`apps/meteor/server/meteor-methods/rooms/saveRoomSettings.ts:518` | 资料/头像变化通过系统消息或房间变更通知传播；有些传播是 setTimeout/`notifyOnRoomChangedById` 异步触发。 |
| Stoat `a44d87c` | `crates/core/database/src/models/servers/model.rs:203-231`；`crates/delta/src/routes/channels/notifications_set.rs:12-30` | 更新后发 `EventV1::ServerUpdate`/`ServerMemberUpdate`；通知偏好单独保存，拥有独立事件。 |

现有 Syncwave 的 `/sync` 与 Realtime 已把“控制事件/房间目录”和“消息事件/路由”分开：`sync.rs:402-427` 每轮按房间 ID 重枚举目录；`outbox.rs:201-209` 和 `realtime/src/router.rs:81-109` 仅支持现有 4 种事件；`router.rs:144-173` 只按 `acl_version` 抓取权威成员快照。扩展必须沿用这个模型，而不是仿照上述项目再建一套通知/同步通道。

## 4. 三项目对照表

### 4.1 数据模型、约束与生命周期

| 维度 | OpenIM | Mattermost | Rocket.Chat | Synapse | Stoat |
| --- | --- | --- | --- | --- | --- |
| 群/组事实 | group 文档持有 name/notification/face_url/status | channels 行持有 name/header/purpose/deleteat | rooms 文档持有 name/announcement/topic/avatarETag/ro/muted | room 状态事件 + current_state_events + 物化 stats | server/group 文档持有 name/description/icon/owner |
| 成员事实 | group_member 文档，唯一 `(group_id,user_id)`，硬删除 | channelmembers PK `(channelid,userid)`，角色字符串/通知 JSON | subscriptions 文档，`roles` 数组，无 epoch | room_memberships（按 eventId）；current_state_events | member 文档复合键；roles 数组，timeout；软删除 |
| 成员历史 | 无 epoch；有 join_time | channelmemberhistory 仅审计 join/leave | subscription 删除后重建 | membership 事件/状态 | server/group 成员记录；部分软删除 |
| 群资料版本 | 无 | 无（UpdateAt 不是 CAS） | 无 | 无（状态事件 DAG） | 无 |
| owner 唯一性 | 无 DB 唯一 owner；权限校验 | 无 owner | 多 owner + 应用层最后 owner 检查 | 无 owner；power level | owner 单字段；退出自动转移/删除 |
| 删除/解散 | status dismissed，可保留成员/消息 | 软删除可恢复；成员行保留 | 硬删除房间/消息/subscription/文件 | 管理员 shutdown 逐用户 | 硬删除 server/channel；group 最后成员删除 |
| FK/索引特征 | Mongo 唯一索引，无跨文档 FK | PK + 索引，migration 不声明 REFERENCES | Mongo 关系在文档/数组，无 FK | 事件/状态存储，无传统 FK | Mongo 复合键/数组，无 FK |

### 4.2 权限、邀请、可见性、禁言、转让、解散

| 维度 | OpenIM | Mattermost | Rocket.Chat | Synapse | Stoat |
| --- | --- | --- | --- | --- | --- |
| 角色 | owner/admin/ordinary（role_level） | scheme 权限角色 channel_user/admin，无 owner | owner/moderator/user 角色；全局 admin 权限 | power levels，无固定三角色 | owner + 任意 rank 角色/权限 override |
| 邀请 | 任意成员；按 need_verification 直接加入或申请 | 权限位 `manage_*_members`；公开可自加 | 权限 `add-user-to-joined-room`；join code | power level 邀请 + join rules；接受后才 join | group 需 friend + InviteOthers；支持邀请码 |
| 好友门禁 | 群邀请无；私聊有 `FriendVerify` | 无 | 无 | 无（可选 restricted space） | group add 有 `is_friends_with`（Friend 或 User） |
| 加入前历史 | 未见按 join 的过滤；max_seq 置 0 | 无，历史审计表不参与访问 | 无，subscription 无 cutoff | history_visibility（joined/invited/shared） | 无 |
| 单用户发送禁言 | mute_end_time | 无，只有角色级 channel moderation | room.muted 用户名数组，无到期 | 无独立字段；用 power levels 调整 | member.timeout，权限层限制 |
| 全员禁言 | group.status=Muted | 角色级 create_post 限制 | room.ro（所有非授权用户只读） | events_default/power levels | 角色/频道权限，无独立全员开关 |
| 通知免打扰 | conversation.recv_msg_opt | notify_props（mark_unread 等） | subscription 通知偏好 | push rules/room account data（客户端配置） | NotificationSetting（channel/server/user） |
| 转让 | old owner 权限；DB 事务两人更新；目标禁言事务外清除 | 无 | 多 owner 独立增删；最后 owner 检查 | 无 owner；power levels 单状态事件 | group owner 字段；server owner 需 MFA |
| 解散 | owner 可解散；status+成员处理 | 权限删除，软删除可恢复 | 权限 erase，硬删除 | 管理员 shutdown；非 owner | owner 删除 server/group；硬删除 |

### 4.3 客户端可观察语义与测试

- **权限/状态来自服务端。** Synapse 在发送给客户端时再过滤历史（`visibility.py:379-510`）；Mattermost 的权限在 api4 handler 校验，但角色权限可由 scheme 修改；Rocket.Chat 在方法层校验；Stoat 在权限计算层校验；OpenIM 在 RPC 层校验并在发送消息时再次检查。Syncwave 的 HTTP、WS 内部发送和同步必须以服务端校验为准，不能沿用任何客户端缓存的角色。
- **推送与恢复分离。** 这些项目多数把实时事件/推送作为加速；Matrix `/sync` 是状态收敛路径。Syncwave 已有 `/sync` 恢复和 Outbox Router；本切片不应再给群资料/角色新增 WS 帧。
- **测试样点。** Synapse `tests/test_visibility.py:673-719` 直接覆盖 joined 历史边界；Zulip `test_subs.py:1330-1369` 覆盖 protected history 附件；Stoat `server_members/model.rs:349-409` 明确了“被踢后重入仍保留 timeout”的边界行为（是反例）；Rocket.Chat `saveRoomSettings.test.ts` 覆盖头像/权限保存；Mattermost channel 测试覆盖加入历史记录；OpenIM 未见对应的加入前可见性测试。Syncwave 需要以真实 PostgreSQL 测试替代这些边界。

## 5. 最小适配方案与替代方案比较

### 5.1 复用现有事实表

| 现有对象 | 复用方式 | 不应复用的部分 |
| --- | --- | --- |
| `rooms` | 继续保存群名、公告、状态、全员禁言、资料版本；群头像以后只放文件 ID。现有 `last_seq`/`last_change_seq` 仍只服务消息；`acl_version` 继续作为权限/路由版本。 | 不把群资料写成消息/系统消息；不放文件元数据；不放通知免打扰字段。 |
| `room_members` | 继续保存角色、`join_seq`、`last_read_seq`、`muted_until`、`membership_epoch`；role CHECK 增加 admin；新增 owner 唯一部分索引。 | 不新建群角色/禁言/成员历史表；不在 `rooms` 冗余成员数。 |
| `room_events` | 保持消息内容日志：`message_id` 非空、`message_version` 等约束说明它只服务消息/撤回。 | 不把它扩展成群资料或成员事件表（需要新表/可空外键，违背最小复用）。 |
| `user_control_events` | 继续只在成员加入/移除时写 `room.added`/`room.removed`；解散对每个 active 成员写 `room.removed`，保证别人同步时能移除会话。 | 不为角色/禁言/资料新增控制事件类型；这些状态通过房间目录的 `acl_version`/`profile_version` 与操作响应收敛；避免扩大每用户控制日志。 |
| `outbox_events` | 复用现有一行一事件、`aggregate_type='room'`、`aggregate_version=acl_version` 的 `room.member.changed`。Router 只依赖 room_id + acl_version 重新取成员快照。 | 不新增第二套同步、不新增 WS 帧。资料/全员禁言没有真实 Realtime 消费者时，不为“好看”写 Outbox。 |
| `user_sync_counters` | 复用，成员加入/移除/解散逐用户推进 control_seq。 | 不给群资料/角色/禁言额外推进控制游标。 |

### 5.2 字段与迁移 `0003_group_management.sql`（建议，不是已实现迁移）

在 `0002_contacts.sql` 之后追加；不修改 `0001`，不添加 FK。建议内容：

```sql
ALTER TABLE rooms
    ADD COLUMN status text NOT NULL DEFAULT 'active',
    ADD COLUMN announcement text NOT NULL DEFAULT '',
    ADD COLUMN profile_version bigint NOT NULL DEFAULT 1,
    ADD COLUMN mute_all boolean NOT NULL DEFAULT false;

ALTER TABLE rooms
    ADD CONSTRAINT rooms_status CHECK (status IN ('active', 'disbanded')),
    ADD CONSTRAINT rooms_announcement_len CHECK (char_length(announcement) <= 500),
    ADD CONSTRAINT rooms_profile_version_positive CHECK (profile_version > 0),
    ADD CONSTRAINT rooms_direct_group_fields CHECK (
        type = 'group'
        OR (status = 'active' AND announcement = ''
            AND profile_version = 1 AND mute_all = false)
    );

ALTER TABLE room_members DROP CONSTRAINT room_members_role;
ALTER TABLE room_members
    ADD CONSTRAINT room_members_role CHECK (role IN ('owner', 'admin', 'member'));

CREATE UNIQUE INDEX room_members_active_owner
    ON room_members (room_id)
    WHERE role = 'owner' AND left_at IS NULL;
```

落地前需要在真实 PG 迁移测试中验证：

- 现有 P1 群均有且仅有一个 active owner；若存在 0 个或重复 owner，迁移必须失败并给出明确 preflight，不得静默补/删成员。partial unique index 只能保证“至多一个”，不能保证“至少一个”。
- 现有 direct 房间满足 `rooms_direct_group_fields`；如果允许 direct 使用这些字段，必须先修订规格，不能先放宽 CHECK。
- 新列由表权限继承，runtime 不需要额外表级 GRANT；owner 索引由 migrator 创建；不自动 DDL。
- 不对 `room_members` 增加无证据的 role/mute 索引；成员查询继续使用 `room_members_active_pair`、`room_members_active_user_idx` 和 `room_members_room_idx`。
- 未来 Wave 3 再独立追加 `ALTER TABLE rooms ADD COLUMN avatar_file_id bigint`（可空、无 FK、无默认 URL）；该列不要放进这次群管理迁移，除非 lead 在 holistic schema 冻结时明确要求预留。

**为什么不能复用/减少：**

| 需求 | 不加字段的替代方案 | 为何不采用 |
| --- | --- | --- |
| 解散终态 | 所有成员关闭即可；或用 `deleted_at` | 所有成员关闭后无法区别“空群/全部离开”和“已解散”；`deleted_at` 与 `status` 都可表示，但 `status` 更明确表达终态和未来状态机；需要数据库 CHECK 防误用。 |
| 群公告 | 发一条消息/置顶消息/写 `room_events` | 公告是可编辑的群资料，不是消息历史；写消息会推进 `room_seq`/`last_change_seq`、影响未读/同步；`room_events` 只接受 message_id；不采用。 |
| 资料版本 | 复用 `acl_version` | 群名/公告编辑不是权限变化；会让每个纯资料 PATCH 触发权限快照/路由版本变化，违背 G2 的版本拆分；不采用。 |
| 资料版本 | 用 `last_activity_at`/`updated_at` 做 expected 时间戳 | 时间戳不能唯一表达逻辑版本，且消息活动会更新 `last_activity_at`；Mattermost/Rocket.Chat 的 UpdateAt 也不是 CAS；不采用。 |
| 资料版本 | 新建 `room_profiles` 表 | `rooms` 已有 `name`，拆出 1:1 表会制造跨表一致性和额外 join；没有查询/所有权收益；不采用。 |
| 角色 | 新建 `room_roles`/权限表，照 Stoat/Rocket.Chat | 范围明确只有 owner/admin/member，三个固定角色不需要自定义权限；角色属于当前成员关系，历史在 epoch 行；不采用。 |
| 禁言 | 给每个成员建 mute 表或复用 room.status | 现有 `muted_until` 已经是带时间语义的成员字段；全员禁言是房间状态，不能与个人时间戳或解散状态混用；不采用。 |
| owner 唯一 | 只在服务层 `SELECT` 检查 | 并发双转让/双移除/双邀请会产生部分状态；Rocket.Chat 的计数-删除竞态是实证；partial unique index 是低成本数据库兜底；采用并补“至少一个”的服务测试。 |
| 群头像 | `face_url` 字符串或嵌入 File JSON | URL 无法授权/防悬挂，嵌入元数据违反无冗余和跨服务边界；只保存 Files 返回的 ID；群头像功能在 Files 可用前不做。 |

### 5.3 版本、权限与状态事务

建议的权限矩阵以 G2 规格为输入，但需在实现前冻结；下表的“建议”与现有代码的差距要写进验收断言：

| 操作 | owner | admin | member | 说明 |
| --- | --- | --- | --- | --- |
| 查看群/发送 | 是（全员禁言/个人禁言下仍受个人禁言校验） | 是（不受全员禁言限制） | 是（受 mute_all/个人禁言限制） | 发送检查必须在房间锁内、幂等原键检查之后 |
| 邀请自己的好友 | 是 | 是 | 是 | 目标当前好友；active 非成员；≤500；好友关系在本服务 |
| 修改群名/公告 | 是 | 是 | 否 | `expected_profile_version`；成功只增 `profile_version` |
| 移除成员 | 是（不能移除 owner/自己） | 仅普通成员 | 否 | 目标 epoch；owner 不能移除 owner；admin 不能移除 admin |
| 单独禁言/解禁 | 是（不能禁言 owner） | 仅普通成员 | 否 | owner 可禁言 admin；admin 不能禁言 admin/owner |
| 任免 admin | 是 | 否 | 否 | 目标是 active 非 owner；目标 epoch |
| 全员禁言 | 是 | 否（OpenIM 允许 admin；G2 选择 owner-only） | 否 | 需确认产品选择；不改变成员集合 |
| 转让群主 | 是 | 否 | 否 | 目标 active；旧 owner→member；清目标禁言；unique owner |
| 退出 | 否（先转让/解散） | 是 | 是 | 退出的 owner 不能直接离开 |
| 解散 | 是 | 否 | 否 | 仅 group；终态；关闭所有 active 成员 |

**锁与流程：**

- 所有房间写操作先 `SELECT ... FROM rooms WHERE id = $1 FOR UPDATE`。`lock_room` 返回 `kind, status, last_seq, last_change_seq, acl_version, profile_version, mute_all`；更新 `RoomLockRow` 结构及所有调用处。房间锁是房间内唯一的串行化入口，避免成员操作互相穿插；成员行更新不必再取额外行锁，但更新后仍按 PK/epoch 条件检查 `rows_affected`。
- **资料 PATCH：** 锁房间 → active 成员/角色校验 → `expected_profile_version == current` → 仅当值变化时更新 name/announcement 并 `profile_version = profile_version + 1`；不写 `room_events`、不改 `last_seq/last_change_seq/last_activity_at`、不写控制事件。值相同则幂等返回当前版本，不制造版本噪声。响应携带新 summary/detail，客户端合并。
- **角色/禁言：** 锁房间 → 校验 caller 角色和目标 active 成员 → `expected_epoch` 匹配 → 更新对应成员行（角色或 `muted_until`）→ `acl_version + 1` → 写一条（或按现有契约的一条目标成员）`room.member.changed`；不写 `user_control_events`。角色变更不产生新 epoch，也不改变 join_seq。
- **全员禁言：** 锁房间 → 仅 owner → 更新 `rooms.mute_all` 并 `acl_version + 1`；G2 规定不为其新增 WS 帧/Outbox；发送路径用房间锁内读取的 `mute_all` 强制拒绝普通成员的新消息键。旧 `client_msg_id` 的原 ACK 仍先于禁言检查（保持消息幂等不变量）。
- **邀请/加入：** 锁房间 → 校验 active 房间/caller active/角色/当前好友 → 目标 active 且不存在 → 上限 → 分配 epoch = max+1 → 插入成员（`role='member'`、`join_seq=room.last_seq`、`last_read_seq=join_seq`）→ `acl_version+1` → `room.added` 控制事件 + `room.member.changed`。目标已是 active 成员返回稳定冲突/幂等结果，不能重复 epoch。
- **建房：** 创建者与全部初始成员必须先满足当前好友关系和用户存在性校验（在写事务前完成外部身份/资料查询）；同一个本地事务插入 `rooms`、owner/初始 member（epoch=1、join_seq=0）、`room.added` 控制事件和 `room.created`/成员 Outbox；初始成员不要求确认。不要复用当前“允许任意用户 ID 直接建群”的路径，也不能在事务内调用 Identity/HTTP。
- **移除/退出：** 锁房间 → 校验目标/自身/角色/epoch → 关闭当前 epoch（`left_at=now()`，不删除）→ `acl_version+1` → `room.removed` + `room.member.changed`。移除/退出不清除其他历史成员行；重入获得新 epoch。
- **转让：** 锁房间 → 仅 owner → 目标 active 且非 owner → `expected_acl_version` 校验 → 先 `UPDATE old owner SET role='member'` → 再 `UPDATE target SET role='owner', muted_until=NULL` → `acl_version+1` → 写事件。这个顺序满足 partial unique index 的非延迟唯一检查；两行及版本、事件同一事务。若目标已在事务中被移除则失败且不改变任何角色。
- **解散：** 锁房间 → 仅 group 且 owner → active 状态 → 按 user_id 顺序读取所有 active 成员 → 一次性置房间 `status='disbanded'`、`acl_version+1` → 更新所有 active 成员 `left_at=now()` → 为每个成员写 `room.removed` 控制事件/推进 `user_sync_counters` → 至少写一条 Router 可识别的成员变更 Outbox → 提交。不能半关闭后提交；房间/消息/成员历史保留，后续查询需 `status='active'` + active member 双重 fail-closed。
- **好友校验的并发语义：** 群邀请/建房需要读 `friendships`（本服务表），但不取好友对锁。好友解除事务只做关系对锁、不取房间锁；因此邀请与解除并发时，按房间锁内的查询时点线性化是允许的（若解除先提交则邀请拒绝，若邀请查询先发生则邀请成功）。必须写并发测试证明无“半条关系”且不互相死锁；若规格要求“提交时仍为好友”，则需在群路径同时获取关系对锁（锁顺序 rooms → 好友对），这会引入额外锁顺序，需另行评审。不要在两个路径分别改锁顺序。
- **禁止全局管理员绕过：** G2 没有全局管理员房间权限契约；不要在服务层加入类似 OpenIM `authverify.IsAdmin` 的隐式放行。若未来需要平台治理，由独立变更明确权限、审计和用户可见性。

### 5.4 事件、同步与 Realtime 边界

**建议冻结的边界：**

1. `user_control_events` 继续只含 `room.added`/`room.removed`；不在该表加入角色/禁言/转让事件。现有迁移 CHECK 和 sync token 语义不需要扩展。
2. `rooms.acl_version` 在 member add/remove、role change、mute/unmute、owner transfer、mute_all、disband 时递增；`profile_version` 只在群名/公告/头像变化时递增。`last_seq`/`last_change_seq` 只在消息写入/撤回等消息日志变化时使用。
3. 房间目录 `SyncRoomsPage` 复用现有每轮完整枚举，不新增页段、不新增 WS 帧；`RoomSummary` 增加 `status`、`mute_all`、`profile_version`，`RoomDetail` 增加 `announcement`；成员列表/控制事件已经包含 role/muted_until/join_seq/epoch。客户端以版本守卫刷新。
4. `room.member.changed` Outbox 继续使用现有主题和 schema。Router 当前 `MembershipMember` 只反序列化 `user_id`/`join_seq`（`realtime/src/internal.rs:186-190`），所以 role=`admin` 不会破坏 Router；不要假设 Router 会读取 role/mute。成员/角色/禁言/转让/解散至少在事务内写一条该事件，使 Router 按新 `acl_version` 重新抓权威快照。**建议每次房间事务写一条 room 级事件（payload 保留 room_id/acl_version 及必要的受影响用户），解散不写 N 条。** 若坚持 G2 的逐成员写法，必须接受最多 500 条 outbox 插入和相应延迟，并报告写放大预算；Router 不需要这些重复事件。群资料/公告/全员禁言没有需要逐成员 Realtime 刷新，因此按 G2 不写 Outbox；下一次目录同步或操作响应收敛。Router 对当前 `message.created` 中的 `room_acl_version` 会触发成员快照校验，因此 mute_all 不新增事件也不会放行越权发送。
5. 客户端不把资料变化伪装成系统消息/消息时间线；群解散后使用现有 `room.removed` 控制事件移除会话；资料/角色/禁言变化由下一轮 `/sync` 目录、房间详情刷新或操作响应进入 TanStack Query。若要求“其他设备立即看到公告/角色变化”，这属于后续真实推送消费者需求，必须通过现有同步/Outbox 设计评审，不得在本切片临时加 WS 帧。
6. Disband 与 Router 的竞态：解散必须写至少一条 `room.member.changed`，否则 Router 可在缓存 TTL 内继续把排队中的旧消息投给已移除成员；快照中还要由 Collaboration 返回空/无 active 成员（现有 `membership_snapshot` 查询只看 active 行，需要验证解散关闭全部行）。`membership_snapshot` 建议同时读取 `rooms.status` 并在非 active 时返回空成员（或明确错误，由 Router 处理），作为 fail-closed 加固。
7. 关闭/重连/游标：现有 v2 token 身份/设备/会话绑定和 reset 语义不变；群资料/角色/状态不新增 token 字段。联系人页段若按 G2 升级 token 版本，属于 contacts 变更；group 本切片不要单独升级 token。旧客户端在同发布窗口升级，未知 role='admin' 由服务端 fail-closed 处理。

### 5.5 查询影响、索引与 EXPLAIN/P99 建议

**受影响/新增运行时 SQL：**

| 查询 | 位置/变化 | 预期访问路径 |
| --- | --- | --- |
| 房间行锁 | `service.rs:430-441` `lock_room`；新增 status/mute_all/profile_version 读取 | `rooms_pkey` 单行 Index Scan；`FOR UPDATE` 锁一行 |
| 活跃成员校验 | `service.rs:443-457` `active_member` | `room_members_active_pair` 唯一部分索引单行 |
| 房间目录摘要 | `service.rs:16-51`、`sync.rs:402-427`；新增 3 个 room 字段并可能加 `r.status='active'` | 先按成员索引定位用户房间（`room_members_active_user_idx`）再按 `rooms_pkey`；最后消息 lateral 使用 `messages(room_id, room_seq)` 唯一索引；新增字段不改变计划 |
| 房间详情 | `service.rs:570-594`；新增字段和公告；成员计数 | 摘要查询 + `room_members_active_pair` 计数；最多 500 行 |
| 成员列表 | `service.rs:922-963` | `room_members_active_pair(room_id,user_id)` 顺序扫描/范围扫描，符合 keyset |
| 成员增加/移除/禁言/角色 | 现有 `service.rs:965-1210` 扩展权限 | 同一房间锁 + 成员唯一索引；不新增 join |
| 群转让 | 新 SQL；两行成员更新 | 房间锁 + 成员唯一索引；owner 唯一索引维护；无全表 |
| 解散 | 新 SQL：列活跃成员、批量关成员、批量控制事件 | `room_members_active_pair` 按 room_id 范围；成员数 ≤500；逐用户控制事件/计数器写入是主要成本 |
| 资料修改 | 新 SQL：房间行更新 | `rooms_pkey`；唯一索引 owner 不受影响 |
| 好友校验 | 复用 contacts 迁移的规范化 friendship 主键 | 不在本迁移加索引；contacts 设计已有双向查询/索引 |

**索引建议：**

- 唯一新增索引是 `room_members_active_owner`；它同时满足“至多一个 active owner”和按房间找 owner 的查询。不要为了 status、profile_version、mute_all 建索引：目录从成员关系进入，详情按主键。
- 不删除现有索引；`room_members_active_pair` 是 active 成员正确性和列表/计数的核心，`room_members_active_user_idx` 服务 `/sync` 目录的按用户过滤。
- 迁移时部分唯一索引会扫描/排他锁 `room_members`；必须在维护/迁移窗口执行，不能由 runtime 执行。用 preflight 查询检查重复/缺失 owner。
- `rooms.announcement` 最长 500 字符，可能增加行宽；不进入目录摘要，避免每个房间列表响应和缓存复制大文本。不建公告全文索引（非本切片搜索）。
- 控制事件/outbox 索引沿用现有；解散若产生 N 条控制事件，`user_sync_counters` 主键 upsert 是对 500 个随机用户行的写入，需压测锁等待和连接池。

**EXPLAIN 与性能验收建议（必须在真实 PG 上跑）：**

- 先准备代表性数据（按执行计划下限：5 万用户、2 万房间、30 万成员关系、100 万消息；群上限 500 成员）。对上述每条查询运行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，检查 `rooms_pkey`、`room_members_active_pair`、`room_members_active_user_idx`、`messages` 唯一索引，禁止无界 OFFSET/全表扫描/大排序。
- 重点测量：500 成员群解散（含逐成员控制事件、计数器、outbox）的 P50/P95/P99、锁等待、WAL/事务时长；1/5/10 并发档做群资料 PATCH、邀请、角色变更、禁言、移除、转让、解散、发送竞争；以及 300k 成员下目录/成员列表 ≤50ms、普通群写操作 ≤100ms 的目标。若解散超过预算，先考虑把 Router 的逐成员 outbox 改为 room-level（不减少必要的用户可见控制事件），不要降门槛。
- 群资料/公告改动必须验证 `last_activity_at`、`last_seq`、`last_change_seq` 不被推进；目录排序不受影响。`room_seq > join_seq` 的旧历史查询计划不能回退。

### 5.6 群头像与 Files 服务（Wave 3）

当 Files 服务真实可用时：

- 迁移只追加 `rooms.avatar_file_id bigint NULL`（无 FK、无默认外键、无文件元数据）。不保存 URL/文件名/MIME/size；不把 `File` JSON 嵌入 `rooms`/Outbox/`/sync`。文件 ID 是业务引用，Files 拥有上传者、对象 key、MIME、大小、清理和访问策略。
- 上传流程：客户端经 Files 上传并就绪 → 群资料 PATCH（或 `PUT /v1/rooms/{id}/avatar`）传 `avatar_file_id` + `expected_profile_version` → Collaboration 在事务外调用 Files 校验文件存在、当前用户有权使用/文件类型尺寸（失败返回稳定 503/403，不写入）→ 锁房间、校验 owner/admin、版本 → 写 `avatar_file_id` 并 `profile_version+1`，不改变 `acl_version`/`last_seq`/`last_activity_at`。事务内不做网络调用。
- 读取：房间详情/目录只返回 `avatar_file_id`（或独立的文件引用字段）；客户端通过 Files 获取受控 URL/元数据。非成员能否读取群头像由 Files 与 Collaboration 的权限契约明确决定；**不得因为“只是头像”而默认公开**。
- 替换/删除：不覆盖/删除可能仍被其他业务引用的文件；旧文件引用置空后，由 Files 的引用/延迟清理责任处理（真实 Files 设计需有引用/孤立记录或对账，不在本 brief 自造两套表）。若 Files 不可用，删除可延迟但不能让旧头像成为悬空必失败状态；读不到时前端显示默认头像，不伪造 URL。
- 不复制文件元数据、不在 Outbox 发文件记录；只在资料同步中传播文件 ID/版本。文件字节不进入业务数据库。群头像范围与 G2 Non-Goals 的冲突需先解决，解决前不实现该 API；若决定 Wave 3 实施，必须由真实 MinIO/Files 授权测试覆盖成员/非成员/被移除者访问与清理。

### 5.7 迁移、权限与兼容

- 采用追加迁移 `0003_group_management.sql`（编号以 G2 的 contacts 迁移为前置）；SQLx migrator 显式执行，runtime 不执行 DDL；不修改已发布 `0001`；不添加新外键。现有 P1 外键去留由独立的 no-FK schema 规范迁移处理，本文件不把一个新功能混进该迁移。
- 现有数据：`status='active'`、`announcement=''`、`profile_version=1`、`mute_all=false` 默认；旧 `owner/member` 原样。owner 唯一索引创建前检查现有群 owner 数量；若 P1 数据不满足“恰好一个 active owner”，本次迁移阻塞，不能静默修复。
- 运行期权限：新列自动落入现有表权限；新部分唯一索引无单独 GRANT；仍使用 `syncwave_collaboration_runtime` 最小 DML 权限。迁移角色与运行角色分离。
- 兼容与回滚：新服务/迁移先上，再切客户端/Realtime；旧 API/旧客户端可能看到新增字段但忽略；admin 角色/群资料版本只有新代码理解。不能声称只回滚二进制即可恢复：旧服务不执行 admin 权限/owner 唯一/版本校验，必须整体恢复已验证版本，保留新数据并记录限制；禁止破坏性 downgrade。解散是业务终态，不能用“回滚代码”把数据恢复成 active。
- 现有测试影响：`room_members_role` 约束、add/remove/mute 只 owner 的测试、`ROOM_SUMMARY_SELECT`/RoomSummary JSON、Outbox 数量/成员事件测试、schema_contract 的列和约束断言都要按新规则更新；不能通过削弱既有安全断言求绿。

### 5.8 客户端/UI 的最少契约

- 群资料显示/修改按 `profile_version` 守卫；收到 409/版本冲突时保留旧显示并重新读取真实资料，不自动覆盖；公告不伪造消息。群成员/角色/禁言按 `acl_version` + `membership_epoch` 守卫，旧响应不能覆盖新状态。
- 普通成员不能显示/触发管理员操作；owner/admin 的确认、禁用和错误展示以服务端为准；禁言状态下显示真实原因，不把本人禁言/全员禁言混成免打扰。owner 不能退出，必须给转让/解散入口或明确阻止。
- 移除/退出/解散后，通过现有 `room.removed` 控制事件和 `/sync` 移除会话；不要仅因本地角色旧预测就移除或伪造成功。群头像在 Files 未接入前不展示假头像。
- UI 的详细交互由 UI 调研 brief 负责；本节只冻结服务端视图/版本/错误必须支撑的语义。

## 6. 未决问题、风险与不建议照搬

### 6.1 未决问题

1. **好友邀请的产品规则：** 是否坚持“邀请人必须是目标当前好友”？仅 Stoat 有部分先例（且允许 Friend/User），其余不限制。若坚持，必须接受“好友解除与邀请并发按查询时点线性化”的定义，或另行评审加好友对锁；同时决定旧群中已有非好友成员是否允许继续邀请其自己的好友（G2 说不追溯，应写进验收）。
2. **群头像范围冲突：** 用户计划含群头像，G2 设计把群资料图片明确列为 Non-Goals。何时纳入（Wave 3 Files）、是否在 Wave 1 预留 nullable `avatar_file_id`、群头像的成员访问控制由 Files 还是 Collaboration 检查，都需要 lead 冻结；未解决前不得用裸 URL 或假头像占位。
3. **解散 Outbox 扇出：** G2 文案要求按成员写 `room.member.changed`；Router 实际只需一条 room-level 事件。选择 N 条（最多 500，保留未来逐用户消费者）还是一条（减少写放大、Router 仍 fail-closed）需冻结并更新事件契约/测试；`user_control_events` 仍需逐用户 `room.removed`。
4. **“成员/角色变化写控制事件”的规格歧义：** G2 group spec 提到角色/状态变化产生“控制事件”，但现有 `user_control_events` CHECK 只有 room.added/removed，且客户端目录以房间摘要收敛。建议明确角色/禁言不写控制事件；若确实需要逐用户控制通知，需新增类型/同步 token 语义和缓存，不能只放宽 CHECK。
5. **owner 唯一性与全局管理员：** partial unique index 只能保证至多一个；至少一个靠事务和测试。是否允许平台管理员绕过群角色（OpenIM/Rocket.Chat/Stoat/Synapse 都有某种绕过）？G2 没有此契约，本调研建议不做；若要治理能力，应另立规格并审计。
6. **管理员边界的产品选择：** OpenIM 允许 admin 调用全员禁言；G2 只允许 owner。管理员能否修改群名/公告（G2 能）、能否移除/禁言其他 admin（G2 不能）、admin 被单独禁言时仍受个人禁言还是拥有发送豁免（G2 仅全员禁言豁免），均需在权限矩阵测试中写死。
7. **资料/角色/禁言的跨设备可见时延：** 本切片不加 WS 帧，客户端依赖下一轮 `/sync`/操作响应。UI 打开群信息或收到版本变化时如何刷新、多久内必须收敛、离线/慢客户端如何提示，需要与 UI/同步验收一起冻结；“即时通知”留给真实 Notifications 消费者，不要临时造帧。
8. **头像文件生命周期：** 文件引用计数、旧头像替换后的清理、Files 故障时删除群/头像的行为、非成员读取群头像是否允许公开、历史消息中头像 URL 是否保留，均由 Files 服务设计决定；本切片只确定“存 ID、不存元数据”。
9. **消息/系统提示与最后活动时间：** 群资料/角色/禁言/开关全员禁言不写系统消息、不改 `last_activity_at`、不推进消息序号；若产品要求“谁修改了群资料”的时间线，应另立系统消息能力，不能塞进本表/Outbox。
10. **旧客户端与旧数据：** admin 角色/新字段对旧客户端的显示与验证、P1 旧群（可能包含非好友成员）的目录/邀请表现、迁移失败时 owner 数据修复策略、回滚需要整体恢复的授权边界，需在实施前明确。

### 6.2 不建议照搬的具体实现

- **OpenIM：** 不要把角色/禁言清空放在转让 DB 事务外；不要保留“旧 owner 继承新 owner 原角色”的行为（G2 选择旧 owner→member）；不要用群 status 同时表示全员禁言和解散；不要用硬删除成员记录替代 epoch 历史。
- **Rocket.Chat：** 不要用多 owner + 应用层最后一次 owner 计数；不要在可见数据库事务之外拆分删除文件/消息/订阅/房间；不要用永久 `muted` 用户名字符串代替有到期时间的禁言；不要在房间文档存可变资料而无版本；头像的延迟 setTimeout 更新也不能作为一致性模型。
- **Mattermost：** 不要把通知免打扰（notify_props 的 mark unread）当作发送禁言；不要引入无 owner 的纯权限 scheme 作为固定三角色的替代；软删除可恢复不满足本切片“解散为终态”；频道没有头像，不要为它硬造证据。
- **Stoat：** 不要把完整 File 元数据嵌入 server/channel 文档；不要照搬 owner 退出时自动转让/删除 group；不要让 timeout 在成员被踢后重入时继续生效；不要用 `is_friends_with` 的宽泛 Friend/User 关系直接实现“仅好友可邀请”的严格规则。
- **Synapse/Matrix：** 不要把 power levels 的任意层级模型直接搬进固定 owner/admin/member 范围；不要用管理员房间 shutdown 代替 owner 解散；不要把按事件时成员状态回查历史的方式替换现有 join_seq（会引入复杂状态/历史扫描且无法复用现有表）；不要把 history_visibility 状态事件做成每个群的新表。
- **Zulip：** 不要照搬“为每个用户/消息写 UserMessage”的 protected history 实现；当前房间消息模型和 join_seq 已经以更低成本达到相同目的。

### 6.3 真实测试建议

所有测试必须使用真实 PostgreSQL（以及涉及同步/实时时的 Redis/NATS/JetStream、涉及头像时的真实 MinIO/Files 和真实 Electron）；不能用内存替身证明事务/唯一约束/广播。至少：

1. **迁移/约束负向测试：** 空库→0001→0003、已迁移库重复运行无副作用、runtime 权限、旧数据默认值；重复 active owner 插入失败；无 owner 群由 preflight 拒绝；direct 房间禁止 announcement/mute_all/profile_version/disband 字段；role CHECK 拒绝未知角色；不新增 FK；schema_contract 更新。
2. **owner 转让并发：** 同 `expected_acl_version` 两个转让只成功一个；与目标退出/移除并发不产生 0 owner；与解散并发不产生 active owner；旧 owner→member、目标被解除禁言、唯一 owner 约束与 acl_version/Outbox 原子；失败无部分更新。
3. **权限矩阵：** owner/admin/member 三类账号逐一覆盖邀请、改资料、移除、禁言/解禁、任免、全员禁言、转让、退出、解散；admin 不能移除/禁言 admin 或 owner；owner 不能被禁言；owner 不能退出；非成员/已移除/旧 epoch 全部拒绝；HTTP 与内部 WS 发送共享同一权限函数；不得有全局管理员隐式绕过。
4. **邀请/好友并发：** 好友邀请成功；非好友拒绝；已成员冲突/幂等；500 上限；重复并发邀请只产生一条 active 成员；邀请与解除好友并发按冻结语义得到可解释结果，无半条关系/死锁；建房初始成员好友门禁。
5. **加入前/重入可见性：** 新成员 `join_seq=last_seq`、看不到旧消息；重入获得新 epoch、看不到前周期隐藏/旧未读；被移除者立即不能读/发；Router 不向旧 epoch 投递；目录/成员读取也 fail-closed。
6. **禁言/幂等：** 个人 mute_until 到期自动失效（按数据库时间）；被禁言者已成功的 `client_msg_id` 重试仍返回原 ACK；新键被拒且不分配 room_seq、不写消息/事件/Outbox、不推进已读；全员禁言只拒普通成员的新键，owner/admin 可发；个人禁言与全员禁言叠加、admin 被个人禁言时的行为按冻结矩阵；旧 ACK 不绕过身份撤销。
7. **解散：** 原子状态置位、关闭全部 active 成员、逐用户 control 事件、Router 可识别事件、历史数据保留但 API 拒绝；与发送/邀请/角色/资料/转让/退出并发；500 成员解散延迟/锁等待/写放大；失败回滚不半解散；解散后不能恢复/重新加入。
8. **资料/版本：** 两名 admin 并发 PATCH 资料只成功一个；no-op 不增版本；旧版本拒绝；不推进 last_seq/last_change_seq/last_activity_at；不写系统消息/room_events；公告 readonly/长度/owner-admin-member 权限；跨设备 `/sync` 轮次收敛；旧响应不覆盖新版本。
9. **同步/事件：** 角色/禁言/全员禁言/解散通过下一轮房间目录/成员详情收敛；控制事件仅 add/remove；Outbox `room.member.changed` 的 acl_version 与 Router 快照一致；JetStream/Worker 重放/故障注入下 Router 不向被移除者投递；旧客户端/协议 token reset 边界（若 contacts 升级 token 则按对应变更测）；不新增 WS 帧。
10. **查询性能：** 在代表性数据和 1/5/10 并发下对目录、详情、成员列表、邀请、角色/禁言、转让、解散、资料 PATCH 做真实 HTTP/内部接口测量（P50/P95/P99、成功率、锁等待、SQL 次数）；每条 SQL 的 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`、无全表扫描/无界 OFFSET/排序；共享 bench 脚本/原始样本纳入证据。
11. **头像（Files 进入后）：** 上传→校验→PATCH 版本→同步；非成员/已移除用户被拒；Files 故障不造成 room 写入/悬空引用；替换/删除/群解散不删除仍被引用的文件、不复制文件元数据；真实 MinIO 字节读取与授权；客户端真实显示/回退。
12. **Electron/UI：** 群资料、公告、成员角色、禁言、转让、退出/解散状态、版本冲突、403/409 错误映射、重连/离线、只读/禁言原因、真实确认流程；不出现假成员、假角色、假头像或假成功。使用现有 shadcn/TanStack Query/Zustand 安全边界，不另起缓存。

## 7. 关键结论一览

1. **表结构：** 无新表；`rooms` + 4 个字段（加 Wave 3 的 nullable `avatar_file_id`），`room_members` role 扩展 + active owner partial unique index；复用 `user_control_events`/`outbox_events`。
2. **权限：** 固定 owner/admin/member，服务端统一校验；admin 不能管理 owner/其他 admin；owner 不能退出、不能被移除/禁言；任何 active 成员可邀请自己的好友是产品策略而非普遍成熟实现；不设未定义的全局管理员绕过。
3. **并发：** `rooms FOR UPDATE` + 成员 epoch + `acl_version`/`profile_version` + DB 唯一约束；转让先降后升，解散与所有写操作同一房间锁。
4. **可见性：** 保留并复用现有 `join_seq`；成员加入/重入必须取新的加入边界；不要改成仅靠历史审计表或按房间全历史可见。
5. **禁言：** 个人发送禁言用 `muted_until`，全员发送禁言用 `mute_all`；通知免打扰单独属于会话状态/Wave 2；OpenIM/Rocket.Chat/Stoat 等对“禁言”的定义各不相同，不能混用。
6. **头像：** 只存 Files 文件 ID；Rocket.Chat/Synapse 是正面参照，Stoat 嵌入 File 是反例；Files 未就绪前不实现群头像。
7. **同步/实时：** `/sync` 是恢复路径，Outbox 的 `room.member.changed` 只服务 Router 快照；不新增第二套同步或 WS 帧；解散至少一条 room-level 失效事件；资料/角色等无新增 Outbox 设计需要 lead 冻结。
