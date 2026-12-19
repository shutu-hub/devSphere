# 联系人关系、好友申请、备注、拉黑与好友门禁调研

日期：2026-12-16；角色：Phase 0 联系人调研 Agent；状态：**只读代码调研与适配建议，不是最终设计或验收结论。**

本文件回答 [微信式基础 IM 执行计划](../../wechat-im-parity-plan.md) 第 4.2 节中联系人域的问题，并作为 `openspec/changes/g2-contacts-groups/design.md` 的输入而非最终 schema。调研期间未修改业务代码、OpenSpec、tasks、AGENTS、README、Cargo 或配置；未启动/停止/删除容器、卷或数据库；未提交、推送或切换分支。下文所有 `syncwave-rust/...` 定位均为本次工作树现状，不是已经实现的功能。

## 0. 结论摘要与采用/拒绝

### 0.1 主要结论

- **好友申请必须单独建表，不能用单表状态机同时承担申请和好友关系。** OpenIM 和 WildfireChat 都把好友申请与好友关系分成两张事实表，申请有独立状态、附言和时间；Stoat 把 `Outgoing/Incoming/Friend/Blocked...` 嵌在用户文档里，Openfire 把申请编码在 `ofRoster.sub/ask/recv` 的 roster 状态机里。后两者能工作，但都要求读取方理解“用户/名册记录同时也是关系”；对本项目还需要单条申请 ID、拒绝/取消终态幂等、反向申请和独立同步页段，分离表更直接，也避免在 Identity 用户或房间表上叠加联系事实。
- **好友关系采用规范化无序对 `(user_low, user_high)`，但当前所有对照项目都主要使用有向行或嵌入文档。** OpenIM、WildfireChat 的一个好友是 `owner -> friend` 行（好友需要成对写两行），Openfire 是每个用户名册行，Stoat 是双方用户文档中的关系数组。本项目的规范对是本地归一化选择，和现有 `room_pairs(user_low,user_high)` 的约束风格一致；好处是关系对称性只有一条事实，代价是联系人分页要合并两个方向的索引，必须以真实 EXPLAIN 证明。
- **反向待处理申请有 3 个项目可对照，但“收到反向申请即自动接受”只有 Stoat 的明确代码。** OpenIM 允许同方向/反方向请求分别存在，并在接受一侧时把反向 pending 也标记为 accepted；Openfire 的 `ask/recv` 可以在同一名册行同时表达双向 pending；Stoat 的 `add_friend` 在本地关系为 `Incoming` 时直接转为双方 `Friend`。G2 设计选择自动接受，属于产品简化，不能称为三家共同默认。
- **并发正确性不能依赖应用层“先查后写”。** OpenIM 的接受流程有事务和唯一索引，但好友申请/好友表没有用户对锁，接受与反向申请、拒绝的并发窗口仍存在；Stoat 的 `apply_relationship` 是两次顺序文档写入，没有事务；Openfire 的 `ofRoster` 只有 `rosterID` 主键，没有 `(username,jid)` 唯一约束，更新依赖缓存中的 read-modify-write。本调研建议沿用项目现有 `pg_advisory_xact_lock` 直接用户对锁，再用部分唯一/唯一索引兜底。
- **备注在 3 个项目里有明确的“单人私有、对方不可见”直接实现：** OpenIM `Friend.Remark`、Openfire `ofRoster.nick`、WildfireChat `t_friend._alias`。三者都把备注放在自己的关系/名册侧，不写进对方资料；本项目应使用独立的 `contact_remarks(owner_id, friend_id, remark, updated_at)`，不修改 Identity `users`，也不把备注放进对称的 `friendships` 行。
- **黑名单/拉黑有至少 6 个项目可对照：** 独立黑名单表（OpenIM）；替换关系状态（Stoat）；隐私/账户数据（Openfire privacy list、Element-Synapse `m.ignored_user_list`）或房间订阅 flag（Rocket.Chat）；好友关系行上的 flag（WildfireChat `t_friend._blacked`）。它们都不是“把黑名单写进对方 Identity”。本项目需要独立 `user_blocks(owner_id, blocked_id, created_at)`；**但“拉黑是否同时删除好友、是否双向禁止单聊、是否影响群邀请”在对照中并不一致，必须作为产品规则冻结，不能假装是行业共识。**
- **群邀请按好友限制只有 Stoat 有直接代码先例。** OpenIM 的 `InviteUserToGroup` 只校验群存在、管理员/群成员身份和验证模式，不查好友；Mattermost/Rocket.Chat 没有好友模型，因此不存在好友检查；Stoat 的 `group_create` 与 `group_add_member` 都检查 `is_friends_with`。因此 G2 的“邀请人必须是目标当前好友”是三项目门禁下的**证据缺口**。
- **直接房间/新消息的好友门禁同样是证据缺口：** Stoat 的 DM 权限只在 `Friend` 时给 `SendMessage`，`open_dm` 也先要求 `SendMessage`；OpenIM 有可配置 `friendVerify`，但默认 `false`；已检查的其他仓库（Mattermost、Rocket.Chat、Openfire、Tinode）没有默认的“必须好友才能发私聊/开私聊”实现。按 Phase 0 规则，不能在这个门禁行为上宣称已有 3 份代码证据；若保留，应明确记为产品策略/需补充第三实现或 lead 风险接受。
- **联系人不应依赖新的 Outbox/Inbox 或实时 WS 帧。** 当前 `/v1/sync` 已经使用不透明 HMAC token 和读快照分页；联系人/申请/黑名单可作为新的完整枚举页段加入同一 token（需要 v3）。没有真实消费者证明需要联系人事件日志、未读计数器或 Redis 缓存，本调研建议不建这些结构。代价是好友申请/跨设备变化只能在下一次同步/重连后可见，这一点必须在 UI 和验收中如实表达。
- **`friend_requests` 每次申请尝试都应有新的雪花 ID，不复用已终态申请行。** OpenIM/WildfireChat 用 `(from,to)` 或 `(uid,friend_uid)` 唯一键复用请求记录，会覆盖/重置旧 handle 状态；如果本项目把 `request_id` 暴露给客户端并承诺旧操作幂等，就不能让旧 ID 指向新一次申请。终态行保留供幂等重放和审计，新的申请尝试插入新行；未处理唯一由 `(LEAST(requester,target), GREATEST(...)) WHERE status='pending'` 保证。
- **同步应支持关系删除的“完整集合替换”，而不是只做增量合并。** 本项目无好友关系 changelog；删除好友、清备注、拉黑、解除拉黑、申请终态都需要通过完整枚举收敛。任何不完整页或失败页都不能让客户端把“未出现”当成删除。代价是测试必须覆盖中途变化、失败重试、旧 token 触发重置，以及 HTTP 列表与同步完成之间的竞态。

### 0.2 按 Phase 0 三代码门禁的冻结状态

| 功能点 | 直接代码证据 | 门禁结论 |
| --- | --- | --- |
| 好友申请持久化、接受/拒绝/取消终态 | OpenIM、Stoat、Openfire、WildfireChat | 可进入 Phase 1 设计；分离表是本项目选择 |
| 反向待处理申请有明确处理 | OpenIM、Stoat、Openfire | 可冻结“必须处理”；“反向申请到达即自动接受”只有 Stoat，需标为产品选择 |
| 重复/并发接受、拒绝、取消 | OpenIM、Stoat、Openfire、WildfireChat（均有状态校验，但无用户对锁的完整事务实现） | 可对照；本项目的用户对锁/部分唯一是加固，需要自己的并发验收 |
| 解除好友 | OpenIM、Stoat、Openfire、WildfireChat | 可对照；对称删除是本项目选择（OpenIM 是单向删除） |
| 私有备注存储与对对方不可见 | OpenIM、Openfire、WildfireChat | 可进入 Phase 1；长度上限是产品约束 |
| 黑名单存储、解除、访问控制 | OpenIM、Stoat、Openfire、WildfireChat、Rocket.Chat、Element-Synapse | 可进入 Phase 1；具体联动策略见下 |
| 拉黑同时解除好友 | Stoat 明确覆盖；WildfireChat 把 black 状态放在好友/关系行，需复核完整服务行为 | **不足 3 份明确代码；只能作为产品建议** |
| 新建单聊要求好友 | Stoat（`open_dm` + `SendMessage` 权限）；OpenIM 默认不启用 | **不足 3 份代码，不能按现有证据冻结** |
| 单聊新消息要求好友 | Stoat；OpenIM 仅可选 `friendVerify=true`（默认 false） | **不足 3 份代码；若采用需记录产品策略或补证** |
| 群邀请只允许好友 | Stoat（`group_create`、`group_add_member`） | **不足 3 份代码；当前 G2 D4 不能靠现有证据冻结** |
| 拉黑对邀请的约束 | 只在 Stoat 通过“不是好友”间接成立；其余项目不查好友 | **不足 3 份代码** |
| 与 Identity 用户存在/资料/删除的边界 | OpenIM、Stoat、Openfire、Element-Synapse | 可进入 Phase 1；当前项目无用户删除 API，后续清理留作边界 |
| 联系人同步/版本 | OpenIM、Stoat、Openfire、Element-Synapse | 可进入 Phase 1；本项目采用完整枚举页段，不是照抄增量版本日志 |

### 0.3 本调研明确不采用

- 不把好友/拉黑/备注写进 Identity `users` 或其扩展 JSON（Stoat 的嵌入关系数组说明，这会要求 Identity 删除时跨服务清理其他人的关系，并破坏单写者边界）。
- 不用既有 `rooms`/`room_members`/`room_pairs` 代替好友关系：`room_pairs` 是直接房间的一对一唯一映射，解除好友后房间和历史必须保留，二者生命周期不同。
- 不把好友申请或联系人变化塞进 `messages`/`room_events`/`user_control_events`/`outbox_events`：这些表的事件类型和序号语义属于房间/消息；写进去会制造假系统消息和无消费者事件。
- 不建立联系人 Outbox/Inbox、联系人版本日志或每设备投影；本阶段没有已证明的持久消费者，完整枚举已经能恢复。
- 不在单聊热路径上依赖 Redis 好友缓存；Redis 不是事实源，好友关系最终必须读取 Collaboration PostgreSQL。
- 不照搬 OpenIM 的“单向好友行 + 直接删除”、Stoat 的“双文档顺序写关系”、Openfire 的“无数据库唯一约束的名册状态”、Rocket.Chat 的“仅房间级拉黑”作为本项目联系人主模型。

## 1. 范围、项目与版本

### 1.1 调研范围

本 brief 覆盖：

1. 好友申请的独立表 vs 单表状态机；申请附言、终态、重复提交、反向待处理申请。
2. 并发接受/拒绝/取消的线性化；解除好友的对称性、备注清理和历史保留。
3. 私有备注、黑名单/拉黑、解除拉黑的存储与对方可见性。
4. 好友关系对直接房间创建、单聊新消息、群创建/邀请的影响，以及权限边界。
5. 与 Identity 用户存在性、公开资料、用户删除的边界。
6. 联系人/申请/黑名单在现有 `/v1/sync`、未读和版本模型中的边界。
7. 候选表/字段的复用、最小新增、无外键/雪花 ID/无冗余约束下的可行方案与风险；查询、索引和 EXPLAIN 关注点；测试建议。

不覆盖：群资料/角色/禁言/转让/解散（见 `02-groups.md`）、会话置顶/免打扰/撤回、文件、表情包、搜索、通知推送、公开群/二维码、反滥用限流。当前 G2 的 Non-Goals 明确排除了“黑名单、举报、反滥用限流”；但用户执行计划 2.1 把“拉黑与解除”列入好友域，这是**范围冲突**，lead 必须在 Phase 1 决定扩展现有 G2 还是新开 change（见第 5 节）。

### 1.2 项目、commit 与代码证据边界

| 简称 | 仓库/本地目录 | 分支 | HEAD/版本 | 本文用途 |
| --- | --- | --- | --- | --- |
| OpenIM | `research/repos/open-im-server` | main | `a101d85ec16cc21bec60005169725adc1ae5649a` | 好友申请/好友/黑名单、同步、好友门禁 |
| Stoat | `research/repos/stoatchat` | main | `a44d87cb1a37a8ddcda1469e4c5cd953fff9e566` | 嵌入关系状态机、拉黑、DM/群邀请门禁 |
| Openfire | `research/repos/Openfire` | main | `8afc8f2566159b0a3afc148675fc7609c5b7a6a7` | 名册订阅状态机、备注、隐私列表拉黑、用户删除清理 |
| Tinode | `research/repos/chat` | master | `fd8801cdea3f2984008b0cdf38a253060515ce04` | 无好友模型的负例；subscription private/模式 |
| Mattermost | `research/repos/mattermost` | master | `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` | 直接频道/成员权限对照，无好友模型 |
| Rocket.Chat | `research/repos/Rocket.Chat` | develop | `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9` | 房间级拉黑、发送权限对照 |
| Element-Synapse | `research/repos/element-synapse` | develop | `6ac8a08d0d47d9a09cbcdbda2b1f9d78bf4b9619` | ignore list 账户数据、同步过滤、停用清理 |
| WildfireChat | 外部：`https://github.com/wildfirechat/im-server`，本轮未本地克隆 | main | [`cec87c911b8dbd98a22fa6dcf07a894de09458d8`](https://github.com/wildfirechat/im-server/commit/cec87c911b8dbd98a22fa6dcf07a894de09458d8) | 好友申请/好友/备注/拉黑表结构，MySQL 迁移 |

说明：

- 本地 `research/repos/synapse` 是 2023 年旧快照（`be65a8ec0195955c15fdb179c9158b187638e39a`），本文涉及 Element-Synapse 的结论使用较新的 `research/repos/element-synapse`；不把旧快照和当前版本行为混在一起引用。
- WildfireChat 通过 GitHub API 读取迁移/模型文件，通过其 Gitee 镜像 `raw.giteeusercontent.com/wfchat/im-server/raw/wildfirechat/...` 读取 handler 并核对行号。路径和字段与 GitHub `cec87c9` 的迁移内容一致（例如 `V6__add_friend_alias.sql`、`V21__add_friend_blocked.sql`）；该外部资料只是第四份对照，不依赖它来补本地三项目门禁。
- 每个项目都检查了真实迁移/模型/服务处理/API 路径/权限或测试；没有把 README、博客或 issue 当成实现证据。负例（如 Stoat 没有备注）按“检索未找到”记录，不伪造字段名。
- 下方表格中同一项目内的短路径（如 `model.rs`、`controller/friend.go`）是上文完整路径的省略写法；同一单元格内多个行号用分号分隔，均指该行完整路径的同一文件。

## 2. 分功能代码证据

### 2.1 好友申请、好友关系和黑名单的数据模型

| 项目@commit | 路径:行号 | 观察 |
| --- | --- | --- |
| OpenIM@a101d85 | `pkg/common/storage/model/friend_request.go:21-30`；`friend.go:23-33`；`black.go:21-27`；`pkg/common/storage/database/mgo/friend_request.go:33-53`；`mgo/friend.go:38-55`；`mgo/black.go:29-42` | 申请、好友、黑名单是三个独立 collection。申请文档有 `from_user_id`、`to_user_id`、`handle_result`、`req_msg`、`handle_time`，唯一索引为 `(from_user_id,to_user_id)`；好友文档是 `(owner_user_id,friend_user_id)` 方向行，带 `remark`、`is_pinned`，唯一索引为这两列；黑名单同样是方向行且有 `(owner_user_id,block_user_id)` 唯一索引。关系和申请都不存对方资料。 |
| OpenIM@a101d85 | `pkg/common/storage/controller/friend.go:128-149` | `AddFriendRequest` 先按 `(from,to)` 找已有申请：存在则把 `handle_result` 重置为未处理、清空 handle 信息并覆盖请求文案/时间；不存在才插入。即请求记录被同一方向复用，没有独立请求 ID 语义。 |
| Stoat@a44d87 | `crates/core/database/src/models/users/model.rs:130-136`；`:423-441`；`:649-704`；`crates/core/models/src/v0/users.rs:46-51`、`:83-84` | 没有好友申请 collection/表。`User.relations` 是嵌入文档的 `Vec<Relationship>`，状态为 `None/User/Friend/Outgoing/Incoming/Blocked/BlockedOther`；`User` 的 API 视图还有一个相对当前会话用户的 `relationship` 字段。关系通过 `set_relationship` 改写数组；双方关系通过 `apply_relationship` 顺序写目标用户再写自己，没有数据库事务。 |
| Openfire@8afc8f | `distribution/src/database/openfire_postgresql.sql:63-75`；`xmppserver/src/main/java/org/jivesoftware/openfire/roster/RosterItem.java:58-199`；`:222-223` | `ofRoster` 是每用户名册行：`username`、`jid`、`sub`、`ask`、`recv`、`nick`、`stanza`，只有 `rosterID` 主键和 `username`/`jid` 普通索引，没有 `(username,jid)` 唯一约束。好友申请不是独立表，而是 XMPP 订阅协商状态 `sub/ask/recv`。昵称 `nick` 存在名册行上。 |
| Openfire@8afc8f | `xmppserver/src/main/java/org/jivesoftware/openfire/roster/DefaultRosterItemProvider.java:57-78`；`:86-112`；`:121-150`；`:163-183` | 实际 SQL 是 `INSERT/UPDATE/DELETE ofRoster`；`createItem` 对 SQL 异常直接包装为 `UserAlreadyExistsException`，DDL 中没有对应的唯一索引兜底；更新按 `rosterID` 改 `sub/ask/recv/nick/stanza`。 |
| WildfireChat@cec87c9 | `broker/migrate/mysql/V2__create_table.sql:108-119`；`:125-133`；`V6__add_friend_alias.sql:1`；`V21__add_friend_blocked.sql:1-2`；`V23__add_friend_request_index.sql:1`；`broker/src/main/java/com/xiaoleilu/loServer/model/FriendData.java:14-20` | `t_friend_request` 和 `t_friend` 分离；申请按 `(_uid,_friend_uid)` 唯一，有 `_reason`、`_status`、`_from_read_status`、`_to_read_status`；好友按 `(_uid,_friend_uid)` 唯一，`_state` 注释为 0 normal/1 deleted/2 blacked，后加 `_alias` 和 `_blacked`，`FriendData` 有 alias/blacked/state 字段。 |

**小结。** 独立申请表有 OpenIM、WildfireChat 两份直接实现，且两者都带方向唯一索引；Stoat/Openfire 的单状态机可行但绑定在用户文档或名册行。本项目的 `request_id`、申请附言、同步页段和并发终态要求下，独立 `friend_requests` 更合适。注意：OpenIM/WildfireChat 复用请求行，会失去“旧请求 ID 不影响新请求”的语义，本项目不应照搬。

### 2.2 反向待处理申请、重复提交和并发接受/拒绝/取消

| 项目@commit | 路径:行号 | 观察 |
| --- | --- | --- |
| OpenIM@a101d85 | `internal/rpc/relation/friend.go:137-165`；`pkg/common/storage/controller/friend.go:152-207`；`:211-237`；`:240-308`；`internal/rpc/relation/friend.go:203-235` | `ApplyToAddFriend` 只查双方是否已经互为好友（缓存 `CheckIn`），不会自动接受反向请求；允许 A→B 与 B→A 两条 pending 同时存在。`AgreeFriendRequest` 在事务中：查原请求、判 `HandleResult != 0`、更新为 accepted，再把反向 pending 申请也更新为 accepted，最后查双方关系并补齐两条好友行。`RefuseFriendRequest` 没有事务包裹，读后检查再 `Update`，与接受并发时存在拒绝覆盖已接受结果的窗口；好友行有方向唯一索引可以拦住重复插入，但请求状态自身没有条件更新/锁。 |
| Stoat@a44d87 | `crates/core/database/src/models/users/model.rs:707-767`；`:679-704`；`:770-785`；`:736-753` | `add_friend` 对当前状态分派：`Friend` 返回 `AlreadyFriends`，`Outgoing` 返回 `AlreadySentRequest`，`Blocked/BlockedOther` 返回阻塞错误，`Incoming` 则直接调用 `apply_relationship(Friend,Friend)` 接受；同方向重复申请会报错而非幂等返回。`None` 时检查 outgoing 请求数量上限再创建 `Outgoing/Incoming` 双状态。`remove_friend` 覆盖 `Friend/Outgoing/Incoming` 并把双方置 `None`，因此“拒绝对向申请/取消申请/解除好友”都走同一删除路径。`apply_relationship` 的两个文档写是顺序的，没有事务/锁。 |
| Openfire@8afc8f | `xmppserver/src/main/java/org/jivesoftware/openfire/handler/PresenceSubscribeHandler.java:300-364`；`:376-514`；`RosterItem.java:222-223` | 订阅状态转移表把“收到 subscribe/发送 subscribe/收到 subscribed...”映射成 `sub/ask/recv` 的变化；同一名册行可同时有 `ask=SUBSCRIBE`（已发出）和 `recv=RECV_SUBSCRIBE`（已收到），即双向待处理。状态变化后调用 `roster.updateRosterItem` 持久化；没有数据库级 `(username,jid)` 唯一或条件更新，冲突靠 JVM 内名册缓存/同步方法；多节点/并发下的线性化没有数据库兜底。 |
| Openfire@8afc8f | `xmppserver/src/main/java/org/jivesoftware/openfire/handler/IQRosterHandler.java:323-355`；`Roster.java:426-474` | `removeItem` 先删除发送方名册项，再对本机接收方：如果接收方只有 `RECV_SUBSCRIBE` 则删除该项，否则把 `ask/recv/sub` 清为 none。删除/拒绝的对方状态清理在业务代码内实现。 |
| WildfireChat@cec87c9 | `broker/migrate/mysql/V2__create_table.sql:118`；`broker/src/main/java/io/moquette/imhandler/AddFriendHandler.java:24-40`；`DeleteFriendHandler.java:23-30`；`broker/src/main/java/com/xiaoleilu/loServer/model/FriendData.java:14-20` | 申请唯一键是方向 `(uid,friend_uid)`，同一 pair 的反向申请是另一行；handler 调 `saveAddFriendRequest`、`deleteFriend` 后分别向双方发通知，但实际存储/并发语义在 `IMessagesStore` 实现中（本轮未取得该实现源码），不能据此断言它的并发线性化能力。 |

**本案对照结论。**

1. 反向申请处理有三种已知实现：OpenIM“两条都保留，接受一侧时两条都接受”、Stoat“收到反向申请时直接变成好友”、Openfire“同一行同时 ask/recv 按转移表处理”。因此“必须处理反向”有 3 项目证据；**自动接受**只有 Stoat 直接代码。
2. 重复申请：OpenIM 复用并重置同方向请求，Stoat 返回 `AlreadySentRequest` 错误，Openfire 不把申请当独立实体。没有项目同时做到“暴露请求 ID、拒绝/取消后可重新申请、同终态幂等、旧 ID 不误伤新请求”——这些是本项目需要自己测试的组合。
3. 并发：三个数据库实现都没有“用户对锁”；在 PostgreSQL 上仅靠唯一索引只能保证重复好友行不落库，不能保证条件更新、terminal 状态和请求/好友一致性。本调研采用 advisory xact lock 是**加固**，不是照抄。

### 2.3 解除好友的语义与清理

| 项目@commit | 路径:行号 | 观察 |
| --- | --- | --- |
| OpenIM@a101d85 | `internal/rpc/relation/friend.go:239-257`；`pkg/common/storage/controller/friend.go:311-317`；`mgo/friend.go:88-98`；`:123-125` | `DeleteFriend` 只删 `owner` 自己方向的好友文档及缓存；对方方向仍存在（单向解除），对方向仍可调用好友接口。备注和 `is_pinned` 在方向好友文档上，所以只随该方向删除；不删除房间/消息/黑名单。 |
| Stoat@a44d87 | `model.rs:770-785`；`:679-704`；`v0/users.rs:46-51` | `remove_friend` 把 `Friend/Outgoing/Incoming` 都经 `apply_relationship(None,None)` 写成双方 `None`；没有备注可清理。关系嵌在用户文档中，解除必须写双方。 |
| Openfire@8afc8f | `Roster.java:426-474`；`IQRosterHandler.java:323-355`；`RosterManager.java:226-271`；`RosterItem.java:222-223` | 删除发送方名册项会发送 unsubscribe/unsubscribed presence；本机接收方名册项按接收状态删除或降级；`nick` 随名册项删除。`RosterManager.deleteRoster` 在用户账户删除时还会清理所有引用该 JID 的其他用户名册项。 |
| WildfireChat@cec87c9 | `broker/src/main/java/io/moquette/imhandler/DeleteFriendHandler.java:23-30`；`V2__create_table.sql:125-133`；`V21__add_friend_blocked.sql:1-2` | handler 以请求中的对方 ID 调 `deleteFriend` 并向双方发 `NotifyFriendTopic`，请求行为按 ID 定位；`t_friend` 上 `_alias`、`_state`、`_blacked` 都在方向关系行上。未能取得存储实现，不能断言它是单边还是双边删除；说明无论哪种，备注/拉黑都跟随关系行。 |
| Rocket.Chat@ba1d9c | `apps/meteor/server/lib/rooms/roomTypes/direct.ts:40-49`；`apps/meteor/server/lib/users/blockUser.ts:8-33`；`packages/core-typings/src/ISubscription.ts:59-60` | 本项目域的对照：没有好友模型；拉黑只作用在 direct（非 group chat）房间的订阅上，`blocked`/`blocker` 两个 flag 分置双方订阅，不删除房间成员关系。 |
| Element-Synapse@6ac8a0 | `synapse/api/constants.py:353-354`；`synapse/storage/databases/main/account_data.py:790-840`；`synapse/storage/schema/main/delta/59/01ignored_user.py:74-88` | `m.direct` 和 `m.ignored_user_list` 都是账户数据；忽略列表反规范化到 `ignored_users(ignorer_user_id, ignored_user_id)` 唯一表；`m.direct` 只是每用户对 DM 房间的账户映射，不检查好友，也不改变房间成员。 |

**小结。** 对称解除好友只有 Stoat/Openfire 的直接证据；OpenIM 是单向删除，属于明显的反面/不同产品语义。本项目 G2 要求对称删除双方关系与备注、保留房间和群成员关系，这一点由 G2 产品规则决定；实现必须在一个事务内完成，不能照搬 OpenIM 的单向删除。

### 2.4 私有备注的存储、可见性与删除

| 项目@commit | 路径:行号 | 观察 |
| --- | --- | --- |
| OpenIM@a101d85 | `model/friend.go:23-33`；`mgo/friend.go:101-125`；`controller/friend.go:320-325`；`internal/rpc/relation/friend.go:260-282`；`:284-293`；`:437-460` | 备注是好友方向文档的 `remark`；`SetFriendRemark` 先检查 owner 权限，再由 `FindFriendsWithError` 确认存在当前好友关系，然后 `UpdateRemark`。`GetFriendInfo` 以 `authverify.CheckAccess(req.OwnerUserID)` 限定只能读自己名册的备注；`GetSpecifiedFriendsInfo` 也把 `Friend.Remark` 仅返回给 owner 的请求。删好友时方向文档删除，备注随之消失。 |
| Openfire@8afc8f | `openfire_postgresql.sql:63-73`；`RosterItem.java:222-223`、`:396-410`；`Roster.java:360-416`；`Roster.java:426-474` | `nick` 是 `ofRoster` 每用户名册行的字段，按 `(username,jid)` 所对应的名册拥有者隔离；名册更新/删除都是该用户自己的 roster。没有跨用户共享昵称表。 |
| WildfireChat@cec87c9 | `broker/migrate/mysql/V6__add_friend_alias.sql:1`；`broker/src/main/java/com/xiaoleilu/loServer/model/FriendData.java:14-20`；`V2__create_table.sql:125-133` | `_alias varchar(64)` 是方向 `t_friend` 行的列，和 `_uid/_friend_uid` 绑定；没有独立 remark 表，备注随方向关系行。 |
| Stoat@a44d87 | 全仓检索无 `remark` 字段/实现；`v0/users.rs:46-51` 只有 `relations`，用户资料字段是全局 display name 类字段 | **缺失**：Stoat 不实现联系人私有备注，不能拿来凑第三条备注证据。 |
| Tinode@fd8801 | `server/db/mysql/schema.sql:129-145`；`server/store/types/types.go:893-915` | `subscriptions` 有 `private JSON`，每个用户-主题订阅一条（唯一 `(topic,userid)`），是通用的单方附加 JSON，不是名为备注的联系人字段，也没有好友语义；可作为“私有附加数据放在 subscription 上”的负面对照，不能宣称 Tinode 有联系人备注。 |
| Mattermost@ce27e4 | `server/public/model/channel_member.go` 的 `ChannelMember` 字段只有 Roles/NotifyProps/Scheme*；`server/channels/db/migrations/postgres/000050_create_channelmembers.up.sql:1-13` | 频道成员 DDL/模型没有 per-contact nickname/remark 字段；用户的 `Nickname` 是全局用户属性，不是每联系人私有备注。 |

**结论。** 备注的 3 个项目直接实现是 OpenIM、Openfire、WildfireChat：都放在“拥有者自己的关系/名册侧”，都可随关系删除。备注长度上限（G2 候选 60）在这些实现中没有共同数字（WildfireChat 64、Openfire 255、OpenIM 未在模型限制）；本项目 60 应与现有 `users.display_name` 上限一致，属于产品约束，不是照抄。

### 2.5 黑名单/拉黑、解除与对方可见性

| 项目@commit | 路径:行号 | 观察 |
| --- | --- | --- |
| OpenIM@a101d85 | `model/black.go:21-27`；`mgo/black.go:29-42`；`internal/rpc/relation/black.go:31-60`、`:62-75`、`:77-100`；`internal/api/friend.go:68-80`；`internal/rpc/msg/verify.go:74-80`；`pkg/rpccache/friend.go:77-84` | 黑名单是独立方向表，唯一 `(owner,block)`；`AddBlack` 不删好友；黑名单 API 对 owner/列表用户 ID 做访问校验（`GetPaginationBlacks` 校验 `UserID`，`GetSpecifiedBlacks` 等校验 `OwnerUserID`）；单聊发送时 `IsBlack(send_id,recv_id)` 检查的是“发送者是否在接收者黑名单”（`InUser2Blacks`），命中返回 `ErrBlockedByPeer`。`GetSpecifiedFriendsInfo` 对 owner 返回 `BlackInfo`，没有把 black 状态暴露给被拉黑者的公开 API（在这一段代码里）。 |
| Stoat@a44d87 | `model.rs:788-817`、`:820-845`；`permissions/src/impl.rs:18-39`；`:94-107` | `block_user` 把 `None/Friend/Incoming/Outgoing` 覆盖为 `Blocked/BlockedOther`，若对方也已 block 则双方合并为 `Blocked`；`unblock_user` 仅恢复为 `BlockedOther` 或 `None`。被 block 的双方 UI 关系（`User.relationship`）可见 `Blocked/BlockedOther`；权限计算对 Blocked/BlockedOther 只给 `Access`，对 Friend 给全部权限，因此 direct channel 对双方变成只读/不能发送。 |
| Openfire@8afc8f | `IQBlockingHandler.java:45-50`、`:188-197`、`:238-262`、`:325-405`；`ofPrivacyList` DDL `openfire_postgresql.sql:155-163`；`PrivacyList.java:143-193`；`IQRouter.java:373`；`OfflineMessageStrategy.java:95` | XEP-0191 blocklist 存为该用户默认 privacy list 的 XML 条目（`ofPrivacyList.list`，主键 `(username,name)`）；被拉黑JID `shouldBlockPacket` 在路由/离线消息/发送会话等处拦截入站 packet，blocked 方会收到 `service-unavailable` 错误；名册行不因此删除。privacy list 是单用户名下数据，没有向对方查询的 API。 |
| WildfireChat@cec87c9 | `V2__create_table.sql:130`；`V21__add_friend_blocked.sql:1-2`；`BlackListRequestHandler.java:21-29`；`FriendData.java:14-20` | `t_friend._state` 历史上 0 normal/1 deleted/2 blacked；`V21` 新增 `_blacked` 并把旧 black 状态迁移过去。`BlackListRequestHandler` 调 `blackUserRequest(fromUser, target, status)` 并向 `NotifyFriendTopic` 发通知；没有独立黑名单表。由于 `_blacked` 挂在方向好友行上，拉黑/解除与好友行生命周期绑定，且历史数据可能依赖该行存在。 |
| Rocket.Chat@ba1d9c | `apps/meteor/server/lib/users/blockUser.ts:8-33`；`apps/meteor/server/lib/users/unblockUser.ts:6-21`；`packages/models/src/models/Subscriptions.ts:1563-1600`；`apps/meteor/server/lib/authorization/canSendMessage.ts:9-13`、`:31-42`；`apps/meteor/server/lib/rooms/roomTypes/direct.ts:40-49`；`apps/meteor/server/lib/rooms/roomTypes/private.ts:44` | 拉黑不是用户级事实，而是 direct 房间内每条订阅的 `blocked`/`blocker` 布尔值：blocker 自己的订阅置 `blocker:true`，对方订阅置 `blocked:true`；发送校验读取自己的订阅，任一 flag 成立就 `room_is_blocked`。只允许 direct（非 group chat）类型执行 block；不删房间、不删历史；被拉黑方可通过自己的订阅读到 blocked flag。 |
| Element-Synapse@6ac8a0 | `synapse/api/constants.py:354`；`synapse/storage/databases/main/account_data.py:790-840`、`:952-987`；`account_data.py:541-565`；`handlers/sync.py:3174`；`schema/.../01ignored_user.py:74-88` | `m.ignored_user_list` 是用户 account data，反规范化到 `ignored_users(ignorer_user_id, ignored_user_id)`（唯一 + ignored_user_id 索引）；写入时只允许忽略别人，追加/删除差量；用于过滤同步/关系视图等，不是硬性拒绝发送的权限门禁。停用账户时只删除“该用户作为 ignorer”的行，不删除别人忽略他的行，注释明确原因是不能干扰其他用户的数据。 |

**小结。**

- 拉黑存储有独立表、隐私/账户 JSON、订阅 flag、关系行 flag 多种实现；本项目应采用 `user_blocks` 独立方向表，避免与好友行生命周期混淆。
- 对方可见性有两种做法：OpenIM/Openfire/Element-Synapse 的列表基本是 owner 私有；Stoat/Rocket.Chat 把对方状态提供给被拉黑方（`BlockedOther`/`blocked` flag）。本项目建议只有 owner 能读自己的黑名单；对方只能观察关系变化和写入失败，不在公开资料/联系人响应中返回“谁拉黑了你”。如果产品希望显式提示被拉黑，需单独设计错误码并接受隐私代价。
- 拉黑与好友的联动在对照中不一致，必须在规格中明确（见 4.4 与第 5 节）。

### 2.6 好友关系对直接房间、新消息和群邀请的影响

| 项目@commit | 路径:行号 | 观察 |
| --- | --- | --- |
| OpenIM@a101d85 | `internal/rpc/msg/verify.go:54-91`；`pkg/rpccache/friend.go:77-84`；`config/openim-rpc-msg.yml:22`；`internal/rpc/group/group.go:364-440` | 单聊消息校验先查接收者黑名单，再按 `RpcConfig.FriendVerify` 决定是否要求好友；配置文件默认 `friendVerify: false`。`InviteUserToGroup` 校验群状态/管理员或群成员身份/用户存在性和验证模式，不查邀请人与目标好友关系。因此 OpenIM 是“可配置门禁”，不是默认好友门禁。 |
| Stoat@a44d87 | `crates/core/permissions/src/impl.rs:8-39`、`:94-107`；`crates/delta/src/routes/users/open_dm.rs:20-30`；`message_send.rs:42-43`；`group_create.rs:31-34`；`group_add_member.rs:37-40`；测试 `group_add_member.rs:132` | `Friend` 获得全部用户权限（含 `SendMessage`），非好友通常只有 Access/ViewProfile，Blocked/BlockedOther 只有 Access；DirectMessage 频道权限只有在用户权限包含 `SendMessage` 时才是完整发送权限，否则只读。`open_dm` 在创建/打开 DM 前先 `throw_if_lacking_user_permission(SendMessage)`；`create_group` 对每个初始成员检查 `Friend` 或自身（`User`），`add_member` 检查邀请人 `is_friends_with`。这说明 Stoat 对 DM 和群邀请都实行好友限制；非好友群成员发送仍按群频道权限。 |
| Mattermost@ce27e4 | `server/channels/app/channel.go:421-471`；`:514-544`；`server/channels/store/sqlstore/channel_store.go:706-735`、`:778-830`；`server/channels/db/migrations/postgres/000050_create_channelmembers.up.sql:1-13` | 没有好友模型。`GetOrCreateDirectChannel` 只检查用户存在、必要时 team 限制（`RestrictDirectMessage`），然后创建/返回 direct channel 并加两个成员；direct channel 名称由两个用户 ID 确定，`channels` 的唯一约束在 `(TeamId,Name)` 上用 `ON CONFLICT DO NOTHING` 处理并发创建。成员权限来自 channelmembers，不来自好友。 |
| Rocket.Chat@ba1d9c | `apps/meteor/server/lib/authorization/canSendMessage.ts:9-42`；`apps/meteor/server/lib/rooms/roomTypes/direct.ts:40-49` | 发送校验只有房间权限/只读/禁言和“direct 房间订阅是否被 block”等条件；没有好友关系检查。直接消息关系由 room membership/subscription 决定，拉黑由每房间订阅 flag 表达。 |
| Openfire@8afc8f | `PresenceSubscribeHandler.java:300-364`；`IQRouter.java:373`；`OfflineMessageStrategy.java:95` | Roster 只控制 presence 订阅与昵称/分组；消息路由检查的是 privacy list 等策略，而不是好友关系。XMPP 的 roster subscription 与“可以发消息”不是同一件事。 |
| Tinode@fd8801 | 全仓无 `friend`/`friendRequest`/`remark`/`blacklist` 字段/模型；`subscriptions` 模式与 `private JSON` 见 `server/db/mysql/schema.sql:129-145`、`types/types.go:893-915` | 没有好友/黑名单模型；P2P topic 的权限取决于 topic/subscription mode，而不是好友。 |
| WildfireChat@cec87c9 | `broker/src/main/java/io/moquette/imhandler/AddFriendHandler.java:24-40`；`V2__create_table.sql:108-133`；`V6__add_friend_alias.sql:1` | 服务端有真实好友关系与请求表，但本轮取得的 handler 只证明请求/好友存在与通知，没有取得单聊发送路径中的好友校验；不能把 WildfireChat 当成“好友门禁”的第三条代码证据。 |

**门禁证据结论（必须写进 Phase 1 风险）：**

- 单聊新消息“必须好友”：Stoat + OpenIM（仅 `friendVerify=true`，非默认）= 2 个项目。没有第三个本地/已引用代码实现。
- 新建单聊/打开 DM “必须好友”：Stoat 的 `open_dm`/`SendMessage` = 1 个项目。
- 群邀请“必须邀请人与目标好友”：Stoat = 1 个项目；OpenIM/Mattermost/Rocket.Chat 明确没有此检查。
- 因此，**G2 D3 的始终启用好友门禁和 D4 的“所有群邀请只允许好友”不满足三项目代码门禁，不能在 Phase 0 末以“调研充分”为由冻结。** 可以把它作为 lead 明确的产品策略并记录证据不足；或者补充第三份开源代码实现，再冻结。

### 2.7 与 Identity 用户资料、存在性和删除的边界

| 项目@commit | 路径:行号 | 观察 |
| --- | --- | --- |
| OpenIM@a101d85 | `internal/rpc/relation/friend.go:137-165`；`:437-515`；`internal/rpc/relation/sync.go:17-39`；`pkg/common/storage/controller/friend.go:108-125` | 好友/申请/黑名单表只存用户 ID 字符串，不存资料；写申请、加黑等先通过 `userClient.CheckUser` 向 Identity/User 域确认存在；展示好友时由 `GetSpecifiedFriendsInfo` 调 `userClient.GetUsersInfoMap` 取公开资料。用户资料变化时 `NotificationUserInfoUpdate` 遍历好友并推进每个 owner 的好友版本日志，说明资料不是复制在好友表里，而是跨域读取/缓存版本。 |
| Stoat@a44d87 | `crates/core/database/src/models/users/model.rs:1059-1079`；`:1031-1041`；`v0/users.rs:46-51` | 关系数组直接嵌在用户文档里；删除用户时 `delete()` 先删 bot/server/群成员身份，再 `clear_relationships()` 遍历目标用户数组并从其他用户文档 `pull` 掉关系，再删除消息、标记删除。这个 fan-out 是“联系人放在 Identity 用户文档”必须付出的跨用户写代价，不适用于本项目（Identity 和 Collaboration 独立数据库）。 |
| Openfire@8afc8f | `RosterManager.java:226-271`；`IQRegisterHandler.java:242` | 账户删除/注销时 `deleteRoster` 删除该用户自己的所有名册项，再按 `provider.getUsernames(user.toBareJID())` 找到引用该 JID 的其他用户名册并移除该引用；用户资料和名册事实都按用户名/JID 跨表清理。 |
| Element-Synapse@6ac8a0 | `synapse/storage/databases/main/account_data.py:952-987`；`:541-565`；`schema/.../01ignored_user.py:74-88` | ignore 是账户数据 + 反规范化缓存表；停用/清除账户数据时只删 `ignorer_user_id=该用户` 的行，不删除别人忽略该用户的行，注释指出不能干扰其他用户数据。这展示了“用户 owned 的私有列表”在账户删除时的责任边界。 |
| WildfireChat@cec87c9 | `V2__create_table.sql:83-89`（`t_user` 表，`_uid`、`_name`、`_display_name` 等）；`FriendData.java:14-20` | 用户资料和好友关系同库同服务，好友只存用户 ID；没有跨服务边界，因此其清理模式不能直接套到本项目的 Identity/Collaboration 分库上。 |
| 本项目现状 | `syncwave-rust/services/collaboration/src/identity.rs:18-26`、`:104-135`；`services/identity/src/http.rs:85-90`、`:101`、`:340`、`:630`；`services/identity/migrations/0001_identity_init.sql:3-23` | Collaboration 仅解析内部批量的用户 ID；Identity 的 `/internal/v1/users/batch` 已返回 `UserRow`，但 Collaboration 的 `BatchUser` 只反序列化 `id`。Identity 有 `GET /v1/users/{user_id}`、`GET /v1/users/by-username/{username}`，本轮没有用户删除 API；`users` 表没有 deleted_at。当前所有用户存在性校验都在写事务外调用 Identity。 |

**适配结论。**

- 联系人表不存 `username/display_name/avatar_url`；好友列表、申请和黑名单只返回用户 ID + 私有字段。需要显示资料时，客户端可用现有公开用户接口，或在 Collaboration/同步页做一次内部批量读取（当前 `users/batch` 已能返回完整 `UserRow`，只是客户端 struct 未解析）；不能把资料复制进 Collaboration。
- 目标用户存在性检查必须在写事务外通过现有 Identity 内部接口完成；Identity 不可用返回稳定 503，不写任何关系/申请/拉黑行。被并发删除的极端情况在当前没有用户删除 API 的前提下不存在；未来加入删除时必须由 Identity 提供真实删除事件/命令，由 Collaboration 清理其所有联系人事实。
- 不能把 Stoat 的“关系嵌在用户文档”搬进 Identity：那会把好友数据写权交给 Identity，并要求删除用户时跨服务清理其他人的文档。

### 2.8 同步、未读和版本边界

| 项目@commit | 路径:行号 | 观察 |
| --- | --- | --- |
| OpenIM@a101d85 | `internal/rpc/relation/sync.go:42-64`、`:66-107`；`internal/rpc/relation/friend.go:555-568`；`pkg/common/storage/database/mgo/friend.go:249-251`；`pkg/common/storage/model/version_log.go:22-50` | 好友使用每 owner 的 `VersionLog` 做增量同步：`GetIncrementalFriends` 给出 insert/update/delete 与排序版本；`GetFullFriendUserIDs` 用好友 ID 集合 hash 判断是否需要全量。申请未处理数量有独立接口 `GetSelfUnhandledApplyCount`。黑名单也有增量 API，但 `internal/api/friend.go:108-111` 注释标明暂时未使用；不是每设备投影。 |
| Stoat@a44d87 | `model.rs:679-704`；`v0/users.rs:83-84`；`routes/users/add_friend.rs:25-26` | 关系写成功后向双方发送 `UserRelationship` 事件（每用户一个事件，带用户对象），客户端以此更新双方关系；没有联系人分页同步接口；关系可见性通过 API 的 `relationship` 字段表达。 |
| Openfire@8afc8f | `Roster.java:675`、`:1164`；`IQRosterHandler.java:196`；`RosterManager.java:123`；`RosterItem.java:717` | 支持 XMPP roster versioning：roster 内容的 hash/版本随 roster 查询响应返回，客户端按版本决定是否全量拉取；名册变化由 roster push 广播。说明“完整快照 + 版本 hash”也是成熟做法，不需要为每次好友/备注变化建日志。 |
| Element-Synapse@6ac8a0 | `synapse/handlers/sync.py:3174`；`synapse/storage/databases/main/account_data.py:541-565` | ignore list 直接从账户数据/缓存表在 sync 时读取并用于过滤；没有为“拉黑”建 conversation 未读或消息日志。 |
| 本项目现状 | `syncwave-rust/services/collaboration/src/sync.rs:13-14`、`:41-82`、`:323-452`；`syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql:111-126`、`:137-174`；`src/service.rs:640-723`、`:1249-1368`；`src/http.rs:82-116` | 当前 sync token version=2，包含 `upper/control_seq/control_done/dir_after/dir_done`，使用 `REPEATABLE READ READ ONLY` 读快照；房间目录每轮完整枚举，control 序列只覆盖 room.added/removed；outbox 只允许 room/message。没有联系人、申请、黑名单 API/表/页段。 |

**结论。**

- 联系人变化不应该写 `user_sync_counters`、`user_control_events`、`outbox_events`；它们分别绑定 room control 序列和 room/message 事件类型，强行写会破坏契约。采用 sync 新增完整枚举页段即可。
- 联系人没有已证明的增量消费需求；不做联系人 changelog、不做 Redis 推荐、不做每设备联系人投影。完整枚举的代价和页预算必须在 Phase 1 冻结。
- 好友申请/拉黑不应写房间未读/已读或消息序列；原消息 ACK 重试也不能因为好友校验失败而改变。 
- 目前 `/sync` 没有联系人段，也没有“联系人变化了”的实时提示。要把申请/好友/黑名单进入“实时链路”，只能依赖现有 sync 调用/重连，或单独设计真实消费者和新协议帧；后者不在 G2 范围，不能自行发明。

## 3. 横向对比

### 3.1 结构、约束与状态机

| 维度 | OpenIM | Stoat | Openfire | WildfireChat | Mattermost | Rocket.Chat | Element-Synapse / Tinode |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 好友/联系人事实 | 方向 `Friend` collection，一行表示 owner→friend；好友需成对写两行 | 嵌入每个 `User` 文档的 `relations`；状态枚举；双方关系是两条方向状态 | 每用户 `ofRoster` 行，`sub/ask/recv` + `nick`；不是好友表 | 方向 `t_friend` 行，唯一 `(_uid,_friend_uid)`；`_state/_alias/_blacked` | 无好友模型；direct channel + channelmembers | 无好友模型；subscription/room 成员关系 | Synapse 无好友；`m.ignored_user_list` 是 ignore；Tinode 无好友，只有 topic subscription/private |
| 好友申请 | 独立 `friend_request`，方向唯一，`handle_result`；同方向提交重置 | 无独立表，`Outgoing/Incoming` 状态；无请求附言 | 无独立表，presence subscribe 状态 `ask/recv`；注册时保存 stanza | 独立 `t_friend_request`，方向唯一，`_reason/_status`、双方已读字段 | 无 | 无 | 无 |
| 反向 pending | 可同时存在；接受一侧时把反向 pending 也改 accepted | `add_friend` 遇到 `Incoming` 直接 Friends | 同一行 `ask`+`recv` 可同时存在，转移表处理 | 方向唯一，但反向语义需存储实现；本轮未取到 | N/A | N/A | N/A |
| 重复/并发 | 请求/好友有唯一索引，accept 事务；无用户对锁，refuse 无事务 | 无事务；两次顺序写；并发接受/拒绝可能留下不完整关系 | 无 `(username,jid)` 唯一约束；依赖缓存/进程内同步；无 DB 级并发锁 | 唯一键在数据库；handler 调存储；未取得并发实现 | direct channel 由确定性名称 + `(TeamId,Name)` 唯一 + `ON CONFLICT` 去重 | 订阅更新用 Mongo 条件写；block/unblock 分别更新两条订阅，未观察到成对事务 | ignore 写入在事务内重算差量；`ignored_users` 唯一；无好友并发模型 |
| 解除语义 | 只删 owner 方向，另一方向保留（单向） | `Friend/Outgoing/Incoming` → 双方 `None` | 删发送方项；本机接收方项按状态移除/降级；用户删除时双向清理 roster 引用 | handler 通知双方；`deleteFriend` 实际行为未取得；列随关系行 | 成员离开/移除频道；direct channel 不因“好友”删除（无好友） | 只删/block 房间订阅 flag；不删房间 | ignore 列表仅是账户数据，删除不影响对方 |
| 备注 | `Friend.remark` owner-only | **不支持** | `ofRoster.nick` owner-only | `t_friend._alias` owner-only（行） | 无 per-contact；全局 user nickname | 无 | 无（Tinode `subscription.private` 是通用 JSON） |
| 拉黑 | 独立 `Black` 表，owner-only 列表；单聊拒绝“被拉黑者→拉黑者” | 覆盖关系为 Blocked/BlockedOther，双方不能发送；被拉黑方可见状态 | 默认 privacy list XML blob；拦截入站/离线消息；名册不变 | `None` | 无 | 每 direct 房间订阅 `blocked/blocker`，房间保留；被拉黑方可见 flag | Synapse ignore 列表，主要用于 sync/关系过滤，不是硬发送拒绝；Tinode 无 |
| 直接房间/新会话好友门禁 | 无（单聊会话模型不要求）；消息有可选 `friendVerify` | 有：`open_dm` 要求 `SendMessage`，非好友无发送权 | 无：presence 订阅≠消息许可；privacy 单独拦截 | 未取得消息路径代码；不能作为正例 | 无：任意真实用户可创建 direct channel | 无：只按房间/block 权限 | 无：Matrix DM 由房间成员/账户数据；Tinode P2P 按 mode |
| 群邀请好友门禁 | 无 | 有：`group_create` 所有初始成员、`group_add_member` 目标必须 friend | 无 | 未取得 | 无 | 无 | 无 |
| DB 外键 | MongoDB，天然无 FK；靠唯一索引 | MongoDB 嵌入，无 FK；清理靠应用 fan-out | `ofRosterGroups` 有对 `ofRoster` 的 FK； roster→user 是字符串，无用户 FK；关键唯一缺失 | 迁移 DDL 中 `t_friend/t_friend_request` 无 FK；方向唯一 | `channelmembers` 复合主键；direct channel 唯一依赖 channels 约束 | Mongo 模型；无联系人 FK | Synapse ignore 缓存表无 FK；Tinode subscriptions 有 FK 到用户/主题、唯一 `(topic,userid)` |

### 3.2 同步与接口

- OpenIM：申请列表按 to/from 分页、未处理计数；好友有全量和增量版本日志；黑名单有增量 API 但注释标明暂时未使用；实时通知通过 notification sender，但关系/申请另有拉取接口。申请默认按 create_time 降序，方向唯一。
- Stoat：没有分页申请/好友同步表；关系写入后推送 `UserRelationship` 事件，客户端用事件更新用户对象。请求列表是关系数组中的状态。出向好友申请有配额（`limits().outgoing_friend_requests`）。
- Openfire：XMPP roster 查询/推送 + roster version hash；状态机在服务端，客户端通过 IQ roster/presence 同步。没有 REST 式的“申请附言/接受拒绝”列表，但保留 inbound request stanza。
- WildfireChat：好友请求表有 `_from_read_status/_to_read_status`、`_status`；handler 在保存后向对方发 `NotifyFriendRequestTopic`。同步与客户端状态属于其完整服务加 SDK 体系，本轮没有服务端实现源码可据此深入。
- Mattermost/Rocket.Chat：没有联系人同步；直接频道/订阅属于各自的频道/房间同步。Rocket.Chat 的 block 状态随订阅推送/订阅查询。
- Element-Synapse：ignore list 作为账户数据进入 sync，用户可通过 account_data API 修改；服务端 sync 过滤器处理忽略用户。
- 本项目：适合使用现有 `/sync` 分页页段，而不是学 OpenIM 的每 owner 版本日志或 Stoat 的推送事件。G2 已决定联系人没有实时 WS 帧；本调研建议坚持该决定，并把它记录为可见性限制。

### 3.3 测试与边界

- Stoat 有 group friend gate 的单元测试：`group_add_member.rs:132` 覆盖非好友被拒，`:59` 覆盖好友成功；`group_create.rs:51` 有 create_group 测试。未发现针对好友申请/接受/取消的并发测试。
- OpenIM 本轮在 `*_test.go` 中未找到好友申请/黑名单的并发测试；其接受/拒绝的正确性主要依赖代码审查和唯一索引。
- Openfire 有 roster handler/item 相关单元测试，但本轮没有发现覆盖并发订阅状态转移/用户对竞争的事务测试；数据库唯一约束本身缺失。
- Rocket.Chat 有 block 相关单元测试（如 `processDirectEmail.test.ts` 的 blocked/blocker 分支），但 block 是每房间的本地 flag，不是跨会话用户关系。
- Element-Synapse 有停用账户清理 ignored users 的测试（`tests/handlers/test_deactivate_account.py:203` 起）；不覆盖好友门禁。
- **三项目都没有给出“同一用户对并发 accept/cancel/block”的事务测试范式**；本项目必须自己定义并执行真实 PostgreSQL 并发测试，不能引用这些项目的测试结论。

### 3.4 外键、索引和锁的对照结论

1. 本地各项目的“好友唯一性”主要是方向唯一（OpenIM/WildfireChat）或嵌入（Stoat），Openfire 连 `(username,jid)` 唯一都没有；本项目应至少用数据库唯一/部分唯一兜底，再加事务内用户对锁。 
2. 本轮没有看到任何项目在好友申请/接受路径使用用户对 advisory lock；Stoat 的同步写是两次独立操作，OpenIM 的 refuse 甚至不在事务。真正需要线性化的是本项目自己。
3. Mattermost 的 direct channel 用“确定性名称 + 唯一约束 + 冲突返回已有频道”处理并发创建，这是直接的并发唯一约束先例；本项目的 `room_pairs` 已经有更强的无序对 PK，继续保留，不把它改成好友关系。
4. OpenIM 的唯一索引和 Stoat 的嵌入数组都只能部分保护好友关系；请求/好友/备注/拉黑四类事实之间的双向不变量必须由事务边界定义，不能用 FK 或单表CHECK 假装拥有跨表约束。

## 4. 适配方案

### 4.1 服务边界与复用

**继续由 Collaboration 唯一拥有联系人事实**，理由与 G2 D1 一致：好友关系直接决定 Collaboration 的单聊建房/新消息/群邀请授权，必须与房间、成员、消息处同一数据库事务域。Identity 继续拥有用户/认证；Realtime 继续无业务库；不新增联系人服务。

建议直接复用/仿照的现有代码：

| 复用点 | 现有位置 | 用途 |
| --- | --- | --- |
| 无序用户对规范键 | `syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql:25-32` `room_pairs` | `(user_low,user_high)` 与 `user_low < user_high` 的先例；联系人采用同样规范键，但不复用这张表 |
| 用户对事务锁 | `src/service.rs:640-723`，`pg_advisory_xact_lock(hashtextextended("direct:low:high"))` | 联系人使用独立前缀 `contacts:low:high`，不复用 `direct:` 锁；用户对写操作顺序化 |
| 直接房间成员/网关 | `service.rs:640-723`、`messages` 发送路径 `service.rs:1249-1368` | 单聊建房沿用已有 `rooms/room_pairs/room_members`；好友门禁只加在 Collaboration 业务函数，Realtime 不需要知道好友 |
| 消息幂等与 Outbox | `service.rs:1267-1288`、`:1339-1360`；迁移 `0001:137-174` | 好友门禁必须在原 `client_msg_id` 查重之后；不能改变原 ACK 语义；联系人变化不写 outbox |
| `/sync` 读快照、token、分页 | `src/sync.rs:13-14`、`:41-82`、`:323-452` | 联系人/申请/黑名单作为新页段加入同一 token；保持 `REPEATABLE READ` 快照/有界分页；不建第二同步协议 |
| Identity 存在性/资料 | `services/collaboration/src/identity.rs:18-26`、`:104-135`；`services/identity/src/http.rs:85-90`、`:101`、`:630`；`UserRow` 响应 | 写前存在性检查；资料读取不复制；`BatchUser` 目前只解析 id，可在不新增 Identity 表/路由的前提下扩展其字段 |
| 分页响应形状 | `service.rs:162-172` 的 `items/has_more/next_cursor` | 新 HTTP 联系人列表沿用同一形状和错误格式 |

**不能复用的现有表/载体：**

- `room_pairs`、`rooms`、`room_members`：生命周期不同；解除好友后直接房间、成员和历史必须保留；好友可以没有房间。
- `messages`/`room_events`：好友事件不是消息；写入会污染 `room_seq`、未读、Recalled 语义和客户端历史。
- `user_control_events`/`user_sync_counters`/`outbox_events`：事件类型/控制序列/聚合类型被约束为房间控制/消息；好友/备注/申请没有真实消费者，写进入会制造假事件。
- Identity `users`：Collaboration 没有写权；备注/拉黑不能作为对方资料或全局状态。

### 4.2 建议表结构、约束与索引

以下 DDL 是研究建议，不是最终迁移；字段名/约束需在 Phase 1 冻结，**不新增任何外键**。

```sql
-- 只追加；实际迁移号由 lead 与 schema 规范/群管理迁移协调，不在本文冻结
CREATE TABLE friend_requests (
    id bigint PRIMARY KEY,
    requester_id bigint NOT NULL,
    target_id bigint NOT NULL,
    message text NOT NULL DEFAULT '',
    status text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    resolved_at timestamptz,
    CONSTRAINT friend_requests_status
        CHECK (status IN ('pending', 'accepted', 'rejected', 'cancelled')),
    CONSTRAINT friend_requests_self CHECK (requester_id <> target_id),
    CONSTRAINT friend_requests_message_len CHECK (char_length(message) <= 200),
    CONSTRAINT friend_requests_resolved_shape
        CHECK ((status = 'pending') = (resolved_at IS NULL))
);

-- 无序用户对最多一条 pending；终态不参与约束，允许以后重新申请新行
CREATE UNIQUE INDEX friend_requests_pending_pair
    ON friend_requests (LEAST(requester_id, target_id), GREATEST(requester_id, target_id))
    WHERE status = 'pending';

-- 两个方向的 pending 稳定倒序分页（id 为雪花 ID，新申请尝试新行）
CREATE INDEX friend_requests_pending_incoming
    ON friend_requests (target_id, id DESC) WHERE status = 'pending';
CREATE INDEX friend_requests_pending_outgoing
    ON friend_requests (requester_id, id DESC) WHERE status = 'pending';

CREATE TABLE friendships (
    user_low bigint NOT NULL,
    user_high bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_low, user_high),
    CONSTRAINT friendships_order CHECK (user_low < user_high)
);

-- PK 只覆盖 user_low 前缀；反向联系人页需要反向索引
CREATE INDEX friendships_high_low
    ON friendships (user_high, user_low);

CREATE TABLE contact_remarks (
    owner_id bigint NOT NULL,
    friend_id bigint NOT NULL,
    remark text NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, friend_id),
    CONSTRAINT contact_remarks_self CHECK (owner_id <> friend_id),
    CONSTRAINT contact_remarks_len CHECK (char_length(remark) BETWEEN 1 AND 60)
);

CREATE TABLE user_blocks (
    owner_id bigint NOT NULL,
    blocked_id bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, blocked_id),
    CONSTRAINT user_blocks_self CHECK (owner_id <> blocked_id)
);

-- 仅为迁移期补建历史单聊好友；运行时不会整表扫
INSERT INTO friendships (user_low, user_high, created_at)
SELECT rp.user_low, rp.user_high, rp.created_at
FROM room_pairs rp
JOIN rooms r ON r.id = rp.room_id AND r.type = 'direct'
ON CONFLICT (user_low, user_high) DO NOTHING;
```

说明：

1. `friend_requests.id` 为雪花 ID，是当前申请尝试的稳定引用；`INSERT` 新申请或重新申请都生成新行、新 ID。终态行保留用于同 ID 重复操作幂等和审计；一条已拒绝/取消的旧 ID 永远不会变成新 pending。G2 候选的 `updated_at` 未列入建议：状态只会从 pending 转一次终态，`resolved_at` 足够；若实现仍需用于审计，可保留但要说明谁读它。
2. `friendships.created_at` 表示当前关系的建立时间；重新加好友时先删行再插入。迁移补建用 `room_pairs.created_at` 是占位性历史时间，不是真实好友时间，应在迁移注释/测试中说明。
3. `contact_remarks` 只在关系存在时存在。空备注通过删除行表示，不保存 `remark=''`；设置备注必须和解除好友/拉黑在同一用户对锁下串行化，避免“解除好友已删、备注随后插入”的孤儿。
4. `user_blocks` 是独立方向事实，不建雪花 ID 列（无独立引用生命周期）；`(owner_id, blocked_id)` 主键既支撑黑名单分页也支撑任意方向的两点检查。只有 owner 的列表由 API 返回；不建 `blocked_by` 反查表/索引，除非未来有真实查询（例如用户删除清理）。
5. 无外键、无 trigger、无数据库函数；所有完整性靠事务、CHECK、唯一/部分唯一索引和测得的孤儿检查。`friend_requests` 的 owner/target 存在性由 Identity 外部校验，不能写 FK。
6. 索引数量与查询一一对应：`friendships` 2 个（PK+反向），`friend_requests` PK + 3 个索引，`contact_remarks` PK，`user_blocks` PK。任何额外索引都必须先挂到实际查询并拿到 EXPLAIN。

**与 G2 候选的差异（供 lead 决策）：**

- 保留 G2 的 `id`、申请状态、备注/关系表方向；不再建议给 `friend_requests` 加方向唯一而复用旧行，原因是旧 `request_id` 不应指向新申请。增加 pending 无序唯一和两个方向 pending 索引；这是并发和分页的核心约束。
- 增加 `user_blocks`；G2 原 Non-Goals 不含拉黑，需要修订规格范围或新开 change。
- 增加黑名单同步页段（若拉黑纳入本切片）；G2 原 D6 只定义了 `contacts` 和 `contact_requests`。
- 不增加联系人 `pin`、`is_pinned`、`is_disabled` 或最后联系人时间等未点名字段；联系人置顶不在本轮（会话置顶属于 Wave 2 的 room_members 会话状态）。

**备选方案与否决理由（供 Phase 1 冻结时逐项确认）：**

| 备选 | 代码先例 | 采用/否决理由 |
| --- | --- | --- |
| 单张 `relations` 表用 status 同时承载好友、申请、拉黑 | Stoat（嵌入状态）、Openfire（roster 状态机） | 否决。申请需要独立 `request_id`/附言/终态幂等，备注要按 owner 私有，block 可能在没有好友时存在；强行合并会带来多套生命周期和大量可空字段/CHECK，读取方也要区分“用户文档同时也是关系”。 |
| 用两张方向好友行作为对称关系事实（OpenIM/WildfireChat 风格） | OpenIM、WildfireChat、Openfire 的方向 roster | 否决作为本项目唯一事实。方向行会出现两行半写、查询需要 OR/双倍写、好友门禁必须检查两个方向；本项目的 `room_pairs` 已证明规范用户对可行。备注/拉黑作为私有事实放在独立表即可。 |
| 好友申请复用方向唯一行（OpenIM/WildfireChat） | OpenIM `AddFriendRequest` 重置旧行；WildfireChat `t_friend_request` 方向唯一 | 否决。复用会让旧 `request_id` 在不同申请尝试之间改变含义，旧的接受/拒绝重试可能作用于用户尚未看到的新申请；本项目使用雪花请求 ID，需要每次尝试新行。 |
| 备注作为 `friendships` 内的两列（`remark_low/remark_high`） | 无完全对应；OpenIM/WildfireChat/Chat 都是方向侧备注 | 否决/备选。能省一张表和一次 join，但会把双方私有数据写入共享对称行、更新冲突于同一行、增加列和权限映射复杂度；`contact_remarks` 只存有备注的关系，更符合单写者和最小化。 |
| 拉黑存在好友行或每房间订阅上 | WildfireChat `_blacked`、Rocket.Chat subscription flag、Stoat 覆写关系 | 否决作为唯一存储。WildfireChat/Rocket.Chat 形态无法表达“非好友被拉黑”，且房间级 flag 无法跨所有房间；本项目的 block 是用户级事实，必须有独立表。Stoat 的覆写关系可作为 block 联动解除好友的产品先例。 |
| 不建好友门禁，按房间成员授权（Mattermost/Rocket.Chat） | Mattermost direct channel、Rocket.Chat canSendMessage | 在证据下是成熟做法，但与本项目 G2 D3 的产品目标冲突；若 lead 改选此项，必须修改 G2 规格并去掉“迁移补好友”的前置语义。当前不能同时声称“三项目证明需要门禁”。 |
| 好友关系仅在好友申请/建房时检查一次，不检查每条新消息 | OpenIM `friendVerify=false` 默认、WildfireChat（未取得 send 路径） | 否决**按 G2 D3**：如果目标要求新键发送门禁，必须在发送事务内查当前关系；仅在建房检查不能防止解除后继续发消息。此备选同时受 2.6 证据缺口约束。 |
| 为联系人建立增量变更日志/Outbox/WebSocket 帧 | OpenIM 好友版本日志、Stoat UserRelationship 事件 | 否决当前实现。没有真实持久消费者/通知服务；会引入额外的序号、失败重试、保留和协议版本。G2 已声明没有联系人 WS 帧。若以后要求即时显示，应以新的真实消费者证据重新设计。 |
| 每设备联系人投影或 Redis 好友缓存 | 无三项目先例 | 否决。Redis 不是事实源；per-device 投影增加失效和权限撤销风险；好友门禁读写 PostgreSQL 已足够，后续以实测决定是否需要纯读缓存，且不得作为权限依据。 |

### 4.3 状态机、事务与并发

**所有关系与申请写操作使用同一锁顺序：**

1. 先通过 Identity 完成用户存在性/目标解析（事务外；失败返回稳定 503/404，不写任何表）。
2. 开启 PostgreSQL 本地事务；对规范化用户对加 `pg_advisory_xact_lock(hashtextextended(format!("contacts:{low}:{high}"), 0))`。
3. 在锁定后重新读取当前关系/申请/黑名单状态，再写关系/申请/备注；不持有任何房间行锁，不调用 Identity/HTTP/NATS/Redis。
4. 提交成功后返回；冲突或权限失败回滚。

锁前缀必须与现有的 `direct:{low}:{high}` 不同。联系人写路径不获取房间锁；房间建房/发送/成员路径只读取好友关系，不获取联系人锁。由此不会形成“房间锁→联系人锁→房间锁”的死锁环。为读一致，联系人读取使用读已提交/repeatable read 快照即可，不锁好友行。

**申请状态机（按当前用户对）：**

| 当前状态 | 动作（执行者） | 结果 | 幂等/冲突 |
| --- | --- | --- | --- |
| 无好友、无黑名单、无 pending | A 向 B 发起申请 | 插入新申请行 `pending`，新 ID | 同方向已有 pending 时返回原申请，不更新附言/时间，不再插入 |
| B→A 有 pending | A 向 B 发起申请（反向） | 在事务内把 B→A 置 accepted/set resolved_at，建立 canonical friendship；不插入 A→B pending | 结果响应表达最终已是好友；重复调用返回已是好友 |
| 已有好友 | A 向 B 发起申请 | 返回稳定“已是好友”，不产生 request/关系变化 | 幂等；不自动建房、不改备注 |
| 任意方向存在 block | A 向 B 发起申请 | 拒绝，不产生申请或副作用 | 错误是否暴露 block 状态见 4.4 |
| pending A→B | B 接受 | pending→accepted，resolved_at；同一事务插入 canonical friendship | 重试接受：终态 accepted 幂等返回，不重新建立已解除的好友；重试拒绝/取消冲突 |
| pending A→B | B 拒绝 | pending→rejected，resolved_at | 重试拒绝幂等；以后由 A 再次发起新行 |
| pending A→B | A 取消 | pending→cancelled，resolved_at | 重试取消幂等；B 之后接受为冲突 |
| 非 pending | 任何终态动作（接受/拒绝/取消） | 不改变行；返回稳定冲突或同终态幂等 | 角色错误先判定；无关用户不泄露请求存在 |

补充：

- 接受/拒绝/取消按请求 ID 读取后，必须先确定请求的 requester/target 以计算用户对锁；**读取请求行本身可以在取锁前完成**（ requester/target 不可变），取锁后重新读取 status 并用 `WHERE id=$id AND status='pending'` 条件更新；如果 `rows_affected=0`，按当前状态判定幂等/冲突。这样即使多个节点并发，也只有一个终态能条件更新成功。
- 接受与建立好友关系在同一事务；使用 `INSERT ... ON CONFLICT (user_low,user_high) DO NOTHING` 作为唯一约束兜底，但仍以锁内状态校验为先。
- 唯一部分索引 `friend_requests_pending_pair` 是跨进程/异常路径的最后防线；如果它冲突，返回稳定冲突而不是吞掉。
- 接受不创建直接房间；重新加好友不恢复旧关系备注；好友关系建立后，后续消息仍需经过房间成员/禁言/好友门禁。
- 同一对用户的锁 key 必须在所有入口使用相同规范化函数；测试需覆盖哈希碰撞不会导致错误，只会串行化。

**解除好友：** 对一个用户对取锁；若存在 friendship，删除 pair；删除双方 `contact_remarks`（owner_id 为任一方）；不删除/不修改 rooms、RoomMembers、消息、群成员、read seq、Outbox；不改任何 block。若没有 friendship，不产生副作用（幂等成功或明确规定 404，api 需冻结）。如果存在异常 pending，选择将其取消/清理或保持；建议在删除时确保不存在 pending（正常情况下不会出现），并以测试断言这个不变量。

### 4.4 拉黑策略建议与替代方案

**建议（待 lead 冻结）：** `user_blocks` 为独立事实，拉黑动作在一个用户对锁事务内完成：

1. 插入 `(owner_id=blocker, blocked_id=target)`（重复拉黑幂等）。
2. 若存在 friendship，删除 canonical pair。
3. 删除双方 `contact_remarks`。
4. 把该 pair 的所有 pending 申请终结：如果阻塞者是请求的 requester 则置 cancelled，如果阻塞者是 target 则置 rejected；设置 resolved_at。若未来存在其他 pending 形态，也必须使其不再可接受。
5. 不删除房间、消息、群成员或读取历史；不改变 Realtime 成员关系。

效果：任意方向 block 阻止新申请；由于 friendship 已删除，现有 D3 单聊门禁也会阻止双方新建一般单聊消息（新 `client_msg_id`），并阻止 G2 的好友强制群创建/邀请。解除拉黑只删除 block 行，不恢复 friendship/备注；需要重新加好友。这样把“被拉黑后仍可能处于好友关系”的混合状态消除，避免消息、群邀请、联系人列表多处独立判断 block。

**对方可见性：** 只有 owner 可以读取自己的黑名单；不把 block 状态附加到对方资料、联系人列表、申请列表或公开 API。被拉黑者能观察到的效果是关系从联系人中消失以及后续写入失败；错误码是否区分“被拉黑”与“不是好友”应作为产品隐私决策单独冻结。对照项目里 OpenIM/Openfire/Element-Synapse 偏 owner 私有，Stoat/Rocket.Chat 让被拉黑方可见状态；本项目建议不提供显式“谁拉黑了你”查询。

**替代方案与不采用原因：**

- **独立但保留好友关系**（OpenIM/Openfire/Rocket.Chat 更接近）：实现更少删除，但单聊发送/邀请/联系人页/黑名单页都要独立查 block；会出现“好友但发不了消息”的隐式状态。若 lead 选择它，必须在单聊发送、建房、群邀请、申请四条路径显式检查 block，并额外决定联系人页是否隐藏被拉黑好友。
- **把 block 存在 friendship 行上**：拉黑必须先有好友关系，且删除好友时会把 block 丢掉；不满足“可拉黑非好友、解除后仍防骚扰”，不采用。
- **用单表 status 同时表达好友和 block**（Stoat）：能简化权限，但把关系、请求、拉黑三套生命周期压在一个状态机和用户文档里；本项目需要独立申请 ID/备注/同步页段，且不想写 Identity，风险较大。

**证据状态：** “拉黑覆盖为不可发送关系”在 Stoat 有明确实现，WildfireChat 用 `_blacked` 挂在关系行但没有取得服务端发送路径；OpenIM/Openfire/Rocket.Chat 保留好友/成员事实。因此上述“拉黑自动解除好友并清理备注”只有不足 3 份直接代码证据；它应作为本项目的产品策略记录，不能称为行业默认。若拉黑被纳入 G2，必须同步更新 G2 Non-Goals、权限矩阵与测试预算。

### 4.5 与好友门禁、群和同步的具体边界

**直接房间：**

- `POST /v1/rooms` 创建新的 direct 房间：要求在锁内存在 canonical friendship；若 pair 已有直接房间（`room_pairs` 命中），按现有行为返回已有房间，不因当前不是好友而拒绝打开历史，但后续新消息仍受门禁检查。这个“已有房间可打开”是 G2 产品决定，需要新增集成测试。
- 迁移必须为当前所有 direct 房间的 pair 补建 friendship（见 §4.2 SQL），保证旧会话继续可写；不追溯改变 groups 的成员。
- 房间成员关系（`room_members`）不因解除/拉黑删除或新增；Realtime 的成员快照与路由不需要好友数据。

**单聊新消息（`send_message` 共用业务函数）：**

- 在 `lock_room` 后先查 `(room_id,sender_id,client_msg_id)` 原消息并保持原最小 ACK 语义；只有新键才做当前权限检查。对 `direct` 房间，通过 `room_pairs` 取 pair 并查 `friendships`，不存在返回稳定 `friendship_required`（G2 建议 403）；不分配 `room_seq`，不写消息/`room_events`/Outbox，不推进已读。现有 `lock_room` 已返回 room kind，可作为判断，不需要额外查房间类型。
- 群聊不要求好友；只按现有 active 成员/角色/禁言（以及群管理切片新增规则）授权。
- 解除好友后历史读取、原有 ACK 重试、已读等保持；重新成为好友后新键可发送。并发解除与发送按事务提交顺序线性化：发送方看到朋友关系先提交则消息成功，解除先提交则新键被拒绝；不承诺两个并发请求的先后。
- 不接受用客户端“联系人列表当前状态”作为授权，服务端始终在写事务内查数据库。

**群创建/邀请：**

- 如果采用 G2 D4：群创建的所有初始成员、邀请目标必须是创建者/邀请人的当前好友；邀请人员须为 active 成员、目标非 active 成员、总成员数有界。好友关系只控制“这次成员写入能否发生”，不后续影响群消息或成员关系。锁顺序仍为“房间锁/新建事务→读好友关系”，不获取 contacts 锁；与并发解除好友的竞争按提交顺序线性化（解除先提交则邀请失败，邀请先提交则成员关系成立且解除不影响群）。
- 如果因证据缺口不采用好友邀请门禁：group invitation exists independently; then block must be checked explicitly because auto-unfriend alone no longer prevents all invitations. 这需要单独产品决策，不能半途偷换。
- groups 的邀请不创建申请记录/群申请审批（G2 明确后置公开群/加入审批）；旧群既有非好友成员不追溯移除。

**同步/未读：**

- `/v1/sync` 响应增加 `contacts`（当前好友 + 当前用户私有备注）、`contact_requests`（pending，含方向可由 requester_id/target_id 判定）、`contact_blocks`（仅当前用户的黑名单）三段；每段 `items/has_more`，由 token 内部游标和 done 标记保证完整枚举，不暴露时间戳游标、不新增 per-device 状态。
- token 版本从 v2 升到 v3；由于 `TOKEN_VERSION`/`TOKEN_PREFIX` 是 sync 与 room 游标共用常量，所有旧 token 都应触发真实 reset，不能静默接受。升级窗口内旧客户端必须重新同步完整联系人/房间。
- 页段采用“完整枚举后原子替换”：客户端在一个页段 `has_more=false` 之前不得删除未出现的项；失败、取消、非法响应保持旧数据且不推进进度。一次新申请、解除、拉黑或备注清理最终通过下一轮完整枚举出现。
- 好友申请不产生消息/房间 unread/`last_seq`；不建“申请未读数”表，徽标由当前 pending incoming 集合推导（未处理即新）。如果产品要求“已查看但未处理”状态，需要另设每个请求的已读事实；本轮没有 3 项目证据支持（WildfireChat 有双方 read status，OpenIM unhandled count，Stoat 无），不作为当前设计。
- 联系人变化没有 Outbox、WS 帧或实时提示；多设备只能在下一轮同步/重连时收敛。这是已知限制，需要在 UI 与验收中明确，不得用假实时提示掩盖。
- HTTP `GET /v1/contacts` 与 sync 页段是两套读取入口；没有 per-user contact version 能让乱序 HTTP 响应可靠排序。建议 UI 以 `/sync` 完整枚举为正式集合，HTTP 列表只在完整响应/受控刷新中使用，或未来为联系人增加可比较版本（需要独立证据和设计）。这一点应在冻结前决定。

**数据完整性（无 FK）：**

- 写路径所有跨表动作在用户对锁事务内；删除好友/拉黑后清理备注，避免孤儿；锁内状态复验。
- 测试/运维必须有孤儿检查：`contact_remarks` 每行对应 friendship；没有 pending request 与 block 共存；friendship 与 block 不共存（按采纳的策略）；联系方式 ID 在 Identity 存在（跨服务测试）；block 目标在 Identity 存在。 
- 当前 Identity 没有删除 API；一旦未来加入用户删除，必须在 Identity 发布真实删除事件后由 Collaboration 清理：
  `friend_requests`（requester/target 任一为该用户，含终态）、`friendships` 两个方向、`contact_remarks`（owner 或被 friend）、`user_blocks`（owner 或被 blocked）。否则会出现指向不存在用户的联系人/申请/拉黑行。这个事件/清理不在本轮范围，但必须列为边界债务。
- 好友关系/备注/拉黑写入之前、提交之后不得调用 Identity/HTTP/NATS/Redis 以保持事务纯本地；存在性/资料读取在事务外完成，失败不伪造用户资料或半条关系。

### 4.6 API、错误与业务规则草案

以下为研究草案，最终以 OpenSpec 冻结为准；沿用现有 `/v1`、认证、JSON 错误结构和十进制字符串 ID。

| 方法与路径 | 说明 | 权限/关键语义 |
| --- | --- | --- |
| `GET /v1/contacts?cursor=&limit=` | 当前用户好友分页，返回好友用户 ID、私有备注、关系时间 | 只读本人；按好友 ID keyset 稳定顺序；无资料库复制 |
| `GET /v1/contacts/requests?direction=incoming\|outgoing&cursor=&limit=` | 当前 pending 申请列表 | 只读本人；不含终态历史；按 id 稳定分页；不返回对方私有备注 |
| `POST /v1/contacts/requests` | 发送申请；body `{target_id,message}`（target_id 可由精确用户名解析后取得） | 目标真实非自己；已好友/重复/反向 pending 按 §4.3；不存在用户不产生行 |
| `POST /v1/contacts/requests/{id}/accept\|reject\|cancel` | 接受/拒绝/取消 | target 接受/拒绝；requester 取消；无关用户 404/403；终态同操作幂等、不同冲突 |
| `PATCH /v1/contacts/{user_id}` | 设置/清空私有备注 | 必须当前好友；只写 owner 的 remark；空字符串删除行 |
| `DELETE /v1/contacts/{user_id}` | 解除好友 | 对称删除 friendship 和双方备注；保留房间/历史/群成员；重复调用无副作用（状态码需冻结） |
| `GET /v1/contacts/blocks?cursor=&limit=` | 当前用户黑名单 | 仅 owner；不暴露“谁拉黑了我” |
| `PUT /v1/contacts/blocks/{user_id}` | 拉黑（幂等） | 目标真实非自己；按 §4.4 策略处理；不得泄露到对方资料 |
| `DELETE /v1/contacts/blocks/{user_id}` | 解除拉黑（幂等） | 只删除 owner 自己的 block；不恢复好友 |
| `POST /v1/rooms`（既有） | 建房规则收紧 | new direct 要求好友；已有 direct 返回房间；group 初始成员按 G2 规则（证据缺口见 2.6） |
| `POST /v1/rooms/{id}/members`（既有） | 群邀请 | 若采用 G2：只能邀请当前好友；失败不得写成员/控制事件/Outbox |
| `send_message`（HTTP/内部 WS 共用） | 单聊新键好友门禁 | 原 `client_msg_id` 同指纹 ACK 优先；新键拒绝无副作用；群聊不受影响 |

稳定错误码至少需要：`friendship_required`（单聊建房/新消息/备注需要好友等）、申请终态/状态冲突（409）、申请或用户未找到（404）、无权处理（403/404，需避免请求存在性泄露）、`target_not_found`/依赖不可用（503）。是否暴露 `blocked` 错误码由隐私策略决定；若隐藏，被拉黑方只会看到与“非好友”相同的结果。

### 4.7 查询、索引与 EXPLAIN 关注点

**新增/变化的运行时查询：**

| # | 查询/触发点 | 预计索引 | 计划/关注点 |
| --- | --- | --- | --- |
| 1 | 联系人页两方向合并（`GET /contacts`、sync contacts 段）；`WHERE user_low=$1 AND user_high>$cursor` 与 `WHERE user_high=$1 AND user_low>$cursor`，各自按 peer 排序取 `limit+1`，外层合并后 LEFT JOIN `contact_remarks` PK | `friendships_pkey`、`friendships_high_low`、`contact_remarks_pkey` | 两个分支分别 Index Only/Index Scan + Limit；外层最多 2×(limit+1) 行的小排序可接受，但不得出现全表扫描/大排序。若计划不按预期用 `Merge Append`，每个分支的 Sort 也必须被局部 LIMIT 限制并有 EXPLAIN 证据。 |
| 2 | incoming pending 列表 / sync contact_requests | `friend_requests_pending_incoming (target_id,id DESC) WHERE status='pending'` | 索引范围扫描；不按 status 全表过滤；按 id 倒序 keyset |
| 3 | outgoing pending 列表 | `friend_requests_pending_outgoing (requester_id,id DESC) WHERE status='pending'` | 同上 |
| 4 | 申请/反向检查、重复 pending | `friend_requests_pending_pair` 表达式唯一索引 + PK | 走 expression index 时必须保证查询谓词使用相同的 `LEAST/GREATEST` 表达式和 `status='pending'`；否则会退化为 Seq Scan；EXPLAIN 验证。按 id 查状态用 PK。 |
| 5 | 单聊发送好友检查 | `room_pairs` PK → `friendships` PK | 在 `send_message` 已锁房间后做一次存在性 join；避免按 pair 查询之外的 N+1；直接房间路径才执行 |
| 6 | 新 direct 建房好友检查 | `friendships` PK | 在 `room_pairs` 的 pair 查询找不到后进行；已有房间直接返回不检查好友；记录是否在锁内 |
| 7 | group 创建/邀请好友检查（若保留） | `friendships` PK | 最多 500 成员的 bounded 用户 ID 集合；用一次批量 join/aggregate 或 `unnest` 查询，禁止逐成员 N+1；Identity 用户存在性批量最多 100/次 |
| 8 | 设置备注/删除备注 | `friendships` PK、`contact_remarks` PK | 用户对锁内先验证当前好友，再 upsert/delete；只有 owner 可见；索引点查 |
| 9 | 拉黑/解除拉黑及任意方向检查 | `user_blocks` PK | 任意方向检查是两次 PK 点查或等价 UNION；黑名单列表按 owner 前缀索引范围；不建按 blocked_id 索引，除非用户删除清理查询出现 |
| 10 | sync contacts/requests/blocks 页段 | 同 #1/#2/#3/#4 + `user_blocks` PK | 每个请求在 `REPEATABLE READ READ ONLY` 事务中读；不能把联系人/黑名单数据库查询放到事务外或跨服务 JOIN |
| 11 | 已存在的房间目录/成员/消息查询 | 现有索引 | 本切片不改变其计划和索引；好友门禁只新增 #5 的 PK 查询；回归测试需确保房间目录仍不退化。 |

**EXPLAIN/测量注意：**

- 以计划中“5 万用户、25 万好友关系”的最低代表性数据验收；联系人分页、pending 列表、申请对查询分别保存 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，不能只用小库估算。当前 brief 没有执行数据库测量，不能宣称任何 P99 已达标。
- 重点风险不是 `friendships` 单点查询，而是 **两方向合并 + ORDER BY friend_id + LIMIT** 是否能用两个索引和局部排序；用最热用户（好友多）和冷用户（好友少）两种分布验证。若 planner 选择 Seq Scan 或大 Sort，优先调整 SQL/索引（例如分支内 LIMIT）而不是降低门槛。
- `friend_requests_pending_pair` 是表达式部分唯一索引；必须验证 PostgreSQL 版本/函数 immutable 性、迁移成功、查询确实命中。表达式索引不匹配会直接变 Seq Scan，且表增长后部分唯一索引本身维护成本需记录。
- `contact_remarks` 的 LEFT JOIN 目标是 bounded 行数；不能用“先取整页再逐条查询 remark”的 N+1。 
- 单聊发送是热路径，新增 `room_pairs`→`friendships` 两次 PK 查找；需在有 30 万成员/25 万好友关系的数据下测量 P99，目标按验收计划热点 JSON 接口 ≤50ms；如果失败先优化 SQL/索引，不改 ACK 语义。
- 好友门禁/建房/邀请失败路径也必须计入测试，确保在错误返回前没有任何房间/消息/Outbox/已读副作用；不能用数据库约束异常代替业务检查。

### 4.8 测试建议

必须使用真实 PostgreSQL（postgres 运行中的实例），并发用两个以上真实连接/HTTP 请求；Identity 用真实服务验证存在性/资料；不能 mock 数据库事务或伪造结果。建议最少覆盖：

**迁移与约束**

1. 空库 → 最新：`friend_requests/friendships/contact_remarks/user_blocks`、索引、runtime `GRANT`、无新增 FK；`room_pairs` 历史直接房间全部补建 friendship（幂等重复执行无额外行）。
2. 现有直接房间/群聊/消息/已读全部不变；历史单聊在迁移后新消息仍可发送；旧群聊不追溯移除。
3. 约束负向：自申请/自好友/自备注/自拉黑、重复 pending 无序对、超过 200 的附言、超过 60 的备注、非法状态/resolved_at 形状均被真实 PG 拒绝。
4. 无 FK 完整性：删除好友/拉黑后备注不为孤儿；并发备注与解除/拉黑后无孤儿；检查 pending 与 block 不共存（按策略）；数据库层不能拒绝跨服务用户不存在，所以必须由 Identity 存在性测试覆盖应用拒绝。

**并发/状态机（真实事务）**

5. A→B 与 B→A 同时发起：恰好成为好友、没有两条 pending；或按冻结策略明确结果；响应一致；重放无副作用。
6. 接受 vs 取消、接受 vs 拒绝、拒绝 vs 取消 并发：仅一个终端成功；失败方得到稳定冲突；好友关系与请求状态一致；无半条关系。
7. 双接受/双拒绝/双取消同 ID 并发重试：终态幂等，不产生第二条好友关系/第二条终态副作用。
8. 旧请求 ID 的重放：在拒绝/取消/接受后，同一 ID 永不作用于后来创建的新申请；新申请有新雪花 ID。
9. 解除好友与备注设置、解除与 block、block 与申请/接受 的并发：按锁顺序恰好一个结果；无半写。
10. 好友门禁：原 `client_msg_id` 同指纹在新好友关系解除/block 后仍返回原最小 ACK；新键被拒绝且无 `room_seq`/消息/事件/Outbox/已读变化；重新成为好友后新键成功；群聊不受影响。
11. 新建 direct 与已有 direct 打开：非好友不能新建；已有房间仍可打开并读历史；新建请求与解除好友并发按提交顺序线性化。
12. 群创建/邀请（若保留 G2 规则）：非好友被拒且无成员/控制事件/Outbox/房间副作用；并发解除好友后按线性化顺序；旧群已有非好友成员不变；私聊与群聊权限互不影响。
13. 拉黑：重复拉黑/解除幂等；拉黑后不能新申请/建房/新发单聊消息（按策略）；群聊仍可发送/历史可读；被拉黑方不能读到黑名单列表/block 状态。

**同步/版本**

14. 第二台设备在好友申请/接受/拒绝/取消、备注、解除、拉黑/解除后执行 `/sync`，在完整页段后得到新集合；页段中途失败/取消不推进进度、不丢旧集合；完成后干净替换。
15. 页段枚举中途发生添加/删除/备注变化：不得返回假空或提前 done；后续轮次收敛；页大小/预算不翻倍。
16. v2 token、被篡改/过期/身份或设备不匹配的 token：明确 `reset_required`/重置，不静默丢状态；升级窗口客户端重建真实联系人，不伪造空集合。
17. 好友申请/联系人变化不推进房间 read/unread/last_seq；不产生消息、Outbox 或 WS 帧；HTTP 列表与 sync 完整枚举的乱序结果不会把已删除好友重新写回正式缓存（客户端实现需测试）。
18. Identity 不可用/存在性失败：申请/拉黑/资料读取返回稳定 503，不写入半条关系；资料批量请求失败不让 sync 客户端误以为联系人变空。

**性能/EXPLAIN**

19. 按 §4.7 的查询清单在代表性数据下保存 EXPLAIN；重点验证表达式索引、反向索引、两方向分页、`send_message` 新增 PK 查询；每接口按 1/5/10 并发档与真实原始样本统计 P50/P95/P99，不能只报小样本或只报成功路径。
20. 对联系人列表、申请列表、备注、黑名单及被好友门禁触及的发送/建房接口，至少 1000 个有效样本（预热后），保留错误分母；性能失败时先回查计划/索引/事务边界，不降低断言。

**无外键/清理**

21. 用户不存在于 Identity 时拒绝申请、拉黑、建房等；未来用户删除 API 加入后必须新增 Collaboration 清理契约的真实集成测试。当前仅验证“没有删除 API 时不产生孤儿”，不要把这两件事混为通过。

## 5. 未决问题、风险与不建议照搬

### 5.1 必须由 lead 在 Phase 1 冻结前决定的问题

1. **范围冲突：** G2 Non-Goals 明确排除黑名单；用户执行计划 2.1 要求“拉黑与解除”。本 brief 的 `user_blocks`、`contact_blocks` 页段和黑名单 API 需要并入 G2 specs，或另立 `im-contact-blocks` change；迁移号也要与 schema 规范/群管理迁移协调。未解决前不能把本 brief 当作已冻结实现范围。
2. **好友门禁取证：** 始终启用的单聊门禁和群邀请仅好友两个行为缺少 3 个项目代码证据（详见 §2.6、§0.2）。lead 必须要么补第三个开源实现（优先真实 WeChat-like 实现且有代码/迁移/test），要么在规格中明确记录这是产品策略并承担验收依据不足的风险；不能用“OpenIM 有 friendVerify 配置”冒充默认 3 家共识。
3. **反向申请自动接受：** G2 选择“A 向 B 申请时，若 B 已向 A pending，则自动接受”；只有 Stoat 的明确代码，OpenIM 采用“两条 pending 保留，接受一侧时两侧都 accepted”。需要确认是否接受 Stoat 语义及其响应/同步行为。
4. **拉黑策略：** 推荐“独立表 + 原子解除好友/清备注/终结 pending”，但该联动只有不足 3 份直接代码证据；替代方案“保留好友但消息/邀请禁用”有更多项目形态但会使联系人/消息状态不一致。还必须冻结：
   - 拉黑是否阻止 blocker 自己也向被拉黑者发送（推荐：由解除好友后的门禁统一阻止）；
   - 被拉黑方能否得到显式“已拉黑”错误或只能看到普通“非好友”；
   - 拉黑是否影响旧群成员/群消息（推荐：不影响）；
   - 解除拉黑是否恢复好友（推荐：不恢复，需要重新申请）。
5. **拒绝/取消/终态申请是否保留历史：** 当前建议保留终态行供同 ID 幂等和审计，但同步/HTTP 列表只返回 pending；如果产品要“新的朋友”显示已处理记录，需要 API/同步页段设计，且历史行会随尝试次数增长（无自动清理/限流）。需要明确数据保留/清理策略。
6. **联系人排序/资料补齐：** 按用户 ID 稳定 keyset 是数据边界下唯一可行的服务端保证，但显示名/备注按拼音排序需要跨 Identity 资料；不能跨服务 JOIN，也不应把资料复制进 Collaboration。需要决定是接受 ID 稳定顺序、由客户端在完整枚举后本地排序，还是在同步/HTTP 层为每页做有界 Identity 批量资料读取（需要评估失败、延迟和跨服务可用性）。当前 Identity `/internal/v1/users/batch` 已返回 `UserRow`，但 Collaboration `BatchUser` 只解析 `id`。
7. **联系人实时性：** 没有 WS 帧时，多设备好友申请/接受/拉黑只能在下一轮 sync 或重连后可见；“新的朋友”徽标也不会即时变化。需确认是否接受，还是扩展通知/同步机制（后者需要真实消费者、协议设计，不在 G2）。 
8. **HTTP 列表与同步完整枚举的版本竞态：** 无 contact version/epoch 时，乱序的 HTTP 页面或过期响应可能把已删除联系人合并回来；需要冻结客户端“只以完整枚举替换”的规则和实现测试，或设计联系人版本（当前没有 3 项目证据）。 
9. **Identity 删除边界：** 当前无用户删除 API；未来加入后必须有版本化删除事件/清理契约。本调研不把“没有删除 API”当作永远没有孤儿；这是跨服务边界债务。 
10. **请求/拉黑/好友申请限流与过期：** 本轮没有验证 OpenIM 的请求过期；Stoat 有 outbound friend request 上限（`model.rs:736-753`）；WildfireChat 有请求过期配置（文档/配置层，本轮不作为三项目代码门禁证据）。当前计划排除反滥用，但没有限流会让“单行 pending 唯一”之外仍可对大量目标骚扰；是否至少在规格中定义上限需 lead 决定。
11. **终态申请重放与“已是好友”语义：** 已 accepted 的申请在后来解除好友后重放接受，会返回同终态幂等但不会重建友谊；必须通过 API/响应和测试明确，避免客户端把“重放成功”误解为重新成为好友。

### 5.2 风险

- **两方向合并查询的性能/分页语义风险：** canonical pair 减少写入重复，但每个联系人页需要两个方向的索引；若不按 §4.7 保证局部 LIMIT，可能在大用户上产生大排序/全表扫描。没有 250k 好友关系的真实 EXPLAIN 前不能冻结该查询形态。
- **无外键且跨服务用户存在性：** 用户存在性在写事务外检查，未来 Identity 删除/并发外部删除可能产生孤儿；当前没有删除 API，但不能据此宣称无风险。必须在文档和服务边界里留下清理责任。
- **好友门禁是行为级破坏性变化：** 迁移把历史直接房间 pair 补成好友只能保持兼容，无法证明历史用户真实愿意互加；旧客户端/旧 token 必须同窗口升级并做真实 reset；回滚服务端会使门禁失效，不能把“只回滚服务端”当安全回滚。
- **没有实时联系人事件：** 被拉黑方/多设备客户端看到的状态可能滞后；必须在 UI 显示真实加载/错误/刷新状态，不能伪造“对方已拉黑你”或“已读申请”。
- **终态申请数据增长：** 新尝试新行保留历史，重复拒绝/取消会在 `friend_requests` 永久累积；没有保留策略/限流。表本身有界查询用部分索引，但存储增长需要后续容量观察。
- **表达式唯一索引维护：** `LEAST/GREATEST` 表达式索引的迁移/查询匹配和写放大需要在真实 PG 上验证；如果 PostgreSQL 版本/权限/迁移器不支持，必须在 Phase 1 前发现并调整（应用层唯一不能替代数据库并发保护）。
- **群邀请好友门禁证据缺口与误伤：** 如果保留 G2 规则，用户不能邀请非好友入群；多数对照项目允许，需要在产品层确认这是有意更严格，而不是调研误推。 
- **联系人/群成员/房间历史不同生命周期：** 解除好友和拉黑不删聊天数据；被拉黑方仍可读旧单聊历史（与 G2 的解除好友规则一致）。如果产品预期拉黑同时隐藏/删除历史，需要另行设计可见性规则，不能悄悄改变历史。

### 5.3 不建议照搬

- OpenIM 的方向好友行作为“关系事实”、单向删除、请求行复用/重置、无用户对锁的接受/拒绝、默认关闭的 `friendVerify`。可借鉴它的独立申请/黑名单模型、唯一索引、分页和 owner-only API。
- Stoat 把关系嵌入用户文档、两次顺序写双关系、没有备注、把 block 直接覆盖为关系状态（可作为拉黑策略参考，但不能照搬其用户存储）；其 `relationship` 字段让被拉黑方看到状态也不符合本项目的隐私建议。
- Openfire 的 roster 状态机、`ofRoster` 无 `(username,jid)` 唯一、privacy list 用 XML blob 存黑名单、依赖缓存的并发模型；可借鉴 roster version hash、删除/用户清理逻辑和 privacy 对进站消息的实际拦截位置。
- WildfireChat 的好友/黑名单合并在关系行、请求无 `request_id` 语义、依赖缓存；可借鉴 `t_friend_request` 与 `t_friend` 分离、alias/blacked 字段迁移和唯一索引；因未取得核心存储实现，不作为并发/门禁证据。
- Rocket.Chat 的每房间 subscription block flag（不是全局用户黑名单）、Mattermost 的无好友 direct channel、Element-Synapse 的 ignore list（不是硬发送拒绝）、Tinode 的 subscription private JSON（不是联系人备注）。这些适合做权限/隐私对照，不适合直接复制到本项目联系人模型。

## 6. 交付前核对说明

- 本文件是 Phase 0 研究输入，未创建任何迁移、表、API、测试或业务代码；第 4 节的 SQL/API 均为草案，需要 Phase 1 holistic schema 冻结后才能实施。
- 第 0.2 节的“不足 3 份代码”是门禁阻塞，不是对产品目标的否定；lead 可以选择补证或在规格中记录产品策略，但应在 OpenSpec 中可追溯，不能把本 brief 简写成“已研究通过”。
- 本文所有本地行号以 §1.2 的 commit 为准；external WildfireChat 以 commit `cec87c911b8dbd98a22fa6dcf07a894de09458d8` 与上述路径为准。若本地仓库在后续调研中被更新或重新克隆，行号/结论需要重新核对。
