# Design

## Context

见 [proposal](proposal.md) 的动机与范围。当前 S1 已创建 `syncwave-rust/` 三个健康入口、`crates/platform` 的配置/健康/生命周期、开发 Compose 的 PostgreSQL/Redis/NATS，以及两个 runtime 数据库角色 `syncwave_identity_runtime`/`syncwave_collaboration_runtime`；还没有服务级业务模块、迁移、迁移角色或业务表。既有 `postgres-init.sql` 只初始化数据库与 runtime 角色，`syncwave-rust/Cargo.toml` 的 `sqlx` 尚未启用迁移特性。

用户已确认本轮为 P1 完整核心闭环并以 P1 核心表为先，见 [P1 核心验收计划](../../../docs/engineering/p1-core-acceptance-plan.md)。本 design 只定义 `p1-backend-foundation` 的数据模型、权限、迁移与骨架；S2–S7 的业务合同分别在自己的 change 冻结。

## Goals / Non-Goals

**Goals:** 固定服务/目录职责；一次性冻结并创建 P1 Identity/Collaboration 核心表、约束和索引；建立 runtime/migrator 分权、可重复执行的迁移入口和对已有开发卷的无损升级方式；保持现有健康/退出合同并提供后续可扩展的服务库入口/二进制入口；为关键约束和角色隔离提供真实 PostgreSQL 失败基线。

**Non-Goals:** 不实现注册/登录/房间/消息/成员/已读/WS/Outbox Worker/Router/前端聊天；不创建 Files/Notifications/Social 的 Cargo 包、空二进制、空表或假 API；不建无消费者的 Inbox；不做通用重试/同步/事务/幂等框架；不做生产部署、HA/容量、正式签名或归档。P1 核心表的业务语义见验收计划，具体端点/协议由后续 change 冻结。

## Decisions

### 1. 目录与职责：只建真实骨架

在现有 workspace 内增加以下真实文件；没有真实职责的目录不预先创建空文件。

```text
syncwave-rust/
  Cargo.toml / Cargo.lock / rust-toolchain.toml / README.md
  crates/platform/                  # 既有技术基础；只加入真实迁移/配置所需的共享能力
  services/identity/
    Cargo.toml / README.md
    migrations/0001_identity_init.sql
    src/lib.rs                      # 服务库入口（装配/边界），不复制平台能力
    src/bin/server.rs               # identity-server，现有健康/生命周期入口
    src/bin/migrate.rs              # identity-migrate，显式迁移执行
  services/collaboration/
    Cargo.toml / README.md
    migrations/0001_collaboration_init.sql
    src/lib.rs
    src/bin/server.rs               # collaboration-server
    src/bin/migrate.rs              # collaboration-migrate
  services/realtime/
    Cargo.toml / README.md
    src/lib.rs
    src/bin/gateway.rs              # realtime-gateway，无业务迁移
  services/files/README.md           # 仅边界说明；P1 不建 Cargo/二进制/表
  services/notifications/README.md
  services/social/README.md
  deploy/compose/                    # 既有；补迁移角色/已有卷升级脚本
  tests/fixture/                     # 既有 + P1 迁移/约束/角色夹具
```

- 现有二进制名保持不变（`identity-server`、`collaboration-server`、`realtime-gateway`），只把入口移到 `src/bin/` 以便库入口和迁移入口共存；S1 的 Compose、测试夹具、README 命令同步更新。`identity-migrate`/`collaboration-migrate` 是新二进制。
- `services/<core>/src/{domain,application,adapters}`、`contracts`、`clients`、`testkit` 及 `outbox`/`router` 二进制不在本 change 创建；S2/S3/S4 出现真实 DTO、内部调用或消费者时再建。这是防止空层/空行为，而不是推迟已冻结的 P1 目标。
- Realtime 仍无业务数据库或迁移；S4 才增加 `router` 入口。Platform 继续拥有配置、日志、健康、生命周期和真实依赖探针；服务库/二进制入口只做装配，不把所有逻辑塞入 `main.rs`。
- **替代方案**：一次创建六套空服务/空模块更“整齐”，但没有消费者、运行验证和真实职责，违反项目无假服务规则；不采用。

### 2. ID、时间与命名

- 业务实体 ID 使用应用生成的 UUIDv7，PostgreSQL 类型 `uuid`；API JSON 输出字符串。跨服务不建物理外键，Identity 的 user/device ID 在 Collaboration 只作为不透明 UUID；不在 P1 恢复旧 bigint 自增/分片编号。
- 时间使用 `timestamptz`/UTC，API 用带时区 ISO 8601；表列统一 `created_at`、`updated_at`/`occurred_at`/`joined_at`/`left_at` 等语义明确的名称。
- 房间创建序号 `rooms.last_seq`、房间变更位置 `rooms.last_change_seq`、用户控制位置 `user_sync_counters.last_control_seq`、成员生命周期 `room_members.membership_epoch` 是不同量，禁止互相替代或用数据库 `nextval` 最大值作为提交水位。`room_seq` 在锁定房间行后从 `last_seq+1` 分配并随消息/日志/Outbox 同事务提交。
- 应用使用 `uuid` crate 的 v7 能力（在第一次真实生成 UUIDv7 的业务 change 开启并验证）；本 change 不引入第二套 ID 库。

### 3. Identity 表

全部位于 `syncwave_identity`，由 `0001_identity_init.sql` 创建；以下字段均为具体设计基线。

**`users`**

| 列 | 类型/约束 |
|---|---|
| `id` | `uuid PRIMARY KEY`，应用生成 UUIDv7 |
| `username` | `text NOT NULL`；应用规范化小写；`CHECK (username = lower(username) AND username ~ '^[a-z0-9_]{3,32}$')`；唯一索引 `(username)` |
| `display_name` | `text NOT NULL`；`CHECK (char_length(display_name) BETWEEN 1 AND 60)` |
| `bio` | `text NOT NULL DEFAULT ''`；`CHECK (char_length(bio) <= 280)` |
| `avatar_url` | `text NULL`；`CHECK (avatar_url IS NULL OR char_length(avatar_url) <= 512)` |
| `created_at` / `updated_at` | `timestamptz NOT NULL DEFAULT now()` |

证据：重复用户名必须被唯一索引拒绝；非法用户名/空显示名被约束拒绝；不存密码哈希在 `users`。

**`user_credentials`**

| 列 | 类型/约束 |
|---|---|
| `user_id` | `uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE` |
| `password_hash` | `text NOT NULL`；Argon2id 编码字符串，长度约束 20..1024，不存明文/可逆加密 |
| `password_algorithm` | `text NOT NULL DEFAULT 'argon2id'`；`CHECK (password_algorithm IN ('argon2id'))` |
| `created_at` / `updated_at` | `timestamptz NOT NULL DEFAULT now()` |

**`devices`**

| 列 | 类型/约束 |
|---|---|
| `id` | `uuid PRIMARY KEY` |
| `user_id` | `uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE` |
| `name` / `platform` | `text NOT NULL DEFAULT ''`；`CHECK (char_length(name) <= 80 AND char_length(platform) <= 32)` |
| `created_at` / `last_seen_at` | `timestamptz NOT NULL DEFAULT now()` |

索引：`devices(user_id)`。P1 每次登录创建新的设备记录（可带客户端提供的名称/平台），不做客户端硬件指纹/设备列表/远端踢设备；设备是会话绑定范围，不把设备名当身份证明。

**`sessions`**

| 列 | 类型/约束 |
|---|---|
| `id` | `uuid PRIMARY KEY`；令牌的会话定位部分，客户端无法用其伪造身份 |
| `user_id` | `uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE` |
| `device_id` | `uuid NOT NULL REFERENCES devices(id) ON DELETE CASCADE` |
| `access_token_hash` | `bytea NOT NULL`；仅存 SHA-256 32 字节 |
| `refresh_token_hash` | `bytea NOT NULL`；仅存 SHA-256 32 字节 |
| `previous_refresh_token_hash` | `bytea NULL`；轮换后保留上一代哈希用于重放检测 |
| `refresh_generation` | `bigint NOT NULL DEFAULT 0`；每次成功 refresh 加一 |
| `access_expires_at` / `refresh_expires_at` | `timestamptz NOT NULL`；refresh 为绝对生命周期 |
| `created_at` / `last_seen_at` | `timestamptz NOT NULL DEFAULT now()` |
| `revoked_at` / `revoked_reason` | `timestamptz NULL` / `text NULL`；reason 长度 1..64 |

约束：两个当前 token 哈希和可选的历史哈希均 `octet_length = 32`；`access_expires_at > created_at`、`refresh_expires_at > created_at`；`access_expires_at <= refresh_expires_at`。索引：`(user_id) WHERE revoked_at IS NULL`、`(device_id)`。

令牌语义（S2 实现/验收，本表只存哈希）：

- access/refresh 均为高熵 opaque 字符串，客户端不解析 JWT claims；P1 采用带版本、会话定位段和秘密段的非 JWT 格式（如 `sw1.<session_uuid>.<secret>`），服务端仍查 `sessions` 并比较哈希/范围；具体编码在 S2 契约测试固定。
- 登录生成设备、session、access/refresh secret，仅返回一次原始 token；服务端只存 SHA-256；refresh 每次成功轮换，旧 refresh 哈希移到 `previous_refresh_token_hash`，`refresh_generation+1`；对同一 session 提交不匹配当前/上一代 refresh 的令牌时撤销 session（重放检测），不提供旧 token 宽限。
- access TTL 15 分钟；refresh 绝对 TTL 30 天，不随轮换滑动；过期/撤销后要求重新认证。HTTP 验证缓存最多 5 秒；WS 撤销发现窗口最多 30 秒；本阶段不冻结网络 header/缓存实现，留给 S2 合同。
- `sessions.verify` 必须验证 database 匹配、session 未撤销、token 哈希匹配、TTL 与 user/device 绑定；不返回完整 token/密码哈希。WS ticket 不建表，S2 使用 Redis TTL + 原子消费。

**Identity 不建**：角色/组织/租户、邮箱/手机验证、OAuth/SSO/MFA、密码重置、审计表、Outbox；这些不在 P1 范围。`users` 不存 secret。

### 4. Collaboration 表

全部位于 `syncwave_collaboration`，由 `0001_collaboration_init.sql` 创建；不引用 Identity 数据库或用户表。

**`rooms`**

| 列 | 类型/约束 |
|---|---|
| `id` | `uuid PRIMARY KEY` |
| `type` | `text NOT NULL CHECK (type IN ('direct','group'))` |
| `name` | `text NULL`；`CHECK ((type='direct' AND name IS NULL) OR (type='group' AND name IS NOT NULL AND char_length(name) BETWEEN 1 AND 60))` |
| `created_by` | `uuid NOT NULL` |
| `last_seq` | `bigint NOT NULL DEFAULT 0 CHECK (last_seq >= 0)` |
| `last_change_seq` | `bigint NOT NULL DEFAULT 0 CHECK (last_change_seq >= 0)` |
| `acl_version` | `bigint NOT NULL DEFAULT 1 CHECK (acl_version >= 1)` |
| `last_activity_at` | `timestamptz NOT NULL DEFAULT now()` |
| `created_at` | `timestamptz NOT NULL DEFAULT now()` |

`last_seq` 只随新消息（room_seq）增长；`last_change_seq` 只随 room_events 写入增长；`acl_version` 只随成员/权限变化增长。房间摘要的最近消息由 `last_seq` 对应 `messages.room_seq` 读取，不复制 per-member 消息行。索引：`rooms(last_activity_at DESC, id)`（列表/清理）、其余按阶段查询验收补充。

**`room_pairs`**

- 用于私聊对唯一性（参考旧 `room_friend`，但不复制 `room_key` 拼串）：`room_id uuid PRIMARY KEY REFERENCES rooms(id) ON DELETE RESTRICT`、`user_low uuid NOT NULL`、`user_high uuid NOT NULL`、`created_at timestamptz NOT NULL DEFAULT now()`、`CHECK (user_low < user_high)`、`UNIQUE(user_low,user_high)`。
- Direct room 必须同时写 room_pairs 和恰两条 active room_members；重复用户对返回已有房间；P1 direct 成员不可增删。重复/缺失由事务测试验证，不依赖名称。

**`room_members`**

| 列 | 类型/约束 |
|---|---|
| `room_id` | `uuid NOT NULL REFERENCES rooms(id) ON DELETE RESTRICT` |
| `user_id` | `uuid NOT NULL` |
| `membership_epoch` | `bigint NOT NULL CHECK (membership_epoch > 0)` |
| `role` | `text NOT NULL CHECK (role IN ('owner','member'))` |
| `join_seq` | `bigint NOT NULL CHECK (join_seq >= 0)`；加入时的房间最后 seq，可见 `room_seq > join_seq` |
| `last_read_seq` | `bigint NOT NULL CHECK (last_read_seq >= 0)`；用户级已读位置，始终 `>= join_seq` |
| `muted_until` | `timestamptz NULL`；仅影响发送 |
| `joined_at` | `timestamptz NOT NULL DEFAULT now()` |
| `left_at` | `timestamptz NULL`；`CHECK (left_at IS NULL OR left_at >= joined_at)` |

主键：`(room_id,user_id,membership_epoch)`；部分唯一索引 `(room_id,user_id) WHERE left_at IS NULL` 保证每用户当前最多一个 active 成员关系；用户目录/房间列表索引 `(user_id) WHERE left_at IS NULL`；`(room_id)` 当前成员查询。`membership_epoch` 由事务内同房间锁下的历史最大值加一分配；移除/禁言/退出写条件使用期望 epoch/当前版本。P1 direct 成员由创建事务一次写入，不允许成员变更；group owner 为创建者，owner 不可移除/退出，普通成员可以退出，所有群最多 500 active 成员（应用约束并测试，后续可按风险加数据库/事务检查）。

**`messages`**

| 列 | 类型/约束 |
|---|---|
| `id` | `uuid PRIMARY KEY` |
| `room_id` | `uuid NOT NULL REFERENCES rooms(id) ON DELETE RESTRICT` |
| `room_seq` | `bigint NOT NULL CHECK (room_seq > 0)` |
| `sender_id` | `uuid NOT NULL` |
| `client_msg_id` | `text NOT NULL`；`CHECK (client_msg_id ~ '^[A-Za-z0-9_.:-]{1,64}$')` |
| `request_hash` | `bytea NOT NULL CHECK (octet_length(request_hash) = 32)`；原请求内容/类型的规范指纹，撤回/冲突比较不变 |
| `content_type` | `text NOT NULL`；P1 应用仅允许 `text/plain`，`CHECK (char_length(content_type) BETWEEN 1 AND 64)` |
| `content` | `text NOT NULL`；`CHECK (octet_length(content) <= 8192)`，撤回时清空为 tombstone |
| `version` | `integer NOT NULL DEFAULT 1 CHECK (version > 0)`；当前实体版本，撤回加一 |
| `recalled_at` / `recalled_by` | `timestamptz NULL` / `uuid NULL` |
| `created_at` / `updated_at` | `timestamptz NOT NULL DEFAULT now()` |

唯一约束：`UNIQUE(room_id,room_seq)`；`UNIQUE(room_id,sender_id,client_msg_id)`；`CHECK (recalled_at IS NULL OR recalled_by IS NOT NULL)`。唯一约束与房间锁/事务共同保证幂等和 per-room 顺序；索引 `(room_id,room_seq)` 亦服务倒序历史扫描。`request_hash` 由规范化 `{content_type, content}` 的 SHA-256 计算；客户端提供同键但不同指纹必须冲突。撤回保留 id/room_seq/client_msg_id/request_hash/created_at，清空内容、写 `recalled_at/recalled_by`、`version+1`、写日志/Outbox；不物理删除消息，不将新 mutation 位置当原消息 room_seq。

**`room_events`**（房间内容恢复日志）

| 列 | 类型/约束 |
|---|---|
| `room_id` | `uuid NOT NULL REFERENCES rooms(id) ON DELETE RESTRICT` |
| `change_seq` | `bigint NOT NULL CHECK (change_seq > 0)` |
| `event_type` | `text NOT NULL`；P1 使用 `message.created`/`message.updated`；`CHECK (char_length(event_type) BETWEEN 1 AND 64)` |
| `message_id` | `uuid NOT NULL REFERENCES messages(id) ON DELETE RESTRICT` |
| `message_version` | `integer NOT NULL CHECK (message_version > 0)` |
| `occurred_at` | `timestamptz NOT NULL DEFAULT now()` |

主键 `(room_id,change_seq)`；索引 `(room_id,message_id,change_seq DESC)`（合并最新实体/测试）。每次消息创建/撤回在 room 锁下写一条，`change_seq = rooms.last_change_seq+1`；不写 per-member 或空页日志。成员/ACL/控制变化不在 room_events 中复制，由下一节的用户控制日志和房间摘要版本解释；S5 `after_change` 只将其用于消息实体/tombstone 恢复。

**`user_control_events`**（用户可见房间集合/成员控制日志）

| 列 | 类型/约束 |
|---|---|
| `user_id` | `uuid NOT NULL` |
| `control_seq` | `bigint NOT NULL CHECK (control_seq > 0)` |
| `room_id` | `uuid NOT NULL REFERENCES rooms(id) ON DELETE RESTRICT` |
| `event_type` | `text NOT NULL CHECK (event_type IN ('room.added','room.removed'))` |
| `membership_epoch` | `bigint NOT NULL CHECK (membership_epoch > 0)` |
| `acl_version` | `bigint NOT NULL CHECK (acl_version >= 1)` |
| `occurred_at` | `timestamptz NOT NULL DEFAULT now()` |

主键 `(user_id,control_seq)`；索引 `(room_id)`。房间创建/成员加入为受影响用户写 `room.added`，移除/退出写 `room.removed`；`room.added`/`room.removed` 都携带对应 epoch 和变更后的 acl_version。成员/ACL 变化不需要为每条消息写控制日志；普通成员通过 `/sync` 的房间摘要看到当前 acl_version。成员重入使用新 epoch，旧移除事件不能作用于新关系；日志由 `user_sync_counters` 的每用户锁分配 control_seq，和业务变更同事务提交，不使用 `nextval` 最大值。

**`user_sync_counters`**

`user_id uuid PRIMARY KEY`、`last_control_seq bigint NOT NULL DEFAULT 0 CHECK (last_control_seq >= 0)`、`updated_at timestamptz NOT NULL DEFAULT now()`。每用户首次写控制日志时在该行加锁自增；S5 的 `/sync` 捕获 H 依赖此行的已提交值，不能用日志最大 id 推断提交水位。该行是 Collaboration 内部计数器，不复制 Identity 的用户表，也不保存 per-device 状态。

**`outbox_events`**

| 列 | 类型/约束 |
|---|---|
| `id` | `uuid PRIMARY KEY`，事件 ID |
| `event_type` | `text NOT NULL`；P1 业务事件 `room.created`/`room.member.changed`/`message.created`/`message.updated` |
| `schema_version` | `integer NOT NULL DEFAULT 1 CHECK (schema_version > 0)` |
| `aggregate_type` | `text NOT NULL CHECK (aggregate_type IN ('room','message'))` |
| `aggregate_id` | `uuid NOT NULL` |
| `aggregate_version` | `bigint NOT NULL CHECK (aggregate_version > 0)` |
| `trace_id` | `text NOT NULL CHECK (char_length(trace_id) BETWEEN 1 AND 64)` |
| `payload` | `jsonb NOT NULL`；事件 data，最小必要字段 |
| `status` | `text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','published','failed'))` |
| `attempts` | `integer NOT NULL DEFAULT 0 CHECK (attempts >= 0)` |
| `available_at` | `timestamptz NOT NULL DEFAULT now()`；有界退避后的可重试时间 |
| `claimed_by` / `claim_generation` / `claim_expires_at` | `text NULL` / `bigint NOT NULL DEFAULT 0 CHECK (claim_generation >= 0)` / `timestamptz NULL`；租约与 fencing |
| `last_error` | `text NULL`；脱敏摘要，不写完整 payload/秘密 |
| `published_at` / `failed_at` | `timestamptz NULL` |
| `created_at` | `timestamptz NOT NULL DEFAULT now()` |

约束：`status='published'` 时 `published_at` 非空，`status='failed'` 时 `failed_at` 非空；失败记录保留源事件，不物理删除。索引：部分索引 `(available_at, id) WHERE status='pending'` 用于 `FOR UPDATE SKIP LOCKED` 领取；`(aggregate_id,event_type)` 供测试/观测。Worker 领取时在事务内增加 `claim_generation` 并设置租约；发布成功后仅当 `claimed_by/claim_generation` 匹配时标记 `published`，租约过期被接管后旧 Worker 的更新必须无效（fencing）；有界重试耗尽置 `failed` 并保留可观察错误。业务日志/消息/控制/Outbox 同事务写入，事务内无网络调用；Outbox 的真实 Worker/Stream 配置由 S4 change 实现。

### 5. 角色、迁移与已有开发卷

- 新增 `syncwave_identity_migrator`、`syncwave_collaboration_migrator`（LOGIN、非 SUPERUSER/CREATEDB/CREATEROLE/REPLICATION、独立密码），由管理员初始化/补齐；每个 migrator 仅可连接自己的 database、在 public schema 创建迁移对象，并拥有自己创建的表；runtime 角色只获得所属库业务表的 `SELECT/INSERT/UPDATE/DELETE`，无 DDL、建角色、跨库 CONNECT、临时表/其他库使用。Realtime 无 PG 凭据。
- `postgres-init.sql` 在空卷初始化时创建数据库、runtime、migrator 及必要 schema 权限；新增 `IDENTITY_MIGRATOR_PASSWORD`/`COLLABORATION_MIGRATOR_PASSWORD`（及示例，不提交真实值）与专用迁移 URL。**已有开发卷**不会自动重跑 init：提供由管理员执行的幂等角色/授权补齐脚本，检查/创建缺失角色、授权和迁移 URL 所需权限，不 DROP 表/卷、不改已有数据；实际执行结果写入证据。补齐失败/缺密码必须明确退出，不能用 runtime/管理员 URL 冒充迁移成功。
- 迁移只由 `identity-migrate`/`collaboration-migrate` 显式执行；服务器启动不自动 DDL。每个 service 的 migrate 入口只接受其 migrator URL，校验 scheme/database/role 与禁止 query 覆盖，错误安全退出；SQLx migrations 版本化、只追加，P1 不提供回滚/改写已发布迁移。迁移 SQL 对 runtime 授予表级 DML；`_sqlx_migrations` 属于 migrator，不授予 runtime。
- 证据：新项目/空 schema 正向迁移、重复执行无额外变更、每条关键约束的故意失败、runtime/migrator 分权与跨库拒绝、已有开发卷角色补齐不丢数据、旧 S1 health/真实依赖测试仍通过。所有测试/升级只针对已核对的本项目 database/角色/卷，不能清空其他项目或用户数据。

### 6. 服务库/二进制骨架与运行方式

- Identity 服务库暴露 `serve()`（内部继续调用现有 platform 的配置/依赖/健康/生命周期）并新增 `migrate()`；`bin/server.rs` 负责 telemetry 与退出码，`bin/migrate.rs` 只做迁移。Collaboration 同构。Realtime 服务库暴露 `serve_gateway()`，`bin/gateway.rs` 使用现有健康/退出；`bin/router.rs` 与 Collaboration `bin/outbox.rs` 在 S4 才创建，不提前放空文件。
- `platform` 只增加真实共享的迁移配置/迁移辅助/错误安全处理所需内容；迁移 SQL、表 owner、业务模块留在所属服务。`syncwave-rust/Cargo.toml` 为 SQLx 开启迁移所需特性并保持锁文件；本 change 不引入新的数据库访问层或第二套配置体系。所有入口继续解析现有 runtime 配置与 S1 依赖矩阵；新增 migrator URL 只给迁移入口。
- 当前 S1 测试夹具引用二进制路径/名称；移动 `src/main.rs` 到 `src/bin/*.rs` 时保持 binary name 不变，更新 Dockerfile/README/测试脚本前先确认构建。`cargo fmt/clippy/test`、现有 health/依赖矩阵、退出信号合同不因结构整理退化；无业务路由进入 `/v1`/`/internal/v1`。
- Files/Notifications/Social 的 README 只声明 owner、未来目录/迁移边界与“P1 不启用”；不加入 workspace members、不创建 Cargo.toml 或空迁移。未来按各自 change 建立真实服务/表。

### 7. 基础测试与证据位置

- 迁移/约束测试使用真实 PostgreSQL（隔离的本次项目数据库/可回滚事务/test fixture），不用 SQLite/memory；先注册故意违反唯一/外键/长度/枚举/成员唯一 active/Outbox 状态等断言的失败 baseline，再实现后复测。每条关键约束有独立负例；迁移正向、重复执行、角色/跨库拒绝与服务健康回归分开记录。
- 基础测试证据目录建议 `docs/engineering/evidence/p1/P1-F/<attempt>/`；记录 revision、环境、迁移命令与退出码、表/约束清单、负向 SQL/结果、角色连接结果、已有卷补齐前后行数（不输出秘密）、S1 回归。最终 P1 独立验收在 S7；本阶段自测不是最终 P1 passed。

## Risks / Trade-offs

- **[P1 表前置、部分 consumer 尚未实现]** → 用户明确要求先建 P1 核心表；通过表约束/测试、明确的 P1 范围、无 Files/Notifications/Social 表来限制风险；后续阶段不得为了省迁移直接修改已发布迁移，需追加迁移。空业务表不是 fake API，但不把本阶段称为业务完成。
- **[模型过拟合/字段多余]** → 只保留 P1 设计会使用的表/字段；不预建编辑/回复/归档/隐藏/设备管理等 future 字段；可延后事项（P1 无编辑、无设备管理、无多 Router）在验收计划明确，后续通过版本化迁移增加。
- **[UUIDv7/索引与旧系统 bigint 差异]** → 使用应用 UUIDv7 避免跨服务序列；接受 UUID 索引比 bigint 大；P1 不以容量/百万连接为目标，后续压测决定分片；旧库数据迁移另行授权，不在本阶段。
- **[migrator 角色升级影响已有卷]** → 需要管理员显式补齐；不删卷，不把管理员/runtime 角色互换；补齐前 dry-run/检查并保留原权限/数据；缺前置时阶段 blocked，不能用清库通过。
- **[一次建全部 P1 表可能超过最小前置]** → 用户已明确选择“先建 P1 核心表”；本阶段只覆盖 P1 核心 4+8 张表，不创建其他域/消费者空表；后续任何字段/语义偏差以新增迁移解决。
- **[令牌/会话模型未在 S2 完成实现]** → 本阶段只固定数据库表示与不可逆哈希/会话边界；原始 token 生成、Redis 票据、header/缓存细节由 S2 合同/测试补齐；不能把 schema 存在当作认证已完成。
- **[移动入口文件破坏 S1 夹具]** → 保持二进制名不变，先核对 Cargo/README/Docker/test fixture 引用再移动，并重跑 S1 的构建、真实健康与退出回归；若发现兼容风险优先不加不必要移动。
- **[错误把健康数据库权限当作业务权限]** → runtime 表级 DML/migrator DDL 分离；每类权限通过真实连接负向验证；Realtime 永远无业务库凭据。

## Migration Plan

1. 新建 P1 核心表迁移（分别属于 Identity/Collaboration）并锁定版本；已有表尚未存在，但所有 SQL 只向前执行、不 `DROP TABLE`、不依赖清卷。
2. 空卷：更新 `postgres-init.sql` + Compose 环境创建 runtime/migrator 角色和数据库后，按 README 运行 Identity/Collaboration 迁移入口并验证 S1 health/依赖/退出回归。
3. 已有本项目开发卷：管理员运行幂等角色/授权补齐脚本（不删卷/不删表），再运行两个迁移入口；记录前后对象/行数与权限证据；若任一角色/密码/迁移失败，停止并标记 blocked，不降级到 runtime DDL 或管理员 runtime。
4. 后续 S2–S7 在各自 change 中只追加迁移；生产发布/回滚、数据迁移不在本阶段授权范围。P1 结束后如需清理本地环境，只停止本项目自己的容器/保留卷，不删除其他项目。
