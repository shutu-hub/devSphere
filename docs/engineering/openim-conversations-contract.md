# openim-conversations 会话契约

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；对应任务：[openim-im-parity tasks](../../openspec/changes/openim-im-parity/tasks.md) 7.1。状态：**契约、迁移计划与验收计划冻结；7.2 的 0011 迁移、7.3 会话读面、7.4 设置写入、7.5 已读/最大序号与 7.6 清除/隐藏/批量更新已实现并通过真实依赖验证；9.5 增加仅 Notifications caller 的 push-eligibility 资格复核端点（见 3.6，依赖 7.7/8.6 的删除销毁事实仍未实现）；7.7-7.9 尚未实现，本文不是完整实现或最终验收通过声明**。对应规格：[openim-conversations](../../openspec/changes/openim-im-parity/specs/openim-conversations/spec.md)；验收计划：[会话验收计划](openim-conversations-acceptance-plan.md)；基线：[OpenIM 会话行为调研](../refactor/wechat-im-parity/research/03-conversation-actions.md) 与本地 OpenIM 源码 `research/repos/open-im-server`（提交 `a101d85ec16cc21bec60005169725adc1ae5649a`）。

**7.3 实现状态（2026-12-18）**：已实现公开 `GET /v1/conversations`（pinned-first/activity/ID 排序、pinned/notify/type 过滤、不透明游标分页）、`/all`、`/ids`、`/changes`、`/{room_id}`、`POST /v1/conversations/update-all`，以及内部 owner `GET /internal/v1/users/{user_id}/conversations`、`/ids`（realtime service-token auth）。视图读取 `room_members` 的 0011 字段和真实消息派生的 `unread_count/group_at_type/latest_message`；用户状态变化复用 `user_control_events.conversation.changed`，`/v1/sync` 的 room 控制页已过滤该事件。真实 Rust 集成测试（1/1）覆盖双会话排序/置顶/分页/owner/update-all/changes/种子消息派生，真实 pin 回归 3/3、sync_v5 回归 5/5；`cargo check --workspace` 与 fmt 通过。证据见 [任务 7.3 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-read/REPORT.md)。`max_seq` 当前读取持久化 `rooms.last_seq`；Redis 当前序号权威上界、read-state/已读写面归 7.5；设置写面归 7.4，清除/隐藏归 7.6，owner pinned/notify sets/离线候选归 7.8，`/v1/sync` 会话权威片段归 7.9；旧 `/v1/rooms/{room_id}/pin` 已在 7.4 删除、`/v1/rooms/{room_id}/read` 已在 7.5 删除。

**7.4 实现状态（2026-12-18）**：已实现公开 `PATCH /v1/conversations/{room_id}`：仅本人 active 成员行可写 `recv_msg_opt/pinned/attached_info/is_private_chat/ex/is_msg_destruct/msg_destruct_time`，支持 `expected_membership_epoch`/`expected_preferences_version`；读服务派生字段写入返回 `400 conversation_field_read_only`，未知字段/`burn_duration*`/越界/私聊标记用于 group 等返回 `400 invalid_request`，epoch/version 不匹配返回稳定 409；同值 no-op 不增版本不写事件，实际变化在 active 成员行锁内递增 `preferences_version` 并写 `conversation.changed`，返回事务内读取的完整 ConversationView。`min_seq/max_seq/group_at_type` 等按契约保持只读派生，不提供伪写入口。旧 `/v1/rooms/{room_id}/pin` 路由与 service 已删除；前端 `setRoomPin` 与 Electron Main 白名单/body 校验迁移到新端点（完整会话 UI 在 11.7）。真实 `pin_integration`（含设置/越权/冲突/并发/多设备/重入，4/4）、`conversation_read_integration`（1/1）和 `sync_v5_integration`（5/5）通过；Web typecheck/lint/unit 118/118 通过；证据见 [任务 7.4 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-settings/REPORT.md)。清除隐藏、保留清理、owner pinned/notify/离线候选、`/v1/sync` 会话片段和完整会话 UI 仍归 7.6-7.9/11.7；`/v1/rooms` 的用户会话字段仍作为过渡只读投影保留，写权威已只在 `/v1/conversations`。

**7.5 实现状态（2026-12-18）**：已实现 `PUT /v1/conversations/{room_id}/read`（`target=all|sequence|messages`）与 `GET /v1/conversations/{room_id}/read-state`；`ConversationView.max_seq` 与 read-state 的 `max_seq` 使用 `max(Redis 当前序号, rooms.last_seq)`，Redis/读取失败返回错误而非 0；`unread_count` 继续按持久化可见消息与 Options 计算。`all` 推进到组合上界；`sequence` 拒绝负值/回退 409 `read_seq_regression`/越界 409 `read_seq_out_of_range`/同值 no-op；`messages` 校验 1..200 唯一 ID、房间归属、未撤回与 effective_min 可见性，取最大序号整体成功或整体拒绝。实际推进在 active 成员行锁内递增 `preferences_version` 并写 `conversation.changed`，同值/no-op 操作不写事件；内部 Realtime `read` 复用同一推进函数，Web `markRead` 与 Electron Main 路径/body 校验迁移到新入口。旧 `/v1/rooms/{room_id}/read` 路由与 public handler 已删除（真实测试确认 404）。真实 `conversation_read_integration`（读面 + 读目标/read-state/Redis 上界/并发/失败，2/2）、`pin_integration` 4/4、`sync_v5_integration` 5/5、Web typecheck/lint/unit 118/118 通过；证据见 [任务 7.5 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-read-state/REPORT.md)。保留/销毁过期（7.7）、内部 pinned/notify/离线候选（7.8）、`/v1/sync` 会话片段（7.9）和完整会话 UI（11.7）仍待；`/v1/rooms` 成员会话字段仍为过渡只读投影。

**7.6 实现状态（2026-12-18）**：已实现 `POST /v1/conversations/{room_id}/clear`、`DELETE /v1/conversations/{room_id}`、`POST /v1/conversations/clear-all`、`POST /v1/conversations/batch-update`。clear 在 active 成员行锁内将 `min_seq` 推进至服务端捕获的 `max(Redis 当前序号, persisted last_seq)` 上界并把 `last_read_seq` 至少推进到 effective min，只改变本人下界/已读，不删共享消息、不改其他成员/房间事实；重复为 no-op。DELETE 仅设置本人 `hidden=true,hidden_through_seq=上界`，重复或已 effective hidden 为 no-op，列表/all/ids 隐藏但 GET 返回 hidden=true；新持久消息越过 hidden_through_seq 后自动恢复，未持久/已清除/已过期消息不提前恢复；clear-all 只逐行推进 active 会话边界，不改变 hidden 原始标志。`batch-update` 请求层校验 1..100 唯一 room_id/未知字段，逐项在按 room_id 升序锁定的同一事务中校验设置/设置归属/只读/expected 冲突并写入版本/事件；结果按输入顺序返回，非法项返回稳定错误，DB/基础设施错误整批回滚。clear/DELETE 返回 ConversationView，clear-all 返回 `{cleared_count,unchanged_count}`，batch 返回 `{items:[{room_id,ok,conversation?,error?}]}`。真实 `conversation_read_integration`（含 clear/hide/clear-all/batch/并发清除隐藏/DB 唯一冲突回滚）4/4、`pin_integration` 4/4、`sync_v5_integration` 5/5、Web 118/118 通过；证据见 [任务 7.6 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-clear-hide/REPORT.md)。保留/销毁过期清理（7.7）、内部 pinned/notify/离线候选（7.8）、`/v1/sync` 会话片段（7.9）和完整会话 UI（11.7）仍待。

## 1. 范围与冻结决定

- 会话 ID 继续使用 `room_id`（BIGINT Snowflake），不引入 OpenIM `conversationID` 字符串编码或第二套会话身份。会话状态只由 Collaboration 拥有；Identity 提供资料、Realtime 提供在线、Files/Notifications 通过 HTTP/内部接口读取受权结果，禁止跨服务读业务库。
- 每个用户的会话是其 active `room_members` 行 + 房间事实 + 消息事实的投影。离开的旧成员行保留历史但不参与活动读取；重新加入创建新 `membership_epoch`，默认会话状态重置；不把“删除会话”实现为删除成员关系。
- 最终公开会话入口是 `/v1/conversations`。当前 `/v1/rooms` 的房间事实、成员与 ACL 继续存在；其中用户自己的置顶/已读/未读/最新消息等会话视图字段不属于最终房间接口，仍作为过渡只读投影保留。`/v1/rooms/{room_id}/pin` 已在 7.4 删除并迁移到 `PATCH /v1/conversations/{room_id}`；`/v1/rooms/{room_id}/read` 已在 7.5 删除并迁移到 `PUT /v1/conversations/{room_id}/read`，不保留两套写入或字段版本。当前前端置顶/已读调用与 Main 白名单已迁移到最终会话入口；完整会话 UI 在 11.7 收敛，旧文档/证据只作档案。
- 单一最终版本：不保留旧 session/preferences 版本解码、旧 sync token 分支、旧消息行兼容回填或双字段协议；迁移 0011 只做任务 7.2 要求的成员默认值前向扩展。服务 token/匿名不能代替用户，所有公开调用只能读写认证用户自己的会话。
- 会话写操作不改变房间 `last_seq`、`last_change_seq`、ACL 版本或消息/Outbox 事实；不新增 WS 帧。会话收敛通过 HTTP、`/v1/sync` v5（7.9）和用户级 change log；`message.read` WS 命令继续只按 WS v5 合同返回发起连接的 `read.updated`，其他设备通过查询/同步收敛。
- OpenIM `BurnDuration` 在本基线的源码中只有字段存储/更新、未见消费路径；Syncwave 不为它发明假行为，最终公开设置不暴露它。客户端提交 `burn_duration`/`burn_duration_seconds` 返回 `invalid_request`。消息保留/销毁使用 `is_msg_destruct` 与 `msg_destruct_time`。`GroupAtType`、`minSeq/maxSeq`、未读和最新消息不存成第二套可写状态：`group_at_type`、`unread_count`、`max_seq` 和 `latest_message` 从消息事实派生（见 §4.3）；`min_seq` 的用户清除/保留下界存于 `room_members` 并在视图中与 `join_seq` 取上界。`is_private_chat` 只对 direct 房间生效且按用户保存，不复制到对端用户的会话（与 OpenIM SetConversations 的 peer 私有同步行为不同，这里遵守“不得修改其他用户同一会话状态”）。
- 现有 `preferences_version` 不加第二版本：它成为该 active 成员行的**会话状态版本**，任何实际改变该用户会话状态的写操作在同一事务内递增 1；无变化不递增，以 membership epoch 隔离旧 epoch。置顶旧版本语义保留为其中的子集。

## 2. 会话视图与排序

### 2.1 ConversationView

公开和内部 owner 读取返回同一字段集合（JSON snake_case，无 profile/token/内部存储字段副本）：

| 字段 | 类型/约束 | 来源与说明 |
|---|---|---|
| `room_id` | Snowflake 字符串 | 唯一会话标识 |
| `type` | `direct`/`group` | 房间类型 |
| `name` | string 或 null | group 名称；direct 为 null，标题由客户端结合关系/Identity 解析 |
| `last_activity_at` | RFC3339 UTC | `rooms.last_activity_at`，真实最新消息/活动时间；排序使用 |
| `membership_epoch` | 正整数 | 当前 active 成员 epoch |
| `preferences_version` | 正整数 | 该成员行会话状态版本 |
| `pinned` | bool | 用户置顶 |
| `recv_msg_opt` | 0/1/2 | 0 正常；1 在线事件保留但禁止离线推送/通知；2 禁止普通在线消息推送和离线通知，历史/未读/同步仍保留；不阻止服务端持久化或发送；全局设置仍由 Identity 叠加 |
| `attached_info` | string ≤4096 UTF-8 字节 | 用户附加信息 |
| `is_private_chat` | bool | 仅 direct 房间可为 true；按用户保存，不影响对端 |
| `ex` | string ≤4096 UTF-8 字节 | 用户扩展信息 |
| `is_msg_destruct` | bool | 开启本用户保留/销毁策略 |
| `msg_destruct_time` | integer 0..2592000 秒 | 保留窗口；开启时须 1..2592000（30 天上限，产品冻结） |
| `latest_msg_destruct_time` | RFC3339 UTC 或 null | 服务端最近一次成功清理时间；客户端不可写 |
| `min_seq` | 非负整数 | 本用户可见消息的**排他下界**：可见消息满足 `min_seq < room_seq <= max_seq`；`min_seq = GREATEST(join_seq, stored_min_seq)` |
| `max_seq` | 非负整数 | 可见消息的**包含上界**，来自 Redis/持久化组合的权威当前序号；存储未收敛时不得伪造 0 |
| `last_read_seq` | 整数 | 单调已读位置；`min_seq <= last_read_seq <= max_seq` |
| `unread_count` | 非负整数 | 可见持久消息中 `room_seq > last_read_seq`、未撤回且按规范 Options 计入未读的数量；不能简单当作 `max_seq - last_read_seq` |
| `group_at_type` | 0/1/2/3 | 派生只读：bit0 未读消息 @ 我，bit1 未读消息 @ 全部；direct 恒为 0；不存为客户端可写设置 |
| `hidden` | bool | 当前列表视图是否隐藏：`raw_hidden` 且不存在当前可见的持久消息满足 `room_seq > hidden_through_seq`；新消息真正持久并越过 `hidden_through_seq` 后自动变为 false |
| `latest_message` | object 或 null | 本用户可见且最高的持久消息（`min_seq < room_seq <= max_seq`）；字段为 `message_id,room_seq,sender_id,content_type,content,message_version,recalled_at,recalled_by,created_at,updated_at`；没有可见消息为 null；不返回文件 URL、token 或资料副本 |

`unread_count`、`group_at_type` 和 `latest_message` 必须从已持久消息和规范 Options 派生；不得用内存假计数、客户端上送列表或未持久化事件补齐。读取失败返回稳定错误，不返回空成功/0 来伪装。

### 2.2 排序、分页与可见性

- 规范排序：`pinned DESC, last_activity_at DESC, room_id DESC`。置顶组内和未置顶组内均按真实最新活动时间，时间相同用 `room_id` 决胜（OpenIM 以毫秒时间作 map 键会覆盖，本契约不照搬）。
- `GET /v1/conversations` 是排序后的分页视图：默认 `limit=50`，允许 `1..200`；游标是不透明 keyset 游标，只编码上一页的 `(pinned,last_activity_at,room_id)`，当前版本不接受旧格式或旧版本游标；非法/非当前游标返回 `400 invalid_cursor`。下一页从游标之后继续；失败不返回空页冒充完成。
- 默认排除 effective `hidden=true` 的会话。`GET /v1/conversations/{room_id}` 对 active 成员仍可读取隐藏行并返回 `hidden=true`（这样隐藏是可恢复视图状态，不是成员删除）；`GET /v1/conversations/changes` 也返回当前隐藏行。`/v1/conversations/all`、列表、`/ids` 只包含当前未隐藏且 active 的会话。
- 支持的过滤：`type=direct|group`、`pinned=true|false`、`notify=true|false`（`notify=false` 等价 `recv_msg_opt IN (1,2)`，`notify=true` 等价 `=0`）。这些过滤派生自服务端成员与设置，不接受客户端上传的会话 ID/置顶/不通知列表作为权威。
- 用户无权、非 active 成员或不存在一律按 `404 conversation_not_found` 失败关闭，不泄露房间是否存在；已离开/被移除后的旧 epoch 不得重新出现。空结果是成功，但依赖/数据库/消息状态错误必须返回 4xx/5xx，不得返回空集合。

## 3. 最终 HTTP 端点

所有公开端点要求用户 Bearer 会话且只作用于该用户；请求体拒未知字段；错误 envelope 使用现有结构。`/internal/v1/...` 仅允许服务凭据和显式服务调用者 allowlist（Realtime Push/Notifications 等），不接受用户 token 冒充服务；没有跨用户公开接口。

| 方法与路径 | 语义 |
|---|---|
| `GET /v1/conversations` | 排序分页列表；`cursor,limit,type,pinned,notify`；响应 `{items,next_cursor,has_more}`。 |
| `GET /v1/conversations/all` | 当前用户所有未隐藏 active 会话的完整有序快照；同一排序与过滤；响应 `{items,snapshot_at}`（无分页游标；不编造或截断为假完整）。大集合预算见 12.4。 |
| `GET /v1/conversations/ids` | 当前用户所有未隐藏 active 会话 ID，按规范排序；支持同样过滤；响应 `{room_ids,snapshot_at}`。不得从客户端上传列表反推。 |
| `GET /v1/conversations/changes` | 用户级会话状态增量；`cursor`（不透明，来自本端点）、`limit`；返回变化房间的当前 `ConversationView`（含隐藏）或 removed 标记，见 §7。 |
| `GET /v1/conversations/{room_id}` | 指定 active 会话；含隐藏状态；无 active 成员为 `404 conversation_not_found`。 |
| `PATCH /v1/conversations/{room_id}` | 更新本用户设置；可写字段仅 `recv_msg_opt,pinned,attached_info,is_private_chat,ex,is_msg_destruct,msg_destruct_time`，支持 `expected_membership_epoch`/`expected_preferences_version`；返回完整会话视图。 |
| `PUT /v1/conversations/{room_id}/read` | 已读推进；`target` 三选一：`all`（到权威当前最大序号）、`sequence`（`last_read_seq`）、`messages`（1..200 个唯一 `message_ids`，取其中最大可见序号）；返回 `ReadStateView`。 |
| `GET /v1/conversations/{room_id}/read-state` | 返回 `{room_id,min_seq,max_seq,last_read_seq,unread_count,preferences_version,membership_epoch}`；上界来自真实序号与持久边界，不能返回伪造 0。 |
| `POST /v1/conversations/{room_id}/clear` | 清除本用户当前可见消息到服务端捕获的当前可用上界；无客户端序号参数；推进 `min_seq/last_read_seq`，不物理删共享消息；成功返回 `ConversationView`。 |
| `DELETE /v1/conversations/{room_id}` | 隐藏/删除本用户会话视图；设 `hidden=true,hidden_through_seq=当前可用上界`；不删除成员/房间/消息；重复或已 effective hidden 为无变化成功；成功返回 `ConversationView`。 |
| `POST /v1/conversations/clear-all` | 清除本用户所有 active 会话当前消息；每行独立推进边界，同一事务/锁序，其他用户不变；响应 `{cleared_count,unchanged_count}`。 |
| `POST /v1/conversations/batch-update` | 请求含 1..100 个唯一 `room_id` 的更新项（每个含设置字段与可选 expected 字段）；逐项校验/结果；响应 `{items:[{room_id,ok,conversation?,error?}]}`，`error` 为 `{code,message}`；见 §3.4。 |
| `POST /v1/conversations/update-all` | 按用户更新本人所有 active 会话；body 仅 `{ex}`；返回实际变化行数；见 §3.4。 |
| `GET /internal/v1/users/{user_id}/conversations` | owner conversation 只读服务接口；分页返回目标用户所有 active 会话（可含隐藏），供推送/通知内部路径；不接受用户 token 冒充。 |
| `GET /internal/v1/users/{user_id}/conversations/ids` | 目标用户 active 会话 ID（含隐藏）全集；服务专用。 |
| `GET /internal/v1/users/{user_id}/conversations/pinned-ids` | 目标用户 active 置顶会话 ID；服务专用，不能由客户端列表代替。 |
| `GET /internal/v1/users/{user_id}/conversations/not-notify-ids` | 目标用户 `recv_msg_opt IN (1,2)` 的 active 会话 ID；服务专用。 |
| `POST /internal/v1/conversations/offline-push-candidates` | body `{room_id,user_ids}`（1..1000）；返回其中 active 成员且 `recv_msg_opt=0` 的 user_ids；服务专用。全局接收偏好由调用者按 Identity 权威接口叠加；若依赖不可用 fail-closed，不得退化为全体推送。 |
| `POST /internal/v1/notifications/push-eligibility` | **9.5 已实现**；仅 Notifications caller（`SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN`）；body 精确 `{"items":[{intent_id,message_id,room_id,room_seq,target_user_id}]}` 1..200 唯一 intent，按输入顺序逐项返回 `{"items":[{intent_id,status:"eligible|ineligible|pending",reason}]}`；读取当前房间/成员/recv/清除隐藏/撤回/黑名单事实，依赖失败 503。 |

`GET /internal/v1/users/{user_id}/conversations`、`ids`、`pinned-ids`、`not-notify-ids` 的结果必须从真实 active 成员/设置派生；`user_id` 参数只作服务内部 owner 读取，不能由公开端点接受任意 `user_id` 绕过本人。若调用者超出 allowlist 返回 403，未认证返回 401，未知/非法用户返回稳定 404。

### 3.1 设置写入（PATCH）语义

- `recv_msg_opt` 0/1/2；`pinned` bool；`attached_info`/`ex` 为 UTF-8 ≤4096 字节的字符串（原样保存，不解释为 HTML）；`is_private_chat` 仅 direct 可 true（group true 为 `400 invalid_request`）；`is_msg_destruct` bool 与 `msg_destruct_time` 0..2592000，`is_msg_destruct=true` 时函数级最终状态必须满足 1..2592000；`msg_destruct_time` 仅在开启策略时生效，关闭策略不清除已隐藏边界。
- 请求必须至少包含一个可写设置字段；`recv_msg_opt` 超范围、未知字段、未知设置（尤其 `burn_duration`/`burn_duration_seconds`）返回 `400 invalid_request`。`pinned`/`recv_msg_opt` 等的服务端派生字段（`group_at_type,min_seq,max_seq,last_read_seq,unread_count,hidden,latest_msg_destruct_time,membership_epoch,preferences_version`）写入返回 `400 conversation_field_read_only`。
- 以目标值为幂等：值与当前相同为 no-op，返回当前视图且不递增 `preferences_version`、不写 change log。实际变化时在同一事务内锁定 active 成员行、更新字段、`preferences_version += 1`、写入 `conversation.changed`（§7.1），返回新视图。并发写同值/异值按行锁串行；客户端用 `membership_epoch`/`preferences_version` 判断迟到响应，不能以此跳过服务端校验。
- 提供 `expected_membership_epoch` 时，不匹配返回 `409 membership_epoch_conflict` 且无写入；提供 `expected_preferences_version` 时，不匹配返回 `409 conversation_version_conflict` 且无写入；不提供的字段写入按目标值执行并返回服务端当前版本。期望字段不参与设置数值。
- `is_private_chat` 只修改调用者自己的行，不复制到房间对端；`pinned` 不改变房间 ACL/seq/成员，旧 pin 端点已删除（7.4）。
- 权限/隐私失败（非 active 成员、block/visibility 等按房间既有规则）与依赖不可用均在写前验证；失败无半写，不把失败显示为成功。

### 3.2 清除、隐藏与已读

- 清除（单会话/清除全部）推进本用户 `stored_min_seq` 到当前可用上界（取 GREATEST，不回退），并把 `last_read_seq` 推进到至少 effective `min_seq`；只改变该成员的可见下界和已读，不物理删除 `messages`，不改变其他成员、房间 `last_seq`、Outbox 或文件引用；重复清除 idempotent，不递增版本/日志；新消息（序号高于边界）仍正常可见。
- `DELETE` 只设置该用户隐藏态；不改变消息、未读、成员关系或其他用户的视图；被隐藏会话不参与列表/all/ids，但具体 GET 仍返回 `hidden=true`；有新的**持久可见**消息使 `room_seq > hidden_through_seq` 后自动恢复可见，未持久化/已清除/已过期消息不提前恢复。重复隐藏无变化不递增版本/日志；clear-all 不影响 hidden 标志本身。
- 已读推进：`target=all` 在事务内读取权威当前可用上界并推进；`target=sequence` 允许 `last_read_seq` 非回归且不得越过当前合法上界；更小值返回 `409 read_seq_regression`，更大值返回 `409 read_seq_out_of_range`；相同值为 no-op。`target=messages` 校验每条消息属于该房间、当前可见（`min_seq < room_seq`，非过期/已清除）且未撤回，推进到其中最大序号；无效目标整体拒绝，不部分推进。发送者发消息时自动推进自己的已读位置沿用现有规则。
- 已读只改变调用者自己的行；同一事务递增 `preferences_version`（有实际推进时）并写入 `conversation.changed`。不把已读推进到未持久化序号以上的语义，不泄露其他房间序号；`max_seq` 和未读读取失败时不返回 0 假成功。
- `PUT /v1/conversations/{room_id}/read`（以及 `read-state`）是最终公开已读入口；旧 `/v1/rooms/{room_id}/read` 已在 7.5 删除。WS `message.read` 仍由 WS v5 合同定义，与 HTTP 共用服务层校验和边界；WS 不广播房间级已读事件，其他设备通过查询/同步收敛。
- `group_at_type` 由未读、可见、未撤回且按规范 Options 计未读的群消息的 `at_all`/`at_user_id_list` 派生；读取、清除、保留或新消息后由同一权威消息事实得出，不存第二个可写值。
- `min_seq` 和 `max_seq` 的命名沿用 OpenIM 概念，但本契约明确为排他下界/包含上界；消息可见性为 `min_seq < room_seq <= max_seq`，已读推进和 unread 计算使用同一组合边界。

### 3.3 保留/销毁策略

- `is_msg_destruct=true` 且 `msg_destruct_time=N` 秒表示本用户的保留窗口；取得服务端当前时间 `T` 的定期清理对满足 `created_at <= T - N` 的可见消息按房间推进该用户的 `min_seq` 到相应最大已过期持久序号，更新 `latest_msg_destruct_time=T`；清理只推进用户可见下界，不删除其他成员的共享消息/房间事实，不修改 `rooms.last_activity_at` 或 ACL。启用/修改策略不追溯删除窗口外消息；只会在后续真实清理时隐藏已经超过当前窗口的消息；关闭后停止后续推进，已清除/已隐藏边界不自动恢复。
- 清理任务必须在真实事务中校验 active membership、旧 `membership_epoch` 不复活、`min_seq` 只前进、`last_read_seq` 至少推进到 effective `min_seq`、`latest_msg_destruct_time` 只随成功清理更新；重复/重启/重试得到相同终态。若某房间无法读取权威消息边界，该项失败可观察并重试，不写内存假“清理完成”。
- 策略对用户侧历史、列表/最新消息、未读、搜索、离线推送候选、文件/附件授权必须一致过滤；消息是否被其他用户读取/搜索不受此用户策略影响。搜索与文件路径的逐项执行归 7.7/8.x/10.x，但不得通过另一读取路径泄露已过期消息。文件授权读取用户可见边界时不得跨服务访问 Collaboration DB，需用受权接口/版本化投影。
- 该清理只执行会话级保留下界。是否存在全局物理消息回收是独立运维策略，不在 7.x 中冒充已完成；无论何种回收都必须保留用户边界与可重试终态。

### 3.4 批量更新（batch-update）

- `POST /v1/conversations/batch-update` 的 body 为 `{"updates":[...]}`，1..100 项，`room_id` 唯一；每项含设置字段和可选 `expected_membership_epoch`/`expected_preferences_version`。请求层未知字段/重复目标/超限整体 `400 invalid_request`。
- 每项逐项校验所有者/active 成员、只读字段、范围、目标值幂等与 expected 条件；合法且实际变化的项在同一事务中按 `room_id` 升序锁行/写入并分别递增版本/写 `conversation.changed`，结果按输入顺序返回 `{room_id, ok, conversation?, error?}`。非法/无权限/版本冲突项返回其稳定错误，不伪造成功；同一请求项之间的部分成功是显式结果，不是悄悄跳过。
- 数据库/基础设施错误使整个事务回滚，任何项都不留下半写；合法项在事务提交前不向调用者显示成功。兼容写路径不得在客户端上送“批量结果”后自行更新权威状态。不得用批量端点绕过用户对单个会话的本人/范围/隐私/版本校验。
- `POST /v1/conversations/update-all` 是按用户批量更新的唯一公开入口：以认证用户的所有 active 成员行为目标，请求体只允许 `ex`（UTF-8 ≤4096 字节；拒未知字段），在同一事务里对实际值不同的行各递增一次 `preferences_version` 并写 `conversation.changed`，返回 `{updated_count,unchanged_count}`；必须取得该用户成员的现有锁序，不能影响其他用户或隐藏状态/消息边界。该接口不把客户端上送列表当作集合，也不接受任意 `user_id`。

### 3.5 内部 owner 与离线候选

- 内部 owner 读取使用服务凭据，不接受用户 access token；调用者是配置 allowlist 中的服务（Realtime Push、Notifications 等），每个调用者仅可按职责读取。返回当前 active 成员的真实会话（含隐藏状态），响应不包含 DSN、token、内部凭据、原始成员表列或跨服务资料副本；要显示资料时由调用方使用 Identity 受权接口。
- `offline-push-candidates` 只对传入的 `room_id,user_ids` 返回 active 且 `recv_msg_opt=0` 的用户，不返回非成员/已离开/已清除的旧行；调用者还必须按 Identity 全局接收设置和通知账号/token 状态叠加，不能把本端点当最终通知判定。`recv_msg_opt=1/2` 的用户仍计入 unread 与历史，但不在离线候选；候选查询失败时整个通知路径 fail-closed，不退化为“全体推送”。
- 置顶/不通知/owner 集合从真实 active 行派生，禁止信任客户端列表或从其他服务缓存反推；内部读取失败返回稳定错误而不是空成功。

### 3.6 通知投递前资格复核（任务 9.5 已实现）

- `POST /internal/v1/notifications/push-eligibility` 仅接受 Notifications caller 的 `SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN`；其它服务 token、用户 token 和缺失 token 返回 `401 unauthorized`。请求项精确为 `intent_id/message_id/room_id/room_seq/target_user_id`，1..200 个唯一 `intent_id`；响应项精确为 `intent_id/status/reason`，`status` 为 `eligible|ineligible|pending`，顺序与输入一致，不返回消息正文、文件、token 或权限细节以外的资料。
- `eligible` 表示当前房间 active、目标是 active 成员、`recv_msg_opt=0` 且消息已持久、可见、未撤回、双方无当前黑名单；`room_seq` 必须同时满足大于 `join_seq`、`min_seq` 且未被 `hidden_through_seq` 覆盖。`ineligible` 的稳定 reason 包括 `room_not_found`、`room_inactive`、`not_room_member`、`recv_opt_blocked`、`message_not_visible`、`conversation_cleared`、`conversation_hidden`、`message_recalled`、`message_not_found`、`self_target`、`blocked`。`pending` 只用于目标仍可见、消息已被接受但 PostgreSQL 尚不可见且 Redis 存在 accepted/prepare/cache 事实；`reason=message_pending`。
- 该接口不把 intent 的旧 ACL 版本当作许可，每次调用重读当前 `rooms.status/room_members/messages/user_blocks` 与真实 Redis accepted/prepare 状态；数据库或 Redis 失败返回 `503 dependency_unavailable`，不返回 `eligible`/`pending` 假值。并发持久化后的 marker 删除窗口在 DB 再查询后判定。
- 当前已覆盖真实成员移除/清退、群解散、房间/会话 `recv_msg_opt`、清除/隐藏、撤回、双方黑名单、无 token 由 worker 先记 `no_target`。8.6 用户消息删除与 7.7 保留/销毁清理尚未实现，不伪称该接口已覆盖它们；这两个任务实现后必须在同一接口加入当前事实过滤。黑名单当前对群/单聊成员消息统一生效（接收者或其发送者任一方有 block 记录即 `blocked`），不改变消息接受/历史/未读。
- 结果供 Notifications worker 9.5 消费并在调用供应商前复核；7.8 的 `offline-push-candidates`/不通知/置顶读取仍未实现，不能替代本端点。实现与真实测试见任务 9.5 报告；该接口不向公开接口暴露。

## 4. 迁移计划与实现状态（7.2 已执行）

**7.2 实现状态（2026-12-18）**：[0011_openim_conversations.sql](../../syncwave-rust/services/collaboration/migrations/0011_openim_conversations.sql) 已按本节添加 10 个成员列、8 个 CHECK 与 `conversation.changed` 事件类型；未新建表/索引/外键，既有成员行由列默认值获得安全默认状态并保留 join_seq/last_read_seq/pinned/preferences_version。真实 PostgreSQL `migration_contract` 4/4（fresh、重复、升级、回填、active 成员对唯一约束/重复 active 成员拒绝、无外键）、`schema_contract` 1/1（列/约束/权限/负向）；先在隔离库备份/恢复校验，再应用到隔离本地 `syncwave_collaboration`（`_sqlx_migrations` 1..10→1..11、列 174→184、索引 53 不变、19 张业务表行数保持、FK=0、90993 个成员行默认值）。证据见 [任务 7.2 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-migration/REPORT.md)。本节迁移计划保留为执行口径；7.7-7.9 仍未实现。

任务 7.2 已实施前向迁移 `0011_openim_conversations.sql`，不改 0001-0010，不建第二条成员表，无外键/UUID/触发器。该迁移仅向 `room_members` 添加列并扩展已有 `user_control_events` 的 allowed event type：

| 列 | 定义/约束 | 说明 |
|---|---|---|
| `recv_msg_opt` | `smallint NOT NULL DEFAULT 0 CHECK (0..2)` | 默认正常接收 |
| `attached_info` | `text NOT NULL DEFAULT ''` + UTF-8 字节 ≤4096 | 用户附加信息 |
| `is_private_chat` | `boolean NOT NULL DEFAULT false` | 仅 direct 可置 true（应用层校验） |
| `ex` | `text NOT NULL DEFAULT ''` + UTF-8 字节 ≤4096 | 用户扩展 |
| `is_msg_destruct` | `boolean NOT NULL DEFAULT false` | 保留策略开关 |
| `msg_destruct_time` | `integer NOT NULL DEFAULT 0 CHECK (0..2592000)` | 秒；开启时须 1..2592000 |
| `latest_msg_destruct_time` | `timestamptz NULL` | 最近成功清理，客户端不可写 |
| `min_seq` | `bigint NOT NULL DEFAULT 0 CHECK (>=0)` | 用户清除/保留排他下界；effective 为 GREATEST(join_seq,min_seq) |
| `hidden` | `boolean NOT NULL DEFAULT false` | 用户隐藏意图（effective 由 max_seq 判定） |
| `hidden_through_seq` | `bigint NOT NULL DEFAULT 0 CHECK (>=0)` | 隐藏时所捕获的序号上界 |

- 新增 `last_read_seq >= min_seq`、`hidden_through_seq >= 0` 等 CHECK；保留现有 `last_read_seq >= join_seq`、active-unique、成员 epoch/role/seq 约束。`group_at_type`、`max_seq`、`unread_count`、`latest_message` 不新增存储列，不定义第二可写状态。
- 回填：现有 active/closed 成员行取得新增列默认值（`min_seq=0,hidden=false,recv_msg_opt=0` 等）；不重写 `pinned/preferences_version/last_read_seq/join_seq/role`，不改变旧消息、房间、Outbox、文件引用或已离开历史。新 epoch 插入使用这些默认值；应用层在计算时取 `GREATEST(join_seq,min_seq)`，因此现有成员无需回填 join_seq。迁移脚本不得对历史消息/旧版本 token 做兼容回填。
- 扩展 `user_control_events` 的既有 CHECK，加入 `'conversation.changed'` 事件（用于 §7 的用户级 change log）；不新建表/不新增索引；既有 `room.added/room.removed` 语义保留。`room_members` 已授予的 runtime 权限覆盖新增列，约束只允许合法范围；迁移前后需以现有 `migration_contract`/`schema_contract` 与真实 PG 测试确认（7.2）。
- 回滚：迁移前按任务规范备份/恢复；前向迁移不回滚数据。不得在迁移中做 live 应用、重启或数据清理；本地开发库应用须在 7.2 证据中另行受控说明。任何需要清空/合并/切换 live 的操作必须先取得用户明确授权。

## 5. 权限、失败与幂等

- 认证：公开端点只从有效 Bearer session 提取 user_id，绝不接受 body/query 的 `owner_user_id` 或客户端上送的置顶/不通知列表；已撤销 session 401；非 active 成员/不存在/已移除/已重入旧 epoch 的会话请求返回 404 或 409，无数据写入。
- 失败关闭：依赖消息序号/Redis/PG/Identity（如适用）不可用时返回 503/现有稳定错误，不返回假空/0/假成功；后续真实恢复后以数据库/消息事实为准。无副作用失败与重试保持同一目标状态。
- 幂等与冲突：设置目标值、清除、隐藏、已读同值/重复操作不递增版本/不重复事件；实际状态变化的版本单调递增，旧 epoch 摘要/响应不覆盖新 epoch。并发写入由 active 成员行或房间既定锁序串行化，不产生半写；读取失败不推进客户端游标。
- 隐私：分页/列表/增量/内部路由只返回调用者或目标用户有权看的字段，不泄露其他用户会话状态、消息、文件 URL、资料副本、凭据或内部 allowlist；不把客户端本地状态当服务端权威。

## 6. `/v1/sync` v5 与多端边界（7.9 落地）

- 7.9 必须把最终会话集合纳入唯一 `/v1/sync` v5 的权威片段（使用 ConversationView 的同一事实与 `min_seq/max_seq` 边界）；不另起第二套同步 token 版本、旧 v4 分支或第二会话 ID。具体 token/页段由 2.4/2.5/7.9 与现有 sync 契约实现，本文件不定义第二个 sync 协议。
- 会话设置/已读/清除/隐藏/保留是用户状态，写入后通过该用户 change log 和 `/v1/sync` 收敛；消息内容/unread/latest/@ 的跨设备变化通过消息 WS 事件和消息/房间同步收敛，不能把丢失 WS 事件当完成。离线/重连后必须重新读取权威会话/消息边界；分页或同步失败不推进 token，不伪造空集合或旧状态回退。
- 通知/离线推送读取不通知/置顶/owner 集合与 7.8 的真实路径，不能从客户端列表构造权威；全局与会话偏好组合后由 Notifications 实际发送路径验证。该联动在本契约中为约束，实际实现/测试归 7.8/9.x。

## 7. 增量与版本日志

### 7.1 用户级 change log

- 复用 `user_control_events` 的既有 `(user_id, control_seq)` 序列，新增唯一事件类型 `conversation.changed`。每次用户状态实际变化（设置值变化、已读推进、清除、隐藏、保留清理）在同一事务写入一条 `conversation.changed`，沿用该 user 的下一个 `control_seq` 与房间/epoch/acl 快照；无变化不写。`room.added`/`room.removed` 继续记录成员进入/离开，供增量识别 tombstone。
- 既有 `/v1/sync` 的 room 控制页只应投影 `room.added`/`room.removed`；`conversation.changed` 供会话增量使用，不能被误当作 room 控制事件；`/v1/sync` 最终集成（7.9）必须过滤/分区并测试。事件只记录失效身份和无 Payload 的变更点，读取 `/conversations/changes` 时查询当前权威视图，不复制消息内容或用户资料。
- 消息到达导致的未读/latest/@ 变化不是 `conversation.changed` 事件，仍由消息事件、消息历史与 `/v1/sync` 消息/房间恢复路径收敛；`/v1/conversations/changes` 明确是会话状态增量，不是消息推送流。客户端不得把它当作全量消息同步。

### 7.2 `/v1/conversations/changes`

- `cursor` 是本用户 change log 的不透明位置；`limit` 默认 50、最大 200。按 `control_seq ASC` 读取自 cursor 后的 `room.added/room.removed/conversation.changed`，按 `room_id` 去重后返回每个房间的当前 `ConversationView`（active，含 hidden）或 `{room_id,removed:true,membership_epoch}`（无 active 行）；响应 `{items,next_cursor,has_more}`。
- 同一房间在一个批次多次变化时只返回当前权威状态；改变不会永久遗漏，下一次从 `next_cursor` 继续。cursor 必须属于调用者、格式有效且不超前；非当前/他人/损坏 cursor 返回 `400 invalid_cursor`，无数据；读取失败不返回空成功/推进游标。若未来实施日志保留裁剪，必须显式返回需要完整快照的稳定状态，不能静默丢变更（当前不裁剪）。
- 客户端对该端点只有“会话状态失效/当前快照”，不得用它推导消息或把 current preferences version 当作全局控制版本；对 `/v1/sync` 的最终 token 组合以 2.4/7.9 为准。

## 8. 后续任务 owner 与未决项

- 7.2 已完成：0011 迁移、默认值/约束/无外键/真实 PG 迁移测试（见 [任务 7.2 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-migration/REPORT.md)）；7.3 已完成：会话指定读取/排序列表/全部/IDs/增量/owner 读取与 `update-all` 读面及真实多设备测试（见 [任务 7.3 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-read/REPORT.md)）；7.4 已完成：设置写入、字段/范围/本人/权限/版本冲突、并发/多端收敛与旧 pin 路由删除（见 [任务 7.4 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-settings/REPORT.md)）；7.5 已完成：已读目标 all/sequence/messages、read-state、Redis 当前序号上界、未读/版本/并发/失败与旧 read 路由删除（见 [任务 7.5 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-read-state/REPORT.md)）；7.6 已完成：单会话清除/隐藏、清除全部、批量更新逐项结果与 DB 回滚、新持久消息恢复显示（见 [任务 7.6 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-clear-hide/REPORT.md)）；7.7：保留销毁清理及跨读取路径；7.8：不通知/置顶/离线候选读取与推送/通知联动；7.9：`/v1/sync` v5 会话片段接入与真实端到端回归。除 7.2/7.3/7.4/7.5/7.6 外，当前不把这些写成已实现。
- 7.1 冻结时尚未实现/需在后续证据中验证：`0011` 迁移与代码锁序、批量部分成功的事务语义、清理 worker 的并发/重试、文件/搜索路径的保留过滤、真实 Web/Electron UI、`/v1/sync` v5 会话片段和性能预算；任何与本契约有偏差需先更新设计/规格并重新冻结，不能以 mock 或旧 v4 结果替代。
- 契约冻结验证证据：[Phase 7 会话契约 REPORT](evidence/openim-im-parity/phase7/20261218-conversations-contract/REPORT.md)；验收用例与冻结预算见 [会话验收计划](openim-conversations-acceptance-plan.md)。
