# Proposal

## Why

Identity 真实认证已经完成，但 Collaboration 仍只有健康/指标、P1 核心表与显式迁移入口，客户端和服务内部都无法创建真实私聊/群聊、发送消息、读取可见历史、推进已读或管理成员。S4 的 Outbox/Realtime、S5 的同步恢复和 S6 的聊天页面都需要先从真实 Collaboration 业务操作取得权威房间、成员、消息、控制事件和源 Outbox；不能先用 mock 房间、假消息或内存 sequence 填充。现在需要冻结并实现 S3 的房间/成员/消息/已读事务切片。

## What Changes

- 在 Collaboration 服务实现真实外部 HTTP：创建私聊/群聊、房间列表与详情、成员分页/添加/移除/退出/禁言、消息发送、可见历史分页、用户已读推进。
- 实现内部发送与已读入口，供 S4 Realtime 复用同一业务操作；Collaboration 通过真实 Identity 内部 `sessions/verify` 验证外部 access，通过内部 `users/batch` 校验成员用户存在；不读取用户头作为身份，不使用内存用户/房间替身。
- 复用 P1-F 的 `rooms/room_pairs/room_members/messages/room_events/user_control_events/user_sync_counters/outbox_events`；S3 不新增业务表/迁移。消息、`room_events`、必要 Outbox 和成员控制事件在同一个 PostgreSQL 事务中提交，提交成功后才返回最小 ACK。
- 冻结 direct 唯一性与成员不可变、group owner/member 权限、500 active 成员上限、membership_epoch 重入保护、消息 `(room_id,sender_id,client_msg_id)` 幂等与请求指纹冲突、房间锁/顺序、可见性 `room_seq > join_seq`、分页/游标、已读单调性与范围等合同。
- 冻结 `room.created`、`room.member.changed`、`message.created` 的源 Outbox payload 和 `user_control_events` 语义；S3 只写源事件，不发布 JetStream、不实现 Worker/Router/WS 或 `/sync`。
- 为 Collaboration 增加内部 Identity URL/service token 和 Realtime caller token 的必填配置，保持 S1 的 PG 必需/NATS 可降级健康合同；通过真实 PG 和真实 Identity 服务完成集成/并发/权限/故障测试，并记录 S3 预算与证据。

## Capabilities

### New Capabilities
- `collaboration-message`: Collaboration 房间、成员、消息、可见历史、已读和 Outbox/控制事件源事务。

### Modified Capabilities

无。

## Impact

- 代码：`syncwave-rust/services/collaboration/`、相关真实集成测试和 fixture；`syncwave-rust/deploy/config/`、README 与阶段文档。Electron/React renderer 本阶段不改。
- 数据：只使用 P1-F Collaboration 八张表；不新增迁移、不跨库读取 Identity 表；用户存在性和会话验证通过真实内部 HTTP 获取。
- 运行：Collaboration 启动新增必填 `SYNCWAVE_IDENTITY_INTERNAL_URL`、`SYNCWAVE_IDENTITY_SERVICE_TOKEN`、`SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN`；健康/指标/退出合同不改变。Identity 必须真实可用来验证外部认证和成员用户；其不可用时业务返回安全 503，不伪造用户/房间。
- 依赖：Collaboration 增加真实 HTTP 客户端能力；不新增 Redis/NATS 业务使用，不引入第二 UI/缓存体系。
- 非目标：不实现 Outbox Worker、JetStream 发布/消费、WebSocket、`/v1/sync`、after_change/撤回（S4/S5）；不实现 React 聊天页面（S6）；不实现群改名/转让/解散、管理员角色、编辑/删除历史、Files/Notifications/Social、生产部署或归档。
