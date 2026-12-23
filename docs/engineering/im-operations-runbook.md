# Syncwave 配置、秘密与运行手册

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；对应任务：[im-core-capabilities 12.9](../../openspec/changes/im-core-capabilities/tasks.md#L164)。本手册与各服务 env 示例、[Rust 服务说明](../../syncwave-rust/README.md)、[Notifications 运行手册](im-notifications-runbook.md)、[WS v5 协议契约](im-ws-v5-protocol-contract.md) 和 [总体验收计划](im-core-capabilities-acceptance-plan.md) 配套；只描述当前唯一最终契约。验证证据见 任务 12.9 REPORT。

状态：本手册是配置/秘密管理、启动、停止、健康检查、重试/DLQ 的操作入口。**本手册不授权生产部署、live 重启/切换、清库、合并迁移、删除 stream/volume 或修改用户数据。** 真正执行这些操作前须取得明确授权并遵循变更流程。真实 FCM/GeTui/JPush 凭据与设备送达仍是独立 blocked 项（任务 9.10）；本地 stub/占位配置不能当作真实送达。

## 1. 范围与硬边界

- 覆盖当前工作区中对齐涉及的 HTTP 服务、独立数据库/角色、NATS JetStream、Redis ACL、对象存储、Migration/NATS setup 工具和 Worker。
- 不覆盖生产供应商凭据申请、真机设备、生产监控平台、组织/租户隔离、生产容量 SLO 或生产部署编排。`/metrics` 是技术观测入口，不是带身份控制的公网监控 API。
- 单一最终边界：服务只按当前最终协议/schema 启动；旧版本兼容、旧 token 读取、旧数据回填和双版本运行不是运维选项。过旧证据只作档案。
- 不得通过删除/重建业务数据库、清空 Redis、删除 NATS stream/consumer/volume 或绕开服务直接改业务表来“修复”问题。需要备份/恢复、迁移回滚或清空时按 [迁移规范](development-standards.md) 和数据授权流程执行。

## 2. 组件、入口与数据归属

HTTP 服务的 `/health/live` 只表示进程存活，`/health/ready` 执行真实依赖就绪探测（必需依赖失败 503；只有可降级依赖失败时 200 `degraded`），`/metrics` 为 Prometheus 文本。Worker 没有 HTTP 健康入口，应按启动日志、NATS consumer/ownership 与实际统计判断。

| 服务/工具 | 二进制 | 默认 HTTP/入口 | 配置模板 | 主要依赖与数据归属 |
|---|---|---|---|---|
| Identity | `identity-server` | `127.0.0.1:17001`；`GET /v1/*`；`/health/*`、`/metrics` | [identity.env.example](../../syncwave-rust/deploy/config/identity.env.example) | 自有 PostgreSQL、业务 Redis（WS 票据）；下游 Realtime presence 查询 |
| Collaboration | `collaboration-server` | `127.0.0.1:17002`；`/v1/*`、`/internal/v1/*`、`/health/*`、`/metrics` | [collaboration.env.example](../../syncwave-rust/deploy/config/collaboration.env.example) | 自有 PostgreSQL、业务 Redis、NATS；经内部 API 调用 Identity/Files/Social |
| Realtime | `realtime-gateway`、`realtime-push` | Gateway 默认 `127.0.0.1:17003`，WebSocket `/ws`；Push 无 HTTP | [realtime.env.example](../../syncwave-rust/deploy/config/realtime.env.example)、[message-push.env.example](../../syncwave-rust/deploy/config/message-push.env.example) | Realtime 不拥有业务 PostgreSQL；health Redis、业务 Redis、health/business NATS、Identity/Collaboration 内部 API |
| Notifications | `notifications-server` | 默认 `0.0.0.0:17004`；`/v1/push/*`、`/health/*`、`/metrics` | [notifications.env.example](../../syncwave-rust/deploy/config/notifications.env.example) | 自有 PostgreSQL `syncwave_notifications`、Redis ownership、NATS fanout 流；通过 Identity/Collaboration/Realtime 内部 API复核 |
| Files | `files-server` | 默认 `127.0.0.1:17005`；`/health/*`、`/metrics`、文件路由 | [files.env.example](../../syncwave-rust/deploy/config/files.env.example) | 自有 PostgreSQL、MinIO 私有桶、NATS Files reference 事件；内部调用 Collaboration/Social 复核 |
| Social | `social-server` | 默认 `127.0.0.1:17006`；`/health/*`、`/metrics`、内容/媒体路由 | [social.env.example](../../syncwave-rust/deploy/config/social.env.example) | 自有 PostgreSQL、NATS；经内部 API 调用 Identity/Collaboration/Files |

多个 Realtime Gateway 必须使用互不相同的 `SYNCWAVE_NODE_ID`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 与宿主端口；容器化时可在各自网络命名空间内复用内部 `17003`。Gateway 的 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 不得与消息 Worker/Push 等其他 Realtime 实例重复。每个进程的 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 必须唯一（Connection/Worker 使用它产生实体 ID）。

### 2.1 迁移、Worker 与一次性工具

| 类别 | 二进制/入口 | 配置模板 | 运行边界 |
|---|---|---|---|
| 显式迁移 | `identity-migrate`、`collaboration-migrate`、`files-migrate`、`social-migrate`、`notifications-migrate` | `*.migrate.env.example` | 使用独立 migrator 角色；不在服务启动时自动迁移；本手册验证未执行破坏性回滚 |
| NATS setup | `cargo run -p syncwave-platform --example nats_p1_setup --locked`（setup 用户） | [nats-setup.env.example](../../syncwave-rust/deploy/config/nats-setup.env.example) | 显式创建/更新 stream、durable consumer；幂等；服务启动不得隐式创建 |
| 消息主链 | `collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-outbox`、`realtime-push` | [message-seq.env.example](../../syncwave-rust/deploy/config/message-seq.env.example)、[message-persist.env.example](../../syncwave-rust/deploy/config/message-persist.env.example)、[outbox.env.example](../../syncwave-rust/deploy/config/outbox.env.example)、[message-push.env.example](../../syncwave-rust/deploy/config/message-push.env.example) | 真实 NATS/Redis/PG Worker；按 `SYNCWAVE_MESSAGE_SHARDS` 分片；启动需已有 stream/consumer |
| 功能 Worker | `collaboration-search-worker`、`collaboration-stream-terminal`、`collaboration-conversation-retention`、`files-worker`、`social-outbox`、`notifications-worker` | [message-search.env.example](../../syncwave-rust/deploy/config/message-search.env.example)、[message-stream-terminal.env.example](../../syncwave-rust/deploy/config/message-stream-terminal.env.example)、[conversation-retention.env.example](../../syncwave-rust/deploy/config/conversation-retention.env.example)、[files.worker.env.example](../../syncwave-rust/deploy/config/files.worker.env.example)、[social.outbox.env.example](../../syncwave-rust/deploy/config/social.outbox.env.example)、[notifications.worker.env.example](../../syncwave-rust/deploy/config/notifications.worker.env.example) | 各自拥有任务/重试/所有权；不得由服务隐式代跑 |
| 运维/重建 | `notifications-ops`、`collaboration-search-rebuild`、`files-sticker-catalog` | [notifications.ops.env.example](../../syncwave-rust/deploy/config/notifications.ops.env.example) 及对应服务文档 | 受信、受控执行；无普通用户 HTTP 入口；不得与在线写入并发修改状态，除非流程已冻结 |

`realtime-router` 是保留在 workspace 的历史二进制；当前 NATS setup 明确不再创建 legacy `realtime-router` consumer（setup 会清理/拒绝残留 consumer）。当前消息/在线推送由 `msgtransfer`/`msgpersist`/`outbox`/`realtime-push` 与 Realtime Gateway 承担，运行手册不要求启动 legacy router。

### 2.2 当前通知扇出拓扑

Notifications 与消息链的当前最终拓扑以 [消息级通知扇出设计](../../openspec/changes/notification-message-fanout/design.md) 为准：Collaboration Outbox 发布 `notification.message_fanout` 到 `SYNCWAVE_NOTIFICATION_FANOUT`，Notifications Worker 按 `notification-fanout-<shard>` 消费并展开目标/任务；`realtime-push` 不再生成离线意图。启动前必须应用最新的 Collaboration 与 Notifications 迁移并重跑 NATS setup。[im-notifications-runbook.md](im-notifications-runbook.md) 中 9.x 直接 intent 流的历史段落只可用于旧流档案；当前 provider、precheck、task lease/attempt、DLQ/replay 与 ownership 语义仍以该手册及其当前扇出说明为准。Notifications `${...}` 配置值全部来自 Notifications env 模板和部署 secret store。

## 3. 配置与秘密管理

### 3.1 模板与清单

- 基础本地配置：[development.env.example](../../syncwave-rust/deploy/config/development.env.example)。Compose 所有 `:?` 必需变量必须出现在自己的受控 `.env`；当前为 **32** 个键：PostgreSQL 管理/各服务 runtime+migrator 密码，Redis 的 health/fixture/identity/realtime/collaboration/realtime-push/notifications 密码，NATS 的 health/fixture/outbox/realtime/setup/files/message-api/message-seq/message-persist/message-push/social/notifications 密码，以及 MinIO root 用户/密码。Social 的 `SOCIAL_DB_PASSWORD`、`SOCIAL_MIGRATOR_PASSWORD`、`NATS_SOCIAL_PASSWORD` 属于同一必需集合。
- 所有服务 env 模板位于 [deploy/config](../../syncwave-rust/deploy/config)；模板中的示例值/占位符不是可用凭据。每个模板头注释给出使用方与秘密注入约定。
- NATS setup 使用独立 [nats-setup.env.example](../../syncwave-rust/deploy/config/nats-setup.env.example)：`SYNCWAVE_NATS_URL`、`SYNCWAVE_NATS_SETUP_USER`、`NATS_SETUP_PASSWORD`、`SYNCWAVE_MESSAGE_SHARDS`；不得使用服务用户或数据库密码替代。
- Compose 只编排本地基础设施（PostgreSQL/Redis/NATS/MinIO），不包含应用服务和数据库迁移；应用必须按本节顺序启动。

### 3.2 秘密与文件权限

- 真实 `.env`、`*.local.env`、迁移/服务 env 文件、MinIO/FCM 凭据等只存在于部署 secret store 或受控本机文件，文件权限 0600；不要提交、复制到文档/证据/工单、打印到终端历史或在日志中输出。`docker compose config` 会展开包含插值凭据的完整内容，**不得把完整输出作为公开证据**。
- 服务 token 采用“出站值 = 对应上游入站值”的配对规则：Identity/Collaboration/Realtime 各自的 Notifications caller token；Collaboration 的 Identity/Realtime/Files/Social caller token；Files/Social 的对应上游 token。不得把不同 caller 的 token 混用，不得把用户 access token 当服务 token。
- Redis 按用户和键前缀隔离（health/fixture/identity/realtime/collaboration/realtime-push/notifications）；NATS 按账户用户与 subject 权限隔离（setup 只做 provisioning，health 只做就绪探测）。不要把管理/setup 用户填入服务 env 模板。
- `SYNCWAVE_MESSAGE_SHARDS` 必须跨 NATS setup、Collaboration 消息 Worker、`realtime-push`、Notifications server/worker 一致，默认 16、合法范围 1..1024；修改分片数是跨服务变更，不能只在单进程临时改。
- 配置在进程启动时读取，没有运行时热加载或运行时修改平台管理员 allowlist 的 API。平台管理员由 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` 控制；修改后须受控重启并验证 `/health/ready` 与权限结果。provider 凭据/concurrency/lease 等改动按服务启动校验及 [Notifications 运行手册](im-notifications-runbook.md) 处理。
- 密钥轮换：先按配对关系更新上游入站值与下游出站值，再滚动重启受影响进程；一次只改一组相关凭据，确认无 401/启动失败/队列异常后再继续。轮换后重跑 `/health/ready`、owner/consumer 统计与 secret scan；不要以热更新或零停机承诺。
- 服务日志、HTTP 错误、`notifications-ops stats`、`/metrics` 和证据只允许保留低基数 code、受限 ID、计数和必要时间；不输出密码、token、票据、DSN、完整 URL 查询串、推送 token 或消息正文。证据输出前执行 secret scan。

## 4. 首次启动顺序

以下为可重复的启动骨架；每次运行都用唯一的 compose project、网络、卷和主机端口，绝不使用已有的 `social-it`/live project 或卷。

1. **准备受控配置**：从服务模板生成各自 env 文件并注入真实值，设置 0600。对开发/隔离环境可复制 `development.env.example` 到自己的 `.env` 后生成非生产凭据；不要使用示例中的 `ChangeMe` 值作为测试通过的证据。
2. **基础设施**：校验 `docker compose -p <unique-project> --env-file <env-file> -f deploy/compose/docker-compose.dev.yml config --quiet`（不保存展开后的秘密输出），再 `up -d postgres redis nats minio`；等待 compose 健康检查/`docker ps`。端口冲突时只修改自己的 `SYNCWAVE_*_PORT`，不停止其他项目。
3. **数据库迁移**：按 Identity → Collaboration → Files → Social → Notifications 顺序运行各 `*-migrate`，使用对应 migrator 角色和 migrate env 模板。迁移与备份约束见 [开发规范](development-standards.md)；不要用服务 runtime 角色执行 DDL，也不要在服务启动时假定自动迁移。
4. **NATS provisioning**：用 setup env 运行 `cargo run -p syncwave-platform --example nats_p1_setup --locked`。重复运行必须幂等；它会创建/更新当前消息流、DLQ、Notifications fanout stream/consumer，并清理已退役的 legacy realtime-router consumer。服务启动不自动创建这些对象。
5. **上游 HTTP 服务**：启动 `identity-server`、`collaboration-server`、`files-server`、`social-server`、`notifications-server`；逐一确认 `/health/ready` 为 200、必需 checks 为 `ok`。Identity/Collaboration 的依赖顺序和 caller token 必须配对；Notification server 的 schema/NATS setup/Redis readiness 要求见其服务 README。
6. **Realtime Gateways**：启动至少一个 `realtime-gateway`；做多节点/多设备验证时启动第二个，使用不同 `SYNCWAVE_NODE_ID`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、宿主端口和相同的内部 caller 配置；确认其 `/health/ready`。Gateway 需要 Identity/Collaboration/Notifications 上游 URL 与 token。
7. **Worker**：启动消息主链 `collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-outbox`、`realtime-push`；按能力启动 `collaboration-search-worker`、`collaboration-stream-terminal`、`collaboration-conversation-retention`、`files-worker`、`social-outbox`、`notifications-worker`。Worker 需要已有 schema、stream/consumer、NATS/Redis/PG 凭据；验证真实启动日志（消息主链为 `message_seq_worker_started`、`message_persist_worker_started`、`outbox_started`、`message_push_started`）和 readiness/统计。
8. **入口验收**：用真实 HTTP/WS 客户端访问 Gateway/服务端并检查 `/v1/sync`、push token 等必要入口；至少确认两个不同上/下游 token 配对、失败鉴权为 401/403 而非 200。桌面/Web 启动另见 [客户端说明](../../syncwave-web/README.md)。

提示：本地/测试栈可使用已冻结的隔离启动脚本实现上述顺序；脚本只操作自己的 namespace、端口和卷，并且不得把包含生成秘密的临时 env 写入证据目录。生成凭据、运行时的临时 env 文件应放在权限 0600 的临时目录并在停止时清理。

## 5. 健康、停止与重启

### 5.1 健康检查

- HTTP 服务：`GET /health/live`（进程）、`GET /health/ready`（真实依赖）、`GET /metrics`（技术指标）。
- 示例（端口按实际 bind 调整；不要输出 DSN/token）：

```bash
curl -fsS http://127.0.0.1:17001/health/live
curl -fsS http://127.0.0.1:17002/health/ready
curl -fsS http://127.0.0.1:17003/health/ready
curl -fsS http://127.0.0.1:17004/health/ready
```

- Worker 判定：进程运行 + 启动日志标识 + NATS consumer/owner 状态 + 统计/积压是否收敛。Notifications 使用 `notifications-ops stats` 观察 fanout/task/attempt/DLQ 状态；文件 reference worker 使用 NATS stream/consumer 与 worker 日志；搜索/流式终态/保留 Worker 以真实持久任务和日志为准。`/health/ready` 的 `degraded` 仅表示可降级依赖异常，不等于业务成功。
- `/health/ready` 失败时先检查对应 required 字段、进程启动日志中的稳定错误码、NATS stream/consumer 是否已 setup、数据库迁移和 runtime 角色权限；不要将 `/health/live` 200 当作依赖就绪，也不要用伪造 200/空页掩盖失败。

### 5.2 优雅停止与重启

1. 先停止外部入口（Gateway、Notifications server 等），避免新请求/新连接进入；再停止消息/功能 Worker；最后停止 HTTP 上游服务和基础依赖（仅在维护窗口需要停止依赖时）。
2. 优先使用进程 `SIGTERM`/`Ctrl+C`/`docker stop --time 6 <container>`，让服务停止接入、取消就绪探测并在平台 5s 关闭预算内释放租约；不要用 `SIGKILL` 作为常规停止，不要先删 Redis/NATS/PG 卷。Worker 启动时检查所有权/租约，优雅停止释放 ownership，硬杀后按 TTL 接管。
3. 重启单个 HTTP 服务后验证 `/health/ready` 与真实请求；重启 Worker 后验证重启标识、ownership 覆盖范围、consumer lag/积压及持久任务是否最终收敛。重启不需要也不应自动清空业务数据。
4. 停止整个本地栈时用同一个 compose project 的 `stop`（不要用 `down -v` 清卷）；隔离验证栈移除时只删除自己 namespace 的容器/卷/网络并核对其余栈保持原状。

## 6. 重试、DLQ 与恢复

| 路径 | 重试/终态机制（当前实现） | 观察与恢复 |
|---|---|---|
| 消息接受/分发/持久化 | JetStream WorkQueue stream + durable pull consumer（显式 ACK、有限 `max_deliver`、ACK 等待）；`msgtransfer` 分配序号/缓存，`msgpersist` 持久化与 Outbox/fanout，`realtime-push` 在线路由。失败可重投，毒/重试耗尽事件按阶段进入 DLQ；消息主链接收不代表已持久化 | 检查 source stream/consumer lag、consumer `num_deliver`/ack pending、worker 日志 code、PostgreSQL 持久化/幂等/序号行、DLQ 状态；不要用删除 stream 或重放成功冒充终态 |
| Collaboration Outbox | `outbox_events` 持久状态机重试（批大小、租约、max attempts、退避）；事件含 `message.updated`、`notification.message_fanout` 等；NATS 发布失败保留重试记录 | 检查 outbox 年龄/attempts、worker code、NATS subject 发布错误；发布 `notification.message_fanout` 到 `SYNCWAVE_NOTIFICATION_FANOUT`；恢复后由 Outbox 继续，不手工删除事件或改写状态 |
| Notifications fanout/provider | 当前消息级 fanout stream/consumer + worker ownership；来源幂等/持久任务、lease、attempts、退避、终态、provider 派发前复核；任务 DLQ 可在 DB 事实源查看，受信 CLI `notifications-ops stats/replay/discard` 才允许重放/丢弃 | 先看 `notifications-ops stats` 的 `fanouts`、tasks、attempts、dead_letters、backlog；按 [Notifications 运行手册](im-notifications-runbook.md) 与 [消息级扇出设计](../../openspec/changes/notification-message-fanout/design.md) 操作；provider 未配置的任务被标记配置跳过，不自动恢复，不得当作已送达 |
| 搜索投影 | `message_search_tasks` 持久重试（attempts/available_at/last_error_code），search worker 重建/重试；失败不返回成功 | 检查 task backlog、worker 日志、readiness 和 [消息契约](im-messages-contract.md)；重建用一次性 `collaboration-search-rebuild` 受控执行，不直接清空投影表 |
| 流式终态 | `stream.packets` 在 Redis，终态任务 `message_stream_terminal_tasks` 在 PostgreSQL；终态提交幂等/可重试，失败不对外宣告 completed | 检查终态任务 attempts/错误、worker 日志、Redis 流状态和 PG 消息版本；不要手工把 `completed` 改成 true |
| 会话保留/文件引用 | 独立 retention/Lifecycle 任务与文件引用 Outbox；失败保留任务/引用事实，重试成功后释放/清理 | 检查对应任务/worker 日志、实际 PG 行、文件引用状态和 NATS Files reference consumer；不要绕过 Files owner 直接删对象/表 |
| 全局依赖故障 | PostgreSQL/Redis/NATS/MinIO/Identity/Collaboration/Realtime 故障时应 fail-closed/503 或重试，不得返回伪空/伪成功或绕过权限 | 恢复依赖后按服务 readiness、Worker 日志、Consumer/Ownership 状态和 DB 事实核对；按 [Notifications 运行手册](im-notifications-runbook.md) 处理 ownership TTL 与下游复核窗口，不手工篡改任务状态 |

- 任何重试/重放都保留失败分母与原始错误；不要用成功样本隐藏失败，不要以重试覆盖超时/取消。DLQ 载荷可能包含受限元数据，不得把原始载荷/正文/token 复制到公开证据。
- 任何手工 SQL/Redis/NATS 操作都可能破坏所有权或 ACK 语义；只有已冻结的运行手册/运维 CLI 明确允许的具体命令才在受控授权与备份条件下使用。

### 6.1 Persist 死信检查与隔离重放演练

1. 在原环境确认消息属于 `persist` 阶段，锁定 `SYNCWAVE_MESSAGE_DLQ` 中的死信流序号。核对死信的原 subject、分片、输入流序号和拒绝原因，再按当前部署的同一分片函数验证房间 ID。将原件保存在受保护的审计存储，常规日志只记录事件 ID、消息 ID、流序号、摘要和处置结果。
2. 对 `payload_base64` 解码，核对消息 ID、客户端幂等键、请求指纹和房间序号。只在有权威输入能证明修复后的完整事件时才重放。本演练用注入前保存的合成原件证明 schema 版本修复后的字节相等。对来源不明、已被不同消息占位或无法验证的记录保留死信并调查。
3. 在隔离演练中，通过原受控发布路径发往校验过的 `to_persist` subject。保留事件和消息身份，重放使用与首次发布不同的稳定 `Nats-Msg-Id`，同一次处置的再次发布复用它。这个传输 ID 只用于 broker 去重，PostgreSQL 仍须按同一消息和房间序号实现幂等。
4. 等待真实 PubAck、原分片输入 ACK 和 PostgreSQL 持久化分别成立。成功分母包含唯一消息、连续房间序号、唯一变更记录、唯一搜索任务和唯一通知来源。记录重放结果后再确认 DLQ 记录。等待超时或对账失败时保留原死信和当次失败记录。

Windows 隔离演练使用专用 JetStream `127.0.0.1:39229`、隔离 PostgreSQL `38132` 和 Redis `38379`，按 [Persist 测试夹具](../../syncwave-rust/services/collaboration/src/message_persist.rs) 配置有权的测试进程与分片 16。在 `syncwave-rust` 下运行：

```powershell
cargo test -p syncwave-collaboration --lib --release --features integration --locked worker_replays_a_repaired_dead_letter_without_duplicate_writes -- --ignored --nocapture
```

测试分别核对相同重放 ID 被 broker 去重、超出 broker 去重范围的同一逻辑事件仍只落库一次，以及落库后才确认死信。实际业务环境的重放按本手册第 1 节授权边界办理。[Windows 隔离十轮证据](evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#persist-死信受控重放十轮)

### 6.2 Windows 聊天工作台候选的隔离验证

1. 读取本轮 `manifest.json`，核对原隔离夹具、候选 EXE、Electron `app.asar`、固定 App Server 及测试源码的 SHA-256。按验收清单中的绝对可执行文件路径区分目标 Worker 和旁路试验，即使进程名相同。确认实际 Identity、Files/MinIO、PostgreSQL、应用消息 Redis 和 JetStream 均为隔离实例。启动前检查 `39296–39298` 与 `39879` 的端口归属。候选运行清单
2. 以清单绑定的候选 Collaboration、双 Gateway 和 Push 配置隔离进程。Collaboration、Seq、Persist 继续连接原隔离消息 Redis、PG 与 JetStream。两个候选 Gateway 和候选 Push 使用 `39879` 的无 AOF、无 RDB 实时 Redis，该实例承担连接租约、在线索引及 Push owner。按实际用例依赖做原夹具前后核对。候选已提供双 Gateway 和 Push 时，退场的原旁路副本无需重新启动。候选消费范围为 32 分片中的 16–31，与原夹具 0–15 分开。按实际用例需要创建目标过滤消费者，房间必须映射到候选所拥有的分片。在 `/health/ready` 和真实 consumer 所有权均成立后开始计时。已执行的隔离启动与清理驱动
3. 从 `syncwave-web` 以 PowerShell 运行对应真实验收入口。容量用 `node tests/chat-capacity-v5.mjs` 复验固定计划的 A/F/B/S。故障用 `node --test tests/chat-slow-receiver.e2e.mjs` 等清单中的脚本；该用例在上述端点上使用 `SYNCWAVE_TEST_SLOW_PACKED_CANDIDATE=1`。同包桌面回归按 候选实际输入清单 填入 `SYNCWAVE_TEST_EXECUTABLE` 及隔离 endpoint，使用 `SYNCWAVE_TEST_PACKAGED_PACKED_CANDIDATE=1` 和运行证据目录。实测 500 人边界通过 `SYNCWAVE_TEST_WIRE_ACTORS` 绑定当前真实隔离账号清单。S 的获准试验凭据由本机密码窗口输入，或由启动器读取当前 Windows 账号绑定的仓库外加密文件。按 [冻结计划](../../openspec/changes/im-chat-workbench-quality/acceptance.md) 的 600 秒、50 位发送者与全部并行项目对账。保存原始分位数、失败分母、运行指纹、队列与进程资源，报告中的诊断与正式门槛分别记录。
4. 故障注入只停止本轮持有的进程。专用实时 Redis 停机后核对两端旧连接关闭和 Push 放弃 owner；再验证应用消息 Redis、PG 和 JetStream 仍能让新接受的消息持久化。以新实时 Redis 进程恢复，验证旧连接租约已消失、新连接由真实票据建立、积压及历史序号收敛。收尾先核对归属、未确认前沿与已接受分母，再停止本轮进程，移除只属于本轮且已排空的消费者。原夹具的 PID、映像哈希与端口仍按运行前清单检查。[已执行 Redis 恢复](evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#当前源码候选的无-aof-实时-redis-重启十轮) · [同包实际停机](evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#同包-collaboration-停机与待发原键恢复)
5. PostgreSQL 停机复验使用回环端口 39632 的新集群。核对 `postmaster.pid` 的数据目录和端口后停止该集群，按 1/5/10 并发提交原键。验证停机请求返回 HTTP 503 `dependency_unavailable`，原连接没有该消息。恢复后从权威发送状态核对原键，再检查真实落库、连续序号、授权历史及双 Gateway 实收。若 JetStream 停机触发 Worker 退出，先核对实际退出与 Redis owner 自然释放，再启动相同映像。未知 PubAck 场景保留现行 30 秒受理租约，恢复后依据发送状态判断原键处理结果。[新 Collaboration 停库复验](evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#当前候选的-postgresql-停机错误映射) · [隔离 NATS 恢复](evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#新-collaboration-映像的-gateway-与-nats-故障复验)

隔离容量复验可给候选 Collaboration、Persist 和两台 Gateway 设置 `SYNCWAVE_CHAT_CAPACITY_TRACE=1`。Collaboration 与 Persist 只增加 SQLx 连接池获取事件，事件耗时包括等待池槽、连接建立或存活检查。用同窗口的 Collaboration `/metrics` 记录连接总数、空闲数及上限。两台 Gateway 每秒记录一次活动连接数、发送队列上限及非空连接的帧数和待发送字节。将日志时间与正式 B 分档及 S 起止对齐，队列采样峰值按实际取得的样本统计。已跳过的发送时隙保留截止时间、实际唤醒及前一请求的时钟，失败仍计入原有分母。

## 7. 常见故障定位顺序

1. **进程未启动**：环境文件缺失/权限、必需 env 为空、端口占用、template 占位符未替换、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 重复、共享 token 不配对。
2. **ready 503**：按响应 `checks` 找到必需依赖；确认目标数据库已迁移、NATS setup 已跑且 stream/consumer 名称/分片一致、Redis ACL 对应用户可用、MinIO 桶/凭据与 Files runtime 配置一致；不要用 `/health/live` 否定这些失败。
3. **Worker 反复退出/不拥有分片**：NATS setup 缺失/consumer 不匹配、旧 owner TTL 未过、owner 冲突、NATS/Redis 凭据错误、实例 ID 重复；优雅停止后等待 ownership 释放/TTL，再受控启动，不手删别人 owner。
4. **消息/通知不收敛**：先核对消息被接受/持久化/序号与 outbox/task/DLQ 行，再核对 target filtering（会话/全局接收设置、不通知/黑名单/成员资格、在线状态）与 sender/receiver token；不要通过修改客户端 UI 或清空队列掩盖。
5. **数据库/Redis/NATS/MinIO 故障恢复**：依赖恢复后确认进程重新就绪和任务继续；不要在旧进程未确认退出时强行启动同名 owner；不删除依赖卷。备份/恢复与迁移回滚须按授权流程。

## 8. 本任务验证与未执行项

- 使用全新隔离 namespace **139**、宿主端口 **39701-39704** 的真实栈验证：按本手册顺序启动基础设施、执行迁移/NATS setup、启动 Identity/Collaboration/两个 Realtime Gateway/消息主链 Worker，验证四个 HTTP 端口的 `/health/ready` 与 Worker 启动标识；随后按唯一 namespace 停止并清理，未触碰 live/`social-it`。详见 任务 12.9 REPORT。
- `docker compose ... config --quiet` 对 `development.env.example` 的 32 个必需键与 NATS setup 示例做了静态配置检查；不保存展开后的 compose 输出（可能含凭据）。
- 凭据扫描覆盖本任务新增/修改文档、env 示例与 compose/NATS 配置；证据/文档不得含真实本地秘密值。
- 任务 12.7（2026-12-20）在隔离 PostgreSQL 17.11 源/恢复双集群上验证了当前最终 schema 的前向迁移、无外键、runtime/migrator 权限、真实备份恢复到第二集群及真实搜索索引重建；未操作 live/开发库或其他栈。迁移版本、备份/恢复指纹、命令与退出码见 任务 12.7 REPORT；该演练不改变本手册对清库/合并迁移/live 切换须先取得授权的约束。
- 未在本轮启动完整 Files/MinIO、Social、Notifications 的全部运行实例，也未执行真实供应商送达或生产部署；这些组件的启动/故障/凭据流程由本手册第 2-6 节及其专属服务文档/验收证据约束。FCM/GeTui/JPush 真实凭据与真机送达仍为 blocked（9.10）。

## 9. 相关入口

- [service 配置模板](../../syncwave-rust/deploy/config)、[compose](../../syncwave-rust/deploy/compose/docker-compose.dev.yml)、[NATS 配置](../../syncwave-rust/deploy/compose/nats.conf)
- [Rust 服务说明](../../syncwave-rust/README.md)、[Notifications 运行手册](im-notifications-runbook.md)、[消息级通知扇出设计](../../openspec/changes/notification-message-fanout/design.md)
- 任务 12.9 证据、[总体验收计划](im-core-capabilities-acceptance-plan.md)、[IM 核心设计](../../openspec/changes/im-core-capabilities/design.md)
- [开发规范](development-standards.md)、[验收标准](acceptance-standard.md)
