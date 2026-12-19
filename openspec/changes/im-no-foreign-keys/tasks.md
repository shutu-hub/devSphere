# Tasks

## 1. 基线与冻结

- [x] 1.1 在真实 Identity/Collaboration 开发库记录 10 个外键、`pg_indexes`、主键/UNIQUE/CHECK/部分唯一约束与孤儿检查快照，结果与 [07-schema-perf.md](../../../docs/refactor/wechat-im-parity/research/07-schema-perf.md) 一致；任何非零孤儿先记录并处理。
- [x] 1.2 确认本变更规格/设计与 [im-no-foreign-keys spec](specs/schema-integrity/spec.md) 已冻结，且新迁移不包含任何新 FK、不在 0001 上修改。

## 2. 迁移与 schema

- [x] 2.1 新增 Identity `migrations/0002_remove_foreign_keys.sql`，按真实约束名删除 4 个 FK；在真实 PostgreSQL 上验证从 0001 升级与 fresh 迁移均成功、FK 计数为 0、数据/索引/其余约束未变。
- [x] 2.2 新增 Collaboration `migrations/0002_remove_foreign_keys.sql`，按真实约束名删除 6 个 FK；在真实 PostgreSQL 上验证从 0001 升级与 fresh 迁移均成功、FK 计数为 0、数据/索引/其余约束未变。
- [x] 2.3 更新两服务迁移契约测试的 `_sqlx_migrations` 预期与重复执行/fresh 路径，验证新增迁移记录为第 2 条且幂等路径不重复修改 schema。
- [x] 2.4 更新 schema 契约测试：断言当前无 FK；保留所有既有 PK/UNIQUE/CHECK/部分唯一索引断言；删除/重写依赖外键报错求绿的断言。
- [x] 2.5 审计并更新依赖 `ON DELETE CASCADE` 的认证/房间/消息测试与清理路径为显式依赖顺序；增加迁移前后孤儿检查和至少一组“缺失父关系由服务拒绝”的真实负向测试。

## 3. 真实回归

- [x] 3.1 运行 Identity 真实 PostgreSQL 迁移/认证/会话测试，以及 Collaboration 真实 PostgreSQL 迁移/房间/消息/同步/预算回归；在默认真实网络环境记录结果，不跳过失败。
- [x] 3.2 检查迁移后的 `pg_constraint`/`pg_indexes` 快照、runtime 角色/授权与查询预算没有意外回归；记录本变更没有新增运行时 DML 查询。
- [x] 3.3 检查两服务在应用更新后正常启动、迁移已应用、健康检查/真实业务路径可访问；收集原始命令、退出码、环境与工作树指纹。

## 4. 文档与验收

- [x] 4.1 更新相关 schema/迁移文档与 P1/ID 基线的无外键说明，记录 0001 保留历史 FK 文本但当前 schema 为 0 FK 的门禁口径。
- [ ] 4.2 生成本变更证据报告（含基线、迁移、回归、快照与限制），并由未参与实现的独立验收者复核；未获独立通过前不标记 complete。
- [x] 4.3 确认没有提交、推送、归档、生产部署或对非本项目容器/数据的修改。
