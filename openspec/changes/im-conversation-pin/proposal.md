# Proposal

## Why

用户明确要求微信式 IM 的“置顶”能力。现有 P1 会话目录只按消息活动排序，用户无法把自己的重要会话固定到顶部，跨设备也没有可收敛的权威置顶状态。本变更在 G2 联系人与群能力之上，为当前 active 成员增加每用户、服务端持久化、跨设备收敛的**会话置顶**；不改消息、已读、未读或群权限语义。研究和裁决见 [会话状态调研](../../../docs/refactor/wechat-im-parity/research/03-conversation-actions.md)、[Lead 裁决](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md) 与 [Web 设计](../../../docs/refactor/wechat-im-parity/design-drafts/web-design.md)。

## What Changes

- 在现有 `room_members` active 行增加 `pinned boolean` 与 `preferences_version bigint`（新的 Collaboration migration `0005_conversation_pin.sql`；无新表、无 FK、无冗余计数；不改已发布的 0001–0004）。
- 新增 `PUT /v1/rooms/{room_id}/pin`：当前 active 成员设置自己的目标置顶值，幂等、无操作不递增版本，返回 `membership_epoch/pinned/preferences_version`；不改变消息序号、活动时间、已读/未读、成员/权限、事件/Outbox/控制流。
- `/v1/sync` 与房间摘要的当前用户 membership 返回 `pinned`/`preferences_version`；读取/合并按 `membership_epoch` + `preferences_version` 守卫，旧摘要不覆盖新设置；重入/新 epoch 重置。置顶排序由持有完整目录的客户端按 `pinned DESC, last_activity_at DESC, id DESC` 完成，不改变服务端列表游标。
- Electron 会话行提供“置顶/取消置顶”操作与真实待确认/409 刷新；置顶会话排序、可访问名称和键盘可达；不做“置顶消息”、DND 或通知。
- 真实 PostgreSQL/Redis/NATS/Electron 测试、EXPLAIN/P99 与 UAT；最终由独立验收复核。

明确不做：会话免打扰/通知屏蔽、置顶消息、服务端置顶排序/分页语义改变、置顶数量上限、pin 事件/WS 帧、跨重入保留偏好、通用偏好表或配置框架、文件/表情/群头像（由后续切片处理）。

## Capabilities

### New Capabilities

- `conversation-pin`: 当前 active 成员对会话的服务端持久置顶设置、幂等/版本语义、统一同步收敛和客户端置顶展示。

### Modified Capabilities

无；当前没有已归档的主规格。

## Impact

- Collaboration：`0005_conversation_pin.sql`、membership 字段、pin API、房间摘要/同步字段与真实测试；不改变消息/已读/撤回/群管理/联系人事实，不新增 Outbox/控制/WS。
- Realtime：不新增业务表/帧；BFF 对房间摘要字段/numeric/JSON 形状透传；无业务规则；测试覆盖 sync/room token v3 与响应 2MiB 限制。
- Web：会话行置顶菜单、排序、Query 版本守卫、可访问性、真实 Electron 测试；沿用 shadcn/Tailwind/TanStack Query/Zustand。
- Identity/Files/Notifications：无 G2 范围外改动；无新服务、运行时依赖或数据库表；迁移与接口依赖既有 BIGINT 雪花 ID/无外键基线。
- 依赖/顺序：在 `g2-contacts-groups` 之后（迁移 0003/0004 已存在，sync token 为 v3）；不要求再次升 sync token。最终结论由独立验收签署，不隐含 S7/生产部署、提交、推送或归档授权。
