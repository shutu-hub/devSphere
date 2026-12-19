# 同频群组能力契约（任务 6.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；对应任务：[openim-im-parity tasks](../../openspec/changes/openim-im-parity/tasks.md) 6.1-6.11。状态：**端点、字段、角色权限、状态机、迁移和验收计划冻结；6.2 前向迁移 0010 已实现并通过真实 PostgreSQL 迁移/回填/约束验证，已应用到本地开发库；6.3 群创建/资料查询/扩展设置和真实群头像创建已实现并通过真实 PostgreSQL/Identity/Files 集成测试；6.4 入群申请/审批/查询/计数、6.5 成员读面/增量/资料/摘要、6.6 邀请/角色/生命周期、6.7 禁言/公告/群策略及群内成员加好友、6.8 成员快照/ACL/群资料版本供 Push/会话/离线通知使用与 6.9 唯一最终 `/v1/sync` v5 群/成员/申请集合及 `/v1/rooms/group-ids`、`/v1/rooms/group-changes` 与 6.10 真实群端到端、6.11 群权限/隐私/并发负向测试已实现并通过隔离真实 PostgreSQL/Identity/Redis/NATS（6.8 含真实双 Gateway/Push）集成测试；11.6/11.13/11.15 尚未实现，本契约不是功能或最终验收通过声明。**

> **唯一最终版本（2026-12-18 用户指令）**：群组契约只定义当前唯一最终版本；旧版本/双版本、旧客户端协议、旧同步 token reset/迁移、旧数据回填/旧消息行兼容和旧证据兼容均不是要求。当前 `/v1/sync` 已由任务 6.9 替换为唯一最终 v5；历史证据只作档案。

依据：[openim-groups 规格](../../openspec/changes/openim-im-parity/specs/openim-groups/spec.md)、[OpenIM 群组模型](../../research/repos/open-im-server/pkg/common/storage/model/group.go)、[群成员模型](../../research/repos/open-im-server/pkg/common/storage/model/group_member.go)、[入群申请模型](../../research/repos/open-im-server/pkg/common/storage/model/group_request.go)、[OpenIM group RPC](../../research/repos/open-im-server/internal/rpc/group/group.go)；基线提交为 `openimsdk/open-im-server` `a101d85ec16cc21bec60005169725adc1ae5649a`。G2 现状见 [G2 群管理设计](../../openspec/changes/g2-contacts-groups/design.md) 与现有 `group_management_integration` 测试。关联：[群组验收计划](openim-groups-acceptance-plan.md)、[关系链契约](openim-relationships-contract.md)、[G2 联系人/群 UI 合同](contacts-groups-ui-design-contract.md)、[整体验收计划](openim-im-parity-acceptance-plan.md)、[证据索引](evidence/openim-im-parity/README.md)。

## 1. 范围与基线

- 群组事实只归 **Collaboration** 所有，继续复用 `rooms`（`type='group'`）、`room_members` 与现有消息/控制/Outbox 链路。Identity 只提供真实用户存在性/公开资料；不复制可写资料。Files 只提供头像文件身份；不在 Collaboration 存对象内容。Realtime/Push 继续使用已冻结的成员/ACL 边界，不新增群业务库。
- 现有 G2 已有：群创建、群名/公告/头像、owner/admin/member、个人禁言、全员禁言、好友邀请、退出/移除、群主转让、唯一终态解散、成员快照与 `acl_version`、创建/邀请/移除的控制事件和 `room.member.changed` Outbox；单群上限 500 active 成员；初始成员和被邀请人必须是操作者当前好友。
- 本轮只冻结契约，不改产品代码。需要扩展的 G2 项在 §9 列出；默认值/兼容策略在第 2、8、10 节冻结。
- 群资料/策略的权威 HTTP 资源继续使用已有 `/v1/rooms` 路径（群是 `type='group'` 的房间），不新增第二套群 ID 或 `/v1/groups` 重复资源。OpenIM 路径名/proto 不要求兼容。

## 2. 端点冻结

### 2.1 群资料、生命周期与集合

| 能力 | 方法与路径 | 规则 |
|---|---|---|
| 建群/建房 | `POST /v1/rooms`（existing，扩展） | `type='group'` 时，creator 为 owner；初始成员必须是 creator 当前好友；至少 1 名其他成员、总数 ≤ 500；新增可选字段见 §3/§9。direct 行为不变。 |
| 群列表/我加入的群 | `GET /v1/rooms?type=group`（existing，扩展） | `type` 可选 `direct|group`；缺省保持原行为。群列表项返回 §3 的群字段；`type='group'` 对应 OpenIM GetJoinedGroupList。排序/分页保持现有 `last_activity_at DESC,id DESC` 与不透明 cursor。 |
| 群详情 | `GET /v1/rooms/{room_id}`（existing，扩展） | active 成员才可读；返回完整群资料/策略/owner/member_count；direct 不返回群字段。 |
| 改群资料/策略 | `PATCH /v1/rooms/{room_id}`（existing，扩展） | owner/admin；请求必须带 `expected_profile_version`；只允许 §3 字段；不改状态，不解散。 |
| 解散 | `DELETE /v1/rooms/{room_id}?expected_acl_version=`（existing） | owner；终态 `disbanded`；关闭成员、保留历史、取消 pending 入群申请；重复调用返回稳定终态错误/幂等结果，不再改变状态。 |
| 群摘要 | `GET /v1/rooms/{room_id}/summary`（new） | 仅 group、active 成员；返回 §3 摘要；不包含群资料正文之外的敏感/成员资料。 |
| 全量加入群 ID | `GET /v1/rooms/group-ids`（new） | 返回当前用户 active 的 group room ID（升序）与不透明 `snapshot_cursor`；从同一 REPEATABLE READ 快照读取。 |
| 增量加入群集合 | `GET /v1/rooms/group-changes?cursor=&limit=`（new） | 基于真实 `user_control_events` 的 `room.added`/`room.removed`，过滤 `rooms.type='group'`；cursor 来自 snapshot 或上一页；分页不前进时保留旧 cursor；无法覆盖历史时 `409 reset_required`（`reset_scope='group_changes'`），不能假空/静默重置。 |

**6.3 实现状态（2026-12-18）**：`POST /v1/rooms` 的 group 输入已支持 `admin_ids`、`avatar_file_id`、announcement/introduction/ex、`group_type`、`need_verification`、`look_member_info`、`apply_member_friend` 及校验；初始 admin 角色/群字段/公告操作者与时间落入真实 PostgreSQL；群头像创建先经真实 Files 预留并在同事务写 `file.reference.confirmed`。`GET /v1/rooms?type=direct|group` 已实现类型过滤，HTTP 群列表与 `GET /v1/rooms/{room_id}` 返回群扩展字段，direct 响应不返回群扩展字段；`PATCH /v1/rooms/{room_id}` 支持全部扩展字段、`expected_profile_version`、真实变更才递增版本、公告元数据更新和 no-op 不递增。当前源码中的旧 v4 sync 为待替换实现；rooms 摘要的最终群片段由 6.9 接入，HTTP 群列表/详情是 6.3 的读取面；不定义旧版本 token reset/迁移。验证：真实 PG/Identity 函数 `group_openim_profile_fields_versions_filters_and_invalid_input_are_real` **1/1**，真实 PG/Identity/Files 函数 `group_creation_accepts_real_avatar_and_openim_profile_policies` **1/1**，既有 avatar set/replace/clear 回归 **1/1**，`sync_v3_integration` **2/2**；测试运行后 WSL 工具通道超时，最终独立 `fmt --check`/`cargo check --workspace`/clippy 未能追加完成，未把未完成的检查计为通过。6.4-6.9 后续已实现；6.10/6.11 后续已完成真实群 E2E 与负向测试。

### 2.2 成员与角色

| 能力 | 方法与路径 | 规则 |
|---|---|---|
| 成员列表 | `GET /v1/rooms/{room_id}/members`（existing，扩展） | active 成员；group 的普通成员受 `look_member_info` 限制（§4）；支持 `role` 过滤与现有 cursor/limit；返回 active 行与顶层 `acl_version`/`member_cursor`。direct 不应用群策略。 |
| 指定成员 | `GET /v1/rooms/{room_id}/members/{user_id}`（new GET） | 只返回 active 成员；权限同成员读取/本人可读；不存在 `member_not_found`。 |
| 批量成员资料 | `POST /v1/rooms/{room_id}/members/batch`（new） | body `{user_ids:[...]}`；只返回 active 成员；权限同成员读取；最多 500 个 ID；没有任何资料副本。 |
| 成员 ID 全量 | `GET /v1/rooms/{room_id}/member-ids`（new） | 返回 active member user IDs（升序）、`acl_version` 和可用于增量读取的 `member_cursor`。 |
| 成员增量 | `GET /v1/rooms/{room_id}/members/changes?cursor=&limit=`（new） | cursor 来自完整成员列表/成员 IDs 快照的 `member_cursor`；只返回自该快照后 `member_acl_version > snapshot_acl_version` 的 active/tombstone 行；按 `(member_acl_version,user_id,membership_epoch)` 有界分页；失败不返回可推进 cursor。 |
| 批量成员增量 | `POST /v1/rooms/members/changes`（new） | body `{groups:[{room_id,cursor}],limit}`；最多 50 个 group；每群独立分页/返回 `items,has_more,next_cursor`；所有目标群必须通过读取权限校验，否则整批拒绝、不返回部分成员数据。 |
| 成员资料维护 | `PATCH /v1/rooms/{room_id}/members/{user_id}/profile`（new） | 群内昵称/扩展（`group_nickname`/`member_ex`）；本人或 owner/admin；不写公开资料副本、不改变角色/禁言；实际变化递增 `acl_version` 并更新该行 `member_acl_version`。 |
| 邀请 | `POST /v1/rooms/{room_id}/members`（existing，扩展） | 邀请自己当前好友；owner/admin 或不需要审批的模式直接加入（201 成员）；需要审批且邀请者是普通成员时创建/返回 pending 申请（202 申请）；详见 §5 模式表。 |
| 移除/退出 | `DELETE /v1/rooms/{room_id}/members/{user_id}?expected_epoch=`（existing） | 保留现有矩阵；被移除/退出产生新 `member_acl_version`、关闭当前 epoch、写既有控制/Outbox；owner 不能退出/被移除。 |
| 个人禁言/解除 | `PATCH /v1/rooms/{room_id}/members/{user_id}`（existing，扩展） | body `{muted_until,expected_epoch}`；`muted_until` 为 null 时只解除已有禁言，实际变化才递增 `acl_version`；权限/角色矩阵见 §4。 |
| 角色任免 | `PATCH /v1/rooms/{room_id}/members/{user_id}/role`（existing） | 保持 G2：仅 owner 可任免 admin；不能授予 owner；`expected_epoch`；同值 no-op 不增版本。 |
| 群主转让 | `POST /v1/rooms/{room_id}/owner-transfer`（existing） | 保持 G2：仅 owner；`expected_acl_version`；单事务降/升、清目标禁言、唯一 active owner。 |
| 全员禁言 | `PUT /v1/rooms/{room_id}/mute-all`（existing） | 保持 G2：仅 owner；`expected_acl_version`；实际变化才递增。 |
| 群内成员加好友 | `POST /v1/rooms/{room_id}/members/{user_id}/friend-requests`（new） | 群 active、调用者和目标均 active 成员、不能是自己；调用普通成员时受 `apply_member_friend` 限制；复用关系链发送好友申请语义/幂等/拉黑隐私；不改变群成员或禁言。一般精确用户名加好友 API 不受该群策略影响。 |

**群内成员加好友形状（6.7）**：请求 body `{message?}`（message 0–200 字符，未知字段拒绝）；响应沿用关系链 `SendFriendRequestResponse`（`outcome`、`request`）：新建 pending 返回 `201`，已有 pending / `already_friends` / 反向自动接受返回 `200`。目标必须为 active 群成员；普通成员在 `apply_member_friend=1` 时返回 `403 group_member_friend_disabled`，owner/admin 不受限；拉黑/既有关联规则沿用关系链并返回 `friend_request_unavailable`；失败不改变群成员/禁言/ACL/profile/Outbox/控制事件。direct 房间和 `apply_member_friend` 相关的 group-only 限制不适用于一般 `POST /v1/contacts/requests`。

### 2.3 入群申请

| 能力 | 方法与路径 | 规则 |
|---|---|---|
| 自己申请/直接加入 | `POST /v1/rooms/{room_id}/join-requests`（new） | 已认证非 active 成员；body `{message?,ex?}`；group active；按 `need_verification` 创建/返回 pending 或直接加入；返回 `GroupJoinResponse`（§3）。已 active 返回 `already_member`。 |
| 收到的/发出的申请 | `GET /v1/rooms/join-requests?direction=incoming|outgoing`（new） | `direction` 必填；可选 `room_id,status,cursor,limit`；incoming 只包含调用者当前是 active owner/admin 的 active 群；outgoing 只包含 `user_id=调用者` 的申请（含终态/已取消历史）；按 `created_at DESC,id DESC` 分页。 |
| 未处理计数 | `GET /v1/rooms/join-requests/count`（new） | 返回当前用户为 active owner/admin 的 active 群中 pending 数量；不统计已处理/已取消/解散群。 |
| 群内申请查询 | `GET /v1/rooms/{room_id}/join-requests`（new） | 当前 active owner/admin；group active；可选 `status,cursor,limit`；包含申请与邀请审批两类来源。 |
| 指定用户的申请 | `GET /v1/rooms/{room_id}/join-requests/{user_id}`（new） | active owner/admin 或该 `user_id` 本人；返回该用户在该群的最新申请（含终态）；无记录 `group_request_not_found`；group 非 active 不可查。 |
| 接受/拒绝 | `POST /v1/rooms/join-requests/{request_id}/accept`、`.../reject`（new） | body `{handle_message?}`；只允许当前 active owner/admin；接受与成员加入/事件同事务，拒绝不加入；同动作幂等、相反终态冲突；见 §5/§6。 |

请求历史不提供用户主动撤回接口；`cancelled` 仅用于群解散或成员通过其他合法路径已被加入时的系统收敛（§5）。

**6.4 实现状态（2026-12-18）**：§2.3 的本人申请/直接加入、收到/发出分页列表、未处理计数、群内列表、指定用户最新申请、接受/拒绝已实现；`need_verification` 0/1 创建/复用 pending、2 直接加入；接受与成员写入/ACL 版本/控制/Outbox 同事务，重复同动作幂等、相反终态 `group_request_conflict`；申请、拒绝、系统取消不写消息/room_events/Outbox，也不推进 last_seq/last_activity；群解散、直接加入、已有 pending 时立即邀请均取消 pending。新增真实 PG/Identity 用例 6 个均通过：主流程/查询/幂等/版本（1/1）、直接加入与系统取消/解散错误（1/1）、并发接受/拒绝与并发重复申请（1/1）、成员上限失败回滚与重试（1/1）、接受与立即邀请竞争（1/1）、pending invite 来源查询与同路径接受（1/1）；完整 `group_management_integration` **8 passed/2 failed**，两个既有失败仍为 message ACK/room_seq（旧消息链路），`sync_v3_integration` **2/2**；`cargo fmt --all -- --check`、`cargo check --workspace --locked`、目标 clippy 通过。由于 2026-12-18 12:34 WSLService 重启导致 live Syncwave 容器全部 `Exited(255)`，6.4 集成验证在从停止卷克隆的真实隔离 PostgreSQL/Redis/NATS + 编译 Identity 的隔离栈上执行（未重启/切换 live，未使用 mock；隔离环境记录见 [任务 6.4 证据](evidence/openim-im-parity/phase6/20261218-groups-requests/REPORT.md)）。6.5-6.9 后续已实现；6.10/6.11 后续已完成。

## 3. 冻结字段与响应

### 3.1 群字段（仅 group）

以下字段在 HTTP 群列表、详情、创建/修改响应中返回；direct 响应不返回群字段。唯一最终 `/v1/sync` v5 的 `groups` 片段由 6.9 实现并返回这些群字段；`rooms` 继续提供通用房间/成员摘要，direct 不返回群字段。ID 为十进制字符串、时间为 UTC ISO 8601。

| 字段 | 类型/约束 | 说明 |
|---|---|---|
| `id` / `type` | snowflake / `"group"` | 沿用现有房间 ID；OpenIM 的 group ID 映射到这里。 |
| `name` | 1–60 字符 | 现有字段。 |
| `avatar_file_id` | null 或 Files 文件 ID | 现有群头像；不存对象内容/URL。 |
| `announcement` | 0–500 字符 | 现有公告/通知，迁移后保留。 |
| `announcement_updated_at` / `announcement_updated_by` | null 或 UTC / snowflake | 公告实际变化时写操作者与时间；迁移前旧公告可为 null；两者必须同时为 null 或同时非 null。 |
| `introduction` | 0–500 字符 | 群介绍，新字段。 |
| `ex` | 0–4096 字符 | 群扩展字段，新字段。 |
| `group_type` | 整数，目前只允许 `2`（OpenIM WorkingGroup） | 其他 OpenIM 类型 fail-closed，`invalid_request`。 |
| `need_verification` | 整数 `0|1|2` | 入群验证模式（§5）；创建/迁移默认 `0`。 |
| `look_member_info` | 整数 `0|1` | 0=普通 active 成员可查看成员资料，1=不允许；默认 `0`（保留 G2 可见性）。owner/admin 不受限。 |
| `apply_member_friend` | 整数 `0|1` | 0=普通 active 成员可通过群内成员加好友端点发起申请，1=不允许；默认 `0`。owner/admin 不受限。 |
| `status` | `active|disbanded` | 群解散终态；现有字段。 |
| `profile_version` / `acl_version` | 正整数 | 版本语义见 §5.4。 |
| `owner_user_id` | snowflake | 当前 active owner；summary/列表/详情返回。 |
| `member_count` | 非负整数 | 当前 active 成员数（派生计数，非缓存字段）。 |
| 现有字段 | — | `created_by,created_at,last_activity_at,last_seq,last_change_seq` 等保持既有语义。 |

创建群时 `profile_version=1,acl_version=1`；初始成员行 `member_acl_version=1,membership_epoch=1,join_seq=0`。迁移的旧群使用默认新字段（§8）。

### 3.1.1 创建/修改输入字段

- `POST /v1/rooms` 的 group 输入：`type:"group"`、必填 `name`、必填 `member_ids`（1–499 个其他用户；全部为 creator 当前好友）；可选 `admin_ids`（必须是 `member_ids` 的子集、去重、不能包含 creator；默认空）、`avatar_file_id`、`announcement`、`introduction`、`ex`、`group_type`（缺省 2，仅允许 2）、`need_verification`（缺省 0）、`look_member_info`（缺省 0）、`apply_member_friend`（缺省 0）。未知字段、非法范围、direct 传入群字段均 `invalid_request`/`invalid_member`；创建后 creator 为 owner，`admin_ids` 对应成员 role=admin，其余初始成员 role=member。
- `PATCH /v1/rooms/{room_id}` 输入：必填 `expected_profile_version`；以下字段均可选、缺省不变：`name`、`announcement`、`avatar_file_id`（显式 null 清除，其他清除/空串语义按字段类型）、`introduction`、`ex`、`group_type`、`need_verification`、`look_member_info`、`apply_member_friend`。未知字段、direct 调用、非法范围、策略非法值均拒绝；只有实际变化才递增 `profile_version`，公告实际变化同时写 `announcement_updated_at/by`。
- `member_ids`/`admin_ids` 中的 target 存在性由真实 Identity 校验；事务内不调用 Identity。群创建至少 2 名 active 成员（creator + 至少 1 名其他成员），任何成员加入/邀请/接受的 active 成员总数不超过 500。

### 3.2 成员字段

`RoomMemberView`/成员对象增加：`join_source`（`legacy|create|invite|request|direct`）、`inviter_user_id`、`operator_user_id`、`group_nickname`、`member_ex`、`member_acl_version`；保留 `user_id,role,membership_epoch,join_seq,joined_at,muted_until`，并包含 `left_at`。active 列表的 `left_at` 为 null；tombstone 行只在增量接口出现。

- `group_nickname` 0–60 字符、`member_ex` 0–4096 字符；它们是群内私有/群内资料，不是 Identity 公开资料副本；空值表示无群内覆盖。展示昵称/头像的权威仍由 Identity 公开资料读取。
- 不复制 username/display_name/avatar_url/bio/密码/token/allowlist/blocker 或私聊备注。member 响应只返回 ID/成员关系字段。
- 成员列表响应顶层增加 `member_cursor`（不透明）与既有 `acl_version`；`member_cursor` 只能从完整成员快照使用。完整分页期间 `acl_version` 变化或任一页失败时丢弃已收集页并重取，不得前进进度。
- `member_ids` 响应：`{user_ids:[升序],acl_version,member_cursor}`。成员详情/批量响应只含 active 行。

**成员读响应形状（6.5）**：

- `GET /v1/rooms/{room_id}/members`：`{items:[RoomMemberView],has_more,next_cursor,acl_version,member_cursor}`；支持 `role=owner|admin|member`（非法值 `invalid_request`）；旧 `cursor` 仍按 `user_id` 升序分页，`member_cursor` 为该快照的增量起点。
- `GET /v1/rooms/{room_id}/members/{user_id}`：`RoomMemberView`（只查 active；目标无 active 行 `member_not_found`）。
- `POST /v1/rooms/{room_id}/members/batch`：body `{user_ids:[...]}`，最多 500；响应 `{items:[RoomMemberView]}`；未知/非 active ID 不进入 items，重复 ID 不产生重复行，按 `user_id` 升序；所有 ID 都属于同一群且先做成员读取权限校验。
- `GET /v1/rooms/{room_id}/member-ids`：`{user_ids:[升序],acl_version,member_cursor}`（只含 active）。
- `GET /v1/rooms/{room_id}/members/changes?cursor=&limit=`：cursor 必填且来自成员列表/IDs 快照或上一页；响应 `{items:[GroupMemberChangeView],has_more,next_cursor}`；`GroupMemberChangeView` 为 `RoomMemberView` 全字段加 `left_at`（active 行 null/tombstone 非 null）；只返回 `member_acl_version > snapshot_acl_version` 的行，按 `(member_acl_version,user_id,membership_epoch)` 升序；有下一页才返回 `next_cursor`，否则 null；cursor 绑定 room，跨 room/非法/快照 acl 高于当前均 `invalid_cursor`。
- `POST /v1/rooms/members/changes`：body `{groups:[{room_id,cursor}],limit}`，最多 50 个组、limit 为每组页大小；响应 `{groups:[{room_id,items,has_more,next_cursor}]}`；所有组先通过读取权限与 cursor 校验，任一失败整批错误且不返回部分 groups。
- `PATCH /v1/rooms/{room_id}/members/{user_id}/profile`：body `{group_nickname?,member_ex?}`（缺省或显式 null 表示不变，空串清除，长度上限 60/4096）；响应更新后的 `RoomMemberView`；仅 active 群成员本人或 active owner/admin；实际变化才递增 `rooms.acl_version` 并更新该行 `member_acl_version`，不写消息/控制/Outbox，不改变角色/禁言/来源。
- `GET /v1/rooms/{room_id}/summary`（group）：返回 `id,type,name,avatar_file_id,owner_user_id,member_count,announcement,announcement_updated_at,announcement_updated_by,introduction,ex,group_type,need_verification,look_member_info,apply_member_friend,status,profile_version,acl_version,mute_all,created_by,created_at,last_activity_at,last_seq,last_change_seq`；不含 `membership`、`last_message` 或成员资料。
- `look_member_info=1` 时，group 的普通 active 成员对成员列表/批量/IDs/成员增量均 `403 group_member_visibility_forbidden`，但本人成员详情仍可用；owner/admin 不受限；direct 房间不应用该群策略；非成员仍 `not_room_member`。
- 成员/角色/禁言/全员禁言/成员资料/转让/解散路径均在事务内同步实际递增后的 `member_acl_version`；解散使所有 active 行关闭并写新版本，但解散后不再允许成员增量读取（按 G2 活动成员访问规则）。

**6.5 实现状态（2026-12-18）**：§2.2 的成员列表（role 过滤/分页/`member_cursor`）、指定成员、批量成员、成员 ID、成员增量、批量成员增量、成员资料维护（`group_nickname/member_ex`）和 §2.1 的 `GET /v1/rooms/{room_id}/summary` 已实现；`look_member_info` 读取策略、直接房间策略边界、`group_member_visibility_forbidden` 错误、成员变化路径的 `member_acl_version` 维护已实现。新增真实 PG/Identity 用例 4 个均通过（成员读面/策略/资料/摘要、全类型成员增量、批量增量、500 成员大群分页/IDs/摘要/移除）。完整 `group_management_integration` 6.5 完成时为 14 个用例（含 6.4/6.3 回归），其中既有 2 个 message ACK/room_seq 用例仍失败，其余通过；`sync_v3_integration` 2/2；格式/编译/目标 clippy 通过。验证仍使用隔离真实 PG/Redis/NATS/Identity 栈，live 容器未重启/切换。§2.1 的 `/v1/rooms/group-ids` 与 `/v1/rooms/group-changes` 未在 6.5 实现，6.9 后续已补齐；6.6-6.9 后续已实现；6.10/6.11 后续已完成。

**6.6 实现状态（2026-12-18）**：§2.1 的邀请/成员管理端点与 §4 角色矩阵已通过真实 PG/Identity 验证：`POST /v1/rooms/{room_id}/members` 在普通成员 + `need_verification=1` 时创建/复用 pending invite 并返回 `202 + GroupJoinRequestView`，owner/admin 或模式 0/2 立即加入返回 `201 + RoomMemberView`；立即加入取消目标 pending，普通模式 1 邀请遇到已有 pending 返回现有行；好友门禁、目标 active `member_exists`、成员上限、无成员/G2 事件副作用均覆盖。角色任免、踢出、主动退出、owner 转让、解散矩阵及并发（同 ACL 并发转让、模式 1 并发邀请、转让与解散竞争）已验证；owner 转让清目标禁言且唯一 owner，解散取消 pending、关闭所有 active 行、成员快照清空且重复解散为稳定终态错误。新增真实 PG/Identity 用例 3 个均通过（邀请模式矩阵、角色/踢出/退出/转让/解散矩阵与 member snapshot、并发竞争）；完整 `group_management_integration` 17 个用例中 **15 passed/2 failed**（同一既有 message ACK/room_seq 失败），`sync_v3_integration` 2/2。验证仍使用隔离真实 PG/Redis/NATS/Identity 栈，live 容器未重启/切换。§2.1 的 `/v1/rooms/group-ids` 与 `/v1/rooms/group-changes` 当时未实现（6.9 后续已补齐）；6.7-6.9 后续已实现；6.10/6.11 后续已完成；UI 未实现。

**6.7 实现状态（2026-12-18）**：§2.2 的群内成员加好友端点已实现：body `{message?}`、active caller/target、不能是自己、普通成员受 `apply_member_friend=1` 限制返回 `403 group_member_friend_disabled`、owner/admin 豁免、复用关系链的拉黑/已有关系/反向自动接受/幂等语义，且不改变群成员/禁言/ACL/profile/Outbox/控制；一般 `POST /v1/contacts/requests` 不受群策略影响。个人禁言/解除/到期恢复、全员禁言/解除、公告与 `apply_member_friend` 策略更新和权限矩阵已通过真实发送路径验证：禁言/全员禁言成员发送返回 `muted`/`mute_all_active`，owner/admin 按当前规则豁免，拒绝无消息/序号/Outbox/控制副作用。新增真实 PG/Identity 用例 2 个均通过（个人与全员禁言/策略执行、公告与群内成员加好友）；完整 `group_management_integration` **19 passed/0 failed**，其中 6.4/6.5 的既有 2 个群用例已在 6.7 按当前最终消息契约改写过时的 room_seq/旧 ACK 断言后通过（旧版本断言不再保留）；定向 contacts 回归 2/2，`sync_v3_integration` 2/2；`cargo fmt --all -- --check`、`cargo check --workspace --locked`、目标 clippy 通过。验证仍使用 live 停止时的隔离真实 PostgreSQL/Redis/NATS/Identity 栈，未重启/切换 live。§2.1 的 `/v1/rooms/group-ids` 与 `/v1/rooms/group-changes` 当时未实现（6.9 后续已补齐）；6.8/6.9 后续已实现；6.10/6.11 后续已完成；UI 未实现。

**6.8 实现状态（2026-12-18）**：内部成员快照扩展为 `{room_id,status,acl_version,profile_version,members:[{user_id,role,membership_epoch,join_seq,muted_until}]}`，返回当前 active 成员与独立群资料版本；Realtime 内部客户端/`realtime-push`/`realtime-router` 只接受该最终形状（不再有 active 缺省字段兼容），校验 `status=active|disbanded`、`profile_version>0`、`acl_version` 门槛、成员 epoch/join 边界及 active/disbanded 成员集合一致性；旧快照缺字段、版本不足、room 不匹配、空 active/非空 disbanded、结构非法或依赖失败均驱逐缓存并 fail-closed。真实双 Gateway/Push E2E 扩展验证：群资料更新独立递增 `profile_version` 不改变 `acl_version`、移除成员后旧连接不再收到新消息、重入后产生新 epoch 并按新 ACL 恢复接收、解散后快照为空且所有旧连接不再收到消息；状态仍为 active 的成员快照驱动历史/临时消息的 `join_seq`/在线目标过滤。Realtime lib **81/81**、真实双 Gateway/Push E2E **1/1**、`group_management_integration` **19/19** 回归通过；fmt/check/clippy 通过。验证使用隔离真实 PostgreSQL/Redis/NATS/Identity 与临时隔离 Collaboration/Gateway/Push（live 未重启）；离线通知消费者服务（9.x）尚未实现，本轮只完成供其读取的版本/快照接口与 Push 权限收敛，不宣称离线通知 E2E 完成。6.10/6.11 后续已完成；UI 尚未实现。

**6.9 实现状态（2026-12-18）**：唯一最终 `/v1/sync` 当前 token 升级为 v5，响应新增 `groups`、`group_members`、`group_join_requests` 三个真实 PostgreSQL/Identity 权威页段；`groups` 返回 active 已加入群的完整群摘要与成员数，`group_members` 返回当前用户 active 群的全部 active 成员（含 `room_acl_version` 与成员 epoch/join/ACL 字段），`group_join_requests` 返回调用者可见的 pending incoming/outgoing 申请（含 `direction`）；三段各自分页、整轮全部片段完成后下一次调用开启新完整轮次，分页失败/非法 token 不返回 token、不保留旧缓存作为完成。token 仅接受当前 v5；移除了其他版本号前缀的特殊解析和旧 token reset 测试，Web `chat-validation` 的同步 token 校验同步更新为 v5。新增 `GET /v1/rooms/group-ids`（active 群 ID 升序 + 真实 snapshot cursor）与 `GET /v1/rooms/group-changes`（真实 `user_control_events` 的 group added/removed 增量、分页 cursor、无法覆盖历史返回 `reset_required` `reset_scope=group_changes`），direct 房间控制事件被过滤。真实验证：`sync_v5_integration` **5/5**（含双设备并发收敛、移除/重入新 epoch、分页失败重试与重建服务快照、`group_ids`/`group_changes` 全量/增量/过滤/历史 reset）、Collaboration lib **54/54**、完整 `group_management_integration` **19/19**、`pin_integration` **3/3**、Web `typecheck` 与定向 `chat-validation.test.mjs` 通过；协作包 scoped `fmt --check`/`cargo check`/目标 `clippy` exit 0。`stickers_integration` 运行时因隔离栈缺少 Files 服务未执行成功（本轮改动的 token 断言已编译；不作为 6.9 通过证据）。token/片段 2.4/2.5 中本人资料/设置、会话、通知接收设置等其余最终集合、Web/Electron v5 全量迁移（2.6/2.7）与 UI 仍未实现；6.10/6.11 后续已完成；无 live 切换，无 mock。
**6.10 实现状态（2026-12-18）**：新增真实端到端脚本 [group_e2e.mjs](evidence/openim-im-parity/phase6/20261218-groups-e2e/scripts/group_e2e.mjs)，在隔离真实 PostgreSQL/Redis/NATS/MinIO/Identity/Collaboration/Files/Social + 真实 `collaboration-msgtransfer`/`collaboration-msgpersist`/`realtime-push`/`realtime-gateway` 栈上完成单群全流程：owner 建群（真实群头像上传/确认）、普通成员在 `need_verification=1` 下创建 pending invite → owner 审批、申请人自助申请 → owner 审批、升 admin、禁言及 `muted` 写入拒绝、真实 WebSocket v5 建连、HTTP 发送群消息 → 真实消息主链与 Push → 客户端收到 `message.created`（`room_seq=1`）→ 历史读取持久消息、本人/群头像 Files grant 与实际文件读取、踢出/退出后 `not_room_member`、owner transfer、解散后读取/发送拒绝。数据库核对：room 最终 `status=disbanded`、`acl_version=9`、`last_seq=1`、头像文件引用已随 scope 释放；`active_members=0`；两条入群申请均为 accepted（invite 与 request）；消息 1 行、search task 1 行、room event 1 行、Outbox 8 行，其中 `file.reference.confirmed` 1 条、`file.scope.released` 1 条；Files 文件行 `purpose=room_avatar`/`state=ready`、该文件引用数 0。Push worker 计量 `events_processed=1`、`target_connections=1`、`node_publishes=1`，无 poison/retry/DLQ。完整 `group_management_integration` 回归 **20/20**（沿用任务 6.11 的当前最终源），无生产代码修改、未发现产品缺陷。验证使用此前并行的隔离 Social Moments 栈（live 未重启，未使用 mock）；隔离环境/二进制哈希/worker 日志见 [任务 6.10 REPORT](evidence/openim-im-parity/phase6/20261218-groups-e2e/REPORT.md)。
**6.11 实现状态（2026-12-18）**：新增真实 PG/Identity 负向矩阵 `group_blacklist_friend_gate_privacy_and_permission_negatives_are_real`：非好友/拉黑目标建群与邀请均返回 `friendship_required`，不创建 room/成员/control/pending 副作用；拉黑不删除既有群成员、不改变群状态/事件，仍为 active 成员的被拉黑用户按群成员/禁言/ACL 规则可写；`look_member_info=1` 时普通成员读成员列表/他人资料被 `group_member_visibility_forbidden` 拒绝、本人可读；非成员读详情/摘要/成员/成员 ID 与 room 入群申请列表被 `not_room_member` 拒绝；普通成员看不到他人 incoming 申请、不能接受申请，也不能修改群资料、任免/禁言/移除、转让或解散，全部拒绝且无 membership/request/version/event 副作用；并发 owner profile PATCH 使用同一 `expected_profile_version` 时恰好一个成功、另一个 `profile_version_conflict`，无 group 事件；非成员发送 `not_room_member` 且房间序号/事件不变。完整 `group_management_integration` **20/20**（新增负向用例 1/1；既有 19 用例覆盖群创建/邀请/申请/角色/禁言/转让/解散/移除/成员读面/并发与隐私边界）；scoped `fmt`/`fmt --check`/workspace check/目标 `clippy` exit 0。本轮只新增测试与验收覆盖，生产逻辑无修改，未发现待修缺陷。6.10 真实群 E2E 已完成；2.4/2.5 其余最终集合、Web/Electron 全量 v5 迁移、UI 与后续独立验收未实现；无 live 切换、无 mock。

### 3.3 入群申请字段

| 字段 | 约束/说明 |
|---|---|
| `id` | snowflake。 |
| `room_id`,`user_id` | 目标群与申请人/被邀请人；`user_id` 不是操作的 owner/admin。 |
| `status` | `pending|accepted|rejected|cancelled`；`pending` 时 `resolved_at` 必须为 null，终态时非 null。 |
| `message` | 0–200 字符；申请/邀请说明。 |
| `handle_message` | 0–200 字符；处理说明。 |
| `join_source` | `request`（本人申请）或 `invite`（成员邀请待审批）。 |
| `inviter_user_id` | `invite` 时必填；`request` 时 null。 |
| `handled_by` | 接受/拒绝的 owner/admin ID；系统取消可为 null。 |
| `created_at`,`resolved_at` | UTC；终态解析时间。 |
| `ex` | 0–4096 字符。 |

响应形状：

- `GroupJoinRequestListResponse`：`{items:[GroupJoinRequestView],has_more,next_cursor}`；无法一页完成时不提供伪造终点。
- `count`：`{incoming_pending: 非负整数}`。
- `POST .../join-requests`：`{outcome:"pending"|"joined"|"already_member", request: view|null, member: view|null}`；新 pending/直接加入用 201，已有 pending/already_member 用 200。
- 接受/拒绝：`{outcome:"accepted"|"rejected", request: view, member: view|null}`（接受成功 member 非 null；拒绝 member 为 null）。同动作重复返回当前终态；相反终态 `409 group_request_conflict`。
- 邀请端点：立即加入 `201` + `RoomMemberView`（沿用 G2 响应形状）；需要审批/已有 pending `202` + `GroupJoinRequestView`；目标已是 active 成员 `409 member_exists`。
- 群列表响应：`RoomListResponse` 的 group item 在现有字段外增加 §3.1 群字段；direct item 不增加群字段。
- 群 ID 集合：`{group_ids:[升序],snapshot_cursor:"不透明"}`；群变更响应：`{items:[{control_seq:string,room_id,change:"added"|"removed",acl_version,occurred_at}],has_more,next_cursor}`。

## 4. 角色-权限矩阵

`owner/admin/member` 均指**当前 active 成员**；非成员不具备任何群读取/写入权限（除按端点明确允许的本人申请/本人申请查询）。direct 房间不受群策略字段影响（且该等端点对 direct 返回 `not_group_room`）。owner/admin 固定豁免 `look_member_info`/`apply_member_friend` 的普通成员限制；不引入全局管理员绕过。

| 操作 | owner | admin | 普通 member | 非成员 | 备注/附加条件 |
|---|---|---|---|---|---|
| 建群 | 认证用户均可创建并成为 owner | — | — | — | 初始成员须为 creator 好友；至少 1 名其他成员；≤500。 |
| 读群详情/列表/摘要 | 是 | 是 | 是 | 否 | 仅 active 成员；不开放群搜索/公开预览。 |
| 改群资料/策略 | 是 | 是 | 否 | 否 | `expected_profile_version`；仅 owner/admin。 |
| 读成员列表/详情/批量/IDs/增量 | 是 | 是 | 受 `look_member_info` 限制 | 否 | 普通成员 policy=1 时，除本人成员详情外拒绝；owner/admin 始终可读。 |
| 维护群内成员资料 | 是 | 是 | 仅本人 | 否 | 仅改 `group_nickname/member_ex`；不能借机改角色/禁言/关系。 |
| 邀请 | 是 | 是 | 是 | 否 | 必须与目标当前为好友；普通成员在 `need_verification=1` 时只能创建 pending 请求。 |
| 申请入群 | — | — | — | active group 可申请 | 依 `need_verification` 审批/直接；group 非 active 拒绝。 |
| 查询 incoming 申请/计数 | 是 | 是 | 否 | 否 | 只按当前 active owner/admin 的群过滤。 |
| 查询 outgoing/自己的指定申请 | — | — | — | 本人可查本人 | 仅本人 user_id 的申请；不返回其他用户申请。 |
| 接受/拒绝入群申请 | 是 | 是 | 否 | 否 | 接受与成员加入同事务；越权无副作用。 |
| 任免 admin | 是 | 否 | 否 | 否 | 不能授予 owner；同值 no-op。 |
| 踢出 | 是（不能移除自己） | 仅普通 member | 否 | 否 | owner 不可被移除。 |
| 主动退出 | 否（须先转让/解散） | 是 | 是 | 否 | owner 退出稳定拒绝。 |
| 个人禁言/解除 | 是（可禁言 admin，不能禁言自己） | 仅普通 member | 否 | 否 | owner 不可被禁言；实际变化才增版本。 |
| 全员禁言/解除 | 是 | 否 | 否 | 否 | owner；实际变化才增版本。 |
| 转让群主 | 是 | 否 | 否 | 否 | 单事务、唯一 active owner。 |
| 解散 | 是 | 否 | 否 | 否 | 终态；不可恢复。 |
| 群内成员加好友 | 是 | 是 | 受 `apply_member_friend` 限制 | 否 | 目标须为 active 成员；一般精确用户名好友申请不受本字段影响；须保持好友门禁和拉黑隐私。 |
| 读/写群消息 | 按现有群消息矩阵 | 按现有群消息矩阵 | 按现有群消息矩阵 | 否 | 所有群操作最终仍按当前成员/角色/禁言判定，不能用缓存绕过。 |

## 5. 状态机、版本与不变量

### 5.1 群与成员

- 群：`active → disbanded`（owner，终态，不可恢复）。`disbanded` 之后所有群资料/成员/申请/消息/推送路径不得再把该群作为有效目标；已有历史按现有产品保留，仅按当前权限不可继续读取/写入。重复解散返回稳定终态错误/幂等结果，不再改状态。
- 成员：非成员可经合法邀请/申请成为 active；退出/被踢/解散使当前 `membership_epoch` 关闭（`left_at` 非空），重新加入必须产生新 `membership_epoch`、新 `join_seq` 和新默认群成员资料；旧 epoch 不复活。
- 任何 active 群必须恰好一个 active owner；owner 转让在单一事务完成，旧 owner 仍为合法成员/角色；任何路径不得产生两个 owner 或留下无 owner 的 active 群。
- 成员集合变化、角色/禁言/群内成员资料/群主转让/解散/接受入群成功均使 `rooms.acl_version` 实际递增（同一事务只递增一次）；受影响成员行的 `member_acl_version` 更新为该新值。仅有成员集合变化才沿用 G2 写既有控制/Outbox；角色/禁言/资料/转让/解散不写消息、不改变 `last_seq`/`last_activity_at`，控制/Outbox 细节按 G2 既有矩阵。

### 5.2 入群验证模式（`need_verification`）

| 值 | 自己申请 | 普通成员邀请 | owner/admin 邀请 |
|---|---|---|---|
| `0` | 创建/复用 pending，需 owner/admin 审批 | 直接加入 | 直接加入 |
| `1` | 创建/复用 pending，需 owner/admin 审批 | 创建/复用 pending invite，需 owner/admin 审批 | 直接加入 |
| `2` | 直接加入 | 直接加入 | 直接加入 |

- `0` 是创建和迁移旧群的默认值：保持 G2 普通成员邀请直接加入，同时把此前不存在的自己入群申请纳入审批；`1`/`2` 只在群策略被明确修改后生效。
- 任何模式仍需群 active、调用者/邀请者与目标合法、邀请者是目标当前好友、成员上限 ≤500，且不能绕过角色/禁言/成员状态。邀请端点在 `need_verification=1` 且邀请者为 ordinary member 时返回 202，不创建成员；立即加入返回 201。自己申请在被审批前不创建成员。
- `look_member_info=0` 时普通成员可读成员列表/详情/批量/IDs/增量；`1` 时除本人详情外拒绝（`403 group_member_visibility_forbidden`）。owner/admin 始终可读；非成员始终不可读。
- `apply_member_friend=0` 时普通成员可通过 §2.2 的群内加好友端点向 active 成员发起好友申请；`1` 时拒绝（`403 group_member_friend_disabled`）。owner/admin 不受限；该策略不改变一般 `POST /v1/contacts/requests`/好友门禁/拉黑语义。

### 5.3 入群申请与邀请审批

- 入群申请/邀请待审批的状态为 `pending`；同一 `(room_id,user_id)` 最多一条 pending（数据库部分唯一索引）。
- 新 pending 申请可来自本人 `request` 或普通成员 `invite`；若已有 pending（任何来源），返回同一条，不产生第二行/第二计数，不覆盖原来源/邀请人。
- `pending → accepted`：只由当前 active owner/admin 显式接受；同一事务内按邀请/直接加入的同一成员建立语义加入（新 epoch、新 `member_acl_version`、join_seq=room.last_seq、写成员变更控制/Outbox）。接受前后必须满足成员上限/群 active/目标非 active；失败不产生成员、不改变请求。
- `pending → rejected`：只由当前 active owner/admin 显式拒绝；不产生成员/控制事件/计数残留。
- `pending → cancelled`：系统在群解散、目标通过其他合法路径成为 active 成员、或邀请/申请已失效时同事务收敛；`handled_by` 可为 null；不得让 active 成员同时拥有 pending 申请，也不得把已取消请求算入未处理计数。用户不提供主动撤回端点。
- 重复相同动作（accept 对 accepted / reject 对 rejected）幂等返回当前终态；冲突动作返回 `409 group_request_conflict`；不重复加成员/事件/计数。并发接受/拒绝、接受/邀请/踢出竞争由群房间锁串行化，只允许一个合法终态。
- 邀请立即加入（owner/admin 或模式 0/2）时，若目标存在 pending 申请，同一事务按系统取消收敛；目标已是 active 返回 `member_exists`。普通成员在模式 1 邀请时，若目标已有 pending（任何来源），直接返回现有 pending（202），不新增；无 pending 时创建一条 `invite` 来源 pending。立即加入返回 `201 + RoomMemberView`，待审批 invite 返回 `202 + GroupJoinRequestView`。
- 申请/邀请创建、拒绝、取消、群解散不写消息、不分配 `room_seq`、不写 `room_events`、不推进 `last_seq`/`last_change_seq`、不更新 `last_activity_at`、不伪造系统通知消息；只有接受/直接加入成功等真实成员集合变化沿用既有成员控制/Outbox。待审批状态通过 HTTP 查询和唯一最终 `/v1/sync` 片段可见（§7）。

### 5.4 版本与计数

- `profile_version`：群名、公告、头像、介绍、`ex`、`group_type`、`need_verification`、`look_member_info`、`apply_member_friend` 任一**实际变化**递增（同事务一次）；no-op 不增。`expected_profile_version` 不匹配返回 `409 profile_version_conflict`。
- `acl_version`：成员集合、角色、个人/全员禁言、群主转让、解散、群内成员资料、接受入群等成员/ACL 状态实际变化递增（同事务一次）。`expected_acl_version`/`expected_epoch` 校验沿用 G2。
- `member_acl_version`：每个成员行最近一次成员/角色/禁言/成员资料变化时写入导致变化的 `acl_version`；迁移旧行回填为 `rooms.acl_version`。它只用于增量成员读取，不等于房间消息序号。
- `member_count`、申请未处理计数均基于当前真实行在事务内计算，不使用可漂移的客户端本地计数或独立缓存计数器；接受与计数必须同终态。

## 6. 事务、并发、故障与错误

- 群写操作沿用房间行锁顺序：先锁定目标 `rooms` 行；再按 `user_id`/`request_id` 升序处理成员/申请行；邀请/申请/角色/禁言/转让/解散不得与另一路径形成反向锁序。Identity 存在性/公开资料和 Files 校验在事务外完成；事务内不得调用外部网络服务。
- 接受/拒绝申请、邀请创建 pending/立即加入、直接加入、退出/踢人/解散/角色/禁言/资料更新都在同一本地 PostgreSQL 事务中复验当前角色、群 active、epoch/版本、成员状态/上限、唯一 pending/唯一 active owner 约束；提交成功后才返回结果。禁止通过“先写成员再更新请求”等可观察中间态实现；失败必须无成员/事件/版本/计数副作用。
- 目标群解散/成员已变化/请求已终态时，以稳定冲突或终态错误返回，不修旧终态、不重复加入、不泄露其他用户数据。依赖 PostgreSQL 故障返回 `503 dependency_unavailable`，游标/进度不得前进。
- 读路径使用本地事务/REPEATABLE READ 快照；成员列表/IDs/增量、群 ID/增量在页/快照失败时不能返回伪造空集合或推进 cursor。BFF/传输大小限制沿用现有 `sync_response_too_large` 语义；本契约的 HTTP 列表/增量失败不得当作空成功。

新增稳定错误（与既有 G2 错误同时保留）：`group_request_not_found`(404)、`group_request_conflict`(409)、`group_member_visibility_forbidden`(403)、`group_member_friend_disabled`(403)；邀请好友门禁沿用既有 `friendship_required`(403)；游标格式错用现有 `invalid_cursor`(400)，群增量无法覆盖历史用现有 `reset_required`(409, `reset_scope='group_changes'`)，非法参数/策略值用 `invalid_request`(400)，越权用 `forbidden`(403)，目标成员不存在用既有 `member_not_found`(404)，非群/direct 不适用的群操作沿用 `not_group_room`(409)，群不存在/解散后不可见用 `room_not_found`(404)，非成员用 `not_room_member`(403)。错误 envelope 沿用现有 `{"error":{code,message,request_id}}`，不含群主/拉黑者/资料副本/内部 SQL/服务地址。

## 7. 读取、版本与同步边界

- 群列表/详情/成员/申请读取全部走当前真实成员与申请行；不直接读取 Identity 业务表，不复制公开资料。资料展示客户端按 `user_id` 通过 Identity 公开/受权路径读取（后续 11.6 UI）。
- 内部交付快照 `GET /internal/v1/rooms/{room_id}/membership-snapshot` 的最终形状为 `{room_id,status,acl_version,profile_version,members:[{user_id,role,membership_epoch,join_seq,muted_until}]}`；`status` 为 `active|disbanded`，成员只含当前 active 行；`profile_version` 与 `acl_version` 独立，分别用于群资料/会话/离线通知与成员/消息权限版本，不能互相替代。Realtime Push/Router 只接受该最终形状：缺失 `status`/`profile_version`/成员 `membership_epoch`、active 却空成员、disbanded 却非空成员、room/版本不足或结构非法均 fail-closed，驱逐缓存后最多刷新一次、不保留旧快照；快照 `acl_version >=` 消息事件的 `room_acl_version` 才可投递，解码失败/依赖失败不得回退旧成员。
- 群成员增量使用 `member_acl_version` + `member_cursor`；群加入集合增量使用既有 `user_control_events`/`control_seq` 的 group 事件；群资料/公告变化不靠控制事件，必须通过详情/列表或唯一最终 sync 片段收敛。
- 唯一最终 `/v1/sync` v5（任务 6.9）使用不透明 HMAC token，响应页段为 `control/rooms/groups/group_members/group_join_requests/contacts/friend_requests/blocks/sticker_favorites`；`groups` 是按 `room_id` 升序的 active 已加入群完整群摘要（`RoomSummary` + `owner_user_id/member_count/announcement/introduction/ex/group_type/need_verification/look_member_info/apply_member_friend`），direct/已退出/已解散群不出现；`group_members` 是当前用户仍为 active 成员的 active 群中的全部 active 成员（按 `(room_id,user_id)` 升序，含 `room_id/room_acl_version/user_id/role/membership_epoch/join_seq/muted_until/joined_at/join_source/inviter_user_id/operator_user_id/group_nickname/member_ex/member_acl_version`）；`group_join_requests` 只含当前用户可见的 pending 申请（本人 outgoing，或本人为当前 active owner/admin 群的 incoming，含 `direction`），按申请 `id` 升序。三段均以 `{items,has_more}` 分页；一轮中对应片段分页完成前不标记 done，整轮全部片段完成后下一次请求以当前真实事实开启新一轮，后续完成轮次必须反映删除/退出/解散/重入后的当前成员与申请状态，客户端不得把旧轮次页当作完成集合。当前最终 token 之外的其他 token 不读取、不迁移；请求失败不返回 token，分页失败/非法 token/不完整覆盖不得假装完成或推进客户端进度。
- `GET /v1/rooms/group-ids` 返回当前用户 active 群 ID 升序与同一 REPEATABLE READ 快照的 `snapshot_cursor`；`GET /v1/rooms/group-changes?cursor=&limit=` 从该 snapshot 或上一页 cursor 读取真实 `user_control_events` 中的 `room.added`/`room.removed`，只返回 `rooms.type='group'` 的事件，项为 `{control_seq:string,room_id,change:"added"|"removed",acl_version,occurred_at}`；`has_more`/`next_cursor` 只在真实页完成后给出，历史无法覆盖或 cursor 越界返回 `409 reset_required`（`reset_scope='group_changes'`），不能假空或静默重置。
- 群申请/成员状态变化不新增常驻房间/群本事件的实时广播流；按设计 D9 通过真实查询与唯一最终同步收敛。接受/立即加入导致的真实成员集合变化仍使用 G2 既有控制/Outbox/Acl 版本链路，供 Router/Push fail-closed 使用。
- 消息发送/读取/推送继续按当前 active 成员、角色、禁言、群状态校验；新字段/成员资料不得放宽现有好友门禁、群内写入、黑名单/隐私、Push fail-closed 规则。最终群片段与群 ID/变更接口的回归结果记录在本 §7 与 6.9 证据中。

## 8. 迁移计划与实现（任务 6.2 的 `0010_openim_groups.sql`）

迁移必须保留现有群、成员、角色、禁言、Owner、解散/历史数据，不回填/改写消息、关系、被解散群或现有 ACL 语义；无外键、无 UUID、BIGINT snowflake ID、先备份后在本机真实 PostgreSQL 应用并验证。实现结构如下（[0010_openim_groups.sql](../../syncwave-rust/services/collaboration/migrations/0010_openim_groups.sql) 已落地并在本机开发库应用）：

**6.2 实现状态（2026-12-18）**：真实 PostgreSQL `migration_contract` **4/4**、`schema_contract` **1/1** 通过；本地开发库备份/恢复校验 `backup-and-restore.log` 通过并保留备份 `root/syncwave-backups/20261218-collaboration-0010-pre`，`_sqlx_migrations` **9→10**、索引 **45→53**、列 **148→174**、18 张既有表行数全部保持、`group_join_requests=0`、FK=0；`group_room_columns=8`、`group_member_columns=6`、`group_join_request_columns=12`、`group_join_request_checks=10`、`group_new_indexes=8`、runtime 对 `group_join_requests` 仅获 SELECT/INSERT/UPDATE；详情见 [任务 6.2 证据](evidence/openim-im-parity/phase6/20261218-groups-migration/REPORT.md)。`cargo fmt --check`/`cargo check --workspace --locked` 通过；新增测试目标在允许既有 lib lint 分类后 clippy 通过，全量 clippy 仍存在既有 message worker/service lint。无 live 重启/切换。6.3-6.9 后续已实现；6.10/6.11 后续已完成，旧 G2 代码路径在未写入新列/增量功能前仍不宣称提供本节之外的能力。

1. `rooms` 新增列：`introduction text NOT NULL DEFAULT ''`、`ex text NOT NULL DEFAULT ''`、`group_type smallint NOT NULL DEFAULT 2`、`need_verification smallint NOT NULL DEFAULT 0`、`look_member_info smallint NOT NULL DEFAULT 0`、`apply_member_friend smallint NOT NULL DEFAULT 0`、`announcement_updated_at timestamptz NULL`、`announcement_updated_by bigint NULL`。约束：介绍/扩展长度、`group_type=2`、`need_verification IN (0,1,2)`、两个策略 `IN (0,1)`、公告元数据成对 null/非 null、更新者正数、direct 组的上述群字段与公告元数据必须保持默认/null（与既有 `rooms_direct_group_fields` 并存）。现有 G2 群全部回填为默认值，旧公告元数据保持 null（无法证明操作者/时间，不伪造）。
2. `room_members` 新增列：`join_source text NOT NULL DEFAULT 'legacy'`（`legacy|create|invite|request|direct`）、`inviter_user_id bigint NULL`、`operator_user_id bigint NULL`、`group_nickname text NOT NULL DEFAULT ''`、`member_ex text NOT NULL DEFAULT ''`、`member_acl_version bigint NOT NULL DEFAULT 1`。约束长度/范围、invite 来源必须有 inviter、inviter 仅用于 `create/invite`、inviter/operator 正数；回填现有所有成员 `member_acl_version = rooms.acl_version`，其余新列为默认。
3. 新表 `group_join_requests`：`id bigint PRIMARY KEY`、`room_id bigint NOT NULL`、`user_id bigint NOT NULL`、`status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','accepted','rejected','cancelled'))`、`message text NOT NULL DEFAULT ''`、`handle_message text NOT NULL DEFAULT ''`、`join_source text NOT NULL CHECK (join_source IN ('request','invite'))`、`inviter_user_id bigint NULL`、`handled_by bigint NULL`、`created_at timestamptz NOT NULL DEFAULT now()`、`resolved_at timestamptz NULL`、`ex text NOT NULL DEFAULT ''`。约束：消息/扩展长度；`invite` 必须有 inviter、`request` 必须无 inviter；`inviter/handled_by` 正数；`pending` 时 `resolved_at IS NULL`，终态时非 null；`pending` 时 `handled_by` 为 null，`accepted/rejected` 必须有 `handled_by`。部分唯一索引 `(room_id,user_id) WHERE status='pending'`、`(room_id) WHERE status='pending'`；查询索引 `(room_id,status,created_at DESC,id DESC)`、`(user_id,created_at DESC,id DESC)`、`(room_id,user_id,created_at DESC,id DESC)`。
4. 新索引：`room_members_member_acl_version_idx` 覆盖 `(room_id,member_acl_version,user_id,membership_epoch)`（增量成员读取）；`rooms_type_activity_idx` 覆盖 `(type,last_activity_at DESC,id DESC)`（群列表按类型分页）；其余沿用 `room_members_active_owner`、活动成员唯一约束/索引和 `rooms_activity_idx`。
5. 权限：新表、现有表的 runtime 授权按现有模式授予所需 SELECT/INSERT/UPDATE（不授予 DELETE/DDL）；migrator/runtime 分权不改变；无 FK、无 UUID；新增列继承现有表权限。direct 群字段默认值由新增 CHECK 在迁移时强制；active group 恰好一个 active owner 继续由既有 0004 preflight、`room_members_active_owner` 唯一索引和现有写入路径保证，0010 不重复扫描/改写历史；迁移失败整体回滚，不自动补 owner/修改历史。
6. 现存 G2 代码在 6.3-6.6 逐步写入新列；6.5/6.6 必须确保 add_member/accept/remove/role/mute/transfer/disband/成员资料路径维护 `member_acl_version` 与响应字段；未更新前旧代码路径仍可工作（小写/默认），但 inc 增量接口在 6.5 完成前不得宣称可用。

该迁移不包含任务 6.9 的最终 sync 派生表/片段、不包含 7.x 会话字段、不包含 6.4-6.8 的 Push/会话/通知投影；后续需要时按各自阶段前向迁移，不修改本迁移。

## 9. 现有 G2 群功能需扩展项

| G2 现有能力 | 6.x 扩展 |
|---|---|
| `rooms` 群资料/状态/公告/profile_version/mute_all | 新群字段/策略/公告元数据；profile_version 覆盖全部群资料/策略；创建/更新/详情/列表响应扩展；direct 约束扩展。 |
| `room_members` owner/admin/member、epoch、join_seq、muted_until、acl_version | 新 join/inviter/operator/群内资料字段与 `member_acl_version`；成员列表/详情/批量/IDs/增量/摘要/资料维护；角色/禁言/退出/转让/解散路径保持矩阵并更新版本/状态/请求。 |
| 创建/邀请（好友门禁、500 上限、立即加入） | `admin_ids`/群字段创建；邀请按 need_verification 0/1/2 决定立即加入或 pending 申请（201/202）；邀请、直接加入、接受同事务收敛 pending。 |
| 群资料/公告更新（owner/admin、expected_profile_version） | PATCH 支持介绍/ex/类型/验证/可见性/加好友策略；公告操作者/时间；非法值/权限/no-op/版本冲突测试。 |
| 成员角色、禁言、全员禁言、转让、退出/移除、解散 | 保留 G2 矩阵与唯一终态；新增成员元数据维护、pending 申请取消、member_acl_version/增量、look/apply 策略；测试覆盖新增并发/越权/无副作用。 |
| 唯一最终 `/v1/sync` v5、控制事件、成员快照、Push | 新增群 ID/群变更/成员 ID/成员增量/批量读取；6.9 已接入 group/member/join-request 片段与 token v5 并实现 `/v1/rooms/group-ids`、`/v1/rooms/group-changes`；6.8 已扩展快照/ACL/profile 版本供 Push/会话/离线通知使用，保留 fail-closed。 |

既有 `group_management_integration` 用例作为当前最终契约的回归基线；其中两个旧群用例在 6.7 按当前最终消息契约改写/删除了过时的 room_seq、旧 ACK 和旧列表字段断言，现与当前最终契约一致；后续修改不得削弱当前最终权限/群语义断言来求通过。11.6 群管理 UI、11.13 UI 合同、11.15 打包 Electron E2E 消费本契约；唯一最终 `/v1/sync` v5 已由 6.9 接入；UI 继续使用现有 G2 页面，新端点尚未进入 renderer/IPC allowlist。

## 10. 与 OpenIM 的明确差异/限制

- 只支持 `group_type=2`（WorkingGroup）；其他 OpenIM 群类型 fail-closed，未来需新契约。
- 保留现有更严格好友门禁：初始成员/被邀请人必须与 creator/inviter 当前为好友（即使 owner/admin 邀请）；不采用 OpenIM 的宽松默认。群搜索/全站目录/公开预览不开放。
- 保留权限矩阵差异：普通成员邀请在 `need_verification=1` 时需要 owner/admin 审批；owner/admin 邀请仍按 G2 做好友门禁。`need_verification` 0/1/2 语义已在本契约冻结，默认 0 以保持 G2 邀请行为，同时申请入群需要审批。
- `look_member_info`/`apply_member_friend` 使用 OpenIM 的 0/1 策略语义，但限制对象是普通 active 成员；owner/admin 不受限，非成员无群成员读取权。公开资料不落副本，成员只提供 `user_id` 和群内 `group_nickname/member_ex`，客户端按 Identity 读公开资料。
- 申请/邀请不生成 OpenIM 风格的群申请系统消息或离线通知；状态经 HTTP 查询/唯一最终同步收敛，只有真实成员加入/移除走既有成员控制/Outbox/推送成员边界。`cancelled` 为系统收敛终态，OpenIM `GroupApplicationResponse` 无对应请求撤回 API。
- 群申请未处理计数/成员数使用事务内派生计数，不维护独立 Redis/内存/客户侧计数；`group_join_requests` 无历史裁剪策略（后续如有保留策略需新任务/迁移）。
- 不实现 OpenIM `GroupCreateCount`、统计/管理审计、搜索发现、公开群二维码/邀请链接、群系统通知消息、成员头像副本等非本阶段范围；这与 proposal 非目标和 D1 严格隐私边界一致。

## 11. 验收与后续任务边界

本任务的验收证据见 [任务 6.1 REPORT](evidence/openim-im-parity/phase6/20261218-groups-contract/REPORT.md)。6.2 迁移、6.3 资料/创建、6.4 申请、6.5 成员读面、6.6 角色/邀请/生命周期、6.7 禁言/公告/策略与群内成员加好友、6.8 成员快照/ACL/群资料版本与 Push 权限收敛、6.9 唯一最终 `/v1/sync` v5 群/成员/申请片段与 `/v1/rooms/group-ids`、`/v1/rooms/group-changes` 已实现并通过记录证据（6.9 见 [任务 6.9 REPORT](evidence/openim-im-parity/phase6/20261218-groups-sync/REPORT.md)）；6.10 真实群端到端与 6.11 权限/隐私/并发负向测试已实现并通过记录证据（6.10 见 [任务 6.10 REPORT](evidence/openim-im-parity/phase6/20261218-groups-e2e/REPORT.md)，6.11 见 [任务 6.11 REPORT](evidence/openim-im-parity/phase6/20261218-groups-negative/REPORT.md)）；群 UI 仍按 [群组验收计划](openim-groups-acceptance-plan.md) 计划，尚未实现/未执行，不能在本契约或 UI 文档中写成完成。

6.9 已提供唯一最终 `/v1/sync` v5 token 核心与群/成员/申请片段；任务 2.4/2.5 的其余最终集合（本人资料/设置、会话、通知接收设置等）与 Web/Electron 全量 v5 迁移仍待对应任务完成；5.7 真实 Gateway 双设备/节点切换/失败/撤销验收已完成。所有实现必须继续遵守不提交/推送/归档/部署、不重启 live、不使用 mock/内存替身的要求。
