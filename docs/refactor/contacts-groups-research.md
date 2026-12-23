# 同频（Syncwave）联系人与群聊调研

日期：2026-12-16；工作分支：`refactor`；性质：只读调研，不修改参考项目、不运行其构建或测试；对应变更：[g2-contacts-groups](../../openspec/changes/g2-contacts-groups/proposal.md)、[设计](../../openspec/changes/g2-contacts-groups/design.md)。

## 1. 范围与方法

本次调研只回答核心问题：**好友关系、好友申请、单聊好友门禁、群主/管理员/成员角色、邀请与成员生命周期，应该采用哪些成熟模式，哪些不能照搬进 Syncwave 的 Rust + PostgreSQL + Outbox/JetStream + 统一 `/sync` 架构。**

证据分两层：

结论按“可吸收的做法 / 不照搬的复杂度 / Syncwave 的实际选择”整理；Syncwave 的最终契约以 [设计](../../openspec/changes/g2-contacts-groups/design.md) 为准。

## 3. Matrix Synapse

Matrix 的房间成员和权限是由**持久化状态事件**描述的：`m.room.member` 表示 invite/join/leave/ban/knock 等成员状态，`m.room.power_levels` 定义用户等级和邀请/踢人/禁言/发状态事件所需等级。`synapse/event_auth.py` 的 `_is_membership_change_allowed`（约 L465 起）和 `_check_power_levels`（约 L822 起）按操作者/目标等级做鉴权；成员状态变化会进入房间事件流，带 stream ordering，再由同步协议发放给客户端。官方规范入口：[Matrix Client-Server API](https://spec.matrix.org/latest/client-server-api/)。

**可吸收：** 权限和状态变化都是持久事实、每条敏感变更必须鉴权、权限撤销后新事件 fail-closed、通过持久事件流/游标恢复而非信内存。**不照搬：** 联邦和房间 DAG/状态解析；Matrix 的动态 power levels 等价于一个完整的可编程权限系统，Syncwave 当前只需要固定三角色，不应为“灵活”预建权限引擎。Syncwave 继续用 PostgreSQL 本地事务、`acl_version`、现有 Outbox 和统一 `/sync`，不引入 Matrix 的事件图/状态解析。

## 4. Mattermost 与 Rocket.Chat

- Mattermost 有 system/team/channel 多级角色和 channel scheme，channel 内置 `channel_guest`、`channel_user`、`channel_admin` 等角色，成员可带 `SchemeAdmin` 标记；来源：`research/repos/mattermost/server/public/model/role.go`（约 L380-L401）、`server/channels/app/channel.go`（约 L1598 起）。其高级权限文档强调权限应在每次请求时由服务端评估，不能只在同步时判断；来源：[Mattermost Channel permission actions](https://docs.mattermost.com/administration-guide/manage/admin/abac-channel-permission-actions)（访问日期 2026-12-16）。
- Rocket.Chat 同时存在全局角色和 room-scoped 角色（如 owner、moderator、leader）；例如 leader 的授予使用 `roomCanSetLeader` 与 `set-leader` 权限，房间角色由独立接口管理；来源：`research/repos/Rocket.Chat/apps/meteor/client/views/room/hooks/useUserInfoActions/actions/useChangeLeaderAction.ts`（约 L18-L64）及 `roomCanSetLeader` 相关 helper。官方文档入口：[Room Roles](https://docs.rocket.chat/use-rocket.chat/user-guides/rooms/room-roles)。
- Zulip 使用 realm 级角色枚举（owner/administrator/moderator/member/guest，`research/repos/zulip/zerver/models/users.py` 约 L589-L601），并把角色和 stream 级策略分开；这说明“角色层级 + 域内策略”比把所有权限硬编码为字符串更易理解，但 Syncwave 当前只需群内固定角色，不需要组织级权限/自定义角色。

**可吸收：** 角色权限由服务端持久化规则统一判定、权限变更立即影响后续请求、管理员和普通成员权限分层；**不照搬：** Mattermost 的全局/团队/频道多层 scheme 和 ABAC 规则、Rocket.Chat 的可配置全局角色体系。Syncwave 只定义固定的 `owner/admin/member` 权限矩阵，满足核心并避免过早建设管理控制面。

### 4.1 关系模型与其他平台边界

Matrix、Mattermost、Rocket.Chat、Zulip 的核心模型都是房间/频道及成员，没有一等好友申请/好友列表；因此联系人域不能从这些平台直接推导，只能主要参考 关系模型，并对其删除方向、取消/幂等和并发语义做 Syncwave 自己的明确约束。Stoat 的显式关系状态枚举（`None/User/Friend/Outgoing/Incoming/Blocked/BlockedOther`，双端状态同步并返回 `AlreadyFriends`/`AlreadySentRequest` 等领域结果）说明“用明确状态和领域错误处理重复申请”是成熟做法；来源：`research/repos/stoatchat/crates/core/database/src/models/users/model.rs` 约 L129-L145、L648-L704、L707-L785。Syncwave 采用显式申请状态和幂等结果，但不照搬其内嵌用户文档和依赖事件补齐双端关系的写入模型。

## 5. 对 Syncwave 的设计结论

| 设计点 | 成熟模式 | Syncwave 本变更选择 | 理由 |
| --- | --- | --- | --- |
| 单聊好友门禁 |  可配置 `friendVerify` | 本变更总是要求有效好友；群聊仍按成员授权 | 微信核心语义需要好友关系有实际访问含义；避免配置导致测试/生产漂移 |
| 群主转让 |  目标须在群、目标禁言被解除；当前官方文档规定原 owner 成为普通成员 | 目标须为 active 成员；旧 owner 转 member；转让时清除目标单独禁言；先降旧 owner 再升新 owner 满足唯一 owner | 采用当前官方文档与微信式普通成员语义；不采用本地旧版源码的角色继承，也不让旧 owner 留任 admin |
| 联系人同步 |  有版本日志/增量 RPC + 全量快照回退 | 本变更将联系人/申请作为现有 `/sync` 固定轮次的真实分页段（不使用单独版本 RPC），token 版本递增 | 复用 Syncwave 已验证的统一 `/sync`、页预算和 reset 语义，避免第二条同步协议；负载/规模证据不足前不预建联系人 delta 日志 |
| 版本与鉴权 | Matrix 通过持久状态/事件顺序；Mattermost 每次请求服务端检查； 权限判断部分依赖缓存 | `acl_version` 管成员/角色/禁言/全员禁言/状态，`profile_version` 管群资料，`membership_epoch` 管成员周期；权限每次由服务端检查 | 避免把群资料修改误当权限变更；保留 Syncwave 现有 ACL/epoch 与 fail-closed；不引入联邦状态事件图或通用 ACL 引擎 |
| 不照搬 | 参考项目数据库/消息总线、Mongo/Kafka、NeedVerification/黑名单全部功能、组织级 RBAC | 只做本核心切片；Files/Notifications/Social 等后续独立变更 | 防止范围膨胀；保持每项机制有真实消费者和可执行验收 |

### 5.1 明确不纳入本变更的成熟功能

以下功能在成熟系统中存在，但不属于本次“核心关系和群管理”切片，不在实现中预埋空接口：黑名单/举报/反滥用限流；群头像和群文件；群二维码/公开搜索/邀请链接；群入群审批和“任何人可加好友”等群策略；消息编辑、系统提示消息、通知推送、文件媒体、搜索、朋友圈、RTC、登录态持久化。

### 5.2 与官方资料的边界

参考实现说明了“可以怎样做”，但它们的存储模型、权限引擎和服务拆分都服务于各自产品。Syncwave 采用其**角色层级、申请状态、权限在服务端每次检查、邀请/转让/禁言语义、持久状态可恢复**的成熟做法；不复制其数据层或把它者功能数量当作本项目范围依据。
