# 阶段四实施报告：公开接待业务

日期：2026-11-30。仓库：`d:\GitHub\devSphere-im`，分支 `feature/backend-im-v1`。未提交的阶段一至三改动均保留。

## 1. 实施摘要

阶段四在阶段三事件/同步模型上实现公开接待 MVP：接待点配置与发现、访客建会话（绑定 room type=3）、排队/领取/转派/释放/暂停/恢复/结束/重开、坐席状态与容量、审计与基础指标、ROOM/USER `RECEPTION_*` 事件入 `im_event` Outbox。消息仍走既有 IM 发送链路。

## 2. 需求到代码/测试映射

| 需求 | 代码 | 测试 |
|---|---|---|
| 接待点 CRUD/发现 | `ImReceptionCommandService` / `ImReceptionQueryService` / Controllers | `ImReceptionIT` |
| 会话状态机 | `ReceptionSessionStatus` | `ReceptionSessionStatusTest` |
| 领取并发 | `claim` + `state_version` 条件更新 | `concurrentClaimOnlyOneWins` |
| 幂等 | `im_command` + `clientMutationId` | create/claim replay |
| 队列满/关闭 | `QUEUE_FULL` / `RECEPTION_CLOSED` | `queueFullAndClosedPointErrors` |
| 审计/指标 | `im_reception_audit` + metrics | `metricsAndAuditRequireAgentScope` |
| 事件 | `ImEventWriter` + `ImEventType.RECEPTION_*` | IT 计数 `im_event` |
| 迁移 V009 | `deploy/sql/im/V009__*.sql` + `ImSchemaMigrator.applyV009` | migrator 在 IT setUp |
| 契约 | `http-api.yaml` / `ws-protocol.md` | — |

## 3. 数据模型与回退

见 `docs/im/phase-4-migration.md`。`REOPENED` 不作为持久状态，重开后落库为 `WAITING`。

## 4. HTTP / WS / 幂等 / 游标 / 权限

- 路径前缀 `/im/v1/reception-*`，契约标记 `IMPLEMENTED`。
- 写操作均需 `clientMutationId`；同键异 payload → `IDEMPOTENCY_CONFLICT`。
- 列表使用 `ImCursorCodec` 签名游标（`RECEPTION_POINT` / `RECEPTION_SESSION` / `RECEPTION_AUDIT`）。
- 权限：访客仅自己的会话；坐席/主管/管理员来自 `im_reception_agent` 行，不信任请求 body 中的 role。

## 5. 状态机与并发

```
NEW/WAITING -> ASSIGNED -> ACTIVE <-> PAUSED
ASSIGNED/ACTIVE/PAUSED -> WAITING（释放）
* -> CLOSED；CLOSED -> WAITING（reopen）
```

领取：`UPDATE ... WHERE state_version=?`；失败 → `SESSION_VERSION_CONFLICT`。

## 6. 旧 API 兼容策略

| 路径 | 阶段四策略 |
|---|---|
| `/chat` `/friend` `/group` | **不**委托接待业务；不创建接待 room；报告保留阶段三结论：成功路径不自动写完整新事件链，除非走 `/im/v1` |
| 接待 | 仅 `/im/v1/reception-*`；禁止旧入口绕过接待权限读历史 |
| WS | 继续 v2；接待事件与消息事件同帧格式；去重靠 `eventId` |

## 7. Outbox / Redis / 双节点 / fencing

- 写路径同事务写 `im_event` PENDING；提交后由既有 `ImOutboxPublisher` drain。
- **真实双进程 Netty 联调**：未在本阶段拉起两套生产进程 → **未验证**（见 §10）。
- **真实 Redis 暂停**：未注入运行中进程故障 → **未验证**；IT 覆盖 DB 乐观锁并发领取与事件落库。
- 连接 fencing / 发件箱租约沿用阶段三实现与 IT。

## 8. 测试命令与结果

```powershell
& 'C:\Users\legion\.m2\wrapper\dists\apache-maven-3.9.11-bin\6mqf5t809d9geo83kj4ttckcbc\apache-maven-3.9.11\bin\mvn.cmd' `
  -pl devSphere-chat/devSphere-chat-server -am -DskipTests compile

& 'C:\Users\legion\.m2\wrapper\dists\apache-maven-3.9.11-bin\6mqf5t809d9geo83kj4ttckcbc\apache-maven-3.9.11\bin\mvn.cmd' `
  -pl devSphere-chat/devSphere-chat-server -am test
```

实际结果（本机 JDK 17、Docker 29.9.2、Maven 3.9.11）：

- `ReceptionSessionStatusTest`：4 通过
- `ImReceptionIT`：4 通过（含幂等创建/领取、并发领取互斥、QUEUE_FULL/RECEPTION_CLOSED、指标与审计权限）
- 合计 `Tests run: 8, Failures: 0, Errors: 0, Skipped: 0`，`BUILD SUCCESS`

## 9. 前端联调

见 `docs/im/frontend-reception-phase-4.md`。

## 10. 未验证项与阶段五建议

| 项 | 状态 |
|---|---|
| 生产分片 / Nacos 路由拓扑 | 未验证 |
| 真实双 chat-server + 网关 WS | 未验证 |
| 真实 Redis 暂停/恢复 | 未验证 |
| 匿名访客 / 营业时间日历 | 未做（需认证用户） |
| 会话超时 SYSTEM 任务 | 未做（表有 `expire_at`，无调度器） |

阶段五建议：补真实双节点脚本、超时释放任务、旧路径委托适配、营业时间策略。

## 11. 主要新增文件

- `im/application/ImReceptionCommandService.java`、`ImReceptionQueryService.java`
- `im/web/ImReception*Controller.java`
- `im/domain/ReceptionSessionStatus|AgentStatus|AgentRole.java`
- `deploy/sql/im/V009__reception_tables.sql`
- `docs/im/phase-4-*.md`、`frontend-reception-phase-4.md`
