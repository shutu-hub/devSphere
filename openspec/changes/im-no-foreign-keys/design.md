# Design

## Context

见 [proposal.md](proposal.md) 与 [schema-integrity 规格](specs/schema-integrity/spec.md)。当前真实 schema 审计确认 10 个外键：Identity 4 个（`user_credentials_user_id_fkey`、`devices_user_id_fkey`、`sessions_user_id_fkey`、`sessions_device_id_fkey`），Collaboration 6 个（`room_pairs_room_id_fkey`、`room_members_room_id_fkey`、`messages_room_id_fkey`、`room_events_room_id_fkey`、`room_events_message_id_fkey`、`user_control_events_room_id_fkey`）；位置与约束名见 [07-schema-perf.md](../../../docs/refactor/wechat-im-parity/research/07-schema-perf.md) 第 3.1/4.1 节。`0001_*` 已在 ID 基线上应用；当前 PostgreSQL 是事实源，schema/迁移与权限角色分离。

本变更是用户“不允许外键”硬约束的基线清理，不改变任何公开 API 或业务协议。它必须在联系人/群等新功能迁移之前或同批但明确先执行，后续新表遵守同一规范。

## Goals / Non-Goals

**Goals:**

- 用两条独立 forward-only 迁移精确删除现有 10 个外键，保留数据与全部非外键约束/索引/grant。
- 冻结无外键 schema 规范与服务事实 owner 负责关系完整性的规则。
- 更新所有依赖外键/级联的测试与清理，并用真实 PostgreSQL 升级、fresh、幂等、孤儿检查证明完整性没有被悄悄丢弃。

**Non-Goals:**

- 不新增或修改任何 HTTP/WS/Electron/同步/消息/权限语义；不新增 `delete user` 等业务 API。
- 不新增触发器、影子关系表、通用完整性框架或数据库约束引擎；不新增索引（删除外键不会删除既有索引）。
- 不清理/删除现有开发或测试数据；不修改旧 `0001` 迁移历史；不做生产部署。

## Decisions

### D1. 每个服务一条显式 forward-only 迁移

新增：

```sql
-- services/identity/migrations/0002_remove_foreign_keys.sql
ALTER TABLE user_credentials DROP CONSTRAINT user_credentials_user_id_fkey;
ALTER TABLE devices           DROP CONSTRAINT devices_user_id_fkey;
ALTER TABLE sessions          DROP CONSTRAINT sessions_user_id_fkey;
ALTER TABLE sessions          DROP CONSTRAINT sessions_device_id_fkey;

-- services/collaboration/migrations/0002_remove_foreign_keys.sql
ALTER TABLE room_pairs            DROP CONSTRAINT room_pairs_room_id_fkey;
ALTER TABLE room_members          DROP CONSTRAINT room_members_room_id_fkey;
ALTER TABLE messages              DROP CONSTRAINT messages_room_id_fkey;
ALTER TABLE room_events           DROP CONSTRAINT room_events_room_id_fkey;
ALTER TABLE room_events           DROP CONSTRAINT room_events_message_id_fkey;
ALTER TABLE user_control_events   DROP CONSTRAINT user_control_events_room_id_fkey;
```

不修改 `0001`；不使用 `IF EXISTS`，让缺约束/漂移直接失败；迁移使用 SQLx 迁移事务。当前是预发布开发库，本次不做在线大表迁移，但后续部署应按真实锁监控执行。

**理由：** 直接删除外键不需要重写数据，保留全部其他约束；显式失败比静默忽略差分的 `IF EXISTS` 更适合本项目“失败关闭”。替代方案在 `0001` 上直接改文本会破坏已发布迁移历史和已应用校验，拒绝。

### D2. 不用数据库触发器/影子外键表替代

PostgreSQL 外键不自动为子列创建索引；删除外键不会删除现有索引。我们保留原索引（例如 `devices_user_id_idx`、`sessions_active_user_idx`、`room_pairs` 唯一索引、`room_members_active_pair` 等），不因为“看起来冗余”删除。触发器会把跨服务/锁/隐藏行为重新放回数据库，并增加运维与迁移复杂度，拒绝。

### D3. 完整性归属现有服务事实 owner

| 关系 | owner/服务行为 | 需要显式验证的内容 |
| --- | --- | --- |
| user_credentials/devices/sessions → users | Identity | 注册/设备/会话写入前用户存在且归属正确；更新/撤销只能对当前用户的真实行；受控删除按依赖顺序清理 |
| sessions → devices | Identity | 会话引用的设备存在且属于同一用户（目前外键也不保证 owner 一致；保留/加强服务检查，必要时补孤儿和 owner mismatch 测试） |
| room_pairs/room_members/messages/room_events/user_control_events → rooms/messages | Collaboration | 现有事务锁、active 成员、`room_seq`、消息幂等和可见性校验；锁定/清理顺序满足依赖 |
| 跨服务 ID（用户、文件、收藏、事件） | 对应服务 | 通过带认证/版本的内部 API、Outbox/Inbox/补偿，不建跨服务 FK；失败结果可验证，不依赖 ID 不可猜 |

删除父事实时，Runtime 服务/测试必须按依赖顺序显式清理（例如先删消息/room_events/user_control_events/room_members/room_pairs 再删 rooms；先删 sessions/devices 再删 users）。当前没有公开 user-delete API；本变更不新增。找不到服务级校验的依赖关系必须在实现前查明并补上服务负向测试，不能只依赖“目前调用方不会传错”。

### D4. 更新测试和迁移契约，不改断言求绿

- 迁移契约测试：两服务 `_sqlx_migrations` 预期从 1 条更新为 2 条，并验证重复运行不重复变更。
- schema 契约测试：将“插入孤儿被 FK 拒绝”的断言替换/补充为“当前无 FK、剩余 PK/UNIQUE/CHECK/部分唯一索引仍在、迁移 diff 不含新增 FK”；保留并增加服务级缺失父关系拒绝测试。
- 认证集成测试清理：`DELETE FROM users` 不能靠 CASCADE 清理，改按依赖删 sessions/devices/user_credentials/users 或使用受控 fixture 清理。任何删除数据必须使用明确顺序。
- 增加迁移前后索引/约束快照对比与孤儿计数检查；用真实 PostgreSQL 执行，不用 SQLite/mock。

### D5. 性能与观测

本变更没有新增运行时 DML SQL；只做 DDL 删约束。无需为本变更新增索引。预期查询计划不变，因为 FK 删除不删索引；实现后用 `pg_indexes` 快照和至少现有真实消息/同步/预算回归验证，不向本变更追加性能新指标。迁移记录/命令退出码/锁耗时进入证据。

## Risks / Trade-offs

- **孤儿风险** → 服务写入校验/事务锁 + 服务级负向测试 + 每批迁移孤儿检查；发现孤儿先修复再删除外键。
- **依赖 CASCADE 的测试/清理悄然失真** → 代码审查与测试契约明确禁止依赖 DB 级联；更新清理顺序。
- **未来开发者误加 FK** → 新增迁移 diff 与迁移后 `pg_constraint` 门禁；文档说明 0001 文本是历史，不随意 grep 整个迁移目录断言。
- **删除约束的元数据锁** → 预发布开发库直接执行；未来的部署/大表迁移按维护窗口与锁监控执行。
- **不新增用户删除 API** → 本变更只修 schema/测试；未来用户删除由 Identity 设计显式的跨表清理/跨服务事件，而不是恢复 DB CASCADE。

## Migration Plan

1. 在真实 PostgreSQL 上记录当前 `pg_constraint`（10 个 FK）、`pg_indexes`、主键/唯一/CHECK 快照与孤儿检查；确认结果为 0 或记录且先修复。
2. 停止本变更涉及服务的写入或按维护窗口暂停；分别执行 Identity/Collaboration 新迁移（SQLx migrator），记录真实输出/退出码/锁耗时。
3. 更新服务/测试代码后启动服务，执行迁移契约、schema 契约、真实认证/房间/消息/同步回归；验证当前 FK 计数为 0、索引与非 FK 约束未丢、数据行数保持。
4. 回退策略：本迁移为 forward-only；如必须回退，先停止写入、确认孤儿检查为 0，再通过新的显式迁移重新添加相同外键；不修改已应用迁移文件。生产回退需另行授权。

## Open Questions

无；关键约束和迁移边界已在 Phase 0 审计与用户授权中确定。
