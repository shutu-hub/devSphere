# im-no-foreign-keys 实现证据报告

日期：2026-12-16；分支：`refactor`；基础 HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（目标工程仍为未提交/未跟踪工作树；本报告不表示 S7/最终独立验收完成）。本次仅自测；独立验收待最终统一复核。

关联：[Phase 0 schema/perf 调研](../../../../../refactor/wechat-im-parity/research/07-schema-perf.md)、[执行计划](../../../../../refactor/wechat-im-parity-plan.md)、[OpenSpec proposal](../../../../../../openspec/changes/im-no-foreign-keys/proposal.md)、[schema-integrity 规格](../../../../../../openspec/changes/im-no-foreign-keys/specs/schema-integrity/spec.md)、[设计](../../../../../../openspec/changes/im-no-foreign-keys/design.md)、[tasks](../../../../../../openspec/changes/im-no-foreign-keys/tasks.md)。

## 1. 结果摘要

- 已新增 Identity `0002_remove_foreign_keys.sql`（4 个 FK）与 Collaboration `0002_remove_foreign_keys.sql`（6 个 FK），在真实 PostgreSQL 上完成既有库升级与 fresh 临时库验证。
- 两库当前 `pg_constraint.contype='f'` 均为 0，`_sqlx_migrations` 为 2 条；`schema-diffs.txt` 证明除 10 个被删除的 FK 外无约束变化，`pg_indexes` 无差异；runtime/migrator 角色仍为非超级、无 CREATEDB/CREATEROLE。
- 迁移前后孤儿/归属一致性检查均为 0（`20261216-baseline/*-orphan-checks.txt`、本目录 `*-orphan-checks.txt`）。
- 真实 PostgreSQL 测试、认证/房间/消息集成、fresh 迁移、HTTP budget、fmt/clippy/workspace 测试全部实际通过；运行中四个服务健康检查均 200。
- 仍未提交/推送/归档/部署；未来新迁移和实际功能表必须继续无 FK。最终独立验收尚未执行。

## 2. 环境与命令

- 主机：Windows 10.0.26300.0；测试在 WSL Ubuntu-22.04 Docker 中执行；Rust 固定镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`（`rustc 1.93.0`、`cargo 1.93.0`），Cargo 缓存/工具链/target named volumes 沿用项目既有卷。
- 服务集成测试网络：`syncwave-s1-20261215_default`（env URL 使用 `postgres`/`redis`/服务名）。各服务只加载该服务自己的运行 env 和 `p1-tests.local.env`；不要把 `identity.local.env` 的 Redis 变量混入 Collaboration。
- 容器命令模板（密码只在本地 env 文件，不写入证据/输出）：

```text
docker run --rm --network syncwave-s1-20261215_default \
  -v /mnt/c/Project/开发项目/devSphere/syncwave-rust:/workspace -w /workspace \
  -v syncwave-s1-cargo-cache:/usr/local/cargo -v syncwave-s1-rustup:/usr/local/rustup \
  -v syncwave-s1-target:/workspace/target -e CARGO_BUILD_JOBS=2 \
  --env-file .env --env-file p1-tests.local.env --env-file identity.local.env \
  --env-file identity.migrate.local.env <rust-image> \
  cargo test -p syncwave-identity --features integration --tests --locked -- --test-threads=1
```

Collaboration 同式加载 `collaboration.local.env` 与 `collaboration.migrate.local.env`；workspace/fmt/clippy 不需要服务网络。`fresh` 临时库测试用同一个工具链、独立临时库 + migrator 角色 URL，并在 finally 中删除临时库和临时 env 文件。

## 3. 基线（迁移前）

完整快照在 [`../20261216-baseline/`](../20261216-baseline/)。

| 项目 | Identity | Collaboration |
| --- | --- | --- |
| 迁移记录 | version 1（`identity init`） | version 1（`collaboration init`） |
| 外键 | 4 个：`devices_user_id_fkey`、`sessions_device_id_fkey`、`sessions_user_id_fkey`、`user_credentials_user_id_fkey` | 6 个：`messages_room_id_fkey`、`room_events_message_id_fkey`、`room_events_room_id_fkey`、`room_members_room_id_fkey`、`room_pairs_room_id_fkey`、`user_control_events_room_id_fkey` |
| 索引数（含迁移表） | 11 | 22 |
| 孤儿/归属检查 | 全部 0 | 全部 0 |
| 业务行数 | users 75 / user_credentials 75 / devices 74 / sessions 74 | rooms 40 / messages 856 / room_events 919 / room_members 916 / room_pairs 6 / user_control_events 756 / user_sync_counters 44 / outbox_events 1980 |

基线文件：`*-constraints.txt`、`*-indexes.txt`、`*-migrations.txt`、`*-row-counts.txt`、`*-orphan-checks.txt`。

## 4. 实现内容

- [`services/identity/migrations/0002_remove_foreign_keys.sql`](../../../../../../syncwave-rust/services/identity/migrations/0002_remove_foreign_keys.sql)
- [`services/collaboration/migrations/0002_remove_foreign_keys.sql`](../../../../../../syncwave-rust/services/collaboration/migrations/0002_remove_foreign_keys.sql)
- 测试更新：Identity/Collaboration `migration_contract.rs` 断言迁移数=2、当前 FK=0 并运行孤儿/归属检查；`schema_contract.rs` 移除依赖 FK 拒绝的断言并加无 FK 检查；Identity `auth_integration.rs` 的清理改为 sessions→devices/credentials→users 显式顺序；Collaboration `room_message_integration.rs` 新增真实缺失房间负向测试（`missing_parent_room_is_rejected_by_service_without_orphan_message`）。
- `0001_*` 保持不改；旧文本中的 `REFERENCES` 是历史。本变更未改任何运行时业务代码、API、协议或依赖。

## 5. 验证结果

| 验证 | 命令/方式 | 结果 | 证据 |
| --- | --- | --- | --- |
| 既有库 Identity 迁移 | `cargo test -p syncwave-identity --features integration --test migration_contract`（真实 PostgreSQL migrator 角色） | 1/1 通过；2 条迁移；FK=0；孤儿=0 | [rust-identity-integration.log](rust-identity-integration.log) |
| 既有库 Collaboration 迁移 | 对应 `syncwave-collaboration` migration_contract | 1/1 通过；2 条迁移；FK=0；孤儿=0 | [rust-collaboration-integration.log](rust-collaboration-integration.log) |
| Fresh Identity 临时库 | migration_contract + 临时库/migrator 授权 | 1/1 通过；随后删除临时库 | [fresh-identity-migration-contract.log](fresh-identity-migration-contract.log) |
| Fresh Collaboration 临时库 | migration_contract + 临时库/migrator 授权 | 1/1 通过；随后删除临时库 | [fresh-collaboration-migration-contract.log](fresh-collaboration-migration-contract.log) |
| Identity 全部真实集成/契约 | `cargo test -p syncwave-identity --features integration --tests --locked -- --test-threads=1` | 11 + 7 + 1 + 1 = 20 passed，0 failed | [rust-identity-integration.log](rust-identity-integration.log) |
| Collaboration 全部真实集成/契约 | 对应 `syncwave-collaboration` 命令 | 10 + 1 + 1 + 7 + 1 = 20 passed，0 failed | [rust-collaboration-integration.log](rust-collaboration-integration.log) |
| Workspace 单元/契约 | `cargo test --workspace --locked` | 55 passed，0 failed | [rust-workspace.log](rust-workspace.log) |
| fmt / clippy | `cargo fmt --all -- --check`；`cargo clippy --workspace --all-targets --features integration --locked -- -D warnings` | 均 exit 0 | [rust-fmt.log](rust-fmt.log)、[rust-clippy.log](rust-clippy.log) |
| Collaboration 真实 HTTP budget | `node --env-file=collaboration.local.env tests/fixture/collaboration_budget.mjs` | exit 0，1/5/10 档 member add/mute/remove 各 100 成功 | [collaboration-budget.log](collaboration-budget.log) |
| Sync/after-change/recall budget | `node tests/fixture/sync_budget.mjs` | exit 0；680 请求，total_errors=0 | [sync-budget.log](sync-budget.log) |
| 运行中服务健康 | `GET /health/ready`（17001–17004） | 4 个均 200 | 见本节命令记录/执行日志 |
| 迁移后 schema/完整性 | 真实 pg_constraint/pg_indexes/孤儿查询 | 当前 FK=0；无索引 diff；仅预期外键约束被删；孤儿全部 0；migration version 2 | [schema-diffs.txt](schema-diffs.txt)、[identity-foreign-keys.txt](identity-foreign-keys.txt)、[collaboration-foreign-keys.txt](collaboration-foreign-keys.txt)、`*-orphan-checks.txt`、`*-row-counts.txt` |

边界：`collaboration-budget.log` 的成员变更档位是在迁移后对运行中服务执行；`sync-budget.log` 的 recall@10 p99 约 51.5ms 属于既有 P1 基线，低于本计划 JSON 硬门槛 <100ms、高于核心目标 50ms；本变更不借此调整任何性能门槛。迁移后行数快照包含集成/budget 测试新增的测试数据，不能与迁移前行数直接作等量比较；迁移 SQL 是纯 DDL（无 DML），索引与其余约束 diff 为证明依据。运行时源代码未变，未重建/重启服务容器；迁移由真实 SQLx migrator 测试执行，随后真实 HTTP 路径与健康检查通过。

环境纠错（非产品失败）：

- 首次 fresh-DB 验证失败于测试脚本拼 DB URL 时误改了用户名，已改为只替换 URL 最后路径段，修正后两服务 fresh 1/1 通过；原始错误日志保留为 `fresh-*-migration-contract-attempt1-env.log`。
- 首次 Collaboration 测试加载了 identity env 的 Redis 变量，被 `config_business_redis_not_allowed` 拒绝；按服务独立 env 重跑后全通过。
- 首次使用 host 网络时 `postgres`/`redis` 服务名无法解析；实际使用项目 compose 网络后通过。首次错误的 WSL `$PWD` 挂载（被外层展开为仓根）也已改为显式绝对路径，无产品影响。

## 6. 限制与未决

1. 本报告是**实现者自测**；`im-no-foreign-keys/tasks.md` 4.2 的独立验收仍未完成。整体计划的最终独立验收将统一复核本变更与后续功能。
2. 本轮未执行 `auth_budget`/`realtime_budget`（本变更不涉及它们的代码/协议；服务真实集成与对应 HTTP budget 已覆盖约束影响）；最终整体性能验收时仍需按计划重新取样。
3. 未来用户删除、跨服务文件/收藏引用等新能力必须在各自设计中给出显式清理/孤儿检查；不能因当前无 FK 而无声依赖不存在的级联。
4. 没有 commit/push/archive；`git status` 显示目标树仍包含大量既有未提交/未跟踪文件，符合用户“最终再审核”的授权方式。
