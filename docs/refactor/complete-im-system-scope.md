# 同频（Syncwave）生产级完整 IM 系统目标与范围

日期：2026-12-15；工作分支：`refactor`；性质：目标与范围基线，不代表当前已经实现。

关联文档：[生产级目标架构](production_architecture.md)、[P1 核心消息链路与骨架设计](core-message-skeleton-design.md)、[开源 IM 架构调研](im_architecture_research.md)、[开发规范](../engineering/development-standards.md)、[验收标准](../engineering/acceptance-standard.md)。

精炼实施准则见 [精炼设计提示词](../engineering/lean-design-prompt.md)：正常动作直接执行，恢复按真实失败引入，不以完整平台目标要求每个操作自动重试/同步/补偿。

用户指定Electron Windows桌面首版，React仍是单SPA renderer；按 [桌面合同](../engineering/desktop-ui-design-contract.md)做微信式原创轻盈现代布局。桌面包装不改变服务范围，S1不填fake会话/消息。

## 1. 项目目标

同频 的目标是建设一套可持续演进的生产级 IM 与协作平台，而不是只对现有页面做语言替换。

目标系统应同时满足：

1. **功能完整**：覆盖身份、关系、会话、消息、多端同步、实时送达、文件、通知、搜索、扩展接入、安全治理和运营管理。
2. **生产可用**：具备高并发接入、水平扩展、故障恢复、备份恢复、灰度升级和可观测性。
3. **正确性优先**：消息不丢失、不重复、不越权；断线、重启、重复请求、乱序和节点故障后可恢复。
4. **长期可维护**：服务按业务能力与数据所有权划分，模块有清楚契约，变更通过规格、设计冻结和独立验收。
5. **可扩展**：消息类型、通知渠道、存储、事件总线、搜索、机器人和开放 API 不把核心消息逻辑改散。
6. **工程可信**：开发规范、OpenSpec、测试证据和高标准验收是交付的一部分，不以“能跑起来”代替生产交付。

AI 面试暂不纳入本次重构；后续 AI 助手、机器人和智能能力通过开放平台/插件边界接入，不污染消息权威模型。

## 2. 对标原则

调研 Mattermost、Rocket.Chat、Zulip、Matrix Synapse、OpenIM、Stoat、VoceChat、Tinode 等公开项目后，采用以下原则，而不是按某个产品的服务数量照抄：

- 业务事实必须由数据库或持久日志保存；实时连接只是加速路径。
- 按业务能力拆服务，不按数据表或页面数量拆服务。
- 强事务操作留在同一服务边界内；跨服务用事件、Inbox/Outbox 和补偿，不承诺跨库事务。
- API、WebSocket、消息队列、对象存储、缓存和搜索各自承担清楚的职责。
- 成熟项目多数先保持逻辑核心，再按连接、持久化、推送和事件分发瓶颈拆 Worker；我们保留六类核心服务，但不要求首期所有独立集群一次性上线。
- 客户端多端同步必须是一等协议，不能用“WebSocket 收到过”替代可恢复状态。

## 3. 完整系统能力地图

### 3.1 能力、归属与阶段

| 能力域 | 核心能力 | 目标 owner / 服务 | 目标阶段 |
| --- | --- | --- | --- |
| 身份与访问 | 注册登录、OAuth/SSO、MFA、Token/刷新/撤销、设备、会话、角色与功能权限、组织/租户 | Identity；组织/租户边界由 Identity 与各业务服务共同执行 | G0/G1 |
| 联系人关系 | 好友申请、关系、拉黑、备注、部门/组织关系、联系人和群目录 | Collaboration（Identity 提供用户/组织资料） | G1（P1 只做房间成员/基础关系） |
| 房间与群组 | 私聊、群聊、频道/社区、群成员、角色、邀请/踢人、退群、禁言、解散、房间元数据 | Collaboration | G1 |
| 会话与消息 | 发送、历史、回复、编辑、撤回、删除、转发、提及、表情反应、置顶、系统消息、可扩展消息类型 | Collaboration；消息表达扩展由版本化契约支持 | G1（P1 文本/基础消息类型） |
| 会话状态 | 会话列表、未读/已读、置顶、免打扰、清除/隐藏历史、草稿、会话排序 | Collaboration；草稿归客户端本地状态 | G1（P1 基础列表/已读） |
| 多端同步 | 初始/增量同步、不透明组合游标、离线补拉、多设备、设备管理、游标过期重置、去重/乱序 | Collaboration + Notifications + Realtime 统一协议 | G1 |
| 实时接入与投递 | WebSocket Gateway、心跳、连接租约、Router、节点推送、在线/离线、送达与已读状态、RTC 信令 | Realtime（Router Worker 属于 Realtime）；送达/已读状态由 Collaboration 持久化 | G1（P1 不含 RTC） |
| 文件与媒体 | 上传会话、分片/直传、缩略图、预览、对象存储、引用绑定、下载授权、病毒扫描、保留和清理 | Files + MinIO；资源访问权由业务 owner 决定 | G2（P1 保留边界，不做业务实现） |
| 通知 | 应用内通知、APNs/FCM、邮件、短信、偏好、去重、发送重试、供应商结果、通知未读 | Notifications | G2（P1 保留边界，不做业务实现） |
| 搜索与发现 | 消息/会话/联系人/群搜索、可见性、索引同步、重建；搜索不可阻塞写入 | 首期作为搜索投影模块，规模需要时独立 Search 服务 | G2/G3 |
| 机器人与开放平台 | Bot 身份、Webhook、开放 API、事件订阅、签名校验、限流、权限范围、审计 | 首期 Integration/Open API 模块，后续可独立服务；Bot 身份归 Identity | G2/G3 |
| 信任安全与治理 | 举报、拉黑、内容审核、敏感词/策略、审计、保留期、导出/删除、数据合规 | 首期治理模块与业务服务协作；规模/合规需要时独立 Moderation 服务 | G2/G3（当前不实现） |
| 管理与运营 | 组织/租户管理、用户/群管理、配额、功能开关、运维干预、审计查询、数据修复 | 控制面/Admin API + 各服务管理能力；不成为业务数据库 owner | G2/G3（当前不实现） |
| RTC | 一对一/群组呼叫信令、TURN、SFU/LiveKit 集成、呼叫状态、预约/邀请 | Collaboration 管呼叫业务状态，Realtime 管信令，外部 SFU 管媒体 | G2/G3（当前不实现） |
| 动态/内容社区 | 动态、点赞、评论、可见性、内容流 | Social（现有系统功能） | G2（当前不实现） |
| 平台基础设施 | 入口代理、PostgreSQL、Redis、NATS JetStream/Core NATS、MinIO、观测、CI/CD、灾备 | 平台基础设施，不对应业务服务 | G0/G1 |

“目标阶段”中的 G0 为规范与规格基线，G1 为核心聊天闭环，G2 为完整协作功能，G3 为生产加固，G4 为规模与演进；具体版本时间需产品确认，不把阶段等同于开发周数。

### 3.1.1 当前批准的 P1 核心消息链路范围

本轮先只实现**最标准、最生产级的核心消息链路和可运行项目骨架**：

- Rust workspace 与六类服务目录/边界按职责定义；P1 只有 Identity、Collaboration、Realtime（Gateway + Router）创建可运行服务，只有有业务数据库的 Identity/Collaboration 建实际 migrations，Realtime 不建业务库或迁移。
- React 单 SPA 的登录、会话列表、房间消息、发送/重试、历史/增量同步、连接恢复和基础状态。
- 核心消息不变量：PostgreSQL 事务 + Outbox、提交后 `persisted` ACK、`client_msg_id` 幂等、`room_seq`、统一 `/sync`、JetStream 持久事件、Core NATS 节点瞬时投递、Redis 租约、权限版本。
- P1 不实现 Files、Notifications、Social/动态、搜索、开放平台、信任安全/治理、管理与运营、RTC；这些能力和服务目录保留在设计边界中，后续通过独立 OpenSpec 变更实现。
- 不创建假业务空壳服务或仅返回 success 的接口；未进入当前阶段的模块只保留目录规范/契约文档，不伪装可运行能力。
- P1 正常发送一次提交 ACK、正常 WS 合并展示、已读一次单调更新；总同步 token 仅控制/目录进度，房间内容按需恢复，静默漏投由独立轻量校准处理。Outbox/Inbox/重试只在真实发布/持久消费责任成立时引入，不逐成员复制消息或预建无消费者空表。具体语义以 P1 设计为准。

### 3.2 平台模块边界

目标保留六类核心服务；P1 只创建 Identity、Collaboration、Realtime 的可运行服务和实际 migrations，其余服务按后续阶段建立：

- **Identity**：用户、登录会话、设备、功能权限、组织/租户、全局参数。
- **Collaboration**：好友、房间、成员、消息、会话、已读、消息变更、聊天同步日志、聊天 Outbox、呼叫业务状态。
- **Social**：动态、评论、点赞和内容可见性。
- **Files**：上传元数据、对象生命周期、引用绑定和下载凭证。
- **Notifications**：通知记录、通知偏好、发送任务和渠道适配。
- **Realtime**：WebSocket Gateway、连接租约、Router Worker、在线状态和信令转发。

Search、Moderation、Integration/Open Platform、Admin/Audit 作为清晰的可演进模块，先在 owner 服务或控制面内实现，达到独立扩容、独立合规或独立团队边界后再拆服务。它们不得直接跨库写业务表；需要的数据通过公开 API 或版本化事件投影获得。

### 3.3 核心领域对象与事实归属

| 对象 | 事实所有者 | 说明 |
| --- | --- | --- |
| User / Organization / Session / Device | Identity | 身份和会话；业务服务不直接读写 Identity 表 |
| Friend / Block / Room / Member / Message / Conversation | Collaboration | 关系、成员、消息、会话和聊天已读/未读 |
| Post / Comment / Reaction | Social | 内容事实与可见性判定 |
| File / UploadSession / FileReference | Files | 对象和引用；房间访问权限由业务 owner 授权 |
| Notification / DeliveryTask | Notifications | 通知展示、偏好和发送结果；不等于聊天未读 |
| ConnectionLease / Presence / Route | Realtime / Redis | 派生状态，可重建，不是业务事实 |
| SyncLog / Outbox / Inbox | 各业务服务 | 与本地业务变更同事务维护 |

## 4. 关键不变量

以下不变量优先于局部功能实现：

1. **消息幂等**：相同 `(room_id, sender_id, client_msg_id)` 只能有一条消息；相同键不同内容返回冲突。
2. **持久化语义**：只有 PostgreSQL 事务提交后才能返回 `persisted` ACK；实时、MQ 和接收端状态不影响这个定义。
3. **房间顺序**：`room_seq` 是房间内创建顺序；不把全局 ID、JetStream 序号或消费者完成顺序当作房间顺序。
4. **恢复优先**：实时事件可以丢失、重复或延迟；客户端通过统一同步协议恢复到权威状态。
5. **权限与可见性一致性**：发送、读取、历史、搜索、文件授权、实时出站都检查权限；成员变更使用版本/epoch，撤销不能依赖用户主动清理；成员可见消息下界遵循加入前边界、清除/删除边界和保留 floor，默认不读取加入前历史除非产品显式配置。
6. **服务所有权**：一个业务事实只有一个可写 owner；跨服务不能直连其他服务数据库，也不能共享可变 ORM 实体。
7. **至少一次投递与幂等消费**：Outbox/Inbox 保证可恢复，不承诺跨系统 exactly-once；外部供应商调用单独处理重复和未知结果。
8. **连接与业务分离**：Realtime 不保存权威消息；Redis 故障不能让已提交消息永久不可恢复。
9. **可观察**：任何不可恢复的失败都有记录、告警、重放或人工处置入口。
10. **变更可追溯**：行为变化同步更新 OpenSpec 规格、架构文档、测试和验收证据。
11. **读状态、送达状态和同步进度分离**：用户级 `last_read_seq`（同用户多设备共享）、设备/连接级 delivered ACK、持久同步日志 cursor 是三个独立维度；任何 read_seq/消息队列位置都不能替代 `/sync` 游标。

## 5. 目标架构结论

```text
React + TypeScript + Vite + shadcn/ui + Tailwind
        │
        ▼
入口代理 / 限流 / 统一同步 BFF
        │
        ├─ Identity / Collaboration / Social / Files / Notifications
        │        └─ 各自 PostgreSQL + 迁移 + Outbox + Worker
        └─ Realtime Gateway / Router Worker
                    ├─ Redis 在线租约
                    ├─ NATS JetStream 业务事件
                    └─ Core NATS 节点瞬时投递
```

- 所有自研业务后端和 Worker 使用 Rust；基础设施（PostgreSQL、Redis、NATS、MinIO、监控）使用现成组件。
- NATS JetStream 承担持久业务事件；Core NATS 承担可丢失的节点推送；Redis 只承担缓存、在线租约和路由。
- Realtime Router Worker 负责在线路由；Collaboration 不感知节点和 socket。
- 失败路径以数据库恢复为准，禁止把实时连接当成唯一状态。

## 6. 目标验收定义

高标准验收的细则见 [验收标准](../engineering/acceptance-standard.md)。任何交付若要称为“生产级”，必须满足：

- 业务完整链路有真实入口、真实数据库/依赖和权威终态证据；
- 核心消息链路覆盖重复、乱序、ACK 丢失、重启、权限撤销、离线同步和故障恢复；
- 公开接口至少满足基础多场景复验；核心接口按专项高预算执行，不以单元测试或构建成功代替；
- 前端有真实界面、交互、状态、焦点、响应式、对比度和端到端证据；
- 安全、权限、数据迁移、备份恢复、监控、SLO 和发布回滚有实际验证；
- 由独立执行者验收，结论只能是 `passed / failed / blocked`，自测和通过项不能抵消失败或阻塞。

## 7. 实施阶段

| 阶段 | 目标 | 退出条件 |
| --- | --- | --- |
| G0 规范与规格基线 | 完成调研、完整范围、架构、开发规范、验收标准、OpenSpec 初始化与首批规格 | 文档互链完整；OpenSpec 校验通过；目标/非目标/验收无关键歧义 |
| G1 核心聊天闭环 | Identity、Collaboration、Realtime Gateway/Router、统一同步、Outbox/Inbox、React 聊天原型 | ACK 丢失、重复发送、重启、并发踢人、离线新群/撤回、多端补拉通过 |
| G2 完整协作功能 | 好友/群/频道、文件、通知、动态、搜索投影、管理控制面 | 每个功能有公开契约、数据所有权、UI/API/故障验收和迁移方案 |
| G3 生产加固 | HA、NATS/Redis/PG 故障、观测、安全、容量、备份恢复和发布流程 | 生产级验收门禁与灾备演练通过，独立验收报告通过 |
| G4 规模与演进 | 房间分片/Cell、热点群、搜索/开放平台/治理独立化、SFU/多区域 | 基于压测和业务数据冻结容量路线，不以无依据并发数字作为验收 |

## 8. 当前范围之外或待产品确认

- AI 面试不纳入本次重构；AI 助手/机器人作为开放平台扩展能力，不内嵌到消息核心。
- 跨服务器联邦协议（类似 Matrix federation）暂不纳入首期，架构保留租户/外部集成边界。
- 端到端加密、跨区域多活、自建 SFU、全球 CDN 等如进入范围，必须另行冻结威胁模型、RPO/RTO、成本和验收标准。
- 具体大规模容量数字、SLO 毫秒目标、可用性百分比和 RPO/RTO 在容量实验/产品决策前不虚构；验收必须在发布前冻结可测量的目标。

## 9. 验收基线边界

本文件及关联文档是架构与规范基线，不代表已经生成 Rust/React 服务或完成迁移。任何实现变更必须先经过 OpenSpec 提案、设计与验收计划冻结，再按项目开发规范实施。
