# Proposal

## Why

S1 已交付健康入口、真实依赖基线与 Electron 安全桌面壳；用户随后确认下一目标是 **P1 完整核心消息闭环（S2–S7，含真实聊天桌面页）**，并先建立 P1 核心数据库表、整理各服务目录和后端骨架。当前三个服务只有健康入口，没有服务级模块结构、数据库迁移、迁移角色或业务表；若直接开始身份和消息实现，后续 change 会各自发明表结构、权限与入口，破坏 P1 的统一数据契约和验收边界。

本 change 是 P1 的第一交付块（`p1-backend-foundation`）：先把服务/数据所有权、P1 核心表、迁移权限和后端入口骨架固定下来，后续 Identity、Collaboration、Realtime、同步恢复与桌面聊天分别以自己的 change 冻结业务合同与测试。

## What Changes

- 统一服务目录与入口职责：Identity、Collaboration、Realtime 建立可编译的真实服务骨架（库入口、`server` 入口及需要数据库服务的 `migrate` 入口）；Files、Notifications、Social 只建立目录边界 README，不创建 Cargo 包、空二进制、空表或空接口。

- 新增 P1 核心数据库迁移：
  - Identity：`users`、`user_credentials`、`devices`、`sessions`；
  - Collaboration：`rooms`、`room_pairs`、`room_members`、`messages`、`room_events`、`user_control_events`、`user_sync_counters`、`outbox_events`；
  - 表归属、ID/时间/序号/幂等/可见性/版本约束、索引与服务权限在 [design](design.md) 冻结。

- 增加独立的数据库迁移角色和迁移执行入口，保持 runtime 角色只做 DML、不能 DDL/跨库、Realtime 没有业务库或迁移；为已有本地开发卷提供不删卷的角色补齐方式。

- 将当前 `main.rs` 健康入口整理为服务库入口加 `server` 二进制，并新增 Identity/Collaboration 的 `migrate` 二进制；仍只提供技术健康入口，不创建假业务 API、Outbox Worker 或 Router 二进制；这些入口在其真实消费者进入 S4 时再创建。

- 更新服务 README、开发依赖/角色说明和基础迁移/约束测试入口；整理详细 P1 目标与验收为 [P1 核心验收计划](../../../docs/engineering/p1-core-acceptance-plan.md)。

## Capabilities

### New Capabilities

- `backend-foundation`: 定义 P1 服务目录与模块边界、身份与协作核心数据库表/迁移、迁移与 runtime 角色隔离、数据库服务迁移入口和技术骨架装配；不实现业务端点。

### Modified Capabilities

无。本项目尚未建立 `openspec/specs` 主规格；本 change 新建上述 capability delta。`p1-project-skeleton` 已记录 19/19 完成并通过其独立验收；本 change 不修改其 S1 行为合同，只在其后新增 P1 基础。

## Impact

- 受影响代码：`syncwave-rust/{Cargo.toml,crates/platform,services/identity,services/collaboration,services/realtime,deploy,README.md,tests}`；新增迁移、迁移配置/角色、服务库/二进制入口及测试。不会修改 `syncwave-web`、遗留 Java/Vue、现有 S1 健康响应合同或已完成的 S1 证据。
- 受影响运行环境：开发 PostgreSQL 将新增迁移角色、P1 核心表及 runtime 表级权限；已有卷不删除、不回滚、不清空；新增的迁移凭据不得进入 runtime 配置、日志、响应或证据。
- 不包含：Identity/Collaboration 业务 API、WS/Outbox Worker/Router、Redis 业务状态、NATS 业务 stream/consumer、Files/Notifications/Social 表或服务、前端聊天页面、生产部署/HA/签名/归档。这些分别由后续 change 按 [P1执行计划](../../../docs/refactor/p1-execution-plan.md) 与 [P1核心验收计划](../../../docs/engineering/p1-core-acceptance-plan.md) 冻结和验收。
- 当前只形成规划与验收，不授权 Apply；实施前仍需用户明确请求，并在实施时保持遗留工程和现有数据不变。
