# Design

## Context

本变更依赖已实现/自测的 [bigint-snowflake-ids](../bigint-snowflake-ids/design.md) 与 [im-no-foreign-keys](../im-no-foreign-keys/design.md)：当前 Identity/Collaboration 均为 BIGINT 雪花 ID、两个服务 migration version=2、无外键；P1 的真实房间/消息/已读/撤回/Outbox/Realtime/sync v2 已存在。联系人、好友关系与黑名单尚未实现；当前 `POST /v1/rooms` 可接受任意真实用户，群成员只有 owner/member。

本设计以 [联系人调研](../../../docs/refactor/wechat-im-parity/research/01-contacts.md)、[群调研](../../../docs/refactor/wechat-im-parity/research/02-groups.md)、[客户端调研](../../../docs/refactor/wechat-im-parity/research/06-client-ux.md)、[schema/性能调研](../../../docs/refactor/wechat-im-parity/research/07-schema-perf.md)、[Lead 裁决](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md) 与 [Collaboration 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/collaboration-design.md) 为输入；旧 G2 中无版本 HTTP 联系人列表、角色/禁言逐事件 Outbox 等选择已被替换。本变更不包含 Files/图片/消息内容类型、pin、表情收藏、群头像、DND 或 Notifications。

## Goals / Non-Goals

**Goals:**

- 真实好友申请、好友关系、私有备注、黑名单/解除、解除好友与单聊/群边界好友门禁；旧 direct active pair 升级补好友。
- 真实群资料、资料版本、owner/admin/member 权限、个人禁言、全员禁言、群主转让、退出/移除、终态解散；群头像留待后续 Files 切片。
- 统一 `/v1/sync` v3 的联系人/申请/黑名单完整枚举；最小但完整的成员事件、Router/同步收敛和客户端版本合并。
- 真实 Electron 联系人/群管理界面、真实 PostgreSQL/Redis/NATS/Electron 测试、查询计划与 P99 证据。

**Non-Goals:**

- 文件/图片/消息内容类型协议、会话置顶、表情收藏、群头像、DND/本地通知/离线推送、消息编辑/搜索、语音视频、RTC、Social、公开群/二维码/邀请链接/加入审批、群系统提示消息、全局管理员、审计表/过期申请清理、反滥用限流。
- 不新增联系人/群服务，不复制 Identity 用户资料到 Collaboration，不新增无版本 HTTP 联系人列表或第二条同步/缓存机制；不新建群资料/角色/禁言表或触发器。

## Decisions

### D1. Owner 与边界

联系人、好友申请、好友关系、备注、黑名单、群、成员、角色、禁言、消息发送门禁、变更日志、Outbox 和 `/sync` 全部归 **Collaboration**；Identity 只提供身份认证、精确用户名/公开资料和存在性内部查询，不存联系人/群事实；Realtime 只做认证后的同步透传和路由，无业务库；Files/Notifications 不参与 G2。HTTP/WS/内部发送复用同一业务函数；每个事务在本地 PG，事务内不调用 Identity/Realtime/NATS/Files。

### D2. 联系人数据模型与并发（迁移 `0003_contacts_and_blocks.sql`）

无外键、无触发器、BIGINT 雪花 ID。以以下事实表为准（最终 DDL 进入迁移文件）：

```text
friend_requests(id bigint PK, requester_id, target_id, message text<=200,
  status IN ('pending','accepted','rejected','cancelled'),
  created_at, resolved_at;
  CHECK requester<>target; CHECK (status='pending') = (resolved_at IS NULL);
  UNIQUE INDEX friend_requests_pending_pair
    ON (LEAST(requester_id,target_id), GREATEST(requester_id,target_id))
    WHERE status='pending';
  INDEX friend_requests_pending_incoming(target_id,id) WHERE status='pending';
  INDEX friend_requests_pending_outgoing(requester_id,id) WHERE status='pending')

friendships(user_low bigint, user_high bigint, created_at,
  PRIMARY KEY(user_low,user_high), CHECK user_low<user_high;
  INDEX friendships_high_low(user_high,user_low))

contact_remarks(owner_id, friend_id, remark text 1..60, updated_at,
  PRIMARY KEY(owner_id,friend_id), CHECK owner_id<>friend_id)

user_blocks(owner_id, blocked_id, created_at, PRIMARY KEY(owner_id,blocked_id),
  CHECK owner_id<>blocked_id)
```

- `friend_requests.id` 每次申请尝试新雪花 ID；终态行保留用于旧 ID 幂等/冲突，新尝试插入新行。不设 `updated_at`（状态只从 pending 转一次，created/resolved 足够，减少冗余列）。`message` 允许空串。
- `friendships` 是无序对的唯一对称事实；`contact_remarks` 只存在于当前好友关系；`user_blocks` 是单向事实，不设反向索引（不提供“谁拉黑我”）。
- 关系写统一顺序：Identity 存在性（事务外）→ 无序用户对 `pg_advisory_xact_lock(hashtextextended('contacts:<low>:<high>',0))` → 锁内复验状态 → 写关系表。联系人路径不获取房间锁；direct 建房路径使用既有 `direct:` 锁，不获取联系人锁；群路径不获取联系人锁，按读取时点/提交可见性线性化。锁前缀必须规范化，与 direct 锁不同。
- 发送申请：目标真实且非自己；已有好友返回 `already_friends`；同向 pending 返回原申请，不更新附言；反向 pending 在同一事务接受原申请并建立 friendship；两个方向均受同一事务锁约束。终态行的接受重试不重新建立 friendship。
- 接受由目标、拒绝由目标、取消由发起者；接受/拒绝/取消与状态终态在锁内条件更新；同终态重试幂等，不同终态 409；接受与建立 friendship 同事务；不自动创建单聊。
- 备注只有 owner 自己的行；空字符串删除；1–60 字符；只对好友；不进入 Identity 或对方数据。
- **拉黑**：`PUT /v1/contacts/blocks/{user_id}` 目标真实非自己，在用户对锁事务内：确保 block 行、删除 canonical friendship、删除双方备注、终结所有相关 pending；不删除房间/成员/消息/群成员关系，不写 Outbox/控制流；被拉黑方不获得显式 block 状态，申请失败用通用 `friend_request_unavailable`。`DELETE` 只删除自己的 block 行，幂等，不恢复关系/备注/申请。重复拉黑应幂等并确保不变量。
- 解除好友：删除 canonical friendship 和双方备注；保留房间/历史/群/block/pending 历史；重复解除幂等；重新加好友后旧 direct 房间可再次写新消息。
- **不变量**：有 friendship 时不存在任一方向 block；有 block 时不存在 friendship 或 pending；备注双方存在 friendship。迁移 preflight/服务测试检查这些关系，另设孤儿审计。Identity 未来删除用户必须另立显式清理契约。
- **旧数据回填**：迁移 `0003` 只对 `room_pairs` + `rooms.type='direct'` 且两位成员均 active 的旧单聊插入 canonical friendship，幂等，不改房间/消息/成员；不追溯旧群既有非好友成员，不补非 active 成员。

### D3. 好友/拉黑门禁

- 新建 direct 房间：`POST /v1/rooms` 为新 pair 时必须在事务内存在 friendship；已存在 direct pair 的 open 返回已有房间，不因当前非好友而失败（历史可读）。新建失败无房间/成员/事件。
- 单聊新消息键：在 room 锁内先查原 `(room_id,sender_id,client_msg_id)`；同指纹返回原最小 ACK，即使之后解除好友、拉黑、移除、禁言、解散或文件不可用；不同指纹 409。仅新键检查当前 friendship，失败 `friendship_required`，且不分配 room_seq、不写消息/room_events/Outbox/已读。群聊不要求成员互为好友。
- 群创建/邀请：初始成员/被邀请人必须是邀请人的当前有效好友；建群要求至少 1 名其他成员、总共最多 500 active 成员；邀请立即生效、新 epoch、`join_seq=room.last_seq`、`last_read_seq=join_seq`，不能读加入前历史；旧群不追溯。邀请权限：任意 active 成员；已 active 成员 `member_exists`。 
- 解除好友/拉黑不改变 direct 房间成员关系与既有历史（含历史文件）读取；新消息/新邀请受门禁。`friendship_required` 是稳定 403 错误；被拉黑方不得到更细的 block code。接受后不自动建单聊。好友接受与建房、解除好友与发送/邀请并发以上述锁/读时点线性化，无半写。

### D4. 群字段、角色、权限与生命周期（迁移 `0004_group_management.sql`）

复用 `rooms`/`room_members`，不新增群表：

```text
rooms 增加 status text NOT NULL DEFAULT 'active' (active|disbanded),
  announcement text NOT NULL DEFAULT '' (<=500),
  profile_version bigint NOT NULL DEFAULT 1,
  mute_all boolean NOT NULL DEFAULT false;
  direct 房间必须 status='active'、announcement=''、profile_version=1、mute_all=false。
room_members.role 扩展 CHECK 为 ('owner','admin','member')；
CREATE UNIQUE INDEX room_members_active_owner
  ON room_members(room_id) WHERE role='owner' AND left_at IS NULL;
```

- 迁移 preflight 必须在真实 PG 上验证：每个 active group 恰好一个 active owner、direct 零 owner；不满足即迁移失败并回滚，不自动补 owner/修改历史。
- 版本：`membership_epoch` 标识每次加入/重入；`acl_version` 仅在成员集合、角色、个人禁言、全员禁言、所有者转让、解散等权限/状态实际变化时递增；`profile_version` 仅在群名/公告实际变化时递增；初始值分别按现有/1。消息/已读/撤回继续使用 `last_seq`/`last_change_seq`，群资料/角色/禁言/转让/解散不推进消息序号，不更新 `last_activity_at`。no-op 不递增版本。
- 权限矩阵（HTTP/WS 共用服务函数；无全局管理员绕过）：

  | 操作 | owner | admin | member |
  | --- | --- | --- | --- |
  | 读取/发送（active，受个人禁言；owner/admin 不受 mute_all，“个人禁言”对角色仍生效） | 是 | 是 | 是 |
  | 邀请自己的好友 | 是 | 是 | 是 |
  | 修改群名/公告（expected_profile_version） | 是 | 是 | 否 |
  | 移除成员（不能移除 owner；admin 只能移 member） | 是（不能移除自己） | 仅 member | 否 |
  | 个人禁言/解除（不能禁言 owner；admin 只能禁言 member） | 是（可禁言 admin） | 仅 member | 否 |
  | 任免 admin（不能授予 owner） | 是 | 否 | 否 |
  | 全员禁言（expected_acl_version） | 是 | 否 | 否 |
  | 转让群主（target active，旧 owner→member，清 target 个人禁言） | 是 | 否 | 否 |
  | 退出（owner 必须先转让/解散） | 否 | 是 | 是 |
  | 解散（终态，仅 group） | 是 | 否 | 否 |

- 群创建：creator 为 owner，其他 active member，初始 epoch=1、join_seq=0。群名 1–60；公告 0–500。仅 group 可改资料、禁言全员、转让、解散；direct 的群操作失败且不影响 direct 成员不可变。
- 接受和接受之外的所有成员/角色/禁言操作按权限矩阵、`expected_epoch`/`expected_acl_version` 校验。个人禁言继续用 `muted_until`；全员禁言用 `mute_all`，发送路径在 room 锁内按当前角色检查；原 `client_msg_id` 同指纹 ACK 不变。禁止把通知/免打扰写入禁言字段。
- 转让先降旧 owner 再升目标为 owner，满足 active owner 唯一索引；目标禁言清除；事务中不产生双/无 owner。
- 解散：只有 group owner；房间锁内设置 `status='disbanded'`、`acl_version+1`、关闭所有 active 成员并写逐成员 `room.removed` 控制/计数器、写一条 `room.member.changed(operation=disbanded, aggregate_version=acl_version)`；不删除消息/房间事件/成员历史，不推进消息序号；终态不可恢复，所有业务访问拒绝。
- 角色/禁言/转让/资料/全员禁言不写 Outbox/控制事件；客户端通过服务端响应/下一轮 sync/详情/成员列表收敛。成员集合变化才写一条房间级 `room.member.changed`；创建沿用 `room.created`；邀请/移除/退出写目标方向 control + 一条 changed。
- 成员列表响应增加顶层 `acl_version`，客户端跨页版本变化时丢弃已收集页并重取；成员上限 500，重取有界。路由使用成员快照，不读取角色/禁言字段。

### D5. API、错误与隔离

现有 `/v1`、Bearer 认证、错误 envelope、ID 字符串、UTC 时间、分页上限保持。权威联系人/申请/黑名单列表**只走 `/v1/sync` v3 完整枚举**，不新增无版本 HTTP 分页列表；写/动作 API 如下（具体 body/返回在契约测试冻结）：

| 方法与路径 | 用途 | 关键规则 |
| --- | --- | --- |
| `POST /v1/contacts/requests` | 发申请 | body `{target_id,message?}`；返回 pending/accepted/already_friends；block 用通用错误；不自动建房 |
| `POST /v1/contacts/requests/{id}/accept`、`.../reject`、`.../cancel` | 处理申请 | 目标接受/拒绝、发起者取消；同终态幂等、不同终态 409；接受与 friendship 同事务 |
| `PATCH /v1/contacts/{user_id}` | 设置/清除备注 | `{remark}`；空串清除；必须当前好友；仅本人可见 |
| `DELETE /v1/contacts/{user_id}` | 解除好友 | 204 幂等；删关系/双方备注；保留房间/历史/群 |
| `PUT /v1/contacts/blocks/{user_id}` | 拉黑 | 204 幂等；原子解好友/清备注/终结 pending；不删历史/群 |
| `DELETE /v1/contacts/blocks/{user_id}` | 解除拉黑 | 204 幂等；只删 own block；不恢复关系/pending |
| `POST /v1/rooms` | 建房 | direct 好友门禁、已有 direct 幂等返回；group 初始成员全为好友、name/上限校验 |
| `POST /v1/rooms/{id}/members` | 邀请 | active 成员邀请自己的好友；新 epoch/join_seq；上限 500 |
| `DELETE /v1/rooms/{id}/members/{user_id}?expected_epoch=` | 退出/移除 | 权限矩阵与 epoch；owner 不能退出/被移除；admin 只能管理 member |
| `PATCH /v1/rooms/{id}/members/{user_id}` | 个人禁言/解除 | `{muted_until,expected_epoch}`；权限矩阵；实际变化才增 acl |
| `PATCH /v1/rooms/{id}/members/{user_id}/role` | 任免 admin | owner only；`expected_epoch`；不能授予 owner；同值 no-op |
| `PATCH /v1/rooms/{id}` | 群名/公告 | owner/admin；`expected_profile_version`；no-op 不增；无系统消息 |
| `POST /v1/rooms/{id}/owner-transfer` | 转让群主 | owner；`expected_acl_version`；原子降/升、清目标禁言 |
| `PUT /v1/rooms/{id}/mute-all` | 全员禁言 | owner；`expected_acl_version`；实际变化才增 acl |
| `DELETE /v1/rooms/{id}?expected_acl_version=` | 解散 | group owner；终态；关闭成员、控制事件、一条 changed |
| `GET /v1/rooms*`、消息/已读/撤回 | 原能力 | 增加字段/权限校验/好友门禁；不新增 contact GET 列表 |

- 稳定错误建议：`friendship_required`(403)、`friend_request_unavailable`(403，通用)、`contact_request_conflict`(409)、`contact_request_not_found`(404)、`user_not_found`(404)、`profile_version_conflict`/`acl_version_conflict`(409)、`mute_all_active`(403)、`not_group_room`(409/400 冻结)、`member_exists`(409)、`room_member_limit`(409)、`owner_cannot_leave/removed/muted`、`direct_members_immutable`、`not_room_member`、`room_not_found`、`invalid_request`。不新增公开 `room_disbanded`；旧成员/解散后访问用既有未找到/非成员，隐私不泄露。
- 联系人不存在时不复制用户资料；公开资料由客户端按需通过现有 Identity 公开接口读取并缓存。群成员/事件只携带业务 ID/版本，不嵌用户名/头像/备注。精确用户名只用于添加朋友流程，不提供模糊/全站目录。

### D6. 同步 v3、版本与客户端合并

- `/v1/sync` 与 room `after_change` 使用共享 token codec：本变更升级 **v2→v3**（同步响应增加完整 `contacts`、`friend_requests`、`blocks` 页段；收藏页段后续 v4）。旧 v2 token/旧 room token 明确 `reset_required`，不能当空/最新。Realtime BFF 只核对/透传，不实现联系人规则；WS 协议仍 v2（无新帧/无联系人帧）。
- 页段/条目字段冻结：`contacts` items `{user_id, remark|null, created_at}`；`friend_requests` 仅含 pending items `{id, requester_id, target_id, message, status:"pending", created_at}`；`blocks` items `{user_id, created_at}`。每段带 `items`/`has_more`；终态申请不进入同步页。ID 为十进制雪花字符串、时间为 UTC ISO 8601。字段名如与既有响应惯例冲突，须在契约测试冻结前由 lead 统一，不允许后端/Web 各自猜测。
- 三个页段使用 keyset、`limit+1`/`has_more`，在同一个读写快照轮次；每次从首项完整枚举当前集合，客户端仅在页段 `has_more=false` 后原子替换对应 TanStack Query 集合；失败/取消/非法页保留旧集合与游标，不假空、不删除未出现项。关系中删除/拉黑/备注变化通过完整集合缺失收敛，不需要联系人日志、未读计数、per-device 投影或 Outbox。
- 房间摘要/详情字段（`status/mute_all/profile_version`，成员列表顶层 `acl_version`，当前成员 `role/muted_until`）随 sync/详情返回；角色/资料无实时帧，由 sync/详情/操作响应收敛。客户端按 `membership_epoch`/`acl_version`/`profile_version` 校验并拒绝迟到旧值；成员分页期间发现 `acl_version` 变化必须重取。`profile_version` 只随群名/公告变化；`acl_version` 按权限矩阵变化；no-op 不递增。
- 写成功后如需立即展示权威联系人/申请/黑名单，触发并等待一个新的完整 sync 轮次；HTTP 写响应不得作为无版本列表的权威补丁。公开资料只读/缓存不写入 sync 响应。

### D7. 实时/路由与成员快照

- Router 继续消费现有 `room.created`、`room.member.changed` 等事件与 `room_id`/`acl_version`/`join_seq`；只为成员集合变化写一条 `room.member.changed`（创建用 `room.created`；邀请/移除/退出/解散），不逐成员/角色/禁言写 Outbox。逐成员控制事件仅在成员加入/移除（解散全成员）写，按 user_id 升序以避免共享计数器锁交叉死锁。
- 角色、个人禁言、转让、全员禁言、资料不写 Outbox/控制事件；服务端在发送/操作路径按当前持久值实时校验，消息事件携带的 `room_acl_version` 触发 Router 刷新；无权限变更后的旧客户端不获得越权写。群资料/角色/禁言的客户端显示延迟到 sync/重新进入/重连；UI 不伪造即时更新。
- 解散：`rooms.status='disbanded'`，所有 active 成员关闭；成员快照/读路径对非 active 房间返回**空 active 成员 + 当前 acl_version**（不是 404/500），Router 必须据此阻止投递；控制事件让客户端移除房间；访问业务接口按未找到/非成员拒绝。Router 对成员事件强制刷新，刷新失败/版本不足时驱逐缓存并 fail-closed（不沿用旧缓存投递）。
- WS 保持 v2：G2 不添加联系人/群帧/文件消息类型；新消息语义与 WS v3 在后续 Files 切片一起升级，禁止静默丢帧。`/sync` 页大小、BFF 2MiB cap 与 Electron Main 限制按真实最坏数据验证，超限显式失败、不截断、不推进游标。Realtime 稳定错误为 502 `sync_response_too_large`（无 token/无页段）；客户端收到该错误时保留旧集合/cursor，可在同一 cursor 上**有界地递减页 limit**重试（最小 limit=1，不能无限重试/推进 cursor/截断集合），最小 limit 仍失败时显示真实错误并保留旧状态。真实最坏页/该错误/有界回退须有真实 Electron/Main 测试证据。

### D8. UI 与状态

- 启用现有导航中的“通讯录”，新增通讯录工作区（联系人列表 + 详情；窄屏单栏）、新的朋友、添加朋友、联系人资料/备注/拉黑/解禁、黑名单管理；从真实联系人建单聊/群；群信息/成员/角色/禁言/公告/邀请/移除/转让/退出/解散；单聊只读与群禁言真实说明。每个 Surface 覆盖 loading/空/错误/权限/冲突/离线/重连，不填假联系人、假计数、假成功或系统消息。
- 联系人/申请/黑名单/群的正式实体只进 TanStack Query；Zustand 只放本地 UI/表单/弹窗/待确认状态；不建第二 store/第二同步。联系人资料按 Identity 公开接口按需缓存；不依赖无版本 HTTP 列表覆盖权威同步集合。写操作期间显示真实待确认状态，失败保留旧权威集合并刷新真实错误；同步完整页完成前不删除未出现项。
- 黑名单仅对 owner 展示自己的列表与移除操作；被拉黑方看不到显式阻塞状态，只看到通用错误/关系消失；解除好友/拉黑后历史仍可读、发送区真实只读并提示重新加好友/解除拉黑。群管理按 owner/admin/member 展示/操作，服务端 403/409 后刷新真实状态，不自动重试；破坏性操作有明确确认与真实结果。
- 新 Surface 使用既有 shadcn/Tailwind 语义 token 与 UI 体系；可读文字对比度 ≥4.5:1、约 44px 目标、键盘/焦点/Escape/焦点归还/IME/reduced-motion、390px 与 960×640/1280×800/1440×900 真实 Electron 检查；不引入第二套 UI、缓存或网络框架。`docs/engineering/contacts-groups-ui-design-contract.md` 在实现前冻结并按 [Web 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/web-design.md) 集成；不展示群头像/文件入口/置顶/DND。

### D9. 查询、性能、测试与迁移

- 每个服务建立运行时 SQL 清单（SQL/参数分支/入口/预期索引/数据规模/EXPLAIN 证据路径）。所有新增/受影响 SQL 在真实 PostgreSQL、代表性数据、真实参数和事务边界下执行 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`；重点检查联系人两方向 keyset、pending 部分索引、群成员/owner、房间目录与 `/sync` v3 页段。点查/唯一键/索引范围目标 P99 ≤5ms，多表列表/同步页 ≤10ms；不得以大表 Seq Scan/无界 OFFSET/Sort 通过；不达标先改 SQL/索引/模型复验。
- 真实测试种子最低含 5 万用户、2 万房间、100 万消息、30 万成员关系、25 万 friendship、10 万 pending/历史申请/备注/黑名单分布及 500 成员群；必须真实 Redis/NATS/JetStream 与真实 Electron。接口真实调用每接口 ≥20 次，核心场景 1/5/10 并发档各 ≥100 次，核心性能 1/5/10 每接口 ≥1000 有效样本；JSON 硬门槛 P99 <100ms、核心 ≤50ms（文件/G2 无新 JSON 字节接口；sync 页须测 2MiB 上限）。失败/分母/资源/锁/恢复原样记录，不跳失败。
- 迁移只追加 `0003`/`0004`，不修改 `0001`/`0002`；真实 PG 覆盖 fresh、已有数据升级、重复迁移、约束负向、索引/grants 快照。runtime 无 DDL/跨库；migrator 单独。所有新表 FK=0、UUID=0，旧 direct active pair 补 friendship 可重复；迁移 preflight 失败即中止。
- 现有 P1/S1/S2/S6/预算夹具必须更新为新规则（新建单聊/群前先通过真实好友链，角色/禁言/事件断言按矩阵），保留所有 CSP/auth/pending/长历史/重连/安全断言；不得以直接 SQL 绕过好友门禁制造“通过”。必须新增真实 Electron 场景：两/三账号申请与并发终态、备注/拉黑隔离、好友门禁、群创建/邀请/角色/禁言/转让/退出/解散、跨设备 sync/reset、真实故障/恢复与预算；Electron 从普通 ACL 临时路径运行真实打包应用（保持 sandbox），不以浏览器/旧包/mock 代替。证据按 `docs/engineering/evidence/wechat-im-parity/g2/<attempt>/` 落盘，含 revision、环境、原始命令/退出码/日志、独立 DB 断言与限制。
- 发布顺序：迁移先应用，Collaboration/Realtime/Electron 同窗口升级（sync v3 旧 token reset）；不能仅回退服务端而保留好友门禁失效的客户端。最终独立验收由未参与实现的新 Agent 按 [G2 验收计划](../../../docs/engineering/g2-contacts-groups-acceptance-plan.md) 复核；ID 基线遗留阻塞项纳入程序最终验收，不被本变更其他通过项抵消。所有 G2 实现任务未完成前不宣称本变更 passed。

## Risks / Trade-offs

- **产品策略先例不足**：好友门禁、仅好友可建群/邀请、反向自动接受、拉黑原子解除关系不是三家共同实现；这些已由用户授权和 Lead 裁决保留，设计/验收必须标注为产品策略，不谎称行业共识。
- **无即时推送**：联系人/群角色/资料/禁言等依赖页段与版本同步，不新增联系人 WS 帧/通知；用户感知延迟到下一轮校准/重连，服务端权限仍实时拒绝。需要即时通知时另立 Notifications/协议变更。
- **联系人不提供 HTTP 列表/公开批量资料**：完整枚举依赖 sync 轮次，公开资料需客户端按需缓存；在重用户/慢 sync 下可能出现延迟，按真实 2MiB/轮次测量；若后续证明无法达到产品指标，另立 Identity 批量或分节轮次设计，不偷偷加无版本列表。
- **群 500 成员写放大/锁**：创建/解散按 user_id 升序写控制计数器；暂停/锁时长、共享成员并发解散需真实测量，必要时 set-based/批处理，但不删除成员控制事实。
- **版本重置与兼容**：sync/room codec 共享 v3，旧 v2 token 全部失效并由客户端重建；WS v2 继续。部署窗口与恢复必须同窗口升级，不能用旧包验证。
- **不新增群创建幂等键**：响应丢失后客户端可能得到冲突/权限错误，应通过真实会话列表/同步核对，不自动重试未知结果；这是现有 G2 边界，保持不引入通用幂等框架。
- **无 FK 的完整性**：联系人/群依赖用户存在性、用户对锁、CHECK/唯一/部分唯一索引及真实 PG 测试；未来用户删除需显式清理契约。现有无外键基线已证明可行但不能替代服务级门禁。

## Migration Plan

1. 记录基线（工作树、数据库 migration version=2、FK=0、sync v2 token 行为、现有 P1/S6 夹具）并冻结本变更 API/sync/UI 契约与验收计划。
2. 在真实 PG 上执行 `0003_contacts_and_blocks.sql`、`0004_group_management.sql`；先验证 preflight 和旧 direct active pair 补 friendship；保留行数/消息序号/权限快照。失败即中止，不自动修复。
3. 实现服务端联系人/群门禁、API、sync v3、最小事件与 Router/snapshot 变更；更新真实集成/契约/负向测试与既有夹具；在代表性数据上做 EXPLAIN/P99 并记录证据。
4. 实现 Electron/Web Surfaces、Main 路由白名单、Query 合并/失败保留与真实 Electron 测试；同窗口升级服务端/客户端。
5. 完成故障/恢复、预算、UI/无障碍/安全与独立验收；更新执行状态和最终证据。任何服务端回退需同时回退好友门禁行为，不允许“只回退服务端”留下失效授权；生产部署/提交/归档不在本变更授权内。

## Open Questions

无阻塞设计问题；UI 设计合同、契约测试、真实性能数据与最终独立验收按任务清单执行。可延后到后续切片的事项（文件/图片协议、pin、表情收藏、群头像、DND、Notifications、公开批量资料）不属于本变更，不阻塞 G2。
