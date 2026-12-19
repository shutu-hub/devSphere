# Proposal

## Why

用户明确要求目标 IM 表结构**不允许外键**。当前 Identity 与 Collaboration 的 P1 初始 schema 仍包含 10 个数据库外键（Identity 4、Collaboration 6），与这一硬约束冲突；若先把联系人、群、文件等功能迁移叠加上去，后续表结构会继续依赖外键或在两套完整性策略间漂移。现在在功能迁移之前移除现有外键并冻结“由服务事务/测试保证关系完整性”的规则，成本最低、边界最清楚。真实 schema 审计与研究证据见 [07-schema-perf.md](../../../docs/refactor/wechat-im-parity/research/07-schema-perf.md)。

## What Changes

- Identity 新增 forward-only 迁移，删除 `user_credentials`、`devices`、`sessions` 上的 4 个外键。
- Collaboration 新增 forward-only 迁移，删除 `room_pairs`、`room_members`、`messages`、`room_events`、`user_control_events` 上的 6 个外键。
- 保留所有现有数据、主键、UNIQUE、CHECK、部分唯一索引、普通索引和 runtime 授权；不为删外键新增索引或触发器等数据库外键替代机制。
- 通过本变更冻结规范能力：目标业务表不得使用外键，关系完整性由事实 owner 的服务事务、显式清理顺序、服务级负向测试与孤儿检查保证。
- 更新依赖外键报错或 `ON DELETE CASCADE` 的迁移/schema/集成测试，增加迁移前后 `pg_constraint`/`pg_indexes` 与孤儿检查断言。
- 旧 `0001_*` 迁移文件作为已发布历史保留其 `REFERENCES` 文本，不修改；自动门禁以**新增迁移 diff**与迁移后的真实 `pg_constraint` 为准。

本变更不改变公开 API、消息/已读/同步/实时语义，也不引入新的服务或运行时依赖。

## Capabilities

### New Capabilities

- `schema-integrity`: 目标应用表无数据库外键的 schema 规范，以及移除现有外键后由服务层与验收保证关系完整性的要求。

### Modified Capabilities

无。

## Impact

- 代码/数据库：`syncwave-rust/services/identity/migrations/`、`syncwave-rust/services/collaboration/migrations/`，以及两个服务依赖外键语义的测试和清理代码。
- 文档/证据：更新 P1/ID 基线的 schema 关联说明与验收证据；后续联系人/群/文件等功能迁移必须遵守本规范。
- 无 HTTP/WS/Electron/公开契约变更；无新增 Cargo/npm 依赖；运行中的 P1 数据不删除。
- 迁移涉及 `ALTER TABLE ... DROP CONSTRAINT` 的元数据锁，执行时需按真实环境维护窗口/锁监控操作；本变更不包含生产部署。
