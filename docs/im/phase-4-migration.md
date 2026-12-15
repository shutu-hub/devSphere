# 阶段四迁移说明（公开接待）

日期：2026-11-30。仓库：`d:\GitHub\devSphere-im`。

## 1. 前置检查

- 已应用阶段一至三聊天库迁移：`V001`–`V008`（至少 `im_event`、`im_command`、membership 列）。
- 目标库为聊天分片对应库；接待表与 `im_event` 同库，按 room/user 既有分片约定部署，不引入新的跨库事务。
- 应用配置建议：
  - `im.reception.enabled`（文档约定；可用网关/配置灰度关闭路由）
  - `im.reception.admin-user-ids`（逗号分隔用户 ID；有配置时仅名单内用户或已有 ADMIN 可建接待点；未配置时仅允许冷启动创建首个接待点）

## 2. 执行顺序

1. 在隔离库执行 `deploy/sql/im/V009__reception_tables.sql`（或由 `ImSchemaMigrator.applyV009` 幂等创建）。
2. 确认表：`im_reception_point`、`im_reception_agent`、`im_reception_session`、`im_reception_session_active`、`im_reception_audit`。
3. 发布含接待 Controller/Service 的 chat-server。
4. 观察队列长度、坐席 `active_assignments`、`im_event` PENDING 积压。

`CREATE TABLE IF NOT EXISTS` 可重复执行；无回填任务。

## 3. 索引与锁表风险

| 对象 | 说明 |
|---|---|
| `idx_queue` | 队列排序：`priority DESC, created_at ASC, session_id ASC` |
| `uk_point_user` | 坐席授权唯一 |
| `im_reception_session_active` PK | 同接待点同访客仅一个活跃会话 |
| `uk_room` | 会话与 room 1:1 |

新建空表无大表锁风险。若后续对存量大表加索引，需说明 `ALGORITHM/LOCK` 与批次策略；本阶段不在请求线程做无界回填。

## 4. 回退

1. 关闭接待 HTTP 路由或将接待点 `status=CLOSED`。
2. **禁止** DROP 已产生的接待表数据、关联 room/message、`im_event`、审计行。
3. 坐席授权撤销使用 `authorization_status=REVOKED`，保留审计。

## 5. 生产观察

- `WAITING` 滞留时长、领取冲突率（`SESSION_VERSION_CONFLICT`）。
- Outbox：`publish_status` PENDING/FAILED/DEAD。
- Redis 不可用时 HTTP 仍应返回持久化结果；恢复后 drain 不得重复产生业务状态。
