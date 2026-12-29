# Syncwave Rust：S1 技术地基、P1 核心后端、Identity、Collaboration、Files、Social 与 Realtime/Outbox

当前 workspace 的真实运行与迁移入口以各 crate 的 `Cargo.toml` 为准（Identity、Collaboration、Files、Social、Realtime、Notifications 及各自 outbox/worker/migrator，共 25 个二进制）；`services/notifications` 已具备 9.2 scaffold、独立数据库/角色、真实依赖启动/就绪检查，9.3 离线意图流/ACL/所有权与 `notifications-worker`，9.4 Realtime Push 持久离线意图生产，9.5 真实意图消费、任务/幂等状态机、调用前复核与 DLQ，9.6 设备推送令牌/角标公开 API、Identity `sessions/status-batch` 与 worker 会话复核，9.7 FCM/GeTui/JPush HTTP 适配器、配置校验、响应分类与启用 provider 的任务过滤，以及 9.8 provider 任务派发、attempt/租约/退避重试/终态、task/intent DLQ 与受信 `notifications-ops` 统计/重放/丢弃，9.9 真实服务故障/积压下的消息接受、序号、持久化与在线 Push 解耦 E2E，9.10 真实供应商/设备凭据缺失的环境 blocked 记录，9.11 Notifications 配置/密钥模板、NATS setup 幂等、健康/重启/DLQ 运维手册与依赖验证。`p1-backend-foundation` 已建立 Identity 4 张、Collaboration 8 张 P1 核心表及独立 migrator/runtime 权限；S2 已实现 Identity 真实注册、登录、refresh、logout、资料、一次性 WS 票据和内部 caller 认证；S3 已实现真实房间/成员/消息/可见历史/已读、真实 Identity 出站会话验证与成员校验、控制事件和 Outbox 源事务；S4 已实现真实 Outbox Worker、JetStream 持久事件、单 Router、双 Gateway、WebSocket 协议、连接租约/心跳/会话撤销与显式 Stream setup；S5 已实现真实 `/v1/sync` BFF、控制/目录分页、history baseline、`after_change`、早期撤回与 `message.updated` 真实路由；S6 React 聊天页已在旧 UUID 基线上完成自测，但 ID 基线变更后该证据失效，需在新的 BIGINT 基线上重新验收。消息编辑、生产部署/HA 仍未实现。

**ID 基线（2026-12-16）：** 业务实体/引用 ID 已从 UUID 切换为 BIGINT 十进制字符串的 Sonyflake ID（`sonyflake = 0.5.1`，命名空间 + 实例号 worker）；旧 UUID 数据/令牌/游标不兼容。实现与自测摘要见 [BIGINT 基线自测报告](../docs/engineering/evidence/bigint-snowflake-ids/20261216-apply/REPORT.md)；独立复核已执行并给出 `blocked`（[独立复核记录](../docs/engineering/evidence/bigint-snowflake-ids/20261216-apply/INDEPENDENT-ACCEPTANCE.md)）。Electron E2E 在当前执行环境 blocked，S7 仍需在 BIGINT 基线上重新完成；旧 S1–S6 UUID 证据仅作历史，不构成本基线的通过依据。

## 工具、边界与版本

- Rust **1.93.0**，edition 2021；精确直接依赖见根 `Cargo.toml`，首次解析生成 `Cargo.lock` 后使用 `--locked`。本文件命令是注册的执行入口；每次环境变化后应在本环境重新执行并保留新的证据，不能沿用其他版本的结果。
- Windows PATH 没有 Cargo/Docker；已确认 WSL **Ubuntu-22.04** 的 Docker **29.8.1**、Compose **v5.5.1** 后端可用。不要另装工具或清理现有容器来腾端口。
- 缓存镜像用实际 RepoDigest 固定：PG17-alpine、Redis7-alpine、NATS2.11-alpine（见 Compose）。PG/NATS 为 PostgreSQL/Apache-2.0 许可，Redis7镜像的具体软件版本/许可须以镜像版本输出记录，不将标签冒充精确软件版本。Dockerfile的Rust 1.93.0-slim-bookworm builder与Debian bookworm-slim runtime均固定lead实际拉取核对的digest。
- SQLx PostgreSQL 池启用 `test_before_acquire(true)`：数据库重启后，池验证并替换陈旧连接；这属于资源生命周期，不新增应用级重试链。验收 `k05` 已验证 PostgreSQL 停止/恢复两轮后 Identity/Collaboration 的 ready 从503恢复200。
- Compose默认project **syncwave-p1**，默认只暴露 loopback 15432/16379/14222，可显式覆盖为自己的验收project/端口。lead实际核对发现三个默认基础设施端口均已被其他项目占用，本次选择独立project **syncwave-s1-20261215** 和 **25432/26379/24222**；这只是已核对的候选/执行配置，不代表容器或验收已经通过。不得混用 DocServer、遗留服务或已有卷，不执行 `down -v`。

## 依赖与配置合同

配置来源、秘密处理、NATS setup、启动/停止、健康检查与重试/DLQ 运维以 [配置/秘密与运行手册](../docs/engineering/im-operations-runbook.md) 为准；服务专属细节仍以其 env 示例和 service README 为准。

| 服务 / bin | 必需 | 可降级 | HTTP 默认端口 |
|---|---|---|---|
| Identity / `identity-server` | PostgreSQL、业务 Redis（WS 票据）、五个内部服务 token（Collaboration/Realtime/Files/Social/Notifications）、Realtime presence 查询 URL/outgoing token、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、可选平台管理员 allowlist | health Redis | 17001 |
| Collaboration / `collaboration-server` | PostgreSQL、Identity 内部 URL/服务 token、Realtime/Notifications caller token、Files/Social caller token、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` | health NATS | 17002 |
| Realtime / `realtime-gateway` | health Redis、业务 Redis、health/business NATS、Identity+Collaboration 内部 URL/token、Identity presence 查询入站 token、Notifications 目标查询入站 token、`SYNCWAVE_NODE_ID`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` | 无 | 17003 |
| Realtime / `realtime-router` | health Redis、业务 Redis、health/business NATS、Collaboration 内部 URL/token | 无 | 无 HTTP |
| Realtime / `realtime-push` | `SYNCWAVE_NATS_URL` 与 `realtime-push` NATS 凭据、`SYNCWAVE_MESSAGE_REDIS_URL`、Collaboration 内部 URL/token、`SYNCWAVE_MESSAGE_SHARDS`/分片范围、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` | 无 | 无 HTTP |
| Collaboration / `collaboration-outbox` | PostgreSQL runtime、NATS outbox 用户、worker/租约/批/退避配置 | 无 | 无 HTTP |
| Notifications / `notifications-server` | PostgreSQL runtime `syncwave_notifications`、health NATS、notifications NATS 凭据、`SYNCWAVE_NOTIFICATIONS_REDIS_URL`、消息分片、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、`SYNCWAVE_IDENTITY_INTERNAL_URL`/`SYNCWAVE_IDENTITY_SERVICE_TOKEN`（Notifications caller）；`SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS` 选择启用 provider（缺省/空白全部禁用）；启用 provider 时要求其 9.7 凭据/端点配置 | 无 | 17004 |
| Notifications / `notifications-ops` | 仅 PostgreSQL runtime `syncwave_notifications`（`SYNCWAVE_POSTGRES_URL`）；受信运维 CLI（无 HTTP）：`stats`、`replay --dead-letter-id`、`discard --dead-letter-id`；无普通用户入口 | 无 | 无 HTTP |
| Notifications / `notifications-worker` | PostgreSQL runtime、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、notifications NATS 凭据、`SYNCWAVE_NOTIFICATIONS_REDIS_URL`、Identity/Collaboration/Realtime 内部 URL 与 Notifications caller token、消息分片/所有权租约与 precheck 窗口配置；启用 provider 时要求其 9.7 配置 | 无 | 无 HTTP |

每服务独立读取当前进程环境，例子位于 `deploy/config/*.env.example`。没有隐式 `.env` 加载、秘密默认值或管理员 runtime。

| 环境变量 | 含义/规则 |
|---|---|
| `SYNCWAVE_BIND` | SocketAddr；默认 `127.0.0.1:<服务端口>`；Docker 使用受控网络 `0.0.0.0:<服务端口>` |
| `SYNCWAVE_POSTGRES_URL` | Identity/Collaboration 必须提供，数据库分别 `syncwave_identity` / `syncwave_collaboration`，用户分别 `syncwave_identity_runtime` / `syncwave_collaboration_runtime`；Notifications 必须提供独立库 `syncwave_notifications` 与 runtime 用户；均必须含密码，禁止 query 覆盖；Realtime 禁止存在该变量 |
| `SYNCWAVE_REDIS_URL` | Identity/Realtime 必须提供，`redis://health:<url-escaped-password>@host:port/`；只允许 health 用户和密码，无 query；可降级不等于可省略配置 |
| `SYNCWAVE_BUSINESS_REDIS_URL` | Identity/Realtime 必须提供，分别只允许 `redis://identity:...` / `redis://realtime:...` 用户和密码，无 query；用于票据或连接租约，不用作 health 探针 |
| `SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN` / `SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN` / `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN` / `SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN` / `SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN` | Identity 必须提供；每个 ≥32 个非空可见 ASCII 字符、两两互不相同，映射到内部 caller（Files caller 仅允许 sessions/verify；Notifications caller 允许 receive-settings、sessions/verify 与 Notifications-only sessions/status-batch），不得打印/提交 |
| `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` | Identity 可选；逗号分隔的十进制 Snowflake 用户 ID allowlist，去空白；非法、非正、重复或空项启动失败；不热加载、无运行时修改入口，与 `app_manager_level` 独立；仅 allowlist 成员可调用 `POST /v1/auth/force-logout`、`/v1/admin/users*`、通知账号管理与等级变更，以及通过本人/管理员路径维护他人的全局接收设置、用户命令和客户端配置 |
| `SYNCWAVE_REALTIME_INTERNAL_URL` / `SYNCWAVE_REALTIME_SERVICE_TOKEN` | Identity 必须提供；真实 Realtime Gateway HTTP 根 URL（http/https，无 userinfo/query/fragment）与 Identity 的 presence 查询 caller token（≥32 个可见 ASCII 字符，且不同于 Identity 全部入站 token）；`POST /v1/users/online-status` 只通过该受权入口查询在线租约 |
| `SYNCWAVE_IDENTITY_INTERNAL_URL` | Collaboration 必须提供；真实 Identity 根 URL（http/https，无 userinfo/query/fragment），用于 sessions/verify 与用户内部接口（含 batch 与 notification-senders/verify） |
| `SYNCWAVE_IDENTITY_SERVICE_TOKEN` | Collaboration 必须提供；其调用 Identity 的服务凭据，值等于 Identity 的 `SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN` |
| `SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN` | Collaboration 必须提供；只允许 Realtime caller 调用内部发送/已读入口的高熵服务凭据 |
| `SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN` | Collaboration 必须提供；仅允许 Notifications caller 调用 `POST /internal/v1/notifications/push-eligibility` 的高熵服务凭据，值等于 Notifications worker 的 `SYNCWAVE_COLLABORATION_SERVICE_TOKEN` |
| `SYNCWAVE_NATS_URL` | Collaboration/Realtime/Outbox/Notifications 必须提供，`nats://host:port`；不内嵌用户/密码/query |
| `SYNCWAVE_NATS_USER` / `SYNCWAVE_NATS_PASSWORD` | Collaboration/Realtime/Notifications 的 health 探针用户，必须为 `health` |
| `SYNCWAVE_REALTIME_NATS_USER` / `SYNCWAVE_REALTIME_NATS_PASSWORD` | Gateway/Router 业务 NATS 用户，必须为 `realtime`；不得复用 health 或 setup |
| `SYNCWAVE_OUTBOX_NATS_USER` / `SYNCWAVE_OUTBOX_NATS_PASSWORD` | Outbox Worker 发布用户，必须为 `outbox` |
| `SYNCWAVE_NOTIFICATIONS_NATS_USER` / `SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD` | Notifications server/worker 业务 NATS 用户，必须为 `notifications`；只消费 intent、发布 DLQ，与 health/setup 分离 |
| `SYNCWAVE_NOTIFICATIONS_REDIS_URL` | Notifications server/worker 业务 Redis，必须为 `redis://notifications:<password>@host:port/`，无 query；只用于 `syncwave:notification:*` ownership key，Redis ACL 只授权该前缀 |
| `SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS` | Notifications server/worker：逗号分隔 `fcm|getui|jpush`；未设置/空白表示全部禁用，未知/重复/空段启动失败。9.6 用于 push token 注册侧启用校验；9.7 起 server 与 worker 共享并用于配置校验、token 与 worker 新任务过滤；真实 provider 调用与 attempts 仍由 9.8 接入。生产部署必须让 server/worker 使用同一启用集合 |
| `SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE` / `SYNCWAVE_NOTIFICATIONS_FCM_AUTH_URL` | 启用 FCM 时至少提供一个；service-account JSON 文件优先，文件不存在/无效 JSON/私钥无效启动失败；只用 authURL 时启动读取并解析凭据（失败启动）。FCM 使用 RS256 JWT 换取 OAuth token，凭据不日志/不入库 |
| `SYNCWAVE_NOTIFICATIONS_GETUI_PUSH_URL` / `..._APP_KEY` / `..._MASTER_SECRET` / `..._INTENT` / `..._CHANNEL_ID` / `..._CHANNEL_NAME` | 启用 GeTui 时全部必填；push URL（BaseUrl，含 `/v2/<appid>`）http/https、无 userinfo/query/fragment；凭据仅环境/密钥文件 |
| `SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_URL` / `..._APP_KEY` / `..._MASTER_SECRET` / `..._PUSH_INTENT` | 启用 JPush 时全部必填；push URL http/https、无 userinfo/query/fragment；Basic 认证凭据仅环境/密钥文件 |
| `SYNCWAVE_NOTIFICATIONS_IOS_PUSH_PRODUCTION` / `SYNCWAVE_NOTIFICATIONS_IOS_PUSH_SOUND` | 可选；production `true|false` 缺省 false；sound 缺省 `default` 并仅作为 intent `ios_push_sound` 为空时的回退。角标使用 9.6 `push_device_states`，不新增全局覆盖 |
| Notifications server 的 `SYNCWAVE_IDENTITY_INTERNAL_URL`/`SYNCWAVE_IDENTITY_SERVICE_TOKEN`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` | server 必填；token 必须是 Identity 的 Notifications 入站 token（不是 Realtime/Collaboration token）；Instance ID 在 Notifications 命名空间必须与 `notifications-worker` 不同 |
| `SYNCWAVE_IDENTITY_INTERNAL_URL` / `SYNCWAVE_IDENTITY_SERVICE_TOKEN` | Realtime Gateway 必填；Gateway 使用 Identity 的 Realtime caller token |
| `SYNCWAVE_COLLABORATION_INTERNAL_URL` / `SYNCWAVE_COLLABORATION_SERVICE_TOKEN` | Realtime Gateway/Router 必填；值来自 Collaboration 的 Realtime caller token |
| `SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN` | Realtime Gateway 必填；Identity 调用 `/internal/v1/presence/query` 的入站服务 token（≥32 个可见 ASCII 字符，且不同于 Gateway 的 Identity/Collaboration caller token）；值等于 Identity 的 `SYNCWAVE_REALTIME_SERVICE_TOKEN` |
| `SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN` | Realtime Gateway 必填；仅允许 Notifications caller 调用 `POST /internal/v1/presence/notification-targets` 的入站服务 token（与 Identity token、Identity/Collaboration caller token 不同）；值等于 Notifications worker 的 `SYNCWAVE_REALTIME_SERVICE_TOKEN` |
| Notifications worker 的 `SYNCWAVE_IDENTITY_INTERNAL_URL`/`SYNCWAVE_IDENTITY_SERVICE_TOKEN`、`SYNCWAVE_COLLABORATION_INTERNAL_URL`/`SYNCWAVE_COLLABORATION_SERVICE_TOKEN`、`SYNCWAVE_REALTIME_INTERNAL_URL`/`SYNCWAVE_REALTIME_SERVICE_TOKEN` | worker 必填；分别指向三个真实服务且使用其 Notifications 入站 caller token。可选 `SYNCWAVE_NOTIFICATIONS_PRECHECK_WINDOW_MS`（默认 600000，100..3600000）、`SYNCWAVE_NOTIFICATIONS_SWEEP_INTERVAL_MS`（默认 1000，50..60000 且不大于窗口）、`SYNCWAVE_NOTIFICATIONS_HTTP_TIMEOUT_MS`（默认 5000，100..30000） |
| `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` | ID 生成进程必填：Identity、Collaboration、Gateway、`realtime-push`、`notifications-server`、`notifications-worker`、`collaboration-msgpersist` 等；十进制实例号 0–8191，同服务命名空间内每个进程唯一。当前 3 位服务命名空间 + 13 位实例号；测试使用保留 Test 命名空间。缺失/越界启动失败；两个 Gateway 及每个 `realtime-push` 均必须使用不同值（Push 与 Gateway 共享 Realtime 命名空间，但不得复用实例号）；Notifications server 与 worker 也必须使用不同实例号 |
| `SYNCWAVE_NODE_ID` | Gateway 必填安全字符串节点路由标签；这是节点标签而非雪花实体 ID，Router 不使用节点 ID。节点 generation 由 Gateway 启动时生成雪花 ID，不再从环境提供 |
| `SYNCWAVE_WS_LEASE_MS` / `SYNCWAVE_WS_HEARTBEAT_MS` / `SYNCWAVE_WS_SESSION_CHECK_MS` | Gateway 连接租约/心跳/会话检查；缺省 60000/20000/20000，受控测试可缩短，心跳必须小于租约且检查 ≤30s |
| `SYNCWAVE_WS_IDLE_TIMEOUT_MS` / `SYNCWAVE_WS_WRITE_TIMEOUT_MS` / `SYNCWAVE_WS_INPUT_FRAME_BYTES` | Gateway 空闲/单次写入/输入帧上限；缺省 90000/5000/524288 |
| `SYNCWAVE_WS_QUEUE_FRAMES` / `SYNCWAVE_WS_QUEUE_BYTES` / `SYNCWAVE_WS_ALLOWED_ORIGINS` | Gateway 每连接有界队列（缺省 256 帧/1MiB）和 loopback Origin 白名单（缺省空，无 Origin 允许）；不支持通配 |
| `SYNCWAVE_MEMBERSHIP_CACHE_MS` | Router 成员快照最大陈旧时间，缺省 5000ms |
| `SYNCWAVE_MESSAGE_SHARDS` | 消息主链与 Notifications 分片数；缺省 16，合法 1..1024；Notifications setup 的 durable consumer 必须与消息分片配置一致 |
| `SYNCWAVE_NOTIFICATIONS_OWNER_TTL_MS` / `SYNCWAVE_NOTIFICATIONS_OWNER_HEARTBEAT_MS` | Notifications worker 分片所有权租约；缺省 30000/10000，要求 heartbeat < TTL ≤ 3×heartbeat |

启动对每项依赖做一次初始应用探测，必需失败非零安全退出；可降级失败继续但记录 `degraded`。PG额外只读 metadata 验证实际 current_database/current_user/管理员权限，不只信 URL。URL非法/缺字段/owner不符也非零；错误只给固定安全 code，不输出驱动错误/DSN/密码。共享池和传输 owner 为进程；不用通用 retry 引擎。

固定 S1 技术预算：单项探测 **1s**、ready **2s**、PG pool max **5**、退出 **5s**。不是生产 SLO，不在失败后放宽。PG `SELECT 1`、Redis `PING`、NATS 单次 `$JS.API.INFO` request（验证 account_info response 和无 error）是真实只读检查；ready 不创建 stream/consumer、不发业务消息。Redis失败移除失效 transport，下一次用户检查可重新连接；NATS 已连 transport 用 SDK 原生重连，不重发应用 request。没有永久持有失效连接后假ready。

### HTTP schema

`GET /health/live`：200，无依赖探测；`GET /health/ready`：必需失败503，否则200；可降级失败状态 `degraded`。

```json
{"service":"identity","status":"degraded","checks":{"postgres":{"status":"ok","required":true},"redis":{"status":"unavailable","required":false}},"request_id":"generated-32-hex-correlation"}
```

顶层 `status` 稳定为 `ok|degraded|unavailable`；checks是按依赖名称的对象，每项 `status` 为 `ok|unavailable|timeout`，`required` 布尔。live checks为空对象；退出取消/总deadline的 ready 明确 unavailable，可能为空 checks，不伪造依赖结果。桌面 S1 按冻结矩阵严格校验依赖字段和 `required` 布尔值，不把未知 extra 字段或空 checks 当作正常；未来新增依赖必须同步契约、桌面解析和回归测试。response不含内部错误、DSN、堆栈或凭据。

`GET /metrics`：Prometheus text，真实基础 HTTP 请求总数、live/ready 按低基数状态分组计数、PG连接/idle/max资源值。没有假业务结果或用户/token/room标签。技术入口仅 loopback/受控开发网络，尚无生产监控鉴权。

## WSL 实际构建入口（lead统一执行）

PowerShell进入已有 WSL，不启动替代服务：

```powershell
wsl -d Ubuntu-22.04
```

以下均为 WSL Bash，真实 Linux 工作区路径；本次项目实际使用 `syncwave-s1-*` named volumes 和固定 Rust 镜像 digest：

```bash
cd '/mnt/c/Project/开发项目/devSphere/syncwave-rust'
rust() {
  docker run --rm --network host -v "$PWD:/workspace" -w /workspace \
    -v syncwave-s1-cargo-cache:/usr/local/cargo \
    -v syncwave-s1-rustup:/usr/local/rustup \
    -v syncwave-s1-target:/workspace/target \
    -e CARGO_BUILD_JOBS=2 \
    --env-file .env \
    rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57 "$@"
}
rust cargo fmt --all -- --check
rust cargo build --workspace --locked
rust cargo clippy --workspace --all-targets --locked -- -D warnings
rust cargo test --workspace --locked -- --list
rust cargo test --workspace --locked
# 修正格式使用 cargo fmt --all；不要与源码修改并发。
```

`.env`需先按下面创建，包含Compose和集成变量。`--network host`仅在已有WSL Linux Docker后端使用，使真实依赖loopback可达，不能泛称WindowsDocker等价。Builder镜像是否附带rustfmt/clippy须实测；缺组件单列blocked或由lead明确配置，不伪造静态通过。

## P1 核心后端地基（`p1-backend-foundation`）

- **目录**：workspace members 为 `crates/platform`、`services/identity`、`services/collaboration`、`services/realtime`、`services/files`、`services/social`、`services/notifications`。Identity/Collaboration/Files/Social/Notifications 均有独立迁移、runtime/migrator 角色与服务入口；Realtime 无业务库。
- **P1 核心表**：Identity = `users/user_credentials/devices/sessions`；Collaboration = `rooms/room_pairs/room_members/messages/room_events/user_control_events/user_sync_counters/outbox_events`。表约束/索引/字段以 `openspec/changes/p1-backend-foundation/design.md` 为准。当前 S2 Identity、S3 房间/成员/消息/已读、S4 Outbox/WS/Router 与 S5 同步恢复/早期撤回已实现；消息编辑、React 聊天页与 S6 客户端校准仍在后续阶段，未实现路径返回 404。
- **角色**：runtime 角色只对自己的 P1 表做 DML，不能 DDL、建角色、跨库或管理员；新增 `syncwave_identity_migrator`/`syncwave_collaboration_migrator` 独立登录角色用于迁移；Realtime 没有 PostgreSQL 凭据/迁移。
- **环境**：运行 `.env` 需新增 `IDENTITY_MIGRATOR_PASSWORD`、`COLLABORATION_MIGRATOR_PASSWORD`（示例见 `deploy/config/development.env.example`）；迁移 URL 使用单独的 `SYNCWAVE_IDENTITY_MIGRATE_POSTGRES_URL`/`SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL`（示例见 `identity.migrate.env.example`/`collaboration.migrate.env.example`）。本地 `*.migrate.local.env` 未提交，禁止打印/写入证据或日志。
- **新卷初始化**：Compose 的 `postgres-init.sql` + `provision-p1-roles.sql` 创建各业务库 runtime/migrator 及最小 schema/数据库权限（任务 9.2 起包含 Notifications）；迁移不会自动执行。
- **已有本项目开发卷**：先对当前项目自己的 Postgres 容器运行 `bash deploy/compose/provision-p1-roles.sh`（幂等，不删卷、不改已有数据、不输出密码），再显式迁移。`down -v` 不用于本项目数据卷。
- **无外键规范（2026-12-16，`im-no-foreign-keys`）**：Identity `0002_remove_foreign_keys.sql` 删除 4 个外键，Collaboration `0002_remove_foreign_keys.sql` 删除 6 个；当前 schema FK=0，保留全部主键/UNIQUE/CHECK/部分唯一索引、普通索引与 runtime 授权。旧 `0001` 保留历史 `REFERENCES` 文本，后续新增/修改迁移禁止外键；关系完整性由服务写入校验、显式依赖清理和服务级测试保证。本变更在既有库升级、fresh 临时库迁移、schema/认证/房间/消息真实集成、HTTP budget、fmt/clippy/workspace 测试上通过，见 [证据报告](../docs/engineering/evidence/wechat-im-parity/no-foreign-keys/20261216-apply/REPORT.md)。真实集成测试的 env 使用 compose 服务名，因此容器需加入项目网络，并按服务加载自己的本地 env（不要把 identity.local.env 的 Redis 变量混入 Collaboration）；命令细节见证据报告。

显式迁移示例（先构建，且当前使用本项目真实网络 `syncwave-s1-20261215_default` 与 target volume；重复运行应为无副作用 no-op）：

```bash
# 已有卷角色/授权补齐（空卷初始化已自动做）
bash deploy/compose/provision-p1-roles.sh

docker run --rm --network syncwave-s1-20261215_default \
  --env-file identity.migrate.local.env \
  --mount type=volume,source=syncwave-s1-target,target=/target \
  rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57 \
  /target/debug/identity-migrate

docker run --rm --network syncwave-s1-20261215_default \
  --env-file collaboration.migrate.local.env \
  --mount type=volume,source=syncwave-s1-target,target=/target \
  rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57 \
  /target/debug/collaboration-migrate
```

运行入口不会自动迁移；错误 database/角色/缺 URL 安全非零失败（`migration_endpoint_mismatch`/`migration_invalid_url`/`migration_missing_url`），不打印连接串或驱动错误。`identity-server`/`collaboration-server`/`realtime-gateway` 名称与旧 S1 命令保持兼容。

## S2 Identity 认证（`p1-identity-auth`）

- 外部：`POST /v1/auth/register`、`/v1/auth/login`、`/v1/auth/refresh`、`/v1/auth/logout`、`/v1/auth/force-logout`、`/v1/auth/ws-ticket`；`GET /v1/auth/sessions`；`GET/PATCH /v1/users/me`；`GET/PATCH /v1/users/{user_id}`；`GET /v1/users/by-username/{username}`；`POST /v1/users/batch`；`POST /v1/users/online-status`；`GET /v1/admin/users`；`POST /v1/admin/users/account-check`；`PUT /v1/users/{user_id}/global-recv-opt`；`GET/POST /v1/users/{user_id}/commands`；`PUT/DELETE /v1/users/{user_id}/commands/{type}/{uuid}`；`GET/PUT/DELETE /v1/users/{user_id}/client-config`；`GET /v1/users/{user_id}/client-config/page`；`POST/GET /v1/admin/notification-accounts`；`GET /v1/admin/notification-accounts/{user_id}`；`PUT /v1/admin/users/{user_id}/app-manager-level`。任务 4.3 的会话列表只返回本人活跃会话（`revoked_at IS NULL AND refresh_expires_at > now()`），`limit` 1..100 默认 50，`created_at DESC, session_id DESC`，`cursor` 为 HMAC-SHA256 签名且绑定用户；`logout` 接受空 body 或 `{session_id}` 并保持当前/指定会话重复登出幂等，跨用户/不存在目标返回 `404 session_not_found`；`force-logout` 仅允许 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` 平台管理员按平台（v5 规范化匹配）或全部撤销活跃会话。撤销同时影响 access/refresh、WS 一次性票据和 Gateway 的 `sessions/status`；登录/注册 Argon2id 哈希/校验在 `spawn_blocking` 上执行以支持 1/5/10 并发登录。
- Phase 4 任务 4.4 的 `UserInfo` 字段为 `id`、`username`、`display_name`、`bio`、`avatar_url`、`ex`、`global_recv_msg_opt`、`app_manager_level`、`created_at`、`updated_at`；`ex` 限制 0..4096 UTF-8 字节。`PATCH /v1/users/me` 与 `PATCH /v1/users/{user_id}` 只允许 `display_name`/`bio`/`avatar_url`（`null` 清除）/`ex`，注册与资料更新拒绝未知/不可写字段、非空字段 `null`、非法长度且不产生部分更新；普通用户只能修改本人，平台管理员可修改他人可写资料。`POST /v1/users/batch` 接受 1..100 个唯一 ID，按输入顺序返回找到的 UserInfo 并省略缺失；`GET /v1/admin/users` 支持 `user_id`/`username`/`display_name_prefix`/`app_manager_level` AND 过滤、`id ASC`、`limit` 1..100、`total`/`next_cursor` 和绑定调用者/过滤条件的 HMAC 签名游标（`display_name_prefix` 对 `%`/`_`/`\` 做字面量转义）；`POST /v1/admin/users/account-check` 按输入顺序返回 `registered`/`unregistered`。Identity 请求体上限为 64 KiB。
- Phase 4 任务 4.5 的全局接收设置仅允许本人或平台管理员写，返回更新后的 UserInfo；用户命令支持按用户隔离的增删改查、`type` 过滤与 `type ASC, uuid ASC` 排序，新 key 201、同 key 同内容幂等 200、冲突 409 `user_command_conflict`、每用户 100 条上限 409 `user_command_limit_exceeded`，更新缺失 404、删除缺失 204；客户端配置支持本人/管理员读写删和 `GET .../page`（按 `config_key ASC`、limit 1..100 默认 50、精确 key 过滤、`total`/`next_cursor` 与绑定调用者/目标/过滤的 HMAC 游标）。条目字段长度、重复 JSON key、未知字段和部分写入均在写库前拒绝或事务回滚；普通用户对他人（含非法 body/query）权限先返回 403，管理员目标不存在 404。
- Phase 4 任务 4.6 的通知账号是真实 `users` 行（无 `user_credentials`，等级 3/4，服务端生成唯一 `notify_<24hex>` 用户名）；创建、搜索、按 ID 查询和等级变更均由 allowlist 平台管理员执行；搜索只返回等级 ≥3 且不在管理员 allowlist 的账号（`total`/`accounts`/`next_cursor`、`id ASC`、level 3/4 过滤与签名游标），按 ID 查询要求等级 ≥2，否则 `404 notification_account_not_found`；等级写入 0..4，写 3/4 时若目标有交互凭据或活跃会话返回 `409 interactive_state_present`。内部 `POST /internal/v1/users/notification-senders/verify` 仅 Collaboration caller 可用，按输入顺序返回当前等级与 `eligible`（等级 ≥2），任一用户不存在整次 `404 user_not_found`；等级 3/4 或无交互凭据账号登录统一 `401 invalid_credentials` 且不创建 session/device。
- Phase 4 任务 4.7 的在线状态权威仍为 Realtime 租约：Identity `POST /v1/users/online-status` 仅接受有效 access session，唯一 1..1000 个用户 ID；先校验所有目标存在性，再经受权 Realtime 内部查询代理，返回按 `user_id` 数值升序的 `statuses`（仅 `user_id`/`online_platforms`）；空/重复/非法输入 `400 invalid_request`、超量 `400 presence_limit_exceeded`、任一目标不存在 `403 presence_not_allowed`、Realtime 不可用 `503 presence_state_unavailable`。Gateway 租约记录 Identity 规范化 `platform` 与每连接 `background`；按 v5 实现 `presence.subscriptions`/`presence.snapshot`/`presence.updated`/`presence.background`，订阅/取消/纯读取在连接级校验并整次应用或整次失败，平台集合只在真实变化时推送，断线/会话撤销清理订阅与后台状态，重连默认无订阅；Core NATS `presence.user.<user_id>` 提示触发跨 Gateway 的 Redis 租约重读。
- Phase 4 任务 4.8 的其他服务资料/设置读取：`POST /internal/v1/users/batch` 对 Collaboration/Realtime 返回最新完整 UserInfo（≤100、缺失省略）；`POST /internal/v1/users/receive-settings` 对 Realtime caller（4.8）与 Notifications caller（9.5）开放，唯一 1..1000 按输入顺序返回 `user_id`/`global_recv_msg_opt`，任一目标不存在整次 `404 user_not_found`；Identity 不向其他服务写资料副本，其他服务不得直连 Identity 数据库。审计确认 Collaboration 无用户资料副本列、两服务 runtime 无对方库 CONNECT、Realtime 无 PostgreSQL 配置；联系人/群成员/消息展示以稳定用户 ID 经 Identity 受权公开资料查询解析（UI/真实推送消费由后续任务验证）。任务 4.9 将本人资料/设置/权限接入 `/v1/sync` v5：响应新增 `profile`/`user_commands`/`client_configs` 页段，profile 复用 `/internal/v1/users/batch`，命令/客户端配置由仅 Collaboration caller 的内部 keyset 分页接口读取，不跨库、无新迁移；真实隔离 136 栈验证双设备/双 Gateway、分页失败恢复与权限边界，详见 任务 4.9 证据。
- 内部：`POST /internal/v1/auth/sessions/verify`（Collaboration/Realtime/Files；9.6 起增加 Notifications 用于公开 push API 校验当前 access token）、`POST /internal/v1/auth/ws-tickets/verify`（仅 Realtime；TicketContext 含 Identity 规范化 `platform`）、`POST /internal/v1/auth/sessions/status-batch`（9.6 新增，仅 Notifications；1..1000 行会话绑定状态，按输入顺序返回 `session_id/active`，不返回资料）、`POST /internal/v1/users/batch`（Collaboration/Realtime；Realtime 用于在线订阅目标存在性/公开资料读取）、`POST /internal/v1/users/receive-settings`（Realtime；9.5 起增加 Notifications；供其他服务读取最新全局接收设置）、`POST /internal/v1/users/notification-senders/verify`（仅 Collaboration）。Realtime Gateway 的 `POST /internal/v1/presence/query` 只接受 `SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN`，返回 `{"statuses":[...]}`；9.5 的 `POST /internal/v1/presence/notification-targets` 仅接受 `SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN`。服务 token 用 `Authorization: Bearer <service-token>` 映射 caller；普通 access token、伪造 `X-User-Id`/`X-Syncwave-Service` 头不产生可信身份。4.9 追加仅 Collaboration caller 的 `GET /internal/v1/users/{user_id}/commands`（`after_type`/`after_uuid` 成对、`limit` 1..200，keyset 分页）与 `GET /internal/v1/users/{user_id}/client-configs`（`after_key`、`limit` 1..200），供唯一 `/v1/sync` 的本人权威页段读取；用户 token 与其他 service caller 无效，缺失用户 404。
- 密码 Argon2id `m=65536 KiB,t=3,p=1,salt=16,out=32`；access `swa2.<session_snowflake>.<64-hex-secret>` TTL 15 分钟，refresh `swr2.<session_snowflake>.<64-hex-secret>` 绝对 TTL 30 天；服务端只保存 secret 的 SHA-256。refresh 轮换/重放撤销、并发只允许一个成功；ticket `wst2.<64-hex>` 60 秒、Redis `SET NX`/`GETDEL` 原子一次消费。P1 不做 HTTP 验证缓存，撤销直接以 PostgreSQL 当前状态为准；旧 UUID 前缀 token/ticket 不兼容。
- 错误统一为 `{"error":{"code","message","request_id"}}`；业务错误码/状态见 `openspec/changes/p1-identity-auth/`。没有 mock 用户/固定成功；测试使用真实 PostgreSQL/Redis。
- Electron renderer 通过 Main 的固定 auth IPC 调用真实 Identity；token 仅存在 Main 内存，不暴露给 renderer/localStorage，不改变 CSP/Node 隔离。`pnpm --dir syncwave-web` 的 auth 页面与 E2E 见 Web README。
- 真实组装测试（需真实 PG 迁移、Identity 服务/DB/Redis 和业务 Redis ACL；`identity.local.env` 已忽略）：

```bash
rust cargo test -p syncwave-identity --features integration --test auth_integration --locked
rust cargo test -p syncwave-identity --features integration --test schema_contract --locked
rust cargo test -p syncwave-identity --features integration --test migration_contract --locked
```

`identity` 的 Phase 4 迁移 `0003_identity_settings.sql` 由任务 `im-core-capabilities` 4.2 以真实 PostgreSQL 临时库/升级库测试；`migration_contract` 会以 `syncwave_fixture_admin` 创建并删除隔离数据库（需要 `.env` 中的 `PG_ADMIN_PASSWORD` 与 `p1-tests.local.env` 的 migrator/runtime 测试 URL），不自动应用迁移。当前本地开发库已在任务 4.4 的受控备份/恢复验证后应用到 0003（live Identity 未重启/未切换），迁移版本以 `_sqlx_migrations` 为准。任务 4.3 的会话/撤销实现不新增迁移，仍基于 0001/0002；其真实 PostgreSQL/Redis 结果（12/12）见 任务 4.3 证据。`auth_integration` 在任务 4.4 后为 16/16（含公开资料/批量、权限与字段负向、205 条用户 fixture 管理员检索/账户检查、1/5/10 并发 PATCH）；任务 4.5 后为 21/21（新增全局接收设置、命令 CRUD/排序/上限、配置 CRUD/字段负向、125 条配置分页/过滤/游标、1/5/10 并发冲突/删除与命令 100 上限竞争）；任务 4.6 后为 25/25（新增通知账号创建/无凭据/登录拒绝、搜索/分页/过滤/allowlist/get 边界、等级 0..4/凭据/活跃会话冲突/自升拒绝、内部发送者资格与 caller 权限）；任务 4.7 后为 26/26（新增在线状态 HTTP 输入/存在性与 Realtime caller `users/batch`/票据 `platform` 回归）；任务 4.8 后为 27/27（新增内部资料/接收设置新鲜度、caller 作用域、输入与错误边界）；任务 9.6 后为 29/29（新增 Notifications caller 的 `sessions/status-batch`、1000 项/256KiB 边界与撤销/强制下线覆盖）。任务 4.7 的真实 presence 双 Gateway E2E（私有真实 NATS、真实双 Gateway、真实 PostgreSQL/Redis 与进程内真实 Identity router）见 任务 4.7 证据。任务 4.8 的跨服务资料/设置读取与库权限审计见 任务 4.8 证据。任务 4.9 的内部同步读取、分页失败恢复与真实双 Gateway E2E 见 任务 4.9 证据；本轮只执行定向 Identity 用例，未重跑完整 `auth_integration`，不以历史 29/29 冒充新增后全量。

`SYNCWAVE_TEST_*` / service env 缺失明确非零失败，不 skip、不 mock。S2 安全负向 fixture 为 `syncwave-web/tests/fixtures/auth-negative-baseline.test.mjs`（故意失败，不包含在 `pnpm test`）；真实入口预算脚本为 `tests/fixture/auth_budget.mjs`（按真实 HTTP 调用每个公开接口 ≥20 次、密码操作 ≥100 次、refresh/WS 票据 1/5/10 并发档各 100 次）。本地执行：`node --env-file=identity.local.env tests/fixture/auth_budget.mjs`。

## S3 Collaboration 房间与消息（`p1-collaboration-message`）

- 外部：`POST /v1/rooms`、`GET /v1/rooms`、`GET /v1/rooms/{room_id}`、`GET/POST /v1/rooms/{room_id}/members`、`DELETE/PATCH /v1/rooms/{room_id}/members/{user_id}`、`POST/GET /v1/rooms/{room_id}/messages`、`PUT /v1/rooms/{room_id}/read`。外部 access token 每次经真实 Identity `sessions/verify` 验证；成员存在性经 Identity `users/batch`（100 分块）检查；不接受伪造 user/caller 头。
- 内部：`POST /internal/v1/rooms/{room_id}/messages`、`PUT /internal/v1/rooms/{room_id}/read`，只接受 `SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN` 的 Realtime caller；与外部入口复用同一业务事务/权限/幂等/可见性。
- 真实事务：direct 相同用户对唯一且成员不可变；group owner/member 与 500 active 上限；移除/禁言/退出校验 `expected_epoch`，重入分配新 epoch/join_seq；消息在房间行锁内分配连续 `room_seq`、同事务写 message/`room_events`/`message.created` Outbox 并推进发送者已读；提交后才返回最小 ACK；相同 `(room_id,sender_id,client_msg_id)` 同指纹返回原 ACK，异指纹 409。`before_seq`/`after_seq` 可见历史与单调已读；S3 本身不实现编辑/撤回/after_change，S5 在既有表上扩展。
- Outbox：`room.created`、`room.member.changed`、`message.created` 源行和 `room.added`/`room.removed` 控制事件在同一事务写；`status=pending`。S3 本身不发布 JetStream；S4 的 Worker/Realtime 才消费这些源行，不在业务事务内访问网络。
- 测试与预算：`cargo test -p syncwave-collaboration --features integration --test room_message_integration --locked -- --test-threads=1` 覆盖真实 PG/Identity、direct/group、epoch、幂等、历史/已读、1/5/10 同 key/连续 room_seq、发送与成员竞争、真实数据库约束回滚；`tests/fixture/collaboration_budget.mjs` 真实 HTTP 调用每个公开/内部接口 ≥20 次，并跑 1/5/10 档各 100 次同 key、连续序号和成员增删禁言；`tests/fixture/collaboration_negative_baseline.test.mjs` 是故意失败的 4 项安全基线（陈旧 epoch、同 key 异内容、禁言后新 key、已读倒退），不纳入正常测试 glob。
- 本地预算：`node --env-file=collaboration.local.env tests/fixture/collaboration_budget.mjs`；需要真实 Identity/Collaboration 服务、`SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN` 和可解析的 `SYNCWAVE_IDENTITY_INTERNAL_URL`。真实集成测试用 `collaboration.local.env` 与 `p1-tests.local.env`，不 skip/mock。

## S4 Realtime/Outbox（`p1-realtime-delivery`）

- **Outbox Worker**：`collaboration-outbox` 使用真实 PostgreSQL runtime 行锁/租约领取 `outbox_events`，`claim_generation` fencing，真实 JetStream publish ack 后才标 `published`；默认 lease 30s、poll 500ms、batch 50、publish timeout 5s、max attempts 5、退避 1/2/4/8s（cap 30s），测试 env 可在校验范围覆盖。未知事件类型/编码失败立即保留 `failed` 记录；发布失败有界重试。信封字段与 subject 映射为 `event_id/event_type/schema_version/aggregate_id/aggregate_version/occurred_at/trace_id/data`，`Nats-Msg-Id=event_id`。
- **JetStream**：显式 setup 入口 `cargo run -p syncwave-platform --example nats_p1_setup --locked`（setup 凭据）创建/更新 `SYNCWAVE_COLLABORATION_EVENTS`（`events.collaboration.>`，7d/64MiB/256KiB，duplicate window 120s）、`SYNCWAVE_REALTIME_DLQ`（`events.realtime.dlq`，7d/32MiB）及 durable pull consumer `realtime-router`（deliver new、explicit ack、ack wait 30s、max deliver 10）。`message.updated` 使用预留的 `events.collaboration.message.updated`；业务服务不隐式创建 stream；Core `delivery.node.<node_id>` 不进入业务 stream。`examples/nats_p1_inspect.rs`/`nats_p1_delete_stream.rs` 是受控只读/故障注入 fixture，不用业务服务凭据。
- **Router**：真实消费 `SYNCWAVE_COLLABORATION_EVENTS`；按原消息 `room_seq > join_seq`、active membership、`acl_version` 过滤；本地成员缓存最大陈旧 5s，缺失/版本落后/超时回源真实 Collaboration `GET /internal/v1/rooms/{id}/membership-snapshot`；Redis 用户/节点租约读取失败 fail-closed；按 node 发布 Core `delivery.node.<node_id>`。毒/不支持事件和达到 5 次路由失败的事件先真实 DLQ ack 再 ACK 原事件；DLQ 失败不 ACK 原事件。
- **Gateway**：`GET /ws?ticket=` 升级前真实调用 Identity `ws-tickets/verify`；缺失/坏票/过期/重放/撤销 → 401，Identity 或 Redis 故障 → 503，非法 Origin → 403；成功后建立 Redis connection/user/node 租约并发送 `connection.ready`。WS 帧版本 2 严格 schema：客户端 `message.send`/`message.read`/`ping`；服务端 `connection.ready`/`message.persisted`/`message.created`/`message.updated`/`read.updated`/`pong`/`error`；`message.send`/`message.read` 真实调用 Collaboration 内部发送/已读入口，不复制业务规则。所有 user/room/message/connection 等实体/资源 ID 为十进制 Snowflake BIGINT 字符串；connection ID 与节点 generation 由 Gateway 生成。每连接独立 writer 与有界队列（默认 256 帧/1MiB），队列满/写入超时/慢客户端按 1013 关闭，输入超限 1009，协议错误 1008，撤销 4401，空闲 4408，正常/退出 1000/1001。定期每 20s 调 Identity sessions/status，撤销发现窗口目标 ≤30s。
- **内部接口**：Identity `POST /internal/v1/auth/sessions/status`（仅 Realtime caller，返回 `{active}`）；Collaboration `GET /internal/v1/rooms/{room_id}/membership-snapshot`（仅 Realtime caller，一个房间 share-lock 快照内返回 `acl_version` 与 active 成员）。两者不返回 token/资料/跨库数据。
- **配置/启动**：新增 `SYNCWAVE_REALTIME_NATS_USER=realtime`、`SYNCWAVE_OUTBOX_NATS_USER=outbox`、Realtime 的 `SYNCWAVE_BUSINESS_REDIS_URL`（user `realtime`）、Gateway 的 `SYNCWAVE_NODE_ID`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 与内部 URL/token、可选 `SYNCWAVE_WS_*`/`SYNCWAVE_MEMBERSHIP_CACHE_MS`；示例见 `deploy/config/realtime.env.example`、`deploy/config/outbox.env.example` 与 `deploy/config/collaboration.env.example`。`SYNCWAVE_NODE_GENERATION` 不再由外部提供。Realtime 仍无 PostgreSQL 配置。
- **真实运行入口**（先 `cargo build --workspace --locked`；Runner 名为自己的 project 容器，不覆盖别人）：

```bash
# 一次性 Stream/Consumer provisioning（setup 用户；幂等）
rust cargo run -p syncwave-platform --example nats_p1_setup --locked
# Single Router / Outbox Worker（必须已有 Stream/Consumer）
docker run --rm --init --network syncwave-s1-20261215_default \
  --env-file realtime.local.env --mount type=volume,source=syncwave-s1-target,target=/target \
  rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57 \
  /target/debug/realtime-router
docker run --rm --init --network syncwave-s1-20261215_default \
  --env-file collaboration.local.env --mount type=volume,source=syncwave-s1-target,target=/target \
  rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57 \
  /target/debug/collaboration-outbox
# 两个 Gateway 用不同 SYNCWAVE_NODE_ID 和不同 SYNCWAVE_SNOWFLAKE_INSTANCE_ID；一个容器映射 17003，另一个映射宿主 17004
```

- **真实测试/预算入口**：`tests/fixture/realtime_smoke.mjs`（真实两 Gateway+单 Router 正常发送/ACK/幂等/冲突/已读/非成员）、`realtime_membership.mjs`（加入/移除/重入 join_seq）、`realtime_security.mjs`（票据重放/Origin/关闭码/会话撤销）、`realtime_dependencies.mjs`（Identity/Collaboration 故障恢复）、`realtime_limits.mjs`（短租约心跳、`SYNCWAVE_WS_QUEUE_BYTES=2048` 的 1013 和带连接优雅退出 1001/exit 0）、`realtime_ticket_expiry.mjs`（真实 60s 过期 401）、`realtime_redis_outage.mjs`（Redis 停机 503）、`realtime_lease_probe.mjs`（心跳后 Redis lease TTL 与 user/node 索引）、`realtime_budget.mjs`（100 次真实票据消费；1/5/10 档各 100 次 WS send/read，Observed message.created 全量）。负向基线 `realtime_negative_baseline.test.mjs` 故意断言“消费过的票据可重放/未知版本不关闭会成功”，应 2/2 失败。Outbox/Router 故障脚本与证据见 S4 证据目录。
- **仍属 S6**：消息编辑、React 聊天页与 S6 客户端待发/合并/校准仍未实现；S5 的独立校准目前由协议级 Node 夹具验证，不冒充 S6 UI。
- **S4 自测证据**：[S4 REPORT](../docs/engineering/evidence/p1/S4/20261216-s1/REPORT.md)（含真实 Outbox/Router/Gateway、故障注入、预算、独立数据库/Stream 终态、失败分母与环境注记；最终独立验收仍在 S7）。

## S5 同步恢复与早期撤回（`p1-sync-recovery`）

- **外部入口**：Realtime BFF `GET /v1/sync?since=<opaque>&limit=<n>` 先以真实 Identity `sessions/verify` 认证 Bearer access token，再以 Realtime 服务身份和受控 `X-Syncwave-User-Id/Device-Id/Session-Id` 调用 Collaboration `GET /internal/v1/sync`；BFF 不读 PostgreSQL、不复制控制/目录规则。Collaboration 同端口提供 `GET /v1/rooms/{room_id}/messages?after_change=<opaque>&limit=` 与 `POST /v1/rooms/{room_id}/messages/{message_id}/recall`。任务 2.4/2.5 已收口唯一最终 `/v1/sync` v5 服务端组合 token 与 13 个权威页段（`control`/`rooms`/`conversations`/`profile`/`user_commands`/`client_configs`/`groups`/`group_members`/`group_join_requests`/`contacts`/`friend_requests`/`blocks`/`sticker_favorites`）；通知接收设置由 profile/conversations 承载，旧 v1-v4 token 分支不保留，详见 任务 2.4/2.5 证据。
- **同步 token**：Collaboration 用必填 `SYNCWAVE_SYNC_TOKEN_SECRET` 做 HMAC-SHA256，`v2.<base64url(payload)>.<base64url(signature)>`，绑定 user/device/session、kind、协议版本、H/扫描位置；token payload/游标中的实体 ID 为十进制 Snowflake 字符串，旧 v1/UUID token 不兼容；Realtime 不持有该密钥。token 不塞 per-room 消息 cursor，不维护服务端 per-device 投影。无 `since` 从保留控制日志 floor 起点初始化；有 `since` 固定 H 分页、全部 visible active 房间按 `room_id` keyset 枚举，控制/目录任何一侧过滤空页仍推进。损坏/跨身份 token → 400 `invalid_cursor`；floor/上界/版本不连续 → 409 `reset_required`，错误带 `reset_scope=sync`。
- **房间恢复**：history 模式在同一只读快照返回 `change_token` baseline；`after_change` 用 token 固定 U、按 `room_events.change_seq` 扫描 `(L,U]`，返回去重后的当前最新消息/tombstone，按当前 epoch 与原 `room_seq > join_seq` 过滤；过滤空页也推进 next。epoch 改变、日志 floor 缺口或上界回退返回 409 `reset_required`/`reset_scope=room`；非成员 403 `not_room_member`；错误 token 400 `invalid_cursor`。
- **早期撤回**：`POST .../recall` 仅原发送者在当前 active membership 且消息可见时成功；同房间锁顺序下递增 `messages.version`、清空正文、写 `recalled_at/recalled_by`、递增 `rooms.last_change_seq`、写 `room_events` 和 `message.updated` Outbox，保持 `room_seq/client_msg_id/request_hash/created_at` 与原最小 ACK 不变；重复/并发撤回幂等，非 sender/不可见/已移除/缺失分别返回冻结错误。`mute` 不阻止撤回已可见消息。P1 不实现编辑。
- **实时事件**：Outbox 映射 `message.updated -> events.collaboration.message.updated`；Router 以事件 `message_id` 为 aggregate、按当前成员快照和原 `room_seq` 过滤，Gateway 转发 `message.updated` 节点帧；payload/frame 不含原正文。Realtime 的 `message.updated` 不改变加入前可见性。
- **reset/保留**：S5 不新增业务表/迁移、不新增自动日志清理 Worker；以现有 `user_control_events`/`room_events` 保留 floor 检测裁剪，P1 物理清理与 S7 组合验证另在后续阶段授权。
- **独立校准合同（S5 冻结，S6 实现 UI）**：正常 WS 事件不触发 HTTP sync；独立任务基础间隔 30s、±20% 抖动、最大陈旧窗口 90s；每轮最多 4 个 `limit=50` 的 sync 页、1 个 sync 在途、最多 2 个 room `after_change`；客户端待合并缓冲 256 帧/1MiB/30s，超限保留旧 cursor 并在下一轮继续。协议级夹具以客户端边界丢弃最后一条变化模拟健康 WS 漏尾，真实 `/v1/sync` 摘要发现后在窗口内补拉。
- **测试入口**（需真实 Identity/Collaboration/Realtime/Outbox/Router/Gateway 与本地 env）：

```bash
node tests/fixture/sync_smoke.mjs
node tests/fixture/sync_pagination.mjs
node tests/fixture/sync_low_id_late.mjs
node tests/fixture/sync_reset_trim.mjs
node tests/fixture/sync_epoch_filter.mjs
node tests/fixture/sync_recall_realtime.mjs
node tests/fixture/sync_ack_recall.mjs
node tests/fixture/sync_calibration.mjs
node tests/fixture/sync_dependencies.mjs
node tests/fixture/sync_budget.mjs
```

  - `sync_negative_baseline.mjs` 故意断言 5 个错误假设（H 提前提交、空页不推进、旧 epoch 覆盖、WS 代替 mutation扫描、忽略页预算），应 5/5 失败、exit 1；不纳入正常通过 glob。证据见 [S5 REPORT](../docs/engineering/evidence/p1/S5/20261216-s1/REPORT.md)。
  - S5 自测包含真实 PostgreSQL/Identity/NATS/Outbox/Router/Gateway、日志前缀裁剪 reset、过滤空页、epoch reset、撤回原键/并发/移除重入、`message.updated` 无正文路由、30s±20% 校准与 1/5/10 预算；最终独立验收仍在 S7。

## 真实 Compose 与 runtime

当前迁移基线调整了 Collaboration 0008–0013、Identity 0003、Files 0003 和 Notifications 0001–0002 的注释，并统一了一个群组检查约束的名称。SQLx 会校验迁移文件内容。已应用其中任一旧文件的数据库会返回 `VersionMismatch`，执行本修订的迁移前需先确认该环境的数据库迁移方案。

```bash
cp deploy/config/development.env.example .env
# 编辑自己的.env，选择新的非生产凭据；示例均明确为开发，不能直接投产。
docker compose -p syncwave-p1 --env-file .env -f deploy/compose/docker-compose.dev.yml config
docker compose -p syncwave-p1 --env-file .env -f deploy/compose/docker-compose.dev.yml up -d
docker compose -p syncwave-p1 --env-file .env -f deploy/compose/docker-compose.dev.yml ps
```

默认端口占用时，不停止别人，先核对新端口，再在自己的 `.env` 修改 `SYNCWAVE_PG_PORT`、`SYNCWAVE_REDIS_PORT`、`SYNCWAVE_NATS_PORT`。本次lead采用：

```dotenv
SYNCWAVE_PG_PORT=25432
SYNCWAVE_REDIS_PORT=26379
SYNCWAVE_NATS_PORT=24222
```

```bash
docker compose -p syncwave-s1-20261215 --env-file .env -f deploy/compose/docker-compose.dev.yml config
docker compose -p syncwave-s1-20261215 --env-file .env -f deploy/compose/docker-compose.dev.yml up -d
docker compose -p syncwave-s1-20261215 --env-file .env -f deploy/compose/docker-compose.dev.yml ps
```

以下文档的 `-p syncwave-p1` 是默认示例；本次运行、restart、stop必须一致改为 `-p syncwave-s1-20261215`，不能误操作默认project。Compose变量只改变宿主映射，不自动改runtime/test URL：同步将自己的service环境和集成环境URL端口改为25432/26379/24222。容器内部依然5432/6379/4222；named volume由本次project隔离。所有命令输出/健康/资源证据以lead实际执行结果为准。

不要把可能包含插值凭据的完整 `compose config` 输出作为公开证据。当前必需环境以 `deploy/compose/docker-compose.dev.yml` 的 `:?` 与 `deploy/config/development.env.example` 为准（2026-12-19 共 **32** 个 compose 必需键）：PostgreSQL 管理/各服务 runtime 与 migrator 密码（Identity、Collaboration、Files、Social、Notifications）；Redis `health/fixture/identity/realtime/collaboration/realtime-push/notifications` 密码；NATS `health/fixture/outbox/realtime/setup/files/message-api/message-seq/message-persist/message-push/social/notifications` 密码；以及 MinIO root 用户/密码。示例与逐项说明见 [development.env.example](deploy/config/development.env.example)；NATS provisioning 使用独立的 [nats-setup.env.example](deploy/config/nats-setup.env.example)。不要使用示例值；密码选非空无空白的字母数字，Redis ACL生成使用此开发限制。修改PG密码只影响首次新卷初始化，不会改已有卷；不要为此清卷。已有 S1 卷新增 migrator 角色使用 `deploy/compose/provision-p1-roles.sh` 补齐。

任务 9.2 起 Compose Postgres 增加 Notifications 数据库/角色，新增必需环境 `NOTIFICATIONS_DB_PASSWORD`、`NOTIFICATIONS_MIGRATOR_PASSWORD`（示例见 `deploy/config/development.env.example`）。`postgres-init.sql`/`provision-p1-roles.*` 幂等补齐数据库角色，不删除数据库或表、不输出密码；服务配置见 `deploy/config/notifications*.env.example`。

任务 9.3 起 Compose NATS/Redis 增加 Notifications 用户必需环境 `NATS_NOTIFICATIONS_PASSWORD`、`REDIS_NOTIFICATIONS_PASSWORD`：Redis `notifications` 用户只授权 `syncwave:notification:*`（PING/GET/SET/DEL/过期/EVAL 等 ownership 所需命令），NATS `notifications` 用户只消费 `events.notification.intent.>` 并发布 `events.notification.dlq.>`，`realtime-push` 增加发布 intent 权限。流/consumer 不由服务隐式创建，必须由 `nats_p1_setup` 显式 provisioning；`notifications-worker` 使用同一 notifications NATS 凭据与 Redis URL。完整必需环境以 compose 的 `:?` 与 `deploy/config/notifications*.env.example` 为准。任务 9.4 起 `realtime-push` 生成 `notification.offline_push` 意图的 `intent_id` 需要 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID`；该值必须与 Gateway 和其他 Push 进程在 Realtime 命名空间内不同（示例见 `deploy/config/message-push.env.example`）。任务 9.5 起 `notifications-worker` 另需 Notifications 数据库 runtime、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 与 Identity/Collaboration/Realtime 内部 URL/token；Identity、Collaboration、Realtime 分别新增入站 `SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN`、`SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN`、`SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN`，必须分别与 worker 的三个 `SYNCWAVE_*_SERVICE_TOKEN` 同值且彼此不同，示例见各服务 env example 与 `deploy/config/notifications.worker.env.example`。任务 9.6 起 `notifications-server` 另需 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、Identity 内部 URL 与 Notifications caller token（用于真实会话认证/状态复核）及 `SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS`；server/worker 的 Notifications Snowflake 实例号必须不同，且 provider 统一由该变量启用，示例见 `deploy/config/notifications.env.example`。任务 9.7 起启用 provider 还需完整 FCM/GeTui/JPush 与 iOS push 配置并在 server/worker 启动校验；worker 新任务按启用 provider 过滤。真实供应商 HTTP 成功路径须使用真实凭据；当前环境未提供凭据时按 blocked 记录，不以 dummy/mock 代替。任务 9.8 起 worker 另支持 `SYNCWAVE_NOTIFICATIONS_TASK_MAX_ATTEMPTS`、`SYNCWAVE_NOTIFICATIONS_TASK_INITIAL_BACKOFF_MS`、`SYNCWAVE_NOTIFICATIONS_TASK_MAX_BACKOFF_MS`、`SYNCWAVE_NOTIFICATIONS_TASK_LEASE_MS`、`SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS`（默认/边界见 worker env example 与 config 单测）；`notifications-ops` 只使用 `SYNCWAVE_POSTGRES_URL` 的 Notifications runtime 角色，不初始化 HTTP 服务或提供普通用户入口。

PG管理员 `syncwave_fixture_admin` 只用于初始化/角色补齐，自身database同名。两 runtime `syncwave_*_runtime` 与两 `syncwave_*_migrator` 均为 NOSUPERUSER/NOCREATEDB/NOCREATEROLE；runtime 只 CONNECT 自己库并拥有 P1 业务表 DML（不能 DDL/跨库/临时表），migrator 仅对自己的库有 schema CREATE/迁移用权限，密码只能通过显式迁移入口使用。P1 核心表已建（Identity 4 张、Collaboration 8 张）；runtime 启动不自动迁移。PUBLIC 对两个业务库/admin库/postgres/template1 CONNECT 已撤销，public schema 不允许 PUBLIC CREATE；Redis default用户关闭，health只有PING，fixture仅 `syncwave:fixture:*` 的PING/SET/GET/TTL/DEL，identity仅 `syncwave:identity:*` 的 PING/SET/GETDEL/TTL，realtime仅 `syncwave:realtime:*` 的 PING/GET/SET/DEL/EXPIRE/TTL/SADD/SREM/SMEMBERS。NATS一个隔离开发 account，health只允许 `$JS.API.INFO` publish和 `_INBOX.>` subscribe；fixture可操作自己的Core prefix和JS API/ACK；outbox只发布业务事件与最小 Stream INFO并订阅 `_INBOX.>`；realtime可发布 `presence.user.>` 并订阅 `delivery.node.>`、`presence.user.>` 与 `_INBOX.>`；`realtime-push` 使用独立凭据负责消息流 consumer/ACK；setup只以 `$JS.API.>` 和 `_INBOX.>` 做显式 Stream/Consumer provisioning。JS API权限不是生产细粒度ACL完整方案，fixture可管理该隔离account的stream，测试代码只动自己prefix/name。NATS file store持久卷，不声明HA。

三个独立终端运行；先复制对应示例到未提交本地文件并同步实际密码：

```bash
cp deploy/config/identity.env.example identity.local.env
cp deploy/config/collaboration.env.example collaboration.local.env
cp deploy/config/realtime.env.example realtime.local.env
# 本地.env文件不要提交；Docker直接加载对应service环境。
docker run --rm --init --network host --name syncwave-p1-identity \
  -v "$PWD:/workspace" -w /workspace -v syncwave-p1-cargo-registry:/usr/local/cargo \
  -v syncwave-p1-cargo-target:/cargo-target -e CARGO_TARGET_DIR=/cargo-target \
  --env-file identity.local.env rust:1.93.0-slim-bookworm cargo run --locked -p syncwave-identity --bin identity-server
# 另外两个用同样挂载，分别env-file/package/bin:
# collaboration.local.env / syncwave-collaboration / collaboration-server
# realtime.local.env / syncwave-realtime / realtime-gateway
```

三个 `cargo run` 需先一次 build，否则会争Cargo锁；只运行既有构建结果可在Docker内使用 `/cargo-target/debug/<bin>` 代替 cargo run。不要同时格式化/构建。正式同镜像三个entry（锁文件存在后）：

```bash
docker build -t syncwave-p1-services:dev .
docker run --rm --init --network host --env-file identity.local.env syncwave-p1-services:dev identity-server
docker run --rm --init --network host --env-file collaboration.local.env syncwave-p1-services:dev collaboration-server
docker run --rm --init --network host --env-file realtime.local.env syncwave-p1-services:dev realtime-gateway
```

上述 Dockerfile 构建/运行是可选部署骨架入口；本项目 S1 的冻结门禁 K01–K14 不要求镜像构建或生产部署，本轮也没有把该命令记为已通过。执行它属于后续明确授权的部署/发布工作，不能据此宣称生产可用。

runtime默认非root。无自动业务迁移。退出用Ctrl+C或Linux SIGTERM，停止接入、取消在途ready并限5s释放资源。Docker内实际信号测试优先直接运行已编译bin，使信号不被Cargo父进程截留；`docker stop --time 6 <自己明确容器名>` 发TERM后不能将超时KILL当通过。不得停止已有他人容器。

## 注册测试与真实集成

Cargo自动发现 platform 的顶层 `tests/rules.rs`（含迁移 URL 角色/数据库校验）与 `tests/http_contract.rs`；后者用真实 HTTP 和受控 TCP 测试 live/optional/timeout/noRetry/端口释放，只证明 adapter contract，**不是 PG/Redis/NATS 真实语义**。`tests/real_dependencies.rs` 以及 Identity/Collaboration 的 `migration_contract`、`schema_contract` 为显式 `integration` feature 入口。真实数据库用例必须真实连接 PG，不默认 ignore 或 silent skip；需要先执行显式迁移，或使用已迁移的同一项目开发库。

在自己的 `.env` 添加（请替换对应密码，URL密码须percent-escape）：

```dotenv
SYNCWAVE_TEST_IDENTITY_POSTGRES_URL=postgres://syncwave_identity_runtime:<identity-runtime-password>@127.0.0.1:15432/syncwave_identity
SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL=postgres://syncwave_collaboration_runtime:<collaboration-runtime-password>@127.0.0.1:15432/syncwave_collaboration
SYNCWAVE_TEST_REDIS_URL=redis://fixture:<redis-fixture-password>@127.0.0.1:16379/
SYNCWAVE_TEST_NATS_URL=nats://127.0.0.1:14222
# 真实 migrator 连接（独立角色，不用于 runtime）:
SYNCWAVE_TEST_IDENTITY_MIGRATE_POSTGRES_URL=postgres://syncwave_identity_migrator:<identity-migrator-password>@127.0.0.1:25432/syncwave_identity
SYNCWAVE_TEST_COLLABORATION_MIGRATE_POSTGRES_URL=postgres://syncwave_collaboration_migrator:<collaboration-migrator-password>@127.0.0.1:25432/syncwave_collaboration
```

```bash
rust cargo test -p syncwave-platform --features integration --test real_dependencies --locked -- --list
rust cargo test -p syncwave-platform --features integration --test real_dependencies --locked -- --test-threads=1
# 迁移后运行核心表约束、权限与迁移重复执行测试（真实PG，无mock）:
rust cargo test -p syncwave-identity --features integration --test schema_contract --locked
rust cargo test -p syncwave-identity --features integration --test migration_contract --locked
rust cargo test -p syncwave-collaboration --features integration --test schema_contract --locked
rust cargo test -p syncwave-collaboration --features integration --test migration_contract --locked
```

必需环境缺失明确panic非零，不skip。真实PG metadata/越库拒绝各10次，pool1/5/10档每worker20次；Redis20次PING/TTL读写并清理自己随机prefix；Core20次真实收发；JS20次PubAck/file-backed/durable消费double ACK，删除自己随机stream。错Redis/NATS凭据3组。Identity 的 `migration_contract` 额外使用 `PG_ADMIN_PASSWORD` 创建/删除隔离数据库，按 0001–0003 全量、0002 旧数据升级、约束/无外键/runtime 权限验证迁移；不修改当前业务库。测试不创建业务表，不以mock证明PG。真实PG错凭据/运行中故障/恢复和全部K06预算由外部验收矩阵执行，不能拿这个基础测试计数替代。

Collaboration 的 `migration_contract` 由任务 5.2 扩展到 0009：首个用例对已授权的本地开发库执行前向迁移（任务 5.2 在备份/恢复校验后应用 0009，未重启/切换 live 服务），其余用例使用隔离临时库覆盖 0001–0009 全量、0002 旧数据升级、无外键、关系/房间数据保留、约束、索引与 runtime 权限；`schema_contract` 同步覆盖 0009。Identity 的 `migration_contract` 不修改当前业务库。

### JetStream真实本地重启：两轮

example 是独立实际入口，prepare只声明准备，不声称重启通过。每轮一个新 `SYNCWAVE_FIXTURE_ID`，先prepare、root明确只restart本project的nats、再resume20条durable读取/ACK并删除该stream：

```bash
# rust函数会读取.env，追加以下两变量（每轮ID独立）:
# SYNCWAVE_FIXTURE_ID=attempt1_round1
# SYNCWAVE_FIXTURE_PHASE=prepare
rust cargo run -p syncwave-platform --example jetstream_restart_fixture --locked
docker compose -p syncwave-p1 --env-file .env -f deploy/compose/docker-compose.dev.yml restart nats
# 将.env的PHASE改为resume；真实等待nats恢复，不重试fixture业务操作。
rust cargo run -p syncwave-platform --example jetstream_restart_fixture --locked
# 第二轮使用attempt1_round2重复以上三个入口。
```

### HTTP/故障与K01–K13入口

```bash
curl -fsS http://127.0.0.1:17001/health/live
curl -sS -i http://127.0.0.1:17001/health/ready
curl -fsS http://127.0.0.1:17001/metrics
for workers in 1 5 10; do
  for endpoint in live ready; do
    python3 tests/fixture/health_probe.py --service identity --port 17001 --endpoint "$endpoint" --workers "$workers" --attempts 20
    python3 tests/fixture/health_probe.py --service collaboration --port 17002 --endpoint "$endpoint" --workers "$workers" --attempts 20
    python3 tests/fixture/health_probe.py --service realtime --port 17003 --endpoint "$endpoint" --workers "$workers" --attempts 20
  done
done
# 每种依赖故障各10次，root仅stop/start本project指定服务；两轮恢复。
# 必需故障: --expected-status 503 --expected-health unavailable --attempts 10
# 可降级故障: --expected-status 200 --expected-health degraded --attempts 10
# live仍200/ok，未依赖服务仍ready200/ok。
```

脚本固定loopback无retry，保留全部attempt/HTTP失败/超时/状态/低样本分位/吞吐，非符合返回1。K01构建/边界；K02注册和同断言失败基线；K03/K06无配置/非法配置/坏凭据/不可达由独立进程环境变体执行（至少三组）；K04/K05真实HTTP和指定故障恢复；K07/K08真实集成和重启；K09至少3轮真实TERM/Ctrl+C含在途请求；K12至少10分钟真实运行CPU/RSS/pool/请求指标，前后5次采样，由验收矩阵执行并保留证据，不把短测试当资源窗口。K10/K11桌面独立工程负责；K13独立验收/命令/环境/原始证据。

已补充可复现的本地夹具（只操作独立容器/端口和自己的项目资源）：

- `tests/fixture/graceful_exit_fixture.sh <证据目录>`：3轮×3服务的真实 `docker stop`/SIGTERM，含在途ready请求；记录退出码、OOM、耗时和响应数。
- `tests/fixture/k06_failure_fixture.sh <证据目录>`：错误凭据、归属本项目的TCP黑盒超时、必需依赖启动失败；各保留10次正式尝试。
- `tests/fixture/k06_probe_count_fixture.sh <证据目录>`：用真实 PostgreSQL 语句日志和 NATS 黑盒连接日志，对 10 次显式 ready 调用核对依赖侧探测次数，并在退出时恢复 PostgreSQL 日志设置。
- `tests/fixture/k12_sustained_fixture.py <证据目录>`：≥10分钟观测，使用1/5/10持续工作者档；窗口内停止/恢复项目自己的Redis并优雅重启Realtime应用，保存资源与分档请求统计。
- `tests/fixture/k02_failure_baseline_inner.sh`：只在Rust验证容器内运行；复制到 `/tmp` 后故意破坏一条断言证明测试能失败，并使用独立 `/tmp` target，不写回仓库源或污染真实target。
- `tests/fixture/identity_session_fixture.sh <expire-access|state|revoke> <username>`：仅本地真实 `syncwave_identity` PostgreSQL 的测试 fixture；验证会话过期/刷新后轮换/撤销终态，用户名经白名单校验，不输出密码或 token。
- `tests/fixture/auth_budget.mjs`：真实 HTTP 入口预算/并发探针；要求 `SYNCWAVE_IDENTITY_SERVICE_*_TOKEN` 并连接真实服务，记录 1/5/10 档 refresh 与一次性票据并发及全部失败分母。
- `tests/fixture/auth_redis_failure.mjs`：停止/恢复本项目真实 Redis，验证 WS 票据返回 503 `dependency_unavailable` 后恢复 200；只操作自己的项目容器。
- `tests/fixture/collaboration_budget.mjs`：真实 HTTP 预算/并发探针；每个公开/内部房间接口 ≥20 次，same-key、连续 room_seq 和成员增删禁言在 1/5/10 档各 100 次，要求真实 Identity 服务。
- `tests/fixture/collaboration_negative_baseline.test.mjs`：S3 故意失败安全基线（陈旧 epoch、同 key 异内容、禁言后新 key、已读倒退）；应 4/4 失败，不纳入正常测试。
- `services/collaboration/tests/identity_failure_integration.rs`：真实网络拒绝测试；Identity 端点不可达时 Collaboration 返回安全 503，不使用 mock Identity。

当前代码不提供自动破坏环境或全账户清理脚本。fixture cleanup只删除随机Redis key和自己JS stream；Compose停止仅 `docker compose -p syncwave-p1 --env-file .env -f deploy/compose/docker-compose.dev.yml stop`（执行者先核对本project），保留数据卷，不`down -v`。未测项必须列failed/blocked，不因README或build存在标passed；不提交/发布/归档。

## Social Moments（2026-12-18）

- 新服务 `services/social`：`social-server`（17006）、`social-migrate`、`social-outbox`；数据库 `syncwave_social`，运行时/迁移角色 `syncwave_social_runtime` / `syncwave_social_migrator`。配置示例为 `deploy/config/social*.env.example`，服务说明见 `services/social/README.md`。
- Identity/Collaboration/Files 的窄扩展：Identity 增加 Social caller token；Collaboration 增加仅 Social caller 可用的 `friend-snapshot`/`friend-status`；Files 增加 `moment` 上传用途、`moment`/`moment_cover` 引用类型、`purpose=moment` 的 Social issuer grant，并由 Files Worker 将 Social 引用校验路由到 Social。
- `postgres-init.sql`、`provision-p1-roles.*`、`docker-compose.dev.yml` 与 `nats.conf` 已包含 Social 数据库/角色/NATS 用户配置。NATS `social` 用户只允许发布 `events.files.file_reference.>` 及必要的 JetStream INFO/ack 权限。
- 验证入口：`services/social/tests/*` 真实依赖测试；隔离证据、种子、EXPLAIN、性能与故障矩阵脚本在 `docs/engineering/evidence/social-moments/20261218-apply/`。见该目录的脚本与日志；未完成/阻塞项以报告为准。

## Notifications（2026-12-19，任务 9.2/9.3/9.4/9.5/9.6/9.7/9.8/9.9/9.10/9.11）

- 新服务 `services/notifications`：`notifications-server`（默认端口 17004）、`notifications-migrate`、`notifications-worker`、受信运维 `notifications-ops`（无 HTTP）；数据库 `syncwave_notifications`，角色 `syncwave_notifications_runtime`/`syncwave_notifications_migrator`。配置示例为 `deploy/config/notifications*.env.example`，服务说明见 `services/notifications/README.md`。
- 任务 9.2/9.3 已增加 Notifications 数据库/角色与 `NOTIFICATIONS_DB_PASSWORD`/`NOTIFICATIONS_MIGRATOR_PASSWORD`，以及 Notifications NATS/Redis 用户与 `NATS_NOTIFICATIONS_PASSWORD`/`REDIS_NOTIFICATIONS_PASSWORD`；未应用到 live 卷。`nats_p1_setup` 创建 `SYNCWAVE_NOTIFICATION_INTENTS`/`SYNCWAVE_NOTIFICATION_DLQ` 和 16 个 `notification-intent-<shard>` durable consumer；服务启动/readiness 要求 `notifications_nats_setup`/`notifications_redis`，worker 以 `syncwave:notification:owner:<shard>` 持有分片所有权。未 provisioning 时启动失败。
- 任务 9.4 已由 `realtime-push` 生产持久离线意图（§11 证据）；任务 9.5 已实现 `notifications-worker` 真实消费、0002 迁移（`notification_intents.shard`/`offline_push`）、任务幂等、token/接收设置/成员消息资格/在线前台复核、pending 窗口与 DLQ；新增三个 Notifications 入站 token 和 Identity/Collaboration/Realtime 内部接口见上表与服务 README。worker 启动会校验 PostgreSQL schema、NATS setup、Redis 所有权与依赖 URL/token 配置，不调用 provider、不写 notification_attempts（这是 9.5 边界；9.8 已接通 provider/attempts）。
- 任务 9.6 已实现 `notifications-server` 的真实 Bearer session 认证与 `GET/PUT/DELETE /v1/push/tokens*`、`GET/PUT /v1/push/badge`，令牌域分隔 SHA-256、幂等/轮换/冲突/旧会话重绑与 provider 启用开关；Identity 增加 Notifications-only `sessions/status-batch` 并允许 Notifications 调 `sessions/verify`，worker 在现有复核顺序中增加会话批量检查（失效 token/task，依赖失败 fail-closed）。未新增迁移，仍使用 0001 的 `push_tokens`/`push_device_states`；响应不返回 token 原文。
- 任务 9.7 已实现 FCM/GeTui/JPush 真实 HTTP 适配器与可测试的响应分类：FCM service-account RS256 JWT→OAuth token 缓存、v1 单设备 send；GeTui SHA-256 鉴权与 `/push/single/cid` 单设备 send；JPush Basic 鉴权、registration_id 单设备 send。server/worker 启用 provider 时校验完整配置与 FCM 凭据；worker 只按启用 provider 为新 intent 建 task。分类覆盖 success/retryable/permanent/invalid_token/unknown 与稳定错误码；没有真实凭据时真实供应商成功路径按 blocked 记录。worker 任务 lease/attempts/重试/终态/DLQ replay 仍归 9.8，真实供应商成功/真机送达归 9.10。
- 任务 9.8 已实现 `notifications-worker` 的 provider 任务派发、租约/attempt、完整调用前复核、指数退避/终态、task DLQ 与受信 `notifications-ops` 的 stats/replay/discard；重复处理/重放幂等，旧 queued provider-disabled task 跳过且不写 attempt；真实 provider 凭据/真机结果仍 blocked，本地 JPush 协议 stub 用于确定性状态机 E2E。
- 任务 9.9 已完成离线通知与消息主链解耦的真实验证：不新增 production 代码/迁移；在全新隔离 125 栈上启动真实 `collaboration-msgtransfer`/`msgpersist`、`realtime-push`、production `notifications-worker` 和真实 Realtime Gateway，真实用户经真实好友/群/消息 API 发送三条消息；Notifications worker 的 jpush push URL 指向本地未监听端口，以真实适配器记录 `provider_unavailable` 并进入 `retry_wait`（不使用成功 stub），而三条消息仍被接受、持久化为 room_seq=1,2,3 并经真实 Gateway WebSocket 全部在线推送；第一条故障积压后第二、三条仍通过；最终三条 jpush 任务为 retry_wait 且无成功 attempt。
- 任务 9.10 按环境 blocked 路径记录：当前未配置真实 FCM/GeTui/JPush 凭据，宿主无连接设备/无真实目标 token 或设备客户端，未产生真实供应商请求/响应或设备结果；9.7/9.8/9.9 的本地 stub/未监听端口故障注入不替代真实送达，本任务不构成真实送达通过。
- 任务 9.11 已完成 Notifications 运维收口：新增 [Notifications 健康/运维手册](../docs/engineering/im-notifications-runbook.md)，更新 server/worker/ops/migrate 与 development env 模板的 secret/runbook 指针；新增 `nats_setup_idempotency_e2e` 重跑 `nats_p1_setup` 两次验证 setup 幂等与 16 个 durable consumer/stream 配置保持；在隔离 126 栈复跑真实依赖启动、NATS、owner 重启、intent/task 恢复和 server/worker API 测试。
- 当前仍无真实 provider 送达验收结果（9.10 已按环境 blocked 记录），最终独立验收尚未执行。7.7 保留/销毁清理已实现并通过真实依赖验证；8.6 用户消息删除仍待上游任务，9.5/9.6/9.7/9.8/9.9/9.10/9.11 不伪称覆盖。任务 9.2/9.3/9.4/9.5/9.6/9.7/9.8/9.9/9.10/9.11 验证证据分别见 9.2 REPORT、9.3 REPORT、9.4 REPORT、9.5 REPORT、9.6 REPORT、9.7 REPORT、9.8 REPORT 与 9.9 REPORT、9.10 REPORT、9.11 REPORT。
## Windows 桌面语音输入

听写进程有独立的 WSS 入口 `/v1/dictation/live`。在现有 Identity 和听写进程上配置同一个专用的 `SYNCWAVE_IDENTITY_SERVICE_DICTATION_TOKEN`。该调用方只允许验证 access token 和检查会话状态。

启动 Linux 或 Windows 上的 `syncwave-dictation` 前，参照 [配置模板](deploy/config/dictation.env.example) 注入进程环境。将实际连接参数和百炼密钥保存在本地 `dictation.env` 或运行环境的密钥存储中。

| 配置 | 用途 |
| --- | --- |
| `SYNCWAVE_DICTATION_ADDR` | 监听地址，缺省 `127.0.0.1:17011` |
| `SYNCWAVE_DICTATION_IDENTITY_URL` | Identity 内部 HTTP 入口 |
| `SYNCWAVE_IDENTITY_SERVICE_DICTATION_TOKEN` | 独立的 Identity 调用凭据 |
| `SYNCWAVE_DICTATION_REDIS_URL` | 听写租约所用 Redis，授权 `SYNCWAVE_DICTATION_REDIS_PREFIX` 作用域下的脚本及读写 |
| `SYNCWAVE_DICTATION_QWEN_KEY` | 服务端百炼凭据 |
| `SYNCWAVE_DICTATION_QWEN_ENDPOINT` | 可选百炼区域 WSS 入口，默认中国内地 |
| `SYNCWAVE_DICTATION_QWEN_WORKSPACE` | 可选百炼业务空间 |
| `SYNCWAVE_DICTATION_CAPACITY` | 每进程有效会话上限，1–32，按实际供应商配额配置 |

运行 `cargo run --release -p syncwave-dictation`。对外配置 TLS 的 WSS 入口。真机配置及打包命令见 [桌面说明](../syncwave-web/README.md#windows-语音输入)。
