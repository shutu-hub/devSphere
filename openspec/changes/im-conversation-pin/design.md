# Design

## Context

见 [proposal](proposal.md)。本变更位于 G2 联系人与群切片之后；当前 Collaboration 已有 `rooms/room_members`、`membership_epoch/join_seq`、房间摘要与 sync v3 codec（G2），消息/已读/撤回不回退。研究 03 证明置顶/收藏是 per-user 会话偏好，当前部署没有 Notifications，因此本轮只做置顶，不交 DND/通知；Web 设计定义会话行操作和客户端排序。详见 [Lead 裁决](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md)。

## Goals / Non-Goals

**Goals:**

- 在 active `room_members` 行持久化 `pinned` 与 `preferences_version`，提供幂等目标设置 API 与版本守卫。
- 让房间摘要/同步返回置顶字段，客户端按完整目录排序；真实 PG/HTTP/Electron 测试与查询计划证据。
- 不改消息/已读/权限/路由/事件/Outbox，不引入新表、FK、服务或第二同步。

**Non-Goals:**

- DND/通知、置顶消息、服务端按置顶排序的新游标、置顶上限、会话删除/重入保留偏好、通用偏好框架、pin 实时帧/事件、文件/表情/群头像等后续切片。

## Decisions

### D1. 数据与迁移

新增 `services/collaboration/migrations/0005_conversation_pin.sql`（在 G2 的 0003/0004 之后）：

```sql
ALTER TABLE room_members
    ADD COLUMN pinned boolean NOT NULL DEFAULT false,
    ADD COLUMN preferences_version bigint NOT NULL DEFAULT 1;
ALTER TABLE room_members
    ADD CONSTRAINT room_members_preferences_version_positive
    CHECK (preferences_version >= 1);
```

- 不建 `conversation_preferences` 表：偏好在当前 active membership 生命周期内有效，重入/新 epoch 重置；这符合 G2 的成员事实和“不随便建新表”约束，避免额外清理/孤儿责任。若未来产品要求离群后保留或删除会话仍保留，另立独立设计。
- 只作用于 active 行（`left_at IS NULL`）；历史行保留默认值但不参与查询；无 FK/无 UUID/无新索引（成员点更新走既有 active-pair/主键）。
- 不改变 G2 的 `rooms`/`room_members` 权限字段；`preferences_version` 与 `acl_version`/`profile_version` 独立，pin 不递增 acl、不写事件、不改活动时间。

### D2. API 与并发

- `PUT /v1/rooms/{room_id}/pin`，body `{ "pinned": boolean }`；沿用 Bearer 认证/统一错误 envelope，ID 字符串。只接受 active 成员对 active direct/group 房间；不存在/已离开/被移除/解散返回既有权限/未找到错误。
- 语义是目标状态，不引入 `expected_preferences_version` 或通用 CAS（不增加客户端参数/失败模式）；多个设备最后提交的合法目标值胜出，版本始终单调递增。SQL 在单条语句中按 `pinned IS DISTINCT FROM target` 决定是否递增，返回 `{room_id, membership_epoch, pinned, preferences_version}`（字段以 HTTP 契约冻结；可同时提供兼容的 RoomSummary membership）。
- 该 UPDATE 不获取房间行锁；先用同一事务/当前快照确保 active 房间/成员关系。若房间并发解散/成员移除，pin 更新不到 active 行时按真实状态返回错误；不会产生半写、事件或队列项。
- 不加 pin 数量上限、不建计数/排序表；排序由客户端在完整目录上完成，REST/ sync 排序和游标语义不变。P99/EXPLAIN 验证点更新与受影响房间读取，页面列表仍按 G2 基线。

### D3. 同步、版本与客户端

- `/v1/sync` 与 `GET /v1/rooms` 的当前用户 membership 返回 `pinned`/`preferences_version`；不改变 sync/room token 版本（G2 已为 v3），不新增页段。先按 `membership_epoch` 接受新行，再按 `preferences_version` 接受同 epoch 的置顶字段；旧版本的迟到摘要不得覆盖新置顶。
- 写成功响应可按同样版本守卫合并到 Query 的 membership；客户端可按期望立即排序，或等待下一完整 sync。重入/新 epoch 默认重置；消息/已读/待发/连接行为不变。
- 房间目录完整同步前不做服务端排序承诺；客户端完整目录按 `pinned DESC, last_activity_at DESC, id DESC`。`GET /v1/rooms` 服务端仍按原活动规则分页，不能因 pin 改变游标。

### D4. UI/安全与验收

- 会话行操作菜单增加置顶/取消置顶；操作仅由已认证 active 成员发起，失败显示真实错误，pending 不伪装成功；可访问名称/文本表达状态，键盘/Escape/焦点归还。复用现有 shadcn 组件与 TanStack Query/Zustand 边界；不增加 DND、群头像、文件或通知入口。UI 细节沿用 Web 设计 §2/§3/§5，并补一个 pin UI Design Freeze 引用（在 G2 UI 基础上增补，不降低既有合同）。
- 验证：真实 PG 迁移/升级/重复/no-FK；API 正常/幂等/非成员/解散/重入/并发/版本冲突；真实 Redis/NATS/Router 回归（pin 无事件、不改变权限）；真实 Electron 双账号/跨设备/排序/失败/可访问性；运行时 SQL 清单与代表性数据 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，点更新与受影响读取目标 P99 ≤5ms，HTTP 接口满足冻结的 P99 <100ms/核心 ≤50ms、1/5/10 档 ≥1000 有效样本。证据绑定 revision/环境，不能仅用单元测试或 mock。

## Risks / Trade-offs

- **多设备并发覆盖**：目标态无 CAS 时最后提交胜出；版本只保证客户端不显示迟到旧值，不提供基于当前版本的业务冲突。该偏好无安全/资金后果，符合轻量设计；若未来要求“冲突必须提示”，另立 CAS API 并更新规格。
- **重入重置**：离开再入群不会保留旧置顶（active membership 生命周期）；这是已冻结行为，若产品要求保留需另设持久偏好表与清理契约。
- **客户端排序依赖**：服务端 `GET /v1/rooms` 非置顶排序；若客户端只加载部分目录就显示，不得声称全局置顶排序已完成；完整同步前保留真实未排序/加载态，不造假数据。
- **无事件/推送**：置顶通过 sync/响应收敛，其他设备延迟到下一同步；不新增 WS/通知。

## Migration Plan

1. 在 G2 迁移 0003/0004 与真实测试通过后，保留基线快照；应用 `0005_conversation_pin.sql`（fresh/升级/重复迁移），确认无 FK/UUID/新表且 runtime grant 覆盖自动继承列。
2. 实现 API/SQL、更新摘要/同步字段与客户端类型/合并；运行真实 PG/HTTP/Electron/版本/并发测试。
3. 完成 EXPLAIN/P99/真实 Electron 证据和 UI 合同增补，交最终独立验收；不提交/推送/归档或生产部署。

## Open Questions

无阻塞设计问题；通知/DND/置顶消息等后续能力不属于本变更。
