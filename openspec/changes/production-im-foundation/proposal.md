# Production IM Foundation

## Why

同频 目前仍是遗留 Java + Vue 系统。目标架构需要保留持久化、权限和恢复的不变量，同时避免把普通稳定操作包装成自动重试、同步和补偿任务；本变更以第一性原理收敛规划基线，用明确合同和真实验收要求管理后续实施。

本变更服务于 [完整 IM 系统目标](../../../docs/refactor/complete-im-system-scope.md)；详细架构与调研基线见 [生产级目标架构](../../../docs/refactor/production_architecture.md)、[开源 IM 调研](../../../docs/refactor/im_architecture_research.md) 和 [逐项目深度分析](../../../docs/refactor/im_projects_deep_dive.md)。

## What Changes

- 确定完整 IM 平台能力地图：身份、联系人、群组/会话、消息、多端同步、实时投递、文件、通知、搜索、开放平台、治理、管理运营、RTC、动态与基础设施。
- 保留 Identity、Collaboration、Social、Files、Notifications、Realtime 六类核心服务边界；Realtime 内分 Gateway 与 Router Worker；Search、Moderation、Integration/Admin 作为可演进模块。
- 新增可复用精炼设计提示词并同步开发/验收规则：普通查询/命令/已读一次执行，正常 WS 合并展示；只为真实失败与持久责任引入恢复，不预建通用引擎/空表/第二 store。
- 冻结消息核心不变量：PostgreSQL 本地事务提交后才返回 `persisted` ACK；客户端消息幂等；房间内 `room_seq`；Outbox/Inbox；JetStream 持久事件与 Core NATS 瞬时投递分离。
- 收敛多端同步合同：总 token 控制/目录进度与房间内容进度独立，完整稳定分页/成员版本合并、既有消息入口变更读取和 reset；真实不可检测漏投有独立轻量校准，不每条消息同步。P1 只对接 Collaboration，Notifications 在后续能力进入后才聚合。
- 冻结权限与实时边界：成员/权限版本贯穿发送、路由、Gateway 过滤与同步；禁止向已撤销权限的连接投递内容；Redis 只是派生状态。
- 采用高标准开发规范与独立验收：OpenSpec、设计冻结、真实链路、核心接口专项预算、故障注入、前端真实交互与对比度门禁；验收结论严格区分 `passed / failed / blocked`。
- 建立分阶段路线：G0 规范与规格基线、G1 核心聊天闭环、G2 完整协作功能、G3 生产加固、G4 规模与演进。不在此变更中实现 Rust/React 服务或数据迁移。
- 当前 tasks 只计文档修订/校验/独立复核，后续实现路线不计本 change 完成门禁、不授予 Apply。产品/窗口/预算与受影响 schema 在对应实现 change 前明确，完整生产门禁在切换前完成。

## Capabilities

### New Capabilities

- `im-platform`: 定义完整 IM 的唯一 owner、正常操作和按需恢复边界、持久 ACK/幂等、同步/实时授权与生产门禁；本轮只修订该规划 delta，不把目标契约当成已实现能力。

### Modified Capabilities

无既有规格。

## Impact

- 新增并更新架构、工程规范、`AGENTS.md`、OpenSpec 配置与规划文档；不修改遗留 Java/Vue 业务源码、数据库或部署。
- 后续实现将影响 Rust/React 工程结构、API/事件/WS 契约、PostgreSQL/Redis/NATS JetStream/MinIO 部署与验收流程。
- 兼容性：现有遗留系统继续作为迁移基线；切换必须按阶段和数据迁移计划进行，不能默认双写或跨库访问。
