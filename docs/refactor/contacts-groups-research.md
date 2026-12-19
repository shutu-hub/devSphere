# 同频（Syncwave）联系人与群聊调研

日期：2026-12-16；工作分支：`refactor`；性质：只读调研，不修改参考项目、不运行其构建或测试；对应变更：[g2-contacts-groups](../../openspec/changes/g2-contacts-groups/proposal.md)、[设计](../../openspec/changes/g2-contacts-groups/design.md)。

## 1. 范围与方法

本次调研只回答核心问题：**好友关系、好友申请、单聊好友门禁、群主/管理员/成员角色、邀请与成员生命周期，应该采用哪些成熟模式，哪些不能照搬进 Syncwave 的 Rust + PostgreSQL + Outbox/JetStream + 统一 `/sync` 架构。**

证据分两层：

- 本地源码：`research/repos/` 下已冻结的参考仓库；版本与范围见 [IM 源码级复核报告](im_source_research.md#L9-L24)。本次重点阅读 OpenIM、Matrix Synapse、Mattermost，辅以 Rocket.Chat、Zulip 的资料。
- 官方文档：OpenIM Platform API、Mattermost 官方文档、Matrix 规范入口、Zulip 帮助文档（均于 2026-12-16 访问；未验证的内容不作为结论）。

结论按“可吸收的做法 / 不照搬的复杂度 / Syncwave 的实际选择”整理；Syncwave 的最终契约以 [设计](../../openspec/changes/g2-contacts-groups/design.md) 为准。

## 2. OpenIM

OpenIM 与 Syncwave 的 IM 目标最接近，尤其是好友申请、群角色、群主转让、群禁言等产品语义；其存储是 MongoDB + Redis + Kafka，不能直接照搬数据层实现，但 API/模型语义有参考价值。

### 2.1 好友与好友申请

- 好友记录采用**方向行**：`owner_user_id`、`friend_user_id`、`remark`、`add_source`、`is_pinned` 等字段；备注和置顶属于“关系所有者”一侧，数据库唯一索引为 `(owner_user_id, friend_user_id)`。来源：`research/repos/open-im-server/pkg/common/storage/model/friend.go`（约 L24-L33）、`pkg/common/storage/database/mgo/friend.go`（约 L38-L55）。写入好友时会在同一事务中为双方各插入一行：`research/repos/open-im-server/pkg/common/storage/controller/friend.go` 的 `BecomeFriends`（约 L152 起）。删除好友（`internal/rpc/relation/friend.go` 约 L239 起）和底层 `friend` 删除只删除请求者一侧的行，这是明确的方向性语义，不能直接当作双向解除。
- 好友申请模型保存 `from_user_id`、`to_user_id`、`handle_result`、`req_msg`、`handler_user_id`、`handle_msg`、`handle_time` 等；来源：`pkg/common/storage/model/friend_request.go`（约 L21-L30）。重复申请会更新已有同方向申请并重置处理状态，而不是无限插入：`controller/friend.go` 的 `AddFriendRequest`（约 L128-L148）。
- 对外 API 区分申请、响应、收到的申请、发出的申请、删除好友、修改备注、黑名单等：OpenIM Platform API 的 `platform-api/relation/...` 目录（例如 [`Apply to add a friend`](https://docs.openim.io/platform-api/relation/managing-friend-requests/apply-to-add-friend)、[`Respond to a friend request`](https://docs.openim.io/platform-api/relation/managing-friend-requests/respond-friend-apply)、[`List friends`](https://docs.openim.io/platform-api/relation/listing-friends/list-friends)）。
- 单聊是否要求好友是**显式配置项**：默认配置 `friendVerify: false`（`deployments/deploy/openim-config.yml` 约 L320）；发送单聊消息时先检查黑名单，再在 `FriendVerify` 开启时检查双方好友关系，失败返回 `ErrNotPeersFriend`（`internal/rpc/msg/verify.go` 约 L74-L90）。

**可吸收：** 申请/响应状态清楚、好友申请与好友关系分离、备注按所有者私有、好友门禁在服务端写入路径执行、反向 pending 可在同一事务处理；**不照搬：** MongoDB 模型、按方向重复存两份好友事实、删除只删单边、好友校验做成全局可变配置（本变更采用总是启用，避免测试/生产配置漂移）。OpenIM 没有申请取消、过期和请求尝试幂等键；Syncwave 的取消/终态重试/唯一 pending 规则是在同一成熟范式上补齐并发安全，而非另建关系引擎。

### 2.2 群聊、角色和生命周期

- 群资料包含 `status`、`need_verification`、`look_member_info`、`apply_member_friend`、资料/公告字段等；成员包含 `role_level`、`join_source`、`inviter_user_id`、`mute_end_time`、加入时间等；入群申请和邀请使用独立的 `GroupRequest` 模型。来源：`pkg/common/storage/model/group.go`（约 L21-L39）、`group_member.go`（约 L21-L35）、`group_request.go`（约 L21-L35）。
- OpenIM 当前官方概念文档列出的群成员上限数值远高于 Syncwave 的 P1 上限；Syncwave 保留既有的 500 active 成员安全边界，不照搬其数值。OpenIM 的群级禁言可由 owner/admin 执行；Syncwave 本轮权限矩阵把全员禁言限定给 owner，是产品级最小权限选择，后续如需管理员也能全员禁言应通过新群策略变更冻结。
- 角色至少区分 `GroupOwner`、`GroupAdmin`、`GroupOrdinaryUsers`；群状态区分 active/muted/dismissed（常量定义由 OpenIM 依赖模块提供，调用点见 `internal/rpc/group/group.go` 的邀请、踢人、禁言等逻辑）。OpenIM Platform API 文档也列出 group owner/admin/member 与群禁言、群主转让、解散等资源（[Group overview](https://docs.openim.io/platform-api/group/overview)、[Create group](https://docs.openim.io/platform-api/group/managing-groups/create-group)、[Invite users to group](https://docs.openim.io/platform-api/group/group-members/invite-users-to-group)、[Transfer group owner](https://docs.openim.io/platform-api/group/managing-groups/transfer-group-owner)、[Mute group](https://docs.openim.io/platform-api/group/group-moderation/mute-group)）。
- 邀请与加入语义是可配置的：普通成员可以邀请；如果群开启 `NeedVerification`，非 owner/admin 的邀请会转为入群申请，由 owner/admin 处理（`internal/rpc/group/group.go` 的 `InviteUserToGroup` 约 L364-L485、`GroupApplicationResponse` 约 L846 起）。默认路径也支持直接添加。
- 权限边界在 RPC 处理层分别判断：owner/admin 的邀请、踢人、禁言、转让和解散具有不同规则；例如 admin 不能踢其他 admin/owner，owner 不能被禁言，单独禁言和全员禁言分别作用（`internal/rpc/group/group.go` 的 `KickGroupMember` 约 L556、`MuteGroupMember` 约 L1503、`MuteGroup` 约 L1577；发送时 group muted 检查见 `internal/rpc/msg/verify.go` 约 L127-L136）。
- 群主转让：本地旧版源码中只有旧 owner 本人可通过，新 owner 若处于禁言会先解除禁言；旧 owner 的新角色取自新 owner 的原角色（`group.go` 的 `TransferGroupOwner` 约 L1261 起；存储层 `pkg/common/storage/controller/group.go` 约 L421 起）。但 OpenIM **当前官方文档**明确写明转让后原群主成为普通成员（[Transfer group owner](https://docs.openim.io/zh/platform-api/group/managing-groups/transfer-group-owner)）；本次采用官方产品语义：**新 owner 唯一、旧 owner 降为普通成员、目标禁言被解除**，并记录与本地旧版源码的差异。

**可吸收：** owner/admin/member 三角色、明确的成员生命周期、群主转让为原子角色变更、群禁言与个人禁言分层、群资料修改由有权限角色执行、邀请是受权操作；**不照搬：** 群验证模式/公开申请/黑名单一次全部纳入、Mongo 集合结构、散落在多个 RPC handler 中的权限 if 链、所有群状态复用一个 status 字段导致的语义混合。Syncwave 在服务端统一做权限判断，保留本地事务与版本，公开加入/二维码/邀请审批后置。

### 2.3 同步、版本与可靠性

- OpenIM 的好友、群成员和“已加入群列表”各有版本日志（`pkg/common/storage/model/version_log.go`），记录 `e_id/state/version` 单调变化，并通过 `GetIncrementalFriends`/`GetIncrementalGroupMembers` 这类增量 RPC 返回；版本不匹配或变更集超过限制时要求调用方取全量快照。它证明“持久事实 + 变更流 + 全量校准”比通知消息更可靠。
- OpenIM 的服务端没有群成员数量上限；批邀请重复成员依赖唯一索引报错，且没有所有群操作的统一解散状态检查。Syncwave 已有 500 上限、房间锁和真实成员 epoch，应保留这些更严格的不变量。
- OpenIM 的通知队列是内存异步发送，全仓未发现 Outbox；好友/群申请通知本质上是系统消息，失败只记日志。Syncwave 只在真实消费者（Realtime Router、未来的 Notifications）存在时使用 Outbox/JetStream；联系人/群资料本身不为了“通知”写消息或伪事件。
- 这组证据支持 Syncwave 继续使用 PostgreSQL 本地事务、Outbox、不透明统一 `/sync` 和版本化成员快照，而不是复制 OpenIM 的多组版本 RPC、系统消息通知或 MongoDB/Kafka 结构。

## 3. Matrix Synapse

Matrix 的房间成员和权限是由**持久化状态事件**描述的：`m.room.member` 表示 invite/join/leave/ban/knock 等成员状态，`m.room.power_levels` 定义用户等级和邀请/踢人/禁言/发状态事件所需等级。`synapse/event_auth.py` 的 `_is_membership_change_allowed`（约 L465 起）和 `_check_power_levels`（约 L822 起）按操作者/目标等级做鉴权；成员状态变化会进入房间事件流，带 stream ordering，再由同步协议发放给客户端。官方规范入口：[Matrix Client-Server API](https://spec.matrix.org/latest/client-server-api/)。

**可吸收：** 权限和状态变化都是持久事实、每条敏感变更必须鉴权、权限撤销后新事件 fail-closed、通过持久事件流/游标恢复而非信内存。**不照搬：** 联邦和房间 DAG/状态解析；Matrix 的动态 power levels 等价于一个完整的可编程权限系统，Syncwave 当前只需要固定三角色，不应为“灵活”预建权限引擎。Syncwave 继续用 PostgreSQL 本地事务、`acl_version`、现有 Outbox 和统一 `/sync`，不引入 Matrix 的事件图/状态解析。

## 4. Mattermost 与 Rocket.Chat

- Mattermost 有 system/team/channel 多级角色和 channel scheme，channel 内置 `channel_guest`、`channel_user`、`channel_admin` 等角色，成员可带 `SchemeAdmin` 标记；来源：`research/repos/mattermost/server/public/model/role.go`（约 L380-L401）、`server/channels/app/channel.go`（约 L1598 起）。其高级权限文档强调权限应在每次请求时由服务端评估，不能只在同步时判断；来源：[Mattermost Channel permission actions](https://docs.mattermost.com/administration-guide/manage/admin/abac-channel-permission-actions)（访问日期 2026-12-16）。
- Rocket.Chat 同时存在全局角色和 room-scoped 角色（如 owner、moderator、leader）；例如 leader 的授予使用 `roomCanSetLeader` 与 `set-leader` 权限，房间角色由独立接口管理；来源：`research/repos/Rocket.Chat/apps/meteor/client/views/room/hooks/useUserInfoActions/actions/useChangeLeaderAction.ts`（约 L18-L64）及 `roomCanSetLeader` 相关 helper。官方文档入口：[Room Roles](https://docs.rocket.chat/use-rocket.chat/user-guides/rooms/room-roles)。
- Zulip 使用 realm 级角色枚举（owner/administrator/moderator/member/guest，`research/repos/zulip/zerver/models/users.py` 约 L589-L601），并把角色和 stream 级策略分开；这说明“角色层级 + 域内策略”比把所有权限硬编码为字符串更易理解，但 Syncwave 当前只需群内固定角色，不需要组织级权限/自定义角色。

**可吸收：** 角色权限由服务端持久化规则统一判定、权限变更立即影响后续请求、管理员和普通成员权限分层；**不照搬：** Mattermost 的全局/团队/频道多层 scheme 和 ABAC 规则、Rocket.Chat 的可配置全局角色体系。Syncwave 只定义固定的 `owner/admin/member` 权限矩阵，满足核心并避免过早建设管理控制面。

### 4.1 关系模型与其他平台边界

Matrix、Mattermost、Rocket.Chat、Zulip 的核心模型都是房间/频道及成员，没有一等好友申请/好友列表；因此联系人域不能从这些平台直接推导，只能主要参考 OpenIM 的关系模型，并对其删除方向、取消/幂等和并发语义做 Syncwave 自己的明确约束。Stoat 的显式关系状态枚举（`None/User/Friend/Outgoing/Incoming/Blocked/BlockedOther`，双端状态同步并返回 `AlreadyFriends`/`AlreadySentRequest` 等领域结果）说明“用明确状态和领域错误处理重复申请”是成熟做法；来源：`research/repos/stoatchat/crates/core/database/src/models/users/model.rs` 约 L129-L145、L648-L704、L707-L785。Syncwave 采用显式申请状态和幂等结果，但不照搬其内嵌用户文档和依赖事件补齐双端关系的写入模型。

## 5. 对 Syncwave 的设计结论

| 设计点 | 成熟模式 | Syncwave 本变更选择 | 理由 |
| --- | --- | --- | --- |
| 角色集合 | owner/admin/member（OpenIM、Mattermost、Rocket.Chat） | 固定三角色；每群恰有一个 owner | 覆盖核心群管理且无需权限引擎；不引入自定义角色/组织级 ACL |
| 好友事实 | OpenIM 双向方向行，删除只删请求者一侧 | 一条规范化的**无序好友对**作为关系事实；私有备注单独存储；解除好友为对称删除 | 对称关系只有一个事实源；避免 OpenIM 的双向不一致和半条关系；历史房间仍保留 |
| 好友申请 | OpenIM 分清申请、响应、列表；重复申请可更新 | 申请状态机 + 未处理关系唯一 + 同方向/反向并发有明确结果 | 防止重复/并发产生两条 pending 或半个关系；支持跨设备恢复 |
| 单聊好友门禁 | OpenIM 可配置 `friendVerify` | 本变更总是要求有效好友；群聊仍按成员授权 | 微信核心语义需要好友关系有实际访问含义；避免配置导致测试/生产漂移 |
| 群邀请 | OpenIM 成员可邀请，支持可选的入群审批 | 所有 active 成员可邀请自己的有效好友，直接加入；审批/二维码/公开群后置 | 满足核心关系链且避免无权限拉人；审批等作为后续群策略变更 |
| 全员禁言 | OpenIM 通过群状态 muted，owner/admin 例外 | 独立 `mute_all` 布尔字段；仅 owner 可切换；owner/admin 仍可发 | 生命周期（active/disbanded）和禁言可组合，避免用单一 status 表达多个维度 |
| 群主转让 | OpenIM 目标须在群、目标禁言被解除；当前官方文档规定原 owner 成为普通成员 | 目标须为 active 成员；旧 owner 转 member；转让时清除目标单独禁言；先降旧 owner 再升新 owner 满足唯一 owner | 采用当前官方文档与微信式普通成员语义；不采用本地旧版源码的角色继承，也不让旧 owner 留任 admin |
| 联系人同步 | OpenIM 有版本日志/增量 RPC + 全量快照回退 | 本变更将联系人/申请作为现有 `/sync` 固定轮次的真实分页段（不使用单独版本 RPC），token 版本递增 | 复用 Syncwave 已验证的统一 `/sync`、页预算和 reset 语义，避免第二条同步协议；负载/规模证据不足前不预建联系人 delta 日志 |
| 版本与鉴权 | Matrix 通过持久状态/事件顺序；Mattermost 每次请求服务端检查；OpenIM 权限判断部分依赖缓存 | `acl_version` 管成员/角色/禁言/全员禁言/状态，`profile_version` 管群资料，`membership_epoch` 管成员周期；权限每次由服务端检查 | 避免把群资料修改误当权限变更；保留 Syncwave 现有 ACL/epoch 与 fail-closed；不引入联邦状态事件图或通用 ACL 引擎 |
| 权限检查位置 | OpenIM 分散在 handler，Mattermost 有集中权限层 | 能力模块内集中规则，HTTP/WS 内部调用复用同一用例；handler 只做适配 | 避免多个入口复制权限；便于并发和真实集成测试 |
| 不照搬 | 参考项目数据库/消息总线、Mongo/Kafka、NeedVerification/黑名单全部功能、组织级 RBAC | 只做本核心切片；Files/Notifications/Social 等后续独立变更 | 防止范围膨胀；保持每项机制有真实消费者和可执行验收 |

### 5.1 明确不纳入本变更的成熟功能

以下功能在成熟系统中存在，但不属于本次“核心关系和群管理”切片，不在实现中预埋空接口：黑名单/举报/反滥用限流；群头像和群文件；群二维码/公开搜索/邀请链接；群入群审批和“任何人可加好友”等群策略；消息编辑、系统提示消息、通知推送、文件媒体、搜索、朋友圈、RTC、登录态持久化。

### 5.2 与官方资料的边界

参考实现说明了“可以怎样做”，但它们的存储模型、权限引擎和服务拆分都服务于各自产品。Syncwave 采用其**角色层级、申请状态、权限在服务端每次检查、邀请/转让/禁言语义、持久状态可恢复**的成熟做法；不复制其数据层或把它者功能数量当作本项目范围依据。
