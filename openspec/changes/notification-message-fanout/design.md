## Context

2026-12-19 经用户授权冻结。旧路径从实时 Push 分片持久发布每个离线用户意图，即使全群在线，桌面连接也不会覆盖 Android、iOS、Web 三种通知平台。复现证据见 [容量报告](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md)。

## Goals / Non-Goals

消息级发布成本有界，在线扇出与通知积压、通知落库、供应商错误隔离。通知来源、游标和派生任务可恢复，通知授权沿用当前事实。线上切换、清理既有数据、外部通知发送和兼容旧事件均不在此授权内。

## Decisions

1. MsgPersist 对启用 offline push 的历史持久消息，在同一 PostgreSQL 事务内写消息、房间事件和一个 `notification.message_fanout` Outbox。聚合是消息 ID，版本 1。现有 Outbox envelope 内 data 仅包含房间 ID、消息序号、发送者 ID、ACL 版本和允许的 `offline_push` 四字段。发布到 `events.notification.fanout.<shard>`，用现有房间哈希和 Outbox ID 的稳定 PubAck 去重。已有文件/控制 Outbox 与通知 Outbox 分开领取和等待 PubAck。
2. JetStream 使用 `SYNCWAVE_NOTIFICATION_FANOUT` 独立文件 WorkQueue，128 MiB、7 天、每条 64 KiB、DiscardNew。Notifications 按房间分片消费，显式 ACK，只有扇出源或脱敏毒消息死信已持久才确认；领取、落库失败保持重投。Realtime Push 移除发布权限与依赖。
3. Notifications 数据库独占消息 ID 唯一的扇出源，保留待展开状态、游标、重试信息和受限通知字段。每页远程权限查询在事务外，持有源行锁并比较上一游标后，在一个短事务里根据自身启用供应商和有效 token 派生用户意图和设备任务，并前移游标。既有消息/用户及意图/设备唯一约束维持幂等。无有效目标时只记录消息级结果，完成时清除通知元数据。失败保留本地原因供已授权的重放重新领取，已有派生任务不重复。
4. Collaboration 的 `POST /internal/v1/notifications/fanout-candidates` 仅接受现有 Notifications caller，输入消息 ID、房间 ID、序号、发送者 ID、ACL 版本和上次用户 ID。以最多 100 个用户的一页按用户 ID 升序返回；返回只含用户 ID。使用一个 SQL 快照确认同一消息已落库、房间活跃、消息未撤回、当前 ACL 不早于事件，过滤发送者、已离开、不可见、隐藏、清除、禁收及双方拉黑。错误失败关闭；每页和下游派发再次校验。
5. 现有 provider-time 的 token、会话有效性、当前全局/房间接收设置、撤回、关系与在线前台检查继续生效。使用连续有界页和有界重试；超过现有通知 precheck 窗口时记录失败。发布和消费分别记录队列、重试、去重与状态，日志不带 token、标题、描述、消息正文。

## Risks / Trade-offs

- 任何通知事故都会消耗有限 Outbox 和 JetStream 空间。用源积压、失败计数、年龄、工作循环和在线投递分位数验证隔离与恢复。
- 分页期间权限可以变化。每页查当前权限，派发前重验；不会因某次旧快照授予权限。
- 新拓扑使用不同 stream 名，在隔离实例保留历史结果；新运行时代码只使用冻结契约。
### 通知 Outbox 批量发布

原生 B10 突发的一秒采样记录到 205 条待发布来源。通知发布循环每批最多领取 16 条，并在各自超时内并行等待每条 PubAck。已确认来源批量更新，条件逐行核对 ID、领取者及领取代数。失败与坏事件按原状态逐条记录，重投复用原事件 ID。通知循环的领取和回写事务量由实测比较，在线主链、当前权限和各条消息的持久事实继续按冻结验收核对。
