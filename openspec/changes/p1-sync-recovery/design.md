# Design

## Context

参见 [proposal](proposal.md) 与 [sync-recovery spec](specs/sync-recovery/spec.md)。S3 已建立 `rooms`、`room_members`、`messages`、`room_events`、`user_control_events`、`user_sync_counters` 与 `outbox_events`，其中 `room_events` 目前只写 `message.created`，控制事件只有 `room.added`/`room.removed`；S4 已真实实现 Outbox Worker、JetStream stream、单 Router、双 Gateway、身份/成员/ACL 版本和租约。S5 直接复用这些事实表、约束和进程拓扑，不新增业务表/迁移，不把同步状态放进 Redis 或 Realtime 数据库。

## Goals / Non-Goals

**Goals:** 真实 `GET /v1/sync` BFF/内部同步、固定 H 的控制分页、全部可见房间的稳定 keyset 摘要、history 快照 baseline 与 `after_change` 恢复、早期撤回写入/Outbox/路由、结构化 reset、冻结的独立校准窗口、真实并发/故障/预算证据。

**Non-Goals:** S6 React 页面与 IndexedDB/客户端 UI；消息编辑；自动日志清理 Worker；Notifications/Files/Social；多 Router 投影/CAS；per-device 服务端消息副本；跨服务聚合框架；生产部署/HA/SLO；提交/推送/归档。

## Decisions

### 1. 服务边界与入口

- **Realtime BFF**：`GET /v1/sync?since=<opaque>&limit=<n>`，只做 Bearer access token 的 Identity 验证、把已验证 user/device/session、since、limit 透传给 Collaboration，再透传 JSON/错误。Realtime 不读 PG、不生成/解析 sync token、不合并通知；无 token 不代表未登录。
- **内部同步**：Collaboration `GET /internal/v1/sync?since=<opaque>&limit=<n>`，只接受 Realtime service caller，并从受控内部头 `X-Syncwave-User-Id`、`X-Syncwave-Device-Id`、`X-Syncwave-Session-Id` 取得已经由 BFF 验证的身份。BFF 必须先 `sessions/verify`，不得信任浏览器传入的这些头；Collaboration 再校验服务 caller 与头格式/一致性，头缺失或非法直接拒绝。沿用现有内部 caller allowlist，不新增公开服务身份。
- **外部恢复入口**：复用 Collaboration `GET /v1/rooms/{room_id}/messages`，增加互斥的 `after_change` 模式；新增 `POST /v1/rooms/{room_id}/messages/{message_id}/recall`。两者使用现有 Identity Bearer 验签，不需要 Realtime 代转。
- **现有身份接口**：Identity `internal/v1/auth/sessions/verify` 已允许 Realtime/Collaboration caller；Realtime `IdentityClient` 新增 access session 验证方法，不新增会话表/票据。 
- **依赖**：协作者 BFF 到 Collaboration 使用已有受控服务认证；Identity/Collaboration 不可用/超时时返回 503，不返回空页。HTTP 错误 envelope 保留现有 `code/message/request_id`，在 `reset_required` 时增加 `reset_scope:"sync"|"room"`。

### 2. Opaque token 与签名

- Collaboration 配置新增必填 `SYNCWAVE_SYNC_TOKEN_SECRET`（最小 32 字节，启动校验，不写默认/日志/指标）；Realtime 不持有该密钥。使用 HMAC-SHA256（增加 `hmac`/`base64` 标准依赖；不使用自制哈希/签名）。
- 格式：`v1.<base64url(payload_json)>.<base64url(HMAC-SHA256(secret, "v1."+payload_b64))>`，base64url 无 padding；token 对客户端 opaque，客户端不得解析或构造。HMAC 使用常量时间校验；payload 解析失败/HMAC 失败/kind 或绑定不匹配 -> 400 `invalid_cursor`。
- payload 显式绑定 `v`、`kind`、`uid`、`did`、`sid`：
  - `kind="sync"`：`upper`（本轮 H）、`control_seq`（已扫描位置）、`control_done`、`dir_after`（最后 room_id，null 表示开始）、`dir_done`。
  - `kind="room"`：`room_id`、`membership_epoch`、`upper`（本轮房间 change 上界）、`scan_seq`（实际扫描位置）。
- 授权以每次请求的 Identity session 验证为准；token 不设独立 TTL，不断言“令牌有效优于会话”。会话撤销后 BFF/Collaboration 的直接认证先失败。密钥轮换会使旧 token 失效；客户端按 `invalid_cursor` 重新初始化受影响状态。
- `reset_required` 与 `invalid_cursor` 分离：版本/floor/上界倒退等“格式正确但进度不可证明”返回 409 + scope；篡改/错误绑定/错误 kind/跨房间等拒绝为 400。

### 3. `/v1/sync` 的 H 与分页

- 每页在一个短的只读 PostgreSQL 事务内完成：读 `user_sync_counters.last_control_seq`、必要控制日志、当前 active 房间摘要；不跨 HTTP 页持有事务，不声称跨页原子快照。控制分页和目录分页各自按本页 keyset/序号推进。
- 无 `since`：捕获 `upper=H`，控制起点取当前保留控制日志 floor-1（没有保留行时可直接记为 `control_seq=H` 并视为控制完成；目录仍从空 keyset 枚举全部 active 房间）。客户端以当前目录作为初始可见状态并合并控制。
- 有 token：先校验 HMAC/kind/身份/协议。若 `upper` 大于当前已提交 H -> 409 `reset_required/sync`。若上一轮已完成（`control_done && dir_done`），本次开始新一轮：`upper=当前 H`、`control_seq=旧 upper`、`control_done=false`、目录从头开始；这样即使 H 不变也会重新读取当前目录摘要，作为校准入口。未完成轮保持原 `upper` 继续。
- 控制页：仅当 `!control_done` 时查询 `user_control_events` 的 `(control_seq,upper] | limit+1` 按 `control_seq` 升序；多取一行决定 `has_more`。控制日志 floor 保证扫描区间无不可恢复前缀缺口（`min(control_seq) <= control_seq+1`）；若当前应有的保留行已不足/丢尾则 reset。空结果仍可推进到 upper/完成状态。 
- 目录页：仅当 `!dir_done` 时，按 `room_id ASC` keyset 查询当前 `room_members.left_at IS NULL` 的可见房间摘要 `limit+1`；多取一行决定 `has_more`；`dir_after` 取本页最后 room_id。摘要复用 S3 的房间摘要字段，`last_message` 必须按当前 membership 的 `join_seq` 过滤。
- 每页返回 `token`（带推进后的状态）、`control:{items,has_more}`、`rooms:{items,has_more}`。`limit` 默认 50 最大 100，分别作用于两页；非法值 400 `invalid_request`。控制/目录一侧完成时该侧返回空 items/has_more=false，另一侧继续。客户端只有合并本页后才持久化 next token；本轮 H 只在控制和全部目录页都合并且 `has_more` 都为 false 后才视为已提交。
- 控制事件 item：`control_seq,room_id,event_type,membership_epoch,acl_version,occurred_at`。目录 item 使用现有 RoomSummary：`id,type,name,created_by,last_seq,last_change_seq,acl_version,last_activity_at,created_at,membership{epoch,role,join_seq,last_read_seq,has_unread},last_message`。

### 4. History baseline 与 `after_change`

- **history 模式**：保留 S3 `before_seq`/`after_seq` 行为与可见性过滤；在同一只读快照内读取消息页、active membership 和 `rooms.last_change_seq`，返回由该快照生成的 `change_token`（`kind=room, upper=last_change_seq, scan_seq=last_change_seq`）。后续 history 页仍返回当时权威状态，但不把新基线当作 mutations 已完成；客户端只有在空缓存初始化且首次采用该 baseline 后才用它建立房间 mutation 进度。历史页与 after_change 模式都按当前 membership 权限检查。
- **after_change 模式**：`after_change` 与 `before_seq`/`after_seq` 互斥；空字符串表示建立当前基线（返回空 items + baseline token，不扫描旧日志）。`limit` 默认 50 最大 100。
- after_change 每页使用短的只读快照：读当前 active membership/epoch、`rooms.last_change_seq`、日志 floor、扫描页与当前消息。token 绑定 room+epoch+user/device/session。
  - 若 `scan_seq < upper`：继续扫描 `(scan_seq,upper]`；`upper` 固定。
  - 若 `scan_seq == upper`：认为上一轮完成；若 `upper > current last_change_seq` -> reset；否则开始新一轮，`upper=current last_change_seq`，从旧 `upper` 继续扫描（历史 baseline 也因此在下一次调用得到基线后的变化）。
  - 若 token `upper > current last_change_seq`、当前 epoch 不同于 token、日志 floor 缺失/丢尾 -> 409 `reset_required/room`。`scan_seq > upper`/字段内部不一致、HMAC/kind/身份/room 绑定错误 -> 400 `invalid_cursor`。非 active 成员 403 `not_room_member`；房间不存在 404。
- 扫描：`SELECT change_seq,message_id,message_version FROM room_events WHERE room_id=$1 AND change_seq > $scan AND change_seq <= $upper ORDER BY change_seq LIMIT limit+1`。扫描页取前 `limit` 条；`has_more` 来自额外一行；`next_scan` 取实际扫描的最后一条 change_seq；若没有更多则取 `upper`（但必须 `MAX(change_seq) >= upper` 且 floor 连续，否则 reset）。
- 返回 items：对扫描范围内 distinct message_id 批量读取当前消息最新状态，按 `room_seq ASC, id ASC` 排序；只包含当前 `room_seq > join_seq` 的消息；撤回后 content 为空、带 `recalled_at/recalled_by`，不返回 old content。实体可能比 `upper` 新（读取当前态），token 仍只承认扫描到的 change 范围。
- 响应：历史模式保留 S3 字段并新增 `change_token`；after_change 模式返回 `{items, has_more, next}`，`next` 始终为可继续 token。错误 `reset_required` 返回 409 且 `reset_scope:"room"`。
- 每页过滤空结果（不可见/已合并/被过滤）仍按扫描行推进并返回 `has_more`；不依赖返回实体数量。

### 5. 早期撤回与 `message.updated`

- `POST /v1/rooms/{room_id}/messages/{message_id}/recall` 使用现有 Identity auth。锁顺序与发送一致：`rooms FOR UPDATE` → 当前 active membership 复验 → 目标消息 `FOR UPDATE`。检查：room 存在、成员 active、消息属于 room、原 sender 为当前用户、`message.room_seq > membership.join_seq`、已撤回幂等判断。错误固定：无成员 `not_room_member` 403；看不到 `message_not_visible` 403；非原发送者 `message_recall_forbidden` 403；消息不存在 `message_not_found` 404；房间不存在 `room_not_found` 404。mute 不阻止原作者撤回（不新增正文）。
- 新撤回更新：`messages.version = version + 1`, `content = ''`, `recalled_at = now()`, `recalled_by = user_id`, `updated_at = now()`；`room_seq/client_msg_id/request_hash/content_type/created_at` 不变；不增加 `rooms.last_seq`、不更新 `last_activity_at`、不写控制事件/成员已读。`rooms.last_change_seq+1`。
- 同事务写 `room_events(room_id, last_change_seq, 'message.updated', message_id, new_version)` 与 `outbox_events(event_type='message.updated', aggregate_type='message', aggregate_id=message_id, aggregate_version=new_version, data={room_id,message_id,room_seq,message_version,change_cursor,room_acl_version,recalled_at,recalled_by})`。不含原正文/凭据；trace_id 绑定本次事务。提交成功后才返回当前 MessageView tombstone。
- 重复同 sender 撤回：在锁内看到已 recalled 且仍满足 sender/member/可见条件，返回当前 tombstone 200，不改 version、不写日志/Outbox。并发撤回由房间/消息锁串行化；后到请求走幂等路径。
- S3 原发送同键校验不在撤回中改变：`request_hash` 保留，原键同指纹继续返回原最小 ACK；新键走当前 active membership/禁言/join_seq 检查。S5 不实现编辑；编辑进入后续 change 前不创建伪接口/字段。

### 6. Outbox/Router/Gateway 扩展

- Outbox Worker subject 映射新增 `message.updated -> events.collaboration.message.updated`；其余 envelope/lease/fencing/DLQ 规则不变。现有 `SYNCWAVE_COLLABORATION_EVENTS` 的 `events.collaboration.>` filter 已覆盖，无需新 stream/consumer/migration。
- Router envelope 解析按事件类型校验：`message.updated` 的 aggregate_id 必须是 `data.message_id`、aggregate_version 必须匹配 `data.message_version`；room_id、room_seq、room_acl_version 必填且正数。成员快照按 room_id/room_acl_version 回源，目标仍用 `join_seq < data.room_seq`，即用**原消息 room_seq**筛选，不能用当前 change_cursor 代替。
- Router 生成的节点帧为 `{type:"message.updated",version:1,event_id,data}`；Gateway 的 NodeDelivery 过滤接受 `message.created` 与 `message.updated` 且 type/event_id/version 匹配，其他仍忽略/不伪造。Gateway 终端仍只做本地连接转发，不新增客户端 recall 帧。
- 撤回事件的无正文 payload 不暴露旧内容；Router 对缺少字段、aggregate/room/member 不一致/依赖失败按 S4 的 fail-closed、重试、DLQ 规则处理。

### 7. Reset、floor 与保留边界

- `/v1/sync` 与 after_change 均以当前保留日志的最小 `control_seq`/`change_seq` 作为 floor 证据；扫描需要覆盖到固定 upper 时，floor 前进导致前缀缺口、上界超过当前已提交最大日志/计数器、token 版本不支持或上界回退，返回对应 `reset_required`，不返回空页。
- S5 不新增自动日志清理 Worker 或 retention 重写；P1 物理保留由后续授权阶段（S7）在保护未完成 Outbox 和恢复窗口后执行。S5 用真实受控裁剪（删除可证明的旧日志前缀并保留约束/外键）验证 reset；测试证据必须记录裁剪范围。不得通过删除全部日志把 reset 写成正常空同步。
- `/health`/依赖失败不更改状态；token secret 配置缺失/过短导致 Collaboration 启动失败；不把 secret 写入错误输出。 

### 8. 校准窗口（S5 冻结，S6 实现 UI）

- 正常 WS 事件只做协议解析/缓存合并，不调用 HTTP `/v1/sync`、不逐条房间补拉；正常事件触发的 HTTP sync 计数必须为 0。
- 独立校准任务：基础间隔 **30s**，每轮加 **±20%** 抖动（24–36s）；每个已知房间从最后一次成功摘要核对起最大陈旧窗口 **90s**；单设备同时最多 **1 个** `/v1/sync` 轮，最多 **2 个**房间 `after_change`；每轮预算最多 **4 页** `/v1/sync`（`limit=50`）和 2 个房间补拉；未完成保留 token，下轮继续，不无限热重试。
- 校准通过 `/v1/sync` 当前目录摘要（`last_seq/last_change_seq/epoch/acl_version`）和必要时 `after_change` 发现陈旧，不下载全部历史。待合并 WS 缓冲最多 **256 帧或 1 MiB**（先到者），最长 **30s**；超限/超时取消本轮、保留旧 cursor、明确 stale，不能依赖服务器队列限制客户端内存。
- 校准请求单独计数；测试可用“WS 保持健康但协议客户端丢弃最后一条已收到的变化/或在客户端边界模拟漏尾”的方式验证校准发现，不把 S4 服务端 Core NATS 丢失测试冒充为客户端已恢复。

### 9. 错误/响应合同（冻结）

- `GET /v1/sync` 200：`{token, control:{items,has_more}, rooms:{items,has_more}}`；`/internal/v1/sync` 返回同一结构。 
- history `GET /v1/rooms/{id}/messages` 200：保留原字段并增加 `change_token`；after_change 200：`{items,has_more,next}`。 
- recall 200：`MessageView` tombstone；`content=""`，`version` 为新版本，`recalled_at/recalled_by` 非空。
- 错误：`{error:{code,message,request_id,reset_scope?}}`；`reset_scope` 只在 `reset_required` 出现。401/400/403/404/409/503 不混用；不返回 token/密码/正文到错误文本。 

## Risks / Trade-offs

- 目录每轮重新枚举，重活由 limit/校准预算和分页限制；P1 不宣称高房间数/生产容量 SLO，S7 需记录资源与 SQL/扫描证据。
- 每页只读快照不是跨页原子快照；客户端必须按版本合并、不能把单页缺席/最高版本当完成。跨页新增/移除由下一轮 control/directory 或校准收敛。
- 无 TTL 的绑定 token 依赖每次 session 认证；密钥轮换会让旧 token 变成 `invalid_cursor` 并触发受影响客户端重建，属于预期运维语义。
- S5 不引入自动清理，P1 日志会持续增长；这是为保护恢复窗口的已知限制，S7 需要验证清理与 reset 的组合。
- early recall 清空正文无法追回网络已发送字节；旧 ACK/幂等身份保留，客户端可能仍持有旧内容直到收到/补拉 tombstone。测试只宣称数据库/事件/可见成员合同，不宣称字节级撤回。
- 校准数值是 P1 固定基线，不是生产 SLO；后续大房间数/带宽实测后需重新冻结并有证据。

## Migration Plan

- **数据库**：无新增迁移/表/索引；复用现有约束和索引。回滚代码不需回滚 schema。
- **配置/发布顺序**：先在 Collaboration 配置并验证 `SYNCWAVE_SYNC_TOKEN_SECRET`；部署 Collaboration 内部 sync/after_change/recall 与 Outbox `message.updated` 映射，再部署 Router/Gateway 的 `message.updated` 支持，最后启用 Realtime `/v1/sync` BFF。禁止先部署 recall 写入而让旧 Router 把新事件当未知/DLQ。本地 compose 按该顺序重启并验证 health/真实测试。
- **回滚**：撤掉 BFF/路由和 recall 路由/事件映射即可停止新恢复/撤回入口；已产生的 recall 事实、room events 和 Outbox 保留，不回滚用户可见撤回。旧客户端使用新服务时 `invalid_cursor`/`reset_required` 显式重建，不静默丢数据。

## Open Questions

无。S5 冻结的窗口、分页、token、错误、floor 与 early recall 授权均作为本 change 的实现合同；S6 聊天 UI、S7 自动清理/生产容量另在对应 change 冻结。
