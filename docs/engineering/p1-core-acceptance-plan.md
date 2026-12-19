# 同频 P1 核心消息闭环目标与验收计划

日期：2026-12-16；工作分支：`refactor`；性质：P1 目标与验收计划；S1、P1-F、S2、S3、S4、S5 已实现并自测，S6 React 聊天已实现并完成当前核心真实 Electron E2E 矩阵自测（任务级自测已闭环），S7 整链独立验收待执行。用户已确认本轮目标为 **P1 完整核心闭环（S2–S7，含真实聊天桌面页）**，并选择先建立 **P1 核心表**；Files、Notifications、Social 的 P1 原范围只保留目录和设计边界，不预建空服务或空表；用户后续提出的微信对齐扩展（联系人/加好友/群聊等）应作为新的 OpenSpec 变更规划。

依据与约束：[P1 执行计划](../refactor/p1-execution-plan.md)、[P1 核心消息设计](../refactor/core-message-skeleton-design.md)、[完整系统范围](../refactor/complete-im-system-scope.md)、[生产架构](../refactor/production_architecture.md)、[开发规范](development-standards.md)、[验收标准](acceptance-standard.md)、[精炼设计提示词](lean-design-prompt.md)。S1 已交付的 Rust/Electron 技术骨架和证据见 [S1 证据摘要](evidence/p1-project-skeleton/20261215-s1/REPORT.md)；S1 passed 不替代本计划。

执行状态（2026-12-16）：P1-F `p1-backend-foundation` 已实现并完成真实 PG 自测，证据见 [P1-F 报告](evidence/p1/P1-F/20261216-s1/REPORT.md)；S2 `p1-identity-auth` 已实现并完成真实 PG/Redis 与真实 Electron auth 自测，证据见 [S2 报告](evidence/p1/S2/20261216-s1/REPORT.md)；S3 `p1-collaboration-message` 已实现并完成真实 PG/Identity HTTP 自测，证据见 [S3 报告](evidence/p1/S3/20261216-s1/REPORT.md)；S4 `p1-realtime-delivery` 已实现并完成真实 Outbox/JetStream/Router/Gateway 自测，证据见 [S4 报告](evidence/p1/S4/20261216-s1/REPORT.md)；S5 `p1-sync-recovery` 已实现并完成真实 PG/Identity/NATS/Outbox/Router/Gateway 自测，证据见 [S5 报告](evidence/p1/S5/20261216-s1/REPORT.md)；S6 `p1-react-chat` 已实现真实聊天页并完成 S6 任务清单范围内的真实 Electron E2E 自测，包含同步/房间 reset、30 s±20% 校准与 90 s stale、正常 WS 零逐条 sync、丢帧/恢复缓冲和 2 房间补拉，证据见 [S6 报告](evidence/p1/S6/20261216-s1/REPORT.md)；S7 整链独立验收待执行，本计划不预写这些阶段 passed。

## 1. 总目标与完成定义

P1 交付一个在隔离本地环境中可运行、可恢复、可验证的核心消息闭环：

- **可运行服务**：Identity、Collaboration、Realtime（Gateway + P1 单 Router）；全部使用真实 PostgreSQL/Redis/NATS；没有假业务、假 Worker、假登录或假聊天。
- **核心链路**：注册/登录/会话与一次性 WS 票据 → 房间与成员 → HTTP/WS 消息发送 → PostgreSQL 同事务 `room_seq`/`room_events`/Outbox → 提交后 `persisted` ACK → JetStream → Router 按成员/ACL 版本路由 → Gateway 向多设备推送 → `/sync` 与 `after_change` 恢复，包括早期撤回和成员重入。
- **P1 核心表**：Identity 与 Collaboration 按 [foundation design](../../openspec/changes/p1-backend-foundation/design.md) 建立迁移、约束、索引和运行/迁移角色；Realtime 无业务库。
- **桌面**：Electron 内真实 auth/房间/聊天页面，保留既有 shadcn/极简文案与无障碍合同；真实后端 E2E，不使用 mock 业务页面。
- **完成**：S2–S7 各自范围完成；最终由未参与实现的新独立 Agent 按本计划检查，结论为 `passed` 且无必需 `failed/blocked`。本地通过不等于生产部署、容量承诺、签名发布或归档授权。

本轮不包含：Files/Notifications/Social/搜索/治理/管理/RTC/AI、OAuth/SSO/MFA、编辑消息（P1 只做撤回，不做编辑）、生产 HA/备份/多区域、容量 SLO、正式签名安装器/自动更新或数据迁移。消息归档/分片、好友/动态、清除/隐藏会话等未进入 P1；后续通过独立 change 增加。

## 2. 阶段与 change 边界

| 阶段 | 候选 change | 交付 | 退出依据 |
|---|---|---|---|
| P1-F 后端地基 | `p1-backend-foundation` | 服务目录/入口骨架、P1 核心表迁移、迁移与 runtime 角色、迁移执行入口、基础约束测试 | 本计划 §5.1 + change 自身验收 |
| S2 Identity | `p1-identity-auth` | 注册/登录/refresh/logout/会话验证、一次性 WS 票据、用户资料、内部服务认证与真实 auth 页面 | §5.2 |
| S3 Collaboration | `p1-collaboration-message` | 房间/成员/角色/禁言、发送、历史、已读、事务/幂等/Outbox | §5.3 |
| S4 在线链路 | `p1-realtime-delivery` | Outbox Worker、JetStream 事件、Gateway WS、单 Router、租约/成员投影/背压 | §5.4 |
| S5 同步恢复 | `p1-sync-recovery` | 统一 `/v1/sync`、房间 `after_change`、早期撤回、reset_required、独立校准 | §5.5 |
| S6 React 聊天 | `p1-react-chat` | 真实 auth/rooms/chat、pending/merge/重连恢复、真实 E2E 与可访问性 | §5.6 |
| S7 整链验收 | `p1-core-acceptance` | 并发/故障/容量采样、独立验收、范围与未测项报告 | §5.7、§6–§10 |

每阶段先创建/更新该阶段 OpenSpec change 及其验收切片，冻结当前合同后再取得新的明确 Apply 授权；上一阶段完成不自动授权下一阶段。`p1-backend-foundation` 只建立地基，不实现业务端点；S2–S7 在各自 change 中补齐业务表和任何新增迁移，不能修改已有迁移来绕过约束。

## 3. P1 数据基线与所有权

### 3.1 表清单

**Identity（独立 database/role）**：`users`、`user_credentials`、`devices`、`sessions`。只能由 Identity 的迁移/服务访问；Collaboration 不读取这些表，用户展示资料经 Identity 内部受控接口获取。

**Collaboration（独立 database/role）**：`rooms`、`room_pairs`、`room_members`、`messages`、`room_events`、`user_control_events`、`user_sync_counters`、`outbox_events`。只能由 Collaboration 的迁移/服务访问；Realtime 不建立业务库、迁移或业务表；Outbox Worker 只通过 Collaboration 的受控代码/数据库角色领取本域 Outbox。

**不创建**：Files、Notifications、Social 或其他域的 P1 表；`inbox_events` 仅在真实持久消费者出现时创建；`room_events`/`user_control_events` 不是 per-device 投影，不建每用户消息副本；不做 P1 分片/归档表。表字段、约束、索引和权限以 `p1-backend-foundation` 的 design 为准；P1 初始外键已由 [im-no-foreign-keys](../../openspec/changes/im-no-foreign-keys/proposal.md) 删除，当前目标表不设数据库外键。

### 3.2 数据值约定

- 业务 ID 使用应用生成的 BIGINT 雪花 ID（Sonyflake，见 [bigint-snowflake-ids](../../openspec/changes/bigint-snowflake-ids/proposal.md)），数据库类型 `bigint`，API JSON 一律十进制字符串；目标业务表不设数据库外键（含跨服务和内部关系，见 [im-no-foreign-keys](../../openspec/changes/im-no-foreign-keys/proposal.md)）；不复制旧系统 bigint 自增/分片方案。旧 UUID 基线的 P1 证据仅作历史，必须在新的 BIGINT 基线上重新执行与取证。
- 时间使用 `timestamptz`/UTC，API 使用带时区 ISO 8601；`room_seq`、`last_change_seq`、`control_seq`、`membership_epoch` 都是 `bigint`/单调整数，不能互相替代。
- `client_msg_id` 是客户端提供的业务幂等键，P1 长度 1–64 的安全标识字符串；同一 `(room_id,sender_id,client_msg_id)` 不可产生第二条消息；不同内容指纹必须冲突。
- 密码只存 Argon2id 编码结果；access/refresh token 只存高熵秘密的 SHA-256 哈希；不在日志、响应、SQL 错误或前端产物中输出秘密值。
- 旧系统参考：`dev_sphere.sql` 的 `dev_sphere_message`、`dev_sphere_room`、`dev_sphere_room_friend`、`dev_sphere_user_room_relate`、`dev_sphere_room_group` 等提供消息/房间/成员/已读/私聊对概念；开源参考 Tinode 的 users/devices/topics/subscriptions/messages、OpenIM/WuKongIM 的房间 seq/幂等/同步思路提供对照。**不照搬**旧 MySQL 列名/分片表、旧的通知/动态/系统菜单/面试表、旧 `temp_id` 语义或每成员消息复制；P1 通过新约束、请求指纹、日志和 Outbox 重建正确性。

## 4. P1 合同基线（供各阶段 change 冻结）

### 4.1 Identity

- 登录标识：`username` 规范化为小写，3–32 位 `[a-z0-9_]`；注册可带 `display_name`、`bio`、`avatar_url`；资料长度/URL 长度按 foundation 约束；P1 不提供邮箱/手机/OAuth/MFA。
- 密码：8–128 字符；Argon2id（64 MiB、t=3、p=1、16 字节 salt、32 字节输出）；注册/登录使用同一策略；输入/认证失败不暴露账号是否存在。
- 令牌：高熵 opaque access/refresh；会话绑定 `user_id/device_id/session_id`；access TTL 15 分钟；refresh 绝对生命周期 30 天（不滑动）；refresh 每次成功轮换，旧 refresh token 重用必须使会话撤销并认证失败，不默认宽限；refresh 响应丢失时重新认证。P1 每次登录创建一个设备记录（可带名称/平台），不提供设备列表/远程踢设备接口；多设备通过不同登录会话验证。
- WS 票据：TTL 60 秒一次性，绑定 user/device/session，Redis 原子消费；消费后升级失败不得复用；票据/令牌在 query/日志/trace 中脱敏。
- 会话撤销发现窗口：HTTP 请求最多 5 秒（受控短时验证缓存）；WS 连接通过握手和心跳/定期校验，最多 30 秒发现撤销；不宣称零窗口、不每帧远程鉴权。
- 内部接口只接受服务 caller 的允许列表与高熵服务凭据；浏览器伪造 `uid`/用户头必须被拒绝；服务凭据不能声明任意 actor。具体 header/env 在 S2 契约中冻结并在真实入口测试。
- 端点集合以 [P1 设计](../refactor/core-message-skeleton-design.md) 第 4.1 节为准；P1 不提供密码修改/找回、组织/租户/角色管理、OAuth/SSO/MFA；真实 auth 页面只覆盖已实现的 P1 流程。

### 4.2 Collaboration

- 房间：`direct` 必须恰有两个成员且成员不可变；相同用户对的 direct 创建返回同一房间；`group` 由 owner 创建，名称 1–60 字符，P1 最多 500 个 active 成员。P1 只有 `owner`/`member` 角色：owner 可添加/移除/禁言成员；普通成员可退出；owner 不可退出或被移除；direct 不支持成员变更。P1 不提供群改名/转让/解散、管理员角色、清除/隐藏历史。
- 成员：`membership_epoch` 每个 (room,user) 新加入递增；只允许当前 active 成员操作；移除/禁言/退出必须校验期望 epoch 或等价的当前版本，不能用陈旧请求作用于重入后的新关系。禁言仅影响发送（`muted_until > now()` 时拒绝新消息），不删除历史。
- 可见性：成员只能读取 `room_seq > membership.join_seq` 的消息；重入使用新 epoch/新 join_seq，旧移除不能删除新关系，旧摘要不能复活旧成员；历史/after_change 每页重新检查权限、epoch 和可见性；已读位置只能单调向前并在成员可见范围内。
- 消息：P1 只支持 `text/plain`，UTF-8 内容最多 8 KiB；`client_msg_id` 1–64 安全标识字符串；同一房间发送使用统一锁顺序，在事务内分配 `room_seq`，写消息/`room_events`/Outbox/必要房间计数后提交；事务内无外部网络调用。
- 幂等：相同 `(room_id,sender_id,client_msg_id)` 相同请求指纹返回原最小 `persisted` ACK（message_id、room_id、room_seq、client_msg_id、created_at；不含正文），不重复写副作用；不同指纹返回冲突；新键才复验当前房间成员/禁言权限。原 ACK 不随撤回/踢人改变，但原 ACK 不等于新发送；新键仍遵守当前权限。
- 已读：`last_read_seq` 是用户级聊天已读位置；只能单调推进，不能超过本轮已提交 `last_seq`；新消息发送者自己的 active membership 在同一事务中推进到新 `room_seq`；其他设备通过 `/sync` 的权威摘要收敛，P1 不把跨设备实时 `read.updated` 推送列为强制门禁。
- 撤回：P1 包含早期撤回（S5），由原发送者在其消息可见且当前 room 成员关系有效时发起；消息版本递增、正文清除为 tombstone，原 `room_seq`、`client_msg_id`、`request_hash` 和最小 ACK 身份不变；不改变历史可见性（原消息 room_seq 决定新成员是否可见/收到 tombstone）。P1 不做编辑。
- 房间列表摘要：返回当前 active 房间、`last_seq`、`last_change_seq`、`acl_version`、当前成员 `membership_epoch/role/join_seq/last_read_seq`、`has_unread`（按可见区间与最后已读判断）、最近可见消息摘要（受可见性/tombstone 过滤）；不为每条消息更新每成员行。分页使用稳定游标/序号，默认/上限在 S3 合同冻结。
- P1 API 在 [P1 设计](../refactor/core-message-skeleton-design.md) 第 4.2 节基础上补充：群成员禁言 `PATCH /v1/rooms/{room_id}/members/{user_id}`（只改 `muted_until`，校验期望 epoch，owner 权限）；撤回 `POST /v1/rooms/{room_id}/messages/{message_id}/recall`（S5 启用）；实际字段/状态码/错误码在 S3/S5 契约中冻结。

### 4.3 Realtime、事件与同步

- P1 单 Router、Gateway 可多实例；两 Gateway 一 Router 为 S4 必测拓扑。Realtime 只维护连接、租约、派生的成员/权限投影与路由，不写业务表、不建 Inbox；Redis 只做租约/缓存，丢失后由同步恢复。
- Outbox：与消息/成员变更同域事务写入；Worker 使用租约 + `FOR UPDATE SKIP LOCKED` + `claim_generation` fencing；只在本轮发布 ack 后标记 `published`；失败有界退避/重试并保留失败记录，不能无限重试或先 ACK 业务。
- JetStream/Core NATS 严格分离：JetStream 持久事件（`room.created`、`room.member.changed`、`message.created`、`message.updated`）与 Core NATS 节点瞬时投递；事件信封至少包含 `event_id`、`event_type`、`schema_version`、`aggregate_id`、`aggregate_version`、`occurred_at`、`trace_id`、`data`；具体 subject/stream/consumer/保留/重试在 S4 冻结。
- WS：一次性票据握手，连接租约/心跳/过期清理；客户端 `message.send`/`message.read`/`ping`；服务端 `connection.ready`、`message.persisted`、`message.created`、`message.updated`、`sync.required`、`error` 等冻结帧；writer 独占 socket、队列同时限制消息数和字节数（P1 初始上限在 S4 冻结，建议 1 MiB/256 条）；慢客户端有界断开并走同步，不无限缓冲。
- Router：按原消息 `room_seq`/epoch/可见窗口与当前 ACL 版本筛选收件人；成员投影缺失/版本陈旧时回源 Collaboration 快照，回源失败 fail-closed；发现撤销丢弃无权队列；不宣称追回已发送字节。Router 在完成本轮路由发布/失败处理后 ACK，不等客户端送达；毒消息先持久失败记录再 ACK。
- `/v1/sync`：opaque 版本化 token 绑定 user/device/session 与协议版本；只携带用户控制水位，不塞所有房间 cursor；一轮捕获已提交控制上界 H，控制事件按 `(old,H]` 分页，全部可见房间摘要稳定分页；每页绑定身份/位置，完成合并才推进；失败保留旧进度。成员/ACL 以 epoch/version 合并；旧移除不清新重入；空页也可推进。
- `after_change`：复用消息读取能力扫描 `room_events` 的 `(L,U]`，返回最新实体/tombstone、`next`、`has_more`、`reset_required/set` 范围；按原消息 room_seq 与当前权限过滤；早期撤回不得因变化位置较新而向加入前成员泄露正文。S5 冻结完整分页/token 格式、重置范围、保留与 floor。
- 游标过期/日志裁剪返回 `reset_required`，不假装空；健康 WS 的漏尾部通过独立、有界、带抖动的摘要校准发现，正常 WS 事件不触发逐条 HTTP sync；校准间隔/最大陈旧窗口/资源上限在 S5 冻结并记录。
- 实时发送/读取与 HTTP 使用同一 Collaboration 业务操作/权限，不在 Realtime 复制消息/已读规则；成员或身份撤销按 §4.1/§4.2 的窗口执行。

### 4.4 错误、分页和限额通用基线

- 错误统一包含稳定 `code`、可读 `message`（不含 SQL/令牌/内部路径）、相关 `request_id`；HTTP 400/401/403/404/409/413/429/500/503 语义在阶段契约固定；WS `error` 带 code/retryable/request_id；不把未知结果伪装成确定失败。
- 列表使用稳定游标/序号和明确默认/最大值；P1 基线：消息历史/after_change/sync 页默认 50、最大 100；房间列表默认 50、最大 100；输入/成员/消息大小限制按 §4.2；具体 per-endpoint 参数在阶段契约测试冻结。
- 普通查询/写入/已读直接执行，默认无全局重试/同步/补偿；仅 Outbox/Worker/JetStream 消费按真实恢复责任使用有界重试/失败记录；client_msg_id 是业务幂等身份，不是自动重发理由。

## 5. 验收预算与判定

### 5.1 通用预算

所有阶段遵守 [验收标准](acceptance-standard.md)：

- 每个本次验收的公开业务接口至少 **20 次正式真实调用**，正常路径重复并覆盖适用的拒绝、权限、状态、重复/冲突、竞争、故障和恢复；所有失败/超时/取消保留分母，报告 E/N、B/M、G/S。
- 核心消息操作（发送、历史/after_change、同步、已读、成员添加/移除/禁言、撤回、WS 票据消费、Outbox 领取/发布、Router 路由）必须做专项高预算：真实功能复验每个必需场景至少 **100 次**；S7 性能采样每个核心操作在每个并发档至少 **1000 个有效样本**。具体场景/数据档可在阶段计划加强，不得降低本基线。
- 密码操作（注册、登录、refresh）按安全场景至少 100 次（含并发重放、错误凭据、撤销/过期）；其 1000 级别性能不作为核心消息接口替代预算，但不能省略 1/5/10 并发正确性。
- 每个公开 API 的真实入口、独立创建者/接收者检查、权威数据库行/副作用计数、资源与恢复都要同时有证据；只用 mock、只有 200 或只有最终成功不算通过。
- 失败注入/竞态场景至少 10 次独立正式尝试（并发竞态按 §6 的 1/5/10 档要求），记录每次随机种子/输入/故障点/退出/恢复；无 mock 替代。
- 所有核心度量记录 P50/P95/P99、样本数、吞吐、成功率/失败分类、CPU/RSS、PG 池/锁/慢查询/连接、Outbox 年龄/失败、JetStream lag/ack pending/重投递、WS 队列/连接/断开和恢复后资源。未经测量的容量/规模不称生产容量。

### 5.2 阶段验收

**P1-F 后端地基**：迁移从空库到最新可通过，重复运行无副作用；已有开发卷的角色补齐不删除数据；所有 P1 核心表/字段/约束/索引存在，runtime 不能 DDL/跨库，migrator 不能被 runtime 使用；服务库/二进制入口可构建并保留现有健康合同；Files/Notifications/Social 无 Cargo/bin/迁移；无假业务路由；故意违反每个关键约束的失败基线非零。详细检查项见 `p1-backend-foundation` 验收任务与测试。

**S2 Identity**：真实 PostgreSQL/Redis 验证注册唯一、密码哈希/输入、登录/me、logout、refresh 轮换/重放撤销、TTL/会话撤销窗口、并发 refresh/WS 票据一次消费、设备/会话绑定、跨用户与伪造 uid/内部 header 拒绝、秘密脱敏；内部 sessions/verify、ws-tickets/verify、profiles/batch 的允许列表；真实 auth 页面覆盖注册/登录/会话过期/退出，焦点/对比度/错误与后端一致；不出现假用户或假会话。

**S3 Collaboration**：真实 PG 事务/锁验证消息/房间序号/`room_events`/Outbox 同事务、提交后 ACK、回滚无半成品；同键同/异内容、并发发送、发送与移除/禁言/退出竞争、成员重入 epoch、历史可见性、分页/排序、已读单调与范围；非成员/无权限读写/成员操作拒绝；跨库与角色隔离；API 公开预算与真实入口验证。

**S4 Realtime/Outbox**：Outbox 领取/发布 ack 后标记、租约过期/接管/fencing、发布前后崩溃、有界重试/失败记录/DLQ、JetStream 重投/乱序/毒消息；Gateway 票据消费/重放/撤销窗口、连接租约/TTL/节点清理、共享客户端、有界队列/慢客户端；两 Gateway + 单 Router 真实路由与成员/ACL 版本、投影缺失回源 fail-closed、Core NATS 丢失由同步恢复；路由 ACK 不等客户端送达；所有场景保留失败分母。

**S5 Sync/恢复**：`/v1/sync` 控制/目录分页、H 捕获与合并、空页推进、失败保留 token、成员 epoch/旧移除/重入合并、全部可见房间摘要、`reset_required/scope`；`after_change` 固定上界/扫描位置、最新实体/tombstone/过滤空页推进、保留 floor；早期撤回真实写入到恢复闭环；README/阶段计划的校准窗口/并发/资源门限（正常 WS 自身触发 HTTP sync 次数为 0，校准独立计入）；游标过期、日志裁剪、离线新群/移除/重入/撤回场景；协议级真实客户端恢复。

**S6 React 桌面聊天**：真实登录/注册→房间列表→私聊/群聊→历史→发送（pending/ACK/失败）→实时接收→已读→成员/撤回/重连同步→退出；使用既有 shadcn 组件和经用户确认的 `theme-blue` 语义主题、极简文案；正式实体 TanStack Query 单一缓存、HTTP/WS 合并、迟到响应不覆盖新版本、待发持久化/账号隔离、连接管理/清理；960×640/1280×800/1440×900 真实 Electron 与 390px renderer 开发检查，对比度≥4.5:1、焦点/键盘/44px/无整页溢出/reduced motion；真实后端 E2E，无 mock 业务页面/假数据；现有 S1 安全与打包合同不退化。

**S7 整链验收**：以下 §6–§9 全部执行，最终由未参与实现的新独立 Agent 签署，结论仅 `passed/failed/blocked`；任一必需项失败/阻塞不能被其它通过项抵消。S7 可重复运行但必须绑定最终 revision/未跟踪文件和最终证据；旧证据随代码/环境变化失效。

## 6. 并发、幂等与故障矩阵

| 场景 | 并发/规模 | 最低验证 | 权威终态/失败条件 |
|---|---|---|---|
| 同键同内容并发发送 | 1/5/10 持续工作者；每档≥100 次 | 全部请求/重试、HTTP/WS 两入口 | 仅 1 条消息；全部同 message_id/room_seq 的最小 ACK；无重复日志/Outbox |
| 同键不同内容冲突 | 1/5/10 工作者；每档≥100 次 | 原消息保留、冲突码 | 不产生第二条；不覆盖原内容/指纹 |
| 同房间不同键并发发送 | 1/5/10；热点房间 100 成员、≥1000 次发送 | room_seq 连续/唯一分配、ACK 与独立 DB 连接 | 提交后才能 ACK；不丢/不重/不跳号；无 ACK 对应未提交行 |
| 发送 vs 移除/禁言/退出 | 1/5/10；至少 100 次竞态组合 | 期望 epoch/版本、锁顺序、事件/控制日志 | 按提交顺序合法；移除/禁言提交后新消息拒绝；旧移除不清新重入 |
| 会话/票据并发 | 1/5/10；每档≥100 次 refresh/ws-ticket 重放 | 真实 Redis 原子消费/会话撤销 | 票据恰一次；旧 refresh 重用撤销；跨用户/伪造 header 拒绝 |
| 已读并发/回退 | 1/5/10；≥100 次组合 | 同一用户多设备/并发更新 | `last_read_seq` 单调；不越 `last_seq`/可见范围；无重复副作用 |
| 早期撤回/重入/可见性 | 1/5/10；≥100 次事件序列 | 旧消息加入前/撤回/重入/页码过滤 | 新成员不拿到加入前正文；旧 epoch 不清新关系；tombstone 一致 |
| Outbox 崩溃/接管/fencing | 至少 10 次故障注入/场景；两 Worker 版本 | 发布前后崩溃、租约过期、双 Worker | 已提交消息/事件保留；不重复业务消息；失败记录可观察；不无限重试 |
| JetStream/NATS/Core/Redis/PG 重启 | 两 Gateway+单 Router；≥10 次注入 | 真实进程/容器停启、重投/重连 | DB 事实保留；已提交消息可恢复；Core 丢失由 sync 补；消费者/租约恢复 |
| 慢客户端/队列/背压 | 1/5/10 工作者 + 慢/断连连接 | 有界消息数/字节、写超时/断开/清理 | 内存/队列有界；断开后重连补拉；不阻塞其他用户/节点 |
| 同步/游标/重置 | 1/5/10；核心操作每档≥1000 样本 | 分页/并发变化/失败保留/过期 | 不漏不重；部分失败不假成功；过期 `reset_required`；正常 WS 触发 sync=0 |

P1 不要求生产级 HA、跨区域或零撤销窗口；上述是隔离本地真实依赖上的核心正确性与恢复门禁。

## 7. 性能、并发与持续负载

- 数据档基线：至少 200 个已注册用户、100 个房间（含一个 100 成员的群组和至少一个私聊）、至少 10,000 条历史消息；测试用户/房间/消息代码生成，记录种子与初始化脚本，不依赖生产数据。增长档在 S7 前冻结，不能只测空库。
- S7 至少执行 **1/5/10 每个持续工作者档各 ≥10 分钟** 的混合负载；每档使用独立活跃环境/重置记录，预热不计正式样本；核心操作每档≥1000 有效样本按 §5.1；同时记录失败/取消/重试与全部分母。
- 负载包含：注册/登录、房间历史、HTTP 发送、WS 发送/接收、已读、成员查询/操作、`/v1/sync`、after_change/重连；重点测量单房间热点与多用户扇出，不把平均吞吐当单房间结论。
- 注入依赖/进程故障前后各保留资源/队列/连接样本；停止负载后验证连接/任务/缓冲释放、Outbox/JetStream 积压回到基线、无持续增长；只证明本窗口，不写生产容量 SLO。
- 记录 P50/P95/P99、成功/错误/超时、吞吐、CPU/RSS、PG 连接/锁/慢查询/池、Outbox lag/失败、JetStream lag/ack pending、Router/WS 队列/连接/断开数和恢复窗口。所有结论绑定环境版本；缺少真实依赖或环境的项写 `blocked`。

## 8. 前端与真实桌面链路

- 真实 auth/rooms/chat 需要通过 Electron 本地打包应用连接真实 Rust/PG/Redis/NATS；不能用 mock 替代验收。S6 前必须有 chat Design Freeze（Surface/状态/交互/消息合并/待发/恢复），沿用 [桌面 UI 合同](desktop-ui-design-contract.md) 的 shadcn 原生组件、语义色、极简文案和无障碍规则。
- 覆盖默认、加载、空、错误、权限、pending、ACK/失败、已读、成员/禁言、撤回/重入、断线/重连、同步 reset、重连校准和局部失败；长历史前插、切换房间、中文 IME、键盘、焦点归还、44px 触控、对比度≥4.5:1、无整页横向溢出、reduced motion、StrictMode/退出清理。
- 正式实体（房间/消息/成员/已读）只保留一份 TanStack Query 缓存；Zustand 仅本地交互/待发；客户端 pending 以账号/房间/client_msg_id 持久化；ACK 只更新原 pending；HTTP 迟到响应不能覆盖 WS 新版本；同键未知结果不新造消息身份。
- 保留 S1 的 Electron 安全/导航/CSP/窗口/真实打包回归；六域后续页面不在 P1 伪造。

## 9. 证据、独立验收与范围

- 各阶段证据目录建议 `docs/engineering/evidence/p1/<stage>/<attempt>/`；每次尝试绑定分支/HEAD/未跟踪文件哈希、环境/版本/端口、fixture/随机种子、命令/退出码/原始输出、权威 DB 行/副作用、观察窗口、故障注入、资源与失败分母。代码/环境变化导致失效的旧证据必须重跑。
- 最终 S7 由未参与实现的新独立 Agent 验收；报告须逐 Requirement/Scenario 映射、列明未执行/范围外/限制、给出唯一 `passed/failed/blocked`。`passed` 不授权提交、发布、归档或后续阶段；本计划本身不授权 Apply。
- 本计划未实现部分（Files/Notifications/Social、OAuth/MFA、生产 HA/备份/容量/签名等）明确为范围外，不能因 P1 通过写成生产 IM 或完整系统完成。
