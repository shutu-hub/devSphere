# Proposal

## Why

当前真实的 BIGINT 认证、房间、消息、实时和同步链路已经可用，但通讯录仍不可用，任何人可以直接按用户名建单聊/群，群也只有 owner/member 与基础增删禁言。微信式基础 IM 需要完整的关系链和群管理：好友申请、好友关系、私有备注、拉黑、单聊好友门禁，以及群资料、管理员、禁言、群主转让、退出与解散。本变更按 [微信式基础 IM 执行计划](../../../docs/refactor/wechat-im-parity-plan.md)、[联系人调研](../../../docs/refactor/wechat-im-parity/research/01-contacts.md)、[群调研](../../../docs/refactor/wechat-im-parity/research/02-groups.md)、[客户端交互调研](../../../docs/refactor/wechat-im-parity/research/06-client-ux.md)、[schema/性能调研](../../../docs/refactor/wechat-im-parity/research/07-schema-perf.md) 与 [Lead 裁决](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md) 修订原有 G2 规划。

## What Changes

- 新增真实的联系人持久关系：好友申请（发送/接受/拒绝/取消）、规范用户对好友关系、私有备注、拉黑/解除拉黑、解除好友；只通过精确用户名查找真实用户，不提供全站用户目录、模糊搜索或通讯录上传。
- **BREAKING** 新建单聊、单聊新消息、群创建初始成员和群邀请要求当前存在好友关系；好友解除/拉黑保留既有单聊历史可读但拒绝新消息/新邀请；被拉黑方得到通用错误，不暴露谁拉黑了谁；不删除共同群与历史消息。行为是明确产品策略，精确三开源先例不足会如实记录。
- 群管理：复用现有 `rooms`/`room_members`，增加群状态、群公告、群资料版本、全员禁言与 `admin` 角色；只允许从自己的好友建群、成员邀请自己的好友；owner/admin/member 权限矩阵、个人禁言、全员禁言、管理员任免、群主转让、退出、移除与唯一终态解散；不提供公开群、二维码、邀请链接、加入审批、群头像、系统消息或 DND。
- 同步/实时：联系人/申请/黑名单权威集合通过现有 `/v1/sync` 的**完整枚举页段**收敛，`/sync` 与 room `after_change` 共享 token codec 升级 **v2→v3**，旧 v2 token 明确 `reset_required`；不新增无版本 HTTP 联系人分页列表，不新增 WebSocket 帧，WS 保持 v2。群只对成员集合变化写一条房间级 `room.member.changed` 与必要控制事件；角色/禁言/转让/全员禁言/资料通过服务端校验和后续同步/详情收敛，不写 Outbox；解散后 Router 对 disbanded 房间返回空成员并 fail-closed。
- 数据/schema：BIGINT Snowflake ID 十进制字符串；无外键；P1 已执行的 `bigint-snowflake-ids`/`im-no-foreign-keys` 作为前置，不重复修改 `0001`/`0002`；本变更的迁移从 `0003_contacts_and_blocks.sql` 与 `0004_group_management.sql` 开始。旧 direct active pair 迁移补建好友，不追溯旧群或非 active 成员；所有新表/字段/索引都有调研依据。
- Electron/React：启用真实通讯录、新的朋友、添加朋友、联系人资料/备注/拉黑/解禁、从好友建群、群信息/群管理、单聊只读与群禁言可见状态；不替换 UI/状态框架，不伪造用户资料、申请、状态或系统消息。群头像、文件/图片/置顶/表情/DND 等由后续垂直切片变更交付。
- 真实测试与性能：真实 PostgreSQL/Redis/NATS/Electron 迁移、约束、并发锁、权限、同步/重连与失败场景；所有受影响的运行时 SQL 要有代表性数据、真实 `EXPLAIN (ANALYZE, BUFFERS)` 与 1/5/10 并发档的 P99 证据，种子/门槛/证据计划按研究 07；不得 mock 求绿。

不做：文件/图片/语音/视频、通知/免打扰/离线推送、消息编辑/搜索、会话置顶、表情收藏、群头像、公开群/二维码/邀请链接/入群审批、系统提示消息、Social/RTC、登录态持久化、生产部署、签名发布、提交/推送/归档。

## Capabilities

### New Capabilities

- `contacts`: 精确用户名加好友、好友申请状态机、双向好友关系、私有备注、拉黑/解禁、解除好友、单聊/群边界好友门禁，以及通过统一同步恢复联系人状态。
- `group-management`: 从好友创建群、成员邀请、群资料/公告、owner/admin/member 权限矩阵、个人禁言、全员禁言、管理员任免、群主转让、退出/移除/解散，以及成员集合变更的实时路由与保守同步语义。
- `contacts-groups-ui`: Electron 内的通讯录、新的朋友、添加朋友、资料/备注/拉黑、群信息/群管理、单聊只读态等界面行为、真实状态与无障碍要求。

### Modified Capabilities

无；当前没有已归档的主规格。本变更为上述新能力冻结规格。

## Impact

- `syncwave-rust/services/collaboration`：迁移、联系人/群业务、API、消息/建房门禁、成员快照、最小 Outbox/控制事件、同步 v3 与真实测试；无新服务。
- `syncwave-rust/services/realtime`：不新增业务表/新帧；验证 sync v3 透传/重置、Router 成员事件刷新、disbanded 空成员快照与 fail-closed 路由；WS 协议仍为 v2。
- `syncwave-web`：启用通讯录工作区；新增联系人/申请/资料/拉黑/群管理 Surfaces；扩展 Main 路由白名单、TanStack Query/同步页段消费与错误态；沿用 shadcn/Tailwind/TanStack Query/Zustand，不引入第二套 UI/缓存。
- `syncwave-rust/services/identity`：不新增数据表；只使用现有精确用户名/公开用户资料能力，不复制用户资料到 Collaboration；本轮不新增 public 批量资料 API。
- 依赖/发布：预期不新增运行时/前端框架依赖；新增迁移只追加 `0003`/`0004`，不修改 `0001`/`0002`；客户端/服务端需同窗口升级，sync v3 旧 token 会 reset。ID 基线的未闭合阻塞项进入程序最终独立验收，不再作为本变更单独的人工前置；`im-no-foreign-keys` 已实现并自测。
- 文档/验收：更新 G2 规格/设计/任务与 [G2 验收计划](../../../docs/engineering/g2-contacts-groups-acceptance-plan.md)，最终由未参与实现的新独立 Agent 复核；不包含提交、推送、归档或生产操作。
