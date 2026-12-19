# OpenIM 通知与离线推送健康/运维手册（任务 9.11）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。对应任务：[tasks](../../openspec/changes/openim-im-parity/tasks.md) 9.11。配套：[Notifications 契约](openim-notifications-contract.md)、[通知验收计划](openim-notifications-acceptance-plan.md)、[总体验收计划](openim-im-parity-acceptance-plan.md)、[程序计划](../refactor/openim-im-parity-program.md)、[服务说明](../../syncwave-rust/services/notifications/README.md)、[任务 9.11 证据](evidence/openim-im-parity/phase9/20261219-notifications-operations/REPORT.md)。

状态：本手册整理 Notifications 配置/密钥模板、NATS setup、健康/就绪检查、worker 重启/恢复和 DLQ 运维流程；相关内容已在真实隔离栈验证，见 [任务 9.11 REPORT](evidence/openim-im-parity/phase9/20261219-notifications-operations/REPORT.md)。**真实 FCM/GeTui/JPush 凭据与目标设备仍为 blocked（任务 9.10），本手册不把本地 stub、未监听端口或占位配置当作真实供应商送达。** 手册不授权生产部署、live 重启、清库、合并迁移或修改用户数据。

## 1. 范围与使用边界

- 适用组件：`notifications-server`（17004）、`notifications-worker`、`notifications-migrate`、`notifications-ops`、`syncwave_notifications` 数据库、Notifications NATS stream/consumer、Notifications Redis ownership 和上游 `realtime-push` 意图生产。
- 不在本手册中执行：生产部署、切换 live、清空/重建业务数据库、删除他人容器/数据、真实供应商凭据冒用、用 stub 冒充真实供应商/真机送达。需要这些操作时先取得明确授权并按变更流程执行。
- Notifications 只拥有自己的数据库、任务/attempt/DLQ 与供应商调用；消息接受、序号、持久化、在线推送、成员/会话/在线事实分别由 Collaboration、Realtime 和 Identity 拥有。不要绕过内部 API 直接写它们的库或 Redis。

## 2. 组件、入口与数据归属

| 组件 | 入口/职责 | 网络与健康 | 主要持久状态 |
|---|---|---|---|
| `notifications-server` | `GET/PUT/DELETE /v1/push/tokens*`、`GET/PUT /v1/push/badge`；通过真实 Identity session 验证请求 | `SYNCWAVE_BIND` 默认 `0.0.0.0:17004`；`/health/live`、`/health/ready`、`/metrics` | `push_tokens`、`push_device_states`（Notifications DB） |
| `notifications-worker` | 取得分片 ownership，消费 `SYNCWAVE_NOTIFICATION_INTENTS`，写 intent/task/attempt/DLQ，调用启用的 provider | 无 HTTP；启动日志 `notifications_worker_ready`；Redis ownership 键 | `notification_intents`、`notification_tasks`、`notification_attempts`、`notification_dead_letters` |
| `notifications-migrate` | 显式应用 Notifications 迁移 | 无 HTTP；使用 migrate 角色 | `_sqlx_migrations` 与 Notifications schema |
| `notifications-ops` | 受信运维 CLI：`stats`、`replay --dead-letter-id <id>`、`discard --dead-letter-id <id>` | 无 HTTP；无普通用户入口；仅 runtime DB | 只读统计或显式 DLQ 状态变更（调用前仍由 worker 复核） |
| NATS | `SYNCWAVE_NOTIFICATION_INTENTS`（`events.notification.intent.<shard>`）、`SYNCWAVE_NOTIFICATION_DLQ`、每分片 durable consumer `notification-intent-<shard>` | 业务用户 `notifications`；provisioning 使用独立 setup 用户 | 持久 stream 保留/重投意图 |
| Redis | `syncwave:notification:owner:<shard>` token-CAS ownership；`notifications` ACL 用户只能访问 `syncwave:notification:*` | 启动/续约/释放均校验 | owner 值/TTL，不承载业务事实 |
| 上游 Identity/Collaboration/Realtime | token 验证、global receive、成员/消息资格、在线前台目标查询 | 真实内部 URL + Notifications caller token | 权威事实在各自服务，Notifications 只读调用 |

`notifications-server` 的 `/health/ready` 只证明进程和下列依赖探针状态；**不探测 provider 外网可达性、provider 送达或 worker ownership**。provider 本身通过配置校验与 worker/ops 日志和数据库统计观察。

## 3. 配置与密钥模板

### 3.1 模板文件

| 模板 | 使用方 | 说明 |
|---|---|---|
| [notifications.env.example](../../syncwave-rust/deploy/config/notifications.env.example) | `notifications-server` | DB/NATS/Redis、Identity caller、provider 启用与配置；占位符不是可用的秘密值 |
| [notifications.worker.env.example](../../syncwave-rust/deploy/config/notifications.worker.env.example) | `notifications-worker` | 另有 DB runtime、Identity/Collaboration/Realtime caller、precheck 和 9.8 task 重试配置 |
| [notifications.ops.env.example](../../syncwave-rust/deploy/config/notifications.ops.env.example) | `notifications-ops` | 仅 Notifications runtime DB URL；无 HTTP 配置 |
| [notifications.migrate.env.example](../../syncwave-rust/deploy/config/notifications.migrate.env.example) | `notifications-migrate` | 仅 migrate 角色 DB URL |
| [development.env.example](../../syncwave-rust/deploy/config/development.env.example) | PostgreSQL/NATS/Redis provisioning | `NOTIFICATIONS_DB_PASSWORD`、`NOTIFICATIONS_MIGRATOR_PASSWORD`、`NATS_NOTIFICATIONS_PASSWORD`、`REDIS_NOTIFICATIONS_PASSWORD` 的来源；只用于本地/部署配置示例 |

模板中的所有 `<...>` 都是占位符。实际值由部署环境或受控 secret 挂载提供；不得把真实值复制回仓库、命令历史、日志或证据。环境示例与配置的完整变量名以文件和 [服务说明](../../syncwave-rust/services/notifications/README.md) 为准。

### 3.2 密钥清单（只列键名，不记录值）

- **数据库**：`SYNCWAVE_POSTGRES_URL`（runtime 角色，数据库 `syncwave_notifications`）；`SYNCWAVE_NOTIFICATIONS_MIGRATE_POSTGRES_URL`（migrator 角色，仅迁移入口使用）。
- **NATS**：`SYNCWAVE_NATS_PASSWORD`（`SYNCWAVE_NATS_USER=health` 探针）；`SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD`（`SYNCWAVE_NOTIFICATIONS_NATS_USER=notifications` 业务用户）；`NATS_SETUP_PASSWORD`（setup 用户，仅显式 `nats_p1_setup` 使用，不在服务 env 模板中）。
- **Redis**：`SYNCWAVE_NOTIFICATIONS_REDIS_URL` 中 `notifications` 用户的密码；URL 必须使用该用户且不带 query/fragment。
- **跨服务 caller token**：server 使用 Identity Notifications caller token；worker 使用 Identity、Collaboration、Realtime 三个 Notifications caller token。它们必须分别等于上游对应入站 `SYNCWAVE_*_SERVICE_NOTIFICATIONS_TOKEN`，彼此不得混用。模板和上游 env 必须同步变更。
- **provider 密钥**：仅当 `SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS` 启用时必填。FCM credentials file 或 auth URL、GeTui push URL/app key/master secret/intent/channel、JPush push URL/app key/master secret/push intent。FCM credentials file 优先于 auth URL；真实 FCM/GeTui/JPush 凭据当前未配置，不填入真实值就不用启用对应 provider。
- **非秘密配置**：`SYNCWAVE_BIND`、NATS URL/user、`SYNCWAVE_MESSAGE_SHARDS`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、provider 开关、iOS production/sound、precheck/task 数值项、ops/migrate URL 中除密码外的拓扑部分。`SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 在 Notifications 命名空间内 server 与 worker 必须不同。

### 3.3 配置规则与启动校验

- 消息分片数 `SYNCWAVE_MESSAGE_SHARDS` 必须一致地用于：`nats_p1_setup`、`realtime-push` 生产、Notifications server/worker。默认 16，范围 1..1024；改分片数是跨服务配置变更，必须按变更流程协调，不在运行手册里临时改写。
- server 与 worker 的 `SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS` 必须一致；server 用于 token 注册/启用校验，worker 用于新任务创建。未设置/空白表示全部禁用；未知、重复、空段启动失败。
- 启用 provider 时缺字段、非法 URL、FCM 凭据解析失败会在启动时失败；禁用 provider 的专属配置被忽略。FCM credentials file 优先于 auth URL。
- ownership：`owner_heartbeat < owner_ttl <= 3 * owner_heartbeat`；默认 10s/30s。task lease 必须大于 provider HTTP timeout；初始退避不得大于最大退避。越界启动失败。
- server/worker 启动校验 PostgreSQL schema、NATS stream/consumer（含所有分片）和 Redis ownership 连接；未 provisioning、consumer 不匹配或认证失败时不得以空壳启动。
- server/worker 均不在启动时隐式创建 NATS stream/consumer；`nats_p1_setup` 是唯一显式 provisioning 入口。服务启动不自动迁移数据库。

### 3.4 密钥处理与轮换

- 通过部署 secret store/受控挂载注入；填写本地 env 文件时确保文件权限受控且不提交。命令输出、结构化日志、ops stats 和证据文件不得出现密码、token、FCM/GeTui/JPush 凭据或完整连接串。
- 环境配置在进程启动时读取（FCM OAuth token 是进程内缓存）；轮换服务配置/provider 凭据后按变更流程受控重启相关 server/worker，并在 `/health/ready`、worker 日志和 `notifications-ops stats` 上验证。不要声称热加载或零停机。
- 跨服务 caller token/共享密码轮换需要上游入站与 Notifications 出站同时匹配；按批准顺序更新并验证，避免只改一侧导致持续 401/启动失败。
- 与 secret 无关的告警阈值目前没有内置的高基数/供应商业务告警系统；使用 readiness、`notifications-ops stats` 和日志作为运维依据，指标/告警/通用 runbook 的最终要求仍归任务 12.5/12.9。

## 4. NATS setup 与首次启动顺序

1. **数据库前置**：确认 Notifications 独立数据库、runtime/migrator 角色已按部署流程创建；只通过 `notifications-migrate` 应用迁移。不要从 Notifications 服务连接其他业务库。
2. **NATS provisioning**（setup 凭据，不用于业务服务）：设置 `SYNCWAVE_NATS_URL`、`SYNCWAVE_NATS_SETUP_USER=setup`、`NATS_SETUP_PASSWORD`、`SYNCWAVE_MESSAGE_SHARDS`，从仓库根执行：
   ```bash
   cargo run -p syncwave-platform --example nats_p1_setup --locked
   ```
   该命令创建/更新 `SYNCWAVE_NOTIFICATION_INTENTS`（WorkQueue、File、128MiB/7d）、`SYNCWAVE_NOTIFICATION_DLQ`（64MiB/30d）以及 `notification-intent-<shard>` durable pull consumer（explicit ack、ack_wait 30s、max_ack_pending=1、max_deliver=10、deliver all）。重复执行必须保持幂等；服务启动本身不创建这些对象。
3. **上游服务**：Identity/Collaboration/Realtime Gateway 和 `realtime-push` 先使用相同的 Notifications caller token/分片配置可用；`realtime-push` 用 `realtime-push` NATS 用户发布意图，不能使用 Notifications 用户。
4. **启动 server**：用 server 环境变量启动 `notifications-server`，等待 `/health/live` 返回 200 且 `/health/ready` 返回 200、所有 required check 为 `ok`。缺少 PostgreSQL schema、NATS 流/consumer、Redis 或启用 provider 配置时按日志修复后重启。
5. **启动 worker**：用 worker 环境变量启动 `notifications-worker`，确认日志 `notifications_worker_ready` 中 `owned == shards`，以及所有 `syncwave:notification:owner:<shard>` 键属于同一 worker 且 TTL 在范围内。多个 worker 并存会合法竞争分片；不要为排障手工删除 owner 键。
6. **验证入口**：`notifications-ops stats` 应能读取当前数据库；真实生产者/消息链恢复后按 [契约](openim-notifications-contract.md) 的复核/重试/DLQ 规则工作。

## 5. 健康检查与故障判定

### 5.1 notifications-server

- `GET /health/live`：进程存活，200；不检查依赖。
- `GET /health/ready`：required 依赖失败时 503；200 时 `status` 可为 `ok`（可降级检查全部正常）或 `degraded`（只有非 required 失败）。Notifications 当前必需检查为 `postgres`、`nats`、`notifications_schema`、`notifications_nats_setup`、`notifications_redis`。
  - `notifications_schema`：六张表、9.5 的 `notification_intents.shard`/`offline_push` 列及 runtime 权限。
  - `notifications_nats_setup`：重查所有分片 stream/consumer 配置，不只是启动时的一次检查。
  - `notifications_redis`：使用 notifications Redis 用户 ping。
- `GET /metrics`：共享平台 HTTP 请求/健康状态和 PostgreSQL 资源指标；不包含 provider 成功/失败计数或任务积压。provider 延迟、任务年龄和积压使用 `notifications-ops stats` 与日志。
- provider 配置合法性在启动时校验；真实 FCM/GeTui/JPush 可达性、送达和真机结果不在这里证明。当前环境按任务 9.10 记录为 blocked。

### 5.2 notifications-worker 与运维 CLI

- worker 无 HTTP 健康端点。健康判定组合：进程存活；启动日志 `notifications_worker_ready` 的 `owned/shard/task_*` 参数；Redis owner keys 与心跳续约；`notifications-ops stats` 中 intent/pending/leased/retry_wait/open DLQ 是否收敛。
- worker 启动时若没有可用分片所有权、NATS stream/consumer 缺失、Redis ownership 冲突/续约失败或启用 provider 配置非法，会失败退出并在 stderr 输出稳定错误；不要用伪造健康响应掩盖。
- `notifications-ops stats` 的 key 字段：`intents.by_state`、`tasks.by_state`、`attempts.by_provider_result`、`backlog`（`received_intents`、`pending_tasks`、`leased_tasks`、`expired_leases`、`retry_wait_tasks`、`open_dead_letters`、`oldest_inflight_task_age_seconds`）、`dead_letters`、`replay`、provider latency/task age。provider latency 会排除 lease 恢复补写且无 provider_code 的 unknown attempt。

## 6. 日常运维命令与观察点

```bash
# 受信运维（runtime DB；不要使用 migrator/superuser，不在 HTTP 暴露）
notifications-ops stats
notifications-ops replay --dead-letter-id <dlq_id>
notifications-ops discard --dead-letter-id <dlq_id>
```

- 读取数据库时使用受控运维连接与 runtime 角色；不要打印 DSN 或密码。查询 open DLQ 的 ID（只读）：
  ```sql
  SELECT dlq_id, source_type, source_id, reason_code, state, replay_count, created_at
  FROM notification_dead_letters
  WHERE state = 'open'
  ORDER BY dlq_id;
  ```
- 观察 worker 日志中的稳定 code：`notifications_worker_ready`、`notifications_owner_acquired`、`notifications_owner_conflict`、`notifications_owner_lost`、`notifications_intent_received`/`processed`/`no_target`/`failed`、`notifications_task_attempt_started`/`finished`、`notifications_task_retry_scheduled`、`notifications_task_terminal`、`notifications_task_dlq_published`、`notifications_task_dlq_publish_failed`。日志只包含受限 ID/分片/结果，不含 token 或正文。
- 常用分层判断：先看 `/health/ready` 的 required 依赖；再看 worker 是否持续拥有全部分片；最后看 `notifications-ops stats` 的 intent/task/attempt/DLQ 分布。不要把 HTTP `/health/live` 当成依赖健康，也不要用只读统计替代权限复核。

## 7. 重启与恢复

### 7.1 优雅重启 notifications-worker（SIGTERM / Ctrl+C）

1. 对当前 worker 发 SIGTERM（或受控退出）；等待进程退出。worker 停止接收/派发，并通过 token-CAS 释放它持有的 owner keys（日志可检查 `notifications_owner_release_failed`）。
2. 确认对应 `syncwave:notification:owner:<shard>` 已释放；不要手工删除仍被存活 owner 持有的键。
3. 启动新 worker；等待 `notifications_worker_ready`，确认 `owned` 覆盖全部分片。`intent_processing_e2e` 验证：优雅重启后已持久化的 `received` intents 和 pending tasks 不丢失，worker 恢复后继续消费/复核/处理；未被 ACK 的持久 intent 由 durable consumer 保留。
4. 查 `notifications-ops stats` 和日志确认积压收敛；如果有未处理 intents，按 precheck 窗口、provider 配置和上游依赖排查，不直接把任务写成成功。

### 7.2 崩溃/强杀（SIGKILL）和 ownership 接管

- SIGKILL 不执行释放；owner keys 以最后 TTL 保留。新 worker 必须等待 TTL（或只取得未被占用的分片）才能接管；默认 30s TTL/10s 心跳，实际以部署配置为准。不要在等待期间人工删除 owner keys。
- `worker_ownership_e2e` 已在真实 Redis 上验证：SIGTERM 立即释放、SIGKILL 后 TTL 保留、重启 worker 重新获取、冲突 worker 不覆盖现有 owner；`task_delivery_e2e` 进一步验证被杀 worker 期间的 leased task 在租约过期后记录 unknown attempt、由新 worker 重领并完成，不重复成功。
- 并发启动多个 worker 可能按 token-CAS 取得部分/全部分片；若全部冲突会以 `notifications_owner_conflict` 退出。不要靠多开同一份 same-ID worker 来“排队”。

### 7.3 notifications-server 重启

- server 不持有 worker ownership；重启后以 `/health/ready` 和真实依赖恢复为准。已提交的 Notifications DB 行、NATS 持久意图和 task 状态不因 server 重启丢失。server 的 HTTP 请求按平台 5s 关闭预算处理；不要在生产用强制 kill 处理活跃请求。
- server 与 worker 的 `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` 必须不同；重启/替换实例时保持配置约束。

### 7.4 NATS、PostgreSQL、Redis 或上游依赖故障

- **NATS**：持久 stream 的 durability 由 File storage 保证；服务启动/readiness 仍要求 stream/consumer 存在且配置匹配。NATS 恢复后先让 setup 状态通过校验，再按日志/进程状态启动或重启 server/worker；不要手写替代的消费逻辑或删除 stream。9.11 在真实栈中重跑 `nats_p1_setup` 并验证 setup 幂等/stream/consumer/ACL；**没有声称 live worker 在 broker 停机期间自动重连/恢复**，如果进程已退出或日志/own 校验失败，按本节重启并核对 stats。
- **PostgreSQL**：server 启动要求真实 PostgreSQL；运行期必需就绪检查失败会返回 503。不要在数据库不可用时伪造 ready 或删除数据来恢复；恢复后按日志重启/验证并检查数据库事实。
- **Redis**：server/worker 启动要求 Notifications Redis；worker 心跳发现 owner 丢失/续约失败会安全退出（不是继续写任务）。恢复 Redis 后等待 owner TTL，再启动 worker 并确认全部分片 ownership。
- **Identity/Collaboration/Realtime**：任务调用前复核失败时不会调用 provider；intent 保持 `received`、task 保持 `pending`/可重试，窗口超时转 `provider_precheck_timeout` 并写 DLQ。恢复上游后按窗口/重试和 [9.5 证据](evidence/openim-im-parity/phase9/20261219-notifications-intent-processing/REPORT.md) 观察收敛；不要绕过复核直接重放为成功。

### 7.5 provider 不可用或积压

- provider 临时不可用应表现为 `retryable/provider_unavailable`（或相应稳定错误）并进入退避/重试；达到上限后进入终态/DLQ。task 调度的首个 interval 会有延迟，重启后 due task 重新调度，不要用人工 DB 更新缩短/伪造等待。
- 9.9 的真实故障 E2E 已验证：provider endpoint 不可用/`retry_wait` 积压时，真实消息仍被接受、分配 room_seq、持久化并经真实 Gateway 在线推送；离线任务进入重试积压，而不是阻塞消息主链。
- 若 provider 未启用，已排队旧 task 会被标记 `skipped(provider_not_configured)`，不写 attempt/DLQ；当前 `notifications-ops replay` 不接受恢复这类配置跳过。需要重新启用时按配置变更和权限复核处理，不要伪称自动恢复。
- 真实 FCM/GeTui/JPush 凭据与设备当前 blocked；在真实送达验收前不得把本地 stub、连接失败或占位配置当作真实送达成功。

## 8. DLQ、重放与丢弃

- 任务失败终态（permanent、invalid_token、重试耗尽）或 intent 失败/窗口超时会产生 `notification_dead_letters`；合法任务/意图的业务失败与畸形 intent 的 DLQ 流程分别遵循 [契约](openim-notifications-contract.md) §12/§15。DB 是事实源；NATS DLQ 发布失败不使 DB 失败记录消失，运维以 DB 状态和 `notifications-ops stats` 为准，并检查发布失败日志。
- `notifications-ops replay --dead-letter-id <id>` 只接受 open DLQ：
  - task replay：task 必须为 `failed_terminal` 或 `skipped(provider_precheck_timeout)`，parent intent 为 `processed`；原位重置为 pending、attempts=0、保留 attempt 历史；之后仍需当前权限/接收/在线复核后才会再调用 provider。
  - intent replay：intent 必须为 `failed`，重置其 `skipped(provider_precheck_timeout)` tasks 并置 `processed`。
  - 重复 replay 返回 `already_replayed=true` 且无副作用；不创建新用户消息/序号。
  - 普通用户无 HTTP 重放/清 DLQ 入口；不要用 SQL 手动修改 task 状态替代受信 CLI。
- `discard --dead-letter-id <id>` 幂等丢弃 open DLQ；已 replayed 的不能 discard；畸形 intent DLQ 没有 intent 行，可丢弃但不能重放。重放/丢弃后以 `stats` 和 DB 状态核对。
- provider 凭据/网络仍不可用时，重放可能再次失败或回退；不要把“已重放”误报为已送达。当前 provider-disabled 的配置跳过没有自动 requeue。

## 9. 迁移、备份、回滚与密钥轮换

- 迁移只能显式使用 `notifications-migrate` + `SYNCWAVE_NOTIFICATIONS_MIGRATE_POSTGRES_URL`（migrator 角色）；schema/权限/备份恢复属于变更流程，不能由服务启动隐式执行。当前 schema readiness 要求六表与 9.5 列；后续迁移必须同步 readiness 和契约。
- 不要为本手册执行清库、DROP、stream 删除或破坏性回滚；需要恢复旧数据和 schema 时先取得授权并遵循备份/恢复与迁移演练程序。回滚不是自动 applied；以受控备份恢复/批准变更说明为准。
- 密钥轮换遵循 §3.4；provider 凭据未配置/轮换后用 `collect-provider-real-state.sh` 或部署变更检查确认状态，但真实送达仍需凭据/设备验收（9.10）。轮换不改变业务权限、幂等或 DLQ 语义。

## 10. 验证与证据

在全新隔离 126 栈（真实 PostgreSQL/Redis/NATS/Identity/Collaboration/Realtime Gateway，生产 Notifications 二进制）上执行 9.11 验证：

| 验证 | 关注点 | 结果/日志 |
|---|---|---|
| NATS setup 重跑 | `nats_p1_setup` 幂等，stream/consumer/ACL 与 16 分片配置 | [nats-setup-idempotency-e2e.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/nats-setup-idempotency-e2e.log) |
| Notifications unit | 配置边界/provider/任务状态机/ops 等功能 | [notifications-unit.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/notifications-unit.log) |
| 迁移/schema | 迁移契约与独立数据库/角色 | [migration-contract.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/migration-contract.log) |
| 启动/就绪 | 真实依赖 required probes、缺依赖/provider 配置失败 | [startup-integration.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/startup-integration.log) |
| NATS 基础设施 | 真实 stream/consumer/ACL | [nats-infrastructure-e2e.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/nats-infrastructure-e2e.log) |
| worker ownership | SIGTERM 释放、重启重获、SIGKILL 后 TTL 接管 | [worker-ownership-e2e.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/worker-ownership-e2e.log) |
| 9.5 意图/重启 | worker 优雅重启后 pending/received 任务继续处理、真实依赖与 DLQ | [intent-processing-e2e.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/intent-processing-e2e.log) |
| 9.6 token/badge 回归 | 真实 server/worker、身份与通知设置回归 | [push-token-badge-e2e.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/push-token-badge-e2e.log) |
| 9.8 task 恢复 | 硬杀 worker、lease 过期/新 worker 重领、DLQ/replay/stats | [task-delivery-e2e.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/task-delivery-e2e.log) |
| 静态/安全 | Notifications 范围全 target 检查、Clippy、Rustfmt、文档链接、secret scan、无真实凭据/泄漏 | [scoped-static-checks.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/scoped-static-checks.log)、[link-check.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/link-check.log)、[secret-scan.log](evidence/openim-im-parity/phase9/20261219-notifications-operations/logs/secret-scan.log) |

- 当前环境没有真实 FCM/GeTui/JPush 凭据或目标设备；真实请求/响应/设备结果按 [任务 9.10 REPORT](evidence/openim-im-parity/phase9/20261219-notifications-real-delivery/REPORT.md) 记录为 blocked。上述测试中的本地 provider stub/未监听端口只用于验证失败状态机和消息主链解耦，不能代替 9.10。
- 9.11 证据、命令、退出码和清理状态见 [任务 9.11 REPORT](evidence/openim-im-parity/phase9/20261219-notifications-operations/REPORT.md)。完整历史证据见 [证据索引](evidence/openim-im-parity/README.md)。

## 11. 相关文件

- 契约/计划：[Notifications 契约](openim-notifications-contract.md)、[通知验收计划](openim-notifications-acceptance-plan.md)、[总体验收计划](openim-im-parity-acceptance-plan.md)。
- 模板：[notifications.env.example](../../syncwave-rust/deploy/config/notifications.env.example)、[notifications.worker.env.example](../../syncwave-rust/deploy/config/notifications.worker.env.example)、[notifications.ops.env.example](../../syncwave-rust/deploy/config/notifications.ops.env.example)、[notifications.migrate.env.example](../../syncwave-rust/deploy/config/notifications.migrate.env.example)。
- NATS setup/ACL：[nats_p1_setup.rs](../../syncwave-rust/crates/platform/examples/nats_p1_setup.rs)、[nats.conf](../../syncwave-rust/deploy/compose/nats.conf)。
- 实现：[server 入口](../../syncwave-rust/services/notifications/src/bin/server.rs)、[worker 入口](../../syncwave-rust/services/notifications/src/bin/worker.rs)、[ops 入口](../../syncwave-rust/services/notifications/src/bin/ops.rs)、[服务说明](../../syncwave-rust/services/notifications/README.md)。
- 验证入口：[任务 9.11 证据报告](evidence/openim-im-parity/phase9/20261219-notifications-operations/REPORT.md)、[任务 9.10 阻塞记录](evidence/openim-im-parity/phase9/20261219-notifications-real-delivery/REPORT.md)。
