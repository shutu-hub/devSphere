# 阶段四实施提示词：公开接待业务、运营闭环与真实多节点联调

> 版本：phase-4
>
> 适用仓库：`D:\GitHub\devSphere-im`
>
> 前置报告：`docs/im/phase-3-report.md`、`docs/im/phase-3-migration.md`
>
> 前置契约：`docs/im/contracts/http-api.yaml`、`docs/im/contracts/ws-protocol.md`
>
> 本文件是一份可直接交给实施代理或开发工程师的任务提示词。它描述目标、边界、实现约束、验证方式和交付格式；没有明确要求的行为不得自行扩展为生产能力。

## 0. 你的角色和总任务

你是 DevSphere IM 的后端主程，同时负责与桌面前端、网关、认证、OSS、Redis、MySQL 和 Nacos 的联调。请在现有工作树上完成阶段四，重点把“公开接待”业务做成可运行、可审计、可恢复、可与阶段三事件同步模型共存的业务闭环。

开始编码前必须：

1. 阅读阶段一、阶段三报告和本文件引用的契约。
2. 检查工作树、分支、未提交修改和未跟踪文件；保留其他工程师的改动，不执行 `git reset --hard`、`git clean` 或批量删除。
3. 搜索现有 Controller、Service、Mapper、迁移脚本、错误码、鉴权策略和测试，优先复用已有抽象。
4. 先列出将修改或新增的文件，再按本文件的实施顺序推进。
5. 不把“接口能返回 200”当作完成条件；每个写路径必须有事务、幂等、权限、事件和测试证据。

阶段四的完成定义是：公开接待的最小业务闭环已经实现，旧入口兼容策略明确，事件和同步链路完整，真实双进程/多节点联调和 Redis 故障恢复至少有可复现的验证记录，前端可以依据契约完成联调。

## 1. 阶段三基线：必须继承的现状

阶段三已经完成或部分完成以下能力：

- `im_event` 事件表、`ImEventWriter`、Outbox 租约发布、失败退避和 `DEAD` 状态。
- ROOM/USER 两类单调 `event_seq`，签名游标、`upperBound`、`INVALID_CURSOR`、`SYNC_RESET_REQUIRED`。
- Bootstrap、用户事件增量、房间事件增量；超过 500 个会话时返回错误而不是静默截断。
- 多连接租约和 connection fencing；旧连接注销不能删除新连接。
- Redis 跨节点广播和本机 fanout；Redis 不可用时事件留在数据库，恢复后可继续 drain。
- 消息发送、撤回、已读、会话偏好、联系人申请/处理、建群、群成员/资料事件进入新事件链。
- REMOVED/LEFT 成员不能读取历史、事件或附件；撤回投影不能泄露原正文。
- 桌面会话签发、刷新、单设备撤销及会话撤销广播。
- WS v2、`MESSAGE_ACK stage=PERSISTED`、事件去重和按 `messageVersion` 合并。

阶段三明确保留的边界，阶段四必须正面处理或写清楚不处理的原因：

| 边界 | 阶段四要求 |
| --- | --- |
| 旧 `/chat`、`/friend`、`/group` 成功路径不会自动写完整新事件链 | 增加委托适配或明确灰度开关，不能让同一业务产生两套不一致状态 |
| 用户搜索目前主要支持数字 ID | 公开接待入口需要可配置的接待点/客服发现方式；不得绕过现有隐私策略暴露用户数据 |
| 尚未完成真实双进程、多节点 WS 联调 | 必须提供双进程或等价真实网络拓扑验证，不能只用内存 broker 声称完成 |
| 尚未验证生产分片和 Nacos 路由拓扑 | 阶段四需补充配置检查、路由验证和失败说明；不能修改生产拓扑而不留记录 |
| 尚未验证真实 Redis 暂停/恢复 | 至少在可控环境注入 Redis 中断、恢复和重连，记录积压、重放、重复和顺序结果 |

## 2. 阶段四目标和范围

### 2.1 主要目标

实现一个最小但完整的“公开接待”业务：访客可以发现接待点并发起接待会话，系统将会话放入队列，具备接待权限的坐席可以领取/转派/结束会话，访客和坐席通过已有 IM 消息能力交流，所有状态变化可通过 HTTP 查询、WS 事件和增量同步恢复，管理员可以查看审计信息和基础运营指标。

公开接待必须复用现有房间、消息、成员、事件、附件和认证模型。接待会话不是另一套聊天系统：实际消息仍写入既有 room/message 表和事件链，接待业务只负责接入、分配、状态和策略。

### 2.2 MVP 范围

必须完成：

1. 接待点配置和公开发现：名称、头像/展示信息、营业状态、排队上限、并发上限、欢迎语、允许的消息类型、是否允许附件。
2. 访客创建接待会话：身份必须经过现有认证策略；如果产品允许匿名访客，必须显式设计临时身份、过期、限流和转正规则，不能默认放开匿名写入。
3. 排队和领取：按创建时间和优先级排队；坐席只能领取自己有权限且仍可领取的会话；同一会话只能有一个有效主坐席。
4. 转派、释放、暂停、恢复、结束和重新打开：每个动作需要权限、状态前置条件、幂等键和审计事件。
5. 坐席状态：`OFFLINE`、`AVAILABLE`、`BUSY`、`PAUSED`，并限制可领取数量。
6. 与 IM room 的绑定：创建接待会话时原子地产生或绑定 room，成员变化通过既有 `MEMBERSHIP_CHANGED`/接待专用事件通知。
7. 队列超限、营业时间、坐席离线、会话超时、重复提交和并发领取的确定性错误。
8. 基础运营查询：当前排队数、活跃数、平均等待时长、已结束数、坐席当前负载；查询不得隐式修改已读或业务状态。
9. 审计：谁在什么时间以什么原因执行了什么状态变更，至少保留 actor、session、from/to、requestId、clientMutationId、createdAt。

### 2.3 明确不在本阶段的范围

除非仓库已有实现且不增加回归风险，否则不要在阶段四顺带实现：完整工单系统、计费、复杂 SLA 规则、呼叫中心、语音/视频、跨租户数据汇总、机器学习分流、全文搜索集群、历史消息大规模重写、无审计的后台批量改状态。

## 3. 角色、租户和权限

所有接口先解析当前用户和会话，再做业务授权。不能仅凭前端传入的 `role`、`agentId`、`roomId` 或 `tenantId` 信任权限。

建议角色模型如下；若现有权限系统已有等价角色，使用已有角色并在报告中映射：

| 角色 | 能力 |
| --- | --- |
| `VISITOR` | 发现公开接待点、创建自己的接待会话、查看自己的会话和消息、主动结束/重新打开（受策略约束） |
| `AGENT` | 查看授权接待点队列、领取/释放/暂停/恢复/转派自己有权限的会话、发送消息、结束会话 |
| `SUPERVISOR` | 管理授权接待点坐席、强制领取/转派/结束、查看运营指标和审计 |
| `ADMIN` | 配置接待点、营业状态、策略、坐席权限、保留期和限流参数 |
| `SYSTEM` | 超时、撤销、恢复、补偿等后台动作；必须写系统审计且可追溯触发原因 |

必须区分“接待点权限”和“具体会话成员权限”。坐席失去接待点权限后，不得继续读取新历史或附件；若仍是 room 成员，按现有 REMOVED/LEFT 语义处理。访客不能通过猜测 `sessionId`、`roomId` 或附件 ID 读取其他访客数据。

## 4. 状态机和并发规则

### 4.1 接待会话状态

默认状态机：

```text
NEW -> WAITING -> ASSIGNED -> ACTIVE -> CLOSED
                  |             |
                  +-> EXPIRED   +-> PAUSED -> ACTIVE

ASSIGNED -> WAITING       （坐席释放且仍满足排队条件）
ACTIVE   -> WAITING       （转派/重新入队，必须记录原因）
CLOSED   -> REOPENED -> WAITING  （仅在策略允许且仍在保留期内）
```

实现时可将 `REOPENED` 视为动作结果并回到 `WAITING`，也可以作为持久状态；但契约中必须固定一种方式。所有状态转换必须：

- 使用数据库条件更新或锁定读取，防止两个坐席同时领取。
- 校验 `expectedVersion` 或等价的乐观锁版本。
- 以 `clientMutationId` 实现重试幂等；同键不同 payload 返回 `IDEMPOTENCY_CONFLICT`。
- 在同一事务中写状态、审计、必要的 room/member 变化和 `im_event`。
- 事务提交后才由 Outbox 发布；不能在数据库提交前发送“成功”事件。

### 4.2 坐席状态和负载

- `OFFLINE` 不能领取新会话；`PAUSED` 不能领取新会话但可以处理已分配会话。
- `AVAILABLE` 和 `BUSY` 的转换必须幂等，并广播到有权限的管理端/坐席端。
- 并发上限在数据库事务内判断和占用；不能只在应用内计数。
- 坐席心跳失效不能直接删除历史分配；由超时策略把会话转入可审计的释放/重试流程。

### 4.3 队列顺序和公平性

默认排序为 `priority DESC, createdAt ASC, sessionId ASC`。同一条件下必须稳定。优先级只有授权角色可修改，修改必须审计。分页使用签名游标和固定 `upperBound`，不能使用 offset 导致跳过或重复。

## 5. HTTP 契约要求

先更新 `docs/im/contracts/http-api.yaml`，为新增路径标记 `x-implementation-status`，再实现 Controller。所有 ID、游标和版本字段遵守现有字符串规则；时间使用 ISO-8601 UTC。

建议路径如下，可根据现有命名风格微调，但必须在报告中给出最终契约：

### 5.1 公开发现和访客操作

- `GET /im/v1/reception-points`：列出当前用户可见且允许公开进入的接待点；支持稳定游标、营业状态过滤和限流。
- `GET /im/v1/reception-points/{receptionPointId}`：查看公开配置和当前是否可接待；不得返回坐席隐私字段。
- `POST /im/v1/reception-sessions`：创建接待会话。请求至少包含 `receptionPointId`、`clientMutationId`、可选 `subject`/`metadata`；返回 `sessionId`、`roomId`、状态、排队位置和预计等待信息。
- `GET /im/v1/reception-sessions`：访客自己的会话列表；坐席/主管按权限查询队列或活跃会话。
- `GET /im/v1/reception-sessions/{sessionId}`：详情、当前状态、主坐席摘要、room 摘要和版本水位。
- `POST /im/v1/reception-sessions/{sessionId}/close`：访客或坐席结束，要求 `clientMutationId` 和可选原因。
- `POST /im/v1/reception-sessions/{sessionId}/reopen`：策略允许时重新入队，要求幂等键和原因。

### 5.2 坐席和主管操作

- `POST /im/v1/reception-sessions/{sessionId}/claim`：领取；可带 `expectedVersion`、`clientMutationId`。
- `POST /im/v1/reception-sessions/{sessionId}/release`：释放回队列或转入人工处理状态。
- `POST /im/v1/reception-sessions/{sessionId}/assign`：主管/系统转派给指定坐席，必须验证目标坐席权限和容量。
- `POST /im/v1/reception-sessions/{sessionId}/pause`、`/resume`：暂停和恢复，必须记录原因。
- `PATCH /im/v1/reception-agents/me/status`：修改当前坐席状态，使用 `clientMutationId`。
- `GET /im/v1/reception-agents`：主管查看坐席状态、权限、容量和负载；普通坐席只看允许范围。

### 5.3 管理和运营

- `POST /im/v1/reception-points`、`PATCH /im/v1/reception-points/{id}`：创建和更新接待点配置。
- `POST /im/v1/reception-points/{id}/agents`、`DELETE .../{agentUserId}`：管理坐席授权，操作必须审计。
- `GET /im/v1/reception-points/{id}/metrics`：按固定时间范围查询基础指标，禁止无界查询。
- `GET /im/v1/reception-sessions/{id}/audit`：按权限读取审计记录，使用签名游标。

错误必须复用统一错误结构，并至少覆盖：`RECEPTION_POINT_NOT_FOUND`、`RECEPTION_CLOSED`、`QUEUE_FULL`、`SESSION_STATE_CONFLICT`、`SESSION_VERSION_CONFLICT`、`AGENT_NOT_ALLOWED`、`AGENT_CAPACITY_EXCEEDED`、`ROOM_ACCESS_DENIED`、`IDEMPOTENCY_CONFLICT`、`INVALID_CURSOR`、`SYNC_RESET_REQUIRED`、`RATE_LIMITED`。

创建、领取、转派、释放、暂停、恢复、结束、重新打开和坐席状态变更都必须返回确定的状态版本；重试同一个幂等键返回与首次一致的业务结果，不重复创建 room、成员关系、审计或事件。

## 6. WS 事件和同步要求

继续使用 `version=2` 帧，不新造第三套 WebSocket 格式。事件帧必须填 `eventId`、`scope`、`scopeId`、`eventSeq`；所有事件都可通过 HTTP 增量接口补偿。

至少定义并记录下列事件：

- `RECEPTION_SESSION_CREATED`
- `RECEPTION_SESSION_QUEUED`
- `RECEPTION_SESSION_ASSIGNED`
- `RECEPTION_SESSION_RELEASED`
- `RECEPTION_SESSION_TRANSFERRED`
- `RECEPTION_SESSION_PAUSED`
- `RECEPTION_SESSION_RESUMED`
- `RECEPTION_SESSION_CLOSED`
- `RECEPTION_SESSION_REOPENED`
- `RECEPTION_AGENT_STATUS_CHANGED`
- `RECEPTION_QUEUE_UPDATED`
- `RECEPTION_POINT_UPDATED`
- `RECEPTION_AUDIT_RECORDED`（仅发送给有审计权限的订阅者，必要时只走 HTTP）

事件 body 至少包含 `sessionId`、`roomId`（如已绑定）、`status`、`stateVersion`、`actorUserId`（对访客隐藏不必要的隐私字段）、`occurredAt`。事件不得携带内部数据库主键、OSS object key、密码、Token、完整访客敏感资料或未授权的坐席信息。

客户端处理要求：

1. 以 `eventId` 去重，以 `(scope, scopeId, eventSeq)` 检测顺序缺口。
2. 以 `stateVersion` 合并接待会话状态，旧事件不能覆盖新状态。
3. 收到 `PERSISTED` 只表示写入数据库成功；不要显示为“坐席已看到”或“访客已读”。
4. WS 断线后先走 Bootstrap 或对应 ROOM/USER 增量；不能只靠本地重放 WS。
5. `PING/PONG` 不能单独证明 Token 或会话有效；续租和身份校验仍按现有认证流程。
6. REMOVED/LEFT 后立即停止接收该 room 的历史、实时事件和附件；恢复成员关系后按权限重新同步。

## 7. 数据库和迁移要求

先检查现有 schema、命名和分片规则，再新增迁移，默认从 `V009` 递增。不得手工改线上表结构，不得把高频接待表放进错误的分片键。

建议最小模型如下；最终字段可按现有表规范调整，但必须满足语义：

### 7.1 `im_reception_point`

- `id`、`tenant_id`（若当前系统已有租户边界）、`name`、`avatar`、`description`。
- `status`（`OPEN`/`CLOSED`/`PAUSED`）、`timezone`、营业时间策略、排队上限、坐席并发上限。
- `welcome_message`、允许消息 kind/附件策略、配置版本、`created_at`、`updated_at`。
- 对公开发现建立状态和更新时间索引；名称和展示字段按隐私/搜索需求决定是否可检索。

### 7.2 `im_reception_agent`

- `reception_point_id`、`user_id`、角色、状态、容量、当前有效分配数、授权状态、版本和时间字段。
- 唯一约束 `(reception_point_id, user_id)`；撤销授权不得删除审计历史。
- 领取、释放和状态变更必须使用版本/条件更新，不能依赖缓存计数。

### 7.3 `im_reception_session`

- `session_id`、`reception_point_id`、`visitor_user_id`、`room_id`、`status`、`priority`。
- `assigned_agent_id`、`state_version`、`queue_entered_at`、`assigned_at`、`last_activity_at`、`closed_at`、`expire_at`。
- `client_mutation_id` 或独立幂等记录；同一访客在策略允许范围内的活跃会话唯一约束。
- 按接待点/状态/优先级/创建时间建立队列索引；按访客和 room 建立权限查询索引。

### 7.4 `im_reception_audit`

- `id`、`session_id`、`reception_point_id`、`actor_user_id`、动作、from/to 状态、原因、requestId、clientMutationId、createdAt。
- 审计只追加，不允许业务更新覆盖；保留期和脱敏规则必须文档化。

### 7.5 迁移和回退

- 迁移必须可重复执行、可在隔离库验证，并提供前置检查、执行顺序、索引、回填、观察指标和回退步骤。
- 先建表/索引，再发布代码；新代码必须兼容迁移尚未完成的短窗口，或在配置开关关闭时安全降级。
- 回退不能删除已经产生的事件、审计或 room/message 数据；只能关闭新入口/调度并保留数据供诊断。
- 对大表索引说明锁表风险、批量大小和超时策略；不在请求线程执行无界回填。

## 8. 事务、Outbox、Redis 和故障恢复

每个写命令按以下顺序实现：鉴权与状态校验 -> 幂等记录/读取 -> 数据库条件更新 -> room/member 变化 -> 审计 -> ROOM/USER 事件 -> 提交 -> Outbox 发布。不要在事务外先广播“成功”。

必须验证：

- 数据库提交成功但 Redis 不可用：HTTP 返回持久化结果，事件进入 PENDING/FAILED，恢复后只发布一次逻辑事件。
- 数据库事务回滚：不残留接待状态、审计、room/member 变化或 im_event。
- 两个节点同时领取：只有一个成功，另一个得到确定的 `SESSION_VERSION_CONFLICT` 或等价错误。
- 发布器崩溃、租约过期、重复拉取：不会重复产生状态变化；消费者按 eventId 幂等。
- Redis Pub/Sub 丢失：客户端能用 USER/ROOM 增量补齐；不能把 Pub/Sub 当作唯一事实来源。
- 节点重启和连接 fencing：旧连接不会继续接收或写入新会话事件。
- 坐席撤销、会话撤回、Token 失效：实时连接和 HTTP 权限均在合理窗口内收敛。

新增定时任务必须有：开关、批量上限、租约/锁、失败退避、指标、手工恢复命令和停止方式。不要使用无限重试、静默吞错或自动删除 DEAD 事件。

## 9. 旧接口兼容策略

必须在阶段四报告中明确每条旧路径的处理方式：

1. 优先让旧 `/chat`、`/friend`、`/group` 委托到同一个新命令服务，避免双写业务表。
2. 如果暂时不能委托，增加适配层或受控开关，并保证旧路径成功后补写同等事件、审计和幂等记录。
3. 禁止旧路径绕过接待会话权限直接创建公开 room、加入坐席或读取接待历史。
4. 不改变旧客户端仍依赖的响应字段，新增字段应向后兼容；对无法保证一致性的路径返回明确错误并记录迁移状态。
5. 旧 WS 与 WS v2 并存时，必须说明事件去重、ACK 语义和双发/漏发如何避免；不能让一个写请求在两个服务中各执行一次。

## 10. 前后端联调要求

前端联调前先提交契约变更和示例 JSON，至少覆盖：

- 接待点列表、关闭/排队已满响应。
- 创建会话成功、重复创建回放、幂等冲突。
- 排队、领取、转派、释放、暂停、恢复、结束、重新打开的成功和状态冲突。
- 坐席状态变化和容量已满。
- WS 事件、断线后增量恢复、重复事件、事件序号缺口。
- room 消息与接待状态事件同时到达时的客户端合并顺序。
- REMOVED/LEFT、Token 撤销、附件越权和审计权限错误。

前端不得把数字 ID 解析为 JavaScript `Number`；所有 ID、版本和序号按字符串处理。前端不得通过轮询替代事件和增量同步，也不得根据 HTTP 200 推断消息已读或坐席已接待。

联调至少覆盖一名访客、两名坐席、一个主管、两个 chat-server 进程、一个 Redis、一个 MySQL/目标分片配置和网关路由。记录请求、响应、事件、节点、时间和游标，敏感 Token 只保留脱敏值。

## 11. 测试和验证要求

### 11.1 单元测试

至少覆盖：状态机合法/非法转换、权限矩阵、队列排序、幂等回放与冲突、版本冲突、错误码映射、事件 body 脱敏、游标边界、超时计算。

### 11.2 集成和数据库测试

至少覆盖：迁移全量执行和重复执行、唯一约束、事务回滚、并发领取、同一访客活跃会话策略、REMOVED/LEFT 读取拒绝、附件权限、Outbox 领取/重试/DEAD、历史事件增量。

### 11.3 双节点和故障测试

必须有可执行脚本或测试说明，验证：

1. 节点 A 创建会话，节点 B 的有权限客户端收到事件。
2. 节点 A 与 B 同时领取同一会话，只有一个成功。
3. Redis 暂停期间写入仍能持久化，恢复后事件补发且客户端去重。
4. 节点重启后连接租约、Bootstrap 和增量恢复正确。
5. 发布器重复运行、租约过期和毒消息处理符合报告。

### 11.4 推荐命令

使用仓库可用的 Maven 版本；本机没有 `mvnw` 时使用已安装 Maven 的绝对路径。命令中的模块按实际 POM 调整，但报告必须粘贴完整命令和结果：

```powershell
# 编译
& 'C:\Users\legion\.m2\wrapper\dists\apache-maven-3.9.11-bin\6mqf5t809d9geo83kj4ttckcbc\apache-maven-3.9.11\bin\mvn.cmd' `
  -pl devSphere-chat/devSphere-chat-server -am -DskipTests compile

# 单元测试和集成测试
& 'C:\Users\legion\.m2\wrapper\dists\apache-maven-3.9.11-bin\6mqf5t809d9geo83kj4ttckcbc\apache-maven-3.9.11\bin\mvn.cmd' `
  -pl devSphere-chat/devSphere-chat-server -am test
& 'C:\Users\legion\.m2\wrapper\dists\apache-maven-3.9.11-bin\6mqf5t809d9geo83kj4ttckcbc\apache-maven-3.9.11\bin\mvn.cmd' `
  -pl devSphere-chat/devSphere-chat-server -am verify
```

如果环境不能运行 Docker、Redis、Nacos 或真实双进程，必须标记为“未验证”，说明原因、替代验证和剩余风险，不得把模拟测试写成生产联调通过。

## 12. 安全和数据保护禁止事项

- 不记录密码、access token、refresh token、完整附件 object key 或未脱敏的隐私字段。
- 不用客户端传入的角色、用户 ID、room ID、租户 ID 代替服务端鉴权。
- 不允许越权查看其他访客的会话、消息、附件、审计或坐席信息。
- 不把公开接待点误解为所有用户可读的公开房间；room 权限仍由服务端维护。
- 不让撤回消息、审计事件或错误响应泄露原正文、内部 SQL、堆栈或密钥。
- 不使用无界列表、无签名 cursor、offset 深分页或不受控全文查询。
- 不在 Redis Pub/Sub、日志或事件 body 中发送不必要的个人资料。
- 不为了兼容旧 API 而关闭幂等、鉴权、fencing、事件去重或 REMOVED/LEFT 检查。
- 不修改生产 Nacos、数据库、Redis 或 OSS 配置而不先提供可回退的配置变更和验证记录。

## 13. 推荐实施顺序

按以下顺序推进，每一步完成后先编译和测试再进入下一步：

1. **契约和领域模型**：补充 OpenAPI、WS 事件、错误码、状态机、示例 JSON 和权限矩阵。
2. **数据库和迁移**：实现接待点、坐席、会话、审计及幂等/索引；在隔离库执行并验证重复运行。
3. **领域服务和写路径**：实现创建、领取、转派、释放、暂停、恢复、结束、重新打开和坐席状态，统一事务与幂等。
4. **查询和运营**：实现列表、详情、队列、坐席、指标和审计查询，加入稳定游标与权限过滤。
5. **事件和 Outbox**：补齐 ROOM/USER 事件、跨节点 fanout、事件投影和增量恢复。
6. **旧路径适配**：逐条接入 `/chat`、`/friend`、`/group` 或明确灰度隔离，验证不双写。
7. **双节点和前端联调**：启动真实进程/网关/Redis，执行断线、重连、租约、故障和事件去重场景。
8. **验收和文档**：补充迁移说明、运行手册、测试报告、风险和未验证项；最后检查工作树 diff。

## 14. 交付物清单

阶段四完成时必须交付：

- `docs/im/contracts/http-api.yaml` 的最终接口契约。
- `docs/im/contracts/ws-protocol.md` 的事件和恢复说明，以及新增示例 JSON。
- `deploy/sql/im/V009__*.sql` 及后续迁移脚本、回退/观察说明。
- 后端 Controller、Service、Mapper、策略、事件、Outbox/任务代码及必要配置。
- 单元、集成、迁移、并发、双节点/故障测试或可执行验证脚本。
- `docs/im/phase-4-migration.md`：前置检查、执行顺序、回填、回退和生产观察。
- `docs/im/phase-4-report.md`：范围、文件、接口、状态机、事件、测试命令和结果、联调拓扑、风险、未验证项。
- 前端联调说明：认证、接口顺序、事件订阅、错误恢复、游标、示例请求响应和已知限制。

## 15. 阶段四报告格式

最终报告至少包含以下章节，不得只写“已完成”：

1. 实施摘要和准确日期。
2. 需求到代码/测试的映射表。
3. 数据模型、迁移编号、索引和回退方式。
4. HTTP、WS、幂等、游标和权限语义。
5. 公开接待状态机和并发策略。
6. 旧 API 兼容/灰度策略。
7. Outbox、Redis、双节点、连接 fencing 和故障恢复证据。
8. 测试命令、通过/失败/跳过数量和失败原因。
9. 前端联调步骤和实际结果。
10. 未验证环境、阻断项、剩余风险和阶段五建议。

每个“完成”结论必须引用代码位置、测试名称或命令输出。任何因环境限制无法验证的项目必须明确写“未验证”，并说明下一步如何补证。

## 16. 最终验收标准

只有同时满足以下条件，才可以在报告中宣称阶段四核心完成：

- 访客能够从公开接待点创建会话并进入合法队列；坐席能够领取、处理、转派、暂停、恢复和结束。
- 所有写操作具备服务端鉴权、状态校验、幂等和审计；并发领取只有一个成功。
- 接待状态与 room/message 状态一致，事件进入 `im_event`/Outbox，客户端可通过 WS 或增量同步恢复。
- Redis 中断、节点重启、发布器重试、连接 fencing 和 REMOVED/LEFT 权限场景有测试证据。
- 旧路径不会造成双写、漏事件或越权；若仍未迁移，灰度开关和限制已明确。
- OpenAPI、WS、迁移说明、阶段四报告和前端联调资料已更新，编译及适用测试结果真实可复现。

不要把未验证的生产拓扑、Redis 真暂停、真实双进程联调或未实现的业务能力写成已完成。完成编码后先检查 `git diff` 和 `git status`，确保只报告实际修改，保留工作区中原有未提交内容。
