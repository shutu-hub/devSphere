# P1-F 核心后端地基执行证据

- 日期：2026-12-16（Asia/Shanghai）；change：`p1-backend-foundation`；范围：服务目录/入口骨架、P1 核心表、迁移/runtime 角色、显式迁移入口与基础真实 PG 测试。
- 分支/HEAD：`refactor` / `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；本轮变更文件大多为未跟踪工作区文件，绑定见本目录 `file-manifest.sha256`。
- 环境：WSL2 Linux 6.18.33.2、Docker 29.8.1、Compose v5.5.1、Rust/Cargo 1.93.0；真实镜像 `postgres:17-alpine`、`redis:7-alpine`、`nats:2.11-alpine`、`rust:1.93.0-slim-bookworm` 均使用已固定 RepoDigest，见 `environment.txt`。项目 `syncwave-s1-20261215` 使用已有真实 PG 卷；未删卷、未清理其他项目。

## 1. 已实现内容

- 服务入口重构：`services/identity`、`services/collaboration`、`services/realtime` 各有 `src/lib.rs` 和 `src/bin/`；`identity-server`/`collaboration-server`/`realtime-gateway` 名称保持；新增 `identity-migrate`/`collaboration-migrate`。`services/files|notifications|social` 只有 README，无 Cargo 包、二进制、迁移或表。
- P1 核心表：Identity `users/user_credentials/devices/sessions`；Collaboration `rooms/room_pairs/room_members/messages/room_events/user_control_events/user_sync_counters/outbox_events`。字段/约束/索引/授权与 `openspec/changes/p1-backend-foundation/design.md` 一致；没有业务 API、WS、Outbox Worker 或 Router 二进制。
- 角色与迁移：新增独立 `syncwave_identity_migrator`/`syncwave_collaboration_migrator`；runtime 只对所属库 P1 表 DML，无 schema CREATE/TEMP/跨库；Realtime 无业务 PG。新增空卷 init 角色脚本与已有卷幂等补齐脚本；迁移显式执行，服务启动不自动 DDL；错误 database/角色/缺 URL 安全非零。
- 真实测试：Identity/Collaboration 约束负向、runtime DDL/跨库拒绝、Outbox/日志结构、迁移正向/重复执行；S1 真实依赖集成与真实 SIGTERM 回归。
- 用户要求“所有接口不做 mock”落实到本阶段：本阶段没有实现业务接口，但骨架、迁移、约束、角色测试全部连接真实 PG/Redis/NATS；后续 S2–S7 的业务接口必须继续使用真实服务实现，禁止 mock/固定成功。本阶段绝不把技术骨架称为业务完成。

## 2. 执行记录与结果

| 检查 | 命令/证据 | 结果 |
|---|---|---|
| 升级前状态 | `pre-upgrade-state.txt` | 原有角色仅 `syncwave_fixture_admin` + 两 runtime；Identity/Collaboration 业务表均为空；现有卷保留 |
| Cargo 锁与构建 | `final-rust-format-build-clippy-tests.txt` | `cargo fmt --all -- --check`、`cargo build --workspace --locked`、默认 workspace 测试、四个 feature 测试目标 `--list` 均 rc=0；新增真实测试都被列出 |
| 包含集成测试目标的 clippy | `clippy-integration.txt` | `cargo clippy --workspace --all-targets --features integration -- -D warnings` rc=0 |
| 故意失败断言基线 | `mutation-baseline-identity.txt` | 临时复制 Identity 约束测试，把非法用户名改为合法输入；真实 PG 测试按预期在约束断言处非零失败（exit 101），临时文件已删除，事务回滚后 `users` 中测试用户计数为 0 |
| 迁移前失败基线 | `pre-migration-identity-schema.txt`、`pre-migration-collaboration-schema.txt` | 在尚未迁移的真实空业务库运行约束测试，两个服务均因 P1 表不存在断言失败（rc=101）；失败不跳过 |
| 已有卷角色补齐 | `role-provisioning-and-privileges.txt` | 幂等补齐脚本重复执行 rc=0；四角色非 DDL/非管理员；runtime schema CREATE=false、TEMP=false、跨库 CONNECT=false；migrator schema CREATE=true；表 owner 分别为 migrator；`_sqlx_migrations` version 1 成功 |
| 迁移正向/重复 | `migrations-first-and-repeat.txt` | Identity/Collaboration 首次迁移均 rc=0；重复执行均 rc=0；表清单与设计一致 |
| 真实约束/权限测试 | `post-migration-tests.txt` | 四个集成测试目标全部通过：Identity schema/migration、Collaboration schema/migration（含真实负向约束、runtime DDL/跨库） |
| 迁移入口错误拒绝 | `migration-invalid-endpoints.txt` | runtime 角色 URL、错误 database、缺 URL 分别 rc=1，输出稳定安全码 `migration_endpoint_mismatch`/`migration_missing_url`，无密码/连接串/驱动错误 |
| 空卷初始化 | `fresh-volume-init.txt` | 仅为本次验证创建的临时 Compose project/volume：init 创建两 runtime、两 migrator、fixture admin；migrator schema CREATE=true；runtime CREATE/TEMP=false；业务表数 0（不自动迁移）；随后只清理本次临时 project/volume |
| S1 真实依赖回归 | `s1-real-dependencies-regression.txt`；初始缺测试环境变量记录 `s1-real-dependencies-initial-missing-env.txt` | 补全真实忽略环境后 5/5 通过（PostgreSQL/Redis/NATS/JetStream）；首次缺少 `NATS_FIXTURE_PASSWORD` 的环境记录保留，不冒充通过 |
| 服务健康/404 | `service-health-and-routes.txt` | 迁移后三服务 ready 均 200/ok，live 200，metrics 可读；`/v1/rooms` 均 404，无假业务接口 |
| S1 退出回归 | `graceful-exit-regression.txt` | 3 轮 × 3 服务真实 SIGTERM：`stop_rc=0`、`exited|0|false`、每轮 20 个在途响应；耗时约 451–828ms |
| 环境 | `environment.txt` | WSL/Docker/Compose/Rust/镜像摘要记录；`git branch=refactor`、HEAD 记录 |

## 3. 实施中发现并修复的问题

1. 新增 SQLx `migrate`/`macros` 特性后 `Cargo.lock` 需要更新；执行一次非 locked 解析更新锁文件，随后 `--locked` 构建/clippy 通过，未伪造锁文件。
2. Windows 下本地 `*.env` 文件的 CRLF 导致 migrator 密码/URL 不一致（真实连接出现 `password authentication failed`）。已将本机忽略的本地 env 文件统一为 LF，并让 `provision-p1-roles.sh` 用去 CR 的方式读取 `.env`；重新补齐角色后，真实 migrator URL 连接与迁移成功。证据：`migration-invalid-endpoints.txt`、`role-provisioning-and-privileges.txt`、`migrations-first-and-repeat.txt`。
3. 本次测试环境文件曾因 PowerShell 数组拼接错误把多行合成一个变量，导致预迁移测试报出错误数据库名；已重写为独立变量行并重跑空库失败基线与迁移后测试。该失败属于测试脚本问题，不作为产品结论，原始失败文件已保留。

## 4. 未验证/边界

- 本阶段没有实现 Identity/Collaboration/Realtime 业务接口，也没有 WS/Outbox Worker/Router；服务入口只提供健康/指标与显式迁移。
- 没有构建或运行 Docker 镜像；Dockerfile 已包含两个 migrate 二进制，但镜像构建属于可选/后续部署范围，不计入本阶段通过。
- 没有实现 Files/Notifications/Social 表或服务；不创建空 Cargo/空表。
- 没有最终独立验收；本轮为 P1-F 实现自测。完整 P1 的最终独立验收在 S7；S2–S7 仍需各自冻结合同和测试。
- 迁移策略为前向版本化、不修改历史迁移；不声称生产回滚/数据迁移/HA。未提交、未推送、未归档。

## 5. 相关入口

- [Change proposal](../../../../../../openspec/changes/p1-backend-foundation/proposal.md)
- [Design](../../../../../../openspec/changes/p1-backend-foundation/design.md)
- [Spec](../../../../../../openspec/changes/p1-backend-foundation/specs/backend-foundation/spec.md)
- [Tasks](../../../../../../openspec/changes/p1-backend-foundation/tasks.md)
- [Rust README](../../../../../../syncwave-rust/README.md)
- [P1 核心验收计划](../../../../p1-core-acceptance-plan.md)
