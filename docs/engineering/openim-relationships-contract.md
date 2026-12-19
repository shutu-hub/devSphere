# 同频关系链契约（openim-relationships，任务 5.1 冻结）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；对应任务：[openim-im-parity tasks](../../openspec/changes/openim-im-parity/tasks.md) 5.1。状态：**设计/端点/权限/迁移计划冻结；任务 5.2-5.8 已有实现/验收证据（见 §7.1 状态）；5.7 真实 Gateway 双设备/节点切换/失败/撤销验收已完成，本文不是最终验收通过声明**。

关联：[关系链规格](../../openspec/changes/openim-im-parity/specs/openim-relationships/spec.md)、[关系链验收计划](openim-relationships-acceptance-plan.md)、[关系链前端数据契约](openim-relationships-frontend-data-contract.md)、[Identity 契约](openim-identity-contract.md)、[WS v5/sync 边界](openim-ws-v5-protocol-contract.md)、[G2 联系人/群验收计划](g2-contacts-groups-acceptance-plan.md)、[G2 联系人/群 UI 合同](contacts-groups-ui-design-contract.md)、[程序计划](../refactor/openim-im-parity-program.md)、[证据索引](evidence/openim-im-parity/README.md)。

## 1. 范围、owner 与基线

- **owner**：Collaboration 唯一拥有 `friend_requests`、`friendships`、`contact_remarks`、`user_blocks` 和后续 `relationship_changes`/`relationship_versions`。Identity 唯一拥有用户、凭据、公开资料、平台管理员 allowlist；其他服务不保存关系或用户资料的可写副本。Realtime 不拥有关系数据，不直连 Collaboration/Identity 数据库。
- **当前基线（2026-12-18 冻结前）**：Collaboration 迁移到 `0008`；关系写端点已有发送/接受/拒绝/取消申请、设置/清除私有备注、对称解除好友、拉黑/解除拉黑；当前代码还没有关系 HTTP 列表/计数/指定查询、`isFriend`、好友/黑名单 ID 或增量集合、批量导入/更新接口。`/v1/sync` 当时 token 为 **v4**，同步只枚举当前 pending 申请（`friend_requests` 不返回历史终态），联系人/黑名单为完整枚举；6.9 后当前 token 为 **v5**，关系片段继续为 `contacts`/`friend_requests`/`blocks` 完整枚举。
- **本轮冻结范围**：关系链公开 HTTP 端点、字段、权限、隐私、请求/好友/备注/黑名单状态机、并发/幂等、查询分页、增量游标、迁移计划、`/v1/sync` v5 的 capability 交接边界、前端入口和详细验收计划。
- **不在 5.1 范围**：不新增/修改数据库迁移（5.2）、不实现关系端点（5.3-5.6）、不修改 `/v1/sync` v5（2.4/2.5/5.7）、不实现 UI（11.5/11.7/11.15）、不操作 live 服务、不提交/推送/归档/生产部署。
- **权限与隐私底线**：保留 G2 的精确用户名加好友、好友门禁、黑名单不反显、单聊历史保留语义。任何比 G2 更宽松的语义必须显式记录为差异并等待用户确认；本冻结不引入普通用户绕过好友申请直接加好友的路径。
- **跨服务资料**：关系端点只返回稳定用户 ID、关系私有字段和时间戳；昵称/头像/公开资料由客户端或服务通过 Identity 受权接口读取。Identity 不可用不能把关系查询伪装成空集合，写入也不能产生半条关系。

## 2. OpenIM 映射、G2 差异与冻结决定

### 2.1 OpenIM RPC 映射

| OpenIM relation 入口 | Syncwave 冻结入口 | 本任务决定 |
|---|---|---|
| `ApplyToAddFriend` | `POST /v1/contacts/requests` | 保留现有发送行为与响应；同方向 pending 幂等；反向 pending 自动收敛为好友；请求 ID 不复用。 |
| `RespondFriendApply` | `POST /v1/contacts/requests/{request_id}/accept`、`/reject` | 目标用户才能接受/拒绝；条件更新与好友/备注/黑名单原子提交。 |
| 取消申请（已有能力） | `POST /v1/contacts/requests/{request_id}/cancel` | 仅发起者可取消；继承现有一致性语义。 |
| `GetPaginationFriendsApplyTo` / `From` | `GET /v1/contacts/requests`（`direction=incoming|outgoing`） | 新增分页、方向、状态、指定对端过滤；本人可见。 |
| `GetDesignatedFriendsApply` | `GET /v1/contacts/requests/{request_id}` / `peer_user_id` 过滤 | 新增设计；仅申请双方可见。 |
| `GetSelfUnhandledApplyCount` | `GET /v1/contacts/requests/count` | 只返回本人收到的 pending 数；不暴露他人计数。 |
| `GetPaginationFriends` | `GET /v1/contacts` | 新增本人好友分页；返回 ID/备注/好友创建时间，不返回公开资料副本。 |
| `GetDesignatedFriends` | `GET /v1/contacts/{user_id}` | 仅当前好友可见；不是好友返回稳定 `404 contact_not_found`。 |
| `GetFriendIDs` / `GetFullFriendUserIDs` | `GET /v1/contacts/ids` | 返回本人当前全部好友 ID 与快照游标；不可分页枚举他人关系。 |
| `IsFriend` | `GET /v1/contacts/{user_id}/is-friend` | 仅返回当前调用者的布尔关系；不返回对方视角或拉黑状态。 |
| `SetFriendRemark` | `PATCH /v1/contacts/{user_id}` | 保留现有单用户备注设置语义；备注是 owner 私有，不写 Identity。 |
| `DeleteFriend` | `DELETE /v1/contacts/{user_id}` | 保留 G2 对称删除好友、清理双方备注、保留房间/消息/群成员。 |
| `ImportFriends` | `POST /v1/contacts/import` | **仅平台管理员**，且只能批量导入调用者自己的好友；不提供普通用户绕过申请直接加好友。 |
| `UpdateFriends` | `PATCH /v1/contacts` | 仅批量更新调用者自己当前好友的私有备注；逐行校验与结果。 |
| `GetIncrementalFriends` | `GET /v1/contacts/changes` | 新增按 owner 的不可变变更日志，支持删除；用 `change_seq` 游标。 |
| `GetIncrementalBlacks` | `GET /v1/contacts/blocks/changes` | 新增按 owner 的黑名单变更日志；删除必须可见。 |
| `AddBlack` / `RemoveBlack` | `PUT /v1/contacts/blocks/{user_id}` / `DELETE /v1/contacts/blocks/{user_id}` | 保留 G2 原子清理关系语义；解除拉黑不恢复好友。 |
| `GetPaginationBlacks` / `GetSpecifiedBlacks` | `GET /v1/contacts/blocks`、`GET /v1/contacts/blocks/ids`、`GET /v1/contacts/blocks/{user_id}` | 仅 owner 可见；被拉黑方不能读取或推断。 |

### 2.2 G2 与 OpenIM 的已冻结差异

| 主题 | G2 现状/历史合同 | OpenIM 基线 | 本次冻结（openim-relationships 规格） |
|---|---|---|---|
| 好友事实形态 | 无序对称对 `friendships(user_low,user_high)` | 方向化 `owner→friend` 行 | 保留对称对；公开写入与查询仍以调用者为边界。 |
| 反向待处理申请 | 新发送遇到反向 pending 自动接受并成为好友 | 可同时保留两侧 pending，处理一侧时另一侧也被接受 | 保留 G2 自动收敛；不产生两条 pending 或半条好友。 |
| 请求 ID | 每次新申请插入新雪花 ID；终态行保留 | 同方向 `(from,to)` 复用请求记录 | 保留独立性；旧请求 ID 不得指向新申请。 |
| 好友门禁/群邀请 | 新建单聊、新消息、群创建/邀请要求当前好友；解除后新消息拒绝、历史仍可读 | 单聊好友校验可配置且默认关闭；群邀请不校验好友 | 保留 G2 更严格产品规则，不在本能力放宽。 |
| 拉黑联动 | 拉黑在同一事务解除好友、清双方备注、终结 pending；解除拉黑不恢复关系 | `AddBlack` 只新增黑名单，不删好友 | 保留 G2 原子语义与不反显隐私。 |
| 公开资料 | 关系响应只存 ID 与私有字段，展示经 Identity 读取 | 由 user RPC/缓存组装展示资料 | 保留无资料副本原则；不把 profile 写入关系表或响应。 |
| 增量好友/黑名单 | G2 只做完整同步枚举；6.9 后 `/v1/sync` 为 v5 | 好友/黑名单有版本/变更日志 | 冻结独立 `relationship_changes` 与 HTTP 增量端点；`/v1/sync` v5 载体由 6.9 提供，5.7 关系片段验收已完成；REL-PERF-03 规模/2MiB 仍归 12.4。 |
| `ImportFriends` 授权 | G2 无批量导入 | admin-only，可为指定 owner 导入 | 本项目冻结为**平台管理员且只能操作本人关系**；不能以普通用户自助导入绕过好友申请；需要 Identity 提供平台管理员内部校验（见 §6）。 |
| `UpdateFriends` 字段 | G2 仅 owner 私有备注 | `isPinned`/`remark`/`ex` | 本能力只冻结 `remark`（0..60，空串清除；批量接口同值应用到列表）；`isPinned`/`ex` 未纳入本次 enablement，列为有意识差异。 |
| 请求扩展字段 | `message`、status、timestamps | `req.ex`、`handleMsg` 等 | 本能力不增加请求扩展字段；如要引入须另行冻结请求字段、迁移与隐私/长度规则。 |
| 状态/资料一致性 | 既有 G2 规则与单聊门禁 | RPC 组件化 | 保持当前 owner/事务边界，不引入跨服务关系写。 |
| 查询面 | 只有 `/v1/sync` 完整枚举和写端点 | 分页/指定/`isFriend`/ID 等 RPC | 新增 HTTP 查询面；界面仍按 §8 的 G2 Surface 使用，具体 UI 迁移由 11.5 负责。 |

## 3. 状态机与不变量

### 3.1 好友申请

- 状态：`pending → accepted | rejected | cancelled`；终态不可回退；所有终态保留原行和 `resolved_at`。
- 发送申请：调用者必须是 `requester_id`；目标必须是真实用户且不等于自己；`message` 为 0..200 个 Unicode 字符。若双方任一方向存在黑名单，返回通用 `403 friend_request_unavailable` 且不改变任何关系。已是好友返回 `200 outcome=already_friends`；同方向 pending 返回该请求且不创建新行；反向 pending 在同一事务中改为 `accepted`、建立对称好友并写入变更日志，返回 `outcome=accepted`；否则插入新 pending，返回 `201 outcome=pending`。
- 处理申请：只有目标用户可接受/拒绝，只有发起者可取消；他人或不存在请求均返回 `404 contact_request_not_found`，不能借状态码推断他人请求。重复同终态幂等成功；不同终态冲突 `409 contact_request_conflict`。接受时若存在任一方向拉黑，整次失败 `403 friend_request_unavailable`，状态与好友关系均不改变。
- 好友关系存在时不允许新增该对 pending；导入好友（管理员）若建立好友，必须将同一无序对的 pending 申请收敛为 `accepted`，不能留下“已好友但仍有 pending”的不一致状态；该收敛与好友变更在同一事务完成。

### 3.2 好友关系、备注与黑名单

| 操作 | friendships | contact_remarks | user_blocks | pending requests | 变更日志 |
|---|---|---|---|---|---|
| 接受/反向收敛为好友 | 插入对称 unordered pair | 不改 | 不改（若拉黑则失败） | 对应 pending 改 accepted | 两位 owner 各一条 friend insert（仅实际新建时） |
| 设置/清除备注 | 必须当前好友 | 只改 `(owner,friend)`；空串删除 | 不改 | 不改 | 仅 owner 一条 friend update（仅实际值变化时） |
| 解除好友 | 对称删除 | 删除双方备注 | 不改 | 不改 | 两位 owner 各一条 friend delete |
| 拉黑 | 若存在则对称删除 | 删除双方备注 | owner 插入 block | 同一无序对 pending 按既有规则终结：阻断者为 requester 则 cancelled，否则 rejected（以当前调用者为 owner 判定） | owner 一条 block insert；若有好友则双方 owner 各一条 friend delete |
| 解除拉黑 | 不恢复 | 不恢复 | 只删 owner block | 不改 | owner 一条 block delete |
| 批量导入（管理员、本人关系） | 为不存在的有效对建好友；已是好友幂等 | 不改 | 不修改；任一方向已有 block 则该行 error | 对之间 pending 收敛为 accepted | 仅对实际新建好友的两位 owner 各一条 friend insert |
| 批量更新备注（本人关系） | 必须当前好友 | 按统一 `remark` 值设置/清除 | 不改 | 不改 | 仅实际变化的 owner 各一条 friend update |

- 解除好友/拉黑只影响关系事实；不得删除既有 `rooms`/`room_pairs`/`room_members`、消息、历史、共同群或它们的权限事实。既有 direct 房间历史仍可读取，新 `client_msg_id` 按好友门禁拒绝且在写入前无消息/序号/Outbox 副作用；重新成为好友后恢复新发送能力。
- `user_blocks` 是方向表；`A` 拉黑 `B` 后 `A` 可查询自己的 block 行，`B` 不能查询 `A` 的黑名单，也不能从公开资料/查询响应得知 blocker 身份。`B` 对 `A` 的申请/接受只会得到通用 `friend_request_unavailable`，不产生副作用。
- 私有备注仅 owner 可见；备注长度 0..60 字符，空串表示清除。未成为好友或存在黑名单时不能设置备注（`403 friendship_required`）。解除好友或拉黑必须同时删除双方备注。
- 黑名单列表/指定查询只返回 owner 自己的 `user_id` 与 `created_at`，不返回被拉黑方视角。

## 4. API 通用规则

- 所有公开关系端点都要求真实有效 access session（Identity 内部 `sessions/verify`）；已撤销/过期/伪造 token 按现有统一认证返回 `401 unauthorized`。service token 不能代替用户访问公开关系端点；没有新增内部关系读取接口。
- JSON：未知字段、错误类型、缺必填字段拒绝；实体 ID 是正 63 位十进制字符串（JSON 路径同一规则）；时间戳为 RFC 3339 UTC；`limit` 为整数 1..100，省略默认 50；所有列表响应带 `items`、`has_more`，并在有下一页时带 `next_cursor`（增量日志规则见 §4.2）。
- 查询参数不接受未知字段；非法 ID/重复/空筛选按 `400 invalid_request`；非法/篡改分页游标按 `400 invalid_cursor`。分页失败、服务依赖失败不得返回伪空集合或清除已有关系的隐式含义。
- 业务错误继续使用统一 `{"error":{"code","message","request_id"}}`；不返回 token、密码哈希、内部 URL、allowlist、其他用户资料或数据库细节。所有查询/修改以认证用户为边界，不提供 `owner_user_id`/任意用户参数越权读取他人关系。

### 4.1 写端点（保留并固定 G2 语义）

| 方法与路径 | 请求/行为 | 成功响应 | 主要错误 |
|---|---|---|---|
| `POST /v1/contacts/requests` | `{"target_id":id,"message"?:str}`；见 §3.1 | `201` 新建 pending 或 `200` `already_friends`/`pending`/`accepted`；`{outcome,request?}` | 400 invalid_request；403 friend_request_unavailable；404 user_not_found；503 dependency_unavailable |
| `POST /v1/contacts/requests/{request_id}/accept` | 仅目标用户；接受并建好友 | `200 {"request":FriendRequestView,"friendship_created":bool}` | 400；403 forbidden/friend_request_unavailable；404 contact_request_not_found；409 contact_request_conflict |
| `POST /v1/contacts/requests/{request_id}/reject` | 仅目标用户 | `200 {"request":FriendRequestView}` | 同上（不含 friendship_created） |
| `POST /v1/contacts/requests/{request_id}/cancel` | 仅发起者 | `200 {"request":FriendRequestView}` | 同上 |
| `PATCH /v1/contacts/{user_id}` | `{"remark":str}`；0..60 字符，空串清除；必须当前好友 | `200 {"user_id":id,"remark":str\|null}` | 400；403 friendship_required（非好友/被拉黑通用，不泄漏 block 状态） |
| `DELETE /v1/contacts/{user_id}` | 对称解除好友并清双方备注；幂等；保留房间/消息/群 | `204` | 400 |
| `PUT /v1/contacts/blocks/{user_id}` | 目标真实存在且非自己；插入 block 并原子清理关系；重复幂等 | `204` | 400；404 user_not_found；503 dependency_unavailable |
| `DELETE /v1/contacts/blocks/{user_id}` | 删除 owner 的 block；幂等；不恢复好友 | `204` | 400 |

写端点必须沿用 G2 已有成功状态/幂等语义；`/v1/contacts/{user_id}` 的备注接口不接受空 body、未知字段或 `null` 备注。`user_id` 不存在于关系时采用稳定不泄漏结果，不因拉黑状态改变错误分类。

### 4.2 新增查询端点

| 方法与路径 | 认证/范围 | 请求/筛选与响应 | 主要错误 |
|---|---|---|---|
| `GET /v1/contacts/requests` | 本人 | 必填 `direction=incoming|outgoing`；可选 `status=pending|accepted|rejected|cancelled`（省略表示全部）、`peer_user_id`、`cursor`、`limit`。按 `created_at DESC,id DESC`；响应 `{items:[FriendRequestView],has_more,next_cursor}`；只含本人收/发范围。 | 400 invalid_request；400 invalid_cursor；401 |
| `GET /v1/contacts/requests/count` | 本人 | 无查询参数；`{"incoming_pending":n}`，只统计当前调用者收到的 `status=pending`。 | 400；401 |
| `GET /v1/contacts/requests/{request_id}` | requester 或 target | `{"request":FriendRequestView}`；其他人/不存在统一 `404 contact_request_not_found`。 | 400；401；404 |
| `GET /v1/contacts` | 本人 | `cursor`（分页游标）、`limit`；响应 `{items:[FriendView],has_more,next_cursor}`；按 `created_at DESC,user_id DESC`；仅当前好友。 | 400/400 invalid_cursor；401 |
| `GET /v1/contacts/ids` | 本人 | `{"friend_ids":[id...],"snapshot_cursor":"<change_seq>"}`；ID 升序；与快照游标同一 REPEATABLE READ 读快照。 | 401；依赖故障 503 |
| `GET /v1/contacts/changes` | 本人 | `cursor`（十进制 change_seq，省略/0 表示从 0 起）、`limit`；响应 `{items:[FriendChange],has_more,next_cursor}`；只含本人 owner 日志。 | 400 invalid_request/invalid_cursor；401 |
| `GET /v1/contacts/{user_id}` | 本人好友 | 返回 `FriendView`；非好友（含被拉黑/已解除）统一 `404 contact_not_found`；不调用 Identity 暴露存在性。 | 400；401；404 |
| `GET /v1/contacts/{user_id}/is-friend` | 本人 | 无其他参数；`{"is_friend":bool}`；仅反映当前调用者与目标当前是否好友，不返回 block 状态。 | 400；401 |
| `GET /v1/contacts/blocks` | 本人 | `cursor`、`limit`；响应 `{items:[BlockView],has_more,next_cursor}`；按 `created_at DESC,user_id DESC`；仅 owner 的 block。 | 400/400 invalid_cursor；401 |
| `GET /v1/contacts/blocks/ids` | 本人 | `{"blocked_user_ids":[id...],"snapshot_cursor":"<change_seq>"}`；ID 升序；同一读快照。 | 401；依赖故障 503 |
| `GET /v1/contacts/blocks/changes` | 本人 | `cursor`、`limit`；`{items:[BlockChange],has_more,next_cursor}`；只含 owner 的 block 日志。 | 400/400 invalid_cursor；401 |
| `GET /v1/contacts/blocks/{user_id}` | 本人 | 返回 `BlockView`；不存在于本人黑名单 `404 block_not_found`；反查他人黑名单不可用。 | 400；401；404 |

### 4.3 批量端点

| 方法与路径 | 授权 | 请求/行为 | 响应/错误 |
|---|---|---|---|
| `POST /v1/contacts/import` | **平台管理员（仅本人关系）**；普通用户 `403 forbidden`；未认证 401 | 精确 `{"user_ids":[...]}`，唯一 1..100；不接受 `owner_user_id`、备注或未知字段。先通过 Identity 校验真实用户/平台管理员；每个有效非好友创建对称好友并把该对 pending 收敛为 accepted；已好友幂等；任一方向 block 的行失败；逐行校验，合法行在一次事务中生效，非法行不破坏其他合法行。 | `200 {"results":[{"user_id":id,"outcome":"created|already_friends|error","code":null|string}]}`（顺序同输入）；400 输入；403；503 Identity 不可用（无任何写入） |
| `PATCH /v1/contacts` | 本人 | 精确 `{"user_ids":[...],"remark":str}`；唯一 1..100；`remark` 0..60 字符，空串清除；只允许当前好友；同值更新不产生虚假事件；合法行在一次事务中生效。 | `200 {"results":[{"user_id":id,"outcome":"updated|unchanged|error","code":null|string}]}`；400；401；503；行错误码遵循稳定错误集 |

- 批量导入的**平台管理员判定必须由 Identity 权威提供**（仅可用平台管理员 allowlist，不能用 `app_manager_level` 代替；不得在 Collaboration 复制 allowlist，也不接受客户端自称管理员）。5.5 已落地并测试 Identity `POST /internal/v1/auth/platform-admin/verify`（仅 Collaboration caller；见 [Identity 契约](openim-identity-contract.md) §3.7），Collaboration 只提交已认证会话的真实 `user_id` 并仅接受布尔结果；在身份依赖或该内部校验不可用时导入端点整体 503 且无关系写入，不降级为普通用户自助导入。
- 批量请求的 envelope 非法（未知字段、重复 ID、数量 0/>100、类型错误）在写前整体拒绝；行错误（不存在、黑名单、非好友）只影响对应行并在 `results` 返回，HTTP 200 不表示所有行成功；调用者必须检查每行结果。数据库故障/Identity 依赖不可用必须整体失败且无部分提交。
- 批量更新/导入对行的处理顺序与结果返回顺序固定为输入顺序；事务中的写入和锁按用户/无序对排序执行以避免死锁（§6）。
- 由于导入可以直接建立好友，本冻结点明确：它不是普通用户的“关注/添加”入口，普通用户仍只能发送好友申请；管理员导入也仅作用于其本人关系，不为其他 owner 代写。如要允许管理员替其他用户导入，需要未来变更同时冻结 owner 参数、授权与审计。

### 4.4 字段形状

```json
FriendRequestView = {
  "id": "SnowflakeId",
  "requester_id": "SnowflakeId",
  "target_id": "SnowflakeId",
  "message": "string (0..200 chars)",
  "status": "pending|accepted|rejected|cancelled",
  "created_at": "RFC3339 UTC",
  "resolved_at": "RFC3339 UTC|null"
}
FriendView = { "user_id": "SnowflakeId", "remark": "string|null", "created_at": "RFC3339 UTC" }
BlockView = { "user_id": "SnowflakeId", "created_at": "RFC3339 UTC" }
FriendChange = {
  "change_seq": "decimal string",
  "user_id": "SnowflakeId",
  "change": "insert|update|delete",
  "remark": "string|null",
  "created_at": "RFC3339 UTC",
  "occurred_at": "RFC3339 UTC"
}
BlockChange = {
  "change_seq": "decimal string",
  "user_id": "SnowflakeId",
  "change": "insert|delete",
  "created_at": "RFC3339 UTC",
  "occurred_at": "RFC3339 UTC"
}
```

- `FriendChange.remark` 是事件对应的本人备注快照（删除事件为 `null`）；`FriendChange.created_at` 是好友关系的创建时间（删除事件为被删除关系的创建时间）。`BlockChange.created_at` 是被拉黑关系/事件的 block 创建时间。`occurred_at` 是变更日志写入时间。
- 所有响应不返回公开资料副本；客户端用 `user_id` 经 Identity 公开接口读取最新用户资料。好友/黑名单 ID 的稳定顺序为升序；分页数据以各自端点指定的排序为准。
- `GET /v1/contacts/ids` 与 `GET /v1/contacts/blocks/ids` 返回的 `snapshot_cursor` 是该 owner 在读快照中的 `relationship_versions.change_seq`（没有记录时为 `"0"`）。客户端从该游标调用 `/changes` 可无漏接增量；删除好友/解除拉黑后重新读取全集也能得到当前状态。

### 4.5 分页/游标规则

- 普通分页列表（`requests`、`contacts`、`blocks`）的 `cursor` 是不透明字符串：`hex("<unix_micros>:<id>")`；非法十六进制、非法十进制/时间、越界或非正 ID 返回 `400 invalid_cursor`。列表按各自排序的降序/ID 顺序使用严格的上一页尾元素 keyset；`has_more=false` 时 `next_cursor=null`。
- `limit` 越界/非整数/`0` 返回 `400 invalid_request`。不接受 `offset`、任意排序参数或未知查询字段。
- 增量变更端点（`/changes`）使用 `cursor=<change_seq>`（十进制字符串；省略等价 `"0"`）；仅返回 `> cursor` 的不可变日志，按 `change_seq ASC`；返回非空 items 时 `next_cursor` 是最后一个 `change_seq`（即使 `has_more=false`，便于安全续读），无 items 时为 `null`。客户端不得把 `has_more=true` 的页当成完整集合；完整快照与增量交接以 `/ids` 的 `snapshot_cursor` 为准。
- `GET /v1/contacts/{user_id}` 与 `/is-friend` 不接受分页参数；指定好友/block 的查询不会暴露其是否存在或是否被其他用户拉黑。

## 5. 权限与隐私矩阵

| 端点组 | 未认证 | 普通调用者本人 | 其他普通用户 | 服务 token | 平台管理员 |
|---|---|---|---|---|---|
| `GET /v1/contacts/requests*`、`GET /v1/contacts/requests/count` | 401 | 只读本人收/发/计数；指定请求只限双方 | 404/不可见 | 不能作为用户访问（401） | 不因管理员身份自动读他人请求；仅本人或管理路径另行冻结 |
| `POST /v1/contacts/requests*` | 401 | 发送/处理/取消自己的请求；目标/发起者矩阵 | 404/403，不推断他人请求 | 不可用 | 无额外关系权限 |
| `GET /v1/contacts*`、`/ids`、`/changes`、`/is-friend` | 401 | 只读本人好友/增量 | 不能读他人关系；`is-friend` 仅反映调用者自身关系 | 不可用 | 无额外关系读取权限 |
| `PATCH/DELETE /v1/contacts/{user_id}` | 401 | 仅自己的备注/好友解除；必须满足好友条件 | 不作用于他人关系 | 不可用 | 无额外关系写入权限 |
| `/v1/contacts/blocks*`（方法见 §4.1/§4.2） | 401 | 只读/修改本人的 block；被拉黑方无读取路径 | 不可读取/推断 blocker | 不可用 | 无额外关系权限 |
| `POST /v1/contacts/import` | 401 | 403 forbidden | 403 forbidden | 不可用 | 仅平台管理员、仅本人关系；需通过 Identity allowlist 校验 |
| `PATCH /v1/contacts`（批量备注） | 401 | 允许；仅自己当前好友 | 不能修改他人关系 | 不可用 | 不因管理员身份扩大范围 |

- 关系写入/读取必须以实际 access session 的用户 ID 为唯一目标范围；路径/body/查询里不接受 owner 覆盖。服务端不信任 `X-User-Id`、`X-Syncwave-Service` 或客户端声明的角色。
- **私隐不反显**：`friend_request_unavailable` 对“本人拉黑对方”和“被对方拉黑”使用同一个通用错误；黑名单读取仅 owner；不回显 blocker、block 原因、管理员信息和内部诊断。被拉黑方仍必须看到自己既有房间历史的只读结果，而不是伪空。
- **关系变更日志**：只向对应 owner 暴露事件；`A` 拉黑 `B` 时 `B` 只从其好友集合看到 friendship 被删除（friend delete 事件），不收到 `A` 的 block 事件。日志不携带对方资料、block 原因或操作者以外的信息。
- **撤销身份**：会话撤销后的 access token 在任何关系读取/写入/分页/增量请求上立即 401；不能继续用旧缓存游标读取关系。已建立好友关系、历史房间和消息不因撤销自动删除。
- **管理员边界**：平台管理员来自 Identity `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` allowlist，不从 `app_manager_level` 推导；本能力不赋予管理员读取或修改他人联系人的通用能力。5.5 的跨服务管理员校验已由 Identity 窄内部接口提供并验证，不能绕开该接口或复用客户端自报角色。

## 6. 事务、并发与幂等

- 所有多事实写操作（申请接受/反向收敛、拉黑、解除好友、备注、批量操作）在一个 PostgreSQL 事务中完成；先获取既有无序对 advisory lock `contacts:<low>:<high>`（或按 §6.2 的批量既定顺序），再做条件更新/插入，最后写日志并提交。身份存在性/黑名单检查使用真实 Identity HTTP 内部调用，均在本地事务写后提交；Identity 调用失败不回滚为成功，不产生半状态。
- 申请终态使用条件更新 `WHERE id=$1 AND status='pending'`；同终态重复操作幂等，冲突终态返回 409；并发接受/拒绝/取消/反向申请至多一个合法终态。好友/黑名单写入用唯一/主键约束兜底，备注只更新 `(owner,friend)`。
- **owner 级变更序列**：每个受影响的 owner 在 `relationship_versions` 有单调 `change_seq`；关系状态和 `relationship_changes` 在同一事务写入。写入前按 owner ID 升序锁定/upsert 版本行（先锁版本行再改关系或按固定顺序锁 pair/owner；具体锁序在 5.2 实现前冻结为“先按 pair 锁、再按 owner ID 升序锁版本行”，批量为避免死锁按 owner 升序排序后逐对处理）。任何实际关系变化都使对应 owner 的版本递增；幂等/同值操作不产生新事件和版本。
- `/contacts/ids` 与 `/blocks/ids` 在 `REPEATABLE READ READ ONLY` 快照中同时读关系与 owner 版本，返回 `snapshot_cursor`；读取到的关系状态与 `change_seq` 一致，后续 `/changes` 从快照游标继续不漏接。由于 owner 版本写入串行化且与关系写入同事务，不会出现“看到新关系但游标未覆盖”或反之的提交顺序空洞。
- 批量导入/更新的结果按输入顺序返回，但事务内按用户 ID/无序对排序加锁和写入；任一行 envelope 级非法在写前整次 400；行级非法不影响其他合法行的既定语义；数据库/Identity 级失败整次回滚且 503/5xx，不得把部分行报告为成功。
- 变更日志不可更新/删除；游标只允许前进。没有新建第二套实时广播；客户端通过查询/`/v1/sync` v5（5.7/2.4）收敛。若未来引入日志保留/裁剪，必须同时引入显式 `reset_required`/完整刷新语义，不得静默丢删除事件。

## 7. 迁移计划（任务 5.2，前向）

### 7.1 迁移边界

- 目标迁移：Collaboration **0009** `0009_relationship_changes.sql`（任务 5.2 已实现并在本地开发库应用）；只做前向扩展，不修改 0001-0008、不修改 Identity/Files/Realtime 迁移，不新增外键。
- 保留现有 `friend_requests`、`friendships`、`contact_remarks`、`user_blocks` 数据与语义；不重写已有好友/申请/拉黑行；不删除/重建历史房间、消息、群成员。新增变更日志对历史数据不回填；已有关系由完整快照提供，owner 版本从未写入视为 `0`。
- 申请字段 `message/status/created_at/resolved_at`、好友/备注/黑名单现有字段已足以承接本契约；**不新增** `is_pinned`、`ex`、`handleMsg` 等字段（见 §2.2）。5.2 只新增下列表/索引和 runtime 授权。
- 实施顺序：先完成迁移与真实 PG 迁移回归（5.2）→ 在 5.3-5.5 的所有关系写路径同步写版本/日志并完成对应接口 → 5.7 才接入 `/v1/sync` v5。迁移代码上线前不得让 `/changes` 或增量游标对外运行，以避免“有表无写入”的半功能。

**5.2 实现状态（2026-12-18）**：0009 已落地并通过真实 PostgreSQL 迁移/升级/约束/权限/无外键测试；新表为空的 owner 版本表和变更日志，没有历史回填，旧好友/申请/备注/黑名单及房间、成员、消息行保持原值。5.7 的 `/v1/sync` v5 接入仍未实现；5.5 批量端点与 5.6 黑名单读面/日志已在后续完成。

**5.3 实现状态（2026-12-18）**：`GET /v1/contacts/requests`、`GET /v1/contacts/requests/count`、`GET /v1/contacts/requests/{request_id}` 与既有发送/接受/拒绝/取消已按 §3.1/§4.2 实现；申请查询只限本人范围/双方，分页游标、状态/方向/对端筛选、计数和错误语义已测试。接受与反向收敛实际新建好友时，为两位 owner 各写一条 `friend insert`（owner 版本递增）；拒绝/取消不写关系变更日志。5.5 批量导入/更新、5.6 黑名单日志/读面与 5.7 真实 Gateway 同步验收已在后续完成；好友读面与 friend changes 在 5.4 实现。

**5.4 实现状态（2026-12-18）**：`GET /v1/contacts`、`GET /v1/contacts/ids`、`GET /v1/contacts/changes`、`GET /v1/contacts/{user_id}`、`GET /v1/contacts/{user_id}/is-friend` 已按 §4.2 实现；`/ids` 在 REPEATABLE READ READ ONLY 快照同时读当前好友 ID 与 owner 版本并返回 `snapshot_cursor`，`/changes` 返回本人 friend insert/update/delete 事件。为使增量集合完整，已有的接受/反向（insert）、备注（仅实际变化时 update）、解除好友（delete 双 owner）、拉黑删除好友（delete 双 owner）写路径已补齐 friend 日志；block 自身的 insert/delete 事件与黑名单读面已在 5.6 完成，批量导入/更新已在 5.5 完成，`/v1/sync` v5 属 5.7。`/ids` 存储故障映射为 503，查询/分页失败不返回伪空成功。

**5.5 实现状态（2026-12-18）**：`POST /v1/contacts/import` 与 `PATCH /v1/contacts` 已按 §4.3 实现；导入仅平台管理员且仅本人关系，先调用 Identity 的内部 allowlist 校验再查询目标存在性，单个 PostgreSQL 事务内按无序对排序加锁、按 owner ID 升序锁定版本行，合法行建好友/收敛 pending/写双 owner friend insert，行错误按输入顺序返回 `user_not_found`、`friend_request_unavailable`、`invalid_request`。批量备注只允许当前好友，严格校验唯一 1..100、0..60 字符（空串清除），仅实际变化写 owner friend update 和版本，同值返回 `unchanged`。真实 PG/Identity 交叉服务测试覆盖管理员导入、普通用户/服务 token/匿名拒绝、重复/超量/未知字段、越权、逐行部分非法、pending 收敛、双 owner 历史日志、空串清除与同值无事件；Identity 侧新增窄接口及 caller/allowlist 负向测试。全量 `contacts_integration` 的既有 block 消息历史用例仍受 live msgtransfer 旧进程未完成 v1/v2 cutover 影响（5 passed/1 failed），不是 5.5 新增路径；`/v1/sync` v5、黑名单完整读面与 5.8 并发/故障测试仍属后续。

**5.6 实现状态（2026-12-18）**：`PUT/DELETE /v1/contacts/blocks/{user_id}` 的原子语义继续保留，并将 block 自身的 insert/delete 事件纳入 owner `relationship_versions`/`relationship_changes`（只在真实插入/删除时写事件，重复操作不增版本；先按 pair 加锁，再按 owner ID 升序预锁版本行）；拉黑同时保留 friend delete、备注清理、pending 终结和房间/成员不删除。新增 `GET /v1/contacts/blocks`（分页）、`/blocks/ids`（同一快照的升序 ID 与 owner 版本游标）、`/blocks/changes`（仅 owner block 日志）、`/blocks/{user_id}`（仅本人黑名单，否则 `404 block_not_found`）；所有 block 查询绑定当前认证用户，未知 query/owner 参数、非法游标/limit 拒绝，`/blocks/ids` 的数据库故障映射为 503。真实 PostgreSQL 测试新增分页/快照/两 snapshot 间删除、block/unblock 幂等与事件、双 owner 日志、pending 终结、隐私、房间/成员保留、新消息门禁拒绝无副作用，以及 block 与 accept、remove friend、发送申请、unblock 的真实并发竞争；同时修复两个 changes 查询把 `change_seq` 按文本排序导致超过 9 后顺序错误的缺陷，测试覆盖两位数字序号。完整 `contacts_integration` 为 **7 passed / 1 failed**，失败的仍是既有 block 消息历史用例（live msgtransfer 旧 schema，本轮未切换 live）；不声称旧消息内容历史断言通过。`/v1/sync` v5 仍待 5.7；5.8 的真实并发/隐私测试与前端数据契约见后续状态。

**5.7 实现/验收状态（2026-12-18）**：真实 `/v1/sync` v5 关系片段通过两个真实 Realtime Gateway、真实 Identity/Collaboration/PostgreSQL/Redis/NATS 验收：A1/A2 与 B1/B2 双设备初始/最终状态一致，`limit=1` 分页完成；跨设备复用游标返回 `400 invalid_cursor`；移除 Gateway A 后 A1/A2 使用原令牌经 Gateway B 恢复并得到最终状态；篡改游标返回 400 且无 token/页段、原游标重试成功；独立 Gateway 的 Collaboration 不可达返回 503 且无伪造空成功；注销会话后 `/sync` 与关系 HTTP 均 401，伪造 header/用户 token 访问内部端点被拒，其他会话与新会话仍有效；解除好友后旧 direct room 新消息与群邀请均 `403 friendship_required`。与 HTTP `/contacts/ids`、`/blocks/ids`、incoming/outgoing pending 请求一致；无生产代码修改。REL-PERF-03/2MiB 规模与真实主依赖停服恢复仍归 12.4/12.3；服务级 `sync_v5_integration` 重跑因并行隔离栈被外部停止而环境阻塞，未计入通过证据。详见 [任务 5.7 REPORT](evidence/openim-im-parity/phase5/20261218-relationships-sync/REPORT.md)。
**5.8 实现/契约状态（2026-12-18）**：真实 PostgreSQL 并发测试补充了重叠批量的并发导入/批量备注更新、共享 owner 版本与事件序号、快照后增量读取，以及批量导入与 block 同对竞争；校验结果行、终态、owner/版本/change 序列与快照游标一致、无重复删除事件和超时死锁。新增真实 Identity 会话撤销与响应安全测试：注销后的 access token 在关系读/写端点均 401，匿名/service token 不生效；验证好友/备注/pending/block 未被越权操作改变，并递归扫描关系响应拒绝资料副本、凭据、allowlist、blocker 等字段/值。前端侧新增 [关系链前端数据契约](openim-relationships-frontend-data-contract.md)，并在 [G2 UI 合同](contacts-groups-ui-design-contract.md) 登记：v5 未完成前当前 G2 UI 仍以 `/v1/sync` v4 完整枚举为权威，5.3-5.6 新 HTTP 端点未进入 renderer allowlist，不是第二权威缓存；明确 TanStack Query 单一缓存、分页/增量/写后收敛、失败/隐私/账户切换与 11.5/11.15 验收边界。非 block `contacts_integration` **8/8**、完整 **8 passed / 1 failed**（仍为既有 live msgtransfer 消息历史用例）、`relationship_batch_integration` **1/1**、游标单测 **1/1**、fmt/workspace check 通过；Collaboration 全量 clippy 仍为既有 message worker/service lint 失败。**5.7 真实 Gateway 双设备/节点切换/失败/撤销验收已完成（见 [任务 5.7 REPORT](evidence/openim-im-parity/phase5/20261218-relationships-sync/REPORT.md)）；本轮未以旧 v4 结果冒充 v5，也未执行 UI/Electron。**
+
+### 7.2 DDL 冻结草图（无外键）

```sql
CREATE TABLE relationship_versions (
    owner_id bigint PRIMARY KEY,
    change_seq bigint NOT NULL DEFAULT 0,
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT relationship_versions_nonnegative CHECK (change_seq >= 0)
);

CREATE TABLE relationship_changes (
    owner_id bigint NOT NULL,
    change_seq bigint NOT NULL,
    target_id bigint NOT NULL,
    relation text NOT NULL,
    change text NOT NULL,
    remark text,
    subject_created_at timestamptz NOT NULL,
    changed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, change_seq),
    CONSTRAINT relationship_changes_seq_positive CHECK (change_seq > 0),
    CONSTRAINT relationship_changes_distinct_users CHECK (owner_id <> target_id),
    CONSTRAINT relationship_changes_relation CHECK (relation IN ('friend', 'block')),
    CONSTRAINT relationship_changes_action CHECK (
        (relation = 'friend' AND change IN ('insert', 'update', 'delete'))
        OR (relation = 'block' AND change IN ('insert', 'delete'))
    ),
    CONSTRAINT relationship_changes_block_remark CHECK (relation = 'friend' OR remark IS NULL),
    CONSTRAINT relationship_changes_remark_len CHECK (remark IS NULL OR char_length(remark) <= 60)
);

CREATE INDEX relationship_changes_owner_relation_seq
    ON relationship_changes (owner_id, relation, change_seq);
CREATE INDEX friend_requests_target_created_idx
    ON friend_requests (target_id, created_at DESC, id DESC);
CREATE INDEX friend_requests_requester_created_idx
    ON friend_requests (requester_id, created_at DESC, id DESC);
CREATE INDEX friendships_low_created_idx
    ON friendships (user_low, created_at DESC, user_high DESC);
CREATE INDEX friendships_high_created_idx
    ON friendships (user_high, created_at DESC, user_low DESC);
CREATE INDEX user_blocks_owner_created_idx
    ON user_blocks (owner_id, created_at DESC, blocked_id DESC);

GRANT SELECT, INSERT, UPDATE ON relationship_versions TO syncwave_collaboration_runtime;
GRANT SELECT, INSERT ON relationship_changes TO syncwave_collaboration_runtime;
```

- 现有 `friendships`/`friend_requests`/`user_blocks` 的 runtime DML 权限保持；新表只授予 runtime 所需最小 DML（`relationship_changes` 不可更新/删除，版本表可按实际 upsert 需要 update）。migrator 执行 DDL；runtime 不能 DDL、不能跨库。
- 约束/索引只做数据完整性保护；所有并发正确性仍需事务内 pair/owner 锁和条件写入测试。迁移后索引必须用 `EXPLAIN (ANALYZE, BUFFERS)` 在真实数据量下验证（用例 REL-PERF-01）。
- 迁移回滚只能前向修复/禁用新读写路径；不得删表或删除已有关系数据来伪装回滚。5.2 需验证重复/升级/权限和旧数据不变，具体用例见验收计划。

## 8. `/v1/sync` v5 与查询面交付边界

- 6.9 已将 `/v1/sync` 升级为 v5，`contacts`、`friend_requests`、`blocks` 继续作为 v5 的完整枚举页段；2.4/2.5 中本人资料/设置、会话、通知接收设置等其余最终集合仍待实现。关系片段自身的双设备/节点切换/失败/撤销验收已由 5.7 完成（见 [任务 5.7 REPORT](evidence/openim-im-parity/phase5/20261218-relationships-sync/REPORT.md)）。
- 5.7 已完成真实双设备、Gateway 节点移除后令牌恢复、分页失败不推进、会话撤销后的 `/sync` 与关系 HTTP 授权边界验收；关系级 `GET /v1/contacts/changes`/`blocks/changes` 与 `/ids` 的 `snapshot_cursor` 可作为后续增量产生的数据源。现有关系片段继续是完整枚举；REL-PERF-03 的 500 成员/2MiB 规模归 12.4，不用旧 v4 结果替代 5.7。
- 当前 renderer 的同步 token 校验已升级为 v5，关系集合仍由 v5 的 `contacts`/`friend_requests`/`blocks` 完整枚举读取；新增关系查询端点不是第二套实时状态源。前端数据/缓存/失败/写后收敛与 Electron allowlist 边界由 [关系链前端数据契约](openim-relationships-frontend-data-contract.md) 冻结；完整 Web/Electron WS v5 与 UI/缓存迁移属 2.6/11.2/11.5，且不得绕过本契约的隐私/权限规则。

## 9. 前端入口与 Electron 边界

| G2 Surface | 使用的冻结入口 | 前端可见行为/约束 |
|---|---|---|
| G2-B 通讯录工作区 | `GET /v1/contacts`、`GET /v1/contacts/ids`、`GET /v1/contacts/requests/count`；写入使用现有申请/block 入口 | 真实好友列表、待处理 incoming 计数、黑名单入口；空/错误/同步未完成不得显示假空/假 0；继续通过 TanStack Query 单一权威缓存。 |
| G2-C 新的朋友 | `GET /v1/contacts/requests`（`direction` 过滤）、`GET /v1/contacts/requests/{request_id}`、accept/reject/cancel | 待处理 incoming/outgoing 与操作；历史终态查询为 API/后续 UI 能力，不在本阶段新增页面；越权/冲突显示真实错误。 |
| G2-D 添加朋友 | `GET /v1/users/by-username/{username}`（Identity）、`POST /v1/contacts/requests` | 只精确用户名查找；发送 pending/已好友/通用不可用；不提供全站目录或自助批量导入。 |
| G2-E 联系人资料 | `GET /v1/contacts/{user_id}`、`/is-friend`、`PATCH /v1/contacts/{user_id}`、`DELETE /v1/contacts/{user_id}`、block 端点、`GET /v1/contacts/blocks*` | 真实资料按 Identity 按需读取；备注/解除/拉黑/解除真实结果；被拉黑方不显示显式状态；历史单聊只读。 |
| G2-F 新会话/建群 | 现有好友门禁，配合 `GET /v1/contacts` | 仍从真实联系人选择；好友门禁在服务端执行，UI 不绕过。 |
| G2-H 只读/禁言态 | 现有关系与消息门禁 | 解除好友/拉黑后既有历史可读，新发送被服务端拒绝；不乐观恢复。 |
| 管理员批量导入 | `POST /v1/contacts/import` | 平台管理员/管理工具操作；**不加入 renderer/Preload IPC allowlist**，不提供普通用户自助绕过申请；管理入口另需 11.x/管理 UI 合同。 |
| 批量备注更新 | `PATCH /v1/contacts` | API 先冻结；本阶段没有新增 UI Surface/按钮；若 11.5 要暴露批量编辑，必须先更新 UI 设计合同并登记精确白名单。 |

- Electron Main/Preload 只允许已在 G2 合同登记的窄路径；新增的查询/分页/增量端点只有在 11.2/11.5 更新 UI 合同后才可加入精确 method+path(+query) allowlist；禁止通配、允许任意 host、暴露令牌或把 `/v1/contacts/import`、内部服务端点加入 renderer allowlist。生成器/UI 文本继续遵守 G2 无障碍、加载/错误/空态和中文克制文案规则。
- 批量导入的管理员 CLI/管理通道不通过 renderer；调用者必须持有真实管理员 session 并由 Identity 校验平台管理员 allowlist，不得使用应用管理等级或客户端自报角色。

## 10. 稳定错误码

| code | HTTP | 场景 |
|---|---|---|
| `invalid_request` | 400 | 非法目标/参数/字段/limit/重复批量 ID/未知 query；行级错误在批量 results 中使用同一稳定 code |
| `invalid_json` | 400 | JSON 语法/内容类型/反序列化错误（沿用现有错误映射；未知字段按 `invalid_request`/`invalid_json` 的现有统一实现校验，不得 500） |
| `invalid_cursor` | 400 | 非法、篡改、越界分页游标或 change 游标 |
| `unauthorized` | 401 | 无/无效/撤销会话、错误 service token 访问公开路由 |
| `forbidden` | 403 | 非平台管理员调用导入；请求角色不匹配（如 requester 尝试 accept） |
| `friendship_required` | 403 | 需要当前好友的备注/查询/门禁操作；批量行错误使用同 code |
| `friend_request_unavailable` | 403 | 任一方向黑名单导致申请/接受/导入不可用，不泄露方向或 blocker |
| `contact_request_not_found` | 404 | 申请不存在或调用者非双方 |
| `contact_not_found` | 404 | 指定好友查询非当前好友；批量请求中可映射到行错误语义 |
| `block_not_found` | 404 | 指定 block 查询不存在于本人黑名单 |
| `user_not_found` | 404 | 真实用户不存在（Identity `users` 返回不存在）；批量行错误使用同 code |
| `contact_request_conflict` | 409 | 申请已处于其他终态/并发冲突 |
| `dependency_unavailable` | 503 | Identity/数据库依赖不可用、无法完成鉴权/存在性/管理员校验；不得伪造成功/空集合 |

批量接口的 `code` 字段是上表 code 或 `null`；HTTP 200 仅表示批量请求被处理，逐行结果必须检查。系统错误响应/日志不包含 token、密码、allowlist、内部 URL/DSN 或其他用户私有资料。

## 11. 验收与后续任务

- 完整用例、fixture、真实依赖、权限/隐私/并发/故障/性能/UI 门槛见 [关系链验收计划](openim-relationships-acceptance-plan.md)；它覆盖本契约全部方法与路径和 `openim-relationships` 的全部 Requirement/Scenario。
- 任务 5.2：0009 迁移、真实 PG 升级/重复/约束/权限和旧数据保持；5.3：申请查询/分页/计数/生命周期；5.4：好友查询/ID/isFriend/全量与增量；5.5：备注/解除/批量导入与更新及其权限；5.6：黑名单/隐私/原子语义；5.7：真实 Gateway `/v1/sync` v5 关系片段双设备/重连/失败/撤销验收；5.8：真实 PG 并发/隐私/前端关联契约证据。
- 5.1 只完成冻结和覆盖校验，不把设计文档、覆盖脚本或旧 G2 证据冒充实现/验收通过。当前实现与 live 服务未被本任务切换。
