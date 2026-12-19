# Tasks

## 1. 服务目录、入口与边界

- [x] 1.1 按 design 为 Identity/Collaboration/Realtime 建立服务库入口与 `src/bin/{server,gateway,migrate}.rs` 真实骨架，保持现有二进制名；运行 `cargo build --workspace --locked` 并确认三个现有健康入口仍可启动，未出现 `/v1`/`/internal/v1` 业务路由。
- [x] 1.2 创建 `services/files/README.md`、`services/notifications/README.md`、`services/social/README.md` 的 P1 边界说明，确认 workspace 不新增这些 Cargo 成员、无空二进制/空迁移/表。
- [x] 1.3 更新 `syncwave-rust` README、Dockerfile/Compose 与既有 fixture 的入口路径/命令说明，确认 `identity-server`、`collaboration-server`、`realtime-gateway` 旧命令仍可用，新增 `identity-migrate`/`collaboration-migrate` 命令可被发现。

## 2. P1 核心迁移与约束

- [x] 2.1 先注册 Identity 关键约束的故意失败 baseline（重复用户名、非法用户名/资料、非 32 字节 token 哈希、会话时间关系），确认在目标迁移实现前/缺陷 fixture 上真实 PostgreSQL 测试非零失败并保留输出；实现 `0001_identity_init.sql`（users/user_credentials/devices/sessions、字段/外键/唯一/检查/index）后复验全部正向/负向用例。
- [x] 2.2 先注册 Collaboration 关键约束的故意失败 baseline（重复 (room_id,room_seq)/(room_id,sender_id,client_msg_id)、非法 client_msg_id/内容长度/哈希、重复私聊对、同用户多个 active 成员、非法 epoch/role/控制类型/Outbox 状态），确认真实 PostgreSQL 失败；实现 `0001_collaboration_init.sql`（rooms/room_pairs/room_members/messages/room_events/user_control_events/user_sync_counters/outbox_events、字段/外键/唯一/检查/index）后复验全部正向/负向用例。
- [x] 2.3 为 SQLx 开启迁移所需特性并实现 Identity/Collaboration 的显式迁移入口；用真实 migrator 连接从空 schema 迁移并验证全部表/列/约束/索引，第二次重复执行无副作用；确认错误 database/role/URL 非零安全失败且不建表。
- [x] 2.4 检查 `room_seq`/`last_change_seq`/`control_seq`/`membership_epoch`/`acl_version` 分属不同字段，无 `nextval` 冒充提交水位；检查 Outbox 状态、时间字段、claim_generation/租约字段和索引可用于真实 Worker 领取/接管/fencing（不实现 Worker 行为，留给 S4）。

## 3. 迁移/runtime 角色与已有开发卷升级

- [x] 3.1 更新 `postgres-init.sql`、Compose、环境示例和文档，空卷初始化创建独立 migrator 角色与 P1 所需 schema/对象权限；真实连接验证 runtime 的所属表 DML 成功、DDL/建角色/跨库/管理员拒绝，migrator 只能按所属库迁移，Realtime 无业务 PG 配置/权限。
- [x] 3.2 实现并执行本项目已有开发卷的幂等角色/授权补齐脚本：先核对当前角色/对象，再补齐缺失项，不 DROP 表/卷、不修改已有数据、不清理其他项目；验证补齐重复执行无副作用；无法无损完成时保留失败证据并标 blocked，不用清库绕过。
- [x] 3.3 在两个本地开发数据库上执行 Identity/Collaboration 迁移（先 Identity 后 Collaboration），核对迁移后的表/约束/角色权限；验证 S1 服务的健康/真实依赖/退出回归仍通过，runtime 启动不自动执行 DDL 或接受 migrator/管理员 URL。

## 4. 自动化测试、证据与文档

- [x] 4.1 将迁移成功/重复执行、Identity/Collaboration 约束正负例、runtime/migrator/跨库权限拒绝、Outbox 结构、Realtime 无 PG 迁移等检查注册到真实 PostgreSQL 测试入口；确认测试被列出且无必需测试被跳过，故意破坏断言时测试非零失败。
- [x] 4.2 保存 P1-F 证据到 `docs/engineering/evidence/p1/P1-F/<attempt>/`：revision/工作区哈希、环境/版本、迁移命令与退出码、完整/重复执行结果、所有负向 SQL 与原输出、角色/跨库连接结果、已有卷补齐前后数据/对象核对、S1 回归结果；证据不得包含密码/连接串值。
- [x] 4.3 更新服务/部署 README 和 P1 文档中的命令、目录、表所有权、角色、迁移/升级与清理说明；确认不出现已验证的假业务 API/假 Outbox Worker/假 Router，链接和 OpenSpec 工件一致。

## 5. 阶段收尾

- [x] 5.1 运行完整的 `cargo fmt --all -- --check`、`cargo build --workspace --locked`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked` 与真实 PostgreSQL 迁移/角色测试；保存最终命令/退出码证据，确认无未提交的秘密、无清空卷、无 fake 业务路由或 Files/Notifications/Social 可运行服务。
