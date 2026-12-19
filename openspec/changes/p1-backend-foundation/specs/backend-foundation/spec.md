# Spec Delta

## Purpose

定义同频 P1 完整核心消息闭环的后端地基：三个核心服务的目录/入口/数据所有权、Identity 与 Collaboration 的 P1 核心表及约束、runtime/migrator 权限隔离、显式迁移与已有开发卷的无损升级。它只建立真实数据与入口骨架，不实现注册、登录、房间、消息、WS、同步或前端业务，也不创建 Files、Notifications、Social 的表或空服务。

## ADDED Requirements

### Requirement: 核心服务目录、入口和数据所有权保持真实

工程 SHALL 为 Identity、Collaboration、Realtime 提供可编译的真实服务库与二进制入口；有业务数据库的 Identity/Collaboration SHALL 提供显式迁移入口；Realtime MUST NOT 有业务数据库或迁移。Files、Notifications、Social 在 P1 只允许保留目录边界说明，MUST NOT 创建 Cargo 包、空二进制、空迁移或数据库表。未实现的业务路由 MUST 明确不存在，不得返回假成功。

#### Scenario: 核心服务按真实入口构建并保留技术健康合同

- **WHEN** 在满足声明工具链的环境执行 Rust workspace 的构建、fmt、clippy 和既有健康/依赖测试
- **THEN** `identity-server`、`collaboration-server`、`realtime-gateway` 以及两个 `migrate` 入口 SHALL 可构建，既有 `/health/live`、`/health/ready`、`/metrics` 和受控退出行为 SHALL 保持，且 SHALL 存在 `/v1`/`/internal/v1` 业务路由的证明为不存在

#### Scenario: 未进入 P1 的服务不伪造运行能力

- **WHEN** 开发者检查 `services/files`、`services/notifications`、`services/social`
- **THEN** 只能看到边界 README，workspace MUST NOT 将它们作为可运行服务，数据库 MUST NOT 出现它们的迁移或表，接口 MUST NOT 提供假 File/Notification/Social 成功

### Requirement: Identity 核心表完整、分离并具有数据库约束

Identity 独立数据库的 P1 迁移 SHALL 创建 `users`、`user_credentials`、`devices`、`sessions`。标识、资料、密码哈希、设备、会话、令牌哈希和会话生命周期字段 MUST 分离保存；密码/令牌原始秘密 MUST NOT 出现在这些表中。数据库约束 SHALL 拒绝非法用户名、空/超长资料、非法凭据/会话哈希长度、会话时间关系错误，以及重复用户名；外键 SHALL 在用户被删除时级联其凭据/设备/会话（P1 不实现删除接口，约束仍需可验证）。

#### Scenario: 空库迁移创建完整 Identity 结构

- **WHEN** 对空 Identity 数据库执行版本化迁移
- **THEN** 四张表、主键、唯一用户名索引、凭据/设备/会话外键、哈希长度和时间/资料约束 SHALL 全部存在，且迁移后可重复执行而不产生额外副作用

#### Scenario: Identity 非法数据被数据库拒绝

- **WHEN** 尝试写入大写/非法用户名、空显示名、超长资料、非 32 字节 token 哈希或时间关系颠倒的会话
- **THEN** 真实 PostgreSQL SHALL 拒绝该写入，失败不得由测试跳过或 mock 掩盖；合法的注册用户/会话形状 SHALL 可写入（具体注册/登录行为仍由 S2 验收）

### Requirement: Collaboration 房间、成员与可见性基础结构完整

Collaboration 独立数据库的 P1 迁移 SHALL 创建 `rooms`、`room_pairs`、`room_members`、`messages`、`room_events`、`user_control_events`、`user_sync_counters`、`outbox_events`。房间类型、私聊对唯一性、成员 epoch、active 成员唯一性、加入可见边界、已读位置、禁言字段和房间 ACL/序号字段 MUST 可验证；所有身份类字段都是不透明 ID，MUST NOT 跨服务物理外键或直接读取 Identity 表。

#### Scenario: Collaboration 房间与成员约束可验证

- **WHEN** 对空 Collaboration 数据库执行迁移并写入 direct/group 房间、私聊对与成员
- **THEN** 房间类型/名称约束、私聊用户对唯一、每用户当前 active 成员唯一、成员 epoch 主键、`last_read_seq >= join_seq`、私聊成员不可变语义所需的字段 SHALL 存在；非法类型/重复私聊对/同一用户同时两个 active 成员关系 SHALL 被真实 PostgreSQL 拒绝

#### Scenario: 成员重入与可见边界字段可用于后续业务

- **WHEN** 同一用户对同一房间保留旧 epoch 并加入新 epoch
- **THEN** 历史成员行与当前 active 行 SHALL 可共存，当前 active 行 MUST 只有一个，旧行 `left_at`/epoch 与加入时的 `join_seq` SHALL 可区分；具体加入/移除/重入事务规则由 S3 验收，不在本阶段伪装通过

### Requirement: 消息、变更日志、控制日志与 Outbox 保持可验证的不变量

P1 迁移 SHALL 为 `messages` 建立 `(room_id,room_seq)` 与 `(room_id,sender_id,client_msg_id)` 唯一约束、原请求指纹、消息版本、撤回 tombstone 字段和内容大小约束；为 `room_events` 建立每房间位置主键与消息版本关联；为 `user_control_events` 建立每用户控制位置主键及 `user_sync_counters`；为 `outbox_events` 建立事件元数据、状态、有界重试/租约/claim generation fencing 字段。`room_seq`、`last_change_seq`、`control_seq`、`membership_epoch` 和 `acl_version` MUST 作为不同字段存在，不能用数据库自增序号冒充提交水位。

#### Scenario: 消息幂等和房间顺序约束在数据库中成立

- **WHEN** 写入两条同 `(room_id,room_seq)` 或同 `(room_id,sender_id,client_msg_id)` 的消息，或写入超长内容/非法 client_msg_id/缺失请求指纹
- **THEN** 真实 PostgreSQL SHALL 拒绝重复或非法写入；合法的同键重放/撤回字段形状 SHALL 可存储（提交后 ACK、撤回写入与权限由 S3/S5 验收）

#### Scenario: 事件/控制/Outbox 结构与恢复/租约合同一致

- **WHEN** 检查 `room_events`、`user_control_events`、`user_sync_counters` 与 `outbox_events` 的结构和约束
- **THEN** 每房间 `(room_id,change_seq)`、每用户 `(user_id,control_seq)` 主键、消息版本、`room.added/removed` 控制类型、Outbox 状态/发布时间/失败时间/租约与 claim generation 字段 SHALL 存在，且非法状态/负数或错误时间关系 SHALL 被数据库拒绝；实际流水线/Worker 行为由 S4/S5 验收

### Requirement: runtime 与 migrator 权限严格分离，Realtime 没有业务数据库

Identity/Collaboration 的 runtime 角色 SHALL 只拥有所属数据库的必需 schema USAGE 与表级 DML；MUST NOT 拥有 CREATE/DDL、建角色、跨库 CONNECT 或管理员能力。迁移 SHALL 通过独立 migrator 角色执行，runtime MUST NOT 接受或使用 migrator/管理员 URL；Realtime MUST NOT 获得业务 PostgreSQL 凭据、迁移或表。已有本项目开发卷的升级 SHALL 只做缺失角色/权限/迁移的幂等补齐，MUST NOT 通过删除卷、清空表、回退已发布迁移或管理员 runtime 合并权限来通过。

#### Scenario: 真实连接验证运行与迁移分权

- **WHEN** 使用 runtime、migrator、管理员及跨库连接分别执行允许/禁止操作
- **THEN** runtime 的所属表 DML SHALL 成功、DDL/建角色/跨库 SHALL 被拒绝；migrator SHALL 能对所属库迁移且不能替代 runtime 被服务接受；Realtime 配置缺失业务 PG 时 SHALL 按合同启动/报告，不得偷偷连接业务库

#### Scenario: 已有开发卷无损补齐

- **WHEN** 在保留原有角色、数据库和数据的本项目开发卷上执行角色/授权补齐和迁移
- **THEN** 既有数据行/对象 MUST 保留，缺失角色/权限/迁移 SHALL 可重复补齐且无破坏性 DROP/清卷；无法在不丢失数据的前提下完成时必须 SHALL 返回明确失败/blocked，不得自动重置数据库

### Requirement: 迁移显式执行、可重复且安全

数据库变更 SHALL 通过服务各自的版本化迁移入口执行，MUST NOT 在服务器启动时自动 DDL。迁移入口 SHALL 校验迁移 URL 的 scheme、数据库、独立 migrator 角色和禁止宽泛 query 覆盖；错误 SHALL 安全退出且诊断 MUST NOT 泄露密码、连接串或原始 driver 错误。迁移文件一旦冻结 MUST 只追加，不得通过修改历史迁移绕过约束；重复运行 SHALL 是无副作用的 no-op。

#### Scenario: 迁移成功与重复执行

- **WHEN** 分别使用正确的 Identity/Collaboration migrator 配置执行迁移两次
- **THEN** 第一次 SHALL 从空 schema 建立 P1 表，第二次 SHALL 成功完成且不重复建表/重复改写；错误数据库/角色/URL SHALL 非零安全失败且不创建任何表

#### Scenario: 运行入口不自动迁移

- **WHEN** 在未迁移或迁移失败的数据库上启动服务 runtime
- **THEN** 服务 MUST NOT 以 runtime 身份自动建表/DDL，SHALL 按现有配置/健康/启动合同表现；业务端点缺失不会伪装成迁移成功

### Requirement: 基础测试、失败基线与证据保持真实

P1 基础约束/迁移/权限 SHALL 有真实 PostgreSQL 测试和故意失败的规则 baseline；所有必需检查 MUST 注册到可发现的测试入口，失败非零。测试 MUST NOT 以 SQLite、内存替身、跳过真实角色/迁移或只检查退出码替代；证据 SHALL 记录 revision、环境、迁移命令/退出、表/约束/角色结果、原始负向输出及 S1 回归，且不包含凭据值。

#### Scenario: 关键约束失败能够被测试检出

- **WHEN** 针对重复用户名/消息、非法成员 active 关系、Outbox 非法状态、runtime DDL/跨库等构造负向输入
- **THEN** 测试 SHALL 非零失败/断言具体原因，合法输入复验 SHALL 成功；不能通过删除断言或跳过测试求绿

#### Scenario: 留出 S2–S7 未实现边界

- **WHEN** 检查本阶段证据和路由/二进制
- **THEN** 只能证明目录、迁移、约束、角色和骨架，MUST NOT 宣称身份/房间/消息/WS/同步/React 已实现或 P1 已通过；后续各阶段由自己的 OpenSpec、Apply 授权和验收证据进入
