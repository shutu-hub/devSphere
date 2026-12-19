# 同频（Syncwave）P1 核心消息链路与项目骨架设计

日期：2026-12-15（2026-12-16 更新范围状态）；工作分支：`refactor`；性质：P1目标设计；S1 技术地基与 Electron 桌面壳已通过独立验收，P1-F 后端地基、S2 Identity 认证与 S3 Collaboration 房间/消息已实现并自测；用户已确认下一目标为 P1 完整核心闭环（S2–S7），当前 WS/Outbox Worker/同步/聊天页尚未进入。

关联：[完整 IM 系统目标](complete-im-system-scope.md)、[生产级目标架构](production_architecture.md)、[低分项设计加固](design-hardening.md)、[设计复核](design-review.md)、[精炼设计提示词](../engineering/lean-design-prompt.md)、[开发规范](../engineering/development-standards.md)、[验收标准](../engineering/acceptance-standard.md)。

具体S0–S7任务/退出条件见 [P1执行计划](p1-execution-plan.md)；首阶段`p1-project-skeleton`只覆盖真实技术地基与公共壳，验收见 [骨架专项计划](../engineering/p1-skeleton-acceptance-plan.md)，不是一次创建本文所有未来业务目录/Worker。

S1当前已按用户授权创建 `syncwave-rust/` 三服务技术入口和 `syncwave-web/` Electron/shadcn 桌面公共壳，并由第二轮未参与实现的独立验收在严格 S1 范围判 passed；P1-F 已建立三服务入口骨架、Identity/Collaboration P1 核心表与独立迁移角色（见 [P1-F证据](../engineering/evidence/p1/P1-F/20261216-s1/REPORT.md)）；S2 已实现真实 Identity 注册/登录/refresh/退出/一次性票据/内部 caller 认证与真实 auth 页面（见 [S2证据](../engineering/evidence/p1/S2/20261216-s1/REPORT.md)）。本文件其余业务目录、聊天/WS/同步实现仍是后续目标，不能当作已存在。S1 执行结果与未验证边界见 [S1证据摘要](../engineering/evidence/p1-project-skeleton/20261215-s1/REPORT.md)。

桌面方向已明确：Electron Windows壳 + React单SPA，微信式导航/会话/主区采用原创年轻现代UI；[桌面合同](../engineering/desktop-ui-design-contract.md)定义窗口、真实空态、最小IPC/安全和打包。syncwave-web保留为renderer/desktop工程名，不重命名遗留前端。

## 0. 正常路径优先，不把恢复机制铺满业务

第一性原理：可信身份执行有权限的操作，数据库保存事实，提交后返回结果；只有具体失败会破坏这个结果时才增加恢复机制。

| 行为 | 正常执行 | 何时处理异常 |
|---|---|---|
| 资料/房间/历史查询 | 一次查询并展示 | 错误明确返回，按用户操作或该查询明确配置的有限策略再请求；不默认全局重试 |
| 更新资料、创建房间、成员操作 | 校验 → 业务操作 → SQL/事务 → 返回 | 冲突/权限/输入错误不重试；有实际重复风险的接口单独定义操作身份，不统一建幂等表/补偿器 |
| 发送消息 | 一次发送、一笔本地事务、一个 `persisted` ACK | ACK 丢失/结果未知时复用原 `client_msg_id`，不生成新身份、不盲目重复发送 |
| WS 正式事件 | 合并到正式缓存并展示 | 首次、重连、缺口、过期或独立校准发现陈旧时才补拉，不每条 WS 再发 HTTP 同步 |
| 更新已读 | 一次单调更新 | 明确失败返回；不创建已读任务链或通用重试器 |
| Outbox 发布 | 领取 → 发布 → publish ack → 标记成功 | 已提交事实与外部发布之间确有故障窗口，才持久保留任务并有界重试 |

身份/权限、事务、正确的幂等身份和资源清理不是可删的包装。目录只表达职责：没有真实职责不建空文件；不为每个 Service 建 Interface/Impl，不预建 RetryExecutor、通用 UnitOfWork、同步引擎、第二套正式缓存。相关能力在其实现 change 前冻结，不要求未进入 P1 的全部 schema/ADR 一次完成。本文件的路线图不授权 Apply。

## 1. 本轮范围

本轮先做**生产级核心消息链路 + 可运行项目骨架**，不实现信任安全/治理、管理运营、RTC、动态/社区、Files、Notifications、Search、开放平台等后续模块。

### In Scope

- Rust workspace：共享基础 crate + 三个可运行服务 `identity`、`collaboration`、`realtime`（同一服务内两个部署入口：Gateway、Router）。
- Electron内React单SPA：后续登录/会话/消息/已读与恢复；S1只桌面框架、真实技术状态和未接入空态，不提供假消息。
- PostgreSQL + SQLx migrations、Redis 在线租约、NATS JetStream 业务事件、Core NATS 节点投递。
- 核心消息不变量：事务提交后 `persisted` ACK、客户端幂等、房间 `room_seq`、Outbox、持久同步日志、成员/权限版本、统一 `/sync`。
- 生产工程基线：配置/密钥、健康检查、结构化日志/指标、优雅退出、迁移、Compose、核心链路故障注入和独立验收计划。

### Out of Scope

- Files/媒体、Notifications/推送、Social/动态、搜索、Bot/Webhook、信任安全与治理、管理与运营、RTC/通话、AI、跨区域多活、E2EE。
- 六类服务目录规范全部定义，但 P1 不创建 Files/Notifications/Social 的空壳可执行服务；这些服务在对应阶段按同一模板建立，避免“假服务/假接口”。
- 不使用Garfish，采用Electron安全壳内单React SPA，Main不变成业务owner（见第8节）。

## 2. 仓库总体结构

目标新仓库根目录使用 `syncwave/`；当前实际工作区仍为 `devSphere`，本轮不改工作目录或遗留工程目录。

```text
syncwave/
├─ AGENTS.md
├─ openspec/
├─ docs/
├─ syncwave-rust/
│  ├─ Cargo.toml                  # workspace 聚合
│  ├─ Cargo.lock
│  ├─ rust-toolchain.toml
│  ├─ crates/
│  │  ├─ platform/                # 技术基础：配置、日志、错误、HTTP/服务认证中间件
│  │  ├─ contracts/               # 事件信封、WS 协议、内部/外部 API 类型（无业务表实体）
│  │  ├─ clients/                 # 版本化内部 HTTP 客户端（Identity/Collaboration）
│  │  └─ testkit/                 # 集成测试夹具：临时 PG/NATS/Redis、租户/令牌生成
│  ├─ services/
│  │  ├─ identity/
│  │  ├─ collaboration/
│  │  ├─ realtime/
│  │  ├─ files/                   # P1 仅保留目录规范/README，后续变更实现
│  │  ├─ notifications/           # 同上
│  │  └─ social/                  # 同上
│  └─ deploy/
│     ├─ compose/
│     │  ├─ docker-compose.dev.yml
│     │  └─ nats/jetstream.conf
│     └─ config/
├─ syncwave-web/                 # React 单 SPA（替代 legacy Vue 工程）
└─ legacy/                        # 现有 Java/Vue 迁移期保留（不强行改名，按迁移方案处理）
```

> 现有 Java/Vue 目录先保留在原位置，迁移时逐步收敛；不要把本次规划误认为已经重命名/删除遗留代码。

### 2.1 共享 crate 规则

- `platform`：`config`、`telemetry`、`error`、`http`（统一错误/请求 ID/超时）、`auth`（服务认证中间件）、`db`（SQLx 连接池/事务辅助）、`nats`（连接/重连/客户端封装）。不放业务状态和表实体。
- `contracts`：事件信封/事件 payload、WS 帧、内部 API DTO；只含可序列化类型和协议常量，不含业务规则。
- `clients`：对 Identity/Collaboration 的内部调用客户端，带超时、关联 ID；默认一次调用，仅在具体操作同时满足暂时失败、重复安全和恢复需要时配置有限重试，不包含数据库访问或业务授权判断。
- `testkit`：可恢复集成测试环境；禁止依赖生产数据。

## 3. 服务目录结构

### 3.1 统一骨架模板

```text
services/<service>/
├─ Cargo.toml
├─ README.md                  # owner、接口、运行/迁移/验收入口
├─ config/
│  └─ example.toml            # 非秘密配置示例
├─ migrations/
│  └─ 0001_init.sql           # 版本化、只追加
├─ src/
│  ├─ lib.rs                  # 对外导出/应用装配入口
│  ├─ bin/
│  │  ├─ server.rs            # API/HTTP 入口（需要时）
│  │  ├─ outbox.rs            # Outbox Worker（需要时）
│  │  └─ router.rs            # Realtime Router（仅 Realtime）
│  ├─ config.rs
│  ├─ telemetry.rs
│  ├─ domain/
│  │  ├─ mod.rs
│  │  └─ ...                  # 实体/值对象/不变量/权限版本
│  ├─ application/
│  │  ├─ mod.rs
│  │  ├─ ports.rs             # repository/事件/外部依赖端口
│  │  ├─ commands/            # 业务写操作（按能力分文件）
│  │  └─ queries/             # 业务读操作（按能力分文件）
│  ├─ adapters/
│  │  ├─ http/                # 外部/内部路由、DTO、错误映射、中间件
│  │  ├─ persistence/         # PostgreSQL repository、事务、SQLx
│  │  ├─ messaging/           # JetStream 发布/消费、Inbox/Outbox 适配
│  │  └─ redis/               # 本服务命名空间缓存/租约（如需要）
│  ├─ workers/                # Outbox/Inbox/投影/定时任务（按需要）
│  └─ main.rs / error.rs      # 如有明确需要，避免无意义空文件
└─ tests/
   ├─ contract/               # API/事件/WS 契约测试
   ├─ integration/            # 真实 PostgreSQL/Redis/NATS 集成
   └─ concurrency/            # 事务/竞争/故障矩阵
```

目录是职责指引，不要求每个目录放空文件；没有真实职责的层/目录暂不创建。

### 3.2 Identity 服务

```text
services/identity/
├─ migrations/0001_identity_init.sql
├─ src/
│  ├─ bin/server.rs
│  ├─ domain/
│  │  ├─ user.rs
│  │  ├─ session.rs
│  │  └─ device.rs
│  ├─ application/
│  │  ├─ ports.rs
│  │  ├─ auth/
│  │  │  ├─ register.rs
│  │  │  ├─ login.rs
│  │  │  ├─ refresh.rs
│  │  │  ├─ logout.rs
│  │  │  ├─ issue_ws_ticket.rs
│  │  │  └─ verify_ws_ticket.rs
│  │  └─ users/{get_me.rs, update_me.rs, get_profile.rs, batch_profiles.rs}
│  ├─ adapters/
│  │  ├─ http/{router.rs, auth_routes.rs, user_routes.rs, internal_routes.rs, dto.rs, error.rs, middleware.rs}
│  │  ├─ persistence/{users.rs, sessions.rs, devices.rs}
│  │  └─ cache/ws_ticket_store.rs
│  └─ telemetry.rs
└─ tests/{auth_integration.rs, ws_ticket_integration.rs, contract.rs}
```

P1 不创建 Identity 的 Outbox/业务事件 Worker；等用户资料/会话事件有真实消费者时再增加。

### 3.3 Collaboration 服务

```text
services/collaboration/
├─ migrations/0001_collaboration_init.sql
├─ src/
│  ├─ bin/{server.rs, outbox.rs}
│  ├─ domain/{room.rs, membership.rs, message.rs, conversation.rs, sync.rs, events.rs}
│  ├─ application/
│  │  ├─ ports.rs
│  │  ├─ rooms/{create_room.rs, list_rooms.rs, get_room.rs, add_member.rs, remove_member.rs}
│  │  ├─ messages/{send_message.rs, list_messages.rs, update_read.rs}
│  │  └─ sync/{build_sync.rs, membership_snapshot.rs}
│  ├─ adapters/
│  │  ├─ http/{router.rs, room_routes.rs, message_routes.rs, read_routes.rs, internal_routes.rs, dto.rs, error.rs, middleware.rs}
│  │  ├─ persistence/{rooms.rs, members.rs, messages.rs, sync_log.rs, outbox.rs}
│  │  └─ messaging/jetstream_publisher.rs
│  ├─ workers/outbox.rs
│  └─ telemetry.rs
└─ tests/{message_integration.rs, concurrency.rs, sync_integration.rs, outbox_integration.rs}
```

P1 只需要 `inbox` 基础设施设计；只有 Collaboration 消费其他服务事件时才创建 Inbox 表/Worker，避免无消费者空表。

### 3.4 Realtime 服务

```text
services/realtime/
├─ src/
│  ├─ lib.rs
│  ├─ bin/{gateway.rs, router.rs}
│  ├─ domain/{connection.rs, lease.rs, routing.rs, protocol.rs, membership.rs}
│  ├─ application/
│  │  ├─ ports.rs
│  │  ├─ gateway/{accept_connection.rs, send_outbound.rs, handle_command.rs}
│  │  ├─ router/{route_message.rs, resolve_targets.rs, membership_cache.rs}
│  │  └─ sync_bff/{compose_sync.rs}
│  ├─ adapters/
│  │  ├─ ws/{connection.rs, protocol.rs, auth.rs, outbound_queue.rs}
│  │  ├─ http/{router.rs, sync_routes.rs, health.rs}
│  │  ├─ redis/{leases.rs, membership_cache.rs}
│  │  └─ nats/{jetstream_consumer.rs, core_publisher.rs}
│  ├─ telemetry.rs
│  └─ clients/{identity.rs, collaboration.rs}
└─ tests/{gateway_integration.rs, router_integration.rs, ws_reconnect.rs, sync_bff_integration.rs}
```

- Gateway 与 Router 同源，可共用一个镜像、不同 `bin` 入口；P1 部署基线为**单 Router**（Gateway 可多实例），多 Router 共享投影/版本 CAS 属于扩容阶段设计，不作为 P1 前置。
- Realtime 没有业务数据库迁移；Redis 是租约/投影缓存，NATS consumer 进程有持久消费位点；业务事实仍由 Collaboration 保存。

### 3.5 Files / Notifications / Social（后续阶段目录规范）

三个服务在后续变更中按同一骨架创建，P1 不生成空壳进程：

- **Files**：`domain/{upload.rs, object.rs, reference.rs}`、`application/uploads/{initiate, complete, cancel}.rs`、`application/downloads/{authorize}.rs`、`application/references/{reserve, bind, reconcile}.rs`、`adapters/s3`、`workers/{cleanup.rs, reconcile.rs}`。
- **Notifications**：`domain/{notification.rs, preference.rs, delivery.rs}`、`application/notifications/{list, read, update_preferences}.rs`、`application/delivery/{dispatch, retry}.rs`、`adapters/providers/{apns, fcm, smtp, sms}`、`workers/{inbox_consumer.rs, delivery.rs}`。
- **Social**：`domain/{post.rs, comment.rs, reaction.rs, visibility.rs}`、`application/posts/{create, get, delete, feed}.rs`、`application/comments/{create, list}.rs`、`application/visibility.rs`、`adapters/http`、`persistence`。

## 4. API 与事件契约（P1）

统一约定：

- 外部业务 API 前缀 `/v1`；内部服务 API 前缀 `/internal/v1`，只允许服务认证和受控网络访问，不暴露给浏览器。
- 认证：浏览器使用 `Authorization: Bearer <access_token>`；WS 使用 Identity 签发的一次性短期 `ws-ticket`。服务内部调用使用服务身份凭证/受控网络，不接受浏览器伪造的用户 ID header。
- ID 在 JSON 中使用字符串；时间为带时区 ISO 8601 UTC；分页使用稳定 cursor/序号；错误格式统一（如 `{error:{code,message,details?,request_id}}`，具体字段冻结在契约测试）。
- 写操作带 `Idempotency-Key` 或业务 `client_msg_id` 的接口必须符合各自的幂等契约；不把任意接口都套上幂等表。
- 路由/方法/字段的最终路径在 P0 契约测试中冻结；下表是 P1 骨架的目标接口集合。

### 4.1 Identity API

| 类型 | 方法与路径 | 用途 |
|---|---|---|
| 外部 | `POST /v1/auth/register` | 注册账号，返回用户 ID/基础资料 |
| 外部 | `POST /v1/auth/login` | 登录，创建会话/设备，返回 access/refresh token |
| 外部 | `POST /v1/auth/refresh` | 轮换刷新令牌 |
| 外部 | `POST /v1/auth/logout` | 撤销当前会话 |
| 外部 | `POST /v1/auth/ws-ticket` | 为已认证会话签发一次性短期 WS 票据 |
| 外部 | `GET /v1/users/me` / `PATCH /v1/users/me` | 获取/更新当前用户资料 |
| 外部 | `GET /v1/users/{user_id}` | 获取可见用户资料 |
| 内部 | `POST /internal/v1/auth/sessions/verify` | 校验 access token/会话并返回可信用户上下文 |
| 内部 | `POST /internal/v1/auth/ws-tickets/verify` | 校验并消费一次性 WS 票据 |
| 内部 | `POST /internal/v1/users/batch` | 批量获取受控用户资料投影 |
| 运维 | `GET /health/live` / `GET /health/ready` / `GET /metrics` | 健康与指标 |

### 4.2 Collaboration API

| 类型 | 方法与路径 | 用途 |
|---|---|---|
| 外部 | `POST /v1/rooms` | 创建私聊/群聊房间（成员集合、类型、名称） |
| 外部 | `GET /v1/rooms` | 当前用户会话列表（分页/游标） |
| 外部 | `GET /v1/rooms/{room_id}` | 房间详情、成员数与权限版本 |
| 外部 | `GET /v1/rooms/{room_id}/members` | 房间当前成员分页列表 |
| 外部 | `POST /v1/rooms/{room_id}/members` | 添加成员/邀请 |
| 外部 | `DELETE /v1/rooms/{room_id}/members/{user_id}` | 移除成员/退群；使用期望 membership epoch/版本防止旧请求作用于重入后的新关系，不默认自动重试 |
| 外部 | `POST /v1/rooms/{room_id}/messages` | 发送消息（`client_msg_id` 幂等），返回 `persisted` ACK |
| 外部 | `GET /v1/rooms/{room_id}/messages?before_seq=&after_seq=&limit=` | 正常历史/新消息读取，不用于证明旧消息编辑/撤回已恢复 |
| 外部（同一入口的恢复模式） | `GET /v1/rooms/{room_id}/messages?after_change=&limit=` | 扫描既有房间变更日志，返回最新消息实体/删除标记与扫描进度；与 before/after_seq 模式互斥 |
| 外部 | `PUT /v1/rooms/{room_id}/read` | 更新当前用户已读位置（单调 `last_read_seq`） |
| 内部 | `POST /internal/v1/rooms/{room_id}/messages` | 供 Realtime WS 命令复用的发送入口，使用可信内部用户上下文 |
| 内部 | `PUT /internal/v1/rooms/{room_id}/read` | 供 Realtime WS 命令复用已读更新 |
| 内部 | `GET /internal/v1/sync?since=<cursor>&limit=` | 供 Realtime `/v1/sync` BFF 获取 Collaboration 增量 |
| 内部 | `GET /internal/v1/rooms/{room_id}/membership-snapshot` | 返回权威成员快照与 `acl_version`，供 Router 投影回源 |
| 运维 | `GET /health/live` / `GET /health/ready` / `GET /metrics` | 健康与指标 |

**P1 事件（JetStream）**：

- `message.created`：`event_id`、`event_type`、`schema_version=1`、`aggregate_id=room_id`、`aggregate_version=room_seq`、`occurred_at`、`trace_id`、`data{message_id, room_id, room_seq, sender_id, client_msg_id, message_version, change_cursor, content_type, content, created_at, room_acl_version}`。
- `message.updated`：编辑/撤回等变更；聚合为 `message_id`、版本为消息实体版本；携带原始 `room_seq`、`room_id`、`change_cursor`、本次 `room_acl_version`、变更类型与必要字段/删除标记。不能用较新的 change cursor 放行加入前消息正文。
- `room.created`、`room.member.changed`：房间/成员变化；成员变化按房间 ACL 版本解释，携带目标用户、`membership_epoch`、`acl_version`、操作类型及可见性边界。协议版本、消息创建序号、实体版本、房间变更位置和 ACL 版本不混用；subject 过滤后的消费者不把不相关事件的版本间隔判成消息缺口。
- Payload 最小必要：允许小消息携带受控正文以直接展示；大对象不入事件，日志/指标不打印正文或令牌。不是所有事件都只允许 ID，也不为追求 ID-only 让每次正常投递增加回源查询。
- subject 草案：`events.collaboration.message.created`、`events.collaboration.room.member.changed`；具体 subject/Stream 配置在 P0 冻结，schema 版本放在事件 envelope，避免用 subject 冒充版本控制。

### 4.3 Realtime API 与 WS 协议

| 类型 | 入口 | 用途 |
|---|---|---|
| 外部 HTTP | `GET /v1/sync?since=<opaque_token>&limit=` | 统一同步 BFF：认证后调用 Collaboration `/internal/v1/sync`，P1 返回控制变化和可见房间摘要分页；未来合并 Notifications |
| 外部 WSS | `GET /ws?ticket=<one-time-ticket>` | WebSocket 升级；票据校验/消费后建立连接租约 |
| 运维 | `/health/live`、`/health/ready`、`/metrics` | Gateway 健康与指标 |
| 内部 | JetStream durable consumer `realtime-router` | 消费 `message.created` 等业务事件，按成员/租约路由 |
| 内部（扩容阶段） | 共享成员投影/projector | P1 单 Router 使用带版本缓存 + Collaboration 快照回源；多 Router 才引入共享投影/版本 CAS |
| 内部 | Core NATS `delivery.node.<node_id>` | Router → 目标 Gateway 节点瞬时投递 |

**WS 客户端 → Gateway**：

- `message.send`：`{request_id, room_id, client_msg_id, content_type, content}`；Gateway 调 Collaboration 内部发送入口，返回 `message.persisted` 或错误。
- `message.read`：`{request_id, room_id, last_read_seq}`；调 Collaboration 内部已读入口。
- `ping`：应用级心跳/探活；服务端返回 `pong`。WS 协议层 ping/pong 也要实现。

**Gateway → 客户端**：

- `connection.ready`：`{connection_id, user_id, server_time}`。
- `message.persisted`：`{request_id, client_msg_id, message_id, room_id, room_seq, server_time}`（发送方持久化 ACK）。
- `message.created`：正式消息事件（按房间/权限目标推送）。
- `message.updated`：编辑/撤回等变更。
- `read.updated`：已读位置变化（必要时）。
- `sync.required`：成员/权限或路由投影不确定时要求客户端执行 `/sync`。
- `error`：`{code, message, retryable, request_id?}`。
- 帧统一带 `type`、`version`、可选 `request_id`/`event_id`；协议版本化，未知/不支持版本明确报错。

P1 传输与连接实现决定（源码复核后冻结）：

- 传输使用 WebSocket over TLS，HTTP REST 使用 JSON；P1 WS 应用帧采用严格 schema 的版本化 JSON（`serde` 显式类型、错误码/关闭码冻结），将 Protobuf/二进制作为后续协议版本评估，不能在未冻结版本/兼容期前切换载荷格式；事件仍使用版本化信封。
- Rust 实现使用 `axum::extract::ws`（内部 `tokio-tungstenite`）+ Tokio + Tower/tower-http + `bytes`；需要自定义帧时使用 `tokio_util::codec`。P1 不引入 `fastwebsockets`、不引入 Centrifugo、不引入 Actor 框架或“Rust Netty”抽象；除非压测证明 WS 编解码是瓶颈，再通过传输适配层评估替换。
- 每连接采用独立 reader/writer task 或等价拆分，writer 独占 socket；出站使用有界队列，**同时限制消息数与待写字节数**（基线参考 1MiB/级别，最终由压测冻结），写超时/心跳/空闲超时/连接关闭码明确；慢客户端满队列按策略断开并走 `/sync`，禁止 `Mutex<Writer>` 跨 `await` 阻塞写，禁止无限队列。
- 连接表和房间/用户索引在节点内分片，共享 NATS/Redis 客户端；**禁止每 WebSocket 连接创建一个 Redis/NATS subscriber，广播复用共享客户端 + 本地连接 fanout**。
- Router 在完成本次节点路由发布尝试后 ACK JetStream 消费（不是等待 Gateway/客户端送达 ACK，也不无限重试每个节点）；Core NATS 瞬时投递失败由 `/sync` 恢复；毒消息按最大重试进入失败记录/死信。
- 节点启动只清理本节点/本 generation 的残余租约，不按 region 清空其他节点的 presence；权限变化通过版本/epoch 使旧路由失效。

统一 `/sync` 的 P1 契约决定（恢复旁路，不是每个操作的前置）：

- token 是版本化 opaque 值，校验完整性，绑定用户/设备/会话，内部只包含用户控制水位；未来有真实第二服务时再组合其水位。每个房间的消息/变更 cursor 不进入总 token，也不预建服务端 per-device 投影。P1 Realtime 只认证/转接 Collaboration，不生成假通知结果或通用聚合引擎。
- 一轮从 PostgreSQL 主库捕获已提交用户控制上界 `H`；控制日志只分页读 `(old,H]`，房间摘要按稳定 `room_id` keyset 枚举。分页 token 绑定原水位、H、身份及控制/目录各自位置；只有控制页和全部摘要页均完成并合并才保存 H，失败保留原 token。同步日志位置用同范围事务计数锁分配并与日志一起提交，不用 nextval 最大值当提交水位；多用户计数锁按 user_id 固定排序。
- H 只界定控制日志，普通当前态摘要可能提前看到 H 后创建/重入等状态；不声称跨页原子快照、不持有跨 HTTP 页事务。后续轮重放控制时，成员状态按 `(room_id,user_id,membership_epoch)` 和同 epoch 的 ACL/成员版本合并；旧 epoch 移除只清对应 epoch，旧 active 摘要不能复活已应用的移除。新成员/房间落在扫描位置之前的变化由后续控制日志和独立校准补齐。
- 增量扫描不凭某一页缺席删除本地房间；按对应 epoch 的明确控制移除处理。`reset_required` 返回 `reset_scope`，完整重建受影响目录/投影并合并重叠变化，未确认待发不因 reset 被删除。
- **目录控制进度与房间内容进度独立。** 摘要头只标记 dirty；未打开房间可以失效旧内容缓存并在打开时加载，不要求同步全部历史后才能提交 H，不把 dirty 房间标为内容已完整恢复。
- 正常 WS 事件按实体版本立即合并/展示，不逐条触发 HTTP 补拉；它不是扫描完整性的证明，不直接跳高已完成的 HTTP 房间变更 cursor。首次、重连、明确缺口、过期、网络恢复/页面重新活跃时按需要校准。
- Core NATS 上游可丢失，健康 TCP/WS 不代表事件一定已到 Gateway。针对该真实不可检测漏尾部路径，设置独立、有界间隔、带抖动的分批摘要校准；即使控制 H 不变也检查摘要。间隔、最大陈旧窗口、扫描耗时与资源预算在 P1 专项验收前冻结；不绑定每条业务动作、不每次校准拉全部历史、不无限热重试。
- 扫描期间客户端缓冲和房间补拉并发有上限，超限取消本轮、保留旧进度并退避/显式提示；不能依赖服务器队列满来限制浏览器内存。正常加载失败由界面明确呈现，不把所有 GET 配成自动重试。部分服务进入后其失败不能变成假空结果。
- 迟到 REST 页面不能覆盖 WS 新版本，原 ACK 仅关联待发结果；草稿/输入状态是设备本地状态，不默认跨设备共享。

房间变更读取的最小合同：

1. `after_change` 模式直接扫描已有 `room_events` 的 `(L,U]`，U 为本轮捕获的已提交房间变更水位；后续页固定 U，分页上下文绑定用户、房间、membership epoch 和扫描位置。使用本服务查询批量返回涉及消息的当前最新实体或 tombstone，避免每消息逐条回源。
2. 响应包含 `items`、`next_cursor`、`has_more`、`reset_required`/范围；next 按已扫描日志位置推进，has_more 按未扫描日志判断。空/被可见性过滤/同实体多次变化合并后的页也可能推进，不能用返回条数或最高实体 version 判完成。
3. 每页复验当前权限、epoch 和变更日志保留下界；历史可见性用原消息 room_seq，不用编辑发生位置。实体可比 U 更新，允许提前合并，但 cursor 只承认所扫描的范围。
4. 首次空缓存：短数据库快照同时给有界历史页与变更基线，再补基线之后的变化；后续历史页不能跳高旧缓存的变更进度。只有恢复页合并成功才推进房间 cursor；若持久化缓存，实体与其进度保持一致，不能仅保存高水位而丢掉实体。

### 4.4 后续服务接口边界（不进入 P1 实现）

- **Files**：`POST /v1/files/uploads`、`POST /v1/files/{id}/complete`、`POST /v1/files/{id}/cancel`、`POST /v1/files/{id}/download-authorization`；内部 `POST /internal/v1/files/references/reserve|bind`；事件 `file.ready`、`file.bound`、`file.deleted`。
- **Notifications**：`GET /v1/notifications`、`POST /v1/notifications/{id}/read`、`GET/PATCH /v1/notification-preferences`；内部消费业务事件并写发送任务；事件 `notification.created`。
- **Social**：`POST /v1/posts`、`GET /v1/feed`、`DELETE /v1/posts/{id}`、`POST/DELETE /v1/posts/{id}/likes`、`POST/GET /v1/posts/{id}/comments`；敏感可见性校验通过 Collaboration 内部关系契约完成。
- **信任安全/治理、管理与运营、RTC**：不创建 P1 服务/接口；后续独立 OpenSpec 变更设计。搜索/Open Platform 同理。

## 5. P1 最小数据与事务设计

### 5.1 Identity

- `users`：身份主体与展示资料；ID 对外字符串、内部类型在 schema 冻结。
- `user_credentials` / `sessions` / `devices`：密码/凭据、可撤销会话、设备与刷新令牌；refresh token 只存哈希。
- WS 票据：短期一次性，Redis TTL/消费标记；丢失票据只需重新获取，不影响业务状态。
- 所有登录/刷新/注销/票据验证必须用真实 PostgreSQL（及实际 Redis）验证，不用全内存替身。

### 5.2 Collaboration

- `rooms`：类型、名称、`last_seq`、`acl_version`、时间戳等。
- `room_members`：当前/历史成员关系、角色、`membership_epoch`、`last_read_seq`、加入/离开时间。
- `messages`：`message_id`、`room_id`、`sender_id`、`client_msg_id`、不可变原请求指纹 `request_hash`/原 ACK 字段、`room_seq`、内容/类型、消息实体版本/状态、时间；唯一约束覆盖 `(room_id, room_seq)` 和 `(room_id, sender_id, client_msg_id)`。编辑/撤回不改原请求指纹；在允许重试窗口内保留最小幂等身份，不把正文清理变成同键可再次创建。
- `room_events` / `user_control_events`：用于统一 `/sync` 的房间消息变更与用户控制变化；具体表结构/游标在 P0 冻结，不能用 identity 自增值直接当提交游标。
- `outbox_events`：与消息/成员变更同事务提交；Worker 用租约/`SKIP LOCKED` 领取并发布 JetStream，失败重试、状态和 fencing 可观察。
- 发送消息：事务外验证可信身份和输入，事务内锁房间后查询本发送者已有键；匹配只返回原最小 ACK，异内容冲突，不重复写日志/Outbox。新键才锁/复验当前成员权限，分配 room_seq，写消息、房间摘要/变更日志/Outbox并提交；事务内无外部调用。普通消息不逐成员复制控制日志；成员、用户已读等必要控制变化单独记录。身份撤销不因返回原 ACK 而绕过。
- `/sync` 的房间摘要分页必须覆盖全部可见房间；房间摘要包含 `room_seq`/mutation 版本/`membership_epoch`/`acl_version`/用户级 `last_read_seq`，供客户端比较，而不是让客户端每房间维护一个必须塞进 token 的 cursor。
- 消息可见性下界由 `membership`/`join_seq`、清除/删除边界和保留/归档 floor 共同决定；新成员默认不读取加入前历史消息，只有产品显式配置例外时才允许，并必须写入验收场景；成员离群/重入使用 epoch 与可见区间记录。
- `last_read_seq` 是**用户级聊天已读位置**（同一用户多设备共享，读后同步给其他设备）；`delivered`/连接 ACK 是设备/连接级；两者都不是 `/sync` 游标。同步日志 cursor 独立推进，不能把 read_seq 当同步进度。
- 消息写入不更新每个成员的会话/未读行：房间行保存 `last_seq`/最后消息摘要，成员行保存用户级 `last_read_seq` 和可见边界；会话列表通过房间摘要/成员索引/按需缓存投影读取，避免每条群消息 O(成员数) 写放大。
- 正常已读使用一次单调更新，同 epoch 的 last_read_seq 合并取最大值；无实际推进不重复制造副作用。摘要中的最后消息也遵循可见性边界，不泄露加入前正文。精确未读还是 has_unread、私聊成员对是否唯一属于相关数据模型的产品冻结项，不擅自假定或预建未读引擎；成员条件操作验证期望 epoch/版本，不默认重试。

### 5.3 Realtime

- 不创建业务表；Redis 命名空间存 `(user_id, device_id, connection_id, node_id, expires_at)` 租约及房间/成员投影缓存。
- Gateway 每连接有界发送队列（消息数+字节数双限）和独立 writer task；P1 单 Router 自身消费 `room.member.changed` 维护本地版本化成员缓存（单 Router 才成立；也可短 TTL 刷新），按权限和租约解析目标，聚合节点后经 Core NATS 节点 subject 下发；成员缓存缺失/版本不匹配/Redis 失败时回源 Collaboration 快照，回源失败 fail-closed、由 `/sync` 恢复。
- 多 Router 共享成员投影/projector/版本 CAS 是扩容阶段设计；若 P1 要部署多 Router，必须先补该设计及版本竞争/回源/撤销测试，不能假设单个 durable consumer 会让所有 Router 收到成员事件。
- Router 消费 ACK 只表示本轮路由尝试已按策略处理（发布到节点 subject 或明确失败），不等于接收设备收到；不在 Gateway/网络失败上无限重试同一事件，按重试预算进入失败记录/死信，由客户端同步补齐。
- Redis 仅存连接租约与可重建成员投影；共享 NATS/Redis 客户端，禁止每连接新建 broker 订阅；节点退出清理本地连接/租约，崩溃节点靠 TTL/epoch 失效。
- JetStream durable consumer 的消费位点/重试/失败记录由 NATS 和 Realtime 运维配置管理；不把 Redis 当业务事实。
- 撤销后的新消息携带新 ACL，落后缓存必须回源/放弃，已移除成员不得接收；旧消息在撤销前提交、之后到达不自动等于新消息泄露，已授权进入在途的范围和最大窗口在实施前冻结。发现撤销立即丢弃无权队列项，不能靠客户端清理授权，也不承诺追回已发网络字节。当前协议不给所有旧在途正文“提交时刻零窗口”承诺，不默认加同步撤销屏障/每帧远程鉴权。
- 回源最新成员不意味着旧正文可转投新加入/重入成员；创建、编辑、撤回都按原消息 room_seq 与目标 epoch/floor过滤。Gateway 检查目标用户/设备/连接代次和已知失效版本，不拥有第二份权威成员规则。
- 毒消息转移用 Realtime 的持久失败入口（可用独立 DLQ Stream），先确认失败记录持久发布再 ACK 原事件，使用原 event_id 关联去重/重放；失败转移本身失败不得先吞原事件。MaxDeliver 不是自动 DLQ，不建立跨 PG/NATS 原子事务，也不为纯路由建业务 Inbox 表。

## 6. 核心流程（P1 验收口径）

```text
1. 客户端登录 → Identity 返回 token；获取一次性 WS ticket
2. 客户端 GET /ws?ticket=... → Realtime 校验票据、建立连接租约
3. 客户端 GET /v1/sync → Realtime BFF 调 Collaboration 内部 sync
4. 客户端一次 POST /v1/rooms/{id}/messages（或 WS message.send）
   → Collaboration 事务：房间锁 + 原幂等结果/新键权限复验 + room_seq + 消息 + 日志 + Outbox
   → 提交后返回 persisted ACK
5. Collaboration Outbox Worker → NATS JetStream
6. Realtime Router 消费 → 成员/权限投影 + Redis 租约 → Core NATS 节点 subject
7. Realtime Gateway → 目标连接 → message.created
8. 客户端直接按 message_id/room_seq/实体版本合并展示，不每条消息同步
9. 首次/缺口/断线/独立校准发现陈旧 → 按受影响范围恢复
10. 成员被移除：新 ACL 排除该成员的新消息；失效队列过滤，控制变化只清对应 epoch
```

核心关系：

- HTTP 发送与 WS `message.send` 必须复用 Collaboration 同一个 `SendMessage` 业务操作，不能在 Realtime 复制权限/幂等/事务逻辑。
- `/v1/sync` 是对外统一协议；Collaboration 内部同步接口的游标格式不要求客户端理解。
- Router 的成员投影属于 Realtime 的派生缓存，不是成员事实；成员事实归 Collaboration，丢失后可重建。
- 初始/重连按第 4.3 节的持久控制上界、稳定摘要分页、版本合并和房间独立恢复推进。正常事件直接展示，恢复旁路不耦合每条消息；测试覆盖跨页变化、重入摘要先到/旧移除后到、连接中断及健康 WS 漏尾部最终校准，不能把 TCP 可靠当全链路可靠。
- 客户端合并以 `message_id`、`room_seq`、实体版本和 `client_msg_id` 为准；迟到的 REST 响应不得覆盖已到达的 WS 更新（参考 Rocket.Chat 的乐观消息合并守卫）。

## 7. P1 接口/实现原则

- API 路径/字段/错误码和 WS 帧类型以 OpenSpec 规格与契约测试为权威；实现前冻结 JSON schema/OpenAPI 与 WS schema，修改同步更新消费者。
- 服务内部不直接读其他服务数据库；需要用户展示资料时通过 Identity 内部批量接口/受控投影；需要成员事实时通过 Collaboration 内部 API/事件。
- Outbox/Inbox/重试/幂等/DLQ 只在真实失败和重放语义需要的位置引入；核心消息链路必须有，普通健康检查不引入。
- 每个服务有真实 `server`/必要 `worker` 入口、独立配置、测试和健康检查；有业务数据库的服务才建 migrations，Realtime 无业务迁移；禁止中央 Worker 跨库运行。
- 所有接口/事件/WS 操作在真实 PostgreSQL/Redis/NATS（隔离环境）验证，不以全 mock 证明链路。
- 安全基线（P1）：opaque access token + Identity 会话验证/受控短时缓存，refresh token opaque 轮换；WS 票据一次性原子消费并绑定用户/设备/会话；WS 连接/HTTP 请求按冻结窗口发现会话撤销（P1 不依赖 Identity Outbox/事件推送）；内部接口身份校验/受控网络，浏览器伪造用户头必须被拒绝；用户/会话/设备作用域和跨用户拒绝测试；NATS/Redis/PG 按服务最小权限。签名 JWT/mTLS/完整组织租户隔离/完整审计平台是 G3 或对应能力阶段，不在 P1 前置。
- P1 内部 caller 允许列表与可信 AuthContext 来源明确；有服务凭证不等于可声明任意 actor。Identity 验证失败不能无限延长缓存有效期；refresh 已提交但响应丢失时明确返回需重新认证或相关操作已冻结的安全恢复结果，不默认宽限复用旧 token。票据 query 在代理/应用/trace 中脱敏、Origin 允许列表和消费后升级失败的资源清理有测试。
- P1 消息恢复/权限/同步读取先走主库；读副本追平、生产 HA/复制确认在对应启用/发布阶段设计。简单保留/清理边界先明确，消息幂等、源事件/消费重放和同步 floor 不相互破坏，不要求永久保留或提前分区。
- 观测基线（P1）：连接队列深度/待写字节、慢客户端、握手/认证、`persisted` ACK、锁等待、Outbox 年龄/失败/DLQ、JetStream lag/ack pending/重投递、同步 `reset_required`/部分失败、权限拒绝和会话撤销。完整 SLO/告警/运行手册、全量安全审计和容量承诺在 G3 压测后冻结；HTTP/WS/JetStream/Core NATS 用 `trace_id`/`request_id`/`event_id` 关联，日志脱敏。

## 8. 前端是否使用 Garfish 微应用？

### 8.1 结论

**不使用Garfish。Electron桌面包装内保持单React SPA、feature-first和共享设计系统；Main/Preload只处理必要桌面边界。**

### 8.2 分析

| 维度 | 单 React SPA | Garfish 微前端 |
|---|---|---|
| 部署/开发复杂度 | 一个构建和部署单元，简单稳定 | 宿主、微应用、运行时注册、独立构建/版本兼容、样式/JS 沙箱和联调成本 |
| 聊天状态 | 一个 WS 连接、一个 TanStack Query 缓存、一个认证会话 | 跨应用共享状态/连接需要事件总线或重复连接，容易破坏消息一致性和权限生命周期 |
| 设计一致性 | shadcn/ui + Tailwind 设计 token 直接共享 | 主题/样式隔离、共享组件版本和跨应用布局容易漂移 |
| 性能与启动 | 路由级 lazy split、单包依赖管理 | 多运行时、加载契约与沙箱可能增加延迟和调试成本 |
| 团队独立性 | 适合当前单一产品/团队；按 feature 边界可演进 | 多团队独立发布时收益明显，当前没有这一真实组织边界 |
| 与后端微服务关系 | 前端的模块化不需要一比一镜像后端服务 | 容易把微服务边界泄漏到前端运行时 |

### 8.3 需要重新评估 Garfish 的条件

只有出现以下真实需求时再建立单独的微前端 ADR/OpenSpec 变更：

- 多个独立团队/仓库需要按不同节奏独立发布前端；
- 已有多个独立前端门户/系统要被嵌入统一工作台；
- 第三方应用/插件需要独立运行时隔离；
- 明确需要跨系统共享壳层，而单 SPA 的 module/package 边界无法满足。

即使到那时，也不默认把核心聊天拆成多个微前端；可优先考虑 monorepo 内部包边界、iframe/独立扩展路由或只拆分外围管理/Bot 页面。**当前核心聊天和 IM 工作台保持单 SPA。**

### 8.4 前端目录

```text
syncwave-web/
├─ package.json
├─ vite.config.ts
├─ tsconfig.json
├─ src/
│  ├─ main.tsx
│  ├─ app/
│  │  ├─ App.tsx
│  │  ├─ router.tsx
│  │  ├─ providers.tsx
│  │  ├─ query-client.ts
│  │  └─ session/{auth-guard.tsx, session-store.ts}
│  ├─ pages/
│  │  ├─ login/
│  │  └─ chat/
│  ├─ features/
│  │  ├─ auth/
│  │  │  ├─ api/
│  │  │  ├─ hooks/
│  │  │  ├─ components/
│  │  │  └─ model/
│  │  ├─ rooms/
│  │  │  ├─ api/
│  │  │  ├─ queries/
│  │  │  ├─ components/
│  │  │  └─ model/
│  │  ├─ chat/
│  │  │  ├─ api/
│  │  │  ├─ queries/
│  │  │  ├─ realtime/
│  │  │  ├─ components/{RoomList,MessageList,MessageItem,Composer,MessageStatus}.tsx
│  │  │  └─ model/{types.ts,selectors.ts,pending-outbox.ts}
│  │  ├─ contacts/       # 后续
│  │  ├─ files/          # 后续
│  │  ├─ notifications/  # 后续
│  │  └─ social/         # 后续
│  └─ shared/
│     ├─ api/{http-client.ts,error.ts}
│     ├─ realtime/{connection-manager.ts,protocol.ts,sync-client.ts}
│     ├─ ui/             # shadcn/ui 组件与设计 token
│     ├─ lib/
│     ├─ config/
│     └─ types/
└─ tests/
```

- P1 只实现 `auth/rooms/chat` 相关 feature；其余 feature 目录按阶段创建，不建空壳页面。
- 正式消息只在 TanStack Query 缓存一份；Zustand 只管理草稿、当前房间、弹窗、本地待发队列和连接展示状态；WS/媒体/计时器由独立连接管理器与 ref 管理。
- 复用 `client_msg_id` 待发队列：HTTP/WS 发送、持久化 ACK、重试、断线同步都关联同一条消息。
- 小函数分担消息合并、成员合并、待发确认与实际恢复；不要求 normalized 第二 store 或分页只存引用。旧 REST/refetch 不能覆盖新实体/tombstone；账号切换取消旧任务，回调绑定账号 generation。
- 待发先以账号/房间/client_msg_id 写入 IndexedDB 再发送，刷新恢复不换 ID；存储失败明确提示，退出按冻结的清理/隔离规则执行，不跨账号展示/发送。网络超时是结果未知，可展示待确认/待重试而非假定未提交；不默认多层自动重发。
- 客户端扫描缓冲限制条数/字节/持续时间，补拉并发有界，取消/溢出保留旧进度并清理任务。正常 WS 合并后直接展示，目录或历史查询失败直接呈现状态，不套通用同步/重试链。

## 9. P1 实施顺序与验收

| 步骤 | 产物 | 验证 |
|---|---|---|
| 1 | Rust workspace、platform/contracts/clients/testkit、Compose(PG/Redis/NATS) | workspace 最小构建、lint、依赖边界检查 |
| 2 | Identity 最小服务与迁移 | 注册/登录/刷新/撤销/WS 票据真实集成测试 |
| 3 | Collaboration 房间/成员/消息/Outbox 与迁移 | 幂等、房间顺序、并发发送/踢人、Outbox 发布/重放测试 |
| 4 | Realtime Gateway/Router/Redis 租约/JetStream/Core NATS/`/sync` | 多节点多端发送、ACK 丢失、重启、权限撤销、离线补拉测试 |
| 5 | React 单 SPA 登录/聊天/同步/重连/待发队列 | 真实后端 E2E、对比度/焦点/响应式/虚拟列表/中文输入证据 |
| 6 | 观测/故障注入/独立验收 | 核心接口高预算、真实故障恢复、独立 Subagent 结论 |

P1 的验收必须遵守 [验收标准](../engineering/acceptance-standard.md)：普通接口 ≥20 次正式真实调用，核心接口百次级功能复验/千次级性能采样规划，1/5/10 并发档，真实 PostgreSQL/Redis/NATS，故障注入保留全部失败与恢复证据；不以空壳、假接口、全 mock 或构建成功替代。

优先建立规则用例：正常 GET/写入/已读不隐式重试；正常 WS 展示不逐条补拉；ACK 丢失后编辑/撤回/踢人原键重试；旧移除不能清新 epoch；早期撤回无新消息；过滤/空变更页和保留窗口中途失效；健康 WS 丢最后事件；迟到 REST/tombstone、账号切换、缓冲溢出；Outbox 与 DLQ 持久确认前后崩溃。这些场景不替代既有验收预算。

本次规划修订不声称 P0 全部协议/数值已冻结。令牌/权限/在途窗口、校准预算、保留期限、JSON schema/错误码、成员产品规则及验收 fixture/环境在对应实现 change 前明确；P1 闭环通过不等于获得生产切换授权。
