# Spec Delta

## Purpose

定义 Syncwave 目标业务数据库的无外键规范，并保证移除现有外键后数据与其他约束不受损、关系完整性仍由明确的服务行为与可执行验收保证。

## ADDED Requirements

### Requirement: 目标应用表不得定义数据库外键
系统 SHALL NOT 在 Identity、Collaboration、Files 等目标应用表的 PostgreSQL schema 中定义外键约束（`FOREIGN KEY`/`REFERENCES`）；所有实体间关系 SHALL 以 ID 事实、服务层事务校验、必要的唯一/CHECK/部分唯一约束和可执行测试维护。跨服务引用 SHALL NOT 用数据库外键或跨库 JOIN 表达；历史迁移文件可保留已发布的外键文本作为不可变历史，但迁移完成后的当前 schema 和任何新增/修改迁移 SHALL NOT 新增或保留外键。

#### Scenario: 全新数据库迁移后没有外键
- **WHEN** 在全新 PostgreSQL 数据库上分别执行 Identity 与 Collaboration 的全部迁移
- **THEN** 两个业务 schema 中 `pg_constraint.contype = 'f'` 的约束数为 0，新增迁移不包含新外键，且所有预期的数据表、唯一/部分唯一/CHECK 约束和索引存在

#### Scenario: 已有数据库升级后没有外键
- **WHEN** 从已应用 `0001` 的真实开发/测试数据库升级到本变更迁移
- **THEN** 10 个既有外键被移除，业务行数、主键/唯一/CHECK/部分唯一/普通索引和 runtime 授权保持不变；迁移过程中没有数据丢失

#### Scenario: 未来迁移试图加入外键
- **WHEN** 后续变更的新迁移声明 `FOREIGN KEY` 或 `REFERENCES`
- **THEN** schema/迁移契约检查失败，该迁移不得作为符合本项目规范的验收通过

### Requirement: 移除现有外键不得破坏其他完整性或依赖行为
系统 SHALL 通过各服务独立、forward-only 的显式迁移删除现有外键，使用真实约束名，不得用 `IF EXISTS` 掩盖约束漂移；SHALL 保留所有既有主键、UNIQUE、CHECK、部分唯一索引、普通索引、数据与 grant。系统 SHALL NOT 用触发器、伪外键表或其他数据库机制替代外键。依赖外键拒绝缺失父行或 `ON DELETE CASCADE` 的测试、清理路径 SHALL 改为服务级校验/显式依赖清理，不能通过放宽断言或跳过真实数据库测试求绿。

#### Scenario: 迁移失败或约束不匹配时失败关闭
- **WHEN** 目标数据库缺少预期约束、存在非零孤儿行或迁移执行中出现数据库错误
- **THEN** 迁移失败并回滚该迁移事务，不留下部分删约束的 schema；报告真实错误，不自动补造约束或掩盖差分

#### Scenario: 保留原索引与约束
- **WHEN** 对比执行本迁移前后的 `pg_indexes` 和主键/唯一/CHECK/部分唯一约束快照
- **THEN** 除明确删除的 10 个外键外，不存在非预期索引/约束丢失或新增；运行时不因外键移除而丢失既有查询索引

### Requirement: 关系完整性由 owner 服务与真实测试显式保证
每个业务事实的 owner 服务 SHALL 在本地事务内校验其写入所依赖的关系存在性与归属（缺失父行、错误房间、非成员/已移除成员、跨用户引用等情况必须失败关闭）；依赖父行删除 SHALL 由 owner 拒绝或按依赖顺序显式清理，不得依赖数据库级联。系统 SHALL 提供可重复的孤儿检查与服务级负向测试，并 SHALL 在迁移前后验证孤儿计数为零；测试不可通过直接写库构造合法业务事实来绕过服务校验。

#### Scenario: 不存在的父关系不能被服务写入
- **WHEN** 真实 HTTP/服务调用尝试为不存在的用户创建设备/会话、为不存在的房间创建成员/消息，或引用不存在的已验证对象
- **THEN** 服务返回稳定错误且数据库不新增半条依赖行；不会因外键已删除而把缺失关系当作成功

#### Scenario: 删除父事实使用显式依赖清理
- **WHEN** 测试或受控清理需要删除用户、设备、会话、房间或消息时
- **THEN** 清理顺序覆盖所有依赖行且孤儿检查为 0；不存在仅因 `ON DELETE CASCADE` 被移除而误认为业务清理成功的路径

#### Scenario: 跨服务引用依靠契约而非数据库外键
- **WHEN** Collaboration 引用 Identity 用户或 Files 文件 ID，或 Files 处理 Collaboration 的引用
- **THEN** 双方通过版本化服务契约验证授权/存在性并记录可验证的失败结果，不使用跨库外键或跨库 JOIN；缺失/撤销的引用不会因 ID 可猜被视为有效

### Requirement: 本变更提供可验证的迁移与回归证据
系统 SHALL 在真实 PostgreSQL 上分别验证既有数据库升级与全新数据库迁移、迁移重复执行/已应用幂等路径、相关服务的认证/房间/消息测试及索引/约束快照；证据 SHALL 绑定当前工作树、环境、迁移版本和命令结果。未完成真实迁移与回归前，不得因外键文本被删除、静态 grep 通过或 mock 测试通过而宣称完成。

#### Scenario: 幂等迁移路径不重复修改 schema
- **WHEN** 对已应用本迁移的数据库再次运行 migrator
- **THEN** 不重复执行或破坏约束，迁移记录与当前 schema 一致，服务仍可通过真实连接启动/测试

#### Scenario: 真实测试与孤儿检查通过
- **WHEN** 运行 Identity 与 Collaboration 的真实 PostgreSQL 集成测试、schema/migration 契约测试及对应预算/回归测试
- **THEN** 测试使用真实数据库和迁移后的 schema；迁移前后的孤儿检查结果为 0，原消息/同步/权限关键链路仍通过，失败没有被跳过或伪装成通过
