# 阶段三迁移说明

## 执行顺序

1. 备份聊天库（至少 `im_event`、`im_user_state`、`im_command`）。
2. 确认 V004 已应用（`im_event` 存在）。
3. 执行 `deploy/sql/im/V008__event_outbox_ops.sql`（增量索引，不停写）。
4. 发布含发件箱发布器的 chat-server；开关 `im.event-publisher-enabled` 默认可视为开启（`@EnableScheduling`）。
5. 验证：`SELECT publish_status, COUNT(*) FROM im_event GROUP BY publish_status;`

## 前置检查

```sql
SHOW TABLES LIKE 'im_event';
SHOW INDEX FROM im_event;
SELECT COUNT(*) FROM im_event WHERE publish_status IN ('PENDING','FAILED','PUBLISHING');
```

重复数据：`uk_scope_seq (scope_type, scope_id, event_seq)` 已存在，上线前确认无重复。

ShardingSphere：`im_event` / `im_user_state` / `im_command` 走 `ds0.*` 单表规则，与消息热表同物理库本地事务。

## 保留与清理

- 未发布、重试中、带租约的事件不得按 Stream 长度删除。
- `PUBLISHED` 默认保留 14 天，由 `ImOutboxPublisher` 清理。
- `DEAD`（超过 12 次）保留人工诊断，不静默 XACK。

## 回退

1. 关闭发布调度或停止新版本实例。
2. 不要 DROP `im_event` 数据。
3. 可 `DROP INDEX idx_event_created ON im_event;`
4. 旧客户端仍走历史/会话 HTTP；实时投递回退到本机直推加速路径。

## 回填

阶段三不对历史消息表做回填。历史 `room_seq` 仍按阶段一/二回填任务。
